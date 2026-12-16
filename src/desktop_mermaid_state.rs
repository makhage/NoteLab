//! State diagrams (mermaid slice): states with descriptions, `[*]` start
//! and end in every scope, labelled transitions, composite states (nested),
//! `<<choice>>`, `<<fork>>` and `<<join>>`, notes, concurrent regions
//! (`--`), directions and colours; laid out in layers with curved edges.
use super::egui::{pos2, Rect};
use super::layered::{self, End, GCluster, GEdge, GNode, Graph};
use super::{
    author_paint, clean_label, fail, parse_colors, quote, Align, BoxKind, Colors, Dir, Paint,
    ParseError, Placed, PlacedBox, PlacedLine, PlacedShape, PlacedText, Shape, ShapeKind, Tone,
    Vec2, MAX_DEPTH, MAX_EDGES, MAX_GROUPS, MAX_NODES,
};
use std::collections::HashMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    Normal,
    Start,
    End,
    Choice,
    Fork,
    Join,
}
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct StateNode {
    pub id: String,
    pub label: String,
    pub descr: Vec<String>,
    pub kind: Kind,
    /// The composite state it is inside.
    pub parent: Option<usize>,
    /// Its concurrent region inside that state.
    pub region: usize,
    pub colors: Colors,
    pub classes: Vec<String>,
}
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Transition {
    pub from: usize,
    pub to: usize,
    pub label: String,
}
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Note {
    pub text: String,
    pub state: usize,
    pub right: bool,
}
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct State {
    pub dir: Dir,
    pub states: Vec<StateNode>,
    pub transitions: Vec<Transition>,
    pub notes: Vec<Note>,
    /// Each composite state's regions and direction.
    pub regions: HashMap<usize, usize>,
    pub dirs: HashMap<usize, Dir>,
}
impl State {
    pub(crate) fn named_states(&self) -> usize {
        self.states
            .iter()
            .filter(|s| !matches!(s.kind, Kind::Start | Kind::End))
            .count()
    }
    pub(crate) fn composite(&self, i: usize) -> bool {
        self.states.iter().any(|s| s.parent == Some(i))
    }
}

struct Parser {
    s: State,
    ids: HashMap<String, usize>,
    /// Start and end pseudo-states per (scope, region, start?).
    ends: HashMap<(Option<usize>, usize, bool), usize>,
    defs: HashMap<String, Colors>,
    styles: Vec<(String, Colors)>,
}
impl Parser {
    fn region(&self, scope: Option<usize>) -> usize {
        scope.map_or(0, |c| self.s.regions.get(&c).copied().unwrap_or(1) - 1)
    }
    fn state(&mut self, raw: &str, scope: Option<usize>, start: bool) -> Option<usize> {
        let raw = raw.trim();
        let (id, cls) = match raw.split_once(":::") {
            Some((a, b)) => (a.trim(), Some(b.trim())),
            None => (raw, None),
        };
        if id.is_empty() || id.contains(char::is_whitespace) {
            return None;
        }
        if self.s.states.len() >= MAX_NODES {
            return None;
        }
        if id == "[*]" {
            let region = self.region(scope);
            let key = (scope, region, start);
            if let Some(&i) = self.ends.get(&key) {
                return Some(i);
            }
            self.s.states.push(StateNode {
                id: id.to_owned(),
                label: String::new(),
                descr: Vec::new(),
                kind: if start { Kind::Start } else { Kind::End },
                parent: scope,
                region,
                colors: Colors::default(),
                classes: Vec::new(),
            });
            let i = self.s.states.len() - 1;
            self.ends.insert(key, i);
            return Some(i);
        }
        let i = match self.ids.get(id) {
            Some(&i) => i,
            None => {
                let region = self.region(scope);
                self.s.states.push(StateNode {
                    id: id.to_owned(),
                    label: clean_label(id),
                    descr: Vec::new(),
                    kind: Kind::Normal,
                    parent: scope,
                    region,
                    colors: Colors::default(),
                    classes: Vec::new(),
                });
                self.ids.insert(id.to_owned(), self.s.states.len() - 1);
                self.s.states.len() - 1
            }
        };
        if let Some(k) = cls {
            if self.s.states[i].classes.len() < 8 {
                self.s.states[i].classes.push(k.to_owned());
            }
        }
        Some(i)
    }
}

