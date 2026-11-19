//! mm-charts slice: Kanban, radar, treemap, Venn, Ishikawa, Wardley,
//! Cynefin and tree view parsers, layout invariants, settings, SVG output
//! and hostile input.
use super::charts_examples::{CHARTS, REVIEW};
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
/// A text's box, bold text measured bold.
fn text_box(t: &PlacedText) -> Rect {
    let text = if t.strong {
        label::bold(&t.text)
    } else {
        t.text.clone()
    };
    Rect::from_center_size(t.center, estimate(&text) * t.size)
}
fn find<'a>(p: &'a Placed, text: &str) -> &'a PlacedText {
    p.texts
        .iter()
        .find(|t| t.text == text)
        .unwrap_or_else(|| panic!("{text:?} not drawn; texts {:?}", texts(p)))
}
fn texts(p: &Placed) -> Vec<&str> {
    p.texts.iter().map(|t| t.text.as_str()).collect()
}
/// Every tag opened is closed, in order.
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
fn overlapping_texts(p: &Placed) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let boxes: Vec<(Rect, &str)> = p
        .texts
        .iter()
        .filter(|t| !t.text.trim().is_empty())
        .map(|t| (text_box(t).shrink2(Vec2::new(1.5, 2.5)), t.text.as_str()))
        .collect();
    for (i, (a, ta)) in boxes.iter().enumerate() {
        for (b, tb) in &boxes[i + 1..] {
            if a.intersects(*b) {
                out.push(((*ta).to_owned(), (*tb).to_owned()));
            }
        }
    }
    out
}

// ---------------------------------------------------------------- common

#[test]
fn every_chart_example_parses_lays_out_and_draws_its_labels() {
    for (name, source, labels) in REVIEW {
        let d = ok(source);
        let p = placed(source);
        assert!(p.size.x > 40.0 && p.size.y > 40.0, "{name}: {:?}", p.size);
        for label in labels {
            assert!(
                p.texts.iter().any(|t| t.text.contains(label)),
                "{name}: {label} is not drawn; texts {:?}",
                texts(&p)
            );
        }
        // Everything drawn is inside the drawing.
        for b in &p.boxes {
            assert!(
                b.rect.min.x >= -0.5
                    && b.rect.min.y >= -0.5
                    && b.rect.max.x <= p.size.x + 0.5
                    && b.rect.max.y <= p.size.y + 0.5,
                "{name}: {:?} in {:?}",
                b.rect,
                p.size
            );
        }
        for t in &p.texts {
            let r = text_box(t);
            assert!(
                r.left() >= -1.0
                    && r.right() <= p.size.x + 1.0
                    && r.top() >= -1.0
                    && r.bottom() <= p.size.y + 1.0,
                "{name}: {:?} at {:?} outside {:?}",
                t.text,
                t.center,
                p.size
            );
        }
        for s in &p.shapes {
            for q in s.kind.outline() {
                assert!(
                    q.x >= -1.0 && q.y >= -1.0 && q.x <= p.size.x + 1.0 && q.y <= p.size.y + 1.0,
                    "{name}: shape point {q:?} outside {:?}",
                    p.size
                );
            }
        }
        // No two labels are drawn over each other.
        let clashes = overlapping_texts(&p);
        assert!(clashes.is_empty(), "{name}: overlapping labels {clashes:?}");
        assert!(
            !d.summary().is_empty() && d.summary() != "Diagram",
            "{name}"
        );
        assert!(d.problem().is_none(), "{name}");
    }
}

#[test]
fn headers_accept_the_beta_and_plain_spellings() {
    for (source, kind) in [
        ("kanban\n  a[A]\n", "Kanban"),
        ("radar-beta\n  axis a, b, c\n", "Radar"),
        ("radar\n  axis a, b, c\n", "Radar"),
        ("treemap-beta\n\"A\": 1\n", "Treemap"),
        ("treemap\n\"A\": 1\n", "Treemap"),
        ("venn-beta\n  set A\n", "Venn"),
        ("venn\n  set A\n", "Venn"),
        ("ishikawa-beta\n  Effect\n  Cat\n", "Ishikawa"),
        ("ishikawa\n  Effect\n", "Ishikawa"),
        ("wardley-beta\ncomponent A [0.5, 0.5]\n", "Wardley"),
        ("wardley\ncomponent A [0.5, 0.5]\n", "Wardley"),
        ("cynefin-beta\n  complex\n", "Cynefin"),
        ("cynefin\n", "Cynefin"),
        ("treeView-beta\n  a/\n", "Tree view"),
        ("treeView\n  a\n", "Tree view"),
    ] {
        let d = ok(source);
        assert!(d.summary().starts_with(kind), "{source}: {}", d.summary());
    }
    // Nothing to draw.
    for source in [
        "kanban\n",
        "radar-beta\n",
        "treemap-beta\n",
        "venn-beta\n",
        "ishikawa-beta\n",
        "treeView-beta\n",
    ] {
        assert_eq!(parse(source), Diagram::Empty, "{source}");
    }
}

#[test]
fn settings_come_from_front_matter_and_init_directives() {
    // The shared reader (mm-polish's `config`), as this slice reads it.
    let s = config::read(
        "---\ntitle: T\nconfig:\n  theme: base\n  kanban:\n    ticketBaseUrl: 'https://x.test/#TICKET#'  # trailing\n  themeVariables:\n    cScale0: \"#FF0000\"\n    radar:\n      curveOpacity: 0\n---\nradar-beta\n%%{init: {'treemap': {'valueFormat': '$,.2f', 'showValues': false}}}%%\n",
    );
    let get = |k: &str| charts_kit::text(&s, &[k]);
    assert_eq!(
        get("config.kanban.ticketBaseUrl"),
        Some("https://x.test/#TICKET#")
    );
    assert_eq!(get("config.themeVariables.cScale0"), Some("#FF0000"));
    assert_eq!(get("config.themeVariables.radar.curveOpacity"), Some("0"));
    assert_eq!(get("config.theme"), Some("base"));
    assert_eq!(get("config.treemap.valueFormat"), Some("$,.2f"));
    assert_eq!(charts_kit::flag(&s, &["treemap.showValues"]), Some(false));
    assert_eq!(
        charts_kit::num(&s, &["themeVariables.radar.curveOpacity"]),
        Some(0.0)
    );
    assert_eq!(
        charts_kit::color(&s, &["themeVariables.cScale0"]),
        Some(([255, 0, 0], None))
    );
    assert_eq!(s.get("title"), Some("T"));
    assert_eq!(
        read_source("---\ntitle: T\n---\nkanban\n").title.as_deref(),
        Some("T")
    );
    // While a parser runs, the slice reads the same settings.
    let Diagram::Kanban(k) = ok("---\nconfig:\n  kanban:\n    ticketBaseUrl: 'https://x.test/#TICKET#'\n    padding: 4\n    sectionWidth: 260\n---\nkanban\n  a[A]\n") else {
        panic!()
    };
    assert_eq!(k.ticket_base.as_deref(), Some("https://x.test/#TICKET#"));
    assert_eq!((k.padding, k.section_width), (4.0, 260.0));
}

#[test]
fn labels_wrap_and_elide_to_their_width() {
    let m = &estimate;
    let w = estimate("abcdefghij").x;
    assert_eq!(charts_kit::fit_lines("abc def", w, 2, 1.0, m), "abc def");
    let two = charts_kit::fit_lines("alpha beta gamma delta", w, 2, 1.0, m);
    assert_eq!(two.lines().count(), 2, "{two}");
    assert!(two.ends_with('…'), "{two}");
    for line in two.lines() {
        assert!(estimate(line).x <= w + 0.01, "{line}");
    }
    let long = charts_kit::fit_lines("abcdefghijklmnopqrstuvwxyz", w, 3, 1.0, m);
    assert!(long.lines().all(|l| estimate(l).x <= w + 0.01), "{long}");
    assert_eq!(charts_kit::elide("short", w, 1.0, m), "short");
    let cut = charts_kit::elide("a much longer label", w, 1.0, m);
    assert!(cut.ends_with('…') && estimate(&cut).x <= w + 0.01, "{cut}");
    assert_eq!(charts_kit::elide("anything", 1.0, 1.0, m), "");
    assert_eq!(charts_kit::fit_lines("anything", 1.0, 2, 1.0, m), "");
}

// ---------------------------------------------------------------- kanban

