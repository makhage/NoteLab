//! fin-polish: every remaining theme variable, `htmlLabels`, `themeCSS`,
//! the layout numbers of each type, `look: neo`, `fontSize` and
//! `fontFamily`, step animation, folded subgraphs, the twelve curves,
//! written dash patterns and stroke widths, decimal numbering, git labels
//! that touch nothing, the Sankey gradient and a fixed "today".
use super::*;

fn placed(source: &str) -> Placed {
    prepare(source, &estimate).1.expect("drawn")
}
fn prims(p: &Placed) -> Vec<paint::Prim> {
    paint::primitives(p, &paint::Palette::light(), &|t, s| estimate(t) * s)
}
fn fills(p: &Placed) -> Vec<[u8; 4]> {
    prims(p).iter().filter_map(|q| q.fill).collect()
}
fn has_fill(p: &Placed, rgb: [u8; 3]) -> bool {
    fills(p).iter().any(|c| c[..3] == rgb)
}
fn text_color(p: &Placed, text: &str) -> Option<[u8; 4]> {
    prims(p).into_iter().find_map(|q| match &q.kind {
        paint::PrimKind::Text { text: t, .. } if t == text => q.fill,
        _ => None,
    })
}
fn init(vars: &str, body: &str) -> String {
    format!("%%{{init: {{'themeVariables': {{{vars}}}}}}}%%\n{body}")
}

#[test]
fn gantt_quadrant_git_and_sequence_theme_variables() {
    let g = placed(&init(
        "'taskBkgColor': '#112233', 'critBkgColor': '#aa0000', 'sectionBkgColor': '#eeeeff', 'gridColor': '#00aa00', 'excludeBkgColor': '#ddccbb', 'taskTextColor': '#123456'",
        "gantt\n  dateFormat YYYY-MM-DD\n  excludes weekends\n  section A\n  One : 2025-01-06, 9d\n  Two : crit, 2025-01-08, 2d\n",
    ));
    for c in [
        [0x11, 0x22, 0x33],
        [0xaa, 0, 0],
        [0xee, 0xee, 0xff],
        [0xdd, 0xcc, 0xbb],
    ] {
        assert!(has_fill(&g, c), "{c:?}");
    }
    assert!(prims(&g)
        .iter()
        .any(|q| q.stroke.is_some_and(|c| c[..3] == [0, 0xaa, 0])));
    assert_eq!(
        text_color(&g, "One").map(|c| [c[0], c[1], c[2]]),
        Some([0x12, 0x34, 0x56])
    );
    let q = placed(&init(
        "'quadrant1Fill': '#ff0000', 'quadrant2TextFill': '#00ff00', 'quadrantPointFill': '#0000ff', 'quadrantTitleFill': '#abcdef'",
        "quadrantChart\n  title T\n  quadrant-2 Two\n  A: [0.8, 0.8]\n",
    ));
    assert!(has_fill(&q, [255, 0, 0]) && has_fill(&q, [0, 0, 255]));
    assert_eq!(
        text_color(&q, "Two").map(|c| [c[0], c[1], c[2]]),
        Some([0, 255, 0])
    );
    assert_eq!(
        text_color(&q, "T").map(|c| [c[0], c[1], c[2]]),
        Some([0xab, 0xcd, 0xef])
    );
    let git = placed(&init(
        "'gitBranchLabel0': '#010203', 'gitInv0': '#445566', 'commitLabelColor': '#778899', 'commitLabelBackground': '#fafafa', 'tagLabelBackground': '#123123', 'tagLabelColor': '#321321', 'commitLabelFontSize': '14px'",
        "gitGraph\n  commit id: \"a\" type: HIGHLIGHT tag: \"v1\"\n",
    ));
    assert_eq!(
        text_color(&git, "main").map(|c| [c[0], c[1], c[2]]),
        Some([1, 2, 3])
    );
    assert!(has_fill(&git, [0x44, 0x55, 0x66]) && has_fill(&git, [0xfa, 0xfa, 0xfa]));
    assert!(has_fill(&git, [0x12, 0x31, 0x23]));
    assert_eq!(
        text_color(&git, "a").map(|c| [c[0], c[1], c[2]]),
        Some([0x77, 0x88, 0x99])
    );
    assert!(git
        .texts
        .iter()
        .any(|t| t.text == "a" && (t.size - 0.78 * 1.4).abs() < 0.01));
    let seq = placed(&init(
        "'actorTextColor': '#101010', 'actorLineColor': '#202020', 'signalTextColor': '#303030', 'sequenceNumberColor': '#404040', 'labelBoxBkgColor': '#505050', 'activationBkgColor': '#606060'",
        "sequenceDiagram\n  autonumber\n  A->>+B: hi\n  loop L\n    B-->>-A: back\n  end\n",
    ));
    assert_eq!(
        text_color(&seq, "A").map(|c| [c[0], c[1], c[2]]),
        Some([0x10; 3])
    );
    assert_eq!(
        text_color(&seq, "hi").map(|c| [c[0], c[1], c[2]]),
        Some([0x30; 3])
    );
    assert_eq!(
        text_color(&seq, "1").map(|c| [c[0], c[1], c[2]]),
        Some([0x40; 3])
    );
    assert!(has_fill(&seq, [0x50; 3]) && has_fill(&seq, [0x60; 3]));
    assert!(prims(&seq)
        .iter()
        .any(|q| q.stroke.is_some_and(|c| c[..3] == [0x20; 3])));
}

