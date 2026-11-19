//! Workflow slice: canvas follow-ups. Copy, cut, paste and duplicate cards
//! (with the connections between them) through the system clipboard as
//! JSON Canvas text; align and distribute a selection; snap while dragging;
//! export the board as a PNG drawn by the board's own paint code in an
//! offscreen frame; turn a text card into a note; narrow a note card to a
//! heading; typed PDF and media cards with Open; jump to a group;
//! arrowheads; a read-only switch per board for the session.
use super::super::workflow_view::{Act, Event};
use super::*;
use crate::canvas_ops::{self as ops, Align, Arrows, FileKind};

/// How far a pasted copy sits from what it copies, when pasted in place.
const NUDGE: i64 = 30;
/// The grid cards snap to (the dot grid's spacing).
pub(super) const GRID: i64 = 20;
/// Snap reach, in screen points.
const REACH: f32 = 8.0;
/// Longest side of an exported picture, in pixels.
const MAX_EXPORT_SIDE: f32 = 4096.0;

impl Board {
    /// The selected cards' ids.
    fn chosen(&self) -> BTreeSet<String> {
        self.selected_ids().into_iter().collect()
    }

    /// Put copies of `clip` on the board at `at` (board coordinates), as
    /// one undo step, and select them.
    pub(super) fn paste_cards(&mut self, clip: &Canvas, at: (i64, i64), now: f64) -> usize {
        if self.read_only {
            return 0;
        }
        self.checkpoint();
        let added = ops::paste(&mut self.canvas, clip, at);
        self.selection = added.iter().cloned().collect();
        self.selected = added.last().cloned();
        self.edge_selected = None;
        if !added.is_empty() {
            self.touch(now);
        }
        added.len()
    }

    /// Copy the selection beside itself (⌘D).
    pub(super) fn duplicate(&mut self, now: f64) -> usize {
        let ids = self.chosen();
        let clip = ops::copy_selection(&self.canvas, &ids);
        let Some((x, y, _, _)) = ops::bounds(&clip.nodes) else {
            return 0;
        };
        self.in_gesture = false;
        let n = self.paste_cards(&clip, (x + NUDGE, y + NUDGE), now);
        self.in_gesture = false;
        n
    }

    pub(super) fn align_selection(&mut self, how: Align, now: f64) -> bool {
        let ids = self.chosen();
        if self.read_only || ids.len() < 2 {
            return false;
        }
        let before = self.canvas.clone();
        if ops::align(&mut self.canvas, &ids, how) {
            self.history.push(before);
            self.future.clear();
            self.touch(now);
            return true;
        }
        false
    }

    pub(super) fn distribute_selection(&mut self, horizontal: bool, now: f64) -> bool {
        let ids = self.chosen();
        if self.read_only || ids.len() < 3 {
            return false;
        }
        let before = self.canvas.clone();
        if ops::distribute(&mut self.canvas, &ids, horizontal) {
            self.history.push(before);
            self.future.clear();
            self.touch(now);
            return true;
        }
        false
    }

    /// Where card `i`, dragged to `raw` (board coordinates), settles under
    /// the snapping settings (Option held: no snapping).
    pub(super) fn snapped(&self, i: usize, raw: Vec2, grid: bool, cards: bool) -> (i64, i64) {
        let n = &self.canvas.nodes[i];
        let at = (raw.x.round() as i64, raw.y.round() as i64);
        if !grid && !cards {
            return at;
        }
        let moving = self.moving_set(i);
        let others: Vec<(i64, i64, i64, i64)> = self
            .canvas
            .nodes
            .iter()
            .enumerate()
            .filter(|(j, o)| !moving.contains(j) && o.kind != "group")
            .map(|(_, o)| (o.x, o.y, o.width, o.height))
            .take(500)
            .collect();
        let reach = (REACH / self.zoom.max(0.05)).round() as i64;
        ops::snap(
            at,
            (n.width, n.height),
            &others,
            grid.then_some(GRID),
            cards,
            reach.max(1),
        )
    }

