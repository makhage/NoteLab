//! Files slice: the sidebar's file tree and file management.
//!
//! The tree comes from a bounded directory listing (`Vault::list_tree`, off
//! the UI thread, again a few seconds after the last one and after every
//! change) merged with the notes the app already knows. So empty folders,
//! canvases, bases and attachments appear too, each with a small icon in the
//! chevron gutter, under the "Show all file types" setting. Times come from
//! that listing, never from a per-frame `stat`.
//!
//! The model is built once per notebook revision, listing, sort order and
//! exclusion settings, and the visible rows once per change of open folders;
//! a frame only paints the rows on screen. Excluded files are worked out
//! once per revision too, and hidden from the tree, search, the graph and
//! link suggestions.
//!
//! ⌘-click and ⇧-click select several items (Option-free: middle-click or
//! "Open in new tab" opens a note in a tab). Dragging items onto a folder
//! moves them, with confirmation when links will be rewritten; dragging a
//! note or file into the Write view links it at the drop point as one
//! undoable edit. Right-click menus fit each kind (`desktop_files_ops.rs`);
//! the Trash view (`desktop_files_trash.rs`) restores or empties the
//! notebook trash.
use super::*;
use crate::files::{Exclusions, SortKey, SortOrder};
use crate::storage::{EntryKind, TreeEntry, TreeListing};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};

#[path = "desktop_files_ops.rs"]
mod ops;
#[path = "desktop_files_trash.rs"]
mod trash;
#[cfg(test)]
pub(super) use ops::test_pick_id;
pub(super) use ops::{Done, FilesCommand};

/// Entries one listing returns at most.
const MAX_LISTED: usize = 60_000;
/// The tree is listed again this long after the last listing.
const RELIST_AFTER: Duration = Duration::from_secs(4);
const ROW_HEIGHT: f32 = 28.0;
const INDENT: f32 = 14.0;

// ---------------------------------------------------------------- listing

#[derive(Default)]
struct Loader {
    root: Option<PathBuf>,
    listing: Arc<TreeListing>,
    generation: u64,
    /// The notebook revision the last listing started at, and when.
    started: Option<(String, Instant)>,
    rx: Option<mpsc::Receiver<crate::Result<TreeListing>>>,
    stale: bool,
}
type SharedLoader = Arc<Mutex<Loader>>;

fn loader(ctx: &egui::Context) -> SharedLoader {
    ctx.data_mut(|d| {
        d.get_temp_mut_or_insert_with(egui::Id::new("files_loader"), SharedLoader::default)
            .clone()
    })
}
fn locked(shared: &SharedLoader) -> std::sync::MutexGuard<'_, Loader> {
    // Caches only: usable after a panic elsewhere.
    shared.lock().unwrap_or_else(|e| e.into_inner())
}

/// List the tree again as soon as possible (after a file operation).
pub(super) fn relist(ctx: &egui::Context) {
    locked(&loader(ctx)).stale = true;
}

/// Panes slice: the latest listing (times for sorting, files for the
/// switcher and the graph's timelapse) and its generation.
pub(super) fn listing_with_generation(ctx: &egui::Context) -> (Arc<TreeListing>, u64) {
    listing(ctx)
}
pub(super) fn listing_now(ctx: &egui::Context) -> Arc<TreeListing> {
    listing(ctx).0
}

/// The latest listing and its generation.
fn listing(ctx: &egui::Context) -> (Arc<TreeListing>, u64) {
    let shared = loader(ctx);
    let l = locked(&shared);
    (l.listing.clone(), l.generation)
}

impl Loader {
    fn update(&mut self, ctx: &egui::Context, vault: Option<&Vault>, revision: &str) -> bool {
        let root = vault.map(|v| v.root().to_path_buf());
        let mut changed = false;
        if root != self.root {
            *self = Loader {
                root,
                generation: self.generation + 1,
                ..Default::default()
            };
            changed = true;
        }
        if let Some(rx) = &self.rx {
            match rx.try_recv() {
                Ok(result) => {
                    self.rx = None;
                    if let Ok(listing) = result {
                        if *self.listing != listing {
                            self.listing = Arc::new(listing);
                            self.generation += 1;
                        }
                    }
                }
                Err(mpsc::TryRecvError::Empty) => return changed,
                Err(mpsc::TryRecvError::Disconnected) => self.rx = None,
            }
        }
        let Some(vault) = vault else {
            return changed;
        };
        let due = match &self.started {
            None => true,
            Some((rev, at)) => self.stale || rev != revision || at.elapsed() >= RELIST_AFTER,
        };
        if due {
            self.stale = false;
            self.started = Some((revision.to_owned(), Instant::now()));
            let (tx, rx) = mpsc::channel();
            self.rx = Some(rx);
            let (vault, ctx) = (vault.clone(), ctx.clone());
            std::thread::spawn(move || {
                let _ = tx.send(vault.list_tree(MAX_LISTED));
                ctx.request_repaint();
            });
        }
        changed
    }
}

// ---------------------------------------------------------------- the model

fn sort_key(n: &Node) -> SortKey<'_> {
    SortKey {
        name: &n.name,
        folder: n.kind == EntryKind::Folder,
        modified: n.modified,
        created: n.created,
    }
}

