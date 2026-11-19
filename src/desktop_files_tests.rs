//! The file tree and file management through the app's real frames (files
//! slice): empty folders and every file type, sorting, renaming a folder
//! from its menu, selecting several items and moving them, dragging a note
//! into the editor, the notebook trash, and excluded files.
use super::*;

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
fn root(s: &Shell) -> PathBuf {
    s.app.vault.as_ref().unwrap().root().to_path_buf()
}
fn has(s: &Shell, name: &str) -> bool {
    s.output
        .platform_output
        .accesskit_update
        .as_ref()
        .is_some_and(|u| u.nodes.iter().any(|(_, n)| n.label() == Some(name)))
}
fn until(s: &mut Shell, what: &str, done: impl Fn(&Shell) -> bool) {
    let start = std::time::Instant::now();
    while !done(s) {
        assert!(
            start.elapsed() < Duration::from_secs(40),
            "timed out waiting for {what}"
        );
        std::thread::sleep(Duration::from_millis(15));
        s.frame(vec![]);
    }
}
/// Wait (generously: the machine may be busy) for background work.
fn idle(s: &mut Shell) {
    s.settle();
    until(s, "background work", |s| s.app.busy.is_none());
    s.settle();
}
/// Wait for background work, then for the tree to list `name`.
fn settled_with(s: &mut Shell, name: &str) {
    idle(s);
    until(s, name, |s| has(s, name));
}
fn press(s: &mut Shell, at: egui::Pos2, button: egui::PointerButton, held: egui::Modifiers) {
    s.frame(vec![egui::Event::PointerMoved(at)]);
    for pressed in [true, false] {
        s.frame(vec![egui::Event::PointerButton {
            pos: at,
            button,
            pressed,
            modifiers: held,
        }]);
    }
    s.frame(vec![egui::Event::PointerGone]);
    s.settle();
}
fn right_click(s: &mut Shell, name: &str) {
    let at = s.node(name).center();
    press(s, at, egui::PointerButton::Secondary, egui::Modifiers::NONE);
}
/// The top of each title's text in the sidebar.
fn sidebar_y(s: &Shell, title: &str) -> f32 {
    s.texts()
        .into_iter()
        .find(|(t, r)| t == title && r.right() <= 230.0)
        .unwrap_or_else(|| panic!("{title} is not in the sidebar"))
        .1
        .top()
}
/// The centre of the text field with this accessible label.
fn text_field(s: &Shell, name: &str) -> egui::Pos2 {
    use egui::accesskit::Role;
    let update = s.output.platform_output.accesskit_update.as_ref().unwrap();
    let (_, node) = update
        .nodes
        .iter()
        .find(|(_, n)| {
            matches!(n.role(), Role::TextInput | Role::MultilineTextInput)
                && n.label() == Some(name)
        })
        .unwrap_or_else(|| panic!("no field {name:?}"));
    let b = node.bounds().unwrap();
    egui::pos2(((b.x0 + b.x1) / 2.0) as f32, ((b.y0 + b.y1) / 2.0) as f32)
}
fn palette(s: &mut Shell, query: &str) {
    s.frame(vec![key(egui::Key::P, true)]);
    s.settle();
    s.frame(vec![egui::Event::Text(query.into())]);
    s.frame(vec![key(egui::Key::Enter, false)]);
    s.settle();
}

