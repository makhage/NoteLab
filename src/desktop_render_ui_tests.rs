//! The render slice through the app's real frames: coloured code, task
//! boxes, comments, callouts, diagrams, `<details>`, GIF pictures, the
//! inline title, status counts, the breadcrumb and the ⋯ menu.
use super::*;

fn work() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(".test-work")
}
fn notebook(files: &[(&str, &[u8])]) -> tempfile::TempDir {
    let dir = tempfile::tempdir_in(work()).unwrap();
    for (path, bytes) in files {
        let path = dir.path().join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, bytes).unwrap();
    }
    dir
}
fn open(files: &[(&str, &[u8])]) -> (Shell, PathBuf) {
    let dir = notebook(files);
    let root = dir.path().to_path_buf();
    let mut s = Shell::open(dir, Vec2::new(1280.0, 850.0), 1.0);
    s.app.mode = Mode::Read;
    s.settle();
    (s, root)
}
fn showing(s: &Shell, text: &str) -> bool {
    s.texts().iter().any(|(t, _)| t == text)
}
fn showing_part(s: &Shell, part: &str) -> bool {
    s.texts().iter().any(|(t, _)| t.contains(part))
}
fn has_node(s: &Shell, name: &str) -> bool {
    s.output
        .platform_output
        .accesskit_update
        .as_ref()
        .is_some_and(|u| u.nodes.iter().any(|(_, n)| n.label() == Some(name)))
}
/// Every text galley drawn this frame.
fn galleys(s: &Shell) -> Vec<Arc<egui::Galley>> {
    fn visit(shape: &egui::Shape, out: &mut Vec<Arc<egui::Galley>>) {
        match shape {
            egui::Shape::Text(t) => out.push(t.galley.clone()),
            egui::Shape::Vec(v) => v.iter().for_each(|s| visit(s, out)),
            _ => {}
        }
    }
    let mut out = Vec::new();
    for c in &s.output.shapes {
        visit(&c.shape, &mut out);
    }
    out
}
/// Bounds of every accessible node with this label, top to bottom.
fn nodes_named(s: &Shell, name: &str) -> Vec<egui::Rect> {
    let mut out: Vec<egui::Rect> = s
        .output
        .platform_output
        .accesskit_update
        .as_ref()
        .unwrap()
        .nodes
        .iter()
        .filter(|(_, n)| n.label() == Some(name))
        .filter_map(|(_, n)| n.bounds())
        .map(|b| {
            egui::Rect::from_min_max(
                egui::pos2(b.x0 as f32, b.y0 as f32),
                egui::pos2(b.x1 as f32, b.y1 as f32),
            )
        })
        .collect();
    out.sort_by(|a, b| a.top().total_cmp(&b.top()));
    out
}
fn tap(s: &mut Shell, at: egui::Pos2) {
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
fn id_of(s: &Shell, path: &str) -> String {
    s.app
        .snapshot
        .as_ref()
        .unwrap()
        .notes
        .iter()
        .find(|n| n.path == path)
        .unwrap()
        .id
        .clone()
}

#[test]
fn a_rust_code_block_shows_several_coloured_runs() {
    let note = "# Welcome\n\n```rust\nfn main() {\n    let greeting = \"hello\"; // say it\n    println!(\"{greeting}\");\n}\n```\n";
    let (s, _root) = open(&[("Welcome.md", note.as_bytes())]);
    let code = galleys(&s)
        .into_iter()
        .find(|g| g.job.text.contains("fn main()"))
        .expect("the code block is drawn");
    let colours: std::collections::HashSet<Color32> =
        code.job.sections.iter().map(|s| s.format.color).collect();
    assert!(colours.len() >= 4, "{colours:?}");
    let keyword = super::super::syntax::color(super::super::syntax::Kind::Keyword);
    let string = super::super::syntax::color(super::super::syntax::Kind::String);
    let run = |colour: Color32| -> Vec<&str> {
        code.job
            .sections
            .iter()
            .filter(|s| s.format.color == colour)
            .map(|s| &code.job.text[s.byte_range.clone()])
            .collect()
    };
    assert!(run(keyword).contains(&"fn"), "{:?}", run(keyword));
    assert!(run(string).contains(&"\"hello\""));
}

#[test]
fn a_read_view_task_box_writes_the_note_and_command_z_undoes_it() {
    let note = "# Welcome\n\n- [ ] Buy milk\n- [x] Call home\n\n![[Chores]]\n";
    let chores = "# Chores\n\n- [ ] Sweep\n";
    let (mut s, root) = open(&[
        ("Welcome.md", note.as_bytes()),
        ("Chores.md", chores.as_bytes()),
    ]);
    let id = id_of(&s, "Welcome.md");
    // The first open task is this note's (the embed's comes after it).
    let boxes = nodes_named(&s, "Incomplete task");
    assert_eq!(boxes.len(), 2, "{boxes:?}");
    tap(&mut s, boxes[0].center());
    s.settle();
    assert!(
        s.app.buffers[&id].text.contains("- [x] Buy milk"),
        "{}",
        s.app.buffers[&id].text
    );
    s.frame(vec![key(egui::Key::S, true)]);
    s.wait_idle();
    assert!(fs::read_to_string(root.join("Welcome.md"))
        .unwrap()
        .contains("- [x] Buy milk"));
    // ⌘Z in the Read view undoes it, as one step.
    s.frame(vec![key(egui::Key::Z, true)]);
    s.settle();
    assert_eq!(s.app.buffers[&id].text, note);
    s.frame(vec![key(egui::Key::S, true)]);
    s.wait_idle();
    assert_eq!(fs::read_to_string(root.join("Welcome.md")).unwrap(), note);
    // A task in an embedded note (not open) is saved to that note.
    let boxes = nodes_named(&s, "Incomplete task");
    tap(&mut s, boxes[boxes.len() - 1].center());
    s.wait_idle();
    assert_eq!(
        fs::read_to_string(root.join("Chores.md")).unwrap(),
        "# Chores\n\n- [x] Sweep\n"
    );
    assert_eq!(fs::read_to_string(root.join("Welcome.md")).unwrap(), note);
}

#[test]
fn comments_are_hidden_from_the_read_view() {
    let note = "# Welcome\n\nVisible %%hidden words%% text.\n\n%%\nblock secret\n%%\n\nAfter.\n";
    let (s, _root) = open(&[("Welcome.md", note.as_bytes())]);
    assert!(showing_part(&s, "Visible") && showing(&s, "After."));
    for g in galleys(&s) {
        assert!(
            !g.job.text.contains("hidden") && !g.job.text.contains("secret"),
            "{:?}",
            g.job.text
        );
    }
}

#[test]
fn a_folded_callout_opens_on_click() {
    let note = "# Welcome\n\n> [!note]- Folded title\n> Inside text.\n\n> [!tip]+ Open title\n> Shown text.\n";
    let (mut s, _root) = open(&[("Welcome.md", note.as_bytes())]);
    assert!(!showing(&s, "Inside text."));
    assert!(showing(&s, "Shown text."));
    s.click("Folded title");
    assert!(showing(&s, "Inside text."));
    s.click("Open title");
    assert!(!showing(&s, "Shown text."));
}

#[test]
fn a_mermaid_flowchart_draws_its_nodes() {
    let note = "# Welcome\n\n```mermaid\ngraph TD\n  A[Start here] --> B{Ready?}\n  B -->|yes| C((Finish))\n```\n\n```mermaid\nfutureDiagram-beta\n  a b c\n```\n"; // mm-structure: block is drawn now
    let (s, _root) = open(&[("Welcome.md", note.as_bytes())]);
    let diagram = s.node("Flowchart with 3 nodes and 2 connections");
    for label in ["Start here", "Ready?", "Finish", "yes"] {
        let at = s.text(label);
        assert!(
            diagram.expand(2.0).contains_rect(at),
            "{label} {at:?} in {diagram:?}"
        );
    }
    // Node shapes are drawn inside the diagram.
    let shapes = shapes_in(&s.output, diagram);
    assert!(shapes.iter().any(|sh| matches!(sh, egui::Shape::Rect(_))));
    assert!(shapes
        .iter()
        .any(|sh| matches!(sh, egui::Shape::Circle(_) | egui::Shape::Ellipse(_))));
    assert!(shapes.iter().any(|sh| matches!(sh, egui::Shape::Path(_))));
    // Another type shows its source and says why.
    assert!(showing_part(
        &s,
        "Diagram type not supported yet (futureDiagram-beta)" // mm-structure
    ));
}

#[test]
fn details_open_and_close() {
    let note = "# Welcome\n\n<details><summary>More</summary>Hidden body</details>\n\n<details open><summary>Already open</summary>Seen body</details>\n";
    let (mut s, _root) = open(&[("Welcome.md", note.as_bytes())]);
    assert!(!showing(&s, "Hidden body"));
    assert!(showing(&s, "Seen body"));
    s.click("More");
    assert!(showing(&s, "Hidden body"));
    s.click("More");
    assert!(!showing(&s, "Hidden body"));
}

/// An 8×8 GIF from a standard LZW encoder.
const DOT_GIF: [u8; 58] = [
    71, 73, 70, 56, 57, 97, 8, 0, 8, 0, 129, 0, 0, 0, 0, 0, 255, 255, 255, 255, 0, 0, 0, 0, 255,
    44, 0, 0, 0, 0, 8, 0, 8, 0, 0, 2, 19, 4, 18, 34, 51, 134, 202, 222, 106, 39, 77, 3, 169, 100,
    46, 240, 154, 117, 74, 1, 0, 59,
];

#[test]
fn a_gif_picture_is_drawn() {
    let (mut s, _root) = open(&[
        ("Welcome.md", b"# Welcome\n\n![[dot.gif|40]]\n"),
        ("dot.gif", &DOT_GIF),
    ]);
    let pictures = |s: &Shell| -> Vec<egui::Rect> {
        fn visit(shape: &egui::Shape, out: &mut Vec<egui::Rect>) {
            match shape {
                egui::Shape::Mesh(m) if m.texture_id != egui::TextureId::default() => {
                    out.push(m.calc_bounds())
                }
                egui::Shape::Vec(v) => v.iter().for_each(|s| visit(s, out)),
                _ => {}
            }
        }
        let mut out = vec![];
        for c in &s.output.shapes {
            visit(&c.shape, &mut out);
        }
        out
    };
    let start = std::time::Instant::now();
    while pictures(&s).is_empty() {
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "the GIF is drawn"
        );
        std::thread::sleep(Duration::from_millis(15));
        s.frame(vec![]);
    }
    // `|40` sets the width; the shape is kept.
    assert!(
        pictures(&s)
            .iter()
            .any(|r| (r.size() - Vec2::new(40.0, 40.0)).length() < 0.5),
        "{:?}",
        pictures(&s)
    );
    assert!(s
        .raster
        .textures
        .values()
        .any(|(w, h, px)| (*w, *h) == (8, 8) && px[2] == Color32::WHITE));
}