/// One folder or file in the tree.
#[derive(Clone, Debug)]
pub(super) struct Node {
    pub path: String,
    pub name: String,
    pub kind: EntryKind,
    pub depth: usize,
    pub children: Vec<usize>,
    /// Notes inside a folder, at any depth.
    pub notes: usize,
    /// For a note, its position in the snapshot's note list.
    pub note: Option<usize>,
    pub modified: i64,
    pub created: i64,
    pub bytes: u64,
}

/// The whole tree, sorted, with node 0 standing for the notebook folder.
#[derive(Debug)]
pub(super) struct Model {
    pub nodes: Vec<Node>,
    by_path: HashMap<String, usize>,
}

impl Model {
    /// Notes (by path, in snapshot order) merged with the listing: folders
    /// always, other files when `show_all`, nothing that `excluded` hides.
    pub(super) fn build(
        notes: &[&str],
        listing: &TreeListing,
        order: SortOrder,
        show_all: bool,
        excluded: &Exclusions,
    ) -> Self {
        let mut model = Model {
            nodes: vec![Node {
                path: String::new(),
                name: String::new(),
                kind: EntryKind::Folder,
                depth: 0,
                children: Vec::new(),
                notes: 0,
                note: None,
                modified: 0,
                created: 0,
                bytes: 0,
            }],
            by_path: HashMap::new(),
        };
        let times: HashMap<&str, &TreeEntry> = listing
            .entries
            .iter()
            .map(|e| (e.path.as_str(), e))
            .collect();
        for (i, path) in notes.iter().enumerate() {
            if excluded.excludes(path) {
                continue;
            }
            let at = model.insert(path, EntryKind::Note, times.get(path).copied());
            model.nodes[at].note = Some(i);
        }
        for e in &listing.entries {
            let wanted = match e.kind {
                EntryKind::Folder => true,
                // The snapshot decides which notes exist.
                EntryKind::Note => false,
                _ => show_all,
            };
            if wanted && !excluded.excludes(&e.path) {
                model.insert(&e.path, e.kind, Some(e));
            }
        }
        // Children come after their parents: count from the end.
        for i in (1..model.nodes.len()).rev() {
            let own = usize::from(model.nodes[i].kind == EntryKind::Note);
            let total = model.nodes[i].notes + own;
            model.nodes[i].notes = total;
            if let Some(parent) = model.parent(i) {
                if parent != 0 {
                    model.nodes[parent].notes += total;
                }
            }
        }
        for i in 0..model.nodes.len() {
            let mut kids = std::mem::take(&mut model.nodes[i].children);
            let nodes = &model.nodes;
            kids.sort_by(|a, b| {
                crate::files::compare(order, &sort_key(&nodes[*a]), &sort_key(&nodes[*b]))
            });
            model.nodes[i].children = kids;
        }
        model
    }

    fn parent(&self, i: usize) -> Option<usize> {
        let path = &self.nodes[i].path;
        match path.rfind('/') {
            Some(cut) => self.by_path.get(&path[..cut]).copied(),
            None => Some(0),
        }
    }

    fn insert(&mut self, path: &str, kind: EntryKind, entry: Option<&TreeEntry>) -> usize {
        if let Some(&i) = self.by_path.get(path) {
            if let Some(e) = entry {
                let n = &mut self.nodes[i];
                n.modified = e.modified;
                n.created = e.created;
                n.bytes = e.bytes;
            }
            return i;
        }
        let (parent, name) = match path.rfind('/') {
            Some(cut) => (
                self.insert(&path[..cut], EntryKind::Folder, None),
                &path[cut + 1..],
            ),
            None => (0, path),
        };
        let depth = if parent == 0 {
            0
        } else {
            self.nodes[parent].depth + 1
        };
        let i = self.nodes.len();
        self.nodes.push(Node {
            path: path.to_owned(),
            name: name.to_owned(),
            kind,
            depth,
            children: Vec::new(),
            notes: 0,
            note: None,
            modified: entry.map_or(0, |e| e.modified),
            created: entry.map_or(0, |e| e.created),
            bytes: entry.map_or(0, |e| e.bytes),
        });
        self.nodes[parent].children.push(i);
        self.by_path.insert(path.to_owned(), i);
        i
    }

    /// The node at this path.
    pub(super) fn find(&self, path: &str) -> Option<&Node> {
        self.by_path.get(path).map(|&i| &self.nodes[i])
    }

    /// Every folder's path (for Expand all).
    pub(super) fn folders(&self) -> impl Iterator<Item = &str> {
        self.nodes[1..]
            .iter()
            .filter(|n| n.kind == EntryKind::Folder)
            .map(|n| n.path.as_str())
    }

    /// The nodes shown when `open` folders are expanded, top to bottom.
    pub(super) fn rows(&self, open: &HashSet<String>) -> Vec<usize> {
        let mut out = Vec::new();
        let mut stack: Vec<usize> = self.nodes[0].children.iter().rev().copied().collect();
        while let Some(i) = stack.pop() {
            out.push(i);
            let n = &self.nodes[i];
            if n.kind == EntryKind::Folder && open.contains(&n.path) {
                stack.extend(n.children.iter().rev());
            }
        }
        out
    }
}

/// The tree for this frame: its model and visible rows (node indices).
#[derive(Clone)]
pub(super) struct Tree {
    pub model: Arc<Model>,
    pub rows: Arc<Vec<usize>>,
}

impl Tree {
    /// The row showing this note, if visible.
    pub(super) fn row_of_note(&self, s: &Snapshot, id: &str) -> Option<usize> {
        self.rows.iter().position(|&n| {
            self.model.nodes[n]
                .note
                .is_some_and(|i| s.notes.get(i).is_some_and(|note| note.id == id))
        })
    }
}

