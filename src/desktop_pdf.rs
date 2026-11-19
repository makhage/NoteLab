//! PDF slice: "Export to PDF…". A dialog for the page (size, orientation,
//! margins, scale, title, properties, page numbers), the system's save
//! dialog, then the export runs off the UI thread with a progress notice:
//! the note's Read-view blocks with `![[embeds]]` filled in (three levels
//! deep) and pictures read from the notebook, laid out on pages
//! (`pdf_layout.rs`), written as a PDF (`pdf.rs`) with font subsets from
//! the system's own faces (`pdf_font.rs`), read back and checked, then
//! saved: atomically outside the notebook, or through the notebook's
//! guarded attachment write inside it (never replacing a file).
#[path = "pdf_font.rs"]
pub(super) mod font;
#[path = "pdf_layout.rs"]
pub(super) mod layout;
#[path = "pdf.rs"]
pub(super) mod pdf;

use super::chrome::{self, Action, Role};
use super::images::{self, Found, ImageRef, Probe};
use super::*;
use layout::{Block, Picture, Pixels};
use std::path::Path;
use std::sync::atomic::AtomicUsize;

/// Embeds inside embeds, at most this deep.
const EMBED_DEPTH: usize = 3;
/// Text read from embedded notes, at most.
const EMBED_BYTES: usize = 8 * 1024 * 1024;
/// Picture files read, at most (bytes and count).
const PICTURE_BYTES: u64 = 256 * 1024 * 1024;
const PICTURE_FILES: usize = 1_000;
const PICTURE_FILE_BYTES: u64 = 64 * 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum PageSize {
    Letter,
    A4,
    A3,
    Legal,
    Tabloid,
}
impl PageSize {
    pub(super) const ALL: [PageSize; 5] = [
        PageSize::Letter,
        PageSize::A4,
        PageSize::A3,
        PageSize::Legal,
        PageSize::Tabloid,
    ];
    /// Portrait width and height, in points.
    pub(super) fn points(self) -> (f32, f32) {
        match self {
            PageSize::Letter => (612.0, 792.0),
            PageSize::A4 => (595.28, 841.89),
            PageSize::A3 => (841.89, 1190.55),
            PageSize::Legal => (612.0, 1008.0),
            PageSize::Tabloid => (792.0, 1224.0),
        }
    }
    fn label(self) -> &'static str {
        match self {
            PageSize::Letter => "Letter",
            PageSize::A4 => "A4",
            PageSize::A3 => "A3",
            PageSize::Legal => "Legal",
            PageSize::Tabloid => "Tabloid",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Margins {
    None,
    Small,
    Default,
    Large,
    Custom,
}

/// The export's choices; kept for the session.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Settings {
    pub size: PageSize,
    pub landscape: bool,
    pub margins: Margins,
    /// The custom margin, in millimetres.
    pub custom_mm: f32,
    /// The file name as a title at the top.
    pub title: bool,
    /// The "downscale percent".
    pub scale: u32,
    pub properties: bool,
    pub page_numbers: bool,
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            size: PageSize::Letter,
            landscape: false,
            margins: Margins::Default,
            custom_mm: 15.0,
            title: true,
            scale: 100,
            properties: true,
            page_numbers: true,
        }
    }
}
impl Settings {
    pub(super) fn options(&self) -> layout::Options {
        let (w, h) = self.size.points();
        let margin = match self.margins {
            Margins::None => 0.0,
            Margins::Small => 28.0,
            Margins::Default => 54.0,
            Margins::Large => 72.0,
            Margins::Custom => (self.custom_mm.clamp(0.0, 80.0)) * 72.0 / 25.4,
        };
        layout::Options {
            page: if self.landscape { (h, w) } else { (w, h) },
            margin,
            scale: self.scale.clamp(25, 200) as f32 / 100.0,
            page_numbers: self.page_numbers,
        }
    }
}

/// Palette and menu actions of this slice.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum PdfAct {
    Export,
}

