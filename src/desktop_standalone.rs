//! Shell slice: Markdown files opened from outside the notebook (Finder's
//! Open With, a file dragged onto the window, File ▸ Open file…, the
//! launcher). Each opens in a standalone tab above the document area, with
//! Read and Write views, and is saved back to its own path with the guarded
//! atomic write in `crate::outside` (revision-checked; never over a file
//! changed elsewhere). A file inside the open notebook opens as a note.
//!
//! Standalone tabs live beside the notebook's own tabs (they are not part
//! of the saved session): picking a note returns to the notebook.
use super::*;
use crate::outside;

/// Outside files open at once, at most.
pub(in crate::desktop) const MAX_OPEN: usize = 8;
/// Quiet time after typing before a save.
const AUTOSAVE_AFTER: Duration = Duration::from_millis(1500);

pub(in crate::desktop) struct OpenFile {
    pub path: PathBuf,
    pub name: String,
    pub text: String,
    /// The text the file held when last read or saved.
    pub saved: String,
    pub revision: String,
    pub write: bool,
    pub error: Option<String>,
    edited: Instant,
    /// The Read view's blocks, for the text revision they were made from.
    blocks: Option<(String, Arc<Vec<ReadBlock>>)>,
}
impl OpenFile {
    pub(in crate::desktop) fn dirty(&self) -> bool {
        self.text != self.saved
    }
}

type Saving = (PathBuf, String, mpsc::Receiver<crate::Result<String>>);

#[derive(Default)]
pub(in crate::desktop) struct Files {
    pub open: Vec<OpenFile>,
    active: Option<usize>,
    /// The notebook's selection when a file was shown: picking a note
    /// afterwards returns to the notebook.
    epoch: u64,
    saving: Option<Saving>,
}
impl Files {
    /// Writing not yet saved, or a save under way.
    pub(in crate::desktop) fn pending(&self) -> bool {
        self.saving.is_some() || self.open.iter().any(|f| f.dirty())
    }
    pub(in crate::desktop) fn active(&self) -> Option<usize> {
        self.active.filter(|&i| i < self.open.len())
    }
    pub(in crate::desktop) fn deactivate(&mut self) {
        self.active = None;
    }
}

/// The editor of an outside file.
pub(in crate::desktop) fn editor_id(path: &Path) -> egui::Id {
    egui::Id::new(("standalone_editor", path))
}

impl NoteLabApp {
    /// Open a Markdown file from outside: as a note when it is in the open
    /// notebook, otherwise in a standalone tab.
    pub(in crate::desktop) fn open_outside(&mut self, ctx: &egui::Context, path: &Path) {
        let _ = ctx;
        let name = path.file_name().map_or_else(
            || path.display().to_string(),
            |n| n.to_string_lossy().into_owned(),
        );
        if !path.is_absolute() || !outside::is_markdown(path) {
            self.notice = Some(format!(
                "{name} is not a Markdown file; Note Lab opens .md files."
            ));
            return;
        }
        if let (Some(v), Some(s)) = (&self.vault, &self.snapshot) {
            if let Ok(rel) = path.strip_prefix(v.root()) {
                let rel = rel.to_string_lossy().replace('\\', "/");
                match s.notes.iter().find(|n| n.path.eq_ignore_ascii_case(&rel)) {
                    Some(n) => {
                        let id = n.id.clone();
                        self.shell.files.deactivate();
                        self.select(&id);
                    }
                    None => {
                        self.notice = Some(format!(
                        "{rel} is in this notebook but not among its notes (hidden or excluded)."
                    ))
                    }
                }
                return;
            }
        }
        let files = &mut self.shell.files;
        if let Some(i) = files.open.iter().position(|f| f.path == path) {
            files.active = Some(i);
            files.epoch = self.selection_epoch;
            return;
        }
        if files.open.len() >= MAX_OPEN {
            self.notice = Some(format!(
                "{MAX_OPEN} outside files are open already. Close one first."
            ));
            return;
        }
        match outside::read(path) {
            Ok(file) => {
                files.open.push(OpenFile {
                    name,
                    saved: file.text.clone(),
                    text: file.text,
                    revision: file.revision,
                    path: file.path,
                    write: false,
                    error: None,
                    edited: Instant::now(),
                    blocks: None,
                });
                files.active = Some(files.open.len() - 1);
                files.epoch = self.selection_epoch;
            }
            Err(e) => self.notice = Some(format!("Could not open {name}: {e}")),
        }
    }

