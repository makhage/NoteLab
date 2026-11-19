//! Workflow slice, through the app's real frames: templates with date
//! patterns and merged properties, extracting a heading, pinned palette
//! commands, canvas copy and paste, aligning and PNG export, a Bases board
//! whose cards move between columns, and a base embedded in a note.
use super::*;
use crate::desktop::{canvas_view, table};

fn work() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(".test-work")
}
fn notebook(files: &[(&str, &str)]) -> tempfile::TempDir {
    let dir = tempfile::tempdir_in(work()).unwrap();
    for (path, text) in files {
        let path = dir.path().join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
    dir
}
fn has(s: &Shell, name: &str) -> bool {
    s.output
        .platform_output
        .accesskit_update
        .as_ref()
        .is_some_and(|u| u.nodes.iter().any(|(_, n)| n.label() == Some(name)))
}
fn showing(s: &Shell, text: &str) -> bool {
    s.texts().iter().any(|(t, _)| t == text)
}
/// Run a palette command by typing its name.
fn run(s: &mut Shell, query: &str) {
    s.frame(vec![key(egui::Key::P, true)]);
    s.settle();
    s.frame(vec![egui::Event::Text(query.into())]);
    s.frame(vec![key(egui::Key::Enter, false)]);
    s.settle();
}
fn until(s: &mut Shell, what: &str, done: impl Fn(&Shell) -> bool) {
    let start = std::time::Instant::now();
    while !done(s) {
        assert!(
            start.elapsed() < Duration::from_secs(20),
            "timed out waiting for {what}"
        );
        std::thread::sleep(Duration::from_millis(15));
        s.frame(vec![]);
    }
}
fn press(at: egui::Pos2, pressed: bool, held: egui::Modifiers) -> egui::Event {
    egui::Event::PointerButton {
        pos: at,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: held,
    }
}
/// Press at `from`, move to `to` in steps, let go.
fn drag(s: &mut Shell, from: egui::Pos2, to: egui::Pos2) {
    s.frame(vec![egui::Event::PointerMoved(from)]);
    s.frame(vec![press(from, true, s.held)]);
    for step in 1..=8 {
        let p = from + (to - from) * (step as f32 / 8.0);
        s.frame(vec![egui::Event::PointerMoved(p)]);
    }
    s.frame(vec![press(to, false, s.held)]);
    s.settle();
}
/// Put the Write view's caret at character `at` of the shown note.
fn caret(s: &mut Shell, at: usize) {
    let id = s.app.current.clone().unwrap();
    let editor = super::super::link_editor::editor_id(&id);
    let mut state = egui::text_edit::TextEditState::load(&s.ctx, editor).unwrap_or_default();
    state
        .cursor
        .set_char_range(Some(egui::text::CCursorRange::one(
            egui::text::CCursor::new(at),
        )));
    state.store(&s.ctx, editor);
}
fn current_text(s: &Shell) -> String {
    s.app.buffers[s.app.current.as_ref().unwrap()].text.clone()
}

#[test]
fn a_template_fills_date_patterns_and_merges_its_properties_into_the_note() {
    let dir = notebook(&[
        ("Welcome.md", "# Welcome\n"),
        ("Note.md", "---\nstatus: draft\n---\n# Note\n\nBody\n"),
        (
            "Templates/Meeting.md",
            "---\nstatus: template\ntype: meeting\n---\nYear {{date:YYYY}} for {{title}}, {{date:MMMM}}.\n",
        ),
    ]);
    let mut s = Shell::open(dir, Vec2::new(1280.0, 850.0), 1.0);
    // No idle autosave or refresh in the middle of the steps.
    s.app.frozen_now = Some(Instant::now());
    s.select("Note.md");
    s.app.mode = Mode::Write;
    s.settle();
    let end = current_text(&s).chars().count();
    caret(&mut s, end);
    run(&mut s, "insert template meeting");
    let (today, time) = crate::dates::now();
    let year = crate::date_format::format("YYYY", today, time);
    let month = crate::date_format::format("MMMM", today, time);
    assert_eq!(
        current_text(&s),
        format!(
            "---\nstatus: draft\ntype: meeting\n---\n# Note\n\nBody\nYear {year} for Note, {month}.\n"
        )
    );
    assert!(
        s.app
            .notice
            .as_deref()
            .is_some_and(|n| n.contains("added 1 property")),
        "{:?}",
        s.app.notice
    );
    // The insert is one undoable edit: the caret sits after the inserted text.
    let id = s.app.current.clone().unwrap();
    let editor = super::super::link_editor::editor_id(&id);
    let at = egui::text_edit::TextEditState::load(&s.ctx, editor)
        .and_then(|st| st.cursor.char_range())
        .map(|r| r.primary.index)
        .unwrap();
    assert_eq!(at, current_text(&s).chars().count());
    // Insert the date on its own, in the format from settings.
    run(&mut s, "insert current date");
    let date = crate::date_format::format("YYYY-MM-DD", today, time);
    assert!(
        current_text(&s).ends_with(&format!("{month}.\n{date}")),
        "{}",
        current_text(&s)
    );
}

#[test]
fn extracting_a_heading_moves_its_section_into_a_note_and_leaves_a_link() {
    let plan =
        "# Plan\n\nIntro\n\n## Budget\n\nCosts here\n\n### Detail\n\nMore\n\n## Later\n\nEnd\n";
    let dir = notebook(&[("Welcome.md", "# Welcome\n"), ("Work/Plan.md", plan)]);
    let root = dir.path().to_path_buf();
    let mut s = Shell::open(dir, Vec2::new(1280.0, 850.0), 1.0);
    s.app.frozen_now = Some(Instant::now());
    s.select("Work/Plan.md");
    s.app.mode = Mode::Write;
    s.settle();
    let inside = plan[..plan.find("Costs").unwrap()].chars().count() + 2;
    caret(&mut s, inside);
    run(&mut s, "extract this heading");
    s.wait_idle();
    assert_eq!(
        fs::read_to_string(root.join("Work/Budget.md")).unwrap(),
        "# Budget\n\nCosts here\n\n### Detail\n\nMore\n"
    );
    assert_eq!(
        current_text(&s),
        "# Plan\n\nIntro\n\n[[Budget]]\n\n## Later\n\nEnd\n"
    );
    assert_eq!(
        s.app.buffers[s.app.current.as_ref().unwrap()].path,
        "Work/Plan.md"
    );
    assert!(
        s.app
            .notice
            .as_deref()
            .is_some_and(|n| n.contains("Moved the section “Budget”")),
        "{:?}",
        s.app.notice
    );
    // With "an embed" set, the next extraction leaves an embed.
    let mut next = s.app.notebook_settings.settings.clone();
    next.composer.after_extract = "embed".into();
    let ctx = s.ctx.clone();
    s.app.change_settings(&ctx, next);
    let at = current_text(&s).find("End").unwrap();
    caret(&mut s, at);
    run(&mut s, "extract this heading");
    s.wait_idle();
    assert!(root.join("Work/Later.md").is_file());
    assert_eq!(
        current_text(&s),
        "# Plan\n\nIntro\n\n[[Budget]]\n\n![[Later]]\n"
    );
}

#[test]
fn a_pinned_command_is_listed_first_and_kept_in_settings() {
    let dir = notebook(&[("Welcome.md", "# Welcome\n")]);
    let root = dir.path().to_path_buf();
    let mut s = Shell::open(dir, Vec2::new(1280.0, 850.0), 1.0);
    s.frame(vec![key(egui::Key::P, true)]);
    s.settle();
    assert!(s.node("Search notes").top() < s.node("Show Graph view").top());
    s.frame(vec![egui::Event::Text("random note".into())]);
    s.settle();
    s.click("Pin Open a random note");
    assert_eq!(s.app.notebook_settings.settings.palette.pinned, ["Random"]);
    s.frame(vec![key(egui::Key::Escape, false)]);
    s.settle();
    s.frame(vec![key(egui::Key::P, true)]);
    s.settle();
    // Pinned first, ahead of the usual first command.
    assert!(has(&s, "Unpin Open a random note"));
    assert!(s.node("Open a random note").top() < s.node("Search notes").top());
    s.frame(vec![key(egui::Key::Escape, false)]);
    // Saved in the notebook's settings shortly after.
    until(&mut s, "settings to be written", |_| {
        fs::read_to_string(root.join(".note-lab/settings.json"))
            .is_ok_and(|t| t.contains("\"pinned\"") && t.contains("\"Random\""))
    });
}

const PAIR: &str = r#"{"nodes":[
  {"id":"a","type":"text","text":"A","x":0,"y":0,"width":200,"height":100},
  {"id":"b","type":"text","text":"B","x":420,"y":220,"width":200,"height":100}
],"edges":[{"id":"ab","fromNode":"a","toNode":"b","label":"then"}]}"#;

