//! Pure text work for the render slice: `%%comments%%`, status counts,
//! task toggles, a PDF page counter (with a small bounded inflater for
//! compressed object streams) and media durations read from file headers.
//! Every function is bounded by its input and never panics.
use std::ops::Range;

// ---------------------------------------------------------------- comments

/// Byte ranges of `%%comments%%` in `text`, outside fenced and inline code.
/// A comment may span lines; one left open runs to the end of the note.
pub(in crate::desktop) fn comment_ranges(text: &str) -> Vec<Range<usize>> {
    if !text.contains("%%") {
        return Vec::new();
    }
    let b = text.as_bytes();
    let mut out = Vec::new();
    let mut open: Option<usize> = None;
    let mut fence: Option<(u8, usize)> = None;
    let mut line_start = 0;
    while line_start < b.len() {
        let line_end = b[line_start..]
            .iter()
            .position(|&c| c == b'\n')
            .map_or(b.len(), |p| line_start + p);
        let line = &b[line_start..line_end];
        if open.is_none() {
            let indent = line.iter().take_while(|&&c| c == b' ').count();
            let content = &line[indent..];
            let run = |c: u8| content.iter().take_while(|&&x| x == c).count();
            if let Some((mark, count)) = fence {
                if indent < 4 && content.first() == Some(&mark) && run(mark) >= count {
                    fence = None;
                }
                line_start = line_end + 1;
                continue;
            }
            if indent < 4 {
                if let Some(&mark) = content.first().filter(|&&c| c == b'`' || c == b'~') {
                    let count = run(mark);
                    if count >= 3 && (mark == b'~' || !content[count..].contains(&b'`')) {
                        fence = Some((mark, count));
                        line_start = line_end + 1;
                        continue;
                    }
                }
            }
        }
        let mut i = line_start;
        while i < line_end {
            if let Some(start) = open {
                if b[i] == b'%' && b.get(i + 1) == Some(&b'%') {
                    out.push(start..i + 2);
                    open = None;
                    i += 2;
                } else {
                    i += 1;
                }
                continue;
            }
            match b[i] {
                b'`' => {
                    let n = b[i..line_end].iter().take_while(|&&c| c == b'`').count();
                    // The matching run of exactly `n` backticks on this line.
                    let mut j = i + n;
                    let mut close = None;
                    while j < line_end {
                        if b[j] == b'`' {
                            let m = b[j..line_end].iter().take_while(|&&c| c == b'`').count();
                            if m == n {
                                close = Some(j + m);
                                break;
                            }
                            j += m;
                        } else {
                            j += 1;
                        }
                    }
                    i = close.unwrap_or(i + n);
                }
                b'%' if b.get(i + 1) == Some(&b'%') => {
                    open = Some(i);
                    i += 2;
                }
                _ => i += 1,
            }
        }
        line_start = line_end + 1;
    }
    if let Some(start) = open {
        out.push(start..b.len());
    }
    out
}

/// Text with its comments removed, and how to find original positions.
pub(in crate::desktop) struct Stripped {
    pub text: String,
    /// (original start, length) of each removed comment, in order.
    removed: Vec<(usize, usize)>,
}
impl Stripped {
    /// The original byte offset of `at` in the stripped text.
    pub fn original(&self, at: usize) -> usize {
        let mut total = 0;
        for &(start, len) in &self.removed {
            if start <= at + total {
                total += len;
            } else {
                break;
            }
        }
        at + total
    }
}
/// `text` without its comments, or `None` when it has none.
pub(in crate::desktop) fn strip_comments(text: &str) -> Option<Stripped> {
    let ranges = comment_ranges(text);
    if ranges.is_empty() {
        return None;
    }
    let mut out = String::with_capacity(text.len());
    let mut at = 0;
    let mut removed = Vec::with_capacity(ranges.len());
    for r in ranges {
        out.push_str(&text[at..r.start]);
        removed.push((r.start, r.end - r.start));
        at = r.end;
    }
    out.push_str(&text[at..]);
    Some(Stripped { text: out, removed })
}

