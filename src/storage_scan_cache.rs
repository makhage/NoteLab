//! MCP speed slice: a notebook scan kept between refreshes, for a
//! long-running reader such as note-lab-mcp.
//!
//! Each refresh, under the vault lock:
//! - lists each folder again only when its own stamp changed (an entry was
//!   added, removed or renamed) or is too recent to trust;
//! - stats every note: size, modification and change times, inode, device;
//! - re-reads and re-hashes a note only when it is new, its stamp changed, or
//!   its stamp is *unsettled*: its newest time is within [`MARGIN_NS`] of the
//!   check that last read it, so a later edit in the same timestamp tick could
//!   leave the stamp as it was. The change time cannot be set by programs, so
//!   restoring a modification time does not hide an edit;
//! - checks the identity ledger the same way (bytes compared when unsettled).
//!
//! Nothing changed: the previous snapshot is returned as is. Otherwise the
//! ledger is applied exactly as a full scan applies it and a new snapshot is
//! built, reusing parsed notes whose id, path and revision are unchanged. Any
//! error drops the whole cache, so the next refresh starts from scratch.
//!
//! Limits: timestamps must come from this machine's clock, at most 2 s
//! coarse, and the clock must not step back more than [`MARGIN_NS`].
//! Elsewhere than Unix no stamp is trusted, so every note is read each time.
use super::*;
use crate::parallel::{map as in_parallel, map_owned};
use std::{
    collections::HashMap,
    ffi::OsString,
    sync::Arc,
    time::{SystemTime, UNIX_EPOCH},
};

/// How long before a check a stamp's newest time must be for the stamp to be
/// trusted afterwards. Covers 1 s (HFS+) and 2 s (FAT) timestamps; APFS
/// keeps nanoseconds.
pub(super) const MARGIN_NS: i128 = 2_000_000_000;

/// What one `lstat` says about a file or folder.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Stamp {
    pub(super) len: u64,
    /// Nanoseconds since the Unix epoch.
    pub(super) modified: i128,
    pub(super) changed: i128,
    pub(super) inode: u64,
    pub(super) device: u64,
}
impl Stamp {
    fn of(metadata: &fs::Metadata) -> Self {
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            let ns = |s: i64, n: i64| i128::from(s) * 1_000_000_000 + i128::from(n);
            Self {
                len: metadata.len(),
                modified: ns(metadata.mtime(), metadata.mtime_nsec()),
                changed: ns(metadata.ctime(), metadata.ctime_nsec()),
                inode: metadata.ino(),
                device: metadata.dev(),
            }
        }
        #[cfg(not(unix))]
        {
            // No change time or inode: never settled, so always re-read.
            Self {
                len: metadata.len(),
                modified: i128::MAX,
                changed: i128::MAX,
                inode: 0,
                device: 0,
            }
        }
    }
    /// Whether content read after `verified` (ns since the epoch) still
    /// matches the file while its stamp stays this one: any later change
    /// would set a change time after `verified`, and so a different stamp.
    pub(super) fn settled(&self, verified: i128) -> bool {
        self.modified.max(self.changed) < verified.saturating_sub(MARGIN_NS)
    }
}

fn now_ns() -> i128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| i128::try_from(d.as_nanos()).unwrap_or(0))
}

/// A folder entry, classified exactly as `Vault::scan` classifies it.
enum Entry {
    /// Path relative to the root.
    Folder(PathBuf),
    /// A note's relative path, or `None` when it is not UTF-8.
    Note(Option<String>),
    /// Another file's relative path, or `None` when it is not UTF-8.
    Other(Option<String>),
}
struct Listing {
    stamp: Stamp,
    verified: i128,
    entries: Vec<Entry>,
}
/// A note as last read.
struct Known {
    path: String,
    /// `None` until first read.
    stamp: Option<Stamp>,
    verified: i128,
    revision: String,
    bytes: usize,
}
struct LedgerState {
    /// `None`: no ledger file.
    stamp: Option<Stamp>,
    verified: i128,
    bytes: Option<Vec<u8>>,
    ledger: Ledger,
}

