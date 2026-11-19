//! Files slice: what the tree's right-click menus, dragging and palette
//! commands do. Renames, moves, copies and deletions run off the UI thread
//! through the guarded `Vault` functions (one lock each, every item
//! revision-checked against what was shown), after open writing is saved.
//! A note's rename uses the existing Rename dialog; folders and other files
//! get a name field here. Deleting follows Settings → Files: the notebook
//! trash (default), the system trash, or for good (always confirmed).
use super::*;
use crate::storage::{Deletion, Doomed};
use std::path::Path;

/// Palette commands from this slice (`Command::Files`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in super::super) enum FilesCommand {
    AttachFile,
    ShowTrash,
    ExpandAll,
}

/// One rename or move, as it went.
pub(in super::super) struct Moved {
    pub to: String,
    pub links: usize,
    pub notes: usize,
    pub unresolved: usize,
    pub failed: Vec<(String, String)>,
}

/// Finished background work from this slice.
pub(in super::super) enum Done {
    Moved {
        /// A folder made first (New folder, New folder with selection).
        made: Option<(String, crate::Result<()>)>,
        results: Vec<(String, crate::Result<Moved>)>,
        snapshot: Option<Snapshot>,
    },
    Deleted {
        result: crate::Result<crate::storage::DeleteReport>,
        how: String,
    },
    Copied(crate::Result<String>),
    Restored(crate::Result<(String, Snapshot)>),
    Emptied(crate::Result<usize>),
}

#[derive(Clone)]
enum Dialog {
    Rename {
        item: Item,
        name: String,
        focus: bool,
        error: Option<String>,
    },
    Move {
        items: Vec<Item>,
        folder: String,
        focus: bool,
        error: Option<String>,
    },
    ConfirmMove {
        items: Vec<Item>,
        folder: String,
        links: usize,
        error: Option<String>,
    },
    Delete {
        items: Vec<Item>,
        /// Attachments only this note uses, once worked out.
        only: Arc<Mutex<Option<Vec<String>>>>,
        with_only: bool,
        error: Option<String>,
    },
    NewFolder {
        path: String,
        focus: bool,
        with: Vec<Item>,
        error: Option<String>,
    },
}

fn dialog_id() -> egui::Id {
    egui::Id::new("files_dialog")
}
fn current_dialog(ctx: &egui::Context) -> Option<Dialog> {
    ctx.data(|d| d.get_temp::<Option<Dialog>>(dialog_id()))
        .flatten()
}
fn set_dialog(ctx: &egui::Context, dialog: Option<Dialog>) {
    ctx.data_mut(|d| d.insert_temp(dialog_id(), dialog));
}
fn fail(ctx: &egui::Context, message: String) -> bool {
    let Some(mut dialog) = current_dialog(ctx) else {
        return false;
    };
    match &mut dialog {
        Dialog::Rename { error, .. }
        | Dialog::Move { error, .. }
        | Dialog::ConfirmMove { error, .. }
        | Dialog::Delete { error, .. }
        | Dialog::NewFolder { error, .. } => *error = Some(message),
    }
    set_dialog(ctx, Some(dialog));
    true
}

fn plural(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}
fn join(folder: &str, name: &str) -> String {
    if folder.is_empty() {
        name.to_owned()
    } else {
        format!("{folder}/{name}")
    }
}
fn name_of(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}
fn item(node: &Node) -> Item {
    Item {
        path: node.path.clone(),
        kind: node.kind,
    }
}
/// What an item is called in messages.
fn kind_word(kind: EntryKind) -> &'static str {
    match kind {
        EntryKind::Folder => "folder",
        EntryKind::Note => "note",
        EntryKind::Canvas => "canvas",
        EntryKind::Base => "base",
        EntryKind::Attachment => "file",
    }
}

/// The right-click menu for a row: the whole selection when the row is
/// part of it, otherwise what fits this kind of item.
pub(super) fn menu(
    ui: &mut egui::Ui,
    s: &Snapshot,
    model: &Model,
    node: &Node,
    chosen: &Selection,
) {
    let ctx = ui.ctx().clone();
    let act = |ui: &mut egui::Ui, label: &str, action: Action| {
        if ui.button(label).clicked() {
            push(&ctx, action);
            ui.close_menu();
        }
    };
    if chosen.paths.len() > 1 && chosen.paths.contains(&node.path) {
        let items: Vec<Item> = chosen
            .paths
            .iter()
            .filter_map(|p| model.find(p))
            .map(item)
            .collect();
        ui.label(RichText::new(plural(items.len(), "item", "items")).color(muted()));
        act(ui, "Move to…", Action::MoveTo(items.clone()));
        act(
            ui,
            "New folder with selection…",
            Action::NewFolderWith(items.clone()),
        );
        act(ui, "Delete…", Action::Delete(items));
        return;
    }
    let it = item(node);
    let path = node.path.clone();
    let folder = if node.kind == EntryKind::Folder {
        path.clone()
    } else {
        crate::files::folder_of(&path).to_owned()
    };
    let note = node.note.and_then(|i| s.notes.get(i));
    match node.kind {
        EntryKind::Folder => {
            act(ui, "New note here", Action::NewNote(folder.clone()));
            act(ui, "New folder here…", Action::NewFolder(folder.clone()));
        }
        EntryKind::Note => {
            if let Some(n) = note {
                if ui.button("Open in new tab").clicked() {
                    super::super::tabs::request_open(&ctx, &n.id);
                    ui.close_menu();
                }
                if ui.button("Open to the right").clicked() {
                    super::super::split::open(&ctx, &n.id);
                    ui.close_menu();
                }
            }
            act(ui, "New note here", Action::NewNote(folder.clone()));
        }
        _ => {
            act(ui, "Open", Action::Open(path.clone()));
            act(ui, "New note here", Action::NewNote(folder.clone()));
        }
    }
    ui.separator();
    act(ui, "Rename…", Action::Rename(it.clone()));
    act(ui, "Move to…", Action::MoveTo(vec![it.clone()]));
    if node.kind != EntryKind::Folder {
        act(ui, "Make a copy", Action::Copy(it.clone()));
    }
    if node.kind == EntryKind::Note {
        act(ui, "Merge with…", Action::Merge(path.clone()));
    }
    act(ui, "Delete…", Action::Delete(vec![it.clone()]));
    ui.separator();
    act(ui, "Copy path", Action::CopyPath(path.clone(), false));
    act(ui, "Copy full path", Action::CopyPath(path.clone(), true));
    // Panes slice: folders and files are bookmarks of their own.
    act(ui, "Bookmark", Action::Bookmark(it.clone()));
    ui.separator();
    if node.kind != EntryKind::Folder {
        act(ui, "Open in default app", Action::OpenDefault(path.clone()));
    }
    act(ui, "Reveal in Finder", Action::Reveal(path.clone()));
    if node.kind == EntryKind::Folder {
        act(ui, "Search in folder", Action::SearchIn(path.clone()));
        act(
            ui,
            "Set as attachment folder",
            Action::SetAttachmentFolder(path),
        );
    }
}

