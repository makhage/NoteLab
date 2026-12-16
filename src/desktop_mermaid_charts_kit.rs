//! Shared pieces for the mm-charts slice's diagram types (Kanban, radar,
//! treemap, Venn, Ishikawa, Wardley, Cynefin and tree views): typed access
//! to the diagram's settings (read by mm-polish's `config` reader), lists
//! split outside quotes and brackets, indentation, labels fitted to a width
//! by measure (bold labels measured bold), and the final fit of a layout
//! into its drawing.
use super::config::{self, Config, Value};
use super::egui::{pos2, Pos2, Rect};
use super::{clean_label, label, Placed, PlacedText, ShapeKind, Vec2};

/// The settings of the diagram being read (mm-polish's reader: front
/// matter `config:` and `%%{init}%%` directives), for this slice's parsers.
pub(crate) fn config() -> Config {
    super::reading_config(Config::clone)
}
/// The first of several settings paths that is set (`kanban.padding`,
/// `config.` prefix optional).
pub(crate) fn text<'a>(cfg: &'a Config, paths: &[&str]) -> Option<&'a str> {
    paths
        .iter()
        .find_map(|p| cfg.path(p))
        .map(str::trim)
        .filter(|v| !v.is_empty())
}
/// A setting read as a number (`12`, `12px`).
pub(crate) fn num(cfg: &Config, paths: &[&str]) -> Option<f32> {
    paths.iter().find_map(|p| match cfg.value(p) {
        Some(Value::Number(n)) => Some(n as f32),
        _ => None,
    })
}
/// A setting read as true or false.
pub(crate) fn flag(cfg: &Config, paths: &[&str]) -> Option<bool> {
    paths.iter().find_map(|p| match cfg.value(p) {
        Some(Value::Bool(b)) => Some(b),
        Some(Value::Text(t)) => match t.to_ascii_lowercase().as_str() {
            "yes" | "on" => Some(true),
            "no" | "off" => Some(false),
            _ => None,
        },
        Some(Value::Number(n)) => Some(n != 0.0),
        None => None,
    })
}
/// A setting read as a colour, with its alpha when it has one
/// (`rgba(…)`).
pub(crate) fn color(cfg: &Config, paths: &[&str]) -> Option<([u8; 3], Option<f32>)> {
    let t = text(cfg, paths)?;
    Some((super::parse_color(t)?, super::parse_alpha(t)))
}
/// A theme colour as a tone (the same in both appearances, like every
/// author colour).
pub(crate) fn color_tone(cfg: &Config, paths: &[&str]) -> Option<super::Tone> {
    color(cfg, paths)
        .map(|([r, g, b], a)| super::Tone::Rgb(r, g, b, (a.unwrap_or(1.0) * 255.0).round() as u8))
}
/// A font size in pixels as a multiple of the diagram font, given the
/// size Mermaid draws by default (`base` pixels show at `at` times).
pub(crate) fn font_size(cfg: &Config, paths: &[&str], base: f32, at: f32) -> Option<f32> {
    num(cfg, paths).map(|px| (px / base * at).clamp(0.5, 3.0))
}
/// The series colours of the diagram's theme, as they show on paper
/// (washes take their hue, in both appearances).
pub(crate) fn series_light(cfg: &Config, kind: &str) -> [[u8; 3]; 8] {
    let base = super::paint::Palette::light();
    let pal = match config::theme(cfg, kind) {
        Some(t) => base.themed(&t),
        None => base,
    };
    std::array::from_fn(|i| {
        let [r, g, b, _] = pal.rgba(super::Tone::Series(i as u8));
        [r, g, b]
    })
}

/// A line's indentation, a tab counting four.
pub(crate) fn indent(line: &str) -> usize {
    line.chars()
        .take_while(|c| c.is_whitespace())
        .fold(0usize, |w, c| w + if c == '\t' { 4 } else { 1 })
}

/// A finite number.
pub(crate) fn number(text: &str) -> Option<f64> {
    let v: f64 = text.trim().parse().ok()?;
    v.is_finite().then_some(v)
}

/// `text` split at `sep` outside quotes, brackets and braces.
pub(crate) fn split_list(text: &str, sep: char) -> Vec<&str> {
    let mut out = Vec::new();
    let (mut depth, mut quote, mut start) = (0i32, None::<char>, 0);
    let mut prev = None;
    for (i, c) in text.char_indices() {
        let before = std::mem::replace(&mut prev, Some(c));
        match c {
            '"' | '\'' if quote == Some(c) => quote = None,
            '"' | '\'' if quote.is_none() && super::opens_quote(before, c) => quote = Some(c),
            '[' | '(' | '{' if quote.is_none() => depth += 1,
            ']' | ')' | '}' if quote.is_none() => depth -= 1,
            c if c == sep && quote.is_none() && depth <= 0 => {
                out.push(&text[start..i]);
                start = i + c.len_utf8();
            }
            _ => {}
        }
        if out.len() >= 512 {
            break;
        }
    }
    out.push(&text[start..]);
    out
}

