//! Diagrams from ```mermaid blocks, parsed, laid out and drawn by Note Lab
//! itself (render slice; every type past flowcharts and sequences, the
//! layered router and the shared drawing model: mermaid slice). Nothing here
//! runs scripts, follows `click` links or loads anything.
//!
//! Supported: every type in Mermaid's documentation (wave 7). Flowcharts,
//! sequence, class, state, entity relationship, requirement, Gantt, pie,
//! user journey, timeline, mind map, git graph, quadrant, XY and Sankey
//! diagrams (mermaid and mm-polish slices); C4, architecture, block and
//! packet diagrams (mm-structure); use case, swimlane, ZenUML, event
//! modeling and agentflow diagrams (mm-flows); kanban, radar, treemap,
//! Venn, Ishikawa, Wardley, Cynefin and tree views (mm-charts). Front matter
//! and `%%{init}%%` settings, themes and rich labels apply to all of them
//! (`config`, `label`). An unknown type shows its source with a short note;
//! a diagram that cannot be read shows its source with the line and the
//! reason ("Line 4: …").
//!
//! Each type has a parser and a layout that produce one model, `Placed`:
//! boxes, lines and texts (the render slice's original three lists) plus
//! `shapes` (filled and stroked marks such as pie slices, bars, dots and
//! arrow markers). Colours are roles (`Tone`), resolved per appearance when
//! drawn. The Read view, Live Preview, HTML export (SVG) and PDF export all
//! draw from that one model through `paint::primitives`.
//!
//! Everything is bounded: the source size and lines, items per diagram,
//! nesting and label lengths; layouts are near-linear with a fixed number
//! of passes.
use super::{egui, theme, Color32, Vec2};
use egui::{pos2, Pos2, Rect};
use std::{cell::RefCell, collections::HashMap, sync::Arc};

#[path = "desktop_mermaid_agentflow.rs"] // mm-flows
pub(super) mod agentflow; // mm-flows
#[path = "desktop_mermaid_architecture.rs"]
pub(super) mod architecture; // mm-structure
#[path = "desktop_mermaid_block.rs"]
pub(super) mod block; // mm-structure
#[path = "desktop_mermaid_c4.rs"]
pub(super) mod c4; // mm-structure
#[path = "desktop_mermaid_charts.rs"]
pub(super) mod charts;
#[path = "desktop_mermaid_class.rs"]
pub(super) mod class;
#[path = "desktop_mermaid_config.rs"]
pub(super) mod config; // mm-polish: settings, themes, rich labels and icons
#[path = "desktop_mermaid_er.rs"]
pub(super) mod er;
#[path = "desktop_mermaid_eventmodel.rs"] // mm-flows
pub(super) mod eventmodel; // mm-flows
#[cfg(test)]
#[path = "desktop_mermaid_examples.rs"]
pub(super) mod examples;
#[path = "desktop_mermaid_flowkit.rs"] // mm-flows
pub(super) mod flowkit; // mm-flows
#[cfg(test)] // mm-flows
#[path = "desktop_mermaid_flows_examples.rs"] // mm-flows
pub(super) mod flows_examples; // mm-flows
#[cfg(test)] // mm-flows
#[path = "desktop_mermaid_flows_tests.rs"] // mm-flows
mod flows_tests; // mm-flows
#[path = "desktop_mermaid_gantt.rs"]
pub(super) mod gantt;
#[path = "desktop_mermaid_git.rs"]
pub(super) mod git;
#[path = "desktop_mermaid_icons.rs"]
pub(super) mod icons;
#[path = "desktop_mermaid_label.rs"]
pub(super) mod label;
#[path = "desktop_mermaid_lanes.rs"] // mm-flows
pub(super) mod lanes; // mm-flows
#[path = "desktop_mermaid_layered.rs"]
pub(super) mod layered;
#[path = "desktop_mermaid_mindmap.rs"]
pub(super) mod mindmap;
#[path = "desktop_mermaid_packet.rs"]
pub(super) mod packet; // mm-structure
#[path = "desktop_mermaid_paint.rs"]
pub(super) mod paint;
#[cfg(test)]
#[path = "desktop_mermaid_polish_examples.rs"]
pub(super) mod polish_examples;
#[cfg(test)]
#[path = "desktop_mermaid_polish_tests.rs"]
mod polish_tests;
// fin-polish: the last gaps of the 15 types.
#[cfg(test)]
#[path = "desktop_mermaid_fin_tests.rs"]
mod fin_tests;
#[path = "desktop_mermaid_sequence.rs"]
mod sequence;
// fin-polish: the twelve curves.
#[path = "desktop_mermaid_curves.rs"]
pub(super) mod curves;
// fin2: installed faces a `fontFamily` names, measured for exports.
#[path = "desktop_mermaid_typefaces.rs"]
pub(super) mod typefaces;
// November 2026 bug review: one regression test per fix.
#[cfg(test)]
#[path = "desktop_mermaid_review_tests.rs"]
mod review_tests;
// mm-polish: the flowchart shape catalogue.
#[path = "desktop_mermaid_shapes.rs"]
pub(super) mod shapes;
#[path = "desktop_mermaid_state.rs"]
pub(super) mod state;
#[path = "desktop_mermaid_story.rs"]
pub(super) mod story;
#[cfg(test)]
#[path = "desktop_mermaid_structure_examples.rs"]
pub(super) mod structure_examples; // mm-structure
#[cfg(test)]
#[path = "desktop_mermaid_structure_tests.rs"]
mod structure_tests; // mm-structure
#[cfg(test)]
#[path = "desktop_mermaid_tests.rs"]
mod tests;
#[path = "desktop_mermaid_usecase.rs"] // mm-flows
pub(super) mod usecase; // mm-flows
#[path = "desktop_mermaid_zenuml.rs"] // mm-flows
pub(super) mod zenuml; // mm-flows

// mm-charts: Kanban, radar, treemap, Venn, Ishikawa, Wardley, Cynefin and
// tree views, with their shared pieces, examples and tests.
#[cfg(test)]
#[path = "desktop_mermaid_charts_examples.rs"]
pub(super) mod charts_examples; // mm-charts
#[path = "desktop_mermaid_charts_kit.rs"]
pub(super) mod charts_kit; // mm-charts
#[cfg(test)]
#[path = "desktop_mermaid_charts_tests.rs"]
mod charts_tests; // mm-charts
#[path = "desktop_mermaid_cynefin.rs"]
pub(super) mod cynefin; // mm-charts
#[path = "desktop_mermaid_ishikawa.rs"]
pub(super) mod ishikawa; // mm-charts
#[path = "desktop_mermaid_kanban.rs"]
pub(super) mod kanban; // mm-charts
#[path = "desktop_mermaid_radar.rs"]
pub(super) mod radar; // mm-charts
#[path = "desktop_mermaid_treemap.rs"]
pub(super) mod treemap; // mm-charts
#[path = "desktop_mermaid_treeview.rs"]
pub(super) mod treeview; // mm-charts
#[path = "desktop_mermaid_venn.rs"]
pub(super) mod venn; // mm-charts
#[path = "desktop_mermaid_wardley.rs"]
pub(super) mod wardley; // mm-charts

pub(super) use paint::{Align, LineStyle, Mark, Paint, PlacedShape, ShapeKind, Tone};
pub(super) use sequence::layout_sequence;

pub(super) const MAX_SOURCE: usize = 64 * 1024;
const MAX_LINES: usize = 4000;
pub(super) const MAX_NODES: usize = 500;
pub(super) const MAX_EDGES: usize = 1000;
const MAX_GROUPS: usize = 64;
pub(super) const MAX_DEPTH: usize = 8;
pub(super) const MAX_LABEL: usize = 200;
pub(super) const MAX_PARTICIPANTS: usize = 60;
pub(super) const MAX_ITEMS: usize = 500;
/// Diagram font size, in points before scaling.
pub(super) const FONT: f32 = 13.0;

pub(super) fn is_mermaid(language: &str) -> bool {
    language.trim().eq_ignore_ascii_case("mermaid")
}

// ---------------------------------------------------------------- model

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Dir {
    Down,
    Up,
    Right,
    Left,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Shape {
    Rect,
    Round,
    Stadium,
    Circle,
    Diamond,
    Hexagon,
}
/// Flowchart shapes drawn over a plain box (mermaid slice).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub(super) enum Variant {
    #[default]
    Plain,
    Subroutine,
    Cylinder,
    LeanRight,
    LeanLeft,
    Trapezoid,
    TrapezoidDown,
    Flag,
    DoubleCircle,
    // mm-polish: the rest of the `@{ shape: … }` catalogue (`shapes`).
    SmallCircle,
    FilledCircle,
    FramedCircle,
    CrossedCircle,
    HCylinder,
    LinedCylinder,
    PaperTape,
    Bang,
    Browser,
    Bucket,
    Card,
    Cloud,
    Hourglass,
    Bolt,
    BraceLeft,
    BraceRight,
    Braces,
    Console,
    DataStore,
    Delay,
    Display,
    Divided,
    Document,
    LinedDocument,
    TaggedDocument,
    Documents,
    Triangle,
    FlippedTriangle,
    Folder,
    Fork,
    WindowPane,
    LinedRect,
    LoopLimit,
    ManualInput,
    Stacked,
    Person,
    StoredData,
    TaggedRect,
    Text,
    /// `@{ icon: … }` and `@{ img: … }` nodes (their details in `Node::media`).
    Icon,
    Image,
}
/// An author's colours from `style` and `classDef` (fill, stroke, text),
/// each a safe hex or named colour.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub(super) struct Colors {
    pub fill: Option<[u8; 3]>,
    pub stroke: Option<[u8; 3]>,
    pub color: Option<[u8; 3]>,
}
impl Colors {
    fn over(self, top: Colors) -> Colors {
        Colors {
            fill: top.fill.or(self.fill),
            stroke: top.stroke.or(self.stroke),
            color: top.color.or(self.color),
        }
    }
    fn is_empty(&self) -> bool {
        *self == Colors::default()
    }
}
/// mm-polish: an outline's width and dashes (`stroke-width`,
/// `stroke-dasharray`), and how fast its dashes run (`animation`).
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub(super) struct Outline {
    pub width: Option<f32>,
    pub dash: Option<(f32, f32)>,
    pub flow: Option<f32>,
}
impl Outline {
    fn over(self, top: Outline) -> Outline {
        Outline {
            width: top.width.or(self.width),
            dash: top.dash.or(self.dash),
            flow: top.flow.or(self.flow),
        }
    }
}
/// Dash speeds for `animation: fast`, `slow` and `animate: true`.
const FLOW_FAST: f32 = 60.0;
const FLOW_SLOW: f32 = 22.0;

/// `stroke-width:4px,stroke-dasharray:5 5,animation:fast` (commas inside a
/// dash list may be written `\,`).
pub(super) fn parse_outline(text: &str) -> Outline {
    let mut out = Outline::default();
    let text = text.replace("\\,", " ");
    for part in text.split(',') {
        let Some((key, value)) = part.split_once(':') else {
            continue;
        };
        let value = value.trim().trim_end_matches(';').trim();
        match key.trim() {
            "stroke-width" => {
                out.width = value
                    .trim_end_matches("px")
                    .trim()
                    .parse::<f32>()
                    .ok()
                    .filter(|w| w.is_finite() && *w > 0.0)
                    .map(|w| w.clamp(0.3, 12.0));
            }
            "stroke-dasharray" => {
                let nums: Vec<f32> = value
                    .split(|c: char| c.is_whitespace() || c == ',')
                    .filter_map(|n| n.trim_end_matches("px").parse::<f32>().ok())
                    .filter(|n| n.is_finite() && *n >= 0.0)
                    .take(2)
                    .collect();
                out.dash = match nums.as_slice() {
                    // Tiny dashes would take millions of steps to draw.
                    [a] if *a > 0.0 => Some((a.max(0.5), a.max(0.5))),
                    [a, b] if *a + *b > 0.0 => Some((a.max(0.5), b.max(0.5))),
                    _ => None,
                };
            }
            "animation" => {
                let v = value.to_ascii_lowercase();
                out.flow = Some(if v.contains("fast") {
                    FLOW_FAST
                } else if v == "none" {
                    0.0
                } else {
                    FLOW_SLOW
                });
            }
            _ => {}
        }
    }
    out
}

/// mm-polish: where an icon or image node puts its label, and its size.
#[derive(Clone, Debug, PartialEq, Default)]
pub(super) struct Media {
    /// The icon's name (`fa:user`); `None` for an image.
    pub icon: Option<String>,
    /// `square`, `circle` or `rounded`: the ground behind an icon.
    pub form: Option<String>,
    pub label_top: bool,
    pub size: Vec2,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Node {
    pub id: String,
    pub label: String,
    pub shape: Shape,
    pub group: Option<usize>,
    pub variant: Variant,
    pub colors: Colors,
    pub classes: Vec<String>,
    /// mm-polish: the `internal-link` class — the node opens the
    /// note its label names.
    pub link: bool,
    /// mm-polish: outline width and dashes.
    pub outline: Outline,
    /// mm-polish: an icon or image node.
    pub media: Option<Media>,
}
/// mm-polish: how an edge's line bends (`flowchart.curve`, an edge's
/// `curve`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub(super) enum Curve {
    #[default]
    Smooth,
    Linear,
    #[allow(dead_code)]
    Step,
    /// fin-polish: one of the twelve d3 curves, drawn faithfully from the
    /// edge's waypoints (`curves`).
    Named(curves::Kind),
}
impl Curve {
    fn named(name: &str) -> Option<Curve> {
        let kind = curves::Kind::named(name)?;
        Some(match kind {
            curves::Kind::Linear => Curve::Linear,
            other => Curve::Named(other),
        })
    }
}
/// mm-polish: an edge's look from `linkStyle`, classes and its id's
/// properties.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub(super) struct EdgeLook {
    pub color: Option<[u8; 3]>,
    pub text: Option<[u8; 3]>,
    pub outline: Outline,
    pub curve: Option<Curve>,
    /// fin-polish: `e1@{ step: 2 }`.
    pub step: Option<u16>,
}
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Edge {
    pub from: usize,
    pub to: usize,
    pub label: String,
    pub arrow: bool,
    pub both: bool,
    pub dashed: bool,
    pub thick: bool,
    pub hidden: bool,
    /// The end is a subgraph (`from`/`to` index `groups`), not a node.
    pub from_group: bool,
    pub to_group: bool,
    /// mm-polish: the edge's id (`e1@-->`), its end marks (`o`, `x`), its
    /// length in ranks (`--->` is 2) and its look.
    pub id: Option<String>,
    pub start: Mark,
    pub end: Mark,
    pub len: usize,
    pub look: EdgeLook,
}
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Group {
    pub title: String,
    pub parent: Option<usize>,
    pub id: String,
    pub dir: Option<Dir>,
    pub colors: Colors,
    /// mm-polish: `subgraph id:::class` and `class id name`.
    pub classes: Vec<String>,
}
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Flow {
    pub dir: Dir,
    pub nodes: Vec<Node>,
    pub edges: Vec<Edge>,
    pub groups: Vec<Group>,
    /// mm-polish: `flowchart.curve`.
    pub curve: Curve,
}

/// mm-polish: `flowchart.curve` and friends.
fn configure_flow(f: &mut Flow, cfg: &config::Config) {
    if let Some(c) = cfg
        .any(&["flowchart.curve", "curve"])
        .and_then(Curve::named)
    {
        f.curve = c;
    }
}
#[cfg_attr(not(test), allow(unused_imports))]
pub(super) use sequence::{Item, Sequence};

#[derive(Clone, Debug, PartialEq)]
pub(super) enum Diagram {
    Flow(Flow),
    Sequence(Sequence),
    Class(class::Class),
    State(state::State),
    Er(er::Er),
    Requirement(er::Requirement),
    Gantt(gantt::Gantt),
    Pie(charts::Pie),
    Quadrant(charts::Quadrant),
    XyChart(charts::XyChart),
    Sankey(charts::Sankey),
    Journey(story::Journey),
    Timeline(story::Timeline),
    Mindmap(mindmap::Mindmap),
    Git(git::Git),
    C4(c4::C4),                               // mm-structure
    Architecture(architecture::Architecture), // mm-structure
    Block(block::Block),                      // mm-structure
    Packet(packet::Packet),                   // mm-structure
    Kanban(kanban::Kanban),                   // mm-charts
    Radar(radar::Radar),                      // mm-charts
    Treemap(treemap::Treemap),                // mm-charts
    Venn(venn::Venn),                         // mm-charts
    Ishikawa(ishikawa::Ishikawa),             // mm-charts
    Wardley(wardley::Wardley),                // mm-charts
    Cynefin(cynefin::Cynefin),                // mm-charts
    TreeView(treeview::TreeView),             // mm-charts
    UseCase(usecase::UseCase),                // mm-flows
    Swimlane(lanes::Swimlane),                // mm-flows
    ZenUml(zenuml::ZenUml),                   // mm-flows
    EventModel(eventmodel::EventModel),       // mm-flows
    Agentflow(agentflow::Agentflow),          // mm-flows
    /// The diagram's type word, which Note Lab does not draw yet.
    Unsupported(String),
    /// The source could not be read: where and why (mermaid slice).
    Error {
        kind: String,
        line: usize,
        message: String,
    },
    /// Nothing drawable was found.
    Empty,
}

