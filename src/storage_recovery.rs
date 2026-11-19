//! Workflow slice: file recovery. Saved copies (`.note-lab/history`) are
//! kept for as long as settings say, thinned to the chosen interval, can be
//! cleared, and stay browsable after their note is deleted, when a copy can
//! be restored as a new note. Only names of the history pattern
//! (`<note id>-<revision>.md`) are ever touched, always under the vault lock.
use super::*;
use crate::workflow::{plan_prune, Retention};
use std::time::UNIX_EPOCH;

const MAX_ENTRIES: usize = 100_000;

/// One saved copy in the history folder.
#[derive(Clone, Debug)]
pub struct HistoryCopy {
    pub note_id: String,
    pub revision: String,
    pub bytes: u64,
    pub retained_unix_seconds: Option<u64>,
}

/// A note that is gone from the notebook but has saved copies.
#[derive(Clone, Debug, PartialEq)]
pub struct DeletedNote {
    pub note_id: String,
    /// Where it last was, when the notebook remembers.
    pub path: Option<String>,
    pub copies: usize,
    pub newest: Option<u64>,
}

/// (note id, revision) of a history file name, when it is one.
fn parse_name(name: &str) -> Option<(&str, &str)> {
    let stem = name.strip_suffix(".md")?;
    if stem.len() != 36 + 1 + 64 || stem.as_bytes()[36] != b'-' {
        return None;
    }
    let (id, revision) = (&stem[..36], &stem[37..]);
    (Uuid::parse_str(id).is_ok()
        && revision
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)))
    .then_some((id, revision))
}

impl Vault {
    fn history_copies_locked(&self) -> Result<Vec<HistoryCopy>> {
        let mut out = Vec::new();
        for (index, entry) in fs::read_dir(self.safe_path(".note-lab/history")?)?.enumerate() {
            if index >= MAX_ENTRIES {
                return Err(Error::Invalid(
                    "History holds more than 100,000 files; nothing was changed".into(),
                ));
            }
            let entry = entry?;
            let name = entry.file_name();
            let Some((id, revision)) = name.to_str().and_then(parse_name) else {
                continue;
            };
            let m = fs::symlink_metadata(entry.path())?;
            if !m.is_file() {
                continue;
            }
            out.push(HistoryCopy {
                note_id: id.to_owned(),
                revision: revision.to_owned(),
                bytes: m.len(),
                retained_unix_seconds: m
                    .modified()
                    .ok()
                    .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                    .map(|d| d.as_secs()),
            });
        }
        Ok(out)
    }

    fn remove_copies_locked(&self, copies: &[&HistoryCopy]) -> Result<usize> {
        let mut removed = 0;
        for c in copies {
            let path = self.safe_path(&format!(
                ".note-lab/history/{}-{}.md",
                c.note_id, c.revision
            ))?;
            match fs::remove_file(&path) {
                Ok(()) => removed += 1,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => return Err(e.into()),
            }
        }
        if removed > 0 {
            sync_parent(&self.safe_path(".note-lab/history/x.md")?)?;
        }
        Ok(removed)
    }

    /// Every saved copy, for all notes.
    pub fn history_copies(&self) -> Result<Vec<HistoryCopy>> {
        let _lock = self.lock()?;
        self.history_copies_locked()
    }

    /// Remove the copies `policy` no longer keeps (see `plan_prune`).
    /// Returns how many were removed.
    pub fn prune_history(&self, policy: Retention, now_unix: u64) -> Result<usize> {
        if !policy.active() {
            return Ok(0);
        }
        let _lock = self.lock()?;
        let copies = self.history_copies_locked()?;
        let keyed: Vec<(String, u64)> = copies
            .iter()
            .map(|c| {
                (
                    c.note_id.clone(),
                    c.retained_unix_seconds.unwrap_or(now_unix),
                )
            })
            .collect();
        let doomed: Vec<&HistoryCopy> = plan_prune(&keyed, policy, now_unix)
            .into_iter()
            .map(|i| &copies[i])
            .collect();
        self.remove_copies_locked(&doomed)
    }

    /// Remove every saved copy. Returns how many were removed.
    pub fn clear_history(&self) -> Result<usize> {
        let _lock = self.lock()?;
        let copies = self.history_copies_locked()?;
        self.remove_copies_locked(&copies.iter().collect::<Vec<_>>())
    }

