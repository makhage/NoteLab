//! mm-polish, through the app's real frames: `internal-link`
//! nodes open their note from the Read view and Live Preview (⌘-click in a
//! new tab, hovering previews it), the harder examples paint in both views,
//! and exported pages stay free of links.
use super::*;
use egui::text::{CCursor, CCursorRange};

use super::super::mermaid::{self, polish_examples::POLISH};

fn notebook(files: &[(&str, &str)]) -> tempfile::TempDir {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let dir = tempfile::tempdir_in(root.join(".test-work")).unwrap();
    for (path, text) in files {
        fs::write(dir.path().join(path), text).unwrap();
    }
    dir
}
/// The bounds of the accessible node with this role and label.
fn find_role(s: &Shell, role: egui::accesskit::Role, name: &str) -> Option<egui::Rect> {
    let update = s.output.platform_output.accesskit_update.as_ref()?;
    let (_, node) = update
        .nodes
        .iter()
        .find(|(_, n)| n.role() == role && n.label() == Some(name))?;
    let b = node.bounds()?;
    Some(egui::Rect::from_min_max(
        egui::pos2(b.x0 as f32, b.y0 as f32),
        egui::pos2(b.x1 as f32, b.y1 as f32),
    ))
}
fn press(s: &mut Shell, at: egui::Pos2, modifiers: egui::Modifiers) {
    s.frame(vec![egui::Event::PointerMoved(at)]);
    for pressed in [true, false] {
        s.frame(vec![egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers,
        }]);
    }
    s.frame(vec![egui::Event::PointerGone]);
    s.settle();
}
fn current_path(s: &Shell) -> String {
    let id = s.app.current.clone().unwrap();
    s.app
        .snapshot
        .as_ref()
        .unwrap()
        .note(&id)
        .unwrap()
        .path
        .clone()
}
const NOTE: &str = "# Map\n\nIntro.\n\n```mermaid\nflowchart LR\n    A[Overview] --> B[Roadmap plan]\n    A --> C[Not a link]\n    class A,B internal-link;\n```\n\nAfter.\n";

#[test]
fn internal_link_nodes_open_their_note_from_the_read_view() {
    let dir = notebook(&[
        ("Map.md", NOTE),
        ("Roadmap plan.md", "# Roadmap plan\n\nThe plan.\n"),
        ("Overview.md", "# Overview\n\nEverything.\n"),
    ]);
    let mut s = Shell::open(dir, Vec2::new(1280.0, 900.0), 1.0);
    s.select("Map.md");
    s.app.mode = Mode::Read;
    s.settle();
    let link = find_role(&s, egui::accesskit::Role::Link, "Roadmap plan")
        .expect("the internal-link node is an accessible link");
    // Resting the pointer on it shows the note's preview, as other note
    // links do.
    for _ in 0..8 {
        s.frame(vec![egui::Event::PointerMoved(link.center())]);
    }
    assert!(
        s.texts().iter().any(|(t, _)| t.contains("The plan.")),
        "no preview card"
    );
    // The node without the class is no link.
    assert!(find_role(&s, egui::accesskit::Role::Link, "Not a link").is_none());
    press(&mut s, link.center(), egui::Modifiers::NONE);
    assert_eq!(current_path(&s), "Roadmap plan.md");
    // ⌘-click opens the note in a new tab.
    s.select("Map.md");
    s.app.mode = Mode::Read;
    s.settle();
    let before = super::super::tabs::load(&s.ctx).ids.len();
    let link = find_role(&s, egui::accesskit::Role::Link, "Overview").unwrap();
    press(&mut s, link.center(), egui::Modifiers::COMMAND);
    let tabs = super::super::tabs::load(&s.ctx);
    assert!(tabs.ids.len() > before, "{:?}", tabs.ids);
}

#[test]
fn internal_link_nodes_open_their_note_from_live_preview() {
    let dir = notebook(&[
        ("Map.md", NOTE),
        ("Roadmap plan.md", "# Roadmap plan\n\nThe plan.\n"),
    ]);
    let mut s = Shell::open(dir, Vec2::new(1280.0, 900.0), 1.0);
    s.select("Map.md");
    s.app.mode = Mode::Write;
    s.settle();
    // The caret in the heading, so the diagram is drawn.
    let id = s.app.current.clone().unwrap();
    let editor = super::super::link_editor::editor_id(&id);
    let mut state = egui::text_edit::TextEditState::load(&s.ctx, editor).unwrap_or_default();
    state
        .cursor
        .set_char_range(Some(CCursorRange::one(CCursor::new(2))));
    state.store(&s.ctx, editor);
    s.settle();
    let link = find_role(&s, egui::accesskit::Role::Link, "Roadmap plan")
        .expect("the diagram is drawn in Live Preview");
    press(&mut s, link.center(), egui::Modifiers::NONE);
    assert_eq!(current_path(&s), "Roadmap plan.md");
}

