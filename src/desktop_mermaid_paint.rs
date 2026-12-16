//! Drawing laid-out diagrams (mermaid slice): colour roles resolved per
//! appearance, the flat list of primitives every renderer draws (`Prim`),
//! and the egui and SVG renderers. PDF export can draw the same list:
//! rectangles, ellipses, polygons, polylines, pie wedges, ribbons and text,
//! each with resolved colours, in drawing order.
use super::{egui, theme, BoxKind, Color32, Placed, PlacedText, Shape, Vec2, FONT};
use egui::{pos2, Pos2, Rect, Stroke};
use std::f32::consts::{PI, TAU};

/// A colour role; renderers resolve it for the light or dark appearance.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Tone {
    Ink,
    Muted,
    Line,
    Quiet,
    Accent,
    Paper,
    /// Box grounds: nodes, groups and notes.
    Node,
    Group,
    Note,
    /// Categorical colours (wrapping at eight), strong enough for marks.
    Series(u8),
    /// The same colours, soft enough for ink text on them.
    Soft(u8),
    /// The same colours, see-through (Sankey ribbons).
    Faint(u8),
    /// Text on a strong series colour.
    OnSeries,
    /// Gantt states.
    Done,
    Active,
    Crit,
    CritSoft,
    /// An author's colour (red, green, blue, alpha), the same in both
    /// appearances.
    Rgb(u8, u8, u8, u8),
    /// fin-polish: between two see-through series colours (`Faint(a)` to
    /// `Faint(b)`, `t` of 255 along): a Sankey gradient's bands.
    Blend(u8, u8, u8),
    /// fin-polish: a series colour at an opacity (`pieOpacity`).
    SeriesAlpha(u8, u8),
}

/// A box's fill and stroke when they are not its kind's own; `None` draws
/// none.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Paint {
    pub fill: Option<Tone>,
    pub stroke: Option<Tone>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub(crate) enum Align {
    #[default]
    Center,
    Left,
    Right,
}

/// A mark beyond boxes and lines.
#[derive(Clone, Debug)]
pub(crate) struct PlacedShape {
    pub kind: ShapeKind,
    pub fill: Option<Tone>,
    pub stroke: Option<Tone>,
    pub width: f32,
    pub dashed: bool,
    /// Drawn before the boxes (bands, backgrounds); otherwise after lines.
    pub back: bool,
}
#[derive(Clone, Debug)]
pub(crate) enum ShapeKind {
    Rect {
        rect: Rect,
        radius: f32,
    },
    Ellipse {
        center: Pos2,
        radius: Vec2,
    },
    /// Closed; convex, or star-shaped around its centroid.
    Polygon(Vec<Pos2>),
    /// Open, stroked only.
    Polyline(Vec<Pos2>),
    /// A pie slice: angles in radians, clockwise from twelve o'clock.
    Wedge {
        center: Pos2,
        radius: f32,
        start: f32,
        end: f32,
    },
    /// A ribbon between two lines with the same number of points.
    Band {
        top: Vec<Pos2>,
        bottom: Vec<Pos2>,
    },
}
impl PlacedShape {
    pub(crate) fn new(kind: ShapeKind) -> Self {
        Self {
            kind,
            fill: None,
            stroke: None,
            width: 1.0,
            dashed: false,
            back: false,
        }
    }
    pub(crate) fn fill(mut self, tone: Tone) -> Self {
        self.fill = Some(tone);
        self
    }
    pub(crate) fn stroke(mut self, tone: Tone, width: f32) -> Self {
        self.stroke = Some(tone);
        self.width = width;
        self
    }
    pub(crate) fn dashed(mut self) -> Self {
        self.dashed = true;
        self
    }
    pub(crate) fn back(mut self) -> Self {
        self.back = true;
        self
    }
}
impl ShapeKind {
    /// A wedge's arc points (from its start angle to its end).
    fn arc(center: Pos2, radius: f32, start: f32, end: f32) -> Vec<Pos2> {
        let steps = (((end - start).abs() / 0.06).ceil() as usize).clamp(2, 200);
        (0..=steps)
            .map(|i| {
                let a = start + (end - start) * i as f32 / steps as f32;
                pos2(center.x + radius * a.sin(), center.y - radius * a.cos())
            })
            .collect()
    }
    /// The shape as a closed outline (wedges and ribbons included), for
    /// renderers that draw polygons.
    pub(crate) fn outline(&self) -> Vec<Pos2> {
        match self {
            ShapeKind::Rect { rect, radius } => {
                let r = radius
                    .min(rect.width() / 2.0)
                    .min(rect.height() / 2.0)
                    .max(0.0);
                if r < 0.5 {
                    return vec![
                        rect.left_top(),
                        rect.right_top(),
                        rect.right_bottom(),
                        rect.left_bottom(),
                    ];
                }
                // mm-polish: rounded corners, a quarter circle each.
                let mut out = Vec::with_capacity(28);
                let corners = [
                    (pos2(rect.right() - r, rect.top() + r), -PI / 2.0),
                    (pos2(rect.right() - r, rect.bottom() - r), 0.0),
                    (pos2(rect.left() + r, rect.bottom() - r), PI / 2.0),
                    (pos2(rect.left() + r, rect.top() + r), PI),
                ];
                for (c, a0) in corners {
                    for k in 0..=6 {
                        let a = a0 + PI / 2.0 * k as f32 / 6.0;
                        out.push(pos2(c.x + r * a.cos(), c.y + r * a.sin()));
                    }
                }
                out
            }
            ShapeKind::Ellipse { center, radius } => (0..48)
                .map(|i| {
                    let a = TAU * i as f32 / 48.0;
                    pos2(center.x + radius.x * a.cos(), center.y + radius.y * a.sin())
                })
                .collect(),
            ShapeKind::Polygon(p) | ShapeKind::Polyline(p) => p.clone(),
            ShapeKind::Wedge {
                center,
                radius,
                start,
                end,
            } => {
                let mut out = Vec::new();
                if (end - start).abs() < TAU - 1e-3 {
                    out.push(*center);
                }
                out.extend(Self::arc(*center, *radius, *start, *end));
                out
            }
            ShapeKind::Band { top, bottom } => {
                let mut out = top.clone();
                out.extend(bottom.iter().rev());
                out
            }
        }
    }
    pub(crate) fn points_mut(&mut self) -> Vec<&mut Pos2> {
        match self {
            ShapeKind::Rect { rect, .. } => vec![&mut rect.min, &mut rect.max],
            ShapeKind::Ellipse { center, .. } | ShapeKind::Wedge { center, .. } => vec![center],
            ShapeKind::Polygon(p) | ShapeKind::Polyline(p) => p.iter_mut().collect(),
            ShapeKind::Band { top, bottom } => top.iter_mut().chain(bottom.iter_mut()).collect(),
        }
    }
}

// ---------------------------------------------------------------- colours

pub(crate) type Rgb = [u8; 3];
/// Series colours for the light and dark appearances.
const SERIES: [(Rgb, Rgb); 8] = [
    ([59, 111, 216], [110, 155, 255]),
    ([30, 150, 134], [76, 199, 180]),
    ([222, 120, 36], [245, 155, 82]),
    ([136, 90, 206], [176, 140, 245]),
    ([206, 70, 108], [242, 122, 154]),
    ([92, 154, 46], [143, 203, 92]),
    ([196, 150, 8], [232, 193, 74]),
    ([88, 112, 142], [147, 167, 196]),
];

/// mm-polish: a diagram's theme (`theme` and `themeVariables`). The family
/// sets the base colours; each variable that is set replaces a role. On
/// screen the result is shifted until it reads on the app's ground; exports
/// keep the colours as written.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub(crate) enum Family {
    #[default]
    Default,
    Neutral,
    Forest,
    Dark,
    Base,
}
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Theme {
    pub family: Family,
    pub ink: Option<Rgb>,
    pub line: Option<Rgb>,
    pub accent: Option<Rgb>,
    pub node: Option<Rgb>,
    pub group: Option<Rgb>,
    pub quiet: Option<Rgb>,
    pub note: Option<Rgb>,
    pub note_ink: Option<Rgb>,
    pub paper: Option<Rgb>,
    pub edge_ground: Option<Rgb>,
    /// Series colours by index (`pie1…`, `git0…`, `cScale0…`).
    pub series: Vec<Option<Rgb>>,
}
impl Theme {
    pub(crate) fn is_plain(&self) -> bool {
        [
            self.ink,
            self.line,
            self.accent,
            self.node,
            self.group,
            self.quiet,
            self.note,
            self.note_ink,
            self.paper,
            self.edge_ground,
        ]
        .iter()
        .all(Option::is_none)
            && self.series.iter().all(Option::is_none)
    }
}

/// Series colours of the neutral and forest families (light, dark).
const NEUTRAL_SERIES: [(Rgb, Rgb); 8] = [
    ([84, 92, 104], [176, 184, 196]),
    ([128, 134, 142], [140, 146, 156]),
    ([60, 66, 74], [208, 212, 218]),
    ([150, 140, 128], [168, 158, 146]),
    ([104, 118, 132], [128, 146, 164]),
    ([170, 170, 174], [110, 110, 116]),
    ([118, 108, 98], [190, 178, 164]),
    ([96, 96, 100], [156, 156, 160]),
];
const FOREST_SERIES: [(Rgb, Rgb); 8] = [
    ([58, 138, 46], [116, 196, 98]),
    ([24, 98, 60], [72, 170, 120]),
    ([138, 176, 42], [176, 214, 92]),
    ([92, 120, 40], [150, 178, 90]),
    ([176, 150, 30], [220, 196, 86]),
    ([40, 128, 120], [92, 186, 176]),
    ([122, 92, 40], [190, 154, 96]),
    ([70, 100, 70], [140, 170, 140]),
];

