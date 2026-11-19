use super::*;
use std::fs;

fn folder(count: usize) -> tempfile::TempDir {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(".test-work");
    assert!(root.is_dir());
    let dir = tempfile::tempdir_in(root).unwrap();
    for index in 0..count {
        fs::write(
            dir.path().join(format!("Note {index:03}.md")),
            format!("# Note {index:03}\n\nOriginal text {index}.\n"),
        )
        .unwrap();
    }
    dir
}
fn receive(app: &mut NoteLabApp, ctx: &egui::Context) {
    let event = app.rx.recv_timeout(Duration::from_secs(10)).unwrap();
    app.tx.send(event).unwrap();
    app.last_edit = Instant::now();
    app.last_refresh = Instant::now();
    app.poll(ctx);
}
fn open(app: &mut NoteLabApp, ctx: &egui::Context, dir: &std::path::Path) {
    app.open(ctx, dir.into(), DraftCheckpoint::default());
    while app.busy.is_some() {
        receive(app, ctx);
    }
    assert_eq!(app.vault.as_ref().unwrap().root(), dir);
}
fn setup(count: usize) -> (tempfile::TempDir, NoteLabApp, egui::Context, Vec<String>) {
    let dir = folder(count);
    let ctx = egui::Context::default();
    let mut app = NoteLabApp::empty();
    open(&mut app, &ctx, dir.path());
    let ids = app
        .snapshot
        .as_ref()
        .unwrap()
        .notes
        .iter()
        .map(|n| n.id.clone())
        .collect();
    (dir, app, ctx, ids)
}
fn flush(app: &mut NoteLabApp) {
    if let Some(request) = app.pin_request() {
        let receipt = request.run();
        app.pins_saved(receipt);
    }
}

#[test]
fn newer_reorder_and_removal_win_over_queued_writes_without_losing_drafts_or_busy_state() {
    let (dir, mut app, _ctx, ids) = setup(2);
    let original = fs::read_to_string(dir.path().join("Note 000.md")).unwrap();
    app.buffers
        .get_mut(&ids[0])
        .unwrap()
        .text
        .push_str("Unsaved writing.");
    app.change_pin(PinAction::Toggle(ids[0].clone()));
    let older = app.pin_request().unwrap();
    app.change_pin(PinAction::Toggle(ids[1].clone()));
    app.change_pin(PinAction::Move(ids[1].clone(), true));
    app.change_pin(PinAction::Remove(ids[0].clone()));
    let latest = app.pin_request().unwrap();
    app.busy = Some("Saving a note".into());
    app.change_pin(PinAction::Remove(ids[1].clone()));
    app.pins_saved(latest.run());
    app.pins_saved(older.run());
    assert_eq!(app.pin_ids(), [ids[1].clone()]);
    assert_eq!(
        app.vault
            .as_ref()
            .unwrap()
            .pinned_notes()
            .unwrap()
            .settings
            .ids,
        app.pin_ids()
    );
    assert_eq!(app.pin_session.as_ref().unwrap().status(), "Saved");
    assert_eq!(app.busy.as_deref(), Some("Saving a note"));
    assert!(app.buffers[&ids[0]].dirty());
    assert_eq!(
        fs::read_to_string(dir.path().join("Note 000.md")).unwrap(),
        original
    );
}

#[test]
fn switching_notebooks_flushes_pins_and_rejects_old_receipts() {
    let (a, mut app, ctx, ids) = setup(2);
    let b = folder(1);
    app.change_pin(PinAction::Toggle(ids[1].clone()));
    let old = app.pin_request().unwrap();
    app.pin_manager = true;
    open(&mut app, &ctx, b.path());
    assert!(app.pin_ids().is_empty());
    assert!(!app.pin_manager);
    app.pins_saved(old.run());
    assert!(app.pin_ids().is_empty());
    assert_eq!(
        Vault::open(a.path())
            .unwrap()
            .pinned_notes()
            .unwrap()
            .settings
            .ids,
        [ids[1].clone()]
    );
    assert!(!b.path().join(".note-lab/pinned-notes.json").exists());
    open(&mut app, &ctx, a.path());
    assert_eq!(app.pin_ids(), [ids[1].clone()]);
}

