//! The older "split" helpers (session slice): a second note beside the
//! one being written is now a second pane (`desktop_workbench.rs`), and
//! these helpers keep their meaning for callers: `open` shows a note in the
//! first other pane (or a new pane to the right) without taking the
//! keyboard, `close` closes the other panes, `note_id` is what the first
//! other pane shows. A note tab in a pane other than the focused one is
//! drawn here as the split was: read or written, with its own scroll and
//! links; its links open in that pane; "Open here" moves it to the focused
//! pane. Writing here has the Write view's writing keys (`split_editor`).
use super::workbench_view::{change, model};
use super::*;
use crate::workbench::{NoteMode, Tab, View};

/// The split's own editor, distinct from the main one even for the same note.
pub(super) fn editor_id(note_id: &str) -> egui::Id {
    egui::Id::new(("split_editor", note_id))
}

/// Show `id` beside the focused pane.
pub(super) fn open(ctx: &egui::Context, id: &str) {
    NoteLabApp::open_beside(ctx, id);
}
/// Close every pane but the focused one.
pub(super) fn close(ctx: &egui::Context) {
    change(ctx, |w| w.close_other_panes());
}
pub(super) fn is_open(ctx: &egui::Context) -> bool {
    model(ctx).panes.len() > 1
}
/// The note the first other pane shows, if any.
pub(super) fn note_id(ctx: &egui::Context) -> Option<String> {
    let wb = model(ctx);
    let focused = wb.focused;
    wb.order()
        .into_iter()
        .filter(|p| *p != focused)
        .find_map(|p| {
            wb.pane(p)
                .and_then(|p| p.active_tab())
                .and_then(|t| match &t.view {
                    View::Note { id, .. } => Some(id.clone()),
                    _ => None,
                })
        })
}

impl NoteLabApp {
    /// Panes are drawn inside the document area now (`desktop_panes.rs`).
    pub(super) fn split_pane(&mut self, _ctx: &egui::Context) {}

