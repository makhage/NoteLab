//! Links through the app's real frames (links slice): the link settings,
//! block links and embeds, canvas cards after a rename, creating the note an
//! unresolved link names, ⌘-click while writing, and renaming a heading.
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
fn showing(s: &Shell, text: &str) -> bool {
    s.texts().iter().any(|(t, _)| t == text)
}
fn has_node(s: &Shell, name: &str) -> bool {
    s.output
        .platform_output
        .accesskit_update
        .as_ref()
        .is_some_and(|u| u.nodes.iter().any(|(_, n)| n.label() == Some(name)))
}
fn id_of(s: &Shell, path: &str) -> String {
    s.app
        .snapshot
        .as_ref()
        .unwrap()
        .notes
        .iter()
        .find(|n| n.path == path)
        .unwrap_or_else(|| panic!("no note at {path}"))
        .id
        .clone()
}
fn run(s: &mut Shell, query: &str) {
    s.frame(vec![key(egui::Key::P, true)]);
    s.settle();
    s.frame(vec![egui::Event::Text(query.into())]);
    s.frame(vec![key(egui::Key::Enter, false)]);
    s.settle();
}
/// Write view on `id` with the caret at char `at`.
fn write_at(s: &mut Shell, id: &str, at: usize) {
    s.app.mode = Mode::Write;
    s.app.editor_focus = true;
    s.settle();
    let editor = super::super::link_editor::editor_id(id);
    let mut state = egui::text_edit::TextEditState::load(&s.ctx, editor).unwrap_or_default();
    state
        .cursor
        .set_char_range(Some(egui::text::CCursorRange::one(
            egui::text::CCursor::new(at),
        )));
    state.store(&s.ctx, editor);
    s.settle();
}
fn type_text(s: &mut Shell, text: &str) {
    s.frame(vec![egui::Event::Text(text.into())]);
    s.settle();
}
/// The centre of the leftmost control with this name (the note's text,
/// not Connections on the right).
fn leftmost(s: &Shell, name: &str) -> egui::Pos2 {
    let update = s.output.platform_output.accesskit_update.as_ref().unwrap();
    update
        .nodes
        .iter()
        .filter(|(_, n)| n.label() == Some(name))
        .filter_map(|(_, n)| n.bounds())
        .min_by(|a, b| a.x0.total_cmp(&b.x0))
        .map(|b| egui::pos2(((b.x0 + b.x1) / 2.0) as f32, ((b.y0 + b.y1) / 2.0) as f32))
        .unwrap_or_else(|| panic!("no accessible {name:?}"))
}
/// A click at `at` with these modifier keys held.
fn click_with(s: &mut Shell, at: egui::Pos2, modifiers: egui::Modifiers) {
    s.held = modifiers;
    s.frame(vec![egui::Event::PointerMoved(at)]);
    for pressed in [true, false] {
        s.frame(vec![egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers,
        }]);
    }
    s.held = egui::Modifiers::NONE;
    s.frame(vec![egui::Event::PointerGone]);
    s.settle();
}

#[test]
fn the_wikilink_setting_writes_wikilinks_and_aliases_from_suggestions() {
    let dir = notebook(&[
        ("Welcome.md", "# Welcome\n\n"),
        (
            "Projects/Big plan.md",
            "---\naliases: [Master scheme]\n---\n# Big plan\n",
        ),
    ]);
    let mut s = Shell::open(dir, Vec2::new(1280.0, 850.0), 1.0);
    // Settings → Files → Links.
    s.frame(vec![key(egui::Key::Comma, true)]);
    s.settle();
    s.click("Files");
    s.click("Use [[wikilinks]]");
    s.click("Shortest possible");
    s.click("Done");
    let files = &s.app.notebook_settings.settings.files;
    assert!(files.wikilinks);
    assert_eq!(files.link_format, "shortest");
    let welcome = id_of(&s, "Welcome.md");
    write_at(&mut s, &welcome, "# Welcome\n\n".chars().count());
    type_text(&mut s, "See [[Big pl");
    assert!(has_node(
        &s,
        "Insert link to Big plan\nProjects/Big plan.md"
    ));
    s.frame(vec![key(egui::Key::Enter, false)]);
    s.settle();
    assert_eq!(
        s.app.buffers[&welcome].text,
        "# Welcome\n\nSee [[Big plan]]"
    );
    // An alias is offered as "alias of" its note and keeps its words.
    type_text(&mut s, " and [[Master");
    assert!(
        has_node(
            &s,
            "Insert link to Big plan as Master scheme\nalias of Big plan"
        ),
        "{:?}",
        s.texts()
    );
    s.frame(vec![key(egui::Key::Enter, false)]);
    s.settle();
    assert_eq!(
        s.app.buffers[&welcome].text,
        "# Welcome\n\nSee [[Big plan]] and [[Big plan|Master scheme]]"
    );
    // ⌘K finds the note by its alias too.
    s.frame(vec![key(egui::Key::K, true)]);
    s.settle();
    s.frame(vec![egui::Event::Text("master".into())]);
    s.settle();
    assert_eq!(s.app.search_rows[0].title, "Master scheme");
    assert_eq!(s.app.search_rows[0].excerpt, "alias of Big plan");
}