#[test]
fn kanban_columns_cards_metadata_and_priority_edges() {
    let Diagram::Kanban(k) = ok(super::charts_examples::KANBAN) else {
        panic!()
    };
    let names: Vec<&str> = k.columns.iter().map(|c| c.label.as_str()).collect();
    assert_eq!(names, ["Backlog", "In progress", "Review", "Done"]);
    assert_eq!(k.cards(), 7);
    let c = &k.columns[1].cards[0];
    assert_eq!(c.id, "k3");
    assert_eq!(c.ticket.as_deref(), Some("NL-412"));
    assert_eq!(c.assigned.as_deref(), Some("Omar"));
    assert_eq!(c.priority, Some(kanban::Priority::VeryHigh));
    assert_eq!(
        k.ticket_base.as_deref(),
        Some("https://tracker.example.org/browse/#TICKET#")
    );
    let p = placed(super::charts_examples::KANBAN);
    // One coloured edge per card with a priority, each in its own colour.
    let edges: Vec<Tone> = p
        .shapes
        .iter()
        .filter(|s| matches!(s.kind, ShapeKind::Rect { rect, .. } if rect.width() < 6.0))
        .filter_map(|s| s.fill)
        .collect();
    use kanban::{priority_tone as tone, Priority as P};
    assert_eq!(
        edges,
        [
            tone(P::Low),
            tone(P::VeryHigh),
            tone(P::High),
            tone(P::VeryLow)
        ]
    );
    // Columns are boxes of one height; cards stay inside their column.
    let columns: Vec<Rect> = p.boxes.iter().map(|b| b.rect).collect();
    assert_eq!(columns.len(), 4);
    assert!(columns
        .windows(2)
        .all(|w| (w[0].height() - w[1].height()).abs() < 0.1 && w[0].right() < w[1].left()));
    for s in &p.shapes {
        if let ShapeKind::Rect { rect, .. } = s.kind {
            assert!(
                columns.iter().any(|c| c.expand(0.5).contains_rect(rect)),
                "{rect:?}"
            );
        }
    }
    // Card labels wrap inside their card.
    let long = p
        .texts
        .iter()
        .find(|t| t.text.starts_with("Export diagrams"))
        .unwrap();
    assert!(long.text.contains('\n'), "{:?}", long.text);
    assert!(text_box(long).width() < 184.0 - 20.0);
    // The ticket address is plain text, never a link.
    assert!(p
        .texts
        .iter()
        .any(|t| t.text.starts_with("Tickets: https://tracker")));
    let svg = svg(super::charts_examples::KANBAN).unwrap();
    assert!(!svg.contains("<a") && !svg.contains("href"), "{svg}");
    // Columns without an id, cards without one, an empty column.
    let Diagram::Kanban(k) = ok(super::charts_examples::KANBAN_PLAIN) else {
        panic!()
    };
    assert_eq!(k.columns[0].label, "Todo");
    assert_eq!(k.columns[1].label, "Waiting");
    assert!(k.columns[1].cards.is_empty());
    assert_eq!(k.columns[0].cards[0].label, "Write the release notes");
    assert_eq!(k.columns[2].id, "id9");
}

#[test]
fn kanban_errors_name_the_line() {
    assert_eq!(
        error("kanban\n  todo[Todo]\n    a[Unclosed\n"),
        (3, "`[` after `a` is never closed with `]`".into())
    );
    let (line, message) = error("kanban\n  todo[Todo]\n    a[A]@{ ticket: 1\n");
    assert_eq!(line, 3);
    assert!(message.contains("never closed"), "{message}");
    let (line, message) = error("kanban\n  todo[Todo]\n    a[A]@{ ticket }\n");
    assert_eq!(line, 3);
    assert!(message.contains("key: value"), "{message}");
}

// ---------------------------------------------------------------- radar

#[test]
fn radar_axes_curves_scale_graticule_and_legend() {
    let Diagram::Radar(r) = ok(super::charts_examples::RADAR) else {
        panic!()
    };
    assert_eq!(r.axes.len(), 6);
    assert_eq!(r.axes[1], ("cpu".into(), "Speed".into()));
    assert_eq!(r.curves.len(), 3);
    assert_eq!(r.curves[2].values, [6.0, 5.0, 6.0, 5.0, 9.0, 9.0]);
    assert_eq!(
        (r.min, r.max, r.ticks, r.polygon),
        (0.0, Some(10.0), 5, true)
    );
    let p = placed(super::charts_examples::RADAR);
    let polygons = p
        .shapes
        .iter()
        .filter(|s| matches!(&s.kind, ShapeKind::Polygon(v) if v.len() == 6))
        .count();
    assert!(polygons >= 6, "ground and five rings: {polygons}");
    // A value of 10 of 10 lies on the outer ring, 0 at the centre.
    let rings: Vec<&PlacedShape> = p
        .shapes
        .iter()
        .filter(|s| matches!(&s.kind, ShapeKind::Polygon(v) if v.len() == 6) && s.back)
        .collect();
    let ShapeKind::Polygon(outer) = &rings[0].kind else {
        panic!()
    };
    let center = outer.iter().fold(Vec2::ZERO, |a, q| a + q.to_vec2()) / 6.0;
    let rim = (outer[0] - center.to_pos2()).length();
    let dots: Vec<Pos2> = p
        .shapes
        .iter()
        .filter_map(|s| match s.kind {
            ShapeKind::Ellipse { center, radius } if radius.x < 4.0 => Some(center),
            _ => None,
        })
        .collect();
    assert_eq!(dots.len(), 18);
    let air_battery = (dots[0] - center.to_pos2()).length();
    assert!(
        (air_battery - rim * 0.9).abs() < 0.5,
        "{air_battery} vs {rim}"
    );
    for name in ["Battery", "Air 13", "Pro 14", "Flex 15"] {
        find(&p, name);
    }
    // Circles, rounded curves, no legend.
    let p = placed(
        "radar-beta\n  axis a, b, c, d\n  curve x{1, 2, 3, 4}\n  showLegend false\n  graticule circle\n",
    );
    assert!(p
        .shapes
        .iter()
        .any(|s| s.back && matches!(&s.kind, ShapeKind::Polygon(v) if v.len() > 60)));
    assert!(p.texts.iter().all(|t| t.text != "x"), "{:?}", texts(&p));
    let curve = p
        .shapes
        .iter()
        .find_map(|s| match &s.kind {
            ShapeKind::Polyline(v) if s.width >= 2.0 => Some(v.len()),
            _ => None,
        })
        .unwrap();
    assert!(curve > 20, "rounded: {curve} points");
    // The scale from the data when `max` is not given: a round number.
    let Diagram::Radar(r) = ok("radar-beta\n  axis a, b, c\n  curve x{3, 7.2, 1}\n") else {
        panic!()
    };
    assert_eq!(r.max, None);
    let p = placed("radar-beta\n  axis a, b, c\n  curve x{5, 7.2, 1}\n");
    let ShapeKind::Polygon(rim) = &p.shapes.iter().find(|s| s.back).unwrap().kind else {
        panic!()
    };
    let c = (rim.iter().fold(Vec2::ZERO, |a, q| a + q.to_vec2()) / rim.len() as f32).to_pos2();
    let first = p
        .shapes
        .iter()
        .find_map(|s| match s.kind {
            ShapeKind::Ellipse { center, radius } if radius.x < 4.0 => Some(center),
            _ => None,
        })
        .unwrap();
    // 5 on a scale to 10: half way out.
    assert!(((first - c).length() / (rim[0] - c).length() - 0.5).abs() < 0.01);
    // Author colours for curves.
    let p = placed(
        "---\nconfig:\n  themeVariables:\n    cScale0: \"#ff0000\"\n---\nradar-beta\n  axis a, b, c\n  curve x{1, 2, 3}\n",
    );
    assert!(p
        .shapes
        .iter()
        .any(|s| s.stroke == Some(Tone::Rgb(255, 0, 0, 255))));
}

#[test]
fn radar_errors_name_the_line() {
    let (line, m) = error("radar-beta\n  axis a, b\n  curve x{1, 2, 3}\n");
    assert_eq!(
        (line, m.as_str()),
        (3, "the curve `x` has 3 values for 2 axes")
    );
    let (line, m) = error("radar-beta\n  axis a, b\n  curve x{ a: 1, z: 2 }\n");
    assert_eq!((line, m.as_str()), (3, "`z` is not an axis"));
    assert_eq!(error("radar-beta\n  axis a\n  graticule star\n").0, 3);
    assert_eq!(error("radar-beta\n  axis a\n  max lots\n").0, 3);
    assert_eq!(error("radar-beta\n  axis a\n  curve x[1, 2]\n").0, 3);
    assert_eq!(error("radar-beta\n  axis a\n  min 5\n  max 2\n").0, 4);
    assert_eq!(error("radar-beta\n  axis a\n  spin 2\n").0, 3);
}

// ---------------------------------------------------------------- treemap

