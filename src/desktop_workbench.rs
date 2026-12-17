//! Session slice: tabs that hold any view, panes, second windows and
//! session restore, in the app.
//!
//! The layout is plain data (`crate::workbench::Workbench`) kept in egui
//! memory, so the older tab and split helpers (`desktop_tabs.rs`,
//! `desktop_split.rs`) still work with only the context. The focused
//! pane's active tab is "live": it is what the app's own state shows
//! (`current`, `mode`, an open canvas or table). Each frame the two are
//! kept in step: picking a note, a view or a canvas changes the live tab;
//! choosing another tab parks what the old one had (its trail, its canvas
//! board, its table) and shows the new one. Other panes draw simpler views
//! of their tabs (`desktop_panes.rs`); second windows are egui viewports
//! (`desktop_windows.rs`).
//!
//! The session (`.note-lab/session.json`) is read once per notebook (after
//! its settings), written off the UI thread a moment after it changes, and
//! written again on quit. The app's own list of notebooks lives in
//! `crate::session::app_dir()`.
use super::palette::{Command, Entry};
use super::*;
use crate::session::{AppState, SavedSession, Session, MAX_RECENT_NOTES};
use crate::workbench::{Axis, Direction, Kept, NoteMode, Tab, View, Workbench};
use std::collections::HashMap;

fn key() -> egui::Id {
    egui::Id::new("session_workbench")
}
/// The window's tabs and panes.
pub(super) fn model(ctx: &egui::Context) -> Workbench {
    ctx.data(|d| d.get_temp(key())).unwrap_or_default()
}
pub(super) fn store(ctx: &egui::Context, wb: Workbench) {
    ctx.data_mut(|d| d.insert_temp(key(), wb));
}
/// Change the layout in place.
pub(super) fn change<R>(ctx: &egui::Context, f: impl FnOnce(&mut Workbench) -> R) -> R {
    let mut wb = model(ctx);
    let out = f(&mut wb);
    store(ctx, wb);
    out
}

pub(super) fn note_mode(mode: Mode, source: bool) -> NoteMode {
    match mode {
        Mode::Write if source => NoteMode::Source,
        Mode::Write => NoteMode::Write,
        _ => NoteMode::Read,
    }
}
pub(super) fn app_mode(mode: NoteMode) -> Mode {
    match mode {
        NoteMode::Read => Mode::Read,
        NoteMode::Write | NoteMode::Source => Mode::Write,
    }
}
fn mode_word(mode: Mode) -> &'static str {
    match mode {
        Mode::Write => "write",
        Mode::Read => "read",
        Mode::Map => "graph",
    }
}

/// Something a tab bar, a pane or a page asked for while drawing, done at
/// the end of the frame so the whole frame draws one layout.
#[derive(Clone, Debug)]
pub(super) enum Pending {
    Act(Act, Option<(u64, usize)>),
    /// Show tab `index` of a pane (and focus the pane).
    Pick(u64, usize),
    Focus(u64),
    NewTab(u64),
    /// A tab now shows this view (its pane takes focus).
    SetView(u64, View),
    /// Show a note in the focused pane, or one of its headings.
    Select(String),
    Jump(String, String),
    /// Go to an entry of the live tab's trail.
    Travel(usize),
}

/// What the app keeps for tabs and panes beyond the layout itself.
#[derive(Default)]
pub(super) struct State {
    /// What the app showed when last observed, and the live tab then.
    seen: Option<View>,
    seen_epoch: u64,
    pub(super) seen_tab: Option<(u64, View)>,
    /// What hidden tabs keep: their trails, canvas boards and tables.
    pub(super) trails: HashMap<u64, super::trail::Trail>,
    boards: HashMap<u64, super::canvas_view::Board>,
    tables: HashMap<u64, super::table::TableView>,
    /// Views drawn outside the live tab, by pane or window.
    pub(super) graphs: HashMap<u64, GraphCanvas>,
    pub(super) reads: HashMap<u64, (String, Arc<Vec<ReadBlock>>)>,
    /// The search corpus by notebook revision (panes slice: the search pane
    /// keeps its own results).
    pub(super) corpus: Option<(String, Arc<crate::query::Corpus>)>,
    /// Scroll positions of tabs drawn outside the live tab, and the tabs
    /// whose saved position was applied.
    pub(super) scrolls: HashMap<u64, f32>,
    pub(super) scrolled: std::collections::HashSet<u64>,
    /// Notes opened lately, newest first.
    pub(super) recent: Vec<String>,
    /// This frame's tab slots and pane areas, for dropping a dragged tab.
    pub(super) slots: Vec<(u64, usize, egui::Rect)>,
    pub(super) pane_rects: Vec<(u64, egui::Rect)>,
    pub(super) dropped: Option<(u64, egui::Pos2)>,
    pub(super) pending: Vec<Pending>,
    /// The session file of the open notebook.
    ctx: Option<egui::Context>,
    notebook: Option<(PathBuf, u64)>,
    vault: Option<Vault>,
    revision: Option<String>,
    /// The session as read, so fields from newer builds are written back.
    base: Session,
    written: String,
    captured: String,
    blocked: Option<String>,
    #[allow(clippy::type_complexity)]
    saving: Option<mpsc::Receiver<(String, crate::Result<SavedSession>)>>,
    next_check: f64,
    /// Tests turn the background save on where they check it.
    #[cfg(test)]
    pub(super) autosave: bool,
    /// The app's own state: recent notebooks and the window level.
    pub(super) app_dir: Option<PathBuf>,
    pub(super) app: AppState,
    /// Whether each recent notebook's folder was there when last checked.
    pub(super) present: Vec<bool>,
    app_gate: Arc<Mutex<()>>,
    on_top_applied: bool,
}
impl State {
    fn autosave(&self) -> bool {
        #[cfg(test)]
        return self.autosave;
        #[cfg(not(test))]
        true
    }
}

/// Tab, pane and window actions (palette commands and tab menu items).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Act {
    UndoClose,
    Close,
    CloseOthers,
    CloseRight,
    CloseAll,
    Pin,
    Duplicate,
    /// Tab 1–8, or 9 for the last tab.
    GoTo(u8),
    Split(Axis),
    OpenRight,
    ClosePane,
    Focus(Direction),
    Link,
    LinkedGraph,
    LinkedOutline,
    MoveToWindow,
    OpenInWindow,
    OnTop,
    Trail,
    SearchTab,
    CopyPath,
    Reveal,
    Bookmark,
}
impl Act {
    /// The id custom shortcuts are kept under (`desktop_hotkeys::command_id`),
    /// written out here so renaming a variant never loses a shortcut.
    pub(super) fn id(self) -> String {
        match self {
            Act::UndoClose => "ReopenClosedTab".into(),
            Act::Close => "CloseThisTab".into(),
            Act::CloseOthers => "CloseOtherTabs".into(),
            Act::CloseRight => "CloseTabsToTheRight".into(),
            Act::CloseAll => "CloseAllTabs".into(),
            Act::Pin => "TogglePinTab".into(),
            Act::Duplicate => "DuplicateTab".into(),
            Act::GoTo(9) => "GoToLastTab".into(),
            Act::GoTo(n) => format!("GoToTab({n})"),
            Act::Split(Axis::Row) => "SplitPaneRight".into(),
            Act::Split(Axis::Column) => "SplitPaneDown".into(),
            Act::OpenRight => "OpenTabInRightSplit".into(),
            Act::ClosePane => "ClosePane".into(),
            Act::Focus(Direction::Left) => "FocusPaneLeft".into(),
            Act::Focus(Direction::Right) => "FocusPaneRight".into(),
            Act::Focus(Direction::Up) => "FocusPaneUp".into(),
            Act::Focus(Direction::Down) => "FocusPaneDown".into(),
            Act::Link => "LinkPane".into(),
            Act::LinkedGraph => "OpenLinkedLocalGraph".into(),
            Act::LinkedOutline => "OpenLinkedOutline".into(),
            Act::MoveToWindow => "MoveTabToNewWindow".into(),
            Act::OpenInWindow => "OpenInNewWindow".into(),
            Act::OnTop => "AlwaysOnTop".into(),
            Act::Trail => "ShowTrail".into(),
            Act::SearchTab => "SearchInNewTab".into(),
            Act::CopyPath => "CopyTabPath".into(),
            Act::Reveal => "RevealTabInSidebar".into(),
            Act::Bookmark => "BookmarkTab".into(),
        }
    }
}

