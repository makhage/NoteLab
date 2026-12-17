//! Settings (⌘, or "Open settings"): appearance, writing, files, daily
//! notes, templates and shortcuts, kept per notebook in
//! `.note-lab/settings.json`.
//!
//! The file is read when a notebook opens and written a moment after a
//! change (and at once when the dialog closes, the notebook changes or the
//! app quits), off the UI thread, revision-checked: a file changed by
//! another window is never overwritten; the choices then last for this
//! session and a notice says so. Fields from newer builds are kept.
//!
//! The editor switches still live where the editor reads them (egui memory
//! flags, `palette::VIEW_*`): settings set them when a notebook opens, and
//! the palette's toggles write back to settings, so both stay in step.
use super::hotkeys::{Capture, Chord};
use super::palette;
use super::shell_view::{jump_page, jumped};
use super::*;
use crate::settings::{clean_folder, SavedSettings, Settings, DEFAULT_TEXT_SIZE};
use chrome::{Action, Role};

/// Quiet time after a change before it is written.
const SAVE_AFTER: Duration = Duration::from_millis(400);

/// The open notebook's settings and their saving.
#[derive(Default)]
pub(super) struct Store {
    /// The notebook (folder, open count) these settings belong to.
    key: Option<(PathBuf, u64)>,
    pub settings: Settings,
    /// What the file holds (as of `revision`).
    saved: Settings,
    revision: Option<String>,
    vault: Option<Vault>,
    changed: Option<Instant>,
    inflight: Option<mpsc::Receiver<(Settings, crate::Result<SavedSettings>)>>,
    /// Why changes are not written (a damaged file, a newer format, a file
    /// changed elsewhere); they still apply for this session.
    blocked: Option<String>,
    loaded_any: bool,
    /// Fonts installed with the serif reading face, and whether that has
    /// taken effect (fonts change at the start of the next frame).
    serif_installed: bool,
    serif_ready: bool,
    serif_since: u64,
    /// Open today's daily note once the notebook is ready.
    pending_daily: bool,
    /// The accent and text scale the window's styles were last built with
    /// (`None`: as `configure_style` built them, the defaults).
    styled: Option<(usize, f32)>,
    pub builtins: Option<Arc<Vec<(String, Vec<Chord>)>>>,
    pub capture: Option<Capture>,
    /// Shell slice: the chord being captured joins the command's others.
    pub capture_add: bool,
    dialog: Option<Dialog>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Page {
    #[default]
    Appearance,
    Editor,
    Files,
    Daily,
    Templates,
    Hotkeys,
    /// Workflow slice.
    Workflow,
    Canvas,
    /// Editing slice: learned spelling words.
    Spelling,
    /// Panes slice: backlinks in the document, page previews.
    Panes,
    /// Shell slice: optional features.
    Features,
    /// Toolbar slice: the editing toolbar.
    Toolbar,
}
const PAGES: [(Page, &str); 12] = [
    (Page::Appearance, "Appearance"),
    (Page::Editor, "Writing"),
    (Page::Spelling, "Spelling"),
    (Page::Files, "Files"),
    (Page::Daily, "Daily notes"),
    (Page::Templates, "Templates"),
    (Page::Hotkeys, "Hotkeys"),
    (Page::Workflow, "Workflow"),
    (Page::Canvas, "Canvas"),
    (Page::Panes, "Panes"),
    (Page::Toolbar, "Toolbar"),
    (Page::Features, "Features"),
];

#[derive(Default)]
struct Dialog {
    page: Page,
    /// Text being typed into a field, by field.
    drafts: BTreeMap<&'static str, String>,
    errors: BTreeMap<&'static str, String>,
    filter: String,
    /// Shell slice: the search box, a row being brought into view, and the
    /// Hotkeys page's filter.
    search: String,
    jump: Option<super::shell_view::Jump>,
    hotkey_filter: super::hotkeys::Filter,
}

/// A theme word as egui's preference; anything unknown follows the system.
fn theme_preference(word: &str) -> egui::ThemePreference {
    match word {
        "light" => egui::ThemePreference::Light,
        "dark" => egui::ThemePreference::Dark,
        _ => egui::ThemePreference::System,
    }
}
fn theme_word(pref: egui::ThemePreference) -> &'static str {
    match pref {
        egui::ThemePreference::Light => "light",
        egui::ThemePreference::Dark => "dark",
        egui::ThemePreference::System => "system",
    }
}

/// The palette flags behind the writing switches: (flag, setting on).
fn editor_flags(s: &Settings) -> [(&'static str, bool); 4] {
    let e = &s.editor;
    [
        (palette::VIEW_NO_SPELLCHECK, e.spellcheck),
        (palette::VIEW_NO_AUTOPAIR, e.auto_pair),
        (palette::VIEW_NO_SMART_LISTS, e.smart_lists),
        (palette::VIEW_WIDE_TEXT, e.readable_line_length),
    ]
}

/// How daily notes are named and found.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct DailyRules {
    /// Empty: the folder that already holds most daily notes.
    pub folder: String,
    pub format: String,
    /// A note path; empty: `Daily`/`Daily note` in the templates folder.
    pub template: String,
}
impl Default for DailyRules {
    fn default() -> Self {
        let d = crate::settings::Daily::default();
        Self {
            folder: d.folder,
            format: d.format,
            template: d.template,
        }
    }
}
/// Patterns for `{{date}}` and `{{time}}`.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Formats {
    pub date: String,
    pub time: String,
}
impl Default for Formats {
    fn default() -> Self {
        let t = crate::settings::Templates::default();
        Self {
            date: t.date_format,
            time: t.time_format,
        }
    }
}

