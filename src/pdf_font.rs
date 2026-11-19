//! PDF slice: just enough TrueType and OpenType to set text in a PDF. A face
//! is read from a font file (or one face of a `.ttc` collection) that the
//! system already has; nothing is bundled. From it: the character map
//! (`cmap` formats 4 and 12), advances (`hmtx`), vertical metrics (`hhea`,
//! `OS/2`, `head`, `post`), names (`name`) and the embedding permissions
//! (`OS/2` `fsType`). For embedding, a face is cut down to the glyphs a
//! document uses: `glyf` outlines (with the parts of composite glyphs) in a
//! new TrueType file, or, for a face with CFF outlines, a CFF table whose
//! unused glyph programs are emptied, in a new OpenType file. Glyph numbers
//! never change, so a PDF can address glyphs by their number.
//!
//! Every read is checked against the file's length; a damaged face is an
//! error, never a panic.
use std::collections::BTreeSet;
use std::sync::Arc;

/// Larger font files are not read (the largest system CJK face is ~60 MB).
pub(super) const MAX_FONT_BYTES: u64 = 96 * 1024 * 1024;
/// Composite glyph parts followed, at most, per glyph and in all.
const MAX_COMPONENTS: usize = 64;
const MAX_CLOSURE: usize = 70_000;

fn u8_at(b: &[u8], at: usize) -> Option<u8> {
    b.get(at).copied()
}
fn u16_at(b: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_be_bytes(
        b.get(at..at.checked_add(2)?)?.try_into().ok()?,
    ))
}
fn i16_at(b: &[u8], at: usize) -> Option<i16> {
    u16_at(b, at).map(|v| v as i16)
}
fn u32_at(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(
        b.get(at..at.checked_add(4)?)?.try_into().ok()?,
    ))
}
fn put16(out: &mut Vec<u8>, v: u16) {
    out.extend_from_slice(&v.to_be_bytes());
}
fn put32(out: &mut Vec<u8>, v: u32) {
    out.extend_from_slice(&v.to_be_bytes());
}

/// How a face's glyphs are drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::desktop) enum Outlines {
    /// TrueType quadratic outlines; `long` is the `loca` format.
    Glyf { long: bool },
    /// Compact Font Format outlines (OpenType `CFF `).
    Cff,
}

/// What a face's licence bits allow (`OS/2` `fsType`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::desktop) enum Embedding {
    /// Installable, editable or preview-and-print embedding.
    Allowed,
    /// Allowed, but only as the whole face (no subsetting bit).
    WholeOnly,
    /// Not to be embedded: restricted, or bitmaps only.
    Refused(&'static str),
}

/// The permission an `fsType` value grants.
pub(super) fn embedding(fs_type: u16) -> Embedding {
    let usage = fs_type & 0x000F;
    // With several usage bits set, the least restrictive one applies.
    let usable = usage == 0 || usage & 0x0004 != 0 || usage & 0x0008 != 0;
    if !usable {
        return Embedding::Refused("its licence restricts embedding");
    }
    if fs_type & 0x0200 != 0 {
        return Embedding::Refused("its licence allows embedding bitmaps only");
    }
    if fs_type & 0x0100 != 0 {
        Embedding::WholeOnly
    } else {
        Embedding::Allowed
    }
}

#[derive(Clone, Copy, Debug)]
enum Cmap {
    /// Segment mapping to delta values (BMP), at this offset.
    Format4(usize),
    /// Segmented coverage (all planes), at this offset.
    Format12(usize),
    None,
}

/// One parsed face. The file stays shared; tables are found by offset.
/// (fin2: the Mermaid slice measures diagram labels with it too.)
pub(in crate::desktop) struct Face {
    data: Arc<Vec<u8>>,
    /// Where this face's table directory starts.
    start: usize,
    tables: Vec<([u8; 4], usize, usize)>,
    pub upem: u16,
    pub ascent: i16,
    pub descent: i16,
    pub cap_height: i16,
    pub x_height: i16,
    pub bbox: [i16; 4],
    pub italic_angle: f32,
    pub fixed_pitch: bool,
    pub fs_type: u16,
    pub weight: u16,
    pub glyph_count: u16,
    pub outlines: Outlines,
    /// The PostScript name (or a name made from the family).
    pub postscript_name: String,
    pub family: String,
    /// Underline position and thickness, in font units.
    pub underline: (i16, i16),
    cmap: Cmap,
    hmetrics: u16,
    hmtx: usize,
    hmtx_len: usize,
    /// A CID-keyed CFF (glyphs reached through its charset), not used here.
    pub cid_keyed: bool,
}

impl std::fmt::Debug for Face {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "Face({}, {} glyphs)",
            self.postscript_name, self.glyph_count
        )
    }
}

