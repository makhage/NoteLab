//! The properties table (like a database view): every note as a row, its
//! title, folder, tags and front-matter properties as columns. Sort by any
//! column (numbers and dates sort as such), filter by text and by tag, pick
//! the columns, and edit a property in place. Each edit rewrites only that
//! property's lines in that note, with a revision check.
//!
//! Depth slice: structured filters (groups of conditions), formula
//! columns, grouping with counts, column summaries, a Cards layout, and
//! views kept as `.base` files (`desktop_bases.rs`).
use super::bases_view::{self as bv, editors};
use super::*;
use crate::bases::{expr::Value, Filter, Layout, Summary};
use chrome::{Action, Role};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

/// Properties shown when none are chosen: the most common ones.
const DEFAULT_COLUMNS: usize = 5;
const ROW_HEIGHT: f32 = 30.0;
const FOOTER_H: f32 = 30.0;

/// One note's row: its properties, by name.
#[derive(Clone, Default)]
pub(super) struct Row {
    pub index: usize,
    pub properties: BTreeMap<String, String>,
    pub tags: String,
    /// The note's tags without `#`, for filters.
    pub tag_list: Vec<String>,
    /// The note's first picture (its target and whether it is a wiki
    /// embed), for card covers.
    pub picture: Option<(String, bool)>,
}

#[derive(Clone, Default)]
pub(super) struct Cache {
    graph_revision: String,
    pub rows: Arc<Vec<Row>>,
    /// Property names by how many notes use them, most first.
    pub keys: Arc<Vec<(String, usize)>>,
}

/// The editor shown under the toolbar.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Panel {
    #[default]
    None,
    Filters,
    Formulas,
}

/// The table's state: open or not, columns, sort, filters, an edit, and
/// (depth slice) the rest of a saved view and the `.base` file shown.
#[derive(Clone, Default, PartialEq, Debug)]
pub(super) struct TableView {
    pub open: bool,
    /// Chosen columns (empty: the most common properties): properties,
    /// `formula.x` or `file.x`.
    pub columns: Vec<String>,
    /// Column to sort by ("note", "folder", "tags" or a property) and
    /// whether descending.
    pub sort: Option<(String, bool)>,
    pub filter: String,
    pub tag: Option<String>,
    /// (note id, property, value being typed).
    pub editing: Option<(String, String, String)>,
    /// Structured filters.
    pub rules: Filter,
    /// Computed columns: (name, expression).
    pub formulas: Vec<(String, String)>,
    pub layout: Layout,
    pub group: Option<(String, bool)>,
    pub summaries: Vec<(String, Summary)>,
    /// Cards: the property naming each card's picture (default: the
    /// note's first picture).
    pub cover: Option<String>,
    pub limit: Option<usize>,
    /// Folded groups (not saved).
    pub collapsed: BTreeSet<String>,
    pub panel: Panel,
    /// Focus the field just added (not saved).
    pub focus: bool,
    /// The `.base` file shown, if any.
    pub base: Option<bv::OpenBase>,
    /// Workflow slice: row height (`short`, `medium`, `tall`, `extra`),
    /// column widths, and a board card being dragged (note id, column).
    pub row_height: Option<String>,
    pub widths: Vec<(String, u32)>,
    pub board_drag: Option<(String, String)>,
}

fn key() -> egui::Id {
    egui::Id::new("properties_table")
}
pub(super) fn view(ctx: &egui::Context) -> TableView {
    ctx.data(|d| d.get_temp(key())).unwrap_or_default()
}
pub(super) fn store(ctx: &egui::Context, view: TableView) {
    ctx.data_mut(|d| d.insert_temp(key(), view));
}
pub(super) fn is_open(ctx: &egui::Context) -> bool {
    view(ctx).open
}

/// The first picture embedded in a note's text.
fn first_picture(text: &str) -> Option<(String, bool)> {
    let mut rest = text;
    while let Some(at) = rest.find("![") {
        let after = &rest[at + 2..];
        if let Some(inner) = after.strip_prefix('[') {
            if let Some(end) = inner.find("]]") {
                let target = inner[..end].split('|').next().unwrap_or("").trim();
                if super::images::is_picture(target) {
                    return Some((target.to_owned(), true));
                }
            }
        } else if let Some(close) = after.find("](") {
            let tail = &after[close + 2..];
            if let Some(end) = tail.find(')') {
                let target = tail[..end].split_whitespace().next().unwrap_or("");
                let target = target.trim_matches(['<', '>']);
                if !target.is_empty()
                    && !target.contains("://")
                    && !target.to_lowercase().ends_with(".md")
                {
                    return Some((target.to_owned(), false));
                }
            }
        }
        rest = after;
    }
    None
}

