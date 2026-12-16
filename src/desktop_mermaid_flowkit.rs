//! Helpers shared by the mm-flows diagram types (use case, swimlanes,
//! ZenUML, event modeling and agentflow): directions, label text with
//! numbered entities, `@{ … }` metadata, statements that continue over
//! several lines, line ends and their marks, and the small figures (people,
//! documents, glyphs) these diagrams draw. Original Note Lab code.
use super::egui::{pos2, Pos2, Rect};
use super::{clean_label, Dir, PlacedShape, ShapeKind, Tone, Vec2};

/// `LR`, `RL`, `BT`, `TB` or `TD`.
pub(crate) fn dir_word(word: &str) -> Option<Dir> {
    match word.trim().trim_end_matches(';') {
        "LR" => Some(Dir::Right),
        "RL" => Some(Dir::Left),
        "BT" => Some(Dir::Up),
        "TB" | "TD" => Some(Dir::Down),
        _ => None,
    }
}

/// A label as shown: `clean_label`, then numbered entities (`#40;`, `#41;`)
/// and Markdown emphasis marks removed.
pub(crate) fn label(raw: &str) -> String {
    let s = clean_label(raw);
    let mut out = String::with_capacity(s.len());
    let mut rest = s.as_str();
    while let Some(i) = rest.find('#') {
        out.push_str(&rest[..i]);
        let tail = &rest[i + 1..];
        let end = tail.find(';').filter(|&e| e > 0 && e <= 6);
        let code = end.and_then(|e| {
            let name = &tail[..e];
            match name {
                "lt" => Some('<'),
                "gt" => Some('>'),
                "amp" => Some('&'),
                "quot" => Some('"'),
                "nbsp" => Some(' '),
                _ => name
                    .parse::<u32>()
                    .ok()
                    .and_then(char::from_u32)
                    .filter(|c| !c.is_control()),
            }
        });
        match (end, code) {
            (Some(e), Some(c)) => {
                out.push(c);
                rest = &tail[e + 1..];
            }
            _ => {
                out.push('#');
                rest = tail;
            }
        }
    }
    out.push_str(rest);
    out.trim().to_owned()
}

/// Where the `}` that closes the `{` at `open` is (outside quotes).
pub(crate) fn matching_brace(s: &str, open: usize) -> Option<usize> {
    let mut depth = 0i32;
    let mut quote: Option<char> = None;
    for (i, c) in s[open..].char_indices() {
        match (quote, c) {
            (Some(q), c) if c == q => quote = None,
            (Some(_), _) => {}
            (None, '"') => quote = Some('"'),
            (None, '{') => depth += 1,
            (None, '}') => {
                depth -= 1;
                if depth == 0 {
                    return Some(open + i);
                }
            }
            _ => {}
        }
    }
    None
}

/// The pairs inside `@{ … }`: `key: value` separated by commas or lines,
/// values without their quotes. At most 64.
pub(crate) fn meta_pairs(inner: &str) -> Vec<(String, String)> {
    let mut parts = Vec::new();
    let (mut depth, mut quote, mut start) = (0i32, None::<char>, 0usize);
    let mut prev = None;
    for (i, c) in inner.char_indices() {
        let before = std::mem::replace(&mut prev, Some(c));
        match (quote, c) {
            (Some(q), c) if c == q => quote = None,
            (Some(_), _) => {}
            (None, '"' | '\'') if super::opens_quote(before, c) => quote = Some(c),
            (None, '[' | '{' | '(') => depth += 1,
            (None, ']' | '}' | ')') => depth -= 1,
            (None, ',' | '\n') if depth <= 0 => {
                parts.push(&inner[start..i]);
                start = i + 1;
            }
            _ => {}
        }
    }
    parts.push(&inner[start..]);
    parts
        .into_iter()
        .filter_map(|p| {
            let (k, v) = p.split_once(':')?;
            let k = k.trim();
            (!k.is_empty()).then(|| (k.to_owned(), unquote(v)))
        })
        .take(64)
        .collect()
}