fn saved_board(s: &mut Shell, root: &Path) -> crate::canvas::Canvas {
    for _ in 0..12 {
        s.frame(vec![]);
    }
    s.wait_idle();
    crate::canvas::Canvas::parse(&fs::read_to_string(root.join("Board.canvas")).unwrap()).unwrap()
}

#[test]
fn copied_canvas_cards_paste_as_new_copies_with_their_connection() {
    let dir = notebook(&[("Welcome.md", "# Welcome\n"), ("Board.canvas", PAIR)]);
    let root = dir.path().to_path_buf();
    let mut s = Shell::open(dir, Vec2::new(1280.0, 850.0), 1.0);
    let ctx = s.ctx.clone();
    s.app.open_canvas(&ctx, "Board.canvas");
    s.settle();
    let b = s.node("text card B");
    s.frame(vec![key(egui::Key::A, true)]);
    s.settle();
    s.frame(vec![egui::Event::Copy]);
    let copied = s
        .output
        .platform_output
        .commands
        .iter()
        .find_map(|c| match c {
            egui::OutputCommand::CopyText(t) => Some(t.clone()),
            _ => None,
        })
        .expect("the cards go to the clipboard");
    assert!(copied.contains("\"nodes\"") && copied.contains("\"fromNode\""));
    // Paste where the pointer is: two new cards and their connection.
    let at = b.right_bottom() + Vec2::new(40.0, 40.0);
    s.frame(vec![egui::Event::PointerMoved(at)]);
    s.frame(vec![egui::Event::Paste(copied.clone())]);
    s.settle();
    let board = canvas_view::board(&s.ctx).unwrap();
    assert_eq!(board.canvas.nodes.len(), 4);
    assert_eq!(board.canvas.edges.len(), 2);
    let new: Vec<_> = board
        .canvas
        .nodes
        .iter()
        .filter(|n| n.id != "a" && n.id != "b")
        .collect();
    assert_eq!(new.len(), 2);
    assert_eq!(board.selection.len(), 2, "the copies are selected");
    let edge = board.canvas.edges.iter().find(|e| e.id != "ab").unwrap();
    assert!(new.iter().any(|n| n.id == edge.from_node) && new.iter().any(|n| n.id == edge.to_node));
    assert_eq!(edge.label.as_deref(), Some("then"));
    // ⌘D duplicates the selection beside itself.
    s.frame(vec![key(egui::Key::D, true)]);
    s.settle();
    assert_eq!(canvas_view::board(&s.ctx).unwrap().canvas.nodes.len(), 6);
    // ⌘Z takes the duplicate back in one step.
    s.frame(vec![key(egui::Key::Z, true)]);
    s.settle();
    assert_eq!(canvas_view::board(&s.ctx).unwrap().canvas.nodes.len(), 4);
    let c = saved_board(&mut s, &root);
    assert_eq!((c.nodes.len(), c.edges.len()), (4, 2));
    // Pasted into another canvas, the same text works too.
    fs::write(root.join("Other.canvas"), "").unwrap();
    s.app.open_canvas(&ctx, "Other.canvas");
    s.settle();
    s.frame(vec![egui::Event::Paste(copied)]);
    s.settle();
    assert_eq!(canvas_view::board(&s.ctx).unwrap().canvas.nodes.len(), 2);
}