    /// A note tab in a pane other than the focused one.
    pub(super) fn note_pane(&mut self, ui: &mut egui::Ui, pane: u64, tab: &Tab) {
        let ctx = ui.ctx().clone();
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
        let writing = *mode != NoteMode::Read;
        let text = self
            .buffers
            .get(&note.id)
            .map_or(note.text.as_str(), |b| b.text.as_str());
        let revision = crate::revision(text);
        let blocks = match self.workbench.reads.get(&pane) {
            Some((r, blocks)) if *r == revision => blocks.clone(),
            _ => {
                let blocks = std::sync::Arc::new(reader::read_blocks(text));
                self.workbench
                    .reads
                    .insert(pane, (revision, blocks.clone()));
                blocks
            }
        };
        let set_view = |ctx: &egui::Context, view: View| {
            change(ctx, |w| {
                if let Some((p, at)) = w.find(tab.id) {
                    if let Some(t) = w.pane_mut(p).and_then(|p| p.tabs.get_mut(at)) {
                        t.view = view;
                    }
                }
            });
        };
        let mut action = None;
        // The buttons first, then the title and path in the room left, so
        // a long title is shortened instead of running under them.
        let fill = egui::Layout::left_to_right(egui::Align::Center);
        ui.horizontal(|ui| {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if chrome::icon_button(ui, chrome::Icon::Close, "Close the split").clicked() {
                    action = Some(None);
                }
                if ui
                    .add(
                        chrome::Action::new("Open here")
                            .role(chrome::Role::Quiet)
                            .small()
                            .tooltip("Show this note in the active pane"),
                    )
                    .clicked()
                {
                    action = Some(Some(note.id.clone()));
                }
                ui.with_layout(fill, |ui| {
                    ui.add(
                        egui::Label::new(
                            RichText::new(&note.title).size(14.0).strong().color(ink()),
                        )
                        .truncate(),
                    )
                    .on_hover_text(&note.path);
                });
            });
        });
        ui.horizontal(|ui| {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let mut write = writing;
                if chrome::segmented(ui, &mut write, &[(false, "Read"), (true, "Write")]).is_some()
                {
                    set_view(
                        ui.ctx(),
                        View::Note {
                            id: note.id.clone(),
                            mode: if write {
                                NoteMode::Write
                            } else {
                                NoteMode::Read
                            },
                        },
                    );
                }
                ui.with_layout(fill, |ui| {
                    ui.add(
                        egui::Label::new(RichText::new(&note.path).size(11.5).color(muted()))
                            .truncate(),
                    );
                });
            });
        });
        ui.add_space(6.0);
        let mut clicked = None;
        if writing {
            // The note's own buffer: the main view sees the same writing.
            self.buffers
                .entry(note.id.clone())
                .or_insert_with(|| EditBuffer::from_note(note));
            self.split_editor(ui, &note.id);
        } else {
            let mut scroll = egui::ScrollArea::vertical()
                .id_salt(("split_scroll", &note.id))
                .auto_shrink([false, false]);
            // A restored session's position, once.
            if tab.scroll > 0.0 && self.workbench.scrolled.insert(tab.id) {
                scroll = scroll.vertical_scroll_offset(tab.scroll);
            }
            let output = scroll.show(ui, |ui| {
                let mut navigation = reader::ReadNavigation::default();
                // Pictures resolve from this note's folder (images slice).
                let _pictures = super::images::NoteScope::enter(&note.path);
                for (i, block) in blocks.iter().enumerate() {
                    if i == 0 && block.is_title() {
                        continue;
                    }
                    if let Some(link) = ui
                        .push_id(("split_block", i), |ui| {
                            reader::draw_read_block(ui, block, &mut navigation)
                        })
                        .inner
                    {
                        clicked = Some(link);
                    }
                }
                ui.add_space(40.0);
            });
            self.workbench.scrolls.insert(tab.id, output.state.offset.y);
        }
        // A link in the pane opens its target in the pane.
        if let Some(link) = clicked {
            let target = crate::graph::decode_destination(&link.destination);
            let found = target.and_then(|target| {
                s.neighbors(&note.id, false).ok()?.into_iter().find(|c| {
                    c.target_text == target
                        && c.provenance == link.provenance()
                        && c.resolution == "resolved"
                })
            });
            match found.and_then(|c| c.target_id.clone()) {
                Some(next) => set_view(
                    &ctx,
                    View::Note {
                        id: next,
                        mode: *mode,
                    },
                ),
                None => {
                    self.notice =
                        Some("That link does not lead to one note in this notebook.".into())
                }
            }
        }
        match action {
            Some(None) => {
                change(&ctx, |w| w.close_pane(pane));
            }
            Some(Some(id)) => {
                // Moves to the focused pane: a lone tab takes its pane along.
                change(&ctx, |w| {
                    let lone = w.pane(pane).is_some_and(|p| p.tabs.len() == 1);
                    if lone {
                        w.close_pane(pane);
                    } else if let Some((p, at)) = w.find(tab.id) {
                        let _ = w.close(p, at, true);
                    }
                });
                self.select(&id);
            }
            None => {}
        }
    }
}

/// Whether an input method is composing text, from this frame's events.
fn composing(ctx: &egui::Context, editor: egui::Id) -> bool {
    let slot = egui::Id::new(("split_ime", editor));
    let mut active = ctx.data(|d| d.get_temp::<bool>(slot)).unwrap_or(false);
    ctx.input(|i| {
        for e in &i.events {
            if let egui::Event::Ime(event) = e {
                active = match event {
                    egui::ImeEvent::Enabled => true,
                    egui::ImeEvent::Preedit(s) => !s.is_empty(),
                    egui::ImeEvent::Commit(_) | egui::ImeEvent::Disabled => false,
                };
            }
        }
    });
    ctx.data_mut(|d| d.insert_temp(slot, active));
    active
}

