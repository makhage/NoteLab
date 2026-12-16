//! Entity relationship diagrams and requirement diagrams (mermaid slice).
//!
//! ER: entities with attribute rows (type, name, `PK`/`FK`/`UK`, comment)
//! and relationships with crow's-foot cardinalities (`||--o{` and the
//! rest), identifying (`--`) or not (`..`), with labels. Requirement
//! diagrams: requirements of each kind and elements with their fields, and
//! the seven relationship kinds. Both are laid out in layers with
//! orthogonal edges.
use super::class::{end_dir, split_label, trim_end};
use super::egui::{pos2, Pos2};
use super::layered::{self, End, GEdge, GNode, Graph};
use super::{
    clean_label, fail, quote, Align, BoxKind, Dir, Paint, ParseError, Placed, PlacedBox,
    PlacedLine, PlacedShape, PlacedText, Shape, ShapeKind, Tone, Vec2, MAX_EDGES, MAX_NODES,
};
use std::collections::HashMap;

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Attribute {
    pub kind: String,
    pub name: String,
    pub keys: Vec<String>,
    pub comment: String,
}
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Entity {
    pub id: String,
    pub label: String,
    pub attributes: Vec<Attribute>,
    /// mm-polish: `classDef`/`class`/`:::`/`style` colours, and the
    /// subgraph it sits in.
    pub colors: super::Colors,
    pub classes: Vec<String>,
    pub group: Option<usize>,
}
/// mm-polish: an ER subgraph (`subgraph id [Title]` … `end`).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ErGroup {
    pub id: String,
    pub title: String,
    pub parent: Option<usize>,
    pub dir: Option<Dir>,
}
/// How many at one end of a relationship.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Card {
    ZeroOrOne,
    ExactlyOne,
    ZeroOrMore,
    OneOrMore,
}
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Relation {
    pub from: usize,
    pub to: usize,
    pub from_card: Card,
    pub to_card: Card,
    pub identifying: bool,
    pub label: String,
}
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Er {
    pub dir: Dir,
    pub entities: Vec<Entity>,
    pub relations: Vec<Relation>,
    /// mm-polish: subgraphs.
    pub groups: Vec<ErGroup>,
}

/// mm-polish: a cardinality written in words (`only one`, `zero or more`,
/// `1+`, `many(0)` …), from either side.
fn word_card(words: &str) -> Option<Card> {
    let w = words
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_ascii_lowercase();
    Some(match w.as_str() {
        "one or zero" | "zero or one" => Card::ZeroOrOne,
        "only one" | "1" | "exactly one" => Card::ExactlyOne,
        "one or more" | "one or many" | "many(1)" | "1+" => Card::OneOrMore,
        "zero or more" | "zero or many" | "many(0)" | "0+" => Card::ZeroOrMore,
        s => return left_card(s).or_else(|| right_card(s)),
    })
}

/// Words of a line, keeping quoted names (and `name["Label"]`) whole.
fn words(text: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let (mut start, mut quote, mut depth) = (None, false, 0i32);
    for (i, c) in text.char_indices() {
        match c {
            '"' => quote = !quote,
            '[' if !quote => depth += 1,
            ']' if !quote => depth -= 1,
            _ => {}
        }
        if c.is_whitespace() && !quote && depth <= 0 {
            if let Some(s0) = start.take() {
                out.push(&text[s0..i]);
            }
        } else if start.is_none() {
            start = Some(i);
        }
        if out.len() > 64 {
            break;
        }
    }
    if let Some(s0) = start {
        out.push(&text[s0..]);
    }
    out
}

/// mm-polish: `A only one to zero or more B` (and `optionally to`, or `--`
/// and `..` between word cardinalities): (left name, right name, left
/// card, right card, identifying).
fn word_relation(head: &str) -> Option<(String, String, Card, Card, bool)> {
    let w = words(head);
    if w.len() < 4 {
        return None;
    }
    let rel = (1..w.len() - 1).find(|&i| matches!(w[i], "--" | ".." | "to"))?;
    let (identifying, left_end) = match w[rel] {
        "to" if rel >= 2 && w[rel - 1] == "optionally" => (false, rel - 1),
        "to" => (true, rel),
        "--" => (true, rel),
        _ => (false, rel),
    };
    if left_end < 2 || rel + 2 >= w.len() {
        return None;
    }
    let a = word_card(&w[1..left_end].join(" "))?;
    let z = word_card(&w[rel + 1..w.len() - 1].join(" "))?;
    Some((
        w[0].to_owned(),
        w[w.len() - 1].to_owned(),
        a,
        z,
        identifying,
    ))
}

/// `NAME:::class` as the name and its classes.
fn with_classes(raw: &str) -> (&str, Vec<String>) {
    match raw.trim().split_once(":::") {
        Some((n, c)) => (
            n,
            c.split(',')
                .map(|x| x.trim().to_owned())
                .filter(|x| !x.is_empty())
                .take(8)
                .collect(),
        ),
        None => (raw, Vec::new()),
    }
}