impl Diagram {
    /// What a reader is told instead of a drawing, if there is none.
    pub(super) fn problem(&self) -> Option<String> {
        match self {
            Diagram::Unsupported(kind) if !kind.is_empty() => Some(format!(
                "Diagram type not supported yet ({kind}). Showing its source."
            )),
            Diagram::Unsupported(_) => {
                Some("Diagram type not supported yet. Showing its source.".into())
            }
            Diagram::Error { line, message, .. } => Some(format!("Line {line}: {message}")),
            Diagram::Empty => {
                Some("This diagram has nothing Note Lab can draw. Showing its source.".into())
            }
            _ => None,
        }
    }
    /// A one-line description, for screen readers and exported pages.
    pub(super) fn summary(&self) -> String {
        let n = |count: usize, one: &str, many: &str| {
            format!("{count} {}", if count == 1 { one } else { many })
        };
        match self {
            Diagram::Flow(f) => format!(
                "Flowchart with {} nodes and {} connections",
                f.nodes.len(),
                f.edges.len()
            ),
            Diagram::Sequence(s) => format!(
                "Sequence diagram with {} participants and {} steps",
                s.participants.len(),
                s.items.len()
            ),
            Diagram::Class(c) => format!(
                "Class diagram with {} and {}",
                n(c.classes.len(), "class", "classes"),
                n(c.relations.len(), "relationship", "relationships")
            ),
            Diagram::State(s) => format!(
                "State diagram with {} and {}",
                n(s.named_states(), "state", "states"),
                n(s.transitions.len(), "transition", "transitions")
            ),
            Diagram::Er(e) => format!(
                "Entity relationship diagram with {} and {}",
                n(e.entities.len(), "entity", "entities"),
                n(e.relations.len(), "relationship", "relationships")
            ),
            Diagram::Requirement(r) => format!(
                "Requirement diagram with {} and {}",
                n(r.boxes.len(), "item", "items"),
                n(r.relations.len(), "relationship", "relationships")
            ),
            Diagram::Gantt(g) => format!("Gantt chart with {}", n(g.tasks.len(), "task", "tasks")),
            Diagram::Pie(p) => format!("Pie chart with {}", n(p.slices.len(), "slice", "slices")),
            Diagram::Quadrant(q) => {
                format!(
                    "Quadrant chart with {}",
                    n(q.points.len(), "point", "points")
                )
            }
            Diagram::XyChart(x) => {
                format!("XY chart with {}", n(x.series.len(), "series", "series"))
            }
            Diagram::Sankey(s) => {
                format!("Sankey diagram with {}", n(s.flows.len(), "flow", "flows"))
            }
            Diagram::Journey(j) => {
                format!("User journey with {}", n(j.tasks.len(), "task", "tasks"))
            }
            Diagram::Timeline(t) => {
                format!("Timeline with {}", n(t.periods.len(), "period", "periods"))
            }
            Diagram::Mindmap(m) => format!("Mind map with {}", n(m.nodes.len(), "node", "nodes")),
            Diagram::Git(g) => format!(
                "Git graph with {} on {}",
                n(g.commits.len(), "commit", "commits"),
                n(g.branches.len(), "branch", "branches")
            ),
            Diagram::C4(c) => c.summary(),           // mm-structure
            Diagram::Architecture(a) => a.summary(), // mm-structure
            Diagram::Block(b) => b.summary(),        // mm-structure
            Diagram::Packet(p) => p.summary(),       // mm-structure
            // mm-charts
            Diagram::Kanban(k) => format!(
                "Kanban board with {} and {}",
                n(k.columns.len(), "column", "columns"),
                n(k.cards(), "card", "cards")
            ),
            // mm-charts
            Diagram::Radar(r) => format!(
                "Radar chart with {} and {}",
                n(r.axes.len(), "axis", "axes"),
                n(r.curves.len(), "curve", "curves")
            ),
            // mm-charts
            Diagram::Treemap(t) => format!(
                "Treemap with {} and {}",
                n(t.nodes.len() - t.leaves(), "section", "sections"),
                n(t.leaves(), "leaf", "leaves")
            ),
            // mm-charts
            Diagram::Venn(v) => format!(
                "Venn diagram with {} and {}",
                n(v.set_count, "set", "sets"),
                n(v.regions.len() - v.set_count, "overlap", "overlaps")
            ),
            // mm-charts
            Diagram::Ishikawa(f) => format!(
                "Ishikawa diagram with {} and {}",
                n(f.categories(), "category", "categories"),
                n(f.causes.len() - f.categories(), "cause", "causes")
            ),
            // mm-charts
            Diagram::Wardley(w) => format!(
                "Wardley map with {} and {}",
                n(w.components.len(), "component", "components"),
                n(w.links.len(), "link", "links")
            ),
            // mm-charts
            Diagram::Cynefin(c) => format!(
                "Cynefin map with {} and {}",
                n(c.items.iter().map(Vec::len).sum(), "item", "items"),
                n(c.moves.len(), "movement", "movements")
            ),
            // mm-charts
            Diagram::TreeView(t) => format!("Tree view with {}", n(t.items.len(), "item", "items")),
            Diagram::UseCase(u) => u.summary(),    // mm-flows
            Diagram::Swimlane(s) => s.summary(),   // mm-flows
            Diagram::ZenUml(z) => z.summary(),     // mm-flows
            Diagram::EventModel(e) => e.summary(), // mm-flows
            Diagram::Agentflow(a) => a.summary(),  // mm-flows
            _ => "Diagram".into(),
        }
    }
}

/// Why a diagram could not be read: its line (1 is the block's first line)
/// and the reason.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct ParseError {
    pub line: usize,
    pub message: String,
}
pub(super) fn fail<T>(line: usize, message: impl Into<String>) -> Result<T, ParseError> {
    Err(ParseError {
        line,
        message: message.into(),
    })
}
/// A line's text for messages: trimmed and cut short.
pub(super) fn quote(text: &str) -> String {
    let t = text.trim();
    let short: String = t.chars().take(48).collect();
    if short.len() < t.len() {
        format!("{short}…")
    } else {
        short
    }
}
/// Whether `c` opens a quoted string, `prev` being the character before
/// it: `"` always; `'` only at the start of a word, so the apostrophe in
/// `Bob's` is text, not an unclosed quote.
pub(super) fn opens_quote(prev: Option<char>, c: char) -> bool {
    c == '"' || (c == '\'' && !prev.is_some_and(char::is_alphanumeric))
}

// ---------------------------------------------------------------- reading

/// A label as shown: quotes removed, `<br>` as line breaks, bounded.
/// mm-polish: Markdown strings (`"`**bold** _italic_`"`, wrapped), `<b>`,
/// `<i>`, `<strong>` and `<em>`, entity codes (`#quot;`, `#9829;`) and
/// `fa:fa-…` icons, as marks every renderer understands (`label`).
pub(super) fn clean_label(raw: &str) -> String {
    let mut s = raw.trim();
    if s.len() >= 2
        && ((s.starts_with('"') && s.ends_with('"')) || (s.starts_with('\'') && s.ends_with('\'')))
    {
        s = &s[1..s.len() - 1];
    }
    let markdown = s.len() >= 2 && s.starts_with('`') && s.ends_with('`');
    let s = s.trim_matches('`');
    // Marks only ever come from here.
    let s: String = s.chars().filter(|c| !label::is_mark(*c)).collect();
    let out = if markdown {
        label::markdown(&s)
    } else if HTML_LABELS.with(|h| h.get()) {
        label::tags(&s)
    } else {
        // fin-polish: `htmlLabels: false`: only line breaks are read.
        label::breaks(&s)
    };
    let out = label::entities(&out).replace("\\n", "\n");
    let mut out = label::icons(&out);
    if markdown && MARKDOWN_WRAP.with(|w| w.get()) {
        out = label::wrap_lines(&out, label::MARKDOWN_WRAP);
    }
    label::cut(out, MAX_LABEL)
}

thread_local! {
    /// mm-polish: `markdownAutoWrap` of the diagram being read.
    static MARKDOWN_WRAP: std::cell::Cell<bool> = const { std::cell::Cell::new(true) };
    /// fin-polish: `htmlLabels` (off: tags other than `<br>` stay text).
    static HTML_LABELS: std::cell::Cell<bool> = const { std::cell::Cell::new(true) };
    /// mm-polish: the settings of the diagram being read, for parsers whose
    /// settings change what they read (Gantt's `inclusiveEndDates`).
    static READING: RefCell<config::Config> = RefCell::new(config::Config::default());
}
/// mm-polish: a setting of the diagram being read (fin-polish: and laid
/// out).
pub(super) fn reading_config<R>(f: impl FnOnce(&config::Config) -> R) -> R {
    READING.with(|c| f(&c.borrow()))
}
/// fin-polish: how many characters a flowchart label wraps at
/// (`flowchart.wrappingWidth`, in pixels; 30 by default).
fn wrap_chars() -> usize {
    setting(&["flowchart.wrappingWidth"], 40.0, 2000.0).map_or(30, |w| (w / 7.0).round() as usize)
}
/// fin-polish: a flowchart spacing setting in Note Lab's points (Mermaid's
/// defaults map onto Note Lab's own).
fn flow_space(key: &str, mermaid_default: f32, ours: f32) -> f32 {
    setting(&[&format!("flowchart.{key}")], 0.0, 400.0).map_or(ours, |v| v * ours / mermaid_default)
}

/// fin-polish: a theme variable's colour (`themeVariables.<name>`) of the
/// diagram being read or laid out.
pub(super) fn var_color(name: &str) -> Option<[u8; 3]> {
    reading_config(|c| {
        c.get(&format!("themeVariables.{name}"))
            .and_then(parse_color)
    })
}
/// fin-polish: `var_color` as an author's tone.
pub(super) fn var_tone(name: &str) -> Option<Tone> {
    var_color(name).map(|[r, g, b]| Tone::Rgb(r, g, b, 255))
}
/// fin-polish: a theme variable's number (`10px`, `0.7`).
pub(super) fn var_number(name: &str) -> Option<f32> {
    reading_config(|c| c.number(&[&format!("themeVariables.{name}")])).filter(|v| v.is_finite())
}
/// fin-polish: the first of several settings that is a number, bounded.
pub(super) fn setting(keys: &[&str], lo: f32, hi: f32) -> Option<f32> {
    reading_config(|c| c.number(keys))
        .filter(|v| v.is_finite())
        .map(|v| v.clamp(lo, hi))
}
/// fin-polish: the first of several settings that is a flag.
pub(super) fn setting_flag(keys: &[&str]) -> Option<bool> {
    reading_config(|c| c.flag(keys))
}
/// fin-polish: the first of several settings, as text.
pub(super) fn setting_text(keys: &[&str]) -> Option<String> {
    reading_config(|c| c.any(keys).map(str::to_owned))
}
/// fin-polish: `themeCSS` rules (`.name { fill: …; stroke: … }`) as class
/// styles in `classDef` form, for classes a diagram names without a
/// `classDef` of its own.
pub(super) fn css_classes() -> Vec<(String, String)> {
    reading_config(config::css_classes)
}

/// Wrap a label without line breaks of its own at about `max` characters
/// (icons count as two; formatting marks as nothing).
pub(super) fn wrap(text: &str, max: usize) -> String {
    if text.contains('\n') || label::visible_len(text) <= max {
        return text.to_owned();
    }
    let mut out = String::new();
    let mut line = 0usize;
    for word in text.split_whitespace() {
        let w = label::visible_len(word);
        if line > 0 && line + 1 + w > max {
            out.push('\n');
            line = 0;
        } else if line > 0 {
            out.push(' ');
            line += 1;
        }
        out.push_str(word);
        line += w;
    }
    out
}

/// Statements of a line: split at `;` outside brackets and quotes.
pub(super) fn statements(line: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let (mut depth, mut quote, mut start) = (0i32, false, 0);
    for (i, c) in line.char_indices() {
        match c {
            '"' => quote = !quote,
            '[' | '(' | '{' if !quote => depth += 1,
            ']' | ')' | '}' if !quote => depth -= 1,
            ';' if !quote && depth <= 0 => {
                out.push(&line[start..i]);
                start = i + 1;
            }
            _ => {}
        }
    }
    out.push(&line[start..]);
    out
}

const NAMED: [(&str, [u8; 3]); 40] = [
    ("black", [0, 0, 0]),
    ("white", [255, 255, 255]),
    ("red", [255, 0, 0]),
    ("green", [0, 128, 0]),
    ("blue", [0, 0, 255]),
    ("yellow", [255, 255, 0]),
    ("orange", [255, 165, 0]),
    ("purple", [128, 0, 128]),
    ("pink", [255, 192, 203]),
    ("gray", [128, 128, 128]),
    ("grey", [128, 128, 128]),
    ("lightgray", [211, 211, 211]),
    ("lightgrey", [211, 211, 211]),
    ("darkgray", [169, 169, 169]),
    ("darkgrey", [169, 169, 169]),
    ("silver", [192, 192, 192]),
    ("navy", [0, 0, 128]),
    ("teal", [0, 128, 128]),
    ("aqua", [0, 255, 255]),
    ("cyan", [0, 255, 255]),
    ("lime", [0, 255, 0]),
    ("olive", [128, 128, 0]),
    ("maroon", [128, 0, 0]),
    ("fuchsia", [255, 0, 255]),
    ("magenta", [255, 0, 255]),
    ("brown", [165, 42, 42]),
    ("gold", [255, 215, 0]),
    ("beige", [245, 245, 220]),
    ("ivory", [255, 255, 240]),
    ("lavender", [230, 230, 250]),
    ("coral", [255, 127, 80]),
    ("salmon", [250, 128, 114]),
    ("khaki", [240, 230, 140]),
    ("indigo", [75, 0, 130]),
    ("violet", [238, 130, 238]),
    ("tomato", [255, 99, 71]),
    ("lightblue", [173, 216, 230]),
    ("lightgreen", [144, 238, 144]),
    ("lightyellow", [255, 255, 224]),
    ("darkblue", [0, 0, 139]),
];

/// A safe colour: `#rgb`, `#rrggbb`, `#rrggbbaa` (alpha dropped), a common
/// name, or `rgb(r, g, b)`/`rgba(…)`. Anything else (urls, variables) is not
/// a colour.
pub(super) fn parse_color(text: &str) -> Option<[u8; 3]> {
    let t = text.trim().trim_end_matches(';').trim();
    if let Some(hex) = t.strip_prefix('#') {
        if !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        let v = |s: &str| u8::from_str_radix(s, 16).ok();
        return match hex.len() {
            3 | 4 => {
                let d = |i: usize| v(&hex[i..i + 1]).map(|x| x * 17);
                Some([d(0)?, d(1)?, d(2)?])
            }
            6 | 8 => Some([v(&hex[0..2])?, v(&hex[2..4])?, v(&hex[4..6])?]),
            _ => None,
        };
    }
    let lower = t.to_ascii_lowercase();
    if let Some(args) = lower
        .strip_prefix("rgba(")
        .or_else(|| lower.strip_prefix("rgb("))
        .and_then(|r| r.strip_suffix(')'))
    {
        let parts: Vec<u8> = args
            .split(',')
            .take(3)
            .filter_map(|p| p.trim().parse::<f32>().ok())
            .map(|f| f.clamp(0.0, 255.0) as u8)
            .collect();
        return (parts.len() == 3).then(|| [parts[0], parts[1], parts[2]]);
    }
    // mm-polish: `hsl(h, s%, l%)` and `hsla(…)`.
    if let Some(args) = lower
        .strip_prefix("hsla(")
        .or_else(|| lower.strip_prefix("hsl("))
        .and_then(|r| r.strip_suffix(')'))
    {
        let parts: Vec<f32> = args
            .split([',', ' ', '/'])
            .filter(|p| !p.trim().is_empty())
            .take(3)
            .filter_map(|p| {
                let p = p.trim().trim_end_matches('%').trim_end_matches("deg");
                p.parse::<f32>().ok().filter(|v| v.is_finite())
            })
            .collect();
        if let [h, sat, l] = parts[..] {
            let (h, sat, l) = (
                h.rem_euclid(360.0) / 360.0,
                (sat / 100.0).clamp(0.0, 1.0),
                (l / 100.0).clamp(0.0, 1.0),
            );
            let q = if l < 0.5 {
                l * (1.0 + sat)
            } else {
                l + sat - l * sat
            };
            let p = 2.0 * l - q;
            let hue = |t: f32| {
                let t = t.rem_euclid(1.0);
                let v = if t < 1.0 / 6.0 {
                    p + (q - p) * 6.0 * t
                } else if t < 0.5 {
                    q
                } else if t < 2.0 / 3.0 {
                    p + (q - p) * (2.0 / 3.0 - t) * 6.0
                } else {
                    p
                };
                (v * 255.0).round().clamp(0.0, 255.0) as u8
            };
            return Some([hue(h + 1.0 / 3.0), hue(h), hue(h - 1.0 / 3.0)]);
        }
        return None;
    }
    NAMED.iter().find(|(n, _)| *n == lower).map(|(_, c)| *c)
}
/// The alpha of `rgba(…)`, if any.
pub(super) fn parse_alpha(text: &str) -> Option<f32> {
    let lower = text.trim().to_ascii_lowercase();
    let args = lower
        .strip_prefix("rgba(")
        .or_else(|| lower.strip_prefix("hsla("))?
        .strip_suffix(')')?;
    args.split(',')
        .nth(3)?
        .trim()
        .parse::<f32>()
        .ok()
        .map(|a| a.clamp(0.0, 1.0))
}

