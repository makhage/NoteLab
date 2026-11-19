//! Pictures and attached files in notes.
//!
//! `![alt](path.png)` resolves from the note's folder, then from the
//! notebook's top; `![[file.png|300]]` resolves by file name anywhere in the
//! notebook (the shortest path wins). Only files inside the notebook are
//! read, never through a symbolic link, and remote pictures stay links:
//! nothing is ever fetched. PNG and JPEG decode (large ones off the UI
//! thread), shrink to at most 2048 px on their longest side, and stay cached
//! by path, modification time and size in a least-recently-used store
//! bounded by its RGBA bytes. Other formats show a card that opens the file.
//!
//! Media slice: on macOS, ImageIO also decodes WebP, HEIC, AVIF, TIFF and ICO
//! and every frame of GIF, animated PNG and animated WebP pictures, on the
//! same decoding thread and within the same bounds; animations play where
//! they are shown (`desktop_media.rs`).
use super::*;
use crate::storage::NotebookFile;
use std::{
    cell::RefCell, collections::HashMap, hash::Hash, io::Read, path::Path, time::SystemTime,
};

/// Longest side of a decoded picture, in pixels.
pub(super) const MAX_SIDE: u32 = 2048;
/// Decoded RGBA kept in textures.
const TEXTURE_BUDGET: usize = 256 * 1024 * 1024;
/// Entries kept, including pictures still loading or that failed.
const MAX_ENTRIES: usize = 1024;
/// Larger files are not read for display.
const MAX_SOURCE_BYTES: u64 = 64 * 1024 * 1024;
/// Larger pictures are not decoded at all.
pub(super) const MAX_PIXELS: u64 = 64_000_000;
/// Small pictures decode at once; larger ones on the decoding thread.
const INLINE_BYTES: u64 = 256 * 1024;
const INLINE_PIXELS: u64 = 4_000_000;
/// Files known by name, for `![[name]]` and the attachments list.
const MAX_INDEXED: usize = 20_000;
/// How often a shown picture's file is checked for changes.
const RECHECK: Duration = Duration::from_secs(1);
/// A missing file is looked for again after this long.
const RETRY_MISSING: Duration = Duration::from_secs(30);
/// The notebook's file list is read again at most this often.
const REINDEX_AFTER: Duration = Duration::from_secs(5);
const MAX_RESOLVED: usize = 4096;

const PICTURES: &[&str] = &[
    "png", "jpg", "jpeg", "gif", "svg", "webp", "bmp", "avif", "heic", "heif", "tif", "tiff", "ico",
];
/// Attached files that `![[…]]` shows as a card rather than embedding a note.
const FILES: &[&str] = &[
    "pdf", "mp3", "m4a", "wav", "ogg", "flac", "aac", "mp4", "m4v", "mov", "webm", "mkv", "zip",
    "csv", "txt", "json", "rtf", "epub", "doc", "docx", "xls", "xlsx", "ppt", "pptx", "key",
    "pages", "numbers",
];

/// The lowercase extension of a path, ignoring a `#fragment` or `|size`.
fn extension(path: &str) -> String {
    let path = path.split(['#', '|']).next().unwrap_or("");
    let name = path.rsplit('/').next().unwrap_or(path);
    match name.rfind('.') {
        Some(i) if i > 0 => name[i + 1..].trim().to_lowercase(),
        _ => String::new(),
    }
}
pub(super) fn is_picture(path: &str) -> bool {
    PICTURES.contains(&extension(path).as_str())
}
/// A picture or a known kind of attached file (not a note).
pub(super) fn is_embedded_file(path: &str) -> bool {
    let ext = extension(path);
    PICTURES.contains(&ext.as_str()) || FILES.contains(&ext.as_str())
}
fn decodable(path: &str) -> bool {
    // Render slice: GIF (first frame) and BMP too.
    let ext = extension(path);
    matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "gif" | "bmp")
        // Media slice: what macOS's ImageIO reads.
        || (cfg!(target_os = "macos")
            && matches!(
                ext.as_str(),
                "webp" | "heic" | "heif" | "avif" | "tif" | "tiff" | "ico"
            ))
}
fn file_name(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

// ---------------------------------------------------------------- references

/// One `![…](…)` or `![[…]]` in a note.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct ImageRef {
    /// A path (Markdown, percent-decoded) or a name (`![[…]]`).
    pub target: String,
    pub wiki: bool,
    /// The description: alt text, or the file name when there is none.
    pub alt: String,
    /// Display width in points, from a trailing `|300` or `|300x200`.
    pub width: Option<u32>,
}
impl ImageRef {
    /// From the parser's image tag. The description arrives as text later.
    pub(super) fn new(destination: &str, wiki: bool) -> Self {
        let target = if wiki {
            destination.trim().to_owned()
        } else {
            crate::graph::decode_destination(destination.trim())
                .unwrap_or_else(|| destination.trim().to_owned())
        };
        Self {
            target,
            wiki,
            alt: String::new(),
            width: None,
        }
    }
    /// Once the description is complete: a trailing `|300` sets the width;
    /// `![[file.png]]` (whose text is its own name) and an empty description
    /// fall back to the file name.
    pub(super) fn finish(mut self) -> Self {
        let alt = std::mem::take(&mut self.alt);
        let alt = alt.trim();
        let (text, width) = match alt.rsplit_once('|') {
            Some((text, size)) => match parse_width(size) {
                Some(w) => (text.trim(), Some(w)),
                None => (alt, None),
            },
            None => match parse_width(alt) {
                Some(w) => ("", Some(w)),
                None => (alt, None),
            },
        };
        self.width = width;
        self.alt = if text.is_empty() || (self.wiki && text == self.target) {
            self.name().to_owned()
        } else {
            text.to_owned()
        };
        self
    }
    /// `https://…` and other URLs: never fetched.
    pub(super) fn is_remote(&self) -> bool {
        scheme(&self.target).is_some()
    }
    /// A web address that may be offered as a link.
    pub(super) fn web_address(&self) -> Option<&str> {
        matches!(scheme(&self.target)?.as_str(), "http" | "https").then_some(self.target.as_str())
    }
    pub(super) fn is_picture(&self) -> bool {
        is_picture(&self.target) || (!self.wiki && !is_embedded_file(&self.target))
    }
    /// How the picture reads as text (previews, excerpts, search).
    pub(super) fn label(&self) -> String {
        if self.is_picture() {
            format!("[Image: {}]", self.alt)
        } else {
            format!("[File: {}]", self.alt)
        }
    }
    pub(super) fn name(&self) -> &str {
        let target = self.target.split('#').next().unwrap_or(&self.target);
        file_name(target)
    }
}

/// `300` or `300x200` (width first), within reason.
pub(super) fn parse_width(text: &str) -> Option<u32> {
    let text = text.trim();
    let width = text.split_once(['x', 'X']).map_or(text, |(w, _)| w).trim();
    if width.is_empty() || !width.bytes().all(|b| b.is_ascii_digit()) || width.len() > 5 {
        return None;
    }
    let height_ok = text
        .split_once(['x', 'X'])
        .is_none_or(|(_, h)| !h.trim().is_empty() && h.trim().bytes().all(|b| b.is_ascii_digit()));
    width
        .parse::<u32>()
        .ok()
        .filter(|w| (1..=10_000).contains(w) && height_ok)
}

