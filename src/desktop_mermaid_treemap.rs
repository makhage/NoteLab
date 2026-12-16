//! Treemaps (mm-charts slice, `treemap-beta` or `treemap`): sections and
//! leaves written by indentation (`"Section"`, `"Leaf": 12`), laid out with
//! the squarified algorithm, `classDef` styles given with `:::name`, values
//! formatted by `valueFormat` (the whole d3 format syntax, and the `$0,0`
//! shorthand), with labels wrapped to fit their cells or cut short with `…`.
//!
//! Settings: `treemap.showValues`, `padding`, `diagramPadding`,
//! `borderWidth`, `labelFontSize` and `valueFontSize`; theme variables
//! `cScale0…` (each top-level item's colour), `cScaleLabel0…` (its text)
//! and `primaryTextColor`.
use super::charts_kit::{self as kit, fit_lines, number, right_text};
use super::egui::{pos2, Rect};
use super::{
    clean_label, fail, parse_colors, quote, Colors, ParseError, Placed, PlacedShape, PlacedText,
    ShapeKind, Tone, Vec2, MAX_DEPTH, MAX_NODES,
};

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct TNode {
    pub label: String,
    /// A leaf's own value; a section's is the sum of its leaves.
    pub value: f64,
    pub parent: Option<usize>,
    pub depth: usize,
    pub class: Option<String>,
}
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Treemap {
    pub nodes: Vec<TNode>,
    pub classes: Vec<(String, Colors)>,
    pub format: Format,
    pub show_values: bool,
    pub style: TreemapStyle,
}
/// The treemap's settings and theme colours, in Mermaid's units.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct TreemapStyle {
    pub padding: f32,
    pub diagram_padding: f32,
    pub border_width: f32,
    /// Label and value sizes as multiples of the diagram font.
    pub label_size: f32,
    pub value_size: f32,
    /// `cScale0…` and `cScaleLabel0…`.
    pub colors: Vec<Option<[u8; 3]>>,
    pub label_colors: Vec<Option<[u8; 3]>>,
    pub ink: Option<[u8; 3]>,
}
impl Treemap {
    /// How many items have no children (linear: the summary asks every
    /// frame).
    pub(crate) fn leaves(&self) -> usize {
        let mut parent = vec![false; self.nodes.len()];
        for n in &self.nodes {
            if let Some(p) = n.parent.filter(|&p| p < parent.len()) {
                parent[p] = true;
            }
        }
        parent.iter().filter(|p| !**p).count()
    }
}

/// A d3 format specifier, `[[fill]align][sign][symbol][0][width][,]
/// [.precision][~][type]`, or the `$0,0.00` shorthand the docs list.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Format {
    pub fill: char,
    /// `<`, `>`, `^` or `=`.
    pub align: char,
    /// `-`, `+`, `(` or ` `.
    pub sign: char,
    /// `$` or `#`.
    pub symbol: Option<char>,
    pub zero: bool,
    pub width: usize,
    pub comma: bool,
    pub precision: Option<usize>,
    pub trim: bool,
    /// `e f g r s % p b o d x X c n`, or none.
    pub kind: Option<char>,
}
impl Default for Format {
    fn default() -> Self {
        Format {
            fill: ' ',
            align: '>',
            sign: '-',
            symbol: None,
            zero: false,
            width: 0,
            comma: false,
            precision: None,
            trim: false,
            kind: None,
        }
    }
}

