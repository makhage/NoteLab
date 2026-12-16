//! Session restore (session slice): what a notebook window showed, kept in
//! the notebook's `.note-lab/session.json`, and the app's own short list of
//! notebooks, kept in `~/Library/Application Support/Note Lab/state.json`.
//!
//! Both files follow the settings format's rules (`settings.rs`):
//!
//! - every part keeps the fields it does not know (`extra`) and writes them
//!   back unchanged, so a newer build's additions survive an older build;
//! - choices are words (`"note"`, `"row"`), so an unknown word from a newer
//!   build is skipped, not an error;
//! - `version` is the newest format that wrote the file and `compatible` the
//!   oldest that may change it: a file whose `compatible` is newer than this
//!   build is left alone (never restored from, never replaced);
//! - sizes are bounded, and files are replaced atomically.
use crate::{Error, Result};
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, File},
    io::{Read, Write},
    path::{Path, PathBuf},
};

pub use crate::settings::Extra;

/// The format this build reads and writes.
pub const FORMAT: u32 = 1;
/// Notebooks the app remembers, newest first.
pub const MAX_RECENT: usize = 10;
/// Notes the new-tab page lists, newest first.
pub const MAX_RECENT_NOTES: usize = 20;
/// Panes in one window, tabs in one pane.
pub const MAX_PANES: usize = 4;
pub const MAX_TABS: usize = 50;
/// Largest session and app files read or written.
pub const MAX_SESSION_BYTES: u64 = 256 * 1024;
pub const MAX_STATE_BYTES: u64 = 64 * 1024;
/// Longest kept text (a path, a query), in characters.
const MAX_TEXT: usize = 1024;
/// Unknown fields kept per part, at most.
const MAX_EXTRA: usize = 100;
/// Deepest pane layout kept.
const MAX_DEPTH: usize = 6;

fn is_false(b: &bool) -> bool {
    !*b
}
fn is_zero(f: &f32) -> bool {
    *f == 0.0
}
fn short(s: &str) -> bool {
    s.chars().count() <= MAX_TEXT && !s.contains('\0')
}
fn extra_ok(extra: &Extra) -> bool {
    extra.len() <= MAX_EXTRA && extra.keys().all(|k| short(k))
}

/// One tab: what it shows. `kind` is `note`, `graph`, `canvas`, `table`,
/// `search`, `trail`, `outline`, `connections` or `empty`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SavedTab {
    pub kind: String,
    /// A note's stable id (a note tab, or the note a graph or outline follows).
    #[serde(skip_serializing_if = "String::is_empty")]
    pub note: String,
    /// A canvas or base file, notebook-relative.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub path: String,
    /// A note tab's view: `write`, `read` or `source`.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub mode: String,
    /// A graph tab shows the local graph.
    #[serde(skip_serializing_if = "is_false")]
    pub local: bool,
    /// A search tab's query.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub query: String,
    #[serde(skip_serializing_if = "is_false")]
    pub pinned: bool,
    /// Vertical scroll position, in points.
    #[serde(skip_serializing_if = "is_zero")]
    pub scroll: f32,
    #[serde(flatten)]
    pub extra: Extra,
}

/// One pane: a group of tabs.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SavedPane {
    pub tabs: Vec<SavedTab>,
    pub active: usize,
    /// Follows the note in the active pane.
    #[serde(skip_serializing_if = "is_false")]
    pub linked: bool,
    #[serde(flatten)]
    pub extra: Extra,
}

/// The pane layout: a leaf names a pane (an index into `panes`); a split
/// (`row`: side by side, `column`: one above the other) has two children,
/// the first taking `ratio` of the space.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SavedLayout {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pane: Option<usize>,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub axis: String,
    #[serde(skip_serializing_if = "is_zero")]
    pub ratio: f32,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub children: Vec<SavedLayout>,
}
impl SavedLayout {
    fn depth(&self) -> usize {
        1 + self.children.iter().map(Self::depth).max().unwrap_or(0)
    }
    fn valid(&self) -> bool {
        self.ratio.is_finite()
            && self.children.len() <= 2
            && short(&self.axis)
            && self.children.iter().all(Self::valid)
    }
}

