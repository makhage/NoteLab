//! Panes slice: property types beside the other notebook preferences
//! (`.note-lab/types.json`, revision-checked, bounded, versioned), and
//! writing a rename or delete of a property across many notes under one
//! vault lock, each note checked against the revision it was planned from.
use super::*;
use crate::link_rewrite::SourceRewrite;
use crate::property_ops::{PropertyTypes, SavedTypes};

const PATH: &str = ".note-lab/types.json";
const MAX_BYTES: u64 = 64 * 1024;

/// What a multi-note property change did.
pub struct RewriteReport {
    pub snapshot: Snapshot,
    /// Paths of the notes that were written.
    pub notes_updated: Vec<String>,
    /// (path, error) for notes left as they were.
    pub failed: Vec<(String, String)>,
}

impl Vault {
    pub fn property_types(&self) -> Result<SavedTypes> {
        let _lock = self.lock()?;
        self.read_property_types()
    }
    fn read_property_types(&self) -> Result<SavedTypes> {
        let path = self.safe_path(PATH)?;
        match fs::symlink_metadata(&path) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(SavedTypes::default()),
            Err(e) => return Err(e.into()),
            Ok(m) if !m.is_file() || m.len() > MAX_BYTES => {
                return Err(Error::Invalid(
                    "Property types must be a regular file smaller than 64 KiB".into(),
                ));
            }
            Ok(_) => {}
        }
        let mut bytes = Vec::new();
        File::open(path)?
            .take(MAX_BYTES + 1)
            .read_to_end(&mut bytes)?;
        if bytes.len() as u64 > MAX_BYTES {
            return Err(Error::Invalid("Property types exceed 64 KiB".into()));
        }
        let text = std::str::from_utf8(&bytes)
            .map_err(|_| Error::Invalid("Property types are not UTF-8".into()))?;
        let types: PropertyTypes = serde_json::from_str(text)?;
        types.validate()?;
        Ok(SavedTypes {
            types,
            revision: Some(revision(text)),
        })
    }
    /// Replace the types file, only if it is still the `expected` revision
    /// (`None`: only if there is none yet), and only if this build may
    /// change it.
    pub fn save_property_types(
        &self,
        expected: Option<&str>,
        types: &PropertyTypes,
    ) -> Result<SavedTypes> {
        types.validate()?;
        let _lock = self.lock()?;
        let current = self.read_property_types()?;
        if current.revision.as_deref() != expected {
            return Err(Error::Invalid("Property types changed in another window or program. Reopen the notebook to load them before changing types.".into()));
        }
        if !current.types.writable() || !types.writable() {
            return Err(Error::Invalid(
                "These property types were written by a newer Note Lab; this version leaves them as they are.".into(),
            ));
        }
        let stored = types.for_writing();
        let text = serde_json::to_string_pretty(&stored)? + "\n";
        if text.len() as u64 > MAX_BYTES {
            return Err(Error::Invalid("Property types would exceed 64 KiB".into()));
        }
        let path = self.safe_path(PATH)?;
        atomic_write(&path, text.as_bytes(), expected.is_none())?;
        Ok(SavedTypes {
            types: stored,
            revision: Some(revision(&text)),
        })
    }

    /// Write each rewrite under one vault lock. A note that changed since
    /// it was planned (or is gone) is reported in `failed` and left alone.
    pub fn apply_rewrites(&self, rewrites: Vec<SourceRewrite>) -> Result<RewriteReport> {
        let total = rewrites.iter().map(|r| r.text.len()).sum::<usize>();
        if rewrites.iter().any(|r| r.text.len() > MAX_NOTE_BYTES) || total > MAX_VAULT_BYTES {
            return Err(Error::Invalid(
                "The change would exceed the notebook's size limits; nothing was changed".into(),
            ));
        }
        let _lock = self.lock()?;
        let mut report = RewriteReport {
            snapshot: self.snapshot_locked()?,
            notes_updated: Vec::new(),
            failed: Vec::new(),
        };
        for r in rewrites {
            match self.write_locked(
                &report.snapshot,
                &r.source_id,
                &r.expected_revision,
                &r.text,
            ) {
                Ok(_) => report.notes_updated.push(r.path),
                Err(e) => report.failed.push((r.path, e.to_string())),
            }
        }
        report.snapshot = self.snapshot_locked()?;
        Ok(report)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn notebook(files: &[(&str, &str)]) -> (tempfile::TempDir, Vault) {
        let parent = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(".test-work");
        fs::create_dir_all(&parent).unwrap();
        let dir = tempfile::tempdir_in(parent).unwrap();
        for (path, text) in files {
            fs::write(dir.path().join(path), text).unwrap();
        }
        let vault = Vault::open(dir.path()).unwrap();
        (dir, vault)
    }

    #[test]
    fn types_round_trip_refuse_stale_writers_and_newer_formats() {
        let (dir, v) = notebook(&[]);
        let empty = v.property_types().unwrap();
        assert!(empty.revision.is_none() && empty.types.types.is_empty());
        let mut t = PropertyTypes::default();
        t.set("due", crate::property_ops::PropertyType::Date);
        let saved = v.save_property_types(None, &t).unwrap();
        let back = v.property_types().unwrap();
        assert_eq!(back.revision, saved.revision);
        assert_eq!(
            back.types.get("due"),
            Some(crate::property_ops::PropertyType::Date)
        );
        assert_eq!(back.types.version, crate::property_ops::TYPES_FORMAT);
        // A writer holding no or an old revision cannot replace it.
        assert!(v.save_property_types(None, &t).is_err());
        let mut more = t.clone();
        more.set("score", crate::property_ops::PropertyType::Number);
        let next = v
            .save_property_types(saved.revision.as_deref(), &more)
            .unwrap();
        assert!(v
            .save_property_types(saved.revision.as_deref(), &t)
            .is_err());
        // A newer build's file that this build may not change stays as it is.
        let newer = r#"{"version":2,"compatible":2,"types":{"due":"date"}}"#;
        fs::write(dir.path().join(PATH), newer).unwrap();
        let read = v.property_types().unwrap();
        assert!(!read.types.writable());
        assert!(v
            .save_property_types(read.revision.as_deref(), &read.types)
            .is_err());
        assert_eq!(fs::read_to_string(dir.path().join(PATH)).unwrap(), newer);
        assert_ne!(read.revision, next.revision);
        fs::write(dir.path().join(PATH), "{oops").unwrap();
        assert!(v.property_types().is_err());
    }

    #[test]
    fn rewrites_check_each_note_and_report_the_changed_ones() {
        let (dir, v) = notebook(&[
            ("A.md", "---\nstatus: a\n---\nA\n"),
            ("B.md", "---\nstatus: b\n---\nB\n"),
            ("C.md", "---\nstatus: c\n---\nC\n"),
        ]);
        let s = v.snapshot().unwrap();
        let plan = crate::property_ops::rename_plan(&s, "status", "state");
        assert_eq!(plan.rewrites.len(), 3);
        // Another program changes C after the plan was made.
        fs::write(dir.path().join("C.md"), "---\nstatus: changed\n---\nC\n").unwrap();
        let report = v.apply_rewrites(plan.rewrites).unwrap();
        assert_eq!(report.notes_updated, ["A.md", "B.md"]);
        assert_eq!(report.failed.len(), 1);
        assert_eq!(report.failed[0].0, "C.md");
        assert_eq!(
            fs::read_to_string(dir.path().join("A.md")).unwrap(),
            "---\nstate: a\n---\nA\n"
        );
        assert_eq!(
            fs::read_to_string(dir.path().join("C.md")).unwrap(),
            "---\nstatus: changed\n---\nC\n"
        );
    }
}
