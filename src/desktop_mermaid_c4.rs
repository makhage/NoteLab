//! C4 diagrams (mm-structure slice): `C4Context`, `C4Container`,
//! `C4Component`, `C4Dynamic` and `C4Deployment`.
//!
//! Every element macro is read (`Person`, `System`, `SystemDb`,
//! `SystemQueue`, `Container…`, `Component…`, each with its `_Ext` form;
//! `Deployment_Node`, `Node`, `Node_L`, `Node_R`), boundaries
//! (`Boundary`, `Enterprise_Boundary`, `System_Boundary`,
//! `Container_Boundary`, deployment nodes with `{ … }`), nested, and
//! relationships (`Rel`, `BiRel`, `Rel_U/D/L/R` and their long names,
//! `Rel_Back`, `RelIndex`) with technology and description. Arguments may
//! be positional or `$name=`.
//!
//! Styling, as Mermaid and C4-PlantUML write it: `UpdateElementStyle` (by
//! alias or by kind, such as `external_system`), `UpdateBoundaryStyle` and
//! its system, container and enterprise forms, `UpdateRelStyle` (colours
//! and the label's offset), tags (`AddElementTag`, `AddRelTag`,
//! `AddBoundaryTag` and the person, system, container, component and node
//! forms) applied through `$tags="a+b"`, shapes (`RoundedBoxShape()`,
//! `EightSidedShape()`), line and border styles (`DashedLine()`,
//! `DottedLine()`, `BoldLine()`, `SolidLine()`, thickness), shadows and
//! sprites (drawn as a neutral picture glyph; nothing is fetched). Links
//! are read and never drawn or followed.
//!
//! Layout: the layered one the flowcharts use, top to bottom (or left to
//! right with `LAYOUT_LEFT_RIGHT()`). `Rel_U` and `Rel_Back` lay their ends
//! the other way round; `Rel_L` and `Rel_R` put their target beside the
//! source in the same rank; `Lay_U/D/L/R` and `Lay_Distance` place two
//! shapes without a line; `UpdateLayoutConfig` and the `c4` settings
//! `c4ShapeInRow` and `c4BoundaryInRow` wrap unconnected shapes and
//! boundaries into rows. `SHOW_LEGEND()`, `LAYOUT_WITH_LEGEND()` and
//! `SHOW_FLOATING_LEGEND()` draw a legend of the kinds and tags used;
//! `HIDE_STEREOTYPE()` hides the `[kind]` lines; `LAYOUT_AS_SKETCH()` draws
//! by hand.
//!
//! The `c4` settings are read as well: each kind's `_bg_color` and
//! `_border_color`, font sizes and weights, `wrap`, `width`, `height`,
//! `diagramMarginX/Y`, `c4ShapeMargin` and `c4ShapePadding`.
use super::config::Config;
use super::egui::{pos2, Pos2, Rect};
use super::label;
use super::layered::{self, End, Extras, GCluster, GEdge, GNode, Graph};
use super::paint::LineStyle;
use super::{
    clean_label, fail, parse_color, quote, wrap, Align, Dir, ParseError, Placed, PlacedLine,
    PlacedShape, PlacedText, Shape, ShapeKind, Tone, Vec2, MAX_DEPTH, MAX_EDGES, MAX_NODES,
};
use std::collections::HashMap;

const MAX_BOUNDARIES: usize = 64;
const MAX_TAGS: usize = 64;
const HEAD: f32 = 17.0;
const LIP: f32 = 9.0;
/// Room for a sprite's glyph over an element's name.
const SPRITE: f32 = 22.0;

type Rgb = [u8; 3];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum C4Kind {
    Context,
    Container,
    Component,
    Dynamic,
    Deployment,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum EKind {
    Person,
    System,
    Container,
    Component,
    /// A deployment node without members.
    Node,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Look {
    Box,
    Db,
    Queue,
}
/// An element's or boundary's outline (`$shape`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub(crate) enum Outline {
    #[default]
    Plain,
    Rounded,
    EightSided,
}
/// A line's or border's look (`DashedLine()` and friends).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub(crate) enum LineKind {
    #[default]
    Solid,
    Dashed,
    Dotted,
    Bold,
}
/// An author's look for an element or boundary: from the `c4` settings,
/// `UpdateElementStyle`, `UpdateBoundaryStyle` and tags. `None` keeps
/// what lies under it.
#[derive(Clone, Debug, PartialEq, Default)]
pub(crate) struct Style {
    pub bg: Option<Rgb>,
    pub font: Option<Rgb>,
    pub border: Option<Rgb>,
    pub shadow: Option<bool>,
    pub shape: Option<Outline>,
    pub techn: Option<String>,
    pub legend: Option<String>,
    pub border_style: Option<LineKind>,
    pub border_width: Option<f32>,
    pub sprite: Option<String>,
    /// A boundary's `[type]`.
    pub kind_text: Option<String>,
}
impl Style {
    fn over(&mut self, top: &Style) {
        self.bg = top.bg.or(self.bg);
        self.font = top.font.or(self.font);
        self.border = top.border.or(self.border);
        self.shadow = top.shadow.or(self.shadow);
        self.shape = top.shape.or(self.shape);
        self.border_style = top.border_style.or(self.border_style);
        self.border_width = top.border_width.or(self.border_width);
        for (a, b) in [
            (&mut self.techn, &top.techn),
            (&mut self.legend, &top.legend),
            (&mut self.sprite, &top.sprite),
            (&mut self.kind_text, &top.kind_text),
        ] {
            if b.is_some() {
                *a = b.clone();
            }
        }
    }
}
/// An author's look for a relationship (`UpdateRelStyle`, `AddRelTag`).
#[derive(Clone, Debug, PartialEq, Default)]
pub(crate) struct RelStyle {
    pub text: Option<Rgb>,
    pub line: Option<Rgb>,
    pub kind: Option<LineKind>,
    pub width: Option<f32>,
    pub techn: Option<String>,
    pub legend: Option<String>,
    pub sprite: Option<String>,
}
impl RelStyle {
    fn over(&mut self, top: &RelStyle) {
        self.text = top.text.or(self.text);
        self.line = top.line.or(self.line);
        self.kind = top.kind.or(self.kind);
        self.width = top.width.or(self.width);
        for (a, b) in [
            (&mut self.techn, &top.techn),
            (&mut self.legend, &top.legend),
            (&mut self.sprite, &top.sprite),
        ] {
            if b.is_some() {
                *a = b.clone();
            }
        }
    }
}
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Element {
    pub alias: String,
    pub label: String,
    pub kind: EKind,
    pub look: Look,
    pub external: bool,
    /// Technology (containers, components) or type (deployment nodes).
    pub techn: String,
    pub descr: String,
    pub parent: Option<usize>,
    /// Its own look (`$…` arguments and `UpdateElementStyle` by alias).
    pub style: Style,
    pub tags: Vec<String>,
    /// `AddProperty` rows given before it, and the header over them
    /// (`SetPropertyHeader`).
    pub properties: Vec<Vec<String>>,
    pub property_header: Option<Vec<String>>,
}
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Boundary {
    pub alias: String,
    pub label: String,
    /// What it is, shown as `[kind]`: Enterprise, System, Container, a
    /// boundary's or node's type, or nothing.
    pub kind: String,
    pub descr: String,
    /// A deployment node (a solid box) rather than a dashed boundary.
    pub node: bool,
    /// Where its title goes (`Node_R` puts it on the right).
    pub align: Align,
    pub parent: Option<usize>,
    pub style: Style,
    pub tags: Vec<String>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CEnd {
    Element(usize),
    Boundary(usize),
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RelKind {
    Plain,
    Both,
    Up,
    Down,
    Left,
    Right,
    Back,
}
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Rel {
    pub from: CEnd,
    pub to: CEnd,
    pub label: String,
    pub techn: String,
    pub descr: String,
    pub kind: RelKind,
    pub text_color: Option<Rgb>,
    pub line_color: Option<Rgb>,
    pub offset: Vec2,
    /// Its own look (`$sprite`, `UpdateRelStyle`'s line style).
    pub style: RelStyle,
    pub tags: Vec<String>,
}
/// A layout hint without a line (`Lay_U/D/L/R`, `Lay_Distance`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum LayKind {
    Up,
    Down,
    Left,
    Right,
    /// Below, this many ranks further than next.
    Distance(usize),
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Lay {
    pub from: CEnd,
    pub to: CEnd,
    pub kind: LayKind,
}
/// The `c4` settings from the front matter or an `%%{init}%%` directive.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Settings {
    /// `{kind}_bg_color` and `{kind}_border_color` by kind (`person`,
    /// `external_system_db`, …).
    pub colors: Vec<(String, Option<Rgb>, Option<Rgb>)>,
    /// `{kind}FontSize` as a multiple of the usual size, and a bold
    /// `{kind}FontWeight`, by kind (also `boundary` and `message`).
    pub fonts: Vec<(String, Option<f32>, bool)>,
    pub wrap: bool,
    pub width: Option<f32>,
    pub height: Option<f32>,
    pub margin: Option<Vec2>,
    pub shape_margin: Option<f32>,
    pub shape_padding: Option<f32>,
    /// fin2: `{kind}FontFamily` by kind (cleaned font lists).
    pub families: Vec<(String, String)>,
    /// fin2: `wrapPadding`, `boxMargin` and `nextLinePaddingX`.
    pub wrap_padding: Option<f32>,
    pub box_margin: Option<f32>,
    pub next_line_x: Option<f32>,
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            colors: Vec::new(),
            fonts: Vec::new(),
            wrap: true,
            width: None,
            height: None,
            margin: None,
            shape_margin: None,
            shape_padding: None,
            families: Vec::new(),
            wrap_padding: None,
            box_margin: None,
            next_line_x: None,
        }
    }
}
impl Settings {
    /// fin2: the family `{key}FontFamily` names.
    fn family(&self, key: &str) -> Option<&str> {
        self.families
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, f)| f.as_str())
    }
    fn font(&self, key: &str) -> (f32, bool) {
        self.fonts
            .iter()
            .find(|(k, ..)| k == key)
            .map_or((1.0, false), |(_, s, b)| (s.unwrap_or(1.0), *b))
    }
    fn colors(&self, key: &str) -> (Option<Rgb>, Option<Rgb>) {
        self.colors
            .iter()
            .find(|(k, ..)| k == key)
            .map_or((None, None), |(_, b, o)| (*b, *o))
    }
}
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct C4 {
    pub kind: C4Kind,
    pub title: Option<String>,
    pub elements: Vec<Element>,
    pub boundaries: Vec<Boundary>,
    pub rels: Vec<Rel>,
    pub lays: Vec<Lay>,
    pub shape_in_row: usize,
    pub boundary_in_row: usize,
    /// `LAYOUT_LEFT_RIGHT()` (C4-PlantUML's own; Mermaid ignores it).
    pub left_right: bool,
    /// `SHOW_LEGEND()` and friends.
    pub legend: bool,
    /// `HIDE_STEREOTYPE()` (and a legend, unless it says otherwise).
    pub hide_stereotype: bool,
    /// `LAYOUT_AS_SKETCH()`.
    pub sketch: bool,
    /// Styles by element kind (`UpdateElementStyle(person, …)`).
    pub kind_styles: Vec<(String, Style)>,
    /// Tags: element, boundary and relationship ones, in the order defined.
    pub element_tags: Vec<(String, Style)>,
    pub boundary_tags: Vec<(String, Style)>,
    pub rel_tags: Vec<(String, RelStyle)>,
    pub settings: Settings,
    /// Macros read but not drawn (legend details, properties, …).
    pub skipped: usize,
}
impl C4 {
    pub(crate) fn summary(&self) -> String {
        let what = match self.kind {
            C4Kind::Context => "C4 system context diagram",
            C4Kind::Container => "C4 container diagram",
            C4Kind::Component => "C4 component diagram",
            C4Kind::Dynamic => "C4 dynamic diagram",
            C4Kind::Deployment => "C4 deployment diagram",
        };
        let n =
            |c: usize, one: &str, many: &str| format!("{c} {}", if c == 1 { one } else { many });
        format!(
            "{what} with {}, {} and {}",
            n(self.elements.len(), "element", "elements"),
            n(self.boundaries.len(), "boundary", "boundaries"),
            n(self.rels.len(), "relationship", "relationships")
        )
    }
}

