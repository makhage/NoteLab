//! mm-polish: configuration and themes, formatted labels, the flowchart
//! shape catalogue and edge options, internal links, and each type's newer
//! options.
use super::polish_examples::POLISH;
use super::*;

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
fn placed(source: &str) -> Placed {
    prepare(source, &estimate).1.expect("drawn")
}
fn plain_texts(p: &Placed) -> Vec<String> {
    p.texts.iter().map(|t| label::plain(&t.text)).collect()
}

#[test]
fn every_polish_example_parses_lays_out_and_draws_its_labels() {
    for (name, source, labels) in POLISH {
        let _ = ok(source);
        let p = placed(source);
        let texts = plain_texts(&p);
        for l in labels {
            assert!(
                texts.iter().any(|t| t.contains(l)),
                "{name}: {l} not drawn; {texts:?}"
            );
        }
        for b in &p.boxes {
            assert!(
                b.rect.min.x >= -0.5
                    && b.rect.min.y >= -0.5
                    && b.rect.max.x <= p.size.x + 0.5
                    && b.rect.max.y <= p.size.y + 0.5,
                "{name}: {:?} outside {:?}",
                b.rect,
                p.size
            );
        }
        let s = svg(source).unwrap();
        assert!(s.starts_with("<svg") && !s.contains("NaN") && !s.contains("<script"));
        assert!(
            !s.contains("href") && !s.contains("example.invalid"),
            "{name}"
        );
    }
}

fn flow(source: &str) -> Flow {
    match ok(source) {
        Diagram::Flow(f) => f,
        other => panic!("{other:?}"),
    }
}
fn prims(p: &Placed) -> Vec<paint::Prim> {
    paint::primitives(p, &paint::Palette::light(), &|t, s| estimate(t) * s)
}

// ---------------------------------------------------------------- config

#[test]
fn front_matter_and_directives_are_read_into_settings() {
    let src = "---\ntitle: Plan # a comment\ndisplayMode: compact\nconfig:\n  theme: forest\n  themeVariables:\n    primaryColor: \"#ffcc00\"\n  flowchart: { curve: linear, htmlLabels: false }\n  list:\n    - skipped\n  weird: [1, 2]\n---\n%%{init: {'gantt': {'topAxis': true}, \"look\": \"handDrawn\"}}%%\n%%{\n  initialize: {\n    'sequence': { 'mirrorActors': false }\n  }\n}%%\nflowchart TD\n  A --> B\n";
    let s = read_source(src);
    let c = &s.config;
    assert_eq!(s.title.as_deref(), Some("Plan"));
    assert_eq!(c.get("theme"), Some("forest"));
    assert_eq!(c.get("themeVariables.primaryColor"), Some("#ffcc00"));
    assert_eq!(c.get("flowchart.curve"), Some("linear"));
    assert_eq!(c.get("displayMode"), Some("compact"));
    assert_eq!(c.flag(&["gantt.topAxis"]), Some(true));
    assert_eq!(c.flag(&["sequence.mirrorActors"]), Some(false));
    assert!(config::hand_drawn(c));
    // The header is still found after a directive over several lines.
    assert_eq!(s.header.map(|h| h.1), Some("flowchart TD"));
    // Hostile settings end quickly and stay bounded.
    let mut long = String::from("%%{init: {");
    for i in 0..5000 {
        long.push_str(&format!("'k{i}': {{'a': [1, {{'b': 2}}], 'c': 'x'}}, "));
    }
    long.push_str("}}%%\npie\n  \"A\" : 1\n");
    let t = std::time::Instant::now();
    let s = read_source(&long);
    assert!(s.config.entries().len() <= 256);
    assert!(t.elapsed() < std::time::Duration::from_secs(2));
    // Never a script or anything to run: values are text.
    let s = read_source("%%{init: {'theme': '<script>alert(1)</script>'}}%%\npie\n \"A\": 1\n");
    assert!(config::theme(&s.config, "pie").is_none());
}

#[test]
fn themes_and_theme_variables_change_colours_and_read_on_screen() {
    let forest = placed("---\nconfig:\n  theme: forest\n---\nflowchart LR\n  A --> B\n");
    assert_eq!(forest.theme.as_ref().unwrap().family, paint::Family::Forest);
    let fill = |p: &Placed, pal: &paint::Palette| {
        paint::primitives(p, pal, &|t, s| estimate(t) * s)
            .iter()
            .find(|q| {
                matches!(q.kind, paint::PrimKind::Shape(ShapeKind::Rect { .. }))
                    && q.fill.is_some()
                    && q.stroke.is_some()
            })
            .and_then(|q| q.fill)
            .unwrap()
    };
    assert_eq!(
        fill(&forest, &paint::Palette::light()),
        [205, 228, 152, 255]
    );
    // Written colours in exports; on a dark screen, shifted until the ink
    // reads on them.
    let base = "%%{init: {'theme': 'base', 'themeVariables': {'primaryColor': '#ffd6e8', 'primaryTextColor': '#3b0a24', 'background': '#fff8fb'}}}%%\nflowchart LR\n  A[Brand] --> B\n";
    let p = placed(base);
    assert_eq!(fill(&p, &paint::Palette::light()), [255, 214, 232, 255]);
    // The exported page paints the theme's background.
    assert!(svg(base).unwrap().contains("#fff8fb"));
    super::super::theme::set_dark(true);
    let screen = paint::Palette::current();
    super::super::theme::set_dark(false);
    let on_screen = paint::primitives(&p, &screen, &|t, s| estimate(t) * s);
    let node = on_screen
        .iter()
        .find(|q| {
            matches!(q.kind, paint::PrimKind::Shape(ShapeKind::Rect { .. }))
                && q.fill.is_some()
                && q.stroke.is_some()
        })
        .and_then(|q| q.fill)
        .unwrap();
    let ink = on_screen
        .iter()
        .find_map(|q| match &q.kind {
            paint::PrimKind::Text { text, .. } if text == "Brand" => q.fill,
            _ => None,
        })
        .unwrap();
    let rgb = |c: [u8; 4]| [c[0], c[1], c[2]];
    assert!(
        crate::theme_file::contrast(rgb(ink), rgb(node)) >= 4.5,
        "{ink:?} on {node:?}"
    );
    // A dark theme on light paper paints its own ground.
    let dark = placed("%%{init: {'theme': 'dark'}}%%\nflowchart LR\n  A --> B\n");
    let first = prims(&dark).into_iter().next().unwrap();
    assert!(matches!(
        first.kind,
        paint::PrimKind::Shape(ShapeKind::Rect { .. })
    ));
    assert_eq!(first.fill, Some([30, 32, 37, 255]));
    // Series colours by the kind's own variables.
    let pie = placed("%%{init: {'themeVariables': {'pie1': '#112233', 'pie2': '#445566'}}}%%\npie\n  \"A\" : 1\n  \"B\" : 2\n");
    let wedges: Vec<[u8; 4]> = prims(&pie)
        .iter()
        .filter(|q| matches!(q.kind, paint::PrimKind::Shape(ShapeKind::Wedge { .. })))
        .filter_map(|q| q.fill)
        .collect();
    assert_eq!(
        wedges,
        vec![[0x11, 0x22, 0x33, 255], [0x44, 0x55, 0x66, 255]]
    );
    let git = placed("%%{init: {'themeVariables': {'git0': '#aa0000'}}}%%\ngitGraph\n  commit\n");
    assert!(prims(&git)
        .iter()
        .any(|q| q.stroke == Some([0xaa, 0, 0, 255]) || q.fill == Some([0xaa, 0, 0, 255])));
}

