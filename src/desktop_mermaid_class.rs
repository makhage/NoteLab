//! Class diagrams (mermaid slice): classes with attributes and methods
//! (visibility, `$` static, `*` abstract, `~generic~`), annotations,
//! relationships with their end markers, cardinalities and labels,
//! namespaces and notes; laid out in layers with orthogonal edges.
use super::egui::{pos2, Pos2};
use super::layered::{self, End, GCluster, GEdge, GNode, Graph};
use super::{
    author_paint, clean_label, fail, parse_colors, quote, Align, BoxKind, Colors, Dir, ParseError,
    Placed, PlacedBox, PlacedLine, PlacedShape, PlacedText, Shape, ShapeKind, Tone, Vec2,
    MAX_EDGES, MAX_GROUPS, MAX_NODES,
};
use std::collections::HashMap;

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Member {
    pub text: String,
    pub method: bool,
    pub is_static: bool,
    pub is_abstract: bool,
}
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ClassBox {
    pub id: String,
    pub label: String,
    pub annotation: Option<String>,
    pub attributes: Vec<Member>,
    pub methods: Vec<Member>,
    pub namespace: Option<usize>,
    pub colors: Colors,
    /// fin-polish: `style` and `classDef` stroke width.
    pub stroke_width: Option<f32>,
    pub classes: Vec<String>,
}
/// A relationship end's marker.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Mark {
    None,
    /// `<|` / `|>`: inheritance or realization.
    Triangle,
    /// `*`: composition.
    Filled,
    /// `o`: aggregation.
    Hollow,
    /// `<` / `>`: association or dependency.
    Arrow,
    /// `()`: a provided interface.
    Lollipop,
}
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Relation {
    pub from: usize,
    pub to: usize,
    pub start: Mark,
    pub end: Mark,
    pub dashed: bool,
    pub label: String,
    pub from_card: String,
    pub to_card: String,
}
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Note {
    pub text: String,
    pub class: Option<usize>,
}
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Class {
    pub dir: Dir,
    pub classes: Vec<ClassBox>,
    pub relations: Vec<Relation>,
    pub namespaces: Vec<String>,
    pub notes: Vec<Note>,
}

/// `~T~` generics as `<T>`, nested too: `List~List~int~~` is
/// `List<List<int>>` and `Map~K, List~?~~` is `Map<K, List<?>>`.
///
/// A `~` outside any generic opens one; inside, a `~` before another `~`,
/// a space, a separator or the end closes. Between two words
/// (`List~List`, `int~items`) it opens only if enough `~` follow to close
/// everything again, so `List~int~items` stays `List<int>items`.
fn generics(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut left = chars.iter().filter(|&&c| c == '~').count();
    let mut out = String::with_capacity(text.len());
    let mut depth = 0usize;
    for (i, &c) in chars.iter().enumerate() {
        if c != '~' {
            out.push(c);
            continue;
        }
        left -= 1;
        let closes = chars
            .get(i + 1)
            .is_none_or(|n| *n == '~' || n.is_whitespace() || matches!(n, ',' | ')' | ':' | ';'));
        let open = depth == 0 || (!closes && left >= depth + 1 && (left - (depth + 1)) % 2 == 0);
        if open {
            out.push('<');
            depth += 1;
        } else {
            out.push('>');
            depth -= 1;
        }
    }
    out
}

pub(crate) fn member(text: &str) -> Member {
    let t = text.trim();
    let method = t.contains('(') && t.contains(')');
    let (mut is_static, mut is_abstract) = (false, false);
    let mut s = t.to_owned();
    if method {
        if let Some(close) = s.rfind(')') {
            match s[close + 1..].chars().next() {
                Some('$') => {
                    is_static = true;
                    s.remove(close + 1);
                }
                Some('*') => {
                    is_abstract = true;
                    s.remove(close + 1);
                }
                _ => {}
            }
        }
    }
    if s.ends_with('$') {
        is_static = true;
        s.pop();
    } else if s.ends_with('*') {
        is_abstract = true;
        s.pop();
    }
    Member {
        text: generics(s.trim()).chars().take(super::MAX_LABEL).collect(),
        method,
        is_static,
        is_abstract,
    }
}