/// The colours roles resolve to.
#[derive(Clone, Debug)]
pub(crate) struct Palette {
    pub dark: bool,
    /// mm-polish: drawn on screen (themes then shift colours until they
    /// read), not exported.
    screen: bool,
    family_series: Option<&'static [(Rgb, Rgb); 8]>,
    series_over: Vec<Option<Rgb>>,
    edge_ground: Option<Rgb>,
    note_ink: Option<Rgb>,
    /// Paint the whole drawing's ground (a dark theme on light paper, or
    /// an exported `background`).
    pub(crate) ground: bool,
    ink: Rgb,
    muted: Rgb,
    line: Rgb,
    quiet: Rgb,
    accent: Rgb,
    paper: Rgb,
    node: Rgb,
    group: Rgb,
    note: Rgb,
    red: Rgb,
}
fn rgb(c: Color32) -> Rgb {
    [c.r(), c.g(), c.b()]
}
fn mix(a: Rgb, b: Rgb, k: f32) -> Rgb {
    let m = |x: u8, y: u8| (f32::from(x) * (1.0 - k) + f32::from(y) * k).round() as u8;
    [m(a[0], b[0]), m(a[1], b[1]), m(a[2], b[2])]
}
impl Palette {
    /// The built-in light colours (exported pages).
    pub(crate) fn light() -> Self {
        Self {
            dark: false,
            screen: false,
            family_series: None,
            series_over: Vec::new(),
            edge_ground: None,
            note_ink: None,
            ground: false,
            ink: [26, 42, 63],
            muted: [88, 104, 125],
            line: [100, 118, 145],
            quiet: [196, 205, 218],
            accent: [51, 85, 204],
            paper: [251, 252, 254],
            node: [240, 244, 252],
            group: [246, 248, 251],
            note: [255, 246, 200],
            red: [163, 48, 58],
        }
    }
    /// The built-in dark colours.
    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) fn dark() -> Self {
        Self {
            dark: true,
            screen: false,
            family_series: None,
            series_over: Vec::new(),
            edge_ground: None,
            note_ink: None,
            ground: false,
            ink: [221, 225, 232],
            muted: [148, 157, 172],
            line: [148, 160, 180],
            quiet: [66, 72, 84],
            accent: [120, 150, 255],
            paper: [30, 32, 37],
            node: [40, 46, 62],
            group: [34, 37, 44],
            note: [74, 64, 28],
            red: [240, 130, 130],
        }
    }
    /// This frame's colours: the app's tokens (and a notebook's theme file).
    pub(crate) fn current() -> Self {
        Self {
            dark: theme::dark(),
            screen: true,
            family_series: None,
            series_over: Vec::new(),
            edge_ground: None,
            note_ink: None,
            ground: false,
            ink: rgb(theme::ink()),
            muted: rgb(theme::muted()),
            line: rgb(theme::slate()),
            quiet: rgb(theme::rule_strong()),
            accent: rgb(theme::blue()),
            paper: rgb(theme::paper()),
            node: rgb(theme::pick((240, 244, 252), (40, 46, 62))),
            group: rgb(theme::pick((246, 248, 251), (34, 37, 44))),
            note: rgb(theme::pick((255, 246, 200), (74, 64, 28))),
            red: rgb(theme::red()),
        }
    }
    fn series(&self, i: u8) -> Rgb {
        if let Some(Some(c)) = self.series_over.get(usize::from(i)) {
            return *c;
        }
        let table = self.family_series.unwrap_or(&SERIES);
        let (l, d) = table[usize::from(i) % table.len()];
        if self.dark {
            d
        } else {
            l
        }
    }
    /// mm-polish: the palette for a diagram's theme.
    pub(crate) fn themed(&self, theme: &Theme) -> Palette {
        let screen = self.screen;
        let mut p = match theme.family {
            Family::Default | Family::Base => self.clone(),
            Family::Dark if self.dark => self.clone(),
            Family::Dark => {
                let mut d = Palette::dark();
                d.ground = true;
                d
            }
            Family::Neutral => {
                let mut n = self.clone();
                if self.dark {
                    n.node = [52, 54, 58];
                    n.accent = [168, 170, 176];
                    n.line = [160, 162, 168];
                    n.group = [38, 39, 42];
                    n.quiet = [78, 80, 86];
                    n.note = [66, 62, 46];
                } else {
                    n.node = [238, 238, 240];
                    n.accent = [112, 116, 124];
                    n.line = [92, 96, 104];
                    n.group = [248, 248, 249];
                    n.quiet = [196, 198, 204];
                    n.note = [252, 247, 222];
                    n.ink = [36, 38, 42];
                }
                n.family_series = Some(&NEUTRAL_SERIES);
                n
            }
            Family::Forest => {
                let mut f = self.clone();
                if self.dark {
                    f.node = [40, 62, 36];
                    f.accent = [128, 194, 102];
                    f.line = [122, 176, 104];
                    f.group = [30, 40, 29];
                    f.quiet = [62, 86, 56];
                    f.note = [70, 70, 30];
                } else {
                    f.node = [205, 228, 152];
                    f.accent = [19, 84, 12];
                    f.line = [40, 108, 40];
                    f.group = [236, 246, 214];
                    f.quiet = [150, 190, 120];
                    f.note = [255, 245, 173];
                    f.ink = [20, 44, 20];
                }
                f.family_series = Some(&FOREST_SERIES);
                f
            }
        };
        p.screen = screen;
        let set = |slot: &mut Rgb, v: Option<Rgb>| {
            if let Some(v) = v {
                *slot = v;
            }
        };
        // `base` derives the border and group colours from the primary one.
        let accent = theme.accent.or_else(|| {
            (theme.family == Family::Base)
                .then(|| theme.node.map(|n| mix(n, [0, 0, 0], 0.45)))
                .flatten()
        });
        let group = theme.group.or_else(|| {
            (theme.family == Family::Base)
                .then(|| theme.node.map(|n| mix(n, [255, 255, 255], 0.55)))
                .flatten()
        });
        set(&mut p.ink, theme.ink);
        set(&mut p.line, theme.line);
        set(&mut p.accent, accent);
        set(&mut p.node, theme.node);
        set(&mut p.group, group);
        set(&mut p.quiet, theme.quiet);
        set(&mut p.note, theme.note);
        p.note_ink = theme.note_ink;
        p.edge_ground = theme.edge_ground;
        if !theme.series.is_empty() {
            p.series_over = theme.series.clone();
        }
        if screen {
            // Shifted until they read on the app's ground: text at 4.5:1,
            // lines and borders at 3:1, grounds under the ink at 4.5:1.
            let paper = p.paper;
            p.ink = until(p.ink, paper, 4.5);
            p.muted = until(p.muted, paper, 4.5);
            p.line = until(p.line, paper, 3.0);
            p.accent = until(p.accent, paper, 3.0);
            p.quiet = until(p.quiet, paper, 1.6);
            let ink = p.ink;
            p.node = under(p.node, ink, 4.5);
            p.group = under(p.group, ink, 4.5);
            p.note_ink = p.note_ink.map(|n| until(n, p.note, 4.5));
            if p.note_ink.is_none() {
                p.note = under(p.note, ink, 4.5);
            }
            p.edge_ground = p.edge_ground.map(|g| under(g, ink, 4.5));
            p.series_over = p
                .series_over
                .iter()
                .map(|c| c.map(|c| until(c, paper, 1.6)))
                .collect();
        } else if let Some(bg) = theme.paper {
            p.paper = bg;
            p.ground = true;
        }
        p
    }
    /// mm-polish: an author's line colour as drawn (on screen: readable on
    /// the ground).
    pub(crate) fn line_rgba(&self, tone: Tone) -> [u8; 4] {
        let c = self.rgba(tone);
        if !self.screen || !matches!(tone, Tone::Rgb(..)) {
            return c;
        }
        let r = until([c[0], c[1], c[2]], self.paper, 3.0);
        [r[0], r[1], r[2], c[3]]
    }
    /// mm-polish: an author's text colour on the paper, as drawn.
    pub(crate) fn text_rgba(&self, tone: Tone) -> [u8; 4] {
        let c = self.rgba(tone);
        if !self.screen || !matches!(tone, Tone::Rgb(..)) {
            return c;
        }
        let r = until([c[0], c[1], c[2]], self.paper, 4.5);
        [r[0], r[1], r[2], c[3]]
    }
    /// The ground under edge labels.
    pub(crate) fn label_ground(&self) -> [u8; 4] {
        let c = self.edge_ground.unwrap_or(self.paper);
        [c[0], c[1], c[2], 255]
    }
    pub(crate) fn rgba(&self, tone: Tone) -> [u8; 4] {
        let c = |x: Rgb| [x[0], x[1], x[2], 255];
        match tone {
            Tone::Ink => c(self.ink),
            Tone::Muted => c(self.muted),
            Tone::Line => c(self.line),
            Tone::Quiet => c(self.quiet),
            Tone::Accent => c(self.accent),
            Tone::Paper => c(self.paper),
            Tone::Node => c(self.node),
            Tone::Group => c(self.group),
            Tone::Note => c(self.note),
            Tone::Series(i) => c(self.series(i)),
            Tone::Soft(i) => c(mix(
                self.paper,
                self.series(i),
                if self.dark { 0.32 } else { 0.17 },
            )),
            Tone::Faint(i) => {
                let x = self.series(i);
                [x[0], x[1], x[2], if self.dark { 120 } else { 96 }]
            }
            Tone::OnSeries => c(if self.dark {
                [22, 24, 28]
            } else {
                [255, 255, 255]
            }),
            Tone::Done => c(if self.dark {
                [72, 78, 92]
            } else {
                [214, 220, 229]
            }),
            Tone::Active => c(mix(
                self.paper,
                self.accent,
                if self.dark { 0.45 } else { 0.3 },
            )),
            Tone::Crit => c(self.red),
            Tone::CritSoft => c(mix(
                self.paper,
                self.red,
                if self.dark { 0.35 } else { 0.18 },
            )),
            Tone::Rgb(r, g, b, a) => [r, g, b, a],
            Tone::SeriesAlpha(i, a) => {
                let x = self.series(i);
                [x[0], x[1], x[2], a]
            }
            Tone::Blend(a, b, t) => {
                let x = mix(self.series(a), self.series(b), f32::from(t) / 255.0);
                [x[0], x[1], x[2], if self.dark { 120 } else { 96 }]
            }
        }
    }
}