#[test]
fn a_selection_aligns_left_and_a_read_only_board_refuses_changes() {
    let three = r#"{"nodes":[
      {"id":"a","type":"text","text":"A","x":40,"y":0,"width":200,"height":100},
      {"id":"b","type":"text","text":"B","x":500,"y":150,"width":160,"height":100},
      {"id":"c","type":"text","text":"C","x":260,"y":320,"width":120,"height":100}
    ],"edges":[]}"#;
    let dir = notebook(&[("Welcome.md", "# Welcome\n"), ("Board.canvas", three)]);
    let root = dir.path().to_path_buf();
    let mut s = Shell::open(dir, Vec2::new(1280.0, 850.0), 1.0);
    let ctx = s.ctx.clone();
    s.app.open_canvas(&ctx, "Board.canvas");
    s.settle();
    s.frame(vec![key(egui::Key::A, true)]);
    s.settle();
    s.click("Arrange");
    s.click("Align left edges");
    let board = canvas_view::board(&s.ctx).unwrap();
    assert!(
        board.canvas.nodes.iter().all(|n| n.x == 40),
        "{:?}",
        board.canvas.nodes
    );
    let c = saved_board(&mut s, &root);
    assert!(c.nodes.iter().all(|n| n.x == 40));
    // Read-only: dragging a card changes nothing.
    s.click("Read-only");
    assert!(canvas_view::board(&s.ctx).unwrap().read_only);
    let a = s.node("text card A");
    drag(&mut s, a.center(), a.center() + Vec2::new(150.0, 90.0));
    let board = canvas_view::board(&s.ctx).unwrap();
    let a = board.canvas.nodes.iter().find(|n| n.id == "a").unwrap();
    assert_eq!((a.x, a.y), (40, 0));
    s.frame(vec![key(egui::Key::Delete, false)]);
    s.settle();
    assert_eq!(canvas_view::board(&s.ctx).unwrap().canvas.nodes.len(), 3);
}