/// The byte index of `needle` in `text` outside quotes, if any.
pub(crate) fn find_outside(text: &str, needle: &str) -> Option<usize> {
    let mut quote = None::<char>;
    let mut prev = None;
    for (i, c) in text.char_indices() {
        let before = std::mem::replace(&mut prev, Some(c));
        match c {
            '"' | '\'' if quote == Some(c) => quote = None,
            '"' | '\'' if quote.is_none() && super::opens_quote(before, c) => quote = Some(c),
            _ if quote.is_none() && text[i..].starts_with(needle) => return Some(i),
            _ => {}
        }
    }
    None
}

/// `id["Label"]`, `id[Label]`, `"Quoted id"` or a bare id: the id and the
/// label (the id's own text when there is none). `Err` names what is wrong.
pub(crate) fn id_label(text: &str) -> Result<(String, String), String> {
    let t = text.trim();
    if t.starts_with('"') {
        let end = t[1..]
            .find('"')
            .ok_or_else(|| format!("the quote in `{}` is never closed", super::quote(t)))?;
        let id = t[1..1 + end].to_owned();
        let rest = t[end + 2..].trim();
        if rest.is_empty() {
            return Ok((id.clone(), clean_label(&id)));
        }
        return Ok((id, bracket_label(rest)?));
    }
    match t.find('[') {
        Some(i) => Ok((t[..i].trim().to_owned(), bracket_label(&t[i..])?)),
        None => Ok((t.to_owned(), clean_label(t))),
    }
}
fn bracket_label(t: &str) -> Result<String, String> {
    let t = t.trim();
    let inner = t
        .strip_prefix('[')
        .and_then(|r| r.strip_suffix(']'))
        .ok_or_else(|| format!("`{}` should be a label in brackets", super::quote(t)))?;
    Ok(clean_label(inner))
}

/// A text's size at `size` times the diagram font.
pub(crate) fn measured(text: &str, size: f32, measure: &dyn Fn(&str) -> Vec2) -> Vec2 {
    measure(text) * size
}

/// The longest start of `chars` that fits `width` with `tail` after it.
fn longest_fit(chars: &[char], tail: &str, fits: &dyn Fn(&str) -> bool) -> usize {
    let (mut lo, mut hi) = (0usize, chars.len());
    while lo < hi {
        let mid = (lo + hi + 1) / 2;
        let s = chars[..mid]
            .iter()
            .collect::<String>()
            .trim_end()
            .to_owned()
            + tail;
        if fits(&s) {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    lo
}

/// `text` cut short with `…` to fit `width` at `size` (empty when not even
/// one letter fits).
pub(crate) fn elide(text: &str, width: f32, size: f32, measure: &dyn Fn(&str) -> Vec2) -> String {
    let fits = |s: &str| measured(s, size, measure).x <= width;
    if fits(text) {
        return text.to_owned();
    }
    ellipsis(text, &fits)
}
/// `text` always ending in `…`, as much of it as fits.
fn ellipsis(text: &str, fits: &dyn Fn(&str) -> bool) -> String {
    let chars: Vec<char> = text.chars().collect();
    let n = longest_fit(&chars, "…", fits);
    if n == 0 {
        return String::new();
    }
    chars[..n].iter().collect::<String>().trim_end().to_owned() + "…"
}

/// `text` wrapped by words to `width` at `size`, in at most `max_lines`
/// lines (the last one ending in `…` when the text runs over); empty when
/// not even one letter fits. Line breaks of its own are kept.
pub(crate) fn fit_lines(
    text: &str,
    width: f32,
    max_lines: usize,
    size: f32,
    measure: &dyn Fn(&str) -> Vec2,
) -> String {
    if max_lines == 0 || width <= 0.0 {
        return String::new();
    }
    let fits = |s: &str| measured(s, size, measure).x <= width;
    let mut lines: Vec<String> = Vec::new();
    for para in text.split('\n') {
        let mut line = String::new();
        for word in para.split_whitespace() {
            if lines.len() > max_lines {
                break;
            }
            let candidate = if line.is_empty() {
                word.to_owned()
            } else {
                format!("{line} {word}")
            };
            if fits(&candidate) {
                line = candidate;
                continue;
            }
            if !line.is_empty() {
                lines.push(std::mem::take(&mut line));
            }
            if fits(word) {
                line = word.to_owned();
                continue;
            }
            // A word wider than the line: broken by letters.
            let mut rest: Vec<char> = word.chars().collect();
            while !rest.is_empty() && lines.len() <= max_lines {
                let n = longest_fit(&rest, "", &fits).max(1);
                if n >= rest.len() {
                    line = rest.iter().collect();
                    break;
                }
                lines.push(rest[..n].iter().collect());
                rest.drain(..n);
            }
        }
        lines.push(line);
        if lines.len() > max_lines {
            break;
        }
    }
    let over = lines.len() > max_lines;
    lines.truncate(max_lines);
    if over {
        if let Some(last) = lines.last_mut() {
            let whole = last.trim_end().to_owned() + "…";
            *last = if fits(&whole) {
                whole
            } else {
                ellipsis(last, &fits)
            };
        }
    }
    while lines.last().is_some_and(|l| l.is_empty()) {
        lines.pop();
    }
    if lines.is_empty()
        || !fits(
            lines[0]
                .chars()
                .next()
                .map(String::from)
                .as_deref()
                .unwrap_or(""),
        )
    {
        return String::new();
    }
    lines.join("\n")
}

/// The box a text takes under `measure`.
pub(crate) fn text_rect(t: &PlacedText, measure: &dyn Fn(&str) -> Vec2) -> Rect {
    let s = if t.strong {
        measure(&label::bold(&t.text))
    } else {
        measure(&t.text)
    } * t.size
        + if t.ground {
            Vec2::new(8.0, 3.0)
        } else {
            Vec2::ZERO
        };
    Rect::from_center_size(t.center, s)
}

/// A text's size drawn bold, at `size` times the diagram font.
pub(crate) fn measured_bold(text: &str, size: f32, measure: &dyn Fn(&str) -> Vec2) -> Vec2 {
    measure(&label::bold(text)) * size
}
/// `measure` for text drawn bold (to fit and elide bold labels).
pub(crate) fn bolded<'a>(measure: &'a dyn Fn(&str) -> Vec2) -> impl Fn(&str) -> Vec2 + 'a {
    move |t: &str| measure(&label::bold(t))
}