/// The macOS trash, through `NSFileManager` (a file there can be put back
/// from Finder).
#[cfg(all(target_os = "macos", not(test)))]
fn system_trash(path: &Path) -> std::io::Result<()> {
    use objc2_foundation::{NSFileManager, NSString, NSURL};
    let text = path
        .to_str()
        .ok_or_else(|| std::io::Error::other("its path is not valid text"))?;
    let url = NSURL::fileURLWithPath(&NSString::from_str(text));
    NSFileManager::defaultManager()
        .trashItemAtURL_resultingItemURL_error(&url, None)
        .map_err(|e| std::io::Error::other(e.localizedDescription().to_string()))
}
/// Tests never touch the user's trash; other systems have none to use.
#[cfg(any(not(target_os = "macos"), test))]
fn system_trash(_path: &Path) -> std::io::Result<()> {
    Err(std::io::Error::other(
        "the system trash is not available here",
    ))
}

/// A planned rename or move, with what the item was when it was shown.
enum Planned {
    Note {
        id: String,
        revision: String,
        to: String,
    },
    File {
        from: String,
        to: String,
        stamp: crate::storage::FileStamp,
    },
    Folder {
        from: String,
        to: String,
        notes: Vec<(String, String)>,
    },
}

fn notes_inside(s: &Snapshot, folder: &str) -> Vec<(String, String)> {
    let prefix = format!("{folder}/");
    s.notes
        .iter()
        .filter(|n| n.path.starts_with(&prefix))
        .map(|n| (n.id.clone(), n.revision.clone()))
        .collect()
}

impl NoteLabApp {
    /// Why a file operation must wait, if it must.
    fn files_wait(&self) -> Option<&'static str> {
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

    fn files_notice_settings(
        &mut self,
        ctx: &egui::Context,
        change: impl FnOnce(&mut crate::settings::Files),
    ) {
        let mut next = self.notebook_settings.settings.clone();
        change(&mut next.files);
        self.change_settings(ctx, next);
    }