#[test]
fn the_inline_title_renames_the_note() {
    let (mut s, root) = open(&[
        ("Welcome.md", b"# Welcome\n\nText.\n"),
        ("Other.md", b"# Other\n\nSee [the start](Welcome.md).\n"),
    ]);
    let id = id_of(&s, "Welcome.md");
    s.click("Note title");
    s.frame(vec![key(egui::Key::A, true)]);
    s.frame(vec![egui::Event::Text("Greetings".into())]);
    s.frame(vec![key(egui::Key::Enter, false)]);
    s.wait_idle();
    s.wait_idle();
    assert!(root.join("Greetings.md").is_file());
    assert!(!root.join("Welcome.md").exists());
    assert_eq!(s.app.buffers[&id].path, "Greetings.md");
    assert_eq!(
        fs::read_to_string(root.join("Other.md")).unwrap(),
        "# Other\n\nSee [the start](Greetings.md).\n"
    );
    // A name with a slash is refused, and nothing moves.
    s.click("Note title");
    s.frame(vec![key(egui::Key::A, true)]);
    s.frame(vec![egui::Event::Text("a/b".into())]);
    s.frame(vec![key(egui::Key::Enter, false)]);
    s.wait_idle();
    assert!(root.join("Greetings.md").is_file());
    assert!(s
        .app
        .notice
        .clone()
        .unwrap_or_default()
        .contains("can't contain"));
    // Escape puts the name back without renaming.
    s.click("Note title");
    s.frame(vec![key(egui::Key::A, true)]);
    s.frame(vec![egui::Event::Text("Abandoned".into())]);
    s.frame(vec![key(egui::Key::Escape, false)]);
    s.wait_idle();
    assert!(root.join("Greetings.md").is_file() && !root.join("Abandoned.md").exists());
    // The setting turns it off: the old title label returns.
    s.app.notebook_settings.settings.editor.inline_title = false;
    s.settle();
    assert!(!has_node(&s, "Note title"));
}