/// `rgb` moved toward `first` (then the other extreme) until `ok`; the
/// extreme that reads best when neither does.
fn shift_until(rgb: Rgb, first: Rgb, ok: &dyn Fn(Rgb) -> bool, score: &dyn Fn(Rgb) -> f32) -> Rgb {
    if ok(rgb) {
        return rgb;
    }
    let other = if first == [0, 0, 0] {
        [255, 255, 255]
    } else {
        [0, 0, 0]
    };
    for target in [first, other] {
        for k in 1..=20 {
            let c = mix(rgb, target, k as f32 / 20.0);
            if ok(c) {
                return c;
            }
        }
    }
    if score(first) >= score(other) {
        first
    } else {
        other
    }
}
/// `rgb` made lighter (on a dark ground) or darker until it reads on
/// `ground` at `ratio`; unchanged when it already does.
pub(crate) fn until(rgb: Rgb, ground: Rgb, ratio: f32) -> Rgb {
    use crate::theme_file::{contrast, luminance};
    let first = if luminance(ground) < 0.2 {
        [255, 255, 255]
    } else {
        [0, 0, 0]
    };
    shift_until(rgb, first, &|c| contrast(c, ground) >= ratio, &|c| {
        contrast(c, ground)
    })
}
/// A ground moved away from `ink` (darker under lighter ink, lighter under
/// darker ink) until the ink reads on it at `ratio`.
pub(crate) fn under(rgb: Rgb, ink: Rgb, ratio: f32) -> Rgb {
    use crate::theme_file::{contrast, luminance};
    let first = if luminance(ink) >= luminance(rgb) {
        [0, 0, 0]
    } else {
        [255, 255, 255]
    };
    shift_until(rgb, first, &|c| contrast(ink, c) >= ratio, &|c| {
        contrast(ink, c)
    })
}

/// Ink that reads on an author's fill colour.
pub(crate) fn readable_on(fill: [u8; 3]) -> Tone {
    let lum =
        0.2126 * f32::from(fill[0]) + 0.7152 * f32::from(fill[1]) + 0.0722 * f32::from(fill[2]);
    if lum > 140.0 {
        Tone::Rgb(26, 42, 63, 255)
    } else {
        Tone::Rgb(250, 251, 253, 255)
    }
}

// ---------------------------------------------------------------- primitives

/// One thing to draw, with its colours resolved.
#[derive(Clone, Debug)]
pub(crate) struct Prim {
    pub kind: PrimKind,
    pub fill: Option<[u8; 4]>,
    pub stroke: Option<[u8; 4]>,
    pub width: f32,
    pub dashed: bool,
    /// mm-polish: a dash pattern of its own (on, off), and how fast the
    /// dashes run along the line (points a second; 0 is still).
    pub dash: Option<(f32, f32)>,
    pub flow: f32,
    /// fin-polish: step animation: (this edge's step, steps in all,
    /// seconds a step) — it runs only during its own step.
    pub step: Option<(u16, u16, f32)>,
    /// fin2: a label's own family (a per-kind `…FontFamily`); `None` is the
    /// diagram's.
    pub font: Option<std::sync::Arc<str>>,
}
impl Prim {
    fn shape(kind: ShapeKind, fill: Option<[u8; 4]>, stroke: Option<[u8; 4]>, width: f32) -> Self {
        Self {
            kind: PrimKind::Shape(kind),
            fill,
            stroke,
            width,
            dashed: false,
            dash: None,
            flow: 0.0,
            step: None,
            font: None,
        }
    }
}

/// mm-polish: how an edge's end is marked.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub(crate) enum Mark {
    #[default]
    Arrow,
    Circle,
    Cross,
    /// A hollow triangle (inheritance-like), for callers that want one.
    Open,
}
/// mm-polish: a line's look beyond `PlacedLine`'s flags (`linkStyle`,
/// edge ids, `o--o` and `x--x` ends), kept beside the line by its index in
/// `Placed::lines`.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub(crate) struct LineStyle {
    pub width: Option<f32>,
    pub dash: Option<(f32, f32)>,
    /// Points a second the dashes run (an animated edge).
    pub flow: f32,
    pub start: Mark,
    pub end: Mark,
    /// fin-polish: step animation (`e1@{ step: 2 }`): this edge's step, the
    /// diagram's steps and seconds a step (`flowchart.stepDuration`).
    pub step: u16,
    pub steps: u16,
    pub period: f32,
}
#[derive(Clone, Debug)]
pub(crate) enum PrimKind {
    Shape(ShapeKind),
    /// Text centred on `center` (its box's centre); `size` in points;
    /// several lines align by `align`. Its colour is `fill`.
    Text {
        text: String,
        center: Pos2,
        size: f32,
        bold: bool,
        italic: bool,
        align: Align,
        /// mm-polish: turned about its centre (radians, clockwise).
        angle: f32,
    },
}

fn box_shape(rect: Rect, kind: BoxKind) -> ShapeKind {
    match kind {
        BoxKind::Group => ShapeKind::Rect { rect, radius: 6.0 },
        BoxKind::Note => ShapeKind::Rect { rect, radius: 2.0 },
        BoxKind::Participant => ShapeKind::Rect { rect, radius: 4.0 },
        BoxKind::Node(shape) => match shape {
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
            Shape::Diamond | Shape::Hexagon => ShapeKind::Polygon(shape_points(rect, shape)),
        },
    }
}

pub(crate) fn shape_points(rect: Rect, shape: Shape) -> Vec<Pos2> {
    let c = rect.center();
    let (hw, hh) = (rect.width() / 2.0, rect.height() / 2.0);
    match shape {
        Shape::Diamond => vec![
            pos2(c.x, rect.top()),
            pos2(rect.right(), c.y),
            pos2(c.x, rect.bottom()),
            pos2(rect.left(), c.y),
        ],
        Shape::Hexagon => {
            let k = (hh * 0.8).min(hw * 0.4);
            vec![
                pos2(rect.left() + k, rect.top()),
                pos2(rect.right() - k, rect.top()),
                pos2(rect.right(), c.y),
                pos2(rect.right() - k, rect.bottom()),
                pos2(rect.left() + k, rect.bottom()),
                pos2(rect.left(), c.y),
            ]
        }
        _ => vec![
            rect.left_top(),
            rect.right_top(),
            rect.right_bottom(),
            rect.left_bottom(),
        ],
    }
}

/// The point `back` along a polyline from its last point.
fn back_along(points: &[Pos2], back: f32) -> Pos2 {
    let tip = points[points.len() - 1];
    let mut left = back;
    for w in points.windows(2).rev() {
        let d = (w[1] - w[0]).length();
        if d >= left {
            return w[1] + (w[0] - w[1]) * (left / d.max(1e-6));
        }
        left -= d;
    }
    let first = points[0];
    if (tip - first).length_sq() < 1e-6 {
        tip
    } else {
        tip + (first - tip).normalized() * back
    }
}

/// Everything in `placed`, in drawing order, with colours from `pal`.
/// `measure` gives a plain text's size at a size (for grounds under labels
/// and for laying out formatted labels run by run).
pub(crate) fn primitives(
    placed: &Placed,
    pal: &Palette,
    measure: &dyn Fn(&str, f32) -> Vec2,
) -> Vec<Prim> {
    let styled = |text: &str, size: f32, bold: bool, _italic: bool| {
        measure(text, size).x + if bold { 0.45 } else { 0.0 }
    };
    primitives_styled(placed, pal, measure, &styled)
}