#[test]
fn treemap_values_format_like_d3() {
    use treemap::{format_value as f, parse_format as p};
    assert_eq!(f(1234567.0, &p(",")), "1,234,567");
    assert_eq!(f(1234.5, &p(",")), "1,234.5");
    assert_eq!(f(700000.0, &p("$0,0")), "$700,000");
    assert_eq!(f(0.35, &p(".1%")), "35.0%");
    assert_eq!(f(0.35, &p("$.1%")), "$35.0%");
    assert_eq!(f(12.0, &p("$.2f")), "$12.00");
    assert_eq!(f(1234.5, &p("$,.2f")), "$1,234.50");
    assert_eq!(f(3.14159, &p(".1f")), "3.1");
    assert_eq!(f(1500.0, &p("s")), "1.50000k");
    assert_eq!(f(1500.0, &p("~s")), "1.5k");
    assert_eq!(f(42.0, &p("$")), "$42");
    assert_eq!(f(-1200.0, &p("$,")), "\u{2212}$1,200");
}

#[test]
fn treemap_sections_leaves_squarified_and_styled() {
    let Diagram::Treemap(t) = ok(super::charts_examples::TREEMAP) else {
        panic!()
    };
    assert_eq!(t.nodes.len(), 12);
    assert_eq!(t.leaves(), 9);
    assert_eq!(t.nodes[0].label, "Home");
    assert_eq!(t.nodes[0].value, 1720.0);
    assert_eq!(t.nodes[6].class.as_deref(), Some("treat"));
    let p = placed(super::charts_examples::TREEMAP);
    let rect_of = |label: &str| -> Rect {
        // The cell under a label: the smallest rectangle holding it.
        let at = p
            .texts
            .iter()
            .find(|t| t.text.lines().next() == Some(label))
            .unwrap_or_else(|| panic!("{label}: {:?}", texts(&p)))
            .center;
        p.shapes
            .iter()
            .filter_map(|s| match s.kind {
                ShapeKind::Rect { rect, .. } if rect.contains(at) => Some(rect),
                _ => None,
            })
            .min_by(|a, b| a.area().total_cmp(&b.area()))
            .unwrap()
    };
    // Areas follow values among the top-level blocks (gaps aside).
    let (home, food) = (rect_of("Home"), rect_of("Food"));
    let ratio = home.area() / food.area();
    assert!((ratio - 1720.0 / 700.0).abs() < 0.35, "{ratio}");
    // Leaves sit inside their section, and siblings never overlap.
    assert!(home.contains_rect(rect_of("Rent")));
    assert!(rect_of("Food").contains_rect(rect_of("Groceries")));
    let leaves: Vec<Rect> = ["Rent", "Utilities", "Groceries", "Transit", "Savings"]
        .iter()
        .map(|l| rect_of(l))
        .collect();
    for (i, a) in leaves.iter().enumerate() {
        for b in &leaves[i + 1..] {
            assert!(!a.shrink(0.5).intersects(b.shrink(0.5)), "{a:?} {b:?}");
        }
    }
    // Values use the format; classes paint their cells.
    find(&p, "$1,450");
    find(&p, "$1,720");
    assert!(p
        .shapes
        .iter()
        .any(|s| s.fill == Some(Tone::Rgb(0xf6, 0xc2, 0x6b, 255))));
    assert!(p
        .texts
        .iter()
        .any(|t| t.color == Some(Tone::Rgb(0x3a, 0x24, 0x00, 255))));
    // Every label fits its cell; a long one is cut short.
    let p = placed(super::charts_examples::TREEMAP_DEEP);
    for t in &p.texts {
        let r = text_box(t);
        assert!(
            p.shapes.iter().any(|s| matches!(s.kind, ShapeKind::Rect { rect, .. } if rect.expand(1.0).contains_rect(r))),
            "{:?} does not fit a cell",
            t.text
        );
    }
    assert!(
        p.texts.iter().all(|t| !t.text.contains("small cell")),
        "{:?}",
        texts(&p)
    );
    // Under a lone top section, its children take colours of their own.
    let p = placed("treemap-beta\n\"Products\"\n    \"Electronics\"\n        \"Phones\": 50\n    \"Clothing\"\n        \"Shirts\": 40\n");
    let fills: Vec<Tone> = p.shapes.iter().filter_map(|s| s.fill).collect();
    assert!(
        fills.contains(&Tone::Soft(0)) && fills.contains(&Tone::Soft(1)),
        "{fills:?}"
    );
}

#[test]
fn treemap_errors_name_the_line() {
    assert_eq!(
        error("treemap-beta\n\"A\"\n    \"B\": lots\n"),
        (3, "`lots` is not a number".into())
    );
    assert_eq!(error("treemap-beta\n\"A\": -4\n").0, 2);
    assert_eq!(error("treemap-beta\n\"A\n").0, 2);
    assert_eq!(error("treemap-beta\n\"A\" 12\n").0, 2);
}

// ---------------------------------------------------------------- venn

fn venn_circles(p: &Placed) -> Vec<(Pos2, f32)> {
    p.shapes
        .iter()
        .filter(|s| s.back && s.fill != Some(Tone::Rgb(0, 0, 0, 24)))
        .filter_map(|s| match &s.kind {
            ShapeKind::Polygon(v) if v.len() >= 32 => {
                let c =
                    (v.iter().fold(Vec2::ZERO, |a, q| a + q.to_vec2()) / v.len() as f32).to_pos2();
                Some((c, (v[0] - c).length()))
            }
            _ => None,
        })
        .collect()
}

#[test]
fn venn_sets_unions_sizes_texts_and_styles() {
    let Diagram::Venn(v) = ok(super::charts_examples::VENN) else {
        panic!()
    };
    assert_eq!(v.set_count, 3);
    assert_eq!(v.regions.len(), 7);
    assert_eq!(v.regions[0].texts.len(), 2);
    assert_eq!(v.regions[6].sets, [0, 1, 2]);
    assert_eq!(v.regions[6].label, "Insight");
    assert_eq!(v.regions[2].style.fill, Some([0xe8, 0x74, 0x9a]));
    let p = placed(super::charts_examples::VENN);
    let c = venn_circles(&p);
    assert_eq!(c.len(), 3);
    // Areas follow the sizes.
    let area = |i: usize| c[i].1 * c[i].1;
    assert!((area(0) / area(2) - 30.0 / 18.0).abs() < 0.05);
    // Every label sits in its own region: inside its sets, outside others.
    let inside = |q: Pos2, i: usize| (q - c[i].0).length() < c[i].1;
    for (label, sets) in [
        ("Reading", vec![0]),
        ("Writing", vec![1]),
        ("Talking", vec![2]),
        ("Summaries", vec![0, 1]),
        ("Drafts", vec![1, 2]),
        ("Debates", vec![0, 2]),
        ("Insight", vec![0, 1, 2]),
    ] {
        let q = find(&p, label).center;
        for i in 0..3 {
            assert_eq!(inside(q, i), sets.contains(&i), "{label} vs set {i}");
        }
    }
    find(&p, "Books");
    find(&p, "Meetups");
    assert_eq!(v.regions[2].style.fill_opacity, Some(0.3));
    // A text's own colour.
    let p = placed("venn-beta\n  set A\n    text A1[\"x1\"]\n  style A1 color:#9a2050\n");
    assert_eq!(find(&p, "x1").color, Some(Tone::Rgb(0x9a, 0x20, 0x50, 255)));
    // Two sets with no sizes: side by side, overlapping.
    let p = placed(super::charts_examples::VENN_TWO);
    let c = venn_circles(&p);
    assert_eq!(c.len(), 2);
    assert!((c[0].0.y - c[1].0.y).abs() < 0.01);
    let d = (c[0].0 - c[1].0).length();
    assert!(d < c[0].1 + c[1].1 && d > (c[0].1 - c[1].1).abs());
    let both = find(&p, "Both").center;
    assert!((both - c[0].0).length() < c[0].1 && (both - c[1].0).length() < c[1].1);
    // Sets with no union between them do not overlap.
    let p = placed("venn-beta\n  set A\n  set B\n  set C\n  union A,B[\"AB\"]\n");
    let c = venn_circles(&p);
    for i in 0..2 {
        assert!((c[i].0 - c[2].0).length() >= c[i].1 + c[2].1 - 0.5);
    }
    // Four sets draw, with their unions.
    let Diagram::Venn(v) = ok(super::charts_examples::VENN_FOUR) else {
        panic!()
    };
    assert_eq!((v.set_count, v.regions.len()), (4, 8));
}

#[test]
fn venn_errors_name_the_line() {
    assert_eq!(
        error("venn-beta\n  set A\n  union A,B\n"),
        (3, "`B` is not a set; declare it with `set` first".into())
    );
    assert_eq!(error("venn-beta\n  set A\n  union A\n").0, 3);
    assert_eq!(error("venn-beta\n  text T[\"x\"]\n").0, 2);
    assert_eq!(error("venn-beta\n  set A:big\n").0, 2);
    assert_eq!(error("venn-beta\n  set A\n  set A\n").0, 3);
    assert_eq!(error("venn-beta\n  set A\n  style Z fill:red\n").0, 3);
    let mut many = String::from("venn-beta\n");
    for i in 0..9 {
        many.push_str(&format!("  set S{i}\n"));
    }
    assert_eq!(error(&many).0, 10);
}