/// The sidebars.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SavedSidebar {
    /// The notes sidebar (left) and the Connections rail (right) show.
    pub left: bool,
    pub right: bool,
    /// What the left sidebar lists: `notes`, `tags` or `bookmarks`.
    pub view: String,
    #[serde(flatten)]
    pub extra: Extra,
}
impl Default for SavedSidebar {
    fn default() -> Self {
        Self {
            left: true,
            right: true,
            view: "notes".into(),
            extra: Extra::new(),
        }
    }
}

/// A notebook window's session.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Session {
    pub version: u32,
    pub compatible: u32,
    pub panes: Vec<SavedPane>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub layout: Option<SavedLayout>,
    /// The pane with the keyboard (an index into `panes`).
    pub focused: usize,
    pub sidebar: SavedSidebar,
    /// The view in use: `write`, `read` or `graph`.
    pub mode: String,
    /// Notes opened lately, newest first (for the new-tab page).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub recent: Vec<String>,
    #[serde(flatten)]
    pub extra: Extra,
}
impl Default for Session {
    fn default() -> Self {
        Self {
            version: FORMAT,
            compatible: 1,
            panes: Vec::new(),
            layout: None,
            focused: 0,
            sidebar: SavedSidebar::default(),
            mode: "read".into(),
            recent: Vec::new(),
            extra: Extra::new(),
        }
    }
}
impl Session {
    /// Structural bounds only; what a field means is decided where it is used.
    pub fn validate(&self) -> Result<()> {
        let tab_ok = |t: &SavedTab| {
            [&t.kind, &t.note, &t.path, &t.mode, &t.query]
                .into_iter()
                .all(|s| short(s))
                && t.scroll.is_finite()
                && extra_ok(&t.extra)
        };
        let valid = self.panes.len() <= MAX_PANES
            && self.panes.iter().all(|p| {
                p.tabs.len() <= MAX_TABS && p.tabs.iter().all(tab_ok) && extra_ok(&p.extra)
            })
            && self
                .layout
                .as_ref()
                .is_none_or(|l| l.valid() && l.depth() <= MAX_DEPTH)
            && short(&self.mode)
            && short(&self.sidebar.view)
            && extra_ok(&self.sidebar.extra)
            && self.recent.len() <= MAX_RECENT_NOTES
            && self.recent.iter().all(|r| short(r))
            && extra_ok(&self.extra);
        if !valid {
            return Err(Error::Invalid(
                "The session holds values outside the supported bounds".into(),
            ));
        }
        Ok(())
    }
    /// Whether this build may replace a file holding this session.
    pub fn writable(&self) -> Result<()> {
        if self.compatible > FORMAT {
            return Err(Error::Invalid(format!(
                "This session was written by a newer Note Lab (format {}) that this version cannot safely change",
                self.version.max(self.compatible)
            )));
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Default)]
pub struct SavedSession {
    pub session: Session,
    /// None means the file was absent.
    pub revision: Option<String>,
}

/// A notebook the app opened.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct RecentNotebook {
    pub path: String,
    /// When it was last opened, in seconds since 1970.
    pub opened: u64,
    #[serde(flatten)]
    pub extra: Extra,
}

