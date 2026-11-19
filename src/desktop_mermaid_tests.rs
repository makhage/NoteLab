//! Mermaid slice: parsers for every type, layout invariants, SVG output,
//! `prepare`'s shapes, themes and hostile input.
use super::examples::ALL;
use super::*;
use std::f32::consts::TAU;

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
/// Whether a point lies inside a rectangle shrunk by `by`.
fn inside(r: Rect, p: Pos2, by: f32) -> bool {
    r.shrink(by).is_positive() && r.shrink(by).contains(p)
}
/// Points along a polyline.
fn samples(points: &[Pos2]) -> Vec<Pos2> {
    let mut out = Vec::new();
    for w in points.windows(2) {
        for k in 0..=8 {
            out.push(w[0] + (w[1] - w[0]) * (k as f32 / 8.0));
        }
    }
    out
}
/// Whether `p` is on the border of a node of this shape: just inside it
/// is inside, just outside it is not.
fn on_border(rect: Rect, shape: Shape, p: Pos2) -> bool {
    let d = p - rect.center();
    if d.length() < 1.0 {
        return false;
    }
    let step = d.normalized() * 2.5;
    let within = |q: Pos2| (layered::border(rect, shape, q) - q).length() < 0.01;
    within(p - step) && !within(p + step)
}
fn node_boxes(p: &Placed) -> Vec<Rect> {
    p.boxes
        .iter()
        .filter(|b| matches!(b.kind, BoxKind::Node(_)))
        .map(|b| b.rect)
        .collect()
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

// ---------------------------------------------------------------- common

#[test]
fn every_example_parses_lays_out_and_draws_its_labels() {
    for (name, source, labels) in ALL {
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
            let s = estimate(&t.text) * t.size;
            assert!(
                t.center.x - s.x / 2.0 >= -1.0 && t.center.x + s.x / 2.0 <= p.size.x + 1.0,
                "{name}: {:?} at {:?} outside {:?}",
                t.text,
                t.center,
                p.size
            );
        }
        assert!(!d.summary().is_empty());
    }
}

#[test]
fn comments_front_matter_titles_and_directives_are_read() {
    let src = "---\ntitle: My flow\nconfig:\n  theme: dark\n---\n%%{init: {'theme':'dark'}}%%\nflowchart LR\n  %% a comment\n  A --> B\n  accTitle: Hidden\n  accDescr {\n    many\n    lines\n  }\n";
    let Diagram::Flow(f) = ok(src) else { panic!() };
    assert_eq!(f.nodes.len(), 2);
    let p = placed(src);
    assert!(p.texts.iter().any(|t| t.text == "My flow" && t.size > 1.0));
}

#[test]
fn errors_name_the_line_and_the_reason() {
    let (line, msg) = error("flowchart TD\n  A --> B\n  C[unclosed --> D\n");
    assert_eq!(line, 3);
    assert!(msg.contains("never closed"), "{msg}");
    assert_eq!(error("flowchart TD\n  --> B\n").0, 2);
    assert_eq!(error("flowchart TD\n  A -->\n").0, 2);
    let (line, _) = error("sequenceDiagram\n  A->>B: hi\n  end\n");
    assert_eq!(line, 3);
    let (line, msg) = error("pie\n  \"Dogs\" : lots\n");
    assert_eq!((line, msg.contains("not a number")), (2, true));
    assert!(Diagram::Error {
        kind: "pie".into(),
        line: 2,
        message: "x".into()
    }
    .problem()
    .unwrap()
    .starts_with("Line 2: "));
    // Other types keep the not-supported card, with their name.
    assert_eq!(
        parse("notYetADiagram\n  A.b()"), // mm-flows: zenuml is drawn now
        Diagram::Unsupported("notYetADiagram".into())
    );
    assert!(svg("futureDiagram-beta\n a").is_none()); // mm-structure: block is drawn now
    let html = super::super::export::note_html("D", "```mermaid\npie\n  \"A\" : -1\n```\n");
    assert!(
        html.contains("Line 2: a slice&#39;s value cannot be negative"),
        "{html}"
    );
}

// ---------------------------------------------------------------- flowcharts

#[test]
fn flowchart_styles_clicks_subgraph_ids_and_shapes() {
    let src = "flowchart TD\n  classDef hot fill:#f96,stroke:#333,color:white,stroke-width:4px\n  classDef bad fill:url(x),stroke:var(--x)\n  A:::hot --> B\n  class B bad\n  style A stroke:red\n  click A \"javascript:alert(1)\"\n  click B call cb()\n  subgraph one [First]\n    direction LR\n    C[(Disk)] --> D[[Sub]]\n  end\n  B --> one\n  one --> E>Flag]\n  F[/Lean/] --> G[\\Trap/]\n";
    let Diagram::Flow(f) = ok(src) else { panic!() };
    let a = f.nodes.iter().find(|n| n.id == "A").unwrap();
    assert_eq!(a.colors.fill, Some([0xff, 0x99, 0x66]));
    assert_eq!(a.colors.stroke, Some([255, 0, 0]));
    assert_eq!(a.colors.color, Some([255, 255, 255]));
    let b = f.nodes.iter().find(|n| n.id == "B").unwrap();
    assert_eq!(b.colors, Colors::default(), "unsafe colours are ignored");
    assert_eq!(f.groups[0].dir, Some(Dir::Right));
    // A node first named elsewhere belongs to the subgraph that lists it
    // later; mentioning it again in an enclosing one keeps it inside.
    let Diagram::Flow(m) = ok("flowchart LR\n  a --> b\n  subgraph one\n    b\n  end\n  subgraph outer\n    subgraph inner\n      c\n    end\n    c --> d\n  end\n") else {
        panic!()
    };
    let group_of = |id: &str| {
        m.nodes
            .iter()
            .find(|n| n.id == id)
            .unwrap()
            .group
            .map(|g| m.groups[g].id.clone())
    };
    assert_eq!(group_of("a"), None);
    assert_eq!(group_of("b").as_deref(), Some("one"));
    assert_eq!(group_of("c").as_deref(), Some("inner"));
    assert_eq!(group_of("d").as_deref(), Some("outer"));
    assert!(
        f.nodes.iter().all(|n| n.id != "one"),
        "a subgraph id is not a node"
    );
    assert!(f.edges.iter().any(|e| e.to_group && e.to == 0));
    assert!(f.edges.iter().any(|e| e.from_group && e.from == 0));
    let variant = |id: &str| f.nodes.iter().find(|n| n.id == id).unwrap().variant;
    assert_eq!(variant("C"), Variant::Cylinder);
    assert_eq!(variant("D"), Variant::Subroutine);
    assert_eq!(variant("E"), Variant::Flag);
    assert_eq!(variant("F"), Variant::LeanRight);
    assert_eq!(variant("G"), Variant::TrapezoidDown);
    let svg = svg(src).unwrap();
    assert!(
        !svg.contains("javascript") && !svg.contains("<a"),
        "clicks are never links"
    );
    assert!(svg.contains("#ff9966"), "author colours reach the SVG");
}

