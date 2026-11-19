//! mm-structure slice: C4, architecture, block and packet diagrams: their
//! parsers, layouts, shapes, SVG output and hostile input.
use super::structure_examples::*;
use super::*;
use std::collections::HashSet;

fn ok(source: &str) -> Diagram {
    let d = parse(source);
    assert!(
        !matches!(
            d,
            Diagram::Error { .. } | Diagram::Empty | Diagram::Unsupported(_)
        ),
        "{source}\n→ {:?}",
        d.problem()
    );
    d
}
fn error(source: &str) -> (usize, String) {
    match parse(source) {
        Diagram::Error { line, message, .. } => (line, message),
        other => panic!("expected an error for {source:?}, got {other:?}"),
    }
}
fn placed(source: &str) -> Placed {
    let (_, p) = prepare(source, &estimate);
    p.expect("drawn")
}
fn c4(source: &str) -> c4::C4 {
    match ok(source) {
        Diagram::C4(c) => c,
        other => panic!("{other:?}"),
    }
}
fn arch(source: &str) -> architecture::Architecture {
    match ok(source) {
        Diagram::Architecture(a) => a,
        other => panic!("{other:?}"),
    }
}
fn blocks(source: &str) -> block::Block {
    match ok(source) {
        Diagram::Block(b) => b,
        other => panic!("{other:?}"),
    }
}
fn packet(source: &str) -> packet::Packet {
    match ok(source) {
        Diagram::Packet(p) => p,
        other => panic!("{other:?}"),
    }
}
/// The centre of the first text that is exactly `text`.
fn at(p: &Placed, text: &str) -> Pos2 {
    p.texts
        .iter()
        .find(|t| t.text == text)
        .unwrap_or_else(|| {
            panic!(
                "{text:?} not drawn: {:?}",
                p.texts.iter().map(|t| &t.text).collect::<Vec<_>>()
            )
        })
        .center
}
fn kinds(p: &Placed) -> HashSet<&'static str> {
    p.shapes
        .iter()
        .map(|s| match s.kind {
            ShapeKind::Rect { .. } => "rect",
            ShapeKind::Ellipse { .. } => "ellipse",
            ShapeKind::Polygon(_) => "polygon",
            ShapeKind::Polyline(_) => "polyline",
            ShapeKind::Wedge { .. } => "wedge",
            ShapeKind::Band { .. } => "band",
        })
        .collect()
}
/// Every tag opened is closed, in order (a small XML check).
fn balanced(svg: &str) -> bool {
    let mut stack: Vec<String> = Vec::new();
    let mut rest = svg;
    while let Some(i) = rest.find('<') {
        rest = &rest[i + 1..];
        let Some(end) = rest.find('>') else {
            return false;
        };
        let tag = &rest[..end];
        rest = &rest[end + 1..];
        if let Some(name) = tag.strip_prefix('/') {
            if stack.pop().as_deref() != Some(name.trim()) {
                return false;
            }
        } else if !tag.ends_with('/') {
            stack.push(tag.split_whitespace().next().unwrap_or("").to_owned());
        }
    }
    stack.is_empty()
}
/// Outlined rectangles: blocks, fields and tiles (not fill-only patches
/// or dashed borders).
fn rects_of(p: &Placed) -> Vec<Rect> {
    p.shapes
        .iter()
        .filter(|s| s.stroke.is_some() && s.fill.is_some() && !s.dashed)
        .filter_map(|s| match s.kind {
            ShapeKind::Rect { rect, .. } => Some(rect),
            _ => None,
        })
        .collect()
}

// ---------------------------------------------------------------- common

#[test]
fn every_structure_example_parses_lays_out_and_draws_its_labels() {
    for (name, source, labels) in STRUCTURE {
        let d = ok(source);
        let p = placed(source);
        assert!(p.size.x > 40.0 && p.size.y > 40.0, "{name}: {:?}", p.size);
        for label in labels {
            assert!(
                p.texts.iter().any(|t| t.text.contains(label)),
                "{name}: {label} is not drawn; texts {:?}",
                p.texts.iter().map(|t| &t.text).collect::<Vec<_>>()
            );
        }
        let inside =
            |q: Pos2| q.x >= -0.5 && q.y >= -0.5 && q.x <= p.size.x + 0.5 && q.y <= p.size.y + 0.5;
        for b in &p.boxes {
            assert!(
                inside(b.rect.min) && inside(b.rect.max),
                "{name}: {:?}",
                b.rect
            );
        }
        for s in &p.shapes {
            for q in s.kind.outline() {
                assert!(inside(q), "{name}: {q:?} outside {:?}", p.size);
            }
        }
        for l in &p.lines {
            assert!(
                l.points.iter().all(|q| inside(*q)),
                "{name}: {:?}",
                l.points
            );
        }
        for t in &p.texts {
            let s = estimate(&t.text) * t.size;
            assert!(
                t.center.x - s.x / 2.0 >= -1.0 && t.center.x + s.x / 2.0 <= p.size.x + 1.0,
                "{name}: {:?} at {:?} outside {:?}",
                t.text,
                t.center,
                p.size
            );
        }
        let summary = d.summary();
        assert!(
            summary.len() > 12 && summary != "Diagram",
            "{name}: {summary}"
        );
    }
}

#[test]
fn structure_svg_is_balanced_escaped_and_safe() {
    for (name, source, _) in STRUCTURE {
        let s = svg(source).unwrap_or_else(|| panic!("{name}"));
        assert!(
            s.starts_with("<svg") && s.trim_end().ends_with("</svg>"),
            "{name}"
        );
        assert!(balanced(&s), "{name}: unbalanced\n{s}");
        for bad in [
            "NaN",
            "inf",
            "<script",
            "href",
            "<image",
            "url(",
            "<foreignObject",
        ] {
            assert!(!s.contains(bad), "{name}: {bad}");
        }
        assert!(s.contains("aria-label"), "{name}");
    }
    for hostile in [
        "C4Context\n  Person(a, \"<script>x</script>\", \"</svg>&\")\n",
        "architecture-beta\n  service a(<img src=x>)[<script>x</script>]\n",
        "block-beta\n  a[\"<script>x</script>\"]\n",
        "packet\n  0-7: \"</text><script>x</script>\"\n",
    ] {
        let s = svg(hostile).unwrap_or_else(|| panic!("{hostile}"));
        assert!(balanced(&s), "{hostile}\n{s}");
        assert!(
            !s.contains("<script") && s.contains("&lt;script&gt;"),
            "{s}"
        );
    }
}

#[test]
fn structure_types_draw_their_own_shapes() {
    for (name, source, _) in STRUCTURE {
        let p = placed(source);
        let k = kinds(&p);
        let want: &[&str] = match name {
            // A person's head, a database's rim, a box.
            "c4-context" => &["ellipse", "polygon", "rect"],
            "c4-container" => &["ellipse", "polygon", "rect"],
            "c4-deployment" => &["rect", "polygon"],
            "architecture" => &["rect", "ellipse", "polyline", "polygon"],
            "block-shapes" => &["rect", "ellipse", "polygon", "polyline"],
            "packet" => &["rect", "polyline"],
            _ => &["rect"],
        };
        for w in want {
            assert!(k.contains(w), "{name}: no {w} in {k:?}");
        }
        // The flat list every renderer draws covers the model.
        let prims = paint::primitives(&p, &paint::Palette::light(), &|t, s| estimate(t) * s);
        let texts = prims
            .iter()
            .filter(|q| matches!(q.kind, paint::PrimKind::Text { .. }))
            .count();
        assert_eq!(
            texts,
            p.texts.iter().filter(|t| !t.text.trim().is_empty()).count(),
            "{name}"
        );
        assert!(prims.len() >= p.shapes.len(), "{name}");
    }
}

#[test]
fn structure_colours_follow_the_appearance_where_they_are_roles() {
    let measure = |t: &str, s: f32| estimate(t) * s;
    // Packet fields are node grounds: they change with the appearance.
    let p = placed(PACKET);
    let field = |pal: &paint::Palette| {
        paint::primitives(&p, pal, &measure)
            .into_iter()
            .find(|q| matches!(q.kind, paint::PrimKind::Shape(ShapeKind::Rect { .. })))
            .unwrap()
            .fill
    };
    assert_ne!(
        field(&paint::Palette::light()),
        field(&paint::Palette::dark())
    );
    // C4's own colours stay the same; its labels on the page follow.
    let p = placed(C4_CONTEXT);
    let fills = |pal: &paint::Palette| -> Vec<[u8; 4]> {
        paint::primitives(&p, pal, &measure)
            .into_iter()
            .filter(|q| matches!(q.kind, paint::PrimKind::Shape(ShapeKind::Ellipse { .. })))
            .filter_map(|q| q.fill)
            .collect()
    };
    assert_eq!(
        fills(&paint::Palette::light()),
        fills(&paint::Palette::dark())
    );
    assert!(fills(&paint::Palette::light()).contains(&[8, 66, 123, 255]));
    let label = |pal: &paint::Palette| {
        paint::primitives(&p, pal, &measure)
            .into_iter()
            .find_map(|q| match &q.kind {
                paint::PrimKind::Text { text, .. } if text == "Uploads points" => q.fill,
                _ => None,
            })
            .unwrap()
    };
    assert_ne!(
        label(&paint::Palette::light()),
        label(&paint::Palette::dark())
    );
}

// ---------------------------------------------------------------- C4