impl Store {
    /// Session slice: whether this notebook's settings are loaded (the
    /// session restores after them, to know what to open).
    pub(super) fn loaded_for(&self, root: &std::path::Path, epoch: u64) -> bool {
        self.key
            .as_ref()
            .is_some_and(|(r, e)| r.as_path() == root && *e == epoch)
    }
    /// Whether these settings are the ones read for this notebook (workflow slice).
    pub(super) fn ready_for(&self, root: &std::path::Path, epoch: u64) -> bool {
        self.key
            .as_ref()
            .is_some_and(|(r, e)| r == root && *e == epoch)
    }
    /// The templates folder (a newer or invalid value falls back to `Templates`).
    pub(super) fn templates_folder(&self) -> String {
        match clean_folder(&self.settings.templates.folder) {
            Ok(f) if !f.is_empty() => f,
            _ => crate::settings::Templates::default().folder,
        }
    }
    /// Links slice: how new links are written.
    pub(super) fn link_style(&self) -> crate::link_format::LinkStyle {
        self.settings.files.link_style()
    }
    /// Files slice: where a file attached to `note` goes ("" is the
    /// notebook folder), following the attachment location setting.
    pub(super) fn attachments_folder_for(&self, note: Option<&str>) -> String {
        let f = &self.settings.files;
        let sub = clean_folder(&f.attachment_subfolder).unwrap_or_default();
        crate::files::attachment_folder(
            crate::files::AttachmentPlace::from_word(&f.attachment_place),
            &self.attachments_folder(),
            &sub,
            note,
        )
    }
    pub(super) fn attachments_folder(&self) -> String {
        match clean_folder(&self.settings.files.attachments) {
            Ok(f) if !f.is_empty() => f,
            _ => crate::storage::ATTACHMENT_FOLDER.to_owned(),
        }
    }
    pub(super) fn formats(&self) -> Formats {
        let t = &self.settings.templates;
        let usable = |p: &str| crate::date_format::check_length(p).is_ok();
        let default = Formats::default();
        Formats {
            date: if usable(&t.date_format) {
                t.date_format.clone()
            } else {
                default.date
            },
            time: if usable(&t.time_format) {
                t.time_format.clone()
            } else {
                default.time
            },
        }
    }
    pub(super) fn daily(&self) -> DailyRules {
        let d = &self.settings.daily;
        DailyRules {
            folder: clean_folder(&d.folder).unwrap_or_default(),
            format: if crate::date_format::check_daily(&d.format).is_ok() {
                d.format.clone()
            } else {
                crate::settings::Daily::default().format
            },
            template: d.template.trim().to_owned(),
        }
    }
    /// Shell slice ("Reload app state"): read the settings file again on the
    /// next frame (a pending change is written first).
    pub(super) fn reload(&mut self) {
        self.key = None;
    }
    /// Shell slice: whether the serif reading face is installed in the fonts.
    pub(super) fn serif_installed(&self) -> bool {
        self.serif_installed
    }
    /// Whether a change is waiting to be written (tests and the dialog).
    pub(super) fn pending(&self) -> bool {
        self.blocked.is_none() && (self.settings != self.saved || self.inflight.is_some())
    }
    fn status(&self) -> String {
        match &self.blocked {
            Some(why) => format!("Changes last for this session only. {why}"),
            None if self.pending() => "Saving…".into(),
            None if self.revision.is_some() => "Saved in .note-lab/settings.json".into(),
            None => "Using the default settings.".into(),
        }
    }
}

impl NoteLabApp {
    /// The notebook's settings are not loaded yet (the load waits for a free
    /// frame when a worker or another program holds the notebook).
    pub(super) fn settings_pending(&self) -> bool {
        self.vault.as_ref().is_some_and(|v| {
            !self
                .notebook_settings
                .loaded_for(v.root(), self.notebook_epoch)
        })
    }

    /// Test helper: mark this notebook's settings as loaded.
    #[cfg(test)]
    pub(super) fn mark_settings_loaded(&mut self) {
        if let Some(v) = &self.vault {
            self.notebook_settings.key = Some((v.root().to_path_buf(), self.notebook_epoch));
        }
    }

    /// Each frame, before keys and drawing: load the notebook's settings when
    /// it opens, set this frame's accent and type, and write changes.
    pub(super) fn update_settings(&mut self, ctx: &egui::Context) {
        if let Some(v) = &self.vault {
            let key = (v.root().to_path_buf(), self.notebook_epoch);
            if self.notebook_settings.key.as_ref() != Some(&key) {
                self.load_settings(ctx, key);
            }
        }
        let store = &mut self.notebook_settings;
        if store.serif_installed
            && !store.serif_ready
            && ctx.cumulative_pass_nr() > store.serif_since
        {
            store.serif_ready = true;
            self.reader_cache = None;
        }
        theme::set_accent(theme::accent_index(&store.settings.appearance.accent));
        theme::set_text_scale(store.settings.text_size() / DEFAULT_TEXT_SIZE);
        theme::set_serif(store.serif_installed && store.serif_ready);
        self.poll_settings_save(ctx, false);
        if let Some(message) = super::open_with::take_notice(ctx) {
            self.notice = Some(message);
        }
        if self.notebook_settings.pending_daily && self.busy.is_none() && self.snapshot.is_some() {
            self.notebook_settings.pending_daily = false;
            self.open_daily(ctx);
        }
    }

    fn load_settings(&mut self, ctx: &egui::Context, key: (PathBuf, u64)) {
        let Some(vault) = self.vault.clone() else {
            return;
        };
        let loaded = {
            // Never make this app's own workers find the notebook locked:
            // read only while none of them runs (else try next frame).
            let gate = self.io_gate.clone();
            let _guard = match gate.try_lock() {
                Ok(guard) => guard,
                Err(std::sync::TryLockError::Poisoned(p)) => p.into_inner(),
                Err(std::sync::TryLockError::WouldBlock) => return,
            };
            match vault.settings() {
                // Another program holds the notebook lock: try again next frame.
                Err(crate::Error::Busy) => return,
                other => other,
            }
        };
        self.flush_settings();
        let store = &mut self.notebook_settings;
        let first = !store.loaded_any;
        store.loaded_any = true;
        let before = store.settings.clone();
        let (saved, blocked) = match loaded {
            Ok(saved) => (saved, None),
            Err(e) => {
                let why = format!(
                    "Settings for {} could not be read ({e}); the file is left as it is.",
                    vault.root().display()
                );
                self.notice = Some(format!("{why} Defaults apply for this session."));
                (SavedSettings::default(), Some(why))
            }
        };
        let store = &mut self.notebook_settings;
        let found = saved.revision.is_some();
        store.key = Some(key);
        store.vault = Some(vault);
        store.settings = saved.settings.clone();
        store.saved = saved.settings;
        store.revision = saved.revision;
        store.blocked = blocked;
        store.changed = None;
        store.inflight = None;
        store.capture = None;
        store.dialog = None;
        // The first notebook of a session without a settings file leaves the
        // window as it is; later notebooks, and any file, set everything.
        if found || !first {
            self.apply_settings(ctx, None);
        } else {
            self.apply_settings(ctx, Some(&before));
        }
        let store = &mut self.notebook_settings;
        match store.settings.editor.default_view.as_str() {
            "write" => self.mode = Mode::Write,
            "read" => self.mode = Mode::Read,
            _ => {}
        }
        self.notebook_settings.pending_daily = self.notebook_settings.settings.daily.open_on_start;
    }