/// Everything the export needs, gathered on the UI thread.
pub(super) struct Request {
    /// The note's file name (without `.md`): its title on the page.
    pub title: String,
    pub note_id: String,
    pub note_path: String,
    pub text: String,
    pub snapshot: Option<Arc<Snapshot>>,
    /// Open notes' current writing, by id.
    pub open_texts: BTreeMap<String, String>,
    pub root: Option<PathBuf>,
    pub index: Arc<images::FileIndex>,
    pub settings: Settings,
    pub serif: bool,
    pub created: u64,
}

/// A finished export.
#[derive(Debug)]
pub(super) struct Built {
    pub bytes: Vec<u8>,
    pub pages: usize,
    pub fonts: Vec<String>,
    pub skipped: Vec<String>,
    pub truncated: bool,
    pub missing_pictures: usize,
}

#[derive(Debug)]
pub(super) struct Done {
    pub path: PathBuf,
    /// The notebook path, when saved inside the notebook.
    pub saved_as: Option<String>,
    pub built: Built,
    pub millis: u128,
}

struct Running {
    title: String,
    started: Instant,
    progress: Arc<AtomicUsize>,
    rx: mpsc::Receiver<Result<Done, String>>,
    shown: u64,
}

#[derive(Clone, Default)]
struct DialogState {
    open: bool,
    note: String,
    title: String,
    settings: Settings,
}

fn dialog_id() -> egui::Id {
    egui::Id::new("pdf_export_dialog")
}
fn settings_id() -> egui::Id {
    egui::Id::new("pdf_export_settings")
}
type Slot = Arc<Mutex<Option<Running>>>;
fn job(ctx: &egui::Context) -> Slot {
    ctx.data_mut(|d| {
        d.get_temp_mut_or_default::<Slot>(egui::Id::new("pdf_export_job"))
            .clone()
    })
}

/// Whether an export is running (tests).
#[cfg(test)]
pub(super) fn running(ctx: &egui::Context) -> bool {
    job(ctx).lock().map(|j| j.is_some()).unwrap_or(false)
}

// ---------------------------------------------------------------- building

/// What a note links to, as the Read view resolves an embed.
fn embedded<'s>(
    snapshot: &'s Snapshot,
    from: &str,
    destination: &str,
) -> Option<(&'s Note, Option<String>)> {
    let target = crate::graph::decode_destination(destination)?;
    let c = snapshot
        .neighbors(from, false)
        .ok()?
        .into_iter()
        .find(|c| {
            c.target_text == target
                && c.provenance == "explicit_wikilink"
                && c.resolution == "resolved"
        })?;
    let note = snapshot.note(c.target_id.as_deref()?).ok()?;
    Some((note, c.fragment.clone().filter(|f| !f.is_empty())))
}

/// What is at `relative` under `root`, without following symbolic links.
fn probe(root: &Path, relative: &str) -> Probe {
    let parts: Vec<&str> = relative.split('/').collect();
    let mut path = root.to_path_buf();
    for (i, part) in parts.iter().enumerate() {
        path.push(part);
        match std::fs::symlink_metadata(&path) {
            Ok(m) if m.file_type().is_symlink() => return Probe::Refused,
            Ok(m) if i + 1 == parts.len() => {
                return if m.is_file() {
                    Probe::File
                } else {
                    Probe::Absent
                };
            }
            Ok(m) if m.is_dir() => {}
            _ => return Probe::Absent,
        }
    }
    Probe::Absent
}