struct Parser {
    class: Class,
    ids: HashMap<String, usize>,
    namespace: Option<usize>,
    styles: Vec<(String, Colors)>,
    defs: HashMap<String, Colors>,
    /// fin-polish: `style` stroke widths.
    widths: Vec<(String, f32)>,
    /// fin2: `classDef` stroke widths.
    def_widths: Vec<(String, f32)>,
}
impl Parser {
    fn class(&mut self, raw: &str) -> Option<usize> {
        let raw = raw.trim();
        let (raw, cls) = match raw.split_once(":::") {
            Some((a, b)) => (a.trim(), Some(b.trim())),
            None => (raw, None),
        };
        // `Name["Label"]`.
        let (name, label) = match raw.find('[') {
            Some(i) if raw.ends_with(']') => {
                (&raw[..i], Some(clean_label(&raw[i + 1..raw.len() - 1])))
            }
            _ => (raw, None),
        };
        let name = name.trim().trim_matches('`');
        let (id, generic) = match name.find('~') {
            Some(i) => (&name[..i], Some(generics(&name[i..]))),
            None => (name, None),
        };
        if id.is_empty()
            || id.contains(char::is_whitespace)
            || id.contains(['"', '{', '}', '(', ')', ':', ';'])
        {
            return None;
        }
        let i = match self.ids.get(id) {
            Some(&i) => i,
            None => {
                if self.class.classes.len() >= MAX_NODES {
                    return None;
                }
                self.class.classes.push(ClassBox {
                    id: id.to_owned(),
                    label: id.to_owned(),
                    annotation: None,
                    attributes: Vec::new(),
                    methods: Vec::new(),
                    namespace: self.namespace,
                    colors: Colors::default(),
                    stroke_width: None,
                    classes: Vec::new(),
                });
                self.ids.insert(id.to_owned(), self.class.classes.len() - 1);
                self.class.classes.len() - 1
            }
        };
        let c = &mut self.class.classes[i];
        if let Some(g) = generic {
            c.label = format!("{id}{g}");
        }
        if let Some(l) = label {
            c.label = l;
        }
        if c.namespace.is_none() {
            c.namespace = self.namespace;
        }
        if let Some(k) = cls {
            if c.classes.len() < 8 {
                c.classes.push(k.to_owned());
            }
        }
        Some(i)
    }
    fn add_member(&mut self, i: usize, text: &str) {
        let t = text.trim();
        if t.is_empty() {
            return;
        }
        if let Some(a) = t.strip_prefix("<<").and_then(|a| a.strip_suffix(">>")) {
            self.class.classes[i].annotation = Some(a.trim().chars().take(40).collect());
            return;
        }
        let m = member(t);
        let c = &mut self.class.classes[i];
        if c.attributes.len() + c.methods.len() >= 64 {
            return;
        }
        if m.method {
            c.methods.push(m);
        } else {
            c.attributes.push(m);
        }
    }
}

