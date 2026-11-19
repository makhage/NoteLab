//! Session slice: second windows. "Move to new window" and "Open in new
//! window" show a note tab in a native window of its own: an egui
//! *immediate* viewport, drawn during the main window's frame with the
//! same app state, so it shares the open notes' buffers, autosave and
//! recovery with the main window (nothing is copied, so nothing can drift).
//! Each window is a simple pane: its own tab bar, and the note read or
//! written. Closing a window closes its tabs; their writing stays in the
//! app's buffers and is saved as usual. Where the platform cannot open
//! more windows (and in headless checks) egui shows the same window inside
//! the main one.
use super::chrome;
use super::workbench_view::{change, model};
use super::*;
use crate::workbench::{NoteMode, View};

/// A window's own editor, distinct from the main and split editors.
pub(super) fn window_editor_id(window: u64, note: &str) -> egui::Id {
    egui::Id::new(("window_editor", window, note))
}

impl NoteLabApp {
    /// Show every second window (once per main-window frame).
    pub(super) fn draw_windows(&mut self, ctx: &egui::Context) {
        let windows = model(ctx).windows;
        for w in windows {
            let id = w.id;
            let title = w
                .tabs
                .get(w.active)
                .map(|t| self.tab_title(&t.view))
                .unwrap_or_else(|| "Note".into());
            let builder = egui::ViewportBuilder::default()
                .with_title(format!("{title} — Note Lab"))
                .with_inner_size([720.0, 640.0])
                .with_min_inner_size([360.0, 280.0]);
            let mut closed = false;
            ctx.show_viewport_immediate(
                egui::ViewportId::from_hash_of(("note_window", id)),
                builder,
                |ctx, class| {
                    if class == egui::ViewportClass::Embedded {
                        let mut open = true;
                        egui::Window::new(format!("{title} (window)"))
                            .id(egui::Id::new(("note_window", id)))
                            .open(&mut open)
                            .default_size([460.0, 420.0])
                            .show(ctx, |ui| self.window_body(ui, id, false));
                        closed = !open;
                    } else {
                        egui::CentralPanel::default()
                            .frame(egui::Frame::NONE.fill(paper()).inner_margin(14))
                            .show(ctx, |ui| self.window_body(ui, id, true));
                        closed = ctx.input(|i| i.viewport().close_requested());
                    }
                },
            );
            if closed {
                change(ctx, |wb| wb.windows.retain(|x| x.id != id));
            }
        }
    }

    /// One window: its tabs, then the active tab's note.
    fn window_body(&mut self, ui: &mut egui::Ui, window: u64, own_keys: bool) {
        let ctx = ui.ctx().clone();
        let Some(w) = model(&ctx).windows.into_iter().find(|w| w.id == window) else {
            return;
        };
        let mut pick = None;
        let mut close = None;
        ui.horizontal_wrapped(|ui| {
            for (at, tab) in w.tabs.iter().enumerate() {
                let title = self.tab_title(&tab.view);
                let chosen = ui.selectable_label(at == w.active, &title);
                chosen.widget_info(|| {
                    egui::WidgetInfo::selected(
                        egui::WidgetType::Button,
                        true,
                        at == w.active,
                        format!("{title} window tab"),
                    )
                });
                if chosen.clicked() {
                    pick = Some(at);
                }
                if chrome::icon_button(
                    ui,
                    chrome::Icon::Close,
                    &format!("Close {title} in this window"),
                )
                .clicked()
                {
                    close = Some(at);
                }
            }
        });
        // ⌘W in the window's own keyboard closes its tab.
        if own_keys
            && close.is_none()
            && ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::W))
        {
            close = Some(w.active);
        }
        if let Some(at) = close {
            change(&ctx, |wb| wb.close_window_tab(window, at));
            return;
        }
        if let Some(at) = pick {
            change(&ctx, |wb| {
                if let Some(w) = wb.windows.iter_mut().find(|w| w.id == window) {
                    w.active = at;
                }
            });
        }
        ui.separator();
        let Some(tab) = w.tabs.get(pick.unwrap_or(w.active)).cloned() else {
            return;
        };
        let View::Note { id, mode } = &tab.view else {
            return;
        };
        let Some(s) = self.snapshot.clone() else {
            return;
        };
        let Ok(note) = s.note(id) else {
            chrome::note(ui, "This note is no longer in the notebook.");
            return;
        };
        let mut write = *mode != NoteMode::Read;
        ui.horizontal(|ui| {
            ui.add(
                egui::Label::new(RichText::new(&note.title).size(15.0).strong().color(ink()))
                    .truncate(),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if chrome::segmented(ui, &mut write, &[(false, "Read"), (true, "Write")]).is_some()
                {
                    let view = View::Note {
                        id: id.clone(),
                        mode: if write {
                            NoteMode::Write
                        } else {
                            NoteMode::Read
                        },
                    };
                    change(&ctx, |wb| {
                        if let Some(t) = wb
                            .windows
                            .iter_mut()
                            .find(|w| w.id == window)
                            .and_then(|w| w.tabs.iter_mut().find(|t| t.id == tab.id))
                        {
                            t.view = view;
                        }
                    });
                }
            });
        });
        ui.add_space(6.0);
        if write {
            self.buffers
                .entry(note.id.clone())
                .or_insert_with(|| EditBuffer::from_note(note));
            self.pane_editor(
                ui,
                &note.id,
                window_editor_id(window, &note.id),
                "Window note text",
            );
            return;
        }
        let text = self
            .buffers
            .get(&note.id)
            .map_or(note.text.as_str(), |b| b.text.as_str());
        let revision = crate::revision(text);
        let blocks = match self.workbench.reads.get(&window) {
            Some((r, blocks)) if *r == revision => blocks.clone(),
            _ => {
                let blocks = Arc::new(reader::read_blocks(text));
                self.workbench
                    .reads
                    .insert(window, (revision, blocks.clone()));
                blocks
            }
        };
        egui::ScrollArea::vertical()
            .id_salt(("window_scroll", window, &note.id))
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let mut navigation = reader::ReadNavigation::default();
                let _pictures = super::images::NoteScope::enter(&note.path);
                for (i, block) in blocks.iter().enumerate() {
                    if i == 0 && block.is_title() {
                        continue;
                    }
                    ui.push_id(("window_block", i), |ui| {
                        reader::draw_read_block(ui, block, &mut navigation)
                    });
                }
                ui.add_space(30.0);
            });
    }
}
