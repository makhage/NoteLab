use super::*;
use egui::text::{CCursor, CCursorRange};
use std::fs;

struct Walk {
    dir: tempfile::TempDir,
    app: NoteLabApp,
    ctx: egui::Context,
    output: egui::FullOutput,
    ids: Vec<String>,
    time: f64,
}
impl Walk {
    fn new() -> Self {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(".test-work");
        let dir = tempfile::tempdir_in(root).unwrap();
        for (path, text) in [
            ("Source.md", format!("# Source\n\nFirst source paragraph.\n\n[Jump within source](#late-source) and [Open reading](one/Reading.md#late-reading).\n\n{}\n## Late source\n\nA place to return.\n\n{}", "Source material.\n\n".repeat(50), "After the source.\n\n".repeat(20))),
            ("one/Reading.md", format!("# Reading\n\nFirst reading.\n\n{}\n## Late reading\n\nReading destination.\n\n{}", "Reading material.\n\n".repeat(50), "After the reading.\n\n".repeat(20))),
            ("two/Reading.md", "# Reading\n\nSecond reading.".into()),
        ] {
            let p=dir.path().join(path);
            fs::create_dir_all(p.parent().unwrap()).unwrap();
            fs::write(p,text).unwrap();
        }
        let vault = Vault::open(dir.path()).unwrap();
        let s = vault.snapshot().unwrap();
        let ids = ["Source.md", "one/Reading.md", "two/Reading.md"]
            .map(|p| s.notes.iter().find(|n| n.path == p).unwrap().id.clone())
            .to_vec();
        let mut app = NoteLabApp::empty();
        app.vault = Some(vault);
        app.apply_snapshot(s);
        app.select(&ids[0]);
        let ctx = egui::Context::default();
        ctx.set_os(egui::os::OperatingSystem::Mac);
        ctx.enable_accesskit();
        NoteLabApp::configure_style(&ctx);
        let mut w = Self {
            dir,
            app,
            ctx,
            output: Default::default(),
            ids,
            time: 0.0,
        };
        w.settle();
        w
    }
    fn frame(&mut self, events: Vec<egui::Event>, modifiers: egui::Modifiers) {
        self.time += 0.2;
        self.output = self.ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    Vec2::new(760.0, 520.0),
                )),
                time: Some(self.time),
                focused: true,
                events,
                modifiers,
                ..Default::default()
            },
            |ctx| {
                self.app.shortcuts(ctx);
                self.app.toolbar(ctx);
                self.app.status(ctx);
                if !self.app.focus {
                    self.app.navigation(ctx);
                }
                self.app.document(ctx);
            },
        );
    }
    fn settle(&mut self) {
        for _ in 0..5 {
            self.frame(vec![], egui::Modifiers::NONE);
        }
    }
    fn key(&mut self, key: egui::Key, modifiers: egui::Modifiers) {
        for pressed in [true, false] {
            self.frame(
                vec![egui::Event::Key {
                    key,
                    physical_key: None,
                    pressed,
                    repeat: false,
                    modifiers,
                }],
                modifiers,
            );
        }
        self.settle();
    }
    fn follow(&mut self, destination: &str) {
        self.app.follow_link(&reader::ReadLink {
            destination: destination.into(),
            wiki: false,
        });
        self.settle();
    }
    fn y(&self) -> f32 {
        let v = &self.app.trail.visits[self.app.trail.at];
        v.offsets[scroll_index(self.app.mode).unwrap()].unwrap()
    }
    fn visible(&self, text: &str) {
        fn find(s: &egui::Shape, text: &str) -> Option<egui::Rect> {
            match s {
                egui::Shape::Text(t) if t.galley.job.text == text => {
                    Some(t.galley.mesh_bounds.translate(t.pos.to_vec2()))
                }
                egui::Shape::Vec(v) => v.iter().find_map(|s| find(s, text)),
                _ => None,
            }
        }
        assert!(
            self.output
                .shapes
                .iter()
                .any(|s| find(&s.shape, text).is_some_and(|r| s.clip_rect.contains_rect(r))),
            "Missing visible {text}"
        );
    }
    fn button(&self, label: &str) -> (egui::Rect, bool) {
        let update = self
            .output
            .platform_output
            .accesskit_update
            .as_ref()
            .unwrap();
        let node = update
            .nodes
            .iter()
            .map(|(_, n)| n)
            .find(|n| n.label() == Some(label))
            .unwrap();
        let b = node.bounds().unwrap();
        (
            egui::Rect::from_min_max(
                egui::pos2(b.x0 as f32, b.y0 as f32),
                egui::pos2(b.x1 as f32, b.y1 as f32),
            ),
            node.is_disabled(),
        )
    }
    fn click(&mut self, label: &str) {
        let pos = self.button(label).0.center();
        for pressed in [true, false] {
            self.frame(
                vec![
                    egui::Event::PointerMoved(pos),
                    egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
                egui::Modifiers::NONE,
            );
        }
        self.settle();
    }
    fn receive(&mut self) {
        let e = self.app.rx.recv_timeout(Duration::from_secs(10)).unwrap();
        self.app.tx.send(e).unwrap();
        self.app.last_edit = Instant::now();
        self.app.last_refresh = Instant::now();
        self.app.poll(&self.ctx);
    }
}
fn command() -> egui::Modifiers {
    egui::Modifiers {
        mac_cmd: true,
        command: true,
        ..Default::default()
    }
}

