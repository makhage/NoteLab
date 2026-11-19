//! Shell slice: how Note Lab fits into macOS and the shell around notes.
//!
//! - The menu bar is generated from the palette (`desktop_menu.rs`) and
//!   built with AppKit (`desktop_appkit.rs`, macOS only).
//! - `notelab://` links (`crate::uri`) and Markdown files from outside the
//!   notebook (`desktop_standalone.rs`) arrive from the system.
//! - Help, release notes, debug info and reloading (`desktop_help.rs`).
//! - Settings search, the Features page and appearance extras
//!   (`desktop_shell_settings.rs`); a notebook's theme file and chosen fonts.
//! - Managing notebook folders (`crate::notebooks`).
//!
//! AppKit callbacks never touch the app: they put an `Event` on a bounded,
//! thread-safe queue and ask for a repaint; the queue is drained at the
//! start of each frame here, on the app's own turn.
use super::palette::{Command, Entry};
use super::*;
use crate::uri;
use std::collections::VecDeque;
use std::path::Path;

#[path = "desktop_menu.rs"]
pub(super) mod menu;

#[cfg(all(target_os = "macos", not(test)))]
#[path = "desktop_appkit.rs"]
mod appkit;

#[path = "desktop_shell_settings.rs"]
mod settings_ui;
pub(super) use settings_ui::{
    appearance_extras, features_page, jump_page, jumped, search_results, Jump,
};

#[path = "desktop_standalone.rs"]
mod standalone;
#[cfg(test)]
pub(super) use standalone::editor_id as standalone_editor_id;

#[path = "desktop_help.rs"]
mod help;

// ---------------------------------------------------------------- commands

/// The slice's palette commands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Cmd {
    Back,
    Forward,
    NextTab,
    PreviousTab,
    FullScreen,
    /// Larger (1), smaller (-1) or default (0) note text.
    TextSize(i8),
    CopyUri,
    OpenFile,
    ManageNotebooks,
    Help,
    ReleaseNotes,
    DebugInfo,
    Reload,
    /// Close the outside file shown.
    CloseFile,
}
impl Cmd {
    /// The id custom shortcuts are kept under (never a list position).
    pub(super) fn id(self) -> String {
        match self {
            Cmd::Back => "GoBack",
            Cmd::Forward => "GoForward",
            Cmd::NextTab => "NextTab",
            Cmd::PreviousTab => "PreviousTab",
            Cmd::FullScreen => "ToggleFullScreen",
            Cmd::TextSize(1) => "IncreaseTextSize",
            Cmd::TextSize(-1) => "DecreaseTextSize",
            Cmd::TextSize(_) => "ResetTextSize",
            Cmd::CopyUri => "CopyNoteUri",
            Cmd::OpenFile => "OpenOutsideFile",
            Cmd::ManageNotebooks => "ManageNotebooks",
            Cmd::Help => "OpenHelp",
            Cmd::ReleaseNotes => "ShowReleaseNotes",
            Cmd::DebugInfo => "CopyDebugInfo",
            Cmd::Reload => "ReloadAppState",
            Cmd::CloseFile => "CloseOutsideFile",
        }
        .into()
    }
}

/// Which optional feature (`settings_shell::FEATURES`) a command belongs
/// to; turning the feature off hides it everywhere commands are listed.
pub(super) fn feature_of(command: &Command) -> Option<&'static str> {
    use super::workbench_view::Act as W;
    use super::workflow_view::Act as F;
    Some(match command {
        Command::Daily(_) => "daily_notes",
        Command::Template(_) | Command::Workflow(F::InsertDate | F::InsertTime) => "templates",
        Command::UniqueNote | Command::Workflow(F::UniqueLink) => "unique_notes",
        Command::Merge | Command::Extract | Command::Workflow(F::ExtractHeading) => "note_composer",
        Command::Present => "slides",
        Command::NewCanvas
        | Command::OpenCanvas(_)
        | Command::Workflow(
            F::CanvasExport
            | F::CanvasJump
            | F::CanvasAlign(_)
            | F::CanvasDistribute(_)
            | F::CanvasReadOnly
            | F::CanvasDuplicate,
        ) => "canvas",
        Command::NewBase
        | Command::OpenBase(_)
        | Command::Table
        | Command::Workflow(F::BaseNewNote | F::BaseCopy(_) | F::BaseCsv) => "bases",
        Command::Bookmarks | Command::Workbench(W::Bookmark) => "bookmarks",
        Command::Graph | Command::Workbench(W::LinkedGraph) => "graph",
        Command::Workbench(W::LinkedOutline) => "outline",
        Command::Sidebar(true) => "tags_pane",
        Command::History | Command::Workflow(F::DeletedHistory) => "file_recovery",
        Command::View(flag) if *flag == super::palette::VIEW_NO_SPELLCHECK => "spellcheck",
        // Toolbar slice: the toolbar's own commands (formatting stays).
        Command::Toolbar(
            super::editing_toolbar::Act::Position | super::editing_toolbar::Act::Brush,
        ) => "editing_toolbar",
        _ => return None,
    })
}

fn features_key() -> egui::Id {
    egui::Id::new("shell_features_off")
}

/// Whether an optional feature is on (for other modules' views).
pub(super) fn feature(ctx: &egui::Context, key: &str) -> bool {
    ctx.data(|d| d.get_temp::<Arc<Vec<String>>>(features_key()))
        .is_none_or(|off| !off.iter().any(|k| k == key))
}

// ---------------------------------------------------------------- queue

/// Something the system asked for, waiting for the app's next frame.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Event {
    /// A menu item (its tag: the item's index in `menu::actions`).
    Menu(usize),
    /// A `notelab://` link, and whether Note Lab was in the background.
    Uri { text: String, background: bool },
    /// A file to open (Finder, a dragged file, the launcher).
    OpenFile(PathBuf),
}

/// Events waiting, at most this many (the oldest go first).
const MAX_QUEUED: usize = 64;

/// The thread-safe queue between AppKit and the frame.
#[derive(Clone, Default)]
pub(super) struct Queue(Arc<Mutex<VecDeque<Event>>>);
impl Queue {
    pub(super) fn push(&self, event: Event) {
        let mut q = self.0.lock().unwrap_or_else(|e| e.into_inner());
        while q.len() >= MAX_QUEUED {
            q.pop_front();
        }
        q.push_back(event);
    }
    fn drain(&self) -> Vec<Event> {
        let mut q = self.0.lock().unwrap_or_else(|e| e.into_inner());
        q.drain(..).collect()
    }
}

