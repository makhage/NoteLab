//! Shell slice: optional features and appearance extras, kept in the
//! notebook's settings (`.note-lab/settings.json`, sections `features` and
//! `look`). Like the rest of the settings, both keep fields a newer build
//! wrote, and treat values they do not know as the default.
use crate::settings::Extra;
use serde::{Deserialize, Serialize};

/// Optional features: (key in settings, label, what turning it off hides).
/// Turning a feature off hides its commands, menu items and views; it never
/// deletes or changes a file.
pub const FEATURES: [(&str, &str, &str); 17] = [
    (
        "daily_notes",
        "Daily notes",
        "Today's note, and stepping to the previous or next day.",
    ),
    (
        "templates",
        "Templates",
        "Insert template, current date and current time.",
    ),
    (
        "unique_notes",
        "Unique notes",
        "New notes named by the moment they were made.",
    ),
    (
        "note_composer",
        "Note composer",
        "Merging notes, and extracting a selection or heading.",
    ),
    ("slides", "Slides", "Presenting a note as slides."),
    (
        "canvas",
        "Canvas",
        "Boards of cards and arrows. .canvas files stay in the notebook.",
    ),
    (
        "bases",
        "Bases",
        "The properties table and .base views. .base files stay in the notebook.",
    ),
    (
        "page_preview",
        "Page preview",
        "A note's excerpt when the pointer rests on a link.",
    ),
    (
        "word_count",
        "Word count",
        "The note's word count in the status bar.",
    ),
    (
        "slash_menu",
        "Slash menu",
        "Typing / in Write view lists commands to insert.",
    ),
    (
        "bookmarks",
        "Bookmarks",
        "The bookmarks list and bookmark commands. Saved bookmarks are kept.",
    ),
    ("graph", "Graph", "The graph view and linked local graphs."),
    (
        "outline",
        "Outline",
        "The outline view of a note's headings.",
    ),
    ("tags_pane", "Tags pane", "The list of tags in the sidebar."),
    (
        "file_recovery",
        "File recovery",
        "Browsing saved history. Copies are still kept when you save.",
    ),
    (
        "spellcheck",
        "Spellcheck",
        "Underlining words the spelling dictionary does not know.",
    ),
    // Toolbar slice.
    (
        "editing_toolbar",
        "Editing toolbar",
        "The formatting toolbar in Write view. Its commands stay in the palette.",
    ),
];

/// Longest kept text value, in characters.
const MAX_TEXT: usize = 240;
/// Feature keys kept as off, at most (unknown keys from newer builds too).
pub const MAX_OFF: usize = 64;

fn short(s: &str) -> bool {
    s.chars().count() <= MAX_TEXT && !s.contains('\0')
}

/// Which optional features are turned off (every feature is on by default).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Features {
    /// Keys of features turned off; keys this build does not know are kept.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub off: Vec<String>,
    #[serde(flatten)]
    pub extra: Extra,
}
impl Features {
    pub fn on(&self, key: &str) -> bool {
        !self.off.iter().any(|k| k == key)
    }
    pub fn set(&mut self, key: &str, on: bool) {
        self.off.retain(|k| k != key);
        if !on {
            self.off.push(key.to_owned());
        }
    }
}

/// Appearance extras: fonts chosen from the system, a free accent colour and
/// ⌘-scroll for text size.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Look {
    /// An installed font's name for the interface ("" for the system face).
    pub interface_font: String,
    /// An installed font's name for code and Source mode ("" for Menlo).
    pub mono_font: String,
    /// `#rrggbb` used instead of the accent preset ("" for the preset).
    pub accent_color: String,
    /// ⌘-scroll (or pinch) over a note changes the text size.
    pub scroll_text_size: bool,
    #[serde(flatten)]
    pub extra: Extra,
}
impl Default for Look {
    fn default() -> Self {
        Self {
            interface_font: String::new(),
            mono_font: String::new(),
            accent_color: String::new(),
            scroll_text_size: true,
            extra: Extra::new(),
        }
    }
}

/// `#rgb` or `#rrggbb` (any case) as a colour.
pub fn parse_hex(text: &str) -> Option<[u8; 3]> {
    let hex = text.trim().strip_prefix('#')?;
    if !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let digit = |i: usize| u8::from_str_radix(&hex[i..i + 1], 16).ok();
    match hex.len() {
        3 => Some([digit(0)? * 17, digit(1)? * 17, digit(2)? * 17]),
        6 => Some([
            u8::from_str_radix(&hex[0..2], 16).ok()?,
            u8::from_str_radix(&hex[2..4], 16).ok()?,
            u8::from_str_radix(&hex[4..6], 16).ok()?,
        ]),
        _ => None,
    }
}

/// A colour as `#rrggbb`.
pub fn hex(rgb: [u8; 3]) -> String {
    format!("#{:02x}{:02x}{:02x}", rgb[0], rgb[1], rgb[2])
}

/// Structural bounds for both sections.
pub fn valid(features: &Features, look: &Look) -> bool {
    features.off.len() <= MAX_OFF
        && features.off.iter().all(|k| short(k))
        && features.extra.len() <= 200
        && [&look.interface_font, &look.mono_font, &look.accent_color]
            .into_iter()
            .all(|s| short(s))
        && (look.accent_color.is_empty() || parse_hex(&look.accent_color).is_some())
        && look.extra.len() <= 200
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn features_default_on_and_unknown_keys_survive() {
        let mut f = Features::default();
        assert!(FEATURES.iter().all(|(k, _, _)| f.on(k)));
        f.set("canvas", false);
        f.set("canvas", false);
        assert_eq!(f.off, ["canvas"]);
        assert!(!f.on("canvas") && f.on("graph"));
        f.set("canvas", true);
        assert!(f.off.is_empty());
        let newer: Features = serde_json::from_str(r#"{"off":["hologram"],"beta":1}"#).unwrap();
        assert!(!newer.on("hologram"));
        let back = serde_json::to_value(&newer).unwrap();
        assert_eq!(back["beta"], 1);
        assert!(valid(&newer, &Look::default()));
        let many = Features {
            off: vec!["x".into(); MAX_OFF + 1],
            ..Default::default()
        };
        assert!(!valid(&many, &Look::default()));
    }

    #[test]
    fn colours_parse_in_short_and_long_form() {
        assert_eq!(parse_hex("#fff"), Some([255, 255, 255]));
        assert_eq!(parse_hex("#3355CC"), Some([0x33, 0x55, 0xcc]));
        assert_eq!(hex([0x33, 0x55, 0xcc]), "#3355cc");
        for bad in ["", "fff", "#ffff", "#gggggg", "#12345", "#+1+2+3"] {
            assert_eq!(parse_hex(bad), None, "{bad}");
        }
        let mut look = Look::default();
        look.accent_color = "teal".into();
        assert!(!valid(&Features::default(), &look));
        look.accent_color = "#008080".into();
        assert!(valid(&Features::default(), &look));
        // Older files without the sections read as defaults.
        let old: Look = serde_json::from_str("{}").unwrap();
        assert!(old.scroll_text_size && old.interface_font.is_empty());
    }
}