#[test]
fn hand_drawn_strokes_are_sketchy_and_the_same_every_time() {
    let src = "---\nconfig:\n  look: handDrawn\n---\nflowchart LR\n  A[One] --> B([Two])\n";
    let p = placed(src);
    assert!(p.sketch);
    let a = prims(&p);
    let b = prims(&p);
    assert_eq!(format!("{a:?}"), format!("{b:?}"));
    let plain = prims(&placed("flowchart LR\n  A[One] --> B([Two])\n"));
    let lines = |v: &[paint::Prim]| {
        v.iter()
            .filter(|q| matches!(q.kind, paint::PrimKind::Shape(ShapeKind::Polyline(_))))
            .count()
    };
    assert!(
        lines(&a) >= lines(&plain) + 4,
        "{} vs {}",
        lines(&a),
        lines(&plain)
    );
    let s = svg(src).unwrap();
    assert!(!s.contains("NaN"));
}

// ---------------------------------------------------------------- labels

#[test]
fn labels_read_markdown_tags_entities_and_icons() {
    use label::{BOLD, END, ICON, ITALIC};
    assert_eq!(
        clean_label("\"`**Bold** and _it_`\""),
        format!("{BOLD}Bold{BOLD} and {ITALIC}it{ITALIC}")
    );
    // `snake_case` and a lone star stay as written.
    assert_eq!(clean_label("\"`snake_case 5 * 3`\""), "snake_case 5 * 3");
    assert_eq!(clean_label("a<br/>b<BR>c"), "a\nb\nc");
    assert_eq!(
        clean_label("<b>x</b> <em>y</em>"),
        format!("{BOLD}x{BOLD} {ITALIC}y{ITALIC}")
    );
    assert_eq!(
        clean_label("say #quot;hi#quot; #9829; &amp; #35;"),
        "say \"hi\" ♥ & #"
    );
    assert_eq!(
        clean_label("&#x2665; #infin; issue #12 C#;"),
        "♥ ∞ issue #12 C#;"
    );
    // Entities never make control characters or label marks.
    assert_eq!(clean_label("#7; #57344;"), "#7; #57344;");
    assert_eq!(
        clean_label("fa:fa-user Team"),
        format!("{ICON}user{END} Team")
    );
    assert_eq!(clean_label("fab:fa-github"), format!("{ICON}github{END}"));
    assert_eq!(clean_label("ufa:fa-x"), "ufa:fa-x");
    // Marks typed into the source are dropped.
    assert_eq!(clean_label("a\u{E000}b"), "ab");
    // Markdown strings wrap by themselves; `markdownAutoWrap: false` keeps
    // the line.
    let long = "\"`a long markdown label with many words in it to wrap`\"";
    assert!(clean_label(long).contains('\n'));
    let d = parse("---\nconfig:\n  markdownAutoWrap: false\n---\nflowchart LR\n  A[\"`a long markdown label with many words in it to wrap`\"]\n");
    let Diagram::Flow(f) = d else { panic!() };
    assert!(!f.nodes[0].label.contains('\n'));
    // Plain text, wrapping and cutting understand the marks.
    assert_eq!(label::plain(&clean_label("**x** fa:fa-cog y")), "**x**  y");
    assert_eq!(
        label::visible_len(&format!("{BOLD}ab{BOLD}{ICON}cog{END}")),
        4
    );
    let cut = label::cut(format!("abc{ICON}user{END}"), 5);
    assert_eq!(cut, "abc");
    // Measured run by run: bold and an icon make a label wider.
    let plain_w = estimate("Bold").x;
    assert!(estimate(&clean_label("<b>Bold</b>")).x > plain_w);
    assert!(estimate(&clean_label("fa:fa-cog Bold")).x > plain_w + FONT);
}

#[test]
fn formatted_labels_draw_run_by_run_with_icons_as_shapes() {
    let p = placed("flowchart LR\n  A[\"`**Ship** it fa:fa-check`\"]\n");
    let all = prims(&p);
    let runs: Vec<(String, bool, bool)> = all
        .iter()
        .filter_map(|q| match &q.kind {
            paint::PrimKind::Text {
                text, bold, italic, ..
            } => Some((text.clone(), *bold, *italic)),
            _ => None,
        })
        .collect();
    assert_eq!(
        runs,
        vec![("Ship".into(), true, false), ("it".into(), false, false)]
    );
    // The check icon is a stroked line in the text's colour.
    assert!(all.iter().any(
        |q| matches!(&q.kind, paint::PrimKind::Shape(ShapeKind::Polyline(pts)) if pts.len() == 3)
    ));
    // The runs sit side by side, left to right.
    let xs: Vec<f32> = all
        .iter()
        .filter_map(|q| match &q.kind {
            paint::PrimKind::Text { center, .. } => Some(center.x),
            _ => None,
        })
        .collect();
    assert!(xs[0] < xs[1]);
    let s = svg("flowchart LR\n  A[\"`**Ship** it`\"]\n").unwrap();
    assert!(s.contains("font-weight=\"bold\">") && s.contains(">Ship<") && s.contains(">it<"));
    // Every type gets formatting through the shared helpers.
    let seq = placed("sequenceDiagram\n  A->>B: <b>loud</b> #9829;\n");
    assert!(plain_texts(&seq).iter().any(|t| t == "loud ♥"));
    // Unknown icons draw a neutral glyph; known ones their own.
    assert!(
        icons::known("fa:fa-user") && icons::known("database") && !icons::known("fab:fa-github")
    );
    assert!(!icons::glyph(
        "fa:nothing-here",
        Rect::from_min_size(Pos2::ZERO, Vec2::splat(20.0))
    )
    .is_empty());
}