// ---------------------------------------------------------------- parsing

/// A macro call: its name, its arguments' text and what follows it.
fn call(t: &str, no: usize) -> Result<Option<(&str, &str, &str)>, ParseError> {
    let len = t
        .char_indices()
        .find(|(_, c)| !(c.is_alphanumeric() || *c == '_'))
        .map_or(t.len(), |(i, _)| i);
    if len == 0 {
        return Ok(None);
    }
    let name = &t[..len];
    let rest = t[len..].trim_start();
    if !rest.starts_with('(') {
        return Ok(None);
    }
    let open = t.len() - rest.len();
    let (mut depth, mut quoted) = (0i32, false);
    for (i, c) in t[open..].char_indices() {
        match c {
            '"' => quoted = !quoted,
            '(' if !quoted => depth += 1,
            ')' if !quoted => {
                depth -= 1;
                if depth == 0 {
                    let args = &t[open + 1..open + i];
                    return Ok(Some((name, args, t[open + i + 1..].trim())));
                }
            }
            _ => {}
        }
    }
    if quoted {
        fail(no, format!("a quote in `{name}(…)` is never closed"))
    } else {
        fail(no, format!("`{name}(` is never closed with `)`"))
    }
}

/// Arguments by name: positional ones take `names` in order, `$name=` ones
/// their own (lower-cased).
fn args(text: &str, names: &[&str]) -> HashMap<String, String> {
    let mut parts = Vec::new();
    let (mut quoted, mut depth, mut start) = (false, 0i32, 0);
    for (i, c) in text.char_indices() {
        match c {
            '"' => quoted = !quoted,
            '(' if !quoted => depth += 1,
            ')' if !quoted => depth -= 1,
            ',' if !quoted && depth <= 0 => {
                parts.push(&text[start..i]);
                start = i + 1;
            }
            _ => {}
        }
    }
    parts.push(&text[start..]);
    let mut out = HashMap::new();
    let mut k = 0;
    for p in parts.into_iter().take(24) {
        let p = p.trim();
        if let Some(named) = p.strip_prefix('$') {
            if let Some((key, value)) = named.split_once('=') {
                out.insert(key.trim().to_ascii_lowercase(), clean_label(value.trim()));
            }
            continue;
        }
        if let Some(name) = names.get(k) {
            if !p.is_empty() {
                out.insert(name.to_ascii_lowercase(), clean_label(p));
            }
        }
        k += 1;
    }
    out
}

const ELEMENT: [&str; 6] = ["alias", "label", "descr", "sprite", "tags", "link"];
const TECH_ELEMENT: [&str; 7] = ["alias", "label", "techn", "descr", "sprite", "tags", "link"];
const NODE: [&str; 7] = ["alias", "label", "type", "descr", "sprite", "tags", "link"];
const BOUNDARY: [&str; 5] = ["alias", "label", "type", "tags", "link"];
const NAMED_BOUNDARY: [&str; 4] = ["alias", "label", "tags", "link"];
const REL: [&str; 8] = [
    "from", "to", "label", "techn", "descr", "sprite", "tags", "link",
];
const REL_INDEX: [&str; 9] = [
    "index", "from", "to", "label", "techn", "descr", "sprite", "tags", "link",
];
const ELEMENT_STYLE: [&str; 12] = [
    "elementName",
    "bgColor",
    "fontColor",
    "borderColor",
    "shadowing",
    "shape",
    "sprite",
    "techn",
    "legendText",
    "legendSprite",
    "borderStyle",
    "borderThickness",
];
const BOUNDARY_STYLE: [&str; 12] = [
    "elementName",
    "bgColor",
    "fontColor",
    "borderColor",
    "shadowing",
    "shape",
    "type",
    "legendText",
    "borderStyle",
    "borderThickness",
    "sprite",
    "legendSprite",
];
const KIND_BOUNDARY_STYLE: [&str; 11] = [
    "bgColor",
    "fontColor",
    "borderColor",
    "shadowing",
    "shape",
    "type",
    "legendText",
    "borderStyle",
    "borderThickness",
    "sprite",
    "legendSprite",
];
const ELEMENT_TAG: [&str; 12] = [
    "tagStereo",
    "bgColor",
    "fontColor",
    "borderColor",
    "shadowing",
    "shape",
    "sprite",
    "techn",
    "legendText",
    "legendSprite",
    "borderStyle",
    "borderThickness",
];
const PERSON_TAG: [&str; 12] = [
    "tagStereo",
    "bgColor",
    "fontColor",
    "borderColor",
    "shadowing",
    "shape",
    "sprite",
    "legendText",
    "legendSprite",
    "type",
    "borderStyle",
    "borderThickness",
];
const BOUNDARY_TAG: [&str; 12] = [
    "tagStereo",
    "bgColor",
    "fontColor",
    "borderColor",
    "shadowing",
    "shape",
    "type",
    "legendText",
    "borderStyle",
    "borderThickness",
    "sprite",
    "legendSprite",
];
const REL_TAG: [&str; 9] = [
    "tagStereo",
    "textColor",
    "lineColor",
    "lineStyle",
    "sprite",
    "techn",
    "legendText",
    "legendSprite",
    "lineThickness",
];
const REL_STYLE: [&str; 6] = ["from", "to", "textColor", "lineColor", "offsetX", "offsetY"];
const LAYOUT: [&str; 2] = ["c4ShapeInRow", "c4BoundaryInRow"];
const LAY: [&str; 3] = ["from", "to", "distance"];

fn element_macro(name: &str) -> Option<(EKind, Look, bool)> {
    let (base, external) = match name.strip_suffix("_Ext") {
        Some(b) => (b, true),
        None => (name, false),
    };
    let (kind, look) = match base {
        "Person" => (EKind::Person, Look::Box),
        "System" => (EKind::System, Look::Box),
        "SystemDb" => (EKind::System, Look::Db),
        "SystemQueue" => (EKind::System, Look::Queue),
        "Container" => (EKind::Container, Look::Box),
        "ContainerDb" => (EKind::Container, Look::Db),
        "ContainerQueue" => (EKind::Container, Look::Queue),
        "Component" => (EKind::Component, Look::Box),
        "ComponentDb" => (EKind::Component, Look::Db),
        "ComponentQueue" => (EKind::Component, Look::Queue),
        _ => return None,
    };
    Some((kind, look, external))
}

fn rel_macro(name: &str) -> Option<RelKind> {
    Some(match name {
        "Rel" | "Rel_Neighbor" | "RelIndex" => RelKind::Plain,
        "BiRel" | "BiRel_U" | "BiRel_Up" | "BiRel_D" | "BiRel_Down" | "BiRel_L" | "BiRel_Left"
        | "BiRel_R" | "BiRel_Right" | "BiRel_Neighbor" => RelKind::Both,
        "Rel_U" | "Rel_Up" => RelKind::Up,
        "Rel_D" | "Rel_Down" => RelKind::Down,
        "Rel_L" | "Rel_Left" => RelKind::Left,
        "Rel_R" | "Rel_Right" => RelKind::Right,
        "Rel_Back" | "Rel_Back_Neighbor" => RelKind::Back,
        _ => return None,
    })
}

fn color(a: &HashMap<String, String>, key: &str) -> Option<Rgb> {
    a.get(key).and_then(|v| parse_color(v))
}
fn number(a: &HashMap<String, String>, key: &str) -> Option<f32> {
    a.get(key)
        .and_then(|v| v.trim().trim_end_matches("px").parse::<f32>().ok())
        .filter(|v| v.is_finite())
}
fn text(a: &HashMap<String, String>, key: &str) -> Option<String> {
    a.get(key)
        .map(|v| v.trim().to_owned())
        .filter(|v| !v.is_empty())
}
fn line_kind(v: &str) -> Option<LineKind> {
    let v = v.trim().trim_end_matches("()").trim().to_ascii_lowercase();
    Some(match v.as_str() {
        "dashedline" | "dashed" => LineKind::Dashed,
        "dottedline" | "dotted" => LineKind::Dotted,
        "boldline" | "bold" => LineKind::Bold,
        "solidline" | "solid" => LineKind::Solid,
        _ => return None,
    })
}
fn outline(v: &str) -> Option<Outline> {
    let v = v.trim().trim_end_matches("()").trim().to_ascii_lowercase();
    Some(match v.as_str() {
        "roundedboxshape" | "rounded" => Outline::Rounded,
        "eightsidedshape" | "eightsided" => Outline::EightSided,
        "rectangleshape" | "boxshape" | "" => Outline::Plain,
        _ => return None,
    })
}
fn truthy(v: &str) -> bool {
    !matches!(
        v.trim().to_ascii_lowercase().as_str(),
        "false" | "0" | "no" | "off" | ""
    )
}
/// A look from a macro's arguments.
fn style_from(a: &HashMap<String, String>) -> Style {
    Style {
        bg: color(a, "bgcolor"),
        font: color(a, "fontcolor"),
        border: color(a, "bordercolor"),
        shadow: a.get("shadowing").map(|v| truthy(v)),
        shape: a.get("shape").and_then(|v| outline(v)),
        techn: text(a, "techn"),
        legend: text(a, "legendtext"),
        border_style: a.get("borderstyle").and_then(|v| line_kind(v)),
        border_width: number(a, "borderthickness").map(|w| w.clamp(0.5, 8.0)),
        sprite: text(a, "sprite"),
        kind_text: text(a, "type"),
    }
}
fn rel_style_from(a: &HashMap<String, String>) -> RelStyle {
    RelStyle {
        text: color(a, "textcolor"),
        line: color(a, "linecolor"),
        kind: a.get("linestyle").and_then(|v| line_kind(v)),
        width: number(a, "linethickness").map(|w| w.clamp(0.5, 8.0)),
        techn: text(a, "techn"),
        legend: text(a, "legendtext"),
        sprite: text(a, "sprite"),
    }
}
/// `$tags="a+b"` (several tags joined by `+`, as C4-PlantUML writes them).
fn tags_of(a: &HashMap<String, String>) -> Vec<String> {
    a.get("tags")
        .map(|t| {
            t.split(['+', ','])
                .map(|s| s.trim().to_owned())
                .filter(|s| !s.is_empty())
                .take(8)
                .collect()
        })
        .unwrap_or_default()
}

/// An element's kind as the `c4` settings and `UpdateElementStyle` name
/// it: `person`, `external_system_db`, `container_queue`, …
fn kind_key(e: &Element) -> String {
    let base = match e.kind {
        EKind::Person => "person",
        EKind::System => "system",
        EKind::Container => "container",
        EKind::Component => "component",
        EKind::Node => "node",
    };
    let look = match (e.kind, e.look) {
        (EKind::Person | EKind::Node, _) | (_, Look::Box) => "",
        (_, Look::Db) => "_db",
        (_, Look::Queue) => "_queue",
    };
    format!("{}{base}{look}", if e.external { "external_" } else { "" })
}