    pub(super) fn files_action(&mut self, ctx: &egui::Context, action: Action) {
        let Some(s) = self.snapshot.clone() else {
            return;
        };
        let root = self.vault.as_ref().map(|v| v.root().to_path_buf());
        let note_id = |path: &str| {
            s.notes
                .iter()
                .find(|n| n.path == path)
                .map(|n| n.id.clone())
        };
        match action {
            Action::Open(path) => match EntryKind::of_file(&path) {
                EntryKind::Canvas => self.open_canvas(ctx, &path),
                EntryKind::Base => self.open_base(ctx, &path),
                EntryKind::Note => {
                    if let Some(id) = note_id(&path) {
                        self.select(&id);
                    }
                }
                _ => {
                    if let Some(root) = root {
                        super::super::open_with::open(ctx, &root.join(&path));
                    }
                }
            },
            Action::NewNote(folder) => {
                self.show_new(None, None, None);
                let mut name = "Untitled".to_owned();
                let mut n = 2;
                while s.notes.iter().any(|x| {
                    x.path
                        .eq_ignore_ascii_case(&format!("{}.md", join(&folder, &name)))
                }) {
                    name = format!("Untitled {n}");
                    n += 1;
                }
                if let Some(d) = self.new_note.as_mut() {
                    d.path = join(&folder, &name);
                }
            }
            Action::NewFolder(parent) => set_dialog(
                ctx,
                Some(Dialog::NewFolder {
                    path: join(&parent, "New folder"),
                    focus: true,
                    with: Vec::new(),
                    error: None,
                }),
            ),
            Action::NewFolderWith(items) => {
                let parent = items
                    .first()
                    .map(|i| crate::files::folder_of(&i.path).to_owned())
                    .unwrap_or_default();
                set_dialog(
                    ctx,
                    Some(Dialog::NewFolder {
                        path: join(&parent, "New folder"),
                        focus: true,
                        with: items,
                        error: None,
                    }),
                );
            }
            Action::Rename(item) => {
                if item.kind == EntryKind::Note {
                    if let Some(id) = note_id(&item.path) {
                        super::super::file_ops::request_rename(ctx, &id);
                    }
                } else {
                    set_dialog(
                        ctx,
                        Some(Dialog::Rename {
                            name: name_of(&item.path).to_owned(),
                            item,
                            focus: true,
                            error: None,
                        }),
                    );
                }
            }
            Action::MoveTo(items) => {
                let folder = items
                    .first()
                    .map(|i| crate::files::folder_of(&i.path).to_owned())
                    .unwrap_or_default();
                set_dialog(
                    ctx,
                    Some(Dialog::Move {
                        items,
                        folder,
                        focus: true,
                        error: None,
                    }),
                );
            }
            Action::MoveInto(paths, folder) => {
                let model = last_model(ctx, self.tree_key());
                let items: Vec<Item> = paths
                    .iter()
                    .filter_map(|p| model.as_ref()?.find(p))
                    .map(item)
                    // Not into itself, its own folder, or below itself.
                    .filter(|i| {
                        i.path != folder
                            && crate::files::folder_of(&i.path) != folder
                            && !folder.starts_with(&format!("{}/", i.path))
                    })
                    .collect();
                if items.is_empty() {
                    return;
                }
                let links = self.links_affected(&s, &items);
                if links > 0 || self.files_wait().is_some() {
                    set_dialog(
                        ctx,
                        Some(Dialog::ConfirmMove {
                            items,
                            folder,
                            links,
                            error: None,
                        }),
                    );
                } else {
                    let moves = items
                        .into_iter()
                        .map(|i| {
                            let to = join(&folder, name_of(&i.path));
                            (i, to)
                        })
                        .collect();
                    self.start_moves(ctx, None, moves);
                }
            }
            Action::Copy(item) => {
                if item.kind == EntryKind::Note {
                    if let Some(id) = note_id(&item.path) {
                        self.select(&id);
                        self.duplicate_note(ctx);
                    }
                } else if let Some(v) = self.vault.clone() {
                    if self.busy.is_some() {
                        self.notice = Some("Wait for the current operation to finish.".into());
                        return;
                    }
                    self.job(ctx, "Copying", move || {
                        AppEvent::FileOp(super::super::file_ops::Outcome::Files(Done::Copied(
                            v.copy_file(&item.path),
                        )))
                    });
                }
            }
            Action::Delete(items) => {
                let f = &self.notebook_settings.settings.files;
                let permanent = f.deleted_files == "permanent";
                if f.confirm_delete || permanent || self.files_wait().is_some() {
                    let only = Arc::new(Mutex::new(None));
                    // A single note: the attachments only it uses, worked
                    // out off the UI thread.
                    if let [one] = items.as_slice() {
                        if let (EntryKind::Note, Some(id)) = (one.kind, note_id(&one.path)) {
                            let (listing, _) = listing(ctx);
                            let files: Vec<String> = listing
                                .entries
                                .iter()
                                .filter(|e| e.kind == EntryKind::Attachment)
                                .map(|e| e.path.clone())
                                .collect();
                            let (slot, s, ctx) = (only.clone(), s.clone(), ctx.clone());
                            std::thread::spawn(move || {
                                let found = crate::files::exclusive_files(&s, &files, &id);
                                *slot.lock().unwrap_or_else(|e| e.into_inner()) = Some(found);
                                ctx.request_repaint();
                            });
                        }
                    }
                    set_dialog(
                        ctx,
                        Some(Dialog::Delete {
                            items,
                            only,
                            with_only: false,
                            error: None,
                        }),
                    );
                } else {
                    self.start_delete(ctx, items, Vec::new());
                }
            }
            Action::CopyPath(path, full) => {
                let text = match (full, root) {
                    (true, Some(root)) => root.join(&path).display().to_string(),
                    _ => path,
                };
                ctx.copy_text(text.clone());
                self.notice = Some(format!("Copied {text}."));
            }
            Action::Bookmark(item) => match item.kind {
                EntryKind::Note => {
                    if let Some(id) = note_id(&item.path) {
                        self.change_pin(super::super::pins_view::PinAction::Toggle(id));
                    }
                }
                // Panes slice: a folder or file bookmark (version 2).
                EntryKind::Folder => self.toggle_bookmark(
                    ctx,
                    crate::bookmarks::Bookmark::Folder {
                        path: item.path.clone(),
                    },
                ),
                _ => self.toggle_bookmark(
                    ctx,
                    crate::bookmarks::Bookmark::File {
                        path: item.path.clone(),
                    },
                ),
            },
            Action::OpenDefault(path) => {
                if let Some(root) = root {
                    super::super::open_with::open(ctx, &root.join(path));
                }
            }
            Action::Reveal(path) => {
                if let Some(root) = root {
                    super::super::open_with::reveal(ctx, &root.join(path));
                }
            }
            // Panes slice: the search pane, its query starting with the folder.
            Action::SearchIn(folder) => {
                self.open_search_pane(ctx, Some(crate::panes::folder_query(&folder)));
            }
            Action::Merge(path) => {
                if let Some(id) = note_id(&path) {
                    self.select(&id);
                    self.start_merge(ctx);
                }
            }
            Action::SetAttachmentFolder(folder) => {
                self.files_notice_settings(ctx, |f| {
                    f.attachments = folder.clone();
                    f.attachment_place = crate::files::AttachmentPlace::Folder.word().into();
                });
                self.notice = Some(format!("Attachments now go in {folder}/."));
            }
            Action::Sort(order) => {
                self.files_notice_settings(ctx, |f| f.sort = order.word().into());
            }
            Action::ExpandAll => self.expand_all_folders(ctx),
        }
    }