/// `fill:#f9f,stroke:#333,color:white`: only fill, stroke and text colour.
pub(super) fn parse_colors(text: &str) -> Colors {
    let mut out = Colors::default();
    for part in text.split(',') {
        let Some((key, value)) = part.split_once(':') else {
            continue;
        };
        let value = parse_color(value);
        match key.trim() {
            "fill" | "background" => out.fill = value.or(out.fill),
            "stroke" => out.stroke = value.or(out.stroke),
            "color" => out.color = value.or(out.color),
            _ => {}
        }
    }
    out
}

/// The diagram's lines, numbered from the block's first line, without
/// front matter, comments, directives and accessibility lines.
pub(super) struct Source<'a> {
    /// The front matter's `title:`.
    pub title: Option<String>,
    /// mm-polish: front matter and `%%{init: …}%%` settings.
    pub config: config::Config,
    /// The type line.
    pub header: Option<(usize, &'a str)>,
    pub body: Vec<(usize, &'a str)>,
}

pub(super) fn read_source(source: &str) -> Source<'_> {
    let source = if source.len() > MAX_SOURCE {
        let mut cut = MAX_SOURCE;
        while !source.is_char_boundary(cut) {
            cut -= 1;
        }
        // Whole lines only: a line cut in two would read as a mistake.
        let cut = source[..cut].rfind('\n').unwrap_or(cut);
        &source[..cut]
    } else {
        source
    };
    let all: Vec<(usize, &str)> = source
        .lines()
        .take(MAX_LINES)
        .map(|l| l.trim_end_matches('\r'))
        .enumerate()
        .map(|(i, l)| (i + 1, l))
        .collect();
    let mut i = 0;
    let mut title = None;
    let mut cfg = config::Config::default();
    while i < all.len() && all[i].1.trim().is_empty() {
        i += 1;
    }
    if i < all.len() && all[i].1.trim() == "---" {
        let close = (i + 1..all.len()).find(|&j| all[j].1.trim() == "---");
        if let Some(close) = close {
            let lines: Vec<&str> = all[i + 1..close].iter().map(|&(_, l)| l).collect();
            config::read_front_matter(&lines, &mut cfg);
            // The top-level title (quotes and a trailing comment removed).
            if let Some(t) = cfg.get("title").map(clean_label) {
                if !t.trim().is_empty() {
                    title = Some(t);
                }
            }
            i = close + 1;
        }
    }
    let mut header = None;
    let mut body = Vec::new();
    let mut in_descr = false;
    // A directive over several lines, until its `}%%`.
    let mut directive: Option<String> = None;
    for &(no, line) in &all[i..] {
        let t = line.trim();
        if let Some(d) = directive.as_mut() {
            if d.len() < 8 * 1024 {
                d.push(' ');
                d.push_str(t);
            }
            if t.contains("}%%") {
                let text = directive.take().unwrap_or_default();
                read_directive_text(&text, &mut cfg);
            }
            continue;
        }
        if in_descr {
            if t.contains('}') {
                in_descr = false;
            }
            continue;
        }
        if t.starts_with("%%{") {
            if t.contains("}%%") {
                read_directive_text(t, &mut cfg);
            } else {
                directive = Some(t.to_owned());
            }
            continue;
        }
        if t.is_empty() || t.starts_with("%%") {
            continue;
        }
        if t.starts_with("accTitle") || t.starts_with("accDescr") {
            if t.starts_with("accDescr") && t.contains('{') && !t.contains('}') {
                in_descr = true;
            }
            continue;
        }
        if header.is_none() {
            header = Some((no, line.trim()));
        } else {
            body.push((no, line));
        }
    }
    Source {
        title,
        config: cfg,
        header,
        body,
    }
}

/// `%%{init: {…}}%%` (possibly gathered from several lines).
fn read_directive_text(text: &str, cfg: &mut config::Config) {
    let t = text.trim();
    let inner = t
        .strip_prefix("%%{")
        .map(|r| r.rsplit_once("}%%").map_or(r, |(a, _)| a))
        .unwrap_or(t);
    config::read_directive(inner, cfg);
}

/// Read a diagram's source.
pub(super) fn parse(source: &str) -> Diagram {
    let src = read_source(source);
    // mm-polish: Markdown strings wrap unless `markdownAutoWrap: false`.
    let wrap = src.config.flag(&["markdownAutoWrap"]).unwrap_or(true);
    let before = MARKDOWN_WRAP.with(|w| w.replace(wrap));
    let html = src
        .config
        .flag(&["htmlLabels", "flowchart.htmlLabels"])
        .unwrap_or(true);
    let html_before = HTML_LABELS.with(|h| h.replace(html));
    let saved = READING.with(|c| c.replace(src.config.clone()));
    let mut diagram = parse_source(source, &src);
    READING.with(|c| *c.borrow_mut() = saved);
    HTML_LABELS.with(|h| h.set(html_before));
    MARKDOWN_WRAP.with(|w| w.set(before));
    configure(&mut diagram, &src.config);
    diagram
}

/// mm-polish: per-diagram settings from the front matter and directives.
fn configure(diagram: &mut Diagram, cfg: &config::Config) {
    if cfg.is_empty() {
        return;
    }
    match diagram {
        Diagram::Flow(f) => configure_flow(f, cfg),
        Diagram::Sequence(s) => sequence::configure(s, cfg),
        Diagram::Gantt(g) => gantt::configure(g, cfg),
        Diagram::Git(g) => git::configure(g, cfg),
        Diagram::Pie(p) => charts::configure_pie(p, cfg),
        Diagram::XyChart(x) => charts::configure_xy(x, cfg),
        Diagram::Sankey(x) => charts::configure_sankey(x, cfg),
        Diagram::Quadrant(q) => charts::configure_quadrant(q, cfg),
        Diagram::Timeline(t) => story::configure_timeline(t, cfg),
        _ => {}
    }
}

fn parse_source(source: &str, src: &Source<'_>) -> Diagram {
    let Some((header_no, header)) = src.header else {
        return Diagram::Empty;
    };
    let mut words = header.split_whitespace();
    let kind = words.next().unwrap_or("").trim_end_matches(';');
    let kind = kind.split(':').next().unwrap_or(kind);
    let rest = header[header.find(kind).map_or(0, |i| i + kind.len())..].trim();
    let result: Result<Diagram, ParseError> = match kind {
        "graph" | "flowchart" | "flowchart-elk" => {
            let dir = match rest
                .split(|c: char| c.is_whitespace() || c == ';')
                .next()
                .unwrap_or("TD")
            {
                "LR" => Dir::Right,
                "RL" => Dir::Left,
                "BT" => Dir::Up,
                _ => Dir::Down,
            };
            // Statements may follow the header on its line.
            let tail = header
                .split_once(';')
                .map(|(_, t)| t)
                .filter(|t| !t.trim().is_empty());
            let mut all: Vec<(usize, &str)> = tail.into_iter().map(|t| (header_no, t)).collect();
            all.extend(src.body.iter().copied());
            parse_flow(&all, dir).map(Diagram::Flow)
        }
        "sequenceDiagram" => sequence::parse(&src.body).map(Diagram::Sequence),
        "classDiagram" | "classDiagram-v2" => class::parse(&src.body).map(Diagram::Class),
        "stateDiagram" | "stateDiagram-v2" => state::parse(&src.body).map(Diagram::State),
        "erDiagram" => er::parse(&src.body).map(Diagram::Er),
        "requirementDiagram" => er::parse_requirements(&src.body).map(Diagram::Requirement),
        "gantt" => gantt::parse(&src.body).map(Diagram::Gantt),
        "pie" => charts::parse_pie(rest, &src.body).map(Diagram::Pie),
        "quadrantChart" => charts::parse_quadrant(&src.body).map(Diagram::Quadrant),
        "xychart-beta" | "xychart" => charts::parse_xy(rest, &src.body).map(Diagram::XyChart),
        "sankey-beta" | "sankey" => charts::parse_sankey(&src.body).map(Diagram::Sankey),
        "journey" => story::parse_journey(&src.body).map(Diagram::Journey),
        "timeline" => story::parse_timeline(&src.body).map(Diagram::Timeline),
        "mindmap" => mindmap::parse(&src.body).map(Diagram::Mindmap),
        "gitGraph" => git::parse(rest, &src.body).map(Diagram::Git),
        "C4Context" | "C4Container" | "C4Component" | "C4Dynamic" | "C4Deployment" => {
            c4::parse(kind, &src.body).map(Diagram::C4)
        } // mm-structure
        "architecture-beta" | "architecture" => {
            architecture::parse(&src.body).map(Diagram::Architecture)
        } // mm-structure
        "block-beta" | "block" => block::parse(&src.body).map(Diagram::Block), // mm-structure
        "packet-beta" | "packet" => packet::parse(source, &src.body).map(Diagram::Packet), // mm-structure
        "kanban" => kanban::parse(&src.body).map(Diagram::Kanban), // mm-charts
        "radar-beta" | "radar" => radar::parse(&src.body).map(Diagram::Radar), // mm-charts
        "treemap-beta" | "treemap" => treemap::parse(&src.body).map(Diagram::Treemap), // mm-charts
        "venn-beta" | "venn" => venn::parse(&src.body).map(Diagram::Venn), // mm-charts
        "ishikawa-beta" | "ishikawa" => ishikawa::parse(&src.body).map(Diagram::Ishikawa), // mm-charts
        "wardley-beta" | "wardley" => wardley::parse(&src.body).map(Diagram::Wardley), // mm-charts
        "cynefin-beta" | "cynefin" => cynefin::parse(&src.body).map(Diagram::Cynefin), // mm-charts
        "treeView-beta" | "treeView" => treeview::parse(&src.body).map(Diagram::TreeView), // mm-charts
        "usecase-beta" | "usecase" => usecase::parse(&src.body).map(Diagram::UseCase), // mm-flows
        "swimlane-beta" | "swimlane" | "swimlanes-beta" | "swimlanes" => {
            lanes::parse(rest, &src.body).map(Diagram::Swimlane) // mm-flows
        }
        "zenuml" => zenuml::parse(&src.body).map(Diagram::ZenUml), // mm-flows
        "eventmodeling" | "eventmodeling-beta" => {
            eventmodel::parse(&src.body).map(Diagram::EventModel) // mm-flows
        }
        "agentflow" | "agentflow-beta" => {
            agentflow::parse(rest, &src.body).map(Diagram::Agentflow) // mm-flows
        }
        other => Ok(Diagram::Unsupported(other.chars().take(40).collect())),
    };
    let diagram = match result {
        Ok(d) => d,
        Err(e) => {
            return Diagram::Error {
                kind: kind.chars().take(40).collect(),
                line: e.line,
                message: e.message.chars().take(160).collect(),
            }
        }
    };
    let empty = match &diagram {
        Diagram::Flow(f) => f.nodes.is_empty() && f.groups.is_empty(),
        Diagram::Sequence(s) => s.participants.is_empty(),
        Diagram::Class(c) => c.classes.is_empty(),
        Diagram::State(s) => s.states.is_empty(),
        Diagram::Er(e) => e.entities.is_empty(),
        Diagram::Requirement(r) => r.boxes.is_empty(),
        Diagram::Gantt(g) => g.tasks.is_empty(),
        Diagram::Pie(p) => p.slices.is_empty(),
        Diagram::Quadrant(_) => false,
        Diagram::XyChart(x) => x.series.is_empty(),
        Diagram::Sankey(s) => s.flows.is_empty(),
        Diagram::Journey(j) => j.tasks.is_empty(),
        Diagram::Timeline(t) => t.periods.is_empty(),
        Diagram::Mindmap(m) => m.nodes.is_empty(),
        Diagram::Git(g) => g.commits.is_empty(),
        Diagram::C4(c) => c.elements.is_empty() && c.boundaries.is_empty(), // mm-structure
        Diagram::Architecture(a) => a.nodes.is_empty() && a.groups.is_empty(), // mm-structure
        Diagram::Block(b) => b.is_empty(),                                  // mm-structure
        Diagram::Packet(p) => p.fields.is_empty(),                          // mm-structure
        Diagram::Kanban(k) => k.columns.is_empty(),                         // mm-charts
        Diagram::Radar(r) => r.axes.is_empty(),                             // mm-charts
        Diagram::Treemap(t) => t.nodes.is_empty(),                          // mm-charts
        Diagram::Venn(v) => v.set_count == 0,                               // mm-charts
        Diagram::Ishikawa(f) => f.effect.trim().is_empty(),                 // mm-charts
        Diagram::TreeView(t) => t.items.is_empty(),                         // mm-charts
        Diagram::UseCase(u) => u.elements.is_empty(),                       // mm-flows
        Diagram::Swimlane(s) => s.flow.nodes.is_empty() && s.lanes.is_empty(), // mm-flows
        Diagram::ZenUml(z) => z.participants() == 0,                        // mm-flows
        Diagram::EventModel(e) => e.frames.is_empty(),                      // mm-flows
        Diagram::Agentflow(a) => a.steps.is_empty() && a.flows.is_empty(),  // mm-flows
        _ => false,
    };
    if empty {
        Diagram::Empty
    } else {
        diagram
    }
}

// ---------------------------------------------------------------- flowcharts

struct FlowParser {
    flow: Flow,
    ids: HashMap<String, usize>,
    stack: Vec<usize>,
    /// Whether a node was ever given a shape or label (a bare id that names
    /// a subgraph is an edge to that subgraph).
    declared: Vec<bool>,
    class_defs: HashMap<String, Colors>,
    styles: Vec<(String, Colors)>,
    class_of: Vec<(String, String)>,
    /// mm-polish: outlines of classes and styles, edge ids, `linkStyle`
    /// lines (`None`: `default`) and edge properties (`e1@{ … }`).
    class_outlines: HashMap<String, Outline>,
    style_outlines: Vec<(String, Outline)>,
    edge_ids: HashMap<String, usize>,
    link_styles: Vec<(Option<usize>, String)>,
    edge_props: Vec<(usize, Vec<(String, String)>)>,
    /// fin-polish: subgraphs written `id@{ view: collapsed }`.
    collapsed: Vec<usize>,
}
impl FlowParser {
    fn node(&mut self, id: &str, label: Option<(String, Shape, Variant)>) -> Option<usize> {
        let group = self.stack.last().copied().filter(|&g| g != usize::MAX);
        if let Some(&i) = self.ids.get(id) {
            if let Some((label, shape, variant)) = label {
                self.flow.nodes[i].label = label;
                self.flow.nodes[i].shape = shape;
                self.flow.nodes[i].variant = variant;
                self.declared[i] = true;
            }
            // A later subgraph takes the node over, unless it encloses the
            // node's subgraph already.
            if let Some(g) = group {
                let mut encloses = false;
                let mut k = self.flow.nodes[i].group;
                let mut guard = 0;
                while let Some(c) = k {
                    if c == g {
                        encloses = true;
                        break;
                    }
                    k = self.flow.groups[c].parent;
                    guard += 1;
                    if guard > MAX_DEPTH {
                        break;
                    }
                }
                if !encloses {
                    self.flow.nodes[i].group = Some(g);
                }
            }
            return Some(i);
        }
        if self.flow.nodes.len() >= MAX_NODES {
            return None;
        }
        let declared = label.is_some();
        let (label, shape, variant) =
            label.unwrap_or_else(|| (clean_label(id), Shape::Rect, Variant::Plain));
        let i = self.flow.nodes.len();
        self.flow.nodes.push(Node {
            id: id.to_owned(),
            label,
            shape,
            group,
            variant,
            colors: Colors::default(),
            classes: Vec::new(),
            link: false,
            outline: Outline::default(),
            media: None,
        });
        self.declared.push(declared);
        self.ids.insert(id.to_owned(), i);
        Some(i)
    }
}

