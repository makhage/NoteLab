//! Native writing surface. File I/O and index construction stay off the render thread.
use crate::{
    editing::{DraftCheckpoint, EditBuffer},
    graph::Note,
    startup::{NotebookParent, NotebookSpec},
    storage::{RecoveryDraft, ScanCache},
    ContextBundle, Policy, RetrievalBudget, Snapshot, Vault,
};
use eframe::egui::{self, Color32, RichText, Vec2};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::PathBuf,
    sync::{
        atomic::{AtomicU64, Ordering},
        mpsc, Arc, Mutex,
    },
    time::{Duration, Instant},
};
#[path = "desktop_creation.rs"]
mod creation;
#[path = "graph_layout.rs"]
mod graph_layout;
#[path = "desktop_graph.rs"]
mod graph_view;
#[path = "desktop_history.rs"]
mod history_view;
// Pictures, attached files and the attachments list (images slice).
#[path = "desktop_attachments.rs"]
mod attachments;
#[path = "desktop_images.rs"]
mod images;
#[path = "desktop_link_editor.rs"]
mod link_editor;
// Links slice: link settings, suggestions, following and renames.
#[path = "desktop_links.rs"]
mod links_view;
#[cfg(target_os = "macos")]
#[path = "desktop_macos.rs"]
mod macos;
// Appshell slice: the app icon, and the translucent window.
#[path = "desktop_app_icon.rs"]
mod app_icon;
#[path = "desktop_appshell.rs"]
mod appshell;
pub use appshell::main_window;
#[path = "desktop_pins.rs"]
mod pins_view;
#[path = "desktop_preferences.rs"]
mod preferences;
#[path = "desktop_read_viewport.rs"]
mod read_viewport;
#[path = "desktop_reader.rs"]
mod reader;
#[cfg(test)]
#[path = "desktop_reader_profile.rs"]
mod reader_profile;
#[path = "desktop_startup.rs"]
mod startup_view;
#[path = "desktop_trail.rs"]
mod trail;
#[path = "desktop_views.rs"]
mod views;
#[cfg(test)]
#[path = "desktop_write_profile.rs"]
mod write_profile;
use graph_view::GraphCanvas;
use history_view::HistoryView;
use preferences::{GraphSession, PinSession};
use reader::ReadBlock;
use startup_view::NewNotebook;
// Bases: filters, formulas, cards, `.base` files (depth slice).
#[path = "desktop_bases.rs"]
mod bases_view;
#[path = "desktop_bookmarks.rs"]
mod bookmarks_view;
#[path = "desktop_canvas.rs"]
mod canvas_view;
#[path = "desktop_chrome.rs"]
mod chrome;
#[path = "desktop_daily.rs"]
mod daily;
#[path = "desktop_export.rs"]
mod export;
#[path = "desktop_file_ops.rs"]
mod file_ops;
// Files slice: the file tree, file management and the notebook trash.
#[path = "desktop_files.rs"]
mod files_view;
#[path = "desktop_find.rs"]
mod find;
#[path = "desktop_fonts.rs"]
mod fonts;
#[path = "desktop_format.rs"]
mod format;
#[cfg(test)]
#[path = "desktop_heading_navigation_tests.rs"]
mod heading_navigation_tests;
#[cfg(test)]
#[path = "desktop_link_tests.rs"]
mod link_tests;
#[path = "desktop_markdown_style.rs"]
mod markdown_style;
#[path = "desktop_math.rs"]
mod math;
#[path = "desktop_mentions.rs"]
mod mentions_view;
#[path = "desktop_multi.rs"]
mod multi;
#[path = "desktop_palette.rs"]
mod palette;
#[path = "desktop_preview.rs"]
mod preview;
#[path = "desktop_properties.rs"]
mod properties;
// Search slice: the ⌘K query language (operators, snippets, help).
#[path = "desktop_search.rs"]
mod search;
#[path = "desktop_slash.rs"]
mod slash;
#[path = "desktop_spell.rs"]
mod spell;
#[path = "desktop_split.rs"]
mod split;
#[path = "desktop_table.rs"]
mod table;
#[path = "desktop_tabs.rs"]
mod tabs;
#[path = "desktop_tag_complete.rs"]
mod tag_complete;
#[path = "desktop_tags.rs"]
mod tags_view;
#[path = "desktop_theme.rs"]
mod theme;
#[path = "desktop_workspaces.rs"]
mod workspaces_view;
// Slides slice: presenting a note, and folding in the Write view.
#[path = "desktop_slides.rs"]
mod slides;
#[path = "desktop_write_folds.rs"]
mod write_folds;
// Preview slice: pictures, tables, embeds, math and more drawn while writing.
#[path = "desktop_live_widgets.rs"]
mod live_widgets;
// Settings slice: the Settings dialog and store, custom shortcuts, opening
// attachments in their own app, and pasting pictures.
#[path = "desktop_hotkeys.rs"]
mod hotkeys;
#[path = "desktop_open_with.rs"]
mod open_with;
#[path = "desktop_paste.rs"]
mod paste;
#[path = "desktop_settings.rs"]
mod settings_view;
// Workflow slice: templates, unique notes, composer, recovery, palette pins,
// workspaces manager; canvas and Bases follow-ups hook in through it.
#[path = "desktop_workflow.rs"]
mod workflow_view;
// Session slice: tabs that hold any view, panes, second windows and
// session restore.
#[path = "desktop_panes.rs"]
mod panes;
#[path = "desktop_windows.rs"]
mod windows;
#[path = "desktop_workbench.rs"]
mod workbench_view;
// Editing slice: editor menu, table editing, HTML paste, coloured
// highlights, gutter and writing settings.
#[path = "desktop_editing.rs"]
mod editing;
#[path = "desktop_editor_menu.rs"]
mod editor_menu;
// Shell slice: the menu bar, notelab:// links, outside files, help,
// settings search, features, theme files and notebook management.
#[path = "desktop_highlight.rs"]
mod highlight;
#[path = "desktop_html_md.rs"]
mod html_md;
#[path = "desktop_shell.rs"]
mod shell_view;
#[path = "desktop_table_edit.rs"]
mod table_edit;
// Panes slice: navigation panes in tabs and sidebars, page previews,
// sidebar views, switcher additions and graph extras.
#[path = "desktop_nav.rs"]
mod nav;
// Render slice: code colours, diagrams, the HTML subset, more pictures and
// media, task boxes, the inline title, status counts and the header.
#[path = "desktop_mermaid.rs"]
mod mermaid;
#[path = "desktop_render.rs"]
mod render;
#[path = "desktop_syntax.rs"]
mod syntax;
// PDF slice: native PDF export (writer, fonts, layout and its dialog).
#[path = "desktop_pdf.rs"]
mod pdf_export;
// Vim slice: Vim key bindings in the Write view (engine in `vim.rs`).
#[path = "desktop_vim.rs"]
mod vim_view;
// Media slice: animations, ImageIO pictures, PDF pages and viewer, sound
// and video players (macOS frameworks, no new crates).
#[path = "desktop_media.rs"]
mod media;
// Toolbar slice: the editing toolbar, its text changes, and the coloured
// and aligned HTML forms it writes.
#[path = "desktop_editing_toolbar.rs"]
mod editing_toolbar;
#[path = "desktop_html_style.rs"]
mod html_style;
#[path = "desktop_toolbar_edit.rs"]
mod toolbar_edit;
use theme::*;
/// How a failed save is announced; a later successful save retires it.
const SAVE_FAILED: &str = "Writing kept in the editor. Save failed";
#[derive(Clone, Copy, Debug, PartialEq)]
enum Mode {
    Write,
    Read,
    Map,
}
#[derive(Clone)]
enum Destination {
    Quit,
    Folder(PathBuf),
    Create(NotebookSpec),
}
struct NewNote {
    key: String,
    edit_epoch: u64,
    path: String,
    text: Option<String>,
    copy_of: Option<String>,
    draft: Option<RecoveryCopy>,
    error: Option<String>,
    link: Option<link_editor::CreateLinkToken>,
}
#[derive(Clone)]
struct RecoveryCopy {
    key: String,
    text_revision: String,
}
impl From<&RecoveryDraft> for RecoveryCopy {
    fn from(draft: &RecoveryDraft) -> Self {
        Self {
            key: draft.key.clone(),
            text_revision: crate::revision(&draft.text),
        }
    }
}
#[derive(Default)]
struct DraftCleanup {
    removed: BTreeSet<String>,
    warnings: Vec<String>,
}
impl DraftCleanup {
    fn remove(&mut self, vault: &Vault, draft: RecoveryCopy) {
        match vault.remove_draft(&draft.key, &draft.text_revision) {
            Ok(()) => {
                self.removed.insert(draft.key);
            }
            Err(e) => self.warnings.push(format!("A recovery copy remains: {e}")),
        }
    }
    fn warning(&self) -> Option<String> {
        (!self.warnings.is_empty()).then(|| self.warnings.join("\n"))
    }
}
#[derive(Clone)]
struct SearchRow {
    id: String,
    title: String,
    path: String,
    excerpt: String,
    /// Search slice: matches in the note and its highlighted lines.
    count: usize,
    snippets: Vec<crate::query::Snippet>,
}
enum AppEvent {
    Opened {
        result: crate::Result<(
            Vault,
            Snapshot,
            Vec<RecoveryDraft>,
            Option<String>,
            GraphSession,
            PinSession,
        )>,
        protected: DraftCheckpoint,
        creation: Option<NotebookSpec>,
    },
    ParentChecked(crate::Result<NotebookParent>),
    PreferencesSaved(preferences::WriteReceipt),
    PinsSaved(preferences::PinWriteReceipt),
    History(history_view::HistoryEvent),
    Refreshed {
        generation: u64,
        result: RefreshResult,
    },
    Saved {
        id: String,
        result: crate::Result<(Note, Snapshot)>,
        cleanup: DraftCleanup,
    },
    Created {
        request: creation::CreationRequest,
        result: crate::Result<(Note, Snapshot)>,
        copy_of: Option<String>,
        cleanup: DraftCleanup,
    },
    DraftsFlushed {
        destination: Destination,
        protected: DraftCheckpoint,
        result: crate::Result<()>,
    },
    Evidence(crate::Result<ContextBundle>),
    FileOp(file_ops::Outcome),
    /// Links slice: a heading rename finished.
    Links(links_view::Done),
    /// Workflow slice: background results.
    Workflow(workflow_view::Event),
    /// Panes slice: background results.
    Panes(nav::Done),
    /// Shell slice: background results.
    Shell(shell_view::Done),
}
enum RefreshResult {
    Completed(crate::Result<Option<Arc<Snapshot>>>),
    Superseded,
}
/// Reports a refresh worker's end to the window exactly once. If the worker
/// unwinds (a panic in the scan) before reporting, dropping this reports a
/// failed check, so the window stops waiting and checks again at the slow pace.
struct RefreshReport {
    tx: mpsc::Sender<AppEvent>,
    ctx: egui::Context,
    generation: u64,
    sent: bool,
}
impl RefreshReport {
    fn send(&mut self, result: RefreshResult) {
        self.sent = true;
        let _ = self.tx.send(AppEvent::Refreshed {
            generation: self.generation,
            result,
        });
        self.ctx.request_repaint();
    }
}
impl Drop for RefreshReport {
    fn drop(&mut self) {
        if !self.sent {
            self.send(RefreshResult::Completed(Err(crate::Error::Invalid(
                "the check for outside changes stopped unexpectedly".into(),
            ))));
        }
    }
}
/// A notebook is checked for outside changes this long after the last check,
/// while the app is otherwise idle.
const REFRESH_AFTER: Duration = Duration::from_secs(3);
/// Every this many checks, every note is read again in full instead of
/// trusting file stamps (a backstop for file systems with unusual stamps).
const FULL_REFRESH_EVERY: u64 = 20;
/// The quick wake-up while something is under way; idle windows sleep until
/// the next check instead of redrawing four times a second.
const BUSY_TICK: Duration = Duration::from_millis(250);
/// How often a quiet watcher looks at whether it has been replaced.
const WATCH_SLICE: Duration = Duration::from_secs(1);
/// The longest a window with a quiet watcher sleeps between frames.
const QUIET_WAKE: Duration = Duration::from_secs(600);
/// With no input for [`ACTIVE_FOR`], the window wakes for a check this often;
/// any input still starts a check once [`REFRESH_AFTER`] has passed.
const IDLE_REFRESH_AFTER: Duration = Duration::from_secs(15);
/// How long after the last input the quick wake-up continues, so short
/// timers that follow typing or clicks (saves, settings) are served on time.
const ACTIVE_FOR: Duration = Duration::from_secs(5);
pub struct NoteLabApp {
    vault: Option<Vault>,
    snapshot: Option<Arc<Snapshot>>,
    buffers: BTreeMap<String, EditBuffer>,
    current: Option<String>,
    selection_epoch: u64,
    notebook_epoch: u64,
    creation_inflight: Option<String>,
    created_link: Option<(link_editor::CreateLinkToken, String, String, Option<String>)>,
    editor_activity: u64,
    trail: trail::Trail,
    navigation_reveal: bool,
    connection_pages: [usize; 2],
    session: String,
    tx: mpsc::Sender<AppEvent>,
    rx: mpsc::Receiver<AppEvent>,
    busy: Option<String>,
    /// Only foreground operations own busy. Refresh never disables editing controls.
    refresh_inflight: Option<u64>,
    /// The in-flight check is a quiet watcher: it repeats the check itself
    /// while the window is idle, so no frame is drawn for a check that finds
    /// nothing.
    refresh_watching: bool,
    /// The last check ended in an error.
    refresh_failed: bool,
    /// How long a quiet watcher waits between checks.
    watch_every: Duration,
    /// Tests: make the next refresh worker panic inside its check.
    #[cfg(test)]
    panic_in_check: bool,
    worker_generation: Arc<AtomicU64>,
    /// Serializes this app's workers without blocking the render thread. External
    /// processes remain coordinated by the storage layer's advisory vault lock.
    io_gate: Arc<Mutex<()>>,
    mode: Mode,
    focus: bool,
    last_edit: Instant,
    last_refresh: Instant,
    /// The last frame with input (keys, pointer, files dragged in).
    last_input: Instant,
    /// File stamps kept between checks, for the notebook at this root, so a
    /// check re-reads only notes that changed.
    scan_cache: Arc<Mutex<(PathBuf, ScanCache)>>,
    /// Checks started, to read everything in full every [`FULL_REFRESH_EVERY`].
    refreshes: u64,
    /// Tests only: a frozen "now" for the idle autosave/refresh clocks.
    #[cfg(test)]
    frozen_now: Option<Instant>,
    notice: Option<String>,
    search_open: bool,
    search_focus: bool,
    query: String,
    search_rows: Vec<SearchRow>,
    search_revision: String,
    search_state: search::SearchState,
    new_note: Option<NewNote>,
    new_focus: bool,
    editor_focus: bool,
    link_editor: link_editor::LinkEditor,
    /// Links slice: its dialogs.
    links: links_view::LinksState,
    leave: Option<Destination>,
    leave_after_saves: Option<Destination>,
    allow_close: bool,
    reload_note: Option<String>,
    drafts: Vec<RecoveryDraft>,
    recovery_open: bool,
    recovered_drafts: BTreeMap<String, RecoveryCopy>,
    evidence: Option<ContextBundle>,
    evidence_query: String,
    reader_cache: Option<(String, Vec<ReadBlock>)>,
    read_viewport: read_viewport::ReadViewport,
    reader_jump: Option<reader::PendingReadJump>,
    excerpt_cache: reader::ExcerptCache,
    graph_canvas: GraphCanvas,
    new_notebook: Option<NewNotebook>,
    graph_preferences: Option<GraphSession>,
    pin_session: Option<PinSession>,
    pin_manager: bool,
    history: Option<HistoryView>,
    /// Settings slice: this notebook's settings.
    notebook_settings: settings_view::Store,
    /// Workflow slice: palette history, history tidying, its dialogs.
    workflow: workflow_view::State,
    /// Session slice: tabs, panes, windows and the session file.
    workbench: workbench_view::State,
    /// Panes slice: navigation panes and sidebars.
    nav: nav::State,
    /// Shell slice: menu bar, links, outside files, help and appearance.
    shell: shell_view::State,
    /// Toolbar slice: the editing toolbar.
    editing_toolbar: editing_toolbar::State,
    /// Appshell slice: the translucent window.
    appshell: appshell::State,
}
impl NoteLabApp {
    pub fn new(cc: &eframe::CreationContext<'_>, path: Option<PathBuf>) -> Self {
        #[cfg(target_os = "macos")]
        macos::guard_menu_quit();
        let ctx = &cc.egui_ctx;
        Self::configure_style(ctx);
        let mut app = Self::empty();
        // Appshell slice: whether the window opened transparent.
        app.appshell.opened_glass = appshell::launched_glass();
        // Shell slice: the menu bar, link and file handlers, GPU details.
        app.install_shell(cc);
        // Session slice: with no folder given, the last notebook reopens.
        let path = app.launch_notebook(path);
        if let Some(path) = path {
            app.open(ctx, path, DraftCheckpoint::default());
        }
        app
    }
    fn configure_style(ctx: &egui::Context) {
        ctx.set_fonts(fonts::definitions());
        // Follow the macOS appearance. When the system appearance is unknown
        // (headless checks), use light, so tests stay deterministic.
        ctx.options_mut(|o| o.fallback_theme = egui::Theme::Light);
        for appearance in [egui::Theme::Light, egui::Theme::Dark] {
            theme::set_dark(appearance == egui::Theme::Dark);
            let mut style = (*ctx.style_of(appearance)).clone();
            theme::apply(&mut style);
            ctx.set_style_of(appearance, style);
        }
        theme::set_dark(ctx.theme() == egui::Theme::Dark);
    }
    fn empty() -> Self {
        let (tx, rx) = mpsc::channel();
        Self {
            vault: None,
            snapshot: None,
            buffers: BTreeMap::new(),
            current: None,
            selection_epoch: 0,
            notebook_epoch: 0,
            creation_inflight: None,
            created_link: None,
            editor_activity: 0,
            trail: Default::default(),
            navigation_reveal: false,
            connection_pages: [0; 2],
            session: uuid::Uuid::new_v4().to_string(),
            tx,
            rx,
            busy: None,
            refresh_inflight: None,
            refresh_watching: false,
            refresh_failed: false,
            watch_every: IDLE_REFRESH_AFTER,
            #[cfg(test)]
            panic_in_check: false,
            worker_generation: Arc::new(AtomicU64::new(0)),
            io_gate: Arc::new(Mutex::new(())),
            mode: Mode::Read,
            focus: false,
            last_edit: Instant::now(),
            last_refresh: Instant::now(),
            last_input: Instant::now(),
            scan_cache: Arc::new(Mutex::new((PathBuf::new(), ScanCache::default()))),
            refreshes: 0,
            #[cfg(test)]
            frozen_now: None,
            notice: None,
            search_open: false,
            search_focus: false,
            query: String::new(),
            search_rows: vec![],
            search_revision: String::new(),
            search_state: Default::default(),
            new_note: None,
            new_focus: false,
            editor_focus: false,
            link_editor: Default::default(),
            links: Default::default(),
            leave: None,
            leave_after_saves: None,
            allow_close: false,
            reload_note: None,
            drafts: vec![],
            recovery_open: false,
            recovered_drafts: BTreeMap::new(),
            evidence: None,
            evidence_query: String::new(),
            reader_cache: None,
            read_viewport: Default::default(),
            reader_jump: None,
            excerpt_cache: reader::ExcerptCache::default(),
            graph_canvas: GraphCanvas::default(),
            new_notebook: None,
            graph_preferences: None,
            pin_session: None,
            pin_manager: false,
            history: None,
            notebook_settings: Default::default(),
            workflow: Default::default(),
            workbench: Default::default(),
            nav: Default::default(),
            shell: Default::default(),
            editing_toolbar: Default::default(),
            appshell: Default::default(),
        }
    }
    fn job(
        &mut self,
        ctx: &egui::Context,
        label: &str,
        f: impl FnOnce() -> AppEvent + Send + 'static,
    ) {
        // A refresh captured before this operation cannot publish after it begins,
        // including when the operation later fails or opens a different notebook.
        self.worker_generation.fetch_add(1, Ordering::SeqCst);
        self.busy = Some(label.into());
        let tx = self.tx.clone();
        let ctx = ctx.clone();
        let gate = self.io_gate.clone();
        std::thread::spawn(move || {
            let event = {
                // The gate owns no mutable state; recovering poison only restores
                // serialization. Each storage operation still validates its data.
                let _guard = gate.lock().unwrap_or_else(|e| e.into_inner());
                f()
            };
            let _ = tx.send(event);
            ctx.request_repaint();
        });
    }
    fn open(&mut self, ctx: &egui::Context, path: PathBuf, protected: DraftCheckpoint) {
        let preferences = self.preference_request();
        let pins = self.pin_request();
        let tx = self.tx.clone();
        self.job(ctx, "Opening notebook", move || AppEvent::Opened {
            result: (|| {
                let preference_warning = preferences.and_then(|request| request.flush(&tx));
                let pin_warning = pins.and_then(|request| request.flush(&tx));
                let v = Vault::open(path)?;
                let s = v.snapshot()?;
                let (d, w) = match v.recovery_drafts() {
                    Ok(d) => (d, None),
                    Err(e) => (
                        vec![],
                        Some(format!("Recovery drafts could not be loaded: {e}")),
                    ),
                };
                let settings = GraphSession::load(&v);
                let pins = PinSession::load(&v);
                let warnings: Vec<_> = [
                    preference_warning,
                    pin_warning,
                    w,
                    settings.error.clone(),
                    pins.error.clone(),
                ]
                .into_iter()
                .flatten()
                .collect();
                let warning = (!warnings.is_empty()).then(|| warnings.join("\n"));
                Ok((v, s, d, warning, settings, pins))
            })(),
            protected,
            creation: None,
        });
    }
    fn select(&mut self, id: &str) {
        let before = self.current.clone();
        self.visit(id, false);
        // Settings slice: notes open in the chosen view.
        self.open_in_default_view(before.as_deref());
    }
    fn select_untracked(&mut self, id: &str) {
        self.reader_jump = None;
        self.link_editor = Default::default();
        self.trail.restore = None;
        if let Some(n) = self.snapshot.as_ref().and_then(|s| s.note(id).ok()) {
            self.buffers
                .entry(id.into())
                .or_insert_with(|| EditBuffer::from_note(n));
        }
        if self.can_visit(id) {
            self.selection_epoch = self.selection_epoch.wrapping_add(1);
            self.current = Some(id.into());
            self.navigation_reveal = true;
            self.connection_pages = [0; 2];
            self.reader_cache = None;
        }
    }
    fn apply_snapshot(&mut self, s: Snapshot) {
        self.apply_shared_snapshot(Arc::new(s));
    }
    fn apply_shared_snapshot(&mut self, s: Arc<Snapshot>) {
        self.excerpt_cache.clear();
        for (id, b) in &mut self.buffers {
            let before = (self.current.as_ref() == Some(id))
                .then(|| (b.path.clone(), b.base_revision.clone(), b.conflict));
            b.observe(s.note(id).ok());
            if before.is_some_and(|old| {
                old.0 != b.path || old.1 != b.base_revision || old.2 != b.conflict
            }) {
                self.editor_activity = self.editor_activity.wrapping_add(1);
            }
        }
        self.snapshot = Some(s);
        self.connection_pages = [0; 2];
        self.last_refresh = Instant::now();
        self.search_revision.clear();
    }
    fn dirty(&self) -> bool {
        self.buffers.values().any(EditBuffer::dirty)
    }
    fn keep_exit_drafts(&self) -> crate::Result<()> {
        let Some(vault) = &self.vault else {
            return Ok(());
        };
        for buffer in self.buffers.values().filter(|b| b.dirty()) {
            // OS termination may bypass a window-close request. Finish a durable
            // recovery copy synchronously; allow an in-flight worker to release
            // the vault lock. Never write the canonical note from this fallback.
            let deadline = Instant::now() + Duration::from_secs(5);
            loop {
                match vault.save_draft(
                    &self.session,
                    &buffer.note_id,
                    &buffer.base_revision,
                    &buffer.text,
                ) {
                    Err(crate::Error::Busy) if Instant::now() < deadline => {
                        std::thread::sleep(Duration::from_millis(20));
                    }
                    result => {
                        result?;
                        break;
                    }
                }
            }
        }
        Ok(())
    }
    fn destination(&mut self, ctx: &egui::Context, d: Destination, protected: DraftCheckpoint) {
        match d {
            Destination::Quit => {
                self.allow_close = true;
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
            Destination::Folder(path) => self.open(ctx, path, protected),
            Destination::Create(spec) => self.create_notebook(ctx, spec, protected),
        }
    }
    fn save(&mut self, ctx: &egui::Context, id: String) {
        if self.busy.is_some() {
            return;
        }
        let Some(v) = self.vault.clone() else {
            return;
        };
        let Some(b) = self.buffers.get(&id) else {
            return;
        };
        if !b.dirty() {
            return;
        }
        let buffer = b.clone();
        let session = self.session.clone();
        let recovered = self.recovered_drafts.get(&id).cloned();
        self.job(ctx, "Saving", move || {
            save_buffer(&v, &session, &buffer, recovered)
        });
    }
    /// Nothing is happening in this window: no job, unsaved or saving
    /// writing, or file work, and no input for [`ACTIVE_FOR`].
    fn quiet(&self) -> bool {
        !self.working() && self.idle_since(self.last_input) >= ACTIVE_FOR
    }
    /// Something is under way that needs the quick wake-up.
    fn working(&self) -> bool {
        self.busy.is_some()
            || self.leave_after_saves.is_some()
            || self.buffers.values().any(EditBuffer::dirty)
            || self.shell.files.pending()
    }
    /// A check for outside changes is running (not the quiet watcher).
    fn checking(&self) -> bool {
        self.refresh_inflight.is_some() && !self.refresh_watching
    }
    fn refresh(&mut self, ctx: &egui::Context) {
        if self.busy.is_some() || self.allow_close {
            return;
        }
        if self.refresh_inflight.is_some() {
            // A quiet watcher keeps checking by itself; once the window is in
            // use again it yields to the ordinary check below.
            if !self.refresh_watching || self.quiet() {
                return;
            }
            self.worker_generation.fetch_add(1, Ordering::SeqCst);
            self.refresh_inflight = None;
            self.refresh_watching = false;
        }
        if let Some(v) = self.vault.clone() {
            let previous = self.snapshot.clone();
            // Only a window nobody is using hands the checks to a watcher.
            let watch = previous.is_some() && self.quiet();
            let generations = self.worker_generation.clone();
            let generation = generations.fetch_add(1, Ordering::SeqCst) + 1;
            self.refresh_inflight = Some(generation);
            self.refresh_watching = watch;
            self.refreshes += 1;
            let checks = self.refreshes;
            let every = self.watch_every;
            let scan = self.scan_cache.clone();
            let gate = self.io_gate.clone();
            let tx = self.tx.clone();
            let ctx = ctx.clone();
            #[cfg(test)]
            let panic_in_check = self.panic_in_check;
            std::thread::spawn(move || {
                // If the check panics, still tell the window: otherwise the
                // check would stay "running" for good and none would follow.
                let mut report = RefreshReport {
                    tx,
                    ctx,
                    generation,
                    sent: false,
                };
                let check = |checks: u64| {
                    let _guard = gate.lock().unwrap_or_else(|e| e.into_inner());
                    #[cfg(test)]
                    if panic_in_check {
                        panic!("injected refresh panic");
                    }
                    if generations.load(Ordering::SeqCst) != generation {
                        return RefreshResult::Superseded;
                    }
                    let result = match &previous {
                        Some(s) => refresh_against(&v, &scan, s, checks % FULL_REFRESH_EVERY == 0),
                        None => v.snapshot().map(|s| Some(Arc::new(s))),
                    };
                    if generations.load(Ordering::SeqCst) == generation {
                        RefreshResult::Completed(result)
                    } else {
                        // Drop a superseded large snapshot on the worker too.
                        RefreshResult::Superseded
                    }
                };
                let mut checks = checks;
                let mut result = check(checks);
                // Nothing changed and nobody is looking: wait and check again
                // here. The window is only woken for a change, an error, or
                // when something else takes over (a newer generation).
                while watch && matches!(result, RefreshResult::Completed(Ok(None))) {
                    let mut waited = Duration::ZERO;
                    let slice = WATCH_SLICE.min(every);
                    while waited < every && generations.load(Ordering::SeqCst) == generation {
                        std::thread::sleep(slice);
                        waited += slice;
                    }
                    checks += 1;
                    result = check(checks);
                }
                report.send(result);
            });
        }
    }
    fn flush_drafts(&mut self, ctx: &egui::Context, destination: Destination) {
        let Some(v) = self.vault.clone() else {
            self.destination(ctx, destination, DraftCheckpoint::default());
            return;
        };
        let drafts: Vec<_> = self
            .buffers
            .values()
            .filter(|b| b.dirty())
            .cloned()
            .collect();
        let session = self.session.clone();
        let protected = DraftCheckpoint::capture(drafts.iter());
        self.job(ctx, "Keeping recovery drafts", move || {
            let result = (|| {
                for b in drafts {
                    v.save_draft(&session, &b.note_id, &b.base_revision, &b.text)?;
                }
                Ok(())
            })();
            AppEvent::DraftsFlushed {
                destination,
                protected,
                result,
            }
        });
    }
    /// Wall-clock time since `since`, for the idle autosave and refresh.
    /// Tests can freeze "now" so a slow machine cannot fire them mid-step.
    fn idle_since(&self, since: Instant) -> Duration {
        #[cfg(test)]
        if let Some(now) = self.frozen_now {
            return now.saturating_duration_since(since);
        }
        since.elapsed()
    }
    fn poll(&mut self, ctx: &egui::Context) {
        // Work started by an event is handled on a later frame. This also gives the
        // editor a consistent point to check writing between a draft flush and open.
        let events: Vec<_> = self.rx.try_iter().collect();
        for event in events {
            if let AppEvent::PreferencesSaved(receipt) = event {
                self.preferences_saved(receipt);
                continue;
            }
            if let AppEvent::PinsSaved(receipt) = event {
                self.pins_saved(receipt);
                continue;
            }
            if let AppEvent::Refreshed { generation, result } = event {
                if self.refresh_inflight != Some(generation) {
                    continue;
                }
                self.refresh_inflight = None;
                self.refresh_watching = false;
                // The UI must recheck: a foreground request can begin after the
                // worker's final generation check but before this event is read.
                if self.worker_generation.load(Ordering::SeqCst) != generation
                    || self.busy.is_some()
                    || self.allow_close
                {
                    continue;
                }
                self.last_refresh = Instant::now();
                self.refresh_failed = matches!(result, RefreshResult::Completed(Err(_)));
                match result {
                    RefreshResult::Completed(Ok(Some(s))) => self.apply_shared_snapshot(s),
                    RefreshResult::Completed(Ok(None)) | RefreshResult::Superseded => {}
                    RefreshResult::Completed(Err(e)) => {
                        self.notice = Some(format!("Could not refresh notes: {e}"));
                    }
                }
                continue;
            }
            if let AppEvent::Created { request, .. } = &event {
                if !self.accept_creation(request) {
                    continue;
                }
                self.creation_inflight = None;
            }
            self.busy = None;
            match event {
                AppEvent::Opened {
                    result: Ok((v, s, drafts, warning, settings, pins)),
                    protected,
                    creation,
                } => {
                    if !protected.covers(self.buffers.values()) {
                        self.notice = Some(if creation.is_some() {
                            format!("Created notebook at {}. Your current notebook remains open because writing changed during setup. Save or keep recovery drafts, then open the new folder.", v.root().display())
                        } else {
                            "Notebook kept open: your writing changed while the next folder was opening. Save or keep recovery drafts before switching.".into()
                        });
                        continue;
                    }
                    // Session slice: keep the closing notebook's session.
                    self.session_switching(ctx, &v);
                    let first = s
                        .notes
                        .iter()
                        .find(|n| n.path == "Welcome.md")
                        .or(s.notes.first())
                        .map(|n| n.id.clone());
                    self.buffers.clear();
                    self.notebook_epoch = self.notebook_epoch.wrapping_add(1);
                    self.creation_inflight = None;
                    self.recovered_drafts.clear();
                    self.current = None;
                    self.trail = Default::default();
                    self.reader_jump = None;
                    self.reader_cache = None;
                    self.evidence = None;
                    self.history = None;
                    self.drafts = drafts
                        .into_iter()
                        .filter(|d| s.note(&d.note_id).map(|n| n.text != d.text).unwrap_or(true))
                        .collect();
                    self.recovery_open = !self.drafts.is_empty();
                    self.notice = warning;
                    self.new_notebook = None;
                    self.graph_canvas = GraphCanvas::from_preferences(settings.settings());
                    self.graph_preferences = Some(settings);
                    self.pin_session = Some(pins);
                    self.pin_manager = false;
                    self.vault = Some(v);
                    self.apply_snapshot(s);
                    if let Some(id) = first {
                        self.select(&id);
                    }
                    self.mode = Mode::Read;
                }
                AppEvent::Opened {
                    result: Err(e),
                    creation,
                    ..
                } => {
                    if let Some(spec) = creation {
                        self.new_notebook = Some(NewNotebook::from_spec(spec, e.to_string()));
                    } else {
                        self.notice = Some(format!("Could not open notebook: {e}"));
                    }
                }
                AppEvent::ParentChecked(result) => {
                    if let Some(form) = &mut self.new_notebook {
                        match result {
                            Ok(parent) => {
                                form.parent = Some(parent);
                                form.error = None;
                            }
                            Err(error) => {
                                form.parent = None;
                                form.error = Some(format!("Choose the location again: {error}"));
                            }
                        }
                    }
                }
                AppEvent::Refreshed { .. } => unreachable!("Refresh events handled above"),
                AppEvent::PreferencesSaved(_) | AppEvent::PinsSaved(_) => {
                    unreachable!("Preference events handled above")
                }
                AppEvent::History(event) => self.history_event(event),
                // Workflow slice.
                AppEvent::Workflow(event) => self.workflow_event(ctx, event),
                AppEvent::Saved {
                    id,
                    result,
                    cleanup,
                } => match result {
                    Ok((n, s)) => {
                        if let Some(b) = self.buffers.get_mut(&id) {
                            b.saved(&n);
                        }
                        self.apply_cleanup(&cleanup);
                        self.apply_snapshot(s);
                        // A successful save retires an earlier save failure,
                        // but never hides an unrelated notice (for example a
                        // Create-and-link outcome that an autosave follows).
                        match cleanup.warning() {
                            Some(warning) => self.notice = Some(warning),
                            None if self
                                .notice
                                .as_deref()
                                .is_some_and(|n| n.starts_with(SAVE_FAILED)) =>
                            {
                                self.notice = None;
                            }
                            None => {}
                        }
                    }
                    Err(e) => {
                        if let Some(b) = self.buffers.get_mut(&id) {
                            b.conflict = matches!(
                                e,
                                crate::Error::Conflict { .. } | crate::Error::Missing(_)
                            );
                            b.error = Some(e.to_string());
                        }
                        self.notice = Some(format!("{SAVE_FAILED}: {e}"));
                        self.leave_after_saves = None;
                    }
                },
                AppEvent::Created {
                    request,
                    result,
                    copy_of,
                    cleanup,
                } => self.creation_finished(request, result, copy_of, cleanup),
                AppEvent::DraftsFlushed {
                    destination,
                    protected,
                    result,
                } => match result {
                    Ok(()) => {
                        if protected.covers(self.buffers.values()) {
                            self.destination(ctx, destination, protected);
                        } else {
                            self.notice = Some("Your newer writing is still open. It changed while recovery drafts were being saved; choose save or keep drafts again before leaving.".into());
                        }
                    }
                    Err(e) => {
                        self.notice = Some(format!(
                            "Could not keep recovery drafts. Your writing is still open: {e}"
                        ))
                    }
                },
                AppEvent::Evidence(result) => match result {
                    Ok(b) => {
                        self.evidence = Some(b);
                        self.search_open = false;
                    }
                    Err(e) => self.notice = Some(format!("Could not gather evidence: {e}")),
                },
                AppEvent::FileOp(outcome) => self.file_op_done(ctx, outcome),
                AppEvent::Links(done) => self.links_done(ctx, done),
                // Panes slice.
                AppEvent::Panes(done) => self.nav_done(ctx, done),
                AppEvent::Shell(done) => self.shell_done(ctx, done),
            }
        }
        if self.busy.is_none() && !self.allow_close {
            if let Some(d) = self.leave_after_saves.clone() {
                if let Some((id, b)) = self.buffers.iter().find(|(_, b)| b.dirty()) {
                    if b.error.is_some() {
                        self.leave_after_saves = None;
                        self.notice = Some(
                            "Resolve the save error, or keep recovery drafts before leaving."
                                .into(),
                        );
                    } else {
                        self.save(ctx, id.clone());
                    }
                } else {
                    self.leave_after_saves = None;
                    self.destination(ctx, d, DraftCheckpoint::default());
                }
            } else if self.leave.is_none() && self.new_note.is_none() {
                if self.history.is_none()
                    && self.idle_since(self.last_edit) > Duration::from_millis(1200)
                {
                    if let Some(id) = self
                        .buffers
                        .iter()
                        .find(|(_, b)| b.dirty() && b.error.is_none())
                        .map(|(id, _)| id.clone())
                    {
                        self.save(ctx, id);
                    }
                }
                if self.busy.is_none()
                    && self.vault.is_some()
                    && self.idle_since(self.last_refresh) > REFRESH_AFTER
                {
                    self.refresh(ctx);
                }
            }
        }
    }
    fn apply_cleanup(&mut self, cleanup: &DraftCleanup) {
        self.drafts.retain(|d| !cleanup.removed.contains(&d.key));
        self.recovered_drafts
            .retain(|_, d| !cleanup.removed.contains(&d.key));
    }
    fn recover_draft(&mut self, index: usize) {
        let Some(d) = self.drafts.get(index).cloned() else {
            return;
        };
        if self.busy.is_some() || self.buffers.get(&d.note_id).is_some_and(EditBuffer::dirty) {
            self.notice = Some("Your current writing is still open. Save this recovery draft as a new note to keep both versions.".into());
            return;
        }
        if let Some(n) = self.snapshot.as_ref().and_then(|s| s.note(&d.note_id).ok()) {
            let receipt = RecoveryCopy::from(&d);
            let b = EditBuffer::recover(n, d.text, d.base_revision);
            self.buffers.insert(d.note_id.clone(), b);
            self.recovered_drafts.insert(d.note_id.clone(), receipt);
            self.select(&d.note_id);
            self.mode = Mode::Write;
            self.last_edit = Instant::now();
            self.recovery_open = false;
            self.reader_cache = None;
        }
    }
    fn show_search(&mut self) {
        self.search_open = true;
        self.search_focus = true;
    }
    fn show_new(
        &mut self,
        text: Option<String>,
        copy_of: Option<String>,
        draft: Option<RecoveryCopy>,
    ) {
        let base = if text.is_some() {
            "Recovered note"
        } else {
            "Untitled"
        };
        // Settings slice: where new notes go ("" or "Folder/").
        let folder = if text.is_none() {
            self.new_note_folder()
        } else {
            String::new()
        };
        let mut name = base.to_string();
        let mut number = 2;
        if let Some(s) = &self.snapshot {
            while s
                .notes
                .iter()
                .any(|n| n.path.eq_ignore_ascii_case(&format!("{folder}{name}.md")))
            {
                name = format!("{base} {number}");
                number += 1;
            }
        }
        self.new_note = Some(NewNote {
            key: uuid::Uuid::new_v4().to_string(),
            edit_epoch: 0,
            path: format!("{folder}{name}"),
            text,
            copy_of,
            draft,
            error: None,
            link: None,
        });
        self.new_focus = true;
    }
    fn shortcuts(&mut self, ctx: &egui::Context) {
        if self.history.is_some() && self.leave.is_none() {
            if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
                self.history = None;
            }
            return;
        }
        if self.new_notebook.is_some() {
            return;
        }
        self.trail_shortcuts(ctx);
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::K))
            && self.vault.is_some()
        {
            self.show_search();
        }
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::N))
            && self.vault.is_some()
        {
            self.show_new(None, None, None);
        }
        if ctx.input_mut(|i| {
            i.consume_key(
                egui::Modifiers::COMMAND | egui::Modifiers::ALT,
                egui::Key::F,
            )
        }) {
            self.open_find(ctx, true);
        }
        // Plain ⌘F (⇧⌘F is focus mode): read the key event's own modifiers.
        let find = ctx.input(|i| {
            i.events.iter().any(|e| {
                matches!(e, egui::Event::Key { key: egui::Key::F, pressed: true, modifiers, .. }
                    if modifiers.command && !modifiers.shift && !modifiers.alt)
            })
        });
        if find {
            ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::F));
            // Graph navigation slice: in the graph, ⌘F finds a note there.
            if self.mode == Mode::Map {
                self.graph_canvas.open_find();
            } else {
                self.open_find(ctx, false);
            }
        }
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::S)) {
            if let Some(id) = self.current.clone() {
                self.save(ctx, id);
            }
        }
        if ctx.input_mut(|i| {
            i.consume_key(
                egui::Modifiers::COMMAND | egui::Modifiers::SHIFT,
                egui::Key::F,
            )
        }) {
            self.focus = !self.focus;
        }
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.search_open = false;
            self.pin_manager = false;
            self.evidence = None;
            self.new_note = None;
            self.reload_note = None;
            self.recovery_open = false;
            self.leave = None;
        }
    }
    fn select_reference(&mut self, id: &str, fragment: Option<&str>, wiki: bool) {
        if self.snapshot.as_ref().is_none_or(|s| s.note(id).is_err()) {
            return;
        }
        self.visit(id, true);
        self.mode = Mode::Read;
        self.editor_focus = false;
        self.notice = None;
        self.reader_jump = Some(reader::PendingReadJump {
            note_id: id.into(),
            fragment: fragment.unwrap_or_default().into(),
            wiki,
        });
    }
    fn follow_link(&mut self, clicked: &reader::ReadLink) {
        self.reader_jump = None;
        let Some(target) = (clicked.destination.len() <= 4096)
            .then(|| crate::graph::decode_destination(&clicked.destination))
            .flatten()
        else {
            self.notice = Some("This link has an invalid or oversized destination.".into());
            return;
        };
        let link = self.snapshot.as_ref().and_then(|s| {
            s.neighbors(self.current.as_deref()?, false)
                .ok()?
                .into_iter()
                .find(|c| c.target_text == target && c.provenance == clicked.provenance())
                .cloned()
        });
        if let Some(id) = link
            .as_ref()
            .filter(|c| c.resolution == "resolved")
            .and_then(|c| c.target_id.as_ref())
        {
            self.select_reference(
                id,
                link.as_ref().and_then(|c| c.fragment.as_deref()),
                clicked.wiki,
            );
        } else {
            let target: String = target.chars().take(160).collect();
            self.notice = Some(if link.is_some_and(|c| c.resolution == "ambiguous") {
                format!("Several notes match {target}. Choose a path in Connections.")
            } else {
                format!(
                    "Could not resolve {target}. Save to refresh links, or search for its name."
                )
            });
        }
    }
}
impl eframe::App for NoteLabApp {
    fn on_exit(&mut self) {
        self.worker_generation.fetch_add(1, Ordering::SeqCst);
        if let Err(error) = self.keep_exit_drafts() {
            eprintln!("Could not keep recovery writing during system termination: {error}");
        }
        if let Some(request) = self.preference_request() {
            let _guard = self.io_gate.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(error) = request.warning() {
                eprintln!("{error}");
            }
        }
        if let Some(request) = self.pin_request() {
            let _guard = self.io_gate.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(error) = request.warning() {
                eprintln!("{error}");
            }
        }
        // Settings slice.
        self.flush_settings();
        // Session slice.
        self.session_on_exit();
    }
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.draw(ctx);
        // Appshell slice: the frosted glass behind the window.
        #[cfg(target_os = "macos")]
        self.native_glass(_frame);
    }
    /// Appshell slice: a transparent window clears to nothing.
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        appshell::clear_color(self.appshell.opened_glass)
    }
}