#[test]
fn the_tree_shows_empty_folders_and_every_file_type_with_hover_times() {
    let dir = notebook(&[
        ("Welcome.md", "# Welcome\n"),
        ("Board.canvas", "{\"nodes\":[],\"edges\":[]}"),
        ("Tasks.base", "views:\n  - type: table\n    name: Table\n"),
        ("pics/photo.png", "not really a png"),
    ]);
    fs::create_dir_all(dir.path().join("Empty/Inner")).unwrap();
    fs::create_dir_all(dir.path().join(".hidden")).unwrap();
    let mut s = Shell::open(dir, Vec2::new(1280.0, 850.0), 1.0);
    settled_with(&mut s, "Empty folder, 0 notes");
    assert!(has(&s, "Board.canvas\nBoard.canvas"));
    assert!(has(&s, "Tasks.base\nTasks.base"));
    assert!(has(&s, "pics folder, 0 notes"));
    assert!(!has(&s, ".hidden folder, 0 notes"));
    // Opening folders shows what is inside, empty ones included.
    s.click("pics folder, 0 notes");
    s.click("Empty folder, 0 notes");
    assert!(has(&s, "photo.png\npics/photo.png"));
    assert!(has(&s, "Inner folder, 0 notes"));
    // Resting on a row shows its times.
    let at = s.node("Board.canvas\nBoard.canvas").center();
    s.frame(vec![egui::Event::PointerMoved(at)]);
    for _ in 0..12 {
        s.frame(vec![]);
    }
    assert!(
        s.texts().iter().any(|(t, _)| t.starts_with("Modified ")),
        "no times shown: {:?}",
        s.texts().iter().map(|(t, _)| t.clone()).collect::<Vec<_>>()
    );
    s.frame(vec![egui::Event::PointerGone]);
    // Clicking a canvas opens it.
    s.click("Board.canvas\nBoard.canvas");
    assert!(super::super::canvas_view::is_open(&s.ctx));
    super::super::canvas_view::close(&s.ctx);
    // With "Show all file types" off, only folders and notes remain.
    let mut next = s.app.notebook_settings.settings.clone();
    next.files.show_all_types = false;
    s.app.change_settings(&s.ctx, next);
    s.settle();
    assert!(!has(&s, "Board.canvas\nBoard.canvas"));
    assert!(has(&s, "Empty folder, 0 notes"));
    assert!(has(&s, "Welcome\nWelcome.md"));
}

#[test]
fn sorting_by_modified_time_reorders_the_tree() {
    let dir = notebook(&[
        ("Alpha.md", "# Alpha\n"),
        ("Beta.md", "# Beta\n"),
        ("Gamma.md", "# Gamma\n"),
    ]);
    let now = std::time::SystemTime::now();
    for (name, ago) in [("Alpha.md", 3_000), ("Beta.md", 9_000), ("Gamma.md", 60)] {
        fs::File::options()
            .write(true)
            .open(dir.path().join(name))
            .unwrap()
            .set_modified(now - Duration::from_secs(ago))
            .unwrap();
    }
    let mut s = Shell::open(dir, Vec2::new(1280.0, 850.0), 1.0);
    idle(&mut s);
    let order = |s: &Shell| {
        let mut titles = ["Alpha", "Beta", "Gamma"];
        titles.sort_by(|a, b| sidebar_y(s, a).total_cmp(&sidebar_y(s, b)));
        titles
    };
    assert_eq!(order(&s), ["Alpha", "Beta", "Gamma"]);
    // The sort menu beside the notebook's name.
    s.click("Sort order");
    s.click("Modified, newest first");
    until(&mut s, "the new order", |s| {
        order(s) == ["Gamma", "Alpha", "Beta"]
    });
    assert_eq!(s.app.notebook_settings.settings.files.sort, "modified-new");
    s.click("Sort order");
    s.click("Name, Z to A");
    assert_eq!(order(&s), ["Gamma", "Beta", "Alpha"]);
}