// ---------------------------------------------------------------- ishikawa

#[test]
fn ishikawa_head_spine_bones_and_nested_causes() {
    let Diagram::Ishikawa(f) = ok(super::charts_examples::ISHIKAWA) else {
        panic!()
    };
    assert_eq!(f.effect, "Late deliveries");
    assert_eq!(f.categories(), 5);
    let routes = f
        .causes
        .iter()
        .position(|c| c.label == "Unfamiliar routes")
        .unwrap();
    assert_eq!(f.causes[routes].depth, 2);
    assert_eq!(
        f.causes[f.causes[routes].parent.unwrap()].label,
        "New drivers"
    );
    // The docs' layout: categories at the effect's own indentation.
    let Diagram::Ishikawa(g) = ok("ishikawa-beta\n  Effect\n  A\n    a1\n  B\n") else {
        panic!()
    };
    assert_eq!(g.categories(), 2);
    let p = placed(super::charts_examples::ISHIKAWA);
    let head = find(&p, "Late deliveries").center;
    let spine = p.lines.iter().find(|l| l.thick).unwrap();
    assert!((spine.points[0].y - head.y).abs() < 0.5);
    assert!(spine.points.iter().all(|q| q.x < head.x));
    // Categories alternate above and below the spine.
    let y = |l: &str| find(&p, l).center.y;
    assert!(y("People") < head.y && y("Process") > head.y && y("Tools") < head.y);
    // Each cause is on its category's side, sub-causes after their cause.
    assert!(y("New drivers") < head.y && y("Manual order entry") > head.y);
    assert!(y("Unfamiliar routes") > y("New drivers"));
}

// ---------------------------------------------------------------- wardley

#[test]
fn wardley_components_links_evolution_and_extras() {
    let Diagram::Wardley(w) = ok(super::charts_examples::WARDLEY_FULL) else {
        panic!()
    };
    assert_eq!(w.size, (1100.0, 800.0));
    assert_eq!(w.stages.len(), 4);
    assert_eq!(w.stages[0].0, "Genesis\nConcept");
    let named = |n: &str| w.components.iter().position(|c| c.name == n).unwrap();
    let hosting = named("Hosting");
    assert_eq!(
        w.components[hosting].sourcing,
        Some(wardley::Sourcing::Outsource)
    );
    assert!(w.components[named("Grading engine")].inertia);
    assert_eq!(
        w.components[named("Live classes")].label,
        Some((-110.0, -10.0))
    );
    assert!(w.components[named("Learner")].anchor);
    use wardley::LinkKind::*;
    let kinds: Vec<_> = w.links.iter().map(|l| l.kind).collect();
    assert_eq!(
        kinds,
        [Plain, Plain, Plain, Flow, FlowBoth, FlowBack, Plain]
    );
    assert_eq!(w.links[2].label.as_deref(), Some("scheduling"));
    assert_eq!(w.links[3].label.as_deref(), Some("streams"));
    assert_eq!(w.evolves, [(named("Grading engine"), 0.55)]);
    assert_eq!(w.trends.len(), 1);
    assert_eq!(w.pipelines.len(), 1);
    assert_eq!(w.pipelines[0].0, hosting);
    for &m in &w.pipelines[0].1 {
        assert_eq!(w.components[m].vis, w.components[hosting].vis);
    }
    assert_eq!(w.annotations.len(), 2);
    assert_eq!(w.annotations[1].points.len(), 2);
    assert_eq!(w.forces.len(), 2);
    assert_eq!(w.notes.len(), 1);
    // Places: visibility up, evolution right.
    let p = placed(super::charts_examples::WARDLEY);
    let dot = |name: &str| {
        let t = find(&p, name);
        p.shapes
            .iter()
            .filter_map(|s| match s.kind {
                ShapeKind::Ellipse { center, radius } if (radius.x - 5.52).abs() < 0.05 => {
                    Some(center)
                }
                _ => None,
            })
            .min_by(|a, b| {
                (*a - t.center)
                    .length()
                    .total_cmp(&(*b - t.center).length())
            })
            .unwrap()
    };
    let (bread, power) = (dot("Fresh bread"), dot("Electricity"));
    assert!(bread.y < power.y && bread.x < power.x);
    // Evolve: a red dashed arrow and a ghost with the name.
    assert!(p
        .lines
        .iter()
        .any(|l| l.dashed && l.arrow_end && l.color == Some(Tone::Crit)));
    assert_eq!(
        p.texts.iter().filter(|t| t.text == "Recipes").count(),
        2,
        "the component and its ghost"
    );
    for s in [
        "Genesis",
        "Custom",
        "Product",
        "Commodity",
        "Evolution",
        "Build",
    ] {
        find(&p, s);
    }
}

#[test]
fn wardley_errors_name_the_line() {
    assert_eq!(
        error("wardley-beta\ncomponent A [1.5, 0.2]\n"),
        (
            2,
            "map coordinates are [visibility, evolution], each from 0 to 1".into()
        )
    );
    assert_eq!(
        error("wardley-beta\ncomponent A [0.5, 0.2]\nA -> B\n"),
        (3, "`B` is not a component or an anchor".into())
    );
    assert_eq!(error("wardley-beta\ncomponent A [0.5]\n").0, 2);
    assert_eq!(error("wardley-beta\ncomponent A [0.5, 0.5] (rent)\n").0, 2);
    assert_eq!(
        error("wardley-beta\ncomponent A [0.5, 0.5]\npipeline A {\n  component B [0.2]\n").0,
        3
    );
    assert_eq!(error("wardley-beta\nevolution A\n").0, 2);
    assert_eq!(error("wardley-beta\nnote missing quotes [0.1, 0.1]\n").0, 2);
    assert_eq!(error("wardley-beta\nwhatever this is\n").0, 2);
}

// ---------------------------------------------------------------- cynefin

#[test]
fn cynefin_domains_items_confusion_and_movements() {
    let Diagram::Cynefin(c) = ok(super::charts_examples::CYNEFIN) else {
        panic!()
    };
    assert_eq!(
        c.items[0],
        ["Pick the launch message", "Early customer pilots"]
    );
    assert_eq!(c.items[3].len(), 2);
    assert_eq!(c.moves.len(), 3);
    assert_eq!(c.moves[1], (3, 2, "Complacency".into()));
    let p = placed(super::charts_examples::CYNEFIN);
    let at = |l: &str| find(&p, l).center;
    let mid = at("Confusion");
    // Complex top left, complicated top right, chaotic bottom left, clear
    // bottom right; items in their domain.
    assert!(at("Complex").x < mid.x && at("Complex").y < mid.y);
    assert!(at("Complicated").x > mid.x && at("Complicated").y < mid.y);
    assert!(at("Chaotic").x < mid.x && at("Chaotic").y > mid.y);
    assert!(at("Clear").x > mid.x && at("Clear").y > mid.y);
    assert!(at("Load testing plan").x > mid.x && at("Load testing plan").y < mid.y);
    assert!(at("Outage on launch day").x < mid.x && at("Outage on launch day").y > mid.y);
    find(&p, "Who owns support?");
    find(&p, "Probe – Sense – Respond");
    assert_eq!(p.lines.iter().filter(|l| l.arrow_end).count(), 3);
    // The cliff is drawn heavier.
    assert!(p
        .shapes
        .iter()
        .any(|s| s.stroke == Some(Tone::Crit) && s.width > 2.0));
    // Confusion shows three items, then how many more.
    let p = placed(super::charts_examples::CYNEFIN_MOVES);
    find(&p, "+2 more");
    assert!(p.texts.iter().all(|t| t.text != "Four"));
    assert!(p.texts.iter().all(|t| !t.text.contains("Probe")));
    // A movement into its own domain is not drawn.
    let Diagram::Cynefin(c) = ok("cynefin-beta\n  complex\n  complex --> complex\n") else {
        panic!()
    };
    assert!(c.moves.is_empty());
    // The empty framework draws.
    let p = placed(
        "cynefin-beta\n  title Cynefin Framework\n  complex\n  complicated\n  clear\n  chaotic\n",
    );
    find(&p, "Cynefin Framework");
}

#[test]
fn cynefin_errors_name_the_line() {
    assert_eq!(error("cynefin-beta\n  \"orphan\"\n").0, 2);
    assert_eq!(
        error("cynefin-beta\n  complex\n  complex --> simple\n"),
        (
            3,
            "`simple` is not a domain (complex, complicated, clear, chaotic, confusion)".into()
        )
    );
    assert_eq!(error("cynefin-beta\n  complex\n  \"open\n").0, 3);
    assert_eq!(error("cynefin-beta\n  wild\n").0, 2);
}

// ---------------------------------------------------------------- tree view

