//! Agent flows (`agentflow`, `agentflow-beta`; mm-flows slice): steps with
//! the agentflow shapes (`task`, `tool`, `input`, `decision`, `refdoc`,
//! `action`) or any flowchart shape name, set in `@{ … }` metadata on one
//! line or over several; `connector` nodes; sequence (`-->`), reference
//! (`-.-`) and failure (`--x`) edges with labels and chains; `flow … end`
//! containers nested to any depth, `global … end` blocks whose nodes stay
//! at the top, containers folded with `view: collapsed`; tools bound to
//! connectors by `connectorRef` (drawn as a dotted link); `classDef`,
//! `class`, `style` and `:::` colours. Laid out in layers, containers as
//! blocks.
use super::egui::{pos2, Pos2, Rect};
use super::flowkit::{self, dir_word, matching_brace, meta_pairs};
use super::layered::{self, End, GCluster, GEdge, GNode, Graph};
use super::{
    author_paint, clean_label, node_size, parse_colors, parse_node, quote, shape_named, statements,
    variant_shapes, wrap, BoxKind, Colors, Cursor, Dir, Paint, ParseError, Placed, PlacedBox,
    PlacedLine, PlacedShape, PlacedText, Shape, ShapeKind, Tone, Variant, Vec2, MAX_DEPTH,
    MAX_EDGES, MAX_GROUPS, MAX_NODES,
};
use std::collections::HashMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Look {
    /// A flowchart shape.
    Plain(Shape, Variant),
    /// A lined document (`refdoc`, `lin-doc`, `doc`).
    Document,
    /// An external system (`connector`).
    Connector,
    /// A folded container.
    Folded,
}
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Step {
    pub id: String,
    pub label: String,
    pub look: Look,
    /// A second, smaller line: an input's value, a tool's connector, a
    /// connector's protocol, a folded container's size.
    pub note: Option<String>,
    pub group: Option<usize>,
    pub colors: Colors,
    pub classes: Vec<String>,
    pub connector_ref: Option<String>,
    /// Smaller muted lines under the label: `description`, then
    /// `instruction`, `model`, `params` and `returns` in one compact line.
    pub detail: Vec<String>,
    /// `w` and `h`: the least size.
    pub min_size: Vec2,
    declared: bool,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    Sequence,
    Reference,
    Failure,
    Line,
    Thick,
    Dotted,
    Circle,
    /// A tool's binding to its connector.
    Binding,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Tip {
    Step(usize),
    Flow(usize),
}
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Link {
    pub from: Tip,
    pub to: Tip,
    pub kind: Kind,
    pub label: String,
    /// `curve` and how fast its dashes run (`animate`, `animation`).
    pub curve: Option<super::Curve>,
    pub flow: Option<f32>,
}
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Container {
    pub id: String,
    pub label: String,
    pub parent: Option<usize>,
    pub collapsed: bool,
}
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Agentflow {
    pub dir: Dir,
    pub steps: Vec<Step>,
    pub links: Vec<Link>,
    pub flows: Vec<Container>,
    pub settings: Settings,
}
/// The `agentflow` settings and the theme variable for containers.
#[derive(Clone, Debug, PartialEq, Default)]
pub(crate) struct Settings {
    pub node_spacing: Option<f32>,
    pub rank_spacing: Option<f32>,
    pub padding: Option<f32>,
    pub curve: Option<super::Curve>,
    /// `flowContainerStroke` (else `secondaryBorderColor`).
    pub container_stroke: Option<[u8; 3]>,
}
fn read_settings() -> Settings {
    super::reading_config(|c| {
        let num = |k: &str| {
            c.number(&[&format!("agentflow.{k}")])
                .filter(|v| *v >= 0.0)
                .map(|v| v.min(400.0))
        };
        let color = |k: &str| {
            c.get(&format!("themeVariables.{k}"))
                .and_then(super::parse_color)
        };
        Settings {
            node_spacing: num("nodeSpacing"),
            rank_spacing: num("rankSpacing"),
            padding: num("diagramPadding"),
            curve: c
                .any(&["agentflow.curve", "flowchart.curve"])
                .and_then(super::Curve::named),
            container_stroke: color("flowContainerStroke").or(color("secondaryBorderColor")),
        }
    })
}
/// Dash speeds (points a second), as the flowchart's.
const FLOW_FAST: f32 = 60.0;
const FLOW_SLOW: f32 = 22.0;
impl Agentflow {
    pub(crate) fn summary(&self) -> String {
        let n = |count: usize, one: &str, many: &str| {
            format!("{count} {}", if count == 1 { one } else { many })
        };
        let links = self
            .links
            .iter()
            .filter(|l| l.kind != Kind::Binding)
            .count();
        format!(
            "Agent flow with {}, {} and {}",
            n(self.steps.len(), "step", "steps"),
            n(self.flows.len(), "flow", "flows"),
            n(links, "connection", "connections")
        )
    }
}

// ---------------------------------------------------------------- parsing

fn look_named(name: &str) -> Look {
    match name.trim().trim_matches('"').to_ascii_lowercase().as_str() {
        "task" => Look::Plain(Shape::Round, Variant::Plain),
        "tool" => Look::Plain(Shape::Rect, Variant::Subroutine),
        "input" => Look::Plain(Shape::Rect, Variant::LeanRight),
        "decision" => Look::Plain(Shape::Diamond, Variant::Plain),
        "action" => Look::Plain(Shape::Hexagon, Variant::Plain),
        "refdoc" | "lin-doc" | "lined-document" | "doc" | "document" | "docs" | "documents" => {
            Look::Document
        }
        "rect" | "rectangle" | "proc" | "process" => Look::Plain(Shape::Rect, Variant::Plain),
        other => {
            let (s, v) = shape_named(other);
            Look::Plain(s, v)
        }
    }
}

enum Open {
    Flow(usize),
    Global,
}

struct Parser {
    af: Agentflow,
    ids: HashMap<String, usize>,
    stack: Vec<(Open, usize)>,
    edge_ids: HashMap<String, usize>,
    metas: Vec<(usize, String, String)>,
    class_defs: HashMap<String, Colors>,
    assigns: Vec<(String, String)>,
    styles: Vec<(String, Colors)>,
}

impl Parser {
    fn group(&self) -> Option<usize> {
        match self.stack.last() {
            Some((Open::Flow(f), _)) => Some(*f),
            _ => None,
        }
    }
    fn step(
        &mut self,
        id: &str,
        label: Option<(String, Shape, Variant)>,
        declared: bool,
    ) -> Option<usize> {
        let group = self.group();
        let in_global = matches!(self.stack.last(), Some((Open::Global, _)));
        if let Some(&i) = self.ids.get(id) {
            let s = &mut self.af.steps[i];
            if let Some((l, shape, variant)) = label {
                s.label = l;
                s.look = Look::Plain(shape, variant);
            }
            if declared && !s.declared {
                s.declared = true;
                s.group = if in_global { None } else { group };
            }
            return Some(i);
        }
        if self.af.steps.len() >= MAX_NODES {
            return None;
        }
        let (l, look) = match label {
            Some((l, shape, variant)) => (l, Look::Plain(shape, variant)),
            None => (clean_label(id), Look::Plain(Shape::Rect, Variant::Plain)),
        };
        self.af.steps.push(Step {
            id: id.to_owned(),
            label: l,
            look,
            note: None,
            group: if in_global { None } else { group },
            colors: Colors::default(),
            classes: Vec::new(),
            connector_ref: None,
            detail: Vec::new(),
            min_size: Vec2::ZERO,
            declared,
        });
        self.ids.insert(id.to_owned(), self.af.steps.len() - 1);
        Some(self.af.steps.len() - 1)
    }
}

/// A step at the cursor: `id`, `id["Label"]`, `id{"Q?"}`, then `@{ … }`
/// and `:::class`. `Ok(None)` when there is none.
fn step_ref(p: &mut Parser, c: &mut Cursor<'_>) -> Result<Option<usize>, String> {
    c.ws();
    let r = c.rest();
    // `id@{ … }` with no label.
    let id_len = r
        .char_indices()
        .find(|(_, ch)| !(ch.is_alphanumeric() || *ch == '_'))
        .map_or(r.len(), |(i, _)| i);
    let (i, has_meta) = if id_len > 0 && r[id_len..].starts_with("@{") {
        let id = r[..id_len].to_owned();
        c.i += id_len;
        (p.step(&id, None, true), true)
    } else {
        let Some((id, label)) = parse_node(c)? else {
            return Ok(None);
        };
        let declared = label.is_some() || c.rest().starts_with("@{");
        (p.step(&id, label, declared), c.rest().starts_with("@{"))
    };
    if has_meta {
        let rest = c.rest();
        let end = matching_brace(rest, 1).ok_or("`@{` is never closed with `}`")?;
        let inner = rest[2..end].to_owned();
        c.i += end + 1;
        if let Some(i) = i {
            apply(p, i, &meta_pairs(&inner));
        }
    }
    if c.eat(":::") {
        let r = c.rest();
        let n = r
            .find(|ch: char| ch.is_whitespace() || ch == '-' || ch == '=' || ch == '.')
            .unwrap_or(r.len());
        if let Some(i) = i {
            let s = &mut p.af.steps[i];
            if s.classes.len() < 8 {
                s.classes.push(r[..n].to_owned());
            }
        }
        c.i += n;
    }
    Ok(i)
}

fn apply(p: &mut Parser, i: usize, meta: &[(String, String)]) {
    let s = &mut p.af.steps[i];
    let mut markdown = false;
    let mut details: Vec<String> = Vec::new();
    for (k, v) in meta {
        match k.as_str() {
            "shape" => s.look = look_named(v),
            "label" => s.label = wrap(&clean_label(v), 30),
            "labelType" => markdown = v.trim().eq_ignore_ascii_case("markdown"),
            "description" => {
                let d = flowkit::short(&flowkit::label(v), 60);
                if !d.is_empty() {
                    s.detail.insert(0, wrap(&d, 34));
                }
            }
            "instruction" => details.push(format!("“{}”", flowkit::short(&flowkit::label(v), 34))),
            "model" => details.push(format!("model {}", flowkit::short(v, 26))),
            "params" => details.push(format!("({})", flowkit::short(v, 26))),
            "returns" => details.push(format!("returns {}", flowkit::short(v, 20))),
            "icon" => {
                let name = v.trim();
                if !name.is_empty() && name.len() <= 40 {
                    s.label = format!(
                        "{}{}{} {}",
                        super::label::ICON,
                        name,
                        super::label::END,
                        s.label
                    );
                }
            }
            "w" | "width" => {
                if let Ok(w) = v.trim().trim_end_matches("px").parse::<f32>() {
                    s.min_size.x = w.clamp(0.0, 600.0);
                }
            }
            "h" | "height" => {
                if let Ok(h) = v.trim().trim_end_matches("px").parse::<f32>() {
                    s.min_size.y = h.clamp(0.0, 400.0);
                }
            }
            "class" => {
                for c in v.split([',', ' ']).filter(|c| !c.is_empty()).take(8) {
                    if s.classes.len() < 8 {
                        s.classes.push(c.to_owned());
                    }
                }
            }
            "style" => {
                if p.styles.len() < 4 * MAX_NODES {
                    p.styles.push((s.id.clone(), parse_colors(v)));
                }
            }
            "value" => s.note = Some(format!("= {}", flowkit::short(v, 32))),
            "example" if s.note.is_none() => {
                s.note = Some(format!("e.g. {}", flowkit::short(v, 30)))
            }
            "connectorRef" => {
                s.connector_ref = Some(v.clone());
                s.note = Some(format!("via {}", flowkit::short(v, 30)));
            }
            "protocol" if s.look == Look::Connector => s.note = Some(flowkit::short(v, 24)),
            _ => {}
        }
    }
    let s = &mut p.af.steps[i];
    if markdown {
        // The label read again as a Markdown string.
        let plain = super::label::plain(&s.label).replace('"', "'");
        s.label = wrap(&clean_label(&format!("\"`{plain}`\"")), 30);
    }
    if !details.is_empty() {
        let line = details.join(" · ");
        s.detail.push(wrap(&flowkit::short(&line, 80), 40));
    }
}

/// An edge at the cursor: its kind and label.
fn edge(c: &mut Cursor<'_>) -> Option<(Kind, String)> {
    c.ws();
    let start = c.i;
    // An edge id: `e1@-->`.
    let r = c.rest();
    let id_len = r
        .char_indices()
        .find(|(_, ch)| !(ch.is_alphanumeric() || *ch == '_'))
        .map_or(r.len(), |(i, _)| i);
    if id_len > 0 && r[id_len..].starts_with('@') && r[id_len + 1..].starts_with(['-', '=', '.']) {
        c.i += id_len + 1;
    }
    let read = |c: &mut Cursor<'_>| -> Option<Kind> {
        let r = c.rest();
        let run = r
            .chars()
            .take_while(|ch| matches!(ch, '-' | '=' | '.'))
            .count();
        if run < 2 {
            return None;
        }
        let body = &r[..run];
        let after = &r[run..];
        let end_word = |s: &str| s.is_empty() || s.starts_with(char::is_whitespace);
        let (kind, used) = if let Some(rest) = after.strip_prefix('>') {
            let _ = rest;
            (
                if body.contains('.') {
                    Kind::Dotted
                } else if body.contains('=') {
                    Kind::Thick
                } else {
                    Kind::Sequence
                },
                1,
            )
        } else if after.starts_with('x') && end_word(&after[1..]) && !body.contains('.') {
            (Kind::Failure, 1)
        } else if after.starts_with('o') && end_word(&after[1..]) && !body.contains('.') {
            (Kind::Circle, 1)
        } else if body.contains('.') && run >= 3 && body.ends_with('-') {
            (Kind::Reference, 0)
        } else if body.contains('=') && run >= 3 {
            (Kind::Thick, 0)
        } else if run >= 3 {
            (Kind::Line, 0)
        } else {
            return None;
        };
        c.i += run + used;
        Some(kind)
    };
    if let Some(kind) = read(c) {
        let mut label = String::new();
        c.ws();
        if c.eat("|") {
            let r = c.rest();
            let end = r.find('|')?;
            label = wrap(&clean_label(&r[..end]), 24);
            c.i += end + 1;
        }
        return Some((kind, label));
    }
    // `-- text -->`: an opener, the label, the rest.
    let r = c.rest();
    if r.starts_with("--") || r.starts_with("-.") || r.starts_with("==") {
        let tail = &r[2..];
        let closers = ["-->", "--x", "--o", "---", ".->", "-.-", "==>", "===", ".-"];
        let found = closers
            .iter()
            .filter_map(|p| tail.find(p).map(|i| (i, *p)))
            .min_by_key(|(i, _)| *i);
        if let Some((at, closer)) = found {
            let text = tail[..at].trim();
            if !text.is_empty() {
                let label = wrap(&clean_label(text), 24);
                c.i += 2 + at;
                if closer.starts_with('.') {
                    // `-. text .->`
                    c.i += 1;
                    let arrow = c.eat("->");
                    if !arrow {
                        c.eat("-");
                    }
                    return Some((if arrow { Kind::Dotted } else { Kind::Reference }, label));
                }
                if let Some(kind) = read(c) {
                    return Some((kind, label));
                }
            }
        }
    }
    c.i = start;
    None
}

