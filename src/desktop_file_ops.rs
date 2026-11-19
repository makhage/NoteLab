//! Rename or move a note (its links follow), move a note to the notebook
//! trash, and create folders. Opened from the command palette or by
//! right-clicking a note or folder in the sidebar. Each operation waits for
//! open writing to save, then runs once under the vault lock.
use super::*;
use crate::storage::{MergeReport, RenameReport};
use chrome::{Action, Role};

#[derive(Clone)]
pub(super) enum FileDialog {
    Rename {
        id: String,
        path: String,
        focus: bool,
        error: Option<String>,
    },
    Trash {
        id: String,
        error: Option<String>,
    },
    Folder {
        path: String,
        focus: bool,
        error: Option<String>,
    },
    Merge {
        from: String,
        into: String,
        error: Option<String>,
    },
    SaveWorkspace {
        name: String,
        focus: bool,
        error: Option<String>,
    },
}

pub(super) enum Outcome {
    Renamed {
        id: String,
        result: crate::Result<RenameReport>,
    },
    Merged {
        title: String,
        result: crate::Result<MergeReport>,
    },
    Workspaces {
        result: crate::Result<crate::workspaces::SavedWorkspaces>,
        message: String,
    },
    CanvasSaved {
        path: String,
        result: crate::Result<String>,
    },
    /// A `.base` file saved: its new revision and text (depth slice).
    BaseSaved {
        path: String,
        result: crate::Result<(String, String)>,
    },
    /// Files dropped on a canvas, copied in (depth slice).
    CanvasDropped(super::canvas_view::Dropped),
    Trashed {
        id: String,
        title: String,
        result: crate::Result<(String, Snapshot)>,
    },
    Folder {
        path: String,
        result: crate::Result<()>,
    },
    /// The notebook's bookmarks after a change.
    Bookmarks {
        result: crate::Result<crate::bookmarks::SavedBookmarks>,
        added: bool,
    },
    /// A mention in another note turned into a link.
    Linked {
        result: crate::Result<Snapshot>,
        title: String,
    },
    /// A note made without the New note dialog (daily note, duplicate).
    Created {
        result: crate::Result<(Note, Snapshot)>,
        notice: String,
    },
    /// Files dropped on a note, copied in (images slice).
    Attached(super::attachments::Dropped),
    /// Files slice: tree renames, moves, copies, deletions and the trash.
    Files(super::files_view::Done),
}

fn key() -> egui::Id {
    egui::Id::new("file_dialog")
}
fn current(ctx: &egui::Context) -> Option<FileDialog> {
    ctx.data(|d| d.get_temp::<Option<FileDialog>>(key()))
        .flatten()
}
fn set(ctx: &egui::Context, dialog: Option<FileDialog>) {
    ctx.data_mut(|d| d.insert_temp(key(), dialog));
}

/// Right-click actions for a note row in the sidebar.
pub(super) fn note_menu(response: &egui::Response, id: &str) {
    response.context_menu(|ui| {
        if ui.button("Open in new tab").clicked() {
            super::tabs::request_open(ui.ctx(), id);
            ui.close_menu();
        }
        if ui.button("Open to the right").clicked() {
            super::split::open(ui.ctx(), id);
            ui.close_menu();
        }
        if ui.button("Rename or move…").clicked() {
            request_rename(ui.ctx(), id);
            ui.close_menu();
        }
        if ui.button("Move to trash…").clicked() {
            set(
                ui.ctx(),
                Some(FileDialog::Trash {
                    id: id.to_owned(),
                    error: None,
                }),
            );
            ui.close_menu();
        }
    });
}

fn merge_key() -> egui::Id {
    egui::Id::new("pending_merge")
}

pub(super) fn request_rename(ctx: &egui::Context, id: &str) {
    set(
        ctx,
        Some(FileDialog::Rename {
            id: id.to_owned(),
            path: String::new(),
            focus: true,
            error: None,
        }),
    );
}

fn request_folder(ctx: &egui::Context, inside: Option<&str>) {
    let path = match inside {
        Some(folder) if !folder.is_empty() => format!("{folder}/New folder"),
        _ => "New folder".into(),
    };
    set(
        ctx,
        Some(FileDialog::Folder {
            path,
            focus: true,
            error: None,
        }),
    );
}

