//! Workflow slice: Bases follow-ups. A List layout (one line per note with
//! the chosen properties) and a Board layout (Kanban columns by the Group
//! by property; dragging a card to another column sets that property
//! through the table's guarded property edit); "New note from this view"
//! with the view's simple `=` filters as its properties; copying the table
//! as Markdown or tab-separated text and exporting CSV; `file.mtime`,
//! `file.ctime`, `file.size` (file metadata, read once per note revision)
//! and `file.backlinks`; and bases embedded in notes (`![[x.base]]` and
//! ```` ```base ```` blocks) drawn as live, read-only tables in Read view.
use super::super::table::{Row, TableView};
use super::super::workflow_view::{Act, Event};
use super::*;
use crate::bases::{expr::When, Filter, Join, Layout, Rule};
use std::collections::HashMap;
use std::path::Path;

/// Rows an embedded base shows, at most.
const EMBED_ROWS: usize = 50;
/// Cards a board column shows, at most.
const COLUMN_CARDS: usize = 200;
/// Board columns shown, at most.
const MAX_COLUMNS: usize = 30;
const COLUMN_W: f32 = 250.0;
const CARD_H: f32 = 64.0;
/// An embedded base file is read again after this long.
const EMBED_REREAD: f64 = 5.0;

/// A note file's times (seconds since 1970) and size, as of a revision.
#[derive(Clone, Debug, PartialEq)]
pub(in crate::desktop) struct FileMeta {
    pub revision: String,
    pub modified: Option<i64>,
    pub created: Option<i64>,
    pub size: u64,
}
pub(in crate::desktop) type FileInfo = HashMap<String, FileMeta>;

/// A date value for seconds since 1970 (local time).
pub(super) fn when(seconds: i64) -> expr::Value {
    let (date, (h, m)) = crate::dates::local_at(seconds);
    expr::Value::Date(When {
        days: expr::days_from_civil(i64::from(date.year), date.month, date.day),
        minutes: Some(h * 60 + m),
    })
}

/// Links to the notes that link to `id`.
pub(super) fn backlinks(s: &Snapshot, id: &str) -> expr::Value {
    let mut out: Vec<expr::Value> = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for c in s.neighbors(id, true).unwrap_or_default() {
        if out.len() >= expr::MAX_LIST {
            break;
        }
        if c.resolution != "resolved" || !seen.insert(c.source_id.clone()) {
            continue;
        }
        if let Ok(n) = s.note(&c.source_id) {
            out.push(expr::Value::Link {
                target: n.path.trim_end_matches(".md").to_owned(),
                label: Some(n.title.clone()),
            });
        }
    }
    expr::Value::List(out)
}

/// Whether a view needs file metadata (`file.mtime`, `file.ctime`, `file.size`).
pub(in crate::desktop) fn needs_file_info(v: &TableView, columns: &[String]) -> bool {
    let uses = |t: &str| t.contains("mtime") || t.contains("ctime") || t.contains("file.size");
    columns.iter().any(|c| uses(c))
        || v.formulas.iter().any(|(_, f)| uses(f))
        || uses(&format!(
            "{:?}{:?}{:?}{:?}",
            v.rules, v.sort, v.group, v.summaries
        ))
        || v.base
            .as_ref()
            .is_some_and(|b| uses(&format!("{:?}", b.loaded.base.filters)))
}

/// File metadata for every note, kept between calls: a note is looked at
/// again only when its revision changed. Called when a view is worked out,
/// never per frame.
pub(in crate::desktop) fn file_info(
    ctx: &egui::Context,
    root: &Path,
    s: &Snapshot,
) -> Arc<FileInfo> {
    let id = egui::Id::new("bases_file_info");
    let old: Option<(PathBuf, Arc<FileInfo>)> = ctx.data(|d| d.get_temp(id));
    let old = old.filter(|(r, _)| r == root).map(|(_, i)| i);
    let mut next: FileInfo = HashMap::with_capacity(s.notes.len());
    for n in &s.notes {
        if let Some(m) = old
            .as_ref()
            .and_then(|o| o.get(&n.id))
            .filter(|m| m.revision == n.revision)
        {
            next.insert(n.id.clone(), m.clone());
            continue;
        }
        let meta = std::fs::symlink_metadata(root.join(&n.path)).ok();
        let secs = |t: std::io::Result<std::time::SystemTime>| {
            t.ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|d| d.as_secs() as i64)
        };
        next.insert(
            n.id.clone(),
            FileMeta {
                revision: n.revision.clone(),
                modified: meta.as_ref().and_then(|m| secs(m.modified())),
                created: meta.as_ref().and_then(|m| secs(m.created())),
                size: meta.as_ref().map_or(n.text.len() as u64, |m| m.len()),
            },
        );
    }
    let next = Arc::new(next);
    ctx.data_mut(|d| d.insert_temp(id, (root.to_path_buf(), next.clone())));
    next
}

// ---------------------------------------------------------------- sharing

/// A cell as text, as the table shows it.
fn cell_text(s: &Snapshot, rows: &[Row], eval: &Eval, pos: usize, column: &str) -> String {
    let row = &rows[eval.shown[pos]];
    match column {
        "note" => s.notes[row.index].title.clone(),
        c if computed(c) => match eval.computed_value(pos, c) {
            Some(Ok(v)) => v.display(),
            Some(Err(e)) => format!("Error: {e}"),
            None => String::new(),
        },
        c => row.properties.get(c).cloned().unwrap_or_default(),
    }
}