/// The lowercase URL scheme (`https`, `data`, `file`), when there is one.
fn scheme(target: &str) -> Option<String> {
    let (scheme, _) = target.split_once(':')?;
    let ok = scheme.len() >= 2
        && scheme.starts_with(|c: char| c.is_ascii_alphabetic())
        && scheme
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'));
    ok.then(|| scheme.to_ascii_lowercase())
}

// ---------------------------------------------------------------- the file index

/// The notebook's files that are not notes, findable by name.
#[derive(Default)]
pub(super) struct FileIndex {
    files: Vec<NotebookFile>,
    names: HashMap<String, Vec<usize>>,
    /// More files exist than were listed.
    pub truncated: bool,
}
impl FileIndex {
    pub(super) fn new(mut files: Vec<NotebookFile>, truncated: bool) -> Self {
        files.sort_by(|a, b| a.path.cmp(&b.path));
        files.dedup_by(|a, b| a.path == b.path);
        let mut names: HashMap<String, Vec<usize>> = HashMap::new();
        for (i, f) in files.iter().enumerate() {
            names
                .entry(file_name(&f.path).to_lowercase())
                .or_default()
                .push(i);
        }
        Self {
            files,
            names,
            truncated,
        }
    }
    pub(super) fn files(&self) -> &[NotebookFile] {
        &self.files
    }
    /// The file with this name anywhere in the notebook; the shortest path wins.
    pub(super) fn named(&self, name: &str) -> Option<&str> {
        self.names
            .get(&name.to_lowercase())?
            .iter()
            .map(|&i| self.files[i].path.as_str())
            .min_by(|a, b| shortest(a, b))
    }
    /// The file whose path ends with `partial` (`folder/name.png`).
    pub(super) fn ending(&self, partial: &str) -> Option<&str> {
        let lower = partial.trim_start_matches('/').to_lowercase();
        let suffix = format!("/{lower}");
        self.names
            .get(file_name(&lower))?
            .iter()
            .map(|&i| self.files[i].path.as_str())
            .filter(|p| {
                let p = p.to_lowercase();
                p == lower || p.ends_with(&suffix)
            })
            .min_by(|a, b| shortest(a, b))
    }
    /// How many files share this name.
    pub(super) fn same_name(&self, name: &str) -> usize {
        self.names.get(&name.to_lowercase()).map_or(0, Vec::len)
    }
    /// This index with one more file (or that file's size updated).
    pub(super) fn with(&self, file: NotebookFile) -> Self {
        let mut files = self.files.clone();
        files.retain(|f| f.path != file.path);
        files.push(file);
        Self::new(files, self.truncated)
    }
}
/// Shortest path first: fewest folders, then fewest characters, then by name.
fn shortest(a: &str, b: &str) -> std::cmp::Ordering {
    let depth = |p: &str| p.matches('/').count();
    (depth(a), a.len(), a.to_lowercase()).cmp(&(depth(b), b.len(), b.to_lowercase()))
}

// ---------------------------------------------------------------- resolution

/// Where a reference leads.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Found {
    /// A file in the notebook, by relative path.
    File(String),
    Missing,
    /// Above the notebook's folder, or behind a symbolic link.
    Refused,
}
/// What is at a relative path.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Probe {
    File,
    Absent,
    /// Reached through a symbolic link: not followed.
    Refused,
}

/// Join `base` (a folder) and `target` lexically. `None` when it climbs
/// above the notebook's folder. A leading `/` starts at the notebook's top.
pub(super) fn normalize(base: &str, target: &str) -> Option<String> {
    let mut parts: Vec<&str> = Vec::new();
    let (base, target) = match target.strip_prefix('/') {
        Some(rest) => ("", rest),
        None => (base, target),
    };
    for part in base.split('/').chain(target.split('/')) {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            part => parts.push(part),
        }
    }
    (!parts.is_empty()).then(|| parts.join("/"))
}
fn folder(note: &str) -> &str {
    note.rfind('/').map_or("", |i| &note[..i])
}

/// Find what `image` names, from the note at `note` (a relative path).
pub(super) fn resolve(
    image: &ImageRef,
    note: Option<&str>,
    index: &FileIndex,
    probe: &mut dyn FnMut(&str) -> Probe,
) -> Found {
    let target = image.target.trim();
    let mut found = resolve_one(target, image.wiki, note, index, probe);
    // `photo.png#section` or `photo.png?v=2`: try without the suffix.
    if found == Found::Missing {
        if let Some(plain) = target.split(['#', '?']).next().filter(|p| *p != target) {
            found = resolve_one(plain, image.wiki, note, index, probe);
        }
    }
    found
}
fn resolve_one(
    target: &str,
    wiki: bool,
    note: Option<&str>,
    index: &FileIndex,
    probe: &mut dyn FnMut(&str) -> Probe,
) -> Found {
    if target.is_empty() || scheme(target).is_some() || target.contains('\\') {
        return Found::Missing;
    }
    let mut refused = false;
    let mut check = |path: Option<String>, refused: &mut bool| match path {
        None => {
            *refused = true;
            None
        }
        Some(p) => match probe(&p) {
            Probe::File => Some(p),
            Probe::Refused => {
                *refused = true;
                None
            }
            Probe::Absent => None,
        },
    };
    if wiki {
        // `![[folder/name.png]]` by its path, then by the end of a path;
        // `![[name.png]]` by name anywhere.
        if let Some(p) = check(normalize("", target), &mut refused) {
            return Found::File(p);
        }
        let by_index = if target.contains('/') {
            index.ending(target)
        } else {
            index.named(target)
        };
        if let Some(p) = by_index.map(str::to_owned) {
            if let Some(p) = check(Some(p), &mut refused) {
                return Found::File(p);
            }
        }
    } else {
        let here = note.map(folder).unwrap_or("");
        let mut bases = vec![here];
        if !here.is_empty() {
            bases.push("");
        }
        for base in bases {
            if let Some(p) = check(normalize(base, target), &mut refused) {
                return Found::File(p);
            }
        }
        if !target.contains('/') {
            if let Some(p) = index.named(target).map(str::to_owned) {
                if let Some(p) = check(Some(p), &mut refused) {
                    return Found::File(p);
                }
            }
        }
    }
    if refused {
        Found::Refused
    } else {
        Found::Missing
    }
}

/// What is at `relative` under `root`, without following symbolic links.
fn probe_disk(root: &Path, relative: &str) -> Probe {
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
                }
            }
            Ok(m) if m.is_dir() => {}
            _ => return Probe::Absent,
        }
    }
    Probe::Absent
}

// ---------------------------------------------------------------- the cache