#[test]
fn the_status_bar_counts_words_characters_and_the_selection() {
    let text = "---\nstatus: draft\n---\n# Welcome\n\nOne two three four.\n";
    let (mut s, _root) = open(&[
        ("Welcome.md", text.as_bytes()),
        ("Other.md", b"# Other\n\n[[Welcome]]\n"),
    ]);
    let words = text.split_whitespace().count();
    let chars = text.chars().count();
    assert!(showing(&s, &format!("{words} words")), "{:?}", s.texts());
    assert!(showing(&s, &format!("{chars} characters")));
    assert!(showing(&s, "1 backlink"));
    assert!(showing(&s, "1 property"));
    // Select everything in the Write view: the counts are the selection's.
    s.app.mode = Mode::Write;
    s.settle();
    s.click("Note text");
    s.frame(vec![key(egui::Key::A, true)]);
    s.settle();
    assert!(
        showing(&s, &format!("{words} words · {chars} characters selected")),
        "{:?}",
        s.texts()
    );
}

#[test]
fn the_breadcrumb_reveals_a_folder_and_the_menu_holds_note_commands() {
    let (mut s, root) = open(&[
        ("Welcome.md", b"# Welcome\n"),
        ("Projects/Plan.md", b"# Plan\n\nSteps.\n"),
        ("Projects/Other.md", b"# Other\n"),
    ]);
    s.select("Projects/Plan.md");
    s.app.collapse_folders(&s.ctx);
    s.settle();
    let in_sidebar = |s: &Shell| {
        s.texts()
            .iter()
            .any(|(t, r)| t == "Other" && r.left() < 300.0)
    };
    assert!(!in_sidebar(&s));
    s.click("Reveal folder Projects");
    assert!(in_sidebar(&s), "{:?}", s.texts());
    // ⋯ holds the note's commands.
    s.click("More note actions");
    assert!(showing(&s, "Copy path") && showing(&s, "Reveal in Finder"));
    let at = s.text("Copy path").center();
    tap(&mut s, at);
    s.settle();
    assert_eq!(s.app.notice.as_deref(), Some("Copied Projects/Plan.md."));
    assert!(root.join("Projects/Plan.md").is_file());
}

