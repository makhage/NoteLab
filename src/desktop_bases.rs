//! Bases in the app (depth slice). The properties table gains structured
//! filters, formula columns, grouping, column summaries and a Cards
//! layout; a view can be kept as a `.base` file ("New base", "Open base:
//! …"), which saves shortly after each change with a revision check.
//!
//! Filtering, formulas, sorting and grouping run once per change (keyed by
//! the notebook's revision, the view and the day) and are cached; a frame
//! only draws the rows it can see. A file the app cannot fully understand
//! opens read-only with a notice saying why.
use super::table::{Row, TableView};
use super::*;
use crate::bases::{self, expr, Filter, Join, View};
use expr::{Outcome, Value};
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::sync::Arc;

#[path = "desktop_bases_ui.rs"]
pub(super) mod editors;
// Workflow slice: List and Board layouts, new notes from a view, sharing,
// display options, file times and links, embedded bases.
#[path = "desktop_bases_more.rs"]
pub(super) mod more;
pub(super) use more::FileInfo;

const SAVE_AFTER: f64 = 0.8;
/// Rows a base's computed table holds at most (notes past it are counted
/// but not shown).
const MAX_SHOWN: usize = 100_000;
/// Evaluation steps one working-out of a view may take, all rows together;
/// past it the remaining notes are left out and the view says so.
const MAX_TABLE_STEPS: usize = 3_000_000;

/// A `.base` file shown in the table.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct OpenBase {
    pub path: String,
    /// Revision of the file as last read or written; `None` when there is
    /// no readable file behind it.
    pub revision: Option<String>,
    /// The document (to write back into) and the views as they stand.
    pub loaded: bases::Loaded,
    /// The view shown.
    pub view: usize,
    /// Why changes are not saved, when they are not.
    pub read_only: Option<String>,
    pub dirty: bool,
    pub changed_at: f64,
    pub saving: bool,
    /// Close once the last change is saved.
    pub closing: bool,
}
impl OpenBase {
    pub fn name(&self) -> String {
        self.path
            .rsplit('/')
            .next()
            .unwrap_or(&self.path)
            .trim_end_matches(".base")
            .to_owned()
    }
}

/// The table's view settings as a saved view called `name`.
pub(super) fn view_of(v: &TableView, name: &str) -> View {
    View {
        layout: v.layout,
        name: name.to_owned(),
        filters: v.rules.clone(),
        columns: v.columns.clone(),
        sort: v.sort.clone(),
        group: v.group.clone(),
        summaries: v.summaries.clone(),
        cover: v.cover.clone(),
        limit: v.limit,
        row_height: v.row_height.clone(),
        widths: v.widths.clone(),
    }
}
/// Show a saved view in the table.
pub(super) fn apply(v: &mut TableView, view: &View, formulas: &[(String, String)]) {
    v.layout = view.layout;
    v.rules = view.filters.clone();
    v.columns = view.columns.clone();
    v.sort = view.sort.clone();
    v.group = view.group.clone();
    v.summaries = view.summaries.clone();
    v.cover = view.cover.clone();
    v.limit = view.limit;
    v.row_height = view.row_height.clone();
    v.widths = view.widths.clone();
    v.formulas = formulas.to_vec();
    v.collapsed.clear();
    v.editing = None;
}

/// A plain table's view as `.base` text for a workspace, when it holds
/// more than columns, sort and the quick filters.
pub(super) fn view_text(v: &TableView) -> Option<String> {
    if v.base.is_some() {
        return None;
    }
    let view = view_of(v, "Table");
    let plain = View {
        layout: view.layout,
        name: view.name.clone(),
        columns: view.columns.clone(),
        sort: view.sort.clone(),
        ..Default::default()
    };
    if view == plain && v.formulas.is_empty() {
        return None;
    }
    let base = bases::Base {
        formulas: v.formulas.clone(),
        views: vec![view],
        ..Default::default()
    };
    let text = bases::write(&bases::yaml::Document::default(), &base);
    (text.len() <= crate::workspaces::MAX_VIEW_TEXT).then_some(text)
}

