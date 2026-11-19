//! Bases and canvas depth through the app's real frames (depth slice):
//! filters, formulas, cards, grouping, summaries and `.base` files in the
//! properties table; side handles, colours, rubber-band selection, groups
//! and dropped pictures on a canvas.
use super::*;
use crate::bases::{Filter, Join, Op, Rule};
use crate::desktop::{canvas_view, table};
use std::collections::BTreeSet;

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
fn png(w: u32, h: u32, color: [u8; 4]) -> Vec<u8> {
    let mut raw = Vec::new();
    for _ in 0..h {
        raw.push(0);
        for _ in 0..w {
            raw.extend(color);
        }
    }
    png_bytes(w, h, &raw)
}
/// Textured shapes drawn this frame other than text: the pictures.
fn pictures(s: &Shell) -> Vec<egui::Rect> {
    fn visit(shape: &egui::Shape, out: &mut Vec<egui::Rect>) {
        match shape {
            egui::Shape::Mesh(mesh) if mesh.texture_id != egui::TextureId::default() => {
                out.push(mesh.calc_bounds());
            }
            egui::Shape::Vec(shapes) => shapes.iter().for_each(|s| visit(s, out)),
            _ => {}
        }
    }
    let mut out = vec![];
    for clipped in &s.output.shapes {
        visit(&clipped.shape, &mut out);
    }
    out
}
fn until(s: &mut Shell, what: &str, done: impl Fn(&Shell) -> bool) {
    let start = std::time::Instant::now();
    while !done(s) {
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "timed out waiting for {what}"
        );
        std::thread::sleep(Duration::from_millis(15));
        s.frame(vec![]);
    }
}
fn has(s: &Shell, name: &str) -> bool {
    s.output
        .platform_output
        .accesskit_update
        .as_ref()
        .is_some_and(|u| u.nodes.iter().any(|(_, n)| n.label() == Some(name)))
}
fn showing(s: &Shell, text: &str) -> bool {
    s.texts().iter().any(|(t, _)| t == text)
}
fn run(s: &mut Shell, query: &str) {
    s.frame(vec![key(egui::Key::P, true)]);
    s.settle();
    s.frame(vec![egui::Event::Text(query.into())]);
    s.frame(vec![key(egui::Key::Enter, false)]);
    s.settle();
}
fn button(
    at: egui::Pos2,
    button: egui::PointerButton,
    pressed: bool,
    held: egui::Modifiers,
) -> egui::Event {
    egui::Event::PointerButton {
        pos: at,
        button,
        pressed,
        modifiers: held,
    }
}
fn tap(s: &mut Shell, at: egui::Pos2) {
    s.frame(vec![egui::Event::PointerMoved(at)]);
    for pressed in [true, false] {
        s.frame(vec![button(
            at,
            egui::PointerButton::Primary,
            pressed,
            s.held,
        )]);
    }
    s.settle();
}
fn right_click(s: &mut Shell, at: egui::Pos2) {
    s.frame(vec![egui::Event::PointerMoved(at)]);
    for pressed in [true, false] {
        s.frame(vec![button(
            at,
            egui::PointerButton::Secondary,
            pressed,
            s.held,
        )]);
    }
    s.settle();
}
/// Press at `from`, move to `to` in steps, let go.
fn drag(s: &mut Shell, from: egui::Pos2, to: egui::Pos2) {
    s.frame(vec![egui::Event::PointerMoved(from)]);
    s.frame(vec![button(
        from,
        egui::PointerButton::Primary,
        true,
        s.held,
    )]);
    for step in 1..=6 {
        let p = from + (to - from) * (step as f32 / 6.0);
        s.frame(vec![egui::Event::PointerMoved(p)]);
    }
    s.frame(vec![button(
        to,
        egui::PointerButton::Primary,
        false,
        s.held,
    )]);
    s.settle();
}

const NOTES: [(&str, &str); 4] = [
    ("Welcome.md", "---\nstatus: draft\n---\n# Welcome\n"),
    (
        "Alpha.md",
        "---\nstatus: open\nprice: 10\nqty: 2\n---\n# Alpha\n",
    ),
    (
        "Beta.md",
        "---\nstatus: done\nprice: 4\nqty: 6\n---\n# Beta\n",
    ),
    (
        "Gamma.md",
        "---\nstatus: open\nprice: 7\nqty: 3\n---\n# Gamma\n\n![[cover.png]]\n",
    ),
];

