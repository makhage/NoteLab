//! Presenting a note as slides. The note splits into slides at lines that
//! are exactly `---` (outside fenced code; front matter is not a slide), and
//! each slide is drawn by the reader (`read_blocks`, `draw_read_block`), so
//! typeset math, pictures, callouts, tables and links all work. The slide
//! fills the whole window above everything else, larger and centred, with a
//! slide counter.
//!
//! Keys: ← / → / Space / PageUp / PageDown move, Home and End jump to the
//! ends, Escape ends. A click on the left or right half moves too. A link to
//! a note opens it and ends the presentation.
//!
//! The larger scale is egui's zoom, so text and formulas are laid out and
//! rasterized at the presenting size rather than magnified. The zoom the
//! window had is restored when the presentation ends, however it ends.
use super::*;
use std::ops::Range;

/// Slides are laid out in at least this much room (points) and scaled up
/// to fill the window.
const CANVAS: Vec2 = Vec2::new(840.0, 560.0);
/// The widest a slide's text runs, in presenting points.
const MEASURE: f32 = 880.0;

/// A fence line: its character and length.
fn fence(line: &str) -> Option<(u8, usize)> {
    let c = *line.as_bytes().first()?;
    let n = line.bytes().take_while(|b| *b == c).count();
    (matches!(c, b'`' | b'~') && n >= 3).then_some((c, n))
}

/// The note's slides, as byte ranges of `text`: split at lines that are
/// exactly `---` outside fenced code, after the front matter. Slides with
/// nothing but white space (a break at the start or the end, two in a row)
/// are left out.
pub(super) fn split(text: &str) -> Vec<Range<usize>> {
    let body = crate::tags::front_matter(text).map_or(0, |(_, end)| end);
    let mut slides = Vec::new();
    let mut from = body;
    let mut at = body;
    let mut open: Option<(u8, usize)> = None;
    for line in text[body..].split_inclusive('\n') {
        let start = at;
        at += line.len();
        let content = line.trim_end_matches(['\n', '\r']);
        let trimmed = content.trim_start_matches([' ', '\t']);
        if let Some((c, n)) = open {
            if fence(trimmed).is_some_and(|(fc, fnum)| fc == c && fnum >= n)
                && trimmed.trim_start_matches(c as char).trim().is_empty()
            {
                open = None;
            }
            continue;
        }
        if let Some(f) = fence(trimmed) {
            open = Some(f);
            continue;
        }
        if content.trim_end() == "---" {
            slides.push(from..start);
            from = at;
        }
    }
    slides.push(from..text.len());
    slides.retain(|r| !text[r.clone()].trim().is_empty());
    slides
}

#[derive(Clone)]
struct Presentation {
    note_id: String,
    path: String,
    /// The text the slides were made from, to notice changes cheaply.
    source: Arc<String>,
    slides: Arc<Vec<Vec<ReadBlock>>>,
    index: usize,
    /// The zoom to restore at the end.
    restore_zoom: f32,
    /// The last measured content size: (slide, column width, size).
    measured: Option<(usize, f32, Vec2)>,
}

fn key() -> egui::Id {
    egui::Id::new("slides_presentation")
}
fn load(ctx: &egui::Context) -> Option<Presentation> {
    ctx.data(|d| d.get_temp::<Option<Presentation>>(key()))
        .flatten()
}
fn store(ctx: &egui::Context, p: Option<Presentation>) {
    ctx.data_mut(|d| d.insert_temp(key(), p));
}
/// The slide showing and how many there are, while presenting.
#[cfg(test)]
pub(super) fn showing(ctx: &egui::Context) -> Option<(usize, usize)> {
    load(ctx).map(|p| (p.index, p.slides.len()))
}

fn build(text: &str) -> Vec<Vec<ReadBlock>> {
    split(text)
        .into_iter()
        .map(|r| reader::read_blocks(&text[r]))
        .collect()
}

impl NoteLabApp {
    /// The current note's text as written now (unsaved writing included).
    fn presented_text(&self, id: &str) -> Option<&str> {
        match self.buffers.get(id) {
            Some(b) => Some(b.text.as_str()),
            None => self
                .snapshot
                .as_ref()
                .and_then(|s| s.note(id).ok())
                .map(|n| n.text.as_str()),
        }
    }

    /// Present the current note from its first slide.
    pub(super) fn start_presentation(&mut self, ctx: &egui::Context) {
        let Some(id) = self.current.clone() else {
            return;
        };
        let Some(text) = self.presented_text(&id).map(str::to_owned) else {
            return;
        };
        let path = self
            .buffers
            .get(&id)
            .map(|b| b.path.clone())
            .or_else(|| {
                self.snapshot
                    .as_ref()
                    .and_then(|s| s.note(&id).ok())
                    .map(|n| n.path.clone())
            })
            .unwrap_or_default();
        let restore_zoom = ctx.zoom_factor();
        let screen = ctx.screen_rect().size();
        let scale = (screen.x / CANVAS.x)
            .min(screen.y / CANVAS.y)
            .clamp(1.0, 3.0);
        ctx.set_zoom_factor((restore_zoom * scale * 20.0).round() / 20.0);
        store(
            ctx,
            Some(Presentation {
                note_id: id,
                path,
                slides: Arc::new(build(&text)),
                source: Arc::new(text),
                index: 0,
                restore_zoom,
                measured: None,
            }),
        );
        ctx.request_repaint();
    }