#[test]
fn a_block_link_names_the_block_and_its_embed_shows_only_that_block() {
    let plan = "# Plan\n\nFirst paragraph here.\n\nSecond paragraph to cite.\n\nThird one.\n";
    let dir = notebook(&[("Welcome.md", "# Welcome\n\n"), ("Plan.md", plan)]);
    let base = dir.path().to_path_buf();
    let mut s = Shell::open(dir, Vec2::new(1280.0, 850.0), 1.0);
    let welcome = id_of(&s, "Welcome.md");
    let plan_id = id_of(&s, "Plan.md");
    write_at(&mut s, &welcome, "# Welcome\n\n".chars().count());
    type_text(&mut s, "![[Plan#^cite");
    assert!(showing(&s, "Blocks in Plan"), "{:?}", s.texts());
    assert!(has_node(&s, "Second paragraph to cite."));
    assert!(!has_node(&s, "First paragraph here."));
    s.frame(vec![key(egui::Key::Enter, false)]);
    s.wait_idle();
    // The block got a fresh name, saved with Plan's revision check.
    let saved = fs::read_to_string(base.join("Plan.md")).unwrap();
    let name: String = saved
        .split("Second paragraph to cite. ^")
        .nth(1)
        .expect("the block was named")
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric())
        .collect();
    assert_eq!(name.len(), 6);
    assert_eq!(saved, plan.replace("cite.\n", &format!("cite. ^{name}\n")));
    let text = s.app.buffers[&welcome].text.clone();
    assert_eq!(text, format!("# Welcome\n\n![[Plan#^{name}]]"));
    s.frame(vec![key(egui::Key::S, true)]);
    s.wait_idle();
    // The embed shows only that block, without its marker.
    s.app.mode = Mode::Read;
    s.settle();
    assert!(showing(&s, "Second paragraph to cite."), "{:?}", s.texts());
    assert!(!s.texts().iter().any(|(t, _)| t.contains("First paragraph")));
    let marked: Vec<_> = s
        .texts()
        .into_iter()
        .filter(|(t, _)| t.contains('^'))
        .map(|(t, _)| t)
        .collect();
    assert!(!marked.iter().any(|t| t.contains("cite. ^")), "{marked:?}");
    // Its title opens the note at that block, highlighted.
    s.click("Plan");
    assert_eq!(s.app.current.as_deref(), Some(plan_id.as_str()));
    assert_eq!(
        crate::desktop::links_view::focused_block(&s.ctx).as_deref(),
        Some(name.as_str())
    );
    assert!(showing(&s, "Second paragraph to cite."));
    assert!(!s.texts().iter().any(|(t, _)| t.contains("cite. ^")));
}

#[test]
fn renaming_a_note_moves_the_canvas_cards_that_show_it() {
    let board = r#"{"nodes":[{"id":"a","type":"file","x":0,"y":0,"width":300,"height":200,"file":"Plan.md"}],"edges":[]}"#;
    let dir = notebook(&[
        ("Welcome.md", "# Welcome\n"),
        ("Plan.md", "# Plan\n"),
        ("Board.canvas", board),
    ]);
    fs::create_dir(dir.path().join("Archive")).unwrap();
    let base = dir.path().to_path_buf();
    let mut s = Shell::open(dir, Vec2::new(1280.0, 850.0), 1.0);
    s.select("Plan.md");
    run(&mut s, "rename or move");
    s.frame(vec![key(egui::Key::A, true)]);
    type_text(&mut s, "Archive/Plan");
    s.click("Rename");
    s.wait_idle();
    assert!(base.join("Archive/Plan.md").is_file());
    let saved: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(base.join("Board.canvas")).unwrap()).unwrap();
    assert_eq!(saved["nodes"][0]["file"], "Archive/Plan.md");
    let notice = s.app.notice.clone().unwrap_or_default();
    assert!(notice.contains("Updated its cards in 1 canvas"), "{notice}");
}