/// A workspace's table with its saved view (if any) applied.
pub(super) fn restore_view(mut v: TableView, text: Option<&str>) -> TableView {
    if let Some(loaded) = text.and_then(|t| bases::read(t).ok()) {
        if let Some(view) = loaded.base.views.first() {
            apply(&mut v, view, &loaded.base.formulas);
        }
    }
    v
}

/// Note the table's changes in the open base (and mark it for saving).
pub(super) fn sync(v: &mut TableView, now: f64) {
    let Some(name) = v
        .base
        .as_ref()
        .and_then(|b| b.loaded.base.views.get(b.view))
        .map(|view| view.name.clone())
    else {
        return;
    };
    let next = view_of(v, &name);
    let formulas = v.formulas.clone();
    let Some(b) = v.base.as_mut() else {
        return;
    };
    let i = b.view;
    if b.loaded.base.views[i] != next || b.loaded.base.formulas != formulas {
        b.loaded.base.views[i] = next;
        b.loaded.base.formulas = formulas;
        if b.read_only.is_none() {
            b.dirty = true;
            b.changed_at = now;
        }
    }
}

// ---------------------------------------------------------------- evaluation

/// One row as the formula language sees it.
struct RowRecord<'a> {
    s: &'a Snapshot,
    row: &'a Row,
    /// Workflow slice: file times and sizes, when the view uses them.
    info: Option<&'a FileInfo>,
}
fn folder(path: &str) -> &str {
    path.rsplit_once('/').map_or("", |(f, _)| f)
}
fn stem(path: &str) -> String {
    let name = path.rsplit('/').next().unwrap_or(path);
    name.strip_suffix(".md").unwrap_or(name).to_lowercase()
}
impl expr::Record for RowRecord<'_> {
    fn property(&self, name: &str) -> Option<String> {
        self.row.properties.get(name).cloned()
    }
    fn file(&self, field: &str) -> Option<Value> {
        let n = &self.s.notes[self.row.index];
        let name = n.path.rsplit('/').next().unwrap_or(&n.path);
        Some(match field {
            "name" => Value::Text(name.to_owned()),
            "basename" => Value::Text(name.strip_suffix(".md").unwrap_or(name).to_owned()),
            "path" => Value::Text(n.path.clone()),
            "folder" => Value::Text(folder(&n.path).to_owned()),
            "ext" => Value::Text(name.rsplit_once('.').map_or("", |(_, e)| e).to_owned()),
            "title" => Value::Text(n.title.clone()),
            // Workflow slice: from the file's metadata when it was read.
            "size" => Value::Num(
                self.info
                    .and_then(|i| i.get(&n.id))
                    .map_or(n.text.len() as u64, |m| m.size) as f64,
            ),
            "mtime" | "ctime" => {
                let at = self.info.and_then(|i| i.get(&n.id)).and_then(|m| {
                    if field == "mtime" {
                        m.modified
                    } else {
                        m.created
                    }
                });
                match at {
                    Some(seconds) => more::when(seconds),
                    None => Value::Null,
                }
            }
            "backlinks" => more::backlinks(self.s, &n.id),
            "tags" => Value::List(
                self.row
                    .tag_list
                    .iter()
                    .map(|t| Value::Text(t.clone()))
                    .collect(),
            ),
            "links" => {
                let mut out: Vec<Value> = Vec::new();
                for c in self.s.neighbors(&n.id, false).unwrap_or_default() {
                    let t = c.target_text.split('#').next().unwrap_or("").trim();
                    if !t.is_empty() && out.len() < expr::MAX_LIST {
                        let link = Value::Link {
                            target: t.to_owned(),
                            label: None,
                        };
                        if !out.contains(&link) {
                            out.push(link);
                        }
                    }
                }
                Value::List(out)
            }
            "link" => Value::Link {
                target: n.path.trim_end_matches(".md").to_owned(),
                label: Some(n.title.clone()),
            },
            _ => return None,
        })
    }
    fn has_tag(&self, tag: &str) -> bool {
        let t = tag.trim().trim_start_matches('#').to_lowercase();
        let nested = format!("{t}/");
        self.row.tag_list.iter().any(|have| {
            let h = have.to_lowercase();
            h == t || h.starts_with(&nested)
        })
    }
    fn in_folder(&self, folder: &str) -> bool {
        let f = folder.trim().trim_matches('/').to_lowercase();
        let path = self.s.notes[self.row.index].path.to_lowercase();
        f.is_empty() || path.starts_with(&format!("{f}/"))
    }
    fn links_to(&self, target: &str) -> bool {
        let t = target
            .trim()
            .trim_start_matches("[[")
            .trim_end_matches("]]")
            .split(['|', '#'])
            .next()
            .unwrap_or("")
            .trim()
            .trim_end_matches(".md")
            .to_lowercase();
        if t.is_empty() {
            return false;
        }
        let id = &self.s.notes[self.row.index].id;
        self.s
            .neighbors(id, false)
            .unwrap_or_default()
            .iter()
            .any(|c| {
                let text = c.target_text.split('#').next().unwrap_or("").trim();
                text.trim_end_matches(".md").to_lowercase() == t
                    || c.target_id
                        .as_ref()
                        .and_then(|id| self.s.note(id).ok())
                        .is_some_and(|m| {
                            m.title.to_lowercase() == t
                                || stem(&m.path) == t
                                || m.path.trim_end_matches(".md").to_lowercase() == t
                        })
            })
    }
}

