//! Markdown is canonical. Identity metadata is durable; graph/index data is rebuildable.
use crate::{graph::Note, revision, Error, Result, Snapshot};
use fs2::FileExt;
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    path::{Component, Path, PathBuf},
};
use tempfile::NamedTempFile;
use uuid::Uuid;
#[path = "storage_attachments.rs"]
mod attachments;
#[path = "storage_bookmarks.rs"]
mod bookmarks;
// Base files (`.base`) — depth slice.
#[path = "storage_bases.rs"]
mod bases;
#[path = "storage_canvas.rs"]
mod canvas;
// Files slice: folders, every file type, trash and restore.
#[path = "storage_files.rs"]
mod files_store;
#[path = "storage_history.rs"]
mod history;
// Links slice: canvas cards follow renamed notes; heading renames.
#[path = "storage_links.rs"]
mod links;
pub use links::LinkPlanReport;
#[path = "storage_pins.rs"]
mod pins;
#[path = "storage_preferences.rs"]
mod preferences;
// MCP compact slice: `.note-lab/retrieval-log.json`, the build_context handle table.
#[path = "storage_retrieval_log.rs"]
mod retrieval_log;
// MCP speed slice: a scan kept between refreshes (stat walk, changed files only).
#[path = "storage_scan_cache.rs"]
mod scan_cache;
pub use scan_cache::{RefreshStats, ScanCache};
// Workflow slice: history retention, clearing, deleted notes' history.
#[path = "storage_recovery.rs"]
mod recovery;
pub use recovery::{DeletedNote, HistoryCopy};
// Settings slice: `.note-lab/settings.json`.
#[path = "storage_settings.rs"]
mod settings_store;
#[path = "storage_workspaces.rs"]
mod workspaces;
// Session slice: `.note-lab/session.json`.
#[path = "storage_session.rs"]
mod session_store;
// Panes slice: property types, and property changes across notes.
#[path = "storage_panes.rs"]
mod panes_store;
pub use attachments::{
    attachment_name, numbered_name, Attached, NotebookFile, ATTACHMENT_FOLDER, MAX_ATTACHMENT_BYTES,
};
pub use files_store::{
    DeleteReport, Deletion, Doomed, EntryKind, FileStamp, MoveReport, TrashItem, TreeEntry,
    TreeListing,
};
pub use history::{HistoryEntry, HistoryVersion};
pub use panes_store::RewriteReport;

pub const MAX_NOTE_BYTES: usize = 2 * 1024 * 1024;
const MAX_VAULT_BYTES: usize = 128 * 1024 * 1024;
/// MCP speed slice: the note limit of `Vault::open` (the desktop app and the
/// command line). Their saves and refreshes still read every note.
pub const DEFAULT_NOTE_LIMIT: usize = 10_000;
/// MCP speed slice: the highest limit `with_note_limit` accepts. note-lab-mcp
/// uses it; it keeps a stat cache, so a call re-reads only changed notes. The
/// 128 MiB Markdown cap still bounds memory.
pub const MAX_NOTE_LIMIT: usize = 100_000;

