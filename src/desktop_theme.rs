//! Note Lab's visual tokens and the egui style built from them: a quiet,
//! cool desk around near-white paper, with one ink-blue accent. The graph is
//! the one expressive surface, drawn as a page of graph paper.
use super::{egui, Color32, Vec2};
use std::cell::Cell;

thread_local! {
    /// Whether this UI thread paints the dark appearance. egui runs the whole
    /// UI on one thread (and each test on its own), so a per-thread flag set
    /// at the start of every frame is exact.
    static DARK: Cell<bool> = const { Cell::new(false) };
}
/// Whether the current frame uses the dark appearance.
pub(super) fn dark() -> bool {
    DARK.with(Cell::get)
}
pub(super) fn set_dark(on: bool) {
    DARK.with(|d| d.set(on));
}
/// One color for each appearance.
pub(super) fn pick(light: (u8, u8, u8), dark: (u8, u8, u8)) -> Color32 {
    let (r, g, b) = if self::dark() { dark } else { light };
    Color32::from_rgb(r, g, b)
}
fn pick_alpha(light: (u8, u8, u8, u8), dark: (u8, u8, u8, u8)) -> Color32 {
    let (r, g, b, a) = if self::dark() { dark } else { light };
    Color32::from_rgba_unmultiplied(r, g, b, a)
}