/// The shown rows as text: a header (the note, then the columns) and rows.
pub(in crate::desktop) fn table_strings(
    s: &Snapshot,
    rows: &[Row],
    eval: &Eval,
    columns: &[String],
    label_of: &dyn Fn(&str) -> String,
) -> (Vec<String>, Vec<Vec<String>>) {
    let all: Vec<String> = std::iter::once("note".to_owned())
        .chain(columns.iter().cloned())
        .collect();
    let header = all.iter().map(|c| label_of(c)).collect();
    let body = (0..eval.shown.len())
        .map(|pos| {
            all.iter()
                .map(|c| cell_text(s, rows, eval, pos, c))
                .collect()
        })
        .collect();
    (header, body)
}

/// Properties a new note needs to show in a view: the simple `=`
/// conditions (and tags) the base and the view require, and a folder.
pub(in crate::desktop) fn required(
    filters: &[&Filter],
) -> (Vec<(String, String)>, Vec<String>, Option<String>) {
    fn walk(
        f: &Filter,
        props: &mut Vec<(String, String)>,
        tags: &mut Vec<String>,
        folder: &mut Option<String>,
    ) {
        match f {
            Filter::Group(Join::All, items) => {
                for i in items {
                    walk(i, props, tags, folder);
                }
            }
            Filter::Group(_, _) => {}
            Filter::Rule(Rule::Property { name, op, value })
                if *op == crate::bases::Op::Eq
                    && !value.trim().is_empty()
                    && !name.contains('.')
                    && !matches!(name.as_str(), "note" | "folder" | "tags") =>
            {
                if !props.iter().any(|(k, _)| k == name) {
                    props.push((name.clone(), value.trim().to_owned()));
                }
            }
            Filter::Rule(Rule::HasTag(t)) => {
                let t = t.trim().trim_start_matches('#').to_owned();
                if !t.is_empty() && !tags.contains(&t) {
                    tags.push(t);
                }
            }
            Filter::Rule(Rule::InFolder(f)) => {
                let f = f.trim().trim_matches('/').to_owned();
                if folder.is_none() && !f.is_empty() {
                    *folder = Some(f);
                }
            }
            Filter::Rule(_) => {}
        }
    }
    let (mut props, mut tags, mut folder) = (Vec::new(), Vec::new(), None);
    for f in filters {
        walk(f, &mut props, &mut tags, &mut folder);
    }
    (props, tags, folder)
}

// ---------------------------------------------------------------- layouts

/// The List layout: a line per note, its title then the columns' values.
pub(in crate::desktop) fn list_body(
    ui: &mut egui::Ui,
    s: &Snapshot,
    rows: &[Row],
    eval: &Eval,
    columns: &[String],
    label_of: &dyn Fn(&str) -> String,
) -> Option<String> {
    let mut open = None;
    let line_h = 34.0;
    egui::ScrollArea::vertical()
        .id_salt("bases_list")
        .auto_shrink([false, false])
        .show_rows(ui, line_h, eval.shown.len(), |ui, range| {
            for pos in range {
                let note = &s.notes[rows[eval.shown[pos]].index];
                ui.horizontal(|ui| {
                    ui.set_height(line_h);
                    ui.add_space(14.0);
                    let link = ui.add(egui::Link::new(
                        RichText::new(&note.title).size(14.5).color(blue()),
                    ));
                    link.widget_info(|| {
                        egui::WidgetInfo::labeled(
                            egui::WidgetType::Link,
                            true,
                            format!("List item {}", note.title),
                        )
                    });
                    if link.clicked() {
                        open = Some(note.id.clone());
                    }
                    let parts: Vec<String> = columns
                        .iter()
                        .filter_map(|c| {
                            let v = cell_text(s, rows, eval, pos, c);
                            (!v.trim().is_empty()).then(|| format!("{}: {v}", label_of(c)))
                        })
                        .collect();
                    if !parts.is_empty() {
                        ui.add_space(10.0);
                        ui.add(
                            egui::Label::new(
                                RichText::new(parts.join("  ·  ")).size(13.0).color(muted()),
                            )
                            .truncate(),
                        );
                    }
                });
            }
            if eval.shown.is_empty() {
                ui.add_space(20.0);
                chrome::note(ui, "No notes match these filters.");
            }
        });
    open
}

/// What the Board layout asks for.
#[derive(Default)]
pub(in crate::desktop) struct BoardOutcome {
    pub open: Option<String>,
    /// (note id, property, new value): a card dropped in another column.
    pub moved: Option<(String, String, String)>,
}