pub(super) struct Cursor<'a> {
    pub s: &'a str,
    pub i: usize,
}
impl<'a> Cursor<'a> {
    pub fn rest(&self) -> &'a str {
        &self.s[self.i..]
    }
    pub fn ws(&mut self) {
        let r = self.rest();
        self.i += r.len() - r.trim_start().len();
    }
    pub fn eat(&mut self, p: &str) -> bool {
        if self.rest().starts_with(p) {
            self.i += p.len();
            true
        } else {
            false
        }
    }
    pub fn done(&self) -> bool {
        self.rest().trim().is_empty()
    }
}

/// mm-polish: `key: value` pairs of an `@{ … }` body; values may be
/// quoted and hold commas.
pub(super) fn props(body: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut rest = body.trim();
    while !rest.is_empty() && out.len() < 24 {
        let Some(colon) = rest.find(':') else {
            break;
        };
        let key = rest[..colon]
            .trim()
            .trim_matches(['"', '\'', ','])
            .trim()
            .to_owned();
        let after = rest[colon + 1..].trim_start();
        let (value, next) = match after.chars().next() {
            Some(q @ ('"' | '\'')) => match after[1..].find(q) {
                Some(end) => (after[1..1 + end].to_owned(), &after[1 + end + 1..]),
                None => (after[1..].to_owned(), ""),
            },
            _ => {
                let end = after.find(',').unwrap_or(after.len());
                (after[..end].trim().to_owned(), &after[end..])
            }
        };
        out.push((key, value));
        rest = next.trim_start().trim_start_matches(',').trim_start();
    }
    out
}

/// `@{ shape: …, label: "…" }` (Mermaid's newer node syntax).
#[allow(dead_code)]
fn shape_named(name: &str) -> (Shape, Variant) {
    if let Some(found) = shapes::named(name) {
        return found;
    }
    match name.trim().trim_matches('"').to_ascii_lowercase().as_str() {
        "rounded" | "event" => (Shape::Round, Variant::Plain),
        "stadium" | "pill" | "terminal" => (Shape::Stadium, Variant::Plain),
        "circle" | "circ" | "sm-circ" | "small-circle" | "start" => (Shape::Circle, Variant::Plain),
        "dbl-circ" | "double-circle" | "stop" => (Shape::Circle, Variant::DoubleCircle),
        "diamond" | "diam" | "decision" | "question" => (Shape::Diamond, Variant::Plain),
        "hex" | "hexagon" | "prepare" => (Shape::Hexagon, Variant::Plain),
        "subproc" | "subprocess" | "subroutine" | "fr-rect" | "framed-rectangle" => {
            (Shape::Rect, Variant::Subroutine)
        }
        "cyl" | "cylinder" | "database" | "db" => (Shape::Rect, Variant::Cylinder),
        "lean-r" | "lean-right" | "in-out" => (Shape::Rect, Variant::LeanRight),
        "lean-l" | "lean-left" | "out-in" => (Shape::Rect, Variant::LeanLeft),
        "trap-b" | "trapezoid-bottom" | "priority" => (Shape::Rect, Variant::Trapezoid),
        "trap-t" | "trapezoid-top" | "manual" => (Shape::Rect, Variant::TrapezoidDown),
        "flag" | "paper-tape" => (Shape::Rect, Variant::Flag),
        _ => (Shape::Rect, Variant::Plain),
    }
}

type NodeRef = (String, Option<(String, Shape, Variant)>);
/// mm-polish: a node reference with its icon or image details.
type NodeMediaRef = (String, Option<(String, Shape, Variant)>, Option<Media>);

/// A node reference with an optional shape and label: `A`, `A[Text]`,
/// `B((Round))`, `C{"Choice?"}`. `Ok(None)` when there is no id here.
#[allow(dead_code)]
fn parse_node(c: &mut Cursor<'_>) -> Result<Option<NodeRef>, String> {
    Ok(parse_node_media(c)?.map(|(id, label, _)| (id, label)))
}

/// mm-polish: `parse_node`, with an icon or image node's details
/// (`@{ icon: … }`, `@{ img: … }`).
fn parse_node_media(c: &mut Cursor<'_>) -> Result<Option<NodeMediaRef>, String> {
    c.ws();
    let r = c.rest();
    let mut len = r
        .char_indices()
        .find(|(_, ch)| !(ch.is_alphanumeric() || matches!(ch, '_' | '.' | ':' | '$' | '\'')))
        .map_or(r.len(), |(i, _)| i);
    // `:::` starts a class name, not more of the id.
    if let Some(k) = r[..len].find(":::") {
        len = k;
    }
    // `-` may be inside an id (`node-1`) but not start an edge.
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
    const OPENERS: [(&str, &str, Shape, Variant); 15] = [
        ("(((", ")))", Shape::Circle, Variant::DoubleCircle),
        ("((", "))", Shape::Circle, Variant::Plain),
        ("([", "])", Shape::Stadium, Variant::Plain),
        ("[(", ")]", Shape::Rect, Variant::Cylinder),
        ("[[", "]]", Shape::Rect, Variant::Subroutine),
        ("[/", "/]", Shape::Rect, Variant::LeanRight),
        ("[\\", "\\]", Shape::Rect, Variant::LeanLeft),
        ("[/", "\\]", Shape::Rect, Variant::Trapezoid),
        ("[\\", "/]", Shape::Rect, Variant::TrapezoidDown),
        ("{{", "}}", Shape::Hexagon, Variant::Plain),
        ("[", "]", Shape::Rect, Variant::Plain),
        ("(", ")", Shape::Round, Variant::Plain),
        ("{", "}", Shape::Diamond, Variant::Plain),
        (">", "]", Shape::Rect, Variant::Flag),
        ("@{", "}", Shape::Rect, Variant::Plain),
    ];
    for (open, close, shape, variant) in OPENERS {
        if !c.rest().starts_with(open) {
            continue;
        }
        let body_start = c.i + open.len();
        let body = &c.s[body_start..];
        // A quoted label may hold the closer.
        let search_from = if body.trim_start().starts_with('"') {
            let lead = body.len() - body.trim_start().len();
            body[lead + 1..].find('"').map_or(0, |q| lead + q + 2)
        } else {
            0
        };
        // `[/a/]` and `[/a\]` share an opener: the first closer found wins.
        let Some(end) = body[search_from..].find(close).map(|p| p + search_from) else {
            if open == "[/" || open == "[\\" {
                continue;
            }
            return Err(format!(
                "`{open}` after `{id}` is never closed with `{close}`"
            ));
        };
        if (open == "[/" || open == "[\\") && open.len() == 2 {
            // Prefer whichever matching closer comes first.
            let other = if close.starts_with('/') { "\\]" } else { "/]" };
            if body[search_from..]
                .find(other)
                .is_some_and(|p| p + search_from < end)
            {
                continue;
            }
        }
        let inner = &body[..end];
        c.i = body_start + end + close.len();
        if open == "@{" {
            let mut label = clean_label(&id);
            let (mut shape, mut variant) = (Shape::Rect, Variant::Plain);
            let mut media = Media::default();
            let (mut w, mut h) = (None, None);
            let mut has_label = false;
            let mut markdown = false;
            for (k, v) in props(inner) {
                match k.as_str() {
                    "shape" => (shape, variant) = shape_named(&v),
                    "label" => {
                        label = clean_label(&format!("\"{v}\""));
                        markdown = v.trim().starts_with('`');
                        has_label = true;
                    }
                    // mm-polish: icon and image nodes, drawn locally (an
                    // image is a placeholder; nothing is fetched).
                    "icon" => {
                        variant = Variant::Icon;
                        media.icon = Some(v.chars().take(60).collect());
                    }
                    "img" | "image" => variant = Variant::Image,
                    "form" => media.form = Some(v.trim().to_ascii_lowercase()),
                    "pos" => media.label_top = v.trim() == "t",
                    "w" => w = v.trim().parse::<f32>().ok(),
                    "h" => h = v.trim().parse::<f32>().ok(),
                    _ => {}
                }
            }
            let media = matches!(variant, Variant::Icon | Variant::Image).then(|| {
                if !has_label {
                    label = String::new();
                }
                let fit = |x: Option<f32>, d: f32| {
                    x.filter(|x| x.is_finite()).unwrap_or(d).clamp(24.0, 400.0)
                };
                media.size = if variant == Variant::Icon {
                    Vec2::splat(fit(h, 48.0).max(48.0))
                } else {
                    let hh = fit(h, 80.0);
                    Vec2::new(fit(w, hh * 1.4), hh)
                };
                media
            });
            // Markdown strings wrap by themselves (or not at all).
            let label = if markdown {
                label
            } else {
                wrap(&label, wrap_chars())
            };
            return Ok(Some((id, Some((label, shape, variant)), media)));
        }
        let label = if inner.trim().trim_start_matches('"').starts_with('`') {
            clean_label(inner)
        } else {
            wrap(&clean_label(inner), wrap_chars())
        };
        return Ok(Some((id, Some((label, shape, variant)), None)));
    }
    Ok(Some((id, None, None)))
}

/// An edge as read: its label, end marks, line kind, length and id.
struct EdgeTok {
    label: String,
    start: Option<Mark>,
    end: Option<Mark>,
    dashed: bool,
    thick: bool,
    hidden: bool,
    len: usize,
    id: Option<String>,
}

/// The mark a character ends an edge with: `>`, `o` or `x`.
fn end_mark(c: Option<char>) -> Option<Mark> {
    match c? {
        '>' => Some(Mark::Arrow),
        'o' => Some(Mark::Circle),
        'x' => Some(Mark::Cross),
        _ => None,
    }
}
/// Whether an `o` or `x` after an edge's run ends it (not a node's id).
fn closes(rest: &str) -> bool {
    let mut it = rest.chars();
    let first = it.next();
    match first {
        Some('>') => true,
        Some('o' | 'x') => it
            .next()
            .is_none_or(|c| c.is_whitespace() || c == '|' || c == ';'),
        _ => false,
    }
}

/// An edge: `-->`, `---`, `-.->`, `==>`, `--x`, `--o`, `<-->`, `x--x`,
/// `o--o`, `-- text -->`, `-->|text|`, `~~~`, longer forms (`--->`,
/// `-..->`, `===>`), optionally after an edge id (`e1@-->`).
fn parse_edge(c: &mut Cursor<'_>) -> Option<EdgeTok> {
    c.ws();
    let start = c.i;
    let mut id = None;
    // An edge id: `e1@-->`.
    if let Some(at) = c.rest().find('@') {
        let name = &c.rest()[..at];
        if !name.is_empty()
            && name
                .chars()
                .all(|ch| ch.is_alphanumeric() || ch == '_' || ch == '-')
            && c.rest()[at + 1..].starts_with(['-', '=', '.', '~', '<', 'o', 'x'])
        {
            id = Some(name.to_owned());
            c.i += at + 1;
        }
    }
    let mut start_mark = None;
    if c.eat("<") {
        start_mark = Some(Mark::Arrow);
    } else if c.rest().starts_with("x-")
        || c.rest().starts_with("o-")
        || c.rest().starts_with("x=")
        || c.rest().starts_with("o=")
        || c.rest().starts_with("x.")
        || c.rest().starts_with("o.")
    {
        start_mark = end_mark(c.rest().chars().next());
        c.i += 1;
    }
    let r = c.rest();
    let run = r
        .chars()
        .take_while(|ch| matches!(ch, '-' | '=' | '.' | '~'))
        .count();
    if run < 2 && !(run == 1 && start_mark.is_some()) {
        c.i = start;
        return None;
    }
    let mut body = r[..run].to_owned();
    c.i += run;
    let mut label = String::new();
    let mut end = None;
    if closes(c.rest()) {
        end = end_mark(c.rest().chars().next());
        c.i += 1;
    }
    // Length: extra characters span more ranks.
    let length = |run: &str, head: bool| -> usize {
        let dots = run.chars().filter(|&ch| ch == '.').count();
        if dots > 0 {
            dots
        } else if head {
            run.chars().count().saturating_sub(1)
        } else {
            run.chars().count().saturating_sub(2)
        }
        .clamp(1, 8)
    };
    let mut len = length(&body, end.is_some());
    // `-- text -->`: the opener alone, text, then the rest of the edge.
    if end.is_none()
        && matches!(body.as_str(), "--" | "==" | "-.")
        && !c.rest().starts_with(['-', '=', '.'])
    {
        let rest = c.rest();
        let closers = [
            "-->", "---", "==>", "===", ".->", "-.-", "--x", "--o", "==x", "==o", ".-x", ".-o",
        ];
        let found = closers
            .iter()
            .filter_map(|p| rest.find(p).map(|i| (i, *p)))
            .min_by_key(|(i, _)| *i);
        if let Some((at, _)) = found {
            label = wrap(&clean_label(&rest[..at]), 24);
            c.i += at;
            let r = c.rest();
            let run2 = r
                .chars()
                .take_while(|ch| matches!(ch, '-' | '=' | '.'))
                .count();
            let second = r[..run2].to_owned();
            body.push_str(&second);
            c.i += run2;
            if closes(c.rest()) || c.rest().starts_with(['o', 'x']) {
                end = end_mark(c.rest().chars().next());
                c.i += 1;
            }
            // `-. text .->` keeps its one dot; `-- text --->` adds ranks.
            len = if body.contains('.') {
                second.chars().filter(|&ch| ch == '.').count().max(1)
            } else {
                length(&second, end.is_some())
            }
            .clamp(1, 8);
        }
    }
    c.ws();
    if c.eat("|") {
        let r = c.rest();
        let close = r.find('|')?;
        label = wrap(&clean_label(&r[..close]), 24);
        c.i += close + 1;
    }
    Some(EdgeTok {
        label,
        start: start_mark,
        end,
        dashed: body.contains('.'),
        thick: body.contains('='),
        hidden: body.contains('~'),
        len,
        id,
    })
}

fn parse_flow(lines: &[(usize, &str)], dir: Dir) -> Result<Flow, ParseError> {
    let mut p = FlowParser {
        flow: Flow {
            dir,
            nodes: Vec::new(),
            edges: Vec::new(),
            groups: Vec::new(),
            curve: Curve::Smooth,
        },
        ids: HashMap::new(),
        stack: Vec::new(),
        declared: Vec::new(),
        class_defs: HashMap::new(),
        styles: Vec::new(),
        class_of: Vec::new(),
        class_outlines: HashMap::new(),
        style_outlines: Vec::new(),
        edge_ids: HashMap::new(),
        link_styles: Vec::new(),
        edge_props: Vec::new(),
        collapsed: Vec::new(),
    };
    for &(no, line) in lines {
        for statement in statements(line) {
            let st = statement.trim();
            if st.is_empty() || st.starts_with("%%") {
                continue;
            }
            let word = st.split_whitespace().next().unwrap_or("");
            let after = st[word.len()..].trim();
            match word {
                "subgraph" => {
                    // mm-polish: `subgraph id:::class`.
                    let (after, classes) = match after.rsplit_once(":::") {
                        Some((a, c)) if !c.contains([']', '"']) => (
                            a.trim(),
                            c.split(',')
                                .map(|x| x.trim().to_owned())
                                .filter(|x| !x.is_empty())
                                .take(8)
                                .collect(),
                        ),
                        _ => (after, Vec::new()),
                    };
                    let (id, title) = subgraph_title(after);
                    let folded = after
                        .split_once("@{")
                        .is_some_and(|(_, v)| v.contains("collapsed"));
                    if p.flow.groups.len() < MAX_GROUPS && p.stack.len() < MAX_DEPTH {
                        // Folded only if the group is really made (not one
                        // past the limits, whose index a sibling would take).
                        if folded {
                            p.collapsed.push(p.flow.groups.len());
                        }
                        p.flow.groups.push(Group {
                            title,
                            parent: p.stack.iter().rev().copied().find(|&g| g != usize::MAX),
                            id,
                            dir: None,
                            colors: Colors::default(),
                            classes,
                        });
                        p.stack.push(p.flow.groups.len() - 1);
                    } else {
                        // Too many: its nodes join the enclosing group.
                        p.stack.push(usize::MAX);
                    }
                    continue;
                }
                "end" => {
                    p.stack.pop();
                    continue;
                }
                "direction" => {
                    if let Some(&g) = p.stack.last().filter(|&&g| g != usize::MAX) {
                        p.flow.groups[g].dir = match after {
                            "LR" => Some(Dir::Right),
                            "RL" => Some(Dir::Left),
                            "BT" => Some(Dir::Up),
                            "TB" | "TD" => Some(Dir::Down),
                            _ => None,
                        };
                    }
                    continue;
                }
                "classDef" => {
                    let (names, style) =
                        after.split_once(char::is_whitespace).unwrap_or((after, ""));
                    let colors = parse_colors(style);
                    let outline = parse_outline(style);
                    for name in names.split(',') {
                        if p.class_defs.len() < 256 {
                            p.class_defs.insert(name.trim().to_owned(), colors);
                            p.class_outlines.insert(name.trim().to_owned(), outline);
                        }
                    }
                    continue;
                }
                "class" => {
                    if let Some((ids, names)) = after.rsplit_once(char::is_whitespace) {
                        // Stop once full: a long statement is not read
                        // id by name to the end.
                        'ids: for id in ids.split(',') {
                            for name in names.split(',') {
                                if p.class_of.len() >= 4 * MAX_NODES {
                                    break 'ids;
                                }
                                p.class_of
                                    .push((id.trim().to_owned(), name.trim().to_owned()));
                            }
                        }
                    }
                    continue;
                }
                "style" => {
                    if let Some((ids, style)) = after.split_once(char::is_whitespace) {
                        for id in ids.split(',') {
                            if p.styles.len() < 4 * MAX_NODES {
                                p.styles.push((id.trim().to_owned(), parse_colors(style)));
                                p.style_outlines
                                    .push((id.trim().to_owned(), parse_outline(style)));
                            }
                        }
                    }
                    continue;
                }
                // mm-polish: `linkStyle 0,2 stroke:#f00` and `linkStyle
                // default …`, applied once every edge is read.
                "linkStyle" => {
                    if let Some((which, style)) = after.split_once(char::is_whitespace) {
                        for w in which.split(',') {
                            let w = w.trim();
                            let index = if w == "default" {
                                None
                            } else if let Ok(i) = w.parse::<usize>() {
                                Some(i)
                            } else {
                                continue;
                            };
                            if p.link_styles.len() < 4 * MAX_EDGES {
                                p.link_styles.push((index, style.trim().to_owned()));
                            }
                        }
                    }
                    continue;
                }
                // Links and callbacks are never followed; accessibility text
                // is not drawn.
                "click" | "accTitle" | "accDescr" | "title" => continue,
                _ => {}
            }
            statement_chain(&mut p, st).map_err(|message| ParseError { line: no, message })?;
        }
    }
    let mut collapsed = std::mem::take(&mut p.collapsed);
    // fin2: subgraphs this view has opened stay open, and say so.
    let opened = OPENED.with(|o| o.borrow().clone());
    collapsed.retain(|&g| {
        let group = &mut p.flow.groups[g];
        if opened.iter().any(|o| *o == group.id) {
            group.classes.push("fold-open".into());
            false
        } else {
            true
        }
    });
    let flow = finish_flow(p);
    Ok(if collapsed.is_empty() {
        flow
    } else {
        collapse(flow, &collapsed)
    })
}

