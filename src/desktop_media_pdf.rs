//! PDF page previews and the PDF viewer (media slice).
//!
//! `![[doc.pdf]]` and `![[doc.pdf#page=3]]` show a rendered page with page
//! arrows, "page N of M", Open and Expand; Expand opens a viewer over the
//! window with scrolling pages, zoom, page thumbnails and go to page. Pages
//! are drawn by CoreGraphics on one background thread and kept in a
//! least-recently-used store keyed by file, version, page and width; only
//! pages on screen (and the next one) are asked for. The pure parts (zoom,
//! page stepping, parsing "go to page", which page is in view, width
//! buckets) are tested on their own.
use super::super::*;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

// ---------------------------------------------------------------- pure

/// Zoom steps offered by − and +.
pub(in crate::desktop) const ZOOM_STEPS: [f32; 15] = [
    0.25, 0.33, 0.5, 0.67, 0.75, 0.9, 1.0, 1.1, 1.25, 1.5, 1.75, 2.0, 2.5, 3.0, 4.0,
];
/// Pages whose sizes are read, at most; later pages take the last size.
pub(in crate::desktop) const MAX_SIZED: usize = 2000;
/// Pages a viewer lays out, at most.
pub(in crate::desktop) const MAX_PAGES: usize = 20_000;
/// Widest page picture drawn, in pixels.
pub(in crate::desktop) const MAX_WIDTH: u32 = 3072;
/// A preview's page is at most this tall, in points.
pub(in crate::desktop) const PREVIEW_HEIGHT: f32 = 520.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(in crate::desktop) enum Zoom {
    FitWidth,
    FitPage,
    Scale(f32),
}
/// Points of screen per point of page.
pub(in crate::desktop) fn scale(zoom: Zoom, page: [f32; 2], room: [f32; 2]) -> f32 {
    let (pw, ph) = (page[0].max(1.0), page[1].max(1.0));
    let s = match zoom {
        Zoom::FitWidth => room[0] / pw,
        Zoom::FitPage => (room[0] / pw).min(room[1] / ph),
        Zoom::Scale(s) => s,
    };
    s.clamp(ZOOM_STEPS[0] * 0.5, ZOOM_STEPS[ZOOM_STEPS.len() - 1])
}
/// The next zoom step above (`up`) or below the current scale.
pub(in crate::desktop) fn step_zoom(current: f32, up: bool) -> f32 {
    if up {
        ZOOM_STEPS
            .iter()
            .copied()
            .find(|s| *s > current + 0.005)
            .unwrap_or(ZOOM_STEPS[ZOOM_STEPS.len() - 1])
    } else {
        ZOOM_STEPS
            .iter()
            .rev()
            .copied()
            .find(|s| *s < current - 0.005)
            .unwrap_or(ZOOM_STEPS[0])
    }
}
/// Page `page` moved by `delta`, kept within 1..=count.
pub(in crate::desktop) fn step_page(page: usize, delta: i64, count: usize) -> usize {
    let count = count.max(1) as i64;
    (page as i64 + delta).clamp(1, count) as usize
}
/// "3", " 12 ", "p. 4": a page within 1..=count.
pub(in crate::desktop) fn parse_page(text: &str, count: usize) -> Option<usize> {
    let digits: String = text
        .trim()
        .trim_start_matches(|c: char| !c.is_ascii_digit())
        .chars()
        .take_while(char::is_ascii_digit)
        .collect();
    let n: usize = digits.parse().ok()?;
    (1..=count).contains(&n).then_some(n)
}
/// A width in pixels rounded up to a multiple of 64 (so small resizes reuse
/// a picture), within 64..=`MAX_WIDTH`.
pub(in crate::desktop) fn width_bucket(pixels: f32) -> u32 {
    let px = if pixels.is_finite() {
        pixels.max(1.0)
    } else {
        64.0
    };
    ((px / 64.0).ceil() as u32 * 64).clamp(64, MAX_WIDTH)
}
/// A page picture's width in pixels for about `pixels` wide: a width
/// bucket, narrowed so neither side passes the GPU's largest texture
/// (`max_side`) for a page `ratio` times as tall as it is wide.
pub(in crate::desktop) fn fit_width(pixels: f32, ratio: f32, max_side: u32) -> u32 {
    let ratio = if ratio.is_finite() && ratio > 0.0 {
        ratio
    } else {
        1.0
    };
    let max = max_side.max(1) as f32;
    let bucket = width_bucket(pixels);
    let limit = ((max - 1.0) / ratio).min(max).min(MAX_WIDTH as f32);
    if bucket as f32 <= limit {
        bucket
    } else if limit >= 64.0 {
        (limit / 64.0).floor() as u32 * 64
    } else {
        (limit.floor() as u32).max(1)
    }
}
/// Where each page starts, laid out top to bottom with `gap` between.
pub(in crate::desktop) fn offsets(heights: &[f32], gap: f32) -> Vec<f32> {
    let mut out = Vec::with_capacity(heights.len() + 1);
    let mut y = 0.0;
    for h in heights {
        out.push(y);
        y += h + gap;
    }
    out.push(y);
    out
}
/// The page (1-based) showing at height `y` of the layout from `offsets`.
pub(in crate::desktop) fn page_at(offsets: &[f32], y: f32) -> usize {
    let pages = offsets.len().saturating_sub(1).max(1);
    offsets[..offsets.len().saturating_sub(1)]
        .partition_point(|o| *o <= y)
        .clamp(1, pages)
}
/// Pages (1-based) whose text holds `query` (any case), with how many
/// times; at most `limit` hits in all.
pub(in crate::desktop) fn find(pages: &[String], query: &str, limit: usize) -> Vec<(usize, usize)> {
    let query = query.trim().to_lowercase();
    if query.is_empty() {
        return Vec::new();
    }
    let mut out = Vec::new();
    let mut total = 0;
    for (i, text) in pages.iter().enumerate() {
        let n = text.to_lowercase().matches(&query).count();
        if n > 0 {
            out.push((i + 1, n));
            total += n;
            if total >= limit {
                break;
            }
        }
    }
    out
}
/// "3 matches on 2 pages".
pub(in crate::desktop) fn found_text(hits: &[(usize, usize)]) -> String {
    let n: usize = hits.iter().map(|h| h.1).sum();
    match (n, hits.len()) {
        (0, _) => "No matches".to_owned(),
        (1, _) => "1 match".to_owned(),
        (n, 1) => format!("{n} matches on 1 page"),
        (n, p) => format!("{n} matches on {p} pages"),
    }
}