#[test]
fn flowchart_edges_end_on_borders_and_avoid_other_nodes() {
    for src in [
        "graph TD\n A-->B & C & D\n B-->E\n C-->E\n D-->E\n A-->E\n A-->F-->G-->H-->E\n",
        "graph LR\n A-->B-->C-->D\n A-->D\n B-->D\n D-->A\n",
        "graph BT\n A-->B\n A-->C\n C-->D\n B-->D\n A-->D\n",
        "graph TD\n A{Choose} -->|one| B((Round))\n A -->|two| C{{Hex}}\n B --> D([Done])\n C --> D\n A --> D\n",
    ] {
        let Diagram::Flow(f) = parse(src) else {
            panic!("{src}")
        };
        let laid = layout_flow(&f, &estimate);
        let rects = node_boxes(&laid);
        no_overlap(&rects, src);
        for (e, line) in f.edges.iter().zip(&laid.lines) {
            let (ra, rb) = (rects[e.from], rects[e.to]);
            let (sa, sb) = (f.nodes[e.from].shape, f.nodes[e.to].shape);
            let (first, last) = (line.points[0], *line.points.last().unwrap());
            assert!(
                on_border(ra, sa, first),
                "{src}: start {first:?} not on {ra:?}"
            );
            assert!(on_border(rb, sb, last), "{src}: end {last:?} not on {rb:?}");
            for p in samples(&line.points) {
                for (k, r) in rects.iter().enumerate() {
                    if k != e.from && k != e.to {
                        assert!(
                            !inside(*r, p, 2.0),
                            "{src}: edge {}→{} crosses node {k} at {p:?}",
                            e.from,
                            e.to
                        );
                    }
                }
            }
        }
    }
}

#[test]
fn subgraphs_never_overlap_outside_nodes_or_each_other() {
    let src = "flowchart TD\n  A --> B\n  subgraph one [One]\n    B --> C\n    subgraph inner [Inner]\n      C --> D\n    end\n  end\n  subgraph two [Two]\n    E --> F\n  end\n  A --> E\n  D --> G\n  F --> G\n  A --> G\n  X --> D\n";
    let Diagram::Flow(f) = ok(src) else { panic!() };
    let laid = layout_flow(&f, &estimate);
    let groups: Vec<Rect> = laid
        .boxes
        .iter()
        .filter(|b| b.kind == BoxKind::Group)
        .map(|b| b.rect)
        .collect();
    assert_eq!(groups.len(), 3);
    let nodes = node_boxes(&laid);
    let rect_of = |title: &str| -> Rect {
        let t = laid.texts.iter().find(|t| t.text == title).unwrap();
        *groups
            .iter()
            .filter(|g| g.contains(t.center))
            .min_by(|a, b| a.area().total_cmp(&b.area()))
            .unwrap()
    };
    let (one, inner, two) = (rect_of("One"), rect_of("Inner"), rect_of("Two"));
    assert!(one.contains_rect(inner));
    assert!(!one.intersects(two));
    for (v, node) in f.nodes.iter().enumerate() {
        let mut g = node.group;
        let mut mine = Vec::new();
        while let Some(k) = g {
            mine.push(f.groups[k].title.as_str());
            g = f.groups[k].parent;
        }
        for (title, r) in [("One", one), ("Inner", inner), ("Two", two)] {
            if mine.contains(&title) {
                assert!(r.contains_rect(nodes[v]), "{} outside {title}", node.id);
            } else {
                assert!(!r.intersects(nodes[v]), "{} overlaps {title}", node.id);
            }
        }
    }
    // Edges stay out of nodes here too.
    for (e, line) in f.edges.iter().zip(&laid.lines) {
        for p in samples(&line.points) {
            for (k, r) in nodes.iter().enumerate() {
                if k != e.from && k != e.to {
                    assert!(
                        !inside(*r, p, 2.0),
                        "edge {}→{} crosses node {k}",
                        e.from,
                        e.to
                    );
                }
            }
        }
    }
}

// ---------------------------------------------------------------- sequence

