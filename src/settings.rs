//! Notebook settings (`.note-lab/settings.json`): appearance, writing,
//! files, daily notes, templates and custom shortcuts, kept per notebook,
//! bounded, validated and revision-checked like the other preferences.
//!
//! The format is built to be shared by older and newer Note Lab builds:
//!
//! - Every section, and the file itself, keeps the fields it does not know
//!   (`extra`), and writes them back unchanged, so a setting added by a newer
//!   build survives a save from an older one.
//! - Choices are stored as words (`"dark"`, `"serif"`), not as enums, so a
//!   newer value is kept as written; this build treats it as the default.
//! - `version` is the newest format that wrote the file, and `compatible` is
//!   the oldest format that may still change it. A file whose `compatible`
//!   is newer than this build is read-only here: it is never replaced.
use crate::{Error, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

/// The format this build reads and writes.
pub const FORMAT: u32 = 1;
/// Longest kept text value, in characters.
pub const MAX_TEXT: usize = 240;
/// Commands with custom shortcuts, at most.
pub const MAX_HOTKEYS: usize = 400;
/// Shortcuts kept for one command, at most.
pub const MAX_CHORDS: usize = 4;
/// Fields kept from newer builds, per section, at most.
const MAX_EXTRA: usize = 200;
/// Editing slice: learned spelling words kept, at most.
pub const MAX_LEARNED: usize = 2000;
/// Vim slice: key-mapping lines kept, at most.
pub const MAX_VIM_KEYS: usize = 64;

/// Fields this build does not know, kept as written.
pub type Extra = BTreeMap<String, Value>;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Appearance {
    /// `"system"`, `"light"` or `"dark"`.
    pub theme: String,
    /// An accent preset name (`"ink"`, `"teal"`, …).
    pub accent: String,
    /// Body text size in points for notes (Write and Read views).
    pub text_size: f32,
    /// `"sans"` or `"serif"`.
    pub reading_font: String,
    #[serde(flatten)]
    pub extra: Extra,
}
impl Default for Appearance {
    fn default() -> Self {
        Self {
            theme: "system".into(),
            accent: "ink".into(),
            text_size: DEFAULT_TEXT_SIZE,
            reading_font: "sans".into(),
            extra: Extra::new(),
        }
    }
}
pub const DEFAULT_TEXT_SIZE: f32 = 16.0;
pub const MIN_TEXT_SIZE: f32 = 12.0;
pub const MAX_TEXT_SIZE: f32 = 28.0;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Editor {
    pub spellcheck: bool,
    pub auto_pair: bool,
    pub readable_line_length: bool,
    pub smart_lists: bool,
    /// `"keep"` (the view in use), `"write"` or `"read"`.
    pub default_view: String,
    /// Preview slice: Live Preview draws pictures, tables, embeds and math
    /// while writing (their Markdown shows where the caret is).
    pub render_widgets: bool,
    /// Render slice: the note's file name above its text, editable.
    pub inline_title: bool,
    /// Render slice: front matter in the Read view: `"visible"`,
    /// `"hidden"` or `"source"`.
    pub properties_in_document: String,
    /// Editing slice: line numbers in the Write view's gutter.
    pub line_numbers: bool,
    /// Editing slice: guides under nested list levels.
    pub indent_guides: bool,
    /// Editing slice: Tab indents list items with a tab (else spaces).
    pub indent_tabs: bool,
    /// Editing slice: spaces per level when not using tabs (2, 4 or 8;
    /// anything else reads as 4).
    pub indent_width: u32,
    /// Editing slice: typing `**`, `==`, `~~` or a backtick adds the
    /// closing marks.
    pub pair_markdown: bool,
    /// Editing slice: paste the clipboard's HTML as Markdown.
    pub paste_html: bool,
    /// Editing slice: `"live"` (Live Preview) or `"source"`.
    pub editing_mode: String,
    /// Editing slice: words taught with "Learn spelling" in Note Lab.
    pub learned_words: Vec<String>,
    /// Vim slice: Vim key bindings in the Write view.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub vim_bindings: bool,
    /// Vim slice: vimrc-style mapping lines (`imap jk <Esc>`).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub vim_mappings: Vec<String>,
    #[serde(flatten)]
    pub extra: Extra,
}
impl Default for Editor {
    fn default() -> Self {
        Self {
            spellcheck: true,
            auto_pair: true,
            readable_line_length: true,
            smart_lists: true,
            default_view: "keep".into(),
            render_widgets: true,
            inline_title: true,
            properties_in_document: "visible".into(),
            line_numbers: false,
            indent_guides: true,
            indent_tabs: true,
            indent_width: 4,
            pair_markdown: true,
            paste_html: true,
            editing_mode: "live".into(),
            learned_words: Vec::new(),
            vim_bindings: false,
            vim_mappings: Vec::new(),
            extra: Extra::new(),
        }
    }
}
impl Editor {
    /// Editing slice: spaces per indent level (2, 4 or 8).
    pub fn indent_width(&self) -> usize {
        match self.indent_width {
            2 => 2,
            8 => 8,
            _ => 4,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Files {
    /// `"root"`, `"current"` (the open note's folder) or `"folder"`.
    pub new_notes: String,
    /// Used when `new_notes` is `"folder"`.
    pub new_note_folder: String,
    /// Where dropped and pasted files are copied.
    pub attachments: String,
    /// Links slice: new links are written as `[[wikilinks]]` (else Markdown).
    pub wikilinks: bool,
    /// Links slice: `"shortest"`, `"relative"` or `"absolute"` (see
    /// `link_format::PathFormat`).
    pub link_format: String,
    // Files slice: the tree, deleting, exclusions and attachment places.
    /// The tree's order (`crate::files::SortOrder` words).
    pub sort: String,
    /// Canvases, bases and attachments appear in the tree beside notes.
    pub show_all_types: bool,
    /// `"notebook"` (the notebook trash), `"system"` or `"permanent"`.
    pub deleted_files: String,
    pub confirm_delete: bool,
    /// Path patterns hidden from the tree, search, graph and suggestions.
    pub excluded: Vec<String>,
    /// `"folder"` (`attachments` above), `"same"` (the note's folder) or
    /// `"subfolder"` (`attachment_subfolder` inside the note's folder).
    pub attachment_place: String,
    pub attachment_subfolder: String,
    #[serde(flatten)]
    pub extra: Extra,
}
impl Default for Files {
    fn default() -> Self {
        Self {
            new_notes: "root".into(),
            new_note_folder: String::new(),
            attachments: crate::storage::ATTACHMENT_FOLDER.into(),
            // As links were always written: Markdown, relative to the note.
            wikilinks: false,
            link_format: "relative".into(),
            sort: "name".into(),
            show_all_types: true,
            deleted_files: "notebook".into(),
            confirm_delete: true,
            excluded: Vec::new(),
            attachment_place: "folder".into(),
            attachment_subfolder: crate::storage::ATTACHMENT_FOLDER.into(),
            extra: Extra::new(),
        }
    }
}
impl Files {
    /// Links slice: how new links are written.
    pub fn link_style(&self) -> crate::link_format::LinkStyle {
        crate::link_format::LinkStyle {
            wiki: self.wikilinks,
            format: crate::link_format::PathFormat::from_word(&self.link_format),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Daily {
    /// Empty: the folder that already holds most daily notes.
    pub folder: String,
    /// File name pattern (see `date_format`).
    pub format: String,
    /// A note path; empty: `Daily` or `Daily note` in the templates folder.
    pub template: String,
    pub open_on_start: bool,
    #[serde(flatten)]
    pub extra: Extra,
}
impl Default for Daily {
    fn default() -> Self {
        Self {
            folder: String::new(),
            format: "YYYY-MM-DD".into(),
            template: String::new(),
            open_on_start: false,
            extra: Extra::new(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Templates {
    pub folder: String,
    /// Pattern for `{{date}}`.
    pub date_format: String,
    /// Pattern for `{{time}}`.
    pub time_format: String,
    #[serde(flatten)]
    pub extra: Extra,
}
impl Default for Templates {
    fn default() -> Self {
        Self {
            folder: "Templates".into(),
            date_format: "YYYY-MM-DD".into(),
            time_format: "HH:mm".into(),
            extra: Extra::new(),
        }
    }
}

/// Tabs and what opens with the notebook (session slice).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Tabs {
    /// The default file to open: `"last"` (the last session), `"new"` (a
    /// new note), `"note"` (`start_note`) or `"daily"` (today's daily note).
    pub open_on_start: String,
    /// A note path, used when `open_on_start` is `"note"`.
    pub start_note: String,
    /// Notes opened in a new tab become the active tab.
    pub focus_new: bool,
    /// `"auto"` (when a pane has two or more tabs) or `"always"`.
    pub tab_bar: String,
    #[serde(flatten)]
    pub extra: Extra,
}
impl Default for Tabs {
    fn default() -> Self {
        Self {
            open_on_start: "last".into(),
            start_note: String::new(),
            focus_new: true,
            tab_bar: "auto".into(),
            extra: Extra::new(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub version: u32,
    pub compatible: u32,
    pub appearance: Appearance,
    pub editor: Editor,
    pub files: Files,
    pub daily: Daily,
    pub templates: Templates,
    /// Session slice.
    pub tabs: Tabs,
    /// Command id → its shortcuts (`"Cmd+Shift+K"`). A command listed with
    /// no shortcuts has had its built-in one removed. Commands and shortcuts
    /// this build does not know are kept as written.
    pub hotkeys: BTreeMap<String, Vec<String>>,
    // Workflow slice: unique notes, note composer, file recovery, palette, canvas.
    pub unique_notes: crate::settings_workflow::UniqueNotes,
    pub composer: crate::settings_workflow::Composer,
    pub recovery: crate::settings_workflow::Recovery,
    pub palette: crate::settings_workflow::Palette,
    pub canvas: crate::settings_workflow::Canvas,
    /// Panes slice: backlinks in the document, page previews.
    #[serde(skip_serializing_if = "crate::panes::PaneSettings::is_default")]
    pub panes: crate::panes::PaneSettings,
    // Shell slice: optional features and appearance extras.
    pub features: crate::settings_shell::Features,
    pub look: crate::settings_shell::Look,
    /// Media slice: how animated pictures play.
    #[serde(skip_serializing_if = "crate::settings_media::Media::is_default")]
    pub media: crate::settings_media::Media,
    /// Toolbar slice: the editing toolbar (written once changed).
    #[serde(skip_serializing_if = "crate::settings_toolbar::Toolbar::is_default")]
    pub toolbar: crate::settings_toolbar::Toolbar,
    #[serde(flatten)]
    pub extra: Extra,
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            version: FORMAT,
            compatible: 1,
            appearance: Appearance::default(),
            editor: Editor::default(),
            files: Files::default(),
            daily: Daily::default(),
            templates: Templates::default(),
            tabs: Tabs::default(),
            hotkeys: BTreeMap::new(),
            unique_notes: Default::default(),
            composer: Default::default(),
            recovery: Default::default(),
            palette: Default::default(),
            canvas: Default::default(),
            panes: Default::default(),
            features: Default::default(),
            look: Default::default(),
            media: Default::default(),
            toolbar: Default::default(),
            extra: Extra::new(),
        }
    }
}

fn short(s: &str) -> bool {
    s.chars().count() <= MAX_TEXT && !s.contains('\0')
}
fn extra_ok(extra: &Extra) -> bool {
    extra.len() <= MAX_EXTRA && extra.keys().all(|k| short(k))
}

impl Settings {
    /// Structural bounds only: values a newer build may write are accepted
    /// here and interpreted (or ignored) where they are used.
    pub fn validate(&self) -> Result<()> {
        let a = &self.appearance;
        let e = &self.editor;
        let f = &self.files;
        let d = &self.daily;
        let t = &self.templates;
        let texts = [
            &a.theme,
            &a.accent,
            &a.reading_font,
            &e.default_view,
            &e.properties_in_document,
            &e.editing_mode,
            &f.new_notes,
            &f.new_note_folder,
            &f.attachments,
            &f.link_format,
            &f.sort,
            &f.deleted_files,
            &f.attachment_place,
            &f.attachment_subfolder,
            &d.folder,
            &d.format,
            &d.template,
            &t.folder,
            &t.date_format,
            &t.time_format,
            &self.tabs.open_on_start,
            &self.tabs.start_note,
            &self.tabs.tab_bar,
        ];
        let valid = texts.iter().all(|s| short(s))
            // Files slice: excluded patterns are bounded too.
            && f.excluded.len() <= crate::files::MAX_EXCLUDED
            && f.excluded.iter().all(|p| short(p))
            && a.text_size.is_finite()
            && e.learned_words.len() <= MAX_LEARNED
            && e.learned_words.iter().all(|w| short(w))
            // Vim slice.
            && e.vim_mappings.len() <= MAX_VIM_KEYS
            && e.vim_mappings.iter().all(|k| short(k))
            && self.hotkeys.len() <= MAX_HOTKEYS
            && self.hotkeys.iter().all(|(id, chords)| {
                !id.trim().is_empty()
                    && short(id)
                    && chords.len() <= MAX_CHORDS
                    && chords.iter().all(|c| c.chars().count() <= 64)
            })
            && [
                &self.extra,
                &a.extra,
                &e.extra,
                &f.extra,
                &d.extra,
                &t.extra,
                &self.tabs.extra,
            ]
            .into_iter()
            .all(extra_ok)
            // Workflow slice.
            && crate::settings_workflow::valid(
                &self.unique_notes,
                &self.composer,
                &self.recovery,
                &self.palette,
                &self.canvas,
            )
            // Panes slice.
            && self.panes.valid()
            // Shell slice.
            && crate::settings_shell::valid(&self.features, &self.look)
            // Media slice.
            && self.media.valid()
            // Toolbar slice.
            && crate::settings_toolbar::valid(&self.toolbar);
        if !valid {
            return Err(Error::Invalid(
                "Settings hold values outside the supported bounds".into(),
            ));
        }
        Ok(())
    }
    /// Whether this build may replace a file holding these settings.
    pub fn writable(&self) -> Result<()> {
        if self.compatible > FORMAT {
            return Err(Error::Invalid(format!(
                "These settings were written by a newer Note Lab (format {}) that this version cannot safely change",
                self.version.max(self.compatible)
            )));
        }
        Ok(())
    }
    /// Text size within the supported range (a newer or damaged value is clamped).
    pub fn text_size(&self) -> f32 {
        let size = self.appearance.text_size;
        if size.is_finite() {
            size.clamp(MIN_TEXT_SIZE, MAX_TEXT_SIZE)
        } else {
            DEFAULT_TEXT_SIZE
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct SavedSettings {
    pub settings: Settings,
    /// None means the file was absent, not permission to replace an existing file.
    pub revision: Option<String>,
}

/// A folder inside the notebook, as written in settings: `/` separators, no
/// leading or trailing slash, no `.`/`..` or hidden parts. Empty means the
/// notebook folder itself.
pub fn clean_folder(folder: &str) -> Result<String> {
    let trimmed = folder.trim().trim_matches('/').trim();
    if trimmed.is_empty() {
        return Ok(String::new());
    }
    let mut parts = Vec::new();
    for part in trimmed.split('/') {
        let part = part.trim();
        if part.is_empty()
            || part == "."
            || part == ".."
            || part.starts_with('.')
            || part.contains(['\\', '\0', ':'])
            || part.chars().any(char::is_control)
        {
            return Err(Error::Invalid(format!(
                "Use a folder inside this notebook, like Journal or Notes/Daily (not {trimmed})"
            )));
        }
        parts.push(part);
    }
    let joined = parts.join("/");
    if joined.chars().count() > MAX_TEXT {
        return Err(Error::Invalid("That folder name is too long".into()));
    }
    Ok(joined)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_round_trip_and_missing_fields_take_defaults() {
        let s = Settings::default();
        s.validate().unwrap();
        let text = serde_json::to_string_pretty(&s).unwrap();
        let back: Settings = serde_json::from_str(&text).unwrap();
        assert_eq!(back, s);
        // An older file without some sections or fields still reads.
        let old: Settings =
            serde_json::from_str(r#"{"version":1,"editor":{"spellcheck":false}}"#).unwrap();
        assert!(!old.editor.spellcheck);
        assert!(old.editor.auto_pair);
        assert_eq!(old.daily, Daily::default());
        assert_eq!(old.compatible, 1);
        // Session slice: files from before the tabs section open as today.
        assert_eq!(old.tabs, Tabs::default());
        assert_eq!(old.tabs.open_on_start, "last");
        assert!(old.tabs.focus_new);
        assert_eq!(old.tabs.tab_bar, "auto");
        // Editing slice: older files take the writing defaults.
        assert!(!old.editor.line_numbers && old.editor.indent_guides);
        assert!(old.editor.indent_tabs && old.editor.pair_markdown && old.editor.paste_html);
        assert_eq!(old.editor.indent_width(), 4);
        assert_eq!(old.editor.editing_mode, "live");
        let chosen: Settings = serde_json::from_str(
            r#"{"editor":{"indent_tabs":false,"indent_width":2,"editing_mode":"source","learned_words":["Kuna"]}}"#,
        )
        .unwrap();
        assert_eq!(chosen.editor.indent_width(), 2);
        assert_eq!(chosen.editor.learned_words, ["Kuna"]);
        let mut odd = chosen.clone();
        odd.editor.indent_width = 3;
        assert_eq!(odd.editor.indent_width(), 4);
        odd.editor.learned_words = vec!["w".into(); MAX_LEARNED + 1];
        assert!(odd.validate().is_err());
        // Links slice: files without the link settings keep today's links.
        let files: Settings =
            serde_json::from_str(r#"{"version":1,"files":{"new_notes":"current"}}"#).unwrap();
        assert!(!files.files.wikilinks);
        assert_eq!(
            files.files.link_style(),
            crate::link_format::LinkStyle::default()
        );
        let chosen: Settings =
            serde_json::from_str(r#"{"files":{"wikilinks":true,"link_format":"shortest"}}"#)
                .unwrap();
        assert!(chosen.files.link_style().wiki);
        assert_eq!(
            chosen.files.link_style().format,
            crate::link_format::PathFormat::Shortest
        );
    }

    #[test]
    fn unknown_fields_and_values_from_newer_builds_are_kept() {
        let newer = r#"{
            "version": 3,
            "compatible": 1,
            "sync": {"enabled": true},
            "appearance": {"theme": "sepia", "ligatures": true, "accent": "teal"},
            "editor": {"vim": {"enabled": true}},
            "daily": {"weekly": "YYYY-[W]ww"},
            "templates": {"engine": "plain"},
            "files": {"trash": "system"},
            "hotkeys": {"future-command": ["Cmd+Hyper+K"], "Search": ["Cmd+J"]}
        }"#;
        let s: Settings = serde_json::from_str(newer).unwrap();
        s.validate().unwrap();
        s.writable().unwrap();
        assert_eq!(s.appearance.theme, "sepia");
        assert_eq!(s.appearance.extra["ligatures"], Value::Bool(true));
        let mut changed = s.clone();
        changed.editor.spellcheck = false;
        let out: Value = serde_json::to_value(&changed).unwrap();
        assert_eq!(out["version"], 3);
        assert_eq!(out["sync"]["enabled"], true);
        assert_eq!(out["appearance"]["ligatures"], true);
        assert_eq!(out["appearance"]["theme"], "sepia");
        assert_eq!(out["editor"]["vim"]["enabled"], true);
        assert_eq!(out["editor"]["spellcheck"], false);
        assert_eq!(out["daily"]["weekly"], "YYYY-[W]ww");
        assert_eq!(out["templates"]["engine"], "plain");
        assert_eq!(out["files"]["trash"], "system");
        assert_eq!(out["hotkeys"]["future-command"][0], "Cmd+Hyper+K");
        // Reading what was written gives the same settings back.
        let again: Settings = serde_json::from_value(out).unwrap();
        assert_eq!(again, changed);
    }

    #[test]
    fn incompatible_formats_are_read_only_and_bounds_hold() {
        let s: Settings = serde_json::from_str(r#"{"version":2,"compatible":2}"#).unwrap();
        assert!(s.writable().is_err());
        let mut long = Settings::default();
        long.daily.folder = "x".repeat(MAX_TEXT + 1);
        assert!(long.validate().is_err());
        let mut many = Settings::default();
        many.hotkeys
            .insert("Search".into(), vec!["Cmd+J".into(); MAX_CHORDS + 1]);
        assert!(many.validate().is_err());
        let mut size = Settings::default();
        size.appearance.text_size = 400.0;
        size.validate().unwrap();
        assert_eq!(size.text_size(), MAX_TEXT_SIZE);
        size.appearance.text_size = f32::NAN;
        assert!(size.validate().is_err());
    }

    #[test]
    fn files_settings_default_round_trip_and_stay_bounded() {
        // Files slice: older files without the new fields read as defaults.
        let old: Settings =
            serde_json::from_str(r#"{"version":1,"files":{"attachments":"media"}}"#).unwrap();
        assert_eq!(old.files.attachments, "media");
        assert_eq!(old.files.sort, "name");
        assert!(old.files.show_all_types && old.files.confirm_delete);
        assert_eq!(old.files.deleted_files, "notebook");
        assert_eq!(old.files.attachment_place, "folder");
        assert!(old.files.excluded.is_empty());
        let mut s = Settings::default();
        s.files.excluded = vec!["Archive/".into(), "*.pdf".into()];
        s.files.sort = "modified-new".into();
        let back: Settings = serde_json::from_str(&serde_json::to_string(&s).unwrap()).unwrap();
        assert_eq!(back, s);
        back.validate().unwrap();
        s.files.excluded = vec!["x".into(); crate::files::MAX_EXCLUDED + 1];
        assert!(s.validate().is_err());
    }

    #[test]
    fn folders_are_cleaned_or_refused() {
        assert_eq!(clean_folder("").unwrap(), "");
        assert_eq!(clean_folder(" /Journal/ ").unwrap(), "Journal");
        assert_eq!(clean_folder("Notes / Daily").unwrap(), "Notes/Daily");
        for bad in ["../x", "a/../b", ".hidden", "a//b", "a\\b", "C:"] {
            assert!(clean_folder(bad).is_err(), "{bad}");
        }
    }
}