/// The `c4` settings.
fn settings(cfg: &Config) -> (Settings, Option<usize>, Option<usize>) {
    let mut s = Settings::default();
    let kinds = [
        "person",
        "system",
        "system_db",
        "system_queue",
        "container",
        "container_db",
        "container_queue",
        "component",
        "component_db",
        "component_queue",
    ];
    for base in kinds {
        for ext in ["", "external_"] {
            let key = format!("{ext}{base}");
            let bg = cfg.get(&format!("c4.{key}_bg_color")).and_then(parse_color);
            let border = cfg
                .get(&format!("c4.{key}_border_color"))
                .and_then(parse_color);
            if bg.is_some() || border.is_some() {
                s.colors.push((key.clone(), bg, border));
            }
        }
    }
    let mut font_keys: Vec<String> = Vec::new();
    for base in kinds {
        font_keys.push(base.to_owned());
        font_keys.push(format!("external_{base}"));
    }
    font_keys.push("boundary".into());
    font_keys.push("message".into());
    for key in font_keys {
        let usual = if key == "message" { 12.0 } else { 14.0 };
        let size = cfg
            .number(&[&format!("c4.{key}FontSize")])
            .map(|v| (v / usual).clamp(0.5, 3.0));
        let bold = cfg.get(&format!("c4.{key}FontWeight")).is_some_and(|w| {
            let w = w.trim().to_ascii_lowercase();
            w == "bold" || w == "bolder" || w.parse::<f32>().is_ok_and(|n| n >= 600.0)
        });
        // fin2: and its family.
        if let Some(f) = cfg
            .get(&format!("c4.{key}FontFamily"))
            .and_then(super::typefaces::clean)
        {
            s.families.push((key.clone(), f));
        }
        if size.is_some() || bold {
            s.fonts.push((key, size, bold));
        }
    }
    s.wrap = cfg.flag(&["c4.wrap", "wrap"]).unwrap_or(true);
    let n = |k: &str, lo: f32, hi: f32| cfg.number(&[k]).map(|v| v.clamp(lo, hi));
    s.width = n("c4.width", 60.0, 600.0);
    s.height = n("c4.height", 30.0, 400.0);
    let (mx, my) = (
        n("c4.diagramMarginX", 0.0, 200.0),
        n("c4.diagramMarginY", 0.0, 200.0),
    );
    if mx.is_some() || my.is_some() {
        s.margin = Some(Vec2::new(mx.unwrap_or(0.0), my.unwrap_or(0.0)));
    }
    s.shape_margin = n("c4.c4ShapeMargin", 8.0, 200.0);
    s.shape_padding = n("c4.c4ShapePadding", 2.0, 60.0);
    // fin2
    s.wrap_padding = n("c4.wrapPadding", 0.0, 80.0);
    s.box_margin = n("c4.boxMargin", 0.0, 100.0);
    s.next_line_x = n("c4.nextLinePaddingX", 0.0, 400.0);
    let rows = |k: &str| {
        cfg.number(&[k])
            .filter(|v| *v >= 1.0)
            .map(|v| (v as usize).min(20))
    };
    (s, rows("c4.c4ShapeInRow"), rows("c4.c4BoundaryInRow"))
}

