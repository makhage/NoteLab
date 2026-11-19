//! PDF slice: a small PDF 1.7 writer and a reader that checks what it wrote.
//!
//! The writer makes numbered objects, a page tree, compressed content
//! streams, embedded font subsets (Type 0 fonts with Identity-H encoding and
//! a ToUnicode map, so text can be searched and copied), pictures (JPEG
//! passed through as DCTDecode, everything else as compressed RGB with a
//! soft mask for transparency), link annotations (web addresses and places
//! in the document), an outline of the headings and the document's title,
//! then the cross-reference table and trailer.
//!
//! Compression uses the PNG encoder the app already compiles: the bytes are
//! laid out as rows of an image, deflated, and declared with the PNG
//! predictor, which every PDF reader decodes. No new crate is needed.
//!
//! `check` parses a finished file back: header, cross-reference offsets,
//! every object, stream lengths, every reference and the page tree. Exports
//! are checked before they are saved.
use super::font::{Face, Outlines};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::sync::Arc;

pub(super) const MAX_PAGES: usize = 10_000;
pub(super) const MAX_OBJECTS: usize = 400_000;
/// One stream, decoded, at most.
pub(super) const MAX_STREAM: usize = 128 * 1024 * 1024;
/// A whole file, at most.
pub(super) const MAX_FILE: usize = 768 * 1024 * 1024;
/// Bytes per row when ordinary data is laid out for the PNG predictor.
const ROW: usize = 2048;

/// A number as PDF writes it: at most three decimals, no exponent.
pub(super) fn num(v: f32) -> String {
    if !v.is_finite() {
        return "0".into();
    }
    let v = v.clamp(-1.0e7, 1.0e7);
    let mut s = format!("{:.3}", v);
    while s.contains('.') && (s.ends_with('0') || s.ends_with('.')) {
        s.pop();
    }
    if s == "-0" {
        s = "0".into();
    }
    s
}

/// A PDF text string: literal ASCII, or UTF-16 with a byte order mark.
pub(super) fn text_string(s: &str) -> String {
    if s.chars().all(|c| (' '..='~').contains(&c)) {
        let mut out = String::with_capacity(s.len() + 2);
        out.push('(');
        for c in s.chars() {
            if matches!(c, '(' | ')' | '\\') {
                out.push('\\');
            }
            out.push(c);
        }
        out.push(')');
        out
    } else {
        let mut out = String::from("<FEFF");
        for unit in s.encode_utf16() {
            let _ = write!(out, "{unit:04X}");
        }
        out.push('>');
        out
    }
}

/// A PDF name from arbitrary text.
pub(super) fn name(s: &str) -> String {
    let mut out = String::from("/");
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'+' | b'.') {
            out.push(b as char);
        } else {
            let _ = write!(out, "#{b:02X}");
        }
    }
    out
}

// ---------------------------------------------------------------- compression

/// `data` deflated as rows of `columns` bytes (`colors` per pixel), padded
/// with `pad`, through the PNG encoder. Returns the zlib stream and the
/// decode parameters.
pub(super) fn deflate(
    data: &[u8],
    columns: usize,
    colors: u8,
    pad: u8,
    adaptive: bool,
) -> Option<(Vec<u8>, String)> {
    use image::codecs::png::{CompressionType, FilterType, PngEncoder};
    use image::{ExtendedColorType, ImageEncoder};
    let colors = colors.max(1) as usize;
    let row = columns.max(1) * colors;
    if data.is_empty() || data.len() > MAX_STREAM || row > u32::MAX as usize {
        return None;
    }
    let rows = data.len().div_ceil(row);
    let mut padded;
    let pixels: &[u8] = if data.len() == rows * row {
        data
    } else {
        padded = Vec::with_capacity(rows * row);
        padded.extend_from_slice(data);
        padded.resize(rows * row, pad);
        &padded
    };
    let kind = match colors {
        1 => ExtendedColorType::L8,
        3 => ExtendedColorType::Rgb8,
        _ => return None,
    };
    let mut png = Vec::with_capacity(data.len() / 3 + 64);
    let filter = if adaptive {
        FilterType::Adaptive
    } else {
        FilterType::NoFilter
    };
    PngEncoder::new_with_quality(&mut png, CompressionType::Default, filter)
        .write_image(pixels, (row / colors) as u32, rows as u32, kind)
        .ok()?;
    // The IDAT chunks, joined, are one zlib stream.
    let mut zlib = Vec::with_capacity(png.len());
    let mut at = 8;
    while at + 12 <= png.len() {
        let len = u32::from_be_bytes(png[at..at + 4].try_into().ok()?) as usize;
        let kind = &png[at + 4..at + 8];
        let body = png.get(at + 8..at + 8 + len)?;
        if kind == b"IDAT" {
            zlib.extend_from_slice(body);
        }
        at += 12 + len;
    }
    // `/DL` (the decoded length) lets a reader size its buffer; this
    // file's own checks use it to read streams back.
    let parms = format!(
        "/DL {} /DecodeParms << /Predictor 15 /Colors {colors} /BitsPerComponent 8 /Columns {} >>",
        rows * row,
        row / colors
    );
    Some((zlib, parms))
}

#[cfg_attr(not(test), allow(dead_code))]
fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = 0xffff_ffffu32;
    for &b in bytes {
        crc ^= u32::from(b);
        for _ in 0..8 {
            crc = if crc & 1 == 1 {
                (crc >> 1) ^ 0xedb8_8320
            } else {
                crc >> 1
            };
        }
    }
    !crc
}

/// Undo `deflate`: `len` decoded bytes in rows of `columns` pixels of
/// `colors` bytes, through the PNG decoder (tests and checks).
#[cfg_attr(not(test), allow(dead_code))]
pub(super) fn inflate(zlib: &[u8], columns: usize, colors: u8, len: usize) -> Option<Vec<u8>> {
    let colors = colors.max(1);
    let color_type = match colors {
        1 => 0u8,
        3 => 2,
        _ => return None,
    };
    let row = columns.max(1) * colors as usize;
    if len == 0 || len % row != 0 || len > MAX_STREAM {
        return None;
    }
    let mut png = Vec::with_capacity(zlib.len() + 64);
    png.extend_from_slice(b"\x89PNG\r\n\x1a\n");
    let chunk = |png: &mut Vec<u8>, kind: &[u8], body: &[u8]| {
        png.extend_from_slice(&(body.len() as u32).to_be_bytes());
        let start = png.len();
        png.extend_from_slice(kind);
        png.extend_from_slice(body);
        let crc = crc32(&png[start..]);
        png.extend_from_slice(&crc.to_be_bytes());
    };
    let mut ihdr = Vec::with_capacity(13);
    ihdr.extend_from_slice(&((row / colors as usize) as u32).to_be_bytes());
    ihdr.extend_from_slice(&((len / row) as u32).to_be_bytes());
    ihdr.extend_from_slice(&[8, color_type, 0, 0, 0]);
    chunk(&mut png, b"IHDR", &ihdr);
    chunk(&mut png, b"IDAT", zlib);
    chunk(&mut png, b"IEND", &[]);
    let img = image::load_from_memory_with_format(&png, image::ImageFormat::Png).ok()?;
    Some(if colors == 1 {
        img.into_luma8().into_raw()
    } else {
        img.into_rgb8().into_raw()
    })
}

// ---------------------------------------------------------------- the model