/// A JPEG that a PDF can carry as it is: 8-bit, gray or colour, upright.
/// Returns its size and colour components.
pub(super) fn plain_jpeg(bytes: &[u8]) -> Option<(u32, u32, u8)> {
    if !bytes.starts_with(&[0xFF, 0xD8]) {
        return None;
    }
    let mut at = 2;
    let mut size = None;
    while at + 4 <= bytes.len() {
        if bytes[at] != 0xFF {
            return None;
        }
        let marker = bytes[at + 1];
        if marker == 0xFF {
            at += 1;
            continue;
        }
        let len = u16::from_be_bytes([bytes[at + 2], bytes[at + 3]]) as usize;
        match marker {
            // Baseline, extended and progressive Huffman frames.
            0xC0..=0xC2 => {
                let seg = bytes.get(at + 4..at + 2 + len)?;
                let (precision, h, w, n) = (
                    *seg.first()?,
                    u16::from_be_bytes([*seg.get(1)?, *seg.get(2)?]),
                    u16::from_be_bytes([*seg.get(3)?, *seg.get(4)?]),
                    *seg.get(5)?,
                );
                if precision != 8 || !(n == 1 || n == 3) || w == 0 || h == 0 {
                    return None;
                }
                size = Some((u32::from(w), u32::from(h), n));
                break;
            }
            // Other frame kinds (lossless, arithmetic): decode instead.
            0xC3 | 0xC5..=0xC7 | 0xC9..=0xCB | 0xCD..=0xCF => return None,
            0xD9 | 0xDA => break,
            _ => {}
        }
        at += 2 + len;
    }
    let size = size?;
    // A picture turned by its EXIF orientation is decoded and turned.
    use zune_jpeg::zune_core::bytestream::ZCursor;
    let mut decoder = zune_jpeg::JpegDecoder::new(ZCursor::new(bytes));
    decoder.decode_headers().ok()?;
    let turned = decoder
        .exif()
        .and_then(|e| image::metadata::Orientation::from_exif_chunk(e))
        .is_some_and(|o| o != image::metadata::Orientation::NoTransforms);
    (!turned).then_some(size)
}

/// A picture file's pixels for the PDF.
fn pixels(bytes: Vec<u8>) -> Result<Pixels, String> {
    if let Some((width, height, components)) = plain_jpeg(&bytes) {
        return Ok(Pixels::Jpeg {
            bytes: Arc::new(bytes),
            width,
            height,
            components,
        });
    }
    let decoded = images::decode(&bytes)?;
    Ok(Pixels::Rgba {
        rgba: Arc::new(decoded.rgba),
        width: decoded.size[0],
        height: decoded.size[1],
    })
}

/// Fills in embeds and pictures, within budgets.
struct Filler<'r> {
    req: &'r Request,
    loaded: BTreeMap<String, Result<Pixels, String>>,
    picture_bytes: u64,
    embed_bytes: usize,
    missing: usize,
}

impl Filler<'_> {
    fn picture(&mut self, p: &mut Picture, from: &str) {
        let Some(root) = self.req.root.clone() else {
            p.problem = Some("no notebook is open".into());
            self.missing += 1;
            return;
        };
        let image = ImageRef {
            target: p.target.clone(),
            wiki: p.wiki,
            alt: p.alt.clone(),
            width: p.width,
        };
        let found = images::resolve(&image, Some(from), &self.req.index, &mut |rel| {
            probe(&root, rel)
        });
        let rel = match found {
            Found::File(rel) => rel,
            Found::Missing => {
                p.problem = Some("not found".into());
                self.missing += 1;
                return;
            }
            Found::Refused => {
                p.problem = Some("outside the notebook".into());
                self.missing += 1;
                return;
            }
        };
        if !self.loaded.contains_key(&rel) {
            let result = if self.loaded.len() >= PICTURE_FILES {
                Err("too many pictures".to_string())
            } else {
                self.read(&root.join(&rel))
            };
            self.loaded.insert(rel.clone(), result);
        }
        match &self.loaded[&rel] {
            Ok(px) => {
                p.pixels = Some(px.clone());
                p.key = Some(rel);
            }
            Err(e) => {
                p.problem = Some(e.clone());
                self.missing += 1;
            }
        }
    }

    fn read(&mut self, path: &Path) -> Result<Pixels, String> {
        use std::io::Read;
        let mut bytes = Vec::new();
        std::fs::File::open(path)
            .and_then(|f| f.take(PICTURE_FILE_BYTES + 1).read_to_end(&mut bytes))
            .map_err(|e| e.to_string())?;
        if bytes.len() as u64 > PICTURE_FILE_BYTES {
            return Err("larger than 64 MiB".into());
        }
        self.picture_bytes += bytes.len() as u64;
        if self.picture_bytes > PICTURE_BYTES {
            return Err("the pictures together are too large".into());
        }
        pixels(bytes)
    }

    /// Fill `blocks` of note `from_id` (at notebook path `from_path`).
    fn fill(&mut self, blocks: &mut [Block], from_id: &str, from_path: &str, depth: usize) {
        for block in blocks.iter_mut() {
            match block {
                Block::Picture(p) => self.picture(p, from_path),
                Block::Embed {
                    target,
                    title,
                    blocks,
                } => {
                    if depth >= EMBED_DEPTH || self.embed_bytes > EMBED_BYTES {
                        continue;
                    }
                    let Some(snapshot) = self.req.snapshot.clone() else {
                        continue;
                    };
                    let Some((note, fragment)) = embedded(&snapshot, from_id, target) else {
                        continue;
                    };
                    let text = self
                        .req
                        .open_texts
                        .get(&note.id)
                        .map_or(note.text.as_str(), String::as_str);
                    let section = super::preview::embed_section(text, fragment.as_deref());
                    self.embed_bytes += section.len();
                    let mut inner = super::reader::pdf_blocks(&super::reader::read_blocks(section));
                    // A whole note's title is the embed's own heading.
                    if fragment.is_none() && matches!(inner.first(), Some(Block::Heading(1, _))) {
                        inner.remove(0);
                    }
                    let (id, path) = (note.id.clone(), note.path.clone());
                    self.fill(&mut inner, &id, &path, depth + 1);
                    *title = match &fragment {
                        Some(f) => format!("{} › {f}", note.title),
                        None => note.title.clone(),
                    };
                    *blocks = Some(inner);
                }
                Block::List { items, .. } => {
                    for item in items {
                        self.fill(&mut item.blocks, from_id, from_path, depth);
                    }
                }
                Block::Quote(inner)
                | Block::Callout { blocks: inner, .. }
                | Block::Details { blocks: inner, .. }
                | Block::Footnote { blocks: inner, .. } => {
                    self.fill(inner, from_id, from_path, depth)
                }
                _ => {}
            }
        }
    }
}