/// Read a d3 format specifier (anything it cannot read falls back to the
/// parts it could).
pub(crate) fn parse_format(text: &str) -> Format {
    // A leading space is d3's sign for positive numbers: kept.
    let t = text.trim_end();
    let mut f = Format::default();
    // The numeral.js-like shorthand: `$0,0`, `0,0.00`.
    if t.contains("0,0") {
        f.symbol = t.starts_with('$').then_some('$');
        f.comma = true;
        f.precision = Some(
            t.split_once('.')
                .map_or(0, |(_, d)| d.chars().take_while(|c| *c == '0').count()),
        );
        f.kind = Some('f');
        return f;
    }
    let c: Vec<char> = t.chars().take(64).collect();
    let mut i = 0;
    let is_align = |ch: char| matches!(ch, '<' | '>' | '=' | '^');
    if c.len() >= 2 && is_align(c[1]) {
        f.fill = c[0];
        f.align = c[1];
        i = 2;
    } else if !c.is_empty() && is_align(c[0]) {
        f.align = c[0];
        i = 1;
    }
    if i < c.len() && matches!(c[i], '-' | '+' | '(' | ' ') {
        f.sign = c[i];
        i += 1;
    }
    if i < c.len() && matches!(c[i], '$' | '#') {
        f.symbol = Some(c[i]);
        i += 1;
    }
    if i < c.len() && c[i] == '0' {
        f.zero = true;
        i += 1;
    }
    let mut width = String::new();
    while i < c.len() && c[i].is_ascii_digit() {
        width.push(c[i]);
        i += 1;
    }
    f.width = width.parse::<usize>().unwrap_or(0).min(64);
    if i < c.len() && c[i] == ',' {
        f.comma = true;
        i += 1;
    }
    if i < c.len() && c[i] == '.' {
        i += 1;
        let mut p = String::new();
        while i < c.len() && c[i].is_ascii_digit() {
            p.push(c[i]);
            i += 1;
        }
        f.precision = p.parse::<usize>().ok().map(|p| p.min(20));
    }
    if i < c.len() && c[i] == '~' {
        f.trim = true;
        i += 1;
    }
    if i < c.len() && "efgrs%pbodxXcn".contains(c[i]) {
        f.kind = Some(c[i]);
    }
    if f.kind == Some('n') {
        f.comma = true;
        f.kind = Some('g');
    }
    if f.zero && !matches!(f.align, '<' | '^') {
        f.fill = '0';
        f.align = '=';
    }
    f
}

fn grouped(int: &str) -> String {
    let digits: Vec<char> = int.chars().collect();
    let mut out = String::new();
    for (i, c) in digits.iter().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(*c);
    }
    out
}
/// Trailing zeros after a decimal point removed (and the point).
fn trim_zeros(s: &str) -> String {
    let (mantissa, exp) = match s.find('e') {
        Some(i) => (&s[..i], &s[i..]),
        None => (s, ""),
    };
    let m = if mantissa.contains('.') {
        mantissa.trim_end_matches('0').trim_end_matches('.')
    } else {
        mantissa
    };
    format!("{m}{exp}")
}
/// Digits of `n` with a decimal point `decimals` places from the right.
fn with_point(n: u64, decimals: usize) -> String {
    let digits = format!("{n:0>width$}", width = decimals + 1);
    if decimals == 0 {
        return digits;
    }
    let (int, frac) = digits.split_at(digits.len() - decimals);
    format!("{int}.{frac}")
}
/// `a` (not negative) with `decimals` places, ties rounded up as
/// JavaScript's `toFixed` (and so d3) does.
fn fixed(a: f64, decimals: usize) -> String {
    let scale = 10f64.powi(decimals as i32);
    if a * scale < 1e15 {
        with_point((a * scale).round() as u64, decimals)
    } else {
        format!("{a:.decimals$}")
    }
}
/// `a` (not negative) in exponent form, `1.5e+3`, ties rounded up.
fn exponent(a: f64, decimals: usize) -> String {
    let decimals = decimals.min(15);
    let (mut n, mut exp) = if a > 0.0 {
        let exp = a.log10().floor() as i32;
        let m = a / 10f64.powi(exp);
        ((m * 10f64.powi(decimals as i32)).round() as u64, exp)
    } else {
        (0, 0)
    };
    if n >= 10u64.pow(decimals as u32 + 1) {
        n /= 10;
        exp += 1;
    }
    let sign = if exp < 0 { '-' } else { '+' };
    format!("{}e{sign}{}", with_point(n, decimals), exp.abs())
}
/// `a` rounded to `digits` significant digits, in fixed notation.
fn significant(a: f64, digits: usize) -> String {
    if a == 0.0 {
        return format!("{:.*}", digits.saturating_sub(1), 0.0);
    }
    let exp = a.log10().floor() as i32;
    let decimals = (digits as i32 - 1 - exp).clamp(0, 20) as usize;
    let scale = 10f64.powi(exp - digits as i32 + 1);
    let rounded = (a / scale).round() * scale;
    fixed(rounded, decimals)
}