/// A computed column: a formula or a file field.
pub(super) fn computed(column: &str) -> bool {
    column.starts_with("formula.") || column.starts_with("file.")
}

/// The table worked out for a view.
#[derive(Default)]
pub(super) struct Eval {
    /// Rows to show, as indexes into the row cache, sorted.
    pub shown: Vec<usize>,
    /// Computed columns, and each shown row's values for them.
    pub computed: Vec<String>,
    pub values: Vec<Vec<Outcome>>,
    /// Groups (label, positions in `shown`), when grouping.
    pub groups: Vec<(String, Vec<usize>)>,
    /// The first error a filter met.
    pub error: Option<String>,
    /// Column summaries over the shown rows.
    pub summaries: Vec<(String, String)>,
    /// Rows that passed the filters before any limit.
    pub matched: usize,
}
impl Eval {
    /// A shown row's value for a column, for sorting, grouping, summaries.
    pub fn value(&self, s: &Snapshot, rows: &[Row], at: usize, column: &str) -> Value {
        cell(
            s,
            &rows[self.shown[at]],
            column,
            &self.computed,
            &self.values[at],
        )
    }
    /// A shown row's computed value, when the column is computed.
    pub fn computed_value(&self, at: usize, column: &str) -> Option<&Outcome> {
        let i = self.computed.iter().position(|c| c == column)?;
        self.values.get(at)?.get(i)
    }
}

fn cell(s: &Snapshot, row: &Row, column: &str, computed: &[String], values: &[Outcome]) -> Value {
    let note = &s.notes[row.index];
    match column {
        "note" => Value::Text(note.title.clone()),
        "folder" => Value::Text(folder(&note.path).to_owned()),
        "tags" => Value::Text(row.tags.clone()),
        c => match computed.iter().position(|x| x == c) {
            Some(i) => values
                .get(i)
                .and_then(|v| v.as_ref().ok())
                .cloned()
                .unwrap_or(Value::Null),
            None => row
                .properties
                .get(c)
                .map_or(Value::Null, |t| Value::from_text(t)),
        },
    }
}

fn order(a: &Value, b: &Value, descending: bool) -> std::cmp::Ordering {
    use std::cmp::Ordering;
    match (a.is_empty(), b.is_empty()) {
        // Empty cells always last.
        (true, true) => Ordering::Equal,
        (true, false) => Ordering::Greater,
        (false, true) => Ordering::Less,
        _ => {
            let o = expr::compare(a, b).unwrap_or(Ordering::Equal);
            if descending {
                o.reverse()
            } else {
                o
            }
        }
    }
}