#[derive(Clone, Debug)]
pub struct Vault {
    root: PathBuf,
    #[cfg(unix)]
    identity: (u64, u64),
    /// MCP speed slice: most notes this vault may hold (scans refuse more,
    /// creates stop at it).
    note_limit: usize,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RecoveryDraft {
    #[serde(skip)]
    pub key: String,
    pub note_id: String,
    pub base_revision: String,
    pub text: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Identity {
    id: String,
    path: String,
    revision: String,
    active: bool,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Ledger {
    version: u32,
    notes: Vec<Identity>,
}

struct ScannedNote {
    id: String,
    path: String,
    revision: String,
    text: String,
}
/// Graph slice: the notebook's other files come along so links to them are
/// file links, not missing notes.
fn parse_snapshot(notes: Vec<ScannedNote>, files: Vec<String>) -> Snapshot {
    Snapshot::with_files(
        notes
            .into_iter()
            .map(|n| Note::new(n.id, n.path, n.text))
            .collect(),
        files,
    )
}

/// The identity ledger from its file bytes (`None`: no file yet).
fn parse_ledger(bytes: Option<&[u8]>) -> Result<Ledger> {
    let ledger: Ledger = match bytes {
        Some(bytes) => serde_json::from_slice(bytes)?,
        None => Ledger {
            version: 1,
            notes: vec![],
        },
    };
    if ledger.version != 1 {
        return Err(Error::Invalid("Unsupported identity ledger version".into()));
    }
    let mut ids = BTreeSet::new();
    let mut paths = BTreeSet::new();
    for n in &ledger.notes {
        validate_note_path(&n.path)?;
        if Uuid::parse_str(&n.id).is_err()
            || !ids.insert(&n.id)
            || (n.active && !paths.insert(&n.path))
        {
            return Err(Error::Invalid(
                "Invalid or duplicate identity metadata; restore the ledger before continuing"
                    .into(),
            ));
        }
    }
    Ok(ledger)
}
/// Identities for the notes `found` (path and revision, sorted by path) from
/// the ledger `old`: the ledger to keep and each note's id, in order. A path
/// keeps its id; a rename is recognized only if exactly one missing and one
/// new note share bytes; any other note gets a new id.
fn assign_identities(old: &Ledger, found: &[(String, String)]) -> (Ledger, Vec<String>) {
    let current_paths: BTreeSet<_> = found.iter().map(|(p, _)| p.as_str()).collect();
    let old_paths: BTreeMap<_, _> = old
        .notes
        .iter()
        .filter(|n| n.active)
        .map(|n| (n.path.as_str(), n))
        .collect();
    let mut missing_by_revision: BTreeMap<&str, Vec<&Identity>> = BTreeMap::new();
    for n in old
        .notes
        .iter()
        .filter(|n| n.active && !current_paths.contains(n.path.as_str()))
    {
        missing_by_revision.entry(&n.revision).or_default().push(n);
    }
    let new_counts = found
        .iter()
        .filter(|(p, _)| !old_paths.contains_key(p.as_str()))
        .fold(BTreeMap::<&str, usize>::new(), |mut counts, (_, rev)| {
            *counts.entry(rev.as_str()).or_default() += 1;
            counts
        });
    let mut ledger = old.clone();
    let mut positions: BTreeMap<String, usize> = ledger
        .notes
        .iter()
        .enumerate()
        .map(|(i, n)| (n.id.clone(), i))
        .collect();
    for n in &mut ledger.notes {
        n.active = false;
    }
    let mut ids = Vec::with_capacity(found.len());
    for (path, rev) in found {
        let prior = old_paths.get(path.as_str()).copied().or_else(|| {
            let missing = missing_by_revision.get(rev.as_str())?;
            if missing.len() == 1 && new_counts.get(rev.as_str()) == Some(&1) {
                Some(missing[0])
            } else {
                None
            }
        });
        let id = prior
            .map(|n| n.id.clone())
            .unwrap_or_else(|| Uuid::new_v4().to_string());
        let identity = Identity {
            id: id.clone(),
            path: path.clone(),
            revision: rev.clone(),
            active: true,
        };
        if let Some(index) = positions.get(&id) {
            ledger.notes[*index] = identity;
        } else {
            positions.insert(id.clone(), ledger.notes.len());
            ledger.notes.push(identity);
        }
        ids.push(id);
    }
    (ledger, ids)
}
/// `10000` as `10,000`.
fn thousands(n: usize) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out
}
fn too_many_bytes() -> Error {
    Error::Invalid("Vault exceeds the prototype limit of 128 MiB of Markdown".into())
}

impl Vault {
    pub fn open(root: impl AsRef<Path>) -> Result<Self> {
        // Canonicalize an EXISTING folder. Never recreate a disconnected volume.
        let root = root.as_ref().canonicalize()?;
        let metadata = fs::metadata(&root)?;
        if !metadata.is_dir() {
            return Err(Error::Invalid("Choose an existing folder".into()));
        }
        #[cfg(unix)]
        let identity = {
            use std::os::unix::fs::MetadataExt;
            (metadata.dev(), metadata.ino())
        };
        let vault = Self {
            root,
            #[cfg(unix)]
            identity,
            note_limit: DEFAULT_NOTE_LIMIT,
        };
        vault.ensure_directory(".note-lab")?;
        let _lock = vault.lock()?;
        vault.ensure_directory(".note-lab/history")?;
        vault.ensure_directory(".note-lab/drafts")?;
        Ok(vault)
    }
    pub fn root(&self) -> &Path {
        &self.root
    }
    /// MCP speed slice: this vault with a different note limit, clamped to
    /// 1–`MAX_NOTE_LIMIT`.
    pub fn with_note_limit(mut self, limit: usize) -> Self {
        self.note_limit = limit.clamp(1, MAX_NOTE_LIMIT);
        self
    }
    pub fn note_limit(&self) -> usize {
        self.note_limit
    }
    fn check_root(&self) -> Result<()> {
        let md = fs::symlink_metadata(&self.root)?;
        if !md.is_dir() || md.file_type().is_symlink() {
            return Err(Error::Invalid("Vault folder is no longer available".into()));
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            if (md.dev(), md.ino()) != self.identity {
                return Err(Error::Invalid(
                    "Vault folder was replaced or remounted. Reopen it before saving.".into(),
                ));
            }
        }
        Ok(())
    }
    fn ensure_directory(&self, relative: &str) -> Result<()> {
        self.check_root()?;
        let path = self.safe_path(relative)?;
        match fs::symlink_metadata(&path) {
            Ok(m) if m.is_dir() && !m.file_type().is_symlink() => Ok(()),
            Ok(_) => Err(Error::Invalid(format!(
                "Expected a real directory: {relative}"
            ))),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                fs::create_dir(path)?;
                Ok(())
            }
            Err(e) => Err(e.into()),
        }
    }
    fn safe_path(&self, relative: &str) -> Result<PathBuf> {
        self.check_root()?;
        validate_relative(relative)?;
        let mut path = self.root.clone();
        for c in Path::new(relative).components() {
            path.push(c);
            match fs::symlink_metadata(&path) {
                Ok(m) if m.file_type().is_symlink() => {
                    return Err(Error::Invalid(format!(
                        "Symbolic links are not followed: {relative}"
                    )))
                }
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.into()),
                _ => {}
            }
        }
        Ok(path)
    }
    fn too_many_notes(&self) -> Error {
        Error::Invalid(format!(
            "Vault exceeds the prototype limit of {} notes",
            thousands(self.note_limit)
        ))
    }
    fn lock(&self) -> Result<File> {
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(self.safe_path(".note-lab/lock")?)?;
        match FileExt::try_lock_exclusive(&file) {
            Ok(()) => Ok(file),
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => Err(Error::Busy),
            Err(e) => Err(e.into()),
        }
    }