/// Every text drawn this frame with the part of it its clip lets show.
fn drawn(s: &Shell) -> Vec<(String, egui::Rect)> {
    fn visit(shape: &egui::Shape, clip: egui::Rect, out: &mut Vec<(String, egui::Rect)>) {
        match shape {
            egui::Shape::Text(t) => {
                let shows = t
                    .galley
                    .mesh_bounds
                    .translate(t.pos.to_vec2())
                    .intersect(clip);
                if shows.is_positive() {
                    out.push((t.galley.job.text.clone(), shows));
                }
            }
            egui::Shape::Vec(v) => v.iter().for_each(|s| visit(s, clip, out)),
            _ => {}
        }
    }
    let mut out = Vec::new();
    for c in &s.output.shapes {
        visit(&c.shape, c.clip_rect, &mut out);
    }
    out
}

/// The document bar's folder buttons: (folder, bounds).
fn crumbs(s: &Shell) -> Vec<(String, egui::Rect)> {
    s.output
        .platform_output
        .accesskit_update
        .as_ref()
        .unwrap()
        .nodes
        .iter()
        .filter_map(|(_, n)| {
            let full = n.label()?.strip_prefix("Reveal folder ")?.to_owned();
            let b = n.bounds()?;
            Some((
                full,
                egui::Rect::from_min_max(
                    egui::pos2(b.x0 as f32, b.y0 as f32),
                    egui::pos2(b.x1 as f32, b.y1 as f32),
                ),
            ))
        })
        .collect()
}