#[test]
fn pie_er_class_state_timeline_xy_and_requirement_variables() {
    let pie = placed(&init(
        "'pieOpacity': '0.5', 'pieStrokeColor': '#111111', 'pieStrokeWidth': '3px', 'pieOuterStrokeColor': '#222222', 'pieTitleTextColor': '#333333', 'pieTitleTextSize': '30px', 'pieLegendTextColor': '#444444'",
        "pie title P\n  \"A\" : 1\n  \"B\" : 2\n",
    ));
    let ps = prims(&pie);
    assert!(ps.iter().any(
        |q| matches!(q.kind, paint::PrimKind::Shape(ShapeKind::Wedge { .. }))
            && q.fill.is_some_and(|c| c[3] == 128)
    ));
    assert!(ps
        .iter()
        .any(|q| q.stroke.is_some_and(|c| c[..3] == [0x11; 3]) && (q.width - 3.0).abs() < 0.01));
    assert!(ps.iter().any(
        |q| matches!(q.kind, paint::PrimKind::Shape(ShapeKind::Ellipse { .. }))
            && q.stroke.is_some_and(|c| c[..3] == [0x22; 3])
    ));
    assert_eq!(
        text_color(&pie, "P").map(|c| [c[0], c[1], c[2]]),
        Some([0x33; 3])
    );
    assert!(pie.texts.iter().any(|t| t.text == "P" && t.size > 1.8));
    assert_eq!(
        text_color(&pie, "A").map(|c| [c[0], c[1], c[2]]),
        Some([0x44; 3])
    );
    let er = placed(&init(
        "'attributeBackgroundColorOdd': '#a1a1a1', 'attributeBackgroundColorEven': '#b2b2b2'",
        "erDiagram\n  E {\n    int a\n    int b\n  }\n",
    ));
    assert!(has_fill(&er, [0xa1; 3]) && has_fill(&er, [0xb2; 3]));
    let class = placed(&init(
        "'classText': '#0a0b0c'",
        "classDiagram\n  class Box {\n    +int size\n  }\n",
    ));
    assert_eq!(
        text_color(&class, "+int size").map(|c| [c[0], c[1], c[2]]),
        Some([10, 11, 12])
    );
    let state = placed(&init(
        "'altBackground': '#c3c3c3', 'labelColor': '#d4d4d4'",
        "stateDiagram-v2\n  state Outer {\n    Inner\n  }\n",
    ));
    assert!(has_fill(&state, [0xc3; 3]));
    assert_eq!(
        text_color(&state, "Inner").map(|c| [c[0], c[1], c[2]]),
        Some([0xd4; 3])
    );
    let tl = placed(&init(
        "'cScaleLabel0': '#e5e5e5'",
        "timeline\n  2020 : One\n",
    ));
    assert_eq!(
        text_color(&tl, "2020").map(|c| [c[0], c[1], c[2]]),
        Some([0xe5; 3])
    );
    let xy = placed("%%{init: {'themeVariables': {'xyChart': {'titleColor': '#f1f1f1', 'backgroundColor': '#f2f2f2'}}}}%%\nxychart-beta\n  title \"T\"\n  x-axis [a, b]\n  bar [1, 2]\n");
    assert_eq!(
        text_color(&xy, "T").map(|c| [c[0], c[1], c[2]]),
        Some([0xf1; 3])
    );
    assert!(has_fill(&xy, [0xf2; 3]));
    let req = placed(&init(
        "'requirementBackground': '#a0a0a0', 'relationColor': '#b0b0b0', 'requirementTextColor': '#c0c0c0'",
        "requirementDiagram\n  requirement r {\n    id: 1\n  }\n  element e {\n  }\n  e - satisfies -> r\n",
    ));
    assert!(has_fill(&req, [0xa0; 3]));
    assert!(prims(&req)
        .iter()
        .any(|q| q.stroke.is_some_and(|c| c[..3] == [0xb0; 3])));
    assert_eq!(
        text_color(&req, "r").map(|c| [c[0], c[1], c[2]]),
        Some([0xc0; 3])
    );
}