fn left_card(s: &str) -> Option<Card> {
    Some(match s {
        "|o" => Card::ZeroOrOne,
        "||" => Card::ExactlyOne,
        "}o" => Card::ZeroOrMore,
        "}|" => Card::OneOrMore,
        _ => return None,
    })
}
fn right_card(s: &str) -> Option<Card> {
    Some(match s {
        "o|" => Card::ZeroOrOne,
        "||" => Card::ExactlyOne,
        "o{" => Card::ZeroOrMore,
        "|{" => Card::OneOrMore,
        _ => return None,
    })
}

/// `||--o{` in a line: (start, end, left, right, identifying).
fn er_operator(head: &str) -> Option<(usize, usize, Card, Card, bool)> {
    let b = head.as_bytes();
    let mut quote = false;
    for i in 0..b.len() {
        if b[i] == b'"' {
            quote = !quote;
        }
        if quote || i < 2 || i + 4 > b.len() {
            continue;
        }
        // Inside a multi-byte character (an accented name): not here.
        let Some(line) = head.get(i..i + 2) else {
            continue;
        };
        if line != "--" && line != ".." {
            continue;
        }
        let (Some(l), Some(r)) = (head.get(i - 2..i), head.get(i + 2..i + 4)) else {
            continue;
        };
        if let (Some(a), Some(z)) = (left_card(l), right_card(r)) {
            return Some((i - 2, i + 4, a, z, line == "--"));
        }
    }
    None
}

/// An entity name: `NAME`, `"Name with spaces"`, `id["Label"]`, `id[Label]`.
fn entity_name(raw: &str) -> Option<(String, Option<String>)> {
    let t = raw.trim();
    if t.is_empty() {
        return None;
    }
    if let Some(q) = t.strip_prefix('"') {
        let inner = q.strip_suffix('"')?;
        // mm-polish: Markdown and entity codes in quoted names.
        let shown = clean_label(t);
        return Some((inner.to_owned(), (shown != inner).then_some(shown)));
    }
    if let Some(i) = t.find('[') {
        if t.ends_with(']') {
            let id = t[..i].trim();
            return (!id.is_empty() && !id.contains(char::is_whitespace))
                .then(|| (id.to_owned(), Some(clean_label(&t[i + 1..t.len() - 1]))));
        }
    }
    (!t.contains(char::is_whitespace) && !t.contains(['{', '}', ':'])).then(|| (t.to_owned(), None))
}

fn attribute(line: &str) -> Option<Attribute> {
    let t = line.trim();
    let (main, comment) = match t.find('"') {
        Some(i) => (&t[..i], clean_label(&t[i..])),
        None => (t, String::new()),
    };
    let mut words = main.split_whitespace();
    let kind = words.next()?.to_owned();
    let name = words.next()?.to_owned();
    let keys: Vec<String> = words
        .flat_map(|w| w.split(','))
        .map(|k| k.trim().to_ascii_uppercase())
        .filter(|k| matches!(k.as_str(), "PK" | "FK" | "UK"))
        .collect();
    Some(Attribute {
        kind: kind.chars().take(60).collect(),
        name: name.chars().take(60).collect(),
        keys,
        comment: comment.chars().take(80).collect(),
    })
}

