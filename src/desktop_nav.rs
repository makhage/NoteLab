//! Panes slice: navigation panes as views a tab or a sidebar holds (search,
//! backlinks, outgoing links, the outline, tags, all properties and
//! bookmarks), page previews from each of them, sidebars whose views move
//! between the left and right, the switcher's additions, and the graph's
//! extras (tag nodes, link directions, timelapse, screenshot, bookmark).
//!
//! Shared files call in here through small hooks marked "Panes slice".
//! Panes ask for what they want while drawing (`Ask`); the app does it at
//! the end of the frame, so a frame draws one consistent state. Writes go
//! through the guarded paths: `apply_edit` for the open note, the vault's
//! revision-checked saves for other notes and for notebook files.
use super::palette::{Command, Entry};
use super::*;
use crate::panes::PaneKind;
use crate::workbench::View;
use std::ops::Range;

#[path = "desktop_nav_hover.rs"]
pub(super) mod hover;
#[path = "desktop_nav_links.rs"]
pub(super) mod links;
#[path = "desktop_nav_outline.rs"]
pub(super) mod outline;
#[path = "desktop_nav_props.rs"]
pub(super) mod props;
#[path = "desktop_nav_search.rs"]
pub(super) mod search;
#[path = "desktop_nav_sidebars.rs"]
pub(super) mod sidebars;

pub(super) use sidebars::{Side, SideView};

/// Where a pane is drawn: in a tab, or in a sidebar.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum Host {
    Tab(u64),
    Side(Side),
}

/// Palette commands of this slice.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum PaneCommand {
    OpenSearch,
    Show(SideView),
    InTab(PaneKind),
    OutlineTab,
    BacklinksInDocument,
    GraphScreenshot,
    GraphAnimate,
    BookmarkGraph,
    BookmarkNote,
    NewBookmarkGroup,
}

/// What a pane asked for while drawing; done at the end of the frame.
#[derive(Clone, Debug)]
pub(super) enum Ask {
    Open {
        id: String,
        new_tab: bool,
    },
    /// Show a match: the note in Write view with `range` (bytes) selected.
    Jump {
        id: String,
        range: Range<usize>,
        new_tab: bool,
    },
    /// Open the search pane with this query.
    Search(String),
    LinkIncoming {
        source: String,
        target: String,
        range: Range<usize>,
    },
    LinkOutgoing {
        source: String,
        target: String,
        range: Range<usize>,
    },
    MoveSection {
        id: String,
        from: usize,
        to: usize,
    },
    OpenView(View),
}

/// Background results of this slice.
pub(super) enum Done {
    Properties {
        result: crate::Result<crate::storage::RewriteReport>,
        what: String,
        skipped: Vec<(String, String)>,
        rename: Option<(String, String)>,
    },
    Types(crate::Result<crate::property_ops::SavedTypes>),
    Bookmarks {
        result: crate::Result<crate::bookmarks::SavedBookmarks>,
        notice: String,
    },
    Screenshot(Result<String, String>),
}

#[derive(Default)]
pub(super) struct State {
    pub(super) sidebars: sidebars::Sidebars,
    pub(super) search: search::SearchState,
    pub(super) links: links::LinksState,
    pub(super) outline: outline::OutlineState,
    pub(super) props: props::PropsState,
    pub(super) asks: Vec<Ask>,
}