/// "PDF · page 2 of 9".
pub(in crate::desktop) fn page_text(page: usize, count: usize) -> String {
    format!("PDF · page {page} of {count}")
}

// ---------------------------------------------------------------- the library

/// A file's version: modification time and length.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(in crate::desktop) struct Stamp(u128, u64);
impl Stamp {
    pub(in crate::desktop) fn of(path: &Path) -> Option<Self> {
        let meta = std::fs::symlink_metadata(path).ok()?;
        (meta.is_file() && !meta.file_type().is_symlink()).then(|| {
            let modified = meta
                .modified()
                .ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map_or(0, |d| d.as_nanos());
            Self(modified, meta.len())
        })
    }
}
type PageKey = (PathBuf, Stamp, usize, u32);

#[derive(Clone, Debug, PartialEq)]
pub(in crate::desktop) struct DocInfo {
    pub pages: usize,
    /// Each page's displayed size in points (the first `MAX_SIZED`).
    pub sizes: Vec<[f32; 2]>,
}
impl DocInfo {
    pub(in crate::desktop) fn size(&self, page: usize) -> [f32; 2] {
        self.sizes
            .get(page.saturating_sub(1))
            .or(self.sizes.last())
            .copied()
            .unwrap_or([612.0, 792.0])
    }
}
#[derive(Clone, Debug, PartialEq)]
pub(in crate::desktop) enum Fail {
    Locked,
    Unreadable,
}
#[derive(Clone, Debug, PartialEq)]
pub(in crate::desktop) enum DocState {
    Loading,
    Ready(Arc<DocInfo>),
    Failed(Fail),
}
struct Doc {
    stamp: Stamp,
    checked: Instant,
    state: DocState,
}
struct Page {
    texture: egui::TextureHandle,
    size: [u32; 2],
}
enum Job {
    Info(PathBuf, Stamp),
    Render(PageKey),
    Text(PathBuf, Stamp),
}
enum Done {
    Info(PathBuf, Stamp, Result<DocInfo, Fail>),
    /// A drawn page, made ready for upload on the PDF thread.
    Page(PageKey, Option<egui::ColorImage>),
    Text(PathBuf, Stamp, Result<Vec<String>, String>),
}
/// A document's text for search: being read, read, or not readable.
#[derive(Clone, Debug)]
pub(in crate::desktop) enum Text {
    Reading,
    Ready(Arc<Vec<String>>),
    Failed(String),
}
/// Pages and bytes of text read for search, at most.
const TEXT_PAGES: usize = 5000;
const TEXT_BYTES: usize = 16 * 1024 * 1024;
/// Page pictures kept, in RGBA bytes and entries.
const BUDGET: usize = 192 * 1024 * 1024;
const MAX_ENTRIES: usize = 600;
const MAX_DOCS: usize = 64;

/// The window's PDFs: what each holds, and drawn pages.
pub(in crate::desktop) struct PdfLib {
    docs: HashMap<PathBuf, Doc>,
    pages: images::Lru<PageKey, Page>,
    /// A drawn width of each page, for a stand-in while another renders.
    any_width: HashMap<(PathBuf, Stamp, usize), u32>,
    pending: HashSet<PageKey>,
    jobs: Option<mpsc::Sender<Job>>,
    done_tx: mpsc::Sender<Done>,
    done_rx: mpsc::Receiver<Done>,
    /// Previews drawn this frame, per (note, file): their page states.
    seen: HashMap<(Option<String>, String), usize>,
    pub viewer: Option<Viewer>,
    /// Pages drawn by the background thread so far (tests, diagnostics).
    pub rendered: u64,
    /// The viewer's document text, for search (one document at a time).
    text: Option<(PathBuf, Stamp, Text)>,
}
impl Default for PdfLib {
    fn default() -> Self {
        let (done_tx, done_rx) = mpsc::channel();
        Self {
            docs: HashMap::new(),
            pages: images::Lru::new(BUDGET, MAX_ENTRIES),
            any_width: HashMap::new(),
            pending: HashSet::new(),
            jobs: None,
            done_tx,
            done_rx,
            seen: HashMap::new(),
            viewer: None,
            rendered: 0,
            text: None,
        }
    }
}
pub(in crate::desktop) type Shared = Arc<Mutex<PdfLib>>;
pub(in crate::desktop) fn lib(ctx: &egui::Context) -> Shared {
    ctx.data_mut(|d| {
        d.get_temp_mut_or_insert_with(egui::Id::new("media_pdf_library"), Shared::default)
            .clone()
    })
}
pub(in crate::desktop) fn lock(shared: &Shared) -> std::sync::MutexGuard<'_, PdfLib> {
    shared.lock().unwrap_or_else(|e| e.into_inner())
}