/// mm-polish: `primitives`, with `styled` measuring a run's width at a
/// size in its bold or italic face (formatted labels are laid out run by
/// run in the faces that draw them).
pub(crate) fn primitives_styled(
    placed: &Placed,
    pal: &Palette,
    measure: &dyn Fn(&str, f32) -> Vec2,
    styled: &dyn Fn(&str, f32, bool, bool) -> f32,
) -> Vec<Prim> {
    // mm-polish: the diagram's theme.
    let themed;
    let pal = match &placed.theme {
        Some(theme) => {
            themed = pal.themed(theme);
            &themed
        }
        None => pal,
    };
    let mut out = Vec::with_capacity(
        placed.boxes.len() + placed.lines.len() * 2 + placed.shapes.len() + placed.texts.len() * 2,
    );
    if pal.ground {
        out.push(Prim::shape(
            ShapeKind::Rect {
                rect: Rect::from_min_size(Pos2::ZERO, placed.size),
                radius: 6.0,
            },
            Some(pal.rgba(Tone::Paper)),
            None,
            0.0,
        ));
    }
    // fin-polish: shapes with a dash pattern, boxes with a width.
    let shape_dash: std::collections::HashMap<usize, (f32, f32)> =
        placed.shape_dashes.iter().copied().collect();
    let box_width: std::collections::HashMap<usize, f32> =
        placed.box_widths.iter().copied().collect();
    let shape = |s: &PlacedShape| Prim {
        kind: PrimKind::Shape(s.kind.clone()),
        fill: s.fill.map(|t| pal.rgba(t)),
        stroke: s.stroke.map(|t| pal.rgba(t)),
        width: s.width,
        dashed: s.dashed,
        dash: None,
        flow: 0.0,
        step: None,
        font: None,
    };
    let with_dash = |(i, s): (usize, &PlacedShape)| {
        let mut p = shape(s);
        if let Some(&(on, off)) = shape_dash.get(&i) {
            // As lines' dashes are: a drawable length, never a hang.
            p.dash = Some((on.clamp(0.5, 60.0), off.clamp(0.5, 60.0)));
            p.dashed = true;
        }
        p
    };
    out.extend(
        placed
            .shapes
            .iter()
            .enumerate()
            .filter(|(_, s)| s.back)
            .map(with_dash),
    );
    for (bi, b) in placed.boxes.iter().enumerate() {
        let (fill, stroke, width) = match b.kind {
            BoxKind::Group => (Tone::Group, Tone::Quiet, 1.0),
            BoxKind::Note => (Tone::Note, Tone::Quiet, 1.0),
            BoxKind::Participant => (Tone::Node, Tone::Accent, 1.2),
            BoxKind::Node(_) => (Tone::Node, Tone::Accent, 1.2),
        };
        let (fill, stroke) = match b.paint {
            Some(p) => (p.fill, p.stroke),
            None => (Some(fill), Some(stroke)),
        };
        if fill.is_none() && stroke.is_none() {
            continue;
        }
        out.push(Prim::shape(
            box_shape(b.rect, b.kind),
            fill.map(|t| pal.rgba(t)),
            stroke.map(|t| pal.rgba(t)),
            box_width.get(&bi).copied().unwrap_or(width),
        ));
    }
    let styles: std::collections::HashMap<usize, LineStyle> =
        placed.line_styles.iter().copied().collect();
    for (index, l) in placed.lines.iter().enumerate() {
        if l.points.len() < 2 {
            continue;
        }
        let style = styles.get(&index).copied().unwrap_or_default();
        let tone = l
            .color
            .unwrap_or(if l.quiet { Tone::Quiet } else { Tone::Line });
        let color = pal.line_rgba(tone);
        let width = style.width.unwrap_or(if l.thick {
            2.4
        } else if l.quiet {
            1.0
        } else {
            1.3
        });
        let head = if width >= 2.0 {
            (6.0 + width * 1.6).min(16.0)
        } else {
            8.0
        };
        let mut points = l.points.clone();
        let mut heads = Vec::new();
        let mut marks: Vec<Prim> = Vec::new();
        for (on, rev, mark) in [
            (l.arrow_end, false, style.end),
            (l.arrow_start, true, style.start),
        ] {
            if !on {
                continue;
            }
            let path: Vec<Pos2> = if rev {
                l.points.iter().rev().copied().collect()
            } else {
                l.points.clone()
            };
            let tip = path[path.len() - 1];
            let base = back_along(&path, head);
            let d = tip - base;
            if d.length_sq() < 1e-6 {
                continue;
            }
            let d = d.normalized();
            let n = Vec2::new(-d.y, d.x);
            let stop = match mark {
                Mark::Arrow | Mark::Open => {
                    let tri = vec![
                        tip,
                        tip - d * head + n * head * 0.42,
                        tip - d * head - n * head * 0.42,
                    ];
                    if mark == Mark::Open {
                        marks.push(Prim::shape(
                            ShapeKind::Polygon(tri),
                            Some(pal.rgba(Tone::Paper)),
                            Some(color),
                            width.min(1.6),
                        ));
                        back_along(&path, head)
                    } else {
                        heads.push(tri);
                        // The line stops inside the head, so its end never
                        // pokes out.
                        back_along(&path, head * 0.6)
                    }
                }
                Mark::Circle => {
                    let r = 4.0 + width * 0.3;
                    marks.push(Prim::shape(
                        ShapeKind::Ellipse {
                            center: tip - d * r,
                            radius: Vec2::splat(r),
                        },
                        Some(color),
                        None,
                        0.0,
                    ));
                    back_along(&path, r)
                }
                Mark::Cross => {
                    let r = 4.2 + width * 0.3;
                    let c = tip - d * r;
                    for (a, b2) in [(d + n, -d - n), (d - n, n - d)] {
                        marks.push(Prim::shape(
                            ShapeKind::Polyline(vec![c + a * r * 0.75, c + b2 * r * 0.75]),
                            None,
                            Some(color),
                            width.max(1.4),
                        ));
                    }
                    back_along(&path, r * 0.3)
                }
            };
            if rev {
                points[0] = stop;
            } else {
                let last = points.len() - 1;
                points[last] = stop;
            }
        }
        out.push(Prim {
            kind: PrimKind::Shape(ShapeKind::Polyline(points)),
            fill: None,
            stroke: Some(color),
            width,
            dashed: l.dashed || style.dash.is_some(),
            dash: style.dash,
            flow: style.flow,
            step: (style.step > 0).then_some((
                style.step,
                style.steps.max(style.step),
                style.period,
            )),
            font: None,
        });
        for h in heads {
            out.push(Prim::shape(ShapeKind::Polygon(h), Some(color), None, 0.0));
        }
        out.extend(marks);
    }
    out.extend(
        placed
            .shapes
            .iter()
            .enumerate()
            .filter(|(_, s)| !s.back)
            .map(with_dash),
    );
    let angles: std::collections::HashMap<usize, f32> =
        placed.text_angles.iter().copied().collect();
    // fin2: labels of a kind with a family of its own.
    let fonts: std::collections::HashMap<usize, std::sync::Arc<str>> = placed
        .text_fonts
        .iter()
        .map(|(i, f)| (*i, std::sync::Arc::from(f.as_str())))
        .collect();
    // fin2: (first prim, family) of the label drawn last.
    let mut pending: Option<(usize, std::sync::Arc<str>)> = None;
    let settle = |out: &mut Vec<Prim>, pending: &mut Option<(usize, std::sync::Arc<str>)>| {
        if let Some((from, f)) = pending.take() {
            for q in &mut out[from..] {
                if matches!(q.kind, PrimKind::Text { .. }) {
                    q.font = Some(f.clone());
                }
            }
        }
    };
    for (index, t) in placed.texts.iter().enumerate() {
        settle(&mut out, &mut pending);
        if t.text.trim().is_empty() {
            continue;
        }
        pending = fonts.get(&index).map(|f| (out.len(), f.clone()));
        let angle = angles
            .get(&index)
            .copied()
            .filter(|a| a.is_finite())
            .unwrap_or(0.0);
        let tone = t
            .color
            .unwrap_or(if t.strong { Tone::Accent } else { Tone::Ink });
        // Text standing on the paper (a ground) reads on it.
        let ink = if t.ground {
            pal.text_rgba(tone)
        } else {
            pal.rgba(tone)
        };
        if super::label::has_marks(&t.text) {
            rich_text(t, ink, pal, measure, styled, &mut out);
            continue;
        }
        let size = FONT * t.size;
        if t.ground {
            let s = measure(&t.text, t.size);
            out.push(Prim::shape(
                ShapeKind::Rect {
                    rect: Rect::from_center_size(t.center, s + Vec2::new(8.0, 3.0)),
                    radius: 3.0,
                },
                Some(pal.label_ground()),
                None,
                0.0,
            ));
        }
        out.push(Prim {
            kind: PrimKind::Text {
                text: t.text.clone(),
                center: t.center,
                size,
                bold: t.strong,
                italic: t.italic,
                align: t.align,
                angle,
            },
            fill: Some(ink),
            stroke: None,
            width: 0.0,
            dashed: false,
            dash: None,
            flow: 0.0,
            step: None,
            font: None,
        });
    }
    settle(&mut out, &mut pending);
    if placed.neo {
        out = neo(out);
    }
    if placed.sketch {
        out = sketch(out);
    }
    out
}

