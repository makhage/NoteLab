//! Packet diagrams (mm-structure slice): `packet` and `packet-beta`, with
//! fields as bit ranges (`0-15: "Source Port"`), single bits (`106: "URG"`)
//! and widths that follow on from the field before (`+16: "Length"`), an
//! optional `title`, and the `packet` settings `bitsPerRow`, `showBits` and
//! `bitOrder` from front matter or an `%%{init}%%` directive.
//!
//! Drawn as the classic field grid: a bit ruler over the rows, each row's
//! first bit in a gutter on the left, and each field as a box across its
//! bits with its label and bit range. A field that fills three rows or
//! more is drawn as one band that says how many rows it stands for, so a
//! long payload never makes the drawing tall.
use super::egui::{pos2, Rect};
use super::{
    clean_label, fail, quote, ParseError, Placed, PlacedShape, PlacedText, ShapeKind, Tone, Vec2,
    MAX_ITEMS,
};

const MARGIN: f32 = 14.0;
/// The highest bit a field may name.
const MAX_BIT: u64 = 1 << 32;
/// Rows drawn at most (long fields are folded first).
const MAX_SLOTS: usize = 600;

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Field {
    pub start: u64,
    pub end: u64,
    pub label: String,
}
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Packet {
    pub title: Option<String>,
    pub fields: Vec<Field>,
    pub bits_per_row: u64,
    pub show_bits: bool,
    /// `bitOrder: descending`: each row runs from its highest bit.
    pub descending: bool,
    pub look: Look,
}
type Rgb = [u8; 3];
/// The other `packet` settings (`rowHeight`, `bitWidth`, `paddingX`,
/// `paddingY`) and the `themeVariables.packet` colours and sizes; `None`
/// keeps Note Lab's own.
#[derive(Clone, Debug, PartialEq, Default)]
pub(crate) struct Look {
    pub row_height: Option<f32>,
    pub bit_width: Option<f32>,
    pub padding: Option<Vec2>,
    /// Bit numbers (`startByteColor`, `endByteColor`).
    pub byte_color: Option<Rgb>,
    pub label_color: Option<Rgb>,
    pub title_color: Option<Rgb>,
    pub stroke_color: Option<Rgb>,
    pub stroke_width: Option<f32>,
    pub fill_color: Option<Rgb>,
    /// Sizes as multiples of Note Lab's own (`byteFontSize`,
    /// `labelFontSize`, `titleFontSize`).
    pub byte_size: Option<f32>,
    pub label_size: Option<f32>,
    pub title_size: Option<f32>,
}
fn look(cfg: &super::config::Config) -> Look {
    let n = |k: &str| cfg.number(&[k]).filter(|v| *v >= 0.0);
    let c = |k: &str| {
        cfg.get(&format!("themeVariables.packet.{k}"))
            .and_then(super::parse_color)
    };
    let t = |k: &str| n(&format!("themeVariables.packet.{k}"));
    let mut l = Look {
        row_height: n("packet.rowHeight").map(|v| v.clamp(14.0, 200.0)),
        bit_width: n("packet.bitWidth").map(|v| v.clamp(4.0, 80.0)),
        byte_color: c("startByteColor").or(c("endByteColor")),
        label_color: c("labelColor"),
        title_color: c("titleColor"),
        stroke_color: c("blockStrokeColor"),
        stroke_width: t("blockStrokeWidth").map(|v| v.clamp(0.0, 8.0)),
        fill_color: c("blockFillColor"),
        byte_size: t("byteFontSize").map(|v| (v / 10.0).clamp(0.5, 3.0)),
        label_size: t("labelFontSize").map(|v| (v / 12.0).clamp(0.5, 3.0)),
        title_size: t("titleFontSize").map(|v| (v / 14.0).clamp(0.5, 3.0)),
        ..Look::default()
    };
    let (px, py) = (n("packet.paddingX"), n("packet.paddingY"));
    if px.is_some() || py.is_some() {
        l.padding = Some(Vec2::new(
            px.unwrap_or(0.0).min(20.0),
            py.unwrap_or(0.0).min(40.0),
        ));
    }
    l
}
impl Packet {
    pub(crate) fn summary(&self) -> String {
        let bits = self.fields.last().map_or(0, |f| f.end + 1);
        format!(
            "Packet diagram with {} {} over {bits} {}",
            self.fields.len(),
            if self.fields.len() == 1 {
                "field"
            } else {
                "fields"
            },
            if bits == 1 { "bit" } else { "bits" }
        )
    }
}

