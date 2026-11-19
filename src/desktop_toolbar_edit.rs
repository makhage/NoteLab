//! Toolbar slice: the editing toolbar's text changes, as pure functions over
//! the note and its selection (characters, like `format::apply`), each the
//! note after one undoable edit and the selection to show.
//!
//! - `<u>`, `<sup>` and `<sub>` toggle around the selection.
//! - Text colour wraps the selection in `<span style="color: #rrggbb">`,
//!   recolours a span it is in, or takes the colour off again; it nests
//!   with Markdown emphasis (`**<span …>word</span>**`).
//! - A ground colour reuses the editing slice's `<mark class="red">` for its
//!   presets and writes `<mark style="background: #rrggbb">` for others.
//! - Alignment wraps each touched paragraph in `<p align="…">…</p>`.
//! - The format brush reads the inline formatting around the caret and
//!   paints it onto another selection.
//! - `each` repeats a change at every ⌘D selection.
use super::format::Edit;
use super::highlight;
use super::html_style::{self, Align};
use std::ops::Range;

fn byte_at(text: &str, chars: usize) -> usize {
    text.char_indices()
        .nth(chars)
        .map_or(text.len(), |(b, _)| b)
}
fn chars_in(s: &str) -> usize {
    s.chars().count()
}
/// Byte offsets of a character selection, in order.
fn bytes(text: &str, sel: (usize, usize)) -> (usize, usize) {
    let (from, to) = (sel.0.min(sel.1), sel.0.max(sel.1));
    (byte_at(text, from), byte_at(text, to))
}
/// The edit replacing `text[start..end]` with `with`, selecting the bytes
/// `pick` of the new text.
fn replaced(text: &str, start: usize, end: usize, with: &str, pick: Range<usize>) -> Edit {
    let out = format!("{}{with}{}", &text[..start], &text[end..]);
    let s = chars_in(&out[..pick.start]);
    let e = s + chars_in(&out[pick.start..pick.end]);
    Edit {
        text: out,
        selection: (s, e),
    }
}

/// The opening tag of `name` ending exactly at byte `a`, as (start, tag).
fn tag_before<'t>(text: &'t str, a: usize, name: &str) -> Option<(usize, &'t str)> {
    let start = text[..a].rfind('<').filter(|&i| a - i <= 200)?;
    let raw = &text[start..a];
    let tag = super::reader::parse_tag(raw)?;
    (!tag.closing && tag.name == name && raw.ends_with('>')).then_some((start, raw))
}
/// Whether `s` starts with the closing tag `</name>` (any case).
fn starts_close(s: &str, name: &str) -> Option<usize> {
    let close = format!("</{name}>");
    s.get(..close.len())
        .filter(|p| p.eq_ignore_ascii_case(&close))
        .map(|_| close.len())
}
/// `inner` as one opening tag of `name`, its body and the closing tag:
/// (opening tag, body range within `inner`).
fn whole_tag<'t>(inner: &'t str, name: &str) -> Option<(&'t str, Range<usize>)> {
    if !inner.starts_with('<') {
        return None;
    }
    let open_end = inner.find('>')? + 1;
    let tag = super::reader::parse_tag(&inner[..open_end])?;
    if tag.closing || tag.name != name {
        return None;
    }
    let close = format!("</{name}>");
    let body_end = inner.len().checked_sub(close.len())?;
    if body_end < open_end
        || !inner
            .get(body_end..)
            .is_some_and(|t| t.eq_ignore_ascii_case(&close))
    {
        return None;
    }
    // One pair: no other closing tag of that name inside.
    let body = &inner[open_end..body_end];
    if body.to_ascii_lowercase().contains(&close) {
        return None;
    }
    Some((&inner[..open_end], open_end..body_end))
}

// ---------------------------------------------------------------- tag pairs

/// Toggle `<name>…</name>` around the selection: unwrap when the selection
/// is inside such a pair or is one, else wrap it (an empty pair with the
/// caret inside when nothing is selected).
pub(super) fn tag_pair(text: &str, sel: (usize, usize), name: &str) -> Edit {
    let (a, b) = bytes(text, sel);
    let open = format!("<{name}>");
    let close = format!("</{name}>");
    if let (Some((start, raw)), Some(len)) =
        (tag_before(text, a, name), starts_close(&text[b..], name))
    {
        if raw.len() == open.len() {
            let inner = &text[a..b];
            return replaced(text, start, b + len, inner, start..start + inner.len());
        }
    }
    let inner = &text[a..b];
    if let Some((raw, body)) = whole_tag(inner, name) {
        if raw.len() == open.len() {
            let body = &inner[body];
            return replaced(text, a, b, body, a..a + body.len());
        }
    }
    let wrapped = format!("{open}{inner}{close}");
    replaced(
        text,
        a,
        b,
        &wrapped,
        a + open.len()..a + open.len() + inner.len(),
    )
}

// ---------------------------------------------------------------- colours

fn span_tag(c: html_style::Colors) -> String {
    let mut parts = Vec::new();
    if let Some(t) = c.text {
        parts.push(format!("color: {}", html_style::hex(t)));
    }
    if let Some(g) = c.ground {
        parts.push(format!("background: {}", html_style::hex(g)));
    }
    format!("<span style=\"{}\">", parts.join("; "))
}
fn colours_of(raw: &str) -> Option<html_style::Colors> {
    html_style::span_colors(&super::reader::parse_tag(raw)?)
}