#[test]
fn a_long_path_never_draws_over_the_view_switch_or_the_note_actions() {
    // The user's screenshot: this path ran under Write, Read, Graph, Pin
    // and History in the document bar.
    let deep = "PROFESSIONAL EXAM/EAK TOPICS/WATER BOUNDARIES/\
                Case Laws (Water Boundaries, OTHERS)/Tiny (Township) v. Battaglia, 2013.md";
    let (mut s, _root) = open(&[
        ("Welcome.md", b"# Welcome\n"),
        (deep, b"# Tiny (Township) v. Battaglia, 2013\n\n#Intent\n"),
    ]);
    s.select(deep);
    // The bar sits under the 40pt toolbar, above the writing.
    let in_bar = |r: &egui::Rect| r.center().y > 40.0 && r.center().y < 100.0;
    let labels = [
        "Write",
        "Read",
        "Graph",
        "Pin",
        "Pinned",
        "History…",
        "Save",
        "•••",
    ];
    let mut folded = false;
    for (width, mode) in [
        (1280.0, Mode::Read),
        (1100.0, Mode::Write),
        (980.0, Mode::Read),
        (860.0, Mode::Map),
        (760.0, Mode::Read),
    ] {
        s.size = Vec2::new(width, 850.0);
        s.app.mode = mode;
        s.settle();
        let controls: Vec<(&str, egui::Rect)> = [
            "Write",
            "Read",
            "Graph",
            "Pin",
            "History…",
            "Save",
            "More note actions",
        ]
        .into_iter()
        .filter_map(|n| nodes_named(&s, n).into_iter().find(in_bar).map(|r| (n, r)))
        .collect();
        assert!(controls.len() >= 4, "{width}: {controls:?}");
        let first = controls
            .iter()
            .map(|(_, r)| r.left())
            .fold(f32::MAX, f32::min);
        // Nothing but a control's own label shows on top of it.
        for (text, shows) in drawn(&s) {
            if labels.contains(&text.as_str()) {
                continue;
            }
            for (name, control) in &controls {
                assert!(
                    !shows.intersects(control.shrink(1.0)),
                    "{width} {mode:?}: {text:?} at {shows:?} draws over {name} at {control:?}"
                );
            }
        }
        // Each folder button is a folder of this path, left of the controls.
        let shown: Vec<_> = crumbs(&s).into_iter().filter(|(_, r)| in_bar(r)).collect();
        for (full, r) in &shown {
            assert!(deep.starts_with(&format!("{full}/")), "{full:?}");
            assert!(
                r.right() <= first + 0.5,
                "{width}: {full:?} at {r:?}, controls from {first}"
            );
        }
        folded |= drawn(&s)
            .iter()
            .any(|(t, r)| t == "…" && in_bar(r) && r.right() <= first);
        if width == 1280.0 {
            // A wide window still names the folder holding the note.
            let parent = deep.rsplit_once('/').unwrap().0;
            assert!(shown.iter().any(|(f, _)| f == parent), "{shown:?}");
        }
    }
    assert!(folded, "a narrow window folds the outer folders into …");
    // The outermost folder button ("…" when folded) still reveals its folder.
    s.app.collapse_folders(&s.ctx);
    s.settle();
    let outer = crumbs(&s)
        .into_iter()
        .filter(|(_, r)| in_bar(r))
        .map(|(f, _)| f)
        .min_by_key(|f| f.len())
        .unwrap();
    // The next row inside it: a folder, or (all folded) the note's title.
    let inside = deep[outer.len() + 1..].split('/').next().unwrap();
    let inside = inside.strip_suffix(".md").unwrap_or(inside).to_owned();
    let in_sidebar = |s: &Shell| {
        s.texts()
            .iter()
            // The sidebar column, not the note's own title.
            .any(|(t, r)| *t == inside && !in_bar(r) && r.right() <= 220.0)
    };
    assert!(!in_sidebar(&s), "{inside:?} starts hidden");
    s.click(&format!("Reveal folder {outer}"));
    assert!(in_sidebar(&s), "{outer:?} {:?}", s.texts());
}