#[test]
fn font_size_and_family_html_labels_and_theme_css() {
    let small = placed("flowchart LR\n  A[One] --> B[Two]\n");
    let big = placed(
        "%%{init: {'themeVariables': {'fontSize': '24px'}}}%%\nflowchart LR\n  A[One] --> B[Two]\n",
    );
    assert!(
        (big.size.x / small.size.x - 1.5).abs() < 0.05,
        "{:?} vs {:?}",
        big.size,
        small.size
    );
    assert!(big.texts.iter().all(|t| t.size >= 1.49));
    let f = placed("%%{init: {'themeVariables': {'fontFamily': 'Georgia, \"<script>\", serif'}}}%%\nflowchart LR\n  A --> B\n");
    assert_eq!(f.font.as_deref(), Some("Georgia, script, serif"));
    let s = svg("%%{init: {'fontFamily': 'Courier New'}}%%\nflowchart LR\n  A --> B\n").unwrap();
    assert!(s.contains("font-family=\"Courier New, Helvetica"), "{s}");
    // `htmlLabels: false`: tags stay text, line breaks still break.
    let Diagram::Flow(fl) =
        parse("%%{init: {'htmlLabels': false}}%%\nflowchart LR\n  A[\"<b>x</b><br>y\"]\n")
    else {
        panic!()
    };
    assert_eq!(fl.nodes[0].label, "<b>x</b>\ny");
    // `themeCSS`: classes from a strict subset; anything else is ignored.
    let css = "%%{init: {'themeCSS': '.hot { fill: #ff0000; stroke-width: 3px; stroke-dasharray: 4,2 } .bad { fill: url(#x) } #id { fill: red } .rgb { fill: rgb(1, 2, 3) }'}}%%\nflowchart LR\n  A:::hot --> B:::bad\n  C:::rgb\n";
    let Diagram::Flow(fl) = parse(css) else {
        panic!()
    };
    assert_eq!(fl.nodes[0].colors.fill, Some([255, 0, 0]));
    assert_eq!(fl.nodes[0].outline.width, Some(3.0));
    assert_eq!(fl.nodes[0].outline.dash, Some((4.0, 2.0)));
    assert_eq!(fl.nodes[1].colors.fill, None);
    assert_eq!(fl.nodes[2].colors.fill, Some([1, 2, 3]));
    let classes = config::css_classes(&config::read(css));
    assert!(classes.iter().all(|(n, _)| n != "id" && n != "bad"));
}