/// A value as `format` writes it (d3's rules: the minus sign is U+2212).
pub(crate) fn format_value(v: f64, f: &Format) -> String {
    if !v.is_finite() {
        return String::new();
    }
    if f.kind == Some('c') {
        return char::from_u32(v.abs().round().min(1_114_111.0) as u32)
            .filter(|c| !c.is_control())
            .map(String::from)
            .unwrap_or_default();
    }
    let neg = v < 0.0;
    let a = v.abs();
    let typed = f.kind.is_some();
    let (mut body, suffix, prefix): (String, String, &str) = match f.kind {
        Some('e') => (exponent(a, f.precision.unwrap_or(6)), String::new(), ""),
        Some('f') => (fixed(a, f.precision.unwrap_or(6)), String::new(), ""),
        Some('%') => (fixed(a * 100.0, f.precision.unwrap_or(6)), "%".into(), ""),
        Some('p') => (
            significant(a * 100.0, f.precision.unwrap_or(6).clamp(1, 21)),
            "%".into(),
            "",
        ),
        Some('r') => (
            significant(a, f.precision.unwrap_or(6).clamp(1, 21)),
            String::new(),
            "",
        ),
        Some('s') => {
            const PREFIXES: [&str; 17] = [
                "y", "z", "a", "f", "p", "n", "µ", "m", "", "k", "M", "G", "T", "P", "E", "Z", "Y",
            ];
            let exp = if a > 0.0 { a.log10().floor() as i32 } else { 0 };
            let tier = (exp.div_euclid(3)).clamp(-8, 8);
            let x = a / 10f64.powi(tier * 3);
            (
                significant(x, f.precision.unwrap_or(6).clamp(1, 21)),
                PREFIXES[(tier + 8) as usize].to_owned(),
                "",
            )
        }
        Some('d') => (fixed(a, 0), String::new(), ""),
        Some('b') => (format!("{:b}", a.round() as u64), String::new(), "0b"),
        Some('o') => (format!("{:o}", a.round() as u64), String::new(), "0o"),
        Some('x') => (format!("{:x}", a.round() as u64), String::new(), "0x"),
        Some('X') => (format!("{:X}", a.round() as u64), String::new(), "0X"),
        // `g`, and no type (d3's default: like `~g` with 12 digits).
        _ => {
            let p = f
                .precision
                .unwrap_or(if typed { 6 } else { 12 })
                .clamp(1, 21);
            let exp = if a > 0.0 { a.log10().floor() as i32 } else { 0 };
            let s = if exp < -6 || exp >= p as i32 {
                exponent(a, p - 1)
            } else {
                significant(a, p)
            };
            (if typed { s } else { trim_zeros(&s) }, String::new(), "")
        }
    };
    if f.trim {
        body = trim_zeros(&body);
    }
    // A value that rounds to zero is not negative.
    let neg = neg && body.chars().any(|c| c.is_ascii_digit() && c != '0');
    if f.comma && !body.contains('e') {
        body = match body.split_once('.') {
            Some((i, d)) => format!("{}.{d}", grouped(i)),
            None => grouped(&body),
        };
    }
    let symbol = match f.symbol {
        Some('$') => "$",
        Some('#') => prefix,
        _ => "",
    };
    let (lead, tail) = match (f.sign, neg) {
        ('(', true) => ("(", ")"),
        (_, true) => ("\u{2212}", ""),
        ('+', false) => ("+", ""),
        (' ', false) => (" ", ""),
        _ => ("", ""),
    };
    let head = format!("{lead}{symbol}");
    let rest = format!("{body}{suffix}{tail}");
    let len = head.chars().count() + rest.chars().count();
    if len >= f.width {
        return format!("{head}{rest}");
    }
    let pad = f.width - len;
    let fill = |n: usize| std::iter::repeat_n(f.fill, n).collect::<String>();
    match f.align {
        '<' => format!("{head}{rest}{}", fill(pad)),
        '^' => format!("{}{head}{rest}{}", fill(pad / 2), fill(pad - pad / 2)),
        '=' => format!("{head}{}{rest}", fill(pad)),
        _ => format!("{}{head}{rest}", fill(pad)),
    }
}