pub(crate) fn parse(lines: &[(usize, &str)]) -> Result<State, ParseError> {
    let mut p = Parser {
        s: State {
            dir: Dir::Down,
            states: Vec::new(),
            transitions: Vec::new(),
            notes: Vec::new(),
            regions: HashMap::new(),
            dirs: HashMap::new(),
        },
        ids: HashMap::new(),
        ends: HashMap::new(),
        defs: HashMap::new(),
        styles: Vec::new(),
    };
    let mut stack: Vec<(usize, usize)> = Vec::new();
    // A note over several lines: (state, right, text, line).
    let mut note: Option<(usize, bool, Vec<String>, usize)> = None;
    for &(no, line) in lines {
        let st = line.trim();
        if let Some((state, right, text, _)) = &mut note {
            if st == "end note" {
                let text = super::wrap(&text.join("\n"), 40);
                if p.s.notes.len() < 64 {
                    p.s.notes.push(Note {
                        text,
                        state: *state,
                        right: *right,
                    });
                }
                note = None;
            } else if text.len() < 40 {
                text.push(clean_label(st));
            }
            continue;
        }
        if st.is_empty() || st.starts_with("%%") {
            continue;
        }
        let scope = stack.last().map(|s| s.0);
        if st == "}" {
            if stack.pop().is_none() {
                return fail(no, "`}` has no composite state to close");
            }
            continue;
        }
        if st == "--" {
            let Some(c) = scope else {
                return fail(no, "`--` separates regions inside a composite state");
            };
            let r = p.s.regions.entry(c).or_insert(1);
            *r = (*r + 1).min(16);
            continue;
        }
        let word = st.split_whitespace().next().unwrap_or("");
        let rest = st[word.len()..].trim();
        match word {
            "state" => {
                let opens = rest.ends_with('{');
                let rest = rest.trim_end_matches('{').trim();
                let (label, decl) = if let Some(q) = rest.strip_prefix('"') {
                    let Some(close) = q.find('"') else {
                        return fail(no, "the state's description has no closing `\"`");
                    };
                    let after = q[close + 1..].trim();
                    let Some(id) = after.strip_prefix("as ") else {
                        return fail(no, "write `state \"Description\" as Id`");
                    };
                    (Some(clean_label(&q[..close])), id.trim())
                } else if let Some((id, label)) = rest.split_once(" as ") {
                    // `state Id as "Label"` is not Mermaid; read it kindly.
                    (Some(clean_label(label)), id.trim())
                } else {
                    (None, rest)
                };
                let (decl, kind) = match decl.find("<<") {
                    Some(i) => {
                        let k = decl[i + 2..]
                            .trim_end_matches(">>")
                            .trim()
                            .to_ascii_lowercase();
                        let kind = match k.as_str() {
                            "choice" => Kind::Choice,
                            "fork" => Kind::Fork,
                            "join" => Kind::Join,
                            _ => Kind::Normal,
                        };
                        (decl[..i].trim(), kind)
                    }
                    None => (decl, Kind::Normal),
                };
                let (decl, descr) = match decl.split_once(':') {
                    Some((d, text)) if !d.contains("::") => (d.trim(), Some(text)),
                    _ => (decl, None),
                };
                let Some(i) = p.state(decl, scope, false) else {
                    if p.s.states.len() >= MAX_NODES {
                        continue;
                    }
                    return fail(no, format!("`{}` is not a state name", quote(decl)));
                };
                if let Some(l) = label {
                    p.s.states[i].label = l;
                }
                if let Some(d) = descr {
                    p.s.states[i].descr.push(clean_label(d));
                }
                if kind != Kind::Normal {
                    p.s.states[i].kind = kind;
                }
                if opens {
                    if stack.len() >= MAX_DEPTH || stack.iter().any(|s| s.0 == i) {
                        return fail(no, "composite states nest too deeply");
                    }
                    if p.s.regions.len() >= MAX_GROUPS {
                        return fail(no, "too many composite states");
                    }
                    p.s.regions.entry(i).or_insert(1);
                    stack.push((i, no));
                }
                continue;
            }
            "note" => {
                let (right, after) = if let Some(r) = rest.strip_prefix("right of") {
                    (true, r)
                } else if let Some(r) = rest.strip_prefix("left of") {
                    (false, r)
                } else {
                    return fail(no, "a note is `right of` or `left of` a state");
                };
                let (target, text) = match after.split_once(':') {
                    Some((t, x)) => (t.trim(), Some(x)),
                    None => (after.trim(), None),
                };
                let Some(i) = p.state(target, scope, false) else {
                    return fail(no, "a note needs a state to sit by");
                };
                match text {
                    Some(t) => {
                        if p.s.notes.len() < 64 {
                            p.s.notes.push(Note {
                                text: super::wrap(&clean_label(t), 40),
                                state: i,
                                right,
                            });
                        }
                    }
                    None => note = Some((i, right, Vec::new(), no)),
                }
                continue;
            }
            "direction" => {
                let d = match rest {
                    "LR" => Dir::Right,
                    "RL" => Dir::Left,
                    "BT" => Dir::Up,
                    _ => Dir::Down,
                };
                match scope {
                    Some(c) => {
                        p.s.dirs.insert(c, d);
                    }
                    None => p.s.dir = d,
                }
                continue;
            }
            "classDef" => {
                let (names, style) = rest.split_once(char::is_whitespace).unwrap_or((rest, ""));
                for n in names.split(',') {
                    if p.defs.len() < 256 {
                        p.defs.insert(n.trim().to_owned(), parse_colors(style));
                    }
                }
                continue;
            }
            "class" => {
                if let Some((ids, name)) = rest.rsplit_once(char::is_whitespace) {
                    for id in ids.split(',') {
                        if let Some(&i) = p.ids.get(id.trim()) {
                            if p.s.states[i].classes.len() < 8 {
                                p.s.states[i].classes.push(name.trim().to_owned());
                            }
                        }
                    }
                }
                continue;
            }
            "style" => {
                if let Some((ids, style)) = rest.split_once(char::is_whitespace) {
                    for id in ids.split(',') {
                        if p.styles.len() < 4 * MAX_NODES {
                            p.styles.push((id.trim().to_owned(), parse_colors(style)));
                        }
                    }
                }
                continue;
            }
            "hide" | "scale" | "click" | "accTitle" | "accDescr" | "title" => continue,
            _ => {}
        }
        if let Some(at) = st.find("-->") {
            let from = &st[..at];
            // `B:::class : label`: the label's colon is not the class's.
            let (to, label) = match super::class::split_label(&st[at + 3..]) {
                (t, Some(l)) => (t, clean_label(l)),
                (t, None) => (t, String::new()),
            };
            if from.trim().is_empty() || to.trim().is_empty() {
                return fail(no, "a transition needs a state on both sides of `-->`");
            }
            let (Some(a), Some(b)) = (p.state(from, scope, true), p.state(to, scope, false)) else {
                if p.s.states.len() >= MAX_NODES {
                    continue;
                }
                return fail(
                    no,
                    format!("`{}` is not a transition between states", quote(st)),
                );
            };
            if p.s.transitions.len() < MAX_EDGES {
                p.s.transitions.push(Transition {
                    from: a,
                    to: b,
                    label: super::wrap(&label, 24),
                });
            }
            continue;
        }
        if let Some((id, descr)) = st.split_once(':') {
            let Some(i) = p.state(id, scope, false) else {
                return fail(no, format!("`{}` is not a state name", quote(id)));
            };
            if p.s.states[i].descr.len() < 16 {
                p.s.states[i].descr.push(clean_label(descr));
            }
            continue;
        }
        if p.state(st, scope, false).is_none() {
            return fail(
                no,
                format!("`{}` is not a state or a transition", quote(st)),
            );
        }
    }
    if let Some((_, _, _, no)) = note {
        return fail(no, "the note is never closed with `end note`");
    }
    if let Some(&(c, no)) = stack.last() {
        return fail(
            no,
            format!("state `{}` is never closed with `}}`", p.s.states[c].id),
        );
    }
    let mut defs = std::mem::take(&mut p.defs);
    // fin-polish: `themeCSS` classes stand in for missing `classDef`s.
    for (name, style) in super::css_classes() {
        defs.entry(name).or_insert_with(|| parse_colors(&style));
    }
    for s in &mut p.s.states {
        let mut colors = Colors::default();
        if s.kind == Kind::Normal {
            colors = defs.get("default").copied().unwrap_or_default();
        }
        for k in &s.classes {
            if let Some(d) = defs.get(k) {
                colors = colors.over(*d);
            }
        }
        s.colors = colors;
    }
    for (id, colors) in std::mem::take(&mut p.styles) {
        if let Some(&i) = p.ids.get(&id) {
            p.s.states[i].colors = p.s.states[i].colors.over(colors);
        }
    }
    Ok(p.s)
}