type ModelKey = (String, u64, SortOrder, bool, Vec<String>);
type CachedTree = Arc<(ModelKey, u64, Tree)>;

/// The tree for the notebook's state, the settings and the open folders,
/// rebuilt only when one of them changes.
pub(super) fn tree(
    ctx: &egui::Context,
    key: egui::Id,
    s: &Snapshot,
    files: &crate::settings::Files,
    open: &HashSet<String>,
    open_version: u64,
) -> Tree {
    let (listing, generation) = listing(ctx);
    let model_key: ModelKey = (
        s.graph_revision.clone(),
        generation,
        SortOrder::from_word(&files.sort),
        files.show_all_types,
        files.excluded.clone(),
    );
    let id = key.with("files_tree");
    let hit = ctx.data(|d| d.get_temp::<CachedTree>(id));
    if let Some(hit) = &hit {
        if hit.0 == model_key && hit.1 == open_version {
            return hit.2.clone();
        }
    }
    let model = match &hit {
        Some(hit) if hit.0 == model_key => hit.2.model.clone(),
        _ => {
            let paths: Vec<&str> = s.notes.iter().map(|n| n.path.as_str()).collect();
            Arc::new(Model::build(
                &paths,
                &listing,
                model_key.2,
                model_key.3,
                &Exclusions::new(&model_key.4),
            ))
        }
    };
    let tree = Tree {
        rows: Arc::new(model.rows(open)),
        model,
    };
    ctx.data_mut(|d| d.insert_temp(id, CachedTree::new((model_key, open_version, tree.clone()))));
    tree
}

/// The model last built for the sidebar, if any (Expand all, Move to…).
pub(super) fn last_model(ctx: &egui::Context, key: egui::Id) -> Option<Arc<Model>> {
    ctx.data(|d| d.get_temp::<CachedTree>(key.with("files_tree")))
        .map(|c| c.2.model.clone())
}

// ---------------------------------------------------------------- exclusions

thread_local! {
    /// The notes hidden by "Excluded files", for the revision and patterns
    /// in the key (worked out once per change, read by search, suggestions
    /// and the graph on this thread).
    static HIDDEN: RefCell<(String, Arc<HashSet<String>>)> = RefCell::new((String::new(), Arc::default()));
    static GRAPH: RefCell<Option<(String, Arc<Snapshot>)>> = const { RefCell::new(None) };
}

fn hidden_key(s: &Snapshot, patterns: &[String]) -> String {
    format!("{}\n{}", s.graph_revision, patterns.join("\n"))
}

fn refresh_hidden(s: &Snapshot, patterns: &[String]) {
    let key = hidden_key(s, patterns);
    HIDDEN.with(|h| {
        if h.borrow().0 != key {
            let ids = crate::files::excluded_ids(s, &Exclusions::new(patterns));
            *h.borrow_mut() = (key, Arc::new(ids));
        }
    });
}

/// Whether "Excluded files" hides this note.
pub(super) fn hidden(id: &str) -> bool {
    HIDDEN.with(|h| h.borrow().1.contains(id))
}
fn any_hidden() -> bool {
    HIDDEN.with(|h| !h.borrow().1.is_empty())
}

// ---------------------------------------------------------------- selection and actions

/// Items chosen in the tree (by path) and where a ⇧-click range starts.
#[derive(Clone, Default, Debug, PartialEq)]
pub(super) struct Selection {
    pub paths: std::collections::BTreeSet<String>,
    pub anchor: Option<String>,
}
fn selection_id() -> egui::Id {
    egui::Id::new("files_selection")
}
/// The selection, shared (rows read it every frame; copied only to change).
pub(super) fn selection(ctx: &egui::Context) -> Arc<Selection> {
    ctx.data(|d| d.get_temp::<Arc<Selection>>(selection_id()))
        .unwrap_or_default()
}
fn set_selection(ctx: &egui::Context, s: Selection) {
    ctx.data_mut(|d| d.insert_temp(selection_id(), Arc::new(s)));
}

/// A tree item an action applies to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Item {
    pub path: String,
    pub kind: EntryKind,
}

/// What rows, menus and the header ask for; handled after the sidebar is
/// drawn, with the whole app at hand.
#[derive(Clone, Debug)]
pub(super) enum Action {
    Open(String),
    NewNote(String),
    NewFolder(String),
    Rename(Item),
    MoveTo(Vec<Item>),
    /// Dragged onto a folder ("" is the notebook folder).
    MoveInto(Vec<String>, String),
    Copy(Item),
    Delete(Vec<Item>),
    CopyPath(String, bool),
    Bookmark(Item),
    OpenDefault(String),
    Reveal(String),
    SearchIn(String),
    Merge(String),
    SetAttachmentFolder(String),
    NewFolderWith(Vec<Item>),
    Sort(SortOrder),
    ExpandAll,
}
fn actions_id() -> egui::Id {
    egui::Id::new("files_actions")
}
pub(super) fn push(ctx: &egui::Context, action: Action) {
    ctx.data_mut(|d| {
        d.get_temp_mut_or_default::<Vec<Action>>(actions_id())
            .push(action)
    });
}
fn take_actions(ctx: &egui::Context) -> Vec<Action> {
    ctx.data_mut(|d| d.remove_temp::<Vec<Action>>(actions_id()))
        .unwrap_or_default()
}