/// A value without surrounding quotes.
pub(crate) fn unquote(v: &str) -> String {
    let v = v.trim();
    if v.len() >= 2
        && ((v.starts_with('"') && v.ends_with('"')) || (v.starts_with('\'') && v.ends_with('\'')))
    {
        v[1..v.len() - 1].to_owned()
    } else {
        v.to_owned()
    }
}

/// Statements that continue over lines: a line whose `{` is not closed
/// (outside quotes), or whose Markdown string ("` … `") is not, takes the
/// following lines until it is (at most `max_join` of them). Each
/// statement keeps its first line's number.
pub(crate) fn join_open(lines: &[(usize, &str)], max_join: usize) -> Vec<(usize, String)> {
    let mut out: Vec<(usize, String)> = Vec::new();
    let mut open: Option<(usize, String, i32, usize)> = None;
    fn depth_of(text: &str, mut depth: i32) -> i32 {
        let mut quote = false;
        for c in text.chars() {
            match c {
                '"' => quote = !quote,
                '{' if !quote => depth += 1,
                '}' if !quote => depth -= 1,
                _ => {}
            }
        }
        // An open Markdown string counts as one more level.
        let opens = text.matches("\"`").count() as i32;
        let closes = text.matches("`\"").count() as i32;
        depth + opens - closes
    }
    for &(no, line) in lines {
        if let Some((first, mut text, depth, joined)) = open.take() {
            text.push('\n');
            text.push_str(line);
            let depth = depth_of(line, depth);
            if depth <= 0 || joined + 1 >= max_join {
                out.push((first, text));
            } else {
                open = Some((first, text, depth, joined + 1));
            }
            continue;
        }
        let depth = depth_of(line, 0);
        if depth > 0 {
            open = Some((no, line.to_owned(), depth, 0));
        } else {
            out.push((no, line.to_owned()));
        }
    }
    if let Some((first, text, _, _)) = open {
        out.push((first, text));
    }
    out
}

/// A run of identifier characters at the start of `s` (letters, digits,
/// `_`), and its length in bytes.
pub(crate) fn ident(s: &str) -> &str {
    let end = s
        .char_indices()
        .find(|(_, c)| !(c.is_alphanumeric() || *c == '_'))
        .map_or(s.len(), |(i, _)| i);
    &s[..end]
}

/// A quoted string at the start of `s` (`"…"`): its text and the rest.
pub(crate) fn quoted(s: &str) -> Option<(&str, &str)> {
    let s = s.strip_prefix('"')?;
    let end = s.find('"')?;
    Some((&s[..end], &s[end + 1..]))
}

// ---------------------------------------------------------------- line ends

/// A mark at a line's end.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Mark {
    None,
    /// A filled head (drawn by the line itself).
    Arrow,
    /// An open `>` head.
    Open,
    /// A hollow triangle (generalization).
    Triangle,
    Circle,
    Cross,
}

/// A line's end and its direction there.
pub(crate) fn end_dir(points: &[Pos2]) -> Option<(Pos2, Vec2)> {
    if points.len() < 2 {
        return None;
    }
    let tip = points[points.len() - 1];
    let mut from = points[points.len() - 2];
    for p in points.iter().rev().skip(1) {
        from = *p;
        if (tip - *p).length() >= 10.0 {
            break;
        }
    }
    let d = tip - from;
    if d.length_sq() < 1e-6 {
        return None;
    }
    let d = d.normalized();
    d.x.is_finite().then_some((tip, d))
}

/// Shorten a polyline's end by `by`.
pub(crate) fn trim_end(points: &mut Vec<Pos2>, by: f32) {
    if by <= 0.0 {
        return;
    }
    let mut left = by;
    while points.len() >= 2 {
        let n = points.len();
        let (a, b) = (points[n - 2], points[n - 1]);
        let d = (b - a).length();
        if d > left {
            points[n - 1] = b + (a - b) * (left / d);
            return;
        }
        left -= d;
        points.pop();
    }
}