#[test]
fn exported_svg_measures_text_with_helvetica() {
    assert!((label::helvetica("Hello", 10.0, false) - 22.78).abs() < 0.01);
    assert!(label::helvetica("Hello", 10.0, true) > label::helvetica("Hello", 10.0, false));
    // Each exported box holds its label at the exported font's widths.
    for (name, source, _) in super::examples::ALL.iter().chain(POLISH.iter()) {
        let (_, p) = prepare(source, &label::svg_measure);
        let p = p.unwrap();
        for b in p
            .boxes
            .iter()
            .filter(|b| matches!(b.kind, BoxKind::Node(_)))
        {
            for t in p
                .texts
                .iter()
                .filter(|t| b.rect.contains(t.center) && t.size <= 1.0)
            {
                let w = label::svg_measure(&t.text).x * t.size;
                assert!(
                    w <= b.rect.width() + 1.0,
                    "{name}: {:?} ({w}) wider than {:?}",
                    t.text,
                    b.rect
                );
            }
        }
    }
    let s = svg(super::examples::FLOW).unwrap();
    assert!(s.contains("font-family=\"Helvetica, Arial"));
}

#[test]
fn styled_faces_are_picked_or_simulated() {
    let none = paint::Faces::default();
    assert_eq!(
        none.pick(true, false),
        (egui::FontFamily::Proportional, true, false)
    );
    assert_eq!(
        none.pick(true, true),
        (egui::FontFamily::Proportional, true, true)
    );
    let all = paint::Faces {
        bold: true,
        italic: true,
        bold_italic: true,
        base: None,
    };
    let named = |n: &str| egui::FontFamily::Name(n.into());
    assert_eq!(
        all.pick(true, false),
        (named(super::super::fonts::BOLD), false, false)
    );
    assert_eq!(
        all.pick(false, true),
        (named(super::super::fonts::ITALIC), false, false)
    );
    assert_eq!(
        all.pick(true, true),
        (named(super::super::fonts::BOLD_ITALIC), false, false)
    );
    let bold_only = paint::Faces {
        bold: true,
        ..Default::default()
    };
    assert_eq!(
        bold_only.pick(true, true),
        (named(super::super::fonts::BOLD), false, true)
    );
    assert_eq!(
        bold_only.pick(false, false),
        (egui::FontFamily::Proportional, false, false)
    );
}

// ---------------------------------------------------------------- flowcharts

#[test]
fn every_documented_shape_name_and_alias_is_known() {
    const NAMES: &str = "bang browser bucket notch-rect card notched-rectangle cloud hourglass collate bolt com-link lightning-bolt brace brace-l comment brace-r braces console lean-r in-out lean-right lean-l lean-left out-in datastore data-store cyl cylinder database db diam decision diamond question delay half-rounded-rectangle h-cyl das horizontal-cylinder lin-cyl disk lined-cylinder curv-trap curved-trapezoid display div-rect div-proc divided-process divided-rectangle doc document rounded event tri extract triangle folder directory fork join win-pane internal-storage window-pane f-circ filled-circle junction lin-doc lined-document lin-rect lin-proc lined-process lined-rectangle shaded-process notch-pent loop-limit notched-pentagon flip-tri flipped-triangle manual-file sl-rect manual-input sloped-rectangle trap-t inv-trapezoid manual trapezoid-top docs documents st-doc stacked-document st-rect processes procs stacked-rectangle odd flag paper-tape person hex hexagon prepare trap-b priority trapezoid trapezoid-bottom rect proc process rectangle circle circ sm-circ small-circle start dbl-circ double-circle fr-circ framed-circle stop bow-rect bow-tie-rectangle stored-data fr-rect framed-rectangle subproc subprocess subroutine cross-circ crossed-circle summary tag-doc tagged-document tag-rect tag-proc tagged-process tagged-rectangle stadium pill terminal text";
    for n in NAMES.split_whitespace() {
        assert!(shapes::named(n).is_some(), "{n}");
    }
    // Each new shape draws, fits its label and keeps its box in the drawing.
    let p = placed(super::polish_examples::SHAPES);
    assert!(p.shapes.len() > 60, "{}", p.shapes.len());
    let f = flow(super::polish_examples::SHAPES);
    assert_eq!(
        f.nodes.iter().find(|n| n.id == "c5").unwrap().variant,
        Variant::SmallCircle
    );
    assert_eq!(
        f.nodes.iter().find(|n| n.id == "c6").unwrap().variant,
        Variant::FramedCircle
    );
    assert_eq!(
        f.nodes.iter().find(|n| n.id == "i5").unwrap().variant,
        Variant::Flag
    );
    assert_eq!(
        f.nodes.iter().find(|n| n.id == "g4").unwrap().variant,
        Variant::PaperTape
    );
    // Junctions and bars show no label.
    assert!(!plain_texts(&p).iter().any(|t| t == "c5" || t == "d1"));
}

