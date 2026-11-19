use super::*;
use std::fs;

struct Reader {
    _dir: tempfile::TempDir,
    app: NoteLabApp,
    ctx: egui::Context,
    time: f64,
    source: String,
    target: String,
    output: egui::FullOutput,
    show_connections: bool,
}
impl Reader {
    fn new() -> Self {
        let parent = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(".test-work");
        assert!(parent.is_dir());
        let dir = tempfile::tempdir_in(parent).unwrap();
        fs::write(dir.path().join("Source.md"), "# Source\n\n[Jump to late](Target.md#late-heading)\n\n[[Target#Literal %2520|Literal percent]]\n\n[[Target#Absent]] [[Target#Repeated]] [[Target#Caf%C3%A9 🌳]]\n\n[[Target]]\n").unwrap();
        let text = format!("# Target\n\n[[#Late heading]] [[#Target]] [start](#) [[#Nested]]\n\n## Early heading\n\n{}\n\n## Late heading\n\nTarget paragraph.\n\n## Repeated\n\nFirst duplicate.\n\n## Repeated\n\nSecond duplicate.\n\n## Café 🌳\n\nUnicode.\n\n## Literal %20\n\nPercent content.\n\n> ## Quoted\n>\n> A cited section.\n\n- ### Nested\n\n  Nested content.\n\n{}", "Filler before the destination.\n\n".repeat(65), "Material after the destination.\n\n".repeat(25));
        fs::write(dir.path().join("Target.md"), text).unwrap();
        let vault = Vault::open(dir.path()).unwrap();
        let snapshot = vault.snapshot().unwrap();
        let id = |path| {
            snapshot
                .notes
                .iter()
                .find(|n| n.path == path)
                .unwrap()
                .id
                .clone()
        };
        let source = id("Source.md");
        let target = id("Target.md");
        let mut app = NoteLabApp::empty();
        app.vault = Some(vault);
        app.apply_snapshot(snapshot);
        app.select(&source);
        let mut r = Self {
            _dir: dir,
            app,
            ctx: egui::Context::default(),
            time: 0.0,
            source,
            target,
            output: Default::default(),
            show_connections: false,
        };
        r.settle();
        r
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
                events,
                ..Default::default()
            },
            |ctx| {
                if self.show_connections {
                    self.app.connections(ctx);
                }
                self.app.document(ctx);
            },
        );
    }
    fn settle(&mut self) {
        for _ in 0..5 {
            self.frame(Vec::new());
        }
    }
    fn glyph(&self, text: &str) -> Option<(egui::Rect, egui::Rect)> {
        fn visit(shape: &egui::Shape, text: &str) -> Option<egui::Rect> {
            match shape {
                egui::Shape::Text(t) if t.galley.job.text == text => {
                    Some(t.galley.mesh_bounds.translate(t.pos.to_vec2()))
                }
                egui::Shape::Vec(shapes) => shapes.iter().find_map(|s| visit(s, text)),
                _ => None,
            }
        }
        self.output
            .shapes
            .iter()
            .find_map(|s| visit(&s.shape, text).map(|rect| (rect, s.clip_rect)))
    }
    fn visible(&self, text: &str) -> egui::Rect {
        let (rect, clip) = self
            .glyph(text)
            .unwrap_or_else(|| panic!("No glyphs for {text}"));
        assert!(
            clip.contains_rect(rect),
            "{text}: {rect:?} outside {clip:?}"
        );
        rect
    }
    fn follow(&mut self, destination: &str, wiki: bool) {
        self.app.follow_link(&reader::ReadLink {
            destination: destination.into(),
            wiki,
        });
        self.settle();
    }
}

#[test]
fn actual_pointer_link_scrolls_the_destination_heading_into_view() {
    let mut r = Reader::new();
    let pos = r.visible("Jump to late").center();
    let pointer = |pressed| egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    r.frame(vec![egui::Event::PointerMoved(pos), pointer(true)]);
    r.frame(vec![pointer(false)]);
    r.settle();
    assert_eq!(r.app.current.as_ref(), Some(&r.target));
    r.visible("Late heading");
    r.visible("Target paragraph.");
    assert!(r
        .glyph("Early heading")
        .is_none_or(|(rect, clip)| !clip.intersects(rect)));
    assert!(r.app.reader_jump.is_none());
    // Subsequent ordinary frames do not return to the top.
    r.settle();
    r.visible("Late heading");
}

#[test]
fn same_note_fragments_nested_headings_and_hidden_title_can_be_revisited() {
    let mut r = Reader::new();
    r.follow("Target.md#late-heading", false);
    r.follow("#Target", true);
    r.visible("Early heading");
    r.follow("#Late heading", true);
    r.visible("Late heading");
    r.follow("#Nested", true);
    r.visible("Nested");
    r.follow("#", false);
    r.visible("Early heading");
    r.follow("#Late heading", true);
    r.visible("Late heading");
    r.app.select(&r.source.clone());
    r.follow("Target", true);
    r.visible("Early heading");
}

#[test]
fn decoded_unicode_and_literal_percent_fragments_are_not_decoded_twice() {
    let mut r = Reader::new();
    r.follow("Target#Literal %2520", true);
    r.visible("Literal %20");
    r.app.select(&r.source.clone());
    r.follow("Target#Caf%C3%A9 🌳", true);
    r.visible("Café 🌳");
    assert!(r.app.notice.is_none());
}