    /// Links that moving these items will rewrite (inbound links to the
    /// notes from notes staying put), plus notes that name a moved file.
    fn links_affected(&self, s: &Snapshot, items: &[Item]) -> usize {
        let mut moved: std::collections::HashSet<&str> = Default::default();
        let mut names = Vec::new();
        for i in items {
            match i.kind {
                EntryKind::Note => {
                    if let Some(n) = s.notes.iter().find(|n| n.path == i.path) {
                        moved.insert(n.id.as_str());
                    }
                }
                EntryKind::Folder => {
                    let prefix = format!("{}/", i.path);
                    for n in s.notes.iter().filter(|n| n.path.starts_with(&prefix)) {
                        moved.insert(n.id.as_str());
                    }
                    names.push(format!("{}/", i.path.to_lowercase()));
                }
                _ => names.push(name_of(&i.path).to_lowercase()),
            }
        }
        let inbound = s
            .connections
            .iter()
            .filter(|c| c.resolution == "resolved")
            .filter(|c| {
                c.target_id.as_deref().is_some_and(|t| moved.contains(t))
                    && !moved.contains(c.source_id.as_str())
            })
            .count();
        let mentions = if names.is_empty() {
            0
        } else {
            s.notes
                .iter()
                .filter(|n| !moved.contains(n.id.as_str()))
                .filter(|n| {
                    let lower = n.text.to_lowercase();
                    names.iter().any(|name| lower.contains(name.as_str()))
                })
                .count()
        };
        inbound + mentions
    }

    /// Rename or move each item to its new path, one guarded operation each,
    /// off the UI thread; `made` is a folder to create first.
    fn start_moves(
        &mut self,
        ctx: &egui::Context,
        made: Option<String>,
        moves: Vec<(Item, String)>,
    ) {
        let (Some(v), Some(s)) = (self.vault.clone(), self.snapshot.clone()) else {
            return;
        };
        if self.busy.is_some() {
            self.notice = Some("Wait for the current operation to finish.".into());
            return;
        }
        let mut planned = Vec::new();
        let mut early = Vec::new();
        for (item, to) in moves {
            if to == item.path {
                continue;
            }
            match item.kind {
                EntryKind::Note => match s.notes.iter().find(|n| n.path == item.path) {
                    Some(n) => planned.push((
                        item.path.clone(),
                        Planned::Note {
                            id: n.id.clone(),
                            revision: n.revision.clone(),
                            to,
                        },
                    )),
                    None => early.push((item.path.clone(), Err(crate::Error::Missing(item.path)))),
                },
                EntryKind::Folder => planned.push((
                    item.path.clone(),
                    Planned::Folder {
                        notes: notes_inside(&s, &item.path),
                        from: item.path,
                        to,
                    },
                )),
                _ => match v.file_stamp(&item.path) {
                    Ok(stamp) => planned.push((
                        item.path.clone(),
                        Planned::File {
                            from: item.path,
                            to,
                            stamp,
                        },
                    )),
                    Err(e) => early.push((item.path, Err(e))),
                },
            }
        }
        let label = if made.is_some() {
            "Creating folder"
        } else {
            "Moving"
        };
        self.job(ctx, label, move || {
            let mut results = early;
            let mut snapshot = None;
            let made = made.map(|path| {
                let result = v.create_folder(&path);
                (path, result)
            });
            if made.as_ref().is_none_or(|(_, r)| r.is_ok()) {
                for (from, plan) in planned {
                    let result = match plan {
                        Planned::Note { id, revision, to } => {
                            v.rename(&id, &revision, &to).map(|r| {
                                let mut moved = Moved {
                                    to: r.note.path.clone(),
                                    links: r.links_updated,
                                    notes: r.notes_updated.len(),
                                    unresolved: r.unresolved.len(),
                                    failed: r.failed,
                                };
                                snapshot = Some(r.snapshot);
                                // Its own links to files, judged from where it was.
                                let before = [(id.clone(), from.clone())].into();
                                match v.relink_moved_notes(&before) {
                                    Ok((links, s)) => {
                                        moved.links += links;
                                        snapshot = Some(s);
                                    }
                                    Err(e) => moved.failed.push((moved.to.clone(), e.to_string())),
                                }
                                moved
                            })
                        }
                        Planned::File { from, to, stamp } => {
                            v.move_file(&from, &to, &stamp).map(|r| {
                                snapshot = Some(r.snapshot);
                                Moved {
                                    to: r.to,
                                    links: r.links_updated,
                                    notes: r.notes_updated.len(),
                                    unresolved: r.unresolved.len(),
                                    failed: r.failed,
                                }
                            })
                        }
                        Planned::Folder { from, to, notes } => {
                            v.move_folder(&from, &to, &notes).map(|r| {
                                snapshot = Some(r.snapshot);
                                Moved {
                                    to: r.to,
                                    links: r.links_updated,
                                    notes: r.notes_updated.len(),
                                    unresolved: r.unresolved.len(),
                                    failed: r.failed,
                                }
                            })
                        }
                    };
                    results.push((from, result));
                }
            }
            if snapshot.is_none() && made.is_some() {
                snapshot = v.snapshot().ok();
            }
            AppEvent::FileOp(super::super::file_ops::Outcome::Files(Done::Moved {
                made,
                results,
                snapshot,
            }))
        });
    }