/// Recolour the parts of a laid-out note that are comments (the Write view
/// dims them). The job's text must be `text`.
pub(in crate::desktop) fn dim_comments(
    job: &mut eframe::egui::text::LayoutJob,
    text: &str,
    color: eframe::egui::Color32,
) {
    if job.text.len() != text.len() {
        return;
    }
    let ranges = comment_ranges(text);
    if ranges.is_empty() {
        return;
    }
    let mut out = Vec::with_capacity(job.sections.len() + 2 * ranges.len());
    let mut r = 0;
    for section in job.sections.drain(..) {
        let (mut at, end) = (section.byte_range.start, section.byte_range.end);
        if at == end {
            out.push(section);
            continue;
        }
        while at < end {
            while r < ranges.len() && ranges[r].end <= at {
                r += 1;
            }
            let (next, inside) = match ranges.get(r) {
                Some(m) if m.start <= at => (m.end.min(end), true),
                Some(m) => (m.start.min(end), false),
                None => (end, false),
            };
            let mut piece = section.clone();
            piece.byte_range = at..next;
            if inside {
                piece.format.color = color;
                piece.format.italics = true;
            }
            out.push(piece);
            at = next;
        }
    }
    job.sections = out;
}

// ---------------------------------------------------------------- counts

/// Words and characters, as the status bar shows them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(in crate::desktop) struct Counts {
    pub words: usize,
    pub chars: usize,
}
pub(in crate::desktop) fn counts(text: &str) -> Counts {
    Counts {
        words: text.split_whitespace().count(),
        chars: text.chars().count(),
    }
}
/// The counts of the characters `start..end` (character offsets) of `text`.
pub(in crate::desktop) fn selection_counts(text: &str, start: usize, end: usize) -> Counts {
    let (start, end) = (start.min(end), start.max(end));
    let mut bytes = text.char_indices().map(|(b, _)| b).chain([text.len()]);
    let from = bytes.nth(start).unwrap_or(text.len());
    let to = if end > start {
        bytes.nth(end - start - 1).unwrap_or(text.len())
    } else {
        from
    };
    counts(&text[from..to.max(from)])
}

// ---------------------------------------------------------------- tasks

/// `text` with the task box at `offset` (its `[`) switched, when that box
/// is still there and still in the state the reader showed.
pub(in crate::desktop) fn toggle_task(text: &str, offset: usize, was: bool) -> Option<String> {
    let mark = text.get(offset..offset + 3)?;
    let checked = match mark {
        "[ ]" => false,
        "[x]" | "[X]" => true,
        _ => return None,
    };
    if checked != was {
        return None;
    }
    let mut out = String::with_capacity(text.len());
    out.push_str(&text[..offset + 1]);
    out.push(if was { ' ' } else { 'x' });
    out.push_str(&text[offset + 2..]);
    Some(out)
}

// ---------------------------------------------------------------- inflate

/// Decompressed bytes kept from one stream, at most.
const MAX_INFLATE: usize = 8 * 1024 * 1024;

