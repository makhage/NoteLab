//! Toolbar slice: the editing toolbar, a native take on a formatting toolbar
//! for the Write view.
//!
//! - **Where:** under the document bar (Top), beside the selection
//!   (Following), as a palette dragged anywhere (Floating), or nowhere.
//!   It works in the main editor and in pane editors. Top takes its own
//!   room; Following sits above the selection (below when there is no room)
//!   and is kept on screen.
//! - **What:** buttons are palette commands stored by their stable command
//!   id (`Format(Bold)`, `Toolbar(Underline)`), so the Hotkeys page gives
//!   each its shortcut and any palette command can be added. Built-in
//!   dropdowns choose headings, text and background colours and callouts;
//!   named groups hold buttons in a dropdown.
//! - **How:** a click is queued for its editor and applied before that
//!   editor next reads keys, as one undoable `apply_edit`, at every ⌘D
//!   selection where the change allows it (or a notice says why not). A
//!   press on the toolbar keeps the editor's focus and selection.
//! - **Cost:** hidden or off, the hooks return after a couple of checks;
//!   shown, the bar is a few dozen drawn buttons. Shortcut text is looked
//!   up only for the tooltip under the pointer.
use super::format::{Edit, Format};
use super::html_style::{self, Align};
use super::palette::{Command, Entry};
use super::toolbar_edit::{self as te, Ground, Style};
use super::*;
use crate::settings_toolbar::{Item, Toolbar};
use egui::text::{CCursor, CCursorRange};
use egui::{pos2, vec2, Rect, Sense, Stroke};
use std::sync::OnceLock;

#[path = "desktop_toolbar_icons.rs"]
pub(super) mod icons;
use icons::Icon;
#[path = "desktop_toolbar_settings.rs"]
mod page;
pub(super) use page::toolbar_page;

/// The feature switch (Settings → Features).
pub(super) const FEATURE: &str = "editing_toolbar";

// ---------------------------------------------------------------- commands

/// Text colour presets (`html_style::PRESETS`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Swatch {
    Red,
    Orange,
    Yellow,
    Green,
    Blue,
    Purple,
    Pink,
    Gray,
}
pub(super) const SWATCHES: [Swatch; 8] = [
    Swatch::Red,
    Swatch::Orange,
    Swatch::Yellow,
    Swatch::Green,
    Swatch::Blue,
    Swatch::Purple,
    Swatch::Pink,
    Swatch::Gray,
];
impl Swatch {
    fn index(self) -> usize {
        SWATCHES.iter().position(|s| *s == self).unwrap_or(0)
    }
    pub(super) fn rgb(self) -> [u8; 3] {
        html_style::PRESETS[self.index()].2
    }
    pub(super) fn title(self) -> &'static str {
        html_style::PRESETS[self.index()].1
    }
}

/// Callout kinds (`toolbar_edit::CALLOUTS`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    Note,
    Info,
    Tip,
    Success,
    Question,
    Warning,
    Danger,
    Example,
    Quote,
}
pub(super) const KINDS: [Kind; 9] = [
    Kind::Note,
    Kind::Info,
    Kind::Tip,
    Kind::Success,
    Kind::Question,
    Kind::Warning,
    Kind::Danger,
    Kind::Example,
    Kind::Quote,
];
impl Kind {
    fn index(self) -> usize {
        KINDS.iter().position(|k| *k == self).unwrap_or(0)
    }
    pub(super) fn word(self) -> &'static str {
        te::CALLOUTS[self.index()].0
    }
    pub(super) fn title(self) -> &'static str {
        te::CALLOUTS[self.index()].1
    }
}

/// The built-in dropdowns.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Menu {
    Headings,
    TextColor,
    Background,
    Callout,
}

/// The toolbar's own commands. Their ids (`Toolbar(Align(Center))`) are
/// their names written out, so they stay stable.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Act {
    Undo,
    Redo,
    Brush,
    Underline,
    Superscript,
    Subscript,
    Wikilink,
    Embed,
    Align(Align),
    TextColor(Swatch),
    RemoveTextColor,
    RemoveBackground,
    Callout(Kind),
    /// "Editing toolbar: position…"
    Position,
    /// A built-in dropdown (a toolbar button, not a palette command).
    Menu(Menu),
}

fn all_acts() -> Vec<Act> {
    let mut v = vec![
        Act::Undo,
        Act::Redo,
        Act::Brush,
        Act::Underline,
        Act::Superscript,
        Act::Subscript,
        Act::Wikilink,
        Act::Embed,
        Act::RemoveTextColor,
        Act::RemoveBackground,
        Act::Position,
        Act::Menu(Menu::Headings),
        Act::Menu(Menu::TextColor),
        Act::Menu(Menu::Background),
        Act::Menu(Menu::Callout),
    ];
    v.extend(html_style::ALIGNS.into_iter().map(Act::Align));
    v.extend(SWATCHES.into_iter().map(Act::TextColor));
    v.extend(KINDS.into_iter().map(Act::Callout));
    v
}

/// A command's stable id, as the Hotkeys page stores it.
pub(super) fn command_id(command: Command) -> String {
    format!("{command:?}")
}

/// What a button does.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum What {
    Format(Format),
    Act(Act),
    Command(Command),
    /// Any other palette command, run by its id.
    Palette(String),
}

fn formats() -> Vec<Format> {
    use Format as F;
    let mut v = vec![
        F::Bold,
        F::Italic,
        F::Strike,
        F::Highlight,
        F::Code,
        F::Bullet,
        F::Numbered,
        F::Checklist,
        F::CycleChecklist,
        F::Indent,
        F::Unindent,
        F::LineUp,
        F::LineDown,
        F::Table,
        F::CodeBlock,
        F::Rule,
        F::Callout,
        F::ClearFormatting,
        F::Link,
        F::Footnote,
        F::DeleteLines,
        F::Quote,
        F::Comment,
        F::InlineMath,
        F::MathBlock,
        F::CycleList,
    ];
    v.extend((0..=6).map(F::Heading));
    v.extend(super::highlight::COLORS.into_iter().map(F::Mark));
    v
}

/// Every command id the toolbar knows by itself.
fn known() -> &'static [(String, What)] {
    static KNOWN: OnceLock<Vec<(String, What)>> = OnceLock::new();
    KNOWN.get_or_init(|| {
        let mut v: Vec<(String, What)> = formats()
            .into_iter()
            .map(|f| (command_id(Command::Format(f)), What::Format(f)))
            .collect();
        v.extend(
            all_acts()
                .into_iter()
                .map(|a| (command_id(Command::Toolbar(a)), What::Act(a))),
        );
        for c in [Command::Focus, Command::Source] {
            v.push((command_id(c), What::Command(c)));
        }
        v
    })
}

/// A button's action and name from its id (`stored`: the title an added
/// command had, for commands the toolbar does not know by itself).
pub(super) fn describe(id: &str, stored: &str) -> (What, String) {
    match known().iter().find(|(k, _)| k == id) {
        Some((_, what)) => (what.clone(), title_of(what)),
        None => (
            What::Palette(id.to_owned()),
            if stored.trim().is_empty() {
                id.to_owned()
            } else {
                stored.to_owned()
            },
        ),
    }
}

/// A button's name: its tooltip title and accessible name.
pub(super) fn title_of(what: &What) -> String {
    use Format as F;
    match what {
        What::Format(f) => match f {
            F::Bold => "Bold".into(),
            F::Italic => "Italic".into(),
            F::Strike => "Strikethrough".into(),
            F::Highlight => "Highlight".into(),
            F::Code => "Inline code".into(),
            F::Heading(0) => "Body text".into(),
            F::Heading(n) => format!("Heading {n}"),
            F::Bullet => "Bulleted list".into(),
            F::Numbered => "Numbered list".into(),
            F::Checklist => "Task list".into(),
            F::CycleChecklist => "Toggle checkbox".into(),
            F::Indent => "Indent".into(),
            F::Unindent => "Outdent".into(),
            F::LineUp => "Move lines up".into(),
            F::LineDown => "Move lines down".into(),
            F::Table => "Table".into(),
            F::CodeBlock => "Code block".into(),
            F::Rule => "Horizontal rule".into(),
            F::Callout => "Note callout".into(),
            F::ClearFormatting => "Clear formatting".into(),
            F::Link => "Link".into(),
            F::Footnote => "Footnote".into(),
            F::DeleteLines => "Delete paragraph".into(),
            F::Quote => "Blockquote".into(),
            F::Comment => "Comment".into(),
            F::InlineMath => "Inline math".into(),
            F::MathBlock => "Math block".into(),
            F::CycleList => "Cycle list".into(),
            F::Mark(c) => c.title().into(),
        },
        What::Act(a) => match a {
            Act::Undo => "Undo".into(),
            Act::Redo => "Redo".into(),
            Act::Brush => "Format brush".into(),
            Act::Underline => "Underline".into(),
            Act::Superscript => "Superscript".into(),
            Act::Subscript => "Subscript".into(),
            Act::Wikilink => "Wikilink".into(),
            Act::Embed => "Embed".into(),
            Act::Align(Align::Left) => "Align left".into(),
            Act::Align(Align::Center) => "Align centre".into(),
            Act::Align(Align::Right) => "Align right".into(),
            Act::Align(Align::Justify) => "Justify".into(),
            Act::TextColor(s) => format!("Text colour: {}", s.title()),
            Act::RemoveTextColor => "Remove text colour".into(),
            Act::RemoveBackground => "Remove background colour".into(),
            Act::Callout(k) => format!("Callout: {}", k.title()),
            Act::Position => "Editing toolbar: position…".into(),
            Act::Menu(Menu::Headings) => "Headings".into(),
            Act::Menu(Menu::TextColor) => "Text colour".into(),
            Act::Menu(Menu::Background) => "Background colour".into(),
            Act::Menu(Menu::Callout) => "Callout".into(),
        },
        What::Command(Command::Focus) => "Focus mode".into(),
        What::Command(Command::Source) => "Source mode".into(),
        What::Command(c) => command_id(*c),
        What::Palette(id) => id.clone(),
    }
}

/// Shortcuts egui's text box owns (not palette commands).
fn fixed_shortcut(what: &What) -> Option<&'static str> {
    match what {
        What::Act(Act::Undo) => Some("⌘Z"),
        What::Act(Act::Redo) => Some("⇧⌘Z"),
        _ => None,
    }
}

// ---------------------------------------------------------------- model

#[derive(Clone, Debug)]
pub(super) struct Tool {
    pub id: String,
    pub what: What,
    pub title: String,
}
#[derive(Clone, Debug)]
pub(super) enum Slot {
    Tool(Tool),
    Separator,
    Group { name: String, tools: Vec<Tool> },
}

