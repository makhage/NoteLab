//! mm-charts slice, through the app's real frames: Kanban, radar, treemap,
//! Venn, Ishikawa, Wardley, Cynefin and tree view diagrams painted in the
//! Read view and in Live Preview (their source shown where the caret is),
//! and HTML export with an SVG per diagram.
use super::*;
use egui::text::{CCursor, CCursorRange};

use super::super::mermaid::{self, charts_examples::CHARTS};

fn notebook(files: &[(&str, &str)]) -> tempfile::TempDir {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let dir = tempfile::tempdir_in(root.join(".test-work")).unwrap();
    for (path, text) in files {
        fs::write(dir.path().join(path), text).unwrap();
    }
    dir
}
fn every_chart_note() -> String {
    let mut note = String::from("# Charts\n\nEvery kind this slice draws.\n\n");
    for (name, source, _) in CHARTS {
        note.push_str(&format!("## {name}\n\n```mermaid\n{source}```\n\n"));
    }
    note
}
fn summary(source: &str) -> String {
    mermaid::parse(source).summary()
}
/// The bounds of the accessible node with this label, if it is laid out.
fn find(s: &Shell, name: &str) -> Option<egui::Rect> {
    let update = s.output.platform_output.accesskit_update.as_ref()?;
    let (_, node) = update.nodes.iter().find(|(_, n)| n.label() == Some(name))?;
    let b = node.bounds()?;
    Some(egui::Rect::from_min_max(
        egui::pos2(b.x0 as f32, b.y0 as f32),
        egui::pos2(b.x1 as f32, b.y1 as f32),
    ))
}
/// Scroll the document down until the node is wholly in view.
fn scroll_to(s: &mut Shell, name: &str) -> egui::Rect {
    let view_bottom = s.size.y - 40.0;
    for _ in 0..160 {
        if let Some(r) = find(s, name) {
            if r.top() >= 40.0 && r.bottom() <= view_bottom {
                return r;
            }
            if r.top() < 40.0 && r.height() > view_bottom - 40.0 {
                return r;
            }
        }
        let delta = match find(s, name) {
            Some(r) if r.top() < 40.0 => 120.0,
            Some(r) => -(r.bottom() - view_bottom + 20.0).clamp(40.0, 400.0),
            None => -300.0,
        };
        s.frame(vec![
            egui::Event::PointerMoved(egui::pos2(s.size.x * 0.55, s.size.y * 0.5)),
            egui::Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: Vec2::new(0.0, delta),
                modifiers: egui::Modifiers::NONE,
            },
        ]);
        s.frame(vec![]);
    }
    s.settle();
    find(s, name).unwrap_or_else(|| panic!("{name} never came into view"))
}
/// Non-text shapes and text galleys painted inside `rect`.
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
/// Whether every word of `want` is painted, in order, across lines.
fn shows(texts: &[String], want: &str) -> bool {
    let all = texts.join(" ");
    let all: Vec<&str> = all.split_whitespace().collect();
    let words: Vec<&str> = want.split_whitespace().collect();
    all.windows(words.len()).any(|w| w == words.as_slice())
}

#[test]
fn every_chart_type_paints_in_the_read_view() {
    let note = every_chart_note();
    let mut s = Shell::open(
        notebook(&[("Welcome.md", &note)]),
        Vec2::new(1280.0, 900.0),
        1.0,
    );
    s.app.mode = Mode::Read;
    s.settle();
    for (name, source, labels) in CHARTS {
        let label = summary(source);
        let rect = scroll_to(&mut s, &label);
        let (marks, texts) = painted(&s, rect);
        assert!(
            marks >= 6,
            "{name}: only {marks} shapes painted in {rect:?}"
        );
        for want in labels {
            assert!(
                shows(&texts, want),
                "{name}: {want:?} not painted; painted {texts:?}"
            );
        }
    }
}