#[test]
fn sequence_frames_activations_numbers_and_boxes() {
    let src = "sequenceDiagram\n  title Talk\n  box Aqua Team\n    participant A\n    participant B\n  end\n  autonumber 10 5\n  A->>+B: one\n  loop Daily\n    B-->>A: two\n    rect rgb(200, 220, 255)\n      A-)B: three\n    end\n  end\n  activate A\n  alt yes\n    A-xB: four\n  else no\n    A--)B: five\n  end\n  deactivate A\n  B-->>-A: six\n  Note left of A: left\n  Note over A,B: both\n";
    let Diagram::Sequence(s) = ok(src) else {
        panic!()
    };
    assert_eq!(s.title.as_deref(), Some("Talk"));
    assert_eq!(s.boxes[0].label, "Team");
    assert_eq!(s.boxes[0].members, vec![0, 1]);
    let kinds: Vec<&str> = s.frames.iter().map(|f| f.kind.as_str()).collect();
    assert_eq!(kinds, ["loop", "rect", "alt"]);
    assert!(s.frames[1].color.is_some());
    let numbers: Vec<Option<u32>> = s
        .items
        .iter()
        .filter_map(|i| match i {
            Item::Message { number, .. } => Some(*number),
            _ => None,
        })
        .collect();
    assert_eq!(numbers[..3], [Some(10), Some(15), Some(20)]);
    assert!(matches!(s.items[3], Item::Message { cross: true, .. }));
    assert!(matches!(s.items[2], Item::Message { open: true, .. }));
    let acts = s
        .events
        .iter()
        .filter(|e| matches!(e, sequence::Event::Activate(_)))
        .count();
    let deacts = s
        .events
        .iter()
        .filter(|e| matches!(e, sequence::Event::Deactivate(_)))
        .count();
    assert_eq!((acts, deacts), (2, 2));
    assert!(s
        .events
        .iter()
        .any(|e| matches!(e, sequence::Event::Section(_, l) if l == "no")));
    let p = layout_sequence(&s, &estimate);
    let rects = p
        .shapes
        .iter()
        .filter(|s| s.back && matches!(s.kind, ShapeKind::Rect { .. }))
        .count();
    assert!(rects >= 5, "frames, the box and two bars: {rects}");
    assert!(p.texts.iter().any(|t| t.text == "[Daily]"));
    assert!(p.texts.iter().any(|t| t.text == "15"));
    assert_eq!(error("sequenceDiagram\n A->>B: x\n else nope\n").0, 3);
    assert_eq!(error("sequenceDiagram\n loop x\n A->>B: y\n").0, 2);
    assert_eq!(error("sequenceDiagram\n A->>B: x\n what is this\n").0, 3);
    assert_eq!(error("sequenceDiagram\n Note A: x\n").0, 2);
    let deep: String = (0..12).map(|i| format!(" loop L{i}\n")).collect();
    assert_eq!(error(&format!("sequenceDiagram\n{deep}")).0, 10);
}

// ---------------------------------------------------------------- class

#[test]
fn class_members_relations_namespaces_and_notes() {
    let Diagram::Class(c) = ok(super::examples::CLASS) else {
        panic!()
    };
    let animal = &c.classes[0];
    assert_eq!(animal.annotation.as_deref(), Some("interface"));
    assert_eq!(animal.attributes.len(), 2);
    assert!(animal.methods[0].is_abstract && animal.methods[0].text == "+makeSound() void");
    assert!(animal.methods[1].is_static);
    let egg = c.classes.iter().find(|k| k.id == "Egg").unwrap();
    assert_eq!(egg.namespace, Some(0));
    assert_eq!(c.namespaces, ["Pond"]);
    let rel = |a: &str, b: &str| {
        c.relations
            .iter()
            .find(|r| c.classes[r.from].id == a && c.classes[r.to].id == b)
            .unwrap()
            .clone()
    };
    assert_eq!(rel("Animal", "Duck").start, class::Mark::Triangle);
    let lays = rel("Duck", "Egg");
    assert_eq!(
        (
            lays.start,
            lays.from_card.as_str(),
            lays.to_card.as_str(),
            lays.label.as_str()
        ),
        (class::Mark::Filled, "1", "many", "lays")
    );
    assert_eq!(rel("Fish", "Fin").start, class::Mark::Hollow);
    let eats = rel("Zebra", "Grass");
    assert!(eats.dashed && eats.end == class::Mark::Arrow);
    assert_eq!(c.notes.len(), 1);
    let Diagram::Class(d) = ok("classDiagram\n  class Box~T~\n  Box : +List~int~ items\n  Box : +get(i int) T\n  A <|--|> B\n  C ()-- D\n  E --() F\n  <<abstract>> A\n  class G[\"Shown name\"]\n") else {
        panic!()
    };
    assert_eq!(d.classes[0].label, "Box<T>");
    assert_eq!(d.classes[0].attributes[0].text, "+List<int> items");
    assert!(d.classes[0].methods[0].method);
    assert_eq!(
        (d.relations[0].start, d.relations[0].end),
        (class::Mark::Triangle, class::Mark::Triangle)
    );
    assert_eq!(d.relations[1].start, class::Mark::Lollipop);
    assert_eq!(d.relations[2].end, class::Mark::Lollipop);
    assert!(d.classes.iter().any(|k| k.label == "Shown name"));
    assert_eq!(error("classDiagram\n class A {\n +x\n").0, 2);
    assert_eq!(error("classDiagram\n A --\n").0, 2);
    // Orthogonal edges: runs are horizontal or vertical.
    let p = placed(super::examples::CLASS);
    no_overlap(&node_boxes(&p), "class");
    // Orthogonal edges: every run is straight across or down, except the
    // short pieces of rounded corners.
    for l in p.lines.iter().filter(|l| !l.quiet && l.points.len() >= 2) {
        for w in l.points.windows(2) {
            let d = w[1] - w[0];
            assert!(
                d.x.abs() < 2.6 || d.y.abs() < 0.5 || d.length() < 6.0,
                "{:?}",
                l.points
            );
        }
    }
    assert!(
        p.shapes
            .iter()
            .filter(|s| matches!(s.kind, ShapeKind::Polygon(_)))
            .count()
            >= 4,
        "triangles and diamonds"
    );
}