#[test]
fn missing_and_ambiguous_headings_keep_the_note_and_previous_scroll_with_a_notice() {
    let mut r = Reader::new();
    r.follow("Target.md#late-heading", false);
    for (destination, message) in [
        ("Target#Absent", "not found"),
        ("Target#Repeated", "several headings"),
    ] {
        r.app.select(&r.source.clone());
        r.follow(destination, true);
        assert_eq!(r.app.current.as_ref(), Some(&r.target));
        r.visible("Late heading");
        assert!(r.app.notice.as_ref().unwrap().contains(message));
    }
}

#[test]
fn queued_navigation_resolves_latest_unsaved_target_and_preserves_both_buffers() {
    let mut r = Reader::new();
    let source_disk = fs::read_to_string(r._dir.path().join("Source.md")).unwrap();
    let target_disk = fs::read_to_string(r._dir.path().join("Target.md")).unwrap();
    r.app
        .buffers
        .get_mut(&r.source)
        .unwrap()
        .text
        .push_str("\nUnsaved source.\n");
    r.app.follow_link(&reader::ReadLink {
        destination: "Target.md#late-heading".into(),
        wiki: false,
    });
    let unsaved = target_disk.replace(
        "## Late heading",
        &format!(
            "{}\n## Late heading",
            "Inserted unsaved material.\n\n".repeat(50)
        ),
    );
    r.app.buffers.get_mut(&r.target).unwrap().text = unsaved.clone();
    r.settle();
    r.visible("Late heading");
    assert!(r.app.buffers[&r.source].dirty());
    assert_eq!(r.app.buffers[&r.target].text, unsaved);
    assert!(r.app.buffers[&r.target].dirty());
    r.app.follow_link(&reader::ReadLink {
        destination: "#Late heading".into(),
        wiki: true,
    });
    r.app.buffers.get_mut(&r.target).unwrap().text =
        unsaved.replace("## Late heading", "## Renamed locally");
    r.settle();
    assert!(r.app.notice.as_ref().unwrap().contains("not found"));
    assert_eq!(
        fs::read_to_string(r._dir.path().join("Source.md")).unwrap(),
        source_disk
    );
    assert_eq!(
        fs::read_to_string(r._dir.path().join("Target.md")).unwrap(),
        target_disk
    );
}

#[test]
fn unrelated_selection_or_mode_changes_cancel_pending_scrolls() {
    let mut r = Reader::new();
    let link = reader::ReadLink {
        destination: "Target.md#late-heading".into(),
        wiki: false,
    };
    r.app.follow_link(&link);
    assert!(r.app.reader_jump.is_some());
    r.app.select(&r.source.clone());
    assert!(r.app.reader_jump.is_none());
    r.settle();
    r.visible("Jump to late");
    r.app.follow_link(&link);
    r.app.mode = Mode::Write;
    r.settle();
    assert!(r.app.reader_jump.is_none());
    r.app.mode = Mode::Read;
    r.settle();
    r.visible("Early heading");
}

#[test]
fn outgoing_connection_titles_follow_fragments_but_incoming_titles_open_the_source() {
    let mut r = Reader::new();
    r.show_connections = true;
    r.settle();
    // The first Target label is the first outgoing connection's title.
    let pos = r.visible("Target").center();
    let press = |pos, pressed| egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    r.frame(vec![egui::Event::PointerMoved(pos), press(pos, true)]);
    r.frame(vec![press(pos, false)]);
    r.settle();
    assert_eq!(r.app.current.as_ref(), Some(&r.target));
    r.visible("Late heading");
    assert!(r.app.notice.is_none());
    let pos = r.visible("Source").center();
    r.frame(vec![egui::Event::PointerMoved(pos), press(pos, true)]);
    r.frame(vec![press(pos, false)]);
    r.settle();
    assert_eq!(r.app.current.as_ref(), Some(&r.source));
    r.visible("Jump to late");
    assert!(r.app.notice.is_none());
}

#[test]
fn explicitly_choosing_an_ambiguous_note_candidate_keeps_its_heading_fragment() {
    let mut r = Reader::new();
    for folder in ["one", "two"] {
        fs::create_dir(r._dir.path().join(folder)).unwrap();
        fs::write(
            r._dir.path().join(folder).join("Choice.md"),
            format!(
                "# Choice\n\n{}## Goal\n\nChosen content.\n\n{}",
                "Before.\n\n".repeat(50),
                "After.\n\n".repeat(20)
            ),
        )
        .unwrap();
    }
    fs::write(
        r._dir.path().join("Source.md"),
        "# Source\n\n[[Choice#Goal]]\n",
    )
    .unwrap();
    r.app
        .apply_snapshot(r.app.vault.as_ref().unwrap().snapshot().unwrap());
    r.app.select(&r.source.clone());
    r.show_connections = true;
    r.settle();
    let pos = r.visible("one/Choice.md").center();
    let press = |pressed| egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    r.frame(vec![egui::Event::PointerMoved(pos), press(true)]);
    r.frame(vec![press(false)]);
    r.settle();
    let selected = r
        .app
        .snapshot
        .as_ref()
        .unwrap()
        .note(r.app.current.as_ref().unwrap())
        .unwrap();
    assert_eq!(selected.path, "one/Choice.md");
    r.visible("Goal");
    r.visible("Chosen content.");
    assert!(r.app.notice.is_none());
}
