//! Use case diagrams (`usecase-beta`; mm-flows slice): actors as people
//! (stick, hollow, awesome, or a neutral glyph for an icon), use cases as
//! ellipses or rectangles, business marks and stereotypes, system
//! boundaries (plain or package), JSON tables, notes, associations with
//! their end marks and labels, «include» and «extend», generalization, and
//! `classDef`/`class`/`style`/`:::` colours and edge widths, edge ids with
//! `animate`/`animation`, longer edges (`--->`), the `usecase` settings
//! (font sizes and weights, spacing, padding, `colorScheme: rotate`) and
//! the `usecase…` theme variables; laid out by hand: actors beside the
//! system's column of use cases.
use super::egui::{pos2, Pos2, Rect};
use super::flowkit::{
    self, dir_word, ident, label, marked, matching_brace, meta_pairs, person, quoted, Mark, Person,
};
use super::layered;
use super::{
    author_paint, fail, label as rich, parse_color, parse_colors, parse_outline, quote, wrap,
    Align, BoxKind, Colors, Dir, LineStyle, Outline, ParseError, Placed, PlacedBox, PlacedLine,
    PlacedShape, PlacedText, Shape, ShapeKind, Tone, Vec2, FONT, MAX_DEPTH, MAX_EDGES, MAX_GROUPS,
    MAX_NODES,
};
use std::collections::HashMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    Actor,
    Ellipse,
    Rect,
    Json,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Style {
    Normal,
    Hollow,
    Awesome,
    /// `@{ icon: "fa:user" }`: drawn as a neutral glyph with the name.
    Icon(String),
}
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Element {
    pub id: String,
    pub label: String,
    pub kind: Kind,
    pub style: Style,
    pub business: bool,
    pub stereotype: Option<String>,
    pub boundary: Option<usize>,
    pub classes: Vec<String>,
    pub colors: Colors,
    /// A JSON table's rows (path, value).
    pub rows: Vec<(String, String)>,
    /// Declared, not only named by a relationship.
    pub declared: bool,
}
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Boundary {
    pub id: String,
    pub title: String,
    pub package: bool,
    pub classes: Vec<String>,
    pub colors: Colors,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Rel {
    Association,
    Include,
    Extend,
    Generalization,
}
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Link {
    pub from: usize,
    pub to: usize,
    pub rel: Rel,
    pub label: String,
    pub start: Mark,
    pub end: Mark,
    pub id: Option<String>,
    pub classes: Vec<String>,
    pub colors: Colors,
    /// How many ranks long (`--->` is 2).
    pub length: usize,
    /// Width, dashes and how fast they run (`animate`, `animation`).
    pub outline: Outline,
}
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Note {
    pub target: usize,
    pub text: String,
}
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct UseCase {
    pub dir: Dir,
    pub elements: Vec<Element>,
    pub boundaries: Vec<Boundary>,
    pub links: Vec<Link>,
    pub notes: Vec<Note>,
    pub settings: Settings,
}
/// The `usecase` settings and theme variables.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Settings {
    /// Label sizes as multiples of `FONT`, and whether they are bold.
    pub actor_size: f32,
    pub actor_bold: bool,
    pub case_size: f32,
    pub case_bold: bool,
    pub node_spacing: Option<f32>,
    pub rank_spacing: Option<f32>,
    pub padding: Option<f32>,
    /// `colorScheme: rotate`: actors, then use cases, each a palette colour.
    pub rotate: bool,
    pub actor_bkg: Option<[u8; 3]>,
    pub actor_border: Option<[u8; 3]>,
    pub case_bkg: Option<[u8; 3]>,
    pub case_border: Option<[u8; 3]>,
    pub boundary_bkg: Option<[u8; 3]>,
    pub boundary_border: Option<[u8; 3]>,
    pub include: Option<[u8; 3]>,
    pub extend: Option<[u8; 3]>,
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            actor_size: 1.0,
            actor_bold: false,
            case_size: 1.0,
            case_bold: false,
            node_spacing: None,
            rank_spacing: None,
            padding: None,
            rotate: false,
            actor_bkg: None,
            actor_border: None,
            case_bkg: None,
            case_border: None,
            boundary_bkg: None,
            boundary_border: None,
            include: None,
            extend: None,
        }
    }
}
/// The settings of the diagram being read (front matter and directives).
fn read_settings() -> Settings {
    super::reading_config(|c| {
        let key = |k: &str| format!("usecase.{k}");
        let size = |k: &str| {
            c.number(&[&key(k)])
                .filter(|s| *s > 0.0)
                .map_or(1.0, |s| (s / FONT).clamp(0.6, 2.4))
        };
        let bold = |k: &str| {
            c.get(&key(k)).is_some_and(|w| {
                let w = w.trim().to_ascii_lowercase();
                w == "bold" || w == "bolder" || w.parse::<f32>().is_ok_and(|n| n >= 600.0)
            })
        };
        let spacing = |k: &str| {
            c.number(&[&key(k)])
                .filter(|v| *v >= 0.0)
                .map(|v| v.min(400.0))
        };
        let color = |k: &str| c.get(&format!("themeVariables.{k}")).and_then(parse_color);
        Settings {
            actor_size: size("actorFontSize"),
            actor_bold: bold("actorFontWeight"),
            case_size: size("usecaseFontSize"),
            case_bold: bold("usecaseFontWeight"),
            node_spacing: spacing("nodeSpacing"),
            rank_spacing: spacing("rankSpacing"),
            padding: spacing("diagramPadding"),
            rotate: c
                .get(&key("colorScheme"))
                .is_some_and(|v| v.trim().eq_ignore_ascii_case("rotate")),
            actor_bkg: color("usecaseActorBkg"),
            actor_border: color("usecaseActorBorder"),
            case_bkg: color("usecaseBkg"),
            case_border: color("usecaseBorder"),
            boundary_bkg: color("usecaseBoundaryBkg"),
            boundary_border: color("usecaseBoundaryBorder"),
            include: color("usecaseIncludeLine"),
            extend: color("usecaseExtendLine"),
        }
    })
}
impl UseCase {
    pub(crate) fn actors(&self) -> usize {
        self.elements
            .iter()
            .filter(|e| e.kind == Kind::Actor)
            .count()
    }
    pub(crate) fn cases(&self) -> usize {
        self.elements
            .iter()
            .filter(|e| matches!(e.kind, Kind::Ellipse | Kind::Rect))
            .count()
    }
    pub(crate) fn summary(&self) -> String {
        let n = |count: usize, one: &str, many: &str| {
            format!("{count} {}", if count == 1 { one } else { many })
        };
        format!(
            "Use case diagram with {}, {} and {}",
            n(self.actors(), "actor", "actors"),
            n(self.cases(), "use case", "use cases"),
            n(self.links.len(), "relationship", "relationships")
        )
    }
}

// ---------------------------------------------------------------- parsing

struct Parser {
    uc: UseCase,
    ids: HashMap<String, usize>,
    boundary_ids: HashMap<String, usize>,
    link_ids: HashMap<String, usize>,
    open: Option<(usize, usize)>,
    class_defs: HashMap<String, Colors>,
    class_outlines: HashMap<String, Outline>,
    assigns: Vec<(String, String)>,
    styles: Vec<(String, Colors)>,
    style_outlines: Vec<(String, Outline)>,
    notes: Vec<(usize, String, String)>,
    /// Standalone `Id@{ … }` statements, applied at the end.
    metas: Vec<(usize, String, String)>,
}

/// What may follow an element: `@{ … }`, `<<Stereotype>>`, `:::classes`.
#[derive(Default)]
struct Suffix {
    meta: Vec<(String, String)>,
    stereotype: Option<String>,
    classes: Vec<String>,
}

fn suffix(rest: &str) -> Result<Suffix, String> {
    let mut s = Suffix::default();
    let mut r = rest.trim_start();
    if r.starts_with("@{") {
        let end = matching_brace(r, 1).ok_or("`@{` is never closed with `}`")?;
        s.meta = meta_pairs(&r[2..end]);
        r = r[end + 1..].trim_start();
    }
    if let Some(after) = r.strip_prefix("<<") {
        let end = after.find(">>").ok_or("`<<` is never closed with `>>`")?;
        let st = label(&after[..end]);
        if !st.is_empty() {
            s.stereotype = Some(st);
        }
        r = after[end + 2..].trim_start();
    }
    if let Some(after) = r.strip_prefix(":::") {
        let end = after.find(char::is_whitespace).unwrap_or(after.len());
        s.classes = after[..end]
            .split(',')
            .map(|c| c.trim().to_owned())
            .filter(|c| !c.is_empty())
            .take(8)
            .collect();
        r = after[end..].trim_start();
    }
    if r.starts_with("as ") {
        return Err(
            "`as` aliases are PlantUML; declare each actor with `actor Id(\"Label\")`".into(),
        );
    }
    if !r.is_empty() {
        return Err(format!(
            "`{}` follows a complete statement (one statement per line)",
            quote(r)
        ));
    }
    Ok(s)
}

/// `Id`, `Id("Label")`, `Id[Label]` or `"Quoted name"`: the id, the label
/// if one was given, the shape it asks for, and the rest.
fn element_head(s: &str) -> Result<Option<(String, Option<String>, Option<Kind>, &str)>, String> {
    let s = s.trim_start();
    if let Some((text, rest)) = quoted(s) {
        let id: String = text
            .trim()
            .chars()
            .map(|c| {
                if c.is_alphanumeric() || c == '_' {
                    c
                } else {
                    '_'
                }
            })
            .collect();
        if id.is_empty() {
            return Err("a quoted name is empty".into());
        }
        return Ok(Some((id, Some(label(text)), None, rest)));
    }
    let id = ident(s);
    if id.is_empty() {
        return Ok(None);
    }
    let rest = &s[id.len()..];
    let (open, close, kind) = if rest.starts_with('(') {
        ('(', ')', Kind::Ellipse)
    } else if rest.starts_with('[') {
        ('[', ']', Kind::Rect)
    } else {
        return Ok(Some((id.to_owned(), None, None, rest)));
    };
    let inner = &rest[1..];
    let (text, after) = if let Some((q, after)) = quoted(inner.trim_start()) {
        let after = after.trim_start();
        let after = after
            .strip_prefix(close)
            .ok_or_else(|| format!("`{open}` after `{id}` is never closed with `{close}`"))?;
        (q.to_owned(), after)
    } else {
        let end = inner
            .find(close)
            .ok_or_else(|| format!("`{open}` after `{id}` is never closed with `{close}`"))?;
        (inner[..end].to_owned(), &inner[end + 1..])
    };
    Ok(Some((id.to_owned(), Some(label(&text)), Some(kind), after)))
}