pub(crate) fn parse(kind: &str, lines: &[(usize, &str)]) -> Result<C4, ParseError> {
    let (settings, shape_in_row, boundary_in_row) = super::reading_config(settings);
    let mut c = C4 {
        kind: match kind {
            "C4Container" => C4Kind::Container,
            "C4Component" => C4Kind::Component,
            "C4Dynamic" => C4Kind::Dynamic,
            "C4Deployment" => C4Kind::Deployment,
            _ => C4Kind::Context,
        },
        title: None,
        elements: Vec::new(),
        boundaries: Vec::new(),
        rels: Vec::new(),
        lays: Vec::new(),
        shape_in_row: shape_in_row.unwrap_or(4),
        boundary_in_row: boundary_in_row.unwrap_or(2),
        left_right: false,
        legend: false,
        hide_stereotype: false,
        sketch: false,
        kind_styles: Vec::new(),
        element_tags: Vec::new(),
        boundary_tags: Vec::new(),
        rel_tags: Vec::new(),
        settings,
        skipped: 0,
    };
    let mut aliases: HashMap<String, CEnd> = HashMap::new();
    // Open boundaries: (boundary, line it opened on).
    let mut stack: Vec<(usize, usize)> = Vec::new();
    // A boundary whose `{` may come on the next line.
    let mut waiting: Option<(usize, usize)> = None;
    // A deployment node written without `{`: a box of its own (element
    // index, alignment), unless the next line opens it with `{`.
    let mut node_waiting: Option<(usize, Align)> = None;
    // Relationships, hints and styles name aliases that may come later.
    let mut pending_rels: Vec<(usize, String, String, Rel)> = Vec::new();
    let mut pending_lays: Vec<(usize, String, String, LayKind)> = Vec::new();
    let mut alias_styles: Vec<(String, Style)> = Vec::new();
    let mut boundary_kind_styles: Vec<(String, Style)> = Vec::new();
    let mut rel_styles: Vec<(String, String, RelStyle, Vec2)> = Vec::new();
    // Properties for the next element (C4-PlantUML's `AddProperty`).
    let mut properties: Vec<Vec<String>> = Vec::new();
    let mut property_header: Option<Vec<String>> = None;
    let columns = |body: &str| -> Vec<String> {
        let a = args(body, &["c0", "c1", "c2", "c3", "c4", "c5"]);
        (0..6)
            .filter_map(|k| a.get(&format!("c{k}")).cloned())
            .collect()
    };
    for &(no, line) in lines {
        let mut t = line.trim();
        if t.is_empty() || t.starts_with("%%") {
            continue;
        }
        if t.starts_with('{') {
            // `Deployment_Node(…)` then `{` on the next line: the box
            // drawn for it becomes the node's boundary.
            if let Some((e, align)) = node_waiting.take() {
                if waiting.is_none() && c.boundaries.len() >= MAX_BOUNDARIES {
                    return fail(
                        no,
                        format!("a C4 diagram holds at most {MAX_BOUNDARIES} boundaries"),
                    );
                }
                if waiting.is_none() && e + 1 == c.elements.len() {
                    let el = c.elements.pop().expect("the node's box");
                    let b = c.boundaries.len();
                    if matches!(aliases.get(&el.alias), Some(CEnd::Element(i)) if *i == e) {
                        aliases.insert(el.alias.clone(), CEnd::Boundary(b));
                    }
                    c.boundaries.push(Boundary {
                        alias: el.alias,
                        label: el.label,
                        kind: el.techn,
                        descr: el.descr,
                        node: true,
                        align,
                        parent: el.parent,
                        style: el.style,
                        tags: el.tags,
                    });
                    waiting = Some((b, no));
                }
            }
            let Some((b, _)) = waiting.take() else {
                return fail(no, "this `{` opens no boundary");
            };
            if stack.len() >= MAX_DEPTH {
                return fail(no, format!("boundaries nest at most {MAX_DEPTH} deep"));
            }
            stack.push((b, no));
            t = t[1..].trim();
            if t.is_empty() {
                continue;
            }
        }
        // A boundary written with no braces stays empty.
        waiting = None;
        node_waiting = None;
        // Closing braces, possibly several.
        let mut closed = false;
        while let Some(rest) = t.strip_prefix('}') {
            if stack.pop().is_none() {
                return fail(no, "this `}` closes no boundary");
            }
            t = rest.trim();
            closed = true;
        }
        if t.is_empty() && closed {
            continue;
        }
        if let Some(rest) = t.strip_prefix("title") {
            if rest.is_empty() || rest.starts_with(char::is_whitespace) {
                let title = clean_label(rest);
                if !title.trim().is_empty() {
                    c.title = Some(title);
                }
                continue;
            }
        }
        let Some((name, body, after)) = call(t, no)? else {
            return fail(
                no,
                format!(
                    "`{}` is not a C4 statement; write a macro such as `Person(alias, \"Label\")`",
                    quote(t)
                ),
            );
        };
        let opens = after.starts_with('{');
        let parent = stack.last().map(|&(b, _)| b);
        // `System(s, "Core") }`: braces after the statement close
        // boundaries once it is placed in the one it was written in.
        if !opens {
            let mut tail = after.trim_start();
            while let Some(rest) = tail.strip_prefix('}') {
                if stack.pop().is_none() {
                    return fail(no, "this `}` closes no boundary");
                }
                tail = rest.trim_start();
            }
        }
        let alias_of = |a: &HashMap<String, String>| -> Result<String, ParseError> {
            match a.get("alias").filter(|s| !s.trim().is_empty()) {
                Some(s) => Ok(s.trim().to_owned()),
                None => fail(no, format!("`{name}` needs an alias as its first argument")),
            }
        };
        if let Some((kind, look, external)) = element_macro(name) {
            let names: &[&str] = match kind {
                EKind::Person | EKind::System => &ELEMENT,
                _ => &TECH_ELEMENT,
            };
            let a = args(body, names);
            let alias = alias_of(&a)?;
            if opens {
                return fail(
                    no,
                    format!("`{name}` is not a boundary; it cannot hold `{{`"),
                );
            }
            if c.elements.len() >= MAX_NODES {
                continue;
            }
            aliases
                .entry(alias.clone())
                .or_insert(CEnd::Element(c.elements.len()));
            let mut style = style_from(&a);
            // An element's own `$techn` is its technology, not a style.
            style.techn = None;
            c.elements.push(Element {
                label: a.get("label").cloned().unwrap_or_else(|| alias.clone()),
                alias,
                kind,
                look,
                external,
                techn: a.get("techn").cloned().unwrap_or_default(),
                descr: a.get("descr").cloned().unwrap_or_default(),
                parent,
                style,
                tags: tags_of(&a),
                properties: std::mem::take(&mut properties),
                property_header: property_header.clone(),
            });
            continue;
        }
        let boundary = match name {
            "Boundary" => Some(("", false, Align::Left, &BOUNDARY[..])),
            "Enterprise_Boundary" => Some(("Enterprise", false, Align::Left, &NAMED_BOUNDARY[..])),
            "System_Boundary" => Some(("System", false, Align::Left, &NAMED_BOUNDARY[..])),
            "Container_Boundary" => Some(("Container", false, Align::Left, &NAMED_BOUNDARY[..])),
            "Deployment_Node" | "Node" | "Node_L" => Some(("", true, Align::Left, &NODE[..])),
            "Node_R" => Some(("", true, Align::Right, &NODE[..])),
            _ => None,
        };
        if let Some((kind_word, node, align, names)) = boundary {
            let a = args(body, names);
            let alias = alias_of(&a)?;
            let kind = if kind_word.is_empty() {
                a.get("type").cloned().unwrap_or_default()
            } else {
                kind_word.to_owned()
            };
            let label = a.get("label").cloned().unwrap_or_else(|| alias.clone());
            let descr = a.get("descr").cloned().unwrap_or_default();
            let mut style = style_from(&a);
            style.kind_text = None;
            // A deployment node with no members: a box of its own. With no
            // room left for boxes it is a boundary (its `{` may follow on
            // the next line, as written in one line it would be).
            if node && !opens && c.elements.len() >= MAX_NODES {
                if c.boundaries.len() >= MAX_BOUNDARIES {
                    // No room for either: left out, as before.
                    continue;
                }
            } else if node && !opens {
                aliases
                    .entry(alias.clone())
                    .or_insert(CEnd::Element(c.elements.len()));
                node_waiting = Some((c.elements.len(), align));
                c.elements.push(Element {
                    alias,
                    label,
                    kind: EKind::Node,
                    look: Look::Box,
                    external: false,
                    techn: kind,
                    descr,
                    parent,
                    style,
                    tags: tags_of(&a),
                    properties: std::mem::take(&mut properties),
                    property_header: property_header.clone(),
                });
                continue;
            }
            // Properties are drawn in elements only.
            properties.clear();
            if c.boundaries.len() >= MAX_BOUNDARIES {
                return fail(
                    no,
                    format!("a C4 diagram holds at most {MAX_BOUNDARIES} boundaries"),
                );
            }
            let b = c.boundaries.len();
            aliases.entry(alias.clone()).or_insert(CEnd::Boundary(b));
            c.boundaries.push(Boundary {
                alias,
                label,
                kind,
                descr,
                node,
                align,
                parent,
                style,
                tags: tags_of(&a),
            });
            if opens {
                if stack.len() >= MAX_DEPTH {
                    return fail(no, format!("boundaries nest at most {MAX_DEPTH} deep"));
                }
                stack.push((b, no));
                // `{ … }` on the same line.
                let mut inner = after[1..].trim();
                while let Some(rest) = inner.strip_prefix('}') {
                    stack.pop();
                    inner = rest.trim();
                }
            } else {
                waiting = Some((b, no));
            }
            continue;
        }
        if let Some(kind) = rel_macro(name) {
            let a = args(body, if name == "RelIndex" { &REL_INDEX } else { &REL });
            let (Some(from), Some(to)) = (a.get("from"), a.get("to")) else {
                return fail(no, format!("`{name}` needs two aliases: from and to"));
            };
            if pending_rels.len() < MAX_EDGES {
                let mut style = rel_style_from(&a);
                style.techn = None;
                pending_rels.push((
                    no,
                    from.trim().to_owned(),
                    to.trim().to_owned(),
                    Rel {
                        from: CEnd::Element(0),
                        to: CEnd::Element(0),
                        label: a.get("label").cloned().unwrap_or_default(),
                        techn: a.get("techn").cloned().unwrap_or_default(),
                        descr: a.get("descr").cloned().unwrap_or_default(),
                        kind,
                        text_color: None,
                        line_color: None,
                        offset: Vec2::ZERO,
                        style,
                        tags: tags_of(&a),
                    },
                ));
            }
            continue;
        }
        let lay = match name {
            "Lay_U" | "Lay_Up" => Some(LayKind::Up),
            "Lay_D" | "Lay_Down" => Some(LayKind::Down),
            "Lay_L" | "Lay_Left" => Some(LayKind::Left),
            "Lay_R" | "Lay_Right" => Some(LayKind::Right),
            "Lay_Distance" => Some(LayKind::Distance(0)),
            _ => None,
        };
        if let Some(mut kind) = lay {
            let a = args(body, &LAY);
            let (Some(from), Some(to)) = (a.get("from"), a.get("to")) else {
                return fail(no, format!("`{name}` needs two aliases: from and to"));
            };
            if kind == LayKind::Distance(0) {
                let d = number(&a, "distance").unwrap_or(0.0).clamp(0.0, 6.0) as usize;
                kind = LayKind::Distance(d);
            }
            if pending_lays.len() < MAX_EDGES {
                pending_lays.push((no, from.trim().to_owned(), to.trim().to_owned(), kind));
            }
            continue;
        }
        match name {
            "UpdateElementStyle" => {
                let a = args(body, &ELEMENT_STYLE);
                if let Some(target) = a.get("elementname") {
                    alias_styles.push((target.trim().to_owned(), style_from(&a)));
                }
            }
            "UpdateBoundaryStyle" => {
                let a = args(body, &BOUNDARY_STYLE);
                let target = a.get("elementname").map(|s| s.trim().to_owned());
                match target.filter(|t| !t.is_empty()) {
                    Some(t) => alias_styles.push((t, style_from(&a))),
                    None => boundary_kind_styles.push((String::new(), style_from(&a))),
                }
            }
            "UpdateSystemBoundaryStyle"
            | "UpdateContainerBoundaryStyle"
            | "UpdateEnterpriseBoundaryStyle" => {
                let a = args(body, &KIND_BOUNDARY_STYLE);
                let word = name
                    .trim_start_matches("Update")
                    .trim_end_matches("BoundaryStyle");
                boundary_kind_styles.push((word.to_owned(), style_from(&a)));
            }
            "UpdateRelStyle" => {
                let a = args(body, &REL_STYLE);
                let num = |k: &str| number(&a, k).unwrap_or(0.0).clamp(-300.0, 300.0);
                if let (Some(f), Some(t)) = (a.get("from"), a.get("to")) {
                    rel_styles.push((
                        f.trim().to_owned(),
                        t.trim().to_owned(),
                        rel_style_from(&a),
                        Vec2::new(num("offsetx"), num("offsety")),
                    ));
                }
            }
            "UpdateLayoutConfig" => {
                let a = args(body, &LAYOUT);
                let num = |k: &str| {
                    number(&a, k)
                        .filter(|&v| v >= 1.0)
                        .map(|v| (v as usize).min(20))
                };
                if let Some(v) = num("c4shapeinrow") {
                    c.shape_in_row = v;
                }
                if let Some(v) = num("c4boundaryinrow") {
                    c.boundary_in_row = v;
                }
            }
            "AddElementTag"
            | "AddContainerTag"
            | "AddExternalContainerTag"
            | "AddComponentTag"
            | "AddExternalComponentTag" => {
                let a = args(body, &ELEMENT_TAG);
                if let Some(tag) = text(&a, "tagstereo") {
                    if c.element_tags.len() < MAX_TAGS {
                        c.element_tags.push((tag, style_from(&a)));
                    }
                }
            }
            "AddPersonTag"
            | "AddExternalPersonTag"
            | "AddSystemTag"
            | "AddExternalSystemTag"
            | "AddNodeTag" => {
                let a = args(body, &PERSON_TAG);
                if let Some(tag) = text(&a, "tagstereo") {
                    if c.element_tags.len() < MAX_TAGS {
                        let mut s = style_from(&a);
                        s.kind_text = None;
                        c.element_tags.push((tag, s));
                    }
                }
            }
            "AddBoundaryTag" => {
                let a = args(body, &BOUNDARY_TAG);
                if let Some(tag) = text(&a, "tagstereo") {
                    if c.boundary_tags.len() < MAX_TAGS {
                        c.boundary_tags.push((tag, style_from(&a)));
                    }
                }
            }
            "AddRelTag" => {
                let a = args(body, &REL_TAG);
                if let Some(tag) = text(&a, "tagstereo") {
                    if c.rel_tags.len() < MAX_TAGS {
                        c.rel_tags.push((tag, rel_style_from(&a)));
                    }
                }
            }
            "SHOW_LEGEND" | "LAYOUT_WITH_LEGEND" | "SHOW_FLOATING_LEGEND" => {
                c.legend = true;
                let a = args(body, &["hideStereotype", "details"]);
                // A legend explains the kinds, so the `[kind]` lines go,
                // unless asked to stay.
                c.hide_stereotype = a.get("hidestereotype").is_none_or(|v| truthy(v));
            }
            "SetPropertyHeader" => property_header = Some(columns(body)),
            "WithoutPropertyHeader" => property_header = None,
            "AddProperty" => {
                if properties.len() < 16 {
                    properties.push(columns(body));
                }
            }
            "HIDE_STEREOTYPE" => c.hide_stereotype = true,
            "SHOW_STEREOTYPE" => c.hide_stereotype = false,
            "LAYOUT_LEFT_RIGHT" | "LAYOUT_LANDSCAPE" => c.left_right = true,
            "LAYOUT_TOP_DOWN" => c.left_right = false,
            "LAYOUT_AS_SKETCH" => c.sketch = true,
            // Properties, person portraits and the like: read and left out.
            _ => c.skipped += 1,
        }
    }
    if let Some(&(_, no)) = stack.last() {
        return fail(no, "this boundary is never closed with `}`");
    }
    let find = |alias: &str, no: usize| -> Result<CEnd, ParseError> {
        match aliases.get(alias) {
            Some(&e) => Ok(e),
            None => fail(
                no,
                format!(
                    "`{}` is not an element or boundary in this diagram",
                    quote(alias)
                ),
            ),
        }
    };
    for (no, from, to, mut rel) in pending_rels {
        rel.from = find(&from, no)?;
        rel.to = find(&to, no)?;
        for (f, t, style, offset) in &rel_styles {
            if *f == from && *t == to {
                rel.style.over(style);
                rel.offset = *offset;
            }
        }
        rel.text_color = rel.style.text;
        rel.line_color = rel.style.line;
        c.rels.push(rel);
    }
    for (no, from, to, kind) in pending_lays {
        let lay = Lay {
            from: find(&from, no)?,
            to: find(&to, no)?,
            kind,
        };
        c.lays.push(lay);
    }
    for (target, style) in alias_styles {
        match aliases.get(&target) {
            Some(CEnd::Element(e)) => c.elements[*e].style.over(&style),
            Some(CEnd::Boundary(b)) => c.boundaries[*b].style.over(&style),
            // An element kind, as C4-PlantUML allows (`person`,
            // `external_system`, `container_db`, `boundary`, …).
            None => c.kind_styles.push((target.to_ascii_lowercase(), style)),
        }
    }
    for (word, style) in boundary_kind_styles {
        let key = if word.is_empty() {
            "boundary".to_owned()
        } else {
            format!("{}_boundary", word.to_ascii_lowercase())
        };
        c.kind_styles.push((key, style));
    }
    Ok(c)
}

// ---------------------------------------------------------------- looks

/// The C4 colours (fill, border, text) of an element kind.
fn base_colours(e: &Element) -> (Rgb, Rgb, Rgb) {
    const WHITE: Rgb = [255, 255, 255];
    const DARK: Rgb = [16, 32, 52];
    match (e.kind, e.external) {
        (EKind::Person, false) => ([8, 66, 123], [5, 47, 92], WHITE),
        (EKind::Person, true) => ([94, 94, 98], [70, 70, 74], WHITE),
        (EKind::System, false) => ([17, 104, 189], [12, 79, 146], WHITE),
        (EKind::System, true) => ([116, 116, 120], [90, 90, 94], WHITE),
        (EKind::Container, false) => ([52, 128, 204], [36, 98, 162], WHITE),
        (EKind::Container, true) => ([134, 134, 138], [104, 104, 108], WHITE),
        (EKind::Component, false) => ([133, 187, 240], [88, 146, 206], DARK),
        (EKind::Component, true) => ([198, 198, 202], [150, 150, 156], DARK),
        (EKind::Node, _) => ([0, 0, 0], [0, 0, 0], DARK),
    }
}
fn readable(fill: Rgb) -> Rgb {
    let lum =
        0.2126 * f32::from(fill[0]) + 0.7152 * f32::from(fill[1]) + 0.0722 * f32::from(fill[2]);
    if lum > 150.0 {
        [16, 32, 52]
    } else {
        [255, 255, 255]
    }
}
fn rgb(c: Rgb) -> Tone {
    Tone::Rgb(c[0], c[1], c[2], 255)
}

