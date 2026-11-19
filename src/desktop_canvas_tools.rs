//! Canvas depth (depth slice): connections whose sides are chosen by
//! dragging from a card's side handle (and changed by dragging a
//! connection's end), colours from a right-click menu, selecting many
//! cards (Shift-click, a Shift-drag rubber band, ⌘A), moving them together,
//! grouping them (⌘G), deleting them as one undo step, and files dropped on
//! the board becoming cards.
use super::*;
use crate::storage::Attached;
use std::collections::BTreeSet;

pub(super) const SIDES: [&str; 4] = ["top", "right", "bottom", "left"];
/// The six JSON Canvas preset colours, by code.
pub(super) const PRESETS: [(&str, &str); 6] = [
    ("1", "Red"),
    ("2", "Orange"),
    ("3", "Yellow"),
    ("4", "Green"),
    ("5", "Cyan"),
    ("6", "Purple"),
];
/// Space around the cards a new group holds.
const GROUP_PAD: i64 = 30;
/// Files taken from one drop, at most.
const MAX_DROPPED: usize = 20;

/// The side of `r` nearest to `p`.
pub(super) fn nearest_side(r: egui::Rect, p: egui::Pos2) -> &'static str {
    let d = [
        ("top", (p.y - r.top()).abs()),
        ("right", (p.x - r.right()).abs()),
        ("bottom", (p.y - r.bottom()).abs()),
        ("left", (p.x - r.left()).abs()),
    ];
    d.iter()
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map_or("right", |x| x.0)
}

/// `#rrggbb` (or `rrggbb`, or `#rgb`), lower-cased, when valid.
pub(super) fn valid_hex(text: &str) -> Option<String> {
    let t = text.trim().trim_start_matches('#');
    let full: String = match t.len() {
        3 => t.chars().flat_map(|c| [c, c]).collect(),
        6 => t.to_owned(),
        _ => return None,
    };
    full.chars()
        .all(|c| c.is_ascii_hexdigit())
        .then(|| format!("#{}", full.to_lowercase()))
}

/// A card's accessible name, as the board labels it.
pub(super) fn card_name(n: &Node) -> String {
    format!(
        "{} card {}",
        n.kind,
        n.text
            .as_deref()
            .or(n.file.as_deref())
            .or(n.label.as_deref())
            .unwrap_or("")
    )
}

fn inside(c: &Node, g: &Node) -> bool {
    c.x >= g.x && c.y >= g.y && c.x + c.width <= g.x + g.width && c.y + c.height <= g.y + g.height
}

