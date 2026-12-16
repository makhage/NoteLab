//! Canvas boards in the app. A board fills the document area: drag the
//! background (or scroll) to pan, pinch or Command-scroll to zoom. Cards
//! can be dragged; double-click a text card to edit it, a note card to open
//! the note, empty space for a new text card. Select a card and use Connect,
//! then click another card, to join them. Changes save shortly after they
//! are made, with a revision check against the file.
//!
//! Depth slice (`desktop_canvas_tools.rs`): drag from a card's side handle
//! to another card to connect chosen sides, drag a connection's end to
//! move it, right-click for colours, Shift-click or Shift-drag to select
//! many, ⌘A, ⌘G to group, Delete as one undo step, and drop files on the
//! board for cards.
use super::*;
use crate::canvas::{Canvas, Edge, Node};
use chrome::{Action, Role};
use std::collections::BTreeSet;

#[path = "desktop_canvas_tools.rs"]
mod tools;
pub(super) use tools::Dropped;
// Workflow slice: clipboard, arranging, snapping, PNG export, card kinds.
#[path = "desktop_canvas_more.rs"]
mod more;
pub(super) use more::jump_dialog;

const SAVE_AFTER: f64 = 0.8;
const NEW_CARD: (i64, i64) = (260, 120);

#[derive(Clone, Default)]
pub(super) struct Board {
    pub path: String,
    pub canvas: Canvas,
    /// Revision of the file as last read or written.
    pub revision: Option<String>,
    pub offset: Vec2,
    pub zoom: f32,
    pub selected: Option<String>,
    pub editing: Option<String>,
    pub connecting: Option<String>,
    pub dirty: bool,
    pub changed_at: f64,
    pub saving: bool,
    pub fitted: bool,
    /// Sub-unit drag movement not yet applied to integer positions.
    pub drag_rest: Vec2,
    /// A note card is being chosen in search.
    pub choosing_note: bool,
    /// Earlier states for undo, and undone states for redo.
    pub history: Vec<Canvas>,
    pub future: Vec<Canvas>,
    /// One gesture (a drag, an edit) makes one undo step.
    pub in_gesture: bool,
    /// A selected connection, and a label being typed for one.
    pub edge_selected: Option<String>,
    pub edge_label: Option<(String, String)>,
    /// Every selected card (`selected` is the last one picked).
    pub selection: BTreeSet<String>,
    /// A rubber band being dragged, from this board point.
    pub band: Option<Vec2>,
    /// A connection being drawn from a card's side handle: (card, side).
    pub linking: Option<(String, String)>,
    /// The card whose side handles show.
    pub handle_card: Option<String>,
    /// A connection's end being moved: (connection, its "to" end).
    pub moving_end: Option<(String, bool)>,
    /// The connection a right-click menu is for.
    pub menu_edge: Option<String>,
    /// A custom colour being typed in a menu.
    pub custom: String,
    /// Where the board was drawn last frame (dropped files land there).
    pub area: Option<egui::Rect>,
    /// Workflow slice: no changes for this session; drawn for an export
    /// (no toolbar, grid or handles); a dragged card's unsnapped place.
    pub read_only: bool,
    pub export: bool,
    pub drag_raw: Option<Vec2>,
}

/// Distance from `p` to the segment `a`–`z`.
fn to_segment(p: egui::Pos2, a: egui::Pos2, z: egui::Pos2) -> f32 {
    let d = z - a;
    let t = if d.length_sq() > 0.0 {
        ((p - a).dot(d) / d.length_sq()).clamp(0.0, 1.0)
    } else {
        0.0
    };
    (a + d * t - p).length()
}

/// Where each connection runs on screen: (edge index, from, to).
fn edge_lines(b: &Board, area: egui::Rect) -> Vec<(usize, egui::Pos2, egui::Pos2)> {
    let rects: std::collections::HashMap<&str, egui::Rect> = b
        .canvas
        .nodes
        .iter()
        .map(|n| (n.id.as_str(), b.rect(area, n)))
        .collect();
    b.canvas
        .edges
        .iter()
        .enumerate()
        .filter_map(|(i, e)| {
            let (from, to) = (
                rects.get(e.from_node.as_str())?,
                rects.get(e.to_node.as_str())?,
            );
            let (fs, ts) = facing(*from, *to);
            Some((
                i,
                side_point(*from, e.from_side.as_deref().unwrap_or(fs)),
                side_point(*to, e.to_side.as_deref().unwrap_or(ts)),
            ))
        })
        .collect()
}

fn key() -> egui::Id {
    egui::Id::new("canvas_board")
}
pub(super) fn board(ctx: &egui::Context) -> Option<Board> {
    ctx.data(|d| d.get_temp::<Option<Board>>(key())).flatten()
}
// Session slice: a canvas tab parks its board while another tab shows.
pub(super) fn store(ctx: &egui::Context, b: Option<Board>) {
    ctx.data_mut(|d| d.insert_temp(key(), b));
}
pub(super) fn is_open(ctx: &egui::Context) -> bool {
    board(ctx).is_some()
}
pub(super) fn close(ctx: &egui::Context) {
    store(ctx, None);
}

/// JSON Canvas preset colours, or a #rrggbb colour.
fn card_color(color: Option<&str>) -> Option<Color32> {
    let c = color?;
    let preset = match c {
        "1" => Some((224, 74, 74)),
        "2" => Some((227, 141, 52)),
        "3" => Some((219, 184, 46)),
        "4" => Some((70, 168, 95)),
        "5" => Some((58, 166, 186)),
        "6" => Some((145, 98, 214)),
        _ => None,
    };
    if let Some((r, g, b)) = preset {
        return Some(Color32::from_rgb(r, g, b));
    }
    let hex = c.strip_prefix('#').filter(|h| h.len() == 6)?;
    let v = u32::from_str_radix(hex, 16).ok()?;
    Some(Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8))
}

fn side_point(r: egui::Rect, side: &str) -> egui::Pos2 {
    match side {
        "top" => r.center_top(),
        "bottom" => r.center_bottom(),
        "left" => r.left_center(),
        _ => r.right_center(),
    }
}