const GO_TO: [&str; 9] = ["⌃1", "⌃2", "⌃3", "⌃4", "⌃5", "⌃6", "⌃7", "⌃8", "⌃9"];

/// Take one key press with exactly these modifiers out of this frame's input.
fn take(ctx: &egui::Context, key: egui::Key, ctrl: bool, shift: bool, cmd: bool) -> bool {
    ctx.input_mut(|i| {
        let at = i.events.iter().position(|e| {
            matches!(e, egui::Event::Key { key: k, pressed: true, modifiers: m, .. }
                if *k == key
                    && m.ctrl == ctrl
                    && m.shift == shift
                    && !m.alt
                    && (m.mac_cmd || (m.command && !m.ctrl)) == cmd)
        });
        at.map(|at| i.events.remove(at)).is_some()
    })
}

/// A notebook-relative file that is still there.
fn notebook_file(root: &std::path::Path, path: &str) -> bool {
    let rel = std::path::Path::new(path);
    !path.is_empty()
        && rel
            .components()
            .all(|c| matches!(c, std::path::Component::Normal(_)))
        && root.join(rel).is_file()
}

fn now_seconds() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

impl NoteLabApp {
    // ------------------------------------------------------------ live tab

    /// What the app's own state shows now, as a tab view.
    pub(super) fn global_view(&self, ctx: &egui::Context) -> Option<View> {
        if let Some(b) = super::canvas_view::board(ctx) {
            return Some(View::Canvas { path: b.path });
        }
        let t = super::table::view(ctx);
        if t.open {
            return Some(View::Table {
                base: t.base.map(|b| b.path),
            });
        }
        let id = self.current.clone()?;
        Some(match self.mode {
            Mode::Map => View::Graph {
                local: self.graph_canvas.is_local(),
                note: Some(id),
            },
            mode => View::Note {
                id,
                mode: note_mode(mode, super::markdown_style::source_mode(ctx)),
            },
        })
    }

    fn remember_recent(&mut self, view: &View) {
        if let View::Note { id, .. } = view {
            let recent = &mut self.workbench.recent;
            if recent.first() != Some(id) {
                recent.retain(|r| r != id);
                recent.insert(0, id.clone());
                recent.truncate(MAX_RECENT_NOTES);
            }
        }
    }

    /// Keep the live tab and the app in step (see the module comment).
    pub(super) fn sync_workbench(&mut self, ctx: &egui::Context) {
        if self.vault.is_none() {
            return;
        }
        if self.workbench.ctx.is_none() {
            self.workbench.ctx = Some(ctx.clone());
        }
        let shown = self.global_view(ctx);
        let epoch = self.selection_epoch;
        let mut wb = model(ctx);
        let live = wb.live().map(|t| (t.id, t.view.clone()));
        if shown != self.workbench.seen || epoch != self.workbench.seen_epoch {
            // The app shows something new: the live tab shows it too.
            if let Some(view) = shown.clone() {
                self.remember_recent(&view);
                follow_app(&mut wb, view);
            }
        } else if live != self.workbench.seen_tab {
            // The layout changed under the app: show its live tab.
            store(ctx, wb);
            self.activate(ctx);
            return;
        }
        if let Some(note) = wb
            .live()
            .filter(|t| matches!(t.view, View::Note { .. } | View::Graph { .. }))
            .and_then(|t| t.view.note())
            .map(str::to_owned)
        {
            wb.follow(&note);
        }
        self.workbench.seen = shown;
        self.workbench.seen_epoch = epoch;
        self.workbench.seen_tab = wb.live().map(|t| (t.id, t.view.clone()));
        store(ctx, wb);
    }

    /// Show the live tab of the layout: park what the previous tab had,
    /// then show this one. A canvas or base still saving keeps the old tab
    /// shown until its write finishes (tried again each frame).
    pub(super) fn activate(&mut self, ctx: &egui::Context) {
        for _ in 0..8 {
            let wb = model(ctx);
            let Some(target) = wb.live().cloned() else {
                return;
            };
            let previous = self.workbench.seen_tab.clone();
            if previous.as_ref() == Some(&(target.id, target.view.clone())) {
                return;
            }
            if let Some((tab, view)) = &previous {
                let same = *tab == target.id;
                if !self.park(ctx, *tab, view, !same) {
                    return;
                }
            }
            let own_trail = previous.as_ref().is_none_or(|(tab, _)| *tab != target.id);
            let shown = self.apply(ctx, &target, own_trail);
            self.workbench.seen = self.global_view(ctx);
            self.workbench.seen_epoch = self.selection_epoch;
            self.workbench.seen_tab = Some((target.id, target.view.clone()));
            if shown {
                return;
            }
            // Its note or file is gone: drop the tab quietly, show the next.
            change(ctx, |w| w.discard(target.id));
        }
    }

    /// Keep what a tab leaving the screen had live. False while its canvas
    /// or base still has a change to write.
    fn park(&mut self, ctx: &egui::Context, tab: u64, view: &View, trail: bool) -> bool {
        match view {
            View::Canvas { .. } => {
                if let Some(b) = super::canvas_view::board(ctx) {
                    if b.dirty || b.saving {
                        return false;
                    }
                    self.workbench.boards.insert(tab, b);
                    super::canvas_view::close(ctx);
                }
            }
            View::Table { .. } if super::table::is_open(ctx) => {
                if !self.settle_base(ctx) {
                    return false;
                }
                let t = super::table::view(ctx);
                if t.base.as_ref().is_some_and(|b| b.dirty || b.saving) {
                    return false;
                }
                self.workbench.tables.insert(tab, t);
                super::table::store(ctx, Default::default());
            }
            _ => {}
        }
        if trail {
            self.workbench
                .trails
                .insert(tab, std::mem::take(&mut self.trail));
        }
        true
    }