/// An element's look: its kind's colours, the `c4` settings,
/// `UpdateElementStyle` by kind, its tags in order, then its own.
fn element_style(c: &C4, e: &Element) -> Style {
    let mut s = Style::default();
    let key = kind_key(e);
    let (bg, border) = c.settings.colors(&key);
    s.bg = bg;
    s.border = border;
    // `UpdateElementStyle(system, …)` covers databases and queues too.
    let plain_key = key.trim_end_matches("_db").trim_end_matches("_queue");
    for (k, style) in &c.kind_styles {
        if *k == plain_key {
            s.over(style);
        }
    }
    for (k, style) in &c.kind_styles {
        if *k == key && key != plain_key {
            s.over(style);
        }
    }
    for t in &e.tags {
        for (name, style) in &c.element_tags {
            if name == t {
                s.over(style);
            }
        }
    }
    s.over(&e.style);
    s
}
fn boundary_style(c: &C4, b: &Boundary) -> Style {
    let mut s = Style::default();
    let key = if b.node {
        "node".to_owned()
    } else {
        match b.kind.as_str() {
            "Enterprise" => "enterprise_boundary".to_owned(),
            "System" => "system_boundary".to_owned(),
            "Container" => "container_boundary".to_owned(),
            _ => "boundary".to_owned(),
        }
    };
    for (k, style) in &c.kind_styles {
        if *k == "boundary" || *k == key {
            s.over(style);
        }
    }
    for t in &b.tags {
        for (name, style) in &c.boundary_tags {
            if name == t {
                s.over(style);
            }
        }
    }
    s.over(&b.style);
    s
}
fn rel_style(c: &C4, r: &Rel) -> RelStyle {
    let mut s = RelStyle::default();
    for t in &r.tags {
        for (name, style) in &c.rel_tags {
            if name == t {
                s.over(style);
            }
        }
    }
    s.over(&r.style);
    s
}
/// Fill, border and text for an element.
fn colours(e: &Element, s: &Style) -> (Rgb, Rgb, Rgb) {
    let (fill, border, text) = base_colours(e);
    (
        s.bg.unwrap_or(fill),
        s.border.unwrap_or(border),
        s.font.or_else(|| s.bg.map(readable)).unwrap_or(text),
    )
}

fn type_line(c: &C4, e: &Element, s: &Style) -> String {
    let word = match e.kind {
        EKind::Person => "Person",
        EKind::System => "Software System",
        EKind::Container => "Container",
        EKind::Component => "Component",
        EKind::Node => "",
    };
    let word = if c.hide_stereotype { "" } else { word };
    let tech = if e.techn.trim().is_empty() {
        s.techn.as_deref().unwrap_or("").trim()
    } else {
        e.techn.trim()
    };
    match (word.is_empty(), tech.is_empty()) {
        (true, true) => String::new(),
        (true, false) => format!("[{tech}]"),
        (false, true) => format!("[{word}]"),
        (false, false) => format!("[{word}: {tech}]"),
    }
}

fn wrap_if(c: &C4, text: &str, max: usize) -> String {
    if c.settings.wrap {
        // fin2: `wrapPadding` (10 by default) narrows or widens the room
        // a line wraps in, at about 6.5 points a character.
        let pad = c.settings.wrap_padding.unwrap_or(10.0);
        let max = (max as f32 - 2.0 * (pad - 10.0) / 6.5)
            .round()
            .clamp(6.0, 120.0) as usize;
        wrap(text, max)
    } else {
        text.to_owned()
    }
}

/// An element's lines of text: (text, size, bold).
fn element_lines(c: &C4, e: &Element, s: &Style) -> Vec<(String, f32, bool)> {
    let (k, bold) = c.settings.font(&kind_key(e));
    let mut out = vec![(wrap_if(c, &e.label, 26), k, true)];
    let t = type_line(c, e, s);
    if !t.is_empty() {
        out.push((wrap_if(c, &t, 34), 0.78 * k, bold));
    }
    if !e.descr.trim().is_empty() {
        out.push((wrap_if(c, &e.descr, 34), 0.85 * k, bold));
    }
    // Properties, one row a line: the header bold.
    let row = |cols: &[String]| -> String {
        match cols {
            [] => String::new(),
            [one] => one.clone(),
            [first, rest @ ..] => format!("{first}: {}", rest.join(", ")),
        }
    };
    if !e.properties.is_empty() {
        if let Some(h) = &e.property_header {
            out.push((row(h), 0.75 * k, true));
        }
        for p in &e.properties {
            out.push((wrap_if(c, &row(p), 40), 0.75 * k, false));
        }
    }
    out
}
/// The size of text drawn at `size`, bold or not.
fn measured(measure: &dyn Fn(&str) -> Vec2, t: &str, size: f32, bold: bool) -> Vec2 {
    if bold {
        measure(&label::bold(t)) * size
    } else {
        measure(t) * size
    }
}
/// Room above and beside the text for the shape's own parts.
fn shape_room(e: &Element, s: &Style) -> (f32, f32) {
    let sprite = if s.sprite.is_some() { SPRITE } else { 0.0 };
    match (e.kind, e.look) {
        (EKind::Person, _) => (HEAD * 1.5 + sprite, 0.0),
        (_, Look::Db) => (LIP * 2.0 + sprite, 0.0),
        (_, Look::Queue) => (sprite, LIP * 2.0),
        _ => (
            sprite,
            if s.shape == Some(Outline::EightSided) {
                16.0
            } else {
                0.0
            },
        ),
    }
}
/// Gap between an element's lines (more under the kind line).
fn line_gap(i: usize) -> f32 {
    if i == 1 {
        8.0
    } else {
        2.0
    }
}
fn element_size(c: &C4, e: &Element, s: &Style, measure: &dyn Fn(&str) -> Vec2) -> Vec2 {
    // fin2: `{kind}FontFamily`.
    let key = kind_key(e);
    let named = super::typefaces::in_family(c.settings.family(&key), measure);
    let measure: &dyn Fn(&str) -> Vec2 = &named;
    let lines = element_lines(c, e, s);
    let mut w: f32 = 0.0;
    let mut h = 0.0;
    for (i, (t, k, bold)) in lines.iter().enumerate() {
        let m = measured(measure, t, *k, *bold);
        w = w.max(m.x);
        h += m.y + line_gap(i);
    }
    let pad = c.settings.shape_padding.unwrap_or(15.0);
    let (top, side) = shape_room(e, s);
    let min_w = c.settings.width.unwrap_or(170.0);
    let size = Vec2::new(
        (w + pad * 2.0 + side).clamp(min_w, 330.0f32.max(min_w)),
        h + pad * 1.6 + top,
    );
    size.max(Vec2::new(0.0, c.settings.height.unwrap_or(0.0)))
}

/// A boundary's title lines.
fn boundary_lines(c: &C4, b: &Boundary, s: &Style) -> Vec<(String, f32, bool)> {
    let (k, bold) = c.settings.font("boundary");
    let mut out = vec![(wrap_if(c, &b.label, 34), 0.95 * k, true)];
    let kind = s.kind_text.as_deref().unwrap_or(&b.kind).trim().to_owned();
    if !kind.is_empty() && !(c.hide_stereotype && !b.node) {
        out.push((format!("[{kind}]"), 0.76 * k, bold));
    }
    if !b.descr.trim().is_empty() {
        out.push((wrap_if(c, &b.descr, 40), 0.76 * k, bold));
    }
    out
}
fn lines_size(lines: &[(String, f32, bool)], measure: &dyn Fn(&str) -> Vec2) -> Vec2 {
    let mut s = Vec2::ZERO;
    for (t, k, bold) in lines {
        let m = measured(measure, t, *k, *bold);
        s.x = s.x.max(m.x);
        s.y += m.y + 1.0;
    }
    s
}

/// The text over a relationship: its number (dynamic diagrams), label,
/// `[technology]` and description.
fn rel_lines(c: &C4, i: usize, s: &RelStyle) -> Vec<(String, f32, bool)> {
    let r = &c.rels[i];
    let (k, bold) = c.settings.font("message");
    let mut label = wrap_if(c, &r.label, 28);
    if c.kind == C4Kind::Dynamic {
        label = format!("{}. {label}", i + 1);
    }
    let mut out = Vec::new();
    if !label.trim().is_empty() {
        out.push((label, 0.85 * k, bold));
    }
    let tech = if r.techn.trim().is_empty() {
        s.techn.as_deref().unwrap_or("").trim()
    } else {
        r.techn.trim()
    };
    if !tech.is_empty() {
        out.push((wrap_if(c, &format!("[{tech}]"), 30), 0.75 * k, false));
    }
    if !r.descr.trim().is_empty() {
        out.push((wrap_if(c, &r.descr, 30), 0.75 * k, false));
    }
    out
}

/// A line's look for a line kind and thickness.
fn line_look(kind: Option<LineKind>, width: Option<f32>) -> LineStyle {
    let mut s = LineStyle::default();
    match kind {
        Some(LineKind::Dashed) => s.dash = Some((6.0, 4.0)),
        Some(LineKind::Dotted) => s.dash = Some((1.6, 3.2)),
        Some(LineKind::Bold) => s.width = Some(2.4),
        _ => {}
    }
    if let Some(w) = width {
        s.width = Some(w);
    }
    s
}

/// A neutral picture glyph (a sprite Note Lab does not fetch).
fn glyph(r: Rect, tone: Tone, out: &mut Vec<PlacedShape>) {
    out.push(
        PlacedShape::new(ShapeKind::Rect {
            rect: r,
            radius: 2.5,
        })
        .stroke(tone, 1.2),
    );
    out.push(
        PlacedShape::new(ShapeKind::Ellipse {
            center: pos2(r.left() + r.width() * 0.3, r.top() + r.height() * 0.32),
            radius: Vec2::splat(r.height() * 0.13),
        })
        .fill(tone),
    );
    out.push(
        PlacedShape::new(ShapeKind::Polyline(vec![
            pos2(r.left() + 2.0, r.bottom() - 2.0),
            pos2(r.left() + r.width() * 0.42, r.top() + r.height() * 0.5),
            pos2(r.left() + r.width() * 0.62, r.top() + r.height() * 0.7),
            pos2(r.left() + r.width() * 0.78, r.top() + r.height() * 0.42),
            pos2(r.right() - 2.0, r.bottom() - 2.0),
        ]))
        .stroke(tone, 1.2),
    );
}

/// An eight-sided outline in `r`.
fn octagon(r: Rect) -> Vec<Pos2> {
    let k = (r.height().min(r.width()) * 0.28).min(18.0);
    let (l, t, rt, b) = (r.left(), r.top(), r.right(), r.bottom());
    vec![
        pos2(l + k, t),
        pos2(rt - k, t),
        pos2(rt, t + k),
        pos2(rt, b - k),
        pos2(rt - k, b),
        pos2(l + k, b),
        pos2(l, b - k),
        pos2(l, t + k),
    ]
}

/// Where a line meeting an element's box at `p` meets its shape: down to
/// a person's body or head, onto a cylinder's rim, into a queue's ends.
fn onto_shape(e: &Element, r: Rect, p: Pos2) -> Pos2 {
    let near = |a: f32, b: f32| (a - b).abs() < 1.5;
    match (e.kind, e.look) {
        (EKind::Person, _) => {
            if near(p.y, r.top()) {
                let c = pos2(r.center().x, r.top() + HEAD);
                let dx = p.x - c.x;
                if dx.abs() < HEAD {
                    return pos2(p.x, c.y - (HEAD * HEAD - dx * dx).sqrt());
                }
                return pos2(p.x, r.top() + HEAD * 1.5);
            }
            if (near(p.x, r.left()) || near(p.x, r.right())) && p.y < r.top() + HEAD * 1.5 + 6.0 {
                return pos2(p.x, r.top() + HEAD * 1.5 + 6.0);
            }
            p
        }
        (_, Look::Db) => {
            let rx = r.width() / 2.0;
            let dx = ((p.x - r.center().x) / rx).clamp(-1.0, 1.0);
            let k = (1.0 - dx * dx).max(0.0).sqrt();
            if near(p.y, r.top()) {
                return pos2(p.x, r.top() + LIP - LIP * k);
            }
            if near(p.y, r.bottom()) {
                return pos2(p.x, r.bottom() - LIP + LIP * k);
            }
            p
        }
        (_, Look::Queue) => {
            let ry = r.height() / 2.0;
            let dy = ((p.y - r.center().y) / ry).clamp(-1.0, 1.0);
            let k = (1.0 - dy * dy).max(0.0).sqrt();
            if near(p.x, r.left()) {
                return pos2(r.left() + LIP - LIP * k, p.y);
            }
            if near(p.x, r.right()) {
                return pos2(r.right() - LIP + LIP * k, p.y);
            }
            p
        }
        _ => p,
    }
}