#[test]
fn link_styles_edge_ids_ends_lengths_and_outlines() {
    let f = flow(super::polish_examples::STYLES);
    let e = &f.edges;
    assert_eq!(e[0].id.as_deref(), Some("e1"));
    assert!(e[0].look.outline.flow.is_some_and(|v| v > 0.0));
    assert_eq!((e[1].start, e[1].end), (Mark::Arrow, Mark::Arrow));
    assert!(e[1].both);
    assert_eq!((e[2].start, e[2].end), (Mark::Circle, Mark::Circle));
    assert_eq!((e[3].start, e[3].end), (Mark::Cross, Mark::Cross));
    assert_eq!(e[3].look.color, Some([0xd0, 0x50, 0x2a]));
    assert_eq!(e[3].look.outline.width, Some(3.0));
    assert_eq!(e[4].len, 2);
    assert_eq!(e[5].look.outline.dash, Some((3.0, 3.0)));
    assert_eq!(f.curve, Curve::Linear);
    // Edge lengths of every documented kind.
    let lens = flow("flowchart TD\n A---B\n A----C\n A-->D\n A--->E\n A-.->F\n A-..->G\n A===H\n A====>I\n A-- t --->J\n");
    let got: Vec<usize> = lens.edges.iter().map(|e| e.len).collect();
    assert_eq!(got, vec![1, 2, 1, 2, 1, 2, 1, 3, 2]);
    // `default` styles every edge; an index styles one.
    let d = flow("flowchart LR\n A-->B-->C\n linkStyle default stroke:#ff0000\n linkStyle 1 stroke:#00ff00\n");
    assert_eq!(d.edges[0].look.color, Some([255, 0, 0]));
    assert_eq!(d.edges[1].look.color, Some([0, 255, 0]));
    // Nodes: stroke width and dashes; classes on subgraphs; `default`.
    assert_eq!(
        f.nodes.iter().find(|n| n.id == "E").unwrap().outline.width,
        Some(4.0)
    );
    assert_eq!(
        f.nodes.iter().find(|n| n.id == "F").unwrap().outline.dash,
        Some((6.0, 4.0))
    );
    assert_eq!(f.groups[0].colors.fill, Some([0xff, 0xe1, 0xd6]));
    assert_eq!(
        f.nodes.iter().find(|n| n.id == "C").unwrap().colors.fill,
        Some([0xee, 0xf6, 0xff])
    );
    // Drawn: the styles reach the primitives.
    let p = placed(super::polish_examples::STYLES);
    let all = prims(&p);
    assert!(all
        .iter()
        .any(|q| q.flow > 0.0 && q.dash == Some((9.0, 5.0))));
    assert!(all.iter().any(|q| q.dash == Some((3.0, 3.0))));
    assert!(all.iter().any(|q| matches!(
        q.kind,
        paint::PrimKind::Shape(ShapeKind::Ellipse { .. })
    ) && q.stroke.is_none()));
    assert!(all.iter().any(|q| (q.width - 4.0).abs() < 0.01));
    // The linear curve: every line is made of straight runs between its
    // waypoints (few points).
    assert!(
        p.lines.iter().all(|l| l.points.len() <= 8),
        "{:?}",
        p.lines.iter().map(|l| l.points.len()).collect::<Vec<_>>()
    );
    // An edge's own curve wins.
    let c = flow("flowchart LR\n A e1@--> B\n e1@{ curve: step }\n");
    assert_eq!(
        c.edges[0].look.curve,
        Some(Curve::Named(curves::Kind::Step))
    );
    assert_eq!(c.nodes.len(), 2, "an edge id is not a node");
}

#[test]
fn icon_and_image_nodes_and_icons_in_labels() {
    let f = flow(super::polish_examples::ICONS);
    let u = f.nodes.iter().find(|n| n.id == "U").unwrap();
    assert_eq!(u.variant, Variant::Icon);
    let m = u.media.as_ref().unwrap();
    assert_eq!(
        (m.icon.as_deref(), m.form.as_deref()),
        (Some("fa:user"), Some("circle"))
    );
    assert_eq!(u.label, "Visitor");
    let img = f.nodes.iter().find(|n| n.id == "P").unwrap();
    assert_eq!(img.variant, Variant::Image);
    assert_eq!(img.media.as_ref().unwrap().size, Vec2::new(90.0, 60.0));
    let p = placed(super::polish_examples::ICONS);
    // An unknown icon without a label shows its name.
    assert!(plain_texts(&p).iter().any(|t| t == "github"));
    // Nothing remote: the image's address is not kept or exported.
    let s = svg(super::polish_examples::ICONS).unwrap();
    assert!(!s.contains("example.invalid") && !s.contains("<image"));
}

#[test]
fn internal_link_nodes_become_link_areas() {
    let p = placed(super::polish_examples::LINKS);
    let targets: Vec<&str> = p.links.iter().map(|l| l.target.as_str()).collect();
    assert_eq!(targets, vec!["Overview", "Roadmap"]);
    for l in &p.links {
        assert!(p.boxes.iter().any(|b| b.rect == l.rect));
    }
    // `:::internal-link` works too; exports stay link-free.
    let q = placed("flowchart LR\n A[Home]:::internal-link --> B\n");
    assert_eq!(q.links.len(), 1);
    let s = svg(super::polish_examples::LINKS).unwrap();
    assert!(!s.contains("<a") && !s.contains("href"));
}

/// Bends of a line: interior points where the direction turns.
fn bends(points: &[Pos2]) -> usize {
    points
        .windows(3)
        .filter(|w| {
            let (a, b) = (w[1] - w[0], w[2] - w[1]);
            (a.x * b.y - a.y * b.x).abs() > 0.05 * a.length() * b.length()
        })
        .count()
}

#[test]
fn straight_chains_have_no_jogs_and_crossings_are_few() {
    for dir in ["TD", "LR"] {
        let p = placed(&format!(
            "flowchart {dir}\n  A[Start] --> B[A much wider middle step] --> C[End] --> D[Done]\n"
        ));
        for l in &p.lines {
            assert_eq!(l.points.len(), 2, "{dir}: {:?}", l.points);
            assert_eq!(bends(&l.points), 0);
        }
        let boxes: Vec<Rect> = p.boxes.iter().map(|b| b.rect).collect();
        let c0 = boxes[0].center();
        for r in &boxes {
            let c = r.center();
            if dir == "TD" {
                assert!((c.x - c0.x).abs() < 0.5, "{dir}: {c:?} vs {c0:?}");
            } else {
                assert!((c.y - c0.y).abs() < 0.5, "{dir}: {c:?} vs {c0:?}");
            }
        }
    }
    // A parent with two children sits over their middle; each child's
    // chain below runs straight.
    let p = placed("flowchart TD\n  P --> L & R\n  L --> L2\n  R --> R2\n");
    let rect = |label: &str| {
        let t = p.texts.iter().find(|t| t.text == label).unwrap();
        p.boxes
            .iter()
            .find(|b| b.rect.contains(t.center))
            .unwrap()
            .rect
    };
    let (pp, l, r) = (rect("P").center(), rect("L").center(), rect("R").center());
    assert!((pp.x - (l.x + r.x) / 2.0).abs() < 1.0);
    assert!((rect("L2").center().x - l.x).abs() < 0.5);
    assert!((rect("R2").center().x - r.x).abs() < 0.5);
    // The dense example: few crossings between drawn edges.
    let p = placed(super::polish_examples::DENSE);
    let segs: Vec<(usize, Pos2, Pos2)> = p
        .lines
        .iter()
        .enumerate()
        .flat_map(|(i, l)| l.points.windows(2).map(move |w| (i, w[0], w[1])))
        .collect();
    let cross = |a: Pos2, b: Pos2, c: Pos2, d: Pos2| {
        let o = |p: Pos2, q: Pos2, r: Pos2| (q - p).x * (r - p).y - (q - p).y * (r - p).x;
        o(a, b, c) * o(a, b, d) < 0.0 && o(c, d, a) * o(c, d, b) < 0.0
    };
    let mut pairs = std::collections::HashSet::new();
    for (i, x) in segs.iter().enumerate() {
        for y in &segs[i + 1..] {
            if x.0 != y.0 && cross(x.1, x.2, y.1, y.2) {
                pairs.insert((x.0.min(y.0), x.0.max(y.0)));
            }
        }
    }
    assert!(pairs.len() <= 3, "{} crossing pairs", pairs.len());
}