/// Set, change or take off the text colour of the selection.
///
/// - Inside a colour span, or selecting one: `color` replaces its colour,
///   the same colour or `None` takes it off.
/// - Elsewhere, `Some` wraps the selection; `None` takes off the colour
///   span the selection or caret is in, on its line.
pub(super) fn text_color(text: &str, sel: (usize, usize), color: Option<[u8; 3]>) -> Edit {
    let (a, b) = bytes(text, sel);
    let change = |old: html_style::Colors| -> Option<String> {
        let mut new = old;
        new.text = match color {
            Some(c) if old.text != Some(c) => Some(c),
            _ => None,
        };
        (!new.is_empty()).then(|| span_tag(new))
    };
    // A colour span right around the selection.
    if let (Some((start, raw)), Some(len)) = (
        tag_before(text, a, "span"),
        starts_close(&text[b..], "span"),
    ) {
        if let Some(old) = colours_of(raw) {
            let inner = &text[a..b];
            return match change(old) {
                Some(tag) => replaced(
                    text,
                    start,
                    b + len,
                    &format!("{tag}{inner}</span>"),
                    start + tag.len()..start + tag.len() + inner.len(),
                ),
                None => replaced(text, start, b + len, inner, start..start + inner.len()),
            };
        }
    }
    // The selection is one colour span.
    let inner = &text[a..b];
    if let Some((raw, body)) = whole_tag(inner, "span") {
        if let Some(old) = colours_of(raw) {
            let body = &inner[body];
            return match change(old) {
                Some(tag) => {
                    let new = format!("{tag}{body}</span>");
                    replaced(text, a, b, &new, a..a + new.len())
                }
                None => replaced(text, a, b, body, a..a + body.len()),
            };
        }
    }
    match color {
        Some(c) => {
            let open = html_style::span_open(c);
            replaced(
                text,
                a,
                b,
                &format!("{open}{inner}{}", html_style::SPAN_CLOSE),
                a + open.len()..a + open.len() + inner.len(),
            )
        }
        None => match enclosing(text, a, b, |raw| {
            colours_of(raw).is_some_and(|c| c.text.is_some())
        }) {
            Some(pair) => unwrap_pair(text, a, b, pair),
            None => Edit {
                text: text.to_owned(),
                selection: (chars_in(&text[..a]), chars_in(&text[..b])),
            },
        },
    }
}

/// A pair of tags around the selection: the opening tag's range and the
/// closing tag's range (bytes).
#[derive(Clone, Debug)]
struct Pair {
    open: Range<usize>,
    close: Range<usize>,
}

/// The innermost pair on the selection's line whose opening tag `ours`
/// accepts, holding the whole selection.
fn enclosing(text: &str, a: usize, b: usize, ours: impl Fn(&str) -> bool) -> Option<Pair> {
    let line_start = text[..a].rfind('\n').map_or(0, |i| i + 1);
    let line_end = text[b..].find('\n').map_or(text.len(), |i| b + i);
    let line = &text[line_start..line_end];
    // Open tags: (name, range in the line, ours).
    let mut stack: Vec<(String, Range<usize>, bool)> = Vec::new();
    let mut best: Option<Pair> = None;
    let mut i = 0;
    while let Some(at) = line[i..].find('<').map(|p| i + p) {
        let Some(end) = line[at..]
            .find('>')
            .map(|p| at + p + 1)
            .filter(|e| e - at <= 200)
        else {
            break;
        };
        let raw = &line[at..end];
        i = end;
        let Some(tag) = super::reader::parse_tag(raw) else {
            continue;
        };
        if tag.closing {
            if let Some(k) = stack.iter().rposition(|(n, _, _)| *n == tag.name) {
                let (_, open, mine) = stack.remove(k);
                let open = line_start + open.start..line_start + open.end;
                let close = line_start + at..line_start + end;
                let holds = open.end <= a && b <= close.start;
                let inner = best.as_ref().is_none_or(|p| p.open.start < open.start);
                if mine && holds && inner {
                    best = Some(Pair { open, close });
                }
            }
        } else if stack.len() < 64 {
            stack.push((tag.name.clone(), at..end, ours(raw)));
        }
    }
    best
}

fn unwrap_pair(text: &str, a: usize, b: usize, p: Pair) -> Edit {
    let out = format!(
        "{}{}{}",
        &text[..p.open.start],
        &text[p.open.end..p.close.start],
        &text[p.close.end..]
    );
    let shift = |x: usize| {
        if x >= p.close.end {
            x - p.open.len() - p.close.len()
        } else if x >= p.open.end {
            x - p.open.len()
        } else {
            x.min(p.open.start)
        }
    };
    let (na, nb) = (shift(a), shift(b));
    Edit {
        selection: (chars_in(&out[..na]), chars_in(&out[..nb])),
        text: out,
    }
}

/// A ground colour for the selection.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Ground {
    /// One of the six highlight colours (`<mark class="red">`).
    Preset(highlight::Color),
    /// Any other colour (`<mark style="background: #rrggbb">`).
    Custom([u8; 3]),
    /// Take the ground off.
    Remove,
}

/// What kind of mark an opening tag is: a preset, a custom ground or a
/// plain `<mark>`.
fn mark_kind(raw: &str) -> Option<Ground> {
    let kind = highlight::open_tag(raw)?;
    Some(match (kind, html_style::raw_mark_ground(raw)) {
        (Some(c), _) => Ground::Preset(c),
        (None, Some(rgb)) => Ground::Custom(rgb),
        (None, None) => Ground::Remove,
    })
}
fn mark_open(g: Ground) -> Option<String> {
    match g {
        Ground::Preset(c) => Some(c.open_tag()),
        Ground::Custom(rgb) => Some(html_style::mark_open(rgb)),
        Ground::Remove => None,
    }
}