/// A setting from the front matter (`key: value`, at any depth) or from an
/// `%%{init: …}%%` directive (`"key": value`), as plain text. Only these
/// two places are read; nothing is evaluated.
pub(crate) fn setting(source: &str, key: &str) -> Option<String> {
    let mut lines = source.lines().take(400);
    let mut in_front = false;
    let mut first = true;
    let clean = |v: &str| {
        v.trim()
            .trim_end_matches(',')
            .trim()
            .trim_matches(|c| c == '"' || c == '\'')
            .trim()
            .to_owned()
    };
    for line in lines.by_ref() {
        let t = line.trim();
        if first && t.is_empty() {
            continue;
        }
        if first {
            first = false;
            if t == "---" {
                in_front = true;
                continue;
            }
        }
        if in_front {
            if t == "---" {
                in_front = false;
                continue;
            }
            if let Some(v) = t
                .strip_prefix(key)
                .and_then(|r| r.trim_start().strip_prefix(':'))
            {
                return Some(clean(v));
            }
            continue;
        }
        if t.starts_with("%%{") {
            let quoted = [format!("\"{key}\""), format!("'{key}'"), key.to_owned()];
            for q in &quoted {
                if let Some(i) = t.find(q.as_str()) {
                    let rest = t[i + q.len()..].trim_start();
                    if let Some(v) = rest.strip_prefix(':') {
                        let end = v.find(['}', ',']).unwrap_or(v.len());
                        return Some(clean(&v[..end]));
                    }
                }
            }
        }
    }
    None
}

fn bit(text: &str, no: usize) -> Result<u64, ParseError> {
    let t = text.trim();
    match t.parse::<u64>() {
        Ok(v) if v < MAX_BIT => Ok(v),
        Ok(_) => fail(
            no,
            format!("`{}` is past the last bit Note Lab draws", quote(t)),
        ),
        Err(_) => fail(no, format!("`{}` is not a bit number", quote(t))),
    }
}

pub(crate) fn parse(source: &str, lines: &[(usize, &str)]) -> Result<Packet, ParseError> {
    // The settings reader first; a key anywhere in the front matter or a
    // directive as well (as older notes write it).
    let read = |key: &str| {
        super::reading_config(|c| c.get(&format!("packet.{key}")).map(str::to_owned))
            .or_else(|| setting(source, key))
    };
    let bits_per_row = read("bitsPerRow")
        .and_then(|v| v.trim().parse::<f64>().ok())
        .filter(|v| v.is_finite())
        .map_or(32, |v| v as u64)
        .clamp(1, 128);
    let show_bits = read("showBits").is_none_or(|v| v.trim() != "false");
    let descending = read("bitOrder").is_some_and(|v| v.trim() == "descending");
    let mut p = Packet {
        title: None,
        fields: Vec::new(),
        bits_per_row,
        show_bits,
        descending,
        look: super::reading_config(look),
    };
    let mut next: u64 = 0;
    for &(no, line) in lines {
        let t = line.trim();
        if t.is_empty() || t.starts_with("%%") {
            continue;
        }
        if let Some(rest) = t.strip_prefix("title") {
            if rest.is_empty() || rest.starts_with(char::is_whitespace) {
                let title = clean_label(rest);
                if !title.trim().is_empty() {
                    p.title = Some(title);
                }
                continue;
            }
        }
        let Some((range, label)) = t.split_once(':') else {
            return fail(
                no,
                format!(
                    "`{}` is not a field; write `start-end: \"Label\"` or `+bits: \"Label\"`",
                    quote(t)
                ),
            );
        };
        let range = range.trim();
        let (start, end) = if let Some(width) = range.strip_prefix('+') {
            let w = bit(width, no)?;
            if w == 0 {
                return fail(no, "a field is at least one bit wide");
            }
            (next, next.saturating_add(w - 1))
        } else if let Some((a, b)) = range.split_once('-') {
            (bit(a, no)?, bit(b, no)?)
        } else {
            let a = bit(range, no)?;
            (a, a)
        };
        if end < start {
            return fail(
                no,
                format!("this field ends at bit {end}, before it starts at bit {start}"),
            );
        }
        if end >= MAX_BIT {
            return fail(no, "this field goes past the last bit Note Lab draws");
        }
        if start != next {
            return fail(
                no,
                if start > next {
                    format!(
                        "this field starts at bit {start}, but the one before it ended at bit {}; \
                         fields follow on without gaps",
                        next as i64 - 1
                    )
                } else {
                    format!("this field starts at bit {start}, inside the field before it (the next free bit is {next})")
                },
            );
        }
        if p.fields.len() >= MAX_ITEMS {
            break;
        }
        p.fields.push(Field {
            start,
            end,
            label: clean_label(label),
        });
        next = end + 1;
    }
    // A front matter title drawn here when the theme styles titles.
    if p.title.is_none() && (p.look.title_color.is_some() || p.look.title_size.is_some()) {
        p.title = super::read_source(source).title;
    }
    Ok(p)
}