    /// Zoom and centre on board rectangle (x, y, right, bottom).
    pub(super) fn focus_on(&mut self, area: egui::Rect, r: (i64, i64, i64, i64)) {
        let (w, h) = ((r.2 - r.0).max(1) as f32, (r.3 - r.1).max(1) as f32);
        let margin = 80.0;
        let zx = (area.width() - margin) / w;
        let zy = (area.height() - margin) / h;
        self.zoom = zx.min(zy).clamp(0.1, 2.0);
        let centre = Vec2::new((r.0 + r.2) as f32 / 2.0, (r.1 + r.3) as f32 / 2.0);
        self.offset = -centre * self.zoom;
        self.fitted = true;
    }

    pub(super) fn set_edge_arrows(&mut self, edge: &str, kind: Arrows, now: f64) {
        if self.read_only {
            return;
        }
        self.checkpoint();
        if let Some(e) = self.canvas.edges.iter_mut().find(|e| e.id == edge) {
            ops::set_arrows(e, kind);
        }
        self.touch(now);
    }

    pub(super) fn set_card_heading(&mut self, card: &str, heading: Option<&str>, now: f64) {
        if self.read_only {
            return;
        }
        self.checkpoint();
        if let Some(n) = self.canvas.nodes.iter_mut().find(|n| n.id == card) {
            ops::set_subpath(n, heading);
        }
        self.touch(now);
    }
}

/// ⌘C, ⌘X, ⌘V and ⌘D on the board (not while a card's text or a field
/// has the keyboard). Copies go to the system clipboard as JSON Canvas
/// text; pasted JSON Canvas becomes copies, other text a text card.
pub(super) fn clipboard_keys(ctx: &egui::Context, b: &mut Board, area: egui::Rect, now: f64) {
    if b.editing.is_some() || b.edge_label.is_some() || ctx.memory(|m| m.focused().is_some()) {
        return;
    }
    let events = ctx.input(|i| i.events.clone());
    for event in events {
        match event {
            egui::Event::Copy | egui::Event::Cut => {
                let ids = b.chosen();
                if ids.is_empty() {
                    continue;
                }
                let clip = ops::copy_selection(&b.canvas, &ids);
                ctx.copy_text(ops::clipboard_text(&clip));
                if matches!(event, egui::Event::Cut) && !b.read_only {
                    b.delete_selection(now);
                }
            }
            egui::Event::Paste(text) if !b.read_only => {
                let pointer = ctx
                    .input(|i| i.pointer.latest_pos())
                    .filter(|p| area.contains(*p));
                match ops::parse_clipboard(&text) {
                    Some(clip) => {
                        let at = match pointer {
                            Some(p) => {
                                let w = b.to_world(area, p);
                                (w.x as i64, w.y as i64)
                            }
                            None => ops::bounds(&clip.nodes)
                                .map_or((0, 0), |(x, y, _, _)| (x + NUDGE, y + NUDGE)),
                        };
                        b.in_gesture = false;
                        b.paste_cards(&clip, at, now);
                        b.in_gesture = false;
                    }
                    None if !text.trim().is_empty() => {
                        let at = pointer.map_or(-b.offset / b.zoom, |p| b.to_world(area, p));
                        b.in_gesture = false;
                        let id = b.add_card(at, "text", now);
                        if let Some(n) = b.canvas.nodes.iter_mut().find(|n| n.id == id) {
                            n.text = Some(text.chars().take(20_000).collect());
                        }
                        b.in_gesture = false;
                    }
                    None => {}
                }
            }
            _ => {}
        }
    }
    if ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::D)) && !b.read_only {
        b.duplicate(now);
    }
}

