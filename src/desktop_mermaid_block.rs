//! Block diagrams (mm-structure slice): `block` and `block-beta`.
//!
//! Blocks flow into rows of `columns N` (all on one row when no columns
//! are given), each as wide as `id:N` columns; `space` and `space:N` leave
//! cells empty; `block:id … end` (and `block:id:N`) nests blocks with their
//! own columns. Every documented shape is drawn (square, round, stadium,
//! subroutine, cylinder, circle, double circle, asymmetric, rhombus,
//! hexagon, parallelograms and trapezoids), block arrows point
//! `right`, `left`, `up`, `down`, `x` (both ways across), `y` (both ways
//! up and down) or a mix such as `x, down`, and links (`-->`, `---`,
//! `-.->`, `==>`, `<-->`, with text as `-- "text" -->` or `-->|text|`) are
//! drawn straight between the blocks' borders. `style`, `classDef` and
//! `class` set fills, strokes, text colours and dashed borders.
//!
//! Layout: every cell of a container is equally wide (the widest block's
//! share decides), each row as tall as its tallest block, and a nested
//! container hands its extra room on to its own cells.
use super::egui::{pos2, Pos2, Rect};
use super::{
    author_paint, clean_label, fail, parse_colors, quote, statements, wrap, BoxKind, Colors,
    Cursor, Paint, ParseError, Placed, PlacedBox, PlacedLine, PlacedShape, PlacedText, ShapeKind,
    Tone, Vec2, MAX_DEPTH, MAX_EDGES, MAX_NODES,
};
use std::collections::HashMap;

const MARGIN: f32 = 14.0;
const GAP: f32 = 16.0;
const PAD: f32 = 12.0;
const MAX_SPAN: usize = 64;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum BShape {
    Square,
    Round,
    Stadium,
    Subroutine,
    Cylinder,
    Circle,
    DoubleCircle,
    Asymmetric,
    Rhombus,
    Hexagon,
    /// `[/text/]`
    LeanRight,
    /// `[\text\]`
    LeanLeft,
    /// `[/text\]`: wider at the bottom.
    Trapezoid,
    /// `[\text/]`: wider at the top.
    TrapezoidTop,
}
/// The ways a block arrow points.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub(crate) struct Points {
    pub right: bool,
    pub left: bool,
    pub up: bool,
    pub down: bool,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Kind {
    Leaf(BShape),
    Arrow(Points),
    Space,
    Composite,
}
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct BBlock {
    pub id: String,
    pub label: String,
    pub kind: Kind,
    /// Columns it spans.
    pub span: usize,
    pub parent: Option<usize>,
    pub children: Vec<usize>,
    /// A container's `columns` (`None`: all on one row).
    pub columns: Option<usize>,
    pub colors: Colors,
    pub dashed: bool,
}
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct BEdge {
    pub from: usize,
    pub to: usize,
    pub label: String,
    pub arrow_end: bool,
    pub arrow_start: bool,
    pub dashed: bool,
    pub thick: bool,
    pub hidden: bool,
}
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Block {
    pub blocks: Vec<BBlock>,
    /// The top level's blocks and its `columns`.
    pub root: Vec<usize>,
    pub columns: Option<usize>,
    pub edges: Vec<BEdge>,
    /// Space between blocks: twice the `block.padding` setting.
    pub gap: f32,
}
impl Block {
    pub(crate) fn summary(&self) -> String {
        let n = self
            .blocks
            .iter()
            .filter(|b| !matches!(b.kind, Kind::Space))
            .count();
        let e = self.edges.iter().filter(|e| !e.hidden).count();
        format!(
            "Block diagram with {n} {} and {e} {}",
            if n == 1 { "block" } else { "blocks" },
            if e == 1 { "link" } else { "links" }
        )
    }
    /// Whether nothing would be drawn.
    pub(crate) fn is_empty(&self) -> bool {
        self.blocks.iter().all(|b| matches!(b.kind, Kind::Space))
    }
}

// ---------------------------------------------------------------- parsing

struct Parser {
    b: Block,
    ids: HashMap<String, usize>,
    /// Open containers: (block, line it opened on).
    stack: Vec<(usize, usize)>,
    class_defs: HashMap<String, (Colors, bool)>,
    styles: Vec<(String, Colors, bool)>,
    class_of: Vec<(String, String)>,
    anon: usize,
}
impl Parser {
    fn container(&self) -> Option<usize> {
        self.stack.last().map(|&(b, _)| b)
    }
    fn push(&mut self, block: BBlock) -> Option<usize> {
        if self.b.blocks.len() >= MAX_NODES {
            return None;
        }
        let i = self.b.blocks.len();
        match block.parent {
            Some(p) => self.b.blocks[p].children.push(i),
            None => self.b.root.push(i),
        }
        if !block.id.is_empty() {
            self.ids.insert(block.id.clone(), i);
        }
        self.b.blocks.push(block);
        Some(i)
    }
    /// A block named in a statement: an existing one (its label and shape
    /// updated when given), or a new one in the current container.
    fn named(&mut self, r: NodeRef) -> Option<usize> {
        if let Some(&i) = self.ids.get(&r.id) {
            if let Some((label, kind)) = r.shape {
                if !matches!(self.b.blocks[i].kind, Kind::Composite) {
                    self.b.blocks[i].label = label;
                    self.b.blocks[i].kind = kind;
                }
            }
            if let Some(span) = r.span {
                self.b.blocks[i].span = span;
            }
            if let Some(c) = r.class {
                self.class_of.push((r.id, c));
            }
            return Some(i);
        }
        let (label, kind) = r
            .shape
            .unwrap_or_else(|| (wrap(&clean_label(&r.id), 24), Kind::Leaf(BShape::Square)));
        if let Some(c) = r.class {
            self.class_of.push((r.id.clone(), c));
        }
        self.push(BBlock {
            id: r.id,
            label,
            kind,
            span: r.span.unwrap_or(1),
            parent: self.container(),
            children: Vec::new(),
            columns: None,
            colors: Colors::default(),
            dashed: false,
        })
    }
}

struct NodeRef {
    id: String,
    shape: Option<(String, Kind)>,
    span: Option<usize>,
    class: Option<String>,
}

fn is_word(rest: &str, word: &str) -> bool {
    rest.starts_with(word)
        && !rest[word.len()..]
            .chars()
            .next()
            .is_some_and(|c| c.is_alphanumeric() || c == '_' || c == '-')
}

fn number(text: &str, no: usize, what: &str) -> Result<usize, ParseError> {
    match text.trim().parse::<usize>() {
        Ok(v) if v >= 1 => Ok(v.min(MAX_SPAN)),
        _ => fail(no, format!("`{}` is not a {what}", quote(text))),
    }
}

/// `:N` after a block, if there.
fn span(c: &mut Cursor<'_>, no: usize) -> Result<Option<usize>, ParseError> {
    let r = c.rest();
    if let Some(after) = r.strip_prefix(':') {
        if after.starts_with(':') {
            return Ok(None);
        }
        let digits: String = after.chars().take_while(|ch| ch.is_ascii_digit()).collect();
        if digits.is_empty() {
            return fail(
                no,
                format!("`:{}` is not a width; write `:2`", quote(after)),
            );
        }
        c.i += 1 + digits.len();
        return Ok(Some(number(&digits, no, "width")?));
    }
    Ok(None)
}

fn directions(text: &str, no: usize) -> Result<Points, ParseError> {
    let mut p = Points::default();
    for d in text.split(',') {
        match d.trim().to_ascii_lowercase().as_str() {
            "right" => p.right = true,
            "left" => p.left = true,
            "up" => p.up = true,
            "down" => p.down = true,
            "x" => (p.left, p.right) = (true, true),
            "y" => (p.up, p.down) = (true, true),
            "" => {}
            other => {
                return fail(
                    no,
                    format!(
                        "`{}` is not an arrow direction (right, left, up, down, x or y)",
                        quote(other)
                    ),
                )
            }
        }
    }
    if p == Points::default() {
        p.right = true;
    }
    Ok(p)
}

/// The text inside a shape: up to the closer, a quoted label may hold it.
fn inside<'a>(body: &'a str, closers: &[&str]) -> Option<(&'a str, usize, usize)> {
    let lead = body.len() - body.trim_start().len();
    let from = if body[lead..].starts_with('"') {
        body[lead + 1..].find('"').map_or(0, |q| lead + q + 2)
    } else {
        0
    };
    let mut best: Option<(usize, usize)> = None;
    for (k, cl) in closers.iter().enumerate() {
        if let Some(p) = body[from..].find(cl) {
            let at = from + p;
            if best.is_none_or(|(b, _)| at < b) {
                best = Some((at, k));
            }
        }
    }
    best.map(|(at, k)| (&body[..at], at, k))
}