/// The relationship operator in `head`: (start, end, left mark, right
/// mark, dashed), found outside quotes.
fn operator(head: &str) -> Option<(usize, usize, Mark, Mark, bool)> {
    let b = head.as_bytes();
    let mut quote = false;
    let mut i = 0;
    while i + 1 < b.len() {
        if b[i] == b'"' {
            quote = !quote;
        }
        if !quote && ((b[i] == b'-' && b[i + 1] == b'-') || (b[i] == b'.' && b[i + 1] == b'.')) {
            let dashed = b[i] == b'.';
            let mut start = i;
            let mut end = i + 2;
            let space_before =
                |k: usize| k == 0 || b[k - 1].is_ascii_whitespace() || b[k - 1] == b'"';
            let left = if head[..start].ends_with("<|") {
                start -= 2;
                Mark::Triangle
            } else if head[..start].ends_with("()") {
                start -= 2;
                Mark::Lollipop
            } else if head[..start].ends_with('<') {
                start -= 1;
                Mark::Arrow
            } else if head[..start].ends_with('*') && space_before(start - 1) {
                start -= 1;
                Mark::Filled
            } else if head[..start].ends_with('o') && space_before(start - 1) {
                start -= 1;
                Mark::Hollow
            } else {
                Mark::None
            };
            let rest = &head[end..];
            let space_after = |k: usize| k >= b.len() || b[k].is_ascii_whitespace() || b[k] == b'"';
            let right = if rest.starts_with("|>") {
                end += 2;
                Mark::Triangle
            } else if rest.starts_with("()") {
                end += 2;
                Mark::Lollipop
            } else if rest.starts_with('>') {
                end += 1;
                Mark::Arrow
            } else if rest.starts_with('*') && space_after(end + 1) {
                end += 1;
                Mark::Filled
            } else if rest.starts_with('o') && space_after(end + 1) {
                end += 1;
                Mark::Hollow
            } else {
                Mark::None
            };
            return Some((start, end, left, right, dashed));
        }
        i += 1;
    }
    None
}

/// The part before a `:` outside quotes, and the rest. A `:::class` is
/// part of a name, not a label's colon.
pub(crate) fn split_label(line: &str) -> (&str, Option<&str>) {
    let mut quote = false;
    let mut skip = 0;
    for (i, c) in line.char_indices() {
        if skip > 0 {
            skip -= 1;
            continue;
        }
        match c {
            '"' => quote = !quote,
            ':' if !quote && line[i..].starts_with(":::") => skip = 2,
            ':' if !quote => return (&line[..i], Some(&line[i + 1..])),
            _ => {}
        }
    }
    (line, None)
}

/// A class name with an optional quoted cardinality before or after it.
fn side(text: &str, card_first: bool) -> (String, String) {
    let t = text.trim();
    if card_first {
        if let Some(rest) = t.strip_prefix('"') {
            if let Some(close) = rest.find('"') {
                return (
                    rest[close + 1..].trim().to_owned(),
                    rest[..close].to_owned(),
                );
            }
        }
    } else if let Some(body) = t.strip_suffix('"') {
        if let Some(open) = body.rfind('"') {
            return (body[..open].trim().to_owned(), body[open + 1..].to_owned());
        }
    }
    (t.to_owned(), String::new())
}