impl PdfLib {
    /// Take finished work: document facts and drawn pages (uploaded here).
    pub(in crate::desktop) fn poll(&mut self, ctx: &egui::Context) {
        while let Ok(done) = self.done_rx.try_recv() {
            match done {
                Done::Info(path, stamp, result) => {
                    if let Some(doc) = self.docs.get_mut(&path).filter(|d| d.stamp == stamp) {
                        doc.state = match result {
                            Ok(info) => DocState::Ready(Arc::new(info)),
                            Err(fail) => DocState::Failed(fail),
                        };
                    }
                }
                Done::Page(key, result) => {
                    self.pending.remove(&key);
                    let Some(image) = result else { continue };
                    let max = ctx.input(|i| i.max_texture_side);
                    if image.size[0] > max || image.size[1] > max {
                        continue;
                    }
                    let size = [image.size[0] as u32, image.size[1] as u32];
                    let bytes = image.pixels.len() * 4;
                    let texture = ctx.load_texture(
                        format!("pdf:{}#{}@{}", key.0.display(), key.2, key.3),
                        image,
                        egui::TextureOptions::LINEAR,
                    );
                    self.rendered += 1;
                    if self.any_width.len() > 4 * MAX_ENTRIES {
                        self.any_width.clear();
                    }
                    self.any_width.insert((key.0.clone(), key.1, key.2), key.3);
                    self.pages.insert(key, Page { texture, size }, bytes);
                }
                Done::Text(path, stamp, result) => {
                    if let Some((p, s, text)) = &mut self.text {
                        if *p == path && *s == stamp {
                            *text = match result {
                                Ok(pages) => Text::Ready(Arc::new(pages)),
                                Err(e) => Text::Failed(e),
                            };
                        }
                    }
                }
            }
        }
    }
    pub(in crate::desktop) fn next_frame(&mut self) {
        self.pages.next_frame();
        self.seen.clear();
    }
    /// What `path` holds (read in the background the first time, and again
    /// when the file changes).
    pub(in crate::desktop) fn info(
        &mut self,
        ctx: &egui::Context,
        path: &Path,
    ) -> (DocState, Option<Stamp>) {
        if let Some(doc) = self.docs.get(path) {
            if doc.checked.elapsed() < Duration::from_secs(1) {
                return (doc.state.clone(), Some(doc.stamp));
            }
        }
        let Some(stamp) = Stamp::of(path) else {
            self.docs.remove(path);
            return (DocState::Failed(Fail::Unreadable), None);
        };
        if let Some(doc) = self.docs.get_mut(path) {
            if doc.stamp == stamp {
                doc.checked = Instant::now();
                return (doc.state.clone(), Some(stamp));
            }
        }
        if self.docs.len() >= MAX_DOCS {
            self.docs.clear();
        }
        self.docs.insert(
            path.to_path_buf(),
            Doc {
                stamp,
                checked: Instant::now(),
                state: DocState::Loading,
            },
        );
        self.send(ctx, Job::Info(path.to_path_buf(), stamp));
        (DocState::Loading, Some(stamp))
    }
    /// Page `page` (`ratio` times as tall as wide) about `width` pixels
    /// wide: asked for when missing; until it comes, another width of the
    /// same page if one is kept.
    pub(in crate::desktop) fn page(
        &mut self,
        ctx: &egui::Context,
        path: &Path,
        stamp: Stamp,
        page: usize,
        width: f32,
        ratio: f32,
    ) -> Option<(egui::TextureId, [u32; 2])> {
        let max = ctx.input(|i| i.max_texture_side) as u32;
        let key = (
            path.to_path_buf(),
            stamp,
            page,
            fit_width(width, ratio, max),
        );
        if let Some(p) = self.pages.get(&key) {
            return Some((p.texture.id(), p.size));
        }
        if self.pending.insert(key.clone()) {
            self.send(ctx, Job::Render(key.clone()));
        }
        let other = *self.any_width.get(&(key.0.clone(), stamp, page))?;
        let p = self.pages.get(&(key.0, stamp, page, other))?;
        Some((p.texture.id(), p.size))
    }
    /// The text of `path` for search, read in the background once.
    pub(in crate::desktop) fn text(
        &mut self,
        ctx: &egui::Context,
        path: &Path,
        stamp: Stamp,
    ) -> Text {
        if let Some((p, s, text)) = &self.text {
            if p == path && *s == stamp {
                return text.clone();
            }
        }
        self.text = Some((path.to_path_buf(), stamp, Text::Reading));
        self.send(ctx, Job::Text(path.to_path_buf(), stamp));
        Text::Reading
    }
    fn send(&mut self, ctx: &egui::Context, job: Job) {
        if self.jobs.is_none() {
            let (tx, rx) = mpsc::channel::<Job>();
            let done = self.done_tx.clone();
            let ctx = ctx.clone();
            let spawned = std::thread::Builder::new()
                .name("note-lab-pdf".into())
                .spawn(move || worker(rx, done, ctx));
            if spawned.is_err() {
                return;
            }
            self.jobs = Some(tx);
        }
        if self.jobs.as_ref().is_some_and(|tx| tx.send(job).is_err()) {
            self.jobs = None;
        }
    }
    /// An occurrence number for a preview of `target` in `note` this frame.
    fn occurrence(&mut self, note: Option<String>, target: &str) -> usize {
        let n = self.seen.entry((note, target.to_owned())).or_default();
        *n += 1;
        *n
    }
    #[cfg(test)]
    pub(in crate::desktop) fn cache_use(&self) -> (usize, usize) {
        (self.pages.bytes(), self.pages.len())
    }
}