/// The scan state a long-running reader keeps between refreshes. Start with
/// `ScanCache::default()` and pass it to [`Vault::refresh_cached`].
#[derive(Default)]
pub struct ScanCache {
    folders: HashMap<PathBuf, Listing>,
    /// Sorted by path; the same notes and revisions as `snapshot`.
    notes: Vec<Known>,
    ledger: Option<LedgerState>,
    snapshot: Option<Arc<Snapshot>>,
    last: RefreshStats,
}
/// What the last refresh did (for measurements and tests).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RefreshStats {
    pub notes: usize,
    pub folders_listed: usize,
    /// Notes read and hashed (new, changed or unsettled).
    pub notes_read: usize,
    /// A new snapshot was built.
    pub rebuilt: bool,
    /// Notes parsed again (others were reused from the previous snapshot).
    pub notes_parsed: usize,
}
impl ScanCache {
    pub fn last_refresh(&self) -> RefreshStats {
        self.last
    }
    /// The snapshot of the last successful refresh.
    pub fn snapshot(&self) -> Option<Arc<Snapshot>> {
        self.snapshot.clone()
    }
    /// Start an empty cache from a snapshot the reader already holds. The
    /// first refresh still reads and hashes every note, but when every note,
    /// id and other file matches it returns `snapshot` itself instead of
    /// building a copy; anything different is rebuilt as usual.
    pub fn seed(&mut self, snapshot: Arc<Snapshot>) {
        if self.snapshot.is_none() && self.notes.is_empty() {
            self.snapshot = Some(snapshot);
        }
    }
    /// Keep `snapshot` in place of the cached one when both hold the same
    /// notes and files ([`Snapshot::same_scan`]), so a reader that already
    /// holds an equal snapshot does not keep a second copy. Later refreshes
    /// return `snapshot` itself while nothing changes.
    pub fn adopt(&mut self, snapshot: &Arc<Snapshot>) -> bool {
        match &self.snapshot {
            Some(own) if Arc::ptr_eq(own, snapshot) => true,
            Some(own) if own.same_scan(snapshot) => {
                self.snapshot = Some(snapshot.clone());
                true
            }
            _ => false,
        }
    }
}

impl Vault {
    /// The current snapshot, re-reading only notes whose stamps changed or
    /// are unsettled; the cached snapshot itself when nothing changed. The
    /// result equals `snapshot()` on the same files. An error resets `cache`.
    pub fn refresh_cached(&self, cache: &mut ScanCache) -> Result<Arc<Snapshot>> {
        let _lock = self.lock()?;
        self.refresh_cached_locked(cache)
    }

    /// `save` for a long-running reader: the same compare-and-replace step
    /// under the vault lock (revision check, history copy, staged write, and
    /// a re-read that catches outside edits), with cached refreshes in place
    /// of the two full scans. Returns the note as saved.
    pub fn save_cached(
        &self,
        cache: &mut ScanCache,
        note_id: &str,
        expected_revision: &str,
        text: &str,
    ) -> Result<Note> {
        if text.len() > MAX_NOTE_BYTES {
            return Err(Error::Invalid("Note exceeds 2 MiB".into()));
        }
        let _lock = self.lock()?;
        let snapshot = self.refresh_cached_locked(cache)?;
        if !self.write_locked(&snapshot, note_id, expected_revision, text)? {
            return Ok(snapshot.note(note_id)?.clone());
        }
        Ok(self.refresh_cached_locked(cache)?.note(note_id)?.clone())
    }

    /// A refresh under the lock; any error resets `cache`.
    fn refresh_cached_locked(&self, cache: &mut ScanCache) -> Result<Arc<Snapshot>> {
        let result = self.refresh_unreset(cache);
        if result.is_err() {
            *cache = ScanCache::default();
        }
        result
    }