    /// Evaluate the resulting canonical corpus while the caller holds the
    /// vault lock, before backups, staging or destination writes. Replacing a
    /// note consumes only its byte delta; history/recovery are not Markdown
    /// corpus entries. Exact limits and shrinking writes remain valid.
    fn ensure_write_capacity(
        &self,
        snapshot: &Snapshot,
        replaced: Option<&Note>,
        bytes: usize,
    ) -> Result<()> {
        if replaced.is_none() && snapshot.notes.len() >= self.note_limit {
            return Err(Error::Invalid(format!("This notebook already has {} notes. Use another notebook or move notes out before creating more.", thousands(self.note_limit))));
        }
        let total = snapshot
            .notes
            .iter()
            .try_fold(0usize, |sum, note| sum.checked_add(note.text.len()))
            .and_then(|sum| sum.checked_sub(replaced.map_or(0, |n| n.text.len())))
            .and_then(|sum| sum.checked_add(bytes))
            .ok_or_else(|| {
                Error::Invalid(
                    "Could not verify the notebook's resulting size; no Markdown was written"
                        .into(),
                )
            })?;
        if total > MAX_VAULT_BYTES {
            return Err(Error::Invalid("This write would exceed 128 MiB of Markdown in this notebook. Keep your edits and reduce note content or use another notebook.".into()));
        }
        Ok(())
    }
    pub fn snapshot(&self) -> Result<Snapshot> {
        let _lock = self.lock()?;
        self.snapshot_locked()
    }
    /// Read and validate the complete vault, rebuilding the index only when its inputs differ.
    /// None means the caller can reuse `previous`. Errors must not serve that snapshot as fresh.
    /// Content is always read; matching size or timestamps alone cannot establish freshness.
    pub fn refresh_snapshot(&self, previous: &Snapshot) -> Result<Option<Snapshot>> {
        let _lock = self.lock()?;
        let (notes, files) = self.scan_notes_locked()?;
        let unchanged = notes.len() == previous.notes.len()
            && notes
                .iter()
                .zip(&previous.notes)
                .all(|(a, b)| a.id == b.id && a.path == b.path && a.revision == b.revision)
            && files == previous.files();
        Ok((!unchanged).then(|| parse_snapshot(notes, files)))
    }
    fn read_ledger(&self) -> Result<Ledger> {
        let path = self.safe_path(".note-lab/identities.json")?;
        match fs::read(path) {
            Ok(bytes) => parse_ledger(Some(&bytes)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => parse_ledger(None),
            Err(e) => Err(e.into()),
        }
    }
    fn snapshot_locked(&self) -> Result<Snapshot> {
        let (notes, files) = self.scan_notes_locked()?;
        Ok(parse_snapshot(notes, files))
    }
    /// The notes, and the paths of the notebook's other files (sorted, at
    /// most `graph::files::MAX_FILES`).
    fn scan_notes_locked(&self) -> Result<(Vec<ScannedNote>, Vec<String>)> {
        let old = self.read_ledger()?;
        let mut files = Vec::new();
        let mut others = Vec::new();
        let mut bytes = 0;
        self.scan(&self.root, &mut files, &mut bytes, &mut others)?;
        files.sort_by(|a, b| a.0.cmp(&b.0));
        others.sort();
        let found: Vec<(String, String)> = files
            .iter()
            .map(|(path, text)| (path.clone(), revision(text)))
            .collect();
        let (ledger, ids) = assign_identities(&old, &found);
        self.check_root()?;
        if ledger != old {
            atomic_write(
                &self.safe_path(".note-lab/identities.json")?,
                &serde_json::to_vec_pretty(&ledger)?,
                false,
            )?;
        }
        let notes = files
            .into_iter()
            .zip(found)
            .zip(ids)
            .map(|(((path, text), (_, revision)), id)| ScannedNote {
                id,
                path,
                revision,
                text,
            })
            .collect();
        Ok((notes, others))
    }
    fn scan(
        &self,
        directory: &Path,
        files: &mut Vec<(String, String)>,
        bytes: &mut usize,
        others: &mut Vec<String>,
    ) -> Result<()> {
        for entry in fs::read_dir(directory)? {
            let entry = entry?;
            let kind = entry.file_type()?;
            let name = entry.file_name();
            if name.to_string_lossy().starts_with('.') || kind.is_symlink() {
                continue;
            }
            let path = entry.path();
            if kind.is_dir() {
                self.scan(&path, files, bytes, others)?;
            } else if kind.is_file()
                && !path
                    .extension()
                    .is_some_and(|e| e.eq_ignore_ascii_case("md"))
            {
                // Graph slice: other files are only listed (never read), so
                // links to them classify as file links. Non-UTF-8 names are
                // skipped, as before.
                if others.len() < crate::graph::files::MAX_FILES {
                    if let Some(rel) = path.strip_prefix(&self.root).ok().and_then(|p| p.to_str()) {
                        others.push(rel.replace(std::path::MAIN_SEPARATOR, "/"));
                    }
                }
            } else if kind.is_file()
                && path
                    .extension()
                    .is_some_and(|e| e.eq_ignore_ascii_case("md"))
            {
                if files.len() >= self.note_limit {
                    return Err(self.too_many_notes());
                }
                let rel = path
                    .strip_prefix(&self.root)
                    .map_err(|_| Error::Invalid("Path escaped vault".into()))?
                    .to_str()
                    .ok_or_else(|| Error::Invalid("Note paths must be UTF-8".into()))?
                    .to_owned();
                let text = read_note(&self.safe_path(&rel)?)?;
                *bytes += text.len();
                if *bytes > MAX_VAULT_BYTES {
                    return Err(too_many_bytes());
                }
                files.push((rel, text));
            }
        }
        Ok(())
    }
    /// Compare-and-save under the vault lock. Prior bytes are retained in history.
    pub fn save(&self, note_id: &str, expected_revision: &str, text: &str) -> Result<Note> {
        self.save_and_snapshot(note_id, expected_revision, text)
            .map(|(note, _)| note)
    }
    pub fn save_and_snapshot(
        &self,
        note_id: &str,
        expected_revision: &str,
        text: &str,
    ) -> Result<(Note, Snapshot)> {
        if text.len() > MAX_NOTE_BYTES {
            return Err(Error::Invalid("Note exceeds 2 MiB".into()));
        }
        let _lock = self.lock()?;
        let snapshot = self.snapshot_locked()?;
        if !self.write_locked(&snapshot, note_id, expected_revision, text)? {
            let note = snapshot.note(note_id)?.clone();
            return Ok((note, snapshot));
        }
        let refreshed = self.snapshot_locked()?;
        Ok((refreshed.note(note_id)?.clone(), refreshed))
    }
    /// The compare-and-replace step of saving, for a caller that holds the
    /// vault lock and has just scanned `snapshot`. Returns whether it wrote.
    fn write_locked(
        &self,
        snapshot: &Snapshot,
        note_id: &str,
        expected_revision: &str,
        text: &str,
    ) -> Result<bool> {
        if text.len() > MAX_NOTE_BYTES {
            return Err(Error::Invalid("Note exceeds 2 MiB".into()));
        }
        let note = snapshot.note(note_id)?;
        if note.revision != expected_revision {
            return Err(Error::Conflict {
                expected: expected_revision.into(),
                actual: note.revision.clone(),
            });
        }
        if text == note.text {
            return Ok(false);
        }
        self.ensure_write_capacity(snapshot, Some(note), text.len())?;
        let path = self.safe_path(&note.path)?;
        let permissions = fs::metadata(&path)?.permissions();
        if permissions.readonly() {
            return Err(Error::Invalid(
                "Note is read-only; its contents have not been replaced".into(),
            ));
        }
        self.backup(note)?;
        let mut staged = stage(&path, text.as_bytes())?;
        staged.as_file_mut().set_permissions(permissions)?;
        staged.as_file().sync_all()?;
        // Detect external edits made during preparation as well as stale editor/MCP revisions.
        let actual = revision(&read_note(&self.safe_path(&note.path)?)?);
        if actual != expected_revision {
            return Err(Error::Conflict {
                expected: expected_revision.into(),
                actual,
            });
        }
        self.check_root()?;
        staged.persist(&path).map_err(|e| Error::Io(e.error))?;
        sync_parent(&path)?;
        Ok(true)
    }
    pub fn create(&self, relative: &str, text: &str) -> Result<Note> {
        validate_note_path(relative)?;
        if text.len() > MAX_NOTE_BYTES {
            return Err(Error::Invalid("Note exceeds 2 MiB".into()));
        }
        let _lock = self.lock()?;
        let snapshot = self.snapshot_locked()?;
        if snapshot
            .notes
            .iter()
            .any(|n| n.path.to_lowercase() == relative.to_lowercase())
        {
            return Err(Error::Invalid("A note already uses that path".into()));
        }
        self.ensure_write_capacity(&snapshot, None, text.len())?;
        let path = self.safe_path(relative)?;
        // Parent folders must already exist; do not create through a missing mount or typo.
        atomic_write(&path, text.as_bytes(), true)?;
        let next = self.snapshot_locked()?;
        // Case-insensitive filesystems can open an existing parent through a
        // differently cased spelling. Scanning reports its actual casing;
        // return that stable identity rather than failing after a successful
        // write. Require one match, never choose between folded collisions.
        let requested = relative.to_lowercase();
        let mut matches = next
            .notes
            .into_iter()
            .filter(|n| n.path.to_lowercase() == requested);
        match (matches.next(), matches.next()) {
            (Some(note), None) => Ok(note),
            (Some(_), Some(_)) => Err(Error::Invalid("The new file was kept, but its path is ambiguous after case folding. Check the notebook before retrying.".into())),
            _ => Err(Error::Missing(relative.into())),
        }
    }
    fn backup(&self, note: &Note) -> Result<()> {
        let relative = format!(".note-lab/history/{}-{}.md", note.id, note.revision);
        let path = self.safe_path(&relative)?;
        if path.exists() {
            if fs::read(&path)? != note.text.as_bytes() {
                return Err(Error::Invalid(
                    "History copy failed its integrity check".into(),
                ));
            }
        } else {
            atomic_write(&path, note.text.as_bytes(), true)?;
        }
        Ok(())
    }
    /// Recovery drafts never modify the canonical note. A session UUID avoids cross-editor loss.
    pub fn save_draft(
        &self,
        session: &str,
        note_id: &str,
        expected_revision: &str,
        text: &str,
    ) -> Result<PathBuf> {
        if Uuid::parse_str(session).is_err()
            || Uuid::parse_str(note_id).is_err()
            || text.len() > MAX_NOTE_BYTES
        {
            return Err(Error::Invalid("Invalid recovery draft".into()));
        }
        let _lock = self.lock()?;
        let path = self.safe_path(&format!(".note-lab/drafts/{session}-{note_id}.json"))?;
        atomic_write(
            &path,
            &serde_json::to_vec(
                &serde_json::json!({"note_id":note_id, "base_revision":expected_revision, "text":text}),
            )?,
            false,
        )?;
        Ok(path)
    }
    pub fn recovery_drafts(&self) -> Result<Vec<RecoveryDraft>> {
        let _lock = self.lock()?;
        let mut drafts = Vec::new();
        let mut bytes = 0;
        for entry in fs::read_dir(self.safe_path(".note-lab/drafts")?)? {
            let entry = entry?;
            let key = entry.file_name().to_string_lossy().into_owned();
            if !key.ends_with(".json") {
                continue;
            }
            validate_draft_key(&key)?;
            let path = self.safe_path(&format!(".note-lab/drafts/{key}"))?;
            if fs::metadata(&path)?.len() > (6 * MAX_NOTE_BYTES + 1024) as u64 {
                return Err(Error::Invalid(
                    "Recovery draft exceeds the supported size".into(),
                ));
            }
            let data = fs::read(path)?;
            bytes += data.len();
            if bytes > 16 * 1024 * 1024 || drafts.len() >= 64 {
                return Err(Error::Invalid("Too many recovery drafts to load at once; preserve and inspect .note-lab/drafts".into()));
            }
            let mut draft: RecoveryDraft = serde_json::from_slice(&data)?;
            if Uuid::parse_str(&draft.note_id).is_err() || draft.text.len() > MAX_NOTE_BYTES {
                return Err(Error::Invalid("Invalid recovery draft data".into()));
            }
            draft.key = key;
            drafts.push(draft);
        }
        drafts.sort_by(|a, b| a.key.cmp(&b.key));
        Ok(drafts)
    }
    /// Remove only the exact recovery contents acknowledged by the editor.
    pub fn remove_draft(&self, key: &str, expected_text_revision: &str) -> Result<()> {
        validate_draft_key(key)?;
        let _lock = self.lock()?;
        let path = self.safe_path(&format!(".note-lab/drafts/{key}"))?;
        let data = match fs::read(&path) {
            Ok(data) => data,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(e) => return Err(e.into()),
        };
        let draft: RecoveryDraft = serde_json::from_slice(&data)?;
        if revision(&draft.text) != expected_text_revision {
            return Err(Error::Conflict {
                expected: expected_text_revision.into(),
                actual: revision(&draft.text),
            });
        }
        fs::remove_file(&path)?;
        sync_parent(&path)
    }
}

fn validate_draft_key(key: &str) -> Result<()> {
    if key.len() != 78
        || !key.is_ascii()
        || &key[36..37] != "-"
        || &key[73..] != ".json"
        || Uuid::parse_str(&key[..36]).is_err()
        || Uuid::parse_str(&key[37..73]).is_err()
    {
        return Err(Error::Invalid("Invalid recovery draft filename".into()));
    }
    Ok(())
}

/// What a merge did.
pub struct MergeReport {
    /// The note that received the text, as saved.
    pub into: Note,
    pub snapshot: Snapshot,
    /// Where the merged note went, inside `.note-lab/trash/`.
    pub trashed: String,
    pub links_updated: usize,
    pub notes_updated: Vec<String>,
    pub unresolved: Vec<(String, String)>,
    pub failed: Vec<(String, String)>,
}

/// What a rename or move did.
pub struct RenameReport {
    pub note: Note,
    pub snapshot: Snapshot,
    /// Links rewritten so they still reach the same notes.
    pub links_updated: usize,
    /// Paths of the notes whose links were rewritten.
    pub notes_updated: Vec<String>,
    /// (source path, link text) left unchanged: no unambiguous new form.
    pub unresolved: Vec<(String, String)>,
    /// (source path, error) for notes that could not be rewritten.
    pub failed: Vec<(String, String)>,
    /// Links slice: canvases whose file cards now show the note's new path.
    pub canvases_updated: Vec<String>,
}
impl RenameReport {
    fn unchanged(note: Note, snapshot: Snapshot) -> Self {
        Self {
            note,
            snapshot,
            links_updated: 0,
            notes_updated: Vec::new(),
            unresolved: Vec::new(),
            failed: Vec::new(),
            canvases_updated: Vec::new(),
        }
    }
}

/// File operations: rename/move, trash and new folders. All run under the
/// vault lock with the same revision preconditions as saving.
impl Vault {
    /// Rename or move a note and keep every link to and from it working.
    /// Its stable identity moves with it (the ledger entry is updated in the
    /// same locked step), so history, pins and drafts follow. The destination
    /// folder must exist, no other note may use the path (ignoring case), and
    /// the note must still be at `expected_revision`. An existing file is
    /// never overwritten. Links that would stop resolving are rewritten in
    /// their source notes under the same lock, each with its own revision
    /// check; links that cannot be made unambiguous are reported unchanged.
    pub fn rename(
        &self,
        note_id: &str,
        expected_revision: &str,
        new_relative: &str,
    ) -> Result<RenameReport> {
        validate_note_path(new_relative)?;
        let _lock = self.lock()?;
        let snapshot = self.snapshot_locked()?;
        let note = snapshot.note(note_id)?.clone();
        if note.revision != expected_revision {
            return Err(Error::Conflict {
                expected: expected_revision.into(),
                actual: note.revision.clone(),
            });
        }
        let new_relative = self.existing_parent_case(new_relative)?;
        let new_relative = new_relative.as_str();
        if note.path == new_relative {
            return Ok(RenameReport::unchanged(note, snapshot));
        }
        let same_name = note.path.to_lowercase() == new_relative.to_lowercase();
        if snapshot
            .notes
            .iter()
            .any(|n| n.id != note.id && n.path.to_lowercase() == new_relative.to_lowercase())
        {
            return Err(Error::Invalid("Another note already uses that name".into()));
        }
        let from = self.safe_path(&note.path)?;
        let to = self.safe_path(new_relative)?;
        if !to.parent().is_some_and(Path::is_dir) {
            return Err(Error::Invalid(
                "Choose an existing folder for the note".into(),
            ));
        }
        // Plan the link rewrites before touching the disk, so a capacity
        // problem leaves everything exactly as it was.
        let projected = Snapshot::new(
            snapshot
                .notes
                .iter()
                .map(|n| {
                    let path = if n.id == note.id {
                        new_relative.to_owned()
                    } else {
                        n.path.clone()
                    };
                    Note::from_text(n.id.clone(), path, n.text.clone())
                })
                .collect(),
        );
        let plan = crate::link_rewrite::plan(&snapshot, &projected, note_id);
        drop(projected);
        let total = snapshot.notes.iter().try_fold(0usize, |sum, n| {
            let len = plan
                .rewrites
                .iter()
                .find(|r| r.source_id == n.id)
                .map_or(n.text.len(), |r| r.text.len());
            sum.checked_add(len)
        });
        if total.is_none_or(|t| t > MAX_VAULT_BYTES)
            || plan.rewrites.iter().any(|r| r.text.len() > MAX_NOTE_BYTES)
        {
            return Err(Error::Invalid(
                "Updating the links would exceed the notebook's size limits; nothing was moved"
                    .into(),
            ));
        }
        let on_disk = revision(&read_note(&from)?);
        if on_disk != expected_revision {
            return Err(Error::Conflict {
                expected: expected_revision.into(),
                actual: on_disk,
            });
        }
        self.check_root()?;
        if same_name {
            // Only the letter case changes. Rename only when the new name is
            // free or is this very file (a case-insensitive volume).
            if let Ok(existing) = fs::symlink_metadata(&to) {
                #[cfg(unix)]
                {
                    use std::os::unix::fs::MetadataExt;
                    let here = fs::symlink_metadata(&from)?;
                    if (existing.dev(), existing.ino()) != (here.dev(), here.ino()) {
                        return Err(Error::Invalid("A file already uses that name".into()));
                    }
                }
                #[cfg(not(unix))]
                let _ = existing;
            }
            fs::rename(&from, &to)?;
        } else {
            // A hard link fails if the destination exists, so nothing is ever
            // overwritten; then the old name is removed.
            match fs::hard_link(&from, &to) {
                Ok(()) => fs::remove_file(&from)?,
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                    return Err(Error::Invalid("A file already uses that name".into()))
                }
                Err(_) => {
                    if fs::symlink_metadata(&to).is_ok() {
                        return Err(Error::Invalid("A file already uses that name".into()));
                    }
                    fs::rename(&from, &to)?;
                }
            }
        }
        sync_parent(&to)?;
        if from.parent() != to.parent() {
            sync_parent(&from)?;
        }
        let mut ledger = self.read_ledger()?;
        if let Some(entry) = ledger.notes.iter_mut().find(|n| n.id == note_id) {
            entry.path = new_relative.to_owned();
            entry.active = true;
        }
        atomic_write(
            &self.safe_path(".note-lab/identities.json")?,
            &serde_json::to_vec_pretty(&ledger)?,
            false,
        )?;
        let moved_snapshot = self.snapshot_locked()?;
        let mut report = RenameReport {
            note: moved_snapshot.note(note_id)?.clone(),
            snapshot: moved_snapshot,
            links_updated: 0,
            notes_updated: Vec::new(),
            unresolved: plan.unresolved,
            failed: Vec::new(),
            canvases_updated: Vec::new(),
        };
        let mut wrote = false;
        for r in plan.rewrites {
            match self.write_locked(
                &report.snapshot,
                &r.source_id,
                &r.expected_revision,
                &r.text,
            ) {
                Ok(changed) => {
                    wrote |= changed;
                    report.links_updated += r.links;
                    report.notes_updated.push(r.path);
                }
                Err(e) => report.failed.push((r.path, e.to_string())),
            }
        }
        if wrote {
            report.snapshot = self.snapshot_locked()?;
            report.note = report.snapshot.note(note_id)?.clone();
        }
        // Links slice: canvas file cards follow the note, each canvas saved
        // through its own revision-checked write (which takes the lock).
        drop(_lock);
        self.move_canvas_cards(&note.path, new_relative, &mut report);
        Ok(report)
    }