/// Filter, compute, sort, group and summarise. Pure: the cache is outside.
#[cfg(test)]
pub(super) fn work(
    s: &Snapshot,
    rows: &[Row],
    v: &TableView,
    columns: &[String],
    now: expr::When,
) -> Eval {
    work_with(s, rows, v, columns, now, None)
}

/// `work`, with file metadata for `file.mtime`, `file.ctime` and
/// `file.size` (workflow slice).
pub(super) fn work_with(
    s: &Snapshot,
    rows: &[Row],
    v: &TableView,
    columns: &[String],
    now: expr::When,
    info: Option<&FileInfo>,
) -> Eval {
    let formulas = expr::Formulas::compile(&v.formulas);
    let base_filter = v
        .base
        .as_ref()
        .map(|b| b.loaded.base.filters.clone())
        .unwrap_or_default();
    let check = Filter::Group(Join::All, vec![base_filter, v.rules.clone()]).compile();
    let mut wanted: Vec<String> = Vec::new();
    let extra = [
        v.sort.as_ref().map(|(c, _)| c.clone()),
        v.group.as_ref().map(|(c, _)| c.clone()),
        v.cover.clone(),
    ];
    for c in columns
        .iter()
        .cloned()
        .chain(extra.into_iter().flatten())
        .chain(v.summaries.iter().map(|(c, _)| c.clone()))
    {
        if computed(&c) && !wanted.contains(&c) {
            wanted.push(c);
        }
    }
    let text = v.filter.trim().to_lowercase();
    let tag = v.tag.as_ref().map(|t| t.to_lowercase());
    let mut out = Eval {
        computed: wanted.clone(),
        ..Default::default()
    };
    let paths: Vec<Vec<String>> = wanted
        .iter()
        .map(|c| c.split('.').map(str::to_owned).collect())
        .collect();
    let mut kept: Vec<(usize, Vec<Outcome>)> = Vec::new();
    let mut steps = 0usize;
    for (i, row) in rows.iter().enumerate() {
        if steps > MAX_TABLE_STEPS {
            out.error = Some(format!(
                "these filters and formulas need too much work; only the first {i} of {} notes were checked",
                rows.len()
            ));
            break;
        }
        let note = &s.notes[row.index];
        let record = RowRecord { s, row, info };
        if let Some(t) = &tag {
            if !expr::Record::has_tag(&record, t) {
                continue;
            }
        }
        if !text.is_empty()
            && !(note.title.to_lowercase().contains(&text)
                || note.path.to_lowercase().contains(&text)
                || row.tags.to_lowercase().contains(&text)
                || row
                    .properties
                    .values()
                    .any(|p| p.to_lowercase().contains(&text)))
        {
            continue;
        }
        let env = expr::Env::new(&record, &formulas, now);
        let passed = check.passes(&env, &mut out.error);
        if !passed {
            steps += env.used();
            continue;
        }
        let values = paths.iter().map(|p| env.path(p)).collect();
        steps += env.used();
        kept.push((i, values));
        if kept.len() >= MAX_SHOWN {
            break;
        }
    }
    out.matched = kept.len();
    match &v.sort {
        Some((column, descending)) => {
            let keyed: Vec<Value> = kept
                .iter()
                .map(|(i, values)| cell(s, &rows[*i], column, &wanted, values))
                .collect();
            let mut idx: Vec<usize> = (0..kept.len()).collect();
            idx.sort_by(|&a, &b| order(&keyed[a], &keyed[b], *descending));
            let mut sorted = Vec::with_capacity(kept.len());
            let mut slots: Vec<Option<(usize, Vec<Outcome>)>> =
                kept.into_iter().map(Some).collect();
            for i in idx {
                if let Some(k) = slots[i].take() {
                    sorted.push(k);
                }
            }
            kept = sorted;
        }
        None => kept.sort_by(|a, b| {
            s.notes[rows[a.0].index]
                .title
                .to_lowercase()
                .cmp(&s.notes[rows[b.0].index].title.to_lowercase())
        }),
    }
    if let Some(limit) = v.limit {
        kept.truncate(limit);
    }
    for (i, values) in kept {
        out.shown.push(i);
        out.values.push(values);
    }
    if let Some((column, descending)) = &v.group {
        let mut groups: Vec<(String, Value, Vec<usize>)> = Vec::new();
        let mut at: HashMap<String, usize> = HashMap::new();
        for pos in 0..out.shown.len() {
            let value = out.value(s, rows, pos, column);
            let label = value.display();
            match at.get(&label) {
                Some(&g) => groups[g].2.push(pos),
                None => {
                    at.insert(label.clone(), groups.len());
                    groups.push((label, value, vec![pos]));
                }
            }
        }
        groups.sort_by(|a, b| order(&a.1, &b.1, *descending));
        out.groups = groups
            .into_iter()
            .map(|(label, _, rows)| {
                (
                    if label.trim().is_empty() {
                        "No value".to_owned()
                    } else {
                        label
                    },
                    rows,
                )
            })
            .collect();
    }
    for (column, summary) in &v.summaries {
        let values: Vec<Value> = (0..out.shown.len())
            .map(|pos| out.value(s, rows, pos, column))
            .collect();
        out.summaries.push((column.clone(), summary.of(&values)));
    }
    out
}