/// A place a link leads.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Target {
    Uri(String),
    /// A page (index) and the height on it (PDF units from the bottom).
    Page {
        page: usize,
        y: f32,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Link {
    /// x0, y0, x1, y1 in PDF units.
    pub rect: [f32; 4],
    pub target: Target,
}

#[derive(Default)]
pub(super) struct Page {
    pub width: f32,
    pub height: f32,
    pub content: Vec<u8>,
    pub links: Vec<Link>,
    pub fonts: BTreeSet<usize>,
    pub images: BTreeSet<usize>,
}

/// A face in use and the text each of its glyphs stands for.
pub(super) struct FontUse {
    pub face: Arc<Face>,
    pub glyphs: BTreeMap<u16, String>,
}

pub(super) enum Picture {
    /// A JPEG file with its size and color components (1 or 3).
    Jpeg {
        bytes: Vec<u8>,
        width: u32,
        height: u32,
        components: u8,
    },
    /// RGB pixels, with an alpha channel when not opaque.
    Rgb {
        width: u32,
        height: u32,
        rgb: Vec<u8>,
        alpha: Option<Vec<u8>>,
    },
}

/// One heading in the outline.
pub(super) struct Mark {
    pub level: u8,
    pub title: String,
    pub page: usize,
    pub y: f32,
}

#[derive(Default)]
pub(super) struct Doc {
    pub title: String,
    pub pages: Vec<Page>,
    pub fonts: Vec<FontUse>,
    pub pictures: Vec<Picture>,
    pub outline: Vec<Mark>,
}

// ---------------------------------------------------------------- writing

struct Writer {
    out: Vec<u8>,
    /// Byte offset of each object (index = number; 0 is never used).
    offsets: Vec<usize>,
}

impl Writer {
    fn new() -> Self {
        let mut out = Vec::with_capacity(1 << 16);
        out.extend_from_slice(b"%PDF-1.7\n%\xE2\xE3\xCF\xD3\n");
        Self {
            out,
            offsets: vec![0],
        }
    }
    fn reserve(&mut self) -> Result<u32, String> {
        if self.offsets.len() >= MAX_OBJECTS {
            return Err("the document needs too many PDF objects".into());
        }
        self.offsets.push(0);
        Ok((self.offsets.len() - 1) as u32)
    }
    fn begin(&mut self, id: u32) -> Result<(), String> {
        if self.out.len() > MAX_FILE {
            return Err("the PDF would be larger than 768 MiB".into());
        }
        self.offsets[id as usize] = self.out.len();
        self.out
            .extend_from_slice(format!("{id} 0 obj\n").as_bytes());
        Ok(())
    }
    fn object(&mut self, id: u32, body: &str) -> Result<(), String> {
        self.begin(id)?;
        self.out.extend_from_slice(body.as_bytes());
        self.out.extend_from_slice(b"\nendobj\n");
        Ok(())
    }
    /// A stream; `dict` holds the entries besides /Length and /Filter.
    /// With `length1`, /Length1 gives the decoded length (font files).
    fn stream(
        &mut self,
        id: u32,
        dict: &str,
        data: &[u8],
        pad: u8,
        length1: bool,
    ) -> Result<(), String> {
        if data.len() > MAX_STREAM {
            return Err("a page or picture is too large for one PDF stream".into());
        }
        let packed = (data.len() > 64)
            .then(|| deflate(data, ROW, 1, pad, false))
            .flatten()
            .filter(|(z, _)| z.len() < data.len());
        let decoded = match &packed {
            Some(_) => data.len().div_ceil(ROW) * ROW,
            None => data.len(),
        };
        let length1 = if length1 {
            format!(" /Length1 {decoded}")
        } else {
            String::new()
        };
        self.begin(id)?;
        let body: &[u8] = match &packed {
            Some((zlib, parms)) => {
                let _ = write!(
                    self.out_string(),
                    "<< {dict}{length1} /Length {} /Filter /FlateDecode {parms} >>\nstream\n",
                    zlib.len()
                );
                zlib
            }
            None => {
                let _ = write!(
                    self.out_string(),
                    "<< {dict}{length1} /Length {} >>\nstream\n",
                    data.len()
                );
                data
            }
        };
        self.out.extend_from_slice(body);
        self.out.extend_from_slice(b"\nendstream\nendobj\n");
        Ok(())
    }
    /// A stream already encoded (`filter` names its filter and parameters).
    fn raw_stream(&mut self, id: u32, dict: &str, data: &[u8]) -> Result<(), String> {
        self.begin(id)?;
        let _ = write!(
            self.out_string(),
            "<< {dict} /Length {} >>\nstream\n",
            data.len()
        );
        self.out.extend_from_slice(data);
        self.out.extend_from_slice(b"\nendstream\nendobj\n");
        Ok(())
    }
    fn out_string(&mut self) -> StringSink<'_> {
        StringSink(&mut self.out)
    }
    fn finish(mut self, root: u32, info: u32, id: &str) -> Vec<u8> {
        let xref = self.out.len();
        let count = self.offsets.len();
        let mut table = String::with_capacity(count * 20 + 64);
        let _ = write!(table, "xref\n0 {count}\n0000000000 65535 f \n");
        for offset in &self.offsets[1..] {
            let _ = write!(table, "{offset:010} 00000 n \n");
        }
        let _ = write!(
            table,
            "trailer\n<< /Size {count} /Root {root} 0 R /Info {info} 0 R /ID [<{id}> <{id}>] >>\nstartxref\n{xref}\n%%EOF\n"
        );
        self.out.extend_from_slice(table.as_bytes());
        self.out
    }
}

struct StringSink<'a>(&'a mut Vec<u8>);
impl std::fmt::Write for StringSink<'_> {
    fn write_str(&mut self, s: &str) -> std::fmt::Result {
        self.0.extend_from_slice(s.as_bytes());
        Ok(())
    }
}

/// Six capital letters naming a font subset, from what it holds.
fn subset_tag(face: &Face, glyphs: &BTreeMap<u16, String>) -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in face
        .base_name()
        .bytes()
        .chain(glyphs.keys().flat_map(|g| g.to_be_bytes()))
    {
        h = (h ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3);
    }
    (0..6)
        .map(|i| (b'A' + ((h >> (i * 5)) % 26) as u8) as char)
        .collect()
}

fn to_unicode(glyphs: &BTreeMap<u16, String>) -> String {
    let mut out = String::from(
        "/CIDInit /ProcSet findresource begin\n12 dict begin\nbegincmap\n/CIDSystemInfo << /Registry (Adobe) /Ordering (UCS) /Supplement 0 >> def\n/CMapName /Adobe-Identity-UCS def\n/CMapType 2 def\n1 begincodespacerange\n<0000> <FFFF>\nendcodespacerange\n",
    );
    let entries: Vec<(&u16, &String)> = glyphs.iter().filter(|(_, s)| !s.is_empty()).collect();
    for chunk in entries.chunks(100) {
        let _ = writeln!(out, "{} beginbfchar", chunk.len());
        for (gid, text) in chunk {
            let _ = write!(out, "<{gid:04X}> <");
            for unit in text.encode_utf16().take(32) {
                let _ = write!(out, "{unit:04X}");
            }
            out.push_str(">\n");
        }
        out.push_str("endbfchar\n");
    }
    out.push_str("endcmap\nCMapName currentdict /CMap defineresource pop\nend\nend\n");
    out
}

fn widths(face: &Face, glyphs: &BTreeMap<u16, String>) -> String {
    let scale = 1000.0 / f32::from(face.upem);
    let mut out = String::from("[");
    let mut run: Vec<(u16, u16)> = Vec::new();
    let flush = |out: &mut String, run: &mut Vec<(u16, u16)>| {
        if let Some((first, _)) = run.first() {
            let _ = write!(out, " {first} [");
            for (_, w) in run.iter() {
                let _ = write!(out, " {w}");
            }
            out.push_str(" ]");
        }
        run.clear();
    };
    for &gid in glyphs.keys() {
        let w = (f32::from(face.advance(gid)) * scale).round() as u16;
        if run.last().is_some_and(|(g, _)| g + 1 != gid) {
            flush(&mut out, &mut run);
        }
        run.push((gid, w));
    }
    flush(&mut out, &mut run);
    out.push_str(" ]");
    out
}

fn date_string(secs: u64) -> String {
    let days = (secs / 86_400) as i64;
    let rem = secs % 86_400;
    // Civil date from days since 1970 (Howard Hinnant's method).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!(
        "D:{year:04}{month:02}{day:02}{:02}{:02}{:02}Z",
        rem / 3600,
        rem / 60 % 60,
        rem % 60
    )
}