/// The toolbar's shown items: hidden ones, unknown kinds and empty groups
/// left out; separators never lead, trail or repeat.
pub(super) fn resolve(items: &[Item]) -> Vec<Slot> {
    let tool = |i: &Item| {
        let (what, title) = describe(&i.command, &i.title);
        Tool {
            id: i.command.clone(),
            what,
            title,
        }
    };
    let mut out: Vec<Slot> = Vec::new();
    for i in items.iter().filter(|i| i.enabled) {
        let slot = if i.is_separator() {
            if out.is_empty() || matches!(out.last(), Some(Slot::Separator)) {
                continue;
            }
            Slot::Separator
        } else if i.is_group() {
            let tools: Vec<Tool> = i
                .items
                .iter()
                .filter(|c| c.enabled && c.is_button() && !c.command.is_empty())
                .map(tool)
                .collect();
            if tools.is_empty() {
                continue;
            }
            Slot::Group {
                name: if i.title.trim().is_empty() {
                    "Group".into()
                } else {
                    i.title.clone()
                },
                tools,
            }
        } else if i.is_button() && !i.command.is_empty() {
            Slot::Tool(tool(i))
        } else {
            continue;
        };
        out.push(slot);
    }
    while matches!(out.last(), Some(Slot::Separator)) {
        out.pop();
    }
    out
}

/// Inline changes repeat at every ⌘D selection; line changes once per
/// line; others need one caret (`None`).
fn repeat_of(f: Format) -> Option<bool> {
    use Format as F;
    match f {
        F::Bold
        | F::Italic
        | F::Strike
        | F::Highlight
        | F::Code
        | F::Comment
        | F::InlineMath
        | F::Mark(_)
        | F::ClearFormatting => Some(false),
        F::Heading(_)
        | F::Bullet
        | F::Numbered
        | F::Checklist
        | F::CycleChecklist
        | F::Indent
        | F::Unindent
        | F::Quote
        | F::CycleList => Some(true),
        _ => None,
    }
}

// ---------------------------------------------------------------- state

#[derive(Clone, Debug)]
enum Click {
    Format(Format),
    Act(Act),
    Text(Option<[u8; 3]>),
    Ground(Ground),
    Paint(Vec<Style>),
    Command(Command),
    Palette(String),
}

struct Pending {
    note: String,
    editor: egui::Id,
    click: Click,
    pass: u64,
}

#[derive(Clone, Debug)]
pub(super) struct Brush {
    editor: egui::Id,
    styles: Vec<Style>,
    /// The selection it was taken from (characters).
    from: (usize, usize),
}

#[derive(Clone, Debug)]
enum MenuKind {
    Builtin(Menu),
    Group(String, Vec<Tool>),
    Overflow(Vec<Slot>),
}
impl PartialEq for MenuKind {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (MenuKind::Builtin(a), MenuKind::Builtin(b)) => a == b,
            (MenuKind::Group(a, _), MenuKind::Group(b, _)) => a == b,
            (MenuKind::Overflow(_), MenuKind::Overflow(_)) => true,
            _ => false,
        }
    }
}

struct OpenMenu {
    kind: MenuKind,
    note: String,
    editor: egui::Id,
    anchor: Rect,
    /// The pass its bar last drew it.
    drawn: u64,
    /// Shortcut text per row, looked up when it opened.
    shortcuts: Vec<(String, String)>,
}

/// The toolbar's state for this window.
pub(super) struct State {
    pending: Vec<Pending>,
    pub(super) brush: Option<Brush>,
    menu: Option<OpenMenu>,
    /// Bars and dropdowns drawn, by pass: a press there keeps the editor's
    /// focus.
    rects: Vec<(u64, Rect)>,
    /// Editors that had the keyboard when their frame began.
    focused: Vec<(u64, egui::Id)>,
    /// The editor typed in last: (note, editor, pass).
    last_editor: Option<(String, egui::Id, u64)>,
    resolved: Option<(Option<Vec<Item>>, Arc<Vec<Slot>>)>,
    /// Why palette commands cannot run now, by id (refreshed shortly).
    availability: Option<(
        f64,
        (bool, Option<String>, bool),
        Arc<Vec<(String, Option<&'static str>)>>,
    )>,
    /// The custom colour pickers (text, ground): hue, saturation, value,
    /// and the hex being typed.
    custom: [[f32; 3]; 2],
    hex: [String; 2],
    last_text: [u8; 3],
    last_ground: Ground,
    position_dialog: bool,
    pub(super) float_pos: Option<egui::Pos2>,
    float_drawn: u64,
}
impl State {
    /// Right after an editor's text box (before anything reads its focus):
    /// a press on a bar or dropdown keeps the keyboard, the selection and
    /// any ⌘D selections. The text box let go of the keyboard for a press
    /// elsewhere; it gets it back at once.
    pub(super) fn keep_focus(&self, ctx: &egui::Context, editor: egui::Id) {
        let pass = ctx.cumulative_pass_nr();
        if !self.focused.iter().any(|(p, e)| *p == pass && *e == editor) {
            return;
        }
        let pressed = ctx.input(|i| {
            i.pointer
                .any_pressed()
                .then(|| i.pointer.interact_pos())
                .flatten()
        });
        let holds = |at: egui::Pos2| {
            self.rects
                .iter()
                .any(|(p, r)| p + 1 >= pass && r.contains(at))
        };
        if pressed.is_some_and(holds) {
            ctx.memory_mut(|m| m.request_focus(editor));
        }
    }
}
impl Default for State {
    fn default() -> Self {
        Self {
            pending: Vec::new(),
            brush: None,
            menu: None,
            rects: Vec::new(),
            focused: Vec::new(),
            last_editor: None,
            resolved: None,
            availability: None,
            custom: [rgb_hsv([0x2a, 0x7a, 0xb8]), rgb_hsv([0xff, 0xe0, 0x8a])],
            hex: [String::new(), String::new()],
            last_text: html_style::PRESETS[0].2,
            last_ground: Ground::Preset(super::highlight::Color::Yellow),
            position_dialog: false,
            float_pos: None,
            float_drawn: 0,
        }
    }
}

/// Button and icon sizes, from settings and the text size.
#[derive(Clone, Copy, Debug)]
pub(super) struct Metrics {
    pub button: f32,
    pub icon: f32,
    pub labels: bool,
    pub font: f32,
}
pub(super) fn metrics(t: &Toolbar) -> Metrics {
    let k = theme::text_scale().clamp(0.9, 1.25);
    let (button, icon) = match t.icon_size() {
        "small" => (24.0, 14.0),
        "large" => (34.0, 20.0),
        _ => (28.0, 16.0),
    };
    Metrics {
        button: (button * k).round(),
        icon: (icon * k).round(),
        labels: t.labels,
        font: (12.5 * k).round(),
    }
}

/// Following: where the bar goes for a selection. Above it when there is
/// room in `bounds`, else below it, else against the roomier edge;
/// starting near `x` and kept inside `bounds` across.
pub(super) fn place_following(
    selection: Rect,
    x: f32,
    size: Vec2,
    bounds: Rect,
    gap: f32,
) -> egui::Pos2 {
    let above = selection.top() - gap - size.y;
    let below = selection.bottom() + gap;
    let y = if above >= bounds.top() {
        above
    } else if below + size.y <= bounds.bottom() {
        below
    } else if selection.top() - bounds.top() > bounds.bottom() - selection.bottom() {
        bounds.top()
    } else {
        (bounds.bottom() - size.y).max(bounds.top())
    };
    let x = (x - 10.0).clamp(bounds.left(), (bounds.right() - size.x).max(bounds.left()));
    // A selection scrolled out of view still keeps the bar inside.
    let y = y.clamp(bounds.top(), (bounds.bottom() - size.y).max(bounds.top()));
    pos2(x, y)
}

/// A colour from hue, saturation and value (each 0 to 1, sRGB).
pub(super) fn hsv_rgb([h, s, v]: [f32; 3]) -> [u8; 3] {
    let h6 = h.rem_euclid(1.0) * 6.0;
    let c = v * s;
    let x = c * (1.0 - (h6 % 2.0 - 1.0).abs());
    let (r, g, b) = match h6 as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let m = v - c;
    [r, g, b].map(|t| ((t + m).clamp(0.0, 1.0) * 255.0).round() as u8)
}
pub(super) fn rgb_hsv(rgb: [u8; 3]) -> [f32; 3] {
    let [r, g, b] = rgb.map(|c| f32::from(c) / 255.0);
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let d = max - min;
    let h = if d <= f32::EPSILON {
        0.0
    } else if max == r {
        ((g - b) / d).rem_euclid(6.0) / 6.0
    } else if max == g {
        ((b - r) / d + 2.0) / 6.0
    } else {
        ((r - g) / d + 4.0) / 6.0
    };
    let s = if max <= f32::EPSILON { 0.0 } else { d / max };
    [h, s, max]
}

/// A compact colour picker: a shade square (saturation across, value
/// down) over a hue strip, drawn as colour meshes.
fn picker(ui: &mut egui::Ui, hsv: &mut [f32; 3], ground: bool) {
    let w = ui.available_width().max(120.0);
    let shade = |ui: &mut egui::Ui, height: f32, name: &str| {
        let (rect, response) = ui.allocate_exact_size(vec2(w, height), Sense::click_and_drag());
        response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Slider, true, name));
        (rect, response)
    };
    let kind = if ground { "background" } else { "text" };
    let (square, picked) = shade(ui, 92.0, &format!("Custom {kind} colour shade"));
    let [h, s, v] = *hsv;
    let mut mesh = egui::Mesh::default();
    // Fine enough that the colour runs smoothly between vertices.
    let (cols, rows) = (32u32, 16u32);
    for j in 0..=rows {
        for i in 0..=cols {
            let (fx, fy) = (i as f32 / cols as f32, j as f32 / rows as f32);
            let at = pos2(square.left() + fx * w, square.top() + fy * square.height());
            mesh.colored_vertex(at, html_style::color32(hsv_rgb([h, fx, 1.0 - fy])));
        }
    }
    for j in 0..rows {
        for i in 0..cols {
            let a = j * (cols + 1) + i;
            mesh.add_triangle(a, a + 1, a + cols + 2);
            mesh.add_triangle(a, a + cols + 2, a + cols + 1);
        }
    }
    ui.painter().add(egui::Shape::mesh(mesh));
    ui.painter().rect_stroke(
        square,
        3,
        Stroke::new(1.0, theme::rule_strong()),
        egui::StrokeKind::Outside,
    );
    let at = pos2(
        square.left() + s * w,
        square.top() + (1.0 - v) * square.height(),
    );
    ui.painter()
        .circle_stroke(at, 5.5, Stroke::new(2.0, Color32::WHITE));
    ui.painter()
        .circle_stroke(at, 7.0, Stroke::new(1.0, Color32::from_black_alpha(140)));
    if picked.is_pointer_button_down_on() || picked.dragged() {
        if let Some(p) = picked.interact_pointer_pos() {
            hsv[1] = ((p.x - square.left()) / w).clamp(0.0, 1.0);
            hsv[2] = 1.0 - ((p.y - square.top()) / square.height()).clamp(0.0, 1.0);
        }
    }
    ui.add_space(6.0);
    let (strip, hue) = shade(ui, 12.0, &format!("Custom {kind} colour hue"));
    let mut mesh = egui::Mesh::default();
    let n = 24u32;
    for i in 0..=n {
        let f = i as f32 / n as f32;
        let c = html_style::color32(hsv_rgb([f, 1.0, 1.0]));
        mesh.colored_vertex(pos2(strip.left() + f * w, strip.top()), c);
        mesh.colored_vertex(pos2(strip.left() + f * w, strip.bottom()), c);
    }
    for i in 0..n {
        let a = 2 * i;
        mesh.add_triangle(a, a + 1, a + 3);
        mesh.add_triangle(a, a + 3, a + 2);
    }
    ui.painter().add(egui::Shape::mesh(mesh));
    let x = strip.left() + hsv[0] * w;
    let knob = Rect::from_center_size(pos2(x, strip.center().y), vec2(6.0, strip.height() + 6.0));
    ui.painter().rect(
        knob,
        3,
        html_style::color32(hsv_rgb([hsv[0], 1.0, 1.0])),
        Stroke::new(1.5, Color32::WHITE),
        egui::StrokeKind::Middle,
    );
    if hue.is_pointer_button_down_on() || hue.dragged() {
        if let Some(p) = hue.interact_pointer_pos() {
            hsv[0] = ((p.x - strip.left()) / w).clamp(0.0, 0.999);
        }
    }
}

