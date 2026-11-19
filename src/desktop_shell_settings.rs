//! Shell slice: Settings search, the Features page, appearance extras, and
//! applying a notebook's theme file and chosen fonts.
//!
//! Search reads a catalog of every settings row (page, label, what it does)
//! and the palette's commands (for the Hotkeys page). Choosing a result
//! shows its page and scrolls to the row: on that frame the page is drawn
//! unclipped so every row paints, the row's text is found among the shapes
//! just painted, the shapes get their clip back, and the scroll area is
//! asked to bring the row to the middle. The row is outlined briefly.
use super::*;
use crate::settings::Settings;
use crate::settings_shell::{hex, parse_hex, FEATURES};
use crate::theme_file::{self, Loaded, Theme};

// ---------------------------------------------------------------- search

/// Every settings row: (page title, label as shown, what it does).
pub(in crate::desktop) const SEARCH_ROWS: &[(&str, &str, &str)] = &[
    ("Appearance", "Theme", "Light, dark, or follow the system appearance."),
    ("Appearance", "Accent colour", "The colour of links, marks and buttons: a preset."),
    ("Appearance", "Use my own accent colour", "Any colour you pick, kept readable."),
    ("Appearance", "Text size", "Note text size in points; ⌘-scroll and the View menu change it too."),
    ("Appearance", "Reading font", "Sans serif or serif for notes."),
    ("Appearance", "Interface font", "An installed font for menus, buttons and lists."),
    ("Appearance", "Code font", "An installed monospaced font for code and Source mode."),
    ("Appearance", "Change text size with ⌘-scroll", "Hold ⌘ and scroll (or pinch) over a note to zoom its text."),
    ("Appearance", "Theme file", "The notebook's own colours, fonts, sizes and corners in .note-lab/theme.json."),
    // Appshell slice.
    ("Appearance", "Translucent window", "See the desktop through frosted glass behind the sidebars, toolbar and status bar (macOS)."),
    ("Appearance", "Glass strength", "How much the translucent window's side areas show through."),
    ("Writing", "Check spelling", "Underline words the dictionary does not know."),
    ("Writing", "Pair brackets and quotes", "Typing an opening bracket or quote adds its closing one."),
    ("Writing", "Smart lists", "Return continues a list or task; Tab indents it."),
    ("Writing", "Readable line length", "Keep lines of text to a comfortable width."),
    ("Writing", "Notes open in", "Open notes in the current view, Write view or Read view."),
    ("Writing", "Pair Markdown syntax", "Typing ** == ~~ or a backtick adds the closing marks."),
    ("Writing", "Paste HTML as Markdown", "Pasting from web pages keeps headings, links and lists."),
    ("Writing", "Editing mode", "Live Preview or Source in the Write view."),
    ("Writing", "Line numbers", "Numbers in the Write view's gutter."),
    ("Writing", "Indentation guides", "Lines under nested list levels."),
    ("Writing", "Indent using tabs", "Tab inserts a tab, or 2, 4 or 8 spaces."),
    ("Spelling", "Learned words", "Words you taught Note Lab with Learn spelling."),
    ("Files", "New notes go in", "The notebook folder, the current note's folder or a chosen folder."),
    ("Files", "Attachments folder", "Where dropped, pasted and attached files are copied."),
    ("Files", "Use [[wikilinks]]", "Write new links as wikilinks instead of Markdown links."),
    ("Files", "New link format", "Shortest, relative to the note, or from the notebook folder."),
    ("Files", "File tree", "The tree's sort order."),
    ("Files", "Show all file types", "Canvases, bases and attachments beside notes in the tree."),
    ("Files", "Deleted files go to", "The notebook trash, the system trash, or deleted for good."),
    ("Files", "Confirm before deleting", "Ask before a file is deleted."),
    ("Files", "Excluded files", "Paths hidden from the tree, search, graph and suggestions."),
    ("Files", "Default file to open", "What opens with the notebook: the last session, a new note, a chosen note or today's note."),
    ("Files", "Always focus new tabs", "Notes opened in a new tab become the active tab."),
    ("Files", "Show tab bar", "With two or more tabs, or always."),
    ("Daily notes", "Daily notes folder", "Where daily notes are made."),
    ("Daily notes", "Date format", "How daily notes are named."),
    ("Daily notes", "Daily template", "A note each day starts from."),
    ("Daily notes", "Open today's note when the notebook opens", "Show today's daily note on opening."),
    ("Templates", "Templates folder", "Notes offered as Insert template."),
    ("Templates", "{{date}} format", "How {{date}} is filled in."),
    ("Templates", "{{time}} format", "How {{time}} is filled in."),
    ("Hotkeys", "Filter commands", "Find a command to give it shortcuts."),
    ("Workflow", "Unique notes", "Name format, template and folder of unique notes."),
    ("Workflow", "Note composer", "What stays behind after extracting text."),
    ("Workflow", "File recovery", "How often and how long saved copies are kept; clear history."),
    ("Workflow", "Command palette", "Commands pinned to the top of the palette."),
    ("Canvas", "New canvases", "The folder new canvases go in."),
    ("Canvas", "Snap to the grid", "Moving cards snap to the grid."),
    ("Canvas", "Snap to other cards' edges", "Moving cards line up with other cards."),
    ("Canvas", "Scroll wheel", "Scroll or zoom the canvas with the wheel."),
    // Toolbar slice.
    ("Toolbar", "Toolbar position", "Top, beside the selection (Following), floating, or off."),
    ("Toolbar", "Icon size", "Small, medium or large toolbar buttons."),
    ("Toolbar", "Show labels", "Names beside the toolbar's icons."),
    ("Toolbar", "Toolbar rows", "Wrap onto more rows, or one row with the rest under »."),
    ("Toolbar", "Toolbar background", "None, subtle, or a tint of the accent colour."),
    ("Toolbar", "Toolbar buttons", "Show, hide, reorder and group the formatting buttons."),
    ("Toolbar", "Add command…", "Any palette command as a toolbar button."),
    ("Toolbar", "Reset toolbar", "Back to the built-in buttons and look."),
];