#[test]
fn edges_leaving_a_group_keep_clear_of_its_border() {
    let src = "flowchart LR\n  subgraph s [Server]\n    direction LR\n    A[Gateway] --> B[Check]\n    B --> C[Store]\n  end\n  X[Client] --> A\n  C --> X\n  B --> X\n";
    let p = placed(src);
    let groups: Vec<Rect> = p
        .boxes
        .iter()
        .filter(|b| b.kind == BoxKind::Group)
        .map(|b| b.rect)
        .collect();
    for l in &p.lines {
        for w in l.points.windows(2) {
            let (a, b) = (w[0], w[1]);
            if (a - b).length() < 20.0 || (a.y - b.y).abs() > 0.5 {
                continue;
            }
            for g in &groups {
                if a.x.max(b.x) < g.left() || a.x.min(b.x) > g.right() {
                    continue;
                }
                for edge in [g.top(), g.bottom()] {
                    assert!(
                        (a.y - edge).abs() >= 8.0,
                        "a run at {} along the border at {edge}",
                        a.y
                    );
                }
            }
        }
    }
}

// ---------------------------------------------------------------- other types

#[test]
fn er_words_aliases_keys_classes_and_subgraphs() {
    let Diagram::Er(e) = ok(super::polish_examples::ER) else {
        panic!()
    };
    assert_eq!(e.dir, Dir::Right);
    let r0 = &e.relations[0];
    assert_eq!(
        (r0.from_card, r0.to_card, r0.identifying),
        (er::Card::ExactlyOne, er::Card::ZeroOrMore, true)
    );
    let r1 = &e.relations[1];
    assert_eq!(
        (r1.from_card, r1.to_card, r1.identifying),
        (er::Card::OneOrMore, er::Card::OneOrMore, false)
    );
    assert_eq!(e.entities[0].label, "Customer account");
    let order = e.entities.iter().find(|x| x.id == "ORDER").unwrap();
    assert_eq!(order.attributes[1].keys, vec!["PK", "FK"]);
    assert_eq!(order.colors.fill, Some([0xfd, 0xe8, 0xc8]));
    assert_eq!(e.entities[0].colors.stroke, Some([0x2a, 0x6a, 0xd0]));
    for (words, card) in [
        ("zero or one", er::Card::ZeroOrOne),
        ("one or zero", er::Card::ZeroOrOne),
        ("only one", er::Card::ExactlyOne),
        ("1", er::Card::ExactlyOne),
        ("one or more", er::Card::OneOrMore),
        ("one or many", er::Card::OneOrMore),
        ("many(1)", er::Card::OneOrMore),
        ("1+", er::Card::OneOrMore),
        ("zero or more", er::Card::ZeroOrMore),
        ("zero or many", er::Card::ZeroOrMore),
        ("many(0)", er::Card::ZeroOrMore),
        ("0+", er::Card::ZeroOrMore),
    ] {
        let Diagram::Er(x) = ok(&format!("erDiagram\n  A {words} to only one B : r\n")) else {
            panic!()
        };
        assert_eq!(x.relations[0].from_card, card, "{words}");
    }
    let Diagram::Er(g) =
        ok("erDiagram\n  subgraph shop [Shop]\n    A ||--o{ B : has\n  end\n  C\n")
    else {
        panic!()
    };
    assert_eq!(g.groups.len(), 1);
    assert_eq!(g.entities[0].group, Some(0));
    assert_eq!(g.entities[2].group, None);
    let p = placed("erDiagram\n  subgraph shop [Shop]\n    A ||--o{ B : has\n  end\n");
    assert!(p.boxes.iter().any(|b| b.kind == BoxKind::Group));
    let (line, _) = match parse("erDiagram\n  A only one to B\n") {
        Diagram::Error { line, message, .. } => (line, message),
        other => panic!("{other:?}"),
    };
    assert_eq!(line, 2);
}

#[test]
fn gantt_compact_inclusive_today_top_axis_weekday_and_vert() {
    let Diagram::Gantt(g) = ok(super::polish_examples::GANTT) else {
        panic!()
    };
    assert!(g.compact && g.top_axis);
    assert_eq!(g.week_start, 0);
    let task = |l: &str| g.tasks.iter().find(|t| t.label == l).unwrap();
    // `inclusiveEndDates`: the end date's own day counts.
    assert_eq!(task("Research").end - task("Research").start, 5 * 1440);
    assert!(task("Freeze").vert);
    assert_eq!(g.marker.width, Some(3.0));
    assert_eq!(g.marker.color, Some([0x2a, 0x9d, 0x6a]));
    // A milestone sits halfway along its length.
    let Diagram::Gantt(m) = ok("gantt\n  dateFormat YYYY-MM-DD\n  M : milestone, 2025-01-01, 2d\n")
    else {
        panic!()
    };
    assert_eq!(m.tasks[0].start, m.tasks[0].end);
    let Diagram::Gantt(n) = ok("gantt\n  dateFormat YYYY-MM-DD\n  N : 2025-01-01, 2025-01-03\n")
    else {
        panic!()
    };
    assert_eq!(n.tasks[0].end - n.tasks[0].start, 2 * 1440);
    // Compact rows: fewer than one per task.
    let p = placed(super::polish_examples::GANTT);
    let rows: std::collections::BTreeSet<i32> = p
        .shapes
        .iter()
        .filter_map(|s| match s.kind {
            ShapeKind::Rect { rect, radius } if radius == 4.0 => Some(rect.center().y as i32),
            _ => None,
        })
        .collect();
    assert!(rows.len() < 5, "{rows:?}");
    // Dates above and below.
    let mar = plain_texts(&p)
        .iter()
        .filter(|t| t.starts_with("Mar"))
        .count();
    assert!(mar >= 4);
    // `todayMarker off` in the settings; `weekday` too.
    let Diagram::Gantt(o) = ok("---\nconfig:\n  gantt:\n    todayMarker: 'off'\n    weekday: friday\n---\ngantt\n  T : 2025-01-01, 1d\n") else { panic!() };
    assert!(o.today.is_none());
    assert_eq!(o.week_start, 4);
}