    /// Put settings into effect. With `before`, only what changed.
    fn apply_settings(&mut self, ctx: &egui::Context, before: Option<&Settings>) {
        let now = self.notebook_settings.settings.clone();
        let changed = |f: &dyn Fn(&Settings) -> String| before.is_none_or(|b| f(b) != f(&now));
        if changed(&|s| s.appearance.theme.clone()) {
            ctx.set_theme(theme_preference(&now.appearance.theme));
        }
        for (k, (flag, on)) in editor_flags(&now).into_iter().enumerate() {
            let was = before.map(|b| editor_flags(b)[k].1);
            if was != Some(on) {
                // Each flag is set when its setting is off (wide text: no
                // readable line length).
                palette::set_view_flag(ctx, flag, !on);
            }
        }
        // Editing slice: the default editing mode.
        if changed(&|s| s.editor.editing_mode.clone()) {
            super::markdown_style::set_source_mode(ctx, now.editor.editing_mode == "source");
        }
        let accent = theme::accent_index(&now.appearance.accent);
        let scale = now.text_size() / DEFAULT_TEXT_SIZE;
        theme::set_accent(accent);
        theme::set_text_scale(scale);
        let (was_accent, was_scale) = self.notebook_settings.styled.unwrap_or((0, 1.0));
        let mut restyle = accent != was_accent || (scale - was_scale).abs() > f32::EPSILON;
        if restyle {
            // Styles hold the accent; a new style also tells the Read
            // view's measured layout to start again.
            restyle_ctx(ctx);
            self.notebook_settings.styled = Some((accent, scale));
        }
        let serif = now.appearance.reading_font == "serif" && fonts::serif_available();
        let store = &mut self.notebook_settings;
        if serif != store.serif_installed {
            ctx.set_fonts(fonts::definitions_with(serif));
            store.serif_installed = serif;
            store.serif_ready = false;
            store.serif_since = ctx.cumulative_pass_nr();
            theme::set_serif(false);
            restyle = true;
        }
        if restyle || changed(&|s| s.appearance.theme.clone()) {
            self.reader_cache = None;
            self.read_viewport = Default::default();
            self.excerpt_cache.clear();
        }
    }

    /// Replace the settings with `next`, apply them and save shortly.
    pub(super) fn change_settings(&mut self, ctx: &egui::Context, next: Settings) {
        if next == self.notebook_settings.settings {
            return;
        }
        let before = std::mem::replace(&mut self.notebook_settings.settings, next);
        self.apply_settings(ctx, Some(&before));
        self.notebook_settings.changed = Some(Instant::now());
        ctx.request_repaint_after(SAVE_AFTER);
    }

    /// The palette changed the appearance or a writing switch: keep it.
    pub(super) fn settings_follow_palette(&mut self, ctx: &egui::Context) {
        if self.notebook_settings.key.is_none() {
            return;
        }
        let mut next = self.notebook_settings.settings.clone();
        next.appearance.theme = theme_word(ctx.options(|o| o.theme_preference)).into();
        let e = &mut next.editor;
        e.spellcheck = !palette::view_flag(ctx, palette::VIEW_NO_SPELLCHECK);
        e.auto_pair = !palette::view_flag(ctx, palette::VIEW_NO_AUTOPAIR);
        e.smart_lists = !palette::view_flag(ctx, palette::VIEW_NO_SMART_LISTS);
        e.readable_line_length = !palette::view_flag(ctx, palette::VIEW_WIDE_TEXT);
        // Editing slice.
        e.editing_mode = if super::markdown_style::source_mode(ctx) {
            "source"
        } else {
            "live"
        }
        .into();
        self.change_settings(ctx, next);
    }

    /// Start a write when one is due (`force`: now), and take finished ones.
    fn poll_settings_save(&mut self, ctx: &egui::Context, force: bool) {
        let store = &mut self.notebook_settings;
        if let Some(rx) = &store.inflight {
            match rx.try_recv() {
                Ok((target, result)) => {
                    store.inflight = None;
                    match result {
                        Ok(saved) => {
                            store.revision = saved.revision;
                            store.saved = target;
                            store.saved.version = saved.settings.version;
                            store.settings.version = saved.settings.version;
                        }
                        Err(crate::Error::Busy) => store.changed = Some(Instant::now()),
                        Err(e) => {
                            let why = format!("Settings were not saved: {e}");
                            self.notice =
                                Some(format!("{why} Your choices last for this session."));
                            store.blocked = Some(why);
                        }
                    }
                }
                Err(mpsc::TryRecvError::Empty) => return,
                Err(mpsc::TryRecvError::Disconnected) => store.inflight = None,
            }
        }
        let store = &mut self.notebook_settings;
        let due = force || store.changed.is_none_or(|t| t.elapsed() >= SAVE_AFTER);
        if store.settings == store.saved || store.blocked.is_some() || !due {
            if store.settings != store.saved && store.blocked.is_none() {
                ctx.request_repaint_after(SAVE_AFTER);
            }
            return;
        }
        let Some(vault) = store.vault.clone() else {
            return;
        };
        let (tx, rx) = mpsc::channel();
        let expected = store.revision.clone();
        let target = store.settings.clone();
        let gate = self.io_gate.clone();
        let repaint = ctx.clone();
        std::thread::spawn(move || {
            let result = {
                let _guard = gate.lock().unwrap_or_else(|e| e.into_inner());
                vault.save_settings(expected.as_deref(), &target)
            };
            let _ = tx.send((target, result));
            repaint.request_repaint();
        });
        store.inflight = Some(rx);
        store.changed = None;
    }