/// Events from before the window existed.
static EARLY: Mutex<VecDeque<Event>> = Mutex::new(VecDeque::new());
/// The app's queue and a context to wake it, once the app exists.
#[cfg(not(test))]
static TARGET: Mutex<Option<(Queue, egui::Context)>> = Mutex::new(None);

/// From AppKit (any thread): hand an event to the app, or keep it until the
/// app exists. Never touches the app's state.
#[cfg_attr(test, allow(dead_code))]
pub(super) fn deliver(event: Event) {
    #[cfg(not(test))]
    {
        let target = TARGET.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((queue, ctx)) = target.as_ref() {
            queue.push(event);
            ctx.request_repaint();
            return;
        }
    }
    let mut early = EARLY.lock().unwrap_or_else(|e| e.into_inner());
    if early.len() < MAX_QUEUED {
        early.push_back(event);
    }
}

/// Before the window opens: a Markdown file from the launcher, and the
/// system's link and document handlers (so a link that launched the app
/// is not lost).
pub(super) fn prepare_launch(file: Option<PathBuf>) {
    if let Some(file) = file {
        deliver(Event::OpenFile(file));
    }
    #[cfg(all(target_os = "macos", not(test)))]
    appkit::install_handlers();
}

/// The graphics adapter, for debug info.
static GPU: std::sync::OnceLock<String> = std::sync::OnceLock::new();

// ---------------------------------------------------------------- state

/// Background results of this slice.
pub(super) enum Done {
    /// A note made from a `notelab://new` link.
    Created {
        result: crate::Result<(Note, Snapshot)>,
        vault: String,
        success: Option<uri::Callback>,
        error: Option<uri::Callback>,
    },
}

/// A link that wants to make a note, waiting for the user's answer.
pub(super) struct PendingUri {
    pub request: uri::Request,
    pub notebook: PathBuf,
    pub dont_ask: bool,
}

/// A notebook-management dialog row being renamed.
#[derive(Default)]
pub(super) struct Manage {
    pub renaming: Option<(String, String)>,
    pub error: Option<String>,
}

#[derive(Default)]
pub(super) struct State {
    pub queue: Queue,
    connected: bool,
    /// The menu bar's model, as last built, and when.
    pub menu: Vec<menu::Menu>,
    pub menu_at: Option<Instant>,
    menu_signature: u64,
    /// A link waiting for its notebook to open, and one waiting for consent.
    pending: Option<(uri::Request, PathBuf, bool)>,
    pub confirm: Option<PendingUri>,
    /// A callback link to another app, waiting for the user to allow its scheme.
    pub scheme: Option<(String, String)>,
    pub help: Option<help::Viewer>,
    pub manage: Option<Manage>,
    pub files: standalone::Files,
    features_off: Arc<Vec<String>>,
    spell_forced: bool,
    theme: settings_ui::ThemeState,
    zoom: f32,
    /// Tests: links opened (instead of opening them).
    #[cfg(test)]
    pub opened: Vec<String>,
}

fn restyle(ctx: &egui::Context) {
    let dark = theme::dark();
    for appearance in [egui::Theme::Light, egui::Theme::Dark] {
        theme::set_dark(appearance == egui::Theme::Dark);
        let mut style = (*ctx.style_of(appearance)).clone();
        theme::apply(&mut style);
        ctx.set_style_of(appearance, style);
    }
    theme::set_dark(dark);
}

impl NoteLabApp {
    /// At creation: GPU details, the menu bar and the system handlers.
    pub(super) fn install_shell(&mut self, cc: &eframe::CreationContext<'_>) {
        if let Some(rs) = &cc.wgpu_render_state {
            let info = rs.adapter.get_info();
            let _ = GPU.set(format!(
                "{} ({:?}, {:?})",
                info.name, info.backend, info.device_type
            ));
        }
        #[cfg(all(target_os = "macos", not(test)))]
        appkit::install_handlers();
        self.connect_queue(&cc.egui_ctx);
    }

    fn connect_queue(&mut self, ctx: &egui::Context) {
        #[cfg(not(test))]
        {
            *TARGET.lock().unwrap_or_else(|e| e.into_inner()) =
                Some((self.shell.queue.clone(), ctx.clone()));
        }
        let _ = ctx;
        let early: Vec<Event> = EARLY
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .drain(..)
            .collect();
        for e in early {
            self.shell.queue.push(e);
        }
        self.shell.connected = true;
    }

    /// Each frame, before keys and drawing.
    pub(super) fn update_shell(&mut self, ctx: &egui::Context) {
        if !self.shell.connected {
            self.connect_queue(ctx);
        }
        self.shell_features(ctx);
        self.shell_theme(ctx);
        self.shell_zoom(ctx);
        self.standalone_update(ctx);
        for event in self.shell.queue.drain() {
            self.shell_event(ctx, event);
        }
        self.pending_uri_step(ctx);
        self.refresh_menu(ctx);
        self.shell_keys(ctx);
    }

    fn shell_event(&mut self, ctx: &egui::Context, event: Event) {
        match event {
            Event::Menu(tag) => {
                let action = menu::actions(&self.shell.menu).get(tag).cloned();
                match action {
                    Some(menu::Action::Command(command)) => self.run_menu_command(ctx, command),
                    Some(menu::Action::Edit(edit)) => menu::inject(ctx, edit),
                    Some(menu::Action::Recent(i)) => self.open_recent(ctx, i),
                    Some(menu::Action::Standard(_)) | None => {}
                }
            }
            Event::Uri { text, background } => self.handle_uri(ctx, &text, background),
            Event::OpenFile(path) => self.open_outside(ctx, &path),
        }
    }

    /// A menu item's command, if it can run now (the menu may be a moment old).
    fn run_menu_command(&mut self, ctx: &egui::Context, command: Command) {
        let entries = self.current_entries(ctx);
        match entries.iter().find(|e| e.command == command) {
            Some(Entry {
                unavailable: None, ..
            }) => self.run_command(ctx, command),
            Some(Entry {
                title,
                unavailable: Some(why),
                ..
            }) => self.notice = Some(format!("{title}: {why}.")),
            None => self.notice = Some("That command is not available now.".into()),
        }
    }