/// The Board layout: a column per value of the Group by property, a card
/// per note. Drag a card to another column to give it that value.
pub(in crate::desktop) fn board_body(
    ui: &mut egui::Ui,
    s: &Snapshot,
    rows: &[Row],
    eval: &Eval,
    v: &mut TableView,
    columns: &[String],
    label_of: &dyn Fn(&str) -> String,
) -> BoardOutcome {
    let mut out = BoardOutcome::default();
    let Some((property, _)) = v.group.clone() else {
        ui.add_space(20.0);
        ui.horizontal(|ui| {
            ui.add_space(14.0);
            chrome::note(
                ui,
                "Choose a property under Group by: each of its values becomes a column.",
            );
        });
        return out;
    };
    let editable = !computed(&property) && !matches!(property.as_str(), "folder" | "tags");
    let ctx = ui.ctx().clone();
    let pointer = ctx.input(|i| i.pointer.latest_pos());
    let released = ctx.input(|i| i.pointer.any_released());
    let props: Vec<&String> = columns.iter().filter(|c| **c != property).take(3).collect();
    let mut column_rects: Vec<(String, egui::Rect)> = Vec::new();
    let mut started: Option<(String, String)> = None;
    egui::ScrollArea::horizontal()
        .id_salt("bases_board")
        .drag_to_scroll(false)
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.horizontal_top(|ui| {
                ui.add_space(14.0);
                for (label, members) in eval.groups.iter().take(MAX_COLUMNS) {
                    let height = ui.available_height().max(120.0);
                    let (rect, _) =
                        ui.allocate_exact_size(Vec2::new(COLUMN_W, height), egui::Sense::hover());
                    let hot = v.board_drag.is_some() && pointer.is_some_and(|p| rect.contains(p));
                    ui.painter().rect_filled(
                        rect,
                        8.0,
                        if hot {
                            theme::selected()
                        } else {
                            theme::rail()
                        },
                    );
                    column_rects.push((label.clone(), rect));
                    let head = egui::Rect::from_min_size(rect.min, Vec2::new(COLUMN_W, 30.0));
                    let name = format!(
                        "Column {label}, {} {}",
                        members.len(),
                        if members.len() == 1 { "note" } else { "notes" }
                    );
                    // Clickable only so assistive technology lists the column.
                    let h = ui.interact(
                        head,
                        ui.id().with(("board_column", label)),
                        egui::Sense::click(),
                    );
                    h.widget_info(|| {
                        egui::WidgetInfo::labeled(egui::WidgetType::Other, true, name.clone())
                    });
                    ui.painter().text(
                        head.left_center() + Vec2::new(12.0, 0.0),
                        egui::Align2::LEFT_CENTER,
                        format!("{label}  {}", members.len()),
                        egui::FontId::proportional(13.5),
                        ink(),
                    );
                    let mut y = head.bottom() + 4.0;
                    for &pos in members.iter().take(COLUMN_CARDS) {
                        let card = egui::Rect::from_min_size(
                            egui::pos2(rect.left() + 8.0, y),
                            Vec2::new(COLUMN_W - 16.0, CARD_H),
                        );
                        y += CARD_H + 6.0;
                        if card.bottom() > rect.bottom() {
                            break;
                        }
                        let note = &s.notes[rows[eval.shown[pos]].index];
                        let r = ui.interact(
                            card,
                            ui.id().with(("board_card", &note.id)),
                            egui::Sense::click_and_drag(),
                        );
                        r.widget_info(|| {
                            egui::WidgetInfo::labeled(
                                egui::WidgetType::Button,
                                true,
                                format!("Board card {}", note.title),
                            )
                        });
                        let dragging = v.board_drag.as_ref().is_some_and(|(id, _)| *id == note.id);
                        let painter = ui.painter();
                        painter.rect(
                            card,
                            6.0,
                            if dragging {
                                theme::hover()
                            } else {
                                theme::surface()
                            },
                            egui::Stroke::new(1.0, theme::rule_strong()),
                            egui::StrokeKind::Inside,
                        );
                        let clip = painter.with_clip_rect(card.shrink(8.0));
                        clip.text(
                            card.left_top() + Vec2::new(10.0, 9.0),
                            egui::Align2::LEFT_TOP,
                            &note.title,
                            egui::FontId::proportional(14.0),
                            ink(),
                        );
                        let detail: Vec<String> = props
                            .iter()
                            .filter_map(|c| {
                                let t = cell_text(s, rows, eval, pos, c);
                                (!t.trim().is_empty()).then(|| format!("{}: {t}", label_of(c)))
                            })
                            .collect();
                        clip.text(
                            card.left_top() + Vec2::new(10.0, 32.0),
                            egui::Align2::LEFT_TOP,
                            detail.join(" · "),
                            egui::FontId::proportional(12.0),
                            muted(),
                        );
                        if r.drag_started() && editable {
                            started = Some((note.id.clone(), label.clone()));
                        }
                        if r.clicked() {
                            out.open = Some(note.id.clone());
                        }
                    }
                    if members.len() > COLUMN_CARDS {
                        ui.painter().text(
                            egui::pos2(rect.left() + 12.0, rect.bottom() - 16.0),
                            egui::Align2::LEFT_CENTER,
                            format!("{} more", members.len() - COLUMN_CARDS),
                            egui::FontId::proportional(12.0),
                            muted(),
                        );
                    }
                    ui.add_space(10.0);
                }
            });
        });
    if eval.groups.len() > MAX_COLUMNS {
        chrome::note(ui, &format!("Showing the first {MAX_COLUMNS} columns."));
    }
    if let Some(s) = started {
        v.board_drag = Some(s);
    }
    if let Some((id, from)) = v.board_drag.clone() {
        if let Some(p) = pointer {
            ui.painter().circle_filled(p, 5.0, blue());
        }
        if released || !ctx.input(|i| i.pointer.any_down()) {
            v.board_drag = None;
            let target = pointer.and_then(|p| {
                column_rects
                    .iter()
                    .find(|(_, r)| r.contains(p))
                    .map(|(l, _)| l.clone())
            });
            if let Some(to) = target.filter(|to| *to != from) {
                let value = if to == "No value" { String::new() } else { to };
                out.moved = Some((id, property.clone(), value));
            }
        }
    }
    if !editable && eval.groups.len() > 1 {
        chrome::note(
            ui,
            "Cards move between columns only when the columns are a property.",
        );
    }
    out
}