/// A typed note path, with `.md` added when it was left off.
fn note_path(typed: &str) -> String {
    let path = typed.trim().trim_matches('/').to_owned();
    if path.to_lowercase().ends_with(".md") {
        path
    } else {
        format!("{path}.md")
    }
}

/// Links into `id` from other notes: (links, notes).
fn inbound(snapshot: &Snapshot, id: &str) -> (usize, usize) {
    let Ok(links) = snapshot.neighbors(id, true) else {
        return (0, 0);
    };
    let links: Vec<_> = links.into_iter().filter(|c| c.source_id != id).collect();
    let notes: std::collections::BTreeSet<_> = links.iter().map(|c| &c.source_id).collect();
    (links.len(), notes.len())
}

fn plural(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

impl NoteLabApp {
    pub(super) fn start_rename(&mut self, ctx: &egui::Context) {
        if let Some(id) = self.current.clone() {
            request_rename(ctx, &id);
        }
    }
    pub(super) fn start_trash(&mut self, ctx: &egui::Context) {
        if let Some(id) = self.current.clone() {
            set(ctx, Some(FileDialog::Trash { id, error: None }));
        }
    }
    /// Choose the note to merge the current one into, from search.
    pub(super) fn start_merge(&mut self, ctx: &egui::Context) {
        if let Some(id) = self.current.clone() {
            ctx.data_mut(|d| d.insert_temp(merge_key(), Some(id)));
            self.query.clear();
            self.search_revision.clear();
            self.show_search();
        }
    }

    /// After search: the note chosen becomes the merge target, confirmed in
    /// a dialog. Closing search without a choice cancels.
    pub(super) fn update_merge(&mut self, ctx: &egui::Context) {
        let Some(from) = ctx
            .data(|d| d.get_temp::<Option<String>>(merge_key()))
            .flatten()
        else {
            return;
        };
        match self.current.clone() {
            Some(into) if into != from => {
                ctx.data_mut(|d| d.insert_temp(merge_key(), None::<String>));
                set(
                    ctx,
                    Some(FileDialog::Merge {
                        from,
                        into,
                        error: None,
                    }),
                );
            }
            _ if !self.search_open => {
                ctx.data_mut(|d| d.insert_temp(merge_key(), None::<String>));
            }
            _ => {}
        }
    }

    pub(super) fn start_save_workspace(&mut self, ctx: &egui::Context) {
        set(
            ctx,
            Some(FileDialog::SaveWorkspace {
                name: String::new(),
                focus: true,
                error: None,
            }),
        );
    }

    pub(super) fn start_new_folder(&mut self, ctx: &egui::Context) {
        let folder = self
            .current
            .as_ref()
            .and_then(|id| self.snapshot.as_ref()?.note(id).ok())
            .and_then(|n| n.path.rsplit_once('/').map(|(f, _)| f.to_owned()));
        request_folder(ctx, folder.as_deref());
    }

    /// Why a file operation can't run yet, if it can't.
    fn file_op_wait(&self) -> Option<&'static str> {
        if self.buffers.values().any(|b| b.dirty() && b.conflict) {
            Some("A note has unsaved writing that conflicts with the file. Resolve it first.")
        } else if self.dirty() {
            Some("Saving your writing first…")
        } else if self.busy.is_some() {
            Some("Working…")
        } else {
            None
        }
    }

    pub(super) fn file_dialog(&mut self, ctx: &egui::Context) {
        let Some(mut dialog) = current(ctx) else {
            return;
        };
        let Some(snapshot) = self.snapshot.clone() else {
            set(ctx, None);
            return;
        };
        // Save open writing now rather than waiting for the idle autosave.
        if self.busy.is_none() {
            if let Some(id) = self
                .buffers
                .iter()
                .find(|(_, b)| b.dirty() && !b.conflict && b.error.is_none())
                .map(|(id, _)| id.clone())
            {
                self.save(ctx, id);
            }
        }
        let wait = self.file_op_wait();
        let mut open = true;
        let mut go = false;
        let mut cancel = false;
        match &mut dialog {
            FileDialog::Rename {
                id,
                path,
                focus,
                error,
            } => {
                let Ok(note) = snapshot.note(id) else {
                    set(ctx, None);
                    return;
                };
                if path.is_empty() {
                    *path = note.path.trim_end_matches(".md").to_owned();
                }
                let (links, notes) = inbound(&snapshot, id);
                let target = note_path(path);
                let changed = !path.trim().is_empty() && target != note.path;
                chrome::dialog(
                    ctx,
                    "rename_note_window",
                    "Rename or move",
                    460.0,
                    chrome::Place::Centre,
                    Some(&mut open),
                    |ui| {
                        ui.label(RichText::new(&note.title).size(14.5));
                        ui.add_space(8.0);
                        let label = chrome::field_label(ui, "Path in this notebook");
                        let field = ui
                            .add(chrome::text_field(path, "Folder/Note name"))
                            .labelled_by(label.id);
                        if std::mem::take(focus) {
                            field.request_focus();
                        }
                        ui.add_space(2.0);
                        chrome::note(
                            ui,
                            &if links > 0 {
                                format!(
                                    "{} in {} point here; they are updated to keep working. Use an existing folder.",
                                    plural(links, "link", "links"),
                                    plural(notes, "note", "notes")
                                )
                            } else {
                                "Links from this note are updated to keep working. Use an existing folder."
                                    .to_owned()
                            },
                        );
                        super::workflow_view::merge_place(ui);
                        if let Some(e) = error.as_ref().map(String::as_str).or(wait) {
                            ui.add_space(6.0);
                            ui.label(RichText::new(e).size(13.0).color(if error.is_some() {
                                red()
                            } else {
                                muted()
                            }));
                        }
                        chrome::footer(ui, |ui| {
                            go = ui
                                .add_enabled(
                                    wait.is_none() && changed,
                                    Action::new("Rename").role(Role::Primary),
                                )
                                .clicked();
                            cancel = ui.add(Action::new("Cancel")).clicked();
                        });
                        go |= field.lost_focus()
                            && ui.input(|i| i.key_pressed(egui::Key::Enter))
                            && wait.is_none()
                            && changed;
                    },
                );
                if go {
                    let (v, id, revision) = (self.vault.clone(), id.clone(), note.revision.clone());
                    if let Some(v) = v {
                        *error = None;
                        self.job(ctx, "Renaming", move || {
                            AppEvent::FileOp(Outcome::Renamed {
                                result: v.rename(&id, &revision, &target),
                                id,
                            })
                        });
                    }
                }
            }
            FileDialog::Trash { id, error } => {
                let Ok(note) = snapshot.note(id) else {
                    set(ctx, None);
                    return;
                };
                let (links, notes) = inbound(&snapshot, id);
                chrome::dialog(
                    ctx,
                    "trash_note_window",
                    "Move this note to the trash",
                    440.0,
                    chrome::Place::Centre,
                    Some(&mut open),
                    |ui| {
                        ui.label(
                            RichText::new(format!("Move “{}” out of this notebook?", note.title))
                                .size(14.5),
                        );
                        ui.add_space(6.0);
                        chrome::note(
                            ui,
                            "The file is kept in the notebook's .note-lab/trash folder, and its saved history stays. Move it back to restore it.",
                        );
                        if links > 0 {
                            ui.add_space(6.0);
                            ui.label(
                                RichText::new(format!(
                                    "{} in {} will stop resolving.",
                                    plural(links, "link", "links"),
                                    plural(notes, "note", "notes")
                                ))
                                .size(13.0)
                                .color(ink()),
                            );
                        }
                        if let Some(e) = error.as_ref().map(String::as_str).or(wait) {
                            ui.add_space(6.0);
                            ui.label(RichText::new(e).size(13.0).color(if error.is_some() {
                                red()
                            } else {
                                muted()
                            }));
                        }
                        chrome::footer(ui, |ui| {
                            go = ui
                                .add_enabled(
                                    wait.is_none(),
                                    Action::new("Move to trash").role(Role::Primary),
                                )
                                .clicked();
                            cancel = ui.add(Action::new("Cancel")).clicked();
                        });
                    },
                );
                if go {
                    if let Some(v) = self.vault.clone() {
                        let (id, revision, title) =
                            (id.clone(), note.revision.clone(), note.title.clone());
                        *error = None;
                        self.job(ctx, "Moving to trash", move || {
                            AppEvent::FileOp(Outcome::Trashed {
                                result: v.trash(&id, &revision),
                                id,
                                title,
                            })
                        });
                    }
                }
            }
            FileDialog::Merge { from, into, error } => {
                let (Ok(from_note), Ok(into_note)) = (snapshot.note(from), snapshot.note(into))
                else {
                    set(ctx, None);
                    return;
                };
                let (links, notes) = inbound(&snapshot, from);
                chrome::dialog(
                    ctx,
                    "merge_note_window",
                    "Merge notes",
                    460.0,
                    chrome::Place::Centre,
                    Some(&mut open),
                    |ui| {
                        ui.label(
                            RichText::new(format!(
                                "Merge “{}” into “{}”?",
                                from_note.title, into_note.title
                            ))
                            .size(14.5),
                        );
                        ui.add_space(6.0);
                        chrome::note(
                            ui,
                            &format!(
                                "Its text is added to the {} of “{}”{}, and “{}” moves to the notebook trash. Its properties are not carried over.",
                                // Workflow slice: at the top or the bottom.
                                if super::workflow_view::merge_at_top(ui.ctx()) { "top" } else { "end" },
                                into_note.title,
                                if links > 0 {
                                    format!(
                                        "; {} in {} are pointed there",
                                        plural(links, "link", "links"),
                                        plural(notes, "note", "notes")
                                    )
                                } else {
                                    String::new()
                                },
                                from_note.title
                            ),
                        );
                        if let Some(e) = error.as_ref().map(String::as_str).or(wait) {
                            ui.add_space(6.0);
                            ui.label(RichText::new(e).size(13.0).color(if error.is_some() {
                                red()
                            } else {
                                muted()
                            }));
                        }
                        chrome::footer(ui, |ui| {
                            go = ui
                                .add_enabled(
                                    wait.is_none(),
                                    Action::new("Merge").role(Role::Primary),
                                )
                                .clicked();
                            cancel = ui.add(Action::new("Cancel")).clicked();
                        });
                    },
                );
                if go {
                    if let Some(v) = self.vault.clone() {
                        let (from, from_rev) = (from.clone(), from_note.revision.clone());
                        let (into, into_rev) = (into.clone(), into_note.revision.clone());
                        let title = from_note.title.clone();
                        let top = super::workflow_view::merge_at_top(ctx);
                        *error = None;
                        self.job(ctx, "Merging", move || {
                            AppEvent::FileOp(Outcome::Merged {
                                result: v.merge_at(&from, &from_rev, &into, &into_rev, top),
                                title,
                            })
                        });
                    }
                }
            }
            FileDialog::SaveWorkspace { name, focus, error } => {
                chrome::dialog(
                    ctx,
                    "save_workspace_window",
                    "Save layout as workspace",
                    420.0,
                    chrome::Place::Centre,
                    Some(&mut open),
                    |ui| {
                        let label = chrome::field_label(ui, "Workspace name");
                        let field = ui
                            .add(chrome::text_field(name, "Writing, Research…"))
                            .labelled_by(label.id);
                        if std::mem::take(focus) {
                            field.request_focus();
                        }
                        ui.add_space(2.0);
                        chrome::note(
                            ui,
                            "Keeps the open tabs, the split, the view, the sidebar and view settings. A workspace with the same name is replaced.",
                        );
                        if let Some(e) = error {
                            ui.add_space(6.0);
                            ui.label(RichText::new(e.as_str()).size(13.0).color(red()));
                        }
                        let ready = self.busy.is_none() && !name.trim().is_empty();
                        chrome::footer(ui, |ui| {
                            go = ui
                                .add_enabled(
                                    ready,
                                    Action::new("Save workspace").role(Role::Primary),
                                )
                                .clicked();
                            cancel = ui.add(Action::new("Cancel")).clicked();
                        });
                        go |= field.lost_focus()
                            && ui.input(|i| i.key_pressed(egui::Key::Enter))
                            && ready;
                    },
                );
                if go {
                    let w = self.capture_workspace(ctx, name);
                    let title = w.name.clone();
                    match self.change_workspaces(ctx, move |all| {
                        all.put(w);
                        format!("Saved the workspace {title}.")
                    }) {
                        Ok(()) => {
                            set(ctx, None);
                            return;
                        }
                        Err(e) => *error = Some(e),
                    }
                }
            }
            FileDialog::Folder { path, focus, error } => {
                chrome::dialog(
                    ctx,
                    "new_folder_window",
                    "New folder",
                    420.0,
                    chrome::Place::Centre,
                    Some(&mut open),
                    |ui| {
                        let label = chrome::field_label(ui, "Folder path");
                        let field = ui
                            .add(chrome::text_field(path, "Projects/Ideas"))
                            .labelled_by(label.id);
                        if std::mem::take(focus) {
                            field.request_focus();
                        }
                        ui.add_space(2.0);
                        chrome::note(
                            ui,
                            "Created inside this notebook; then name its first note.",
                        );
                        if let Some(e) = error {
                            ui.add_space(6.0);
                            ui.label(RichText::new(e.as_str()).size(13.0).color(red()));
                        }
                        let ready =
                            self.busy.is_none() && !path.trim().trim_matches('/').is_empty();
                        chrome::footer(ui, |ui| {
                            go = ui
                                .add_enabled(
                                    ready,
                                    Action::new("Create folder").role(Role::Primary),
                                )
                                .clicked();
                            cancel = ui.add(Action::new("Cancel")).clicked();
                        });
                        go |= field.lost_focus()
                            && ui.input(|i| i.key_pressed(egui::Key::Enter))
                            && ready;
                    },
                );
                if go {
                    if let Some(v) = self.vault.clone() {
                        let path = path.trim().trim_matches('/').to_owned();
                        *error = None;
                        self.job(ctx, "Creating folder", move || {
                            AppEvent::FileOp(Outcome::Folder {
                                result: v.create_folder(&path),
                                path,
                            })
                        });
                    }
                }
            }
        }
        let escape = ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
        if !open || cancel || escape {
            set(ctx, None);
        } else if current(ctx).is_some() {
            set(ctx, Some(dialog));
        }
    }

    pub(super) fn file_op_done(&mut self, ctx: &egui::Context, outcome: Outcome) {
        let fail = |ctx: &egui::Context, e: crate::Error| {
            if let Some(mut dialog) = current(ctx) {
                match &mut dialog {
                    FileDialog::Rename { error, .. }
                    | FileDialog::Trash { error, .. }
                    | FileDialog::Folder { error, .. }
                    | FileDialog::Merge { error, .. }
                    | FileDialog::SaveWorkspace { error, .. } => *error = Some(e.to_string()),
                }
                set(ctx, Some(dialog));
            }
        };
        match outcome {
            Outcome::Renamed { id, result } => match result {
                Ok(report) => {
                    set(ctx, None);
                    let RenameReport {
                        note,
                        snapshot,
                        links_updated,
                        notes_updated,
                        unresolved,
                        failed,
                        canvases_updated,
                    } = report;
                    self.apply_snapshot(snapshot);
                    self.reader_cache = None;
                    let mut message = format!("Renamed to {}.", note.path);
                    if links_updated > 0 {
                        message.push_str(&format!(
                            " Updated {} in {}.",
                            plural(links_updated, "link", "links"),
                            plural(notes_updated.len(), "note", "notes")
                        ));
                    }
                    // Links slice: canvas cards that show the note.
                    if !canvases_updated.is_empty() {
                        message.push_str(&format!(
                            " Updated its cards in {}.",
                            plural(canvases_updated.len(), "canvas", "canvases")
                        ));
                        self.reload_open_canvas(ctx, &canvases_updated);
                    }
                    if !unresolved.is_empty() {
                        message.push_str(&format!(
                            " {} left as written: no unambiguous new form ({}).",
                            plural(unresolved.len(), "link was", "links were"),
                            unresolved
                                .iter()
                                .take(3)
                                .map(|(path, link)| format!("{link} in {path}"))
                                .collect::<Vec<_>>()
                                .join("; ")
                        ));
                    }
                    for (path, e) in failed.iter().take(3) {
                        message.push_str(&format!(" Could not update links in {path}: {e}."));
                    }
                    self.notice = Some(message);
                    debug_assert_eq!(note.id, id);
                }
                // Render slice: a rename from the inline title has no dialog.
                Err(e) if current(ctx).is_none() => {
                    self.notice = Some(format!("Could not rename: {e}"));
                }
                Err(e) => fail(ctx, e),
            },
            Outcome::Trashed { id, title, result } => match result {
                Ok((relative, snapshot)) => {
                    set(ctx, None);
                    self.buffers.remove(&id);
                    self.recovered_drafts.remove(&id);
                    let next = snapshot.notes.first().map(|n| n.id.clone());
                    self.apply_snapshot(snapshot);
                    if self.current.as_deref() == Some(id.as_str()) {
                        self.current = None;
                        if let Some(next) = next {
                            self.select_untracked(&next);
                        }
                    }
                    self.reader_cache = None;
                    self.notice = Some(format!("Moved “{title}” to the trash ({relative})."));
                }
                Err(e) => fail(ctx, e),
            },
            Outcome::Bookmarks { result, added } => self.bookmarks_saved(ctx, result, added),
            Outcome::Attached(dropped) => self.attachments_added(ctx, dropped),
            Outcome::Files(done) => self.files_done(ctx, done),
            Outcome::Workspaces { result, message } => self.workspaces_saved(ctx, result, message),
            Outcome::CanvasSaved { path, result } => self.canvas_saved(ctx, path, result),
            Outcome::BaseSaved { path, result } => self.base_saved(ctx, path, result),
            Outcome::CanvasDropped(dropped) => self.canvas_files_added(ctx, dropped),
            Outcome::Merged { title, result } => match result {
                Ok(report) => {
                    set(ctx, None);
                    let MergeReport {
                        into,
                        snapshot,
                        trashed,
                        links_updated,
                        notes_updated,
                        unresolved,
                        failed,
                    } = report;
                    let gone: Vec<String> = self
                        .buffers
                        .keys()
                        .filter(|id| snapshot.note(id).is_err())
                        .cloned()
                        .collect();
                    for id in gone {
                        self.buffers.remove(&id);
                        self.recovered_drafts.remove(&id);
                    }
                    self.apply_snapshot(snapshot);
                    self.select(&into.id);
                    self.reader_cache = None;
                    let mut message = format!("Merged “{title}” into {} ({trashed}).", into.path);
                    if links_updated > 0 {
                        message.push_str(&format!(
                            " Updated {} in {}.",
                            plural(links_updated, "link", "links"),
                            plural(notes_updated.len().max(1), "note", "notes")
                        ));
                    }
                    if !unresolved.is_empty() {
                        message.push_str(&format!(
                            " {} left as written.",
                            plural(unresolved.len(), "link was", "links were")
                        ));
                    }
                    for (path, e) in failed.iter().take(3) {
                        message.push_str(&format!(" Could not update links in {path}: {e}."));
                    }
                    self.notice = Some(message);
                }
                Err(e) => fail(ctx, e),
            },
            Outcome::Linked { result, title } => match result {
                Ok(snapshot) => {
                    self.apply_snapshot(snapshot);
                    self.notice = Some(format!("Linked the mention in {title}."));
                }
                Err(e) => self.notice = Some(format!("Could not link the mention in {title}: {e}")),
            },
            Outcome::Created { result, notice } => match result {
                Ok((note, snapshot)) => {
                    self.apply_snapshot(snapshot);
                    if self.finish_extract(ctx, &note) {
                        if self.notice.is_none() {
                            self.notice = Some(notice);
                        }
                        return;
                    }
                    self.select(&note.id);
                    self.mode = Mode::Write;
                    self.editor_focus = true;
                    self.notice = Some(notice);
                }
                Err(e) => self.notice = Some(format!("Could not create the note: {e}")),
            },
            Outcome::Folder { path, result } => match result {
                Ok(()) => {
                    set(ctx, None);
                    self.show_new(None, None, None);
                    if let Some(d) = self.new_note.as_mut() {
                        d.path = format!("{path}/{}", d.path);
                    }
                    self.notice = Some(format!("Created the folder {path}. Name its first note."));
                }
                Err(e) => fail(ctx, e),
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::note_path;

    #[test]
    fn typed_paths_get_one_markdown_extension() {
        assert_eq!(note_path("Plans/Idea"), "Plans/Idea.md");
        assert_eq!(note_path(" Plans/Idea.MD "), "Plans/Idea.MD");
        assert_eq!(note_path("/Idea/"), "Idea.md");
    }
}
