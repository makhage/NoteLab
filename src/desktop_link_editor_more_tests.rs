//! Heading and display-text completion: generated Markdown, graph targets,
//! reader anchors and real egui input at the minimum window size.
use super::*;
use crate::linking::markdown_link_to;
use std::fs;

const SCREEN: Vec2 = Vec2::new(760.0, 520.0);

struct Desk {
    dir: tempfile::TempDir,
    app: NoteLabApp,
    ctx: egui::Context,
    source: String,
    output: egui::FullOutput,
    time: f64,
}
impl Desk {
    fn new(source: &str, extra: &[(&str, &str)]) -> Self {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(".test-work");
        let dir = tempfile::tempdir_in(root).unwrap();
        let base = [
            ("work/Source.md", source),
            ("one/Reading.md", "# Reading\n\n## Intro\n\nFirst source."),
            (
                "two/Reading.md",
                "# Reading\n\n## Intro\n\nSecond source.\n\n## Method & data\n\nTables.",
            ),
        ];
        for (path, text) in base.iter().chain(extra) {
            let path = dir.path().join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }
        let vault = Vault::open(dir.path()).unwrap();
        let snapshot = vault.snapshot().unwrap();
        let source = snapshot
            .notes
            .iter()
            .find(|n| n.path == "work/Source.md")
            .unwrap()
            .id
            .clone();
        let mut app = NoteLabApp::empty();
        app.vault = Some(vault);
        app.apply_snapshot(snapshot);
        app.select(&source);
        app.mode = Mode::Write;
        app.editor_focus = true;
        let ctx = egui::Context::default();
        ctx.set_os(egui::os::OperatingSystem::Mac);
        ctx.enable_accesskit();
        NoteLabApp::configure_style(&ctx);
        let mut d = Self {
            dir,
            app,
            ctx,
            source,
            output: Default::default(),
            time: 0.0,
        };
        d.settle();
        d.caret(d.text().chars().count());
        d
    }
    fn frame(&mut self, events: Vec<egui::Event>) {
        self.time += 0.1;
        let modifiers = events
            .iter()
            .find_map(|e| match e {
                egui::Event::Key { modifiers, .. } => Some(*modifiers),
                _ => None,
            })
            .unwrap_or_default();
        self.output = self.ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, SCREEN)),
                focused: true,
                time: Some(self.time),
                events,
                modifiers,
                ..Default::default()
            },
            |ctx| {
                self.app.toolbar(ctx);
                self.app.status(ctx);
                self.app.navigation(ctx);
                self.app.document(ctx);
            },
        );
    }
    fn settle(&mut self) {
        for _ in 0..4 {
            self.frame(vec![]);
        }
    }
    fn text(&self) -> &str {
        &self.app.buffers[&self.source].text
    }
    fn type_text(&mut self, text: &str) {
        self.frame(vec![egui::Event::Text(text.into())]);
        self.settle();
    }
    fn key(&mut self, key: egui::Key, modifiers: egui::Modifiers) {
        for pressed in [true, false] {
            self.frame(vec![egui::Event::Key {
                key,
                physical_key: None,
                pressed,
                repeat: false,
                modifiers,
            }]);
        }
        self.settle();
    }
    fn press(&mut self, key: egui::Key) {
        self.key(key, egui::Modifiers::NONE);
    }
    fn caret(&mut self, at: usize) {
        let id = editor_id(&self.source);
        let mut state = egui::text_edit::TextEditState::load(&self.ctx, id).unwrap();
        state
            .cursor
            .set_char_range(Some(CCursorRange::one(CCursor::new(at))));
        state.store(&self.ctx, id);
        self.ctx.memory_mut(|m| m.request_focus(id));
        self.settle();
    }
    fn view(&self) -> &Suggestions {
        self.app.link_editor.view.as_ref().expect("suggestions")
    }
    fn target(&self, path: &str) -> String {
        let snapshot = self.app.snapshot.as_ref().unwrap();
        snapshot
            .notes
            .iter()
            .find(|n| n.path == path)
            .unwrap()
            .id
            .clone()
    }
    fn headings(&self) -> Vec<(String, String)> {
        self.view()
            .choices
            .iter()
            .filter_map(|c| {
                c.heading
                    .as_ref()
                    .map(|h| (c.note.clone(), h.anchor.clone()))
            })
            .collect()
    }
    /// Text fully visible inside its clip and inside the popup.
    fn shown(&self, text: &str) -> egui::Rect {
        fn find(s: &egui::Shape, clip: egui::Rect, text: &str, out: &mut Vec<egui::Rect>) {
            match s {
                egui::Shape::Text(t) if t.galley.job.text == text => {
                    let r = t.galley.mesh_bounds.translate(t.pos.to_vec2());
                    if clip.expand(1.0).contains_rect(r) {
                        out.push(r);
                    }
                }
                egui::Shape::Vec(v) => v.iter().for_each(|s| find(s, clip, text, out)),
                _ => {}
            }
        }
        let mut found = vec![];
        for s in &self.output.shapes {
            find(&s.shape, s.clip_rect, text, &mut found);
        }
        let popup = self.view().popup;
        found
            .into_iter()
            .find(|r| popup.expand(0.5).contains_rect(*r))
            .unwrap_or_else(|| panic!("{text:?} not visible in the popup"))
    }
    fn click(&mut self, text: &str) {
        let pos = self.shown(text).center();
        let pointer = |pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        self.frame(vec![egui::Event::PointerMoved(pos), pointer(true)]);
        self.frame(vec![pointer(false)]);
        self.settle();
    }
    /// AccessKit text (label or static value) and disabled state per node.
    fn access(&self) -> Vec<(String, bool)> {
        self.output
            .platform_output
            .accesskit_update
            .as_ref()
            .map(|u| {
                u.nodes
                    .iter()
                    .filter_map(|(_, n)| {
                        n.label()
                            .or(n.value())
                            .map(|t| (t.to_owned(), n.is_disabled()))
                    })
                    .collect()
            })
            .unwrap_or_default()
    }
    fn assert_contained(&self) {
        let v = self.view();
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, SCREEN).shrink(8.0);
        assert!(screen.expand(0.5).contains_rect(v.popup), "{:?}", v.popup);
        assert!(
            !v.popup.intersects(v.caret),
            "{:?} covers {:?}",
            v.popup,
            v.caret
        );
    }
    fn save(&mut self) {
        self.app.save(&self.ctx, self.source.clone());
        while self.app.busy.is_some() {
            let event = self.app.rx.recv_timeout(Duration::from_secs(10)).unwrap();
            self.app.tx.send(event).unwrap();
            self.app.last_edit = Instant::now();
            self.app.last_refresh = Instant::now();
            self.app.poll(&self.ctx);
        }
    }
}