pub(crate) fn parse(lines: &[(usize, &str)]) -> Result<Er, ParseError> {
    let mut er = Er {
        dir: Dir::Down,
        entities: Vec::new(),
        relations: Vec::new(),
        groups: Vec::new(),
    };
    let mut ids: HashMap<String, usize> = HashMap::new();
    // mm-polish: open subgraphs, classes and styles.
    let mut stack: Vec<usize> = Vec::new();
    let mut class_defs: HashMap<String, super::Colors> = HashMap::new();
    let mut class_of: Vec<(String, String)> = Vec::new();
    let mut styles: Vec<(String, super::Colors)> = Vec::new();
    let mut entity =
        |er: &mut Er, id: &str, label: Option<String>, group: Option<usize>| -> Option<usize> {
            if let Some(&i) = ids.get(id) {
                if let Some(l) = label {
                    er.entities[i].label = l;
                }
                if group.is_some() && er.entities[i].group.is_none() {
                    er.entities[i].group = group;
                }
                return Some(i);
            }
            if er.entities.len() >= MAX_NODES {
                return None;
            }
            er.entities.push(Entity {
                id: id.to_owned(),
                label: label.unwrap_or_else(|| id.to_owned()),
                attributes: Vec::new(),
                colors: super::Colors::default(),
                classes: Vec::new(),
                group,
            });
            ids.insert(id.to_owned(), er.entities.len() - 1);
            Some(er.entities.len() - 1)
        };
    let mut body: Option<(usize, usize)> = None;
    for &(no, line) in lines {
        let st = line.trim();
        if st.is_empty() || st.starts_with("%%") {
            continue;
        }
        if let Some((i, _)) = body {
            if st == "}" {
                body = None;
                continue;
            }
            let Some(a) = attribute(st.trim_end_matches('}')) else {
                return fail(
                    no,
                    "an attribute is written `type name`, then keys and a \"comment\"",
                );
            };
            if er.entities[i].attributes.len() < 100 {
                er.entities[i].attributes.push(a);
            }
            if st.ends_with('}') {
                body = None;
            }
            continue;
        }
        let word = st.split_whitespace().next().unwrap_or("");
        let after = st[word.len()..].trim();
        let group = stack.last().copied();
        let dir_of = |t: &str| match t {
            "LR" => Some(Dir::Right),
            "RL" => Some(Dir::Left),
            "BT" => Some(Dir::Up),
            "TB" | "TD" => Some(Dir::Down),
            _ => None,
        };
        match word {
            "direction" => {
                match stack.last() {
                    Some(&g) => er.groups[g].dir = dir_of(after),
                    None => er.dir = dir_of(after).unwrap_or(Dir::Down),
                }
                continue;
            }
            // mm-polish: subgraphs, classes and styles.
            "subgraph" => {
                let (id, title) = if after.starts_with('"') {
                    let t = clean_label(after);
                    (after.trim_matches('"').to_owned(), t)
                } else if let Some(i) = after.find('[') {
                    let id = after[..i].trim().to_owned();
                    let t = clean_label(after[i + 1..].trim_end().trim_end_matches(']'));
                    (if id.is_empty() { t.clone() } else { id }, t)
                } else {
                    (after.to_owned(), clean_label(after))
                };
                if er.groups.len() < 64 && stack.len() < super::MAX_DEPTH {
                    er.groups.push(ErGroup {
                        id,
                        title,
                        parent: stack.last().copied(),
                        dir: None,
                    });
                    stack.push(er.groups.len() - 1);
                } else {
                    return fail(no, "too many or too deeply nested subgraphs");
                }
                continue;
            }
            "end" if !stack.is_empty() => {
                stack.pop();
                continue;
            }
            "classDef" => {
                let (names, style) = after.split_once(char::is_whitespace).unwrap_or((after, ""));
                let colors = super::parse_colors(style);
                for n in names.split(',') {
                    if class_defs.len() < 256 {
                        class_defs.insert(n.trim().to_owned(), colors);
                    }
                }
                continue;
            }
            "class" => {
                if let Some((list, names)) = after.rsplit_once(char::is_whitespace) {
                    for id in list.split(',') {
                        for n in names.split(',') {
                            if class_of.len() < 4 * MAX_NODES {
                                class_of.push((id.trim().to_owned(), n.trim().to_owned()));
                            }
                        }
                    }
                }
                continue;
            }
            "style" => {
                if let Some((list, style)) = after.split_once(char::is_whitespace) {
                    for id in list.split(',') {
                        if styles.len() < 4 * MAX_NODES {
                            styles.push((id.trim().to_owned(), super::parse_colors(style)));
                        }
                    }
                }
                continue;
            }
            "accTitle" | "accDescr" | "title" | "click" => continue,
            _ => {}
        }
        let (head, label) = split_label(st);
        // mm-polish: `A:::hot ||--o{ B:::cold` classes on either side.
        let mut operator = er_operator(head).map(|(start, end, a, z, id)| {
            (head[..start].to_owned(), head[end..].to_owned(), a, z, id)
        });
        if operator.is_none() {
            operator = word_relation(head);
        }
        if let Some((left, right, a, z, identifying)) = operator {
            let (left, lc) = with_classes(&left);
            let (right, rc) = with_classes(&right);
            let (Some((from, fl)), Some((to, tl))) = (entity_name(left), entity_name(right)) else {
                return fail(no, "a relationship needs an entity on both sides");
            };
            let (Some(f), Some(t)) = (
                entity(&mut er, &from, fl, group),
                entity(&mut er, &to, tl, group),
            ) else {
                continue;
            };
            for (e, cs) in [(f, lc), (t, rc)] {
                for c in cs {
                    if er.entities[e].classes.len() < 8 {
                        er.entities[e].classes.push(c);
                    }
                }
            }
            if er.relations.len() < MAX_EDGES {
                er.relations.push(Relation {
                    from: f,
                    to: t,
                    from_card: a,
                    to_card: z,
                    identifying,
                    label: label.map(clean_label).unwrap_or_default(),
                });
            }
            continue;
        }
        if label.is_some() && (head.contains("--") || head.contains("..") || head.contains(" to "))
        {
            return fail(
                no,
                format!("`{}` has no cardinalities like `||--o{{`", quote(head)),
            );
        }
        // `ENTITY {`, `ENTITY { }`, or the entity alone.
        let (decl, opens) = match st.find('{') {
            Some(i) => (&st[..i], true),
            None => (st, false),
        };
        let (decl, classes) = with_classes(decl);
        let Some((id, label)) = entity_name(decl) else {
            return fail(
                no,
                format!("`{}` is not an entity or a relationship", quote(st)),
            );
        };
        let Some(i) = entity(&mut er, &id, label, group) else {
            continue;
        };
        for c in classes {
            if er.entities[i].classes.len() < 8 {
                er.entities[i].classes.push(c);
            }
        }
        if opens && !st.ends_with('}') {
            body = Some((i, no));
        } else if opens {
            let inner = st[st.find('{').unwrap_or(0) + 1..st.len() - 1].trim();
            if let Some(a) = (!inner.is_empty()).then(|| attribute(inner)).flatten() {
                er.entities[i].attributes.push(a);
            }
        }
    }
    if let Some((i, no)) = body {
        return fail(
            no,
            format!(
                "the attributes of `{}` are never closed with `}}`",
                er.entities[i].id
            ),
        );
    }
    // mm-polish: colours from `classDef default`, classes, then `style`.
    for (id, name) in class_of {
        if let Some(&i) = ids.get(&id) {
            if er.entities[i].classes.len() < 8 {
                er.entities[i].classes.push(name);
            }
        }
    }
    // fin-polish: `themeCSS` classes stand in for missing `classDef`s.
    for (name, style) in super::css_classes() {
        class_defs
            .entry(name)
            .or_insert_with(|| super::parse_colors(&style));
    }
    let default = class_defs.get("default").copied().unwrap_or_default();
    for e in &mut er.entities {
        let mut c = default;
        for name in &e.classes {
            if let Some(d) = class_defs.get(name) {
                c = c.over(*d);
            }
        }
        e.colors = c;
    }
    for (id, c) in styles {
        if let Some(&i) = ids.get(&id) {
            er.entities[i].colors = er.entities[i].colors.over(c);
        }
    }
    Ok(er)
}