    /// `relative` with each existing parent folder spelled as it is on disk,
    /// so a case-insensitive volume never records a second spelling.
    fn existing_parent_case(&self, relative: &str) -> Result<String> {
        let mut parts: Vec<String> = relative.split('/').map(str::to_owned).collect();
        let Some((_, folders)) = parts.split_last_mut() else {
            return Ok(relative.to_owned());
        };
        let mut directory = self.root.clone();
        for part in folders.iter_mut() {
            if !directory.join(&*part).is_dir() {
                break;
            }
            let mut exact = None;
            let mut folded = Vec::new();
            for entry in fs::read_dir(&directory)? {
                let name = entry?.file_name().to_string_lossy().into_owned();
                if name == *part {
                    exact = Some(name);
                    break;
                }
                if name.to_lowercase() == part.to_lowercase() {
                    folded.push(name);
                }
            }
            if let Some(name) = exact.or_else(|| (folded.len() == 1).then(|| folded.remove(0))) {
                *part = name;
            }
            directory.push(&*part);
        }
        Ok(parts.join("/"))
    }

    /// Move a note into `.note-lab/trash/<seconds>-<id>/<its path>`, out of
    /// the notebook but recoverable by moving it back. Its saved history stays.
    pub fn trash(&self, note_id: &str, expected_revision: &str) -> Result<(String, Snapshot)> {
        let _lock = self.lock()?;
        let snapshot = self.snapshot_locked()?;
        let relative = self.trash_locked(&snapshot, note_id, expected_revision)?;
        Ok((relative, self.snapshot_locked()?))
    }

