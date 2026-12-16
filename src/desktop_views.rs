use super::chrome::{self, Action, Icon, Role};
use super::reader::read_blocks;
use super::theme::{hover, saved, unsaved};
use super::*;
use std::collections::HashSet;

#[path = "desktop_tree.rs"]
mod tree;
// Graph slice: linked files listed under Files in Connections.
#[path = "desktop_connection_files.rs"]
mod connection_files;

/// One note per sidebar row; the folder, or the path for colliding titles,
/// sits right-aligned in secondary ink.
const NOTE_ROW_HEIGHT: f32 = 28.0;
const ROW_GAP: f32 = 2.0;

/// Lowercased titles that more than one note shares, cached per graph revision.
fn shared_titles(ctx: &egui::Context, s: &Snapshot) -> Arc<HashSet<String>> {
    let id = egui::Id::new("note_lab_shared_titles");
    if let Some((revision, shared)) = ctx.data(|d| d.get_temp::<(String, Arc<HashSet<String>>)>(id))
    {
        if revision == s.graph_revision {
            return shared;
        }
    }
    let mut seen = HashSet::new();
    let mut shared = HashSet::new();
    for n in &s.notes {
        let key = n.title.to_lowercase();
        if !seen.insert(key.clone()) {
            shared.insert(key);
        }
    }
    let shared = Arc::new(shared);
    ctx.data_mut(|d| d.insert_temp(id, (s.graph_revision.clone(), shared.clone())));
    shared
}

/// What tells a note apart at a glance: its path (without `.md`) when its
/// title is shared, otherwise its folder, if any.
fn aside(note: &Note, shared: &HashSet<String>) -> Option<String> {
    let path = note.path.as_str();
    let path = path.strip_suffix(".md").unwrap_or(path);
    let (folder, name) = match path.rsplit_once('/') {
        Some((folder, name)) => (Some(folder), name),
        None => (None, path),
    };
    let shared = shared.contains(&note.title.to_lowercase());
    // A shared title from differently named files: only the path tells them
    // apart. Otherwise the folder does (a file name is unique per folder).
    if shared && name.to_lowercase() != note.title.to_lowercase() {
        return Some(path.to_owned());
    }
    match folder {
        Some(folder) => Some(folder.to_owned()),
        None if shared => Some("Top level".to_owned()),
        None => None,
    }
}

/// Lay out `text` in at most `width`, keeping its end: paths are told apart by
/// their trailing names.
pub(super) fn tail_galley(ui: &egui::Ui, text: &str, size: f32, width: f32) -> Arc<egui::Galley> {
    let layout = |t: String| {
        ui.fonts(|f| f.layout_no_wrap(t, egui::FontId::proportional(size), Color32::PLACEHOLDER))
    };
    let full = layout(text.to_owned());
    if full.size().x <= width {
        return full;
    }
    let chars: Vec<char> = text.chars().collect();
    let (mut lo, mut hi) = (0, chars.len());
    while lo < hi {
        let mid = (lo + hi) / 2;
        let candidate: String = std::iter::once('…')
            .chain(chars[mid..].iter().copied())
            .collect();
        if layout(candidate).size().x <= width {
            hi = mid;
        } else {
            lo = mid + 1;
        }
    }
    layout(
        std::iter::once('…')
            .chain(chars[lo..].iter().copied())
            .collect(),
    )
}

/// Indent per outline level, so a note's title lines up with its folder name.
const INDENT: f32 = 14.0;

/// Faint vertical guides for each outline level a row sits inside.
fn guides(painter: &egui::Painter, rect: egui::Rect, depth: usize) {
    for d in 0..depth {
        let x = rect.left() + 11.0 + d as f32 * INDENT;
        painter.vline(x, rect.y_range(), egui::Stroke::new(1.0, rule()));
    }
}

pub(super) fn note_row(
    ui: &mut egui::Ui,
    note: &Note,
    active: bool,
    dirty: bool,
    aside: Option<&str>,
    depth: usize,
) -> egui::Response {
    let title = format!("{}{}", if dirty { "• " } else { "" }, note.title);
    let label = format!("{title}\n{}", note.path);
    let (rect, response) = ui.allocate_exact_size(
        Vec2::new(ui.available_width(), NOTE_ROW_HEIGHT),
        egui::Sense::click(),
    );
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::WidgetType::Button, ui.is_enabled(), active, &label)
    });
    if ui.is_rect_visible(rect) {
        let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
        if active {
            painter.rect_filled(rect, 5.0, selected());
            painter.rect_filled(
                egui::Rect::from_min_max(
                    rect.left_top() + Vec2::new(0.0, 6.0),
                    egui::pos2(rect.left() + 3.0, rect.bottom() - 6.0),
                ),
                1.5,
                blue(),
            );
        } else if response.hovered() {
            painter.rect_filled(rect, 5.0, hover());
        }
        if response.has_focus() {
            painter.rect_stroke(
                rect.shrink(1.0),
                5.0,
                egui::Stroke::new(1.0, blue()),
                egui::StrokeKind::Inside,
            );
        }
        guides(&painter, rect, depth);
        // Titles line up with folder names; the gutter holds folder chevrons.
        let mut inner = rect.shrink2(Vec2::new(10.0, 0.0));
        inner.min.x += 10.0 + depth as f32 * INDENT;
        let aside = aside.map(|a| tail_galley(ui, a, 11.5, inner.width() * 0.45));
        let aside_width = aside.as_ref().map_or(0.0, |g| g.size().x + 10.0);
        let mut job = egui::text::LayoutJob::simple_singleline(
            title,
            egui::FontId::proportional(13.5),
            Color32::PLACEHOLDER,
        );
        job.wrap.max_width = (inner.width() - aside_width).max(0.0);
        job.wrap.max_rows = 1;
        job.wrap.break_anywhere = true;
        let galley = ui.fonts(|f| f.layout_job(job));
        let cy = rect.center().y;
        painter.galley(
            egui::pos2(inner.left(), cy - galley.size().y / 2.0),
            galley,
            if active { blue() } else { ink() },
        );
        if let Some(aside) = aside {
            painter.galley(
                egui::pos2(inner.right() - aside.size().x, cy - aside.size().y / 2.0),
                aside,
                muted(),
            );
        }
    }
    response.on_hover_text(label)
}

/// The fold chevron in the margin beside a Read view heading: shown on
/// hover, or always while its section is folded.
fn fold_toggle(
    ui: &mut egui::Ui,
    heading: egui::Rect,
    folded: bool,
    index: usize,
) -> egui::Response {
    let rect = egui::Rect::from_center_size(
        egui::pos2(heading.left() - 14.0, heading.top() + 14.0),
        Vec2::splat(18.0),
    );
    let response = ui.interact(rect, ui.id().with(("fold", index)), egui::Sense::click());
    response.widget_info(|| {
        egui::WidgetInfo::selected(
            egui::WidgetType::Button,
            true,
            folded,
            if folded {
                "Unfold section"
            } else {
                "Fold section"
            },
        )
    });
    let near = ui.rect_contains_pointer(heading.union(rect));
    if folded || near || response.has_focus() {
        let c = rect.center();
        let color = if response.hovered() { ink() } else { muted() };
        let stroke = egui::Stroke::new(1.4, color);
        let (a, b, d) = if folded {
            (
                Vec2::new(-1.8, -3.5),
                Vec2::new(1.8, 0.0),
                Vec2::new(-1.8, 3.5),
            )
        } else {
            (
                Vec2::new(-3.5, -1.8),
                Vec2::new(0.0, 1.8),
                Vec2::new(3.5, -1.8),
            )
        };
        ui.painter().line(vec![c + a, c + b, c + d], stroke);
    }
    response
}

/// One heading of the current note, for the outline.
#[derive(Clone)]
struct OutlineRow {
    level: u8,
    title: String,
    anchor: String,
}

/// The note's headings, parsed once per text and kept per note (replaced
/// when the text changes, so typing never accumulates copies). Very large
/// notes have no outline.
fn outline_rows(ctx: &egui::Context, id: &str, text: &str) -> Arc<Vec<OutlineRow>> {
    use std::hash::{Hash, Hasher};
    type Cached = Arc<(u64, Arc<Vec<OutlineRow>>)>;
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    text.hash(&mut hasher);
    let hash = hasher.finish();
    let key = egui::Id::new(("note_outline", id));
    if let Some(hit) = ctx.data(|d| d.get_temp::<Cached>(key)) {
        if hit.0 == hash {
            return hit.1.clone();
        }
    }
    let rows = if text.len() > 512 * 1024 {
        Vec::new()
    } else {
        super::reader::heading_anchors(&read_blocks(text))
            .unwrap_or_default()
            .into_iter()
            .map(|h| OutlineRow {
                level: h.level,
                title: h.title,
                anchor: h.anchor,
            })
            .collect()
    };
    let rows = Arc::new(rows);
    ctx.data_mut(|d| d.insert_temp(key, Cached::new((hash, rows.clone()))));
    rows
}