struct Bits<'a> {
    data: &'a [u8],
    pos: usize,
    bit: u32,
    count: u32,
}
impl Bits<'_> {
    fn need(&mut self, n: u32) -> Option<()> {
        while self.count < n {
            let byte = *self.data.get(self.pos)?;
            self.pos += 1;
            self.bit |= u32::from(byte) << self.count;
            self.count += 8;
        }
        Some(())
    }
    fn take(&mut self, n: u32) -> Option<u32> {
        if n == 0 {
            return Some(0);
        }
        self.need(n)?;
        let v = self.bit & ((1u32 << n) - 1);
        self.bit >>= n;
        self.count -= n;
        Some(v)
    }
}
/// A canonical Huffman code: counts per length and symbols in order.
struct Huffman {
    counts: [u16; 16],
    symbols: Vec<u16>,
}
impl Huffman {
    fn new(lengths: &[u8]) -> Option<Self> {
        let mut counts = [0u16; 16];
        for &l in lengths {
            counts[usize::from(l)] += 1;
        }
        counts[0] = 0;
        let mut offsets = [0u16; 16];
        for i in 1..16 {
            offsets[i] = offsets[i - 1] + counts[i - 1];
        }
        let mut symbols = vec![0u16; lengths.len()];
        for (sym, &l) in lengths.iter().enumerate() {
            if l != 0 {
                let slot = usize::from(offsets[usize::from(l)]);
                *symbols.get_mut(slot)? = sym as u16;
                offsets[usize::from(l)] += 1;
            }
        }
        Some(Self { counts, symbols })
    }
    fn decode(&self, bits: &mut Bits<'_>) -> Option<u16> {
        let (mut code, mut first, mut index) = (0i32, 0i32, 0i32);
        for len in 1..16 {
            code |= bits.take(1)? as i32;
            let count = i32::from(self.counts[len]);
            if code - count < first {
                return self.symbols.get((index + code - first) as usize).copied();
            }
            index += count;
            first += count;
            first <<= 1;
            code <<= 1;
        }
        None
    }
}
const LEN_BASE: [u16; 29] = [
    3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115, 131,
    163, 195, 227, 258,
];
const LEN_EXTRA: [u8; 29] = [
    0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0,
];
const DIST_BASE: [u16; 30] = [
    1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537,
    2049, 3073, 4097, 6145, 8193, 12289, 16385, 24577,
];
const DIST_EXTRA: [u8; 30] = [
    0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12, 13,
    13,
];

/// Inflate a zlib (or raw deflate) stream, keeping at most `MAX_INFLATE`
/// bytes. What was decoded before an error is returned.
pub(in crate::desktop) fn inflate(data: &[u8]) -> Vec<u8> {
    let raw = match data {
        [cmf, flg, rest @ ..]
            if cmf & 0x0F == 8 && (u16::from(*cmf) << 8 | u16::from(*flg)) % 31 == 0 =>
        {
            rest
        }
        _ => data,
    };
    let mut out = Vec::new();
    let _ = inflate_raw(raw, &mut out);
    out
}
fn inflate_raw(data: &[u8], out: &mut Vec<u8>) -> Option<()> {
    let mut bits = Bits {
        data,
        pos: 0,
        bit: 0,
        count: 0,
    };
    loop {
        let last = bits.take(1)?;
        match bits.take(2)? {
            0 => {
                bits.bit = 0;
                bits.count = 0;
                let len = u16::from_le_bytes([*data.get(bits.pos)?, *data.get(bits.pos + 1)?]);
                bits.pos += 4;
                let chunk = data.get(bits.pos..bits.pos + usize::from(len))?;
                out.extend_from_slice(chunk);
                bits.pos += usize::from(len);
            }
            kind @ (1 | 2) => {
                let (lit, dist) = if kind == 1 {
                    let mut l = [0u8; 288];
                    l[..144].fill(8);
                    l[144..256].fill(9);
                    l[256..280].fill(7);
                    l[280..].fill(8);
                    (Huffman::new(&l)?, Huffman::new(&[5u8; 30])?)
                } else {
                    let hlit = bits.take(5)? as usize + 257;
                    let hdist = bits.take(5)? as usize + 1;
                    let hclen = bits.take(4)? as usize + 4;
                    const ORDER: [usize; 19] = [
                        16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15,
                    ];
                    let mut cl = [0u8; 19];
                    for &o in ORDER.iter().take(hclen) {
                        cl[o] = bits.take(3)? as u8;
                    }
                    let clh = Huffman::new(&cl)?;
                    let mut lengths = vec![0u8; hlit + hdist];
                    let mut i = 0;
                    while i < lengths.len() {
                        let sym = clh.decode(&mut bits)?;
                        let (value, repeat) = match sym {
                            0..=15 => (sym as u8, 1),
                            16 => (*lengths.get(i.checked_sub(1)?)?, 3 + bits.take(2)? as usize),
                            17 => (0, 3 + bits.take(3)? as usize),
                            _ => (0, 11 + bits.take(7)? as usize),
                        };
                        for _ in 0..repeat {
                            *lengths.get_mut(i)? = value;
                            i += 1;
                        }
                    }
                    (
                        Huffman::new(&lengths[..hlit])?,
                        Huffman::new(&lengths[hlit..])?,
                    )
                };
                loop {
                    let sym = lit.decode(&mut bits)?;
                    if sym < 256 {
                        out.push(sym as u8);
                    } else if sym == 256 {
                        break;
                    } else {
                        let i = usize::from(sym - 257);
                        let len = usize::from(*LEN_BASE.get(i)?)
                            + bits.take(u32::from(LEN_EXTRA[i]))? as usize;
                        let d = usize::from(dist.decode(&mut bits)?);
                        let back = usize::from(*DIST_BASE.get(d)?)
                            + bits.take(u32::from(DIST_EXTRA[d]))? as usize;
                        let from = out.len().checked_sub(back)?;
                        for k in 0..len {
                            out.push(out[from + k]);
                        }
                    }
                    if out.len() > MAX_INFLATE {
                        out.truncate(MAX_INFLATE);
                        return None;
                    }
                }
            }
            _ => return None,
        }
        if out.len() > MAX_INFLATE {
            out.truncate(MAX_INFLATE);
            return None;
        }
        if last == 1 {
            return Some(());
        }
    }
}