/// Every word of the query appears in the label or the description.
pub(in crate::desktop) fn settings_matches(query: &str, label: &str, description: &str) -> bool {
    let hay = format!("{} {}", label.to_lowercase(), description.to_lowercase());
    let words: Vec<String> = query
        .to_lowercase()
        .split_whitespace()
        .map(str::to_owned)
        .collect();
    !words.is_empty() && words.iter().all(|w| hay.contains(w.as_str()))
}

/// Search results: (page, label, description), rows whose label matches
/// first, then commands (for the Hotkeys page), at most 40.
pub(in crate::desktop) fn search_results(
    query: &str,
    commands: &[String],
) -> Vec<(String, String, String)> {
    let features = FEATURES
        .iter()
        .map(|(_, label, description)| ("Features", *label, *description));
    let mut rows: Vec<(String, String, String)> = SEARCH_ROWS
        .iter()
        .copied()
        .chain(features)
        .filter(|(_, l, d)| settings_matches(query, l, d))
        .map(|(p, l, d)| (p.to_owned(), l.to_owned(), d.to_owned()))
        .collect();
    // Labels that start with the query first, then labels holding it.
    let q = query.trim().to_lowercase();
    rows.sort_by_key(|(_, l, _)| {
        if l.to_lowercase().starts_with(&q) {
            0
        } else if settings_matches(query, l, "") {
            1
        } else {
            2
        }
    });
    for c in commands {
        if rows.len() >= 40 {
            break;
        }
        if settings_matches(query, c, "") {
            rows.push((
                "Hotkeys".into(),
                c.clone(),
                "Its keyboard shortcuts.".into(),
            ));
        }
    }
    rows.truncate(40);
    rows
}

/// A row to bring into view and outline, until `until` (input time).
#[derive(Clone, Debug, PartialEq)]
pub(in crate::desktop) struct Jump {
    pub label: String,
    pub until: f64,
    pub scrolled: bool,
    /// Frames spent looking for the row.
    pub tries: u8,
    /// This frame's first shape in the page's layer.
    started: Option<usize>,
}
impl Jump {
    pub(in crate::desktop) fn new(label: &str, now: f64) -> Self {
        Self {
            label: label.to_owned(),
            until: now + 1.8,
            scrolled: false,
            tries: 0,
            started: None,
        }
    }
}