/// The background thread: newest requests first (what is on screen now),
/// with a few documents kept open.
fn worker(rx: mpsc::Receiver<Job>, done: mpsc::Sender<Done>, ctx: egui::Context) {
    #[cfg(target_os = "macos")]
    {
        type Open = Vec<(PathBuf, Stamp, super::sys::Pdf)>;
        let mut open: Open = Vec::new();
        // A few documents stay open (on this thread only).
        fn get(open: &mut Open, path: &PathBuf, stamp: Stamp) -> Result<usize, Fail> {
            if let Some(i) = open.iter().position(|(p, s, _)| p == path && *s == stamp) {
                return Ok(i);
            }
            let pdf = super::sys::Pdf::open(path).map_err(|e| match e {
                super::sys::PdfError::Locked => Fail::Locked,
                _ => Fail::Unreadable,
            })?;
            open.retain(|(p, _, _)| p != path);
            if open.len() >= 4 {
                open.remove(0);
            }
            open.push((path.clone(), stamp, pdf));
            Ok(open.len() - 1)
        }
        while let Ok(first) = rx.recv() {
            let mut batch = vec![first];
            batch.extend(rx.try_iter());
            for job in batch.into_iter().rev() {
                let out = match job {
                    Job::Info(path, stamp) => {
                        let result = get(&mut open, &path, stamp).map(|i| {
                            let pdf = &open[i].2;
                            let pages = pdf.pages().min(MAX_PAGES);
                            let sizes = (1..=pages.min(MAX_SIZED))
                                .map(|n| {
                                    pdf.page_size(n)
                                        .map_or([612.0, 792.0], |[w, h]| [w as f32, h as f32])
                                })
                                .collect();
                            DocInfo { pages, sizes }
                        });
                        Done::Info(path, stamp, result)
                    }
                    Job::Render(key) => {
                        let result = get(&mut open, &key.0, key.1)
                            .ok()
                            .and_then(|i| open[i].2.render(key.2, key.3))
                            .map(|(size, rgba)| {
                                egui::ColorImage::from_rgba_premultiplied(
                                    [size[0] as usize, size[1] as usize],
                                    &rgba,
                                )
                            });
                        Done::Page(key, result)
                    }
                    Job::Text(path, stamp) => {
                        let result = super::av::pdf_text(&path, TEXT_PAGES, TEXT_BYTES);
                        Done::Text(path, stamp, result)
                    }
                };
                if done.send(out).is_err() {
                    return;
                }
                ctx.request_repaint();
            }
        }
    }
    #[cfg(not(target_os = "macos"))]
    {
        while let Ok(job) = rx.recv() {
            let out = match job {
                Job::Info(path, stamp) => Done::Info(path, stamp, Err(Fail::Unreadable)),
                Job::Render(key) => Done::Page(key, None),
                Job::Text(path, stamp) => Done::Text(path, stamp, Err("search needs macOS".into())),
            };
            if done.send(out).is_err() {
                return;
            }
            ctx.request_repaint();
        }
    }
}

// ---------------------------------------------------------------- the preview

/// A page of the PDF at `path` in the note, with its controls. `None` when
/// the file cannot be read as a PDF (the caller shows its card).
pub(in crate::desktop) fn preview(
    ui: &mut egui::Ui,
    image: &images::ImageRef,
    path: &Path,
) -> Option<egui::Response> {
    let ctx = ui.ctx().clone();
    let shared = lib(&ctx);
    let note = images::scope_note();
    let (state, stamp, nth) = {
        let mut l = lock(&shared);
        l.poll(&ctx);
        let (state, stamp) = l.info(&ctx, path);
        let nth = l.occurrence(note.clone(), &image.target);
        (state, stamp, nth)
    };
    let name = image.name().to_owned();
    let id = egui::Id::new(("media_pdf_preview", &note, &image.target, nth));
    let info = match state {
        DocState::Ready(info) => info,
        DocState::Failed(Fail::Locked) => return Some(locked_card(ui, image, path)),
        DocState::Failed(Fail::Unreadable) => return None,
        DocState::Loading => {
            let width = ui.available_width().clamp(1.0, 560.0);
            let (rect, response) =
                ui.allocate_exact_size(Vec2::new(width, 120.0), egui::Sense::hover());
            if ui.is_rect_visible(rect) {
                ui.painter().rect_filled(rect, 8, nav());
                ui.painter().text(
                    rect.center(),
                    egui::Align2::CENTER_CENTER,
                    "Reading PDF…",
                    egui::FontId::proportional(12.5),
                    muted(),
                );
            }
            response.widget_info(|| {
                egui::WidgetInfo::labeled(egui::WidgetType::Other, true, format!("{name}, loading"))
            });
            ctx.request_repaint_after(Duration::from_millis(60));
            return Some(response);
        }
    };
    let stamp = stamp?;
    let count = info.pages.max(1);
    let first = super::super::render::media::pdf_page(&image.target)
        .map_or(1, |p| p as usize)
        .clamp(1, count);
    let mut page: usize = ctx
        .data(|d| d.get_temp(id.with("page")))
        .unwrap_or(first)
        .clamp(1, count);
    let mut expand = false;
    let available = ui.available_width().clamp(1.0, 4000.0);
    let response = egui::Frame::NONE
        .fill(theme::surface())
        .stroke(egui::Stroke::new(1.0, theme::rule()))
        .corner_radius(8)
        .inner_margin(egui::Margin::symmetric(12, 10))
        .show(ui, |ui| {
            let width = image
                .width
                .map_or(560.0, |w| w as f32)
                .min(available - 24.0)
                .max(120.0);
            ui.set_width(width);
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.set_width((width - 196.0).max(60.0));
                    ui.add(
                        egui::Label::new(RichText::new(&image.alt).size(14.5).color(ink()))
                            .truncate(),
                    );
                    ui.add(
                        egui::Label::new(
                            RichText::new(page_text(page, count))
                                .size(12.5)
                                .color(muted()),
                        )
                        .truncate(),
                    );
                });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let open = ui.add(chrome::Action::new("Open").small());
                    open.widget_info(|| {
                        egui::WidgetInfo::labeled(
                            egui::WidgetType::Button,
                            true,
                            format!("Open {name}"),
                        )
                    });
                    if open.on_hover_text("Opens in your PDF app").clicked() {
                        super::super::open_with::open(ui.ctx(), path);
                    }
                    let grow = ui.add(chrome::Action::new("Expand").small());
                    grow.widget_info(|| {
                        egui::WidgetInfo::labeled(
                            egui::WidgetType::Button,
                            true,
                            format!("Expand {name}"),
                        )
                    });
                    if grow.on_hover_text("Read it in the PDF viewer").clicked() {
                        expand = true;
                    }
                    if arrow(ui, false, page < count, &format!("Next page of {name}")).clicked() {
                        page = step_page(page, 1, count);
                    }
                    if arrow(ui, true, page > 1, &format!("Previous page of {name}")).clicked() {
                        page = step_page(page, -1, count);
                    }
                });
            });
            ui.add_space(8.0);
            // A whole page, at most a screenful tall, centred.
            let size = info.size(page);
            let shown = width
                .min(PREVIEW_HEIGHT * size[0] / size[1].max(1.0))
                .max(40.0);
            let height = (shown * size[1] / size[0].max(1.0)).clamp(20.0, 4000.0);
            // On a grey desk, so a white page stands out from the card.
            let (row, _) =
                ui.allocate_exact_size(Vec2::new(width, height + 20.0), egui::Sense::hover());
            if ui.is_rect_visible(row) {
                ui.painter().rect_filled(row, 6, nav());
            }
            let rect = egui::Rect::from_center_size(row.center(), Vec2::new(shown, height));
            let width = shown;
            let picture = ui.interact(rect, id.with("picture"), egui::Sense::click());
            if ui.is_rect_visible(rect) {
                let ppp = ui.ctx().pixels_per_point();
                let ratio = size[1] / size[0].max(1.0);
                let texture = lock(&shared).page(&ctx, path, stamp, page, width * ppp, ratio);
                draw_page(ui.painter(), rect, texture);
            }
            picture.widget_info(|| {
                egui::WidgetInfo::labeled(
                    egui::WidgetType::Image,
                    true,
                    format!("{name}, page {page} of {count}"),
                )
            });
            if picture.double_clicked() {
                expand = true;
            }
        })
        .response;
    ctx.data_mut(|d| d.insert_temp(id.with("page"), page));
    if expand {
        lock(&shared).viewer = Some(Viewer::new(path, &name, page));
    }
    response.widget_info(|| {
        egui::WidgetInfo::labeled(
            egui::WidgetType::Other,
            true,
            format!("{} — {}", image.alt, page_text(page, count)),
        )
    });
    Some(response)
}