#[test]
fn clicking_an_unresolved_link_offers_to_create_and_open_its_note() {
    let dir = notebook(&[("Welcome.md", "# Welcome\n\nSee [[Fresh idea]] soon.\n")]);
    let base = dir.path().to_path_buf();
    let mut s = Shell::open(dir, Vec2::new(1280.0, 850.0), 1.0);
    s.app.mode = Mode::Read;
    s.settle();
    // Connections offers it as well.
    assert!(has_node(&s, "Create this note"));
    let at = leftmost(&s, "Fresh idea");
    click_with(&mut s, at, egui::Modifiers::NONE);
    assert!(
        showing(&s, "No note is called “Fresh idea” yet."),
        "{:?}",
        s.texts()
    );
    s.click("Create and open");
    s.wait_idle();
    assert!(base.join("Fresh idea.md").is_file());
    let fresh = id_of(&s, "Fresh idea.md");
    assert_eq!(s.app.current.as_deref(), Some(fresh.as_str()));
    // The link now resolves.
    let welcome = id_of(&s, "Welcome.md");
    let links = s
        .app
        .snapshot
        .as_ref()
        .unwrap()
        .neighbors(&welcome, false)
        .unwrap()
        .into_iter()
        .map(|c| c.target_id.clone())
        .collect::<Vec<_>>();
    assert_eq!(links, vec![Some(fresh)]);
}

#[test]
fn command_click_while_writing_follows_a_link_and_option_opens_it_to_the_right() {
    let dir = notebook(&[
        ("Welcome.md", "# Welcome\n\nIntro line.\n\n[[Idea garden]]"),
        ("Idea garden.md", "# Idea garden\n\nSeeds grow here.\n"),
    ]);
    let mut s = Shell::open(dir, Vec2::new(1280.0, 850.0), 1.0);
    let welcome = id_of(&s, "Welcome.md");
    let garden = id_of(&s, "Idea garden.md");
    s.app.mode = Mode::Write;
    s.settle();
    let link_at = |s: &Shell| {
        let at = s
            .texts()
            .into_iter()
            .filter(|(t, r)| t.contains("Idea garden") && r.left() > 240.0 && r.right() < 1000.0)
            .map(|(_, r)| r)
            .next()
            .unwrap();
        egui::pos2(at.left() + 30.0, at.bottom() - 10.0)
    };
    // A plain click only moves the caret.
    let at = link_at(&s);
    click_with(&mut s, at, egui::Modifiers::NONE);
    assert_eq!(s.app.current.as_deref(), Some(welcome.as_str()));
    let at = link_at(&s);
    click_with(&mut s, at, egui::Modifiers::COMMAND);
    assert_eq!(s.app.current.as_deref(), Some(garden.as_str()));
    assert_eq!(s.app.mode, Mode::Write);
    s.app.select(&welcome);
    s.app.mode = Mode::Write;
    s.settle();
    let at = link_at(&s);
    click_with(&mut s, at, egui::Modifiers::COMMAND | egui::Modifiers::ALT);
    assert_eq!(s.app.current.as_deref(), Some(welcome.as_str()));
    assert_eq!(
        super::super::split::note_id(&s.ctx).as_deref(),
        Some(garden.as_str())
    );
    // The palette follows the link at the caret.
    write_at(
        &mut s,
        &welcome,
        "# Welcome\n\nIntro line.\n\n[[Idea".chars().count(),
    );
    run(&mut s, "follow link at cursor");
    assert_eq!(s.app.current.as_deref(), Some(garden.as_str()));
}

#[test]
fn renaming_a_heading_from_the_palette_updates_links_in_other_notes() {
    let plan = "# Plan\n\n## Next steps\n\nDo it.\n";
    let dir = notebook(&[
        ("Plan.md", plan),
        (
            "Other.md",
            "See [[Plan#Next steps]] and [x](Plan.md#next-steps).\n",
        ),
    ]);
    let base = dir.path().to_path_buf();
    let mut s = Shell::open(dir, Vec2::new(1280.0, 850.0), 1.0);
    let plan_id = id_of(&s, "Plan.md");
    s.app.select(&plan_id);
    write_at(&mut s, &plan_id, plan.find("Next").unwrap() + 2);
    run(&mut s, "rename heading");
    assert!(showing(&s, "Rename heading"), "{:?}", s.texts());
    s.frame(vec![key(egui::Key::A, true)]);
    type_text(&mut s, "First moves");
    s.click("Rename");
    s.wait_idle();
    assert_eq!(
        fs::read_to_string(base.join("Plan.md")).unwrap(),
        "# Plan\n\n## First moves\n\nDo it.\n"
    );
    assert_eq!(
        fs::read_to_string(base.join("Other.md")).unwrap(),
        "See [[Plan#First moves]] and [x](Plan.md#first-moves).\n"
    );
    let notice = s.app.notice.clone().unwrap_or_default();
    assert!(notice.contains("Updated 2 links in 1 note"), "{notice}");
    // The open note shows the new heading.
    assert!(s.app.buffers[&plan_id].text.contains("## First moves"));
}