/// The toolbar's Arrange menu.
pub(super) fn arrange_menu(ui: &mut egui::Ui, b: &mut Board, now: f64) {
    let n = b.selected_ids().len();
    ui.add_enabled_ui(!b.read_only && n >= 2, |ui| {
        ui.menu_button("Arrange", |ui| {
            ui.set_min_width(190.0);
            for (how, title) in Align::ALL {
                if ui.button(title).clicked() {
                    b.align_selection(how, now);
                    ui.close_menu();
                }
            }
            ui.separator();
            for (horizontal, title) in [
                (true, "Distribute horizontally"),
                (false, "Distribute vertically"),
            ] {
                if ui.add_enabled(n >= 3, egui::Button::new(title)).clicked() {
                    b.distribute_selection(horizontal, now);
                    ui.close_menu();
                }
            }
        })
        .response
        .on_disabled_hover_text("Select two or more cards to align them, three to distribute")
    });
}

/// Extra rows in a card's right-click menu: turn a text card into a note,
/// or show only one heading of a note card. Returns a heading choice
/// (`Some(None)`: the whole note) and whether conversion was asked for.
pub(super) fn card_menu(
    ui: &mut egui::Ui,
    n: &Node,
    note_text: Option<&str>,
    read_only: bool,
) -> (Option<Option<String>>, bool) {
    let mut heading = None;
    let mut convert = false;
    if read_only {
        return (heading, convert);
    }
    if n.kind == "text" {
        ui.separator();
        if ui.button("Convert to file").clicked() {
            convert = true;
            ui.close_menu();
        }
    }
    if let Some(text) = note_text {
        let titles = crate::workflow::heading_titles(text, 60);
        if !titles.is_empty() {
            ui.separator();
            ui.menu_button("Show one heading", |ui| {
                let current = ops::subpath(n);
                if ui
                    .selectable_label(current.is_none(), "The whole note")
                    .clicked()
                {
                    heading = Some(None);
                    ui.close_menu();
                }
                for t in titles {
                    let item = ui.selectable_label(current.as_deref() == Some(t.as_str()), &t);
                    item.widget_info(|| {
                        egui::WidgetInfo::labeled(
                            egui::WidgetType::Button,
                            true,
                            format!("Heading {t}"),
                        )
                    });
                    if item.clicked() {
                        heading = Some(Some(t.clone()));
                        ui.close_menu();
                    }
                }
            });
        }
    }
    (heading, convert)
}

/// Arrowhead choices in a connection's right-click menu.
pub(super) fn arrow_menu(ui: &mut egui::Ui, current: Arrows) -> Option<Arrows> {
    ui.separator();
    ui.label(RichText::new("Arrowheads").size(12.0).color(muted()));
    let mut chosen = None;
    for (kind, title) in Arrows::ALL {
        if ui.selectable_label(current == kind, title).clicked() {
            chosen = Some(kind);
            ui.close_menu();
        }
    }
    chosen
}

/// A file card that is not a note or a picture: its kind, its name and an
/// Open button. Returns whether Open was clicked.
pub(super) fn media_card(
    ui: &mut egui::Ui,
    painter: &egui::Painter,
    inner: egui::Rect,
    file: &str,
    zoom: f32,
    interactive: bool,
) -> bool {
    let kind = FileKind::of(file);
    let name = file.rsplit('/').next().unwrap_or(file);
    let clip = painter.with_clip_rect(inner);
    let badge = egui::Rect::from_min_size(inner.min, Vec2::new(46.0, 20.0) * zoom.clamp(0.4, 1.4));
    let tint = match kind {
        FileKind::Pdf => Color32::from_rgb(196, 64, 52),
        FileKind::Audio => Color32::from_rgb(58, 132, 186),
        FileKind::Video => Color32::from_rgb(132, 82, 196),
        _ => theme::slate(),
    };
    clip.rect_filled(badge, 4.0 * zoom.min(1.0), tint);
    clip.text(
        badge.center(),
        egui::Align2::CENTER_CENTER,
        match kind {
            FileKind::Pdf => "PDF",
            FileKind::Audio => "AUDIO",
            FileKind::Video => "VIDEO",
            FileKind::Picture => "IMAGE",
            _ => "FILE",
        },
        egui::FontId::proportional(10.5 * zoom.clamp(0.4, 1.4)),
        Color32::WHITE,
    );
    let title = clip.layout(
        name.to_owned(),
        egui::FontId::proportional(15.0 * zoom),
        ink(),
        inner.width(),
    );
    let y = badge.bottom() + 8.0 * zoom;
    let h = title.size().y;
    clip.galley(egui::pos2(inner.left(), y), title, ink());
    clip.text(
        egui::pos2(inner.left(), y + h + 4.0 * zoom),
        egui::Align2::LEFT_TOP,
        kind.label(),
        egui::FontId::proportional(12.5 * zoom),
        muted(),
    );
    if !interactive || zoom < 0.45 {
        return false;
    }
    let button = egui::Rect::from_min_size(
        egui::pos2(
            inner.left(),
            (y + h + 26.0 * zoom).min(inner.bottom() - 26.0),
        ),
        Vec2::new(64.0, 24.0),
    );
    if !inner.contains_rect(button) {
        return false;
    }
    let open = ui.put(button, egui::Button::new("Open").small());
    open.widget_info(|| {
        egui::WidgetInfo::labeled(egui::WidgetType::Button, true, format!("Open {name}"))
    });
    open.clicked()
}

