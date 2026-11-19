//! Bookmarks in the app: headings (from "On this page" in Connections),
//! searches (from the search dialog), and (panes slice) notes, folders,
//! files, graph views with their filter and web pages, in groups nested one
//! level, each with a title of its own. Listed in the Bookmarks view, where
//! rows are dragged to reorder or into a group. Loaded on demand; each change
//! is one revision-checked write.
use super::*;
use crate::bookmarks::{Bookmark, Bookmarks, SavedBookmarks};

/// What the reader chose in the Bookmarks view.
pub(super) enum BookmarkAction {
    Heading {
        note_id: String,
        anchor: String,
    },
    Search(String),
    Remove(Bookmark),
    // Panes slice.
    Note(String),
    Folder(String),
    File(String),
    Graph {
        query: String,
        local: bool,
        note: Option<String>,
    },
    Url(String),
    /// Write these bookmarks (a move, a group, a title), then say `notice`.
    Save(Bookmarks, String),
}

#[derive(Clone)]
struct Loaded {
    root: std::path::PathBuf,
    saved: Result<SavedBookmarks, String>,
}

fn key() -> egui::Id {
    egui::Id::new("notebook_bookmarks")
}

/// Panes slice: a title or name being typed in the Bookmarks view.
#[derive(Clone, Default)]
struct Editing {
    /// Which item (`None`: a new group or web page).
    path: Option<Vec<usize>>,
    text: String,
    /// A web address is being added.
    url: bool,
    focus: bool,
}
fn editing_key() -> egui::Id {
    egui::Id::new("bookmark_editing")
}
/// Ask the Bookmarks view to start naming a new group.
pub(super) fn begin_new_group(ctx: &egui::Context) {
    ctx.data_mut(|d| {
        d.insert_temp(
            editing_key(),
            Some(Editing {
                focus: true,
                ..Default::default()
            }),
        )
    });
}

/// A dragged bookmark: its path.
#[derive(Clone)]
struct Dragged(Vec<usize>);

/// The default title and the detail line of a bookmark.
fn describe(s: &Snapshot, item: &Bookmark) -> (String, String) {
    let name = |path: &str| path.rsplit('/').next().unwrap_or(path).to_owned();
    match item {
        Bookmark::Heading { note_id, title, .. } => (
            title.clone(),
            s.note(note_id)
                .map(|n| format!("Heading in {}", n.title))
                .unwrap_or_else(|_| "Heading in a note that is no longer here".into()),
        ),
        Bookmark::Search { query } => (query.clone(), "Search".to_owned()),
        Bookmark::Note { note_id } => match s.note(note_id) {
            Ok(n) => (n.title.clone(), n.path.clone()),
            Err(_) => ("Missing note".into(), "This note is no longer here".into()),
        },
        Bookmark::Folder { path } => (name(path), format!("Folder · {path}")),
        Bookmark::File { path } => (
            name(path),
            format!(
                "{} · {path}",
                if path.ends_with(".canvas") {
                    "Canvas"
                } else if path.ends_with(".base") {
                    "Base"
                } else {
                    "File"
                }
            ),
        ),
        Bookmark::Graph {
            query,
            local,
            note_id,
        } => {
            let title = match (local, note_id.as_deref().and_then(|id| s.note(id).ok())) {
                (true, Some(n)) => format!("Local graph of {}", n.title),
                (true, None) => "Local graph".into(),
                _ => "Graph".into(),
            };
            let detail = if query.is_empty() {
                "Graph view".into()
            } else {
                format!("Graph · {query}")
            };
            (title, detail)
        }
        Bookmark::Url { url } => (
            url.trim_start_matches("https://")
                .trim_start_matches("http://")
                .trim_end_matches('/')
                .to_owned(),
            "Web page".into(),
        ),
        Bookmark::Group { title, items } => (title.clone(), plural_items(items.len())),
    }
}