impl Board {
    pub(super) fn is_selected(&self, id: &str) -> bool {
        self.selection.contains(id) || self.selected.as_deref() == Some(id)
    }
    pub(super) fn select_only(&mut self, id: &str) {
        self.selection = BTreeSet::from([id.to_owned()]);
        self.selected = Some(id.to_owned());
    }
    pub(super) fn clear_selection(&mut self) {
        self.selection.clear();
        self.selected = None;
    }
    /// Shift-click: add the card, or take it out.
    pub(super) fn toggle_selected(&mut self, id: &str) {
        if let Some(s) = self.selected.clone() {
            self.selection.insert(s);
        }
        if self.selection.remove(id) {
            if self.selected.as_deref() == Some(id) {
                self.selected = self.selection.iter().next_back().cloned();
            }
        } else {
            self.selection.insert(id.to_owned());
            self.selected = Some(id.to_owned());
        }
    }
    /// Every selected card, in board order.
    pub(super) fn selected_ids(&self) -> Vec<String> {
        self.canvas
            .nodes
            .iter()
            .filter(|n| self.is_selected(&n.id))
            .map(|n| n.id.clone())
            .collect()
    }
    pub(super) fn select_all(&mut self) {
        self.selection = self.canvas.nodes.iter().map(|n| n.id.clone()).collect();
        self.selected = None;
        self.edge_selected = None;
    }
    /// A rubber band (world coordinates): cards it touches, groups it holds.
    pub(super) fn select_in(&mut self, band: egui::Rect) {
        self.selection = self
            .canvas
            .nodes
            .iter()
            .filter(|n| {
                let r = egui::Rect::from_min_size(
                    egui::pos2(n.x as f32, n.y as f32),
                    Vec2::new(n.width as f32, n.height as f32),
                );
                if n.kind == "group" {
                    band.contains_rect(r)
                } else {
                    band.intersects(r)
                }
            })
            .map(|n| n.id.clone())
            .collect();
        self.selected = (self.selection.len() == 1)
            .then(|| self.selection.iter().next().cloned())
            .flatten();
        self.edge_selected = None;
    }
    /// Remove every selected card (and their connections) as one step.
    pub(super) fn delete_selection(&mut self, now: f64) -> bool {
        let ids = self.selected_ids();
        if ids.is_empty() {
            return false;
        }
        self.checkpoint();
        for id in &ids {
            self.canvas.remove_node(id);
        }
        self.clear_selection();
        self.touch(now);
        true
    }
    /// A group card around the selected cards. Returns its id.
    pub(super) fn group_selection(&mut self, now: f64) -> Option<String> {
        let ids = self.selected_ids();
        let chosen: Vec<&Node> = self
            .canvas
            .nodes
            .iter()
            .filter(|n| ids.contains(&n.id))
            .collect();
        let x0 = chosen.iter().map(|n| n.x).min()?;
        let y0 = chosen.iter().map(|n| n.y).min()?;
        let x1 = chosen.iter().map(|n| n.x + n.width).max()?;
        let y1 = chosen.iter().map(|n| n.y + n.height).max()?;
        if self.canvas.nodes.len() >= crate::canvas::MAX_NODES {
            return None;
        }
        self.checkpoint();
        let id = self.canvas.fresh_id();
        // First in the list, so it sits beneath the cards it holds.
        self.canvas.nodes.insert(
            0,
            Node {
                id: id.clone(),
                kind: "group".into(),
                x: x0 - GROUP_PAD,
                y: y0 - GROUP_PAD,
                width: x1 - x0 + 2 * GROUP_PAD,
                height: y1 - y0 + 2 * GROUP_PAD,
                label: Some("Group".into()),
                ..Default::default()
            },
        );
        self.select_only(&id);
        self.touch(now);
        Some(id)
    }
    /// Cards that move when card `i` is dragged: the selection (when `i`
    /// is part of a larger one) or `i`, plus whatever groups among them hold.
    pub(super) fn moving_set(&self, i: usize) -> Vec<usize> {
        let id = &self.canvas.nodes[i].id;
        let mut chosen: BTreeSet<usize> = if self.is_selected(id) && self.selected_ids().len() > 1 {
            (0..self.canvas.nodes.len())
                .filter(|&j| self.is_selected(&self.canvas.nodes[j].id))
                .collect()
        } else {
            BTreeSet::from([i])
        };
        let groups: Vec<usize> = chosen
            .iter()
            .copied()
            .filter(|&j| self.canvas.nodes[j].kind == "group")
            .collect();
        for g in groups {
            let group = &self.canvas.nodes[g];
            for (j, c) in self.canvas.nodes.iter().enumerate() {
                if j != g && inside(c, group) {
                    chosen.insert(j);
                }
            }
        }
        chosen.into_iter().collect()
    }
    /// A connection between two cards' chosen sides.
    pub(super) fn connect(
        &mut self,
        from: &str,
        from_side: &str,
        to: &str,
        to_side: &str,
        now: f64,
    ) -> Option<String> {
        if from == to || self.canvas.edges.len() >= crate::canvas::MAX_EDGES {
            return None;
        }
        self.checkpoint();
        let id = self.canvas.fresh_id();
        self.canvas.edges.push(Edge {
            id: id.clone(),
            from_node: from.to_owned(),
            from_side: Some(from_side.to_owned()),
            to_node: to.to_owned(),
            to_side: Some(to_side.to_owned()),
            ..Default::default()
        });
        self.touch(now);
        Some(id)
    }
    /// Move one end of a connection to a card's side.
    pub(super) fn move_end(
        &mut self,
        edge: &str,
        to_end: bool,
        node: &str,
        side: &str,
        now: f64,
    ) -> bool {
        let Some(e) = self.canvas.edges.iter().find(|e| e.id == edge) else {
            return false;
        };
        let other = if to_end { &e.from_node } else { &e.to_node };
        let same = if to_end {
            e.to_node == node && e.to_side.as_deref() == Some(side)
        } else {
            e.from_node == node && e.from_side.as_deref() == Some(side)
        };
        if other == node || same {
            return false;
        }
        self.checkpoint();
        if let Some(e) = self.canvas.edges.iter_mut().find(|e| e.id == edge) {
            if to_end {
                e.to_node = node.to_owned();
                e.to_side = Some(side.to_owned());
            } else {
                e.from_node = node.to_owned();
                e.from_side = Some(side.to_owned());
            }
        }
        self.touch(now);
        true
    }
    /// Colour cards (by id) or a connection; `None` clears the colour.
    pub(super) fn set_color(
        &mut self,
        cards: &[String],
        edge: Option<&str>,
        color: Option<String>,
        now: f64,
    ) {
        self.checkpoint();
        for n in self
            .canvas
            .nodes
            .iter_mut()
            .filter(|n| cards.contains(&n.id))
        {
            n.color = color.clone();
        }
        if let Some(edge) = edge {
            if let Some(e) = self.canvas.edges.iter_mut().find(|e| e.id == edge) {
                e.color = color.clone();
            }
        }
        self.touch(now);
    }
    /// The card under `p` (a card before a group), other than `except`.
    pub(super) fn card_at(
        &self,
        area: egui::Rect,
        p: egui::Pos2,
        except: Option<&str>,
    ) -> Option<usize> {
        let hit = |want_group: bool| {
            (0..self.canvas.nodes.len()).rev().find(|&i| {
                let n = &self.canvas.nodes[i];
                (n.kind == "group") == want_group
                    && Some(n.id.as_str()) != except
                    && self.rect(area, n).contains(p)
            })
        };
        hit(false).or_else(|| hit(true))
    }
}