    /// Each frame: finished saves, autosave, and keeping writing on quit.
    pub(in crate::desktop) fn standalone_update(&mut self, ctx: &egui::Context) {
        if self.shell.files.active.is_some() && self.shell.files.epoch != self.selection_epoch {
            self.shell.files.active = None;
        }
        // Markdown files dropped on the window open here, unless a note is
        // being written (then they are attached to it, as before) or a
        // canvas is open (they become cards).
        let writing = self.vault.is_some()
            && self.shell.files.active().is_none()
            && (self.mode == Mode::Write || super::super::canvas_view::is_open(ctx));
        if !writing {
            let dropped: Vec<PathBuf> = ctx.input_mut(|i| {
                let mut taken = Vec::new();
                i.raw.dropped_files.retain(|f| match &f.path {
                    Some(p) if outside::is_markdown(p) => {
                        taken.push(p.clone());
                        false
                    }
                    _ => true,
                });
                taken
            });
            for path in dropped.into_iter().take(MAX_OPEN) {
                self.open_outside(ctx, &path);
            }
        }
        let files = &mut self.shell.files;
        if let Some((path, text, rx)) = &files.saving {
            match rx.try_recv() {
                Ok(result) => {
                    if let Some(f) = files.open.iter_mut().find(|f| f.path == *path) {
                        match result {
                            Ok(revision) => {
                                f.saved = text.clone();
                                f.revision = revision;
                                f.error = None;
                            }
                            Err(e) => f.error = Some(e.to_string()),
                        }
                    }
                    files.saving = None;
                }
                Err(mpsc::TryRecvError::Empty) => {}
                Err(mpsc::TryRecvError::Disconnected) => files.saving = None,
            }
        }
        if files.saving.is_none() {
            let due = files.open.iter().position(|f| {
                f.dirty() && f.error.is_none() && f.edited.elapsed() >= AUTOSAVE_AFTER
            });
            if let Some(i) = due {
                self.start_save(ctx, i);
            }
        }
        // Quitting: keep outside writing first (a quick synchronous save).
        if ctx.input(|i| i.viewport().close_requested()) && !self.allow_close {
            let mut kept = true;
            for f in self.shell.files.open.iter_mut().filter(|f| f.dirty()) {
                match outside::save(&f.path, &f.revision, &f.text) {
                    Ok(revision) => {
                        f.saved = f.text.clone();
                        f.revision = revision;
                    }
                    Err(e) => {
                        f.error = Some(e.to_string());
                        kept = false;
                    }
                }
            }
            if !kept {
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                self.notice = Some(
                    "An outside file could not be saved, so Note Lab stays open. Copy your writing or close its tab.".into(),
                );
            }
        }
    }

    fn start_save(&mut self, ctx: &egui::Context, index: usize) {
        let files = &mut self.shell.files;
        let Some(f) = files.open.get(index) else {
            return;
        };
        if files.saving.is_some() || !f.dirty() {
            return;
        }
        let (path, text, revision) = (f.path.clone(), f.text.clone(), f.revision.clone());
        let (tx, rx) = mpsc::channel();
        let repaint = ctx.clone();
        let target = path.clone();
        let written = text.clone();
        std::thread::spawn(move || {
            let _ = tx.send(outside::save(&target, &revision, &written));
            repaint.request_repaint();
        });
        files.saving = Some((path, text, rx));
    }

    /// Save the shown outside file now (⌘S).
    pub(in crate::desktop) fn save_standalone(&mut self, ctx: &egui::Context, _now: bool) {
        if let Some(i) = self.shell.files.active() {
            if let Some(f) = self.shell.files.open.get_mut(i) {
                // A failed save is tried again on request.
                f.error = None;
            }
            self.start_save(ctx, i);
        }
    }

    /// Close the shown outside file (its writing is saved first).
    pub(in crate::desktop) fn close_standalone(&mut self, ctx: &egui::Context) {
        let Some(i) = self.shell.files.active() else {
            return;
        };
        self.close_file_at(ctx, i);
    }

    fn close_file_at(&mut self, _ctx: &egui::Context, i: usize) {
        let files = &mut self.shell.files;
        let Some(f) = files.open.get_mut(i) else {
            return;
        };
        if f.dirty() {
            match outside::save(&f.path, &f.revision, &f.text) {
                Ok(_) => {}
                Err(e) => {
                    f.error = Some(e.to_string());
                    self.notice = Some(format!(
                        "{} could not be saved ({e}), so its tab stays open.",
                        f.name
                    ));
                    return;
                }
            }
        }
        files.open.remove(i);
        files.active = match files.active {
            Some(a) if a == i => (!files.open.is_empty() && self.vault.is_none())
                .then(|| i.min(files.open.len().saturating_sub(1))),
            Some(a) if a > i => Some(a - 1),
            other => other,
        };
    }