#[test]
fn a_filter_narrows_rows_formulas_compute_and_cards_show_covers() {
    let cover = png(40, 20, [200, 40, 40, 255]);
    let mut files: Vec<(&str, &[u8])> = NOTES.iter().map(|(p, t)| (*p, t.as_bytes())).collect();
    files.push(("cover.png", &cover));
    let dir = notebook(&files);
    let mut s = Shell::open(dir, Vec2::new(1280.0, 850.0), 1.0);
    run(&mut s, "properties table");
    assert!(showing(&s, "4 of 4 notes"));
    // A condition from the filter editor: `status = open`, typed in place.
    s.click("Filters");
    s.click("Add condition");
    s.frame(vec![egui::Event::Text("open".into())]);
    s.settle();
    assert!(showing(&s, "2 of 4 notes"), "{:?}", s.texts());
    assert_eq!(
        table::view(&s.ctx).rules,
        Filter::Group(
            Join::All,
            vec![Filter::Rule(Rule::Property {
                name: "status".into(),
                op: Op::Eq,
                value: "open".into()
            })]
        )
    );
    assert!(has(&s, "Alpha status") && has(&s, "Gamma status") && !has(&s, "Beta status"));
    // A formula column: computed per row.
    s.click("Formulas");
    s.click("Add formula");
    s.frame(vec![egui::Event::Text("price * qty".into())]);
    s.settle();
    assert!(showing(&s, "20") && showing(&s, "21"), "{:?}", s.texts());
    // A formula that cannot be worked out says so in its cells.
    s.click("Add formula");
    s.frame(vec![egui::Event::Text("price / 0".into())]);
    s.settle();
    assert!(
        s.texts()
            .iter()
            .any(|(t, _)| t.starts_with("Error: Division by zero")),
        "{:?}",
        s.texts()
    );
    // Cards: one per note shown, with the note's first picture as cover.
    s.click("Cards");
    until(&mut s, "a card's cover picture", |s| {
        !pictures(s).is_empty()
    });
    assert!(has(&s, "Card Alpha") && has(&s, "Card Gamma") && !has(&s, "Card Beta"));
    let card = s.node("Card Gamma");
    let picture = pictures(&s)[0];
    assert!(card.contains_rect(picture), "{card:?} {picture:?}");
    assert!(
        picture.width() > card.width() * 0.8,
        "the cover fills the card"
    );
    // Clicking a card opens its note.
    s.click("Card Alpha");
    assert!(!table::is_open(&s.ctx));
    assert_eq!(
        s.app.buffers[s.app.current.as_ref().unwrap()].path,
        "Alpha.md"
    );
}