impl Doc {
    /// The finished file.
    pub(super) fn write(&self, created: u64) -> Result<Vec<u8>, String> {
        if self.pages.is_empty() {
            return Err("the document has no pages".into());
        }
        if self.pages.len() > MAX_PAGES {
            return Err(format!("the document has more than {MAX_PAGES} pages"));
        }
        let mut w = Writer::new();
        let catalog = w.reserve()?;
        let pages_id = w.reserve()?;
        let info = w.reserve()?;
        let page_ids: Vec<u32> = (0..self.pages.len())
            .map(|_| w.reserve())
            .collect::<Result<_, _>>()?;
        // Fonts: Type 0 over a CID font, with descriptor, file and map.
        let mut font_ids = Vec::with_capacity(self.fonts.len());
        for used in &self.fonts {
            let top = w.reserve()?;
            font_ids.push(top);
            let cid = w.reserve()?;
            let descriptor = w.reserve()?;
            let file = w.reserve()?;
            let map = w.reserve()?;
            let face = &used.face;
            let keep: BTreeSet<u16> = used.glyphs.keys().copied().collect();
            let program = face.subset(&keep)?;
            let base = format!("{}+{}", subset_tag(face, &used.glyphs), face.base_name());
            let scale = 1000.0 / f32::from(face.upem);
            let s = |v: i16| (f32::from(v) * scale).round() as i32;
            let cff = face.outlines == Outlines::Cff;
            w.object(
                top,
                &format!(
                    "<< /Type /Font /Subtype /Type0 /BaseFont {} /Encoding /Identity-H /DescendantFonts [{cid} 0 R] /ToUnicode {map} 0 R >>",
                    name(&base)
                ),
            )?;
            w.object(
                cid,
                &format!(
                    "<< /Type /Font /Subtype /{} /BaseFont {} /CIDSystemInfo << /Registry (Adobe) /Ordering (Identity) /Supplement 0 >> /FontDescriptor {descriptor} 0 R /DW {} /W {}{} >>",
                    if cff { "CIDFontType0" } else { "CIDFontType2" },
                    name(&base),
                    (f32::from(face.advance(0)) * scale).round() as i32,
                    widths(face, &used.glyphs),
                    if cff { "" } else { " /CIDToGIDMap /Identity" }
                ),
            )?;
            let flags =
                4 | u32::from(face.fixed_pitch) | if face.italic_angle != 0.0 { 64 } else { 0 };
            w.object(
                descriptor,
                &format!(
                    "<< /Type /FontDescriptor /FontName {} /Flags {flags} /FontBBox [{} {} {} {}] /ItalicAngle {} /Ascent {} /Descent {} /CapHeight {} /XHeight {} /StemV {} /{} {file} 0 R >>",
                    name(&base),
                    s(face.bbox[0]),
                    s(face.bbox[1]),
                    s(face.bbox[2]),
                    s(face.bbox[3]),
                    num(face.italic_angle),
                    s(face.ascent),
                    s(face.descent),
                    s(face.cap_height),
                    s(face.x_height),
                    if face.weight >= 600 { 140 } else { 80 },
                    if cff { "FontFile3" } else { "FontFile2" }
                ),
            )?;
            if cff {
                w.stream(file, "/Subtype /OpenType", &program, 0, false)?;
            } else {
                w.stream(file, "", &program, 0, true)?;
            }
            w.stream(map, "", to_unicode(&used.glyphs).as_bytes(), b' ', false)?;
        }
        // Pictures.
        let mut picture_ids = Vec::with_capacity(self.pictures.len());
        for picture in &self.pictures {
            let id = w.reserve()?;
            picture_ids.push(id);
            match picture {
                Picture::Jpeg {
                    bytes,
                    width,
                    height,
                    components,
                } => {
                    let space = if *components == 1 {
                        "/DeviceGray"
                    } else {
                        "/DeviceRGB"
                    };
                    w.raw_stream(
                        id,
                        &format!("/Type /XObject /Subtype /Image /Width {width} /Height {height} /ColorSpace {space} /BitsPerComponent 8 /Filter /DCTDecode"),
                        bytes,
                    )?;
                }
                Picture::Rgb {
                    width,
                    height,
                    rgb,
                    alpha,
                } => {
                    let mask = match alpha {
                        Some(a) => {
                            let m = w.reserve()?;
                            let (zlib, parms) = deflate(a, *width as usize, 1, 0, true)
                                .ok_or("a picture's transparency could not be compressed")?;
                            w.raw_stream(
                                m,
                                &format!("/Type /XObject /Subtype /Image /Width {width} /Height {height} /ColorSpace /DeviceGray /BitsPerComponent 8 /Filter /FlateDecode {parms}"),
                                &zlib,
                            )?;
                            format!(" /SMask {m} 0 R")
                        }
                        None => String::new(),
                    };
                    let (zlib, parms) = deflate(rgb, *width as usize, 3, 0, true)
                        .ok_or("a picture could not be compressed")?;
                    w.raw_stream(
                        id,
                        &format!("/Type /XObject /Subtype /Image /Width {width} /Height {height} /ColorSpace /DeviceRGB /BitsPerComponent 8 /Filter /FlateDecode {parms}{mask}"),
                        &zlib,
                    )?;
                }
            }
        }
        // Pages, their contents and links.
        for (i, page) in self.pages.iter().enumerate() {
            let content = w.reserve()?;
            w.stream(content, "", &page.content, b' ', false)?;
            let mut annots = Vec::new();
            for link in &page.links {
                let id = w.reserve()?;
                let [x0, y0, x1, y1] = link.rect;
                let action = match &link.target {
                    Target::Uri(uri) => format!("/A << /S /URI /URI {} >>", text_string(uri)),
                    Target::Page { page, y } => match page_ids.get(*page) {
                        Some(p) => format!("/Dest [{p} 0 R /XYZ null {} null]", num(*y)),
                        None => continue,
                    },
                };
                w.object(
                    id,
                    &format!(
                        "<< /Type /Annot /Subtype /Link /Rect [{} {} {} {}] /Border [0 0 0] {action} >>",
                        num(x0),
                        num(y0),
                        num(x1),
                        num(y1)
                    ),
                )?;
                annots.push(id);
            }
            let mut resources = String::from("<< /ProcSet [/PDF /Text /ImageB /ImageC]");
            if !page.fonts.is_empty() {
                resources.push_str(" /Font <<");
                for f in &page.fonts {
                    let id = font_ids.get(*f).ok_or("a page names a missing font")?;
                    let _ = write!(resources, " /F{f} {id} 0 R");
                }
                resources.push_str(" >>");
            }
            if !page.images.is_empty() {
                resources.push_str(" /XObject <<");
                for p in &page.images {
                    let id = picture_ids
                        .get(*p)
                        .ok_or("a page names a missing picture")?;
                    let _ = write!(resources, " /Im{p} {id} 0 R");
                }
                resources.push_str(" >>");
            }
            // fin-polish: opacity states the content names (`/GA50_50 gs`).
            let states = alpha_states(&page.content);
            if !states.is_empty() {
                resources.push_str(" /ExtGState <<");
                for (f, st) in &states {
                    let _ = write!(
                        resources,
                        " /GA{f}_{st} << /Type /ExtGState /ca {:.2} /CA {:.2} >>",
                        f32::from(*f as u16) / 100.0,
                        f32::from(*st as u16) / 100.0
                    );
                }
                resources.push_str(" >>");
            }
            resources.push_str(" >>");
            let annots = if annots.is_empty() {
                String::new()
            } else {
                let list: Vec<String> = annots.iter().map(|a| format!("{a} 0 R")).collect();
                format!(" /Annots [{}]", list.join(" "))
            };
            w.object(
                page_ids[i],
                &format!(
                    "<< /Type /Page /Parent {pages_id} 0 R /MediaBox [0 0 {} {}] /Resources {resources} /Contents {content} 0 R{annots} >>",
                    num(page.width),
                    num(page.height)
                ),
            )?;
        }
        let kids: Vec<String> = page_ids.iter().map(|p| format!("{p} 0 R")).collect();
        w.object(
            pages_id,
            &format!(
                "<< /Type /Pages /Kids [{}] /Count {} >>",
                kids.join(" "),
                page_ids.len()
            ),
        )?;
        // The outline: each heading under the nearest higher one before it.
        let marks: Vec<&Mark> = self
            .outline
            .iter()
            .filter(|m| m.page < self.pages.len())
            .take(20_000)
            .collect();
        let outlines = if marks.is_empty() {
            None
        } else {
            let root = w.reserve()?;
            let ids: Vec<u32> = (0..marks.len())
                .map(|_| w.reserve())
                .collect::<Result<_, _>>()?;
            let mut parent: Vec<Option<usize>> = vec![None; marks.len()];
            let mut stack: Vec<usize> = Vec::new();
            for (i, m) in marks.iter().enumerate() {
                while stack.last().is_some_and(|&s| marks[s].level >= m.level) {
                    stack.pop();
                }
                parent[i] = stack.last().copied();
                stack.push(i);
            }
            let children = |p: Option<usize>| -> Vec<usize> {
                (0..marks.len()).filter(|&i| parent[i] == p).collect()
            };
            let mut kids_of: BTreeMap<Option<usize>, Vec<usize>> = BTreeMap::new();
            for (i, p) in parent.iter().enumerate() {
                kids_of.entry(*p).or_default().push(i);
            }
            let descendants = {
                let mut count = vec![0usize; marks.len()];
                for i in (0..marks.len()).rev() {
                    if let Some(p) = parent[i] {
                        count[p] += 1 + count[i];
                    }
                }
                count
            };
            for (i, m) in marks.iter().enumerate() {
                let siblings = kids_of.get(&parent[i]).cloned().unwrap_or_default();
                let at = siblings.iter().position(|&s| s == i).unwrap_or(0);
                let mut body = format!(
                    "<< /Title {} /Parent {} 0 R /Dest [{} 0 R /XYZ null {} null]",
                    text_string(&m.title),
                    parent[i].map_or(root, |p| ids[p]),
                    page_ids[m.page],
                    num(m.y)
                );
                if at > 0 {
                    let _ = write!(body, " /Prev {} 0 R", ids[siblings[at - 1]]);
                }
                if let Some(next) = siblings.get(at + 1) {
                    let _ = write!(body, " /Next {} 0 R", ids[*next]);
                }
                if let (Some(first), Some(last)) = (
                    kids_of.get(&Some(i)).and_then(|k| k.first()),
                    kids_of.get(&Some(i)).and_then(|k| k.last()),
                ) {
                    let _ = write!(
                        body,
                        " /First {} 0 R /Last {} 0 R /Count {}",
                        ids[*first], ids[*last], descendants[i]
                    );
                }
                body.push_str(" >>");
                w.object(ids[i], &body)?;
            }
            let top = children(None);
            w.object(
                root,
                &format!(
                    "<< /Type /Outlines /First {} 0 R /Last {} 0 R /Count {} >>",
                    ids[top[0]],
                    ids[*top.last().unwrap_or(&top[0])],
                    marks.len()
                ),
            )?;
            Some(root)
        };
        w.object(
            catalog,
            &format!(
                "<< /Type /Catalog /Pages {pages_id} 0 R{} /ViewerPreferences << /DisplayDocTitle true >> >>",
                outlines.map_or(String::new(), |o| format!(" /Outlines {o} 0 R /PageMode /UseOutlines"))
            ),
        )?;
        w.object(
            info,
            &format!(
                "<< /Title {} /Producer (Note Lab) /Creator (Note Lab) /CreationDate ({}) >>",
                text_string(&self.title),
                date_string(created)
            ),
        )?;
        let id = {
            use sha2::{Digest, Sha256};
            let digest = Sha256::digest(&w.out);
            digest[..16].iter().fold(String::new(), |mut s, b| {
                let _ = write!(s, "{b:02X}");
                s
            })
        };
        Ok(w.finish(catalog, info, &id))
    }
}