#[test]
fn layout_numbers_of_each_type() {
    let width = |src: &str| placed(src).size.x;
    let height = |src: &str| placed(src).size.y;
    let flow = "flowchart LR\n  A --> B\n  A --> C\n";
    assert!(
        width(&format!(
            "%%{{init: {{'flowchart': {{'rankSpacing': 150}}}}}}%%\n{flow}"
        )) > width(flow) + 50.0
    );
    assert!(
        height(&format!(
            "%%{{init: {{'flowchart': {{'nodeSpacing': 150}}}}}}%%\n{flow}"
        )) > height(flow) + 50.0
    );
    assert!(
        width(&format!(
            "%%{{init: {{'flowchart': {{'diagramPadding': 40}}}}}}%%\n{flow}"
        )) > width(flow) + 40.0
    );
    let Diagram::Flow(w) = parse("%%{init: {'flowchart': {'wrappingWidth': 70}}}%%\nflowchart LR\n  A[one two three four five]\n") else { panic!() };
    assert!(w.nodes[0].label.contains('\n'));
    let seq = "sequenceDiagram\n  A->>B: hi\n  B->>A: back\n";
    assert!(
        width(&format!(
            "%%{{init: {{'sequence': {{'actorMargin': 200}}}}}}%%\n{seq}"
        )) > width(seq) + 80.0
    );
    assert!(
        height(&format!(
            "%%{{init: {{'sequence': {{'messageMargin': 100}}}}}}%%\n{seq}"
        )) > height(seq) + 40.0
    );
    let gantt = "gantt\n  dateFormat YYYY-MM-DD\n  A : 2025-01-01, 3d\n  B : 2025-01-02, 3d\n";
    assert!(
        height(&format!(
            "%%{{init: {{'gantt': {{'barHeight': 50, 'barGap': 20}}}}}}%%\n{gantt}"
        )) > height(gantt) + 40.0
    );
    let quad = "quadrantChart\n  A: [0.5, 0.5]\n";
    assert!(
        width(&format!(
            "%%{{init: {{'quadrantChart': {{'chartWidth': 900}}}}}}%%\n{quad}"
        )) > width(quad) + 200.0
    );
    let xy = "xychart-beta\n  x-axis [a, b]\n  bar [3, 7]\n";
    let labelled = placed(&format!(
        "%%{{init: {{'xyChart': {{'showDataLabel': true}}}}}}%%\n{xy}"
    ));
    assert!(labelled.texts.iter().any(|t| t.text == "7"));
    let hidden = placed(&format!(
        "%%{{init: {{'xyChart': {{'xAxis': {{'showLabel': false}}}}}}}}%%\n{xy}"
    ));
    assert!(!hidden.texts.iter().any(|t| t.text == "a"));
    // Sankey alignment: `left` keeps a short branch's sink where it is.
    let sankey = "sankey-beta\nA,B,5\nB,C,5\nA,D,2\n";
    let x_of = |p: &Placed, l: &str| {
        p.texts
            .iter()
            .find(|t| t.text.starts_with(l))
            .unwrap()
            .center
            .x
    };
    let justify = placed(sankey);
    let left = placed(&format!(
        "%%{{init: {{'sankey': {{'nodeAlignment': 'left'}}}}}}%%\n{sankey}"
    ));
    assert!(x_of(&left, "D") < x_of(&justify, "D") - 20.0);
    let er = "erDiagram\n  A\n";
    assert!(
        width(&format!(
            "%%{{init: {{'er': {{'minEntityWidth': 400}}}}}}%%\n{er}"
        )) > width(er) + 200.0
    );
    let class = "classDiagram\n  class Empty\n";
    assert!(
        height(&format!(
            "%%{{init: {{'class': {{'hideEmptyMembersBox': true}}}}}}%%\n{class}"
        )) < height(class)
    );
    let Diagram::Mindmap(m) = parse("%%{init: {'mindmap': {'maxNodeWidth': 80}}}%%\nmindmap\n  root\n    a long branch label here\n") else { panic!() };
    assert!(m.nodes[1].label.contains('\n'));
}

#[test]
fn neo_look_steps_folded_subgraphs_and_written_strokes() {
    let neo = placed("---\nconfig:\n  look: neo\n---\nflowchart LR\n  A --> B\n");
    assert!(neo.neo);
    assert!(
        fills(&neo).iter().any(|c| *c == [0, 0, 0, 34]),
        "a soft shadow"
    );
    // Steps: each edge runs in its own step; numbers when asked.
    let src = "%%{init: {'flowchart': {'stepNumbers': true, 'stepDuration': 2}}}%%\nflowchart LR\n  A e1@--> B e2@--> C\n  e1@{ step: 1 }\n  e2@{ step: 2 }\n";
    let p = placed(src);
    let steps: Vec<_> = prims(&p).into_iter().filter_map(|q| q.step).collect();
    assert_eq!(steps, vec![(1, 2, 2.0), (2, 2, 2.0)]);
    assert!(p.texts.iter().any(|t| t.text == "2"));
    // A folded subgraph: one card, edges re-attached, inner edges gone.
    let src = "flowchart LR\n  X --> A\n  subgraph g@{ view: collapsed } [Group]\n    A --> B\n    B --> C\n  end\n  C --> Y\n";
    let Diagram::Flow(f) = parse(src) else {
        panic!()
    };
    assert!(f.groups.is_empty());
    let card = f.nodes.iter().position(|n| n.id == "g").expect("a card");
    assert!(label::plain(&f.nodes[card].label).contains("3 nodes"));
    assert_eq!(f.edges.len(), 2);
    assert!(f.edges.iter().all(|e| e.from == card || e.to == card));
    // Written dash patterns and stroke widths.
    let p = placed("flowchart LR\n  A[One]\n  style A stroke-dasharray: 7 3\n");
    assert!(prims(&p).iter().any(|q| q.dash == Some((7.0, 3.0))));
    let p = placed("classDiagram\n  class Box\n  style Box stroke-width:4px\n");
    assert!(prims(&p).iter().any(|q| (q.width - 4.0).abs() < 0.01));
}

