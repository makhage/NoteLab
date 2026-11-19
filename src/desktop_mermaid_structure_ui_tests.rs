//! mm-structure slice, through the app's real frames: C4, architecture,
//! block and packet diagrams painted in the Read view and in Live Preview,
//! their mistakes shown with the line, HTML export with an SVG per
//! diagram, and opt-in review shots sized to each diagram.
use super::*;
use mermaid::structure_examples::STRUCTURE;

fn structure_note() -> String {
    let mut note = String::from("# Structure\n\nC4, architecture, block and packet diagrams.\n\n");
    for (name, source, _) in STRUCTURE {
        note.push_str(&format!("## {name}\n\n```mermaid\n{source}```\n\n"));
    }
    note
}

#[test]
fn every_structure_type_paints_in_the_read_view() {
    let note = structure_note();
    let mut s = Shell::open(
        notebook(&[("Welcome.md", &note)]),
        Vec2::new(1280.0, 1400.0),
        1.0,
    );
    s.app.mode = Mode::Read;
    s.settle();
    for (name, source, labels) in STRUCTURE {
        let label = summary(source);
        assert!(!label.is_empty() && label != "Diagram", "{name}");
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
fn structure_diagrams_paint_in_live_preview_until_the_caret_enters_them() {
    let picks = [
        mermaid::structure_examples::C4_CONTEXT,
        mermaid::structure_examples::ARCHITECTURE,
        mermaid::structure_examples::BLOCK,
        mermaid::structure_examples::PACKET,
    ];
    let mut note = String::from("# Welcome\n\nIntro line.\n\n");
    for p in picks {
        note.push_str(&format!("```mermaid\n{p}```\n\n"));
    }
    note.push_str("After.\n");
    let mut s = Shell::open(
        notebook(&[("Welcome.md", &note)]),
        Vec2::new(1280.0, 4200.0),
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
    put_caret(&mut s, 2);
    for p in picks {
        let rect = find(&s, &summary(p)).unwrap_or_else(|| panic!("{} is not drawn", summary(p)));
        let (marks, _) = painted(&s, rect);
        assert!(marks >= 8, "{marks} shapes in {rect:?} for {}", summary(p));
    }
    // The caret in the block diagram's fence: its source shows, the others
    // stay drawn.
    let inside = note[..note.find("sensors[").unwrap()].chars().count();
    put_caret(&mut s, inside);
    assert!(
        find(&s, &summary(picks[2])).is_none(),
        "the source is shown"
    );
    for p in [picks[0], picks[1], picks[3]] {
        assert!(find(&s, &summary(p)).is_some(), "{}", summary(p));
    }
    assert!(s
        .texts()
        .into_iter()
        .any(|(t, _)| t.contains("arrow1<[\"readings\"]>(right)")));
    put_caret(&mut s, 2);
    assert!(find(&s, &summary(picks[2])).is_some());
}

#[test]
fn structure_mistakes_show_the_source_and_the_line() {
    let note = "# Welcome\n\n```mermaid\nC4Context\n  Person(a, \"A\")\n  Rel(a, nowhere, \"Uses\")\n```\n\n```mermaid\narchitecture-beta\n  service a(server)[A]\n  a:R --> L:b\n```\n\n```mermaid\nblock-beta\n  columns 2\n  a[\"never closed\n```\n\n```mermaid\npacket-beta\n  0-7: \"A\"\n  10-15: \"B\"\n```\n";
    let mut s = Shell::open(
        notebook(&[("Welcome.md", note)]),
        Vec2::new(1280.0, 1400.0),
        1.0,
    );
    s.app.mode = Mode::Read;
    s.settle();
    let texts: Vec<String> = s.texts().into_iter().map(|(t, _)| t).collect();
    for want in [
        "Line 3: `nowhere` is not an element or boundary",
        "Line 3: `b` is not a service declared before this line",
        "Line 3: `[` after `a` is never closed",
        "Line 3: this field starts at bit 10",
    ] {
        assert!(
            texts.iter().any(|t| t.starts_with(want)),
            "{want}: {texts:?}"
        );
    }
    assert!(texts
        .iter()
        .any(|t| t.contains("Rel(a, nowhere, \"Uses\")")));
}

#[test]
fn html_export_has_an_svg_per_structure_diagram() {
    let mut note = structure_note();
    note.push_str("```mermaid\npacket\n  0-3: \"A\"\n  9: \"gap\"\n```\n");
    let mut s = Shell::open(
        notebook(&[("Welcome.md", &note)]),
        Vec2::new(1280.0, 850.0),
        1.0,
    );
    s.settle();
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let out = tempfile::tempdir_in(root.join(".test-work")).unwrap();
    let path = out.path().join("Structure.html");
    let id = s.app.current.clone().unwrap();
    let (title, text) = (
        s.app.buffers[&id].title.clone(),
        s.app.buffers[&id].text.clone(),
    );
    let ctx = s.ctx.clone();
    s.app.write_export(&ctx, &path, &title, &text, false);
    let page = fs::read_to_string(&path).unwrap();
    assert_eq!(
        page.matches("<svg class=\"diagram\"").count(),
        STRUCTURE.len()
    );
    assert_eq!(page.matches("</svg>").count(), STRUCTURE.len());
    for (name, source, labels) in STRUCTURE {
        assert!(
            page.contains(&format!("aria-label=\"{}\"", summary(source))),
            "{name}"
        );
        assert!(
            page.contains(&super::super::mermaid::paint::esc(labels[0])),
            "{name}"
        );
    }
    assert!(page.contains("Line 3: this field starts at bit 9"));
    // Inside the drawings: no scripts, pictures or links.
    for svg in page.split("<svg class=\"diagram\"").skip(1) {
        let svg = &svg[..svg.find("</svg>").unwrap()];
        for bad in ["<script", "<image", "href", "url("] {
            assert!(!svg.contains(bad), "{bad} in {svg}");
        }
    }
    assert!(!page.contains("<script"));
}

/// Review shots of every structure example, light and dark, each window
/// tall enough for its whole diagram, written to `NOTE_LAB_SHOTS`
/// (filtered by `NOTE_LAB_SHOTS_ONLY`).
#[test]
#[ignore = "writes review screenshots; set NOTE_LAB_SHOTS to an output folder"]
fn structure_review_shots() {
    let Some(out) = std::env::var_os("NOTE_LAB_SHOTS").map(PathBuf::from) else {
        return;
    };
    fs::create_dir_all(&out).unwrap();
    let only = std::env::var("NOTE_LAB_SHOTS_ONLY").ok();
    for (name, source, _) in STRUCTURE {
        if only
            .as_deref()
            .is_some_and(|o| !o.split(',').any(|x| x == name))
        {
            continue;
        }
        let (_, placed) = mermaid::prepare(source, &mermaid::estimate);
        let size = placed.map_or(Vec2::new(600.0, 400.0), |p| p.size);
        // The Read view's column is about 760 points wide at this size.
        let scale = (760.0 / size.x.max(1.0)).min(1.0);
        let height = (size.y * scale + 330.0).clamp(700.0, 2400.0);
        for dark in [false, true] {
            let note = format!("# {name}\n\n```mermaid\n{source}```\n");
            let mut s = Shell::open(
                notebook(&[("Welcome.md", &note)]),
                Vec2::new(1180.0, height),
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
    // Live Preview with one diagram of each kind.
    let note = format!(
        "# Live Preview\n\nThe caret is here.\n\n```mermaid\n{}```\n\n```mermaid\n{}```\n",
        mermaid::structure_examples::BLOCK,
        mermaid::structure_examples::PACKET
    );
    let mut s = Shell::open(
        notebook(&[("Welcome.md", &note)]),
        Vec2::new(1180.0, 1300.0),
        2.0,
    );
    s.app.mode = Mode::Write;
    s.settle();
    s.shoot(&out.join("structure-live-preview-light.png"));
}