/// Inside the page's scroll area, before drawing the page: until the row
/// is found, every row paints (the clip is opened; `jumped` closes it
/// again). Returns `page`, so it can lead the page's `match`.
pub(in crate::desktop) fn jump_page<P>(ui: &mut egui::Ui, jump: &mut Option<Jump>, page: P) -> P {
    if let Some(j) = jump {
        let layer = ui.layer_id();
        j.started = Some(
            ui.ctx()
                .graphics(|g| g.get(layer).map_or(0, |l| l.next_idx().0)),
        );
        if !j.scrolled {
            ui.set_clip_rect(egui::Rect::EVERYTHING);
        }
    }
    page
}

/// After the page's scroll area: find the row among the shapes just
/// painted, give them back the viewport's clip, scroll the row to the
/// middle, then outline it for a moment.
pub(in crate::desktop) fn jumped<R>(
    ui: &egui::Ui,
    jump: &mut Option<Jump>,
    page: &egui::scroll_area::ScrollAreaOutput<R>,
) {
    let Some(j) = jump.as_mut() else {
        return;
    };
    let Some(start) = j.started.take() else {
        return;
    };
    let ctx = ui.ctx().clone();
    let layer = ui.layer_id();
    let clip = page.inner_rect;
    let mut found = None;
    let scrolled = j.scrolled;
    let label = j.label.clone();
    ctx.graphics_mut(|g| {
        let list = g.entry(layer);
        let end = list.next_idx().0;
        for i in start..end {
            list.mutate_shape(egui::layers::ShapeIdx(i), |cs| {
                if !scrolled {
                    cs.clip_rect = cs.clip_rect.intersect(clip);
                }
                if found.is_none() {
                    found = text_rect(&cs.shape, &label);
                }
            });
        }
    });
    let now = ctx.input(|i| i.time);
    match found {
        Some(rect) if !j.scrolled => {
            let mut state = page.state.clone();
            let most = (page.content_size.y - clip.height()).max(0.0);
            state.offset.y = (state.offset.y + rect.center().y - clip.center().y).clamp(0.0, most);
            state.store(&ctx, page.id);
            j.scrolled = true;
            ctx.request_repaint();
        }
        Some(rect) => {
            if clip.contains_rect(rect) {
                ui.painter().with_clip_rect(clip).rect_stroke(
                    rect.expand2(Vec2::new(8.0, 4.0)),
                    5,
                    egui::Stroke::new(1.5, theme::blue()),
                    egui::StrokeKind::Outside,
                );
            }
            ctx.request_repaint();
        }
        None => j.tries = j.tries.saturating_add(1),
    }
    if now > j.until || j.tries > 3 {
        *jump = None;
    }
}

fn text_rect(shape: &egui::Shape, label: &str) -> Option<egui::Rect> {
    match shape {
        egui::Shape::Text(t) if t.galley.job.text.trim() == label => {
            Some(t.galley.rect.translate(t.pos.to_vec2()))
        }
        egui::Shape::Vec(v) => v.iter().find_map(|s| text_rect(s, label)),
        _ => None,
    }
}

// ---------------------------------------------------------------- pages

fn section(ui: &mut egui::Ui, title: &str) {
    ui.add_space(4.0);
    ui.label(RichText::new(title).size(14.5).color(ink()));
    ui.add_space(2.0);
}

/// Settings → Features: optional parts of Note Lab, each with what turning
/// it off hides.
pub(in crate::desktop) fn features_page(ui: &mut egui::Ui, next: &mut Settings) {
    section(ui, "Optional features");
    chrome::note(
        ui,
        "Turning a feature off hides its commands, menu items and views. It never deletes a file; turn it on again to have everything back.",
    );
    ui.add_space(6.0);
    for (key, label, description) in FEATURES {
        let mut on = next.features.on(key);
        if ui.checkbox(&mut on, label).changed() {
            next.features.set(key, on);
        }
        ui.indent(("feature_note", key), |ui| {
            chrome::note(ui, description);
        });
        ui.add_space(2.0);
    }
}