#[test]
fn renaming_a_folder_from_its_menu_rewrites_links_in_other_notes() {
    let dir = notebook(&[
        (
            "Welcome.md",
            "# Welcome\n\nSee [the plan](Projects/Plan.md).\n",
        ),
        ("Projects/Plan.md", "# Plan\n\nSteps.\n"),
        ("Projects/diagram.png", "png"),
        ("Notes.md", "![d](Projects/diagram.png)\n"),
    ]);
    let mut s = Shell::open(dir, Vec2::new(1280.0, 850.0), 1.0);
    settled_with(&mut s, "Projects folder, 1 note");
    right_click(&mut s, "Projects folder, 1 note");
    s.click("Rename…");
    // The name field has the folder's name, selected by ⌘A and replaced.
    s.frame(vec![key(egui::Key::A, true)]);
    s.frame(vec![egui::Event::Text("Work".into())]);
    s.settle();
    s.click("Rename");
    idle(&mut s);
    let root = root(&s);
    assert!(root.join("Work/Plan.md").is_file());
    assert!(root.join("Work/diagram.png").is_file());
    assert!(!root.join("Projects").exists());
    assert_eq!(
        fs::read_to_string(root.join("Welcome.md")).unwrap(),
        "# Welcome\n\nSee [the plan](Work/Plan.md).\n"
    );
    assert_eq!(
        fs::read_to_string(root.join("Notes.md")).unwrap(),
        "![d](Work/diagram.png)\n"
    );
    let notice = s.app.notice.clone().unwrap_or_default();
    assert!(notice.contains("Updated 2 links"), "{notice}");
    settled_with(&mut s, "Work folder, 1 note");
}

#[test]
fn several_items_are_selected_with_command_click_and_moved_together() {
    let dir = notebook(&[
        (
            "Welcome.md",
            "# Welcome\n\nSee [[One]] and [two](Two.md).\n",
        ),
        ("One.md", "# One\n"),
        ("Two.md", "# Two\n"),
        ("Three.md", "# Three\n"),
    ]);
    fs::create_dir(dir.path().join("Shelf")).unwrap();
    let mut s = Shell::open(dir, Vec2::new(1280.0, 850.0), 1.0);
    settled_with(&mut s, "Shelf folder, 0 notes");
    s.click("One\nOne.md");
    let two = s.node("Two\nTwo.md").center();
    press(
        &mut s,
        two,
        egui::PointerButton::Primary,
        egui::Modifiers::COMMAND,
    );
    let chosen = super::super::files_view::selection(&s.ctx);
    assert_eq!(
        chosen.paths.iter().map(String::as_str).collect::<Vec<_>>(),
        ["One.md", "Two.md"]
    );
    // ⇧-click selects a range in the order shown.
    let three = s.node("Three\nThree.md").center();
    press(
        &mut s,
        three,
        egui::PointerButton::Primary,
        egui::Modifiers::SHIFT,
    );
    assert_eq!(super::super::files_view::selection(&s.ctx).paths.len(), 2);
    // Back to One and Two, then move both from the menu.
    s.click("One\nOne.md");
    press(
        &mut s,
        two,
        egui::PointerButton::Primary,
        egui::Modifiers::COMMAND,
    );
    assert_eq!(super::super::files_view::selection(&s.ctx).paths.len(), 2);
    right_click(&mut s, "Two\nTwo.md");
    s.click("Move to…");
    s.frame(vec![egui::Event::Text("Shelf".into())]);
    s.settle();
    s.click("Move");
    idle(&mut s);
    let root = root(&s);
    assert!(root.join("Shelf/One.md").is_file() && root.join("Shelf/Two.md").is_file());
    assert!(root.join("Three.md").is_file());
    assert_eq!(
        fs::read_to_string(root.join("Welcome.md")).unwrap(),
        "# Welcome\n\nSee [[One]] and [two](Shelf/Two.md).\n"
    );
    settled_with(&mut s, "Shelf folder, 2 notes");
}