pub(crate) fn parse(rest: &str, lines: &[(usize, &str)]) -> Result<Agentflow, ParseError> {
    let dir = rest
        .split(|c: char| c.is_whitespace() || c == ';')
        .next()
        .and_then(dir_word)
        .unwrap_or(Dir::Down);
    let mut p = Parser {
        af: Agentflow {
            dir,
            steps: Vec::new(),
            links: Vec::new(),
            flows: Vec::new(),
            settings: Settings::default(),
        },
        ids: HashMap::new(),
        stack: Vec::new(),
        edge_ids: HashMap::new(),
        metas: Vec::new(),
        class_defs: HashMap::new(),
        assigns: Vec::new(),
        styles: Vec::new(),
    };
    for (no, text) in flowkit::join_open(lines, 200) {
        for st in statements(&text) {
            let st = st.trim();
            if st.is_empty() || st.starts_with("%%") {
                continue;
            }
            statement(&mut p, st, no).map_err(|message| ParseError { line: no, message })?;
        }
    }
    if let Some((open, no)) = p.stack.last() {
        return super::fail(
            *no,
            match open {
                Open::Flow(f) => format!(
                    "the flow `{}` is never closed with `end`",
                    p.af.flows[*f].id
                ),
                Open::Global => "`global` is never closed with `end`".into(),
            },
        );
    }
    // Later metadata.
    for (no, id, inner) in std::mem::take(&mut p.metas) {
        let meta = meta_pairs(&inner);
        if let Some(f) = p.af.flows.iter().position(|f| f.id == id) {
            if p.ids.get(&id).is_none_or(|&i| !p.af.steps[i].declared) {
                for (k, v) in &meta {
                    if k == "view" {
                        p.af.flows[f].collapsed = v.eq_ignore_ascii_case("collapsed");
                    } else if k == "label" {
                        p.af.flows[f].label = clean_label(v);
                    }
                }
                continue;
            }
        }
        if let Some(&i) = p.ids.get(&id) {
            apply(&mut p, i, &meta);
        } else if let Some(&l) = p.edge_ids.get(&id) {
            // `curve`, `animate`, `animation`.
            if let Some(link) = p.af.links.get_mut(l) {
                for (k, v) in &meta {
                    match k.as_str() {
                        "curve" => link.curve = super::Curve::named(v),
                        "animate" => {
                            link.flow = Some(if v.trim() == "true" { FLOW_SLOW } else { 0.0 })
                        }
                        "animation" => {
                            link.flow = Some(match v.trim() {
                                "fast" => FLOW_FAST,
                                "none" => 0.0,
                                _ => FLOW_SLOW,
                            })
                        }
                        _ => {}
                    }
                }
            }
        } else {
            return super::fail(no, format!("`{id}` is not a step, a flow or an edge"));
        }
    }
    finish(p)
}