/// A block reference: an id with an optional shape, width and class.
fn parse_ref(c: &mut Cursor<'_>, no: usize) -> Result<Option<NodeRef>, ParseError> {
    c.ws();
    let r = c.rest();
    let mut len = r
        .char_indices()
        .find(|(_, ch)| !(ch.is_alphanumeric() || matches!(ch, '_' | '.' | '$')))
        .map_or(r.len(), |(i, _)| i);
    // `-` may be inside an id (`node-1`) but not start a link.
    while r[len..].starts_with('-')
        && r[len + 1..]
            .chars()
            .next()
            .is_some_and(|ch| ch.is_alphanumeric())
    {
        let more = r[len + 1..]
            .char_indices()
            .find(|(_, ch)| !(ch.is_alphanumeric() || *ch == '_'))
            .map_or(r.len() - len - 1, |(i, _)| i);
        len += 1 + more;
    }
    if len == 0 {
        return Ok(None);
    }
    let id = r[..len].to_owned();
    c.i += len;
    let mut out = NodeRef {
        id,
        shape: None,
        span: None,
        class: None,
    };
    out.span = span(c, no)?;
    const SHAPES: [(&str, &[&str], &[BShape]); 12] = [
        ("(((", &[")))"], &[BShape::DoubleCircle]),
        ("((", &["))"], &[BShape::Circle]),
        ("([", &["])"], &[BShape::Stadium]),
        ("[(", &[")]"], &[BShape::Cylinder]),
        ("[[", &["]]"], &[BShape::Subroutine]),
        (
            "[/",
            &["/]", "\\]"],
            &[BShape::LeanRight, BShape::Trapezoid],
        ),
        (
            "[\\",
            &["\\]", "/]"],
            &[BShape::LeanLeft, BShape::TrapezoidTop],
        ),
        ("{{", &["}}"], &[BShape::Hexagon]),
        ("[", &["]"], &[BShape::Square]),
        ("(", &[")"], &[BShape::Round]),
        ("{", &["}"], &[BShape::Rhombus]),
        (">", &["]"], &[BShape::Asymmetric]),
    ];
    if c.rest().starts_with("<[") {
        let body = &c.rest()[2..];
        let Some((text, at, _)) = inside(body, &["]>"]) else {
            return fail(
                no,
                format!("`<[` after `{}` is never closed with `]>`", out.id),
            );
        };
        let label = wrap(&clean_label(text), 24);
        c.i += 2 + at + 2;
        c.ws();
        let dirs = if c.rest().starts_with('(') {
            let Some(close) = c.rest().find(')') else {
                return fail(no, "the arrow's `(` is never closed with `)`");
            };
            let d = directions(&c.rest()[1..close], no)?;
            c.i += close + 1;
            d
        } else {
            Points {
                right: true,
                ..Points::default()
            }
        };
        out.shape = Some((label, Kind::Arrow(dirs)));
    } else {
        for (open, closers, shapes) in SHAPES {
            if !c.rest().starts_with(open) {
                continue;
            }
            let body = &c.rest()[open.len()..];
            let Some((text, at, k)) = inside(body, closers) else {
                return fail(
                    no,
                    format!(
                        "`{open}` after `{}` is never closed with `{}`",
                        out.id, closers[0]
                    ),
                );
            };
            let label = wrap(&clean_label(text), 24);
            c.i += open.len() + at + closers[k].len();
            out.shape = Some((label, Kind::Leaf(shapes[k])));
            break;
        }
    }
    if out.span.is_none() {
        out.span = span(c, no)?;
    }
    if let Some(rest) = c.rest().strip_prefix(":::") {
        let name: String = rest
            .chars()
            .take_while(|ch| ch.is_alphanumeric() || matches!(ch, '_' | '-'))
            .collect();
        c.i += 3 + name.len();
        if !name.is_empty() {
            out.class = Some(name);
        }
    }
    Ok(Some(out))
}

struct Link {
    label: String,
    arrow_end: bool,
    arrow_start: bool,
    dashed: bool,
    thick: bool,
    hidden: bool,
}

/// A link at the cursor (`-->`, `---`, `-.->`, `==>`, `<-->`, `~~~`, with
/// text), or `None` with the cursor left where it was.
fn parse_link(c: &mut Cursor<'_>, no: usize) -> Result<Option<Link>, ParseError> {
    let start = c.i;
    c.ws();
    let arrow_start = c.eat("<");
    let run = |s: &str| {
        s.chars()
            .take_while(|ch| matches!(ch, '-' | '.' | '=' | '~'))
            .count()
    };
    let n = run(c.rest());
    if n < 2 {
        c.i = start;
        return Ok(None);
    }
    let body: String = c.rest()[..n].to_owned();
    c.i += n;
    let mut label = String::new();
    let mut arrow_end = false;
    if c.eat(">") {
        arrow_end = true;
    } else if c.rest().starts_with(['x', 'o'])
        && !c.rest()[1..]
            .chars()
            .next()
            .is_some_and(|ch| ch.is_alphanumeric())
    {
        c.i += 1;
        arrow_end = true;
    } else if (body == "--" || body == "==" || body == "-.") && !arrow_start {
        // Text in the middle: `-- "text" -->`.
        let rest = c.rest();
        let closers = ["-->", "---", "==>", "===", ".->", "-.-", "--x", "--o"];
        let found = closers
            .iter()
            .filter_map(|cl| {
                let from = if rest.trim_start().starts_with('"') {
                    let lead = rest.len() - rest.trim_start().len();
                    rest[lead + 1..].find('"').map_or(0, |q| lead + q + 2)
                } else {
                    0
                };
                rest[from..].find(cl).map(|p| (from + p, *cl))
            })
            .min();
        let Some((at, cl)) = found else {
            return fail(
                no,
                format!("`{body}` is not a link; write `-->` or `-- \"text\" -->`"),
            );
        };
        label = wrap(&clean_label(rest[..at].trim()), 24);
        c.i += at + cl.len();
        arrow_end = cl.ends_with('>') || cl.ends_with('x') || cl.ends_with('o');
        // `--->` and longer.
        while c.eat("-") {}
        if c.eat(">") {
            arrow_end = true;
        }
    }
    c.ws();
    if let Some(r) = c.rest().strip_prefix('|') {
        let Some(end) = r.find('|') else {
            return fail(no, "the link's `|text|` is never closed with `|`");
        };
        label = wrap(&clean_label(&r[..end]), 24);
        c.i += 1 + end + 1;
    }
    Ok(Some(Link {
        label,
        arrow_end,
        arrow_start,
        dashed: body.contains('.'),
        thick: body.contains('='),
        hidden: body.contains('~'),
    }))
}