#[test]
fn pointer_controls_restore_read_positions_and_duplicate_title_destinations() {
    let mut w = Walk::new();
    w.follow("#late-source");
    let source_y = w.y();
    assert!(source_y > 500.0);
    w.follow("one/Reading.md#late-reading");
    let reading_y = w.y();
    assert!(reading_y > 500.0);
    w.app.select(&w.ids[2]);
    w.settle();
    w.click("Back");
    assert_eq!(w.app.current.as_ref(), Some(&w.ids[1]));
    w.visible("Late reading");
    assert!((w.y() - reading_y).abs() < 1.0);
    w.click("Back");
    assert_eq!(w.app.current.as_ref(), Some(&w.ids[0]));
    w.visible("Late source");
    assert!((w.y() - source_y).abs() < 1.0);
    w.click("Forward");
    w.visible("Late reading");
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, Vec2::new(760.0, 520.0));
    for label in ["Back", "Forward"] {
        assert!(screen.contains_rect(w.button(label).0));
        assert!(!w.button(label).1);
    }
}

#[test]
fn same_note_reference_returns_to_previous_location_and_reselect_keeps_forward_branch() {
    let mut w = Walk::new();
    w.follow("#late-source");
    w.visible("Late source");
    assert_eq!(w.app.trail.visits.len(), 2);
    w.key(egui::Key::OpenBracket, command());
    w.visible("First source paragraph.");
    let len = w.app.trail.visits.len();
    w.app.select(&w.ids[0]);
    assert_eq!(w.app.trail.visits.len(), len);
    w.key(egui::Key::CloseBracket, command());
    w.visible("Late source");
    w.app.travel(false);
    w.app.select(&w.ids[2]);
    assert!(w.app.trail_target(true).is_none());
    assert_eq!(w.app.trail.visits.len(), 2);
}

#[test]
fn returning_to_writer_preserves_unicode_cursor_undo_and_does_not_save() {
    let mut w = Walk::new();
    w.app.mode = Mode::Write;
    w.app.editor_focus = true;
    w.settle();
    let id = super::super::link_editor::editor_id(&w.ids[0]);
    let mut state = egui::text_edit::TextEditState::load(&w.ctx, id).unwrap();
    state
        .cursor
        .set_char_range(Some(CCursorRange::one(CCursor::new(0))));
    state.store(&w.ctx, id);
    w.frame(
        vec![egui::Event::Text("Café 🌳 ".into())],
        egui::Modifiers::NONE,
    );
    w.settle();
    w.key(egui::Key::ArrowDown, command());
    let text = w.app.buffers[&w.ids[0]].text.clone();
    let cursor = egui::text_edit::TextEditState::load(&w.ctx, id)
        .unwrap()
        .cursor
        .char_range()
        .unwrap();
    let y = w.y();
    assert!(y > 500.0, "writer should be scrolled to its end, at {y}");
    w.app
        .select_reference(&w.ids[1], Some("Late reading"), true);
    w.settle();
    assert_eq!(w.app.mode, Mode::Read);
    w.key(egui::Key::OpenBracket, command());
    assert_eq!(w.app.mode, Mode::Write);
    assert_eq!(w.app.buffers[&w.ids[0]].text, text);
    assert!((w.y() - y).abs() < 1.0);
    assert_eq!(
        egui::text_edit::TextEditState::load(&w.ctx, id)
            .unwrap()
            .cursor
            .char_range(),
        Some(cursor)
    );
    w.key(egui::Key::Z, command());
    // The editor records cursor moves in its undo states as well as typing.
    if w.app.buffers[&w.ids[0]].text.starts_with("Café") {
        w.key(egui::Key::Z, command());
    }
    assert!(!w.app.buffers[&w.ids[0]].text.starts_with("Café"));
    assert!(!fs::read_to_string(w.dir.path().join("Source.md"))
        .unwrap()
        .starts_with("Café"));
}

#[test]
fn missing_clean_visits_are_skipped_but_unsaved_missing_notes_remain_reachable() {
    let mut w = Walk::new();
    w.app.select(&w.ids[1]);
    w.app.select(&w.ids[2]);
    fs::remove_file(w.dir.path().join("one/Reading.md")).unwrap();
    w.app
        .apply_snapshot(w.app.vault.as_ref().unwrap().snapshot().unwrap());
    w.app.travel(false);
    assert_eq!(w.app.current.as_ref(), Some(&w.ids[0]));
    w.app
        .buffers
        .get_mut(&w.ids[1])
        .unwrap()
        .text
        .push_str("\nUnsaved café.");
    w.app.travel(true);
    assert_eq!(w.app.current.as_ref(), Some(&w.ids[1]));
    assert!(w.app.buffers[&w.ids[1]].conflict);
    assert!(w.app.buffers[&w.ids[1]].dirty());
    w.app.travel(true);
    assert_eq!(w.app.current.as_ref(), Some(&w.ids[2]));
}

