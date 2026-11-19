//! Graph slice (wave 2), through the app's real frames: the graph's search
//! filter, colour groups and their legend, attachment and unresolved-link
//! nodes, and linked files listed under Files in Connections.
use super::*;

const FILTER_HINT: &str = "Search, e.g. tag:#idea";

/// Four notes, a picture and a PDF. Welcome links to two notes, embeds the
/// picture, links the PDF, a note not written yet and a missing picture.
fn notebook() -> tempfile::TempDir {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(".test-work");
    let dir = tempfile::tempdir_in(root).unwrap();
    let files: &[(&str, &[u8])] = &[
        (
            "Welcome.md",
            b"# Welcome\n\nStart with [[Work plan]] and [[Garden]].\n\n![[photo.png]]\n\nSee [[Plan.pdf]], [[Someday]] and ![[nowhere.png]].\n",
        ),
        (
            "Work plan.md",
            b"# Work plan\n\n#work Tasks for the week. See [[Garden]].\n",
        ),
        ("Garden.md", b"# Garden\n\n#home Seeds and soil.\n"),
        ("Recipes.md", b"# Recipes\n\n#home Bread.\n"),
        ("attachments/photo.png", b"\x89PNG\r\n\x1a\nnot decoded here"),
        ("docs/Plan.pdf", b"%PDF-1.4 test"),
    ];
    for (path, bytes) in files {
        let path = dir.path().join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, bytes).unwrap();
    }
    dir
}
fn graph(s: &mut Shell) {
    s.app.mode = Mode::Map;
    s.settle();
    s.click("Controls");
}
/// The graph's accessible description: counts and the selection.
fn graph_label(s: &Shell) -> String {
    s.output
        .platform_output
        .accesskit_update
        .as_ref()
        .unwrap()
        .nodes
        .iter()
        .find(|(_, n)| n.role() == egui::accesskit::Role::GraphicsDocument)
        .and_then(|(_, n)| n.label().map(str::to_owned))
        .expect("the graph is drawn")
}
fn has_node(s: &Shell, name: &str) -> bool {
    s.output
        .platform_output
        .accesskit_update
        .as_ref()
        .is_some_and(|u| u.nodes.iter().any(|(_, n)| n.label() == Some(name)))
}
/// The graph paper's bounds.
fn canvas(s: &Shell) -> egui::Rect {
    s.output
        .shapes
        .iter()
        .find_map(|c| match &c.shape {
            egui::Shape::Vec(v) => v.iter().find_map(|s| match s {
                egui::Shape::Rect(r) if r.fill == theme::canvas() => Some(r.rect),
                _ => None,
            }),
            _ => None,
        })
        .expect("graph paper")
}
/// Text drawn on the graph paper (labels, the panel, the legend), not in
/// the sidebars.
fn on_graph(s: &Shell, text: &str) -> bool {
    let paper = canvas(s);
    s.texts()
        .iter()
        .any(|(t, r)| (t == text || t.starts_with(&format!("{text}\n"))) && paper.contains_rect(*r))
}
fn on_graph_starting(s: &Shell, prefix: &str) -> bool {
    let paper = canvas(s);
    s.texts()
        .iter()
        .any(|(t, r)| t.starts_with(prefix) && paper.contains_rect(*r))
}
/// Text in the Connections rail.
fn in_rail(s: &Shell) -> Vec<String> {
    let left = s.text("Connections").left() - 4.0;
    s.texts()
        .into_iter()
        .filter(|(_, r)| r.left() >= left)
        .map(|(t, _)| t)
        .collect()
}
/// Click a painted point (a text field's placeholder, say).
fn click_at(s: &mut Shell, at: egui::Pos2) {
    s.frame(vec![egui::Event::PointerMoved(at)]);
    for pressed in [true, false] {
        s.frame(vec![egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        }]);
    }
    s.frame(vec![egui::Event::PointerGone]);
}
fn type_text(s: &mut Shell, text: &str) {
    s.frame(vec![egui::Event::Text(text.into())]);
    s.settle();
}
/// Note marks drawn with this exact fill on the graph paper, left of the
/// controls panel (whose colour buttons are round too) and larger than the
/// legend's dots.
fn marks(s: &Shell, fill: Color32) -> usize {
    fn visit(shape: &egui::Shape, fill: Color32, left_of: f32, n: &mut usize) {
        match shape {
            egui::Shape::Circle(c) if c.fill == fill && c.radius > 4.6 && c.center.x < left_of => {
                *n += 1
            }
            egui::Shape::Vec(v) => v.iter().for_each(|s| visit(s, fill, left_of, n)),
            _ => {}
        }
    }
    let left_of = s.text("Filters").left() - 16.0;
    let mut n = 0;
    for c in &s.output.shapes {
        visit(&c.shape, fill, left_of, &mut n);
    }
    n
}
/// Wait until the notebook's graph settings file holds `text`.
fn saved_settings_contain(s: &mut Shell, text: &str) -> String {
    let path = s
        .app
        .vault
        .as_ref()
        .unwrap()
        .root()
        .join(".note-lab/graph-preferences.json");
    let start = std::time::Instant::now();
    loop {
        if let Ok(saved) = fs::read_to_string(&path) {
            if saved.contains(text) {
                return saved;
            }
        }
        assert!(
            start.elapsed() < Duration::from_secs(8),
            "graph settings never held {text:?}"
        );
        std::thread::sleep(Duration::from_millis(40));
        s.frame(vec![]);
    }
}