/// One drawn row: logical rows `from..=to` (more than one for a folded
/// run of full rows).
#[derive(Clone, Copy, Debug)]
struct Slot {
    from: u64,
    to: u64,
}

/// Fit a label into `width`: as it is, wrapped on two lines, smaller, or
/// cut short with an ellipsis. Gives the text and its size.
fn fit_label(text: &str, width: f32, measure: &dyn Fn(&str) -> Vec2) -> (String, f32) {
    let w = measure(text).x;
    if w <= width {
        return (text.to_owned(), 1.0);
    }
    let words = text.split_whitespace().count();
    if words > 1 {
        let per = (text.chars().count() / 2 + 1).max(4);
        let wrapped = super::wrap(text, per);
        if wrapped.lines().count() <= 2 && measure(&wrapped).x <= width {
            return (wrapped, 1.0);
        }
        let k = width / measure(&wrapped).x.max(1.0);
        if wrapped.lines().count() <= 2 && k >= 0.72 {
            return (wrapped, k.min(1.0));
        }
    }
    let k = width / w.max(1.0);
    if k >= 0.62 {
        return (text.to_owned(), k);
    }
    let mut cut: String = String::new();
    for c in text.chars() {
        let mut next = cut.clone();
        next.push(c);
        next.push('…');
        if measure(&next).x * 0.62 > width {
            break;
        }
        cut.push(c);
    }
    if cut.is_empty() {
        return (String::new(), 0.62);
    }
    cut.push('…');
    (cut, 0.62)
}

