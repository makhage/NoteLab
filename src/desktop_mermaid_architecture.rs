//! Architecture diagrams (mm-structure slice): `architecture-beta`.
//!
//! Groups (`group id(icon)[Title]`, nested with `in parent`), services
//! (`service id(icon)[Title] in group`), junctions (`junction id`), edges
//! between the sides of two services or junctions
//! (`a:R --> L:b`, `a:B <-- T:b`, `a:R -[label]- L:b`, and
//! `a{group}:R --> L:b{group}` to leave or enter a group at its border),
//! and `align row …`/`align column …`. The built-in icons (`cloud`,
//! `database`, `disk`, `internet`, `server`) are original vector drawings;
//! any other icon name (an icon pack's `logos:aws-lambda`, say) gets a
//! neutral glyph with its name written under the title. Nothing is
//! fetched.
//!
//! Layout: each group lays out its own members on a grid, then takes part
//! in its parent's grid as one block. On each grid an edge's sides say
//! where its far end goes (`a:R -- L:b` puts `b` to the right of `a`,
//! `a:B -- T:b` below, `a:R -- T:b` to the right and below); items are
//! placed outwards from the first one, each next to the one it is joined
//! to. Edges are drawn as right-angled lines from side to side.
use super::egui::{pos2, Pos2, Rect};
use super::{
    clean_label, fail, quote, wrap, Align, BoxKind, Paint, ParseError, Placed, PlacedBox,
    PlacedLine, PlacedShape, PlacedText, ShapeKind, Tone, Vec2, MAX_DEPTH, MAX_EDGES, MAX_NODES,
};
use std::collections::{HashMap, VecDeque};

const MARGIN: f32 = 16.0;
/// A service's icon tile.
const JUNCTION: f32 = 14.0;
/// Room inside a group around its grid.
const MAX_GROUPS: usize = 64;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Side {
    Left,
    Right,
    Top,
    Bottom,
}
impl Side {
    fn vec(self) -> (i32, i32) {
        match self {
            Side::Left => (-1, 0),
            Side::Right => (1, 0),
            Side::Top => (0, -1),
            Side::Bottom => (0, 1),
        }
    }
    fn dir(self) -> Vec2 {
        let (x, y) = self.vec();
        Vec2::new(x as f32, y as f32)
    }
    fn across(self) -> bool {
        matches!(self, Side::Left | Side::Right)
    }
}
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ANode {
    pub id: String,
    pub title: String,
    pub icon: Option<String>,
    /// Text written in place of an icon (`service a "API"[Gateway]`).
    pub icon_text: Option<String>,
    pub junction: bool,
    pub parent: Option<usize>,
    /// Its place among all declarations.
    pub order: usize,
}
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct AGroup {
    pub id: String,
    pub title: String,
    pub icon: Option<String>,
    pub parent: Option<usize>,
    pub order: usize,
}
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct AEdge {
    pub from: usize,
    pub from_side: Side,
    pub from_group: bool,
    pub to: usize,
    pub to_side: Side,
    pub to_group: bool,
    pub arrow_from: bool,
    pub arrow_to: bool,
    pub label: String,
}
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Architecture {
    pub title: Option<String>,
    pub groups: Vec<AGroup>,
    pub nodes: Vec<ANode>,
    pub edges: Vec<AEdge>,
    /// `align row` (true) or `align column`, with its members.
    pub aligns: Vec<(bool, Vec<usize>)>,
    pub settings: Settings,
}
type Rgb = [u8; 3];
/// The `architecture` settings and the `arch…` theme variables.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Settings {
    /// A service's icon tile (`iconSize`).
    pub tile: f32,
    /// Room inside a group around its members (`padding`).
    pub padding: f32,
    /// Titles' size as a multiple of the usual (`fontSize`).
    pub font: f32,
    /// Space between grid cells (`nodeSeparation`, `idealEdgeLengthMultiplier`).
    pub gap: f32,
    pub edge_color: Option<Rgb>,
    pub arrow_color: Option<Rgb>,
    pub edge_width: Option<f32>,
    pub group_border: Option<Rgb>,
    pub group_width: Option<f32>,
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            tile: 60.0,
            padding: 18.0,
            font: 1.0,
            gap: 64.0,
            edge_color: None,
            arrow_color: None,
            edge_width: None,
            group_border: None,
            group_width: None,
        }
    }
}
/// Mermaid's defaults are 80 for icons, 40 for padding, 16 for type and 75
/// apart; Note Lab's own sizes map onto them in proportion. `randomize`,
/// `numIter`, `seed` and `edgeElasticity` tune a force layout Note Lab does
/// not use (its grid follows the edges' sides) and are read and left out.
fn settings(cfg: &super::config::Config) -> Settings {
    let mut s = Settings::default();
    let n = |k: &str| cfg.number(&[k]).filter(|v| *v > 0.0);
    if let Some(v) = n("architecture.iconSize") {
        s.tile = (v * 0.75).clamp(24.0, 160.0);
    }
    if let Some(v) = cfg.number(&["architecture.padding"]).filter(|v| *v >= 0.0) {
        s.padding = (v * 0.45).clamp(4.0, 80.0);
    }
    if let Some(v) = n("architecture.fontSize") {
        s.font = (v / 16.0).clamp(0.5, 2.5);
    }
    if let Some(v) = n("architecture.nodeSeparation") {
        s.gap = (v * 64.0 / 75.0).clamp(16.0, 300.0);
    }
    if let Some(v) = n("architecture.idealEdgeLengthMultiplier") {
        s.gap = (s.gap * v / 1.5).clamp(16.0, 400.0);
    }
    let c = |k: &str| {
        cfg.get(&format!("themeVariables.{k}"))
            .and_then(super::parse_color)
    };
    s.edge_color = c("archEdgeColor");
    s.arrow_color = c("archEdgeArrowColor");
    s.group_border = c("archGroupBorderColor");
    s.edge_width = n("themeVariables.archEdgeWidth").map(|w| w.clamp(0.5, 8.0));
    s.group_width = n("themeVariables.archGroupBorderWidth").map(|w| w.clamp(0.5, 8.0));
    s
}
impl Architecture {
    pub(crate) fn summary(&self) -> String {
        let services = self.nodes.iter().filter(|n| !n.junction).count();
        let n =
            |c: usize, one: &str, many: &str| format!("{c} {}", if c == 1 { one } else { many });
        format!(
            "Architecture diagram with {}, {} and {}",
            n(services, "service", "services"),
            n(self.groups.len(), "group", "groups"),
            n(self.edges.len(), "connection", "connections")
        )
    }
}

// ---------------------------------------------------------------- parsing