// ---------------------------------------------------------------- drawing helpers

/// The ground behind a bar.
fn bar_fill(t: &Toolbar, floating: bool) -> Color32 {
    let base = if floating { theme::surface() } else { paper() };
    match t.background() {
        "none" => {
            if floating {
                base
            } else {
                Color32::TRANSPARENT
            }
        }
        "accent" => mix(base, blue(), 0.09),
        _ => {
            if floating {
                theme::surface()
            } else {
                nav()
            }
        }
    }
}
fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    let m = |x: u8, y: u8| (f32::from(x) * (1.0 - t) + f32::from(y) * t).round() as u8;
    Color32::from_rgb(m(a.r(), b.r()), m(a.g(), b.g()), m(a.b(), b.b()))
}

/// One toolbar button: an icon, an optional label and dropdown chevron,
/// with hover, pressed, on and disabled looks and an accessible name.
#[allow(clippy::too_many_arguments)]
fn tool_button(
    ui: &mut egui::Ui,
    m: &Metrics,
    icon: Icon,
    name: &str,
    label: Option<&str>,
    on: Option<bool>,
    enabled: bool,
    chevron: bool,
) -> egui::Response {
    let galley = label.map(|l| {
        ui.fonts(|f| {
            f.layout_no_wrap(
                l.to_owned(),
                egui::FontId::proportional(m.font),
                Color32::PLACEHOLDER,
            )
        })
    });
    let width = m.button
        + galley.as_ref().map_or(0.0, |g| g.size().x + 6.0)
        + if chevron { 10.0 } else { 0.0 };
    let (rect, response) = ui.allocate_exact_size(vec2(width, m.button), Sense::click());
    response.widget_info(|| match on {
        Some(on) => egui::WidgetInfo::selected(egui::WidgetType::Button, enabled, on, name),
        None => egui::WidgetInfo::labeled(egui::WidgetType::Button, enabled, name),
    });
    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        let pressed = enabled && response.is_pointer_button_down_on();
        let fill = if pressed {
            theme::rule_strong()
        } else if on == Some(true) {
            theme::selected()
        } else if enabled && response.hovered() {
            hover()
        } else {
            Color32::TRANSPARENT
        };
        if fill != Color32::TRANSPARENT {
            painter.rect_filled(rect.shrink(1.0), 6, fill);
        }
        if response.has_focus() {
            painter.rect_stroke(
                rect.expand(1.0),
                7,
                Stroke::new(1.5, theme::focus()),
                egui::StrokeKind::Outside,
            );
        }
        let color = if !enabled {
            muted().gamma_multiply(0.55)
        } else if on == Some(true) {
            blue()
        } else {
            ink()
        };
        let icon_rect = Rect::from_center_size(
            pos2(rect.left() + m.button / 2.0, rect.center().y),
            Vec2::splat(m.icon),
        );
        icons::paint(painter, icon, icon_rect, color);
        let mut x = rect.left() + m.button;
        if let Some(g) = galley {
            painter.galley(
                pos2(x - 2.0, rect.center().y - g.size().y / 2.0),
                g.clone(),
                color,
            );
            x += g.size().x + 6.0;
        }
        if chevron {
            let c = Rect::from_center_size(pos2(x + 2.0, rect.center().y + 1.0), Vec2::splat(9.0));
            icons::paint(painter, Icon::Chevron, c, muted());
        }
    }
    response
}

/// The width `tool_button` takes.
fn button_width(ui: &egui::Ui, m: &Metrics, label: Option<&str>, chevron: bool) -> f32 {
    let text = label.map_or(0.0, |l| {
        ui.fonts(|f| {
            f.layout_no_wrap(
                l.to_owned(),
                egui::FontId::proportional(m.font),
                Color32::PLACEHOLDER,
            )
            .size()
            .x + 6.0
        })
    });
    m.button + text + if chevron { 10.0 } else { 0.0 }
}

/// A row in a dropdown: an icon, a title and a muted detail; `name` is
/// its accessible name.
fn menu_row(
    ui: &mut egui::Ui,
    icon: Option<Icon>,
    name: &str,
    title: &str,
    detail: &str,
    title_size: f32,
) -> egui::Response {
    let enabled = true;
    let width = ui.available_width().max(180.0);
    let height = (title_size * 1.35 + 10.0).max(28.0);
    let (rect, response) = ui.allocate_exact_size(vec2(width, height), Sense::click());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, enabled, name));
    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        if enabled && response.hovered() {
            painter.rect_filled(rect, 5, hover());
        }
        let ink = if enabled { ink() } else { muted() };
        let mut x = rect.left() + 8.0;
        if let Some(icon) = icon {
            icons::paint(
                painter,
                icon,
                Rect::from_center_size(pos2(x + 8.0, rect.center().y), Vec2::splat(16.0)),
                ink,
            );
            x += 26.0;
        }
        painter.text(
            pos2(x, rect.center().y),
            egui::Align2::LEFT_CENTER,
            title,
            egui::FontId::proportional(title_size),
            ink,
        );
        if !detail.is_empty() {
            painter.text(
                pos2(rect.right() - 8.0, rect.center().y),
                egui::Align2::RIGHT_CENTER,
                detail,
                egui::FontId::proportional(12.0),
                muted(),
            );
        }
    }
    response
}

// ---------------------------------------------------------------- the app

impl NoteLabApp {
    /// Whether the editing toolbar feature is on.
    fn toolbar_feature(&self, ctx: &egui::Context) -> bool {
        super::shell_view::feature(ctx, FEATURE)
            && self.notebook_settings.settings.features.on(FEATURE)
    }
    fn toolbar_position(&self) -> &'static str {
        self.notebook_settings.settings.toolbar.position()
    }

    /// The shown items, rebuilt only when the settings' list changes.
    fn toolbar_slots(&mut self) -> Arc<Vec<Slot>> {
        let items = &self.notebook_settings.settings.toolbar.items;
        if let Some((cached, slots)) = &self.editing_toolbar.resolved {
            if cached == items {
                return slots.clone();
            }
        }
        let slots = Arc::new(resolve(&self.notebook_settings.settings.toolbar.items()));
        self.editing_toolbar.resolved = Some((items.clone(), slots.clone()));
        slots
    }

    /// Why each added palette command cannot run now (refreshed twice a
    /// second, and only when such buttons are shown).
    fn toolbar_availability(
        &mut self,
        ctx: &egui::Context,
        slots: &[Slot],
    ) -> Arc<Vec<(String, Option<&'static str>)>> {
        let any = slots.iter().any(|s| match s {
            Slot::Tool(t) => matches!(t.what, What::Palette(_)),
            Slot::Group { tools, .. } => tools.iter().any(|t| matches!(t.what, What::Palette(_))),
            Slot::Separator => false,
        });
        if !any {
            return Arc::default();
        }
        let now = ctx.input(|i| i.time);
        let key = (
            self.mode == Mode::Write,
            self.current.clone(),
            self.busy.is_some(),
        );
        if let Some((at, k, list)) = &self.editing_toolbar.availability {
            if *k == key && now - at < 0.5 {
                return list.clone();
            }
        }
        let listing = self.palette_listing(ctx);
        let list: Vec<(String, Option<&'static str>)> = listing
            .ids
            .into_iter()
            .zip(listing.entries.iter().map(|e| e.unavailable))
            .collect();
        let list = Arc::new(list);
        self.editing_toolbar.availability = Some((now, key, list.clone()));
        list
    }

    /// The effective shortcut text for a command id (custom ones too).
    fn toolbar_shortcut(&mut self, ctx: &egui::Context, tool: &Tool) -> String {
        if let Some(fixed) = fixed_shortcut(&tool.what) {
            return fixed.into();
        }
        let builtins = self.builtin_shortcuts(ctx);
        let bound = super::hotkeys::bindings(&builtins, &self.notebook_settings.settings.hotkeys);
        bound
            .iter()
            .find(|b| b.id == tool.id)
            .map(|b| {
                b.chords
                    .iter()
                    .map(|c| c.label())
                    .collect::<Vec<_>>()
                    .join("  ")
            })
            .unwrap_or_default()
    }

    /// The icon for a button now (colour buttons show the last colour).
    fn toolbar_icon(&self, what: &What) -> Icon {
        icon_with(
            what,
            self.editing_toolbar.last_text,
            self.editing_toolbar.last_ground,
        )
    }
}

/// The icon for a button in Settings (colours as built in).
pub(super) fn icon_for_page(what: &What) -> Icon {
    let s = State::default();
    icon_with(what, s.last_text, s.last_ground)
}

