//! Drawing Live Preview widgets over the rows the layout kept for them
//! (preview slice; see `desktop_live_widgets.rs`), and what clicking them
//! does. Only widgets on screen are drawn; each one is measured as it is
//! drawn, and a size that differs from the one kept is remembered and the
//! frame laid out again.
use super::*;
use egui::text::{CCursor, CCursorRange};
use egui::{pos2, vec2, Rect, Sense, Stroke};
use std::collections::HashMap;

/// Embeds scroll inside past this height.
const EMBED_MAX: f32 = 420.0;
/// Remembered widget sizes, at most.
const MAX_SIZES: usize = 4_096;
/// Room around a table cell's text.
const CELL_PAD: Vec2 = Vec2::new(10.0, 5.0);
const MIN_COLUMN: f32 = 44.0;
/// Laid-out tables kept between frames, at most.
const MAX_TABLES: usize = 64;

// ---------------------------------------------------------------- sizes

/// Widget heights (with their padding) by block text, kind and width.
#[derive(Default)]
pub(super) struct Sizes(HashMap<u64, f32>);
pub(super) type SharedSizes = Arc<Mutex<Sizes>>;

pub(super) fn sizes(ctx: &egui::Context) -> SharedSizes {
    ctx.data_mut(|d| {
        d.get_temp_mut_or_insert_with(egui::Id::new("live_widget_sizes"), SharedSizes::default)
            .clone()
    })
}
fn lock(sizes: &SharedSizes) -> std::sync::MutexGuard<'_, Sizes> {
    sizes.lock().unwrap_or_else(|e| e.into_inner())
}
fn size_key(block: u64, wrap: f32) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    block.hash(&mut h);
    ((wrap * 2.0).round() as i64).hash(&mut h);
    super::theme::text_scale().to_bits().hash(&mut h);
    h.finish()
}
fn remember(sizes: &SharedSizes, block: u64, wrap: f32, height: f32) {
    let mut s = lock(sizes);
    if s.0.len() >= MAX_SIZES {
        s.0.clear();
    }
    s.0.insert(size_key(block, wrap), height);
}

/// The row height to keep for a block's widget: remembered, measured
/// (tables, formulas) or estimated (pictures not yet read, embeds).
pub(super) fn reserve(
    ui: &egui::Ui,
    sizes: &SharedSizes,
    b: &Block,
    text: &str,
    wrap: f32,
    body: f32,
    path: &str,
) -> f32 {
    if let Some(h) = lock(sizes).0.get(&size_key(b.key, wrap)) {
        return *h;
    }
    let h = (measure(ui, b, text, wrap, body, path) + 2.0 * PAD).ceil();
    remember(sizes, b.key, wrap, h);
    h
}

fn measure(ui: &egui::Ui, b: &Block, text: &str, wrap: f32, body: f32, path: &str) -> f32 {
    match &b.kind {
        Kind::Table(t) => table_cached(ui, b.key, &text[b.bytes.clone()], t, wrap, body).height,
        Kind::Math(tex) => {
            let size = math_size(body);
            let f = super::math::prepare(ui, tex, true, size);
            f.ascent + f.descent + 2.0 * (0.3 * size).round()
        }
        Kind::Picture { target, wiki, alt } => {
            let image = image_ref(target, *wiki, alt);
            let ctx = ui.ctx();
            let shared = super::images::library(ctx);
            let mut lib = super::images::lock(&shared);
            let known = match (lib.resolve(ctx, &image, Some(path)), lib.root()) {
                (super::images::Found::File(rel), Some(root)) => {
                    let rel = rel.clone();
                    let root = root.to_path_buf();
                    if super::images::is_picture(&rel) {
                        lib.known_size(&root.join(rel))
                    } else {
                        return 58.0;
                    }
                }
                _ => return 58.0,
            };
            match known {
                Some(size) => picture_size(&image, size, wrap).y,
                None => image.width.map_or(180.0, |w| (w as f32).min(wrap) * 0.6),
            }
        }
        Kind::Embed(_) => 160.0,
        // Mermaid slice.
        Kind::Diagram(source) => super::mermaid::height(ui.ctx(), source, wrap),
        // Toolbar slice: about a row per line (drawing corrects it).
        Kind::Aligned => {
            let rows = text[b.bytes.clone()].lines().count().max(1) as f32;
            rows * (17.0 * super::theme::text_scale() * 1.4).round()
        }
        Kind::Properties => {
            let rows = crate::tags::front_matter(text)
                .map_or(0, |(yaml, _)| super::reader::properties(yaml).len());
            48.0 + 22.0 * rows as f32
        }
    }
}

/// A picture's display size, as the Read view draws it: its own width (a
/// pixel to a point) or the asked width, never wider than the column.
fn picture_size(image: &super::images::ImageRef, original: [u32; 2], available: f32) -> Vec2 {
    let natural = original[0].max(1) as f32;
    let width = image
        .width
        .map_or(natural, |w| w as f32)
        .min(available)
        .max(1.0);
    vec2(width, width * original[1].max(1) as f32 / natural)
}

fn image_ref(target: &str, wiki: bool, alt: &str) -> super::images::ImageRef {
    let mut image = super::images::ImageRef::new(target, wiki);
    image.alt = alt.to_owned();
    image.finish()
}

fn math_size(body: f32) -> f32 {
    (body * 1.125 * super::theme::text_scale()).round()
}

// ---------------------------------------------------------------- inline math