    /// Write any unsaved change now, on this thread (notebook switch, quit).
    pub(super) fn flush_settings(&mut self) {
        let store = &mut self.notebook_settings;
        if let Some(rx) = store.inflight.take() {
            if let Ok((target, Ok(saved))) = rx.recv_timeout(Duration::from_secs(5)) {
                store.revision = saved.revision;
                store.saved = target;
                store.saved.version = saved.settings.version;
                store.settings.version = saved.settings.version;
            }
        }
        if store.settings == store.saved || store.blocked.is_some() {
            return;
        }
        let Some(vault) = store.vault.clone() else {
            return;
        };
        let _guard = self.io_gate.lock().unwrap_or_else(|e| e.into_inner());
        let store = &mut self.notebook_settings;
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            match vault.save_settings(store.revision.as_deref(), &store.settings) {
                Err(crate::Error::Busy) if Instant::now() < deadline => {
                    std::thread::sleep(Duration::from_millis(20));
                }
                Ok(saved) => {
                    store.revision = saved.revision;
                    store.saved = store.settings.clone();
                    return;
                }
                Err(e) => {
                    eprintln!(
                        "Settings for {} were not saved: {e}",
                        vault.root().display()
                    );
                    store.blocked = Some(e.to_string());
                    return;
                }
            }
        }
    }

    /// Notes open in the chosen view (`select` calls this after a visit).
    pub(super) fn open_in_default_view(&mut self, before: Option<&str>) {
        if self.current.as_deref() == before || self.mode == Mode::Map {
            return;
        }
        match self.notebook_settings.settings.editor.default_view.as_str() {
            "write" => {
                self.mode = Mode::Write;
                self.editor_focus = true;
            }
            "read" => self.mode = Mode::Read,
            _ => {}
        }
    }

    /// Where a new note goes: `""` (the notebook folder) or `"Folder/"`.
    pub(super) fn new_note_folder(&mut self) -> String {
        let files = &self.notebook_settings.settings.files;
        let folder = match files.new_notes.as_str() {
            "current" => self
                .current
                .as_ref()
                .and_then(|id| self.buffers.get(id))
                .and_then(|b| b.path.rsplit_once('/').map(|(f, _)| f.to_owned()))
                .unwrap_or_default(),
            "folder" => clean_folder(&files.new_note_folder).unwrap_or_default(),
            _ => String::new(),
        };
        if folder.is_empty() {
            return folder;
        }
        let exists = self
            .vault
            .as_ref()
            .is_some_and(|v| v.root().join(&folder).is_dir());
        if !exists {
            self.notice = Some(format!(
                "The folder for new notes, {folder}, is not in this notebook; this note goes in the notebook folder. Change it in Settings → Files."
            ));
            return String::new();
        }
        format!("{folder}/")
    }

    pub(super) fn open_settings(&mut self, ctx: &egui::Context) {
        if self.notebook_settings.dialog.is_none() {
            self.notebook_settings.dialog = Some(Dialog::default());
        }
        let _ = ctx;
    }

    /// Whether the dialog is showing (tests).
    #[cfg(test)]
    pub(super) fn settings_open(&self) -> bool {
        self.notebook_settings.dialog.is_some()
    }
    /// The page shown (tests, shell slice).
    #[cfg(test)]
    pub(super) fn settings_page(&self) -> Option<&'static str> {
        let page = self.notebook_settings.dialog.as_ref()?.page;
        PAGES.iter().find(|(p, _)| *p == page).map(|(_, t)| *t)
    }

    pub(super) fn settings_dialog(&mut self, ctx: &egui::Context) {
        let Some(mut dialog) = self.notebook_settings.dialog.take() else {
            return;
        };
        let mut open = true;
        let mut done = false;
        let mut next = self.notebook_settings.settings.clone();
        let mut hotkey: Option<HotkeyAction> = None;
        // Toolbar slice: its page adds palette commands too.
        let listing =
            matches!(dialog.page, Page::Hotkeys | Page::Toolbar).then(|| self.palette_listing(ctx));
        let builtins = (dialog.page == Page::Hotkeys).then(|| self.builtin_shortcuts(ctx));
        let capture = self.notebook_settings.capture.clone();
        let status = self.notebook_settings.status();
        // Workflow slice.
        let workflow_status = self.workflow_status(ctx);
        let mut workflow_action = None;
        // Shell slice: search (with the palette's commands), appearance extras.
        let searching = !dialog.search.trim().is_empty();
        let commands: Vec<String> = if searching {
            self.palette_listing(ctx)
                .entries
                .into_iter()
                .map(|e| e.title)
                .collect()
        } else {
            Vec::new()
        };
        let extras = (dialog.page == Page::Appearance).then(|| self.appearance_status());
        // Appshell slice: the translucent window (the app's, not the notebook's).
        let glass_before = self.glass_rows();
        let mut glass = glass_before;
        let now = ctx.input(|i| i.time);
        let mut jump = dialog.jump.take();
        let screen = ctx.screen_rect();
        let body_height = (screen.height() - 230.0).clamp(160.0, 520.0);
        chrome::dialog(
            ctx,
            "settings_window",
            "Settings",
            720.0,
            chrome::Place::Centre,
            Some(&mut open),
            |ui| {
                // Shell slice: the search box; while searching, its results
                // show in place of the pages.
                if search_box(
                    ui,
                    &mut dialog,
                    &commands,
                    body_height,
                    now,
                    &status,
                    &mut done,
                ) {
                    return;
                }
                ui.horizontal_top(|ui| {
                    ui.allocate_ui_with_layout(
                        Vec2::new(132.0, body_height),
                        egui::Layout::top_down(egui::Align::Min),
                        |ui| {
                            ui.set_width(132.0);
                            ui.spacing_mut().item_spacing.y = 2.0;
                            for (page, title) in PAGES {
                                if nav_row(ui, dialog.page == page, title).clicked() {
                                    dialog.page = page;
                                    dialog.drafts.clear();
                                    dialog.errors.clear();
                                    jump = None;
                                }
                            }
                        },
                    );
                    ui.add_space(8.0);
                    ui.vertical(|ui| {
                        let page = egui::ScrollArea::vertical()
                            .id_salt("settings_page")
                            .max_height(body_height)
                            // Shell slice: one height for every page from the
                            // first frame, so the centred dialog settles at once.
                            .min_scrolled_height(body_height)
                            .auto_shrink([false, false])
                            .show(ui, |ui| match jump_page(ui, &mut jump, dialog.page) {
                                Page::Appearance => {
                                    appearance_page(ui, &mut next);
                                    if let Some(extras) = &extras {
                                        super::shell_view::appearance_extras(ui, &mut next, extras);
                                    }
                                    super::appshell::settings_rows(ui, &mut glass);
                                }
                                Page::Features => super::shell_view::features_page(ui, &mut next),
                                Page::Editor => editor_page(ui, &mut next),
                                // Editing slice.
                                Page::Spelling => super::editing::dictionary_page(ui, &mut next),
                                Page::Files => files_page(ui, &mut dialog, &mut next),
                                Page::Daily => daily_page(ui, &mut dialog, &mut next),
                                Page::Templates => templates_page(ui, &mut dialog, &mut next),
                                Page::Workflow => {
                                    workflow_action = super::workflow_view::workflow_page(
                                        ui,
                                        &mut next,
                                        &workflow_status,
                                    )
                                }
                                Page::Canvas => super::workflow_view::canvas_page(ui, &mut next),
                                Page::Panes => super::nav::settings_page(ui, &mut next),
                                // Toolbar slice.
                                Page::Toolbar => super::editing_toolbar::toolbar_page(
                                    ui,
                                    &mut next,
                                    listing.as_ref(),
                                ),
                                Page::Hotkeys => {
                                    if let (Some(listing), Some(builtins)) = (&listing, &builtins) {
                                        hotkey = hotkeys_page(
                                            ui,
                                            &mut dialog,
                                            listing,
                                            builtins,
                                            &next.hotkeys,
                                            capture.as_ref(),
                                        );
                                    }
                                }
                            });
                        // Shell slice: a searched row is brought into view.
                        jumped(ui, &mut jump, &page);
                    });
                });
                ui.add_space(6.0);
                chrome::note(ui, &status);
                chrome::footer(ui, |ui| {
                    done = ui.add(Action::new("Done").role(Role::Primary)).clicked();
                });
            },
        );
        // Shell slice: the row being brought into view (a search sets a new one).
        if dialog.jump.is_none() {
            dialog.jump = jump;
        }
        let escape = self.notebook_settings.capture.is_none()
            && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
        self.change_settings(ctx, next);
        if glass != glass_before {
            self.set_glass(ctx, glass);
        }
        if let Some(action) = workflow_action {
            self.workflow_page_action(ctx, action);
        }
        match hotkey {
            Some(HotkeyAction::Capture(id, title, add)) => {
                // Keys go to the capture, not to a field.
                if let Some(focused) = ctx.memory(|m| m.focused()) {
                    ctx.memory_mut(|m| m.surrender_focus(focused));
                }
                self.notebook_settings.capture = Some(Capture::Waiting(id, title));
                // Shell slice: "Add" keeps the command's other chords.
                self.notebook_settings.capture_add = add;
            }
            Some(HotkeyAction::Assign(id, chord)) => {
                self.notebook_settings.capture = None;
                self.set_hotkey(ctx, &id, chord);
            }
            Some(HotkeyAction::Reset(id)) => {
                self.notebook_settings.capture = None;
                self.reset_hotkey(ctx, &id);
            }
            Some(HotkeyAction::Cancel) => self.notebook_settings.capture = None,
            None => {}
        }
        if self.notebook_settings.capture.is_none() {
            self.notebook_settings.capture_add = false;
        }
        if dialog.page != Page::Hotkeys {
            // A chord is only waited for on the Hotkeys page.
            self.notebook_settings.capture = None;
        }
        if !open || done || escape {
            self.notebook_settings.capture = None;
            self.poll_settings_save(ctx, true);
        } else {
            self.notebook_settings.dialog = Some(dialog);
        }
    }
}

