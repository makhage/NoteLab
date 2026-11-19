//! Files slice: folders and every kind of file in the notebook (notes,
//! canvases, bases, attachments), managed under the vault lock.
//!
//! - `list_tree` is a bounded, read-only listing of folders and files with
//!   their times, for the sidebar tree (hidden names and symbolic links are
//!   left out, as everywhere else).
//! - `move_file` and `move_folder` rename or move. Nothing is ever
//!   overwritten, a name that differs only in case from a neighbour is
//!   refused, and every item is revision-checked (notes by their text, other
//!   files by size and modification time). A folder's notes move one by one
//!   through `Vault::rename`, the same guarded note rename as a single note,
//!   so every link into them is rewritten; links to moved attachments are
//!   rewritten too. The whole move gives one report.
//! - `delete_items` sends notes, files and folders to the notebook trash
//!   (`.note-lab/trash`), to a system trash given by the caller, or deletes
//!   them for good.
//! - `trash_listing`, `restore_trash` and `empty_trash` browse, restore (to
//!   the original path, or a free name beside it) and empty the trash.
use super::*;
use crate::files::plan_file_moves;
use std::collections::HashMap;

/// Directory entries one listing visits at most.
const MAX_VISITED: usize = 200_000;
/// Files that are not notes looked at when rewriting links to them.
const MAX_FILES: usize = 20_000;
/// Trash entries listed at most.
pub const MAX_TRASH_LISTED: usize = 2_000;
const TRASH: &str = ".note-lab/trash";
/// Written beside a trashed file or folder: where it came from.
const MANIFEST: &str = ".note-lab-item.json";
/// Numbered names tried for a restored item before giving up.
const MAX_NUMBERED: u32 = 999;

/// What a tree entry is, by kind of file.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum EntryKind {
    Folder,
    Note,
    Canvas,
    Base,
    Attachment,
}
impl EntryKind {
    /// The kind of a file, by its extension.
    pub fn of_file(path: &str) -> Self {
        let lower = path.to_lowercase();
        if lower.ends_with(".md") {
            EntryKind::Note
        } else if lower.ends_with(".canvas") {
            EntryKind::Canvas
        } else if lower.ends_with(".base") {
            EntryKind::Base
        } else {
            EntryKind::Attachment
        }
    }
}

/// One folder or file in the notebook. Times are milliseconds since 1970
/// (0 when the system does not say).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TreeEntry {
    pub path: String,
    pub kind: EntryKind,
    pub bytes: u64,
    pub modified: i64,
    pub created: i64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TreeListing {
    pub entries: Vec<TreeEntry>,
    /// More entries exist than were listed.
    pub truncated: bool,
}

/// A file that is not a note, as it was seen: its size and modification
/// time in nanoseconds. Operations refuse a file that changed since.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct FileStamp {
    pub bytes: u64,
    pub modified: i64,
}

fn millis(t: std::io::Result<std::time::SystemTime>) -> i64 {
    t.ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_millis().min(i64::MAX as u128) as i64)
}
fn stamp_of(meta: &fs::Metadata) -> FileStamp {
    let modified = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_nanos().min(i64::MAX as u128) as i64);
    FileStamp {
        bytes: meta.len(),
        modified,
    }
}

/// What a move did.
pub struct MoveReport {
    pub from: String,
    pub to: String,
    pub moved_notes: usize,
    pub moved_files: usize,
    /// Links rewritten so they still reach the same notes and files.
    pub links_updated: usize,
    pub notes_updated: Vec<String>,
    /// (source path, link text) left unchanged: no unambiguous new form.
    pub unresolved: Vec<(String, String)>,
    /// (path, error) for steps that did not happen.
    pub failed: Vec<(String, String)>,
    pub snapshot: Snapshot,
}

/// One thing to delete, with what it was when the user chose it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Doomed {
    Note {
        id: String,
        revision: String,
    },
    File {
        path: String,
        stamp: FileStamp,
    },
    /// A folder, with every note inside it as (id, revision).
    Folder {
        path: String,
        notes: Vec<(String, String)>,
    },
}
impl Doomed {
    fn label(&self, snapshot: &Snapshot) -> String {
        match self {
            Doomed::Note { id, .. } => snapshot
                .note(id)
                .map_or_else(|_| id.clone(), |n| n.path.clone()),
            Doomed::File { path, .. } | Doomed::Folder { path, .. } => path.clone(),
        }
    }
}

/// Where deleted things go.
pub enum Deletion<'a> {
    /// `.note-lab/trash`, restorable from the Trash view.
    Notebook,
    /// The system's trash, through this function (given an absolute path).
    System(&'a (dyn Fn(&Path) -> std::io::Result<()> + Sync)),
    /// Removed for good.
    Permanent,
}

/// What a deletion did.
pub struct DeleteReport {
    /// (path, where it went: a notebook trash path, or `None`).
    pub done: Vec<(String, Option<String>)>,
    pub failed: Vec<(String, String)>,
    pub snapshot: Snapshot,
}

/// Something in the notebook trash.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TrashItem {
    /// The trash entry's folder name (`<seconds>-<id>`).
    pub key: String,
    /// The path it had in the notebook.
    pub path: String,
    pub folder: bool,
    /// When it was deleted, in seconds since 1970 (0 when unknown).
    pub deleted: i64,
    pub bytes: u64,
}

/// A visible, relative notebook path (no hidden parts, no `..`).
fn visible_path(relative: &str) -> Result<()> {
    validate_relative(relative)?;
    if relative
        .split('/')
        .any(|c| c.starts_with('.') || c.trim().is_empty())
    {
        return Err(Error::Invalid(
            "Use visible names: they cannot start with a dot or be empty".into(),
        ));
    }
    Ok(())
}

/// Moving `from` onto `to` without ever replacing anything there. A regular
/// file is hard-linked (which fails when the name is taken) and then its
/// old name removed; anything else is renamed after checking the name is
/// free.
fn move_no_clobber(from: &Path, to: &Path) -> Result<()> {
    let meta = fs::symlink_metadata(from)?;
    if meta.is_file() {
        match fs::hard_link(from, to) {
            Ok(()) => {
                fs::remove_file(from)?;
                return Ok(());
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                return Err(Error::Invalid("A file already uses that name".into()))
            }
            Err(_) => {}
        }
    }
    if fs::symlink_metadata(to).is_ok() {
        return Err(Error::Invalid("A file already uses that name".into()));
    }
    fs::rename(from, to)?;
    Ok(())
}

/// Whether two paths are the same file (a case-only rename on a volume that
/// ignores case).
fn same_file(a: &Path, b: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        match (fs::symlink_metadata(a), fs::symlink_metadata(b)) {
            (Ok(x), Ok(y)) => (x.dev(), x.ino()) == (y.dev(), y.ino()),
            _ => false,
        }
    }
    #[cfg(not(unix))]
    {
        let _ = (a, b);
        false
    }
}