/// Set, change or take off the ground colour of the selection, like
/// `text_color` but with marks; `==text==` takes a colour too.
pub(super) fn background(text: &str, sel: (usize, usize), g: Ground) -> Edit {
    let (a, b) = bytes(text, sel);
    let inner = &text[a..b];
    // The new opening tag for a mark of kind `old`, or `None` to unwrap.
    let change = |old: Ground| -> Option<String> {
        if g == Ground::Remove || old == g {
            None
        } else {
            mark_open(g)
        }
    };
    if let (Some((start, raw)), Some(len)) = (
        tag_before(text, a, "mark"),
        starts_close(&text[b..], "mark"),
    ) {
        if let Some(old) = mark_kind(raw) {
            return match change(old) {
                Some(tag) => replaced(
                    text,
                    start,
                    b + len,
                    &format!("{tag}{inner}{}", highlight::CLOSE),
                    start + tag.len()..start + tag.len() + inner.len(),
                ),
                None => replaced(text, start, b + len, inner, start..start + inner.len()),
            };
        }
    }
    if let Some((raw, body)) = whole_tag(inner, "mark") {
        if let Some(old) = mark_kind(raw) {
            let body = &inner[body];
            return match change(old) {
                Some(tag) => {
                    let new = format!("{tag}{body}{}", highlight::CLOSE);
                    replaced(text, a, b, &new, a..a + new.len())
                }
                None => replaced(text, a, b, body, a..a + body.len()),
            };
        }
    }
    // `==text==` around the selection.
    if a >= 2 && text[..a].ends_with("==") && text[b..].starts_with("==") {
        let with = match mark_open(g) {
            Some(open) => format!("{open}{inner}{}", highlight::CLOSE),
            None => inner.to_owned(),
        };
        let lead = with.len() - inner.len() - if g == Ground::Remove { 0 } else { 7 };
        return replaced(
            text,
            a - 2,
            b + 2,
            &with,
            a - 2 + lead..a - 2 + lead + inner.len(),
        );
    }
    match mark_open(g) {
        Some(open) => replaced(
            text,
            a,
            b,
            &format!("{open}{inner}{}", highlight::CLOSE),
            a + open.len()..a + open.len() + inner.len(),
        ),
        None => match enclosing(text, a, b, |raw| highlight::open_tag(raw).is_some()) {
            Some(pair) => unwrap_pair(text, a, b, pair),
            None => Edit {
                text: text.to_owned(),
                selection: (chars_in(&text[..a]), chars_in(&text[..b])),
            },
        },
    }
}

// ---------------------------------------------------------------- blocks

/// The byte range of the whole lines the selection touches (a selection
/// ending at a line's start leaves that line out).
fn line_span(text: &str, a: usize, b: usize) -> (usize, usize) {
    let start = text[..a].rfind('\n').map_or(0, |i| i + 1);
    let b = if b > a && text[..b].ends_with('\n') {
        b - 1
    } else {
        b
    };
    let end = text[b..].find('\n').map_or(text.len(), |i| b + i);
    (start, end.max(start))
}

/// HTML elements that start a block of their own.
const BLOCK_TAGS: [&str; 18] = [
    "p",
    "div",
    "details",
    "summary",
    "table",
    "pre",
    "ul",
    "ol",
    "li",
    "blockquote",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "hr",
    "section",
];

/// Lines that cannot sit in an aligned paragraph: lists, quotes, tables,
/// code, math blocks and HTML blocks.
fn block_line(line: &str) -> bool {
    let t = line.trim_start();
    let list = t.starts_with("- ")
        || t.starts_with("* ")
        || t.starts_with("+ ")
        || t.split_once(". ")
            .is_some_and(|(n, _)| !n.is_empty() && n.bytes().all(|c| c.is_ascii_digit()));
    let html = t.starts_with('<')
        && t.find('>')
            .and_then(|e| super::reader::parse_tag(&t[..=e]))
            .is_some_and(|tag| BLOCK_TAGS.contains(&tag.name.as_str()));
    list || html
        || t.starts_with('>')
        || t.starts_with('|')
        || t.starts_with("```")
        || t.starts_with("~~~")
        || t.starts_with("$$")
        || line.starts_with("    ")
        || line.starts_with('\t')
}

/// Align the paragraphs the selection touches: each becomes
/// `<p align="…">…</p>`; one already aligned that way, or Left, goes back
/// to plain Markdown; another alignment is replaced. `Err` explains a
/// selection that holds no paragraph to align.
pub(super) fn align(text: &str, sel: (usize, usize), to: Align) -> Result<Edit, &'static str> {
    let (a, b) = bytes(text, sel);
    let (start, end) = line_span(text, a, b);
    // Grow to whole paragraphs (runs of lines without a blank one).
    let mut start = start;
    while start > 0 {
        let prev = text[..start - 1].rfind('\n').map_or(0, |i| i + 1);
        if text[prev..start - 1].trim().is_empty() {
            break;
        }
        start = prev;
    }
    let mut end = end;
    while end < text.len() {
        let next = text[end + 1..]
            .find('\n')
            .map_or(text.len(), |i| end + 1 + i);
        if text[end + 1..next].trim().is_empty() {
            break;
        }
        end = next;
    }
    // The paragraphs, as byte ranges.
    let mut paras: Vec<Range<usize>> = Vec::new();
    let mut at = start;
    let mut para: Option<usize> = None;
    for line in text[start..end].split_inclusive('\n') {
        let blank = line.trim().is_empty();
        match (para, blank) {
            (None, false) => para = Some(at),
            (Some(p), true) => {
                paras.push(p..at - 1);
                para = None;
            }
            _ => {}
        }
        at += line.len();
    }
    if let Some(p) = para {
        paras.push(p..end);
    }
    let mut out = String::with_capacity(text.len() + 32 * paras.len());
    let mut last = 0;
    // Each changed paragraph: its old range, its new range, and how far
    // its text moved inside it.
    let mut moves: Vec<(Range<usize>, Range<usize>, isize)> = Vec::new();
    for p in paras {
        let block = &text[p.clone()];
        let (new, inner_shift) = match html_style::aligned(block) {
            Some((was, inner)) => {
                let lead = block.find(inner).unwrap_or(0) as isize;
                if was == to || to == Align::Left {
                    (inner.to_owned(), -lead)
                } else {
                    let open = html_style::align_open(to);
                    let shift = open.len() as isize - lead;
                    (format!("{open}{inner}{}", html_style::ALIGN_CLOSE), shift)
                }
            }
            None if to == Align::Left => continue,
            None => {
                if block.lines().any(block_line) {
                    continue;
                }
                let open = html_style::align_open(to);
                let shift = open.len() as isize;
                (format!("{open}{block}{}", html_style::ALIGN_CLOSE), shift)
            }
        };
        out.push_str(&text[last..p.start]);
        let at = out.len();
        out.push_str(&new);
        moves.push((p.clone(), at..out.len(), inner_shift));
        last = p.end;
    }
    if moves.is_empty() {
        return Err(if to == Align::Left {
            "These lines are already aligned left."
        } else {
            "Alignment applies to paragraphs and headings, not to lists, quotes, tables or code."
        });
    }
    out.push_str(&text[last..]);
    let map = |x: usize| -> usize {
        let mut shift = 0isize;
        for (old, new, inner) in &moves {
            if x > old.end {
                shift = new.end as isize - old.end as isize;
                continue;
            }
            if x >= old.start {
                let y = new.start as isize + (x - old.start) as isize + inner;
                return (y.max(new.start as isize) as usize).min(new.end);
            }
            break;
        }
        (x as isize + shift).clamp(0, out.len() as isize) as usize
    };
    let fix = |x: usize| {
        let mut x = map(x).min(out.len());
        while !out.is_char_boundary(x) {
            x -= 1;
        }
        x
    };
    let (na, nb) = (fix(a), fix(b));
    Ok(Edit {
        selection: (chars_in(&out[..na]), chars_in(&out[..nb])),
        text: out,
    })
}