    /// Show `tab` with the app's own state. False when its note or file is gone.
    fn apply(&mut self, ctx: &egui::Context, tab: &Tab, own_trail: bool) -> bool {
        if own_trail {
            self.trail = self.workbench.trails.remove(&tab.id).unwrap_or_default();
        }
        let fresh = self.trail.is_empty();
        match &tab.view {
            View::Note { id, mode } => {
                if !self.can_visit(id) {
                    return false;
                }
                self.show_note(id, fresh);
                self.mode = app_mode(*mode);
                if self.mode == Mode::Write {
                    super::markdown_style::set_source_mode(ctx, *mode == NoteMode::Source);
                }
                self.editor_focus = self.mode == Mode::Write;
                if fresh && tab.scroll > 0.0 {
                    self.trail.restore = Some(tab.scroll);
                }
            }
            View::Graph { local, note } => {
                let id = note
                    .clone()
                    .filter(|id| self.can_visit(id))
                    .or_else(|| self.current.clone())
                    .or_else(|| {
                        self.snapshot
                            .as_ref()
                            .and_then(|s| s.notes.first().map(|n| n.id.clone()))
                    });
                let Some(id) = id else {
                    return false;
                };
                if self.current.as_deref() != Some(&id) || fresh {
                    self.show_note(&id, fresh);
                }
                self.mode = Mode::Map;
                self.graph_canvas.set_local(*local);
            }
            View::Canvas { path } => {
                match self.workbench.boards.remove(&tab.id) {
                    Some(b) => {
                        super::table::store(ctx, Default::default());
                        super::canvas_view::store(ctx, Some(b));
                    }
                    None => self.open_canvas(ctx, path),
                }
                return super::canvas_view::is_open(ctx);
            }
            View::Table { base } => {
                match self.workbench.tables.remove(&tab.id) {
                    Some(t) => {
                        super::canvas_view::close(ctx);
                        super::table::store(ctx, t);
                    }
                    None => match base {
                        Some(path) => self.open_base(ctx, path),
                        None => self.open_table(ctx),
                    },
                }
                return super::table::is_open(ctx);
            }
            // The panes draw these; the app keeps its note for the rest.
            _ => {}
        }
        true
    }

    fn show_note(&mut self, id: &str, fresh: bool) {
        if fresh {
            self.visit(id, true);
        } else {
            self.select_untracked(id);
        }
    }

    // ------------------------------------------------------------ keys

    fn keys_blocked(&self, ctx: &egui::Context) -> bool {
        self.search_open
            || self.new_note.is_some()
            || self.new_notebook.is_some()
            || self.history.is_some()
            || self.pin_manager
            || self.leave.is_some()
            || self.recovery_open
            || self.evidence.is_some()
            || self.reload_note.is_some()
            || super::palette::is_open(ctx)
    }

    /// The notebook is shown but its saved session is not restored yet (the
    /// restore waits for a free frame when a worker or another program holds
    /// the notebook).
    pub(super) fn session_pending(&self) -> bool {
        match (&self.vault, &self.snapshot) {
            (Some(v), Some(_)) => {
                self.workbench.notebook.as_ref()
                    != Some(&(v.root().to_path_buf(), self.notebook_epoch))
            }
            _ => false,
        }
    }

    /// Test helper: mark this notebook's session as restored.
    #[cfg(test)]
    pub(super) fn mark_session_restored(&mut self) {
        if let Some(v) = &self.vault {
            self.workbench.notebook = Some((v.root().to_path_buf(), self.notebook_epoch));
        }
    }

    /// Before the panels draw: restore the session once per notebook, keep
    /// the live tab in step, and take the tab and pane keys.
    pub(super) fn workbench_keys(&mut self, ctx: &egui::Context) {
        self.apply_on_top(ctx);
        if self.vault.is_none() {
            return;
        }
        self.restore_session(ctx);
        self.sync_workbench(ctx);
        if self.keys_blocked(ctx) {
            return;
        }
        use egui::Key;
        if take(ctx, Key::T, false, true, true) {
            self.run_act(ctx, Act::UndoClose, None);
        } else if take(ctx, Key::T, false, false, true) {
            self.new_tab(ctx);
        }
        if take(ctx, Key::W, false, false, true) {
            self.close_live(ctx);
        }
        if take(ctx, Key::Tab, true, true, false) {
            change(ctx, |w| w.step(false));
            self.activate(ctx);
        } else if take(ctx, Key::Tab, true, false, false) {
            change(ctx, |w| w.step(true));
            self.activate(ctx);
        }
        let digits = [
            Key::Num1,
            Key::Num2,
            Key::Num3,
            Key::Num4,
            Key::Num5,
            Key::Num6,
            Key::Num7,
            Key::Num8,
            Key::Num9,
        ];
        for (n, key) in (1u8..).zip(digits) {
            if take(ctx, key, true, false, false) {
                self.run_act(ctx, Act::GoTo(n), None);
            }
        }
        for (dir, key) in [
            (Direction::Left, Key::ArrowLeft),
            (Direction::Right, Key::ArrowRight),
            (Direction::Up, Key::ArrowUp),
            (Direction::Down, Key::ArrowDown),
        ] {
            if take(ctx, key, true, false, true) {
                self.run_act(ctx, Act::Focus(dir), None);
            }
        }
    }

    /// ⌘W: close the live tab (a pinned tab stays).
    pub(super) fn close_live(&mut self, ctx: &egui::Context) {
        self.sync_workbench(ctx);
        let wb = model(ctx);
        let pane = wb.focused_pane();
        if wb.panes.len() == 1 && pane.tabs.len() == 1 && pane.tabs[0].view == View::Empty {
            return;
        }
        let (id, at) = (pane.id, pane.active);
        match change(ctx, |w| w.close(id, at, false)) {
            Err(Kept::Pinned) => {
                self.notice =
                    Some("This tab is pinned, so it stays open. Unpin it to close it.".into())
            }
            _ => self.activate(ctx),
        }
    }

    /// ⌘T: a new tab with the new-tab page.
    pub(super) fn new_tab(&mut self, ctx: &egui::Context) {
        self.sync_workbench(ctx);
        if change(ctx, |w| w.open(w.focused, View::Empty, true)).is_none() {
            self.notice = Some("This pane has 50 tabs. Close some before opening more.".into());
        }
        self.activate(ctx);
    }

    /// Open a note in a new tab of the focused pane (a tab already showing
    /// it is shown instead). It takes focus unless the settings say not to.
    pub(super) fn open_note_in_new_tab(&mut self, ctx: &egui::Context, id: &str) {
        if self.snapshot.as_ref().is_none_or(|s| s.note(id).is_err()) {
            return;
        }
        self.sync_workbench(ctx);
        let focus = self.notebook_settings.settings.tabs.focus_new;
        let mode = match self.mode {
            Mode::Map => NoteMode::Read,
            m => note_mode(m, super::markdown_style::source_mode(ctx)),
        };
        let opened = change(ctx, |w| {
            let pane = w.focused_pane();
            if let Some(at) = pane
                .tabs
                .iter()
                .position(|t| matches!(&t.view, View::Note { id: n, .. } if n == id))
            {
                let tab = pane.tabs[at].id;
                if focus {
                    w.activate_tab(tab);
                }
                return Some(tab);
            }
            w.open(
                w.focused,
                View::Note {
                    id: id.to_owned(),
                    mode,
                },
                focus,
            )
        });
        if opened.is_none() {
            self.notice = Some("This pane has 50 tabs. Close some before opening more.".into());
        }
        self.activate(ctx);
    }

    /// Show a note in a pane beside the focused one (the older "Open to the
    /// right"): the first other pane shows it, or a new pane to the right.
    /// The focused pane keeps the keyboard.
    pub(super) fn open_beside(ctx: &egui::Context, id: &str) {
        change(ctx, |w| {
            let view = View::Note {
                id: id.to_owned(),
                mode: NoteMode::Read,
            };
            let other = w
                .neighbour(w.focused, Direction::Right)
                .or_else(|| w.order().into_iter().find(|p| *p != w.focused));
            match other {
                Some(pane) => {
                    let live_pinned = w
                        .pane(pane)
                        .and_then(|p| p.active_tab())
                        .is_some_and(|t| t.pinned);
                    if live_pinned {
                        let _ = w.open(pane, view, true);
                    } else if let Some(p) = w.pane_mut(pane) {
                        let at = p.active;
                        match p.tabs.get_mut(at) {
                            Some(t) => t.view = view,
                            None => {
                                let _ = w.open(pane, view, true);
                            }
                        }
                    }
                }
                None => {
                    let _ = w.split(w.focused, Axis::Row, view);
                }
            }
        });
    }