    /// Merge `from` into `into`: its text (without its front matter) is
    /// appended to `into`; every link that reached `from` is rewritten to
    /// reach `into`, and the appended text's own links are rewritten where
    /// the new location would change what they reach. Each rewrite is
    /// verified, and `into` is written before `from` goes to the trash, so
    /// nothing is lost if a later step fails. One vault lock covers it all.
    pub fn merge(
        &self,
        from_id: &str,
        from_revision: &str,
        into_id: &str,
        into_revision: &str,
    ) -> Result<MergeReport> {
        self.merge_at(from_id, from_revision, into_id, into_revision, false)
    }

    /// `merge`, with the text added at the top of `into` (just under its
    /// front matter) when `top` (workflow slice: note composer).
    pub fn merge_at(
        &self,
        from_id: &str,
        from_revision: &str,
        into_id: &str,
        into_revision: &str,
        top: bool,
    ) -> Result<MergeReport> {
        if from_id == into_id {
            return Err(Error::Invalid(
                "Choose a different note to merge into".into(),
            ));
        }
        let _lock = self.lock()?;
        let snapshot = self.snapshot_locked()?;
        let from = snapshot.note(from_id)?.clone();
        let into = snapshot.note(into_id)?.clone();
        for (note, expected) in [(&from, from_revision), (&into, into_revision)] {
            if note.revision != expected {
                return Err(Error::Conflict {
                    expected: expected.into(),
                    actual: note.revision.clone(),
                });
            }
        }
        let body = crate::graph::body_start(&from.text);
        let kept = into.text.trim_end_matches(['\n', '\r']);
        let joiner = if kept.is_empty() { "" } else { "\n\n" };
        let mut offset = kept.len() + joiner.len();
        let mut merged = format!("{kept}{joiner}{}", &from.text[body..]);
        // Workflow slice: at the top, `into`'s own text after the insertion moves down.
        let (mut into_body, mut inserted, mut skipped) = (0, 0, 0);
        if top {
            into_body = crate::tags::front_matter(&into.text).map_or(0, |(_, end)| end);
            let moved = from.text[body..].trim_end_matches(['\n', '\r']);
            let rest = into.text[into_body..].trim_start_matches(['\n', '\r']);
            let gap = if rest.is_empty() { "\n" } else { "\n\n" };
            merged = format!("{}{moved}{gap}{rest}", &into.text[..into_body]);
            offset = into_body;
            inserted = moved.len() + gap.len();
            skipped = into.text.len() - into_body - rest.len();
        }
        let shift = |at: usize| {
            if top && at >= into_body {
                at + inserted - skipped.min(at - into_body)
            } else {
                at
            }
        };
        let projected = Snapshot::new(
            snapshot
                .notes
                .iter()
                .filter(|n| n.id != from.id)
                .map(|n| {
                    let text: crate::graph::Text = if n.id == into.id {
                        merged.clone().into()
                    } else {
                        n.text.clone()
                    };
                    Note::from_text(n.id.clone(), n.path.clone(), text)
                })
                .collect(),
        );
        let mut wants = Vec::new();
        for c in snapshot
            .connections
            .iter()
            .filter(|c| c.resolution == "resolved")
        {
            let Some(target) = c.target_id.as_deref() else {
                continue;
            };
            let wiki = c.provenance == "explicit_wikilink";
            let retarget = |t: &str| {
                if t == from.id {
                    into.id.clone()
                } else {
                    t.to_owned()
                }
            };
            if c.source_id == from.id {
                // Moved text: spans shift; front matter links are dropped.
                if c.byte_start < body {
                    continue;
                }
                wants.push(crate::link_rewrite::Want {
                    source_id: into.id.clone(),
                    span: c.byte_start - body + offset..c.byte_end - body + offset,
                    target: retarget(target),
                    wiki,
                });
            } else if target == from.id {
                let span = if c.source_id == into.id {
                    shift(c.byte_start)..shift(c.byte_end)
                } else {
                    c.byte_start..c.byte_end
                };
                wants.push(crate::link_rewrite::Want {
                    source_id: c.source_id.clone(),
                    span,
                    target: into.id.clone(),
                    wiki,
                });
            }
        }
        let plan = crate::link_rewrite::fix(&projected, wants);
        let into_text = plan
            .rewrites
            .iter()
            .find(|r| r.source_id == into.id)
            .map_or(merged.clone(), |r| r.text.clone());
        let total = projected.notes.iter().try_fold(0usize, |sum, n| {
            let len = if n.id == into.id {
                into_text.len()
            } else {
                plan.rewrites
                    .iter()
                    .find(|r| r.source_id == n.id)
                    .map_or(n.text.len(), |r| r.text.len())
            };
            sum.checked_add(len)
        });
        if total.is_none_or(|t| t > MAX_VAULT_BYTES)
            || into_text.len() > MAX_NOTE_BYTES
            || plan.rewrites.iter().any(|r| r.text.len() > MAX_NOTE_BYTES)
        {
            return Err(Error::Invalid(
                "Merging would exceed the notebook's size limits; nothing was changed".into(),
            ));
        }
        // First the note that receives the text, then the other links.
        self.write_locked(&snapshot, &into.id, into_revision, &into_text)?;
        let mut links_updated = plan
            .rewrites
            .iter()
            .find(|r| r.source_id == into.id)
            .map_or(0, |r| r.links);
        let (mut notes_updated, mut failed) = (Vec::new(), Vec::new());
        for r in plan.rewrites.iter().filter(|r| r.source_id != into.id) {
            match self.write_locked(&snapshot, &r.source_id, &r.expected_revision, &r.text) {
                Ok(_) => {
                    links_updated += r.links;
                    notes_updated.push(r.path.clone());
                }
                Err(e) => failed.push((r.path.clone(), e.to_string())),
            }
        }
        let trashed = self.trash_locked(&snapshot, &from.id, from_revision)?;
        let next = self.snapshot_locked()?;
        Ok(MergeReport {
            into: next.note(&into.id)?.clone(),
            snapshot: next,
            trashed,
            links_updated,
            notes_updated,
            unresolved: plan.unresolved,
            failed,
        })
    }