/// A least-recently-used store bounded by a byte budget and an entry count.
/// Entries touched this frame are never evicted, so what is on screen stays.
pub(super) struct Lru<K, V> {
    slots: HashMap<K, Slot<V>>,
    total: usize,
    budget: usize,
    max_entries: usize,
    tick: u64,
}
struct Slot<V> {
    value: V,
    bytes: usize,
    used: u64,
}
impl<K: Eq + Hash + Clone, V> Lru<K, V> {
    pub(super) fn new(budget: usize, max_entries: usize) -> Self {
        Self {
            slots: HashMap::new(),
            total: 0,
            budget,
            max_entries,
            tick: 1,
        }
    }
    pub(super) fn next_frame(&mut self) {
        self.tick += 1;
    }
    pub(super) fn get(&mut self, key: &K) -> Option<&mut V> {
        let tick = self.tick;
        self.slots.get_mut(key).map(|slot| {
            slot.used = tick;
            &mut slot.value
        })
    }
    pub(super) fn peek(&self, key: &K) -> Option<&V> {
        self.slots.get(key).map(|s| &s.value)
    }
    /// Media slice: change a value without marking it used.
    pub(super) fn peek_mut(&mut self, key: &K) -> Option<&mut V> {
        self.slots.get_mut(key).map(|s| &mut s.value)
    }
    /// Media slice: a value now holds `extra` more bytes (an animation's
    /// frames arriving); older entries make room.
    pub(super) fn grow(&mut self, key: &K, extra: usize) {
        if let Some(slot) = self.slots.get_mut(key) {
            slot.bytes += extra;
            self.total += extra;
            self.evict();
        }
    }
    pub(super) fn insert(&mut self, key: K, value: V, bytes: usize) {
        if let Some(old) = self.slots.remove(&key) {
            self.total -= old.bytes;
        }
        self.total += bytes;
        let used = self.tick;
        self.slots.insert(key, Slot { value, bytes, used });
        self.evict();
    }
    pub(super) fn remove(&mut self, key: &K) -> Option<V> {
        let slot = self.slots.remove(key)?;
        self.total -= slot.bytes;
        Some(slot.value)
    }
    pub(super) fn clear(&mut self) {
        self.slots.clear();
        self.total = 0;
    }
    #[cfg(test)]
    pub(super) fn bytes(&self) -> usize {
        self.total
    }
    #[cfg(test)]
    pub(super) fn len(&self) -> usize {
        self.slots.len()
    }
    fn evict(&mut self) {
        while self.total > self.budget || self.slots.len() > self.max_entries {
            let oldest = self
                .slots
                .iter()
                .filter(|(_, s)| s.used < self.tick)
                .min_by_key(|(_, s)| s.used)
                .map(|(k, _)| k.clone());
            match oldest {
                Some(key) => {
                    self.remove(&key);
                }
                None => break,
            }
        }
    }
}

// ---------------------------------------------------------------- decoding

/// A decoded picture: RGBA rows at `size`, from a picture of `original` size.
pub(super) struct Decoded {
    pub rgba: Vec<u8>,
    pub size: [u32; 2],
    pub original: [u32; 2],
    /// Media slice: colour already multiplied by alpha (ImageIO's output).
    pub premultiplied: bool,
    /// Media slice: an animation's timing; its other frames come later.
    pub animation: Option<super::media::anim::Frames>,
}
impl std::fmt::Debug for Decoded {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Decoded {:?} from {:?}", self.size, self.original)
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Format {
    Png,
    Jpeg,
    /// Render slice: GIF's first frame and BMP, decoded by Note Lab.
    Still,
}
fn sniff(bytes: &[u8]) -> Option<Format> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some(Format::Png)
    } else if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some(Format::Jpeg)
    } else if super::render::media::is_gif(bytes) || super::render::media::is_bmp(bytes) {
        Some(Format::Still)
    } else {
        None
    }
}
fn jpeg_decoder(
    bytes: &[u8],
) -> zune_jpeg::JpegDecoder<zune_jpeg::zune_core::bytestream::ZCursor<&[u8]>> {
    use zune_jpeg::zune_core::{
        bytestream::ZCursor, colorspace::ColorSpace, options::DecoderOptions,
    };
    let options = DecoderOptions::default()
        .jpeg_set_out_colorspace(ColorSpace::RGBA)
        .set_max_width(1 << 16)
        .set_max_height(1 << 16);
    zune_jpeg::JpegDecoder::new_with_options(ZCursor::new(bytes), options)
}
/// Pixel size from the file's header, without decoding the picture.
pub(super) fn dimensions(bytes: &[u8]) -> Option<[u32; 2]> {
    match sniff(bytes)? {
        Format::Png => {
            let header = bytes.get(12..24)?;
            (&header[..4] == b"IHDR").then(|| {
                [
                    u32::from_be_bytes(header[4..8].try_into().unwrap()),
                    u32::from_be_bytes(header[8..12].try_into().unwrap()),
                ]
            })
        }
        Format::Jpeg => {
            let mut decoder = jpeg_decoder(bytes);
            decoder.decode_headers().ok()?;
            let (w, h) = decoder.dimensions()?;
            Some([w as u32, h as u32])
        }
        Format::Still => {
            super::render::media::gif_size(bytes).or_else(|| super::render::media::bmp_size(bytes))
        }
    }
}
/// The longest side brought within `max`, keeping the shape.
pub(super) fn fit(size: [u32; 2], max: u32) -> [u32; 2] {
    let longest = size[0].max(size[1]);
    if longest <= max {
        return size;
    }
    let scale = max as f64 / longest as f64;
    [
        ((size[0] as f64 * scale).round() as u32).clamp(1, max),
        ((size[1] as f64 * scale).round() as u32).clamp(1, max),
    ]
}
/// Decode a PNG or JPEG (turned upright by its EXIF orientation) and
/// shrink it to at most `MAX_SIDE` pixels on its longest side.
pub(super) fn decode(bytes: &[u8]) -> Result<Decoded, String> {
    // Media slice: animations and formats decoded by macOS's ImageIO.
    #[cfg(target_os = "macos")]
    if super::media::system_decodes(bytes) {
        return super::media::decode_system(bytes);
    }
    let format = sniff(bytes).ok_or("this file is not a PNG, JPEG, GIF or BMP picture")?;
    let [w, h] = dimensions(bytes).ok_or("its header is unreadable")?;
    if w == 0 || h == 0 {
        return Err("it has no pixels".into());
    }
    if u64::from(w) * u64::from(h) > MAX_PIXELS {
        return Err(format!(
            "it is too large to show ({} megapixels)",
            u64::from(w) * u64::from(h) / 1_000_000
        ));
    }
    let image = match format {
        Format::Png => image::load_from_memory_with_format(bytes, image::ImageFormat::Png)
            .map_err(|e| e.to_string())?,
        Format::Still => {
            let (w, h, rgba) = super::render::media::decode_still(bytes)?;
            let buffer = image::RgbaImage::from_raw(w, h, rgba)
                .ok_or("its pixels did not match its size")?;
            image::DynamicImage::ImageRgba8(buffer)
        }
        Format::Jpeg => {
            let mut decoder = jpeg_decoder(bytes);
            let pixels = decoder.decode().map_err(|e| format!("{e:?}"))?;
            let (w, h) = decoder.dimensions().ok_or("its header is unreadable")?;
            let (w, h) = (w as u32, h as u32);
            let count = w as usize * h as usize;
            let channels = if count == 0 { 0 } else { pixels.len() / count };
            let rgba: Vec<u8> = match channels {
                4 => pixels,
                3 => pixels
                    .chunks_exact(3)
                    .flat_map(|p| [p[0], p[1], p[2], 255])
                    .collect(),
                2 => pixels
                    .chunks_exact(2)
                    .flat_map(|p| [p[0], p[0], p[0], p[1]])
                    .collect(),
                1 => pixels.iter().flat_map(|&g| [g, g, g, 255]).collect(),
                _ => return Err("its colors could not be read".into()),
            };
            let buffer = image::RgbaImage::from_raw(w, h, rgba)
                .ok_or("its pixels did not match its size")?;
            let mut image = image::DynamicImage::ImageRgba8(buffer);
            if let Some(orientation) = decoder
                .exif()
                .and_then(|exif| image::metadata::Orientation::from_exif_chunk(exif))
            {
                image.apply_orientation(orientation);
            }
            image
        }
    };
    let original = [image.width(), image.height()];
    let rgba = image.into_rgba8();
    let size = fit(original, MAX_SIDE);
    let rgba = if size == original {
        rgba
    } else {
        image::imageops::thumbnail(&rgba, size[0], size[1])
    };
    Ok(Decoded {
        size: [rgba.width(), rgba.height()],
        rgba: rgba.into_raw(),
        original,
        premultiplied: false,
        animation: None,
    })
}