    // ------------------------------------------------------------ actions

    /// Run a tab, pane or window action on a tab (`target`: pane and
    /// index; `None`: the live tab).
    pub(super) fn run_act(&mut self, ctx: &egui::Context, act: Act, target: Option<(u64, usize)>) {
        self.sync_workbench(ctx);
        let wb = model(ctx);
        let (pane, index) = target.unwrap_or((wb.focused, wb.focused_pane().active));
        let tab = wb.pane(pane).and_then(|p| p.tabs.get(index)).cloned();
        let full = "Four panes are open already. Close one first.";
        match act {
            Act::UndoClose => {
                if change(ctx, |w| w.reopen()).is_none() {
                    self.notice = Some("There is no closed tab to reopen.".into());
                }
            }
            Act::Close => {
                let _ = change(ctx, |w| w.close(pane, index, true));
            }
            Act::CloseOthers => {
                change(ctx, |w| w.close_others(pane, index));
            }
            Act::CloseRight => {
                change(ctx, |w| w.close_right(pane, index));
            }
            Act::CloseAll => {
                change(ctx, |w| w.close_all(pane));
            }
            Act::Pin => {
                let pinned = tab.as_ref().is_some_and(|t| t.pinned);
                change(ctx, |w| w.set_pinned(pane, index, !pinned));
            }
            Act::Duplicate => {
                change(ctx, |w| {
                    if w.duplicate(pane, index).is_some() {
                        w.focused = pane;
                    }
                });
            }
            Act::GoTo(n) => {
                change(ctx, |w| w.go_to(usize::from(n)));
            }
            Act::Split(axis) => {
                let view = tab.map_or(View::Empty, |t| t.view);
                if !change(ctx, |w| {
                    w.split(pane, axis, view)
                        .map(|new| w.focused = new)
                        .is_some()
                }) {
                    self.notice = Some(full.into());
                }
            }
            Act::OpenRight => {
                let view = tab.map_or(View::Empty, |t| t.view);
                let ok = change(ctx, |w| match w.neighbour(pane, Direction::Right) {
                    Some(right) => w
                        .open(right, view, true)
                        .map(|_| w.focused = right)
                        .is_some(),
                    None => w
                        .split(pane, Axis::Row, view)
                        .map(|p| w.focused = p)
                        .is_some(),
                });
                if !ok {
                    self.notice = Some(full.into());
                }
            }
            Act::ClosePane => {
                if !change(ctx, |w| w.close_pane(pane)) {
                    self.notice = Some("The last pane stays open.".into());
                }
            }
            Act::Focus(dir) => {
                change(ctx, |w| {
                    if let Some(next) = w.neighbour(w.focused, dir) {
                        w.focused = next;
                    }
                });
            }
            Act::Link => {
                change(ctx, |w| {
                    if let Some(p) = w.pane_mut(pane) {
                        p.linked = !p.linked;
                    }
                });
                if let Some(note) = self.current.clone() {
                    change(ctx, |w| w.follow(&note));
                }
            }
            Act::LinkedGraph | Act::LinkedOutline => {
                let Some(note) = self.current.clone() else {
                    return;
                };
                let view = if act == Act::LinkedGraph {
                    View::Graph {
                        local: true,
                        note: Some(note),
                    }
                } else {
                    View::Outline { note: Some(note) }
                };
                let made = change(ctx, |w| {
                    let new = w.split(w.focused, Axis::Row, view)?;
                    w.pane_mut(new)?.linked = true;
                    Some(new)
                });
                if made.is_none() {
                    self.notice = Some(full.into());
                }
            }
            Act::MoveToWindow | Act::OpenInWindow => {
                let view = if act == Act::OpenInWindow {
                    self.current.clone().map(|id| View::Note {
                        id,
                        mode: NoteMode::Read,
                    })
                } else {
                    tab.as_ref().map(|t| t.view.clone())
                };
                let Some(view @ View::Note { .. }) = view else {
                    self.notice = Some("Only note tabs open in their own window.".into());
                    return;
                };
                let moved = change(ctx, |w| {
                    let made = w.open_window(view)?;
                    if act == Act::MoveToWindow {
                        if let Some(t) = &tab {
                            w.discard(t.id);
                        }
                    }
                    Some(made)
                });
                if moved.is_none() {
                    self.notice = Some(format!(
                        "{} windows are open already. Close one first.",
                        crate::workbench::MAX_WINDOWS
                    ));
                }
            }
            Act::OnTop => {
                let on = !self.workbench.app.always_on_top;
                self.workbench.app.always_on_top = on;
                ctx.send_viewport_cmd_to(
                    egui::ViewportId::ROOT,
                    egui::ViewportCommand::WindowLevel(if on {
                        egui::WindowLevel::AlwaysOnTop
                    } else {
                        egui::WindowLevel::Normal
                    }),
                );
                self.update_app_state(move |s| s.always_on_top = on);
            }
            Act::Trail => {
                change(ctx, |w| {
                    if let Some(t) = w.pane_mut(pane).and_then(|p| p.tabs.get_mut(index)) {
                        t.view = View::Trail;
                    }
                });
            }
            Act::SearchTab => {
                let query = self.query.clone();
                if change(ctx, |w| w.open(w.focused, View::Search { query }, true)).is_none() {
                    self.notice =
                        Some("This pane has 50 tabs. Close some before opening more.".into());
                }
            }
            Act::CopyPath => {
                let path = tab.as_ref().and_then(|t| match &t.view {
                    View::Canvas { path } => Some(path.clone()),
                    View::Table { base } => base.clone(),
                    v => v.note().and_then(|id| {
                        self.snapshot
                            .as_ref()
                            .and_then(|s| s.note(id).ok())
                            .map(|n| n.path.clone())
                    }),
                });
                match path {
                    Some(path) => {
                        ctx.copy_text(path.clone());
                        self.notice = Some(format!("Copied the path {path}."));
                    }
                    None => self.notice = Some("This tab has no file to copy the path of.".into()),
                }
            }
            Act::Reveal => {
                if let Some(t) = tab.filter(|t| t.view.note().is_some()) {
                    change(ctx, |w| w.activate_tab(t.id));
                    self.activate(ctx);
                    if let Some(id) = t.view.note() {
                        if self.current.as_deref() != Some(id) {
                            self.select(id);
                        }
                    }
                    self.navigation_reveal = true;
                    super::palette::set_view_flag(ctx, super::palette::VIEW_HIDE_LEFT, false);
                    super::tags_view::show_view(ctx, super::tags_view::NOTES);
                } else {
                    self.notice =
                        Some("Only a tab showing a note can be found in the sidebar.".into());
                }
            }
            Act::Bookmark => self.bookmark_tab(ctx, tab.as_ref()),
        }
        self.activate(ctx);
    }

    /// Bookmark what a tab shows: a search, or a note's first heading.
    fn bookmark_tab(&mut self, ctx: &egui::Context, tab: Option<&Tab>) {
        use crate::bookmarks::Bookmark;
        let item = match tab.map(|t| &t.view) {
            Some(View::Search { query }) if !query.trim().is_empty() => Some(Bookmark::Search {
                query: query.clone(),
            }),
            // Panes slice: notes, graphs, canvases and bases as themselves.
            Some(View::Note { id, .. }) => Some(Bookmark::Note {
                note_id: id.clone(),
            }),
            Some(View::Graph { .. }) => Some(self.graph_canvas.bookmark(self.current.as_deref())),
            Some(View::Canvas { path } | View::Table { base: Some(path) }) => {
                Some(Bookmark::File { path: path.clone() })
            }
            Some(view) => view.note().and_then(|id| {
                let text = self.buffers.get(id).map(|b| b.text.clone()).or_else(|| {
                    self.snapshot
                        .as_ref()
                        .and_then(|s| s.note(id).ok())
                        .map(|n| n.text.to_string())
                })?;
                let first = super::reader::heading_anchors(&super::reader::read_blocks(&text))
                    .ok()?
                    .into_iter()
                    .next()?;
                Some(Bookmark::Heading {
                    note_id: id.to_owned(),
                    anchor: first.anchor,
                    title: first.title,
                })
            }),
            None => None,
        };
        match item {
            Some(item) => self.toggle_bookmark(ctx, item),
            None => {
                self.notice = Some(
                    "Bookmarks keep headings and searches: give this note a heading, or bookmark a search tab."
                        .into(),
                )
            }
        }
    }