/// A note card's title and excerpt, narrowed to its heading when it has one.
pub(super) fn note_card_text(title: &str, text: &str, n: &Node) -> (String, String) {
    match ops::subpath(n) {
        Some(h) => match crate::workflow::section_named(text, &h) {
            Some(s) => (
                format!("{title} › {h}"),
                super::super::preview::excerpt_of(&text[s.body..s.range.end], None, 600),
            ),
            None => (
                format!("{title} › {h}"),
                "This heading is no longer in the note.".to_owned(),
            ),
        },
        None => (
            title.to_owned(),
            super::super::preview::excerpt_of(text, None, 600),
        ),
    }
}

// ---------------------------------------------------------------- jump to group

fn jump_key() -> egui::Id {
    egui::Id::new("canvas_jump_to_group")
}

/// The "Jump to group" chooser: the board's groups, narrowed as you type;
/// choosing one zooms to it.
pub(in crate::desktop) fn jump_dialog(app: &mut NoteLabApp, ctx: &egui::Context) {
    let Some(mut query) = ctx
        .data(|d| d.get_temp::<Option<String>>(jump_key()))
        .flatten()
    else {
        return;
    };
    let Some(mut b) = board(ctx) else {
        ctx.data_mut(|d| d.insert_temp(jump_key(), None::<String>));
        return;
    };
    let groups = ops::groups(&b.canvas);
    let mut open = true;
    let mut chosen: Option<String> = None;
    let screen = ctx.screen_rect();
    chrome::dialog(
        ctx,
        "canvas_jump_window",
        "Jump to group",
        460.0,
        chrome::Place::Top((screen.height() * 0.12).clamp(40.0, 110.0)),
        Some(&mut open),
        |ui| {
            let field =
                ui.add(chrome::text_field(&mut query, "Group name").id_salt("canvas_jump_query"));
            field.request_focus();
            ui.add_space(8.0);
            let words = query.to_lowercase();
            let shown: Vec<&(String, String)> = groups
                .iter()
                .filter(|(_, label)| {
                    let l = label.to_lowercase();
                    words.split_whitespace().all(|w| l.contains(w))
                })
                .take(200)
                .collect();
            if field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                chosen = shown.first().map(|(id, _)| id.clone());
            }
            egui::ScrollArea::vertical()
                .max_height(320.0)
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    for (k, (id, label)) in shown.iter().enumerate() {
                        if chrome::list_row(ui, k == 0, label, "Group").clicked() {
                            chosen = Some(id.clone());
                        }
                    }
                    if shown.is_empty() {
                        chrome::note(
                            ui,
                            if groups.is_empty() {
                                "This canvas has no groups. Select cards and press ⌘G to make one."
                            } else {
                                "No group matches."
                            },
                        );
                    }
                });
        },
    );
    let escape = ctx.input(|i| i.key_pressed(egui::Key::Escape));
    if let Some(id) = chosen {
        let found = b
            .canvas
            .nodes
            .iter()
            .find(|n| n.id == id)
            .map(|n| ((n.x, n.y, n.x + n.width, n.y + n.height), n.label.clone()));
        if let (Some((r, label)), Some(area)) = (found, b.area) {
            b.focus_on(area, r);
            b.select_only(&id);
            let label = label.unwrap_or_else(|| "the group".into());
            store(ctx, Some(b));
            app.notice = Some(format!("Showing {label}."));
        }
        ctx.data_mut(|d| d.insert_temp(jump_key(), None::<String>));
        return;
    }
    ctx.data_mut(|d| {
        d.insert_temp(jump_key(), (open && !escape).then_some(query));
    });
}