fn now_seconds() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

impl Vault {
    /// Every visible folder and file, by path, with times: at most `limit`
    /// entries and `MAX_VISITED` directory entries looked at. Read-only, so
    /// it takes no lock and never makes a save wait.
    pub fn list_tree(&self, limit: usize) -> Result<TreeListing> {
        self.check_root()?;
        let mut listing = TreeListing::default();
        let mut stack = vec![self.root.clone()];
        let mut visited = 0usize;
        'walk: while let Some(dir) = stack.pop() {
            let entries = match fs::read_dir(&dir) {
                Ok(e) => e,
                // A folder removed meanwhile, or unreadable: skip it.
                Err(_) if dir != self.root => continue,
                Err(e) => return Err(e.into()),
            };
            for entry in entries {
                let Ok(entry) = entry else { continue };
                visited += 1;
                if visited > MAX_VISITED || listing.entries.len() >= limit {
                    listing.truncated = true;
                    break 'walk;
                }
                let name = entry.file_name();
                let Some(name) = name.to_str() else { continue };
                if name.starts_with('.') {
                    continue;
                }
                // Not followed: on Unix this does not traverse a link.
                let Ok(meta) = entry.metadata() else { continue };
                if meta.file_type().is_symlink() {
                    continue;
                }
                let path = entry.path();
                let Some(rel) = path.strip_prefix(&self.root).ok().and_then(|p| p.to_str()) else {
                    continue;
                };
                let rel = rel.replace('\\', "/");
                let kind = if meta.is_dir() {
                    stack.push(path);
                    EntryKind::Folder
                } else if meta.is_file() {
                    EntryKind::of_file(&rel)
                } else {
                    continue;
                };
                listing.entries.push(TreeEntry {
                    path: rel,
                    kind,
                    bytes: if kind == EntryKind::Folder {
                        0
                    } else {
                        meta.len()
                    },
                    modified: millis(meta.modified()),
                    created: millis(meta.created()),
                });
            }
        }
        listing.entries.sort_by(|a, b| a.path.cmp(&b.path));
        Ok(listing)
    }

    /// The stamp of a visible regular file (not followed through links).
    pub fn file_stamp(&self, relative: &str) -> Result<FileStamp> {
        visible_path(relative)?;
        let meta = fs::symlink_metadata(self.safe_path(relative)?)?;
        if !meta.is_file() {
            return Err(Error::Invalid(format!("{relative} is not a file")));
        }
        Ok(stamp_of(&meta))
    }

    /// Refuse `relative` when another entry in its folder has the same name
    /// ignoring case (links would not tell them apart). `except` is the
    /// item being renamed itself.
    fn refuse_case_clash(&self, relative: &str, except: Option<&Path>) -> Result<()> {
        let path = self.safe_path(relative)?;
        let Some(parent) = path.parent() else {
            return Ok(());
        };
        let wanted = relative
            .rsplit('/')
            .next()
            .unwrap_or(relative)
            .to_lowercase();
        for entry in fs::read_dir(parent)? {
            let entry = entry?;
            if entry.file_name().to_string_lossy().to_lowercase() != wanted {
                continue;
            }
            if except.is_some_and(|e| same_file(e, &entry.path())) {
                continue;
            }
            return Err(Error::Invalid(format!(
                "Something named {} is already there (names are compared without case)",
                entry.file_name().to_string_lossy()
            )));
        }
        Ok(())
    }

    /// Visible files that are not notes, by path (for rewriting links).
    fn files_locked(&self) -> Result<Vec<String>> {
        Ok(self
            .notebook_files(MAX_FILES)?
            .0
            .into_iter()
            .map(|f| f.path)
            .collect())
    }

    /// Write planned link rewrites, each with its own revision check, into
    /// `report`; returns whether anything was written.
    fn write_plan_locked(
        &self,
        snapshot: &Snapshot,
        plan: crate::link_rewrite::RewritePlan,
        report: &mut MoveReport,
    ) -> bool {
        report.unresolved.extend(plan.unresolved);
        let mut wrote = false;
        for r in plan.rewrites {
            if r.text.len() > MAX_NOTE_BYTES {
                report
                    .failed
                    .push((r.path, "the note would exceed 2 MiB".into()));
                continue;
            }
            match self.write_locked(snapshot, &r.source_id, &r.expected_revision, &r.text) {
                Ok(changed) => {
                    wrote |= changed;
                    report.links_updated += r.links;
                    if !report.notes_updated.contains(&r.path) {
                        report.notes_updated.push(r.path);
                    }
                }
                Err(e) => report.failed.push((r.path, e.to_string())),
            }
        }
        wrote
    }

    /// Rename or move a file that is not a note (a picture, a PDF, a canvas,
    /// a base) to `to`, whose folder must exist. Links to it are rewritten.
    pub fn move_file(&self, from: &str, to: &str, expected: &FileStamp) -> Result<MoveReport> {
        visible_path(from)?;
        visible_path(to)?;
        for p in [from, to] {
            if EntryKind::of_file(p) == EntryKind::Note {
                return Err(Error::Invalid(
                    "Notes are renamed with Rename; a file cannot become a note here".into(),
                ));
            }
        }
        let _lock = self.lock()?;
        let snapshot = self.snapshot_locked()?;
        let source = self.safe_path(from)?;
        let meta = fs::symlink_metadata(&source)?;
        if !meta.is_file() {
            return Err(Error::Invalid(format!("{from} is not a file")));
        }
        let actual = stamp_of(&meta);
        if actual != *expected {
            return Err(Error::Conflict {
                expected: format!("{from} as it was listed"),
                actual: format!("{from} changed since ({} bytes)", actual.bytes),
            });
        }
        let to = self.existing_parent_case(to)?;
        let mut report = MoveReport {
            from: from.to_owned(),
            to: to.clone(),
            moved_notes: 0,
            moved_files: 0,
            links_updated: 0,
            notes_updated: Vec::new(),
            unresolved: Vec::new(),
            failed: Vec::new(),
            snapshot,
        };
        if from == to {
            return Ok(report);
        }
        let destination = self.safe_path(&to)?;
        if !destination.parent().is_some_and(Path::is_dir) {
            return Err(Error::Invalid("Choose an existing folder".into()));
        }
        self.refuse_case_clash(&to, Some(&source))?;
        let files = self.files_locked()?;
        self.check_root()?;
        if from.to_lowercase() == to.to_lowercase() {
            if fs::symlink_metadata(&destination).is_ok() && !same_file(&source, &destination) {
                return Err(Error::Invalid("A file already uses that name".into()));
            }
            fs::rename(&source, &destination)?;
        } else {
            move_no_clobber(&source, &destination)?;
        }
        sync_parent(&destination)?;
        if source.parent() != destination.parent() {
            sync_parent(&source)?;
        }
        report.moved_files = 1;
        let plan = plan_file_moves(
            &report.snapshot,
            &HashMap::new(),
            &files,
            &[(from.to_owned(), to.clone())],
        );
        let snapshot = std::mem::replace(&mut report.snapshot, Snapshot::new(Vec::new()));
        let wrote = self.write_plan_locked(&snapshot, plan, &mut report);
        report.snapshot = if wrote {
            self.snapshot_locked()?
        } else {
            snapshot
        };
        Ok(report)
    }

    /// Rename or move the folder `from` to `to` (whose parent must exist and
    /// which must not exist). `expected` lists every note inside as (id,
    /// revision); anything else there means the folder changed since it was
    /// shown, and nothing is done. Three guarded steps make one operation
    /// with one report: under the lock, the new folder (and its subfolders)
    /// is claimed; then each note moves through `rename`, the same guarded
    /// note rename as a single note, so the links into it (and whatever else
    /// that rename keeps up to date) follow; then, under the lock again, the
    /// other files move, links to them are rewritten, and the emptied old
    /// folders are removed.
    pub fn move_folder(
        &self,
        from: &str,
        to: &str,
        expected: &[(String, String)],
    ) -> Result<MoveReport> {
        visible_path(from)?;
        visible_path(to)?;
        let (from_l, to_l) = (from.to_lowercase(), to.to_lowercase());
        if to_l.starts_with(&format!("{from_l}/")) {
            return Err(Error::Invalid(
                "A folder cannot be moved inside itself".into(),
            ));
        }
        let prefix = format!("{from}/");
        let mut report = MoveReport {
            from: from.to_owned(),
            to: to.to_owned(),
            moved_notes: 0,
            moved_files: 0,
            links_updated: 0,
            notes_updated: Vec::new(),
            unresolved: Vec::new(),
            failed: Vec::new(),
            snapshot: Snapshot::new(Vec::new()),
        };
        // 1. Check what is there and claim the new name, under the lock.
        let (snapshot, inside, others, files, source, destination) = {
            let _lock = self.lock()?;
            let snapshot = self.snapshot_locked()?;
            let source = self.safe_path(from)?;
            let meta = fs::symlink_metadata(&source)?;
            if !meta.is_dir() {
                return Err(Error::Invalid(format!("{from} is not a folder")));
            }
            let inside: Vec<(String, String)> = snapshot
                .notes
                .iter()
                .filter(|n| n.path.starts_with(&prefix))
                .map(|n| (n.id.clone(), n.path.clone()))
                .collect();
            let mut seen: Vec<(String, String)> = snapshot
                .notes
                .iter()
                .filter(|n| n.path.starts_with(&prefix))
                .map(|n| (n.id.clone(), n.revision.clone()))
                .collect();
            let mut wanted = expected.to_vec();
            seen.sort();
            wanted.sort();
            if seen != wanted {
                return Err(Error::Conflict {
                    expected: format!("{} notes in {from} as shown", wanted.len()),
                    actual: format!("{} notes there now, or changed text", seen.len()),
                });
            }
            let to = self.existing_parent_case(to)?;
            report.to = to.clone();
            if from == to {
                report.snapshot = snapshot;
                return Ok(report);
            }
            let destination = self.safe_path(&to)?;
            if !destination.parent().is_some_and(Path::is_dir) {
                return Err(Error::Invalid(
                    "Choose an existing folder to move into".into(),
                ));
            }
            self.refuse_case_clash(&to, Some(&source))?;
            self.check_root()?;
            if from_l == to_l {
                // Only the letter case changes: links match without case,
                // so the folder is renamed in one step and the ledger follows.
                if fs::symlink_metadata(&destination).is_ok() && !same_file(&source, &destination) {
                    return Err(Error::Invalid("A folder already uses that name".into()));
                }
                fs::rename(&source, &destination)?;
                sync_parent(&destination)?;
                let mut ledger = self.read_ledger()?;
                for entry in ledger.notes.iter_mut().filter(|n| n.active) {
                    if let Some(rest) = entry.path.strip_prefix(&prefix) {
                        entry.path = format!("{to}/{rest}");
                    }
                }
                atomic_write(
                    &self.safe_path(".note-lab/identities.json")?,
                    &serde_json::to_vec_pretty(&ledger)?,
                    false,
                )?;
                report.moved_notes = inside.len();
                report.snapshot = self.snapshot_locked()?;
                return Ok(report);
            }
            // Everything inside, before anything moves: folders, and files
            // that are not notes (hidden ones and links too: they belong here).
            let note_paths: BTreeSet<&str> = inside.iter().map(|(_, p)| p.as_str()).collect();
            let mut folders = Vec::new();
            let mut others = Vec::new();
            let mut stack = vec![String::new()];
            let mut visited = 0usize;
            while let Some(rel) = stack.pop() {
                let dir = if rel.is_empty() {
                    source.clone()
                } else {
                    source.join(&rel)
                };
                for entry in fs::read_dir(&dir)? {
                    let entry = entry?;
                    visited += 1;
                    if visited > MAX_VISITED {
                        return Err(Error::Invalid(
                            "That folder holds too many items to move at once".into(),
                        ));
                    }
                    let name = entry
                        .file_name()
                        .to_str()
                        .ok_or_else(|| Error::Invalid("File names must be UTF-8".into()))?
                        .to_owned();
                    let child = if rel.is_empty() {
                        name
                    } else {
                        format!("{rel}/{name}")
                    };
                    let kind = entry.file_type()?;
                    if kind.is_dir() && !kind.is_symlink() {
                        folders.push(child.clone());
                        stack.push(child);
                    } else if !note_paths.contains(format!("{from}/{child}").as_str()) {
                        others.push(child);
                    }
                }
            }
            folders.sort_by_key(|f| (f.matches('/').count(), f.clone()));
            let files = self.files_locked()?;
            // Claim the new name: creating it fails if anything is there.
            fs::create_dir(&destination).map_err(|e| match e.kind() {
                std::io::ErrorKind::AlreadyExists => {
                    Error::Invalid("Something already uses that name".into())
                }
                _ => e.into(),
            })?;
            for f in &folders {
                fs::create_dir(destination.join(f))?;
            }
            (snapshot, inside, others, files, source, destination)
        };
        let to = report.to.clone();
        // 2. Each note through the guarded note rename (its own lock and
        // revision check), links and all.
        let mut current = snapshot;
        let mut before_paths = HashMap::new();
        let mut stopped = false;
        for (id, old) in &inside {
            let new = format!("{to}/{}", &old[prefix.len()..]);
            // Earlier renames may have rewritten a link in this note: its
            // revision is taken from the latest snapshot.
            let revision = match current.note(id) {
                Ok(n) => n.revision.clone(),
                Err(e) => {
                    report.failed.push((old.clone(), e.to_string()));
                    continue;
                }
            };
            match self.rename(id, &revision, &new) {
                Ok(r) => {
                    report.moved_notes += 1;
                    report.links_updated += r.links_updated;
                    for p in r.notes_updated {
                        if !report.notes_updated.contains(&p) {
                            report.notes_updated.push(p);
                        }
                    }
                    report.unresolved.extend(r.unresolved);
                    report.failed.extend(r.failed);
                    before_paths.insert(id.clone(), old.clone());
                    current = r.snapshot;
                }
                Err(e) => {
                    report.failed.push((old.clone(), e.to_string()));
                    stopped = true;
                    break;
                }
            }
        }
        // 3. The other files, never replacing anything; the emptied old
        // folders; links to the moved files and the moved notes' own links
        // to files. Under the lock again.
        let _lock = self.lock()?;
        let mut moves = Vec::new();
        if !stopped {
            self.check_root()?;
            for rel in &others {
                match move_no_clobber(&source.join(rel), &destination.join(rel)) {
                    Ok(()) => {
                        report.moved_files += 1;
                        let old = format!("{from}/{rel}");
                        if files.iter().any(|f| *f == old) {
                            moves.push((old, format!("{to}/{rel}")));
                        }
                    }
                    Err(e) => report.failed.push((format!("{from}/{rel}"), e.to_string())),
                }
            }
            // Deepest first; anything left stays.
            let mut left: Vec<PathBuf> = Vec::new();
            let mut stack = vec![source.clone()];
            while let Some(dir) = stack.pop() {
                if let Ok(entries) = fs::read_dir(&dir) {
                    for e in entries.flatten() {
                        if e.file_type().is_ok_and(|k| k.is_dir() && !k.is_symlink()) {
                            stack.push(e.path());
                        }
                    }
                }
                left.push(dir);
            }
            for dir in left.iter().rev() {
                let _ = fs::remove_dir(dir);
            }
            if fs::symlink_metadata(&source).is_ok() {
                report.failed.push((
                    from.to_owned(),
                    "some items could not move, so the old folder stays".into(),
                ));
            }
            sync_parent(&destination)?;
            sync_parent(&source)?;
        } else {
            report.failed.push((
                from.to_owned(),
                "stopped: the notes not yet moved stay in the old folder".into(),
            ));
        }
        let current = self.snapshot_locked()?;
        let plan = plan_file_moves(&current, &before_paths, &files, &moves);
        let wrote = self.write_plan_locked(&current, plan, &mut report);
        report.snapshot = if wrote {
            self.snapshot_locked()?
        } else {
            current
        };
        Ok(report)
    }

    /// After notes moved (id → the path each had before), rewrite their own
    /// links to files that no longer reach the same file from the new place
    /// (`![](../pics/a.png)` from a note one folder deeper). Each rewrite is
    /// revision-checked; returns how many links changed and the snapshot.
    pub fn relink_moved_notes(&self, moved: &HashMap<String, String>) -> Result<(usize, Snapshot)> {
        let _lock = self.lock()?;
        let snapshot = self.snapshot_locked()?;
        let files = self.files_locked()?;
        let plan = plan_file_moves(&snapshot, moved, &files, &[]);
        let mut report = MoveReport {
            from: String::new(),
            to: String::new(),
            moved_notes: 0,
            moved_files: 0,
            links_updated: 0,
            notes_updated: Vec::new(),
            unresolved: Vec::new(),
            failed: Vec::new(),
            snapshot: Snapshot::new(Vec::new()),
        };
        let wrote = self.write_plan_locked(&snapshot, plan, &mut report);
        let snapshot = if wrote {
            self.snapshot_locked()?
        } else {
            snapshot
        };
        Ok((report.links_updated, snapshot))
    }

    /// Copy a file that is not a note beside itself under a free name
    /// (`photo 2.png`); returns the copy's path.
    pub fn copy_file(&self, from: &str) -> Result<String> {
        visible_path(from)?;
        if EntryKind::of_file(from) == EntryKind::Note {
            return Err(Error::Invalid("Copy notes with Make a copy".into()));
        }
        let _lock = self.lock()?;
        let source = self.safe_path(from)?;
        let meta = fs::symlink_metadata(&source)?;
        if !meta.is_file() {
            return Err(Error::Invalid(format!("{from} is not a file")));
        }
        if meta.len() > MAX_ATTACHMENT_BYTES {
            return Err(Error::Invalid(
                "Files larger than 50 MiB are not copied".into(),
            ));
        }
        let folder = crate::files::folder_of(from);
        let parent = source
            .parent()
            .ok_or_else(|| Error::Invalid("Missing parent folder".into()))?;
        let mut staged = NamedTempFile::new_in(parent)?;
        let mut input = File::open(&source)?;
        let copied = std::io::copy(
            &mut (&mut input).take(MAX_ATTACHMENT_BYTES + 1),
            staged.as_file_mut(),
        )?;
        if copied > MAX_ATTACHMENT_BYTES {
            return Err(Error::Invalid(
                "Files larger than 50 MiB are not copied".into(),
            ));
        }
        staged.as_file().sync_all()?;
        let name = from.rsplit('/').next().unwrap_or(from);
        let taken: BTreeSet<String> = fs::read_dir(parent)?
            .filter_map(|e| e.ok()?.file_name().to_str().map(str::to_lowercase))
            .collect();
        for n in 2..=MAX_NUMBERED {
            let candidate = numbered_name(name, n);
            if taken.contains(&candidate.to_lowercase()) {
                continue;
            }
            let relative = if folder.is_empty() {
                candidate
            } else {
                format!("{folder}/{candidate}")
            };
            let path = self.safe_path(&relative)?;
            self.check_root()?;
            match staged.persist_noclobber(&path) {
                Ok(_) => {
                    sync_parent(&path)?;
                    return Ok(relative);
                }
                Err(e) if e.error.kind() == std::io::ErrorKind::AlreadyExists => staged = e.file,
                Err(e) => return Err(Error::Io(e.error)),
            }
        }
        Err(Error::Invalid(format!(
            "There are already {MAX_NUMBERED} copies of {name}"
        )))
    }

    /// A new, empty trash entry folder: `.note-lab/trash/<seconds>-<id>`.
    fn new_trash_entry(&self, item: &str, folder: bool) -> Result<(String, PathBuf)> {
        self.ensure_directory(".note-lab")?;
        self.ensure_directory(TRASH)?;
        let short: String = Uuid::new_v4()
            .simple()
            .to_string()
            .chars()
            .take(8)
            .collect();
        let key = format!("{}-{short}", now_seconds());
        let relative = format!("{TRASH}/{key}");
        let path = self.safe_path(&relative)?;
        fs::create_dir(&path)?;
        atomic_write(
            &path.join(MANIFEST),
            &serde_json::to_vec(&serde_json::json!({ "path": item, "folder": folder }))?,
            true,
        )?;
        Ok((relative, path))
    }

    /// Move the visible item at `relative` into a new trash entry, keeping
    /// its path inside it; returns where it went.
    fn to_trash_locked(&self, relative: &str, folder: bool) -> Result<String> {
        let from = self.safe_path(relative)?;
        let (entry, entry_path) = self.new_trash_entry(relative, folder)?;
        let to = entry_path.join(relative);
        if let Some(parent) = to.parent() {
            fs::create_dir_all(parent)?;
        }
        self.check_root()?;
        move_no_clobber(&from, &to)?;
        sync_parent(&from)?;
        Ok(format!("{entry}/{relative}"))
    }

    /// Delete notes, files and folders, each checked against what the user
    /// saw. Items inside a folder that is also listed are left to it. Each
    /// item succeeds or fails on its own; the report says which.
    pub fn delete_items(&self, items: &[Doomed], how: Deletion<'_>) -> Result<DeleteReport> {
        let _lock = self.lock()?;
        let snapshot = self.snapshot_locked()?;
        let folders: Vec<String> = items
            .iter()
            .filter_map(|i| match i {
                Doomed::Folder { path, .. } => Some(format!("{path}/")),
                _ => None,
            })
            .collect();
        let mut report = DeleteReport {
            done: Vec::new(),
            failed: Vec::new(),
            snapshot: Snapshot::new(Vec::new()),
        };
        for item in items {
            let label = item.label(&snapshot);
            if folders.iter().any(|f| label.starts_with(f.as_str())) {
                continue;
            }
            match self.delete_one_locked(&snapshot, item, &how) {
                Ok(at) => report.done.push((label, at)),
                Err(e) => report.failed.push((label, e.to_string())),
            }
        }
        report.snapshot = self.snapshot_locked()?;
        Ok(report)
    }

    fn delete_one_locked(
        &self,
        snapshot: &Snapshot,
        item: &Doomed,
        how: &Deletion<'_>,
    ) -> Result<Option<String>> {
        let (relative, folder) = match item {
            Doomed::Note { id, revision } => {
                if let Deletion::Notebook = how {
                    return self.trash_locked(snapshot, id, revision).map(Some);
                }
                let note = snapshot.note(id)?;
                let on_disk = revision_of_file(&self.safe_path(&note.path)?)?;
                if note.revision != *revision || on_disk != *revision {
                    return Err(Error::Conflict {
                        expected: revision.clone(),
                        actual: on_disk,
                    });
                }
                (note.path.clone(), false)
            }
            Doomed::File { path, stamp } => {
                visible_path(path)?;
                let meta = fs::symlink_metadata(self.safe_path(path)?)?;
                if !meta.is_file() || stamp_of(&meta) != *stamp {
                    return Err(Error::Conflict {
                        expected: format!("{path} as it was listed"),
                        actual: format!("{path} changed since"),
                    });
                }
                (path.clone(), false)
            }
            Doomed::Folder { path, notes } => {
                visible_path(path)?;
                let meta = fs::symlink_metadata(self.safe_path(path)?)?;
                if !meta.is_dir() {
                    return Err(Error::Invalid(format!("{path} is not a folder")));
                }
                let prefix = format!("{path}/");
                let mut seen: Vec<(String, String)> = snapshot
                    .notes
                    .iter()
                    .filter(|n| n.path.starts_with(&prefix))
                    .map(|n| (n.id.clone(), n.revision.clone()))
                    .collect();
                let mut wanted = notes.clone();
                seen.sort();
                wanted.sort();
                if seen != wanted {
                    return Err(Error::Conflict {
                        expected: format!("{} notes in {path} as shown", wanted.len()),
                        actual: format!("{} notes there now, or changed text", seen.len()),
                    });
                }
                (path.clone(), true)
            }
        };
        let absolute = self.safe_path(&relative)?;
        self.check_root()?;
        match how {
            Deletion::Notebook => self.to_trash_locked(&relative, folder).map(Some),
            Deletion::System(send) => {
                send(&absolute)?;
                if fs::symlink_metadata(&absolute).is_ok() {
                    return Err(Error::Invalid(
                        "The system trash did not take it; it is still here".into(),
                    ));
                }
                sync_parent(&absolute)?;
                Ok(None)
            }
            Deletion::Permanent => {
                if folder {
                    fs::remove_dir_all(&absolute)?;
                } else {
                    fs::remove_file(&absolute)?;
                }
                sync_parent(&absolute)?;
                Ok(None)
            }
        }
    }

    /// One trash entry: what it holds and where it came from. Entries this
    /// slice writes carry a small manifest; older note entries are read by
    /// following their single path down to the note.
    fn trash_entry(&self, key: &str) -> Result<Option<TrashItem>> {
        let entry = self.safe_path(&format!("{TRASH}/{key}"))?;
        let meta = fs::symlink_metadata(&entry)?;
        if !meta.is_dir() {
            return Ok(None);
        }
        let deleted = key
            .split('-')
            .next()
            .and_then(|s| s.parse::<i64>().ok())
            .unwrap_or(0);
        let manifest = fs::read(entry.join(MANIFEST))
            .ok()
            .and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok());
        if let Some(m) = manifest {
            let path = m["path"].as_str().unwrap_or_default().to_owned();
            if visible_path(&path).is_ok() {
                if let Ok(meta) = fs::symlink_metadata(entry.join(&path)) {
                    if !meta.file_type().is_symlink() {
                        return Ok(Some(TrashItem {
                            key: key.to_owned(),
                            path,
                            folder: meta.is_dir(),
                            deleted,
                            bytes: if meta.is_file() { meta.len() } else { 0 },
                        }));
                    }
                }
            }
            return Ok(None);
        }
        // Follow the only visible child down until a file (or a branch).
        let mut parts: Vec<String> = Vec::new();
        let mut here = entry.clone();
        for _ in 0..64 {
            let children: Vec<_> = fs::read_dir(&here)?
                .filter_map(|e| e.ok())
                .filter(|e| !e.file_name().to_string_lossy().starts_with('.'))
                .take(2)
                .collect();
            if children.len() != 1 {
                break;
            }
            let child = &children[0];
            let kind = child.file_type()?;
            if kind.is_symlink() {
                return Ok(None);
            }
            parts.push(child.file_name().to_string_lossy().into_owned());
            here = child.path();
            if !kind.is_dir() {
                break;
            }
        }
        if parts.is_empty() {
            return Ok(None);
        }
        let meta = fs::symlink_metadata(&here)?;
        Ok(Some(TrashItem {
            key: key.to_owned(),
            path: parts.join("/"),
            folder: meta.is_dir(),
            deleted,
            bytes: if meta.is_file() { meta.len() } else { 0 },
        }))
    }

    /// What is in the notebook trash, newest first: at most
    /// `MAX_TRASH_LISTED`, and whether more were left out. Read-only.
    pub fn trash_listing(&self) -> Result<(Vec<TrashItem>, bool)> {
        self.check_root()?;
        let dir = self.safe_path(TRASH)?;
        let entries = match fs::read_dir(&dir) {
            Ok(e) => e,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok((Vec::new(), false)),
            Err(e) => return Err(e.into()),
        };
        let mut items = Vec::new();
        let mut more = false;
        for entry in entries {
            let entry = entry?;
            let Some(key) = entry.file_name().to_str().map(str::to_owned) else {
                continue;
            };
            if key.starts_with('.') {
                continue;
            }
            if items.len() >= MAX_TRASH_LISTED {
                more = true;
                break;
            }
            if let Ok(Some(item)) = self.trash_entry(&key) {
                items.push(item);
            }
        }
        items.sort_by(|a, b| b.deleted.cmp(&a.deleted).then_with(|| a.path.cmp(&b.path)));
        Ok((items, more))
    }

    /// Put a trashed item back at its original path, or under a free name
    /// beside it (`Plan 2.md`) when that path is taken; missing folders on
    /// the way are made. A note gets its old identity back (so its history
    /// and pins follow) when the ledger still knows it. Returns where it went.
    pub fn restore_trash(&self, key: &str) -> Result<(String, Snapshot)> {
        if key.is_empty() || key.starts_with('.') || key.contains(['/', '\\']) || key.len() > 120 {
            return Err(Error::Invalid("Not a trash entry".into()));
        }
        let _lock = self.lock()?;
        let item = self
            .trash_entry(key)?
            .ok_or_else(|| Error::Missing(format!("{key} in the trash")))?;
        let entry = self.safe_path(&format!("{TRASH}/{key}"))?;
        let from = entry.join(&item.path);
        // Notes inside, with their text revisions, to reclaim identities.
        let mut notes = Vec::new();
        let collect = |rel: &str, path: &Path, notes: &mut Vec<(String, String)>| {
            if EntryKind::of_file(rel) == EntryKind::Note {
                if let Ok(text) = read_note(path) {
                    notes.push((rel.to_owned(), revision(&text)));
                }
            }
        };
        if item.folder {
            let mut stack = vec![(item.path.clone(), from.clone())];
            let mut visited = 0;
            while let Some((rel, dir)) = stack.pop() {
                for e in fs::read_dir(&dir)?.flatten() {
                    visited += 1;
                    if visited > MAX_VISITED {
                        break;
                    }
                    let name = e.file_name().to_string_lossy().into_owned();
                    if name.starts_with('.') {
                        continue;
                    }
                    let child = format!("{rel}/{name}");
                    match e.file_type() {
                        Ok(k) if k.is_dir() => stack.push((child, e.path())),
                        Ok(k) if k.is_file() => collect(&child, &e.path(), &mut notes),
                        _ => {}
                    }
                }
            }
        } else {
            collect(&item.path, &from, &mut notes);
        }
        // Folders on the way, made one checked level at a time.
        let folder = crate::files::folder_of(&item.path).to_owned();
        if !folder.is_empty() {
            let mut prefix = String::new();
            for part in folder.split('/') {
                if !prefix.is_empty() {
                    prefix.push('/');
                }
                prefix.push_str(part);
                self.ensure_directory(&prefix)?;
            }
        }
        let name = item.path.rsplit('/').next().unwrap_or(&item.path);
        let mut target = None;
        for n in 1..=MAX_NUMBERED {
            let candidate = numbered_name(name, n);
            let relative = if folder.is_empty() {
                candidate
            } else {
                format!("{folder}/{candidate}")
            };
            if self.refuse_case_clash(&relative, None).is_ok()
                && fs::symlink_metadata(self.safe_path(&relative)?).is_err()
            {
                target = Some(relative);
                break;
            }
        }
        let target = target
            .ok_or_else(|| Error::Invalid(format!("Too many items are named like {name} there")))?;
        let destination = self.safe_path(&target)?;
        self.check_root()?;
        if item.folder {
            // Claim the name, then move the folder onto that empty claim.
            fs::create_dir(&destination)?;
            if let Err(e) = fs::rename(&from, &destination) {
                let _ = fs::remove_dir(&destination);
                return Err(e.into());
            }
        } else {
            move_no_clobber(&from, &destination)?;
        }
        sync_parent(&destination)?;
        // The old identities, for notes the ledger still remembers.
        let mut ledger = self.read_ledger()?;
        let mut changed = false;
        for (old, rev) in &notes {
            let new = format!("{target}{}", &old[item.path.len()..]);
            if let Some(entry) = ledger
                .notes
                .iter_mut()
                .find(|n| !n.active && n.path == *old && n.revision == *rev)
            {
                entry.path = new;
                entry.active = true;
                changed = true;
            }
        }
        if changed && self.read_ledger_paths_free(&ledger) {
            atomic_write(
                &self.safe_path(".note-lab/identities.json")?,
                &serde_json::to_vec_pretty(&ledger)?,
                false,
            )?;
        }
        // The emptied entry goes, unless something visible is still in it.
        if !has_visible_files(&entry) {
            let _ = fs::remove_dir_all(&entry);
        }
        Ok((target, self.snapshot_locked()?))
    }

    /// Whether every active ledger path is used once (the restored notes'
    /// new paths are free, but check before writing).
    fn read_ledger_paths_free(&self, ledger: &Ledger) -> bool {
        let mut paths = BTreeSet::new();
        ledger
            .notes
            .iter()
            .filter(|n| n.active)
            .all(|n| paths.insert(n.path.as_str()))
    }

    /// Delete everything in the notebook trash for good; returns how many
    /// entries went.
    pub fn empty_trash(&self) -> Result<usize> {
        let _lock = self.lock()?;
        let dir = self.safe_path(TRASH)?;
        let entries = match fs::read_dir(&dir) {
            Ok(e) => e,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(0),
            Err(e) => return Err(e.into()),
        };
        let mut count = 0;
        self.check_root()?;
        for entry in entries {
            let entry = entry?;
            let kind = entry.file_type()?;
            // A link is removed itself; nothing it points to is touched.
            if kind.is_dir() && !kind.is_symlink() {
                fs::remove_dir_all(entry.path())?;
            } else {
                fs::remove_file(entry.path())?;
            }
            count += 1;
        }
        sync_parent(&dir.join("x"))?;
        Ok(count)
    }
}