/// The bounds of the accessible node with this label.
fn find(s: &Shell, name: &str) -> Option<egui::Rect> {
    let update = s.output.platform_output.accesskit_update.as_ref()?;
    let (_, node) = update.nodes.iter().find(|(_, n)| n.label() == Some(name))?;
    let b = node.bounds()?;
    Some(egui::Rect::from_min_max(
        egui::pos2(b.x0 as f32, b.y0 as f32),
        egui::pos2(b.x1 as f32, b.y1 as f32),
    ))
}
/// Shapes and text galleys painted inside `rect`.
fn painted(s: &Shell, rect: egui::Rect) -> (usize, Vec<String>) {
    fn visit(shape: &egui::Shape, rect: egui::Rect, marks: &mut usize, texts: &mut Vec<String>) {
        match shape {
            egui::Shape::Vec(v) => v.iter().for_each(|x| visit(x, rect, marks, texts)),
            egui::Shape::Text(t) => {
                if rect.expand(2.0).contains(t.pos) {
                    texts.push(t.galley.job.text.clone());
                }
            }
            egui::Shape::Noop => {}
            other => {
                if rect.expand(2.0).intersects(other.visual_bounding_rect()) {
                    *marks += 1;
                }
            }
        }
    }
    let (mut marks, mut texts) = (0, Vec::new());
    for c in &s.output.shapes {
        visit(&c.shape, rect, &mut marks, &mut texts);
    }
    (marks, texts)
}

#[test]
fn polish_examples_paint_in_the_read_view_and_live_preview() {
    for (name, source, labels) in POLISH {
        let note = format!("# {name}\n\n```mermaid\n{source}```\n");
        let mut s = Shell::open(
            notebook(&[("Welcome.md", &note)]),
            Vec2::new(1280.0, 1400.0),
            1.0,
        );
        let summary = mermaid::parse(source).summary();
        for mode in [Mode::Read, Mode::Write] {
            s.app.mode = mode;
            s.settle();
            let rect = find(&s, &summary).unwrap_or_else(|| panic!("{name} in {mode:?}"));
            let (marks, texts) = painted(&s, rect);
            assert!(marks >= 4, "{name} {mode:?}: {marks} shapes");
            let all = texts.join(" ");
            for l in labels.iter().take(2) {
                // Formatted labels paint run by run, so look for each word.
                for word in l.split_whitespace() {
                    assert!(all.contains(word), "{name} {mode:?}: {word} not in {all}");
                }
            }
        }
    }
}

#[test]
fn polish_examples_export_without_links() {
    let mut note = String::from("# Polish\n\n");
    for (name, source, _) in POLISH {
        note.push_str(&format!("## {name}\n\n```mermaid\n{source}```\n\n"));
    }
    let page = super::super::export::note_html("Polish", &note);
    assert_eq!(page.matches("<svg class=\"diagram\"").count(), POLISH.len());
    assert!(
        !page.contains("<a ") && !page.contains("xlink"),
        "no links in SVG"
    );
    for (name, source, _) in POLISH {
        let summary = mermaid::parse(source).summary();
        assert!(page.contains(&summary), "{name}: {summary}");
    }
}

// fin2: folded subgraphs open with a click in both views, and fold again
// from their title; the card is a button named for what it hides.
const FOLDED: &str = "# Folded\n\n```mermaid\nflowchart LR\n    X[Start] --> A\n    subgraph g@{ view: collapsed } [Group]\n        A[Inner one] --> B[Inner two]\n    end\n```\n\nAfter.\n";

fn toggles_folded(s: &mut Shell) {
    let button = egui::accesskit::Role::Button;
    let card = find_role(s, button, "Show 2 nodes in Group").expect("the folded card is a button");
    assert!(!s.texts().iter().any(|(t, _)| t == "Inner one"));
    press(s, card.center(), egui::Modifiers::NONE);
    assert!(
        s.texts().iter().any(|(t, _)| t == "Inner one"),
        "not opened"
    );
    assert!(find_role(s, button, "Show 2 nodes in Group").is_none());
    let title = find_role(s, button, "Fold Group").expect("the opened title folds it");
    press(s, title.center(), egui::Modifiers::NONE);
    assert!(
        !s.texts().iter().any(|(t, _)| t == "Inner one"),
        "not folded again"
    );
    assert!(find_role(s, button, "Show 2 nodes in Group").is_some());
}

#[test]
fn folded_subgraphs_open_with_a_click_in_both_views() {
    let dir = notebook(&[("Folded.md", FOLDED)]);
    let note = dir.path().join("Folded.md");
    let mut s = Shell::open(dir, Vec2::new(1280.0, 900.0), 1.0);
    s.select("Folded.md");
    s.app.mode = Mode::Read;
    s.settle();
    toggles_folded(&mut s);
    s.app.mode = Mode::Write;
    s.settle();
    let id = s.app.current.clone().unwrap();
    let editor = super::super::link_editor::editor_id(&id);
    let mut state = egui::text_edit::TextEditState::load(&s.ctx, editor).unwrap_or_default();
    state
        .cursor
        .set_char_range(Some(CCursorRange::one(CCursor::new(2))));
    state.store(&s.ctx, editor);
    s.settle();
    toggles_folded(&mut s);
    // The note itself is unchanged: exports use the written state.
    let text = fs::read_to_string(note).unwrap();
    assert_eq!(text, FOLDED);
}
