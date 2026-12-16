//! Mind maps (mermaid slice): a tree written by indentation, with node
//! shapes (`[square]`, `(rounded)`, `((circle))`, `))bang((`, `)cloud(`,
//! `{{hexagon}}`, or plain text), laid out as a two-sided tidy tree: the
//! root in the middle, its branches split between left and right by size,
//! each child beside its parent and siblings stacked around the parent's
//! middle. `::icon(fa fa-book)` puts an icon in the node above it (an
//! original drawing, or a neutral glyph); `:::a b` gives it classes, which
//! take colours from a `classDef` (mm-polish).
use super::egui::{pos2, Pos2, Rect};
use super::{
    clean_label, fail, BoxKind, Paint, ParseError, Placed, PlacedBox, PlacedLine, PlacedShape,
    PlacedText, Shape, ShapeKind, Tone, Vec2, MAX_DEPTH, MAX_NODES,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum MShape {
    Plain,
    Square,
    Rounded,
    Circle,
    Bang,
    Cloud,
    Hexagon,
}
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct MNode {
    pub label: String,
    pub shape: MShape,
    pub parent: Option<usize>,
    pub depth: usize,
    /// mm-polish: its icon (`::icon(fa fa-book)`), classes and colours.
    pub icon: Option<String>,
    pub classes: Vec<String>,
    pub colors: super::Colors,
}
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Mindmap {
    pub nodes: Vec<MNode>,
    /// `::icon()` lines read.
    pub icons: usize,
}

/// A node's text and shape: `id[Text]`, `id((Text))`, … or plain text.
fn node_text(t: &str) -> (String, MShape) {
    const SHAPES: [(&str, &str, MShape); 6] = [
        ("((", "))", MShape::Circle),
        ("))", "((", MShape::Bang),
        ("{{", "}}", MShape::Hexagon),
        (")", "(", MShape::Cloud),
        ("(", ")", MShape::Rounded),
        ("[", "]", MShape::Square),
    ];
    let t = t.split(" :::").next().unwrap_or(t).trim();
    let first = t.find(['(', ')', '[', '{']);
    if let Some(i) = first {
        for (open, close, shape) in SHAPES {
            if t[i..].starts_with(open)
                && t.ends_with(close)
                && t.len() >= i + open.len() + close.len()
            {
                let inner = &t[i + open.len()..t.len() - close.len()];
                return (super::wrap(&clean_label(inner), wrap_at()), shape);
            }
        }
    }
    (super::wrap(&clean_label(t), wrap_at()), MShape::Plain)
}

/// A node line whose Markdown string ("` … `") is left open takes the
/// following lines up to the one that closes it (at most 20 more), keeping
/// its own line number. A string that never closes there (or one in a
/// `%%` comment) joins nothing: the lines stay as written.
fn join_markdown(lines: &[(usize, &str)]) -> Vec<(usize, String)> {
    let open = |t: &str| t.matches("\"`").count() > t.matches("`\"").count();
    let mut out: Vec<(usize, String)> = Vec::new();
    let mut k = 0;
    while k < lines.len() {
        let (no, line) = lines[k];
        k += 1;
        let mut text = line.to_owned();
        if open(line) && !line.trim_start().starts_with("%%") {
            let mut joined = text.clone();
            for (j, &(_, next)) in lines.iter().enumerate().skip(k).take(20) {
                joined.push('\n');
                joined.push_str(next.trim());
                if !open(&joined) {
                    text = joined;
                    k = j + 1;
                    break;
                }
            }
        }
        out.push((no, text));
    }
    out
}

pub(crate) fn parse(lines: &[(usize, &str)]) -> Result<Mindmap, ParseError> {
    let mut m = Mindmap {
        nodes: Vec::new(),
        icons: 0,
    };
    let mut stack: Vec<(usize, usize)> = Vec::new();
    let mut defs: std::collections::HashMap<String, super::Colors> = Default::default();
    let lines = join_markdown(lines);
    for (no, line) in lines.iter().map(|(n, l)| (*n, l.as_str())) {
        if line.trim().is_empty() || line.trim().starts_with("%%") {
            continue;
        }
        let indent = line
            .chars()
            .take_while(|c| c.is_whitespace())
            .fold(0usize, |w, c| w + if c == '\t' { 4 } else { 1 });
        let t = line.trim();
        // mm-polish: the icon and classes of the node above.
        if let Some(inner) = t.strip_prefix("::icon(") {
            m.icons += 1;
            let name = inner.trim_end().trim_end_matches(')').trim();
            if let Some(last) = m.nodes.last_mut() {
                if !name.is_empty() {
                    last.icon = Some(name.chars().take(60).collect());
                }
            }
            continue;
        }
        if let Some(names) = t.strip_prefix(":::") {
            if let Some(last) = m.nodes.last_mut() {
                for n in names.split_whitespace().take(8) {
                    last.classes.push(n.to_owned());
                }
            }
            continue;
        }
        if let Some(rest) = t.strip_prefix("classDef ") {
            let (names, style) = rest.split_once(char::is_whitespace).unwrap_or((rest, ""));
            for n in names.split(',') {
                if defs.len() < 256 {
                    defs.insert(n.trim().to_owned(), super::parse_colors(style));
                }
            }
            continue;
        }
        if m.nodes.len() >= MAX_NODES {
            break;
        }
        while stack.last().is_some_and(|&(i, _)| i >= indent) {
            stack.pop();
        }
        let classes: Vec<String> = t
            .split_once(" :::")
            .map(|(_, c)| c.split_whitespace().take(8).map(str::to_owned).collect())
            .unwrap_or_default();
        let (label, shape) = node_text(t);
        let parent = stack.last().map(|&(_, n)| n);
        if parent.is_none() && !m.nodes.is_empty() {
            return fail(no, "a mind map has one root; indent this line under it");
        }
        // Deeper than the limit: it joins the deepest allowed level.
        let mut parent = parent;
        while let Some(p) = parent {
            if m.nodes[p].depth < MAX_DEPTH {
                break;
            }
            parent = m.nodes[p].parent;
        }
        let depth = parent.map_or(0, |p| m.nodes[p].depth + 1);
        m.nodes.push(MNode {
            label,
            shape,
            parent,
            depth,
            icon: None,
            classes,
            colors: super::Colors::default(),
        });
        stack.push((indent, m.nodes.len() - 1));
    }
    for nd in &mut m.nodes {
        let mut c = super::Colors::default();
        for k in &nd.classes {
            if let Some(d) = defs.get(k) {
                c = c.over(*d);
            }
        }
        nd.colors = c;
    }
    Ok(m)
}

/// fin-polish: `mindmap.maxNodeWidth` (200 by default) as characters.
fn wrap_at() -> usize {
    super::setting(&["mindmap.maxNodeWidth"], 40.0, 2000.0)
        .map_or(24, |w| (w / 8.3).round() as usize)
}

fn node_size(shape: MShape, text: Vec2) -> Vec2 {
    // fin-polish: `mindmap.padding` (10 by default) around the text.
    let extra = super::setting(&["mindmap.padding"], 0.0, 80.0).map_or(0.0, |p| (p - 10.0) * 2.0);
    let text = text + Vec2::splat(extra);
    match shape {
        MShape::Plain => text + Vec2::new(12.0, 10.0),
        MShape::Square | MShape::Rounded => text + Vec2::new(26.0, 16.0),
        MShape::Circle => Vec2::splat(text.x.max(text.y) + 26.0),
        MShape::Bang => text + Vec2::new(46.0, 38.0),
        MShape::Cloud => text + Vec2::new(40.0, 28.0),
        MShape::Hexagon => text + Vec2::new(44.0, 16.0),
    }
}

/// A spiky outline (bang) or a scalloped one (cloud) around a box.
fn outline(rect: Rect, shape: MShape) -> Vec<Pos2> {
    let c = rect.center();
    let (rx, ry) = (rect.width() / 2.0, rect.height() / 2.0);
    let n = if shape == MShape::Bang { 28 } else { 72 };
    (0..n)
        .map(|i| {
            let a = std::f32::consts::TAU * i as f32 / n as f32;
            let k = match shape {
                MShape::Bang => {
                    if i % 2 == 0 {
                        1.0
                    } else {
                        0.8
                    }
                }
                _ => 0.9 + 0.1 * (a * 6.0).sin().abs(),
            };
            pos2(c.x + rx * k * a.cos(), c.y + ry * k * a.sin())
        })
        .collect()
}

pub(crate) fn layout(m: &Mindmap, measure: &dyn Fn(&str) -> Vec2) -> Placed {
    const MARGIN: f32 = 16.0;
    let mut placed = Placed::default();
    let n = m.nodes.len();
    if n == 0 {
        placed.size = Vec2::new(100.0, 40.0);
        return placed;
    }
    let sizes: Vec<Vec2> = m
        .nodes
        .iter()
        .enumerate()
        .map(|(i, nd)| {
            let mut t = if i == 0 {
                measure(&super::label::bold(&nd.label)) * 1.15
            } else {
                measure(&nd.label)
            };
            // mm-polish: room for the icon beside the text.
            if nd.icon.is_some() {
                let em = super::FONT * if i == 0 { 1.15 } else { 1.0 };
                t.x += em * 1.6 + if nd.label.is_empty() { 0.0 } else { 4.0 };
                t.y = t.y.max(em * 1.4);
            }
            let shape = if i == 0 && nd.shape == MShape::Plain {
                MShape::Rounded
            } else {
                nd.shape
            };
            node_size(shape, t)
        })
        .collect();
    let mut children: Vec<Vec<usize>> = vec![Vec::new(); n];
    for (i, nd) in m.nodes.iter().enumerate() {
        if let Some(p) = nd.parent {
            children[p].push(i);
        }
    }
    let gap = |depth: usize| if depth <= 1 { 18.0 } else { 10.0 };
    // Subtree heights, children before parents (they come later in order).
    let mut height = vec![0f32; n];
    for v in (0..n).rev() {
        let kids = &children[v];
        let stacked: f32 = kids.iter().map(|&c| height[c]).sum::<f32>()
            + gap(m.nodes[v].depth + 1) * kids.len().saturating_sub(1) as f32;
        height[v] = sizes[v].y.max(stacked);
    }
    let mut leaves = vec![0usize; n];
    for v in (0..n).rev() {
        leaves[v] = if children[v].is_empty() {
            1
        } else {
            children[v].iter().map(|&c| leaves[c]).sum()
        };
    }
    // Branches: right or left of the root, by weight.
    let (mut right, mut left) = (Vec::new(), Vec::new());
    let (mut wr, mut wl) = (0usize, 0usize);
    for &c in &children[0] {
        if wr <= wl {
            right.push(c);
            wr += leaves[c];
        } else {
            left.push(c);
            wl += leaves[c];
        }
    }
    let mut center = vec![Pos2::ZERO; n];
    let mut side = vec![1.0f32; n];
    let mut branch = vec![0usize; n];
    let hgap = |depth: usize| if depth <= 1 { 64.0 } else { 40.0 };
    // Place a stack of siblings beside `edge`, centred on `mid`.
    let mut stack: Vec<(Vec<usize>, f32, f32, f32)> = Vec::new();
    let root_half = sizes[0].x / 2.0;
    stack.push((right.clone(), root_half, 0.0, 1.0));
    stack.push((left.clone(), -root_half, 0.0, -1.0));
    for (i, &c) in children[0].iter().enumerate() {
        branch[c] = i;
    }
    while let Some((kids, edge, mid, dir)) = stack.pop() {
        if kids.is_empty() {
            continue;
        }
        let depth = m.nodes[kids[0]].depth;
        let total: f32 =
            kids.iter().map(|&c| height[c]).sum::<f32>() + gap(depth) * (kids.len() - 1) as f32;
        let mut y = mid - total / 2.0;
        for &c in &kids {
            let cy = y + height[c] / 2.0;
            let cx = edge + dir * (hgap(depth) + sizes[c].x / 2.0);
            center[c] = pos2(cx, cy);
            side[c] = dir;
            for &g in &children[c] {
                branch[g] = branch[c];
            }
            stack.push((children[c].clone(), cx + dir * sizes[c].x / 2.0, cy, dir));
            y += height[c] + gap(depth);
        }
    }
    let rects: Vec<Rect> = (0..n)
        .map(|v| Rect::from_center_size(center[v], sizes[v]))
        .collect();
    let mut bounds = rects.iter().fold(Rect::NOTHING, |a, r| a.union(*r));
    if !bounds.is_positive() {
        bounds = Rect::from_min_size(Pos2::ZERO, Vec2::splat(10.0));
    }
    let shift = Vec2::new(MARGIN - bounds.left(), MARGIN - bounds.top());
    let rects: Vec<Rect> = rects.iter().map(|r| r.translate(shift)).collect();
    // Edges, from the parent's outer side to the child's inner side.
    let port = |v: usize, outward: f32| -> Pos2 {
        let r = rects[v];
        let x = if outward > 0.0 { r.right() } else { r.left() };
        match m.nodes[v].shape {
            MShape::Plain if v != 0 => pos2(x, r.bottom()),
            _ => pos2(x, r.center().y),
        }
    };
    for v in 1..n {
        let Some(p) = m.nodes[v].parent else { continue };
        let dir = side[v];
        let a = port(p, dir);
        let b = port(v, -dir);
        let dx = (b.x - a.x) * 0.5;
        let mut pts = vec![a];
        for i in 1..=16 {
            let t = i as f32 / 16.0;
            let u = 1.0 - t;
            let c1 = a + Vec2::new(dx, 0.0);
            let c2 = b - Vec2::new(dx, 0.0);
            let q = a.to_vec2() * (u * u * u)
                + c1.to_vec2() * (3.0 * u * u * t)
                + c2.to_vec2() * (3.0 * u * t * t)
                + b.to_vec2() * (t * t * t);
            pts.push(q.to_pos2());
        }
        let mut line = PlacedLine::new(pts).color(Tone::Series((branch[v] % 8) as u8));
        if m.nodes[v].depth == 1 {
            line = line.thick();
        }
        placed.lines.push(line);
    }
    for v in 0..n {
        let r = rects[v];
        let nd = &m.nodes[v];
        let tone = (branch[v] % 8) as u8;
        let (mut fill, mut stroke, mut ink) = if v == 0 {
            (Tone::Accent, Tone::Accent, Tone::OnSeries)
        } else {
            (Tone::Soft(tone), Tone::Series(tone), Tone::Ink)
        };
        // mm-polish: colours from a class.
        if let (Some(p), t) = super::author_paint(nd.colors) {
            fill = p.fill.unwrap_or(fill);
            stroke = p.stroke.unwrap_or(stroke);
            ink = t.unwrap_or(ink);
        }
        let shape = if v == 0 && nd.shape == MShape::Plain {
            MShape::Rounded
        } else {
            nd.shape
        };
        let paint = Paint {
            fill: Some(fill),
            stroke: Some(stroke),
        };
        let none = Paint {
            fill: None,
            stroke: None,
        };
        match shape {
            MShape::Plain => {
                placed
                    .boxes
                    .push(PlacedBox::new(r, BoxKind::Node(Shape::Rect)).paint(none));
                placed.shapes.push(
                    PlacedShape::new(ShapeKind::Polyline(vec![r.left_bottom(), r.right_bottom()]))
                        .stroke(stroke, 2.2),
                );
            }
            MShape::Square => placed
                .boxes
                .push(PlacedBox::new(r, BoxKind::Node(Shape::Rect)).paint(paint)),
            MShape::Rounded => placed
                .boxes
                .push(PlacedBox::new(r, BoxKind::Node(Shape::Round)).paint(paint)),
            MShape::Circle => placed
                .boxes
                .push(PlacedBox::new(r, BoxKind::Node(Shape::Circle)).paint(paint)),
            MShape::Hexagon => placed
                .boxes
                .push(PlacedBox::new(r, BoxKind::Node(Shape::Hexagon)).paint(paint)),
            MShape::Bang | MShape::Cloud => {
                placed
                    .boxes
                    .push(PlacedBox::new(r, BoxKind::Node(Shape::Round)).paint(none));
                placed.shapes.push(
                    PlacedShape::new(ShapeKind::Polygon(outline(r, shape)))
                        .fill(fill)
                        .stroke(stroke, 1.3),
                );
            }
        }
        let mut at = r.center();
        // mm-polish: the icon, before the text.
        if let Some(icon) = &nd.icon {
            let em = super::FONT * if v == 0 { 1.15 } else { 1.0 };
            let text_w = if nd.label.is_empty() {
                0.0
            } else {
                measure(&nd.label).x * if v == 0 { 1.15 } else { 1.0 } + 4.0
            };
            let total = em * 1.6 + text_w;
            let icon_c = pos2(r.center().x - total / 2.0 + em * 0.8, r.center().y);
            for part in
                super::icons::glyph(icon, Rect::from_center_size(icon_c, Vec2::splat(em * 1.3)))
            {
                let sh = PlacedShape::new(part.kind);
                placed.shapes.push(if part.fill {
                    sh.fill(ink)
                } else {
                    sh.stroke(ink, part.width)
                });
            }
            at.x = r.center().x - total / 2.0 + em * 1.6 + text_w / 2.0;
        }
        let mut t = PlacedText::new(nd.label.clone(), at).color(ink);
        if v == 0 {
            t = t.size(1.15).strong();
        }
        placed.texts.push(t);
    }
    let size = bounds.size() + Vec2::splat(2.0 * MARGIN);
    placed.size = size;
    placed
}