// ---------------------------------------------------------------- PDF

/// PDF bytes read for counting pages, at most.
pub(in crate::desktop) const PDF_BYTES: u64 = 48 * 1024 * 1024;
/// Compressed object streams opened, at most.
const MAX_OBJECT_STREAMS: usize = 64;

fn find(hay: &[u8], needle: &[u8], from: usize) -> Option<usize> {
    if from >= hay.len() || needle.is_empty() {
        return None;
    }
    hay[from..]
        .windows(needle.len())
        .position(|w| w == needle)
        .map(|p| from + p)
}
fn skip_space(b: &[u8], mut i: usize) -> usize {
    while i < b.len() && matches!(b[i], b' ' | b'\t' | b'\r' | b'\n' | b'\x0c' | b'\0') {
        i += 1;
    }
    i
}
fn number_at(b: &[u8], i: usize) -> Option<u32> {
    let i = skip_space(b, i);
    let digits = b[i..]
        .iter()
        .take(9)
        .take_while(|c| c.is_ascii_digit())
        .count();
    if digits == 0 {
        return None;
    }
    std::str::from_utf8(&b[i..i + digits]).ok()?.parse().ok()
}
/// The largest page count of a `/Type /Pages` node in `b`, and the number
/// of `/Type /Page` leaves seen.
fn scan_pages(b: &[u8]) -> (Option<u32>, u32) {
    let (mut best, mut leaves) = (None::<u32>, 0u32);
    let mut at = 0;
    let mut seen = 0;
    while let Some(i) = find(b, b"/Type", at) {
        seen += 1;
        if seen > 200_000 {
            break;
        }
        let j = skip_space(b, i + 5);
        at = i + 5;
        if b.get(j..j + 6) != Some(b"/Pages") {
            if b.get(j..j + 5) == Some(b"/Page")
                && !b.get(j + 5).is_some_and(|c| c.is_ascii_alphanumeric())
            {
                leaves = leaves.saturating_add(1);
            }
            continue;
        }
        // `/Count` in the same dictionary: look a little around it.
        let lo = i.saturating_sub(2048);
        let hi = (i + 2048).min(b.len());
        let window = &b[lo..hi];
        let dict_start = window[..i - lo]
            .windows(2)
            .rposition(|w| w == b"<<")
            .map_or(0, |p| p);
        let mut k = dict_start;
        while let Some(c) = find(window, b"/Count", k) {
            if let Some(n) = number_at(window, c + 6) {
                best = Some(best.map_or(n, |m| m.max(n)));
                break;
            }
            k = c + 6;
        }
    }
    (best, leaves)
}
/// The page count of a PDF: from its page tree, looking inside compressed
/// object streams when the tree is not written in the open.
pub(in crate::desktop) fn pdf_pages(b: &[u8]) -> Option<u32> {
    if find(&b[..b.len().min(1024)], b"%PDF-", 0).is_none() {
        return None;
    }
    let (best, leaves) = scan_pages(b);
    if let Some(n) = best.filter(|&n| n > 0) {
        return Some(n);
    }
    let (mut best_c, mut leaves_c) = (None::<u32>, 0u32);
    let mut at = 0;
    let mut opened = 0;
    while let Some(i) = find(b, b"/ObjStm", at) {
        at = i + 7;
        if opened >= MAX_OBJECT_STREAMS {
            break;
        }
        let Some(s) = find(b, b"stream", i) else {
            break;
        };
        // The dictionary must say FlateDecode.
        let dict = &b[i.saturating_sub(512)..s];
        if find(dict, b"/FlateDecode", 0).is_none() {
            continue;
        }
        let mut start = s + 6;
        if b.get(start) == Some(&b'\r') {
            start += 1;
        }
        if b.get(start) == Some(&b'\n') {
            start += 1;
        }
        let end = find(b, b"endstream", start).unwrap_or(b.len());
        opened += 1;
        let data = inflate(&b[start..end]);
        let (n, l) = scan_pages(&data);
        if let Some(n) = n {
            best_c = Some(best_c.map_or(n, |m| m.max(n)));
        }
        leaves_c = leaves_c.saturating_add(l);
    }
    best_c
        .filter(|&n| n > 0)
        .or_else(|| Some(leaves + leaves_c).filter(|&n| n > 0))
}