/// Draw `mark` at the end of `points` (not `Arrow`, which the line draws);
/// returns how far back the line should stop.
pub(crate) fn end_mark(points: &[Pos2], mark: Mark, tone: Tone, out: &mut Vec<PlacedShape>) -> f32 {
    let Some((tip, d)) = end_dir(points) else {
        return 0.0;
    };
    let n = Vec2::new(-d.y, d.x);
    match mark {
        Mark::None | Mark::Arrow => 0.0,
        Mark::Open => {
            out.push(
                PlacedShape::new(ShapeKind::Polyline(vec![
                    tip - d * 10.0 + n * 5.5,
                    tip,
                    tip - d * 10.0 - n * 5.5,
                ]))
                .stroke(tone, 1.4),
            );
            0.0
        }
        Mark::Triangle => {
            let (l, w) = (13.0, 7.5);
            out.push(
                PlacedShape::new(ShapeKind::Polygon(vec![
                    tip,
                    tip - d * l + n * w,
                    tip - d * l - n * w,
                ]))
                .fill(Tone::Paper)
                .stroke(tone, 1.3),
            );
            l
        }
        Mark::Circle => {
            let r = 4.5;
            out.push(
                PlacedShape::new(ShapeKind::Ellipse {
                    center: tip - d * r,
                    radius: Vec2::splat(r),
                })
                .fill(Tone::Paper)
                .stroke(tone, 1.3),
            );
            2.0 * r
        }
        Mark::Cross => {
            let c = tip - d * 6.0;
            for (a, b) in [(n + d, -n - d), (n - d, -n + d)] {
                out.push(
                    PlacedShape::new(ShapeKind::Polyline(vec![c + a * 4.5, c + b * 4.5]))
                        .stroke(tone, 1.6),
                );
            }
            0.0
        }
    }
}

/// Marks at both ends of a line: returns the points to draw, shortened for
/// the marks, and whether the line draws filled heads at its end and start.
pub(crate) fn marked(
    points: &[Pos2],
    start: Mark,
    end: Mark,
    tone: Tone,
    out: &mut Vec<PlacedShape>,
) -> (Vec<Pos2>, bool, bool) {
    let back_end = end_mark(points, end, tone, out);
    let mut rev: Vec<Pos2> = points.iter().rev().copied().collect();
    let back_start = end_mark(&rev, start, tone, out);
    trim_end(&mut rev, back_start);
    rev.reverse();
    let mut pts = rev;
    trim_end(&mut pts, back_end);
    (pts, end == Mark::Arrow, start == Mark::Arrow)
}

// ---------------------------------------------------------------- figures

/// How a person is drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Person {
    Stick,
    /// An outline of a person, not filled.
    Hollow,
    /// A filled head and shoulders.
    Awesome,
}

