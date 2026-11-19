//! Notebook settings beside the other preferences, revision-checked.
use super::*;
use crate::settings::{SavedSettings, Settings, FORMAT};

const PATH: &str = ".note-lab/settings.json";
const MAX_BYTES: u64 = 64 * 1024;

impl Vault {
    pub fn settings(&self) -> Result<SavedSettings> {
        let _lock = self.lock()?;
        self.read_settings()
    }
    fn read_settings(&self) -> Result<SavedSettings> {
        let path = self.safe_path(PATH)?;
        match fs::symlink_metadata(&path) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                return Ok(SavedSettings::default())
            }
            Err(e) => return Err(e.into()),
            Ok(m) if !m.is_file() || m.len() > MAX_BYTES => {
                return Err(Error::Invalid(
                    "Settings must be a regular file smaller than 64 KiB".into(),
                ));
            }
            Ok(_) => {}
        }
        let mut bytes = Vec::new();
        File::open(path)?
            .take(MAX_BYTES + 1)
            .read_to_end(&mut bytes)?;
        if bytes.len() as u64 > MAX_BYTES {
            return Err(Error::Invalid("Settings exceed 64 KiB".into()));
        }
        let text = std::str::from_utf8(&bytes)
            .map_err(|_| Error::Invalid("Settings are not UTF-8".into()))?;
        let settings: Settings = serde_json::from_str(text)?;
        settings.validate()?;
        // A file this build may not change is not loaded: its fields could
        // mean something else now, and saving would replace it.
        settings.writable()?;
        Ok(SavedSettings {
            settings,
            revision: Some(revision(text)),
        })
    }
    /// Replace the settings file, only if it is still the `expected`
    /// revision (`None`: only if there is none yet).
    pub fn save_settings(
        &self,
        expected: Option<&str>,
        settings: &Settings,
    ) -> Result<SavedSettings> {
        settings.validate()?;
        settings.writable()?;
        let _lock = self.lock()?;
        let current = self.read_settings()?;
        if current.revision.as_deref() != expected {
            return Err(Error::Invalid("Settings changed in another window or program. Reopen the notebook to load them before changing settings.".into()));
        }
        let mut stored = settings.clone();
        // Keep the newest format that ever wrote the file.
        stored.version = stored.version.max(FORMAT);
        let text = serde_json::to_string_pretty(&stored)? + "\n";
        if text.len() as u64 > MAX_BYTES {
            return Err(Error::Invalid("Settings would exceed 64 KiB".into()));
        }
        let path = self.safe_path(PATH)?;
        atomic_write(&path, text.as_bytes(), expected.is_none())?;
        Ok(SavedSettings {
            settings: stored,
            revision: Some(revision(&text)),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    fn notebook() -> (tempfile::TempDir, Vault) {
        let dir = tempfile::tempdir().unwrap();
        let vault = Vault::open(dir.path()).unwrap();
        (dir, vault)
    }

    #[test]
    fn settings_round_trip_and_a_stale_revision_is_refused() {
        let (dir, vault) = notebook();
        let first = vault.settings().unwrap();
        assert!(first.revision.is_none());
        assert_eq!(first.settings, Settings::default());
        let mut next = first.settings.clone();
        next.appearance.theme = "dark".into();
        next.hotkeys.insert("Search".into(), vec!["Cmd+J".into()]);
        let saved = vault.save_settings(None, &next).unwrap();
        assert_eq!(vault.settings().unwrap().settings, next);
        assert_eq!(vault.settings().unwrap().revision, saved.revision);
        // Creating again without a revision does not replace the file.
        assert!(vault.save_settings(None, &Settings::default()).is_err());
        // A change made elsewhere makes this window's revision stale.
        let mut elsewhere = next.clone();
        elsewhere.editor.spellcheck = false;
        let newer = vault
            .save_settings(saved.revision.as_deref(), &elsewhere)
            .unwrap();
        let mut mine = next.clone();
        mine.appearance.accent = "teal".into();
        let error = vault
            .save_settings(saved.revision.as_deref(), &mine)
            .unwrap_err()
            .to_string();
        assert!(error.contains("changed in another window"), "{error}");
        assert_eq!(vault.settings().unwrap().settings, elsewhere);
        vault
            .save_settings(newer.revision.as_deref(), &mine)
            .unwrap();
        let text = fs::read_to_string(dir.path().join(PATH)).unwrap();
        assert!(text.contains("\"accent\": \"teal\""), "{text}");
    }

    #[test]
    fn an_older_build_keeps_what_a_newer_one_wrote() {
        let (dir, vault) = notebook();
        let path = dir.path().join(PATH);
        fs::write(
            &path,
            r#"{"version": 4, "compatible": 1, "cloud": {"provider": "none"},
                "appearance": {"theme": "dark", "contrast": "high"},
                "hotkeys": {"Search": ["Cmd+J"], "future": ["Cmd+F13"]}}"#,
        )
        .unwrap();
        let loaded = vault.settings().unwrap();
        let mut changed = loaded.settings.clone();
        changed.daily.folder = "Journal".into();
        vault
            .save_settings(loaded.revision.as_deref(), &changed)
            .unwrap();
        let json: Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(json["version"], 4);
        assert_eq!(json["cloud"]["provider"], "none");
        assert_eq!(json["appearance"]["contrast"], "high");
        assert_eq!(json["appearance"]["theme"], "dark");
        assert_eq!(json["hotkeys"]["future"][0], "Cmd+F13");
        assert_eq!(json["daily"]["folder"], "Journal");
    }

    #[test]
    fn damaged_incompatible_or_linked_files_are_never_replaced() {
        let (dir, vault) = notebook();
        let path = dir.path().join(PATH);
        for text in [
            "not json",
            r#"{"version": 9, "compatible": 9}"#,
            r#"{"appearance": {"text_size": "large"}}"#,
        ] {
            fs::write(&path, text).unwrap();
            assert!(vault.settings().is_err(), "{text}");
            let revision = Some(crate::revision(text));
            assert!(vault
                .save_settings(revision.as_deref(), &Settings::default())
                .is_err());
            assert_eq!(fs::read_to_string(&path).unwrap(), text);
        }
        fs::remove_file(&path).unwrap();
        #[cfg(unix)]
        {
            let outside = tempfile::tempdir().unwrap();
            let target = outside.path().join("settings.json");
            fs::write(&target, "{}").unwrap();
            std::os::unix::fs::symlink(&target, &path).unwrap();
            assert!(vault.settings().is_err());
            assert!(vault.save_settings(None, &Settings::default()).is_err());
            assert_eq!(fs::read_to_string(&target).unwrap(), "{}");
        }
    }
}