#[test]
fn groups_show_counts_summaries_add_up_and_a_base_reopens_as_saved() {
    let mut files: Vec<(&str, &[u8])> = NOTES.iter().map(|(p, t)| (*p, t.as_bytes())).collect();
    let shelf = "# Made elsewhere.\nviews:\n  - type: table\n    name: All\n    rowHeight: tall\ncustom:\n  kept: [1, 2]\n";
    let map = "views:\n  - type: map\n    name: Places\n";
    files.push(("Shelf.base", shelf.as_bytes()));
    files.push(("Places.base", map.as_bytes()));
    let dir = notebook(&files);
    let root = dir.path().to_path_buf();
    let mut s = Shell::open(dir, Vec2::new(1280.0, 850.0), 1.0);
    let settle_save = |s: &mut Shell| {
        for _ in 0..12 {
            s.frame(vec![]);
        }
        s.wait_idle();
    };
    run(&mut s, "new base");
    let file = root.join("Untitled base.base");
    assert!(file.is_file() && table::is_open(&s.ctx));
    // Group by status: a header per value, with its count.
    s.click("Group by");
    s.click("Group by status");
    for header in [
        "Group done, 1 note",
        "Group draft, 1 note",
        "Group open, 2 notes",
    ] {
        assert!(has(&s, header), "{header}");
    }
    let done = s.node("Group done, 1 note").top();
    let open = s.node("Group open, 2 notes").top();
    assert!(done < open);
    // Folding a group hides its rows.
    assert!(has(&s, "Alpha status"));
    s.click("Group open, 2 notes");
    assert!(!has(&s, "Alpha status") && has(&s, "Beta status"));
    s.click("Group open, 2 notes");
    assert!(has(&s, "Alpha status"));
    // A column summary.
    s.click("Summary of price");
    s.click("Sum");
    assert!(showing(&s, "Sum 21"), "{:?}", s.texts());
    // Saved shortly after, as YAML another app reads.
    settle_save(&mut s);
    let text = fs::read_to_string(&file).unwrap();
    for part in [
        "groupBy:",
        "property: note.status",
        "direction: ASC",
        "summaries:",
        "note.price: Sum",
    ] {
        assert!(text.contains(part), "{part} missing from\n{text}");
    }
    // Closed and opened again: the same view.
    s.click("Close the table");
    assert!(!table::is_open(&s.ctx));
    run(&mut s, "open base untitled");
    assert!(table::is_open(&s.ctx));
    assert!(has(&s, "Group open, 2 notes"));
    assert!(showing(&s, "Sum 21"));
    // A workspace remembers the base it showed.
    run(&mut s, "save layout as workspace");
    s.frame(vec![egui::Event::Text("Grouped".into())]);
    s.frame(vec![key(egui::Key::Enter, false)]);
    s.wait_idle();
    s.click("Close the table");
    run(&mut s, "open workspace grouped");
    let v = table::view(&s.ctx);
    assert!(
        v.open
            && v.base
                .as_ref()
                .is_some_and(|b| b.path == "Untitled base.base")
    );
    assert!(has(&s, "Group open, 2 notes"));
    // A base made elsewhere keeps what Note Lab does not use.
    run(&mut s, "open base shelf");
    s.click("price");
    settle_save(&mut s);
    let text = fs::read_to_string(root.join("Shelf.base")).unwrap();
    for part in [
        "# Made elsewhere.",
        "rowHeight: tall",
        "kept: [1, 2]",
        "property: note.price",
    ] {
        assert!(text.contains(part), "{part} missing from\n{text}");
    }
    // One it cannot fully understand opens read-only and is never written.
    run(&mut s, "open base places");
    assert!(
        s.app
            .notice
            .as_deref()
            .is_some_and(|n| n.contains("read-only")),
        "{:?}",
        s.app.notice
    );
    assert!(showing(&s, "Read-only"));
    s.click("price");
    settle_save(&mut s);
    assert_eq!(fs::read_to_string(root.join("Places.base")).unwrap(), map);
}

const TWO: &str = r#"{"nodes":[
  {"id":"a","type":"text","text":"A","x":0,"y":0,"width":200,"height":100},
  {"id":"b","type":"text","text":"B","x":420,"y":220,"width":200,"height":100}
],"edges":[]}"#;

fn saved(s: &mut Shell, root: &Path) -> crate::canvas::Canvas {
    for _ in 0..12 {
        s.frame(vec![]);
    }
    s.wait_idle();
    crate::canvas::Canvas::parse(&fs::read_to_string(root.join("Board.canvas")).unwrap()).unwrap()
}