#[test]
fn a_canvas_exports_as_a_png_drawn_by_the_board() {
    let dir = notebook(&[("Welcome.md", "# Welcome\n"), ("Board.canvas", PAIR)]);
    let root = dir.path().to_path_buf();
    let mut s = Shell::open(dir, Vec2::new(1280.0, 850.0), 1.0);
    let ctx = s.ctx.clone();
    s.app.open_canvas(&ctx, "Board.canvas");
    s.settle();
    run(&mut s, "export canvas as image");
    until(&mut s, "the exported picture", |s| s.app.busy.is_none());
    s.settle();
    let file = root.join("attachments/Board.png");
    assert!(file.is_file(), "{:?}", s.app.notice);
    let picture =
        image::load_from_memory_with_format(&fs::read(&file).unwrap(), image::ImageFormat::Png)
            .unwrap()
            .to_rgba8();
    // The board's bounds (620 × 320) plus a margin, at two pixels a point.
    assert_eq!((picture.width(), picture.height()), (1400, 800));
    // Cards, text and the connection are drawn: many colours, not a blank.
    let mut colours = std::collections::HashSet::new();
    for p in picture.pixels().step_by(7) {
        colours.insert(p.0);
    }
    assert!(colours.len() > 20, "{} colours", colours.len());
    assert!(
        s.app
            .notice
            .as_deref()
            .is_some_and(|n| n.contains("attachments/Board.png")),
        "{:?}",
        s.app.notice
    );
    // The board on screen is unchanged and still open.
    assert_eq!(canvas_view::board(&s.ctx).unwrap().canvas.nodes.len(), 2);
}

const TASKS: [(&str, &str); 4] = [
    ("Welcome.md", "# Welcome\n"),
    ("Alpha.md", "---\nstatus: open\n---\n# Alpha\n"),
    ("Beta.md", "---\nstatus: done\n---\n# Beta\n"),
    ("Gamma.md", "---\nstatus: open\n---\n# Gamma\n"),
];

#[test]
fn a_bases_board_moves_a_card_to_another_column_by_setting_its_property() {
    let dir = notebook(&TASKS);
    let root = dir.path().to_path_buf();
    let mut s = Shell::open(dir, Vec2::new(1280.0, 850.0), 1.0);
    run(&mut s, "properties table");
    assert!(table::is_open(&s.ctx));
    s.click("Board");
    s.click("Group by");
    s.click("Group by status");
    let v = table::view(&s.ctx);
    let labels: Vec<String> = s
        .output
        .platform_output
        .accesskit_update
        .as_ref()
        .unwrap()
        .nodes
        .iter()
        .filter_map(|(_, n)| n.label().map(str::to_owned))
        .collect();
    assert!(
        has(&s, "Column open, 2 notes") && has(&s, "Column done, 1 note"),
        "{:?} {:?} {labels:?}",
        v.layout,
        v.group
    );
    let card = s.node("Board card Alpha");
    let done = s.node("Column done, 1 note");
    drag(&mut s, card.center(), done.center() + Vec2::new(0.0, 120.0));
    s.wait_idle();
    assert_eq!(
        fs::read_to_string(root.join("Alpha.md")).unwrap(),
        "---\nstatus: done\n---\n# Alpha\n"
    );
    until(&mut s, "the columns to follow", |s| {
        has(s, "Column done, 2 notes")
    });
    assert!(has(&s, "Column open, 1 note"));
    // The List layout: a line per note.
    s.click("List");
    assert!(has(&s, "List item Alpha") && has(&s, "List item Gamma"));
}