#[test]
fn git_labels_types_branches_order_and_parallel_commits() {
    let Diagram::Git(g) = ok(super::polish_examples::GIT) else {
        panic!()
    };
    assert_eq!(g.branches[0].name, "trunk");
    assert!(g.parallel);
    // Generated ids: a number and seven hex digits, the same every time.
    let id = &g.commits[0].id;
    assert!(id.starts_with("0-") && id.len() == 9, "{id}");
    let Diagram::Git(again) = ok(super::polish_examples::GIT) else {
        panic!()
    };
    assert_eq!(again.commits[0].id, *id);
    assert_eq!(
        g.commits
            .iter()
            .filter(|c| c.kind == git::Kind::Highlight)
            .count(),
        1
    );
    assert_eq!(
        g.commits
            .iter()
            .filter(|c| c.kind == git::Kind::Reverse)
            .count(),
        1
    );
    let p = placed(super::polish_examples::GIT);
    // Labels for every commit, turned in a left-to-right graph.
    assert!(plain_texts(&p).iter().any(|t| t == id));
    assert!(!p.text_angles.is_empty());
    // Commits as far from their parents share a step.
    let commit_x: Vec<f32> = p
        .shapes
        .iter()
        .filter_map(|s| match s.kind {
            ShapeKind::Ellipse { center, radius } if radius.x >= 7.5 => Some(center.x),
            _ => None,
        })
        .collect();
    let distinct: std::collections::BTreeSet<i32> = commit_x.iter().map(|x| *x as i32).collect();
    assert!(distinct.len() < commit_x.len(), "{commit_x:?}");
    // Labels and branch names can be hidden.
    let q = placed("%%{init: {'gitGraph': {'showCommitLabel': false, 'showBranches': false}}}%%\ngitGraph\n  commit id: \"one\"\n");
    assert!(!plain_texts(&q).iter().any(|t| t == "one" || t == "main"));
    // Top to bottom and bottom to top keep commits in order along y.
    for (flow, down) in [("TB", true), ("BT", false)] {
        let p = placed(&format!(
            "gitGraph {flow}:\n  commit id: \"a\"\n  commit id: \"b\"\n"
        ));
        let y = |l: &str| p.texts.iter().find(|t| t.text == l).unwrap().center.y;
        assert_eq!(y("a") < y("b"), down, "{flow}");
    }
}

#[test]
fn sequence_types_create_destroy_halves_and_settings() {
    let Diagram::Sequence(s) = ok(super::polish_examples::SEQUENCE) else {
        panic!()
    };
    let kind = |id: &str| s.kinds[s.participants.iter().position(|p| p.0 == id).unwrap()];
    assert_eq!(kind("G"), sequence::Kind::Boundary);
    assert_eq!(kind("C"), sequence::Kind::Control);
    assert_eq!(kind("S"), sequence::Kind::Database);
    assert_eq!(kind("Q"), sequence::Kind::Queue);
    assert_eq!(kind("E"), sequence::Kind::Entity);
    assert_eq!(kind("K"), sequence::Kind::Collections);
    assert_eq!(s.participants[1].1, "Gateway");
    let w = s.participants.iter().position(|p| p.0 == "W").unwrap();
    assert!(s.created[w].is_some() && s.destroyed[w].is_some());
    let halves = s
        .items
        .iter()
        .filter(|i| matches!(i, sequence::Item::Message { half: Some(_), .. }))
        .count();
    assert_eq!(halves, 2);
    assert!(s.items.iter().any(|i| matches!(
        i,
        sequence::Item::Message {
            central: (false, true),
            ..
        }
    )));
    assert!(s.boxes[0].color.is_some_and(|c| c[3] < 60));
    // The created head sits on its message, below the others.
    let p = placed(super::polish_examples::SEQUENCE);
    let head_y = |label: &str| {
        let t = p
            .texts
            .iter()
            .filter(|t| t.text == label)
            .map(|t| t.center.y)
            .fold(f32::MAX, f32::min);
        t
    };
    assert!(head_y("Worker") > head_y("Store") + 100.0);
    // `mirrorActors: false` draws heads once; `showSequenceNumbers`
    // numbers every message.
    let src = "---\nconfig:\n  sequence:\n    mirrorActors: false\n    showSequenceNumbers: true\n---\nsequenceDiagram\n  A->>B: one\n  B->>A: two\n";
    let p = placed(src);
    assert_eq!(p.texts.iter().filter(|t| t.text == "A").count(), 1);
    assert!(p.texts.iter().any(|t| t.text == "2"));
    // Menus of links are read and ignored.
    ok("sequenceDiagram\n  participant A\n  link A: Docs @ https://example.invalid\n  links A: {\"Repo\": \"https://example.invalid\"}\n  A->>A: self\n");
    assert!(matches!(
        parse("sequenceDiagram\n  destroy\n"),
        Diagram::Error { line: 2, .. }
    ));
}

