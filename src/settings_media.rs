//! Media slice: how animated pictures play, kept in the notebook's settings
//! (`.note-lab/settings.json`, section `media`). Like the other sections it
//! keeps fields a newer build wrote and reads unknown words as the default.
use crate::settings::Extra;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Media {
    /// GIF, animated WebP and animated PNG pictures play by themselves.
    pub play_animations: bool,
    /// `"system"` (follow macOS's Reduce motion), `"on"` or `"off"`. With
    /// motion reduced, animations wait on their first frame for a click.
    pub reduce_motion: String,
    #[serde(flatten)]
    pub extra: Extra,
}
impl Default for Media {
    fn default() -> Self {
        Self {
            play_animations: true,
            reduce_motion: "system".into(),
            extra: Extra::new(),
        }
    }
}
impl Media {
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }
    /// Structural bounds, as for the other sections.
    pub fn valid(&self) -> bool {
        self.reduce_motion.chars().count() <= 40 && self.extra.len() <= 200
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn media_settings_default_and_keep_newer_fields() {
        let old: Media = serde_json::from_str("{}").unwrap();
        assert!(old.play_animations && old.reduce_motion == "system" && old.is_default());
        let newer: Media = serde_json::from_str(
            r#"{"play_animations":false,"reduce_motion":"sometimes","hologram":2}"#,
        )
        .unwrap();
        assert!(!newer.play_animations && !newer.is_default() && newer.valid());
        let back = serde_json::to_value(&newer).unwrap();
        assert_eq!(back["hologram"], 2);
        assert_eq!(back["reduce_motion"], "sometimes");
    }
}