// ---------------------------------------------------------------- ER layout

/// A crow's-foot mark at a line's end; returns how far back the line's
/// plain part should stop (never: the foot spreads at the border).
fn crow(points: &[Pos2], card: Card, out: &mut Vec<PlacedShape>) {
    let Some((tip, d)) = end_dir(points, 12.0) else {
        return;
    };
    let n = Vec2::new(-d.y, d.x);
    let bar = |at: f32, out: &mut Vec<PlacedShape>| {
        let c = tip - d * at;
        out.push(
            PlacedShape::new(ShapeKind::Polyline(vec![c + n * 6.5, c - n * 6.5]))
                .stroke(Tone::Line, 1.3),
        );
    };
    let ring = |at: f32, out: &mut Vec<PlacedShape>| {
        out.push(
            PlacedShape::new(ShapeKind::Ellipse {
                center: tip - d * at,
                radius: Vec2::splat(4.5),
            })
            .fill(Tone::Paper)
            .stroke(Tone::Line, 1.3),
        );
    };
    let foot = |out: &mut Vec<PlacedShape>| {
        let root = tip - d * 13.0;
        for k in [-1.0, 0.0, 1.0] {
            out.push(
                PlacedShape::new(ShapeKind::Polyline(vec![root, tip + n * (7.0 * k)]))
                    .stroke(Tone::Line, 1.3),
            );
        }
    };
    match card {
        Card::ExactlyOne => {
            bar(7.0, out);
            bar(12.0, out);
        }
        Card::ZeroOrOne => {
            bar(7.0, out);
            ring(17.0, out);
        }
        Card::OneOrMore => {
            foot(out);
            bar(17.0, out);
        }
        Card::ZeroOrMore => {
            foot(out);
            ring(20.0, out);
        }
    }
}