fn draw_element(
    c: &C4,
    e: &Element,
    s: &Style,
    r: Rect,
    measure: &dyn Fn(&str) -> Vec2,
    placed: &mut Placed,
) {
    let (fill, border, text) = colours(e, s);
    let (fill_t, border_t, text_t) = (rgb(fill), rgb(border), rgb(text));
    let width = s.border_width.unwrap_or(match s.border_style {
        Some(LineKind::Bold) => 2.4,
        _ => 1.2,
    });
    let broken = matches!(
        s.border_style,
        Some(LineKind::Dashed) | Some(LineKind::Dotted)
    );
    let mark = |k: ShapeKind| {
        let m = PlacedShape::new(k).fill(fill_t).stroke(border_t, width);
        if broken {
            m.dashed()
        } else {
            m
        }
    };
    let cen = r.center();
    let mut body = r;
    if s.shadow == Some(true) {
        // A soft shadow down and to the right, in the element's outline.
        let sh = r.translate(Vec2::new(3.0, 4.0));
        let kind = match (e.kind, e.look, s.shape.unwrap_or_default()) {
            (EKind::Person, ..) => ShapeKind::Rect {
                rect: Rect::from_min_max(pos2(sh.left(), sh.top() + HEAD * 1.5), sh.max),
                radius: ((sh.height() - HEAD * 1.5) * 0.24).min(18.0),
            },
            (_, Look::Box, Outline::EightSided) => ShapeKind::Polygon(octagon(sh)),
            (_, Look::Box, Outline::Rounded) => ShapeKind::Rect {
                rect: sh,
                radius: (sh.height() * 0.4).min(28.0),
            },
            (_, Look::Db | Look::Queue, _) => ShapeKind::Rect {
                rect: sh,
                radius: LIP,
            },
            _ => ShapeKind::Rect {
                rect: sh,
                radius: 6.0,
            },
        };
        placed
            .shapes
            .push(PlacedShape::new(kind).fill(Tone::Rgb(0, 0, 0, 40)));
    }
    match (e.kind, e.look) {
        (EKind::Node, _) => {
            let mut m = PlacedShape::new(ShapeKind::Rect {
                rect: r,
                radius: 4.0,
            })
            .fill(s.bg.map(rgb).unwrap_or(Tone::Group))
            .stroke(s.border.map(rgb).unwrap_or(Tone::Line), width);
            if broken {
                m = m.dashed();
            }
            placed.shapes.push(m);
        }
        (EKind::Person, _) => {
            body = Rect::from_min_max(pos2(r.left(), r.top() + HEAD * 1.5), r.max);
            placed.shapes.push(mark(ShapeKind::Rect {
                rect: body,
                radius: (body.height() * 0.24).min(18.0),
            }));
            placed.shapes.push(mark(ShapeKind::Ellipse {
                center: pos2(cen.x, r.top() + HEAD),
                radius: Vec2::splat(HEAD),
            }));
        }
        (_, Look::Db) => {
            let rx = r.width() / 2.0;
            let (t, b) = (r.top(), r.bottom());
            let mut outline = vec![pos2(r.left(), t + LIP)];
            for i in 0..=24 {
                let a = std::f32::consts::PI * i as f32 / 24.0;
                outline.push(pos2(cen.x - rx * a.cos(), b - LIP + LIP * a.sin()));
            }
            outline.push(pos2(r.right(), t + LIP));
            for i in 0..=24 {
                let a = std::f32::consts::PI * i as f32 / 24.0;
                outline.push(pos2(cen.x + rx * a.cos(), t + LIP - LIP * a.sin()));
            }
            placed.shapes.push(mark(ShapeKind::Polygon(outline)));
            placed.shapes.push(mark(ShapeKind::Ellipse {
                center: pos2(cen.x, t + LIP),
                radius: Vec2::new(rx, LIP),
            }));
            body = Rect::from_min_max(pos2(r.left(), t + LIP * 2.0), r.max);
        }
        (_, Look::Queue) => {
            let ry = r.height() / 2.0;
            let (l, rt) = (r.left(), r.right());
            let mut outline = vec![pos2(l + LIP, r.top())];
            outline.push(pos2(rt - LIP, r.top()));
            for i in 0..=24 {
                let a = std::f32::consts::PI * i as f32 / 24.0;
                outline.push(pos2(rt - LIP + LIP * a.sin(), cen.y - ry * a.cos()));
            }
            outline.push(pos2(l + LIP, r.bottom()));
            for i in 0..=24 {
                let a = std::f32::consts::PI * i as f32 / 24.0;
                outline.push(pos2(l + LIP - LIP * a.sin(), cen.y + ry * a.cos()));
            }
            placed.shapes.push(mark(ShapeKind::Polygon(outline)));
            placed.shapes.push(mark(ShapeKind::Ellipse {
                center: pos2(rt - LIP, cen.y),
                radius: Vec2::new(LIP, ry),
            }));
            body = Rect::from_min_max(r.min, pos2(rt - LIP * 2.0, r.bottom()));
        }
        _ => match s.shape.unwrap_or_default() {
            Outline::Rounded => placed.shapes.push(mark(ShapeKind::Rect {
                rect: r,
                radius: (r.height() * 0.4).min(28.0),
            })),
            Outline::EightSided => placed.shapes.push(mark(ShapeKind::Polygon(octagon(r)))),
            Outline::Plain => placed.shapes.push(mark(ShapeKind::Rect {
                rect: r,
                radius: 6.0,
            })),
        },
    }
    let ink = if e.kind == EKind::Node {
        s.font.map(rgb).unwrap_or(Tone::Ink)
    } else {
        text_t
    };
    let soft = if e.kind == EKind::Node {
        s.font.map(rgb).unwrap_or(Tone::Muted)
    } else {
        let mix = |a: u8, b: u8| ((u16::from(a) * 3 + u16::from(b)) / 4) as u8;
        Tone::Rgb(
            mix(text[0], fill[0]),
            mix(text[1], fill[1]),
            mix(text[2], fill[2]),
            255,
        )
    };
    let lines = element_lines(c, e, s);
    let sprite = if s.sprite.is_some() { SPRITE } else { 0.0 };
    let mut total = sprite;
    for (i, (t, k, bold)) in lines.iter().enumerate() {
        total += measured(measure, t, *k, *bold).y + line_gap(i);
    }
    let mut y = body.center().y - total / 2.0;
    if s.sprite.is_some() {
        glyph(
            Rect::from_center_size(pos2(body.center().x, y + 8.0), Vec2::new(22.0, 16.0)),
            soft,
            &mut placed.shapes,
        );
        y += sprite;
    }
    for (i, (t, k, bold)) in lines.into_iter().enumerate() {
        let m = measured(measure, &t, k, bold);
        let mut pt = PlacedText::new(t, pos2(body.center().x, y + m.y / 2.0))
            .size(k)
            .color(if i == 1 { soft } else { ink });
        if bold {
            pt = pt.strong();
        }
        placed.texts.push(pt);
        y += m.y + line_gap(i);
    }
}

/// Whether any line runs through `r` (with a little room).
fn crosses(r: Rect, lines: &[&[Pos2]]) -> bool {
    let r = r.expand(3.0);
    lines.iter().any(|l| {
        l.windows(2).any(|w| {
            if !Rect::from_two_pos(w[0], w[1]).intersects(r) {
                return false;
            }
            let steps = ((w[1] - w[0]).length() / 2.0).ceil().clamp(1.0, 400.0) as usize;
            (0..=steps).any(|k| r.contains(w[0] + (w[1] - w[0]) * (k as f32 / steps as f32)))
        })
    })
}

// ---------------------------------------------------------------- legend

/// One row of the legend.
enum Entry {
    /// A coloured box with its name in it (an element kind or tag).
    Swatch {
        text: String,
        fill: Tone,
        border: Tone,
        ink: Tone,
        dashed: bool,
        shape: Outline,
    },
    /// A line sample and its name (a relationship tag).
    Line {
        text: String,
        color: Tone,
        look: LineStyle,
    },
}

fn legend_entries(c: &C4) -> Vec<Entry> {
    let mut out = Vec::new();
    let mut seen: Vec<String> = Vec::new();
    // Each kind used, in its own colours (as its first element draws it).
    for e in &c.elements {
        let base = match e.kind {
            EKind::Person => "person",
            EKind::System => "system",
            EKind::Container => "container",
            EKind::Component => "component",
            EKind::Node => "deployment node",
        };
        let name = if e.external {
            format!("external {base}")
        } else {
            base.to_owned()
        };
        if seen.contains(&name) {
            continue;
        }
        seen.push(name.clone());
        // The kind's colours, without the element's own or tag colours.
        let mut s = Style::default();
        let key = kind_key(e);
        let (bg, border) = c.settings.colors(&key);
        s.bg = bg;
        s.border = border;
        for (k, style) in &c.kind_styles {
            if *k == key.trim_end_matches("_db").trim_end_matches("_queue") {
                s.over(style);
            }
        }
        let (fill, border, ink) = colours(e, &s);
        if e.kind == EKind::Node {
            out.push(Entry::Swatch {
                text: name,
                fill: Tone::Group,
                border: Tone::Line,
                ink: Tone::Ink,
                dashed: false,
                shape: Outline::Plain,
            });
        } else {
            out.push(Entry::Swatch {
                text: name,
                fill: rgb(fill),
                border: rgb(border),
                ink: rgb(ink),
                dashed: false,
                shape: Outline::Plain,
            });
        }
    }
    if c.boundaries.iter().any(|b| !b.node) {
        out.push(Entry::Swatch {
            text: "boundary".into(),
            fill: Tone::Paper,
            border: Tone::Line,
            ink: Tone::Ink,
            dashed: true,
            shape: Outline::Plain,
        });
    }
    // Tags in use.
    for (name, style) in &c.element_tags {
        let Some(e) = c.elements.iter().find(|e| e.tags.contains(name)) else {
            continue;
        };
        let (fill, border, ink) = colours(e, style);
        out.push(Entry::Swatch {
            text: style.legend.clone().unwrap_or_else(|| name.clone()),
            fill: rgb(fill),
            border: rgb(border),
            ink: rgb(ink),
            dashed: matches!(
                style.border_style,
                Some(LineKind::Dashed) | Some(LineKind::Dotted)
            ),
            shape: style.shape.unwrap_or_default(),
        });
    }
    for (name, style) in &c.boundary_tags {
        if !c.boundaries.iter().any(|b| b.tags.contains(name)) {
            continue;
        }
        out.push(Entry::Swatch {
            text: style.legend.clone().unwrap_or_else(|| name.clone()),
            fill: style.bg.map(rgb).unwrap_or(Tone::Paper),
            border: style.border.map(rgb).unwrap_or(Tone::Line),
            ink: style.font.map(rgb).unwrap_or(Tone::Ink),
            dashed: style.border_style != Some(LineKind::Solid),
            shape: style.shape.unwrap_or_default(),
        });
    }
    for (name, style) in &c.rel_tags {
        if !c.rels.iter().any(|r| r.tags.contains(name)) {
            continue;
        }
        out.push(Entry::Line {
            text: style.legend.clone().unwrap_or_else(|| name.clone()),
            color: style.line.map(rgb).unwrap_or(Tone::Line),
            look: line_look(style.kind, style.width),
        });
    }
    out
}