/// What the Appearance page shows about the theme file and fonts.
#[derive(Default)]
pub(in crate::desktop) struct ExtrasStatus {
    pub theme: Option<String>,
    pub problems: Vec<String>,
    pub warnings: Vec<String>,
    pub font_error: Option<String>,
}

/// Settings → Appearance, after the built-in rows: a free accent colour,
/// fonts, ⌘-scroll and the theme file's state.
pub(in crate::desktop) fn appearance_extras(
    ui: &mut egui::Ui,
    next: &mut Settings,
    status: &ExtrasStatus,
) {
    let preset = theme::accent_rgb(theme::accent_index(&next.appearance.accent));
    let look = &mut next.look;
    ui.add_space(8.0);
    let mut custom = !look.accent_color.is_empty();
    let mut rgb = parse_hex(&look.accent_color).unwrap_or(preset[0]);
    ui.horizontal(|ui| {
        if ui
            .checkbox(&mut custom, "Use my own accent colour")
            .changed()
        {
            look.accent_color = if custom { hex(rgb) } else { String::new() };
        }
        if custom && egui::color_picker::color_edit_button_srgb(ui, &mut rgb).changed() {
            look.accent_color = hex(rgb);
        }
    });
    chrome::note(
        ui,
        "Note Lab adjusts it where needed so links and buttons stay readable in light and dark.",
    );
    let fonts = super::super::fonts::installed();
    for (title, slot, default) in [
        ("Interface font", &mut look.interface_font, "System font"),
        ("Code font", &mut look.mono_font, "Menlo (system)"),
    ] {
        ui.add_space(12.0);
        section(ui, title);
        let shown = if slot.is_empty() {
            default.to_owned()
        } else {
            slot.clone()
        };
        egui::ComboBox::from_id_salt(("shell_font", title))
            .selected_text(shown)
            .width(260.0)
            .height(320.0)
            .show_ui(ui, |ui| {
                if ui.selectable_label(slot.is_empty(), default).clicked() {
                    slot.clear();
                }
                for (name, _) in fonts {
                    if ui.selectable_label(**slot == *name, name).clicked() {
                        *slot = name.clone();
                    }
                }
            });
    }
    if fonts.is_empty() {
        chrome::note(ui, "No installed fonts were found on this system.");
    } else {
        chrome::note(
            ui,
            "Fonts installed on this Mac, read from /System/Library/Fonts and /Library/Fonts. Nothing is copied.",
        );
    }
    if let Some(e) = &status.font_error {
        ui.label(RichText::new(e).size(12.5).color(red()));
    }
    ui.add_space(12.0);
    ui.checkbox(&mut look.scroll_text_size, "Change text size with ⌘-scroll");
    ui.add_space(12.0);
    section(ui, "Theme file");
    match &status.theme {
        Some(state) => chrome::note(ui, state),
        None => chrome::note(
            ui,
            "Add .note-lab/theme.json to this notebook to set its colours, fonts, sizes and corners (see Help ▸ Themes and appearance).",
        ),
    };
    for p in status.problems.iter().chain(&status.warnings) {
        ui.add(egui::Label::new(RichText::new(format!("• {p}")).size(12.5).color(red())).wrap());
    }
}

// ---------------------------------------------------------------- theme file

/// The theme file of the open notebook, as last read.
#[derive(Default)]
pub(in crate::desktop) struct ThemeState {
    root: Option<PathBuf>,
    /// (modified, length) of the file when read; `None`: no file.
    stamp: Option<(Option<std::time::SystemTime>, u64)>,
    read: bool,
    checked: Option<Instant>,
    pub loaded: Option<Loaded>,
    pub error: Option<String>,
    generation: u64,
    applied: Option<(u64, String, usize)>,
    text_scale: Option<f32>,
    fonts: Option<(String, String)>,
    font_error: Option<String>,
}
impl ThemeState {
    /// Read the file again on the next frame.
    pub(in crate::desktop) fn forget(&mut self) {
        self.read = false;
        self.checked = None;
    }
    /// For debug info.
    pub(in crate::desktop) fn summary(&self) -> String {
        match (&self.loaded, &self.error) {
            (_, Some(_)) => "present, not used (error)".into(),
            (Some(l), None) => format!(
                "in use ({} light and {} dark colours, {} problems)",
                l.theme.light.len(),
                l.theme.dark.len(),
                l.problems.len()
            ),
            (None, None) => "none".into(),
        }
    }
}