    /// Palette entries for tabs, panes and windows.
    pub(super) fn workbench_entries(&mut self, ctx: &egui::Context) -> Vec<Entry> {
        let wb = model(ctx);
        let pane = wb.focused_pane();
        let tabs = pane.tabs.len();
        let live = pane.active_tab();
        let no_note = self.current.is_none().then_some("Open a note first");
        let no_tab = live.is_none().then_some("No tab is open");
        let full =
            (wb.panes.len() >= crate::session::MAX_PANES).then_some("Four panes are open already");
        let entry = |act, title: &str, shortcut, unavailable| Entry {
            command: Command::Workbench(act),
            title: title.to_owned(),
            shortcut,
            unavailable,
        };
        let mut out = vec![
            entry(
                Act::UndoClose,
                "Reopen closed tab",
                "⇧⌘T",
                wb.closed.is_empty().then_some("No tab was closed"),
            ),
            entry(
                Act::CloseOthers,
                "Close other tabs",
                "",
                (tabs < 2).then_some("Only one tab is open"),
            ),
            entry(
                Act::CloseRight,
                "Close tabs to the right",
                "",
                (pane.active + 1 >= tabs).then_some("No tabs are to the right"),
            ),
            entry(Act::CloseAll, "Close all tabs", "", no_tab),
            entry(
                Act::Pin,
                if live.is_some_and(|t| t.pinned) {
                    "Unpin this tab"
                } else {
                    "Pin this tab"
                },
                "",
                no_tab,
            ),
            entry(Act::Duplicate, "Duplicate this tab", "", no_tab),
        ];
        for n in 1..=9u8 {
            let title = if n == 9 {
                "Go to the last tab".to_owned()
            } else {
                format!("Go to tab {n}")
            };
            let missing = (n < 9 && usize::from(n) > tabs).then_some("There are fewer tabs");
            out.push(entry(
                Act::GoTo(n),
                &title,
                GO_TO[usize::from(n) - 1],
                missing,
            ));
        }
        out.push(entry(Act::Split(Axis::Row), "Split right", "", full));
        out.push(entry(Act::Split(Axis::Column), "Split down", "", full));
        out.push(entry(
            Act::ClosePane,
            "Close this pane",
            "",
            (wb.panes.len() < 2).then_some("Only one pane is open"),
        ));
        for (dir, title, shortcut) in [
            (Direction::Left, "Focus the pane to the left", "⌃⌘Left"),
            (Direction::Right, "Focus the pane to the right", "⌃⌘Right"),
            (Direction::Up, "Focus the pane above", "⌃⌘Up"),
            (Direction::Down, "Focus the pane below", "⌃⌘Down"),
        ] {
            let none = wb
                .neighbour(wb.focused, dir)
                .is_none()
                .then_some("No pane is that way");
            out.push(entry(Act::Focus(dir), title, shortcut, none));
        }
        out.push(entry(
            Act::Link,
            if pane.linked {
                "Unlink this pane"
            } else {
                "Link this pane with the active pane"
            },
            "",
            None,
        ));
        out.push(entry(
            Act::LinkedGraph,
            "Open linked view: local graph",
            "",
            no_note.or(full),
        ));
        out.push(entry(
            Act::LinkedOutline,
            "Open linked view: outline",
            "",
            no_note.or(full),
        ));
        out.push(entry(
            Act::MoveToWindow,
            "Move this tab to a new window",
            "",
            (!live.is_some_and(|t| matches!(t.view, View::Note { .. })))
                .then_some("Only note tabs open in their own window"),
        ));
        out.push(entry(
            Act::OpenInWindow,
            "Open this note in a new window",
            "",
            no_note,
        ));
        out.push(entry(
            Act::OnTop,
            if self.workbench.app.always_on_top {
                "Stop keeping the window on top"
            } else {
                "Keep the window on top of other apps"
            },
            "",
            None,
        ));
        out.push(entry(Act::Trail, "Show this tab's trail", "", no_tab));
        out.push(entry(
            Act::SearchTab,
            "Show search results in a new tab",
            "",
            None,
        ));
        out
    }

    /// Requests from this frame's drawing, in order.
    pub(super) fn run_pending(&mut self, ctx: &egui::Context) {
        for p in std::mem::take(&mut self.workbench.pending) {
            match p {
                Pending::Act(act, target) => self.run_act(ctx, act, target),
                Pending::Pick(pane, at) => {
                    change(ctx, |w| {
                        if let Some(p) = w.pane_mut(pane) {
                            p.active = at.min(p.tabs.len().saturating_sub(1));
                            w.focused = pane;
                        }
                    });
                    self.activate(ctx);
                }
                Pending::Focus(pane) => {
                    change(ctx, |w| {
                        if w.pane(pane).is_some() {
                            w.focused = pane;
                        }
                    });
                    self.activate(ctx);
                }
                Pending::NewTab(pane) => {
                    if change(ctx, |w| {
                        w.focused = pane;
                        w.open(pane, View::Empty, true)
                    })
                    .is_none()
                    {
                        self.notice =
                            Some("This pane has 50 tabs. Close some before opening more.".into());
                    }
                    self.activate(ctx);
                }
                Pending::SetView(tab, view) => {
                    change(ctx, |w| {
                        if let Some((pane, at)) = w.find(tab) {
                            if let Some(t) = w.pane_mut(pane).and_then(|p| p.tabs.get_mut(at)) {
                                t.view = view;
                            }
                            w.activate_tab(tab);
                        }
                    });
                    self.activate(ctx);
                }
                Pending::Select(id) => self.select(&id),
                Pending::Jump(id, anchor) => self.select_reference(&id, Some(&anchor), false),
                Pending::Travel(index) => self.travel_to(index),
            }
        }
        // A tab dropped this frame.
        if let Some((tab, at)) = self.workbench.dropped.take() {
            self.drop_tab(ctx, tab, at);
        }
    }

    fn drop_tab(&mut self, ctx: &egui::Context, tab: u64, at: egui::Pos2) {
        let wb = model(ctx);
        let Some((from, index)) = wb.find(tab) else {
            return;
        };
        let slot = self
            .workbench
            .slots
            .iter()
            .find(|(_, _, r)| r.expand2(Vec2::new(1.0, 6.0)).contains(at))
            .map(|(pane, i, r)| (*pane, *i + usize::from(at.x > r.center().x)));
        let target = slot.or_else(|| {
            self.workbench
                .pane_rects
                .iter()
                .find(|(p, r)| *p != from && r.contains(at))
                .map(|(p, _)| (*p, usize::MAX))
        });
        let Some((pane, mut to)) = target else {
            return;
        };
        if pane == from && to != usize::MAX && to > index {
            to -= 1;
        }
        if pane == from && to == index {
            return;
        }
        change(ctx, |w| w.move_tab(tab, pane, to));
        self.activate(ctx);
    }