// ---------------------------------------------------------------- content

/// Content stream operators, written with PDF's coordinates (origin at the
/// bottom left, y up).
#[derive(Default)]
pub(super) struct Content {
    pub ops: Vec<u8>,
}

pub(super) type Rgb = [u8; 3];

fn color(c: Rgb) -> String {
    format!(
        "{} {} {}",
        num(f32::from(c[0]) / 255.0),
        num(f32::from(c[1]) / 255.0),
        num(f32::from(c[2]) / 255.0)
    )
}

impl Content {
    fn push(&mut self, s: &str) {
        self.ops.extend_from_slice(s.as_bytes());
        self.ops.push(b'\n');
    }
    pub(super) fn save(&mut self) {
        self.push("q");
    }
    pub(super) fn restore(&mut self) {
        self.push("Q");
    }
    pub(super) fn clip(&mut self, x: f32, y: f32, w: f32, h: f32) {
        self.push(&format!(
            "{} {} {} {} re W n",
            num(x),
            num(y),
            num(w),
            num(h)
        ));
    }
    pub(super) fn fill_rect(&mut self, x: f32, y: f32, w: f32, h: f32, c: Rgb) {
        self.push(&format!(
            "{} rg {} {} {} {} re f",
            color(c),
            num(x),
            num(y),
            num(w),
            num(h)
        ));
    }
    /// A rounded rectangle path (not painted).
    fn round_path(&mut self, x: f32, y: f32, w: f32, h: f32, r: f32) {
        let r = r.min(w / 2.0).min(h / 2.0).max(0.0);
        if r < 0.1 {
            self.push(&format!("{} {} {} {} re", num(x), num(y), num(w), num(h)));
            return;
        }
        let k = r * 0.552_284_8;
        let (x1, y1) = (x + w, y + h);
        self.push(&format!(
            "{} {} m {} {} l {} {} {} {} {} {} c {} {} l {} {} {} {} {} {} c {} {} l {} {} {} {} {} {} c {} {} l {} {} {} {} {} {} c h",
            num(x + r), num(y),
            num(x1 - r), num(y),
            num(x1 - r + k), num(y), num(x1), num(y + r - k), num(x1), num(y + r),
            num(x1), num(y1 - r),
            num(x1), num(y1 - r + k), num(x1 - r + k), num(y1), num(x1 - r), num(y1),
            num(x + r), num(y1),
            num(x + r - k), num(y1), num(x), num(y1 - r + k), num(x), num(y1 - r),
            num(x), num(y + r),
            num(x), num(y + r - k), num(x + r - k), num(y), num(x + r), num(y),
        ));
    }
    pub(super) fn round_rect(
        &mut self,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        r: f32,
        fill: Option<Rgb>,
        stroke: Option<(Rgb, f32)>,
    ) {
        if let Some(c) = fill {
            self.push(&format!("{} rg", color(c)));
        }
        if let Some((c, width)) = stroke {
            self.push(&format!("{} RG {} w", color(c), num(width)));
        }
        self.round_path(x, y, w, h, r);
        self.push(match (fill.is_some(), stroke.is_some()) {
            (true, true) => "B",
            (true, false) => "f",
            (false, true) => "S",
            (false, false) => "n",
        });
    }
    pub(super) fn line(&mut self, a: (f32, f32), b: (f32, f32), width: f32, c: Rgb, dash: bool) {
        self.push(&format!(
            "{} RG {} w {} 1 J {} {} m {} {} l S{}",
            color(c),
            num(width),
            if dash { "[3 2] 0 d" } else { "[] 0 d" },
            num(a.0),
            num(a.1),
            num(b.0),
            num(b.1),
            if dash { " [] 0 d" } else { "" }
        ));
    }
    /// A polyline, or a closed polygon when `fill` is given.
    pub(super) fn poly(
        &mut self,
        points: &[(f32, f32)],
        width: f32,
        stroke: Option<Rgb>,
        fill: Option<Rgb>,
        close: bool,
    ) {
        let Some(first) = points.first() else {
            return;
        };
        let mut s = String::new();
        if let Some(c) = stroke {
            let _ = write!(s, "{} RG {} w 1 j 1 J ", color(c), num(width));
        }
        if let Some(c) = fill {
            let _ = write!(s, "{} rg ", color(c));
        }
        let _ = write!(s, "{} {} m", num(first.0), num(first.1));
        for p in &points[1..] {
            let _ = write!(s, " {} {} l", num(p.0), num(p.1));
        }
        s.push_str(match (close, fill.is_some(), stroke.is_some()) {
            (_, true, true) => " b",
            (_, true, false) => " f",
            (true, false, true) => " s",
            (false, false, true) => " S",
            _ => " n",
        });
        self.push(&s);
    }
    pub(super) fn ellipse(
        &mut self,
        cx: f32,
        cy: f32,
        rx: f32,
        ry: f32,
        fill: Option<Rgb>,
        stroke: Option<(Rgb, f32)>,
    ) {
        let (kx, ky) = (rx * 0.552_284_8, ry * 0.552_284_8);
        if let Some(c) = fill {
            self.push(&format!("{} rg", color(c)));
        }
        if let Some((c, w)) = stroke {
            self.push(&format!("{} RG {} w", color(c), num(w)));
        }
        self.push(&format!(
            "{} {} m {} {} {} {} {} {} c {} {} {} {} {} {} c {} {} {} {} {} {} c {} {} {} {} {} {} c h {}",
            num(cx + rx), num(cy),
            num(cx + rx), num(cy + ky), num(cx + kx), num(cy + ry), num(cx), num(cy + ry),
            num(cx - kx), num(cy + ry), num(cx - rx), num(cy + ky), num(cx - rx), num(cy),
            num(cx - rx), num(cy - ky), num(cx - kx), num(cy - ry), num(cx), num(cy - ry),
            num(cx + kx), num(cy - ry), num(cx + rx), num(cy - ky), num(cx + rx), num(cy),
            match (fill.is_some(), stroke.is_some()) {
                (true, true) => "B",
                (true, false) => "f",
                (false, true) => "S",
                _ => "n",
            }
        ));
    }
    /// Glyphs of font resource `font` at `size`, starting at (`x`, `y`) on
    /// the baseline. `bold` strokes the outlines too; `slant` leans them.
    #[allow(clippy::too_many_arguments, dead_code)]
    pub(super) fn glyphs(
        &mut self,
        font: usize,
        size: f32,
        x: f32,
        y: f32,
        gids: &[u16],
        c: Rgb,
        bold: bool,
        slant: bool,
    ) {
        self.glyphs_turned(font, size, x, y, gids, c, bold, slant, 0.0);
    }
    /// fin-polish: a graphics state with this fill and stroke opacity
    /// (`/GAff_ss gs`; the page's resources name an ExtGState for it).
    pub(super) fn alpha(&mut self, fill: f32, stroke: f32) {
        let q = |a: f32| (a.clamp(0.0, 1.0) * 100.0).round() as u32;
        self.push(&format!("/GA{}_{} gs", q(fill), q(stroke)));
    }
    /// fin-polish: `glyphs`, turned by `angle` (radians, counter-clockwise)
    /// about their start, through the text matrix.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn glyphs_turned(
        &mut self,
        font: usize,
        size: f32,
        x: f32,
        y: f32,
        gids: &[u16],
        c: Rgb,
        bold: bool,
        slant: bool,
        angle: f32,
    ) {
        if gids.is_empty() {
            return;
        }
        if angle != 0.0 && angle.is_finite() {
            let (sin, cos) = angle.sin_cos();
            let k = if slant { 0.2 } else { 0.0 };
            let mut s = String::with_capacity(gids.len() * 4 + 120);
            let _ = write!(s, "BT /F{font} {} Tf {} rg ", num(size), color(c));
            if bold {
                let _ = write!(s, "2 Tr {} w {} RG ", num(size * 0.035), color(c));
            }
            // The slant first, then the turn: [cos sin  k·cos−sin  k·sin+cos].
            let _ = write!(
                s,
                "{} {} {} {} {} {} Tm <",
                num(cos),
                num(sin),
                num(k * cos - sin),
                num(k * sin + cos),
                num(x),
                num(y)
            );
            for g in gids {
                let _ = write!(s, "{g:04X}");
            }
            s.push_str("> Tj");
            if bold {
                s.push_str(" 0 Tr");
            }
            s.push_str(" ET");
            self.push(&s);
            return;
        }
        let mut s = String::with_capacity(gids.len() * 4 + 80);
        let _ = write!(s, "BT /F{font} {} Tf {} rg ", num(size), color(c));
        if bold {
            let _ = write!(s, "2 Tr {} w {} RG ", num(size * 0.035), color(c));
        }
        let _ = write!(
            s,
            "1 0 {} 1 {} {} Tm <",
            if slant { "0.2" } else { "0" },
            num(x),
            num(y)
        );
        for g in gids {
            let _ = write!(s, "{g:04X}");
        }
        s.push_str("> Tj");
        if bold {
            s.push_str(" 0 Tr");
        }
        s.push_str(" ET");
        self.push(&s);
    }
    pub(super) fn image(&mut self, picture: usize, x: f32, y: f32, w: f32, h: f32) {
        self.push(&format!(
            "q {} 0 0 {} {} {} cm /Im{picture} Do Q",
            num(w),
            num(h),
            num(x),
            num(y)
        ));
    }
}