pub(crate) fn layout(er: &Er, measure: &dyn Fn(&str) -> Vec2) -> Placed {
    // Columns of each entity's attribute table.
    struct Table {
        size: Vec2,
        header: f32,
        cols: [f32; 4],
        row: f32,
    }
    let tables: Vec<Table> = er
        .entities
        .iter()
        .map(|e| {
            let name = measure(&super::label::bold(&e.label));
            let row = measure("Ag").y + 8.0;
            let mut cols = [0f32; 4];
            for a in &e.attributes {
                cols[0] = cols[0].max(measure(&a.kind).x * 0.92);
                cols[1] = cols[1].max(measure(&a.name).x);
                cols[2] = cols[2].max(measure(&a.keys.join(", ")).x * 0.85);
                cols[3] = cols[3].max(measure(&a.comment).x * 0.85);
            }
            let used: f32 = cols.iter().filter(|w| **w > 0.0).map(|w| w + 16.0).sum();
            let header = if e.attributes.is_empty() {
                (name.y + 22.0).max(40.0)
            } else {
                name.y + 14.0
            };
            // fin-polish: `er.entityPadding`, `minEntityWidth`,
            // `minEntityHeight`.
            let pad = super::setting(&["er.entityPadding"], 0.0, 80.0).map_or(32.0, |v| v * 2.13);
            let min_w =
                super::setting(&["er.minEntityWidth"], 20.0, 800.0).map_or(110.0, |v| v * 1.1);
            let w = used.max(name.x + pad).max(min_w);
            let h = (header + e.attributes.len() as f32 * row).max(
                super::setting(&["er.minEntityHeight"], 10.0, 800.0).map_or(0.0, |v| v * 0.55),
            );
            Table {
                size: Vec2::new(w, h),
                header,
                cols,
                row,
            }
        })
        .collect();
    let graph = Graph {
        dir: er.dir,
        nodes: tables
            .iter()
            .zip(&er.entities)
            .map(|(t, e)| GNode {
                size: t.size,
                cluster: e.group,
                shape: Shape::Rect,
                beside: None,
            })
            .collect(),
        clusters: er
            .groups
            .iter()
            .map(|g| layered::GCluster {
                parent: g.parent,
                title: if g.title.trim().is_empty() {
                    Vec2::ZERO
                } else {
                    measure(&super::label::bold(&g.title))
                },
                dir: g.dir,
            })
            .collect(),
        edges: er
            .relations
            .iter()
            .map(|r| GEdge {
                from: End::Node(r.from),
                to: End::Node(r.to),
                label: (!r.label.is_empty()).then(|| measure(&r.label)),
            })
            .collect(),
        node_gap: super::setting(&["er.nodeSpacing"], 0.0, 400.0).map_or(48.0, |v| v * 0.96),
        rank_gap: super::setting(&["er.rankSpacing"], 0.0, 400.0).map_or(64.0, |v| v * 1.28),
    };
    // fin-polish: `er.layoutDirection` when the chart sets none.
    let mut graph = graph;
    if er.dir == Dir::Down {
        graph.dir = match super::setting_text(&["er.layoutDirection"])
            .as_deref()
            .map(str::trim)
        {
            Some("LR") => Dir::Right,
            Some("RL") => Dir::Left,
            Some("BT") => Dir::Up,
            _ => Dir::Down,
        };
    }
    let laid = layered::layout(&graph, layered::Style::Orthogonal);
    let mut placed = Placed::default();
    // mm-polish: subgraphs behind everything, outermost first.
    for (g, group) in er.groups.iter().enumerate() {
        if let Some(r) = laid.clusters[g] {
            placed.boxes.push(PlacedBox::new(r, BoxKind::Group));
            if !group.title.trim().is_empty() {
                let s = measure(&group.title);
                let lines: Vec<&[Pos2]> = laid.lines.iter().map(|l| &l[..]).collect();
                let (at, crossed) = super::title_spot(r, s, &lines, false);
                let mut t = PlacedText::new(group.title.clone(), at).strong();
                t.ground = crossed;
                placed.texts.push(t);
            }
        }
    }
    for (i, r) in er.relations.iter().enumerate() {
        let pts = &laid.lines[i];
        if pts.len() < 2 {
            continue;
        }
        crow(pts, r.to_card, &mut placed.shapes);
        let back: Vec<Pos2> = pts.iter().rev().copied().collect();
        crow(&back, r.from_card, &mut placed.shapes);
        let mut line = PlacedLine::new(pts.clone());
        line.dashed = !r.identifying;
        placed.lines.push(line);
        if let (false, Some(at)) = (r.label.is_empty(), laid.labels[i]) {
            placed
                .texts
                .push(PlacedText::new(r.label.clone(), at).ground());
        }
    }
    for (i, e) in er.entities.iter().enumerate() {
        let rect = laid.nodes[i];
        let t = &tables[i];
        // mm-polish: author colours: the fill is the header's, the stroke
        // the outline's.
        let (paint, ink) = super::author_paint(e.colors);
        let mut b = PlacedBox::new(rect, BoxKind::Node(Shape::Rect));
        if let Some(p) = paint {
            b.paint = Some(Paint {
                fill: Some(Tone::Node),
                stroke: p.stroke,
            });
        }
        placed.boxes.push(b);
        // The header band, then the name.
        let head =
            super::egui::Rect::from_min_max(rect.min, pos2(rect.right(), rect.top() + t.header));
        let head_fill = e
            .colors
            .fill
            .map_or(Tone::Soft(0), |[r, g, bb]| Tone::Rgb(r, g, bb, 255));
        placed.shapes.push(
            PlacedShape::new(ShapeKind::Rect {
                rect: head.shrink(0.6),
                radius: 2.5,
            })
            .fill(head_fill),
        );
        placed.texts.push(
            PlacedText::new(e.label.clone(), head.center())
                .strong()
                .color(ink.unwrap_or(Tone::Ink)),
        );
        if !e.attributes.is_empty() {
            placed.lines.push(
                PlacedLine::new(vec![
                    pos2(rect.left(), head.bottom()),
                    pos2(rect.right(), head.bottom()),
                ])
                .quiet()
                .color(Tone::Accent),
            );
        }
        for (k, a) in e.attributes.iter().enumerate() {
            let cy = head.bottom() + t.row * (k as f32 + 0.5);
            // fin-polish: `attributeBackgroundColorOdd` and `…Even`.
            let stripe = if k % 2 == 1 {
                Some(super::var_tone("attributeBackgroundColorEven").unwrap_or(Tone::Group))
            } else {
                super::var_tone("attributeBackgroundColorOdd")
            };
            if let Some(fill) = stripe {
                placed.shapes.push(
                    PlacedShape::new(ShapeKind::Rect {
                        rect: super::egui::Rect::from_min_max(
                            pos2(rect.left() + 0.6, cy - t.row / 2.0),
                            pos2(rect.right() - 0.6, cy + t.row / 2.0),
                        ),
                        radius: 0.0,
                    })
                    .fill(fill),
                );
            }
            let mut x = rect.left() + 8.0;
            let cells: [(&str, f32, Tone, bool); 4] = [
                (&a.kind, 0.92, Tone::Muted, false),
                (&a.name, 1.0, Tone::Ink, false),
                (&a.keys.join(", ") as &str, 0.85, Tone::Accent, true),
                (&a.comment, 0.85, Tone::Muted, false),
            ];
            for (c, (text, size, tone, strong)) in cells.iter().enumerate() {
                if t.cols[c] <= 0.0 {
                    continue;
                }
                if !text.is_empty() {
                    let s = measure(text) * *size;
                    let mut pt = PlacedText::new(text.to_string(), pos2(x + s.x / 2.0, cy))
                        .size(*size)
                        .color(*tone)
                        .align(Align::Left);
                    if *strong {
                        pt = pt.strong();
                    }
                    placed.texts.push(pt);
                }
                x += t.cols[c] + 16.0;
            }
        }
    }
    placed.size = laid.size;
    // fin2: `er.diagramPadding`.
    super::pad_drawing(&mut placed, &["er.diagramPadding"]);
    placed
}