// ---------------------------------------------------------------- export

/// An RGBA canvas for drawing egui's tessellated meshes on the CPU
/// (premultiplied colours, as egui gives them).
struct Pixels {
    w: usize,
    h: usize,
    px: Vec<[f32; 4]>,
}
impl Pixels {
    fn fill(
        &mut self,
        prims: &[egui::ClippedPrimitive],
        ppp: f32,
        font: &(usize, usize, Vec<Color32>),
    ) {
        for p in prims {
            let egui::epaint::Primitive::Mesh(mesh) = &p.primitive else {
                continue;
            };
            let clip = [
                ((p.clip_rect.min.x * ppp).floor().max(0.0)) as i64,
                ((p.clip_rect.min.y * ppp).floor().max(0.0)) as i64,
                ((p.clip_rect.max.x * ppp).ceil() as i64).min(self.w as i64),
                ((p.clip_rect.max.y * ppp).ceil() as i64).min(self.h as i64),
            ];
            let texture = (mesh.texture_id == egui::TextureId::default()).then_some(font);
            for t in mesh.indices.chunks_exact(3) {
                let v = [
                    mesh.vertices[t[0] as usize],
                    mesh.vertices[t[1] as usize],
                    mesh.vertices[t[2] as usize],
                ];
                self.triangle(v, clip, texture, ppp);
            }
        }
    }
    fn triangle(
        &mut self,
        v: [egui::epaint::Vertex; 3],
        clip: [i64; 4],
        texture: Option<&(usize, usize, Vec<Color32>)>,
        ppp: f32,
    ) {
        let p = v.map(|v| (v.pos.x * ppp, v.pos.y * ppp));
        let area = (p[1].0 - p[0].0) * (p[2].1 - p[0].1) - (p[2].0 - p[0].0) * (p[1].1 - p[0].1);
        if area.abs() < 1e-6 {
            return;
        }
        let xs = [p[0].0, p[1].0, p[2].0];
        let ys = [p[0].1, p[1].1, p[2].1];
        let min = |a: [f32; 3]| a.iter().copied().fold(f32::MAX, f32::min);
        let max = |a: [f32; 3]| a.iter().copied().fold(f32::MIN, f32::max);
        let x0 = (min(xs).floor() as i64).max(clip[0]);
        let x1 = (max(xs).ceil() as i64).min(clip[2]);
        let y0 = (min(ys).floor() as i64).max(clip[1]);
        let y1 = (max(ys).ceil() as i64).min(clip[3]);
        let colours = v.map(|v| v.color.to_array().map(|c| f32::from(c) / 255.0));
        for y in y0..y1 {
            for x in x0..x1 {
                let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
                let edge = |a: (f32, f32), b: (f32, f32)| {
                    ((b.0 - a.0) * (py - a.1) - (b.1 - a.1) * (px - a.0)) / area
                };
                let w = [edge(p[1], p[2]), edge(p[2], p[0]), edge(p[0], p[1])];
                if w.iter().any(|w| *w < 0.0) {
                    continue;
                }
                let mut c = [0.0f32; 4];
                for (i, wi) in w.iter().enumerate() {
                    for k in 0..4 {
                        c[k] += colours[i][k] * wi;
                    }
                }
                if let Some((tw, th, data)) = texture {
                    let u = v[0].uv.x * w[0] + v[1].uv.x * w[1] + v[2].uv.x * w[2];
                    let t = v[0].uv.y * w[0] + v[1].uv.y * w[1] + v[2].uv.y * w[2];
                    let tx = ((u * *tw as f32) as usize).min(tw - 1);
                    let ty = ((t * *th as f32) as usize).min(th - 1);
                    let s = data[ty * tw + tx].to_array();
                    for k in 0..4 {
                        c[k] *= f32::from(s[k]) / 255.0;
                    }
                }
                let d = &mut self.px[y as usize * self.w + x as usize];
                for k in 0..4 {
                    d[k] = c[k] + d[k] * (1.0 - c[3]);
                }
            }
        }
    }
    fn rgba(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(self.w * self.h * 4);
        for c in &self.px {
            let a = c[3].clamp(1e-6, 1.0);
            for k in 0..3 {
                out.push(((c[k] / a).clamp(0.0, 1.0) * 255.0).round() as u8);
            }
            out.push(255);
        }
        out
    }
}