impl NoteLabApp {
    /// One whole frame: events, shortcuts, panels and dialogs. Headless
    /// checks and review renders call this same path.
    fn draw(&mut self, ctx: &egui::Context) {
        // Paint this frame in the current appearance. The reader caches
        // laid-out text with its colors, so a change of appearance drops it.
        let dark = ctx.theme() == egui::Theme::Dark;
        if dark != theme::dark() {
            theme::set_dark(dark);
            self.reader_cache = None;
        }
        // Input keeps the quick wake-up going for a few seconds (`idle_wake`).
        if ctx.input(|i| {
            !i.raw.events.is_empty()
                || !i.raw.hovered_files.is_empty()
                || !i.raw.dropped_files.is_empty()
        }) {
            self.last_input = Instant::now();
        }
        self.poll(ctx);
        // The close decision already checked every dirty buffer. Do not accept a last
        // frame of typing after that check and before the platform closes the window.
        if self.allow_close {
            return;
        }
        // Settings slice: load, apply and save this notebook's settings.
        self.update_settings(ctx);
        // Shell slice: queued menu actions, links and files; features,
        // theme file, fonts and text size.
        self.update_shell(ctx);
        // Appshell slice: this frame's glass behind the desk areas.
        self.update_glass(ctx);
        // Workflow slice: tidy saved history as its settings ask.
        self.update_workflow(ctx);
        // Pictures and dropped files (images slice).
        self.update_images(ctx);
        // Files slice: the tree's listing and excluded files.
        self.update_files(ctx);
        // Slides slice: a presentation covers the window and owns the keys.
        if self.presentation(ctx) {
            return;
        }
        // Settings slice: custom shortcuts act before the built-in ones.
        self.hotkey_keys(ctx);
        self.shortcuts(ctx);
        // Render slice: ⌘Z in the Read view.
        self.render_keys(ctx);
        // Session slice: restore the session; tab, pane and window keys.
        self.workbench_keys(ctx);
        // Panes slice: ⌘O opens the switcher.
        self.nav_keys(ctx);
        if ctx.input(|i| i.viewport().close_requested())
            && !self.allow_close
            && (self.dirty() || self.busy.is_some())
        {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.leave = Some(Destination::Quit);
        }
        if self.vault.is_some() {
            self.toolbar(ctx);
            self.status(ctx);
        }
        if let Some(message) = self.notice.clone() {
            // A floating card above the status bar: it never pushes the
            // window's content around, and it stays until dismissed.
            let width = (ctx.screen_rect().width() - 64.0).clamp(200.0, 380.0);
            egui::Area::new(egui::Id::new("notice_card"))
                .order(egui::Order::Foreground)
                .anchor(egui::Align2::RIGHT_BOTTOM, [-16.0, -36.0])
                .show(ctx, |ui| {
                    chrome::dialog_frame(ui.style())
                        .inner_margin(egui::Margin::symmetric(14, 10))
                        .show(ui, |ui| {
                            // One row: the message wraps at the card's width
                            // and the card shrinks to fit short messages.
                            ui.horizontal_top(|ui| {
                                let (dot, _) = ui.allocate_exact_size(
                                    Vec2::new(8.0, 18.0),
                                    egui::Sense::hover(),
                                );
                                ui.painter().circle_filled(dot.center(), 3.5, blue());
                                ui.allocate_ui(Vec2::new(width - 90.0, 0.0), |ui| {
                                    ui.add(
                                        egui::Label::new(RichText::new(&message).size(13.0)).wrap(),
                                    );
                                });
                                ui.add_space(6.0);
                                if ui
                                    .add(
                                        chrome::Action::new("Dismiss")
                                            .role(chrome::Role::Quiet)
                                            .small(),
                                    )
                                    .clicked()
                                {
                                    self.notice = None;
                                }
                            });
                        });
                });
        }
        if self.vault.is_none() {
            // Shell slice: an outside file can be open without a notebook.
            if !self.standalone_document(ctx) {
                self.welcome(ctx);
            }
            self.shell_dialogs(ctx);
            self.notebook_dialog(ctx);
            self.leave_dialog(ctx);
            ctx.request_repaint_after(self.idle_wake());
            return;
        }
        if !self.focus {
            if !palette::view_flag(ctx, palette::VIEW_HIDE_LEFT) {
                self.navigation(ctx);
            }
            // Connections describe the note shown; a canvas or the table
            // takes the document area instead.
            if ctx.screen_rect().width() >= 1050.0
                && self.mode != Mode::Map
                && !palette::view_flag(ctx, palette::VIEW_HIDE_RIGHT)
                && !canvas_view::is_open(ctx)
                && !table::is_open(ctx)
            {
                self.connections(ctx);
            }
            self.split_pane(ctx);
        }
        // Shell slice: an outside file's tab takes the document area.
        if !self.standalone_document(ctx) {
            self.document(ctx);
        }
        // Render slice: task boxes, inline-title renames, footnotes pane.
        self.update_render(ctx);
        // PDF slice: the export dialog and its background job.
        self.update_pdf(ctx);
        self.search_dialog(ctx);
        self.new_dialog(ctx);
        self.file_dialog(ctx);
        // Files slice: tree actions, its dialogs and the Trash view.
        self.files_dialogs(ctx);
        // Links slice.
        self.links_dialogs(ctx);
        self.notebook_dialog(ctx);
        self.history_dialog(ctx);
        self.pin_dialog(ctx);
        self.leave_dialog(ctx);
        self.recovery_dialog(ctx);
        self.evidence_dialog(ctx);
        self.reload_dialog(ctx);
        self.palette_dialog(ctx);
        // Settings slice.
        self.settings_dialog(ctx);
        // Workflow slice.
        self.workflow_dialogs(ctx);
        // Shell slice.
        self.shell_dialogs(ctx);
        // Toolbar slice: the position chooser; stale dropdowns.
        self.toolbar_dialogs(ctx);
        self.update_merge(ctx);
        self.update_canvas(ctx);
        self.update_tabs(ctx);
        self.update_graph_preferences(ctx);
        self.update_pins(ctx);
        // Panes slice: pane requests, graph extras, page previews.
        self.update_nav(ctx);
        // Media slice: PDF viewer, full-window video, pausing players.
        self.update_media(ctx);
        ctx.request_repaint_after(self.idle_wake());
    }
    /// How long this window may sleep before its next timed check. While
    /// anything is under way (recent input, unsaved or saving writing, a
    /// background job) that is a quarter second; otherwise it is the time
    /// left until the next idle check for outside changes, so an idle window
    /// does not redraw four times a second.
    fn idle_wake(&self) -> Duration {
        let pending = self.working() || self.checking();
        if pending || self.idle_since(self.last_input) < ACTIVE_FOR {
            return BUSY_TICK;
        }
        if self.vault.is_none() {
            return REFRESH_AFTER;
        }
        if self.settings_pending() || self.session_pending() {
            // Loading the notebook's settings and session retries on the next
            // frame when something holds the notebook; that frame must come.
            return BUSY_TICK;
        }
        if self.refresh_watching {
            // The watcher checks on its own thread and wakes the window for a
            // change; drawing a frame just to look would cost graphics memory.
            return QUIET_WAKE;
        }
        // Until the watcher starts, wake for the check that is due (the quick
        // wake-up while input has just ended keeps the window drawing, so the
        // start needs no frame of its own). After an error, check as slowly as
        // before.
        let every = if self.refresh_failed || self.snapshot.is_none() {
            IDLE_REFRESH_AFTER
        } else {
            REFRESH_AFTER
        };
        every
            .saturating_sub(self.idle_since(self.last_refresh))
            .clamp(BUSY_TICK, IDLE_REFRESH_AFTER)
    }
}