fn statement(p: &mut Parser, st: &str, no: usize) -> Result<(), String> {
    let word = st.split_whitespace().next().unwrap_or("");
    let after = st[word.len()..].trim();
    match word {
        "flow" | "subgraph" => {
            if p.stack.len() >= MAX_DEPTH {
                return Err(format!("flows nest more than {MAX_DEPTH} deep"));
            }
            if p.af.flows.len() >= MAX_GROUPS {
                return Err(format!("more than {MAX_GROUPS} flows"));
            }
            let mut c = Cursor { s: after, i: 0 };
            let (id, label) = match parse_node(&mut c)? {
                Some((id, Some((label, _, _)))) => (id, label),
                Some((id, None)) => {
                    let l = clean_label(&id);
                    (id, l)
                }
                None if after.starts_with('"') => {
                    let l = clean_label(after);
                    c.i = after.len();
                    (l.clone(), l)
                }
                None => return Err("`flow` needs an id".into()),
            };
            let mut collapsed = false;
            let r = c.rest().trim_start();
            if r.starts_with("@{") {
                let end = matching_brace(r, 1).ok_or("`@{` is never closed with `}`")?;
                for (k, v) in meta_pairs(&r[2..end]) {
                    if k == "view" {
                        collapsed = v.eq_ignore_ascii_case("collapsed");
                    }
                }
            }
            let parent = p.group();
            p.af.flows.push(Container {
                id,
                label,
                parent,
                collapsed,
            });
            p.stack.push((Open::Flow(p.af.flows.len() - 1), no));
            Ok(())
        }
        "global" if after.is_empty() => {
            p.stack.push((Open::Global, no));
            Ok(())
        }
        "end" if after.is_empty() => {
            if p.stack.pop().is_none() {
                return Err("`end` has no flow or `global` to close".into());
            }
            Ok(())
        }
        "connector" => {
            let mut c = Cursor { s: after, i: 0 };
            let Some(i) = step_ref(p, &mut c)? else {
                return Err("`connector` needs an id".into());
            };
            let s = &mut p.af.steps[i];
            s.look = Look::Connector;
            s.declared = true;
            if !c.done() {
                return Err(format!("`{}` follows the connector", quote(c.rest())));
            }
            Ok(())
        }
        "classDef" => {
            let (names, style) = after.split_once(char::is_whitespace).unwrap_or((after, ""));
            let colors = parse_colors(style);
            for name in names.split(',') {
                if p.class_defs.len() < 256 {
                    p.class_defs.insert(name.trim().to_owned(), colors);
                }
            }
            Ok(())
        }
        "class" => {
            if let Some((ids, name)) = after.rsplit_once(char::is_whitespace) {
                for id in ids.split(',') {
                    if p.assigns.len() < 4 * MAX_NODES {
                        p.assigns
                            .push((id.trim().to_owned(), name.trim().to_owned()));
                    }
                }
            }
            Ok(())
        }
        "style" => {
            if let Some((id, style)) = after.split_once(char::is_whitespace) {
                if p.styles.len() < 4 * MAX_NODES {
                    p.styles.push((id.trim().to_owned(), parse_colors(style)));
                }
            }
            Ok(())
        }
        "direction" | "title" | "accTitle" | "accDescr" | "linkStyle" | "click" => Ok(()),
        _ => {
            // `id@{ … }` alone: metadata for a step, a flow or an edge.
            let id_len = st
                .char_indices()
                .find(|(_, ch)| !(ch.is_alphanumeric() || *ch == '_'))
                .map_or(st.len(), |(i, _)| i);
            if id_len > 0 && st[id_len..].starts_with("@{") {
                let rest = &st[id_len + 1..];
                let end = matching_brace(rest, 0).ok_or("`@{` is never closed with `}`")?;
                if rest[end + 1..].trim().is_empty() {
                    let id = &st[..id_len];
                    let is_flow = p.af.flows.iter().any(|f| f.id == id);
                    if is_flow || p.edge_ids.contains_key(id) || !p.ids.contains_key(id) {
                        p.metas.push((no, id.to_owned(), rest[1..end].to_owned()));
                        if !is_flow && !p.edge_ids.contains_key(id) {
                            // A step declared by its metadata alone.
                            let mut c = Cursor { s: st, i: 0 };
                            p.metas.pop();
                            step_ref(p, &mut c)?;
                        }
                        return Ok(());
                    }
                }
            }
            chain(p, st)
        }
    }
}