// ---------------------------------------------------------------- reading back

/// A parsed PDF value.
#[derive(Clone, Debug, PartialEq)]
pub(in crate::desktop) enum Obj {
    Null,
    Bool(bool),
    Num(f64),
    Str(Vec<u8>),
    Name(String),
    Array(Vec<Obj>),
    Dict(Vec<(String, Obj)>),
    Ref(u32),
}

impl Obj {
    pub(in crate::desktop) fn get(&self, key: &str) -> Option<&Obj> {
        match self {
            Obj::Dict(entries) => entries.iter().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }
    pub(in crate::desktop) fn as_ref(&self) -> Option<u32> {
        match self {
            Obj::Ref(r) => Some(*r),
            _ => None,
        }
    }
    pub(in crate::desktop) fn as_name(&self) -> Option<&str> {
        match self {
            Obj::Name(n) => Some(n),
            _ => None,
        }
    }
    pub(in crate::desktop) fn as_num(&self) -> Option<f64> {
        match self {
            Obj::Num(n) => Some(*n),
            _ => None,
        }
    }
    fn refs(&self, out: &mut Vec<u32>) {
        match self {
            Obj::Ref(r) => out.push(*r),
            Obj::Array(items) => items.iter().for_each(|i| i.refs(out)),
            Obj::Dict(entries) => entries.iter().for_each(|(_, v)| v.refs(out)),
            _ => {}
        }
    }
}

/// A file read back: each object, with its stream's raw bytes.
#[cfg_attr(not(test), allow(dead_code))]
pub(in crate::desktop) struct Parsed {
    pub objects: BTreeMap<u32, (Obj, Option<Vec<u8>>)>,
    pub root: u32,
    pub info: Option<u32>,
    /// Page objects in order.
    pub pages: Vec<u32>,
}

struct Lexer<'a> {
    b: &'a [u8],
    at: usize,
    depth: usize,
}

fn delimiter(c: u8) -> bool {
    matches!(
        c,
        b'(' | b')' | b'<' | b'>' | b'[' | b']' | b'{' | b'}' | b'/' | b'%'
    )
}