#[test]
fn c4_headers_and_every_element_macro() {
    for (word, kind) in [
        ("C4Context", c4::C4Kind::Context),
        ("C4Container", c4::C4Kind::Container),
        ("C4Component", c4::C4Kind::Component),
        ("C4Dynamic", c4::C4Kind::Dynamic),
        ("C4Deployment", c4::C4Kind::Deployment),
    ] {
        assert_eq!(c4(&format!("{word}\n  System(s, \"S\")\n")).kind, kind);
    }
    use c4::{EKind as K, Look as L};
    let table = [
        ("Person", K::Person, L::Box, false),
        ("Person_Ext", K::Person, L::Box, true),
        ("System", K::System, L::Box, false),
        ("System_Ext", K::System, L::Box, true),
        ("SystemDb", K::System, L::Db, false),
        ("SystemDb_Ext", K::System, L::Db, true),
        ("SystemQueue", K::System, L::Queue, false),
        ("SystemQueue_Ext", K::System, L::Queue, true),
        ("Container", K::Container, L::Box, false),
        ("ContainerDb", K::Container, L::Db, false),
        ("ContainerQueue", K::Container, L::Queue, false),
        ("Container_Ext", K::Container, L::Box, true),
        ("ContainerDb_Ext", K::Container, L::Db, true),
        ("ContainerQueue_Ext", K::Container, L::Queue, true),
        ("Component", K::Component, L::Box, false),
        ("ComponentDb", K::Component, L::Db, false),
        ("ComponentQueue", K::Component, L::Queue, false),
        ("Component_Ext", K::Component, L::Box, true),
        ("ComponentDb_Ext", K::Component, L::Db, true),
        ("ComponentQueue_Ext", K::Component, L::Queue, true),
    ];
    let mut src = String::from("C4Container\n");
    for (i, (m, ..)) in table.iter().enumerate() {
        src.push_str(&format!(
            "  {m}(e{i}, \"Label {i}\", \"Tech {i}\", \"Descr {i}\")\n"
        ));
    }
    let c = c4(&src);
    assert_eq!(c.elements.len(), table.len());
    for (i, (m, kind, look, ext)) in table.iter().enumerate() {
        let e = &c.elements[i];
        assert_eq!((e.kind, e.look, e.external), (*kind, *look, *ext), "{m}");
        assert_eq!(e.label, format!("Label {i}"));
        // People and systems take a description third; the others a
        // technology, then a description.
        if matches!(kind, K::Person | K::System) {
            assert_eq!(e.descr, format!("Tech {i}"), "{m}");
        } else {
            assert_eq!(e.techn, format!("Tech {i}"), "{m}");
            assert_eq!(e.descr, format!("Descr {i}"), "{m}");
        }
    }
    let p = placed(&src);
    for want in [
        "[Person]",
        "[Software System]",
        "[Container: Tech 9]",
        "[Component: Tech 15]",
    ] {
        assert!(p.texts.iter().any(|t| t.text == want), "{want}");
    }
}

#[test]
fn c4_named_arguments_quotes_and_line_breaks() {
    let c = c4("C4Container\n  Container(api, \"API, v2\", $descr=\"Serves<br>everything\", $techn=\"Rust\", $tags=\"v1\", $link=\"https://x\", $sprite=\"img\")\n  Person($alias=p, $label=\"Pat\")\n");
    let api = &c.elements[0];
    assert_eq!(api.label, "API, v2");
    assert_eq!(api.techn, "Rust");
    assert_eq!(api.descr, "Serves\neverything");
    assert_eq!(c.elements[1].alias, "p");
    assert_eq!(c.elements[1].label, "Pat");
    // Nothing of the link reaches the drawing.
    let s = svg("C4Context\n  System(s, \"S\", $link=\"https://example.org\")\n").unwrap();
    assert!(!s.contains("example.org"));
}