/// Shell slice: the Settings search box. While it holds text, the matching
/// rows (every page, plus commands for Hotkeys) are listed with the status
/// and Done; choosing one shows its page and brings the row into view.
/// Returns whether the results were drawn (the pages are not).
fn search_box(
    ui: &mut egui::Ui,
    dialog: &mut Dialog,
    commands: &[String],
    body_height: f32,
    now: f64,
    status: &str,
    done: &mut bool,
) -> bool {
    let search = ui
        .add(chrome::text_field(&mut dialog.search, "Search settings").id_salt("settings_search"));
    search.widget_info(|| {
        let mut info =
            egui::WidgetInfo::labeled(egui::WidgetType::TextEdit, true, "Search settings");
        info.current_text_value = Some(dialog.search.clone());
        info
    });
    ui.add_space(8.0);
    if dialog.search.trim().is_empty() {
        return false;
    }
    let results = super::shell_view::search_results(&dialog.search, commands);
    let mut chosen = None;
    egui::ScrollArea::vertical()
        .id_salt("settings_search_results")
        .max_height(body_height)
        .min_scrolled_height(body_height)
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            if results.is_empty() {
                chrome::note(ui, "No setting matches. Try another word.");
            }
            for (k, (page, label, description)) in results.iter().enumerate() {
                let detail = format!("{page} · {description}");
                if ui
                    .push_id(("settings_result", k), |ui| {
                        chrome::list_row(ui, false, label, &detail)
                    })
                    .inner
                    .clicked()
                {
                    chosen = Some((page.clone(), label.clone()));
                }
            }
        });
    if let Some((page, label)) = chosen {
        if let Some((p, _)) = PAGES.iter().find(|(_, t)| *t == page) {
            dialog.page = *p;
            dialog.drafts.clear();
            dialog.errors.clear();
            if *p == Page::Hotkeys {
                dialog.filter = label;
            } else {
                dialog.jump = Some(super::shell_view::Jump::new(&label, now));
            }
        }
        dialog.search.clear();
    }
    ui.add_space(6.0);
    chrome::note(ui, status);
    chrome::footer(ui, |ui| {
        *done = ui.add(Action::new("Done").role(Role::Primary)).clicked();
    });
    true
}

/// Put the accent and type into both appearances' styles.
fn restyle_ctx(ctx: &egui::Context) {
    let dark = theme::dark();
    for appearance in [egui::Theme::Light, egui::Theme::Dark] {
        theme::set_dark(appearance == egui::Theme::Dark);
        let mut style = (*ctx.style_of(appearance)).clone();
        theme::apply(&mut style);
        ctx.set_style_of(appearance, style);
    }
    theme::set_dark(dark);
}

fn nav_row(ui: &mut egui::Ui, selected: bool, title: &str) -> egui::Response {
    let (rect, response) =
        ui.allocate_exact_size(Vec2::new(ui.available_width(), 30.0), egui::Sense::click());
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::WidgetType::SelectableLabel, true, selected, title)
    });
    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        if selected {
            painter.rect_filled(rect, 6, theme::selected());
        } else if response.hovered() {
            painter.rect_filled(rect, 6, hover());
        }
        let galley = ui.fonts(|f| {
            f.layout_no_wrap(
                title.to_owned(),
                egui::FontId::proportional(14.0),
                if selected { ink() } else { muted() },
            )
        });
        painter.galley(
            egui::pos2(rect.left() + 10.0, rect.center().y - galley.size().y / 2.0),
            galley,
            ink(),
        );
    }
    response
}

fn section(ui: &mut egui::Ui, title: &str) {
    ui.add_space(4.0);
    ui.label(RichText::new(title).size(14.5).color(ink()));
    ui.add_space(2.0);
}