fn statement(p: &mut Parser, no: usize, st: &str) -> Result<(), ParseError> {
    let t = st.trim();
    if t.is_empty() {
        return Ok(());
    }
    if is_word(t, "style") {
        let rest = t[5..].trim();
        let (id, css) = rest.split_once(char::is_whitespace).unwrap_or((rest, ""));
        p.styles.push((
            id.to_owned(),
            parse_colors(css),
            css.contains("stroke-dasharray"),
        ));
        return Ok(());
    }
    if is_word(t, "classDef") {
        let rest = t[8..].trim();
        let (names, css) = rest.split_once(char::is_whitespace).unwrap_or((rest, ""));
        for name in names.split(',') {
            p.class_defs.insert(
                name.trim().to_owned(),
                (parse_colors(css), css.contains("stroke-dasharray")),
            );
        }
        return Ok(());
    }
    if is_word(t, "class") {
        let rest = t[5..].trim();
        let (ids, name) = rest.rsplit_once(char::is_whitespace).unwrap_or((rest, ""));
        for id in ids.split(',') {
            p.class_of
                .push((id.trim().to_owned(), name.trim().to_owned()));
        }
        return Ok(());
    }
    if is_word(t, "click") || is_word(t, "linkStyle") {
        // Never followed; link styles are not drawn.
        return Ok(());
    }
    let mut c = Cursor { s: t, i: 0 };
    loop {
        c.ws();
        if c.done() {
            return Ok(());
        }
        let r = c.rest();
        if is_word(r, "end") {
            if p.stack.pop().is_none() {
                return fail(no, "this `end` closes no block");
            }
            c.i += 3;
            continue;
        }
        if is_word(r, "columns") {
            c.i += 7;
            c.ws();
            let word: String = c
                .rest()
                .chars()
                .take_while(|ch| !ch.is_whitespace())
                .collect();
            c.i += word.len();
            let cols = if word == "auto" {
                None
            } else {
                Some(number(&word, no, "number of columns")?)
            };
            match p.container() {
                Some(b) => p.b.blocks[b].columns = cols,
                None => p.b.columns = cols,
            }
            continue;
        }
        if is_word(r, "space") {
            c.i += 5;
            let n = span(&mut c, no)?.unwrap_or(1);
            p.push(BBlock {
                id: String::new(),
                label: String::new(),
                kind: Kind::Space,
                span: n,
                parent: p.container(),
                children: Vec::new(),
                columns: None,
                colors: Colors::default(),
                dashed: false,
            });
            continue;
        }
        if r.starts_with("block")
            && (r.len() == 5 || r[5..].starts_with(':') || r[5..].starts_with(char::is_whitespace))
        {
            c.i += 5;
            let mut id = String::new();
            let mut width = None;
            let mut label = String::new();
            if c.eat(":") {
                let name: String = c
                    .rest()
                    .chars()
                    .take_while(|ch| ch.is_alphanumeric() || matches!(ch, '_' | '-' | '.'))
                    .collect();
                c.i += name.len();
                id = name;
                width = span(&mut c, no)?;
                if c.rest().starts_with('[') {
                    if let Some((text, at, _)) = inside(&c.rest()[1..], &["]"]) {
                        label = wrap(&clean_label(text), 30);
                        c.i += 1 + at + 1;
                    }
                }
            }
            if p.stack.len() >= MAX_DEPTH {
                return fail(no, format!("blocks nest at most {MAX_DEPTH} deep"));
            }
            if id.is_empty() {
                p.anon += 1;
                id = format!("\u{1}block{}", p.anon);
            }
            let Some(i) = p.push(BBlock {
                id,
                label,
                kind: Kind::Composite,
                span: width.unwrap_or(1),
                parent: p.container(),
                children: Vec::new(),
                columns: None,
                colors: Colors::default(),
                dashed: false,
            }) else {
                return Ok(());
            };
            p.stack.push((i, no));
            continue;
        }
        let Some(first) = parse_ref(&mut c, no)? else {
            return fail(
                no,
                format!("`{}` is not a block, a link or a keyword", quote(c.rest())),
            );
        };
        let Some(mut from) = p.named(first) else {
            return Ok(());
        };
        while let Some(link) = parse_link(&mut c, no)? {
            let Some(next) = parse_ref(&mut c, no)? else {
                return fail(no, "a link needs a block after it");
            };
            let Some(to) = p.named(next) else {
                return Ok(());
            };
            if p.b.edges.len() < MAX_EDGES {
                p.b.edges.push(BEdge {
                    from,
                    to,
                    label: link.label,
                    arrow_end: link.arrow_end,
                    arrow_start: link.arrow_start,
                    dashed: link.dashed,
                    thick: link.thick,
                    hidden: link.hidden,
                });
            }
            from = to;
        }
        let r = c.rest().trim_start();
        if !r.is_empty() && !r.starts_with(|ch: char| ch.is_alphanumeric() || ch == '_') {
            return fail(
                no,
                format!("`{}` is not a block, a link or a keyword", quote(r)),
            );
        }
    }
}

/// `top`'s colours where it has them, `base`'s elsewhere.
fn over(base: Colors, top: Colors) -> Colors {
    Colors {
        fill: top.fill.or(base.fill),
        stroke: top.stroke.or(base.stroke),
        color: top.color.or(base.color),
    }
}

pub(crate) fn parse(lines: &[(usize, &str)]) -> Result<Block, ParseError> {
    let mut p = Parser {
        b: Block {
            blocks: Vec::new(),
            root: Vec::new(),
            columns: None,
            edges: Vec::new(),
            gap: super::reading_config(|c| {
                c.number(&["block.padding"])
                    .filter(|v| *v >= 0.0)
                    .map_or(GAP, |v| (v * 2.0).clamp(4.0, 120.0))
            }),
        },
        ids: HashMap::new(),
        stack: Vec::new(),
        class_defs: HashMap::new(),
        styles: Vec::new(),
        class_of: Vec::new(),
        anon: 0,
    };
    for &(no, line) in lines {
        let t = line.trim();
        if t.is_empty() || t.starts_with("%%") {
            continue;
        }
        for st in statements(t) {
            statement(&mut p, no, st)?;
        }
    }
    if let Some(&(_, no)) = p.stack.last() {
        return fail(no, "this `block` is never closed with `end`");
    }
    // Classes first, then `style`, which wins.
    for (id, name) in std::mem::take(&mut p.class_of) {
        if let (Some(&i), Some(&(colors, dashed))) = (p.ids.get(&id), p.class_defs.get(&name)) {
            let b = &mut p.b.blocks[i];
            b.colors = over(b.colors, colors);
            b.dashed |= dashed;
        }
    }
    for (id, colors, dashed) in std::mem::take(&mut p.styles) {
        if let Some(&i) = p.ids.get(&id) {
            let b = &mut p.b.blocks[i];
            b.colors = over(b.colors, colors);
            b.dashed |= dashed;
        }
    }
    Ok(p.b)
}

// ---------------------------------------------------------------- layout

fn leaf_size(kind: Kind, text: Vec2) -> Vec2 {
    let (w, h) = (text.x.max(10.0), text.y.max(16.0));
    let s = match kind {
        Kind::Leaf(shape) => match shape {
            BShape::Square | BShape::Round => Vec2::new(w + 32.0, h + 22.0),
            BShape::Stadium => Vec2::new(w + 44.0, h + 22.0),
            BShape::Subroutine => Vec2::new(w + 48.0, h + 22.0),
            BShape::Cylinder => Vec2::new(w + 32.0, h + 38.0),
            BShape::Circle => Vec2::splat(w.max(h) + 30.0),
            BShape::DoubleCircle => Vec2::splat(w.max(h) + 42.0),
            BShape::Asymmetric => Vec2::new(w + 44.0, h + 22.0),
            BShape::Rhombus => Vec2::new(w * 1.5 + 36.0, h * 1.5 + 30.0),
            BShape::Hexagon => Vec2::new(w + 52.0, h + 22.0),
            BShape::LeanRight | BShape::LeanLeft | BShape::Trapezoid | BShape::TrapezoidTop => {
                Vec2::new(w + 56.0, h + 22.0)
            }
        },
        Kind::Arrow(p) => match (p.left || p.right, p.up || p.down) {
            (true, false) => Vec2::new(w + 64.0, h + 36.0),
            (false, true) => Vec2::new(w + 40.0, h + 64.0),
            _ => Vec2::new(w + 130.0, h + 110.0),
        },
        Kind::Space => Vec2::new(24.0, 24.0),
        Kind::Composite => Vec2::ZERO,
    };
    s.max(Vec2::new(56.0, 40.0))
}

/// Cells of a container: (row, first column, columns spanned), and the
/// number of columns and rows.
fn cells(
    b: &Block,
    children: &[usize],
    columns: Option<usize>,
) -> (Vec<(usize, usize, usize)>, usize, usize) {
    let cols = columns
        .unwrap_or_else(|| {
            children
                .iter()
                .map(|&c| b.blocks[c].span.max(1))
                .sum::<usize>()
        })
        .clamp(1, MAX_SPAN * 4);
    let mut out = Vec::with_capacity(children.len());
    let (mut row, mut col) = (0usize, 0usize);
    for &c in children {
        let span = b.blocks[c].span.clamp(1, cols);
        if col + span > cols {
            row += 1;
            col = 0;
        }
        out.push((row, col, span));
        col += span;
    }
    let rows = if children.is_empty() { 0 } else { row + 1 };
    (out, cols, rows)
}

struct Sizer<'a> {
    b: &'a Block,
    texts: Vec<Vec2>,
    natural: Vec<Vec2>,
    /// Space between cells, across and down.
    gap: Vec2,
}
impl Sizer<'_> {
    fn title(&self, i: usize) -> f32 {
        if self.b.blocks[i].label.trim().is_empty() {
            0.0
        } else {
            self.texts[i].y + 6.0
        }
    }
    /// A container's cell width and row heights, from its blocks.
    fn grid(&self, children: &[usize], columns: Option<usize>) -> (f32, Vec<f32>, usize) {
        let (cells, cols, rows) = cells(self.b, children, columns);
        let mut unit: f32 = 0.0;
        let mut heights = vec![0f32; rows];
        for (k, &c) in children.iter().enumerate() {
            let (row, _, span) = cells[k];
            let s = self.natural[c];
            unit = unit.max((s.x - self.gap.x * (span - 1) as f32) / span as f32);
            heights[row] = heights[row].max(s.y);
        }
        (unit, heights, cols)
    }
    fn extent(&self, unit: f32, heights: &[f32], cols: usize) -> Vec2 {
        Vec2::new(
            unit * cols as f32 + self.gap.x * cols.saturating_sub(1) as f32,
            heights.iter().sum::<f32>() + self.gap.y * heights.len().saturating_sub(1) as f32,
        )
    }
    fn measure_all(&mut self, order: &[usize]) {
        // Deepest first, so a container's children are sized before it.
        for &i in order.iter().rev() {
            let blk = &self.b.blocks[i];
            self.natural[i] = if matches!(blk.kind, Kind::Composite) {
                let (unit, heights, cols) = self.grid(&blk.children, blk.columns);
                let e = self.extent(unit, &heights, cols);
                Vec2::new(
                    (e.x + PAD * 2.0).max(self.texts[i].x + PAD * 2.0).max(40.0),
                    e.y + PAD * 2.0 + self.title(i),
                )
            } else {
                leaf_size(blk.kind, self.texts[i])
            };
        }
    }
}

