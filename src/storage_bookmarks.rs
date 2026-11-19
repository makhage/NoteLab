//! Bookmarks beside the other notebook preferences, revision-checked.
//! Version 2 files (panes slice) are written only when needed.
use super::*;
use crate::bookmarks::{Bookmarks, Document, SavedBookmarks};

const PATH: &str = ".note-lab/bookmarks.json";
const MAX_BYTES: u64 = 128 * 1024;

impl Vault {
    pub fn bookmarks(&self) -> Result<SavedBookmarks> {
        let _lock = self.lock()?;
        self.read_bookmarks()
    }
    fn read_bookmarks(&self) -> Result<SavedBookmarks> {
        let path = self.safe_path(PATH)?;
        match fs::symlink_metadata(&path) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                return Ok(SavedBookmarks::default())
            }
            Err(e) => return Err(e.into()),
            Ok(m) if !m.is_file() || m.len() > MAX_BYTES => {
                return Err(Error::Invalid(
                    "Bookmarks must be a regular file smaller than 128 KiB".into(),
                ));
            }
            Ok(_) => {}
        }
        let mut bytes = Vec::new();
        File::open(path)?
            .take(MAX_BYTES + 1)
            .read_to_end(&mut bytes)?;
        if bytes.len() as u64 > MAX_BYTES {
            return Err(Error::Invalid("Bookmarks exceed 128 KiB".into()));
        }
        let text = std::str::from_utf8(&bytes)
            .map_err(|_| Error::Invalid("Bookmarks are not UTF-8".into()))?;
        let document: Document = serde_json::from_str(text)?;
        // Panes slice: version 1, or version 2 (groups, more kinds, titles).
        document.check()?;
        Ok(SavedBookmarks {
            settings: document.bookmarks,
            revision: Some(revision(text)),
        })
    }
    pub fn save_bookmarks(
        &self,
        expected: Option<&str>,
        settings: &Bookmarks,
    ) -> Result<SavedBookmarks> {
        settings.validate()?;
        let _lock = self.lock()?;
        let current = self.read_bookmarks()?;
        if current.revision.as_deref() != expected {
            return Err(Error::Invalid("Bookmarks changed in another window or program. Reopen the notebook to load them before changing bookmarks.".into()));
        }
        // The oldest version that holds these bookmarks (panes slice), so
        // earlier builds keep reading files with only headings and searches.
        let text = serde_json::to_string_pretty(&Document {
            version: settings.version(),
            bookmarks: settings.clone(),
        })? + "\n";
        let path = self.safe_path(PATH)?;
        atomic_write(&path, text.as_bytes(), expected.is_none())?;
        Ok(SavedBookmarks {
            settings: settings.clone(),
            revision: Some(revision(&text)),
        })
    }
}