#[test]
fn tree_view_indents_branches_annotations_and_glyphs() {
    let Diagram::TreeView(t) = ok(super::charts_examples::TREEVIEW) else {
        panic!()
    };
    assert!(t.show_icons);
    let depths: Vec<usize> = t.items.iter().map(|i| i.depth).collect();
    assert_eq!(depths, [0, 1, 2, 2, 3, 3, 1, 2, 1, 1]);
    assert_eq!(t.items[2].description.as_deref(), Some("entry point"));
    assert_eq!(t.items[4].class.as_deref(), Some("highlight"));
    assert_eq!(t.items[5].icon.as_deref(), Some("logos:rust"));
    assert_eq!(t.items[5].label, "radar.rs");
    assert!(t.items[3].dir && !t.items[2].dir);
    // Box-drawing input reads the same as indentation.
    let Diagram::TreeView(b) = ok(super::charts_examples::TREEVIEW_BOXED) else {
        panic!()
    };
    assert!(b.boxed);
    let depths: Vec<usize> = b.items.iter().map(|i| i.depth).collect();
    assert_eq!(depths, [0, 1, 2, 2, 1, 2, 0, 0]);
    assert_eq!(b.items[3].label, "parse.rs");
    let p = placed(super::charts_examples::TREEVIEW);
    // Folders bold, files not; rows top to bottom, deeper further right.
    assert!(find(&p, "src/").strong && !find(&p, "main.rs").strong);
    assert!(find(&p, "main.rs").center.y > find(&p, "src/").center.y);
    let left = |l: &str| text_box(find(&p, l)).left();
    assert!(left("main.rs") > left("src/"));
    find(&p, "[logos:rust]");
    assert!(find(&p, "entry point").italic);
    // The highlight's ground, glyphs, connectors.
    assert!(p
        .shapes
        .iter()
        .any(|s| s.back && s.stroke == Some(Tone::Rgb(255, 193, 7, 255))));
    assert!(p.shapes.len() > 20, "glyphs: {}", p.shapes.len());
    assert!(p.lines.len() >= 9);
    // No icons unless asked for.
    let p = placed("treeView-beta\n  a/\n    b.txt\n");
    assert!(p.shapes.is_empty());
    assert_eq!(p.lines.len(), 1);
    // `none` hides an extension's icon.
    let p = placed("---\nconfig:\n  treeView:\n    showIcons: true\n    extensionIcons:\n      .txt: none\n---\ntreeView-beta\n  a/\n    b.txt\n    c.rs\n");
    let files = p
        .shapes
        .iter()
        .filter(|s| matches!(&s.kind, ShapeKind::Polygon(v) if v.len() == 5))
        .count();
    assert_eq!(files, 1);
}

// ---------------------------------------------------------------- output

#[test]
fn chart_svgs_are_balanced_escaped_and_never_link() {
    for (name, source, _) in REVIEW {
        let s = svg(source).unwrap_or_else(|| panic!("{name}"));
        assert!(balanced(&s), "{name}: unbalanced\n{s}");
        assert!(!s.contains("NaN") && !s.contains("inf"), "{name}");
        assert!(
            !s.contains("<script") && !s.contains("href") && !s.contains("<a "),
            "{name}"
        );
        assert!(
            s.contains(&format!("aria-label=\"{}\"", parse(source).summary())),
            "{name}"
        );
    }
    for source in [
        "kanban\n  c[\"<b>&amp;\"]\n    x[\"</svg><script>\"]\n",
        "treemap-beta\n\"<i>\": 3\n",
        "venn-beta\n  set A[\"<svg>\"]\n",
        "ishikawa-beta\n  <script>\n  <b>\n",
        "wardley-beta\ncomponent <x> [0.5, 0.5]\n",
        "cynefin-beta\n  complex\n  \"<a href='x'>\"\n",
        "treeView-beta\n  <a href=x>/\n",
        "radar-beta\n  axis a[\"<q>\"], b, c\n",
    ] {
        let s = svg(source).unwrap_or_else(|| panic!("{source}"));
        assert!(balanced(&s), "{source}\n{s}");
        assert!(
            !s.contains("<script") && !s.contains("<b>") && !s.contains("<a "),
            "{s}"
        );
    }
}