/// Rows for every note, reusing the last result while the graph is the same.
pub(super) fn rows(ctx: &egui::Context, s: &Snapshot) -> Cache {
    let cache_key = egui::Id::new("properties_table_rows");
    if let Some(c) = ctx
        .data(|d| d.get_temp::<Cache>(cache_key))
        .filter(|c| c.graph_revision == s.graph_revision)
    {
        return c;
    }
    let mut counts: HashMap<String, usize> = HashMap::new();
    let rows: Vec<Row> = s
        .notes
        .iter()
        .enumerate()
        .map(|(index, n)| {
            let properties: BTreeMap<String, String> = crate::tags::front_matter(&n.text)
                .map(|(yaml, _)| reader::properties(yaml).into_iter().collect())
                .unwrap_or_default();
            for k in properties.keys().filter(|k| k.as_str() != "tags") {
                *counts.entry(k.clone()).or_default() += 1;
            }
            let tag_list = crate::tags::note_tags(&n.text);
            let tags = tag_list
                .iter()
                .map(|t| format!("#{t}"))
                .collect::<Vec<_>>()
                .join(" ");
            Row {
                index,
                properties,
                tags,
                tag_list,
                picture: first_picture(&n.text),
            }
        })
        .collect();
    let mut keys: Vec<_> = counts.into_iter().collect();
    keys.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    let c = Cache {
        graph_revision: s.graph_revision.clone(),
        rows: Arc::new(rows),
        keys: Arc::new(keys),
    };
    ctx.data_mut(|d| d.insert_temp(cache_key, c.clone()));
    c
}
#[cfg(test)]
pub(super) fn rows_for_tests(ctx: &egui::Context, s: &Snapshot) -> Arc<Vec<Row>> {
    rows(ctx, s).rows
}

/// The columns a view shows: the chosen ones, or the most common properties.
pub(super) fn columns_of(v: &TableView, cache: &Cache) -> Vec<String> {
    if v.columns.is_empty() {
        cache
            .keys
            .iter()
            .take(DEFAULT_COLUMNS)
            .map(|(k, _)| k.clone())
            .collect()
    } else {
        v.columns.clone()
    }
}

/// A row's height for the view's setting (workflow slice).
fn row_height(v: &TableView) -> f32 {
    match v.row_height.as_deref() {
        Some("short") => 24.0,
        Some("tall") => 44.0,
        Some("extra") => 60.0,
        _ => ROW_HEIGHT,
    }
}

/// The rows to show, filtered and sorted.
#[cfg(test)]
pub(super) fn visible(s: &Snapshot, rows: &[Row], view: &TableView) -> Vec<usize> {
    bv::work(s, rows, view, &[], crate::bases::expr::clock()).shown
}

/// One left-aligned table cell of width `w`.
fn in_cell<R>(ui: &mut egui::Ui, w: f32, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    in_row(ui, ROW_HEIGHT, w, add)
}
/// A cell `h` high (workflow slice: the view's row height).
fn in_row<R>(ui: &mut egui::Ui, h: f32, w: f32, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    ui.allocate_ui_with_layout(
        Vec2::new(w, h),
        egui::Layout::left_to_right(egui::Align::Center),
        |ui| {
            ui.set_width(w);
            ui.add_space(8.0);
            ui.set_max_width(w - 8.0);
            add(ui)
        },
    )
    .inner
}

/// The note a link value leads to: by path, file name or title.
fn find_note(s: &Snapshot, target: &str) -> Option<String> {
    let t = target.trim().trim_end_matches(".md").to_lowercase();
    s.notes
        .iter()
        .find(|n| {
            let path = n.path.trim_end_matches(".md").to_lowercase();
            path == t || path.rsplit('/').next() == Some(t.as_str()) || n.title.to_lowercase() == t
        })
        .map(|n| n.id.clone())
}

/// One line of the table body.
enum Line {
    Head(usize),
    Row(usize),
}

impl NoteLabApp {
    pub(super) fn open_table(&mut self, ctx: &egui::Context) {
        super::canvas_view::close(ctx);
        let mut v = view(ctx);
        // The plain table shows every note; a base stays a base only while
        // its last change is still being saved.
        if v.base.as_ref().is_some_and(|b| !b.dirty && !b.saving) {
            v = TableView::default();
        }
        v.open = true;
        store(ctx, v);
    }