    /// Draw the shown outside file in the document area; `false` when none
    /// is shown (the notebook's document draws instead).
    pub(in crate::desktop) fn standalone_document(&mut self, ctx: &egui::Context) -> bool {
        let Some(active) = self.shell.files.active() else {
            return false;
        };
        let has_vault = self.vault.is_some();
        let mut pick = None;
        let mut close = None;
        let mut back = false;
        let mut save = false;
        let body = 16.0 * theme::text_scale();
        let saving = self.shell.files.saving.as_ref().map(|s| s.0.clone());
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE.fill(paper()).inner_margin(egui::Margin::symmetric(24, 14)))
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    if has_vault {
                        let r = ui.add(chrome::Action::new("← Notebook").role(chrome::Role::Quiet).small());
                        r.widget_info(|| {
                            egui::WidgetInfo::labeled(egui::WidgetType::Button, true, "Back to the notebook")
                        });
                        back |= r.clicked();
                        ui.add_space(6.0);
                    }
                    for (i, f) in self.shell.files.open.iter().enumerate() {
                        let mark = if f.dirty() { " •" } else { "" };
                        let tab = ui.add(
                            chrome::Action::new(&format!("{}{mark}", f.name))
                                .role(if i == active { chrome::Role::Secondary } else { chrome::Role::Quiet })
                                .small(),
                        );
                        let label = format!("Outside file: {}", f.name);
                        tab.widget_info(|| {
                            egui::WidgetInfo::selected(egui::WidgetType::Button, true, i == active, &label)
                        });
                        if tab.clicked() {
                            pick = Some(i);
                        }
                        if chrome::icon_button(ui, chrome::Icon::Close, &format!("Close {}", f.name)).clicked() {
                            close = Some(i);
                        }
                    }
                });
                ui.separator();
                let Some(f) = self.shell.files.open.get_mut(active) else {
                    return;
                };
                ui.horizontal(|ui| {
                    ui.label(RichText::new(&f.name).size(18.0).color(ink()));
                    ui.add_space(8.0);
                    let mut write = f.write;
                    if chrome::segmented(ui, &mut write, &[(true, "Edit file"), (false, "Preview file")]).is_some() {
                        f.write = write;
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        save = ui
                            .add_enabled(f.dirty(), chrome::Action::new("Save").small())
                            .clicked();
                        let (state, color) = if let Some(e) = &f.error {
                            (format!("Not saved: {e}"), red())
                        } else if saving.as_deref() == Some(f.path.as_path()) {
                            ("Saving…".to_owned(), muted())
                        } else if f.dirty() {
                            ("Unsaved writing".to_owned(), unsaved())
                        } else {
                            ("Saved to its own file".to_owned(), saved())
                        };
                        ui.add(egui::Label::new(RichText::new(state).size(11.5).color(color)).truncate());
                    });
                });
                chrome::note(ui, &format!("Outside the notebook: {}", f.path.display()));
                ui.add_space(8.0);
                if f.write {
                    egui::ScrollArea::vertical()
                        .id_salt(("standalone_scroll", &f.path))
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            let mut layouter = |ui: &egui::Ui, text: &str, wrap: f32| {
                                ui.fonts(|fonts| {
                                    fonts.layout_job(super::super::markdown_style::layout(text, body, wrap))
                                })
                            };
                            let out = egui::TextEdit::multiline(&mut f.text)
                                .id(editor_id(&f.path))
                                .font(egui::TextStyle::Body)
                                .desired_width(ui.available_width().min(760.0))
                                .desired_rows(24)
                                .frame(false)
                                .layouter(&mut layouter)
                                .show(ui);
                            if out.response.changed() {
                                f.edited = Instant::now();
                                f.blocks = None;
                            }
                        });
                } else {
                    let revision = crate::revision(&f.text);
                    if f.blocks.as_ref().is_none_or(|(r, _)| *r != revision) {
                        f.blocks = Some((revision, Arc::new(super::super::reader::read_blocks(&f.text))));
                    }
                    let blocks = f.blocks.as_ref().map(|(_, b)| b.clone()).unwrap_or_default();
                    let mut clicked = None;
                    egui::ScrollArea::vertical()
                        .id_salt(("standalone_read", &f.path))
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            ui.set_max_width(760.0);
                            let mut nav = super::super::reader::ReadNavigation::default();
                            for block in blocks.iter() {
                                if let Some(link) = super::super::reader::draw_read_block(ui, block, &mut nav) {
                                    clicked = Some(link);
                                }
                            }
                        });
                    if let Some(link) = clicked {
                        if link.is_external() {
                            ui.ctx().open_url(egui::OpenUrl::new_tab(&link.destination));
                        } else {
                            self.notice = Some(
                                "Links in an outside file are not followed; it is not part of a notebook.".into(),
                            );
                        }
                    }
                }
            });
        if back {
            self.shell.files.deactivate();
        }
        if let Some(i) = pick {
            self.shell.files.active = Some(i);
        }
        if save {
            self.save_standalone(ctx, true);
        }
        if let Some(i) = close {
            self.close_file_at(ctx, i);
        }
        true
    }
}