/// Callout kinds the toolbar offers: (word, title).
pub(super) const CALLOUTS: [(&str, &str); 9] = [
    ("note", "Note"),
    ("info", "Info"),
    ("tip", "Tip"),
    ("success", "Success"),
    ("question", "Question"),
    ("warning", "Warning"),
    ("danger", "Danger"),
    ("example", "Example"),
    ("quote", "Quote"),
];

/// Make the touched lines a callout of `kind`, or change the kind of the
/// callout they start.
pub(super) fn callout(text: &str, sel: (usize, usize), kind: &str) -> Edit {
    let (a, b) = bytes(text, sel);
    let (start, end) = line_span(text, a, b);
    let block = &text[start..end];
    // Already a callout: change its kind.
    if let Some(rest) = block.trim_start().strip_prefix('>') {
        let rest = rest.trim_start();
        if let Some(close) = rest.strip_prefix("[!").and_then(|r| r.find(']')) {
            let at = start + (block.len() - block.trim_start().len());
            let head = &text[at..];
            let kind_start = at + head.find("[!").unwrap_or(0) + 2;
            let kind_end = kind_start + close;
            let out = format!("{}{kind}{}", &text[..kind_start], &text[kind_end..]);
            let caret = chars_in(&out[..(kind_start + kind.len() + 1).min(out.len())]);
            return Edit {
                text: out,
                selection: (caret, caret),
            };
        }
    }
    let body: Vec<String> = if block.trim().is_empty() {
        vec!["> ".into()]
    } else {
        block.split('\n').map(|l| format!("> {l}")).collect()
    };
    let new = format!("> [!{kind}]\n{}", body.join("\n"));
    let caret = chars_in(&text[..start]) + chars_in(&new);
    Edit {
        text: format!("{}{new}{}", &text[..start], &text[end..]),
        selection: (caret, caret),
    }
}

/// `[[selection]]` (or `![[…]]`), or `[[` at the caret to start link
/// suggestions.
pub(super) fn wikilink(text: &str, sel: (usize, usize), embed: bool) -> Edit {
    let (a, b) = bytes(text, sel);
    let open = if embed { "![[" } else { "[[" };
    let inner = &text[a..b];
    if inner.is_empty() || inner.contains('\n') {
        let pos = if inner.is_empty() { a } else { b };
        return replaced(text, pos, pos, open, pos + open.len()..pos + open.len());
    }
    let new = format!("{open}{inner}]]");
    replaced(text, a, b, &new, a + new.len()..a + new.len())
}

// ---------------------------------------------------------------- clearing

/// Opening and closing marks of inline formatting.
const MARKS: [&str; 6] = ["**", "__", "~~", "==", "*", "`"];
/// Tags clearing takes off (their text stays).
const TAGS: [&str; 12] = [
    "u", "sup", "sub", "mark", "span", "b", "strong", "i", "em", "s", "del", "ins",
];

/// The formatting tag starting at byte 0 of `s`, with its length.
fn format_tag(s: &str) -> Option<usize> {
    let end = s.find('>').filter(|e| *e <= 200)? + 1;
    let tag = super::reader::parse_tag(&s[..end])?;
    TAGS.contains(&tag.name.as_str()).then_some(end)
}

/// Take inline formatting off the selection: marks and tags around it
/// (repeatedly) and inside it. With nothing selected, the formatting
/// around the caret comes off.
pub(super) fn clear(text: &str, sel: (usize, usize)) -> Edit {
    let (mut a, mut b) = bytes(text, sel);
    let mut text = text.to_owned();
    // Around the selection.
    loop {
        let before = &text[..a];
        let after = &text[b..];
        let mark = MARKS
            .iter()
            .find(|m| before.ends_with(**m) && after.starts_with(**m));
        if let Some(m) = mark {
            text = format!(
                "{}{}{}",
                &before[..a - m.len()],
                &text[a..b],
                &after[m.len()..]
            );
            a -= m.len();
            b -= m.len();
            continue;
        }
        let tag = TAGS.iter().find_map(|name| {
            let (start, _) = tag_before(&text, a, name)?;
            let len = starts_close(&text[b..], name)?;
            Some((start, len))
        });
        if let Some((start, len)) = tag {
            let open = a - start;
            text = format!("{}{}{}", &text[..start], &text[a..b], &text[b + len..]);
            a -= open;
            b -= open;
            continue;
        }
        break;
    }
    // Inside it.
    let inner = &text[a..b];
    let mut cleared = String::with_capacity(inner.len());
    let mut i = 0;
    while i < inner.len() {
        let rest = &inner[i..];
        if let Some(m) = ["**", "__", "~~", "=="]
            .iter()
            .find(|m| rest.starts_with(**m))
        {
            i += m.len();
            continue;
        }
        if rest.starts_with(['*', '`']) {
            i += 1;
            continue;
        }
        if rest.starts_with('<') {
            if let Some(len) = format_tag(rest) {
                i += len;
                continue;
            }
        }
        let c = rest.chars().next().unwrap_or(' ');
        cleared.push(c);
        i += c.len_utf8();
    }
    let from = chars_in(&text[..a]);
    let out = format!("{}{cleared}{}", &text[..a], &text[b..]);
    Edit {
        selection: (from, from + chars_in(&cleared)),
        text: out,
    }
}