/// What dragging tree items carries.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct TreeDrag {
    pub paths: Vec<String>,
}

// ---------------------------------------------------------------- drawing

/// What a row asks of the sidebar right away.
#[derive(Default)]
pub(super) struct RowOutcome {
    pub open_note: Option<String>,
    pub toggle: Option<String>,
}

fn guides(painter: &egui::Painter, rect: egui::Rect, depth: usize) {
    for d in 0..depth {
        let x = rect.left() + 11.0 + d as f32 * INDENT;
        painter.vline(x, rect.y_range(), egui::Stroke::new(1.0, rule()));
    }
}

/// A small mark for a file's kind, drawn in the chevron gutter.
fn kind_icon(painter: &egui::Painter, kind: EntryKind, path: &str, c: egui::Pos2, color: Color32) {
    let stroke = egui::Stroke::new(1.2, color);
    let r = egui::Rect::from_center_size(c, Vec2::new(9.0, 10.0));
    match kind {
        EntryKind::Canvas => {
            painter.rect_stroke(r, 1.5, stroke, egui::StrokeKind::Inside);
            let a = egui::Rect::from_min_size(r.min + Vec2::new(2.0, 2.0), Vec2::splat(2.5));
            let b = egui::Rect::from_min_size(r.min + Vec2::new(4.5, 5.5), Vec2::splat(2.5));
            painter.rect_filled(a, 0.5, color);
            painter.rect_filled(b, 0.5, color);
        }
        EntryKind::Base => {
            painter.rect_stroke(r, 1.5, stroke, egui::StrokeKind::Inside);
            painter.hline(r.x_range(), r.top() + 3.5, stroke);
            painter.vline(r.center().x, r.top() + 3.5..=r.bottom(), stroke);
        }
        EntryKind::Attachment if super::images::is_picture(path) => {
            painter.rect_stroke(r, 1.5, stroke, egui::StrokeKind::Inside);
            painter.line(
                vec![
                    egui::pos2(r.left() + 1.5, r.bottom() - 2.0),
                    egui::pos2(r.left() + 4.0, r.center().y),
                    egui::pos2(r.right() - 1.5, r.bottom() - 2.0),
                ],
                stroke,
            );
        }
        _ => {
            // A page with a folded corner.
            let fold = 3.0;
            painter.line(
                vec![
                    r.left_top(),
                    egui::pos2(r.right() - fold, r.top()),
                    egui::pos2(r.right(), r.top() + fold),
                    r.right_bottom(),
                    r.left_bottom(),
                    r.left_top(),
                ],
                stroke,
            );
        }
    }
}

/// "2026-11-17 14:05" in local time, for a time in milliseconds.
fn when(millis: i64) -> String {
    if millis <= 0 {
        return "unknown".into();
    }
    let (date, (h, m)) = crate::dates::at(millis / 1000);
    format!("{date} {h:02}:{m:02}")
}

fn size_text(bytes: u64) -> String {
    match bytes {
        b if b < 1024 => format!("{b} bytes"),
        b if b < 1024 * 1024 => format!("{:.0} KB", b as f64 / 1024.0),
        b => format!("{:.1} MB", b as f64 / (1024.0 * 1024.0)),
    }
}

/// A note's hint in the tree: its file name, when its title is shared and
/// the file is named differently.
fn tree_aside(note: &Note, shared: &HashSet<String>) -> Option<String> {
    if !shared.contains(&note.title.to_lowercase()) {
        return None;
    }
    let path = note.path.strip_suffix(".md").unwrap_or(&note.path);
    let name = path.rsplit('/').next().unwrap_or(path);
    (name.to_lowercase() != note.title.to_lowercase()).then(|| name.to_owned())
}

fn modifier(ui: &egui::Ui, shift: bool) -> bool {
    ui.input(|i| {
        let held = if shift {
            i.modifiers.shift
        } else {
            i.modifiers.command
        };
        held || i.events.iter().any(|e| {
            matches!(e, egui::Event::PointerButton { modifiers, .. }
                if if shift { modifiers.shift } else { modifiers.command })
        })
    })
}