#[test]
fn an_embedded_base_shows_its_rows_in_read_view() {
    let mut files: Vec<(&str, &str)> = TASKS.to_vec();
    files.push((
        "Tasks.base",
        "filters:\n  and:\n    - status == \"open\"\nviews:\n  - type: table\n    name: Open\n    order:\n      - file.name\n      - note.status\n",
    ));
    files.push((
        "Dash.md",
        "# Dash\n\n![[Tasks.base]]\n\n```base\nviews:\n  - type: table\n    name: Everything\n```\n",
    ));
    let dir = notebook(&files);
    let mut s = Shell::open(dir, Vec2::new(1280.0, 850.0), 1.0);
    s.select("Dash.md");
    s.app.mode = Mode::Read;
    s.settle();
    until(&mut s, "the embedded base", |s| {
        showing(s, "Tasks · Open · 2 notes")
    });
    let caption = s.text("Tasks · Open · 2 notes");
    let next = s
        .texts()
        .into_iter()
        .find(|(t, _)| t.starts_with("Embedded base · Everything · "))
        .map(|(_, r)| r)
        .expect("the ```base block shows its view too");
    assert!(next.top() > caption.bottom());
    let below: Vec<String> = s
        .texts()
        .into_iter()
        .filter(|(_, r)| r.top() > caption.bottom() && r.bottom() < next.top())
        .filter(|(_, r)| r.left() >= caption.left() - 2.0)
        .map(|(t, _)| t)
        .collect();
    assert!(
        below.contains(&"Alpha".to_owned()) && below.contains(&"Gamma".to_owned()),
        "{below:?}"
    );
    assert!(!below.contains(&"Beta".to_owned()), "{below:?}");
    assert!(below.contains(&"open".to_owned()), "{below:?}");
    // A ```base block shows its own view.
    assert!(
        s.texts()
            .iter()
            .any(|(t, _)| t.starts_with("Embedded base · Everything · ")),
        "{:?}",
        s.texts()
    );
}

/// Bounds of the first accessible node whose label starts with `prefix`.
fn node_starting(s: &Shell, prefix: &str) -> egui::Rect {
    let update = s.output.platform_output.accesskit_update.as_ref().unwrap();
    let (_, node) = update
        .nodes
        .iter()
        .find(|(_, n)| n.label().is_some_and(|l| l.starts_with(prefix)))
        .unwrap_or_else(|| panic!("no accessible {prefix:?}…"));
    let b = node.bounds().unwrap();
    egui::Rect::from_min_max(
        egui::pos2(b.x0 as f32, b.y0 as f32),
        egui::pos2(b.x1 as f32, b.y1 as f32),
    )
}
fn tap(s: &mut Shell, at: egui::Pos2) {
    s.frame(vec![egui::Event::PointerMoved(at)]);
    for pressed in [true, false] {
        s.frame(vec![press(at, pressed, s.held)]);
    }
    s.frame(vec![egui::Event::PointerGone]);
    s.settle();
}

#[test]
fn a_deleted_notes_saved_copy_is_restored_from_the_history_dialog() {
    let dir = notebook(&[("Welcome.md", "# Welcome\n"), ("Gone.md", "first words")]);
    let root = dir.path().to_path_buf();
    {
        let v = Vault::open(&root).unwrap();
        let s = v.snapshot().unwrap();
        let gone = s.notes.iter().find(|n| n.path == "Gone.md").unwrap();
        let (saved, _) = v
            .save_and_snapshot(&gone.id, &gone.revision, "later words")
            .unwrap();
        v.trash(&gone.id, &saved.revision).unwrap();
    }
    let mut s = Shell::open(dir, Vec2::new(1280.0, 850.0), 1.0);
    run(&mut s, "show saved history");
    s.wait_idle();
    s.click("Deleted notes…");
    s.wait_idle();
    assert!(has(&s, "Gone.md"), "the deleted note is listed");
    s.click("Gone.md");
    s.wait_idle();
    let copy = node_starting(&s, "Kept");
    tap(&mut s, copy.center());
    s.wait_idle();
    assert!(showing(&s, "first words"));
    s.click("Restore as a new note");
    s.wait_idle();
    assert_eq!(
        fs::read_to_string(root.join("Gone.md")).unwrap(),
        "first words"
    );
    assert_eq!(
        s.app.buffers[s.app.current.as_ref().unwrap()].path,
        "Gone.md"
    );
    assert!(
        s.app
            .notice
            .as_deref()
            .is_some_and(|n| n.contains("Restored")),
        "{:?}",
        s.app.notice
    );
}