/// The view worked out, reused while nothing it depends on changed.
pub(super) fn evaluate(
    ctx: &egui::Context,
    s: &Snapshot,
    rows: &[Row],
    v: &TableView,
    columns: &[String],
    root: Option<&std::path::Path>,
) -> Arc<Eval> {
    let now = expr::clock();
    let mut h = std::collections::hash_map::DefaultHasher::new();
    s.graph_revision.hash(&mut h);
    now.days.hash(&mut h);
    (
        &v.filter,
        &v.tag,
        &v.rules,
        &v.formulas,
        &v.sort,
        &v.group,
        &v.summaries,
        &v.cover,
        &v.limit,
        columns,
        v.base.as_ref().map(|b| &b.loaded.base.filters),
    )
        .hash(&mut h);
    let key = h.finish();
    let id = egui::Id::new("bases_eval");
    if let Some((k, e)) = ctx.data(|d| d.get_temp::<(u64, Arc<Eval>)>(id)) {
        if k == key {
            return e;
        }
    }
    // Workflow slice: file times are read (once per note revision) only
    // for a view that uses them.
    let info = root
        .filter(|_| more::needs_file_info(v, columns))
        .map(|root| more::file_info(ctx, root, s));
    let e = Arc::new(work_with(s, rows, v, columns, now, info.as_deref()));
    ctx.data_mut(|d| d.insert_temp(id, (key, e.clone())));
    e
}

// ---------------------------------------------------------------- files

fn list_key() -> egui::Id {
    egui::Id::new("base_list")
}

impl NoteLabApp {
    /// The notebook's base files (read again every few seconds).
    pub(super) fn base_list(&mut self, ctx: &egui::Context) -> Vec<String> {
        let Some(v) = &self.vault else {
            return Vec::new();
        };
        let now = ctx.input(|i| i.time);
        let cached: Option<(PathBuf, f64, Vec<String>)> = ctx.data(|d| d.get_temp(list_key()));
        if let Some((root, at, list)) = &cached {
            if root == v.root() && now - at < 5.0 {
                return list.clone();
            }
        }
        let list = v.bases().unwrap_or_default();
        ctx.data_mut(|d| d.insert_temp(list_key(), (v.root().to_path_buf(), now, list.clone())));
        list
    }