// ---------------------------------------------------------------- media

/// Bytes read from a media file's start (and end, for Ogg), at most.
const MEDIA_HEAD: usize = 256 * 1024;

fn u32le(b: &[u8], i: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(i..i + 4)?.try_into().ok()?))
}
fn u32be(b: &[u8], i: usize) -> Option<u32> {
    Some(u32::from_be_bytes(b.get(i..i + 4)?.try_into().ok()?))
}
fn u64be(b: &[u8], i: usize) -> Option<u64> {
    Some(u64::from_be_bytes(b.get(i..i + 8)?.try_into().ok()?))
}

fn wav(b: &[u8]) -> Option<f64> {
    if b.get(..4)? != b"RIFF" || b.get(8..12)? != b"WAVE" {
        return None;
    }
    let mut i = 12;
    let mut rate = None;
    for _ in 0..64 {
        let id = b.get(i..i + 4)?;
        let size = u32le(b, i + 4)? as usize;
        if id == b"fmt " {
            rate = Some(u32le(b, i + 16)?);
        } else if id == b"data" {
            let rate = rate.filter(|&r| r > 0)?;
            return Some(size as f64 / f64::from(rate));
        }
        i = i.checked_add(8 + size + (size & 1))?;
    }
    None
}
fn flac(b: &[u8]) -> Option<f64> {
    if b.get(..4)? != b"fLaC" || b.get(4)? & 0x7F != 0 {
        return None;
    }
    let s = b.get(8..8 + 34)?;
    let rate = (u32::from(s[10]) << 12) | (u32::from(s[11]) << 4) | (u32::from(s[12]) >> 4);
    let total = (u64::from(s[13] & 0x0F) << 32)
        | (u64::from(s[14]) << 24)
        | (u64::from(s[15]) << 16)
        | (u64::from(s[16]) << 8)
        | u64::from(s[17]);
    (rate > 0 && total > 0).then(|| total as f64 / f64::from(rate))
}
fn mp3(b: &[u8], file_len: u64) -> Option<f64> {
    let mut i = 0usize;
    if b.get(..3) == Some(b"ID3") {
        let s = b.get(6..10)?;
        let size = (usize::from(s[0] & 0x7F) << 21)
            | (usize::from(s[1] & 0x7F) << 14)
            | (usize::from(s[2] & 0x7F) << 7)
            | usize::from(s[3] & 0x7F);
        i = 10 + size;
    }
    // The first frame header.
    let limit = b.len().min(i + 64 * 1024);
    while i + 4 <= limit && !(b[i] == 0xFF && b[i + 1] & 0xE0 == 0xE0) {
        i += 1;
    }
    let h = b.get(i..i + 4)?;
    let version = (h[1] >> 3) & 3; // 3 = MPEG-1, 2 = MPEG-2, 0 = MPEG-2.5
    let layer = (h[1] >> 1) & 3; // 1 = layer III
    if version == 1 || layer != 1 {
        return None;
    }
    let bitrate_index = usize::from(h[2] >> 4);
    let rate_index = usize::from((h[2] >> 2) & 3);
    const V1: [u32; 16] = [
        0, 32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320, 0,
    ];
    const V2: [u32; 16] = [
        0, 8, 16, 24, 32, 40, 48, 56, 64, 80, 96, 112, 128, 144, 160, 0,
    ];
    let rates: [u32; 3] = match version {
        3 => [44100, 48000, 32000],
        2 => [22050, 24000, 16000],
        _ => [11025, 12000, 8000],
    };
    let rate = *rates.get(rate_index)?;
    let samples = if version == 3 { 1152.0 } else { 576.0 };
    let mono = h[3] >> 6 == 3;
    let side = match (version == 3, mono) {
        (true, false) => 32,
        (true, true) => 17,
        (false, false) => 17,
        (false, true) => 9,
    };
    // A Xing or Info header names the frame count (variable bit rate).
    let x = i + 4 + side;
    if matches!(b.get(x..x + 4), Some(b"Xing") | Some(b"Info")) {
        let flags = u32be(b, x + 4)?;
        if flags & 1 == 1 {
            let frames = u32be(b, x + 8)?;
            return Some(f64::from(frames) * samples / f64::from(rate));
        }
    }
    let kbps = if version == 3 { V1 } else { V2 }[bitrate_index];
    (kbps > 0)
        .then(|| (file_len.saturating_sub(i as u64)) as f64 * 8.0 / (f64::from(kbps) * 1000.0))
}
fn mvhd(b: &[u8]) -> Option<f64> {
    let i = find(b, b"mvhd", 0)? + 4;
    let version = *b.get(i)?;
    let (scale, duration) = if version == 1 {
        (u32be(b, i + 20)?, u64be(b, i + 24)?)
    } else {
        (u32be(b, i + 12)?, u64::from(u32be(b, i + 16)?))
    };
    (scale > 0).then(|| duration as f64 / f64::from(scale))
}
fn mp4(file: &mut std::fs::File, len: u64) -> Option<f64> {
    use std::io::{Read, Seek, SeekFrom};
    let mut at = 0u64;
    for _ in 0..64 {
        file.seek(SeekFrom::Start(at)).ok()?;
        let mut head = [0u8; 16];
        file.read_exact(&mut head[..8]).ok()?;
        let mut size = u64::from(u32::from_be_bytes(head[..4].try_into().ok()?));
        let kind = [head[4], head[5], head[6], head[7]];
        let mut header = 8;
        if size == 1 {
            file.read_exact(&mut head[8..16]).ok()?;
            size = u64::from_be_bytes(head[8..16].try_into().ok()?);
            header = 16;
        } else if size == 0 {
            size = len - at;
        }
        if size < header {
            return None;
        }
        if &kind == b"moov" {
            let mut moov = Vec::new();
            file.take((size - header).min(4 * 1024 * 1024))
                .read_to_end(&mut moov)
                .ok()?;
            return mvhd(&moov);
        }
        at = at.checked_add(size)?;
        if at >= len {
            return None;
        }
    }
    None
}
fn ebml(b: &[u8]) -> Option<f64> {
    if b.get(..4)? != [0x1A, 0x45, 0xDF, 0xA3] {
        return None;
    }
    let scale = find(b, &[0x2A, 0xD7, 0xB1], 0)
        .and_then(|i| {
            let size = usize::from(*b.get(i + 3)? & 0x0F);
            (1..=8).contains(&size).then(|| {
                b.get(i + 4..i + 4 + size)
                    .map(|v| v.iter().fold(0u64, |acc, &x| acc << 8 | u64::from(x)))
            })?
        })
        .unwrap_or(1_000_000);
    let i = find(b, &[0x44, 0x89], 0)?;
    let value = match *b.get(i + 2)? {
        0x84 => f64::from(f32::from_be_bytes(b.get(i + 3..i + 7)?.try_into().ok()?)),
        0x88 => f64::from_be_bytes(b.get(i + 3..i + 11)?.try_into().ok()?),
        _ => return None,
    };
    let seconds = value * scale as f64 / 1e9;
    (seconds.is_finite() && seconds > 0.0).then_some(seconds)
}
fn ogg(head: &[u8], tail: &[u8]) -> Option<f64> {
    if head.get(..4)? != b"OggS" {
        return None;
    }
    let rate = if let Some(v) = find(head, b"\x01vorbis", 0) {
        f64::from(u32le(head, v + 12)?)
    } else if find(head, b"OpusHead", 0).is_some() {
        48_000.0
    } else {
        return None;
    };
    let last = tail.windows(4).rposition(|w| w == b"OggS")?;
    let granule = u64::from_le_bytes(tail.get(last + 6..last + 14)?.try_into().ok()?);
    (rate > 0.0 && granule > 0 && granule < u64::MAX / 2).then(|| granule as f64 / rate)
}