impl<'a> Lexer<'a> {
    fn skip(&mut self) {
        while let Some(&c) = self.b.get(self.at) {
            if c.is_ascii_whitespace() || c == 0 {
                self.at += 1;
            } else if c == b'%' {
                while self
                    .b
                    .get(self.at)
                    .is_some_and(|c| *c != b'\n' && *c != b'\r')
                {
                    self.at += 1;
                }
            } else {
                break;
            }
        }
    }
    fn word(&mut self) -> &'a [u8] {
        let start = self.at;
        while self
            .b
            .get(self.at)
            .is_some_and(|c| !c.is_ascii_whitespace() && !delimiter(*c))
        {
            self.at += 1;
        }
        &self.b[start..self.at]
    }
    fn value(&mut self) -> Result<Obj, String> {
        self.depth += 1;
        if self.depth > 64 {
            return Err("nesting too deep".into());
        }
        let v = self.value_inner();
        self.depth -= 1;
        v
    }
    fn value_inner(&mut self) -> Result<Obj, String> {
        self.skip();
        let c = *self.b.get(self.at).ok_or("unexpected end of file")?;
        match c {
            b'/' => {
                self.at += 1;
                let raw = self.word();
                let mut out = String::new();
                let mut i = 0;
                while i < raw.len() {
                    if raw[i] == b'#' && i + 2 < raw.len() + 1 {
                        let hex = std::str::from_utf8(raw.get(i + 1..i + 3).unwrap_or(b"00"))
                            .unwrap_or("00");
                        out.push(u8::from_str_radix(hex, 16).unwrap_or(b'?') as char);
                        i += 3;
                    } else {
                        out.push(raw[i] as char);
                        i += 1;
                    }
                }
                Ok(Obj::Name(out))
            }
            b'<' if self.b.get(self.at + 1) == Some(&b'<') => {
                self.at += 2;
                let mut entries = Vec::new();
                loop {
                    self.skip();
                    if self.b.get(self.at..self.at + 2) == Some(b">>") {
                        self.at += 2;
                        return Ok(Obj::Dict(entries));
                    }
                    let key = match self.value()? {
                        Obj::Name(n) => n,
                        other => return Err(format!("a dictionary key is {other:?}")),
                    };
                    let value = self.value()?;
                    entries.push((key, value));
                    if entries.len() > 100_000 {
                        return Err("dictionary too large".into());
                    }
                }
            }
            b'<' => {
                self.at += 1;
                let mut digits = Vec::new();
                loop {
                    let c = *self.b.get(self.at).ok_or("unterminated hex string")?;
                    self.at += 1;
                    if c == b'>' {
                        break;
                    }
                    if c.is_ascii_hexdigit() {
                        digits.push(c);
                    } else if !c.is_ascii_whitespace() {
                        return Err("bad hex string".into());
                    }
                }
                if digits.len() % 2 == 1 {
                    digits.push(b'0');
                }
                let bytes = digits
                    .chunks(2)
                    .map(|p| {
                        u8::from_str_radix(std::str::from_utf8(p).unwrap_or("00"), 16).unwrap_or(0)
                    })
                    .collect();
                Ok(Obj::Str(bytes))
            }
            b'(' => {
                self.at += 1;
                let mut depth = 1;
                let mut out = Vec::new();
                loop {
                    let c = *self.b.get(self.at).ok_or("unterminated string")?;
                    self.at += 1;
                    match c {
                        b'\\' => {
                            let e = *self.b.get(self.at).ok_or("unterminated string")?;
                            self.at += 1;
                            out.push(match e {
                                b'n' => b'\n',
                                b'r' => b'\r',
                                b't' => b'\t',
                                other => other,
                            });
                        }
                        b'(' => {
                            depth += 1;
                            out.push(c);
                        }
                        b')' => {
                            depth -= 1;
                            if depth == 0 {
                                break;
                            }
                            out.push(c);
                        }
                        _ => out.push(c),
                    }
                }
                Ok(Obj::Str(out))
            }
            b'[' => {
                self.at += 1;
                let mut items = Vec::new();
                loop {
                    self.skip();
                    if self.b.get(self.at) == Some(&b']') {
                        self.at += 1;
                        return Ok(Obj::Array(items));
                    }
                    items.push(self.value()?);
                    if items.len() > 2_000_000 {
                        return Err("array too large".into());
                    }
                }
            }
            _ => {
                let word = self.word();
                if word.is_empty() {
                    return Err(format!("unexpected byte {c:#x} at {}", self.at));
                }
                match word {
                    b"true" => return Ok(Obj::Bool(true)),
                    b"false" => return Ok(Obj::Bool(false)),
                    b"null" => return Ok(Obj::Null),
                    _ => {}
                }
                let text = std::str::from_utf8(word).map_err(|_| "bad number")?;
                let n: f64 = text
                    .parse()
                    .map_err(|_| format!("unexpected word {text}"))?;
                // `a b R` is a reference.
                let save = self.at;
                self.skip();
                let second = self.word();
                if !second.is_empty() && second.iter().all(u8::is_ascii_digit) {
                    self.skip();
                    if self.b.get(self.at) == Some(&b'R')
                        && self
                            .b
                            .get(self.at + 1)
                            .is_none_or(|c| c.is_ascii_whitespace() || delimiter(*c))
                    {
                        self.at += 1;
                        return Ok(Obj::Ref(n as u32));
                    }
                }
                self.at = save;
                Ok(Obj::Num(n))
            }
        }
    }
}

/// Read a finished file back and check its structure: the header, the
/// cross-reference table (each offset starts its object), every object,
/// stream lengths, every reference, and the page tree.
pub(in crate::desktop) fn check(bytes: &[u8]) -> Result<Parsed, String> {
    if !bytes.starts_with(b"%PDF-1.") {
        return Err("no PDF header".into());
    }
    let tail = &bytes[bytes.len().saturating_sub(64)..];
    let tail_text = String::from_utf8_lossy(tail);
    if !tail_text.trim_end().ends_with("%%EOF") {
        return Err("no %%EOF at the end".into());
    }
    let start = tail_text.rfind("startxref").ok_or("no startxref")?;
    let xref: usize = tail_text[start + 9..]
        .split_whitespace()
        .next()
        .and_then(|s| s.parse().ok())
        .ok_or("bad startxref")?;
    if bytes.get(xref..xref + 4) != Some(b"xref") {
        return Err("startxref does not point at the table".into());
    }
    let mut lx = Lexer {
        b: bytes,
        at: xref + 4,
        depth: 0,
    };
    let mut offsets: BTreeMap<u32, usize> = BTreeMap::new();
    loop {
        lx.skip();
        if bytes.get(lx.at..lx.at + 7) == Some(b"trailer") {
            lx.at += 7;
            break;
        }
        let first: u32 = std::str::from_utf8(lx.word())
            .ok()
            .and_then(|s| s.parse().ok())
            .ok_or("bad table section")?;
        lx.skip();
        let count: u32 = std::str::from_utf8(lx.word())
            .ok()
            .and_then(|s| s.parse().ok())
            .ok_or("bad table section")?;
        lx.skip();
        for i in 0..count {
            let entry = bytes.get(lx.at..lx.at + 20).ok_or("short table")?;
            if !matches!(&entry[18..20], b" \n" | b"\r\n" | b" \r") {
                return Err("table entries are not 20 bytes".into());
            }
            let offset: usize = std::str::from_utf8(&entry[..10])
                .ok()
                .and_then(|s| s.parse().ok())
                .ok_or("bad table offset")?;
            match entry[17] {
                b'n' => {
                    offsets.insert(first + i, offset);
                }
                b'f' => {}
                _ => return Err("bad table entry".into()),
            }
            lx.at += 20;
        }
    }
    let trailer = lx.value()?;
    let size = trailer
        .get("Size")
        .and_then(Obj::as_num)
        .ok_or("trailer without /Size")? as u32;
    let max = offsets.keys().max().copied().unwrap_or(0);
    if size != max + 1 {
        return Err(format!("/Size {size} but the last object is {max}"));
    }
    let root = trailer
        .get("Root")
        .and_then(Obj::as_ref)
        .ok_or("trailer without /Root")?;
    let info = trailer.get("Info").and_then(Obj::as_ref);
    let mut objects = BTreeMap::new();
    for (&id, &offset) in &offsets {
        let mut lx = Lexer {
            b: bytes,
            at: offset,
            depth: 0,
        };
        let head = format!("{id} 0 obj");
        if bytes.get(offset..offset + head.len()) != Some(head.as_bytes()) {
            return Err(format!("the table's offset for object {id} is wrong"));
        }
        lx.at += head.len();
        let value = lx.value()?;
        lx.skip();
        let mut stream = None;
        if bytes.get(lx.at..lx.at + 6) == Some(b"stream") {
            lx.at += 6;
            if bytes.get(lx.at) == Some(&b'\r') {
                lx.at += 1;
            }
            if bytes.get(lx.at) != Some(&b'\n') {
                return Err(format!("object {id}: no line end after stream"));
            }
            lx.at += 1;
            let len = value
                .get("Length")
                .and_then(Obj::as_num)
                .ok_or(format!("object {id}: stream without a direct /Length"))?
                as usize;
            let data = bytes
                .get(lx.at..lx.at + len)
                .ok_or(format!("object {id}: stream runs past the file"))?;
            lx.at += len;
            lx.skip();
            if bytes.get(lx.at..lx.at + 9) != Some(b"endstream") {
                return Err(format!(
                    "object {id}: /Length {len} does not end at endstream"
                ));
            }
            lx.at += 9;
            stream = Some(data.to_vec());
            lx.skip();
        }
        if bytes.get(lx.at..lx.at + 6) != Some(b"endobj") {
            return Err(format!("object {id} has no endobj"));
        }
        objects.insert(id, (value, stream));
    }
    // Every reference leads to an object.
    for (id, (value, _)) in &objects {
        let mut refs = Vec::new();
        value.refs(&mut refs);
        if let Some(missing) = refs.iter().find(|r| !objects.contains_key(r)) {
            return Err(format!("object {id} refers to missing object {missing}"));
        }
    }
    let get = |id: u32| objects.get(&id).map(|(v, _)| v);
    let catalog = get(root).ok_or("no catalog")?;
    if catalog.get("Type").and_then(Obj::as_name) != Some("Catalog") {
        return Err("the root is not a catalog".into());
    }
    let pages_id = catalog
        .get("Pages")
        .and_then(Obj::as_ref)
        .ok_or("catalog without /Pages")?;
    let tree = get(pages_id).ok_or("no page tree")?;
    let Some(Obj::Array(kids)) = tree.get("Kids") else {
        return Err("page tree without /Kids".into());
    };
    let count = tree.get("Count").and_then(Obj::as_num).unwrap_or(-1.0);
    if count as usize != kids.len() {
        return Err("page count does not match the kids".into());
    }
    let mut pages = Vec::new();
    for kid in kids {
        let id = kid.as_ref().ok_or("a kid is not a reference")?;
        let page = get(id).ok_or("missing page")?;
        if page.get("Type").and_then(Obj::as_name) != Some("Page")
            || page.get("Parent").and_then(Obj::as_ref) != Some(pages_id)
        {
            return Err(format!("object {id} is not a page of the tree"));
        }
        let Some(Obj::Array(media)) = page.get("MediaBox") else {
            return Err("page without /MediaBox".into());
        };
        if media.len() != 4 || media.iter().any(|v| v.as_num().is_none()) {
            return Err("bad /MediaBox".into());
        }
        let contents = page
            .get("Contents")
            .and_then(Obj::as_ref)
            .ok_or("page without /Contents")?;
        if objects.get(&contents).is_none_or(|(_, s)| s.is_none()) {
            return Err("page contents are not a stream".into());
        }
        pages.push(id);
    }
    Ok(Parsed {
        objects,
        root,
        info,
        pages,
    })
}