    /// Palette entries: "New base" and "Open base: …" for each file.
    pub(super) fn base_entries(&mut self, ctx: &egui::Context) -> Vec<palette::Entry> {
        let busy = self
            .busy
            .is_some()
            .then_some("Wait for the current operation to finish");
        let mut out = vec![palette::Entry {
            command: palette::Command::NewBase,
            title: "New base".into(),
            shortcut: "",
            unavailable: busy,
        }];
        for (i, path) in self.base_list(ctx).iter().enumerate() {
            out.push(palette::Entry {
                command: palette::Command::OpenBase(i),
                title: format!("Open base: {}", path.trim_end_matches(".base")),
                shortcut: "",
                unavailable: None,
            });
        }
        out
    }

    /// Make "Untitled base.base" (or the next free name) from the table as
    /// it is (or a plain table view), and open it.
    pub(super) fn new_base(&mut self, ctx: &egui::Context) {
        let Some(vault) = self.vault.clone() else {
            return;
        };
        if self.busy.is_some() {
            self.notice = Some("Wait for the current operation to finish.".into());
            return;
        }
        let taken: Vec<String> = vault
            .bases()
            .unwrap_or_default()
            .into_iter()
            .map(|p| p.to_lowercase())
            .collect();
        let path = std::iter::once("Untitled base.base".to_owned())
            .chain((2..1000).map(|n| format!("Untitled base {n}.base")))
            .find(|p| !taken.contains(&p.to_lowercase()))
            .unwrap_or_default();
        let current = super::table::view(ctx);
        let mut base = bases::starter("Table");
        if current.open && current.base.is_none() {
            base.views[0] = view_of(&current, "Table");
            base.formulas = current.formulas.clone();
        }
        let text = bases::write(&bases::yaml::Document::default(), &base);
        match vault.save_base(&path, None, &text) {
            Ok(_) => {
                ctx.data_mut(|d| d.remove::<(PathBuf, f64, Vec<String>)>(list_key()));
                self.open_base(ctx, &path);
                self.notice = Some(format!(
                    "Made {path}. Its filters, formulas and layout save as you change them."
                ));
            }
            Err(e) => self.notice = Some(format!("Could not make a base: {e}")),
        }
    }

    /// Before the table shows something else: start saving the open
    /// base's last change. False (with a notice) when it cannot start yet.
    pub(super) fn settle_base(&mut self, ctx: &egui::Context) -> bool {
        let mut v = super::table::view(ctx);
        if !v.base.as_ref().is_some_and(|b| b.dirty) {
            return true;
        }
        self.autosave_base(ctx, &mut v, true);
        let started = !v.base.as_ref().is_some_and(|b| b.dirty);
        super::table::store(ctx, v);
        if !started {
            self.notice =
                Some("The open base has a change still to save. Try again in a moment.".into());
        }
        started
    }

    /// Show a base file in the table. A file the app cannot fully read
    /// opens read-only, saying why.
    pub(super) fn open_base(&mut self, ctx: &egui::Context, path: &str) {
        if !self.settle_base(ctx) {
            return;
        }
        let Some(vault) = &self.vault else {
            return;
        };
        let (text, revision) = match vault.read_base(path) {
            Ok(r) => r,
            Err(e) => {
                self.notice = Some(format!("Could not open {path}: {e}"));
                return;
            }
        };
        let (mut loaded, read_only) = match bases::read(&text) {
            Ok(loaded) => {
                let why = (!loaded.problems.is_empty()).then(|| loaded.problems.join("; "));
                (loaded, why)
            }
            Err(e) => (
                bases::Loaded {
                    base: bases::starter("Table"),
                    problems: vec![e.clone()],
                    ..Default::default()
                },
                Some(format!("its YAML is outside what Note Lab reads ({e})")),
            ),
        };
        if loaded.base.views.is_empty() {
            loaded
                .base
                .views
                .push(bases::starter("Table").views.remove(0));
        }
        let mut v = TableView {
            open: true,
            ..Default::default()
        };
        let first = loaded.base.views[0].clone();
        let formulas = loaded.base.formulas.clone();
        apply(&mut v, &first, &formulas);
        let base = OpenBase {
            path: path.to_owned(),
            revision: Some(revision),
            loaded,
            view: 0,
            read_only: read_only.clone(),
            dirty: false,
            changed_at: 0.0,
            saving: false,
            closing: false,
        };
        let name = base.name();
        v.base = Some(base);
        super::canvas_view::close(ctx);
        super::table::store(ctx, v);
        if let Some(why) = read_only {
            self.notice = Some(format!(
                "Opened {name} read-only: {why}. You can still look around; changes here are not saved."
            ));
        }
    }