/// `"Name": 12:::class`, `"Name":::class`, `Name: 12` or `"Name"`.
fn node_line(t: &str) -> Result<(String, Option<f64>, Option<String>), String> {
    let (name, rest) = if let Some(r) = t.strip_prefix('"') {
        let Some(end) = r.find('"') else {
            return Err(format!("the quote in `{}` is never closed", quote(t)));
        };
        (r[..end].to_owned(), r[end + 1..].trim())
    } else {
        let end = t
            .char_indices()
            .find(|&(i, c)| c == ':' || t[i..].starts_with(":::"))
            .map_or(t.len(), |(i, _)| i);
        (t[..end].trim().to_owned(), t[end..].trim())
    };
    let (rest, class) = match rest.find(":::") {
        Some(i) => (
            rest[..i].trim(),
            Some(rest[i + 3..].trim().trim_end_matches(';').to_owned()),
        ),
        None => (rest, None),
    };
    let value = match rest.strip_prefix(':') {
        Some(v) if !v.trim().is_empty() => {
            let n = number(v.trim().trim_end_matches(';'))
                .ok_or_else(|| format!("`{}` is not a number", quote(v)))?;
            // Section totals must stay finite.
            if n.abs() > super::charts::MAX_VALUE {
                return Err("a value is at most 1e30".into());
            }
            Some(n)
        }
        Some(_) => None,
        None if rest.is_empty() => None,
        None => {
            return Err(format!(
                "`{}` after the name is not understood; write `\"Name\": 12`",
                quote(rest)
            ))
        }
    };
    if value.is_some_and(|v| v < 0.0) {
        return Err("a treemap value cannot be negative".into());
    }
    Ok((clean_label(&name), value, class.filter(|c| !c.is_empty())))
}

pub(crate) fn parse(lines: &[(usize, &str)]) -> Result<Treemap, ParseError> {
    let cfg = kit::config();
    let n = |k: &str| kit::num(&cfg, &[&format!("treemap.{k}")]);
    let colors = |prefix: &str| -> Vec<Option<[u8; 3]>> {
        (0..12)
            .map(|i| kit::color(&cfg, &[&format!("themeVariables.{prefix}{i}")]).map(|c| c.0))
            .collect()
    };
    let mut m = Treemap {
        nodes: Vec::new(),
        classes: Vec::new(),
        format: parse_format(kit::text(&cfg, &["treemap.valueFormat"]).unwrap_or(",")),
        show_values: kit::flag(&cfg, &["treemap.showValues"]).unwrap_or(true),
        style: TreemapStyle {
            padding: n("padding").map_or(10.0, |p| p.clamp(0.0, 60.0)),
            diagram_padding: n("diagramPadding").map_or(8.0, |p| p.clamp(0.0, 400.0)),
            border_width: n("borderWidth").map_or(1.0, |w| w.clamp(0.0, 12.0)),
            label_size: kit::font_size(&cfg, &["treemap.labelFontSize"], 14.0, 1.0).unwrap_or(1.0),
            value_size: kit::font_size(&cfg, &["treemap.valueFontSize"], 12.0, 0.85)
                .unwrap_or(0.85),
            colors: colors("cScale"),
            label_colors: colors("cScaleLabel"),
            ink: kit::color(&cfg, &["themeVariables.primaryTextColor"]).map(|c| c.0),
        },
    };
    let mut stack: Vec<(usize, usize)> = Vec::new();
    for &(no, line) in lines {
        let t = line.trim();
        if t.is_empty() || t.starts_with("%%") {
            continue;
        }
        if let Some(rest) = t.strip_prefix("classDef ") {
            let (names, style) = rest
                .trim()
                .split_once(char::is_whitespace)
                .unwrap_or((rest.trim(), ""));
            let colors = parse_colors(style.trim().trim_end_matches(';'));
            for name in names.split(',') {
                if m.classes.len() < 64 {
                    m.classes.push((name.trim().to_owned(), colors));
                }
            }
            continue;
        }
        if m.nodes.len() >= MAX_NODES {
            continue;
        }
        let ind = kit::indent(line);
        let (label, value, class) =
            node_line(t).map_err(|message| ParseError { line: no, message })?;
        if label.trim().is_empty() {
            return fail(no, "a treemap item needs a name, like `\"Rent\": 1200`");
        }
        while stack.last().is_some_and(|&(d, _)| d >= ind) {
            stack.pop();
        }
        let mut parent = stack.last().map(|&(_, i)| i);
        while let Some(p) = parent {
            if m.nodes[p].depth + 1 < MAX_DEPTH {
                break;
            }
            parent = m.nodes[p].parent;
        }
        let depth = parent.map_or(0, |p| m.nodes[p].depth + 1);
        m.nodes.push(TNode {
            label,
            value: value.unwrap_or(0.0),
            parent,
            depth,
            class,
        });
        stack.push((ind, m.nodes.len() - 1));
    }
    // Sections are worth what their leaves are.
    let mut has_children = vec![false; m.nodes.len()];
    for n in &m.nodes {
        if let Some(p) = n.parent {
            has_children[p] = true;
        }
    }
    for (i, n) in m.nodes.iter_mut().enumerate() {
        if has_children[i] {
            n.value = 0.0;
        }
    }
    for i in (0..m.nodes.len()).rev() {
        if let Some(p) = m.nodes[i].parent {
            let v = m.nodes[i].value;
            m.nodes[p].value += v;
        }
    }
    Ok(m)
}