    /// Move a note to the trash while holding the vault lock.
    fn trash_locked(
        &self,
        snapshot: &Snapshot,
        note_id: &str,
        expected_revision: &str,
    ) -> Result<String> {
        let note = snapshot.note(note_id)?.clone();
        let from = self.safe_path(&note.path)?;
        let on_disk = revision(&read_note(&from)?);
        if note.revision != expected_revision || on_disk != expected_revision {
            return Err(Error::Conflict {
                expected: expected_revision.into(),
                actual: on_disk,
            });
        }
        let seconds = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        let short: String = note.id.chars().take(8).collect();
        let relative = format!(".note-lab/trash/{seconds}-{short}/{}", note.path);
        self.ensure_directory(".note-lab/trash")?;
        let to = self.safe_path(&relative)?;
        if let Some(parent) = to.parent() {
            fs::create_dir_all(parent)?;
        }
        self.check_root()?;
        match fs::hard_link(&from, &to) {
            Ok(()) => fs::remove_file(&from)?,
            Err(_) => {
                if fs::symlink_metadata(&to).is_ok() {
                    return Err(Error::Invalid("The trash already has that file".into()));
                }
                fs::rename(&from, &to)?;
            }
        }
        sync_parent(&from)?;
        Ok(relative)
    }

    /// Create an empty folder whose parent already exists.
    pub fn create_folder(&self, relative: &str) -> Result<()> {
        validate_relative(relative)?;
        if Path::new(relative)
            .components()
            .any(|c| c.as_os_str().to_string_lossy().starts_with('.'))
        {
            return Err(Error::Invalid(
                "Folder names cannot start with a dot".into(),
            ));
        }
        let _lock = self.lock()?;
        let path = self.safe_path(relative)?;
        if !path.parent().is_some_and(Path::is_dir) {
            return Err(Error::Invalid("Choose an existing parent folder".into()));
        }
        self.check_root()?;
        fs::create_dir(&path).map_err(|e| match e.kind() {
            std::io::ErrorKind::AlreadyExists => {
                Error::Invalid("A folder or file already uses that name".into())
            }
            _ => e.into(),
        })
    }
}