    /// Show another of the open base's views.
    pub(super) fn switch_base_view(v: &mut TableView, index: usize) {
        let Some(b) = &v.base else {
            return;
        };
        let Some(view) = b.loaded.base.views.get(index).cloned() else {
            return;
        };
        let formulas = b.loaded.base.formulas.clone();
        if let Some(b) = v.base.as_mut() {
            b.view = index;
        }
        apply(v, &view, &formulas);
    }

    /// Add a view to the open base: a copy of the one shown.
    pub(super) fn add_base_view(v: &mut TableView) {
        let Some(b) = &v.base else {
            return;
        };
        if b.loaded.base.views.len() >= bases::MAX_VIEWS {
            return;
        }
        let names: Vec<String> = b.loaded.base.views.iter().map(|x| x.name.clone()).collect();
        let name = (2..)
            .map(|n| format!("View {n}"))
            .find(|n| !names.contains(n))
            .unwrap_or_default();
        let view = view_of(v, &name);
        if let Some(b) = v.base.as_mut() {
            b.loaded.base.views.push(view);
            b.view = b.loaded.base.views.len() - 1;
            if b.read_only.is_none() {
                b.dirty = true;
            }
        }
    }

    /// Save the open base when a change has settled (or at once when
    /// `now_please`), one write at a time.
    pub(super) fn autosave_base(
        &mut self,
        ctx: &egui::Context,
        v: &mut TableView,
        now_please: bool,
    ) {
        let Some(b) = v.base.as_mut() else {
            return;
        };
        if !b.dirty || b.read_only.is_some() {
            b.dirty = false;
            return;
        }
        let now = ctx.input(|i| i.time);
        let ready =
            !b.saving && self.busy.is_none() && (now_please || now - b.changed_at >= SAVE_AFTER);
        if !ready {
            ctx.request_repaint_after(std::time::Duration::from_secs_f64(SAVE_AFTER));
            return;
        }
        let Some(vault) = self.vault.clone() else {
            return;
        };
        let text = bases::write(&b.loaded.doc, &b.loaded.base);
        let (path, expected) = (b.path.clone(), b.revision.clone());
        b.dirty = false;
        b.saving = true;
        self.job(ctx, "Saving base", move || {
            AppEvent::FileOp(super::file_ops::Outcome::BaseSaved {
                result: vault
                    .save_base(&path, expected.as_deref(), &text)
                    .map(|rev| (rev, text)),
                path,
            })
        });
    }