#[test]
fn normal_exit_flushes_pins_and_keeps_unsaved_markdown_in_recovery() {
    let (dir, mut app, _ctx, ids) = setup(1);
    app.change_pin(PinAction::Toggle(ids[0].clone()));
    app.buffers
        .get_mut(&ids[0])
        .unwrap()
        .text
        .push_str("Unsaved exit writing.");
    eframe::App::on_exit(&mut app);
    let vault = Vault::open(dir.path()).unwrap();
    assert_eq!(vault.pinned_notes().unwrap().settings.ids, ids);
    assert!(vault
        .recovery_drafts()
        .unwrap()
        .iter()
        .any(|d| d.text.ends_with("Unsaved exit writing.")));
    assert!(!fs::read_to_string(dir.path().join("Note 000.md"))
        .unwrap()
        .contains("Unsaved"));
}

#[test]
fn external_conflicts_and_invalid_files_preserve_local_pins_and_original_metadata() {
    let (dir, mut app, ctx, ids) = setup(2);
    app.change_pin(PinAction::Toggle(ids[0].clone()));
    let other = crate::pins::PinnedNotes {
        ids: vec![ids[1].clone()],
    };
    app.vault
        .as_ref()
        .unwrap()
        .save_pinned_notes(None, &other)
        .unwrap();
    flush(&mut app);
    assert_eq!(app.pin_ids(), [ids[0].clone()]);
    assert_eq!(app.pin_session.as_ref().unwrap().status(), "Not saved");
    assert!(app.notice.as_ref().unwrap().contains("not saved"));
    assert_eq!(
        app.vault.as_ref().unwrap().pinned_notes().unwrap().settings,
        other
    );
    let path = dir.path().join(".note-lab/pinned-notes.json");
    fs::write(&path, "{future broken}").unwrap();
    open(&mut app, &ctx, dir.path());
    assert!(app.pin_session.as_ref().unwrap().error.is_some());
    app.change_pin(PinAction::Toggle(ids[0].clone()));
    assert!(app.pin_request().is_none());
    assert_eq!(fs::read_to_string(&path).unwrap(), "{future broken}");
}

struct Harness {
    app: NoteLabApp,
    ctx: egui::Context,
    time: f64,
    output: egui::FullOutput,
}
impl Harness {
    fn new(app: NoteLabApp, ctx: egui::Context) -> Self {
        NoteLabApp::configure_style(&ctx);
        ctx.enable_accesskit();
        let mut h = Self {
            app,
            ctx,
            time: 0.0,
            output: Default::default(),
        };
        h.settle();
        h
    }
    fn frame(&mut self, events: Vec<egui::Event>) {
        self.time += 0.5;
        self.output = self.ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    Vec2::new(760.0, 520.0),
                )),
                time: Some(self.time),
                focused: true,
                events,
                ..Default::default()
            },
            |ctx| {
                self.app.toolbar(ctx);
                self.app.status(ctx);
                self.app.navigation(ctx);
                self.app.document(ctx);
                self.app.pin_dialog(ctx);
            },
        );
    }
    fn settle(&mut self) {
        for _ in 0..4 {
            self.frame(vec![]);
        }
    }
    fn rects(&self, text: &str) -> Vec<egui::Rect> {
        fn visit(shape: &egui::Shape, clip: egui::Rect, text: &str, out: &mut Vec<egui::Rect>) {
            match shape {
                egui::Shape::Text(t) if t.galley.job.text == text => {
                    let rect = t.galley.mesh_bounds.translate(t.pos.to_vec2());
                    if clip.expand(1.0).contains_rect(rect) {
                        out.push(rect);
                    }
                }
                egui::Shape::Vec(shapes) => {
                    for s in shapes {
                        visit(s, clip, text, out)
                    }
                }
                _ => {}
            }
        }
        let mut out = vec![];
        for s in &self.output.shapes {
            visit(&s.shape, s.clip_rect, text, &mut out);
        }
        out
    }
    fn visible(&self, text: &str, index: usize) -> egui::Rect {
        let rect = *self
            .rects(text)
            .get(index)
            .unwrap_or_else(|| panic!("Missing {text} {index}"));
        assert!(
            egui::Rect::from_min_size(egui::Pos2::ZERO, Vec2::new(760.0, 520.0))
                .contains_rect(rect),
            "{text}: {rect:?}"
        );
        rect
    }
    fn click(&mut self, text: &str, index: usize) {
        let pos = self.visible(text, index).center();
        let event = |pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        self.frame(vec![egui::Event::PointerMoved(pos), event(true)]);
        self.frame(vec![event(false)]);
        self.settle();
    }
}