/// Squarified treemap (Bruls, Huizing and van Wijk): `items` (index,
/// value > 0, sorted largest first) in `rect`.
fn squarify(items: &[(usize, f64)], rect: Rect) -> Vec<(usize, Rect)> {
    let total: f64 = items.iter().map(|i| i.1).sum();
    if total <= 0.0 || !rect.is_positive() {
        return Vec::new();
    }
    let scale = f64::from(rect.area()) / total;
    let areas: Vec<f64> = items.iter().map(|i| i.1 * scale).collect();
    let worst = |row: &[f64], side: f64| {
        let s: f64 = row.iter().sum();
        let (hi, lo) = row
            .iter()
            .fold((0.0f64, f64::INFINITY), |(h, l), a| (h.max(*a), l.min(*a)));
        let s2 = s * s;
        let w2 = side * side;
        (w2 * hi / s2).max(s2 / (w2 * lo.max(1e-9)))
    };
    let mut out = Vec::with_capacity(items.len());
    let mut r = rect;
    let mut i = 0;
    while i < items.len() {
        let side = f64::from(r.width().min(r.height())).max(1e-6);
        let mut j = i + 1;
        while j < items.len() && worst(&areas[i..=j], side) <= worst(&areas[i..j], side) {
            j += 1;
        }
        let row_sum: f64 = areas[i..j].iter().sum();
        let last = j == items.len();
        if r.width() >= r.height() {
            // A column at the left.
            let thick = if last {
                r.width()
            } else {
                (row_sum / f64::from(r.height())) as f32
            };
            let mut y = r.top();
            for k in i..j {
                let h = if k + 1 == j {
                    r.bottom() - y
                } else {
                    (areas[k] / f64::from(thick.max(1e-6))) as f32
                };
                out.push((
                    items[k].0,
                    Rect::from_min_size(pos2(r.left(), y), Vec2::new(thick, h)),
                ));
                y += h;
            }
            r = Rect::from_min_max(pos2(r.left() + thick, r.top()), r.max);
        } else {
            let thick = if last {
                r.height()
            } else {
                (row_sum / f64::from(r.width())) as f32
            };
            let mut x = r.left();
            for k in i..j {
                let w = if k + 1 == j {
                    r.right() - x
                } else {
                    (areas[k] / f64::from(thick.max(1e-6))) as f32
                };
                out.push((
                    items[k].0,
                    Rect::from_min_size(pos2(x, r.top()), Vec2::new(w, thick)),
                ));
                x += w;
            }
            r = Rect::from_min_max(pos2(r.left(), r.top() + thick), r.max);
        }
        i = j;
    }
    out
}

struct Ctx<'a> {
    m: &'a Treemap,
    measure: &'a dyn Fn(&str) -> Vec2,
    children: Vec<Vec<usize>>,
    line_h: f32,
    /// How many top-level items there are.
    roots: usize,
}