/// A button's icon, the colour buttons showing the colour used last.
fn icon_with(what: &What, last_text: [u8; 3], last_ground: Ground) -> Icon {
    {
        use Format as F;
        match what {
            What::Format(f) => match f {
                F::Bold => Icon::Bold,
                F::Italic => Icon::Italic,
                F::Strike => Icon::Strike,
                F::Highlight => Icon::Highlight(None),
                F::Code => Icon::Code,
                F::Heading(n) => Icon::Heading(*n),
                F::Bullet | F::CycleList => Icon::Bullet,
                F::Numbered => Icon::Numbered,
                F::Checklist | F::CycleChecklist => Icon::Task,
                F::Indent => Icon::Indent,
                F::Unindent => Icon::Outdent,
                F::Table => Icon::Table,
                F::CodeBlock => Icon::CodeBlock,
                F::Rule => Icon::Rule,
                F::Callout => Icon::Callout,
                F::ClearFormatting => Icon::Clear,
                F::Link => Icon::Link,
                F::Footnote => Icon::Footnote,
                F::Quote => Icon::Quote,
                F::Comment => Icon::Comment,
                F::InlineMath => Icon::Math,
                F::MathBlock => Icon::MathBlock,
                F::Mark(c) => Icon::Highlight(Some(c.fill())),
                F::LineUp | F::LineDown | F::DeleteLines => Icon::Command,
            },
            What::Act(a) => match a {
                Act::Undo => Icon::Undo,
                Act::Redo => Icon::Redo,
                Act::Brush => Icon::Brush,
                Act::Underline => Icon::Underline,
                Act::Superscript => Icon::Sup,
                Act::Subscript => Icon::Sub,
                Act::Wikilink => Icon::Wikilink,
                Act::Embed => Icon::Embed,
                Act::Align(Align::Left) => Icon::AlignLeft,
                Act::Align(Align::Center) => Icon::AlignCenter,
                Act::Align(Align::Right) => Icon::AlignRight,
                Act::Align(Align::Justify) => Icon::Justify,
                Act::TextColor(s) => Icon::TextColor(html_style::text_on_paper(s.rgb())),
                Act::RemoveTextColor => Icon::TextColor(Color32::TRANSPARENT),
                Act::RemoveBackground => Icon::Ground(Color32::TRANSPARENT),
                Act::Callout(_) | Act::Menu(Menu::Callout) => Icon::Callout,
                Act::Position => Icon::Command,
                Act::Menu(Menu::Headings) => Icon::Heading(0),
                Act::Menu(Menu::TextColor) => Icon::TextColor(html_style::text_on_paper(last_text)),
                Act::Menu(Menu::Background) => Icon::Ground(match last_ground {
                    Ground::Preset(c) => c.fill(),
                    Ground::Custom(rgb) => html_style::ground_under_ink(rgb),
                    Ground::Remove => theme::highlight_bg(),
                }),
            },
            What::Command(Command::Focus) => Icon::Focus,
            What::Command(Command::Source) => Icon::Source,
            What::Command(_) | What::Palette(_) => Icon::Command,
        }
    }
}