/// The heading index the reader scrolls to for a Markdown fragment.
fn reader_target(text: &str, fragment: &str) -> String {
    let blocks = super::super::reader::read_blocks(text);
    format!(
        "{:?}",
        super::super::reader::resolve_anchor(&blocks, fragment, false)
    )
}

#[test]
fn every_offered_heading_round_trips_through_the_graph_and_the_reader() {
    let doc = "# Doc\n\n## Intro\n\n## Intro\n\n## Intro 1\n\nSetext title\n---\n\n> ## Quoted\n\n- ## Listed\n\n```\n## not a heading\n```\n\n## Café & “quotes” 100%\n\n## a\n\n## a\n\n## a-1\n\n## !!!\n";
    let blocks = super::super::reader::read_blocks(doc);
    let anchors = super::super::reader::heading_anchors(&blocks).unwrap();
    let listed: Vec<_> = anchors
        .iter()
        .skip(1)
        .map(|h| (h.title.as_str(), h.anchor.as_str()))
        .collect();
    assert_eq!(
        listed,
        [
            ("Intro", "intro"),
            ("Intro", "intro-1"),
            ("Intro 1", "intro-1-1"),
            ("Setext title", "setext-title"),
            ("Quoted", "quoted"),
            ("Listed", "listed"),
            ("Café & “quotes” 100%", "café--quotes-100"),
            ("a", "a"),
            ("a", "a-1"),
            ("a-1", "a-1-1"),
            ("!!!", "section"),
        ]
    );
    for (source, target) in [
        ("work/Source.md", "two/Doc.md"),
        ("Source.md", "two/Doc.md"),
        ("deep/er/Source.md", "two/Doc.md"),
        ("work/Source.md", "spécial/Doc %20 (v2) & co.md"),
    ] {
        let notes = |source_text: &str| {
            Snapshot::new(vec![
                crate::Note::new("source".into(), source.into(), source_text.into()),
                crate::Note::new("two".into(), target.into(), doc.into()),
                // A duplicate title: only the explicit path may be chosen.
                crate::Note::new("one".into(), "one/Doc.md".into(), doc.into()),
            ])
        };
        for h in anchors.iter().skip(1) {
            let spec = LinkSpec {
                target_id: "two",
                anchor: Some(&h.anchor),
                label: Some(&h.title),
            };
            let link = markdown_link_to(&notes("# Source"), "source", &spec).unwrap();
            let rendered = notes(&format!("# Source\n\nSee {link}."));
            let found = rendered.neighbors("source", false).unwrap();
            assert_eq!(found.len(), 1, "{link}");
            assert_eq!(found[0].target_id.as_deref(), Some("two"), "{link}");
            assert_eq!(
                found[0].fragment.as_deref(),
                Some(h.anchor.as_str()),
                "{link}"
            );
            assert_eq!(
                reader_target(doc, found[0].fragment.as_deref().unwrap()),
                format!("Ok(Heading({}))", h.index),
                "{link}"
            );
        }
    }
    // A heading in the current note links with an empty path, which the graph
    // resolves to the source itself.
    let spec = LinkSpec {
        target_id: "doc",
        anchor: Some("a-1-1"),
        label: None,
    };
    let alone = |text: &str| {
        Snapshot::new(vec![crate::Note::new(
            "doc".into(),
            "notes/Doc.md".into(),
            text.into(),
        )])
    };
    let link = markdown_link_to(&alone(doc), "doc", &spec).unwrap();
    assert_eq!(link, "[Doc](#a-1-1)");
    let rendered = alone(&format!("{doc}\n{link}\n"));
    let found = rendered.neighbors("doc", false).unwrap();
    assert_eq!(found[0].target_id.as_deref(), Some("doc"));
    assert_eq!(reader_target(doc, "a-1-1"), "Ok(Heading(10))");
}