    fn open_recent(&mut self, ctx: &egui::Context, index: usize) {
        let Some(path) = self
            .workbench
            .app
            .recent
            .get(index)
            .map(|r| PathBuf::from(&r.path))
        else {
            return;
        };
        if self.busy.is_some() {
            self.notice = Some("Wait for the current operation to finish.".into());
        } else if !path.is_dir() {
            self.notice = Some(format!("{} is no longer there.", path.display()));
        } else if self.dirty() {
            self.leave = Some(Destination::Folder(path));
        } else {
            self.open(ctx, path, DraftCheckpoint::default());
        }
    }

    /// Rebuild the menu bar's model now and then (titles and availability
    /// follow the app; building is cheap, applying only happens on change).
    fn refresh_menu(&mut self, ctx: &egui::Context) {
        // Rebuild when what the menu shows may have changed (checked cheaply
        // each frame), at most every quarter second, and every 10 s anyway.
        let signature = self.menu_signature(ctx);
        let age = self.shell.menu_at.map(|t| t.elapsed());
        let due = match age {
            None => true,
            Some(age) => {
                (signature != self.shell.menu_signature && age >= Duration::from_millis(250))
                    || age >= Duration::from_secs(10)
            }
        };
        if !due {
            return;
        }
        self.shell.menu_signature = signature;
        self.shell.menu_at = Some(Instant::now());
        let (entries, ids) = self.menu_listing(ctx);
        let builtins: Vec<(String, Vec<super::hotkeys::Chord>)> = entries
            .iter()
            .zip(&ids)
            .filter_map(|(e, id)| {
                Some((id.clone(), vec![super::hotkeys::Chord::parse(e.shortcut)?]))
            })
            .collect();
        let bound = super::hotkeys::bindings(&builtins, &self.notebook_settings.settings.hotkeys);
        let recent: Vec<String> = self
            .workbench
            .app
            .recent
            .iter()
            .map(|r| r.path.clone())
            .collect();
        self.shell.menu = menu::build(&entries, &ids, &bound, &recent);
        #[cfg(all(target_os = "macos", not(test)))]
        appkit::apply_menu(&self.shell.menu);
    }

