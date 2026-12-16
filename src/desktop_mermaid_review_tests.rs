//! Regressions from the November 2026 bug review of the Mermaid renderer:
//! crashes and a hang on note text, wrong results for documented syntax,
//! and work that grew without limit. Each test fails on the code before
//! its fix, except the cases marked as guards: those already worked and
//! must keep working (single-quoted values, flowchart labels, …).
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
fn texts(source: &str) -> Vec<String> {
    let (_, p) = prepare(source, &estimate);
    p.expect("drawn")
        .texts
        .into_iter()
        .map(|t| t.text)
        .collect()
}

// --- Crashes -------------------------------------------------------------

#[test]
fn a_zenuml_ref_with_no_participants_does_not_crash() {
    // The second (a participant named in the ref) is a guard.
    for source in ["zenuml\nref(Login)\n", "zenuml\nref(Login, Checkout)\n"] {
        // Parsing and drawing must both survive; an empty diagram is fine.
        let _ = parse(source);
        let _ = prepare(source, &estimate);
    }
}

// --- Apostrophes are not quotes inside a word ------------------------------

#[test]
fn an_apostrophe_in_a_wardley_name_keeps_its_links_and_trends() {
    let d = ok("wardley-beta
component Customer's order [0.8, 0.5]
component Kitchen [0.5, 0.5]
Customer's order -> Kitchen %% the order goes to the kitchen
Customer's order -.- (0.9, 0.6)
");
    let Diagram::Wardley(w) = d else {
        panic!("not a Wardley map")
    };
    assert_eq!(w.components[0].name, "Customer's order");
    assert_eq!(w.links.len(), 1, "{:?}", w.links);
    assert_eq!(w.trends.len(), 1, "{:?}", w.trends);
}

#[test]
fn an_apostrophe_in_a_tree_label_keeps_its_description_and_class() {
    let d = ok("treeView-beta
  Owner's manual.pdf ## the PDF
  Bob's notes/ :::highlight
");
    let Diagram::TreeView(t) = d else {
        panic!("not a tree view")
    };
    assert_eq!(t.items[0].label, "Owner's manual.pdf");
    assert_eq!(t.items[0].description.as_deref(), Some("the PDF"));
    assert_eq!(t.items[1].label, "Bob's notes/");
    assert_eq!(t.items[1].class.as_deref(), Some("highlight"));
    assert!(t.items[1].dir, "a folder");
}

#[test]
fn single_quoted_kanban_metadata_still_holds_braces() {
    let d = ok("kanban
  todo[To do]
    k1[Ship it]@{ assigned: 'Rana', ticket: 'a}b' }
");
    let Diagram::Kanban(k) = d else {
        panic!("not a kanban")
    };
    assert!(format!("{k:?}").contains("a}b"), "{k:?}");
}

// --- Wrong results for documented syntax ---------------------------------

#[test]
fn a_mindmap_markdown_string_may_span_lines() {
    let d = ok("mindmap
  root[\"`Line one
line two`\"]
    child
");
    let Diagram::Mindmap(m) = d else {
        panic!("not a mind map")
    };
    assert_eq!(m.nodes.len(), 2, "{:?}", m.nodes);
    assert!(
        m.nodes[0].label.contains("Line one") && m.nodes[0].label.contains("line two"),
        "{:?}",
        m.nodes[0].label
    );
    assert!(!m.nodes[0].label.contains('`'), "{:?}", m.nodes[0].label);
    assert_eq!(m.nodes[1].parent, Some(0));
}

#[test]
fn a_mindmap_string_that_never_closes_joins_nothing() {
    // In a comment, and half typed: the lines below stay nodes (guards).
    for source in [
        "mindmap\n  root\n    %% tip: wrap text in \"` for markdown\n    a\n    b\n",
        "mindmap\n  root[\"`Plan\n    a\n    b\n",
    ] {
        let Diagram::Mindmap(m) = ok(source) else {
            panic!("not a mind map")
        };
        assert_eq!(m.nodes.len(), 3, "{source}: {:?}", m.nodes);
    }
}

#[test]
fn pasted_tree_output_keeps_its_root() {
    let d = ok("treeView-beta
project/
├── src/
│   └── main.rs
└── README.md
");
    let Diagram::TreeView(t) = d else {
        panic!("not a tree view")
    };
    let depths: Vec<usize> = t.items.iter().map(|i| i.depth).collect();
    assert_eq!(depths, [0, 1, 2, 1], "{:?}", t.items);
    assert_eq!(t.items[1].parent, Some(0));
    assert_eq!(t.items[3].parent, Some(0));
}

#[test]
fn a_state_class_on_a_transition_target_is_a_class_not_a_label() {
    let d = ok("stateDiagram-v2
classDef movement font-style:italic
[*] --> Still:::notMoving
Still --> Moving:::movement
Moving --> Crash:::movement : skids
");
    let Diagram::State(s) = d else {
        panic!("not a state diagram")
    };
    let labels: Vec<&str> = s.transitions.iter().map(|t| t.label.as_str()).collect();
    assert_eq!(labels, ["", "", "skids"], "{:?}", s.transitions);
    let class_of = |id: &str| {
        s.states
            .iter()
            .find(|n| n.id == id)
            .map(|n| n.classes.clone())
            .unwrap_or_default()
    };
    assert_eq!(class_of("Still"), ["notMoving"]);
    assert_eq!(class_of("Moving"), ["movement"]);
    assert_eq!(class_of("Crash"), ["movement"]);
}

#[test]
fn an_er_class_on_either_side_of_a_relationship_is_read() {
    for (source, entity, class) in [
        (
            "erDiagram\n    PERSON:::foo ||--|{ CAR : owns\n",
            "PERSON",
            "foo",
        ),
        (
            "erDiagram\n    PERSON ||--|{ CAR:::bar : owns\n",
            "CAR",
            "bar",
        ),
        (
            "erDiagram\n    PERSON:::foo }|--|| CAR : owns\n",
            "PERSON",
            "foo",
        ),
    ] {
        let Diagram::Er(e) = ok(source) else {
            panic!("not an ER diagram")
        };
        assert_eq!(e.relations.len(), 1, "{source}");
        assert_eq!(e.relations[0].label, "owns", "{source}");
        let ent = e.entities.iter().find(|x| x.id == entity).unwrap();
        assert_eq!(ent.classes, [class], "{source}");
    }
}

#[test]
fn an_er_name_with_accents_before_the_operator_is_read() {
    for source in [
        "erDiagram\n    CAFÉ ||--o{ ORDER : serves\n",
        "erDiagram\n    k[Käufer] ||--o{ ORDER : places\n",
    ] {
        let Diagram::Er(e) = ok(source) else {
            panic!("not an ER diagram")
        };
        assert_eq!(e.relations.len(), 1, "{source}");
    }
}

#[test]
fn nested_class_generics_render_nested() {
    let all = texts(
        "classDiagram
Square : +getDistanceMatrix() List~List~int~~
Square : +pairs Map~String, List~int~~
Square : +any Map~String, List~?~~
Square : +get() Class~?~
Square : +items List~int~items
Square : +shapes List~? extends Shape~
",
    );
    let joined = all.join("\n");
    for want in [
        "List<List<int>>",
        "Map<String, List<int>>",
        "Map<String, List<?>>",
        // Guards: these were right before.
        "Class<?>",
        "List<int>items",
        "List<? extends Shape>",
    ] {
        assert!(joined.contains(want), "{want}: {all:?}");
    }
}

#[test]
fn sequence_numbers_never_wrap_past_the_largest() {
    let d = ok("%%{init: {\"sequence\": {\"showSequenceNumbers\": true}}}%%
sequenceDiagram
autonumber 999999999 999999999
A->>B: 1
A->>B: 2
A->>B: 3
A->>B: 4
A->>B: 5
autonumber off
A->>B: 6
");
    let Diagram::Sequence(s) = d else {
        panic!("not a sequence diagram")
    };
    let numbers: Vec<u32> = s
        .items
        .iter()
        .filter_map(|i| match i {
            sequence::Item::Message { number, .. } => *number,
            _ => None,
        })
        .collect();
    assert!(numbers.windows(2).all(|w| w[0] <= w[1]), "{numbers:?}");
}

#[test]
fn a_c4_node_may_open_its_brace_on_the_next_line() {
    let d = ok("C4Deployment
  Deployment_Node(dc, \"Data centre\")
  {
    Container(api, \"API\")
  }
  Node(n, \"Edge\")
");
    let Diagram::C4(c) = d else { panic!("not C4") };
    let api = c.elements.iter().find(|e| e.alias == "api").unwrap();
    let parent = api.parent.expect("api is inside dc");
    assert_eq!(c.boundaries[parent].alias, "dc");
    // A brace-less node is still a box of its own.
    assert!(
        c.elements.iter().any(|e| e.alias == "n"),
        "{:?}",
        c.elements
    );
}

#[test]
fn a_c4_brace_after_an_element_closes_its_boundary() {
    let d = ok("C4Context
  System_Boundary(b, \"Bank\") {
    System(s, \"Core\") }
  Person(p, \"Customer\")
");
    let Diagram::C4(c) = d else { panic!("not C4") };
    let at = |alias: &str| c.elements.iter().find(|e| e.alias == alias).unwrap().parent;
    assert_eq!(at("s").map(|b| c.boundaries[b].alias.as_str()), Some("b"));
    assert_eq!(at("p"), None, "the customer is outside the bank");
}

// --- Geometry --------------------------------------------------------------

#[test]
fn wardley_links_reach_a_pipeline_member_where_it_is_drawn() {
    // B is in A's pipeline and C in B's own (a box lower again); D links
    // to both, and B evolves (a dashed arrow from its mark).
    let source = "wardley-beta
component A [0.9, 0.5]
pipeline A {
  component \"B\" [0.7]
}
pipeline B {
  component \"C\" [0.4]
}
component D [0.2, 0.3]
D -> B
D -> C
evolve B 0.9
";
    let (_, p) = prepare(source, &estimate);
    let p = p.expect("drawn");
    // The members' marks: the small circles inside the pipeline boxes.
    let marks: Vec<Pos2> = p
        .shapes
        .iter()
        .filter_map(|s| match s.kind {
            ShapeKind::Ellipse { center, radius } if (radius.x - 4.5).abs() < 0.01 => Some(center),
            _ => None,
        })
        .collect();
    assert_eq!(marks.len(), 2, "two pipeline members");
    let ends: Vec<(Pos2, bool)> = p
        .lines
        .iter()
        .filter(|l| !l.quiet && l.points.len() >= 2)
        .flat_map(|l| {
            [
                (l.points[0], l.dashed),
                (*l.points.last().unwrap(), l.dashed),
            ]
        })
        .collect();
    for &m in &marks {
        let nearest = ends
            .iter()
            .filter(|(_, dashed)| !dashed)
            .map(|(q, _)| q.distance(m))
            .fold(f32::INFINITY, f32::min);
        assert!(
            nearest < 12.0,
            "a link ends {nearest} px from the mark at {m:?}"
        );
    }
    // The evolve arrow leaves B's mark (the one in A's box, nearer A).
    let b = marks
        .iter()
        .copied()
        .min_by(|a, b| a.y.total_cmp(&b.y))
        .unwrap();
    let evolve = ends
        .iter()
        .filter(|(_, dashed)| *dashed)
        .map(|(q, _)| q.distance(b))
        .fold(f32::INFINITY, f32::min);
    assert!(evolve < 12.0, "the evolve arrow starts {evolve} px from B");
}

// --- Bounded work ----------------------------------------------------------

#[test]
fn an_event_frame_with_many_data_references_stays_bounded() {
    let refs = "[[D]]".repeat(400);
    let source = format!(
        "eventmodeling\ndata D {{ a, b, c, d, e, f, g, h, i, j, k, l }}\ntf 01 cmd A {refs}\n"
    );
    let Diagram::EventModel(e) = ok(&source) else {
        panic!("not an event model")
    };
    let rows = e.frames.iter().map(|f| f.data.len()).max().unwrap_or(0);
    assert!(rows <= 48, "{rows} rows in one frame");
}

// --- Second batch: charts and the shared core -------------------------------

#[test]
fn an_xy_chart_of_small_negative_values_does_not_crash() {
    for source in [
        "xychart-beta\n  bar [-2e-11, -1.95e-11]\n",
        "xychart-beta\n  line [-2e-11, -1.95e-11]\n",
    ] {
        let _ = prepare(source, &estimate);
    }
}

#[test]
fn an_xy_chart_of_negative_bars_hangs_them_from_zero() {
    // The -10 bar needs room above it: the axis reaches 0.
    let all = texts("xychart-beta\n  bar [-10, -20, -30]\n");
    assert!(all.iter().any(|t| t == "0"), "{all:?}");
}

#[test]
fn a_huge_gantt_tick_interval_does_not_crash() {
    for source in [
        "gantt\ntickInterval 576460752303423488day\nA : 2024-01-01, 1d\n",
        "gantt\ntickInterval 4611686018427387904hour\nA : 2024-01-01, 1d\n",
        "gantt\ntickInterval 99999999999999999minute\nA : 2024-01-01, 1d\n",
    ] {
        let _ = prepare(source, &estimate);
    }
}

#[test]
fn gantt_month_ticks_stop_at_the_last_year() {
    let _ = prepare(
        "gantt
dateFormat X
tickInterval 1month
A : 67767976057276800, 1d
B : 9000000000000000000, 1d
",
        &estimate,
    );
}

#[test]
fn an_apostrophe_in_a_kanban_card_keeps_its_metadata() {
    let d = ok("kanban
  Todo
    t1[Fix Bob's login]@{ assigned: 'ann' }
");
    let Diagram::Kanban(k) = d else {
        panic!("not a kanban")
    };
    let all = format!("{k:?}");
    assert!(
        all.contains("Fix Bob's login") && all.contains("ann"),
        "{all}"
    );
}

#[test]
fn apostrophes_in_lists_and_labels_stay_inside_their_item() {
    // Flowchart labels (a guard) and event-model data rows with
    // apostrophes.
    ok("flowchart LR\n  A[Bob's car] --> B[Ann's bike]\n");
    let d = ok("eventmodeling\ndata D { Bob's name, Ann's age }\ntf 01 cmd A [[D]]\n");
    let Diagram::EventModel(e) = d else {
        panic!("not an event model")
    };
    assert_eq!(e.frames[0].data.len(), 2, "{:?}", e.frames[0].data);
}

#[test]
fn the_same_commit_may_be_cherry_picked_twice() {
    ok("gitGraph
  commit
  branch dev
  commit id: \"fix\"
  checkout main
  branch r1
  cherry-pick id: \"fix\"
  checkout main
  branch r2
  cherry-pick id: \"fix\"
");
}

#[test]
fn out_of_range_sankey_and_treemap_values_are_refused() {
    for source in [
        "sankey-beta\na,b,1e39\n",
        "treemap-beta\n\"A\"\n  \"x\": 1e308\n  \"y\": 1e308\n\"B\": 1\n",
    ] {
        assert!(
            matches!(parse(source), Diagram::Error { .. }),
            "{source}: {:?}",
            parse(source).problem()
        );
    }
}

#[test]
fn a_folded_subgraph_past_the_depth_limit_does_not_crash() {
    let mut source = String::from("flowchart TD\n");
    for name in ["a", "b", "c", "d", "e", "f", "g", "h"] {
        source.push_str(&format!("subgraph {name}\n"));
    }
    source.push_str("subgraph i@{ view: collapsed }\nX --> Y\n");
    for _ in 0..9 {
        source.push_str("end\n");
    }
    let _ = parse(&source);
    let _ = prepare(&source, &estimate);
    // A sibling opened later is not folded by mistake: its note shows.
    source.push_str("subgraph j\nZ\nend\n");
    let Diagram::Flow(f) = ok(&source) else {
        panic!("not a flowchart")
    };
    assert!(f.nodes.iter().any(|n| n.id == "Z"), "{:?}", f.nodes);
}

#[test]
fn a_tiny_dash_on_a_shape_is_raised_to_a_drawable_length() {
    // The two-number form was already raised (a guard).
    for style in [
        "style A stroke-dasharray:0.000000001",
        "style A stroke-dasharray:0.001",
        "style A stroke-dasharray:1e-9 1e-9",
    ] {
        let source = format!("flowchart TD\nA\n{style}\n");
        let (_, p) = prepare(&source, &estimate);
        let p = p.expect("drawn");
        for (_, (on, off)) in &p.shape_dashes {
            assert!(*on >= 0.5 && *off >= 0.5, "{style}: {on} {off}");
        }
    }
}

#[test]
fn painting_never_draws_a_shape_dash_too_small_to_finish() {
    let (_, p) = prepare(
        "flowchart TD\nA((Round))\nstyle A stroke-dasharray:4\n",
        &estimate,
    );
    let mut p = p.expect("drawn");
    assert!(!p.shape_dashes.is_empty(), "the round node has a dash");
    // However a layout came to hold one, painting raises it.
    for (_, d) in &mut p.shape_dashes {
        *d = (1e-9, 1e-9);
    }
    let prims = paint::primitives(&p, &paint::Palette::light(), &|t, s| estimate(t) * s);
    let dashes: Vec<(f32, f32)> = prims.iter().filter_map(|q| q.dash).collect();
    assert!(!dashes.is_empty());
    for (on, off) in dashes {
        assert!(on >= 0.5 && off >= 0.5, "{on} {off}");
    }
}

#[test]
fn a_c4_node_at_the_element_limit_may_still_open_on_the_next_line() {
    let mut source = String::from("C4Deployment\n");
    for k in 0..MAX_NODES {
        source.push_str(&format!("  System(s{k}, \"S{k}\")\n"));
    }
    source.push_str("  Deployment_Node(dc, \"Data centre\")\n  {\n  }\n");
    let Diagram::C4(c) = ok(&source) else {
        panic!("not C4")
    };
    assert!(c.boundaries.iter().any(|b| b.alias == "dc"));
}

#[test]
fn long_links_past_the_placeholder_limit_do_not_crash() {
    let mut source = String::from("flowchart TD\n");
    for k in 0..40 {
        source.push_str(&format!("C{k}--------->C{}\n", k + 1));
    }
    let fan = |from: &str| {
        let ts: Vec<String> = (1..=20).map(|t| format!("T{t}")).collect();
        format!("{from}-->{}\n", ts.join(" & "))
    };
    source.push_str(&fan("C40"));
    source.push_str(&fan("C0"));
    let _ = prepare(&source, &estimate);
}

#[test]
fn a_long_class_statement_is_read_quickly() {
    let ids = vec!["a"; 16_000].join(",");
    let names = vec!["b"; 16_000].join(",");
    let source = format!("flowchart TD\nA\nclass {ids} {names}\n");
    // Before: about 1.3 s in a release build; now a few milliseconds even
    // in a debug build, so 500 ms leaves room for a busy machine.
    let start = std::time::Instant::now();
    let _ = parse(&source);
    let took = start.elapsed();
    assert!(took.as_millis() < 500, "{took:?}");
}

#[test]
fn a_c4_relationship_to_its_own_boundary_is_drawn() {
    // Left open by the review: the layered layout dropped a line between a
    // boundary and its own member, so neither it nor its label was drawn.
    for (source, label) in [
        (
            "C4Context\nSystem_Boundary(b, \"Bank\") {\n  System(s, \"Core\")\n}\nRel(s, b, \"reports to\")\n",
            "reports to",
        ),
        (
            "C4Context\nSystem_Boundary(b, \"Bank\") {\n  System(s, \"Core\")\n}\nRel(b, s, \"governs\")\n",
            "governs",
        ),
    ] {
        let drawn = texts(source);
        assert!(drawn.iter().any(|t| t.contains(label)), "{label}: {drawn:?}");
    }
}

#[test]
fn a_swimlane_with_about_a_thousand_labelled_links_lays_out_quickly() {
    // Left open by the review: every label spot was tested against every
    // point of every other line, so about 1,000 labels took seconds.
    let mut source = String::from("swimlane-beta\nsubgraph L\n");
    for i in 0..500 {
        for (step, mark) in [(1, 'a'), (2, 'b')] {
            if i + step < 500 {
                source.push_str(&format!("  n{i} -->|{mark}{i}| n{}\n", i + step));
            }
        }
    }
    source.push_str("end\n");
    let start = std::time::Instant::now();
    let drawn = texts(&source);
    let took = start.elapsed();
    assert!(drawn.iter().any(|t| t == "b497"), "labels drawn");
    eprintln!("swimlane with 997 labelled links: {took:?}");
    assert!(took.as_secs_f32() < 3.0, "{took:?}");
}