    /// Delete these items (and `also`, attachments only a trashed note
    /// used) the way Settings → Files says.
    fn start_delete(&mut self, ctx: &egui::Context, items: Vec<Item>, also: Vec<String>) {
        let (Some(v), Some(s)) = (self.vault.clone(), self.snapshot.clone()) else {
            return;
        };
        if self.busy.is_some() {
            self.notice = Some("Wait for the current operation to finish.".into());
            return;
        }
        let mut doomed = Vec::new();
        let mut problems = Vec::new();
        for i in items {
            match i.kind {
                EntryKind::Note => match s.notes.iter().find(|n| n.path == i.path) {
                    Some(n) => doomed.push(Doomed::Note {
                        id: n.id.clone(),
                        revision: n.revision.clone(),
                    }),
                    None => problems.push(format!("{} is no longer there", i.path)),
                },
                EntryKind::Folder => doomed.push(Doomed::Folder {
                    notes: notes_inside(&s, &i.path),
                    path: i.path,
                }),
                _ => match v.file_stamp(&i.path) {
                    Ok(stamp) => doomed.push(Doomed::File {
                        path: i.path,
                        stamp,
                    }),
                    Err(e) => problems.push(format!("{}: {e}", i.path)),
                },
            }
        }
        for path in also {
            if let Ok(stamp) = v.file_stamp(&path) {
                doomed.push(Doomed::File { path, stamp });
            }
        }
        if !problems.is_empty() {
            self.notice = Some(format!("Not deleted: {}.", problems.join("; ")));
        }
        if doomed.is_empty() {
            return;
        }
        let how = self.notebook_settings.settings.files.deleted_files.clone();
        self.job(ctx, "Deleting", move || {
            let result = match how.as_str() {
                "system" => v.delete_items(&doomed, Deletion::System(&system_trash)),
                "permanent" => v.delete_items(&doomed, Deletion::Permanent),
                _ => v.delete_items(&doomed, Deletion::Notebook),
            };
            AppEvent::FileOp(super::super::file_ops::Outcome::Files(Done::Deleted {
                result,
                how,
            }))
        });
    }