// ---------------------------------------------------------------- requirements

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ReqBox {
    pub id: String,
    /// "Requirement", "Functional Requirement", …, or "Element".
    pub kind: String,
    pub fields: Vec<(String, String)>,
    /// mm-polish: colours from `classDef`/`class`/`:::`/`style`.
    pub colors: super::Colors,
    pub classes: Vec<String>,
}
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ReqRelation {
    pub from: usize,
    pub to: usize,
    pub kind: String,
}
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Requirement {
    pub dir: Dir,
    pub boxes: Vec<ReqBox>,
    pub relations: Vec<ReqRelation>,
}

const KINDS: [(&str, &str); 7] = [
    ("requirement", "Requirement"),
    ("functionalRequirement", "Functional Requirement"),
    ("interfaceRequirement", "Interface Requirement"),
    ("performanceRequirement", "Performance Requirement"),
    ("physicalRequirement", "Physical Requirement"),
    ("designConstraint", "Design Constraint"),
    ("element", "Element"),
];
const RELATIONS: [&str; 7] = [
    "contains",
    "copies",
    "derives",
    "satisfies",
    "verifies",
    "refines",
    "traces",
];

fn field_name(key: &str) -> Option<&'static str> {
    Some(match key.to_ascii_lowercase().as_str() {
        "id" => "Id",
        "text" => "Text",
        "risk" => "Risk",
        "verifymethod" => "Verification",
        "type" => "Type",
        "docref" => "Doc ref",
        _ => return None,
    })
}
fn titled(value: &str) -> String {
    let v = clean_label(value);
    let mut c = v.chars();
    match c.next() {
        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
        None => v,
    }
}