// ---------------------------------------------------------------- state

#[test]
fn state_scopes_composites_choices_regions_and_notes() {
    let Diagram::State(s) = ok(super::examples::STATE) else {
        panic!()
    };
    let id = |name: &str| s.states.iter().position(|x| x.id == name).unwrap();
    let working = id("Working");
    assert!(s.composite(working));
    assert_eq!(s.regions[&working], 2);
    assert_eq!(s.states[id("Listening")].region, 1);
    assert_eq!(s.states[id("check")].kind, state::Kind::Choice);
    let starts = s
        .states
        .iter()
        .filter(|x| x.kind == state::Kind::Start)
        .count();
    assert_eq!(starts, 3, "one at the top and one per region of Working");
    assert!(s.transitions.iter().any(|t| t.label == "push"));
    assert_eq!(s.notes.len(), 1);
    let Diagram::State(f) = ok("stateDiagram-v2\n  state fork_state <<fork>>\n  [*] --> fork_state\n  fork_state --> A\n  fork_state --> B\n  state join_state <<join>>\n  A --> join_state\n  B --> join_state\n  state \"A long name\" as L\n  L : first line\n  L : second line\n  note left of L\n    two\n    lines\n  end note\n  direction LR\n") else {
        panic!()
    };
    assert_eq!(
        f.states
            .iter()
            .filter(|x| matches!(x.kind, state::Kind::Fork | state::Kind::Join))
            .count(),
        2
    );
    let l = f.states.iter().find(|x| x.id == "L").unwrap();
    assert_eq!((l.label.as_str(), l.descr.len()), ("A long name", 2));
    assert_eq!(f.notes[0].text, "two\nlines");
    assert_eq!(f.dir, Dir::Right);
    assert_eq!(error("stateDiagram-v2\n state X {\n A --> B\n").0, 2);
    assert_eq!(error("stateDiagram-v2\n --\n").0, 2);
    assert_eq!(error("stateDiagram-v2\n note right of A\n x\n").0, 2);
    let p = placed(super::examples::STATE);
    no_overlap(
        &p.boxes
            .iter()
            .filter(|b| matches!(b.kind, BoxKind::Node(_) | BoxKind::Note))
            .map(|b| b.rect)
            .collect::<Vec<_>>(),
        "state",
    );
    assert!(p.boxes.iter().any(|b| b.kind == BoxKind::Group));
    assert!(
        p.lines.iter().any(|l| l.dashed && l.quiet),
        "the region separator"
    );
}

// ---------------------------------------------------------------- ER and requirements

#[test]
fn er_entities_attributes_and_cardinalities() {
    let Diagram::Er(e) = ok(super::examples::ER) else {
        panic!()
    };
    assert_eq!(e.entities.len(), 4);
    let c = &e.entities[0];
    assert_eq!(c.attributes[1].keys, ["PK"]);
    assert_eq!(c.attributes[1].comment, "unique");
    assert_eq!(c.attributes[2].keys, ["UK"]);
    use er::Card::*;
    assert_eq!(
        (e.relations[0].from_card, e.relations[0].to_card),
        (ExactlyOne, ZeroOrMore)
    );
    assert_eq!(
        (e.relations[1].from_card, e.relations[1].to_card),
        (ExactlyOne, OneOrMore)
    );
    assert_eq!(
        (
            e.relations[2].from_card,
            e.relations[2].to_card,
            e.relations[2].identifying
        ),
        (OneOrMore, OneOrMore, false)
    );
    let Diagram::Er(f) = ok("erDiagram\n  p[Person] {\n    string name PK, FK\n  }\n  \"Big Thing\" |o--o| p : \"has a\"\n") else {
        panic!()
    };
    assert_eq!(f.entities[0].label, "Person");
    assert_eq!(f.entities[0].attributes[0].keys, ["PK", "FK"]);
    assert_eq!(f.entities[1].id, "Big Thing");
    assert_eq!(f.relations[0].label, "has a");
    assert_eq!(error("erDiagram\n A {\n string\n }\n").0, 3);
    assert_eq!(error("erDiagram\n A --- B : x\n").0, 2);
    let p = placed(super::examples::ER);
    no_overlap(&node_boxes(&p), "er");
    assert!(
        p.shapes
            .iter()
            .filter(|s| matches!(s.kind, ShapeKind::Polyline(_)))
            .count()
            >= 12
    );
    assert!(p
        .shapes
        .iter()
        .any(|s| matches!(s.kind, ShapeKind::Ellipse { .. })));
}

#[test]
fn requirement_boxes_fields_and_relationships() {
    let Diagram::Requirement(r) = ok(super::examples::REQUIREMENT) else {
        panic!()
    };
    assert_eq!(r.boxes.len(), 3);
    assert_eq!(r.boxes[0].fields[2], ("Risk".to_owned(), "High".to_owned()));
    assert_eq!(r.boxes[1].kind, "Functional Requirement");
    assert_eq!(r.boxes[2].kind, "Element");
    assert_eq!(r.relations.len(), 2);
    let Diagram::Requirement(b) =
        ok("requirementDiagram\n  element a {\n  }\n  element b {\n  }\n  b <- traces - a\n")
    else {
        panic!()
    };
    assert_eq!(
        (
            b.relations[0].from,
            b.relations[0].to,
            b.relations[0].kind.as_str()
        ),
        (0, 1, "traces")
    );
    assert_eq!(error("requirementDiagram\n a - likes -> b\n").0, 2);
    assert_eq!(
        error("requirementDiagram\n requirement x {\n colour: red\n }\n").0,
        3
    );
}

// ---------------------------------------------------------------- gantt