#[test]
fn the_workspaces_manager_renames_saves_over_loads_and_deletes() {
    let dir = notebook(&[("Welcome.md", "# Welcome\n"), ("Other.md", "# Other\n")]);
    let root = dir.path().to_path_buf();
    let mut s = Shell::open(dir, Vec2::new(1280.0, 850.0), 1.0);
    for name in ["Writing", "Reading"] {
        run(&mut s, "save layout as workspace");
        s.frame(vec![egui::Event::Text(name.into())]);
        s.frame(vec![key(egui::Key::Enter, false)]);
        s.wait_idle();
    }
    let saved = |root: &Path| fs::read_to_string(root.join(".note-lab/workspaces.json")).unwrap();
    assert!(saved(&root).contains("Writing") && saved(&root).contains("Reading"));
    run(&mut s, "manage workspaces");
    assert!(has(&s, "Load Writing") && has(&s, "Delete workspace Reading"));
    // Rename.
    s.click("Rename Writing");
    for _ in 0.."Writing".len() {
        s.frame(vec![key(egui::Key::Backspace, false)]);
    }
    s.frame(vec![egui::Event::Text("Drafting".into())]);
    s.settle();
    s.click("Rename");
    s.wait_idle();
    assert!(saved(&root).contains("Drafting") && !saved(&root).contains("Writing"));
    // Delete asks first.
    s.click("Delete workspace Reading");
    s.click("Delete Reading");
    s.wait_idle();
    assert!(!saved(&root).contains("Reading"));
    // Save over, then load: the other note's layout comes back.
    s.select("Other.md");
    s.click("Save over Drafting");
    s.wait_idle();
    s.select("Welcome.md");
    s.click("Load Drafting");
    assert_eq!(
        s.app.buffers[s.app.current.as_ref().unwrap()].path,
        "Other.md"
    );
}

#[test]
fn a_link_to_a_new_unique_note_goes_in_at_the_caret() {
    let dir = notebook(&[
        ("Welcome.md", "# Welcome\n\nIdea: \n"),
        (
            "Templates/Zettel.md",
            "# {{title}}\n\nMade {{date:YYYY}}.\n",
        ),
    ]);
    let root = dir.path().to_path_buf();
    let mut s = Shell::open(dir, Vec2::new(1280.0, 850.0), 1.0);
    s.app.frozen_now = Some(Instant::now());
    let mut next = s.app.notebook_settings.settings.clone();
    next.unique_notes.prefix = "[Z]YYMMDD".into();
    next.unique_notes.folder = "Cards".into();
    next.unique_notes.template = "Templates/Zettel".into();
    let ctx = s.ctx.clone();
    s.app.change_settings(&ctx, next);
    s.app.mode = Mode::Write;
    s.settle();
    let end = current_text(&s).chars().count() - 1;
    caret(&mut s, end);
    run(&mut s, "insert link to new unique note");
    s.wait_idle();
    let (today, time) = crate::dates::now();
    let stem = format!("Z{}", crate::date_format::format("YYMMDD", today, time));
    let year = crate::date_format::format("YYYY", today, time);
    assert_eq!(
        fs::read_to_string(root.join(format!("Cards/{stem}.md"))).unwrap(),
        format!("# {stem}\n\nMade {year}.\n")
    );
    // The link is written the way links to notes in folders are written here.
    let text = current_text(&s);
    assert!(
        text == format!("# Welcome\n\nIdea: [[{stem}]]\n")
            || text == format!("# Welcome\n\nIdea: [[Cards/{stem}]]\n"),
        "{text}"
    );
    assert_eq!(
        s.app.buffers[s.app.current.as_ref().unwrap()].path,
        "Welcome.md",
        "the current note stays open"
    );
}