/// mm-polish: a formatted label (bold, italic, icons) as one text per run
/// and the icons as shapes, laid out with `measure`.
fn rich_text(
    t: &PlacedText,
    ink: [u8; 4],
    pal: &Palette,
    measure: &dyn Fn(&str, f32) -> Vec2,
    styled: &dyn Fn(&str, f32, bool, bool) -> f32,
    out: &mut Vec<Prim>,
) {
    use super::label::{self, ICON_EM};
    let size = FONT * t.size;
    let lines = label::lines(&t.text);
    let row = measure("Ag", t.size).y.max(size);
    let run_width = |run: &label::Run| -> f32 {
        styled(
            &run.text,
            t.size,
            t.strong || run.bold,
            t.italic || run.italic,
        )
    };
    let widths: Vec<f32> = lines
        .iter()
        .map(|l| {
            l.iter()
                .map(|r| if r.icon { ICON_EM * size } else { run_width(r) })
                .sum()
        })
        .collect();
    let widest = widths.iter().copied().fold(0.0, f32::max);
    if t.ground {
        out.push(Prim::shape(
            ShapeKind::Rect {
                rect: Rect::from_center_size(
                    t.center,
                    Vec2::new(widest, row * lines.len() as f32) + Vec2::new(8.0, 3.0),
                ),
                radius: 3.0,
            },
            Some(pal.label_ground()),
            None,
            0.0,
        ));
    }
    let top = t.center.y - row * lines.len() as f32 / 2.0;
    for (i, line) in lines.iter().enumerate() {
        let x0 = match t.align {
            Align::Center => t.center.x - widths[i] / 2.0,
            Align::Left => t.center.x - widest / 2.0,
            Align::Right => t.center.x + widest / 2.0 - widths[i],
        };
        let y = top + row * (i as f32 + 0.5);
        let mut x = x0;
        for run in line {
            if run.icon {
                let em = ICON_EM * size;
                let rect = Rect::from_center_size(pos2(x + em / 2.0, y), Vec2::splat(size * 0.92));
                for part in super::icons::glyph(&run.text, rect) {
                    out.push(Prim::shape(
                        part.kind,
                        part.fill.then_some(ink),
                        (!part.fill).then_some(ink),
                        part.width,
                    ));
                }
                x += em;
                continue;
            }
            let w = run_width(run);
            let (b, i) = (t.strong || run.bold, t.italic || run.italic);
            // Spaces at a run's ends move it rather than being drawn (SVG
            // would drop them).
            let lead = run.text.len() - run.text.trim_start().len();
            let trail = run.text.len() - run.text.trim_end().len();
            let body = run.text.trim();
            if !body.is_empty() {
                let lw = if lead > 0 {
                    styled(&run.text[..lead], t.size, b, i)
                } else {
                    0.0
                };
                let tw = if trail > 0 {
                    styled(&run.text[run.text.len() - trail..], t.size, b, i)
                } else {
                    0.0
                };
                let bw = (w - lw - tw).max(0.0);
                out.push(Prim {
                    kind: PrimKind::Text {
                        text: body.to_owned(),
                        center: pos2(x + lw + bw / 2.0, y),
                        size,
                        bold: t.strong || run.bold,
                        italic: t.italic || run.italic,
                        align: Align::Center,
                        angle: 0.0,
                    },
                    fill: Some(ink),
                    stroke: None,
                    width: 0.0,
                    dashed: false,
                    dash: None,
                    flow: 0.0,
                    step: None,
                    font: None,
                });
            }
            x += w;
        }
    }
}

/// mm-polish: `look: handDrawn` — every stroke redrawn twice, slightly off
/// its path, with the same deterministic wobble each time it is drawn.
fn sketch(prims: Vec<Prim>) -> Vec<Prim> {
    fn noise(p: Pos2, seed: u32) -> f32 {
        let mut h = (p.x * 7.13).to_bits() ^ (p.y * 3.71).to_bits().rotate_left(13) ^ seed;
        h ^= h >> 15;
        h = h.wrapping_mul(0x2c1b_3c6d);
        h ^= h >> 12;
        h = h.wrapping_mul(0x297a_2d39);
        h ^= h >> 15;
        (h % 2001) as f32 / 1000.0 - 1.0
    }
    fn wobble(points: &[Pos2], closed: bool, seed: u32, amount: f32) -> Vec<Pos2> {
        let mut pts = points.to_vec();
        if closed && !pts.is_empty() {
            pts.push(pts[0]);
        }
        let mut out = Vec::with_capacity(pts.len() * 3);
        for (k, w) in pts.windows(2).enumerate() {
            let d = w[1] - w[0];
            let len = d.length();
            let steps = ((len / 14.0).ceil() as usize).clamp(1, 24);
            let n = if len > 1e-3 {
                Vec2::new(-d.y, d.x) / len
            } else {
                Vec2::ZERO
            };
            for i in 0..steps {
                let t = i as f32 / steps as f32;
                let p = w[0] + d * t;
                let off = if k == 0 && i == 0 && !closed {
                    0.0
                } else {
                    noise(p, seed) * amount
                };
                out.push(p + n * off);
            }
        }
        if let Some(&last) = pts.last() {
            out.push(if closed { out[0] } else { last });
        }
        out
    }
    let mut out = Vec::with_capacity(prims.len() * 2);
    for p in prims {
        let Some(stroke) = p.stroke else {
            out.push(p);
            continue;
        };
        let PrimKind::Shape(kind) = &p.kind else {
            out.push(p);
            continue;
        };
        let (outline, closed) = match kind {
            ShapeKind::Rect { .. } | ShapeKind::Ellipse { .. } | ShapeKind::Polygon(_) => {
                (kind.outline(), true)
            }
            ShapeKind::Polyline(pts) => (pts.clone(), false),
            _ => {
                out.push(p);
                continue;
            }
        };
        if outline.len() < 2 {
            out.push(p);
            continue;
        }
        if let Some(fill) = p.fill {
            out.push(Prim::shape(kind.clone(), Some(fill), None, 0.0));
        }
        for seed in [0x9e37_79b9u32, 0x85eb_ca6b] {
            let pts = wobble(&outline, closed, seed, 1.1);
            out.push(Prim {
                kind: PrimKind::Shape(ShapeKind::Polyline(pts)),
                fill: None,
                stroke: Some(stroke),
                width: p.width * 0.85,
                dashed: p.dashed,
                dash: p.dash,
                flow: p.flow,
                step: p.step,
                font: None,
            });
        }
    }
    out
}

// ---------------------------------------------------------------- model care

/// Move everything in a layout by `by`.
pub(crate) fn translate(placed: &mut Placed, by: Vec2) {
    for b in &mut placed.boxes {
        b.rect = b.rect.translate(by);
    }
    for l in &mut placed.lines {
        for p in &mut l.points {
            *p += by;
        }
    }
    for t in &mut placed.texts {
        t.center += by;
    }
    for s in &mut placed.shapes {
        for p in s.kind.points_mut() {
            *p += by;
        }
    }
    for l in &mut placed.links {
        l.rect = l.rect.translate(by);
    }
    for f in &mut placed.folds {
        f.rect = f.rect.translate(by);
    }
}

/// fin-polish: grow (or shrink) a whole layout by `k`: places, sizes and
/// label sizes (line widths stay), for `fontSize`.
pub(crate) fn scale(placed: &mut Placed, k: f32) {
    let s = |p: &mut Pos2| *p = pos2(p.x * k, p.y * k);
    for b in &mut placed.boxes {
        s(&mut b.rect.min);
        s(&mut b.rect.max);
    }
    for l in &mut placed.lines {
        l.points.iter_mut().for_each(s);
    }
    for t in &mut placed.texts {
        s(&mut t.center);
        t.size *= k;
    }
    for sh in &mut placed.shapes {
        for p in sh.kind.points_mut() {
            s(p);
        }
        match &mut sh.kind {
            ShapeKind::Ellipse { radius, .. } => *radius *= k,
            ShapeKind::Wedge { radius, .. } => *radius *= k,
            ShapeKind::Rect { radius, .. } => *radius *= k,
            _ => {}
        }
    }
    for l in &mut placed.links {
        s(&mut l.rect.min);
        s(&mut l.rect.max);
    }
    for f in &mut placed.folds {
        s(&mut f.rect.min);
        s(&mut f.rect.max);
    }
    placed.size *= k;
}

/// fin-polish: `look: neo` — every filled outline gets a soft shadow below
/// and to the right, and square corners round a little.
fn neo(prims: Vec<Prim>) -> Vec<Prim> {
    let mut out = Vec::with_capacity(prims.len() * 2);
    for mut p in prims {
        let shadow = matches!(
            &p.kind,
            PrimKind::Shape(
                ShapeKind::Rect { .. } | ShapeKind::Ellipse { .. } | ShapeKind::Polygon(_)
            )
        ) && p.fill.is_some_and(|f| f[3] > 200)
            && p.stroke.is_some();
        if let PrimKind::Shape(ShapeKind::Rect { radius, rect }) = &mut p.kind {
            if p.stroke.is_some() && *radius < 6.0 {
                *radius = 6.0f32.min(rect.height() / 2.0);
            }
        }
        if shadow {
            if let PrimKind::Shape(kind) = &p.kind {
                let mut k = kind.clone();
                for q in k.points_mut() {
                    *q += Vec2::new(1.5, 2.5);
                }
                out.push(Prim::shape(k, Some([0, 0, 0, 34]), None, 0.0));
            }
            p.width = p.width.max(1.4);
        }
        out.push(p);
    }
    out
}