#[test]
fn current_note_headings_insert_by_keyboard_with_undo_redo_and_unsaved_text() {
    let mut d = Desk::new(
        "# Source\n\n## Plan\n\nFirst.\n\n## Plan\n\nSecond.\n\n",
        &[],
    );
    // Headings typed but not yet saved are offered too.
    d.type_text("## Late idea\n\n");
    let original = d.text().to_owned();
    d.type_text("[[#");
    let source = d.source.clone();
    assert_eq!(
        d.view().kind,
        Kind::Headings {
            notes: vec![source.clone()],
            named: 1,
            waiting: 0
        }
    );
    let anchors: Vec<_> = d.headings().into_iter().map(|(_, a)| a).collect();
    assert_eq!(anchors, ["plan", "plan-1", "late-idea"]);
    d.type_text("Pla");
    assert_eq!(d.view().total, 2);
    d.press(egui::Key::ArrowDown);
    let before = d.text().to_owned();
    d.press(egui::Key::Enter);
    let after = format!("{original}[Plan](#plan-1)");
    assert_eq!(d.text(), after);
    assert!(d.app.link_editor.view.is_none());
    assert!(d.ctx.memory(|m| m.has_focus(editor_id(&d.source))));
    assert_eq!(reader_target(d.text(), "plan-1"), "Ok(Heading(2))");
    d.key(egui::Key::Z, egui::Modifiers::COMMAND);
    assert_eq!(d.text(), before);
    d.key(
        egui::Key::Z,
        egui::Modifiers::COMMAND | egui::Modifiers::SHIFT,
    );
    assert_eq!(d.text(), after);
    let disk = fs::read_to_string(d.dir.path().join("work/Source.md")).unwrap();
    assert!(!disk.contains("Late idea"), "completion is a buffer edit");
}

#[test]
fn explicit_note_heading_with_display_text_chosen_by_pointer_saves_and_resolves() {
    let mut d = Desk::new("# Source\n\nCafé 🌳 ", &[]);
    let original = d.text().to_owned();
    d.type_text("[[two/Reading#meth|Data (v1) *raw* ");
    let two = d.target("two/Reading.md");
    assert_eq!(
        d.view().kind,
        Kind::Headings {
            notes: vec![two.clone()],
            named: 1,
            waiting: 0
        }
    );
    d.shown("as “Data (v1) *raw*”");
    d.click("Method & data");
    let expected = format!("{original}[Data \\(v1\\) \\*raw\\*](../two/Reading.md#method--data)");
    assert_eq!(d.text(), expected);
    d.save();
    let reopened = Vault::open(d.dir.path()).unwrap().snapshot().unwrap();
    assert_eq!(reopened.note(&d.source).unwrap().text, expected);
    let link = &reopened.neighbors(&d.source, false).unwrap()[0];
    assert_eq!(link.target_id.as_ref(), Some(&two));
    assert_eq!(link.fragment.as_deref(), Some("method--data"));
    let target = &reopened.note(&two).unwrap().text;
    assert_eq!(reader_target(target, "method--data"), "Ok(Heading(2))");
}