/// A page's picture (white until it is drawn), with a thin frame.
fn draw_page(
    painter: &egui::Painter,
    rect: egui::Rect,
    texture: Option<(egui::TextureId, [u32; 2])>,
) {
    painter.rect_filled(rect, 2, Color32::WHITE);
    if let Some((tex, _)) = texture {
        let uv = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
        painter.image(tex, rect, uv, Color32::WHITE);
    } else {
        painter.text(
            rect.center(),
            egui::Align2::CENTER_CENTER,
            "Drawing page…",
            egui::FontId::proportional(12.0),
            Color32::from_gray(120),
        );
    }
    painter.rect_stroke(
        rect,
        2,
        egui::Stroke::new(1.0, theme::rule()),
        egui::StrokeKind::Outside,
    );
}

/// ‹ or ›, drawn, with an accessible name.
fn arrow(ui: &mut egui::Ui, back: bool, enabled: bool, label: &str) -> egui::Response {
    let response = ui.add_enabled(
        enabled,
        chrome::Action::new(if back { "‹" } else { "›" }).small(),
    );
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, enabled, label));
    response.on_hover_text(label)
}

/// A PDF that needs a password: say so, and offer Open.
fn locked_card(ui: &mut egui::Ui, image: &images::ImageRef, path: &Path) -> egui::Response {
    let name = image.name().to_owned();
    let response = egui::Frame::NONE
        .fill(theme::surface())
        .stroke(egui::Stroke::new(1.0, theme::rule()))
        .corner_radius(8)
        .inner_margin(egui::Margin::symmetric(12, 9))
        .show(ui, |ui| {
            ui.set_width(ui.available_width().clamp(1.0, 560.0));
            ui.horizontal(|ui| {
                let room = (ui.available_width() - 58.0).max(40.0);
                ui.vertical(|ui| {
                    ui.set_width(room);
                    ui.add(
                        egui::Label::new(RichText::new(&image.alt).size(14.5).color(ink()))
                            .truncate(),
                    );
                    ui.add(
                        egui::Label::new(
                            RichText::new("Password protected")
                                .size(12.5)
                                .color(muted()),
                        )
                        .wrap(),
                    );
                });
                let open = ui.add(chrome::Action::new("Open").small());
                open.widget_info(|| {
                    egui::WidgetInfo::labeled(
                        egui::WidgetType::Button,
                        true,
                        format!("Open {name}"),
                    )
                });
                if open.on_hover_text("Opens in your PDF app").clicked() {
                    super::super::open_with::open(ui.ctx(), path);
                }
            });
        })
        .response;
    response.widget_info(|| {
        egui::WidgetInfo::labeled(
            egui::WidgetType::Other,
            true,
            format!("{} — Password protected", image.alt),
        )
    });
    response
}