pub(crate) fn parse(lines: &[(usize, &str)]) -> Result<Class, ParseError> {
    let mut p = Parser {
        class: Class {
            dir: Dir::Down,
            classes: Vec::new(),
            relations: Vec::new(),
            namespaces: Vec::new(),
            notes: Vec::new(),
        },
        ids: HashMap::new(),
        namespace: None,
        styles: Vec::new(),
        defs: HashMap::new(),
        widths: Vec::new(),
        def_widths: Vec::new(),
    };
    let mut body: Option<(usize, usize)> = None;
    let mut ns_open: Option<usize> = None;
    for &(no, line) in lines {
        let st = line.trim();
        if st.is_empty() || st.starts_with("%%") {
            continue;
        }
        if let Some((i, _)) = body {
            if st == "}" {
                body = None;
            } else {
                let (inner, closes) = match st.strip_suffix('}') {
                    Some(s) => (s, true),
                    None => (st, false),
                };
                p.add_member(i, inner);
                if closes {
                    body = None;
                }
            }
            continue;
        }
        let word = st.split_whitespace().next().unwrap_or("");
        let rest = st[word.len()..].trim();
        match word {
            "direction" => {
                p.class.dir = match rest {
                    "LR" => Dir::Right,
                    "RL" => Dir::Left,
                    "BT" => Dir::Up,
                    _ => Dir::Down,
                };
                continue;
            }
            "class" => {
                let (decl, opens) = match rest.find('{') {
                    Some(i) => (&rest[..i], Some(&rest[i + 1..])),
                    None => (rest, None),
                };
                let Some(i) = p.class(decl) else {
                    if decl.trim().is_empty() {
                        return fail(no, "`class` needs a name");
                    }
                    if p.class.classes.len() >= MAX_NODES {
                        continue;
                    }
                    return fail(no, format!("`{}` is not a class name", quote(decl)));
                };
                if let Some(after) = opens {
                    let after = after.trim();
                    if let Some(inner) = after.strip_suffix('}') {
                        for m in inner.split(';') {
                            p.add_member(i, m);
                        }
                    } else {
                        if !after.is_empty() {
                            p.add_member(i, after);
                        }
                        body = Some((i, no));
                    }
                }
                continue;
            }
            "namespace" => {
                if ns_open.is_some() {
                    return fail(no, "a namespace cannot hold another namespace");
                }
                let name = rest.trim_end_matches('{').trim();
                if p.class.namespaces.len() < MAX_GROUPS {
                    p.class.namespaces.push(clean_label(name));
                    p.namespace = Some(p.class.namespaces.len() - 1);
                }
                ns_open = Some(no);
                continue;
            }
            "}" => {
                if ns_open.take().is_none() {
                    return fail(no, "`}` has nothing to close");
                }
                p.namespace = None;
                continue;
            }
            "note" => {
                let (target, text) = match rest.strip_prefix("for ") {
                    Some(r) => {
                        let r = r.trim();
                        let name = r.split_whitespace().next().unwrap_or("");
                        (Some(name), r[name.len()..].trim())
                    }
                    None => (None, rest),
                };
                let class = match target {
                    Some(t) => p.class(t),
                    None => None,
                };
                if p.class.notes.len() < 64 {
                    p.class.notes.push(Note {
                        text: super::wrap(&clean_label(text), 32),
                        class,
                    });
                }
                continue;
            }
            "classDef" => {
                let (names, style) = rest.split_once(char::is_whitespace).unwrap_or((rest, ""));
                for n in names.split(',') {
                    if p.defs.len() < 256 {
                        p.defs.insert(n.trim().to_owned(), parse_colors(style));
                        // fin2: a class's stroke width.
                        if let Some(w) = super::parse_outline(style).width {
                            p.def_widths.push((n.trim().to_owned(), w));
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
                            if let Some(w) = super::parse_outline(style).width {
                                p.widths.push((id.trim().to_owned(), w));
                            }
                        }
                    }
                }
                continue;
            }
            // mm-polish: `cssClass "A,B" name` gives classes their class.
            "cssClass" => {
                let (ids, name) = match rest.strip_prefix('"').and_then(|r| r.split_once('"')) {
                    Some((ids, name)) => (ids, name.trim()),
                    None => rest.split_once(char::is_whitespace).unwrap_or((rest, "")),
                };
                for id in ids.split(',') {
                    if let Some(&i) = p.ids.get(id.trim()) {
                        let c = &mut p.class.classes[i];
                        for n in name.split(',') {
                            if c.classes.len() < 8 && !n.trim().is_empty() {
                                c.classes.push(n.trim().to_owned());
                            }
                        }
                    }
                }
                continue;
            }
            // Links and callbacks are never followed.
            "click" | "link" | "callback" | "accTitle" | "accDescr" | "title" => continue,
            _ => {}
        }
        if let Some(a) = st.strip_prefix("<<") {
            // `<<interface>> Name`.
            if let Some((ann, name)) = a.split_once(">>") {
                if let Some(i) = p.class(name) {
                    p.class.classes[i].annotation = Some(ann.trim().chars().take(40).collect());
                    continue;
                }
            }
            return fail(no, "an annotation is written `<<interface>> ClassName`");
        }
        let (head, label) = split_label(st);
        if let Some((start, end, left, right, dashed)) = operator(head) {
            let (a, from_card) = side(&head[..start], false);
            let (b, to_card) = side(&head[end..], true);
            if a.is_empty() || b.is_empty() {
                return fail(no, "a relationship needs a class on both sides");
            }
            let (Some(from), Some(to)) = (p.class(&a), p.class(&b)) else {
                if p.class.classes.len() >= MAX_NODES {
                    continue;
                }
                return fail(
                    no,
                    format!(
                        "`{}` is not a relationship between two classes",
                        quote(head)
                    ),
                );
            };
            if p.class.relations.len() < MAX_EDGES {
                p.class.relations.push(Relation {
                    from,
                    to,
                    start: left,
                    end: right,
                    dashed,
                    label: label
                        .map(|l| super::wrap(&clean_label(l), 24))
                        .unwrap_or_default(),
                    from_card: clean_label(&from_card),
                    to_card: clean_label(&to_card),
                });
            }
            continue;
        }
        if let Some(member_text) = label {
            // `Name : +member`.
            let Some(i) = p.class(head) else {
                return fail(no, format!("`{}` is not a class name", quote(head)));
            };
            p.add_member(i, member_text);
            continue;
        }
        // A class mentioned alone, possibly with a body: `Name {`.
        let (decl, opens) = match st.find('{') {
            Some(i) => (&st[..i], true),
            None => (st, false),
        };
        match p.class(decl) {
            Some(i) => {
                if opens && !st.ends_with('}') {
                    body = Some((i, no));
                }
            }
            None => {
                return fail(
                    no,
                    format!("`{}` is not a class, a relationship or a member", quote(st)),
                )
            }
        }
    }
    if let Some((i, no)) = body {
        return fail(
            no,
            format!(
                "the body of `{}` is never closed with `}}`",
                p.class.classes[i].id
            ),
        );
    }
    if let Some(no) = ns_open {
        return fail(no, "the namespace is never closed with `}`");
    }
    let mut defs = std::mem::take(&mut p.defs);
    // fin-polish: `themeCSS` classes stand in for missing `classDef`s.
    for (name, style) in super::css_classes() {
        defs.entry(name).or_insert_with(|| parse_colors(&style));
    }
    for c in &mut p.class.classes {
        let mut colors = defs.get("default").copied().unwrap_or_default();
        for k in &c.classes {
            if let Some(d) = defs.get(k) {
                colors = colors.over(*d);
            }
            if let Some((_, w)) = p.def_widths.iter().rev().find(|(n, _)| n == k) {
                c.stroke_width = Some(*w);
            }
        }
        c.colors = colors;
    }
    for (id, colors) in std::mem::take(&mut p.styles) {
        if let Some(&i) = p.ids.get(&id) {
            p.class.classes[i].colors = p.class.classes[i].colors.over(colors);
        }
    }
    for (id, w) in std::mem::take(&mut p.widths) {
        if let Some(&i) = p.ids.get(&id) {
            p.class.classes[i].stroke_width = Some(w);
        }
    }
    Ok(p.class)
}