    /// End the presentation and give the window its zoom back.
    pub(super) fn end_presentation(&mut self, ctx: &egui::Context) {
        if let Some(p) = load(ctx) {
            ctx.set_zoom_factor(p.restore_zoom);
            if self.mode == Mode::Write {
                self.editor_focus = true;
            }
        }
        store(ctx, None);
        ctx.request_repaint();
    }

    /// Draw the presentation, if one is running. Returns true when it took
    /// the whole frame (nothing else is drawn or reads keys).
    pub(super) fn presentation(&mut self, ctx: &egui::Context) -> bool {
        let Some(mut p) = load(ctx) else {
            return false;
        };
        // Closing the window, a question that needs an answer, or a note
        // that left the notebook ends the presentation, so the window's
        // own guards see everything as usual.
        if ctx.input(|i| i.viewport().close_requested())
            || self.leave.is_some()
            || self.vault.is_none()
            || self.current.as_deref() != Some(p.note_id.as_str())
        {
            self.end_presentation(ctx);
            return false;
        }
        let Some(text) = self.presented_text(&p.note_id) else {
            self.end_presentation(ctx);
            return false;
        };
        if text != p.source.as_str() {
            p.slides = Arc::new(build(text));
            p.source = Arc::new(text.to_owned());
            p.measured = None;
        }
        let count = p.slides.len();
        // Keys: Shift-Space goes back before plain Space goes on.
        let (back, on, first, last, end) = ctx.input_mut(|i| {
            use egui::{Key, Modifiers as M};
            let back = i.consume_key(M::SHIFT, Key::Space)
                | i.consume_key(M::NONE, Key::ArrowLeft)
                | i.consume_key(M::NONE, Key::PageUp);
            let on = i.consume_key(M::NONE, Key::Space)
                | i.consume_key(M::NONE, Key::ArrowRight)
                | i.consume_key(M::NONE, Key::PageDown);
            (
                back,
                on,
                i.consume_key(M::NONE, Key::Home),
                i.consume_key(M::NONE, Key::End),
                i.consume_key(M::NONE, Key::Escape),
            )
        });
        if end {
            self.end_presentation(ctx);
            return false;
        }
        let mut index = p.index.min(count.saturating_sub(1));
        if back {
            index = index.saturating_sub(1);
        }
        if on {
            index = (index + 1).min(count.saturating_sub(1));
        }
        if first {
            index = 0;
        }
        if last {
            index = count.saturating_sub(1);
        }
        let mut link = None;
        let mut close = false;
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE.fill(paper()))
            .show(ctx, |ui| {
                let screen = ui.max_rect();
                // Registered first, so links and buttons drawn later win.
                let background = ui.interact(
                    screen,
                    egui::Id::new("slides_background"),
                    egui::Sense::click(),
                );
                let width = (screen.width() - 112.0).clamp(160.0, MEASURE);
                let (top, bottom) = (40.0, 60.0);
                let room = (screen.height() - top - bottom).max(40.0);
                // Centred by the size measured last frame; a slide not yet
                // measured is laid out once unseen. The text always wraps
                // at the same width, so the measure is stable; a slide of
                // short lines is centred by its widest line.
                let known = p
                    .measured
                    .filter(|(i, w, _)| *i == index && (*w - width).abs() < 0.5)
                    .map(|(_, _, size)| size);
                let size = known.unwrap_or(Vec2::new(width, room));
                let y = screen.top() + top + ((room - size.y) / 2.0).max(0.0);
                let x = screen.center().x - size.x.min(width) / 2.0;
                let rect = egui::Rect::from_min_size(
                    egui::pos2(x, y),
                    Vec2::new(width, screen.bottom() - bottom - y),
                );
                let shown = ui.allocate_new_ui(
                    egui::UiBuilder::new()
                        .max_rect(rect)
                        .layout(egui::Layout::top_down(egui::Align::Min)),
                    |ui| {
                        if known.is_none() {
                            ui.set_invisible();
                            ui.ctx().request_repaint();
                        }
                        // Words are not selectable here: a click moves.
                        ui.style_mut().interaction.selectable_labels = false;
                        let _pictures = super::images::NoteScope::enter(&p.path);
                        egui::ScrollArea::vertical()
                            .id_salt(("slide_scroll", &p.note_id, index))
                            .max_height(rect.height())
                            .auto_shrink([true, true])
                            .show(ui, |ui| {
                                let mut navigation = reader::ReadNavigation::default();
                                match p.slides.get(index) {
                                    Some(blocks) => {
                                        for (i, block) in blocks.iter().enumerate() {
                                            if matches!(block, ReadBlock::Properties(_)) {
                                                continue;
                                            }
                                            let clicked = ui
                                                .push_id(("slide_block", i), |ui| {
                                                    reader::draw_read_block(
                                                        ui,
                                                        block,
                                                        &mut navigation,
                                                    )
                                                })
                                                .inner;
                                            if clicked.is_some() {
                                                link = clicked;
                                            }
                                        }
                                    }
                                    None => {
                                        ui.label(
                                            RichText::new("This note has nothing to present yet.")
                                                .size(20.0)
                                                .color(muted()),
                                        );
                                    }
                                }
                            })
                            .content_size
                    },
                );
                let measured = Vec2::new(shown.inner.x.min(width), shown.inner.y.min(room));
                p.measured = Some((index, width, measured));
                // Progress along the bottom edge, and the counter.
                let track = egui::Rect::from_min_max(
                    egui::pos2(screen.left(), screen.bottom() - 3.0),
                    screen.right_bottom(),
                );
                ui.painter().rect_filled(track, 0.0, theme::rule());
                let done = (index + 1) as f32 / count.max(1) as f32;
                ui.painter().rect_filled(
                    egui::Rect::from_min_size(
                        track.min,
                        Vec2::new(track.width() * done, track.height()),
                    ),
                    0.0,
                    blue(),
                );
                // Small print along the bottom: a hint on the first slide,
                // the counter at the right.
                let footer = |ui: &mut egui::Ui, left: bool, text: String| {
                    let row = egui::Rect::from_min_max(
                        egui::pos2(screen.left() + 24.0, screen.bottom() - 40.0),
                        egui::pos2(screen.right() - 24.0, screen.bottom() - 14.0),
                    );
                    let layout = if left {
                        egui::Layout::left_to_right(egui::Align::Center)
                    } else {
                        egui::Layout::right_to_left(egui::Align::Center)
                    };
                    ui.allocate_new_ui(egui::UiBuilder::new().max_rect(row).layout(layout), |ui| {
                        ui.label(RichText::new(text).size(12.5).color(muted()))
                    })
                    .inner
                };
                let counter = footer(ui, false, format!("{} / {}", index + 1, count.max(1)));
                counter.widget_info(|| {
                    egui::WidgetInfo::labeled(
                        egui::WidgetType::Label,
                        true,
                        format!("Slide {} of {}", index + 1, count.max(1)),
                    )
                });
                if index == 0 && count > 1 {
                    footer(
                        ui,
                        true,
                        "→ or Space for the next slide  ·  Esc to end".into(),
                    );
                }
                let corner = egui::Rect::from_min_size(
                    egui::pos2(screen.right() - 44.0, screen.top() + 14.0),
                    Vec2::splat(24.0),
                );
                let ended = ui
                    .allocate_new_ui(egui::UiBuilder::new().max_rect(corner), |ui| {
                        chrome::icon_button(ui, chrome::Icon::Close, "End presentation")
                    })
                    .inner;
                close = ended.clicked();
                if background.clicked() {
                    let left = background
                        .interact_pointer_pos()
                        .is_some_and(|at| at.x < screen.center().x);
                    index = if left {
                        index.saturating_sub(1)
                    } else {
                        (index + 1).min(count.saturating_sub(1))
                    };
                }
            });
        p.index = index;
        store(ctx, Some(p));
        if close {
            self.end_presentation(ctx);
        } else if let Some(link) = link {
            // A link to a note opens it, outside the presentation.
            self.end_presentation(ctx);
            self.follow_link(&link);
        }
        ctx.request_repaint_after(Duration::from_millis(250));
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn slides(text: &str) -> Vec<&str> {
        split(text).into_iter().map(|r| &text[r]).collect()
    }