pub(crate) fn parse_requirements(lines: &[(usize, &str)]) -> Result<Requirement, ParseError> {
    let mut req = Requirement {
        dir: Dir::Down,
        boxes: Vec::new(),
        relations: Vec::new(),
    };
    let mut ids: HashMap<String, usize> = HashMap::new();
    let mut body: Option<(usize, usize)> = None;
    // mm-polish: styling.
    let mut defs: HashMap<String, super::Colors> = HashMap::new();
    let mut class_of: Vec<(String, String)> = Vec::new();
    let mut styles: Vec<(String, super::Colors)> = Vec::new();
    for &(no, line) in lines {
        let st = line.trim();
        if st.is_empty() || st.starts_with("%%") {
            continue;
        }
        if let Some((i, _)) = body {
            if st == "}" {
                body = None;
                continue;
            }
            let Some((key, value)) = st.split_once(':') else {
                return fail(no, "a field is written `name: value`");
            };
            let Some(name) = field_name(key.trim()) else {
                return fail(no, format!("`{}` is not a requirement field", quote(key)));
            };
            let value = match name {
                "Risk" | "Verification" => titled(value),
                _ => super::wrap(&clean_label(value), 36),
            };
            if req.boxes[i].fields.len() < 16 {
                req.boxes[i].fields.push((name.to_owned(), value));
            }
            continue;
        }
        let word = st.split_whitespace().next().unwrap_or("");
        if word == "direction" {
            req.dir = match st[word.len()..].trim() {
                "LR" => Dir::Right,
                "RL" => Dir::Left,
                "BT" => Dir::Up,
                _ => Dir::Down,
            };
            continue;
        }
        let after = st[word.len()..].trim();
        match word {
            "classDef" => {
                let (names, style) = after.split_once(char::is_whitespace).unwrap_or((after, ""));
                for n in names.split(',') {
                    if defs.len() < 256 {
                        defs.insert(n.trim().to_owned(), super::parse_colors(style));
                    }
                }
                continue;
            }
            "class" => {
                if let Some((list, names)) = after.rsplit_once(char::is_whitespace) {
                    for id in list.split(',') {
                        for n in names.split(',') {
                            if class_of.len() < 4 * MAX_NODES {
                                class_of.push((id.trim().to_owned(), n.trim().to_owned()));
                            }
                        }
                    }
                }
                continue;
            }
            "style" => {
                if let Some((list, style)) = after.split_once(char::is_whitespace) {
                    for id in list.split(',') {
                        if styles.len() < 4 * MAX_NODES {
                            styles.push((id.trim().to_owned(), super::parse_colors(style)));
                        }
                    }
                }
                continue;
            }
            "accTitle" | "accDescr" | "title" => continue,
            _ => {}
        }
        if let Some((_, kind)) = KINDS.iter().find(|(k, _)| *k == word) {
            let rest = st[word.len()..].trim();
            let Some(name) = rest.strip_suffix('{') else {
                return fail(no, format!("write `{word} name {{`"));
            };
            // mm-polish: `requirement name:::class {`.
            let (name, classes) = match name.trim().split_once(":::") {
                Some((n, c)) => (
                    n,
                    c.split(',').map(|x| x.trim().to_owned()).take(8).collect(),
                ),
                None => (name, Vec::new()),
            };
            for c in classes {
                class_of.push((clean_label(name), c));
            }
            let name = clean_label(name);
            if name.trim().is_empty() {
                return fail(no, format!("`{word}` needs a name"));
            }
            if req.boxes.len() >= MAX_NODES {
                continue;
            }
            let i = match ids.get(&name) {
                Some(&i) => {
                    req.boxes[i].kind = (*kind).to_owned();
                    i
                }
                None => {
                    req.boxes.push(ReqBox {
                        id: name.clone(),
                        kind: (*kind).to_owned(),
                        fields: Vec::new(),
                        colors: super::Colors::default(),
                        classes: Vec::new(),
                    });
                    ids.insert(name, req.boxes.len() - 1);
                    req.boxes.len() - 1
                }
            };
            body = Some((i, no));
            continue;
        }
        // `a - satisfies -> b` or `b <- satisfies - a`.
        let parsed = if let Some((left, right)) = st.split_once("->") {
            left.rsplit_once(" - ")
                .or_else(|| left.rsplit_once("- "))
                .map(|(a, k)| (a.trim(), k.trim(), right.trim()))
        } else if let Some((left, right)) = st.split_once("<-") {
            right
                .split_once(" - ")
                .or_else(|| right.split_once(" -"))
                .map(|(k, a)| (a.trim(), k.trim(), left.trim()))
        } else {
            None
        };
        let Some((from, kind, to)) = parsed else {
            return fail(
                no,
                format!(
                    "`{}` is not a requirement, an element or a relationship",
                    quote(st)
                ),
            );
        };
        if !RELATIONS.contains(&kind) {
            return fail(no, format!("`{kind}` is not a relationship kind"));
        }
        let mut get = |name: &str| -> Option<usize> {
            let name = clean_label(name);
            if let Some(&i) = ids.get(&name) {
                return Some(i);
            }
            if req.boxes.len() >= MAX_NODES || name.trim().is_empty() {
                return None;
            }
            req.boxes.push(ReqBox {
                id: name.clone(),
                kind: "Element".into(),
                fields: Vec::new(),
                colors: super::Colors::default(),
                classes: Vec::new(),
            });
            ids.insert(name, req.boxes.len() - 1);
            Some(req.boxes.len() - 1)
        };
        if let (Some(a), Some(b)) = (get(from), get(to)) {
            if req.relations.len() < MAX_EDGES {
                req.relations.push(ReqRelation {
                    from: a,
                    to: b,
                    kind: kind.to_owned(),
                });
            }
        }
    }
    if let Some((i, no)) = body {
        return fail(
            no,
            format!("`{}` is never closed with `}}`", req.boxes[i].id),
        );
    }
    for (id, name) in class_of {
        if let Some(&i) = ids.get(&id) {
            if req.boxes[i].classes.len() < 8 {
                req.boxes[i].classes.push(name);
            }
        }
    }
    for (name, style) in super::css_classes() {
        defs.entry(name)
            .or_insert_with(|| super::parse_colors(&style));
    }
    let default = defs.get("default").copied().unwrap_or_default();
    for b in &mut req.boxes {
        let mut c = default;
        for k in &b.classes {
            if let Some(d) = defs.get(k) {
                c = c.over(*d);
            }
        }
        b.colors = c;
    }
    for (id, c) in styles {
        if let Some(&i) = ids.get(&id) {
            req.boxes[i].colors = req.boxes[i].colors.over(c);
        }
    }
    Ok(req)
}