/// Draw the legend with its top left at `at`; gives its size.
fn draw_legend(
    entries: &[Entry],
    at: Pos2,
    measure: &dyn Fn(&str) -> Vec2,
    placed: &mut Placed,
) -> Vec2 {
    let title = "Legend";
    let ts = measure(&label::bold(title));
    let mut y = at.y + 10.0;
    let x = at.x + 12.0;
    placed.texts.push(
        PlacedText::new(title, pos2(x + ts.x / 2.0, y + ts.y / 2.0))
            .strong()
            .color(Tone::Ink),
    );
    y += ts.y + 8.0;
    let mut width = ts.x;
    for e in entries {
        match e {
            Entry::Swatch {
                text,
                fill,
                border,
                ink,
                dashed,
                shape,
            } => {
                let s = measure(text) * 0.8;
                let rect = Rect::from_min_size(pos2(x, y), Vec2::new(s.x + 22.0, s.y + 10.0));
                let mut m = PlacedShape::new(match shape {
                    Outline::EightSided => ShapeKind::Polygon(octagon(rect)),
                    Outline::Rounded => ShapeKind::Rect {
                        rect,
                        radius: rect.height() / 2.0,
                    },
                    Outline::Plain => ShapeKind::Rect { rect, radius: 4.0 },
                })
                .fill(*fill)
                .stroke(*border, 1.1);
                if *dashed {
                    m = m.dashed();
                }
                placed.shapes.push(m);
                placed.texts.push(
                    PlacedText::new(text.clone(), rect.center())
                        .size(0.8)
                        .color(*ink),
                );
                width = width.max(rect.width());
                y += rect.height() + 6.0;
            }
            Entry::Line { text, color, look } => {
                let s = measure(text) * 0.8;
                let mid = y + s.y / 2.0 + 2.0;
                let index = placed.lines.len();
                let mut line = PlacedLine::new(vec![pos2(x, mid), pos2(x + 36.0, mid)]);
                line.arrow_end = true;
                line.color = Some(*color);
                placed.lines.push(line);
                placed.style_line(index, *look);
                placed.texts.push(
                    PlacedText::new(text.clone(), pos2(x + 44.0 + s.x / 2.0, mid))
                        .size(0.8)
                        .color(Tone::Ink),
                );
                width = width.max(44.0 + s.x);
                y += s.y + 10.0;
            }
        }
    }
    let size = Vec2::new(width + 24.0, y - at.y + 6.0);
    placed.shapes.push(
        PlacedShape::new(ShapeKind::Rect {
            rect: Rect::from_min_size(at, size),
            radius: 6.0,
        })
        .stroke(Tone::Quiet, 1.0)
        .back(),
    );
    size
}

// ---------------------------------------------------------------- layout