/// A picture file's bytes, bounded in size.
pub(super) fn read_bounded(path: &Path) -> Result<Vec<u8>, String> {
    let mut bytes = Vec::new();
    std::fs::File::open(path)
        .and_then(|f| f.take(MAX_SOURCE_BYTES + 1).read_to_end(&mut bytes))
        .map_err(|e| e.to_string())?;
    if bytes.len() as u64 > MAX_SOURCE_BYTES {
        return Err("it is larger than 64 MiB".into());
    }
    Ok(bytes)
}
/// Read and decode a picture file, bounded in size.
fn load(path: &Path) -> Result<Decoded, String> {
    decode(&read_bounded(path)?)
}

// ---------------------------------------------------------------- the library

/// A file's modification time and size: a changed file is decoded again.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Stamp {
    modified: Option<SystemTime>,
    len: u64,
}
impl Stamp {
    fn of(path: &Path) -> Option<Self> {
        let meta = std::fs::symlink_metadata(path).ok()?;
        (meta.is_file() && !meta.file_type().is_symlink()).then(|| Self {
            modified: meta.modified().ok(),
            len: meta.len(),
        })
    }
}
enum State {
    Loading(Option<[u32; 2]>),
    Ready {
        texture: egui::TextureHandle,
        original: [u32; 2],
        /// Media slice: an animation's frames and play state.
        anim: Option<super::media::Anim>,
    },
    Failed(String),
}
struct Picture {
    stamp: Stamp,
    checked: Instant,
    state: State,
}
/// What to draw for a picture this frame.
pub(super) enum Shown {
    Ready {
        texture: egui::TextureId,
        original: [u32; 2],
    },
    Loading(Option<[u32; 2]>),
    Failed(String),
    Missing,
}
enum Done {
    Index {
        session: u64,
        result: Result<(Vec<NotebookFile>, bool), String>,
    },
    Picture {
        session: u64,
        path: PathBuf,
        stamp: Stamp,
        result: Result<Decoded, String>,
    },
    /// Media slice: one more frame of an animation, made ready for upload
    /// on the decoding thread.
    Frame {
        session: u64,
        path: PathBuf,
        stamp: Stamp,
        index: usize,
        image: egui::ColorImage,
    },
}
struct Job {
    session: u64,
    path: PathBuf,
    stamp: Stamp,
    ctx: egui::Context,
    /// Media slice: decode an animation's other frames at this size.
    frames: Option<([u32; 2], Arc<std::sync::atomic::AtomicBool>)>,
}
type ResolveKey = (String, String, bool);

/// The open notebook's pictures: its file index, where references lead,
/// and decoded textures. Shared through egui's memory so every view that
/// draws Markdown can reach it.
pub(super) struct Library {
    vault: Option<Vault>,
    session: u64,
    index: Arc<FileIndex>,
    generation: u64,
    indexed: Option<Instant>,
    indexing: bool,
    reindex: bool,
    resolved: HashMap<ResolveKey, (Found, Instant)>,
    pictures: Lru<PathBuf, Picture>,
    jobs: Option<mpsc::Sender<Job>>,
    live: Arc<std::sync::atomic::AtomicU64>,
    done_tx: mpsc::Sender<Done>,
    done_rx: mpsc::Receiver<Done>,
}
impl Default for Library {
    fn default() -> Self {
        let (done_tx, done_rx) = mpsc::channel();
        Self {
            vault: None,
            session: 0,
            index: Arc::default(),
            generation: 0,
            indexed: None,
            indexing: false,
            reindex: false,
            resolved: HashMap::new(),
            pictures: Lru::new(TEXTURE_BUDGET, MAX_ENTRIES),
            jobs: None,
            live: Arc::default(),
            done_tx,
            done_rx,
        }
    }
}
pub(super) type Shared = Arc<Mutex<Library>>;
pub(super) fn library(ctx: &egui::Context) -> Shared {
    ctx.data_mut(|d| {
        d.get_temp_mut_or_insert_with(egui::Id::new("images_library"), Shared::default)
            .clone()
    })
}
pub(super) fn lock(shared: &Shared) -> std::sync::MutexGuard<'_, Library> {
    // The library holds caches only; after a panic elsewhere it stays usable.
    shared.lock().unwrap_or_else(|e| e.into_inner())
}