/// Draw one tree row (`at` is its position among the visible rows) with
/// its selection, dragging, dropping, tooltip and right-click menu.
#[allow(clippy::too_many_arguments)]
pub(super) fn row(
    ui: &mut egui::Ui,
    s: &Snapshot,
    tree: &Tree,
    at: usize,
    current: Option<&str>,
    dirty: &dyn Fn(&str) -> bool,
    shared: &HashSet<String>,
    open: &HashSet<String>,
) -> RowOutcome {
    let mut outcome = RowOutcome::default();
    let model = &tree.model;
    let index = tree.rows[at];
    let node = &model.nodes[index];
    let ctx = ui.ctx().clone();
    let chosen = selection(&ctx);
    let note = node.note.and_then(|i| s.notes.get(i));
    let active = note.is_some_and(|n| current == Some(n.id.as_str()));
    let picked = chosen.paths.contains(&node.path) && (chosen.paths.len() > 1 || !active);
    let is_open = node.kind == EntryKind::Folder && open.contains(&node.path);
    // Dragging is sensed behind the row, so the row itself stays a plain
    // click target.
    let (rect, _) = ui.allocate_exact_size(
        Vec2::new(ui.available_width(), ROW_HEIGHT),
        egui::Sense::hover(),
    );
    let drag = ui.interact(rect, ui.id().with("tree_drag"), egui::Sense::drag());
    let response = ui.interact(rect, ui.id().with("tree_row"), egui::Sense::click());
    // Panes slice: a note row previews its note.
    if let Some(n) = note {
        super::nav::hover::source(&response, &n.id, "files", &previews(&ctx));
    }
    let label = match (node.kind, note) {
        (EntryKind::Folder, _) => format!(
            "{} folder, {} note{}",
            node.name,
            node.notes,
            if node.notes == 1 { "" } else { "s" }
        ),
        (_, Some(n)) => format!(
            "{}{}\n{}",
            if dirty(&n.id) { "• " } else { "" },
            n.title,
            n.path
        ),
        _ => format!("{}\n{}", node.name, node.path),
    };
    response.widget_info(|| {
        let kind = if node.kind == EntryKind::Folder {
            egui::WidgetType::CollapsingHeader
        } else {
            egui::WidgetType::Button
        };
        let on = if node.kind == EntryKind::Folder {
            is_open
        } else {
            active || picked
        };
        egui::WidgetInfo::selected(kind, ui.is_enabled(), on, &label)
    });
    // Dropping onto a folder: highlighted while something hovers over it.
    let target = node.kind == EntryKind::Folder;
    let hovering = target && response.dnd_hover_payload::<TreeDrag>().is_some();
    if target {
        if let Some(drag) = response.dnd_release_payload::<TreeDrag>() {
            push(
                &ctx,
                Action::MoveInto(drag.paths.clone(), node.path.clone()),
            );
        }
    }
    if drag.drag_started() {
        let paths = if chosen.paths.contains(&node.path) {
            chosen.paths.iter().cloned().collect()
        } else {
            vec![node.path.clone()]
        };
        egui::DragAndDrop::set_payload(&ctx, TreeDrag { paths });
    }
    if ui.is_rect_visible(rect) {
        let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
        if active || picked {
            painter.rect_filled(rect, 5.0, selected());
        } else if response.hovered() {
            painter.rect_filled(rect, 5.0, super::theme::hover());
        }
        if active {
            painter.rect_filled(
                egui::Rect::from_min_max(
                    rect.left_top() + Vec2::new(0.0, 6.0),
                    egui::pos2(rect.left() + 3.0, rect.bottom() - 6.0),
                ),
                1.5,
                blue(),
            );
        }
        if hovering {
            painter.rect_stroke(
                rect.shrink(1.0),
                5.0,
                egui::Stroke::new(1.5, blue()),
                egui::StrokeKind::Inside,
            );
        } else if response.has_focus() {
            painter.rect_stroke(
                rect.shrink(1.0),
                5.0,
                egui::Stroke::new(1.0, blue()),
                egui::StrokeKind::Inside,
            );
        }
        guides(&painter, rect, node.depth);
        let cy = rect.center().y;
        let gutter = rect.left() + 11.0 + node.depth as f32 * INDENT;
        let text_left = rect.left() + 20.0 + node.depth as f32 * INDENT;
        let right = rect.right() - 10.0;
        let line = |text: String, width: f32, color: Color32| {
            let mut job = egui::text::LayoutJob::simple_singleline(
                text,
                egui::FontId::proportional(13.5),
                color,
            );
            job.wrap.max_width = width.max(0.0);
            job.wrap.max_rows = 1;
            job.wrap.break_anywhere = true;
            ui.fonts(|f| f.layout_job(job))
        };
        match node.kind {
            EntryKind::Folder => {
                let c = egui::pos2(gutter, cy);
                let stroke = egui::Stroke::new(1.4, muted());
                let (a, b, d) = if is_open {
                    (
                        Vec2::new(-3.5, -1.8),
                        Vec2::new(0.0, 1.8),
                        Vec2::new(3.5, -1.8),
                    )
                } else {
                    (
                        Vec2::new(-1.8, -3.5),
                        Vec2::new(1.8, 0.0),
                        Vec2::new(-1.8, 3.5),
                    )
                };
                painter.line(vec![c + a, c + b, c + d], stroke);
                let count = ui.fonts(|f| {
                    f.layout_no_wrap(
                        node.notes.to_string(),
                        egui::FontId::proportional(11.5),
                        muted(),
                    )
                });
                let galley = line(
                    node.name.clone(),
                    right - count.size().x - 10.0 - text_left,
                    ink(),
                );
                painter.galley(
                    egui::pos2(text_left, cy - galley.size().y / 2.0),
                    galley,
                    ink(),
                );
                painter.galley(
                    egui::pos2(right - count.size().x, cy - count.size().y / 2.0),
                    count,
                    muted(),
                );
            }
            EntryKind::Note => {
                if let Some(n) = note {
                    let title = format!("{}{}", if dirty(&n.id) { "• " } else { "" }, n.title);
                    // The hint (a file name telling same-titled notes apart)
                    // keeps to under half the row, shortened from the front,
                    // so the title always shows (the Pinned list does the
                    // same).
                    let aside = tree_aside(n, shared).map(|a| {
                        super::views::tail_galley(ui, &a, 11.5, (right - text_left) * 0.45)
                    });
                    let aside_width = aside.as_ref().map_or(0.0, |g| g.size().x + 10.0);
                    let color = if active { blue() } else { ink() };
                    let galley = line(title, right - text_left - aside_width, color);
                    painter.galley(
                        egui::pos2(text_left, cy - galley.size().y / 2.0),
                        galley,
                        color,
                    );
                    if let Some(aside) = aside {
                        painter.galley(
                            egui::pos2(right - aside.size().x, cy - aside.size().y / 2.0),
                            aside,
                            muted(),
                        );
                    }
                }
            }
            kind => {
                kind_icon(&painter, kind, &node.path, egui::pos2(gutter, cy), muted());
                let galley = line(node.name.clone(), right - text_left, ink());
                painter.galley(
                    egui::pos2(text_left, cy - galley.size().y / 2.0),
                    galley,
                    ink(),
                );
            }
        }
    }
    // Clicks: ⌘ adds or removes, ⇧ selects a range, a plain click opens.
    if response.clicked() {
        let mut next = (*chosen).clone();
        if modifier(ui, false) {
            if !next.paths.remove(&node.path) {
                if next.paths.is_empty() {
                    // The open note counts as chosen when adding to it.
                    if let Some(open_path) = current
                        .and_then(|id| s.note(id).ok())
                        .map(|n| n.path.clone())
                        .filter(|p| model.find(p).is_some())
                    {
                        next.paths.insert(open_path);
                    }
                }
                next.paths.insert(node.path.clone());
            }
            next.anchor = Some(node.path.clone());
        } else if modifier(ui, true) {
            let anchor = next.anchor.clone().or_else(|| {
                current
                    .and_then(|id| s.note(id).ok())
                    .map(|n| n.path.clone())
            });
            let from = anchor
                .as_deref()
                .and_then(|a| tree.rows.iter().position(|&i| model.nodes[i].path == a))
                .unwrap_or(at);
            let (lo, hi) = (from.min(at), from.max(at));
            next.paths = tree.rows[lo..=hi]
                .iter()
                .map(|&i| model.nodes[i].path.clone())
                .collect();
            next.anchor = anchor.or(Some(node.path.clone()));
        } else {
            next.paths = [node.path.clone()].into();
            next.anchor = Some(node.path.clone());
            match (node.kind, note) {
                (EntryKind::Folder, _) => outcome.toggle = Some(node.path.clone()),
                (_, Some(n)) => outcome.open_note = Some(n.id.clone()),
                _ => push(&ctx, Action::Open(node.path.clone())),
            }
        }
        set_selection(&ctx, next);
    }
    if response.middle_clicked() {
        if let Some(n) = note {
            super::tabs::request_open(&ctx, &n.id);
        }
    }
    // The times show after a moment of resting on the row (counted here, so
    // a tooltip never appears under a pointer that has just arrived).
    let resting = response.hovered() && !ui.input(|i| i.pointer.any_down()) && {
        let now = ui.input(|i| i.time);
        let key = egui::Id::new("files_tree_hover");
        // (row, resting since, last seen): a gap means the pointer left.
        let start = ctx.data_mut(|d| {
            let e = d.get_temp_mut_or_insert_with(key, || (response.id, now, now));
            if e.0 != response.id || now - e.2 > 0.5 {
                *e = (response.id, now, now);
            }
            e.2 = now;
            e.1
        });
        if now - start < 0.6 {
            ctx.request_repaint_after(Duration::from_millis(300));
        }
        now - start >= 0.6
    };
    if resting {
        // Shown directly once the pointer has rested (egui's own hover
        // timing never fires for a pointer that arrived without moving).
        response.show_tooltip_ui(|ui| {
            ui.style_mut().interaction.selectable_labels = false;
            ui.label(RichText::new(&node.path).size(12.5));
            if node.kind != EntryKind::Folder && node.bytes > 0 {
                ui.label(
                    RichText::new(size_text(node.bytes))
                        .size(12.0)
                        .color(muted()),
                );
            }
            ui.label(
                RichText::new(format!(
                    "Modified {}\nCreated {}",
                    when(node.modified),
                    when(node.created)
                ))
                .size(12.0)
                .color(muted()),
            );
        });
    }
    response.context_menu(|ui| ops::menu(ui, s, model, node, &chosen));
    outcome
}