#[test]
fn the_twelve_curves_keep_their_ends_and_their_character() {
    use curves::Kind as K;
    let pts = [
        pos2(0.0, 0.0),
        pos2(40.0, 30.0),
        pos2(80.0, 10.0),
        pos2(120.0, 60.0),
    ];
    for k in [
        K::Basis,
        K::BumpX,
        K::BumpY,
        K::Cardinal,
        K::CatmullRom,
        K::Linear,
        K::MonotoneX,
        K::MonotoneY,
        K::Natural,
        K::Step,
        K::StepAfter,
        K::StepBefore,
    ] {
        let out = curves::draw(k, &pts);
        assert_eq!(out[0], pts[0], "{k:?}");
        assert_eq!(*out.last().unwrap(), pts[3], "{k:?}");
        assert!(out.iter().all(|p| p.x.is_finite() && p.y.is_finite()));
        if matches!(k, K::Step | K::StepAfter | K::StepBefore | K::Linear) {
            assert!(
                out.windows(2)
                    .all(|w| (w[0].x - w[1].x).abs() < 1e-3 || (w[0].y - w[1].y).abs() < 1e-3)
                    || k == K::Linear
            );
        } else {
            assert!(out.len() > pts.len() * 4, "{k:?} is smooth");
        }
    }
    // Interpolating curves pass through every point; basis does not.
    let near = |out: &[Pos2], q: Pos2| out.iter().any(|p| (*p - q).length() < 0.5);
    for k in [K::Cardinal, K::CatmullRom, K::Natural, K::MonotoneX] {
        assert!(near(&curves::draw(k, &pts), pts[1]), "{k:?}");
    }
    assert!(!near(&curves::draw(K::Basis, &pts), pts[1]));
    // Monotone in x never turns back along x.
    let m = curves::draw(K::MonotoneX, &pts);
    assert!(m.windows(2).all(|w| w[1].x >= w[0].x - 1e-3));
    // Every name reads, and a flowchart draws it.
    for name in [
        "basis",
        "bumpX",
        "bumpY",
        "cardinal",
        "catmullRom",
        "linear",
        "monotoneX",
        "monotoneY",
        "natural",
        "step",
        "stepAfter",
        "stepBefore",
    ] {
        let p = placed(&format!("%%{{init: {{'flowchart': {{'curve': '{name}'}}}}}}%%\nflowchart TD\n  A --> B & C\n  B --> D\n  C --> D\n"));
        assert!(p.lines.iter().all(|l| l.points.len() >= 2), "{name}");
    }
}

#[test]
fn decimal_numbers_hidden_participants_and_self_curves() {
    let Diagram::Sequence(s) = parse(
        "sequenceDiagram\n  autonumber 1.5 0.25\n  A->>B: one\n  B->>A: two\n  A->>B: three\n",
    ) else {
        panic!()
    };
    let texts: Vec<&str> = s.decimal_numbers.iter().map(|(_, t)| t.as_str()).collect();
    assert_eq!(texts, vec!["1.5", "1.75"]);
    let p = placed(
        "sequenceDiagram\n  autonumber 1.5 0.25\n  A->>B: one\n  B->>A: two\n  A->>B: three\n",
    );
    assert!(p.texts.iter().any(|t| t.text == "1.75") && p.texts.iter().any(|t| t.text == "2"));
    let Diagram::Sequence(h) = parse("%%{init: {'sequence': {'hideUnusedParticipants': true}}}%%\nsequenceDiagram\n  participant Idle\n  A->>B: hi\n") else { panic!() };
    assert_eq!(h.participants.len(), 2);
    let curve = placed("sequenceDiagram\n  A->>A: think\n");
    let square = placed(
        "%%{init: {'sequence': {'rightAngles': true}}}%%\nsequenceDiagram\n  A->>A: think\n",
    );
    let longest = |p: &Placed| p.lines.iter().map(|l| l.points.len()).max().unwrap();
    assert!(longest(&curve) > longest(&square));
}