/// fin-polish: subgraphs drawn folded: each outermost collapsed subgraph
/// becomes one card (its title and how many nodes it holds), edges to and
/// from anything inside it end on the card, and edges inside it go.
fn collapse(mut f: Flow, collapsed: &[usize]) -> Flow {
    let ng = f.groups.len();
    // The outermost collapsed group around each group, if any.
    let folded_in = |g: usize| -> Option<usize> {
        let mut out = None;
        let (mut k, mut guard) = (Some(g), 0);
        while let Some(c) = k {
            if collapsed.contains(&c) {
                out = Some(c);
            }
            k = f.groups.get(c).and_then(|x| x.parent);
            guard += 1;
            if guard > MAX_DEPTH + 1 {
                break;
            }
        }
        out
    };
    let fold: Vec<Option<usize>> = (0..ng).map(folded_in).collect();
    // Groups that stay: not inside a folded one.
    let mut new_group = vec![usize::MAX; ng];
    let mut groups = Vec::new();
    for (g, gr) in f.groups.iter().enumerate() {
        if fold[g].is_none() {
            new_group[g] = groups.len();
            groups.push(gr.clone());
        }
    }
    for gr in &mut groups {
        gr.parent = gr.parent.map(|p| new_group[p]).filter(|&p| p != usize::MAX);
    }
    // Cards, one per outermost folded group.
    let mut card_of: HashMap<usize, usize> = HashMap::new();
    let mut nodes: Vec<Node> = Vec::new();
    let mut new_node = vec![usize::MAX; f.nodes.len()];
    for (v, n) in f.nodes.iter().enumerate() {
        if n.group.and_then(|g| fold[g]).is_none() {
            new_node[v] = nodes.len();
            let mut n = n.clone();
            n.group = n.group.map(|g| new_group[g]).filter(|&g| g != usize::MAX);
            nodes.push(n);
        }
    }
    let mut outer: Vec<usize> = fold.iter().flatten().copied().collect();
    outer.sort_unstable();
    outer.dedup();
    for g in outer {
        if nodes.len() >= MAX_NODES {
            break;
        }
        let inside = f
            .nodes
            .iter()
            .filter(|n| n.group.and_then(|k| fold[k]) == Some(g))
            .count();
        let gr = &f.groups[g];
        let title = if gr.title.trim().is_empty() {
            gr.id.clone()
        } else {
            gr.title.clone()
        };
        let count = if inside == 1 {
            "1 node".to_owned()
        } else {
            format!("{inside} nodes")
        };
        card_of.insert(g, nodes.len());
        nodes.push(Node {
            id: gr.id.clone(),
            label: format!("{}{title}{}\n{count}", label::BOLD, label::BOLD),
            shape: Shape::Round,
            group: gr.parent.map(|p| new_group[p]).filter(|&p| p != usize::MAX),
            variant: Variant::Stacked,
            colors: gr.colors,
            classes: {
                let mut c = gr.classes.clone();
                c.push("fold-card".into());
                c
            },
            link: false,
            outline: Outline::default(),
            media: None,
        });
    }
    let end = |idx: usize, is_group: bool| -> (usize, bool) {
        if is_group {
            match fold.get(idx).copied().flatten() {
                Some(g) => (card_of.get(&g).copied().unwrap_or(usize::MAX), false),
                None => (new_group.get(idx).copied().unwrap_or(usize::MAX), true),
            }
        } else {
            match f.nodes.get(idx).and_then(|n| n.group).and_then(|g| fold[g]) {
                Some(g) => (card_of.get(&g).copied().unwrap_or(usize::MAX), false),
                None => (new_node.get(idx).copied().unwrap_or(usize::MAX), false),
            }
        }
    };
    let mut edges = Vec::new();
    for e in f.edges.drain(..) {
        let (a, ag) = end(e.from, e.from_group);
        let (b, bg) = end(e.to, e.to_group);
        if a == usize::MAX || b == usize::MAX || (a == b && ag == bg) {
            continue;
        }
        let mut e = e;
        e.from = a;
        e.from_group = ag;
        e.to = b;
        e.to_group = bg;
        edges.push(e);
    }
    f.nodes = nodes;
    f.groups = groups;
    f.edges = edges;
    f
}

/// `subgraph id [Title]`, `subgraph id["Title"]`, `subgraph "Title"`,
/// `subgraph Title words`: the id and the title.
fn subgraph_title(rest: &str) -> (String, String) {
    let rest = rest.trim();
    // mm-polish: `subgraph id@{ view: collapsed }`: its settings are read
    // past (a collapsed view is drawn open).
    // fin-polish: the settings may come before a title (`g@{ … } [Title]`).
    let owned;
    let rest = match rest.split_once("@{") {
        Some((id, more)) => match more.find('}') {
            Some(end) => {
                owned = format!("{} {}", id.trim(), more[end + 1..].trim());
                owned.trim()
            }
            None => id.trim(),
        },
        _ => rest,
    };
    if rest.starts_with('"') {
        let t = clean_label(rest);
        return (t.clone(), t);
    }
    if let Some(i) = rest.find('[') {
        let id = rest[..i].trim().to_owned();
        let title = clean_label(rest[i + 1..].trim_end().trim_end_matches(']'));
        let id = if id.is_empty() { title.clone() } else { id };
        return (id, title);
    }
    (rest.to_owned(), clean_label(rest))
}

fn statement_chain(p: &mut FlowParser, st: &str) -> Result<(), String> {
    // mm-polish: `e1@{ animate: true, curve: linear }` sets an edge's
    // properties (an id that names an edge, not a node).
    if let Some((name, body)) = st.split_once("@{") {
        let name = name.trim();
        // fin-polish: `g@{ view: collapsed }` folds a subgraph.
        if let Some(g) = p.flow.groups.iter().position(|g| g.id == name) {
            if body.contains("collapsed") && !p.collapsed.contains(&g) {
                p.collapsed.push(g);
            }
            return Ok(());
        }
        if let Some(&e) = p.edge_ids.get(name) {
            let body = body.trim_end().trim_end_matches('}');
            if p.edge_props.len() < MAX_EDGES {
                p.edge_props.push((e, props(body)));
            }
            return Ok(());
        }
    }
    let mut c = Cursor { s: st, i: 0 };
    fn group(c: &mut Cursor<'_>, p: &mut FlowParser) -> Result<Option<Vec<usize>>, String> {
        let mut out = Vec::new();
        loop {
            let Some((id, label, media)) = parse_node_media(c)? else {
                return Ok(if out.is_empty() { None } else { Some(out) });
            };
            let Some(i) = p.node(&id, label) else {
                return Ok(None);
            };
            if media.is_some() {
                p.flow.nodes[i].media = media;
            }
            // `A:::className`.
            if c.eat(":::") {
                let r = c.rest();
                // A `-` inside a name (`internal-link`) is part of it; one
                // that starts an arrow is not.
                let b = r.as_bytes();
                let n = r
                    .char_indices()
                    .find(|&(i, ch)| {
                        ch.is_whitespace()
                            || ch == '&'
                            || ch == '='
                            || ch == '.'
                            || ch == ';'
                            || (ch == '-'
                                && !b.get(i + 1).is_some_and(|x| x.is_ascii_alphanumeric()))
                    })
                    .map_or(r.len(), |(i, _)| i);
                let name = r[..n].to_owned();
                c.i += n;
                if p.flow.nodes[i].classes.len() < 8 {
                    p.flow.nodes[i].classes.push(name);
                }
            }
            out.push(i);
            c.ws();
            if !c.eat("&") || out.len() >= 32 {
                break;
            }
        }
        Ok(Some(out))
    }
    let Some(mut previous) = group(&mut c, p)? else {
        if c.rest().trim_start().starts_with(['-', '=', '.', '<', '~']) {
            return Err("an arrow needs a node before it".into());
        }
        if p.flow.nodes.len() >= MAX_NODES {
            return Ok(());
        }
        return Err(format!(
            "`{}` is not a node, an edge or a statement",
            quote(st)
        ));
    };
    while !c.done() {
        let Some(tok) = parse_edge(&mut c) else {
            return Err(format!("`{}` is not an arrow", quote(c.rest())));
        };
        let Some(next) = group(&mut c, p)? else {
            if p.flow.nodes.len() >= MAX_NODES {
                return Ok(());
            }
            return Err("the arrow has no node after it".into());
        };
        for &a in &previous {
            for &b in &next {
                if p.flow.edges.len() >= MAX_EDGES {
                    return Ok(());
                }
                if let Some(id) = &tok.id {
                    p.edge_ids.entry(id.clone()).or_insert(p.flow.edges.len());
                }
                p.flow.edges.push(Edge {
                    from: a,
                    to: b,
                    label: tok.label.clone(),
                    arrow: tok.end.is_some() || tok.start.is_some(),
                    both: tok.start.is_some(),
                    dashed: tok.dashed,
                    thick: tok.thick,
                    hidden: tok.hidden,
                    from_group: false,
                    to_group: false,
                    id: tok.id.clone(),
                    start: tok.start.unwrap_or_default(),
                    end: tok.end.unwrap_or_default(),
                    len: tok.len,
                    look: EdgeLook::default(),
                });
            }
        }
        previous = next;
    }
    Ok(())
}

/// Styles applied, and bare ids that name a subgraph made edges to it.
fn finish_flow(mut p: FlowParser) -> Flow {
    // fin-polish: `themeCSS` classes stand in for missing `classDef`s.
    for (name, style) in css_classes() {
        if !p.class_defs.contains_key(&name) && p.class_defs.len() < 256 {
            p.class_defs.insert(name.clone(), parse_colors(&style));
            p.class_outlines.insert(name, parse_outline(&style));
        }
    }
    let default = p.class_defs.get("default").copied().unwrap_or_default();
    let mut others = Vec::new();
    for (id, name) in std::mem::take(&mut p.class_of) {
        if let Some(&i) = p.ids.get(&id) {
            if p.flow.nodes[i].classes.len() < 8 {
                p.flow.nodes[i].classes.push(name.clone());
            }
        }
        others.push((id, name));
    }
    p.class_of = others;
    let default_outline = p.class_outlines.get("default").copied().unwrap_or_default();
    for node in &mut p.flow.nodes {
        let mut colors = default;
        let mut outline = default_outline;
        for class in &node.classes {
            if let Some(c) = p.class_defs.get(class) {
                colors = colors.over(*c);
            }
            if let Some(o) = p.class_outlines.get(class) {
                outline = outline.over(*o);
            }
            // mm-polish: internal links.
            if class == "internal-link" {
                node.link = true;
            }
        }
        node.colors = colors;
        node.outline = outline;
    }
    // mm-polish: classes on subgraphs and on edges (by their ids).
    for (id, name) in std::mem::take(&mut p.class_of) {
        if let Some(g) = p.flow.groups.iter_mut().find(|g| g.id == id) {
            if g.classes.len() < 8 {
                g.classes.push(name);
            }
        } else if let Some(&e) = p.edge_ids.get(&id) {
            if let Some(c) = p.class_defs.get(&name) {
                let look = &mut p.flow.edges[e].look;
                look.color = c.stroke.or(look.color);
                look.text = c.color.or(look.text);
            }
            if let Some(o) = p.class_outlines.get(&name) {
                let look = &mut p.flow.edges[e].look;
                look.outline = look.outline.over(*o);
            }
        }
    }
    for g in &mut p.flow.groups {
        for class in &g.classes {
            if let Some(c) = p.class_defs.get(class) {
                g.colors = g.colors.over(*c);
            }
        }
    }
    for (id, colors) in std::mem::take(&mut p.styles) {
        if let Some(&i) = p.ids.get(&id) {
            p.flow.nodes[i].colors = p.flow.nodes[i].colors.over(colors);
        } else if let Some(g) = p.flow.groups.iter_mut().find(|g| g.id == id) {
            g.colors = g.colors.over(colors);
        }
    }
    for (id, outline) in std::mem::take(&mut p.style_outlines) {
        if let Some(&i) = p.ids.get(&id) {
            p.flow.nodes[i].outline = p.flow.nodes[i].outline.over(outline);
        }
    }
    // mm-polish: `linkStyle` (`default` first, then by index, in order).
    let looks: Vec<(Option<usize>, String)> = std::mem::take(&mut p.link_styles);
    for (index, style) in looks
        .iter()
        .filter(|(i, _)| i.is_none())
        .chain(looks.iter().filter(|(i, _)| i.is_some()))
    {
        let colors = parse_colors(style);
        let outline = parse_outline(style);
        let range = match index {
            Some(i) if *i < p.flow.edges.len() => *i..*i + 1,
            Some(_) => continue,
            None => 0..p.flow.edges.len(),
        };
        for e in range {
            let look = &mut p.flow.edges[e].look;
            look.color = colors.stroke.or(look.color);
            look.text = colors.color.or(look.text);
            look.outline = look.outline.over(outline);
        }
    }
    // mm-polish: edge properties: `animate`, `animation`, `curve`.
    for (e, list) in std::mem::take(&mut p.edge_props) {
        let look = &mut p.flow.edges[e].look;
        for (k, v) in list {
            match k.as_str() {
                "animate" => {
                    look.outline.flow = match v.trim() {
                        "true" => Some(look.outline.flow.filter(|f| *f > 0.0).unwrap_or(FLOW_SLOW)),
                        _ => Some(0.0),
                    }
                }
                "animation" => {
                    look.outline.flow = Some(if v.trim() == "fast" {
                        FLOW_FAST
                    } else {
                        FLOW_SLOW
                    })
                }
                "curve" => look.curve = Curve::named(&v),
                "step" => {
                    look.step = v
                        .trim()
                        .parse::<u16>()
                        .ok()
                        .filter(|k| (1..=500).contains(k));
                    if look.step.is_some() && look.outline.flow.is_none() {
                        look.outline.flow = Some(FLOW_SLOW);
                    }
                }
                _ => {}
            }
        }
    }
    let group_ids: HashMap<String, usize> = p
        .flow
        .groups
        .iter()
        .enumerate()
        .map(|(i, g)| (g.id.clone(), i))
        .collect();
    let to_group: Vec<Option<usize>> = p
        .flow
        .nodes
        .iter()
        .enumerate()
        .map(|(i, n)| {
            (!p.declared[i])
                .then(|| group_ids.get(&n.id).copied())
                .flatten()
        })
        .collect();
    if to_group.iter().all(Option::is_none) {
        return p.flow;
    }
    let mut new_index = vec![usize::MAX; p.flow.nodes.len()];
    let mut kept = Vec::new();
    for (i, node) in p.flow.nodes.drain(..).enumerate() {
        if to_group[i].is_none() {
            new_index[i] = kept.len();
            kept.push(node);
        }
    }
    p.flow.nodes = kept;
    for e in &mut p.flow.edges {
        if let Some(g) = to_group[e.from] {
            e.from = g;
            e.from_group = true;
        } else {
            e.from = new_index[e.from];
        }
        if let Some(g) = to_group[e.to] {
            e.to = g;
            e.to_group = true;
        } else {
            e.to = new_index[e.to];
        }
    }
    p.flow
}

