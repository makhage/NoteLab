//! Panes slice: end-to-end checks of the navigation panes, page previews,
//! sidebars and graph extras, driven through the real UI.
use super::super::nav::{hover, Side, SideView};
use super::*;
use egui::{Event, Modifiers, PointerButton, Pos2};

fn notebook(notes: &[(&str, &str)]) -> tempfile::TempDir {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let dir = tempfile::tempdir_in(root.join(".test-work")).unwrap();
    for (path, text) in notes {
        let path = dir.path().join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
    dir
}
fn id_of(s: &Shell, path: &str) -> String {
    s.app
        .snapshot
        .as_ref()
        .unwrap()
        .notes
        .iter()
        .find(|n| n.path == path)
        .unwrap_or_else(|| panic!("no note {path}"))
        .id
        .clone()
}
const SHIFT: Modifiers = Modifiers {
    alt: false,
    ctrl: false,
    shift: true,
    mac_cmd: false,
    command: false,
};
const CMD: Modifiers = Modifiers {
    alt: false,
    ctrl: false,
    shift: false,
    mac_cmd: true,
    command: true,
};
fn press_with(s: &mut Shell, key: egui::Key, modifiers: Modifiers) {
    s.frame(vec![Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers,
    }]);
    s.settle();
}
fn click_at(s: &mut Shell, at: Pos2, button: PointerButton) {
    s.frame(vec![Event::PointerMoved(at)]);
    for pressed in [true, false] {
        s.frame(vec![Event::PointerButton {
            pos: at,
            button,
            pressed,
            modifiers: s.held,
        }]);
    }
    s.settle();
}
fn right_click(s: &mut Shell, name: &str) {
    let at = s.node(name).center();
    click_at(s, at, PointerButton::Secondary);
}
fn drag(s: &mut Shell, from: Pos2, to: Pos2) {
    s.frame(vec![Event::PointerMoved(from)]);
    s.frame(vec![Event::PointerButton {
        pos: from,
        button: PointerButton::Primary,
        pressed: true,
        modifiers: Modifiers::NONE,
    }]);
    for k in 1..=8 {
        s.frame(vec![Event::PointerMoved(
            from + (to - from) * (k as f32 / 8.0),
        )]);
    }
    s.frame(vec![Event::PointerButton {
        pos: to,
        button: PointerButton::Primary,
        pressed: false,
        modifiers: Modifiers::NONE,
    }]);
    s.frame(vec![Event::PointerGone]);
    s.settle();
}
/// Run a palette command by name.
fn run(s: &mut Shell, query: &str) {
    s.frame(vec![key(egui::Key::P, true)]);
    s.settle();
    s.frame(vec![Event::Text(query.into())]);
    s.frame(vec![key(egui::Key::Enter, false)]);
    s.settle();
}
fn type_text(s: &mut Shell, text: &str) {
    s.frame(vec![Event::Text(text.into())]);
    s.settle();
}
/// Text drawn in a band of the window (by its centre's x).
fn text_in(s: &Shell, text: &str, x: std::ops::Range<f32>) -> Option<egui::Rect> {
    s.texts()
        .into_iter()
        .find(|(t, r)| t == text && x.contains(&r.center().x))
        .map(|(_, r)| r)
}
/// Wait for the file tree's listing (it gives modified and created times).
fn wait_listing(s: &mut Shell, count: usize) {
    let start = std::time::Instant::now();
    while start.elapsed() < Duration::from_secs(8) {
        s.frame(vec![]);
        if super::super::files_view::listing_now(&s.ctx).entries.len() >= count {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    s.settle();
}

#[test]
fn the_search_pane_sorts_by_modified_time_and_a_match_opens_at_its_line() {
    let long: String = std::iter::once("# Gamma\n\n".to_owned())
        .chain((0..150).map(|i| format!("Filler line {i}.\n\n")))
        .chain(std::iter::once("The needle is down here.\n".to_owned()))
        .collect();
    let dir = notebook(&[
        ("Welcome.md", "# Welcome\n\nStart.\n"),
        ("Alpha.md", "# Alpha\n\nA needle in Alpha.\n"),
        ("Beta.md", "# Beta\n\nA needle in Beta.\n"),
        ("Gamma.md", &long),
    ]);
    // Modified: Beta newest, then Gamma, then Alpha.
    let now = std::time::SystemTime::now();
    for (name, age) in [("Alpha.md", 300), ("Gamma.md", 200), ("Beta.md", 100)] {
        let f = fs::File::options()
            .write(true)
            .open(dir.path().join(name))
            .unwrap();
        f.set_modified(now - Duration::from_secs(age)).unwrap();
    }
    let mut s = Shell::open(dir, Vec2::new(1280.0, 850.0), 1.0);
    wait_listing(&mut s, 4);
    run(&mut s, "open search pane");
    assert_eq!(
        s.app.nav.sidebars.active(&s.ctx, Side::Left),
        SideView::Search
    );
    type_text(&mut s, "needle");
    let order = |s: &Shell| -> Vec<String> {
        let mut found: Vec<(f32, String)> = ["Alpha", "Beta", "Gamma"]
            .into_iter()
            .filter_map(|t| text_in(s, t, 0.0..260.0).map(|r| (r.top(), t.to_owned())))
            .collect();
        found.sort_by(|a, b| a.0.total_cmp(&b.0));
        found.into_iter().map(|(_, t)| t).collect()
    };
    assert_eq!(
        order(&s),
        ["Alpha", "Beta", "Gamma"],
        "relevance ties by path"
    );
    s.click("Sort results");
    s.click("Modified time (new to old)");
    assert_eq!(order(&s), ["Beta", "Gamma", "Alpha"]);
    s.click("Sort results");
    s.click("File name (Z to A)");
    assert_eq!(order(&s), ["Gamma", "Beta", "Alpha"]);
    // The match far down Gamma: Write view, selected, highlighted, scrolled.
    let line = long.lines().position(|l| l.contains("needle")).unwrap() + 1;
    s.click(&format!("Line {line} of Gamma"));
    s.settle();
    let gamma = id_of(&s, "Gamma.md");
    assert_eq!(s.app.current.as_deref(), Some(gamma.as_str()));
    assert_eq!(s.app.mode, Mode::Write);
    let text = s.app.buffers[&gamma].text.clone();
    let at = text.find("needle is down").unwrap();
    let state =
        egui::text_edit::TextEditState::load(&s.ctx, super::super::link_editor::editor_id(&gamma))
            .unwrap();
    let range = state.cursor.char_range().unwrap();
    let start = text[..at].chars().count();
    assert_eq!(
        (
            range.primary.index.min(range.secondary.index),
            range.primary.index.max(range.secondary.index)
        ),
        (start, start + "needle".len())
    );
    assert_eq!(s.app.nav.search.marks(&gamma, text.len()), [at..at + 6]);
    let scrolled = s.app.trail.offset(Mode::Write).unwrap_or(0.0);
    assert!(scrolled > 300.0, "scrolled to the match: {scrolled}");
    // The query is kept in the search history.
    assert_eq!(s.app.nav.search.history, ["needle"]);
}

#[test]
fn search_in_folder_starts_with_its_path_and_results_copy_as_links() {
    let dir = notebook(&[
        ("Welcome.md", "# Welcome\n\nStart.\n"),
        ("Work/Plan.md", "# Plan\n\nThe plan.\n"),
        ("Home/Other plan.md", "# Other plan\n\nAnother plan.\n"),
    ]);
    let mut s = Shell::open(dir, Vec2::new(1280.0, 850.0), 1.0);
    let ctx = s.ctx.clone();
    s.app
        .open_search_pane(&ctx, Some(crate::panes::folder_query("Work")));
    s.settle();
    type_text(&mut s, "plan");
    assert_eq!(
        s.app
            .nav
            .search
            .pane(super::super::nav::Host::Side(Side::Left))
            .query,
        "path:\"Work/\" plan"
    );
    assert!(text_in(&s, "Plan", 0.0..260.0).is_some());
    assert!(text_in(&s, "Other plan", 0.0..260.0).is_none());
    s.click("Copy results");
    s.click("Copy results");
    assert_eq!(s.app.notice.as_deref(), Some("Copied 1 result."));
}

#[test]
fn the_switcher_creates_a_note_with_shift_return_and_opens_a_tab_with_command_return() {
    let dir = notebook(&[
        ("Welcome.md", "# Welcome\n\nStart.\n"),
        ("Other.md", "# Other\n\nMore.\n"),
    ]);
    let mut s = Shell::open(dir, Vec2::new(1280.0, 850.0), 1.0);
    s.frame(vec![key(egui::Key::O, true)]);
    s.settle();
    assert!(s.app.search_open, "⌘O opens the switcher");
    type_text(&mut s, "Fresh idea");
    press_with(&mut s, egui::Key::Enter, SHIFT);
    s.wait_idle();
    assert!(!s.app.search_open);
    let fresh = id_of(&s, "Fresh idea.md");
    assert_eq!(s.app.current.as_deref(), Some(fresh.as_str()));
    assert_eq!(s.app.mode, Mode::Write);
    // ⌘↵ opens the chosen note in a new tab.
    let before = super::super::workbench_view::model(&s.ctx)
        .focused_pane()
        .tabs
        .len();
    s.frame(vec![key(egui::Key::K, true)]);
    s.settle();
    assert!(s.app.query.is_empty(), "a created note clears the query");
    type_text(&mut s, "Other");
    press_with(&mut s, egui::Key::Enter, CMD);
    let other = id_of(&s, "Other.md");
    assert_eq!(s.app.current.as_deref(), Some(other.as_str()));
    let after = super::super::workbench_view::model(&s.ctx)
        .focused_pane()
        .tabs
        .len();
    assert_eq!(after, before + 1);
    // With the query empty, notes opened lately come first.
    s.frame(vec![key(egui::Key::K, true)]);
    s.settle();
    assert_eq!(
        s.app.search_rows.first().map(|r| r.id.as_str()),
        Some(fresh.as_str())
    );
}

#[test]
fn the_backlinks_filter_narrows_the_list_and_counts_both_kinds() {
    let dir = notebook(&[
        ("Welcome.md", "# Welcome\n\nStart.\n"),
        ("Target.md", "# Target\n\nThe note others link.\n"),
        ("Alpha.md", "# Alpha\n\nAlpha links [[Target]].\n"),
        ("Beta.md", "# Beta\n\nBeta links [[Target]] too.\n"),
        (
            "Gamma.md",
            "# Gamma\n\nGamma names Target without a link.\n",
        ),
    ]);
    let mut s = Shell::open(dir, Vec2::new(1280.0, 850.0), 1.0);
    s.select("Target.md");
    run(&mut s, "show backlinks in the sidebar");
    assert_eq!(
        s.app.nav.sidebars.active(&s.ctx, Side::Right),
        SideView::Backlinks
    );
    let right = 980.0..1280.0;
    assert!(text_in(&s, "Alpha", right.clone()).is_some());
    assert!(text_in(&s, "Beta", right.clone()).is_some());
    assert!(
        text_in(&s, "Gamma", right.clone()).is_some(),
        "the unlinked mention"
    );
    assert!(s
        .texts()
        .iter()
        .any(|(t, _)| t == "2 linked mentions · 1 unlinked mention"));
    s.click("Filter backlinks");
    type_text(&mut s, "alp");
    assert!(text_in(&s, "Alpha", right.clone()).is_some());
    assert!(text_in(&s, "Beta", right.clone()).is_none());
    assert!(text_in(&s, "Gamma", right.clone()).is_none());
    // The status bar counts the notes linking here.
    assert!(s.texts().iter().any(|(t, _)| t == "2 backlinks"));
    // Open in a tab from the palette.
    run(&mut s, "open backlinks in a tab");
    let wb = super::super::workbench_view::model(&s.ctx);
    assert!(matches!(
        wb.live().map(|t| &t.view),
        Some(crate::workbench::View::Pane {
            kind: crate::panes::PaneKind::Backlinks,
            ..
        })
    ));
}

#[test]
fn backlinks_show_under_the_note_when_the_setting_asks() {
    let dir = notebook(&[
        ("Welcome.md", "# Welcome\n\nStart.\n"),
        ("Alpha.md", "# Alpha\n\nAlpha links [[Welcome]] here.\n"),
    ]);
    let mut s = Shell::open(dir, Vec2::new(1280.0, 850.0), 1.0);
    s.app.mode = Mode::Read;
    s.settle();
    assert!(!s.texts().iter().any(|(t, _)| t == "Linked mentions (1)"));
    run(&mut s, "show backlinks at the bottom of the document");
    assert!(s.app.notebook_settings.settings.panes.backlinks_in_document);
    s.settle();
    let heading = text_in(&s, "Linked mentions (1)", 260.0..1000.0);
    assert!(heading.is_some(), "under the note");
}

#[test]
fn linking_an_outgoing_mention_is_one_undoable_edit() {
    let dir = notebook(&[
        ("Welcome.md", "# Welcome\n\nThe Idea garden grows.\n"),
        ("Garden.md", "# Idea garden\n\nSeeds.\n"),
    ]);
    let mut s = Shell::open(dir, Vec2::new(1280.0, 850.0), 1.0);
    run(&mut s, "show outgoing links in the sidebar");
    let welcome = id_of(&s, "Welcome.md");
    s.click("Link Idea garden");
    assert_eq!(
        s.app.buffers[&welcome].text,
        "# Welcome\n\nThe [[Idea garden]] grows.\n"
    );
}

#[test]
fn dragging_an_outline_heading_moves_its_section_and_one_undo_restores_it() {
    let original =
        "# Doc\n\nIntro.\n\n## One\n\nFirst.\n\n## Two\n\nSecond.\n\n## Three\n\nThird.\n";
    let dir = notebook(&[("Welcome.md", original)]);
    let mut s = Shell::open(dir, Vec2::new(1280.0, 850.0), 1.0);
    let id = id_of(&s, "Welcome.md");
    run(&mut s, "show outline in the sidebar");
    let one = s.node("Heading One").center();
    let three = s.node("Heading Three");
    drag(&mut s, one, egui::pos2(one.x, three.bottom() + 6.0));
    assert_eq!(
        s.app.buffers[&id].text,
        "# Doc\n\nIntro.\n\n## Two\n\nSecond.\n\n## Three\n\nThird.\n\n## One\n\nFirst.\n\n"
    );
    // One ⌘Z in Write view puts the section back.
    s.app.mode = Mode::Write;
    s.app.editor_focus = true;
    s.settle();
    s.frame(vec![key(egui::Key::Z, true)]);
    s.settle();
    assert_eq!(s.app.buffers[&id].text, original);
    // The outline follows the caret.
    let at = original.find("Third").unwrap();
    let ctx = s.ctx.clone();
    s.app.jump_to(&ctx, &id, at..at);
    s.settle();
    let selected = |s: &Shell, name: &str| {
        s.output
            .platform_output
            .accesskit_update
            .as_ref()
            .unwrap()
            .nodes
            .iter()
            .find(|(_, n)| n.label() == Some(name))
            .and_then(|(_, n)| n.toggled())
    };
    use egui::accesskit::Toggled;
    assert_eq!(selected(&s, "Heading Three"), Some(Toggled::True));
    assert_eq!(selected(&s, "Heading One"), Some(Toggled::False));
}

#[test]
fn tags_sort_by_count_and_show_flat() {
    let dir = notebook(&[
        ("Welcome.md", "# Welcome\n\n#alpha #beta\n"),
        ("One.md", "# One\n\n#beta #gamma\n"),
        ("Two.md", "# Two\n\n#beta #gamma/inner\n"),
    ]);
    let mut s = Shell::open(dir, Vec2::new(1280.0, 850.0), 1.0);
    s.click("Tags");
    let y = |s: &Shell, name: &str| s.node(name).top();
    assert!(y(&s, "#alpha tag, 1 note") < y(&s, "#beta tag, 3 notes"));
    s.click("Sort tags");
    s.click("Most notes first");
    assert!(y(&s, "#beta tag, 3 notes") < y(&s, "#gamma tag, 2 notes"));
    assert!(y(&s, "#gamma tag, 2 notes") < y(&s, "#alpha tag, 1 note"));
    // Flat: the nested tag by its full name.
    s.click("Show tags as a flat list");
    s.node("#gamma/inner tag, 1 note");
    s.click("Expand all tags");
    assert!(text_in(&s, "One", 0.0..260.0).is_some());
    s.click("Collapse all tags");
    assert!(text_in(&s, "One", 0.0..260.0).is_none());
}

#[test]
fn renaming_a_property_rewrites_it_in_every_note_that_has_it() {
    let dir = notebook(&[
        ("Welcome.md", "# Welcome\n\nStart.\n"),
        ("A.md", "---\nstatus: draft\n---\n# A\n"),
        ("B.md", "---\nstatus: done\ntags: [x]\n---\n# B\n"),
        ("C.md", "---\ntitle: C\nstatus: draft\n---\n# C\n"),
        ("D.md", "---\nother: 1\n---\n# D\n"),
    ]);
    let root = dir.path().to_path_buf();
    let mut s = Shell::open(dir, Vec2::new(1280.0, 850.0), 1.0);
    run(&mut s, "open all properties in a tab");
    assert!(s.texts().iter().any(|(t, _)| t == "All properties"));
    right_click(&mut s, "Property status");
    s.click("Rename everywhere…");
    assert!(s
        .texts()
        .iter()
        .any(|(t, _)| t == "Renames status in 3 notes."));
    s.click("New property name");
    s.frame(vec![key(egui::Key::A, true)]);
    type_text(&mut s, "state");
    s.click("Rename");
    s.wait_idle();
    assert_eq!(
        fs::read_to_string(root.join("A.md")).unwrap(),
        "---\nstate: draft\n---\n# A\n"
    );
    assert_eq!(
        fs::read_to_string(root.join("B.md")).unwrap(),
        "---\nstate: done\ntags: [x]\n---\n# B\n"
    );
    assert_eq!(
        fs::read_to_string(root.join("C.md")).unwrap(),
        "---\ntitle: C\nstate: draft\n---\n# C\n"
    );
    assert_eq!(
        fs::read_to_string(root.join("D.md")).unwrap(),
        "---\nother: 1\n---\n# D\n"
    );
    assert!(
        s.app
            .notice
            .as_deref()
            .unwrap_or("")
            .starts_with("Renamed status to state in 3 notes."),
        "{:?}",
        s.app.notice
    );
    // Delete it everywhere, confirmed.
    right_click(&mut s, "Property state");
    s.click("Delete everywhere…");
    s.click("Delete");
    s.wait_idle();
    assert_eq!(
        fs::read_to_string(root.join("A.md")).unwrap(),
        "---\n---\n# A\n"
    );
    assert_eq!(
        fs::read_to_string(root.join("C.md")).unwrap(),
        "---\ntitle: C\n---\n# C\n"
    );
}

#[test]
fn a_date_typed_property_is_edited_with_a_date_picker() {
    let dir = notebook(&[
        (
            "Welcome.md",
            "---\nwhen: soon\ncount: 3\ndone: false\nmood: h\n---\n# Welcome\n\nStart.\n",
        ),
        ("Other.md", "---\nmood: happy\n---\n# Other\n"),
    ]);
    let root = dir.path().to_path_buf();
    let mut s = Shell::open(dir, Vec2::new(1280.0, 850.0), 1.0);
    let id = id_of(&s, "Welcome.md");
    // Set the type in the all-properties pane: it is kept in types.json.
    run(&mut s, "show all properties in the sidebar");
    right_click(&mut s, "Property when");
    s.click("Property type");
    s.click("Date");
    s.wait_idle();
    let types = fs::read_to_string(root.join(".note-lab/types.json")).unwrap();
    assert!(types.contains("\"when\": \"date\""), "{types}");
    // The properties card: a date picker, a number field and a checkbox.
    s.app.mode = Mode::Read;
    s.settle();
    s.click("Edit");
    s.click("Choose date for when");
    s.node("Date picker for when");
    s.node("Value of count");
    s.node("Value of done");
    let (today, _) = crate::dates::now();
    let first = crate::dates::Date {
        year: today.year,
        month: today.month,
        day: 1,
    };
    s.click(&first.to_string());
    // A text value is suggested from the values other notes give it.
    s.click("Value of mood");
    s.click("Suggestion happy");
    s.click("Apply");
    s.settle();
    assert!(
        s.app.buffers[&id]
            .text
            .contains(&format!("when: {first}\n")),
        "{}",
        s.app.buffers[&id].text
    );
    assert!(s.app.buffers[&id].text.contains("mood: happy\n"));
}

#[test]
fn a_bookmark_group_holds_a_folder_bookmark() {
    let dir = notebook(&[
        ("Welcome.md", "# Welcome\n\nStart.\n"),
        ("Projects/Plan.md", "# Plan\n\nSteps.\n"),
    ]);
    let root = dir.path().to_path_buf();
    let mut s = Shell::open(dir, Vec2::new(1280.0, 850.0), 1.0);
    wait_listing(&mut s, 2);
    // Bookmark the folder from the file tree.
    right_click(&mut s, "Projects folder, 1 note");
    s.click("Bookmark");
    s.wait_idle();
    s.click("Bookmarks");
    s.click("New group");
    type_text(&mut s, "Work");
    s.frame(vec![key(egui::Key::Enter, false)]);
    s.wait_idle();
    // Move the folder bookmark into the group.
    let folder = text_in(&s, "Projects", 0.0..260.0).unwrap().center();
    click_at(&mut s, folder, PointerButton::Secondary);
    s.click("Move to");
    s.click("Work");
    s.wait_idle();
    let saved = fs::read_to_string(root.join(".note-lab/bookmarks.json")).unwrap();
    let json: serde_json::Value = serde_json::from_str(&saved).unwrap();
    assert_eq!(json["version"], 2, "{saved}");
    let group = &json["bookmarks"]["items"][0];
    assert_eq!(group["kind"], "group", "{saved}");
    assert_eq!(group["title"], "Work");
    assert_eq!(group["items"][0]["kind"], "folder");
    assert_eq!(group["items"][0]["path"], "Projects");
    // Choosing it opens the folder in the tree.
    let folder = text_in(&s, "Projects", 0.0..260.0).unwrap().center();
    click_at(&mut s, folder, PointerButton::Primary);
    assert_eq!(
        s.app.nav.sidebars.active(&s.ctx, Side::Left),
        SideView::Files
    );
}

#[test]
fn search_results_preview_their_note_rendered_and_links_inside_open_nested_previews() {
    let dir = notebook(&[
        ("Welcome.md", "# Welcome\n\nStart.\n"),
        (
            "Garden.md",
            "# Garden\n\nSeeds **grow** here. See [[Soil]] next.\n\n- one item\n- two items\n",
        ),
        ("Soil.md", "# Soil\n\nRich loam lives here.\n"),
    ]);
    let mut s = Shell::open(dir, Vec2::new(1280.0, 850.0), 1.0);
    let ctx = s.ctx.clone();
    let (garden, soil) = (id_of(&s, "Garden.md"), id_of(&s, "Soil.md"));
    s.app.open_search_pane(&ctx, Some("seeds".into()));
    s.settle();
    // ⌘ held over the result: its card shows the note rendered.
    let row = text_in(&s, "Garden", 0.0..260.0).unwrap().center();
    s.held = CMD;
    for _ in 0..6 {
        s.frame(vec![Event::PointerMoved(row)]);
    }
    assert_eq!(hover::open_cards(&ctx), [garden.clone()]);
    let item = text_in(&s, "one item", 0.0..1280.0).expect("a rendered list item");
    assert!(item.left() > row.x, "beside the result");
    assert!(text_in(&s, "grow", 0.0..1280.0).is_some(), "bold run drawn");
    // A link inside the card opens a card of its own.
    let link = text_in(&s, "Soil", 0.0..1280.0).unwrap().center();
    for _ in 0..8 {
        s.frame(vec![Event::PointerMoved(link)]);
    }
    assert_eq!(hover::open_cards(&ctx), [garden.clone(), soil.clone()]);
    assert!(s.texts().iter().any(|(t, _)| t == "Rich loam lives here."));
    // Leaving everything closes the cards.
    s.held = Modifiers::NONE;
    for _ in 0..8 {
        s.frame(vec![Event::PointerMoved(egui::pos2(1200.0, 820.0))]);
    }
    assert!(hover::open_cards(&ctx).is_empty());
}

#[test]
fn tag_nodes_appear_in_the_graph_and_a_screenshot_is_copied() {
    let dir = notebook(&[
        ("Welcome.md", "# Welcome\n\nSee [[Idea]]. #idea\n"),
        ("Idea.md", "# Idea\n\n#idea #work\n"),
    ]);
    let root = dir.path().to_path_buf();
    let mut s = Shell::open(dir, Vec2::new(1280.0, 850.0), 1.0);
    s.app.mode = Mode::Map;
    s.settle();
    s.click("Controls");
    s.click("Show tags");
    s.settle_graph();
    let mut tags = s.app.graph_canvas.tag_nodes_shown();
    tags.sort();
    assert_eq!(tags, ["#idea", "#work"]);
    // The graph's picture goes to the clipboard (the panel's Tools are
    // below the fold here; the palette asks the same).
    run(&mut s, "copy a screenshot of the graph");
    s.wait_idle();
    let (w, h, rgba) = super::super::nav::test_clipboard(&s.ctx)
        .unwrap_or_else(|| panic!("a picture: {:?}", s.app.notice));
    assert!(w > 200 && h > 200, "{w} × {h}");
    assert_eq!(rgba.len(), (w * h * 4) as usize);
    // A clipboard that takes no pictures: kept as a PNG attachment instead.
    s.ctx
        .data_mut(|d| d.insert_temp(egui::Id::new("nav_test_clipboard_refuses"), true));
    run(&mut s, "copy a screenshot of the graph");
    s.wait_idle();
    let notice = s.app.notice.clone().unwrap_or_default();
    assert!(notice.contains("saved it as"), "{notice}");
    let png = notice
        .rsplit("saved it as ")
        .next()
        .unwrap()
        .trim_end_matches('.');
    let bytes = fs::read(root.join(png)).unwrap();
    assert!(bytes.starts_with(b"\x89PNG"));
    // The view as a bookmark, with its filter; the timelapse plays.
    run(&mut s, "bookmark this graph view");
    s.wait_idle();
    let saved = fs::read_to_string(root.join(".note-lab/bookmarks.json")).unwrap();
    assert!(saved.contains("\"kind\": \"graph\""), "{saved}");
    run(&mut s, "animate the graph");
    assert!(s.app.graph_canvas.timelapse_running());
}

#[test]
fn a_view_moves_to_the_right_sidebar_and_back() {
    let dir = notebook(&[
        ("Welcome.md", "# Welcome\n\n#alpha\n"),
        ("Other.md", "# Other\n\nMore.\n"),
    ]);
    let mut s = Shell::open(dir, Vec2::new(1280.0, 850.0), 1.0);
    right_click(&mut s, "Tags");
    s.click("Move to right sidebar");
    assert_eq!(
        s.app.nav.sidebars.right,
        [SideView::Connections, SideView::Tags]
    );
    assert_eq!(
        s.app.nav.sidebars.active(&s.ctx, Side::Right),
        SideView::Tags
    );
    // The tag list fills the right rail; the left keeps Notes and Bookmarks.
    let tag = s.node("#alpha tag, 1 note");
    assert!(tag.left() > 900.0, "{tag:?}");
    assert_eq!(
        s.app.nav.sidebars.left,
        [SideView::Files, SideView::Bookmarks]
    );
    // Connections is a click away, and the layout is kept in the session.
    s.click("Connections");
    assert!(s.texts().iter().any(|(t, _)| t == "Linked from"));
    let captured = s.app.capture_session(&s.ctx);
    assert!(captured.extra["panes_sidebars"]["right"]
        .as_array()
        .unwrap()
        .contains(&serde_json::json!("tags")));
    // And back.
    right_click(&mut s, "Tags");
    s.click("Move to left sidebar");
    assert_eq!(s.app.nav.sidebars.right, [SideView::Connections]);
    assert!(s.app.nav.sidebars.left.contains(&SideView::Tags));
}

#[test]
fn the_outline_follows_the_reading_position_and_filters() {
    let mut text = String::from("# Long\n\nIntro.\n\n");
    for part in ["First", "Second", "Third"] {
        text.push_str(&format!("## {part}\n\n"));
        for i in 0..40 {
            text.push_str(&format!("{part} paragraph {i}.\n\n"));
        }
    }
    let dir = notebook(&[("Welcome.md", &text)]);
    let mut s = Shell::open(dir, Vec2::new(1280.0, 850.0), 1.0);
    s.app.mode = Mode::Read;
    run(&mut s, "show outline in the sidebar");
    let marked = |s: &Shell| -> Vec<String> {
        s.output
            .platform_output
            .accesskit_update
            .as_ref()
            .unwrap()
            .nodes
            .iter()
            .filter(|(_, n)| {
                n.label().is_some_and(|l| l.starts_with("Heading "))
                    && n.toggled() == Some(egui::accesskit::Toggled::True)
            })
            .map(|(_, n)| n.label().unwrap().to_owned())
            .collect()
    };
    let top = marked(&s);
    assert!(
        top == ["Heading Long"] || top == ["Heading First"],
        "{top:?}"
    );
    // Scroll the note far down: the outline marks the section being read.
    let page = egui::pos2(640.0, 500.0);
    for _ in 0..12 {
        s.frame(vec![
            Event::PointerMoved(page),
            Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: Vec2::new(0.0, -600.0),
                modifiers: Modifiers::NONE,
            },
        ]);
    }
    s.settle();
    let now = marked(&s);
    assert!(
        now == ["Heading Second"] || now == ["Heading Third"],
        "{now:?}"
    );
    // The filter keeps matching headings only.
    s.click("Filter headings");
    type_text(&mut s, "thi");
    s.node("Heading Third");
    assert!(s
        .output
        .platform_output
        .accesskit_update
        .as_ref()
        .unwrap()
        .nodes
        .iter()
        .all(|(_, n)| n.label() != Some("Heading First")));
}