pub(crate) fn layout(p: &Packet, measure: &dyn Fn(&str) -> Vec2) -> Placed {
    let mut placed = Placed::default();
    let n = p.bits_per_row.max(1);
    let l = &p.look;
    let bit_w = l
        .bit_width
        .unwrap_or_else(|| (704.0 / n as f32).clamp(14.0, 44.0));
    let pad = l.padding.unwrap_or(Vec2::ZERO);
    let row_h = l.row_height.unwrap_or(46.0);
    // From one row to the next.
    let pitch = row_h + pad.y;
    let byte_k = 0.62 * l.byte_size.unwrap_or(1.0);
    let label_k = l.label_size.unwrap_or(1.0);
    let byte_tone = l.byte_color.map_or(Tone::Muted, rgb);
    let label_tone = l.label_color.map_or(Tone::Ink, rgb);
    let ruler_h = if p.show_bits { 22.0 } else { 0.0 };
    // Rows to draw: each field's partial first and last rows, and its full
    // rows (folded into one when there are three or more).
    let mut slots: Vec<Slot> = Vec::new();
    let push = |slots: &mut Vec<Slot>, s: Slot| {
        if slots.len() >= MAX_SLOTS {
            return;
        }
        if slots.last().is_some_and(|l| l.to >= s.from) {
            return;
        }
        slots.push(s);
    };
    for f in &p.fields {
        let (r0, r1) = (f.start / n, f.end / n);
        // The field's full rows.
        let f0 = if f.start % n == 0 { r0 } else { r0 + 1 };
        let f1 = if (f.end + 1) % n == 0 {
            r1
        } else {
            r1.saturating_sub(1)
        };
        match (f0, f1) {
            (a, b) if b >= a && b - a + 1 >= 3 => {
                if r0 < a {
                    push(&mut slots, Slot { from: r0, to: r0 });
                }
                push(&mut slots, Slot { from: a, to: b });
                if r1 > b {
                    push(&mut slots, Slot { from: r1, to: r1 });
                }
            }
            _ => {
                let mut r = r0;
                while r <= r1 && slots.len() < MAX_SLOTS {
                    push(&mut slots, Slot { from: r, to: r });
                    r += 1;
                }
            }
        }
    }
    let gutter_text: Vec<String> = slots.iter().map(|s| (s.from * n).to_string()).collect();
    let gutter = gutter_text
        .iter()
        .map(|t| measure(t).x * 0.75)
        .fold(0.0, f32::max)
        + 14.0;
    let x0 = MARGIN + gutter;
    let y0 = MARGIN + ruler_h;
    let width = n as f32 * bit_w;
    // The ruler: each bit's number over its column, with ticks.
    if p.show_bits {
        let widest = measure(&(n - 1).to_string()).x * byte_k + 3.0;
        let step = if bit_w >= widest {
            1
        } else if bit_w * 2.0 >= widest {
            2
        } else {
            4
        };
        for b in 0..n {
            let col = if p.descending { n - 1 - b } else { b };
            let cx = x0 + (col as f32 + 0.5) * bit_w;
            if b % step == 0 || b == n - 1 {
                let mut t = PlacedText::new(b.to_string(), pos2(cx, MARGIN + 7.0))
                    .size(byte_k)
                    .color(byte_tone);
                // An author's colour on the page: drawn on a ground, so on
                // screen it is shifted until it reads (exports keep it).
                t.ground = l.byte_color.is_some();
                placed.texts.push(t);
            }
        }
        for b in 0..=n {
            let x = x0 + b as f32 * bit_w;
            let edge = if p.descending { n - b } else { b };
            let tall = edge % 8 == 0;
            placed.shapes.push(
                PlacedShape::new(ShapeKind::Polyline(vec![
                    pos2(x, y0 - if tall { 6.0 } else { 3.5 }),
                    pos2(x, y0 - 1.0),
                ]))
                .stroke(Tone::Quiet, 1.0),
            );
        }
    }
    let slot_of = |row: u64| -> Option<usize> {
        let i = slots.partition_point(|s| s.to < row);
        (i < slots.len() && slots[i].from <= row).then_some(i)
    };
    // Gutter: each row's first bit.
    for (i, t) in gutter_text.iter().enumerate() {
        let y = y0 + i as f32 * pitch + row_h / 2.0;
        let s = measure(t) * 0.75;
        placed.texts.push(
            PlacedText::new(t.clone(), pos2(x0 - 8.0 - s.x / 2.0, y))
                .size(0.75)
                .color(Tone::Muted),
        );
    }
    for f in &p.fields {
        let (r0, r1) = (f.start / n, f.end / n);
        let mut r = r0;
        while r <= r1 {
            let Some(si) = slot_of(r) else {
                // Past the rows drawn.
                break;
            };
            let slot = slots[si];
            let lo = if r == r0 { f.start % n } else { 0 };
            let last_row = slot.to.min(r1);
            let hi = if last_row == r1 { f.end % n } else { n - 1 };
            let (c0, c1) = if p.descending {
                (n - 1 - hi, n - 1 - lo)
            } else {
                (lo, hi)
            };
            let top = y0 + si as f32 * pitch;
            // `paddingX` leaves room between neighbouring fields.
            let rect = Rect::from_min_max(
                pos2(x0 + c0 as f32 * bit_w + pad.x / 2.0, top),
                pos2(x0 + (c1 + 1) as f32 * bit_w - pad.x / 2.0, top + row_h),
            );
            let mut field = PlacedShape::new(ShapeKind::Rect { rect, radius: 0.0 })
                .fill(l.fill_color.map_or(Tone::Node, rgb));
            let stroke_w = l.stroke_width.unwrap_or(1.1);
            if stroke_w > 0.0 {
                field = field.stroke(l.stroke_color.map_or(Tone::Accent, rgb), stroke_w);
            }
            placed.shapes.push(field);
            let folded = slot.to > slot.from;
            let (a, b) = ((r * n + lo).max(f.start), (last_row * n + hi).min(f.end));
            let range = if folded {
                format!("{}–{}  ·  {} rows", f.start, f.end, slot.to - slot.from + 1)
            } else if a == b {
                a.to_string()
            } else if p.descending {
                // Read as drawn: highest bit first.
                format!("{b}–{a}")
            } else {
                format!("{a}–{b}")
            };
            let room = rect.width() - 6.0;
            let range_s = measure(&range) * byte_k;
            // A short row has room for the label only.
            let show_range = p.show_bits && range_s.x <= room && row_h >= 34.0;
            let (label, size) = fit_label(&f.label, room / label_k, measure);
            let size = size * label_k;
            let ls = measure(&label) * size;
            let total = ls.y + if show_range { range_s.y + 1.0 } else { 0.0 };
            let mut y = rect.center().y - total / 2.0;
            if !label.is_empty() {
                placed.texts.push(
                    PlacedText::new(label, pos2(rect.center().x, y + ls.y / 2.0))
                        .size(size)
                        .color(label_tone),
                );
                y += ls.y + 1.0;
            }
            if show_range {
                placed.texts.push(
                    PlacedText::new(range, pos2(rect.center().x, y + range_s.y / 2.0))
                        .size(byte_k)
                        .color(byte_tone),
                );
            }
            if folded {
                // Folded rows: a dashed rule inside the band's top and bottom.
                for yy in [rect.top() + 4.0, rect.bottom() - 4.0] {
                    placed.shapes.push(
                        PlacedShape::new(ShapeKind::Polyline(vec![
                            pos2(rect.left() + 4.0, yy),
                            pos2(rect.right() - 4.0, yy),
                        ]))
                        .stroke(Tone::Quiet, 1.0)
                        .dashed(),
                    );
                }
            }
            r = slot.to + 1;
        }
    }
    placed.size = Vec2::new(
        x0 + width + MARGIN,
        y0 + slots.len() as f32 * pitch - pad.y + MARGIN,
    );
    title(&mut placed, p.title.as_deref(), l, measure);
    placed
}

fn rgb(c: Rgb) -> Tone {
    Tone::Rgb(c[0], c[1], c[2], 255)
}

/// The title over the grid, in `titleColor` and `titleFontSize` when the
/// theme gives them.
fn title(placed: &mut Placed, title: Option<&str>, l: &Look, measure: &dyn Fn(&str) -> Vec2) {
    let Some(title) = title.map(str::trim).filter(|t| !t.is_empty()) else {
        return;
    };
    if l.title_color.is_none() && l.title_size.is_none() {
        super::add_title(placed, Some(title), measure);
        return;
    }
    let k = 1.25 * l.title_size.unwrap_or(1.0);
    let s = measure(&super::label::bold(title)) * k;
    let shift = Vec2::new(0.0, s.y + 14.0);
    super::paint::translate(placed, shift);
    placed.size.y += shift.y;
    placed.size.x = placed.size.x.max(s.x + 32.0);
    let mut t = PlacedText::new(title, pos2(placed.size.x / 2.0, 10.0 + s.y / 2.0))
        .size(k)
        .strong()
        .color(l.title_color.map_or(Tone::Ink, rgb));
    t.ground = l.title_color.is_some();
    placed.texts.push(t);
}