// ---------------------------------------------------------------- layout

/// Where everything goes, in diagram points (origin at the top left).
///
/// Draw order (every renderer): `shapes` marked `back`, then `boxes`, then
/// `lines` (with their arrow heads), then the other `shapes`, then `texts`.
#[derive(Clone, Debug, Default)]
pub(super) struct Placed {
    pub size: Vec2,
    pub boxes: Vec<PlacedBox>,
    pub lines: Vec<PlacedLine>,
    pub texts: Vec<PlacedText>,
    /// Mermaid slice: marks beyond boxes and lines, each with its colours.
    pub shapes: Vec<PlacedShape>,
    /// mm-polish: lines' looks beyond their flags, by index in `lines`.
    pub line_styles: Vec<(usize, LineStyle)>,
    /// mm-polish: the diagram's theme (`None`: Note Lab's own colours).
    pub theme: Option<paint::Theme>,
    /// mm-polish: `look: handDrawn`.
    pub sketch: bool,
    /// mm-polish: texts turned about their centres (radians, clockwise),
    /// by index in `texts` (git commit labels).
    pub text_angles: Vec<(usize, f32)>,
    /// fin-polish: `look: neo` (soft shadows, rounder corners) and the
    /// `fontFamily` the labels are set in (sanitised names, first found).
    pub neo: bool,
    pub font: Option<String>,
    /// fin-polish: shapes with a dash pattern of their own and boxes with a
    /// stroke width of their own, by index.
    pub shape_dashes: Vec<(usize, (f32, f32))>,
    pub box_widths: Vec<(usize, f32)>,
    /// fin2: folded subgraph toggles (never exported).
    pub folds: Vec<PlacedFold>,
    /// fin2: labels in a family of their own (text index, font list).
    pub text_fonts: Vec<(usize, String)>,
    /// mm-polish: areas that open a note when clicked (the
    /// `internal-link` class). Never exported.
    pub links: Vec<PlacedLink>,
}
/// fin2: a folded subgraph's card (`open` false) or an opened one's title
/// band (`open` true): a button that toggles it in this view.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct PlacedFold {
    pub rect: Rect,
    pub id: String,
    pub open: bool,
    pub name: String,
}
/// mm-polish: a clickable area and the note it names.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct PlacedLink {
    pub rect: Rect,
    pub target: String,
}
impl Placed {
    /// mm-polish: give the line at `index` a look of its own.
    pub(super) fn style_line(&mut self, index: usize, style: LineStyle) {
        if style != LineStyle::default() {
            self.line_styles.push((index, style));
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum BoxKind {
    Node(Shape),
    Group,
    Participant,
    Note,
}
#[derive(Clone, Debug)]
pub(super) struct PlacedBox {
    pub rect: Rect,
    pub kind: BoxKind,
    /// Mermaid slice: colours other than the kind's own (`None` keeps them).
    pub paint: Option<Paint>,
}
#[derive(Clone, Debug)]
pub(super) struct PlacedLine {
    pub points: Vec<Pos2>,
    pub arrow_end: bool,
    pub arrow_start: bool,
    pub dashed: bool,
    pub thick: bool,
    /// A lifeline: thin and quiet.
    pub quiet: bool,
    /// Mermaid slice: a colour other than the line colour.
    pub color: Option<Tone>,
}
#[derive(Clone, Debug)]
pub(super) struct PlacedText {
    pub text: String,
    /// The centre of the text's box (also for left- or right-aligned text).
    pub center: Pos2,
    /// Drawn on a small ground (edge labels).
    pub ground: bool,
    pub strong: bool,
    /// Mermaid slice: size as a multiple of `FONT`, colour (the kind's own
    /// when `None`), italics, and how lines of several align.
    pub size: f32,
    pub color: Option<Tone>,
    pub italic: bool,
    pub align: Align,
}
impl PlacedBox {
    pub(super) fn new(rect: Rect, kind: BoxKind) -> Self {
        Self {
            rect,
            kind,
            paint: None,
        }
    }
    pub(super) fn paint(mut self, paint: Paint) -> Self {
        self.paint = Some(paint);
        self
    }
}
impl PlacedLine {
    pub(super) fn new(points: Vec<Pos2>) -> Self {
        Self {
            points,
            arrow_end: false,
            arrow_start: false,
            dashed: false,
            thick: false,
            quiet: false,
            color: None,
        }
    }
    pub(super) fn arrow(mut self) -> Self {
        self.arrow_end = true;
        self
    }
    pub(super) fn dashed(mut self) -> Self {
        self.dashed = true;
        self
    }
    pub(super) fn thick(mut self) -> Self {
        self.thick = true;
        self
    }
    pub(super) fn quiet(mut self) -> Self {
        self.quiet = true;
        self
    }
    pub(super) fn color(mut self, tone: Tone) -> Self {
        self.color = Some(tone);
        self
    }
}
impl PlacedText {
    pub(super) fn new(text: impl Into<String>, center: Pos2) -> Self {
        Self {
            text: text.into(),
            center,
            ground: false,
            strong: false,
            size: 1.0,
            color: None,
            italic: false,
            align: Align::Center,
        }
    }
    pub(super) fn strong(mut self) -> Self {
        self.strong = true;
        self
    }
    pub(super) fn ground(mut self) -> Self {
        self.ground = true;
        self
    }
    pub(super) fn size(mut self, size: f32) -> Self {
        self.size = size;
        self
    }
    pub(super) fn color(mut self, tone: Tone) -> Self {
        self.color = Some(tone);
        self
    }
    pub(super) fn italic(mut self) -> Self {
        self.italic = true;
        self
    }
    pub(super) fn align(mut self, align: Align) -> Self {
        self.align = align;
        self
    }
}

/// An estimate of a label's size at `FONT`, for exported pages and tests.
pub(super) fn estimate(text: &str) -> Vec2 {
    if label::has_marks(text) {
        return label::measure_with(text, 1.0, FONT * 1.3, &|run, bold| {
            estimate(run).x * if bold { 1.05 } else { 1.0 }
        });
    }
    let lines = text.lines().count().max(1);
    let widest = text
        .lines()
        .map(|l| {
            l.chars()
                .map(|c| if c.is_ascii() { 0.58 } else { 1.0 })
                .sum::<f32>()
        })
        .fold(0.0, f32::max);
    Vec2::new(widest * FONT, lines as f32 * FONT * 1.3)
}

fn node_size(shape: Shape, variant: Variant, text: Vec2) -> Vec2 {
    // mm-polish: the newer shapes know their own sizes.
    if let Some(s) = shapes::size(variant, text, Dir::Down) {
        return s;
    }
    let (w, h) = (text.x.max(8.0), text.y.max(FONT));
    let base = match shape {
        Shape::Circle => Vec2::splat(w.max(h) + 26.0),
        Shape::Diamond => Vec2::new(w * 1.5 + 30.0, h * 1.5 + 26.0),
        Shape::Hexagon => Vec2::new(w + 44.0, h + 20.0),
        Shape::Stadium => Vec2::new(w + 36.0, h + 18.0),
        _ => Vec2::new(w + 28.0, h + 18.0),
    };
    match variant {
        Variant::Subroutine => base + Vec2::new(16.0, 0.0),
        Variant::Cylinder => base + Vec2::new(0.0, 16.0),
        Variant::LeanRight | Variant::LeanLeft | Variant::Trapezoid | Variant::TrapezoidDown => {
            base + Vec2::new(24.0, 0.0)
        }
        Variant::Flag => base + Vec2::new(14.0, 0.0),
        Variant::DoubleCircle => base + Vec2::splat(10.0),
        _ => base,
    }
}

/// An author's colours as a box paint, and the text colour on it.
pub(super) fn author_paint(colors: Colors) -> (Option<Paint>, Option<Tone>) {
    if colors.is_empty() {
        return (None, None);
    }
    let fill = colors.fill.map(|[r, g, b]| Tone::Rgb(r, g, b, 255));
    let paint = Paint {
        fill: Some(fill.unwrap_or(Tone::Node)),
        stroke: Some(
            colors
                .stroke
                .map(|[r, g, b]| Tone::Rgb(r, g, b, 255))
                .unwrap_or(Tone::Accent),
        ),
    };
    let text = colors
        .color
        .map(|[r, g, b]| Tone::Rgb(r, g, b, 255))
        .or_else(|| colors.fill.map(paint::readable_on));
    (Some(paint), text)
}

/// The outline drawn for a flowchart variant over its box, if it has one
/// (mm-polish: every shape of the catalogue, through `shapes::draw`).
#[allow(dead_code)]
fn variant_shapes(rect: Rect, variant: Variant, paint: Option<Paint>, out: &mut Vec<PlacedShape>) {
    let fill = paint.and_then(|p| p.fill).unwrap_or(Tone::Node);
    let stroke = paint.and_then(|p| p.stroke).unwrap_or(Tone::Accent);
    let _ = shapes::draw(rect, variant, fill, stroke, 1.2, false, out);
}

/// A node's own outline as a shape (for outlines with a width or dashes of
/// their own).
fn box_outline(rect: Rect, shape: Shape) -> ShapeKind {
    match shape {
        Shape::Rect => ShapeKind::Rect { rect, radius: 3.0 },
        Shape::Round => ShapeKind::Rect { rect, radius: 8.0 },
        Shape::Stadium => ShapeKind::Rect {
            rect,
            radius: rect.height() / 2.0,
        },
        Shape::Circle => ShapeKind::Ellipse {
            center: rect.center(),
            radius: Vec2::splat(rect.width().min(rect.height()) / 2.0),
        },
        Shape::Diamond | Shape::Hexagon => ShapeKind::Polygon(paint::shape_points(rect, shape)),
    }
}

/// mm-polish: an icon or image node's box for its label.
fn media_size(m: &Media, label: Vec2) -> Vec2 {
    let has = label.x > 0.5;
    Vec2::new(
        m.size.x.max(if has { label.x + 8.0 } else { 0.0 }),
        m.size.y + if has { label.y + 8.0 } else { 0.0 },
    )
}

/// mm-polish: draw an icon or image node; returns where its label goes.
fn media_shapes(
    rect: Rect,
    m: &Media,
    label: Vec2,
    paint: Option<Paint>,
    out: &mut Vec<PlacedShape>,
) -> Pos2 {
    let has = label.x > 0.5;
    let fig_h = m.size.y;
    let (fig_top, label_y) = if !has {
        (rect.top(), rect.center().y)
    } else if m.label_top {
        (rect.top() + label.y + 8.0, rect.top() + label.y / 2.0 + 2.0)
    } else {
        (rect.top(), rect.top() + fig_h + 4.0 + label.y / 2.0)
    };
    let fig = Rect::from_min_size(
        pos2(rect.center().x - m.size.x / 2.0, fig_top),
        Vec2::new(m.size.x, fig_h),
    );
    let fill = paint.and_then(|p| p.fill).unwrap_or(Tone::Node);
    let stroke = paint.and_then(|p| p.stroke).unwrap_or(Tone::Accent);
    match &m.icon {
        Some(name) => {
            let ground = match m.form.as_deref() {
                Some("square") => Some(ShapeKind::Rect {
                    rect: fig,
                    radius: 2.0,
                }),
                Some("rounded") => Some(ShapeKind::Rect {
                    rect: fig,
                    radius: fig.width().min(fig.height()) * 0.22,
                }),
                Some("circle") => Some(ShapeKind::Ellipse {
                    center: fig.center(),
                    radius: Vec2::splat(fig.width().min(fig.height()) / 2.0),
                }),
                _ => None,
            };
            if let Some(g) = ground {
                out.push(PlacedShape::new(g).fill(fill).stroke(stroke, 1.2));
            }
            let glyph = Rect::from_center_size(fig.center(), fig.size() * 0.62);
            for part in icons::glyph(name, glyph) {
                let sh = PlacedShape::new(part.kind);
                out.push(if part.fill {
                    sh.fill(stroke)
                } else {
                    sh.stroke(stroke, part.width)
                });
            }
        }
        None => {
            // An image placeholder: a frame and a picture glyph; the image
            // itself is never fetched.
            out.push(
                PlacedShape::new(ShapeKind::Rect {
                    rect: fig,
                    radius: 3.0,
                })
                .fill(Tone::Group)
                .stroke(Tone::Quiet, 1.2)
                .dashed(),
            );
            let side = fig.width().min(fig.height()) * 0.5;
            for part in icons::glyph(
                "image",
                Rect::from_center_size(fig.center(), Vec2::splat(side)),
            ) {
                let sh = PlacedShape::new(part.kind);
                out.push(if part.fill {
                    sh.fill(Tone::Muted)
                } else {
                    sh.stroke(Tone::Muted, part.width)
                });
            }
        }
    }
    pos2(rect.center().x, label_y)
}

/// Lay out a flowchart: subgraphs as blocks, layers along its direction,
/// edges routed between the layers as curves.
pub(super) fn layout_flow(flow: &Flow, measure: &dyn Fn(&str) -> Vec2) -> Placed {
    use layered::{End, Extras, GCluster, GEdge, GNode, Graph};
    let label_size = |node: &Node| {
        if node.label.trim().is_empty() || shapes::hides_label(node.variant) {
            Vec2::ZERO
        } else {
            measure(&node.label)
        }
    };
    let sizes: Vec<Vec2> = flow
        .nodes
        .iter()
        .map(|node| match &node.media {
            Some(m) => media_size(m, label_size(node)),
            None => shapes::size(node.variant, label_size(node), flow.dir)
                .unwrap_or_else(|| node_size(node.shape, node.variant, measure(&node.label))),
        })
        // fin-polish: `flowchart.padding` (15 by default) around labels.
        .map(|s: Vec2| {
            let extra = flow_space("padding", 15.0, 14.0) - 14.0;
            (s + Vec2::new(2.0 * extra, 1.2 * extra)).max(Vec2::splat(6.0))
        })
        .collect();
    let graph = Graph {
        dir: flow.dir,
        nodes: flow
            .nodes
            .iter()
            .zip(&sizes)
            .map(|(n, s)| GNode {
                size: *s,
                cluster: n.group,
                shape: shapes::border_shape(n.shape, n.variant),
                beside: None,
            })
            .collect(),
        clusters: flow
            .groups
            .iter()
            .map(|g| GCluster {
                parent: g.parent,
                // fin-polish: titles are bold; `subGraphTitleMargin`.
                title: if g.title.trim().is_empty() {
                    Vec2::ZERO
                } else {
                    measure(&label::bold(&g.title))
                        + Vec2::new(
                            0.0,
                            setting(&["flowchart.subGraphTitleMargin.top"], 0.0, 200.0)
                                .unwrap_or(0.0)
                                + setting(&["flowchart.subGraphTitleMargin.bottom"], 0.0, 200.0)
                                    .unwrap_or(0.0),
                        )
                },
                dir: g.dir,
            })
            .collect(),
        edges: flow
            .edges
            .iter()
            .map(|e| GEdge {
                from: if e.from_group {
                    End::Cluster(e.from)
                } else {
                    End::Node(e.from)
                },
                to: if e.to_group {
                    End::Cluster(e.to)
                } else {
                    End::Node(e.to)
                },
                label: (!e.label.is_empty()).then(|| measure(&e.label)),
            })
            .collect(),
        node_gap: flow_space("nodeSpacing", 50.0, 34.0),
        rank_gap: flow_space("rankSpacing", 50.0, 48.0),
    };
    // fin-polish: named curves are drawn from straight waypoints.
    let style_of = |c: Curve| match c {
        Curve::Smooth => layered::Style::Curved,
        Curve::Linear | Curve::Named(_) => layered::Style::Linear,
        Curve::Step => layered::Style::Orthogonal,
    };
    // mm-polish: edge lengths (`--->`) and each edge's own curve.
    let extras = Extras {
        minlen: flow.edges.iter().map(|e| e.len.max(1)).collect(),
        styles: flow
            .edges
            .iter()
            .map(|e| e.look.curve.map(style_of))
            .collect(),
        ..Default::default()
    };
    let laid = layered::layout_with(&graph, style_of(flow.curve), &extras);
    let mut placed = Placed::default();
    // fin-polish: step animation's settings.
    let steps = flow
        .edges
        .iter()
        .filter_map(|e| e.look.step)
        .max()
        .unwrap_or(0);
    let step_secs = setting(&["flowchart.stepDuration"], 0.1, 30.0).unwrap_or(1.0);
    let step_numbers = setting_flag(&["flowchart.stepNumbers"]).unwrap_or(false);
    // Groups: outermost first, so inner ones draw on top.
    let depth = |mut g: usize| {
        let mut d = 0;
        while let Some(p) = flow.groups.get(g).and_then(|gr| gr.parent) {
            g = p;
            d += 1;
            if d > MAX_DEPTH {
                break;
            }
        }
        d
    };
    let mut order: Vec<usize> = (0..flow.groups.len()).collect();
    order.sort_by_key(|&g| depth(g));
    for &g in &order {
        if let Some(r) = laid.clusters[g] {
            let (paint, text) = author_paint(flow.groups[g].colors);
            let mut b = PlacedBox::new(r, BoxKind::Group);
            b.paint = paint;
            placed.boxes.push(b);
            let title = &flow.groups[g].title;
            // fin2: an opened folded subgraph's title band folds it.
            if flow.groups[g].classes.iter().any(|c| c == "fold-open") {
                let band = Rect::from_min_max(
                    r.min,
                    pos2(r.right(), r.top() + measure(title).y.max(FONT) + 16.0),
                );
                placed.folds.push(PlacedFold {
                    rect: band,
                    id: flow.groups[g].id.clone(),
                    open: true,
                    name: format!(
                        "Fold {}",
                        if title.trim().is_empty() {
                            &flow.groups[g].id
                        } else {
                            title
                        }
                    ),
                });
            }
            if !title.trim().is_empty() {
                let s = measure(title);
                let lines: Vec<&[Pos2]> = laid.lines.iter().map(|l| &l[..]).collect();
                let (at, crossed) = title_spot(r, s, &lines, false);
                let mut t = PlacedText::new(title.clone(), at).strong();
                t.ground = crossed;
                t.color = text;
                placed.texts.push(t);
            }
        }
    }
    for (i, e) in flow.edges.iter().enumerate() {
        if e.hidden || laid.lines[i].len() < 2 {
            continue;
        }
        // fin-polish: the named curves, from the waypoints.
        let points = match e.look.curve.unwrap_or(flow.curve) {
            Curve::Named(k) => curves::draw(k, &laid.lines[i]),
            _ => laid.lines[i].clone(),
        };
        let mut line = PlacedLine::new(points);
        line.arrow_end = e.arrow;
        line.arrow_start = e.both;
        line.dashed = e.dashed;
        line.thick = e.thick;
        line.color = e.look.color.map(|[r, g, b]| Tone::Rgb(r, g, b, 255));
        placed.lines.push(line);
        // mm-polish: ends, widths, dashes and animation.
        let o = e.look.outline;
        let speed = o.flow.unwrap_or(0.0);
        let dash = o.dash.or((speed != 0.0).then_some((9.0, 5.0)));
        let index = placed.lines.len() - 1;
        placed.style_line(
            index,
            LineStyle {
                width: o.width,
                dash,
                flow: speed,
                start: e.start,
                end: e.end,
                step: e.look.step.unwrap_or(0),
                steps,
                period: step_secs,
            },
        );
        // fin-polish: `flowchart.stepNumbers` shows each step's number.
        if let (Some(k), true) = (e.look.step, step_numbers) {
            let pts = &placed.lines[index].points;
            let mid = pts[pts.len() / 2];
            placed.texts.push(
                PlacedText::new(k.to_string(), mid)
                    .size(0.78)
                    .strong()
                    .color(Tone::Accent)
                    .ground(),
            );
        }
        if let (false, Some(c)) = (e.label.is_empty(), laid.labels[i]) {
            let mut t = PlacedText::new(e.label.clone(), c).ground();
            t.color = e.look.text.map(|[r, g, b]| Tone::Rgb(r, g, b, 255));
            placed.texts.push(t);
        }
    }
    for (v, node) in flow.nodes.iter().enumerate() {
        let (paint, mut text) = author_paint(node.colors);
        let rect = laid.nodes[v];
        let mut b = PlacedBox::new(rect, BoxKind::Node(node.shape));
        b.paint = paint;
        let mut at = Some(rect.center());
        let o = node.outline;
        if let Some(m) = &node.media {
            b.paint = Some(Paint {
                fill: None,
                stroke: None,
            });
            at = Some(media_shapes(
                rect,
                m,
                label_size(node),
                paint,
                &mut placed.shapes,
            ));
        } else if node.variant != Variant::Plain || o.width.is_some() || o.dash.is_some() {
            // The variant's outline is drawn over a box with no colours
            // (PDF without shapes still sees the plain box).
            b.paint = Some(Paint {
                fill: None,
                stroke: None,
            });
            let fill = paint.and_then(|p| p.fill).unwrap_or(Tone::Node);
            let stroke = paint.and_then(|p| p.stroke).unwrap_or(Tone::Accent);
            let width = o.width.unwrap_or(1.2);
            let first = placed.shapes.len();
            if node.variant == Variant::Plain {
                let mut sh = PlacedShape::new(box_outline(rect, node.shape))
                    .fill(fill)
                    .stroke(stroke, width);
                sh.dashed = o.dash.is_some();
                placed.shapes.push(sh);
            } else {
                at = shapes::draw(
                    rect,
                    node.variant,
                    fill,
                    stroke,
                    width,
                    o.dash.is_some(),
                    &mut placed.shapes,
                );
            }
            // fin-polish: the written dash pattern on every stroked part.
            if let Some(d) = o.dash {
                for k in first..placed.shapes.len() {
                    if placed.shapes[k].dashed {
                        placed.shape_dashes.push((k, d));
                    }
                }
            }
        }
        placed.boxes.push(b);
        // fin2: a folded subgraph's card opens it.
        if node.classes.iter().any(|c| c == "fold-card") {
            let plain = label::plain(&node.label);
            let mut lines = plain.lines();
            let title = lines.next().unwrap_or("").trim().to_owned();
            let count = lines.next().unwrap_or("").trim().to_owned();
            placed.folds.push(PlacedFold {
                rect,
                id: node.id.clone(),
                open: false,
                name: format!("Show {count} in {title}"),
            });
        }
        // mm-polish: `internal-link` nodes open their note.
        if node.link {
            let target = label::plain(&node.label).replace('\n', " ");
            if !target.is_empty() {
                placed.links.push(PlacedLink { rect, target });
                if node.colors.color.is_none() {
                    text = Some(Tone::Accent);
                }
            }
        }
        if let Some(at) = at {
            let mut t = PlacedText::new(node.label.clone(), at);
            t.color = text;
            placed.texts.push(t);
        }
        // An icon without a drawing of its own and without a label shows
        // its name under the neutral glyph.
        if let Some(Media {
            icon: Some(name), ..
        }) = &node.media
        {
            if node.label.trim().is_empty() && !icons::known(name) {
                placed.texts.push(
                    PlacedText::new(
                        icons::base_name(name),
                        pos2(rect.center().x, rect.bottom() + 9.0),
                    )
                    .size(0.8)
                    .color(Tone::Muted),
                );
            }
        }
    }
    placed.size = laid.size;
    for t in &placed.texts {
        let s = measure(&t.text) * t.size;
        placed.size = placed
            .size
            .max(t.center.to_vec2() + s / 2.0 + Vec2::splat(6.0));
    }
    // fin-polish: `flowchart.diagramPadding` (8 by default) around it all.
    pad_drawing(&mut placed, &["flowchart.diagramPadding"]);
    placed
}

/// fin-polish: more room around a drawing for a `diagramPadding` setting
/// (Note Lab's layouts already keep about 8 points).
pub(super) fn pad_drawing(placed: &mut Placed, keys: &[&str]) {
    if let Some(p) = setting(keys, 0.0, 200.0) {
        let extra = (p - 8.0).max(0.0);
        if extra > 0.0 {
            paint::translate(placed, Vec2::splat(extra));
            placed.size += Vec2::splat(2.0 * extra);
        }
    }
}

/// Where a group's title goes in the band at its box's top: the place
/// along the band farthest from where edges cross it (`left` prefers the
/// left end, otherwise the middle, among equally good places), and whether
/// an edge still crosses it there (then it is drawn on a ground).
pub(super) fn title_spot(r: Rect, s: Vec2, lines: &[&[Pos2]], left: bool) -> (Pos2, bool) {
    let y = r.top() + 8.0 + s.y / 2.0;
    let band = Rect::from_min_max(r.min, pos2(r.right(), r.top() + s.y + 16.0));
    let mut xs: Vec<f32> = Vec::new();
    for l in lines {
        for w in l.windows(2) {
            let seg = Rect::from_two_pos(w[0], w[1]);
            if !seg.expand(1.0).intersects(band) {
                continue;
            }
            let steps = ((w[1] - w[0]).length() / 3.0).ceil().clamp(1.0, 200.0) as usize;
            for k in 0..=steps {
                let p = w[0] + (w[1] - w[0]) * (k as f32 / steps as f32);
                if band.contains(p) && xs.len() < 4000 {
                    xs.push(p.x);
                }
            }
        }
    }
    let (lo, hi) = (
        r.left() + 12.0 + s.x / 2.0,
        (r.right() - 12.0 - s.x / 2.0).max(r.left() + 12.0 + s.x / 2.0),
    );
    let preferred = if left { lo } else { r.center().x.clamp(lo, hi) };
    let clearance = |c: f32| {
        xs.iter()
            .map(|x| (x - c).abs())
            .fold(f32::INFINITY, f32::min)
    };
    let need = s.x / 2.0 + 6.0;
    if clearance(preferred) >= need {
        return (pos2(preferred, y), false);
    }
    let mut best = (preferred, clearance(preferred));
    for k in 0..=24 {
        let c = lo + (hi - lo) * k as f32 / 24.0;
        let d = clearance(c);
        if d >= need {
            // Among clear places, the one nearest the preferred one.
            if best.1 < need || (c - preferred).abs() < (best.0 - preferred).abs() {
                best = (c, d);
            }
        } else if best.1 < need && d > best.1 {
            best = (c, d);
        }
    }
    (pos2(best.0, y), best.1 < need)
}

/// fin2: every section's `titleTopMargin` (the room between a title and
/// the drawing under it).
const TITLE_TOP: &[&str] = &[
    "flowchart.titleTopMargin",
    "class.titleTopMargin",
    "state.titleTopMargin",
    "er.titleTopMargin",
    "gitGraph.titleTopMargin",
    "sequence.titleTopMargin",
    "gantt.titleTopMargin",
    "pie.titleTopMargin",
    "requirement.titleTopMargin",
    "mindmap.titleTopMargin",
    "timeline.titleTopMargin",
    "journey.titleTopMargin",
    "sankey.titleTopMargin",
    "quadrantChart.titleTopMargin",
    "xyChart.titleTopMargin",
    "c4.titleTopMargin",
    "block.titleTopMargin",
    "architecture.titleTopMargin",
    "kanban.titleTopMargin",
    "packet.titleTopMargin",
    "radar.titleTopMargin",
    "venn.titleTopMargin",
    "wardley.titleTopMargin",
    "cynefin.titleTopMargin",
    "zenuml.titleTopMargin",
    "titleTopMargin",
];

/// fin2: `titleTopMargin` for a type that places its own title: when set,
/// the room between the title and the nearest thing under it becomes that
/// (everything under it moves; what reaches across it, such as a ground,
/// stretches).
fn title_gap(p: &mut Placed, title: &str) {
    let Some(want) = setting(TITLE_TOP, 0.0, 200.0).map(|v| v * 14.0 / 25.0) else {
        return;
    };
    let plain = label::plain(title.trim());
    let Some(bottom) = p
        .texts
        .iter()
        .filter(|t| label::plain(t.text.trim()) == plain)
        .map(|t| t.center.y + FONT * t.size * 0.65)
        .min_by(f32::total_cmp)
    else {
        return;
    };
    let mut ys: Vec<f32> = Vec::new();
    ys.extend(p.boxes.iter().map(|b| b.rect.top()));
    ys.extend(p.lines.iter().flat_map(|l| l.points.iter().map(|q| q.y)));
    ys.extend(p.texts.iter().map(|t| t.center.y - FONT * t.size * 0.6));
    for sh in &p.shapes {
        let mut k = sh.kind.clone();
        ys.extend(k.points_mut().into_iter().map(|q| q.y));
    }
    let Some(next) = ys
        .into_iter()
        .filter(|y| y.is_finite() && *y > bottom + 0.5)
        .min_by(f32::total_cmp)
    else {
        return;
    };
    let dy = (want - (next - bottom)).max(-(next - bottom));
    if dy.abs() < 0.5 {
        return;
    }
    let cut = bottom + 0.25;
    let mv = |q: &mut Pos2| {
        if q.y > cut {
            q.y += dy;
        }
    };
    for b in &mut p.boxes {
        mv(&mut b.rect.min);
        mv(&mut b.rect.max);
    }
    for l in &mut p.lines {
        l.points.iter_mut().for_each(mv);
    }
    for t in &mut p.texts {
        mv(&mut t.center);
    }
    for sh in &mut p.shapes {
        sh.kind.points_mut().into_iter().for_each(mv);
    }
    for l in &mut p.links {
        mv(&mut l.rect.min);
        mv(&mut l.rect.max);
    }
    p.size.y += dy;
}

/// fin2: the title a type places itself.
fn own_title(d: &Diagram) -> Option<&str> {
    match d {
        Diagram::Gantt(g) => g.title.as_deref(),
        Diagram::Pie(p) => p.title.as_deref(),
        Diagram::Quadrant(q) => q.title.as_deref(),
        Diagram::XyChart(x) => x.title.as_deref(),
        Diagram::Journey(j) => j.title.as_deref(),
        Diagram::Timeline(t) => t.title.as_deref(),
        Diagram::Sequence(s) => s.title.as_deref(),
        Diagram::C4(c) => c.title.as_deref(),
        Diagram::Architecture(a) => a.title.as_deref(),
        Diagram::Packet(p) => p.title.as_deref(),
        Diagram::Radar(r) => r.title.as_deref(),
        Diagram::Venn(v) => v.title.as_deref(),
        Diagram::Wardley(w) => w.title.as_deref(),
        Diagram::Cynefin(c) => c.title.as_deref(),
        Diagram::ZenUml(z) => z.seq.title.as_deref(),
        _ => None,
    }
}

/// Put a title above a laid-out diagram.
pub(super) fn add_title(placed: &mut Placed, title: Option<&str>, measure: &dyn Fn(&str) -> Vec2) {
    let Some(title) = title.map(str::trim).filter(|t| !t.is_empty()) else {
        return;
    };
    // fin-polish: drawn bold, so measured bold; `titleTopMargin` (25 by
    // default) above it.
    let s = measure(&label::bold(title)) * 1.25;
    // fin2: every section's `titleTopMargin`.
    let gap = setting(TITLE_TOP, 0.0, 200.0).map_or(14.0, |v| v * 14.0 / 25.0);
    let shift = Vec2::new(0.0, s.y + gap);
    paint::translate(placed, shift);
    placed.size.y += shift.y;
    placed.size.x = placed.size.x.max(s.x + 32.0);
    placed.texts.push(
        PlacedText::new(title, pos2(placed.size.x / 2.0, 10.0 + s.y / 2.0))
            .size(1.25)
            .strong()
            .color(Tone::Ink),
    );
}

/// Parse and lay out (with `measure` for label sizes).
pub(super) fn prepare(source: &str, measure: &dyn Fn(&str) -> Vec2) -> (Diagram, Option<Placed>) {
    let diagram = parse(source);
    let src = read_source(source);
    let title = src.title.clone();
    // fin-polish: layouts read their settings (spacing, theme variables)
    // while they run.
    let saved = READING.with(|c| c.replace(src.config.clone()));
    let placed = prepare_with(source, &diagram, &src, title, measure);
    READING.with(|c| *c.borrow_mut() = saved);
    (diagram, placed)
}

fn prepare_with(
    source: &str,
    diagram: &Diagram,
    src: &Source<'_>,
    title: Option<String>,
    measure: &dyn Fn(&str) -> Vec2,
) -> Option<Placed> {
    let _ = source;
    let mut placed = match diagram {
        Diagram::Flow(f) => Some(layout_flow(f, measure)),
        Diagram::Sequence(s) => Some(layout_sequence(s, measure)),
        Diagram::Class(c) => Some(class::layout(c, measure)),
        Diagram::State(s) => Some(state::layout(s, measure)),
        Diagram::Er(e) => Some(er::layout(e, measure)),
        Diagram::Requirement(r) => Some(er::layout_requirements(r, measure)),
        Diagram::Gantt(g) => Some(gantt::layout(g, measure)),
        Diagram::Pie(p) => Some(charts::layout_pie(p, measure)),
        Diagram::Quadrant(q) => Some(charts::layout_quadrant(q, measure)),
        Diagram::XyChart(x) => Some(charts::layout_xy(x, measure)),
        Diagram::Sankey(s) => Some(charts::layout_sankey(s, measure)),
        Diagram::Journey(j) => Some(story::layout_journey(j, measure)),
        Diagram::Timeline(t) => Some(story::layout_timeline(t, measure)),
        Diagram::Mindmap(m) => Some(mindmap::layout(m, measure)),
        Diagram::Git(g) => Some(git::layout(g, measure)),
        Diagram::C4(c) => Some(c4::layout(c, measure)), // mm-structure
        Diagram::Architecture(a) => Some(architecture::layout(a, measure)), // mm-structure
        Diagram::Block(b) => Some(block::layout(b, measure)), // mm-structure
        Diagram::Packet(p) => Some(packet::layout(p, measure)), // mm-structure
        Diagram::Kanban(k) => Some(kanban::layout(k, measure)), // mm-charts
        Diagram::Radar(r) => Some(radar::layout(r, measure)), // mm-charts
        Diagram::Treemap(t) => Some(treemap::layout(t, measure)), // mm-charts
        Diagram::Venn(v) => Some(venn::layout(v, measure)), // mm-charts
        Diagram::Ishikawa(f) => Some(ishikawa::layout(f, measure)), // mm-charts
        Diagram::Wardley(w) => Some(wardley::layout(w, measure)), // mm-charts
        Diagram::Cynefin(c) => Some(cynefin::layout(c, measure)), // mm-charts
        Diagram::TreeView(t) => Some(treeview::layout(t, measure)), // mm-charts
        Diagram::UseCase(u) => Some(usecase::layout(u, measure)), // mm-flows
        Diagram::Swimlane(s) => Some(lanes::layout(s, measure)), // mm-flows
        Diagram::ZenUml(z) => Some(zenuml::layout(z, measure)), // mm-flows
        Diagram::EventModel(e) => Some(eventmodel::layout(e, measure)), // mm-flows
        Diagram::Agentflow(a) => Some(agentflow::layout(a, measure)), // mm-flows
        _ => None,
    };
    if let Some(p) = &mut placed {
        let own = match &diagram {
            Diagram::Gantt(g) => g.title.is_some(),
            Diagram::Pie(p) => p.title.is_some(),
            Diagram::Quadrant(q) => q.title.is_some(),
            Diagram::XyChart(x) => x.title.is_some(),
            Diagram::Journey(j) => j.title.is_some(),
            Diagram::Timeline(t) => t.title.is_some(),
            Diagram::Sequence(s) => s.title.is_some(),
            Diagram::C4(c) => c.title.is_some(), // mm-structure
            Diagram::Architecture(a) => a.title.is_some(), // mm-structure
            Diagram::Packet(p) => p.title.is_some(), // mm-structure
            Diagram::Radar(r) => r.title.is_some(), // mm-charts
            Diagram::Venn(v) => v.title.is_some(), // mm-charts
            Diagram::Wardley(w) => w.title.is_some(), // mm-charts
            Diagram::Cynefin(c) => c.title.is_some(), // mm-charts
            Diagram::UseCase(_) | Diagram::Swimlane(_) => false, // mm-flows
            Diagram::ZenUml(z) => z.seq.title.is_some(), // mm-flows
            Diagram::EventModel(_) | Diagram::Agentflow(_) => false, // mm-flows
            _ => false,
        };
        if !own {
            add_title(p, title.as_deref(), measure);
        } else if let Some(t) = own_title(&diagram) {
            title_gap(p, t);
        }
        // mm-polish: the theme and the hand-drawn look, for every type.
        let kind = src
            .header
            .and_then(|(_, h)| h.split_whitespace().next())
            .map(|k| k.trim_end_matches(';'))
            .map(|k| k.split(':').next().unwrap_or(k))
            .unwrap_or("");
        p.theme = config::theme(&src.config, kind);
        p.sketch |= config::hand_drawn(&src.config); // mm-structure: keeps C4's LAYOUT_AS_SKETCH()
                                                     // fin-polish: `look: neo`, `fontSize` (the whole drawing scales
                                                     // with its labels) and `fontFamily`.
        p.neo = config::neo(&src.config);
        // Coordinator merge: the radar reads `fontSize` for its own title
        // (mm-charts), so it is not scaled a second time here.
        let own_font_size = matches!(diagram, Diagram::Radar(_));
        if let Some(px) = src
            .config
            .number(&["themeVariables.fontSize", "fontSize"])
            .filter(|v| v.is_finite() && *v > 0.0 && !own_font_size)
        {
            let k = (px / 16.0).clamp(0.5, 3.0);
            if (k - 1.0).abs() > 0.01 {
                paint::scale(p, k);
            }
        }
        p.font = config::font_family(&src.config);
        paint::sanitize(p);
    }
    placed
}

// ---------------------------------------------------------------- drawing

struct Prepared {
    diagram: Diagram,
    placed: Option<Placed>,
    /// fin2: `useMaxWidth` (off: natural size, scrolled sideways).
    fit: bool,
}

thread_local! {
    /// fin2: folded subgraphs opened in this view (their ids), while a
    /// diagram is read for the screen.
    static OPENED: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}
/// fin2: the folded subgraphs a view has opened, by diagram source.
fn opened_in(ctx: &egui::Context, source_hash: u64) -> Vec<String> {
    ctx.data(|d| {
        d.get_temp::<Vec<(u64, String)>>(egui::Id::new("mermaid_opened"))
            .unwrap_or_default()
    })
    .into_iter()
    .filter(|(h, _)| *h == source_hash)
    .map(|(_, id)| id)
    .collect()
}
/// fin2: open or fold a subgraph in this view.
fn toggle_opened(ctx: &egui::Context, source_hash: u64, id: &str) {
    ctx.data_mut(|d| {
        let list = d.get_temp_mut_or_default::<Vec<(u64, String)>>(egui::Id::new("mermaid_opened"));
        if let Some(k) = list.iter().position(|(h, g)| *h == source_hash && g == id) {
            list.remove(k);
        } else if list.len() < 512 {
            list.push((source_hash, id.to_owned()));
        }
    });
}
thread_local! {
    static CACHE: RefCell<HashMap<(u64, usize), Arc<Prepared>>> = RefCell::new(HashMap::new());
}
/// Mermaid slice (gaps): the cache key for a source. A Gantt chart's
/// today marker depends on the date, so its key includes the day: the
/// marker moves at midnight without the source changing.
fn cache_key(source: &str, faces_added: usize, day: impl FnOnce() -> i64) -> (u64, usize) {
    let mut hash =
        super::syntax::quick_hash(source.as_bytes()) ^ (faces_added as u64).rotate_left(48);
    if source.contains("gantt") {
        hash ^= (day() as u64).rotate_left(24);
    }
    (hash, source.len())
}

fn prepared(ctx: &egui::Context, source: &str) -> Arc<Prepared> {
    // fin-polish: a face added for a `fontFamily` changes how labels
    // measure, so the cache knows how many have been added.
    let faces_added = ctx
        .data(|d| d.get_temp::<usize>(egui::Id::new("mermaid_fonts_added")))
        .unwrap_or(0);
    // fin2: and which folded subgraphs this view has opened.
    let source_hash = super::syntax::quick_hash(source.as_bytes());
    let opened = opened_in(ctx, source_hash);
    let opened_hash = super::syntax::quick_hash(opened.join("\u{1}").as_bytes());
    // Mermaid slice (gaps): the day joins a Gantt chart's key (merged with
    // fin2's opened-subgraph state by the coordinator).
    let mut key = cache_key(source, faces_added, || {
        crate::date_format::days(crate::dates::now().0)
    });
    key.0 ^= opened_hash.rotate_left(17);
    if let Some(hit) = CACHE.with(|c| c.borrow().get(&key).cloned()) {
        return hit;
    }
    // fin-polish: labels measured in the diagram's own `fontFamily`.
    let font = config::font_family(&config::read(source));
    let faces = paint::Faces::of(ctx).with_font(ctx, font.as_deref());
    let base = faces.base.clone().unwrap_or(egui::FontFamily::Proportional);
    let plain = |text: &str| -> Vec2 {
        ctx.fonts(|f| {
            f.layout_no_wrap(
                text.to_owned(),
                egui::FontId::new(FONT, base.clone()),
                Color32::WHITE,
            )
            .size()
        })
    };
    // mm-polish: formatted labels measured run by run, in the faces that
    // draw them (italic runs too, when a static italic face exists).
    let measure = |text: &str| -> Vec2 {
        if !label::has_marks(text) {
            return plain(text);
        }
        let row = plain("Ag").y;
        let all = label::lines(text);
        let widest = all
            .iter()
            .map(|l| {
                l.iter()
                    .map(|r| {
                        if r.icon {
                            label::ICON_EM * FONT
                        } else {
                            faces.width(ctx, &r.text, FONT, r.bold, r.italic)
                        }
                    })
                    .sum::<f32>()
            })
            .fold(0.0, f32::max);
        Vec2::new(widest, row * all.len().max(1) as f32)
    };
    let before = OPENED.with(|o| o.replace(opened));
    let (diagram, placed) = prepare(source, &measure);
    OPENED.with(|o| *o.borrow_mut() = before);
    let fit = config::use_max_width(&config::read(source));
    let p = Arc::new(Prepared {
        diagram,
        placed,
        fit,
    });
    CACHE.with(|c| {
        let mut c = c.borrow_mut();
        if c.len() >= 64 {
            c.clear();
        }
        c.insert(key, p.clone());
    });
    p
}

/// The height `show` will take at `width` (Live Preview keeps that much
/// room); cards for diagrams that are not drawn are estimated.
pub(super) fn height(ctx: &egui::Context, source: &str, width: f32) -> f32 {
    let p = prepared(ctx, source);
    match &p.placed {
        Some(placed) => {
            let (scale, scroll) = view_scale(placed.size.x, width.max(60.0), p.fit);
            placed.size.y * scale + if scroll { SCROLL_BAR } else { 0.0 }
        }
        None => 48.0 + 18.0 * source.lines().count().min(400) as f32,
    }
}

/// Draw a ```mermaid block.
#[allow(dead_code)]
pub(super) fn show(ui: &mut egui::Ui, source: &str) {
    let _ = show_links(ui, source);
}

/// mm-polish: draw a ```mermaid block; a click on a node of the
/// `internal-link` class returns the note it names (hovering it previews
/// the note, as other note links do).
pub(super) fn show_links(ui: &mut egui::Ui, source: &str) -> Option<super::reader::ReadLink> {
    let p = prepared(ui.ctx(), source);
    let Some(placed) = &p.placed else {
        let note = p.diagram.problem().unwrap_or_default();
        let error_line = match &p.diagram {
            Diagram::Error { line, .. } => Some(*line),
            _ => None,
        };
        egui::Frame::NONE
            .fill(theme::nav())
            .corner_radius(6)
            .inner_margin(12)
            .show(ui, |ui| {
                ui.set_width(ui.available_width().max(1.0));
                let color = if error_line.is_some() {
                    theme::red()
                } else {
                    theme::muted()
                };
                ui.label(egui::RichText::new(note).size(12.5).color(color));
                ui.add_space(4.0);
                let mut job = egui::text::LayoutJob::default();
                let font = egui::FontId::monospace(13.0);
                for (i, line) in source.split_inclusive('\n').enumerate().take(MAX_LINES) {
                    let mark = error_line == Some(i + 1);
                    job.append(
                        line,
                        0.0,
                        egui::TextFormat {
                            font_id: font.clone(),
                            color: if mark { theme::red() } else { theme::ink() },
                            background: if mark {
                                theme::danger_fill()
                            } else {
                                Color32::TRANSPARENT
                            },
                            ..Default::default()
                        },
                    );
                }
                job.wrap.max_width = ui.available_width();
                ui.add(egui::Label::new(job).wrap());
            });
        return None;
    };
    let available = ui.available_width().max(60.0);
    let (scale, scroll) = view_scale(placed.size.x, available, p.fit);
    // fin2: too wide to read when fitted, or `useMaxWidth: false`: drawn
    // at its own scale, scrolled sideways.
    if scroll {
        let source_hash = super::syntax::quick_hash(source.as_bytes());
        // A solid bar, always shown, says there is more to the side.
        return ui
            .scope(|ui| {
                ui.spacing_mut().scroll = egui::style::ScrollStyle::solid();
                egui::ScrollArea::horizontal()
                    .id_salt(("mermaid_scroll", source_hash))
                    .auto_shrink([false, true])
                    .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysVisible)
                    .show(ui, |ui| {
                        draw_placed(ui, &p, placed, source, scale, placed.size.x * scale)
                    })
                    .inner
            })
            .inner;
    }
    draw_placed(ui, &p, placed, source, scale, available)
}

/// fin2: room under a diagram for its sideways scroll bar.
const SCROLL_BAR: f32 = 14.0;

/// fin2: the scale a diagram is drawn at in `available` points, and whether
/// it scrolls sideways: fitted to the column (never above its own size)
/// unless `useMaxWidth` is off, and never so small that labels drop below
/// about 10 points.
fn view_scale(width: f32, available: f32, fit: bool) -> (f32, bool) {
    let readable = 10.0 / FONT;
    let scale = if fit {
        (available / width.max(1.0)).min(1.0).max(readable)
    } else {
        1.0
    };
    (scale, width * scale > available + 0.5)
}

fn draw_placed(
    ui: &mut egui::Ui,
    p: &Prepared,
    placed: &Placed,
    source: &str,
    scale: f32,
    available: f32,
) -> Option<super::reader::ReadLink> {
    let size = placed.size * scale;
    let (rect, response) =
        ui.allocate_exact_size(Vec2::new(available, size.y), egui::Sense::hover());
    let summary = p.diagram.summary();
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Image, true, &summary));
    if !ui.is_rect_visible(rect) {
        return None;
    }
    let origin = rect.min + Vec2::new((available - size.x).max(0.0) / 2.0, 0.0);
    let painter = ui.painter_at(rect.expand(2.0));
    paint::draw(&painter, placed, origin, scale);
    let mut clicked = None;
    for (i, l) in placed.links.iter().enumerate() {
        let area = Rect::from_min_max(
            origin + l.rect.min.to_vec2() * scale,
            origin + l.rect.max.to_vec2() * scale,
        );
        let link = super::reader::ReadLink {
            destination: l.target.replace('%', "%25"),
            wiki: true,
        };
        let r = ui.interact(
            area,
            response.id.with(("note_link", i)),
            egui::Sense::click(),
        );
        r.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Link, true, &l.target));
        if r.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            painter.rect_stroke(
                area.expand(2.0),
                5,
                egui::Stroke::new(1.5, theme::blue()),
                egui::StrokeKind::Outside,
            );
        }
        super::preview::note_hover(&r, &link);
        if r.clicked() {
            clicked = Some(link);
        }
    }
    // fin2: folded subgraph cards open with a click; an opened one's title
    // folds it again.
    let source_hash = super::syntax::quick_hash(source.as_bytes());
    for (i, f) in placed.folds.iter().enumerate() {
        let area = Rect::from_min_max(
            origin + f.rect.min.to_vec2() * scale,
            origin + f.rect.max.to_vec2() * scale,
        );
        let r = ui.interact(area, response.id.with(("fold", i)), egui::Sense::click());
        r.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, &f.name));
        if r.hovered() || r.has_focus() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            painter.rect_stroke(
                area.expand(2.0),
                5,
                egui::Stroke::new(1.5, theme::blue()),
                egui::StrokeKind::Outside,
            );
        }
        if r.clicked() {
            toggle_opened(ui.ctx(), source_hash, &f.id);
            ui.ctx().request_repaint();
        }
    }
    clicked
}