/// A heading in the outline: indented by level; activating it jumps there.
fn heading_row(ui: &mut egui::Ui, title: &str, indent: f32, major: bool) -> egui::Response {
    let (rect, response) =
        ui.allocate_exact_size(Vec2::new(ui.available_width(), 24.0), egui::Sense::click());
    response.widget_info(|| {
        egui::WidgetInfo::labeled(
            egui::WidgetType::Button,
            ui.is_enabled(),
            format!("Go to heading {title}"),
        )
    });
    if ui.is_rect_visible(rect) {
        let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
        if response.hovered() {
            painter.rect_filled(rect, 5.0, hover());
        }
        if response.has_focus() {
            painter.rect_stroke(
                rect.shrink(1.0),
                5.0,
                egui::Stroke::new(1.0, blue()),
                egui::StrokeKind::Inside,
            );
        }
        let left = rect.left() + 6.0 + indent;
        let mut job = egui::text::LayoutJob::simple_singleline(
            title.to_owned(),
            egui::FontId::proportional(13.0),
            Color32::PLACEHOLDER,
        );
        job.wrap.max_width = (rect.right() - 6.0 - left).max(0.0);
        job.wrap.max_rows = 1;
        job.wrap.break_anywhere = true;
        let galley = ui.fonts(|f| f.layout_job(job));
        painter.galley(
            egui::pos2(left, rect.center().y - galley.size().y / 2.0),
            galley,
            if major { ink() } else { muted() },
        );
    }
    response.on_hover_text(title)
}

/// A small, quiet section label in a list.
fn section_label(ui: &mut egui::Ui, text: &str) {
    ui.label(RichText::new(text).size(11.5).color(muted()));
}

/// A collapsible row (a folder, or a tag) with a chevron and a note count.
pub(super) fn group_row(
    ui: &mut egui::Ui,
    name: &str,
    path: &str,
    kind: &str,
    depth: usize,
    open: bool,
    notes: usize,
) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(
        Vec2::new(ui.available_width(), NOTE_ROW_HEIGHT),
        egui::Sense::click(),
    );
    let label = format!(
        "{name} {kind}, {notes} note{}",
        if notes == 1 { "" } else { "s" }
    );
    response.widget_info(|| {
        egui::WidgetInfo::selected(
            egui::WidgetType::CollapsingHeader,
            ui.is_enabled(),
            open,
            &label,
        )
    });
    if ui.is_rect_visible(rect) {
        let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
        if response.hovered() {
            painter.rect_filled(rect, 5.0, hover());
        }
        if response.has_focus() {
            painter.rect_stroke(
                rect.shrink(1.0),
                5.0,
                egui::Stroke::new(1.0, blue()),
                egui::StrokeKind::Inside,
            );
        }
        guides(&painter, rect, depth);
        let left = rect.left() + 12.0 + depth as f32 * INDENT;
        let c = egui::pos2(left - 1.0, rect.center().y);
        let stroke = egui::Stroke::new(1.4, muted());
        let (a, b, d) = if open {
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
            f.layout_no_wrap(notes.to_string(), egui::FontId::proportional(11.5), muted())
        });
        let right = rect.right() - 10.0;
        let mut job = egui::text::LayoutJob::simple_singleline(
            name.to_owned(),
            egui::FontId::proportional(13.5),
            ink(),
        );
        job.wrap.max_width = (right - count.size().x - 10.0 - (left + 8.0)).max(0.0);
        job.wrap.max_rows = 1;
        job.wrap.break_anywhere = true;
        let galley = ui.fonts(|f| f.layout_job(job));
        let cy = rect.center().y;
        painter.galley(
            egui::pos2(left + 8.0, cy - galley.size().y / 2.0),
            galley,
            ink(),
        );
        painter.galley(
            egui::pos2(right - count.size().x, cy - count.size().y / 2.0),
            count,
            muted(),
        );
    }
    response.on_hover_text(path)
}