/// Put a container's cells into `inner` (its content box).
fn place(
    s: &Sizer<'_>,
    children: &[usize],
    columns: Option<usize>,
    inner: Rect,
    out: &mut Vec<Rect>,
    depth: usize,
) {
    if children.is_empty() || depth > MAX_DEPTH + 1 {
        return;
    }
    let (cells, cols, rows) = cells(s.b, children, columns);
    let (_, mut heights, _) = s.grid(children, columns);
    let unit = ((inner.width() - s.gap.x * (cols - 1) as f32) / cols as f32).max(1.0);
    let natural_h = heights.iter().sum::<f32>() + s.gap.y * rows.saturating_sub(1) as f32;
    let extra = (inner.height() - natural_h).max(0.0) / rows.max(1) as f32;
    heights.iter_mut().for_each(|h| *h += extra);
    let mut tops = vec![inner.top(); rows];
    for r in 1..rows {
        tops[r] = tops[r - 1] + heights[r - 1] + s.gap.y;
    }
    for (k, &c) in children.iter().enumerate() {
        let (row, col, span) = cells[k];
        let x = inner.left() + col as f32 * (unit + s.gap.x);
        let w = unit * span as f32 + s.gap.x * (span - 1) as f32;
        let cell = Rect::from_min_size(pos2(x, tops[row]), Vec2::new(w, heights[row]));
        let blk = &s.b.blocks[c];
        let natural = s.natural[c];
        out[c] = match blk.kind {
            Kind::Leaf(BShape::Circle | BShape::DoubleCircle) => {
                let d = natural.x.min(cell.width()).min(cell.height());
                Rect::from_center_size(cell.center(), Vec2::splat(d))
            }
            // Arrows keep their thickness and stretch along the way they
            // point.
            Kind::Arrow(p) => match (p.left || p.right, p.up || p.down) {
                (true, false) => Rect::from_center_size(
                    cell.center(),
                    Vec2::new(cell.width(), natural.y.min(cell.height())),
                ),
                (false, true) => Rect::from_center_size(
                    cell.center(),
                    Vec2::new(natural.x.min(cell.width()), cell.height()),
                ),
                _ => cell,
            },
            _ => cell,
        };
        if matches!(blk.kind, Kind::Composite) {
            let content = Rect::from_min_max(
                cell.min + Vec2::new(PAD, PAD + s.title(c)),
                cell.max - Vec2::splat(PAD),
            );
            place(s, &blk.children, blk.columns, content, out, depth + 1);
        }
    }
}

/// Whether `p` is inside a block's shape.
fn within(shape: Kind, r: Rect, p: Pos2) -> bool {
    if !r.expand(0.01).contains(p) {
        return false;
    }
    let c = r.center();
    let (hw, hh) = (r.width() / 2.0, r.height() / 2.0);
    let (dx, dy) = ((p.x - c.x).abs(), (p.y - c.y).abs());
    match shape {
        Kind::Leaf(BShape::Circle | BShape::DoubleCircle) => {
            let rad = hw.min(hh);
            dx * dx + dy * dy <= rad * rad
        }
        Kind::Leaf(BShape::Rhombus) => dx / hw.max(1e-3) + dy / hh.max(1e-3) <= 1.0,
        Kind::Leaf(BShape::Hexagon) => {
            let k = (hh * 0.8).min(hw * 0.4).max(1e-3);
            dx <= hw - k + k * (1.0 - dy / hh.max(1e-3))
        }
        _ => true,
    }
}