/// One row: a title and a muted detail line, clicked to open and dragged
/// to move (like `chrome::list_row`, which only clicks).
fn bookmark_row(ui: &mut egui::Ui, title: &str, detail: &str) -> egui::Response {
    let width = ui.available_width();
    let line = |text: &str, size: f32| {
        let mut job = egui::text::LayoutJob::simple_singleline(
            text.to_owned(),
            egui::FontId::proportional(size),
            Color32::PLACEHOLDER,
        );
        job.wrap.max_width = (width - 24.0).max(10.0);
        job.wrap.max_rows = 1;
        job.wrap.break_anywhere = true;
        ui.fonts(|f| f.layout_job(job))
    };
    let title_galley = line(title, 14.5);
    let detail_galley = (!detail.is_empty()).then(|| line(detail, 12.0));
    let height =
        14.0 + title_galley.size().y + detail_galley.as_ref().map_or(0.0, |g| g.size().y + 2.0);
    let (rect, response) =
        ui.allocate_exact_size(Vec2::new(width, height), egui::Sense::click_and_drag());
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::WidgetType::Button, ui.is_enabled(), false, title)
    });
    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        if response.hovered() || response.dragged() {
            painter.rect_filled(rect, 6, theme::hover());
        }
        if response.has_focus() {
            painter.rect_stroke(
                rect,
                6,
                egui::Stroke::new(1.5, theme::focus()),
                egui::StrokeKind::Inside,
            );
        }
        let mut y = rect.top() + 7.0;
        let h = title_galley.size().y;
        painter.galley(egui::pos2(rect.left() + 12.0, y), title_galley, ink());
        y += h + 2.0;
        if let Some(g) = detail_galley {
            painter.galley(egui::pos2(rect.left() + 12.0, y), g, muted());
        }
    }
    response
}

fn plural_items(n: usize) -> String {
    format!("Group · {n} {}", if n == 1 { "item" } else { "items" })
}