fn author(m: &Treemap, class: &Option<String>) -> Colors {
    let mut c = Colors::default();
    if let Some(name) = class {
        for (n, colors) in &m.classes {
            if n == name {
                c = Colors {
                    fill: colors.fill.or(c.fill),
                    stroke: colors.stroke.or(c.stroke),
                    color: colors.color.or(c.color),
                };
            }
        }
    }
    c
}
fn rgb(c: [u8; 3]) -> Tone {
    Tone::Rgb(c[0], c[1], c[2], 255)
}

/// The colours a top-level item's family is drawn in: (section stroke,
/// leaf fill, text), from `cScale…` when the theme sets them.
fn family(m: &Treemap, hue: usize) -> (Tone, Tone, Tone) {
    let st = &m.style;
    let ink = st
        .label_colors
        .get(hue % 12)
        .copied()
        .flatten()
        .or(st.ink)
        .map_or(Tone::Ink, rgb);
    match st.colors.get(hue % 12).copied().flatten() {
        Some([r, g, b]) => (rgb([r, g, b]), Tone::Rgb(r, g, b, 110), ink),
        None => (
            Tone::Series((hue % 8) as u8),
            Tone::Soft((hue % 8) as u8),
            ink,
        ),
    }
}

fn place(cx: &Ctx<'_>, i: usize, rect: Rect, hue: usize, placed: &mut Placed) {
    let m = cx.m;
    let st = &m.style;
    let node = &m.nodes[i];
    let measure = cx.measure;
    let bold = kit::bolded(measure);
    let colors = author(m, &node.class);
    let value = m.show_values.then(|| format_value(node.value, &m.format));
    let kids: Vec<(usize, f64)> = {
        let mut k: Vec<(usize, f64)> = cx.children[i]
            .iter()
            .map(|&c| (c, m.nodes[c].value))
            .filter(|c| c.1 > 0.0)
            .collect();
        k.sort_by(|a, b| b.1.total_cmp(&a.1));
        k
    };
    let (line_tone, leaf_tone, family_ink) = family(m, hue);
    let (ls, vs) = (st.label_size, st.value_size);
    let label_h = cx.line_h * ls;
    let value_h = cx.line_h * vs;
    // Mermaid's `padding` between items, in these points.
    let gap = st.padding * 0.3;
    let is_section = !cx.children[i].is_empty();
    if is_section {
        let fill = colors.fill.map_or(Tone::Group, rgb);
        let stroke = colors.stroke.map_or(line_tone, rgb);
        let ink = colors
            .color
            .map(rgb)
            .or_else(|| colors.fill.map(super::paint::readable_on))
            .unwrap_or(family_ink);
        let mut frame = PlacedShape::new(ShapeKind::Rect { rect, radius: 4.0 }).fill(fill);
        if st.border_width > 0.0 {
            frame = frame.stroke(stroke, st.border_width);
        }
        placed.shapes.push(frame);
        let head = label_h + 9.0;
        if rect.height() < head + 12.0 || rect.width() < 36.0 {
            return;
        }
        let y = rect.top() + head / 2.0 + 1.0;
        let mut room = rect.width() - 16.0;
        if let Some(v) = &value {
            let vw = kit::measured(v, vs, measure).x;
            let label_w = kit::measured_bold(&node.label, ls, measure).x;
            if vw + 40.0 < room && label_w.min(80.0) + vw + 12.0 < room {
                placed.texts.push(
                    right_text(v.clone(), rect.right() - 8.0, y, vs, measure).color(Tone::Muted),
                );
                room -= vw + 12.0;
            }
        }
        let label = kit::elide(&node.label.replace('\n', " "), room, ls, &bold);
        if !label.is_empty() {
            placed
                .texts
                .push(kit::left_bold(label, rect.left() + 8.0, y, ls, measure).color(ink));
        }
        let inset = st.padding * 0.4;
        let inner = Rect::from_min_max(
            pos2(rect.left() + inset, rect.top() + head),
            pos2(rect.right() - inset, rect.bottom() - inset),
        );
        // Under a lone top section, each of its children takes a colour of
        // its own (one colour for the whole map would say nothing).
        let lone = node.parent.is_none() && cx.roots == 1;
        for (c, r) in squarify(&kids, inner) {
            let h = if lone {
                cx.children[i].iter().position(|&x| x == c).unwrap_or(0)
            } else {
                hue
            };
            place(cx, c, r.shrink(gap / 2.0), h, placed);
        }
        return;
    }
    let (fill, ink) = match colors.fill {
        Some(f) => (
            rgb(f),
            colors
                .color
                .map(rgb)
                .unwrap_or_else(|| super::paint::readable_on(f)),
        ),
        None => (leaf_tone, colors.color.map_or(family_ink, rgb)),
    };
    let mut shape = PlacedShape::new(ShapeKind::Rect { rect, radius: 3.0 }).fill(fill);
    if let Some(s) = colors.stroke.filter(|_| st.border_width > 0.0) {
        shape = shape.stroke(rgb(s), st.border_width * 1.2);
    }
    placed.shapes.push(shape);
    // The label, wrapped to the cell (whole words before the value), its
    // value under it when there is room for both.
    let w = rect.width() - 10.0;
    let rows = ((rect.height() - 6.0) / label_h).floor().max(0.0) as usize;
    // Whole words only: no word broken or cut short.
    let whole = |lines: usize| {
        let l = fit_lines(&node.label, w, lines, ls, &bold);
        l.split_whitespace()
            .eq(node.label.split_whitespace())
            .then_some(l)
            .filter(|l| !l.is_empty())
    };
    let value_fits = value
        .as_ref()
        .is_some_and(|v| kit::measured(v, vs, measure).x <= w);
    let (label, value) = match (1..=rows.saturating_sub(1).min(3)).find_map(whole) {
        Some(l)
            if value_fits
                && l.lines().count() as f32 * label_h + value_h * 1.06 <= rect.height() - 6.0 =>
        {
            (l, value)
        }
        _ => (
            (1..=rows.min(3)).find_map(whole).unwrap_or_else(|| {
                if rows == 0 {
                    String::new()
                } else {
                    kit::elide(&node.label.replace('\n', " "), w, ls, &bold)
                }
            }),
            None,
        ),
    };
    let value = if label.is_empty() { None } else { value };
    let n = label.lines().count();
    let total = n as f32 * label_h + if value.is_some() { value_h * 1.06 } else { 0.0 };
    let mut y = rect.center().y - total / 2.0;
    if !label.is_empty() {
        placed.texts.push(
            PlacedText::new(label, pos2(rect.center().x, y + n as f32 * label_h / 2.0))
                .size(ls)
                .strong()
                .color(ink),
        );
        y += n as f32 * label_h;
        if let Some(v) = value {
            placed.texts.push(
                PlacedText::new(v, pos2(rect.center().x, y + value_h * 0.53))
                    .size(vs)
                    .color(ink),
            );
        }
    }
}