pub(crate) fn layout_requirements(req: &Requirement, measure: &dyn Fn(&str) -> Vec2) -> Placed {
    let sizes: Vec<(Vec2, f32)> = req
        .boxes
        .iter()
        .map(|b| {
            let kind = measure(&format!("«{}»", b.kind)) * 0.85;
            let name = measure(&b.id);
            let header = kind.y + name.y + 14.0;
            let mut w = kind.x.max(name.x);
            let mut h = header;
            for (k, v) in &b.fields {
                let s = measure(&format!("{k}: {v}"));
                w = w.max(s.x);
                h += s.y + 4.0;
            }
            if !b.fields.is_empty() {
                h += 10.0;
            }
            // fin2: `requirement.rect_padding`, `rect_min_width`,
            // `rect_min_height`.
            let pad =
                super::setting(&["requirement.rect_padding"], 0.0, 80.0).map_or(26.0, |v| v * 2.6);
            let min_w = super::setting(&["requirement.rect_min_width"], 20.0, 1200.0)
                .map_or(140.0, |v| v * 0.7);
            let min_h = super::setting(&["requirement.rect_min_height"], 20.0, 1200.0)
                .map_or(0.0, |v| v * 0.5);
            (
                Vec2::new((w + pad).max(min_w), (h + 4.0).max(min_h)),
                header,
            )
        })
        .collect();
    let graph = Graph {
        dir: req.dir,
        nodes: sizes
            .iter()
            .map(|(s, _)| GNode {
                size: *s,
                cluster: None,
                shape: Shape::Rect,
                beside: None,
            })
            .collect(),
        clusters: Vec::new(),
        edges: req
            .relations
            .iter()
            .map(|r| GEdge {
                from: End::Node(r.from),
                to: End::Node(r.to),
                label: Some(measure(&format!("«{}»", r.kind))),
            })
            .collect(),
        node_gap: 44.0,
        rank_gap: 60.0,
    };
    let laid = layered::layout(&graph, layered::Style::Orthogonal);
    let mut placed = Placed::default();
    for (i, r) in req.relations.iter().enumerate() {
        let mut pts = laid.lines[i].clone();
        if pts.len() < 2 {
            continue;
        }
        let mut line;
        if r.kind == "contains" {
            // A circled plus at the container's end.
            let back: Vec<Pos2> = pts.iter().rev().copied().collect();
            if let Some((tip, d)) = end_dir(&back, 10.0) {
                let c = tip - d * 7.0;
                let n = Vec2::new(-d.y, d.x);
                placed.shapes.push(
                    PlacedShape::new(ShapeKind::Ellipse {
                        center: c,
                        radius: Vec2::splat(7.0),
                    })
                    .fill(Tone::Paper)
                    .stroke(Tone::Line, 1.3),
                );
                for v in [d, n] {
                    placed.shapes.push(
                        PlacedShape::new(ShapeKind::Polyline(vec![c - v * 4.5, c + v * 4.5]))
                            .stroke(Tone::Line, 1.3),
                    );
                }
                let mut rev = back;
                trim_end(&mut rev, 14.0);
                rev.reverse();
                pts = rev;
            }
            line = PlacedLine::new(pts);
        } else {
            line = PlacedLine::new(pts).arrow();
            line.dashed = true;
        }
        if r.kind == "contains" {
            line.dashed = false;
        }
        // fin-polish: `relationColor`, `relationLabelColor`.
        line.color = super::var_tone("relationColor");
        placed.lines.push(line);
        if let Some(at) = laid.labels[i] {
            placed.texts.push(
                PlacedText::new(format!("«{}»", r.kind), at)
                    .ground()
                    .color(super::var_tone("relationLabelColor").unwrap_or(Tone::Muted)),
            );
        }
    }
    for (i, b) in req.boxes.iter().enumerate() {
        let rect = laid.nodes[i];
        let element = b.kind == "Element";
        let (_, ink) = super::author_paint(b.colors);
        // fin-polish: `requirementBackground`, `requirementBorderColor`.
        let own = Paint {
            fill: Some(if element {
                Tone::Soft(1)
            } else {
                super::var_tone("requirementBackground").unwrap_or(Tone::Node)
            }),
            stroke: Some(if element {
                Tone::Series(1)
            } else {
                super::var_tone("requirementBorderColor").unwrap_or(Tone::Accent)
            }),
        };
        let ink = ink.or(super::var_tone("requirementTextColor"));
        if let Some(w) = super::var_number("requirementBorderSize") {
            placed
                .box_widths
                .push((placed.boxes.len(), w.clamp(0.0, 10.0)));
        }
        placed.boxes.push(
            PlacedBox::new(rect, BoxKind::Node(Shape::Rect)).paint(Paint {
                fill: b
                    .colors
                    .fill
                    .map(|[r, g, bb]| Tone::Rgb(r, g, bb, 255))
                    .or(own.fill),
                stroke: b
                    .colors
                    .stroke
                    .map(|[r, g, bb]| Tone::Rgb(r, g, bb, 255))
                    .or(own.stroke),
            }),
        );
        let (_, header) = sizes[i];
        let kind = format!("«{}»", b.kind);
        let ks = measure(&kind) * 0.85;
        placed.texts.push(
            PlacedText::new(kind, pos2(rect.center().x, rect.top() + 6.0 + ks.y / 2.0))
                .size(0.85)
                .color(Tone::Muted),
        );
        let ns = measure(&b.id);
        placed.texts.push(
            PlacedText::new(
                b.id.clone(),
                pos2(rect.center().x, rect.top() + 7.0 + ks.y + ns.y / 2.0),
            )
            .strong()
            .color(ink.unwrap_or(Tone::Ink)),
        );
        if b.fields.is_empty() {
            continue;
        }
        let sy = rect.top() + header;
        placed.lines.push(
            PlacedLine::new(vec![pos2(rect.left(), sy), pos2(rect.right(), sy)])
                .quiet()
                .color(if element {
                    Tone::Series(1)
                } else {
                    Tone::Accent
                }),
        );
        let mut y = sy + 6.0;
        for (k, v) in &b.fields {
            let text = format!("{k}: {v}");
            let s = measure(&text);
            placed.texts.push(
                PlacedText::new(text, pos2(rect.left() + 12.0 + s.x / 2.0, y + s.y / 2.0))
                    .align(Align::Left)
                    .color(Tone::Ink),
            );
            y += s.y + 4.0;
        }
    }
    placed.size = laid.size;
    placed
}