impl Library {
    pub(super) fn root(&self) -> Option<&Path> {
        self.vault.as_ref().map(Vault::root)
    }
    pub(super) fn index(&self) -> Arc<FileIndex> {
        self.index.clone()
    }
    pub(super) fn generation(&self) -> u64 {
        self.generation
    }
    /// Follow the open notebook: a different one starts afresh.
    pub(super) fn sync(&mut self, ctx: &egui::Context, vault: Option<&Vault>) {
        if self.root() == vault.map(Vault::root) {
            return;
        }
        self.session += 1;
        self.live
            .store(self.session, std::sync::atomic::Ordering::SeqCst);
        self.vault = vault.cloned();
        self.index = Arc::default();
        self.generation += 1;
        self.indexed = None;
        self.indexing = false;
        self.reindex = false;
        self.resolved.clear();
        self.pictures.clear();
        if self.vault.is_some() {
            self.request_index(ctx, true);
        }
    }
    /// Read the notebook's file list again (off the UI thread); without
    /// `now`, at most every few seconds.
    pub(super) fn request_index(&mut self, ctx: &egui::Context, now: bool) {
        let Some(vault) = self.vault.clone() else {
            return;
        };
        if self.indexing {
            self.reindex |= now;
            return;
        }
        if !now && self.indexed.is_some_and(|t| t.elapsed() < REINDEX_AFTER) {
            return;
        }
        self.indexing = true;
        self.indexed = Some(Instant::now());
        let (tx, session, ctx) = (self.done_tx.clone(), self.session, ctx.clone());
        std::thread::spawn(move || {
            let result = vault.notebook_files(MAX_INDEXED).map_err(|e| e.to_string());
            let _ = tx.send(Done::Index { session, result });
            ctx.request_repaint();
        });
    }
    /// Take finished background work: a new file list, decoded pictures.
    pub(super) fn poll(&mut self, ctx: &egui::Context) {
        while let Ok(done) = self.done_rx.try_recv() {
            match done {
                Done::Index { session, result } if session == self.session => {
                    self.indexing = false;
                    if let Ok((files, truncated)) = result {
                        let next = FileIndex::new(files, truncated);
                        if next.files != self.index.files || next.truncated != self.index.truncated
                        {
                            self.index = Arc::new(next);
                            self.generation += 1;
                            self.resolved.clear();
                        }
                    }
                    if std::mem::take(&mut self.reindex) {
                        self.request_index(ctx, true);
                    }
                }
                Done::Picture {
                    session,
                    path,
                    stamp,
                    result,
                } if session == self.session => {
                    let current = self
                        .pictures
                        .peek(&path)
                        .is_some_and(|p| p.stamp == stamp && matches!(p.state, State::Loading(_)));
                    if current {
                        self.store(ctx, path, stamp, result);
                    }
                }
                // Media slice: the next frame of an animation, uploaded.
                Done::Frame {
                    session,
                    path,
                    stamp,
                    index,
                    image,
                } if session == self.session => {
                    let Some(picture) = self.pictures.peek_mut(&path) else {
                        continue;
                    };
                    let current = picture.stamp == stamp;
                    let State::Ready {
                        anim: Some(anim), ..
                    } = &mut picture.state
                    else {
                        continue;
                    };
                    let [w, h] = anim.size;
                    if !current
                        || index != anim.frames.len()
                        || image.size != [w as usize, h as usize]
                    {
                        continue;
                    }
                    let bytes = image.pixels.len() * 4;
                    anim.frames.push(ctx.load_texture(
                        format!("picture:{}#{index}", path.display()),
                        image,
                        egui::TextureOptions::LINEAR,
                    ));
                    self.pictures.grow(&path, bytes);
                }
                _ => {}
            }
        }
    }
    pub(super) fn next_frame(&mut self) {
        self.pictures.next_frame();
    }
    /// A file just added to the notebook (an attachment), findable at once.
    pub(super) fn add_file(&mut self, path: &str, bytes: u64) {
        self.index = Arc::new(self.index.with(NotebookFile {
            path: path.to_owned(),
            bytes,
        }));
        self.generation += 1;
        self.resolved.clear();
    }

    /// Where `image` leads from `note`, cached until the file list changes.
    pub(super) fn resolve(
        &mut self,
        ctx: &egui::Context,
        image: &ImageRef,
        note: Option<&str>,
    ) -> Found {
        let Some(root) = self.root().map(Path::to_path_buf) else {
            return Found::Missing;
        };
        let base = if image.wiki {
            String::new()
        } else {
            note.map(folder).unwrap_or("").to_owned()
        };
        let key = (base, image.target.clone(), image.wiki);
        if let Some((found, at)) = self.resolved.get(&key) {
            if matches!(found, Found::File(_)) || at.elapsed() < RETRY_MISSING {
                return found.clone();
            }
        }
        let index = self.index.clone();
        // The index names candidates; the disk has the final word.
        let found = resolve(image, note, &index, &mut |p| probe_disk(&root, p));
        if !matches!(found, Found::File(_)) {
            // Perhaps added since the list was read.
            self.request_index(ctx, false);
        }
        if self.resolved.len() >= MAX_RESOLVED {
            self.resolved.clear();
        }
        self.resolved.insert(key, (found.clone(), Instant::now()));
        found
    }