    pub(super) fn base_saved(
        &mut self,
        ctx: &egui::Context,
        path: String,
        result: crate::Result<(String, String)>,
    ) {
        let mut v = super::table::view(ctx);
        let Some(b) = v.base.as_mut().filter(|b| b.path == path) else {
            if let Err(e) = result {
                self.notice = Some(format!("The base {path} was not saved: {e}"));
            }
            return;
        };
        b.saving = false;
        match result {
            Ok((revision, text)) => {
                b.revision = Some(revision);
                if let Ok(written) = bases::read(&text) {
                    b.loaded.doc = written.doc;
                }
            }
            Err(e) => {
                b.read_only = Some("it changed on disk while open".into());
                b.dirty = false;
                self.notice = Some(format!(
                    "The base was not saved: {e}. Close and open it again to load the file as it is now."
                ));
            }
        }
        super::table::store(ctx, v);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bases::{Op, Rule, Summary};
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
    fn views_filter_compute_sort_group_and_summarise() {
        let s = snapshot(&[
            (
                "Reading/A.md",
                "---\nprice: 10\nqty: 2\nstatus: open\n---\n# Alpha\n\n#book [[Plan]]\n",
            ),
            (
                "Reading/B.md",
                "---\nprice: 4\nqty: 6\nstatus: done\n---\n# Beta\n\n#book/old\n",
            ),
            ("C.md", "---\nprice: 7\nstatus: open\n---\n# Gamma\n"),
            ("Plan.md", "# Plan\n"),
        ]);
        let ctx = egui::Context::default();
        let rows = super::super::table::rows_for_tests(&ctx, &s);
        let titles = |e: &Eval| -> Vec<String> {
            e.shown
                .iter()
                .map(|&i| s.notes[rows[i].index].title.clone())
                .collect()
        };
        let mut v = TableView {
            formulas: vec![("total".into(), "price * qty".into())],
            sort: Some(("formula.total".into(), true)),
            ..Default::default()
        };
        let now = expr::clock();
        let cols = vec!["formula.total".to_owned()];
        let e = work(&s, &rows, &v, &cols, now);
        // Sorted by the formula, blanks last.
        assert_eq!(titles(&e)[..2], ["Beta", "Alpha"]);
        assert_eq!(titles(&e).len(), 4);
        assert_eq!(
            e.computed_value(0, "formula.total"),
            Some(&Ok(Value::Num(24.0)))
        );
        // Structured filters: a tag (nested tags included) and a property.
        v.rules = Filter::Group(
            Join::All,
            vec![
                Filter::Rule(Rule::HasTag("book".into())),
                Filter::Rule(Rule::Property {
                    name: "status".into(),
                    op: Op::Ne,
                    value: "done".into(),
                }),
            ],
        );
        assert_eq!(titles(&work(&s, &rows, &v, &cols, now)), ["Alpha"]);
        v.rules = Filter::Group(
            Join::Any,
            vec![
                Filter::Rule(Rule::LinksTo("plan".into())),
                Filter::Rule(Rule::InFolder("Reading".into())),
            ],
        );
        assert_eq!(titles(&work(&s, &rows, &v, &cols, now)).len(), 2);
        v.rules = Filter::Group(
            Join::All,
            vec![Filter::Rule(Rule::Property {
                name: "price".into(),
                op: Op::Gt,
                value: "5".into(),
            })],
        );
        // Numbers compare as numbers (10 > 5, not "10" < "5").
        let e = work(&s, &rows, &v, &cols, now);
        assert_eq!(titles(&e).len(), 2);
        // Grouping with counts, and summaries.
        v.rules = Filter::default();
        v.group = Some(("status".into(), false));
        v.summaries = vec![
            ("price".into(), Summary::Sum),
            ("formula.total".into(), Summary::Max),
        ];
        let e = work(&s, &rows, &v, &cols, now);
        let groups: Vec<(String, usize)> =
            e.groups.iter().map(|(l, r)| (l.clone(), r.len())).collect();
        assert_eq!(
            groups,
            [
                ("done".into(), 1),
                ("open".into(), 2),
                ("No value".into(), 1)
            ]
        );
        assert_eq!(
            e.summaries,
            [
                ("price".into(), "21".into()),
                ("formula.total".into(), "24".into())
            ]
        );
        // A workspace keeps the whole view of a plain table.
        let text = view_text(&v).unwrap();
        let back = restore_view(TableView::default(), Some(&text));
        assert_eq!(view_of(&back, "Table"), view_of(&v, "Table"));
        assert_eq!(back.formulas, v.formulas);
        assert_eq!(view_text(&TableView::default()), None);
        // A broken formula shows its error in its cells, not a panic.
        v.formulas = vec![("total".into(), "price / 0".into())];
        let e = work(&s, &rows, &v, &cols, now);
        assert_eq!(
            e.computed_value(0, "formula.total"),
            Some(&Err("Division by zero".into()))
        );
    }
}