    /// Notes no longer in the notebook that still have saved copies,
    /// newest first.
    pub fn deleted_histories(&self) -> Result<Vec<DeletedNote>> {
        let _lock = self.lock()?;
        let ledger = self.read_ledger()?;
        let copies = self.history_copies_locked()?;
        let mut by_id: BTreeMap<&str, (usize, Option<u64>)> = BTreeMap::new();
        for c in &copies {
            let slot = by_id.entry(c.note_id.as_str()).or_default();
            slot.0 += 1;
            slot.1 = slot.1.max(c.retained_unix_seconds);
        }
        let mut out: Vec<DeletedNote> = by_id
            .into_iter()
            .filter(|(id, _)| !ledger.notes.iter().any(|n| n.active && n.id == *id))
            .map(|(id, (count, newest))| DeletedNote {
                note_id: id.to_owned(),
                path: ledger
                    .notes
                    .iter()
                    .find(|n| n.id == id)
                    .map(|n| n.path.clone()),
                copies: count,
                newest,
            })
            .collect();
        out.sort_by(|a, b| b.newest.cmp(&a.newest).then(a.note_id.cmp(&b.note_id)));
        Ok(out)
    }

    /// Make `folder` and any missing parents inside the notebook (visible
    /// names only), one checked level at a time.
    pub fn make_folders(&self, folder: &str) -> Result<()> {
        validate_relative(folder)?;
        if Path::new(folder)
            .components()
            .any(|c| c.as_os_str().to_string_lossy().starts_with('.'))
        {
            return Err(Error::Invalid(
                "Folder names cannot start with a dot".into(),
            ));
        }
        let _lock = self.lock()?;
        let mut prefix = String::new();
        for part in folder.split('/') {
            if !prefix.is_empty() {
                prefix.push('/');
            }
            prefix.push_str(part);
            self.ensure_directory(&prefix)?;
        }
        Ok(())
    }

    /// Saved copies of a deleted note, newest first.
    pub fn deleted_versions(&self, note_id: &str) -> Result<Vec<HistoryEntry>> {
        self.history_versions(note_id)
    }