#[test]
fn turned_git_labels_touch_no_lane_commit_or_label() {
    let sources = [
        super::polish_examples::GIT,
        super::examples::GIT,
        "gitGraph\n  commit\n  branch a\n  commit\n  commit\n  checkout main\n  commit\n  merge a\n  branch b\n  commit\n  checkout main\n  merge b\n  commit\n",
    ];
    for src in sources {
        let p = placed(src);
        let commits: Vec<Pos2> = p
            .shapes
            .iter()
            .filter_map(|s| match s.kind {
                ShapeKind::Ellipse { center, radius } if radius.x >= 7.5 => Some(center),
                ShapeKind::Rect { rect, .. } if (rect.width() - 16.0).abs() < 0.1 => {
                    Some(rect.center())
                }
                _ => None,
            })
            .collect();
        // Each label's ground is the polygon behind it.
        let grounds: Vec<Vec<Pos2>> = p
            .shapes
            .iter()
            .filter_map(|s| match &s.kind {
                ShapeKind::Polygon(pts) if pts.len() == 4 && s.stroke.is_none() => {
                    Some(pts.clone())
                }
                _ => None,
            })
            .collect();
        assert!(!grounds.is_empty());
        for (i, g) in grounds.iter().enumerate() {
            let others: Vec<Vec<Pos2>> = grounds[..i].to_vec();
            assert!(
                !git::label_collides(g, &p.lines, &commits, &others),
                "{src}\nlabel {i} collides"
            );
        }
    }
}

#[test]
fn sankey_gradient_is_many_bands_and_today_is_fixed_in_tests() {
    let p = placed("---\nconfig:\n  sankey:\n    linkColor: gradient\n---\nsankey-beta\nA,B,5\n");
    let bands = p
        .shapes
        .iter()
        .filter(|s| matches!(s.fill, Some(Tone::Blend(..))))
        .count();
    assert!(bands >= 24, "{bands}");
    let s =
        svg("---\nconfig:\n  sankey:\n    linkColor: gradient\n---\nsankey-beta\nA,B,5\n").unwrap();
    assert!(!s.contains("url("));
    let today = crate::date_format::days(crate::dates::Date {
        year: 2025,
        month: 1,
        day: 3,
    }) * 1440;
    gantt::set_today(Some(today));
    let Diagram::Gantt(g) = parse("gantt\n  dateFormat YYYY-MM-DD\n  T : 2025-01-01, 5d\n") else {
        panic!()
    };
    gantt::set_today(None);
    assert_eq!(g.today, Some(today));
}