/// The sort and expand controls beside the notebook's name.
pub(super) fn header(ui: &mut egui::Ui, files: &crate::settings::Files) {
    let ctx = ui.ctx().clone();
    let order = SortOrder::from_word(&files.sort);
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(24.0), egui::Sense::click());
    response
        .widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, "Sort order"));
    if ui.is_rect_visible(rect) {
        if response.hovered() {
            ui.painter().rect_filled(rect, 6.0, super::theme::hover());
        }
        // Three bars, shortening: a sort.
        let c = rect.center();
        let stroke = egui::Stroke::new(1.5, muted());
        for (i, w) in [9.0, 6.5, 4.0].into_iter().enumerate() {
            let y = c.y - 4.0 + i as f32 * 4.0;
            ui.painter().hline(c.x - 4.5..=c.x - 4.5 + w, y, stroke);
        }
    }
    let popup = egui::Id::new("files_sort_menu");
    if response.clicked() {
        ui.memory_mut(|m| m.toggle_popup(popup));
    }
    let response = response.on_hover_text(format!("Sort: {}", order.label()));
    egui::popup::popup_below_widget(
        ui,
        popup,
        &response,
        egui::PopupCloseBehavior::CloseOnClick,
        |ui| {
            ui.set_min_width(200.0);
            for o in SortOrder::ALL {
                if ui.selectable_label(o == order, o.label()).clicked() {
                    push(&ctx, Action::Sort(o));
                }
            }
        },
    );
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(24.0), egui::Sense::click());
    response.widget_info(|| {
        egui::WidgetInfo::labeled(egui::WidgetType::Button, true, "Expand all folders")
    });
    if ui.is_rect_visible(rect) {
        if response.hovered() {
            ui.painter().rect_filled(rect, 6.0, super::theme::hover());
        }
        // Two chevrons pointing apart: expand.
        let c = rect.center();
        let stroke = egui::Stroke::new(1.5, muted());
        for (y, dy) in [(-2.4, 3.0), (2.4, -3.0)] {
            let tip = c + Vec2::new(0.0, y - dy);
            ui.painter().line(
                vec![tip + Vec2::new(-3.5, dy), tip, tip + Vec2::new(3.5, dy)],
                stroke,
            );
        }
    }
    if response.on_hover_text("Expand all folders").clicked() {
        push(&ctx, Action::ExpandAll);
    }
}