impl Parser {
    fn element(&mut self, id: &str, kind: Kind, declared: bool) -> Result<Option<usize>, String> {
        if let Some(&i) = self.ids.get(id) {
            let e = &mut self.uc.elements[i];
            let actor = kind == Kind::Actor;
            if declared && (e.kind == Kind::Actor) != actor {
                return Err(format!(
                    "`{id}` is already {}",
                    if e.kind == Kind::Actor {
                        "an actor"
                    } else {
                        "a use case (declare actors before their relationships)"
                    }
                ));
            }
            if declared && e.kind == Kind::Json && kind != Kind::Json {
                return Err(format!("`{id}` is already a JSON table"));
            }
            return Ok(Some(i));
        }
        if self.uc.elements.len() >= MAX_NODES {
            return Ok(None);
        }
        self.uc.elements.push(Element {
            id: id.to_owned(),
            label: id.to_owned(),
            kind,
            style: Style::Normal,
            business: false,
            stereotype: None,
            boundary: None,
            classes: Vec::new(),
            colors: Colors::default(),
            rows: Vec::new(),
            declared,
        });
        let i = self.uc.elements.len() - 1;
        self.ids.insert(id.to_owned(), i);
        Ok(Some(i))
    }

    fn apply_meta(&mut self, i: usize, meta: &[(String, String)]) -> Result<(), String> {
        let e = &mut self.uc.elements[i];
        for (k, v) in meta {
            match k.as_str() {
                "type" if e.kind == Kind::Actor => {
                    e.style = match v.as_str() {
                        "hollow" => Style::Hollow,
                        "awesome" => Style::Awesome,
                        "normal" | "default" => Style::Normal,
                        other => return Err(format!("`{other}` is not an actor type")),
                    }
                }
                "icon" if e.kind == Kind::Actor => e.style = Style::Icon(flowkit::short(v, 40)),
                "business" => {
                    e.business = matches!(v.as_str(), "true" | "yes");
                    if e.business && !matches!(e.kind, Kind::Actor | Kind::Ellipse) {
                        return Err(
                            "only actors and ellipse use cases can be business elements".into()
                        );
                    }
                }
                "label" => e.label = label(v),
                other => return Err(format!("`{other}` is not a key `{}` takes", e.id)),
            }
        }
        if e.business && matches!(e.style, Style::Awesome | Style::Icon(_)) {
            return Err("an awesome or icon actor cannot be a business element".into());
        }
        Ok(())
    }

    fn declare(&mut self, actor: bool, text: &str) -> Result<(), String> {
        let Some((id, lab, shape, rest)) = element_head(text)? else {
            return Err(format!("`{}` is not a declaration", quote(text)));
        };
        let kind = if actor {
            Kind::Actor
        } else {
            shape.unwrap_or(Kind::Ellipse)
        };
        let suffix = suffix(rest)?;
        let Some(i) = self.element(&id, kind, true)? else {
            return Ok(());
        };
        {
            let e = &mut self.uc.elements[i];
            if !actor && (!e.declared || shape.is_some()) {
                e.kind = kind;
            }
            e.declared = true;
            if let Some(l) = lab {
                e.label = l;
            }
            if suffix.stereotype.is_some() {
                e.stereotype = suffix.stereotype.clone();
            }
            for c in &suffix.classes {
                if e.classes.len() < 8 {
                    e.classes.push(c.clone());
                }
            }
        }
        self.apply_meta(i, &suffix.meta)?;
        if let Some((b, _)) = self.open {
            let e = &mut self.uc.elements[i];
            match e.boundary {
                Some(other) if other != b => {
                    return Err(format!(
                        "`{id}` already belongs to the boundary `{}`",
                        self.uc.boundaries[other].id
                    ))
                }
                _ => e.boundary = Some(b),
            }
        }
        Ok(())
    }

    /// An end of a relationship (`None` past the element limit).
    fn endpoint<'a>(&mut self, s: &'a str) -> Result<(Option<usize>, &'a str), String> {
        let Some((id, lab, shape, rest)) = element_head(s)? else {
            return Err("a relationship needs an actor or use case at each end".into());
        };
        let Some(i) = self.element(&id, shape.unwrap_or(Kind::Ellipse), false)? else {
            return Ok((None, rest));
        };
        if let Some(l) = lab {
            let e = &mut self.uc.elements[i];
            e.label = l;
            if let Some(k) = shape {
                if e.kind != Kind::Actor {
                    e.kind = k;
                }
            }
        }
        Ok((Some(i), rest))
    }

    /// A relationship, if `st` is one.
    fn relationship(&mut self, st: &str) -> Result<bool, String> {
        if !has_operator(st) {
            return Ok(false);
        }
        let (a, rest) = self.endpoint(st)?;
        let mut r = rest.trim_start();
        // An edge id: `name@-->`.
        let mut edge_id = None;
        let word = ident(r);
        if !word.is_empty() && r[word.len()..].starts_with('@') {
            let after = &r[word.len() + 1..];
            if after.starts_with(['-', '.', '<', 'o', 'x']) {
                edge_id = Some(word.to_owned());
                r = after;
            }
        }
        let (rel, start, end, label_text, after) = operator(r)?;
        // Extra dashes ask for a longer edge: its longest run of dashes,
        // outside the label.
        let op = &r[..r.len() - after.len()];
        let op_plain: String = match op.find('"') {
            Some(i) => {
                let j = op.rfind('"').unwrap_or(i);
                format!("{}{}", &op[..i], &op[j + 1..])
            }
            None => op.to_owned(),
        };
        let run = op_plain
            .split(|c: char| c != '-')
            .map(str::len)
            .max()
            .unwrap_or(2);
        let length = run.saturating_sub(1).clamp(1, 6);
        let (b, rest) = self.endpoint(after)?;
        if !rest.trim().is_empty() {
            return Err(format!(
                "`{}` follows a complete relationship (one statement per line; relationships do not chain)",
                quote(rest)
            ));
        }
        let (Some(a), Some(b)) = (a, b) else {
            return Ok(true);
        };
        let (ka, kb) = (self.uc.elements[a].kind, self.uc.elements[b].kind);
        let case = |k: Kind| matches!(k, Kind::Ellipse | Kind::Rect);
        match rel {
            Rel::Include | Rel::Extend if !(case(ka) && case(kb)) => {
                return Err(format!(
                    "«{}» joins two use cases",
                    if rel == Rel::Include {
                        "include"
                    } else {
                        "extend"
                    }
                ))
            }
            Rel::Generalization
                if !((ka == Kind::Actor && kb == Kind::Actor) || (case(ka) && case(kb))) =>
            {
                return Err("generalization joins two actors or two use cases".into())
            }
            Rel::Association
                if (ka == Kind::Json || kb == Kind::Json)
                    && !(matches!(start, Mark::None | Mark::Arrow)
                        && matches!(end, Mark::None | Mark::Arrow)) =>
            {
                return Err("a JSON table joins with `-->`, `<--` or `--` only".into())
            }
            _ => {}
        }
        if self.uc.links.len() >= MAX_EDGES {
            return Ok(true);
        }
        if let Some(id) = &edge_id {
            self.link_ids.insert(id.clone(), self.uc.links.len());
        }
        self.uc.links.push(Link {
            from: a,
            to: b,
            rel,
            label: label_text,
            start,
            end,
            id: edge_id,
            classes: Vec::new(),
            colors: Colors::default(),
            length,
            outline: Outline::default(),
        });
        Ok(true)
    }
}

/// Whether a line has a relationship operator outside quotes and brackets.
fn has_operator(st: &str) -> bool {
    let (mut quote, mut depth) = (false, 0i32);
    let b = st.as_bytes();
    for (i, &c) in b.iter().enumerate() {
        match c {
            b'"' => quote = !quote,
            b'(' | b'[' | b'{' if !quote => depth += 1,
            b')' | b']' | b'}' if !quote => depth -= 1,
            b'-' if !quote && depth <= 0 && b.get(i + 1) == Some(&b'-') => return true,
            b'.' if !quote && depth <= 0 && st[i..].starts_with("..>") => return true,
            _ => {}
        }
    }
    false
}

type Op<'a> = (Rel, Mark, Mark, String, &'a str);