#[cfg_attr(not(test), allow(dead_code))]
impl Parsed {
    pub(in crate::desktop) fn get(&self, id: u32) -> Option<&Obj> {
        self.objects.get(&id).map(|(v, _)| v)
    }
    /// A stream's decoded bytes.
    pub(in crate::desktop) fn decoded(&self, id: u32) -> Option<Vec<u8>> {
        let (dict, data) = self.objects.get(&id)?;
        let data = data.as_ref()?;
        match dict.get("Filter").and_then(Obj::as_name) {
            None => Some(data.clone()),
            Some("FlateDecode") => {
                let parms = dict.get("DecodeParms")?;
                let columns = parms.get("Columns").and_then(Obj::as_num).unwrap_or(1.0) as usize;
                let colors = parms.get("Colors").and_then(Obj::as_num).unwrap_or(1.0) as u8;
                let len = dict.get("DL").and_then(Obj::as_num)? as usize;
                inflate(data, columns, colors, len)
            }
            _ => None,
        }
    }
    /// The text a page shows, read through its fonts' ToUnicode maps.
    #[cfg(test)]
    pub(in crate::desktop) fn page_text(&self, page: usize) -> String {
        let Some(page) = self.pages.get(page).and_then(|p| self.get(*p)) else {
            return String::new();
        };
        let mut maps: BTreeMap<String, BTreeMap<u16, String>> = BTreeMap::new();
        if let Some(Obj::Dict(fonts)) = page.get("Resources").and_then(|r| r.get("Font")) {
            for (key, value) in fonts {
                let map = value
                    .as_ref()
                    .and_then(|f| self.get(f))
                    .and_then(|f| f.get("ToUnicode"))
                    .and_then(Obj::as_ref)
                    .and_then(|m| self.decoded(m))
                    .map(|m| parse_cmap(&m))
                    .unwrap_or_default();
                maps.insert(key.clone(), map);
            }
        }
        let Some(content) = page
            .get("Contents")
            .and_then(Obj::as_ref)
            .and_then(|c| self.decoded(c))
        else {
            return String::new();
        };
        let mut out = String::new();
        let mut lx = Lexer {
            b: &content,
            at: 0,
            depth: 0,
        };
        let mut font = String::new();
        let mut operands: Vec<Obj> = Vec::new();
        loop {
            lx.skip();
            if lx.at >= content.len() {
                break;
            }
            let c = content[lx.at];
            if c.is_ascii_alphabetic() || c == b'\'' || c == b'"' || c == b'*' {
                let op = String::from_utf8_lossy(lx.word()).into_owned();
                let op = if op.is_empty() {
                    lx.at += 1;
                    (c as char).to_string()
                } else {
                    op
                };
                match op.as_str() {
                    "Tf" => {
                        if let Some(Obj::Name(n)) = operands.first() {
                            font = n.clone();
                        }
                    }
                    "Tj" => {
                        if let Some(Obj::Str(s)) = operands.last() {
                            let map = maps.get(&font);
                            for pair in s.chunks(2) {
                                let code =
                                    u16::from_be_bytes([pair[0], *pair.get(1).unwrap_or(&0)]);
                                if let Some(text) = map.and_then(|m| m.get(&code)) {
                                    out.push_str(text);
                                }
                            }
                        }
                    }
                    "ET" => out.push('\n'),
                    _ => {}
                }
                operands.clear();
            } else {
                match lx.value() {
                    Ok(v) => operands.push(v),
                    Err(_) => lx.at += 1,
                }
            }
        }
        out
    }
}