/// The app's own state, beside no notebook.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AppState {
    pub version: u32,
    pub compatible: u32,
    /// The notebook to reopen at launch ("" for none).
    pub last: String,
    /// Notebooks opened lately, newest first, at most `MAX_RECENT`.
    pub recent: Vec<RecentNotebook>,
    /// Keep the main window above other apps' windows.
    #[serde(skip_serializing_if = "is_false")]
    pub always_on_top: bool,
    /// Shell slice: notebooks whose `notelab://` links may create notes
    /// without asking, even when Note Lab was in the background.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub uri_trusted: Vec<String>,
    /// Shell slice: link schemes (other than http and https) that callback
    /// links of `notelab://` actions may open, as the user allowed.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub callback_schemes: Vec<String>,
    /// Appshell slice: the window shows the desktop through frosted glass
    /// (macOS; the window opens transparent at the next launch).
    #[serde(skip_serializing_if = "is_false")]
    pub translucent_window: bool,
    /// Appshell slice: how much the glass shows through the desk areas,
    /// 0 (subtle) to 1 (strongest readable).
    #[serde(skip_serializing_if = "is_default_glass")]
    pub glass_strength: f32,
    #[serde(flatten)]
    pub extra: Extra,
}
/// Appshell slice: "Glass strength" when none was chosen.
pub const DEFAULT_GLASS: f32 = 0.5;

/// A stored glass strength made usable: finite, 0 (subtle) to 1
/// (strongest), else the default. The one rule for reading and drawing it.
pub fn clean_glass_strength(strength: f32) -> f32 {
    if strength.is_finite() {
        strength.clamp(0.0, 1.0)
    } else {
        DEFAULT_GLASS
    }
}
fn is_default_glass(f: &f32) -> bool {
    *f == DEFAULT_GLASS
}
impl Default for AppState {
    fn default() -> Self {
        Self {
            version: FORMAT,
            compatible: 1,
            last: String::new(),
            recent: Vec::new(),
            always_on_top: false,
            uri_trusted: Vec::new(),
            callback_schemes: Vec::new(),
            translucent_window: false,
            glass_strength: DEFAULT_GLASS,
            extra: Extra::new(),
        }
    }
}

/// Shell slice: trusted notebooks and allowed callback schemes, at most.
pub const MAX_TRUSTED: usize = 32;

/// Shell slice: links into `path` may create notes without asking.
pub fn trust_notebook(state: &mut AppState, path: &str) {
    if !path.is_empty() && short(path) && !state.uri_trusted.iter().any(|p| p == path) {
        state.uri_trusted.push(path.to_owned());
        let extra = state.uri_trusted.len().saturating_sub(MAX_TRUSTED);
        state.uri_trusted.drain(..extra);
    }
}
pub fn trusts(state: &AppState, path: &str) -> bool {
    state.uri_trusted.iter().any(|p| p == path)
}
/// A trusted notebook that moved stays trusted at its new place.
pub fn follow_trusted(state: &mut AppState, from: &str, to: &str) {
    for p in &mut state.uri_trusted {
        if p == from {
            *p = to.to_owned();
        }
    }
    let mut seen = std::collections::HashSet::new();
    state.uri_trusted.retain(|p| seen.insert(p.clone()));
}
/// Shell slice: callback links may open this scheme from now on.
pub fn allow_scheme(state: &mut AppState, scheme: &str) {
    let scheme = scheme.to_ascii_lowercase();
    if !scheme.is_empty() && scheme.len() <= 32 && !state.callback_schemes.contains(&scheme) {
        state.callback_schemes.push(scheme);
        let extra = state.callback_schemes.len().saturating_sub(MAX_TRUSTED);
        state.callback_schemes.drain(..extra);
    }
}
pub fn allows_scheme(state: &AppState, scheme: &str) -> bool {
    state
        .callback_schemes
        .iter()
        .any(|s| s.eq_ignore_ascii_case(scheme))
}

/// The app's state file name, inside `app_dir()`.
pub const STATE_FILE: &str = "state.json";