/// Keep a layout drawable whatever its input: finite coordinates, a sane
/// size.
pub(crate) fn sanitize(placed: &mut Placed) {
    let fix = |v: f32| {
        if v.is_finite() {
            v.clamp(-1.0e5, 1.0e5)
        } else {
            0.0
        }
    };
    let fix_p = |p: &mut Pos2| {
        p.x = fix(p.x);
        p.y = fix(p.y);
    };
    for b in &mut placed.boxes {
        fix_p(&mut b.rect.min);
        fix_p(&mut b.rect.max);
    }
    for l in &mut placed.lines {
        l.points.iter_mut().for_each(fix_p);
    }
    for t in &mut placed.texts {
        fix_p(&mut t.center);
        if !t.size.is_finite() || t.size <= 0.0 {
            t.size = 1.0;
        }
    }
    for s in &mut placed.shapes {
        for p in s.kind.points_mut() {
            fix_p(p);
        }
        match &mut s.kind {
            ShapeKind::Ellipse { radius, .. } => {
                radius.x = fix(radius.x).abs();
                radius.y = fix(radius.y).abs();
            }
            ShapeKind::Wedge {
                radius, start, end, ..
            } => {
                *radius = fix(*radius).abs();
                *start = fix(*start);
                *end = fix(*end);
            }
            ShapeKind::Rect { radius, .. } => *radius = fix(*radius).abs(),
            _ => {}
        }
        if !s.width.is_finite() {
            s.width = 1.0;
        }
    }
    for l in &mut placed.links {
        fix_p(&mut l.rect.min);
        fix_p(&mut l.rect.max);
    }
    for f in &mut placed.folds {
        fix_p(&mut f.rect.min);
        fix_p(&mut f.rect.max);
    }
    placed.folds.truncate(64);
    placed.text_fonts.truncate(4096);
    placed.links.truncate(super::MAX_NODES);
    for (_, st) in &mut placed.line_styles {
        st.width = st
            .width
            .filter(|w| w.is_finite())
            .map(|w| w.clamp(0.2, 16.0));
        st.dash = st
            .dash
            .filter(|(a, b)| a.is_finite() && b.is_finite())
            .map(|(a, b)| (a.clamp(0.5, 60.0), b.clamp(0.5, 60.0)));
        if !st.flow.is_finite() {
            st.flow = 0.0;
        }
        st.flow = st.flow.clamp(-400.0, 400.0);
    }
    placed.size.x = fix(placed.size.x).clamp(1.0, 20_000.0);
    placed.size.y = fix(placed.size.y).clamp(1.0, 40_000.0);
}

// ---------------------------------------------------------------- egui

fn color(c: [u8; 4]) -> Color32 {
    screen_color(c)
}
/// mm-polish: a colour with its alpha as drawn, premultiplied in gamma
/// space (egui blends there), so translucent marks keep their hue and
/// lightness: 50% blue over white shows halfway between the two.
pub(crate) fn screen_color(c: [u8; 4]) -> Color32 {
    let a = u32::from(c[3]);
    let m = |v: u8| ((u32::from(v) * a + 127) / 255) as u8;
    Color32::from_rgba_premultiplied(m(c[0]), m(c[1]), m(c[2]), c[3])
}

fn convex(points: &[Pos2]) -> bool {
    let n = points.len();
    if n < 4 {
        return true;
    }
    let mut sign = 0.0f32;
    for i in 0..n {
        let (a, b, c) = (points[i], points[(i + 1) % n], points[(i + 2) % n]);
        let cross = (b - a).x * (c - b).y - (b - a).y * (c - b).x;
        if cross.abs() > 1e-3 {
            if sign != 0.0 && cross.signum() != sign {
                return false;
            }
            sign = cross.signum();
        }
    }
    true
}

/// A filled fan around `hub` over `rim` (wedges, star-shaped polygons).
fn fan(hub: Pos2, rim: &[Pos2], closed: bool, fill: Color32) -> egui::Shape {
    let mut mesh = egui::Mesh::default();
    mesh.colored_vertex(hub, fill);
    for p in rim {
        mesh.colored_vertex(*p, fill);
    }
    let n = rim.len() as u32;
    for i in 0..n.saturating_sub(1) {
        mesh.add_triangle(0, i + 1, i + 2);
    }
    if closed && n > 2 {
        mesh.add_triangle(0, n, 1);
    }
    egui::Shape::mesh(mesh)
}

/// mm-polish: which static styled faces this context's fonts have (the
/// fonts module loads them from the system when it can).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Faces {
    pub bold: bool,
    pub italic: bool,
    pub bold_italic: bool,
    /// fin-polish: the family a diagram's `fontFamily` names (its bold and
    /// italics are simulated).
    pub base: Option<egui::FontFamily>,
}
impl Faces {
    pub(crate) fn of(ctx: &egui::Context) -> Faces {
        use super::super::fonts::{BOLD, BOLD_ITALIC, ITALIC};
        let families = ctx.fonts(|f| f.families());
        let has = |n: &str| {
            families
                .iter()
                .any(|f| matches!(f, egui::FontFamily::Name(x) if &**x == n))
        };
        Faces {
            bold: has(BOLD),
            italic: has(ITALIC),
            bold_italic: has(BOLD_ITALIC),
            base: None,
        }
    }
    /// fin-polish: these faces, with labels set in the family `font` names
    /// when one of its names is a generic family or an installed face.
    pub(crate) fn with_font(mut self, ctx: &egui::Context, font: Option<&str>) -> Faces {
        self.base = font.and_then(|f| font_family(ctx, f));
        self
    }
    /// The family a run is drawn in, and whether bold and italics are still
    /// simulated (drawn twice; slanted).
    pub(crate) fn pick(&self, bold: bool, italic: bool) -> (egui::FontFamily, bool, bool) {
        use super::super::fonts::{BOLD, BOLD_ITALIC, ITALIC};
        if let Some(base) = &self.base {
            return (base.clone(), bold, italic);
        }
        let named = |n: &str| egui::FontFamily::Name(n.into());
        match (bold, italic) {
            (true, true) if self.bold_italic => (named(BOLD_ITALIC), false, false),
            (true, true) if self.bold => (named(BOLD), false, true),
            (true, true) if self.italic => (named(ITALIC), true, false),
            (true, true) => (egui::FontFamily::Proportional, true, true),
            (true, false) if self.bold => (named(BOLD), false, false),
            (true, false) => (egui::FontFamily::Proportional, true, false),
            (false, true) if self.italic => (named(ITALIC), false, false),
            (false, true) => (egui::FontFamily::Proportional, false, true),
            (false, false) => (egui::FontFamily::Proportional, false, false),
        }
    }
    /// A run's width at `size` points, in the face that draws it.
    pub(crate) fn width(
        &self,
        ctx: &egui::Context,
        text: &str,
        size: f32,
        bold: bool,
        italic: bool,
    ) -> f32 {
        let (family, fake_bold, _) = self.pick(bold, italic);
        let w = ctx.fonts(|f| {
            f.layout_no_wrap(
                text.to_owned(),
                egui::FontId::new(size, family),
                Color32::WHITE,
            )
            .size()
            .x
        });
        w + if fake_bold { 0.45 } else { 0.0 }
    }
}

/// fin-polish: the egui family for a `fontFamily` list: the first name
/// that is a generic family (`sans-serif`, `monospace`, `serif`) or an
/// installed face, which is then added to the context's fonts once (behind
/// it, the interface faces for anything it lacks). `None` keeps the
/// interface face.
pub(crate) fn font_family(ctx: &egui::Context, list: &str) -> Option<egui::FontFamily> {
    use super::super::fonts;
    // fin2: the same choice the exports make.
    use super::typefaces::Pick;
    let stem = match super::typefaces::pick(list)? {
        Pick::Sans => return Some(egui::FontFamily::Proportional),
        Pick::Mono => return Some(egui::FontFamily::Monospace),
        Pick::Installed(stem, _) => stem,
    };
    let family = egui::FontFamily::Name(format!("mermaid-font:{stem}").into());
    let present = ctx.fonts(|f| f.families().contains(&family));
    if present {
        return Some(family);
    }
    // Added once per face and session (bounded), with the interface
    // faces behind it.
    let added = ctx
        .data(|d| d.get_temp::<usize>(egui::Id::new("mermaid_fonts_added")))
        .unwrap_or(0);
    if added >= 6 {
        return None;
    }
    let data = fonts::load_installed(stem)?;
    use egui::epaint::text::{FontInsert, FontPriority, InsertFontFamily};
    ctx.add_font(FontInsert::new(
        &format!("mermaid-font:{stem}"),
        (*data).clone(),
        vec![InsertFontFamily {
            family: family.clone(),
            priority: FontPriority::Highest,
        }],
    ));
    // The interface faces behind it, for glyphs it lacks.
    let defs = fonts::definitions();
    for name in defs
        .families
        .get(&egui::FontFamily::Proportional)
        .cloned()
        .unwrap_or_default()
    {
        if let Some(d) = defs.font_data.get(&name) {
            ctx.add_font(FontInsert::new(
                &name,
                (**d).clone(),
                vec![InsertFontFamily {
                    family: family.clone(),
                    priority: FontPriority::Lowest,
                }],
            ));
        }
    }
    ctx.data_mut(|d| d.insert_temp(egui::Id::new("mermaid_fonts_added"), added + 1));
    // New fonts take effect from the next frame: keep the
    // interface face until then.
    ctx.request_repaint();
    None
}