fn ident_len(s: &str) -> usize {
    s.char_indices()
        .find(|(_, c)| !(c.is_alphanumeric() || matches!(c, '_' | '-' | '.')))
        .map_or(s.len(), |(i, _)| i)
}

/// `id(icon)[Title] in parent` after a keyword.
struct Decl {
    id: String,
    icon: Option<String>,
    title: Option<String>,
    parent: Option<String>,
    icon_text: Option<String>,
}
fn declaration(rest: &str, no: usize, what: &str) -> Result<Decl, ParseError> {
    let r = rest.trim_start();
    let len = ident_len(r);
    if len == 0 {
        return fail(no, format!("a {what} needs an id"));
    }
    let id = r[..len].to_owned();
    // Spaces between the parts are allowed.
    let mut r = r[len..].trim_start();
    let mut icon = None;
    let mut title = None;
    let mut icon_text = None;
    if let Some(after) = r.strip_prefix('(') {
        let Some(end) = after.find(')') else {
            return fail(
                no,
                format!("the icon after `{id}` is never closed with `)`"),
            );
        };
        let name = after[..end].trim();
        if !name.is_empty() {
            icon = Some(name.chars().take(60).collect());
        }
        r = &after[end + 1..];
    } else if let Some(after) = r.strip_prefix('"') {
        // Text in place of an icon.
        let Some(end) = after.find('"') else {
            return fail(
                no,
                format!("the icon text after `{id}` is never closed with `\"`"),
            );
        };
        let text = clean_label(&after[..end]);
        if !text.trim().is_empty() {
            icon_text = Some(text);
        }
        r = &after[end + 1..];
    }
    let mut r = r.trim_start();
    if let Some(after) = r.strip_prefix('[') {
        let Some(end) = after.find(']') else {
            return fail(
                no,
                format!("the title after `{id}` is never closed with `]`"),
            );
        };
        title = Some(wrap(&clean_label(&after[..end]), 22));
        r = &after[end + 1..];
    }
    let r = r.trim();
    let parent = if r.is_empty() {
        None
    } else if let Some(p) = r.strip_prefix("in") {
        let p = p.trim();
        if p.is_empty() || ident_len(p) != p.len() {
            return fail(
                no,
                format!("`{}` is not a group to put `{id}` in", quote(p)),
            );
        }
        Some(p.to_owned())
    } else {
        return fail(
            no,
            format!(
                "`{}` after `{id}` is not understood; write `{what} id(icon)[Title] in group`",
                quote(r)
            ),
        );
    };
    Ok(Decl {
        id,
        icon,
        title,
        parent,
        icon_text,
    })
}

fn side(c: char) -> Option<Side> {
    match c {
        'L' | 'l' => Some(Side::Left),
        'R' | 'r' => Some(Side::Right),
        'T' | 't' => Some(Side::Top),
        'B' | 'b' => Some(Side::Bottom),
        _ => None,
    }
}

/// `a{group}:R <-[label]-> L:b{group}`: (id, group, side) twice, the arrow
/// ends and the label.
type EdgeText = (
    (String, bool, Side),
    (String, bool, Side),
    bool,
    bool,
    String,
);
fn edge_text(t: &str, no: usize) -> Result<Option<EdgeText>, ParseError> {
    let bad = || {
        fail(
            no,
            format!(
                "`{}` is not an edge; write `a:R --> L:b` (sides L, R, T or B)",
                quote(t)
            ),
        )
    };
    let len = ident_len(t);
    if len == 0 {
        return Ok(None);
    }
    let a = t[..len].to_owned();
    let mut r = &t[len..];
    let a_group = r.starts_with("{group}");
    if a_group {
        r = &r[7..];
    }
    let Some(after) = r.strip_prefix(':') else {
        return Ok(None);
    };
    let r = after.trim_start();
    let Some(a_side) = r.chars().next().and_then(side) else {
        return bad();
    };
    let mut r = r[1..].trim_start();
    let arrow_from = r.starts_with('<');
    if arrow_from {
        r = &r[1..];
    }
    let mut label = String::new();
    if let Some(after) = r.strip_prefix("--") {
        r = after;
    } else if let Some(after) = r.strip_prefix("-[") {
        let Some(end) = after.find(']') else {
            return fail(no, "the edge's `[label]` is never closed with `]`");
        };
        label = wrap(&clean_label(&after[..end]), 22);
        let Some(after) = after[end + 1..].strip_prefix('-') else {
            return bad();
        };
        r = after;
    } else {
        return bad();
    }
    let arrow_to = r.starts_with('>');
    if arrow_to {
        r = &r[1..];
    }
    let r = r.trim_start();
    let Some(b_side) = r.chars().next().and_then(side) else {
        return bad();
    };
    let r = r[1..].trim_start();
    let Some(r) = r.strip_prefix(':') else {
        return bad();
    };
    let r = r.trim_start();
    let len = ident_len(r);
    if len == 0 {
        return bad();
    }
    let b = r[..len].to_owned();
    let rest = &r[len..];
    let b_group = rest.starts_with("{group}");
    let rest = if b_group { &rest[7..] } else { rest };
    if !rest.trim().is_empty() {
        return bad();
    }
    Ok(Some((
        (a, a_group, a_side),
        (b, b_group, b_side),
        arrow_from,
        arrow_to,
        label,
    )))
}

fn starts_word(t: &str, w: &str) -> Option<String> {
    let rest = t.strip_prefix(w)?;
    (rest.is_empty() || rest.starts_with(char::is_whitespace)).then(|| rest.to_owned())
}