fn chain(p: &mut Parser, st: &str) -> Result<(), String> {
    let mut c = Cursor { s: st, i: 0 };
    let full = |p: &Parser| p.af.steps.len() >= MAX_NODES;
    let Some(mut prev) = step_ref(p, &mut c)? else {
        if full(p) {
            return Ok(());
        }
        return Err(format!(
            "`{}` is not a step, an edge or a statement",
            quote(st)
        ));
    };
    while !c.done() {
        // An edge id, remembered for later metadata.
        let r = c.rest().trim_start();
        let id_len = r
            .char_indices()
            .find(|(_, ch)| !(ch.is_alphanumeric() || *ch == '_'))
            .map_or(r.len(), |(i, _)| i);
        if id_len > 0 && r[id_len..].starts_with('@') {
            p.edge_ids.insert(r[..id_len].to_owned(), p.af.links.len());
        }
        let Some((kind, label)) = edge(&mut c) else {
            return Err(format!("`{}` is not an edge", quote(c.rest())));
        };
        let Some(next) = step_ref(p, &mut c)? else {
            if full(p) {
                return Ok(());
            }
            return Err("the edge has no step after it".into());
        };
        if p.af.links.len() < MAX_EDGES {
            p.af.links.push(Link {
                from: Tip::Step(prev),
                to: Tip::Step(next),
                kind,
                label,
                curve: None,
                flow: None,
            });
        }
        prev = next;
    }
    Ok(())
}