/// The note's blocks as they print: title, properties, body.
pub(super) fn blocks(req: &Request) -> (Vec<Block>, usize) {
    let mut blocks = super::reader::pdf_blocks(&super::reader::read_blocks(&req.text));
    if !req.settings.properties {
        blocks.retain(|b| !matches!(b, Block::Properties(_)));
    }
    if req.settings.title {
        let same = blocks.iter().find_map(|b| match b {
            Block::Heading(1, spans) => Some(
                spans
                    .iter()
                    .map(|s| s.text.as_str())
                    .collect::<String>()
                    .trim()
                    == req.title.trim(),
            ),
            Block::Properties(_) => None,
            _ => Some(false),
        });
        if same != Some(true) {
            blocks.insert(
                0,
                Block::Heading(
                    1,
                    vec![layout::Span {
                        text: req.title.clone(),
                        ..Default::default()
                    }],
                ),
            );
        }
    }
    let mut filler = Filler {
        req,
        loaded: BTreeMap::new(),
        picture_bytes: 0,
        embed_bytes: 0,
        missing: 0,
    };
    filler.fill(&mut blocks, &req.note_id, &req.note_path, 0);
    (blocks, filler.missing)
}

/// Lay out, write and check the PDF.
pub(super) fn build(req: &Request, progress: &AtomicUsize) -> Result<Built, String> {
    let (blocks, missing) = blocks(req);
    let mut book = layout::FontBook::new(req.serif);
    let serif = req.serif;
    let mut fonts: Option<egui::epaint::Fonts> = None;
    let mut typeset = move |tex: &str, display: bool, size: f32| {
        let fonts = fonts.get_or_insert_with(|| {
            egui::epaint::Fonts::new(2.0, 4096, super::fonts::definitions_with(serif))
        });
        super::math::pdf_formula(fonts, tex, display, size)
    };
    let rendered = layout::render(
        &blocks,
        &req.title,
        &req.settings.options(),
        &mut book,
        &mut typeset,
        progress,
    )?;
    let pages = rendered.doc.pages.len();
    let bytes = rendered.doc.write(req.created)?;
    // Read back before anything is saved.
    pdf::check(&bytes).map_err(|e| format!("the PDF did not pass its own check ({e})"))?;
    Ok(Built {
        bytes,
        pages,
        fonts: book.report(),
        skipped: book.skipped.clone(),
        truncated: rendered.truncated,
        missing_pictures: missing,
    })
}

