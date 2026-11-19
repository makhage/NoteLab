//! Files slice: the notebook trash (`.note-lab/trash`), from "Show notebook
//! trash" in the palette. Each item can be restored to the path it had (or
//! a free name beside it when that is taken); "Empty trash" deletes them
//! all for good after a confirmation. The list is read off the UI thread
//! and bounded.
use super::*;
use crate::storage::TrashItem;

const ROW: f32 = 40.0;

type Slot = Arc<Mutex<Option<crate::Result<(Vec<TrashItem>, bool)>>>>;

#[derive(Clone, Default)]
struct View {
    open: bool,
    items: Option<Result<Arc<Vec<TrashItem>>, String>>,
    more: bool,
    confirm_empty: bool,
    loading: Option<Slot>,
}
fn view_id() -> egui::Id {
    egui::Id::new("files_trash_view")
}
fn load_view(ctx: &egui::Context) -> View {
    ctx.data(|d| d.get_temp::<View>(view_id()))
        .unwrap_or_default()
}
fn store_view(ctx: &egui::Context, view: View) {
    ctx.data_mut(|d| d.insert_temp(view_id(), view));
}

/// Read the trash again (off the UI thread).
fn reload(ctx: &egui::Context, vault: &Vault, view: &mut View) {
    let slot: Slot = Arc::new(Mutex::new(None));
    view.loading = Some(slot.clone());
    let (vault, ctx) = (vault.clone(), ctx.clone());
    std::thread::spawn(move || {
        let listed = vault.trash_listing();
        *slot.lock().unwrap_or_else(|e| e.into_inner()) = Some(listed);
        ctx.request_repaint();
    });
}

fn age(seconds: i64) -> String {
    if seconds <= 0 {
        return String::new();
    }
    let (date, (h, m)) = crate::dates::at(seconds);
    format!("Deleted {date} {h:02}:{m:02}")
}

impl NoteLabApp {
    /// Open the Trash view.
    pub(in super::super) fn show_trash(&mut self, ctx: &egui::Context) {
        let Some(vault) = self.vault.clone() else {
            return;
        };
        let mut view = View {
            open: true,
            ..Default::default()
        };
        reload(ctx, &vault, &mut view);
        store_view(ctx, view);
    }