// ---------------------------------------------------------------- embeds

/// Where an embedded base comes from.
pub(in crate::desktop) enum Embedded {
    /// `![[x.base]]` (and an optional `#View`).
    File(String, Option<String>),
    /// A ```` ```base ```` block's text.
    Code(String),
}

type EmbedEval = (u64, Arc<Eval>, Vec<String>, String, usize);

impl NoteLabApp {
    /// A base embedded in a note, drawn as a read-only table (at most
    /// `EMBED_ROWS` rows). Its file is read again every few seconds; the
    /// rows are worked out again only when the notes or the file change.
    /// Returns a note to open when a title was clicked.
    pub(in crate::desktop) fn base_embed(
        &self,
        ui: &mut egui::Ui,
        source: Embedded,
    ) -> Option<String> {
        let ctx = ui.ctx().clone();
        let s = self.snapshot.clone()?;
        let now = ctx.input(|i| i.time);
        let (key, text, title, view_name) = match &source {
            Embedded::Code(text) => (
                "code".to_owned(),
                Ok(text.clone()),
                "Embedded base".to_owned(),
                None,
            ),
            Embedded::File(path, view) => {
                let found = self.resolve_base(&ctx, path);
                let id = egui::Id::new(("base_embed_file", path));
                let cached: Option<(f64, Result<String, String>)> = ctx.data(|d| d.get_temp(id));
                let text = match (cached, &found, &self.vault) {
                    (Some((at, t)), _, _) if now - at < EMBED_REREAD => t,
                    (cached, Some(real), Some(v)) => match v.read_base(real) {
                        Ok((t, _)) => {
                            ctx.data_mut(|d| {
                                d.insert_temp(id, (now, Ok::<String, String>(t.clone())))
                            });
                            Ok(t)
                        }
                        // Held by this app's own work: keep what was read.
                        Err(crate::Error::Busy) => {
                            cached.map_or(Err("Reading…".to_owned()), |c| c.1)
                        }
                        Err(e) => {
                            let e = e.to_string();
                            ctx.data_mut(|d| {
                                d.insert_temp(id, (now, Err::<String, String>(e.clone())))
                            });
                            Err(e)
                        }
                    },
                    _ => Err(format!("No base called {path} in this notebook")),
                };
                let name = path
                    .rsplit('/')
                    .next()
                    .unwrap_or(path)
                    .trim_end_matches(".base")
                    .to_owned();
                (path.clone(), text, name, view.clone())
            }
        };
        let frame = egui::Frame::NONE
            .fill(theme::rail())
            .stroke(egui::Stroke::new(1.0, theme::rule()))
            .corner_radius(8)
            .inner_margin(egui::Margin::same(12));
        let mut open = None;
        frame.show(ui, |ui| {
            ui.set_width(ui.available_width());
            let text = match text {
                Ok(t) => t,
                Err(e) => {
                    ui.label(
                        RichText::new(format!("{title}: {e}"))
                            .size(13.5)
                            .color(muted()),
                    );
                    return;
                }
            };
            let root = self.vault.as_ref().map(|v| v.root().to_path_buf());
            let Some((eval, columns, view, matched)) =
                embed_eval(&ctx, &s, &key, &text, view_name.as_deref(), root.as_deref())
            else {
                ui.label(
                    RichText::new(format!("{title}: this base could not be read."))
                        .size(13.5)
                        .color(muted()),
                );
                return;
            };
            let rows = super::super::table::rows(&ctx, &s).rows;
            let caption = format!(
                "{title} · {view} · {} {}",
                matched,
                if matched == 1 { "note" } else { "notes" }
            );
            let head = ui.label(RichText::new(caption).size(13.0).color(muted()));
            head.widget_info(|| {
                egui::WidgetInfo::labeled(
                    egui::WidgetType::Other,
                    true,
                    format!("Embedded base {title}"),
                )
            });
            ui.add_space(6.0);
            let label_of = |c: &str| -> String {
                match c {
                    "note" => "Note".to_owned(),
                    c => c.strip_prefix("formula.").unwrap_or(c).to_owned(),
                }
            };
            let width = ui.available_width();
            let cols = 1 + columns.len();
            let w = (width / cols as f32).max(80.0);
            egui::Grid::new(("base_embed_grid", &key, &view))
                .num_columns(cols)
                .min_col_width(w.min(220.0))
                .striped(true)
                .show(ui, |ui| {
                    ui.label(RichText::new("Note").size(12.5).color(muted()));
                    for c in &columns {
                        ui.label(RichText::new(label_of(c)).size(12.5).color(muted()));
                    }
                    ui.end_row();
                    for pos in 0..eval.shown.len().min(EMBED_ROWS) {
                        let note = &s.notes[rows[eval.shown[pos]].index];
                        let link = ui.add(egui::Link::new(
                            RichText::new(&note.title).size(13.5).color(blue()),
                        ));
                        if link.clicked() {
                            open = Some(note.id.clone());
                        }
                        for c in &columns {
                            ui.add(
                                egui::Label::new(
                                    RichText::new(cell_text(&s, &rows, &eval, pos, c))
                                        .size(13.0)
                                        .color(ink()),
                                )
                                .truncate(),
                            );
                        }
                        ui.end_row();
                    }
                });
            if eval.shown.len() > EMBED_ROWS {
                chrome::note(
                    ui,
                    &format!("{} more in the base.", eval.shown.len() - EMBED_ROWS),
                );
            }
            if eval.shown.is_empty() {
                chrome::note(ui, "No notes match this view.");
            }
        });
        ui.add_space(10.0);
        open
    }