#[test]
fn dragging_a_note_onto_a_folder_moves_it_and_into_the_editor_links_it() {
    let dir = notebook(&[
        ("Welcome.md", "# Welcome\n\nStart here.\n"),
        ("Target.md", "# Target\n"),
        ("Loose.md", "# Loose\n"),
    ]);
    fs::create_dir(dir.path().join("Box")).unwrap();
    let mut s = Shell::open(dir, Vec2::new(1280.0, 850.0), 1.0);
    s.app.mode = Mode::Write;
    settled_with(&mut s, "Box folder, 0 notes");
    let welcome = s.app.current.clone().unwrap();
    let drag = |s: &mut Shell, from: egui::Pos2, to: egui::Pos2| {
        s.frame(vec![egui::Event::PointerMoved(from)]);
        s.frame(vec![egui::Event::PointerButton {
            pos: from,
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: egui::Modifiers::NONE,
        }]);
        for step in 1..=8 {
            let p = from + (to - from) * (step as f32 / 8.0);
            s.frame(vec![egui::Event::PointerMoved(p)]);
        }
        s.frame(vec![egui::Event::PointerButton {
            pos: to,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: egui::Modifiers::NONE,
        }]);
        s.frame(vec![egui::Event::PointerGone]);
        s.settle();
    };
    // Into the editor: a link at the drop point, as one undoable edit.
    let editor = s.node("Note text");
    let before = s.app.buffers[&welcome].text.clone();
    let from = s.node("Target\nTarget.md").center();
    drag(
        &mut s,
        from,
        egui::pos2(editor.left() + 400.0, editor.top() + 6.0),
    );
    let after = s.app.buffers[&welcome].text.clone();
    assert!(after.contains("[Target](Target.md)"), "{after:?}");
    assert_eq!(after.replace("[Target](Target.md)", ""), before);
    s.frame(vec![key(egui::Key::Z, true)]);
    s.settle();
    assert_eq!(s.app.buffers[&welcome].text, before);
    // Onto a folder: moved there (no links to rewrite, so no question).
    let from = s.node("Loose\nLoose.md").center();
    let to = s.node("Box folder, 0 notes").center();
    drag(&mut s, from, to);
    idle(&mut s);
    assert!(root(&s).join("Box/Loose.md").is_file());
    settled_with(&mut s, "Box folder, 1 note");
}

#[test]
fn a_deleted_note_goes_to_the_trash_and_comes_back_from_the_trash_view() {
    let dir = notebook(&[
        ("Welcome.md", "# Welcome\n"),
        ("Old.md", "# Old\n\nKeep me.\n"),
    ]);
    let mut s = Shell::open(dir, Vec2::new(1280.0, 850.0), 1.0);
    settled_with(&mut s, "Old\nOld.md");
    let old = s
        .app
        .snapshot
        .as_ref()
        .unwrap()
        .notes
        .iter()
        .find(|n| n.path == "Old.md")
        .unwrap()
        .id
        .clone();
    right_click(&mut s, "Old\nOld.md");
    s.click("Delete…");
    s.click("Move to trash");
    idle(&mut s);
    let root = root(&s);
    assert!(!root.join("Old.md").exists());
    assert!(s.app.snapshot.as_ref().unwrap().note(&old).is_err());
    // A new note takes the name meanwhile.
    fs::write(root.join("Old.md"), "# Newer\n").unwrap();
    palette(&mut s, "show notebook trash");
    until(&mut s, "the trash list", |s| has(s, "Restore Old.md"));
    s.click("Restore Old.md");
    idle(&mut s);
    // The restore runs as a background job; under load it can finish after
    // the app first looks idle (W5a gate note), so wait for the file itself.
    let restored = root.join("Old 2.md");
    until(&mut s, "the restored note", |_| restored.exists());
    assert_eq!(
        fs::read_to_string(&restored).unwrap(),
        "# Old\n\nKeep me.\n"
    );
    // It keeps its identity, so its history and pins follow it.
    let snapshot = s.app.snapshot.clone().unwrap();
    assert_eq!(snapshot.note(&old).unwrap().path, "Old 2.md");
    until(&mut s, "an empty trash", |s| {
        s.texts()
            .iter()
            .any(|(t, _)| t == "The notebook trash is empty.")
    });
}