    /// The table, filling the document area.
    pub(super) fn properties_table(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let Some(s) = self.snapshot.clone() else {
            return;
        };
        let mut v = view(&ctx);
        let cache = rows(&ctx, &s);
        let formula_columns: Vec<String> = v
            .formulas
            .iter()
            .map(|(n, _)| format!("formula.{n}"))
            .collect();
        let defaults: Vec<String> = cache
            .keys
            .iter()
            .take(DEFAULT_COLUMNS)
            .map(|(k, _)| k.clone())
            .collect();
        let columns: Vec<String> = if v.columns.is_empty() {
            defaults
        } else {
            v.columns.clone()
        };
        let root = self.vault.as_ref().map(|v| v.root().to_path_buf());
        let eval = bv::evaluate(&ctx, &s, &cache.rows, &v, &columns, root.as_deref());
        let names: Vec<(String, String)> = v
            .base
            .as_ref()
            .map(|b| b.loaded.base.names.clone())
            .unwrap_or_default();
        let label_of = |c: &str| -> String {
            if let Some((_, n)) = names.iter().find(|(k, _)| k == c) {
                return n.clone();
            }
            match c {
                "note" => "Note".to_owned(),
                "folder" => "Folder".to_owned(),
                "tags" => "Tags".to_owned(),
                c => c
                    .strip_prefix("formula.")
                    .map_or_else(|| c.to_owned(), str::to_owned),
            }
        };
        // Everything a filter, grouping or cover can name.
        let mut choices: Vec<String> = cache.keys.iter().map(|(k, _)| k.clone()).collect();
        choices.extend(formula_columns.iter().cloned());
        choices.truncate(300);
        let mut open_note = None;
        let mut save: Option<(String, String, String)> = None;
        let mut close = false;
        let mut switch_view: Option<usize> = None;
        let mut add_view = false;
        let mut new_base = false;
        // Workflow slice: Share and New note actions.
        let mut share: Option<super::workflow_view::Act> = None;
        let mut moved: Option<(String, String, String)> = None;
        // Header: title, count, the base's views and state, close.
        ui.add_space(10.0);
        ui.horizontal(|ui| {
            ui.add_space(14.0);
            let title = v
                .base
                .as_ref()
                .map_or_else(|| "Properties table".to_owned(), bv::OpenBase::name);
            ui.label(RichText::new(title).size(18.0).color(ink()));
            let shown = eval.shown.len();
            let count = if eval.matched > shown {
                format!("{shown} of {} matching notes", eval.matched)
            } else {
                format!("{shown} of {} notes", cache.rows.len())
            };
            ui.label(RichText::new(count).size(12.5).color(muted()));
            if let Some(b) = &v.base {
                let (state, why) = match &b.read_only {
                    Some(why) => ("Read-only", Some(why.clone())),
                    None if b.saving || b.dirty => ("Saving…", None),
                    None => ("Saved", None),
                };
                let state = ui.label(RichText::new(state).size(12.0).color(muted()));
                if let Some(why) = why {
                    state.on_hover_text(format!("Not saved: {why}"));
                }
                ui.add_space(10.0);
                for (i, view) in b.loaded.base.views.iter().enumerate() {
                    if ui.selectable_label(i == b.view, &view.name).clicked() && i != b.view {
                        switch_view = Some(i);
                    }
                }
                if ui
                    .add(Action::new("Add view").role(Role::Quiet).small())
                    .clicked()
                {
                    add_view = true;
                }
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.add_space(12.0);
                if chrome::icon_button(ui, chrome::Icon::Close, "Close the table").clicked() {
                    close = true;
                }
                if v.base.is_none()
                    && ui
                        .add(
                            Action::new("Save as base")
                                .role(Role::Quiet)
                                .small()
                                .tooltip("Keep this view as a .base file"),
                        )
                        .clicked()
                {
                    new_base = true;
                }
            });
        });
        ui.add_space(6.0);
        // Toolbar: layout, filters, formulas, grouping, columns; quick filters.
        ui.horizontal(|ui| {
            ui.add_space(14.0);
            let mut layout = v.layout;
            chrome::segmented(
                ui,
                &mut layout,
                &[
                    (Layout::Table, "Table"),
                    (Layout::Cards, "Cards"),
                    // Workflow slice.
                    (Layout::List, "List"),
                    (Layout::Board, "Board"),
                ],
            );
            v.layout = layout;
            let rules = v.rules.rules();
            let filters_label = if rules == 0 {
                "Filters".to_owned()
            } else {
                format!("Filters ({rules})")
            };
            if ui
                .add(
                    Action::new(&filters_label)
                        .role(Role::Quiet)
                        .small()
                        .toggle(v.panel == Panel::Filters),
                )
                .clicked()
            {
                v.panel = if v.panel == Panel::Filters {
                    Panel::None
                } else {
                    Panel::Filters
                };
            }
            let formulas_label = if v.formulas.is_empty() {
                "Formulas".to_owned()
            } else {
                format!("Formulas ({})", v.formulas.len())
            };
            if ui
                .add(
                    Action::new(&formulas_label)
                        .role(Role::Quiet)
                        .small()
                        .toggle(v.panel == Panel::Formulas),
                )
                .clicked()
            {
                v.panel = if v.panel == Panel::Formulas {
                    Panel::None
                } else {
                    Panel::Formulas
                };
            }
            let group_text = match (&v.group, v.layout) {
                (Some((c, _)), Layout::Board) => format!("Columns: {}", label_of(c)),
                (Some((c, _)), _) => format!("Group: {}", label_of(c)),
                (None, _) => "Group by".to_owned(),
            };
            ui.menu_button(group_text, |ui| {
                ui.set_min_width(200.0);
                if ui
                    .selectable_label(v.group.is_none(), "No grouping")
                    .clicked()
                {
                    v.group = None;
                    v.collapsed.clear();
                    ui.close_menu();
                }
                let options = ["folder", "tags"]
                    .into_iter()
                    .map(str::to_owned)
                    .chain(choices.iter().cloned());
                for c in options.take(80) {
                    let on = v.group.as_ref().is_some_and(|(g, _)| *g == c);
                    let item = ui.selectable_label(on, label_of(&c));
                    item.widget_info(|| {
                        egui::WidgetInfo::labeled(
                            egui::WidgetType::Button,
                            true,
                            format!("Group by {c}"),
                        )
                    });
                    if item.clicked() {
                        v.group = Some((c.clone(), false));
                        v.collapsed.clear();
                        ui.close_menu();
                    }
                }
                if let Some((_, desc)) = v.group.as_mut() {
                    ui.separator();
                    if ui.checkbox(desc, "Reverse group order").changed() {
                        ui.close_menu();
                    }
                }
            });
            ui.menu_button("Columns", |ui| {
                ui.set_min_width(200.0);
                let keyed = cache
                    .keys
                    .iter()
                    .take(60)
                    .map(|(k, n)| (k.clone(), format!("{k} ({n})")))
                    .chain(
                        formula_columns
                            .iter()
                            .map(|c| (c.clone(), format!("{} (formula)", label_of(c)))),
                    );
                for (k, text) in keyed {
                    let mut on = columns.contains(&k);
                    if ui.checkbox(&mut on, text).changed() {
                        let mut next = columns.clone();
                        if on {
                            next.push(k.clone());
                        } else {
                            next.retain(|c| *c != k);
                        }
                        v.columns = next;
                    }
                }
                if cache.keys.is_empty() && formula_columns.is_empty() {
                    ui.label("No note has properties yet.");
                }
            });
            // Workflow slice: display options, sharing, a note for this view.
            ui.menu_button("Display", |ui| {
                ui.set_min_width(200.0);
                ui.label(RichText::new("Show at most").size(12.0).color(muted()));
                for limit in [None, Some(10), Some(25), Some(50), Some(100), Some(500)] {
                    let title = limit.map_or("Every note".to_owned(), |n| format!("{n} notes"));
                    if ui.selectable_label(v.limit == limit, title).clicked() {
                        v.limit = limit;
                        ui.close_menu();
                    }
                }
                if v.layout == Layout::Table {
                    ui.separator();
                    ui.label(RichText::new("Row height").size(12.0).color(muted()));
                    for (value, title) in [
                        (None, "Medium"),
                        (Some("short"), "Short"),
                        (Some("tall"), "Tall"),
                        (Some("extra"), "Extra tall"),
                    ] {
                        let on = v.row_height.as_deref() == value;
                        if ui.selectable_label(on, title).clicked() {
                            v.row_height = value.map(str::to_owned);
                            ui.close_menu();
                        }
                    }
                    if !v.widths.is_empty() && ui.button("Reset column widths").clicked() {
                        v.widths.clear();
                        ui.close_menu();
                    }
                }
            });
            ui.menu_button("Share", |ui| {
                ui.set_min_width(220.0);
                for (act, title) in [
                    (
                        super::workflow_view::Act::BaseCopy(true),
                        "Copy as Markdown table",
                    ),
                    (
                        super::workflow_view::Act::BaseCopy(false),
                        "Copy as tab-separated text",
                    ),
                    (super::workflow_view::Act::BaseCsv, "Export CSV"),
                ] {
                    if ui.button(title).clicked() {
                        share = Some(act);
                        ui.close_menu();
                    }
                }
            });
            if ui
                .add(
                    Action::new("New note")
                        .role(Role::Quiet)
                        .small()
                        .tooltip("A note with the properties this view asks for"),
                )
                .clicked()
            {
                share = Some(super::workflow_view::Act::BaseNewNote);
            }
            if v.layout == Layout::Cards {
                let cover_text = match &v.cover {
                    Some(c) => format!("Cover: {}", label_of(c)),
                    None => "Cover: first picture".to_owned(),
                };
                ui.menu_button(cover_text, |ui| {
                    ui.set_min_width(200.0);
                    if ui
                        .selectable_label(v.cover.is_none(), "First picture in the note")
                        .clicked()
                    {
                        v.cover = None;
                        ui.close_menu();
                    }
                    for c in choices.iter().take(80) {
                        let item = ui.selectable_label(v.cover.as_ref() == Some(c), label_of(c));
                        item.widget_info(|| {
                            egui::WidgetInfo::labeled(
                                egui::WidgetType::Button,
                                true,
                                format!("Cover from {c}"),
                            )
                        });
                        if item.clicked() {
                            v.cover = Some(c.clone());
                            ui.close_menu();
                        }
                    }
                });
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.add_space(12.0);
                let tags = super::tags_view::tag_index(&ctx, &s);
                egui::ComboBox::from_id_salt("table_tag")
                    .selected_text(
                        v.tag
                            .as_ref()
                            .map_or("Any tag".to_owned(), |t| format!("#{t}")),
                    )
                    .width(130.0)
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut v.tag, None, "Any tag");
                        for t in tags.iter().take(200) {
                            ui.selectable_value(
                                &mut v.tag,
                                Some(t.tag.clone()),
                                format!("#{}", t.tag),
                            );
                        }
                    });
                ui.add(
                    chrome::text_field(&mut v.filter, "Filter")
                        .desired_width(160.0)
                        .id_salt("table_filter"),
                );
            });
        });
        match v.panel {
            Panel::Filters => {
                ui.add_space(6.0);
                egui::Frame::NONE
                    .inner_margin(egui::Margin::symmetric(0, 6))
                    .show(ui, |ui| editors::filter_panel(ui, &mut v, &choices));
            }
            Panel::Formulas => {
                ui.add_space(6.0);
                egui::Frame::NONE
                    .inner_margin(egui::Margin::symmetric(0, 6))
                    .show(ui, |ui| editors::formula_panel(ui, &mut v, &eval, &columns));
            }
            Panel::None => {}
        }
        if let Some(e) = &eval.error {
            ui.horizontal(|ui| {
                ui.add_space(14.0);
                ui.label(
                    RichText::new(format!("Some notes could not be checked: {e}"))
                        .size(12.5)
                        .color(red()),
                );
            });
        }
        ui.add_space(8.0);
        if v.layout == Layout::Cards {
            if let Some(id) =
                editors::cards(ui, &s, &cache.rows, &eval, &mut v, &columns, &label_of)
            {
                open_note = Some(id);
            }
        } else if v.layout == Layout::List {
            // Workflow slice: List and Board layouts.
            if let Some(id) = bv::more::list_body(ui, &s, &cache.rows, &eval, &columns, &label_of) {
                open_note = Some(id);
            }
        } else if v.layout == Layout::Board {
            let outcome =
                bv::more::board_body(ui, &s, &cache.rows, &eval, &mut v, &columns, &label_of);
            open_note = open_note.or(outcome.open);
            moved = outcome.moved;
        } else {
            self.table_body(
                ui,
                &s,
                &cache.rows,
                &eval,
                &mut v,
                &columns,
                &label_of,
                &mut open_note,
                &mut save,
            );
        }
        if let Some((id, property, value)) = save {
            v.editing = None;
            self.save_table_cell(&ctx, &id, &property, &value);
        }
        // Workflow slice: a board card moved to another column.
        if let Some((id, property, value)) = moved {
            self.save_table_cell(&ctx, &id, &property, &value);
        }
        if let Some(i) = switch_view {
            NoteLabApp::switch_base_view(&mut v, i);
        }
        if add_view {
            NoteLabApp::add_base_view(&mut v);
        }
        let now = ctx.input(|i| i.time);
        bv::sync(&mut v, now);
        let leaving = close || open_note.is_some();
        self.autosave_base(&ctx, &mut v, leaving);
        if leaving {
            if let Some(b) = v.base.as_mut().filter(|b| b.dirty) {
                // The save could not start yet: close once it has.
                b.closing = true;
                self.notice = Some("Saving the base first…".into());
                store(&ctx, v);
                return;
            }
            v.open = false;
        }
        if v.base
            .as_ref()
            .is_some_and(|b| b.closing && !b.dirty && !b.saving)
        {
            v.open = false;
        }
        let open = v.open;
        store(&ctx, v);
        if new_base {
            self.new_base(&ctx);
        }
        if let Some(act) = share {
            self.run_base_act(&ctx, act);
        }
        if let Some(id) = open_note.filter(|_| !open) {
            self.select(&id);
        }
    }

    /// The Table layout: column headers, rows (in groups), summaries.
    #[allow(clippy::too_many_arguments)]
    fn table_body(
        &mut self,
        ui: &mut egui::Ui,
        s: &Snapshot,
        rows: &[Row],
        eval: &bv::Eval,
        v: &mut TableView,
        columns: &[String],
        label_of: &dyn Fn(&str) -> String,
        open_note: &mut Option<String>,
        save: &mut Option<(String, String, String)>,
    ) {
        let all: Vec<String> = ["note", "folder", "tags"]
            .into_iter()
            .map(str::to_owned)
            .chain(columns.iter().cloned())
            .collect();
        let width = ui.available_width() - 28.0;
        let note_w = (width * 0.26).max(160.0);
        let folder_w = (width * 0.14).max(90.0);
        let tags_w = (width * 0.16).max(90.0);
        let rest = ((width - note_w - folder_w - tags_w) / columns.len().max(1) as f32).max(90.0);
        let widths: Vec<f32> = all
            .iter()
            .map(|c| match c.as_str() {
                "note" => note_w,
                "folder" => folder_w,
                "tags" => tags_w,
                _ => rest,
            })
            .collect();
        // Workflow slice: widths set by dragging a header's edge, and the row height.
        let widths: Vec<f32> = all
            .iter()
            .zip(widths)
            .map(|(c, w)| {
                v.widths
                    .iter()
                    .find(|(k, _)| k == c)
                    .map_or(w, |(_, px)| *px as f32)
            })
            .collect();
        let row_h = row_height(v);
        let mut resized: Option<(String, f32)> = None;
        // Column headers sort; a second click reverses.
        ui.horizontal(|ui| {
            ui.add_space(14.0);
            ui.spacing_mut().item_spacing.x = 0.0;
            for (c, w) in all.iter().zip(&widths) {
                let label = label_of(c);
                let arrow = match &v.sort {
                    Some((s, false)) if s == c => " ↑",
                    Some((s, true)) if s == c => " ↓",
                    _ => "",
                };
                let header = in_cell(ui, *w, |ui| {
                    ui.add(
                        egui::Button::new(
                            RichText::new(format!("{label}{arrow}"))
                                .size(12.5)
                                .color(muted()),
                        )
                        .frame(false),
                    )
                });
                if header.clicked() {
                    v.sort = match &v.sort {
                        Some((s, false)) if s == c => Some((c.clone(), true)),
                        Some((s, true)) if s == c => None,
                        _ => Some((c.clone(), false)),
                    };
                }
                // Workflow slice: drag the edge to resize the column.
                let edge = egui::Rect::from_center_size(
                    egui::pos2(ui.cursor().left(), header.rect.center().y),
                    Vec2::new(8.0, ROW_HEIGHT - 6.0),
                );
                let grip = ui
                    .interact(edge, ui.id().with(("column_width", c)), egui::Sense::drag())
                    .on_hover_cursor(egui::CursorIcon::ResizeHorizontal);
                grip.widget_info(|| {
                    egui::WidgetInfo::labeled(
                        egui::WidgetType::Button,
                        true,
                        format!("Resize column {label}"),
                    )
                });
                if grip.hovered() || grip.dragged() {
                    ui.painter().vline(
                        edge.center().x,
                        edge.y_range(),
                        egui::Stroke::new(2.0, theme::rule_strong()),
                    );
                }
                if grip.dragged() && grip.drag_delta().x != 0.0 {
                    resized = Some((c.clone(), (*w + grip.drag_delta().x).clamp(60.0, 900.0)));
                }
            }
        });
        if let Some((c, w)) = resized {
            let w = w.round() as u32;
            match v.widths.iter_mut().find(|(k, _)| *k == c) {
                Some(slot) => slot.1 = w,
                None => v.widths.push((c, w)),
            }
        }
        let (rule, _) =
            ui.allocate_exact_size(Vec2::new(ui.available_width(), 1.0), egui::Sense::hover());
        ui.painter().hline(
            rule.x_range(),
            rule.center().y,
            egui::Stroke::new(1.0, theme::rule()),
        );
        let mut lines: Vec<Line> = Vec::new();
        if eval.groups.is_empty() {
            lines.extend((0..eval.shown.len()).map(Line::Row));
        } else {
            for (g, (label, members)) in eval.groups.iter().enumerate() {
                lines.push(Line::Head(g));
                if !v.collapsed.contains(label) {
                    lines.extend(members.iter().map(|&p| Line::Row(p)));
                }
            }
        }
        let mut toggle: Option<String> = None;
        let body = (ui.available_height() - FOOTER_H - 4.0).max(row_h);
        egui::ScrollArea::vertical()
            .id_salt("properties_table_rows")
            .auto_shrink([false, false])
            .max_height(body)
            .show_rows(ui, row_h, lines.len(), |ui, range| {
                for at in range {
                    let band = egui::Rect::from_min_size(
                        ui.next_widget_position(),
                        Vec2::new(ui.available_width(), row_h),
                    );
                    let pos = match lines[at] {
                        Line::Head(g) => {
                            let (label, members) = &eval.groups[g];
                            let (rect, _) = ui.allocate_exact_size(
                                Vec2::new(ui.available_width(), row_h),
                                egui::Sense::hover(),
                            );
                            let folded = v.collapsed.contains(label);
                            if editors::group_header(ui, rect, label, members.len(), folded) {
                                toggle = Some(label.clone());
                            }
                            continue;
                        }
                        Line::Row(pos) => pos,
                    };
                    let row = &rows[eval.shown[pos]];
                    let note = &s.notes[row.index];
                    // Alternate shading, and a highlight under the pointer.
                    if ui.rect_contains_pointer(band) {
                        ui.painter().rect_filled(band, 4.0, theme::hover());
                    } else if at % 2 == 1 {
                        ui.painter().rect_filled(band, 0.0, theme::rail());
                    }
                    ui.horizontal(|ui| {
                        ui.set_height(row_h);
                        ui.add_space(14.0);
                        ui.spacing_mut().item_spacing.x = 0.0;
                        for (c, w) in all.iter().zip(&widths) {
                            match c.as_str() {
                                "note" => {
                                    let link = in_row(ui, row_h, *w, |ui| {
                                        ui.add(egui::Link::new(
                                            RichText::new(&note.title).size(14.0).color(blue()),
                                        ))
                                    });
                                    if link.clicked() {
                                        *open_note = Some(note.id.clone());
                                    }
                                }
                                "folder" | "tags" => {
                                    let text = if c == "folder" {
                                        note.path.rsplit_once('/').map_or("", |(f, _)| f).to_owned()
                                    } else {
                                        row.tags.clone()
                                    };
                                    in_row(ui, row_h, *w, |ui| {
                                        ui.add(
                                            egui::Label::new(
                                                RichText::new(text).size(13.0).color(muted()),
                                            )
                                            .truncate(),
                                        )
                                    });
                                }
                                c if bv::computed(c) => match eval.computed_value(pos, c) {
                                    Some(Ok(Value::Link { target, label })) => {
                                        let text = label.clone().unwrap_or_else(|| target.clone());
                                        let link = in_row(ui, row_h, *w, |ui| {
                                            ui.add(egui::Link::new(
                                                RichText::new(text).size(13.5).color(blue()),
                                            ))
                                        });
                                        if link.clicked() {
                                            match find_note(s, target) {
                                                Some(id) => *open_note = Some(id),
                                                None => {
                                                    self.notice = Some(format!(
                                                        "No note called {target} in this notebook."
                                                    ))
                                                }
                                            }
                                        }
                                    }
                                    Some(Ok(value)) => {
                                        in_row(ui, row_h, *w, |ui| {
                                            ui.add(
                                                egui::Label::new(
                                                    RichText::new(value.display())
                                                        .size(13.5)
                                                        .color(ink()),
                                                )
                                                .truncate(),
                                            )
                                        });
                                    }
                                    Some(Err(e)) => {
                                        let cell = in_row(ui, row_h, *w, |ui| {
                                            ui.add(
                                                egui::Label::new(
                                                    RichText::new(format!("Error: {e}"))
                                                        .size(12.5)
                                                        .color(red()),
                                                )
                                                .truncate(),
                                            )
                                        });
                                        cell.on_hover_text(e.as_str());
                                    }
                                    None => {
                                        in_row(ui, row_h, *w, |_| ());
                                    }
                                },
                                property => {
                                    let value =
                                        row.properties.get(property).cloned().unwrap_or_default();
                                    let editing_here = v
                                        .editing
                                        .as_ref()
                                        .is_some_and(|(id, p, _)| *id == note.id && p == property);
                                    if editing_here {
                                        let (_, _, typed) = v.editing.as_mut().unwrap();
                                        let field = in_row(ui, row_h, *w - 6.0, |ui| {
                                            ui.add(
                                                chrome::text_field(typed, property)
                                                    .desired_width(*w - 22.0)
                                                    .id_salt(("table_edit", &note.id, property)),
                                            )
                                        });
                                        field.request_focus();
                                        if ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                                            *save = Some((
                                                note.id.clone(),
                                                property.to_owned(),
                                                typed.clone(),
                                            ));
                                        } else if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                                            v.editing = None;
                                        }
                                        ui.add_space(6.0);
                                    } else {
                                        let cell = in_row(ui, row_h, *w, |ui| {
                                            ui.add(
                                                egui::Label::new(
                                                    RichText::new(&value).size(13.5).color(ink()),
                                                )
                                                .truncate()
                                                .sense(egui::Sense::click()),
                                            )
                                        });
                                        cell.widget_info(|| {
                                            egui::WidgetInfo::labeled(
                                                egui::WidgetType::TextEdit,
                                                true,
                                                format!("{} {property}", note.title),
                                            )
                                        });
                                        if cell.double_clicked() {
                                            v.editing = Some((
                                                note.id.clone(),
                                                property.to_owned(),
                                                value.clone(),
                                            ));
                                        }
                                        cell.on_hover_text("Double-click to edit");
                                    }
                                }
                            }
                        }
                    });
                }
                if eval.shown.is_empty() {
                    ui.add_space(20.0);
                    chrome::note(ui, "No notes match these filters.");
                }
            });
        if let Some(label) = toggle {
            if !v.collapsed.remove(&label) {
                v.collapsed.insert(label);
            }
        }
        // Column summaries.
        let (rule, _) =
            ui.allocate_exact_size(Vec2::new(ui.available_width(), 1.0), egui::Sense::hover());
        ui.painter().hline(
            rule.x_range(),
            rule.center().y,
            egui::Stroke::new(1.0, theme::rule()),
        );
        ui.horizontal(|ui| {
            ui.set_height(FOOTER_H - 2.0);
            ui.add_space(14.0);
            ui.spacing_mut().item_spacing.x = 0.0;
            for (c, w) in all.iter().zip(&widths) {
                in_cell(ui, *w, |ui| editors::summary_cell(ui, c, v, eval));
            }
        });
    }

    /// Write one property of one note, as a revision-checked save.
    pub(super) fn save_table_cell(
        &mut self,
        ctx: &egui::Context,
        id: &str,
        property: &str,
        value: &str,
    ) {
        let (Some(s), Some(vault)) = (self.snapshot.clone(), self.vault.clone()) else {
            return;
        };
        let Ok(note) = s.note(id) else {
            return;
        };
        if self.busy.is_some() {
            self.notice = Some("Wait for the current operation to finish.".into());
            return;
        }
        if self.buffers.get(id).is_some_and(EditBuffer::dirty) {
            self.notice = Some(format!("Save your writing in {} first.", note.title));
            return;
        }
        let mut rows: Vec<(String, String)> = crate::tags::front_matter(&note.text)
            .map(|(yaml, _)| reader::properties(yaml))
            .unwrap_or_default();
        match rows.iter_mut().find(|(k, _)| k == property) {
            Some(slot) => slot.1 = value.to_owned(),
            None => rows.push((property.to_owned(), value.to_owned())),
        }
        let text = super::properties::set_properties(&note.text, &rows);
        if text == note.text {
            return;
        }
        let (id, revision, title) = (id.to_owned(), note.revision.clone(), note.title.clone());
        self.job(ctx, "Saving property", move || {
            AppEvent::FileOp(super::file_ops::Outcome::Linked {
                result: vault
                    .save_and_snapshot(&id, &revision, &text)
                    .map(|(_, s)| s),
                title,
            })
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::graph::Note;

    fn snapshot(notes: &[(&str, &str)]) -> Snapshot {
        Snapshot::new(
            notes
                .iter()
                .enumerate()
                .map(|(i, (path, text))| Note::new(format!("n{i}"), (*path).into(), (*text).into()))
                .collect(),
        )
    }

    #[test]
    fn rows_filter_by_text_and_tag_and_sort_numbers_dates_and_blanks() {
        let s = snapshot(&[
            (
                "A.md",
                "---\npriority: 10\ndue: 2027-03-01\n---\n# Alpha\n\n#work\n",
            ),
            (
                "B.md",
                "---\npriority: 9\ndue: 2027-01-15\n---\n# Beta\n\n#work/q1\n",
            ),
            ("C.md", "---\ndue: 2026-12-31\n---\n# Gamma\n\n#home\n"),
            ("D.md", "# Delta\n"),
        ]);
        let ctx = egui::Context::default();
        let cache = rows(&ctx, &s);
        assert_eq!(cache.keys[0].0, "due");
        let titles = |v: &TableView| {
            visible(&s, &cache.rows, v)
                .into_iter()
                .map(|i| s.notes[cache.rows[i].index].title.clone())
                .collect::<Vec<_>>()
        };
        let mut v = TableView::default();
        assert_eq!(titles(&v), ["Alpha", "Beta", "Delta", "Gamma"]);
        // Numbers as numbers (9 before 10), blanks last either way.
        v.sort = Some(("priority".into(), false));
        assert_eq!(titles(&v), ["Beta", "Alpha", "Gamma", "Delta"]);
        v.sort = Some(("priority".into(), true));
        assert_eq!(&titles(&v)[..2], ["Alpha", "Beta"]);
        v.sort = Some(("due".into(), false));
        assert_eq!(titles(&v), ["Gamma", "Beta", "Alpha", "Delta"]);
        // A tag includes its nested tags; text matches values too.
        v.tag = Some("work".into());
        assert_eq!(titles(&v).len(), 2);
        v.tag = None;
        v.filter = "2026-12".into();
        assert_eq!(titles(&v), ["Gamma"]);
    }

    #[test]
    fn a_notes_first_picture_is_found_for_its_card() {
        assert_eq!(
            first_picture("# A\n\nSee [[Plan]] and ![[cover.png|200]] then ![x](b.jpg)"),
            Some(("cover.png".into(), true))
        );
        assert_eq!(
            first_picture("![[Other note]]\n![Photo](<img/a.png> \"t\")"),
            Some(("img/a.png".into(), false))
        );
        assert_eq!(
            first_picture("![remote](https://x.invalid/a.png) ![[n.md]]"),
            None
        );
        assert_eq!(first_picture("no pictures"), None);
    }
}