/// The operator at the start of `r` and the text after it.
fn operator(r: &str) -> Result<Op<'_>, String> {
    let dashes = |s: &str| s.bytes().take_while(|&c| c == b'-').count();
    let no_extra = |n: usize, what: &str| -> Result<(), String> {
        if n > 2 {
            Err(format!("{what} takes no extra dashes"))
        } else {
            Ok(())
        }
    };
    if let Some(after) = r.strip_prefix("..>") {
        let after = after.trim_start();
        let after = after
            .strip_prefix(':')
            .ok_or("`..>` is followed by `: include` or `: extend`")?
            .trim_start();
        let word = ident(after);
        let rel = match word {
            "include" => Rel::Include,
            "extend" => Rel::Extend,
            _ => return Err("`..>` is followed by `: include` or `: extend`".into()),
        };
        return Ok((
            rel,
            Mark::None,
            Mark::Open,
            String::new(),
            &after[word.len()..],
        ));
    }
    if let Some(after) = r.strip_prefix('<') {
        let n = dashes(after);
        if n < 2 {
            return Err(format!("`{}` is not a relationship", quote(r)));
        }
        return Ok((
            Rel::Association,
            Mark::Arrow,
            Mark::None,
            String::new(),
            &after[n..],
        ));
    }
    for (c, mark) in [('o', Mark::Circle), ('x', Mark::Cross)] {
        if r.starts_with(c) && dashes(&r[1..]) >= 2 {
            let n = dashes(&r[1..]);
            no_extra(n, if c == 'o' { "`o--`" } else { "`x--`" })?;
            return Ok((
                Rel::Association,
                mark,
                Mark::None,
                String::new(),
                &r[1 + n..],
            ));
        }
    }
    let n = dashes(r);
    if n < 2 {
        return Err(format!("`{}` is not a relationship", quote(r)));
    }
    let after = &r[n..];
    if let Some(rest) = after.strip_prefix("|>") {
        no_extra(n, "`--|>`")?;
        return Ok((
            Rel::Generalization,
            Mark::None,
            Mark::Triangle,
            String::new(),
            rest,
        ));
    }
    if let Some(rest) = after.strip_prefix('>') {
        return Ok((
            Rel::Association,
            Mark::None,
            Mark::Arrow,
            String::new(),
            rest,
        ));
    }
    for (c, mark) in [('o', Mark::Circle), ('x', Mark::Cross)] {
        if after.starts_with(c) && after[1..].starts_with(char::is_whitespace) {
            no_extra(n, if c == 'o' { "`--o`" } else { "`--x`" })?;
            return Ok((
                Rel::Association,
                Mark::None,
                mark,
                String::new(),
                &after[1..],
            ));
        }
    }
    // `-- label -->`: a label, then the rest of the operator.
    if n == 2 && after.starts_with(char::is_whitespace) {
        let t = after.trim_start();
        let (text, tail) = if let Some((q, tail)) = quoted(t) {
            (Some(q.to_owned()), tail.trim_start())
        } else if let Some(at) = t.find(" --").or_else(|| t.find("--")) {
            let at = if t[at..].starts_with(' ') { at + 1 } else { at };
            (Some(t[..at].trim().to_owned()), &t[at..])
        } else {
            (None, t)
        };
        if let Some(text) = text {
            let m = dashes(tail);
            if m >= 2 {
                let rest = &tail[m..];
                let (end, rest) = if let Some(rest) = rest.strip_prefix('>') {
                    (Mark::Arrow, rest)
                } else if rest.starts_with('o') && rest[1..].starts_with(char::is_whitespace) {
                    (Mark::Circle, &rest[1..])
                } else if rest.starts_with('x') && rest[1..].starts_with(char::is_whitespace) {
                    (Mark::Cross, &rest[1..])
                } else {
                    (Mark::None, rest)
                };
                return Ok((
                    Rel::Association,
                    Mark::None,
                    end,
                    wrap(&label(&text), 24),
                    rest,
                ));
            }
            if text.starts_with('"') || quoted(t).is_some() {
                return Err("a labelled relationship goes on with `-->` or `--`".into());
            }
        }
    }
    Ok((
        Rel::Association,
        Mark::None,
        Mark::None,
        String::new(),
        after,
    ))
}

/// A strict JSON object's leaves as (path, value) rows.
fn json_rows(text: &str) -> Result<Vec<(String, String)>, String> {
    struct J<'a> {
        s: &'a [u8],
        i: usize,
        rows: Vec<(String, String)>,
    }
    impl J<'_> {
        fn ws(&mut self) {
            while self.i < self.s.len() && self.s[self.i].is_ascii_whitespace() {
                self.i += 1;
            }
        }
        fn string(&mut self) -> Result<String, String> {
            // At a `"`.
            self.i += 1;
            let start = self.i;
            let mut out = Vec::new();
            while self.i < self.s.len() {
                match self.s[self.i] {
                    b'"' => {
                        self.i += 1;
                        return Ok(String::from_utf8_lossy(&out).into_owned());
                    }
                    b'\\' => {
                        self.i += 1;
                        if let Some(&c) = self.s.get(self.i) {
                            out.push(match c {
                                b'n' => b' ',
                                b't' => b' ',
                                other => other,
                            });
                        }
                        self.i += 1;
                    }
                    c => {
                        out.push(c);
                        self.i += 1;
                    }
                }
                if self.i - start > 4096 {
                    break;
                }
            }
            Err("a JSON string is never closed".into())
        }
        fn value(&mut self, path: &str, depth: usize) -> Result<(), String> {
            self.ws();
            if depth > MAX_DEPTH {
                return Err(format!("JSON nests more than {MAX_DEPTH} deep"));
            }
            match self.s.get(self.i) {
                Some(b'{') => self.object(path, depth + 1),
                Some(b'[') => {
                    self.i += 1;
                    let mut k = 0;
                    loop {
                        self.ws();
                        if self.s.get(self.i) == Some(&b']') {
                            self.i += 1;
                            return Ok(());
                        }
                        self.value(&format!("{path}[{k}]"), depth + 1)?;
                        k += 1;
                        self.ws();
                        match self.s.get(self.i) {
                            Some(b',') => self.i += 1,
                            Some(b']') => {
                                self.i += 1;
                                return Ok(());
                            }
                            _ => return Err("a JSON list needs `,` or `]`".into()),
                        }
                    }
                }
                Some(b'"') => {
                    let v = self.string()?;
                    self.row(path, v);
                    Ok(())
                }
                Some(_) => {
                    let start = self.i;
                    while self.i < self.s.len()
                        && !matches!(self.s[self.i], b',' | b'}' | b']')
                        && !self.s[self.i].is_ascii_whitespace()
                    {
                        self.i += 1;
                    }
                    let v = String::from_utf8_lossy(&self.s[start..self.i]).into_owned();
                    let ok = matches!(v.as_str(), "true" | "false" | "null")
                        || v.parse::<f64>().is_ok_and(f64::is_finite);
                    if !ok {
                        return Err(format!("`{}` is not a JSON value", quote(&v)));
                    }
                    self.row(path, v);
                    Ok(())
                }
                None => Err("the JSON ends too soon".into()),
            }
        }
        fn row(&mut self, path: &str, v: String) {
            if self.rows.len() < 48 {
                self.rows
                    .push((flowkit::short(path, 40), flowkit::short(&v, 40)));
            }
        }
        fn object(&mut self, path: &str, depth: usize) -> Result<(), String> {
            self.i += 1;
            loop {
                self.ws();
                match self.s.get(self.i) {
                    Some(b'}') => {
                        self.i += 1;
                        return Ok(());
                    }
                    Some(b'"') => {}
                    _ => return Err("a JSON key is a quoted string".into()),
                }
                let key = self.string()?;
                self.ws();
                if self.s.get(self.i) != Some(&b':') {
                    return Err("a JSON key is followed by `:`".into());
                }
                self.i += 1;
                let p = if path.is_empty() {
                    key
                } else {
                    format!("{path}.{key}")
                };
                self.value(&p, depth)?;
                self.ws();
                match self.s.get(self.i) {
                    Some(b',') => self.i += 1,
                    Some(b'}') => {
                        self.i += 1;
                        return Ok(());
                    }
                    _ => return Err("a JSON object needs `,` or `}`".into()),
                }
            }
        }
    }
    let t = text.trim();
    if !t.starts_with('{') {
        return Err("a JSON table holds an object `{ … }`".into());
    }
    let mut j = J {
        s: t.as_bytes(),
        i: 0,
        rows: Vec::new(),
    };
    j.object("", 0)?;
    j.ws();
    if j.i < j.s.len() {
        return Err("text follows the JSON object".into());
    }
    Ok(j.rows)
}

pub(crate) fn parse(lines: &[(usize, &str)]) -> Result<UseCase, ParseError> {
    let mut p = Parser {
        uc: UseCase {
            dir: Dir::Right,
            elements: Vec::new(),
            boundaries: Vec::new(),
            links: Vec::new(),
            notes: Vec::new(),
            settings: Settings::default(),
        },
        ids: HashMap::new(),
        boundary_ids: HashMap::new(),
        link_ids: HashMap::new(),
        open: None,
        class_defs: HashMap::new(),
        class_outlines: HashMap::new(),
        assigns: Vec::new(),
        styles: Vec::new(),
        style_outlines: Vec::new(),
        notes: Vec::new(),
        metas: Vec::new(),
    };
    for (no, text) in flowkit::join_open(lines, 200) {
        let st = text.trim();
        if st.is_empty() || st.starts_with("%%") {
            continue;
        }
        statement(&mut p, st, no).map_err(|message| ParseError { line: no, message })?;
    }
    if let Some((b, no)) = p.open {
        return fail(
            no,
            format!(
                "the boundary `{}` is never closed with `end`",
                p.uc.boundaries[b].id
            ),
        );
    }
    // Later metadata, notes and colours.
    for (no, id, inner) in std::mem::take(&mut p.metas) {
        let meta = meta_pairs(&inner);
        if let Some(&i) = p.ids.get(&id) {
            p.apply_meta(i, &meta)
                .map_err(|message| ParseError { line: no, message })?;
        } else if let Some(&b) = p.boundary_ids.get(&id) {
            for (k, v) in &meta {
                if k == "type" {
                    p.uc.boundaries[b].package = v == "package";
                }
            }
        } else if let Some(&l) = p.link_ids.get(&id) {
            // `animate` and `animation`: the edge's dashes run.
            let o = &mut p.uc.links[l].outline;
            for (k, v) in &meta {
                match k.as_str() {
                    "animate" => {
                        o.flow = Some(if v.trim() == "true" {
                            o.flow.filter(|f| *f > 0.0).unwrap_or(FLOW_SLOW)
                        } else {
                            0.0
                        })
                    }
                    "animation" => {
                        o.flow = Some(match v.trim() {
                            "fast" => FLOW_FAST,
                            "none" => 0.0,
                            _ => FLOW_SLOW,
                        })
                    }
                    _ => {}
                }
            }
        } else {
            return fail(
                no,
                format!("`{id}` is not an element, a boundary or an edge"),
            );
        }
    }
    for (no, target, text) in std::mem::take(&mut p.notes) {
        match p.ids.get(&target).copied() {
            Some(i) if p.uc.elements[i].kind != Kind::Json => {
                p.uc.notes.push(Note { target: i, text })
            }
            _ => {
                return fail(
                    no,
                    format!("a note is for an actor or a use case, and `{target}` is neither"),
                )
            }
        }
    }
    let default = p.class_defs.get("default").copied().unwrap_or_default();
    for (id, name) in std::mem::take(&mut p.assigns) {
        if let Some(&i) = p.ids.get(&id) {
            if p.uc.elements[i].classes.len() < 8 {
                p.uc.elements[i].classes.push(name);
            }
        } else if let Some(&b) = p.boundary_ids.get(&id) {
            p.uc.boundaries[b].classes.push(name);
        } else if let Some(&l) = p.link_ids.get(&id) {
            p.uc.links[l].classes.push(name);
        }
    }
    let paint = |classes: &[String], defs: &HashMap<String, Colors>| {
        classes
            .iter()
            .fold(default, |c, name| defs.get(name).map_or(c, |d| c.over(*d)))
    };
    for e in &mut p.uc.elements {
        e.colors = paint(&e.classes, &p.class_defs);
    }
    for b in &mut p.uc.boundaries {
        b.colors = b.classes.iter().fold(Colors::default(), |c, name| {
            p.class_defs.get(name).map_or(c, |d| c.over(*d))
        });
    }
    for l in &mut p.uc.links {
        l.colors = l.classes.iter().fold(Colors::default(), |c, name| {
            p.class_defs.get(name).map_or(c, |d| c.over(*d))
        });
        for name in &l.classes {
            if let Some(o) = p.class_outlines.get(name) {
                l.outline = merge(l.outline, *o);
            }
        }
    }
    for (id, o) in std::mem::take(&mut p.style_outlines) {
        if let Some(&l) = p.link_ids.get(&id) {
            p.uc.links[l].outline = merge(p.uc.links[l].outline, o);
        }
    }
    for (id, colors) in std::mem::take(&mut p.styles) {
        if let Some(&i) = p.ids.get(&id) {
            p.uc.elements[i].colors = p.uc.elements[i].colors.over(colors);
        } else if let Some(&b) = p.boundary_ids.get(&id) {
            p.uc.boundaries[b].colors = p.uc.boundaries[b].colors.over(colors);
        } else if let Some(&l) = p.link_ids.get(&id) {
            p.uc.links[l].colors = p.uc.links[l].colors.over(colors);
        }
    }
    p.uc.settings = read_settings();
    Ok(p.uc)
}