/// A sound or video file's length in seconds, when its header says so
/// cheaply (WAV, FLAC, MP3, MP4/M4A/MOV, WebM/MKV, Ogg).
pub(in crate::desktop) fn media_duration(path: &std::path::Path) -> Option<f64> {
    use std::io::{Read, Seek, SeekFrom};
    let mut file = std::fs::File::open(path).ok()?;
    let len = file.metadata().ok()?.len();
    let mut head = Vec::new();
    (&mut file)
        .take(MEDIA_HEAD as u64)
        .read_to_end(&mut head)
        .ok()?;
    if head.get(4..8) == Some(b"ftyp") {
        return mp4(&mut file, len);
    }
    if head.starts_with(b"OggS") {
        let from = len.saturating_sub(64 * 1024);
        file.seek(SeekFrom::Start(from)).ok()?;
        let mut tail = Vec::new();
        file.take(64 * 1024).read_to_end(&mut tail).ok()?;
        return ogg(&head, &tail);
    }
    wav(&head)
        .or_else(|| flac(&head))
        .or_else(|| ebml(&head))
        .or_else(|| mp3(&head, len))
        .filter(|s| s.is_finite() && *s >= 0.0 && *s < 1e7)
}
/// `1:05`, `1:02:03`.
pub(in crate::desktop) fn clock(seconds: f64) -> String {
    let total = seconds.round().max(0.0) as u64;
    let (h, m, s) = (total / 3600, total / 60 % 60, total % 60);
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m}:{s:02}")
    }
}

#[cfg(test)]
pub(in crate::desktop) mod fixtures {
    /// A minimal WAV header: `seconds` of 8 kHz mono 8-bit silence.
    pub fn wav(seconds: u32) -> Vec<u8> {
        let data = 8000 * seconds;
        let mut b = Vec::new();
        b.extend_from_slice(b"RIFF");
        b.extend_from_slice(&(36 + data).to_le_bytes());
        b.extend_from_slice(b"WAVEfmt ");
        b.extend_from_slice(&16u32.to_le_bytes());
        b.extend_from_slice(&1u16.to_le_bytes());
        b.extend_from_slice(&1u16.to_le_bytes());
        b.extend_from_slice(&8000u32.to_le_bytes());
        b.extend_from_slice(&8000u32.to_le_bytes());
        b.extend_from_slice(&1u16.to_le_bytes());
        b.extend_from_slice(&8u16.to_le_bytes());
        b.extend_from_slice(b"data");
        b.extend_from_slice(&data.to_le_bytes());
        b.resize(b.len() + data as usize, 128);
        b
    }
}