    pub(super) fn trash_view(&mut self, ctx: &egui::Context) {
        let mut view = load_view(ctx);
        if !view.open {
            return;
        }
        let Some(vault) = self.vault.clone() else {
            ctx.data_mut(|d| d.remove::<View>(view_id()));
            return;
        };
        let finished = view
            .loading
            .as_ref()
            .and_then(|slot| slot.lock().unwrap_or_else(|e| e.into_inner()).take());
        if let Some(result) = finished {
            match result {
                Ok((items, more)) => {
                    view.items = Some(Ok(Arc::new(items)));
                    view.more = more;
                }
                Err(e) => view.items = Some(Err(e.to_string())),
            }
            view.loading = None;
        }
        let mut open = true;
        let mut done = false;
        let mut restore = None;
        let mut empty = false;
        let ready = self.busy.is_none();
        let max_height = (ctx.screen_rect().height() - 300.0).max(ROW * 2.0);
        chrome::dialog(
            ctx,
            "files_trash_window",
            "Notebook trash",
            560.0,
            chrome::Place::Centre,
            Some(&mut open),
            |ui| {
                match &view.items {
                    None => {
                        chrome::note(ui, "Reading the trash…");
                    }
                    Some(Err(e)) => {
                        ui.label(RichText::new(e).size(13.0).color(red()));
                    }
                    Some(Ok(items)) if items.is_empty() => {
                        chrome::note(ui, "The notebook trash is empty.");
                    }
                    Some(Ok(items)) => {
                        chrome::note(
                            ui,
                            &format!(
                                "{}{} in .note-lab/trash. Restore puts each back where it was, or beside it when that name is taken.",
                                items.len(),
                                if view.more { " or more items" } else if items.len() == 1 { " item" } else { " items" }
                            ),
                        );
                        ui.add_space(8.0);
                        egui::ScrollArea::vertical()
                            .max_height(max_height)
                            .auto_shrink([false, true])
                            .show_rows(ui, ROW, items.len(), |ui, range| {
                                for i in range {
                                    let item = &items[i];
                                    ui.push_id(&item.key, |ui| {
                                        ui.allocate_ui_with_layout(
                                            Vec2::new(ui.available_width(), ROW),
                                            egui::Layout::right_to_left(egui::Align::Center),
                                            |ui| {
                                                ui.set_height(ROW);
                                                let button = ui.add_enabled(
                                                    ready,
                                                    chrome::Action::new("Restore").small(),
                                                );
                                                button.widget_info(|| {
                                                    egui::WidgetInfo::labeled(
                                                        egui::WidgetType::Button,
                                                        ready,
                                                        format!("Restore {}", item.path),
                                                    )
                                                });
                                                if button.clicked() {
                                                    restore = Some(item.key.clone());
                                                }
                                                ui.with_layout(
                                                    egui::Layout::top_down(egui::Align::Min),
                                                    |ui| {
                                                        ui.spacing_mut().item_spacing.y = 1.0;
                                                        let name = if item.folder {
                                                            format!("{}/", item.path)
                                                        } else {
                                                            item.path.clone()
                                                        };
                                                        ui.add(
                                                            egui::Label::new(
                                                                RichText::new(name)
                                                                    .size(14.0)
                                                                    .color(ink()),
                                                            )
                                                            .truncate(),
                                                        );
                                                        ui.label(
                                                            RichText::new(age(item.deleted))
                                                                .size(12.0)
                                                                .color(muted()),
                                                        );
                                                    },
                                                );
                                            },
                                        );
                                    });
                                }
                            });
                    }
                }
                if view.confirm_empty {
                    ui.add_space(8.0);
                    ui.label(
                        RichText::new("Delete everything in the notebook trash for good? This cannot be undone.")
                            .size(13.0)
                            .color(red()),
                    );
                }
                let has_items = matches!(&view.items, Some(Ok(items)) if !items.is_empty());
                chrome::footer(ui, |ui| {
                    done = ui
                        .add(chrome::Action::new("Done").role(chrome::Role::Primary))
                        .clicked();
                    if view.confirm_empty {
                        if ui
                            .add_enabled(ready, chrome::Action::new("Empty trash"))
                            .clicked()
                        {
                            empty = true;
                        }
                        if ui.add(chrome::Action::new("Keep")).clicked() {
                            view.confirm_empty = false;
                        }
                    } else if ui
                        .add_enabled(ready && has_items, chrome::Action::new("Empty trash…"))
                        .clicked()
                    {
                        view.confirm_empty = true;
                    }
                });
            },
        );
        let escape = ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
        if !open || done || escape {
            ctx.data_mut(|d| d.remove::<View>(view_id()));
            return;
        }
        if let Some(key) = restore {
            self.job(ctx, "Restoring", move || {
                AppEvent::FileOp(super::super::file_ops::Outcome::Files(Done::Restored(
                    vault.restore_trash(&key),
                )))
            });
        } else if empty {
            view.confirm_empty = false;
            self.job(ctx, "Emptying the trash", move || {
                AppEvent::FileOp(super::super::file_ops::Outcome::Files(Done::Emptied(
                    vault.empty_trash(),
                )))
            });
        }
        store_view(ctx, view);
    }

    pub(super) fn restored(
        &mut self,
        ctx: &egui::Context,
        result: crate::Result<(String, Snapshot)>,
    ) {
        match result {
            Ok((path, snapshot)) => {
                self.apply_snapshot(snapshot);
                self.reader_cache = None;
                // Show where it went.
                self.open_folders(ctx, super::ancestors(&path));
                self.notice = Some(format!("Restored {path}."));
            }
            Err(e) => self.notice = Some(format!("Could not restore it: {e}")),
        }
        self.refresh_trash(ctx);
    }

    pub(super) fn emptied(&mut self, ctx: &egui::Context, result: crate::Result<usize>) {
        self.notice = Some(match result {
            Ok(n) => format!(
                "Emptied the notebook trash ({n} item{}).",
                if n == 1 { "" } else { "s" }
            ),
            Err(e) => format!("Could not empty the trash: {e}"),
        });
        self.refresh_trash(ctx);
    }

    fn refresh_trash(&mut self, ctx: &egui::Context) {
        let mut view = load_view(ctx);
        if let (true, Some(vault)) = (view.open, self.vault.clone()) {
            reload(ctx, &vault, &mut view);
            store_view(ctx, view);
        }
    }
}