/// Where the app keeps its own state: `~/Library/Application Support/Note
/// Lab` on macOS, `$XDG_CONFIG_HOME/note-lab` (or `~/.config/note-lab`)
/// elsewhere. `None` without a home folder.
pub fn app_dir() -> Option<PathBuf> {
    let home = std::env::var_os("HOME").filter(|h| !h.is_empty())?;
    if cfg!(target_os = "macos") {
        return Some(
            PathBuf::from(home)
                .join("Library")
                .join("Application Support")
                .join("Note Lab"),
        );
    }
    let config = std::env::var_os("XDG_CONFIG_HOME")
        .filter(|c| !c.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(home).join(".config"));
    Some(config.join("note-lab"))
}

impl AppState {
    pub fn validate(&self) -> Result<()> {
        let valid = short(&self.last)
            && self.recent.len() <= MAX_RECENT
            && self
                .recent
                .iter()
                .all(|r| !r.path.is_empty() && short(&r.path) && extra_ok(&r.extra))
            // Shell slice.
            && self.uri_trusted.len() <= MAX_TRUSTED
            && self.uri_trusted.iter().all(|p| short(p))
            && self.callback_schemes.len() <= MAX_TRUSTED
            && self.callback_schemes.iter().all(|p| p.len() <= 32)
            // Appshell slice.
            && (0.0..=1.0).contains(&self.glass_strength)
            && extra_ok(&self.extra);
        if !valid {
            return Err(Error::Invalid(
                "The app's notebook list holds values outside the supported bounds".into(),
            ));
        }
        Ok(())
    }
    pub fn writable(&self) -> Result<()> {
        if self.compatible > FORMAT {
            return Err(Error::Invalid(format!(
                "The app's notebook list was written by a newer Note Lab (format {})",
                self.version.max(self.compatible)
            )));
        }
        Ok(())
    }
    /// `path` was opened now: it leads the list, which stays bounded.
    pub fn remember(&mut self, path: &str, now: u64) {
        if path.is_empty() || !short(path) {
            return;
        }
        let kept = self
            .recent
            .iter()
            .position(|r| r.path == path)
            .map(|i| self.recent.remove(i));
        let mut entry = kept.unwrap_or_default();
        entry.path = path.to_owned();
        entry.opened = now;
        self.recent.insert(0, entry);
        self.recent.truncate(MAX_RECENT);
        self.last = path.to_owned();
    }
    /// Take `path` off the list (and off launch). Returns whether it was there.
    pub fn forget(&mut self, path: &str) -> bool {
        let before = self.recent.len();
        self.recent.retain(|r| r.path != path);
        if self.last == path {
            self.last.clear();
        }
        self.recent.len() != before
    }

    /// Read the state in `dir`; a missing file is the default state.
    pub fn read(dir: &Path) -> Result<Self> {
        let path = dir.join(STATE_FILE);
        let text = match read_bounded(&path, MAX_STATE_BYTES)? {
            Some(text) => text,
            None => return Ok(Self::default()),
        };
        let mut state: Self = serde_json::from_str(&text)?;
        // A newer build may keep more notebooks: this build shows its first few.
        state.recent.truncate(MAX_RECENT);
        state.uri_trusted.truncate(MAX_TRUSTED);
        state.callback_schemes.truncate(MAX_TRUSTED);
        // Appshell slice: an unusable strength (a hand edit) is made usable.
        state.glass_strength = clean_glass_strength(state.glass_strength);
        state.validate()?;
        Ok(state)
    }
    /// Replace the state in `dir` atomically (making the folder if needed).
    pub fn write(&self, dir: &Path) -> Result<()> {
        self.validate()?;
        self.writable()?;
        let mut stored = self.clone();
        stored.version = stored.version.max(FORMAT);
        let text = serde_json::to_string_pretty(&stored)? + "\n";
        if text.len() as u64 > MAX_STATE_BYTES {
            return Err(Error::Invalid(
                "The notebook list would be too large".into(),
            ));
        }
        fs::create_dir_all(dir)?;
        write_atomic(&dir.join(STATE_FILE), text.as_bytes())
    }
    /// Read, change and write back, so another window's changes are kept.
    pub fn update(dir: &Path, change: impl FnOnce(&mut Self)) -> Result<Self> {
        let mut state = Self::read(dir)?;
        state.writable()?;
        change(&mut state);
        state.write(dir)?;
        Ok(state)
    }
}