    /// End of the frame: requests, the live tab, linked panes, second
    /// windows, and the session's background save.
    pub(super) fn workbench_frame_end(&mut self, ctx: &egui::Context) {
        if self.vault.is_none() {
            return;
        }
        self.run_pending(ctx);
        self.sync_workbench(ctx);
        self.draw_windows(ctx);
        self.forget_hidden(ctx);
        self.tick_session(ctx);
    }

    /// Drop what is kept for tabs and panes that are gone.
    fn forget_hidden(&mut self, ctx: &egui::Context) {
        let wb = model(ctx);
        let mut tabs = std::collections::HashSet::new();
        let mut owners = std::collections::HashSet::new();
        for p in &wb.panes {
            owners.insert(p.id);
            tabs.extend(p.tabs.iter().map(|t| t.id));
        }
        for w in &wb.windows {
            owners.insert(w.id);
            tabs.extend(w.tabs.iter().map(|t| t.id));
        }
        let s = &mut self.workbench;
        s.trails.retain(|id, _| tabs.contains(id));
        s.boards.retain(|id, _| tabs.contains(id));
        s.tables.retain(|id, _| tabs.contains(id));
        s.scrolls.retain(|id, _| tabs.contains(id));
        s.graphs.retain(|id, _| owners.contains(id));
        s.reads.retain(|id, _| owners.contains(id));
    }

    // ------------------------------------------------------------ session file

    /// Read this notebook's session once (after its settings), and show it
    /// as the "Default file to open" setting asks.
    fn restore_session(&mut self, ctx: &egui::Context) {
        let Some(v) = self.vault.clone() else {
            return;
        };
        let key = (v.root().to_path_buf(), self.notebook_epoch);
        if self.workbench.notebook.as_ref() == Some(&key)
            || self.busy.is_some()
            || self.snapshot.is_none()
            || !self.notebook_settings.loaded_for(&key.0, key.1)
        {
            return;
        }
        let loaded = {
            // Read only while none of this app's workers runs (else next frame).
            let gate = self.io_gate.clone();
            let _guard = match gate.try_lock() {
                Ok(guard) => guard,
                Err(std::sync::TryLockError::Poisoned(p)) => p.into_inner(),
                Err(std::sync::TryLockError::WouldBlock) => return,
            };
            match v.session() {
                Err(crate::Error::Busy) => return,
                other => other,
            }
        };
        self.workbench.notebook = Some(key);
        self.workbench.vault = Some(v);
        self.workbench.ctx = Some(ctx.clone());
        self.workbench.blocked = None;
        let restored = match loaded {
            Ok(saved) => {
                self.workbench.revision = saved.revision.clone();
                self.workbench.written = serde_json::to_string(&saved.session).unwrap_or_default();
                self.workbench.base = saved.session.clone();
                saved.revision.is_some() && self.apply_session(ctx, &saved.session)
            }
            Err(e) => {
                let why = format!(
                    "The saved session could not be read ({e}); the file is left as it is."
                );
                self.notice = Some(why.clone());
                self.workbench.blocked = Some(why);
                false
            }
        };
        self.open_on_start(ctx, restored);
    }

    /// Show a saved session. Tabs whose notes or files are gone are dropped
    /// quietly. Returns whether any tab was restored.
    fn apply_session(&mut self, ctx: &egui::Context, s: &Session) -> bool {
        let (Some(snap), Some(v)) = (self.snapshot.clone(), self.vault.clone()) else {
            return false;
        };
        let root = v.root().to_path_buf();
        let note_ok = |id: &Option<String>| id.as_ref().is_none_or(|id| snap.note(id).is_ok());
        let keep = |view: &View| match view {
            View::Note { id, .. } => snap.note(id).is_ok(),
            View::Graph { note, .. } | View::Outline { note } | View::Connections { note } => {
                note_ok(note)
            }
            View::Canvas { path } => notebook_file(&root, path),
            View::Table { base: Some(path) } => notebook_file(&root, path),
            _ => true,
        };
        let wb = Workbench::from_saved(s, keep);
        let any = wb != Workbench::default();
        // Panes slice: search history, sidebar views, tag options.
        self.nav_restore(ctx, &s.extra);
        palette::set_view_flag(ctx, palette::VIEW_HIDE_LEFT, !s.sidebar.left);
        palette::set_view_flag(ctx, palette::VIEW_HIDE_RIGHT, !s.sidebar.right);
        super::tags_view::show_view(
            ctx,
            match s.sidebar.view.as_str() {
                "tags" => super::tags_view::TAGS,
                "bookmarks" => super::tags_view::BOOKMARKS,
                _ => super::tags_view::NOTES,
            },
        );
        self.workbench.recent = s
            .recent
            .iter()
            .filter(|id| snap.note(id).is_ok())
            .take(MAX_RECENT_NOTES)
            .cloned()
            .collect();
        if any {
            store(ctx, wb);
            self.activate(ctx);
        }
        any
    }

    /// The "Default file to open" setting, after the session is restored.
    fn open_on_start(&mut self, ctx: &egui::Context, restored: bool) {
        let settings = &self.notebook_settings.settings;
        let choice = settings.tabs.open_on_start.clone();
        let wanted = settings.tabs.start_note.trim().to_owned();
        // The daily-notes switch "open on start" asks for the same.
        let daily = choice == "daily" || settings.daily.open_on_start;
        // A restored session keeps its tabs: the file opens in a new one.
        let new_tab = |app: &mut Self| {
            if restored {
                change(ctx, |w| w.open(w.focused, View::Empty, true));
                app.activate(ctx);
            }
        };
        match choice.as_str() {
            "new" => self.show_new(None, None, None),
            "note" if !wanted.is_empty() => {
                let found = self.snapshot.as_ref().and_then(|s| {
                    let want = wanted.trim_end_matches(".md").to_lowercase();
                    s.notes
                        .iter()
                        .find(|n| n.path.trim_end_matches(".md").to_lowercase() == want)
                        .map(|n| n.id.clone())
                });
                match found {
                    Some(id) => {
                        new_tab(self);
                        self.select(&id);
                    }
                    None => {
                        self.notice = Some(format!(
                            "The note set to open at start, {wanted}, is not in this notebook."
                        ))
                    }
                }
            }
            _ => {}
        }
        if daily && self.busy.is_none() {
            new_tab(self);
            self.open_daily(ctx);
        }
    }

    /// The session as it stands now.
    pub(super) fn capture_session(&self, ctx: &egui::Context) -> Session {
        let wb = model(ctx);
        let live = wb.live().map(|t| t.id);
        let live_scroll = self.trail.offset(self.mode);
        let (panes, layout, focused) = wb.to_saved(|t| {
            if Some(t.id) == live {
                return live_scroll.unwrap_or(t.scroll);
            }
            if let Some(y) = self.workbench.scrolls.get(&t.id) {
                return *y;
            }
            if let (Some(trail), View::Note { mode, .. }) =
                (self.workbench.trails.get(&t.id), &t.view)
            {
                if let Some(y) = trail.offset(app_mode(*mode)) {
                    return y;
                }
            }
            t.scroll
        });
        let mut s = self.workbench.base.clone();
        s.panes = panes;
        s.layout = Some(layout);
        s.focused = focused;
        s.sidebar.left = !palette::view_flag(ctx, palette::VIEW_HIDE_LEFT);
        s.sidebar.right = !palette::view_flag(ctx, palette::VIEW_HIDE_RIGHT);
        s.sidebar.view = match super::tags_view::view(ctx) {
            super::tags_view::TAGS => "tags",
            super::tags_view::BOOKMARKS => "bookmarks",
            _ => "notes",
        }
        .into();
        s.mode = mode_word(self.mode).into();
        // Panes slice.
        super::nav::capture(&self.nav, ctx, &mut s.extra);
        s.recent = self
            .workbench
            .recent
            .iter()
            .take(MAX_RECENT_NOTES)
            .cloned()
            .collect();
        s
    }