#[test]
fn the_graph_search_filter_hides_notes_that_do_not_match_and_is_saved() {
    let mut s = Shell::open(notebook(), Vec2::new(1280.0, 850.0), 1.0);
    graph(&mut s);
    assert!(graph_label(&s).starts_with("Note graph. 4 displayed notes."));
    for title in ["Work plan", "Garden", "Recipes"] {
        assert!(on_graph(&s, title), "{title} is labelled before filtering");
    }
    let field = s.text(FILTER_HINT);
    click_at(&mut s, field.center());
    type_text(&mut s, "tag:#home");
    assert!(graph_label(&s).starts_with("Note graph. 2 displayed notes."));
    assert!(on_graph(&s, "Garden") && on_graph(&s, "Recipes"));
    assert!(!on_graph(&s, "Work plan"), "a non-matching note is hidden");
    assert!(!on_graph(&s, "Welcome"), "even the open note");
    assert!(on_graph(&s, "2 of 4 notes match"));
    // Tags are filtered with the query language's tag: operator (nested
    // tags too). Clearing the field shows every note again.
    s.frame(
        (0.."tag:#home".len())
            .map(|_| key(egui::Key::Backspace, false))
            .collect(),
    );
    s.settle();
    assert!(graph_label(&s).starts_with("Note graph. 4 displayed notes."));
    type_text(&mut s, "Welcome OR \"Work plan\"");
    assert!(graph_label(&s).starts_with("Note graph. 2 displayed notes."));
    assert!(
        on_graph_starting(&s, "2 of 4 notes    1 links"),
        "only the links between them"
    );
    // A query that cannot be read says so and leaves the graph unfiltered.
    type_text(&mut s, " (");
    assert!(graph_label(&s).starts_with("Note graph. 4 displayed notes."));
    assert!(s.texts().iter().any(|(t, _)| t.starts_with("Not applied.")));
    // The filter is a saved graph setting (format version 2).
    s.frame(vec![key(egui::Key::Backspace, false)]);
    s.frame(vec![key(egui::Key::Backspace, false)]);
    s.settle();
    let saved = saved_settings_contain(&mut s, "\"search\": \"Welcome OR \\\"Work plan\\\"\"");
    assert!(saved.contains("\"version\": 2"), "{saved}");
}

#[test]
fn the_tag_menu_adds_a_tag_filter_with_the_query_language() {
    let mut s = Shell::open(notebook(), Vec2::new(1280.0, 850.0), 1.0);
    graph(&mut s);
    s.click("Filter by tag…");
    assert!(
        has_node(&s, "#work  1"),
        "tags are listed with their note counts"
    );
    s.click("#home  2");
    assert_eq!(s.app.graph_canvas.preferences().search, "tag:#home");
    assert!(graph_label(&s).starts_with("Note graph. 2 displayed notes."));
    // A second tag narrows further (both must match).
    s.click("Filter by tag…");
    s.click("#work  1");
    assert_eq!(
        s.app.graph_canvas.preferences().search,
        "tag:#home tag:#work"
    );
    assert!(on_graph(&s, "No notes match these graph filters."));
}