/// One check for outside changes against `previous`. Usually only notes whose
/// file stamps changed (or are too recent to trust) are read again; `full`
/// reads every note. `None` when nothing changed; the stamp cache then shares
/// `previous` rather than keeping a copy of its own.
fn refresh_against(
    v: &Vault,
    scan: &Mutex<(PathBuf, ScanCache)>,
    previous: &Arc<Snapshot>,
    full: bool,
) -> crate::Result<Option<Arc<Snapshot>>> {
    let mut held = scan.lock().unwrap_or_else(|e| e.into_inner());
    let (root, cache) = &mut *held;
    if root.as_path() != v.root() {
        *root = v.root().to_path_buf();
        *cache = ScanCache::default();
    }
    // An empty cache starts from the snapshot the app holds, so its first
    // check reads every note but builds no second copy when nothing changed.
    cache.seed(previous.clone());
    if full {
        let result = v.refresh_snapshot(previous);
        if !matches!(result, Ok(None)) {
            // The stamps missed a change (or the read failed): start over.
            *cache = ScanCache::default();
        }
        return result.map(|s| s.map(Arc::new));
    }
    let fresh = v.refresh_cached(cache)?;
    if Arc::ptr_eq(&fresh, previous) || cache.adopt(previous) {
        return Ok(None);
    }
    Ok(Some(fresh))
}