/// A person 30 wide and 40 tall with its top centre at `top`.
pub(crate) fn person(
    top: Pos2,
    style: Person,
    business: bool,
    ink: Tone,
    out: &mut Vec<PlacedShape>,
) {
    let (cx, t) = (top.x, top.y);
    let line = |pts: Vec<Pos2>| PlacedShape::new(ShapeKind::Polyline(pts)).stroke(ink, 1.4);
    match style {
        Person::Stick => {
            out.push(
                PlacedShape::new(ShapeKind::Ellipse {
                    center: pos2(cx, t + 7.0),
                    radius: Vec2::splat(6.5),
                })
                .fill(Tone::Node)
                .stroke(ink, 1.4),
            );
            out.push(line(vec![pos2(cx, t + 13.5), pos2(cx, t + 27.0)]));
            out.push(line(vec![
                pos2(cx - 12.0, t + 18.0),
                pos2(cx + 12.0, t + 18.0),
            ]));
            out.push(line(vec![
                pos2(cx - 10.0, t + 40.0),
                pos2(cx, t + 27.0),
                pos2(cx + 10.0, t + 40.0),
            ]));
        }
        Person::Hollow => {
            out.push(
                PlacedShape::new(ShapeKind::Ellipse {
                    center: pos2(cx, t + 7.0),
                    radius: Vec2::splat(6.5),
                })
                .stroke(ink, 1.3),
            );
            let p = |x: f32, y: f32| pos2(cx + x, t + y);
            out.push(
                PlacedShape::new(ShapeKind::Polyline(vec![
                    p(-3.5, 15.0),
                    p(-13.0, 15.0),
                    p(-13.0, 20.5),
                    p(-4.0, 20.5),
                    p(-4.0, 27.0),
                    p(-10.5, 39.5),
                    p(-5.0, 40.0),
                    p(0.0, 31.0),
                    p(5.0, 40.0),
                    p(10.5, 39.5),
                    p(4.0, 27.0),
                    p(4.0, 20.5),
                    p(13.0, 20.5),
                    p(13.0, 15.0),
                    p(3.5, 15.0),
                    p(-3.5, 15.0),
                ]))
                .stroke(ink, 1.3),
            );
        }
        Person::Awesome => {
            out.push(
                PlacedShape::new(ShapeKind::Ellipse {
                    center: pos2(cx, t + 9.0),
                    radius: Vec2::splat(8.0),
                })
                .fill(ink),
            );
            // Shoulders: half an ellipse over a flat base (convex).
            let mut pts = Vec::with_capacity(20);
            for i in 0..=16 {
                let a = std::f32::consts::PI * i as f32 / 16.0;
                pts.push(pos2(cx - 14.0 * a.cos(), t + 33.0 - 13.0 * a.sin()));
            }
            pts.push(pos2(cx + 14.0, t + 40.0));
            pts.push(pos2(cx - 14.0, t + 40.0));
            out.push(PlacedShape::new(ShapeKind::Polygon(pts)).fill(ink));
        }
    }
    if business {
        out.push(
            PlacedShape::new(ShapeKind::Polyline(vec![
                pos2(cx - 11.0, t + 12.5),
                pos2(cx + 0.5, t - 1.5),
            ]))
            .stroke(ink, 1.4),
        );
    }
}

/// A neutral glyph for an icon Note Lab does not draw: a rounded square
/// with a dot, 26 across, centred on `center`.
pub(crate) fn neutral_glyph(center: Pos2, ink: Tone, out: &mut Vec<PlacedShape>) {
    out.push(
        PlacedShape::new(ShapeKind::Rect {
            rect: Rect::from_center_size(center, Vec2::splat(26.0)),
            radius: 6.0,
        })
        .fill(Tone::Node)
        .stroke(ink, 1.3),
    );
    out.push(
        PlacedShape::new(ShapeKind::Ellipse {
            center,
            radius: Vec2::splat(4.0),
        })
        .fill(ink),
    );
}

/// A document's outline (a wavy bottom edge) in `rect`.
pub(crate) fn document_outline(rect: Rect) -> Vec<Pos2> {
    let (l, r, t, b) = (rect.left(), rect.right(), rect.top(), rect.bottom());
    let wave = (rect.height() * 0.12).clamp(3.0, 7.0);
    let mut pts = vec![pos2(l, t), pos2(r, t), pos2(r, b - wave)];
    for i in 0..=16 {
        let k = i as f32 / 16.0;
        let x = r - (r - l) * k;
        let y = b - wave + wave * (std::f32::consts::TAU * k).sin();
        pts.push(pos2(x, y));
    }
    pts
}

/// Rounded corners for an orthogonal polyline (radius `r`).
pub(crate) fn rounded(points: &[Pos2], r: f32) -> Vec<Pos2> {
    if points.len() < 3 {
        return points.to_vec();
    }
    let mut out = vec![points[0]];
    for w in points.windows(3) {
        let (a, b, c) = (w[0], w[1], w[2]);
        let (d1, d2) = ((b - a).length(), (c - b).length());
        let k = r.min(d1 / 2.0).min(d2 / 2.0);
        if k < 0.5 {
            out.push(b);
            continue;
        }
        let p = b + (a - b) * (k / d1.max(1e-3));
        let q = b + (c - b) * (k / d2.max(1e-3));
        for i in 0..=6 {
            let t = i as f32 / 6.0;
            let u = 1.0 - t;
            out.push(
                (p.to_vec2() * (u * u) + b.to_vec2() * (2.0 * u * t) + q.to_vec2() * (t * t))
                    .to_pos2(),
            );
        }
    }
    out.push(points[points.len() - 1]);
    out
}