    /// The palette's entries for the menu bar, with their ids: built by the
    /// same entry builders as `current_entries`, but without the per-file
    /// entries (open canvas, open base, workspaces) the menu never lists,
    /// so building it never scans the notebook's folders.
    fn menu_listing(&mut self, ctx: &egui::Context) -> (Vec<Entry>, Vec<String>) {
        use super::palette::*;
        let flags: Vec<&'static str> = [
            VIEW_WIDE_TEXT,
            VIEW_HIDE_LEFT,
            VIEW_HIDE_RIGHT,
            VIEW_NO_SPELLCHECK,
            VIEW_NO_AUTOPAIR,
            VIEW_NO_SMART_LISTS,
        ]
        .into_iter()
        .filter(|f| view_flag(ctx, f))
        .collect();
        let mut entries = self.palette_entries(
            super::markdown_style::source_mode(ctx),
            ctx.options(|o| o.theme_preference),
            &flags,
            super::tabs::count(ctx),
            super::split::is_open(ctx),
            &[],
            &[],
        );
        entries.extend(self.link_entries());
        entries.extend(self.files_entries());
        entries.extend(self.workflow_entries(ctx));
        entries.extend(self.workbench_entries(ctx));
        entries.extend(self.editing_entries(ctx));
        entries.extend(self.shell_entries(ctx));
        self.shell_hide_features(&mut entries);
        let notes = self.snapshot.clone();
        let ids = entries
            .iter()
            .map(|e| {
                super::hotkeys::command_id(
                    e.command,
                    notes.as_ref().map(|s| s.notes.as_slice()),
                    &[],
                    &[],
                    &[],
                )
            })
            .collect();
        (entries, ids)
    }

    /// What the menu bar's titles and availability follow.
    fn menu_signature(&self, ctx: &egui::Context) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        let dirty = self
            .current
            .as_ref()
            .and_then(|id| self.buffers.get(id))
            .is_some_and(EditBuffer::dirty);
        (
            self.mode as u8,
            &self.current,
            self.busy.is_some(),
            self.focus,
            dirty,
            self.notebook_epoch,
            self.vault.as_ref().map(|v| v.root().to_path_buf()),
            self.workbench.app.recent.len(),
            self.workbench.app.always_on_top,
            self.shell.files.active(),
        )
            .hash(&mut h);
        let settings = &self.notebook_settings.settings;
        (
            &settings.hotkeys,
            &settings.features.off,
            settings.editor.line_numbers,
            settings.appearance.text_size.to_bits(),
        )
            .hash(&mut h);
        for flag in [
            super::palette::VIEW_HIDE_LEFT,
            super::palette::VIEW_HIDE_RIGHT,
            super::palette::VIEW_NO_SPELLCHECK,
            super::palette::VIEW_WIDE_TEXT,
        ] {
            super::palette::view_flag(ctx, flag).hash(&mut h);
        }
        (
            super::markdown_style::source_mode(ctx),
            super::tabs::count(ctx),
            super::split::is_open(ctx),
            super::workbench_view::model(ctx).panes.len(),
            ctx.input(|i| i.viewport().fullscreen),
        )
            .hash(&mut h);
        h.finish()
    }

    // ------------------------------------------------------------ features

    /// Turned-off features: hide their views now (their files stay).
    fn shell_features(&mut self, ctx: &egui::Context) {
        let off = &self.notebook_settings.settings.features.off;
        if *self.shell.features_off != *off {
            self.shell.features_off = Arc::new(off.clone());
            let shared = self.shell.features_off.clone();
            ctx.data_mut(|d| d.insert_temp(features_key(), shared));
        }
        let on = |k: &str| !self.shell.features_off.iter().any(|o| o == k);
        if !on("graph") && self.mode == Mode::Map {
            self.mode = Mode::Read;
        }
        let view = super::tags_view::view(ctx);
        if (!on("tags_pane") && view == super::tags_view::TAGS)
            || (!on("bookmarks") && view == super::tags_view::BOOKMARKS)
        {
            super::tags_view::show_view(ctx, super::tags_view::NOTES);
        }
        if !on("canvas") && super::canvas_view::board(ctx).is_some_and(|b| !b.dirty && !b.saving) {
            super::canvas_view::close(ctx);
        }
        if !on("bases")
            && super::table::is_open(ctx)
            && super::table::view(ctx)
                .base
                .as_ref()
                .is_none_or(|b| !b.dirty && !b.saving)
        {
            super::table::store(ctx, Default::default());
        }
        let spell = on("spellcheck");
        if !spell && !self.shell.spell_forced {
            super::palette::set_view_flag(ctx, super::palette::VIEW_NO_SPELLCHECK, true);
            self.shell.spell_forced = true;
        } else if spell && self.shell.spell_forced {
            let wanted = self.notebook_settings.settings.editor.spellcheck;
            super::palette::set_view_flag(ctx, super::palette::VIEW_NO_SPELLCHECK, !wanted);
            self.shell.spell_forced = false;
        }
    }

    /// Hide the commands of features that are off (`current_entries`).
    pub(super) fn shell_hide_features(&self, entries: &mut Vec<Entry>) {
        let f = &self.notebook_settings.settings.features;
        if f.off.is_empty() {
            return;
        }
        entries.retain(|e| feature_of(&e.command).is_none_or(|k| f.on(k)));
    }

    // ------------------------------------------------------------ palette

    pub(super) fn shell_entries(&mut self, _ctx: &egui::Context) -> Vec<Entry> {
        let no_note = self.current.is_none().then_some("Open a note first");
        let no_vault = self.vault.is_none().then_some("Open a notebook first");
        let entry = |cmd, title: &str, shortcut, unavailable| Entry {
            command: Command::Shell(cmd),
            title: title.to_owned(),
            shortcut,
            unavailable,
        };
        let size = self.notebook_settings.settings.text_size();
        use crate::settings::{DEFAULT_TEXT_SIZE, MAX_TEXT_SIZE, MIN_TEXT_SIZE};
        let mut out = vec![
            entry(Cmd::Back, "Go back", "⌘[", no_note),
            entry(Cmd::Forward, "Go forward", "⌘]", no_note),
            entry(Cmd::NextTab, "Next tab", "⌃Tab", no_vault),
            entry(Cmd::PreviousTab, "Previous tab", "⌃⇧Tab", no_vault),
            entry(Cmd::FullScreen, "Toggle full screen", "⌃⌘F", None),
            entry(
                Cmd::TextSize(1),
                "Increase text size",
                "",
                no_vault.or((size >= MAX_TEXT_SIZE).then_some("Text is at its largest")),
            ),
            entry(
                Cmd::TextSize(-1),
                "Decrease text size",
                "",
                no_vault.or((size <= MIN_TEXT_SIZE).then_some("Text is at its smallest")),
            ),
            entry(
                Cmd::TextSize(0),
                "Reset text size",
                "",
                no_vault.or(((size - DEFAULT_TEXT_SIZE).abs() < f32::EPSILON)
                    .then_some("Text is at its default size")),
            ),
            entry(Cmd::CopyUri, "Copy note URI", "", no_note),
            entry(Cmd::OpenFile, "Open file…", "", None),
            entry(Cmd::ManageNotebooks, "Manage notebooks…", "", None),
            entry(Cmd::Help, "Note Lab help", "", None),
            entry(Cmd::ReleaseNotes, "Release notes", "", None),
            entry(Cmd::DebugInfo, "Copy debug info", "", None),
            entry(Cmd::Reload, "Reload app state", "", None),
        ];
        if self.shell.files.active().is_some() {
            out.push(entry(Cmd::CloseFile, "Close this outside file", "", None));
        }
        out
    }

    pub(super) fn run_shell(&mut self, ctx: &egui::Context, cmd: Cmd) {
        match cmd {
            Cmd::Back | Cmd::Forward => self.travel(cmd == Cmd::Forward),
            Cmd::NextTab | Cmd::PreviousTab => {
                super::workbench_view::change(ctx, |w| w.step(cmd == Cmd::NextTab));
                self.activate(ctx);
            }
            Cmd::FullScreen => {
                let full = ctx.input(|i| i.viewport().fullscreen.unwrap_or(false));
                ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(!full));
            }
            Cmd::TextSize(step) => self.step_text_size(ctx, step),
            Cmd::CopyUri => self.copy_note_uri(ctx),
            Cmd::OpenFile => {
                if let Some(path) = pick_markdown(ctx) {
                    self.open_outside(ctx, &path);
                }
            }
            Cmd::ManageNotebooks => self.shell.manage = Some(Manage::default()),
            Cmd::Help => self.shell.help = Some(help::Viewer::help()),
            Cmd::ReleaseNotes => self.shell.help = Some(help::Viewer::release_notes()),
            Cmd::DebugInfo => {
                let info = self.debug_info(ctx);
                ctx.copy_text(info);
                self.notice = Some(
                    "Copied debug info: version, system, graphics, notebook size and settings. It holds no note text.".into(),
                );
            }
            Cmd::Reload => self.reload_app_state(ctx),
            Cmd::CloseFile => self.close_standalone(ctx),
        }
    }

    /// One point larger or smaller, or back to the default.
    fn step_text_size(&mut self, ctx: &egui::Context, step: i8) {
        use crate::settings::{DEFAULT_TEXT_SIZE, MAX_TEXT_SIZE, MIN_TEXT_SIZE};
        let mut next = self.notebook_settings.settings.clone();
        let size = next.text_size();
        next.appearance.text_size = match step {
            0 => DEFAULT_TEXT_SIZE,
            s => (size + f32::from(s)).clamp(MIN_TEXT_SIZE, MAX_TEXT_SIZE),
        };
        self.change_settings(ctx, next);
    }

    /// ⌘-scroll (or a pinch) over notes changes the text size, when on.
    fn shell_zoom(&mut self, ctx: &egui::Context) {
        if !self.notebook_settings.settings.look.scroll_text_size
            || self.vault.is_none()
            || self.mode == Mode::Map
            || super::canvas_view::is_open(ctx)
        {
            self.shell.zoom = 0.0;
            return;
        }
        let z = ctx.input(|i| i.zoom_delta());
        if (z - 1.0).abs() < 1e-4 || !z.is_finite() || z <= 0.0 {
            return;
        }
        self.shell.zoom += z.ln();
        if self.shell.zoom.abs() >= 0.08 {
            let step = if self.shell.zoom > 0.0 { 1 } else { -1 };
            self.shell.zoom = 0.0;
            self.step_text_size(ctx, step);
        }
    }

    fn copy_note_uri(&mut self, ctx: &egui::Context) {
        let (Some(v), Some(id)) = (&self.vault, &self.current) else {
            return;
        };
        let Some(path) = self
            .snapshot
            .as_ref()
            .and_then(|s| s.note(id).ok())
            .map(|n| n.path.clone())
        else {
            return;
        };
        let name = v
            .root()
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let link = uri::note_uri(&name, &path);
        ctx.copy_text(link.clone());
        self.notice = Some(format!("Copied {link}"));
    }

    /// Built-in chords of this slice's commands (custom ones run through
    /// the hotkeys), and ⌘S for an outside file.
    fn shell_keys(&mut self, ctx: &egui::Context) {
        if self.shell.files.active().is_some()
            && ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::S))
        {
            self.save_standalone(ctx, true);
        }
        let Some(full) = super::hotkeys::Chord::parse("⌃⌘F") else {
            return;
        };
        let custom = &self.notebook_settings.settings.hotkeys;
        // A custom shortcut list (for this command or another taking the
        // chord) is the hotkeys' business; the built-in chord acts otherwise.
        let taken = custom.contains_key(&Cmd::FullScreen.id())
            || custom
                .values()
                .flatten()
                .filter_map(|c| super::hotkeys::Chord::parse(c))
                .any(|c| c == full);
        if !taken && take_chord(ctx, full) {
            self.run_shell(ctx, Cmd::FullScreen);
        }
    }

    // ------------------------------------------------------------ links

    fn known_notebooks(&self) -> Vec<String> {
        self.workbench
            .app
            .recent
            .iter()
            .map(|r| r.path.clone())
            .collect()
    }

    /// A `notelab://` link, from the system or a test.
    pub(super) fn handle_uri(&mut self, ctx: &egui::Context, text: &str, background: bool) {
        let request = match uri::parse(text) {
            Ok(r) => r,
            Err(e) => {
                self.notice = Some(format!("Note Lab did not follow a link: {e}"));
                return;
            }
        };
        let features = &self.notebook_settings.settings.features;
        let off = match request.action {
            uri::Action::Daily => !features.on("daily_notes"),
            uri::Action::Unique => !features.on("unique_notes"),
            _ => false,
        };
        if off {
            self.uri_failed(
                ctx,
                &request,
                "That feature is turned off in Settings → Features.",
            );
            return;
        }
        let open = self.vault.as_ref().map(|v| v.root().to_path_buf());
        let target = match uri::resolve_vault(
            request.vault.as_deref(),
            open.as_deref(),
            &self.known_notebooks(),
        ) {
            Ok(t) => t,
            Err(e) => {
                self.uri_failed(ctx, &request, &e);
                return;
            }
        };
        if open.as_deref() != Some(target.as_path()) {
            if self.busy.is_some() || self.dirty() {
                self.uri_failed(
                    ctx,
                    &request,
                    "Save or keep your writing first; the link names another notebook.",
                );
                return;
            }
            if !target.is_dir() {
                self.uri_failed(ctx, &request, "That notebook's folder is no longer there.");
                return;
            }
            self.open(ctx, target.clone(), DraftCheckpoint::default());
        }
        self.shell.pending = Some((request, target, background));
    }

    /// Carry out a link once its notebook is open and ready.
    fn pending_uri_step(&mut self, ctx: &egui::Context) {
        let Some((_, target, _)) = &self.shell.pending else {
            return;
        };
        let ready = self.busy.is_none()
            && self.snapshot.is_some()
            && self.vault.as_ref().is_some_and(|v| v.root() == target)
            && self
                .notebook_settings
                .loaded_for(target, self.notebook_epoch);
        if !ready {
            // A notebook that failed to open leaves the link behind.
            if self.busy.is_none() && self.vault.as_ref().is_none_or(|v| v.root() != target) {
                if let Some((request, _, _)) = self.shell.pending.take() {
                    self.uri_failed(ctx, &request, "The link's notebook could not be opened.");
                }
            }
            return;
        }
        let Some((request, target, background)) = self.shell.pending.take() else {
            return;
        };
        let trusted = target
            .to_str()
            .is_some_and(|p| crate::session::trusts(&self.workbench.app, p));
        if request.action.creates() && background && !trusted {
            self.shell.confirm = Some(PendingUri {
                request,
                notebook: target,
                dont_ask: false,
            });
            return;
        }
        self.perform_uri(ctx, request);
    }

    fn perform_uri(&mut self, ctx: &egui::Context, request: uri::Request) {
        let Some(s) = self.snapshot.clone() else {
            return;
        };
        let vault_name = self
            .vault
            .as_ref()
            .and_then(|v| v.root().file_name())
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        match &request.action {
            uri::Action::Open { file } => {
                let paths: Vec<&str> = s.notes.iter().map(|n| n.path.as_str()).collect();
                let titles: Vec<&str> = s.notes.iter().map(|n| n.title.as_str()).collect();
                match uri::resolve_note(&paths, &titles, file) {
                    Ok(i) => {
                        let (id, path) = (s.notes[i].id.clone(), s.notes[i].path.clone());
                        self.shell.files.deactivate();
                        self.select(&id);
                        self.uri_succeeded(ctx, &request, &vault_name, &path);
                    }
                    Err(e) => self.uri_failed(ctx, &request, &e),
                }
            }
            uri::Action::Search { query } => {
                self.shell.files.deactivate();
                self.query = query.clone();
                self.show_search();
                self.uri_succeeded(ctx, &request, &vault_name, "");
            }
            uri::Action::Daily => {
                self.shell.files.deactivate();
                self.open_daily(ctx);
                self.uri_succeeded(ctx, &request, &vault_name, "");
            }
            uri::Action::Unique => {
                self.shell.files.deactivate();
                self.new_unique_note(ctx);
                self.uri_succeeded(ctx, &request, &vault_name, "");
            }
            uri::Action::New { name, content } => {
                if self.busy.is_some() {
                    self.uri_failed(ctx, &request, "Note Lab is busy; try the link again.");
                    return;
                }
                let Some(v) = self.vault.clone() else {
                    return;
                };
                // Never replace a note: a taken name gets a number.
                let taken = s.notes.iter().any(|n| n.path.eq_ignore_ascii_case(name));
                let path = if taken {
                    super::daily::copy_path(&s.notes, name)
                } else {
                    name.clone()
                };
                if let Some((folder, _)) = path.rsplit_once('/') {
                    if !v.root().join(folder).is_dir() {
                        let why = format!("The folder {folder} is not in this notebook.");
                        self.uri_failed(ctx, &request, &why);
                        return;
                    }
                }
                let content = content.clone();
                let (success, error) = (request.success.clone(), request.error.clone());
                self.job(ctx, "Creating note", move || {
                    AppEvent::Shell(Done::Created {
                        result: v
                            .create(&path, &content)
                            .and_then(|note| Ok((note, v.snapshot()?))),
                        vault: vault_name,
                        success,
                        error,
                    })
                });
            }
        }
    }

    pub(super) fn shell_done(&mut self, ctx: &egui::Context, done: Done) {
        match done {
            Done::Created {
                result,
                vault,
                success,
                error,
            } => match result {
                Ok((note, snapshot)) => {
                    self.apply_snapshot(snapshot);
                    self.shell.files.deactivate();
                    self.select(&note.id);
                    self.notice = Some(format!("A link made {}.", note.path));
                    if let Some(cb) = success {
                        let url = cb.with(&[
                            ("name", &note.path),
                            ("url", &uri::note_uri(&vault, &note.path)),
                        ]);
                        self.open_callback(ctx, &cb, url);
                    }
                }
                Err(e) => {
                    let message = format!("A link could not make its note: {e}");
                    if let Some(cb) = error {
                        let url = cb.with(&[("errorMessage", &e.to_string())]);
                        self.open_callback(ctx, &cb, url);
                    }
                    self.notice = Some(message);
                }
            },
        }
    }

    fn uri_succeeded(&mut self, ctx: &egui::Context, r: &uri::Request, vault: &str, path: &str) {
        if let Some(cb) = &r.success {
            let mut params: Vec<(&str, String)> = Vec::new();
            if !path.is_empty() {
                params.push(("name", path.to_owned()));
                params.push(("url", uri::note_uri(vault, path)));
            }
            let borrowed: Vec<(&str, &str)> =
                params.iter().map(|(k, v)| (*k, v.as_str())).collect();
            let url = cb.with(&borrowed);
            self.open_callback(ctx, cb, url);
        }
    }

    fn uri_failed(&mut self, ctx: &egui::Context, r: &uri::Request, why: &str) {
        self.notice = Some(format!("Note Lab did not follow a link: {why}"));
        if let Some(cb) = &r.error {
            let url = cb.with(&[("errorMessage", why)]);
            self.open_callback(ctx, cb, url);
        }
    }

    /// Open a callback link: web links at once, another app's scheme only
    /// once the user allowed it.
    fn open_callback(&mut self, ctx: &egui::Context, cb: &uri::Callback, url: String) {
        match cb.kind() {
            uri::CallbackKind::Web => self.launch_link(ctx, &url),
            uri::CallbackKind::Custom(scheme) => {
                if crate::session::allows_scheme(&self.workbench.app, &scheme) {
                    self.launch_link(ctx, &url);
                } else {
                    self.shell.scheme = Some((scheme, url));
                }
            }
        }
    }

    fn launch_link(&mut self, ctx: &egui::Context, url: &str) {
        let _ = ctx;
        #[cfg(test)]
        self.shell.opened.push(url.to_owned());
        #[cfg(all(target_os = "macos", not(test)))]
        if !appkit::open_link(url) {
            self.notice = Some("The callback link could not be opened.".into());
        }
        #[cfg(all(not(target_os = "macos"), not(test)))]
        ctx.open_url(egui::OpenUrl::new_tab(url));
    }

    // ------------------------------------------------------------ dialogs

    pub(super) fn shell_dialogs(&mut self, ctx: &egui::Context) {
        self.uri_dialog(ctx);
        self.scheme_dialog(ctx);
        self.help_dialog(ctx);
        self.manage_dialog(ctx);
    }

    fn uri_dialog(&mut self, ctx: &egui::Context) {
        let Some(pending) = self.shell.confirm.as_mut() else {
            return;
        };
        let what = match &pending.request.action {
            uri::Action::New { name, content } => format!(
                "A link asks to create {name} ({} of text) in {}.",
                bytes_text(content.len()),
                pending.notebook.display()
            ),
            uri::Action::Daily => format!(
                "A link asks to open or create today's daily note in {}.",
                pending.notebook.display()
            ),
            _ => format!(
                "A link asks to create a new unique note in {}.",
                pending.notebook.display()
            ),
        };
        let mut create = false;
        let mut cancel = false;
        let response = chrome::modal(
            ctx,
            "shell_uri_confirm",
            "Create a note from a link?",
            460.0,
            |ui| {
                ui.add(egui::Label::new(RichText::new(&what).size(13.5).color(ink())).wrap());
                ui.add_space(6.0);
                chrome::note(
                ui,
                "It arrived while Note Lab was in the background. Nothing is created unless you agree.",
            );
                ui.add_space(8.0);
                ui.checkbox(&mut pending.dont_ask, "Don't ask again for this notebook");
                chrome::footer(ui, |ui| {
                    create = ui
                        .add(chrome::Action::new("Create note").role(chrome::Role::Primary))
                        .clicked();
                    cancel = ui.add(chrome::Action::new("Cancel")).clicked();
                });
            },
        );
        if create {
            let Some(p) = self.shell.confirm.take() else {
                return;
            };
            if p.dont_ask {
                if let Some(path) = p.notebook.to_str().map(str::to_owned) {
                    self.update_app_state(move |s| crate::session::trust_notebook(s, &path));
                }
            }
            self.perform_uri(ctx, p.request);
        } else if cancel || response.should_close() {
            if let Some(p) = self.shell.confirm.take() {
                self.uri_failed(ctx, &p.request, "Cancelled.");
            }
        }
    }

    fn scheme_dialog(&mut self, ctx: &egui::Context) {
        if self.shell.confirm.is_some() {
            return;
        }
        let Some((scheme, url)) = self.shell.scheme.clone() else {
            return;
        };
        let mut allow = false;
        let mut cancel = false;
        let shown: String = url.chars().take(160).collect();
        let response = chrome::modal(
            ctx,
            "shell_scheme_confirm",
            "Open a link to another app?",
            460.0,
            |ui| {
                ui.add(
                    egui::Label::new(
                        RichText::new(format!(
                            "A notelab:// link asks Note Lab to open a {scheme}: link afterwards:"
                        ))
                        .size(13.5)
                        .color(ink()),
                    )
                    .wrap(),
                );
                ui.add_space(4.0);
                ui.add(
                    egui::Label::new(RichText::new(shown).size(12.5).monospace().color(muted()))
                        .wrap(),
                );
                ui.add_space(6.0);
                chrome::note(
                    ui,
                    "Allowing it lets later links of this kind open without asking.",
                );
                chrome::footer(ui, |ui| {
                    allow = ui
                        .add(
                            chrome::Action::new(&format!("Allow {scheme}: links"))
                                .role(chrome::Role::Primary),
                        )
                        .clicked();
                    cancel = ui.add(chrome::Action::new("Don't open")).clicked();
                });
            },
        );
        if allow {
            self.shell.scheme = None;
            let kept = scheme.clone();
            self.update_app_state(move |s| crate::session::allow_scheme(s, &kept));
            self.launch_link(ctx, &url);
        } else if cancel || response.should_close() {
            self.shell.scheme = None;
        }
    }

    // ------------------------------------------------------------ notebooks

    /// The opening screen's way into the Manage notebooks dialog.
    pub(super) fn manage_notebooks_button(&mut self, ui: &mut egui::Ui) {
        if self.workbench.app.recent.is_empty() {
            return;
        }
        ui.add_space(4.0);
        if ui
            .add(
                chrome::Action::new("Manage notebooks…")
                    .role(chrome::Role::Quiet)
                    .small(),
            )
            .clicked()
        {
            self.shell.manage = Some(Manage::default());
        }
    }

    fn manage_dialog(&mut self, ctx: &egui::Context) {
        let Some(mut manage) = self.shell.manage.take() else {
            return;
        };
        let rows = self.workbench.app.recent.clone();
        let open_root = self.vault.as_ref().map(|v| v.root().to_path_buf());
        let mut keep = true;
        let mut action: Option<(&'static str, String)> = None;
        chrome::dialog(
            ctx,
            "shell_manage_notebooks",
            "Manage notebooks",
            620.0,
            chrome::Place::Centre,
            Some(&mut keep),
            |ui| {
                if rows.is_empty() {
                    chrome::note(ui, "No notebooks are listed yet. Open one to add it here.");
                }
                egui::ScrollArea::vertical().max_height(360.0).show(ui, |ui| {
                    for (i, r) in rows.iter().enumerate() {
                        let path = PathBuf::from(&r.path);
                        let name = path
                            .file_name()
                            .map_or_else(|| r.path.clone(), |n| n.to_string_lossy().into_owned());
                        let present = path.is_dir();
                        let is_open = open_root.as_deref() == Some(path.as_path());
                        ui.push_id(("manage_row", i), |ui| {
                            ui.separator();
                            if let Some((editing, typed)) = manage.renaming.as_mut() {
                                if *editing == r.path {
                                    ui.horizontal(|ui| {
                                        let field = ui.add(
                                            chrome::text_field(typed, "New name")
                                                .id_salt("manage_rename")
                                                .desired_width(260.0),
                                        );
                                        field.widget_info(|| {
                                            egui::WidgetInfo::labeled(egui::WidgetType::TextEdit, true, "New notebook name")
                                        });
                                        if ui.add(chrome::Action::new("Rename").role(chrome::Role::Primary).small()).clicked()
                                            || (field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)))
                                        {
                                            action = Some(("rename", r.path.clone()));
                                        }
                                        if ui.add(chrome::Action::new("Cancel").small()).clicked() {
                                            action = Some(("cancel", r.path.clone()));
                                        }
                                    });
                                    return;
                                }
                            }
                            ui.allocate_ui_with_layout(
                                Vec2::new(ui.available_width(), 40.0),
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    let button = |ui: &mut egui::Ui, text: &str, label: String, enabled: bool| {
                                        let r = ui.add_enabled(enabled, chrome::Action::new(text).role(chrome::Role::Quiet).small());
                                        r.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, enabled, &label));
                                        r.clicked()
                                    };
                                    if button(ui, "Forget", format!("Forget {name}"), true) {
                                        action = Some(("forget", r.path.clone()));
                                    }
                                    if button(ui, "Move…", format!("Move {name}"), present && !is_open) {
                                        action = Some(("move", r.path.clone()));
                                    }
                                    if button(ui, "Rename…", format!("Rename {name}"), present && !is_open) {
                                        action = Some(("start", r.path.clone()));
                                    }
                                    if button(ui, "Reveal", format!("Reveal {name} in Finder"), present) {
                                        action = Some(("reveal", r.path.clone()));
                                    }
                                    ui.with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
                                        ui.add(egui::Label::new(RichText::new(&name).size(13.5).color(ink())).truncate());
                                        let detail = if !present {
                                            format!("Missing: {}", r.path)
                                        } else if is_open {
                                            format!("Open now · {}", r.path)
                                        } else {
                                            r.path.clone()
                                        };
                                        ui.add(egui::Label::new(RichText::new(detail).size(11.5).color(if present { muted() } else { red() })).truncate());
                                    });
                                },
                            );
                        });
                    }
                });
                if let Some(error) = &manage.error {
                    ui.add_space(6.0);
                    ui.label(RichText::new(error).size(13.0).color(red()));
                }
                ui.add_space(6.0);
                chrome::note(
                    ui,
                    "Renaming and moving change the folder itself (open notebooks cannot). Forgetting only takes it off this list.",
                );
            },
        );
        let open: Vec<PathBuf> = open_root.into_iter().collect();
        match action {
            Some(("forget", path)) => {
                self.forget_notebook(path);
                manage.error = None;
            }
            Some(("reveal", path)) => {
                if let Err(e) = super::open_with::reveal_folder(ctx, Path::new(&path)) {
                    manage.error = Some(format!("Could not show it in Finder: {e}"));
                }
            }
            Some(("start", path)) => {
                let name = Path::new(&path)
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default();
                manage.renaming = Some((path, name));
                manage.error = None;
            }
            Some(("cancel", _)) => manage.renaming = None,
            Some(("rename", path)) => {
                let typed = manage
                    .renaming
                    .as_ref()
                    .map(|r| r.1.clone())
                    .unwrap_or_default();
                match crate::notebooks::plan_rename(Path::new(&path), typed.trim(), &open)
                    .and_then(|plan| crate::notebooks::execute(&plan, &open).map(|()| plan))
                {
                    Ok(plan) => {
                        manage.renaming = None;
                        manage.error = None;
                        self.notebook_moved(&plan);
                    }
                    Err(e) => manage.error = Some(e.to_string()),
                }
            }
            Some(("move", path)) => {
                if let Some(into) = pick_folder(ctx) {
                    match crate::notebooks::plan_move(Path::new(&path), &into, &open)
                        .and_then(|plan| crate::notebooks::execute(&plan, &open).map(|()| plan))
                    {
                        Ok(plan) => {
                            manage.error = None;
                            self.notebook_moved(&plan);
                        }
                        Err(e) => manage.error = Some(e.to_string()),
                    }
                }
            }
            _ => {}
        }
        if keep && !ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.shell.manage = Some(manage);
        }
    }

    fn notebook_moved(&mut self, plan: &crate::notebooks::Plan) {
        let (Some(from), Some(to)) = (plan.from.to_str(), plan.to.to_str()) else {
            return;
        };
        let (from, to) = (from.to_owned(), to.to_owned());
        self.notice = Some(format!("The notebook is now at {to}."));
        self.update_app_state(move |s| crate::notebooks::follow_move(s, &from, &to));
        self.workbench.present = self
            .workbench
            .app
            .recent
            .iter()
            .map(|r| Path::new(&r.path).is_dir())
            .collect();
    }

    fn reload_app_state(&mut self, ctx: &egui::Context) {
        self.flush_settings();
        self.notebook_settings.reload();
        self.load_app_state();
        self.reload_session();
        self.shell.theme.forget();
        self.shell.menu_at = None;
        let _ = ctx;
        self.notice =
            Some("Reloaded the notebook's settings and session, and the list of notebooks.".into());
    }
}