    #[test]
    fn slides_split_at_rule_lines_outside_front_matter_and_code() {
        assert_eq!(
            slides("# One\nfirst\n---\n## Two\nsecond\n---\nthird"),
            vec!["# One\nfirst\n", "## Two\nsecond\n", "third"]
        );
        // Front matter is not a slide, and its own `---` lines do not split.
        assert_eq!(
            slides("---\ntitle: Deck\n---\n# One\n---\n# Two\n"),
            vec!["# One\n", "# Two\n"]
        );
        // `---` inside fenced code (either fence) stays in its slide.
        assert_eq!(
            slides("# A\n```yaml\n---\nkey: 1\n---\n```\n---\n~~~~\n---\n~~~\n---\n~~~~\nB\n"),
            vec![
                "# A\n```yaml\n---\nkey: 1\n---\n```\n",
                "~~~~\n---\n~~~\n---\n~~~~\nB\n"
            ]
        );
        // A trailing break and two in a row add no slides; nor does a
        // leading one that opens no front matter.
        assert_eq!(slides("A\n---\n\n---\nB\n---\n"), vec!["A\n", "B\n"]);
        assert_eq!(slides("---\nA\nB"), vec!["A\nB"]);
        // Only a line that is exactly `---` (trailing spaces allowed).
        assert_eq!(
            slides("A\n  ---\n----\n- - -\n***\n--- \r\nB"),
            vec!["A\n  ---\n----\n- - -\n***\n", "B"]
        );
        // A note without breaks is one slide; an empty one has none.
        assert_eq!(slides("Just text\n"), vec!["Just text\n"]);
        assert!(slides("").is_empty() && slides("---\n\n---\n").is_empty());
    }
}
