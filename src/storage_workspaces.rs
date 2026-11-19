//! Workspaces beside the other notebook preferences, revision-checked.
use super::*;
use crate::workspaces::{Document, SavedWorkspaces, Workspaces};

const PATH: &str = ".note-lab/workspaces.json";
const MAX_BYTES: u64 = 128 * 1024;

impl Vault {
    pub fn workspaces(&self) -> Result<SavedWorkspaces> {
        let _lock = self.lock()?;
        self.read_workspaces()
    }
    fn read_workspaces(&self) -> Result<SavedWorkspaces> {
        let path = self.safe_path(PATH)?;
        match fs::symlink_metadata(&path) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                return Ok(SavedWorkspaces::default())
            }
            Err(e) => return Err(e.into()),
            Ok(m) if !m.is_file() || m.len() > MAX_BYTES => {
                return Err(Error::Invalid(
                    "Workspaces must be a regular file smaller than 128 KiB".into(),
                ));
            }
            Ok(_) => {}
        }
        let mut bytes = Vec::new();
        File::open(path)?
            .take(MAX_BYTES + 1)
            .read_to_end(&mut bytes)?;
        if bytes.len() as u64 > MAX_BYTES {
            return Err(Error::Invalid("Workspaces exceed 128 KiB".into()));
        }
        let text = std::str::from_utf8(&bytes)
            .map_err(|_| Error::Invalid("Workspaces are not UTF-8".into()))?;
        let document: Document = serde_json::from_str(text)?;
        if document.version != 1 {
            return Err(Error::Invalid("Unsupported workspaces version".into()));
        }
        document.workspaces.validate()?;
        Ok(SavedWorkspaces {
            settings: document.workspaces,
            revision: Some(revision(text)),
        })
    }
    pub fn save_workspaces(
        &self,
        expected: Option<&str>,
        settings: &Workspaces,
    ) -> Result<SavedWorkspaces> {
        settings.validate()?;
        let _lock = self.lock()?;
        let current = self.read_workspaces()?;
        if current.revision.as_deref() != expected {
            return Err(Error::Invalid("Workspaces changed in another window or program. Reopen the notebook to load them before changing workspaces.".into()));
        }
        let text = serde_json::to_string_pretty(&Document {
            version: 1,
            workspaces: settings.clone(),
        })? + "\n";
        let path = self.safe_path(PATH)?;
        atomic_write(&path, text.as_bytes(), expected.is_none())?;
        Ok(SavedWorkspaces {
            settings: settings.clone(),
            revision: Some(revision(&text)),
        })
    }
}