#[test]
fn a_group_colours_its_notes_shows_in_the_legend_and_is_reordered_and_removed() {
    let mut s = Shell::open(notebook(), Vec2::new(1280.0, 850.0), 1.0);
    graph(&mut s);
    assert!(on_graph(
        &s,
        "Color the notes a search finds. When several groups match a note, the first one wins."
    ));
    s.click("New group");
    // Each row's controls fit the panel (so every one can be clicked).
    let panel_right = s.text("Filters").left() + 200.0 + 1.0;
    for name in [
        "Group 1 color: Red",
        "Move group 1 up",
        "Move group 1 down",
        "Remove group 1",
    ] {
        assert!(
            s.node(name).right() <= panel_right,
            "{name} {:?}",
            s.node(name)
        );
    }
    // The new group's search field takes the keyboard.
    type_text(&mut s, "tag:#home");
    assert!(
        on_graph(&s, "tag:#home · 2"),
        "the legend names the group and counts"
    );
    // Choose a colour from the presets.
    s.click("Group 1 color: Red");
    s.click("Teal");
    assert!(has_node(&s, "Group 1 color: Teal"));
    let teal = if theme::dark() {
        Color32::from_rgb(76, 190, 188)
    } else {
        Color32::from_rgb(30, 134, 136)
    };
    assert_eq!(
        marks(&s, teal),
        2,
        "Garden and Recipes take the group colour"
    );
    // A second group; the first matching group wins.
    s.click("New group");
    type_text(&mut s, "file:Garden OR tag:#work");
    assert!(on_graph(&s, "tag:#home · 2") && on_graph(&s, "file:Garden OR tag:#work · 1"));
    s.click("Move group 2 up");
    assert!(on_graph(&s, "file:Garden OR tag:#work · 2") && on_graph(&s, "tag:#home · 1"));
    let legend: Vec<_> = s
        .texts()
        .into_iter()
        .filter(|(t, _)| t.contains(" · "))
        .collect();
    let y = |name: &str| {
        legend
            .iter()
            .find(|(t, _)| t.starts_with(name))
            .unwrap()
            .1
            .top()
    };
    assert!(
        y("file:Garden OR") < y("tag:#home"),
        "the legend follows the group order"
    );
    assert_eq!(
        marks(&s, teal),
        1,
        "Garden now takes the first group's colour"
    );
    let groups = s.app.graph_canvas.preferences().groups;
    assert_eq!(groups[0].query, "file:Garden OR tag:#work");
    assert_eq!(groups[1].color, crate::graph_preferences::GroupColor::Teal);
    // Groups are saved with the notebook's graph settings.
    saved_settings_contain(&mut s, "\"color\": \"teal\"");
    s.click("Remove group 1");
    assert!(on_graph(&s, "tag:#home · 2"));
    assert!(!on_graph_starting(&s, "file:Garden OR"));
    let saved = saved_settings_contain(
        &mut s,
        "\"groups\": [\n      {\n        \"query\": \"tag:#home\"",
    );
    assert!(!saved.contains("Garden OR"), "{saved}");
    // Read back as a fresh window would (the app's own writer may briefly
    // hold the notebook's lock).
    let root = s.app.vault.as_ref().unwrap().root().to_path_buf();
    let start = std::time::Instant::now();
    let settings = loop {
        match Vault::open(&root).and_then(|v| v.graph_preferences()) {
            Ok(saved) => break saved.settings,
            Err(crate::Error::Busy) if start.elapsed() < Duration::from_secs(5) => {
                std::thread::sleep(Duration::from_millis(20));
            }
            Err(e) => panic!("{e}"),
        }
    };
    assert_eq!(settings.groups.len(), 1);
    assert_eq!(settings.groups[0].query, "tag:#home");
}

#[test]
fn attachment_and_unresolved_toggles_add_and_remove_their_nodes() {
    let mut s = Shell::open(notebook(), Vec2::new(1280.0, 850.0), 1.0);
    graph(&mut s);
    assert!(graph_label(&s).starts_with("Note graph. 4 displayed notes. Selected"));
    assert!(on_graph(&s, "2 unresolved references omitted"));
    s.click("Show attachments");
    assert!(graph_label(&s)
        .starts_with("Note graph. 4 displayed notes. 2 attachments, 0 unresolved links."));
    assert!(on_graph_starting(&s, "4 notes    2 files    5 links"));
    s.click("Show unresolved links");
    assert!(graph_label(&s)
        .starts_with("Note graph. 4 displayed notes. 2 attachments, 2 unresolved links."));
    assert!(on_graph_starting(
        &s,
        "4 notes    2 files    2 unresolved    7 links"
    ));
    assert!(!on_graph(&s, "2 unresolved references omitted"));
    s.click("Show attachments");
    assert!(graph_label(&s)
        .starts_with("Note graph. 4 displayed notes. 0 attachments, 2 unresolved links."));
    assert!(on_graph_starting(&s, "4 notes    2 unresolved    5 links"));
    s.click("Show unresolved links");
    assert!(graph_label(&s).starts_with("Note graph. 4 displayed notes. Selected"));
    assert!(on_graph_starting(&s, "4 notes    3 links"));
    let p = s.app.graph_canvas.preferences();
    assert!(!p.attachments && !p.unresolved);
}