macro_rules! tokens {
    ($($(#[$doc:meta])* $name:ident = $light:expr, $dark:expr;)*) => {
        // Shell slice: a notebook's theme file may replace a token.
        $($(#[$doc])* pub(super) fn $name() -> Color32 {
            themed(stringify!($name)).unwrap_or_else(|| pick($light, $dark))
        })*
        /// Shell slice: every token's built-in (light, dark) colours.
        pub(super) const TOKEN_DEFAULTS: &[(&str, (u8, u8, u8), (u8, u8, u8))] =
            &[$((stringify!($name), $light, $dark)),*];
    };
}

tokens! {
    /// Document paper: near-white (light) or soft charcoal (dark).
    paper = (251, 252, 254), (30, 32, 37);
    /// The desk: toolbar, sidebar and status bar.
    nav = (237, 241, 246), (23, 25, 29);
    /// Primary ink.
    ink = (26, 42, 63), (221, 225, 232);
    /// Secondary ink, at least 4.5:1 on the desk in both appearances.
    muted = (88, 104, 125), (148, 157, 172);
    red = (163, 48, 58), (240, 130, 130);
    /// One hairline color for every division between regions.
    rule = (217, 224, 233), (48, 52, 60);
    /// Borders of interactive controls (inputs, secondary buttons).
    rule_strong = (196, 205, 218), (66, 72, 84);
    /// Hover fill for rows and quiet controls on the desk.
    hover = (226, 232, 241), (45, 49, 58);
    /// The Connections rail: between desk and paper.
    rail = (244, 247, 250), (26, 28, 33);
    /// Recessed track behind segmented controls.
    track = (225, 231, 239), (38, 41, 48);
    /// Graph paper and its quad ruling.
    canvas = (246, 248, 251), (25, 27, 31);
    grid = (237, 241, 246), (34, 37, 42);
    /// Save state.
    saved = (46, 110, 82), (112, 196, 150);
    unsaved = (154, 91, 0), (232, 176, 92);
    /// Raised surfaces: cards, dialogs, fields and secondary buttons.
    surface = (255, 255, 255), (38, 41, 48);
    surface_hover = (242, 245, 249), (46, 50, 58);
    border_hover = (170, 183, 201), (92, 100, 114);
    segment_hover = (236, 240, 246), (44, 48, 56);
    /// Error banners.
    danger_fill = (253, 240, 239), (60, 32, 34);
    danger_border = (236, 199, 199), (110, 56, 58);
    /// Graph marks and links.
    edge = (150, 164, 186), (84, 94, 112);
    slate = (100, 118, 145), (148, 160, 180);
    /// The link suggestion popup.
    popup_border = (207, 215, 228), (64, 70, 82);
    popup_rule = (229, 234, 242), (46, 50, 58);
    /// Muted ink darkened (or lightened) to stay above 4.5:1 on selected fills.
    muted_on_fill = (77, 93, 115), (176, 184, 200);
    /// Write view styling.
    mark_ink = (146, 158, 177), (108, 116, 132);
    quote_ink = (72, 88, 112), (178, 186, 200);
    code_ink = (52, 66, 92), (204, 214, 232);
    code_bg = (236, 240, 246), (44, 48, 56);
    highlight_bg = (255, 238, 168), (96, 80, 24);
    strike_ink = (112, 126, 146), (140, 148, 164);
    /// Render slice: code colours, each at least 4.5:1 on the paper, the
    /// desk, the code ground and raised surfaces in both appearances.
    syntax_keyword = (160, 40, 120), (240, 140, 200);
    syntax_string = (30, 110, 50), (140, 210, 140);
    syntax_number = (160, 72, 0), (240, 175, 100);
    syntax_comment = (92, 102, 118), (150, 160, 175);
    syntax_type = (0, 110, 140), (100, 200, 220);
    syntax_function = (50, 80, 190), (140, 170, 255);
    syntax_attr = (120, 70, 170), (190, 160, 250);
}

// ---------------------------------------------------------------- theme file
// Shell slice: a notebook's `.note-lab/theme.json` laid over the tokens,
// set at the start of each frame like the appearance (see
// `desktop_shell.rs`). Without one, every token is the built-in colour.

/// What a theme file changes: token colours (light, dark), a whole accent,
/// corner radii and the interface text size.
#[derive(Clone, Default, PartialEq)]
pub(super) struct Overrides {
    pub colors: Vec<(&'static str, [Option<Color32>; 2])>,
    pub accent: Option<Accent>,
    pub control_radius: Option<u8>,
    pub window_radius: Option<u8>,
    pub interface_size: Option<f32>,
}
thread_local! {
    static OVERRIDES: std::cell::RefCell<Option<Overrides>> = const { std::cell::RefCell::new(None) };
    static OVERRIDDEN: Cell<bool> = const { Cell::new(false) };
}
/// Lay `o` over the built-in tokens on this thread (`None`: built-in only).
/// Returns whether anything changed.
pub(super) fn set_overrides(o: Option<Overrides>) -> bool {
    let o = o.filter(|o| *o != Overrides::default());
    OVERRIDES.with(|cell| {
        let mut cell = cell.borrow_mut();
        if *cell == o {
            return false;
        }
        OVERRIDDEN.with(|f| f.set(o.is_some()));
        *cell = o;
        true
    })
}
fn themed(name: &str) -> Option<Color32> {
    if !OVERRIDDEN.with(Cell::get) {
        return None;
    }
    let slot = usize::from(dark());
    OVERRIDES.with(|cell| {
        cell.borrow()
            .as_ref()?
            .colors
            .iter()
            .find(|(n, _)| *n == name)
            .and_then(|(_, c)| c[slot])
    })
}
fn override_with<R>(f: impl FnOnce(&Overrides) -> Option<R>) -> Option<R> {
    if !OVERRIDDEN.with(Cell::get) {
        return None;
    }
    OVERRIDES.with(|cell| cell.borrow().as_ref().and_then(f))
}
/// A token's built-in colour, `[r, g, b]`, for contrast checks.
pub(super) fn default_rgb(name: &str, dark: bool) -> Option<[u8; 3]> {
    TOKEN_DEFAULTS
        .iter()
        .find(|(n, _, _)| *n == name)
        .map(|(_, l, d)| {
            let (r, g, b) = if dark { *d } else { *l };
            [r, g, b]
        })
}
/// An accent built from chosen colours (theme file or Settings).
pub(super) fn custom_accent(a: &crate::theme_file::AccentColors) -> Accent {
    let pair =
        |p: [[u8; 3]; 2]| -> Pair { [(p[0][0], p[0][1], p[0][2]), (p[1][0], p[1][1], p[1][2])] };
    Accent {
        name: "custom",
        label: "Your colour",
        text: pair(a.text),
        selected: pair(a.selected),
        fill: pair(a.fill),
        hover: pair(a.hover),
        down: pair(a.down),
        bullet: pair(a.bullet),
    }
}
/// The accent preset's text colour, `[r, g, b]` (light, dark).
pub(super) fn accent_rgb(index: usize) -> [[u8; 3]; 2] {
    let a = &ACCENTS[index.min(ACCENTS.len() - 1)];
    let t = |(r, g, b): (u8, u8, u8)| [r, g, b];
    [t(a.text[0]), t(a.text[1])]
}

/// The keyboard focus ring: the accent, translucent.
pub(super) fn focus() -> Color32 {
    let a = accent();
    let ((r, g, b), (rd, gd, bd)) = (a.text[0], a.text[1]);
    pick_alpha((r, g, b, 150), (rd, gd, bd, 170))
}

// ---------------------------------------------------------------- settings
// Settings slice: the accent preset and the notes' type, chosen per notebook
// and set at the start of each frame like the appearance.

type Pair = [(u8, u8, u8); 2];
/// One accent: (light, dark) for each role. Every preset keeps the accent
/// text at least 4.5:1 on every ground, white at least 4.5:1 on the
/// button fill, and selection fills readable (see the contrast test).
#[derive(Clone, Copy, PartialEq)]
pub(super) struct Accent {
    pub name: &'static str,
    pub label: &'static str,
    /// Text, links, strokes and marks.
    pub text: Pair,
    /// Selection fill.
    selected: Pair,
    /// Primary button fill, with white text; then hover and pressed.
    fill: Pair,
    hover: Pair,
    down: Pair,
    /// List bullets in the Write view.
    bullet: Pair,
}
pub(super) const ACCENTS: [Accent; 7] = [
    Accent {
        name: "ink",
        label: "Ink blue",
        text: [(51, 85, 204), (138, 164, 255)],
        selected: [(220, 229, 255), (44, 58, 104)],
        fill: [(51, 85, 204), (72, 104, 226)],
        hover: [(40, 72, 186), (86, 118, 238)],
        down: [(31, 59, 160), (62, 92, 206)],
        bullet: [(98, 124, 196), (132, 156, 226)],
    },
    Accent {
        name: "teal",
        label: "Teal",
        text: [(0, 112, 120), (84, 196, 204)],
        selected: [(210, 238, 240), (22, 66, 72)],
        fill: [(0, 112, 120), (0, 112, 122)],
        hover: [(0, 96, 103), (10, 122, 132)],
        down: [(0, 81, 86), (0, 99, 107)],
        bullet: [(64, 146, 152), (76, 176, 184)],
    },
    Accent {
        name: "green",
        label: "Green",
        text: [(30, 116, 60), (112, 202, 140)],
        selected: [(214, 240, 222), (26, 68, 42)],
        fill: [(30, 116, 60), (30, 118, 64)],
        hover: [(26, 100, 52), (40, 128, 74)],
        down: [(22, 84, 43), (26, 104, 56)],
        bullet: [(84, 150, 106), (104, 182, 128)],
    },
    Accent {
        name: "violet",
        label: "Violet",
        text: [(110, 70, 200), (184, 162, 255)],
        selected: [(234, 226, 255), (64, 48, 110)],
        fill: [(110, 70, 200), (118, 84, 212)],
        hover: [(95, 60, 172), (128, 96, 222)],
        down: [(79, 50, 144), (104, 74, 187)],
        bullet: [(140, 112, 210), (168, 146, 236)],
    },
    Accent {
        name: "rose",
        label: "Rose",
        text: [(180, 38, 90), (255, 142, 178)],
        selected: [(252, 226, 236), (98, 34, 58)],
        fill: [(180, 38, 90), (186, 50, 100)],
        hover: [(155, 33, 77), (196, 60, 110)],
        down: [(130, 27, 65), (164, 44, 88)],
        bullet: [(196, 92, 130), (232, 128, 162)],
    },
    Accent {
        name: "amber",
        label: "Amber",
        text: [(150, 80, 0), (236, 168, 82)],
        selected: [(255, 236, 208), (90, 60, 18)],
        fill: [(150, 80, 0), (160, 84, 0)],
        hover: [(129, 69, 0), (170, 94, 8)],
        down: [(108, 58, 0), (141, 74, 0)],
        bullet: [(176, 120, 60), (214, 154, 80)],
    },
    Accent {
        name: "graphite",
        label: "Graphite",
        text: [(70, 82, 100), (176, 188, 206)],
        selected: [(222, 228, 236), (54, 60, 72)],
        fill: [(70, 82, 100), (82, 94, 114)],
        hover: [(60, 71, 86), (92, 104, 124)],
        down: [(50, 59, 72), (72, 83, 100)],
        bullet: [(112, 124, 142), (150, 162, 180)],
    },
];

thread_local! {
    static ACCENT: Cell<usize> = const { Cell::new(0) };
    /// Note text size, as a multiple of the 16 pt default.
    static TEXT_SCALE: Cell<f32> = const { Cell::new(1.0) };
    /// Whether notes use the serif reading face (its font family is installed).
    static SERIF: Cell<bool> = const { Cell::new(false) };
}
/// The preset index for a name; unknown names (from a newer build) are the default.
pub(super) fn accent_index(name: &str) -> usize {
    ACCENTS.iter().position(|a| a.name == name).unwrap_or(0)
}
pub(super) fn set_accent(index: usize) {
    ACCENT.with(|a| a.set(index.min(ACCENTS.len() - 1)));
}
pub(super) fn accent_now() -> usize {
    ACCENT.with(Cell::get)
}
fn accent() -> Accent {
    // Shell slice: a custom accent (theme file or Settings) wins.
    override_with(|o| o.accent).unwrap_or(ACCENTS[accent_now()])
}
fn role(pair: Pair) -> Color32 {
    pick(pair[0], pair[1])
}
/// Note Lab's accent for text, links, strokes and marks.
pub(super) fn blue() -> Color32 {
    role(accent().text)
}
/// Selection fill.
pub(super) fn selected() -> Color32 {
    role(accent().selected)
}
/// Primary button fill, with white text in both appearances.
pub(super) fn accent_fill() -> Color32 {
    role(accent().fill)
}
pub(super) fn accent_hover() -> Color32 {
    role(accent().hover)
}
pub(super) fn accent_down() -> Color32 {
    role(accent().down)
}
pub(super) fn bullet_ink() -> Color32 {
    role(accent().bullet)
}
/// The notes' text size relative to the default (1.0).
pub(super) fn text_scale() -> f32 {
    TEXT_SCALE.with(Cell::get)
}
pub(super) fn set_text_scale(scale: f32) {
    let scale = if scale.is_finite() {
        scale.clamp(0.5, 2.0)
    } else {
        1.0
    };
    TEXT_SCALE.with(|s| s.set(scale));
}
/// The family notes are set in: the serif reading face when chosen and
/// installed, otherwise the interface face.
pub(super) fn reading_family() -> egui::FontFamily {
    if SERIF.with(Cell::get) {
        egui::FontFamily::Name(super::fonts::READING.into())
    } else {
        egui::FontFamily::Proportional
    }
}
pub(super) fn set_serif(on: bool) {
    SERIF.with(|s| s.set(on));
}
/// Shadow ink at `alpha` (light), deepened for the dark appearance.
pub(super) fn shadow_ink(alpha: u8) -> Color32 {
    pick_alpha(
        (26, 42, 63, alpha),
        (0, 0, 0, alpha.saturating_mul(3).min(160)),
    )
}
/// The dimmed window behind a modal.
pub(super) fn backdrop() -> Color32 {
    pick_alpha((26, 42, 63, 70), (0, 0, 0, 120))
}

// ---------------------------------------------------------------- glass
// Appshell slice: the translucent window's opacities (desk areas, status
// bar), set at the start of each frame like the appearance (`None`:
// opaque). See `desktop_appshell.rs`.
thread_local! {
    static GLASS: Cell<Option<(f32, f32)>> = const { Cell::new(None) };
}
pub(super) fn set_glass(alpha: Option<(f32, f32)>) {
    GLASS.with(|g| g.set(alpha));
}
fn glassy(c: Color32, alpha: Option<f32>) -> Color32 {
    match alpha {
        None => c,
        Some(alpha) => {
            let [r, g, b] = super::appshell::tint([c.r(), c.g(), c.b()], dark());
            // Premultiplied in sRGB, as the window server composites it.
            Color32::from_rgb(r, g, b).gamma_multiply(alpha.clamp(0.0, 1.0))
        }
    }
}
/// The desk areas' fill (toolbar, sidebar, opening screen): `nav`, or
/// its see-through glass while the translucent window shows.
pub(super) fn desk() -> Color32 {
    glassy(nav(), GLASS.with(Cell::get).map(|g| g.0))
}
/// The Connections rail's fill, the same way.
pub(super) fn rail_fill() -> Color32 {
    glassy(rail(), GLASS.with(Cell::get).map(|g| g.0))
}
/// The status bar's fill, the same way (its save state needs a little more).
pub(super) fn status_fill() -> Color32 {
    glassy(nav(), GLASS.with(Cell::get).map(|g| g.1))
}

/// Standard control height.
pub(super) const CONTROL: f32 = 26.0;

fn shadow(y: i8, blur: u8, alpha: u8) -> egui::Shadow {
    egui::Shadow {
        offset: [0, y],
        blur,
        spread: 0,
        color: shadow_ink(alpha),
    }
}

/// Apply the shared control, type and spacing system for the appearance set
/// by `set_dark`. Every egui widget (dialogs, sliders, checkboxes, text
/// fields) inherits it.
pub(super) fn apply(style: &mut egui::Style) {
    let v = &mut style.visuals;
    *v = if dark() {
        egui::Visuals::dark()
    } else {
        egui::Visuals::light()
    };
    v.override_text_color = Some(ink());
    v.panel_fill = paper();
    v.window_fill = surface();
    v.window_stroke = egui::Stroke::new(1.0, rule());
    v.window_corner_radius = egui::CornerRadius::same(10);
    v.window_shadow = shadow(8, 24, 30);
    v.popup_shadow = shadow(4, 14, 26);
    v.menu_corner_radius = egui::CornerRadius::same(8);
    v.extreme_bg_color = surface();
    v.faint_bg_color = pick((245, 247, 250), (34, 37, 43));
    v.code_bg_color = pick((238, 242, 247), (44, 48, 56));
    v.selection.bg_fill = selected();
    v.selection.stroke = egui::Stroke::new(1.0, blue());
    v.hyperlink_color = blue();
    v.text_cursor.stroke = egui::Stroke::new(2.0, blue());
    let corner = egui::CornerRadius::same(override_with(|o| o.control_radius).unwrap_or(6));
    // Shell slice: the theme file's window corners.
    if let Some(r) = override_with(|o| o.window_radius) {
        v.window_corner_radius = egui::CornerRadius::same(r);
        v.menu_corner_radius = egui::CornerRadius::same(r);
    }
    let w = &mut v.widgets;
    w.noninteractive.bg_fill = paper();
    w.noninteractive.weak_bg_fill = paper();
    w.noninteractive.bg_stroke = egui::Stroke::new(1.0, rule());
    w.noninteractive.fg_stroke = egui::Stroke::new(1.0, ink());
    w.noninteractive.corner_radius = corner;
    w.inactive.weak_bg_fill = surface();
    w.inactive.bg_fill = pick((222, 229, 238), (52, 56, 65));
    w.inactive.bg_stroke = egui::Stroke::new(1.0, rule_strong());
    w.inactive.fg_stroke = egui::Stroke::new(1.0, ink());
    w.inactive.corner_radius = corner;
    w.inactive.expansion = 0.0;
    w.hovered.weak_bg_fill = surface_hover();
    w.hovered.bg_fill = hover();
    w.hovered.bg_stroke = egui::Stroke::new(1.0, border_hover());
    w.hovered.fg_stroke = egui::Stroke::new(1.5, ink());
    w.hovered.corner_radius = corner;
    w.hovered.expansion = 0.0;
    w.active.weak_bg_fill = hover();
    w.active.bg_fill = pick((208, 218, 232), (60, 66, 78));
    w.active.bg_stroke = egui::Stroke::new(1.0, blue());
    w.active.fg_stroke = egui::Stroke::new(1.5, ink());
    w.active.corner_radius = corner;
    w.active.expansion = 0.0;
    w.open = w.active;
    let s = &mut style.spacing;
    s.item_spacing = Vec2::new(8.0, 6.0);
    s.button_padding = Vec2::new(10.0, 4.0);
    s.interact_size = Vec2::new(36.0, 24.0);
    s.window_margin = egui::Margin::same(14);
    s.menu_margin = egui::Margin::same(8);
    // Shell slice: the theme file's interface text size scales the styles.
    let k = override_with(|o| o.interface_size).map_or(1.0, |s| s / 13.5);
    for (kind, size) in [
        (egui::TextStyle::Body, 16.0),
        (egui::TextStyle::Button, 13.5 * k),
        (egui::TextStyle::Small, 11.5 * k),
        (egui::TextStyle::Heading, 22.0),
        (egui::TextStyle::Monospace, 13.5 * k),
    ] {
        let family = if kind == egui::TextStyle::Monospace {
            egui::FontFamily::Monospace
        } else {
            egui::FontFamily::Proportional
        };
        style
            .text_styles
            .insert(kind, egui::FontId::new(size, family));
    }
}
