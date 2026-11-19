use super::*;
use std::fs;

struct Creation {
    dir: tempfile::TempDir,
    app: NoteLabApp,
    ctx: egui::Context,
    source: String,
    other: String,
}
impl Creation {
    fn new() -> Self {
        let parent = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(".test-work");
        let dir = tempfile::tempdir_in(parent).unwrap();
        fs::write(dir.path().join("A.md"), "# Source\n\nOriginal café.").unwrap();
        fs::write(dir.path().join("B.md"), "# Other\n\nKeep this file.").unwrap();
        let vault = Vault::open(dir.path()).unwrap();
        let snapshot = vault.snapshot().unwrap();
        let source = snapshot
            .notes
            .iter()
            .find(|n| n.path == "A.md")
            .unwrap()
            .id
            .clone();
        let other = snapshot
            .notes
            .iter()
            .find(|n| n.path == "B.md")
            .unwrap()
            .id
            .clone();
        let mut app = NoteLabApp::empty();
        app.vault = Some(vault);
        app.apply_snapshot(snapshot);
        app.select(&source);
        let ctx = egui::Context::default();
        ctx.set_os(egui::os::OperatingSystem::Mac);
        NoteLabApp::configure_style(&ctx);
        Self {
            dir,
            app,
            ctx,
            source,
            other,
        }
    }
    fn start(&mut self, name: &str) {
        self.app.show_new(None, None, None);
        self.app.new_note.as_mut().unwrap().path = name.into();
        self.app.start_note_creation(&self.ctx);
        assert!(self.app.busy.is_some());
    }
    fn event(&self) -> AppEvent {
        self.app.rx.recv_timeout(Duration::from_secs(10)).unwrap()
    }
    fn deliver(&mut self, event: AppEvent) {
        self.app.last_edit = Instant::now();
        self.app.last_refresh = Instant::now();
        self.app.tx.send(event).unwrap();
        self.app.poll(&self.ctx);
    }
    fn finish(&mut self) {
        let event = self.event();
        self.deliver(event);
    }
}

#[test]
fn cancelled_dialog_keeps_created_file_without_moving_current_note() {
    let mut c = Creation::new();
    let gate = c.app.io_gate.clone();
    let held = gate.lock().unwrap();
    c.start("Created");
    assert!(!c.dir.path().join("Created.md").exists());
    c.app.new_note = None;
    drop(held);
    c.finish();
    assert_eq!(c.app.current.as_ref(), Some(&c.source));
    assert_eq!(c.app.mode, Mode::Read);
    assert!(c.app.new_note.is_none());
    assert!(c.app.busy.is_none());
    assert_eq!(
        fs::read_to_string(c.dir.path().join("Created.md")).unwrap(),
        "# Created\n\n"
    );
    assert!(c
        .app
        .snapshot
        .as_ref()
        .unwrap()
        .notes
        .iter()
        .any(|n| n.path == "Created.md"));
    assert!(c.app.notice.as_ref().unwrap().contains("Created.md"));
}

#[test]
fn replaced_or_edited_form_survives_old_success_and_can_create_its_own_note() {
    for replace in [false, true] {
        let mut c = Creation::new();
        c.start("First");
        let event = c.event();
        if replace {
            c.app.show_new(None, None, None);
        }
        c.app.new_note.as_mut().unwrap().path = "Second".into();
        let key = c.app.new_note.as_ref().unwrap().key.clone();
        c.deliver(event);
        assert_eq!(c.app.current.as_ref(), Some(&c.source));
        let form = c.app.new_note.as_ref().unwrap();
        assert_eq!(form.key, key);
        assert_eq!(form.path, "Second");
        assert!(form.error.is_none());
        c.app.start_note_creation(&c.ctx);
        c.finish();
        assert_eq!(
            c.app.buffers[c.app.current.as_ref().unwrap()].path,
            "Second.md"
        );
        assert!(c.app.new_note.is_none());
        assert!(c.dir.path().join("First.md").exists());
    }
}