/// Take one key press making exactly `chord` out of this frame's input.
fn take_chord(ctx: &egui::Context, chord: super::hotkeys::Chord) -> bool {
    ctx.input_mut(|i| {
        let at = i.events.iter().position(|e| {
            matches!(e, egui::Event::Key { key, pressed: true, modifiers, .. }
                if super::hotkeys::Chord::from_event(*key, *modifiers) == chord)
        });
        at.map(|at| i.events.remove(at)).is_some()
    })
}

fn bytes_text(n: usize) -> String {
    if n < 1024 {
        format!("{n} bytes")
    } else {
        format!("{:.1} KiB", n as f64 / 1024.0)
    }
}

/// A Markdown file chosen in the system's open dialog (tests: what they set).
#[cfg(not(test))]
fn pick_markdown(_ctx: &egui::Context) -> Option<PathBuf> {
    rfd::FileDialog::new()
        .set_title("Open a Markdown file")
        .add_filter("Markdown", &crate::outside::EXTENSIONS)
        .pick_file()
}
#[cfg(not(test))]
fn pick_folder(_ctx: &egui::Context) -> Option<PathBuf> {
    rfd::FileDialog::new()
        .set_title("Move the notebook into…")
        .pick_folder()
}
#[cfg(test)]
pub(super) fn test_pick_id() -> egui::Id {
    egui::Id::new("shell_test_pick")
}
#[cfg(test)]
fn pick_markdown(ctx: &egui::Context) -> Option<PathBuf> {
    ctx.data_mut(|d| d.remove_temp::<PathBuf>(test_pick_id()))
}
#[cfg(test)]
fn pick_folder(ctx: &egui::Context) -> Option<PathBuf> {
    ctx.data_mut(|d| d.remove_temp::<PathBuf>(test_pick_id()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shell_commands_have_stable_distinct_ids() {
        let all = [
            Cmd::Back,
            Cmd::Forward,
            Cmd::NextTab,
            Cmd::PreviousTab,
            Cmd::FullScreen,
            Cmd::TextSize(1),
            Cmd::TextSize(-1),
            Cmd::TextSize(0),
            Cmd::CopyUri,
            Cmd::OpenFile,
            Cmd::ManageNotebooks,
            Cmd::Help,
            Cmd::ReleaseNotes,
            Cmd::DebugInfo,
            Cmd::Reload,
            Cmd::CloseFile,
        ];
        let ids: std::collections::BTreeSet<String> = all.iter().map(|c| c.id()).collect();
        assert_eq!(ids.len(), all.len());
        assert_eq!(
            super::super::hotkeys::command_id(
                Command::Shell(Cmd::TextSize(1)),
                None,
                &[],
                &[],
                &[]
            ),
            "IncreaseTextSize"
        );
    }

    #[test]
    fn the_queue_is_bounded_and_drains_in_order() {
        let q = Queue::default();
        for i in 0..(MAX_QUEUED + 5) {
            q.push(Event::Menu(i));
        }
        let got = q.drain();
        assert_eq!(got.len(), MAX_QUEUED);
        assert_eq!(got[0], Event::Menu(5));
        assert!(q.drain().is_empty());
        // Another thread can push while the app drains.
        let shared = q.clone();
        std::thread::spawn(move || shared.push(Event::OpenFile("/x.md".into())))
            .join()
            .unwrap();
        assert_eq!(q.drain(), vec![Event::OpenFile("/x.md".into())]);
    }

    #[test]
    fn features_hide_their_commands() {
        use super::super::workflow_view::Act as F;
        assert_eq!(feature_of(&Command::NewCanvas), Some("canvas"));
        assert_eq!(
            feature_of(&Command::Workflow(F::CanvasJump)),
            Some("canvas")
        );
        assert_eq!(feature_of(&Command::Daily(-1)), Some("daily_notes"));
        assert_eq!(feature_of(&Command::Table), Some("bases"));
        assert_eq!(feature_of(&Command::Present), Some("slides"));
        assert_eq!(feature_of(&Command::NewNote), None);
        assert_eq!(
            feature_of(&Command::View(super::super::palette::VIEW_NO_SPELLCHECK)),
            Some("spellcheck")
        );
        // Every feature key used here is one Settings lists.
        let keys: Vec<&str> = crate::settings_shell::FEATURES
            .iter()
            .map(|f| f.0)
            .collect();
        for c in [
            Command::Daily(0),
            Command::Template(0),
            Command::UniqueNote,
            Command::Merge,
            Command::Present,
            Command::NewCanvas,
            Command::NewBase,
            Command::Bookmarks,
            Command::Graph,
            Command::Workbench(super::super::workbench_view::Act::LinkedOutline),
            Command::Sidebar(true),
            Command::History,
        ] {
            assert!(keys.contains(&feature_of(&c).unwrap()), "{c:?}");
        }
    }
}