impl NoteLabApp {
    /// Palette entries while a board is open.
    pub(in crate::desktop) fn canvas_entries(
        &mut self,
        ctx: &egui::Context,
    ) -> Vec<palette::Entry> {
        // Read in place: the board (with its undo states) is not copied.
        let Some((n, read_only, empty)) = ctx.data_mut(|d| {
            d.get_temp_mut_or_default::<Option<Board>>(egui::Id::new("canvas_board"))
                .as_ref()
                .map(|b| {
                    (
                        b.selected_ids().len(),
                        b.read_only,
                        b.canvas.nodes.is_empty(),
                    )
                })
        }) else {
            return Vec::new();
        };
        let busy = self
            .busy
            .is_some()
            .then_some("Wait for the current operation to finish");
        let locked = read_only.then_some("The canvas is read-only");
        let entry = |act, title: &str, unavailable| palette::Entry {
            command: palette::Command::Workflow(act),
            title: title.to_owned(),
            shortcut: "",
            unavailable,
        };
        let mut out = vec![
            entry(
                Act::CanvasExport,
                "Export canvas as image (PNG)",
                busy.or(empty.then_some("The canvas is empty")),
            ),
            entry(Act::CanvasJump, "Jump to group…", None),
            entry(
                Act::CanvasReadOnly,
                if read_only {
                    "Allow editing this canvas"
                } else {
                    "Make this canvas read-only"
                },
                None,
            ),
            entry(
                Act::CanvasDuplicate,
                "Duplicate selected cards",
                locked.or((n == 0).then_some("Select cards first")),
            ),
        ];
        for (how, title) in Align::ALL {
            out.push(entry(
                Act::CanvasAlign(how),
                &format!("Canvas: {}", title.to_lowercase()),
                locked.or((n < 2).then_some("Select two or more cards")),
            ));
        }
        for (horizontal, title) in [
            (true, "Canvas: distribute horizontally"),
            (false, "Canvas: distribute vertically"),
        ] {
            out.push(entry(
                Act::CanvasDistribute(horizontal),
                title,
                locked.or((n < 3).then_some("Select three or more cards")),
            ));
        }
        out
    }