#[test]
fn navigation_newer_typing_view_changes_and_new_modal_prevent_focus_stealing() {
    for change in 0..5 {
        let mut c = Creation::new();
        c.start("Created");
        let event = c.event();
        match change {
            0 => c.app.select(&c.other),
            1 => {
                c.app.select(&c.other);
                c.app.select(&c.source);
            }
            2 => c
                .app
                .buffers
                .get_mut(&c.source)
                .unwrap()
                .text
                .push_str("\nNew 🌳 writing."),
            3 => c.app.mode = Mode::Write,
            _ => c.app.show_search(),
        }
        let current = c.app.current.clone();
        let text = c.app.buffers[&c.source].text.clone();
        let mode = c.app.mode;
        c.deliver(event);
        assert_eq!(c.app.current, current);
        assert_eq!(c.app.mode, mode);
        assert_eq!(c.app.buffers[&c.source].text, text);
        assert!(c.app.new_note.is_none());
        assert_eq!(
            fs::read_to_string(c.dir.path().join("A.md")).unwrap(),
            "# Source\n\nOriginal café."
        );
        assert!(c.dir.path().join("Created.md").exists());
        if change == 4 {
            assert!(c.app.search_open);
        }
    }
}

#[test]
fn failed_creation_updates_only_matching_form_and_preserves_existing_file() {
    let mut c = Creation::new();
    c.start("B");
    c.finish();
    assert!(c.app.new_note.as_ref().unwrap().error.is_some());
    assert_eq!(c.app.current.as_ref(), Some(&c.source));
    c.app.new_note.as_mut().unwrap().path = "../Outside".into();
    c.app.start_note_creation(&c.ctx);
    let event = c.event();
    c.app.show_new(None, None, None);
    c.app.new_note.as_mut().unwrap().path = "New plan".into();
    c.deliver(event);
    let form = c.app.new_note.as_ref().unwrap();
    assert_eq!(form.path, "New plan");
    assert!(form.error.is_none());
    assert!(c.app.notice.as_ref().unwrap().contains("Could not create"));
    assert_eq!(
        fs::read_to_string(c.dir.path().join("B.md")).unwrap(),
        "# Other\n\nKeep this file."
    );
    assert!(c.app.busy.is_none());
}

#[test]
fn late_receipts_cannot_retire_a_newer_creation_or_replace_its_dialog() {
    let mut c = Creation::new();
    c.start("First");
    let event = c.event();
    let request = if let AppEvent::Created { request, .. } = &event {
        request.clone()
    } else {
        panic!("expected creation")
    };
    c.deliver(event);
    c.start("Second");
    let newer = c.app.creation_inflight.clone();
    c.deliver(AppEvent::Created {
        request,
        result: Err(crate::Error::Invalid("Duplicate receipt".into())),
        copy_of: None,
        cleanup: DraftCleanup::default(),
    });
    assert!(c.app.busy.is_some());
    assert_eq!(c.app.creation_inflight, newer);
    assert_eq!(c.app.new_note.as_ref().unwrap().path, "Second");
    assert!(c.app.new_note.as_ref().unwrap().error.is_none());
    c.finish();
    assert_eq!(
        c.app.buffers[c.app.current.as_ref().unwrap()].path,
        "Second.md"
    );
}

#[test]
fn old_receipts_cannot_apply_after_opening_another_or_same_notebook_again() {
    for reopen_same in [false, true] {
        let mut c = Creation::new();
        c.start("Created");
        let event = c.event();
        let next = c.dir.path().join("Next");
        fs::create_dir(&next).unwrap();
        fs::write(next.join("Welcome.md"), "# New notebook").unwrap();
        let path = if reopen_same {
            c.dir.path().to_path_buf()
        } else {
            next
        };
        c.app.new_note = None;
        c.app.open(&c.ctx, path.clone(), DraftCheckpoint::default());
        c.finish();
        let before = c.app.snapshot.as_ref().unwrap().graph_revision.clone();
        let current = c.app.current.clone();
        c.app.busy = Some("New foreground request".into());
        c.deliver(event);
        assert_eq!(c.app.snapshot.as_ref().unwrap().graph_revision, before);
        assert_eq!(c.app.current, current);
        assert_eq!(c.app.vault.as_ref().unwrap().root(), path);
        assert_eq!(c.app.busy.as_deref(), Some("New foreground request"));
    }
}