    /// Draw the open dialog, if any.
    pub(super) fn files_dialog(&mut self, ctx: &egui::Context) {
        let Some(mut dialog) = current_dialog(ctx) else {
            return;
        };
        if self.snapshot.is_none() {
            set_dialog(ctx, None);
            return;
        }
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
        let wait = self.files_wait();
        let mut open = true;
        let mut go = false;
        let mut cancel = false;
        let status = |ui: &mut egui::Ui, error: &Option<String>| {
            if let Some(e) = error.as_deref().or(wait) {
                ui.add_space(6.0);
                ui.label(RichText::new(e).size(13.0).color(if error.is_some() {
                    red()
                } else {
                    muted()
                }));
            }
        };
        let mut start: Option<(Option<String>, Vec<(Item, String)>)> = None;
        let mut delete: Option<(Vec<Item>, Vec<String>)> = None;
        match &mut dialog {
            Dialog::Rename {
                item,
                name,
                focus,
                error,
            } => {
                let typed = name.trim().to_owned();
                let to = join(crate::files::folder_of(&item.path), &typed);
                let ready = !typed.is_empty() && !typed.contains('/') && to != item.path;
                chrome::dialog(
                    ctx,
                    "files_rename_window",
                    &format!("Rename {}", kind_word(item.kind)),
                    440.0,
                    chrome::Place::Centre,
                    Some(&mut open),
                    |ui| {
                        ui.label(RichText::new(&item.path).size(14.0));
                        ui.add_space(8.0);
                        let label = chrome::field_label(ui, "New name");
                        let field = ui
                            .add(chrome::text_field(name, "Name"))
                            .labelled_by(label.id);
                        if std::mem::take(focus) {
                            field.request_focus();
                        }
                        chrome::note(
                            ui,
                            if item.kind == EntryKind::Folder {
                                "Every link into its notes and files is updated to keep working."
                            } else {
                                "Links and embeds that reach it are updated to keep working."
                            },
                        );
                        status(ui, error);
                        chrome::footer(ui, |ui| {
                            go = ui
                                .add_enabled(
                                    wait.is_none() && ready,
                                    chrome::Action::new("Rename").role(chrome::Role::Primary),
                                )
                                .clicked();
                            cancel = ui.add(chrome::Action::new("Cancel")).clicked();
                        });
                        go |= field.lost_focus()
                            && ui.input(|i| i.key_pressed(egui::Key::Enter))
                            && wait.is_none()
                            && ready;
                    },
                );
                if go {
                    *error = None;
                    start = Some((None, vec![(item.clone(), to)]));
                }
            }
            Dialog::Move {
                items,
                folder,
                focus,
                error,
            } => {
                let folders: Vec<String> = last_model(ctx, self.tree_key())
                    .map(|m| {
                        let typed = folder.trim().to_lowercase();
                        m.folders()
                            .filter(|f| typed.is_empty() || f.to_lowercase().contains(&typed))
                            .take(8)
                            .map(str::to_owned)
                            .collect()
                    })
                    .unwrap_or_default();
                chrome::dialog(
                    ctx,
                    "files_move_window",
                    &format!("Move {}", plural(items.len(), "item", "items")),
                    460.0,
                    chrome::Place::Centre,
                    Some(&mut open),
                    |ui| {
                        let label = chrome::field_label(ui, "Move into folder");
                        let field = ui
                            .add(chrome::text_field(
                                folder,
                                "Leave empty for the notebook folder",
                            ))
                            .labelled_by(label.id);
                        if std::mem::take(focus) {
                            field.request_focus();
                        }
                        for f in &folders {
                            if ui.selectable_label(false, f).clicked() {
                                *folder = f.clone();
                            }
                        }
                        chrome::note(ui, "An existing folder. Links are updated to keep working.");
                        status(ui, error);
                        chrome::footer(ui, |ui| {
                            go = ui
                                .add_enabled(
                                    wait.is_none(),
                                    chrome::Action::new("Move").role(chrome::Role::Primary),
                                )
                                .clicked();
                            cancel = ui.add(chrome::Action::new("Cancel")).clicked();
                        });
                    },
                );
                if go {
                    *error = None;
                    let target = folder.trim().trim_matches('/').to_owned();
                    start = Some((
                        None,
                        items
                            .iter()
                            .map(|i| (i.clone(), join(&target, name_of(&i.path))))
                            .collect(),
                    ));
                }
            }
            Dialog::ConfirmMove {
                items,
                folder,
                links,
                error,
            } => {
                let place = if folder.is_empty() {
                    "the notebook folder".to_owned()
                } else {
                    folder.clone()
                };
                chrome::dialog(
                    ctx,
                    "files_confirm_move_window",
                    "Move and update links",
                    440.0,
                    chrome::Place::Centre,
                    Some(&mut open),
                    |ui| {
                        ui.label(
                            RichText::new(format!(
                                "Move {} into {place}?",
                                plural(items.len(), "item", "items")
                            ))
                            .size(14.5),
                        );
                        ui.add_space(6.0);
                        chrome::note(
                            ui,
                            &format!(
                                "About {} will be rewritten so they keep working.",
                                plural(*links, "link", "links")
                            ),
                        );
                        status(ui, error);
                        chrome::footer(ui, |ui| {
                            go = ui
                                .add_enabled(
                                    wait.is_none(),
                                    chrome::Action::new("Move").role(chrome::Role::Primary),
                                )
                                .clicked();
                            cancel = ui.add(chrome::Action::new("Cancel")).clicked();
                        });
                    },
                );
                if go {
                    *error = None;
                    start = Some((
                        None,
                        items
                            .iter()
                            .map(|i| (i.clone(), join(folder, name_of(&i.path))))
                            .collect(),
                    ));
                }
            }
            Dialog::Delete {
                items,
                only,
                with_only,
                error,
            } => {
                let how = self.notebook_settings.settings.files.deleted_files.clone();
                let found = only.lock().unwrap_or_else(|e| e.into_inner()).clone();
                let (title, explain, button) = match how.as_str() {
                    "permanent" => (
                        "Delete permanently",
                        "This cannot be undone: the files are removed for good.",
                        "Delete permanently",
                    ),
                    "system" => (
                        "Move to the system trash",
                        "They go to the Mac's Trash, where Finder can put them back.",
                        "Move to Trash",
                    ),
                    _ => (
                        "Move to the notebook trash",
                        "They go to the notebook's trash (.note-lab/trash); restore them from Show notebook trash.",
                        "Move to trash",
                    ),
                };
                chrome::dialog(
                    ctx,
                    "files_delete_window",
                    title,
                    440.0,
                    chrome::Place::Centre,
                    Some(&mut open),
                    |ui| {
                        let what = match items.as_slice() {
                            [one] => format!("“{}”", one.path),
                            many => plural(many.len(), "item", "items"),
                        };
                        ui.label(RichText::new(format!("Delete {what}?")).size(14.5));
                        ui.add_space(6.0);
                        chrome::note(ui, explain);
                        if let Some(files) = found.as_ref().filter(|f| !f.is_empty()) {
                            ui.add_space(6.0);
                            ui.checkbox(
                                with_only,
                                format!(
                                    "Also delete {} only this note uses",
                                    plural(files.len(), "attachment", "attachments")
                                ),
                            );
                            chrome::note(
                                ui,
                                &files.iter().take(4).cloned().collect::<Vec<_>>().join(", "),
                            );
                        }
                        status(ui, error);
                        chrome::footer(ui, |ui| {
                            go = ui
                                .add_enabled(
                                    wait.is_none(),
                                    chrome::Action::new(button).role(chrome::Role::Primary),
                                )
                                .clicked();
                            cancel = ui.add(chrome::Action::new("Cancel")).clicked();
                        });
                    },
                );
                if go {
                    *error = None;
                    let also = if *with_only {
                        found.unwrap_or_default()
                    } else {
                        Vec::new()
                    };
                    delete = Some((items.clone(), also));
                }
            }
            Dialog::NewFolder {
                path,
                focus,
                with,
                error,
            } => {
                let ready = !path.trim().trim_matches('/').is_empty();
                chrome::dialog(
                    ctx,
                    "files_new_folder_window",
                    if with.is_empty() {
                        "New folder"
                    } else {
                        "New folder with selection"
                    },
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
                        if !with.is_empty() {
                            chrome::note(
                                ui,
                                &format!(
                                    "{} move into it; links are updated.",
                                    plural(with.len(), "item", "items")
                                ),
                            );
                        }
                        status(ui, error);
                        chrome::footer(ui, |ui| {
                            go = ui
                                .add_enabled(
                                    wait.is_none() && ready,
                                    chrome::Action::new("Create folder")
                                        .role(chrome::Role::Primary),
                                )
                                .clicked();
                            cancel = ui.add(chrome::Action::new("Cancel")).clicked();
                        });
                        go |= field.lost_focus()
                            && ui.input(|i| i.key_pressed(egui::Key::Enter))
                            && wait.is_none()
                            && ready;
                    },
                );
                if go {
                    *error = None;
                    let folder = path.trim().trim_matches('/').to_owned();
                    let moves = with
                        .iter()
                        .map(|i| (i.clone(), join(&folder, name_of(&i.path))))
                        .collect();
                    start = Some((Some(folder), moves));
                }
            }
        }
        let escape = ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
        if !open || cancel || escape {
            set_dialog(ctx, None);
            return;
        }
        set_dialog(ctx, Some(dialog));
        if let Some((made, moves)) = start {
            self.start_moves(ctx, made, moves);
        }
        if let Some((items, also)) = delete {
            self.start_delete(ctx, items, also);
        }
    }

    /// A rename, move, copy or deletion finished.
    pub(in super::super) fn files_done(&mut self, ctx: &egui::Context, done: Done) {
        relist(ctx);
        match done {
            Done::Moved {
                made,
                results,
                snapshot,
            } => {
                if let Some(s) = snapshot {
                    self.apply_snapshot(s);
                    self.reader_cache = None;
                }
                let mut parts = Vec::new();
                let mut errors = Vec::new();
                if let Some((path, result)) = &made {
                    match result {
                        Ok(()) => parts.push(format!("Created the folder {path}.")),
                        Err(e) => errors.push(format!("Could not create {path}: {e}")),
                    }
                }
                let (mut moved, mut links, mut notes, mut unresolved) = (Vec::new(), 0, 0, 0);
                for (from, result) in results {
                    match result {
                        Ok(m) => {
                            links += m.links;
                            notes += m.notes;
                            unresolved += m.unresolved;
                            for (path, e) in m.failed.iter().take(3) {
                                errors.push(format!("{path}: {e}"));
                            }
                            moved.push((from, m.to));
                        }
                        Err(e) => errors.push(format!("{from}: {e}")),
                    }
                }
                // A canvas shown from a path that moved is closed.
                if let Some(board) = super::super::canvas_view::board(ctx) {
                    if moved.iter().any(|(from, _)| {
                        board.path == *from || board.path.starts_with(&format!("{from}/"))
                    }) {
                        super::super::canvas_view::close(ctx);
                    }
                }
                match moved.as_slice() {
                    [] => {}
                    [(_, to)] => parts.push(format!("Moved to {to}.")),
                    many => parts.push(format!("Moved {}.", plural(many.len(), "item", "items"))),
                }
                if links > 0 {
                    parts.push(format!(
                        "Updated {} in {}.",
                        plural(links, "link", "links"),
                        plural(notes.max(1), "note", "notes")
                    ));
                }
                if unresolved > 0 {
                    parts.push(format!(
                        "{} left as written: no unambiguous new form.",
                        plural(unresolved, "link was", "links were")
                    ));
                }
                set_selection(ctx, Selection::default());
                if errors.is_empty() {
                    set_dialog(ctx, None);
                } else if moved.is_empty() && fail(ctx, errors.join("; ")) {
                    return;
                } else {
                    set_dialog(ctx, None);
                    parts.push(format!("Not done: {}.", errors.join("; ")));
                }
                if let Some((path, Ok(()))) = &made {
                    // Show the new folder.
                    let mut open = ancestors(path);
                    open.push(path.clone());
                    self.open_folders(ctx, open);
                }
                self.notice = Some(parts.join(" "));
            }
            Done::Deleted { result, how } => match result {
                Ok(report) => {
                    set_dialog(ctx, None);
                    set_selection(ctx, Selection::default());
                    let crate::storage::DeleteReport {
                        done,
                        failed,
                        snapshot,
                    } = report;
                    let gone: Vec<String> = self
                        .buffers
                        .keys()
                        .filter(|id| snapshot.note(id).is_err())
                        .cloned()
                        .collect();
                    for id in &gone {
                        self.buffers.remove(id);
                        self.recovered_drafts.remove(id);
                    }
                    let next = snapshot.notes.first().map(|n| n.id.clone());
                    self.apply_snapshot(snapshot);
                    if self.current.as_ref().is_some_and(|c| gone.contains(c)) {
                        self.current = None;
                        if let Some(next) = next {
                            self.select_untracked(&next);
                        }
                    }
                    self.reader_cache = None;
                    if let Some(board) = super::super::canvas_view::board(ctx) {
                        if done.iter().any(|(p, _)| {
                            board.path == *p || board.path.starts_with(&format!("{p}/"))
                        }) {
                            super::super::canvas_view::close(ctx);
                        }
                    }
                    let place = match how.as_str() {
                        "permanent" => "Deleted for good",
                        "system" => "Moved to the system trash",
                        _ => "Moved to the notebook trash",
                    };
                    let mut message = match done.as_slice() {
                        [] => String::new(),
                        [(path, _)] => format!("{place}: {path}."),
                        many => format!("{place}: {}.", plural(many.len(), "item", "items")),
                    };
                    for (path, e) in failed.iter().take(3) {
                        message.push_str(&format!(" Not deleted: {path}: {e}."));
                    }
                    self.notice = Some(message.trim().to_owned());
                }
                Err(e) => {
                    if !fail(ctx, e.to_string()) {
                        self.notice = Some(format!("Nothing was deleted: {e}"));
                    }
                }
            },
            Done::Copied(result) => {
                self.notice = Some(match result {
                    Ok(path) => format!("Made a copy: {path}."),
                    Err(e) => format!("Could not copy: {e}"),
                });
            }
            Done::Restored(result) => self.restored(ctx, result),
            Done::Emptied(result) => self.emptied(ctx, result),
        }
    }

    /// Palette entries from this slice.
    pub(in super::super) fn files_entries(&self) -> Vec<super::super::palette::Entry> {
        use super::super::palette::{Command, Entry};
        let no_note = self.current.is_none().then_some("Open a note first");
        let busy = self
            .busy
            .is_some()
            .then_some("Wait for the current operation to finish");
        vec![
            Entry {
                command: Command::Files(FilesCommand::AttachFile),
                title: "Attach file…".into(),
                shortcut: "",
                unavailable: no_note.or(busy),
            },
            Entry {
                command: Command::Files(FilesCommand::ShowTrash),
                title: "Show notebook trash".into(),
                shortcut: "",
                unavailable: None,
            },
            Entry {
                command: Command::Files(FilesCommand::ExpandAll),
                title: "Expand all folders".into(),
                shortcut: "",
                unavailable: None,
            },
        ]
    }

    pub(in super::super) fn run_files_command(
        &mut self,
        ctx: &egui::Context,
        command: FilesCommand,
    ) {
        match command {
            FilesCommand::AttachFile => {
                let Some(files) = pick_files(ctx) else {
                    return;
                };
                if files.is_empty() {
                    return;
                }
                // Linked at the caret, so the note is shown for writing.
                self.mode = Mode::Write;
                super::super::canvas_view::close(ctx);
                self.attach_files(ctx, files);
            }
            FilesCommand::ShowTrash => self.show_trash(ctx),
            FilesCommand::ExpandAll => self.expand_all_folders(ctx),
        }
    }
}