// ---------------------------------------------------------------- layout

const PAD_X: f32 = 12.0;

/// A box's size and the heights of its header and attribute rows.
struct Measured {
    size: Vec2,
    header: f32,
    attrs: f32,
    line: f32,
}

fn measure_class(c: &ClassBox, measure: &dyn Fn(&str) -> Vec2) -> Measured {
    let line = measure("Ag").y * 1.12;
    // fin-polish: the name is drawn bold.
    let name = measure(&super::label::bold(&c.label));
    let ann = c
        .annotation
        .as_ref()
        .map(|a| measure(&format!("«{a}»")) * 0.85);
    let header = name.y + ann.map_or(0.0, |a| a.y) + 14.0;
    let mut width = name.x.max(ann.map_or(0.0, |a| a.x));
    for m in c.attributes.iter().chain(&c.methods) {
        width = width.max(measure(&m.text).x);
    }
    // fin-polish: `class.hideEmptyMembersBox` drops empty compartments;
    // `class.padding` (5 by default) widens the box.
    let hide = super::setting_flag(&["class.hideEmptyMembersBox"]).unwrap_or(false)
        && c.attributes.is_empty()
        && c.methods.is_empty();
    let empty = if hide { 0.0 } else { 8.0 };
    let attrs = if c.attributes.is_empty() {
        empty
    } else {
        c.attributes.len() as f32 * line + 10.0
    };
    let methods = if c.methods.is_empty() {
        empty
    } else {
        c.methods.len() as f32 * line + 10.0
    };
    let width =
        width + super::setting(&["class.padding"], 0.0, 60.0).map_or(0.0, |p| (p - 5.0) * 2.0);
    Measured {
        size: Vec2::new((width + 2.0 * PAD_X).max(110.0), header + attrs + methods),
        header,
        attrs,
        line,
    }
}