#[test]
fn an_ambiguous_title_lists_each_notes_headings_with_its_path() {
    let mut d = Desk::new("# Source\n\n", &[]);
    d.type_text("[[Reading#Intr");
    let (one, two) = (d.target("one/Reading.md"), d.target("two/Reading.md"));
    assert_eq!(
        d.view().kind,
        Kind::Headings {
            notes: vec![one.clone(), two.clone()],
            named: 2,
            waiting: 0
        }
    );
    assert_eq!(
        d.headings(),
        [(one, "intro".to_owned()), (two, "intro".to_owned())]
    );
    d.shown("Headings in 2 notes named “Reading”");
    d.shown("one/Reading.md");
    d.shown("two/Reading.md");
    d.assert_contained();
    d.press(egui::Key::ArrowDown);
    d.press(egui::Key::Enter);
    assert!(
        d.text()
            .ends_with("[Reading › Intro](../two/Reading.md#intro)"),
        "{}",
        d.text()
    );
}

#[test]
fn an_unnamed_note_part_chooses_a_note_then_its_headings_and_keeps_suffixes() {
    let mut d = Desk::new("# Source\n\n", &[]);
    d.type_text("[[Rea#");
    assert_eq!(d.view().kind, Kind::ChooseNote);
    assert!(d.view().choices.iter().all(|c| c.choose));
    d.shown("Choose a note for its headings");
    d.shown("Select");
    d.press(egui::Key::ArrowDown);
    d.press(egui::Key::Enter);
    assert!(d.text().ends_with("[[../two/Reading#"), "{}", d.text());
    let two = d.target("two/Reading.md");
    assert!(matches!(&d.view().kind, Kind::Headings { notes, .. } if notes == &[two.clone()]));
    d.type_text("Int");
    let chosen = d.text().to_owned();
    d.press(egui::Key::Enter);
    assert!(d
        .text()
        .ends_with("[Reading › Intro](../two/Reading.md#intro)"));
    d.key(egui::Key::Z, egui::Modifiers::COMMAND);
    assert_eq!(d.text(), chosen);

    // Inside a closed target, the fragment and display text after the caret
    // survive choosing the note and then the heading.
    let before = "# Source\n\nSee [[Reading#Intro|see]] here.";
    d.app.buffers.get_mut(&d.source).unwrap().text = before.into();
    let at = before[..before.find("ding#").unwrap()].chars().count();
    d.caret(at);
    assert_eq!(d.view().kind, Kind::ChooseNote);
    assert_eq!(d.view().pending.label.as_deref(), Some("see"));
    d.press(egui::Key::Enter);
    assert_eq!(
        d.text(),
        "# Source\n\nSee [[../one/Reading#Intro|see]] here."
    );
    assert!(matches!(d.view().kind, Kind::Headings { .. }));
    d.press(egui::Key::Enter);
    assert_eq!(
        d.text(),
        "# Source\n\nSee [see](../one/Reading.md#intro) here."
    );
}