pub(crate) fn layout(c: &C4, measure: &dyn Fn(&str) -> Vec2) -> Placed {
    let ne = c.elements.len();
    let nb = c.boundaries.len();
    let styles: Vec<Style> = c.elements.iter().map(|e| element_style(c, e)).collect();
    let bstyles: Vec<Style> = c.boundaries.iter().map(|b| boundary_style(c, b)).collect();
    let rstyles: Vec<RelStyle> = c.rels.iter().map(|r| rel_style(c, r)).collect();
    let sizes: Vec<Vec2> = c
        .elements
        .iter()
        .zip(&styles)
        .map(|(e, s)| element_size(c, e, s, measure))
        .collect();
    let titles: Vec<Vec2> = c
        .boundaries
        .iter()
        .zip(&bstyles)
        .map(|(b, s)| {
            let room = if s.sprite.is_some() { 24.0 } else { 0.0 };
            // fin2: `boundaryFontFamily`.
            let named = super::typefaces::in_family(c.settings.family("boundary"), measure);
            lines_size(&boundary_lines(c, b, s), &named) + Vec2::new(4.0 + room, 4.0)
        })
        .collect();
    let end = |e: CEnd| match e {
        CEnd::Element(i) => End::Node(i),
        CEnd::Boundary(b) => End::Cluster(b),
    };
    let lr = c.left_right;
    // How each relationship is laid: its ends in flow order, or beside each
    // other (`Rel_L`/`Rel_R`; `Rel_U`/`Rel_D` when the flow runs across).
    let beside = |kind: RelKind| -> Option<bool> {
        match (kind, lr) {
            (RelKind::Right, false) | (RelKind::Down, true) => Some(true),
            (RelKind::Left, false) | (RelKind::Up, true) => Some(false),
            _ => None,
        }
    };
    let reversed = |kind: RelKind| -> bool {
        matches!((kind, lr), (RelKind::Up, false) | (RelKind::Left, true))
    };
    let mut edges: Vec<GEdge> = Vec::with_capacity(c.rels.len());
    let mut label_sizes: Vec<Option<Vec2>> = Vec::with_capacity(c.rels.len());
    for (i, r) in c.rels.iter().enumerate() {
        let lines = rel_lines(c, i, &rstyles[i]);
        // fin2: `messageFontFamily`.
        let named = super::typefaces::in_family(c.settings.family("message"), measure);
        let mut size =
            (!lines.is_empty()).then(|| lines_size(&lines, &named) + Vec2::new(6.0, 2.0));
        if rstyles[i].sprite.is_some() {
            size = Some(size.unwrap_or(Vec2::new(4.0, 16.0)) + Vec2::new(22.0, 0.0));
        }
        label_sizes.push(size);
        let (a, b) = if reversed(r.kind) {
            (r.to, r.from)
        } else {
            (r.from, r.to)
        };
        edges.push(GEdge {
            from: end(a),
            to: end(b),
            label: size,
        });
    }
    let real_edges = edges.len();
    let mut minlen: Vec<usize> = vec![1; real_edges];
    // Layout hints: a hidden edge down the flow, or a pair side by side.
    let mut pairs: Vec<(usize, usize, bool)> = Vec::new();
    for l in &c.lays {
        let side = match (l.kind, lr) {
            (LayKind::Right, false) | (LayKind::Down, true) => Some(true),
            (LayKind::Left, false) | (LayKind::Up, true) => Some(false),
            _ => None,
        };
        if let Some(after) = side {
            if let (CEnd::Element(a), CEnd::Element(b)) = (l.from, l.to) {
                pairs.push((a, b, after));
            }
            continue;
        }
        if edges.len() >= MAX_EDGES * 2 {
            break;
        }
        let (a, b, len) = match (l.kind, lr) {
            (LayKind::Up, false) | (LayKind::Left, true) => (l.to, l.from, 1),
            (LayKind::Distance(d), _) => (l.from, l.to, d + 1),
            _ => (l.from, l.to, 1),
        };
        edges.push(GEdge {
            from: end(a),
            to: end(b),
            label: None,
        });
        minlen.push(len);
    }
    for r in &c.rels {
        if let (Some(after), CEnd::Element(a), CEnd::Element(b)) = (beside(r.kind), r.from, r.to) {
            pairs.push((a, b, after));
        }
    }
    // Shapes and boundaries with no relationships or hints share rows of
    // `c4ShapeInRow` and `c4BoundaryInRow`.
    let mut touched_e = vec![false; ne];
    let mut touched_b = vec![false; nb];
    let mark_b = |mut b: Option<usize>, touched_b: &mut Vec<bool>| {
        let mut guard = 0;
        while let Some(x) = b {
            touched_b[x] = true;
            b = c.boundaries[x].parent;
            guard += 1;
            if guard > MAX_DEPTH + 1 {
                break;
            }
        }
    };
    let ends = c
        .rels
        .iter()
        .flat_map(|r| [r.from, r.to])
        .chain(c.lays.iter().flat_map(|l| [l.from, l.to]));
    for e in ends {
        match e {
            CEnd::Element(i) => {
                touched_e[i] = true;
                mark_b(c.elements[i].parent, &mut touched_b);
            }
            CEnd::Boundary(b) => mark_b(Some(b), &mut touched_b),
        }
    }
    let mut free_e: HashMap<Option<usize>, Vec<usize>> = HashMap::new();
    for (i, e) in c.elements.iter().enumerate() {
        if !touched_e[i] {
            free_e.entry(e.parent).or_default().push(i);
        }
    }
    let mut free_b: HashMap<Option<usize>, Vec<usize>> = HashMap::new();
    for (i, b) in c.boundaries.iter().enumerate() {
        if !touched_b[i] {
            free_b.entry(b.parent).or_default().push(i);
        }
    }
    let mut keys_e: Vec<&Option<usize>> = free_e.keys().collect();
    keys_e.sort();
    for k in keys_e {
        let list = &free_e[k];
        for w in 0..list.len().saturating_sub(c.shape_in_row) {
            if edges.len() >= MAX_EDGES * 2 {
                break;
            }
            edges.push(GEdge {
                from: End::Node(list[w]),
                to: End::Node(list[w + c.shape_in_row]),
                label: None,
            });
            minlen.push(1);
        }
    }
    let mut keys_b: Vec<&Option<usize>> = free_b.keys().collect();
    keys_b.sort();
    for k in keys_b {
        let list = &free_b[k];
        for w in 0..list.len().saturating_sub(c.boundary_in_row) {
            if edges.len() >= MAX_EDGES * 2 {
                break;
            }
            edges.push(GEdge {
                from: End::Cluster(list[w]),
                to: End::Cluster(list[w + c.boundary_in_row]),
                label: None,
            });
            minlen.push(1);
        }
    }
    // A pair in two different boundaries cannot share a rank: the target
    // goes first or last among its own neighbours instead.
    let mut perm: Vec<usize> = (0..ne).collect();
    for &(a, b, after) in &pairs {
        if a == b || c.elements[a].parent == c.elements[b].parent {
            continue;
        }
        let Some(pb) = perm.iter().position(|&x| x == b) else {
            continue;
        };
        let parent = c.elements[b].parent;
        let siblings: Vec<usize> = (0..perm.len())
            .filter(|&k| c.elements[perm[k]].parent == parent)
            .collect();
        perm.remove(pb);
        let at = if after {
            siblings.last().map_or(perm.len(), |&k| k.min(perm.len()))
        } else {
            siblings.first().copied().unwrap_or(0).min(perm.len())
        };
        perm.insert(at, b);
    }
    let mut slot = vec![0usize; ne];
    for (k, &e) in perm.iter().enumerate() {
        slot[e] = k;
    }
    for e in &mut edges {
        for end in [&mut e.from, &mut e.to] {
            if let End::Node(i) = end {
                *i = slot[*i];
            }
        }
    }
    let same_rank: Vec<(usize, usize, bool)> = pairs
        .iter()
        .filter(|(a, b, _)| a != b && c.elements[*a].parent == c.elements[*b].parent)
        .map(|&(a, b, after)| (slot[a], slot[b], after))
        .collect();
    // fin2: `boxMargin` (10 by default) around each box widens the gaps.
    let gap = c.settings.shape_margin.unwrap_or(48.0)
        + 2.0 * (c.settings.box_margin.unwrap_or(10.0) - 10.0);
    let gap = gap.max(8.0);
    let graph = Graph {
        dir: if lr { Dir::Right } else { Dir::Down },
        nodes: perm
            .iter()
            .map(|&i| GNode {
                size: sizes[i],
                cluster: c.elements[i].parent,
                shape: Shape::Rect,
                beside: None,
            })
            .collect(),
        clusters: c
            .boundaries
            .iter()
            .zip(&titles)
            .map(|(b, t)| GCluster {
                parent: b.parent,
                title: *t,
                dir: None,
            })
            .collect(),
        edges,
        node_gap: gap,
        rank_gap: gap * 4.0 / 3.0,
    };
    let extras = Extras {
        minlen,
        styles: Vec::new(),
        same_rank,
    };
    let mut laid = layered::layout_with(&graph, layered::Style::Curved, &extras);
    // fin2: `nextLinePaddingX`: a row after the first (`c4ShapeInRow`)
    // starts further in.
    if let Some(dx) = c.settings.next_line_x.filter(|d| *d > 0.0) {
        let mut lists: Vec<&Vec<usize>> = free_e.values().collect();
        lists.sort();
        for list in lists {
            for &e in list.iter().skip(c.shape_in_row) {
                layered::shift_node(&mut laid, &graph, slot[e], Vec2::new(dx, 0.0));
            }
        }
    }
    let node_rect = |i: usize| laid.nodes[slot[i]];
    let mut placed = Placed::default();
    // Boundaries, outermost first.
    let depth = |mut b: usize| {
        let mut d = 0;
        while let Some(p) = c.boundaries[b].parent {
            b = p;
            d += 1;
            if d > MAX_DEPTH {
                break;
            }
        }
        d
    };
    let mut order: Vec<usize> = (0..nb).collect();
    order.sort_by_key(|&b| depth(b));
    let lines: Vec<&[Pos2]> = laid.lines[..real_edges].iter().map(|l| &l[..]).collect();
    for &b in &order {
        let Some(r) = laid.clusters[b] else { continue };
        let bd = &c.boundaries[b];
        let s = &bstyles[b];
        let border = s.border.map(rgb);
        let width = s.border_width.unwrap_or(match s.border_style {
            Some(LineKind::Bold) => 2.4,
            _ => 1.25,
        });
        let radius = if s.shape == Some(Outline::Rounded) {
            18.0
        } else if bd.node {
            4.0
        } else {
            8.0
        };
        let mut shape = PlacedShape::new(if s.shape == Some(Outline::EightSided) {
            ShapeKind::Polygon(octagon(r))
        } else {
            ShapeKind::Rect { rect: r, radius }
        });
        shape = shape.stroke(border.unwrap_or(Tone::Line), width);
        if bd.node {
            shape = shape.fill(s.bg.map(rgb).unwrap_or(Tone::Group));
        } else if let Some(bg) = s.bg {
            shape = shape.fill(rgb(bg));
        }
        // Boundaries are dashed, deployment nodes solid, unless styled.
        let dashed = match s.border_style {
            Some(LineKind::Dashed) | Some(LineKind::Dotted) => true,
            Some(_) => false,
            None => !bd.node,
        };
        if dashed {
            shape = shape.dashed();
        }
        if s.shadow == Some(true) {
            placed.shapes.push(
                PlacedShape::new(ShapeKind::Rect {
                    rect: r.translate(Vec2::new(3.0, 4.0)),
                    radius,
                })
                .fill(Tone::Rgb(0, 0, 0, 30))
                .back(),
            );
        }
        placed.shapes.push(shape.back());
        let tl = boundary_lines(c, bd, s);
        // fin2: `boundaryFontFamily`.
        let named = super::typefaces::in_family(c.settings.family("boundary"), measure);
        let measure: &dyn Fn(&str) -> Vec2 = &named;
        let first_text = placed.texts.len();
        let room = if s.sprite.is_some() { 24.0 } else { 0.0 };
        let text_size = lines_size(&tl, measure);
        let size = text_size + Vec2::new(room, 0.0);
        let (mut at, _) = super::title_spot(r, size, &lines, true);
        if bd.align == Align::Right {
            // On the right as written, unless a line runs through it there
            // and not where the title would otherwise go.
            let right = pos2(r.right() - 12.0 - size.x / 2.0, at.y);
            if !crosses(Rect::from_center_size(right, size), &lines)
                || crosses(Rect::from_center_size(at, size), &lines)
            {
                at = right;
            }
        }
        let crossed = crosses(Rect::from_center_size(at, size), &lines);
        // What is behind the title: the nearest deployment node's ground or
        // a coloured boundary, else the page.
        let mut behind = Tone::Paper;
        let (mut k, mut guard) = (Some(b), 0);
        while let Some(x) = k {
            let o = &c.boundaries[x];
            if let Some(bg) = bstyles[x].bg {
                behind = rgb(bg);
                break;
            }
            if o.node {
                behind = Tone::Group;
                break;
            }
            k = o.parent;
            guard += 1;
            if guard > MAX_DEPTH + 1 {
                break;
            }
        }
        if crossed {
            // A line runs under the title: cover it with that ground.
            placed.shapes.push(
                PlacedShape::new(ShapeKind::Rect {
                    rect: Rect::from_center_size(at, size + Vec2::new(8.0, 4.0)),
                    radius: 3.0,
                })
                .fill(behind),
            );
        }
        let ink = s.font.map(rgb);
        let left = at.x - size.x / 2.0;
        if s.sprite.is_some() {
            glyph(
                Rect::from_min_size(pos2(left, at.y - size.y / 2.0 + 1.0), Vec2::new(18.0, 13.0)),
                ink.unwrap_or(Tone::Muted),
                &mut placed.shapes,
            );
        }
        let mut y = at.y - size.y / 2.0;
        for (i, (t, k, bold)) in tl.into_iter().enumerate() {
            let m = measured(measure, &t, k, bold);
            let x = if bd.align == Align::Right && at.x > r.center().x {
                at.x + size.x / 2.0 - m.x / 2.0
            } else {
                left + room + m.x / 2.0
            };
            let mut pt = PlacedText::new(t, pos2(x, y + m.y / 2.0))
                .size(k)
                .color(ink.unwrap_or(if i == 0 { Tone::Ink } else { Tone::Muted }));
            if bold {
                pt = pt.strong();
            }
            // An author's colour on the page reads in either appearance
            // (on screen it is shifted until it does; exports keep it).
            if ink.is_some() && behind == Tone::Paper && !crossed {
                pt.ground = true;
            }
            placed.texts.push(pt);
            y += m.y + 1.0;
        }
        if let Some(f) = c.settings.family("boundary") {
            for t in first_text..placed.texts.len() {
                placed.text_fonts.push((t, f.to_owned()));
            }
        }
    }
    // Relationships.
    for (i, r) in c.rels.iter().enumerate() {
        let mut pts = laid.lines[i].clone();
        if pts.len() < 2 {
            continue;
        }
        let s = &rstyles[i];
        let flipped = reversed(r.kind);
        let (a, b) = if flipped {
            (r.to, r.from)
        } else {
            (r.from, r.to)
        };
        if let CEnd::Element(e) = a {
            pts[0] = onto_shape(&c.elements[e], node_rect(e), pts[0]);
        }
        if let CEnd::Element(e) = b {
            let last = pts.len() - 1;
            pts[last] = onto_shape(&c.elements[e], node_rect(e), pts[last]);
        }
        let mut line = PlacedLine::new(pts);
        match r.kind {
            RelKind::Back => line.arrow_start = true,
            RelKind::Both => {
                line.arrow_start = true;
                line.arrow_end = true;
            }
            _ if flipped => line.arrow_start = true,
            _ => line.arrow_end = true,
        }
        if let Some(lc) = s.line {
            line.color = Some(rgb(lc));
        }
        let index = placed.lines.len();
        placed.lines.push(line);
        placed.style_line(index, line_look(s.kind, s.width));
        if let (Some(center), Some(size)) = (laid.labels[i], label_sizes[i]) {
            let center = center + r.offset;
            let tl = rel_lines(c, i, s);
            // fin2: `messageFontFamily`.
            let named = super::typefaces::in_family(c.settings.family("message"), measure);
            let measure: &dyn Fn(&str) -> Vec2 = &named;
            let first_text = placed.texts.len();
            let sprite = if s.sprite.is_some() { 22.0 } else { 0.0 };
            let text_h: f32 = tl
                .iter()
                .map(|(t, k, bold)| measured(measure, t, *k, *bold).y + 1.0)
                .sum();
            let mut y = center.y - text_h / 2.0;
            let shift = sprite / 2.0;
            if s.sprite.is_some() {
                glyph(
                    Rect::from_center_size(
                        pos2(center.x - (size.x - sprite) / 2.0 - 2.0, center.y),
                        Vec2::new(18.0, 13.0),
                    ),
                    s.text.map(rgb).unwrap_or(Tone::Muted),
                    &mut placed.shapes,
                );
            }
            for (k, (t, sz, bold)) in tl.into_iter().enumerate() {
                let m = measured(measure, &t, sz, bold);
                let tone = s
                    .text
                    .map(rgb)
                    .unwrap_or(if k == 0 { Tone::Ink } else { Tone::Muted });
                let mut pt = PlacedText::new(t, pos2(center.x + shift, y + m.y / 2.0))
                    .size(sz)
                    .color(tone)
                    .ground();
                if k > 0 {
                    pt = pt.italic();
                }
                if bold {
                    pt = pt.strong();
                }
                placed.texts.push(pt);
                y += m.y + 1.0;
            }
            if let Some(f) = c.settings.family("message") {
                for t in first_text..placed.texts.len() {
                    placed.text_fonts.push((t, f.to_owned()));
                }
            }
        }
    }
    for (i, e) in c.elements.iter().enumerate() {
        // fin2: in its kind's `{kind}FontFamily`.
        let key = kind_key(e);
        let family = c.settings.family(&key);
        let named = super::typefaces::in_family(family, measure);
        let first_text = placed.texts.len();
        draw_element(c, e, &styles[i], node_rect(i), &named, &mut placed);
        if let Some(f) = family {
            for t in first_text..placed.texts.len() {
                placed.text_fonts.push((t, f.to_owned()));
            }
        }
    }
    let mut size = laid.size;
    if c.legend {
        let entries = legend_entries(c);
        if !entries.is_empty() {
            let at = pos2(laid.size.x + 8.0, layered::MARGIN);
            let s = draw_legend(&entries, at, measure, &mut placed);
            size = size.max(at.to_vec2() + s + Vec2::splat(layered::MARGIN));
        }
    }
    let mut min = pos2(0.0, 0.0);
    for t in &placed.texts {
        let m = measured(measure, &t.text, t.size, t.strong);
        size = size.max(t.center.to_vec2() + m / 2.0 + Vec2::splat(layered::MARGIN));
        min = min.min(t.center - m / 2.0 - Vec2::splat(layered::MARGIN));
    }
    // Labels moved by an offset may reach past the top or left; the
    // `diagramMargin` settings add room all round.
    let margin = c.settings.margin.unwrap_or(Vec2::ZERO);
    let shift = Vec2::new((-min.x).max(0.0), (-min.y).max(0.0)) + margin;
    if shift != Vec2::ZERO {
        super::paint::translate(&mut placed, shift);
        size += shift;
    }
    size += margin;
    placed.size = size;
    placed.sketch = c.sketch;
    super::add_title(&mut placed, c.title.as_deref(), measure);
    placed
}