/// A text whose left edge is at `left`, centred on `y`.
pub(crate) fn left_text(
    text: impl Into<String>,
    left: f32,
    y: f32,
    size: f32,
    measure: &dyn Fn(&str) -> Vec2,
) -> PlacedText {
    let text = text.into();
    let w = measured(&text, size, measure).x;
    PlacedText::new(text, pos2(left + w / 2.0, y))
        .size(size)
        .align(super::Align::Left)
}
/// A bold text whose left edge is at `left`, centred on `y`.
pub(crate) fn left_bold(
    text: impl Into<String>,
    left: f32,
    y: f32,
    size: f32,
    measure: &dyn Fn(&str) -> Vec2,
) -> PlacedText {
    let text = text.into();
    let w = measured_bold(&text, size, measure).x;
    PlacedText::new(text, pos2(left + w / 2.0, y))
        .size(size)
        .strong()
        .align(super::Align::Left)
}
/// A text whose right edge is at `right`, centred on `y`.
pub(crate) fn right_text(
    text: impl Into<String>,
    right: f32,
    y: f32,
    size: f32,
    measure: &dyn Fn(&str) -> Vec2,
) -> PlacedText {
    let text = text.into();
    let w = measured(&text, size, measure).x;
    PlacedText::new(text, pos2(right - w / 2.0, y))
        .size(size)
        .align(super::Align::Right)
}
/// A bold text whose right edge is at `right`, centred on `y`.
pub(crate) fn right_bold(
    text: impl Into<String>,
    right: f32,
    y: f32,
    size: f32,
    measure: &dyn Fn(&str) -> Vec2,
) -> PlacedText {
    let text = text.into();
    let w = measured_bold(&text, size, measure).x;
    PlacedText::new(text, pos2(right - w / 2.0, y))
        .size(size)
        .strong()
        .align(super::Align::Right)
}

/// A title above a laid-out diagram, at `size` times the diagram font in
/// `tone` (the shared `add_title` with the radar's `fontSize` and
/// `titleColor`).
pub(crate) fn add_title(
    placed: &mut Placed,
    title: Option<&str>,
    size: f32,
    tone: super::Tone,
    measure: &dyn Fn(&str) -> Vec2,
) {
    let Some(title) = title.map(str::trim).filter(|t| !t.is_empty()) else {
        return;
    };
    let s = measured_bold(title, size, measure);
    let shift = Vec2::new(0.0, s.y + 14.0);
    super::paint::translate(placed, shift);
    placed.size.y += shift.y;
    placed.size.x = placed.size.x.max(s.x + 32.0);
    placed.texts.push(
        PlacedText::new(title, pos2(placed.size.x / 2.0, 10.0 + s.y / 2.0))
            .size(size)
            .strong()
            .color(tone),
    );
}