/// The sides of `a` and `b` that face each other.
fn facing(a: egui::Rect, b: egui::Rect) -> (&'static str, &'static str) {
    let d = b.center() - a.center();
    if d.x.abs() * a.height().max(1.0) >= d.y.abs() * a.width().max(1.0) {
        if d.x >= 0.0 {
            ("right", "left")
        } else {
            ("left", "right")
        }
    } else if d.y >= 0.0 {
        ("bottom", "top")
    } else {
        ("top", "bottom")
    }
}

impl Board {
    fn to_screen(&self, area: egui::Rect, x: f32, y: f32) -> egui::Pos2 {
        area.center() + self.offset + Vec2::new(x, y) * self.zoom
    }
    fn to_world(&self, area: egui::Rect, p: egui::Pos2) -> Vec2 {
        (p - area.center() - self.offset) / self.zoom
    }
    fn rect(&self, area: egui::Rect, n: &Node) -> egui::Rect {
        egui::Rect::from_min_size(
            self.to_screen(area, n.x as f32, n.y as f32),
            Vec2::new(n.width as f32, n.height as f32) * self.zoom,
        )
    }
    /// Keep the state before a change, once per gesture.
    fn checkpoint(&mut self) {
        if !self.in_gesture {
            self.history.push(self.canvas.clone());
            if self.history.len() > 50 {
                self.history.remove(0);
            }
            self.future.clear();
            self.in_gesture = true;
        }
    }
    fn undo(&mut self, now: f64) -> bool {
        let Some(previous) = self.history.pop() else {
            return false;
        };
        self.future
            .push(std::mem::replace(&mut self.canvas, previous));
        self.after_history(now);
        true
    }
    fn redo(&mut self, now: f64) -> bool {
        let Some(next) = self.future.pop() else {
            return false;
        };
        self.history.push(std::mem::replace(&mut self.canvas, next));
        self.after_history(now);
        true
    }
    fn after_history(&mut self, now: f64) {
        let exists = |id: &Option<String>| {
            id.as_ref()
                .is_none_or(|id| self.canvas.nodes.iter().any(|n| n.id == *id))
        };
        if !exists(&self.selected) {
            self.selected = None;
        }
        let ids: BTreeSet<String> = self.canvas.nodes.iter().map(|n| n.id.clone()).collect();
        self.selection.retain(|id| ids.contains(id));
        self.editing = None;
        self.connecting = None;
        self.touch(now);
    }
    fn touch(&mut self, now: f64) {
        self.dirty = true;
        self.changed_at = now;
    }
    /// Zoom and centre so every card is visible.
    fn fit(&mut self, area: egui::Rect) {
        let Some(bounds) = self.canvas.nodes.iter().fold(None::<egui::Rect>, |acc, n| {
            let r = egui::Rect::from_min_size(
                egui::pos2(n.x as f32, n.y as f32),
                Vec2::new(n.width as f32, n.height as f32),
            );
            Some(acc.map_or(r, |a| a.union(r)))
        }) else {
            self.zoom = 1.0;
            self.offset = Vec2::ZERO;
            return;
        };
        let margin = 60.0;
        let zx = (area.width() - margin) / bounds.width().max(1.0);
        let zy = (area.height() - margin) / bounds.height().max(1.0);
        self.zoom = zx.min(zy).clamp(0.15, 1.2);
        self.offset = -bounds.center().to_vec2() * self.zoom;
    }
    fn add_card(&mut self, at: Vec2, kind: &str, now: f64) -> String {
        self.checkpoint();
        let id = self.canvas.fresh_id();
        let (w, h) = if kind == "file" { (400, 300) } else { NEW_CARD };
        // Step right of any card that is already there.
        let (mut x, y) = ((at.x as i64) - w / 2, (at.y as i64) - h / 2);
        for _ in 0..50 {
            let blocked = self
                .canvas
                .nodes
                .iter()
                .filter(|n| n.kind != "group")
                .find(|n| x < n.x + n.width && n.x < x + w && y < n.y + n.height && n.y < y + h);
            match blocked {
                Some(n) => x = n.x + n.width + 40,
                None => break,
            }
        }
        self.canvas.nodes.push(Node {
            id: id.clone(),
            kind: kind.into(),
            x,
            y,
            width: w,
            height: h,
            text: (kind == "text").then(String::new),
            ..Default::default()
        });
        self.select_only(&id);
        self.touch(now);
        id
    }
}

impl NoteLabApp {
    /// The notebook's canvases (read again every few seconds).
    pub(super) fn canvas_list(&mut self, ctx: &egui::Context) -> Vec<String> {
        let Some(v) = &self.vault else {
            return Vec::new();
        };
        let now = ctx.input(|i| i.time);
        let key = egui::Id::new("canvas_list");
        let cached: Option<(std::path::PathBuf, f64, Vec<String>)> = ctx.data(|d| d.get_temp(key));
        if let Some((root, at, list)) = &cached {
            if root == v.root() && now - at < 5.0 {
                return list.clone();
            }
        }
        let list = v.canvases().unwrap_or_default();
        ctx.data_mut(|d| d.insert_temp(key, (v.root().to_path_buf(), now, list.clone())));
        list
    }

    pub(super) fn open_canvas(&mut self, ctx: &egui::Context, path: &str) {
        // A base's last change is saved before the table makes way.
        if !self.settle_base(ctx) {
            return;
        }
        let Some(v) = &self.vault else {
            return;
        };
        match v.read_canvas(path) {
            Ok((canvas, revision)) => {
                super::table::store(ctx, Default::default());
                store(
                    ctx,
                    Some(Board {
                        path: path.to_owned(),
                        canvas,
                        revision: Some(revision),
                        zoom: 1.0,
                        ..Default::default()
                    }),
                );
            }
            Err(e) => self.notice = Some(format!("Could not open {path}: {e}")),
        }
    }