/// Theme file tokens and the built-in tokens they replace.
const TOKEN_MAP: [(&str, &str); 10] = [
    ("paper", "paper"),
    ("desk", "nav"),
    ("rail", "rail"),
    ("surface", "surface"),
    ("ink", "ink"),
    ("muted", "muted"),
    ("rule", "rule"),
    ("code", "code_bg"),
    ("highlight", "highlight_bg"),
    ("danger", "red"),
];

fn internal(token: &str) -> Option<&'static str> {
    TOKEN_MAP.iter().find(|(t, _)| *t == token).map(|(_, i)| *i)
}

/// The built-in colour of a theme file token (for contrast checks).
fn base_rgb(token: &str, dark: bool, preset: usize) -> [u8; 3] {
    if token == "accent" {
        return theme::accent_rgb(preset)[usize::from(dark)];
    }
    internal(token)
        .and_then(|i| theme::default_rgb(i, dark))
        .unwrap_or(if dark { [30, 32, 37] } else { [251, 252, 254] })
}

/// The overrides for this theme and accent choice.
fn overrides(theme: Option<&Theme>, accent_color: &str, preset: usize) -> theme::Overrides {
    let color = |c: [u8; 3]| Color32::from_rgb(c[0], c[1], c[2]);
    let mut o = theme::Overrides::default();
    if let Some(t) = theme {
        for (file, inner) in TOKEN_MAP {
            let pair = [
                t.color(file, false).map(color),
                t.color(file, true).map(color),
            ];
            if pair.iter().any(Option::is_some) {
                o.colors.push((inner, pair));
            }
        }
        o.control_radius = t.control_radius;
        o.window_radius = t.window_radius;
        o.interface_size = t.interface_size;
    }
    let get = |token: &str, dark: bool| {
        theme
            .and_then(|t| t.color(token, dark))
            .unwrap_or_else(|| base_rgb(token, dark, preset))
    };
    let grounds = [
        [get("paper", false), get("desk", false)],
        [get("paper", true), get("desk", true)],
    ];
    let from_theme = theme.and_then(|t| {
        let (l, d) = (t.color("accent", false), t.color("accent", true));
        (l.is_some() || d.is_some()).then(|| {
            let p = theme::accent_rgb(preset);
            [l.unwrap_or(p[0]), d.unwrap_or(p[1])]
        })
    });
    let chosen = from_theme.or_else(|| parse_hex(accent_color).map(|c| [c, c]));
    let selection = theme.map(|t| [t.color("selection", false), t.color("selection", true)]);
    let chosen = chosen.or_else(|| {
        selection
            .filter(|s| s.iter().any(Option::is_some))
            .map(|_| theme::accent_rgb(preset))
    });
    if let Some(chosen) = chosen {
        let mut a = theme_file::derive_accent(chosen, grounds);
        if let Some(s) = selection {
            for (i, c) in s.into_iter().enumerate() {
                if let Some(c) = c {
                    a.selected[i] = c;
                }
            }
        }
        o.accent = Some(theme::custom_accent(&a));
    }
    o
}