    pub(in crate::desktop) fn run_canvas_act(&mut self, ctx: &egui::Context, act: Act) {
        let Some(mut b) = board(ctx) else {
            return;
        };
        let now = ctx.input(|i| i.time);
        match act {
            Act::CanvasExport => {
                self.export_canvas_png(ctx);
                return;
            }
            Act::CanvasJump => {
                ctx.data_mut(|d| d.insert_temp(jump_key(), Some(String::new())));
                return;
            }
            Act::CanvasReadOnly => {
                b.read_only = !b.read_only;
                b.editing = None;
                b.connecting = None;
                self.notice = Some(if b.read_only {
                    "This canvas is read-only until you allow editing (for this session).".into()
                } else {
                    "You can edit this canvas again.".into()
                });
            }
            Act::CanvasDuplicate => {
                b.duplicate(now);
            }
            Act::CanvasAlign(how) => {
                b.in_gesture = false;
                b.align_selection(how, now);
                b.in_gesture = false;
            }
            Act::CanvasDistribute(horizontal) => {
                b.in_gesture = false;
                b.distribute_selection(horizontal, now);
                b.in_gesture = false;
            }
            _ => {}
        }
        store(ctx, Some(b));
    }

    /// Draw the whole board offscreen through the board's own paint code,
    /// then (off the UI thread) turn it into a PNG saved beside the
    /// notebook's attachments under a free name.
    pub(in crate::desktop) fn export_canvas_png(&mut self, ctx: &egui::Context) {
        let Some(b) = board(ctx) else {
            return;
        };
        let Some(vault) = self.vault.clone() else {
            return;
        };
        if self.busy.is_some() {
            self.notice = Some("Wait for the current operation to finish.".into());
            return;
        }
        let Some((x0, y0, x1, y1)) = ops::bounds(&b.canvas.nodes) else {
            self.notice = Some("The canvas is empty; there is nothing to export.".into());
            return;
        };
        let margin = 40.0;
        let (w, h) = (
            (x1 - x0) as f32 + 2.0 * margin,
            (y1 - y0) as f32 + 2.0 * margin,
        );
        let ppp = 2.0f32;
        let scale = (MAX_EXPORT_SIDE / (w.max(h) * ppp)).min(1.0);
        let size = Vec2::new((w * scale).max(16.0), (h * scale).max(16.0));
        let mut eb = b.clone();
        eb.export = true;
        eb.read_only = true;
        eb.zoom = scale;
        eb.offset = -Vec2::new((x0 + x1) as f32 / 2.0, (y0 + y1) as f32 / 2.0) * scale;
        eb.fitted = true;
        eb.dirty = false;
        eb.saving = false;
        eb.clear_selection();
        eb.editing = None;
        eb.edge_selected = None;
        eb.connecting = None;
        eb.linking = None;
        eb.band = None;
        eb.handle_card = None;
        eb.moving_end = None;
        eb.edge_label = None;
        eb.choosing_note = false;
        eb.history.clear();
        eb.future.clear();
        let offscreen = egui::Context::default();
        offscreen.set_fonts(super::super::fonts::definitions());
        for appearance in [egui::Theme::Light, egui::Theme::Dark] {
            offscreen.set_style_of(appearance, (*ctx.style_of(appearance)).clone());
        }
        offscreen.set_theme(egui::ThemePreference::from(ctx.theme()));
        store(&offscreen, Some(eb));
        let input = || {
            let mut viewports = egui::ViewportIdMap::default();
            viewports.insert(
                egui::ViewportId::ROOT,
                egui::ViewportInfo {
                    native_pixels_per_point: Some(ppp),
                    ..Default::default()
                },
            );
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
                viewports,
                ..Default::default()
            }
        };
        let mut output = None;
        for _ in 0..2 {
            output = Some(offscreen.run(input(), |c| {
                egui::CentralPanel::default()
                    .frame(egui::Frame::NONE.fill(theme::canvas()))
                    .show(c, |ui| self.canvas_board(ui));
            }));
        }
        let Some(output) = output else {
            return;
        };
        let prims = offscreen.tessellate(output.shapes, ppp);
        let font = offscreen.fonts(|f| f.image());
        let font = (
            font.width(),
            font.height(),
            font.srgba_pixels(None).collect::<Vec<Color32>>(),
        );
        let (pw, ph) = (
            (size.x * ppp).round() as usize,
            (size.y * ppp).round() as usize,
        );
        let name = format!(
            "{}.png",
            b.path
                .rsplit('/')
                .next()
                .unwrap_or(&b.path)
                .trim_end_matches(".canvas")
        );
        let folder = self.notebook_settings.attachments_folder();
        let what = format!("the canvas {}", b.path.trim_end_matches(".canvas"));
        self.job(ctx, "Exporting the canvas", move || {
            let mut pixels = Pixels {
                w: pw,
                h: ph,
                px: vec![[1.0, 1.0, 1.0, 1.0]; pw * ph],
            };
            pixels.fill(&prims, ppp, &font);
            let picture = super::super::paste::Picture {
                width: pw,
                height: ph,
                rgba: pixels.rgba(),
            };
            let result = super::super::paste::encode_png(&picture)
                .map_err(crate::Error::Invalid)
                .and_then(|png| vault.add_attachment_bytes(&name, &png, &folder));
            AppEvent::Workflow(Event::Exported { what, result })
        });
    }

    /// Make a note from a text card (in the folder for new notes), then
    /// turn the card into a card for that note.
    pub(super) fn convert_card(&mut self, ctx: &egui::Context, b: &Board, card: &str) {
        let Some(n) = b
            .canvas
            .nodes
            .iter()
            .find(|n| n.id == card && n.kind == "text")
        else {
            return;
        };
        let (Some(vault), Some(s)) = (self.vault.clone(), self.snapshot.clone()) else {
            return;
        };
        if self.busy.is_some() {
            self.notice = Some("Wait for the current operation to finish.".into());
            return;
        }
        let text = n.text.clone().unwrap_or_default();
        let first = text
            .lines()
            .map(|l| l.trim().trim_start_matches('#').trim())
            .find(|l| !l.is_empty())
            .unwrap_or("Canvas card");
        let name = crate::workflow::note_name(first);
        let folder = self.new_note_folder();
        let taken: std::collections::HashSet<String> =
            s.notes.iter().map(|n| n.path.to_lowercase()).collect();
        let path = std::iter::once(name.clone())
            .chain((2..1000).map(|k| format!("{name} {k}")))
            .map(|stem| format!("{folder}{stem}.md"))
            .find(|p| !taken.contains(&p.to_lowercase()))
            .unwrap_or_default();
        let body = if text.trim_start().starts_with("# ") {
            format!("{}\n", text.trim())
        } else {
            format!("# {name}\n\n{}\n", text.trim())
        };
        let (board, card) = (b.path.clone(), card.to_owned());
        self.job(ctx, "Making a note from the card", move || {
            let result = vault
                .create(&path, &body)
                .and_then(|note| Ok((note, vault.snapshot()?)));
            AppEvent::Workflow(Event::CardConverted {
                board,
                card,
                result,
            })
        });
    }

    pub(in crate::desktop) fn canvas_card_converted(
        &mut self,
        ctx: &egui::Context,
        path: String,
        card: String,
        result: crate::Result<(Note, Snapshot)>,
    ) {
        match result {
            Ok((note, snapshot)) => {
                self.apply_snapshot(snapshot);
                match board(ctx).filter(|b| b.path == path) {
                    Some(mut b) if b.canvas.nodes.iter().any(|n| n.id == card) => {
                        let now = ctx.input(|i| i.time);
                        b.in_gesture = false;
                        b.checkpoint();
                        if let Some(n) = b.canvas.nodes.iter_mut().find(|n| n.id == card) {
                            n.kind = "file".into();
                            n.file = Some(note.path.clone());
                            n.text = None;
                        }
                        b.in_gesture = false;
                        b.touch(now);
                        store(ctx, Some(b));
                        self.notice = Some(format!(
                            "Made {} from the card; the card now shows the note.",
                            note.path
                        ));
                    }
                    _ => {
                        self.notice = Some(format!(
                            "Made {}; the canvas closed or the card went, so no card changed.",
                            note.path
                        ))
                    }
                }
            }
            Err(e) => self.notice = Some(format!("The card was not turned into a note: {e}")),
        }
    }
}