/// Save `bytes` at `dest`: inside the notebook through its guarded write
/// (under a free name, never replacing a file), elsewhere atomically.
pub(super) fn save(
    bytes: &[u8],
    dest: &Path,
    vault: Option<&Vault>,
) -> Result<(PathBuf, Option<String>), String> {
    let parent = dest
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .ok_or("choose a folder to save in")?;
    let name = dest
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or("choose a file name")?;
    if let (Some(vault), Ok(real)) = (vault, parent.canonicalize()) {
        if let Ok(rel) = real.strip_prefix(vault.root()) {
            let folder = rel.to_string_lossy().replace('\\', "/");
            let attached = vault
                .add_attachment_bytes_at(name, bytes, &folder)
                .map_err(|e| e.to_string())?;
            return Ok((vault.root().join(&attached.path), Some(attached.path)));
        }
    }
    use std::io::Write;
    let mut staged = tempfile::NamedTempFile::new_in(parent).map_err(|e| e.to_string())?;
    staged.write_all(bytes).map_err(|e| e.to_string())?;
    staged.as_file().sync_all().map_err(|e| e.to_string())?;
    staged.persist(dest).map_err(|e| e.error.to_string())?;
    Ok((dest.to_path_buf(), None))
}

fn size_text(bytes: usize) -> String {
    if bytes >= 1024 * 1024 {
        format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
    } else {
        format!("{} KB", bytes.div_ceil(1024))
    }
}

// ---------------------------------------------------------------- the UI

/// Where to save (tests: the path they set).
#[cfg(not(test))]
fn choose(name: &str) -> Option<PathBuf> {
    rfd::FileDialog::new()
        .set_title("Export to PDF")
        .set_file_name(format!("{name}.pdf"))
        .add_filter("PDF document", &["pdf"])
        .save_file()
}
#[cfg(test)]
thread_local! {
    pub(super) static TEST_PATH: std::cell::RefCell<Option<PathBuf>> = const { std::cell::RefCell::new(None) };
}
#[cfg(test)]
fn choose(_name: &str) -> Option<PathBuf> {
    TEST_PATH.with(|p| p.borrow_mut().take())
}

impl NoteLabApp {
    /// Palette entries of this slice.
    pub(super) fn pdf_entries(&self) -> Vec<palette::Entry> {
        vec![palette::Entry {
            command: palette::Command::Pdf(PdfAct::Export),
            title: "Export to PDF…".into(),
            shortcut: "",
            unavailable: self.current.is_none().then_some("Open a note first"),
        }]
    }

    pub(super) fn run_pdf(&mut self, ctx: &egui::Context, act: PdfAct) {
        match act {
            PdfAct::Export => self.start_pdf(ctx),
        }
    }

    /// Open the export dialog for the current note.
    pub(super) fn start_pdf(&mut self, ctx: &egui::Context) {
        let Some((id, title)) = self
            .current
            .as_ref()
            .and_then(|id| self.buffers.get(id).map(|b| (id.clone(), b.title.clone())))
        else {
            self.notice = Some("Open a note to export it.".into());
            return;
        };
        let settings = ctx
            .data(|d| d.get_temp::<Settings>(settings_id()))
            .unwrap_or_default();
        ctx.data_mut(|d| {
            d.insert_temp(
                dialog_id(),
                DialogState {
                    open: true,
                    note: id,
                    title,
                    settings,
                },
            )
        });
    }

    /// Each frame: the dialog, and the running export's progress.
    pub(super) fn update_pdf(&mut self, ctx: &egui::Context) {
        self.pdf_dialog(ctx);
        let slot = job(ctx);
        let mut guard = slot.lock().unwrap_or_else(|e| e.into_inner());
        let Some(running) = guard.as_mut() else {
            return;
        };
        match running.rx.try_recv() {
            Ok(result) => {
                let title = running.title.clone();
                *guard = None;
                drop(guard);
                self.pdf_finished(ctx, &title, result);
            }
            Err(mpsc::TryRecvError::Empty) => {
                let seconds = running.started.elapsed().as_secs();
                if seconds != running.shown {
                    running.shown = seconds;
                    let done = running.progress.load(std::sync::atomic::Ordering::Relaxed);
                    self.notice = Some(format!(
                        "Exporting “{}” to PDF… {seconds} s ({done} lines laid out)",
                        running.title
                    ));
                }
                ctx.request_repaint_after(Duration::from_millis(120));
            }
            Err(mpsc::TryRecvError::Disconnected) => {
                *guard = None;
                self.notice = Some("The PDF export stopped unexpectedly.".into());
            }
        }
    }