impl NoteLabApp {
    /// Where this notebook's open folders are kept for the session.
    pub(super) fn tree_key(&self) -> egui::Id {
        egui::Id::new((
            "note_tree",
            self.vault.as_ref().map(|v| v.root().to_path_buf()),
        ))
    }
    /// Close every folder in the sidebar outline.
    pub(super) fn collapse_folders(&self, ctx: &egui::Context) {
        ctx.data_mut(|d| {
            let state = d.get_temp_mut_or_default::<tree::TreeState>(self.tree_key());
            state.open.clear();
            state.version += 1;
        });
    }
    /// Files slice: open these folders (and keep the others as they are).
    pub(super) fn open_folders(&self, ctx: &egui::Context, folders: Vec<String>) {
        ctx.data_mut(|d| {
            let state = d.get_temp_mut_or_default::<tree::TreeState>(self.tree_key());
            state.open.extend(folders);
            state.version += 1;
        });
    }
    pub(super) fn toolbar(&mut self, ctx: &egui::Context) {
        egui::TopBottomPanel::top("toolbar")
            .exact_height(40.0)
            .frame(
                egui::Frame::NONE
                    // Appshell slice: glass while the window is translucent.
                    .fill(desk())
                    .inner_margin(egui::Margin::symmetric(14, 6)),
            )
            .show(ctx, |ui| {
                ui.horizontal_centered(|ui| {
                    chrome::mark(ui, 18.0);
                    ui.label(RichText::new("Note Lab").size(14.5).color(ink()));
                    ui.add_space(14.0);
                    let width = (ui.available_width() - 230.0).clamp(150.0, 380.0);
                    if chrome::search_field(ui, width).clicked() {
                        self.show_search();
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui
                            .add_enabled(
                                self.vault.is_some(),
                                Action::new("New note")
                                    .role(Role::Primary)
                                    .icon(Icon::Plus)
                                    .tooltip("Create a Markdown note (⌘N)"),
                            )
                            .clicked()
                        {
                            self.show_new(None, None, None);
                        }
                        if ui
                            .add(
                                Action::new("Focus")
                                    .role(Role::Quiet)
                                    .toggle(self.focus)
                                    .tooltip("Hide side panels (⌘⇧F)"),
                            )
                            .clicked()
                        {
                            self.focus = !self.focus;
                        }
                    });
                });
            });
    }
    pub(super) fn navigation(&mut self, ctx: &egui::Context) {
        let mut selected = None;
        let mut bookmark = None;
        let bookmarks = (super::tags_view::view(ctx) == super::tags_view::BOOKMARKS)
            .then(|| self.bookmarks_state(ctx))
            .flatten();
        let pin_ids = self.pin_ids().to_vec();
        let pin_prefix = if pin_ids.is_empty() {
            0
        } else {
            pin_ids.len() + 2
        };
        let mut open = false;
        let mut create_notebook = false;
        egui::SidePanel::left("navigation")
            .default_width(220.0)
            .min_width(180.0)
            .max_width(320.0)
            // Appshell slice: glass while the window is translucent.
            .frame(egui::Frame::NONE.fill(desk()).inner_margin(egui::Margin {
                left: 10,
                right: 10,
                top: 12,
                bottom: 8,
            }))
            .show(ctx, |ui| {
                // The outline: which folders are open in this notebook.
                let tree_key = self.tree_key();
                let mut state: tree::TreeState =
                    ui.ctx().data(|d| d.get_temp(tree_key)).unwrap_or_default();
                let folder = self
                    .vault
                    .as_ref()
                    .and_then(|v| v.root().file_name())
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_else(|| "Notebook".into());
                let count = self.snapshot.as_ref().map(|s| s.notes.len()).unwrap_or(0);
                ui.horizontal(|ui| {
                    ui.add_space(4.0);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if !state.open.is_empty()
                            && chrome::icon_button(ui, Icon::Collapse, "Collapse all folders")
                                .clicked()
                        {
                            state.open.clear();
                            state.version += 1;
                        }
                        // Files slice: sort order and Expand all.
                        super::files_view::header(ui, &self.notebook_settings.settings.files);
                        ui.add_space(4.0);
                        ui.label(
                            RichText::new(format!(
                                "{count} note{}",
                                if count == 1 { "" } else { "s" }
                            ))
                            .size(11.5)
                            .color(muted()),
                        );
                        ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                            ui.add(
                                egui::Label::new(RichText::new(&folder).size(13.5).color(ink()))
                                    .truncate(),
                            )
                            .on_hover_text(folder.as_str());
                        });
                    });
                });
                ui.add_space(6.0);
                // Panes slice: the sidebar's views, each with a menu.
                self.side_switch(ui, super::nav::Side::Left);
                ui.add_space(6.0);
                // Reserve the footer from its actual contents, then let the list
                // occupy the remaining height. Recovery controls never share the
                // scroll area or depend on an assumed footer height.
                ui.with_layout(egui::Layout::bottom_up(egui::Align::Min), |ui| {
                    // One quiet row at normal widths; two stacked rows when narrow.
                    let row = ui.available_width() >= 190.0;
                    let mut footer = |ui: &mut egui::Ui| {
                        ui.spacing_mut().item_spacing = Vec2::new(2.0, 2.0);
                        if ui
                            .add_enabled(
                                self.busy.is_none(),
                                Action::new("Open folder…")
                                    .role(Role::Quiet)
                                    .small()
                                    .tooltip("Open a folder of Markdown notes"),
                            )
                            .clicked()
                        {
                            open = true;
                        }
                        if ui
                            .add_enabled(
                                self.busy.is_none(),
                                Action::new("New notebook…")
                                    .role(Role::Quiet)
                                    .small()
                                    .tooltip("Create a new notebook folder"),
                            )
                            .clicked()
                        {
                            create_notebook = true;
                        }
                    };
                    if row {
                        ui.horizontal(|ui| footer(ui));
                    } else {
                        footer(ui);
                    }
                    if !self.drafts.is_empty()
                        && ui
                            .link(
                                RichText::new(format!(
                                    "{} recovery draft{}",
                                    self.drafts.len(),
                                    if self.drafts.len() == 1 { "" } else { "s" }
                                ))
                                .size(12.0)
                                .color(red()),
                            )
                            .clicked()
                    {
                        self.recovery_open = true;
                    }
                    let (rule, _) = ui.allocate_exact_size(
                        Vec2::new(ui.available_width(), 7.0),
                        egui::Sense::hover(),
                    );
                    ui.painter()
                        .hline(rule.x_range(), rule.center().y, egui::Stroke::new(1.0, theme::rule()));
                    ui.allocate_ui_with_layout(
                        ui.available_size(),
                        egui::Layout::top_down(egui::Align::Min),
                        |ui| {
                            // Panes slice: a navigation pane shown in this sidebar.
                            if self.side_body(ui, super::nav::Side::Left) {
                                return;
                            }
                            let Some(s) = &self.snapshot else {
                                return;
                            };
                            if let Some(saved) = &bookmarks {
                                bookmark = super::bookmarks_view::bookmark_pane(
                                    ui,
                                    s,
                                    saved.as_ref().map(|b| &b.settings).map_err(String::as_str),
                                );
                                return;
                            }
                            if super::tags_view::showing(ui.ctx()) {
                                let buffers = &self.buffers;
                                selected = super::tags_view::tag_pane(
                                    ui,
                                    s,
                                    self.current.as_deref(),
                                    |id| buffers.get(id).is_some_and(EditBuffer::dirty),
                                );
                                return;
                            }
                            let shared = shared_titles(ui.ctx(), s);
                            if self.navigation_reveal {
                                // Open the folders around the note being shown.
                                if let Some(n) = self.current.as_deref().and_then(|id| s.note(id).ok()) {
                                    let mut changed = false;
                                    for folder in tree::ancestors(&n.path) {
                                        changed |= state.open.insert(folder);
                                    }
                                    if changed {
                                        state.version += 1;
                                    }
                                }
                            }
                            // Files slice: the tree comes from a directory listing
                            // (empty folders, every file type, sorting, exclusions).
                            let outline = super::files_view::tree(
                                ui.ctx(),
                                tree_key,
                                s,
                                &self.notebook_settings.settings.files,
                                &state.open,
                                state.version,
                            );
                            let current = self.current.as_deref();
                            let reveal = self
                                .navigation_reveal
                                .then(|| {
                                    pin_ids.iter().position(|id| current == Some(id)).map(|i| i + 1)
                                        .or_else(|| current.and_then(|c| outline.row_of_note(s, c)).map(|i| i + pin_prefix))
                                })
                                .flatten();
                            self.navigation_reveal = false;
                            let mut toggle = None;
                            ui.spacing_mut().item_spacing.y = ROW_GAP;
                            let stride = NOTE_ROW_HEIGHT + ui.spacing().item_spacing.y;
                            egui::ScrollArea::vertical()
                                .id_salt("note_list")
                                .auto_shrink([false, false])
                                .show_rows(ui, NOTE_ROW_HEIGHT, outline.rows.len() + pin_prefix, |ui, rows| {
                                    if let Some(index) = reveal {
                                        // Keep the pinned section's controls with the selected
                                        // row when both fit, including after a far-away reveal.
                                        let first = if index > 0 && index + 1 < pin_prefix
                                            && (index as f32 * stride + NOTE_ROW_HEIGHT) <= ui.clip_rect().height()
                                        { 0 } else { index };
                                        let top = ui.max_rect().top()
                                            + (first as f32 - rows.start as f32) * stride;
                                        ui.scroll_to_rect(
                                            egui::Rect::from_min_size(
                                                egui::pos2(ui.max_rect().left(), top),
                                                Vec2::new(ui.available_width(), (index - first) as f32 * stride + NOTE_ROW_HEIGHT),
                                            ),
                                            None,
                                        );
                                    }
                                    for index in rows {
                                        if pin_prefix > 0 && (index == 0 || index + 1 == pin_prefix) {
                                            ui.allocate_ui_with_layout(Vec2::new(ui.available_width(), NOTE_ROW_HEIGHT), egui::Layout::left_to_right(egui::Align::Center), |ui| {
                                                ui.add_space(6.0);
                                                section_label(ui, if index == 0 { "Pinned" } else { "All notes" });
                                                if index == 0 {
                                                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                                        if ui.add(Action::new("Arrange…").role(Role::Quiet).small().tooltip("Reorder or remove pinned notes")).clicked() {
                                                            self.pin_manager = true;
                                                        }
                                                    });
                                                }
                                            });
                                            continue;
                                        }
                                        if index < pin_prefix {
                                            match s.note(&pin_ids[index - 1]).ok() {
                                                Some(n) => {
                                                    let dirty = self.buffers.get(&n.id).is_some_and(EditBuffer::dirty);
                                                    let active = current == Some(&n.id);
                                                    let aside = aside(n, &shared);
                                                    let row = ui.push_id((true, &n.id), |ui| note_row(ui, n, active, dirty, aside.as_deref(), 0)).inner;
                                                    super::file_ops::note_menu(&row, &n.id);
                                                    if row.clicked() {
                                                        if super::tabs::command_click(ui) {
                                                            super::tabs::request_open(ui.ctx(), &n.id);
                                                        } else {
                                                            selected = Some(n.id.clone());
                                                        }
                                                    }
                                                }
                                                None => {
                                                    ui.allocate_ui_with_layout(Vec2::new(ui.available_width(), NOTE_ROW_HEIGHT), egui::Layout::left_to_right(egui::Align::Center), |ui| {
                                                        ui.add_space(10.0);
                                                        ui.label(RichText::new("Note unavailable").size(13.0).color(muted()))
                                                            .on_hover_text(format!("This pin is kept ({}). Use Arrange to remove it.", pin_ids[index - 1]));
                                                    });
                                                }
                                            }
                                            continue;
                                        }
                                        // Files slice: rows with icons, selection, dragging and menus.
                                        let buffers = &self.buffers;
                                        let dirty = |id: &str| buffers.get(id).is_some_and(EditBuffer::dirty);
                                        let node = &outline.model.nodes[outline.rows[index - pin_prefix]];
                                        let row = ui.push_id(("tree", &node.path), |ui| super::files_view::row(ui, s, &outline, index - pin_prefix, current, &dirty, &shared, &state.open)).inner;
                                        if let Some(path) = row.toggle {
                                            toggle = Some(path);
                                        }
                                        if let Some(id) = row.open_note {
                                            selected = Some(id);
                                        }
                                    }
                                });
                            if let Some(path) = toggle {
                                if !state.open.remove(&path) {
                                    state.open.insert(path);
                                }
                                state.version += 1;
                            }
                            ui.ctx().data_mut(|d| d.insert_temp(tree_key, state));
                        },
                    );
                });
            });
        if let Some(id) = selected {
            self.select(&id);
        }
        if let Some(action) = bookmark {
            self.run_bookmark(ctx, action);
        }
        if open {
            self.choose_notebook(ctx);
        }
        if create_notebook {
            self.new_notebook = Some(NewNotebook::default());
        }
    }
    pub(super) fn connections(&mut self, ctx: &egui::Context) {
        let mut selected = None;
        // Links slice: an unresolved link offers to create its note.
        let mut create: Option<(String, bool)> = None;
        let mut reference = None;
        let mut mention = None;
        let mut bookmark_heading: Option<(String, String)> = None;
        let mut open_file = None;
        egui::SidePanel::right("connections")
            .default_width(272.0)
            .min_width(230.0)
            .max_width(360.0)
            // Appshell slice: glass while the window is translucent.
            .frame(
                egui::Frame::NONE
                    .fill(rail_fill())
                    .inner_margin(egui::Margin {
                        left: 16,
                        right: 14,
                        top: 14,
                        bottom: 10,
                    }),
            )
            .show(ctx, |ui| {
                // Panes slice: the rail's views; another one may fill the rail.
                if self.rail_header(ui) {
                    return;
                }
                let Some(s) = &self.snapshot else {
                    return;
                };
                let Some(id) = &self.current else {
                    return;
                };
                if self.buffers.get(id).is_some_and(EditBuffer::dirty) {
                    ui.label(
                        RichText::new("Links update after saving")
                            .size(11.5)
                            .color(muted()),
                    );
                }
                ui.add_space(6.0);
                egui::ScrollArea::vertical()
                    .id_salt("connections_scroll")
                    .show(ui, |ui| {
                        // On this page: the note's headings, to jump within it.
                        let text = self
                            .buffers
                            .get(id)
                            .map(|b| b.text.as_str())
                            .or_else(|| s.note(id).ok().map(|n| n.text.as_str()))
                            .unwrap_or("");
                        let outline = outline_rows(ui.ctx(), id, text);
                        if !outline.is_empty() {
                            const SHOWN: usize = 60;
                            ui.horizontal(|ui| {
                                ui.label(RichText::new("On this page").size(12.5).color(muted()));
                                chrome::badge(ui, outline.len());
                            });
                            ui.spacing_mut().item_spacing.y = 0.0;
                            let top = outline.iter().map(|h| h.level).min().unwrap_or(1);
                            for (k, h) in outline.iter().take(SHOWN).enumerate() {
                                let depth = f32::from(h.level.saturating_sub(top).min(4));
                                let row = ui.push_id(("outline", k), |ui| {
                                    heading_row(ui, &h.title, depth * 12.0, h.level <= top + 1)
                                });
                                row.inner.context_menu(|ui| {
                                    if ui.button("Bookmark this heading").clicked() {
                                        bookmark_heading =
                                            Some((h.anchor.clone(), h.title.clone()));
                                        ui.close_menu();
                                    }
                                });
                                if row.inner.clicked() {
                                    selected = Some(id.clone());
                                    reference = Some((Some(h.anchor.clone()), false));
                                }
                            }
                            ui.spacing_mut().item_spacing.y = 6.0;
                            if outline.len() > SHOWN {
                                chrome::note(
                                    ui,
                                    &format!(
                                        "{} more headings in Read view",
                                        outline.len() - SHOWN
                                    ),
                                );
                            }
                            ui.add_space(14.0);
                        }
                        for (group, (incoming, label)) in
                            [(true, "Linked from"), (false, "Links in this note")]
                                .into_iter()
                                .enumerate()
                        {
                            let mut links = s.neighbors(id, incoming).unwrap_or_default();
                            // Graph slice: links to notebook files are listed under Files.
                            links.retain(|c| c.target_file.is_none());
                            // Panes slice: filter, sort, fold and context for Linked from.
                            if incoming {
                                super::nav::links::rail_options(
                                    ui,
                                    s,
                                    &mut links,
                                    &mut self.nav.links.rail,
                                );
                            }
                            ui.horizontal(|ui| {
                                ui.label(RichText::new(label).size(12.5).color(muted()));
                                chrome::badge(ui, links.len());
                            });
                            const PAGE_SIZE: usize = 20;
                            let last_page = links.len().saturating_sub(1) / PAGE_SIZE;
                            let page = &mut self.connection_pages[group];
                            *page = (*page).min(last_page);
                            if last_page > 0 {
                                ui.horizontal(|ui| {
                                    if ui
                                        .add_enabled(
                                            *page > 0,
                                            Action::new("Previous").role(Role::Quiet).small(),
                                        )
                                        .clicked()
                                    {
                                        *page -= 1;
                                    }
                                    if ui
                                        .add_enabled(
                                            *page < last_page,
                                            Action::new("Next").role(Role::Quiet).small(),
                                        )
                                        .clicked()
                                    {
                                        *page += 1;
                                    }
                                    ui.label(
                                        RichText::new(format!(
                                            "{}–{} of {}",
                                            *page * PAGE_SIZE + 1,
                                            ((*page + 1) * PAGE_SIZE).min(links.len()),
                                            links.len()
                                        ))
                                        .size(11.5)
                                        .color(muted()),
                                    );
                                });
                            }
                            ui.add_space(2.0);
                            if links.is_empty() {
                                ui.label(
                                    RichText::new(if incoming {
                                        "No incoming links yet."
                                    } else {
                                        "Add [[a note name]] to make a connection."
                                    })
                                    .size(13.0)
                                    .color(muted()),
                                );
                            }
                            for c in links.into_iter().skip(*page * PAGE_SIZE).take(PAGE_SIZE) {
                                let target = if incoming {
                                    Some(c.source_id.as_str())
                                } else {
                                    c.target_id.as_deref()
                                };
                                ui.spacing_mut().item_spacing.y = 2.0;
                                if let Some(n) = target.and_then(|id| s.note(id).ok()) {
                                    if ui
                                        .link(RichText::new(&n.title).size(14.0).color(blue()))
                                        .on_hover_text(&n.path)
                                        .clicked()
                                    {
                                        selected = Some(n.id.clone());
                                        reference = (!incoming).then(|| {
                                            (
                                                c.fragment.clone(),
                                                c.provenance == "explicit_wikilink",
                                            )
                                        });
                                    }
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(&n.path).size(11.0).color(muted()),
                                        )
                                        .truncate(),
                                    )
                                    .on_hover_text(&n.path);
                                } else {
                                    ui.label(RichText::new(&c.target_text).size(14.0));
                                    ui.label(
                                        RichText::new(if c.resolution == "ambiguous" {
                                            "More than one note matches"
                                        } else if connection_files::looks_like_file(&c.target_text)
                                        {
                                            "File not found"
                                        } else {
                                            "Note not found"
                                        })
                                        .size(11.5)
                                        .color(red()),
                                    );
                                    if !incoming
                                        && c.resolution == "missing"
                                        && ui
                                            .add(
                                                Action::new("Create this note")
                                                    .role(Role::Secondary)
                                                    .small(),
                                            )
                                            .clicked()
                                    {
                                        create = Some((
                                            c.target_text.split('#').next().unwrap_or("").into(),
                                            c.provenance == "explicit_wikilink",
                                        ));
                                    }
                                    for target in &c.candidates {
                                        if let Ok(n) = s.note(target) {
                                            if ui
                                                .add(
                                                    Action::new(&n.path)
                                                        .role(Role::Secondary)
                                                        .small(),
                                                )
                                                .clicked()
                                            {
                                                selected = Some(n.id.clone());
                                                reference = (!incoming).then(|| {
                                                    (
                                                        c.fragment.clone(),
                                                        c.provenance == "explicit_wikilink",
                                                    )
                                                });
                                            }
                                        }
                                    }
                                }
                                ui.add_space(2.0);
                                // Panes slice: folded, or more context, under Linked from.
                                if !incoming
                                    || super::nav::links::rail_lines(ui, s, c, &self.nav.links.rail)
                                {
                                    self.excerpt_cache.draw(ui, &c.excerpt);
                                }
                                ui.spacing_mut().item_spacing.y = 6.0;
                                ui.add_space(10.0);
                            }
                            ui.add_space(14.0);
                        }
                        open_file = connection_files::section(ui, s, id);
                        mention = super::mentions_view::section(ui, s, id);
                    });
            });
        if let Some(path) = open_file {
            self.open_notebook_file(ctx, &path);
        }
        if let (Some((anchor, title)), Some(note_id)) = (bookmark_heading, self.current.clone()) {
            self.toggle_bookmark(
                ctx,
                crate::bookmarks::Bookmark::Heading {
                    note_id,
                    anchor,
                    title,
                },
            );
        }
        if let (Some((target, wiki)), Some(source)) = (create, self.current.clone()) {
            self.offer_create(&source, &target, wiki);
        }
        match mention {
            Some(super::mentions_view::MentionAction::Open(id)) => selected = Some(id),
            Some(super::mentions_view::MentionAction::Link(source, range)) => {
                self.link_mention_in(ctx, &source, range);
            }
            None => {}
        }
        if let Some(id) = selected {
            if let Some((fragment, wiki)) = reference {
                self.select_reference(&id, fragment.as_deref(), wiki);
            } else {
                self.select(&id);
            }
        }
    }
    pub(super) fn document(&mut self, ctx: &egui::Context) {
        let mut link = None;
        let mut embed_note: Option<String> = None;
        let mut copy = None;
        let mut save = false;
        let mut history = false;
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE.fill(paper()))
            .show(ctx, |ui| {
                // Session slice: panes and tab bars; pages tabs add draw here.
                let Some(mut pane) = self.pane_frame(ui) else {
                    return;
                };
                let ui = &mut pane;
                if super::canvas_view::is_open(ui.ctx()) {
                    self.canvas_board(ui);
                    return;
                }
                if super::table::is_open(ui.ctx()) {
                    self.properties_table(ui);
                    return;
                }
                let Some(id) = self.current.clone() else {
                    egui::Frame::NONE
                        .inner_margin(egui::Margin::symmetric(40, 60))
                        .show(ui, |ui| {
                            ui.label(
                                RichText::new(if self.busy.is_some() {
                                    "Opening your notebook…"
                                } else {
                                    "A place for your next thought"
                                })
                                .size(24.0),
                            );
                            ui.add_space(8.0);
                            ui.label(
                                RichText::new(
                                    "Open a folder of Markdown files, or create your first note.",
                                )
                                .size(14.0)
                                .color(muted()),
                            );
                            ui.add_space(10.0);
                            if self.vault.is_some()
                                && ui
                                    .add(
                                        Action::new("Create a note")
                                            .role(Role::Primary)
                                            .icon(Icon::Plus),
                                    )
                                    .clicked()
                            {
                                self.show_new(None, None, None);
                            }
                        });
                    return;
                };
                let Some(b) = self.buffers.get(&id) else {
                    return;
                };
                let (dirty, path) = (b.dirty(), b.path.clone());
                self.tab_strip(ui);
                // One document bar for all three views: where you are on the
                // left; view, note actions and Save on the right.
                let bar = ui.allocate_ui_with_layout(
                    Vec2::new(ui.available_width(), theme::CONTROL + 10.0),
                    egui::Layout::right_to_left(egui::Align::Center),
                    |ui| {
                        // A narrow column (a split, a small window) keeps Save
                        // and the views; History and Pin stay in the palette.
                        let compact = ui.available_width() < 470.0;
                        ui.add_space(12.0);
                        // Render slice: the note's commands in a ⋯ menu.
                        self.note_actions_menu(ui, &id);
                        ui.add_space(4.0);
                        if ui
                            .add_enabled(
                                dirty && self.busy.is_none(),
                                Action::new("Save")
                                    .role(if dirty { Role::Primary } else { Role::Quiet })
                                    .tooltip("Save changes (⌘S)"),
                            )
                            .clicked()
                        {
                            save = true;
                        }
                        if !compact
                            && ui
                                .add_enabled(
                                    self.busy.is_none(),
                                    Action::new("History…")
                                        .role(Role::Quiet)
                                        .tooltip("Saved copies of this note"),
                                )
                                .clicked()
                        {
                            history = true;
                        }
                        let pinned = self.pin_ids().contains(&id);
                        if !compact
                            && ui
                                .add_enabled(
                                    self.busy.is_none() && self.pin_session.is_some(),
                                    Action::new(if pinned { "Pinned" } else { "Pin" })
                                        .role(Role::Quiet)
                                        .toggle(pinned)
                                        .tooltip(if pinned {
                                            "Remove this note from Pinned"
                                        } else {
                                            "Keep this note in Pinned"
                                        }),
                                )
                                .clicked()
                        {
                            self.change_pin(super::pins_view::PinAction::Toggle(id.clone()));
                        }
                        ui.add_space(6.0);
                        // Shell slice: no Graph switch while the graph is off.
                        let modes: &[(Mode, &str)] =
                            if super::shell_view::feature(ui.ctx(), "graph") {
                                &[
                                    (Mode::Write, "Write"),
                                    (Mode::Read, "Read"),
                                    (Mode::Map, "Graph"),
                                ]
                            } else {
                                &[(Mode::Write, "Write"), (Mode::Read, "Read")]
                            };
                        if let Some(mode) = chrome::segmented(ui, &mut self.mode, modes) {
                            if mode == Mode::Write {
                                self.editor_focus = true;
                            }
                        }
                        ui.add_space(6.0);
                        ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                            ui.add_space(12.0);
                            self.trail_controls(ui);
                            if dirty {
                                let (dot, _) = ui
                                    .allocate_exact_size(Vec2::new(8.0, 8.0), egui::Sense::hover());
                                ui.painter().circle_filled(dot.center(), 3.5, unsaved());
                            }
                            // Render slice: a breadcrumb; folders reveal in the tree.
                            self.breadcrumb(ui, &path, dirty);
                        });
                    },
                );
                ui.painter().hline(
                    bar.response.rect.x_range(),
                    bar.response.rect.bottom(),
                    egui::Stroke::new(1.0, rule()),
                );
                // Toolbar slice: the editing toolbar under the document bar.
                if self.mode == Mode::Write {
                    if let Some(id) = self.current.clone() {
                        self.toolbar_top(ui, &id, super::link_editor::editor_id(&id));
                    }
                }
                // Back/Forward in the bar may have changed the note this frame.
                // Draw the content (and apply any restored position) for the
                // note that is current now, never the one the bar started with.
                let Some(id) = self.current.clone() else {
                    return;
                };
                let Some(b) = self.buffers.get(&id) else {
                    return;
                };
                let (title, error) = (b.title.clone(), b.error.clone());
                if let Some(error) = error {
                    egui::Frame::NONE
                        .outer_margin(egui::Margin::symmetric(12, 8))
                        .fill(theme::danger_fill())
                        .stroke(egui::Stroke::new(1.0, theme::danger_border()))
                        .corner_radius(6)
                        .inner_margin(10)
                        .show(ui, |ui| {
                            ui.label(RichText::new(error).size(13.5).color(red()));
                            ui.horizontal_wrapped(|ui| {
                                if ui.add(Action::new("Save as a new note").small()).clicked() {
                                    copy = Some((id.clone(), self.buffers[&id].text.clone()));
                                }
                                if ui
                                    .add(Action::new("Reload disk version…").small())
                                    .clicked()
                                {
                                    self.reload_note = Some(id.clone());
                                }
                                if ui
                                    .add_enabled(
                                        self.busy.is_none(),
                                        Action::new("Retry save").small(),
                                    )
                                    .clicked()
                                {
                                    save = true;
                                }
                            });
                        });
                }
                let pending_jump = self.reader_jump.take().filter(|jump| jump.note_id == id);
                let jumping = pending_jump.is_some();
                if self.mode == Mode::Map {
                    self.graph(ui, &id);
                    return;
                }
                let mut navigation = super::reader::ReadNavigation::default();
                // Pictures resolve from this note's folder (images slice).
                let _pictures = super::images::NoteScope::enter(&self.buffers[&id].path);
                // Render slice: task boxes drawn now switch in this note.
                let _tasks = super::render::TaskScope::enter(&id, 0);
                if self.mode == Mode::Read {
                    let text = &self.buffers[&id].text;
                    let hash = crate::revision(text);
                    if self
                        .reader_cache
                        .as_ref()
                        .is_none_or(|(old, _)| old != &hash)
                    {
                        self.reader_cache = Some((hash, read_blocks(text)));
                    }
                    // Links slice: `#^name` jumps to a block.
                    let pending_jump = pending_jump.filter(|jump| {
                        !super::links_view::jump_to_block(
                            ui.ctx(),
                            &mut self.notice,
                            &self.reader_cache.as_ref().unwrap().1,
                            &jump.fragment,
                        )
                    });
                    if let Some(jump) = pending_jump {
                        match super::reader::resolve_anchor(
                            &self.reader_cache.as_ref().unwrap().1,
                            &jump.fragment,
                            jump.wiki,
                        ) {
                            Ok(target) => navigation = super::reader::ReadNavigation::new(target),
                            Err(error) => self.notice = Some(error.notice(&jump.fragment)),
                        }
                    }
                }
                ui.add_space(14.0);
                let available = ui.available_width() - 48.0;
                let width = if super::palette::view_flag(ui.ctx(), super::palette::VIEW_WIDE_TEXT) {
                    available.max(0.0)
                } else {
                    available.clamp(0.0, 720.0)
                };
                let inset = 24.0 + ((available - width) / 2.0).max(0.0);
                let restore = self.trail.restore.take();
                ui.horizontal_top(|ui| {
                    ui.add_space(inset);
                    ui.vertical(|ui| {
                        ui.set_width(width);
                        // Read shows the note's title above the rendered text; in
                        // Write the editor's first line is already the title.
                        let accessible = if self.mode == Mode::Read {
                            // Render slice: the inline title (the file name), when on.
                            let title_response = if self.inline_title_on() {
                                self.inline_title(ui, &id, 26.0)
                            } else {
                                ui.label(RichText::new(&title).size(26.0).color(ink()))
                            };
                            ui.add_space(10.0);
                            // Read an existing label node without changing its contents.
                            ui.ctx()
                                .accesskit_node_builder(title_response.id, |_| ())
                                .is_some()
                        } else {
                            false
                        };
                        if self.mode == Mode::Write {
                            // Render slice: the inline title above the writing.
                            if self.inline_title_on() {
                                self.inline_title(ui, &id, 21.0);
                            }
                            self.find_bar(ui, &id);
                        } else if self.mode == Mode::Read {
                            // Editing slice: find in Read view.
                            self.read_find_bar(ui);
                        }
                        let mut scroll = egui::ScrollArea::vertical()
                            .id_salt(("document_scroll", &id, self.mode == Mode::Write))
                            .auto_shrink([false, false]);
                        if let Some(y) = restore {
                            // Explicit travel supersedes any older heading animation
                            // or kinetic movement retained for this note's scroller.
                            let scroll_id = ui.make_persistent_id(egui::Id::new((
                                "document_scroll",
                                &id,
                                self.mode == Mode::Write,
                            )));
                            egui::scroll_area::State::default().store(ui.ctx(), scroll_id);
                            scroll = scroll.vertical_scroll_offset(y);
                        }
                        let output = scroll.show(ui, |ui| {
                            ui.set_width(width);
                            if self.mode == Mode::Write {
                                self.edit_note(ui, &id, width);
                            } else {
                                self.read_viewport.prepare(
                                    ui,
                                    &id,
                                    &self.reader_cache.as_ref().unwrap().0,
                                    self.reader_cache.as_ref().unwrap().1.len(),
                                    accessible,
                                );
                                navigation.begin(ui);
                                // Folded headings, by block index, for this note
                                // and text. A jump to a heading unfolds all.
                                let fold_key = egui::Id::new(("read_folds", &id));
                                let revision = self.reader_cache.as_ref().unwrap().0.clone();
                                let mut folds: (String, std::collections::BTreeSet<usize>) = ui
                                    .ctx()
                                    .data(|d| d.get_temp(fold_key))
                                    .filter(|(r, _): &(String, _)| *r == revision)
                                    .unwrap_or_else(|| (revision.clone(), Default::default()));
                                if jumping || super::render::footnote_jump_pending(ui.ctx(), &id) {
                                    folds.1.clear();
                                }
                                let mut toggle = None;
                                // Editing properties of a note that has none yet.
                                let mut new_properties = super::properties::editing(ui.ctx(), &id)
                                    && !self.reader_cache.as_ref().unwrap().1.iter().any(|b| {
                                        matches!(b, super::reader::ReadBlock::Properties(_))
                                    });
                                let title_first = self
                                    .reader_cache
                                    .as_ref()
                                    .unwrap()
                                    .1
                                    .first()
                                    .is_some_and(|b| b.is_title());
                                let mut property_edit = None;
                                // Links slice: see `skip_run` below.
                                let block_jump = super::links_view::block_scroll_pending(ui.ctx())
                                    || super::reader::read_find::scrolling(ui.ctx())
                                    || super::render::footnote_jump_pending(ui.ctx(), &id);
                                let mut i = 0;
                                while i < self.reader_cache.as_ref().unwrap().1.len() {
                                    // Under the title, like an existing card.
                                    if new_properties && (i > 0 || !title_first) {
                                        new_properties = false;
                                        property_edit = self.properties_card(ui, &id, &[]);
                                    }
                                    let blocks = &self.reader_cache.as_ref().unwrap().1;
                                    let block = &blocks[i];
                                    // Render slice: with the inline title, a first heading
                                    // that differs from the file name still shows.
                                    if i == 0
                                        && block.is_title()
                                        && (!self.inline_title_on()
                                            || super::render::title_repeats_name(
                                                block,
                                                &self.buffers[&id].path,
                                            ))
                                    {
                                        navigation.skip_title(ui);
                                        i += 1;
                                        continue;
                                    }
                                    // Links slice: a block jump draws every block until it scrolls.
                                    let skipped = if block_jump {
                                        0
                                    } else {
                                        self.read_viewport.skip_run(ui, blocks, i)
                                    };
                                    if skipped > 0 {
                                        i += skipped;
                                        continue;
                                    }
                                    let level = block.heading_level();
                                    // Render slice: Properties in document (hidden, source).
                                    if matches!(block, super::reader::ReadBlock::Properties(_))
                                        && self.properties_shown()
                                            != super::render::PropertiesMode::Visible
                                        && !super::properties::editing(ui.ctx(), &id)
                                    {
                                        if self.properties_shown()
                                            == super::render::PropertiesMode::Source
                                        {
                                            self.properties_source(ui, &id);
                                        }
                                        i += 1;
                                        continue;
                                    }
                                    if let super::reader::ReadBlock::Properties(rows) = block {
                                        let rows = rows.clone();
                                        let applied = ui
                                            .push_id(("read_block", &id, i), |ui| {
                                                self.properties_card(ui, &id, &rows)
                                            })
                                            .inner;
                                        if applied.is_some() {
                                            property_edit = applied;
                                        }
                                        i += 1;
                                        continue;
                                    }
                                    if let Some(embed) = block.embed_target() {
                                        let embed = embed.clone();
                                        // Render slice: `![[x.canvas]]` previews the board.
                                        if super::render::is_canvas(&embed.destination) {
                                            ui.push_id(("read_block", &id, i), |ui| {
                                                self.canvas_embed(ui, &embed)
                                            });
                                            i += 1;
                                            continue;
                                        }
                                        // Workflow slice: `![[x.base]]` shows the base's rows.
                                        if let Some((path, view)) =
                                            crate::workflow::base_embed(&embed.destination)
                                        {
                                            let opened = ui
                                                .push_id(("read_block", &id, i), |ui| {
                                                    self.base_embed(
                                                        ui,
                                                        super::bases_view::more::Embedded::File(
                                                            path, view,
                                                        ),
                                                    )
                                                })
                                                .inner;
                                            if opened.is_some() {
                                                embed_note = opened;
                                            }
                                            i += 1;
                                            continue;
                                        }
                                        let clicked = ui
                                            .push_id(("read_block", &id, i), |ui| {
                                                self.embed_card(ui, &embed)
                                            })
                                            .inner;
                                        match clicked {
                                            Some(super::preview::EmbedOpen::Link(l)) => {
                                                link = Some(l)
                                            }
                                            Some(super::preview::EmbedOpen::Note(n)) => {
                                                embed_note = Some(n)
                                            }
                                            None => {}
                                        }
                                        i += 1;
                                        continue;
                                    }
                                    // Workflow slice: a ```base block shows its rows.
                                    if let super::reader::ReadBlock::Code { language, text } = block
                                    {
                                        if language.trim().eq_ignore_ascii_case("base") {
                                            let text = text.clone();
                                            let opened = ui
                                                .push_id(("read_block", &id, i), |ui| {
                                                    self.base_embed(
                                                        ui,
                                                        super::bases_view::more::Embedded::Code(
                                                            text,
                                                        ),
                                                    )
                                                })
                                                .inner;
                                            if opened.is_some() {
                                                embed_note = opened;
                                            }
                                            i += 1;
                                            continue;
                                        }
                                    }
                                    let mark = super::reader::mark_before_marker(ui, blocks, i);
                                    // Editing slice: find matches in this block.
                                    super::reader::read_find::begin_block(ui.ctx(), i);
                                    let drawn = ui.push_id(("read_block", &id, i), |ui| {
                                        self.read_viewport.draw(ui, i, block, &mut navigation)
                                    });
                                    super::reader::read_find::block_drawn(
                                        ui,
                                        i,
                                        drawn.response.rect,
                                    );
                                    super::reader::marked(ui, mark);
                                    // Render slice: a footnote jump scrolls here.
                                    super::render::after_block(ui, &id, i, drawn.response.rect);
                                    if let Some(clicked) = drawn.inner {
                                        link = Some(clicked);
                                    }
                                    if let Some(level) = level {
                                        // Panes slice: the outline follows the reading position.
                                        super::nav::outline::saw_heading(
                                            ui.ctx(),
                                            &id,
                                            i,
                                            drawn.response.rect,
                                            ui.clip_rect().top(),
                                        );
                                        let folded = folds.1.contains(&i);
                                        if fold_toggle(ui, drawn.response.rect, folded, i).clicked()
                                        {
                                            toggle = Some(i);
                                        }
                                        if folded {
                                            // Skip to the next heading at this level or above.
                                            let mut j = i + 1;
                                            while j < blocks.len()
                                                && blocks[j]
                                                    .heading_level()
                                                    .is_none_or(|l| l > level)
                                            {
                                                j += 1;
                                            }
                                            i = j;
                                            continue;
                                        }
                                    }
                                    i += 1;
                                }
                                // A note that is only a title: the card goes after it.
                                if new_properties {
                                    property_edit = self.properties_card(ui, &id, &[]);
                                }
                                // Panes slice: linked mentions under the note (a setting).
                                self.backlinks_in_document(ui, &id);
                                // Apply property changes now the note is drawn.
                                if let Some(edit) = property_edit {
                                    let ctx = ui.ctx().clone();
                                    self.apply_edit(&ctx, &id, edit);
                                }
                                if let Some(at) = toggle {
                                    if !folds.1.remove(&at) {
                                        folds.1.insert(at);
                                    }
                                }
                                ui.ctx().data_mut(|d| d.insert_temp(fold_key, folds));
                            }
                            ui.add_space(80.0);
                        });
                        self.trail_scroll(&id, output.state.offset.y);
                    });
                });
            });
        if save {
            if let Some(id) = self.current.clone() {
                self.save(ctx, id);
            }
        }
        if history {
            self.show_history(ctx);
        }
        if let Some((id, text)) = copy {
            let draft = self.recovered_drafts.get(&id).cloned();
            self.show_new(Some(text), Some(id), draft);
        }
        if let Some(link) = link {
            // Links slice: ⌘-click opens a new tab; unresolved links offer a note.
            self.follow_read_link(ctx, &link);
        }
        if let Some(id) = embed_note {
            self.select(&id);
        }
        self.show_link_popup(ctx);
        self.link_preview(ctx);
    }
    fn graph(&mut self, ui: &mut egui::Ui, id: &str) {
        let Some(snapshot) = self.snapshot.clone() else {
            return;
        };
        // Files slice: excluded files stay out of the graph.
        let snapshot = self.graph_snapshot(snapshot);
        if let Some(action) = self
            .graph_canvas
            .show(ui, &snapshot, id, self.busy.is_none())
        {
            if let Some(path) = &action.file {
                // Graph slice: an attachment node opens its file.
                self.open_notebook_file(ui.ctx(), path);
            } else {
                self.select(&action.note_id);
                if action.open {
                    self.mode = Mode::Read;
                }
            }
        }
    }
    /// Graph slice: open a linked notebook file with the system.
    fn open_notebook_file(&mut self, ctx: &egui::Context, path: &str) {
        let opened = self
            .vault
            .as_ref()
            .is_some_and(|v| connection_files::open(ctx, v.root(), path));
        if !opened {
            self.notice = Some(format!("{path} is no longer a file in this notebook."));
        }
    }
    pub(super) fn status(&mut self, ctx: &egui::Context) {
        egui::TopBottomPanel::bottom("status")
            .exact_height(24.0)
            .frame(
                egui::Frame::NONE
                    // Appshell slice: glass while the window is translucent.
                    .fill(status_fill())
                    .inner_margin(egui::Margin::symmetric(14, 3)),
            )
            .show(ctx, |ui| {
                ui.horizontal_centered(|ui| {
                    if let Some(label) = &self.busy {
                        ui.add(egui::Spinner::new().size(12.0));
                        ui.label(RichText::new(label).size(11.5).color(muted()));
                    } else if let Some(b) =
                        self.current.as_ref().and_then(|id| self.buffers.get(id))
                    {
                        let (label, color) = if b.error.is_some() {
                            ("Needs attention", red())
                        } else if b.dirty() {
                            ("Unsaved writing", unsaved())
                        } else {
                            ("Saved", saved())
                        };
                        let (dot, _) =
                            ui.allocate_exact_size(Vec2::new(8.0, 8.0), egui::Sense::hover());
                        ui.painter().circle_filled(dot.center(), 3.5, color);
                        ui.label(RichText::new(label).size(11.5).color(color));
                    }
                    // Render slice: words, characters, the selection's counts,
                    // backlinks (the panes slice's count) and properties, cached.
                    self.status_counts(ui);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        // The right side keeps to the room the counts leave:
                        // its hints show only when they fit.
                        let clip = ui.clip_rect().intersect(ui.max_rect());
                        ui.set_clip_rect(clip);
                        let fits = |ui: &egui::Ui, text: &str| {
                            let width = ui.fonts(|f| {
                                f.layout_no_wrap(
                                    text.to_owned(),
                                    egui::FontId::proportional(11.5),
                                    Color32::PLACEHOLDER,
                                )
                                .size()
                                .x
                            });
                            ui.available_width() > width + 12.0
                        };
                        let place = if self.refresh_inflight.is_some() && self.busy.is_none() {
                            "Checking files…"
                        } else {
                            "Local Markdown"
                        };
                        if fits(ui, place) {
                            ui.label(RichText::new(place).size(11.5).color(muted()));
                        }
                        if self.mode == Mode::Write && self.current.is_some() {
                            ui.add_space(10.0);
                            let source = super::markdown_style::source_mode(ui.ctx());
                            if ui
                                .add(
                                    Action::new("Source mode")
                                        .role(Role::Quiet)
                                        .small()
                                        .toggle(source)
                                        .tooltip(if source {
                                            "Return to Live Preview"
                                        } else {
                                            "Show every Markdown mark while writing"
                                        }),
                                )
                                .clicked()
                            {
                                super::markdown_style::set_source_mode(ui.ctx(), !source);
                            }
                            ui.add_space(6.0);
                            if fits(ui, "Type [[ to link a note") {
                                ui.label(
                                    RichText::new("Type [[ to link a note")
                                        .size(11.5)
                                        .color(muted()),
                                );
                            }
                            // Vim slice: mode, keys being typed, command line.
                            self.vim_status(ui);
                        }
                    });
                });
            });
    }
}