#[test]
fn a_side_handle_drag_connects_chosen_sides_and_a_menu_sets_colours() {
    let dir = notebook(&[
        ("Welcome.md", b"# Welcome\n"),
        ("Board.canvas", TWO.as_bytes()),
    ]);
    let root = dir.path().to_path_buf();
    let mut s = Shell::open(dir, Vec2::new(1280.0, 850.0), 1.0);
    let ctx = s.ctx.clone();
    s.app.open_canvas(&ctx, "Board.canvas");
    s.settle();
    // Over card A, its side handles show; drag from the bottom one to
    // card B's top edge.
    let a = s.node("text card A");
    let b = s.node("text card B");
    s.frame(vec![egui::Event::PointerMoved(a.center())]);
    s.settle();
    let handle = s.node("bottom side of text card A");
    assert!((handle.center() - a.center_bottom()).length() < 2.0);
    drag(
        &mut s,
        handle.center(),
        b.center_top() + Vec2::new(20.0, 6.0),
    );
    let c = saved(&mut s, &root);
    assert_eq!(c.edges.len(), 1);
    let e = &c.edges[0];
    assert_eq!(
        (
            e.from_node.as_str(),
            e.from_side.as_deref(),
            e.to_node.as_str(),
            e.to_side.as_deref()
        ),
        ("a", Some("bottom"), "b", Some("top"))
    );
    // Drag the connection's end to another side of B.
    let end = s.node("End of the connection").center();
    assert!((end - b.center_top()).length() < 2.0);
    drag(&mut s, end, b.left_center() + Vec2::new(6.0, 10.0));
    let c = saved(&mut s, &root);
    assert_eq!(c.edges[0].to_side.as_deref(), Some("left"));
    // Right-click a card: pick a preset colour.
    right_click(&mut s, a.center());
    s.click("Red");
    let c = saved(&mut s, &root);
    assert_eq!(c.nodes[0].color.as_deref(), Some("1"));
    // Right-click the connection: a custom colour.
    let middle = a.center_bottom() + (b.left_center() - a.center_bottom()) / 2.0;
    right_click(&mut s, middle);
    assert!(has(&s, "Custom colour"));
    // The hex field sits just left of its button.
    let field = s.node("Custom colour").left_center() - Vec2::new(45.0, 0.0);
    tap(&mut s, field);
    s.frame(vec![egui::Event::Text("#3366aa".into())]);
    s.settle();
    s.click("Custom colour");
    let c = saved(&mut s, &root);
    assert_eq!(c.edges[0].color.as_deref(), Some("#3366aa"));
    assert_eq!(c.nodes[0].color.as_deref(), Some("1"));
}

#[test]
fn a_rubber_band_selection_is_grouped_and_a_dropped_picture_becomes_a_card() {
    let three = r#"{"nodes":[
      {"id":"a","type":"text","text":"A","x":0,"y":0,"width":200,"height":100},
      {"id":"b","type":"text","text":"B","x":500,"y":0,"width":200,"height":100},
      {"id":"c","type":"text","text":"C","x":0,"y":250,"width":200,"height":100}
    ],"edges":[]}"#;
    let dir = notebook(&[
        ("Welcome.md", b"# Welcome\n"),
        ("Board.canvas", three.as_bytes()),
    ]);
    let root = dir.path().to_path_buf();
    let mut s = Shell::open(dir, Vec2::new(1280.0, 850.0), 1.0);
    let ctx = s.ctx.clone();
    s.app.open_canvas(&ctx, "Board.canvas");
    s.settle();
    let board = |s: &Shell| canvas_view::board(&s.ctx).unwrap();
    let (a, b, c) = (
        s.node("text card A"),
        s.node("text card B"),
        s.node("text card C"),
    );
    // Shift-drag a band around A and C (not B).
    s.held = egui::Modifiers::SHIFT;
    drag(
        &mut s,
        a.left_top() - Vec2::new(30.0, 30.0),
        c.right_bottom() + Vec2::new(30.0, 30.0),
    );
    s.held = egui::Modifiers::NONE;
    assert_eq!(
        board(&s).selection,
        BTreeSet::from(["a".to_owned(), "c".to_owned()])
    );
    // Dragging one of them moves both.
    drag(&mut s, a.center(), a.center() + Vec2::new(0.0, 60.0));
    let moved = board(&s);
    let y = |id: &str| moved.canvas.nodes.iter().find(|n| n.id == id).unwrap().y;
    assert!(
        y("a") > 20 && y("c") > 270 && y("b") == 0,
        "{} {} {}",
        y("a"),
        y("c"),
        y("b")
    );
    // "Group selection" wraps them in a group card.
    s.click("Group selection");
    let saved_board = saved(&mut s, &root);
    let group = &saved_board.nodes[0];
    assert_eq!(group.kind, "group");
    for id in ["a", "c"] {
        let n = saved_board.nodes.iter().find(|n| n.id == id).unwrap();
        assert!(
            n.x >= group.x
                && n.y >= group.y
                && n.x + n.width <= group.x + group.width
                && n.y + n.height <= group.y + group.height,
            "{id} is inside the group"
        );
    }
    let bn = saved_board.nodes.iter().find(|n| n.id == "b").unwrap();
    assert!(bn.x >= group.x + group.width, "B stays outside");
    // ⌘A selects everything; Delete removes it all as one undo step.
    tap(&mut s, b.center_bottom() + Vec2::new(0.0, 200.0));
    s.frame(vec![key(egui::Key::A, true)]);
    s.settle();
    assert_eq!(board(&s).selection.len(), 4);
    s.frame(vec![key(egui::Key::Delete, false)]);
    s.settle();
    assert!(board(&s).canvas.nodes.is_empty());
    s.frame(vec![key(egui::Key::Z, true)]);
    s.settle();
    assert_eq!(board(&s).canvas.nodes.len(), 4);
    // A picture dropped on the board is copied in and becomes a picture card there.
    let outside = tempfile::tempdir_in(work()).unwrap();
    let photo = outside.path().join("photo.png");
    fs::write(&photo, png(30, 20, [20, 160, 90, 255])).unwrap();
    let over = b.center() + Vec2::new(0.0, 300.0);
    s.frame(vec![egui::Event::PointerMoved(over)]);
    let dropped = vec![egui::DroppedFile {
        path: Some(photo.clone()),
        ..Default::default()
    }];
    s.frame_with(vec![], |raw| raw.dropped_files = dropped);
    s.wait_idle();
    assert_eq!(
        fs::read(root.join("attachments/photo.png")).unwrap(),
        fs::read(&photo).unwrap()
    );
    assert!(photo.is_file(), "the original stays where it was");
    until(&mut s, "the dropped picture", |s| !pictures(s).is_empty());
    let card = s.node("file card attachments/photo.png");
    assert!(card.contains(pictures(&s)[0].center()));
    assert!((card.center() - over).length() < 60.0, "{card:?} {over:?}");
    let c = saved(&mut s, &root);
    assert!(c
        .nodes
        .iter()
        .any(|n| n.kind == "file" && n.file.as_deref() == Some("attachments/photo.png")));
}