/// Side handles on the card under the pointer (drag one to another card
/// to connect those sides), grips on a selected connection's ends (drag
/// one to another side or card), and the rubber band.
pub(super) fn handles(
    ctx: &egui::Context,
    ui: &mut egui::Ui,
    b: &mut Board,
    area: egui::Rect,
    painter: &egui::Painter,
    now: f64,
) {
    let pointer = ctx.input(|i| i.pointer.latest_pos());
    let (down, pressed) = ctx.input(|i| (i.pointer.primary_down(), i.pointer.any_down()));
    let busy = b.editing.is_some() || b.edge_label.is_some() || b.band.is_some();
    // Which card shows its handles: the one being connected from, the one
    // whose handle is held, or the one under the pointer.
    let shown = match &b.linking {
        Some((from, _)) => Some(from.clone()),
        None if pressed => b.handle_card.clone(),
        None => pointer
            .filter(|p| area.contains(*p))
            .and_then(|p| {
                (0..b.canvas.nodes.len()).rev().find(|&i| {
                    let n = &b.canvas.nodes[i];
                    n.kind != "group" && b.rect(area, n).expand(12.0).contains(p)
                })
            })
            .map(|i| b.canvas.nodes[i].id.clone()),
    };
    b.handle_card = shown.clone().filter(|_| !busy);
    if let Some(n) = b
        .handle_card
        .as_ref()
        .and_then(|id| b.canvas.nodes.iter().find(|n| n.id == *id))
        .cloned()
    {
        let r = b.rect(area, &n);
        for side in SIDES {
            let at = side_point(r, side);
            let h = ui.interact(
                egui::Rect::from_center_size(at, Vec2::splat(16.0)),
                ui.id().with(("canvas_side", &n.id, side)),
                egui::Sense::drag(),
            );
            h.widget_info(|| {
                egui::WidgetInfo::labeled(
                    egui::WidgetType::Button,
                    true,
                    format!("{side} side of {}", card_name(&n)),
                )
            });
            let big = h.hovered() || h.dragged();
            painter.circle(
                at,
                if big { 6.0 } else { 4.5 },
                theme::surface(),
                egui::Stroke::new(1.5, blue()),
            );
            if h.drag_started() {
                b.linking = Some((n.id.clone(), side.to_owned()));
                b.edge_selected = None;
            }
        }
    }
    if let Some((from, side)) = b.linking.clone() {
        let source = b.canvas.nodes.iter().find(|n| n.id == from).cloned();
        match (source, pointer) {
            (Some(n), Some(p)) => {
                let a = side_point(b.rect(area, &n), &side);
                let target = b.card_at(area, p, Some(&from));
                if let Some(t) = target {
                    let r = b.rect(area, &b.canvas.nodes[t]);
                    painter.rect_stroke(
                        r,
                        8.0,
                        egui::Stroke::new(2.0, blue()),
                        egui::StrokeKind::Outside,
                    );
                    painter.circle_filled(side_point(r, nearest_side(r, p)), 5.0, blue());
                }
                painter.line_segment([a, p], egui::Stroke::new(2.0, blue()));
                if !down {
                    if let Some(t) = target {
                        let r = b.rect(area, &b.canvas.nodes[t]);
                        let to = b.canvas.nodes[t].id.clone();
                        let edge = b.connect(&from, &side, &to, nearest_side(r, p), now);
                        b.edge_selected = edge;
                        b.clear_selection();
                    }
                    b.linking = None;
                }
            }
            _ => b.linking = None,
        }
    }
    // A selected connection's ends.
    let line = b.edge_selected.as_ref().and_then(|id| {
        edge_lines(b, area)
            .into_iter()
            .find(|(i, _, _)| b.canvas.edges[*i].id == *id)
    });
    if let (Some((i, a, z)), None) = (line, &b.linking) {
        let id = b.canvas.edges[i].id.clone();
        for (to_end, at) in [(false, a), (true, z)] {
            let h = ui.interact(
                egui::Rect::from_center_size(at, Vec2::splat(16.0)),
                ui.id().with(("canvas_edge_end", &id, to_end)),
                egui::Sense::drag(),
            );
            h.widget_info(|| {
                egui::WidgetInfo::labeled(
                    egui::WidgetType::Button,
                    true,
                    if to_end {
                        "End of the connection"
                    } else {
                        "Start of the connection"
                    },
                )
            });
            painter.circle(at, 5.0, theme::surface(), egui::Stroke::new(1.5, blue()));
            if h.drag_started() {
                b.moving_end = Some((id.clone(), to_end));
            }
        }
    }
    if let Some((edge, to_end)) = b.moving_end.clone() {
        let line = edge_lines(b, area)
            .into_iter()
            .find(|(i, _, _)| b.canvas.edges[*i].id == edge);
        match (line, pointer) {
            (Some((_, a, z)), Some(p)) => {
                let fixed = if to_end { a } else { z };
                let target = b.card_at(area, p, None);
                if let Some(t) = target {
                    let r = b.rect(area, &b.canvas.nodes[t]);
                    painter.circle_filled(side_point(r, nearest_side(r, p)), 5.0, blue());
                }
                painter.line_segment([fixed, p], egui::Stroke::new(2.0, blue()));
                if !down {
                    if let Some(t) = target {
                        let r = b.rect(area, &b.canvas.nodes[t]);
                        let node = b.canvas.nodes[t].id.clone();
                        b.move_end(&edge, to_end, &node, nearest_side(r, p), now);
                    }
                    b.moving_end = None;
                }
            }
            _ => b.moving_end = None,
        }
    }
    // The rubber band: cards it touches are selected when it is let go.
    if let Some(start) = b.band {
        let p = pointer.unwrap_or(area.center());
        let a = b.to_screen(area, start.x, start.y);
        let rect = egui::Rect::from_two_pos(a, p);
        painter.rect(
            rect,
            2.0,
            blue().gamma_multiply(0.08),
            egui::Stroke::new(1.0, blue()),
            egui::StrokeKind::Inside,
        );
        if !down {
            let world = egui::Rect::from_two_pos(start.to_pos2(), b.to_world(area, p).to_pos2());
            b.select_in(world);
            b.band = None;
        }
    }
}