// ---------------------------------------------------------------- layout

pub(crate) fn layout(s: &State, measure: &dyn Fn(&str) -> Vec2) -> Placed {
    let n = s.states.len();
    let composite: Vec<bool> = (0..n).map(|i| s.composite(i)).collect();
    // Clusters: one per composite state, and one per region when it has
    // more than one.
    let mut cluster_of = vec![usize::MAX; n];
    let mut clusters: Vec<GCluster> = Vec::new();
    let mut region_clusters: HashMap<(usize, usize), usize> = HashMap::new();
    let mut owners: Vec<usize> = Vec::new();
    // Parents first, so cluster parents exist.
    let depth = |mut i: usize| {
        let mut d = 0;
        while let Some(p) = s.states[i].parent {
            i = p;
            d += 1;
            if d > MAX_DEPTH + 1 {
                break;
            }
        }
        d
    };
    let mut order: Vec<usize> = (0..n).filter(|&i| composite[i]).collect();
    order.sort_by_key(|&i| (depth(i), i));
    let inside = |st: &StateNode,
                  region_clusters: &HashMap<(usize, usize), usize>,
                  cluster_of: &[usize]|
     -> Option<usize> {
        let p = st.parent?;
        region_clusters
            .get(&(p, st.region))
            .copied()
            .or_else(|| (cluster_of[p] != usize::MAX).then_some(cluster_of[p]))
    };
    for &i in &order {
        let st = &s.states[i];
        let parent = inside(st, &region_clusters, &cluster_of);
        clusters.push(GCluster {
            parent,
            title: measure(&super::label::bold(&st.label)),
            dir: s.dirs.get(&i).copied(),
        });
        owners.push(i);
        cluster_of[i] = clusters.len() - 1;
        let regions = s.regions.get(&i).copied().unwrap_or(1);
        if regions > 1 {
            for r in 0..regions {
                clusters.push(GCluster {
                    parent: Some(cluster_of[i]),
                    title: Vec2::ZERO,
                    dir: s.dirs.get(&i).copied(),
                });
                owners.push(usize::MAX);
                region_clusters.insert((i, r), clusters.len() - 1);
            }
        }
    }
    let vertical = matches!(s.dir, Dir::Down | Dir::Up);
    let mut node_of = vec![usize::MAX; n];
    let mut nodes: Vec<GNode> = Vec::new();
    let mut texts_size: Vec<(Vec2, Vec2)> = Vec::new();
    let unit = super::setting(&["state.sizeUnit"], 1.0, 30.0).map_or(1.0, |u| u / 5.0);
    let pad_extra = super::setting(&["state.padding"], 0.0, 60.0).map_or(0.0, |p| p - 8.0);
    for (i, st) in s.states.iter().enumerate() {
        if composite[i] {
            continue;
        }
        let (size, shape) = match st.kind {
            // fin2: `state.sizeUnit` (5 by default) sizes the start and
            // end dots.
            Kind::Start => (Vec2::splat(16.0 * unit), Shape::Circle),
            Kind::End => (Vec2::splat(20.0 * unit), Shape::Circle),
            Kind::Choice => (Vec2::splat(28.0), Shape::Diamond),
            Kind::Fork | Kind::Join => (
                // fin2: `state.forkWidth` and `forkHeight`.
                {
                    let fw = super::setting(&["state.forkWidth"], 4.0, 400.0)
                        .map_or(76.0, |v| v * 76.0 / 70.0);
                    let fh =
                        super::setting(&["state.forkHeight"], 2.0, 60.0).map_or(8.0, |v| v * 1.14);
                    if vertical {
                        Vec2::new(fw, fh)
                    } else {
                        Vec2::new(fh, fw)
                    }
                },
                Shape::Rect,
            ),
            Kind::Normal => {
                let title = measure(&super::label::bold(&st.label));
                let descr = if st.descr.is_empty() {
                    Vec2::ZERO
                } else {
                    measure(&st.descr.join("\n"))
                };
                // fin2: `state.padding` (8 by default) inside the box.
                let w = title.x.max(descr.x) + 30.0 + pad_extra * 2.0;
                let h = if st.descr.is_empty() {
                    title.y + 18.0
                } else {
                    title.y + descr.y + 26.0
                } + pad_extra * 2.0;
                texts_size.push((title, descr));
                (Vec2::new(w.max(60.0), h.max(34.0)), Shape::Round)
            }
        };
        nodes.push(GNode {
            size,
            cluster: inside(st, &region_clusters, &cluster_of),
            shape,
            beside: None,
        });
        node_of[i] = nodes.len() - 1;
    }
    let end_of = |i: usize| -> End {
        if composite[i] {
            End::Cluster(cluster_of[i])
        } else {
            End::Node(node_of[i])
        }
    };
    let mut edges: Vec<GEdge> = s
        .transitions
        .iter()
        .map(|t| GEdge {
            from: end_of(t.from),
            to: end_of(t.to),
            label: (!t.label.is_empty()).then(|| measure(&t.label)),
        })
        .collect();
    let note_base = nodes.len();
    // fin2: `state.noteMargin` (10 by default) inside a note.
    let note_pad = super::setting(&["state.noteMargin"], 0.0, 60.0)
        .map_or(Vec2::new(20.0, 14.0), |m| Vec2::new(m * 2.0, m * 1.4));
    for note in &s.notes {
        let size = measure(&note.text) + note_pad;
        let host = note.state;
        let (cluster, beside) = if composite[host] {
            (inside(&s.states[host], &region_clusters, &cluster_of), None)
        } else {
            (
                nodes[node_of[host]].cluster,
                Some((node_of[host], note.right)),
            )
        };
        nodes.push(GNode {
            size,
            cluster,
            shape: Shape::Rect,
            beside,
        });
        edges.push(GEdge {
            from: end_of(host),
            to: End::Node(nodes.len() - 1),
            label: None,
        });
    }
    let graph = Graph {
        dir: s.dir,
        nodes,
        clusters,
        edges,
        node_gap: super::setting(&["state.nodeSpacing"], 0.0, 400.0).map_or(36.0, |v| v * 0.72),
        rank_gap: super::setting(&["state.rankSpacing"], 0.0, 400.0).map_or(46.0, |v| v * 0.92),
    };
    let laid = layered::layout(&graph, layered::Style::Curved);
    let mut placed = Placed::default();
    // Composite states, outermost first; regions are split by dashed lines.
    for (c, owner) in owners.iter().enumerate() {
        let Some(r) = laid.clusters[c] else { continue };
        if *owner == usize::MAX {
            continue;
        }
        let st = &s.states[*owner];
        let (paint, text) = author_paint(st.colors);
        let mut b = PlacedBox::new(r, BoxKind::Group);
        b.paint = paint;
        // fin-polish: `altBackground` behind composite states.
        if b.paint.is_none() {
            if let Some(alt) = super::var_tone("altBackground") {
                b.paint = Some(super::Paint {
                    fill: Some(alt),
                    stroke: Some(Tone::Quiet),
                });
            }
        }
        placed.boxes.push(b);
        let t = measure(&super::label::bold(&st.label));
        let lines: Vec<&[super::egui::Pos2]> = laid.lines.iter().map(|l| &l[..]).collect();
        let (at, crossed) = super::title_spot(r, t, &lines, true);
        let mut title = PlacedText::new(st.label.clone(), at)
            .strong()
            .color(text.or(super::var_tone("labelColor")).unwrap_or(Tone::Ink))
            .align(Align::Left);
        title.ground = crossed;
        placed.texts.push(title);
        let regions = s.regions.get(owner).copied().unwrap_or(1);
        if regions > 1 {
            let mut rects: Vec<Rect> = (0..regions)
                .filter_map(|k| {
                    region_clusters
                        .get(&(*owner, k))
                        .and_then(|&rc| laid.clusters[rc])
                })
                .collect();
            let side_by_side = rects.len() >= 2 && {
                let (a, b) = (rects[0], rects[1]);
                (a.center().y - b.center().y).abs() < (a.center().x - b.center().x).abs()
            };
            if side_by_side {
                rects.sort_by(|a, b| a.left().total_cmp(&b.left()));
            } else {
                rects.sort_by(|a, b| a.top().total_cmp(&b.top()));
            }
            for w in rects.windows(2) {
                let line = if side_by_side {
                    let x = (w[0].right() + w[1].left()) / 2.0;
                    vec![pos2(x, r.top() + t.y + 14.0), pos2(x, r.bottom() - 4.0)]
                } else {
                    let y = (w[0].bottom() + w[1].top()) / 2.0;
                    vec![pos2(r.left() + 4.0, y), pos2(r.right() - 4.0, y)]
                };
                placed.lines.push(PlacedLine::new(line).dashed().quiet());
            }
        }
    }
    for (e, t) in s.transitions.iter().enumerate() {
        if laid.lines[e].len() < 2 {
            continue;
        }
        placed
            .lines
            .push(PlacedLine::new(laid.lines[e].clone()).arrow());
        if let (false, Some(at)) = (t.label.is_empty(), laid.labels[e]) {
            placed
                .texts
                .push(PlacedText::new(t.label.clone(), at).ground());
        }
    }
    for e in s.transitions.len()..laid.lines.len() {
        if laid.lines[e].len() >= 2 {
            placed
                .lines
                .push(PlacedLine::new(laid.lines[e].clone()).dashed().quiet());
        }
    }
    let mut normal = 0;
    for (i, st) in s.states.iter().enumerate() {
        if composite[i] {
            continue;
        }
        let rect = laid.nodes[node_of[i]];
        let ink = Paint {
            fill: Some(Tone::Ink),
            stroke: Some(Tone::Ink),
        };
        match st.kind {
            Kind::Start => placed
                .boxes
                .push(PlacedBox::new(rect, BoxKind::Node(Shape::Circle)).paint(ink)),
            Kind::End => {
                placed
                    .boxes
                    .push(
                        PlacedBox::new(rect, BoxKind::Node(Shape::Circle)).paint(Paint {
                            fill: Some(Tone::Paper),
                            stroke: Some(Tone::Ink),
                        }),
                    );
                placed.shapes.push(
                    PlacedShape::new(ShapeKind::Ellipse {
                        center: rect.center(),
                        radius: Vec2::splat((rect.width() / 2.0 - 4.5 * unit).max(1.0)),
                    })
                    .fill(Tone::Ink),
                );
            }
            Kind::Choice => placed
                .boxes
                .push(PlacedBox::new(rect, BoxKind::Node(Shape::Diamond))),
            Kind::Fork | Kind::Join => placed
                .boxes
                .push(PlacedBox::new(rect, BoxKind::Node(Shape::Rect)).paint(ink)),
            Kind::Normal => {
                let (paint, text) = author_paint(st.colors);
                let mut b = PlacedBox::new(rect, BoxKind::Node(Shape::Round));
                b.paint = paint;
                placed.boxes.push(b);
                let ink = text.or(super::var_tone("labelColor")).unwrap_or(Tone::Ink);
                let (title, descr) = texts_size[normal];
                normal += 1;
                if st.descr.is_empty() {
                    placed
                        .texts
                        .push(PlacedText::new(st.label.clone(), rect.center()).color(ink));
                } else {
                    let ty = rect.top() + 8.0 + title.y / 2.0;
                    placed.texts.push(
                        PlacedText::new(st.label.clone(), pos2(rect.center().x, ty))
                            .strong()
                            .color(ink),
                    );
                    let sy = rect.top() + title.y + 14.0;
                    placed.lines.push(
                        PlacedLine::new(vec![pos2(rect.left(), sy), pos2(rect.right(), sy)])
                            .quiet()
                            .color(Tone::Accent),
                    );
                    placed.texts.push(
                        PlacedText::new(
                            st.descr.join("\n"),
                            pos2(rect.center().x, sy + 6.0 + descr.y / 2.0),
                        )
                        .color(ink),
                    );
                }
            }
        }
    }
    for (j, note) in s.notes.iter().enumerate() {
        let rect = laid.nodes[note_base + j];
        placed.boxes.push(PlacedBox::new(rect, BoxKind::Note));
        placed
            .texts
            .push(PlacedText::new(note.text.clone(), rect.center()));
    }
    placed.size = laid.size;
    // fin2: `state.diagramPadding`.
    super::pad_drawing(&mut placed, &["state.diagramPadding"]);
    placed
}
