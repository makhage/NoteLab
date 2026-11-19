//! Review retained Markdown without replacing the editor until a guarded restore succeeds.
use super::chrome::{self, Action, Role};
use super::*;
use crate::storage::{HistoryEntry, HistoryVersion};
use std::{
    ops::Range,
    time::{SystemTime, UNIX_EPOCH},
};

const COPIES_PER_PAGE: usize = 8;
const PREVIEW_BYTES: usize = 16 * 1024;
pub(super) struct HistoryView {
    key: String,
    note_id: String,
    path: String,
    expected_revision: String,
    entries: Vec<HistoryEntry>,
    selected: Option<HistoryVersion>,
    list_page: usize,
    text_page: usize,
    error: Option<String>,
}
pub(super) enum HistoryEvent {
    Listed {
        key: String,
        result: crate::Result<Vec<HistoryEntry>>,
    },
    Read {
        key: String,
        result: crate::Result<HistoryVersion>,
    },
    Restored {
        key: String,
        id: String,
        submitted_text: String,
        result: crate::Result<(Note, Snapshot)>,
    },
}
fn preview_range(text: &str, page: usize) -> Range<usize> {
    let mut start = (page.saturating_mul(PREVIEW_BYTES)).min(text.len());
    let mut end = (page.saturating_add(1).saturating_mul(PREVIEW_BYTES)).min(text.len());
    while !text.is_char_boundary(start) {
        start -= 1;
    }
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    start..end
}
pub(super) fn kept_time(seconds: Option<u64>) -> String {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let Some(seconds) = seconds.filter(|s| *s <= now) else {
        return "Copy time unavailable".into();
    };
    let age = now - seconds;
    if age < 60 {
        "Kept just now".into()
    } else if age < 3600 {
        format!("Kept {} min ago", age / 60)
    } else if age < 86400 {
        format!("Kept {} h ago", age / 3600)
    } else {
        format!("Kept {} d ago", age / 86400)
    }
}
impl NoteLabApp {
    pub(super) fn show_history(&mut self, ctx: &egui::Context) {
        if self.busy.is_some() {
            return;
        }
        let Some(vault) = self.vault.clone() else {
            return;
        };
        let Some(buffer) = self.current.as_ref().and_then(|id| self.buffers.get(id)) else {
            return;
        };
        let id = buffer.note_id.clone();
        let key = uuid::Uuid::new_v4().to_string();
        self.history = Some(HistoryView {
            key: key.clone(),
            note_id: id.clone(),
            path: buffer.path.clone(),
            expected_revision: buffer.base_revision.clone(),
            entries: vec![],
            selected: None,
            list_page: 0,
            text_page: 0,
            error: None,
        });
        self.job(ctx, "Loading saved history", move || {
            AppEvent::History(HistoryEvent::Listed {
                key,
                result: vault.history_versions(&id),
            })
        });
    }
    fn read_history(&mut self, ctx: &egui::Context, revision: String) {
        if self.busy.is_some() {
            return;
        }
        let (Some(vault), Some(view)) = (self.vault.clone(), self.history.as_mut()) else {
            return;
        };
        view.selected = None;
        view.error = None;
        view.text_page = 0;
        let id = view.note_id.clone();
        let key = view.key.clone();
        self.job(ctx, "Loading saved version", move || {
            AppEvent::History(HistoryEvent::Read {
                key,
                result: vault.read_history_version(&id, &revision),
            })
        });
    }
    fn history_restore_reason(&self) -> Option<&'static str> {
        let view = self.history.as_ref()?;
        let Some(buffer) = self.buffers.get(&view.note_id) else {
            return Some("The note is no longer open. Close history and open it again.");
        };
        if buffer.dirty() {
            return Some("Close history and save your writing before restoring, or create a new note from this version.");
        }
        if buffer.conflict || buffer.base_revision != view.expected_revision {
            return Some("The note changed since history opened. Close and reopen history to review it again.");
        }
        if view
            .selected
            .as_ref()
            .is_some_and(|v| v.text == buffer.text)
        {
            return Some("This version already matches the current note.");
        }
        None
    }
    fn restore_history(&mut self, ctx: &egui::Context) {
        if self.busy.is_some() || self.history_restore_reason().is_some() {
            return;
        }
        let (Some(vault), Some(view)) = (self.vault.clone(), self.history.as_ref()) else {
            return;
        };
        let Some(version) = &view.selected else {
            return;
        };
        let id = view.note_id.clone();
        let revision = version.revision.clone();
        let expected = view.expected_revision.clone();
        let key = view.key.clone();
        let submitted_text = self.buffers[&id].text.clone();
        self.job(ctx, "Restoring saved version", move || {
            AppEvent::History(HistoryEvent::Restored {
                key,
                result: vault.restore_history(&id, &revision, &expected),
                id,
                submitted_text,
            })
        });
    }
    pub(super) fn history_event(&mut self, event: HistoryEvent) {
        match event {
            HistoryEvent::Listed { key, result } => {
                if let Some(view) = self.history.as_mut().filter(|v| v.key == key) {
                    match result {
                        Ok(entries) => view.entries = entries,
                        Err(e) => view.error = Some(e.to_string()),
                    }
                }
            }
            HistoryEvent::Read { key, result } => {
                if let Some(view) = self.history.as_mut().filter(|v| v.key == key) {
                    match result {
                        Ok(version) => view.selected = Some(version),
                        Err(e) => view.error = Some(e.to_string()),
                    }
                }
            }
            HistoryEvent::Restored {
                key,
                id,
                submitted_text,
                result,
            } => match result {
                Ok((note, snapshot)) => {
                    let mut newer = false;
                    if let Some(buffer) = self.buffers.get_mut(&id) {
                        if buffer.text == submitted_text {
                            *buffer = EditBuffer::from_note(&note);
                        } else {
                            buffer.saved(&note);
                            newer = buffer.dirty();
                        }
                    }
                    self.apply_snapshot(snapshot);
                    self.reader_cache = None;
                    if self.history.as_ref().is_some_and(|v| v.key == key) {
                        self.history = None;
                    }
                    self.notice = Some(
                        if newer {
                            "Version restored. Newer writing remains in the editor."
                        } else {
                            "Version restored. The replaced contents remain in saved history."
                        }
                        .into(),
                    );
                }
                Err(error) => {
                    if let Some(view) = self.history.as_mut().filter(|v| v.key == key) {
                        view.error = Some(error.to_string());
                    } else {
                        self.notice = Some(format!("Could not restore saved version: {error}"));
                    }
                }
            },
        }
    }
    pub(super) fn history_dialog(&mut self, ctx: &egui::Context) {
        if self.leave.is_some() {
            return;
        }
        let reason = self.history_restore_reason();
        let Some(view) = self.history.as_mut() else {
            return;
        };
        let available = self.busy.is_none();
        let mut read = None;
        let mut restore = false;
        let mut copy = None;
        let mut close = false;
        let mut deleted = false;
        let response = chrome::modal(ctx, "saved_history", "Saved history", 720.0, |ui| {
            egui::ScrollArea::vertical()
                .id_salt("history_body")
                .max_height((ctx.screen_rect().height() - 230.0).max(120.0))
                .show(ui, |ui| {
                    ui.add(
                        egui::Label::new(RichText::new(&view.path).size(13.0).color(muted()))
                            .truncate(),
                    )
                    .on_hover_text(&view.path);
                    chrome::note(ui, "Previous contents kept before Note Lab saved a change.");
                    // Workflow slice: notes that are gone keep their copies too.
                    if ui
                        .add_enabled(available, Action::new("Deleted notes…").small())
                        .clicked()
                    {
                        deleted = true;
                    }
                    ui.add_space(10.0);
                    if let Some(error) = &view.error {
                        ui.label(RichText::new(error).size(13.0).color(red()));
                    }
                    if let Some(busy) = &self.busy {
                        ui.horizontal(|ui| {
                            ui.spinner();
                            chrome::note(ui, busy);
                        });
                    }
                    let pages = view.entries.len().div_ceil(COPIES_PER_PAGE).max(1);
                    view.list_page = view.list_page.min(pages - 1);
                    ui.spacing_mut().item_spacing.y = 2.0;
                    for entry in view
                        .entries
                        .iter()
                        .skip(view.list_page * COPIES_PER_PAGE)
                        .take(COPIES_PER_PAGE)
                    {
                        let selected = view
                            .selected
                            .as_ref()
                            .is_some_and(|v| v.revision == entry.revision);
                        let label = format!(
                            "{} · {} bytes",
                            kept_time(entry.retained_unix_seconds),
                            entry.bytes
                        );
                        let short: String = entry.revision.chars().take(12).collect();
                        let row = ui
                            .add_enabled_ui(available, |ui| {
                                chrome::list_row(ui, selected, &label, &format!("Revision {short}"))
                            })
                            .inner;
                        if row
                            .on_hover_text(format!("Revision {}", entry.revision))
                            .clicked()
                        {
                            read = Some(entry.revision.clone());
                        }
                    }
                    ui.spacing_mut().item_spacing.y = 6.0;
                    if pages > 1 {
                        ui.horizontal_wrapped(|ui| {
                            chrome::note(ui, &format!("Copies {} of {pages}", view.list_page + 1));
                            if ui
                                .add_enabled(
                                    available && view.list_page > 0,
                                    Action::new("Previous copies").small(),
                                )
                                .clicked()
                            {
                                view.list_page -= 1;
                            }
                            if ui
                                .add_enabled(
                                    available && view.list_page + 1 < pages,
                                    Action::new("Next copies").small(),
                                )
                                .clicked()
                            {
                                view.list_page += 1;
                            }
                        });
                    }
                    if view.entries.is_empty() && available && view.error.is_none() {
                        ui.label(RichText::new("No earlier contents are kept yet.").size(14.5));
                        chrome::note(ui, "A copy is kept when a saved note changes.");
                    }
                    if let Some(version) = &view.selected {
                        ui.add_space(12.0);
                        chrome::field_label(ui, "Saved Markdown");
                        let pages = version.text.len().div_ceil(PREVIEW_BYTES).max(1);
                        view.text_page = view.text_page.min(pages - 1);
                        if pages > 1 {
                            ui.horizontal_wrapped(|ui| {
                                chrome::note(
                                    ui,
                                    &format!("Text portion {} of {pages}", view.text_page + 1),
                                );
                                if ui
                                    .add_enabled(
                                        view.text_page > 0,
                                        Action::new("Previous text").small(),
                                    )
                                    .clicked()
                                {
                                    view.text_page -= 1;
                                }
                                if ui
                                    .add_enabled(
                                        view.text_page + 1 < pages,
                                        Action::new("Next text").small(),
                                    )
                                    .clicked()
                                {
                                    view.text_page += 1;
                                }
                            });
                        }
                        let mut preview =
                            &version.text[preview_range(&version.text, view.text_page)];
                        egui::Frame::NONE
                            .fill(rail())
                            .stroke(egui::Stroke::new(1.0, rule()))
                            .corner_radius(8)
                            .inner_margin(egui::Margin::same(10))
                            .show(ui, |ui| {
                                egui::ScrollArea::vertical()
                                    .id_salt(("history_text", &version.revision, view.text_page))
                                    .max_height(190.0)
                                    .show(ui, |ui| {
                                        ui.add(
                                            egui::TextEdit::multiline(&mut preview)
                                                .font(egui::TextStyle::Monospace)
                                                .frame(false)
                                                .desired_width(f32::INFINITY)
                                                .desired_rows(6),
                                        );
                                    });
                            });
                        if pages > 1 {
                            chrome::note(ui, "Restore and create use the complete saved version.");
                        }
                    } else if !view.entries.is_empty() {
                        ui.add_space(8.0);
                        chrome::note(ui, "Select a saved copy to read it.");
                    }
                });
            if view.selected.is_some() {
                if let Some(reason) = reason {
                    ui.add_space(8.0);
                    chrome::note(ui, reason);
                }
            }
            chrome::footer(ui, |ui| {
                if let Some(version) = &view.selected {
                    restore = ui
                        .add_enabled(
                            available && reason.is_none(),
                            Action::new("Restore this version").role(Role::Primary),
                        )
                        .clicked();
                    if ui
                        .add_enabled(available, Action::new("Create a new note from version…"))
                        .clicked()
                    {
                        copy = Some(version.text.clone());
                    }
                    ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                        close = ui.add(Action::new("Close").role(Role::Quiet)).clicked();
                    });
                } else {
                    close = ui.add(Action::new("Close")).clicked();
                }
            });
        });
        if close || response.should_close() {
            self.history = None;
            return;
        }
        if deleted {
            self.show_deleted_history(ctx);
            return;
        }
        if let Some(revision) = read {
            self.read_history(ctx, revision);
        }
        if restore {
            self.restore_history(ctx);
        }
        if let Some(text) = copy {
            self.history = None;
            self.show_new(Some(text), None, None);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn notebook(original: &str) -> (tempfile::TempDir, NoteLabApp, egui::Context, Note) {
        let base = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(".test-work");
        assert!(base.parent().unwrap().is_dir());
        fs::create_dir_all(&base).unwrap();
        let dir = tempfile::tempdir_in(base).unwrap();
        fs::write(dir.path().join("A.md"), original).unwrap();
        let vault = Vault::open(dir.path()).unwrap();
        let original = vault.snapshot().unwrap().notes.remove(0);
        let (_, snapshot) = vault
            .save_and_snapshot(
                &original.id,
                &original.revision,
                "# Current\n\nCurrent saved writing",
            )
            .unwrap();
        let mut app = NoteLabApp::empty();
        app.vault = Some(vault);
        app.apply_snapshot(snapshot);
        app.select(&original.id);
        (dir, app, egui::Context::default(), original)
    }
    fn receive(app: &mut NoteLabApp, ctx: &egui::Context) {
        let event = app.rx.recv_timeout(Duration::from_secs(10)).unwrap();
        app.tx.send(event).unwrap();
        app.last_edit = Instant::now();
        app.last_refresh = Instant::now();
        app.poll(ctx);
    }
    fn frame(
        app: &mut NoteLabApp,
        ctx: &egui::Context,
        events: Vec<egui::Event>,
    ) -> egui::FullOutput {
        ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    Vec2::new(760.0, 520.0),
                )),
                focused: true,
                events,
                ..Default::default()
            },
            |ctx| {
                app.shortcuts(ctx);
                app.navigation(ctx);
                app.document(ctx);
                app.history_dialog(ctx);
                app.new_dialog(ctx);
            },
        )
    }
    fn text_rect(output: &egui::FullOutput, starts: &str) -> egui::Rect {
        fn find(shape: &egui::Shape, text: &str) -> Option<egui::Rect> {
            match shape {
                egui::Shape::Vec(shapes) => shapes.iter().find_map(|s| find(s, text)),
                egui::Shape::Text(t) if t.galley.text().starts_with(text) => {
                    Some(egui::Rect::from_min_size(t.pos, t.galley.size()))
                }
                _ => None,
            }
        }
        output
            .shapes
            .iter()
            .find_map(|s| find(&s.shape, starts))
            .unwrap_or_else(|| {
                fn texts(shape: &egui::Shape, out: &mut Vec<String>) {
                    match shape {
                        egui::Shape::Vec(children) => {
                            for s in children {
                                texts(s, out);
                            }
                        }
                        egui::Shape::Text(t) => out.push(t.galley.text().into()),
                        _ => {}
                    }
                }
                let mut painted = vec![];
                for s in &output.shapes {
                    texts(&s.shape, &mut painted);
                }
                panic!("Missing text {starts}. Painted: {painted:?}")
            })
    }
    fn click(app: &mut NoteLabApp, ctx: &egui::Context, text: &str) {
        frame(app, ctx, vec![]);
        let output = frame(app, ctx, vec![]);
        let rect = text_rect(&output, text);
        assert!(
            egui::Rect::from_min_size(egui::Pos2::ZERO, Vec2::new(760.0, 520.0))
                .contains_rect(rect),
            "control visible at minimum size: {text} {rect:?}"
        );
        for pressed in [true, false] {
            frame(
                app,
                ctx,
                vec![
                    egui::Event::PointerMoved(rect.center()),
                    egui::Event::PointerButton {
                        pos: rect.center(),
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
            );
        }
    }
    fn preview(app: &mut NoteLabApp, ctx: &egui::Context, original: &Note) {
        app.show_history(ctx);
        receive(app, ctx);
        app.read_history(ctx, original.revision.clone());
        receive(app, ctx);
    }
    #[test]
    fn headless_history_preview_and_restore_fit_the_minimum_window() {
        let (dir, mut app, ctx, original) = notebook("# Earlier\n\nCafé 🌳\r\n");
        click(&mut app, &ctx, "History…");
        receive(&mut app, &ctx);
        assert_eq!(app.history.as_ref().unwrap().entries.len(), 1);
        click(&mut app, &ctx, "Kept");
        receive(&mut app, &ctx);
        assert_eq!(
            app.history
                .as_ref()
                .unwrap()
                .selected
                .as_ref()
                .unwrap()
                .text,
            original.text
        );
        click(&mut app, &ctx, "Restore this version");
        receive(&mut app, &ctx);
        assert!(app.history.is_none());
        assert_eq!(app.buffers[&original.id].text, original.text);
        assert!(!app.buffers[&original.id].dirty());
        assert_eq!(
            fs::read_to_string(dir.path().join("A.md")).unwrap(),
            original.text
        );
    }
    #[test]
    fn dirty_writing_is_not_autosaved_or_replaced_while_history_is_reviewed() {
        let (dir, mut app, ctx, original) = notebook("# Earlier\n\nSaved copy");
        app.buffers.get_mut(&original.id).unwrap().text = "Unsaved writing to keep".into();
        preview(&mut app, &ctx, &original);
        app.last_edit = Instant::now() - Duration::from_secs(3);
        app.poll(&ctx);
        assert!(app.busy.is_none());
        assert!(app
            .history_restore_reason()
            .unwrap()
            .contains("save your writing"));
        app.restore_history(&ctx);
        assert!(app.busy.is_none());
        click(&mut app, &ctx, "Create a new note from version…");
        assert!(app.history.is_none());
        let new = app.new_note.as_mut().unwrap();
        assert_eq!(new.text.as_deref(), Some(original.text.as_str()));
        assert!(new.copy_of.is_none() && new.draft.is_none());
        new.path = "Recovered copy".into();
        frame(&mut app, &ctx, vec![]);
        click(&mut app, &ctx, "Create note");
        receive(&mut app, &ctx);
        assert_eq!(
            fs::read_to_string(dir.path().join("Recovered copy.md")).unwrap(),
            original.text
        );
        assert_eq!(app.buffers[&original.id].text, "Unsaved writing to keep");
        assert!(app.buffers[&original.id].dirty());
        assert_eq!(
            fs::read_to_string(dir.path().join("A.md")).unwrap(),
            "# Current\n\nCurrent saved writing"
        );
    }
    #[test]
    fn typing_during_restore_survives_and_the_replaced_disk_version_is_retained() {
        let (dir, mut app, ctx, original) = notebook("Original");
        preview(&mut app, &ctx, &original);
        let previous = app.buffers[&original.id].base_revision.clone();
        let gate = app.io_gate.clone();
        let held = gate.lock().unwrap();
        app.restore_history(&ctx);
        app.buffers.get_mut(&original.id).unwrap().text = "New typing during restore".into();
        drop(held);
        receive(&mut app, &ctx);
        assert_eq!(
            fs::read_to_string(dir.path().join("A.md")).unwrap(),
            original.text
        );
        let b = &app.buffers[&original.id];
        assert_eq!(b.text, "New typing during restore");
        assert!(b.dirty());
        assert_eq!(b.base_revision, original.revision);
        assert_eq!(
            app.vault
                .as_ref()
                .unwrap()
                .read_history_version(&original.id, &previous)
                .unwrap()
                .text,
            "# Current\n\nCurrent saved writing"
        );
    }
    #[test]
    fn stale_restore_reports_the_conflict_without_using_the_preview_to_overwrite_it() {
        let (dir, mut app, ctx, original) = notebook("Original");
        preview(&mut app, &ctx, &original);
        fs::write(dir.path().join("A.md"), "External update").unwrap();
        app.restore_history(&ctx);
        receive(&mut app, &ctx);
        assert!(app
            .history
            .as_ref()
            .unwrap()
            .error
            .as_ref()
            .unwrap()
            .contains("changed on disk"));
        assert_eq!(
            fs::read_to_string(dir.path().join("A.md")).unwrap(),
            "External update"
        );
        assert_eq!(
            app.buffers[&original.id].text,
            "# Current\n\nCurrent saved writing"
        );
        app.apply_snapshot(app.vault.as_ref().unwrap().snapshot().unwrap());
        assert!(app
            .history_restore_reason()
            .unwrap()
            .contains("changed since history opened"));
        app.restore_history(&ctx);
        assert!(app.busy.is_none());
    }
    #[test]
    fn dismissed_or_old_requests_cannot_reopen_or_replace_a_history_preview() {
        let (_dir, mut app, ctx, original) = notebook("Original");
        app.show_history(&ctx);
        let old = app.history.as_ref().unwrap().key.clone();
        app.history = None;
        receive(&mut app, &ctx);
        assert!(app.history.is_none());
        app.show_history(&ctx);
        receive(&mut app, &ctx);
        let current = app.history.as_ref().unwrap().key.clone();
        assert_ne!(old, current);
        let version = app
            .vault
            .as_ref()
            .unwrap()
            .read_history_version(&original.id, &original.revision)
            .unwrap();
        app.history_event(HistoryEvent::Read {
            key: old,
            result: Ok(version),
        });
        assert!(app.history.as_ref().unwrap().selected.is_none());
        app.read_history(&ctx, original.revision);
        app.history = None;
        receive(&mut app, &ctx);
        assert!(app.history.is_none());
    }
    #[test]
    fn paged_preview_preserves_every_utf8_byte_and_copy_uses_the_complete_version() {
        for text in [
            String::new(),
            "🌳é".repeat(10000),
            "x".repeat(PREVIEW_BYTES),
            "x".repeat(PREVIEW_BYTES - 1) + "🌳",
        ] {
            let pages = text.len().div_ceil(PREVIEW_BYTES).max(1);
            let joined: String = (0..pages).map(|p| &text[preview_range(&text, p)]).collect();
            assert_eq!(joined, text);
        }
        let text = "# Long copy\n\n".to_owned() + &"🌳é".repeat(10000);
        let (_dir, mut app, ctx, original) = notebook(&text);
        preview(&mut app, &ctx, &original);
        app.history.as_mut().unwrap().text_page = 2;
        let selected = app.history.as_ref().unwrap().selected.as_ref().unwrap();
        assert_eq!(selected.text, text);
        assert!(preview_range(&selected.text, 2).len() <= PREVIEW_BYTES + 3);
        // Opening the copy dialog is independent of the displayed text portion.
        let full = selected.text.clone();
        app.history = None;
        app.show_new(Some(full), None, None);
        assert_eq!(
            app.new_note.as_ref().unwrap().text.as_deref(),
            Some(text.as_str())
        );
    }
}