fn appearance_page(ui: &mut egui::Ui, next: &mut Settings) {
    let a = &mut next.appearance;
    section(ui, "Theme");
    let mut choice = match a.theme.as_str() {
        "light" => "light",
        "dark" => "dark",
        _ => "system",
    };
    if let Some(picked) = chrome::segmented(
        ui,
        &mut choice,
        &[
            ("light", "Light"),
            ("dark", "Dark"),
            ("system", "Follow system"),
        ],
    ) {
        a.theme = picked.into();
    }
    ui.add_space(12.0);
    section(ui, "Accent colour");
    let current = theme::accent_index(&a.accent);
    ui.horizontal(|ui| {
        for (i, accent) in theme::ACCENTS.iter().enumerate() {
            if swatch(ui, accent, i == current).clicked() {
                a.accent = accent.name.into();
                // Shell slice: a preset replaces a colour of your own.
                next.look.accent_color.clear();
            }
        }
    });
    chrome::note(
        ui,
        &format!(
            "{}. Every accent keeps links and buttons readable in light and dark.",
            theme::ACCENTS[current].label
        ),
    );
    ui.add_space(12.0);
    section(ui, "Text size");
    let size = next.text_size();
    let a = &mut next.appearance;
    ui.horizontal(|ui| {
        let smaller = ui.add_enabled(
            size > crate::settings::MIN_TEXT_SIZE,
            Action::new("A−").small(),
        );
        smaller.widget_info(|| {
            egui::WidgetInfo::labeled(egui::WidgetType::Button, true, "Smaller text")
        });
        if smaller.clicked() {
            a.text_size = (size - 1.0).max(crate::settings::MIN_TEXT_SIZE);
        }
        ui.label(
            RichText::new(format!("{size:.0} pt"))
                .size(14.0)
                .color(ink()),
        );
        let larger = ui.add_enabled(
            size < crate::settings::MAX_TEXT_SIZE,
            Action::new("A+").small(),
        );
        larger.widget_info(|| {
            egui::WidgetInfo::labeled(egui::WidgetType::Button, true, "Larger text")
        });
        if larger.clicked() {
            a.text_size = (size + 1.0).min(crate::settings::MAX_TEXT_SIZE);
        }
        if (size - DEFAULT_TEXT_SIZE).abs() > f32::EPSILON
            && ui.add(Action::new("Default size").small()).clicked()
        {
            a.text_size = DEFAULT_TEXT_SIZE;
        }
    });
    chrome::note(
        ui,
        "For note text in Write and Read views; ⌘+ and ⌘− zoom the whole window.",
    );
    ui.add_space(12.0);
    section(ui, "Reading font");
    let mut font = if a.reading_font == "serif" {
        "serif"
    } else {
        "sans"
    };
    if let Some(picked) =
        chrome::segmented(ui, &mut font, &[("sans", "Sans serif"), ("serif", "Serif")])
    {
        a.reading_font = picked.into();
    }
    chrome::note(
        ui,
        if fonts::serif_available() {
            "Serif uses the Mac's own New York face (or Charter), read from the system."
        } else {
            "No serif face was found on this system, so notes stay in the interface face."
        },
    );
    // Media slice: how animations play.
    super::media::settings_rows(ui, &mut next.media);
}

fn swatch(ui: &mut egui::Ui, accent: &theme::Accent, selected: bool) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(28.0), egui::Sense::click());
    let label = format!("Accent: {}", accent.label);
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::WidgetType::SelectableLabel, true, selected, &label)
    });
    if ui.is_rect_visible(rect) {
        let (l, d) = (accent.text[0], accent.text[1]);
        let color = theme::pick(l, d);
        let painter = ui.painter();
        if selected {
            painter.circle_stroke(rect.center(), 13.0, egui::Stroke::new(2.0, color));
        } else if response.hovered() {
            painter.circle_stroke(rect.center(), 13.0, egui::Stroke::new(1.0, rule_strong()));
        }
        painter.circle_filled(rect.center(), 9.0, color);
        if response.has_focus() {
            painter.circle_stroke(rect.center(), 14.0, egui::Stroke::new(2.0, theme::focus()));
        }
    }
    response.on_hover_text(accent.label)
}

fn editor_page(ui: &mut egui::Ui, next: &mut Settings) {
    let e = &mut next.editor;
    section(ui, "While writing");
    ui.checkbox(&mut e.spellcheck, "Check spelling");
    ui.checkbox(&mut e.auto_pair, "Pair brackets and quotes");
    ui.checkbox(&mut e.smart_lists, "Smart lists");
    chrome::note(
        ui,
        "Return continues a list or task; Tab and ⇧Tab indent and outdent it.",
    );
    ui.checkbox(&mut e.readable_line_length, "Readable line length");
    // Preview slice.
    ui.checkbox(&mut e.render_widgets, "Render widgets while editing");
    chrome::note(
        ui,
        "Pictures, tables, embeds, math and task boxes show as they read; their Markdown shows where the caret is.",
    );
    // Vim slice: Vim key bindings and their mappings.
    super::vim_view::settings_rows(ui, e);
    ui.add_space(12.0);
    section(ui, "Notes open in");
    let mut view = match e.default_view.as_str() {
        "write" => "write",
        "read" => "read",
        _ => "keep",
    };
    if let Some(picked) = chrome::segmented(
        ui,
        &mut view,
        &[
            ("keep", "The current view"),
            ("write", "Write view"),
            ("read", "Read view"),
        ],
    ) {
        e.default_view = picked.into();
    }
    chrome::note(
        ui,
        "Applies when you open another note and when the notebook opens.",
    );
    // Editing slice.
    ui.add_space(12.0);
    section(ui, "Markdown");
    super::editing::writing_settings(ui, &mut next.editor);
    // Render slice: the inline title and Properties in document.
    super::render::settings_rows(ui, &mut next.editor);
}

/// Session slice: the default file to open, and how tabs behave.
fn tabs_settings(ui: &mut egui::Ui, dialog: &mut Dialog, next: &mut Settings) {
    let t = &mut next.tabs;
    section(ui, "Default file to open");
    let mut start = match t.open_on_start.as_str() {
        "new" => "new",
        "note" => "note",
        "daily" => "daily",
        _ => "last",
    };
    if let Some(picked) = chrome::segmented(
        ui,
        &mut start,
        &[
            ("last", "Last session"),
            ("new", "A new note"),
            ("note", "A chosen note"),
            ("daily", "Today's daily note"),
        ],
    ) {
        t.open_on_start = picked.into();
    }
    if start == "note" {
        ui.add_space(6.0);
        if let Some(typed) = text_setting(
            ui,
            dialog,
            "start_note",
            "Note to open",
            "Home.md",
            &t.start_note,
        ) {
            t.start_note = typed
                .trim()
                .chars()
                .take(crate::settings::MAX_TEXT)
                .collect();
        }
    }
    chrome::note(
        ui,
        "When the notebook opens. The last session's tabs and panes come back either way.",
    );
    ui.add_space(12.0);
    section(ui, "Tabs");
    ui.checkbox(&mut t.focus_new, "Always focus new tabs");
    let mut bar = if t.tab_bar == "always" {
        "always"
    } else {
        "auto"
    };
    ui.horizontal(|ui| {
        ui.label(RichText::new("Show tab bar").size(13.0).color(ink()));
        if let Some(picked) = chrome::segmented(
            ui,
            &mut bar,
            &[("auto", "With two or more tabs"), ("always", "Always")],
        ) {
            t.tab_bar = picked.into();
        }
    });
}

/// A text setting committed when the field loses focus (Return or a click
/// elsewhere). Returns the typed value when it changed.
fn text_setting(
    ui: &mut egui::Ui,
    dialog: &mut Dialog,
    key: &'static str,
    label: &str,
    hint: &str,
    current: &str,
) -> Option<String> {
    let caption = chrome::field_label(ui, label);
    let draft = dialog
        .drafts
        .entry(key)
        .or_insert_with(|| current.to_owned());
    let response = ui
        .add(chrome::text_field(draft, hint).id_salt(("settings_field", key)))
        .labelled_by(caption.id);
    let value = draft.clone();
    response.widget_info(|| {
        let mut info = egui::WidgetInfo::labeled(egui::WidgetType::TextEdit, true, label);
        info.current_text_value = Some(value.clone());
        info
    });
    if let Some(error) = dialog.errors.get(key) {
        ui.label(RichText::new(error).size(12.5).color(red()));
    }
    (response.lost_focus() && value != current).then_some(value)
}