#[test]
fn footnotes_list_and_properties_follow_their_setting() {
    let note = "---\nstatus: draft\n---\n# Welcome\n\nA claim^[an inline note] and[^r].\n\n[^r]: A regular note.\n";
    let (mut s, _root) = open(&[("Welcome.md", note.as_bytes())]);
    assert!(showing_part(&s, "A claim[2] and[r]."), "{:?}", s.texts());
    // Show footnotes lists both; a click goes to one in Read view.
    s.app
        .run_render(&s.ctx.clone(), super::super::render::RenderAct::Footnotes);
    s.settle();
    assert!(has_node(&s, "Footnote r") && has_node(&s, "Footnote 2"));
    s.click("Footnote 2");
    assert_eq!(s.app.mode, Mode::Read);
    // Properties in document: hidden, then as source.
    assert!(showing(&s, "Properties"));
    s.app
        .notebook_settings
        .settings
        .editor
        .properties_in_document = "hidden".into();
    s.settle();
    assert!(!showing(&s, "Properties"));
    s.app
        .notebook_settings
        .settings
        .editor
        .properties_in_document = "source".into();
    s.settle();
    assert!(galleys(&s)
        .iter()
        .any(|g| g.job.text.contains("status: draft")));
}

#[test]
fn sound_pdf_svg_and_canvas_embeds_show_what_they_are() {
    let mut wav = b"RIFF".to_vec();
    let data = 8000u32 * 2;
    wav.extend_from_slice(&(36 + data).to_le_bytes());
    wav.extend_from_slice(b"WAVEfmt ");
    for v in [16u32] {
        wav.extend_from_slice(&v.to_le_bytes());
    }
    for v in [1u16, 1] {
        wav.extend_from_slice(&v.to_le_bytes());
    }
    for v in [8000u32, 8000] {
        wav.extend_from_slice(&v.to_le_bytes());
    }
    for v in [1u16, 8] {
        wav.extend_from_slice(&v.to_le_bytes());
    }
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&data.to_le_bytes());
    wav.resize(wav.len() + data as usize, 128);
    let pdf =
        b"%PDF-1.4\n1 0 obj << /Type /Pages /Kids [2 0 R 3 0 R 4 0 R] /Count 3 >> endobj\n%%EOF\n";
    let svg = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 10" width="80"><rect width="20" height="10" fill="#36c"/><circle cx="10" cy="5" r="3" fill="white"/></svg>"##;
    let board = br#"{"nodes":[{"id":"a","type":"text","x":0,"y":0,"width":200,"height":80,"text":"First idea"},{"id":"b","type":"text","x":300,"y":0,"width":200,"height":80,"text":"Second"}],"edges":[{"id":"e","fromNode":"a","toNode":"b"}]}"#;
    let note = "# Welcome\n\n![[talk.wav]]\n\n![[paper.pdf#page=2]]\n\n![[logo.svg]]\n\n![[Board.canvas]]\n";
    let (mut s, _root) = open(&[
        ("Welcome.md", note.as_bytes()),
        ("talk.wav", &wav),
        ("paper.pdf", pdf),
        ("logo.svg", svg),
        ("Board.canvas", board),
    ]);
    let start = std::time::Instant::now();
    while !(showing(&s, "Sound · WAV · 0:02") && showing(&s, "PDF · page 2 of 3")) {
        assert!(start.elapsed() < Duration::from_secs(10), "{:?}", s.texts());
        std::thread::sleep(Duration::from_millis(15));
        s.frame(vec![]);
    }
    assert!(has_node(&s, "Open talk.wav") && has_node(&s, "Open paper.pdf"));
    // The SVG is drawn as shapes at its own width.
    // (Connections lists the embed by name too: the picture is the large one.)
    let logo = *nodes_named(&s, "logo.svg")
        .iter()
        .find(|r| (r.size() - Vec2::new(80.0, 40.0)).length() < 0.5)
        .expect("the SVG at its own size");
    assert!(shapes_in(&s.output, logo)
        .iter()
        .any(|sh| matches!(sh, egui::Shape::Mesh(m) if m.texture_id == egui::TextureId::default() && !m.indices.is_empty())));
    // The canvas shows its cards, small and read-only.
    assert!(showing(&s, "Canvas · 2 cards · 1 connections"));
    let preview = s.node("Canvas preview of Board.canvas");
    assert!(preview.expand(1.0).contains_rect(s.text("First idea")));
}