#[test]
fn chart_types_paint_in_live_preview_until_the_caret_enters_them() {
    for (name, source, labels) in CHARTS {
        let note = format!("# Welcome\n\nIntro line.\n\n```mermaid\n{source}```\n\nAfter.\n");
        let mut s = Shell::open(
            notebook(&[("Welcome.md", &note)]),
            Vec2::new(1280.0, 1500.0),
            1.0,
        );
        s.app.mode = Mode::Write;
        s.settle();
        let id = s.app.current.clone().unwrap();
        let editor = super::super::link_editor::editor_id(&id);
        let put_caret = |s: &mut Shell, at: usize| {
            let mut state =
                egui::text_edit::TextEditState::load(&s.ctx, editor).unwrap_or_default();
            state
                .cursor
                .set_char_range(Some(CCursorRange::one(CCursor::new(at))));
            state.store(&s.ctx, editor);
            s.ctx.memory_mut(|m| m.request_focus(editor));
            s.settle();
        };
        // The caret in the heading: the diagram is drawn, not its source.
        put_caret(&mut s, 2);
        let rect = find(&s, &summary(source)).unwrap_or_else(|| panic!("{name} is drawn"));
        let (marks, texts) = painted(&s, rect);
        assert!(marks >= 6, "{name}: {marks} shapes in {rect:?}");
        assert!(shows(&texts, labels[0]), "{name}: {texts:?}");
        // The caret inside the fence: its source shows instead.
        let body_line = source
            .lines()
            .nth(source.lines().count() / 2)
            .unwrap()
            .trim();
        let inside = note[..note.find("```mermaid").unwrap() + 12]
            .chars()
            .count();
        put_caret(&mut s, inside);
        assert!(
            find(&s, &summary(source)).is_none(),
            "{name}: the source is shown instead"
        );
        assert!(
            s.texts().into_iter().any(|(t, _)| t.contains(body_line)),
            "{name}: {body_line:?} not in the editor"
        );
        // Back out: drawn again.
        put_caret(&mut s, 2);
        assert!(find(&s, &summary(source)).is_some(), "{name}");
    }
}

#[test]
fn html_export_has_an_svg_per_chart_and_errors_with_their_line() {
    let mut note = every_chart_note();
    note.push_str("```mermaid\nvenn-beta\n  set A\n  union A,B\n```\n\n```mermaid\nkanban\n  todo[Todo]\n    a[Unclosed\n```\n");
    let mut s = Shell::open(
        notebook(&[("Welcome.md", &note)]),
        Vec2::new(1280.0, 850.0),
        1.0,
    );
    s.settle();
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let out = tempfile::tempdir_in(root.join(".test-work")).unwrap();
    let path = out.path().join("Charts.html");
    let id = s.app.current.clone().unwrap();
    let (title, text) = (
        s.app.buffers[&id].title.clone(),
        s.app.buffers[&id].text.clone(),
    );
    let ctx = s.ctx.clone();
    s.app.write_export(&ctx, &path, &title, &text, false);
    let page = fs::read_to_string(&path).unwrap();
    assert_eq!(page.matches("<svg class=\"diagram\"").count(), CHARTS.len());
    assert_eq!(page.matches("</svg>").count(), CHARTS.len());
    for (name, source, labels) in CHARTS {
        assert!(
            page.contains(&format!("aria-label=\"{}\"", summary(source))),
            "{name}"
        );
        for label in labels
            .iter()
            .filter(|l| !l.contains('&') && !l.contains('\''))
        {
            assert!(
                page.contains(label.split_whitespace().next().unwrap()),
                "{name}: {label}"
            );
        }
    }
    assert!(page.contains("Line 3: `B` is not a set; declare it with `set` first"));
    assert!(page.contains("Line 3: `[` after `a` is never closed with `]`"));
    assert!(!page.contains("<script"));
    // The Kanban ticket address is text, not a link.
    assert!(!page.contains("href=\"https://tracker.example.org"));
}