// ---------------------------------------------------------------- the app

impl NoteLabApp {
    /// Each frame, early: follow the notebook's listing and work out which
    /// notes "Excluded files" hides (once per change).
    pub(super) fn update_files(&mut self, ctx: &egui::Context) {
        let revision = self
            .snapshot
            .as_ref()
            .map(|s| s.graph_revision.clone())
            .unwrap_or_default();
        let shared = loader(ctx);
        if locked(&shared).update(ctx, self.vault.as_ref(), &revision) {
            set_selection(ctx, Selection::default());
        }
        if let Some(s) = &self.snapshot {
            refresh_hidden(s, &self.notebook_settings.settings.files.excluded);
        }
    }

    /// Each frame, after the sidebar: act on what rows and menus asked for,
    /// and draw this slice's dialogs and the Trash view.
    pub(super) fn files_dialogs(&mut self, ctx: &egui::Context) {
        for action in take_actions(ctx) {
            self.files_action(ctx, action);
        }
        self.files_dialog(ctx);
        self.trash_view(ctx);
    }

    /// The snapshot the graph shows: without excluded notes.
    pub(super) fn graph_snapshot(&self, s: Arc<Snapshot>) -> Arc<Snapshot> {
        if !any_hidden() {
            return s;
        }
        let key = hidden_key(&s, &self.notebook_settings.settings.files.excluded);
        GRAPH.with(|g| {
            if let Some((k, cached)) = &*g.borrow() {
                if *k == key {
                    return cached.clone();
                }
            }
            let notes = s.notes.iter().filter(|n| !hidden(&n.id)).cloned().collect();
            let filtered = Arc::new(Snapshot::new(notes));
            *g.borrow_mut() = Some((key, filtered.clone()));
            filtered
        })
    }

    /// Search results without excluded notes.
    pub(super) fn hide_excluded_results(&mut self) {
        if any_hidden() {
            self.search_rows.retain(|r| !hidden(&r.id));
        }
    }

    /// Dropped from the tree onto the Write view: link each note or file at
    /// the drop point, as one undoable edit.
    pub(super) fn tree_drop(
        &mut self,
        ctx: &egui::Context,
        id: &str,
        out: &egui::text_edit::TextEditOutput,
    ) {
        let Some(drag) = egui::DragAndDrop::payload::<TreeDrag>(ctx) else {
            return;
        };
        let Some(pointer) = ctx.input(|i| i.pointer.latest_pos()) else {
            return;
        };
        if !out.response.rect.contains(pointer) {
            return;
        }
        let at = out
            .galley
            .cursor_from_pos(pointer - out.galley_pos)
            .ccursor
            .index;
        // Where the link will go, while dragging.
        let caret = out
            .galley
            .pos_from_ccursor(egui::text::CCursor::new(at))
            .translate(out.galley_pos.to_vec2());
        ctx.layer_painter(egui::LayerId::new(
            egui::Order::Foreground,
            egui::Id::new("tree_drop_caret"),
        ))
        .line_segment(
            [caret.center_top(), caret.center_bottom()],
            egui::Stroke::new(2.0, blue()),
        );
        if !ctx.input(|i| i.pointer.any_released()) {
            return;
        }
        egui::DragAndDrop::clear_payload(ctx);
        let Some(s) = self.snapshot.clone() else {
            return;
        };
        let index = {
            let shared = super::images::library(ctx);
            let lib = super::images::lock(&shared);
            lib.index()
        };
        let mut links = Vec::new();
        for path in &drag.paths {
            if let Some(target) = s.notes.iter().find(|n| n.path == *path) {
                // Written in the notebook's link format (links slice), as
                // `[[` suggestions are.
                let request = crate::link_format::LinkRequest {
                    target_id: &target.id,
                    fragment: crate::link_format::Fragment::None,
                    label: None,
                    embed: false,
                };
                match crate::link_format::note_link(
                    &s,
                    id,
                    self.notebook_settings.link_style(),
                    &request,
                ) {
                    Ok(link) => links.push(link),
                    Err(e) => self.notice = Some(format!("Could not link {path}: {e}")),
                }
            } else if EntryKind::of_file(path) != EntryKind::Note && path.contains('.') {
                links.push(super::attachments::link_text(&index, path));
            }
        }
        if links.is_empty() {
            return;
        }
        let Some(b) = self.buffers.get(id) else {
            return;
        };
        let insertion = links.join(" ");
        let text = &b.text;
        let at = at.min(text.chars().count());
        let byte = text.char_indices().nth(at).map_or(text.len(), |(b, _)| b);
        let mut next = text.clone();
        next.insert_str(byte, &insertion);
        let end = at + insertion.chars().count();
        self.apply_edit(
            ctx,
            id,
            super::format::Edit {
                text: next,
                selection: (end, end),
            },
        );
    }