/// A canvas file card's page: the PDF's first (or named) page fitted in
/// `rect`. False when it cannot be drawn (the card shows its usual face).
pub(in crate::desktop) fn canvas_page(
    ctx: &egui::Context,
    painter: &egui::Painter,
    path: &Path,
    page: usize,
    rect: egui::Rect,
) -> bool {
    let shared = lib(ctx);
    let mut l = lock(&shared);
    l.poll(ctx);
    let (state, stamp) = l.info(ctx, path);
    let (info, stamp) = match (state, stamp) {
        (DocState::Ready(info), Some(stamp)) => (info, stamp),
        (DocState::Loading, _) => {
            painter.text(
                rect.center(),
                egui::Align2::CENTER_CENTER,
                "Reading PDF…",
                egui::FontId::proportional(12.5),
                muted(),
            );
            ctx.request_repaint_after(Duration::from_millis(60));
            return true;
        }
        _ => return false,
    };
    let page = page.clamp(1, info.pages.max(1));
    let size = info.size(page);
    let label = 18.0;
    let room = egui::Rect::from_min_max(rect.min, rect.max - Vec2::new(0.0, label));
    let s = (room.width() / size[0].max(1.0)).min(room.height() / size[1].max(1.0));
    let at = egui::Rect::from_center_size(room.center(), Vec2::new(size[0], size[1]) * s);
    let ppp = ctx.pixels_per_point();
    let texture = l.page(
        ctx,
        path,
        stamp,
        page,
        at.width() * ppp,
        size[1] / size[0].max(1.0),
    );
    drop(l);
    draw_page(painter, at, texture);
    painter.text(
        egui::pos2(rect.left(), rect.bottom()),
        egui::Align2::LEFT_BOTTOM,
        page_text(page, info.pages),
        egui::FontId::proportional(11.5),
        muted(),
    );
    true
}

// ---------------------------------------------------------------- the viewer

/// The PDF viewer over the window.
#[derive(Clone, Debug)]
pub(in crate::desktop) struct Viewer {
    pub path: PathBuf,
    pub name: String,
    /// The page in view (1-based).
    pub page: usize,
    pub zoom: Zoom,
    goto: String,
    /// Scroll to this page on the next frame.
    jump: Option<usize>,
    /// The scale last drawn at.
    pub drawn_scale: f32,
    /// Search: what is looked for, the pages it is on, and which is shown.
    pub query: String,
    pub hits: Option<Vec<(usize, usize)>>,
    pub hit: usize,
    searching: bool,
    note: Option<String>,
}
impl Viewer {
    pub(in crate::desktop) fn new(path: &Path, name: &str, page: usize) -> Self {
        Self {
            path: path.to_path_buf(),
            name: name.to_owned(),
            page,
            zoom: Zoom::FitWidth,
            goto: page.to_string(),
            jump: Some(page),
            drawn_scale: 1.0,
            query: String::new(),
            hits: None,
            hit: 0,
            searching: false,
            note: None,
        }
    }
}

/// Draw the viewer when one is open.
pub(in crate::desktop) fn viewer(ctx: &egui::Context) {
    let shared = lib(ctx);
    let Some(mut v) = lock(&shared).viewer.clone() else {
        return;
    };
    let (state, stamp) = {
        let mut l = lock(&shared);
        l.poll(ctx);
        l.info(ctx, &v.path)
    };
    let (info, stamp) = match (state, stamp) {
        (DocState::Ready(info), Some(s)) => (info, s),
        (DocState::Loading, _) => {
            ctx.request_repaint_after(Duration::from_millis(60));
            return;
        }
        _ => {
            lock(&shared).viewer = None;
            return;
        }
    };
    let count = info.pages.max(1);
    let mut close = ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
    let screen = ctx.screen_rect();
    let panel = screen.shrink2(Vec2::new(
        (screen.width() * 0.04).clamp(8.0, 40.0),
        (screen.height() * 0.04).clamp(8.0, 32.0),
    ));
    egui::Area::new(egui::Id::new("media_pdf_viewer"))
        .order(egui::Order::Foreground)
        .fixed_pos(screen.min)
        .show(ctx, |ui| {
            ui.set_min_size(screen.size());
            // Dim the window behind; a click there closes the viewer.
            let back = ui.interact(
                screen,
                egui::Id::new("media_pdf_backdrop"),
                egui::Sense::click(),
            );
            ui.painter().rect_filled(screen, 0, theme::backdrop());
            if back.clicked()
                && !back
                    .interact_pointer_pos()
                    .is_some_and(|p| panel.contains(p))
            {
                close = true;
            }
            let mut child = ui.new_child(egui::UiBuilder::new().max_rect(panel));
            egui::Frame::window(&ctx.style())
                .corner_radius(12)
                .inner_margin(egui::Margin::same(12))
                .show(&mut child, |ui| {
                    ui.set_min_size(panel.size() - Vec2::splat(24.0));
                    ui.set_max_size(panel.size() - Vec2::splat(24.0));
                    toolbar(ui, &mut v, count, &mut close, ctx);
                    ui.add_space(6.0);
                    search_bar(ui, &shared, &mut v, stamp, ctx);
                    ui.add_space(8.0);
                    let body = ui.available_rect_before_wrap();
                    let side = 132.0f32.min(body.width() * 0.25);
                    let rail = egui::Rect::from_min_size(body.min, Vec2::new(side, body.height()));
                    let main = egui::Rect::from_min_max(
                        egui::pos2(rail.right() + 10.0, body.top()),
                        body.max,
                    );
                    // Pages lie on a grey desk, so white pages stand out.
                    ui.painter().rect_filled(rail, 8, nav());
                    ui.painter().rect_filled(main, 8, nav());
                    let mut left = ui.new_child(egui::UiBuilder::new().max_rect(rail));
                    thumbnails(&mut left, &shared, &mut v, &info, stamp, ctx);
                    let mut right = ui.new_child(egui::UiBuilder::new().max_rect(main));
                    pages(&mut right, &shared, &mut v, &info, stamp, ctx);
                    ui.allocate_rect(body, egui::Sense::hover());
                });
        });
    let mut l = lock(&shared);
    l.viewer = if close { None } else { Some(v) };
}