#[test]
fn gantt_dates_dependencies_lengths_and_states() {
    let Diagram::Gantt(g) = ok(super::examples::GANTT) else {
        panic!()
    };
    let t = |id: &str| {
        g.tasks
            .iter()
            .find(|t| t.id.as_deref() == Some(id))
            .unwrap()
            .clone()
    };
    let day = 1440;
    let jan1 = crate::date_format::days(crate::dates::Date::parse("2024-01-01").unwrap()) * day;
    assert_eq!(t("a1").start, jan1);
    // Five working days from Monday 1 January end on Saturday 6th.
    assert_eq!(t("a1").end, jan1 + 5 * day);
    assert!(t("a1").done && t("a2").active && t("b1").crit && t("m1").milestone);
    assert_eq!(t("a2").start, t("a1").end);
    assert!(t("b1").start >= t("a2").end && t("b2").start >= t("b1").end);
    assert!(
        t("b1").end - t("b1").start >= 14 * day,
        "ten working days span two weekends"
    );
    assert_eq!(t("m1").start, t("m1").end);
    assert_eq!(g.sections, ["Design", "Build"]);
    let Diagram::Gantt(h) = ok("gantt\n  dateFormat YYYY-MM-DD HH:mm\n  todayMarker off\n  A : a, 2024-03-01 09:00, 3h\n  B : b, after c, 30m\n  C : c, after a, 1h\n  D : d, 2024-03-01 08:00, until b\n") else {
        panic!()
    };
    let ht = |id: &str| {
        h.tasks
            .iter()
            .find(|t| t.id.as_deref() == Some(id))
            .unwrap()
            .clone()
    };
    assert_eq!(ht("a").end - ht("a").start, 180);
    assert_eq!(ht("c").start, ht("a").end);
    assert_eq!(ht("b").start, ht("c").end);
    assert_eq!(ht("d").end, ht("b").start);
    assert!(h.today.is_none());
    assert_eq!(error("gantt\n  A : 2024-13-01, 1d\n").0, 2);
    assert!(error("gantt\n  A : a, after zz, 1d\n").1.contains("zz"));
    assert_eq!(error("gantt\n  A : 3d\n").0, 2);
    assert_eq!(error("gantt\n  Just words\n").0, 2);
    // Bars follow their dependencies on the page too.
    let p = placed(super::examples::GANTT);
    let bars: Vec<Rect> = p
        .shapes
        .iter()
        .filter_map(|s| match s.kind {
            ShapeKind::Rect { rect, .. } if !s.back => Some(rect),
            _ => None,
        })
        .collect();
    assert_eq!(bars.len(), 4);
    for w in bars.windows(2) {
        assert!(
            w[1].left() >= w[0].right() - 0.5 && w[1].top() > w[0].top(),
            "{bars:?}"
        );
    }
    assert!(
        p.shapes
            .iter()
            .any(|s| matches!(s.kind, ShapeKind::Polygon(_))),
        "the milestone"
    );
    assert!(
        p.texts.iter().any(|t| t.text.starts_with("Jan")),
        "axis labels use axisFormat"
    );
}

// ---------------------------------------------------------------- charts

#[test]
fn pie_slices_add_up_to_a_full_turn() {
    let Diagram::Pie(pie) = ok(super::examples::PIE) else {
        panic!()
    };
    assert!(pie.show_data);
    assert_eq!(pie.title.as_deref(), Some("Pets adopted"));
    assert_eq!(pie.slices[1], ("Cats".to_owned(), 85.5));
    let p = placed(super::examples::PIE);
    let turn: f32 = p
        .shapes
        .iter()
        .filter_map(|s| match s.kind {
            ShapeKind::Wedge { start, end, .. } => Some(end - start),
            _ => None,
        })
        .sum();
    assert!((turn - TAU).abs() < 1e-3, "{turn}");
    assert!(p.texts.iter().any(|t| t.text == "Dogs  [386]"));
    assert!(p.texts.iter().any(|t| t.text.ends_with('%')));
    let Diagram::Pie(t) = ok("pie title Fruit\n  \"Apples\" : 1\n") else {
        panic!()
    };
    assert_eq!(t.title.as_deref(), Some("Fruit"));
    assert_eq!(error("pie\n  \"A\" : 0\n").0, 2);
}

#[test]
fn quadrant_xy_and_sankey_charts() {
    let Diagram::Quadrant(q) = ok(super::examples::QUADRANT) else {
        panic!()
    };
    assert_eq!(q.x_axis, ("Low Reach".to_owned(), "High Reach".to_owned()));
    assert_eq!(q.quadrants[0], "We should expand");
    assert_eq!(q.points.len(), 4);
    assert_eq!(error("quadrantChart\n  P: [1.2, 0.5]\n").0, 2);
    let p = placed(super::examples::QUADRANT);
    let a = p
        .texts
        .iter()
        .find(|t| t.text == "Campaign A")
        .unwrap()
        .center;
    let d = p
        .texts
        .iter()
        .find(|t| t.text == "Campaign D")
        .unwrap()
        .center;
    assert!(a.x < d.x && a.y < d.y, "x grows right, y grows up");
    let Diagram::XyChart(x) = ok(super::examples::XY) else {
        panic!()
    };
    assert_eq!(x.categories.len(), 12);
    assert_eq!(x.y_range, Some((4000.0, 11000.0)));
    assert_eq!(x.series.len(), 2);
    let Diagram::XyChart(h) =
        ok("xychart-beta horizontal\n  x-axis \"Month\" 1 --> 3\n  bar [1, 2, 3]\n")
    else {
        panic!()
    };
    assert!(h.horizontal && h.x_range == Some((1.0, 3.0)));
    assert!(
        placed("xychart-beta horizontal\n  bar [1, 2, 3]\n")
            .shapes
            .len()
            >= 3
    );
    assert_eq!(error("xychart-beta\n  bar [1, two]\n").0, 2);
    let Diagram::Sankey(s) = ok(super::examples::SANKEY) else {
        panic!()
    };
    assert!(s.nodes.contains(&"Biofuel imports".to_owned()));
    assert_eq!(error("sankey-beta\n a,b,1\n b,a,1\n").0, 3);
    assert_eq!(error("sankey-beta\n a,b\n").0, 2);
    let p = placed(super::examples::SANKEY);
    assert!(p
        .shapes
        .iter()
        .any(|s| matches!(s.kind, ShapeKind::Band { .. })));
}