/// Colours, bare ids that name a flow made links to it, folded flows, and
/// connector bindings.
fn finish(mut p: Parser) -> Result<Agentflow, ParseError> {
    let default = p.class_defs.get("default").copied().unwrap_or_default();
    for (id, name) in std::mem::take(&mut p.assigns) {
        if let Some(&i) = p.ids.get(&id) {
            if p.af.steps[i].classes.len() < 8 {
                p.af.steps[i].classes.push(name);
            }
        }
    }
    for s in &mut p.af.steps {
        s.colors = s.classes.iter().fold(default, |c, name| {
            p.class_defs.get(name).map_or(c, |d| c.over(*d))
        });
    }
    for (id, colors) in std::mem::take(&mut p.styles) {
        if let Some(&i) = p.ids.get(&id) {
            p.af.steps[i].colors = p.af.steps[i].colors.over(colors);
        }
    }
    let flow_ids: HashMap<String, usize> =
        p.af.flows
            .iter()
            .enumerate()
            .map(|(i, f)| (f.id.clone(), i))
            .collect();
    // Steps that are really flows.
    let as_flow: Vec<Option<usize>> =
        p.af.steps
            .iter()
            .map(|s| {
                (!s.declared)
                    .then(|| flow_ids.get(&s.id).copied())
                    .flatten()
            })
            .collect();
    // Bindings from tools to their connectors.
    for i in 0..p.af.steps.len() {
        let Some(r) = p.af.steps[i].connector_ref.clone() else {
            continue;
        };
        let head = r.split('.').next().unwrap_or("");
        if let Some(&k) = p.ids.get(head) {
            if p.af.steps[k].look == Look::Connector && k != i && p.af.links.len() < MAX_EDGES {
                p.af.links.push(Link {
                    from: Tip::Step(i),
                    to: Tip::Step(k),
                    kind: Kind::Binding,
                    label: String::new(),
                    curve: None,
                    flow: None,
                });
            }
        }
    }
    // Folded flows: each becomes one step; what was inside is hidden.
    let nf = p.af.flows.len();
    let folded_root = |f: usize, flows: &[Container]| -> Option<usize> {
        let mut k = Some(f);
        let mut top = None;
        let mut guard = 0;
        while let Some(x) = k {
            if flows[x].collapsed {
                top = Some(x);
            }
            k = flows[x].parent;
            guard += 1;
            if guard > MAX_DEPTH + 1 {
                break;
            }
        }
        top
    };
    let fold: Vec<Option<usize>> = (0..nf).map(|f| folded_root(f, &p.af.flows)).collect();
    let mut summary_step: HashMap<usize, usize> = HashMap::new();
    let mut inside_count: HashMap<usize, usize> = HashMap::new();
    for s in &p.af.steps {
        if let Some(g) = s.group {
            if let Some(r) = fold[g] {
                *inside_count.entry(r).or_default() += 1;
            }
        }
    }
    for f in 0..nf {
        if fold[f] == Some(f) && p.af.steps.len() < MAX_NODES {
            let count = inside_count.get(&f).copied().unwrap_or(0);
            p.af.steps.push(Step {
                id: format!("{}#folded", p.af.flows[f].id),
                label: p.af.flows[f].label.clone(),
                look: Look::Folded,
                note: Some(format!(
                    "{count} {} · folded",
                    if count == 1 { "step" } else { "steps" }
                )),
                group: p.af.flows[f].parent,
                colors: Colors::default(),
                classes: Vec::new(),
                connector_ref: None,
                detail: Vec::new(),
                min_size: Vec2::ZERO,
                declared: true,
            });
            summary_step.insert(f, p.af.steps.len() - 1);
        }
    }
    let resolve = |t: Tip, steps: &[Step]| -> Tip {
        let t = match t {
            Tip::Step(i) => match as_flow.get(i).copied().flatten() {
                Some(f) => Tip::Flow(f),
                None => Tip::Step(i),
            },
            other => other,
        };
        match t {
            Tip::Step(i) => match steps[i].group.and_then(|g| fold[g]) {
                Some(r) => summary_step.get(&r).map_or(t, |&s| Tip::Step(s)),
                None => t,
            },
            Tip::Flow(f) => match fold[f] {
                Some(r) => summary_step.get(&r).map_or(t, |&s| Tip::Step(s)),
                None => t,
            },
        }
    };
    let steps_snapshot = p.af.steps.clone();
    let mut links = Vec::new();
    for l in std::mem::take(&mut p.af.links) {
        let (a, b) = (
            resolve(l.from, &steps_snapshot),
            resolve(l.to, &steps_snapshot),
        );
        if a == b && matches!(a, Tip::Step(i) if steps_snapshot[i].look == Look::Folded) {
            continue;
        }
        if !links
            .iter()
            .any(|x: &Link| x.from == a && x.to == b && x.kind == l.kind && x.label == l.label)
        {
            links.push(Link {
                from: a,
                to: b,
                ..l
            });
        }
    }
    // Drop the steps that were flows and those hidden in folded flows.
    let keep: Vec<bool> = p
        .af
        .steps
        .iter()
        .enumerate()
        .map(|(i, s)| {
            as_flow.get(i).copied().flatten().is_none() && s.group.and_then(|g| fold[g]).is_none()
        })
        .collect();
    let mut new_index = vec![usize::MAX; p.af.steps.len()];
    let mut steps = Vec::new();
    for (i, s) in p.af.steps.into_iter().enumerate() {
        if keep[i] {
            new_index[i] = steps.len();
            steps.push(s);
        }
    }
    let mut out_links = Vec::new();
    for l in links {
        let map = |t: Tip| match t {
            Tip::Step(i) => (new_index[i] != usize::MAX).then(|| Tip::Step(new_index[i])),
            Tip::Flow(f) => (fold[f].is_none()).then_some(Tip::Flow(f)),
        };
        if let (Some(a), Some(b)) = (map(l.from), map(l.to)) {
            out_links.push(Link {
                from: a,
                to: b,
                ..l
            });
        }
    }
    // Folded flows (and those inside them) are no longer drawn as boxes;
    // keep them listed but mark them.
    p.af.steps = steps;
    p.af.links = out_links;
    p.af.settings = read_settings();
    Ok(p.af)
}

// ---------------------------------------------------------------- layout

/// The label's size, and that of the smaller lines under it (the note,
/// then the details).
fn text_block(s: &Step, measure: &dyn Fn(&str) -> Vec2) -> (Vec2, Vec2) {
    let label = if s.look == Look::Folded {
        measure(&super::label::bold(&s.label))
    } else {
        measure(&s.label)
    };
    let mut small = Vec2::ZERO;
    for line in s.note.iter().chain(s.detail.iter()) {
        let m = measure(line) * 0.8;
        small.x = small.x.max(m.x);
        small.y += m.y + 2.0;
    }
    (label, small)
}