/// Move a layout so everything in it starts `margin` from the top left and
/// size it to end `margin` past its farthest mark.
pub(crate) fn finish(placed: &mut Placed, measure: &dyn Fn(&str) -> Vec2, margin: f32) {
    finish_within(placed, measure, margin, None);
}
/// `finish`, keeping at least `extent` inside the drawing (room an author
/// asked for, such as margins, beyond the marks).
pub(crate) fn finish_within(
    placed: &mut Placed,
    measure: &dyn Fn(&str) -> Vec2,
    margin: f32,
    extent: Option<Rect>,
) {
    let mut bounds = extent.filter(|r| r.is_finite()).unwrap_or(Rect::NOTHING);
    let mut add = |p: Pos2| {
        if p.x.is_finite() && p.y.is_finite() {
            bounds.extend_with(p);
        }
    };
    for b in &placed.boxes {
        add(b.rect.min);
        add(b.rect.max);
    }
    for l in &placed.lines {
        l.points.iter().for_each(|p| add(*p));
    }
    for s in &placed.shapes {
        let pad = s.width.max(0.0) / 2.0;
        match &s.kind {
            ShapeKind::Ellipse { center, radius } => {
                add(*center - *radius - Vec2::splat(pad));
                add(*center + *radius + Vec2::splat(pad));
            }
            ShapeKind::Wedge { center, radius, .. } => {
                add(*center - Vec2::splat(radius + pad));
                add(*center + Vec2::splat(radius + pad));
            }
            other => other.outline().into_iter().for_each(&mut add),
        }
    }
    for t in &placed.texts {
        if t.text.trim().is_empty() {
            continue;
        }
        let r = text_rect(t, measure);
        add(r.min);
        add(r.max);
    }
    if !bounds.is_positive() {
        placed.size = Vec2::splat(2.0 * margin + 1.0);
        return;
    }
    let shift = Vec2::splat(margin) - bounds.min.to_vec2();
    super::paint::translate(placed, shift);
    placed.size = bounds.size() + Vec2::splat(2.0 * margin);
}

/// Points along a quadratic curve from `a` to `b` bent through `c`.
pub(crate) fn quad(a: Pos2, c: Pos2, b: Pos2, steps: usize) -> Vec<Pos2> {
    (0..=steps)
        .map(|i| {
            let t = i as f32 / steps as f32;
            let u = 1.0 - t;
            pos2(
                u * u * a.x + 2.0 * u * t * c.x + t * t * b.x,
                u * u * a.y + 2.0 * u * t * c.y + t * t * b.y,
            )
        })
        .collect()
}

/// A smooth closed outline of an ellipse (large circles drawn as polygons
/// stay round at every scale).
pub(crate) fn ellipse_points(center: Pos2, rx: f32, ry: f32) -> Vec<Pos2> {
    let n = ((rx.max(ry) * 0.9) as usize).clamp(32, 180);
    (0..n)
        .map(|i| {
            let a = std::f32::consts::TAU * i as f32 / n as f32;
            pos2(center.x + rx * a.cos(), center.y + ry * a.sin())
        })
        .collect()
}

/// The part of convex polygon `subject` inside convex polygon `clip`
/// (Sutherland–Hodgman; either winding).
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) fn clip_convex(subject: &[Pos2], clip: &[Pos2]) -> Vec<Pos2> {
    let area: f32 = (0..clip.len())
        .map(|i| {
            let (a, b) = (clip[i], clip[(i + 1) % clip.len()]);
            a.x * b.y - b.x * a.y
        })
        .sum();
    let sign = if area >= 0.0 { 1.0 } else { -1.0 };
    let side = |a: Pos2, b: Pos2, p: Pos2| ((b - a).x * (p - a).y - (b - a).y * (p - a).x) * sign;
    let mut out: Vec<Pos2> = subject.to_vec();
    for i in 0..clip.len() {
        if out.is_empty() {
            break;
        }
        let (a, b) = (clip[i], clip[(i + 1) % clip.len()]);
        let input = std::mem::take(&mut out);
        for k in 0..input.len() {
            let (p, q) = (input[k], input[(k + 1) % input.len()]);
            let (sp, sq) = (side(a, b, p), side(a, b, q));
            if sp >= 0.0 {
                out.push(p);
            }
            if (sp >= 0.0) != (sq >= 0.0) {
                let t = sp / (sp - sq);
                out.push(p + (q - p) * t);
            }
        }
    }
    out
}