    /// Write the session a moment after it changes (it must stay the same
    /// for one check, half a second apart), off the UI thread.
    fn tick_session(&mut self, ctx: &egui::Context) {
        if let Some(rx) = &self.workbench.saving {
            match rx.try_recv() {
                Ok((text, result)) => {
                    self.workbench.saving = None;
                    match result {
                        Ok(saved) => {
                            self.workbench.revision = saved.revision;
                            self.workbench.written = text;
                        }
                        Err(crate::Error::Busy) => {}
                        Err(e) => {
                            let why = format!("The session could not be saved: {e}");
                            self.notice = Some(why.clone());
                            self.workbench.blocked = Some(why);
                        }
                    }
                }
                Err(mpsc::TryRecvError::Empty) => return,
                Err(mpsc::TryRecvError::Disconnected) => self.workbench.saving = None,
            }
        }
        if !self.workbench.autosave()
            || self.workbench.notebook.is_none()
            || self.workbench.blocked.is_some()
        {
            return;
        }
        let now = ctx.input(|i| i.time);
        if now < self.workbench.next_check {
            return;
        }
        self.workbench.next_check = now + 0.5;
        let session = self.capture_session(ctx);
        let Ok(text) = serde_json::to_string(&session) else {
            return;
        };
        if text == self.workbench.written || text != self.workbench.captured {
            self.workbench.captured = text;
            return;
        }
        let Some(v) = self.workbench.vault.clone() else {
            return;
        };
        let expected = self.workbench.revision.clone();
        let (tx, rx) = mpsc::channel();
        let gate = self.io_gate.clone();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let result = {
                let _guard = gate.lock().unwrap_or_else(|e| e.into_inner());
                save_latest(&v, expected, &session)
            };
            let _ = tx.send((text, result));
            ctx.request_repaint();
        });
        self.workbench.saving = Some(rx);
    }

    /// On quit: write the session now.
    pub(super) fn session_on_exit(&mut self) {
        let (Some(ctx), Some(v)) = (self.workbench.ctx.clone(), self.workbench.vault.clone())
        else {
            return;
        };
        if self.workbench.notebook.is_none() || self.workbench.blocked.is_some() {
            return;
        }
        let session = self.capture_session(&ctx);
        let _guard = self.io_gate.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(Ok((_, Ok(saved)))) = self.workbench.saving.take().map(|rx| rx.try_recv()) {
            self.workbench.revision = saved.revision;
        }
        let deadline = Instant::now() + Duration::from_secs(2);
        loop {
            match save_latest(&v, self.workbench.revision.clone(), &session) {
                Err(crate::Error::Busy) if Instant::now() < deadline => {
                    std::thread::sleep(Duration::from_millis(20));
                }
                Err(e) => {
                    eprintln!("Could not keep this window's session: {e}");
                    break;
                }
                Ok(saved) => {
                    self.workbench.revision = saved.revision;
                    break;
                }
            }
        }
    }

    /// Another notebook is opening: keep this one's session (in the
    /// background), and start the next with a fresh layout.
    pub(super) fn session_switching(&mut self, ctx: &egui::Context, next: &Vault) {
        if let (Some(_), Some(v), None) = (
            &self.workbench.notebook,
            self.workbench.vault.clone(),
            &self.workbench.blocked,
        ) {
            let session = self.capture_session(ctx);
            let expected = self.workbench.revision.clone();
            let gate = self.io_gate.clone();
            std::thread::spawn(move || {
                let _guard = gate.lock().unwrap_or_else(|e| e.into_inner());
                if let Err(e) = save_latest(&v, expected, &session) {
                    eprintln!("Could not keep the previous notebook's session: {e}");
                }
            });
        }
        // The old notebook's canvas or table makes way (unless still saving).
        if super::canvas_view::board(ctx).is_some_and(|b| !b.dirty && !b.saving) {
            super::canvas_view::close(ctx);
        }
        if super::table::view(ctx)
            .base
            .as_ref()
            .is_none_or(|b| !b.dirty && !b.saving)
        {
            super::table::store(ctx, Default::default());
        }
        store(ctx, Workbench::default());
        let keep = std::mem::take(&mut self.workbench);
        self.workbench = State {
            app_dir: keep.app_dir,
            app: keep.app,
            present: keep.present,
            app_gate: keep.app_gate,
            on_top_applied: keep.on_top_applied,
            ctx: keep.ctx,
            #[cfg(test)]
            autosave: keep.autosave,
            ..Default::default()
        };
        self.remember_notebook(next.root());
    }

    // ------------------------------------------------------------ the app's own state

    /// At launch: read the app's list of notebooks; with no folder given,
    /// the last notebook reopens if it is still there.
    pub(super) fn launch_notebook(&mut self, given: Option<PathBuf>) -> Option<PathBuf> {
        self.launch_from(crate::session::app_dir(), given)
    }
    /// The same, with the app's state in `dir` (tests use a temporary one).
    pub(super) fn launch_from(
        &mut self,
        dir: Option<PathBuf>,
        given: Option<PathBuf>,
    ) -> Option<PathBuf> {
        self.workbench.app_dir = dir;
        self.load_app_state();
        given.or_else(|| {
            let last = &self.workbench.app.last;
            (!last.is_empty())
                .then(|| PathBuf::from(last))
                .filter(|p| p.is_dir())
        })
    }

    pub(super) fn load_app_state(&mut self) {
        let Some(dir) = self.workbench.app_dir.clone() else {
            return;
        };
        match AppState::read(&dir) {
            Ok(state) => self.workbench.app = state,
            Err(e) => {
                self.notice = Some(format!(
                    "The list of recent notebooks could not be read ({e}); it is left as it is."
                ))
            }
        }
        self.workbench.present = self
            .workbench
            .app
            .recent
            .iter()
            .map(|r| std::path::Path::new(&r.path).is_dir())
            .collect();
    }

    /// Change the app's state here and in its file (in the background).
    pub(super) fn update_app_state(&mut self, change: impl Fn(&mut AppState) + Send + 'static) {
        change(&mut self.workbench.app);
        let Some(dir) = self.workbench.app_dir.clone() else {
            return;
        };
        let gate = self.workbench.app_gate.clone();
        std::thread::spawn(move || {
            let _guard = gate.lock().unwrap_or_else(|e| e.into_inner());
            if let Err(e) = AppState::update(&dir, change) {
                eprintln!("Could not update the list of recent notebooks: {e}");
            }
        });
    }

    fn remember_notebook(&mut self, root: &std::path::Path) {
        let Some(path) = root.to_str().map(str::to_owned) else {
            return;
        };
        let now = now_seconds();
        self.update_app_state(move |s| s.remember(&path, now));
        self.workbench.present = vec![true; self.workbench.app.recent.len()];
    }

    pub(super) fn forget_notebook(&mut self, path: String) {
        if let Some(i) = self
            .workbench
            .app
            .recent
            .iter()
            .position(|r| r.path == path)
        {
            if i < self.workbench.present.len() {
                self.workbench.present.remove(i);
            }
        }
        self.update_app_state(move |s| {
            s.forget(&path);
        });
    }

    /// Shell slice ("Reload app state"): read the session file again.
    pub(super) fn reload_session(&mut self) {
        self.workbench.notebook = None;
    }

    fn apply_on_top(&mut self, ctx: &egui::Context) {
        if !self.workbench.on_top_applied {
            self.workbench.on_top_applied = true;
            if self.workbench.app.always_on_top {
                ctx.send_viewport_cmd_to(
                    egui::ViewportId::ROOT,
                    egui::ViewportCommand::WindowLevel(egui::WindowLevel::AlwaysOnTop),
                );
            }
        }
    }

    /// The opening screen's recent notebooks: Open, Reveal in Finder and
    /// Remove from list. A folder that is gone says so and cannot open.
    pub(super) fn recent_notebooks(&mut self, ui: &mut egui::Ui, free: bool) {
        use super::chrome::{Action, Role};
        if self.workbench.app.recent.is_empty() {
            return;
        }
        ui.separator();
        ui.add_space(8.0);
        ui.label(RichText::new("Recent notebooks").size(14.5).color(ink()));
        ui.add_space(4.0);
        let mut open = None;
        let mut reveal = None;
        let mut forget = None;
        let rows = self.workbench.app.recent.clone();
        for (i, r) in rows.iter().enumerate() {
            let path = PathBuf::from(&r.path);
            let name = path
                .file_name()
                .map_or_else(|| r.path.clone(), |n| n.to_string_lossy().into_owned());
            let present = self.workbench.present.get(i).copied().unwrap_or(true);
            ui.push_id(("recent_notebook", i), |ui| {
                ui.allocate_ui_with_layout(
                    Vec2::new(ui.available_width(), 40.0),
                    egui::Layout::right_to_left(egui::Align::Center),
                    |ui| {
                        let remove =
                            ui.add(Action::new("Remove from list").role(Role::Quiet).small());
                        remove.widget_info(|| {
                            egui::WidgetInfo::labeled(
                                egui::WidgetType::Button,
                                true,
                                format!("Remove {name} from the list"),
                            )
                        });
                        if remove.clicked() {
                            forget = Some(r.path.clone());
                        }
                        let shown = ui.add_enabled(
                            present,
                            Action::new("Reveal in Finder").role(Role::Quiet).small(),
                        );
                        shown.widget_info(|| {
                            egui::WidgetInfo::labeled(
                                egui::WidgetType::Button,
                                present,
                                format!("Reveal {name} in Finder"),
                            )
                        });
                        if shown.clicked() {
                            reveal = Some(path.clone());
                        }
                        let opened = ui.add_enabled(free && present, Action::new("Open").small());
                        opened.widget_info(|| {
                            egui::WidgetInfo::labeled(
                                egui::WidgetType::Button,
                                free && present,
                                format!("Open {name}"),
                            )
                        });
                        if opened.clicked() {
                            open = Some(path.clone());
                        }
                        ui.with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
                            ui.add(
                                egui::Label::new(RichText::new(&name).size(13.5).color(ink()))
                                    .truncate(),
                            );
                            let detail = if present {
                                r.path.clone()
                            } else {
                                format!("Missing: {}", r.path)
                            };
                            ui.add(
                                egui::Label::new(
                                    RichText::new(detail).size(11.5).color(if present {
                                        muted()
                                    } else {
                                        red()
                                    }),
                                )
                                .truncate(),
                            );
                        });
                    },
                );
            });
        }
        let ctx = ui.ctx().clone();
        if let Some(path) = open {
            if self.busy.is_none() {
                if path.is_dir() {
                    if self.dirty() {
                        self.leave = Some(Destination::Folder(path));
                    } else {
                        self.open(&ctx, path, DraftCheckpoint::default());
                    }
                } else {
                    self.load_app_state();
                    self.notice = Some(format!("{} is no longer there.", path.display()));
                }
            }
        }
        if let Some(path) = reveal {
            if let Err(e) = super::open_with::reveal_folder(&ctx, &path) {
                self.notice = Some(format!("Could not show {} in Finder: {e}", path.display()));
            }
        }
        if let Some(path) = forget {
            self.forget_notebook(path);
        }
    }
}