#[test]
fn connections_list_a_linked_picture_under_files_and_not_as_a_missing_note() {
    let mut s = Shell::open(notebook(), Vec2::new(1280.0, 850.0), 1.0);
    s.app.mode = Mode::Read;
    s.settle();
    let rail = in_rail(&s);
    let at = |text: &str| rail.iter().position(|t| t == text);
    assert!(at("Files").is_some(), "{rail:?}");
    for text in [
        "photo.png",
        "Plan.pdf",
        "attachments · picture, shown in the note",
        "docs · file",
    ] {
        assert!(at(text) > at("Files"), "{text} under Files: {rail:?}");
    }
    assert!(has_node(&s, "Open photo.png") && has_node(&s, "Open Plan.pdf"));
    // Only the note not written yet is a missing note, and the missing
    // picture a missing file; linked files are listed once, under Files.
    let missing: Vec<_> = rail
        .iter()
        .filter(|t| *t == "Note not found" || *t == "File not found")
        .collect();
    assert_eq!(missing, vec!["Note not found", "File not found"]);
    assert_eq!(rail.iter().filter(|t| *t == "photo.png").count(), 1);
    assert_eq!(rail.iter().filter(|t| *t == "Plan.pdf").count(), 1);
    assert!(at("Someday") < at("Files") && at("Work plan") < at("Files"));
    // Open hands the file to the system.
    let at = s.node("Open photo.png").center();
    let mut opened = vec![];
    for event in [
        egui::Event::PointerMoved(at),
        egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: Default::default(),
        },
        egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: Default::default(),
        },
    ] {
        s.frame(vec![event]);
        opened.extend(
            s.output
                .platform_output
                .commands
                .iter()
                .filter_map(|c| match c {
                    egui::OutputCommand::OpenUrl(open) => Some(open.url.clone()),
                    _ => None,
                }),
        );
    }
    assert_eq!(opened.len(), 1, "{opened:?}");
    assert!(opened[0].starts_with("file://") && opened[0].ends_with("/attachments/photo.png"));
}

/// Opt-in review renders of the redesigned graph: global, local, hover,
/// groups with the controls, and dark. Set NOTE_LAB_GRAPH_SHOTS to an output
/// folder; NOTE_LAB_SHOTS_FIXTURE to a notebook to copy (else this file's).
#[test]
#[ignore = "writes review screenshots; set NOTE_LAB_GRAPH_SHOTS to an output folder"]
fn render_graph_review_shots() {
    let Some(out) = std::env::var_os("NOTE_LAB_GRAPH_SHOTS").map(PathBuf::from) else {
        return;
    };
    fs::create_dir_all(&out).unwrap();
    let fresh = || match std::env::var_os("NOTE_LAB_SHOTS_FIXTURE").map(PathBuf::from) {
        Some(fixture) => {
            let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(".test-work");
            let dir = tempfile::tempdir_in(root).unwrap();
            copy_tree(&fixture, dir.path());
            dir
        }
        None => notebook(),
    };
    // Let the layout settle (it stops on its own), then the camera.
    let settle = |s: &mut Shell| {
        let start = std::time::Instant::now();
        s.frame(vec![]);
        while s.app.graph_canvas.arranging() && start.elapsed() < Duration::from_secs(20) {
            std::thread::sleep(Duration::from_millis(30));
            s.frame(vec![]);
        }
        for _ in 0..40 {
            s.frame(vec![]);
        }
    };
    let hover = |s: &mut Shell| {
        let title = s.app.graph_canvas.busiest().unwrap();
        let at = canvas(s).center() + s.app.graph_canvas.offset_of(&title).unwrap();
        for _ in 0..20 {
            s.frame(vec![egui::Event::PointerMoved(at)]);
        }
    };
    for (name, size, ppp) in [
        ("wide", Vec2::new(1280.0, 850.0), 1.0),
        ("small", Vec2::new(760.0, 520.0), 2.0),
    ] {
        for dark in [false, true] {
            let tone = if dark { "dark" } else { "light" };
            let mut s = Shell::open(fresh(), size, ppp);
            if dark {
                s.ctx.set_theme(egui::Theme::Dark);
            }
            if let Some(id) = s
                .app
                .snapshot
                .as_ref()
                .unwrap()
                .notes
                .iter()
                .find(|n| n.path.ends_with("Methods.md"))
                .map(|n| n.id.clone())
            {
                s.app.select(&id);
            }
            s.app.mode = Mode::Map;
            settle(&mut s);
            s.shoot(&out.join(format!("{name}-{tone}-global.png")));
            hover(&mut s);
            s.shoot(&out.join(format!("{name}-{tone}-hover.png")));
            s.frame(vec![egui::Event::PointerGone]);
            s.click("Local");
            settle(&mut s);
            s.shoot(&out.join(format!("{name}-{tone}-local.png")));
            s.click("All notes");
            s.click("Controls");
            s.click("New group");
            type_text(&mut s, "path:Research");
            s.click("New group");
            type_text(&mut s, "path:Product");
            s.click("Show unresolved links");
            settle(&mut s);
            s.shoot(&out.join(format!("{name}-{tone}-groups.png")));
        }
    }
}