pub(crate) fn layout(m: &Treemap, measure: &dyn Fn(&str) -> Vec2) -> Placed {
    let mut placed = Placed::default();
    let mut children = vec![Vec::new(); m.nodes.len()];
    let mut roots = Vec::new();
    for (i, n) in m.nodes.iter().enumerate() {
        match n.parent {
            Some(p) => children[p].push(i),
            None => roots.push(i),
        }
    }
    let leaves = m.leaves();
    let width = 640.0;
    let height = (220.0 + 16.0 * leaves as f32).clamp(300.0, 520.0);
    let cx = Ctx {
        m,
        measure,
        children,
        line_h: measure("Ag").y,
        roots: roots.len(),
    };
    let mut items: Vec<(usize, f64)> = roots
        .iter()
        .map(|&r| (r, m.nodes[r].value))
        .filter(|r| r.1 > 0.0)
        .collect();
    items.sort_by(|a, b| b.1.total_cmp(&a.1));
    let area = Rect::from_min_size(pos2(0.0, 0.0), Vec2::new(width, height));
    let gap = m.style.padding * 0.3;
    for (k, (i, r)) in squarify(&items, area).into_iter().enumerate() {
        let hue = roots.iter().position(|&x| x == i).unwrap_or(k);
        place(&cx, i, r.shrink((gap * 0.67).max(0.5)), hue, &mut placed);
    }
    if items.is_empty() {
        placed.texts.push(
            PlacedText::new("Nothing to show: every value is 0", pos2(width / 2.0, 20.0))
                .color(Tone::Muted)
                .italic(),
        );
    }
    kit::finish(&mut placed, measure, m.style.diagram_padding * 1.5);
    placed
}