    /// Create "Untitled canvas.canvas" (or the next free name) and open it.
    pub(super) fn new_canvas(&mut self, ctx: &egui::Context) {
        let Some(v) = self.vault.clone() else {
            return;
        };
        let taken: Vec<String> = v
            .canvases()
            .unwrap_or_default()
            .into_iter()
            .map(|p| p.to_lowercase())
            .collect();
        // Workflow slice: in the folder for new canvases (made when needed).
        let folder = crate::settings::clean_folder(&self.notebook_settings.settings.canvas.folder)
            .unwrap_or_default();
        let prefix = if folder.is_empty() {
            String::new()
        } else {
            format!("{folder}/")
        };
        let path = std::iter::once(format!("{prefix}Untitled canvas.canvas"))
            .chain((2..).map(|n| format!("{prefix}Untitled canvas {n}.canvas")))
            .find(|p| !taken.contains(&p.to_lowercase()))
            .unwrap_or_default();
        if !folder.is_empty() && !v.root().join(&folder).is_dir() {
            if let Err(e) = v.make_folders(&folder) {
                self.notice = Some(format!("Could not make the folder {folder}: {e}"));
                return;
            }
        }
        match v.save_canvas(&path, None, &Canvas::default()) {
            Ok(_) => {
                ctx.data_mut(|d| {
                    d.remove::<(std::path::PathBuf, f64, Vec<String>)>(egui::Id::new("canvas_list"))
                });
                self.open_canvas(ctx, &path);
                self.notice = Some(format!(
                    "Made {path}. Double-click the board to add a card."
                ));
            }
            Err(e) => self.notice = Some(format!("Could not make a canvas: {e}")),
        }
    }

    pub(super) fn canvas_saved(
        &mut self,
        ctx: &egui::Context,
        path: String,
        result: crate::Result<String>,
    ) {
        let Some(mut b) = board(ctx).filter(|b| b.path == path) else {
            return;
        };
        b.saving = false;
        match result {
            Ok(revision) => b.revision = Some(revision),
            Err(e) => {
                self.notice = Some(format!(
                    "The canvas was not saved: {e}. Close and reopen it to load the file's current version."
                ));
            }
        }
        store(ctx, Some(b));
    }

    /// A note chosen in search while the board asked for a note card:
    /// add the card and say so. Returns false when no card was asked for.
    pub(super) fn canvas_takes_choice(&mut self, ctx: &egui::Context, note_id: &str) -> bool {
        let Some(mut b) = board(ctx).filter(|b| b.choosing_note) else {
            return false;
        };
        let Some(path) = self
            .snapshot
            .as_ref()
            .and_then(|s| s.note(note_id).ok())
            .map(|n| n.path.clone())
        else {
            return false;
        };
        let now = ctx.input(|i| i.time);
        let at = -b.offset / b.zoom;
        let id = b.add_card(at, "file", now);
        if let Some(n) = b.canvas.nodes.iter_mut().find(|n| n.id == id) {
            n.file = Some(path);
            n.text = None;
        }
        b.choosing_note = false;
        store(ctx, Some(b));
        true
    }

    /// Closing search without a choice ends the note-card request.
    pub(super) fn update_canvas(&mut self, ctx: &egui::Context) {
        if let Some(mut b) = board(ctx).filter(|b| b.choosing_note) {
            if !self.search_open {
                b.choosing_note = false;
                store(ctx, Some(b));
            }
        }
    }