    /// Bring a deleted note back from one of its saved copies, as a new note
    /// at `path` (a free path; missing folders are made). The copy is
    /// checked against its revision first; nothing is ever replaced.
    pub fn restore_deleted(
        &self,
        note_id: &str,
        history_revision: &str,
        path: &str,
    ) -> Result<(Note, Snapshot)> {
        validate_note_path(path)?;
        let version = self.read_history_version(note_id, history_revision)?;
        {
            let _lock = self.lock()?;
            let ledger = self.read_ledger()?;
            if ledger.notes.iter().any(|n| n.active && n.id == note_id) {
                return Err(Error::Invalid(
                    "That note is in the notebook again; restore it from its own history".into(),
                ));
            }
        }
        if let Some((folder, _)) = path.rsplit_once('/') {
            self.make_folders(folder)?;
        }
        let note = self.create(path, &version.text)?;
        let snapshot = self.snapshot()?;
        Ok((note, snapshot))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn vault() -> (tempfile::TempDir, Vault) {
        let base = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(".test-work");
        fs::create_dir_all(&base).unwrap();
        let dir = tempfile::tempdir_in(base).unwrap();
        fs::create_dir_all(dir.path().join("Notes")).unwrap();
        fs::write(dir.path().join("Notes/A.md"), "one").unwrap();
        fs::write(dir.path().join("B.md"), "bee").unwrap();
        let v = Vault::open(dir.path()).unwrap();
        (dir, v)
    }

    #[test]
    fn retention_clearing_and_deleted_notes_history() {
        let (dir, v) = vault();
        let s = v.snapshot().unwrap();
        let a = s
            .notes
            .iter()
            .find(|n| n.path == "Notes/A.md")
            .unwrap()
            .clone();
        let b = s.notes.iter().find(|n| n.path == "B.md").unwrap().clone();
        let (a2, _) = v.save_and_snapshot(&a.id, &a.revision, "two").unwrap();
        let (_a3, _) = v.save_and_snapshot(&a.id, &a2.revision, "three").unwrap();
        let (b2, _) = v.save_and_snapshot(&b.id, &b.revision, "bee 2").unwrap();
        // A stray file in the history folder is never touched.
        fs::write(dir.path().join(".note-lab/history/notes.txt"), "keep").unwrap();
        assert_eq!(v.history_copies().unwrap().len(), 3);
        // Copies saved moments apart thin to the newest one per note.
        let now = std::time::SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_secs();
        let policy = Retention {
            interval_minutes: 10,
            keep_days: 0,
        };
        assert_eq!(v.prune_history(policy, now).unwrap(), 1);
        assert_eq!(v.history_copies().unwrap().len(), 2);
        assert_eq!(v.prune_history(Retention::default(), now).unwrap(), 0);
        // A deleted note's copies stay, listed with its last path.
        let (_, _) = v
            .trash(&a.id, &v.snapshot().unwrap().note(&a.id).unwrap().revision)
            .unwrap();
        let deleted = v.deleted_histories().unwrap();
        assert_eq!(deleted.len(), 1);
        assert_eq!(deleted[0].note_id, a.id);
        assert_eq!(deleted[0].path.as_deref(), Some("Notes/A.md"));
        let versions = v.deleted_versions(&a.id).unwrap();
        assert_eq!(versions.len(), 1);
        // Restored as a new note (the folder is made again when missing).
        fs::remove_dir(dir.path().join("Notes")).unwrap();
        let (note, snapshot) = v
            .restore_deleted(&a.id, &versions[0].revision, "Notes/A.md")
            .unwrap();
        assert_eq!(note.path, "Notes/A.md");
        assert!(note.text == "one" || note.text == "two");
        assert!(snapshot.note(&note.id).is_ok());
        assert!(v
            .restore_deleted(&a.id, &versions[0].revision, "B.md")
            .is_err());
        // Clearing removes every copy, and nothing else.
        assert!(v.clear_history().unwrap() >= 2);
        assert!(v.history_copies().unwrap().is_empty());
        assert!(dir.path().join(".note-lab/history/notes.txt").is_file());
        assert_eq!(
            fs::read_to_string(dir.path().join("B.md")).unwrap(),
            "bee 2"
        );
        let _ = b2;
    }

    #[test]
    fn merging_at_the_top_keeps_links_pointing_right() {
        // The same notebook twice: merged at the bottom and at the top.
        let merged = |top: bool| {
            let base = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(".test-work");
            let dir = tempfile::tempdir_in(base).unwrap();
            fs::write(
                dir.path().join("Into.md"),
                "---\nstatus: open\n---\n\n# Into\n\nSee [[From]] and [[Other]].\n",
            )
            .unwrap();
            fs::write(
                dir.path().join("From.md"),
                "---\na: 1\n---\nMoved text with [[Other]].\n",
            )
            .unwrap();
            fs::write(
                dir.path().join("Other.md"),
                "# Other\n\nBack to [[From]].\n",
            )
            .unwrap();
            let v = Vault::open(dir.path()).unwrap();
            let s = v.snapshot().unwrap();
            let note = |p: &str| s.notes.iter().find(|n| n.path == p).unwrap().clone();
            let (from, into) = (note("From.md"), note("Into.md"));
            let report = v
                .merge_at(&from.id, &from.revision, &into.id, &into.revision, top)
                .unwrap();
            assert!(!dir.path().join("From.md").exists());
            let other = fs::read_to_string(dir.path().join("Other.md")).unwrap();
            (report.into.text, other)
        };
        let (bottom, other_b) = merged(false);
        let (top, other_t) = merged(true);
        assert!(
            top.starts_with("---\nstatus: open\n---\nMoved text with [[Other]].\n\n# Into\n"),
            "{top}"
        );
        assert!(bottom.ends_with("Moved text with [[Other]].\n"), "{bottom}");
        // Into's own link to From is rewritten the same way in both, in place.
        let see = |t: &str| {
            t.lines()
                .find(|l| l.starts_with("See "))
                .unwrap()
                .to_owned()
        };
        assert_eq!(see(&top), see(&bottom));
        assert!(see(&top).ends_with(" and [[Other]]."), "{}", see(&top));
        assert_eq!(other_t, "# Other\n\nBack to [[Into]].\n");
        assert_eq!(other_t, other_b);
    }

    #[test]
    fn only_history_names_are_read() {
        assert!(parse_name(&format!("{}-{}.md", Uuid::new_v4(), "a".repeat(64))).is_some());
        assert!(parse_name(&format!("{}-{}.md", Uuid::new_v4(), "A".repeat(64))).is_none());
        assert!(parse_name("notes.txt").is_none());
        assert!(parse_name(&format!("{}-{}.txt", Uuid::new_v4(), "a".repeat(64))).is_none());
    }
}