/// Shell slice: before the window opens, take a Markdown file given at
/// launch and listen for links and files from the system early.
pub fn prepare_launch(file: Option<PathBuf>) {
    shell_view::prepare_launch(file);
}

fn save_buffer(
    v: &Vault,
    session: &str,
    b: &EditBuffer,
    recovered: Option<RecoveryCopy>,
) -> AppEvent {
    let mut cleanup = DraftCleanup::default();
    let result = (|| {
        v.save_draft(session, &b.note_id, &b.base_revision, &b.text)?;
        let saved = v.save_and_snapshot(&b.note_id, &b.base_revision, &b.text)?;
        cleanup.remove(
            v,
            RecoveryCopy {
                key: format!("{session}-{}.json", b.note_id),
                text_revision: crate::revision(&b.text),
            },
        );
        if let Some(draft) = recovered {
            // A recovered draft may have been edited. Acknowledge its original contents,
            // only after the newer writing is safely committed to the canonical note.
            cleanup.remove(v, draft);
        }
        Ok(saved)
    })();
    AppEvent::Saved {
        id: b.note_id.clone(),
        result,
        cleanup,
    }
}

fn create_note(
    v: &Vault,
    session: &str,
    path: &str,
    text: &str,
    copy_of: Option<String>,
    draft: Option<RecoveryCopy>,
    request: creation::CreationRequest,
) -> AppEvent {
    let mut cleanup = DraftCleanup::default();
    let result = (|| {
        let n = v.create(path, text)?;
        let s = v.snapshot()?;
        if let Some(draft) = draft {
            cleanup.remove(v, draft);
        }
        if let Some(id) = &copy_of {
            cleanup.remove(
                v,
                RecoveryCopy {
                    key: format!("{session}-{id}.json"),
                    text_revision: crate::revision(text),
                },
            );
        }
        Ok((n, s))
    })();
    AppEvent::Created {
        request,
        result,
        copy_of,
        cleanup,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn notebook() -> (tempfile::TempDir, NoteLabApp, egui::Context) {
        let parent = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(".test-work");
        assert!(parent.parent().unwrap().is_dir());
        fs::create_dir_all(&parent).unwrap();
        let dir = tempfile::tempdir_in(parent).unwrap();
        fs::write(dir.path().join("A.md"), "# A\n\nOriginal café 🌳\n").unwrap();
        let v = Vault::open(dir.path()).unwrap();
        let s = v.snapshot().unwrap();
        let id = s.notes[0].id.clone();
        let mut app = NoteLabApp::empty();
        app.vault = Some(v);
        app.apply_snapshot(s);
        app.select(&id);
        (dir, app, egui::Context::default())
    }
    fn receive_worker(app: &mut NoteLabApp, ctx: &egui::Context) {
        let event = app.rx.recv_timeout(Duration::from_secs(10)).unwrap();
        deliver(app, ctx, event);
    }
    fn deliver(app: &mut NoteLabApp, ctx: &egui::Context, event: AppEvent) {
        // Avoid triggering an unrelated idle autosave/refresh while checking the event.
        app.last_edit = Instant::now();
        app.last_refresh = Instant::now();
        app.tx.send(event).unwrap();
        app.poll(ctx);
    }
    fn add_draft(app: &mut NoteLabApp, text: &str) -> String {
        let id = app.current.as_ref().unwrap();
        let b = &app.buffers[id];
        let session = uuid::Uuid::new_v4().to_string();
        let v = app.vault.as_ref().unwrap();
        v.save_draft(&session, id, &b.base_revision, text).unwrap();
        app.drafts = v.recovery_drafts().unwrap();
        session
    }

    fn ui_frame(ctx: &egui::Context, events: Vec<egui::Event>, mut draw: impl FnMut()) {
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1200.0, 800.0),
                )),
                events,
                ..Default::default()
            },
            |_| draw(),
        );
    }
    fn enter() -> egui::Event {
        egui::Event::Key {
            key: egui::Key::Enter,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        }
    }

    fn pending_refresh(app: &mut NoteLabApp) -> u64 {
        let generation = app.worker_generation.fetch_add(1, Ordering::SeqCst) + 1;
        app.refresh_inflight = Some(generation);
        generation
    }

    #[test]
    fn refresh_keeps_controls_available_and_queued_save_preserves_newer_typing() {
        let (dir, mut app, ctx) = notebook();
        let id = app.current.clone().unwrap();
        let gate = app.io_gate.clone();
        let guard = gate.lock().unwrap();
        app.refresh(&ctx);
        let first = app.refresh_inflight;
        assert!(first.is_some() && app.busy.is_none());
        app.refresh(&ctx);
        assert_eq!(app.refresh_inflight, first, "Only one scan may be queued");
        app.buffers.get_mut(&id).unwrap().text = "Saved while checking".into();
        app.save(&ctx, id.clone());
        assert_eq!(app.busy.as_deref(), Some("Saving"));
        app.buffers
            .get_mut(&id)
            .unwrap()
            .text
            .push_str(" and newer typing");
        assert!(
            app.rx.try_recv().is_err(),
            "All I/O work must wait off the UI thread"
        );
        drop(guard);
        receive_worker(&mut app, &ctx);
        // poll may have drained both completions when they arrived together.
        if app.busy.is_some() || app.refresh_inflight.is_some() {
            receive_worker(&mut app, &ctx);
        }
        assert!(app.busy.is_none() && app.refresh_inflight.is_none());
        assert_eq!(
            fs::read_to_string(dir.path().join("A.md")).unwrap(),
            "Saved while checking"
        );
        assert_eq!(
            app.buffers[&id].text,
            "Saved while checking and newer typing"
        );
        assert!(app.buffers[&id].dirty() && app.buffers[&id].error.is_none());
    }

    #[test]
    fn late_refresh_cannot_revert_a_completed_save() {
        let (_dir, mut app, ctx) = notebook();
        let old = app.vault.as_ref().unwrap().snapshot().unwrap();
        let generation = pending_refresh(&mut app);
        let id = app.current.clone().unwrap();
        app.buffers.get_mut(&id).unwrap().text = "Latest saved version".into();
        app.save(&ctx, id.clone());
        receive_worker(&mut app, &ctx);
        let revision = app.snapshot.as_ref().unwrap().graph_revision.clone();
        deliver(
            &mut app,
            &ctx,
            AppEvent::Refreshed {
                generation,
                result: RefreshResult::Completed(Ok(Some(Arc::new(old)))),
            },
        );
        assert_eq!(app.snapshot.as_ref().unwrap().graph_revision, revision);
        assert_eq!(app.buffers[&id].text, "Latest saved version");
        assert!(!app.buffers[&id].dirty() && !app.buffers[&id].conflict);
    }

    #[test]
    fn old_refresh_never_clears_foreground_busy_or_replaces_another_notebook() {
        let (old_dir, mut app, ctx) = notebook();
        let (next_dir, _, _) = notebook();
        let old = app.vault.as_ref().unwrap().snapshot().unwrap();
        let generation = pending_refresh(&mut app);
        let gate = app.io_gate.clone();
        let guard = gate.lock().unwrap();
        app.open(&ctx, next_dir.path().into(), DraftCheckpoint::default());
        deliver(
            &mut app,
            &ctx,
            AppEvent::Refreshed {
                generation,
                result: RefreshResult::Completed(Err(crate::Error::Invalid("old failure".into()))),
            },
        );
        assert_eq!(app.busy.as_deref(), Some("Opening notebook"));
        assert_eq!(app.vault.as_ref().unwrap().root(), old_dir.path());
        assert!(app.notice.is_none());
        drop(guard);
        receive_worker(&mut app, &ctx);
        let revision = app.snapshot.as_ref().unwrap().graph_revision.clone();
        deliver(
            &mut app,
            &ctx,
            AppEvent::Refreshed {
                generation,
                result: RefreshResult::Completed(Ok(Some(Arc::new(old)))),
            },
        );
        assert_eq!(app.vault.as_ref().unwrap().root(), next_dir.path());
        assert_eq!(app.snapshot.as_ref().unwrap().graph_revision, revision);
    }

    #[test]
    fn current_refresh_observes_changes_and_keeps_conflicting_local_writing() {
        let (dir, mut app, ctx) = notebook();
        let id = app.current.clone().unwrap();
        app.buffers.get_mut(&id).unwrap().text = "My current writing".into();
        fs::write(dir.path().join("A.md"), "External replacement").unwrap();
        app.refresh(&ctx);
        receive_worker(&mut app, &ctx);
        assert!(app.buffers[&id].conflict);
        assert_eq!(app.buffers[&id].text, "My current writing");
        assert_eq!(
            app.snapshot.as_ref().unwrap().note(&id).unwrap().text,
            "External replacement"
        );
        app.refresh(&ctx);
        let generation = app.refresh_inflight.unwrap();
        receive_worker(&mut app, &ctx);
        assert!(app.refresh_inflight.is_none());
        let newer = pending_refresh(&mut app);
        deliver(
            &mut app,
            &ctx,
            AppEvent::Refreshed {
                generation,
                result: RefreshResult::Superseded,
            },
        );
        assert_eq!(
            app.refresh_inflight,
            Some(newer),
            "Old completion cannot retire a newer scan"
        );
    }

    #[test]
    fn keyboard_creation_rejects_empty_name_then_focuses_writing() {
        let (dir, mut app, ctx) = notebook();
        app.show_new(None, None, None);
        app.new_note.as_mut().unwrap().path.clear();
        ui_frame(&ctx, vec![], || app.new_dialog(&ctx));
        ui_frame(&ctx, vec![enter()], || app.new_dialog(&ctx));
        assert!(app.busy.is_none());
        assert!(!dir.path().join(".md").exists());
        // The next Enter is a distinct physical press, not held-key repeat.
        let mut released = enter();
        if let egui::Event::Key { pressed, .. } = &mut released {
            *pressed = false;
        }
        ui_frame(&ctx, vec![released], || app.new_dialog(&ctx));
        app.new_focus = true;
        ui_frame(&ctx, vec![], || app.new_dialog(&ctx));
        ui_frame(
            &ctx,
            vec![egui::Event::Text("Keyboard note".into())],
            || app.new_dialog(&ctx),
        );
        ui_frame(&ctx, vec![enter()], || app.new_dialog(&ctx));
        assert!(app.busy.is_some());
        receive_worker(&mut app, &ctx);
        assert!(app.new_note.is_none());
        assert!(dir.path().join("Keyboard note.md").is_file());
        ui_frame(&ctx, vec![], || app.document(&ctx));
        ui_frame(&ctx, vec![egui::Event::Paste("Café 🌳".into())], || {
            app.document(&ctx)
        });
        let b = &app.buffers[app.current.as_ref().unwrap()];
        assert_eq!(b.text, "# Keyboard note\n\nCafé 🌳");
        assert!(b.dirty());
    }

    #[test]
    fn keyboard_search_opens_first_match_on_return() {
        let (dir, mut app, ctx) = notebook();
        fs::write(
            dir.path().join("Destination.md"),
            "# Destination\n\nFind me\n",
        )
        .unwrap();
        app.apply_snapshot(app.vault.as_ref().unwrap().snapshot().unwrap());
        let original = app.current.clone();
        app.show_search();
        ui_frame(&ctx, vec![], || app.search_dialog(&ctx));
        ui_frame(&ctx, vec![egui::Event::Text("Destination".into())], || {
            app.search_dialog(&ctx)
        });
        assert_eq!(app.search_rows.len(), 1);
        assert_eq!(app.current, original, "Typing alone must not navigate");
        ui_frame(&ctx, vec![enter()], || app.search_dialog(&ctx));
        assert!(!app.search_open);
        assert_eq!(
            app.buffers[app.current.as_ref().unwrap()].path,
            "Destination.md"
        );
    }

    #[test]
    fn system_exit_keeps_latest_dirty_text_without_replacing_external_version() {
        let (dir, mut app, _ctx) = notebook();
        let id = app.current.clone().unwrap();
        app.buffers.get_mut(&id).unwrap().text = "Latest local café 🌳".into();
        fs::write(dir.path().join("A.md"), "External version").unwrap();
        // An existing worker may still own the lock when the OS terminates us.
        let lock = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(dir.path().join(".note-lab/lock"))
            .unwrap();
        fs2::FileExt::lock_exclusive(&lock).unwrap();
        let worker = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(100));
            drop(lock);
        });
        eframe::App::on_exit(&mut app);
        worker.join().unwrap();
        let drafts = app.vault.as_ref().unwrap().recovery_drafts().unwrap();
        assert_eq!(drafts.len(), 1);
        assert_eq!(drafts[0].text, "Latest local café 🌳");
        assert_eq!(
            fs::read_to_string(dir.path().join("A.md")).unwrap(),
            "External version"
        );
    }

    /// Checks for outside changes keep one shared snapshot, re-read only
    /// changed notes, and every [`FULL_REFRESH_EVERY`] read everything.
    #[test]
    fn refreshes_share_the_snapshot_and_reread_only_changed_notes() {
        let (dir, mut app, ctx) = notebook();
        fs::write(dir.path().join("B.md"), "# B\n\nSecond.\n").unwrap();
        app.refresh(&ctx);
        receive_worker(&mut app, &ctx);
        let shared = app.snapshot.clone().unwrap();
        assert_eq!(shared.notes.len(), 2);
        app.refresh(&ctx);
        receive_worker(&mut app, &ctx);
        assert!(Arc::ptr_eq(&shared, app.snapshot.as_ref().unwrap()));
        {
            let held = app.scan_cache.lock().unwrap();
            assert_eq!(held.0.as_path(), app.vault.as_ref().unwrap().root());
            // The stamp cache holds the app's own snapshot, not a copy.
            assert!(Arc::ptr_eq(&held.1.snapshot().unwrap(), &shared));
        }
        // An outside edit is found; the full read every twentieth check
        // finds it too and starts the stamp cache over.
        fs::write(dir.path().join("A.md"), "# A\n\nEdited outside.\n").unwrap();
        app.refreshes = FULL_REFRESH_EVERY - 1;
        app.refresh(&ctx);
        receive_worker(&mut app, &ctx);
        let a = app
            .snapshot
            .as_ref()
            .unwrap()
            .notes
            .iter()
            .find(|n| n.path == "A.md")
            .unwrap()
            .text
            .clone();
        assert_eq!(a, "# A\n\nEdited outside.\n");
        assert_eq!(
            app.scan_cache.lock().unwrap().1.last_refresh().notes,
            0,
            "cache reset"
        );
        fs::write(dir.path().join("B.md"), "# B\n\nAgain.\n").unwrap();
        app.refresh(&ctx);
        receive_worker(&mut app, &ctx);
        let b = app
            .snapshot
            .as_ref()
            .unwrap()
            .notes
            .iter()
            .find(|n| n.path == "B.md")
            .unwrap()
            .text
            .clone();
        assert_eq!(b, "# B\n\nAgain.\n");
    }

    /// An app nobody has touched for longer than [`ACTIVE_FOR`].
    fn quiet_notebook() -> (tempfile::TempDir, NoteLabApp, egui::Context) {
        let (dir, mut app, ctx) = notebook();
        app.last_input = Instant::now() - ACTIVE_FOR - Duration::from_secs(1);
        app.watch_every = Duration::from_millis(40);
        // A started window: settings and session are loaded.
        app.mark_settings_loaded();
        app.mark_session_restored();
        (dir, app, ctx)
    }
    fn text_of(app: &NoteLabApp, path: &str) -> String {
        let s = app.snapshot.as_ref().unwrap();
        s.notes
            .iter()
            .find(|n| n.path == path)
            .unwrap()
            .text
            .to_string()
    }

    #[test]
    fn a_quiet_window_is_watched_without_frames_and_woken_only_for_a_change() {
        let (dir, mut app, ctx) = quiet_notebook();
        assert!(app.quiet());
        app.refresh(&ctx);
        assert!(app.refresh_watching && app.refresh_inflight.is_some());
        assert!(!app.checking(), "the watcher is not a visible check");
        assert_eq!(
            app.idle_wake(),
            QUIET_WAKE,
            "no timed frames while watching"
        );
        // Many checks of an unchanged notebook send the window nothing.
        std::thread::sleep(Duration::from_millis(500));
        assert!(app.rx.try_recv().is_err());
        assert!(app.refresh_watching);
        // An outside edit is still found, by the watcher's own next check.
        fs::write(dir.path().join("A.md"), "# A\n\nEdited while idle.\n").unwrap();
        let event = app.rx.recv_timeout(Duration::from_secs(10)).unwrap();
        assert!(matches!(
            event,
            AppEvent::Refreshed {
                result: RefreshResult::Completed(Ok(Some(_))),
                ..
            }
        ));
        app.tx.send(event).unwrap();
        app.poll(&ctx);
        assert!(!app.refresh_watching && app.refresh_inflight.is_none());
        assert_eq!(text_of(&app, "A.md"), "# A\n\nEdited while idle.\n");
    }

    #[test]
    fn a_window_whose_settings_or_session_load_is_pending_keeps_a_timed_frame() {
        // Not started: nothing loaded yet. The window is quiet and watched,
        // but the load retries on a later frame, so that frame must be timed.
        let (_dir, mut app, ctx) = notebook();
        app.last_input = Instant::now() - ACTIVE_FOR - Duration::from_secs(1);
        app.watch_every = Duration::from_millis(40);
        assert!(app.quiet());
        app.refresh(&ctx);
        assert!(app.refresh_watching);
        assert!(app.settings_pending() && app.session_pending());
        assert_eq!(app.idle_wake(), BUSY_TICK, "nothing loaded yet");
        // Another worker holds the notebook: the load is refused, the retry stays due.
        let gate = app.io_gate.clone();
        {
            let _held = gate.lock().unwrap();
            app.update_settings(&ctx);
            assert!(app.settings_pending(), "the load must wait for the gate");
            assert_eq!(app.idle_wake(), BUSY_TICK, "retry frame still due");
        }
        // The next frame loads the settings; the session restore is still due.
        app.update_settings(&ctx);
        assert!(!app.settings_pending());
        assert!(app.session_pending());
        assert_eq!(app.idle_wake(), BUSY_TICK, "session not restored yet");
        {
            let _held = gate.lock().unwrap();
            app.workbench_keys(&ctx);
            assert!(app.session_pending(), "the restore must wait for the gate");
            assert_eq!(app.idle_wake(), BUSY_TICK);
        }
        app.workbench_keys(&ctx);
        assert!(!app.session_pending());
        // Everything loaded: only now may the watcher's long wake apply.
        assert_eq!(app.idle_wake(), QUIET_WAKE);
    }

    #[test]
    fn a_watcher_found_error_reaches_the_window_and_slows_the_next_check() {
        let (dir, mut app, ctx) = quiet_notebook();
        app.refresh(&ctx);
        assert!(app.refresh_watching);
        // Appear whole in one step: a 2 MiB write seen half done (a smaller,
        // valid note) would make the watcher report a change, not the error.
        let staged = dir.path().join("Big.staged");
        fs::write(&staged, "x".repeat(2 * 1024 * 1024 + 1)).unwrap();
        fs::rename(&staged, dir.path().join("Big.md")).unwrap();
        // A check can also report an unrelated change first (this fixture's own
        // snapshot differs from a fresh scan in stamps/identity metadata, or A.md was
        // just written); that ends the watcher, so deliver it and watch again. Big.md
        // is whole by now, so the next check must report the error.
        let mut kinds = Vec::new();
        loop {
            let event = app.rx.recv_timeout(Duration::from_secs(10)).unwrap();
            let is_error = matches!(
                event,
                AppEvent::Refreshed {
                    result: RefreshResult::Completed(Err(_)),
                    ..
                }
            );
            kinds.push(if is_error { "error" } else { "other" });
            assert!(kinds.len() <= 4, "no error after {kinds:?}");
            app.tx.send(event).unwrap();
            app.poll(&ctx);
            if is_error {
                break;
            }
            app.last_input = Instant::now() - ACTIVE_FOR - Duration::from_secs(1);
            app.refresh(&ctx);
            assert!(app.refresh_watching);
        }
        assert!(
            app.notice
                .as_deref()
                .is_some_and(|n| n.contains("Could not refresh")),
            "{kinds:?}, notice {:?}",
            app.notice
        );
        assert!(app.refresh_failed && !app.refresh_watching);
        assert!(
            app.idle_wake() > REFRESH_AFTER,
            "an error is retried at the slow pace"
        );
    }

    #[test]
    fn a_panicking_check_still_reports_and_lets_checks_resume() {
        for quiet in [true, false] {
            let (_dir, mut app, ctx) = quiet_notebook();
            if !quiet {
                app.last_input = Instant::now();
            }
            app.panic_in_check = true;
            app.refresh(&ctx);
            assert!(app.refresh_inflight.is_some());
            assert_eq!(app.refresh_watching, quiet);
            // The worker panics inside its check; the window is still told.
            let event = app.rx.recv_timeout(Duration::from_secs(10)).unwrap();
            assert!(matches!(
                event,
                AppEvent::Refreshed {
                    result: RefreshResult::Completed(Err(_)),
                    ..
                }
            ));
            deliver(&mut app, &ctx, event);
            assert!(app.refresh_inflight.is_none() && !app.refresh_watching);
            assert!(app.refresh_failed, "checks continue at the slow pace");
            assert!(app
                .notice
                .as_deref()
                .is_some_and(|n| n.contains("Could not refresh")));
            // And a new check can start and complete normally.
            app.panic_in_check = false;
            app.last_input = Instant::now() - ACTIVE_FOR - Duration::from_secs(1);
            app.refresh(&ctx);
            assert!(app.refresh_inflight.is_some());
            app.worker_generation.fetch_add(1, Ordering::SeqCst);
            let event = app.rx.recv_timeout(Duration::from_secs(10)).unwrap();
            deliver(&mut app, &ctx, event);
            assert!(app.refresh_inflight.is_none());
        }
    }

    #[test]
    fn input_hands_a_watcher_back_to_an_ordinary_check() {
        let (_dir, mut app, ctx) = quiet_notebook();
        app.refresh(&ctx);
        let watcher = app.refresh_inflight;
        assert!(app.refresh_watching);
        // Still quiet: the watcher stays.
        app.refresh(&ctx);
        assert_eq!(app.refresh_inflight, watcher);
        // Someone is back: an ordinary, visible check replaces it.
        app.last_input = Instant::now();
        app.refresh(&ctx);
        assert!(!app.refresh_watching && app.checking());
        assert_ne!(app.refresh_inflight, watcher);
        // The old watcher's last word is "superseded". It can arrive before or
        // after the ordinary check finishes (later on a busy machine) and must
        // change nothing when it does.
        let old = watcher.unwrap();
        let is_old_watchers_end = |event: &AppEvent| match event {
            AppEvent::Refreshed { generation, result } if *generation == old => {
                assert!(matches!(result, RefreshResult::Superseded));
                true
            }
            _ => false,
        };
        // `poll` empties its whole queue, so an event landing between this test's
        // read and the `poll` call would be handled unseen. Read the workers' queue
        // here and pass each event on, so `poll` only sees events already checked.
        let (pass_on, passed) = mpsc::channel();
        let from_workers = std::mem::replace(&mut app.rx, passed);
        let mut old_ended = false;
        while app.refresh_inflight.is_some() {
            let event = from_workers.recv_timeout(Duration::from_secs(10)).unwrap();
            old_ended |= is_old_watchers_end(&event);
            pass_on.send(event).unwrap();
            app.poll(&ctx);
        }
        if !old_ended {
            let event = from_workers.recv_timeout(Duration::from_secs(10)).unwrap();
            assert!(
                is_old_watchers_end(&event),
                "only the old watcher's last event may follow"
            );
            pass_on.send(event).unwrap();
            app.poll(&ctx);
        }
        assert!(app.refresh_inflight.is_none() && !app.refresh_watching);
        // The old watcher has ended; nothing more arrives.
        std::thread::sleep(Duration::from_millis(300));
        assert!(from_workers.try_recv().is_err());
        assert!(!app.refresh_watching);
    }

    #[test]
    fn no_watcher_starts_while_writing_is_unsaved_or_input_is_recent() {
        let (_dir, mut app, ctx) = quiet_notebook();
        let id = app.current.clone().unwrap();
        app.buffers.get_mut(&id).unwrap().text.push_str("unsaved");
        assert!(!app.quiet());
        app.refresh(&ctx);
        assert!(!app.refresh_watching && app.checking());
        receive_worker(&mut app, &ctx);
        assert!(app.refresh_inflight.is_none());
        assert_eq!(app.idle_wake(), BUSY_TICK);
        let (_dir, mut app, ctx) = quiet_notebook();
        app.last_input = Instant::now();
        app.refresh(&ctx);
        assert!(!app.refresh_watching);
        receive_worker(&mut app, &ctx);
    }

    #[test]
    fn a_watcher_ends_quietly_when_another_job_takes_over() {
        let (_dir, mut app, ctx) = quiet_notebook();
        app.refresh(&ctx);
        let watcher = app.refresh_inflight.unwrap();
        // Any foreground job bumps the generation; the watcher must not
        // report afterwards as if it were current.
        app.worker_generation.fetch_add(1, Ordering::SeqCst);
        let event = app.rx.recv_timeout(Duration::from_secs(10)).unwrap();
        match &event {
            AppEvent::Refreshed { generation, result } => {
                assert_eq!(*generation, watcher);
                assert!(matches!(result, RefreshResult::Superseded));
            }
            _ => panic!("expected the watcher's last event"),
        }
        app.busy = Some("Saving".into());
        app.tx.send(event).unwrap();
        app.poll(&ctx);
        assert!(app.refresh_inflight.is_none() && !app.refresh_watching);
        assert!(app.snapshot.is_some());
    }

    #[test]
    fn unchanged_refresh_reuses_snapshot_and_search_state() {
        let (_dir, mut app, ctx) = notebook();
        let first = app.snapshot.clone().unwrap();
        app.search_revision = first.graph_revision.clone();
        app.refresh(&ctx);
        receive_worker(&mut app, &ctx);
        assert!(Arc::ptr_eq(&first, app.snapshot.as_ref().unwrap()));
        assert_eq!(app.search_revision, first.graph_revision);
    }

    #[test]
    fn typing_during_folder_open_keeps_the_original_notebook() {
        let (old_dir, mut app, ctx) = notebook();
        let (new_dir, _, _) = notebook();
        let id = app.current.clone().unwrap();
        app.open(&ctx, new_dir.path().into(), DraftCheckpoint::default());
        app.buffers
            .get_mut(&id)
            .unwrap()
            .text
            .push_str("New typing");
        receive_worker(&mut app, &ctx);
        assert_eq!(app.vault.as_ref().unwrap().root(), old_dir.path());
        assert!(app.buffers[&id].text.ends_with("New typing"));
        assert!(app.buffers[&id].dirty());
        assert!(app.notice.as_ref().unwrap().contains("kept open"));
    }

    #[test]
    fn typing_during_draft_flush_prevents_closing_and_keeps_both_versions() {
        let (_dir, mut app, ctx) = notebook();
        let id = app.current.clone().unwrap();
        app.buffers.get_mut(&id).unwrap().text = "First edit".into();
        app.flush_drafts(&ctx, Destination::Quit);
        app.buffers
            .get_mut(&id)
            .unwrap()
            .text
            .push_str(" plus newer writing");
        receive_worker(&mut app, &ctx);
        assert!(!app.allow_close);
        assert_eq!(app.buffers[&id].text, "First edit plus newer writing");
        let v = app.vault.as_ref().unwrap();
        assert_eq!(v.recovery_drafts().unwrap()[0].text, "First edit");
        assert!(v.snapshot().unwrap().notes[0].text.contains("Original"));
    }

    #[test]
    fn keeping_drafts_and_closing_does_not_start_an_idle_autosave() {
        let (dir, mut app, ctx) = notebook();
        let id = app.current.clone().unwrap();
        app.buffers.get_mut(&id).unwrap().text = "Keep only in recovery".into();
        app.flush_drafts(&ctx, Destination::Quit);
        let event = app.rx.recv_timeout(Duration::from_secs(10)).unwrap();
        app.last_edit = Instant::now() - Duration::from_secs(2);
        app.tx.send(event).unwrap();
        app.poll(&ctx);
        assert!(app.allow_close);
        assert!(
            app.busy.is_none(),
            "Closing with drafts must not queue a canonical save"
        );
        assert!(fs::read_to_string(dir.path().join("A.md"))
            .unwrap()
            .contains("Original"));
        assert_eq!(
            app.vault.as_ref().unwrap().recovery_drafts().unwrap()[0].text,
            "Keep only in recovery"
        );
    }

    #[test]
    fn protected_drafts_are_checked_again_after_the_next_folder_loads() {
        let (old_dir, mut app, ctx) = notebook();
        let (new_dir, _, _) = notebook();
        let id = app.current.clone().unwrap();
        app.buffers.get_mut(&id).unwrap().text = "Kept draft".into();
        app.flush_drafts(&ctx, Destination::Folder(new_dir.path().into()));
        receive_worker(&mut app, &ctx);
        assert!(app.busy.is_some()); // Opening the new folder is now in progress.
        app.buffers
            .get_mut(&id)
            .unwrap()
            .text
            .push_str(" plus latest typing");
        receive_worker(&mut app, &ctx);
        assert_eq!(app.vault.as_ref().unwrap().root(), old_dir.path());
        assert_eq!(app.buffers[&id].text, "Kept draft plus latest typing");
    }

    #[test]
    fn unchanged_drafts_allow_close_and_folder_switch() {
        for close in [true, false] {
            let (old_dir, mut app, ctx) = notebook();
            let (new_dir, _, _) = notebook();
            let id = app.current.clone().unwrap();
            app.buffers.get_mut(&id).unwrap().text = "Recover me later".into();
            let d = if close {
                Destination::Quit
            } else {
                Destination::Folder(new_dir.path().into())
            };
            app.flush_drafts(&ctx, d);
            receive_worker(&mut app, &ctx);
            if close {
                assert!(app.allow_close);
            } else {
                receive_worker(&mut app, &ctx);
                assert_eq!(app.vault.as_ref().unwrap().root(), new_dir.path());
                assert!(!app.buffers.contains_key(&id));
            }
            let old = Vault::open(old_dir.path()).unwrap();
            assert_eq!(old.recovery_drafts().unwrap()[0].text, "Recover me later");
        }
    }

    #[test]
    fn recovery_never_replaces_dirty_writing_or_a_buffer_being_saved() {
        let (_dir, mut app, _ctx) = notebook();
        let id = app.current.clone().unwrap();
        add_draft(&mut app, "Older recovered version");
        app.buffers.get_mut(&id).unwrap().text = "My current writing".into();
        app.recover_draft(0);
        assert_eq!(app.buffers[&id].text, "My current writing");
        assert!(app.recovered_drafts.is_empty());
        let n = app.snapshot.as_ref().unwrap().note(&id).unwrap();
        app.buffers.insert(id.clone(), EditBuffer::from_note(n));
        app.busy = Some("Saving".into());
        app.recover_draft(0);
        assert!(!app.buffers[&id].dirty());
        assert!(app.recovered_drafts.is_empty());
    }

    #[test]
    fn edited_recovery_is_saved_and_original_draft_is_acknowledged() {
        let (dir, mut app, ctx) = notebook();
        let id = app.current.clone().unwrap();
        add_draft(&mut app, "Recovered café 🌊");
        app.recover_draft(0);
        app.buffers
            .get_mut(&id)
            .unwrap()
            .text
            .push_str(" with more writing");
        app.save(&ctx, id.clone());
        receive_worker(&mut app, &ctx);
        assert_eq!(
            fs::read_to_string(dir.path().join("A.md")).unwrap(),
            "Recovered café 🌊 with more writing"
        );
        assert!(!app.buffers[&id].dirty());
        assert!(app
            .vault
            .as_ref()
            .unwrap()
            .recovery_drafts()
            .unwrap()
            .is_empty());
        assert!(app.drafts.is_empty() && app.recovered_drafts.is_empty());
        assert!(app.notice.is_none());
    }

    #[test]
    fn changed_recovery_copy_is_retained_with_a_visible_warning() {
        let (_dir, mut app, ctx) = notebook();
        let id = app.current.clone().unwrap();
        let source_session = add_draft(&mut app, "Old draft");
        app.recover_draft(0);
        app.buffers
            .get_mut(&id)
            .unwrap()
            .text
            .push_str(" plus my edits");
        // Another writer changes the acknowledged source after recovery was offered.
        app.vault
            .as_ref()
            .unwrap()
            .save_draft(
                &source_session,
                &id,
                &app.buffers[&id].base_revision,
                "Changed by another writer",
            )
            .unwrap();
        app.save(&ctx, id.clone());
        receive_worker(&mut app, &ctx);
        assert!(!app.buffers[&id].dirty());
        assert_eq!(
            app.vault.as_ref().unwrap().recovery_drafts().unwrap()[0].text,
            "Changed by another writer"
        );
        assert_eq!(app.drafts.len(), 1);
        assert!(app.recovered_drafts.contains_key(&id));
        assert!(app
            .notice
            .as_ref()
            .unwrap()
            .contains("recovery copy remains"));
    }

    #[test]
    fn failed_recovered_save_keeps_current_writing_and_both_recovery_copies() {
        let (dir, mut app, ctx) = notebook();
        let id = app.current.clone().unwrap();
        add_draft(&mut app, "Recovered text");
        app.recover_draft(0);
        app.buffers
            .get_mut(&id)
            .unwrap()
            .text
            .push_str(" with newer edits");
        fs::write(
            dir.path().join("A.md"),
            "External writer wins this revision",
        )
        .unwrap();
        app.save(&ctx, id.clone());
        receive_worker(&mut app, &ctx);
        assert!(app.buffers[&id].dirty() && app.buffers[&id].conflict);
        assert_eq!(app.buffers[&id].text, "Recovered text with newer edits");
        assert_eq!(
            fs::read_to_string(dir.path().join("A.md")).unwrap(),
            "External writer wins this revision"
        );
        assert_eq!(
            app.vault.as_ref().unwrap().recovery_drafts().unwrap().len(),
            2
        );
    }

    #[test]
    fn saving_recovery_as_new_note_preserves_typing_after_submission() {
        let (dir, mut app, ctx) = notebook();
        let id = app.current.clone().unwrap();
        add_draft(&mut app, "Recovered version");
        app.recover_draft(0);
        app.buffers
            .get_mut(&id)
            .unwrap()
            .text
            .push_str(" plus edits");
        app.show_new(
            Some(app.buffers[&id].text.clone()),
            Some(id.clone()),
            app.recovered_drafts.get(&id).cloned(),
        );
        app.new_note.as_mut().unwrap().path = "Recovered".into();
        app.start_note_creation(&ctx);
        let event = app.rx.recv_timeout(Duration::from_secs(10)).unwrap();
        app.buffers
            .get_mut(&id)
            .unwrap()
            .text
            .push_str(" plus newer typing");
        deliver(&mut app, &ctx, event);
        assert_eq!(
            fs::read_to_string(dir.path().join("Recovered.md")).unwrap(),
            "Recovered version plus edits"
        );
        assert_eq!(
            app.buffers[&id].text,
            "Recovered version plus edits plus newer typing"
        );
        assert!(app.buffers[&id].dirty());
        assert!(app
            .vault
            .as_ref()
            .unwrap()
            .recovery_drafts()
            .unwrap()
            .is_empty());
    }
}