// ---------------------------------------------------------------- brush

/// One piece of inline formatting the brush carries.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Style {
    Bold,
    Italic,
    Strike,
    Highlight,
    Code,
    Underline,
    Sup,
    Sub,
    Mark(highlight::Color),
    Ground([u8; 3]),
    Text([u8; 3]),
}

/// The inline formatting holding the selection (or caret), outermost first.
/// Only the selection's line is read.
pub(super) fn capture(text: &str, sel: (usize, usize)) -> Vec<Style> {
    use pulldown_cmark::{Event, Options, Parser, Tag};
    let (a, b) = bytes(text, sel);
    let line_start = text[..a].rfind('\n').map_or(0, |i| i + 1);
    let line_end = text[a..].find('\n').map_or(text.len(), |i| a + i);
    let line = &text[line_start..line_end];
    let (a, b) = (a - line_start, b.min(line_end) - line_start);
    // (outer range, style): the range includes the marks.
    let mut found: Vec<(Range<usize>, Style)> = Vec::new();
    let mut tags: Vec<(String, Range<usize>, Option<Style>)> = Vec::new();
    let mut code: Vec<Range<usize>> = Vec::new();
    for (event, range) in Parser::new_ext(line, Options::ENABLE_STRIKETHROUGH).into_offset_iter() {
        match event {
            Event::Start(Tag::Strong) => found.push((range, Style::Bold)),
            Event::Start(Tag::Emphasis) => found.push((range, Style::Italic)),
            Event::Start(Tag::Strikethrough) => found.push((range, Style::Strike)),
            Event::Code(_) => {
                code.push(range.clone());
                found.push((range, Style::Code));
            }
            Event::InlineHtml(raw) => {
                let Some(tag) = super::reader::parse_tag(&raw) else {
                    continue;
                };
                if tag.closing {
                    if let Some(k) = tags.iter().rposition(|(n, _, _)| *n == tag.name) {
                        let (_, open, style) = tags.remove(k);
                        if let Some(style) = style {
                            found.push((open.start..range.end, style));
                        }
                    }
                    continue;
                }
                let style = match tag.name.as_str() {
                    "u" => Some(Style::Underline),
                    "sup" => Some(Style::Sup),
                    "sub" => Some(Style::Sub),
                    "mark" => match mark_kind(&raw) {
                        Some(Ground::Preset(c)) => Some(Style::Mark(c)),
                        Some(Ground::Custom(rgb)) => Some(Style::Ground(rgb)),
                        _ => Some(Style::Highlight),
                    },
                    "span" => html_style::span_colors(&tag).and_then(|c| c.text.map(Style::Text)),
                    _ => None,
                };
                tags.push((tag.name.clone(), range, style));
            }
            _ => {}
        }
    }
    // `==highlight==`, paired left to right outside code.
    let mut open: Option<usize> = None;
    let mut i = 0;
    while let Some(p) = line[i..].find("==").map(|p| i + p) {
        i = p + 2;
        if code.iter().any(|c| c.contains(&p)) {
            continue;
        }
        match open.take() {
            None => open = Some(p),
            Some(s) => found.push((s..p + 2, Style::Highlight)),
        }
    }
    found.retain(|(r, _)| r.start <= a && b <= r.end && !(a == b && (a == r.start || a == r.end)));
    found.sort_by_key(|(r, _)| (r.start, std::cmp::Reverse(r.end)));
    let mut out: Vec<Style> = Vec::new();
    for (_, s) in found {
        if !out.contains(&s) {
            out.push(s);
        }
    }
    out
}

/// Paint `styles` onto the selection: its own formatting comes off, then
/// each style wraps it, outermost first (code innermost, as it shows no
/// formatting inside it).
pub(super) fn paint(text: &str, sel: (usize, usize), styles: &[Style]) -> Edit {
    use super::format::{apply, Format};
    let mut edit = clear(text, sel);
    let mut order: Vec<Style> = styles
        .iter()
        .copied()
        .filter(|s| *s != Style::Code)
        .collect();
    if styles.contains(&Style::Code) {
        order.push(Style::Code);
    }
    for style in order {
        let sel = edit.selection;
        let next = match style {
            Style::Bold => apply(&edit.text, sel, Format::Bold),
            Style::Italic => apply(&edit.text, sel, Format::Italic),
            Style::Strike => apply(&edit.text, sel, Format::Strike),
            Style::Highlight => apply(&edit.text, sel, Format::Highlight),
            Style::Code => apply(&edit.text, sel, Format::Code),
            Style::Underline => Some(tag_pair(&edit.text, sel, "u")),
            Style::Sup => Some(tag_pair(&edit.text, sel, "sup")),
            Style::Sub => Some(tag_pair(&edit.text, sel, "sub")),
            Style::Mark(c) => Some(background(&edit.text, sel, Ground::Preset(c))),
            Style::Ground(rgb) => Some(background(&edit.text, sel, Ground::Custom(rgb))),
            Style::Text(rgb) => Some(text_color(&edit.text, sel, Some(rgb))),
        };
        if let Some(next) = next {
            edit = next;
        }
    }
    edit
}