impl NoteLabApp {
    /// Whether a button can act now, and why not.
    fn toolbar_enabled(
        &self,
        tool: &Tool,
        multi: bool,
        availability: &[(String, Option<&'static str>)],
    ) -> Option<&'static str> {
        const ONE_CARET: &str = "Works at one caret at a time: press Esc to go back to one caret";
        match &tool.what {
            What::Palette(id) => match availability.iter().find(|(k, _)| k == id) {
                Some((_, why)) => *why,
                None => Some("This command is not available in this version or right now"),
            },
            What::Format(f) if multi && repeat_of(*f).is_none() => Some(ONE_CARET),
            What::Act(
                Act::Align(_)
                | Act::Callout(_)
                | Act::Wikilink
                | Act::Embed
                | Act::Menu(Menu::Callout),
            ) if multi => Some(ONE_CARET),
            _ => None,
        }
    }

    /// Whether a toggle button is on now (`None`: not a toggle).
    fn toolbar_on(&self, ctx: &egui::Context, tool: &Tool, editor: egui::Id) -> Option<bool> {
        match &tool.what {
            What::Act(Act::Brush) => Some(
                self.editing_toolbar
                    .brush
                    .as_ref()
                    .is_some_and(|b| b.editor == editor),
            ),
            What::Act(Act::Menu(m)) => Some(
                self.editing_toolbar
                    .menu
                    .as_ref()
                    .is_some_and(|o| o.editor == editor && o.kind == MenuKind::Builtin(*m)),
            ),
            What::Command(Command::Focus) => Some(self.focus),
            What::Command(Command::Source) => Some(super::markdown_style::source_mode(ctx)),
            _ => None,
        }
    }

    /// Remember a rect of a bar or dropdown drawn this pass.
    fn toolbar_rect(&mut self, ctx: &egui::Context, rect: Rect) {
        let pass = ctx.cumulative_pass_nr();
        let rects = &mut self.editing_toolbar.rects;
        rects.retain(|(p, _)| p + 2 >= pass);
        if rects.len() < 64 {
            rects.push((pass, rect));
        }
    }

    /// Queue a click for its editor (applied before that editor reads keys).
    fn toolbar_click(&mut self, ctx: &egui::Context, note: &str, editor: egui::Id, what: &What) {
        let click = match what {
            What::Format(f) => Click::Format(*f),
            What::Act(Act::TextColor(s)) => {
                self.editing_toolbar.last_text = s.rgb();
                Click::Text(Some(s.rgb()))
            }
            What::Act(Act::RemoveTextColor) => Click::Text(None),
            What::Act(Act::RemoveBackground) => Click::Ground(Ground::Remove),
            What::Act(a) => Click::Act(*a),
            What::Command(c) => Click::Command(*c),
            What::Palette(id) => Click::Palette(id.clone()),
        };
        self.toolbar_queue(ctx, note, editor, click);
    }
    fn toolbar_queue(&mut self, ctx: &egui::Context, note: &str, editor: egui::Id, click: Click) {
        if self.editing_toolbar.pending.len() < 16 {
            self.editing_toolbar.pending.push(Pending {
                note: note.to_owned(),
                editor,
                click,
                pass: ctx.cumulative_pass_nr(),
            });
        }
        ctx.request_repaint();
    }

    // ------------------------------------------------------------ hooks

    /// Before an editor reads keys (`edit_note`, `pane_editor`): note the
    /// editor with the keyboard, cancel the brush on Esc, and apply the
    /// clicks queued for this editor.
    pub(super) fn toolbar_before(&mut self, ctx: &egui::Context, id: &str, editor: egui::Id) {
        if !self.toolbar_feature(ctx) {
            self.editing_toolbar.brush = None;
            self.editing_toolbar.pending.clear();
            return;
        }
        let pass = ctx.cumulative_pass_nr();
        if ctx.memory(|m| m.has_focus(editor)) {
            let state = &mut self.editing_toolbar;
            state.focused.retain(|(p, _)| *p == pass);
            state.focused.push((pass, editor));
            state.last_editor = Some((id.to_owned(), editor, pass));
        }
        if self
            .editing_toolbar
            .brush
            .as_ref()
            .is_some_and(|b| b.editor == editor)
            && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
        {
            self.editing_toolbar.brush = None;
            ctx.memory_mut(|m| m.request_focus(editor));
        }
        if self.editing_toolbar.pending.is_empty() {
            return;
        }
        let pending = std::mem::take(&mut self.editing_toolbar.pending);
        let (mine, rest): (Vec<Pending>, Vec<Pending>) = pending
            .into_iter()
            .filter(|p| p.pass + 30 >= pass)
            .partition(|p| p.editor == editor && p.note == id);
        self.editing_toolbar.pending = rest;
        for p in mine {
            self.toolbar_apply(ctx, &p.note, p.editor, p.click);
        }
    }

    /// After an editor's text box: paint with an armed brush, and draw the
    /// Following or Floating bar.
    pub(super) fn toolbar_after(
        &mut self,
        ui: &mut egui::Ui,
        id: &str,
        editor: egui::Id,
        out: &egui::text_edit::TextEditOutput,
    ) {
        let ctx = ui.ctx().clone();
        if !self.toolbar_feature(&ctx) {
            return;
        }
        let pass = ctx.cumulative_pass_nr();
        // The brush paints the next selection made.
        if let Some(brush) = self.editing_toolbar.brush.clone() {
            if brush.editor == editor {
                if out.response.hovered() {
                    ctx.set_cursor_icon(egui::CursorIcon::Crosshair);
                }
                if let Some(r) = out.state.cursor.char_range() {
                    let (a, z) = (r.primary.index, r.secondary.index);
                    let sel = (a.min(z), a.max(z));
                    let selecting = ctx.input(|i| i.pointer.any_down() || i.modifiers.shift);
                    if sel.0 != sel.1 && sel != brush.from && !selecting {
                        self.editing_toolbar.brush = None;
                        self.toolbar_queue(&ctx, id, editor, Click::Paint(brush.styles));
                    }
                }
            }
        }
        match self.toolbar_position() {
            "following" => self.following_bar(ui, id, editor, out),
            "floating" => {
                let target = self.floating_target(&ctx);
                if target.as_ref().is_some_and(|(_, e)| *e == editor)
                    && self.editing_toolbar.float_drawn != pass
                {
                    self.editing_toolbar.float_drawn = pass;
                    self.floating_bar(&ctx, id, editor);
                }
            }
            _ => {}
        }
    }

    /// The editor the floating palette acts on: the one typed in last (if
    /// it is still drawn), else the current note's.
    fn floating_target(&self, ctx: &egui::Context) -> Option<(String, egui::Id)> {
        let pass = ctx.cumulative_pass_nr();
        match &self.editing_toolbar.last_editor {
            Some((note, editor, p)) if p + 2 >= pass && self.buffers.contains_key(note) => {
                Some((note.clone(), *editor))
            }
            _ => self
                .current
                .clone()
                .map(|c| (c.clone(), super::link_editor::editor_id(&c))),
        }
    }

    /// Top: a bar under the document bar (or atop a pane's editor), taking
    /// its own room.
    pub(super) fn toolbar_top(&mut self, ui: &mut egui::Ui, id: &str, editor: egui::Id) {
        let ctx = ui.ctx().clone();
        if self.toolbar_position() != "top" || !self.toolbar_feature(&ctx) {
            return;
        }
        let t = &self.notebook_settings.settings.toolbar;
        let fill = bar_fill(t, false);
        let width = ui.available_width();
        let shown = egui::Frame::NONE
            .fill(fill)
            .inner_margin(egui::Margin::symmetric(10, 4))
            .show(ui, |ui| {
                ui.set_width((width - 20.0).max(40.0));
                self.toolbar_bar(ui, id, editor, (width - 20.0).max(40.0));
            });
        let rect = shown.response.rect;
        ui.painter().hline(
            rect.x_range(),
            rect.bottom(),
            Stroke::new(1.0, theme::rule()),
        );
        self.toolbar_rect(&ctx, rect);
    }

    /// Following: beside the selection (or the caret, when chosen), above
    /// it when there is room, never over it.
    fn following_bar(
        &mut self,
        ui: &mut egui::Ui,
        id: &str,
        editor: egui::Id,
        out: &egui::text_edit::TextEditOutput,
    ) {
        let ctx = ui.ctx().clone();
        let area = egui::Id::new(("editing_toolbar_following", editor));
        let last = ctx.memory(|m| m.area_rect(area));
        let near = last.is_some_and(|r| {
            ctx.input(|i| {
                i.pointer
                    .hover_pos()
                    .is_some_and(|p| r.expand(6.0).contains(p))
            })
        });
        let menu_here = self
            .editing_toolbar
            .menu
            .as_ref()
            .is_some_and(|m| m.editor == editor);
        let focused = ctx.memory(|m| m.has_focus(editor));
        if !(focused || near || menu_here) || out.response.dragged() {
            return;
        }
        let Some(r) = out.state.cursor.char_range() else {
            return;
        };
        let (a, z) = (
            r.primary.index.min(r.secondary.index),
            r.primary.index.max(r.secondary.index),
        );
        if a == z && !self.notebook_settings.settings.toolbar.follow_caret {
            return;
        }
        let at = |c: usize| {
            out.galley
                .pos_from_ccursor(CCursor::new(c))
                .translate(out.galley_pos.to_vec2())
        };
        let (start, end) = (at(a), at(z));
        let selection = start.union(end);
        let clip = ui.clip_rect();
        if !clip.intersects(selection) {
            return;
        }
        // Compact beside the text: the rest goes under ».
        let max = clip.width().clamp(160.0, 470.0);
        let m = metrics(&self.notebook_settings.settings.toolbar);
        let size = last.map_or(
            vec2(max.min(16.0 * (m.button + 2.0)), m.button + 10.0),
            |r| r.size(),
        );
        let bounds = clip.intersect(ctx.screen_rect()).shrink(4.0);
        let pos = place_following(selection, start.left(), size, bounds, 8.0);
        let fill = bar_fill(&self.notebook_settings.settings.toolbar, true);
        let shown = egui::Area::new(area)
            .order(egui::Order::Foreground)
            .fixed_pos(pos)
            .show(&ctx, |ui| {
                egui::Frame::popup(ui.style())
                    .fill(fill)
                    .stroke(Stroke::new(1.0, theme::popup_border()))
                    .corner_radius(8)
                    .inner_margin(egui::Margin::symmetric(4, 4))
                    .show(ui, |ui| self.toolbar_bar(ui, id, editor, max))
            });
        self.toolbar_rect(&ctx, shown.response.rect);
    }

    /// Floating: a palette with a grip, dragged anywhere; where it is left
    /// is saved.
    fn floating_bar(&mut self, ctx: &egui::Context, id: &str, editor: egui::Id) {
        let area = egui::Id::new("editing_toolbar_floating");
        let screen = ctx.screen_rect();
        let size = ctx
            .memory(|m| m.area_rect(area))
            .map_or(vec2(480.0, 40.0), |r| r.size());
        let saved = self.notebook_settings.settings.toolbar.floating;
        let wanted = self
            .editing_toolbar
            .float_pos
            .or(saved.map(|[x, y]| pos2(x, y)))
            .unwrap_or(pos2(screen.right() - size.x - 24.0, 96.0));
        let pos = pos2(
            wanted
                .x
                .clamp(screen.left(), (screen.right() - size.x).max(screen.left())),
            wanted
                .y
                .clamp(screen.top(), (screen.bottom() - size.y).max(screen.top())),
        );
        let fill = bar_fill(&self.notebook_settings.settings.toolbar, true);
        let m = metrics(&self.notebook_settings.settings.toolbar);
        let mut moved = None;
        let mut released = false;
        let shown = egui::Area::new(area)
            .order(egui::Order::Foreground)
            .fixed_pos(pos)
            .show(ctx, |ui| {
                egui::Frame::popup(ui.style())
                    .fill(fill)
                    .stroke(Stroke::new(1.0, theme::popup_border()))
                    .corner_radius(9)
                    .inner_margin(egui::Margin::symmetric(4, 4))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 2.0;
                            let (r, grip) =
                                ui.allocate_exact_size(vec2(14.0, m.button), Sense::drag());
                            grip.widget_info(|| {
                                egui::WidgetInfo::labeled(
                                    egui::WidgetType::Button,
                                    true,
                                    "Move the toolbar",
                                )
                            });
                            if grip.hovered() || grip.dragged() {
                                ctx.set_cursor_icon(egui::CursorIcon::Grab);
                            }
                            icons::paint(
                                ui.painter(),
                                Icon::Grip,
                                Rect::from_center_size(r.center(), vec2(12.0, 16.0)),
                                muted(),
                            );
                            if grip.dragged() {
                                moved = Some(grip.drag_delta());
                            }
                            released = grip.drag_stopped();
                            self.toolbar_bar(
                                ui,
                                id,
                                editor,
                                (screen.width() - 80.0).clamp(160.0, 720.0),
                            );
                        });
                    });
            });
        self.toolbar_rect(ctx, shown.response.rect);
        if let Some(d) = moved {
            self.editing_toolbar.float_pos = Some(pos + d);
            ctx.request_repaint();
        }
        if released {
            let at = self.editing_toolbar.float_pos.unwrap_or(pos);
            let mut next = self.notebook_settings.settings.clone();
            next.toolbar.floating = Some([at.x.round(), at.y.round()]);
            next.toolbar.touch();
            self.change_settings(ctx, next);
        }
    }

    /// The buttons of one bar, for one editor, in at most `max_width`.
    fn toolbar_bar(&mut self, ui: &mut egui::Ui, id: &str, editor: egui::Id, max_width: f32) {
        let ctx = ui.ctx().clone();
        let slots = self.toolbar_slots();
        let availability = self.toolbar_availability(&ctx, &slots);
        let multi = super::multi::load_in(&ctx, id, editor).is_some();
        let t = &self.notebook_settings.settings.toolbar;
        let m = metrics(t);
        let wrap = t.rows() == "wrap";
        let label = |s: &str| m.labels.then(|| s.to_owned());
        let width_of = |ui: &egui::Ui, slot: &Slot| match slot {
            Slot::Separator => 9.0,
            Slot::Tool(tool) => {
                let menu = matches!(tool.what, What::Act(Act::Menu(_)));
                button_width(ui, &m, label(&tool.title).as_deref(), menu) + 2.0
            }
            Slot::Group { name, .. } => button_width(ui, &m, label(name).as_deref(), true) + 2.0,
        };
        // One row: as many as fit, the rest under » (indexes, no copies).
        let (shown, rest) = if wrap {
            (slots.len(), slots.len())
        } else {
            let widths: Vec<f32> = slots.iter().map(|s| width_of(ui, s)).collect();
            let total: f32 = widths.iter().sum();
            if total <= max_width {
                (slots.len(), slots.len())
            } else {
                let more = m.button + 4.0;
                let mut used = 0.0;
                let mut k = 0;
                while k < slots.len() && used + widths[k] + more <= max_width {
                    used += widths[k];
                    k += 1;
                }
                let mut end = k;
                while end > 0 && matches!(slots[end - 1], Slot::Separator) {
                    end -= 1;
                }
                let mut start = k;
                while start < slots.len() && matches!(slots[start], Slot::Separator) {
                    start += 1;
                }
                (end, start)
            }
        };
        let draw = |this: &mut Self, ui: &mut egui::Ui| {
            ui.spacing_mut().item_spacing = vec2(2.0, 2.0);
            for slot in &slots[..shown] {
                this.toolbar_slot(ui, id, editor, slot, &m, multi, &availability);
            }
            if rest < slots.len() {
                let open =
                    this.editing_toolbar.menu.as_ref().is_some_and(|o| {
                        o.editor == editor && matches!(o.kind, MenuKind::Overflow(_))
                    });
                let r = tool_button(
                    ui,
                    &m,
                    Icon::More,
                    "More tools",
                    None,
                    Some(open),
                    true,
                    false,
                );
                if r.hovered() {
                    let _ = r.clone().on_hover_text("More tools");
                }
                if r.clicked() {
                    let hidden = MenuKind::Overflow(slots[rest..].to_vec());
                    this.toolbar_toggle_menu(&ctx, id, editor, hidden, r.rect);
                }
            }
        };
        if wrap {
            ui.allocate_ui_with_layout(
                vec2(max_width, m.button),
                egui::Layout::left_to_right(egui::Align::Center).with_main_wrap(true),
                |ui| draw(self, ui),
            );
        } else {
            ui.horizontal(|ui| draw(self, ui));
        }
        self.toolbar_menu(&ctx, editor);
    }

    #[allow(clippy::too_many_arguments)]
    fn toolbar_slot(
        &mut self,
        ui: &mut egui::Ui,
        id: &str,
        editor: egui::Id,
        slot: &Slot,
        m: &Metrics,
        multi: bool,
        availability: &[(String, Option<&'static str>)],
    ) {
        let ctx = ui.ctx().clone();
        match slot {
            Slot::Separator => {
                let (r, _) = ui.allocate_exact_size(vec2(9.0, m.button), Sense::hover());
                ui.painter().vline(
                    r.center().x,
                    r.y_range().shrink(m.button * 0.22),
                    Stroke::new(1.0, theme::rule_strong()),
                );
            }
            Slot::Tool(tool) => {
                let why = self.toolbar_enabled(tool, multi, availability);
                let on = self.toolbar_on(&ctx, tool, editor);
                let menu = match tool.what {
                    What::Act(Act::Menu(menu)) => Some(menu),
                    _ => None,
                };
                let icon = self.toolbar_icon(&tool.what);
                let label = m.labels.then_some(tool.title.as_str());
                let r = tool_button(
                    ui,
                    m,
                    icon,
                    &tool.title,
                    label,
                    on,
                    why.is_none(),
                    menu.is_some(),
                );
                if r.hovered() {
                    let tip = match why {
                        Some(why) => format!("{} — {why}", tool.title),
                        None => {
                            let keys = self.toolbar_shortcut(&ctx, tool);
                            let title = match &tool.what {
                                What::Command(Command::Source) => {
                                    if super::markdown_style::source_mode(&ctx) {
                                        "Use Live Preview".to_owned()
                                    } else {
                                        "Show Markdown source".to_owned()
                                    }
                                }
                                _ => tool.title.clone(),
                            };
                            if keys.is_empty() {
                                title
                            } else {
                                format!("{title}   {keys}")
                            }
                        }
                    };
                    let _ = r.clone().on_hover_text(tip);
                }
                if r.clicked() {
                    match (why, menu) {
                        (Some(why), _) => self.notice = Some(format!("{}: {why}.", tool.title)),
                        (None, Some(menu)) => self.toolbar_toggle_menu(
                            &ctx,
                            id,
                            editor,
                            MenuKind::Builtin(menu),
                            r.rect,
                        ),
                        (None, None) => self.toolbar_click(&ctx, id, editor, &tool.what),
                    }
                }
            }
            Slot::Group { name, tools } => {
                let icon = tools
                    .first()
                    .map_or(Icon::Command, |t| self.toolbar_icon(&t.what));
                let open = self.editing_toolbar.menu.as_ref().is_some_and(|o| {
                    o.editor == editor && o.kind == MenuKind::Group(name.clone(), Vec::new())
                });
                let label = m.labels.then_some(name.as_str());
                let r = tool_button(ui, m, icon, name, label, Some(open), true, true);
                if r.hovered() {
                    let _ = r.clone().on_hover_text(name.as_str());
                }
                if r.clicked() {
                    self.toolbar_toggle_menu(
                        &ctx,
                        id,
                        editor,
                        MenuKind::Group(name.clone(), tools.clone()),
                        r.rect,
                    );
                }
            }
        }
    }

    fn toolbar_toggle_menu(
        &mut self,
        ctx: &egui::Context,
        id: &str,
        editor: egui::Id,
        kind: MenuKind,
        anchor: Rect,
    ) {
        if self
            .editing_toolbar
            .menu
            .as_ref()
            .is_some_and(|o| o.editor == editor && o.kind == kind)
        {
            self.editing_toolbar.menu = None;
            return;
        }
        // Shortcut text for the rows, looked up once.
        let rows: Vec<Tool> = match &kind {
            MenuKind::Builtin(Menu::Headings) => (1..=6)
                .chain([0])
                .map(|n| {
                    let what = What::Format(Format::Heading(n));
                    Tool {
                        id: command_id(Command::Format(Format::Heading(n))),
                        title: title_of(&what),
                        what,
                    }
                })
                .collect(),
            MenuKind::Group(_, tools) => tools.clone(),
            MenuKind::Overflow(slots) => slots
                .iter()
                .filter_map(|s| match s {
                    Slot::Tool(t) => Some(t.clone()),
                    _ => None,
                })
                .collect(),
            _ => Vec::new(),
        };
        let shortcuts = rows
            .iter()
            .map(|t| (t.id.clone(), self.toolbar_shortcut(ctx, t)))
            .collect();
        self.editing_toolbar.menu = Some(OpenMenu {
            kind,
            note: id.to_owned(),
            editor,
            anchor,
            drawn: ctx.cumulative_pass_nr(),
            shortcuts,
        });
    }

    /// The open dropdown of the bar just drawn for `editor`.
    fn toolbar_menu(&mut self, ctx: &egui::Context, editor: egui::Id) {
        let Some(open) = self.editing_toolbar.menu.as_mut() else {
            return;
        };
        if open.editor != editor {
            return;
        }
        let pass = ctx.cumulative_pass_nr();
        open.drawn = pass;
        let area = egui::Id::new("editing_toolbar_menu");
        // Esc, or a press outside it and its button, closes it.
        let last = ctx.memory(|m| m.area_rect(area));
        let pressed = ctx.input(|i| {
            i.pointer
                .any_pressed()
                .then(|| i.pointer.interact_pos())
                .flatten()
        });
        let outside = pressed
            .is_some_and(|p| !open.anchor.contains(p) && !last.is_some_and(|r| r.contains(p)));
        if outside || ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
            self.editing_toolbar.menu = None;
            ctx.memory_mut(|m| m.request_focus(editor));
            return;
        }
        let kind = open.kind.clone();
        let note = open.note.clone();
        let anchor = open.anchor;
        let shortcuts = open.shortcuts.clone();
        let screen = ctx.screen_rect();
        let below = anchor.bottom() + 4.0;
        let height = last.map_or(260.0, |r| r.height());
        let y = if below + height > screen.bottom() - 4.0 {
            (anchor.top() - 4.0 - height).max(screen.top() + 4.0)
        } else {
            below
        };
        let width = last.map_or(220.0, |r| r.width());
        let x = anchor
            .left()
            .clamp(screen.left() + 4.0, (screen.right() - width - 4.0).max(4.0));
        let mut chosen: Option<Click> = None;
        let mut switch: Option<MenuKind> = None;
        let shown = egui::Area::new(area)
            .order(egui::Order::Tooltip)
            .fixed_pos(pos2(x, y))
            .show(ctx, |ui| {
                egui::Frame::popup(ui.style())
                    .fill(theme::surface())
                    .stroke(Stroke::new(1.0, theme::popup_border()))
                    .corner_radius(8)
                    .inner_margin(egui::Margin::same(6))
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing = vec2(2.0, 2.0);
                        let keys = |id: &str| {
                            shortcuts
                                .iter()
                                .find(|(k, _)| k == id)
                                .map(|(_, s)| s.clone())
                                .unwrap_or_default()
                        };
                        match &kind {
                            MenuKind::Builtin(Menu::Headings) => {
                                ui.set_width(220.0);
                                for n in (1..=6u8).chain([0]) {
                                    let what = What::Format(Format::Heading(n));
                                    let id = command_id(Command::Format(Format::Heading(n)));
                                    let size = if n == 0 {
                                        14.0
                                    } else {
                                        21.0 - 1.4 * f32::from(n)
                                    };
                                    let title = title_of(&what);
                                    if menu_row(ui, None, &title, &title, &keys(&id), size)
                                        .clicked()
                                    {
                                        chosen = Some(Click::Format(Format::Heading(n)));
                                    }
                                }
                            }
                            MenuKind::Builtin(Menu::TextColor) => {
                                chosen = self.color_menu(ui, false);
                            }
                            MenuKind::Builtin(Menu::Background) => {
                                chosen = self.color_menu(ui, true);
                            }
                            MenuKind::Builtin(Menu::Callout) => {
                                ui.set_width(200.0);
                                for k in KINDS {
                                    let name = format!("Callout: {}", k.title());
                                    let r = menu_row(ui, None, &name, k.title(), "", 14.0);
                                    let dot = pos2(r.rect.right() - 16.0, r.rect.center().y);
                                    ui.painter().circle_filled(
                                        dot,
                                        4.5,
                                        super::reader::callout_color(k.word()),
                                    );
                                    if r.clicked() {
                                        chosen = Some(Click::Act(Act::Callout(k)));
                                    }
                                }
                            }
                            MenuKind::Group(_, tools) => {
                                ui.set_width(230.0);
                                for t in tools {
                                    let icon = self.toolbar_icon(&t.what);
                                    if menu_row(
                                        ui,
                                        Some(icon),
                                        &t.title,
                                        &t.title,
                                        &keys(&t.id),
                                        14.0,
                                    )
                                    .clicked()
                                    {
                                        chosen = Some(self.click_of(&t.what));
                                    }
                                }
                            }
                            MenuKind::Overflow(slots) => {
                                ui.set_width(240.0);
                                for slot in slots {
                                    match slot {
                                        Slot::Separator => {
                                            ui.add_space(2.0);
                                            let (r, _) = ui.allocate_exact_size(
                                                vec2(ui.available_width(), 1.0),
                                                Sense::hover(),
                                            );
                                            ui.painter().hline(
                                                r.x_range(),
                                                r.center().y,
                                                Stroke::new(1.0, theme::popup_rule()),
                                            );
                                            ui.add_space(2.0);
                                        }
                                        Slot::Tool(t) => {
                                            let icon = self.toolbar_icon(&t.what);
                                            if let What::Act(Act::Menu(menu)) = t.what {
                                                if menu_row(
                                                    ui,
                                                    Some(icon),
                                                    &t.title,
                                                    &t.title,
                                                    "›",
                                                    14.0,
                                                )
                                                .clicked()
                                                {
                                                    switch = Some(MenuKind::Builtin(menu));
                                                }
                                            } else if menu_row(
                                                ui,
                                                Some(icon),
                                                &t.title,
                                                &t.title,
                                                &keys(&t.id),
                                                14.0,
                                            )
                                            .clicked()
                                            {
                                                chosen = Some(self.click_of(&t.what));
                                            }
                                        }
                                        Slot::Group { name, tools } => {
                                            let icon = tools.first().map_or(Icon::Command, |t| {
                                                self.toolbar_icon(&t.what)
                                            });
                                            if menu_row(ui, Some(icon), name, name, "›", 14.0)
                                                .clicked()
                                            {
                                                switch = Some(MenuKind::Group(
                                                    name.clone(),
                                                    tools.clone(),
                                                ));
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    });
            });
        self.toolbar_rect(ctx, shown.response.rect);
        if let Some(kind) = switch {
            if let Some(open) = self.editing_toolbar.menu.as_mut() {
                open.kind = kind;
            }
            return;
        }
        if let Some(click) = chosen {
            if let Click::Text(Some(rgb)) = &click {
                self.editing_toolbar.last_text = *rgb;
            }
            if let Click::Ground(g) = &click {
                if *g != Ground::Remove {
                    self.editing_toolbar.last_ground = *g;
                }
            }
            self.editing_toolbar.menu = None;
            self.toolbar_queue(ctx, &note, editor, click);
        }
    }

    fn click_of(&self, what: &What) -> Click {
        match what {
            What::Format(f) => Click::Format(*f),
            What::Act(Act::TextColor(s)) => Click::Text(Some(s.rgb())),
            What::Act(Act::RemoveTextColor) => Click::Text(None),
            What::Act(Act::RemoveBackground) => Click::Ground(Ground::Remove),
            What::Act(a) => Click::Act(*a),
            What::Command(c) => Click::Command(*c),
            What::Palette(id) => Click::Palette(id.clone()),
        }
    }

    /// The text or background colour dropdown: preset swatches, a custom
    /// colour and "Remove".
    fn color_menu(&mut self, ui: &mut egui::Ui, ground: bool) -> Option<Click> {
        let mut chosen = None;
        ui.set_width(232.0);
        ui.label(
            RichText::new(if ground {
                "Background colour"
            } else {
                "Text colour"
            })
            .size(12.0)
            .color(muted()),
        );
        ui.add_space(2.0);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(4.0, 4.0);
            if ground {
                for c in super::highlight::COLORS {
                    let name = format!(
                        "Background colour: {}",
                        super::highlight::Color::title(c).trim_end_matches(" highlight")
                    );
                    let r = swatch(ui, &name, c.fill(), None);
                    if r.clicked() {
                        chosen = Some(Click::Ground(Ground::Preset(c)));
                    }
                }
            } else {
                for s in SWATCHES {
                    let name = format!("Text colour: {}", s.title());
                    let r = swatch(
                        ui,
                        &name,
                        theme::surface(),
                        Some(html_style::text_on_paper(s.rgb())),
                    );
                    if r.clicked() {
                        chosen = Some(Click::Text(Some(s.rgb())));
                    }
                }
            }
        });
        ui.add_space(6.0);
        ui.label(RichText::new("Custom colour").size(12.0).color(muted()));
        let k = usize::from(ground);
        let state = &mut self.editing_toolbar;
        picker(ui, &mut state.custom[k], ground);
        let picked = hsv_rgb(state.custom[k]);
        ui.add_space(2.0);
        ui.horizontal(|ui| {
            let apply = if ground {
                "Apply custom background colour"
            } else {
                "Apply custom text colour"
            };
            let (r, _) = ui.allocate_exact_size(vec2(22.0, 22.0), Sense::hover());
            ui.painter().rect_filled(r, 5, html_style::color32(picked));
            ui.painter().rect_stroke(
                r,
                5,
                Stroke::new(1.0, theme::rule_strong()),
                egui::StrokeKind::Inside,
            );
            // The colour as `#rrggbb`, typed or shown.
            let hex = &mut state.hex[k];
            let field = ui.add(
                egui::TextEdit::singleline(hex)
                    .font(egui::FontId::monospace(12.5))
                    .desired_width(70.0)
                    .char_limit(7),
            );
            field.widget_info(|| {
                egui::WidgetInfo::labeled(egui::WidgetType::TextEdit, true, "Hex colour")
            });
            if field.changed() {
                if let Some(rgb) = crate::settings_shell::parse_hex(hex) {
                    state.custom[k] = rgb_hsv(rgb);
                }
            }
            if !field.has_focus() {
                *hex = html_style::hex(hsv_rgb(state.custom[k]));
            }
            let b = ui.add(chrome::Action::new("Use this colour").small());
            b.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, apply));
            if b.clicked() {
                chosen = Some(if ground {
                    Click::Ground(Ground::Custom(picked))
                } else {
                    Click::Text(Some(picked))
                });
            }
        });
        ui.add_space(4.0);
        let remove = if ground {
            "Remove background colour"
        } else {
            "Remove text colour"
        };
        let r = menu_row(ui, Some(Icon::Clear), remove, remove, "", 13.5);
        if r.clicked() {
            chosen = Some(if ground {
                Click::Ground(Ground::Remove)
            } else {
                Click::Text(None)
            });
        }
        chosen
    }

    // ------------------------------------------------------------ applying

    fn toolbar_apply(&mut self, ctx: &egui::Context, note: &str, editor: egui::Id, click: Click) {
        match click {
            Click::Format(f) => {
                let title = title_of(&What::Format(f));
                self.toolbar_change(ctx, note, editor, &title, repeat_of(f), |text, sel| {
                    super::format::apply(text, sel, f)
                });
            }
            Click::Text(color) => {
                self.toolbar_change(
                    ctx,
                    note,
                    editor,
                    "Text colour",
                    Some(false),
                    |text, sel| Some(te::text_color(text, sel, color)),
                );
            }
            Click::Ground(g) => {
                self.toolbar_change(
                    ctx,
                    note,
                    editor,
                    "Background colour",
                    Some(false),
                    |text, sel| Some(te::background(text, sel, g)),
                );
            }
            Click::Paint(styles) => {
                self.toolbar_change(
                    ctx,
                    note,
                    editor,
                    "Format brush",
                    Some(false),
                    |text, sel| Some(te::paint(text, sel, &styles)),
                );
            }
            Click::Act(act) => self.toolbar_act(ctx, note, editor, act),
            Click::Command(c) => self.run_command(ctx, c),
            Click::Palette(id) => self.run_palette_id(ctx, &id),
        }
    }

    fn toolbar_act(&mut self, ctx: &egui::Context, note: &str, editor: egui::Id, act: Act) {
        let title = title_of(&What::Act(act));
        match act {
            Act::Undo => self.toolbar_undo(ctx, note, editor, false),
            Act::Redo => self.toolbar_undo(ctx, note, editor, true),
            Act::Brush => self.toolbar_brush(ctx, note, editor),
            Act::Underline | Act::Superscript | Act::Subscript => {
                let tag = match act {
                    Act::Underline => "u",
                    Act::Superscript => "sup",
                    _ => "sub",
                };
                self.toolbar_change(ctx, note, editor, &title, Some(false), |text, sel| {
                    Some(te::tag_pair(text, sel, tag))
                });
            }
            Act::Wikilink | Act::Embed => {
                self.toolbar_change(ctx, note, editor, &title, None, |text, sel| {
                    Some(te::wikilink(text, sel, act == Act::Embed))
                });
            }
            Act::Align(a) => {
                let why = std::cell::Cell::new(None);
                self.toolbar_change(ctx, note, editor, &title, None, |text, sel| {
                    te::align(text, sel, a).map_err(|e| why.set(Some(e))).ok()
                });
                if let Some(why) = why.take() {
                    self.notice = Some(why.into());
                }
            }
            Act::TextColor(s) => self.toolbar_apply(ctx, note, editor, Click::Text(Some(s.rgb()))),
            Act::RemoveTextColor => self.toolbar_apply(ctx, note, editor, Click::Text(None)),
            Act::RemoveBackground => {
                self.toolbar_apply(ctx, note, editor, Click::Ground(Ground::Remove))
            }
            Act::Callout(k) => {
                self.toolbar_change(ctx, note, editor, &title, None, |text, sel| {
                    Some(te::callout(text, sel, k.word()))
                });
            }
            Act::Position => self.editing_toolbar.position_dialog = true,
            Act::Menu(_) => {}
        }
    }

    /// One undoable change at the editor's selection, repeated at each ⌘D
    /// selection when `repeat` allows (`Some(lines)`), else explained.
    fn toolbar_change(
        &mut self,
        ctx: &egui::Context,
        note: &str,
        editor: egui::Id,
        title: &str,
        repeat: Option<bool>,
        change: impl Fn(&str, (usize, usize)) -> Option<Edit>,
    ) -> bool {
        let Some(text) = self.buffers.get(note).map(|b| b.text.clone()) else {
            return false;
        };
        let Some(sel) = egui::text_edit::TextEditState::load(ctx, editor)
            .and_then(|s| s.cursor.char_range())
            .map(|r| {
                let (a, z) = (r.secondary.index, r.primary.index);
                (a.min(z), a.max(z))
            })
        else {
            self.notice = Some("Click in the note first, then choose a tool.".into());
            ctx.memory_mut(|m| m.request_focus(editor));
            return false;
        };
        if let Some(m) = super::multi::load_in(ctx, note, editor) {
            let Some(lines) = repeat else {
                self.notice = Some(format!(
                    "{title} works at one caret at a time. Press Esc to go back to one caret, then try again."
                ));
                return false;
            };
            let Some((edit, extras)) = te::each(&text, sel, &m.extra, lines, &change) else {
                return false;
            };
            let done = self.apply_edit_in(ctx, note, editor, edit);
            if done {
                super::multi::set_selections(ctx, note, editor, extras);
            }
            return done;
        }
        match change(&text, sel) {
            Some(edit) => self.apply_edit_in(ctx, note, editor, edit),
            None => {
                ctx.memory_mut(|m| m.request_focus(editor));
                false
            }
        }
    }

    /// Undo or redo in the editor's own history, as ⌘Z and ⇧⌘Z do.
    fn toolbar_undo(&mut self, ctx: &egui::Context, note: &str, editor: egui::Id, redo: bool) {
        let mut state = egui::text_edit::TextEditState::load(ctx, editor).unwrap_or_default();
        let Some(b) = self.buffers.get_mut(note) else {
            return;
        };
        let cursor = state
            .cursor
            .char_range()
            .unwrap_or(CCursorRange::one(CCursor::new(0)));
        let mut undoer = state.undoer();
        let current = (cursor, b.text.clone());
        let restored = if redo {
            undoer.redo(&current).cloned()
        } else {
            undoer.undo(&current).cloned()
        };
        ctx.memory_mut(|m| m.request_focus(editor));
        let Some((range, text)) = restored else {
            self.notice = Some(if redo {
                "Nothing to redo.".into()
            } else {
                "Nothing to undo.".into()
            });
            return;
        };
        b.text = text;
        if !b.conflict {
            b.error = None;
        }
        state.set_undoer(undoer);
        state.cursor.set_char_range(Some(range));
        state.store(ctx, editor);
        super::multi::set_selections(ctx, note, editor, Vec::new());
        self.last_edit = Instant::now();
        self.editor_activity = self.editor_activity.wrapping_add(1);
        self.reader_cache = None;
        self.link_editor = Default::default();
        ctx.request_repaint();
    }

    /// Arm the format brush with the formatting at the selection (or turn
    /// it off again).
    fn toolbar_brush(&mut self, ctx: &egui::Context, note: &str, editor: egui::Id) {
        if self
            .editing_toolbar
            .brush
            .as_ref()
            .is_some_and(|b| b.editor == editor)
        {
            self.editing_toolbar.brush = None;
            return;
        }
        let Some(text) = self.buffers.get(note).map(|b| b.text.clone()) else {
            return;
        };
        let sel = egui::text_edit::TextEditState::load(ctx, editor)
            .and_then(|s| s.cursor.char_range())
            .map(|r| {
                let (a, z) = (r.secondary.index, r.primary.index);
                (a.min(z), a.max(z))
            });
        ctx.memory_mut(|m| m.request_focus(editor));
        let Some(sel) = sel else {
            self.notice =
                Some("Click in formatted text first, then choose the format brush.".into());
            return;
        };
        let styles = te::capture(&text, sel);
        if styles.is_empty() {
            self.notice = Some(
                "The caret is not in formatted text. Put it in bold, coloured or other formatted text, then choose the format brush.".into(),
            );
            return;
        }
        self.editing_toolbar.brush = Some(Brush {
            editor,
            styles,
            from: sel,
        });
    }

    /// Run a palette command by its id (added commands).
    fn run_palette_id(&mut self, ctx: &egui::Context, id: &str) {
        let listing = self.palette_listing(ctx);
        let Some(k) = listing.ids.iter().position(|i| i == id) else {
            self.notice = Some("That command is not available in this version.".into());
            return;
        };
        let entry = &listing.entries[k];
        match entry.unavailable {
            None => {
                let command = entry.command;
                self.run_command(ctx, command);
            }
            Some(why) => self.notice = Some(format!("{}: {why}.", entry.title)),
        }
    }

    // ------------------------------------------------------------ palette

    /// The toolbar's palette commands.
    pub(super) fn toolbar_entries(&self, _ctx: &egui::Context) -> Vec<Entry> {
        let no_note = self.current.is_none().then_some("Open a note first");
        let writing = no_note
            .or(self
                .busy
                .is_some()
                .then_some("Wait for the current operation to finish"))
            .or((self.mode != Mode::Write).then_some("Switch to Write view to format"));
        let entry = |act: Act, title: String, unavailable| Entry {
            command: Command::Toolbar(act),
            title,
            shortcut: "",
            unavailable,
        };
        let mut out = vec![
            entry(Act::Position, title_of(&What::Act(Act::Position)), None),
            entry(Act::Brush, "Format brush: copy formatting".into(), writing),
            entry(Act::Underline, "Underline".into(), writing),
            entry(Act::Superscript, "Superscript".into(), writing),
            entry(Act::Subscript, "Subscript".into(), writing),
            entry(Act::Wikilink, "Insert wikilink".into(), writing),
            entry(Act::Embed, "Embed a note or file (![[…]])".into(), writing),
            entry(Act::RemoveTextColor, "Remove text colour".into(), writing),
            entry(
                Act::RemoveBackground,
                "Remove background colour".into(),
                writing,
            ),
        ];
        for a in html_style::ALIGNS {
            out.push(entry(
                Act::Align(a),
                title_of(&What::Act(Act::Align(a))),
                writing,
            ));
        }
        for s in SWATCHES {
            out.push(entry(
                Act::TextColor(s),
                title_of(&What::Act(Act::TextColor(s))),
                writing,
            ));
        }
        for k in KINDS {
            out.push(entry(
                Act::Callout(k),
                format!("Insert callout: {}", k.title()),
                writing,
            ));
        }
        out
    }

    /// A toolbar command from the palette or a shortcut: it acts on the
    /// editor typed in last.
    pub(super) fn run_toolbar(&mut self, ctx: &egui::Context, act: Act) {
        if act == Act::Position {
            self.editing_toolbar.position_dialog = true;
            return;
        }
        let Some((note, editor)) = self.floating_target(ctx) else {
            return;
        };
        self.toolbar_act(ctx, &note, editor, act);
    }

    /// Each frame: the position chooser, and dropdowns whose bar is gone.
    pub(super) fn toolbar_dialogs(&mut self, ctx: &egui::Context) {
        let pass = ctx.cumulative_pass_nr();
        if self
            .editing_toolbar
            .menu
            .as_ref()
            .is_some_and(|m| m.drawn + 1 < pass)
            || self.mode != Mode::Write
        {
            self.editing_toolbar.menu = None;
        }
        if !self.editing_toolbar.position_dialog {
            return;
        }
        let mut open = true;
        let mut chosen = None;
        let now = self.toolbar_position();
        let mut caret = self.notebook_settings.settings.toolbar.follow_caret;
        let caret_was = caret;
        chrome::dialog(
            ctx,
            "toolbar_position",
            "Editing toolbar position",
            420.0,
            chrome::Place::Top((ctx.screen_rect().height() * 0.14).clamp(40.0, 120.0)),
            Some(&mut open),
            |ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                for (word, title, detail) in [
                    ("top", "Top", "A bar under the document bar."),
                    ("following", "Following", "Beside the text you select."),
                    ("floating", "Floating", "A palette you drag anywhere."),
                    (
                        "off",
                        "Off",
                        "No toolbar; its commands stay in the palette.",
                    ),
                ] {
                    if chrome::list_row(ui, now == word, title, detail).clicked() {
                        chosen = Some(word);
                    }
                }
                ui.add_space(8.0);
                ui.checkbox(&mut caret, "Following: show beside the caret too");
            },
        );
        let escape = ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
        if chosen.is_some() || caret != caret_was {
            let mut next = self.notebook_settings.settings.clone();
            if let Some(word) = chosen {
                next.toolbar.position = word.into();
            }
            next.toolbar.follow_caret = caret;
            next.toolbar.touch();
            self.change_settings(ctx, next);
        }
        if !open || escape || chosen.is_some() {
            self.editing_toolbar.position_dialog = false;
            self.editor_focus = self.mode == Mode::Write;
        }
    }
}