/// Draw a laid-out diagram with its top left at `origin`, scaled.
pub(crate) fn draw(painter: &egui::Painter, placed: &Placed, origin: Pos2, scale: f32) {
    let pal = Palette::current();
    let faces = Faces::of(painter.ctx()).with_font(painter.ctx(), placed.font.as_deref());
    let base = faces.base.clone().unwrap_or(egui::FontFamily::Proportional);
    let measure = |text: &str, size: f32| -> Vec2 {
        painter
            .layout_no_wrap(
                text.to_owned(),
                egui::FontId::new(FONT * size, base.clone()),
                Color32::WHITE,
            )
            .size()
    };
    let ctx = painter.ctx();
    let styled = |text: &str, size: f32, bold: bool, italic: bool| {
        faces.width(ctx, text, FONT * size, bold, italic)
    };
    let prims = primitives_styled(placed, &pal, &measure, &styled);
    let at = |q: Pos2| origin + q.to_vec2() * scale;
    let mut shapes: Vec<egui::Shape> = Vec::with_capacity(prims.len());
    // mm-polish: animated edges run while drawn, unless motion is off.
    let moving = prims.iter().any(|p| p.flow != 0.0) && super::super::media::auto_play(ctx);
    let time = if moving { ctx.input(|i| i.time) } else { 0.0 };
    if moving {
        ctx.request_repaint_after(std::time::Duration::from_millis(33));
    }
    // fin2: faces of the per-kind families met so far.
    let mut own: Vec<(std::sync::Arc<str>, Faces)> = Vec::new();
    for p in &prims {
        let fill = p.fill.map(color);
        let stroke = p
            .stroke
            .map(|c| Stroke::new((p.width * scale.max(0.5)).max(0.6), color(c)));
        match &p.kind {
            PrimKind::Shape(kind) => {
                let dash = if p.dashed || p.dash.is_some() {
                    let (on, off) = p.dash.unwrap_or((5.0, 3.5));
                    let period = on + off;
                    // fin-polish: a stepped edge runs only in its step.
                    let live = p.step.is_none_or(|(k, n, secs)| {
                        let slot =
                            (time as f32 / secs.max(0.05)).floor() as u64 % u64::from(n.max(1));
                        slot + 1 == u64::from(k)
                    });
                    let phase = if moving && p.flow != 0.0 && live {
                        let run = (time as f32 * p.flow).rem_euclid(period);
                        period - run
                    } else {
                        0.0
                    };
                    Some((on, off, phase))
                } else {
                    None
                };
                draw_shape(&mut shapes, kind, fill, stroke, dash, &at, scale)
            }
            PrimKind::Text {
                text,
                center,
                size,
                bold,
                italic,
                align,
                angle,
            } => {
                let Some(c) = fill else { continue };
                // mm-polish: real bold and italic faces when the system has
                // them; otherwise drawn twice and slanted.
                let (family, fake_bold, fake_italic) = match &p.font {
                    Some(f) => {
                        if own.len() < 8 && !own.iter().any(|(n, _)| n == f) {
                            own.push((f.clone(), Faces::of(ctx).with_font(ctx, Some(f))));
                        }
                        match own.iter().find(|(n, _)| n == f) {
                            Some((_, fc)) => fc.pick(*bold, *italic),
                            None => faces.pick(*bold, *italic),
                        }
                    }
                    None => faces.pick(*bold, *italic),
                };
                let font = egui::FontId::new((size * scale).max(1.0), family);
                let lines: Vec<&str> = text.lines().collect();
                let one = |line: &str| {
                    let mut job = egui::text::LayoutJob::single_section(
                        line.to_owned(),
                        egui::TextFormat {
                            font_id: font.clone(),
                            color: c,
                            italics: fake_italic,
                            ..Default::default()
                        },
                    );
                    job.wrap.max_width = f32::INFINITY;
                    painter.layout_job(job)
                };
                let galleys: Vec<_> = lines.iter().map(|l| one(l)).collect();
                let row = galleys.first().map_or(0.0, |g| g.size().y);
                let widest = galleys.iter().map(|g| g.size().x).fold(0.0, f32::max);
                let mid = at(*center);
                // mm-polish: a turned label (one line), about its centre.
                if *angle != 0.0 && galleys.len() == 1 {
                    let g = galleys[0].clone();
                    let half = g.size() / 2.0;
                    let (sin, cos) = angle.sin_cos();
                    let turned =
                        Vec2::new(half.x * cos - half.y * sin, half.x * sin + half.y * cos);
                    let pos = mid - turned;
                    if fake_bold {
                        let nudge = Vec2::new(cos, sin) * 0.45 * scale.max(0.6);
                        shapes.push(egui::Shape::Text(
                            egui::epaint::TextShape::new(pos + nudge, g.clone(), c)
                                .with_angle(*angle),
                        ));
                    }
                    shapes.push(egui::Shape::Text(
                        egui::epaint::TextShape::new(pos, g, c).with_angle(*angle),
                    ));
                    continue;
                }
                let mut y = mid.y - row * galleys.len() as f32 / 2.0;
                for g in galleys {
                    let x = match align {
                        Align::Center => mid.x - g.size().x / 2.0,
                        Align::Left => mid.x - widest / 2.0,
                        Align::Right => mid.x + widest / 2.0 - g.size().x,
                    };
                    if fake_bold {
                        shapes.push(egui::Shape::galley(
                            pos2(x + 0.45 * scale.max(0.6), y),
                            g.clone(),
                            c,
                        ));
                    }
                    shapes.push(egui::Shape::galley(pos2(x, y), g, c));
                    y += row;
                }
            }
        }
    }
    painter.extend(shapes);
}

fn draw_shape(
    out: &mut Vec<egui::Shape>,
    kind: &ShapeKind,
    fill: Option<Color32>,
    stroke: Option<Stroke>,
    dash: Option<(f32, f32, f32)>,
    at: &dyn Fn(Pos2) -> Pos2,
    scale: f32,
) {
    let dashed = dash.is_some();
    let outline = |points: Vec<Pos2>, closed: bool, out: &mut Vec<egui::Shape>| {
        let Some(s) = stroke else { return };
        let mut pts = points;
        if closed && !pts.is_empty() {
            pts.push(pts[0]);
        }
        if let Some((on, off, phase)) = dash {
            let k = scale.max(0.6);
            egui::Shape::dashed_line_many_with_offset(
                &pts,
                s,
                &[on * k],
                &[off * k],
                phase * k,
                out,
            );
        } else {
            out.push(egui::Shape::line(pts, s));
        }
    };
    match kind {
        ShapeKind::Rect { rect, radius } => {
            let r = Rect::from_min_max(at(rect.min), at(rect.max));
            let radius = (radius * scale)
                .min(r.width().min(r.height()) / 2.0)
                .max(0.0);
            if dashed {
                if let Some(f) = fill {
                    out.push(egui::Shape::rect_filled(r, radius, f));
                }
                outline(
                    vec![
                        r.left_top(),
                        r.right_top(),
                        r.right_bottom(),
                        r.left_bottom(),
                    ],
                    true,
                    out,
                );
            } else {
                out.push(egui::Shape::Rect(egui::epaint::RectShape::new(
                    r,
                    radius,
                    fill.unwrap_or(Color32::TRANSPARENT),
                    stroke.unwrap_or(Stroke::NONE),
                    egui::StrokeKind::Middle,
                )));
            }
        }
        ShapeKind::Ellipse { center, radius } => {
            out.push(egui::Shape::Ellipse(egui::epaint::EllipseShape {
                center: at(*center),
                radius: *radius * scale,
                fill: fill.unwrap_or(Color32::TRANSPARENT),
                stroke: stroke.unwrap_or(Stroke::NONE),
            }));
        }
        ShapeKind::Polygon(points) => {
            let pts: Vec<Pos2> = points.iter().map(|&p| at(p)).collect();
            if pts.len() < 3 {
                return;
            }
            if let Some(f) = fill {
                if convex(&pts) {
                    out.push(egui::Shape::convex_polygon(pts.clone(), f, Stroke::NONE));
                } else {
                    let hub =
                        pts.iter().fold(Vec2::ZERO, |s, p| s + p.to_vec2()) / pts.len() as f32;
                    out.push(fan(hub.to_pos2(), &pts, true, f));
                }
            }
            outline(pts, true, out);
        }
        ShapeKind::Polyline(points) => {
            let pts: Vec<Pos2> = points.iter().map(|&p| at(p)).collect();
            if pts.len() >= 2 {
                outline(pts, false, out);
            }
        }
        ShapeKind::Wedge {
            center,
            radius,
            start,
            end,
        } => {
            let rim: Vec<Pos2> = ShapeKind::arc(*center, *radius, *start, *end)
                .into_iter()
                .map(at)
                .collect();
            let full = (end - start).abs() >= TAU - 1e-3;
            if let Some(f) = fill {
                out.push(fan(at(*center), &rim, full, f));
                // A hairline of the same colour smooths the rim.
                out.push(egui::Shape::line(rim.clone(), Stroke::new(0.8, f)));
            }
            if stroke.is_some() {
                let mut pts = Vec::with_capacity(rim.len() + 1);
                if !full {
                    pts.push(at(*center));
                }
                pts.extend(rim);
                outline(pts, true, out);
            }
        }
        ShapeKind::Band { top, bottom } => {
            let n = top.len().min(bottom.len());
            if n < 2 {
                return;
            }
            if let Some(f) = fill {
                let mut mesh = egui::Mesh::default();
                for i in 0..n {
                    mesh.colored_vertex(at(top[i]), f);
                    mesh.colored_vertex(at(bottom[i]), f);
                }
                for i in 0..n as u32 - 1 {
                    let k = 2 * i;
                    mesh.add_triangle(k, k + 1, k + 2);
                    mesh.add_triangle(k + 1, k + 3, k + 2);
                }
                out.push(egui::Shape::mesh(mesh));
            }
            if stroke.is_some() {
                outline(top.iter().map(|&p| at(p)).collect(), false, out);
                outline(bottom.iter().map(|&p| at(p)).collect(), false, out);
            }
        }
    }
}