/// Inline formulas that lost their room to a line break (laid out as text
/// instead), for one editor's text length and width.
pub(super) fn broken(ctx: &egui::Context, editor: egui::Id, len: usize, wrap: f32) -> Vec<usize> {
    let slot = egui::Id::new(("live_widgets_broken", editor));
    ctx.data(|d| d.get_temp::<(usize, u32, Vec<usize>)>(slot))
        .filter(|(l, w, _)| *l == len && *w == wrap.to_bits())
        .map(|(_, _, b)| b)
        .unwrap_or_default()
}
fn mark_broken(ctx: &egui::Context, editor: egui::Id, len: usize, wrap: f32, index: usize) {
    let mut list = broken(ctx, editor, len, wrap);
    list.push(index);
    let slot = egui::Id::new(("live_widgets_broken", editor));
    ctx.data_mut(|d| d.insert_temp(slot, (len, wrap.to_bits(), list)));
}

/// The ascent of the notes' face at `size`: where a baseline falls in a row.
fn ascent(ui: &egui::Ui, size: f32) -> f32 {
    let font = egui::FontId::new(size, super::theme::reading_family());
    ui.fonts(|f| {
        let galley = f.layout_no_wrap("x".into(), font, Color32::PLACEHOLDER);
        galley
            .rows
            .first()
            .and_then(|r| r.glyphs.first())
            .map_or(size * 0.8, |g| g.pos.y)
    })
}

/// Room for an inline formula in a row of text `row` tall at `size`.
/// `ascents` remembers the text ascent per size for one layout.
pub(super) fn inline_size(
    ui: &egui::Ui,
    tex: &str,
    size: f32,
    row: f32,
    ascents: &mut Vec<(f32, f32)>,
) -> Option<InlineLaid> {
    let f = super::math::prepare(ui, tex, false, size);
    if f.width <= 0.0 {
        return None;
    }
    let ascent = match ascents.iter().find(|(s, _)| *s == size) {
        Some((_, a)) => *a,
        None => {
            let a = ascent(ui, size);
            ascents.push((size, a));
            a
        }
    };
    let pad = 2.0;
    let extra = (f.ascent + pad - ascent)
        .max(f.descent + pad - (row - ascent))
        .max(0.0);
    Some(InlineLaid {
        width: (f.width + 2.0).ceil(),
        size,
        height: row + 2.0 * extra.ceil(),
        line: row,
        ascent,
    })
}

// ---------------------------------------------------------------- tables

/// A table laid out at a width: column widths, row heights, each cell's
/// text (styled like the Write view, its syntax folded).
pub(super) struct TableGeom {
    pub cols: Vec<f32>,
    pub rows: Vec<f32>,
    pub cells: Vec<Vec<Arc<egui::Galley>>>,
    pub width: f32,
    pub height: f32,
}

fn cell_job(text: &str, body: f32, wrap: f32, align: egui::Align) -> egui::text::LayoutJob {
    let mut job = super::markdown_style::live(text, body, wrap, None);
    for s in &mut job.sections {
        s.format.line_height = None;
    }
    job.halign = align;
    job
}

/// Columns at their natural widths when they fit; otherwise narrow ones
/// keep theirs and wide ones share what is left.
fn fit_columns(natural: &[f32], available: f32) -> Vec<f32> {
    if natural.iter().sum::<f32>() <= available {
        return natural.to_vec();
    }
    let mut cols = vec![0.0; natural.len()];
    let mut open: Vec<usize> = (0..natural.len()).collect();
    let mut left = available;
    while !open.is_empty() {
        let share = left / open.len() as f32;
        let small: Vec<usize> = open
            .iter()
            .copied()
            .filter(|&c| natural[c] <= share)
            .collect();
        if small.is_empty() {
            for &c in &open {
                cols[c] = share.max(MIN_COLUMN);
            }
            break;
        }
        for c in small {
            cols[c] = natural[c];
            left -= natural[c];
            open.retain(|o| *o != c);
        }
    }
    cols
}

/// Laid-out tables by block text, width, text size and appearance; the
/// galleys belong to one font atlas, so a rebuilt atlas lays out again.
#[derive(Default)]
struct Tables(Vec<(u64, std::sync::Weak<TableAtlas>, Arc<TableGeom>)>);
type TableAtlas = egui::mutex::Mutex<egui::epaint::TextureAtlas>;

/// `table_geometry`, kept for a block between frames.
pub(super) fn table_cached(
    ui: &egui::Ui,
    block: u64,
    source: &str,
    table: &Table,
    wrap: f32,
    body: f32,
) -> Arc<TableGeom> {
    let key = {
        let mut h = std::collections::hash_map::DefaultHasher::new();
        (size_key(block, wrap), body.to_bits(), super::theme::dark()).hash(&mut h);
        h.finish()
    };
    let atlas = Arc::downgrade(&ui.fonts(|f| f.texture_atlas()));
    let slot = egui::Id::new("live_widget_tables");
    let shared: Arc<Mutex<Tables>> = ui.ctx().data_mut(|d| {
        d.get_temp_mut_or_default::<Arc<Mutex<Tables>>>(slot)
            .clone()
    });
    let mut tables = shared.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(i) = tables
        .0
        .iter()
        .position(|(k, a, _)| *k == key && std::sync::Weak::ptr_eq(a, &atlas))
    {
        let hit = tables.0.remove(i);
        let geometry = hit.2.clone();
        tables.0.push(hit);
        return geometry;
    }
    let geometry = Arc::new(table_geometry(ui, source, table, wrap, body));
    if tables.0.len() >= MAX_TABLES {
        tables.0.remove(0);
    }
    tables.0.push((key, atlas, geometry.clone()));
    geometry
}