/// Dash speeds (points a second), as the flowchart's.
const FLOW_FAST: f32 = 60.0;
const FLOW_SLOW: f32 = 22.0;

/// An outline over another: what `top` sets wins.
fn merge(base: Outline, top: Outline) -> Outline {
    Outline {
        width: top.width.or(base.width),
        dash: top.dash.or(base.dash),
        flow: top.flow.or(base.flow),
    }
}

fn statement(p: &mut Parser, st: &str, no: usize) -> Result<(), String> {
    let word = st.split_whitespace().next().unwrap_or("");
    let after = st[word.len()..].trim();
    let inside = p.open.is_some();
    let only_declarations = || -> Result<(), String> {
        if inside {
            Err("a system boundary holds only actor and use case declarations".into())
        } else {
            Ok(())
        }
    };
    match word {
        "direction" => {
            only_declarations()?;
            p.uc.dir = dir_word(after).ok_or("`direction` is TB, TD, BT, LR or RL")?;
            Ok(())
        }
        "actor" => {
            if after.is_empty() {
                return Err("`actor` needs an id".into());
            }
            p.declare(true, after)
        }
        "systemBoundary" => {
            if inside {
                return Err("system boundaries do not nest".into());
            }
            let Some((id, lab, _, rest)) = element_head(after)? else {
                return Err("`systemBoundary` needs an id or a quoted title".into());
            };
            if p.boundary_ids.contains_key(&id) {
                return Err(format!("the boundary `{id}` is already declared"));
            }
            let s = suffix(rest)?;
            if p.uc.boundaries.len() >= MAX_GROUPS {
                return Err(format!("more than {MAX_GROUPS} system boundaries"));
            }
            let package = s
                .meta
                .iter()
                .any(|(k, v)| k == "type" && v == "package");
            p.uc.boundaries.push(Boundary {
                title: lab.unwrap_or_else(|| label(&id)),
                id: id.clone(),
                package,
                classes: s.classes,
                colors: Colors::default(),
            });
            let b = p.uc.boundaries.len() - 1;
            p.boundary_ids.insert(id, b);
            p.open = Some((b, no));
            Ok(())
        }
        "end" if after.is_empty() => {
            if p.open.take().is_none() {
                return Err("`end` has no system boundary to close".into());
            }
            Ok(())
        }
        "note" => {
            only_declarations()?;
            let rest = after
                .strip_prefix("for ")
                .ok_or("a note is `note for Id \"text\"`")?
                .trim_start();
            let id = ident(rest);
            if id.is_empty() {
                return Err("a note is `note for Id \"text\"`".into());
            }
            let text = rest[id.len()..].trim();
            let text = if let Some((q, tail)) = quoted(text) {
                if !tail.trim().is_empty() {
                    return Err("text follows the note".into());
                }
                q.to_owned()
            } else {
                text.to_owned()
            };
            if text.trim().is_empty() {
                return Err("a note needs its text".into());
            }
            if p.notes.len() < MAX_NODES {
                p.notes.push((no, id.to_owned(), wrap(&label(&text), 32)));
            }
            Ok(())
        }
        "json" => {
            only_declarations()?;
            let id = ident(after);
            if id.is_empty() {
                return Err("`json` needs an id".into());
            }
            let rest = after[id.len()..].trim_start();
            let rest = rest
                .strip_prefix('@')
                .ok_or("a JSON table is `json Id@{ … }`")?;
            let end = matching_brace(rest, 0).ok_or("the JSON object is never closed with `}`")?;
            let rows = json_rows(&rest[..=end])?;
            let s = suffix(&rest[end + 1..])?;
            let Some(i) = p.element(id, Kind::Json, true)? else {
                return Ok(());
            };
            let e = &mut p.uc.elements[i];
            e.kind = Kind::Json;
            e.rows = rows;
            e.classes = s.classes;
            Ok(())
        }
        "classDef" => {
            only_declarations()?;
            let (names, style) = after.split_once(char::is_whitespace).unwrap_or((after, ""));
            if style.contains(';') && !style.trim_end().ends_with(';') {
                return Err("a style has no `;` inside".into());
            }
            let colors = parse_colors(style);
            let outline = parse_outline(style);
            for name in names.split(',') {
                if p.class_defs.len() < 256 {
                    p.class_defs.insert(name.trim().to_owned(), colors);
                    p.class_outlines.insert(name.trim().to_owned(), outline);
                }
            }
            Ok(())
        }
        "class" => {
            only_declarations()?;
            let (ids, names) = after
                .rsplit_once(char::is_whitespace)
                .ok_or("`class` names ids, then classes")?;
            for id in ids.split(',') {
                for name in names.split(',') {
                    if p.assigns.len() < 4 * MAX_NODES {
                        p.assigns.push((id.trim().to_owned(), name.trim().to_owned()));
                    }
                }
            }
            Ok(())
        }
        "style" => {
            only_declarations()?;
            let (id, style) = after
                .split_once(char::is_whitespace)
                .ok_or("`style` names an id, then its style")?;
            if style.contains(';') && !style.trim_end().ends_with(';') {
                return Err("a style has no `;` inside".into());
            }
            if p.styles.len() < 4 * MAX_NODES {
                p.styles.push((id.trim().to_owned(), parse_colors(style)));
                p.style_outlines
                    .push((id.trim().to_owned(), parse_outline(style)));
            }
            Ok(())
        }
        "title" | "accTitle" | "accDescr" => Ok(()),
        "skinparam" | "left" | "top" | "usecase" | "rectangle" | "package" => Err(format!(
            "`{word}` is PlantUML; Mermaid use case diagrams use `actor`, `systemBoundary` and `classDef`"
        )),
        _ => {
            // `Id@{ … }` on its own: metadata for something declared.
            let id = ident(st);
            if !id.is_empty() && st[id.len()..].starts_with("@{") {
                let rest = &st[id.len() + 1..];
                let end = matching_brace(rest, 0).ok_or("`@{` is never closed with `}`")?;
                if !rest[end + 1..].trim().is_empty() {
                    return Err("text follows the metadata".into());
                }
                p.metas.push((no, id.to_owned(), rest[1..end].to_owned()));
                return Ok(());
            }
            if p.relationship(st)? {
                if inside {
                    return Err(
                        "a system boundary holds only actor and use case declarations".into(),
                    );
                }
                return Ok(());
            }
            if st.contains(" as ") || st.starts_with(':') {
                return Err(format!(
                    "`{}` is PlantUML; declare each actor with `actor Id(\"Label\")`",
                    quote(st)
                ));
            }
            p.declare(false, st)
        }
    }
}

// ---------------------------------------------------------------- layout

const FIGURE: f32 = 42.0;

struct Size {
    size: Vec2,
    text: Vec2,
    stereo: Vec2,
}

fn stereo_text(e: &Element) -> Option<String> {
    e.stereotype.as_ref().map(|s| format!("«{s}»"))
}

/// A label's size and look: actors and use cases take their settings.
fn label_look(e: &Element, st: &Settings) -> (f32, bool) {
    match e.kind {
        Kind::Actor => (st.actor_size, st.actor_bold),
        Kind::Ellipse | Kind::Rect => (st.case_size, st.case_bold),
        Kind::Json => (1.0, true),
    }
}

/// fin2: `actorFontFamily` and `usecaseFontFamily`.
fn label_family(e: &Element) -> Option<String> {
    match e.kind {
        Kind::Actor => super::typefaces::family(&["usecase.actorFontFamily"]),
        Kind::Ellipse | Kind::Rect => super::typefaces::family(&["usecase.usecaseFontFamily"]),
        Kind::Json => None,
    }
}

fn size_of(e: &Element, measure: &dyn Fn(&str) -> Vec2, st: &Settings) -> Size {
    let (k, bold) = label_look(e, st);
    // fin2: the label in its kind's family.
    let family = label_family(e);
    let named = super::typefaces::in_family(family.as_deref(), measure);
    let label_measure: &dyn Fn(&str) -> Vec2 = &named;
    let text = if bold {
        label_measure(&rich::bold(&e.label))
    } else {
        label_measure(&e.label)
    } * k;
    let stereo = stereo_text(e).map_or(Vec2::ZERO, |s| measure(&s) * 0.85);
    let size = match e.kind {
        Kind::Actor => {
            let icon = match &e.style {
                Style::Icon(name) => measure(name) * 0.8,
                _ => Vec2::ZERO,
            };
            let w = text.x.max(stereo.x).max(icon.x).max(34.0) + 10.0;
            Vec2::new(w, FIGURE + 6.0 + stereo.y + text.y + icon.y + 4.0)
        }
        Kind::Ellipse => {
            let inner = Vec2::new(text.x.max(stereo.x), text.y + stereo.y);
            let w = (inner.x * 1.42 + 28.0).max(96.0);
            let h = (inner.y * 1.42 + 22.0).max(46.0);
            Vec2::new(w, h)
        }
        Kind::Rect => Vec2::new(text.x.max(stereo.x) + 30.0, text.y + stereo.y + 20.0),
        Kind::Json => {
            let row = measure("Ag").y * 0.9 + 6.0;
            let keys = e
                .rows
                .iter()
                .map(|(k, _)| measure(k).x * 0.9)
                .fold(0.0, f32::max);
            let vals = e
                .rows
                .iter()
                .map(|(_, v)| measure(v).x * 0.9)
                .fold(0.0, f32::max);
            let w = (keys + vals + 36.0).max(text.x + 28.0).max(90.0);
            Vec2::new(w, text.y + 14.0 + row * e.rows.len().max(1) as f32 + 6.0)
        }
    };
    Size { size, text, stereo }
}