#[test]
fn stale_or_unavailable_target_headings_never_replace_the_query() {
    let deep = format!("# Nested\n\n{} ## Deep\n", ">".repeat(40));
    let mut d = Desk::new("# Source\n\n", &[("deep/Nested.md", &deep)]);
    d.type_text("[[two/Reading#Intro");
    let two = d.target("two/Reading.md");
    // The target changes in another open buffer before Enter.
    let note = d.app.snapshot.as_ref().unwrap().note(&two).unwrap().clone();
    let mut buffer = EditBuffer::from_note(&note);
    buffer.text = "# Reading\n\n## Outro\n".into();
    d.app.buffers.insert(two.clone(), buffer);
    let before = d.text().to_owned();
    d.press(egui::Key::Enter);
    assert_eq!(d.text(), before);
    assert!(d
        .app
        .notice
        .as_deref()
        .unwrap()
        .contains("headings changed"));
    assert_eq!(d.view().total, 0, "suggestions refresh from the new text");
    d.press(egui::Key::Escape);
    // The unsaved buffer of another note is the heading source.
    d.type_text(" [[two/Reading#Out");
    assert_eq!(d.headings(), [(two.clone(), "outro".to_owned())]);
    // A source edit after listing makes a cached choice inapplicable.
    let choice = d.view().choices[0].clone();
    d.app.buffers.get_mut(&d.source).unwrap().text = "Newer unsaved text".into();
    d.app.insert_link(&d.ctx, &choice);
    assert_eq!(d.text(), "Newer unsaved text");
    d.caret(d.text().chars().count());

    d.type_text(" [[deep/Nested#");
    let choices = &d.view().choices;
    assert_eq!(choices.len(), 1);
    assert_eq!(choices[0].error.as_deref(), Some(UNAVAILABLE));
    d.shown(&format!("Can't link: {UNAVAILABLE}"));
    let before = d.text().to_owned();
    d.press(egui::Key::Enter);
    assert!(d.text().starts_with(&before), "Enter stays with the editor");
    assert!(!d.text().contains("](deep"));
}

#[test]
fn unsupported_heading_syntax_explains_itself_and_leaves_enter_alone() {
    let mut d = Desk::new("# Source\n\n## Plan\n\n", &[]);
    for (typed, message) in [
        ("[[##Plan", "Type a note name before # to list its headings"),
        ("[[Bad%ZZ#x", "This note name has invalid percent-encoding"),
    ] {
        d.type_text(typed);
        assert_eq!(d.view().kind, Kind::Invalid(message.into()), "{typed}");
        d.shown(message);
        d.assert_contained();
        let before = d.text().to_owned();
        d.press(egui::Key::Enter);
        assert_eq!(d.text(), format!("{before}\n"), "{typed}");
    }
    // Links slice: `#^` lists blocks in its own suggestions instead.
    d.type_text("[[two/Reading#^block");
    assert!(d.app.link_editor.view.is_none());
}

#[test]
fn ime_tab_and_escape_keep_their_meaning_in_heading_mode() {
    let mut d = Desk::new("# Source\n\n## Plan\n\n", &[]);
    d.type_text("[[#Pl");
    d.frame(vec![
        egui::Event::Ime(egui::ImeEvent::Enabled),
        egui::Event::Ime(egui::ImeEvent::Preedit("計".into())),
    ]);
    assert!(d.app.link_editor.view.is_none());
    d.frame(vec![
        egui::Event::Ime(egui::ImeEvent::Commit("計".into())),
        egui::Event::Ime(egui::ImeEvent::Disabled),
    ]);
    assert!(!d.text().contains("](#"));
    d.type_text(" [[#Pl");
    d.press(egui::Key::Escape);
    assert!(d.app.link_editor.view.is_none());
    assert!(d.ctx.memory(|m| m.has_focus(editor_id(&d.source))));
    d.type_text("a");
    assert!(d.app.link_editor.view.is_some());
    d.press(egui::Key::Tab);
    assert!(d.app.link_editor.view.is_none());
    assert!(!d.text().contains("](#"));
}

#[test]
fn heading_mode_rows_fit_the_minimum_window_and_reach_assistive_tech() {
    let mut d = Desk::new("# Source\n\n", &[]);
    d.type_text("[[two/Reading#");
    d.assert_contained();
    d.shown("Headings in Reading");
    d.shown("Display text");
    d.shown("H2");
    d.shown("2 matches");
    for word in ["Choose", "Insert", "Dismiss"] {
        d.shown(word);
    }
    let a = d.access();
    let has = |a: &[(String, bool)], text: &str| a.iter().any(|(t, _)| t == text);
    assert!(
        has(
            &a,
            "Insert link to heading Intro in Reading\ntwo/Reading.md"
        ),
        "{a:#?}"
    );
    assert!(
        has(&a, "Headings in Reading. Type | for display text"),
        "{a:#?}"
    );
    d.type_text("|Short");
    d.assert_contained();
    d.shown("as “Short”");
    let a = d.access();
    assert!(
        has(&a, "Headings in Reading. Display text: Short"),
        "{a:#?}"
    );
    assert!(
        has(
            &a,
            "Insert link to heading Method & data in Reading\ntwo/Reading.md\nDisplay text: Short"
        ),
        "{a:#?}"
    );
    d.press(egui::Key::Escape);
    d.type_text(" [[");
    d.shown("Notes");
    d.shown("Heading");
    let a = d.access();
    assert!(
        has(&a, "Notes. Type # for heading or | for display text"),
        "{a:#?}"
    );
}