impl NoteLabApp {
    pub(super) fn search_dialog(&mut self, ctx: &egui::Context) {
        // Search slice: a view (the Tags list) may ask for a query.
        self.take_search_request(ctx);
        if !self.search_open {
            return;
        }
        let mut open = true;
        let mut select = None;
        let mut gather = false;
        let mut bookmark_search = false;
        // Up/Down choose a result and Return opens it; the field keeps focus.
        let chosen = egui::Id::new("search_chosen");
        let mut index: usize = ctx.data(|d| d.get_temp(chosen)).unwrap_or(0);
        let (down, up) = ctx.input_mut(|i| {
            (
                i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowDown),
                i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowUp),
            )
        });
        let screen = ctx.screen_rect();
        chrome::dialog(
            ctx,
            "search_window",
            "Find a note",
            620.0,
            chrome::Place::Top((screen.height() * 0.12).clamp(40.0, 110.0)),
            Some(&mut open),
            |ui| {
                let input = ui.add(
                    chrome::text_field(&mut self.query, "Search titles, paths and text")
                        .id_salt("global_search"),
                );
                if self.search_focus {
                    input.request_focus();
                    self.search_focus = false;
                }
                let rev = self
                    .snapshot
                    .as_ref()
                    .map(|s| s.graph_revision.as_str())
                    .unwrap_or("");
                if input.changed() || self.search_revision != rev {
                    index = 0;
                    self.search_revision = rev.into();
                    // Search slice: the query language (desktop_search.rs).
                    self.run_search();
                    // Links slice: notes found by an alias.
                    self.alias_search_rows(ui.ctx());
                    // Files slice: excluded files are not listed.
                    self.hide_excluded_results();
                    // Panes slice: recent notes while empty; other files on request.
                    self.switcher_rows(ui.ctx());
                }
                let count = self.search_rows.len();
                if count > 0 {
                    if down {
                        index = (index + 1).min(count - 1);
                    }
                    if up {
                        index = index.saturating_sub(1);
                    }
                }
                index = index.min(count.saturating_sub(1));
                // Single-line TextEdit surrenders focus when Return is pressed.
                if input.lost_focus() && ctx.input(|i| i.key_pressed(egui::Key::Enter)) {
                    select = self.search_rows.get(index).map(|r| r.id.clone());
                }
                // Search slice: the query's error or summary, and "?" help.
                self.search_status(ui);
                ui.add_space(6.0);
                egui::ScrollArea::vertical()
                    .max_height((screen.height() - 300.0).clamp(140.0, 420.0))
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 2.0;
                        if self.search_state.help {
                            super::search::operator_help(ui);
                        }
                        for (k, row) in self.search_rows.iter().enumerate() {
                            let response = ui.push_id(&row.id, |ui| {
                                super::search::result_row(ui, k == index, row)
                            });
                            if (down || up) && k == index {
                                response.inner.scroll_to_me(None);
                            }
                            if response.inner.clicked() {
                                select = Some(row.id.clone());
                            }
                        }
                        if self.search_rows.is_empty() && self.search_state.error.is_none() {
                            ui.add_space(6.0);
                            chrome::note(ui, "No matching notes yet. Try a different word.");
                        }
                    });
                chrome::footer(ui, |ui| {
                    // Panes slice: list attachments and other files too.
                    self.switcher_footer(ui);
                    if ui
                        .add_enabled(
                            !self.query.trim().is_empty() && self.busy.is_none(),
                            Action::new("Gather linked evidence").role(Role::Quiet).small(),
                        )
                        .on_hover_text(
                            "Collect up to six cited passages using the current graph retrieval method",
                        )
                        .clicked()
                    {
                        gather = true;
                    }
                    if ui
                        .add_enabled(
                            !self.query.trim().is_empty() && self.busy.is_none(),
                            Action::new("Bookmark search").role(Role::Quiet).small(),
                        )
                        .on_hover_text("Keep this search in Bookmarks (sidebar)")
                        .clicked()
                    {
                        bookmark_search = true;
                    }
                    // The hint takes the room the buttons leave, shortened.
                    ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                        ui.add(
                            egui::Label::new(
                                RichText::new(
                                    "Up/Down to choose  ·  Return to open  ·  Esc to close",
                                )
                                .size(11.5)
                                .color(muted()),
                            )
                            .truncate(),
                        );
                    });
                });
            },
        );
        ctx.data_mut(|d| d.insert_temp(chosen, index));
        self.search_open &= open;
        // Panes slice: ⇧↵ creates a note, ⌘↵ or ⌘-click opens a new tab,
        // and a file row opens its file.
        let select = self.switcher_choice(ctx, select);
        if let Some(id) = select {
            // A canvas choosing a note card takes the choice instead.
            if !self.canvas_takes_choice(ctx, &id) {
                self.select(&id);
            }
            self.search_open = false;
        }
        if bookmark_search {
            let query = self.query.trim().to_owned();
            self.toggle_bookmark(ctx, crate::bookmarks::Bookmark::Search { query });
        }
        if gather {
            if let Some(s) = self.snapshot.clone() {
                let query = self.query.clone();
                self.evidence_query = query.clone();
                self.job(ctx, "Gathering evidence", move || {
                    AppEvent::Evidence(s.build_context(
                        &query,
                        Policy::GraphFixed,
                        RetrievalBudget::default(),
                    ))
                });
            }
        }
    }
    pub(super) fn new_dialog(&mut self, ctx: &egui::Context) {
        self.finish_created_link(ctx);
        let Some(d) = self.new_note.as_mut() else {
            return;
        };
        let activating = d.link.is_some() && self.new_focus;
        let mut open = true;
        let mut create = false;
        let mut cancel = false;
        let busy = self.busy.is_some();
        chrome::dialog(
            ctx,
            "new_note_window",
            "New note",
            440.0,
            chrome::Place::Centre,
            Some(&mut open),
            |ui| {
                ui.label(
                    RichText::new(if d.link.is_some() {
                        "Create a note and link it from your writing."
                    } else {
                        "Give this thought a name."
                    })
                    .size(14.5),
                );
                ui.add_space(8.0);
                let label = chrome::field_label(ui, "Name");
                let response = ui
                    .add(chrome::text_field(&mut d.path, "Note name"))
                    .labelled_by(label.id);
                if response.changed() {
                    d.edit_epoch = d.edit_epoch.wrapping_add(1);
                }
                if self.new_focus {
                    response.request_focus();
                    self.new_focus = false;
                }
                ui.add_space(2.0);
                chrome::note(
                    ui,
                    if d.link.is_some() {
                        "Use an existing folder. Adds an unsaved link here; undo keeps the new file."
                    } else {
                        "Saved as Markdown in this notebook. Use an existing parent folder."
                    },
                );
                if let Some(e) = &d.error {
                    ui.add_space(6.0);
                    ui.label(RichText::new(e).size(13.0).color(red()));
                }
                if busy {
                    ui.add_space(4.0);
                    chrome::note(ui, "Closing keeps any file whose creation finishes.");
                }
                chrome::footer(ui, |ui| {
                    create = ui
                        .add_enabled(
                            !busy && !d.path.trim().is_empty() && !activating,
                            Action::new("Create note").role(Role::Primary),
                        )
                        .clicked();
                    cancel = ui
                        .add(Action::new(if busy { "Close dialog" } else { "Cancel" }))
                        .clicked();
                });
                create = create
                    || (response.lost_focus()
                        && ctx.input(|i| {
                            i.events.iter().any(|e| {
                                matches!(
                                    e,
                                    egui::Event::Key {
                                        key: egui::Key::Enter,
                                        pressed: true,
                                        repeat: false,
                                        ..
                                    }
                                )
                            })
                        })
                        && !busy
                        && !activating
                        && !d.path.trim().is_empty());
                if !create
                    && response.lost_focus()
                    && ctx.input(|i| i.key_pressed(egui::Key::Enter))
                {
                    response.request_focus();
                }
            },
        );
        if !open
            || cancel
            || ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
        {
            self.new_note = None;
            return;
        }
        if create {
            self.start_note_creation(ctx);
        }
    }

    pub(super) fn leave_dialog(&mut self, ctx: &egui::Context) {
        let Some(destination) = self.leave.clone() else {
            return;
        };
        let mut action = 0;
        let quit = matches!(destination, Destination::Quit);
        let free = self.busy.is_none();
        chrome::dialog(
            ctx,
            "leave_window",
            "Keep your writing",
            520.0,
            chrome::Place::Centre,
            None,
            |ui| {
                ui.label(RichText::new("There is writing that has not been saved yet.").size(14.5));
                ui.add_space(2.0);
                chrome::note(
                    ui,
                    "Recovery drafts keep your edits separate from the Markdown files and can be restored when you reopen this notebook.",
                );
                chrome::footer(ui, |ui| {
                    let save = if quit {
                        "Save and close"
                    } else {
                        "Save and switch"
                    };
                    if ui
                        .add_enabled(free, Action::new(save).role(Role::Primary))
                        .clicked()
                    {
                        action = 1;
                    }
                    if ui.add(Action::new("Keep editing")).clicked() {
                        action = 3;
                    }
                    ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                        let keep = if quit {
                            "Keep recovery drafts and close"
                        } else {
                            "Keep recovery drafts and switch"
                        };
                        if ui
                            .add_enabled(free, Action::new(keep).role(Role::Quiet))
                            .clicked()
                        {
                            action = 2;
                        }
                    });
                });
            },
        );
        match action {
            1 => {
                self.leave = None;
                self.leave_after_saves = Some(destination);
            }
            2 => {
                self.leave = None;
                self.flush_drafts(ctx, destination);
            }
            3 => self.leave = None,
            _ => {}
        }
    }
    pub(super) fn recovery_dialog(&mut self, ctx: &egui::Context) {
        if !self.recovery_open {
            return;
        }
        let mut open = true;
        let mut recover = None;
        let mut copy = None;
        let mut later = false;
        chrome::dialog(
            ctx,
            "recovery_window",
            "Recover unsaved writing",
            540.0,
            chrome::Place::Centre,
            Some(&mut open),
            |ui| {
                chrome::note(ui, "These drafts were kept separately from your notes.");
                ui.add_space(8.0);
                egui::ScrollArea::vertical()
                    .max_height((ctx.screen_rect().height() - 260.0).clamp(120.0, 360.0))
                    .show(ui, |ui| {
                        for (i, d) in self.drafts.iter().enumerate() {
                            let note = self.snapshot.as_ref().and_then(|s| s.note(&d.note_id).ok());
                            egui::Frame::NONE
                                .fill(rail())
                                .stroke(egui::Stroke::new(1.0, rule()))
                                .corner_radius(8)
                                .inner_margin(egui::Margin::same(12))
                                .show(ui, |ui| {
                                    ui.set_width(ui.available_width());
                                    ui.label(
                                        RichText::new(
                                            note.map(|n| n.path.as_str())
                                                .unwrap_or("A note that was moved or removed"),
                                        )
                                        .size(14.5),
                                    );
                                    ui.label(
                                        RichText::new(d.text.chars().take(160).collect::<String>())
                                            .size(12.5)
                                            .color(muted()),
                                    );
                                    ui.add_space(6.0);
                                    ui.horizontal(|ui| {
                                        let can_recover = note.is_some()
                                            && self.busy.is_none()
                                            && !self.buffers.get(&d.note_id).is_some_and(EditBuffer::dirty);
                                        if ui.add_enabled(can_recover, Action::new("Recover draft").small())
                                            .on_disabled_hover_text("Save as a new note to preserve the writing already open, or wait for the current operation.")
                                            .clicked() {
                                            recover = Some(i);
                                        }
                                        if ui.add(Action::new("Save as a new note").role(Role::Quiet).small()).clicked() {
                                            copy = Some(i);
                                        }
                                    });
                                });
                            ui.add_space(8.0);
                        }
                    });
                chrome::footer(ui, |ui| {
                    later = ui.add(Action::new("Keep drafts for later")).clicked();
                });
            },
        );
        if later {
            self.recovery_open = false;
        }
        self.recovery_open &= open;
        if let Some(i) = recover {
            self.recover_draft(i);
        }
        if let Some(i) = copy {
            let d = self.drafts[i].clone();
            let receipt = RecoveryCopy::from(&d);
            self.show_new(Some(d.text), None, Some(receipt));
            self.recovery_open = false;
        }
    }
    pub(super) fn evidence_dialog(&mut self, ctx: &egui::Context) {
        let Some(bundle) = self.evidence.as_ref() else {
            return;
        };
        let mut open = true;
        let mut select = None;
        let screen = ctx.screen_rect();
        chrome::dialog(
            ctx,
            "evidence_window",
            "Collected evidence",
            720.0,
            chrome::Place::Centre,
            Some(&mut open),
            |ui| {
                ui.add(egui::Label::new(RichText::new(&self.evidence_query).size(15.0)).truncate())
                    .on_hover_text(&self.evidence_query);
                ui.horizontal(|ui| {
                    chrome::note(
                        ui,
                        &format!(
                            "{} passages · {} source words",
                            bundle.evidence.len(),
                            bundle.state.used_context_words
                        ),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.add(Action::new("Copy cited passages").small()).clicked() {
                            let text = bundle
                                .evidence
                                .iter()
                                .map(|e| {
                                    format!(
                                        "[{}:{}–{}]\n{}",
                                        e.citation.path,
                                        e.citation.line_start,
                                        e.citation.line_end,
                                        e.text
                                    )
                                })
                                .collect::<Vec<_>>()
                                .join("\n\n");
                            ctx.copy_text(text);
                        }
                    });
                });
                ui.add_space(6.0);
                // Bound the scroll region even before the floating window has a
                // persisted size. Longer passages must not grow it off-screen.
                egui::ScrollArea::vertical()
                    .max_height((screen.height() - 280.0).clamp(120.0, 460.0))
                    .show(ui, |ui| {
                        for e in &bundle.evidence {
                            ui.add_space(10.0);
                            if ui
                                .link(RichText::new(&e.citation.title).size(14.5).color(blue()))
                                .clicked()
                            {
                                select = Some(e.citation.note_id.clone());
                            }
                            let kind = if e.granularity == "heading_fragment" {
                                " · heading only"
                            } else {
                                ""
                            };
                            chrome::note(
                                ui,
                                &format!(
                                    "{} · lines {}–{}{}",
                                    e.citation.path,
                                    e.citation.line_start,
                                    e.citation.line_end,
                                    kind
                                ),
                            );
                            ui.add_space(2.0);
                            ui.label(RichText::new(&e.text).size(14.0));
                            ui.add_space(6.0);
                            ui.separator();
                        }
                        if bundle.evidence.is_empty() {
                            ui.label(
                                "No evidence matched this question. Try a more specific phrase.",
                            );
                        }
                    });
                ui.add_space(8.0);
                chrome::note(ui, "Source passages, not a generated answer. Review the evidence before drawing conclusions.");
            },
        );
        if !open {
            self.evidence = None;
        }
        if let Some(id) = select {
            self.select(&id);
            self.evidence = None;
            self.mode = Mode::Read;
        }
    }
    pub(super) fn reload_dialog(&mut self, ctx: &egui::Context) {
        let Some(id) = self.reload_note.clone() else {
            return;
        };
        let mut reload = false;
        let mut cancel = false;
        chrome::dialog(
            ctx,
            "reload_window",
            "Reload disk version?",
            480.0,
            chrome::Place::Centre,
            None,
            |ui| {
                ui.label(
                    RichText::new(
                        "This replaces the unsaved text in this editor with the last indexed disk version.",
                    )
                    .size(14.5),
                );
                ui.add_space(2.0);
                chrome::note(
                    ui,
                    "Save it as a new note first if you want to keep both versions.",
                );
                chrome::footer(ui, |ui| {
                    reload = ui
                        .add(Action::new("Reload disk version").role(Role::Primary))
                        .clicked();
                    cancel = ui.add(Action::new("Keep editing")).clicked();
                });
            },
        );
        if reload {
            if let Some(n) = self.snapshot.as_ref().and_then(|s| s.note(&id).ok()) {
                self.buffers.insert(id, EditBuffer::from_note(n));
                self.reader_cache = None;
            } else {
                self.notice =
                    Some("The file is no longer available. Save the writing as a new note.".into());
            }
            self.reload_note = None;
        }
        if cancel {
            self.reload_note = None;
        }
    }
}

#[cfg(test)]
#[path = "desktop_ui_redesign_tests.rs"]
mod redesign_tests;
