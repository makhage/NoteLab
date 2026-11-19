//! Workflow slice: settings for unique notes, the note composer, file
//! recovery, the command palette and canvases. Each section keeps the
//! fields it does not know (`extra`), like the rest of `settings.json`, and
//! stores choices as words, so older and newer builds share the file.
use crate::settings::{Extra, MAX_TEXT};
use serde::{Deserialize, Serialize};

/// Pinned palette commands kept, at most.
pub const MAX_PINNED: usize = 40;
/// Longest snapshot interval and history length accepted (minutes, days).
pub const MAX_INTERVAL_MINUTES: u32 = 24 * 60;
pub const MAX_KEEP_DAYS: u32 = 3650;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct UniqueNotes {
    /// Date pattern for the name (`date_format` tokens).
    pub prefix: String,
    /// A note path to start new unique notes from; empty: none.
    pub template: String,
    /// Folder for unique notes; empty: where new notes go.
    pub folder: String,
    #[serde(flatten)]
    pub extra: Extra,
}
impl Default for UniqueNotes {
    fn default() -> Self {
        Self {
            prefix: "YYYYMMDDHHmm".into(),
            template: String::new(),
            folder: String::new(),
            extra: Extra::new(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Composer {
    /// What replaces extracted text: `"link"`, `"embed"` or `"none"`.
    pub after_extract: String,
    #[serde(flatten)]
    pub extra: Extra,
}
impl Default for Composer {
    fn default() -> Self {
        Self {
            after_extract: "link".into(),
            extra: Extra::new(),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Recovery {
    /// Saved copies of one note closer together than this are thinned to
    /// one; 0 keeps a copy of every save.
    pub interval_minutes: u32,
    /// Copies older than this are removed (each note keeps its newest);
    /// 0 keeps them all.
    pub keep_days: u32,
    #[serde(flatten)]
    pub extra: Extra,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Palette {
    /// Command ids shown first in the palette, in order.
    pub pinned: Vec<String>,
    #[serde(flatten)]
    pub extra: Extra,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Canvas {
    /// Folder for new canvases; empty: the notebook folder.
    pub folder: String,
    pub snap_to_grid: bool,
    pub snap_to_cards: bool,
    /// What the scroll wheel does: `"pan"` (⌘ zooms) or `"zoom"` (⌘ pans).
    pub scroll: String,
    #[serde(flatten)]
    pub extra: Extra,
}
impl Default for Canvas {
    fn default() -> Self {
        Self {
            folder: String::new(),
            snap_to_grid: false,
            snap_to_cards: true,
            scroll: "pan".into(),
            extra: Extra::new(),
        }
    }
}

fn short(s: &str) -> bool {
    s.chars().count() <= MAX_TEXT && !s.contains('\0')
}

/// Structural bounds of the workflow sections (values a newer build may
/// write are accepted and interpreted where they are used).
pub fn valid(
    unique: &UniqueNotes,
    composer: &Composer,
    recovery: &Recovery,
    palette: &Palette,
    canvas: &Canvas,
) -> bool {
    let extras = [
        &unique.extra,
        &composer.extra,
        &recovery.extra,
        &palette.extra,
        &canvas.extra,
    ];
    [
        &unique.prefix,
        &unique.template,
        &unique.folder,
        &composer.after_extract,
        &canvas.folder,
        &canvas.scroll,
    ]
    .iter()
    .all(|s| short(s))
        && palette.pinned.len() <= MAX_PINNED
        && palette
            .pinned
            .iter()
            .all(|id| !id.trim().is_empty() && short(id))
        && extras
            .iter()
            .all(|e| e.len() <= 200 && e.keys().all(|k| short(k)))
}

#[cfg(test)]
mod tests {
    use crate::settings::Settings;

    #[test]
    fn workflow_sections_default_round_trip_and_keep_newer_fields() {
        let s = Settings::default();
        assert_eq!(s.unique_notes.prefix, "YYYYMMDDHHmm");
        assert_eq!(s.composer.after_extract, "link");
        assert_eq!(s.recovery.interval_minutes, 0);
        assert!(s.canvas.snap_to_cards && !s.canvas.snap_to_grid);
        let old: Settings = serde_json::from_str(r#"{"version":1}"#).unwrap();
        assert_eq!(old, s);
        let newer: Settings = serde_json::from_str(
            r#"{"palette":{"pinned":["Search"],"sort":"recent"},"canvas":{"scroll":"zoom","minimap":true}}"#,
        )
        .unwrap();
        newer.validate().unwrap();
        assert_eq!(newer.palette.pinned, ["Search"]);
        let out = serde_json::to_value(&newer).unwrap();
        assert_eq!(out["palette"]["sort"], "recent");
        assert_eq!(out["canvas"]["minimap"], true);
        let mut many = Settings::default();
        many.palette.pinned = vec!["Search".into(); super::MAX_PINNED + 1];
        assert!(many.validate().is_err());
    }
}