fn table_geometry(ui: &egui::Ui, source: &str, table: &Table, wrap: f32, body: f32) -> TableGeom {
    let n = table.align.len().max(1);
    let cell = |row: &Vec<Range<usize>>, c: usize| row.get(c).map_or("", |r| &source[r.clone()]);
    let natural: Vec<f32> = (0..n)
        .map(|c| {
            let widest = table
                .rows
                .iter()
                .map(|row| {
                    let job = cell_job(cell(row, c), body, f32::INFINITY, egui::Align::Min);
                    ui.fonts(|f| f.layout_job(job)).size().x
                })
                .fold(0.0, f32::max);
            (widest + 2.0 * CELL_PAD.x + 1.0).ceil().max(MIN_COLUMN)
        })
        .collect();
    let cols = fit_columns(&natural, (wrap - 1.0).max(n as f32 * MIN_COLUMN));
    let mut cells = Vec::with_capacity(table.rows.len());
    let mut rows = Vec::with_capacity(table.rows.len());
    for row in &table.rows {
        let mut line = Vec::with_capacity(n);
        let mut tallest: f32 = 0.0;
        for (c, width) in cols.iter().enumerate() {
            let align = table.align.get(c).copied().unwrap_or(egui::Align::Min);
            let job = cell_job(cell(row, c), body, width - 2.0 * CELL_PAD.x, align);
            let galley = ui.fonts(|f| f.layout_job(job));
            tallest = tallest.max(galley.size().y);
            line.push(galley);
        }
        rows.push((tallest + 2.0 * CELL_PAD.y).ceil());
        cells.push(line);
    }
    TableGeom {
        width: cols.iter().sum::<f32>() + 1.0,
        height: rows.iter().sum::<f32>() + 1.0,
        cols,
        rows,
        cells,
    }
}

// ---------------------------------------------------------------- actions

/// What clicking a widget asks of the editor, done after drawing.
enum Action {
    /// Put the caret or a selection here (characters: secondary, primary).
    Select(usize, usize),
    /// Tick or clear the task box whose mark is at this byte.
    Toggle {
        mark: usize,
        done: bool,
    },
    /// Rewrite a picture line's width.
    Resize {
        bytes: Range<usize>,
        line: String,
        width: u32,
    },
    /// The properties card's new note text.
    Edit(super::format::Edit),
    Follow(super::reader::ReadLink),
    Open(String),
    /// A canvas embed's "Open canvas": its destination.
    Canvas(String),
}

/// The widgets' requests from one frame.
#[derive(Default)]
pub(in crate::desktop) struct Actions(Vec<Action>);

// ---------------------------------------------------------------- drawing

/// Where each probed character is in the galley: (row, glyph in row).
fn locate(galley: &egui::Galley, probes: &mut [(usize, usize, Option<(usize, usize)>)]) {
    probes.sort_by_key(|p| p.0);
    let (mut c0, mut p) = (0usize, 0usize);
    let rows = galley.rows.len();
    for (r, row) in galley.rows.iter().enumerate() {
        let end = c0 + row.glyphs.len() + usize::from(row.ends_with_newline);
        while p < probes.len() && (probes[p].0 < end || r + 1 == rows) {
            probes[p].2 = Some((r, probes[p].0.saturating_sub(c0)));
            p += 1;
        }
        if p == probes.len() {
            break;
        }
        c0 = end;
    }
}

/// The accent and a one-glyph sign for a callout kind.
fn callout_sign(kind: &str) -> &'static str {
    match kind {
        "tip" | "hint" | "important" => "★",
        "success" | "check" | "done" => "✓",
        "question" | "help" | "faq" => "?",
        "warning" | "caution" | "attention" => "!",
        "danger" | "error" | "failure" | "fail" | "missing" | "bug" => "✕",
        "example" | "abstract" | "summary" | "tldr" | "todo" => "≡",
        "quote" | "cite" => "”",
        _ => "i",
    }
}

impl NoteLabApp {
    /// Before the text box: the frame's widgets for `note` in `editor`.
    /// `source` is Source mode (raw text, no widgets).
    pub(in crate::desktop) fn widgets_before(
        &self,
        ui: &mut egui::Ui,
        note: &str,
        editor: egui::Id,
        source: bool,
    ) -> Widgets {
        let ctx = ui.ctx().clone();
        let on = !source && self.notebook_settings.settings.editor.render_widgets;
        let caret = ctx
            .memory(|m| m.has_focus(editor))
            .then(|| {
                egui::text_edit::TextEditState::load(&ctx, editor)
                    .and_then(|s| s.cursor.char_range())
            })
            .flatten()
            .map(|r| {
                let (a, z) = (r.primary.index, r.secondary.index);
                a.min(z)..a.max(z)
            });
        let extras = super::multi::load_in(&ctx, note, editor)
            .map(|m| m.extra)
            .unwrap_or_default();
        let path = self
            .buffers
            .get(note)
            .map(|b| b.path.clone())
            .unwrap_or_default();
        let mut widgets = Widgets::new(on, note, &path, editor, caret, extras);
        if on {
            widgets.background = Some(ui.painter().add(egui::Shape::Noop));
        }
        widgets
    }