    /// The notebook path of a base named in an embed (by path or file name).
    fn resolve_base(&self, ctx: &egui::Context, name: &str) -> Option<String> {
        let v = self.vault.as_ref()?;
        let now = ctx.input(|i| i.time);
        let id = egui::Id::new("base_embed_list");
        let cached: Option<(PathBuf, f64, Vec<String>)> = ctx.data(|d| d.get_temp(id));
        let list = match cached {
            Some((root, at, list)) if root == v.root() && now - at < EMBED_REREAD => list,
            cached => match v.bases() {
                Ok(list) => {
                    ctx.data_mut(|d| {
                        d.insert_temp(id, (v.root().to_path_buf(), now, list.clone()))
                    });
                    list
                }
                // Busy (this app's own work holds the notebook): keep what was listed.
                Err(_) => cached
                    .filter(|(root, _, _)| root == v.root())
                    .map(|(_, _, list)| list)
                    .unwrap_or_default(),
            },
        };
        let want = name.trim_start_matches('/').to_lowercase();
        list.iter()
            .find(|p| p.to_lowercase() == want)
            .or_else(|| {
                list.iter().find(|p| {
                    p.rsplit('/').next().map(str::to_lowercase).as_deref() == Some(want.as_str())
                })
            })
            .cloned()
    }

    // ------------------------------------------------------------ palette

    pub(in crate::desktop) fn base_more_entries(
        &mut self,
        ctx: &egui::Context,
    ) -> Vec<palette::Entry> {
        if !super::super::table::is_open(ctx) {
            return Vec::new();
        }
        let busy = self
            .busy
            .is_some()
            .then_some("Wait for the current operation to finish");
        let entry = |act, title: &str, unavailable| palette::Entry {
            command: palette::Command::Workflow(act),
            title: title.to_owned(),
            shortcut: "",
            unavailable,
        };
        vec![
            entry(Act::BaseNewNote, "New note from this view…", busy),
            entry(Act::BaseCopy(true), "Copy table as Markdown", None),
            entry(
                Act::BaseCopy(false),
                "Copy table as tab-separated text",
                None,
            ),
            entry(Act::BaseCsv, "Export table as CSV", busy),
        ]
    }