/// The colour choices: presets, none, or a custom `#rrggbb`. Returns the
/// choice (`Some(None)` clears).
pub(super) fn colour_menu(ui: &mut egui::Ui, custom: &mut String) -> Option<Option<String>> {
    let mut chosen = None;
    ui.set_min_width(170.0);
    for (code, name) in PRESETS {
        ui.horizontal(|ui| {
            let (dot, _) = ui.allocate_exact_size(Vec2::splat(14.0), egui::Sense::hover());
            if let Some(c) = card_color(Some(code)) {
                ui.painter().circle_filled(dot.center(), 6.0, c);
            }
            if ui.button(name).clicked() {
                chosen = Some(Some(code.to_owned()));
            }
        });
    }
    if ui.button("No colour").clicked() {
        chosen = Some(None);
    }
    ui.separator();
    ui.horizontal(|ui| {
        ui.add(
            egui::TextEdit::singleline(custom)
                .hint_text("#rrggbb")
                .desired_width(80.0)
                .id_salt("canvas_custom_colour"),
        );
        let valid = valid_hex(custom);
        if ui
            .add_enabled(valid.is_some(), egui::Button::new("Custom colour"))
            .clicked()
        {
            chosen = valid.map(Some);
        }
    });
    chosen
}

/// Files dropped on a board, copied in (off the UI thread).
pub(in crate::desktop) struct Dropped {
    root: PathBuf,
    /// The board they were dropped on, and where (board coordinates).
    board: String,
    at: Vec2,
    /// Notes already in the notebook, by path: cards without copying.
    notes: Vec<String>,
    results: Vec<(String, crate::Result<Attached>)>,
    left_out: usize,
}