pub(crate) fn parse(lines: &[(usize, &str)]) -> Result<Architecture, ParseError> {
    let mut a = Architecture {
        title: None,
        groups: Vec::new(),
        nodes: Vec::new(),
        edges: Vec::new(),
        aligns: Vec::new(),
        settings: super::reading_config(settings),
    };
    let mut groups: HashMap<String, usize> = HashMap::new();
    let mut nodes: HashMap<String, usize> = HashMap::new();
    for &(no, line) in lines {
        let t = line.trim();
        if t.is_empty() || t.starts_with("%%") {
            continue;
        }
        if let Some(rest) = starts_word(t, "title") {
            let title = clean_label(&rest);
            if !title.trim().is_empty() {
                a.title = Some(title);
            }
            continue;
        }
        let in_group = |name: &Option<String>,
                        groups: &HashMap<String, usize>|
         -> Result<Option<usize>, ParseError> {
            match name {
                None => Ok(None),
                Some(p) => match groups.get(p) {
                    Some(&g) => Ok(Some(g)),
                    None => fail(
                        no,
                        format!("`{}` is not a group declared before this line", quote(p)),
                    ),
                },
            }
        };
        let taken = |id: &str, groups: &HashMap<String, usize>, nodes: &HashMap<String, usize>| {
            groups.contains_key(id) || nodes.contains_key(id)
        };
        if let Some(rest) = starts_word(t, "group") {
            let d = declaration(&rest, no, "group")?;
            if taken(&d.id, &groups, &nodes) {
                return fail(no, format!("`{}` is declared twice", quote(&d.id)));
            }
            let parent = in_group(&d.parent, &groups)?;
            let depth = {
                let (mut k, mut p) = (0, parent);
                while let Some(g) = p {
                    k += 1;
                    p = a.groups[g].parent;
                    if k > MAX_DEPTH {
                        break;
                    }
                }
                k
            };
            if depth >= MAX_DEPTH {
                return fail(no, format!("groups nest at most {MAX_DEPTH} deep"));
            }
            if a.groups.len() >= MAX_GROUPS {
                continue;
            }
            groups.insert(d.id.clone(), a.groups.len());
            a.groups.push(AGroup {
                title: d.title.unwrap_or_default(),
                id: d.id,
                icon: d.icon,
                parent,
                order: a.groups.len() + a.nodes.len(),
            });
            continue;
        }
        for (word, junction) in [("service", false), ("junction", true)] {
            if let Some(rest) = starts_word(t, word) {
                let d = declaration(&rest, no, word)?;
                if taken(&d.id, &groups, &nodes) {
                    return fail(no, format!("`{}` is declared twice", quote(&d.id)));
                }
                let parent = in_group(&d.parent, &groups)?;
                if a.nodes.len() < MAX_NODES {
                    nodes.insert(d.id.clone(), a.nodes.len());
                    a.nodes.push(ANode {
                        title: if junction {
                            String::new()
                        } else {
                            d.title.unwrap_or_else(|| wrap(&clean_label(&d.id), 22))
                        },
                        id: d.id,
                        icon: if junction { None } else { d.icon },
                        icon_text: if junction { None } else { d.icon_text },
                        junction,
                        parent,
                        order: a.groups.len() + a.nodes.len(),
                    });
                }
            }
        }
        if starts_word(t, "service").is_some() || starts_word(t, "junction").is_some() {
            continue;
        }
        if let Some(rest) = starts_word(t, "align") {
            let mut words = rest.split_whitespace();
            let row = match words.next() {
                Some("row") => true,
                Some("column") | Some("col") => false,
                _ => return fail(no, "write `align row a b` or `align column a b`"),
            };
            let mut members = Vec::new();
            for w in words {
                match nodes.get(w) {
                    Some(&n) => members.push(n),
                    None => {
                        return fail(
                            no,
                            format!("`{}` is not a service declared before this line", quote(w)),
                        )
                    }
                }
            }
            if members.len() < 2 {
                return fail(no, "an alignment needs two services or more");
            }
            a.aligns.push((row, members));
            continue;
        }
        let Some(((x, xg, xs), (y, yg, ys), af, at, label)) = edge_text(t, no)? else {
            return fail(
                no,
                format!("`{}` is not a group, service, junction or edge", quote(t)),
            );
        };
        let find = |id: &str| -> Result<usize, ParseError> {
            if let Some(&n) = nodes.get(id) {
                return Ok(n);
            }
            if groups.contains_key(id) {
                return fail(
                    no,
                    format!(
                        "`{}` is a group; edges join services and junctions (write `service{{group}}` to leave a group)",
                        quote(id)
                    ),
                );
            }
            fail(
                no,
                format!("`{}` is not a service declared before this line", quote(id)),
            )
        };
        let (from, to) = (find(&x)?, find(&y)?);
        if a.edges.len() < MAX_EDGES {
            a.edges.push(AEdge {
                from,
                from_side: xs,
                from_group: xg,
                to,
                to_side: ys,
                to_group: yg,
                arrow_from: af,
                arrow_to: at,
                label,
            });
        }
    }
    Ok(a)
}

// ---------------------------------------------------------------- icons

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Icon {
    Cloud,
    Database,
    Disk,
    Internet,
    Server,
    Other,
}
fn icon_of(name: Option<&str>) -> (Icon, u8) {
    match name.map(|n| n.trim().to_ascii_lowercase()).as_deref() {
        Some("cloud") => (Icon::Cloud, 0),
        Some("database") => (Icon::Database, 1),
        Some("disk") => (Icon::Disk, 3),
        Some("internet") => (Icon::Internet, 2),
        Some("server") => (Icon::Server, 7),
        _ => (Icon::Other, 7),
    }
}

fn ellipse(center: Pos2, rx: f32, ry: f32) -> ShapeKind {
    ShapeKind::Ellipse {
        center,
        radius: Vec2::new(rx, ry),
    }
}
/// The lower half of an ellipse, left to right.
fn lower_arc(center: Pos2, rx: f32, ry: f32) -> Vec<Pos2> {
    (0..=16)
        .map(|i| {
            let a = std::f32::consts::PI * i as f32 / 16.0;
            pos2(center.x - rx * a.cos(), center.y + ry * a.sin())
        })
        .collect()
}