/// Commit a folder field: cleaned, or the error shown under it.
fn commit_folder(
    dialog: &mut Dialog,
    key: &'static str,
    typed: String,
    allow_empty: bool,
) -> Option<String> {
    match clean_folder(&typed) {
        Ok(f) if f.is_empty() && !allow_empty => {
            dialog.errors.insert(key, "Enter a folder name.".into());
            None
        }
        Ok(f) => {
            dialog.errors.remove(key);
            dialog.drafts.insert(key, f.clone());
            Some(f)
        }
        Err(e) => {
            dialog.errors.insert(key, e.to_string());
            None
        }
    }
}

fn files_page(ui: &mut egui::Ui, dialog: &mut Dialog, next: &mut Settings) {
    let f = &mut next.files;
    section(ui, "New notes go in");
    let mut place = match f.new_notes.as_str() {
        "current" => "current",
        "folder" => "folder",
        _ => "root",
    };
    if let Some(picked) = chrome::segmented(
        ui,
        &mut place,
        &[
            ("root", "The notebook folder"),
            ("current", "The current note's folder"),
            ("folder", "A chosen folder"),
        ],
    ) {
        f.new_notes = picked.into();
    }
    if place == "folder" {
        ui.add_space(6.0);
        if let Some(typed) = text_setting(
            ui,
            dialog,
            "new_note_folder",
            "Folder for new notes",
            "Inbox",
            &f.new_note_folder,
        ) {
            if let Some(folder) = commit_folder(dialog, "new_note_folder", typed, false) {
                f.new_note_folder = folder;
            }
        }
        chrome::note(
            ui,
            "An existing folder; if it goes missing, new notes go in the notebook folder.",
        );
    }
    ui.add_space(12.0);
    section(ui, "Attachments");
    if let Some(typed) = text_setting(
        ui,
        dialog,
        "attachments",
        "Attachments folder",
        "attachments",
        &f.attachments,
    ) {
        if let Some(folder) = commit_folder(dialog, "attachments", typed, false) {
            f.attachments = folder;
        }
    }
    chrome::note(
        ui,
        "Dropped and pasted files are copied here; the folder is made on first use.",
    );
    // Links slice.
    super::links_view::link_settings(ui, f);
    // Files slice: attachment places, the tree, deleting, excluded files.
    super::files_view::settings_section(ui, f);
    // Session slice: what opens with the notebook, and tabs.
    ui.add_space(12.0);
    tabs_settings(ui, dialog, next);
}

fn daily_page(ui: &mut egui::Ui, dialog: &mut Dialog, next: &mut Settings) {
    let d = &mut next.daily;
    if let Some(typed) = text_setting(
        ui,
        dialog,
        "daily_folder",
        "Daily notes folder",
        "Where most daily notes already are",
        &d.folder,
    ) {
        if let Some(folder) = commit_folder(dialog, "daily_folder", typed, true) {
            d.folder = folder;
        }
    }
    chrome::note(
        ui,
        "Empty: the folder that already holds most daily notes. Made when needed.",
    );
    ui.add_space(10.0);
    if let Some(typed) = text_setting(
        ui,
        dialog,
        "daily_format",
        "Date format",
        "YYYY-MM-DD",
        &d.format,
    ) {
        match crate::date_format::check_daily(&typed) {
            Ok(()) => {
                dialog.errors.remove("daily_format");
                d.format = typed;
            }
            Err(e) => {
                dialog.errors.insert("daily_format", e);
            }
        }
    }
    let (today, time) = crate::dates::now();
    let folder = clean_folder(&d.folder).unwrap_or_default();
    let name = crate::date_format::format(&d.format, today, time);
    chrome::note(
        ui,
        &format!(
            "Today's note: {}{name}.md",
            if folder.is_empty() {
                String::new()
            } else {
                format!("{folder}/")
            }
        ),
    );
    chrome::note(
        ui,
        "YYYY year · MM month · DD day · MMM Nov · MMMM November · ddd Tue · dddd Tuesday · [text] as written",
    );
    ui.add_space(10.0);
    if let Some(typed) = text_setting(
        ui,
        dialog,
        "daily_template",
        "Daily template",
        "Templates/Daily.md",
        &d.template,
    ) {
        let typed = typed.trim().trim_start_matches('/').to_owned();
        if typed.contains("..") || typed.starts_with('.') {
            dialog
                .errors
                .insert("daily_template", "Use a note inside this notebook.".into());
        } else {
            dialog.errors.remove("daily_template");
            d.template = typed;
        }
    }
    chrome::note(
        ui,
        "A note to start each day from. Empty: Daily or Daily note in the templates folder.",
    );
    ui.add_space(10.0);
    ui.checkbox(
        &mut d.open_on_start,
        "Open today's note when the notebook opens",
    );
}

fn templates_page(ui: &mut egui::Ui, dialog: &mut Dialog, next: &mut Settings) {
    let t = &mut next.templates;
    if let Some(typed) = text_setting(
        ui,
        dialog,
        "templates_folder",
        "Templates folder",
        "Templates",
        &t.folder,
    ) {
        if let Some(folder) = commit_folder(dialog, "templates_folder", typed, false) {
            t.folder = folder;
        }
    }
    chrome::note(
        ui,
        "Its notes are offered as Insert template: … in the palette.",
    );
    ui.add_space(10.0);
    let (today, time) = crate::dates::now();
    for (key, label, hint, value) in [
        (
            "template_date",
            "{{date}} format",
            "YYYY-MM-DD",
            &mut t.date_format,
        ),
        (
            "template_time",
            "{{time}} format",
            "HH:mm",
            &mut t.time_format,
        ),
    ] {
        if let Some(typed) = text_setting(ui, dialog, key, label, hint, value.as_str()) {
            match crate::date_format::check_length(&typed) {
                Ok(()) => {
                    dialog.errors.remove(key);
                    *value = typed;
                }
                Err(e) => {
                    dialog.errors.insert(key, e);
                }
            }
        }
        chrome::note(
            ui,
            &format!("Now: {}", crate::date_format::format(value, today, time)),
        );
        ui.add_space(8.0);
    }
    chrome::note(
        ui,
        "Dates as for daily notes; times: HH 24-hour · hh 12-hour · mm minutes · A AM/PM. {{title}} is the note's name.",
    );
}

enum HotkeyAction {
    /// Wait for a chord for (id, title); `true`: add it to the others.
    Capture(String, String, bool),
    Assign(String, Option<Chord>),
    Reset(String),
    Cancel,
}

/// Every word of the filter appears in the title (case-insensitive).
fn matches(title: &str, filter: &str) -> bool {
    let title = title.to_lowercase();
    filter
        .to_lowercase()
        .split_whitespace()
        .all(|w| title.contains(w))
}