/// The revision of a note file's text.
fn revision_of_file(path: &Path) -> Result<String> {
    Ok(revision(&read_note(path)?))
}

/// Whether a folder holds any visible file (manifests and empty folders do
/// not count).
fn has_visible_files(dir: &Path) -> bool {
    let mut stack = vec![dir.to_path_buf()];
    let mut visited = 0;
    while let Some(d) = stack.pop() {
        let Ok(entries) = fs::read_dir(&d) else {
            return true;
        };
        for e in entries.flatten() {
            visited += 1;
            if visited > 10_000 {
                return true;
            }
            if e.file_name().to_string_lossy().starts_with('.') {
                continue;
            }
            match e.file_type() {
                Ok(k) if k.is_dir() && !k.is_symlink() => stack.push(e.path()),
                _ => return true,
            }
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    fn notebook(files: &[(&str, &str)]) -> (tempfile::TempDir, Vault) {
        let dir = tempfile::tempdir().unwrap();
        for (path, text) in files {
            let p = dir.path().join(path);
            fs::create_dir_all(p.parent().unwrap()).unwrap();
            fs::write(p, text).unwrap();
        }
        let vault = Vault::open(dir.path()).unwrap();
        (dir, vault)
    }
    fn id(v: &Vault, path: &str) -> (String, String) {
        let s = v.snapshot().unwrap();
        let n = s.notes.iter().find(|n| n.path == path).unwrap();
        (n.id.clone(), n.revision.clone())
    }
    fn inside(v: &Vault, folder: &str) -> Vec<(String, String)> {
        v.snapshot()
            .unwrap()
            .notes
            .iter()
            .filter(|n| n.path.starts_with(&format!("{folder}/")))
            .map(|n| (n.id.clone(), n.revision.clone()))
            .collect()
    }

    #[test]
    fn the_tree_lists_empty_folders_and_every_file_type_but_nothing_hidden() {
        let (dir, v) = notebook(&[
            ("Welcome.md", "# Welcome\n"),
            ("Board.canvas", "{}"),
            ("Tasks.base", "views: []\n"),
            ("pics/photo.png", "png"),
            (".config/app.json", "{}"),
            ("Folder/.hidden.md", "x"),
        ]);
        fs::create_dir_all(dir.path().join("Empty/Inner")).unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(dir.path().join("pics"), dir.path().join("Linked")).unwrap();
        let listing = v.list_tree(1000).unwrap();
        let got: Vec<(&str, EntryKind)> = listing
            .entries
            .iter()
            .map(|e| (e.path.as_str(), e.kind))
            .collect();
        assert_eq!(
            got,
            [
                ("Board.canvas", EntryKind::Canvas),
                ("Empty", EntryKind::Folder),
                ("Empty/Inner", EntryKind::Folder),
                ("Folder", EntryKind::Folder),
                ("Tasks.base", EntryKind::Base),
                ("Welcome.md", EntryKind::Note),
                ("pics", EntryKind::Folder),
                ("pics/photo.png", EntryKind::Attachment),
            ]
        );
        assert!(!listing.truncated);
        let photo = &listing.entries[7];
        assert_eq!(photo.bytes, 3);
        assert!(photo.modified > 0);
        let small = v.list_tree(3).unwrap();
        assert_eq!(small.entries.len(), 3);
        assert!(small.truncated);
    }

    #[test]
    fn renaming_a_folder_moves_everything_and_rewrites_links_into_it() {
        let (dir, v) = notebook(&[
            (
                "Projects/Plan.md",
                "# Plan\n\nSee [[Budget]] and ![](chart.png).\n",
            ),
            ("Projects/Budget.md", "# Budget\n"),
            ("Projects/chart.png", "png"),
            ("Projects/Sub/Deep.md", "# Deep\n"),
            (
                "Index.md",
                "[plan](Projects/Plan.md) and [[Projects/Sub/Deep]] and ![c](Projects/chart.png)\n",
            ),
        ]);
        fs::create_dir_all(dir.path().join("Projects/Empty")).unwrap();
        let (plan_id, _) = id(&v, "Projects/Plan.md");
        let report = v
            .move_folder("Projects", "Work", &inside(&v, "Projects"))
            .unwrap();
        assert!(report.failed.is_empty(), "{:?}", report.failed);
        assert_eq!(report.moved_notes, 3);
        assert_eq!(report.moved_files, 1);
        let root = dir.path();
        assert!(!root.join("Projects").exists());
        assert!(root.join("Work/Empty").is_dir());
        assert!(root.join("Work/chart.png").is_file());
        assert_eq!(
            fs::read_to_string(root.join("Index.md")).unwrap(),
            "[plan](Work/Plan.md) and [[Work/Sub/Deep]] and ![c](Work/chart.png)\n"
        );
        assert_eq!(
            fs::read_to_string(root.join("Work/Plan.md")).unwrap(),
            "# Plan\n\nSee [[Budget]] and ![](chart.png).\n"
        );
        // Identity follows the note.
        assert_eq!(id(&v, "Work/Plan.md").0, plan_id);
        assert!(report.links_updated >= 3, "{}", report.links_updated);
        // Moving into another folder, and refusals.
        fs::create_dir(root.join("Archive")).unwrap();
        let moved = v
            .move_folder("Work", "Archive/Work", &inside(&v, "Work"))
            .unwrap();
        assert!(moved.failed.is_empty(), "{:?}", moved.failed);
        assert!(fs::read_to_string(root.join("Index.md"))
            .unwrap()
            .contains("[plan](Archive/Work/Plan.md)"));
        fs::create_dir(root.join("archive2")).unwrap();
        fs::create_dir(root.join("Taken")).unwrap();
        assert!(v
            .move_folder("Archive", "taken", &inside(&v, "Archive"))
            .is_err());
        assert!(v
            .move_folder("Archive", "Archive/Work/Inner", &inside(&v, "Archive"))
            .is_err());
        // A stale list of notes is a conflict and nothing moves.
        assert!(matches!(
            v.move_folder("Archive", "Elsewhere", &[]),
            Err(Error::Conflict { .. })
        ));
        assert!(root.join("Archive/Work/Plan.md").is_file());
        // Only the case changes: renamed in one step.
        let report = v
            .move_folder("Archive", "ARCHIVE", &inside(&v, "Archive"))
            .unwrap();
        assert_eq!(report.moved_notes, 3);
        assert!(report
            .snapshot
            .notes
            .iter()
            .any(|n| n.path == "ARCHIVE/Work/Plan.md"));
    }

    #[test]
    fn renaming_an_attachment_rewrites_embeds_and_never_overwrites() {
        let (dir, v) = notebook(&[
            (
                "Note.md",
                "![[photo.png]] and ![p](attachments/photo.png)\n",
            ),
            ("attachments/photo.png", "png"),
            ("attachments/other.png", "other"),
        ]);
        let stamp = v.file_stamp("attachments/photo.png").unwrap();
        let report = v
            .move_file("attachments/photo.png", "attachments/garden.png", &stamp)
            .unwrap();
        assert_eq!(report.links_updated, 2);
        assert_eq!(
            fs::read_to_string(dir.path().join("Note.md")).unwrap(),
            "![[garden.png]] and ![p](attachments/garden.png)\n"
        );
        let stamp = v.file_stamp("attachments/garden.png").unwrap();
        // Taken names, case-only clashes, notes and stale stamps are refused.
        for to in ["attachments/other.png", "attachments/OTHER.png", "x.md"] {
            assert!(
                v.move_file("attachments/garden.png", to, &stamp).is_err(),
                "{to}"
            );
        }
        let stale = FileStamp { bytes: 99, ..stamp };
        assert!(matches!(
            v.move_file("attachments/garden.png", "g.png", &stale),
            Err(Error::Conflict { .. })
        ));
        assert_eq!(
            fs::read(dir.path().join("attachments/other.png")).unwrap(),
            b"other"
        );
        // A case-only rename of the same file is fine.
        v.move_file("attachments/garden.png", "attachments/Garden.png", &stamp)
            .unwrap();
        assert!(v
            .list_tree(100)
            .unwrap()
            .entries
            .iter()
            .any(|e| e.path == "attachments/Garden.png"));
        // A note moved one folder deeper keeps reaching its picture.
        fs::create_dir_all(dir.path().join("A/B")).unwrap();
        fs::write(
            dir.path().join("A/Pic note.md"),
            "![p](../attachments/other.png)\n",
        )
        .unwrap();
        let (note, rev) = id(&v, "A/Pic note.md");
        v.rename(&note, &rev, "A/B/Pic note.md").unwrap();
        let moved: HashMap<String, String> = [(note, "A/Pic note.md".to_owned())].into();
        let (links, _) = v.relink_moved_notes(&moved).unwrap();
        assert_eq!(links, 1);
        assert_eq!(
            fs::read_to_string(dir.path().join("A/B/Pic note.md")).unwrap(),
            "![p](../../attachments/other.png)\n"
        );
        // Copies take a free name.
        assert_eq!(
            v.copy_file("attachments/other.png").unwrap(),
            "attachments/other 2.png"
        );
    }

    #[test]
    fn trash_and_restore_put_things_back_or_beside_a_taken_name() {
        let (dir, v) = notebook(&[
            ("Plan.md", "# Plan\n"),
            ("Folder/Inside.md", "# Inside\n"),
            ("Folder/pic.png", "png"),
            ("doc.pdf", "pdf"),
        ]);
        let root = dir.path();
        let (plan, plan_rev) = id(&v, "Plan.md");
        let items = vec![
            Doomed::Note {
                id: plan.clone(),
                revision: plan_rev,
            },
            Doomed::Folder {
                path: "Folder".into(),
                notes: inside(&v, "Folder"),
            },
            Doomed::File {
                path: "doc.pdf".into(),
                stamp: v.file_stamp("doc.pdf").unwrap(),
            },
        ];
        let report = v.delete_items(&items, Deletion::Notebook).unwrap();
        assert!(report.failed.is_empty(), "{:?}", report.failed);
        assert_eq!(report.done.len(), 3);
        assert!(report.snapshot.notes.is_empty());
        assert!(!root.join("Folder").exists() && !root.join("doc.pdf").exists());
        let (trash, more) = v.trash_listing().unwrap();
        assert!(!more);
        let mut paths: Vec<_> = trash.iter().map(|t| (t.path.as_str(), t.folder)).collect();
        paths.sort();
        assert_eq!(
            paths,
            [("Folder", true), ("Plan.md", false), ("doc.pdf", false)]
        );
        // The note's name is taken meanwhile: it comes back beside it, with
        // its identity.
        fs::write(root.join("Plan.md"), "# Another plan\n").unwrap();
        let key = &trash.iter().find(|t| t.path == "Plan.md").unwrap().key;
        let (at, snapshot) = v.restore_trash(key).unwrap();
        assert_eq!(at, "Plan 2.md");
        assert_eq!(
            snapshot
                .notes
                .iter()
                .find(|n| n.path == "Plan 2.md")
                .unwrap()
                .id,
            plan
        );
        let key = &trash.iter().find(|t| t.path == "Folder").unwrap().key;
        let (at, snapshot) = v.restore_trash(key).unwrap();
        assert_eq!(at, "Folder");
        assert!(snapshot.notes.iter().any(|n| n.path == "Folder/Inside.md"));
        assert!(root.join("Folder/pic.png").is_file());
        assert_eq!(v.trash_listing().unwrap().0.len(), 1);
        assert!(v.restore_trash("../x").is_err());
        // Emptying removes the rest for good.
        assert_eq!(v.empty_trash().unwrap(), 1);
        assert!(v.trash_listing().unwrap().0.is_empty());
        // A stale note is refused; a permanent delete removes; the system
        // trash is whatever the caller passes.
        let (id2, _) = id(&v, "Plan 2.md");
        let stale = [Doomed::Note {
            id: id2.clone(),
            revision: "old".into(),
        }];
        assert_eq!(
            v.delete_items(&stale, Deletion::Permanent)
                .unwrap()
                .failed
                .len(),
            1
        );
        let rev = id(&v, "Plan 2.md").1;
        let gone = [Doomed::Note {
            id: id2,
            revision: rev,
        }];
        let report = v.delete_items(&gone, Deletion::Permanent).unwrap();
        assert!(report.failed.is_empty());
        assert!(!root.join("Plan 2.md").exists());
        let sink = tempfile::tempdir().unwrap();
        let sink_path = sink.path().to_path_buf();
        let system = move |p: &Path| fs::rename(p, sink_path.join(p.file_name().unwrap()));
        let pic = [Doomed::File {
            path: "Folder/pic.png".into(),
            stamp: v.file_stamp("Folder/pic.png").unwrap(),
        }];
        let report = v.delete_items(&pic, Deletion::System(&system)).unwrap();
        assert!(report.failed.is_empty(), "{:?}", report.failed);
        assert!(sink.path().join("pic.png").is_file());
    }
}