#[test]
fn stable_id_rename_and_graph_mode_survive_traversal_with_bounded_branching() {
    let mut w = Walk::new();
    w.app.mode = Mode::Map;
    w.app.select(&w.ids[1]);
    w.app.mode = Mode::Read;
    fs::rename(
        w.dir.path().join("Source.md"),
        w.dir.path().join("Renamed.md"),
    )
    .unwrap();
    w.app
        .apply_snapshot(w.app.vault.as_ref().unwrap().snapshot().unwrap());
    w.app.travel(false);
    assert_eq!(w.app.mode, Mode::Map);
    assert_eq!(w.app.buffers[&w.ids[0]].path, "Renamed.md");
    for i in 0..MAX_VISITS + 40 {
        w.app.select(&w.ids[i % 3]);
    }
    assert_eq!(w.app.trail.visits.len(), MAX_VISITS);
    for _ in 0..MAX_VISITS + 10 {
        w.app.travel(false);
    }
    assert!(w.app.trail_target(false).is_none());
    assert_eq!(w.app.trail.at, 0);
    w.app.select(&w.ids[0]);
    assert!(w.app.trail_target(true).is_none());
}

#[test]
fn shortcuts_do_not_take_plain_brackets_or_shifted_chords_and_modals_block_travel() {
    let mut w = Walk::new();
    w.app.select(&w.ids[1]);
    w.settle();
    for mods in [
        egui::Modifiers::NONE,
        command() | egui::Modifiers::SHIFT,
        command() | egui::Modifiers::ALT,
    ] {
        w.key(egui::Key::OpenBracket, mods);
        assert_eq!(w.app.current.as_ref(), Some(&w.ids[1]));
    }
    w.app.search_open = true;
    w.key(egui::Key::OpenBracket, command());
    assert_eq!(w.app.current.as_ref(), Some(&w.ids[1]));
    w.app.search_open = false;
    w.app.busy = Some("Saving".into());
    w.app.travel(false);
    assert_eq!(w.app.current.as_ref(), Some(&w.ids[1]));
    w.app.busy = None;
    w.app.pin_manager = true;
    w.app.travel(false);
    assert_eq!(w.app.current.as_ref(), Some(&w.ids[1]));
    w.app.pin_manager = false;
    w.app.focus = true;
    w.key(egui::Key::OpenBracket, command());
    assert_eq!(w.app.current.as_ref(), Some(&w.ids[0]));
    w.app.mode = Mode::Write;
    w.app.editor_focus = true;
    w.settle();
    w.frame(vec![egui::Event::Text("[".into())], egui::Modifiers::NONE);
    assert!(w.app.buffers[&w.ids[0]].text.contains('['));
}

#[test]
fn notebook_open_failure_and_new_typing_keep_trail_success_resets_it() {
    let mut w = Walk::new();
    w.app.select(&w.ids[1]);
    let old = w.app.trail.visits.len();
    w.app.open(
        &w.ctx,
        w.dir.path().join("missing"),
        DraftCheckpoint::default(),
    );
    w.receive();
    assert_eq!(w.app.trail.visits.len(), old);
    let next = w.dir.path().join("Next");
    fs::create_dir(&next).unwrap();
    fs::write(next.join("Welcome.md"), "# New notebook").unwrap();
    let protected = DraftCheckpoint::default();
    w.app.open(&w.ctx, next.clone(), protected);
    w.app
        .buffers
        .get_mut(&w.ids[1])
        .unwrap()
        .text
        .push_str("New typing");
    w.receive();
    assert_eq!(w.app.trail.visits.len(), old);
    assert_eq!(w.app.current.as_ref(), Some(&w.ids[1]));
    let protected = DraftCheckpoint::capture(w.app.buffers.values());
    w.app.open(&w.ctx, next, protected);
    w.receive();
    assert_eq!(w.app.trail.visits.len(), 1);
    assert!(w.app.trail_target(false).is_none());
    assert!(!w.app.buffers.contains_key(&w.ids[1]));
}

#[test]
fn back_during_a_heading_animation_cancels_its_stale_scroll_target() {
    let mut w = Walk::new();
    w.app.follow_link(&reader::ReadLink {
        destination: "#late-source".into(),
        wiki: false,
    });
    w.frame(vec![], egui::Modifiers::NONE);
    w.app.travel(false);
    w.settle();
    w.visible("First source paragraph.");
    assert!(w.y() < 1.0, "stale scroll target moved Back to {}", w.y());
}