/// The live tab shows what the app now shows. A pinned tab keeps its
/// place: another note (or file) opens in a new tab beside it.
fn follow_app(wb: &mut Workbench, view: View) {
    let focused = wb.focused;
    let Some(live) = wb.live().cloned() else {
        let _ = wb.open(focused, view, true);
        return;
    };
    if live.view == view {
        return;
    }
    if live.pinned
        && live.view.note() != view.note()
        && wb.open(focused, view.clone(), true).is_some()
    {
        return;
    }
    if let Some(t) = wb.live_mut() {
        t.view = view;
    }
}

/// Write the session; if another window wrote it since, keep that file's
/// unknown fields and write this window's layout over it.
fn save_latest(v: &Vault, expected: Option<String>, s: &Session) -> crate::Result<SavedSession> {
    match v.save_session(expected.as_deref(), s) {
        Err(crate::Error::Conflict { .. }) => {
            let current = v.session()?;
            let mut merged = s.clone();
            for (k, value) in current.session.extra {
                merged.extra.entry(k).or_insert(value);
            }
            v.save_session(current.revision.as_deref(), &merged)
        }
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_commands_have_stable_ids() {
        use super::super::hotkeys::command_id;
        let id = |a| command_id(Command::Workbench(a), None, &[], &[], &[]);
        assert_eq!(id(Act::UndoClose), "ReopenClosedTab");
        assert_eq!(id(Act::GoTo(2)), "GoToTab(2)");
        assert_eq!(id(Act::GoTo(9)), "GoToLastTab");
        assert_eq!(id(Act::Focus(Direction::Left)), "FocusPaneLeft");
        assert_eq!(id(Act::Focus(Direction::Down)), "FocusPaneDown");
        assert_eq!(id(Act::Split(Axis::Column)), "SplitPaneDown");
        assert_eq!(id(Act::OpenInWindow), "OpenInNewWindow");
        // Every palette entry has its own id, and the shortcuts read as chords.
        let all: Vec<Act> = [
            Act::UndoClose,
            Act::Close,
            Act::CloseOthers,
            Act::CloseRight,
            Act::CloseAll,
            Act::Pin,
            Act::Duplicate,
            Act::Split(Axis::Row),
            Act::Split(Axis::Column),
            Act::OpenRight,
            Act::ClosePane,
            Act::Link,
            Act::LinkedGraph,
            Act::LinkedOutline,
            Act::MoveToWindow,
            Act::OpenInWindow,
            Act::OnTop,
            Act::Trail,
            Act::SearchTab,
            Act::CopyPath,
            Act::Reveal,
            Act::Bookmark,
        ]
        .into_iter()
        .chain((1..=9).map(Act::GoTo))
        .chain(
            [
                Direction::Left,
                Direction::Right,
                Direction::Up,
                Direction::Down,
            ]
            .map(Act::Focus),
        )
        .collect();
        let ids: std::collections::BTreeSet<String> = all.iter().map(|a| id(*a)).collect();
        assert_eq!(ids.len(), all.len());
        // None collides with an older command's id.
        for older in ["SplitRight", "NewTab", "CloseTab", "CloseSplit"] {
            assert!(!ids.contains(older), "{older}");
        }
        for (text, ctrl, cmd) in [
            ("⌃2", true, false),
            ("⌃9", true, false),
            ("⇧⌘T", false, true),
        ] {
            let chord = super::super::hotkeys::Chord::parse(text).unwrap();
            assert_eq!((chord.ctrl, chord.cmd), (ctrl, cmd), "{text}");
        }
        let left = super::super::hotkeys::Chord::parse("⌃⌘Left").unwrap();
        assert!(left.ctrl && left.cmd && left.key == egui::Key::ArrowLeft);
        assert_eq!(left.label(), "⌃⌘←");
    }
}