impl NoteLabApp {
    /// The split's own editor for `id`, with the Write view's writing keys
    /// (slides slice): formatting shortcuts, ⌘D, smart lists, list Tab,
    /// pairing and added carets, each edit one undoable step in this
    /// editor's own history. Link, tag and slash suggestions stay in the
    /// main editor.
    fn split_editor(&mut self, ui: &mut egui::Ui, id: &str) {
        self.pane_editor(ui, id, editor_id(id), "Split note text");
    }
    /// The split's editor with its own id and name (session slice: second
    /// windows use it too).
    pub(super) fn pane_editor(
        &mut self,
        ui: &mut egui::Ui,
        id: &str,
        editor: egui::Id,
        name: &str,
    ) {
        let ctx = ui.ctx().clone();
        // Toolbar slice: its Top bar here, and clicks queued for this editor.
        self.toolbar_top(ui, id, editor);
        self.toolbar_before(&ctx, id, editor);
        // Vim slice: Vim keys go first (desktop_vim.rs); `None` when off.
        let vim = self.vim_before(ui, id, editor, false);
        let composing = composing(&ctx, editor);
        if ctx.memory(|m| m.has_focus(editor)) && !composing {
            if let Some(format) = super::format::shortcut(&ctx) {
                self.apply_format_in(&ctx, id, editor, format);
            }
            if ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::D)) {
                self.add_next_selection_in(&ctx, id, editor);
            }
        }
        let focused = self.editing_keys_in(&ctx, id, editor, false, composing);
        let prior =
            egui::text_edit::TextEditState::load(&ctx, editor).and_then(|s| s.cursor.char_range());
        // Extra selections: the text and selection the editor starts from.
        let multi = super::multi::load_in(&ctx, id, editor);
        let multi_before = multi.as_ref().and_then(|_| {
            let r = prior?;
            let text = &self.buffers.get(id)?.text;
            let at = |c: usize| text.char_indices().nth(c).map_or(text.len(), |(b, _)| b);
            let (a, z) = (r.primary.index, r.secondary.index);
            Some((text.clone(), at(a.min(z))..at(a.max(z))))
        });
        let mut extras: Vec<std::ops::Range<usize>> = multi
            .as_ref()
            .map(|m| m.extra.iter().filter(|r| !r.is_empty()).cloned().collect())
            .unwrap_or_default();
        extras.sort_by_key(|r| r.start);
        if !self.buffers.contains_key(id) {
            return;
        }
        // Preview slice: the Write view's widgets here too.
        let widgets = self.widgets_before(ui, id, editor, false);
        let body = egui::TextStyle::Body.resolve(ui.style()).size;
        let caret = ctx
            .memory(|m| m.has_focus(editor))
            .then_some(prior)
            .flatten()
            .map(|r| {
                let (a, z) = (r.primary.index, r.secondary.index);
                a.min(z)..a.max(z)
            });
        let mut layouter = |ui: &egui::Ui, text: &str, wrap: f32| {
            let mut job = super::markdown_style::live(text, body, wrap, caret.clone());
            widgets.apply(ui, text, wrap, body, &mut job); // Preview slice.
            let valid: Vec<_> = extras
                .iter()
                .filter(|r| {
                    r.end <= text.len()
                        && text.is_char_boundary(r.start)
                        && text.is_char_boundary(r.end)
                })
                .cloned()
                .collect();
            super::markdown_style::mark_ranges(&mut job, &valid, usize::MAX);
            ui.fonts(|f| f.layout_job(job))
        };
        let shown = egui::ScrollArea::vertical()
            .id_salt(("split_write_scroll", id, editor))
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let b = self.buffers.get_mut(id).unwrap();
                let out = egui::TextEdit::multiline(&mut b.text)
                    .id(editor)
                    .frame(false)
                    .desired_width(ui.available_width())
                    .desired_rows(20)
                    .layouter(&mut layouter)
                    .show(ui);
                // Toolbar slice: a press on the toolbar keeps the keyboard.
                self.editing_toolbar.keep_focus(&ctx, editor);
                out.response.widget_info(|| {
                    egui::WidgetInfo::labeled(egui::WidgetType::TextEdit, true, name)
                });
                let actions = self.widgets_after(ui, &widgets, &out); // Preview slice.
                                                                      // Toolbar slice: focus kept, the brush, Following and Floating.
                self.toolbar_after(ui, id, editor, &out);
                self.vim_after(ui, vim, &out); // Vim slice.
                (out, ui.painter().clone(), actions)
            });
        let (mut out, painter, actions) = shown.inner;
        if out.response.changed() {
            self.last_edit = Instant::now();
            self.editor_activity = self.editor_activity.wrapping_add(1);
            if self.current.as_deref() == Some(id) {
                self.reader_cache = None;
            }
        }
        // ⌥-click adds a caret; Tab stays in lists.
        self.after_editing_in(&ctx, id, editor, focused, prior, &mut out);
        if multi.is_some() {
            self.follow_multi_in(&ctx, id, editor, multi_before, &out);
            if let Some(m) = super::multi::load_in(&ctx, id, editor) {
                let text = &out.galley.job.text;
                for r in m
                    .extra
                    .iter()
                    .filter(|r| r.is_empty() && r.start <= text.len())
                {
                    let chars = text[..r.start].chars().count();
                    let at = out
                        .galley
                        .pos_from_ccursor(egui::text::CCursor::new(chars))
                        .translate(out.galley_pos.to_vec2());
                    painter.line_segment(
                        [at.center_top(), at.center_bottom()],
                        egui::Stroke::new(2.0, theme::blue()),
                    );
                }
            }
        }
        self.finish_widgets(&ctx, id, editor, actions); // Preview slice.
    }
}