#[test]
fn c4_boundaries_nest_close_and_hold_deployment_nodes() {
    let c = c4("C4Container
  Enterprise_Boundary(e, \"Firm\") {
    System_Boundary(s, \"Shop\") {
      Container_Boundary(k, \"Core\")
      {
        Boundary(b, \"Zone\", \"Region\") {
          Container(x, \"X\")
        } }
      Container(y, \"Y\")
    }
  }
  Container(z, \"Z\")
");
    let kinds: Vec<&str> = c.boundaries.iter().map(|b| b.kind.as_str()).collect();
    assert_eq!(kinds, ["Enterprise", "System", "Container", "Region"]);
    let parents: Vec<Option<usize>> = c.boundaries.iter().map(|b| b.parent).collect();
    assert_eq!(parents, [None, Some(0), Some(1), Some(2)]);
    let parent_of = |a: &str| c.elements.iter().find(|e| e.alias == a).unwrap().parent;
    assert_eq!(parent_of("x"), Some(3));
    assert_eq!(parent_of("y"), Some(1));
    assert_eq!(parent_of("z"), None);
    let p = placed("C4Context\n  Enterprise_Boundary(e, \"Firm\") {\n    System(a, \"A\")\n  }\n");
    assert!(p.texts.iter().any(|t| t.text == "[Enterprise]"));
    assert!(p.shapes.iter().any(|s| s.dashed && s.back));
    // Deployment nodes: boxes with members, or boxes of their own.
    let c = c4(C4_DEPLOYMENT);
    assert!(c.boundaries.iter().all(|b| b.node));
    let db = c.boundaries.iter().find(|b| b.alias == "db").unwrap();
    assert_eq!(db.align, Align::Right);
    assert_eq!(db.kind, "PostgreSQL 16");
    let pod = c.boundaries.iter().find(|b| b.alias == "pod").unwrap();
    assert_eq!(pod.align, Align::Left);
    let vault = c.elements.iter().find(|e| e.alias == "backup").unwrap();
    assert_eq!(vault.kind, c4::EKind::Node);
    assert_eq!(vault.techn, "Object storage");
    let p = placed(C4_DEPLOYMENT);
    // Node_R puts its title on the right of its box.
    let title = at(&p, "Database server");
    let store = at(&p, "Parcel store");
    assert!(title.x > store.x, "{title:?} {store:?}");
}

#[test]
fn c4_relationships_all_kinds_and_their_arrows() {
    use c4::RelKind as R;
    let c = c4("C4Context
  System(a, \"A\")
  System(b, \"B\")
  Boundary(g, \"G\") {
    System(c, \"C\")
  }
  Rel(a, b, \"r\", \"HTTP\", \"plain\")
  BiRel(a, b, \"bi\")
  Rel_U(a, b, \"u\")
  Rel_Up(a, b, \"u2\")
  Rel_D(a, b, \"d\")
  Rel_Down(a, b, \"d2\")
  Rel_L(a, b, \"l\")
  Rel_Left(a, b, \"l2\")
  Rel_R(a, b, \"r1\")
  Rel_Right(a, b, \"r2\")
  Rel_Back(a, b, \"back\")
  RelIndex(7, a, c, \"indexed\", \"gRPC\")
  Rel(b, g, \"to a boundary\", $techn=\"AMQP\")
");
    let kinds: Vec<R> = c.rels.iter().map(|r| r.kind).collect();
    assert_eq!(
        kinds,
        [
            R::Plain,
            R::Both,
            R::Up,
            R::Up,
            R::Down,
            R::Down,
            R::Left,
            R::Left,
            R::Right,
            R::Right,
            R::Back,
            R::Plain,
            R::Plain
        ]
    );
    assert_eq!(c.rels[0].techn, "HTTP");
    assert_eq!(c.rels[0].descr, "plain");
    assert_eq!(c.rels[11].to, c4::CEnd::Element(2));
    assert_eq!(c.rels[11].techn, "gRPC");
    assert_eq!(c.rels[12].to, c4::CEnd::Boundary(0));
    assert_eq!(c.rels[12].techn, "AMQP");
    // Rel_U lays its target above; Rel_Back points at its first alias;
    // BiRel points both ways.
    let p = placed(
        "C4Context\n  System(a, \"Lower\")\n  System(b, \"Upper\")\n  Rel_U(a, b, \"up\")\n",
    );
    assert!(at(&p, "Upper").y < at(&p, "Lower").y);
    assert!(p.lines[0].arrow_start && !p.lines[0].arrow_end);
    let p = placed(
        "C4Context\n  System(a, \"First\")\n  System(b, \"Second\")\n  Rel_Back(a, b, \"back\")\n",
    );
    assert!(at(&p, "First").y < at(&p, "Second").y);
    assert!(p.lines[0].arrow_start && !p.lines[0].arrow_end);
    let p = placed("C4Context\n  System(a, \"A\")\n  System(b, \"B\")\n  BiRel(a, b, \"both\")\n");
    assert!(p.lines[0].arrow_start && p.lines[0].arrow_end);
    // Technology under the label, in brackets.
    let p = placed(C4_CONTEXT);
    assert!(at(&p, "[HTTPS]").y > at(&p, "Uploads points").y);
}

#[test]
fn c4_dynamic_steps_are_numbered_in_order() {
    let p = placed(C4_DYNAMIC);
    for (i, label) in [
        "Fills in the booking form",
        "Posts the booking",
        "Hands it over",
        "Saves the parcel",
        "Returns the label",
    ]
    .iter()
    .enumerate()
    {
        let want = format!("{}. {label}", i + 1);
        assert!(p.texts.iter().any(|t| t.text == want), "{want}");
    }
    // Other kinds are not numbered.
    let p = placed(C4_CONTEXT);
    assert!(!p.texts.iter().any(|t| t.text.starts_with("1. ")));
}

#[test]
fn c4_style_and_layout_updates() {
    let c = c4("C4Context
  System(a, \"A\")
  System_Ext(b, \"B\")
  System_Ext(x, \"X\")
  Boundary(g, \"G\") {
    System(c, \"C\")
  }
  Rel(a, b, \"r\")
  UpdateElementStyle(a, $bgColor=\"#336699\", $fontColor=\"white\", $borderColor=\"red\")
  UpdateElementStyle(external_system, $bgColor=\"#884400\")
  UpdateBoundaryStyle(g, $borderColor=\"green\")
  UpdateRelStyle(a, b, $textColor=\"blue\", $lineColor=\"#00ff00\", $offsetX=\"10\", $offsetY=\"-5\")
  UpdateLayoutConfig($c4ShapeInRow=\"2\", $c4BoundaryInRow=\"3\")
  UpdateElementStyle(a, $bgColor=\"url(javascript:x)\")
  AddElementTag(\"v1\", $bgColor=\"red\")
  SHOW_LEGEND()
  Lay_R(a, b)
");
    let a = &c.elements[0].style;
    assert_eq!(
        a.bg,
        Some([0x33, 0x66, 0x99]),
        "an unsafe colour is ignored"
    );
    assert_eq!(a.font, Some([255, 255, 255]));
    assert_eq!(a.border, Some([255, 0, 0]));
    // By kind: kept for drawing, applied to every external system.
    assert!(c
        .kind_styles
        .iter()
        .any(|(k, s)| k == "external_system" && s.bg == Some([0x88, 0x44, 0])));
    assert_eq!(c.boundaries[0].style.border, Some([0, 128, 0]));
    let r = &c.rels[0];
    assert_eq!(r.text_color, Some([0, 0, 255]));
    assert_eq!(r.line_color, Some([0, 255, 0]));
    assert_eq!(r.offset, Vec2::new(10.0, -5.0));
    assert_eq!((c.shape_in_row, c.boundary_in_row), (2, 3));
    // Tags, the legend and layout hints are all read now.
    assert!(c
        .element_tags
        .iter()
        .any(|(t, s)| t == "v1" && s.bg == Some([255, 0, 0])));
    assert!(c.legend);
    assert_eq!(c.lays.len(), 1);
    assert_eq!(c.skipped, 0);
    let p = placed("C4Context\n  System_Ext(b, \"B\")\n  System_Ext(x, \"X\")\n  UpdateElementStyle(external_system, $bgColor=\"#884400\")\n");
    let brown = p
        .shapes
        .iter()
        .filter(|s| s.fill == Some(Tone::Rgb(0x88, 0x44, 0, 255)))
        .count();
    assert_eq!(brown, 2, "both external systems");
    let p = placed("C4Context\n  System(a, \"A\")\n  System(b, \"B\")\n  Rel(a, b, \"r\")\n  UpdateRelStyle(a, b, $lineColor=\"#00ff00\")\n");
    assert_eq!(p.lines[0].color, Some(Tone::Rgb(0, 255, 0, 255)));
}

#[test]
fn c4_unconnected_shapes_share_rows_of_c4_shape_in_row() {
    let rows = |src: &str| {
        let p = placed(src);
        let mut ys: Vec<i32> = (0..8)
            .filter_map(|i| p.texts.iter().find(|t| t.text == format!("S{i}")))
            .map(|t| t.center.y.round() as i32)
            .collect();
        ys.sort_unstable();
        ys.dedup();
        ys.len()
    };
    let mut src = String::from("C4Context\n");
    for i in 0..8 {
        src.push_str(&format!("  System(s{i}, \"S{i}\")\n"));
    }
    assert_eq!(rows(&src), 2, "four in a row by default");
    src.push_str("  UpdateLayoutConfig($c4ShapeInRow=\"3\")\n");
    assert_eq!(rows(&src), 3);
}

#[test]
fn c4_shapes_meet_their_lines() {
    // A line into a person ends on its head or body, not above them.
    let p = placed("C4Context\n  System(a, \"A system with a long name\")\n  System(b, \"Another\")\n  Person(u, \"User\")\n  Rel(a, u, \"r1\")\n  Rel(b, u, \"r2\")\n");
    let head = p
        .shapes
        .iter()
        .find_map(|s| match s.kind {
            ShapeKind::Ellipse { center, radius } => Some((center, radius.x)),
            _ => None,
        })
        .unwrap();
    for l in &p.lines {
        let end = *l.points.last().unwrap();
        let first = l.points[0];
        let tip = if (end - head.0).length() < (first - head.0).length() {
            end
        } else {
            first
        };
        // Never above the head's top.
        assert!(tip.y >= head.0.y - head.1 - 0.5, "{tip:?} {head:?}");
    }
}

#[test]
fn c4_mistakes_name_their_line() {
    let cases: [(&str, usize, &str); 9] = [
        ("C4Context\n  Person(a, \"A\"\n", 2, "never closed"),
        ("C4Context\n  Person(a, \"A)\n", 2, "quote"),
        (
            "C4Context\n  Person(a, \"A\")\n  Rel(a, b, \"x\")\n",
            3,
            "`b` is not an element",
        ),
        ("C4Context\n  }\n", 2, "closes no boundary"),
        (
            "C4Context\n  Boundary(b, \"B\") {\n  System(s, \"S\")\n",
            2,
            "never closed",
        ),
        ("C4Context\n  hello there\n", 2, "not a C4 statement"),
        ("C4Context\n  Person()\n", 2, "needs an alias"),
        (
            "C4Context\n  System(s, \"S\") {\n  }\n",
            2,
            "not a boundary",
        ),
        ("C4Context\n  {\n", 2, "opens no boundary"),
    ];
    for (src, line, words) in cases {
        let (l, m) = error(src);
        assert_eq!(l, line, "{src}: {m}");
        assert!(m.contains(words), "{src}: {m}");
    }
    let mut deep = String::from("C4Context\n");
    for i in 0..12 {
        deep.push_str(&format!("Boundary(b{i}, \"B\") {{\n"));
    }
    assert!(error(&deep).1.contains("nest at most"));
}

// ---------------------------------------------------------------- architecture

#[test]
fn architecture_reads_groups_services_junctions_and_edges() {
    let a = arch(ARCHITECTURE);
    assert_eq!(a.groups.len(), 2);
    assert_eq!(a.groups[1].parent, Some(0));
    assert_eq!(a.groups[0].icon.as_deref(), Some("cloud"));
    let f = a.nodes.iter().find(|n| n.id == "fn").unwrap();
    assert_eq!(f.icon.as_deref(), Some("logos:aws-lambda"));
    assert_eq!(f.parent, Some(1));
    assert!(a.nodes.iter().any(|n| n.id == "hub" && n.junction));
    let e = &a.edges[1];
    assert_eq!(
        (
            e.from_side,
            e.to_side,
            e.arrow_from,
            e.arrow_to,
            e.label.as_str()
        ),
        (
            architecture::Side::Right,
            architecture::Side::Left,
            false,
            true,
            "calls"
        )
    );
    let a = arch(ARCHITECTURE_GROUPS);
    assert_eq!(a.title.as_deref(), Some("Photo pipeline"));
    let e = &a.edges[1];
    assert!(e.from_group && !e.to_group);
    let both = a.edges.iter().find(|e| e.arrow_from && e.arrow_to).unwrap();
    assert_eq!(both.from_side, architecture::Side::Bottom);
    assert_eq!(a.aligns, vec![(false, vec![4, 5])]);
    // A service with no title is named by its id; spacing is optional.
    let a = arch(
        "architecture-beta\n  service api\n  service db(database)\n  api:R--L:db\n  api:B <-- T:db\n",
    );
    assert_eq!(a.nodes[0].title, "api");
    assert_eq!(a.edges.len(), 2);
    assert!(a.edges[1].arrow_from && !a.edges[1].arrow_to);
}

#[test]
fn architecture_places_services_by_their_sides() {
    let p = placed("architecture-beta\n  service a(server)[Alpha]\n  service b(server)[Beta]\n  service c(server)[Gamma]\n  service d(server)[Delta]\n  a:R --> L:b\n  a:B --> T:c\n  b:B -- L:d\n");
    let (pa, pb, pc, pd) = (
        at(&p, "Alpha"),
        at(&p, "Beta"),
        at(&p, "Gamma"),
        at(&p, "Delta"),
    );
    assert!(
        pb.x > pa.x + 40.0 && (pb.y - pa.y).abs() < 0.5,
        "b right of a"
    );
    assert!(pc.y > pa.y + 40.0 && (pc.x - pa.x).abs() < 0.5, "c below a");
    assert!(pd.x > pb.x && pd.y > pb.y, "d right of and below b");
    // a → b is one level line; a → c one upright line that starts under
    // a's title; b → d an elbow.
    let ab = &p.lines[0];
    assert_eq!(ab.points.len(), 2);
    assert!((ab.points[0].y - ab.points[1].y).abs() < 0.5);
    assert!(ab.arrow_end && !ab.arrow_start);
    let ac = &p.lines[1];
    assert_eq!(ac.points.len(), 2);
    assert!(ac.points[0].y > pa.y, "{:?} {pa:?}", ac.points);
    assert_eq!(p.lines[2].points.len(), 3);
    // Every line is made of level and upright runs.
    for l in &p.lines {
        for w in l.points.windows(2) {
            assert!((w[0].x - w[1].x).abs() < 0.5 || (w[0].y - w[1].y).abs() < 0.5);
        }
    }
}

#[test]
fn architecture_groups_hold_members_and_group_edges_leave_at_the_border() {
    let p = placed(ARCHITECTURE_GROUPS);
    let groups: Vec<Rect> = p
        .boxes
        .iter()
        .filter(|b| b.kind == BoxKind::Group)
        .map(|b| b.rect)
        .collect();
    assert_eq!(groups.len(), 2);
    let ingest = groups[0];
    for name in ["Upload page", "Work queue"] {
        assert!(ingest.contains(at(&p, name)), "{name}");
    }
    assert!(!ingest.contains(at(&p, "Thumbnailer")));
    // `queue{group}:R` starts on the group's right border.
    let from_group = &p.lines[1];
    assert!(
        (from_group.points[0].x - ingest.right()).abs() < 0.5,
        "{:?} {ingest:?}",
        from_group.points
    );
    // Groups never overlap.
    assert!(!groups[0].intersects(groups[1]));
    // Nested groups sit inside their parents.
    let p = placed(ARCHITECTURE);
    let g: Vec<Rect> = p
        .boxes
        .iter()
        .filter(|b| b.kind == BoxKind::Group)
        .map(|b| b.rect)
        .collect();
    assert!(g[0].contains_rect(g[1]));
}

#[test]
fn architecture_icons_are_drawn_and_other_names_shown() {
    for icon in ["cloud", "database", "disk", "internet", "server"] {
        let p = placed(&format!("architecture-beta\n  service s({icon})[S]\n"));
        // The tile and at least two marks of the icon.
        assert!(p.shapes.len() >= 3, "{icon}: {}", p.shapes.len());
        assert!(!p.texts.iter().any(|t| t.text == icon), "{icon}");
    }
    let p =
        placed("architecture-beta\n  service f(logos:aws-lambda)[Fn]\n  group g(mdi:cloud)[G]\n");
    assert!(p.texts.iter().any(|t| t.text == "logos:aws-lambda"));
    assert!(p.shapes.len() >= 4);
    let s = svg("architecture-beta\n  service f(logos:aws-lambda)[Fn]\n").unwrap();
    assert_eq!(s.matches("http").count(), 1, "only the SVG namespace");
}

#[test]
fn architecture_mistakes_name_their_line() {
    let cases: [(&str, usize, &str); 10] = [
        (
            "architecture-beta\n  service a[A]\n  a:R --> L:b\n",
            3,
            "`b` is not a service",
        ),
        (
            "architecture-beta\n  group g[G]\n  service a[A]\n  a:R --> L:g\n",
            4,
            "is a group",
        ),
        (
            "architecture-beta\n  service a\n  service b\n  a:X --> L:b\n",
            4,
            "is not an edge",
        ),
        (
            "architecture-beta\n  service a\n  service a\n",
            3,
            "declared twice",
        ),
        (
            "architecture-beta\n  service a in nowhere\n",
            2,
            "not a group",
        ),
        (
            "architecture-beta\n  service a(cloud[A]\n",
            2,
            "never closed",
        ),
        (
            "architecture-beta\n  service a(cloud)[A\n",
            2,
            "never closed",
        ),
        (
            "architecture-beta\n  service a\n  align row a\n",
            3,
            "two services",
        ),
        ("architecture-beta\n  hello\n", 2, "not a group, service"),
        (
            "architecture-beta\n  service a(cloud)[A] beside b\n",
            2,
            "not understood",
        ),
    ];
    for (src, line, words) in cases {
        let (l, m) = error(src);
        assert_eq!(l, line, "{src}: {m}");
        assert!(m.contains(words), "{src}: {m}");
    }
    let mut deep = String::from("architecture-beta\n  group g0[G]\n");
    for i in 1..12 {
        deep.push_str(&format!("  group g{i}[G] in g{}\n", i - 1));
    }
    assert!(error(&deep).1.contains("nest at most"));
}

// ---------------------------------------------------------------- block

#[test]
fn block_reads_columns_widths_spaces_and_nesting() {
    for header in ["block-beta", "block"] {
        assert_eq!(blocks(&format!("{header}\n  a b c\n")).blocks.len(), 3);
    }
    let b = blocks("block-beta\n  columns 3\n  a[\"A label\"] b:2 c:2 d\n  space space:3\n  block:g:2\n    columns 2\n    h i\n  end\n  block\n    j\n  end\n");
    assert_eq!(b.columns, Some(3));
    let get = |id: &str| b.blocks.iter().find(|x| x.id == id).unwrap();
    assert_eq!(get("a").label, "A label");
    assert_eq!(get("b").span, 2);
    assert_eq!(get("c").span, 2);
    let spaces: Vec<usize> = b
        .blocks
        .iter()
        .filter(|x| matches!(x.kind, block::Kind::Space))
        .map(|x| x.span)
        .collect();
    assert_eq!(spaces, [1, 3]);
    let g = get("g");
    assert_eq!(
        (g.kind, g.span, g.columns),
        (block::Kind::Composite, 2, Some(2))
    );
    assert_eq!(g.children.len(), 2);
    assert_eq!(get("h").parent, b.blocks.iter().position(|x| x.id == "g"));
    // An anonymous composite holds its block too.
    assert!(get("j").parent.is_some());
    assert_eq!(b.root.len(), 8);
    assert_eq!(b.edges.len(), 0);
}

#[test]
fn block_every_shape_and_arrow_direction() {
    use block::BShape as S;
    let b = blocks(BLOCK_SHAPES);
    let shape = |id: &str| b.blocks.iter().find(|x| x.id == id).unwrap().kind;
    for (id, want) in [
        ("a", S::Square),
        ("b", S::Round),
        ("c", S::Stadium),
        ("d", S::Subroutine),
        ("e", S::Cylinder),
        ("f", S::Circle),
        ("g", S::DoubleCircle),
        ("h", S::Asymmetric),
        ("i", S::Rhombus),
        ("j", S::Hexagon),
        ("k", S::LeanRight),
        ("l", S::LeanLeft),
        ("m", S::Trapezoid),
        ("n", S::TrapezoidTop),
    ] {
        assert_eq!(shape(id), block::Kind::Leaf(want), "{id}");
    }
    let arrow = |id: &str| match shape(id) {
        block::Kind::Arrow(p) => (p.right, p.left, p.up, p.down),
        other => panic!("{id}: {other:?}"),
    };
    assert_eq!(arrow("o"), (true, true, false, false));
    assert_eq!(arrow("p"), (false, false, true, false));
    assert_eq!(arrow("q"), (true, false, false, false));
    assert_eq!(arrow("r"), (false, true, false, false));
    assert_eq!(arrow("s"), (false, false, false, true));
    assert_eq!(arrow("t"), (true, true, false, true));
    let b = blocks("block\n  y<[\"Both\"]>(y)\n  z<[\"Default\"]>\n");
    match (b.blocks[0].kind, b.blocks[1].kind) {
        (block::Kind::Arrow(y), block::Kind::Arrow(z)) => {
            assert!(y.up && y.down && !y.left);
            assert!(z.right && !z.left);
        }
        other => panic!("{other:?}"),
    }
    // Every shape draws; fill-only pieces are convex, so every renderer
    // fills them the same way.
    let p = placed(BLOCK_SHAPES);
    let filled = p.shapes.iter().filter(|s| s.fill.is_some()).count();
    assert!(filled >= 20, "{filled}");
    for s in &p.shapes {
        if let (ShapeKind::Polygon(pts), Some(_), None) = (&s.kind, s.fill, s.stroke) {
            let n = pts.len();
            let mut sign = 0.0f32;
            for i in 0..n {
                let (a, b, c) = (pts[i], pts[(i + 1) % n], pts[(i + 2) % n]);
                let cross = (b - a).x * (c - b).y - (b - a).y * (c - b).x;
                if cross.abs() > 1e-3 {
                    assert!(sign == 0.0 || cross.signum() == sign, "{pts:?}");
                    sign = cross.signum();
                }
            }
        }
    }
}

#[test]
fn block_links_and_styles() {
    let b = blocks("block-beta\n  a b c d e f\n  a --> b\n  b --- c\n  c -.-> d\n  d ==> e\n  e <--> f\n  f --x a\n  a ~~~ c\n  a -- \"says\" --> c\n  b -->|tells| d\n  a --> b --> c\n  style a fill:#ff0000,stroke:#00ff00,color:white\n  classDef cool fill:#0000ff,stroke-dasharray: 5 5\n  class b,c cool\n  d:::cool\n");
    let e = &b.edges;
    assert_eq!(e.len(), 11);
    assert!(e[0].arrow_end && !e[0].dashed && !e[0].thick);
    assert!(!e[1].arrow_end);
    assert!(e[2].arrow_end && e[2].dashed);
    assert!(e[3].arrow_end && e[3].thick);
    assert!(e[4].arrow_end && e[4].arrow_start);
    assert!(e[5].arrow_end);
    assert!(e[6].hidden);
    assert_eq!(e[7].label, "says");
    assert!(e[7].arrow_end);
    assert_eq!(e[8].label, "tells");
    assert_eq!((e[9].from, e[9].to, e[10].from, e[10].to), (0, 1, 1, 2));
    let a = &b.blocks[0];
    assert_eq!(a.colors.fill, Some([255, 0, 0]));
    assert_eq!(a.colors.stroke, Some([0, 255, 0]));
    assert_eq!(a.colors.color, Some([255, 255, 255]));
    for k in [1, 2, 3] {
        assert_eq!(b.blocks[k].colors.fill, Some([0, 0, 255]), "{k}");
        assert!(b.blocks[k].dashed, "{k}");
    }
    let p = placed("block-beta\n  a b c\n  a ~~~ c\n  a --> b\n");
    assert_eq!(p.lines.len(), 1, "hidden links are not drawn");
}

#[test]
fn block_grid_layout() {
    let p = placed("block-beta\n  columns 3\n  A B C\n  D E:2\n");
    let (a, b, c, d, e) = (
        at(&p, "A"),
        at(&p, "B"),
        at(&p, "C"),
        at(&p, "D"),
        at(&p, "E"),
    );
    assert!((a.y - b.y).abs() < 0.5 && (b.y - c.y).abs() < 0.5);
    assert!(d.y > a.y + 20.0, "the fourth block wraps to a new row");
    assert!((d.x - a.x).abs() < 0.5);
    let rects = rects_of(&p);
    let width = |pt: Pos2| rects.iter().find(|r| r.contains(pt)).unwrap().width();
    // Two columns wide: twice a cell and the gap between.
    assert!(
        (width(e) - (2.0 * width(a) + 16.0)).abs() < 1.0,
        "{} {}",
        width(e),
        width(a)
    );
    // No columns: one row.
    let p = placed("block-beta\n  A B C D E F\n");
    let ys: HashSet<i32> = ["A", "B", "C", "D", "E", "F"]
        .iter()
        .map(|n| at(&p, n).y.round() as i32)
        .collect();
    assert_eq!(ys.len(), 1);
    // A nested container holds its blocks and stays clear of its
    // neighbours; its own columns apply.
    let p = placed("block-beta\n  columns 2\n  block:g\n    columns 1\n    X\n    Y\n  end\n  Z\n");
    let group = p
        .boxes
        .iter()
        .find(|b| b.kind == BoxKind::Group)
        .unwrap()
        .rect;
    assert!(group.contains(at(&p, "X")) && group.contains(at(&p, "Y")));
    assert!(!group.contains(at(&p, "Z")));
    assert!(at(&p, "Y").y > at(&p, "X").y + 20.0);
    // Blocks of a container never overlap.
    let p = placed(BLOCK_SHAPES);
    let r: Vec<Rect> = rects_of(&p)
        .into_iter()
        .filter(|r| r.width() > 30.0)
        .collect();
    for (i, x) in r.iter().enumerate() {
        for y in &r[i + 1..] {
            assert!(!x.shrink(0.5).intersects(y.shrink(0.5)), "{x:?} {y:?}");
        }
    }
}

#[test]
fn block_links_end_on_borders_and_labels_get_room() {
    let p = placed(BLOCK_NESTED);
    let solid: Vec<Rect> = rects_of(&p)
        .into_iter()
        .filter(|r| r.width() > 30.0 && r.height() > 30.0)
        .collect();
    for l in &p.lines {
        for end in [l.points[0], *l.points.last().unwrap()] {
            assert!(
                !solid.iter().any(|r| r.shrink(2.0).contains(end)),
                "{end:?} is inside a block"
            );
        }
    }
    let label = p.texts.iter().find(|t| t.text == "writes").unwrap();
    let r = Rect::from_center_size(label.center, estimate("writes") + Vec2::new(6.0, 2.0));
    for s in &solid {
        assert!(!s.intersects(r), "the label covers a block {s:?}");
    }
    // A diagonal neighbour is reached by an elbow.
    let stock_cache = p.lines.iter().find(|l| l.dashed).expect("the dotted link");
    assert_eq!(stock_cache.points.len(), 3);
}

#[test]
fn block_mistakes_name_their_line() {
    let cases: [(&str, usize, &str); 9] = [
        ("block-beta\n  a[\"open\n", 2, "never closed"),
        ("block-beta\n  a\n  end\n", 3, "closes no block"),
        ("block-beta\n  block:g\n  a\n", 2, "never closed with `end`"),
        (
            "block-beta\n  a<[\"x\"]>(sideways)\n",
            2,
            "not an arrow direction",
        ),
        ("block-beta\n  a:x\n", 2, "not a width"),
        ("block-beta\n  A - B\n", 2, "not a block, a link"),
        ("block-beta\n  columns many\n", 2, "not a number of columns"),
        ("block-beta\n  a -->\n", 2, "needs a block after it"),
        ("block-beta\n  a -- b\n", 2, "not a link"),
    ];
    for (src, line, words) in cases {
        let (l, m) = error(src);
        assert_eq!(l, line, "{src}: {m}");
        assert!(m.contains(words), "{src}: {m}");
    }
    let mut deep = String::from("block-beta\n");
    for i in 0..12 {
        deep.push_str(&format!("block:g{i}\n"));
    }
    assert!(error(&deep).1.contains("nest at most"));
}

// ---------------------------------------------------------------- packet

#[test]
fn packet_fields_titles_and_settings() {
    for header in ["packet-beta", "packet"] {
        assert_eq!(packet(&format!("{header}\n  0-7: \"A\"\n")).fields.len(), 1);
    }
    let p = packet(
        "packet\n  title Frame\n  0-15: \"Port\"\n  16: \"Flag\"\n  +7: \"Rest\"\n  24-31: Unquoted\n",
    );
    assert_eq!(p.title.as_deref(), Some("Frame"));
    let f: Vec<(u64, u64, &str)> = p
        .fields
        .iter()
        .map(|f| (f.start, f.end, f.label.as_str()))
        .collect();
    assert_eq!(
        f,
        [
            (0, 15, "Port"),
            (16, 16, "Flag"),
            (17, 23, "Rest"),
            (24, 31, "Unquoted")
        ]
    );
    assert_eq!(
        (p.bits_per_row, p.show_bits, p.descending),
        (32, true, false)
    );
    let p = packet(PACKET_REGISTER);
    assert_eq!((p.bits_per_row, p.descending), (16, true));
    let p = packet(
        "%%{init: {\"packet\": {\"bitsPerRow\": 8, \"showBits\": false}}}%%\npacket\n  0-7: \"A\"\n",
    );
    assert_eq!((p.bits_per_row, p.show_bits), (8, false));
    // Without bit numbers: no ruler and no ranges.
    let drawn = placed("---\nconfig:\n  packet:\n    showBits: false\n---\npacket\n  0-7: \"A\"\n");
    assert_eq!(drawn.texts.len(), 2, "the field and the row's first bit");
}

#[test]
fn packet_layout_rows_ruler_and_order() {
    let p = placed(PACKET);
    // A ruler of 32 bit numbers over the first row, and row starts.
    for n in ["0", "15", "31", "32", "64", "96", "128"] {
        assert!(p.texts.iter().any(|t| t.text == n), "{n}");
    }
    // The payload's twelve rows fold into one band.
    let fields = rects_of(&p);
    assert_eq!(fields.len(), 12);
    let rows: HashSet<i32> = fields.iter().map(|r| r.top().round() as i32).collect();
    assert_eq!(rows.len(), 5);
    // Fields of a row tile it exactly.
    let first: Vec<Rect> = fields
        .iter()
        .copied()
        .filter(|r| (r.top() - fields[0].top()).abs() < 0.5)
        .collect();
    let width: f32 = first.iter().map(|r| r.width()).sum();
    assert!((width - 32.0 * 22.0).abs() < 0.5, "{width}");
    // Narrow fields keep their labels inside, smaller if need be.
    for t in &p.texts {
        if let Some(r) = fields.iter().find(|r| r.contains(t.center)) {
            let s = estimate(&t.text) * t.size;
            assert!(s.x <= r.width() + 0.5, "{:?} in {r:?}", t.text);
        }
    }
    // Descending order: bit 0 on the right.
    let p = placed(PACKET_REGISTER);
    assert!(at(&p, "C").x > at(&p, "Mode").x);
    assert!(p.texts.iter().any(|t| t.text == "15–8"));
}

#[test]
fn packet_huge_ranges_stay_small_and_fast() {
    let started = std::time::Instant::now();
    let p = placed("packet\n  0-31: \"Head\"\n  32-4000000000: \"Body\"\n  4000000001: \"Last\"\n");
    assert!(p.size.y < 400.0, "{:?}", p.size);
    assert!(p.texts.iter().any(|t| t.text.contains("rows")));
    let mut many = String::from("packet\n");
    for i in 0..3000 {
        many.push_str(&format!("  {}-{}: \"F{i}\"\n", i * 40, i * 40 + 39));
    }
    let d = packet(&many);
    assert!(d.fields.len() <= MAX_ITEMS);
    let p = placed(&many);
    assert!(p.size.y.is_finite() && p.size.y < 40_000.0);
    assert!(started.elapsed() < std::time::Duration::from_secs(10));
}

#[test]
fn packet_mistakes_name_their_line() {
    let cases: [(&str, usize, &str); 7] = [
        (
            "packet\n  0-7: \"A\"\n  10-15: \"B\"\n",
            3,
            "starts at bit 10",
        ),
        (
            "packet\n  0-7: \"A\"\n  4-15: \"B\"\n",
            3,
            "inside the field before",
        ),
        ("packet\n  7-3: \"A\"\n", 2, "before it starts"),
        ("packet\n  x-3: \"A\"\n", 2, "not a bit number"),
        ("packet\n  +0: \"A\"\n", 2, "at least one bit"),
        ("packet\n  0-7 \"A\"\n", 2, "not a field"),
        ("packet\n  0-99999999999: \"A\"\n", 2, "past the last bit"),
    ];
    for (src, line, words) in cases {
        let (l, m) = error(src);
        assert_eq!(l, line, "{src}: {m}");
        assert!(m.contains(words), "{src}: {m}");
    }
}

// ---------------------------------------------------------------- hostile input

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn pick<'a>(&mut self, items: &[&'a str]) -> &'a str {
        items[(self.next() % items.len() as u64) as usize]
    }
}

const PIECES: [&str; 52] = [
    "a",
    "b",
    "Person(",
    "System_Boundary(x, \"X\") {",
    "}",
    "{",
    "Rel(a, b",
    ")",
    "(",
    ",",
    "\"",
    "$techn=",
    "$offsetX=\"1e30\"",
    "UpdateLayoutConfig($c4ShapeInRow=\"0\")",
    "service",
    "group",
    "junction",
    "in",
    ":R",
    ":L",
    ":T",
    ":B",
    "-->",
    "<--",
    "-[x]-",
    "{group}",
    "(cloud)",
    "[T]",
    "align row",
    "columns",
    "block:",
    "end",
    "space:3",
    ":99",
    "<[",
    "]>",
    "(x, down)",
    "((",
    "))",
    "[/",
    "\\]",
    "0-15:",
    "+8:",
    "4294967295",
    "-1",
    "NaN",
    "\n",
    "\n  ",
    "é",
    "日本",
    ";",
    "%%",
];

#[test]
fn random_and_mutated_structure_sources_never_panic() {
    let started = std::time::Instant::now();
    let mut rng = Rng(0x57c0_ffee_1234);
    let headers = [
        "C4Context",
        "C4Container",
        "C4Component",
        "C4Dynamic",
        "C4Deployment",
        "architecture-beta",
        "block-beta",
        "block",
        "packet-beta",
        "packet",
    ];
    let check = |source: &str| {
        let (_, p) = prepare(source, &estimate);
        if let Some(p) = p {
            assert!(p.size.x.is_finite() && p.size.y.is_finite());
            let s = paint::svg(&p, "x", &paint::Palette::light());
            assert!(!s.contains("NaN"));
        }
    };
    for round in 0..400 {
        let header = headers[round % headers.len()];
        let mut body = String::new();
        for _ in 0..(rng.next() % 60) {
            body.push_str(rng.pick(&PIECES));
            body.push(' ');
        }
        check(&format!("{header}\n{body}"));
        // A mutated example: lines dropped, doubled, cut, swapped or grown.
        let (_, example, _) = STRUCTURE[round % STRUCTURE.len()];
        let mut lines: Vec<String> = example.lines().map(str::to_owned).collect();
        for _ in 0..3 {
            if lines.len() < 2 {
                break;
            }
            let i = 1 + (rng.next() as usize) % (lines.len() - 1);
            match rng.next() % 5 {
                0 => {
                    lines.remove(i);
                }
                1 => {
                    let l = lines[i].clone();
                    lines.insert(i, l);
                }
                2 => {
                    let cut = (rng.next() as usize) % (lines[i].len() + 1);
                    let cut = (0..=cut)
                        .rev()
                        .find(|&c| lines[i].is_char_boundary(c))
                        .unwrap_or(0);
                    lines[i].truncate(cut);
                }
                3 => {
                    let j = 1 + (rng.next() as usize) % (lines.len() - 1);
                    lines.swap(i, j);
                }
                _ => {
                    let piece = rng.pick(&PIECES);
                    lines[i].push_str(piece);
                }
            }
        }
        check(&lines.join("\n"));
    }
    assert!(
        started.elapsed() < std::time::Duration::from_secs(60),
        "{:?}",
        started.elapsed()
    );
}

#[test]
fn large_structure_inputs_are_cut_to_the_limits_quickly() {
    let started = std::time::Instant::now();
    let mut src = String::from("C4Container\n");
    for i in 0..1200 {
        src.push_str(&format!(
            "Container(c{i}, \"{}\", \"Rust\", \"{}\")\n",
            "n".repeat(300),
            "d".repeat(300)
        ));
    }
    for i in 0..1500 {
        src.push_str(&format!(
            "Rel(c{}, c{}, \"r\")\n",
            i % 600,
            (i * 7 + 3) % 600
        ));
    }
    let c = c4(&src);
    assert!(c.elements.len() <= MAX_NODES && c.rels.len() <= MAX_EDGES);
    assert!(c
        .elements
        .iter()
        .all(|e| e.label.chars().count() <= MAX_LABEL));
    let _ = prepare(&src, &estimate);
    let mut src = String::from("architecture-beta\n");
    for i in 0..800 {
        src.push_str(&format!("service s{i}(server)[S{i}]\n"));
    }
    let sides = ["L", "R", "T", "B"];
    for i in 0..1500 {
        src.push_str(&format!(
            "s{}:{} --> {}:s{}\n",
            i % 500,
            sides[i % 4],
            sides[(i / 4) % 4],
            (i * 13 + 1) % 500
        ));
    }
    let a = arch(&src);
    assert!(a.nodes.len() <= MAX_NODES && a.edges.len() <= MAX_EDGES);
    let _ = prepare(&src, &estimate);
    let mut src = String::from("block-beta\n  columns 7\n");
    for i in 0..1200 {
        src.push_str(&format!("b{i}[\"{}\"]:3 space:2\n", "w".repeat(i % 40)));
    }
    for i in 0..1200 {
        src.push_str(&format!(
            "b{} -- \"l\" --> b{}\n",
            i % 200,
            (i * 3 + 1) % 200
        ));
    }
    let b = blocks(&src);
    assert!(b.blocks.len() <= MAX_NODES && b.edges.len() <= MAX_EDGES);
    let _ = prepare(&src, &estimate);
    assert!(
        started.elapsed() < std::time::Duration::from_secs(40),
        "{:?}",
        started.elapsed()
    );
}

#[test]
fn empty_containers_still_draw() {
    for (src, label) in [
        (
            "C4Context\n  System_Boundary(b, \"Empty boundary\")\n  System(s, \"S\")\n",
            "Empty boundary",
        ),
        (
            "C4Context\n  System_Boundary(b, \"Braced\") {\n  }\n",
            "Braced",
        ),
        (
            "C4Deployment\n  Deployment_Node(n, \"Lone node\", \"VM\")\n",
            "Lone node",
        ),
        (
            "architecture-beta\n  group g(cloud)[Empty group]\n",
            "Empty group",
        ),
        (
            "architecture-beta\n  group g[Outer]\n  group h[Inner] in g\n  service s in h\n",
            "Inner",
        ),
        ("block-beta\n  block:x[\"Empty\"]\n  end\n  a\n", "Empty"),
    ] {
        let p = placed(src);
        assert!(p.size.x.is_finite() && p.size.y.is_finite(), "{src}");
        assert!(p.texts.iter().any(|t| t.text == label), "{src}");
    }
}

// ---------------------------------------------------------------- wave 8

/// Bold text measured much wider than plain, to show a layout measures
/// what it draws bold as bold.
fn wide_bold(t: &str) -> Vec2 {
    if label::has_marks(t) {
        estimate(&label::plain(t)) * Vec2::new(1.4, 1.0)
    } else {
        estimate(t)
    }
}
/// Every outlined rectangle's or polygon's bounding box among the shapes.
fn shape_boxes(p: &Placed) -> Vec<Rect> {
    p.shapes
        .iter()
        .filter(|s| s.stroke.is_some() && s.fill.is_some())
        .map(|s| {
            s.kind
                .outline()
                .iter()
                .fold(Rect::NOTHING, |r, q| r.union(Rect::from_min_max(*q, *q)))
        })
        .collect()
}

#[test]
fn c4_rel_left_and_right_sit_beside_their_source() {
    let p = placed("C4Context\n  System(a, \"Hub\")\n  System(b, \"Right side\")\n  System(c, \"Left side\")\n  System(d, \"Below\")\n  Rel_R(a, b, \"r\")\n  Rel_Left(a, c, \"l\")\n  Rel(a, d, \"d\")\n");
    let (a, b, c, d) = (
        at(&p, "Hub"),
        at(&p, "Right side"),
        at(&p, "Left side"),
        at(&p, "Below"),
    );
    assert!((a.y - b.y).abs() < 1.0 && b.x > a.x + 100.0, "{a:?} {b:?}");
    assert!((a.y - c.y).abs() < 1.0 && c.x < a.x - 100.0, "{a:?} {c:?}");
    assert!(d.y > a.y + 50.0);
    // A pair side by side is joined by one straight line.
    assert_eq!(p.lines[0].points.len(), 2);
    assert!((p.lines[0].points[0].y - p.lines[0].points[1].y).abs() < 1.0);
    // Flowing left to right, Rel_D puts its target beside (below) instead.
    let p = placed("C4Context\n  LAYOUT_LEFT_RIGHT()\n  System(a, \"Start\")\n  System(b, \"Under\")\n  System(c, \"Next\")\n  Rel_D(a, b, \"d\")\n  Rel(a, c, \"n\")\n");
    let (a, b, c) = (at(&p, "Start"), at(&p, "Under"), at(&p, "Next"));
    assert!((a.x - b.x).abs() < 1.0 && b.y > a.y, "{a:?} {b:?}");
    assert!(c.x > a.x + 100.0);
}

#[test]
fn c4_lay_hints_place_shapes_without_a_line() {
    let src = |hint: &str| {
        format!("C4Context\n  System(a, \"One\")\n  System(b, \"Two\")\n  System(z, \"Zed\")\n  Rel(a, z, \"r\")\n  {hint}\n")
    };
    let p = placed(&src("Lay_R(a, b)"));
    let (a, b) = (at(&p, "One"), at(&p, "Two"));
    assert!((a.y - b.y).abs() < 1.0 && b.x > a.x, "{a:?} {b:?}");
    assert_eq!(p.lines.len(), 1, "a hint draws no line");
    let p = placed(&src("Lay_L(a, b)"));
    assert!(at(&p, "Two").x < at(&p, "One").x);
    let p = placed(&src("Lay_D(a, b)"));
    assert!(at(&p, "Two").y > at(&p, "One").y + 40.0);
    let p = placed(&src("Lay_Up(a, b)"));
    assert!(at(&p, "Two").y < at(&p, "One").y - 40.0);
    let near =
        at(&placed(&src("Lay_D(a, b)")), "Two").y - at(&placed(&src("Lay_D(a, b)")), "One").y;
    let far = {
        let p = placed(&src("Lay_Distance(a, b, 2)"));
        at(&p, "Two").y - at(&p, "One").y
    };
    assert!(far > near + 60.0, "{near} {far}");
    assert!(matches!(
        c4(&src("Lay_Distance(a, b, 2)")).lays[0].kind,
        c4::LayKind::Distance(2)
    ));
    assert!(error(&src("Lay_R(a, nowhere)"))
        .1
        .contains("`nowhere` is not an element"));
}

#[test]
fn c4_tags_shapes_shadows_sprites_and_links() {
    let src = "C4Container
  AddElementTag(\"warm\", $bgColor=\"#aa3300\", $legendText=\"warm thing\")
  AddElementTag(\"edged\", $borderColor=\"#00aa00\", $shape=EightSidedShape(), $shadowing=\"true\")
  AddElementTag(\"soft\", $shape=RoundedBoxShape(), $techn=\"Tagged tech\")
  AddRelTag(\"async\", $lineStyle=DashedLine(), $lineColor=\"#0055aa\", $legendText=\"async call\")
  AddRelTag(\"heavy\", $lineStyle=BoldLine())
  AddBoundaryTag(\"zone\", $borderColor=\"#663399\", $borderStyle=SolidLine())
  Boundary(z, \"Zone\", $tags=\"zone\") {
    Container(a, \"Both tags\", $tags=\"warm+edged\", $sprite=\"img:https://example.org/x.png\")
    Container(b, \"Rounded\", $tags=\"soft\", $link=\"https://example.org/b\")
  }
  Container(c, \"Plain\")
  Rel(a, b, \"calls\", $tags=\"async\")
  Rel(b, c, \"pushes\", $tags=\"heavy\")
  SHOW_LEGEND()
";
    let p = placed(src);
    // Two tags combine: one's fill, the other's border and shape.
    let octagon = p
        .shapes
        .iter()
        .find(|s| matches!(&s.kind, ShapeKind::Polygon(v) if v.len() == 8) && s.stroke.is_some())
        .expect("an eight-sided shape");
    assert_eq!(octagon.fill, Some(Tone::Rgb(0xaa, 0x33, 0, 255)));
    assert_eq!(octagon.stroke, Some(Tone::Rgb(0, 0xaa, 0, 255)));
    // Its shadow sits under it, see-through.
    assert!(p
        .shapes
        .iter()
        .any(|s| matches!(s.fill, Some(Tone::Rgb(0, 0, 0, a)) if a < 80)));
    // The rounded box, and the tag's technology on its kind line (the
    // legend hides the kind itself).
    assert!(p.shapes.iter().any(
        |s| matches!(s.kind, ShapeKind::Rect { radius, .. } if radius > 12.0) && s.fill.is_some()
    ));
    assert!(p.texts.iter().any(|t| t.text == "[Tagged tech]"));
    assert!(!p.texts.iter().any(|t| t.text.starts_with("[Container")));
    // The sprite is a neutral glyph; nothing of its address or the link
    // is drawn or exported.
    assert!(p
        .shapes
        .iter()
        .any(|s| matches!(&s.kind, ShapeKind::Polyline(v) if v.len() == 5)));
    let s = svg(src).unwrap();
    assert!(!s.contains("example.org"));
    // Line styles from relationship tags.
    let dash = p
        .line_styles
        .iter()
        .find(|(i, _)| *i == 0)
        .map(|(_, s)| s.dash);
    assert!(matches!(dash, Some(Some(_))), "{:?}", p.line_styles);
    let bold = p
        .line_styles
        .iter()
        .find(|(i, _)| *i == 1)
        .map(|(_, s)| s.width);
    assert_eq!(bold, Some(Some(2.4)));
    assert_eq!(p.lines[0].color, Some(Tone::Rgb(0, 0x55, 0xaa, 255)));
    // The boundary tag's solid border in its colour.
    assert!(p
        .shapes
        .iter()
        .any(|s| s.back && !s.dashed && s.stroke == Some(Tone::Rgb(0x66, 0x33, 0x99, 255))));
    // The legend: its title, the kinds used and the tags' names.
    for want in [
        "Legend",
        "container",
        "boundary",
        "warm thing",
        "async call",
        "soft",
    ] {
        assert!(p.texts.iter().any(|t| t.text == want), "{want}");
    }
    let c = c4(src);
    assert_eq!(c.elements[0].tags, ["warm", "edged"]);
    assert_eq!(c.skipped, 0);
}

#[test]
fn c4_settings_from_the_front_matter() {
    let src = "---
config:
  c4:
    person_bg_color: \"#5b2a86\"
    external_system_border_color: \"#ff0000\"
    personFontSize: 21
    messageFontSize: 18
    c4ShapeInRow: 2
    wrap: false
    width: 260
    diagramMarginX: 40
    diagramMarginY: 30
---
C4Context
  Person(p, \"Pat\", \"A description long enough that it would wrap onto several lines.\")
  System_Ext(x, \"Outside\")
  System(s1, \"S1\")
  System(s2, \"S2\")
  System(s3, \"S3\")
  Rel(p, x, \"talks to\")
";
    let c = c4(src);
    assert_eq!(c.shape_in_row, 2);
    assert!(!c.settings.wrap);
    let p = placed(src);
    assert!(p
        .shapes
        .iter()
        .any(|s| s.fill == Some(Tone::Rgb(0x5b, 0x2a, 0x86, 255))));
    assert!(p
        .shapes
        .iter()
        .any(|s| s.stroke == Some(Tone::Rgb(255, 0, 0, 255))));
    let name = p.texts.iter().find(|t| t.text == "Pat").unwrap();
    assert!((name.size - 1.5).abs() < 0.01, "{}", name.size);
    let message = p.texts.iter().find(|t| t.text == "talks to").unwrap();
    assert!((message.size - 0.85 * 1.5).abs() < 0.01);
    assert!(p
        .texts
        .iter()
        .any(|t| t.text.starts_with("A description long enough") && !t.text.contains('\n')));
    // Free shapes wrap two to a row; margins add room.
    let rows: HashSet<i32> = ["S1", "S2", "S3"]
        .iter()
        .map(|n| at(&p, n).y.round() as i32)
        .collect();
    assert_eq!(rows.len(), 2);
    let leftmost = p
        .texts
        .iter()
        .map(|t| t.center.x - estimate(&t.text).x * t.size / 2.0)
        .fold(f32::INFINITY, f32::min);
    assert!(leftmost > 40.0, "{leftmost}");
    // `width` is the least width of a shape.
    let boxes = shape_boxes(&p);
    assert!(
        boxes.iter().all(|r| r.width() >= 259.0 || r.width() < 60.0),
        "{boxes:?}"
    );
}

#[test]
fn c4_sketch_and_author_text_on_the_page() {
    let (_, p) = prepare(
        "C4Context\n  LAYOUT_AS_SKETCH()\n  System(a, \"A\")\n",
        &estimate,
    );
    assert!(p.unwrap().sketch, "the shared step keeps the sketch look");
    let (_, p) = prepare("C4Context\n  System(a, \"A\")\n", &estimate);
    assert!(!p.unwrap().sketch);
    // A boundary title in an author's colour stands on a ground, so on
    // screen it is shifted until it reads; exports keep the colour.
    let src = "C4Context\n  System_Boundary(b, \"Coloured\") {\n    System(a, \"A\")\n  }\n  UpdateBoundaryStyle(b, $fontColor=\"#1d3557\")\n";
    let p = placed(src);
    let t = p.texts.iter().find(|t| t.text == "Coloured").unwrap();
    assert!(t.ground);
    assert_eq!(t.color, Some(Tone::Rgb(0x1d, 0x35, 0x57, 255)));
    let measure = |t: &str, s: f32| estimate(t) * s;
    let light = paint::primitives(&p, &paint::Palette::light(), &measure);
    let ink = light
        .iter()
        .find_map(|q| match &q.kind {
            paint::PrimKind::Text { text, .. } if text == "Coloured" => q.fill,
            _ => None,
        })
        .unwrap();
    assert_eq!(ink, [0x1d, 0x35, 0x57, 255], "exports keep it as written");
}

#[test]
fn bold_text_is_measured_bold() {
    // C4 names and boundary titles, architecture group titles and block
    // container titles are drawn bold: their boxes fit the bold width.
    let (_, p) = prepare(
        "C4Context\n  System(a, \"Averyveryverylongsystemname\")\n",
        &wide_bold,
    );
    let p = p.unwrap();
    let need = wide_bold(&label::bold("Averyveryverylongsystemname")).x;
    let body = shape_boxes(&p)
        .into_iter()
        .map(|r| r.width())
        .fold(0.0, f32::max);
    assert!(body >= need, "{body} < {need}");
    let (_, p) = prepare(
        "architecture-beta\n  group g(cloud)[Averyveryverylonggrouptitle]\n  service s(server)[S] in g\n",
        &wide_bold,
    );
    let p = p.unwrap();
    let group = p
        .boxes
        .iter()
        .find(|b| b.kind == BoxKind::Group)
        .unwrap()
        .rect;
    let need = wide_bold(&label::bold("Averyveryverylonggrouptitle")).x * 0.95;
    assert!(group.width() >= need, "{} < {need}", group.width());
    let (_, p) = prepare(
        "block-beta\n  block:g[\"Averyveryverylongcontainertitle\"]\n    a\n  end\n",
        &wide_bold,
    );
    let p = p.unwrap();
    let group = p
        .boxes
        .iter()
        .find(|b| b.kind == BoxKind::Group)
        .unwrap()
        .rect;
    let need = wide_bold(&label::bold("Averyveryverylongcontainertitle")).x * 0.9;
    assert!(group.width() >= need, "{} < {need}", group.width());
}

/// Whether any line runs through a block it does not join.
fn links_cross_blocks(p: &Placed) -> Option<String> {
    let blocks = shape_boxes(p);
    let groups: Vec<Rect> = p
        .boxes
        .iter()
        .filter(|b| b.kind == BoxKind::Group)
        .map(|b| b.rect)
        .collect();
    for (i, l) in p.lines.iter().enumerate() {
        let (first, last) = (l.points[0], *l.points.last().unwrap());
        let ends = |r: &Rect| r.expand(2.0).contains(first) || r.expand(2.0).contains(last);
        let solid: Vec<Rect> = blocks
            .iter()
            .chain(&groups)
            .copied()
            .filter(|r| !ends(r))
            .collect();
        for w in l.points.windows(2) {
            let steps = ((w[1] - w[0]).length() / 2.0).ceil().max(1.0) as usize;
            for k in 0..=steps {
                let q = w[0] + (w[1] - w[0]) * (k as f32 / steps as f32);
                if let Some(r) = solid.iter().find(|r| r.shrink(1.5).contains(q)) {
                    return Some(format!("line {i} at {q:?} runs through {r:?}"));
                }
            }
        }
    }
    None
}

#[test]
fn block_links_never_run_through_other_blocks() {
    for (name, source, _) in STRUCTURE {
        if !name.starts_with("block") {
            continue;
        }
        let p = placed(source);
        assert_eq!(links_cross_blocks(&p), None, "{name}");
        // Every line is made of level and upright runs, or is one straight
        // segment.
        for l in &p.lines {
            if l.points.len() > 2 {
                for w in l.points.windows(2) {
                    assert!(
                        (w[0].x - w[1].x).abs() < 0.5 || (w[0].y - w[1].y).abs() < 0.5,
                        "{name}: {:?}",
                        l.points
                    );
                }
            }
        }
    }
    // Dense grids with links between far corners, in many arrangements.
    let mut rng = Rng(0xb10c_5eed);
    for round in 0..24 {
        let cols = 3 + (round % 3);
        let mut src = format!("block-beta\n  columns {cols}\n");
        let count = cols * 3;
        for i in 0..count {
            if rng.next() % 5 == 0 {
                src.push_str("  space\n");
            } else {
                src.push_str(&format!("  n{i}[\"Block {i}\"]\n"));
            }
        }
        for _ in 0..4 {
            let (x, y) = (rng.next() as usize % count, rng.next() as usize % count);
            if x != y && src.contains(&format!("n{x}[")) && src.contains(&format!("n{y}[")) {
                src.push_str(&format!("  n{x} --> n{y}\n"));
            }
        }
        let p = placed(&src);
        assert_eq!(links_cross_blocks(&p), None, "{src}");
    }
}

#[test]
fn block_padding_setting_spaces_the_blocks() {
    let gap = |src: &str| {
        let p = placed(src);
        at(&p, "B").x - at(&p, "A").x
    };
    let plain = gap("block-beta\n  A B\n");
    let wide = gap("---\nconfig:\n  block:\n    padding: 30\n---\nblock-beta\n  A B\n");
    assert!(wide > plain + 30.0, "{plain} {wide}");
    assert!(
        (blocks("---\nconfig:\n  block:\n    padding: 30\n---\nblock-beta\n  A\n").gap - 60.0)
            .abs()
            < 0.01
    );
}

#[test]
fn architecture_icon_text_settings_and_theme_variables() {
    let a = arch("architecture-beta\n  service api \"API\"[Gateway]\n  service db(database)[DB]\n  api:R --> L:db\n");
    assert_eq!(a.nodes[0].icon_text.as_deref(), Some("API"));
    let p = placed("architecture-beta\n  service api \"API\"[Gateway]\n");
    let t = p.texts.iter().find(|t| t.text == "API").unwrap();
    assert!(t.strong);
    // In its tile.
    let tile = p.shapes.iter().find_map(|s| match s.kind {
        ShapeKind::Rect { rect, radius } if radius > 10.0 => Some(rect),
        _ => None,
    });
    assert!(tile.unwrap().contains(t.center));
    assert!(error("architecture-beta\n  service api \"API[Gateway]\n")
        .1
        .contains("never closed"));
    // Settings: icon size, type size, spacing.
    let src =
        "architecture-beta\n  service a(server)[Alpha]\n  service b(server)[Beta]\n  a:R --> L:b\n";
    let tile_of = |p: &Placed| {
        p.shapes
            .iter()
            .find_map(|s| match s.kind {
                ShapeKind::Rect { rect, radius } if radius > 10.0 => Some(rect.width()),
                _ => None,
            })
            .unwrap()
    };
    let plain = placed(src);
    let styled = placed(&format!("---\nconfig:\n  architecture:\n    iconSize: 120\n    fontSize: 24\n    nodeSeparation: 150\n---\n{src}"));
    assert!((tile_of(&plain) - 60.0).abs() < 0.5);
    assert!((tile_of(&styled) - 90.0).abs() < 0.5);
    let size = |p: &Placed| p.texts.iter().find(|t| t.text == "Alpha").unwrap().size;
    assert!(size(&styled) > size(&plain) * 1.4);
    let apart = |p: &Placed| at(p, "Beta").x - at(p, "Alpha").x;
    assert!(apart(&styled) > apart(&plain) + 60.0);
    let longer = placed(&format!("---\nconfig:\n  architecture:\n    idealEdgeLengthMultiplier: 3\n    randomize: true\n    seed: 7\n---\n{src}"));
    assert!(apart(&longer) > apart(&plain) + 40.0);
    // Theme variables: edge colour and width, arrow heads of their own,
    // group borders.
    let themed = placed(&format!("---\nconfig:\n  themeVariables:\n    archEdgeColor: \"#2f7d5b\"\n    archEdgeArrowColor: \"#c2410c\"\n    archEdgeWidth: 3\n    archGroupBorderColor: \"#123456\"\n    archGroupBorderWidth: 2\n---\narchitecture-beta\n  group g[G]\n  service a(server)[Alpha] in g\n  service b(server)[Beta]\n  a:R --> L:b\n"));
    assert_eq!(
        themed.lines[0].color,
        Some(Tone::Rgb(0x2f, 0x7d, 0x5b, 255))
    );
    assert!(!themed.lines[0].arrow_end, "its own head instead");
    assert!(themed
        .shapes
        .iter()
        .any(|s| s.fill == Some(Tone::Rgb(0xc2, 0x41, 0x0c, 255))));
    assert!(themed.line_styles.iter().any(|(_, s)| s.width == Some(3.0)));
    assert!(themed.shapes.iter().any(|s| s.dashed
        && s.stroke == Some(Tone::Rgb(0x12, 0x34, 0x56, 255))
        && (s.width - 2.0).abs() < 0.01));
}

#[test]
fn architecture_documented_grid_layout_lines_up() {
    // The docs' grid of three groups, each a row, columns aligned.
    let src = "architecture-beta
    group sources(cloud)[Sources]
        service src_a(server)[Source A] in sources
        service src_b(server)[Source B] in sources
        service src_c(server)[Source C] in sources
    group storage(database)[Storage]
        service db_one(database)[DB One] in storage
        service db_two(database)[DB Two] in storage
        service db_three(database)[DB Three] in storage
    src_a:B --> T:db_one
    src_b:B --> T:db_two
    src_c:B --> T:db_three
    align row src_a src_b src_c
    align row db_one db_two db_three
";
    let p = placed(src);
    let ys = |names: &[&str]| -> HashSet<i32> {
        names.iter().map(|n| at(&p, n).y.round() as i32).collect()
    };
    assert_eq!(ys(&["Source A", "Source B", "Source C"]).len(), 1);
    assert_eq!(ys(&["DB One", "DB Two", "DB Three"]).len(), 1);
    assert!(at(&p, "DB One").y > at(&p, "Source A").y);
    for (a, b) in [
        ("Source A", "DB One"),
        ("Source B", "DB Two"),
        ("Source C", "DB Three"),
    ] {
        assert!((at(&p, a).x - at(&p, b).x).abs() < 1.0, "{a} over {b}");
    }
}

#[test]
fn packet_settings_and_theme_variables() {
    let p = packet(PACKET_STYLED);
    assert_eq!(p.bits_per_row, 16);
    assert_eq!(p.look.row_height, Some(38.0));
    assert_eq!(p.look.bit_width, Some(30.0));
    assert_eq!(p.look.padding, Some(Vec2::new(4.0, 6.0)));
    assert_eq!(p.look.fill_color, Some([0xff, 0xf3, 0xd6]));
    let d = placed(PACKET_STYLED);
    let fields = rects_of(&d);
    // Each field leaves `paddingX` to its neighbour and is `rowHeight` tall.
    let first = fields[0];
    assert!((first.height() - 38.0).abs() < 0.5);
    assert!(
        (first.width() - (6.0 * 30.0 - 4.0)).abs() < 0.5,
        "{first:?}"
    );
    assert!((fields[1].left() - first.right() - 4.0).abs() < 0.5);
    // Rows `paddingY` apart.
    assert!((fields[2].top() - first.bottom() - 6.0).abs() < 0.5);
    assert!(d
        .shapes
        .iter()
        .any(|s| s.fill == Some(Tone::Rgb(0xff, 0xf3, 0xd6, 255))));
    let label = d.texts.iter().find(|t| t.text == "Opcode").unwrap();
    assert_eq!(label.color, Some(Tone::Rgb(0x5a, 0x3a, 0, 255)));
    // The front matter title in the theme's title colour.
    let title = d
        .texts
        .iter()
        .find(|t| t.text == "Instruction word")
        .unwrap();
    assert_eq!(title.color, Some(Tone::Rgb(0x8a, 0x5a, 0, 255)));
    assert!(title.ground);
    // A short row has room for its label only.
    let short = placed("---\nconfig:\n  packet:\n    rowHeight: 20\n---\npacket\n  0-7: \"A\"\n");
    assert!(!short.texts.iter().any(|t| t.text == "0–7"));
    // The older spelling anywhere in the front matter still works.
    assert_eq!(
        packet("---\nbitsPerRow: 8\n---\npacket\n  0-7: \"A\"\n").bits_per_row,
        8
    );
}

#[test]
fn themes_reach_the_structure_types() {
    for body in [
        "block-beta\n  a b\n",
        "packet\n  0-7: \"A\"\n",
        "architecture-beta\n  service a(server)[A]\n",
    ] {
        let (_, p) = prepare(
            &format!("---\nconfig:\n  theme: forest\n---\n{body}"),
            &estimate,
        );
        assert!(p.unwrap().theme.is_some(), "{body}");
        let (_, p) = prepare(
            &format!(
                "%%{{init: {{\"themeVariables\": {{\"primaryColor\": \"#ffcc00\"}}}}}}%%\n{body}"
            ),
            &estimate,
        );
        assert!(p.unwrap().theme.is_some(), "{body}");
    }
}

#[test]
fn structure_examples_have_distinct_summaries() {
    // The app finds a drawn diagram by its summary; each example's is its own.
    let mut seen = HashSet::new();
    for (name, source, _) in STRUCTURE {
        assert!(seen.insert(parse(source).summary()), "{name}");
    }
}

#[test]
fn c4_properties_are_drawn_in_their_element() {
    let src = "C4Container\n  SetPropertyHeader(\"Field\", \"Value\")\n  AddProperty(\"Owner\", \"Payments team\")\n  AddProperty(\"Tier\", \"1\", \"critical\")\n  Container(a, \"Payments\", \"Rust\")\n  Container(b, \"Other\")\n";
    let c = c4(src);
    assert_eq!(c.elements[0].properties.len(), 2);
    assert!(
        c.elements[1].properties.is_empty(),
        "rows go to the next element only"
    );
    let p = placed(src);
    for want in ["Field: Value", "Owner: Payments team", "Tier: 1, critical"] {
        assert!(p.texts.iter().any(|t| t.text == want), "{want}");
    }
    assert!(
        p.texts
            .iter()
            .find(|t| t.text == "Field: Value")
            .unwrap()
            .strong
    );
    let p = placed("C4Container\n  WithoutPropertyHeader()\n  AddProperty(\"Owner\", \"Me\")\n  Container(a, \"A\")\n");
    assert!(p.texts.iter().any(|t| t.text == "Owner: Me"));
}