#[test]
fn fin2_folding_view_scale_and_straggler_options() {
    // Folded cards and opened titles are buttons; a view can open one.
    let src =
        "flowchart LR\n  X --> A\n  subgraph g@{ view: collapsed } [Group]\n    A --> B\n  end\n";
    let p = placed(src);
    assert_eq!(p.folds.len(), 1);
    assert_eq!(p.folds[0].name, "Show 2 nodes in Group");
    assert!(!p.folds[0].open);
    let before = OPENED.with(|o| o.replace(vec!["g".into()]));
    let open = placed(src);
    OPENED.with(|o| *o.borrow_mut() = before);
    assert!(open.boxes.iter().any(|b| b.kind == BoxKind::Group));
    assert!(open.folds.iter().any(|f| f.open && f.id == "g"));
    // Exports use the written state.
    assert!(svg(src).unwrap().contains("2 nodes"));
    // Fit to the column, never below about 10 points; `useMaxWidth: false`
    // keeps its own size.
    assert_eq!(view_scale(400.0, 800.0, true), (1.0, false));
    let (k, scroll) = view_scale(4000.0, 800.0, true);
    assert!((k - 10.0 / FONT).abs() < 1e-4 && scroll);
    assert_eq!(view_scale(1200.0, 800.0, false), (1.0, true));
    assert!(!config::use_max_width(&config::read(
        "%%{init: {'flowchart': {'useMaxWidth': false}}}%%\nflowchart LR\n A\n"
    )));
    assert!(config::use_max_width(&config::read("flowchart LR\n A\n")));
    // Straggler options.
    let w = |s: &str| placed(s).size.x;
    let class = "classDiagram\n  class A\n";
    assert!(
        w(&format!(
            "%%{{init: {{'class': {{'diagramPadding': 60}}}}}}%%\n{class}"
        )) > w(class) + 60.0
    );
    let p = placed("classDiagram\n  class A:::thick\n  classDef thick stroke-width:5px\n");
    assert!(prims(&p).iter().any(|q| (q.width - 5.0).abs() < 0.01));
    let req = "requirementDiagram\n  requirement r {\n    id: 1\n  }\n";
    assert!(
        w(&format!(
            "%%{{init: {{'requirement': {{'rect_min_width': 500}}}}}}%%\n{req}"
        )) > w(req) + 150.0
    );
    let st = "stateDiagram-v2\n  state f <<fork>>\n  [*] --> f\n  f --> A\n  f --> B\n";
    assert!(
        w(&format!(
            "%%{{init: {{'state': {{'forkWidth': 300}}}}}}%%\n{st}"
        )) > w(st) + 60.0
    );
    let tl = "timeline\n  2020 : a\n  2021 : b\n";
    assert!(
        w(&format!(
            "%%{{init: {{'timeline': {{'width': 300}}}}}}%%\n{tl}"
        )) > w(tl) + 200.0
    );
    let xy = placed("%%{init: {'xyChart': {'titleFontSize': 32, 'xAxis': {'axisLineWidth': 4}}}}%%\nxychart-beta\n  title \"T\"\n  x-axis [a, b]\n  bar [1, 2]\n");
    assert!(xy
        .texts
        .iter()
        .any(|t| t.text == "T" && (t.size - 2.0).abs() < 0.01));
    assert!(prims(&xy).iter().any(|q| (q.width - 4.0).abs() < 0.01));
    let titled = "---\ntitle: Top\nconfig:\n  class:\n    titleTopMargin: 80\n---\nclassDiagram\n  class A\n";
    assert!(
        placed(titled).size.y
            > placed("---\ntitle: Top\n---\nclassDiagram\n  class A\n")
                .size
                .y
                + 30.0
    );
}

#[test]
fn fin2_font_families_measure_and_draw_in_their_face() {
    // Only where the system has the face (macOS, not the built-in fonts).
    if typefaces::pick("Chalkduster").is_none() {
        return;
    }
    let text = "A fairly long label";
    let helv = label::svg_measure(text);
    let chalk = typefaces::measure_in("Chalkduster", text, &label::svg_measure);
    assert!(
        (chalk.x - helv.x).abs() > helv.x * 0.05,
        "{chalk:?} {helv:?}"
    );
    assert_eq!(chalk.y, helv.y);
    // The SVG names the face and sizes its boxes by it.
    let plain = "flowchart LR\n  A[A fairly long label] --> B[Second]\n";
    let named = format!("%%{{init: {{'fontFamily': 'Chalkduster'}}}}%%\n{plain}");
    let (a, b) = (svg(plain).unwrap(), svg(&named).unwrap());
    assert!(b.contains("font-family=\"Chalkduster, Helvetica"), "{b}");
    let width = |s: &str| -> f32 {
        let at = s.find("<rect").unwrap();
        let w = s[at..].split("width=\"").nth(1).unwrap();
        w[..w.find('"').unwrap()].parse().unwrap()
    };
    assert!(
        (width(&a) - width(&b)).abs() > 3.0,
        "{} {}",
        width(&a),
        width(&b)
    );
    // A section's own family leads.
    assert_eq!(
        config::font_family(&config::read(
            "%%{init: {'flowchart': {'fontFamily': 'Chalkduster'}, 'fontFamily': 'Arial'}}%%\nflowchart LR\n A\n"
        ))
        .as_deref(),
        Some("Chalkduster")
    );
    // Per-kind families: sequence actors, C4 people, use case actors.
    let seq = "%%{init: {'sequence': {'actorFontFamily': 'Chalkduster'}}}%%\nsequenceDiagram\n  Alice->>Bob: Hello there\n";
    let p = placed(seq);
    assert!(!p.text_fonts.is_empty());
    assert!(p
        .text_fonts
        .iter()
        .all(|(i, f)| f == "Chalkduster"
            && (p.texts[*i].text == "Alice" || p.texts[*i].text == "Bob")));
    let ps = prims(&p);
    assert!(ps.iter().any(|q| q.font.as_deref() == Some("Chalkduster")));
    assert!(ps.iter().any(
        |q| matches!(&q.kind, paint::PrimKind::Text { text, .. } if text == "Hello there")
            && q.font.is_none()
    ));
    let s = svg(seq).unwrap();
    assert!(s.contains("font-family=\"Chalkduster, "), "{s}");
    let c4 = "%%{init: {'c4': {'personFontFamily': 'Chalkduster'}}}%%\nC4Context\n  Person(u, \"User\", \"Someone\")\n  System(s, \"Shop\")\n  Rel(u, s, \"Uses\")\n";
    let p = placed(c4);
    assert!(p
        .text_fonts
        .iter()
        .any(|(i, _)| p.texts[*i].text.contains("User")));
    assert!(!p
        .text_fonts
        .iter()
        .any(|(i, _)| p.texts[*i].text.contains("Shop")));
    let uc = "%%{init: {'usecase': {'actorFontFamily': 'Chalkduster'}}}%%\nusecase\n  actor Shopper\n  Shopper --> (Buy)\n";
    if let Some(p) = prepare(uc, &estimate).1 {
        assert!(
            p.text_fonts
                .iter()
                .any(|(i, _)| p.texts[*i].text == "Shopper"),
            "{:?}",
            p.text_fonts
        );
    }
}