pub fn validate_relative(relative: &str) -> Result<()> {
    if relative.is_empty()
        || relative.contains('\\')
        || relative.contains('\0')
        || Path::new(relative)
            .components()
            .any(|c| !matches!(c, Component::Normal(_)))
    {
        return Err(Error::Invalid(
            "Use a relative path inside the vault without '..'".into(),
        ));
    }
    Ok(())
}
pub(crate) fn validate_note_path(relative: &str) -> Result<()> {
    validate_relative(relative)?;
    if Path::new(relative)
        .components()
        .any(|c| c.as_os_str().to_string_lossy().starts_with('.'))
        || !Path::new(relative)
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("md"))
    {
        return Err(Error::Invalid(
            "Notes must use a visible .md path inside the vault".into(),
        ));
    }
    Ok(())
}
fn read_note(path: &Path) -> Result<String> {
    let file = File::open(path)?;
    // Sized from the file, so the text is not kept in a buffer that grew by
    // doubling (up to twice its length) while it was read. A file that grew
    // in the meantime still reads in full, up to the limit.
    let hint = file
        .metadata()
        .map_or(0, |m| usize::try_from(m.len()).unwrap_or(0))
        .min(MAX_NOTE_BYTES);
    let mut text = String::with_capacity(hint);
    file.take(MAX_NOTE_BYTES as u64 + 1)
        .read_to_string(&mut text)?;
    if text.len() > MAX_NOTE_BYTES {
        return Err(Error::Invalid(format!(
            "Note exceeds 2 MiB: {}",
            path.display()
        )));
    }
    Ok(text)
}
fn stage(path: &Path, bytes: &[u8]) -> Result<NamedTempFile> {
    let parent = path
        .parent()
        .ok_or_else(|| Error::Invalid("Missing parent directory".into()))?;
    let mut staged = NamedTempFile::new_in(parent)?;
    staged.write_all(bytes)?;
    staged.as_file().sync_all()?;
    Ok(staged)
}
fn atomic_write(path: &Path, bytes: &[u8], create_only: bool) -> Result<()> {
    let staged = stage(path, bytes)?;
    if create_only {
        staged
            .persist_noclobber(path)
            .map_err(|e| Error::Io(e.error))?;
    } else {
        staged.persist(path).map_err(|e| Error::Io(e.error))?;
    }
    sync_parent(path)
}
fn sync_parent(path: &Path) -> Result<()> {
    #[cfg(unix)]
    File::open(
        path.parent()
            .ok_or_else(|| Error::Invalid("Missing parent directory".into()))?,
    )?
    .sync_all()?;
    Ok(())
}