    fn pdf_finished(&mut self, ctx: &egui::Context, title: &str, result: Result<Done, String>) {
        match result {
            Ok(done) => {
                if let Some(rel) = &done.saved_as {
                    let shared = images::library(ctx);
                    images::lock(&shared).add_file(rel, done.built.bytes.len() as u64);
                }
                let mut message = format!(
                    "Exported “{title}” to PDF: {} {}, {}, in {:.1} s. Saved to {}.",
                    done.built.pages,
                    if done.built.pages == 1 {
                        "page"
                    } else {
                        "pages"
                    },
                    size_text(done.built.bytes.len()),
                    done.millis as f64 / 1000.0,
                    done.path.display()
                );
                if done.built.missing_pictures > 0 {
                    message.push_str(&format!(
                        " {} could not be included.",
                        if done.built.missing_pictures == 1 {
                            "One picture".to_owned()
                        } else {
                            format!("{} pictures", done.built.missing_pictures)
                        }
                    ));
                }
                if !done.built.fonts.is_empty() {
                    message.push_str(&format!(" Fonts: {}.", done.built.fonts.join(", ")));
                }
                if !done.built.skipped.is_empty() {
                    message.push_str(&format!(
                        " Not embedded (licence or format): {}.",
                        done.built.skipped.join("; ")
                    ));
                }
                if done.built.truncated {
                    message.push_str(" The note was too long and was cut short.");
                }
                self.notice = Some(message);
            }
            Err(e) => self.notice = Some(format!("Could not export to PDF: {e}")),
        }
    }

    fn pdf_dialog(&mut self, ctx: &egui::Context) {
        let Some(mut state) = ctx.data(|d| d.get_temp::<DialogState>(dialog_id())) else {
            return;
        };
        if !state.open {
            return;
        }
        let (mut export, mut cancel) = (false, false);
        let s = &mut state.settings;
        let response = chrome::modal(ctx, "pdf_export", "Export to PDF", 460.0, |ui| {
            chrome::note(ui, &format!("“{}”, laid out on pages.", state.title));
            ui.add_space(10.0);
            let row = |ui: &mut egui::Ui, label: &str, add: &mut dyn FnMut(&mut egui::Ui)| {
                ui.horizontal(|ui| {
                    ui.allocate_ui_with_layout(
                        Vec2::new(120.0, 24.0),
                        egui::Layout::left_to_right(egui::Align::Center),
                        |ui| chrome::field_label(ui, label),
                    );
                    add(ui);
                });
                ui.add_space(6.0);
            };
            row(ui, "Page size", &mut |ui| {
                egui::ComboBox::from_id_salt("pdf_page_size")
                    .selected_text(s.size.label())
                    .show_ui(ui, |ui| {
                        for size in PageSize::ALL {
                            ui.selectable_value(&mut s.size, size, size.label());
                        }
                    });
            });
            row(ui, "Orientation", &mut |ui| {
                chrome::segmented(
                    ui,
                    &mut s.landscape,
                    &[(false, "Portrait"), (true, "Landscape")],
                );
            });
            row(ui, "Margins", &mut |ui| {
                let label = match s.margins {
                    Margins::None => "None",
                    Margins::Small => "Small",
                    Margins::Default => "Default",
                    Margins::Large => "Large",
                    Margins::Custom => "Custom",
                };
                egui::ComboBox::from_id_salt("pdf_margins")
                    .selected_text(label)
                    .show_ui(ui, |ui| {
                        for (m, name) in [
                            (Margins::None, "None"),
                            (Margins::Small, "Small"),
                            (Margins::Default, "Default"),
                            (Margins::Large, "Large"),
                            (Margins::Custom, "Custom"),
                        ] {
                            ui.selectable_value(&mut s.margins, m, name);
                        }
                    });
                if s.margins == Margins::Custom {
                    ui.add(
                        egui::DragValue::new(&mut s.custom_mm)
                            .range(0.0..=80.0)
                            .speed(0.5)
                            .suffix(" mm"),
                    );
                }
            });
            row(ui, "Downscale", &mut |ui| {
                ui.add(
                    egui::DragValue::new(&mut s.scale)
                        .range(25..=200)
                        .speed(1.0)
                        .suffix(" %"),
                );
            });
            ui.checkbox(&mut s.title, "File name as title");
            ui.checkbox(&mut s.properties, "Include properties");
            ui.checkbox(&mut s.page_numbers, "Page numbers");
            chrome::footer(ui, |ui| {
                if ui.add(Action::new("Export…").role(Role::Primary)).clicked() {
                    export = true;
                }
                if ui.add(Action::new("Cancel")).clicked() {
                    cancel = true;
                }
            });
        });
        if response.should_close() || cancel {
            state.open = false;
        }
        let settings = state.settings.clone();
        ctx.data_mut(|d| d.insert_temp(settings_id(), settings.clone()));
        if export {
            state.open = false;
        }
        let note = state.note.clone();
        ctx.data_mut(|d| d.insert_temp(dialog_id(), state));
        if export {
            self.begin_pdf(ctx, &note, settings);
        }
    }