    /// The table as it shows now: header and rows as text.
    fn current_table(
        &mut self,
        ctx: &egui::Context,
    ) -> Option<(String, Vec<String>, Vec<Vec<String>>)> {
        let s = self.snapshot.clone()?;
        let v = super::super::table::view(ctx);
        if !v.open {
            return None;
        }
        let cache = super::super::table::rows(ctx, &s);
        let columns = super::super::table::columns_of(&v, &cache);
        let root = self.vault.as_ref().map(|v| v.root().to_path_buf());
        let eval = evaluate(ctx, &s, &cache.rows, &v, &columns, root.as_deref());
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
                c => c.strip_prefix("formula.").unwrap_or(c).to_owned(),
            }
        };
        let (header, body) = table_strings(&s, &cache.rows, &eval, &columns, &label_of);
        let name = v
            .base
            .as_ref()
            .map_or_else(|| "Properties table".to_owned(), OpenBase::name);
        Some((name, header, body))
    }

    pub(in crate::desktop) fn run_base_act(&mut self, ctx: &egui::Context, act: Act) {
        match act {
            Act::BaseNewNote => self.start_base_note(ctx),
            Act::BaseCopy(markdown) => {
                if let Some((_, header, body)) = self.current_table(ctx) {
                    let text = if markdown {
                        crate::workflow::to_markdown_table(&header, &body)
                    } else {
                        crate::workflow::to_tsv(&header, &body)
                    };
                    ctx.copy_text(text);
                    self.notice = Some(format!(
                        "Copied {} {} as {}.",
                        body.len(),
                        if body.len() == 1 { "row" } else { "rows" },
                        if markdown {
                            "a Markdown table"
                        } else {
                            "tab-separated text"
                        }
                    ));
                }
            }
            Act::BaseCsv => {
                let Some(vault) = self.vault.clone() else {
                    return;
                };
                if self.busy.is_some() {
                    self.notice = Some("Wait for the current operation to finish.".into());
                    return;
                }
                if let Some((name, header, body)) = self.current_table(ctx) {
                    let csv = crate::workflow::to_csv(&header, &body);
                    let folder = self.notebook_settings.attachments_folder();
                    let file = format!("{name}.csv");
                    let what = format!("the table {name}");
                    self.job(ctx, "Exporting the table", move || {
                        AppEvent::Workflow(Event::Exported {
                            what,
                            result: vault.add_attachment_bytes(&file, csv.as_bytes(), &folder),
                        })
                    });
                }
            }
            _ => {}
        }
    }

    // ------------------------------------------------------------ new note

    fn start_base_note(&mut self, ctx: &egui::Context) {
        let v = super::super::table::view(ctx);
        if !v.open {
            return;
        }
        let base_filters = v
            .base
            .as_ref()
            .map(|b| b.loaded.base.filters.clone())
            .unwrap_or_default();
        let (_, _, folder) = required(&[&base_filters, &v.rules]);
        let folder =
            folder.unwrap_or_else(|| self.new_note_folder().trim_end_matches('/').to_owned());
        ctx.data_mut(|d| {
            d.insert_temp(
                new_key(),
                Some(NewItem {
                    name: String::new(),
                    folder,
                    template: None,
                    focus: true,
                    error: None,
                }),
            )
        });
    }

    /// The "New note from this view" dialog.
    pub(in crate::desktop) fn base_new_note_dialog(&mut self, ctx: &egui::Context) {
        let Some(mut item) = ctx
            .data(|d| d.get_temp::<Option<NewItem>>(new_key()))
            .flatten()
        else {
            return;
        };
        let v = super::super::table::view(ctx);
        let Some(s) = self.snapshot.clone().filter(|_| v.open) else {
            ctx.data_mut(|d| d.insert_temp(new_key(), None::<NewItem>));
            return;
        };
        let base_filters = v
            .base
            .as_ref()
            .map(|b| b.loaded.base.filters.clone())
            .unwrap_or_default();
        let (props, tags, _) = required(&[&base_filters, &v.rules]);
        let templates =
            super::super::daily::templates(&s.notes, &self.notebook_settings.templates_folder());
        let mut open = true;
        let mut create = false;
        chrome::dialog(
            ctx,
            "base_new_note_window",
            "New note from this view",
            460.0,
            chrome::Place::Centre,
            Some(&mut open),
            |ui| {
                let caption = chrome::field_label(ui, "New note name");
                let field = ui
                    .add(chrome::text_field(&mut item.name, "Name").id_salt("base_new_note_name"))
                    .labelled_by(caption.id);
                if item.focus {
                    field.request_focus();
                    item.focus = false;
                }
                if field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                    create = true;
                }
                ui.add_space(6.0);
                let caption = chrome::field_label(ui, "Folder");
                ui.add(
                    chrome::text_field(&mut item.folder, "The notebook folder")
                        .id_salt("base_new_note_folder"),
                )
                .labelled_by(caption.id);
                ui.add_space(6.0);
                egui::ComboBox::from_id_salt("base_new_note_template")
                    .selected_text(
                        item.template
                            .and_then(|i| s.notes.get(i))
                            .map_or("No template".to_owned(), |n| {
                                format!("Template: {}", n.title)
                            }),
                    )
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut item.template, None, "No template");
                        for &i in templates.iter().take(100) {
                            ui.selectable_value(&mut item.template, Some(i), &s.notes[i].title);
                        }
                    });
                ui.add_space(8.0);
                let mut set: Vec<String> = props.iter().map(|(k, v)| format!("{k}: {v}")).collect();
                if !tags.is_empty() {
                    set.push(format!("tags: {}", tags.join(", ")));
                }
                chrome::note(
                    ui,
                    &if set.is_empty() {
                        "This view asks for no properties; the note may not show in it.".to_owned()
                    } else {
                        format!("It starts with {} so this view shows it.", set.join(" · "))
                    },
                );
                if let Some(e) = &item.error {
                    ui.label(RichText::new(e).size(13.0).color(red()));
                }
                chrome::footer(ui, |ui| {
                    create |= ui
                        .add_enabled(
                            self.busy.is_none() && !item.name.trim().is_empty(),
                            chrome::Action::new("Create note").role(chrome::Role::Primary),
                        )
                        .clicked();
                });
            },
        );
        if !open || ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            ctx.data_mut(|d| d.insert_temp(new_key(), None::<NewItem>));
            return;
        }
        if create && !item.name.trim().is_empty() {
            match self.create_base_note(ctx, &s, &item, &props, &tags) {
                Ok(()) => {
                    ctx.data_mut(|d| d.insert_temp(new_key(), None::<NewItem>));
                    return;
                }
                Err(e) => item.error = Some(e),
            }
        }
        ctx.data_mut(|d| d.insert_temp(new_key(), Some(item)));
    }

    fn create_base_note(
        &mut self,
        ctx: &egui::Context,
        s: &Snapshot,
        item: &NewItem,
        props: &[(String, String)],
        tags: &[String],
    ) -> Result<(), String> {
        let Some(vault) = self.vault.clone() else {
            return Err("Open a notebook first.".into());
        };
        if self.busy.is_some() {
            return Err("Wait for the current operation to finish.".into());
        }
        let folder = crate::settings::clean_folder(&item.folder).map_err(|e| e.to_string())?;
        let name = crate::workflow::note_name(item.name.trim());
        let path = if folder.is_empty() {
            format!("{name}.md")
        } else {
            format!("{folder}/{name}.md")
        };
        if s.notes.iter().any(|n| n.path.eq_ignore_ascii_case(&path)) {
            return Err(format!("A note already uses {path}."));
        }
        let mut rows: Vec<(String, String)> = props.to_vec();
        if !tags.is_empty() {
            rows.push(("tags".into(), tags.join(", ")));
        }
        let (date, time) = crate::dates::now();
        let formats = self.notebook_settings.formats();
        let mut body = format!("# {name}\n\n");
        let mut template_yaml = None;
        if let Some(t) = item.template.and_then(|i| s.notes.get(i)) {
            let filled = crate::workflow::fill_template(
                &t.text,
                &name,
                date,
                time,
                &formats.date,
                &formats.time,
            );
            let (yaml, rest) = crate::workflow::split_front_matter(&filled);
            template_yaml = yaml.map(str::to_owned);
            body = rest.to_owned();
        }
        let mut text = super::super::properties::set_properties(&body, &rows);
        if let Some(yaml) = template_yaml {
            text = crate::workflow::merge_properties(&text, &yaml).0;
        }
        self.job(ctx, "Making a note from the view", move || {
            let result = (|| {
                if !folder.is_empty() {
                    vault.make_folders(&folder)?;
                }
                let note = vault.create(&path, &text)?;
                Ok((note, vault.snapshot()?))
            })();
            AppEvent::Workflow(Event::BaseNote { result })
        });
        Ok(())
    }
}