/// The Bookmarks view in the sidebar.
pub(super) fn bookmark_pane(
    ui: &mut egui::Ui,
    s: &Snapshot,
    saved: Result<&Bookmarks, &str>,
) -> Option<BookmarkAction> {
    let bookmarks = match saved {
        Ok(b) => b,
        Err(e) => {
            ui.add_space(8.0);
            ui.label(
                RichText::new(format!("Bookmarks could not be read: {e}"))
                    .size(13.0)
                    .color(red()),
            );
            return None;
        }
    };
    let ctx = ui.ctx().clone();
    let mut action = None;
    // Panes slice: a new group, or a web page to keep.
    let mut editing: Option<Editing> = ctx.data(|d| d.get_temp(editing_key())).flatten();
    ui.horizontal(|ui| {
        if ui
            .add(
                chrome::Action::new("New group")
                    .role(chrome::Role::Quiet)
                    .small()
                    .tooltip("A group to drag bookmarks into"),
            )
            .clicked()
        {
            editing = Some(Editing {
                focus: true,
                ..Default::default()
            });
        }
        if ui
            .add(
                chrome::Action::new("Add web page")
                    .role(chrome::Role::Quiet)
                    .small()
                    .tooltip("Keep a web address here"),
            )
            .clicked()
        {
            editing = Some(Editing {
                url: true,
                focus: true,
                ..Default::default()
            });
        }
    });
    if let Some(e) = editing.as_mut().filter(|e| e.path.is_none()) {
        let hint = if e.url { "https://…" } else { "Group name" };
        let field = ui.add(chrome::text_field(&mut e.text, hint).id_salt("bookmark_new"));
        let name = if e.url {
            "Web address to bookmark"
        } else {
            "New group name"
        };
        field.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::TextEdit, true, name));
        if std::mem::take(&mut e.focus) {
            field.request_focus();
        }
        if field.lost_focus() {
            let text = e.text.trim().to_owned();
            if ui.input(|i| i.key_pressed(egui::Key::Enter)) && !text.is_empty() {
                let mut next = bookmarks.clone();
                if e.url {
                    let url = if text.contains("://") {
                        text.clone()
                    } else {
                        format!("https://{text}")
                    };
                    next.toggle(Bookmark::Url { url });
                    action = Some(BookmarkAction::Save(
                        next,
                        "Bookmarked the web page.".into(),
                    ));
                } else if next.add_group(&text, None).is_some() {
                    action = Some(BookmarkAction::Save(
                        next,
                        format!("Made the group {text}."),
                    ));
                }
            }
            editing = None;
        }
    }
    if bookmarks.items.is_empty() {
        ui.add_space(8.0);
        chrome::note(
            ui,
            "No bookmarks yet. Right-click a heading under On this page, or use Bookmark search in the search dialog.",
        );
        ctx.data_mut(|d| d.insert_temp(editing_key(), editing));
        return action;
    }
    // Rows top to bottom: (path, depth), folded groups hiding their items.
    let folded: std::collections::HashSet<String> = ctx
        .data(|d| d.get_temp(egui::Id::new("bookmark_folded")))
        .unwrap_or_default();
    fn walk(
        items: &[Bookmark],
        path: &mut Vec<usize>,
        rows: &mut Vec<(Vec<usize>, usize)>,
        folded: &std::collections::HashSet<String>,
    ) {
        for (i, item) in items.iter().enumerate() {
            path.push(i);
            rows.push((path.clone(), path.len() - 1));
            if let Bookmark::Group { title, items } = item {
                if !folded.contains(title) {
                    walk(items, path, rows, folded);
                }
            }
            path.pop();
        }
    }
    let mut rows: Vec<(Vec<usize>, usize)> = Vec::new();
    walk(&bookmarks.items, &mut Vec::new(), &mut rows, &folded);
    let groups: Vec<(Vec<usize>, String)> = rows
        .iter()
        .filter_map(|(p, _)| match bookmarks.get(p) {
            Some(Bookmark::Group { title, .. }) => Some((p.clone(), title.clone())),
            _ => None,
        })
        .collect();
    let preview_settings: crate::panes::PaneSettings = ctx
        .data(|d| d.get_temp(egui::Id::new("nav_preview_settings")))
        .unwrap_or_default();
    let mut fold = None;
    let mut drop_at: Option<(Vec<usize>, Vec<usize>)> = None;
    egui::ScrollArea::vertical()
        .id_salt("bookmark_list")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            for (path, depth) in &rows {
                let Some(item) = bookmarks.get(path) else {
                    continue;
                };
                let (default_title, detail) = describe(s, item);
                let title = bookmarks
                    .title_of(item)
                    .map(str::to_owned)
                    .unwrap_or(default_title);
                let renaming = editing
                    .as_ref()
                    .is_some_and(|e| e.path.as_ref() == Some(path));
                let row = ui
                    .push_id(("bookmark", path), |ui| {
                        ui.horizontal(|ui| {
                            ui.add_space(*depth as f32 * 14.0);
                            ui.vertical(|ui| {
                                if renaming {
                                    let e = editing.as_mut().unwrap();
                                    let field = ui.add(
                                        chrome::text_field(&mut e.text, "Title")
                                            .id_salt(("bookmark_title", path)),
                                    );
                                    field.widget_info(|| {
                                        egui::WidgetInfo::labeled(
                                            egui::WidgetType::TextEdit,
                                            true,
                                            "Bookmark title",
                                        )
                                    });
                                    if std::mem::take(&mut e.focus) {
                                        field.request_focus();
                                    }
                                    if field.lost_focus() {
                                        if ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                                            let mut next = bookmarks.clone();
                                            let changed = if item.is_group() {
                                                next.rename_group(path, &e.text)
                                            } else {
                                                next.set_title(item, &e.text)
                                            };
                                            if changed {
                                                action = Some(BookmarkAction::Save(
                                                    next,
                                                    "Renamed the bookmark.".into(),
                                                ));
                                            }
                                        }
                                        editing = None;
                                    }
                                    return None;
                                }
                                Some(if let Bookmark::Group { items, .. } = item {
                                    let open = !folded.contains(&title);
                                    let row = bookmark_row(
                                        ui,
                                        &format!("{} {title}", if open { "▾" } else { "▸" }),
                                        &plural_items(items.len()),
                                    );
                                    if row.clicked() {
                                        fold = Some(title.clone());
                                    }
                                    row
                                } else {
                                    bookmark_row(ui, &title, &detail)
                                })
                            })
                            .inner
                        })
                        .inner
                    })
                    .inner;
                let Some(row) = row else {
                    continue;
                };
                // Previews of notes and headings.
                match item {
                    Bookmark::Note { note_id } | Bookmark::Heading { note_id, .. } => {
                        super::nav::hover::source(&row, note_id, "bookmarks", &preview_settings);
                    }
                    _ => {}
                }
                // Drag to reorder, or onto a group to put it inside.
                if row.drag_started() {
                    egui::DragAndDrop::set_payload(&ctx, Dragged(path.clone()));
                }
                let dropped = row.dnd_release_payload::<Dragged>();
                if let Some(d) = dropped {
                    let to = match item {
                        Bookmark::Group { items, .. } => {
                            let mut to = path.clone();
                            to.push(items.len());
                            to
                        }
                        _ => path.clone(),
                    };
                    drop_at = Some((d.0.clone(), to));
                }
                if row.dnd_hover_payload::<Dragged>().is_some() && !row.dragged() {
                    ui.painter().rect_stroke(
                        row.rect,
                        5.0,
                        egui::Stroke::new(1.5, blue()),
                        egui::StrokeKind::Inside,
                    );
                }
                row.context_menu(|ui| {
                    let rename = if item.is_group() {
                        "Rename group…"
                    } else {
                        "Rename…"
                    };
                    if ui.button(rename).clicked() {
                        editing = Some(Editing {
                            path: Some(path.clone()),
                            text: title.clone(),
                            url: false,
                            focus: true,
                        });
                        ui.close_menu();
                    }
                    ui.menu_button("Move to", |ui| {
                        if path.len() > 1 && ui.button("Top level").clicked() {
                            let mut next = bookmarks.clone();
                            if next.move_item(path, &[next.items.len()]) {
                                action =
                                    Some(BookmarkAction::Save(next, "Moved the bookmark.".into()));
                            }
                            ui.close_menu();
                        }
                        for (g, name) in &groups {
                            if path.starts_with(g) {
                                continue;
                            }
                            if ui.button(name).clicked() {
                                let mut next = bookmarks.clone();
                                let mut to = g.clone();
                                if let Some(Bookmark::Group { items, .. }) = next.get(g) {
                                    to.push(items.len());
                                }
                                action = Some(if next.move_item(path, &to) {
                                    BookmarkAction::Save(
                                        next,
                                        format!("Moved the bookmark to {name}."),
                                    )
                                } else {
                                    BookmarkAction::Save(
                                        bookmarks.clone(),
                                        "Groups hold groups one level deep only.".into(),
                                    )
                                });
                                ui.close_menu();
                            }
                        }
                    });
                    if item.is_group() && path.len() == 1 && ui.button("New group inside").clicked()
                    {
                        let mut next = bookmarks.clone();
                        if next.add_group("New group", Some(path[0])).is_some() {
                            action =
                                Some(BookmarkAction::Save(next, "Made a group inside.".into()));
                        }
                        ui.close_menu();
                    }
                    ui.separator();
                    if item.is_group() {
                        if ui.button("Remove group").clicked() {
                            let mut next = bookmarks.clone();
                            next.remove(path);
                            action = Some(BookmarkAction::Save(next, "Removed the group.".into()));
                            ui.close_menu();
                        }
                    } else if ui.button("Remove bookmark").clicked() {
                        action = Some(BookmarkAction::Remove(item.clone()));
                        ui.close_menu();
                    }
                });
                if row.clicked() && !item.is_group() {
                    action = Some(match item {
                        Bookmark::Heading {
                            note_id, anchor, ..
                        } => BookmarkAction::Heading {
                            note_id: note_id.clone(),
                            anchor: anchor.clone(),
                        },
                        Bookmark::Search { query } => BookmarkAction::Search(query.clone()),
                        Bookmark::Note { note_id } => BookmarkAction::Note(note_id.clone()),
                        Bookmark::Folder { path } => BookmarkAction::Folder(path.clone()),
                        Bookmark::File { path } => BookmarkAction::File(path.clone()),
                        Bookmark::Graph {
                            query,
                            local,
                            note_id,
                        } => BookmarkAction::Graph {
                            query: query.clone(),
                            local: *local,
                            note: note_id.clone(),
                        },
                        Bookmark::Url { url } => BookmarkAction::Url(url.clone()),
                        Bookmark::Group { .. } => return,
                    });
                }
            }
        });
    if let Some(title) = fold {
        let mut folded = folded;
        if !folded.remove(&title) {
            folded.insert(title);
        }
        ctx.data_mut(|d| d.insert_temp(egui::Id::new("bookmark_folded"), folded));
    }
    if let Some((from, to)) = drop_at {
        let mut next = bookmarks.clone();
        if next.move_item(&from, &to) {
            action = Some(BookmarkAction::Save(next, "Moved the bookmark.".into()));
        }
    }
    ctx.data_mut(|d| d.insert_temp(editing_key(), editing));
    action
}