/// Where an element sits: a column (negative: actors on the primary side,
/// zero: the use case column, positive: the secondary side), and its row
/// item in that column.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Item {
    Elem(usize),
    Note(usize),
}

/// Centres for items kept in order, each as near its wish as the gaps
/// allow (least squares; pool-adjacent-violators).
fn settle(want: &[f32], sep: &[f32]) -> Vec<f32> {
    let n = want.len();
    let mut off = vec![0f32; n];
    for i in 1..n {
        off[i] = off[i - 1] + sep[i - 1];
    }
    let mut pools: Vec<(f32, usize)> = Vec::with_capacity(n);
    for i in 0..n {
        pools.push((want[i] - off[i], 1));
        while pools.len() >= 2 {
            let (s2, c2) = pools[pools.len() - 1];
            let (s1, c1) = pools[pools.len() - 2];
            if s1 / c1 as f32 > s2 / c2 as f32 {
                pools.pop();
                *pools.last_mut().unwrap() = (s1 + s2, c1 + c2);
            } else {
                break;
            }
        }
    }
    let mut out = Vec::with_capacity(n);
    let mut i = 0;
    for (s, c) in pools {
        for _ in 0..c {
            out.push(s / c as f32 + off[i]);
            i += 1;
        }
    }
    out
}

const ROW_GAP: f32 = 20.0;
const COL_GAP: f32 = 72.0;
const PAD: f32 = 16.0;