fn new_key() -> egui::Id {
    egui::Id::new("base_new_note")
}

#[derive(Clone)]
struct NewItem {
    name: String,
    folder: String,
    template: Option<usize>,
    focus: bool,
    error: Option<String>,
}

/// An embedded base worked out: its rows, columns, view name and count.
fn embed_eval(
    ctx: &egui::Context,
    s: &Snapshot,
    key: &str,
    text: &str,
    view: Option<&str>,
    root: Option<&Path>,
) -> Option<(Arc<Eval>, Vec<String>, String, usize)> {
    use std::hash::{Hash, Hasher};
    let clock = expr::clock();
    let mut h = std::collections::hash_map::DefaultHasher::new();
    (text, view, &s.graph_revision, clock.days).hash(&mut h);
    let hash = h.finish();
    let id = egui::Id::new(("base_embed_eval", key, view));
    if let Some((k, e, cols, name, matched)) = ctx.data(|d| d.get_temp::<EmbedEval>(id)) {
        if k == hash {
            return Some((e, cols, name, matched));
        }
    }
    let loaded = crate::bases::read(text).ok()?;
    let chosen = view
        .and_then(|name| {
            loaded
                .base
                .views
                .iter()
                .find(|v| v.name.eq_ignore_ascii_case(name))
        })
        .or(loaded.base.views.first())
        .cloned()
        .unwrap_or_else(|| crate::bases::starter("All notes").views.remove(0));
    let mut tv = TableView::default();
    apply(&mut tv, &chosen, &loaded.base.formulas);
    tv.rules = Filter::Group(
        Join::All,
        vec![loaded.base.filters.clone(), chosen.filters.clone()],
    );
    if tv.layout != Layout::Table {
        tv.group = None;
    }
    let cache = super::super::table::rows(ctx, s);
    let columns = super::super::table::columns_of(&tv, &cache);
    let info = root
        .filter(|_| needs_file_info(&tv, &columns))
        .map(|root| file_info(ctx, root, s));
    let eval = Arc::new(work_with(
        s,
        &cache.rows,
        &tv,
        &columns,
        clock,
        info.as_deref(),
    ));
    let matched = eval.matched;
    ctx.data_mut(|d| {
        d.insert_temp(
            id,
            (
                hash,
                eval.clone(),
                columns.clone(),
                chosen.name.clone(),
                matched,
            ),
        )
    });
    Some((eval, columns, chosen.name, matched))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bases::Op;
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
    fn kanban_columns_group_by_a_property_and_a_moved_card_changes_it() {
        let s = snapshot(&[
            ("A.md", "---\nstatus: open\n---\n# Alpha\n"),
            ("B.md", "---\nstatus: done\n---\n# Beta\n"),
            ("C.md", "---\nstatus: open\n---\n# Gamma\n"),
            ("D.md", "# Delta\n"),
        ]);
        let ctx = egui::Context::default();
        let rows = super::super::super::table::rows_for_tests(&ctx, &s);
        let v = TableView {
            layout: Layout::Board,
            group: Some(("status".into(), false)),
            ..Default::default()
        };
        let e = work(&s, &rows, &v, &[], expr::clock());
        let columns: Vec<(String, Vec<String>)> = e
            .groups
            .iter()
            .map(|(l, m)| {
                (
                    l.clone(),
                    m.iter()
                        .map(|&p| s.notes[rows[e.shown[p]].index].title.clone())
                        .collect(),
                )
            })
            .collect();
        assert_eq!(
            columns,
            [
                ("done".to_owned(), vec!["Beta".to_owned()]),
                (
                    "open".to_owned(),
                    vec!["Alpha".to_owned(), "Gamma".to_owned()]
                ),
                ("No value".to_owned(), vec!["Delta".to_owned()]),
            ]
        );
        // Moving Alpha to "done" rewrites only its status line.
        let moved = super::super::super::properties::set_properties(
            &s.notes[0].text,
            &[("status".into(), "done".into())],
        );
        assert_eq!(moved, "---\nstatus: done\n---\n# Alpha\n");
        // A view's `=` conditions, tags and folder make a new note fit it.
        let view = Filter::Group(
            Join::All,
            vec![
                Filter::Rule(Rule::Property {
                    name: "status".into(),
                    op: Op::Eq,
                    value: "open".into(),
                }),
                Filter::Rule(Rule::Property {
                    name: "price".into(),
                    op: Op::Gt,
                    value: "3".into(),
                }),
                Filter::Rule(Rule::HasTag("#work".into())),
                Filter::Group(
                    Join::Any,
                    vec![Filter::Rule(Rule::Property {
                        name: "kind".into(),
                        op: Op::Eq,
                        value: "x".into(),
                    })],
                ),
            ],
        );
        let base = Filter::Group(
            Join::All,
            vec![
                Filter::Rule(Rule::InFolder("Projects/".into())),
                Filter::Rule(Rule::Property {
                    name: "formula.total".into(),
                    op: Op::Eq,
                    value: "3".into(),
                }),
            ],
        );
        let (props, tags, folder) = required(&[&base, &view]);
        assert_eq!(props, [("status".to_owned(), "open".to_owned())]);
        assert_eq!(tags, ["work"]);
        assert_eq!(folder.as_deref(), Some("Projects"));
    }

    #[test]
    fn list_and_board_views_row_height_and_widths_round_trip_in_base_files() {
        let text = "views:\n  - type: board\n    name: Flow\n    order:\n      - file.name\n    groupBy:\n      property: note.status\n      direction: ASC\n    rowHeight: tall\n    columnSize:\n      note.status: 140\n  - type: list\n    name: Plain\n    order:\n      - file.name\n";
        let loaded = crate::bases::read(text).unwrap();
        assert!(loaded.problems.is_empty(), "{:?}", loaded.problems);
        let flow = &loaded.base.views[0];
        assert_eq!(flow.layout, Layout::Board);
        assert_eq!(flow.row_height.as_deref(), Some("tall"));
        assert_eq!(flow.widths, [("status".to_owned(), 140)]);
        assert_eq!(loaded.base.views[1].layout, Layout::List);
        // Unchanged views write back as they were.
        assert_eq!(crate::bases::write(&loaded.doc, &loaded.base), text);
        let mut base = loaded.base.clone();
        base.views[0].widths = vec![("status".into(), 220), ("formula.total".into(), 90)];
        base.views[0].row_height = None;
        base.views[1].layout = Layout::Board;
        let written = crate::bases::write(&loaded.doc, &base);
        let again = crate::bases::read(&written).unwrap();
        assert_eq!(again.base.views[0].widths, base.views[0].widths);
        assert_eq!(again.base.views[0].row_height, None);
        assert_eq!(again.base.views[1].layout, Layout::Board);
        assert!(written.contains("formula.total: 90") && !written.contains("rowHeight"));
    }

    #[test]
    fn file_times_sizes_and_backlinks_are_properties() {
        let s = snapshot(&[
            ("A.md", "# Alpha\n\nSee [[Beta]].\n"),
            ("Beta.md", "# Beta\n"),
            ("C.md", "# Gamma\n\n[[Beta]] and [[Beta]]\n"),
        ]);
        let ctx = egui::Context::default();
        let rows = super::super::super::table::rows_for_tests(&ctx, &s);
        let mut info = FileInfo::new();
        info.insert(
            "n1".into(),
            FileMeta {
                revision: s.notes[1].revision.clone(),
                modified: Some(86_400 * 3 + 7200),
                created: Some(86_400),
                size: 4321,
            },
        );
        let v = TableView {
            sort: Some(("file.mtime".into(), true)),
            ..Default::default()
        };
        let cols = vec![
            "file.mtime".to_owned(),
            "file.size".to_owned(),
            "file.backlinks".to_owned(),
            "file.ctime".to_owned(),
        ];
        assert!(needs_file_info(&v, &cols));
        assert!(!needs_file_info(
            &TableView::default(),
            &["status".to_owned()]
        ));
        let e = work_with(&s, &rows, &v, &cols, expr::clock(), Some(&info));
        // Beta has times, so it sorts first (empty values last).
        let first = s.notes[rows[e.shown[0]].index].title.clone();
        assert_eq!(first, "Beta");
        match e.computed_value(0, "file.mtime") {
            Some(Ok(expr::Value::Date(w))) => assert!(w.days >= 2 && w.days <= 3, "{w:?}"),
            other => panic!("{other:?}"),
        }
        assert_eq!(
            e.computed_value(0, "file.size"),
            Some(&Ok(expr::Value::Num(4321.0)))
        );
        match e.computed_value(0, "file.backlinks") {
            Some(Ok(expr::Value::List(links))) => {
                let names: Vec<String> = links.iter().map(|l| l.display()).collect();
                assert_eq!(names.len(), 2, "{names:?}");
            }
            other => panic!("{other:?}"),
        }
        // Without metadata, size is the text's length and times are empty.
        let plain = work(&s, &rows, &v, &cols, expr::clock());
        let alpha = (0..plain.shown.len())
            .find(|&p| s.notes[rows[plain.shown[p]].index].title == "Alpha")
            .unwrap();
        assert_eq!(
            plain.computed_value(alpha, "file.size"),
            Some(&Ok(expr::Value::Num(s.notes[0].text.len() as f64)))
        );
        assert_eq!(
            plain.computed_value(alpha, "file.mtime"),
            Some(&Ok(expr::Value::Null))
        );
    }
}