#[test]
fn an_excluded_folder_leaves_the_tree_and_search() {
    let dir = notebook(&[
        ("Welcome.md", "# Welcome\n"),
        ("Garden.md", "# Garden\n\nTomatoes in the garden.\n"),
        (
            "Archive/Old garden.md",
            "# Old garden\n\nLast year's garden.\n",
        ),
    ]);
    let mut s = Shell::open(dir, Vec2::new(1280.0, 850.0), 1.0);
    settled_with(&mut s, "Archive folder, 1 note");
    // Settings → Files → Excluded files.
    s.frame(vec![key(egui::Key::Comma, true)]);
    s.settle();
    s.click("Files");
    // The field is further down the page: scroll to it.
    let page = s.node("Files").center() + Vec2::new(320.0, 0.0);
    s.frame(vec![egui::Event::PointerMoved(page)]);
    for _ in 0..3 {
        s.frame(vec![egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: Vec2::new(0.0, -400.0),
            modifiers: egui::Modifiers::NONE,
        }]);
    }
    s.frame(vec![egui::Event::PointerGone]);
    for _ in 0..20 {
        s.frame(vec![]);
    }
    let field = text_field(&s, "Excluded files");
    press(
        &mut s,
        field,
        egui::PointerButton::Primary,
        egui::Modifiers::NONE,
    );
    s.frame(vec![egui::Event::Text("Archive".into())]);
    s.settle();
    // Leaving the field keeps the patterns.
    s.click("Files");
    s.settle();
    assert_eq!(
        s.app.notebook_settings.settings.files.excluded,
        ["Archive".to_owned()]
    );
    s.frame(vec![key(egui::Key::Escape, false)]);
    s.settle();
    until(&mut s, "the folder to go", |s| {
        !has(s, "Archive folder, 1 note")
    });
    assert!(has(&s, "Garden\nGarden.md"));
    // Search lists only what is not excluded.
    s.frame(vec![key(egui::Key::K, true)]);
    s.settle();
    s.frame(vec![egui::Event::Text("garden".into())]);
    s.settle();
    let found: Vec<String> = s.app.search_rows.iter().map(|r| r.path.clone()).collect();
    assert!(found.contains(&"Garden.md".to_owned()), "{found:?}");
    assert!(
        !found.iter().any(|p| p.starts_with("Archive/")),
        "{found:?}"
    );
    // The graph's notes leave it too.
    let snapshot = s.app.snapshot.clone().unwrap();
    let graph = s.app.graph_snapshot(snapshot);
    assert!(graph.notes.iter().all(|n| !n.path.starts_with("Archive/")));
    assert_eq!(graph.notes.len(), 2);
}

#[test]
fn attach_file_from_the_palette_copies_into_the_notes_folder_and_links_it() {
    let dir = notebook(&[("Notes/Day.md", "# Day\n\n")]);
    let outside = tempfile::tempdir_in(work()).unwrap();
    let picked = outside.path().join("scan.pdf");
    fs::write(&picked, b"%PDF-1.4").unwrap();
    let mut s = Shell::open(dir, Vec2::new(1280.0, 850.0), 1.0);
    // Attachments beside the note, in a subfolder.
    let mut next = s.app.notebook_settings.settings.clone();
    next.files.attachment_place = "subfolder".into();
    next.files.attachment_subfolder = "files".into();
    s.app.change_settings(&s.ctx, next);
    s.settle();
    s.ctx.data_mut(|d| {
        d.insert_temp(
            super::super::files_view::test_pick_id(),
            vec![picked.clone()],
        )
    });
    palette(&mut s, "attach file");
    idle(&mut s);
    let root = root(&s);
    assert_eq!(
        fs::read(root.join("Notes/files/scan.pdf")).unwrap(),
        b"%PDF-1.4"
    );
    let id = s.app.current.clone().unwrap();
    assert!(
        s.app.buffers[&id].text.contains("[[scan.pdf]]"),
        "{:?}",
        s.app.buffers[&id].text
    );
}