#[test]
fn class_state_mindmap_charts_and_requirement_styles() {
    let Diagram::Class(c) = ok(super::polish_examples::CLASS) else {
        panic!()
    };
    assert_eq!(c.dir, Dir::Right);
    let ledger = c.classes.iter().find(|k| k.id == "Ledger").unwrap();
    assert_eq!(ledger.colors.fill, Some([0xff, 0xf0, 0xd6]));
    assert_eq!(c.classes[0].label, "Account holder");
    let Diagram::State(s) = ok(super::polish_examples::STATE) else {
        panic!()
    };
    assert!(s
        .states
        .iter()
        .any(|x| x.colors.fill == Some([0xff, 0xe0, 0xe0])));
    let Diagram::Mindmap(m) = ok(super::polish_examples::MINDMAP) else {
        panic!()
    };
    assert_eq!(m.nodes[1].icon.as_deref(), Some("fa fa-plane"));
    assert_eq!(
        m.nodes
            .iter()
            .find(|n| n.label.contains("Budget"))
            .unwrap()
            .classes,
        vec!["warm"]
    );
    assert!(placed(super::polish_examples::MINDMAP).shapes.len() > m.nodes.len());
    let Diagram::Quadrant(q) = ok(super::polish_examples::QUADRANT) else {
        panic!()
    };
    assert_eq!(
        (q.points[0].radius, q.points[0].stroke_width),
        (Some(10.0), Some(3.0))
    );
    assert_eq!(q.points[1].stroke, Some([0x0d, 0x47, 0xa1]));
    let Diagram::XyChart(x) = ok(super::polish_examples::XY) else {
        panic!()
    };
    assert!(x.horizontal);
    assert_eq!((x.width, x.height), (Some(520.0), Some(260.0)));
    let Diagram::Sankey(k) = ok(super::polish_examples::SANKEY) else {
        panic!()
    };
    assert!(!k.show_values);
    assert_eq!(k.link_color, charts::LinkColor::Gradient);
    assert!(!plain_texts(&placed(super::polish_examples::SANKEY))
        .iter()
        .any(|t| t.contains("40")));
    let Diagram::Timeline(t) = ok(super::polish_examples::TIMELINE) else {
        panic!()
    };
    assert!(t.single_color);
    let Diagram::Pie(p) = ok("%%{init: {'pie': {'textPosition': 0.4}}}%%\npie\n  \"A\" : 1\n")
    else {
        panic!()
    };
    assert!((p.text_position - 0.4).abs() < 1e-6);
    let Diagram::Requirement(r) = ok("requirementDiagram\n  requirement r1:::hot {\n    id: 1\n  }\n  element e1 {\n  }\n  classDef hot fill:#ffdddd\n  style e1 stroke:#00aa00\n  e1 - satisfies -> r1\n") else { panic!() };
    assert_eq!(r.boxes[0].colors.fill, Some([0xff, 0xdd, 0xdd]));
    assert_eq!(r.boxes[1].colors.stroke, Some([0, 0xaa, 0]));
}

#[test]
fn random_and_mutated_polish_sources_never_panic_and_stay_bounded() {
    let mut seed: u64 = 0x9e37_79b9_7f4a_7c15;
    let mut next = || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };
    const BITS: [&str; 24] = [
        "@{",
        "}",
        "\"`",
        "**",
        "_",
        "<b>",
        "</i>",
        "#quot;",
        "#9829",
        "fa:fa-",
        ":::",
        "linkStyle ",
        "e1@",
        "-->",
        "o--o",
        "x--x",
        "%%{init: {",
        "}%%",
        "---\n",
        "config:\n  theme: ",
        "\n",
        "[",
        "]",
        ";",
    ];
    let start = std::time::Instant::now();
    for round in 0..400 {
        let (_, base, _) = POLISH[round % POLISH.len()];
        let mut s: String = base.to_owned();
        for _ in 0..(next() % 6 + 1) {
            let at = (next() as usize) % (s.len() + 1);
            let mut at = at.min(s.len());
            while !s.is_char_boundary(at) {
                at -= 1;
            }
            if next() % 3 == 0 && at < s.len() {
                let mut end = (at + (next() % 12) as usize).min(s.len());
                while !s.is_char_boundary(end) {
                    end -= 1;
                }
                s.replace_range(at..end, "");
            } else {
                s.insert_str(at, BITS[(next() % BITS.len() as u64) as usize]);
            }
        }
        let (_, p) = prepare(&s, &estimate);
        if let Some(p) = p {
            assert!(p.size.x.is_finite() && p.size.y.is_finite());
            let _ = prims(&p);
        }
        let _ = svg(&s);
    }
    assert!(
        start.elapsed() < std::time::Duration::from_secs(60),
        "{:?}",
        start.elapsed()
    );
}

#[test]
fn translucent_marks_blend_in_gamma_space_as_written() {
    // 50% blue over white shows halfway between them on screen.
    let c = paint::screen_color([0, 0, 255, 128]);
    let over = |src: egui::Color32, dst: [u8; 3]| {
        let a = f32::from(src.a()) / 255.0;
        let ch = |s: u8, d: u8| (f32::from(s) + f32::from(d) * (1.0 - a)).round() as u8;
        [
            ch(src.r(), dst[0]),
            ch(src.g(), dst[1]),
            ch(src.b(), dst[2]),
        ]
    };
    let shown = over(c, [255, 255, 255]);
    for (got, want) in shown.iter().zip([127u8, 127, 255]) {
        assert!((i32::from(*got) - i32::from(want)).abs() <= 1, "{shown:?}");
    }
    // Over black: half the blue, no cyan or yellow shift.
    let shown = over(paint::screen_color([255, 128, 0, 128]), [0, 0, 0]);
    for (got, want) in shown.iter().zip([128u8, 64, 0]) {
        assert!((i32::from(*got) - i32::from(want)).abs() <= 1, "{shown:?}");
    }
    assert_eq!(
        paint::screen_color([10, 20, 30, 255]),
        egui::Color32::from_rgb(10, 20, 30)
    );
    assert_eq!(
        paint::screen_color([10, 20, 30, 0]),
        egui::Color32::TRANSPARENT
    );
}

#[test]
fn the_settings_reader_answers_key_paths_values_and_the_theme() {
    let c = config::read("---\nconfig:\n  theme: neutral\n  kanban:\n    ticketBaseUrl: 'https://x.invalid/#TICKET#'\n  themeVariables:\n    cScale0: '#ff0000'\n  xyChart:\n    width: 700\n    showTitle: false\n---\nkanban\n");
    assert_eq!(c.theme_name(), Some("neutral"));
    assert_eq!(
        c.path("config.kanban.ticketBaseUrl"),
        Some("https://x.invalid/#TICKET#")
    );
    assert_eq!(c.path("themeVariables.cScale0"), Some("#ff0000"));
    assert_eq!(c.value("xyChart.width"), Some(config::Value::Number(700.0)));
    assert_eq!(
        c.value("config.xyChart.showTitle"),
        Some(config::Value::Bool(false))
    );
    assert_eq!(
        c.value("theme"),
        Some(config::Value::Text("neutral".into()))
    );
    assert_eq!(c.value("nothing.here"), None);
}