/// A smooth cubic from `a` to `b` leaving and arriving along `axis`
/// (unit), as points after `a`.
pub(crate) fn s_curve(a: Pos2, b: Pos2, axis: Vec2, out: &mut Vec<Pos2>) {
    let along = (b - a).dot(axis);
    let k = along / 2.0;
    let (p1, p2) = (a + axis * k, b - axis * k);
    let steps = 12;
    for i in 1..=steps {
        let t = i as f32 / steps as f32;
        let u = 1.0 - t;
        let p = a.to_vec2() * (u * u * u)
            + p1.to_vec2() * (3.0 * u * u * t)
            + p2.to_vec2() * (3.0 * u * t * t)
            + b.to_vec2() * (t * t * t);
        out.push(p.to_pos2());
    }
}

/// A shortened text for small captions.
pub(crate) fn short(text: &str, max: usize) -> String {
    let t = text.trim();
    if t.chars().count() <= max {
        return t.to_owned();
    }
    let mut s: String = t.chars().take(max.saturating_sub(1)).collect();
    s.push('…');
    s
}

// ---------------------------------------------------------------- detours

/// Whether the segment `a`–`b` passes through `r` (exact for level and
/// upright segments, sampled for others).
pub(crate) fn segment_hits(a: Pos2, b: Pos2, r: Rect) -> bool {
    if !Rect::from_two_pos(a, b).intersects(r) {
        return false;
    }
    if (a.x - b.x).abs() < 0.01 || (a.y - b.y).abs() < 0.01 {
        return true;
    }
    let steps = ((b - a).length() / 2.0).ceil().clamp(1.0, 2000.0) as usize;
    (0..=steps).any(|k| r.contains(a + (b - a) * (k as f32 / steps as f32)))
}

/// Whether a polyline passes through any of `rects`.
pub(crate) fn path_hits(points: &[Pos2], rects: &[Rect]) -> bool {
    points
        .windows(2)
        .any(|w| rects.iter().any(|r| segment_hits(w[0], w[1], *r)))
}

/// How many times a polyline crosses `lines`.
fn crossings(path: &[Pos2], lines: &[Vec<Pos2>]) -> usize {
    let bbox = path
        .iter()
        .fold(Rect::NOTHING, |r, p| r.union(Rect::from_min_max(*p, *p)));
    let cross = |a: Pos2, b: Pos2, c: Pos2, d: Pos2| {
        let o = |p: Pos2, q: Pos2, r: Pos2| (q - p).x * (r - p).y - (q - p).y * (r - p).x;
        let (d1, d2, d3, d4) = (o(a, b, c), o(a, b, d), o(c, d, a), o(c, d, b));
        d1 * d2 < 0.0 && d3 * d4 < 0.0
    };
    let mut n = 0;
    for l in lines {
        if l.len() < 2 {
            continue;
        }
        let lb = l
            .iter()
            .fold(Rect::NOTHING, |r, p| r.union(Rect::from_min_max(*p, *p)));
        if !lb.expand(1.0).intersects(bbox) {
            continue;
        }
        for w in path.windows(2) {
            for v in l.windows(2) {
                if cross(w[0], w[1], v[0], v[1]) {
                    n += 1;
                }
            }
        }
    }
    n
}

/// How long a polyline runs along `lines` (level or upright runs within 3
/// points of each other).
fn overlap(path: &[Pos2], lines: &[Vec<Pos2>]) -> f32 {
    let mut total = 0.0;
    for w in path.windows(2) {
        let (a, b) = (w[0], w[1]);
        let level = (a.y - b.y).abs() < 0.01;
        let upright = (a.x - b.x).abs() < 0.01;
        if !level && !upright {
            continue;
        }
        for l in lines {
            for v in l.windows(2) {
                let (c, d) = (v[0], v[1]);
                let run = if level && (c.y - d.y).abs() < 0.5 && (c.y - a.y).abs() < 3.0 {
                    let (lo, hi) = (
                        a.x.min(b.x).max(c.x.min(d.x)),
                        a.x.max(b.x).min(c.x.max(d.x)),
                    );
                    hi - lo
                } else if upright && (c.x - d.x).abs() < 0.5 && (c.x - a.x).abs() < 3.0 {
                    let (lo, hi) = (
                        a.y.min(b.y).max(c.y.min(d.y)),
                        a.y.max(b.y).min(c.y.max(d.y)),
                    );
                    hi - lo
                } else {
                    0.0
                };
                if run > 0.0 {
                    total += run;
                }
            }
        }
    }
    total
}