    /// Open every folder in the tree.
    pub(super) fn expand_all_folders(&mut self, ctx: &egui::Context) {
        let key = self.tree_key();
        if let Some(model) = last_model(ctx, key) {
            let folders: Vec<String> = model.folders().map(str::to_owned).collect();
            self.open_folders(ctx, folders);
        }
    }
}

/// Every folder that contains `path`, outermost first.
pub(super) fn ancestors(path: &str) -> Vec<String> {
    let parts: Vec<&str> = path.split('/').collect();
    (1..parts.len()).map(|n| parts[..n].join("/")).collect()
}

/// The Files page of Settings (one call from `files_page`).
pub(super) fn settings_section(ui: &mut egui::Ui, f: &mut crate::settings::Files) {
    ops::settings_section(ui, f);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(path: &str, kind: EntryKind, modified: i64) -> TreeEntry {
        TreeEntry {
            path: path.into(),
            kind,
            bytes: 1,
            modified,
            created: modified,
        }
    }
    fn shown(model: &Model, open: &HashSet<String>) -> Vec<String> {
        model
            .rows(open)
            .into_iter()
            .map(|i| {
                let n = &model.nodes[i];
                format!("{}{}", "  ".repeat(n.depth), n.name)
            })
            .collect()
    }

    #[test]
    fn the_tree_merges_notes_with_empty_folders_and_files_and_sorts_them() {
        let notes = ["b.md", "A/x.md", "a.md"];
        let listing = TreeListing {
            entries: vec![
                entry("A", EntryKind::Folder, 0),
                entry("A/x.md", EntryKind::Note, 5),
                entry("Empty", EntryKind::Folder, 0),
                entry("a.md", EntryKind::Note, 30),
                entry("b.md", EntryKind::Note, 10),
                entry("board.canvas", EntryKind::Canvas, 20),
                entry("pic.png", EntryKind::Attachment, 40),
                entry("Stale.md", EntryKind::Note, 1),
            ],
            truncated: false,
        };
        let none = Exclusions::default();
        let model = Model::build(&notes, &listing, SortOrder::NameAsc, true, &none);
        let open: HashSet<String> = ["A".to_owned()].into();
        assert_eq!(
            shown(&model, &open),
            [
                "A",
                "  x.md",
                "Empty",
                "a.md",
                "b.md",
                "board.canvas",
                "pic.png"
            ]
        );
        assert_eq!(model.find("A").unwrap().notes, 1);
        assert_eq!(model.find("A/x.md").unwrap().note, Some(1));
        // Newest first; folders stay first.
        let model = Model::build(&notes, &listing, SortOrder::ModifiedNew, true, &none);
        assert_eq!(
            shown(&model, &HashSet::new()),
            ["A", "Empty", "pic.png", "a.md", "board.canvas", "b.md"]
        );
        // Only notes and folders when other file types are off; exclusions hide.
        let excluded = Exclusions::new(&["Empty".into(), "*.md".into()]);
        let model = Model::build(&notes, &listing, SortOrder::NameAsc, false, &excluded);
        assert_eq!(shown(&model, &open), ["A"]);
        assert_eq!(model.find("A").unwrap().notes, 0);
    }

    #[test]
    fn ten_thousand_notes_and_two_thousand_folders_build_and_flatten_quickly() {
        let mut paths = Vec::new();
        let mut entries = Vec::new();
        for f in 0..2_000 {
            let folder = format!("Area {}/Folder {f:04}", f % 40);
            entries.push(entry(&folder, EntryKind::Folder, f));
            for n in 0..5 {
                let path = format!("{folder}/Note {n}.md");
                entries.push(entry(&path, EntryKind::Note, f * 10 + n));
                paths.push(path);
            }
        }
        entries.sort_by(|a, b| a.path.cmp(&b.path));
        let listing = TreeListing {
            entries,
            truncated: false,
        };
        let refs: Vec<&str> = paths.iter().map(String::as_str).collect();
        assert_eq!(refs.len(), 10_000);
        let started = Instant::now();
        let model = Model::build(
            &refs,
            &listing,
            SortOrder::ModifiedNew,
            true,
            &Exclusions::new(&["Area 3/".into()]),
        );
        let built = started.elapsed();
        let open: HashSet<String> = model.folders().map(str::to_owned).collect();
        let started = Instant::now();
        let rows = model.rows(&open);
        let flattened = started.elapsed();
        // 40 areas, 2,000 folders, 10,000 notes, less one excluded area.
        assert_eq!(rows.len(), 39 + (2_000 - 50) + (10_000 - 250));
        let closed = model.rows(&HashSet::new());
        assert_eq!(closed.len(), 39);
        eprintln!("tree model: built in {built:?}, all open flattened in {flattened:?}");
        // Generous bounds for unoptimized test builds on a busy machine; the
        // per-frame path reuses the cached rows and paints only visible ones.
        assert!(built < Duration::from_secs(3), "{built:?}");
        assert!(flattened < Duration::from_millis(500), "{flattened:?}");
    }
}

/// Panes slice: the preview settings the tree's rows use (set each frame by
/// the panes slice, read here where the app is not at hand).
fn previews(ctx: &egui::Context) -> crate::panes::PaneSettings {
    ctx.data(|d| d.get_temp(egui::Id::new("nav_preview_settings")))
        .unwrap_or_default()
}