    /// The board, filling the document area.
    pub(super) fn canvas_board(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let Some(mut b) = board(&ctx) else {
            return;
        };
        let now = ctx.input(|i| i.time);
        let mut close = false;
        let mut open_note: Option<String> = None;
        // Workflow slice: settings, the state before this frame (a
        // read-only board never keeps a change), and the toolbar's extras.
        let settings = self.notebook_settings.settings.canvas.clone();
        let frozen = b.read_only.then(|| b.canvas.clone());
        let mut export = false;
        let mut jump = false;
        // Toolbar.
        if !b.export {
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                ui.add_space(14.0);
                let name = b
                    .path
                    .rsplit('/')
                    .next()
                    .unwrap_or(&b.path)
                    .trim_end_matches(".canvas")
                    .to_owned();
                // A long name is shortened; the buttons wrap onto more rows
                // in a narrow window instead of running over the name.
                let room = (ui.available_width() * 0.35).max(90.0);
                ui.allocate_ui_with_layout(
                    egui::vec2(room, 24.0),
                    egui::Layout::left_to_right(egui::Align::Center),
                    |ui| {
                        ui.add(
                            egui::Label::new(RichText::new(&name).size(17.0).color(ink()))
                                .truncate(),
                        )
                        .on_hover_text(&b.path);
                    },
                );
                ui.label(
                    RichText::new(if b.saving || b.dirty {
                        "Saving…"
                    } else {
                        "Saved"
                    })
                    .size(12.0)
                    .color(muted()),
                );
                ui.with_layout(
                    egui::Layout::right_to_left(egui::Align::Center).with_main_wrap(true),
                    |ui| {
                        ui.add_space(12.0);
                        if chrome::icon_button(ui, chrome::Icon::Close, "Close the canvas")
                            .clicked()
                        {
                            close = true;
                        }
                        if ui
                            .add(Action::new("Fit").role(Role::Quiet).small())
                            .clicked()
                        {
                            b.fitted = false;
                        }
                        // Workflow slice: read-only, export, groups, arranging.
                        if ui
                            .add(
                                Action::new("Read-only")
                                    .role(Role::Quiet)
                                    .small()
                                    .toggle(b.read_only)
                                    .tooltip(
                                        "Look around without changing the board (this session)",
                                    ),
                            )
                            .clicked()
                        {
                            b.read_only = !b.read_only;
                            b.editing = None;
                            b.connecting = None;
                        }
                        ui.menu_button("More", |ui| {
                            ui.set_min_width(190.0);
                            if ui
                                .add_enabled(
                                    !b.canvas.nodes.is_empty(),
                                    egui::Button::new("Export as image (PNG)"),
                                )
                                .clicked()
                            {
                                export = true;
                                ui.close_menu();
                            }
                            if ui.button("Jump to group…").clicked() {
                                jump = true;
                                ui.close_menu();
                            }
                        });
                        more::arrange_menu(ui, &mut b, now);
                        let has = b.selected.is_some() && !b.read_only;
                        let any = has || (!b.selection.is_empty() && !b.read_only);
                        if ui
                            .add_enabled(any, Action::new("Delete").role(Role::Quiet).small())
                            .clicked()
                        {
                            b.delete_selection(now);
                        }
                        if ui
                    .add_enabled(
                        any,
                        Action::new("Group selection")
                            .role(Role::Quiet)
                            .small()
                            .tooltip(
                            "⌘G. Shift-drag on the board or Shift-click cards to select several",
                        ),
                    )
                    .clicked()
                {
                    b.group_selection(now);
                }
                        if ui
                            .add_enabled(
                                has,
                                Action::new(if b.connecting.is_some() {
                                    "Click a card…"
                                } else {
                                    "Connect"
                                })
                                .role(Role::Quiet)
                                .small()
                                .tooltip("Then click the card to connect to"),
                            )
                            .clicked()
                        {
                            b.connecting = if b.connecting.is_some() {
                                None
                            } else {
                                b.selected.clone()
                            };
                        }
                        if ui
                            .add_enabled(
                                !b.read_only,
                                Action::new("Note card…").role(Role::Quiet).small(),
                            )
                            .clicked()
                        {
                            b.choosing_note = true;
                            self.query.clear();
                            self.search_revision.clear();
                            self.show_search();
                        }
                        if ui
                            .add_enabled(
                                !b.read_only,
                                Action::new("Text card").role(Role::Quiet).small(),
                            )
                            .clicked()
                        {
                            let at = -b.offset / b.zoom;
                            let id = b.add_card(at, "text", now);
                            b.editing = Some(id);
                        }
                    },
                );
            });
            ui.add_space(6.0);
        }
        let area = ui.available_rect_before_wrap();
        b.area = Some(area);
        if !b.fitted && area.width() > 10.0 {
            b.fit(area);
            b.fitted = true;
        }
        let painter = ui.painter_at(area);
        painter.rect_filled(area, 0.0, theme::canvas());
        // Dot grid, following the pan and zoom (not in an exported picture).
        let step = 40.0 * b.zoom;
        if step > 8.0 && !b.export {
            let origin = area.center() + b.offset;
            let start = egui::pos2(
                area.left() + (origin.x - area.left()).rem_euclid(step),
                area.top() + (origin.y - area.top()).rem_euclid(step),
            );
            let mut y = start.y;
            while y < area.bottom() {
                let mut x = start.x;
                while x < area.right() {
                    painter.circle_filled(egui::pos2(x, y), 1.0, theme::grid());
                    x += step;
                }
                y += step;
            }
        }
        // The background: pan, zoom, double-click for a card, click to deselect.
        let background = ui.interact(
            area,
            ui.id().with("canvas_background"),
            egui::Sense::click_and_drag(),
        );
        // Shift-drag draws a rubber band; a plain drag pans.
        if background.drag_started() && ctx.input(|i| i.modifiers.shift) {
            if let Some(p) = ctx.input(|i| i.pointer.press_origin()) {
                b.band = Some(b.to_world(area, p));
            }
        }
        if background.dragged() && b.band.is_none() {
            b.offset += background.drag_delta();
        }
        if ui.rect_contains_pointer(area) {
            let (scroll, zoom, command) =
                ctx.input(|i| (i.smooth_scroll_delta, i.zoom_delta(), i.modifiers.command));
            let pointer = ctx.pointer_hover_pos().unwrap_or(area.center());
            // Workflow slice: the scroll wheel zooms when set to, ⌘ then pans.
            let wheel_zooms = (settings.scroll == "zoom") != command;
            let factor = if wheel_zooms && scroll.y != 0.0 {
                (scroll.y / 300.0).exp()
            } else {
                zoom
            };
            if (factor - 1.0).abs() > 1e-4 {
                let world = b.to_world(area, pointer);
                b.zoom = (b.zoom * factor).clamp(0.1, 3.0);
                b.offset = pointer - area.center() - world * b.zoom;
            } else if scroll != Vec2::ZERO {
                b.offset += scroll;
            }
        }
        // A click near a connection selects it; a double-click edits its label.
        let near_edge = background.interact_pointer_pos().and_then(|p| {
            edge_lines(&b, area)
                .into_iter()
                .map(|(i, a, z)| (i, to_segment(p, a, z)))
                .filter(|(_, d)| *d <= 6.0)
                .min_by(|x, y| x.1.total_cmp(&y.1))
                .map(|(i, _)| b.canvas.edges[i].id.clone())
        });
        if background.double_clicked() {
            if let Some(edge) = near_edge.filter(|_| !b.read_only) {
                let label = b
                    .canvas
                    .edges
                    .iter()
                    .find(|e| e.id == edge)
                    .and_then(|e| e.label.clone())
                    .unwrap_or_default();
                b.edge_selected = Some(edge.clone());
                b.edge_label = Some((edge, label));
            } else if let Some(p) = background.interact_pointer_pos().filter(|_| !b.read_only) {
                let at = b.to_world(area, p);
                let id = b.add_card(at, "text", now);
                b.editing = Some(id);
            }
        } else if background.clicked() {
            b.clear_selection();
            b.editing = None;
            b.connecting = None;
            b.edge_label = None;
            b.edge_selected = near_edge;
        }
        // Right-click: a connection's colours, or board actions.
        if background.secondary_clicked() {
            let p = ctx.input(|i| i.pointer.interact_pos());
            b.menu_edge = p.and_then(|p| {
                edge_lines(&b, area)
                    .into_iter()
                    .map(|(i, a, z)| (i, to_segment(p, a, z)))
                    .filter(|(_, d)| *d <= 6.0)
                    .min_by(|x, y| x.1.total_cmp(&y.1))
                    .map(|(i, _)| b.canvas.edges[i].id.clone())
            });
            if let Some(e) = &b.menu_edge {
                b.edge_selected = Some(e.clone());
            }
        }
        let mut edge_colour: Option<(String, Option<String>)> = None;
        let mut edge_arrows: Option<(String, crate::canvas_ops::Arrows)> = None;
        background.context_menu(|ui| match b.menu_edge.clone() {
            Some(_) if b.read_only => {
                ui.label("The canvas is read-only.");
            }
            Some(edge) => {
                ui.label(RichText::new("Connection colour").size(12.0).color(muted()));
                if let Some(choice) = tools::colour_menu(ui, &mut b.custom) {
                    edge_colour = Some((edge.clone(), choice));
                    ui.close_menu();
                }
                // Workflow slice: arrowheads.
                let current = b
                    .canvas
                    .edges
                    .iter()
                    .find(|e| e.id == edge)
                    .map_or(crate::canvas_ops::Arrows::OneWay, crate::canvas_ops::arrows);
                if let Some(kind) = more::arrow_menu(ui, current) {
                    edge_arrows = Some((edge, kind));
                }
            }
            None => {
                if ui.button("Select all cards").clicked() {
                    b.select_all();
                    ui.close_menu();
                }
                if ui
                    .add_enabled(
                        !b.selected_ids().is_empty() && !b.read_only,
                        egui::Button::new("Group selected cards"),
                    )
                    .clicked()
                {
                    b.group_selection(now);
                    ui.close_menu();
                }
            }
        });
        if let Some((edge, colour)) = edge_colour {
            b.set_color(&[], Some(&edge), colour, now);
        }
        if let Some((edge, kind)) = edge_arrows {
            b.set_edge_arrows(&edge, kind, now);
        }
        // Edges under the cards.
        let rects: std::collections::HashMap<String, egui::Rect> = b
            .canvas
            .nodes
            .iter()
            .map(|n| (n.id.clone(), b.rect(area, n)))
            .collect();
        for e in &b.canvas.edges {
            let (Some(from), Some(to)) = (rects.get(&e.from_node), rects.get(&e.to_node)) else {
                continue;
            };
            let (fs, ts) = facing(*from, *to);
            let a = side_point(*from, e.from_side.as_deref().unwrap_or(fs));
            let z = side_point(*to, e.to_side.as_deref().unwrap_or(ts));
            let picked = b.edge_selected.as_deref() == Some(e.id.as_str());
            let color = if picked {
                blue()
            } else {
                card_color(e.color.as_deref()).unwrap_or(theme::slate())
            };
            let width = (1.6 * b.zoom).clamp(1.0, 3.0) + if picked { 1.5 } else { 0.0 };
            let stroke = egui::Stroke::new(width, color);
            painter.line_segment([a, z], stroke);
            // Workflow slice: arrowheads at either end (`fromEnd`/`toEnd`).
            let (start_arrow, end_arrow) = crate::canvas_ops::arrow_ends(e);
            let size = (10.0 * b.zoom).clamp(5.0, 14.0);
            for (on, tip, from) in [(end_arrow, z, a), (start_arrow, a, z)] {
                if on && (tip - from).length() > 1.0 {
                    let dir = (tip - from).normalized();
                    let normal = Vec2::new(-dir.y, dir.x);
                    painter.add(egui::Shape::convex_polygon(
                        vec![
                            tip,
                            tip - dir * size + normal * size * 0.5,
                            tip - dir * size - normal * size * 0.5,
                        ],
                        color,
                        egui::Stroke::NONE,
                    ));
                }
            }
            if let Some(label) = e.label.as_deref().filter(|_| b.zoom > 0.4) {
                let galley = painter.layout_no_wrap(
                    label.to_owned(),
                    egui::FontId::proportional(12.0 * b.zoom.clamp(0.6, 1.4)),
                    muted(),
                );
                let at = egui::Rect::from_center_size(a + (z - a) / 2.0, galley.size());
                painter.rect_filled(at.expand2(Vec2::new(4.0, 1.0)), 4.0, theme::canvas());
                painter.galley(at.min, galley, muted());
            }
        }
        // Cards: groups first, then the rest, so cards sit above groups.
        let mut order: Vec<usize> = (0..b.canvas.nodes.len()).collect();
        order.sort_by_key(|&i| b.canvas.nodes[i].kind != "group");
        let s = self.snapshot.clone();
        let mut drag_move: Option<(usize, Vec2)> = None;
        let mut clicked: Option<String> = None;
        let mut double: Option<usize> = None;
        let mut edit_done = false;
        let mut card_colour: Option<(String, Option<String>)> = None;
        // Workflow slice: a card's heading, a card to make a note of, a file to open.
        let mut card_heading: Option<(String, Option<String>)> = None;
        let mut convert: Option<String> = None;
        let mut open_file: Option<String> = None;
        let zoom = b.zoom;
        let font = move |size: f32| egui::FontId::proportional(size * zoom);
        for &i in &order {
            let n = b.canvas.nodes[i].clone();
            let r = b.rect(area, &n);
            if !r.intersects(area) {
                continue;
            }
            let selected = b.is_selected(&n.id);
            let accent = card_color(n.color.as_deref());
            let response = ui.interact(
                r,
                ui.id().with(("canvas_card", &n.id)),
                egui::Sense::click_and_drag(),
            );
            response.widget_info(|| {
                egui::WidgetInfo::labeled(egui::WidgetType::Button, true, tools::card_name(&n))
            });
            // Right-click: colours, for this card or the selection it is in.
            if response.secondary_clicked() && !b.is_selected(&n.id) {
                b.select_only(&n.id);
            }
            response.context_menu(|ui| {
                if b.read_only {
                    ui.label("The canvas is read-only.");
                    return;
                }
                ui.label(RichText::new("Card colour").size(12.0).color(muted()));
                if let Some(choice) = tools::colour_menu(ui, &mut b.custom) {
                    card_colour = Some((n.id.clone(), choice));
                    ui.close_menu();
                }
                // Workflow slice: make a note of a text card; one heading of a note.
                let note_text = n.file.as_deref().and_then(|f| {
                    s.as_ref()?
                        .notes
                        .iter()
                        .find(|x| x.path.eq_ignore_ascii_case(f))
                        .map(|x| x.text.as_str())
                });
                let (heading, conv) = more::card_menu(ui, &n, note_text, b.read_only);
                if let Some(h) = heading {
                    card_heading = Some((n.id.clone(), h));
                }
                if conv {
                    convert = Some(n.id.clone());
                }
            });
            if n.kind == "group" {
                let fill = accent.unwrap_or(theme::slate()).gamma_multiply(0.08);
                painter.rect(
                    r,
                    8.0,
                    fill,
                    egui::Stroke::new(
                        if selected { 2.0 } else { 1.0 },
                        if selected {
                            blue()
                        } else {
                            theme::rule_strong()
                        },
                    ),
                    egui::StrokeKind::Inside,
                );
                if let Some(label) = &n.label {
                    painter.text(
                        r.left_top() + Vec2::new(4.0, -4.0),
                        egui::Align2::LEFT_BOTTOM,
                        label,
                        font(14.0),
                        muted(),
                    );
                }
            } else {
                painter.rect(
                    r,
                    8.0 * b.zoom.min(1.0),
                    theme::surface(),
                    egui::Stroke::new(
                        if selected { 2.0 } else { 1.0 },
                        if selected {
                            blue()
                        } else {
                            accent.unwrap_or(theme::rule_strong())
                        },
                    ),
                    egui::StrokeKind::Inside,
                );
                if let Some(c) = accent {
                    painter.rect_filled(
                        egui::Rect::from_min_size(
                            r.min,
                            Vec2::new(r.width(), (4.0 * b.zoom).max(2.0)),
                        ),
                        0.0,
                        c,
                    );
                }
                let inner = r.shrink(12.0 * b.zoom);
                let editing = b.editing.as_deref() == Some(n.id.as_str());
                if editing && n.kind == "text" {
                    let mut text = n.text.clone().unwrap_or_default();
                    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(inner));
                    let edit = child.add(
                        egui::TextEdit::multiline(&mut text)
                            .id(ui.id().with(("canvas_edit", &n.id)))
                            .frame(false)
                            .font(font(15.0))
                            .desired_width(inner.width())
                            .desired_rows(3),
                    );
                    edit.request_focus();
                    if edit.changed() {
                        b.checkpoint();
                        b.canvas.nodes[i].text = Some(text);
                        b.touch(now);
                    }
                    if ctx.input(|i| i.key_pressed(egui::Key::Escape)) || edit.lost_focus() {
                        edit_done = true;
                    }
                } else if n.kind == "file"
                    && n.file.as_deref().is_some_and(|f| {
                        super::images::is_picture(f)
                            && super::images::canvas_picture(
                                &ctx,
                                &painter.with_clip_rect(r),
                                f,
                                inner,
                            )
                    })
                {
                    // A picture card shows its picture (images slice).
                } else if b.zoom > 0.3
                    && n.kind == "file"
                    && n.file.as_deref().is_some_and(|f| {
                        super::media::canvas_file(&ctx, &painter.with_clip_rect(r), f, inner)
                    })
                {
                    // Media slice: a PDF card shows its page.
                } else if b.zoom > 0.3
                    && n.kind == "file"
                    && n.file.as_deref().is_some_and(|f| {
                        crate::canvas_ops::FileKind::of(f) != crate::canvas_ops::FileKind::Note
                    })
                {
                    // Workflow slice: PDF, sound, video and other files, with Open.
                    let f = n.file.clone().unwrap_or_default();
                    if more::media_card(ui, &painter, inner, &f, b.zoom, !b.export) {
                        open_file = Some(f);
                    }
                } else if b.zoom > 0.3 {
                    let (title, body) = match n.kind.as_str() {
                        "file" => {
                            let note = n.file.as_deref().and_then(|f| {
                                s.as_ref()?
                                    .notes
                                    .iter()
                                    .find(|x| x.path.eq_ignore_ascii_case(f))
                            });
                            match note {
                                Some(note) => {
                                    let text = self
                                        .buffers
                                        .get(&note.id)
                                        .map_or(note.text.as_str(), |b| b.text.as_str());
                                    // Workflow slice: narrowed to a heading (`subpath`).
                                    let (title, body) = more::note_card_text(&note.title, text, &n);
                                    (Some(title), body)
                                }
                                None => (
                                    Some(n.file.clone().unwrap_or_default()),
                                    "This file is not a note in this notebook.".to_owned(),
                                ),
                            }
                        }
                        "link" => (Some(n.url.clone().unwrap_or_default()), String::new()),
                        _ => (
                            None,
                            reader::preview_text(n.text.as_deref().unwrap_or(""), 2_000),
                        ),
                    };
                    let mut y = inner.top();
                    if let Some(title) = title {
                        let galley = painter.layout(
                            title,
                            egui::FontId::proportional(16.0 * b.zoom),
                            if n.kind == "link" { blue() } else { ink() },
                            inner.width(),
                        );
                        let h = galley.size().y;
                        painter.with_clip_rect(inner).galley(
                            egui::pos2(inner.left(), y),
                            galley,
                            ink(),
                        );
                        y += h + 6.0 * b.zoom;
                    }
                    let body = if body.is_empty() && n.kind == "text" {
                        "Double-click to write".to_owned()
                    } else {
                        body
                    };
                    let galley = painter.layout(
                        body,
                        font(14.0),
                        if n.text.as_deref().is_some_and(|t| !t.is_empty()) || n.kind != "text" {
                            ink()
                        } else {
                            muted()
                        },
                        inner.width(),
                    );
                    painter.with_clip_rect(inner).galley(
                        egui::pos2(inner.left(), y),
                        galley,
                        ink(),
                    );
                }
            }
            if response.dragged() && b.editing.as_deref() != Some(n.id.as_str()) {
                drag_move = Some((i, response.drag_delta()));
            }
            if response.double_clicked() {
                double = Some(i);
            } else if response.clicked() {
                clicked = Some(n.id.clone());
            }
        }
        if edit_done {
            b.editing = None;
        }
        if let Some((id, heading)) = card_heading {
            b.set_card_heading(&id, heading.as_deref(), now);
        }
        if let Some(id) = convert {
            self.convert_card(&ctx, &b, &id);
        }
        if let Some(f) = open_file {
            super::images::open_notebook_file(&ctx, &f);
        }
        // The selected card's corner handle resizes it.
        if let Some((id, colour)) = card_colour {
            let ids = if b.is_selected(&id) && b.selected_ids().len() > 1 {
                b.selected_ids()
            } else {
                vec![id]
            };
            b.set_color(&ids, None, colour, now);
        }
        let mut resize: Option<(usize, Vec2)> = None;
        if b.editing.is_none() && b.selected_ids().len() <= 1 && !b.read_only && !b.export {
            if let Some(i) = b
                .selected
                .as_ref()
                .and_then(|id| b.canvas.nodes.iter().position(|n| n.id == *id))
            {
                let r = b.rect(area, &b.canvas.nodes[i]);
                let handle = egui::Rect::from_center_size(r.right_bottom(), Vec2::splat(14.0));
                let grip = ui.interact(handle, ui.id().with("canvas_resize"), egui::Sense::drag());
                grip.widget_info(|| {
                    egui::WidgetInfo::labeled(egui::WidgetType::Button, true, "Resize card")
                });
                painter.rect_filled(handle.shrink(3.0), 2.0, blue());
                if grip.dragged() {
                    resize = Some((i, grip.drag_delta()));
                    drag_move = None;
                }
            }
        }
        if !b.read_only && !b.export {
            tools::handles(&ctx, ui, &mut b, area, &painter, now);
        }
        if b.linking.is_some() || b.moving_end.is_some() {
            drag_move = None;
        }
        if let Some((i, delta)) = resize {
            let total = b.drag_rest + delta / b.zoom;
            let (dw, dh) = (total.x.trunc() as i64, total.y.trunc() as i64);
            b.drag_rest = total - Vec2::new(dw as f32, dh as f32);
            if dw != 0 || dh != 0 {
                b.checkpoint();
                let n = &mut b.canvas.nodes[i];
                n.width = (n.width + dw).max(80);
                n.height = (n.height + dh).max(40);
                b.touch(now);
            }
        }
        if let Some((i, delta)) = drag_move.filter(|_| !b.read_only) {
            // Workflow slice: the card follows the pointer from where the
            // drag began, then snaps (grid, other cards) as set; Option
            // places it freely.
            let (x0, y0) = (b.canvas.nodes[i].x, b.canvas.nodes[i].y);
            let raw = b.drag_raw.unwrap_or(Vec2::new(x0 as f32, y0 as f32)) + delta / b.zoom;
            b.drag_raw = Some(raw);
            let free = ctx.input(|i| i.modifiers.alt);
            let (x, y) = b.snapped(
                i,
                raw,
                settings.snap_to_grid && !free,
                settings.snap_to_cards && !free,
            );
            let (dx, dy) = (x - x0, y - y0);
            if dx != 0 || dy != 0 {
                b.checkpoint();
                let moved = b.canvas.nodes[i].id.clone();
                // The selection moves together (when the card is part of
                // it); a group carries the cards inside it.
                if !b.is_selected(&moved) || b.selected_ids().len() < 2 {
                    b.select_only(&moved);
                }
                for j in b.moving_set(i) {
                    b.canvas.nodes[j].x += dx;
                    b.canvas.nodes[j].y += dy;
                }
                b.touch(now);
            }
        } else if resize.is_none() {
            b.drag_rest = Vec2::ZERO;
            b.drag_raw = None;
        }
        if let Some(id) = clicked {
            let shift = ctx.input(|i| i.modifiers.shift);
            match b.connecting.take() {
                Some(from) if from != id => {
                    let edge = Edge {
                        id: b.canvas.fresh_id(),
                        from_node: from,
                        to_node: id.clone(),
                        ..Default::default()
                    };
                    b.checkpoint();
                    b.canvas.edges.push(edge);
                    b.touch(now);
                }
                _ => {}
            }
            if shift {
                b.toggle_selected(&id);
            } else {
                b.select_only(&id);
            }
            b.edge_selected = None;
        }
        if let Some(i) = double {
            let n = &b.canvas.nodes[i];
            match n.kind.as_str() {
                "text" if !b.read_only => b.editing = Some(n.id.clone()),
                "file" => {
                    open_note = n.file.as_deref().and_then(|f| {
                        s.as_ref()?
                            .notes
                            .iter()
                            .find(|x| x.path.eq_ignore_ascii_case(f))
                            .map(|x| x.id.clone())
                    });
                    // A picture or other file opens with the system (images slice).
                    if open_note.is_none() {
                        if let Some(f) = n.file.as_deref() {
                            super::images::open_notebook_file(&ctx, f);
                        }
                    }
                }
                "link" => {
                    if let Some(url) = n
                        .url
                        .as_deref()
                        .filter(|u| u.starts_with("https://") || u.starts_with("http://"))
                    {
                        ctx.open_url(egui::OpenUrl::new_tab(url));
                    }
                }
                _ => {}
            }
        }
        // Delete removes the selected cards (not while typing in one), as
        // one undo step; ⌘A selects every card; ⌘G groups the selection.
        if b.editing.is_none() && b.edge_label.is_none() && ctx.memory(|m| m.focused().is_none()) {
            if ctx
                .input(|i| i.key_pressed(egui::Key::Delete) || i.key_pressed(egui::Key::Backspace))
                && !b.read_only
            {
                b.delete_selection(now);
            }
            if ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::A)) {
                b.select_all();
            }
            if ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::G))
                && !b.read_only
            {
                b.group_selection(now);
            }
        }
        // Workflow slice: ⌘C, ⌘X, ⌘V and ⌘D.
        if !b.export {
            more::clipboard_keys(&ctx, &mut b, area, now);
        }
        // Typing a connection's label: Return keeps it, Escape cancels.
        if let Some((edge, mut typed)) = b.edge_label.clone() {
            let line = edge_lines(&b, area)
                .into_iter()
                .find(|(i, _, _)| b.canvas.edges[*i].id == edge);
            match line {
                Some((_, a, z)) => {
                    let at =
                        egui::Rect::from_center_size(a + (z - a) / 2.0, Vec2::new(160.0, 26.0));
                    let field = ui.put(
                        at,
                        egui::TextEdit::singleline(&mut typed)
                            .id(ui.id().with(("edge_label", &edge)))
                            .hint_text("Label"),
                    );
                    field.request_focus();
                    if ctx.input(|i| i.key_pressed(egui::Key::Enter)) {
                        b.checkpoint();
                        if let Some(e) = b.canvas.edges.iter_mut().find(|e| e.id == edge) {
                            let t = typed.trim();
                            e.label = (!t.is_empty()).then(|| t.to_owned());
                        }
                        b.touch(now);
                        b.edge_label = None;
                    } else if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
                        b.edge_label = None;
                    } else {
                        b.edge_label = Some((edge, typed));
                    }
                }
                None => b.edge_label = None,
            }
        }
        // Delete removes a selected connection.
        if b.selected.is_none()
            && b.selection.is_empty()
            && b.edge_label.is_none()
            && !b.read_only
            && ctx.memory(|m| m.focused().is_none())
            && ctx
                .input(|i| i.key_pressed(egui::Key::Delete) || i.key_pressed(egui::Key::Backspace))
        {
            if let Some(edge) = b.edge_selected.take() {
                b.checkpoint();
                b.canvas.edges.retain(|e| e.id != edge);
                b.touch(now);
            }
        }
        // Undo and redo, outside text editing.
        if b.editing.is_none() && b.edge_label.is_none() && !b.read_only {
            let redo = ctx.input_mut(|i| {
                i.consume_key(
                    egui::Modifiers::COMMAND | egui::Modifiers::SHIFT,
                    egui::Key::Z,
                )
            });
            let undo =
                !redo && ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::Z));
            if redo {
                b.redo(now);
            } else if undo {
                b.undo(now);
            }
        }
        // A gesture ends when the pointer is up and no card is being typed in.
        if !ctx.input(|i| i.pointer.any_down()) && b.editing.is_none() {
            b.in_gesture = false;
        }
        // Workflow slice: a read-only board keeps no change made this frame.
        if let Some(before) = frozen {
            if b.read_only && b.canvas != before {
                b.canvas = before;
            }
        }
        if export || jump {
            store(&ctx, Some(b.clone()));
            if export {
                self.export_canvas_png(&ctx);
            }
            if jump {
                self.run_canvas_act(&ctx, super::workflow_view::Act::CanvasJump);
            }
        }
        if b.canvas.nodes.is_empty() && !b.export {
            painter.text(
                area.center(),
                egui::Align2::CENTER_CENTER,
                "Double-click to add a card",
                egui::FontId::proportional(15.0),
                muted(),
            );
        }
        // Save shortly after changes, one write at a time.
        let ready = b.dirty
            && !b.saving
            && self.busy.is_none()
            && (close || now - b.changed_at >= SAVE_AFTER);
        if ready {
            if let Some(v) = self.vault.clone() {
                let (path, expected, canvas) =
                    (b.path.clone(), b.revision.clone(), b.canvas.clone());
                b.dirty = false;
                b.saving = true;
                self.job(&ctx, "Saving canvas", move || {
                    AppEvent::FileOp(super::file_ops::Outcome::CanvasSaved {
                        result: v.save_canvas(&path, expected.as_deref(), &canvas),
                        path,
                    })
                });
            }
        } else if b.dirty {
            ctx.request_repaint_after(std::time::Duration::from_secs_f64(SAVE_AFTER));
        }
        if close && !b.dirty {
            store(&ctx, None);
            return;
        }
        if let Some(id) = open_note {
            store(&ctx, None);
            self.select(&id);
            self.mode = Mode::Read;
            return;
        }
        store(&ctx, Some(b));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colours_sides_and_fitting() {
        assert_eq!(card_color(Some("4")), Some(Color32::from_rgb(70, 168, 95)));
        assert_eq!(
            card_color(Some("#102030")),
            Some(Color32::from_rgb(16, 32, 48))
        );
        assert_eq!(card_color(Some("teal")), None);
        let a = egui::Rect::from_min_size(egui::pos2(0.0, 0.0), Vec2::splat(100.0));
        let right = a.translate(Vec2::new(300.0, 20.0));
        let below = a.translate(Vec2::new(10.0, 300.0));
        assert_eq!(facing(a, right), ("right", "left"));
        assert_eq!(facing(a, below), ("bottom", "top"));
        let (p, q) = (egui::pos2(0.0, 0.0), egui::pos2(100.0, 0.0));
        assert_eq!(to_segment(egui::pos2(50.0, 5.0), p, q), 5.0);
        assert_eq!(to_segment(egui::pos2(-3.0, 4.0), p, q), 5.0);
        let mut b = Board {
            zoom: 1.0,
            ..Default::default()
        };
        b.canvas.nodes.push(Node {
            id: "a".into(),
            kind: "text".into(),
            x: 1000,
            y: 1000,
            width: 200,
            height: 100,
            ..Default::default()
        });
        let area = egui::Rect::from_min_size(egui::pos2(0.0, 0.0), Vec2::new(800.0, 600.0));
        b.fit(area);
        let r = b.rect(area, &b.canvas.nodes[0]);
        assert!(area.contains_rect(r), "{r:?}");
        assert!((r.center() - area.center()).length() < 1.0);
        // Undo and redo step through whole changes.
        let cards = b.canvas.nodes.len();
        b.in_gesture = false;
        let id = b.add_card(Vec2::new(0.0, 0.0), "text", 1.0);
        b.in_gesture = false;
        assert_eq!(b.canvas.nodes.len(), cards + 1);
        assert!(b.undo(2.0) && b.canvas.nodes.len() == cards);
        assert!(b.redo(3.0) && b.canvas.nodes.iter().any(|n| n.id == id));
        b.canvas.remove_node(&id);
        b.history.clear();
        // A new card never lands on top of another.
        let id = b.add_card(Vec2::new(1100.0, 1050.0), "text", 0.0);
        let new = b.canvas.nodes.iter().find(|n| n.id == id).unwrap();
        assert!(new.x >= 1200 + 40, "{}", new.x);
    }
}
