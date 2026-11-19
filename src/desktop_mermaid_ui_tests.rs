//! Mermaid slice, through the app's real frames: every diagram type painted
//! in the Read view and in Live Preview (with its source shown where the
//! caret is), parse errors shown with their line, HTML export with an SVG
//! per diagram, and the opt-in review shots.
use super::*;
use egui::text::{CCursor, CCursorRange};

use super::super::mermaid::{self, examples::ALL};

#[path = "desktop_mermaid_flows_ui_tests.rs"] // mm-flows
mod mm_flows; // mm-flows

fn notebook(files: &[(&str, &str)]) -> tempfile::TempDir {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let dir = tempfile::tempdir_in(root.join(".test-work")).unwrap();
    for (path, text) in files {
        fs::write(dir.path().join(path), text).unwrap();
    }
    dir
}
fn every_type_note() -> String {
    let mut note = String::from("# Diagrams\n\nEvery kind Note Lab draws.\n\n");
    for (name, source, _) in ALL {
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
    for _ in 0..120 {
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

#[test]
fn every_diagram_type_paints_in_the_read_view() {
    let note = every_type_note();
    let mut s = Shell::open(
        notebook(&[("Welcome.md", &note)]),
        Vec2::new(1280.0, 900.0),
        1.0,
    );
    s.app.mode = Mode::Read;
    s.settle();
    for (name, source, labels) in ALL {
        let label = summary(source);
        let rect = scroll_to(&mut s, &label);
        let (marks, texts) = painted(&s, rect);
        assert!(
            marks >= 8,
            "{name}: only {marks} shapes painted in {rect:?}"
        );
        for want in labels {
            assert!(
                texts.iter().any(|t| t.contains(want)),
                "{name}: {want:?} not painted; painted {texts:?}"
            );
        }
    }
}

#[test]
fn errors_show_the_source_and_the_line_and_unsupported_types_say_so() {
    let note = "# Welcome\n\n```mermaid\ngantt\n  dateFormat YYYY-MM-DD\n  Task : 2024-02-31, 3d\n```\n\n```mermaid\nnotYetADiagram\n  Alice->Bob: hi\n```\n"; // mm-flows
    let mut s = Shell::open(
        notebook(&[("Welcome.md", note)]),
        Vec2::new(1280.0, 850.0),
        1.0,
    );
    s.app.mode = Mode::Read;
    s.settle();
    let texts: Vec<String> = s.texts().into_iter().map(|(t, _)| t).collect();
    assert!(
        texts
            .iter()
            .any(|t| t.starts_with("Line 3: `2024-02-31` is not a date")),
        "{texts:?}"
    );
    assert!(texts.iter().any(|t| t.contains("Task : 2024-02-31, 3d")));
    assert!(texts
        .iter()
        .any(|t| t.contains("Diagram type not supported yet (notYetADiagram)")));
    // mm-flows
}

#[test]
fn diagrams_paint_in_live_preview_until_the_caret_enters_them() {
    let flow = mermaid::examples::FLOW;
    let pie = mermaid::examples::PIE;
    let note = format!(
        "# Welcome\n\nIntro line.\n\n```mermaid\n{flow}```\n\n```mermaid\n{pie}```\n\nAfter.\n"
    );
    let mut s = Shell::open(
        notebook(&[("Welcome.md", &note)]),
        Vec2::new(1280.0, 1400.0),
        1.0,
    );
    s.app.mode = Mode::Write;
    s.settle();
    let id = s.app.current.clone().unwrap();
    let editor = super::super::link_editor::editor_id(&id);
    let put_caret = |s: &mut Shell, at: usize| {
        let mut state = egui::text_edit::TextEditState::load(&s.ctx, editor).unwrap_or_default();
        state
            .cursor
            .set_char_range(Some(CCursorRange::one(CCursor::new(at))));
        state.store(&s.ctx, editor);
        s.ctx.memory_mut(|m| m.request_focus(editor));
        s.settle();
    };
    // The caret in the heading: both diagrams are drawn, not their source.
    put_caret(&mut s, 2);
    for source in [flow, pie] {
        let rect = find(&s, &summary(source)).expect("the diagram is drawn");
        let (marks, _) = painted(&s, rect);
        assert!(marks >= 8, "{marks} shapes in {rect:?}");
    }
    let pie_rect = find(&s, &summary(pie)).unwrap();
    let (_, pie_texts) = painted(&s, pie_rect);
    assert!(
        pie_texts.iter().any(|t| t == "Dogs  [386]"),
        "{pie_texts:?}"
    );
    // No code panel is painted under a drawn diagram.
    let flow_rect = find(&s, &summary(flow)).unwrap();
    let code_bg = super::super::theme::code_bg();
    let panels = s
        .output
        .shapes
        .iter()
        .filter(|c| {
            fn has(shape: &egui::Shape, rect: egui::Rect, bg: Color32) -> bool {
                match shape {
                    egui::Shape::Vec(v) => v.iter().any(|x| has(x, rect, bg)),
                    egui::Shape::Rect(r) => r.fill == bg && r.rect.intersects(rect.shrink(4.0)),
                    _ => false,
                }
            }
            has(&c.shape, flow_rect, code_bg)
        })
        .count();
    assert_eq!(panels, 0);
    // The caret inside the flowchart's fence: its source shows, the pie
    // stays drawn.
    let inside = note[..note.find("A[Start]").unwrap()].chars().count();
    put_caret(&mut s, inside);
    assert!(
        find(&s, &summary(flow)).is_none(),
        "the source is shown instead"
    );
    assert!(find(&s, &summary(pie)).is_some());
    let editor_text = s
        .texts()
        .into_iter()
        .any(|(t, _)| t.contains("A[Start] --> B{Is it ready?}"));
    assert!(editor_text);
    // Back out: drawn again.
    put_caret(&mut s, 2);
    assert!(find(&s, &summary(flow)).is_some());
}

#[test]
fn html_export_has_an_svg_per_diagram() {
    let mut note = every_type_note();
    note.push_str(
        "```mermaid\nnotYetADiagram\n  A->B: x\n```\n\n```mermaid\npie\n  \"A\" : -5\n```\n",
    ); // mm-flows
    let mut s = Shell::open(
        notebook(&[("Welcome.md", &note)]),
        Vec2::new(1280.0, 850.0),
        1.0,
    );
    s.settle();
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let out = tempfile::tempdir_in(root.join(".test-work")).unwrap();
    let path = out.path().join("Diagrams.html");
    let id = s.app.current.clone().unwrap();
    let (title, text) = (
        s.app.buffers[&id].title.clone(),
        s.app.buffers[&id].text.clone(),
    );
    let ctx = s.ctx.clone();
    s.app.write_export(&ctx, &path, &title, &text, false);
    let page = fs::read_to_string(&path).unwrap();
    assert_eq!(page.matches("<svg class=\"diagram\"").count(), ALL.len());
    assert_eq!(page.matches("</svg>").count(), ALL.len());
    for (name, source, _) in ALL {
        assert!(
            page.contains(&format!("aria-label=\"{}\"", summary(source))),
            "{name}"
        );
    }
    assert!(page.contains("Diagram type not supported yet (notYetADiagram)")); // mm-flows
    assert!(page.contains("Line 2: a slice&#39;s value cannot be negative"));
    assert!(!page.contains("<script"));
}

/// Review shots of every diagram type, light and dark, written to the
/// folder `NOTE_LAB_SHOTS` names (GPU through `desktop_offscreen`).
#[test]
#[ignore = "writes review screenshots; set NOTE_LAB_SHOTS to an output folder"]
fn mermaid_review_shots() {
    let Some(out) = std::env::var_os("NOTE_LAB_SHOTS").map(PathBuf::from) else {
        return;
    };
    fs::create_dir_all(&out).unwrap();
    // fin-polish: a fixed "today", so Gantt shots are the same every day.
    mermaid::gantt::set_today(Some(
        crate::date_format::days(crate::dates::Date {
            year: 2025,
            month: 3,
            day: 12,
        }) * 1440
            + 12 * 60,
    ));
    let only = std::env::var("NOTE_LAB_SHOTS_ONLY").ok();
    // Harder layouts, for review only.
    const EXTRA: [(&str, &str, &[&str]); 3] = [
        // Mermaid slice (gaps): `par_over`.
        ("sequence-par-over", "sequenceDiagram\n  participant A as Phone\n  participant B as Server\n  par_over Upload\n    A->>B: chunk one\n  and Verify\n    B-->>A: checksum\n  end\n  A->>B: done\n", &[]),
        ("flowchart-lr", "flowchart LR\n  subgraph client [Client]\n    UI[Web app] -->|request| API\n  end\n  subgraph server [Server]\n    direction TB\n    API[API gateway] --> Auth{Signed in?}\n    Auth -->|no| Login[Login page]\n    Auth -->|yes| Svc[(Orders DB)]\n    subgraph jobs [Jobs]\n      Q[[Queue]] --> W(Worker)\n    end\n    Svc --> Q\n  end\n  W -.->|notify| UI\n  Login --> UI\n  Svc ==> Report>Report]\n", &[]),
        ("flowchart-cycles", "graph TD\n  A[Plan] --> B[Build] --> C[Test] --> D{Pass?}\n  D -->|no| B\n  D -->|yes| E[Release]\n  E --> F[Monitor]\n  F -->|incident| A\n  F --> G[Retire]\n  B --> H[Docs]\n  H --> E\n  C --> H\n", &[]),
    ];
    let more = mermaid::structure_examples::STRUCTURE.iter(); // mm-structure
                                                              // mm-charts: the slice's examples too.
    let more = more.chain(mermaid::charts_examples::REVIEW.iter());
    let more = more.chain(mermaid::polish_examples::POLISH.iter()); // mm-polish
    let more = more.chain(mermaid::flows_examples::FLOWS.iter()); // mm-flows
    let more = more.chain(mermaid::flows_examples::FLOWS_EXTRA.iter()); // mm-flows
    for (name, source, _) in ALL.iter().chain(EXTRA.iter()).chain(more) {
        if only
            .as_deref()
            .is_some_and(|o| !o.split(',').any(|x| x == *name))
        {
            continue;
        }
        for dark in [false, true] {
            let note = format!("# {name}\n\n```mermaid\n{source}```\n");
            let mut s = Shell::open(
                notebook(&[("Welcome.md", &note)]),
                Vec2::new(1180.0, 900.0),
                2.0,
            );
            if dark {
                s.ctx.set_theme(egui::Theme::Dark);
            }
            s.app.mode = Mode::Read;
            s.settle();
            s.shoot(&out.join(format!(
                "{name}-{}.png",
                if dark { "dark" } else { "light" }
            )));
        }
    }
    // fin2: a folded subgraph opened with a click.
    if only
        .as_deref()
        .is_none_or(|o| o.split(',').any(|x| x == "fin2-folded-open"))
    {
        for dark in [false, true] {
            let note = format!(
                "# Folded\n\n```mermaid\n{}```\n",
                mermaid::polish_examples::FIN_FOLDED
            );
            let mut s = Shell::open(
                notebook(&[("Welcome.md", &note)]),
                Vec2::new(1180.0, 900.0),
                2.0,
            );
            if dark {
                s.ctx.set_theme(egui::Theme::Dark);
            }
            s.app.mode = Mode::Read;
            s.settle();
            let update = s.output.platform_output.accesskit_update.as_ref();
            let card = update.and_then(|u| {
                u.nodes
                    .iter()
                    .find(|(_, n)| n.label().is_some_and(|l| l.starts_with("Show 3 nodes")))
                    .and_then(|(_, n)| n.bounds())
            });
            if let Some(b) = card {
                let at = egui::pos2(((b.x0 + b.x1) / 2.0) as f32, ((b.y0 + b.y1) / 2.0) as f32);
                s.frame(vec![egui::Event::PointerMoved(at)]);
                for pressed in [true, false] {
                    s.frame(vec![egui::Event::PointerButton {
                        pos: at,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    }]);
                }
                s.frame(vec![egui::Event::PointerGone]);
                s.settle();
            }
            s.shoot(&out.join(format!(
                "fin2-folded-open-{}.png",
                if dark { "dark" } else { "light" }
            )));
        }
    }
    // Live Preview, and an error card.
    let note = format!(
        "# Live Preview\n\nThe caret is here.\n\n```mermaid\n{}```\n\n```mermaid\ngantt\n  dateFormat YYYY-MM-DD\n  Task : 2024-02-31, 3d\n```\n",
        mermaid::examples::FLOW
    );
    let mut s = Shell::open(
        notebook(&[("Welcome.md", &note)]),
        Vec2::new(1180.0, 900.0),
        2.0,
    );
    s.app.mode = Mode::Write;
    s.settle();
    s.shoot(&out.join("live-preview-light.png"));
}

#[path = "desktop_mermaid_structure_ui_tests.rs"]
mod structure_ui; // mm-structure
