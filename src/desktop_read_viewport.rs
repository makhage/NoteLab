//! Reuse measured offscreen plain-paragraph extents; interactive blocks draw normally.
use super::*;
use reader::{ReadBlock, ReadLink, ReadNavigation};

const MAX_BYTES: usize = 1024 * 1024;
#[derive(Default)]
pub(super) struct ReadViewport {
    key: Option<Key>,
    sizes: Vec<Option<Vec2>>,
    reuse: bool,
    accessible: bool,
    #[cfg(test)]
    pub(super) disabled: bool,
    #[cfg(test)]
    pub(super) skipped: usize,
}
struct Key {
    note: String,
    revision: String,
    width: f32,
    scale: f32,
    style: Arc<egui::Style>,
}
impl ReadViewport {
    pub(super) fn prepare(
        &mut self,
        ui: &egui::Ui,
        note: &str,
        revision: &str,
        count: usize,
        accessible: bool,
    ) {
        #[cfg(test)]
        {
            self.skipped = 0;
        }
        self.accessible = accessible;
        self.reuse = !accessible && !ui.ctx().input(|i| i.pointer.any_down());
        let width = ui.available_width();
        let scale = ui.ctx().pixels_per_point();
        let style = ui.style();
        if self.key.as_ref().is_some_and(|k| {
            k.note == note
                && k.revision == revision
                && k.width == width
                && k.scale == scale
                && Arc::ptr_eq(&k.style, style)
        }) && self.sizes.len() == count
        {
            return;
        }
        self.key = Some(Key {
            note: note.into(),
            revision: revision.into(),
            width,
            scale,
            style: style.clone(),
        });
        self.sizes = if count <= MAX_BYTES / std::mem::size_of::<Option<Vec2>>() {
            vec![None; count]
        } else {
            Vec::new()
        };
    }
    pub(super) fn skip_run(
        &mut self,
        ui: &mut egui::Ui,
        blocks: &[ReadBlock],
        start: usize,
    ) -> usize {
        let reuse = self.reuse;
        #[cfg(test)]
        let reuse = reuse && !self.disabled;
        if !reuse || self.sizes.is_empty() {
            return 0;
        }
        let mut total = 0.0;
        let mut count = 0;
        let origin = ui.next_widget_position();
        for (index, block) in blocks.iter().enumerate().skip(start) {
            let Some(size) = self.sizes.get(index).copied().flatten() else {
                break;
            };
            if block.plain_paragraph().is_none() {
                break;
            }
            let rect = egui::Rect::from_min_size(origin + Vec2::new(0.0, total), size);
            if ui.clip_rect().expand(32.0).intersects(rect) {
                break;
            }
            total += size.y + ui.spacing().item_spacing.y;
            count += 1;
        }
        if count > 0 {
            ui.add_space(total);
            ui.skip_ahead_auto_ids(count);
            #[cfg(test)]
            {
                self.skipped += count;
            }
        }
        count
    }
    pub(super) fn draw(
        &mut self,
        ui: &mut egui::Ui,
        index: usize,
        block: &ReadBlock,
        navigation: &mut ReadNavigation,
    ) -> Option<ReadLink> {
        if self.accessible || self.sizes.is_empty() {
            return reader::draw_read_block(ui, block, navigation);
        }
        let plain = block.plain_paragraph().is_some();
        let before = ui.next_widget_position();
        let clicked = reader::draw_read_block(ui, block, navigation);
        if plain {
            if let Some(slot) = self.sizes.get_mut(index) {
                // This UI is one stable per-block scope. Its min rect includes
                // the reader's paragraph gap, exactly as the ordinary path does.
                let rect = ui.min_rect();
                let size = Vec2::new(
                    (rect.right() - before.x).max(0.0),
                    (rect.bottom() - before.y).max(0.0),
                );
                if size.is_finite() {
                    *slot = Some(size);
                }
            }
        }
        clicked
    }
}

#[cfg(test)]
#[path = "desktop_read_viewport_tests.rs"]
mod tests;