/// An icon drawn in `ink` inside `r` (a square); `hole` is the colour
/// behind it, for cut-outs.
fn draw_icon(icon: Icon, r: Rect, ink: Tone, hole: Tone, out: &mut Vec<PlacedShape>) {
    let (x0, y0, w, h) = (r.left(), r.top(), r.width(), r.height());
    let at = |fx: f32, fy: f32| pos2(x0 + w * fx, y0 + h * fy);
    let solid = |k: ShapeKind| PlacedShape::new(k).fill(ink);
    let line_w = (w / 22.0).clamp(1.0, 2.0);
    match icon {
        Icon::Cloud => {
            out.push(solid(ShapeKind::Rect {
                rect: Rect::from_min_max(at(0.1, 0.5), at(0.9, 0.78)),
                radius: h * 0.14,
            }));
            out.push(solid(ellipse(at(0.32, 0.55), w * 0.2, h * 0.2)));
            out.push(solid(ellipse(at(0.54, 0.42), w * 0.25, h * 0.25)));
            out.push(solid(ellipse(at(0.74, 0.57), w * 0.17, h * 0.17)));
        }
        Icon::Database => {
            let (rx, ry) = (w * 0.34, h * 0.1);
            out.push(solid(ShapeKind::Rect {
                rect: Rect::from_min_max(at(0.16, 0.22), at(0.84, 0.8)),
                radius: 0.0,
            }));
            out.push(solid(ellipse(at(0.5, 0.8), rx, ry)));
            for fy in [0.41, 0.6] {
                out.push(
                    PlacedShape::new(ShapeKind::Polyline(lower_arc(at(0.5, fy), rx, ry)))
                        .stroke(hole, line_w * 1.1),
                );
            }
            out.push(solid(ellipse(at(0.5, 0.22), rx, ry)));
            out.push(
                PlacedShape::new(ellipse(at(0.5, 0.22), rx * 0.82, ry * 0.62))
                    .stroke(hole, line_w * 0.8),
            );
        }
        Icon::Disk => {
            out.push(solid(ShapeKind::Rect {
                rect: Rect::from_min_max(at(0.14, 0.14), at(0.86, 0.86)),
                radius: w * 0.1,
            }));
            out.push(PlacedShape::new(ellipse(at(0.5, 0.46), w * 0.25, h * 0.25)).fill(hole));
            out.push(solid(ellipse(at(0.5, 0.46), w * 0.06, h * 0.06)));
            out.push(
                PlacedShape::new(ShapeKind::Polyline(vec![at(0.24, 0.78), at(0.44, 0.58)]))
                    .stroke(hole, line_w * 1.2),
            );
            out.push(PlacedShape::new(ellipse(at(0.74, 0.77), w * 0.04, h * 0.04)).fill(hole));
        }
        Icon::Internet => {
            let c = at(0.5, 0.5);
            let rad = w * 0.36;
            let stroke = |k: ShapeKind| PlacedShape::new(k).stroke(ink, line_w * 1.1);
            out.push(stroke(ellipse(c, rad, rad)));
            out.push(stroke(ellipse(c, rad * 0.45, rad)));
            out.push(stroke(ShapeKind::Polyline(vec![
                pos2(c.x - rad, c.y),
                pos2(c.x + rad, c.y),
            ])));
            out.push(stroke(ShapeKind::Polyline(vec![
                pos2(c.x, c.y - rad),
                pos2(c.x, c.y + rad),
            ])));
            for k in [-0.55f32, 0.55] {
                let y = c.y + rad * k;
                let half = rad * (1.0 - k * k).sqrt();
                out.push(stroke(ShapeKind::Polyline(vec![
                    pos2(c.x - half, y),
                    pos2(c.x + half, y),
                ])));
            }
        }
        Icon::Server => {
            for (i, fy) in [0.14f32, 0.39, 0.64].into_iter().enumerate() {
                let rect = Rect::from_min_max(at(0.14, fy), at(0.86, fy + 0.2));
                out.push(solid(ShapeKind::Rect {
                    rect,
                    radius: h * 0.04,
                }));
                let cy = rect.center().y;
                out.push(
                    PlacedShape::new(ellipse(pos2(x0 + w * 0.25, cy), w * 0.035, w * 0.035))
                        .fill(hole),
                );
                out.push(
                    PlacedShape::new(ShapeKind::Polyline(vec![
                        pos2(x0 + w * (0.52 + 0.0 * i as f32), cy),
                        pos2(x0 + w * 0.76, cy),
                    ]))
                    .stroke(hole, line_w),
                );
            }
        }
        Icon::Other => {
            // A neutral cube.
            let c = at(0.5, 0.52);
            let (rx, ry) = (w * 0.32, h * 0.34);
            let hex: Vec<Pos2> = (0..6)
                .map(|i| {
                    let a = std::f32::consts::PI / 3.0 * i as f32 - std::f32::consts::FRAC_PI_2;
                    pos2(c.x + rx * a.cos(), c.y + ry * a.sin())
                })
                .collect();
            out.push(PlacedShape::new(ShapeKind::Polygon(hex.clone())).stroke(ink, line_w * 1.1));
            for &k in &[1usize, 3, 5] {
                out.push(
                    PlacedShape::new(ShapeKind::Polyline(vec![c, hex[k]]))
                        .stroke(ink, line_w * 1.1),
                );
            }
        }
    }
}

// ---------------------------------------------------------------- layout

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Item {
    Node(usize),
    Group(usize),
}

/// A laid-out item: its size and where its edges meet it (from its top
/// left).
#[derive(Clone, Copy, Debug, Default)]
struct Metric {
    size: Vec2,
    anchor: Vec2,
}

struct Measured {
    title: Vec<Vec2>,
    icon_name: Vec<Option<Vec2>>,
    group_title: Vec<Vec2>,
}

fn node_metric(a: &Architecture, m: &Measured, n: usize) -> Metric {
    let node = &a.nodes[n];
    if node.junction {
        return Metric {
            size: Vec2::splat(JUNCTION),
            anchor: Vec2::splat(JUNCTION / 2.0),
        };
    }
    let tile = a.settings.tile;
    let t = m.title[n];
    let name = m.icon_name[n].unwrap_or(Vec2::ZERO);
    let w = tile.max(t.x).max(name.x) + 8.0;
    let mut h = tile + 6.0 + t.y;
    if m.icon_name[n].is_some() {
        h += name.y + 1.0;
    }
    Metric {
        size: Vec2::new(w, h),
        anchor: Vec2::new(w / 2.0, tile / 2.0),
    }
}

fn group_band(m: &Measured, g: usize) -> f32 {
    m.group_title[g].y.max(18.0) + 12.0
}

/// One container's grid: where each of its items sits (top left, relative
/// to the container's content), and the content's size.
struct Grid {
    at: HashMap<Item, Pos2>,
    size: Vec2,
}

