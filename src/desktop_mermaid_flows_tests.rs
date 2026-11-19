//! mm-flows slice: use case, swimlane, ZenUML, event modeling and
//! agentflow diagrams: every header spelling, the parsers and their
//! line-numbered errors, layout invariants, SVG safety, fuzzing and limits.
use super::flows_examples::{FLOWS, FLOWS_EXTRA};
use super::*;

fn ok(source: &str) -> Diagram {
    let d = parse(source);
    assert!(
        !matches!(
            d,
            Diagram::Error { .. } | Diagram::Empty | Diagram::Unsupported(_)
        ),
        "{source}\n→ {:?} {:?}",
        d.problem(),
        d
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
fn all() -> impl Iterator<Item = &'static (&'static str, &'static str, &'static [&'static str])> {
    FLOWS.iter().chain(FLOWS_EXTRA.iter())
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
fn no_overlap(rects: &[Rect], what: &str) {
    for (i, a) in rects.iter().enumerate() {
        for b in &rects[i + 1..] {
            assert!(
                !a.shrink(0.5).intersects(b.shrink(0.5)),
                "{what}: {a:?} overlaps {b:?}"
            );
        }
    }
}
/// Points along every segment of a polyline.
fn dense(points: &[Pos2]) -> Vec<Pos2> {
    let mut out = Vec::new();
    for w in points.windows(2) {
        let steps = ((w[1] - w[0]).length() / 2.0).ceil().clamp(1.0, 400.0) as usize;
        for k in 0..=steps {
            out.push(w[0] + (w[1] - w[0]) * (k as f32 / steps as f32));
        }
    }
    out
}
/// No line passes through a box it does not start or end at, nor through
/// an ellipse's inside anywhere but at its own ends.
fn lines_clear(p: &Placed, boxes: &[Rect], ovals: &[Rect], name: &str) {
    for l in &p.lines {
        let (a, b) = (l.points[0], *l.points.last().unwrap());
        for r in boxes {
            if r.expand(4.0).contains(a) || r.expand(4.0).contains(b) {
                continue;
            }
            for q in dense(&l.points) {
                assert!(
                    !r.shrink(2.0).contains(q),
                    "{name}: a line from {a:?} to {b:?} crosses {r:?} at {q:?}"
                );
            }
        }
        for o in ovals {
            for q in dense(&l.points) {
                if (q - a).length() < 4.0 || (q - b).length() < 4.0 {
                    continue;
                }
                let d = q - o.center();
                let k = (d.x / (o.width() / 2.0)).powi(2) + (d.y / (o.height() / 2.0)).powi(2);
                assert!(
                    k > 0.9,
                    "{name}: a line from {a:?} to {b:?} runs inside the use case {o:?} at {q:?}"
                );
            }
        }
    }
}
fn ellipses(p: &Placed) -> Vec<Rect> {
    p.shapes
        .iter()
        .filter_map(|s| match s.kind {
            ShapeKind::Ellipse { center, radius } if radius.x > 20.0 => {
                Some(Rect::from_center_size(center, radius * 2.0))
            }
            _ => None,
        })
        .collect()
}
fn text_at<'a>(p: &'a Placed, text: &str) -> &'a PlacedText {
    p.texts
        .iter()
        .find(|t| t.text == text)
        .unwrap_or_else(|| panic!("{text} is not drawn"))
}

// ---------------------------------------------------------------- common

#[test]
fn every_flows_example_parses_lays_out_and_draws_its_labels() {
    for (name, source, labels) in all() {
        let d = ok(source);
        let p = placed(source);
        assert!(p.size.x > 40.0 && p.size.y > 40.0, "{name}: {:?}", p.size);
        for label in labels.iter() {
            assert!(
                p.texts.iter().any(|t| t.text.contains(label)),
                "{name}: {label} is not drawn; texts {:?}",
                p.texts.iter().map(|t| &t.text).collect::<Vec<_>>()
            );
        }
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
        for s in &p.shapes {
            for q in s.kind.outline() {
                assert!(
                    q.x >= -1.0 && q.y >= -1.0 && q.x <= p.size.x + 1.0 && q.y <= p.size.y + 1.0,
                    "{name}: a shape at {q:?} is outside {:?}",
                    p.size
                );
            }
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
        for l in &p.lines {
            assert!(
                l.points.len() >= 2,
                "{name}: a line with {} points",
                l.points.len()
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
fn flows_example_summaries_are_distinct() {
    // The UI tests find each drawn diagram by its accessible summary.
    let mut seen = std::collections::HashSet::new();
    for (name, source, _) in all() {
        assert!(
            seen.insert(parse(source).summary()),
            "{name} repeats a summary"
        );
    }
}

#[test]
fn every_header_spelling_the_docs_accept_is_read() {
    let cases: [(&str, &str); 10] = [
        ("usecase-beta", "actor A\nA --> B"),
        ("usecase", "actor A\nA --> B"),
        ("swimlane-beta", "subgraph L\n  a --> b\nend"),
        ("swimlane-beta LR", "subgraph L\n  a --> b\nend"),
        ("swimlane", "subgraph L\n  a --> b\nend"),
        ("swimlanes-beta", "subgraph L\n  a --> b\nend"),
        ("zenuml", "A->B: hi"),
        ("eventmodeling", "tf 01 ui Screen"),
        ("agentflow", "a --> b"),
        ("agentflow-beta LR", "a --> b"),
    ];
    for (head, body) in cases {
        let d = ok(&format!("{head}\n{body}\n"));
        let ok_kind = match head.split_whitespace().next().unwrap() {
            "usecase-beta" | "usecase" => matches!(d, Diagram::UseCase(_)),
            "zenuml" => matches!(d, Diagram::ZenUml(_)),
            "eventmodeling" => matches!(d, Diagram::EventModel(_)),
            "agentflow" | "agentflow-beta" => matches!(d, Diagram::Agentflow(_)),
            _ => matches!(d, Diagram::Swimlane(_)),
        };
        assert!(ok_kind, "{head}: {d:?}");
    }
    // Front matter titles are drawn over the diagram.
    let p = placed("---\ntitle: Lending\n---\nusecase-beta\nactor A\nA --> Borrow\n");
    assert!(p.texts.iter().any(|t| t.text == "Lending" && t.size > 1.0));
}

// ---------------------------------------------------------------- use case

#[test]
fn use_case_elements_relationships_and_styles_are_read() {
    let Diagram::UseCase(u) = ok(super::flows_examples::USECASE) else {
        panic!()
    };
    let get = |id: &str| u.elements.iter().find(|e| e.id == id).unwrap();
    assert_eq!(u.dir, Dir::Right);
    assert_eq!(get("Member").label, "Library member");
    assert_eq!(get("Member").kind, usecase::Kind::Actor);
    assert_eq!(get("Librarian").style, usecase::Style::Hollow);
    assert_eq!(get("Librarian").stereotype.as_deref(), Some("Staff"));
    assert_eq!(get("Catalogue").style, usecase::Style::Awesome);
    assert_eq!(get("Borrow").kind, usecase::Kind::Ellipse);
    assert_eq!(get("Fee").kind, usecase::Kind::Rect);
    assert!(get("Renew").business);
    assert_eq!(u.boundaries.len(), 1);
    assert!(u.boundaries[0].package);
    assert_eq!(u.boundaries[0].title, "Lending desk");
    assert_eq!(get("Borrow").boundary, Some(0));
    assert_eq!(get("Member").boundary, None);
    assert_eq!(u.notes.len(), 1);
    assert_eq!((u.actors(), u.cases(), u.links.len()), (4, 5, 8));
    let rel = |a: &str, b: &str| {
        u.links
            .iter()
            .find(|l| u.elements[l.from].id == a && u.elements[l.to].id == b)
            .unwrap()
    };
    assert_eq!(rel("Student", "Member").rel, usecase::Rel::Generalization);
    assert_eq!(rel("Borrow", "Identify").rel, usecase::Rel::Include);
    assert_eq!(rel("Fee", "Return").rel, usecase::Rel::Extend);
    assert_eq!(rel("Member", "Renew").label, "online");
    assert_eq!(rel("Member", "Borrow").end, flowkit::Mark::Arrow);
    // Marks, edge ids, quoted names, JSON tables and colours.
    let Diagram::UseCase(u) = ok(super::flows_examples::USECASE_TB) else {
        panic!()
    };
    let get = |id: &str| u.elements.iter().find(|e| e.id == id).unwrap();
    assert!(matches!(&get("Scheduler").style, usecase::Style::Icon(i) if i == "fa:calendar"));
    assert_eq!(get("Reminder").kind, usecase::Kind::Json);
    assert_eq!(
        get("Reminder").rows,
        vec![
            ("channel".to_owned(), "sms".to_owned()),
            ("hours".to_owned(), "24".to_owned()),
            ("sender.name".to_owned(), "Front desk".to_owned()),
        ]
    );
    assert_eq!(get("Cancel").colors.fill, Some([0xfd, 0xe2, 0xe2]));
    let cancel = u
        .links
        .iter()
        .find(|l| u.elements[l.to].id == "Cancel")
        .unwrap();
    assert_eq!(cancel.end, flowkit::Mark::Circle);
    let sched = u
        .links
        .iter()
        .find(|l| u.elements[l.to].id == "Scheduler")
        .unwrap();
    assert_eq!(sched.start, flowkit::Mark::Cross);
    let Diagram::UseCase(u) = ok(super::flows_examples::USECASE_PLAIN) else {
        panic!()
    };
    let read = u.elements.iter().find(|e| e.id == "Read_article").unwrap();
    assert_eq!(read.label, "Read article");
    let Diagram::UseCase(u) = ok("usecase-beta\nactor A\nX@{ business: true }\nA e1@--- X\nstyle e1 stroke:#ff0000\nclassDef hot fill:#ffeeaa\nX:::hot\nY(\"Entity #40;one#41;\")\n") else {
        panic!()
    };
    assert_eq!(u.links[0].id.as_deref(), Some("e1"));
    let Diagram::UseCase(m) = ok("usecase-beta\nactor A\nLong(\"`Two\nlines`\")\nA --> Long\n")
    else {
        panic!()
    };
    assert_eq!(m.elements[1].label, "Two\nlines");
    assert_eq!(u.links[0].colors.stroke, Some([255, 0, 0]));
    assert!(u.elements.iter().any(|e| e.label == "Entity (one)"));
    assert!(u.elements.iter().find(|e| e.id == "X").unwrap().business);
}

#[test]
fn use_case_mistakes_say_their_line() {
    let cases: [(&str, usize, &str); 12] = [
        ("usecase-beta\nactor A\nA --> B --> C\n", 3, "do not chain"),
        (
            "usecase-beta\nactor A\nB\nA --|> B\n",
            4,
            "two actors or two use cases",
        ),
        (
            "usecase-beta\nactor A\nB\nA ..> : include B\n",
            4,
            "two use cases",
        ),
        (
            "usecase-beta\nsystemBoundary s\n  systemBoundary t\nend\n",
            3,
            "do not nest",
        ),
        ("usecase-beta\nsystemBoundary s\n  A\n", 2, "never closed"),
        ("usecase-beta\nA\nnote for Q \"x\"\n", 3, "neither"),
        ("usecase-beta\nactor A@{ fillColor: red }\n", 2, "fillColor"),
        (
            "usecase-beta\nactor A\nsystemBoundary s\n  A --> B\nend\n",
            4,
            "only actor and use case",
        ),
        ("usecase-beta\nactor \"Clerk\" as C\n", 2, "PlantUML"),
        ("usecase-beta\nA(\"open\n", 2, "never closed"),
        ("usecase-beta\nend\n", 2, "no system boundary"),
        ("usecase-beta\nA ..> B\n", 2, "include"),
    ];
    for (src, line, words) in cases {
        let (l, m) = error(src);
        assert_eq!(l, line, "{src}: {m}");
        assert!(m.contains(words), "{src}: {m}");
    }
}

#[test]
fn use_case_layout_puts_actors_beside_the_system() {
    let p = placed(super::flows_examples::USECASE);
    let cases = ellipses(&p);
    assert_eq!(cases.len(), 4, "four ellipse use cases");
    no_overlap(&cases, "use cases");
    let member = text_at(&p, "Library member").center;
    let catalogue = text_at(&p, "Catalogue system").center;
    let student = text_at(&p, "Student").center;
    for c in &cases {
        assert!(member.x < c.left() && catalogue.x > c.right(), "{c:?}");
    }
    assert!(student.x < member.x, "the specialised actor is beyond");
    // The boundary holds its use cases; include and extend are dashed.
    let boundary = p
        .shapes
        .iter()
        .filter(|s| s.back)
        .filter_map(|s| match s.kind {
            ShapeKind::Rect { rect, .. } => Some(rect),
            _ => None,
        })
        .fold(Rect::NOTHING, |a, b| a.union(b));
    for c in &cases {
        assert!(boundary.contains_rect(*c), "{c:?} outside {boundary:?}");
    }
    assert!(p.lines.iter().filter(|l| l.dashed && !l.quiet).count() >= 2);
    assert!(p.texts.iter().any(|t| t.text == "«include»"));
    assert!(p.texts.iter().any(|t| t.text == "«extend»"));
    // Generalization's hollow triangle.
    assert!(p
        .shapes
        .iter()
        .any(|s| matches!(&s.kind, ShapeKind::Polygon(v) if v.len() == 3)
            && s.fill == Some(Tone::Paper)));
    // Lines end on ellipses, not inside them.
    for l in &p.lines {
        let end = *l.points.last().unwrap();
        for c in &cases {
            let d = end - c.center();
            let k = (d.x / (c.width() / 2.0)).powi(2) + (d.y / (c.height() / 2.0)).powi(2);
            assert!(k > 0.85, "a line ends inside {c:?} at {end:?}");
        }
    }
    // No line runs through a use case, an actor, a note or a table.
    for (name, src, _) in all().filter(|(n, _, _)| n.starts_with("usecase")) {
        let p = placed(src);
        let mut boxes: Vec<Rect> = p.boxes.iter().map(|b| b.rect).collect();
        let Diagram::UseCase(u) = ok(src) else {
            panic!()
        };
        for e in &u.elements {
            if e.kind == usecase::Kind::Actor {
                boxes.push(Rect::from_center_size(
                    text_at(&p, &e.label).center,
                    estimate(&e.label) + Vec2::new(0.0, 2.0),
                ));
            }
        }
        lines_clear(&p, &boxes, &ellipses(&p), name);
    }
    // Top to bottom, actors above and below the use cases.
    let p = placed(super::flows_examples::USECASE_TB);
    let cases = ellipses(&p);
    no_overlap(&cases, "use cases");
    let patient = text_at(&p, "Patient").center;
    let book = text_at(&p, "Book a visit").center;
    assert!(patient.y < book.y);
}

// ---------------------------------------------------------------- swimlanes

#[test]
fn swimlanes_put_each_node_in_its_first_lane() {
    let src = "swimlane-beta LR\n  subgraph a [Alpha]\n    x[One]\n    y{Two?}\n  end\n  subgraph b [Beta]\n    y\n    z((Three))\n    subgraph inner [Inner]\n      w[Four]\n    end\n  end\n  subgraph c [Gamma]\n    y\n  end\n  subgraph Empty\n  end\n  loose[Loose]\n  x --> y -->|yes| z\n  z -.-> w\n  w ==> loose\n";
    let Diagram::Swimlane(s) = ok(src) else {
        panic!()
    };
    assert_eq!(s.flow.dir, Dir::Right);
    let titles: Vec<&str> = s.lanes.iter().map(|l| l.title.as_str()).collect();
    assert_eq!(titles, ["Alpha", "Beta", "Empty", ""], "Gamma only lost y");
    let lane = |id: &str| {
        let i = s.flow.nodes.iter().position(|n| n.id == id).unwrap();
        s.lane_of[i]
    };
    assert_eq!((lane("x"), lane("y"), lane("z"), lane("w")), (0, 0, 1, 1));
    assert_eq!(lane("loose"), 3);
    assert_eq!(s.boxes.len(), 1);
    assert_eq!(s.flow.edges.len(), 4);
    assert!(s.summary().contains("4 lanes"));
    let (line, msg) = error("swimlane-beta\n  subgraph a\n    x --> \nend\n");
    assert_eq!(line, 3, "{msg}");
}

#[test]
fn swimlane_layout_keeps_nodes_in_lanes_and_lines_off_boxes() {
    for (src, vertical) in [
        (super::flows_examples::SWIMLANES, false),
        (super::flows_examples::SWIMLANES_TB, true),
    ] {
        let Diagram::Swimlane(s) = ok(src) else {
            panic!()
        };
        let p = placed(src);
        let nodes: Vec<Rect> = p
            .boxes
            .iter()
            .filter(|b| matches!(b.kind, BoxKind::Node(_)))
            .map(|b| b.rect)
            .collect();
        assert_eq!(nodes.len(), s.flow.nodes.len());
        no_overlap(&nodes, "steps");
        // Lane bands: the back rectangles with no stroke, one per lane.
        let bands: Vec<Rect> = p
            .shapes
            .iter()
            .filter(|sh| sh.back && sh.stroke.is_none())
            .filter_map(|sh| match sh.kind {
                ShapeKind::Rect { rect, radius } if radius == 0.0 => Some(rect),
                _ => None,
            })
            .filter(|r| {
                if vertical {
                    r.height() > 200.0
                } else {
                    r.width() > 200.0
                }
            })
            .collect();
        assert_eq!(bands.len(), s.lanes.len(), "{src}");
        for (v, r) in nodes.iter().enumerate() {
            assert!(
                bands[s.lane_of[v]].contains_rect(*r),
                "{} outside its lane",
                s.flow.nodes[v].label
            );
        }
        // Lanes side by side across the flow.
        for w in bands.windows(2) {
            if vertical {
                assert!(w[0].right() <= w[1].left() + 0.5);
            } else {
                assert!(w[0].bottom() <= w[1].top() + 0.5);
            }
        }
        // No line passes through a box it does not join.
        for l in &p.lines {
            let (a, b) = (l.points[0], *l.points.last().unwrap());
            for r in &nodes {
                if r.expand(2.0).contains(a) || r.expand(2.0).contains(b) {
                    continue;
                }
                for q in &l.points {
                    assert!(!r.shrink(2.0).contains(*q), "a line crosses {r:?} at {q:?}");
                }
            }
        }
        assert!(p.lines.iter().any(|l| l.arrow_end));
    }
    let p = placed(super::flows_examples::SWIMLANES);
    assert!(p.lines.iter().any(|l| l.dashed) && p.lines.iter().any(|l| l.thick));
    // Compact enough to read: in a 640-point column, text stays at 11
    // points or more (the diagram is drawn at most 640 / width of its size).
    for src in [
        super::flows_examples::SWIMLANES,
        super::flows_examples::SWIMLANES_TB,
    ] {
        let p = placed(src);
        let scale = (640.0 / p.size.x).min(1.0);
        assert!(
            FONT * scale >= 11.0,
            "{:?} wide: text would be {:.1} points",
            p.size,
            FONT * scale
        );
    }
    assert!(p.texts.iter().any(|t| t.text == "yes" && t.ground));
}

// ---------------------------------------------------------------- ZenUML

#[test]
fn zenuml_is_read_into_a_sequence() {
    use sequence::{Event, Item};
    let Diagram::ZenUml(z) = ok(super::flows_examples::ZENUML) else {
        panic!()
    };
    let s = &z.seq;
    assert_eq!(s.title.as_deref(), Some("Placing an order"));
    assert!(z.starter, "top-level calls come from the starter");
    let names: Vec<&str> = s.participants.iter().map(|p| p.1.as_str()).collect();
    assert_eq!(names, ["", "Shopper", "Web shop", "Orders", "Stock"]);
    assert_eq!(z.participants(), 4);
    assert_eq!(
        z.glyphs[1].as_ref().map(|g| g.0),
        Some(zenuml::Glyph::Actor)
    );
    assert_eq!(
        z.glyphs[2].as_ref().map(|g| g.0),
        Some(zenuml::Glyph::Boundary)
    );
    assert_eq!(
        z.glyphs[4].as_ref().map(|g| g.0),
        Some(zenuml::Glyph::Database)
    );
    assert!(z.glyphs[3].is_none());
    let messages: Vec<(usize, usize, &str, bool, bool)> = s
        .items
        .iter()
        .filter_map(|i| match i {
            Item::Message {
                from,
                to,
                text,
                dashed,
                open,
                ..
            } => Some((*from, *to, text.as_str(), *dashed, *open)),
            _ => None,
        })
        .collect();
    assert_eq!(
        messages,
        vec![
            (1, 2, "Confirm cart", false, true),
            (0, 2, "place(cart)", false, false),
            (2, 3, "create(cart)", false, false),
            (3, 4, "reserve(items)", false, false),
            (4, 3, "ok", true, true),
            (3, 2, "confirmed", true, true),
            (3, 2, "Out of stock", false, true),
        ]
    );
    // The comment is a note before the message it is above.
    assert!(
        matches!(&s.items[0], Item::Note { text, .. } if text == "The shopper confirms the cart")
    );
    assert_eq!(s.frames.len(), 1);
    assert_eq!(s.frames[0].kind, "alt");
    assert!(s
        .events
        .iter()
        .any(|e| matches!(e, Event::Section(0, l) if l == "else")));
    let opens = s
        .events
        .iter()
        .filter(|e| matches!(e, Event::Activate(_)))
        .count();
    let closes = s
        .events
        .iter()
        .filter(|e| matches!(e, Event::Deactivate(_)))
        .count();
    assert_eq!((opens, closes), (2, 2), "blocks keep their callee active");

    let Diagram::ZenUml(z) = ok(super::flows_examples::ZENUML_FRAGMENTS) else {
        panic!()
    };
    let s = &z.seq;
    assert!(!z.starter, "@Starter names the caller");
    let kinds: Vec<&str> = s.frames.iter().map(|f| f.kind.as_str()).collect();
    assert_eq!(kinds, ["try", "loop"]);
    assert_eq!(s.frames[1].label, "items left");
    let sections: Vec<&str> = s
        .events
        .iter()
        .filter_map(|e| match e {
            Event::Section(_, l) => Some(l.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(sections, ["catch Timeout", "finally"]);
    let texts: Vec<&str> = s
        .items
        .iter()
        .filter_map(|i| match i {
            Item::Message { text, .. } => Some(text.as_str()),
            _ => None,
        })
        .collect();
    assert!(
        texts.contains(&"receipt"),
        "the assignment's reply: {texts:?}"
    );
    assert!(texts.contains(&"settled"));
    let glyph = |label: &str| {
        let i = s.participants.iter().position(|p| p.1 == label).unwrap();
        z.glyphs[i].as_ref().map(|g| g.0)
    };
    assert_eq!(glyph("Checkout"), Some(zenuml::Glyph::Control));
    assert_eq!(glyph("Ledger"), Some(zenuml::Glyph::Entity));
    assert_eq!(glyph("Events"), Some(zenuml::Glyph::Queue));
    // Creation, `opt`, `par`, `return` and groups.
    let Diagram::ZenUml(z) = ok(super::flows_examples::ZENUML_MORE) else {
        panic!()
    };
    let s = &z.seq;
    let kinds: Vec<&str> = s.frames.iter().map(|f| f.kind.as_str()).collect();
    assert_eq!(kinds, ["opt", "par", "ref"]);
    assert_eq!(s.frames[0].label, "loyalty card");
    assert_eq!(s.boxes.len(), 1);
    assert_eq!(s.boxes[0].members.len(), 2);
    let texts: Vec<(usize, usize, &str)> = s
        .items
        .iter()
        .filter_map(|i| match i {
            Item::Message { from, to, text, .. } => Some((*from, *to, text.as_str())),
            _ => None,
        })
        .collect();
    let index = |label: &str| s.participants.iter().position(|p| p.1 == label).unwrap();
    let (kiosk, ticket) = (index("Kiosk"), index("Ticket"));
    assert!(texts.contains(&(kiosk, ticket, "«create» (order)")));
    assert!(texts.contains(&(ticket, kiosk, "ticket")));
    assert!(
        texts.contains(&(kiosk, 0, "ticket")),
        "return to the starter"
    );
    assert!(matches!(&z.glyphs[index("Payments")], Some((zenuml::Glyph::Other, n)) if n == "EC2"));
    // Groups, aliases, stereotypes, explicit callers, other annotators.
    let Diagram::ZenUml(z) = ok("zenuml\n  group Backend {\n    @Lambda Fn\n    <<Service>> Api as \"Public API\"\n  }\n  Client->Api.get(id) {\n    Fn.run()\n  }\n") else {
        panic!()
    };
    assert_eq!(z.seq.boxes.len(), 1);
    assert_eq!(z.seq.boxes[0].label, "Backend");
    assert_eq!(z.seq.boxes[0].members.len(), 2);
    assert!(z
        .seq
        .participants
        .iter()
        .any(|p| p.1 == "«Service»\nPublic API"));
    assert!(matches!(&z.glyphs[0], Some((zenuml::Glyph::Other, n)) if n == "Lambda"));
    assert!(!z.starter, "the explicit caller sends");
}

#[test]
fn zenuml_mistakes_say_their_line() {
    let cases: [(&str, usize, &str); 6] = [
        ("zenuml\n  A.m() {\n    B.n()\n", 2, "never closed"),
        ("zenuml\n  A->B: x\n  }\n", 3, "no block"),
        ("zenuml\n  A->B: x\n  else {\n  }\n", 3, "`if`"),
        ("zenuml\n  {\n  }\n", 2, "follows a call"),
        ("zenuml\n  if (x)\n", 2, "needs a `{`"),
        ("zenuml\n  x = 3 + 4\n", 2, "not a call"),
    ];
    for (src, line, words) in cases {
        let (l, m) = error(src);
        assert_eq!(l, line, "{src}: {m}");
        assert!(m.contains(words), "{src}: {m}");
    }
}

#[test]
fn zenuml_draws_annotator_glyphs_and_a_hidden_starter() {
    let src = super::flows_examples::ZENUML;
    let p = placed(src);
    // Only the one @Actor keeps a stick figure (head at top and bottom).
    let heads = p
        .shapes
        .iter()
        .filter(|s| matches!(s.kind, ShapeKind::Ellipse { radius, .. } if (radius.x - 6.0).abs() < 0.01))
        .count();
    assert_eq!(heads, 2);
    // The sequence layout draws the stereotype figures: the database is a
    // cylinder (its top an ellipse 26 wide), at the top and the bottom.
    let Diagram::ZenUml(z) = ok(src) else {
        panic!()
    };
    assert!(z.seq.kinds.contains(&sequence::Kind::Database));
    assert!(z.seq.kinds.contains(&sequence::Kind::Boundary));
    let tops = p
        .shapes
        .iter()
        .filter(|s| matches!(s.kind, ShapeKind::Ellipse { radius, .. } if (radius.x - 13.0).abs() < 0.01 && (radius.y - 4.5).abs() < 0.01))
        .count();
    assert_eq!(tops, 2);
    // No head or lifeline for the starter; its message starts at a dot.
    let heads = p
        .boxes
        .iter()
        .filter(|b| b.kind == BoxKind::Participant)
        .count();
    assert_eq!(heads, 2, "only Orders has a box, at top and bottom");
    assert!(p.shapes.iter().any(
        |s| matches!(s.kind, ShapeKind::Ellipse { radius, .. } if (radius.x - 4.0).abs() < 0.01)
    ));
    assert!(p.texts.iter().any(|t| t.text == "Placing an order"));
    let p = placed(super::flows_examples::ZENUML_FRAGMENTS);
    assert!(p.texts.iter().any(|t| t.text == "try"));
    assert!(p.texts.iter().any(|t| t.text == "[catch Timeout]"));
}

// ---------------------------------------------------------------- event modeling

#[test]
fn event_models_are_read_with_relations_data_and_lanes() {
    let Diagram::EventModel(m) = ok(super::flows_examples::EVENTMODELING) else {
        panic!()
    };
    assert_eq!(m.frames.len(), 7);
    assert_eq!(m.lanes.len(), 3);
    let f = &m.frames;
    assert_eq!(f[1].kind, eventmodel::Kind::Command);
    assert_eq!(f[1].data, vec!["item: 'kettle'", "price: 24.5"]);
    assert_eq!(f[3].data, vec!["items: list", "total: number"]);
    assert_eq!(f[0].data, vec!["title: Cart screen"]);
    for (k, frame) in f.iter().enumerate().skip(1) {
        assert_eq!(frame.sources, vec![k - 1], "each follows the one before");
    }
    let lanes: Vec<u8> = f.iter().map(|x| m.lanes[x.lane].group).collect();
    assert_eq!(lanes, [0, 1, 2, 1, 0, 1, 2]);

    let Diagram::EventModel(m) = ok(super::flows_examples::EVENTMODELING_NAMESPACES) else {
        panic!()
    };
    let f = &m.frames;
    assert!(f[0].reset && f[0].sources.is_empty());
    assert_eq!(f[0].namespace.as_deref(), Some("Warehouse"));
    assert_eq!(f[4].sources, vec![3, 0], "inferred, then ->> 01");
    assert!(f[5].reset && f[5].sources.is_empty());
    assert_eq!(f[6].sources, vec![5, 4]);
    let keys: Vec<(u8, Option<&str>)> = m
        .lanes
        .iter()
        .map(|l| (l.group, l.namespace.as_deref()))
        .collect();
    assert_eq!(
        keys,
        [
            (0, None),
            (0, Some("Shop")),
            (1, None),
            (1, Some("Shop")),
            (2, Some("Warehouse")),
            (2, Some("Shop")),
        ]
    );
    // The relaxed spellings, typed data and frames listed out of order.
    let Diagram::EventModel(m) = ok("eventmodeling\ntimeframe 03 event ItemAdded\ntimeframe 02 readmodel CartItems `json`{\n  \"items\": []\n}\nresetframe 04 processor Restock ->> 03\ntimeframe 05 command Order\n") else {
        panic!()
    };
    assert_eq!(m.frames[1].kind, eventmodel::Kind::ReadModel);
    assert_eq!(m.frames[1].data, vec!["\"items\": []"]);
    assert_eq!(m.frames[2].kind, eventmodel::Kind::Processor);
    assert_eq!(m.frames[2].sources, vec![0]);
    assert!(m.summary().contains("4 time frames"));
}

#[test]
fn event_model_mistakes_say_their_line() {
    let cases: [(&str, usize, &str); 7] = [
        (
            "eventmodeling\ntf 01 ui A\ntf 01 cmd B\n",
            3,
            "already on line 2",
        ),
        ("eventmodeling\ntf 01 widget A\n", 2, "not an entity type"),
        (
            "eventmodeling\ntf 01 ui A ->> 02\ntf 02 cmd B\n",
            2,
            "no time frame 02",
        ),
        (
            "eventmodeling\ntf 01 ui A [[Missing]]\n",
            2,
            "no data block",
        ),
        (
            "eventmodeling\ntf 01 ui A\ndata D {\n  a: 1\n",
            3,
            "never closed",
        ),
        ("eventmodeling\ntf x1 ui A\n", 2, "frame number"),
        ("eventmodeling\nswimlane x\n", 2, "not a time frame"),
    ];
    for (src, line, words) in cases {
        let (l, m) = error(src);
        assert_eq!(l, line, "{src}: {m}");
        assert!(m.contains(words), "{src}: {m}");
    }
}

#[test]
fn event_model_layout_runs_left_to_right_in_lanes() {
    for src in [
        super::flows_examples::EVENTMODELING,
        super::flows_examples::EVENTMODELING_NAMESPACES,
    ] {
        let Diagram::EventModel(m) = ok(src) else {
            panic!()
        };
        let p = placed(src);
        // The notes: filled, stroked rectangles drawn in front.
        let notes: Vec<Rect> = p
            .shapes
            .iter()
            .filter(|s| !s.back && s.fill.is_some() && s.stroke.is_some())
            .filter_map(|s| match s.kind {
                ShapeKind::Rect { rect, .. } if rect.width() > 100.0 => Some(rect),
                _ => None,
            })
            .collect();
        assert_eq!(notes.len(), m.frames.len());
        no_overlap(&notes, "time frames");
        for w in notes.windows(2) {
            assert!(w[1].left() > w[0].left(), "time runs to the right");
        }
        // Lanes as bands, each note inside its lane's band.
        let bands: Vec<Rect> = p
            .shapes
            .iter()
            .filter(|s| s.back && s.stroke.is_none())
            .filter_map(|s| match s.kind {
                ShapeKind::Rect { rect, .. } => Some(rect),
                _ => None,
            })
            .collect();
        assert_eq!(bands.len(), m.lanes.len());
        for (k, f) in m.frames.iter().enumerate() {
            assert!(bands[f.lane].contains_rect(notes[k]));
        }
        // One line per relation, from a note's border to another's, never
        // through a third.
        let relations: usize = m.frames.iter().map(|f| f.sources.len()).sum();
        assert_eq!(p.lines.len(), relations);
        for l in &p.lines {
            let (a, b) = (l.points[0], *l.points.last().unwrap());
            let on = |q: Pos2| {
                notes
                    .iter()
                    .any(|r| r.expand(1.0).contains(q) && !r.shrink(1.0).contains(q))
            };
            assert!(on(a) && on(b), "{a:?} → {b:?}");
            assert!(l.arrow_end);
            for r in &notes {
                if r.expand(1.0).contains(a) || r.expand(1.0).contains(b) {
                    continue;
                }
                for q in &l.points {
                    assert!(!r.shrink(1.0).contains(*q), "a line crosses {r:?}");
                }
            }
        }
    }
    // Roles keep their colours: commands, events and read models.
    let p = placed(super::flows_examples::EVENTMODELING);
    for tone in [Tone::Soft(0), Tone::Soft(2), Tone::Soft(5)] {
        assert!(p.shapes.iter().any(|s| s.fill == Some(tone)), "{tone:?}");
    }
}

// ---------------------------------------------------------------- agentflow

#[test]
fn agentflows_are_read_with_shapes_flows_and_edges() {
    let Diagram::Agentflow(a) = ok(super::flows_examples::AGENTFLOW) else {
        panic!()
    };
    assert_eq!(a.dir, Dir::Down);
    let get = |id: &str| a.steps.iter().find(|s| s.id == id).unwrap();
    use agentflow::Look;
    assert_eq!(
        get("brief").look,
        Look::Plain(Shape::Rect, Variant::LeanRight)
    );
    assert_eq!(get("brief").note.as_deref(), Some("= 3 days in Porto"));
    assert_eq!(get("route").look, Look::Plain(Shape::Round, Variant::Plain));
    assert_eq!(
        get("forecast").look,
        Look::Plain(Shape::Rect, Variant::Subroutine)
    );
    assert_eq!(get("forecast").note.as_deref(), Some("via weather.daily"));
    assert_eq!(
        get("fits").look,
        Look::Plain(Shape::Diamond, Variant::Plain)
    );
    assert_eq!(get("guide").look, Look::Document);
    assert_eq!(
        get("book").look,
        Look::Plain(Shape::Hexagon, Variant::Plain)
    );
    assert_eq!(get("weather").look, Look::Connector);
    assert_eq!(get("weather").note.as_deref(), Some("http"));
    assert_eq!(a.flows.len(), 1);
    assert_eq!(get("route").group, Some(0));
    assert_eq!(get("brief").group, None);
    let kind = |from: &str, to: &str| {
        a.links
            .iter()
            .find(|l| {
                matches!((l.from, l.to), (agentflow::Tip::Step(x), agentflow::Tip::Step(y))
                    if a.steps[x].id == from && a.steps[y].id == to)
            })
            .map(|l| (l.kind, l.label.clone()))
    };
    use agentflow::Kind as K;
    assert_eq!(kind("route", "guide"), Some((K::Reference, String::new())));
    assert_eq!(kind("fits", "book"), Some((K::Sequence, "yes".into())));
    assert_eq!(kind("book", "brief"), Some((K::Failure, String::new())));
    assert_eq!(
        kind("forecast", "fits"),
        Some((K::Sequence, String::new())),
        "chains"
    );
    assert_eq!(
        kind("forecast", "weather"),
        Some((K::Binding, String::new()))
    );
    assert!(
        a.links
            .iter()
            .any(|l| matches!(l.to, agentflow::Tip::Flow(0))),
        "an edge to the flow"
    );
    // Folded flows and global blocks.
    let Diagram::Agentflow(a) = ok(super::flows_examples::AGENTFLOW_COLLAPSED) else {
        panic!()
    };
    assert_eq!(a.dir, Dir::Right);
    assert!(a.flows[1].collapsed);
    assert!(
        !a.steps.iter().any(|s| s.id == "clean" || s.id == "tag"),
        "hidden in the fold"
    );
    let folded = a.steps.iter().find(|s| s.look == Look::Folded).unwrap();
    assert_eq!(folded.label, "Processing");
    assert_eq!(folded.note.as_deref(), Some("2 steps · folded"));
    let style = a.steps.iter().find(|s| s.id == "style").unwrap();
    assert_eq!(style.group, None, "global steps stay at the top");
    // Edges into and out of the fold join its summary step.
    let into = a
        .links
        .iter()
        .filter(|l| matches!(l.to, agentflow::Tip::Step(i) if a.steps[i].look == Look::Folded))
        .count();
    let out = a
        .links
        .iter()
        .filter(|l| matches!(l.from, agentflow::Tip::Step(i) if a.steps[i].look == Look::Folded))
        .count();
    assert_eq!((into, out), (1, 1));
    // Multi-line metadata and standard shape names.
    let Diagram::Agentflow(a) = ok("agentflow\n  fetch@{\n    shape: tool\n    params: \"city :: String\"\n    retry: 2\n  }\n  db@{ shape: cyl, label: \"Store\" }\n  fetch -. reads .-> db\n") else {
        panic!()
    };
    assert_eq!(
        a.steps[0].look,
        Look::Plain(Shape::Rect, Variant::Subroutine)
    );
    assert_eq!(a.steps[1].look, Look::Plain(Shape::Rect, Variant::Cylinder));
    assert_eq!(a.steps[1].label, "Store");
    assert_eq!(a.links[0].kind, K::Dotted);
    assert_eq!(a.links[0].label, "reads");
}

#[test]
fn agentflow_mistakes_say_their_line() {
    let cases: [(&str, usize, &str); 5] = [
        (
            "agentflow\n  flow a[\"A\"]\n    x --> y\n",
            2,
            "never closed",
        ),
        ("agentflow\n  end\n", 2, "no flow"),
        ("agentflow\n  a ~> b\n", 2, "not an edge"),
        ("agentflow\n  a -->\n", 2, "no step after"),
        ("agentflow\n  a@{ shape: task\n", 2, "never closed"),
    ];
    for (src, line, words) in cases {
        let (l, m) = error(src);
        assert_eq!(l, line, "{src}: {m}");
        assert!(m.contains(words), "{src}: {m}");
    }
}

#[test]
fn agentflow_layout_keeps_steps_in_their_flows() {
    let p = placed(super::flows_examples::AGENTFLOW);
    let nodes: Vec<Rect> = p
        .boxes
        .iter()
        .filter(|b| matches!(b.kind, BoxKind::Node(_)))
        .map(|b| b.rect)
        .collect();
    assert_eq!(nodes.len(), 7);
    no_overlap(&nodes, "steps");
    let planner = p
        .boxes
        .iter()
        .find(|b| b.kind == BoxKind::Group)
        .unwrap()
        .rect;
    for label in [
        "Plan the route",
        "Get forecast",
        "Fits the weather?",
        "Travel notes",
    ] {
        assert!(planner.contains(text_at(&p, label).center), "{label}");
    }
    assert!(!planner.contains(text_at(&p, "Weather API").center));
    // No line passes through a step.
    for (name, src, _) in all().filter(|(n, _, _)| n.starts_with("agentflow")) {
        let p = placed(src);
        let steps: Vec<Rect> = p
            .boxes
            .iter()
            .filter(|b| matches!(b.kind, BoxKind::Node(_)))
            .map(|b| b.rect)
            .collect();
        lines_clear(&p, &steps, &[], name);
    }
    // Lines back up the flow run on their own side: the `no` edge does not
    // cross the edges it runs beside.
    let p = placed(super::flows_examples::AGENTFLOW);
    let cross = |a: &[Pos2], b: &[Pos2]| {
        let o = |p: Pos2, q: Pos2, r: Pos2| (q - p).x * (r - p).y - (q - p).y * (r - p).x;
        a.windows(2).any(|w| {
            b.windows(2).any(|v| {
                o(w[0], w[1], v[0]) * o(w[0], w[1], v[1]) < 0.0
                    && o(v[0], v[1], w[0]) * o(v[0], v[1], w[1]) < 0.0
            })
        })
    };
    let solid: Vec<&PlacedLine> = p
        .lines
        .iter()
        .filter(|l| !l.dashed && l.color.is_none())
        .collect();
    for (i, a) in solid.iter().enumerate() {
        for b in &solid[i + 1..] {
            assert!(!cross(&a.points, &b.points), "two flow lines cross");
        }
    }
    // Failure edges are red with a cross; references are dashed.
    assert!(p.lines.iter().any(|l| l.color == Some(Tone::Crit)));
    assert!(p
        .shapes
        .iter()
        .any(|s| s.stroke == Some(Tone::Crit) && matches!(s.kind, ShapeKind::Polyline(_))));
    assert!(p
        .lines
        .iter()
        .any(|l| l.dashed && l.color == Some(Tone::Muted)));
    // The folded flow draws a stack behind its summary.
    let p = placed(super::flows_examples::AGENTFLOW_COLLAPSED);
    assert_eq!(
        p.boxes.iter().filter(|b| b.kind == BoxKind::Group).count(),
        2
    );
    assert!(p.shapes.iter().filter(|s| s.back).count() >= 2);
}

// ---------------------------------------------------------------- output

#[test]
fn flows_svg_is_balanced_escaped_and_safe() {
    for (name, source, _) in all() {
        let s = svg(source).unwrap_or_else(|| panic!("{name}"));
        assert!(balanced(&s), "{name}: unbalanced");
        assert!(!s.contains("NaN") && !s.contains("inf"), "{name}");
        assert!(
            !s.contains("<script") && !s.contains("href") && !s.contains("url("),
            "{name}"
        );
    }
    let hostile = [
        "usecase-beta\nactor A(\"</svg><script>x</script>\")\nA --> B(\"a & b\")\n",
        "swimlane-beta\nsubgraph l [\"<b>lane</b>\"]\n  a[\"</text>&\"] --> b\nend\n",
        "zenuml\n  title <script>\n  \"A<b>\"->B: </svg>&\n",
        "eventmodeling\ntf 01 ui A<b> { x: </svg> }\n",
        "agentflow\n  a[\"<script>\"]@{ shape: task, value: \"&<>\" } --> b\n",
    ];
    for src in hostile {
        if let Some(s) = svg(src) {
            assert!(balanced(&s), "{src}\n{s}");
            assert!(!s.contains("<script") && !s.contains("<b>"), "{src}\n{s}");
        }
    }
}

#[test]
fn flows_shapes_reach_the_shared_primitives() {
    for (name, source, _) in all() {
        let p = placed(source);
        let prims = paint::primitives(&p, &paint::Palette::light(), &|t, s| estimate(t) * s);
        let texts = prims
            .iter()
            .filter(|q| matches!(q.kind, paint::PrimKind::Text { .. }))
            .count();
        // Every label reaches the list (a rich label may take several).
        assert!(
            texts >= p.texts.iter().filter(|t| !t.text.trim().is_empty()).count(),
            "{name}"
        );
        assert!(prims.len() >= p.shapes.len() + p.lines.len(), "{name}");
        // Light and dark resolve differently.
        let dark = paint::primitives(&p, &paint::Palette::dark(), &|t, s| estimate(t) * s);
        assert_ne!(
            prims.iter().find_map(|q| q.fill),
            dark.iter().find_map(|q| q.fill),
            "{name}"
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

const PIECES: [&str; 52] = [
    "A",
    "B",
    "actor",
    "systemBoundary s",
    "end",
    "-->",
    "--",
    "--|>",
    "..> : include",
    "--o",
    "x--",
    "<--",
    "note for A \"n\"",
    "json J@{ \"a\": 1 }",
    "@{",
    "}",
    "{",
    "(",
    ")",
    "[",
    "]",
    "\"",
    ":::c",
    "<<s>>",
    "subgraph l",
    "-.->",
    "==>",
    "|t|",
    "@Actor",
    "A.m()",
    "A->B: x",
    "if (c)",
    "else",
    "try",
    "catch",
    "return x",
    "new X()",
    "x = A.m()",
    "tf 01 ui X",
    "rf 02 evt Y",
    "->> 01",
    "[[D]]",
    "data D",
    "flow f[\"F\"]",
    "global",
    "--x",
    "-.-",
    "connector c",
    "@{ view: collapsed }",
    "%%",
    "\n",
    "日本",
];

#[test]
fn flows_random_and_mutated_sources_never_panic_and_stay_bounded() {
    let started = std::time::Instant::now();
    let mut rng = Rng(0x00f1_0e5e_ed42);
    let headers = [
        "usecase-beta",
        "swimlane-beta LR",
        "zenuml",
        "eventmodeling",
        "agentflow TB",
    ];
    let examples: Vec<&str> = all().map(|(_, s, _)| *s).collect();
    for round in 0..400 {
        let header = headers[round % headers.len()];
        let mut body = String::new();
        for _ in 0..(rng.next() % 50) {
            body.push_str(rng.pick(&PIECES));
            body.push(if rng.next() % 3 == 0 { '\n' } else { ' ' });
        }
        let source = format!("{header}\n{body}");
        let (_, p) = prepare(&source, &estimate);
        if let Some(p) = p {
            assert!(p.size.x.is_finite() && p.size.y.is_finite());
            let s = paint::svg(&p, "x", &paint::Palette::light());
            assert!(balanced(&s));
        }
        let example = examples[round % examples.len()];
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
                _ => lines[i].push_str(rng.pick(&PIECES)),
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
fn flows_large_inputs_are_cut_to_the_limits_quickly() {
    let started = std::time::Instant::now();
    let mut uc = String::from("usecase-beta\n");
    for i in 0..300 {
        uc.push_str(&format!("actor A{i}\n"));
    }
    uc.push_str("systemBoundary s\n");
    for i in 0..800 {
        uc.push_str(&format!("  U{i}(\"{}\")\n", "x".repeat(i % 20)));
    }
    uc.push_str("end\n");
    for i in 0..1500 {
        uc.push_str(&format!("A{} --> U{}\n", i % 300, (i * 7) % 800));
    }
    let d = parse(&uc);
    let Diagram::UseCase(u) = d else {
        panic!("{:?}", d.problem())
    };
    assert!(u.elements.len() <= MAX_NODES && u.links.len() <= MAX_EDGES);
    let _ = prepare(&uc, &estimate);
    let mut lanes = String::from("swimlane-beta LR\n");
    for l in 0..40 {
        lanes.push_str(&format!("subgraph l{l} [Lane {l}]\n"));
        for i in 0..20 {
            lanes.push_str(&format!("  n{l}_{i}[Step {i}]\n"));
        }
        lanes.push_str("end\n");
    }
    for i in 0..900 {
        lanes.push_str(&format!(
            "n{}_{} --> n{}_{}\n",
            i % 40,
            i % 20,
            (i * 7) % 40,
            (i * 3) % 20
        ));
    }
    let _ = prepare(&lanes, &estimate);
    let mut zen = String::from("zenuml\n");
    for i in 0..300 {
        zen.push_str(&format!("P{}.m{i}() {{\n  Q{i}.n()\n}}\n", i % 70));
    }
    // Too deep is a mistake with its line.
    let deep: String = (0..40).map(|i| format!("A.m{i}() {{\n")).collect();
    assert!(matches!(
        parse(&format!("zenuml\n{deep}")),
        Diagram::Error { .. }
    ));
    let d = parse(&zen);
    let Diagram::ZenUml(z) = d else {
        panic!("{:?}", d.problem())
    };
    assert!(z.seq.participants.len() <= MAX_PARTICIPANTS);
    let _ = prepare(&zen, &estimate);
    let mut em = String::from("eventmodeling\n");
    for i in 0..900 {
        let kind = ["ui", "cmd", "evt", "rmo", "pcr"][i % 5];
        let link = if i > 0 {
            format!(" ->> {}", i / 2)
        } else {
            String::new()
        };
        em.push_str(&format!("tf {i} {kind} Ns{}.Thing{i}{link}\n", i % 9));
    }
    assert!(matches!(parse(&em), Diagram::EventModel(_)));
    let _ = prepare(&em, &estimate);
    let mut af = String::from("agentflow LR\n");
    for d in 0..6 {
        af.push_str(&format!("flow f{d}[\"F{d}\"]\n"));
    }
    for i in 0..800 {
        af.push_str(&format!(
            "s{i}[\"S{i}\"]@{{ shape: task }} --> s{}\n",
            (i * 7) % 800
        ));
    }
    for _ in 0..6 {
        af.push_str("end\n");
    }
    assert!(matches!(parse(&af), Diagram::Agentflow(_)));
    let _ = prepare(&af, &estimate);
    assert!(
        started.elapsed() < std::time::Duration::from_secs(60),
        "{:?}",
        started.elapsed()
    );
}

// ---------------------------------------------------------------- settings, themes and looks

#[test]
fn use_case_settings_animation_long_edges_and_theme_variables() {
    let src = super::flows_examples::USECASE_SETTINGS;
    let Diagram::UseCase(u) = ok(src) else {
        panic!()
    };
    let st = &u.settings;
    assert!((st.actor_size - 15.0 / FONT).abs() < 1e-3);
    assert!(st.case_bold && !st.actor_bold && st.rotate);
    assert_eq!(st.node_spacing, Some(60.0));
    assert_eq!(st.include, Some([0x2f, 0x7d, 0x4f]));
    let live = u
        .links
        .iter()
        .find(|l| l.id.as_deref() == Some("live"))
        .unwrap();
    assert_eq!(live.length, 2, "`--->` is two ranks long");
    assert_eq!(live.outline.flow, Some(60.0), "`animation: fast`");
    assert_eq!(live.outline.width, Some(2.5));
    let p = placed(src);
    // The animated edge's dashes run; the include line takes its colour.
    assert!(p
        .line_styles
        .iter()
        .any(|(_, s)| s.flow > 0.0 && s.width == Some(2.5)));
    assert!(p
        .lines
        .iter()
        .any(|l| l.dashed && l.color == Some(Tone::Rgb(0x2f, 0x7d, 0x4f, 255))));
    // Font sizes and weights; one palette colour per element.
    assert!(p
        .texts
        .iter()
        .any(|t| t.text == "Reader" && (t.size - 15.0 / FONT).abs() < 1e-3));
    assert!(p.texts.iter().any(|t| t.text == "Find a book" && t.strong));
    let fills: std::collections::HashSet<String> = p
        .shapes
        .iter()
        .filter(|s| matches!(s.kind, ShapeKind::Ellipse { radius, .. } if radius.x > 20.0))
        .map(|s| format!("{:?}", s.fill))
        .collect();
    assert_eq!(fills.len(), 3, "each use case its own colour: {fills:?}");
    // Known icons are drawn, not the neutral glyph with the name.
    assert!(!p.texts.iter().any(|t| t.text == "fa:user"));
    // A longer edge takes more room; the theme's use case fill applies.
    let short = placed("usecase-beta\nactor A\nA --> B\n");
    let long = placed("usecase-beta\nactor A\nA -----> B\n");
    assert!(
        long.size.x > short.size.x + 60.0,
        "{:?} {:?}",
        long.size,
        short.size
    );
    let themed = placed("---\nconfig:\n  themeVariables:\n    usecaseBkg: '#ffeecc'\n    usecaseActorBorder: '#aa0000'\n---\nusecase-beta\nactor A\nA --> B\n");
    assert!(themed
        .shapes
        .iter()
        .any(|s| s.fill == Some(Tone::Rgb(0xff, 0xee, 0xcc, 255))));
    assert!(themed
        .shapes
        .iter()
        .any(|s| s.stroke == Some(Tone::Rgb(0xaa, 0, 0, 255))));
}

#[test]
fn swimlanes_take_the_look_the_theme_and_edges_to_lanes_and_boxes() {
    let src = super::flows_examples::SWIMLANES_STYLED;
    let Diagram::Swimlane(s) = ok(src) else {
        panic!()
    };
    let p = placed(src);
    assert!(p.sketch, "look: handDrawn");
    assert!(p.theme.is_some(), "theme: forest");
    // Every edge is drawn, the two to a lane and to a box included.
    assert_eq!(s.flow.edges.len(), 5);
    assert_eq!(p.lines.len(), 5);
    assert!(p.line_styles.iter().any(|(_, st)| st.flow > 0.0), "animate");
    assert!(p
        .line_styles
        .iter()
        .any(|(_, st)| st.start == super::Mark::Circle && st.end == super::Mark::Circle));
    let nodes: Vec<Rect> = p
        .boxes
        .iter()
        .filter(|b| matches!(b.kind, BoxKind::Node(_)))
        .map(|b| b.rect)
        .collect();
    lines_clear(&p, &nodes, &[], "swimlanes-styled");
    // `logLevel` and other settings are read quietly.
    ok("---\nconfig:\n  logLevel: debug\n  swimlane:\n    useMaxWidth: false\n---\nswimlane-beta\n  subgraph a [A]\n    x --> y\n  end\n");
    // Edge curves: straight (`linear`) and stepped.
    for (curve, straight) in [("linear", true), ("step", false)] {
        let p = placed(&format!("---\nconfig:\n  flowchart:\n    curve: {curve}\n---\nswimlane-beta LR\n  subgraph a [A]\n    x[One]\n    y[Two]\n  end\n  subgraph b [B]\n    z[Three]\n  end\n  x --> y\n  y --> z\n  x --> z\n"));
        assert!(p.lines.iter().all(|l| l.points.len() >= 2));
        if straight {
            assert!(p.lines.iter().any(|l| l.points.len() == 2));
        }
    }
}

#[test]
fn zenuml_created_heads_refs_colours_and_comments() {
    use sequence::Item;
    let Diagram::ZenUml(z) = ok(super::flows_examples::ZENUML_MORE) else {
        panic!()
    };
    let s = &z.seq;
    let index = |label: &str| s.participants.iter().position(|p| p.1 == label).unwrap();
    assert_eq!(z.colors[index("Kiosk")], Some([0xff, 0xeb, 0xe6]));
    assert!(s.created[index("Ticket")].is_some(), "its head is at `new`");
    assert!(s.created[index("Kiosk")].is_none());
    assert!(s.frames.iter().any(|f| f.kind == "ref"));
    assert!(s
        .items
        .iter()
        .any(|i| matches!(i, Item::Note { text, .. } if text == "Settle the bill")));
    // Markdown in a comment.
    assert!(s
        .items
        .iter()
        .any(|i| matches!(i, Item::Note { text, .. } if text.contains(super::label::BOLD))));
    let p = placed(super::flows_examples::ZENUML_MORE);
    assert!(p
        .boxes
        .iter()
        .any(|b| b.paint.and_then(|q| q.fill) == Some(Tone::Rgb(0xff, 0xeb, 0xe6, 255))));
    // The created head sits below the others.
    let ticket = p
        .texts
        .iter()
        .filter(|t| t.text == "Ticket")
        .map(|t| t.center.y)
        .fold(f32::INFINITY, f32::min);
    let kiosk = p
        .texts
        .iter()
        .filter(|t| t.text == "Kiosk")
        .map(|t| t.center.y)
        .fold(f32::INFINITY, f32::min);
    assert!(ticket > kiosk + 40.0, "{ticket} {kiosk}");
    // `@return` on its own line makes the next message a reply.
    let Diagram::ZenUml(z) = ok("zenuml\n  A.m() {\n    @return\n    B->A: done\n  }\n") else {
        panic!()
    };
    assert!(z
        .seq
        .items
        .iter()
        .any(|i| matches!(i, Item::Message { text, dashed: true, .. } if text == "done")));
    // A comment on a participant's line is not drawn; `@Collections`.
    let Diagram::ZenUml(z) = ok("zenuml\n  // about A\n  @Collections A\n  A->B: hi\n") else {
        panic!()
    };
    assert!(!z.seq.items.iter().any(|i| matches!(i, Item::Note { .. })));
    assert_eq!(z.seq.kinds[0], sequence::Kind::Collections);
}

#[test]
fn agentflow_details_label_types_curves_animation_and_settings() {
    let src = super::flows_examples::AGENTFLOW_DETAILS;
    let Diagram::Agentflow(a) = ok(src) else {
        panic!()
    };
    let get = |id: &str| a.steps.iter().find(|s| s.id == id).unwrap();
    let find = get("find");
    assert!(
        find.label.contains(super::label::BOLD),
        "labelType: markdown"
    );
    assert!(find.detail.iter().any(|d| d == "Cite sources"));
    assert!(find.detail.iter().any(|d| d.contains("model small-model")));
    let sum = get("sum");
    assert!(sum
        .detail
        .iter()
        .any(|d| d.contains("Three bullet points") && d.contains("returns Summary")));
    assert_eq!(sum.min_size.x, 150.0);
    assert!(get("store").label.contains(super::label::ICON));
    assert_eq!(a.settings.node_spacing, Some(60.0));
    assert_eq!(a.settings.container_stroke, Some([0x8a, 0x5c, 0xd6]));
    let go = &a.links[0];
    assert_eq!(go.flow, Some(22.0));
    assert_eq!(a.links[1].curve, Some(super::Curve::Linear));
    let p = placed(src);
    assert!(p.line_styles.iter().any(|(_, s)| s.flow > 0.0));
    assert!(p.boxes.iter().any(|b| b.kind == BoxKind::Group
        && b.paint.and_then(|q| q.stroke) == Some(Tone::Rgb(0x8a, 0x5c, 0xd6, 255))));
    let sum_box = p
        .boxes
        .iter()
        .filter(|b| matches!(b.kind, BoxKind::Node(_)))
        .map(|b| b.rect)
        .find(|r| r.contains(text_at(&p, "Summarise").center))
        .unwrap();
    assert!(sum_box.width() >= 149.0);
    // The linear edge is straight segments: no smooth bends.
    assert!(p.texts.iter().any(|t| t.text.contains("returns Summary")));
}

#[test]
fn bold_titles_fit_their_cells() {
    // Lane headers, boundary titles and event model names are drawn bold
    // and measured bold: each fits inside the shape behind it.
    for (name, src, _) in all() {
        let p = placed(src);
        let cells: Vec<Rect> = p
            .shapes
            .iter()
            .filter_map(|s| match s.kind {
                ShapeKind::Rect { rect, .. } => Some(rect),
                _ => None,
            })
            .chain(p.boxes.iter().map(|b| b.rect))
            .collect();
        for t in p.texts.iter().filter(|t| t.strong && !t.ground) {
            let size = estimate(&super::label::bold(&t.text)) * t.size;
            let r = Rect::from_center_size(t.center, size);
            let inside = cells.iter().any(|c| c.expand(1.0).contains_rect(r));
            if name.starts_with("zenuml") {
                continue; // The sequence layout's own titles and heads.
            }
            assert!(
                inside || !cells.iter().any(|c| c.contains(t.center)),
                "{name}: bold {:?} overflows",
                t.text
            );
        }
    }
}