#[test]
fn fin2_c4_spacing_and_own_title_margins() {
    let c4 = "C4Context\n  Person(a, \"A\")\n  Person(b, \"B\")\n  Person(c, \"C\")\n  Person(d, \"D\")\n  Person(e, \"E\")\n";
    let with = |cfg: &str| placed(&format!("%%{{init: {{'c4': {{{cfg}}}}}}}%%\n{c4}"));
    let base = placed(c4);
    // `boxMargin` widens the gaps; `nextLinePaddingX` moves later rows in.
    assert!(with("'boxMargin': 40").size.x > base.size.x + 40.0);
    let shifted = with("'nextLinePaddingX': 120");
    let x_of = |p: &Placed, name: &str| {
        p.texts
            .iter()
            .find(|t| t.text.contains(name))
            .map(|t| t.center.x)
            .unwrap()
    };
    assert!((x_of(&shifted, "E") - x_of(&base, "E") - 120.0).abs() < 1.0);
    assert!((x_of(&shifted, "A") - x_of(&base, "A")).abs() < 1.0);
    // `wrapPadding` narrows the room a description wraps in.
    let long = "C4Context\n  System(s, \"Shop\", \"A system with a long description that wraps over lines\")\n";
    let lines = |p: &Placed| {
        p.texts
            .iter()
            .map(|t| t.text.lines().count())
            .sum::<usize>()
    };
    let wide = placed(long);
    let narrow = placed(&format!(
        "%%{{init: {{'c4': {{'wrapPadding': 40}}}}}}%%\n{long}"
    ));
    assert!(lines(&narrow) > lines(&wide));
    // `titleTopMargin` for a type that places its own title.
    let gantt =
        "gantt\n  title Plan\n  dateFormat YYYY-MM-DD\n  section A\n  One :a1, 2024-01-01, 3d\n";
    let roomy = placed(&format!(
        "%%{{init: {{'gantt': {{'titleTopMargin': 90}}}}}}%%\n{gantt}"
    ));
    assert!(roomy.size.y > placed(gantt).size.y + 20.0);
    // Sequence `boxTextMargin` widens a box's tab.
    let boxed = "sequenceDiagram\n  box Aqua Team\n  participant A\n  end\n  A->>A: hi\n";
    let margin = placed(&format!(
        "%%{{init: {{'sequence': {{'boxTextMargin': 30}}}}}}%%\n{boxed}"
    ));
    assert!(margin.size.x >= placed(boxed).size.x);
    // Journey task font size and height.
    let j = "journey\n  section S\n  Task one: 5: Me\n";
    let big = placed(&format!(
        "%%{{init: {{'journey': {{'taskFontSize': 28, 'height': 200}}}}}}%%\n{j}"
    ));
    assert!(big
        .texts
        .iter()
        .any(|t| t.text == "Task one" && (t.size - 2.0).abs() < 0.01));
    assert!(big.size.y > placed(j).size.y + 60.0);
}