#[test]
fn only_a_leading_title_is_hidden_and_it_still_numbers_anchors() {
    let mut cache = HeadingCache::default();
    let listed = |h: Headings| {
        h.unwrap()
            .iter()
            .map(|h| (h.index, h.title.clone(), h.anchor.clone()))
            .collect::<Vec<_>>()
    };
    assert_eq!(
        listed(cache.parse("a", "r1", "# Plan\n\n## Plan\n\n# Plan\n")),
        [
            (1, "Plan".to_owned(), "plan-1".to_owned()),
            (2, "Plan".to_owned(), "plan-2".to_owned())
        ]
    );
    // A first H1 after other content is not the hidden title.
    assert_eq!(
        listed(cache.parse("b", "r1", "Intro first.\n\n# Big\n\n## Small\n")),
        [
            (0, "Big".to_owned(), "big".to_owned()),
            (1, "Small".to_owned(), "small".to_owned())
        ]
    );
    assert!(cache.cached("a", "r1").is_some());
    assert!(cache.cached("a", "r2").is_none(), "keyed by exact revision");
    cache.forget("a");
    assert!(cache.cached("a", "r1").is_none());
}

#[test]
fn many_large_targets_are_read_over_several_frames_without_losing_any() {
    let filler = "A long paragraph of ordinary writing about the topic. ".repeat(12_000);
    let big = format!("# Big\n\n## Target\n\n{filler}\n");
    assert!(big.len() > PARSE_BUDGET / 2);
    let mut d = Desk::new(
        "# Source\n\n",
        &[("a/Big.md", &big), ("b/Big.md", &big), ("c/Big.md", &big)],
    );
    // One input frame reads at most the first note plus the remaining budget.
    d.frame(vec![egui::Event::Text("[[Big#Tar".into())]);
    match &d.view().kind {
        Kind::Headings { named, waiting, .. } => {
            assert_eq!((*named, *waiting), (3, 2), "{:?}", d.view().kind)
        }
        kind => panic!("{kind:?}"),
    }
    assert_eq!(d.view().total, 1);
    // The next frame continues; the popup (past its first, faded-in frame)
    // says that more headings are still being read.
    d.frame(vec![]);
    match &d.view().kind {
        Kind::Headings { waiting, .. } => assert_eq!(*waiting, 1),
        kind => panic!("{kind:?}"),
    }
    assert_eq!(d.view().total, 2);
    d.shown("Headings in 3 notes named “Big” · reading 1 more…");
    d.settle();
    match &d.view().kind {
        Kind::Headings { waiting, .. } => assert_eq!(*waiting, 0),
        kind => panic!("{kind:?}"),
    }
    assert_eq!(d.view().total, 3, "every note's headings are listed");
    // Idle frames reuse the parsed lists instead of reparsing.
    let parsed = |d: &Desk| {
        d.app
            .link_editor
            .headings
            .0
            .iter()
            .map(|(_, _, h)| h.as_ref().map(Arc::as_ptr))
            .collect::<Vec<_>>()
    };
    let before = parsed(&d);
    d.settle();
    assert_eq!(parsed(&d), before);
}

#[test]
fn plain_paragraph_yields_only_linkless_paragraph_text_in_label_order() {
    let blocks = super::super::reader::read_blocks(
        "# Title\n\nPlain *em* and `code` text.\n\nWith [a link](x.md) inside.\n\n## Heading\n\n> Quoted\n",
    );
    let plain: Vec<_> = blocks
        .iter()
        .map(|b| b.plain_paragraph().map(|parts| parts.collect::<String>()))
        .collect();
    assert_eq!(
        plain,
        [
            None,
            Some("Plain em and code text.".to_owned()),
            None,
            None,
            None
        ]
    );
}

#[test]
fn completing_a_link_inside_its_own_destination_heading_does_not_break_the_anchor() {
    let mut d = Desk::new("# Source\n\n## Anchor [[#Anchor", &[]);
    assert!(!d.headings().is_empty());
    let before = d.text().to_owned();
    d.press(egui::Key::Enter);
    assert_eq!(
        d.text(),
        before,
        "completion must not change its own destination anchor"
    );
    assert!(d
        .app
        .notice
        .as_deref()
        .is_some_and(|s| s.contains("destination heading")));
}