/// Read a font file, bounded in size.
pub(in crate::desktop) fn read_file(path: &std::path::Path) -> Result<Arc<Vec<u8>>, String> {
    use std::io::Read;
    let file = std::fs::File::open(path).map_err(|e| e.to_string())?;
    let mut bytes = Vec::new();
    file.take(MAX_FONT_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if bytes.len() as u64 > MAX_FONT_BYTES {
        return Err("the font file is too large".into());
    }
    Ok(Arc::new(bytes))
}

fn name_string(b: &[u8], name: usize, want: u16) -> Option<String> {
    let count = u16_at(b, name + 2)? as usize;
    let strings = name + u16_at(b, name + 4)? as usize;
    let mut fallback = None;
    for i in 0..count.min(4096) {
        let rec = name + 6 + 12 * i;
        let (platform, encoding, id) = (u16_at(b, rec)?, u16_at(b, rec + 2)?, u16_at(b, rec + 6)?);
        if id != want {
            continue;
        }
        let len = u16_at(b, rec + 8)? as usize;
        let at = strings + u16_at(b, rec + 10)? as usize;
        let raw = b.get(at..at + len)?;
        match (platform, encoding) {
            (0, _) | (3, 1) | (3, 10) => {
                let units: Vec<u16> = raw
                    .chunks_exact(2)
                    .map(|c| u16::from_be_bytes([c[0], c[1]]))
                    .collect();
                let s = String::from_utf16_lossy(&units);
                // English (United States) first.
                if u16_at(b, rec + 4) == Some(0x409) || platform == 0 {
                    return Some(s);
                }
                fallback.get_or_insert(s);
            }
            (1, 0) => {
                fallback.get_or_insert(raw.iter().map(|&c| c as char).collect());
            }
            _ => {}
        }
    }
    fallback
}

impl Face {
    /// Face `index` of `data` (a TrueType/OpenType file or a collection).
    pub(in crate::desktop) fn parse(data: Arc<Vec<u8>>, index: u32) -> Result<Face, String> {
        let b = data.as_slice();
        let start = if b.starts_with(b"ttcf") {
            let count = u32_at(b, 8).ok_or("short collection header")?;
            if index >= count.min(1024) {
                return Err(format!("the collection has no face {index}"));
            }
            u32_at(b, 12 + 4 * index as usize).ok_or("short collection header")? as usize
        } else if index == 0 {
            0
        } else {
            return Err(format!("the file has no face {index}"));
        };
        let version = b.get(start..start + 4).ok_or("short font header")?;
        let cff = match version {
            [0, 1, 0, 0] | b"true" => false,
            b"OTTO" => true,
            _ => return Err("not a TrueType or OpenType face".into()),
        };
        let count = u16_at(b, start + 4).ok_or("short font header")? as usize;
        let mut tables = Vec::with_capacity(count);
        for i in 0..count.min(512) {
            let rec = start + 12 + 16 * i;
            let tag: [u8; 4] = b
                .get(rec..rec + 4)
                .ok_or("short table directory")?
                .try_into()
                .map_err(|_| "short table directory")?;
            let offset = u32_at(b, rec + 8).ok_or("short table directory")? as usize;
            let len = u32_at(b, rec + 12).ok_or("short table directory")? as usize;
            if offset.checked_add(len).is_none_or(|end| end > b.len()) {
                return Err(format!(
                    "table {} lies outside the file",
                    String::from_utf8_lossy(&tag)
                ));
            }
            tables.push((tag, offset, len));
        }
        let find = |tag: &[u8; 4]| tables.iter().find(|t| &t.0 == tag).map(|t| (t.1, t.2));
        let (head, head_len) = find(b"head").ok_or("no head table")?;
        let (hhea, _) = find(b"hhea").ok_or("no hhea table")?;
        let (maxp, _) = find(b"maxp").ok_or("no maxp table")?;
        let (hmtx, hmtx_len) = find(b"hmtx").ok_or("no hmtx table")?;
        if head_len < 54 {
            return Err("short head table".into());
        }
        let upem = u16_at(b, head + 18).ok_or("short head")?;
        if !(16..=16384).contains(&upem) {
            return Err("unusable units per em".into());
        }
        let bbox = [
            i16_at(b, head + 36).ok_or("short head")?,
            i16_at(b, head + 38).ok_or("short head")?,
            i16_at(b, head + 40).ok_or("short head")?,
            i16_at(b, head + 42).ok_or("short head")?,
        ];
        let long = i16_at(b, head + 50).ok_or("short head")? != 0;
        let glyph_count = u16_at(b, maxp + 4).ok_or("short maxp")?;
        if glyph_count == 0 {
            return Err("the face has no glyphs".into());
        }
        let hmetrics = u16_at(b, hhea + 34).ok_or("short hhea")?.min(glyph_count);
        if hmetrics == 0 || hmetrics as usize * 4 > hmtx_len {
            return Err("unusable hmtx table".into());
        }
        let mut ascent = i16_at(b, hhea + 4).ok_or("short hhea")?;
        let mut descent = i16_at(b, hhea + 6).ok_or("short hhea")?;
        let (mut fs_type, mut weight, mut cap_height, mut x_height) = (0u16, 400u16, 0i16, 0i16);
        if let Some((os2, len)) = find(b"OS/2") {
            if len >= 78 {
                weight = u16_at(b, os2 + 4).unwrap_or(400);
                fs_type = u16_at(b, os2 + 8).unwrap_or(0);
                let selection = u16_at(b, os2 + 62).unwrap_or(0);
                let typo = (
                    i16_at(b, os2 + 68).unwrap_or(0),
                    i16_at(b, os2 + 70).unwrap_or(0),
                );
                // The same choice font renderers make: typographic metrics
                // when the face asks for them, or when hhea has none.
                if selection & 0x80 != 0 || (ascent == 0 && descent == 0) {
                    (ascent, descent) = (typo.0, typo.1);
                }
                let version = u16_at(b, os2).unwrap_or(0);
                if version >= 2 && len >= 90 {
                    x_height = i16_at(b, os2 + 86).unwrap_or(0);
                    cap_height = i16_at(b, os2 + 88).unwrap_or(0);
                }
            }
        }
        if ascent <= 0 {
            ascent = bbox[3].max(1);
        }
        if descent > 0 {
            descent = -descent;
        }
        if cap_height <= 0 {
            cap_height = (i32::from(ascent) * 7 / 10) as i16;
        }
        if x_height <= 0 {
            x_height = (i32::from(ascent) / 2) as i16;
        }
        let (mut italic_angle, mut fixed_pitch, mut underline) = (0.0, false, (0i16, 0i16));
        if let Some((post, len)) = find(b"post") {
            if len >= 16 {
                italic_angle = u32_at(b, post + 4).unwrap_or(0) as i32 as f32 / 65536.0;
                underline = (
                    i16_at(b, post + 8).unwrap_or(0),
                    i16_at(b, post + 10).unwrap_or(0),
                );
                fixed_pitch = u32_at(b, post + 12).unwrap_or(0) != 0;
            }
        }
        if underline.1 <= 0 {
            underline = (-(upem as i16) / 10, (upem / 20).max(1) as i16);
        }
        let outlines = if cff {
            find(b"CFF ").ok_or("no CFF table")?;
            Outlines::Cff
        } else {
            find(b"glyf").ok_or("no glyf table")?;
            find(b"loca").ok_or("no loca table")?;
            Outlines::Glyf { long }
        };
        let cid_keyed = cff && find(b"CFF ").is_some_and(|(at, len)| cff_is_cid(&b[at..at + len]));
        let (postscript_name, family) = match find(b"name") {
            Some((name, _)) => (
                name_string(b, name, 6).unwrap_or_default(),
                name_string(b, name, 16)
                    .or_else(|| name_string(b, name, 1))
                    .unwrap_or_default(),
            ),
            None => (String::new(), String::new()),
        };
        let cmap = find(b"cmap").map_or(Cmap::None, |(at, _)| pick_cmap(b, at));
        Ok(Face {
            start,
            tables,
            upem,
            ascent,
            descent,
            cap_height,
            x_height,
            bbox,
            italic_angle,
            fixed_pitch,
            fs_type,
            weight,
            glyph_count,
            outlines,
            postscript_name,
            family,
            underline,
            cmap,
            hmetrics,
            hmtx,
            hmtx_len,
            cid_keyed,
            data,
        })
    }

    fn table(&self, tag: &[u8; 4]) -> Option<&[u8]> {
        let (_, at, len) = self.tables.iter().find(|t| &t.0 == tag)?;
        self.data.get(*at..*at + *len)
    }

    /// Whether this is face `start` of the same file as `other`.
    pub(super) fn same_as(&self, other: &Face) -> bool {
        Arc::ptr_eq(&self.data, &other.data) && self.start == other.start
    }

    /// The glyph for `c`, or 0 (the missing glyph).
    pub(in crate::desktop) fn gid(&self, c: char) -> u16 {
        let b = self.data.as_slice();
        let c = c as u32;
        let found = match self.cmap {
            Cmap::Format4(at) if c <= 0xFFFF => lookup4(b, at, c as u16),
            Cmap::Format12(at) => lookup12(b, at, c),
            _ => None,
        };
        found.filter(|g| *g < self.glyph_count).unwrap_or(0)
    }

    /// Whether the face has a glyph for `c`.
    #[cfg(test)]
    pub(super) fn has(&self, c: char) -> bool {
        self.gid(c) != 0
    }

    /// The advance of glyph `gid`, in font units.
    pub(in crate::desktop) fn advance(&self, gid: u16) -> u16 {
        let at = gid.min(self.hmetrics - 1) as usize * 4;
        if at + 2 > self.hmtx_len {
            return 0;
        }
        u16_at(&self.data, self.hmtx + at).unwrap_or(0)
    }

    pub(in crate::desktop) fn embedding(&self) -> Embedding {
        embedding(self.fs_type)
    }

    /// A PDF-safe base name for the face.
    pub(super) fn base_name(&self) -> String {
        let source = if self.postscript_name.is_empty() {
            &self.family
        } else {
            &self.postscript_name
        };
        let name: String = source
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
            .take(56)
            .collect();
        if name.is_empty() {
            "NoteLabFace".into()
        } else {
            name
        }
    }

    /// The face cut down to `used` glyphs (plus glyph 0), as a standalone
    /// font file: TrueType for `glyf` faces, OpenType for CFF faces. Glyph
    /// numbers are kept.
    pub(super) fn subset(&self, used: &BTreeSet<u16>) -> Result<Vec<u8>, String> {
        if let Embedding::Refused(why) = self.embedding() {
            return Err(format!("{} cannot be embedded: {why}", self.base_name()));
        }
        let whole = self.embedding() == Embedding::WholeOnly;
        match self.outlines {
            Outlines::Glyf { long } => self.subset_glyf(used, long, whole),
            Outlines::Cff if self.cid_keyed => {
                Err(format!("{} has CID-keyed CFF outlines", self.base_name()))
            }
            Outlines::Cff => self.subset_cff(used, whole),
        }
    }

    fn glyph_range(&self, loca: &[u8], long: bool, gid: u16) -> Option<(usize, usize)> {
        let i = gid as usize;
        let (a, b) = if long {
            (
                u32_at(loca, 4 * i)? as usize,
                u32_at(loca, 4 * i + 4)? as usize,
            )
        } else {
            (
                u16_at(loca, 2 * i)? as usize * 2,
                u16_at(loca, 2 * i + 2)? as usize * 2,
            )
        };
        (a <= b).then_some((a, b))
    }

    fn subset_glyf(
        &self,
        used: &BTreeSet<u16>,
        long: bool,
        whole: bool,
    ) -> Result<Vec<u8>, String> {
        let glyf = self.table(b"glyf").ok_or("no glyf table")?;
        let loca = self.table(b"loca").ok_or("no loca table")?;
        let count = self.glyph_count;
        // The glyphs to keep: those used, glyph 0, and composite parts.
        let mut keep: BTreeSet<u16> = if whole {
            (0..count).collect()
        } else {
            used.iter().copied().filter(|g| *g < count).collect()
        };
        keep.insert(0);
        let mut work: Vec<u16> = keep.iter().copied().collect();
        let mut steps = 0usize;
        while let Some(gid) = work.pop() {
            steps += 1;
            if steps > MAX_CLOSURE {
                return Err("too many composite glyph parts".into());
            }
            let Some((a, b)) = self.glyph_range(loca, long, gid) else {
                continue;
            };
            let Some(data) = glyf.get(a..b) else {
                continue;
            };
            if data.len() < 10 || i16_at(data, 0).unwrap_or(0) >= 0 {
                continue;
            }
            for part in components(data) {
                if part < count && keep.insert(part) {
                    work.push(part);
                }
            }
        }
        let mut new_glyf = Vec::new();
        let mut new_loca = Vec::with_capacity((count as usize + 1) * 4);
        for gid in 0..count {
            put32(&mut new_loca, new_glyf.len() as u32);
            if !keep.contains(&gid) {
                continue;
            }
            if let Some(data) = self
                .glyph_range(loca, long, gid)
                .and_then(|(a, b)| glyf.get(a..b))
            {
                new_glyf.extend_from_slice(data);
                while new_glyf.len() % 4 != 0 {
                    new_glyf.push(0);
                }
            }
        }
        put32(&mut new_loca, new_glyf.len() as u32);
        let mut head = self.table(b"head").ok_or("no head table")?.to_vec();
        head[8..12].copy_from_slice(&[0; 4]);
        head[50..52].copy_from_slice(&1u16.to_be_bytes());
        let mut tables: Vec<([u8; 4], Vec<u8>)> =
            vec![(*b"head", head), (*b"loca", new_loca), (*b"glyf", new_glyf)];
        for tag in [
            b"hhea", b"hmtx", b"maxp", b"cvt ", b"fpgm", b"prep", b"OS/2",
        ] {
            if let Some(t) = self.table(tag) {
                tables.push((*tag, t.to_vec()));
            }
        }
        tables.push((*b"post", post3(self)));
        Ok(sfnt(tables, false))
    }

    fn subset_cff(&self, used: &BTreeSet<u16>, whole: bool) -> Result<Vec<u8>, String> {
        let cff = self.table(b"CFF ").ok_or("no CFF table")?;
        let new_cff = if whole {
            cff.to_vec()
        } else {
            subset_cff_table(cff, used)?
        };
        let mut head = self.table(b"head").ok_or("no head table")?.to_vec();
        head[8..12].copy_from_slice(&[0; 4]);
        let mut tables: Vec<([u8; 4], Vec<u8>)> = vec![(*b"head", head), (*b"CFF ", new_cff)];
        for tag in [b"hhea", b"hmtx", b"maxp", b"OS/2", b"cmap", b"name"] {
            if let Some(t) = self.table(tag) {
                tables.push((*tag, t.to_vec()));
            }
        }
        tables.push((*b"post", post3(self)));
        Ok(sfnt(tables, true))
    }
}

/// A `post` table of format 3 (no glyph names), keeping the face's angle,
/// underline and pitch.
fn post3(face: &Face) -> Vec<u8> {
    let mut out = Vec::with_capacity(32);
    put32(&mut out, 0x0003_0000);
    put32(&mut out, (face.italic_angle * 65536.0) as i32 as u32);
    put16(&mut out, face.underline.0 as u16);
    put16(&mut out, face.underline.1 as u16);
    put32(&mut out, u32::from(face.fixed_pitch));
    out.extend_from_slice(&[0; 16]);
    out
}

/// The glyphs a composite glyph is made of.
fn components(data: &[u8]) -> Vec<u16> {
    let mut out = Vec::new();
    let mut at = 10;
    for _ in 0..MAX_COMPONENTS {
        let (Some(flags), Some(gid)) = (u16_at(data, at), u16_at(data, at + 2)) else {
            break;
        };
        out.push(gid);
        at += 4;
        at += if flags & 0x0001 != 0 { 4 } else { 2 };
        if flags & 0x0008 != 0 {
            at += 2;
        } else if flags & 0x0040 != 0 {
            at += 4;
        } else if flags & 0x0080 != 0 {
            at += 8;
        }
        if flags & 0x0020 == 0 {
            break;
        }
    }
    out
}

fn pick_cmap(b: &[u8], cmap: usize) -> Cmap {
    let count = u16_at(b, cmap + 2).unwrap_or(0) as usize;
    let mut best = (0, Cmap::None);
    for i in 0..count.min(64) {
        let rec = cmap + 4 + 8 * i;
        let (Some(platform), Some(encoding), Some(offset)) =
            (u16_at(b, rec), u16_at(b, rec + 2), u32_at(b, rec + 4))
        else {
            break;
        };
        let at = cmap + offset as usize;
        let format = u16_at(b, at).unwrap_or(0);
        let unicode = platform == 0 || (platform == 3 && matches!(encoding, 1 | 10));
        let score = match (format, unicode) {
            (12, true) => 3,
            (4, true) => 2,
            _ => 0,
        };
        if score > best.0 {
            best = (
                score,
                if format == 12 {
                    Cmap::Format12(at)
                } else {
                    Cmap::Format4(at)
                },
            );
        }
    }
    best.1
}

fn lookup4(b: &[u8], at: usize, c: u16) -> Option<u16> {
    let segs = u16_at(b, at + 6)? as usize / 2;
    let ends = at + 14;
    let starts = ends + 2 * segs + 2;
    let deltas = starts + 2 * segs;
    let ranges = deltas + 2 * segs;
    // The first segment whose end is at or after `c`.
    let (mut lo, mut hi) = (0usize, segs);
    while lo < hi {
        let mid = (lo + hi) / 2;
        if u16_at(b, ends + 2 * mid)? < c {
            lo = mid + 1;
        } else {
            hi = mid;
        }
    }
    if lo >= segs {
        return None;
    }
    let start = u16_at(b, starts + 2 * lo)?;
    if c < start {
        return None;
    }
    let delta = u16_at(b, deltas + 2 * lo)?;
    let range = u16_at(b, ranges + 2 * lo)? as usize;
    if range == 0 {
        return Some(c.wrapping_add(delta));
    }
    let at = ranges + 2 * lo + range + 2 * (c - start) as usize;
    let g = u16_at(b, at)?;
    (g != 0).then(|| g.wrapping_add(delta))
}

fn lookup12(b: &[u8], at: usize, c: u32) -> Option<u16> {
    let groups = (u32_at(b, at + 12)? as usize).min(1 << 20);
    let (mut lo, mut hi) = (0usize, groups);
    while lo < hi {
        let mid = (lo + hi) / 2;
        let rec = at + 16 + 12 * mid;
        let (start, end) = (u32_at(b, rec)?, u32_at(b, rec + 4)?);
        if c < start {
            hi = mid;
        } else if c > end {
            lo = mid + 1;
        } else {
            let g = u32_at(b, rec + 8)?.checked_add(c - start)?;
            return u16::try_from(g).ok();
        }
    }
    None
}

fn checksum(data: &[u8]) -> u32 {
    let mut sum = 0u32;
    for chunk in data.chunks(4) {
        let mut word = [0u8; 4];
        word[..chunk.len()].copy_from_slice(chunk);
        sum = sum.wrapping_add(u32::from_be_bytes(word));
    }
    sum
}

/// A font file from tables (tags sorted, each aligned to 4 bytes, the
/// `head` checksum adjustment set).
pub(super) fn sfnt(mut tables: Vec<([u8; 4], Vec<u8>)>, cff: bool) -> Vec<u8> {
    tables.sort_by(|a, b| a.0.cmp(&b.0));
    let n = tables.len() as u16;
    let mut power = 1u16;
    let mut log = 0u16;
    while power * 2 <= n {
        power *= 2;
        log += 1;
    }
    let mut out = Vec::new();
    put32(&mut out, if cff { 0x4F54_544F } else { 0x0001_0000 });
    put16(&mut out, n);
    put16(&mut out, power * 16);
    put16(&mut out, log);
    put16(&mut out, n * 16 - power * 16);
    let mut offset = 12 + 16 * tables.len();
    let mut head_at = None;
    for (tag, data) in &tables {
        out.extend_from_slice(tag);
        put32(&mut out, checksum(data));
        put32(&mut out, offset as u32);
        put32(&mut out, data.len() as u32);
        if tag == b"head" {
            head_at = Some(offset);
        }
        offset += data.len().div_ceil(4) * 4;
    }
    for (_, data) in &tables {
        out.extend_from_slice(data);
        while out.len() % 4 != 0 {
            out.push(0);
        }
    }
    if let Some(at) = head_at.filter(|at| at + 12 <= out.len()) {
        let adjust = 0xB1B0_AFBAu32.wrapping_sub(checksum(&out));
        out[at + 8..at + 12].copy_from_slice(&adjust.to_be_bytes());
    }
    out
}

// ---------------------------------------------------------------- CFF

/// An INDEX: its items' byte ranges in the table and where it ends.
fn cff_index(b: &[u8], at: usize) -> Option<(Vec<(usize, usize)>, usize)> {
    let count = u16_at(b, at)? as usize;
    if count == 0 {
        return Some((Vec::new(), at + 2));
    }
    let size = u8_at(b, at + 2)? as usize;
    if !(1..=4).contains(&size) {
        return None;
    }
    let offsets = at + 3;
    let data = offsets + (count + 1) * size - 1;
    let read = |i: usize| -> Option<usize> {
        let mut v = 0usize;
        for k in 0..size {
            v = v << 8 | u8_at(b, offsets + i * size + k)? as usize;
        }
        Some(v)
    };
    let mut items = Vec::with_capacity(count);
    let mut prev = read(0)?;
    for i in 1..=count {
        let next = read(i)?;
        if next < prev || data + next > b.len() {
            return None;
        }
        items.push((data + prev, data + next));
        prev = next;
    }
    Some((items, data + prev))
}

/// An INDEX of `items`.
fn write_index(items: &[&[u8]]) -> Vec<u8> {
    let mut out = Vec::new();
    put16(&mut out, items.len() as u16);
    if items.is_empty() {
        return out;
    }
    let total: usize = items.iter().map(|i| i.len()).sum::<usize>() + 1;
    let size = match total {
        0..=0xFF => 1,
        0x100..=0xFFFF => 2,
        0x1_0000..=0xFF_FFFF => 3,
        _ => 4,
    };
    out.push(size as u8);
    let mut offset = 1usize;
    let write = |out: &mut Vec<u8>, v: usize| {
        for k in (0..size).rev() {
            out.push((v >> (8 * k)) as u8);
        }
    };
    write(&mut out, offset);
    for item in items {
        offset += item.len();
        write(&mut out, offset);
    }
    for item in items {
        out.extend_from_slice(item);
    }
    out
}

/// A DICT as (operator, operand bytes, integer operands).
type Entry = (u16, Vec<u8>, Vec<i64>);

fn cff_dict(b: &[u8]) -> Option<Vec<Entry>> {
    let mut out = Vec::new();
    let mut raw = Vec::new();
    let mut ints = Vec::new();
    let mut at = 0;
    while at < b.len() {
        let v = b[at];
        let start = at;
        match v {
            0..=21 => {
                let op = if v == 12 {
                    at += 1;
                    1200 + u16::from(*b.get(at)?)
                } else {
                    u16::from(v)
                };
                at += 1;
                out.push((op, std::mem::take(&mut raw), std::mem::take(&mut ints)));
                if out.len() > 256 {
                    return None;
                }
                continue;
            }
            28 => {
                ints.push(i64::from(i16_at(b, at + 1)?));
                at += 3;
            }
            29 => {
                ints.push(i64::from(u32_at(b, at + 1)? as i32));
                at += 5;
            }
            30 => {
                // A real: nibbles until 0xF.
                at += 1;
                loop {
                    let n = *b.get(at)?;
                    at += 1;
                    if n & 0x0F == 0x0F || n >> 4 == 0x0F {
                        break;
                    }
                }
                ints.push(0);
            }
            32..=246 => {
                ints.push(i64::from(v) - 139);
                at += 1;
            }
            247..=250 => {
                ints.push((i64::from(v) - 247) * 256 + i64::from(*b.get(at + 1)?) + 108);
                at += 2;
            }
            251..=254 => {
                ints.push(-(i64::from(v) - 251) * 256 - i64::from(*b.get(at + 1)?) - 108);
                at += 2;
            }
            _ => return None,
        }
        raw.extend_from_slice(b.get(start..at)?);
    }
    Some(out)
}

fn int5(out: &mut Vec<u8>, v: usize) {
    out.push(29);
    put32(out, v as u32);
}

fn write_op(out: &mut Vec<u8>, op: u16) {
    if op >= 1200 {
        out.push(12);
        out.push((op - 1200) as u8);
    } else {
        out.push(op as u8);
    }
}

fn cff_is_cid(cff: &[u8]) -> bool {
    (|| -> Option<bool> {
        let header = u8_at(cff, 2)? as usize;
        let (_, after_names) = cff_index(cff, header)?;
        let (dicts, _) = cff_index(cff, after_names)?;
        let (a, b) = *dicts.first()?;
        Some(cff_dict(cff.get(a..b)?)?.iter().any(|e| e.0 == 1230))
    })()
    .unwrap_or(false)
}

/// The length of a charset for `glyphs` glyphs at `at`.
fn charset_len(b: &[u8], at: usize, glyphs: usize) -> Option<usize> {
    let format = u8_at(b, at)?;
    let need = glyphs.saturating_sub(1);
    match format {
        0 => Some(1 + 2 * need),
        1 | 2 => {
            let size = if format == 1 { 3 } else { 4 };
            let (mut covered, mut p) = (0usize, at + 1);
            while covered < need {
                let left = if format == 1 {
                    u8_at(b, p + 2)? as usize
                } else {
                    u16_at(b, p + 2)? as usize
                };
                covered += left + 1;
                p += size;
                if p - at > 1 << 20 {
                    return None;
                }
            }
            Some(p - at)
        }
        _ => None,
    }
}

fn encoding_len(b: &[u8], at: usize) -> Option<usize> {
    let format = u8_at(b, at)?;
    let mut len = match format & 0x7F {
        0 => 2 + u8_at(b, at + 1)? as usize,
        1 => 2 + 2 * u8_at(b, at + 1)? as usize,
        _ => return None,
    };
    if format & 0x80 != 0 {
        len += 1 + 3 * u8_at(b, at + len)? as usize;
    }
    Some(len)
}

/// A name-keyed CFF table whose glyph programs outside `used` (and glyph 0)
/// are emptied to `endchar`. Subroutines and everything else are kept.
fn subset_cff_table(cff: &[u8], used: &BTreeSet<u16>) -> Result<Vec<u8>, String> {
    let bad = || "unreadable CFF table".to_string();
    let header = u8_at(cff, 2).ok_or_else(bad)? as usize;
    let (_, names_end) = cff_index(cff, header).ok_or_else(bad)?;
    let (dicts, dicts_end) = cff_index(cff, names_end).ok_or_else(bad)?;
    let (_, strings_end) = cff_index(cff, dicts_end).ok_or_else(bad)?;
    let (_, gsubrs_end) = cff_index(cff, strings_end).ok_or_else(bad)?;
    let &(a, b) = dicts.first().ok_or_else(bad)?;
    let top = cff_dict(&cff[a..b]).ok_or_else(bad)?;
    let get = |op: u16| top.iter().find(|e| e.0 == op).map(|e| e.2.clone());
    if get(1230).is_some() {
        return Err("CID-keyed CFF".into());
    }
    let charstrings = get(17).and_then(|v| v.first().copied()).ok_or_else(bad)? as usize;
    let (glyphs, _) = cff_index(cff, charstrings).ok_or_else(bad)?;
    let charset = get(15).and_then(|v| v.first().copied()).unwrap_or(0) as usize;
    let encoding = get(16).and_then(|v| v.first().copied()).unwrap_or(0) as usize;
    let private = get(18).ok_or_else(bad)?;
    let (private_len, private_at) = match private.as_slice() {
        [len, at] if *len >= 0 && *at >= 0 => (*len as usize, *at as usize),
        _ => return Err(bad()),
    };
    let private_dict = cff
        .get(private_at..private_at + private_len)
        .ok_or_else(bad)?;
    let private_entries = cff_dict(private_dict).ok_or_else(bad)?;
    let subrs = private_entries
        .iter()
        .find(|e| e.0 == 19)
        .and_then(|e| e.2.first().copied());
    let subrs_bytes = match subrs {
        Some(off) if off > 0 => {
            let at = private_at + off as usize;
            let (_, end) = cff_index(cff, at).ok_or_else(bad)?;
            Some(&cff[at..end])
        }
        _ => None,
    };
    let charset_bytes = if charset > 2 {
        let len = charset_len(cff, charset, glyphs.len()).ok_or_else(bad)?;
        Some(cff.get(charset..charset + len).ok_or_else(bad)?)
    } else {
        None
    };
    let encoding_bytes = if encoding > 1 {
        let len = encoding_len(cff, encoding).ok_or_else(bad)?;
        Some(cff.get(encoding..encoding + len).ok_or_else(bad)?)
    } else {
        None
    };
    let empty: &[u8] = &[14];
    let programs: Vec<&[u8]> = glyphs
        .iter()
        .enumerate()
        .map(|(gid, &(a, b))| {
            if gid == 0 || used.contains(&(gid as u16)) {
                &cff[a..b]
            } else {
                empty
            }
        })
        .collect();
    let new_charstrings = write_index(&programs);
    // The private DICT again, its Subrs right after it.
    let mut new_private = Vec::new();
    for (op, raw, _) in &private_entries {
        if *op == 19 {
            continue;
        }
        new_private.extend_from_slice(raw);
        write_op(&mut new_private, *op);
    }
    if subrs_bytes.is_some() {
        let at = new_private.len() + 6;
        int5(&mut new_private, at);
        write_op(&mut new_private, 19);
    }
    // The top DICT with every offset written in five bytes, so its size is
    // known before the offsets are.
    let top_dict = |charset: usize, encoding: usize, charstrings: usize, private: usize| {
        let mut out = Vec::new();
        for (op, raw, _) in &top {
            match op {
                15 if charset_bytes.is_some() => int5(&mut out, charset),
                16 if encoding_bytes.is_some() => int5(&mut out, encoding),
                17 => int5(&mut out, charstrings),
                18 => {
                    int5(&mut out, new_private.len());
                    int5(&mut out, private);
                }
                _ => out.extend_from_slice(raw),
            }
            write_op(&mut out, *op);
        }
        out
    };
    let probe = top_dict(0, 0, 0, 0);
    let top_index_len = write_index(&[&probe]).len();
    let fixed = &cff[..names_end];
    let middle = &cff[dicts_end..gsubrs_end];
    let mut at = fixed.len() + top_index_len + middle.len();
    let charset_at = at;
    at += charset_bytes.map_or(0, <[u8]>::len);
    let encoding_at = at;
    at += encoding_bytes.map_or(0, <[u8]>::len);
    let charstrings_at = at;
    at += new_charstrings.len();
    let private_at = at;
    let top_final = top_dict(charset_at, encoding_at, charstrings_at, private_at);
    let mut out = Vec::with_capacity(at + new_private.len() + 64);
    out.extend_from_slice(fixed);
    out.extend_from_slice(&write_index(&[&top_final]));
    out.extend_from_slice(middle);
    debug_assert_eq!(out.len(), charset_at);
    out.extend_from_slice(charset_bytes.unwrap_or_default());
    out.extend_from_slice(encoding_bytes.unwrap_or_default());
    out.extend_from_slice(&new_charstrings);
    out.extend_from_slice(&new_private);
    out.extend_from_slice(subrs_bytes.unwrap_or_default());
    Ok(out)
}

/// Read one face back from a font file (tests and the validator): its
/// glyph count and whether each glyph in `glyphs` has an outline.
#[cfg(test)]
pub(super) fn outline_present(file: &[u8], gid: u16) -> Option<bool> {
    let face = Face::parse(Arc::new(file.to_vec()), 0).ok()?;
    match face.outlines {
        Outlines::Glyf { long } => {
            let loca = face.table(b"loca")?;
            let (a, b) = face.glyph_range(loca, long, gid)?;
            Some(b > a)
        }
        Outlines::Cff => {
            let cff = face.table(b"CFF ")?;
            let header = u8_at(cff, 2)? as usize;
            let (_, n) = cff_index(cff, header)?;
            let (dicts, _) = cff_index(cff, n)?;
            let (a, b) = *dicts.first()?;
            let top = cff_dict(&cff[a..b])?;
            let at = top.iter().find(|e| e.0 == 17)?.2.first().copied()? as usize;
            let (glyphs, _) = cff_index(cff, at)?;
            let (a, b) = *glyphs.get(gid as usize)?;
            Some(b - a > 1)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn system(path: &str, index: u32) -> Option<Face> {
        if std::env::var_os("NOTE_LAB_BUILTIN_FONTS").is_some() {
            return None;
        }
        let data = read_file(std::path::Path::new(path)).ok()?;
        Face::parse(data, index).ok()
    }

    #[test]
    fn fs_type_bits_decide_embedding() {
        assert_eq!(embedding(0), Embedding::Allowed);
        assert_eq!(embedding(0x0004), Embedding::Allowed);
        assert_eq!(embedding(0x0008), Embedding::Allowed);
        assert!(matches!(embedding(0x0002), Embedding::Refused(_)));
        // Restricted plus preview-and-print: the least restrictive bit wins.
        assert_eq!(embedding(0x0006), Embedding::Allowed);
        assert!(matches!(embedding(0x0200), Embedding::Refused(_)));
        assert!(matches!(embedding(0x0204), Embedding::Refused(_)));
        assert_eq!(embedding(0x0100), Embedding::WholeOnly);
        assert_eq!(embedding(0x0108), Embedding::WholeOnly);
    }

    #[test]
    fn damaged_files_are_errors_not_panics() {
        for bytes in [
            Vec::new(),
            b"ttcf".to_vec(),
            b"ttcf\0\x01\0\0\0\0\0\x05".to_vec(),
            vec![0, 1, 0, 0, 0, 200, 0, 0, 0, 0, 0, 0],
            b"OTTO\0\x01\0\0\0\0\0\0head\0\0\0\0\0\0\0\x0c\0\0\xff\xff".to_vec(),
        ] {
            assert!(Face::parse(Arc::new(bytes), 0).is_err());
        }
        // Random bytes after a real header.
        let mut seed = 7u64;
        for _ in 0..200 {
            let mut bytes = vec![0, 1, 0, 0, 0, 4, 0, 0, 0, 0, 0, 0];
            for _ in 0..400 {
                seed = seed
                    .wrapping_mul(6364136223846793005)
                    .wrapping_add(1442695040888963407);
                bytes.push((seed >> 33) as u8);
            }
            if let Ok(face) = Face::parse(Arc::new(bytes), 0) {
                let _ = face.gid('a');
                let _ = face.advance(3);
                let _ = face.subset(&[1, 2, 3].into_iter().collect());
            }
        }
        // CFF pieces.
        assert!(cff_index(&[0, 3, 9], 0).is_none());
        assert!(cff_dict(&[255, 1, 2]).is_none());
        assert!(subset_cff_table(&[1, 0, 4, 1], &BTreeSet::new()).is_err());
    }

    #[test]
    fn a_system_glyf_face_is_measured_and_subset() {
        let Some(face) = system("/System/Library/Fonts/Menlo.ttc", 1) else {
            return;
        };
        assert_eq!(face.postscript_name, "Menlo-Bold");
        assert_eq!(face.embedding(), Embedding::Allowed);
        assert!(matches!(face.outlines, Outlines::Glyf { .. }));
        let a = face.gid('a');
        assert!(a > 0 && face.has('Z') && !face.has('\u{E000}'));
        // Monospaced: every letter has the same advance.
        assert_eq!(face.advance(a), face.advance(face.gid('W')));
        assert!(face.fixed_pitch);
        let used: BTreeSet<u16> = "Note Lab é".chars().map(|c| face.gid(c)).collect();
        let file = face.subset(&used).unwrap();
        let back = Face::parse(Arc::new(file.clone()), 0).unwrap();
        assert_eq!(back.glyph_count, face.glyph_count);
        assert_eq!(back.advance(a), face.advance(a));
        for c in "NoteLab".chars() {
            assert_eq!(outline_present(&file, face.gid(c)), Some(true), "{c}");
        }
        assert_eq!(outline_present(&file, face.gid('q')), Some(false));
        // The subset is much smaller than the face, and its checksum holds.
        assert!(file.len() < 120_000, "{}", file.len());
        assert_eq!(checksum(&file), 0xB1B0_AFBA);
    }

    #[test]
    fn composite_glyphs_keep_their_parts() {
        // SF's accented letters are composites of the base letter and the accent.
        let Some(face) = system("/System/Library/Fonts/SFNS.ttf", 0) else {
            return;
        };
        let e_acute = face.gid('é');
        let file = face.subset(&[e_acute].into_iter().collect()).unwrap();
        assert_eq!(outline_present(&file, e_acute), Some(true));
        let glyf = face.table(b"glyf").unwrap();
        let loca = face.table(b"loca").unwrap();
        let Outlines::Glyf { long } = face.outlines else {
            unreachable!()
        };
        let (a, b) = face.glyph_range(loca, long, e_acute).unwrap();
        if i16_at(&glyf[a..b], 0).unwrap() < 0 {
            for part in components(&glyf[a..b]) {
                assert_eq!(outline_present(&file, part), Some(true));
            }
        }
    }

    #[test]
    fn a_cff_face_is_subset_by_emptying_unused_programs() {
        let Some(face) = system("/System/Library/Fonts/Supplemental/STIXTwoMath.otf", 0) else {
            return;
        };
        assert_eq!(face.outlines, Outlines::Cff);
        assert!(!face.cid_keyed);
        let used: BTreeSet<u16> = "∑x²∫".chars().map(|c| face.gid(c)).collect();
        assert!(used.iter().all(|g| *g > 0));
        let file = face.subset(&used).unwrap();
        assert!(file.starts_with(b"OTTO"));
        assert!(file.len() < 600_000, "{}", file.len());
        for g in &used {
            assert_eq!(outline_present(&file, *g), Some(true));
        }
        assert_eq!(outline_present(&file, face.gid('Q')), Some(false));
        let back = Face::parse(Arc::new(file), 0).unwrap();
        assert_eq!(back.gid('∑'), face.gid('∑'));
        assert_eq!(back.glyph_count, face.glyph_count);
    }

    #[test]
    fn collections_pick_the_face_by_index() {
        let Some(regular) = system("/System/Library/Fonts/Menlo.ttc", 0) else {
            return;
        };
        let italic = system("/System/Library/Fonts/Menlo.ttc", 2).unwrap();
        assert_eq!(regular.postscript_name, "Menlo-Regular");
        assert_eq!(italic.postscript_name, "Menlo-Italic");
        assert!(italic.italic_angle < 0.0);
        assert!(Face::parse(regular.data.clone(), 99).is_err());
    }
}