impl NoteLabApp {
    /// Each frame: read the notebook's theme file when it changes (checked
    /// at most once a second), and put it, the chosen accent colour and the
    /// chosen fonts into effect.
    pub(in crate::desktop) fn shell_theme(&mut self, ctx: &egui::Context) {
        let root = self.vault.as_ref().map(|v| v.root().to_path_buf());
        let t = &mut self.shell.theme;
        if t.root != root {
            *t = ThemeState {
                root: root.clone(),
                generation: t.generation,
                applied: t.applied.take(),
                text_scale: t.text_scale,
                fonts: t.fonts.take(),
                ..Default::default()
            };
        }
        if t.checked
            .is_none_or(|c| c.elapsed() >= Duration::from_secs(1))
        {
            t.checked = Some(Instant::now());
            let path = root.as_ref().map(|r| r.join(theme_file::FILE));
            let stamp = path
                .as_ref()
                .and_then(|p| std::fs::symlink_metadata(p).ok())
                .map(|m| {
                    if m.is_file() {
                        (m.modified().ok(), m.len())
                    } else {
                        (None, u64::MAX)
                    }
                });
            if !t.read || stamp != t.stamp {
                t.read = true;
                t.stamp = stamp;
                t.generation = t.generation.wrapping_add(1);
                t.loaded = None;
                t.error = None;
                if let (Some(path), Some((_, len))) = (&path, stamp) {
                    match read_theme(path, len) {
                        Ok(loaded) => t.loaded = Some(loaded),
                        Err(e) => t.error = Some(e),
                    }
                }
            }
        }
        // Colours, accent, radii and sizes.
        let settings = &self.notebook_settings.settings;
        let preset = theme::accent_index(&settings.appearance.accent);
        let inputs = (t.generation, settings.look.accent_color.clone(), preset);
        if t.applied.as_ref() != Some(&inputs) {
            let theme = t.loaded.as_ref().map(|l| &l.theme);
            let o = overrides(theme, &settings.look.accent_color, preset);
            t.applied = Some(inputs);
            if theme::set_overrides(Some(o)) {
                restyle(ctx);
                self.reader_cache = None;
                self.read_viewport = Default::default();
                self.excerpt_cache.clear();
            }
        }
        // A theme's note text size applies while the notebook keeps the
        // default size (a size chosen in Settings wins).
        let t = &mut self.shell.theme;
        let settings = &self.notebook_settings.settings;
        let theme_size = t
            .loaded
            .as_ref()
            .and_then(|l| l.theme.text_size)
            .filter(|_| {
                (settings.text_size() - crate::settings::DEFAULT_TEXT_SIZE).abs() < f32::EPSILON
            });
        if let Some(size) = theme_size {
            theme::set_text_scale(size / crate::settings::DEFAULT_TEXT_SIZE);
        }
        if theme_size != t.text_scale {
            t.text_scale = theme_size;
            self.reader_cache = None;
            self.read_viewport = Default::default();
        }
        // Fonts: Settings' choice, else the theme file's.
        let t = &mut self.shell.theme;
        let look = &self.notebook_settings.settings.look;
        let theme_fonts = t.loaded.as_ref().map(|l| &l.theme);
        let wanted = (
            if look.interface_font.is_empty() {
                theme_fonts
                    .and_then(|f| f.interface_font.clone())
                    .unwrap_or_default()
            } else {
                look.interface_font.clone()
            },
            if look.mono_font.is_empty() {
                theme_fonts
                    .and_then(|f| f.mono_font.clone())
                    .unwrap_or_default()
            } else {
                look.mono_font.clone()
            },
        );
        if t.fonts.as_ref() != Some(&wanted) {
            let load =
                |name: &str| (!name.is_empty()).then(|| super::super::fonts::load_installed(name));
            let (ui_face, mono_face) = (load(&wanted.0), load(&wanted.1));
            let missing: Vec<&str> = [(&wanted.0, &ui_face), (&wanted.1, &mono_face)]
                .into_iter()
                .filter(|(_, f)| matches!(f, Some(None)))
                .map(|(n, _)| n.as_str())
                .collect();
            t.font_error = (!missing.is_empty()).then(|| {
                format!(
                    "{} could not be read as a font, so the system font is used.",
                    missing.join(" and ")
                )
            });
            t.fonts = Some(wanted);
            if super::super::fonts::set_chosen(ui_face.flatten(), mono_face.flatten()) {
                let serif = self.notebook_settings.serif_installed();
                ctx.set_fonts(super::super::fonts::definitions_with(serif));
                self.reader_cache = None;
                self.read_viewport = Default::default();
                self.excerpt_cache.clear();
            }
        }
    }