    fn refresh_unreset(&self, cache: &mut ScanCache) -> Result<Arc<Snapshot>> {
        self.check_root()?;
        let now = now_ns();
        let mut stats = RefreshStats::default();

        // Folders first: each is listed again only if its own stamp moved.
        let mut folders = HashMap::with_capacity(cache.folders.len());
        self.check_folder(
            Path::new(""),
            &mut cache.folders,
            &mut folders,
            now,
            &mut stats,
        )?;
        let previous = cache.snapshot.take();
        // With every listing reused, the notes and other files are the ones
        // the previous snapshot was built from; otherwise collect them as
        // `scan` visits them.
        let (mut known, others) = match &previous {
            Some(_) if stats.folders_listed == 0 => (std::mem::take(&mut cache.notes), None),
            _ => {
                let mut paths = Vec::with_capacity(cache.notes.len());
                let mut others = Vec::new();
                collect(&folders, Path::new(""), &mut paths, &mut others)?;
                if paths.len() > self.note_limit {
                    return Err(self.too_many_notes());
                }
                paths.sort();
                others.sort();
                let mut old: HashMap<String, Known> = std::mem::take(&mut cache.notes)
                    .into_iter()
                    .map(|k| (k.path.clone(), k))
                    .collect();
                let known = paths
                    .into_iter()
                    .map(|path| {
                        old.remove(&path).unwrap_or(Known {
                            path,
                            stamp: None,
                            verified: i128::MIN,
                            revision: String::new(),
                            bytes: 0,
                        })
                    })
                    .collect::<Vec<_>>();
                (known, Some(others))
            }
        };
        stats.notes = known.len();

        // Stat every note; read the new, changed and unsettled ones.
        let root = self.root.to_str();
        let stamps = crate::parallel::map_with(&known, String::new, |buf, k| {
            let metadata = match root {
                Some(root) => {
                    buf.clear();
                    buf.push_str(root);
                    buf.push('/');
                    buf.push_str(&k.path);
                    fs::symlink_metadata(&*buf)
                }
                None => fs::symlink_metadata(self.root.join(&k.path)),
            }?;
            if !metadata.is_file() {
                return Err(std::io::Error::other(format!(
                    "{} changed while the notebook was read; try again",
                    k.path
                )));
            }
            Ok(Stamp::of(&metadata))
        });
        let mut to_read = Vec::new();
        for (i, (k, stamp)) in known.iter_mut().zip(stamps).enumerate() {
            let stamp = stamp?;
            if k.stamp != Some(stamp) || !stamp.settled(k.verified) {
                k.stamp = Some(stamp);
                k.verified = now;
                to_read.push(i);
            }
        }
        let read = in_parallel(&to_read, |&i| -> Result<(String, String)> {
            let text = read_note(&self.safe_path(&known[i].path)?)?;
            let revision = revision(&text);
            Ok((text, revision))
        });
        stats.notes_read = to_read.len();
        let mut revisions_changed = false;
        let mut texts: HashMap<usize, String> = HashMap::with_capacity(to_read.len());
        for (&i, result) in to_read.iter().zip(read) {
            let (text, revision) = result?;
            let k = &mut known[i];
            k.bytes = text.len();
            if k.revision != revision {
                k.revision = revision;
                revisions_changed = true;
            }
            texts.insert(i, text);
        }
        let total = known
            .iter()
            .try_fold(0usize, |sum, k| sum.checked_add(k.bytes));
        if total.is_none_or(|t| t > MAX_VAULT_BYTES) {
            return Err(too_many_bytes());
        }
        // The identity ledger, checked the same way.
        let ledger_path = self.safe_path(".note-lab/identities.json")?;
        let ledger_stamp = match fs::symlink_metadata(&ledger_path) {
            Ok(m) => Some(Stamp::of(&m)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(e) => return Err(e.into()),
        };
        let mut ledger_changed = false;
        let ledger_state = match cache.ledger.take() {
            Some(state)
                if state.stamp == ledger_stamp
                    && ledger_stamp.is_none_or(|s| s.settled(state.verified)) =>
            {
                state
            }
            cached => {
                let bytes = match ledger_stamp {
                    None => None,
                    Some(_) => match fs::read(&ledger_path) {
                        Ok(bytes) => Some(bytes),
                        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
                        Err(e) => return Err(e.into()),
                    },
                };
                let ledger = match cached {
                    Some(state) if state.bytes == bytes => state.ledger,
                    _ => {
                        ledger_changed = true;
                        parse_ledger(bytes.as_deref())?
                    }
                };
                LedgerState {
                    stamp: ledger_stamp,
                    verified: now,
                    bytes,
                    ledger,
                }
            }
        };

        // Unchanged: the same notes, revisions, other files and ledger.
        let unchanged = !ledger_changed
            && previous.as_deref().is_some_and(|s| match &others {
                None => !revisions_changed,
                Some(others) => {
                    s.files() == others.as_slice()
                        && s.notes.len() == known.len()
                        && s.notes
                            .iter()
                            .zip(&known)
                            .all(|(n, k)| n.path == k.path && n.revision == k.revision)
                }
            });
        let (snapshot, ledger_state) = match previous {
            Some(s) if unchanged => (s, ledger_state),
            previous => {
                let others = match others {
                    Some(others) => others,
                    None => previous
                        .as_deref()
                        .map_or_else(Vec::new, |s| s.files().to_vec()),
                };
                let found: Vec<(String, String)> = known
                    .iter()
                    .map(|k| (k.path.clone(), k.revision.clone()))
                    .collect();
                let (ledger, ids) = assign_identities(&ledger_state.ledger, &found);
                let mut ledger_state = ledger_state;
                self.check_root()?;
                if ledger != ledger_state.ledger {
                    let bytes = serde_json::to_vec_pretty(&ledger)?;
                    atomic_write(&ledger_path, &bytes, false)?;
                    ledger_state = LedgerState {
                        stamp: Some(Stamp::of(&fs::symlink_metadata(&ledger_path)?)),
                        verified: now,
                        bytes: Some(bytes),
                        ledger,
                    };
                }
                let same = previous.as_deref().is_some_and(|s| {
                    s.notes.len() == known.len()
                        && s.files() == others.as_slice()
                        && s.notes.iter().zip(&known).zip(&ids).all(|((n, k), id)| {
                            n.path == k.path && n.revision == k.revision && n.id == *id
                        })
                });
                match previous {
                    Some(s) if same => (s, ledger_state),
                    previous => {
                        stats.rebuilt = true;
                        let built =
                            self.build_snapshot(previous, &known, &ids, texts, others, &mut stats)?;
                        (Arc::new(built), ledger_state)
                    }
                }
            }
        };
        cache.ledger = Some(ledger_state);
        cache.notes = known;
        cache.folders = folders;
        cache.snapshot = Some(snapshot.clone());
        cache.last = stats;
        Ok(snapshot)
    }

    /// A snapshot of `known` (sorted by path) with `ids`, reusing every note
    /// of `previous` whose id, path and revision are unchanged.
    /// The previous snapshot's notes are moved when nothing else holds it,
    /// cloned otherwise.
    fn build_snapshot(
        &self,
        previous: Option<Arc<Snapshot>>,
        known: &[Known],
        ids: &[String],
        mut texts: HashMap<usize, String>,
        others: Vec<String>,
        stats: &mut RefreshStats,
    ) -> Result<Snapshot> {
        let old: Vec<Note> = match previous.map(Arc::try_unwrap) {
            Some(Ok(snapshot)) => snapshot.notes,
            Some(Err(shared)) => shared.notes.clone(),
            None => Vec::new(),
        };
        // Both lists are sorted by path: walk them together.
        let mut old = old.into_iter().peekable();
        let mut notes: Vec<Option<Note>> = Vec::with_capacity(known.len());
        let mut pending: Vec<(usize, crate::graph::Text)> = Vec::new();
        for (i, (k, id)) in known.iter().zip(ids).enumerate() {
            while old.next_if(|n| n.path < k.path).is_some() {}
            let prior = old
                .next_if(|n| n.path == k.path)
                .filter(|n| n.revision == k.revision);
            let prior = match prior {
                Some(n) if n.id == *id => {
                    notes.push(Some(n));
                    continue;
                }
                prior => prior,
            };
            let text = match texts
                .remove(&i)
                .map(crate::graph::Text::from)
                .or_else(|| prior.map(|n| n.text))
            {
                Some(text) => text,
                None => {
                    // Defensive: the cache always holds these texts.
                    let text = read_note(&self.safe_path(&k.path)?)?;
                    if revision(&text) != k.revision {
                        return Err(Error::Invalid(
                            "The notebook changed while it was read; try again".into(),
                        ));
                    }
                    text.into()
                }
            };
            notes.push(None);
            pending.push((i, text));
        }
        stats.notes_parsed = pending.len();
        // Each text moves into its note; nothing is copied for the parse.
        let parsed = map_owned(pending, |(i, text)| {
            (
                i,
                Note::from_text(ids[i].clone(), known[i].path.clone(), text),
            )
        });
        for (i, note) in parsed {
            notes[i] = Some(note);
        }
        Ok(Snapshot::with_files(
            notes.into_iter().map(|n| n.expect("every note")).collect(),
            others,
        ))
    }

    /// Check the folder at `rel` and, recursively, its subfolders: reuse a
    /// listing from `old` while the folder's stamp holds, else list it again.
    fn check_folder(
        &self,
        rel: &Path,
        old: &mut HashMap<PathBuf, Listing>,
        new: &mut HashMap<PathBuf, Listing>,
        now: i128,
        stats: &mut RefreshStats,
    ) -> Result<()> {
        let path = if rel.as_os_str().is_empty() {
            self.root.clone()
        } else {
            self.root.join(rel)
        };
        let metadata = fs::symlink_metadata(&path)?;
        if !metadata.is_dir() || metadata.file_type().is_symlink() {
            return Err(Error::Invalid(format!(
                "{} changed while the notebook was read; try again",
                rel.display()
            )));
        }
        let stamp = Stamp::of(&metadata);
        let listing = match old.remove(rel) {
            Some(listing) if listing.stamp == stamp && stamp.settled(listing.verified) => listing,
            _ => {
                stats.folders_listed += 1;
                Listing {
                    stamp,
                    verified: now,
                    entries: self.list_folder(&path)?,
                }
            }
        };
        for entry in &listing.entries {
            if let Entry::Folder(sub) = entry {
                self.check_folder(sub, old, new, now, stats)?;
            }
        }
        new.insert(rel.to_path_buf(), listing);
        Ok(())
    }

    /// One folder's entries as `scan` classifies them: hidden names and
    /// symbolic links skipped, `.md` files are notes.
    fn list_folder(&self, directory: &Path) -> Result<Vec<Entry>> {
        let mut entries = Vec::new();
        for entry in fs::read_dir(directory)? {
            let entry = entry?;
            let kind = entry.file_type()?;
            let name: OsString = entry.file_name();
            if name.to_string_lossy().starts_with('.') || kind.is_symlink() {
                continue;
            }
            let path = entry.path();
            let rel = path
                .strip_prefix(&self.root)
                .map_err(|_| Error::Invalid("Path escaped vault".into()))?;
            let markdown = path
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("md"));
            if kind.is_dir() {
                entries.push(Entry::Folder(rel.to_path_buf()));
            } else if kind.is_file() && !markdown {
                entries.push(Entry::Other(
                    rel.to_str()
                        .map(|r| r.replace(std::path::MAIN_SEPARATOR, "/")),
                ));
            } else if kind.is_file() {
                entries.push(Entry::Note(rel.to_str().map(str::to_owned)));
            }
        }
        Ok(entries)
    }
}

/// `scan`'s traversal over checked listings: note paths and other files
/// (capped as `scan` caps them) in visit order.
fn collect(
    folders: &HashMap<PathBuf, Listing>,
    rel: &Path,
    notes: &mut Vec<String>,
    others: &mut Vec<String>,
) -> Result<()> {
    let listing = folders
        .get(rel)
        .ok_or_else(|| Error::Invalid("A folder changed while the notebook was read".into()))?;
    for entry in &listing.entries {
        match entry {
            Entry::Folder(sub) => collect(folders, sub, notes, others)?,
            Entry::Note(Some(rel)) => notes.push(rel.clone()),
            Entry::Note(None) => return Err(Error::Invalid("Note paths must be UTF-8".into())),
            Entry::Other(Some(rel)) => {
                if others.len() < crate::graph::files::MAX_FILES {
                    others.push(rel.clone());
                }
            }
            Entry::Other(None) => {}
        }
    }
    Ok(())
}

#[cfg(test)]
#[path = "storage_scan_cache_tests.rs"]
mod tests;