/// A line's direction at its end, over the last few points.
pub(crate) fn end_dir(points: &[Pos2], over: f32) -> Option<(Pos2, Vec2)> {
    if points.len() < 2 {
        return None;
    }
    let tip = points[points.len() - 1];
    let mut from = points[points.len() - 2];
    for p in points.iter().rev().skip(1) {
        from = *p;
        if (tip - *p).length() >= over {
            break;
        }
    }
    let d = (tip - from).normalized();
    d.x.is_finite().then_some((tip, d))
}

/// A marker at a line's end; returns how far back the line should stop.
pub(crate) fn end_marker(points: &[Pos2], mark: Mark, out: &mut Vec<PlacedShape>) -> f32 {
    let Some((tip, d)) = end_dir(points, 10.0) else {
        return 0.0;
    };
    let n = Vec2::new(-d.y, d.x);
    match mark {
        Mark::Triangle => {
            let (l, w) = (13.0, 7.5);
            out.push(
                PlacedShape::new(ShapeKind::Polygon(vec![
                    tip,
                    tip - d * l + n * w,
                    tip - d * l - n * w,
                ]))
                .fill(Tone::Paper)
                .stroke(Tone::Line, 1.3),
            );
            l
        }
        Mark::Filled | Mark::Hollow => {
            let (l, w) = (16.0, 6.0);
            let shape = PlacedShape::new(ShapeKind::Polygon(vec![
                tip,
                tip - d * (l / 2.0) + n * w,
                tip - d * l,
                tip - d * (l / 2.0) - n * w,
            ]));
            out.push(if mark == Mark::Filled {
                shape.fill(Tone::Line).stroke(Tone::Line, 1.3)
            } else {
                shape.fill(Tone::Paper).stroke(Tone::Line, 1.3)
            });
            l
        }
        Mark::Arrow => {
            let (l, w) = (10.0, 5.5);
            out.push(
                PlacedShape::new(ShapeKind::Polyline(vec![
                    tip - d * l + n * w,
                    tip,
                    tip - d * l - n * w,
                ]))
                .stroke(Tone::Line, 1.4),
            );
            0.0
        }
        Mark::Lollipop => {
            let r = 6.0;
            out.push(
                PlacedShape::new(ShapeKind::Ellipse {
                    center: tip - d * r,
                    radius: Vec2::splat(r),
                })
                .fill(Tone::Paper)
                .stroke(Tone::Line, 1.3),
            );
            2.0 * r
        }
        Mark::None => 0.0,
    }
}