    /// The Appearance page's theme file and font status.
    pub(in crate::desktop) fn appearance_status(&self) -> ExtrasStatus {
        let t = &self.shell.theme;
        let preset = theme::accent_index(&self.notebook_settings.settings.appearance.accent);
        let mut status = ExtrasStatus {
            font_error: t.font_error.clone(),
            ..Default::default()
        };
        if let Some(e) = &t.error {
            status.theme = Some(format!("The theme file is not used: {e}"));
        } else if let Some(l) = &t.loaded {
            status.theme = Some(format!(
                "Using .note-lab/theme.json: {} light and {} dark colours{}{}.",
                l.theme.light.len(),
                l.theme.dark.len(),
                if l.theme.interface_font.is_some() || l.theme.mono_font.is_some() {
                    ", fonts"
                } else {
                    ""
                },
                if l.theme.text_size.is_some() || l.theme.interface_size.is_some() {
                    ", sizes"
                } else {
                    ""
                },
            ));
            status.problems = l.problems.clone();
            status.warnings =
                theme_file::warnings(&l.theme, &|token, dark| base_rgb(token, dark, preset));
        }
        status
    }
}

fn read_theme(path: &Path, len: u64) -> Result<Loaded, String> {
    use std::io::Read;
    if len > theme_file::MAX_BYTES {
        return Err(format!("it is over {} KiB", theme_file::MAX_BYTES / 1024));
    }
    let mut text = String::new();
    std::fs::File::open(path)
        .map_err(|e| e.to_string())?
        .take(theme_file::MAX_BYTES + 1)
        .read_to_string(&mut text)
        .map_err(|_| "it is not UTF-8 text".to_owned())?;
    theme_file::parse(&text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_search_matches_labels_and_descriptions() {
        assert!(settings_matches(
            "line num",
            "Line numbers",
            "Numbers in the gutter."
        ));
        assert!(settings_matches(
            "GUTTER",
            "Line numbers",
            "Numbers in the Write view's gutter."
        ));
        assert!(!settings_matches("", "Line numbers", ""));
        assert!(!settings_matches("line tabs", "Line numbers", "gutter"));
        let found = search_results("line", &[]);
        assert_eq!(found[0].1, "Line numbers", "label matches come first");
        assert!(found.iter().any(|r| r.1 == "Readable line length"));
        // Feature switches and commands are found too.
        let found = search_results("canvas", &["New canvas".into(), "Bold".into()]);
        assert!(found.iter().any(|r| r.0 == "Features" && r.1 == "Canvas"));
        assert!(found.iter().any(|r| r.0 == "Canvas"));
        assert!(found
            .iter()
            .any(|r| r.0 == "Hotkeys" && r.1 == "New canvas"));
        assert!(!found.iter().any(|r| r.1 == "Bold"));
        assert!(search_results("zzzz", &[]).is_empty());
        let many: Vec<String> = (0..100).map(|i| format!("Command {i}")).collect();
        assert_eq!(search_results("command", &many).len(), 40);
        // Every page named in the catalog exists in Settings.
        for (page, _, _) in SEARCH_ROWS {
            assert!(
                [
                    "Appearance",
                    "Writing",
                    "Spelling",
                    "Files",
                    "Daily notes",
                    "Templates",
                    "Hotkeys",
                    "Workflow",
                    "Canvas",
                    // Toolbar slice.
                    "Toolbar"
                ]
                .contains(page),
                "{page}"
            );
        }
    }

    #[test]
    fn a_theme_becomes_token_overrides_with_a_readable_accent() {
        let loaded = theme_file::parse(
            r##"{"light":{"paper":"#f0e8d8","desk":"#e0d6c2","accent":"#ffcc00"},"radii":{"controls":3},"sizes":{"interface":15}}"##,
        )
        .unwrap();
        let o = overrides(Some(&loaded.theme), "", 0);
        let paper = o.colors.iter().find(|(n, _)| *n == "paper").unwrap();
        assert_eq!(paper.1[0], Some(Color32::from_rgb(0xf0, 0xe8, 0xd8)));
        assert_eq!(paper.1[1], None, "dark paper stays built in");
        assert!(o.colors.iter().any(|(n, _)| *n == "nav"));
        assert_eq!((o.control_radius, o.interface_size), (Some(3), Some(15.0)));
        assert!(o.accent.is_some(), "a pale accent is made readable");
        // The Settings colour applies when the theme names no accent.
        let plain = overrides(None, "#008080", 0);
        assert!(plain.accent.is_some() && plain.colors.is_empty());
        assert!(overrides(None, "", 0) == theme::Overrides::default());
    }
}