/// Files chosen in the system's open dialog (tests: what they set).
#[cfg(not(test))]
fn pick_files(_ctx: &egui::Context) -> Option<Vec<PathBuf>> {
    rfd::FileDialog::new()
        .set_title("Attach files to this note")
        .pick_files()
}
#[cfg(test)]
pub(in super::super) fn test_pick_id() -> egui::Id {
    egui::Id::new("files_test_pick")
}
#[cfg(test)]
fn pick_files(ctx: &egui::Context) -> Option<Vec<PathBuf>> {
    ctx.data_mut(|d| d.remove_temp::<Vec<PathBuf>>(test_pick_id()))
}

fn section(ui: &mut egui::Ui, title: &str) {
    ui.label(RichText::new(title).size(13.5).color(ink()));
    ui.add_space(4.0);
}

/// Settings → Files, this slice's part: the tree, deleting, excluded files
/// and where attachments go.
pub(super) fn settings_section(ui: &mut egui::Ui, f: &mut crate::settings::Files) {
    use crate::files::{AttachmentPlace, SortOrder};
    ui.add_space(6.0);
    let mut place = AttachmentPlace::from_word(&f.attachment_place);
    if let Some(picked) = chrome::segmented(
        ui,
        &mut place,
        &[
            (AttachmentPlace::Folder, "That folder"),
            (AttachmentPlace::SameFolder, "The note's folder"),
            (AttachmentPlace::Subfolder, "A subfolder there"),
        ],
    ) {
        f.attachment_place = picked.word().into();
    }
    if place == AttachmentPlace::Subfolder {
        ui.add_space(4.0);
        let id = egui::Id::new("files_subfolder_draft");
        let mut draft: String = ui
            .data(|d| d.get_temp(id))
            .unwrap_or_else(|| f.attachment_subfolder.clone());
        let caption = chrome::field_label(ui, "Subfolder name");
        let field = ui
            .add(chrome::text_field(&mut draft, "attachments"))
            .labelled_by(caption.id);
        if field.lost_focus() {
            if let Ok(clean) = crate::settings::clean_folder(&draft) {
                if !clean.is_empty() {
                    f.attachment_subfolder = clean.clone();
                    draft = clean;
                }
            }
        }
        ui.data_mut(|d| d.insert_temp(id, draft));
    }
    chrome::note(
        ui,
        "Where dropped, pasted and attached files go: that folder, the note's own folder, or a subfolder beside the note.",
    );
    ui.add_space(12.0);
    section(ui, "File tree");
    let mut order = SortOrder::from_word(&f.sort);
    egui::ComboBox::from_id_salt("files_sort_setting")
        .selected_text(order.label())
        .width(220.0)
        .show_ui(ui, |ui| {
            for o in SortOrder::ALL {
                ui.selectable_value(&mut order, o, o.label());
            }
        });
    if order.word() != f.sort {
        f.sort = order.word().into();
    }
    ui.checkbox(&mut f.show_all_types, "Show all file types");
    chrome::note(ui, "Canvases, bases and attachments appear beside notes.");
    ui.add_space(12.0);
    section(ui, "Deleted files go to");
    let mut how = match f.deleted_files.as_str() {
        "system" => "system",
        "permanent" => "permanent",
        _ => "notebook",
    };
    if let Some(picked) = chrome::segmented(
        ui,
        &mut how,
        &[
            ("notebook", "Notebook trash"),
            ("system", "System trash"),
            ("permanent", "Delete for good"),
        ],
    ) {
        f.deleted_files = picked.into();
    }
    ui.checkbox(&mut f.confirm_delete, "Confirm before deleting");
    chrome::note(
        ui,
        "Deleting for good always asks first. The notebook trash keeps files in .note-lab/trash.",
    );
    ui.add_space(12.0);
    section(ui, "Excluded files");
    let id = egui::Id::new("files_excluded_draft");
    let saved = f.excluded.join("\n");
    let (base, mut draft): (String, String) = ui
        .data(|d| d.get_temp(id))
        .filter(|(b, _): &(String, String)| *b == saved)
        .unwrap_or_else(|| (saved.clone(), saved.clone()));
    let caption = chrome::field_label(ui, "Excluded files");
    let field = ui
        .add(
            egui::TextEdit::multiline(&mut draft)
                .hint_text("Archive\n*.pdf")
                .desired_rows(3)
                .desired_width(f32::INFINITY),
        )
        .labelled_by(caption.id);
    let value = draft.clone();
    field.widget_info(|| {
        let mut info =
            egui::WidgetInfo::labeled(egui::WidgetType::TextEdit, true, "Excluded files");
        info.current_text_value = Some(value.clone());
        info
    });
    let mut base = base;
    if field.lost_focus() {
        let clean = crate::files::clean_patterns(draft.lines());
        if clean != f.excluded {
            f.excluded = clean;
        }
        base = f.excluded.join("\n");
        draft = base.clone();
    }
    ui.data_mut(|d| d.insert_temp(id, (base, draft)));
    chrome::note(
        ui,
        "One per line: a folder or file path (Archive), or a pattern with * and ? (*.pdf, Projects/*/old*). Hidden from the file tree, search, the graph and link suggestions.",
    );
}