/// Grid cells for the items of a container, from the side constraints.
fn cells(items: &[Item], links: &[(usize, usize, (i32, i32))]) -> Vec<(i32, i32)> {
    let k = items.len();
    // Several edges between the same two items: their sides together say
    // where the far one goes (one to the right and up and one to the
    // right and down put it to the right).
    let mut pairs: Vec<((usize, usize), (i32, i32), (i32, i32))> = Vec::new();
    let mut index: HashMap<(usize, usize), usize> = HashMap::new();
    for &(u, v, d) in links {
        if u >= k || v >= k || u == v {
            continue;
        }
        let (key, d) = if u < v {
            ((u, v), d)
        } else {
            ((v, u), (-d.0, -d.1))
        };
        match index.get(&key) {
            Some(&i) => {
                let sum = &mut pairs[i].1;
                sum.0 += d.0;
                sum.1 += d.1;
            }
            None => {
                index.insert(key, pairs.len());
                pairs.push((key, d, d));
            }
        }
    }
    let mut adj: Vec<Vec<(usize, (i32, i32))>> = vec![Vec::new(); k];
    for ((u, v), sum, first) in pairs {
        let mut d = (sum.0.signum(), sum.1.signum());
        if d == (0, 0) {
            d = first;
        }
        adj[u].push((v, d));
        adj[v].push((u, (-d.0, -d.1)));
    }
    let mut pos: Vec<Option<(i32, i32)>> = vec![None; k];
    let mut taken: HashMap<(i32, i32), usize> = HashMap::new();
    let free = |taken: &HashMap<(i32, i32), usize>, p: (i32, i32)| !taken.contains_key(&p);
    for root in 0..k {
        if pos[root].is_some() {
            continue;
        }
        // A new group of joined items starts right of everything so far.
        let start = if taken.is_empty() {
            (0, 0)
        } else {
            let max_x = taken.keys().map(|p| p.0).max().unwrap_or(0);
            let min_y = taken.keys().map(|p| p.1).min().unwrap_or(0);
            (max_x + 1, min_y)
        };
        pos[root] = Some(start);
        taken.insert(start, root);
        let mut queue = VecDeque::from([root]);
        while let Some(u) = queue.pop_front() {
            let pu = pos[u].unwrap();
            for &(v, d) in &adj[u] {
                if pos[v].is_some() {
                    continue;
                }
                let want = (pu.0 + d.0, pu.1 + d.1);
                let mut spot = None;
                // Further along the same way, then beside it.
                for step in 1..=4 {
                    let p = (pu.0 + d.0 * step, pu.1 + d.1 * step);
                    if free(&taken, p) {
                        spot = Some(p);
                        break;
                    }
                }
                if spot.is_none() {
                    'search: for ring in 1..=6i32 {
                        for dx in -ring..=ring {
                            for dy in -ring..=ring {
                                if dx.abs().max(dy.abs()) != ring {
                                    continue;
                                }
                                let p = (want.0 + dx, want.1 + dy);
                                if free(&taken, p) {
                                    spot = Some(p);
                                    break 'search;
                                }
                            }
                        }
                    }
                }
                let p = spot.unwrap_or_else(|| {
                    let max_x = taken.keys().map(|p| p.0).max().unwrap_or(0);
                    (max_x + 1, pu.1)
                });
                pos[v] = Some(p);
                taken.insert(p, v);
                queue.push_back(v);
            }
        }
    }
    pos.into_iter().map(|p| p.unwrap_or((0, 0))).collect()
}

/// Lay out one container's items on its grid.
fn grid(
    items: &[Item],
    metric: &dyn Fn(Item) -> Metric,
    links: &[(usize, usize, (i32, i32))],
    gap: Vec2,
) -> Grid {
    let mut out = Grid {
        at: HashMap::new(),
        size: Vec2::ZERO,
    };
    if items.is_empty() {
        return out;
    }
    let cells = cells(items, links);
    let mut xs: Vec<i32> = cells.iter().map(|c| c.0).collect();
    let mut ys: Vec<i32> = cells.iter().map(|c| c.1).collect();
    xs.sort_unstable();
    xs.dedup();
    ys.sort_unstable();
    ys.dedup();
    let col = |x: i32| xs.binary_search(&x).unwrap_or(0);
    let row = |y: i32| ys.binary_search(&y).unwrap_or(0);
    let (nc, nr) = (xs.len(), ys.len());
    let (mut left, mut right) = (vec![0f32; nc], vec![0f32; nc]);
    let (mut up, mut down) = (vec![0f32; nr], vec![0f32; nr]);
    for (i, &it) in items.iter().enumerate() {
        let m = metric(it);
        let (c, r) = (col(cells[i].0), row(cells[i].1));
        left[c] = left[c].max(m.anchor.x);
        right[c] = right[c].max(m.size.x - m.anchor.x);
        up[r] = up[r].max(m.anchor.y);
        down[r] = down[r].max(m.size.y - m.anchor.y);
    }
    let mut cx = vec![0f32; nc];
    let mut x = 0.0;
    for c in 0..nc {
        cx[c] = x + left[c];
        x += left[c] + right[c] + gap.x;
    }
    let mut cy = vec![0f32; nr];
    let mut y = 0.0;
    for r in 0..nr {
        cy[r] = y + up[r];
        y += up[r] + down[r] + gap.y;
    }
    for (i, &it) in items.iter().enumerate() {
        let m = metric(it);
        let (c, r) = (col(cells[i].0), row(cells[i].1));
        out.at
            .insert(it, pos2(cx[c] - m.anchor.x, cy[r] - m.anchor.y));
    }
    out.size = Vec2::new(x - gap.x, y - gap.y);
    out
}

/// A right-angled line from `p` (leaving along `dp`) to `q` (reached
/// against `dq`, the side it is on).
fn elbow(p: Pos2, dp: Vec2, q: Pos2, dq: Vec2) -> Vec<Pos2> {
    const STUB: f32 = 18.0;
    let horizontal = |d: Vec2| d.x.abs() > 0.5;
    let mut out = vec![p];
    match (horizontal(dp), horizontal(dq)) {
        (true, true) => {
            let facing = dp.x * (q.x - p.x) > 0.0 && dq.x * (p.x - q.x) > 0.0;
            if facing {
                if (p.y - q.y).abs() > 0.5 {
                    let mx = (p.x + q.x) / 2.0;
                    out.push(pos2(mx, p.y));
                    out.push(pos2(mx, q.y));
                }
            } else if dp.x == dq.x {
                let x = if dp.x > 0.0 {
                    p.x.max(q.x) + STUB
                } else {
                    p.x.min(q.x) - STUB
                };
                out.push(pos2(x, p.y));
                out.push(pos2(x, q.y));
            } else {
                let (p1, q1) = (p + dp * STUB, q + dq * STUB);
                let my = (p.y + q.y) / 2.0;
                out.extend([p1, pos2(p1.x, my), pos2(q1.x, my), q1]);
            }
        }
        (false, false) => {
            let facing = dp.y * (q.y - p.y) > 0.0 && dq.y * (p.y - q.y) > 0.0;
            if facing {
                if (p.x - q.x).abs() > 0.5 {
                    let my = (p.y + q.y) / 2.0;
                    out.push(pos2(p.x, my));
                    out.push(pos2(q.x, my));
                }
            } else if dp.y == dq.y {
                let y = if dp.y > 0.0 {
                    p.y.max(q.y) + STUB
                } else {
                    p.y.min(q.y) - STUB
                };
                out.push(pos2(p.x, y));
                out.push(pos2(q.x, y));
            } else {
                let (p1, q1) = (p + dp * STUB, q + dq * STUB);
                let mx = (p.x + q.x) / 2.0;
                out.extend([p1, pos2(mx, p1.y), pos2(mx, q1.y), q1]);
            }
        }
        (true, false) => {
            let corner = pos2(q.x, p.y);
            if dp.x * (q.x - p.x) > 0.0 && dq.y * (p.y - q.y) > 0.0 {
                out.push(corner);
            } else {
                let (p1, q1) = (p + dp * STUB, q + dq * STUB);
                out.extend([p1, pos2(p1.x, q1.y), q1]);
            }
        }
        (false, true) => {
            let corner = pos2(p.x, q.y);
            if dp.y * (q.y - p.y) > 0.0 && dq.x * (p.x - q.x) > 0.0 {
                out.push(corner);
            } else {
                let (p1, q1) = (p + dp * STUB, q + dq * STUB);
                out.extend([p1, pos2(q1.x, p1.y), q1]);
            }
        }
    }
    out.push(q);
    out.dedup_by(|a, b| (*a - *b).length_sq() < 0.01);
    // Drop points in the middle of straight runs.
    let mut clean: Vec<Pos2> = Vec::with_capacity(out.len());
    for p in out {
        if clean.len() >= 2 {
            let (a, b) = (clean[clean.len() - 2], clean[clean.len() - 1]);
            let cross = (b - a).x * (p - b).y - (b - a).y * (p - b).x;
            if cross.abs() < 0.01 && (b - a).dot(p - b) >= 0.0 {
                clean.pop();
            }
        }
        clean.push(p);
    }
    clean
}