// ---------------------------------------------------------------- SVG

pub(crate) fn esc(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            c if c.is_control() && c != '\n' && c != '\t' => {}
            c => out.push(c),
        }
    }
    out
}
fn hex(c: [u8; 4]) -> String {
    format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2])
}
fn paint_attrs(p: &Prim) -> String {
    let mut s = String::new();
    match p.fill {
        Some(f) => {
            s.push_str(&format!(" fill=\"{}\"", hex(f)));
            if f[3] < 255 {
                s.push_str(&format!(" fill-opacity=\"{:.2}\"", f32::from(f[3]) / 255.0));
            }
        }
        None => s.push_str(" fill=\"none\""),
    }
    if let Some(c) = p.stroke {
        s.push_str(&format!(
            " stroke=\"{}\" stroke-width=\"{:.1}\"",
            hex(c),
            p.width
        ));
        if c[3] < 255 {
            s.push_str(&format!(
                " stroke-opacity=\"{:.2}\"",
                f32::from(c[3]) / 255.0
            ));
        }
        if let Some((on, off)) = p.dash {
            s.push_str(&format!(" stroke-dasharray=\"{on:.1} {off:.1}\""));
        } else if p.dashed {
            s.push_str(" stroke-dasharray=\"5 3.5\"");
        }
    }
    s
}
fn pts(points: &[Pos2]) -> String {
    let parts: Vec<String> = points
        .iter()
        .map(|p| format!("{:.1},{:.1}", p.x, p.y))
        .collect();
    parts.join(" ")
}

/// The layout as one `<svg>` element, labelled `label`.
pub(crate) fn svg(placed: &Placed, label: &str, pal: &Palette) -> String {
    // mm-polish: Helvetica's own widths (the family named below; Arial
    // and Liberation Sans share them), so labels fit in a browser.
    // fin2: or the widths of the installed face its `fontFamily` names.
    let face = placed
        .font
        .as_deref()
        .and_then(super::typefaces::measuring_face);
    let measure = |text: &str, size: f32| match &face {
        Some(f) => {
            Vec2::new(
                super::typefaces::width_in(f, text),
                super::label::svg_measure(text).y,
            ) * size
        }
        None => super::label::svg_measure(text) * size,
    };
    let styled = |text: &str, size: f32, bold: bool, _italic: bool| match &face {
        Some(f) => super::typefaces::width_in(f, text) * size,
        None => super::label::helvetica(text, FONT * size, bold),
    };
    let prims = primitives_styled(placed, pal, &measure, &styled);
    let mut out = String::with_capacity(256 + prims.len() * 96);
    // fin-polish: a diagram's own `fontFamily` (already cleaned) leads.
    let family = match &placed.font {
        Some(f) => format!("{}, Helvetica, Arial, sans-serif", esc(f)),
        None => "Helvetica, Arial, &#39;Liberation Sans&#39;, Arimo, sans-serif".to_owned(),
    };
    out.push_str(&format!(
        "<svg class=\"diagram\" xmlns=\"http://www.w3.org/2000/svg\" role=\"img\" aria-label=\"{}\" viewBox=\"0 0 {:.0} {:.0}\" width=\"{:.0}\" height=\"{:.0}\" style=\"max-width:100%;height:auto\" font-family=\"{family}\" font-size=\"{FONT}\">",
        esc(label),
        placed.size.x,
        placed.size.y,
        placed.size.x,
        placed.size.y
    ));
    out.push_str(&format!("<title>{}</title>", esc(label)));
    for p in &prims {
        match &p.kind {
            PrimKind::Shape(kind) => match kind {
                ShapeKind::Rect { rect, radius } => out.push_str(&format!(
                    "<rect x=\"{:.1}\" y=\"{:.1}\" width=\"{:.1}\" height=\"{:.1}\" rx=\"{:.1}\"{}/>",
                    rect.left(),
                    rect.top(),
                    rect.width().max(0.0),
                    rect.height().max(0.0),
                    radius.min(rect.width().abs() / 2.0).min(rect.height().abs() / 2.0),
                    paint_attrs(p)
                )),
                ShapeKind::Ellipse { center, radius } => out.push_str(&format!(
                    "<ellipse cx=\"{:.1}\" cy=\"{:.1}\" rx=\"{:.1}\" ry=\"{:.1}\"{}/>",
                    center.x,
                    center.y,
                    radius.x,
                    radius.y,
                    paint_attrs(p)
                )),
                ShapeKind::Polygon(points) => out.push_str(&format!(
                    "<polygon points=\"{}\"{}/>",
                    pts(points),
                    paint_attrs(p)
                )),
                ShapeKind::Polyline(points) => out.push_str(&format!(
                    "<polyline points=\"{}\"{} stroke-linejoin=\"round\" stroke-linecap=\"round\"/>",
                    pts(points),
                    paint_attrs(p)
                )),
                ShapeKind::Wedge {
                    center,
                    radius,
                    start,
                    end,
                } => {
                    if (end - start).abs() >= TAU - 1e-3 {
                        out.push_str(&format!(
                            "<circle cx=\"{:.1}\" cy=\"{:.1}\" r=\"{:.1}\"{}/>",
                            center.x,
                            center.y,
                            radius,
                            paint_attrs(p)
                        ));
                    } else {
                        let a = |t: f32| pos2(center.x + radius * t.sin(), center.y - radius * t.cos());
                        let (p0, p1) = (a(*start), a(*end));
                        let large = u8::from((end - start).abs() > PI);
                        out.push_str(&format!(
                            "<path d=\"M{:.1},{:.1} L{:.1},{:.1} A{:.1},{:.1} 0 {large},1 {:.1},{:.1} Z\"{}/>",
                            center.x,
                            center.y,
                            p0.x,
                            p0.y,
                            radius,
                            radius,
                            p1.x,
                            p1.y,
                            paint_attrs(p)
                        ));
                    }
                }
                ShapeKind::Band { .. } => out.push_str(&format!(
                    "<polygon points=\"{}\"{}/>",
                    pts(&kind.outline()),
                    paint_attrs(p)
                )),
            },
            PrimKind::Text {
                text,
                center,
                size,
                bold,
                italic,
                align,
                angle,
            } => {
                let lines: Vec<&str> = text.lines().collect();
                let height = size * 1.3;
                let top = center.y - height * (lines.len() as f32 - 1.0) / 2.0;
                // fin2: in the face that draws it, when installed.
                let own = p
                    .font
                    .as_deref()
                    .and_then(super::typefaces::measuring_face);
                let half = match own.as_ref().or(face.as_ref()) {
                    Some(f) => super::typefaces::width_in(f, text) * size / FONT,
                    None => text
                        .lines()
                        .map(|l| super::label::helvetica(l, *size, *bold))
                        .fold(0.0, f32::max),
                } / 2.0;
                let (x, anchor) = match align {
                    Align::Center => (center.x, "middle"),
                    Align::Left => (center.x - half, "start"),
                    Align::Right => (center.x + half, "end"),
                };
                // mm-polish: a turned label.
                let turn = if *angle != 0.0 {
                    format!(
                        " transform=\"rotate({:.1} {:.1} {:.1})\"",
                        angle.to_degrees(),
                        center.x,
                        center.y
                    )
                } else {
                    String::new()
                };
                // fin2: a per-kind family leads its label's list.
                let turn = match &p.font {
                    Some(f) => format!("{turn} font-family=\"{}, {family}\"", esc(f)),
                    None => turn,
                };
                out.push_str(&format!(
                    "<text x=\"{x:.1}\" y=\"{top:.1}\" text-anchor=\"{anchor}\" dominant-baseline=\"central\"{turn} fill=\"{}\"{}{}{}>",
                    hex(p.fill.unwrap_or([0, 0, 0, 255])),
                    if (*size - FONT).abs() > 0.01 {
                        format!(" font-size=\"{size:.1}\"")
                    } else {
                        String::new()
                    },
                    if *bold { " font-weight=\"bold\"" } else { "" },
                    if *italic { " font-style=\"italic\"" } else { "" },
                ));
                for (i, line) in lines.iter().enumerate() {
                    if i == 0 {
                        out.push_str(&format!("<tspan>{}</tspan>", esc(line)));
                    } else {
                        out.push_str(&format!(
                            "<tspan x=\"{x:.1}\" dy=\"{height:.1}\">{}</tspan>",
                            esc(line)
                        ));
                    }
                }
                out.push_str("</text>");
            }
        }
    }
    out.push_str("</svg>\n");
    out
}

/// A text's box under `measure`, for layouts and tests.
#[allow(dead_code)]
pub(crate) fn text_rect(t: &PlacedText, measure: &dyn Fn(&str) -> Vec2) -> Rect {
    Rect::from_center_size(t.center, measure(&t.text) * t.size)
}