    /// After the text box: draw the widgets on screen over their rows, the
    /// panels under code and callouts, task boxes, rules and formulas.
    /// Returns what clicks asked for; `finish_widgets` does it.
    pub(in crate::desktop) fn widgets_after(
        &mut self,
        ui: &mut egui::Ui,
        w: &Widgets,
        out: &egui::text_edit::TextEditOutput,
    ) -> Actions {
        let mut actions = Actions::default();
        let Some(laid) = w.laid.borrow_mut().take() else {
            return actions;
        };
        let galley = out.galley.clone();
        let text: &str = &galley.job.text;
        if laid.text_len != text.len() {
            return actions;
        }
        let ctx = ui.ctx().clone();
        let s = laid.structure.clone();
        let origin = out.galley_pos;
        let clip = ui.clip_rect();
        let wrap = laid.wrap;
        let _pictures = super::images::NoteScope::enter(&w.path);
        // Where everything is: one walk over the rows.
        let mut probes: Vec<(usize, usize, Option<(usize, usize)>)> = Vec::new();
        const BLOCK: usize = 0;
        const CODE: usize = 1 << 28;
        const CODE_END: usize = 2 << 28;
        const CALLOUT: usize = 3 << 28;
        const CALLOUT_END: usize = 4 << 28;
        const ICON: usize = 5 << 28;
        const RULE: usize = 6 << 28;
        const TASK: usize = 7 << 28;
        const INLINE: usize = 8 << 28;
        const INDEX: usize = (1 << 28) - 1;
        for (i, b) in s.blocks.iter().enumerate() {
            if laid.blocks[i].is_some() {
                probes.push((b.chars.start, BLOCK | i, None));
            }
        }
        for (i, c) in s.code.iter().enumerate() {
            probes.push((c.chars.start, CODE | i, None));
            probes.push((c.chars.end, CODE_END | i, None));
        }
        for (i, c) in s.callouts.iter().enumerate() {
            probes.push((c.span.chars.start, CALLOUT | i, None));
            probes.push((c.span.chars.end, CALLOUT_END | i, None));
            if laid.icons[i] {
                probes.push((c.icon_char, ICON | i, None));
            }
        }
        for (i, r) in s.rules.iter().enumerate() {
            if !laid.revealed.rules[i] {
                probes.push((r.chars.start, RULE | i, None));
            }
        }
        for (i, t) in s.tasks.iter().enumerate() {
            if !laid.revealed.tasks[i] {
                probes.push((t.marker_chars.start, TASK | i, None));
            }
        }
        for (i, m) in s.inline.iter().enumerate() {
            if laid.inline[i].is_some() {
                probes.push((m.chars.start + 1, INLINE | i, None));
            }
        }
        locate(&galley, &mut probes);
        let at = |probe: &(usize, usize, Option<(usize, usize)>)| -> Option<(Rect, f32)> {
            let (r, g) = probe.2?;
            let row = galley.rows.get(r)?;
            let x = row.glyphs.get(g).map_or(row.rect.right(), |g| g.pos.x);
            Some((row.rect.translate(origin.to_vec2()), origin.x + x))
        };
        let full = |rect: Rect| {
            Rect::from_x_y_ranges(origin.x - 8.0..=origin.x + wrap + 6.0, rect.y_range())
        };
        // Mermaid slice: a diagram drawn in place of its fence has no panel.
        let drawn: std::collections::HashSet<usize> = s
            .blocks
            .iter()
            .zip(&laid.blocks)
            .filter(|(b, kept)| kept.is_some() && matches!(b.kind, Kind::Diagram(_)))
            .map(|(b, _)| b.chars.start)
            .collect();
        // Panels under code and callouts.
        let mut under: Vec<egui::Shape> = Vec::new();
        let mut tops: HashMap<usize, Rect> = HashMap::new();
        for p in &probes {
            let kind = p.1 & !INDEX;
            if !matches!(kind, CODE | CODE_END | CALLOUT | CALLOUT_END) {
                continue;
            }
            let Some((rect, _)) = at(p) else { continue };
            if matches!(kind, CODE | CALLOUT) {
                tops.insert(p.1, rect);
                continue;
            }
            let Some(top) = tops.get(&(p.1 - (CODE_END - CODE))) else {
                continue;
            };
            let panel = full(top.union(rect)).expand2(vec2(0.0, 2.0));
            if panel.height() < 6.0 || !clip.intersects(panel) {
                continue;
            }
            if kind == CODE_END && drawn.contains(&s.code[p.1 & INDEX].chars.start) {
                continue;
            }
            if kind == CODE_END {
                under.push(egui::Shape::rect_filled(panel, 6, super::theme::code_bg()));
            } else {
                let c = &s.callouts[p.1 & INDEX];
                let accent = super::reader::callout_color(&c.kind);
                under.push(egui::Shape::rect_filled(
                    panel,
                    6,
                    accent.gamma_multiply(0.09),
                ));
                under.push(egui::Shape::line_segment(
                    [
                        panel.left_top() + vec2(1.5, 2.0),
                        panel.left_bottom() + vec2(1.5, -2.0),
                    ],
                    Stroke::new(3.0, accent),
                ));
            }
        }
        if let Some(slot) = w.background {
            ui.painter().set(slot, egui::Shape::Vec(under));
        }
        let base = ui.id().with(("live_widgets", w.editor));
        let mut seen: HashMap<u64, usize> = HashMap::new();
        let sizes = sizes(&ctx);
        let mut resized = false;
        for p in &probes {
            let (kind, i) = (p.1 & !INDEX, p.1 & INDEX);
            let Some((row, x)) = at(p) else { continue };
            let visible = row.height() >= 1.0 && clip.intersects(row);
            match kind {
                BLOCK => {
                    let b = &s.blocks[i];
                    let nth = seen.entry(b.key).or_default();
                    let id = base.with((b.key, *nth));
                    *nth += 1;
                    if !visible {
                        continue;
                    }
                    let kept = laid.blocks[i].unwrap_or(0.0);
                    let inner = Rect::from_min_size(
                        pos2(origin.x, row.top() + PAD),
                        vec2(wrap, (row.height() - 2.0 * PAD).max(1.0)),
                    );
                    let used = self.block_widget(ui, w, &laid, b, id, inner, text, &mut actions);
                    if covers(&laid.carets, &b.chars) {
                        // Inside a selection: drawn selected.
                        let tint = ui.visuals().selection.bg_fill.gamma_multiply(0.45);
                        ui.painter().rect_filled(row, 4, tint);
                    }
                    let measured = (used + 2.0 * PAD).ceil();
                    if (measured - kept).abs() > 0.5 {
                        remember(&sizes, b.key, wrap, measured);
                        resized = true;
                    }
                }
                ICON if visible => {
                    let c = &s.callouts[i];
                    let accent = super::reader::callout_color(&c.kind);
                    let center = pos2(x - ICON_GAP / 2.0 - 1.0, row.center().y);
                    ui.painter().circle_filled(center, 8.0, accent);
                    ui.painter().text(
                        center,
                        egui::Align2::CENTER_CENTER,
                        callout_sign(&c.kind),
                        egui::FontId::proportional(11.0),
                        super::theme::paper(),
                    );
                }
                RULE if visible => {
                    ui.painter().hline(
                        origin.x..=origin.x + wrap,
                        row.center().y,
                        Stroke::new(1.0, super::theme::rule_strong()),
                    );
                }
                TASK if visible => {
                    let t = &s.tasks[i];
                    let size = (laid.body * super::theme::text_scale() * 0.95).clamp(12.0, 22.0);
                    let rect = Rect::from_min_size(
                        pos2(x + 1.0, row.center().y - size / 2.0),
                        Vec2::splat(size),
                    );
                    // Drags too: a press here must not reach the text box.
                    let response = ui.interact(
                        rect.expand(3.0),
                        base.with(("task", t.mark)),
                        Sense::click_and_drag(),
                    );
                    let words: String = text[t.text.clone()].trim().chars().take(80).collect();
                    response.widget_info(|| {
                        egui::WidgetInfo::selected(
                            egui::WidgetType::Checkbox,
                            true,
                            t.done,
                            if words.is_empty() {
                                "Task".to_owned()
                            } else {
                                words.clone()
                            },
                        )
                    });
                    let painter = ui.painter();
                    if t.done {
                        painter.rect_filled(rect, 4, super::theme::blue());
                        painter.line(
                            vec![
                                rect.left_center() + vec2(size * 0.22, 0.0),
                                rect.center_bottom() + vec2(-size * 0.08, -size * 0.25),
                                rect.right_top() + vec2(-size * 0.2, size * 0.25),
                            ],
                            Stroke::new(1.8, super::theme::paper()),
                        );
                    } else {
                        let ink = if response.hovered() {
                            super::theme::ink()
                        } else {
                            super::theme::mark_ink()
                        };
                        painter.rect_stroke(
                            rect,
                            4,
                            Stroke::new(1.5, ink),
                            egui::StrokeKind::Inside,
                        );
                    }
                    if response.hovered() {
                        ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
                    }
                    if response.clicked() {
                        actions.0.push(Action::Toggle {
                            mark: t.mark,
                            done: t.done,
                        });
                    }
                }
                INLINE => {
                    let m = &s.inline[i];
                    let Some(l) = &laid.inline[i] else { continue };
                    let row_start = galley.rows[p.2.unwrap().0].rect.left() + origin.x;
                    if x - row_start < l.width - 0.5 {
                        // A line break took the formula's room: lay it out as text.
                        mark_broken(&ctx, w.editor, laid.text_len, wrap, i);
                        resized = true;
                        continue;
                    }
                    if !visible {
                        continue;
                    }
                    let f = super::math::prepare(ui, &m.tex, false, l.size);
                    // Text is centred in the row: so is its baseline.
                    let baseline = row.top() + (row.height() - l.line) / 2.0 + l.ascent;
                    let left = x - l.width + 1.0;
                    super::math::paint_at(ui, &f, pos2(left, baseline));
                    let rect = Rect::from_min_max(
                        pos2(x - l.width, baseline - f.ascent),
                        pos2(x, baseline + f.descent),
                    );
                    let response = ui.interact(
                        rect,
                        base.with(("inline", m.bytes.start)),
                        Sense::click_and_drag(),
                    );
                    response.widget_info(|| {
                        egui::WidgetInfo::labeled(
                            egui::WidgetType::Label,
                            true,
                            format!("Formula {}", m.tex.trim()),
                        )
                    });
                    if response.clicked() {
                        let c = m.chars.start + 1;
                        actions.0.push(Action::Select(c, c));
                    }
                }
                _ => {}
            }
        }
        drop(sizes);
        // The caret this frame ended with: anything it entered or left is
        // laid out again now, rather than a frame late.
        let focused = ctx.memory(|m| m.has_focus(w.editor));
        let caret = focused
            .then(|| {
                egui::text_edit::TextEditState::load(&ctx, w.editor)
                    .and_then(|s| s.cursor.char_range())
            })
            .flatten()
            .map(|r| {
                let (a, z) = (r.primary.index, r.secondary.index);
                a.min(z)..a.max(z)
            });
        let extras = super::multi::load_in(&ctx, &w.note, w.editor)
            .map(|m| m.extra)
            .unwrap_or_default();
        let carets = Widgets::carets(caret, &extras, &s, text);
        if resized || revealed(&s, &carets) != laid.revealed {
            ctx.request_discard("Live Preview widgets changed size or the caret moved into one");
            ctx.request_repaint();
        }
        actions
    }