#[test]
#[ignore = "writes review screenshots; set NOTE_LAB_SHOTS to an output folder"]
fn render_depth_shots() {
    let Some(out) = std::env::var_os("NOTE_LAB_SHOTS").map(PathBuf::from) else {
        return;
    };
    fs::create_dir_all(&out).unwrap();
    let cover = png(40, 20, [200, 40, 40, 255]);
    let mut files: Vec<(&str, &[u8])> = NOTES.iter().map(|(p, t)| (*p, t.as_bytes())).collect();
    files.push(("cover.png", &cover));
    files.push(("Board.canvas", TWO.as_bytes()));
    let dir = notebook(&files);
    let mut s = Shell::open(dir, Vec2::new(1280.0, 850.0), 1.0);
    run(&mut s, "properties table");
    s.click("Filters");
    s.click("Add condition");
    s.frame(vec![egui::Event::Text("open".into())]);
    s.click("Add group");
    s.settle();
    s.shoot(&out.join("depth-filters.png"));
    s.click("Formulas");
    s.click("Add formula");
    s.frame(vec![egui::Event::Text("price * qty".into())]);
    s.click("Add formula");
    s.frame(vec![egui::Event::Text("price / 0".into())]);
    s.settle();
    s.shoot(&out.join("depth-formulas.png"));
    s.click("Formulas (2)");
    s.click("Filters (2)");
    s.click("Remove group");
    s.click("Remove condition");
    s.click("Group by");
    s.click("Group by status");
    s.click("Summary of price");
    s.click("Sum");
    s.settle();
    s.shoot(&out.join("depth-grouped.png"));
    s.click("Cards");
    for _ in 0..20 {
        std::thread::sleep(Duration::from_millis(20));
        s.frame(vec![]);
    }
    s.shoot(&out.join("depth-cards.png"));
    s.click("Close the table");
    let ctx = s.ctx.clone();
    s.app.open_canvas(&ctx, "Board.canvas");
    s.settle();
    let a = s.node("text card A");
    s.frame(vec![egui::Event::PointerMoved(a.center())]);
    s.settle();
    s.shoot(&out.join("depth-canvas-handles.png"));
    right_click(&mut s, a.center());
    s.shoot(&out.join("depth-canvas-menu.png"));
}