fn plural(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

impl NoteLabApp {
    // ------------------------------------------------------------ frame

    /// Before the panels: this slice's keys (⌘O opens the switcher).
    pub(super) fn nav_keys(&mut self, ctx: &egui::Context) {
        // Rows drawn where the app is not at hand (the file tree, bookmarks)
        // preview with the notebook's settings.
        ctx.data_mut(|d| {
            d.insert_temp(
                egui::Id::new("nav_preview_settings"),
                self.notebook_settings.settings.panes.clone(),
            )
        });
        if self.vault.is_none() || self.new_note.is_some() || super::palette::is_open(ctx) {
            return;
        }
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::O)) {
            self.show_search();
        }
    }

    /// After the panels: carry out what panes asked for, the graph's
    /// requests, and draw page previews.
    pub(super) fn update_nav(&mut self, ctx: &egui::Context) {
        if self.vault.is_none() {
            return;
        }
        for ask in std::mem::take(&mut self.nav.asks) {
            self.run_ask(ctx, ask);
        }
        self.graph_extras(ctx);
        self.load_types(ctx);
        self.property_dialogs(ctx);
        self.hover_previews(ctx);
    }

    fn run_ask(&mut self, ctx: &egui::Context, ask: Ask) {
        let known =
            |app: &Self, id: &str| app.snapshot.as_ref().is_some_and(|s| s.note(id).is_ok());
        match ask {
            Ask::Open { id, new_tab } => {
                if !known(self, &id) {
                    return;
                }
                if new_tab {
                    self.open_note_in_new_tab(ctx, &id);
                } else {
                    self.select(&id);
                }
            }
            Ask::Jump { id, range, new_tab } => {
                if !known(self, &id) {
                    return;
                }
                if new_tab {
                    self.open_note_in_new_tab(ctx, &id);
                    self.activate(ctx);
                } else {
                    self.select(&id);
                }
                self.jump_to(ctx, &id, range);
            }
            Ask::Search(query) => self.open_search_pane(ctx, Some(query)),
            Ask::LinkIncoming {
                source,
                target,
                range,
            } => self.link_incoming(ctx, &source, &target, range),
            Ask::LinkOutgoing {
                source,
                target,
                range,
            } => self.link_outgoing(ctx, &source, &target, range),
            Ask::MoveSection { id, from, to } => self.move_section(ctx, &id, from, to),
            Ask::OpenView(view) => {
                self.sync_workbench(ctx);
                let opened = super::workbench_view::change(ctx, |w| w.open(w.focused, view, true));
                if opened.is_none() {
                    self.notice =
                        Some("This pane has 50 tabs. Close some before opening more.".into());
                }
                self.activate(ctx);
            }
        }
    }

    /// Background results.
    pub(super) fn nav_done(&mut self, ctx: &egui::Context, done: Done) {
        match done {
            Done::Properties {
                result,
                what,
                skipped,
                rename,
            } => self.properties_done(ctx, result, what, skipped, rename),
            Done::Types(result) => self.types_saved(ctx, result),
            Done::Bookmarks { result, notice } => {
                let ok = result.is_ok();
                self.bookmarks_saved(ctx, result, true);
                if ok {
                    self.notice = Some(notice);
                }
            }
            Done::Screenshot(result) => {
                self.notice = Some(match result {
                    Ok(message) => message,
                    Err(e) => format!("Could not keep a picture of the graph: {e}"),
                })
            }
        }
    }

    // ------------------------------------------------------------ panes

    /// A navigation pane in a tab or a sidebar.
    pub(super) fn nav_pane(
        &mut self,
        ui: &mut egui::Ui,
        host: Host,
        kind: PaneKind,
        note: Option<String>,
    ) {
        match kind {
            PaneKind::Backlinks => self.backlinks_pane(ui, host, note),
            PaneKind::Outgoing => self.outgoing_pane(ui, host, note),
            PaneKind::Tags => {
                let Some(s) = self.snapshot.clone() else {
                    return;
                };
                let buffers = &self.buffers;
                let picked = super::tags_view::tag_pane(ui, &s, self.current.as_deref(), |id| {
                    buffers.get(id).is_some_and(EditBuffer::dirty)
                });
                if let Some(id) = picked {
                    self.nav.asks.push(Ask::Open { id, new_tab: false });
                }
            }
            PaneKind::Properties => self.properties_pane(ui, host),
            PaneKind::Bookmarks => self.bookmarks_view(ui),
        }
    }

    /// The outline pane of a tab (the session slice's outline view).
    pub(super) fn outline_tab(&mut self, ui: &mut egui::Ui, tab: u64, note: Option<String>) {
        self.outline_pane(ui, Host::Tab(tab), note);
    }

    /// Open the search pane in its sidebar (with a query, if given) and
    /// give its field the keyboard.
    pub(super) fn open_search_pane(&mut self, ctx: &egui::Context, query: Option<String>) {
        let side = self.nav.sidebars.show(SideView::Search, Side::Left);
        match side {
            Side::Left => palette::set_view_flag(ctx, palette::VIEW_HIDE_LEFT, false),
            Side::Right => palette::set_view_flag(ctx, palette::VIEW_HIDE_RIGHT, false),
        }
        self.focus = false;
        let pane = self.nav.search.pane(Host::Side(side));
        if let Some(q) = query {
            pane.query = q;
        }
        pane.focus = true;
    }

    // ------------------------------------------------------------ palette

    pub(super) fn nav_entries(&mut self, _ctx: &egui::Context) -> Vec<Entry> {
        let no_note = self.current.is_none().then_some("Open a note first");
        let busy = self
            .busy
            .is_some()
            .then_some("Wait for the current operation to finish");
        let entry = |command, title: &str, shortcut, unavailable| Entry {
            command: Command::Panes(command),
            title: title.to_owned(),
            shortcut,
            unavailable,
        };
        let out = vec![
            entry(PaneCommand::OpenSearch, "Open search pane", "", None),
            entry(
                PaneCommand::Show(SideView::Backlinks),
                "Show backlinks in the sidebar",
                "",
                None,
            ),
            entry(
                PaneCommand::InTab(PaneKind::Backlinks),
                "Open backlinks in a tab",
                "",
                no_note,
            ),
            entry(
                PaneCommand::Show(SideView::Outgoing),
                "Show outgoing links in the sidebar",
                "",
                None,
            ),
            entry(
                PaneCommand::InTab(PaneKind::Outgoing),
                "Open outgoing links in a tab",
                "",
                no_note,
            ),
            entry(
                PaneCommand::Show(SideView::Outline),
                "Show outline in the sidebar",
                "",
                None,
            ),
            entry(
                PaneCommand::OutlineTab,
                "Open outline in a tab",
                "",
                no_note,
            ),
            entry(
                PaneCommand::Show(SideView::Properties),
                "Show all properties in the sidebar",
                "",
                None,
            ),
            entry(
                PaneCommand::InTab(PaneKind::Properties),
                "Open all properties in a tab",
                "",
                None,
            ),
            entry(
                PaneCommand::InTab(PaneKind::Tags),
                "Open tags in a tab",
                "",
                None,
            ),
            entry(
                PaneCommand::InTab(PaneKind::Bookmarks),
                "Open bookmarks in a tab",
                "",
                None,
            ),
            entry(
                PaneCommand::BacklinksInDocument,
                if self.notebook_settings.settings.panes.backlinks_in_document {
                    "Hide backlinks at the bottom of the document"
                } else {
                    "Show backlinks at the bottom of the document"
                },
                "",
                None,
            ),
            entry(
                PaneCommand::GraphScreenshot,
                "Copy a screenshot of the graph",
                "",
                busy,
            ),
            entry(
                PaneCommand::GraphAnimate,
                "Animate the graph (timelapse)",
                "",
                None,
            ),
            entry(
                PaneCommand::BookmarkGraph,
                "Bookmark this graph view",
                "",
                busy,
            ),
            entry(
                PaneCommand::BookmarkNote,
                "Bookmark this note",
                "",
                no_note.or(busy),
            ),
            entry(
                PaneCommand::NewBookmarkGroup,
                "New bookmark group",
                "",
                busy,
            ),
        ];
        out
    }

    pub(super) fn run_nav(&mut self, ctx: &egui::Context, command: PaneCommand) {
        match command {
            PaneCommand::OpenSearch => self.open_search_pane(ctx, None),
            PaneCommand::Show(view) => {
                let side = self.nav.sidebars.show(view, Side::Right);
                match side {
                    Side::Left => palette::set_view_flag(ctx, palette::VIEW_HIDE_LEFT, false),
                    Side::Right => {
                        palette::set_view_flag(ctx, palette::VIEW_HIDE_RIGHT, false);
                        if self.mode == Mode::Map {
                            self.mode = Mode::Read;
                        }
                    }
                }
                self.focus = false;
            }
            PaneCommand::InTab(kind) => {
                let note = kind.follows().then(|| self.current.clone()).flatten();
                self.nav.asks.push(Ask::OpenView(View::Pane { kind, note }));
            }
            PaneCommand::OutlineTab => {
                let note = self.current.clone();
                self.nav.asks.push(Ask::OpenView(View::Outline { note }));
            }
            PaneCommand::BacklinksInDocument => {
                let mut next = self.notebook_settings.settings.clone();
                next.panes.backlinks_in_document = !next.panes.backlinks_in_document;
                self.change_settings(ctx, next);
            }
            PaneCommand::GraphScreenshot => {
                if self.mode != Mode::Map {
                    self.mode = Mode::Map;
                }
                self.graph_canvas.request_shot();
            }
            PaneCommand::GraphAnimate => {
                self.mode = Mode::Map;
                self.start_timelapse(ctx);
            }
            PaneCommand::BookmarkGraph => {
                let item = self.graph_canvas.bookmark(self.current.as_deref());
                self.toggle_bookmark(ctx, item);
            }
            PaneCommand::BookmarkNote => {
                if let Some(id) = self.current.clone() {
                    self.toggle_bookmark(ctx, crate::bookmarks::Bookmark::Note { note_id: id });
                }
            }
            PaneCommand::NewBookmarkGroup => {
                self.nav.sidebars.show(SideView::Bookmarks, Side::Left);
                super::bookmarks_view::begin_new_group(ctx);
            }
        }
    }

    // ------------------------------------------------------------ graph

    /// The graph's requests: copy a screenshot, play the timelapse,
    /// bookmark the view, search a tag; and its hovered note's preview.
    fn graph_extras(&mut self, ctx: &egui::Context) {
        match self.graph_canvas.take_request() {
            Some(super::graph_view::extras::Request::Animate) => self.start_timelapse(ctx),
            Some(super::graph_view::extras::Request::Bookmark) => {
                let item = self.graph_canvas.bookmark(self.current.as_deref());
                self.toggle_bookmark(ctx, item);
            }
            Some(super::graph_view::extras::Request::SearchTag(tag)) => {
                self.open_search_pane(ctx, Some(super::search::tag_query(&tag)));
            }
            Some(super::graph_view::extras::Request::CopyScreenshot) | None => {}
        }
        if let Some(shot) = self.graph_canvas.take_shot() {
            self.copy_graph_shot(ctx, shot);
        }
        if self.mode == Mode::Map {
            if let Some((id, rect)) = self.graph_canvas.hovered_note() {
                hover::offer(
                    ctx,
                    &id,
                    rect,
                    "graph",
                    &self.notebook_settings.settings.panes,
                );
            }
        }
    }

    fn start_timelapse(&mut self, ctx: &egui::Context) {
        let listing = super::files_view::listing_now(ctx);
        let created = listing
            .entries
            .iter()
            .map(|e| (e.path.clone(), e.created))
            .collect();
        self.graph_canvas.start_timelapse(created);
    }

    /// Draw the picture offscreen, then put it on the clipboard (off the UI
    /// thread); if the clipboard takes no pictures, keep it as a PNG in the
    /// attachments folder through the guarded attachment write.
    fn copy_graph_shot(&mut self, ctx: &egui::Context, shot: super::graph_view::extras::Shot) {
        let (width, height, rgba) = super::graph_view::extras::render(ctx, &shot);
        let Some(v) = self.vault.clone() else {
            return;
        };
        let folder = self.notebook_settings.attachments_folder();
        let clipboard = clipboard_writer(ctx);
        self.job(ctx, "Copying the graph", move || {
            let result = match clipboard(width, height, rgba.clone()) {
                Ok(()) => Ok(format!("Copied a {width} × {height} picture of the graph.")),
                Err(why) => super::graph_view::extras::png(width, height, &rgba).and_then(|png| {
                    let (date, time) = crate::dates::now();
                    let name = format!(
                        "Graph {}.png",
                        crate::date_format::format("YYYY-MM-DD HHmm", date, time)
                    );
                    v.add_attachment_bytes_at(&name, &png, &folder)
                        .map(|a| {
                            format!(
                                "The clipboard took no picture ({why}); saved it as {}.",
                                a.path
                            )
                        })
                        .map_err(|e| e.to_string())
                }),
            };
            AppEvent::Panes(Done::Screenshot(result))
        });
    }

    // ------------------------------------------------------------ session

    /// Restore this slice's part of a saved session.
    pub(super) fn nav_restore(&mut self, ctx: &egui::Context, extra: &crate::session::Extra) {
        if let Some(v) = extra.get("panes_history") {
            if let Ok(list) = serde_json::from_value::<Vec<String>>(v.clone()) {
                self.nav.search.history = crate::panes::clean_history(list);
            }
        }
        if let Some(v) = extra.get("panes_sidebars") {
            if let Some(s) = sidebars::Sidebars::from_value(v) {
                self.nav.sidebars = s;
            }
        }
        if let Some(v) = extra.get("panes_tags") {
            super::tags_view::restore_options(ctx, v);
        }
    }
}