pub(crate) fn layout(a: &Architecture, measure: &dyn Fn(&str) -> Vec2) -> Placed {
    let mut placed = Placed::default();
    let tile = a.settings.tile;
    let ng = a.groups.len();
    let m = Measured {
        title: a
            .nodes
            .iter()
            .map(|n| {
                if n.title.trim().is_empty() {
                    Vec2::ZERO
                } else {
                    measure(&n.title) * 0.92 * a.settings.font
                }
            })
            .collect(),
        icon_name: a
            .nodes
            .iter()
            .map(|n| {
                let named = n.icon.as_deref().filter(|_| !n.junction);
                match named {
                    Some(name) if icon_of(Some(name)).0 == Icon::Other => {
                        Some(measure(name) * 0.72)
                    }
                    _ => None,
                }
            })
            .collect(),
        group_title: a
            .groups
            .iter()
            .map(|g| {
                if g.title.trim().is_empty() {
                    Vec2::ZERO
                } else {
                    measure(&super::label::bold(&g.title)) * 0.95 * a.settings.font
                }
            })
            .collect(),
    };
    // Containers: 0 is the drawing, g + 1 is group g.
    let cont_of = |it: Item| -> usize {
        match it {
            Item::Node(n) => a.nodes[n].parent.map_or(0, |g| g + 1),
            Item::Group(g) => a.groups[g].parent.map_or(0, |p| p + 1),
        }
    };
    let mut items: Vec<Vec<Item>> = vec![Vec::new(); ng + 1];
    for g in 0..ng {
        items[cont_of(Item::Group(g))].push(Item::Group(g));
    }
    for n in 0..a.nodes.len() {
        items[cont_of(Item::Node(n))].push(Item::Node(n));
    }
    // Declaration order: the first item declared is placed first.
    for list in &mut items {
        list.sort_by_key(|it| match *it {
            Item::Group(g) => a.groups[g].order,
            Item::Node(n) => a.nodes[n].order,
        });
    }
    // An item's chain of containers up to the drawing.
    let chain = |n: usize| -> Vec<(usize, Item)> {
        let mut out = Vec::new();
        let mut it = Item::Node(n);
        loop {
            let c = cont_of(it);
            out.push((c, it));
            if c == 0 || out.len() > MAX_DEPTH + 2 {
                break;
            }
            it = Item::Group(c - 1);
        }
        out
    };
    // Each edge's container and the two items it joins there.
    let meet = |x: usize, y: usize| -> Option<(usize, Item, Item)> {
        let (cx, cy) = (chain(x), chain(y));
        for &(c, ix) in &cx {
            if let Some(&(_, iy)) = cy.iter().find(|(d, _)| *d == c) {
                return (ix != iy).then_some((c, ix, iy));
            }
        }
        None
    };
    let mut links: Vec<Vec<(Item, Item, (i32, i32))>> = vec![Vec::new(); ng + 1];
    let mut wide = vec![0f32; ng + 1];
    let mut tall = vec![0f32; ng + 1];
    for e in &a.edges {
        let Some((c, ix, iy)) = meet(e.from, e.to) else {
            continue;
        };
        let (f, t) = (e.from_side.vec(), e.to_side.vec());
        let mut d = ((f.0 - t.0).signum(), (f.1 - t.1).signum());
        if d == (0, 0) {
            d = if e.from_side.across() { (0, 1) } else { (1, 0) };
        }
        links[c].push((ix, iy, d));
        if !e.label.is_empty() {
            let s = measure(&e.label) * 0.85;
            if d.0 != 0 {
                wide[c] = wide[c].max(s.x);
            }
            if d.1 != 0 {
                tall[c] = tall[c].max(s.y);
            }
        }
    }
    for (row, members) in &a.aligns {
        for w in members.windows(2) {
            if let Some((c, ix, iy)) = meet(w[0], w[1]) {
                links[c].push((ix, iy, if *row { (1, 0) } else { (0, 1) }));
            }
        }
    }
    // Edges that cross a group's border: the member they reach and the
    // side they meet it on. The group lines up with its parent's row (or
    // column) at that member, so those edges run straight.
    let inside = |n: usize, g: usize| {
        let (mut p, mut k) = (a.nodes[n].parent, 0);
        while let Some(q) = p {
            if q == g {
                return true;
            }
            p = a.groups[q].parent;
            k += 1;
            if k > MAX_DEPTH {
                break;
            }
        }
        false
    };
    let mut crossing: Vec<(Option<(usize, Side)>, Option<(usize, Side)>)> = vec![(None, None); ng];
    for e in &a.edges {
        for g in 0..ng {
            let (fi, ti) = (inside(e.from, g), inside(e.to, g));
            let hit = match (fi, ti) {
                (true, false) => (e.from, e.from_side),
                (false, true) => (e.to, e.to_side),
                _ => continue,
            };
            // Only an edge between facing sides can run straight.
            let (f, t) = (e.from_side.vec(), e.to_side.vec());
            if (f.0 + t.0, f.1 + t.1) != (0, 0) {
                continue;
            }
            let slot = &mut crossing[g];
            if hit.1.across() {
                slot.0 = slot.0.or(Some(hit));
            } else {
                slot.1 = slot.1.or(Some(hit));
            }
        }
    }
    // Sizes, innermost groups first (a group's parent comes before it).
    let mut metric_g: Vec<Metric> = vec![Metric::default(); ng];
    let mut grids: Vec<Option<Grid>> = (0..=ng).map(|_| None).collect();
    for c in (0..=ng).rev() {
        let list = &items[c];
        let local: HashMap<Item, usize> = list.iter().enumerate().map(|(i, &it)| (it, i)).collect();
        let l: Vec<(usize, usize, (i32, i32))> = links[c]
            .iter()
            .filter_map(|(x, y, d)| Some((*local.get(x)?, *local.get(y)?, *d)))
            .collect();
        let gap = Vec2::new(
            a.settings.gap + (wide[c] + 16.0).min(220.0) * f32::from(wide[c] > 0.0),
            a.settings.gap * 0.875 + (tall[c] + 12.0).min(120.0) * f32::from(tall[c] > 0.0),
        );
        let metric = |it: Item| match it {
            Item::Node(n) => node_metric(a, &m, n),
            Item::Group(g) => metric_g[g],
        };
        let gr = grid(list, &metric, &l, gap);
        if c > 0 {
            let g = c - 1;
            let band = group_band(&m, g);
            let title_w = m.group_title[g].x + 30.0;
            let size = Vec2::new(
                (gr.size.x + a.settings.padding * 2.0)
                    .max(title_w + a.settings.padding * 2.0)
                    .max(80.0),
                gr.size.y + a.settings.padding * 2.0 + band,
            );
            let mut anchor = size / 2.0;
            let at = |n: usize| -> Option<Pos2> {
                let item = chain(n).into_iter().find(|(k, _)| *k == c)?.1;
                Some(*gr.at.get(&item)? + metric(item).anchor)
            };
            let (dx, dy) = (
                a.settings.padding + (size.x - a.settings.padding * 2.0 - gr.size.x).max(0.0) / 2.0,
                band + a.settings.padding,
            );
            if let Some(p) = crossing[g].0.and_then(|(n, _)| at(n)) {
                anchor.y = dy + p.y;
            }
            if let Some(p) = crossing[g].1.and_then(|(n, _)| at(n)) {
                anchor.x = dx + p.x;
            }
            metric_g[g] = Metric { size, anchor };
        }
        grids[c] = Some(gr);
    }
    // Places, outermost first.
    let mut node_rect: Vec<Rect> = vec![Rect::NOTHING; a.nodes.len()];
    let mut group_rect: Vec<Rect> = vec![Rect::NOTHING; ng];
    let mut origin: Vec<Pos2> = vec![pos2(MARGIN, MARGIN); ng + 1];
    for c in 0..=ng {
        if c > 0 {
            let g = c - 1;
            let r = group_rect[g];
            if !r.is_positive() {
                continue;
            }
            // Centre the grid in the group's content box.
            let gr = grids[c].as_ref().unwrap();
            let content_w = r.width() - a.settings.padding * 2.0;
            origin[c] = pos2(
                r.left() + a.settings.padding + (content_w - gr.size.x).max(0.0) / 2.0,
                r.top() + group_band(&m, g) + a.settings.padding,
            );
        }
        let gr = grids[c].as_ref().unwrap();
        for (&it, &p) in &gr.at {
            let at = origin[c] + p.to_vec2();
            match it {
                Item::Node(n) => {
                    node_rect[n] = Rect::from_min_size(at, node_metric(a, &m, n).size);
                }
                Item::Group(g) => group_rect[g] = Rect::from_min_size(at, metric_g[g].size),
            }
        }
    }
    // Groups: a ground, a dashed border, the icon and title.
    let mut by_depth: Vec<usize> = (0..ng).collect();
    let depth = |g: usize| {
        let (mut d, mut p) = (0, a.groups[g].parent);
        while let Some(q) = p {
            d += 1;
            p = a.groups[q].parent;
            if d > MAX_DEPTH {
                break;
            }
        }
        d
    };
    by_depth.sort_by_key(|&g| depth(g));
    for &g in &by_depth {
        let r = group_rect[g];
        if !r.is_positive() {
            continue;
        }
        placed
            .boxes
            .push(PlacedBox::new(r, BoxKind::Group).paint(Paint {
                fill: Some(Tone::Group),
                stroke: None,
            }));
        placed.shapes.push(
            PlacedShape::new(ShapeKind::Rect {
                rect: r,
                radius: 8.0,
            })
            .stroke(
                a.settings
                    .group_border
                    .map_or(Tone::Line, |c| Tone::Rgb(c[0], c[1], c[2], 255)),
                a.settings.group_width.unwrap_or(1.2),
            )
            .dashed(),
        );
        let band = group_band(&m, g);
        let mut x = r.left() + 12.0;
        let cy = r.top() + band / 2.0 + 2.0;
        if let Some(icon) = &a.groups[g].icon {
            let ir = Rect::from_center_size(pos2(x + 9.0, cy), Vec2::splat(18.0));
            draw_icon(
                icon_of(Some(icon)).0,
                ir,
                Tone::Muted,
                Tone::Group,
                &mut placed.shapes,
            );
            x += 24.0;
        }
        let title = &a.groups[g].title;
        if !title.trim().is_empty() {
            let s = m.group_title[g];
            placed.texts.push(
                PlacedText::new(title.clone(), pos2(x + s.x / 2.0, cy))
                    .size(0.95 * a.settings.font)
                    .strong()
                    .color(Tone::Ink)
                    .align(Align::Left),
            );
        }
    }
    // Edges.
    let port = |n: usize, s: Side| -> Pos2 {
        let r = node_rect[n];
        if a.nodes[n].junction {
            return r.center();
        }
        let tile =
            Rect::from_center_size(pos2(r.center().x, r.top() + tile / 2.0), Vec2::splat(tile));
        match s {
            Side::Left => tile.left_center(),
            Side::Right => tile.right_center(),
            Side::Top => tile.center_top(),
            // Below the title, so the line never runs through it.
            Side::Bottom => pos2(tile.center().x, r.bottom()),
        }
    };
    for e in &a.edges {
        let (r0, r1) = (node_rect[e.from], node_rect[e.to]);
        if !r0.is_positive() || !r1.is_positive() || e.from == e.to {
            continue;
        }
        let met = meet(e.from, e.to);
        // A `{group}` end starts at the border of the group it leaves.
        let end = |n: usize, s: Side, leave: bool, item: Option<Item>| -> Pos2 {
            let p = port(n, s);
            let Some(Item::Group(g)) = item.filter(|_| leave) else {
                return p;
            };
            let r = group_rect[g];
            if !r.is_positive() {
                return p;
            }
            let clamp_y = p.y.clamp(r.top() + 14.0, r.bottom() - 14.0);
            let clamp_x = p.x.clamp(r.left() + 14.0, r.right() - 14.0);
            match s {
                Side::Left => pos2(r.left(), clamp_y),
                Side::Right => pos2(r.right(), clamp_y),
                Side::Top => pos2(clamp_x, r.top()),
                Side::Bottom => pos2(clamp_x, r.bottom()),
            }
        };
        let p = end(e.from, e.from_side, e.from_group, met.map(|m| m.1));
        let q = end(e.to, e.to_side, e.to_group, met.map(|m| m.2));
        let pts = elbow(p, e.from_side.dir(), q, e.to_side.dir());
        if pts.len() < 2 {
            continue;
        }
        let rgb = |c: Rgb| Tone::Rgb(c[0], c[1], c[2], 255);
        let mut line = PlacedLine::new(pts.clone());
        line.color = a.settings.edge_color.map(rgb);
        let width = a.settings.edge_width;
        // Arrow heads in a colour of their own are drawn here; otherwise
        // the line's own heads.
        let own_heads = a
            .settings
            .arrow_color
            .filter(|c| Some(*c) != a.settings.edge_color);
        if let Some(head) = own_heads {
            let size = width.map_or(8.0, |w| {
                if w >= 2.0 {
                    (6.0 + w * 1.6).min(16.0)
                } else {
                    8.0
                }
            });
            for (on, rev) in [(e.arrow_to, false), (e.arrow_from, true)] {
                if !on {
                    continue;
                }
                let path: Vec<Pos2> = if rev {
                    line.points.iter().rev().copied().collect()
                } else {
                    line.points.clone()
                };
                let (tip, prev) = (path[path.len() - 1], path[path.len() - 2]);
                let d = (tip - prev).normalized();
                if !d.is_finite() {
                    continue;
                }
                let n = Vec2::new(-d.y, d.x);
                placed.shapes.push(
                    PlacedShape::new(ShapeKind::Polygon(vec![
                        tip,
                        tip - d * size + n * size * 0.42,
                        tip - d * size - n * size * 0.42,
                    ]))
                    .fill(rgb(head)),
                );
                // The line stops inside the head.
                let stop = tip - d * size * 0.6;
                if rev {
                    line.points[0] = stop;
                } else {
                    let last = line.points.len() - 1;
                    line.points[last] = stop;
                }
            }
        } else {
            line.arrow_end = e.arrow_to;
            line.arrow_start = e.arrow_from;
        }
        let index = placed.lines.len();
        placed.lines.push(line);
        if let Some(w) = width {
            placed.style_line(
                index,
                super::paint::LineStyle {
                    width: Some(w),
                    ..Default::default()
                },
            );
        }
        if !e.label.is_empty() {
            let (mut best, mut len) = (0, 0.0);
            for (i, w) in pts.windows(2).enumerate() {
                let l = (w[1] - w[0]).length();
                if l > len {
                    (best, len) = (i, l);
                }
            }
            let mid = pts[best] + (pts[best + 1] - pts[best]) * 0.5;
            placed.texts.push(
                PlacedText::new(e.label.clone(), mid)
                    .size(0.85)
                    .ground()
                    .color(Tone::Muted),
            );
        }
    }
    // Services and junctions.
    for (n, node) in a.nodes.iter().enumerate() {
        let r = node_rect[n];
        if !r.is_positive() {
            continue;
        }
        if node.junction {
            placed.shapes.push(
                PlacedShape::new(ShapeKind::Ellipse {
                    center: r.center(),
                    radius: Vec2::splat(4.5),
                })
                .fill(Tone::Line),
            );
            continue;
        }
        let tile =
            Rect::from_center_size(pos2(r.center().x, r.top() + tile / 2.0), Vec2::splat(tile));
        let (icon, k) = icon_of(node.icon.as_deref());
        placed.shapes.push(
            PlacedShape::new(ShapeKind::Rect {
                rect: tile,
                radius: 12.0,
            })
            .fill(Tone::Soft(k))
            .stroke(Tone::Series(k), 1.3),
        );
        if let Some(text) = &node.icon_text {
            // Its text in the tile, wrapped and made smaller to fit.
            let room = tile.width() - 10.0;
            let per = ((room / (super::FONT * 0.58 * 0.8)) as usize).max(3);
            let t = wrap(text, per);
            let s = measure(&super::label::bold(&t));
            let k_size = (room / s.x.max(1.0))
                .min((tile.height() - 10.0) / s.y.max(1.0))
                .clamp(0.45, 0.85);
            placed.texts.push(
                PlacedText::new(t, tile.center())
                    .size(k_size)
                    .strong()
                    .color(Tone::Series(k)),
            );
        } else {
            draw_icon(
                icon,
                tile.shrink(12.0),
                Tone::Series(k),
                Tone::Soft(k),
                &mut placed.shapes,
            );
        }
        let mut y = tile.bottom() + 6.0;
        if !node.title.trim().is_empty() {
            let s = m.title[n];
            placed.texts.push(
                PlacedText::new(node.title.clone(), pos2(r.center().x, y + s.y / 2.0))
                    .size(0.92 * a.settings.font)
                    .color(Tone::Ink),
            );
            y += s.y + 1.0;
        }
        if let (Some(name), Some(s)) = (&node.icon, m.icon_name[n]) {
            placed.texts.push(
                PlacedText::new(name.clone(), pos2(r.center().x, y + s.y / 2.0))
                    .size(0.72)
                    .color(Tone::Muted),
            );
        }
    }
    let mut size = Vec2::ZERO;
    let root = grids[0].as_ref().unwrap();
    size = size.max(root.size + Vec2::splat(MARGIN * 2.0));
    for l in &placed.lines {
        for p in &l.points {
            size = size.max(p.to_vec2() + Vec2::splat(MARGIN));
        }
    }
    for t in &placed.texts {
        let s = measure(&t.text) * t.size;
        size = size.max(t.center.to_vec2() + s / 2.0 + Vec2::splat(MARGIN));
    }
    // Lines that go out past the top or left (stubs): shift everything in.
    let mut min = pos2(f32::INFINITY, f32::INFINITY);
    for l in &placed.lines {
        for p in &l.points {
            min = min.min(*p);
        }
    }
    let shift = Vec2::new(
        (MARGIN - min.x).max(0.0).min(200.0),
        (MARGIN - min.y).max(0.0).min(200.0),
    );
    if shift != Vec2::ZERO && min.x.is_finite() {
        super::paint::translate(&mut placed, shift);
        size += shift;
    }
    placed.size = size;
    super::add_title(&mut placed, a.title.as_deref(), measure);
    placed
}