/// Where a ray from `from` (inside the shape) along `dir` leaves it.
fn exit(shape: Kind, r: Rect, from: Pos2, dir: Vec2) -> Pos2 {
    let d = if dir.length_sq() < 1e-9 {
        Vec2::X
    } else {
        dir.normalized()
    };
    let far = r.width() + r.height() + 2.0;
    let (mut lo, mut hi) = (0.0f32, far);
    for _ in 0..24 {
        let mid = (lo + hi) / 2.0;
        if within(shape, r, from + d * mid) {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    from + d * lo
}

/// Whether an upright or level segment runs through any of `rects`.
fn blocked(p: Pos2, q: Pos2, rects: &[Rect]) -> bool {
    let seg = Rect::from_two_pos(p, q).expand(1.0);
    rects.iter().any(|r| r.shrink(1.0).intersects(seg))
}
/// Lines already drawn, by the row or column they run along, so later
/// links keep off them where they can.
#[derive(Default)]
struct Occupied {
    level: HashMap<i32, Vec<(f32, f32)>>,
    upright: HashMap<i32, Vec<(f32, f32)>>,
}
impl Occupied {
    fn add(&mut self, points: &[Pos2]) {
        for w in points.windows(2) {
            let (p, q) = (w[0], w[1]);
            if (p.y - q.y).abs() < 0.5 {
                self.level
                    .entry(p.y.round() as i32)
                    .or_default()
                    .push((p.x.min(q.x), p.x.max(q.x)));
            } else if (p.x - q.x).abs() < 0.5 {
                self.upright
                    .entry(p.x.round() as i32)
                    .or_default()
                    .push((p.y.min(q.y), p.y.max(q.y)));
            }
        }
    }
    /// Whether `p` lies on a line already drawn.
    fn on_line(&self, p: Pos2) -> bool {
        let near = |map: &HashMap<i32, Vec<(f32, f32)>>, at: f32, along: f32| {
            let k = at.round() as i32;
            (k - 1..=k + 1).any(|k| {
                map.get(&k)
                    .is_some_and(|v| v.iter().any(|&(a, b)| along >= a - 1.0 && along <= b + 1.0))
            })
        };
        near(&self.level, p.y, p.x) || near(&self.upright, p.x, p.y)
    }
    /// Whether a level or upright step runs along a line already drawn.
    fn shared(&self, p: Pos2, q: Pos2) -> bool {
        let (map, at, lo, hi) = if (p.y - q.y).abs() < 0.5 {
            (&self.level, p.y, p.x.min(q.x), p.x.max(q.x))
        } else {
            (&self.upright, p.x, p.y.min(q.y), p.y.max(q.y))
        };
        let k = at.round() as i32;
        (k - 2..=k + 2).any(|k| {
            map.get(&k)
                .is_some_and(|v| v.iter().any(|&(a, b)| a.max(lo) + 1.0 < b.min(hi)))
        })
    }
}

/// A link's line between two blocks: level when they share rows, upright
/// when they share columns, otherwise a right-angled elbow; any of these
/// only if it misses every other block. Failing that, a right-angled
/// route around them on the grid (`grid_route`); a straight line between
/// the centres when even that cannot be found within its budget.
fn route(
    ka: Kind,
    a: Rect,
    kb: Kind,
    b: Rect,
    ctx: &RouteCtx<'_>,
    budget: &mut usize,
) -> Option<(Vec<Pos2>, bool)> {
    let others = ctx.others;
    // A candidate line: clear of other blocks and of lines already drawn.
    let free = |p: Pos2, q: Pos2| !blocked(p, q, others) && !ctx.occupied.shared(p, q);
    if a.intersects(b) {
        return None;
    }
    let boxy = |k: Kind| {
        !matches!(
            k,
            Kind::Leaf(BShape::Circle | BShape::DoubleCircle | BShape::Rhombus | BShape::Hexagon)
        )
    };
    let (lo_y, hi_y) = (a.top().max(b.top()), a.bottom().min(b.bottom()));
    let (lo_x, hi_x) = (a.left().max(b.left()), a.right().min(b.right()));
    if hi_y - lo_y > 8.0 {
        let mut y = (lo_y + hi_y) / 2.0;
        for (k, r) in [(ka, a), (kb, b)] {
            if !boxy(k) && r.center().y >= lo_y && r.center().y <= hi_y {
                y = r.center().y;
            }
        }
        let dir = Vec2::new((b.center().x - a.center().x).signum(), 0.0);
        let p = exit(ka, a, pos2(a.center().x, y), dir);
        let q = exit(kb, b, pos2(b.center().x, y), -dir);
        if free(p, q) {
            return Some((vec![p, q], false));
        }
    } else if hi_x - lo_x > 8.0 {
        let mut x = (lo_x + hi_x) / 2.0;
        for (k, r) in [(ka, a), (kb, b)] {
            if !boxy(k) && r.center().x >= lo_x && r.center().x <= hi_x {
                x = r.center().x;
            }
        }
        let dir = Vec2::new(0.0, (b.center().y - a.center().y).signum());
        let p = exit(ka, a, pos2(x, a.center().y), dir);
        let q = exit(kb, b, pos2(x, b.center().y), -dir);
        if free(p, q) {
            return Some((vec![p, q], false));
        }
    } else {
        let (ca, cb) = (a.center(), b.center());
        let sx = (cb.x - ca.x).signum();
        let sy = (cb.y - ca.y).signum();
        // Across first, then up or down; or the other way round.
        for across_first in [true, false] {
            let corner = if across_first {
                pos2(cb.x, ca.y)
            } else {
                pos2(ca.x, cb.y)
            };
            if a.expand(4.0).contains(corner) || b.expand(4.0).contains(corner) {
                continue;
            }
            let (p, q) = if across_first {
                (
                    exit(ka, a, ca, Vec2::new(sx, 0.0)),
                    exit(kb, b, cb, Vec2::new(0.0, -sy)),
                )
            } else {
                (
                    exit(ka, a, ca, Vec2::new(0.0, sy)),
                    exit(kb, b, cb, Vec2::new(-sx, 0.0)),
                )
            };
            if free(p, corner) && free(corner, q) {
                return Some((vec![p, corner, q], false));
            }
        }
    }
    if let Some(path) = grid_route(ka, a, kb, b, ctx, budget) {
        return Some((path, true));
    }
    let (ca, cb) = (a.center(), b.center());
    let p = exit(ka, a, ca, cb - ca);
    let q = exit(kb, b, cb, ca - cb);
    Some((vec![p, q], true))
}

/// What a route needs besides its two ends: the blocks to keep off, the
/// space to keep, lines already drawn, and extra cost for each of the two
/// ends' sides (right, down, left, up) that other links already use.
struct RouteCtx<'a> {
    others: &'a [Rect],
    clear: f32,
    occupied: &'a Occupied,
    from_sides: [f32; 4],
    to_sides: [f32; 4],
}

/// A right-angled route from a side of `a` to a side of `b` that keeps
/// `clear` away from every block in `others` (and from `a` and `b`
/// themselves), on the grid of lines through the blocks' borders (moved
/// out by `clear`), their centres and their sides' stubs. The cheapest by
/// length and turns (A*); `budget` bounds the work over all links.
fn grid_route(
    ka: Kind,
    a: Rect,
    kb: Kind,
    b: Rect,
    ctx: &RouteCtx<'_>,
    budget: &mut usize,
) -> Option<Vec<Pos2>> {
    const BEND: f32 = 28.0;
    /// Running along a line another link already takes.
    const SHARED: f32 = 220.0;
    /// Turning on another link's line (it would read as a junction), and
    /// crossing one.
    const TURN_ON: f32 = 160.0;
    const CROSS: f32 = 10.0;
    /// Running toward another block along its centre line, just beside it
    /// (it would look as if the line went into that block).
    const AIM: f32 = 140.0;
    let (others, clear) = (ctx.others, ctx.clear);
    const MAX_LINES: usize = 160;
    const DIRS: [Vec2; 4] = [
        Vec2::X,
        Vec2::Y,
        Vec2 { x: -1.0, y: 0.0 },
        Vec2 { x: 0.0, y: -1.0 },
    ];
    if *budget == 0 {
        return None;
    }
    // Each side's point on the shape and the stub just off it.
    let ports = |k: Kind, r: Rect| -> Vec<(Pos2, Pos2, usize)> {
        DIRS.iter()
            .enumerate()
            .map(|(d, &dir)| {
                let p = exit(k, r, r.center(), dir);
                (p, p + dir * clear, d)
            })
            .collect()
    };
    let (from, to) = (ports(ka, a), ports(kb, b));
    for window_pad in [90.0, f32::INFINITY] {
        let window = if window_pad.is_finite() {
            a.union(b).expand(window_pad)
        } else {
            others
                .iter()
                .fold(a.union(b), |w, r| w.union(*r))
                .expand(clear * 2.0 + 20.0)
        };
        let obstacles: Vec<Rect> = others
            .iter()
            .copied()
            .filter(|r| r.intersects(window))
            .chain([a, b])
            .collect();
        let mut xs: Vec<f32> = vec![window.left(), window.right()];
        let mut ys: Vec<f32> = vec![window.top(), window.bottom()];
        for r in &obstacles {
            xs.extend([r.left() - clear, r.right() + clear, r.center().x]);
            ys.extend([r.top() - clear, r.bottom() + clear, r.center().y]);
        }
        for &(_, stub, _) in from.iter().chain(&to) {
            xs.push(stub.x);
            ys.push(stub.y);
        }
        let tidy = |v: &mut Vec<f32>| {
            v.retain(|x| x.is_finite());
            v.sort_by(|p, q| p.total_cmp(q));
            v.dedup_by(|p, q| (*p - *q).abs() < 0.5);
        };
        tidy(&mut xs);
        tidy(&mut ys);
        // The middle of each wide gap is a channel too.
        let middles = |v: &[f32]| -> Vec<f32> {
            v.windows(2)
                .filter(|w| w[1] - w[0] > clear * 3.0)
                .map(|w| (w[0] + w[1]) / 2.0)
                .collect()
        };
        let (mx, my) = (middles(&xs), middles(&ys));
        xs.extend(mx);
        ys.extend(my);
        tidy(&mut xs);
        tidy(&mut ys);
        if xs.len() > MAX_LINES || ys.len() > MAX_LINES {
            if window_pad.is_finite() {
                continue;
            }
            return None;
        }
        let (nx, ny) = (xs.len(), ys.len());
        let at = |i: usize, j: usize| pos2(xs[i], ys[j]);
        let index = |v: &[f32], x: f32| v.iter().position(|y| (y - x).abs() < 0.5);
        // What the obstacles cover: points, and segments to the right and
        // down from each point.
        let mut point_blocked = vec![false; nx * ny];
        let mut right_blocked = vec![false; nx * ny];
        let mut down_blocked = vec![false; nx * ny];
        for r in &obstacles {
            let grown = r.expand(clear - 0.5);
            let i0 = xs.partition_point(|&x| x <= grown.left() - clear);
            let i1 = xs.partition_point(|&x| x < grown.right() + clear);
            let j0 = ys.partition_point(|&y| y <= grown.top() - clear);
            let j1 = ys.partition_point(|&y| y < grown.bottom() + clear);
            for i in i0..i1.min(nx) {
                for j in j0..j1.min(ny) {
                    let k = j * nx + i;
                    if grown.contains(at(i, j)) {
                        point_blocked[k] = true;
                    }
                    if i + 1 < nx && grown.contains(pos2((xs[i] + xs[i + 1]) / 2.0, ys[j])) {
                        right_blocked[k] = true;
                    }
                    if j + 1 < ny && grown.contains(pos2(xs[i], (ys[j] + ys[j + 1]) / 2.0)) {
                        down_blocked[k] = true;
                    }
                }
            }
        }
        // Other blocks' centre lines, by row and column, with the stretch
        // beside each block where a line would seem to go into it.
        let mut aim_level: HashMap<i32, Vec<(f32, f32, f32, f32)>> = HashMap::new();
        let mut aim_upright: HashMap<i32, Vec<(f32, f32, f32, f32)>> = HashMap::new();
        for r in others.iter().filter(|r| r.intersects(window)) {
            let reach = clear * 3.0;
            aim_level
                .entry(r.center().y.round() as i32)
                .or_default()
                .push((r.left() - reach, r.left(), r.right(), r.right() + reach));
            aim_upright
                .entry(r.center().x.round() as i32)
                .or_default()
                .push((r.top() - reach, r.top(), r.bottom(), r.bottom() + reach));
        }
        let aims = |u: Pos2, v: Pos2| -> bool {
            let (map, at, lo, hi) = if (u.y - v.y).abs() < 0.5 {
                (&aim_level, u.y, u.x.min(v.x), u.x.max(v.x))
            } else {
                (&aim_upright, u.x, u.y.min(v.y), u.y.max(v.y))
            };
            map.get(&(at.round() as i32)).is_some_and(|spans| {
                spans.iter().any(|&(a0, a1, b0, b1)| {
                    (lo < a1 && hi > a0 + 0.5) || (lo < b1 - 0.5 && hi > b0)
                })
            })
        };
        // States: grid point and the way it was entered.
        let state = |i: usize, j: usize, d: usize| (j * nx + i) * 4 + d;
        let mut cost = vec![f32::INFINITY; nx * ny * 4];
        let mut prev = vec![usize::MAX; nx * ny * 4];
        let mut heap: std::collections::BinaryHeap<(std::cmp::Reverse<u64>, usize)> =
            std::collections::BinaryHeap::new();
        let goals: Vec<(usize, usize, usize, Pos2)> = to
            .iter()
            .filter_map(|&(p, stub, d)| Some((index(&xs, stub.x)?, index(&ys, stub.y)?, d, p)))
            .collect();
        let guess = |i: usize, j: usize| {
            goals
                .iter()
                .map(|&(gi, gj, ..)| (xs[i] - xs[gi]).abs() + (ys[j] - ys[gj]).abs())
                .fold(f32::INFINITY, f32::min)
        };
        let key = |c: f32| std::cmp::Reverse((c.max(0.0) * 16.0) as u64);
        for &(p, stub, d) in &from {
            let (Some(i), Some(j)) = (index(&xs, stub.x), index(&ys, stub.y)) else {
                continue;
            };
            if point_blocked[j * nx + i] {
                continue;
            }
            let s = state(i, j, d);
            let c0 = (stub - p).length() + ctx.from_sides[d];
            if c0 < cost[s] {
                cost[s] = c0;
                heap.push((key(c0 + guess(i, j)), s));
            }
        }
        let mut found: Option<(usize, Pos2)> = None;
        let mut best = f32::INFINITY;
        while let Some((_, s)) = heap.pop() {
            if *budget == 0 {
                return None;
            }
            *budget -= 1;
            let (cell, d) = (s / 4, s % 4);
            let (i, j) = (cell % nx, cell / nx);
            let c = cost[s];
            if c + guess(i, j) >= best {
                break;
            }
            for &(gi, gj, gd, p) in &goals {
                if (gi, gj) == (i, j) {
                    // Into the target against its side's outward way.
                    let into = (gd + 2) % 4;
                    let total = c
                        + (at(i, j) - p).length()
                        + if d == into { 0.0 } else { BEND }
                        + ctx.to_sides[gd];
                    if total < best {
                        best = total;
                        found = Some((s, p));
                    }
                }
            }
            for nd in 0..4 {
                if nd == (d + 2) % 4 {
                    continue;
                }
                let (ni, nj, open) = match nd {
                    0 if i + 1 < nx => (i + 1, j, !right_blocked[j * nx + i]),
                    1 if j + 1 < ny => (i, j + 1, !down_blocked[j * nx + i]),
                    2 if i > 0 => (i - 1, j, !right_blocked[j * nx + i - 1]),
                    3 if j > 0 => (i, j - 1, !down_blocked[(j - 1) * nx + i]),
                    _ => continue,
                };
                if !open || point_blocked[nj * nx + ni] {
                    continue;
                }
                let (u, v) = (at(i, j), at(ni, nj));
                let turn = nd != d;
                let step = (v - u).length()
                    + if turn { BEND } else { 0.0 }
                    + if ctx.occupied.shared(u, v) {
                        SHARED
                    } else {
                        0.0
                    }
                    + if turn && ctx.occupied.on_line(u) {
                        TURN_ON
                    } else {
                        0.0
                    }
                    + if ctx.occupied.on_line(v) { CROSS } else { 0.0 }
                    + if aims(u, v) { AIM } else { 0.0 };
                let t = state(ni, nj, nd);
                if c + step < cost[t] {
                    cost[t] = c + step;
                    prev[t] = s;
                    heap.push((key(c + step + guess(ni, nj)), t));
                }
            }
        }
        let Some((end, p_to)) = found else {
            continue;
        };
        let mut cells = vec![end];
        let mut s = end;
        while prev[s] != usize::MAX && cells.len() < nx * ny * 4 {
            s = prev[s];
            cells.push(s);
        }
        cells.reverse();
        let first = cells[0];
        let (fi, fj, fd) = ((first / 4) % nx, (first / 4) / nx, first % 4);
        let start = from
            .iter()
            .find(|(_, stub, d)| {
                *d == fd && (stub.x - xs[fi]).abs() < 0.5 && (stub.y - ys[fj]).abs() < 0.5
            })
            .map(|(p, ..)| *p)?;
        let mut path = vec![start];
        path.extend(cells.iter().map(|&s| at((s / 4) % nx, (s / 4) / nx)));
        path.push(p_to);
        // Drop points in the middle of straight runs.
        let mut clean: Vec<Pos2> = Vec::with_capacity(path.len());
        for q in path {
            if clean
                .last()
                .is_some_and(|l: &Pos2| (*l - q).length_sq() < 0.01)
            {
                continue;
            }
            if clean.len() >= 2 {
                let (u, v) = (clean[clean.len() - 2], clean[clean.len() - 1]);
                let cross = (v - u).x * (q - v).y - (v - u).y * (q - v).x;
                if cross.abs() < 0.01 && (v - u).dot(q - v) >= 0.0 {
                    clean.pop();
                }
            }
            clean.push(q);
        }
        return Some(clean);
    }
    None
}

/// The point `t` of the way along a line.
fn along(points: &[Pos2], t: f32) -> Pos2 {
    let total: f32 = points.windows(2).map(|w| (w[1] - w[0]).length()).sum();
    let mut left = total * t.clamp(0.0, 1.0);
    for w in points.windows(2) {
        let d = (w[1] - w[0]).length();
        if d >= left && d > 0.0 {
            return w[0] + (w[1] - w[0]) * (left / d);
        }
        left -= d;
    }
    points[points.len() - 1]
}

/// An arrow block's half thickness across and down: room for its label.
fn arrow_body(r: Rect, p: Points, text: Vec2) -> Vec2 {
    let cross = (p.left || p.right) && (p.up || p.down);
    // At least a comfortable thickness when there is no label.
    Vec2::new(
        (text.x / 2.0 + if cross { 4.0 } else { 8.0 })
            .max(14.0)
            .min(r.width() / 2.0 - 12.0)
            .max(4.0),
        (text.y / 2.0 + 6.0)
            .max(12.0)
            .min(r.height() / 2.0 - 12.0)
            .max(4.0),
    )
}

/// An arrow block's filled pieces (each convex) and its outlines.
fn arrow_parts(r: Rect, p: Points, text: Vec2) -> (Vec<Vec<Pos2>>, Vec<Vec<Pos2>>) {
    let c = r.center();
    let (hw, hh) = (r.width() / 2.0, r.height() / 2.0);
    let across = p.left || p.right;
    let along = p.up || p.down;
    let body = arrow_body(r, p, text);
    let (mut fills, mut outlines) = (Vec::new(), Vec::new());
    if across {
        let bh = body.y;
        let head = (bh + 12.0).min(hh);
        let hl = (head * 1.1).min(hw * 0.45);
        let (l, rt) = (r.left(), r.right());
        let (x0, x1) = (
            if p.left { l + hl } else { l },
            if p.right { rt - hl } else { rt },
        );
        fills.push(vec![
            pos2(x0 - 0.5, c.y - bh),
            pos2(x1 + 0.5, c.y - bh),
            pos2(x1 + 0.5, c.y + bh),
            pos2(x0 - 0.5, c.y + bh),
        ]);
        if p.right {
            fills.push(vec![
                pos2(x1, c.y - head),
                pos2(rt, c.y),
                pos2(x1, c.y + head),
            ]);
        }
        if p.left {
            fills.push(vec![
                pos2(x0, c.y - head),
                pos2(x0, c.y + head),
                pos2(l, c.y),
            ]);
        }
        let mut o = Vec::new();
        if p.left {
            o.extend([pos2(l, c.y), pos2(x0, c.y - head), pos2(x0, c.y - bh)]);
        } else {
            o.push(pos2(l, c.y - bh));
        }
        if p.right {
            o.extend([
                pos2(x1, c.y - bh),
                pos2(x1, c.y - head),
                pos2(rt, c.y),
                pos2(x1, c.y + head),
                pos2(x1, c.y + bh),
            ]);
        } else {
            o.extend([pos2(rt, c.y - bh), pos2(rt, c.y + bh)]);
        }
        if p.left {
            o.extend([pos2(x0, c.y + bh), pos2(x0, c.y + head)]);
        } else {
            o.push(pos2(l, c.y + bh));
        }
        outlines.push(o);
    }
    if along {
        let bw = body.x;
        let head = (bw + 12.0).min(hw);
        let hl = (head * 1.1).min(hh * 0.45);
        let (t, b) = (r.top(), r.bottom());
        let (y0, y1) = (
            if p.up { t + hl } else { t },
            if p.down { b - hl } else { b },
        );
        fills.push(vec![
            pos2(c.x - bw, y0 - 0.5),
            pos2(c.x + bw, y0 - 0.5),
            pos2(c.x + bw, y1 + 0.5),
            pos2(c.x - bw, y1 + 0.5),
        ]);
        if p.down {
            fills.push(vec![
                pos2(c.x - head, y1),
                pos2(c.x + head, y1),
                pos2(c.x, b),
            ]);
        }
        if p.up {
            fills.push(vec![
                pos2(c.x, t),
                pos2(c.x + head, y0),
                pos2(c.x - head, y0),
            ]);
        }
        let mut o = Vec::new();
        if p.up {
            o.extend([pos2(c.x, t), pos2(c.x + head, y0), pos2(c.x + bw, y0)]);
        } else {
            o.push(pos2(c.x + bw, t));
        }
        if p.down {
            o.extend([
                pos2(c.x + bw, y1),
                pos2(c.x + head, y1),
                pos2(c.x, b),
                pos2(c.x - head, y1),
                pos2(c.x - bw, y1),
            ]);
        } else {
            o.extend([pos2(c.x + bw, b), pos2(c.x - bw, b)]);
        }
        if p.up {
            o.extend([pos2(c.x - bw, y0), pos2(c.x - head, y0)]);
        } else {
            o.push(pos2(c.x - bw, t));
        }
        outlines.push(o);
    }
    (fills, outlines)
}

fn shape_marks(
    kind: Kind,
    r: Rect,
    text: Vec2,
    fill: Tone,
    stroke: Tone,
    dashed: bool,
    out: &mut Vec<PlacedShape>,
) {
    let mark = |k: ShapeKind| {
        let s = PlacedShape::new(k).fill(fill).stroke(stroke, 1.3);
        if dashed {
            s.dashed()
        } else {
            s
        }
    };
    let line = |pts: Vec<Pos2>| PlacedShape::new(ShapeKind::Polyline(pts)).stroke(stroke, 1.3);
    let (l, rt, t, b) = (r.left(), r.right(), r.top(), r.bottom());
    let c = r.center();
    // How far slanted sides lean in.
    let k = (r.height() * 0.35).min(r.width() / 5.0).min(22.0);
    let poly = |pts: Vec<Pos2>| mark(ShapeKind::Polygon(pts));
    match kind {
        Kind::Space | Kind::Composite => {}
        Kind::Arrow(p) => {
            let (fills, outlines) = arrow_parts(r, p, text);
            for f in fills {
                out.push(PlacedShape::new(ShapeKind::Polygon(f)).fill(fill));
            }
            for o in &outlines {
                let s = PlacedShape::new(ShapeKind::Polygon(o.clone())).stroke(stroke, 1.3);
                out.push(if dashed { s.dashed() } else { s });
            }
            if outlines.len() == 2 {
                // Hide the outlines where the two bars cross.
                let Vec2 { x: bw, y: bh } = arrow_body(r, p, text);
                for (x, y) in [(bw - 0.9, bh + 0.9), (bw + 0.9, bh - 0.9)] {
                    out.push(
                        PlacedShape::new(ShapeKind::Rect {
                            rect: Rect::from_center_size(c, Vec2::new(2.0 * x, 2.0 * y)),
                            radius: 0.0,
                        })
                        .fill(fill),
                    );
                }
            }
        }
        Kind::Leaf(shape) => match shape {
            BShape::Square => out.push(mark(ShapeKind::Rect {
                rect: r,
                radius: 2.0,
            })),
            BShape::Round => out.push(mark(ShapeKind::Rect {
                rect: r,
                radius: 9.0,
            })),
            BShape::Stadium => out.push(mark(ShapeKind::Rect {
                rect: r,
                radius: r.height() / 2.0,
            })),
            BShape::Subroutine => {
                out.push(mark(ShapeKind::Rect {
                    rect: r,
                    radius: 2.0,
                }));
                for x in [l + 9.0, rt - 9.0] {
                    out.push(line(vec![pos2(x, t), pos2(x, b)]));
                }
            }
            BShape::Cylinder => {
                let ry = 8.0f32.min(r.height() / 5.0);
                let rx = r.width() / 2.0;
                let mut body = vec![pos2(l, t + ry)];
                for i in 0..=20 {
                    let a = std::f32::consts::PI * i as f32 / 20.0;
                    body.push(pos2(c.x - rx * a.cos(), b - ry + ry * a.sin()));
                }
                body.push(pos2(rt, t + ry));
                for i in 0..=20 {
                    let a = std::f32::consts::PI * i as f32 / 20.0;
                    body.push(pos2(c.x + rx * a.cos(), t + ry - ry * a.sin()));
                }
                out.push(poly(body));
                out.push(mark(ShapeKind::Ellipse {
                    center: pos2(c.x, t + ry),
                    radius: Vec2::new(rx, ry),
                }));
            }
            BShape::Circle => out.push(mark(ShapeKind::Ellipse {
                center: c,
                radius: Vec2::splat(r.width().min(r.height()) / 2.0),
            })),
            BShape::DoubleCircle => {
                let rad = r.width().min(r.height()) / 2.0;
                out.push(mark(ShapeKind::Ellipse {
                    center: c,
                    radius: Vec2::splat(rad),
                }));
                out.push(
                    PlacedShape::new(ShapeKind::Ellipse {
                        center: c,
                        radius: Vec2::splat((rad - 5.0).max(1.0)),
                    })
                    .stroke(stroke, 1.3),
                );
            }
            BShape::Asymmetric => {
                let notch = (r.height() / 4.0).min(14.0);
                out.push(poly(vec![
                    pos2(l, t),
                    pos2(rt, t),
                    pos2(rt, b),
                    pos2(l, b),
                    pos2(l + notch, c.y),
                ]))
            }
            BShape::Rhombus => out.push(poly(vec![
                pos2(c.x, t),
                pos2(rt, c.y),
                pos2(c.x, b),
                pos2(l, c.y),
            ])),
            BShape::Hexagon => {
                let k = (r.height() / 2.0 * 0.8).min(r.width() / 2.0 * 0.4);
                out.push(poly(vec![
                    pos2(l + k, t),
                    pos2(rt - k, t),
                    pos2(rt, c.y),
                    pos2(rt - k, b),
                    pos2(l + k, b),
                    pos2(l, c.y),
                ]))
            }
            BShape::LeanRight => out.push(poly(vec![
                pos2(l + k, t),
                pos2(rt, t),
                pos2(rt - k, b),
                pos2(l, b),
            ])),
            BShape::LeanLeft => out.push(poly(vec![
                pos2(l, t),
                pos2(rt - k, t),
                pos2(rt, b),
                pos2(l + k, b),
            ])),
            BShape::Trapezoid => out.push(poly(vec![
                pos2(l + k, t),
                pos2(rt - k, t),
                pos2(rt, b),
                pos2(l, b),
            ])),
            BShape::TrapezoidTop => out.push(poly(vec![
                pos2(l, t),
                pos2(rt, t),
                pos2(rt - k, b),
                pos2(l + k, b),
            ])),
        },
    }
}

/// Every block's rectangle, with this much space between cells.
fn arrange(b: &Block, sizer: &mut Sizer<'_>, order: &[usize]) -> (Vec<Rect>, Rect) {
    sizer.measure_all(order);
    let (unit, heights, cols) = sizer.grid(&b.root, b.columns);
    let e = sizer.extent(unit, &heights, cols);
    let inner = Rect::from_min_size(pos2(MARGIN, MARGIN), e.max(Vec2::splat(1.0)));
    let mut rects = vec![Rect::NOTHING; b.blocks.len()];
    place(sizer, &b.root, b.columns, inner, &mut rects, 0);
    (rects, inner)
}

/// Each link's line (`None` when it is not drawn). Lines keep `clear`
/// away from every block they do not join: other blocks, and containers
/// that hold neither end.
fn routes(b: &Block, rects: &[Rect], clear: f32) -> (Vec<Option<Vec<Pos2>>>, bool) {
    let solid: Vec<(usize, Rect)> = b
        .blocks
        .iter()
        .enumerate()
        .filter(|(i, blk)| !matches!(blk.kind, Kind::Space) && rects[*i].is_positive())
        .map(|(i, _)| (i, rects[i]))
        .collect();
    let holds = |outer: usize, inner: usize| {
        let mut k = b.blocks.get(inner).and_then(|x| x.parent);
        let mut guard = 0;
        while let Some(p) = k {
            if p == outer {
                return true;
            }
            k = b.blocks[p].parent;
            guard += 1;
            if guard > MAX_DEPTH + 2 {
                break;
            }
        }
        false
    };
    // Work over all links, so a dense diagram stays quick.
    let mut budget: usize = 400_000;
    let mut occupied = Occupied::default();
    let mut ends: HashMap<(usize, usize), usize> = HashMap::new();
    let mut gridded = false;
    // The side of `r` a line's end `p` is on: right, down, left or up.
    let side_of = |r: Rect, p: Pos2| -> usize {
        let d = [
            (p.x - r.right()).abs(),
            (p.y - r.bottom()).abs(),
            (p.x - r.left()).abs(),
            (p.y - r.top()).abs(),
        ];
        (0..4).min_by(|&i, &j| d[i].total_cmp(&d[j])).unwrap_or(0)
    };
    let lines = b
        .edges
        .iter()
        .map(|e| {
            let (ra, rb) = (rects[e.from], rects[e.to]);
            if e.hidden
                || e.from == e.to
                || !ra.is_positive()
                || !rb.is_positive()
                || ra.contains_rect(rb)
                || rb.contains_rect(ra)
            {
                return None;
            }
            let others: Vec<Rect> = solid
                .iter()
                .filter(|(i, _)| {
                    *i != e.from && *i != e.to && !holds(*i, e.from) && !holds(*i, e.to)
                })
                .map(|(_, r)| *r)
                .take(500)
                .collect();
            let sides = |block: usize| -> [f32; 4] {
                std::array::from_fn(|d| 70.0 * ends.get(&(block, d)).copied().unwrap_or(0) as f32)
            };
            let ctx = RouteCtx {
                others: &others,
                clear,
                occupied: &occupied,
                from_sides: sides(e.from),
                to_sides: sides(e.to),
            };
            let mut per_link = budget.min(60_000);
            let before = per_link;
            let found = route(
                b.blocks[e.from].kind,
                ra,
                b.blocks[e.to].kind,
                rb,
                &ctx,
                &mut per_link,
            );
            budget -= before - per_link;
            let (line, grid) = found?;
            gridded |= grid;
            occupied.add(&line);
            *ends.entry((e.from, side_of(ra, line[0]))).or_default() += 1;
            *ends
                .entry((e.to, side_of(rb, line[line.len() - 1])))
                .or_default() += 1;
            Some(line)
        })
        .collect();
    (lines, gridded)
}

pub(crate) fn layout(b: &Block, measure: &dyn Fn(&str) -> Vec2) -> Placed {
    let n = b.blocks.len();
    let mut placed = Placed::default();
    // Depth order: containers before their children.
    let mut order: Vec<usize> = Vec::with_capacity(n);
    let mut queue: Vec<usize> = b.root.clone();
    let mut head = 0;
    while head < queue.len() && order.len() < n {
        let i = queue[head];
        head += 1;
        order.push(i);
        if matches!(b.blocks[i].kind, Kind::Composite) {
            queue.extend(b.blocks[i].children.iter().copied());
        }
    }
    let texts: Vec<Vec2> = b
        .blocks
        .iter()
        .map(|blk| {
            if blk.label.trim().is_empty() {
                Vec2::ZERO
            } else if matches!(blk.kind, Kind::Composite) {
                measure(&super::label::bold(&blk.label)) * 0.9
            } else {
                measure(&blk.label)
            }
        })
        .collect();
    let labels: Vec<Vec2> = b
        .edges
        .iter()
        .map(|e| {
            if e.label.is_empty() {
                Vec2::ZERO
            } else {
                measure(&e.label)
            }
        })
        .collect();
    let mut sizer = Sizer {
        b,
        texts,
        natural: vec![Vec2::ZERO; n],
        gap: Vec2::splat(b.gap),
    };
    let (mut rects, mut inner) = arrange(b, &mut sizer, &order);
    // Lines keep half the usual gap from blocks.
    let clear = (b.gap.min(GAP) / 2.0).max(2.0);
    let (mut lines, gridded) = routes(b, &rects, clear);
    // Room for link labels: a second pass with wider gaps where a label
    // sits on a level link, or taller ones where it sits on an upright one.
    let mut need = Vec2::splat(b.gap);
    for (i, line) in lines.iter().enumerate() {
        let (Some(pts), s) = (line, labels[i]) else {
            continue;
        };
        if s == Vec2::ZERO {
            continue;
        }
        let longest = pts
            .windows(2)
            .max_by(|x, y| (x[1] - x[0]).length().total_cmp(&(y[1] - y[0]).length()))
            .map_or(Vec2::ZERO, |w| w[1] - w[0]);
        if longest.y.abs() > longest.x.abs() {
            need.y = need.y.max(s.y + 22.0);
        } else {
            need.x = need.x.max(s.x + 26.0);
        }
    }
    // Links that go round other blocks get room for two lines in a gap.
    if gridded {
        need = need.max(Vec2::splat(b.gap.max(GAP) * 2.5));
    }
    let need = Vec2::new(need.x.min(220.0), need.y.min(90.0));
    if need != Vec2::splat(b.gap) {
        sizer.gap = need;
        (rects, inner) = arrange(b, &mut sizer, &order);
        lines = routes(b, &rects, clear).0;
    }
    // Containers, outermost first.
    for &i in &order {
        let blk = &b.blocks[i];
        if !matches!(blk.kind, Kind::Composite) || !rects[i].is_positive() {
            continue;
        }
        let (paint, text) = author_paint(blk.colors);
        let mut bx = PlacedBox::new(rects[i], BoxKind::Group);
        bx.paint = paint;
        if blk.dashed {
            // The dashed outline is drawn over the box's own ground.
            bx.paint = Some(Paint {
                fill: paint.and_then(|p| p.fill).or(Some(Tone::Group)),
                stroke: None,
            });
            placed.shapes.push(
                PlacedShape::new(ShapeKind::Rect {
                    rect: rects[i],
                    radius: 6.0,
                })
                .stroke(paint.and_then(|p| p.stroke).unwrap_or(Tone::Line), 1.2)
                .dashed(),
            );
        }
        placed.boxes.push(bx);
        if !blk.label.trim().is_empty() {
            let s = sizer.texts[i];
            let mut t = PlacedText::new(
                blk.label.clone(),
                pos2(rects[i].center().x, rects[i].top() + PAD * 0.6 + s.y / 2.0),
            )
            .size(0.9)
            .strong();
            t.color = text.or(Some(Tone::Muted));
            placed.texts.push(t);
        }
    }
    // Links, under the blocks; labels where they cover no block or border.
    let solid: Vec<Rect> = (0..n)
        .filter(|&i| !matches!(b.blocks[i].kind, Kind::Space | Kind::Composite))
        .map(|i| rects[i])
        .filter(|r| r.is_positive())
        .collect();
    let boxes: Vec<Rect> = (0..n)
        .filter(|&i| matches!(b.blocks[i].kind, Kind::Composite))
        .map(|i| rects[i])
        .filter(|r| r.is_positive())
        .collect();
    for (i, e) in b.edges.iter().enumerate() {
        let Some(points) = lines[i].clone() else {
            continue;
        };
        let mut line = PlacedLine::new(points.clone());
        line.arrow_end = e.arrow_end;
        line.arrow_start = e.arrow_start;
        line.dashed = e.dashed;
        line.thick = e.thick;
        placed.lines.push(line);
        if e.label.is_empty() {
            continue;
        }
        let size = labels[i] + Vec2::new(8.0, 4.0);
        let clashes = |at: Pos2| {
            let r = Rect::from_center_size(at, size);
            solid.iter().filter(|s| s.intersects(r)).count()
                + boxes
                    .iter()
                    .filter(|c| c.intersects(r) && !c.shrink(1.0).contains_rect(r))
                    .count()
        };
        let mut best = (along(&points, 0.5), usize::MAX);
        for t in [0.5, 0.4, 0.6, 0.3, 0.7, 0.2, 0.8] {
            let at = along(&points, t);
            let k = clashes(at);
            if k < best.1 {
                best = (at, k);
            }
            if k == 0 {
                break;
            }
        }
        placed
            .texts
            .push(PlacedText::new(e.label.clone(), best.0).ground());
    }
    for &i in &order {
        let blk = &b.blocks[i];
        if matches!(blk.kind, Kind::Composite | Kind::Space) || !rects[i].is_positive() {
            continue;
        }
        let (paint, text) = author_paint(blk.colors);
        let fill = paint.and_then(|p| p.fill).unwrap_or(Tone::Node);
        let stroke = paint.and_then(|p| p.stroke).unwrap_or(Tone::Accent);
        shape_marks(
            blk.kind,
            rects[i],
            sizer.texts[i],
            fill,
            stroke,
            blk.dashed,
            &mut placed.shapes,
        );
        if !blk.label.trim().is_empty() {
            let mut at = rects[i].center();
            if matches!(blk.kind, Kind::Leaf(BShape::Cylinder)) {
                at.y += 4.0f32.min(rects[i].height() / 10.0);
            }
            let mut t = PlacedText::new(blk.label.clone(), at);
            t.color = text;
            placed.texts.push(t);
        }
    }
    placed.size = Vec2::new(inner.right() + MARGIN, inner.bottom() + MARGIN);
    let mut low = pos2(MARGIN, MARGIN);
    for t in &placed.texts {
        let s = measure(&t.text) * t.size;
        placed.size = placed
            .size
            .max(t.center.to_vec2() + s / 2.0 + Vec2::splat(MARGIN));
        low = low.min(t.center - s / 2.0);
    }
    for l in &placed.lines {
        for p in &l.points {
            placed.size = placed.size.max(p.to_vec2() + Vec2::splat(MARGIN));
            low = low.min(*p);
        }
    }
    // Links routed round the outside: move everything in.
    let shift = (pos2(MARGIN, MARGIN) - low).max(Vec2::ZERO);
    if shift != Vec2::ZERO {
        super::paint::translate(&mut placed, shift);
        placed.size += shift;
    }
    placed
}