/// Write this slice's part of the session into its extra fields.
pub(super) fn capture(nav: &State, ctx: &egui::Context, extra: &mut crate::session::Extra) {
    extra.insert(
        "panes_history".into(),
        serde_json::to_value(&nav.search.history).unwrap_or_default(),
    );
    extra.insert("panes_sidebars".into(), nav.sidebars.to_value());
    extra.insert("panes_tags".into(), super::tags_view::options_value(ctx));
}

/// The clipboard's picture writer, used off the UI thread.
#[cfg(not(test))]
fn clipboard_writer(
    _ctx: &egui::Context,
) -> impl FnOnce(u32, u32, Vec<u8>) -> Result<(), String> + Send {
    |width, height, rgba| {
        let mut clipboard = arboard::Clipboard::new().map_err(|e| e.to_string())?;
        clipboard
            .set_image(arboard::ImageData {
                width: width as usize,
                height: height as usize,
                bytes: std::borrow::Cow::Owned(rgba),
            })
            .map_err(|e| e.to_string())
    }
}
/// Tests never touch the real clipboard: the picture lands in a slot, or
/// the clipboard "refuses" it when the slot says so.
#[cfg(test)]
fn clipboard_writer(
    ctx: &egui::Context,
) -> impl FnOnce(u32, u32, Vec<u8>) -> Result<(), String> + Send {
    type Slot = Arc<Mutex<Option<(u32, u32, Vec<u8>)>>>;
    let slot: Slot = ctx.data_mut(|d| {
        d.get_temp_mut_or_insert_with::<Slot>(egui::Id::new("nav_test_clipboard"), Default::default)
            .clone()
    });
    let refuse: bool = ctx
        .data(|d| d.get_temp(egui::Id::new("nav_test_clipboard_refuses")))
        .unwrap_or(false);
    move |width, height, rgba| {
        if refuse {
            return Err("no picture support".into());
        }
        *slot.lock().unwrap() = Some((width, height, rgba));
        Ok(())
    }
}