fn toolbar(ui: &mut egui::Ui, v: &mut Viewer, count: usize, close: &mut bool, ctx: &egui::Context) {
    ui.horizontal(|ui| {
        ui.add(egui::Label::new(RichText::new(&v.name).size(15.5).color(ink())).truncate());
        ui.add_space(10.0);
        if arrow(ui, true, v.page > 1, "Previous page").clicked() {
            v.page = step_page(v.page, -1, count);
            v.jump = Some(v.page);
            v.goto = v.page.to_string();
        }
        ui.label(RichText::new("Page").size(12.5).color(muted()));
        let field = ui.add(
            egui::TextEdit::singleline(&mut v.goto)
                .id(egui::Id::new("media_pdf_goto"))
                .desired_width(42.0),
        );
        field.widget_info(|| {
            let mut info = egui::WidgetInfo::text_edit(true, v.goto.clone(), v.goto.clone());
            info.label = Some("Go to page".into());
            info
        });
        if field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
            if let Some(n) = parse_page(&v.goto, count) {
                v.page = n;
                v.jump = Some(n);
            }
            v.goto = v.page.to_string();
        } else if !field.has_focus() {
            v.goto = v.page.to_string();
        }
        ui.label(
            RichText::new(format!("of {count}"))
                .size(12.5)
                .color(muted()),
        );
        if arrow(ui, false, v.page < count, "Next page").clicked() {
            v.page = step_page(v.page, 1, count);
            v.jump = Some(v.page);
            v.goto = v.page.to_string();
        }
        ui.add_space(10.0);
        let fit_w = ui.add(
            chrome::Action::new("Fit width")
                .toggle(v.zoom == Zoom::FitWidth)
                .small(),
        );
        if fit_w.clicked() {
            v.zoom = Zoom::FitWidth;
            v.jump = Some(v.page);
        }
        let fit_p = ui.add(
            chrome::Action::new("Fit page")
                .toggle(v.zoom == Zoom::FitPage)
                .small(),
        );
        if fit_p.clicked() {
            v.zoom = Zoom::FitPage;
            v.jump = Some(v.page);
        }
        let out = ui.add(chrome::Action::new("−").small());
        out.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, "Zoom out"));
        if out.on_hover_text("Zoom out").clicked() {
            v.zoom = Zoom::Scale(step_zoom(v.drawn_scale, false));
            v.jump = Some(v.page);
        }
        let percent = format!("{:.0}%", v.drawn_scale * 100.0);
        ui.label(RichText::new(&percent).size(12.5).color(ink()))
            .widget_info(|| {
                egui::WidgetInfo::labeled(egui::WidgetType::Label, true, format!("Zoom {percent}"))
            });
        let zin = ui.add(chrome::Action::new("+").small());
        zin.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, "Zoom in"));
        if zin.on_hover_text("Zoom in").clicked() {
            v.zoom = Zoom::Scale(step_zoom(v.drawn_scale, true));
            v.jump = Some(v.page);
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if chrome::icon_button(ui, chrome::Icon::Close, "Close PDF viewer").clicked() {
                *close = true;
            }
            let open = ui.add(chrome::Action::new("Open").small());
            open.widget_info(|| {
                egui::WidgetInfo::labeled(
                    egui::WidgetType::Button,
                    true,
                    format!("Open {}", v.name),
                )
            });
            if open.on_hover_text("Opens in your PDF app").clicked() {
                super::super::open_with::open(ctx, &v.path);
            }
        });
    });
}

/// Find in the PDF: Enter looks (the text is read once, in the
/// background), then Enter or ‹ › step between the pages with matches.
fn search_bar(
    ui: &mut egui::Ui,
    shared: &Shared,
    v: &mut Viewer,
    stamp: Stamp,
    ctx: &egui::Context,
) {
    ui.horizontal(|ui| {
        let field = ui.add(
            egui::TextEdit::singleline(&mut v.query)
                .id(egui::Id::new("media_pdf_find"))
                .hint_text("Find in PDF")
                .desired_width(220.0),
        );
        let label = v.query.clone();
        field.widget_info(|| {
            let mut info = egui::WidgetInfo::text_edit(true, label.clone(), label.clone());
            info.label = Some("Find in PDF".into());
            info
        });
        if field.changed() {
            v.hits = None;
            v.hit = 0;
            v.searching = false;
            v.note = None;
        }
        let mut go = None;
        let entered = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        if entered && !v.query.trim().is_empty() {
            match &v.hits {
                Some(h) if !h.is_empty() => go = Some((v.hit + 1) % h.len()),
                Some(_) => {}
                None => v.searching = true,
            }
            field.request_focus();
        }
        if v.searching {
            match lock(shared).text(ctx, &v.path, stamp) {
                Text::Ready(pages) => {
                    let hits = find(&pages, &v.query, 10_000);
                    if !hits.is_empty() {
                        go = Some(0);
                    }
                    v.hits = Some(hits);
                    v.searching = false;
                }
                Text::Reading => {
                    ctx.request_repaint_after(Duration::from_millis(60));
                }
                Text::Failed(why) => {
                    v.note = Some(format!("Search is not available: {why}"));
                    v.searching = false;
                }
            }
        }
        if v.searching {
            ui.label(RichText::new("Reading text…").size(12.5).color(muted()));
        } else if let Some(note) = &v.note {
            ui.label(RichText::new(note).size(12.5).color(muted()));
        }
        if let Some(hits) = v.hits.clone() {
            ui.label(RichText::new(found_text(&hits)).size(12.5).color(muted()));
            if !hits.is_empty() {
                if arrow(ui, true, true, "Previous match").clicked() {
                    go = Some((v.hit + hits.len() - 1) % hits.len());
                }
                if arrow(ui, false, true, "Next match").clicked() {
                    go = Some((v.hit + 1) % hits.len());
                }
            }
            if let Some(i) = go.filter(|i| *i < hits.len()) {
                v.hit = i;
                v.page = hits[i].0;
                v.jump = Some(v.page);
                v.goto = v.page.to_string();
            }
        }
    });
}