/// Shorten a polyline's end by `by`.
pub(crate) fn trim_end(points: &mut Vec<Pos2>, by: f32) {
    if by <= 0.0 || points.len() < 2 {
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

/// Text beside a line's end (cardinalities).
pub(crate) fn end_text(
    points: &[Pos2],
    text: &str,
    measure: &dyn Fn(&str) -> Vec2,
) -> Option<PlacedText> {
    if text.trim().is_empty() {
        return None;
    }
    let (tip, d) = end_dir(points, 12.0)?;
    let n = Vec2::new(-d.y, d.x);
    let s = measure(text) * 0.85;
    let along = if d.y.abs() > d.x.abs() {
        s.y / 2.0 + 4.0
    } else {
        s.x / 2.0 + 6.0
    };
    let across = if d.y.abs() > d.x.abs() {
        s.x / 2.0 + 9.0
    } else {
        s.y / 2.0 + 7.0
    };
    Some(
        PlacedText::new(text, tip - d * along + n * across)
            .size(0.85)
            .color(Tone::Muted),
    )
}

pub(crate) fn layout(c: &Class, measure: &dyn Fn(&str) -> Vec2) -> Placed {
    let measured: Vec<Measured> = c
        .classes
        .iter()
        .map(|k| measure_class(k, measure))
        .collect();
    let mut nodes: Vec<GNode> = measured
        .iter()
        .zip(&c.classes)
        .map(|(m, k)| GNode {
            size: m.size,
            cluster: k.namespace,
            shape: Shape::Rect,
            beside: None,
        })
        .collect();
    let mut edges: Vec<GEdge> = c
        .relations
        .iter()
        .map(|r| GEdge {
            from: End::Node(r.from),
            to: End::Node(r.to),
            label: (!r.label.is_empty()).then(|| measure(&r.label)),
        })
        .collect();
    let note_base = nodes.len();
    for n in &c.notes {
        let s = measure(&n.text) + Vec2::new(20.0, 14.0);
        nodes.push(GNode {
            size: s,
            cluster: n.class.and_then(|k| c.classes[k].namespace),
            shape: Shape::Rect,
            beside: n.class.map(|k| (k, true)),
        });
        if let Some(k) = n.class {
            edges.push(GEdge {
                from: End::Node(k),
                to: End::Node(nodes.len() - 1),
                label: None,
            });
        }
    }
    let graph = Graph {
        dir: c.dir,
        nodes,
        clusters: c
            .namespaces
            .iter()
            .map(|n| GCluster {
                parent: None,
                title: measure(n),
                dir: None,
            })
            .collect(),
        edges,
        node_gap: super::setting(&["class.nodeSpacing"], 0.0, 400.0).map_or(40.0, |v| v * 0.8),
        rank_gap: super::setting(&["class.rankSpacing"], 0.0, 400.0).map_or(56.0, |v| v * 1.12),
    };
    let laid = layered::layout(&graph, layered::Style::Orthogonal);
    let mut placed = Placed::default();
    let lines: Vec<&[Pos2]> = laid.lines.iter().map(|l| &l[..]).collect();
    for (i, n) in c.namespaces.iter().enumerate() {
        if let Some(r) = laid.clusters[i] {
            placed.boxes.push(PlacedBox::new(r, BoxKind::Group));
            let (at, crossed) = super::title_spot(r, measure(n), &lines, true);
            let mut t = PlacedText::new(n.clone(), at).strong().align(Align::Left);
            t.ground = crossed;
            placed.texts.push(t);
        }
    }
    for (i, r) in c.relations.iter().enumerate() {
        let full = &laid.lines[i];
        if full.len() < 2 {
            continue;
        }
        let back_end = end_marker(full, r.end, &mut placed.shapes);
        let mut rev: Vec<Pos2> = full.iter().rev().copied().collect();
        let back_start = end_marker(&rev, r.start, &mut placed.shapes);
        trim_end(&mut rev, back_start);
        rev.reverse();
        let mut pts = rev;
        trim_end(&mut pts, back_end);
        if let Some(t) = end_text(full, &r.to_card, measure) {
            placed.texts.push(t);
        }
        let back: Vec<Pos2> = full.iter().rev().copied().collect();
        if let Some(t) = end_text(&back, &r.from_card, measure) {
            placed.texts.push(t);
        }
        let mut line = PlacedLine::new(pts);
        line.dashed = r.dashed;
        placed.lines.push(line);
        if let (false, Some(at)) = (r.label.is_empty(), laid.labels[i]) {
            placed
                .texts
                .push(PlacedText::new(r.label.clone(), at).ground());
        }
    }
    for (j, n) in c.notes.iter().enumerate() {
        let rect = laid.nodes[note_base + j];
        placed.boxes.push(PlacedBox::new(rect, BoxKind::Note));
        placed
            .texts
            .push(PlacedText::new(n.text.clone(), rect.center()));
    }
    for line in &laid.lines[c.relations.len()..] {
        if line.len() >= 2 {
            placed
                .lines
                .push(PlacedLine::new(line.clone()).dashed().quiet());
        }
    }
    for (k, cls) in c.classes.iter().enumerate() {
        let rect = laid.nodes[k];
        let m = &measured[k];
        let (paint, text_tone) = author_paint(cls.colors);
        let mut b = PlacedBox::new(rect, BoxKind::Node(Shape::Rect));
        b.paint = paint;
        placed.boxes.push(b);
        // fin-polish: `style A stroke-width:3px`.
        if let Some(w) = cls.stroke_width {
            placed.box_widths.push((placed.boxes.len() - 1, w));
        }
        // fin-polish: `classText`.
        let ink = text_tone
            .or(super::var_tone("classText"))
            .unwrap_or(Tone::Ink);
        let mut y = rect.top() + 7.0;
        if let Some(a) = &cls.annotation {
            let t = format!("«{a}»");
            let s = measure(&t) * 0.85;
            placed.texts.push(
                PlacedText::new(t, pos2(rect.center().x, y + s.y / 2.0))
                    .size(0.85)
                    .color(text_tone.unwrap_or(Tone::Muted)),
            );
            y += s.y;
        }
        let s = measure(&cls.label);
        let mut name = PlacedText::new(cls.label.clone(), pos2(rect.center().x, y + s.y / 2.0))
            .strong()
            .color(ink);
        if cls
            .annotation
            .as_deref()
            .is_some_and(|a| a.eq_ignore_ascii_case("abstract"))
        {
            name = name.italic();
        }
        placed.texts.push(name);
        let sep = |y: f32| {
            PlacedLine::new(vec![pos2(rect.left(), y), pos2(rect.right(), y)])
                .quiet()
                .color(Tone::Accent)
        };
        let y1 = rect.top() + m.header;
        placed.lines.push(sep(y1));
        let y2 = y1 + m.attrs;
        placed.lines.push(sep(y2));
        for (list, top) in [(&cls.attributes, y1), (&cls.methods, y2)] {
            let mut y = top + 5.0;
            for mem in list {
                let s = measure(&mem.text);
                let center = pos2(rect.left() + PAD_X + s.x / 2.0, y + m.line / 2.0);
                let mut t = PlacedText::new(mem.text.clone(), center)
                    .align(Align::Left)
                    .color(ink);
                if mem.is_abstract {
                    t = t.italic();
                }
                placed.texts.push(t);
                if mem.is_static {
                    let uy = center.y + s.y / 2.0;
                    placed.shapes.push(
                        PlacedShape::new(ShapeKind::Polyline(vec![
                            pos2(center.x - s.x / 2.0, uy),
                            pos2(center.x + s.x / 2.0, uy),
                        ]))
                        .stroke(ink, 0.9),
                    );
                }
                y += m.line;
            }
        }
    }
    let mut size = laid.size;
    for t in &placed.texts {
        let s = measure(&t.text) * t.size;
        size = size.max(t.center.to_vec2() + s / 2.0 + Vec2::splat(layered::MARGIN));
    }
    placed.size = size;
    // fin2: `class.diagramPadding`.
    super::pad_drawing(&mut placed, &["class.diagramPadding"]);
    placed
}