    /// The picture at `path`, loading it when needed. Checks the file for
    /// changes at most once a second.
    pub(super) fn picture(&mut self, ctx: &egui::Context, path: &Path) -> Shown {
        if let Some(p) = self.pictures.get(&path.to_path_buf()) {
            if p.checked.elapsed() < RECHECK {
                return shown(&p.state);
            }
        }
        let Some(stamp) = Stamp::of(path) else {
            self.pictures.remove(&path.to_path_buf());
            // It moved or went: find references again.
            self.resolved.clear();
            self.request_index(ctx, false);
            return Shown::Missing;
        };
        if let Some(p) = self.pictures.get(&path.to_path_buf()) {
            if p.stamp == stamp {
                p.checked = Instant::now();
                return shown(&p.state);
            }
        }
        if stamp.len > MAX_SOURCE_BYTES {
            self.put(
                path,
                stamp,
                State::Failed("it is larger than 64 MiB".into()),
                0,
            );
            return Shown::Failed("it is larger than 64 MiB".into());
        }
        // Small pictures decode now; the rest on the decoding thread.
        let mut head = Vec::new();
        let read =
            std::fs::File::open(path).and_then(|f| f.take(INLINE_BYTES + 1).read_to_end(&mut head));
        if let Err(e) = read {
            self.put(path, stamp, State::Failed(e.to_string()), 0);
            return Shown::Failed(e.to_string());
        }
        let dims = dimensions(&head);
        // Media slice: ImageIO's pictures always decode on the thread.
        let small = head.len() as u64 <= INLINE_BYTES
            && !super::media::system_decodes(&head)
            && dims.is_some_and(|[w, h]| u64::from(w) * u64::from(h) <= INLINE_PIXELS);
        if small {
            self.store(ctx, path.to_path_buf(), stamp, decode(&head));
        } else {
            self.put(path, stamp, State::Loading(dims), 0);
            self.queue(ctx, path, stamp);
        }
        let p = self.pictures.get(&path.to_path_buf());
        p.map_or(Shown::Missing, |p| shown(&p.state))
    }
    /// Media slice: what an animated picture shows now (`None` for a still).
    /// Its other frames are asked for the first time it plays.
    pub(super) fn animate(
        &mut self,
        ctx: &egui::Context,
        path: &Path,
        now: f64,
        auto: bool,
    ) -> Option<super::media::AnimView> {
        let picture = self.pictures.get(&path.to_path_buf())?;
        let stamp = picture.stamp;
        let State::Ready {
            anim: Some(anim), ..
        } = &mut picture.state
        else {
            return None;
        };
        let view = anim.view(now, auto);
        let wanted = (view.playing && !anim.requested).then(|| (anim.size, anim.cancel.clone()));
        if wanted.is_some() {
            anim.requested = true;
        }
        if let Some(frames) = wanted {
            self.queue_job(ctx, path, stamp, Some(frames));
        }
        Some(view)
    }
    /// Media slice: a click on an animation pauses or plays it.
    pub(super) fn toggle_animation(&mut self, path: &Path, now: f64, auto: bool) {
        if let Some(Picture {
            state: State::Ready {
                anim: Some(anim), ..
            },
            ..
        }) = self.pictures.get(&path.to_path_buf())
        {
            anim.toggle(now, auto);
        }
    }
    /// The size a picture will have, when known, without reading anything.
    pub(super) fn known_size(&self, path: &Path) -> Option<[u32; 2]> {
        match &self.pictures.peek(&path.to_path_buf())?.state {
            State::Ready { original, .. } => Some(*original),
            State::Loading(dims) => *dims,
            State::Failed(_) => None,
        }
    }
    fn put(&mut self, path: &Path, stamp: Stamp, state: State, bytes: usize) {
        let picture = Picture {
            stamp,
            checked: Instant::now(),
            state,
        };
        // Every entry costs a little, so failures count toward the bound too.
        self.pictures
            .insert(path.to_path_buf(), picture, bytes.max(1024));
    }
    fn store(
        &mut self,
        ctx: &egui::Context,
        path: PathBuf,
        stamp: Stamp,
        result: Result<Decoded, String>,
    ) {
        match result {
            Ok(d) => {
                let size = [d.size[0] as usize, d.size[1] as usize];
                let image = if d.premultiplied {
                    egui::ColorImage::from_rgba_premultiplied(size, &d.rgba)
                } else {
                    egui::ColorImage::from_rgba_unmultiplied(size, &d.rgba)
                };
                let texture = ctx.load_texture(
                    format!("picture:{}", path.display()),
                    image,
                    egui::TextureOptions::LINEAR,
                );
                // Media slice: an animation keeps its frames with it.
                let anim = d
                    .animation
                    .map(|frames| super::media::Anim::new(texture.clone(), frames));
                let state = State::Ready {
                    texture,
                    original: d.original,
                    anim,
                };
                self.put(&path, stamp, state, d.rgba.len());
            }
            Err(reason) => self.put(&path, stamp, State::Failed(reason), 0),
        }
    }
    fn queue(&mut self, ctx: &egui::Context, path: &Path, stamp: Stamp) {
        self.queue_job(ctx, path, stamp, None);
    }
    fn queue_job(
        &mut self,
        ctx: &egui::Context,
        path: &Path,
        stamp: Stamp,
        frames: Option<([u32; 2], Arc<std::sync::atomic::AtomicBool>)>,
    ) {
        if self.jobs.is_none() {
            let (tx, rx) = mpsc::channel::<Job>();
            let (done, live) = (self.done_tx.clone(), self.live.clone());
            let spawned = std::thread::Builder::new()
                .name("note-lab-pictures".into())
                .spawn(move || {
                    for job in rx {
                        // A notebook closed meanwhile: skip its queue.
                        if live.load(std::sync::atomic::Ordering::SeqCst) != job.session {
                            continue;
                        }
                        // Media slice: an animation's frames, one at a time.
                        if let Some((size, cancel)) = &job.frames {
                            let each = |index: usize, rgba: Vec<u8>| {
                                let image = egui::ColorImage::from_rgba_premultiplied(
                                    [size[0] as usize, size[1] as usize],
                                    &rgba,
                                );
                                let sent = done.send(Done::Frame {
                                    session: job.session,
                                    path: job.path.clone(),
                                    stamp: job.stamp,
                                    index,
                                    image,
                                });
                                job.ctx.request_repaint();
                                sent.is_ok()
                                    && live.load(std::sync::atomic::Ordering::SeqCst) == job.session
                            };
                            let _ = super::media::decode_frames(&job.path, *size, cancel, each);
                            continue;
                        }
                        let result = load(&job.path);
                        let _ = done.send(Done::Picture {
                            session: job.session,
                            path: job.path,
                            stamp: job.stamp,
                            result,
                        });
                        job.ctx.request_repaint();
                    }
                });
            if spawned.is_err() {
                self.put(path, stamp, State::Failed("no decoding thread".into()), 0);
                return;
            }
            self.jobs = Some(tx);
        }
        let job = Job {
            session: self.session,
            path: path.to_path_buf(),
            stamp,
            ctx: ctx.clone(),
            frames,
        };
        if self.jobs.as_ref().is_some_and(|tx| tx.send(job).is_err()) {
            self.jobs = None;
            self.put(path, stamp, State::Failed("no decoding thread".into()), 0);
        }
    }
    /// Cached bytes and entries, for tests and diagnostics.
    #[cfg(test)]
    pub(super) fn cache_use(&self) -> (usize, usize) {
        (self.pictures.bytes(), self.pictures.len())
    }
}
fn shown(state: &State) -> Shown {
    match state {
        State::Loading(dims) => Shown::Loading(*dims),
        State::Ready {
            texture, original, ..
        } => Shown::Ready {
            texture: texture.id(),
            original: *original,
        },
        State::Failed(reason) => Shown::Failed(reason.clone()),
    }
}

// ---------------------------------------------------------------- whose note

thread_local! {
    static NOTE: RefCell<Option<String>> = const { RefCell::new(None) };
}
/// While alive, pictures being drawn belong to one note (a relative path),
/// so `![](img.png)` resolves from that note's folder. Views that draw a
/// note's Markdown (the document, the split, an embed) open one.
pub(super) struct NoteScope(Option<String>);
impl NoteScope {
    pub(super) fn enter(note: &str) -> Self {
        Self(NOTE.with(|n| n.replace(Some(note.to_owned()))))
    }
}
impl Drop for NoteScope {
    fn drop(&mut self) {
        let previous = self.0.take();
        NOTE.with(|n| *n.borrow_mut() = previous);
    }
}
fn current_note() -> Option<String> {
    NOTE.with(|n| n.borrow().clone())
}
/// Media slice: the note whose Markdown is being drawn.
pub(super) fn scope_note() -> Option<String> {
    current_note()
}

// ---------------------------------------------------------------- drawing

/// A `file://` URL for a path, every unsafe byte percent-encoded.
pub(super) fn file_url(path: &Path) -> String {
    let mut out = String::from("file://");
    for b in path.to_string_lossy().bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'/' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char)
            }
            b => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}
/// Open a notebook file in its own app: documents, pictures and media
/// only; anything else is shown in Finder (settings slice, `desktop_open_with.rs`).
pub(super) fn open_file(ctx: &egui::Context, path: &Path) {
    super::open_with::open(ctx, path);
}