pub(crate) fn layout(af: &Agentflow, measure: &dyn Fn(&str) -> Vec2) -> Placed {
    let n = af.steps.len();
    // Flows drawn as boxes: not folded, not inside a folded one.
    let mut hidden = vec![false; af.flows.len()];
    for f in 0..af.flows.len() {
        let mut k = Some(f);
        let mut guard = 0;
        while let Some(x) = k {
            if af.flows[x].collapsed {
                hidden[f] = true;
            }
            k = af.flows[x].parent;
            guard += 1;
            if guard > MAX_DEPTH + 1 {
                break;
            }
        }
    }
    let shown: Vec<usize> = (0..af.flows.len()).filter(|&f| !hidden[f]).collect();
    let cluster_of: HashMap<usize, usize> =
        shown.iter().enumerate().map(|(k, &f)| (f, k)).collect();
    let map_group = |g: Option<usize>| -> Option<usize> {
        let mut k = g;
        let mut guard = 0;
        while let Some(x) = k {
            if let Some(&c) = cluster_of.get(&x) {
                return Some(c);
            }
            k = af.flows[x].parent;
            guard += 1;
            if guard > MAX_DEPTH + 1 {
                break;
            }
        }
        None
    };
    let sizes: Vec<Vec2> = af
        .steps
        .iter()
        .map(|s| {
            let (label, note) = text_block(s, measure);
            let text = Vec2::new(
                label.x.max(note.x),
                label.y + if note.y > 0.0 { note.y + 2.0 } else { 0.0 },
            );
            let size = match s.look {
                Look::Plain(shape, variant) => node_size(shape, variant, text),
                Look::Document => Vec2::new(text.x + 40.0, text.y + 26.0),
                Look::Connector => Vec2::new(text.x + 50.0, text.y + 20.0),
                Look::Folded => Vec2::new(text.x + 36.0, text.y + 20.0),
            };
            size.max(s.min_size)
        })
        .collect();
    let shape_of = |s: &Step| match s.look {
        Look::Plain(shape, _) => shape,
        Look::Connector | Look::Folded => Shape::Round,
        Look::Document => Shape::Rect,
    };
    // A document or connector only consulted by one step sits beside it.
    let mut touching = vec![0usize; n];
    for l in &af.links {
        for t in [l.from, l.to] {
            if let Tip::Step(i) = t {
                touching[i] += 1;
            }
        }
    }
    let mut beside: Vec<Option<(usize, bool)>> = vec![None; n];
    for l in &af.links {
        if !matches!(l.kind, Kind::Reference | Kind::Binding) {
            continue;
        }
        if let (Tip::Step(a), Tip::Step(b)) = (l.from, l.to) {
            let leaf =
                touching[b] == 1 && matches!(af.steps[b].look, Look::Document | Look::Connector);
            if leaf
                && a != b
                && beside[a].is_none()
                && map_group(af.steps[a].group) == map_group(af.steps[b].group)
            {
                beside[b] = Some((a, true));
            }
        }
    }
    // A connector not beside its tool is laid out before it (above, for a
    // flow down the page), as the system it calls; its binding is drawn
    // around the steps if it would cross one.
    let laid_links: Vec<usize> = (0..af.links.len()).collect();
    let flipped = |i: usize| {
        let l = &af.links[i];
        l.kind == Kind::Binding && !matches!(l.to, Tip::Step(b) if beside[b].is_some())
    };
    let mut graph_edge: Vec<Option<usize>> = vec![None; af.links.len()];
    for (k, &i) in laid_links.iter().enumerate() {
        graph_edge[i] = Some(k);
    }
    let graph = Graph {
        dir: af.dir,
        nodes: af
            .steps
            .iter()
            .zip(&sizes)
            .enumerate()
            .map(|(i, (s, size))| GNode {
                size: *size
                    + if s.look == Look::Folded {
                        Vec2::splat(6.0)
                    } else {
                        Vec2::ZERO
                    },
                cluster: map_group(s.group),
                shape: shape_of(s),
                beside: beside[i],
            })
            .collect(),
        clusters: shown
            .iter()
            .map(|&f| GCluster {
                parent: map_group(af.flows[f].parent),
                title: if af.flows[f].label.trim().is_empty() {
                    Vec2::ZERO
                } else {
                    measure(&super::label::bold(&af.flows[f].label))
                },
                dir: None,
            })
            .collect(),
        edges: laid_links
            .iter()
            .map(|&i| {
                let l = &af.links[i];
                let end = |t: Tip| match t {
                    Tip::Step(i) => End::Node(i),
                    Tip::Flow(f) => cluster_of
                        .get(&f)
                        .map_or(End::Node(0), |&c| End::Cluster(c)),
                };
                let (from, to) = if flipped(i) {
                    (end(l.to), end(l.from))
                } else {
                    (end(l.from), end(l.to))
                };
                GEdge {
                    from,
                    to,
                    label: (!l.label.is_empty()).then(|| measure(&l.label)),
                }
            })
            .collect(),
        node_gap: af.settings.node_spacing.map_or(32.0, |v| v * 0.64),
        rank_gap: af.settings.rank_spacing.unwrap_or(50.0),
    };
    // Each edge's curve: its own, the diagram's, or smooth.
    let style_of = |c: super::Curve| match c {
        super::Curve::Smooth => layered::Style::Curved,
        // Coordinator merge: named d3 curves are drawn from straight
        // waypoints, as in flowcharts.
        super::Curve::Linear | super::Curve::Named(_) => layered::Style::Linear,
        super::Curve::Step => layered::Style::Orthogonal,
    };
    let extras = layered::Extras {
        styles: laid_links
            .iter()
            .map(|&i| af.links[i].curve.or(af.settings.curve).map(style_of))
            .collect(),
        ..layered::Extras::default()
    };
    let laid = layered::layout_with(&graph, layered::Style::Curved, &extras);
    let mut placed = Placed::default();
    let lines: Vec<&[Pos2]> = laid.lines.iter().map(|l| &l[..]).collect();
    // Flows: outermost first.
    let depth = |c: usize| {
        let mut d = 0;
        let mut k = graph.clusters[c].parent;
        while let Some(x) = k {
            d += 1;
            k = graph.clusters[x].parent;
            if d > MAX_DEPTH {
                break;
            }
        }
        d
    };
    let mut order: Vec<usize> = (0..shown.len()).collect();
    order.sort_by_key(|&c| depth(c));
    for &c in &order {
        let Some(r) = laid.clusters[c] else { continue };
        let d = depth(c);
        placed.boxes.push(
            PlacedBox::new(r, BoxKind::Group).paint(Paint {
                fill: Some(if d % 2 == 0 { Tone::Group } else { Tone::Paper }),
                stroke: Some(
                    af.settings
                        .container_stroke
                        .map_or(Tone::Accent, |[r, g, b]| Tone::Rgb(r, g, b, 255)),
                ),
            }),
        );
        let title = &af.flows[shown[c]].label;
        if !title.trim().is_empty() {
            let (at, crossed) =
                super::title_spot(r, measure(&super::label::bold(title)), &lines, false);
            let mut t = PlacedText::new(title.clone(), at).strong();
            t.ground = crossed;
            placed.texts.push(t);
        }
    }
    // Routes: the layout's, except lines back up the flow, lines through a
    // step and bindings left out of the layout, which go around the steps.
    let along_v = match af.dir {
        Dir::Down => Vec2::new(0.0, 1.0),
        Dir::Up => Vec2::new(0.0, -1.0),
        Dir::Right => Vec2::new(1.0, 0.0),
        Dir::Left => Vec2::new(-1.0, 0.0),
    };
    let across_v = Vec2::new(along_v.y.abs(), along_v.x.abs());
    let rects: Vec<Rect> = laid.nodes.clone();
    let grown: Vec<Rect> = rects.iter().map(|r| r.expand(4.0)).collect();
    let mut drawn: Vec<Vec<Pos2>> = Vec::new();
    for c in laid.clusters.iter().flatten() {
        drawn.push(vec![
            c.left_top(),
            c.right_top(),
            c.right_bottom(),
            c.left_bottom(),
            c.left_top(),
        ]);
    }
    let mut routes: Vec<Option<(Vec<Pos2>, bool)>> = vec![None; af.links.len()];
    let mut later: Vec<usize> = Vec::new();
    for (i, l) in af.links.iter().enumerate() {
        let steps = match (l.from, l.to) {
            (Tip::Step(a), Tip::Step(b)) if a != b && a < rects.len() && b < rects.len() => {
                Some((a, b))
            }
            _ => None,
        };
        let laid_line = graph_edge[i]
            .map(|k| {
                let mut p = laid.lines[k].clone();
                if flipped(i) {
                    p.reverse();
                }
                p
            })
            .filter(|p| p.len() >= 2);
        match (steps, laid_line) {
            (Some((a, b)), Some(pts)) => {
                let back = (rects[b].center() - rects[a].center()).dot(along_v)
                    < -(rects[a].size().dot(along_v.abs()) + rects[b].size().dot(along_v.abs()))
                        / 4.0;
                let others: Vec<Rect> = grown
                    .iter()
                    .enumerate()
                    .filter(|(k, _)| *k != a && *k != b)
                    .map(|(_, r)| r.shrink(2.0))
                    .collect();
                if (back && l.kind != Kind::Binding) || flowkit::path_hits(&pts, &others) {
                    later.push(i);
                    routes[i] = Some((pts, false));
                } else {
                    drawn.push(pts.clone());
                    routes[i] = Some((pts, false));
                }
            }
            (Some(_), None) => later.push(i),
            (None, Some(pts)) => {
                drawn.push(pts.clone());
                routes[i] = Some((pts, false));
            }
            (None, None) => {}
        }
    }
    for (count, &i) in later.iter().enumerate() {
        let l = &af.links[i];
        let (Tip::Step(a), Tip::Step(b)) = (l.from, l.to) else {
            continue;
        };
        if count >= 48 {
            continue;
        }
        let back = (rects[b].center() - rects[a].center()).dot(along_v) < 0.0;
        let obstacles: Vec<Rect> = grown
            .iter()
            .enumerate()
            .filter(|(k, _)| *k != a && *k != b)
            .map(|(_, r)| *r)
            .collect();
        let (from_sides, to_sides): (Vec<Vec2>, Vec<Vec2>) = if back && l.kind != Kind::Binding {
            (
                vec![across_v, -across_v, -along_v],
                // Any side of the target, so a line can go round another
                // rather than cross it.
                Vec::new(),
            )
        } else {
            (Vec::new(), Vec::new())
        };
        // Crossing another line costs about a long way round.
        if let Some(mut p) = flowkit::detour_with(
            rects[a],
            rects[b],
            &obstacles,
            &drawn,
            &from_sides,
            &to_sides,
            if back { 900.0 } else { 320.0 },
        ) {
            flowkit::onto_shape(&mut p, rects[b], shape_of(&af.steps[b]));
            drawn.push(p.clone());
            routes[i] = Some((p, true));
        } else if routes[i].is_none() {
            let p = vec![rects[a].center(), rects[b].center()];
            routes[i] = Some((p, true));
        }
    }
    // Links.
    for (i, l) in af.links.iter().enumerate() {
        let Some((pts, rerouted)) = &routes[i] else {
            continue;
        };
        let pts = match l.curve.or(af.settings.curve) {
            Some(super::Curve::Named(k)) if !*rerouted => super::curves::draw(k, pts),
            _ => pts.clone(),
        };
        let mut line = PlacedLine::new(pts.clone());
        match l.kind {
            Kind::Sequence => line.arrow_end = true,
            Kind::Dotted => {
                line.arrow_end = true;
                line.dashed = true;
            }
            Kind::Thick => {
                line.arrow_end = true;
                line.thick = true;
            }
            Kind::Line => {}
            Kind::Reference => {
                line.dashed = true;
                line.color = Some(Tone::Muted);
            }
            Kind::Binding => {
                line.dashed = true;
                line.quiet = true;
            }
            Kind::Failure => {
                line.color = Some(Tone::Crit);
                let mut p = pts.clone();
                flowkit::end_mark(
                    &p.clone(),
                    flowkit::Mark::Cross,
                    Tone::Crit,
                    &mut placed.shapes,
                );
                flowkit::trim_end(&mut p, 2.0);
                line.points = p;
            }
            Kind::Circle => {
                let mut p = pts.clone();
                let back = flowkit::end_mark(
                    &p.clone(),
                    flowkit::Mark::Circle,
                    Tone::Line,
                    &mut placed.shapes,
                );
                flowkit::trim_end(&mut p, back);
                line.points = p;
            }
        }
        placed.lines.push(line);
        // Running dashes (`animate`, `animation`).
        let speed = l.flow.unwrap_or(0.0);
        if speed != 0.0 {
            let index = placed.lines.len() - 1;
            let dashed = placed.lines[index].dashed;
            placed.style_line(
                index,
                super::LineStyle {
                    dash: Some(if dashed { (5.0, 3.5) } else { (9.0, 5.0) }),
                    flow: speed,
                    ..super::LineStyle::default()
                },
            );
        }
        let at = if *rerouted {
            // The middle of its longest run.
            pts.windows(2)
                .max_by(|x, y| (x[1] - x[0]).length().total_cmp(&(y[1] - y[0]).length()))
                .map(|w| w[0] + (w[1] - w[0]) * 0.5)
        } else {
            graph_edge[i].and_then(|k| laid.labels[k])
        };
        if let (false, Some(at)) = (l.label.is_empty(), at) {
            let mut t = PlacedText::new(l.label.clone(), at).ground();
            if l.kind == Kind::Failure {
                t = t.color(Tone::Crit);
            }
            placed.texts.push(t);
        }
    }
    // Steps.
    for (i, s) in af.steps.iter().enumerate() {
        let rect = laid.nodes[i];
        draw_step(s, rect, measure, &mut placed);
    }
    let mut size = laid.size;
    for l in &placed.lines {
        for p in &l.points {
            size = size.max(p.to_vec2() + Vec2::splat(layered::MARGIN));
        }
    }
    for t in &placed.texts {
        let s = measure(&t.text) * t.size;
        size = size.max(t.center.to_vec2() + s / 2.0 + Vec2::splat(layered::MARGIN));
    }
    let _ = n;
    placed.size = size;
    // `diagramPadding`: room around the drawing beyond the layout's own.
    if let Some(pad) = af.settings.padding {
        let extra = (pad - layered::MARGIN).max(0.0);
        if extra > 0.0 {
            super::paint::translate(&mut placed, Vec2::splat(extra));
            placed.size += Vec2::splat(2.0 * extra);
        }
    }
    placed
}

