use super::*;
use crate::pins::{Document, PinnedNotes, SavedPinnedNotes};
const PATH: &str = ".note-lab/pinned-notes.json";
const MAX_BYTES: u64 = 16 * 1024;

impl Vault {
    pub fn pinned_notes(&self) -> Result<SavedPinnedNotes> {
        let _lock = self.lock()?;
        self.read_pinned_notes()
    }
    fn read_pinned_notes(&self) -> Result<SavedPinnedNotes> {
        let path = self.safe_path(PATH)?;
        match fs::symlink_metadata(&path) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                return Ok(SavedPinnedNotes::default())
            }
            Err(e) => return Err(e.into()),
            Ok(m) if !m.is_file() || m.len() > MAX_BYTES => {
                return Err(Error::Invalid(
                    "Pinned notes must be a regular file of at most 16 KiB".into(),
                ))
            }
            Ok(_) => {}
        }
        let mut bytes = Vec::new();
        File::open(path)?
            .take(MAX_BYTES + 1)
            .read_to_end(&mut bytes)?;
        if bytes.len() as u64 > MAX_BYTES {
            return Err(Error::Invalid("Pinned notes exceed 16 KiB".into()));
        }
        let text = std::str::from_utf8(&bytes)
            .map_err(|_| Error::Invalid("Pinned notes are not UTF-8".into()))?;
        let document: Document = serde_json::from_str(text)?;
        if document.version != 1 {
            return Err(Error::Invalid("Unsupported pinned notes version".into()));
        }
        document.pins.validate()?;
        Ok(SavedPinnedNotes {
            settings: document.pins,
            revision: Some(revision(text)),
        })
    }
    pub fn save_pinned_notes(
        &self,
        expected: Option<&str>,
        settings: &PinnedNotes,
    ) -> Result<SavedPinnedNotes> {
        settings.validate()?;
        let _lock = self.lock()?;
        let current = self.read_pinned_notes()?;
        if current.revision.as_deref() != expected {
            return Err(Error::Invalid("Pinned notes changed in another window or program. Reopen the notebook before saving changes.".into()));
        }
        let text = serde_json::to_string_pretty(&Document {
            version: 1,
            pins: settings.clone(),
        })? + "\n";
        atomic_write(&self.safe_path(PATH)?, text.as_bytes(), expected.is_none())?;
        Ok(SavedPinnedNotes {
            settings: settings.clone(),
            revision: Some(revision(&text)),
        })
    }
}