impl NoteLabApp {
    /// This notebook's bookmarks, read once and then kept up to date by
    /// this window's own writes.
    pub(super) fn bookmarks_state(
        &mut self,
        ctx: &egui::Context,
    ) -> Option<Result<SavedBookmarks, String>> {
        let v = self.vault.as_ref()?;
        let root = v.root().to_path_buf();
        let cached: Option<Loaded> = ctx.data(|d| d.get_temp(key()));
        if let Some(l) = cached.filter(|l| l.root == root) {
            return Some(l.saved);
        }
        let saved = v.bookmarks().map_err(|e| e.to_string());
        ctx.data_mut(|d| {
            d.insert_temp(
                key(),
                Loaded {
                    root,
                    saved: saved.clone(),
                },
            )
        });
        Some(saved)
    }

    /// Panes slice: the Bookmarks view in a tab or the right sidebar.
    pub(super) fn bookmarks_view(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let Some(saved) = self.bookmarks_state(&ctx) else {
            return;
        };
        let Some(s) = self.snapshot.clone() else {
            return;
        };
        let action = bookmark_pane(
            ui,
            &s,
            saved.as_ref().map(|b| &b.settings).map_err(String::as_str),
        );
        if let Some(action) = action {
            self.run_bookmark(&ctx, action);
        }
    }