/// A regular file's text, at most `max` bytes; `None` when it is absent.
/// Symbolic links and other kinds of file are refused.
fn read_bounded(path: &Path, max: u64) -> Result<Option<String>> {
    match fs::symlink_metadata(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e.into()),
        Ok(m) if !m.is_file() || m.len() > max => {
            return Err(Error::Invalid(format!(
                "{} must be a regular file of at most {} KiB",
                path.display(),
                max / 1024
            )))
        }
        Ok(_) => {}
    }
    let mut bytes = Vec::new();
    File::open(path)?.take(max + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > max {
        return Err(Error::Invalid(format!("{} is too large", path.display())));
    }
    String::from_utf8(bytes)
        .map(Some)
        .map_err(|_| Error::Invalid(format!("{} is not UTF-8", path.display())))
}

/// Write beside the target, flush, then rename over it.
fn write_atomic(path: &Path, bytes: &[u8]) -> Result<()> {
    if fs::symlink_metadata(path).is_ok_and(|m| !m.is_file()) {
        return Err(Error::Invalid(format!(
            "{} is not a regular file",
            path.display()
        )));
    }
    let parent = path
        .parent()
        .ok_or_else(|| Error::Invalid("Missing parent folder".into()))?;
    let mut staged = tempfile::NamedTempFile::new_in(parent)?;
    staged.write_all(bytes)?;
    staged.as_file().sync_all()?;
    staged.persist(path).map_err(|e| Error::Io(e.error))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    #[test]
    fn a_session_round_trips_and_older_files_load() {
        let mut s = Session::default();
        s.panes.push(SavedPane {
            tabs: vec![
                SavedTab {
                    kind: "note".into(),
                    note: "a".into(),
                    mode: "write".into(),
                    scroll: 120.0,
                    pinned: true,
                    ..Default::default()
                },
                SavedTab {
                    kind: "graph".into(),
                    local: true,
                    ..Default::default()
                },
            ],
            active: 1,
            ..Default::default()
        });
        s.layout = Some(SavedLayout {
            pane: Some(0),
            ..Default::default()
        });
        s.validate().unwrap();
        let text = serde_json::to_string_pretty(&s).unwrap();
        let back: Session = serde_json::from_str(&text).unwrap();
        assert_eq!(back, s);
        // Empty fields are left out of the file.
        assert!(!text.contains("\"query\""), "{text}");
        // An older, sparser file still reads, with defaults for the rest.
        let old: Session = serde_json::from_str(
            r#"{"version":1,"panes":[{"tabs":[{"kind":"note","note":"x"}]}]}"#,
        )
        .unwrap();
        assert_eq!(old.panes[0].tabs[0].note, "x");
        assert_eq!(old.sidebar, SavedSidebar::default());
        assert_eq!(old.compatible, 1);
        old.validate().unwrap();
    }

    #[test]
    fn unknown_fields_from_newer_builds_are_kept_and_newer_formats_are_read_only() {
        let newer = r#"{
            "version": 3, "compatible": 1, "stacked": true,
            "panes": [{"tabs": [{"kind": "hologram", "beam": 4}, {"kind": "note", "note": "n", "zoom": 2}],
                       "width": 300}],
            "sidebar": {"left": false, "right": true, "view": "tags", "dock": "left"}
        }"#;
        let s: Session = serde_json::from_str(newer).unwrap();
        s.validate().unwrap();
        s.writable().unwrap();
        let out: Value = serde_json::to_value(&s).unwrap();
        assert_eq!(out["version"], 3);
        assert_eq!(out["stacked"], true);
        assert_eq!(out["panes"][0]["width"], 300);
        assert_eq!(out["panes"][0]["tabs"][0]["beam"], 4);
        assert_eq!(out["panes"][0]["tabs"][1]["zoom"], 2);
        assert_eq!(out["sidebar"]["dock"], "left");
        let locked: Session = serde_json::from_str(r#"{"version":2,"compatible":2}"#).unwrap();
        assert!(locked.writable().is_err());
        // Bounds hold.
        let mut big = Session::default();
        big.panes = vec![SavedPane::default(); MAX_PANES + 1];
        assert!(big.validate().is_err());
        let mut tall = Session::default();
        tall.panes.push(SavedPane {
            tabs: vec![SavedTab::default(); MAX_TABS + 1],
            ..Default::default()
        });
        assert!(tall.validate().is_err());
        let mut nan = Session::default();
        nan.panes.push(SavedPane {
            tabs: vec![SavedTab {
                scroll: f32::NAN,
                ..Default::default()
            }],
            ..Default::default()
        });
        assert!(nan.validate().is_err());
    }

    #[test]
    fn the_recent_list_is_bounded_newest_first_and_forgets() {
        let mut state = AppState::default();
        for i in 0..14 {
            state.remember(&format!("/notebooks/{i}"), i);
        }
        assert_eq!(state.recent.len(), MAX_RECENT);
        assert_eq!(state.recent[0].path, "/notebooks/13");
        assert_eq!(state.last, "/notebooks/13");
        // Opening one again moves it to the front without a duplicate.
        state.remember("/notebooks/8", 99);
        assert_eq!(state.recent.len(), MAX_RECENT);
        assert_eq!(state.recent[0].path, "/notebooks/8");
        assert_eq!(state.recent[0].opened, 99);
        assert_eq!(
            state
                .recent
                .iter()
                .filter(|r| r.path == "/notebooks/8")
                .count(),
            1
        );
        assert!(state.forget("/notebooks/8"));
        assert!(state.last.is_empty());
        assert!(!state.forget("/notebooks/8"));
        state.validate().unwrap();
    }

    #[test]
    fn the_app_state_file_is_written_atomically_and_keeps_unknown_fields() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("Note Lab");
        // Missing: the default state, and nothing is written by reading.
        assert_eq!(AppState::read(&folder).unwrap(), AppState::default());
        assert!(!folder.exists());
        AppState::update(&folder, |s| s.remember("/a", 1)).unwrap();
        let path = folder.join(STATE_FILE);
        let mut json: Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        json["window"] = serde_json::json!({"x": 10});
        json["recent"][0]["color"] = "teal".into();
        json["version"] = 5.into();
        fs::write(&path, serde_json::to_string(&json).unwrap()).unwrap();
        AppState::update(&folder, |s| s.remember("/b", 2)).unwrap();
        let json: Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(json["window"]["x"], 10);
        assert_eq!(json["version"], 5);
        assert_eq!(json["recent"][0]["path"], "/b");
        assert_eq!(json["recent"][1]["color"], "teal");
        assert_eq!(json["last"], "/b");
        // A newer format, a damaged file or a link is never replaced.
        for text in [r#"{"version": 9, "compatible": 9}"#, "not json"] {
            fs::write(&path, text).unwrap();
            assert!(AppState::update(&folder, |s| s.remember("/c", 3)).is_err());
            assert_eq!(fs::read_to_string(&path).unwrap(), text);
        }
        // Only stray staging files would show a non-atomic write.
        let names: Vec<_> = fs::read_dir(&folder)
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(names, [STATE_FILE]);
        #[cfg(unix)]
        {
            fs::remove_file(&path).unwrap();
            let outside = dir.path().join("elsewhere.json");
            fs::write(&outside, "{}").unwrap();
            std::os::unix::fs::symlink(&outside, &path).unwrap();
            assert!(AppState::read(&folder).is_err());
            assert!(AppState::default().write(&folder).is_err());
            assert_eq!(fs::read_to_string(&outside).unwrap(), "{}");
        }
    }
}