#[test]
fn real_pin_arrange_reorder_and_remove_controls_work_at_minimum_window_size() {
    let (_dir, app, ctx, ids) = setup(3);
    let mut h = Harness::new(app, ctx);
    h.click("Pin", 0);
    assert_eq!(h.app.pin_ids(), [ids[0].clone()]);
    h.app.select(&ids[1]);
    h.settle();
    h.click("Pin", 0);
    assert_eq!(h.app.pin_ids(), [ids[0].clone(), ids[1].clone()]);
    h.click("Arrange…", 0);
    assert!(h.app.pin_manager);
    h.visible("Done", 0);
    h.click("Down", 0);
    assert_eq!(h.app.pin_ids(), [ids[1].clone(), ids[0].clone()]);
    h.click("Remove", 0);
    assert_eq!(h.app.pin_ids(), [ids[0].clone()]);
    h.click("Done", 0);
    assert!(!h.app.pin_manager);
    h.visible("Open folder…", 0);
    flush(&mut h.app);
    assert_eq!(
        h.app
            .vault
            .as_ref()
            .unwrap()
            .pinned_notes()
            .unwrap()
            .settings
            .ids,
        [ids[0].clone()]
    );
}

#[test]
fn virtualized_note_reveal_accounts_for_pinned_headers_and_keeps_footer_visible() {
    let (_dir, mut app, ctx, ids) = setup(400);
    app.change_pin(PinAction::Toggle(ids[0].clone()));
    app.change_pin(PinAction::Toggle(ids[1].clone()));
    let mut h = Harness::new(app, ctx);
    h.app.select(&ids[399]);
    h.settle();
    let rects = h.rects("Note 399");
    assert!(rects.iter().any(|r| r.left() < 225.0 && r.bottom() < 520.0));
    assert!(h.rects("Note 000").iter().all(|r| r.left() >= 225.0));
    h.visible("Open folder…", 0);
    h.visible("New notebook…", 0);
    h.app.select(&ids[0]);
    h.settle();
    h.visible("Arrange…", 0);
    assert!(h.rects("Note 000").iter().any(|r| r.left() < 225.0));
}

#[test]
fn missing_pins_remain_removable_and_long_pin_lists_keep_dialog_actions_visible() {
    let (_dir, mut app, ctx, _ids) = setup(1);
    let pins = crate::pins::PinnedNotes {
        ids: (0..256).map(|_| uuid::Uuid::new_v4().to_string()).collect(),
    };
    app.pin_session.as_mut().unwrap().observe(pins);
    app.pin_manager = true;
    let mut h = Harness::new(app, ctx);
    h.visible("Done", 0);
    h.visible("Note unavailable", 0);
    h.click("Remove", 0);
    assert_eq!(h.app.pin_ids().len(), 255);
    h.visible("Done", 0);
    h.click("Done", 0);
    assert!(!h.app.pin_manager);
}