    /// Add `item` to the bookmarks, or remove it when it is already kept.
    pub(super) fn toggle_bookmark(&mut self, ctx: &egui::Context, item: Bookmark) {
        if self.busy.is_some() {
            self.notice = Some("Wait for the current operation to finish.".into());
            return;
        }
        let saved = match self.bookmarks_state(ctx) {
            Some(Ok(saved)) => saved,
            Some(Err(e)) => {
                self.notice = Some(format!("Bookmarks could not be read: {e}"));
                return;
            }
            None => return,
        };
        let Some(v) = self.vault.clone() else {
            return;
        };
        let mut next = saved.settings.clone();
        let added = next.toggle(item);
        let expected = saved.revision.clone();
        self.job(ctx, "Saving bookmarks", move || {
            AppEvent::FileOp(super::file_ops::Outcome::Bookmarks {
                result: v.save_bookmarks(expected.as_deref(), &next),
                added,
            })
        });
    }

    /// Panes slice: write `next` (a move, group or title), then say `notice`.
    fn save_bookmarks_as(&mut self, ctx: &egui::Context, next: Bookmarks, notice: String) {
        if self.busy.is_some() {
            self.notice = Some("Wait for the current operation to finish.".into());
            return;
        }
        let saved = match self.bookmarks_state(ctx) {
            Some(Ok(saved)) => saved,
            Some(Err(e)) => {
                self.notice = Some(format!("Bookmarks could not be read: {e}"));
                return;
            }
            None => return,
        };
        if saved.settings == next {
            self.notice = Some(notice);
            return;
        }
        let Some(v) = self.vault.clone() else {
            return;
        };
        let expected = saved.revision.clone();
        self.job(ctx, "Saving bookmarks", move || {
            AppEvent::Panes(super::nav::Done::Bookmarks {
                result: v.save_bookmarks(expected.as_deref(), &next),
                notice,
            })
        });
    }