// ---------------------------------------------------------------- journey, timeline, mind map, git

#[test]
fn journey_and_timeline() {
    let Diagram::Journey(j) = ok(super::examples::JOURNEY) else {
        panic!()
    };
    assert_eq!(j.actors, ["Me", "Cat"]);
    assert_eq!(j.tasks[2].actors, [0, 1]);
    assert_eq!(j.tasks[1].score, 3);
    assert_eq!(j.tasks[3].section, 1);
    assert_eq!(error("journey\n  Task: 6: Me\n").0, 2);
    // Faces sit higher for better scores.
    let p = placed(super::examples::JOURNEY);
    let faces: Vec<f32> = p
        .shapes
        .iter()
        .filter_map(|s| match s.kind {
            ShapeKind::Ellipse { center, radius } if radius.x > 10.0 => Some(center.y),
            _ => None,
        })
        .collect();
    assert_eq!(faces.len(), 5);
    assert!(faces[0] < faces[1] && faces[1] < faces[2]);
    let Diagram::Timeline(t) = ok(super::examples::TIMELINE) else {
        panic!()
    };
    assert_eq!(t.periods[1].events, ["Facebook", "Google"]);
    assert_eq!(t.periods[3].events, ["Twitter", "Spotify"]);
    assert_eq!(t.periods[2].section, Some(1));
    assert_eq!(error("timeline\n  : orphan\n").0, 2);
}

#[test]
fn mind_map_tree_shapes_and_layout() {
    let Diagram::Mindmap(m) = ok(super::examples::MINDMAP) else {
        panic!()
    };
    assert_eq!(m.nodes[0].shape, mindmap::MShape::Circle);
    assert_eq!(m.icons, 1);
    let shape = |l: &str| m.nodes.iter().find(|n| n.label == l).unwrap().shape;
    assert_eq!(shape("On features"), mindmap::MShape::Square);
    assert_eq!(shape("Pen and paper"), mindmap::MShape::Rounded);
    assert_eq!(shape("Mermaid"), mindmap::MShape::Hexagon);
    assert_eq!(shape("Bang"), mindmap::MShape::Bang);
    assert_eq!(m.nodes.iter().filter(|n| n.depth == 1).count(), 3);
    assert_eq!(error("mindmap\n  a\n  b\n").0, 3);
    // Children sit beyond their parent, stacked around its middle.
    let p = placed(super::examples::MINDMAP);
    let center = |label: &str| p.texts.iter().find(|t| t.text == label).unwrap().center;
    let rect = |label: &str| {
        p.boxes
            .iter()
            .map(|b| b.rect)
            .filter(|r| r.contains(center(label)))
            .min_by(|a, b| a.area().total_cmp(&b.area()))
            .unwrap()
    };
    let root = center("Mind maps");
    for (parent, kids) in [
        ("Origins", vec!["Long history", "Popularisation"]),
        ("Tools", vec!["Pen and paper", "Mermaid", "Bang"]),
    ] {
        let pc = center(parent);
        let side = (pc.x - root.x).signum();
        for k in &kids {
            assert!((center(k).x - pc.x) * side > 20.0, "{k} beyond {parent}");
        }
        // The stack of children is centred on its parent.
        let top = kids.iter().map(|k| rect(k).top()).fold(f32::MAX, f32::min);
        let bottom = kids
            .iter()
            .map(|k| rect(k).bottom())
            .fold(f32::MIN, f32::max);
        let mid = (top + bottom) / 2.0;
        assert!(
            (mid - pc.y).abs() < 4.0,
            "{parent} at {} kids around {mid}",
            pc.y
        );
    }
    // mm-polish: icons are drawn now, so no note says they are not.
    assert!(!p.texts.iter().any(|t| t.text.contains("Icons")));
    assert!(m.nodes.iter().any(|n| n.icon.is_some()));
    no_overlap(&node_boxes(&p), "mindmap");
}

#[test]
fn git_commits_branches_merges_and_cherry_picks() {
    let Diagram::Git(g) = ok(super::examples::GIT) else {
        panic!()
    };
    assert_eq!(
        g.branches
            .iter()
            .map(|b| b.name.as_str())
            .collect::<Vec<_>>(),
        ["main", "develop", "hotfix"]
    );
    let merge = g.commits.iter().find(|c| c.merge).unwrap();
    assert_eq!(merge.parents.len(), 2);
    assert_eq!(merge.tags, ["v1.0"]);
    assert!(g.commits.iter().any(|c| c.kind == git::Kind::Highlight));
    assert!(g.commits.iter().any(|c| c.kind == git::Kind::Reverse));
    assert!(g.commits.iter().any(|c| c.cherry.is_some()));
    assert_eq!(error("gitGraph\n  checkout nope\n").0, 2);
    assert_eq!(error("gitGraph\n  commit\n  merge main\n").0, 3);
    assert_eq!(
        error("gitGraph\n  commit id: \"a\"\n  commit id: \"a\"\n").0,
        3
    );
    assert_eq!(error("gitGraph\n  cherry-pick id: \"x\"\n").0, 2);
    let Diagram::Git(v) = ok("gitGraph TB:\n  commit\n  branch b order: 0\n  commit\n") else {
        panic!()
    };
    assert_eq!(v.flow, git::Flow::TopBottom);
    let p = placed(super::examples::GIT);
    let colours: std::collections::HashSet<String> = p
        .lines
        .iter()
        .filter_map(|l| l.color.map(|c| format!("{c:?}")))
        .collect();
    assert!(colours.len() >= 3);
    assert!(
        p.shapes
            .iter()
            .filter(|s| matches!(s.kind, ShapeKind::Ellipse { .. }))
            .count()
            >= 8
    );
}