    /// One block's widget in `inner`; returns the height it used.
    #[allow(clippy::too_many_arguments)]
    fn block_widget(
        &mut self,
        ui: &mut egui::Ui,
        w: &Widgets,
        laid: &Laid,
        b: &Block,
        id: egui::Id,
        inner: Rect,
        text: &str,
        actions: &mut Actions,
    ) -> f32 {
        // As tall as the widget wants: its height is measured, not imposed
        // (a short estimate is corrected before the frame is shown).
        let room = Rect::from_min_size(inner.min, vec2(inner.width(), 100_000.0));
        let mut child = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(room)
                .layout(egui::Layout::top_down(egui::Align::Min))
                .id_salt(id),
        );
        let ctx = ui.ctx().clone();
        // Under the widget's own controls: presses on the widget never reach
        // the text box (egui gives a press to the topmost widget that senses
        // drags). A click on bare widget space does the kind's default below.
        let bare = ui.interact(
            inner.expand2(vec2(0.0, PAD)),
            id.with("block"),
            Sense::click_and_drag(),
        );
        let mut default = None;
        match &b.kind {
            Kind::Picture { target, wiki, alt } => {
                let image = image_ref(target, *wiki, alt);
                let response = super::images::show(&mut child, &image);
                let picture = response.sense.senses_click();
                // Media slice: a click that paused or played an animation
                // does not also select the picture's Markdown.
                if picture && response.clicked() && !super::media::took_click(&ctx, &response) {
                    actions.0.push(Action::Select(b.chars.start, b.chars.end));
                }
                if picture {
                    self.resize_handle(ui, id, b, &response, inner.width(), text, actions);
                }
                // Beside the picture: the caret after it, as on a text line.
                default = Some(Action::Select(b.chars.end, b.chars.end));
            }
            Kind::Embed(dest) => {
                let link = super::reader::ReadLink {
                    destination: dest.clone(),
                    wiki: true,
                };
                let mut opened = None;
                egui::ScrollArea::vertical()
                    .id_salt(id.with("embed_scroll"))
                    .max_height(EMBED_MAX)
                    .auto_shrink([false, true])
                    .show(&mut child, |ui| {
                        if let Some((path, view)) = crate::workflow::base_embed(dest) {
                            opened = self
                                .base_embed(ui, super::bases_view::more::Embedded::File(path, view))
                                .map(Action::Open);
                        } else if is_canvas(dest) {
                            opened = canvas_card(ui, dest).then(|| Action::Canvas(dest.clone()));
                        } else {
                            opened = match self.embed_card_in(ui, &link, &w.note) {
                                Some(super::preview::EmbedOpen::Link(l)) => Some(Action::Follow(l)),
                                Some(super::preview::EmbedOpen::Note(n)) => Some(Action::Open(n)),
                                None => None,
                            };
                        }
                    });
                actions.0.extend(opened);
                if source_button(ui, id, inner, "Edit the embed's Markdown") {
                    // After `]]`: inside `![[` the embed suggestions would open.
                    actions.0.push(Action::Select(b.chars.end, b.chars.end));
                }
            }
            Kind::Table(table) => {
                self.table_widget(&mut child, id, laid, b, table, text, actions);
                default = Some(Action::Select(b.chars.end, b.chars.end));
            }
            Kind::Math(tex) => {
                super::math::math(&mut child, tex, true, math_size(laid.body));
                if bare.hovered() {
                    ctx.set_cursor_icon(egui::CursorIcon::Text);
                }
                let c = b.chars.start + 2;
                default = Some(Action::Select(c, c));
            }
            // Mermaid slice: the diagram as the Read view draws it; a click
            // shows its source.
            Kind::Diagram(source) => {
                // mm-polish: `internal-link` nodes open their note.
                if let Some(link) = super::mermaid::show_links(&mut child, source) {
                    actions.0.push(Action::Follow(link));
                }
                let c = b.chars.start + 3;
                default = Some(Action::Select(c, c));
            }
            // Toolbar slice: drawn as the Read view draws it; a click puts
            // the caret in its text.
            Kind::Aligned => {
                let source = &text[b.bytes.clone()];
                if let Some(link) = super::reader::draw_aligned_source(&mut child, b.key, source) {
                    actions.0.push(Action::Follow(link));
                }
                if bare.hovered() {
                    ctx.set_cursor_icon(egui::CursorIcon::Text);
                }
                let open = source.find('>').map_or(0, |p| source[..=p].chars().count());
                let c = b.chars.start + open;
                default = Some(Action::Select(c, c));
            }
            Kind::Properties => {
                // Clicking the card (not its buttons) shows its Markdown.
                let yaml = crate::tags::front_matter(text).map_or("", |(yaml, _)| yaml);
                let rows = super::reader::properties(yaml);
                if let Some(edit) = self.properties_card(&mut child, &w.note, &rows) {
                    actions.0.push(Action::Edit(edit));
                }
                let c = b.chars.start + 4;
                default = Some(Action::Select(c, c));
            }
        }
        if bare.clicked() {
            actions.0.extend(default);
        }
        child.min_rect().height()
    }

    /// The drag handle at a picture's lower right corner: dragging shows the
    /// new size; letting go writes it as the picture's `|width`.
    #[allow(clippy::too_many_arguments)]
    fn resize_handle(
        &self,
        ui: &mut egui::Ui,
        id: egui::Id,
        b: &Block,
        picture: &egui::Response,
        available: f32,
        text: &str,
        actions: &mut Actions,
    ) {
        let ctx = ui.ctx().clone();
        let handle = Rect::from_min_size(
            picture.rect.right_bottom() - Vec2::splat(16.0),
            Vec2::splat(16.0),
        );
        let response = ui.interact(handle, id.with("resize"), Sense::drag());
        response.widget_info(|| {
            egui::WidgetInfo::labeled(egui::WidgetType::Other, true, "Resize picture")
        });
        let slot = id.with("resize_width");
        if response.drag_started() {
            ctx.data_mut(|d| d.insert_temp(slot, picture.rect.width()));
        }
        let mut width: Option<f32> = ctx.data(|d| d.get_temp(slot));
        if response.dragged() {
            if let Some(w) = &mut width {
                *w = (*w + response.drag_delta().x).clamp(24.0, available);
                ctx.data_mut(|d| d.insert_temp(slot, *w));
            }
        }
        let show = response.hovered() || response.dragged() || picture.hovered();
        if response.hovered() || response.dragged() {
            ctx.set_cursor_icon(egui::CursorIcon::ResizeNwSe);
        }
        let painter = ui.painter();
        if show {
            let ink = if response.hovered() || response.dragged() {
                super::theme::blue()
            } else {
                Color32::from_white_alpha(220)
            };
            for k in [4.0, 8.0, 12.0] {
                painter.line_segment(
                    [
                        handle.right_bottom() + vec2(-k - 1.0, -2.0),
                        handle.right_bottom() + vec2(-2.0, -k - 1.0),
                    ],
                    Stroke::new(1.6, ink),
                );
            }
        }
        if let (true, Some(w)) = (response.dragged(), width) {
            let scale = w / picture.rect.width().max(1.0);
            let outline = Rect::from_min_size(picture.rect.min, picture.rect.size() * scale);
            painter.rect_stroke(
                outline,
                2,
                Stroke::new(2.0, super::theme::blue()),
                egui::StrokeKind::Inside,
            );
            painter.text(
                outline.right_bottom() + vec2(-6.0, -6.0),
                egui::Align2::RIGHT_BOTTOM,
                format!("{} pt", w.round()),
                egui::FontId::proportional(12.0),
                super::theme::blue(),
            );
        }
        if response.drag_stopped() {
            ctx.data_mut(|d| d.remove::<f32>(slot));
            if let Some(w) = width.filter(|w| (*w - picture.rect.width()).abs() >= 1.0) {
                actions.0.push(Action::Resize {
                    bytes: b.bytes.clone(),
                    line: text[b.bytes.clone()].to_owned(),
                    width: w.round() as u32,
                });
            }
        }
    }

    /// A table as a grid; clicking a cell puts the caret in its text.
    #[allow(clippy::too_many_arguments)]
    fn table_widget(
        &self,
        ui: &mut egui::Ui,
        id: egui::Id,
        laid: &Laid,
        b: &Block,
        table: &Table,
        text: &str,
        actions: &mut Actions,
    ) {
        let source = &text[b.bytes.clone()];
        let g = table_cached(ui, b.key, source, table, laid.wrap, laid.body);
        let (rect, _) =
            ui.allocate_exact_size(vec2(g.width.min(laid.wrap), g.height), Sense::hover());
        let painter = ui.painter_at(rect.expand(1.0));
        painter.rect_filled(rect, 4, super::theme::surface());
        let header = Rect::from_min_size(rect.min, vec2(g.width, g.rows[0]));
        painter.rect_filled(
            header,
            egui::CornerRadius {
                nw: 4,
                ne: 4,
                sw: 0,
                se: 0,
            },
            super::theme::code_bg(),
        );
        let line = Stroke::new(1.0, super::theme::rule_strong());
        let mut y = rect.top();
        for (r, height) in g.rows.iter().enumerate() {
            let mut x = rect.left();
            for (c, width) in g.cols.iter().enumerate() {
                let cell = Rect::from_min_size(pos2(x, y), vec2(*width, *height));
                let response = ui.interact(
                    cell.intersect(rect),
                    id.with(("cell", r, c)),
                    Sense::click_and_drag(),
                );
                let galley = &g.cells[r][c];
                let words = galley.job.text.trim().to_owned();
                response.widget_info(|| {
                    egui::WidgetInfo::labeled(
                        egui::WidgetType::Button,
                        true,
                        if words.is_empty() {
                            format!("Empty cell, row {} column {}", r + 1, c + 1)
                        } else {
                            words.clone()
                        },
                    )
                });
                if response.hovered() {
                    painter.rect_filled(cell.shrink(1.0), 0, super::theme::hover());
                    ui.ctx().set_cursor_icon(egui::CursorIcon::Text);
                }
                let inner = cell.shrink2(CELL_PAD);
                let left = match table.align.get(c) {
                    Some(egui::Align::Center) => inner.center().x - galley.rect.width() / 2.0,
                    Some(egui::Align::Max) => inner.right() - galley.rect.width(),
                    _ => inner.left(),
                };
                let at = pos2(left - galley.rect.left(), inner.top());
                painter.galley(at, galley.clone(), super::theme::ink());
                if response.clicked() {
                    let pointer = response.interact_pointer_pos().unwrap_or(inner.left_top());
                    let offset = galley.cursor_from_pos(pointer - at).ccursor.index;
                    if let Some(c) = cell_char(text, b, table, r, c, offset) {
                        actions.0.push(Action::Select(c, c));
                    }
                }
                x += width;
                if c + 1 < g.cols.len() {
                    painter.vline(x, y..=y + height, line);
                }
            }
            y += height;
            if r + 1 < g.rows.len() {
                painter.hline(rect.x_range(), y, line);
            }
        }
        painter.rect_stroke(rect, 4, line, egui::StrokeKind::Inside);
    }

    /// After the editor has finished its frame: do what widget clicks asked.
    pub(in crate::desktop) fn finish_widgets(
        &mut self,
        ctx: &egui::Context,
        note: &str,
        editor: egui::Id,
        actions: Actions,
    ) {
        for action in actions.0 {
            let selection = egui::text_edit::TextEditState::load(ctx, editor)
                .and_then(|s| s.cursor.char_range())
                .map(|r| (r.secondary.index, r.primary.index));
            let Some(text) = self.buffers.get(note).map(|b| b.text.clone()) else {
                return;
            };
            match action {
                Action::Select(a, z) => {
                    let chars = text.chars().count();
                    let mut state =
                        egui::text_edit::TextEditState::load(ctx, editor).unwrap_or_default();
                    state.cursor.set_char_range(Some(CCursorRange::two(
                        CCursor::new(a.min(chars)),
                        CCursor::new(z.min(chars)),
                    )));
                    state.store(ctx, editor);
                    ctx.memory_mut(|m| m.request_focus(editor));
                    ctx.request_discard("Live Preview: a widget's Markdown is shown");
                    ctx.request_repaint();
                }
                Action::Toggle { mark, done } => {
                    if let Some(next) = toggle_task(&text, mark, done) {
                        // One character for one: the caret stays where it is.
                        let at = text[..mark].chars().count() + 3;
                        let selection = selection.unwrap_or((at, at));
                        self.apply_edit_in(
                            ctx,
                            note,
                            editor,
                            super::format::Edit {
                                text: next,
                                selection,
                            },
                        );
                    }
                }
                Action::Resize { bytes, line, width } => {
                    if text.get(bytes.clone()) != Some(line.as_str()) {
                        continue;
                    }
                    let Some(new_line) = resize_source(&line, width) else {
                        continue;
                    };
                    let mut next = text.clone();
                    next.replace_range(bytes.clone(), &new_line);
                    let end = text[..bytes.end].chars().count();
                    let delta = new_line.chars().count() as isize - line.chars().count() as isize;
                    let shift = |p: usize| {
                        if p >= end {
                            (p as isize + delta).max(0) as usize
                        } else {
                            p
                        }
                    };
                    // No caret yet: put it after the picture's line, not in it.
                    let below = (end + 1).min(next.chars().count());
                    let selection = selection.map_or((below, below), |(a, z)| (shift(a), shift(z)));
                    self.apply_edit_in(
                        ctx,
                        note,
                        editor,
                        super::format::Edit {
                            text: next,
                            selection,
                        },
                    );
                }
                Action::Edit(edit) => {
                    // Keep the caret: after the properties it moves with them.
                    let end = |t: &str| {
                        crate::tags::front_matter(t).map_or(0, |(_, e)| t[..e].chars().count())
                    };
                    let (old, new) = (end(&text), end(&edit.text));
                    let shift = |p: usize| {
                        if p >= old {
                            (p as isize + new as isize - old as isize).max(0) as usize
                        } else {
                            p.min(new)
                        }
                    };
                    let selection = selection.map_or((new, new), |(a, z)| (shift(a), shift(z)));
                    self.apply_edit_in(
                        ctx,
                        note,
                        editor,
                        super::format::Edit {
                            text: edit.text,
                            selection,
                        },
                    );
                }
                Action::Follow(link) => self.follow_read_link(ctx, &link),
                Action::Open(id) => self.select(&id),
                Action::Canvas(dest) => {
                    let name = dest
                        .split(['#', '|'])
                        .next()
                        .unwrap_or("")
                        .trim()
                        .to_lowercase();
                    let found = self.canvas_list(ctx).into_iter().find(|p| {
                        let p = p.to_lowercase();
                        p == name || p.ends_with(&format!("/{name}"))
                    });
                    match found {
                        Some(path) => self.open_canvas(ctx, &path),
                        None => {
                            self.notice = Some(format!("No canvas named {name} in this notebook."))
                        }
                    }
                }
            }
        }
    }
}