// ---------------------------------------------------------------- carets

/// Repeat `change` at the primary selection (characters) and at every ⌘D
/// selection (`extras`, bytes), last first so earlier offsets hold. With
/// `lines`, selections sharing a line with one already changed are left
/// out (a line changes once). Returns the edit (with the primary's new
/// selection) and the extra selections' new byte ranges.
pub(super) fn each(
    text: &str,
    primary: (usize, usize),
    extras: &[Range<usize>],
    lines: bool,
    change: impl Fn(&str, (usize, usize)) -> Option<Edit>,
) -> Option<(Edit, Vec<Range<usize>>)> {
    // Every selection as characters; the primary is index 0.
    let to_chars = |r: &Range<usize>| -> Option<(usize, usize)> {
        (r.end <= text.len() && text.is_char_boundary(r.start) && text.is_char_boundary(r.end))
            .then(|| (chars_in(&text[..r.start]), chars_in(&text[..r.end])))
    };
    let mut sels: Vec<(usize, (usize, usize))> =
        vec![(0, (primary.0.min(primary.1), primary.0.max(primary.1)))];
    for (k, r) in extras.iter().enumerate() {
        if let Some(c) = to_chars(r) {
            sels.push((k + 1, c));
        }
    }
    sels.sort_by_key(|(_, (s, e))| (std::cmp::Reverse(*s), std::cmp::Reverse(*e)));
    let mut text = text.to_owned();
    // Results so far: (index, new char range).
    let mut done: Vec<(usize, (usize, usize))> = Vec::new();
    // The earliest changed char position, and line start, so far.
    let mut floor = usize::MAX;
    for (k, (s, e)) in sels {
        if e > floor || (lines && line_of(&text, e) >= floor) {
            continue;
        }
        let before = chars_in(&text);
        let Some(edit) = change(&text, (s, e)) else {
            continue;
        };
        let delta = chars_in(&edit.text) as isize - before as isize;
        for (_, r) in &mut done {
            r.0 = (r.0 as isize + delta).max(0) as usize;
            r.1 = (r.1 as isize + delta).max(0) as usize;
        }
        floor = if lines { line_of(&edit.text, s) } else { s };
        text = edit.text;
        done.push((k, edit.selection));
    }
    let primary = done.iter().find(|(k, _)| *k == 0)?.1;
    let extras = done
        .iter()
        .filter(|(k, _)| *k != 0)
        .map(|(_, (s, e))| byte_at(&text, *s)..byte_at(&text, *e))
        .collect();
    Some((
        Edit {
            text,
            selection: primary,
        },
        extras,
    ))
}