// ---------------------------------------------------------------- output

#[test]
fn svg_is_balanced_escaped_and_light() {
    for (name, source, _) in ALL {
        let s = svg(source).unwrap_or_else(|| panic!("{name}"));
        assert!(
            s.starts_with("<svg") && s.trim_end().ends_with("</svg>"),
            "{name}"
        );
        assert!(balanced(&s), "{name}: unbalanced\n{s}");
        assert!(!s.contains("NaN") && !s.contains("inf"), "{name}");
    }
    let s = svg("flowchart LR\n  A[\"<b>&amp; 'q'\"] --> B[\"</svg><script>\"]\n").unwrap();
    assert!(
        // mm-polish: `<b>` is bold now; other tags stay escaped text.
        balanced(&s)
            && !s.contains("<script")
            && s.contains("font-weight=\"bold\"")
            && s.contains("&amp; &#39;q&#39;")
            && s.contains("&lt;/svg&gt;&lt;script&gt;"),
        "{s}"
    );
    assert!(s.contains("#1a2a3f"), "light ink");
}

#[test]
fn prepare_gives_each_type_its_shapes() {
    use std::collections::HashSet;
    for (name, source, _) in ALL {
        let p = placed(source);
        let mut kinds: HashSet<&str> = HashSet::new();
        for s in &p.shapes {
            kinds.insert(match s.kind {
                ShapeKind::Rect { .. } => "rect",
                ShapeKind::Ellipse { .. } => "ellipse",
                ShapeKind::Polygon(_) => "polygon",
                ShapeKind::Polyline(_) => "polyline",
                ShapeKind::Wedge { .. } => "wedge",
                ShapeKind::Band { .. } => "band",
            });
        }
        let want: &[&str] = match name {
            "pie" => &["wedge", "rect"],
            "sankey" => &["band", "rect"],
            "gantt" => &["rect", "polygon"],
            "gitgraph" => &["ellipse", "rect", "polygon"],
            "journey" => &["ellipse", "polyline"],
            "quadrant" => &["rect", "ellipse"],
            "xychart" => &["rect", "polyline", "ellipse"],
            "class" => &["polygon"],
            "er" => &["polyline", "ellipse", "rect"],
            "sequence" => &["rect", "ellipse", "polygon"],
            "mindmap" => &["polygon", "polyline"],
            "timeline" => &["ellipse"],
            "state" => &["ellipse"],
            "flowchart" => &["polygon", "ellipse"],
            _ => &[],
        };
        for w in want {
            assert!(kinds.contains(w), "{name}: no {w} in {kinds:?}");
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
fn colours_follow_the_appearance() {
    let p = placed(super::examples::PIE);
    let measure = |t: &str, s: f32| estimate(t) * s;
    let light = paint::primitives(&p, &paint::Palette::light(), &measure);
    let dark = paint::primitives(&p, &paint::Palette::dark(), &measure);
    let ink = |prims: &[paint::Prim]| {
        prims
            .iter()
            .find_map(|q| match &q.kind {
                paint::PrimKind::Text { text, .. } if text.starts_with("Dogs") => q.fill,
                _ => None,
            })
            .unwrap()
    };
    assert_eq!(ink(&light), [26, 42, 63, 255]);
    assert_eq!(ink(&dark), [221, 225, 232, 255]);
    let slice = |prims: &[paint::Prim]| {
        prims
            .iter()
            .find(|q| matches!(q.kind, paint::PrimKind::Shape(ShapeKind::Wedge { .. })))
            .unwrap()
            .fill
    };
    assert_ne!(slice(&light), slice(&dark));
    // On screen, the app's tokens for this frame's appearance.
    super::super::theme::set_dark(true);
    let now = paint::Palette::current();
    super::super::theme::set_dark(false);
    assert!(now.dark);
    assert_eq!(now.rgba(Tone::Ink), [221, 225, 232, 255]);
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

const PIECES: [&str; 48] = [
    "A",
    "B",
    "[*]",
    "-->",
    "--",
    "..",
    "|",
    ":",
    ";",
    "\"",
    "{",
    "}",
    "[",
    "]",
    "(",
    ")",
    "((",
    "))",
    "<<",
    ">>",
    "<|--",
    "*--",
    "o--",
    "||--o{",
    "}|..|{",
    "end",
    "loop x",
    "alt",
    "else",
    "subgraph s",
    "state X {",
    "section S",
    "title T",
    "after a",
    "1d",
    "2024-01-01",
    ":::c",
    "%%",
    "\n",
    "\n  ",
    "\t",
    "é",
    "日本",
    "-1",
    "1e309",
    "NaN",
    "0.5",
    ",",
];

#[test]
fn random_and_mutated_sources_never_panic_and_stay_bounded() {
    let started = std::time::Instant::now();
    let mut rng = Rng(0x5eed_1234_abcd);
    let headers: Vec<&str> = ALL
        .iter()
        .map(|(_, s, _)| {
            s.lines()
                .find(|l| !l.trim().is_empty() && !l.trim().starts_with("%%"))
                .unwrap()
        })
        .collect();
    for round in 0..300 {
        let header = headers[round % headers.len()];
        let mut body = String::new();
        for _ in 0..(rng.next() % 60) {
            body.push_str(rng.pick(&PIECES));
            body.push(' ');
        }
        let source = format!("{header}\n{body}");
        let (_, p) = prepare(&source, &estimate);
        if let Some(p) = p {
            assert!(p.size.x.is_finite() && p.size.y.is_finite());
            let _ = paint::svg(&p, "x", &paint::Palette::light());
        }
        // A mutated example: lines dropped, doubled, cut, swapped or grown.
        let (_, example, _) = ALL[round % ALL.len()];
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
fn large_inputs_are_cut_to_the_limits_quickly() {
    let started = std::time::Instant::now();
    let mut class = String::from("classDiagram\n");
    for i in 0..2000 {
        class.push_str(&format!(
            "C{i} <|-- C{} : {}\n",
            (i * 7 + 1) % 2000,
            "x".repeat(300)
        ));
    }
    let Diagram::Class(c) = parse(&class) else {
        panic!()
    };
    assert!(c.classes.len() <= MAX_NODES && c.relations.len() <= MAX_EDGES);
    let _ = prepare(&class, &estimate);
    let mut gantt = String::from(
        "gantt\n  dateFormat YYYY-MM-DD\n  excludes weekends\n  A : a0, 2024-01-01, 1d\n",
    );
    for i in 1..1000 {
        gantt.push_str(&format!("  T{i} : a{i}, after a{}, 400w\n", i - 1));
    }
    let Diagram::Gantt(g) = parse(&gantt) else {
        panic!()
    };
    assert!(g.tasks.len() <= MAX_ITEMS);
    let _ = prepare(&gantt, &estimate);
    let mut mind = String::from("mindmap\n  root\n");
    for d in 0..40 {
        mind.push_str(&format!("{}n{d}\n", " ".repeat(4 + d * 2)));
    }
    let Diagram::Mindmap(m) = parse(&mind) else {
        panic!()
    };
    assert!(m.nodes.iter().all(|n| n.depth <= MAX_DEPTH));
    let mut states = String::from("stateDiagram-v2\n");
    for i in 0..20 {
        states.push_str(&format!("{}state S{i} {{\n", " ".repeat(i)));
    }
    assert!(matches!(parse(&states), Diagram::Error { .. }));
    let mut seq = String::from("sequenceDiagram\n");
    for i in 0..400 {
        seq.push_str(&format!("loop L{i}\n"));
    }
    let _ = prepare(&seq, &estimate);
    let mut sankey = String::from("sankey-beta\n");
    for i in 0..1500 {
        sankey.push_str(&format!("n{},n{},{}\n", i % 600, i % 600 + 1 + i % 3, i));
    }
    let _ = prepare(&sankey, &estimate);
    let mut flow = String::from("flowchart TD\n");
    for i in 0..600 {
        flow.push_str(&format!(
            "subgraph g{i}\n n{i} --> n{}\nend\n",
            (i * 13 + 5) % 600
        ));
    }
    let _ = prepare(&flow, &estimate);
    assert!(
        started.elapsed() < std::time::Duration::from_secs(40),
        "{:?}",
        started.elapsed()
    );
}

/// Writes every example's SVG to `NOTE_LAB_SVG` for review.
#[test]
#[ignore = "writes SVG files; set NOTE_LAB_SVG to an output folder"]
fn svg_review_files() {
    let Some(out) = std::env::var_os("NOTE_LAB_SVG").map(std::path::PathBuf::from) else {
        return;
    };
    std::fs::create_dir_all(&out).unwrap();
    let more = super::structure_examples::STRUCTURE.iter(); // mm-structure
                                                            // mm-charts: the slice's examples too.
    let more = more.chain(super::charts_examples::REVIEW.iter());
    let more = more.chain(super::polish_examples::POLISH.iter()); // mm-polish
    let more = more.chain(super::flows_examples::FLOWS.iter()); // mm-flows
    let more = more.chain(super::flows_examples::FLOWS_EXTRA.iter()); // mm-flows
    for (name, source, _) in ALL.iter().chain(more) {
        std::fs::write(out.join(format!("{name}.svg")), svg(source).unwrap()).unwrap();
    }
}

// ---------------------------------------------------------------- mermaid slice (gaps)

#[test]
fn par_over_frames_take_and_sections_and_read_par() {
    let src = "sequenceDiagram\n  par_over Upload\n    A->>B: chunk one\n  and Verify\n    B->>A: checksum\n  end\n";
    let Diagram::Sequence(s) = parse(src) else {
        panic!("{:?}", parse(src).problem())
    };
    assert_eq!(s.frames[0].kind, "par_over");
    assert!(s
        .events
        .iter()
        .any(|e| matches!(e, sequence::Event::Section(0, l) if l == "Verify")));
    let p = layout_sequence(&s, &estimate);
    assert!(p.texts.iter().any(|t| t.text == "par"), "the tab reads par");
    assert!(p.texts.iter().any(|t| t.text == "[Upload]"));
    // `else` still belongs to `alt` only.
    assert!(matches!(
        parse("sequenceDiagram\n  par_over x\n    A->>B: y\n  else z\n  end\n"),
        Diagram::Error { line: 4, .. }
    ));
}

#[test]
fn a_gantt_cache_key_follows_the_day() {
    let gantt = "gantt\n  A : 2024-01-01, 1d\n";
    let flow = "flowchart LR\n  A --> B\n";
    assert_ne!(
        cache_key(gantt, 0, || 19_000),
        cache_key(gantt, 0, || 19_001)
    );
    assert_eq!(
        cache_key(gantt, 0, || 19_000),
        cache_key(gantt, 0, || 19_000)
    );
    // Other diagrams never ask for the date.
    assert_eq!(
        cache_key(flow, 0, || panic!("no date needed")),
        cache_key(flow, 0, || panic!("no date needed"))
    );
    assert_ne!(cache_key(flow, 0, || 0), cache_key(flow, 1, || 0));
}