/// A ToUnicode CMap's single-glyph entries.
#[cfg(test)]
pub(in crate::desktop) fn parse_cmap(cmap: &[u8]) -> BTreeMap<u16, String> {
    let text = String::from_utf8_lossy(cmap);
    let mut out = BTreeMap::new();
    for block in text.split("beginbfchar").skip(1) {
        let block = block.split("endbfchar").next().unwrap_or("");
        let hexes: Vec<&str> = block
            .split(['<', '>'])
            .map(str::trim)
            .filter(|s| !s.is_empty() && s.chars().all(|c| c.is_ascii_hexdigit()))
            .collect();
        for pair in hexes.chunks(2) {
            if let [code, uni] = pair {
                let code = u16::from_str_radix(code, 16).unwrap_or(0);
                let units: Vec<u16> = (0..uni.len() / 4)
                    .filter_map(|i| u16::from_str_radix(&uni[i * 4..i * 4 + 4], 16).ok())
                    .collect();
                out.insert(code, String::from_utf16_lossy(&units));
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tiny() -> Doc {
        let mut page = Page {
            width: 200.0,
            height: 100.0,
            ..Default::default()
        };
        let mut c = Content::default();
        c.fill_rect(10.0, 10.0, 50.0, 20.0, [200, 30, 30]);
        c.line((0.0, 0.0), (200.0, 100.0), 1.0, [0, 0, 0], true);
        page.content = c.ops;
        page.links.push(Link {
            rect: [10.0, 10.0, 60.0, 30.0],
            target: Target::Uri("https://example.org/a(b)".into()),
        });
        page.links.push(Link {
            rect: [10.0, 40.0, 60.0, 60.0],
            target: Target::Page { page: 1, y: 80.0 },
        });
        let second = Page {
            width: 200.0,
            height: 100.0,
            content: b"0 0 1 rg 1 1 5 5 re f".to_vec(),
            ..Default::default()
        };
        Doc {
            title: "Plan & “quotes”".into(),
            pages: vec![page, second],
            outline: vec![
                Mark {
                    level: 1,
                    title: "One".into(),
                    page: 0,
                    y: 90.0,
                },
                Mark {
                    level: 2,
                    title: "One.a".into(),
                    page: 0,
                    y: 50.0,
                },
                Mark {
                    level: 1,
                    title: "Two".into(),
                    page: 1,
                    y: 90.0,
                },
            ],
            ..Default::default()
        }
    }

    #[test]
    fn numbers_and_strings_are_written_safely() {
        assert_eq!(num(1.0), "1");
        assert_eq!(num(-0.0001), "0");
        assert_eq!(num(2.5), "2.5");
        assert_eq!(num(f32::NAN), "0");
        assert_eq!(num(1.0e12), "10000000");
        assert_eq!(text_string("a(b)\\"), "(a\\(b\\)\\\\)");
        assert_eq!(text_string("é"), "<FEFF00E9>");
        assert_eq!(name("A b/c"), "/A#20b#2Fc");
        assert_eq!(date_string(0), "D:19700101000000Z");
        assert_eq!(date_string(1_795_000_000), "D:20261118110640Z");
        assert_eq!(date_string(951_782_400), "D:20000229000000Z");
    }

    #[test]
    fn objects_xref_and_trailer_read_back() {
        let bytes = tiny().write(0).unwrap();
        let parsed = check(&bytes).unwrap();
        assert_eq!(parsed.pages.len(), 2);
        let catalog = parsed.get(parsed.root).unwrap();
        assert_eq!(
            catalog.get("PageMode").and_then(Obj::as_name),
            Some("UseOutlines")
        );
        let info = parsed.get(parsed.info.unwrap()).unwrap();
        assert_eq!(
            info.get("Title"),
            Some(&Obj::Str({
                let mut v = vec![0xFE, 0xFF];
                for u in "Plan & “quotes”".encode_utf16() {
                    v.extend_from_slice(&u.to_be_bytes());
                }
                v
            }))
        );
        // Links: a web address and a place on page 2.
        let page = parsed.get(parsed.pages[0]).unwrap();
        let Some(Obj::Array(annots)) = page.get("Annots") else {
            panic!("no annotations");
        };
        let first = parsed.get(annots[0].as_ref().unwrap()).unwrap();
        let action = first.get("A").unwrap();
        assert_eq!(
            action.get("URI"),
            Some(&Obj::Str(b"https://example.org/a(b)".to_vec()))
        );
        let second = parsed.get(annots[1].as_ref().unwrap()).unwrap();
        let Some(Obj::Array(dest)) = second.get("Dest") else {
            panic!("no destination");
        };
        assert_eq!(dest[0], Obj::Ref(parsed.pages[1]));
        // The content stream decodes to what was drawn.
        let content = page.get("Contents").and_then(Obj::as_ref).unwrap();
        let text = String::from_utf8(parsed.decoded(content).unwrap()).unwrap();
        assert!(text.contains("10 10 50 20 re f"), "{text}");
    }

    #[test]
    fn the_outline_nests_headings() {
        let bytes = tiny().write(0).unwrap();
        let parsed = check(&bytes).unwrap();
        let catalog = parsed.get(parsed.root).unwrap();
        let root = parsed
            .get(catalog.get("Outlines").and_then(Obj::as_ref).unwrap())
            .unwrap();
        assert_eq!(root.get("Count").and_then(Obj::as_num), Some(3.0));
        let first = parsed
            .get(root.get("First").and_then(Obj::as_ref).unwrap())
            .unwrap();
        assert_eq!(first.get("Title"), Some(&Obj::Str(b"One".to_vec())));
        assert_eq!(first.get("Count").and_then(Obj::as_num), Some(1.0));
        let child = parsed
            .get(first.get("First").and_then(Obj::as_ref).unwrap())
            .unwrap();
        assert_eq!(child.get("Title"), Some(&Obj::Str(b"One.a".to_vec())));
        let next = parsed
            .get(first.get("Next").and_then(Obj::as_ref).unwrap())
            .unwrap();
        assert_eq!(next.get("Title"), Some(&Obj::Str(b"Two".to_vec())));
        assert_eq!(
            parsed.get(root.get("Last").and_then(Obj::as_ref).unwrap()),
            Some(next)
        );
    }

    #[test]
    fn the_checker_finds_broken_files() {
        let good = tiny().write(0).unwrap();
        assert!(check(&good).is_ok());
        // A wrong offset in the table.
        let text = String::from_utf8_lossy(&good).into_owned();
        let xref = text.rfind("xref\n0 ").unwrap();
        let mut bad = good.clone();
        let entry = xref + text[xref..].find(" n \n").unwrap() - 16;
        bad[entry] = if bad[entry] == b'9' { b'8' } else { b'9' };
        assert!(check(&bad).is_err());
        // A stream length that does not end at endstream.
        let at = text.find("/Length ").unwrap() + 8;
        let mut bad = good.clone();
        bad[at] = if bad[at] == b'1' { b'2' } else { b'1' };
        assert!(check(&bad).is_err());
        // A reference to an object that does not exist.
        let bad = text.replacen("/Parent 2 0 R", "/Parent 99 0 R", 1);
        assert!(check(bad.as_bytes()).is_err());
        // Truncated anywhere: an error, never a panic.
        for cut in (0..good.len()).step_by(37) {
            assert!(check(&good[..cut]).is_err());
        }
        assert!(check(b"%PDF-1.7\nstartxref\n0\n%%EOF").is_err());
    }

    #[test]
    fn compression_round_trips_through_the_predictor() {
        let data: Vec<u8> = (0..10_000u32).map(|i| (i * 7 % 251) as u8).collect();
        let (zlib, parms) = deflate(&data, ROW, 1, b' ', false).unwrap();
        assert!(zlib.len() < data.len() / 2);
        assert!(parms.contains("/Columns 2048") && parms.starts_with("/DL 10240 "));
        let back = inflate(&zlib, ROW, 1, 10_240).unwrap();
        assert_eq!(&back[..data.len()], &data[..]);
        assert!(back[data.len()..].iter().all(|b| *b == b' '));
        // RGB rows with adaptive filters.
        let rgb: Vec<u8> = (0..30 * 20 * 3).map(|i| (i % 256) as u8).collect();
        let (zlib, _) = deflate(&rgb, 30, 3, 0, true).unwrap();
        assert_eq!(inflate(&zlib, 30, 3, rgb.len()).unwrap(), rgb);
    }

    #[test]
    fn to_unicode_maps_glyphs_back_to_text() {
        let mut glyphs = BTreeMap::new();
        for i in 0..250u16 {
            glyphs.insert(
                i + 3,
                char::from_u32(0x41 + u32::from(i % 26))
                    .unwrap()
                    .to_string(),
            );
        }
        glyphs.insert(900, "ﬁ".into());
        glyphs.insert(901, "😀".into());
        let map = parse_cmap(to_unicode(&glyphs).as_bytes());
        assert_eq!(map.len(), glyphs.len());
        assert_eq!(map[&901], "😀");
        assert_eq!(map[&3], "A");
    }
}

/// fin-polish: the opacity states a page's content uses (`/GA<fill>_<stroke>
/// gs`, percentages), each once.
fn alpha_states(content: &[u8]) -> BTreeSet<(u8, u8)> {
    let mut out = BTreeSet::new();
    let mut i = 0;
    while i + 3 < content.len() && out.len() < 200 {
        if &content[i..i + 3] == b"/GA" {
            let digits = |from: usize| {
                let end = (from..content.len().min(from + 3))
                    .find(|&k| !content[k].is_ascii_digit())
                    .unwrap_or(content.len().min(from + 3));
                let v = std::str::from_utf8(&content[from..end])
                    .ok()?
                    .parse::<u16>()
                    .ok()?;
                Some((v.min(100) as u8, end))
            };
            if let Some((f, end)) = digits(i + 3) {
                if content.get(end) == Some(&b'_') {
                    if let Some((st, _)) = digits(end + 1) {
                        out.insert((f, st));
                    }
                }
            }
            i += 3;
        } else {
            i += 1;
        }
    }
    out
}