/// A link in Read view to a picture or other attached file opens that file.
/// False when the link is not to such a file (or it is not found).
pub(super) fn open_file_link(ui: &egui::Ui, link: &reader::ReadLink) -> bool {
    // Any extension but a note's; the file must still be found to open.
    let ext = extension(&link.destination);
    if link.is_external() || ext.is_empty() || ext == "md" || ext.contains(' ') {
        return false;
    }
    let ctx = ui.ctx().clone();
    let image = ImageRef::new(&link.destination, link.wiki);
    let shared = library(&ctx);
    let mut lib = lock(&shared);
    let note = current_note();
    match (lib.resolve(&ctx, &image, note.as_deref()), lib.root()) {
        (Found::File(rel), Some(root)) => {
            open_file(&ctx, &root.join(rel));
            true
        }
        _ => false,
    }
}

/// Draw a picture (or a card for a file that is not one) in the reading
/// column. The response covers what was drawn; its accessible name is the
/// description.
pub(super) fn show(ui: &mut egui::Ui, image: &ImageRef) -> egui::Response {
    let ctx = ui.ctx().clone();
    let shared = library(&ctx);
    let note = current_note();
    let (found, root) = {
        let mut lib = lock(&shared);
        let found = lib.resolve(&ctx, image, note.as_deref());
        (found, lib.root().map(Path::to_path_buf))
    };
    let (rel, root) = match (found, root) {
        (Found::File(rel), Some(root)) => (rel, root),
        (Found::Refused, _) => return card(ui, image, None, Card::Refused),
        _ => return card(ui, image, None, Card::Missing),
    };
    let path = root.join(&rel);
    if !is_picture(&rel) {
        // Media slice: PDF pages, and sound and video players.
        if let Some(response) = super::media::show_file(ui, image, &path) {
            return response;
        }
        // Render slice: sound, video and PDF get a typed card.
        if let Some(response) = super::render::media::media_card(ui, image, &path) {
            return response;
        }
        return card(ui, image, Some(&path), Card::File);
    }
    // Render slice: SVG drawn by Note Lab's own subset renderer.
    if extension(&rel) == "svg" {
        return match super::render::svg::show(ui, image, &path) {
            Ok(response) => response,
            Err(reason) => card(ui, image, Some(&path), Card::Failed(reason)),
        };
    }
    if !decodable(&rel) {
        return card(ui, image, Some(&path), Card::Unsupported);
    }
    // Decode only what is on screen or about to be.
    let width = ui.available_width().max(16.0);
    let top = ui.next_widget_position().y;
    let clip = ui.clip_rect();
    let margin = clip.height().max(400.0);
    let known = lock(&shared).known_size(&path);
    let estimate = known.map_or(180.0, |s| sized(image, s, width).y);
    let near = top < clip.bottom() + margin && top + estimate > clip.top() - margin;
    if !near {
        let size = known.map_or(Vec2::new(width.min(320.0), 180.0), |s| {
            sized(image, s, width)
        });
        let (_, response) = ui.allocate_exact_size(size, egui::Sense::hover());
        response
            .widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Image, true, &image.alt));
        return response;
    }
    let state = lock(&shared).picture(&ctx, &path);
    match state {
        Shown::Ready { texture, original } => {
            // Media slice: an animation draws its current frame.
            let now = ui.input(|i| i.time);
            let auto = super::media::auto_play(&ctx);
            let anim = lock(&shared).animate(&ctx, &path, now, auto);
            picture(ui, image, texture, original, &path, anim)
        }
        Shown::Loading(dims) => loading(ui, image, dims),
        Shown::Failed(reason) => card(ui, image, Some(&path), Card::Failed(reason)),
        Shown::Missing => card(ui, image, None, Card::Missing),
    }
}

/// Display size: the requested width or the picture's own (one pixel to a
/// point, like a web page), never wider than the column; shape kept.
fn sized(image: &ImageRef, original: [u32; 2], available: f32) -> Vec2 {
    let natural = original[0].max(1) as f32;
    let width = image
        .width
        .map_or(natural, |w| w as f32)
        .min(available)
        .max(1.0);
    Vec2::new(width, width * original[1].max(1) as f32 / natural)
}

fn picture(
    ui: &mut egui::Ui,
    image: &ImageRef,
    texture: egui::TextureId,
    original: [u32; 2],
    path: &Path,
    anim: Option<super::media::AnimView>,
) -> egui::Response {
    let size = sized(image, original, ui.available_width().max(16.0));
    let (rect, response) = ui.allocate_exact_size(size, egui::Sense::click());
    let texture = anim.as_ref().map_or(texture, |a| a.texture);
    let visible = ui.is_rect_visible(rect);
    if visible {
        let uv = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
        ui.painter().image(texture, rect, uv, Color32::WHITE);
    }
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Image, true, &image.alt));
    // Media slice: an animation plays while on screen (the next frame is
    // asked for at its own time, never in a busy loop); a click on it or
    // its badge pauses and plays it.
    if let Some(a) = &anim {
        if a.animated {
            let badge =
                super::media::animation_badge(ui, rect, response.id, image.name(), a.playing);
            if badge || response.clicked() {
                let now = ui.input(|i| i.time);
                let auto = super::media::auto_play(ui.ctx());
                lock(&library(ui.ctx())).toggle_animation(path, now, auto);
                super::media::take_click(ui.ctx(), response.id);
                ui.ctx().request_repaint();
            } else if let (true, Some(next)) = (visible, a.next) {
                ui.ctx()
                    .request_repaint_after(Duration::from_secs_f64(next.clamp(0.01, 60.0)));
            }
        } else if let Some(note) = &a.note {
            ui.label(RichText::new(note).size(12.0).color(muted()));
        }
    }
    let response = if image.alt != image.name() {
        response.on_hover_text(&image.alt)
    } else {
        response
    };
    file_menu(&response, path);
    response
}

fn file_menu(response: &egui::Response, path: &Path) {
    response.context_menu(|ui| {
        if ui.button("Open file").clicked() {
            open_file(ui.ctx(), path);
            ui.close_menu();
        }
        if ui.button("Copy file path").clicked() {
            ui.ctx().copy_text(path.display().to_string());
            ui.close_menu();
        }
    });
}

fn loading(ui: &mut egui::Ui, image: &ImageRef, dims: Option<[u32; 2]>) -> egui::Response {
    let width = ui.available_width().max(16.0);
    let size = dims.map_or(Vec2::new(width.min(320.0), 120.0), |d| {
        sized(image, d, width)
    });
    let (rect, response) = ui.allocate_exact_size(size, egui::Sense::hover());
    if ui.is_rect_visible(rect) {
        ui.painter().rect_filled(rect, 6, nav());
        if rect.height() >= 24.0 && rect.width() >= 120.0 {
            ui.painter().text(
                rect.center(),
                egui::Align2::CENTER_CENTER,
                "Loading picture…",
                egui::FontId::proportional(12.5),
                muted(),
            );
        }
    }
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Image, true, &image.alt));
    ui.ctx().request_repaint_after(Duration::from_millis(60));
    response
}

enum Card {
    /// An attached file that is not a picture.
    File,
    /// A picture in a format Note Lab does not draw.
    Unsupported,
    Failed(String),
    Missing,
    Refused,
}