/// The page rail: small pictures of the pages in view there; a click goes
/// to that page.
fn thumbnails(
    ui: &mut egui::Ui,
    shared: &Shared,
    v: &mut Viewer,
    info: &DocInfo,
    stamp: Stamp,
    ctx: &egui::Context,
) {
    let width = (ui.available_width() - 16.0).max(40.0);
    let count = info.pages.max(1);
    let heights: Vec<f32> = (1..=count)
        .map(|p| {
            let s = info.size(p);
            width * s[1] / s[0].max(1.0) + 18.0
        })
        .collect();
    let at = offsets(&heights, 8.0);
    let total = *at.last().unwrap_or(&0.0);
    egui::ScrollArea::vertical()
        .id_salt("media_pdf_thumbnails")
        .auto_shrink([false, false])
        .show_viewport(ui, |ui, viewport| {
            ui.set_min_height(total);
            let origin = ui.max_rect().min;
            let first = page_at(&at, viewport.top() - 200.0);
            let ppp = ctx.pixels_per_point();
            for p in first..=count {
                let top = at[p - 1];
                if top > viewport.bottom() + 200.0 {
                    break;
                }
                let h = heights[p - 1] - 18.0;
                let rect =
                    egui::Rect::from_min_size(origin + Vec2::new(8.0, top), Vec2::new(width, h));
                let s = info.size(p);
                let texture =
                    lock(shared).page(ctx, &v.path, stamp, p, width * ppp, s[1] / s[0].max(1.0));
                draw_page(ui.painter(), rect, texture);
                if p == v.page {
                    ui.painter().rect_stroke(
                        rect.expand(2.0),
                        3,
                        egui::Stroke::new(2.0, theme::accent_fill()),
                        egui::StrokeKind::Outside,
                    );
                }
                ui.painter().text(
                    egui::pos2(rect.center().x, rect.bottom() + 2.0),
                    egui::Align2::CENTER_TOP,
                    p.to_string(),
                    egui::FontId::proportional(11.0),
                    muted(),
                );
                let r = ui.interact(
                    rect,
                    egui::Id::new(("media_pdf_thumb", p)),
                    egui::Sense::click(),
                );
                r.widget_info(|| {
                    egui::WidgetInfo::labeled(
                        egui::WidgetType::Button,
                        true,
                        format!("Go to page {p}"),
                    )
                });
                if r.clicked() {
                    v.page = p;
                    v.jump = Some(p);
                }
            }
        });
}

/// The pages, top to bottom at the zoom; only those in view are drawn.
fn pages(
    ui: &mut egui::Ui,
    shared: &Shared,
    v: &mut Viewer,
    info: &DocInfo,
    stamp: Stamp,
    ctx: &egui::Context,
) {
    let room = [
        (ui.available_width() - 28.0).max(60.0),
        (ui.available_height() - 16.0).max(60.0),
    ];
    let count = info.pages.max(1);
    let widest = info.sizes.iter().fold(1.0f32, |m, s| m.max(s[0]));
    let fit = match v.zoom {
        Zoom::FitWidth => [widest, 1.0],
        _ => info.size(v.page),
    };
    let s = scale(v.zoom, fit, room);
    v.drawn_scale = s;
    let heights: Vec<f32> = (1..=count).map(|p| info.size(p)[1] * s).collect();
    let at = offsets(&heights, 14.0);
    let total = *at.last().unwrap_or(&0.0);
    let jump = v.jump.take();
    let mut area = egui::ScrollArea::both()
        .id_salt("media_pdf_pages")
        .auto_shrink([false, false]);
    if let Some(p) = jump {
        area = area.vertical_scroll_offset(at[p.clamp(1, count) - 1]);
    }
    let ppp = ctx.pixels_per_point();
    area.show_viewport(ui, |ui, viewport| {
        let content_w = (widest * s + 16.0).max(room[0] + 8.0);
        ui.set_min_size(Vec2::new(content_w, total));
        let origin = ui.max_rect().min;
        if jump.is_none() {
            v.page = page_at(&at, viewport.top() + viewport.height() * 0.35);
        }
        let first = page_at(&at, viewport.top());
        for p in first..=count {
            let top = at[p - 1];
            if top > viewport.bottom() {
                break;
            }
            let size = info.size(p).map(|x| x * s);
            let left = ((content_w - size[0]) / 2.0).max(8.0);
            let rect = egui::Rect::from_min_size(
                origin + Vec2::new(left, top),
                Vec2::new(size[0], size[1]),
            );
            let ratio = size[1] / size[0].max(1.0);
            let texture = lock(shared).page(ctx, &v.path, stamp, p, size[0] * ppp, ratio);
            draw_page(ui.painter(), rect, texture);
            let r = ui.interact(
                rect,
                egui::Id::new(("media_pdf_page", p)),
                egui::Sense::hover(),
            );
            r.widget_info(|| {
                egui::WidgetInfo::labeled(
                    egui::WidgetType::Image,
                    true,
                    format!("{}, page {p} of {count}", v.name),
                )
            });
        }
    });
}
