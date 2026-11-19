//! Workspaces in the app: "Save layout as workspace…" keeps the open tabs,
//! the split, the view, the sidebar and the view controls under a name;
//! "Open workspace: …" restores them. Notes that have left the notebook are
//! skipped when a workspace opens.
use super::*;
use crate::workspaces::{SavedWorkspaces, Workspace, Workspaces};

#[derive(Clone)]
struct Loaded {
    root: std::path::PathBuf,
    saved: Result<SavedWorkspaces, String>,
}

fn key() -> egui::Id {
    egui::Id::new("notebook_workspaces")
}

fn view_name(mode: Mode) -> &'static str {
    match mode {
        Mode::Write => "write",
        Mode::Read => "read",
        Mode::Map => "graph",
    }
}

impl NoteLabApp {
    /// This notebook's workspaces, read once per notebook.
    pub(super) fn workspaces_state(
        &mut self,
        ctx: &egui::Context,
    ) -> Option<Result<SavedWorkspaces, String>> {
        let v = self.vault.as_ref()?;
        let root = v.root().to_path_buf();
        let cached: Option<Loaded> = ctx.data(|d| d.get_temp(key()));
        if let Some(l) = cached.filter(|l| l.root == root) {
            return Some(l.saved);
        }
        let saved = v.workspaces().map_err(|e| e.to_string());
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

    /// Names of the saved workspaces, for the palette.
    pub(super) fn workspace_names(&mut self, ctx: &egui::Context) -> Vec<String> {
        match self.workspaces_state(ctx) {
            Some(Ok(saved)) => saved
                .settings
                .items
                .iter()
                .map(|w| w.name.clone())
                .collect(),
            _ => Vec::new(),
        }
    }

    /// The window's layout now, as a workspace called `name`.
    pub(super) fn capture_workspace(&self, ctx: &egui::Context, name: &str) -> Workspace {
        let tabs = super::tabs::load(ctx);
        let (ids, active) = if tabs.ids.is_empty() {
            (self.current.clone().into_iter().collect(), 0)
        } else {
            (tabs.ids.clone(), tabs.active)
        };
        Workspace {
            name: name.trim().to_owned(),
            tabs: ids,
            active,
            split: super::split::note_id(ctx),
            view: view_name(self.mode).to_owned(),
            sidebar: super::tags_view::view(ctx),
            wide_text: palette::view_flag(ctx, palette::VIEW_WIDE_TEXT),
            hide_left: palette::view_flag(ctx, palette::VIEW_HIDE_LEFT),
            hide_right: palette::view_flag(ctx, palette::VIEW_HIDE_RIGHT),
            table: {
                let t = super::table::view(ctx);
                t.open.then(|| crate::workspaces::TableLayout {
                    columns: t.columns.clone(),
                    sort: t.sort.as_ref().map(|(c, _)| c.clone()),
                    descending: t.sort.as_ref().is_some_and(|(_, d)| *d),
                    filter: t.filter.clone(),
                    tag: t.tag.clone(),
                    // Depth slice: the base shown, or the plain table's view.
                    base: t.base.as_ref().map(|b| b.path.clone()),
                    view: super::bases_view::view_text(&t),
                })
            },
        }
    }

    /// Keep (or, with `remove`, delete) a workspace: one guarded write.
    pub(super) fn change_workspaces(
        &mut self,
        ctx: &egui::Context,
        change: impl FnOnce(&mut Workspaces) -> String,
    ) -> Result<(), String> {
        if self.busy.is_some() {
            return Err("Wait for the current operation to finish.".into());
        }
        let saved = match self.workspaces_state(ctx) {
            Some(Ok(saved)) => saved,
            Some(Err(e)) => return Err(format!("Workspaces could not be read: {e}")),
            None => return Err("Open a notebook first.".into()),
        };
        let Some(v) = self.vault.clone() else {
            return Err("Open a notebook first.".into());
        };
        let mut next = saved.settings.clone();
        let message = change(&mut next);
        next.validate().map_err(|e| e.to_string())?;
        let expected = saved.revision.clone();
        self.job(ctx, "Saving workspaces", move || {
            AppEvent::FileOp(super::file_ops::Outcome::Workspaces {
                result: v.save_workspaces(expected.as_deref(), &next),
                message,
            })
        });
        Ok(())
    }

    pub(super) fn workspaces_saved(
        &mut self,
        ctx: &egui::Context,
        result: crate::Result<SavedWorkspaces>,
        message: String,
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
                self.notice = Some(message);
            }
            Err(e) => {
                ctx.data_mut(|d| d.remove::<Loaded>(key()));
                self.notice = Some(format!("Workspaces were not changed: {e}"));
            }
        }
    }

    /// Restore the workspace called `name`.
    pub(super) fn open_workspace(&mut self, ctx: &egui::Context, name: &str) {
        let Some(Ok(saved)) = self.workspaces_state(ctx) else {
            return;
        };
        let Some(w) = saved
            .settings
            .items
            .iter()
            .find(|w| w.name.eq_ignore_ascii_case(name))
            .cloned()
        else {
            return;
        };
        let Some(s) = self.snapshot.clone() else {
            return;
        };
        let exists = |id: &String| s.note(id).is_ok();
        let active_id = w.tabs.get(w.active).cloned();
        let tabs: Vec<String> = w.tabs.iter().filter(|id| exists(id)).cloned().collect();
        let active = active_id
            .and_then(|id| tabs.iter().position(|t| *t == id))
            .unwrap_or(0);
        let missing = w.tabs.len() - tabs.len();
        super::tabs::set(ctx, tabs.clone(), active);
        match w.split.filter(exists) {
            Some(id) => super::split::open(ctx, &id),
            None => super::split::close(ctx),
        }
        super::tags_view::show_view(ctx, w.sidebar);
        palette::set_view_flag(ctx, palette::VIEW_WIDE_TEXT, w.wide_text);
        palette::set_view_flag(ctx, palette::VIEW_HIDE_LEFT, w.hide_left);
        palette::set_view_flag(ctx, palette::VIEW_HIDE_RIGHT, w.hide_right);
        if let Some(id) = tabs.get(active) {
            self.select(id);
        }
        super::table::store(
            ctx,
            match &w.table {
                Some(t) => super::bases_view::restore_view(
                    super::table::TableView {
                        open: true,
                        columns: t.columns.clone(),
                        sort: t.sort.clone().map(|c| (c, t.descending)),
                        filter: t.filter.clone(),
                        tag: t.tag.clone(),
                        ..Default::default()
                    },
                    t.view.as_deref(),
                ),
                None => Default::default(),
            },
        );
        // Depth slice: a workspace that showed a base opens it again.
        if let Some(t) = w.table.as_ref().filter(|t| t.base.is_some()) {
            let path = t.base.clone().unwrap_or_default();
            self.open_base(ctx, &path);
            let mut v = super::table::view(ctx);
            if v.base.is_some() {
                v.filter = t.filter.clone();
                v.tag = t.tag.clone();
                super::table::store(ctx, v);
            }
        }
        self.mode = match w.view.as_str() {
            "read" => Mode::Read,
            "graph" => Mode::Map,
            _ => Mode::Write,
        };
        self.notice = Some(if missing > 0 {
            format!(
                "Opened the workspace {}. {missing} of its notes are no longer in this notebook.",
                w.name
            )
        } else {
            format!("Opened the workspace {}.", w.name)
        });
    }
}