#[test]
fn footnotes_are_suggested_and_a_new_one_gets_its_text_at_the_end() {
    let text = "# Notes\n\nA claim[^1].\n\n[^1]: The source.\n";
    let dir = notebook(&[("Notes.md", text)]);
    let mut s = Shell::open(dir, Vec2::new(1280.0, 850.0), 1.0);
    let id = id_of(&s, "Notes.md");
    let at = text.find(".\n\n[^1]:").unwrap();
    write_at(&mut s, &id, at);
    type_text(&mut s, " More[^");
    assert!(has_node(&s, "[^1]"), "{:?}", s.texts());
    assert!(has_node(&s, "New footnote"));
    s.frame(vec![key(egui::Key::ArrowDown, false)]);
    s.frame(vec![key(egui::Key::Enter, false)]);
    s.settle();
    let now = &s.app.buffers[&id].text;
    assert!(now.contains("A claim[^1] More[^2]"), "{now}");
    assert!(now.ends_with("[^1]: The source.\n\n[^2]: "), "{now}");
}

#[test]
fn embed_and_link_suggestions_offer_attached_files_after_notes() {
    let dir = notebook(&[
        ("Welcome.md", "# Welcome\n\n"),
        ("Photo notes.md", "# Photo notes\n"),
    ]);
    fs::create_dir(dir.path().join("attachments")).unwrap();
    fs::write(dir.path().join("attachments/photo.png"), [0u8; 8]).unwrap();
    let mut s = Shell::open(dir, Vec2::new(1280.0, 850.0), 1.0);
    let welcome = id_of(&s, "Welcome.md");
    write_at(&mut s, &welcome, "# Welcome\n\n".chars().count());
    type_text(&mut s, "![[pho");
    // The file index is read in the background.
    let start = std::time::Instant::now();
    while !has_node(&s, "photo.png") {
        assert!(start.elapsed() < Duration::from_secs(10), "{:?}", s.texts());
        std::thread::sleep(Duration::from_millis(20));
        type_text(&mut s, "");
        s.frame(vec![key(egui::Key::Backspace, false)]);
        type_text(&mut s, "o");
    }
    // Notes first, then files.
    assert!(s.node("Photo notes").top() < s.node("photo.png").top());
    s.frame(vec![key(egui::Key::ArrowDown, false)]);
    s.frame(vec![key(egui::Key::Enter, false)]);
    s.settle();
    // Links as they are written by default name the file by its path.
    assert_eq!(
        s.app.buffers[&welcome].text,
        "# Welcome\n\n![[attachments/photo.png]]"
    );
    // Plain `[[` lists the file after the notes as well.
    type_text(&mut s, " [[photo");
    assert!(
        has_node(&s, "Insert link to file attachments/photo.png"),
        "{:?}",
        s.texts()
    );
    assert!(has_node(&s, "Insert link to Photo notes\nPhoto notes.md"));
}

#[test]
fn command_click_in_read_view_opens_the_link_in_a_new_tab() {
    let dir = notebook(&[
        ("Welcome.md", "# Welcome\n\nSee [[Idea garden]] today.\n"),
        ("Idea garden.md", "# Idea garden\n\nSeeds grow here.\n"),
    ]);
    let mut s = Shell::open(dir, Vec2::new(1280.0, 850.0), 1.0);
    let welcome = id_of(&s, "Welcome.md");
    let garden = id_of(&s, "Idea garden.md");
    s.app.mode = Mode::Read;
    s.settle();
    // The link in the text, not the one in Connections on the right.
    let at = leftmost(&s, "Idea garden");
    click_with(&mut s, at, egui::Modifiers::COMMAND);
    assert_eq!(s.app.current.as_deref(), Some(garden.as_str()));
    let tabs = super::super::tabs::load(&s.ctx);
    assert_eq!(tabs.ids, vec![welcome.clone(), garden.clone()]);
}