/// Settings dialog: the Panes page.
pub(super) fn settings_page(ui: &mut egui::Ui, next: &mut crate::settings::Settings) {
    ui.label(RichText::new("Backlinks").size(15.0).color(ink()));
    ui.add_space(4.0);
    ui.checkbox(
        &mut next.panes.backlinks_in_document,
        "Backlinks at the bottom of the document",
    )
    .on_hover_text("Linked mentions are listed under the note in Read view");
    ui.add_space(14.0);
    ui.label(RichText::new("Page preview").size(15.0).color(ink()));
    ui.add_space(2.0);
    chrome::note(
        ui,
        "Rest the pointer on a note in these places to preview it. With ⌘ held, previews open at once.",
    );
    ui.add_space(6.0);
    egui::Grid::new("preview_sources")
        .num_columns(2)
        .spacing(Vec2::new(16.0, 6.0))
        .show(ui, |ui| {
            for (source, label) in crate::panes::PREVIEW_SOURCES {
                ui.label(RichText::new(label).size(13.5));
                let mut mode = next.panes.preview(source).to_owned();
                let before = mode.clone();
                egui::ComboBox::from_id_salt(("preview_mode", source))
                    .selected_text(match mode.as_str() {
                        "hover" => "On hover",
                        "off" => "Off",
                        _ => "With ⌘ held",
                    })
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut mode, "cmd".to_owned(), "With ⌘ held");
                        ui.selectable_value(&mut mode, "hover".to_owned(), "On hover");
                        ui.selectable_value(&mut mode, "off".to_owned(), "Off");
                    });
                if mode != before {
                    if mode == "cmd" {
                        next.panes.previews.remove(source);
                    } else {
                        next.panes.previews.insert(source.to_owned(), mode);
                    }
                }
                ui.end_row();
            }
        });
}

/// The count of notes linking to `note` (for the status bar).
pub(super) fn backlink_count(s: &Snapshot, note: &str) -> usize {
    let mut sources: Vec<&str> = s
        .neighbors(note, true)
        .unwrap_or_default()
        .into_iter()
        .map(|c| c.source_id.as_str())
        // A note's links to itself are not backlinks.
        .filter(|source| *source != note)
        .collect();
    sources.sort_unstable();
    sources.dedup();
    sources.len()
}

#[cfg(test)]
pub(super) fn test_clipboard(ctx: &egui::Context) -> Option<(u32, u32, Vec<u8>)> {
    let slot: Option<Arc<Mutex<Option<(u32, u32, Vec<u8>)>>>> =
        ctx.data(|d| d.get_temp(egui::Id::new("nav_test_clipboard")));
    slot.and_then(|s| s.lock().unwrap().clone())
}