// ---------------------------------------------------------------- note links

impl super::NoteLabApp {
    /// mm-polish: the note a diagram's `internal-link` node names (its
    /// label as a note title or file name, as a wiki link resolves), when
    /// exactly one note has that name.
    pub(super) fn note_named(&self, destination: &str) -> Option<String> {
        let target = crate::graph::decode_destination(destination)?;
        let name = target.split('#').next().unwrap_or(&target).trim();
        if name.is_empty() {
            return None;
        }
        let key = crate::graph::key(name.trim_end_matches(".md"));
        let snapshot = self.snapshot.as_ref()?;
        let mut found = snapshot.notes.iter().filter(|n| {
            let stem = std::path::Path::new(&n.path)
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or_default();
            crate::graph::key(stem) == key
                || crate::graph::key(&n.title) == key
                || crate::graph::key(n.path.trim_end_matches(".md")) == key
        });
        let first = found.next()?;
        found.next().is_none().then(|| first.id.clone())
    }
}

// ---------------------------------------------------------------- export

/// The diagram as an inline SVG for exported pages (light colours), or
/// `None` when it is not one Note Lab draws.
pub(super) fn svg(source: &str) -> Option<String> {
    // mm-polish: laid out with the exported font's own widths.
    // fin2: in the face the diagram's `fontFamily` names, when installed.
    let font = config::font_family(&config::read(source));
    let measure = |t: &str| match &font {
        Some(f) => typefaces::measure_in(f, t, &label::svg_measure),
        None => label::svg_measure(t),
    };
    let (diagram, placed) = prepare(source, &measure);
    let placed = placed?;
    Some(paint::svg(
        &placed,
        &diagram.summary(),
        &paint::Palette::light(),
    ))
}

/// What exported pages show for a diagram Note Lab does not draw: the
/// reason (with the line, for one that cannot be read).
pub(super) fn export_note(source: &str) -> String {
    parse(source)
        .problem()
        .unwrap_or_else(|| "Diagram type not supported yet.".into())
}