impl NoteLabApp {
    /// Files dropped while a board is open: notes of this notebook become
    /// note cards; anything else is copied in as an attachment first.
    pub(in crate::desktop) fn canvas_take_drops(
        &mut self,
        ctx: &egui::Context,
        files: Vec<PathBuf>,
    ) {
        let (Some(b), Some(vault)) = (board(ctx), self.vault.clone()) else {
            return;
        };
        if self.busy.is_some() {
            self.notice =
                Some("Wait for the current operation to finish, then drop the files again.".into());
            return;
        }
        let root = vault.root().to_path_buf();
        let area = b.area.unwrap_or(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            Vec2::splat(1.0),
        ));
        let pointer = ctx
            .input(|i| i.pointer.latest_pos())
            .filter(|p| area.contains(*p))
            .unwrap_or(area.center());
        let at = b.to_world(area, pointer);
        let left_out = files.len().saturating_sub(MAX_DROPPED);
        let mut notes = Vec::new();
        let mut copy = Vec::new();
        for f in files.into_iter().take(MAX_DROPPED) {
            let note = f
                .strip_prefix(&root)
                .ok()
                .and_then(|p| p.to_str())
                .map(|p| p.replace('\\', "/"))
                .filter(|p| {
                    self.snapshot
                        .as_ref()
                        .is_some_and(|s| s.notes.iter().any(|n| n.path == *p))
                });
            match note {
                Some(path) => notes.push(path),
                None => copy.push(f),
            }
        }
        let board_path = b.path.clone();
        self.job(ctx, "Adding files to the canvas", move || {
            let results = copy
                .iter()
                .map(|f| {
                    let name = f.file_name().map_or_else(
                        || f.display().to_string(),
                        |n| n.to_string_lossy().into_owned(),
                    );
                    (name, vault.add_attachment(f))
                })
                .collect();
            AppEvent::FileOp(super::super::file_ops::Outcome::CanvasDropped(Dropped {
                root,
                board: board_path,
                at,
                notes,
                results,
                left_out,
            }))
        });
    }

    /// Dropped files are in: a card for each, where they were dropped, as
    /// one undo step.
    pub(in crate::desktop) fn canvas_files_added(&mut self, ctx: &egui::Context, dropped: Dropped) {
        let Dropped {
            root,
            board: path,
            at,
            notes,
            results,
            left_out,
        } = dropped;
        if self.vault.as_ref().map(Vault::root) != Some(root.as_path()) {
            self.notice = Some(format!(
                "Files were copied into {}, which is no longer open.",
                root.display()
            ));
            return;
        }
        let shared = super::super::images::library(ctx);
        let mut files: Vec<String> = notes;
        let mut problems = Vec::new();
        let mut copied = 0;
        for (name, result) in results {
            match result {
                Ok(attached) => {
                    let bytes = std::fs::metadata(root.join(&attached.path)).map_or(0, |m| m.len());
                    super::super::images::lock(&shared).add_file(&attached.path, bytes);
                    if attached.copied {
                        copied += 1;
                    }
                    files.push(attached.path);
                }
                Err(e) => problems.push(format!("{name}: {e}")),
            }
        }
        let mut message = Vec::new();
        match board(ctx).filter(|b| b.path == path) {
            Some(mut b) if !files.is_empty() => {
                let now = ctx.input(|i| i.time);
                let room = crate::canvas::MAX_NODES.saturating_sub(b.canvas.nodes.len());
                let mut added = Vec::new();
                for (k, file) in files.iter().take(room).enumerate() {
                    let id = b.add_card(
                        at + Vec2::new(k as f32 * 30.0, k as f32 * 30.0),
                        "file",
                        now,
                    );
                    if let Some(n) = b.canvas.nodes.iter_mut().find(|n| n.id == id) {
                        n.file = Some(file.clone());
                        n.text = None;
                        if super::super::images::is_picture(file) {
                            // Smaller, keeping the spot it was dropped on.
                            n.x += (n.width - 320) / 2;
                            n.y += (n.height - 220) / 2;
                            (n.width, n.height) = (320, 220);
                        }
                    }
                    added.push(id);
                }
                b.selection = added.iter().cloned().collect();
                b.selected = added.last().cloned();
                message.push(format!(
                    "Added {} to the canvas.",
                    if added.len() == 1 {
                        "1 card".to_owned()
                    } else {
                        format!("{} cards", added.len())
                    }
                ));
                if added.len() < files.len() {
                    message.push("The canvas is full; some files have no card.".into());
                }
                store(ctx, Some(b));
            }
            Some(_) => {}
            None if !files.is_empty() => message
                .push("The canvas closed before the files were in, so no cards were added.".into()),
            None => {}
        }
        if copied > 0 {
            message.push(format!(
                "Copied {copied} {} into attachments/.",
                if copied == 1 { "file" } else { "files" }
            ));
        }
        if !problems.is_empty() {
            message.push(format!("Not added: {}.", problems.join("; ")));
        }
        if left_out > 0 {
            message.push(format!(
                "{left_out} left out: drop at most {MAX_DROPPED} at a time."
            ));
        }
        if !message.is_empty() {
            self.notice = Some(message.join(" "));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn card(id: &str, x: i64, y: i64) -> Node {
        Node {
            id: id.into(),
            kind: "text".into(),
            x,
            y,
            width: 100,
            height: 50,
            text: Some(id.into()),
            ..Default::default()
        }
    }
    fn board() -> Board {
        let mut b = Board {
            zoom: 1.0,
            ..Default::default()
        };
        b.canvas.nodes = vec![card("a", 0, 0), card("b", 300, 0), card("c", 0, 300)];
        b
    }

    #[test]
    fn sides_colours_and_names() {
        let r = egui::Rect::from_min_size(egui::pos2(0.0, 0.0), Vec2::new(100.0, 50.0));
        assert_eq!(nearest_side(r, egui::pos2(98.0, 25.0)), "right");
        assert_eq!(nearest_side(r, egui::pos2(50.0, -3.0)), "top");
        assert_eq!(nearest_side(r, egui::pos2(2.0, 30.0)), "left");
        assert_eq!(nearest_side(r, egui::pos2(50.0, 49.0)), "bottom");
        assert_eq!(valid_hex("#A0B1c2").as_deref(), Some("#a0b1c2"));
        assert_eq!(valid_hex("fff").as_deref(), Some("#ffffff"));
        assert_eq!(valid_hex("#12345g"), None);
        assert_eq!(valid_hex("1234"), None);
        assert!(PRESETS.iter().all(|(c, _)| card_color(Some(c)).is_some()));
    }

    #[test]
    fn selections_move_group_delete_and_undo_as_single_steps() {
        let mut b = board();
        // A band over a and c (not b).
        b.select_in(egui::Rect::from_min_max(
            egui::pos2(-10.0, -10.0),
            egui::pos2(120.0, 400.0),
        ));
        assert_eq!(b.selected_ids(), ["a", "c"]);
        b.toggle_selected("b");
        assert_eq!(b.selected_ids().len(), 3);
        b.toggle_selected("b");
        assert_eq!(b.selected_ids(), ["a", "c"]);
        // Dragging a selected card moves the whole selection.
        assert_eq!(b.moving_set(0), [0, 2]);
        b.select_only("b");
        assert_eq!(b.moving_set(0), [0]);
        // Group a and c: one group around both, beneath them, one undo step.
        b.select_in(egui::Rect::from_min_max(
            egui::pos2(-10.0, -10.0),
            egui::pos2(120.0, 400.0),
        ));
        b.in_gesture = false;
        let g = b.group_selection(1.0).unwrap();
        b.in_gesture = false;
        let group = &b.canvas.nodes[0];
        assert_eq!(
            (group.id.as_str(), group.kind.as_str()),
            (g.as_str(), "group")
        );
        assert_eq!(
            (group.x, group.y, group.width, group.height),
            (-30, -30, 160, 410)
        );
        // Moving the group carries what it holds.
        assert_eq!(b.moving_set(0), [0, 1, 3]);
        assert!(b.undo(2.0) && b.canvas.nodes.len() == 3);
        assert!(b.redo(3.0) && b.canvas.nodes.len() == 4);
        // Connections with chosen sides; moving an end; colours.
        b.in_gesture = false;
        let e = b.connect("a", "bottom", "c", "top", 4.0).unwrap();
        b.in_gesture = false;
        assert_eq!(b.canvas.edges[0].from_side.as_deref(), Some("bottom"));
        assert!(b.connect("a", "left", "a", "right", 4.0).is_none());
        assert!(b.move_end(&e, true, "b", "left", 5.0));
        b.in_gesture = false;
        assert_eq!(
            (
                b.canvas.edges[0].to_node.as_str(),
                b.canvas.edges[0].to_side.as_deref()
            ),
            ("b", Some("left"))
        );
        assert!(
            !b.move_end(&e, true, "a", "top", 5.0),
            "both ends on one card"
        );
        b.set_color(&["a".into(), "b".into()], Some(&e), Some("2".into()), 6.0);
        b.in_gesture = false;
        assert!(
            b.canvas
                .nodes
                .iter()
                .filter(|n| n.color.as_deref() == Some("2"))
                .count()
                == 2
        );
        assert_eq!(b.canvas.edges[0].color.as_deref(), Some("2"));
        // Select all, delete all: one undo brings everything back.
        b.select_all();
        let before = b.canvas.clone();
        assert!(b.delete_selection(7.0));
        b.in_gesture = false;
        assert!(b.canvas.nodes.is_empty() && b.canvas.edges.is_empty());
        assert!(b.undo(8.0));
        assert_eq!(b.canvas, before);
    }
}