#[test]
fn chart_colours_follow_the_appearance() {
    for (name, source, _) in CHARTS {
        let p = placed(source);
        let measure = |t: &str, s: f32| estimate(t) * s;
        let light = paint::primitives(&p, &paint::Palette::light(), &measure);
        let dark = paint::primitives(&p, &paint::Palette::dark(), &measure);
        assert_eq!(light.len(), dark.len(), "{name}");
        let differ = light
            .iter()
            .zip(&dark)
            .filter(|(a, b)| a.fill != b.fill || a.stroke != b.stroke)
            .count();
        assert!(
            differ * 2 > light.len(),
            "{name}: {differ} of {}",
            light.len()
        );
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

const PIECES: [&str; 44] = [
    "A",
    "B",
    "\"",
    "[",
    "]",
    "{",
    "}",
    "(",
    ")",
    "@{",
    ":",
    ",",
    ";",
    "->",
    "-->",
    "+>",
    "+<>",
    "+'x'>",
    "-.-",
    "-.->",
    "[0.5, 0.5]",
    "[2, -1]",
    "axis",
    "curve",
    "set",
    "union",
    "text",
    "style",
    "component",
    "anchor",
    "pipeline X {",
    "complex",
    "clear",
    ":::c",
    "##",
    "├──",
    "│",
    "\n",
    "\n    ",
    "\t",
    "日本",
    "1e309",
    "NaN",
    "-5",
];

#[test]
fn random_and_mutated_chart_sources_never_panic_and_stay_bounded() {
    let started = std::time::Instant::now();
    let mut rng = Rng(0xc4a7_15ee_d00d);
    for round in 0..400 {
        let (_, example, _) = REVIEW[round % REVIEW.len()];
        let header = read_source(example).header.map_or("kanban", |h| h.1);
        let mut body = String::new();
        for _ in 0..(rng.next() % 60) {
            body.push_str(rng.pick(&PIECES));
            body.push(' ');
        }
        for source in [
            format!("{header}\n{body}"),
            format!("{header}\n  x\n{body}"),
        ] {
            let (_, p) = prepare(&source, &estimate);
            if let Some(p) = p {
                assert!(p.size.x.is_finite() && p.size.y.is_finite());
                let _ = paint::svg(&p, "x", &paint::Palette::light());
            }
        }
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
        let (_, p) = prepare(&lines.join("\n"), &estimate);
        if let Some(p) = p {
            assert!(p.size.x.is_finite() && p.size.y.is_finite());
            let _ = paint::svg(&p, "x", &paint::Palette::light());
        }
    }
    assert!(
        started.elapsed() < std::time::Duration::from_secs(60),
        "{:?}",
        started.elapsed()
    );
}

#[test]
fn large_chart_inputs_are_cut_to_the_limits_quickly() {
    let started = std::time::Instant::now();
    let mut kanban = String::from("kanban\n");
    for c in 0..80 {
        kanban.push_str(&format!("  c{c}[Column {c}]\n"));
        for k in 0..20 {
            kanban.push_str(&format!(
                "    k{c}_{k}[{}]@{{ priority: 'High' }}\n",
                "word ".repeat(40)
            ));
        }
    }
    let Diagram::Kanban(k) = parse(&kanban) else {
        panic!()
    };
    assert!(k.columns.len() <= 64 && k.cards() <= MAX_ITEMS);
    let _ = prepare(&kanban, &estimate);
    let mut tree = String::from("treemap-beta\n");
    for i in 0..3000 {
        tree.push_str(&format!(
            "{}\"n{i}\": {}\n",
            " ".repeat(4 * (i % 12)),
            i + 1
        ));
    }
    let Diagram::Treemap(t) = parse(&tree) else {
        panic!()
    };
    assert!(t.nodes.len() <= MAX_NODES && t.nodes.iter().all(|n| n.depth < MAX_DEPTH));
    let _ = prepare(&tree, &estimate);
    let mut fish = String::from("ishikawa-beta\n  Effect\n");
    for i in 0..1200 {
        fish.push_str(&format!("{}cause {i}\n", " ".repeat(2 + 2 * (i % 14))));
    }
    let _ = prepare(&fish, &estimate);
    let mut map = String::from("wardley-beta\n");
    for i in 0..700 {
        map.push_str(&format!(
            "component c{i} [0.{}, 0.{}]\n",
            i % 10,
            (i * 7) % 10
        ));
    }
    for i in 0..1200 {
        map.push_str(&format!("c{} -> c{}\n", i % 500, (i * 13) % 500));
    }
    let _ = prepare(&map, &estimate);
    let mut view = String::from("treeView-beta\n");
    for i in 0..1500 {
        view.push_str(&format!("{}item{i}/\n", " ".repeat(2 * (i % 30))));
    }
    let _ = prepare(&view, &estimate);
    let mut venn = String::from("venn-beta\n");
    for i in 0..8 {
        venn.push_str(&format!("  set S{i}:{}\n", 10 + i));
    }
    for i in 0..8 {
        for j in i + 1..8 {
            venn.push_str(&format!("  union S{i},S{j}:2\n"));
            for _ in 0..20 {
                venn.push_str("    text t[\"x\"]\n");
            }
        }
    }
    let _ = prepare(&venn, &estimate);
    let mut radar = String::from("radar-beta\n");
    for i in 0..100 {
        radar.push_str(&format!("  axis a{i}\n"));
    }
    for i in 0..60 {
        radar.push_str(&format!("  curve c{i}{{{}}}\n", vec!["3"; 64].join(",")));
    }
    let _ = prepare(&radar, &estimate);
    let mut cyn = String::from("cynefin-beta\n  complex\n");
    for i in 0..900 {
        cyn.push_str(&format!("  \"item {i}\"\n  complex --> clear : \"m{i}\"\n"));
    }
    let _ = prepare(&cyn, &estimate);
    assert!(
        started.elapsed() < std::time::Duration::from_secs(40),
        "{:?}",
        started.elapsed()
    );
}

// ---------------------------------------------------------------- settings (wave 8)

#[test]
fn kanban_and_ishikawa_settings() {
    let p = placed(super::charts_examples::KANBAN_CONFIG);
    let columns: Vec<Rect> = p.boxes.iter().map(|b| b.rect).collect();
    assert_eq!(columns.len(), 3);
    assert!(
        (columns[0].width() - 170.0 * 0.92).abs() < 0.1,
        "{columns:?}"
    );
    // Each column's section colour along its top (`cScale…` in a theme).
    let strips: Vec<Tone> = p
        .shapes
        .iter()
        .filter(|s| matches!(s.kind, ShapeKind::Rect { rect, .. } if rect.height() <= 3.0 && rect.width() > 40.0))
        .filter_map(|s| s.fill)
        .collect();
    assert_eq!(strips, [Tone::Series(0), Tone::Series(1), Tone::Series(2)]);
    let (_, themed) = prepare(super::charts_examples::KANBAN_CONFIG, &estimate);
    let theme = themed.unwrap().theme.expect("cScale makes a theme");
    assert_eq!(
        theme.series.first().copied().flatten(),
        Some([0x7c, 0x5c, 0xd6])
    );
    // Ishikawa's padding.
    let Diagram::Ishikawa(f) = ok(super::charts_examples::ISHIKAWA_PADDED) else {
        panic!()
    };
    assert_eq!(f.padding, 40.0);
    let p = placed(super::charts_examples::ISHIKAWA_PADDED);
    let left = p
        .texts
        .iter()
        .map(|t| text_box(t).left())
        .chain(p.shapes.iter().flat_map(|s| s.kind.outline()).map(|q| q.x))
        .fold(f32::MAX, f32::min);
    assert!((left - 32.0).abs() < 1.5, "{left}");
}

#[test]
fn radar_settings_and_theme_variables() {
    let Diagram::Radar(r) = ok(super::charts_examples::RADAR_STYLED) else {
        panic!()
    };
    let st = &r.style;
    assert_eq!(
        (st.width, st.height, st.margins),
        (500.0, 500.0, [30.0, 50.0, 50.0, 50.0])
    );
    assert_eq!(
        (st.axis_scale, st.label_factor, st.tension),
        (1.1, 1.12, 0.3)
    );
    assert_eq!(st.axis_color, Some(Tone::Rgb(0x5a, 0x6b, 0x85, 255)));
    assert_eq!(
        (st.axis_width, st.curve_opacity, st.curve_width),
        (1.5, 0.5, 3.0)
    );
    assert_eq!(st.graticule, Some(Tone::Rgb(0x7a, 0x8a, 0xa0, 89)));
    assert!((st.axis_label_size - 14.0 / 12.0).abs() < 1e-4);
    assert!((st.legend_box - 16.8).abs() < 1e-4 && (st.legend_size - 15.0 / 14.0).abs() < 1e-4);
    assert!((st.title_size - 20.0 / 16.0 * 1.25).abs() < 1e-4);
    let p = placed(super::charts_examples::RADAR_STYLED);
    // The plot: 500 less the margins (400 high at most) is 120 round; the
    // axes run 1.1 times that.
    let axes: Vec<f32> = p
        .shapes
        .iter()
        .filter(|s| s.stroke == Some(Tone::Rgb(0x5a, 0x6b, 0x85, 255)))
        .filter_map(|s| match &s.kind {
            ShapeKind::Polyline(v) if v.len() == 2 => Some((v[1] - v[0]).length()),
            _ => None,
        })
        .collect();
    assert_eq!(axes.len(), 5);
    assert!(axes.iter().all(|l| (l - 132.0).abs() < 0.1), "{axes:?}");
    assert!(p
        .shapes
        .iter()
        .any(|s| s.fill.is_some_and(|f| matches!(f, Tone::Rgb(_, _, _, 128)))));
    assert!(p
        .shapes
        .iter()
        .any(|s| matches!(s.kind, ShapeKind::Polyline(_)) && (s.width - 3.0).abs() < 1e-4));
    let title = find(&p, "Season");
    assert_eq!(title.color, Some(Tone::Rgb(0x8a, 0x3f, 0xfc, 255)));
    assert!((title.size - 1.5625).abs() < 1e-4);
    // Any opacity: none at all draws no fills.
    let p = placed("---\nconfig:\n  themeVariables:\n    radar:\n      curveOpacity: 0\n---\nradar-beta\n  axis a, b, c\n  curve x{1, 2, 3}\n");
    assert!(p
        .shapes
        .iter()
        .all(|s| !matches!(s.kind, ShapeKind::Band { .. })));
}

#[test]
fn treemap_settings_and_the_whole_d3_format() {
    use treemap::{format_value as f, parse_format as p};
    // Fill, align, sign, symbol, zero, width, comma, precision, `~`, types.
    assert_eq!(f(3.14159, &p("08.2f")), "00003.14");
    assert_eq!(f(2.0, &p("+.1f")), "+2.0");
    assert_eq!(f(-2.0, &p("(.1f")), "(2.0)");
    assert_eq!(f(2.0, &p(" .1f")), " 2.0");
    assert_eq!(f(3.0, &p("*^9.1f")), "***3.0***");
    assert_eq!(f(42.0, &p("<6d")), "42    ");
    assert_eq!(f(42.0, &p(">6d")), "    42");
    assert_eq!(f(42.0, &p("=+6d")), "+   42");
    assert_eq!(f(255.0, &p("#x")), "0xff");
    assert_eq!(f(255.0, &p("X")), "FF");
    assert_eq!(f(5.0, &p("#b")), "0b101");
    assert_eq!(f(8.0, &p("o")), "10");
    assert_eq!(f(12345.0, &p(".3e")), "1.235e+4");
    assert_eq!(f(0.0012, &p(".3s")), "1.20m");
    assert_eq!(f(0.123, &p(".1%")), "12.3%");
    assert_eq!(f(0.1234, &p(".2p")), "12%");
    assert_eq!(f(1234.5, &p(".3r")), "1230");
    assert_eq!(f(1234.5, &p(".3g")), "1.23e+3");
    assert_eq!(f(0.5, &p(".3g")), "0.500");
    assert_eq!(f(0.5, &p("~g")), "0.5");
    assert_eq!(f(65.0, &p("c")), "A");
    assert_eq!(f(1234.5, &p("n")), "1,234.50");
    assert_eq!(f(1234567.0, &p(",.0f")), "1,234,567");
    assert_eq!(f(4200.0, &p("+$,.2f")), "+$4,200.00");
    let Diagram::Treemap(t) = ok(super::charts_examples::TREEMAP_STYLED) else {
        panic!()
    };
    let st = &t.style;
    assert_eq!(
        (st.padding, st.diagram_padding, st.border_width),
        (18.0, 20.0, 2.0)
    );
    assert!(
        (st.label_size - 15.0 / 14.0).abs() < 1e-4
            && (st.value_size - 11.0 / 12.0 * 0.85).abs() < 1e-4
    );
    let p = placed(super::charts_examples::TREEMAP_STYLED);
    find(&p, "+$4,200.00");
    // `cScale0`'s family: its frame and its leaves' see-through fill.
    assert!(p.shapes.iter().any(
        |s| s.stroke == Some(Tone::Rgb(0x2f, 0x7d, 0x6d, 255)) && (s.width - 2.0).abs() < 1e-4
    ));
    assert!(p
        .shapes
        .iter()
        .any(|s| s.fill == Some(Tone::Rgb(0x2f, 0x7d, 0x6d, 110))));
    assert_eq!(
        find(&p, "Vans").color,
        Some(Tone::Rgb(0x12, 0x3c, 0x34, 255))
    );
    assert!((find(&p, "Vans").size - 15.0 / 14.0).abs() < 1e-4);
    // The diagram's padding: 20 shows as 30 round the cells.
    let left = p
        .shapes
        .iter()
        .flat_map(|s| s.kind.outline())
        .map(|q| q.x)
        .fold(f32::MAX, f32::min);
    assert!((left - 30.0).abs() < 1.5, "{left}");
}

#[test]
fn venn_triple_area_is_exact_and_three_sets_fit() {
    use std::f64::consts::PI;
    // The analytic triple area against a fine polygon clip.
    let mut rng = Rng(0x7e44_a11e);
    for _ in 0..200 {
        let mut u = || (rng.next() % 10_000) as f64 / 10_000.0;
        let c = [
            (u() * 2.0, u() * 2.0, 0.6 + u()),
            (u() * 2.0, u() * 2.0, 0.6 + u()),
            (u() * 2.0, u() * 2.0, 0.6 + u()),
        ];
        let poly = |k: usize| -> Vec<Pos2> {
            (0..720)
                .map(|i| {
                    let a = std::f64::consts::TAU * i as f64 / 720.0;
                    pos2(
                        (c[k].0 + c[k].2 * a.cos()) as f32,
                        (c[k].1 + c[k].2 * a.sin()) as f32,
                    )
                })
                .collect()
        };
        let clipped =
            charts_kit::clip_convex(&charts_kit::clip_convex(&poly(0), &poly(1)), &poly(2));
        let shoelace = |v: &[Pos2]| {
            (0..v.len())
                .map(|i| {
                    let (a, b) = (v[i], v[(i + 1) % v.len()]);
                    f64::from(a.x) * f64::from(b.y) - f64::from(b.x) * f64::from(a.y)
                })
                .sum::<f64>()
                .abs()
                / 2.0
        };
        let want = if clipped.len() >= 3 {
            shoelace(&clipped)
        } else {
            0.0
        };
        let got = venn::triple_area(&c);
        assert!(
            (got - want).abs() < 0.002 * PI * 2.6 * 2.6,
            "{c:?}: {got} vs {want}"
        );
    }
    // Sizes from a real arrangement of three circles come back exactly.
    let c: [(f64, f64, f64); 3] = [(0.0, 0.0, 2.0), (2.4, 0.0, 1.8), (1.0, 2.1, 1.6)];
    let lens = |i: usize, j: usize| {
        let (a, b) = (c[i], c[j]);
        let poly = |k: (f64, f64, f64)| -> Vec<Pos2> {
            (0..1440)
                .map(|n| {
                    let t = std::f64::consts::TAU * n as f64 / 1440.0;
                    pos2((k.0 + k.2 * t.cos()) as f32, (k.1 + k.2 * t.sin()) as f32)
                })
                .collect()
        };
        let v = charts_kit::clip_convex(&poly(a), &poly(b));
        (0..v.len())
            .map(|i| {
                let (p, q) = (v[i], v[(i + 1) % v.len()]);
                f64::from(p.x) * f64::from(q.y) - f64::from(q.x) * f64::from(p.y)
            })
            .sum::<f64>()
            .abs()
            / 2.0
    };
    let area = |k: usize| PI * c[k].2 * c[k].2;
    let source = format!(
        "venn-beta\n  set A:{}\n  set B:{}\n  set C:{}\n  union A,B:{}\n  union A,C:{}\n  union B,C:{}\n  union A,B,C:{}\n",
        area(0),
        area(1),
        area(2),
        lens(0, 1),
        lens(0, 2),
        lens(1, 2),
        venn::triple_area(&c)
    );
    let p = placed(&source);
    let k: Vec<(Pos2, f32)> = venn_circles(&p);
    assert_eq!(k.len(), 3);
    // Back to abstract units by the first circle's scale.
    let s = (k[0].1 as f64) / c[0].2;
    let fitted: Vec<(f64, f64, f64)> = k
        .iter()
        .map(|(q, r)| (f64::from(q.x) / s, f64::from(q.y) / s, f64::from(*r) / s))
        .collect();
    let fitted = [fitted[0], fitted[1], fitted[2]];
    let pair = |i: usize, j: usize| {
        let d = ((fitted[i].0 - fitted[j].0).powi(2) + (fitted[i].1 - fitted[j].1).powi(2)).sqrt();
        let (r1, r2) = (fitted[i].2, fitted[j].2);
        // The lens by the same formula as the layout's.
        let a = ((d * d + r1 * r1 - r2 * r2) / (2.0 * d * r1))
            .clamp(-1.0, 1.0)
            .acos();
        let b = ((d * d + r2 * r2 - r1 * r1) / (2.0 * d * r2))
            .clamp(-1.0, 1.0)
            .acos();
        r1 * r1 * (a - a.sin() * a.cos()) + r2 * r2 * (b - b.sin() * b.cos())
    };
    for (i, j) in [(0, 1), (0, 2), (1, 2)] {
        let (got, want) = (pair(i, j), lens(i, j));
        assert!(
            (got - want).abs() / want < 0.02,
            "pair {i}{j}: {got} vs {want}"
        );
    }
    let (got, want) = (venn::triple_area(&fitted), venn::triple_area(&c));
    assert!((got - want).abs() / want < 0.02, "triple: {got} vs {want}");
    // The example: a triple overlap's label sits inside all three.
    let p = placed(super::charts_examples::VENN_THREE);
    let k = venn_circles(&p);
    let all = find(&p, "Core").center;
    assert!(k.iter().all(|(c, r)| (all - *c).length() < *r));
    // Overlaps blend: every circle is see-through.
    assert!(p.shapes.iter().filter(|s| s.back).all(|s| s
        .fill
        .is_some_and(|f| matches!(f, Tone::Rgb(_, _, _, a) if a < 255))));
    // Settings.
    let Diagram::Venn(v) = ok("---\nconfig:\n  venn:\n    width: 400\n    height: 300\n    padding: 20\n    useDebugLayout: true\n---\nvenn-beta\n  set A\n  set B\n  union A,B\n") else {
        panic!()
    };
    assert_eq!(
        (
            v.style.width,
            v.style.height,
            v.style.padding,
            v.style.debug
        ),
        (400.0, 300.0, 20.0, true)
    );
    let p = placed("---\nconfig:\n  venn:\n    width: 400\n    height: 300\n    useDebugLayout: true\n---\nvenn-beta\n  set A\n  set B\n  union A,B\n");
    assert!(p
        .shapes
        .iter()
        .any(|s| s.dashed && matches!(s.kind, ShapeKind::Polyline(_))));
    let k = venn_circles(&p);
    let span = (k[1].0.x + k[1].1) - (k[0].0.x - k[0].1);
    assert!((span - 400.0 * 0.72).abs() < 1.0, "{span}");
}

/// Texts in a Wardley map that Note Lab placed beside a mark (component,
/// ghost and pipeline member labels): their names, from the model.
fn wardley_labels(w: &wardley::Wardley) -> Vec<String> {
    w.components
        .iter()
        .filter(|c| !c.anchor && c.label.is_none())
        .map(|c| c.name.clone())
        .collect()
}

#[test]
fn wardley_labels_never_cross_lines_or_each_other() {
    for source in [
        super::charts_examples::WARDLEY,
        super::charts_examples::WARDLEY_FULL,
        super::charts_examples::WARDLEY_GRID,
    ] {
        let Diagram::Wardley(w) = ok(source) else {
            panic!()
        };
        let p = placed(source);
        let names = wardley_labels(&w);
        // Every drawn line after the two axes: links, evolutions, trends,
        // a pipeline's stem.
        let segments: Vec<(Pos2, Pos2)> = p.lines[2..]
            .iter()
            .flat_map(|l| {
                l.points
                    .windows(2)
                    .map(|w| (w[0], w[1]))
                    .collect::<Vec<_>>()
            })
            .collect();
        let labels: Vec<&PlacedText> = p.texts.iter().filter(|t| names.contains(&t.text)).collect();
        assert!(labels.len() >= names.len(), "{:?}", texts(&p));
        for t in &labels {
            let r = text_box(t).shrink(0.5);
            for (a, b) in &segments {
                assert!(
                    !wardley::crosses(*a, *b, r),
                    "{:?} crosses a line from {a:?} to {b:?}",
                    t.text
                );
            }
            for o in &p.texts {
                if std::ptr::eq(*t, o) || o.text.trim().is_empty() {
                    continue;
                }
                assert!(
                    !r.intersects(text_box(o).shrink(0.5)),
                    "{:?} overlaps {:?}",
                    t.text,
                    o.text
                );
            }
        }
    }
    // Settings: canvas, node size, label offset and sizes, the grid.
    let Diagram::Wardley(w) = ok(super::charts_examples::WARDLEY_GRID) else {
        panic!()
    };
    assert_eq!(w.size, (800.0, 500.0));
    let st = &w.style;
    assert_eq!(
        (
            st.node_radius,
            st.label_offset,
            st.axis_font,
            st.label_font,
            st.grid
        ),
        (8.0, 10.0, 14.0, 12.0, true)
    );
    let p = placed(super::charts_examples::WARDLEY_GRID);
    let grid = p
        .shapes
        .iter()
        .filter(|s| s.back && s.stroke == Some(Tone::Quiet) && (s.width - 0.6).abs() < 1e-4)
        .count();
    assert_eq!(grid, 18);
    assert!(p.shapes.iter().any(|s| matches!(s.kind, ShapeKind::Ellipse { radius, .. } if (radius.x - 8.0 * 0.92).abs() < 0.01)));
    assert!((find(&p, "Water").size - 12.0 / 10.0 * 0.92).abs() < 1e-4);
    // A `size` written wins over the settings.
    let Diagram::Wardley(w) = ok("---\nconfig:\n  wardley-beta:\n    width: 800\n---\nwardley-beta\nsize [1000, 400]\ncomponent A [0.5, 0.5]\n") else {
        panic!()
    };
    assert_eq!(w.size, (1000.0, 400.0));
    // Links to an anchor stop at its label.
    let p = placed(super::charts_examples::WARDLEY);
    let anchor = text_box(find(&p, "Customer"));
    for l in &p.lines[2..] {
        for q in &l.points {
            assert!(!anchor.shrink(1.0).contains(*q), "{q:?} inside {anchor:?}");
        }
    }
}

#[test]
fn cynefin_settings_theme_and_decluttered_moves() {
    let Diagram::Cynefin(c) = ok(super::charts_examples::CYNEFIN_STYLED) else {
        panic!()
    };
    let st = &c.style;
    assert_eq!(
        (st.width, st.height, st.padding, st.seed),
        (700.0, 520.0, 24.0, 7.0)
    );
    assert_eq!(c.amplitude, 14.0);
    assert_eq!(st.grounds[0], Some(Tone::Rgb(0xe8, 0xe0, 0xf7, 255)));
    assert_eq!(st.grounds[3], Some(Tone::Rgb(0xdf, 0xf1, 0xe7, 255)));
    let p = placed(super::charts_examples::CYNEFIN_STYLED);
    assert!(p
        .shapes
        .iter()
        .any(|s| s.fill == Some(Tone::Rgb(0xe8, 0xe0, 0xf7, 255))));
    assert!(p.shapes.iter().any(
        |s| s.stroke == Some(Tone::Rgb(0xb3, 0x26, 0x1e, 255)) && (s.width - 4.0).abs() < 1e-4
    ));
    assert!(p.shapes.iter().any(
        |s| s.stroke == Some(Tone::Rgb(0x59, 0x66, 0x7a, 255)) && (s.width - 2.0).abs() < 1e-4
    ));
    let arrow = p.lines.iter().position(|l| l.arrow_end).unwrap();
    assert_eq!(p.lines[arrow].color, Some(Tone::Rgb(0x1d, 0x6f, 0xd6, 255)));
    assert!(p
        .line_styles
        .iter()
        .any(|(i, s)| *i == arrow && s.width == Some(2.0)));
    let title = find(&p, "Complex");
    assert_eq!(title.color, Some(Tone::Rgb(0x3b, 0x2a, 0x6e, 255)));
    assert!((title.size - 18.0 / 16.0 * 1.15).abs() < 1e-4);
    // The canvas: 700 shows 577.5 across.
    let right = p
        .shapes
        .iter()
        .flat_map(|s| s.kind.outline())
        .map(|q| q.x)
        .fold(f32::MIN, f32::max);
    let left = p
        .shapes
        .iter()
        .flat_map(|s| s.kind.outline())
        .map(|q| q.x)
        .fold(f32::MAX, f32::min);
    assert!(((right - left) - 577.5).abs() < 1.0, "{}", right - left);
    // The same seed draws the same borders; another draws others.
    let borders = |src: &str| -> Vec<Pos2> {
        placed(src)
            .shapes
            .iter()
            .filter(|s| s.back && matches!(s.kind, ShapeKind::Polyline(_)))
            .flat_map(|s| s.kind.outline())
            .collect()
    };
    let seeded = |seed: u32| {
        format!("---\nconfig:\n  cynefin:\n    seed: {seed}\n---\ncynefin-beta\n  complex\n")
    };
    assert_eq!(borders(&seeded(7)), borders(&seeded(7)));
    assert_ne!(borders(&seeded(7)), borders(&seeded(8)));
    // Six movements: labels never overlap one another, items or titles,
    // and moves between the same two domains keep apart.
    let p = placed(super::charts_examples::CYNEFIN_MOVES);
    let labels: Vec<&PlacedText> = p.texts.iter().filter(|t| t.ground).collect();
    assert_eq!(labels.len(), 5);
    for (i, a) in labels.iter().enumerate() {
        let ra = text_box(a);
        for o in &p.texts {
            if std::ptr::eq(*a, o) {
                continue;
            }
            assert!(
                !ra.intersects(text_box(o)),
                "{:?} overlaps {:?}",
                a.text,
                o.text
            );
        }
        for s in &p.shapes {
            if let ShapeKind::Rect { rect, .. } = s.kind {
                if !s.back {
                    assert!(!ra.intersects(rect), "{:?} on an item", a.text);
                }
            }
        }
        let _ = i;
    }
    let arcs: Vec<&PlacedLine> = p.lines.iter().filter(|l| l.arrow_end).collect();
    assert_eq!(arcs.len(), 6);
    let middle = |l: &PlacedLine| l.points[l.points.len() / 2];
    for (i, a) in arcs.iter().enumerate() {
        for b in &arcs[i + 1..] {
            assert!((middle(a) - middle(b)).length() > 14.0, "arcs {i} meet");
        }
    }
}

#[test]
fn tree_view_classes_icons_and_highlight_colours() {
    let Diagram::TreeView(t) = ok(super::charts_examples::TREEVIEW_CLASSES) else {
        panic!()
    };
    assert_eq!(t.icon_pack.as_deref(), Some("material"));
    assert_eq!(t.icon_color, Some([0x4a, 0x6f, 0xa5]));
    assert_eq!(t.items.len(), 4, "the classDef line is not an item");
    let p = placed(super::charts_examples::TREEVIEW_CLASSES);
    // `.rs` maps to an icon of the default pack: a neutral glyph and its name.
    find(&p, "[material:rust]");
    // `.lock` maps to none: no glyph, so its label starts at the row's edge.
    let lock = text_box(find(&p, "Cargo.lock")).left();
    let main = text_box(find(&p, "main.rs")).left();
    assert!(lock < main - 10.0, "{lock} vs {main}");
    // `classDef build`: the row's ground and its text colour.
    assert!(p
        .shapes
        .iter()
        .any(|s| s.back && s.fill == Some(Tone::Rgb(0xfd, 0xe8, 0xc8, 255))));
    assert_eq!(
        find(&p, "Makefile").color,
        Some(Tone::Rgb(0x3a, 0x24, 0x00, 255))
    );
    // Highlight colours from the theme, see-through as written.
    assert!(p.shapes.iter().any(|s| s.back
        && s.fill == Some(Tone::Rgb(30, 150, 134, 46))
        && s.stroke == Some(Tone::Rgb(0x1e, 0x96, 0x86, 255))));
    // `iconColor` on the built-in glyphs.
    assert!(p
        .shapes
        .iter()
        .any(|s| s.stroke == Some(Tone::Rgb(0x4a, 0x6f, 0xa5, 255))));
    // `lineThickness` 2.
    assert!(!p.line_styles.is_empty() && p.line_styles.iter().all(|(_, s)| s.width == Some(2.6)));
    // An unprefixed `icon()` takes the default pack too.
    let p = placed("---\nconfig:\n  treeView:\n    defaultIconPack: logos\n---\ntreeView-beta\n  App.tsx icon(react)\n");
    find(&p, "[logos:react]");
}

#[test]
fn bold_labels_are_measured_bold() {
    // A wider bold face: every bold label still fits its box.
    let wide = |t: &str| {
        let s = estimate(t);
        if label::has_marks(t) {
            Vec2::new(s.x * 1.25, s.y)
        } else {
            s
        }
    };
    for (name, source, _) in REVIEW {
        let (_, p) = prepare(source, &wide);
        let p = p.unwrap();
        for t in p.texts.iter().filter(|t| t.strong) {
            let r = Rect::from_center_size(t.center, wide(&label::bold(&t.text)) * t.size);
            assert!(
                r.left() >= -1.0 && r.right() <= p.size.x + 1.0,
                "{name}: bold {:?} runs out of the drawing",
                t.text
            );
        }
    }
}
