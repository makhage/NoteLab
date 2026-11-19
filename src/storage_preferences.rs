//! Small, bounded, revision-checked preferences beside the identity ledger.
use super::*;
use crate::graph_preferences::{Document, GraphPreferences, SavedGraphPreferences};

const PATH: &str = ".note-lab/graph-preferences.json";
const MAX_BYTES: u64 = 16 * 1024;

impl Vault {
    pub fn graph_preferences(&self) -> Result<SavedGraphPreferences> {
        let _lock = self.lock()?;
        self.read_graph_preferences()
    }
    fn read_graph_preferences(&self) -> Result<SavedGraphPreferences> {
        let path = self.safe_path(PATH)?;
        match fs::symlink_metadata(&path) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                return Ok(SavedGraphPreferences::default())
            }
            Err(e) => return Err(e.into()),
            Ok(m) if !m.is_file() || m.len() > MAX_BYTES => {
                return Err(Error::Invalid(
                    "Graph settings must be a regular file smaller than 16 KiB".into(),
                ));
            }
            Ok(_) => {}
        }
        let mut bytes = Vec::new();
        File::open(path)?
            .take(MAX_BYTES + 1)
            .read_to_end(&mut bytes)?;
        if bytes.len() as u64 > MAX_BYTES {
            return Err(Error::Invalid("Graph settings exceed 16 KiB".into()));
        }
        let text = std::str::from_utf8(&bytes)
            .map_err(|_| Error::Invalid("Graph settings are not UTF-8".into()))?;
        let document: Document = serde_json::from_str(text)?;
        // Version 1, or version 2 (filters, groups and display choices).
        document.check()?;
        Ok(SavedGraphPreferences {
            settings: document.graph,
            revision: Some(revision(text)),
        })
    }
    pub fn save_graph_preferences(
        &self,
        expected: Option<&str>,
        settings: &GraphPreferences,
    ) -> Result<SavedGraphPreferences> {
        settings.validate()?;
        let _lock = self.lock()?;
        let current = self.read_graph_preferences()?;
        if current.revision.as_deref() != expected {
            return Err(Error::Invalid("Graph settings changed in another window or program. Reopen the notebook to load them before saving view changes.".into()));
        }
        // The oldest version that holds these choices, so earlier builds keep
        // reading files that use none of the version 2 choices.
        let text = serde_json::to_string_pretty(&Document {
            version: settings.version(),
            graph: settings.clone(),
        })? + "\n";
        if text.len() as u64 > MAX_BYTES {
            return Err(Error::Invalid("Graph settings would exceed 16 KiB".into()));
        }
        let path = self.safe_path(PATH)?;
        atomic_write(&path, text.as_bytes(), expected.is_none())?;
        Ok(SavedGraphPreferences {
            settings: settings.clone(),
            revision: Some(revision(&text)),
        })
    }
}
