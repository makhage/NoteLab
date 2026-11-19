//! mm-flows slice, through the app's real frames: use case, swimlane,
//! ZenUML, event modeling and agentflow diagrams painted in the Read view
//! and in Live Preview, their mistakes shown with their line, and HTML
//! export with an SVG for each.
use super::*;

use super::super::super::mermaid::flows_examples::{FLOWS, FLOWS_EXTRA};

fn flows_note() -> String {
    let mut note = String::from("# Flows\n\nEvery mm-flows kind.\n\n");
    for (name, source, _) in FLOWS.iter().chain(FLOWS_EXTRA.iter()) {
        note.push_str(&format!("## {name}\n\n```mermaid\n{source}```\n\n"));
    }
    note
}

#[test]
fn flows_types_paint_in_the_read_view() {
    let note = flows_note();
    let mut s = Shell::open(
        notebook(&[("Welcome.md", &note)]),
        Vec2::new(1280.0, 900.0),
        1.0,
    );
    s.app.mode = Mode::Read;
    s.settle();
    for (name, source, labels) in FLOWS.iter().chain(FLOWS_EXTRA.iter()) {
        let label = summary(source);
        let rect = scroll_to(&mut s, &label);
        let (marks, texts) = painted(&s, rect);
        assert!(
            marks >= 8,
            "{name}: only {marks} shapes painted in {rect:?}"
        );
        for want in labels.iter() {
            assert!(
                texts.iter().any(|t| t.contains(want)),
                "{name}: {want:?} not painted; painted {texts:?}"
            );
        }
    }
}

#[test]
fn flows_types_paint_in_live_preview_until_the_caret_enters_them() {
    let mut note = String::from("# Welcome\n\nIntro line.\n\n");
    for (_, source, _) in FLOWS.iter() {
        note.push_str(&format!("```mermaid\n{source}```\n\n"));
    }
    note.push_str("After.\n");
    let mut s = Shell::open(
        notebook(&[("Welcome.md", &note)]),
        Vec2::new(1280.0, 5200.0),
        1.0,
    );
    s.app.mode = Mode::Write;
    s.settle();
    let id = s.app.current.clone().unwrap();
    let editor = super::super::super::link_editor::editor_id(&id);
    let put_caret = |s: &mut Shell, at: usize| {
        let mut state = egui::text_edit::TextEditState::load(&s.ctx, editor).unwrap_or_default();
        state
            .cursor
            .set_char_range(Some(CCursorRange::one(CCursor::new(at))));
        state.store(&s.ctx, editor);
        s.ctx.memory_mut(|m| m.request_focus(editor));
        s.settle();
    };
    put_caret(&mut s, 2);
    for (name, source, labels) in FLOWS.iter() {
        let rect = find(&s, &summary(source)).unwrap_or_else(|| panic!("{name} is drawn"));
        let (marks, texts) = painted(&s, rect);
        assert!(marks >= 8, "{name}: {marks} shapes in {rect:?}");
        assert!(
            texts.iter().any(|t| t.contains(labels[0])),
            "{name}: {texts:?}"
        );
    }
    // The caret in the ZenUML fence: its source shows, the others stay drawn.
    let zen = FLOWS[2].1;
    let inside = note[..note.find("Web.place(cart)").unwrap()]
        .chars()
        .count();
    put_caret(&mut s, inside);
    assert!(
        find(&s, &summary(zen)).is_none(),
        "the source is shown instead"
    );
    assert!(find(&s, &summary(FLOWS[0].1)).is_some());
    assert!(s
        .texts()
        .into_iter()
        .any(|(t, _)| t.contains("Web.place(cart) {")));
    put_caret(&mut s, 2);
    assert!(find(&s, &summary(zen)).is_some());
}

#[test]
fn flows_mistakes_show_their_line_in_the_read_view() {
    let note = "# Welcome\n\n```mermaid\nusecase-beta\n  actor A\n  A --> B --> C\n```\n\n```mermaid\neventmodeling\ntf 01 ui A\ntf 01 cmd B\n```\n\n```mermaid\nzenuml\n  A.m() {\n```\n";
    let mut s = Shell::open(
        notebook(&[("Welcome.md", note)]),
        Vec2::new(1280.0, 900.0),
        1.0,
    );
    s.app.mode = Mode::Read;
    s.settle();
    let texts: Vec<String> = s.texts().into_iter().map(|(t, _)| t).collect();
    for want in [
        "Line 3: ",
        "Line 3: time frame 01 is already on line 2",
        "Line 2: this block is never closed",
    ] {
        assert!(
            texts.iter().any(|t| t.starts_with(want)),
            "{want}: {texts:?}"
        );
    }
}

#[test]
fn flows_html_export_has_an_svg_for_each() {
    let note = flows_note();
    let mut s = Shell::open(
        notebook(&[("Welcome.md", &note)]),
        Vec2::new(1280.0, 850.0),
        1.0,
    );
    s.settle();
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let out = tempfile::tempdir_in(root.join(".test-work")).unwrap();
    let path = out.path().join("Flows.html");
    let id = s.app.current.clone().unwrap();
    let (title, text) = (
        s.app.buffers[&id].title.clone(),
        s.app.buffers[&id].text.clone(),
    );
    let ctx = s.ctx.clone();
    s.app.write_export(&ctx, &path, &title, &text, false);
    let page = fs::read_to_string(&path).unwrap();
    let count = FLOWS.len() + FLOWS_EXTRA.len();
    assert_eq!(page.matches("<svg class=\"diagram\"").count(), count);
    for (name, source, labels) in FLOWS.iter().chain(FLOWS_EXTRA.iter()) {
        assert!(
            page.contains(&format!("aria-label=\"{}\"", summary(source))),
            "{name}"
        );
        let first = super::super::super::mermaid::paint::esc(labels[0]);
        assert!(page.contains(&first), "{name}: {first}");
    }
    assert!(!page.contains("<script"));
}