#[test]
fn same_rank_pairs_sit_beside_their_host_with_a_straight_edge() {
    use layered::{End, Extras, GEdge, GNode, Graph, Style};
    let node = |w: f32| GNode {
        size: Vec2::new(w, 30.0),
        cluster: None,
        shape: Shape::Rect,
        beside: None,
    };
    let edge = |a: usize, b: usize| GEdge {
        from: End::Node(a),
        to: End::Node(b),
        label: None,
    };
    for dir in [Dir::Down, Dir::Right] {
        let g = Graph {
            dir,
            nodes: vec![node(80.0), node(60.0), node(70.0), node(50.0)],
            clusters: Vec::new(),
            // 0 → 1 (to be beside, after), 0 → 2 (below), 1 → 3 (below 1).
            edges: vec![edge(0, 1), edge(0, 2), edge(1, 3)],
            node_gap: 34.0,
            rank_gap: 48.0,
        };
        // Without the pair, 1 lands a rank below 0.
        let plain = layered::layout(&g, Style::Curved);
        let along = |r: Rect| {
            if dir == Dir::Down {
                r.center().y
            } else {
                r.center().x
            }
        };
        let across = |r: Rect| {
            if dir == Dir::Down {
                r.center().x
            } else {
                r.center().y
            }
        };
        assert!(along(plain.nodes[1]) > along(plain.nodes[0]) + 20.0);
        let extras = Extras {
            same_rank: vec![(0, 1, true)],
            ..Default::default()
        };
        let laid = layered::layout_with(&g, Style::Curved, &extras);
        let (a, b) = (laid.nodes[0], laid.nodes[1]);
        assert!((along(a) - along(b)).abs() < 0.5, "{dir:?}: same rank");
        assert!(across(b) > across(a) + 40.0, "{dir:?}: after it");
        // The edge between them is one straight segment, border to border.
        assert_eq!(laid.lines[0].len(), 2);
        // Their other edges still go down the flow.
        assert!(along(laid.nodes[3]) > along(b) + 20.0);
        assert!(along(laid.nodes[2]) > along(a) + 20.0);
        // Before the host when not `after`.
        let left = Extras {
            same_rank: vec![(0, 1, false)],
            ..Default::default()
        };
        let laid = layered::layout_with(&g, Style::Curved, &left);
        assert!(
            across(laid.nodes[1]) < across(laid.nodes[0]) - 40.0,
            "{dir:?}: before it"
        );
        // Pairs that cannot hold are ignored, not a panic.
        let bad = Extras {
            same_rank: vec![(0, 0, true), (9, 1, true), (1, 0, true), (0, 1, true)],
            ..Default::default()
        };
        let _ = layered::layout_with(&g, Style::Orthogonal, &bad);
    }
}

#[test]
fn edges_leaving_a_group_fan_out_without_touching_or_crossing() {
    // Three edges from one node inside a group to three nodes outside, and
    // three entering another group's node.
    let src = "flowchart TD\n  subgraph s1 [Sources]\n    A[Hub]\n    B[Other]\n  end\n  subgraph s2 [Sinks]\n    Z[Drain]\n  end\n  A --> X[Left]\n  A --> Y[Middle]\n  A --> W[Right]\n  B --> X\n  X --> Z\n  Y --> Z\n  W --> Z\n  A --> Z\n";
    let p = placed(src);
    let segs: Vec<(usize, Pos2, Pos2)> = p
        .lines
        .iter()
        .enumerate()
        .flat_map(|(i, l)| l.points.windows(2).map(move |w| (i, w[0], w[1])))
        .collect();
    let o = |p: Pos2, q: Pos2, r: Pos2| (q - p).x * (r - p).y - (q - p).y * (r - p).x;
    let crosses = |a: Pos2, b: Pos2, c: Pos2, d: Pos2| {
        o(a, b, c) * o(a, b, d) < -1e-3 && o(c, d, a) * o(c, d, b) < -1e-3
    };
    // Two segments of different edges lying on each other (parallel, close
    // and overlapping) "share" a run.
    let shares = |a: Pos2, b: Pos2, c: Pos2, d: Pos2| {
        let (u, v) = (b - a, d - c);
        let len = u.length() * v.length();
        if len < 1.0 || (u.x * v.y - u.y * v.x).abs() > 0.02 * len {
            return false;
        }
        let dist = o(a, b, c).abs() / u.length().max(1e-3);
        let t0 = ((c - a).x * u.x + (c - a).y * u.y) / u.length_sq().max(1e-3);
        let t1 = ((d - a).x * u.x + (d - a).y * u.y) / u.length_sq().max(1e-3);
        let overlap = t0.max(t1).min(1.0) - t0.min(t1).max(0.0);
        dist < 3.0 && overlap * u.length() > 6.0
    };
    // Edges from the same node (or into the same node) are the case here.
    let ends: Vec<(Pos2, Pos2)> = p
        .lines
        .iter()
        .map(|l| (l.points[0], l.points[l.points.len() - 1]))
        .collect();
    for (i, x) in segs.iter().enumerate() {
        for y in &segs[i + 1..] {
            if x.0 == y.0 {
                continue;
            }
            let near_end = |q: Pos2| {
                [ends[x.0].0, ends[x.0].1, ends[y.0].0, ends[y.0].1]
                    .iter()
                    .any(|e| (*e - q).length() < 14.0)
            };
            assert!(
                !shares(x.1, x.2, y.1, y.2) || near_end(x.1) && near_end(x.2),
                "edges {} and {} share a run: {:?}-{:?} / {:?}-{:?}",
                x.0,
                y.0,
                x.1,
                x.2,
                y.1,
                y.2
            );
            if crosses(x.1, x.2, y.1, y.2) {
                // Only edges that must cross may.
                let (a, b) = (x.0.min(y.0), x.0.max(y.0));
                assert!(
                    !(ends[a].0 - ends[b].0).length().lt(&1.0),
                    "edges {a} and {b} from one place cross"
                );
            }
        }
    }
}