    pub(super) fn bookmarks_saved(
        &mut self,
        ctx: &egui::Context,
        result: crate::Result<SavedBookmarks>,
        added: bool,
    ) {
        match result {
            Ok(saved) => {
                if let Some(v) = &self.vault {
                    let root = v.root().to_path_buf();
                    ctx.data_mut(|d| {
                        d.insert_temp(
                            key(),
                            Loaded {
                                root,
                                saved: Ok(saved),
                            },
                        )
                    });
                }
                self.notice = Some(
                    if added {
                        "Bookmarked."
                    } else {
                        "Bookmark removed."
                    }
                    .into(),
                );
            }
            Err(e) => {
                // Read again next time, in case another window changed them.
                ctx.data_mut(|d| d.remove::<Loaded>(key()));
                self.notice = Some(format!("Bookmarks were not changed: {e}"));
            }
        }
    }

    pub(super) fn run_bookmark(&mut self, ctx: &egui::Context, action: BookmarkAction) {
        match action {
            BookmarkAction::Heading { note_id, anchor } => {
                if self
                    .snapshot
                    .as_ref()
                    .is_some_and(|s| s.note(&note_id).is_ok())
                {
                    self.select_reference(&note_id, Some(&anchor), false);
                    self.mode = Mode::Read;
                } else {
                    self.notice =
                        Some("That bookmark's note is no longer in this notebook.".into());
                }
            }
            BookmarkAction::Search(query) => {
                self.query = query;
                // Recompute the results for the restored query.
                self.search_revision.clear();
                self.show_search();
            }
            BookmarkAction::Remove(item) => self.toggle_bookmark(ctx, item),
            // Panes slice.
            BookmarkAction::Note(id) => {
                if self.snapshot.as_ref().is_some_and(|s| s.note(&id).is_ok()) {
                    if ctx.input(|i| i.modifiers.command) {
                        self.open_note_in_new_tab(ctx, &id);
                    } else {
                        self.select(&id);
                    }
                } else {
                    self.notice =
                        Some("That bookmark's note is no longer in this notebook.".into());
                }
            }
            BookmarkAction::Folder(path) => {
                let mut folders = super::files_view::ancestors(&format!("{path}/x"));
                folders.push(path.clone());
                self.open_folders(ctx, folders);
                self.nav
                    .sidebars
                    .select(ctx, super::nav::Side::Left, super::nav::SideView::Files);
                palette::set_view_flag(ctx, palette::VIEW_HIDE_LEFT, false);
                self.notice = Some(format!("{path} is open in the sidebar."));
            }
            BookmarkAction::File(path) => self.open_file_path(ctx, &path),
            BookmarkAction::Graph { query, local, note } => {
                if let Some(id) = note.filter(|id| self.can_visit(id)) {
                    self.select(&id);
                }
                self.graph_canvas.show_bookmark(&query, local);
                self.mode = Mode::Map;
            }
            BookmarkAction::Url(url) => ctx.open_url(egui::OpenUrl::new_tab(url)),
            BookmarkAction::Save(next, notice) => self.save_bookmarks_as(ctx, next, notice),
        }
    }
}