fn draw_step(s: &Step, rect: Rect, measure: &dyn Fn(&str) -> Vec2, placed: &mut Placed) {
    let (paint, text_tone) = author_paint(s.colors);
    let fill = paint.and_then(|p| p.fill).unwrap_or(Tone::Node);
    let stroke = paint.and_then(|p| p.stroke).unwrap_or(Tone::Accent);
    let (label, note) = text_block(s, measure);
    let mut center = rect.center();
    match s.look {
        Look::Plain(shape, variant) => {
            let mut b = PlacedBox::new(rect, BoxKind::Node(shape));
            b.paint = paint;
            if variant != Variant::Plain {
                b.paint = Some(Paint {
                    fill: None,
                    stroke: None,
                });
                variant_shapes(rect, variant, paint, &mut placed.shapes);
            }
            placed.boxes.push(b);
        }
        Look::Document => {
            placed.boxes.push(
                PlacedBox::new(rect, BoxKind::Node(Shape::Rect)).paint(Paint {
                    fill: None,
                    stroke: None,
                }),
            );
            placed.shapes.push(
                PlacedShape::new(ShapeKind::Polygon(flowkit::document_outline(rect)))
                    .fill(fill)
                    .stroke(stroke, 1.2),
            );
            let wave = (rect.height() * 0.12).clamp(3.0, 7.0);
            placed.shapes.push(
                PlacedShape::new(ShapeKind::Polyline(vec![
                    pos2(rect.left() + 9.0, rect.top()),
                    pos2(rect.left() + 9.0, rect.bottom() - wave * 1.6),
                ]))
                .stroke(stroke, 1.0),
            );
            center.x += 4.0;
            center.y -= wave / 2.0;
        }
        Look::Connector => {
            let mut b = PlacedBox::new(rect, BoxKind::Node(Shape::Round));
            b.paint = Some(Paint {
                fill: Some(fill),
                stroke: Some(paint.and_then(|p| p.stroke).unwrap_or(Tone::Series(3))),
            });
            placed.boxes.push(b);
            // A plug: a body and two prongs, at the left.
            let c = pos2(rect.left() + 16.0, rect.center().y);
            let tone = paint.and_then(|p| p.stroke).unwrap_or(Tone::Series(3));
            placed.shapes.push(
                PlacedShape::new(ShapeKind::Rect {
                    rect: Rect::from_center_size(c, Vec2::new(10.0, 12.0)),
                    radius: 2.5,
                })
                .fill(tone),
            );
            for dy in [-3.0, 3.0] {
                placed.shapes.push(
                    PlacedShape::new(ShapeKind::Polyline(vec![
                        pos2(c.x + 5.0, c.y + dy),
                        pos2(c.x + 10.0, c.y + dy),
                    ]))
                    .stroke(tone, 1.6),
                );
            }
            placed.shapes.push(
                PlacedShape::new(ShapeKind::Polyline(vec![
                    pos2(c.x - 5.0, c.y),
                    pos2(c.x - 9.0, c.y),
                ]))
                .stroke(tone, 1.6),
            );
            center.x += 12.0;
        }
        Look::Folded => {
            // A stack: the folded flow's cards behind it, within its box.
            let r = Rect::from_min_max(rect.min, rect.max - Vec2::splat(6.0));
            for k in [2.0f32, 1.0] {
                placed.shapes.push(
                    PlacedShape::new(ShapeKind::Rect {
                        rect: r.translate(Vec2::splat(3.0 * k)),
                        radius: 8.0,
                    })
                    .fill(Tone::Group)
                    .stroke(Tone::Accent, 1.0)
                    .back(),
                );
            }
            placed
                .boxes
                .push(PlacedBox::new(r, BoxKind::Node(Shape::Round)));
            center = r.center();
        }
    }
    let total = label.y + note.y;
    let top = center.y - total / 2.0;
    let mut t = PlacedText::new(s.label.clone(), pos2(center.x, top + label.y / 2.0));
    t.color = text_tone;
    if s.look == Look::Folded {
        t = t.strong();
        t.color = Some(Tone::Ink);
    }
    placed.texts.push(t);
    let mut y = top + label.y + 2.0;
    for line in s.note.iter().chain(s.detail.iter()) {
        let m = measure(line) * 0.8;
        placed.texts.push(
            PlacedText::new(line.clone(), pos2(center.x, y + m.y / 2.0))
                .size(0.8)
                .color(text_tone.unwrap_or(Tone::Muted)),
        );
        y += m.y + 2.0;
    }
}