/// Lay out a use case diagram the way they are drawn by hand: primary
/// actors on one side (actors they specialise beyond them), the system's
/// use cases in a column of boundaries, secondary actors and JSON tables
/// on the other side. Links between columns are smooth curves; links
/// inside a column join neighbours directly and others bow around.
pub(crate) fn layout(uc: &UseCase, measure: &dyn Fn(&str) -> Vec2) -> Placed {
    let n = uc.elements.len();
    let st = &uc.settings;
    let sizes: Vec<Size> = uc
        .elements
        .iter()
        .map(|e| size_of(e, measure, st))
        .collect();
    // Spacing: Mermaid's 50 is Note Lab's 20 between rows and 72 between
    // columns; padding 20 is a 12-point margin.
    let row_gap = st.node_spacing.map_or(ROW_GAP, |g| g * 0.4);
    let col_gap = st.rank_spacing.map_or(COL_GAP, |g| g * 1.44);
    let margin = st.padding.map_or(layered::MARGIN, |p| p * 0.6);
    let note_sizes: Vec<Vec2> = uc
        .notes
        .iter()
        .map(|nt| measure(&nt.text) + Vec2::new(22.0, 14.0))
        .collect();
    let dir = uc.dir;
    let horiz = matches!(dir, Dir::Right | Dir::Left);
    // (along, across) of a page size.
    let ab = |v: Vec2| if horiz { (v.x, v.y) } else { (v.y, v.x) };
    let case = |i: usize| matches!(uc.elements[i].kind, Kind::Ellipse | Kind::Rect);
    let mut mid: Vec<bool> = (0..n)
        .map(|i| case(i) || uc.elements[i].boundary.is_some())
        .collect();
    if !uc.boundaries.is_empty() {
        // A use case outside every boundary that only serves use cases
        // inside one sits beyond the system, on the secondary side.
        for i in 0..n {
            if !case(i) || uc.elements[i].boundary.is_some() {
                continue;
            }
            let mut any = false;
            let mut only_inside = true;
            for l in &uc.links {
                let other = if l.from == i {
                    l.to
                } else if l.to == i {
                    l.from
                } else {
                    continue;
                };
                any = true;
                only_inside &= case(other) && uc.elements[other].boundary.is_some();
            }
            if any && only_inside {
                mid[i] = false;
            }
        }
    }
    let middle = |i: usize| mid[i];
    // Columns: actors by the side they are written on.
    let mut col = vec![0i32; n];
    let mut score = vec![0i32; n];
    for l in &uc.links {
        if l.rel == Rel::Generalization {
            continue;
        }
        if !middle(l.from) && middle(l.to) {
            score[l.from] += 1;
        }
        if !middle(l.to) && middle(l.from) {
            score[l.to] -= 1;
        }
    }
    for i in 0..n {
        if !middle(i) {
            col[i] = if uc.elements[i].kind != Kind::Actor || score[i] < 0 {
                1
            } else {
                -1
            };
        }
    }
    // Specialised actors go beyond the actor they specialise.
    for _ in 0..n.min(8) {
        let mut changed = false;
        for l in &uc.links {
            if l.rel != Rel::Generalization || middle(l.from) || middle(l.to) {
                continue;
            }
            let parent = col[l.to];
            let want = parent + parent.signum();
            if want.abs() <= 4 && col[l.from] != want && col[l.from].abs() <= want.abs() {
                col[l.from] = want;
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
    let mut partners: Vec<Vec<usize>> = vec![Vec::new(); n];
    for l in &uc.links {
        if l.from != l.to && partners[l.from].len() < 64 {
            partners[l.from].push(l.to);
        }
        if l.from != l.to && partners[l.to].len() < 64 {
            partners[l.to].push(l.from);
        }
    }
    let mut notes_of: Vec<Vec<usize>> = vec![Vec::new(); n];
    for (j, nt) in uc.notes.iter().enumerate() {
        notes_of[nt.target].push(j);
    }
    // Initial keys of side elements: their order on their side.
    let mut key = vec![0f32; n];
    for c in [-1, 1] {
        let side: Vec<usize> = (0..n).filter(|&i| col[i] == c).collect();
        for (k, &i) in side.iter().enumerate() {
            key[i] = (k as f32 + 0.5) / side.len().max(1) as f32;
        }
    }
    // The use case column: boundaries in order, then elements outside them.
    let mut groups: Vec<(Option<usize>, Vec<usize>)> = uc
        .boundaries
        .iter()
        .enumerate()
        .map(|(b, _)| (Some(b), Vec::new()))
        .collect();
    groups.push((None, Vec::new()));
    let free = groups.len() - 1;
    for i in 0..n {
        if middle(i) {
            let g = uc.elements[i].boundary.unwrap_or(free);
            groups[g].1.push(i);
        }
    }
    let outside = |i: usize| partners[i].iter().filter(|&&p| !middle(p)).count();
    let mut placed_in = vec![false; n];
    let mut rows: Vec<(Option<usize>, Vec<Item>)> = Vec::new();
    for (b, members) in &groups {
        if b.is_none() && members.is_empty() {
            continue;
        }
        let mut core: Vec<(f32, usize)> = members
            .iter()
            .filter(|&&i| outside(i) > 0 || partners[i].is_empty())
            .map(|&i| {
                let ks: Vec<f32> = partners[i]
                    .iter()
                    .filter(|&&p| !middle(p))
                    .map(|&p| key[p])
                    .collect();
                let k = if ks.is_empty() {
                    2.0
                } else {
                    ks.iter().sum::<f32>() / ks.len() as f32
                };
                (k, i)
            })
            .collect();
        core.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut items = Vec::new();
        let emit = |start: usize, items: &mut Vec<Item>, placed_in: &mut Vec<bool>| {
            let mut stack = vec![start];
            while let Some(i) = stack.pop() {
                if placed_in[i] || items.len() > 4 * MAX_NODES {
                    continue;
                }
                placed_in[i] = true;
                items.push(Item::Elem(i));
                for &j in &notes_of[i] {
                    items.push(Item::Note(j));
                }
                // Satellites (linked only inside the column) follow.
                for &p in partners[i].iter().rev() {
                    if middle(p)
                        && !placed_in[p]
                        && outside(p) == 0
                        && uc.elements[p].boundary == uc.elements[i].boundary
                    {
                        stack.push(p);
                    }
                }
            }
        };
        for &(_, i) in &core {
            emit(i, &mut items, &mut placed_in);
        }
        for &i in members {
            emit(i, &mut items, &mut placed_in);
        }
        rows.push((*b, items));
    }
    // Side elements' notes follow them in their column.
    // Across positions in the use case column.
    let title_band = |b: usize| {
        let s = measure(&uc.boundaries[b].title);
        s.y + if uc.boundaries[b].package { 22.0 } else { 16.0 }
    };
    let mut row_of: HashMap<Item, usize> = HashMap::new();
    let mut flat: Vec<Item> = Vec::new();
    for (_, items) in &rows {
        for it in items {
            row_of.insert(*it, flat.len());
            flat.push(*it);
        }
    }
    let item_size = |it: Item| match it {
        Item::Elem(i) => ab(sizes[i].size),
        Item::Note(j) => ab(note_sizes[j]),
    };
    // Links between neighbouring rows, and their labels' room.
    let adjacent = |a: Item, b: Item| match (row_of.get(&a), row_of.get(&b)) {
        (Some(&x), Some(&y)) => x.abs_diff(y) == 1,
        _ => false,
    };
    let link_text = |l: &Link| match l.rel {
        Rel::Include => "«include»".to_owned(),
        Rel::Extend => "«extend»".to_owned(),
        _ => l.label.clone(),
    };
    let mut gap_after: HashMap<usize, f32> = HashMap::new();
    for l in &uc.links {
        let (a, b) = (Item::Elem(l.from), Item::Elem(l.to));
        if adjacent(a, b) {
            let t = link_text(l);
            let longer = 24.0 * (l.length.saturating_sub(1)) as f32;
            let need = if t.is_empty() {
                row_gap + 10.0
            } else {
                ab(measure(&t)).1 + 36.0
            } + longer;
            let r = row_of[&a].min(row_of[&b]);
            let g = gap_after.entry(r).or_insert(row_gap);
            *g = g.max(need);
        }
    }
    let mut center_c: HashMap<Item, f32> = HashMap::new();
    let mut group_span: Vec<(Option<usize>, f32, f32)> = Vec::new();
    let mut c = 0.0f32;
    // Titles sit at the top of a boundary: across the column when it runs
    // down the page, along it otherwise.
    let tb_title = if horiz {
        0.0
    } else {
        (0..uc.boundaries.len()).map(title_band).fold(0.0, f32::max)
    };
    for (b, items) in &rows {
        let start = c;
        if let Some(b) = b {
            c += if horiz { title_band(*b) } else { 0.0 } + PAD;
        }
        for (k, it) in items.iter().enumerate() {
            if k > 0 {
                let r = row_of[it] - 1;
                c += gap_after.get(&r).copied().unwrap_or(match it {
                    Item::Note(_) => 12.0,
                    _ => row_gap,
                });
            }
            let s = item_size(*it).1;
            center_c.insert(*it, c + s / 2.0);
            c += s;
        }
        if let Some(b) = b {
            if items.is_empty() {
                c += 30.0;
            }
            c += PAD;
            if !horiz {
                // Wide enough for the title.
                let t = measure(&uc.boundaries[*b].title).x
                    + if uc.boundaries[*b].package {
                        40.0
                    } else {
                        24.0
                    };
                let extra = t - (c - start);
                if extra > 0.0 {
                    for it in items {
                        if let Some(v) = center_c.get_mut(it) {
                            *v += extra / 2.0;
                        }
                    }
                    c += extra;
                }
            }
        }
        group_span.push((*b, start, c));
        c += 28.0;
    }
    let middle_extent = (c - 28.0).max(0.0);
    // Side columns: each element as near its partners as the gaps allow.
    let mut cols: Vec<i32> = col.iter().copied().filter(|&k| k != 0).collect();
    cols.sort_unstable();
    cols.dedup();
    // Inner columns first, so outer ones can follow their parents.
    let mut by_reach = cols.clone();
    by_reach.sort_by_key(|k| k.abs());
    let unit = |i: usize| {
        let mut s = item_size(Item::Elem(i)).1;
        for &j in &notes_of[i] {
            s += 10.0 + item_size(Item::Note(j)).1;
        }
        s
    };
    for &k in &by_reach {
        let mut members: Vec<(f32, usize)> = (0..n)
            .filter(|&i| col[i] == k)
            .map(|i| {
                let known: Vec<f32> = partners[i]
                    .iter()
                    .filter_map(|p| center_c.get(&Item::Elem(*p)).copied())
                    .collect();
                let want = if known.is_empty() {
                    f32::NAN
                } else {
                    known.iter().sum::<f32>() / known.len() as f32
                };
                (want, i)
            })
            .collect();
        // Those with no placed partner keep their order after the rest.
        let mut last = 0.0f32;
        for m in &mut members {
            if m.0.is_nan() {
                m.0 = last + 1.0;
            }
            last = m.0;
        }
        members.sort_by(|a, b| a.0.total_cmp(&b.0));
        let want: Vec<f32> = members
            .iter()
            .map(|&(w, i)| w + (unit(i) - item_size(Item::Elem(i)).1) / 2.0)
            .collect();
        let sep: Vec<f32> = members
            .windows(2)
            .map(|w| (unit(w[0].1) + unit(w[1].1)) / 2.0 + 26.0)
            .collect();
        let at = settle(&want, &sep);
        for (m, &u) in members.iter().zip(&at) {
            let i = m.1;
            let top = u - unit(i) / 2.0;
            let s = item_size(Item::Elem(i)).1;
            center_c.insert(Item::Elem(i), top + s / 2.0);
            let mut y = top + s;
            for &j in &notes_of[i] {
                let ns = item_size(Item::Note(j)).1;
                y += 10.0;
                center_c.insert(Item::Note(j), y + ns / 2.0);
                y += ns;
            }
        }
    }
    // Along positions: columns side by side, with room for link labels.
    let col_of = |it: Item| match it {
        Item::Elem(i) => col[i],
        Item::Note(j) => col[uc.notes[j].target],
    };
    let mut all_cols = cols.clone();
    all_cols.push(0);
    all_cols.sort_unstable();
    all_cols.dedup();
    let along_size = |k: i32| {
        let mut w = 0.0f32;
        for (it, _) in center_c.iter() {
            if col_of(*it) == k {
                w = w.max(item_size(*it).0);
            }
        }
        w
    };
    // Bows: links inside a column that do not join neighbours.
    let right_links = uc
        .links
        .iter()
        .filter(|l| (col[l.from] > 0) != (col[l.to] > 0) && (middle(l.from) || middle(l.to)))
        .count();
    let left_links = uc
        .links
        .iter()
        .filter(|l| (col[l.from] < 0) != (col[l.to] < 0) && (middle(l.from) || middle(l.to)))
        .count();
    let bow_side = if right_links <= left_links { 1.0 } else { -1.0 };
    let mut bows: Vec<Option<usize>> = vec![None; uc.links.len()];
    let mut bow_room = 0.0f32;
    let mut levels = 0usize;
    for (i, l) in uc.links.iter().enumerate() {
        if col[l.from] == col[l.to]
            && l.from != l.to
            && !adjacent(Item::Elem(l.from), Item::Elem(l.to))
        {
            bows[i] = Some(levels.min(12));
            levels += 1;
            let t = link_text(l);
            let half = if t.is_empty() {
                0.0
            } else {
                ab(measure(&t)).0 / 2.0
            };
            bow_room = bow_room.max(18.0 + 10.0 * levels.min(12) as f32 + half);
        }
    }
    let note_bows = uc
        .notes
        .iter()
        .enumerate()
        .filter(|(j, nt)| !adjacent(Item::Elem(nt.target), Item::Note(*j)) && col[nt.target] == 0)
        .count();
    if note_bows > 0 {
        bow_room = bow_room.max(18.0 + 10.0 * (levels + note_bows).min(14) as f32);
    }
    let has_box = !uc.boundaries.is_empty();
    let mut col_start: HashMap<i32, f32> = HashMap::new();
    let mut a = margin;
    let mut mid_core = (0.0f32, 0.0f32);
    for (idx, &k) in all_cols.iter().enumerate() {
        if idx > 0 {
            let prev = all_cols[idx - 1];
            let mut gap = if prev != 0 && k != 0 {
                col_gap * 0.6
            } else {
                col_gap
            };
            for l in &uc.links {
                let (x, y) = (col[l.from].min(col[l.to]), col[l.from].max(col[l.to]));
                if x <= prev && y >= k {
                    let t = link_text(l);
                    if !t.is_empty() {
                        gap = gap.max(ab(measure(&t)).0 + 44.0);
                    }
                    // Longer edges (`--->`) want more room.
                    gap = gap.max(col_gap + 40.0 * l.length.saturating_sub(1) as f32);
                }
            }
            a += gap;
        }
        let mut w = along_size(k);
        if k == 0 {
            let pad = if has_box { PAD } else { 0.0 };
            let up = dir == Dir::Up;
            let lead =
                pad + if bow_side < 0.0 { bow_room } else { 0.0 } + if up { 0.0 } else { tb_title };
            let trail =
                pad + if bow_side > 0.0 { bow_room } else { 0.0 } + if up { tb_title } else { 0.0 };
            for (b, _, _) in &group_span {
                if let Some(b) = b {
                    let t = measure(&uc.boundaries[*b].title);
                    let need = if uc.boundaries[*b].package {
                        t.x + 40.0
                    } else {
                        t.x + 24.0
                    };
                    w = w.max(if horiz { need - lead - trail } else { 0.0 });
                }
            }
            mid_core = (a + lead, a + lead + w);
            col_start.insert(k, a + lead);
            a += lead + w + trail;
        } else {
            col_start.insert(k, a);
            a += w;
        }
    }
    let total_along = a + margin;
    let (title_lead, title_trail) = if dir == Dir::Up {
        (0.0, tb_title)
    } else {
        (tb_title, 0.0)
    };
    // Across: everything shifted below the margin.
    let lo = center_c
        .iter()
        .map(|(it, &cc)| cc - item_size(*it).1 / 2.0)
        .chain(group_span.iter().map(|g| g.1))
        .fold(f32::INFINITY, f32::min);
    let shift = margin - if lo.is_finite() { lo } else { 0.0 };
    let along_center = |it: Item| {
        let k = col_of(it);
        if k == 0 {
            (mid_core.0 + mid_core.1) / 2.0
        } else {
            col_start[&k] + along_size(k) / 2.0
        }
    };
    let page = |a: f32, c: f32| -> Pos2 {
        match dir {
            Dir::Right => pos2(a, c),
            Dir::Left => pos2(total_along - a, c),
            Dir::Down => pos2(c, a),
            Dir::Up => pos2(c, total_along - a),
        }
    };
    let page_size = |it: Item| match it {
        Item::Elem(i) => sizes[i].size,
        Item::Note(j) => note_sizes[j],
    };
    let rect_of = |it: Item| -> Rect {
        let cc = center_c.get(&it).copied().unwrap_or(0.0) + shift;
        Rect::from_center_size(page(along_center(it), cc), page_size(it))
    };
    let along_v = match dir {
        Dir::Right => Vec2::new(1.0, 0.0),
        Dir::Left => Vec2::new(-1.0, 0.0),
        Dir::Down => Vec2::new(0.0, 1.0),
        Dir::Up => Vec2::new(0.0, -1.0),
    };
    let across_v = if horiz {
        Vec2::new(0.0, 1.0)
    } else {
        Vec2::new(1.0, 0.0)
    };
    let mut placed = Placed::default();
    // Boundaries.
    for (b, start, end) in &group_span {
        let Some(b) = *b else { continue };
        let boundary = &uc.boundaries[b];
        let a0 = mid_core.0 - PAD - title_lead - if bow_side < 0.0 { bow_room } else { 0.0 };
        let a1 = mid_core.1 + PAD + title_trail + if bow_side > 0.0 { bow_room } else { 0.0 };
        let r = Rect::from_two_pos(page(a0, start + shift), page(a1, end + shift));
        // Numbered by palette position, unless the theme sets one colour.
        let rgb = |c: Option<[u8; 3]>| c.map(|[r, g, b]| Tone::Rgb(r, g, b, 255));
        let tone = rgb(st.boundary_border).unwrap_or(Tone::Series(b as u8));
        let (paint, text) = author_paint(boundary.colors);
        let fill = paint
            .and_then(|p| p.fill)
            .or(rgb(st.boundary_bkg))
            .unwrap_or(Tone::Group);
        let stroke = paint.and_then(|p| p.stroke).unwrap_or(tone);
        let s = measure(&rich::bold(&boundary.title));
        if boundary.package {
            let tab = Rect::from_min_size(r.min, Vec2::new(s.x + 26.0, s.y + 12.0));
            let body = Rect::from_min_max(pos2(r.left(), tab.bottom()), r.max);
            for rect in [tab, body] {
                placed.shapes.push(
                    PlacedShape::new(ShapeKind::Rect { rect, radius: 3.0 })
                        .fill(fill)
                        .stroke(stroke, 1.3)
                        .back(),
                );
            }
            placed.texts.push(
                PlacedText::new(boundary.title.clone(), tab.center())
                    .strong()
                    .color(text.unwrap_or(Tone::Ink)),
            );
        } else {
            placed.shapes.push(
                PlacedShape::new(ShapeKind::Rect {
                    rect: r,
                    radius: 6.0,
                })
                .fill(fill)
                .stroke(stroke, 1.3)
                .back(),
            );
            placed.texts.push(
                PlacedText::new(
                    boundary.title.clone(),
                    pos2(r.center().x, r.top() + 8.0 + s.y / 2.0),
                )
                .strong()
                .color(text.unwrap_or(Tone::Ink)),
            );
        }
    }
    // Ends spread along each side of an element, by where the other end is.
    let rects: Vec<Rect> = (0..n).map(|i| rect_of(Item::Elem(i))).collect();
    let across_of = |p: Pos2| p.to_vec2().dot(across_v);
    let mut side_links: HashMap<(usize, i8), Vec<(f32, usize, bool)>> = HashMap::new();
    for (i, l) in uc.links.iter().enumerate() {
        if col[l.from] == col[l.to] {
            continue;
        }
        let forward = col[l.from] < col[l.to];
        let (sf, st) = if forward { (1i8, -1i8) } else { (-1, 1) };
        side_links.entry((l.from, sf)).or_default().push((
            across_of(rects[l.to].center()),
            i,
            true,
        ));
        side_links.entry((l.to, st)).or_default().push((
            across_of(rects[l.from].center()),
            i,
            false,
        ));
    }
    let mut offsets: HashMap<(usize, bool), f32> = HashMap::new();
    for ((e, _), list) in &mut side_links {
        list.sort_by(|a, b| a.0.total_cmp(&b.0));
        let m = list.len();
        let el = &uc.elements[*e];
        let room = match el.kind {
            Kind::Actor => 0.0,
            Kind::Ellipse => ab(sizes[*e].size).1 * 0.38,
            _ => ab(sizes[*e].size).1 * 0.7,
        };
        let step = if m > 1 {
            (room / (m - 1) as f32).min(12.0)
        } else {
            0.0
        };
        for (k, &(_, link, is_from)) in list.iter().enumerate() {
            let off = (k as f32 - (m - 1) as f32 / 2.0) * step;
            offsets.insert((link, is_from), off);
        }
    }
    let anchor = |i: usize, toward: Vec2, off: f32| -> Pos2 {
        let r = rects[i];
        let e = &uc.elements[i];
        let perp = Vec2::new(-toward.y, toward.x).abs();
        match e.kind {
            Kind::Ellipse => {
                let (rx, ry) = (r.width() / 2.0, r.height() / 2.0);
                let c = r.center() + perp * off;
                let along_r = if toward.x.abs() > 0.5 { rx } else { ry };
                let across_r = if toward.x.abs() > 0.5 { ry } else { rx };
                let k = (1.0 - (off / across_r).powi(2)).max(0.0).sqrt();
                c + toward * (along_r * k)
            }
            Kind::Actor => {
                let fig = Rect::from_center_size(
                    pos2(r.center().x, r.top() + 2.0 + FIGURE / 2.0),
                    Vec2::new(30.0, FIGURE),
                );
                if toward.x.abs() > 0.5 {
                    pos2(
                        if toward.x > 0.0 {
                            fig.right() + 2.0
                        } else {
                            fig.left() - 2.0
                        },
                        fig.center().y,
                    )
                } else if toward.y > 0.0 {
                    pos2(r.center().x, r.bottom() + 2.0)
                } else {
                    pos2(r.center().x, r.top() - 2.0)
                }
            }
            _ => {
                let half = r.size() / 2.0;
                r.center() + Vec2::new(toward.x * half.x, toward.y * half.y) + perp * off
            }
        }
    };
    let note_anchor = |j: usize, toward: Vec2| -> Pos2 {
        let r = rect_of(Item::Note(j));
        let half = r.size() / 2.0;
        r.center() + Vec2::new(toward.x * half.x, toward.y * half.y)
    };
    let bow_at = |level: usize| {
        let edge = if bow_side > 0.0 {
            mid_core.1
        } else {
            mid_core.0
        };
        edge + bow_side * (16.0 + 10.0 * level as f32)
    };
    let mut label_rects: Vec<Rect> = Vec::new();
    let mut put_label =
        |text: String, path: &[Pos2], tone: Option<Tone>, own: usize, placed: &mut Placed| {
            if text.is_empty() || path.len() < 2 {
                return;
            }
            let on_lines = |r: Rect, placed: &Placed| {
                placed.lines.iter().enumerate().any(|(i, l)| {
                    i != own
                        && l.points.windows(2).any(|w| {
                            (0..=6).any(|k| r.contains(w[0] + (w[1] - w[0]) * (k as f32 / 6.0)))
                        })
                })
            };
            let s = measure(&text) * if tone.is_some() { 0.92 } else { 1.0 };
            let total: f32 = path.windows(2).map(|w| (w[1] - w[0]).length()).sum();
            let point_at = |t: f32| {
                let mut left = total * t;
                for w in path.windows(2) {
                    let d = (w[1] - w[0]).length();
                    if d >= left {
                        return w[0] + (w[1] - w[0]) * (left / d.max(1e-3));
                    }
                    left -= d;
                }
                path[path.len() - 1]
            };
            let mut best = None;
            for strict in [true, false] {
                for t in [0.5, 0.4, 0.6, 0.3, 0.7, 0.22, 0.78] {
                    let p = point_at(t);
                    let r = Rect::from_center_size(p, s + Vec2::new(8.0, 4.0));
                    if !label_rects.iter().any(|q| q.intersects(r))
                        && !rects.iter().any(|q| q.intersects(r))
                        && (!strict || !on_lines(r, placed))
                    {
                        best = Some(p);
                        break;
                    }
                }
                if best.is_some() {
                    break;
                }
            }
            let best = best.unwrap_or_else(|| point_at(0.5));
            label_rects.push(Rect::from_center_size(best, s + Vec2::new(8.0, 4.0)));
            let mut t = PlacedText::new(text, best).ground();
            if let Some(tone) = tone {
                t = t.color(tone).size(0.92);
            }
            placed.texts.push(t);
        };
    // Relationships; their labels after all lines, to keep off them.
    let mut pending: Vec<(String, Vec<Pos2>, Option<Tone>, usize)> = Vec::new();
    for (i, l) in uc.links.iter().enumerate() {
        let (a, b) = (l.from, l.to);
        let mut pts: Vec<Pos2>;
        if col[a] != col[b] {
            let toward = if col[a] < col[b] { along_v } else { -along_v };
            let p0 = anchor(a, toward, offsets.get(&(i, true)).copied().unwrap_or(0.0));
            let p1 = anchor(b, -toward, offsets.get(&(i, false)).copied().unwrap_or(0.0));
            pts = vec![p0];
            flowkit::s_curve(p0, p1, toward, &mut pts);
        } else if a == b {
            let r = rects[a];
            let p = anchor(a, along_v * bow_side, 0.0);
            let out = along_v * bow_side * 26.0;
            pts = vec![
                p - across_v * 6.0,
                p - across_v * 6.0 + out,
                p + across_v * (r.height().min(r.width()) * 0.3 + 6.0) + out,
                p + across_v * 6.0,
            ];
            pts = flowkit::rounded(&pts, 8.0);
        } else if let Some(level) = bows[i] {
            let pa = anchor(a, along_v * bow_side, 0.0);
            let pb = anchor(b, along_v * bow_side, 0.0);
            let k = bow_at(level);
            let at = |p: Pos2| page(k, across_of(p));
            pts = flowkit::rounded(&[pa, at(pa), at(pb), pb], 10.0);
        } else {
            // Neighbours in a column: straight across.
            let down = across_of(rects[b].center()) > across_of(rects[a].center());
            let v = if down { across_v } else { -across_v };
            pts = vec![anchor(a, v, 0.0), anchor(b, -v, 0.0)];
        }
        let tone = match (l.colors.stroke, l.rel) {
            (Some([r, g, bl]), _) => Tone::Rgb(r, g, bl, 255),
            (None, Rel::Include) => st
                .include
                .map_or(Tone::Series(1), |[r, g, b]| Tone::Rgb(r, g, b, 255)),
            (None, Rel::Extend) => st
                .extend
                .map_or(Tone::Series(3), |[r, g, b]| Tone::Rgb(r, g, b, 255)),
            (None, _) => Tone::Line,
        };
        let (points, head, tail) = marked(&pts, l.start, l.end, tone, &mut placed.shapes);
        let mut line = PlacedLine::new(points);
        line.arrow_end = head;
        line.arrow_start = tail;
        line.dashed = matches!(l.rel, Rel::Include | Rel::Extend);
        if tone != Tone::Line {
            line.color = Some(tone);
        }
        placed.lines.push(line);
        // Widths, dashes and running dashes (`animate`).
        let o = l.outline;
        let speed = o.flow.unwrap_or(0.0);
        let dash = o.dash.or(if speed != 0.0 {
            Some(if matches!(l.rel, Rel::Include | Rel::Extend) {
                (5.0, 3.5)
            } else {
                (9.0, 5.0)
            })
        } else {
            None
        });
        let index = placed.lines.len() - 1;
        placed.style_line(
            index,
            LineStyle {
                width: o.width,
                dash,
                flow: speed,
                ..LineStyle::default()
            },
        );
        let stereo = matches!(l.rel, Rel::Include | Rel::Extend);
        pending.push((
            link_text(l),
            pts,
            stereo.then_some(tone),
            placed.lines.len() - 1,
        ));
    }
    for (text, path, tone, own) in pending {
        put_label(text, &path, tone, own, &mut placed);
    }
    // Notes and their dotted links.
    let mut note_level = levels;
    for (j, nt) in uc.notes.iter().enumerate() {
        let rect = rect_of(Item::Note(j));
        placed.boxes.push(PlacedBox::new(rect, BoxKind::Note));
        placed
            .texts
            .push(PlacedText::new(nt.text.clone(), rect.center()));
        let host = nt.target;
        let pts = if col[host] != 0 || adjacent(Item::Elem(host), Item::Note(j)) {
            vec![anchor(host, across_v, 0.0), note_anchor(j, -across_v)]
        } else {
            let pa = anchor(host, along_v * bow_side, 0.0);
            let pb = note_anchor(j, along_v * bow_side);
            let k = bow_at(note_level.min(14));
            note_level += 1;
            flowkit::rounded(
                &[pa, page(k, across_of(pa)), page(k, across_of(pb)), pb],
                10.0,
            )
        };
        placed
            .lines
            .push(PlacedLine::new(pts).dashed().color(Tone::Muted));
    }
    // Elements' colours: by role, the theme's, or one palette colour each
    // (`colorScheme: rotate`: actors first, then use cases).
    let mut slot = 0u8;
    let mut tint: Vec<Option<u8>> = vec![None; n];
    if st.rotate {
        for kinds in [[Kind::Actor, Kind::Actor], [Kind::Ellipse, Kind::Rect]] {
            for (i, e) in uc.elements.iter().enumerate() {
                if kinds.contains(&e.kind) {
                    tint[i] = Some(slot);
                    slot = slot.wrapping_add(1);
                }
            }
        }
    }
    // Elements.
    for (i, e) in uc.elements.iter().enumerate() {
        let from = placed.texts.len();
        draw_element(e, rects[i], &sizes[i], measure, &tint[i], st, &mut placed);
        // fin2: drawn in its kind's family.
        super::typefaces::tag(&mut placed, from, &e.label, label_family(e).as_deref());
    }
    let mut size = Vec2::new(total_along, middle_extent);
    if !horiz {
        size = Vec2::new(middle_extent, total_along);
    }
    for r in rects.iter() {
        size = size.max(r.max.to_vec2() + Vec2::splat(margin));
    }
    for s in &placed.shapes {
        if let ShapeKind::Rect { rect, .. } = &s.kind {
            size = size.max(rect.max.to_vec2() + Vec2::splat(margin));
        }
    }
    for b in &placed.boxes {
        size = size.max(b.rect.max.to_vec2() + Vec2::splat(margin));
    }
    for t in &placed.texts {
        let s = measure(&t.text) * t.size;
        size = size.max(t.center.to_vec2() + s / 2.0 + Vec2::splat(margin));
    }
    placed.size = size;
    placed
}

fn draw_element(
    e: &Element,
    rect: Rect,
    size: &Size,
    measure: &dyn Fn(&str) -> Vec2,
    tint: &Option<u8>,
    st: &Settings,
    placed: &mut Placed,
) {
    let rgb = |c: Option<[u8; 3]>| c.map(|[r, g, b]| Tone::Rgb(r, g, b, 255));
    let (paint, text_tone) = author_paint(e.colors);
    let (role_fill, role_stroke) = match e.kind {
        Kind::Actor => (rgb(st.actor_bkg), rgb(st.actor_border)),
        Kind::Ellipse | Kind::Rect => (rgb(st.case_bkg), rgb(st.case_border)),
        Kind::Json => (None, None),
    };
    let fill = paint
        .and_then(|p| p.fill)
        .or(tint.map(Tone::Soft))
        .or(role_fill)
        .unwrap_or(Tone::Node);
    let stroke = paint
        .and_then(|p| p.stroke)
        .or(tint.map(Tone::Series))
        .or(role_stroke)
        .unwrap_or(Tone::Accent);
    let paint =
        if paint.is_none() && (tint.is_some() || role_fill.is_some() || role_stroke.is_some()) {
            Some(super::Paint {
                fill: Some(fill),
                stroke: Some(stroke),
            })
        } else {
            paint
        };
    let ink = text_tone.unwrap_or(Tone::Ink);
    let stereo = stereo_text(e);
    let (k, bold) = label_look(e, st);
    let name = |at: Pos2| {
        let mut t = PlacedText::new(e.label.clone(), at).color(ink);
        if (k - 1.0).abs() > 0.01 {
            t = t.size(k);
        }
        if bold {
            t = t.strong();
        }
        t
    };
    match e.kind {
        Kind::Actor => {
            let top = pos2(rect.center().x, rect.top() + 2.0);
            let figure_ink = e
                .colors
                .stroke
                .map(|[r, g, b]| Tone::Rgb(r, g, b, 255))
                .or(tint.map(Tone::Series))
                .or(role_stroke)
                .unwrap_or(Tone::Accent);
            let head_fill = e
                .colors
                .fill
                .map(|[r, g, b]| Tone::Rgb(r, g, b, 255))
                .or(role_fill);
            match &e.style {
                Style::Normal => person(
                    top,
                    Person::Stick,
                    e.business,
                    figure_ink,
                    &mut placed.shapes,
                ),
                Style::Hollow => person(
                    top,
                    Person::Hollow,
                    e.business,
                    figure_ink,
                    &mut placed.shapes,
                ),
                Style::Awesome => {
                    person(top, Person::Awesome, false, figure_ink, &mut placed.shapes)
                }
                Style::Icon(icon) => {
                    let c = pos2(top.x, top.y + FIGURE / 2.0 - 2.0);
                    if super::icons::known(icon) {
                        // The icon's own drawing.
                        for part in
                            super::icons::glyph(icon, Rect::from_center_size(c, Vec2::splat(34.0)))
                        {
                            let sh = PlacedShape::new(part.kind);
                            placed.shapes.push(if part.fill {
                                sh.fill(figure_ink)
                            } else {
                                sh.stroke(figure_ink, part.width)
                            });
                        }
                    } else {
                        flowkit::neutral_glyph(c, figure_ink, &mut placed.shapes);
                    }
                }
            }
            // The theme's actor fill on the figure's head (and filled parts).
            if let Some(f) = head_fill {
                if let Some(head) = placed.shapes.iter_mut().rev().take(6).find(|s| {
                    matches!(s.kind, ShapeKind::Ellipse { .. }) && s.fill == Some(Tone::Node)
                }) {
                    head.fill = Some(f);
                }
            }
            let mut y = rect.top() + FIGURE + 6.0;
            if let Some(s) = stereo {
                placed.texts.push(
                    PlacedText::new(s, pos2(rect.center().x, y + size.stereo.y / 2.0))
                        .size(0.85)
                        .color(Tone::Muted),
                );
                y += size.stereo.y;
            }
            placed
                .texts
                .push(name(pos2(rect.center().x, y + size.text.y / 2.0)));
            y += size.text.y;
            if let Style::Icon(icon) = &e.style {
                if !super::icons::known(icon) {
                    let s = measure(icon) * 0.8;
                    placed.texts.push(
                        PlacedText::new(icon.clone(), pos2(rect.center().x, y + s.y / 2.0 + 1.0))
                            .size(0.8)
                            .color(Tone::Muted),
                    );
                }
            }
        }
        Kind::Ellipse | Kind::Rect => {
            if e.kind == Kind::Ellipse {
                placed.shapes.push(
                    PlacedShape::new(ShapeKind::Ellipse {
                        center: rect.center(),
                        radius: rect.size() / 2.0,
                    })
                    .fill(fill)
                    .stroke(stroke, 1.3),
                );
                if e.business {
                    // The business slash: a short stroke through the rim at
                    // the lower left, mostly outside.
                    let (c, r) = (rect.center(), rect.size() / 2.0);
                    let a = 135f32.to_radians();
                    let rim = pos2(c.x + r.x * a.cos(), c.y + r.y * a.sin());
                    let d = Vec2::new(0.6, -0.8);
                    placed.shapes.push(
                        PlacedShape::new(ShapeKind::Polyline(vec![rim - d * 7.0, rim + d * 3.5]))
                            .stroke(stroke, 1.6),
                    );
                }
            } else {
                let mut b = PlacedBox::new(rect, BoxKind::Node(Shape::Rect));
                b.paint = paint;
                placed.boxes.push(b);
            }
            let total = size.text.y + size.stereo.y;
            let mut y = rect.center().y - total / 2.0;
            if let Some(s) = stereo {
                placed.texts.push(
                    PlacedText::new(s, pos2(rect.center().x, y + size.stereo.y / 2.0))
                        .size(0.85)
                        .color(text_tone.unwrap_or(Tone::Muted)),
                );
                y += size.stereo.y;
            }
            placed
                .texts
                .push(name(pos2(rect.center().x, y + size.text.y / 2.0)));
        }
        Kind::Json => {
            let mut b = PlacedBox::new(rect, BoxKind::Node(Shape::Rect));
            b.paint = paint;
            placed.boxes.push(b);
            let head = size.text.y + 12.0;
            placed.texts.push(
                PlacedText::new(
                    e.label.clone(),
                    pos2(rect.center().x, rect.top() + head / 2.0),
                )
                .strong()
                .color(ink),
            );
            placed.lines.push(
                PlacedLine::new(vec![
                    pos2(rect.left(), rect.top() + head),
                    pos2(rect.right(), rect.top() + head),
                ])
                .quiet()
                .color(stroke),
            );
            let row = measure("Ag").y * 0.9 + 6.0;
            let keys = e
                .rows
                .iter()
                .map(|(k, _)| measure(k).x * 0.9)
                .fold(0.0, f32::max);
            let split = rect.left() + 12.0 + keys + 8.0;
            if !e.rows.is_empty() {
                placed.lines.push(
                    PlacedLine::new(vec![
                        pos2(split, rect.top() + head),
                        pos2(split, rect.bottom()),
                    ])
                    .quiet(),
                );
            }
            for (k, (key, value)) in e.rows.iter().enumerate() {
                let y = rect.top() + head + 3.0 + row * (k as f32 + 0.5);
                let ks = measure(key) * 0.9;
                let vs = measure(value) * 0.9;
                placed.texts.push(
                    PlacedText::new(key.clone(), pos2(rect.left() + 10.0 + ks.x / 2.0, y))
                        .size(0.9)
                        .align(Align::Left)
                        .color(Tone::Muted),
                );
                placed.texts.push(
                    PlacedText::new(value.clone(), pos2(split + 8.0 + vs.x / 2.0, y))
                        .size(0.9)
                        .align(Align::Left)
                        .color(ink),
                );
            }
        }
    }
}