/// A small picture glyph (frame, sun, hill) or a page glyph, drawn so it
/// never depends on font coverage.
fn glyph(painter: &egui::Painter, rect: egui::Rect, picture: bool, color: Color32) {
    let stroke = egui::Stroke::new(1.4, color);
    if picture {
        let r = rect.shrink2(Vec2::new(3.0, 6.0));
        painter.rect_stroke(r, 3, stroke, egui::StrokeKind::Inside);
        painter.circle_stroke(r.left_top() + Vec2::new(6.0, 5.5), 2.0, stroke);
        painter.line(
            vec![
                r.left_bottom() + Vec2::new(2.0, -2.0),
                r.left_bottom() + Vec2::new(9.0, -9.0),
                r.left_bottom() + Vec2::new(13.0, -5.0),
                r.left_bottom() + Vec2::new(17.0, -10.0),
                r.right_bottom() + Vec2::new(-2.0, -2.0),
            ],
            stroke,
        );
    } else {
        let r = rect.shrink2(Vec2::new(7.0, 4.0));
        let fold = 6.0;
        painter.line(
            vec![
                r.right_top() + Vec2::new(-fold, 0.0),
                r.left_top(),
                r.left_bottom(),
                r.right_bottom(),
                r.right_top() + Vec2::new(0.0, fold),
                r.right_top() + Vec2::new(-fold, 0.0),
                r.right_top() + Vec2::new(-fold, fold),
                r.right_top() + Vec2::new(0.0, fold),
            ],
            stroke,
        );
    }
}

fn card(ui: &mut egui::Ui, image: &ImageRef, path: Option<&Path>, kind: Card) -> egui::Response {
    let name = image.name().to_owned();
    let ext = extension(&name).to_uppercase();
    let (detail, problem) = match &kind {
        Card::File if ext.is_empty() => ("Attached file".to_owned(), false),
        Card::File => (format!("{ext} file"), false),
        Card::Unsupported => (
            format!("{ext} picture · open it to view; Note Lab draws PNG, JPEG, GIF, BMP and SVG"),
            false,
        ),
        Card::Failed(reason) => (format!("Could not show this picture: {reason}"), true),
        Card::Missing => (
            format!("Not found in this notebook: {}", image.target),
            true,
        ),
        Card::Refused => (
            format!(
                "Not shown: {} is outside this notebook or behind a symbolic link",
                image.target
            ),
            true,
        ),
    };
    let accent = if problem { red() } else { muted() };
    let response = egui::Frame::NONE
        .fill(if problem {
            theme::danger_fill()
        } else {
            theme::surface()
        })
        .stroke(egui::Stroke::new(
            1.0,
            if problem {
                theme::danger_border()
            } else {
                theme::rule()
            },
        ))
        .corner_radius(8)
        .inner_margin(egui::Margin::symmetric(12, 9))
        .show(ui, |ui| {
            ui.set_width(ui.available_width().clamp(1.0, 560.0));
            ui.horizontal(|ui| {
                let (icon, _) = ui.allocate_exact_size(Vec2::splat(30.0), egui::Sense::hover());
                glyph(ui.painter(), icon, !matches!(kind, Card::File), accent);
                // Leave just the Open button's width beside the text.
                let room =
                    (ui.available_width() - if path.is_some() { 58.0 } else { 0.0 }).max(40.0);
                ui.vertical(|ui| {
                    ui.set_width(room);
                    ui.add(
                        egui::Label::new(RichText::new(&image.alt).size(14.5).color(ink()))
                            .truncate(),
                    );
                    ui.add(
                        egui::Label::new(RichText::new(&detail).size(12.5).color(accent)).wrap(),
                    );
                });
                if let Some(path) = path {
                    let open = ui.add(chrome::Action::new("Open").small());
                    open.widget_info(|| {
                        egui::WidgetInfo::labeled(
                            egui::WidgetType::Button,
                            true,
                            format!("Open {name}"),
                        )
                    });
                    if open.on_hover_text(format!("Open {name}")).clicked() {
                        open_file(ui.ctx(), path);
                    }
                }
            });
        })
        .response;
    // No menu on the card itself: it would sit above the Open button.
    response.widget_info(|| {
        egui::WidgetInfo::labeled(
            egui::WidgetType::Other,
            true,
            format!("{} — {detail}", image.alt),
        )
    });
    response
}

/// A picture filling a canvas card's inner rectangle, shape kept. False
/// when the file cannot be drawn (the card then shows its name instead).
pub(super) fn canvas_picture(
    ctx: &egui::Context,
    painter: &egui::Painter,
    file: &str,
    rect: egui::Rect,
) -> bool {
    let shared = library(ctx);
    let mut lib = lock(&shared);
    let image = ImageRef::new(file, true);
    let Some(root) = lib.root().map(Path::to_path_buf) else {
        return false;
    };
    let rel = match lib.resolve(ctx, &image, None) {
        Found::File(rel) if decodable(&rel) => rel,
        _ => return false,
    };
    let path = root.join(rel);
    match lib.picture(ctx, &path) {
        Shown::Ready { texture, original } => {
            // Media slice: an animated picture plays on its card while the
            // card is on screen.
            let now = ctx.input(|i| i.time);
            let anim = lib.animate(ctx, &path, now, super::media::auto_play(ctx));
            let texture = anim.as_ref().map_or(texture, |a| a.texture);
            if let Some(next) = anim.and_then(|a| a.next) {
                if painter.clip_rect().intersects(rect) {
                    ctx.request_repaint_after(Duration::from_secs_f64(next.clamp(0.01, 60.0)));
                }
            }
            let scale = (rect.width() / original[0].max(1) as f32)
                .min(rect.height() / original[1].max(1) as f32);
            let size = Vec2::new(original[0] as f32, original[1] as f32) * scale;
            let at = egui::Rect::from_center_size(rect.center(), size);
            let uv = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
            painter.image(texture, at, uv, Color32::WHITE);
            true
        }
        Shown::Loading(_) => {
            painter.text(
                rect.center(),
                egui::Align2::CENTER_CENTER,
                "Loading picture…",
                egui::FontId::proportional(12.5),
                muted(),
            );
            ctx.request_repaint_after(Duration::from_millis(60));
            true
        }
        Shown::Failed(_) | Shown::Missing => false,
    }
}

/// Open a canvas file card's file when it is not a note. True when opened.
pub(super) fn open_notebook_file(ctx: &egui::Context, file: &str) -> bool {
    let shared = library(ctx);
    let mut lib = lock(&shared);
    match (
        lib.resolve(ctx, &ImageRef::new(file, true), None),
        lib.root(),
    ) {
        (Found::File(rel), Some(root)) if !rel.to_lowercase().ends_with(".md") => {
            open_file(ctx, &root.join(rel));
            true
        }
        _ => false,
    }
}

// ---------------------------------------------------------------- export

#[path = "desktop_images_export.rs"]
mod export;
pub(super) use export::ExportImages;
#[cfg(test)]
use export::{base64, EMBED_BYTES};

#[cfg(test)]
#[path = "desktop_images_tests.rs"]
mod tests;