/// A colour swatch: a filled square (grounds) or a letter in the colour on
/// a white chip (text), with an accessible name.
fn swatch(ui: &mut egui::Ui, name: &str, fill: Color32, letter: Option<Color32>) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(24.0), Sense::click());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, name));
    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        painter.rect_filled(rect, 5, fill);
        let border = if response.hovered() {
            theme::border_hover()
        } else {
            theme::rule_strong()
        };
        painter.rect_stroke(rect, 5, Stroke::new(1.0, border), egui::StrokeKind::Inside);
        if let Some(c) = letter {
            painter.text(
                rect.center() - vec2(0.0, 2.0),
                egui::Align2::CENTER_CENTER,
                "A",
                egui::FontId::proportional(14.0),
                c,
            );
            painter.hline(
                rect.x_range().shrink(5.0),
                rect.bottom() - 5.0,
                Stroke::new(2.5, c),
            );
        }
    }
    response.on_hover_text(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn following_placement_keeps_the_bar_on_screen_and_off_the_selection() {
        let bounds = Rect::from_min_max(pos2(0.0, 100.0), pos2(800.0, 700.0));
        let size = vec2(300.0, 36.0);
        // Room above: above the selection, by the gap.
        let sel = Rect::from_min_max(pos2(200.0, 400.0), pos2(260.0, 420.0));
        let p = place_following(sel, 200.0, size, bounds, 8.0);
        assert_eq!(p.y, 400.0 - 8.0 - 36.0);
        assert!(Rect::from_min_size(p, size).bottom() <= sel.top());
        // At the top of the view: below the selection.
        let sel = Rect::from_min_max(pos2(200.0, 110.0), pos2(260.0, 130.0));
        let p = place_following(sel, 200.0, size, bounds, 8.0);
        assert_eq!(p.y, 138.0);
        assert!(!Rect::from_min_size(p, size).intersects(sel));
        // Near the right edge: pulled in; near the left: not past it.
        let sel = Rect::from_min_max(pos2(780.0, 400.0), pos2(790.0, 420.0));
        let p = place_following(sel, 780.0, size, bounds, 8.0);
        assert_eq!(p.x, 500.0);
        let p = place_following(sel, -40.0, size, bounds, 8.0);
        assert_eq!(p.x, 0.0);
        // A selection filling the view: kept inside the bounds.
        let sel = Rect::from_min_max(pos2(10.0, 105.0), pos2(700.0, 690.0));
        let p = place_following(sel, 10.0, size, bounds, 8.0);
        assert!(bounds.contains_rect(Rect::from_min_size(p, size)));
        // A bar wider than the bounds starts at their left edge.
        let p = place_following(sel, 300.0, vec2(900.0, 36.0), bounds, 8.0);
        assert_eq!(p.x, 0.0);
        // Any input lands inside (or at the start of) the bounds.
        for (x, y) in [(-500.0, -500.0), (5000.0, 5000.0), (400.0, 380.0)] {
            let sel = Rect::from_min_size(pos2(x, y), vec2(30.0, 18.0));
            let p = place_following(sel, x, size, bounds, 8.0);
            assert!(p.x >= bounds.left() && p.x + size.x <= bounds.right());
            assert!(
                p.y >= bounds.top() && p.y + size.y <= bounds.bottom(),
                "{p:?}"
            );
        }
    }

    #[test]
    fn command_ids_are_stable_and_every_default_button_is_known() {
        // The ids written to settings.json and the Hotkeys page.
        for (command, id) in [
            (Command::Format(Format::Bold), "Format(Bold)"),
            (Command::Format(Format::Heading(2)), "Format(Heading(2))"),
            (
                Command::Format(Format::Mark(super::super::highlight::Color::Red)),
                "Format(Mark(Red))",
            ),
            (Command::Toolbar(Act::Underline), "Toolbar(Underline)"),
            (
                Command::Toolbar(Act::Align(Align::Center)),
                "Toolbar(Align(Center))",
            ),
            (
                Command::Toolbar(Act::TextColor(Swatch::Blue)),
                "Toolbar(TextColor(Blue))",
            ),
            (
                Command::Toolbar(Act::Callout(Kind::Warning)),
                "Toolbar(Callout(Warning))",
            ),
            (
                Command::Toolbar(Act::Menu(Menu::Headings)),
                "Toolbar(Menu(Headings))",
            ),
            (Command::Toolbar(Act::Position), "Toolbar(Position)"),
            (Command::Focus, "Focus"),
            (Command::Source, "Source"),
        ] {
            assert_eq!(command_id(command), id);
            assert_eq!(
                super::super::hotkeys::command_id(command, None, &[], &[], &[]),
                id,
                "the Hotkeys page uses the same id"
            );
            assert!(known().iter().any(|(k, _)| k == id), "{id}");
        }
        // Every built-in button resolves to something the toolbar runs.
        let slots = resolve(&crate::settings_toolbar::default_items());
        let mut n = 0;
        for slot in &slots {
            let tools: Vec<&Tool> = match slot {
                Slot::Tool(t) => vec![t],
                Slot::Group { tools, .. } => tools.iter().collect(),
                Slot::Separator => vec![],
            };
            for t in tools {
                assert!(!matches!(t.what, What::Palette(_)), "{} is unknown", t.id);
                n += 1;
            }
        }
        assert!(n >= 35, "{n} buttons");
        // Names are unique, so each is one accessible control.
        let mut names: Vec<String> = slots
            .iter()
            .flat_map(|s| match s {
                Slot::Tool(t) => vec![t.title.clone()],
                Slot::Group { name, tools } => std::iter::once(name.clone())
                    .chain(tools.iter().map(|t| t.title.clone()))
                    .collect(),
                Slot::Separator => vec![],
            })
            .collect();
        let count = names.len();
        names.sort();
        names.dedup();
        assert_eq!(names.len(), count);
        // Unknown ids become palette commands named by their stored title.
        let (what, title) = describe("Editing(LineNumbers)", "Show line numbers");
        assert_eq!(what, What::Palette("Editing(LineNumbers)".into()));
        assert_eq!(title, "Show line numbers");
    }

    #[test]
    fn the_custom_picker_converts_colours_both_ways() {
        for rgb in [
            [0, 0, 0],
            [255, 255, 255],
            [0xc8, 0x28, 0x28],
            [12, 200, 99],
            [30, 60, 250],
        ] {
            let back = hsv_rgb(rgb_hsv(rgb));
            for k in 0..3 {
                assert!(
                    (i16::from(back[k]) - i16::from(rgb[k])).abs() <= 1,
                    "{rgb:?} {back:?}"
                );
            }
        }
        assert_eq!(hsv_rgb([0.0, 1.0, 1.0]), [255, 0, 0]);
        assert_eq!(hsv_rgb([1.0 / 3.0, 1.0, 1.0]), [0, 255, 0]);
        assert_eq!(hsv_rgb([0.5, 0.0, 0.5]), [128, 128, 128]);
    }

    #[test]
    fn hidden_items_separators_and_empty_groups_are_tidied() {
        let mut bold = Item::button("Format(Bold)");
        bold.enabled = false;
        let items = vec![
            Item::separator(),
            bold,
            Item::button("Format(Italic)"),
            Item::separator(),
            Item::separator(),
            Item::group("Empty", vec![]),
            Item {
                kind: "spacer".into(),
                ..Item::default()
            },
            Item::button("Format(Code)"),
            Item::separator(),
        ];
        let slots = resolve(&items);
        let names: Vec<String> = slots
            .iter()
            .map(|s| match s {
                Slot::Tool(t) => t.title.clone(),
                Slot::Separator => "|".into(),
                Slot::Group { name, .. } => name.clone(),
            })
            .collect();
        assert_eq!(names, ["Italic", "|", "Inline code"]);
    }
}