fn is_canvas(dest: &str) -> bool {
    dest.split(['#', '|'])
        .next()
        .is_some_and(|p| p.trim().to_lowercase().ends_with(".canvas"))
}

/// A canvas embed: its name and a button that opens it. True when clicked.
fn canvas_card(ui: &mut egui::Ui, dest: &str) -> bool {
    let name = dest.split(['#', '|']).next().unwrap_or(dest).trim();
    let mut open = false;
    egui::Frame::NONE
        .fill(super::theme::surface())
        .stroke(Stroke::new(1.0, super::theme::rule()))
        .corner_radius(8)
        .inner_margin(egui::Margin::symmetric(14, 10))
        .show(ui, |ui| {
            ui.set_width(ui.available_width().max(1.0));
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("Canvas")
                        .size(12.5)
                        .color(super::theme::muted()),
                );
                ui.add(
                    egui::Label::new(RichText::new(name).size(14.5).color(super::theme::ink()))
                        .truncate(),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    open = ui
                        .add(super::chrome::Action::new("Open canvas").small())
                        .clicked();
                });
            });
        });
    open
}

/// A small "</>" button at a widget's upper right corner that shows its
/// Markdown. True when clicked.
fn source_button(ui: &mut egui::Ui, id: egui::Id, inner: Rect, label: &str) -> bool {
    let rect = Rect::from_min_size(
        pos2(inner.right() - 34.0, inner.top() + 4.0),
        vec2(30.0, 20.0),
    );
    let response = ui.interact(rect, id.with("source"), Sense::click());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, label));
    let painter = ui.painter();
    if response.hovered() {
        painter.rect_filled(rect, 4, super::theme::hover());
    }
    painter.text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        "</>",
        egui::FontId::monospace(11.0),
        if response.hovered() {
            super::theme::ink()
        } else {
            super::theme::muted()
        },
    );
    response.on_hover_text(label).clicked()
}