/// Move a line's end on from its box's border onto the shape inside the
/// box (a diamond, circle or hexagon), going on in the line's direction.
pub(crate) fn onto_shape(points: &mut [Pos2], rect: Rect, shape: super::Shape) {
    use super::Shape;
    let n = points.len();
    if n < 2 || matches!(shape, Shape::Rect | Shape::Round | Shape::Stadium) {
        return;
    }
    let c = rect.center();
    let (hw, hh) = (rect.width() / 2.0, rect.height() / 2.0);
    let inside = |p: Pos2| {
        let (dx, dy) = ((p.x - c.x).abs(), (p.y - c.y).abs());
        match shape {
            Shape::Diamond => dx / hw.max(1e-3) + dy / hh.max(1e-3) <= 1.0,
            Shape::Circle => (p - c).length() <= hw.min(hh),
            Shape::Hexagon => {
                let k = (hh * 0.8).min(hw * 0.4);
                dy <= hh && dx <= hw - k * (dy / hh.max(1e-3))
            }
            _ => true,
        }
    };
    let (q, mut p) = (points[n - 2], points[n - 1]);
    let d = p - q;
    if d.length_sq() < 1e-6 {
        return;
    }
    let d = d.normalized();
    let limit = (rect.width() + rect.height()) as usize;
    for _ in 0..limit {
        if inside(p) {
            break;
        }
        p += d;
    }
    if inside(p) {
        points[n - 1] = p;
    }
}

/// The middle of a box's side (`side` is the side's outward direction).
pub(crate) fn side_point(r: Rect, side: Vec2) -> Pos2 {
    r.center() + Vec2::new(side.x * r.width() / 2.0, side.y * r.height() / 2.0)
}

const SIDES: [Vec2; 4] = [
    Vec2::new(1.0, 0.0),
    Vec2::new(-1.0, 0.0),
    Vec2::new(0.0, 1.0),
    Vec2::new(0.0, -1.0),
];

/// An orthogonal route from box `a` to box `b` that keeps off `obstacles`
/// (grown by their clearance already) and crosses as few `lines` as it
/// can: out of one of `from_sides` of `a` (all four when empty), along at
/// most two channels, into one of `to_sides` of `b`. Corners are rounded.
/// `None` when no such route is clear.
pub(crate) fn detour(
    a: Rect,
    b: Rect,
    obstacles: &[Rect],
    lines: &[Vec<Pos2>],
    from_sides: &[Vec2],
    to_sides: &[Vec2],
) -> Option<Vec<Pos2>> {
    detour_with(a, b, obstacles, lines, from_sides, to_sides, 320.0)
}