    /// Ask where to save, then export in the background.
    fn begin_pdf(&mut self, ctx: &egui::Context, note: &str, settings: Settings) {
        let slot = job(ctx);
        if slot.lock().map(|j| j.is_some()).unwrap_or(false) {
            self.notice = Some("A PDF export is already running.".into());
            return;
        }
        let Some(b) = self.buffers.get(note) else {
            self.notice = Some("The note is no longer open.".into());
            return;
        };
        let (title, text, path) = (b.title.clone(), b.text.clone(), b.path.clone());
        let name: String = title
            .chars()
            .map(|c| {
                if matches!(c, '/' | '\\' | ':') {
                    '-'
                } else {
                    c
                }
            })
            .collect();
        let Some(mut dest) = choose(&name) else {
            return;
        };
        if !dest
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("pdf"))
        {
            let mut s = dest.into_os_string();
            s.push(".pdf");
            dest = PathBuf::from(s);
        }
        let (root, index) = {
            let shared = images::library(ctx);
            let lib = images::lock(&shared);
            (lib.root().map(Path::to_path_buf), lib.index())
        };
        // "File name as title" and the document's title: the file's name.
        let stem = Path::new(&path)
            .file_stem()
            .map_or_else(|| title.clone(), |s| s.to_string_lossy().into_owned());
        let request = Request {
            title: stem,
            note_id: note.to_owned(),
            note_path: path,
            text,
            snapshot: self.snapshot.clone(),
            open_texts: self
                .buffers
                .iter()
                .map(|(id, b)| (id.clone(), b.text.clone()))
                .collect(),
            root,
            index,
            settings,
            serif: super::theme::reading_family() != egui::FontFamily::Proportional,
            created: std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_secs()),
        };
        let vault = self.vault.clone();
        let progress = Arc::new(AtomicUsize::new(0));
        let (tx, rx) = mpsc::channel();
        let counter = progress.clone();
        let repaint = ctx.clone();
        std::thread::spawn(move || {
            let started = Instant::now();
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                let built = build(&request, &counter)?;
                let (path, saved_as) = save(&built.bytes, &dest, vault.as_ref())?;
                Ok(Done {
                    path,
                    saved_as,
                    built,
                    millis: started.elapsed().as_millis(),
                })
            }))
            .unwrap_or_else(|_| Err("the export failed unexpectedly".into()));
            let _ = tx.send(result);
            repaint.request_repaint();
        });
        *slot.lock().unwrap_or_else(|e| e.into_inner()) = Some(Running {
            title: title.clone(),
            started: Instant::now(),
            progress,
            rx,
            shown: u64::MAX,
        });
        self.notice = Some(format!("Exporting “{title}” to PDF…"));
    }
}

#[cfg(test)]
#[path = "desktop_pdf_tests.rs"]
pub(super) mod tests;

// mm-charts: the slice's diagram types in the PDF.
#[cfg(test)]
#[path = "desktop_mermaid_charts_pdf_tests.rs"]
mod mermaid_charts_pdf_tests;