fn hotkeys_page(
    ui: &mut egui::Ui,
    dialog: &mut Dialog,
    listing: &super::hotkeys::Listing,
    builtins: &[(String, Vec<Chord>)],
    custom: &BTreeMap<String, Vec<String>>,
    capture: Option<&Capture>,
) -> Option<HotkeyAction> {
    let mut action = None;
    match capture {
        Some(Capture::Waiting(_, title)) => {
            banner(
                ui,
                &format!("Press the new shortcut for {title}. Esc cancels."),
            );
            if ui.add(Action::new("Cancel").small()).clicked() {
                action = Some(HotkeyAction::Cancel);
            }
        }
        Some(Capture::Pressed {
            id,
            title,
            chord,
            conflict,
            refused,
        }) => {
            if let Some(why) = refused {
                banner(
                    ui,
                    &format!("{why} Press another shortcut for {title}, or cancel."),
                );
                if ui.add(Action::new("Cancel").small()).clicked() {
                    action = Some(HotkeyAction::Cancel);
                }
            } else if let Some((other, kind)) = conflict {
                banner(
                    ui,
                    &format!(
                        "{} is the {kind} shortcut for {other}. Use it for {title} instead? {other} will lose it.",
                        chord.label()
                    ),
                );
                ui.horizontal(|ui| {
                    if ui
                        .add(Action::new("Assign anyway").role(Role::Primary).small())
                        .clicked()
                    {
                        action = Some(HotkeyAction::Assign(id.clone(), Some(*chord)));
                    }
                    if ui.add(Action::new("Cancel").small()).clicked() {
                        action = Some(HotkeyAction::Cancel);
                    }
                });
            }
        }
        None => {}
    }
    ui.add_space(6.0);
    let field =
        ui.add(chrome::text_field(&mut dialog.filter, "Filter commands").id_salt("hotkeys_filter"));
    field.widget_info(|| {
        let mut info =
            egui::WidgetInfo::labeled(egui::WidgetType::TextEdit, true, "Filter commands");
        info.current_text_value = Some(dialog.filter.clone());
        info
    });
    // Shell slice: show only some commands.
    use super::hotkeys::Filter;
    chrome::segmented(
        ui,
        &mut dialog.hotkey_filter,
        &[
            (Filter::All, "All"),
            (Filter::Assigned, "Assigned"),
            (Filter::Unassigned, "Unassigned"),
            (Filter::Changed, "Changed by me"),
            (Filter::Conflicts, "Conflicts"),
        ],
    );
    ui.add_space(6.0);
    let bound = super::hotkeys::bindings(builtins, custom);
    let rows: Vec<usize> = (0..listing.entries.len())
        .filter(|&k| matches(&listing.entries[k].title, &dialog.filter))
        .filter(|&k| super::hotkeys::shown(&bound, &listing.ids[k], dialog.hotkey_filter))
        .collect();
    if rows.is_empty() {
        chrome::note(ui, "No command matches.");
    }
    const ROW: f32 = 34.0;
    egui::ScrollArea::vertical()
        .id_salt("hotkeys_rows")
        .max_height(360.0)
        .auto_shrink([false, true])
        .show_rows(ui, ROW, rows.len(), |ui, range| {
            for k in range {
                let entry = &listing.entries[rows[k]];
                let id = &listing.ids[rows[k]];
                let binding = bound.iter().find(|b| b.id == *id);
                let chords = binding.map(|b| b.chords.clone()).unwrap_or_default();
                let is_custom = binding.is_some_and(|b| b.custom);
                let shown = if chords.is_empty() {
                    "No shortcut".to_owned()
                } else {
                    chords
                        .iter()
                        .map(Chord::label)
                        .collect::<Vec<_>>()
                        .join("  ")
                };
                ui.push_id(id, |ui| {
                    ui.allocate_ui_with_layout(
                        Vec2::new(ui.available_width(), ROW),
                        egui::Layout::right_to_left(egui::Align::Center),
                        |ui| {
                            ui.set_height(ROW);
                            let named = |verb: &str| format!("{verb} shortcut for {}", entry.title);
                            if is_custom {
                                let reset = ui.add(Action::new("Reset").small());
                                let name = named("Reset");
                                reset.widget_info(|| {
                                    egui::WidgetInfo::labeled(egui::WidgetType::Button, true, &name)
                                });
                                if reset.clicked() {
                                    action = Some(HotkeyAction::Reset(id.clone()));
                                }
                            }
                            let remove =
                                ui.add_enabled(!chords.is_empty(), Action::new("Remove").small());
                            let name = named("Remove");
                            remove.widget_info(|| {
                                egui::WidgetInfo::labeled(
                                    egui::WidgetType::Button,
                                    !chords.is_empty(),
                                    &name,
                                )
                            });
                            if remove.clicked() {
                                action = Some(HotkeyAction::Assign(id.clone(), None));
                            }
                            let assign = ui.add(Action::new("Assign…").small());
                            let name = named("Assign");
                            assign.widget_info(|| {
                                egui::WidgetInfo::labeled(egui::WidgetType::Button, true, &name)
                            });
                            if assign.clicked() {
                                action = Some(HotkeyAction::Capture(
                                    id.clone(),
                                    entry.title.clone(),
                                    false,
                                ));
                            }
                            // Shell slice: one more chord (up to four).
                            let room = chords.len() < crate::settings::MAX_CHORDS;
                            let add = ui.add_enabled(room, Action::new("Add").small());
                            let name = named("Add");
                            add.widget_info(|| {
                                egui::WidgetInfo::labeled(egui::WidgetType::Button, room, &name)
                            });
                            if add.clicked() {
                                action = Some(HotkeyAction::Capture(
                                    id.clone(),
                                    entry.title.clone(),
                                    true,
                                ));
                            }
                            ui.add_space(6.0);
                            let tone = if is_custom { theme::blue() } else { muted() };
                            ui.label(RichText::new(&shown).size(13.0).color(tone));
                            ui.with_layout(
                                egui::Layout::left_to_right(egui::Align::Center),
                                |ui| {
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(&entry.title).size(13.5).color(ink()),
                                        )
                                        .truncate(),
                                    );
                                },
                            );
                        },
                    );
                });
            }
        });
    chrome::note(
        ui,
        "Shortcuts chosen here work everywhere in the window and replace the command's own; Add gives a command another one (up to four). Blue marks your changes.",
    );
    action
}

fn banner(ui: &mut egui::Ui, text: &str) {
    egui::Frame::new()
        .fill(theme::selected())
        .corner_radius(6)
        .inner_margin(egui::Margin::symmetric(10, 8))
        .show(ui, |ui| {
            ui.add(egui::Label::new(RichText::new(text).size(13.5).color(ink())).wrap());
        });
    ui.add_space(4.0);
}