/// `detour`, with what crossing a line costs (in points of length).
pub(crate) fn detour_with(
    a: Rect,
    b: Rect,
    obstacles: &[Rect],
    lines: &[Vec<Pos2>],
    from_sides: &[Vec2],
    to_sides: &[Vec2],
    crossing: f32,
) -> Option<Vec<Pos2>> {
    const STUB: f32 = 14.0;
    let near = a.union(b).expand(180.0);
    let local: Vec<Rect> = obstacles
        .iter()
        .copied()
        .filter(|r| r.intersects(near))
        .take(80)
        .collect();
    let mid = a.union(b).center();
    let mut xs: Vec<f32> = vec![
        (a.right() + b.left()) / 2.0,
        (b.right() + a.left()) / 2.0,
        a.left() - STUB,
        a.right() + STUB,
        b.left() - STUB,
        b.right() + STUB,
    ];
    let mut ys: Vec<f32> = vec![
        (a.bottom() + b.top()) / 2.0,
        (b.bottom() + a.top()) / 2.0,
        a.top() - STUB,
        a.bottom() + STUB,
        b.top() - STUB,
        b.bottom() + STUB,
    ];
    for r in &local {
        xs.extend([r.left() - 8.0, r.right() + 8.0]);
        ys.extend([r.top() - 8.0, r.bottom() + 8.0]);
    }
    xs.sort_by(|p, q| (p - mid.x).abs().total_cmp(&(q - mid.x).abs()));
    ys.sort_by(|p, q| (p - mid.y).abs().total_cmp(&(q - mid.y).abs()));
    xs.truncate(40);
    ys.truncate(40);
    let from_sides = if from_sides.is_empty() {
        &SIDES[..]
    } else {
        from_sides
    };
    let to_sides = if to_sides.is_empty() {
        &SIDES[..]
    } else {
        to_sides
    };
    let ends = [a.expand(2.0), b.expand(2.0)];
    let mut best: Option<(f32, Vec<Pos2>)> = None;
    // The target may be entered off the middle of its side.
    let mut targets: Vec<(Vec2, Pos2)> = Vec::new();
    for &sb in to_sides {
        let along_side = Vec2::new(sb.y.abs(), sb.x.abs());
        let half = if sb.x.abs() > 0.5 {
            b.height()
        } else {
            b.width()
        } / 2.0;
        for f in [0.0, -0.45, 0.45] {
            targets.push((sb, side_point(b, sb) + along_side * (half * f)));
        }
    }
    for &sa in from_sides {
        for &(sb, p3) in &targets {
            let p0 = side_point(a, sa);
            let q0 = p0 + sa * STUB;
            let q3 = p3 + sb * STUB;
            let mut middles: Vec<Vec<Pos2>> = vec![vec![pos2(q3.x, q0.y)], vec![pos2(q0.x, q3.y)]];
            for &x in &xs {
                middles.push(vec![pos2(x, q0.y), pos2(x, q3.y)]);
            }
            for &y in &ys {
                middles.push(vec![pos2(q0.x, y), pos2(q3.x, y)]);
            }
            for m in middles {
                let mut path = vec![p0, q0];
                path.extend(m);
                path.push(q3);
                path.push(p3);
                path.dedup_by(|p, q| (*p - *q).length() < 0.5);
                // Drop points in the middle of straight runs.
                let mut clean: Vec<Pos2> = Vec::with_capacity(path.len());
                for p in path {
                    if clean.len() >= 2 {
                        let (u, v) = (clean[clean.len() - 2], clean[clean.len() - 1]);
                        let c = (v - u).x * (p - v).y - (v - u).y * (p - v).x;
                        if c.abs() < 0.01 && (v - u).dot(p - v) >= 0.0 {
                            clean.pop();
                        }
                    }
                    clean.push(p);
                }
                let path = clean;
                if path.len() < 2 {
                    continue;
                }
                // Every turn is a right angle (no diagonal runs).
                if path
                    .windows(2)
                    .any(|w| (w[0].x - w[1].x).abs() > 0.01 && (w[0].y - w[1].y).abs() > 0.01)
                {
                    continue;
                }
                let n = path.len();
                if path_hits(&path, &local) {
                    continue;
                }
                // Not back through its own ends.
                if n > 3 && path_hits(&path[1..n - 1], &ends) {
                    continue;
                }
                let length: f32 = path.windows(2).map(|w| (w[1] - w[0]).length()).sum();
                let cheap = length + 26.0 * (n as f32 - 2.0);
                if best.as_ref().is_some_and(|(c, _)| cheap >= *c) {
                    continue;
                }
                let cost = cheap
                    + crossing * crossings(&path, lines) as f32
                    + 40.0 * overlap(&path, lines);
                if best.as_ref().is_none_or(|(c, _)| cost < *c) {
                    best = Some((cost, path));
                }
            }
        }
    }
    best.map(|(_, p)| rounded(&p, 8.0))
}