/// The character where the line holding character `at` starts.
fn line_of(text: &str, at: usize) -> usize {
    let b = byte_at(text, at);
    chars_in(&text[..text[..b].rfind('\n').map_or(0, |i| i + 1)])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(e: Edit) -> (String, String) {
        let picked: String = e
            .text
            .chars()
            .skip(e.selection.0)
            .take(e.selection.1 - e.selection.0)
            .collect();
        (e.text, picked)
    }
    fn at(text: &str, word: &str) -> (usize, usize) {
        let b = text.find(word).unwrap();
        let s = text[..b].chars().count();
        (s, s + word.chars().count())
    }
    const RED: [u8; 3] = [0xc8, 0x28, 0x28];
    const BLUE: [u8; 3] = [0x1f, 0x5f, 0xd0];

    #[test]
    fn colour_spans_wrap_recolour_unwrap_and_nest_with_bold() {
        let t = "say hello now";
        let (red, sel) = run(text_color(t, at(t, "hello"), Some(RED)));
        assert_eq!(red, "say <span style=\"color: #c82828\">hello</span> now");
        assert_eq!(sel, "hello");
        let (blue, sel) = run(text_color(&red, at(&red, "hello"), Some(BLUE)));
        assert_eq!(blue, "say <span style=\"color: #1f5fd0\">hello</span> now");
        assert_eq!(sel, "hello");
        // The same colour again, or Remove, takes it off.
        assert_eq!(run(text_color(&blue, at(&blue, "hello"), Some(BLUE))).0, t);
        assert_eq!(run(text_color(&blue, at(&blue, "hello"), None)).0, t);
        // Selecting the whole span works the same way.
        let whole = at(&blue, "<span style=\"color: #1f5fd0\">hello</span>");
        let (back, sel) = run(text_color(&blue, whole, None));
        assert_eq!((back.as_str(), sel.as_str()), (t, "hello"));
        // Remove with only the caret in coloured text.
        let caret = at(&red, "ll").0;
        assert_eq!(run(text_color(&red, (caret, caret), None)).0, t);
        // Nothing coloured: nothing changes.
        assert_eq!(run(text_color(t, (1, 2), None)).0, t);
        // Nested with bold, inside or around.
        let b = "a **bold** b";
        let (inside, sel) = run(text_color(b, at(b, "bold"), Some(RED)));
        assert_eq!(inside, "a **<span style=\"color: #c82828\">bold</span>** b");
        assert_eq!(sel, "bold");
        let blocks = super::super::reader::read_blocks(&inside);
        let spans = match &blocks[0] {
            super::super::reader::ReadBlock::Text { spans, .. } => spans.clone(),
            _ => unreachable!(),
        };
        let bold = spans.iter().find(|s| s.text() == "bold").unwrap();
        assert!(bold.is_bold() && super::super::reader::span_colors(bold).text == Some(RED));
        let (around, _) = run(text_color(b, at(b, "**bold**"), Some(RED)));
        assert_eq!(around, "a <span style=\"color: #c82828\">**bold**</span> b");
        // A span with a ground keeps it when its text colour changes.
        let g = "<span style=\"color: #c82828; background: #000000\">x</span>";
        assert_eq!(
            run(text_color(g, at(g, "x"), Some(BLUE))).0,
            "<span style=\"color: #1f5fd0; background: #000000\">x</span>"
        );
        assert_eq!(
            run(text_color(g, at(g, "x"), None)).0,
            "<span style=\"background: #000000\">x</span>"
        );
        // Nothing selected: an empty pair with the caret inside.
        let e = text_color("ab", (1, 1), Some(RED));
        assert_eq!(e.text, "a<span style=\"color: #c82828\"></span>b");
        assert_eq!(e.selection.0, e.selection.1);
        // Multibyte text keeps character selections.
        let m = "é日本ü";
        let (out, sel) = run(text_color(m, (1, 3), Some(RED)));
        assert_eq!(out, "é<span style=\"color: #c82828\">日本</span>ü");
        assert_eq!(sel, "日本");
    }

    #[test]
    fn grounds_use_preset_marks_and_custom_styles() {
        let t = "a word b";
        let (custom, sel) = run(background(
            t,
            at(t, "word"),
            Ground::Custom([0xff, 0xee, 0x00]),
        ));
        assert_eq!(
            custom,
            "a <mark style=\"background: #ffee00\">word</mark> b"
        );
        assert_eq!(sel, "word");
        // A preset replaces the custom ground with the editing slice's class.
        let (preset, sel) = run(background(
            &custom,
            at(&custom, "word"),
            Ground::Preset(highlight::Color::Green),
        ));
        assert_eq!(preset, "a <mark class=\"green\">word</mark> b");
        assert_eq!(sel, "word");
        let (again, _) = run(background(
            &preset,
            at(&preset, "word"),
            Ground::Custom([1, 2, 3]),
        ));
        assert_eq!(again, "a <mark style=\"background: #010203\">word</mark> b");
        // The same custom colour, or Remove, takes it off.
        assert_eq!(
            run(background(
                &again,
                at(&again, "word"),
                Ground::Custom([1, 2, 3])
            ))
            .0,
            t
        );
        assert_eq!(
            run(background(&preset, at(&preset, "word"), Ground::Remove)).0,
            t
        );
        let caret = at(&preset, "or").0;
        assert_eq!(
            run(background(&preset, (caret, caret), Ground::Remove)).0,
            t
        );
        // `==text==` takes a ground, or loses its marks.
        let h = "x ==y== z";
        let (out, sel) = run(background(h, at(h, "y"), Ground::Custom([0, 0, 0])));
        assert_eq!(out, "x <mark style=\"background: #000000\">y</mark> z");
        assert_eq!(sel, "y");
        assert_eq!(run(background(h, at(h, "y"), Ground::Remove)).0, "x y z");
    }

    #[test]
    fn tag_pairs_toggle() {
        let t = "H2O and x2";
        let (sub, sel) = run(tag_pair(t, (1, 2), "sub"));
        assert_eq!(sub, "H<sub>2</sub>O and x2");
        assert_eq!(sel, "2");
        assert_eq!(run(tag_pair(&sub, at(&sub, "2"), "sub")).0, t);
        assert_eq!(run(tag_pair(&sub, at(&sub, "<sub>2</sub>"), "sub")).0, t);
        let (u, _) = run(tag_pair("word", (0, 4), "u"));
        assert_eq!(u, "<u>word</u>");
        let e = tag_pair("ab", (1, 1), "sup");
        assert_eq!((e.text.as_str(), e.selection), ("a<sup></sup>b", (6, 6)));
    }

    #[test]
    fn the_alignment_wrapper_wraps_rewraps_and_unwraps_paragraphs() {
        let t = "# Title\n\nFirst line\nsecond line\n\nAnother.\n";
        let (c, sel) = run(align(t, (12, 14), Align::Center).unwrap());
        assert_eq!(
            c,
            "# Title\n\n<p align=\"center\">First line\nsecond line</p>\n\nAnother.\n"
        );
        assert_eq!(sel, "st", "the selection stays on its text");
        let caret = at(&c, "second").0;
        let (r, _) = run(align(&c, (caret, caret), Align::Right).unwrap());
        assert!(
            r.contains("<p align=\"right\">First line\nsecond line</p>"),
            "{r}"
        );
        // The same alignment again, or Left, unwraps.
        assert_eq!(run(align(&r, (caret, caret), Align::Right).unwrap()).0, t);
        assert_eq!(run(align(&c, (caret, caret), Align::Left).unwrap()).0, t);
        // A selection over two paragraphs aligns each; headings may align.
        let (both, _) = run(align(t, (0, t.chars().count()), Align::Justify).unwrap());
        assert_eq!(both.matches("<p align=\"justify\">").count(), 3, "{both}");
        // Lists and code are not aligned; Left on plain text explains.
        assert!(align("- a\n- b\n", (1, 1), Align::Center).is_err());
        assert!(align("```\nx\n```\n", (5, 5), Align::Center).is_err());
        assert!(align("plain", (0, 0), Align::Left).is_err());
        // The wrapped paragraph reads as an aligned paragraph.
        assert!(html_style::aligned("<p align=\"center\">First line\nsecond line</p>").is_some());
    }

    #[test]
    fn callouts_wikilinks_and_clearing() {
        let (c, _) = run(callout("hi\nthere", (0, 0), "tip"));
        assert_eq!(c, "> [!tip]\n> hi\nthere");
        let (k, _) = run(callout("> [!tip] Title\n> body", (3, 3), "warning"));
        assert_eq!(k, "> [!warning] Title\n> body");
        let e = callout("", (0, 0), "note");
        assert_eq!(e.text, "> [!note]\n> ");
        assert_eq!(run(wikilink("see Plan", (4, 8), false)).0, "see [[Plan]]");
        assert_eq!(run(wikilink("see Plan", (4, 8), true)).0, "see ![[Plan]]");
        let e = wikilink("see ", (4, 4), false);
        assert_eq!((e.text.as_str(), e.selection), ("see [[", (6, 6)));
        // Clearing keeps the editing slice's behaviour and takes tags too.
        assert_eq!(run(clear("**a** ~~b~~ `c`", (0, 15))).0, "a b c");
        let t = "x <u><span style=\"color: #c82828\">**q**</span></u> z";
        let (out, sel) = run(clear(t, at(t, "q")));
        assert_eq!((out.as_str(), sel.as_str()), ("x q z", "q"));
        let m = "<mark class=\"red\">hot</mark> and <sup>2</sup>";
        assert_eq!(run(clear(m, (0, m.chars().count()))).0, "hot and 2");
        // snake_case stays.
        assert_eq!(run(clear("snake_case", (0, 10))).0, "snake_case");
    }

    #[test]
    fn the_brush_captures_and_paints_formatting() {
        let t = "***styled*** and plain";
        let caret = at(t, "yl").0;
        let styles = capture(t, (caret, caret));
        assert!(
            styles.contains(&Style::Bold) && styles.contains(&Style::Italic),
            "{styles:?}"
        );
        assert_eq!(styles.len(), 2);
        let (out, sel) = run(paint(t, at(t, "plain"), &styles));
        assert_eq!(sel, "plain");
        let blocks = super::super::reader::read_blocks(&out);
        let spans = match &blocks[0] {
            super::super::reader::ReadBlock::Text { spans, .. } => spans.clone(),
            _ => unreachable!(),
        };
        let plain = spans.iter().find(|s| s.text() == "plain").unwrap();
        assert!(plain.is_bold() && plain.is_italic(), "{out}");
        // Tags, colours and highlights are carried; the caret at a run's
        // edge is outside it.
        let t = "<u><span style=\"color: #c82828\">x</span></u> ==hi== `c` <mark class=\"blue\">m</mark> y";
        let x = at(t, "x").0;
        assert_eq!(capture(t, (x, x + 1)), [Style::Underline, Style::Text(RED)]);
        let h = at(t, "hi").0 + 1;
        assert_eq!(capture(t, (h, h)), [Style::Highlight]);
        let c = at(t, "`c`").0 + 1;
        assert_eq!(capture(t, (c, c + 1)), [Style::Code]);
        let m = at(t, "m</mark>").0;
        assert_eq!(capture(t, (m, m)), [Style::Mark(highlight::Color::Blue)]);
        let y = at(t, " y").0 + 1;
        assert!(capture(t, (y, y)).is_empty());
        // Painting replaces the target's own formatting.
        let (out, _) = run(paint("**old** new", (2, 5), &[Style::Strike]));
        assert_eq!(out, "~~old~~ new");
        // Code goes inside other styles.
        let (out, _) = run(paint("w", (0, 1), &[Style::Code, Style::Bold]));
        assert_eq!(out, "**`w`**");
    }

    #[test]
    fn changes_repeat_at_every_selection() {
        let t = "one two three two";
        let two = t.find("two").unwrap();
        let last = t.rfind("two").unwrap();
        let (edit, extras) = each(
            t,
            at(t, "one"),
            &[two..two + 3, last..last + 3],
            false,
            |text, sel| super::super::format::apply(text, sel, super::super::format::Format::Bold),
        )
        .unwrap();
        assert_eq!(edit.text, "**one** **two** three **two**");
        let picked: String = edit.text.chars().skip(edit.selection.0).take(3).collect();
        assert_eq!(picked, "one");
        assert_eq!(extras.len(), 2);
        for r in &extras {
            assert_eq!(&edit.text[r.clone()], "two");
        }
        // Line changes happen once per line.
        let l = "a\nb";
        let (edit, extras) = each(l, (0, 0), &[0..0, 2..2], true, |text, sel| {
            super::super::format::apply(text, sel, super::super::format::Format::Bullet)
        })
        .unwrap();
        assert_eq!(edit.text, "- a\n- b");
        assert_eq!(extras, [6..6]);
    }

    #[test]
    fn every_change_keeps_valid_text_and_selection_on_generated_input() {
        let tokens = [
            "a",
            "é",
            "🌳",
            " ",
            "\n",
            "*",
            "**",
            "==",
            "`",
            "<u>",
            "</u>",
            "<sup>",
            "</sup>",
            "<span style=\"color: #c82828\">",
            "</span>",
            "<mark class=\"red\">",
            "</mark>",
            "<mark style=\"background: #000\">",
            "<p align=\"center\">",
            "</p>",
            "- ",
            "> ",
            "~~",
            "<",
            ">",
        ];
        let mut seed = 0x2545_f491_4f6c_dd1du64;
        let mut next = |n: usize| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed % n as u64) as usize
        };
        for round in 0..3_000 {
            let text: String = (0..next(20)).map(|_| tokens[next(tokens.len())]).collect();
            let n = text.chars().count();
            let sel = (next(n + 1), next(n + 1));
            let edits: Vec<Edit> = match round % 9 {
                0 => vec![
                    text_color(&text, sel, Some(RED)),
                    text_color(&text, sel, None),
                ],
                1 => vec![
                    background(&text, sel, Ground::Custom([1, 2, 3])),
                    background(&text, sel, Ground::Preset(highlight::Color::Red)),
                    background(&text, sel, Ground::Remove),
                ],
                2 => vec![tag_pair(&text, sel, "u"), tag_pair(&text, sel, "sup")],
                3 => align(&text, sel, Align::Center).into_iter().collect(),
                4 => vec![callout(&text, sel, "tip"), wikilink(&text, sel, true)],
                5 => vec![clear(&text, sel)],
                6 => vec![paint(&text, sel, &capture(&text, sel))],
                7 => align(&text, sel, Align::Left).into_iter().collect(),
                _ => each(&text, sel, &[0..0], false, |t, s| Some(clear(t, s)))
                    .map(|(e, _)| vec![e])
                    .unwrap_or_default(),
            };
            for e in edits {
                let m = e.text.chars().count();
                assert!(
                    e.selection.0 <= m && e.selection.1 <= m && e.selection.0 <= e.selection.1,
                    "{text:?} {sel:?} {e:?}"
                );
            }
        }
    }
}
