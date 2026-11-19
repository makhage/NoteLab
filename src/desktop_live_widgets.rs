//! Live Preview widgets in the Write view (preview slice): pictures,
//! tables, embedded notes and bases, display and inline math and the
//! properties card are drawn while writing; task boxes are real check
//! boxes, rules are lines, callouts and code blocks sit on panels. A block
//! shows its Markdown only where the caret or a selection is.
//!
//! egui's `TextEdit` cannot hold widgets, so it stays the one owner of the
//! text, caret, selection, undo and input methods, and this module works
//! with its layout instead:
//!
//! - The layouter lays a widget block's source out as nearly nothing, the
//!   way folding does (`desktop_write_folds.rs`), except its first
//!   character: just as invisible, but carrying a line height equal to the
//!   widget's. That gives the block one row of exactly the widget's height.
//!   Every byte is still laid out once and in order, so caret positions,
//!   selections, undo, find and saving see the same characters as before.
//! - After the text box, each visible widget is drawn over the row kept for
//!   it, found from the galley's rows (`desktop_live_widgets_draw.rs`).
//!   Drawn after the text box, widgets take clicks before it.
//! - A block that the caret or a selection touches is laid out as ordinary
//!   styled text (source reveal). Arrow keys reach the hidden rows like any
//!   other, so moving into a block reveals it.
//! - An inline formula (`$…$`) keeps its width with a leading space before
//!   a hidden character, and its height with that character's line height.
//! - Task boxes and rules keep their text's place, drawn transparent, with
//!   the box or line painted over it; callouts and code blocks stay text,
//!   with a panel painted under them.
//!
//! The note's structure is one linear pass, cached against the exact text.
//! Widget sizes are cached by block text and width; a widget that draws at
//! another height than was kept stores its height and asks egui to run the
//! frame again (`request_discard`), so a wrong size is never shown.
use super::*;
use egui::text::{LayoutJob, TextFormat};
use std::cell::RefCell;
use std::hash::{Hash, Hasher};
use std::ops::Range;

#[path = "desktop_live_widgets_draw.rs"]
mod draw;

/// Notes larger than this are plain text in the Write view
/// (`markdown_style::STYLE_LIMIT`), and get no widgets either.
const STYLE_LIMIT: usize = 512 * 1024;
/// At most this many blocks and decorations per note; the rest stay text.
const MAX_ITEMS: usize = 32_768;
/// A display formula opened by `$$` closes within this many lines.
const MAX_MATH_LINES: usize = 400;
/// Vertical room above and below a widget, inside its row.
pub(super) const PAD: f32 = 6.0;
/// The room before a callout's title for its icon.
const ICON_GAP: f32 = 22.0;

// ---------------------------------------------------------------- structure

/// What a widget block draws.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Kind {
    /// `![[x.png|300]]` or `![alt](x.png)` alone on its line (attached
    /// files that are not pictures draw as cards).
    Picture {
        target: String,
        wiki: bool,
        alt: String,
    },
    /// `![[Note]]`, `![[Note#Heading]]`, `![[Note#^block]]`,
    /// `![[x.base]]`, `![[x.canvas]]`: the destination.
    Embed(String),
    Table(Table),
    /// `$$…$$`: the formula's TeX.
    Math(String),
    /// The note's front matter.
    Properties,
    /// Toolbar slice: an aligned paragraph (`<p align="…">…</p>`).
    Aligned,
    /// Mermaid slice: a closed ```mermaid fence, its diagram's source.
    Diagram(String),
}

/// A table's columns and cells.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Table {
    pub align: Vec<egui::Align>,
    /// The header first (the delimiter row is left out); each cell's text,
    /// trimmed, as a byte range from the block's start.
    pub rows: Vec<Vec<Range<usize>>>,
}

/// Tables with more cells than this stay text (Source-like) in Live Preview.
const MAX_TABLE_CELLS: usize = 4_000;

/// A run of whole lines drawn as one widget.
#[derive(Clone, Debug)]
pub(super) struct Block {
    pub kind: Kind,
    /// The lines, without the last line's break.
    pub bytes: Range<usize>,
    pub chars: Range<usize>,
    /// The kind and the block's text, hashed: sizes are cached by it.
    pub key: u64,
}

/// A task line's box.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Task {
    /// The bullet and the box (`- [ ]`).
    pub marker: Range<usize>,
    pub marker_chars: Range<usize>,
    /// The character inside the box.
    pub mark: usize,
    pub done: bool,
    /// The task's words after the box.
    pub text: Range<usize>,
}

/// Lines (bytes and characters) decorated as a whole.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Span {
    pub bytes: Range<usize>,
    pub chars: Range<usize>,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Callout {
    pub span: Span,
    pub kind: String,
    /// Each line's `>` mark (with its space), and the line's characters.
    pub marks: Vec<(Range<usize>, Range<usize>)>,
    /// Where `[!kind]` starts on the first line.
    pub icon: usize,
    pub icon_char: usize,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Inline {
    /// From the opening `$` to the closing one, inclusive.
    pub bytes: Range<usize>,
    pub chars: Range<usize>,
    pub tex: String,
    /// The line the formula is on (without its break).
    pub line: Range<usize>,
}

/// Everything in a note that Live Preview draws, in order of position.
#[derive(Clone, Debug, Default)]
pub(super) struct Structure {
    pub blocks: Vec<Block>,
    pub tasks: Vec<Task>,
    pub rules: Vec<Span>,
    pub callouts: Vec<Callout>,
    pub code: Vec<Span>,
    pub inline: Vec<Inline>,
    /// Each line's start, in bytes and characters.
    lines: Vec<(usize, usize)>,
}
impl Structure {
    pub(super) fn is_empty(&self) -> bool {
        self.blocks.is_empty()
            && self.tasks.is_empty()
            && self.rules.is_empty()
            && self.callouts.is_empty()
            && self.code.is_empty()
            && self.inline.is_empty()
    }
    fn count(&self) -> usize {
        self.blocks.len()
            + self.tasks.len()
            + self.rules.len()
            + self.callouts.len()
            + self.code.len()
            + self.inline.len()
    }
    /// The character offset of byte `at` (a character boundary) of `text`.
    pub(super) fn char_at(&self, text: &str, at: usize) -> usize {
        let i = self
            .lines
            .partition_point(|(b, _)| *b <= at)
            .saturating_sub(1);
        let (b, c) = self.lines.get(i).copied().unwrap_or((0, 0));
        c + text.get(b..at).map_or(0, |s| s.chars().count())
    }
}

/// A line of the note being scanned.
struct Line<'a> {
    start: usize,
    chars: usize,
    /// Without its line break.
    text: &'a str,
}
impl Line<'_> {
    fn end(&self) -> usize {
        self.start + self.text.len()
    }
    fn end_chars(&self) -> usize {
        self.chars + self.text.chars().count()
    }
}

/// Leading spaces and tabs (in columns, tabs to four) and the rest.
fn indent(line: &str) -> (usize, &str) {
    let rest = line.trim_start_matches([' ', '\t']);
    let cols = line[..line.len() - rest.len()].chars().fold(0, |w, c| {
        if c == '\t' {
            w + 4 - w % 4
        } else {
            w + 1
        }
    });
    (cols, rest)
}

/// A fence line: its character and length.
fn fence(trimmed: &str) -> Option<(u8, usize)> {
    let c = *trimmed.as_bytes().first()?;
    let n = trimmed.bytes().take_while(|b| *b == c).count();
    (matches!(c, b'`' | b'~') && n >= 3).then_some((c, n))
}

/// A thematic break (`---`, `***`, `___`, `- - -`), and which character.
fn rule(line: &str) -> Option<u8> {
    let t = line.trim();
    let first = t.bytes().next()?;
    (matches!(first, b'-' | b'*' | b'_')
        && t.bytes().filter(|b| *b == first).count() >= 3
        && t.bytes().all(|b| b == first || b == b' ' || b == b'\t'))
    .then_some(first)
}

/// An ATX heading.
fn heading(trimmed: &str) -> bool {
    let level = trimmed.bytes().take_while(|b| *b == b'#').count();
    (1..=6).contains(&level) && matches!(trimmed.as_bytes().get(level), None | Some(b' ' | b'\t'))
}

/// A list item's marker length (bullet or number with its space), if any.
fn list_marker(trimmed: &str) -> Option<usize> {
    let b = trimmed.as_bytes();
    let n = match b.first()? {
        b'-' | b'*' | b'+' => 1,
        b'0'..=b'9' => {
            let digits = b.iter().take_while(|c| c.is_ascii_digit()).count();
            if digits > 9 || !matches!(b.get(digits), Some(b'.' | b')')) {
                return None;
            }
            digits + 1
        }
        _ => return None,
    };
    matches!(b.get(n), Some(b' ' | b'\t')).then_some(n + 1)
}

/// A callout's kind, as the Write view's styling accepts it.
fn callout_kind(body: &str) -> Option<&str> {
    let rest = body.strip_prefix("[!")?;
    let kind = &rest[..rest.find(']')?];
    (!kind.is_empty()
        && kind.len() <= 40
        && kind
            .chars()
            .all(|c| c.is_alphanumeric() || c == '-' || c == '_'))
    .then_some(kind)
}

/// A whole line that is one picture or embed (`![[…]]`, `![alt](path)`).
pub(super) fn embed_line(line: &str) -> Option<Kind> {
    let t = line.trim();
    if let Some(inner) = t.strip_prefix("![[").and_then(|r| r.strip_suffix("]]")) {
        if inner.trim().is_empty() || inner.contains("[[") || inner.contains("]]") {
            return None;
        }
        let (target, alt) = match inner.split_once('|') {
            Some((target, alt)) => (target.trim(), alt),
            None => (inner.trim(), inner.trim()),
        };
        if target.is_empty() {
            return None;
        }
        return Some(if super::images::is_embedded_file(target) {
            Kind::Picture {
                target: target.to_owned(),
                wiki: true,
                alt: alt.to_owned(),
            }
        } else {
            Kind::Embed(target.to_owned())
        });
    }
    let rest = t.strip_prefix("![")?;
    let close = rest.find("](")?;
    let alt = &rest[..close];
    let dest = rest[close + 2..].strip_suffix(')')?.trim();
    if alt.contains(['[', ']']) {
        return None;
    }
    let dest = match dest.strip_prefix('<') {
        Some(d) => d.split_once('>')?.0,
        // A title may follow the path: `![a](x.png "Title")`.
        None => dest.split([' ', '\t']).next().unwrap_or(""),
    };
    let lower = dest.to_ascii_lowercase();
    // Remote pictures stay links (never fetched); notes are not pictures.
    if dest.is_empty()
        || dest.contains("://")
        || lower.starts_with("data:")
        || lower.ends_with(".md")
    {
        return None;
    }
    Some(Kind::Picture {
        target: dest.to_owned(),
        wiki: false,
        alt: alt.to_owned(),
    })
}

/// The cells of a table row: each one's text, trimmed, as a byte range of
/// `line`. `None` when the line is not a row (it must start with `|`).
pub(super) fn row_cells(line: &str) -> Option<Vec<Range<usize>>> {
    let (cols, rest) = indent(line);
    if cols > 3 || !rest.starts_with('|') {
        return None;
    }
    let base = line.len() - rest.len();
    let b = rest.as_bytes();
    let mut pipes = vec![];
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'\\' => i += 1,
            b'|' => pipes.push(i),
            _ => {}
        }
        i += 1;
    }
    let mut cells = vec![];
    let mut push = |from: usize, to: usize| {
        let raw = &rest[from..to];
        let lead = raw.len() - raw.trim_start().len();
        let text = raw.trim();
        let start = if text.is_empty() {
            from + usize::from(!raw.is_empty())
        } else {
            from + lead
        };
        cells.push(base + start..base + start + text.len());
    };
    for w in pipes.windows(2) {
        push(w[0] + 1, w[1]);
    }
    let last = *pipes.last()?;
    if !rest[last + 1..].trim().is_empty() {
        push(last + 1, rest.len());
    }
    (!cells.is_empty()).then_some(cells)
}

/// A delimiter row's column alignments.
fn delimiter(line: &str, cells: &[Range<usize>]) -> Option<Vec<egui::Align>> {
    cells
        .iter()
        .map(|r| {
            let c = line[r.clone()].trim();
            let inner = c.trim_start_matches(':').trim_end_matches(':');
            if inner.is_empty() || !inner.bytes().all(|b| b == b'-') {
                return None;
            }
            Some(
                match (c.starts_with(':'), c.ends_with(':') && c.len() > 1) {
                    (true, true) => egui::Align::Center,
                    (_, true) => egui::Align::Max,
                    _ => egui::Align::Min,
                },
            )
        })
        .collect()
}

fn key(kind: u8, text: &str) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    kind.hash(&mut h);
    text.hash(&mut h);
    h.finish()
}

/// Inline formulas in one line of prose: `$…$` with no space just inside
/// either `$`, the closing one not followed by a digit, outside code spans,
/// not escaped. The next `$` is the only one that may close a formula, so
/// prices (`$5 and $10`) stay text. Linear: each `$` knows the next one.
fn inline_math(line: &Line, out: &mut Vec<Inline>) {
    let s = line.text;
    if !s.contains('$') {
        return;
    }
    let b = s.as_bytes();
    // Code spans are left alone: split the line into the parts between them.
    let mut parts: Vec<Range<usize>> = vec![];
    let (mut at, mut from) = (0, 0);
    while at < b.len() {
        if b[at] == b'`' {
            let n = b[at..].iter().take_while(|c| **c == b'`').count();
            let close = s[at + n..]
                .match_indices(&s[at..at + n])
                .find(|(i, _)| {
                    let j = at + n + i;
                    b.get(j + n) != Some(&b'`') && (j == 0 || b[j - 1] != b'`')
                })
                .map(|(i, _)| at + n + i);
            match close {
                Some(end) => {
                    parts.push(from..at);
                    at = end + n;
                    from = at;
                }
                None => at += n,
            }
        } else {
            at += 1;
        }
    }
    parts.push(from..b.len());
    let escaped = |i: usize| i > 0 && b[i - 1] == b'\\';
    for part in parts {
        // Right to left: the next unescaped `$` at or after each position.
        let mut next = vec![usize::MAX; part.len() + 1];
        for i in (part.start..part.end).rev() {
            let k = i - part.start;
            next[k] = if b[i] == b'$' && !escaped(i) {
                i
            } else {
                next[k + 1]
            };
        }
        let closes = |i: usize| {
            !b[i - 1].is_ascii_whitespace()
                && b[i - 1] != b'$'
                && !b
                    .get(i + 1)
                    .is_some_and(|c| c.is_ascii_digit() || *c == b'$')
        };
        let mut i = part.start;
        while i < part.end {
            let opens = b[i] == b'$'
                && !escaped(i)
                && b.get(i + 1)
                    .is_some_and(|c| !c.is_ascii_whitespace() && *c != b'$')
                && (i == 0 || b[i - 1] != b'$');
            if !opens {
                i += 1;
                continue;
            }
            let close = next[i + 1 - part.start];
            if close == usize::MAX || close >= part.end {
                break;
            }
            if !closes(close) {
                // That `$` may open the next formula.
                i = close;
                continue;
            }
            let start_chars = line.chars + s[..i].chars().count();
            let tex = &s[i + 1..close];
            out.push(Inline {
                bytes: line.start + i..line.start + close + 1,
                chars: start_chars..start_chars + tex.chars().count() + 2,
                tex: tex.to_owned(),
                line: line.start..line.end(),
            });
            i = close + 1;
        }
    }
}

/// Find everything Live Preview draws in `text`: one pass over its lines.
/// Fenced code is never looked into; front matter is the properties card.
pub(super) fn scan(text: &str) -> Structure {
    let mut out = Structure::default();
    let mut lines: Vec<Line> = Vec::new();
    let (mut byte, mut chars) = (0usize, 0usize);
    for whole in text.split_inclusive('\n') {
        let line = whole.strip_suffix('\n').unwrap_or(whole);
        lines.push(Line {
            start: byte,
            chars,
            text: line,
        });
        out.lines.push((byte, chars));
        byte += whole.len();
        chars += whole.chars().count();
    }
    let span = |a: &Line, z: &Line| Span {
        bytes: a.start..z.end(),
        chars: a.chars..z.end_chars(),
    };
    let block = |kind: Kind, tag: u8, a: &Line, z: &Line| Block {
        key: key(tag, &text[a.start..z.end()]),
        kind,
        bytes: a.start..z.end(),
        chars: a.chars..z.end_chars(),
    };
    let mut i = 0;
    if let Some((_, end)) = crate::tags::front_matter(text) {
        let last = lines.partition_point(|l| l.start < end).saturating_sub(1);
        out.blocks
            .push(block(Kind::Properties, 4, &lines[0], &lines[last]));
        i = last + 1;
    }
    // The previous line could be a paragraph's (`---` under it is a heading).
    let mut paragraph = false;
    while i < lines.len() && out.count() < MAX_ITEMS {
        let line = &lines[i];
        let (cols, trimmed) = indent(line.text);
        let blank = trimmed.trim().is_empty();
        // Fenced code: a panel, never parsed inside.
        if let Some((c, n)) = fence(trimmed) {
            let close = (i + 1..lines.len()).find(|&j| {
                let t = lines[j].text.trim_start_matches([' ', '\t']);
                fence(t).is_some_and(|(fc, fnum)| fc == c && fnum >= n)
                    && t.trim_start_matches(c as char).trim().is_empty()
            });
            let last = close.unwrap_or(lines.len() - 1);
            out.code.push(span(line, &lines[last]));
            // Mermaid slice: a closed ```mermaid fence draws its diagram.
            if let Some(close) = close.filter(|_| super::mermaid::is_mermaid(&trimmed[n..])) {
                let body = if close > i + 1 {
                    &text[lines[i + 1].start..lines[close - 1].end()]
                } else {
                    ""
                };
                out.blocks.push(block(
                    Kind::Diagram(body.to_owned()),
                    5,
                    line,
                    &lines[close],
                ));
            }
            i = last + 1;
            paragraph = false;
            continue;
        }
        // Display math: `$$` opens, a line ending in `$$` closes.
        if cols <= 3 && trimmed.starts_with("$$") {
            let after = trimmed[2..].trim_end();
            let single = after.len() >= 2 && after.ends_with("$$");
            let close = if single {
                Some(i)
            } else {
                (i + 1..lines.len().min(i + MAX_MATH_LINES))
                    .take_while(|&j| !lines[j].text.trim().is_empty())
                    .find(|&j| lines[j].text.trim_end().ends_with("$$"))
            };
            if let Some(last) = close {
                let source = &text[line.start..lines[last].end()];
                let body = source.trim();
                let tex = body[2..body.len() - 2].trim();
                if !tex.is_empty() && !tex.contains("$$") {
                    out.blocks
                        .push(block(Kind::Math(tex.to_owned()), 3, line, &lines[last]));
                    i = last + 1;
                    paragraph = false;
                    continue;
                }
            }
        }
        // Toolbar slice: an aligned paragraph, to its `</p>` line.
        if cols <= 3 && trimmed.starts_with('<') {
            let last = (i..lines.len().min(i + 200))
                .take_while(|&j| j == i || !lines[j].text.trim().is_empty())
                .find(|&j| {
                    let t = lines[j].text.trim_end().to_ascii_lowercase();
                    t.ends_with("</p>") || t.ends_with("</div>")
                })
                .filter(|&l| {
                    super::html_style::aligned(&text[line.start..lines[l].end()]).is_some()
                });
            if let Some(last) = last {
                out.blocks.push(block(Kind::Aligned, 5, line, &lines[last]));
                i = last + 1;
                paragraph = false;
                continue;
            }
        }
        // A table: a header row, a delimiter row of as many cells, rows.
        if let Some(header) = row_cells(line.text) {
            let delim = lines.get(i + 1).and_then(|d| {
                let cells = row_cells(d.text)?;
                (cells.len() == header.len())
                    .then(|| delimiter(d.text, &cells))
                    .flatten()
            });
            if let Some(align) = delim.filter(|a| a.len() <= 64) {
                let mut rows = vec![header.iter().map(|r| r.start..r.end).collect::<Vec<_>>()];
                let mut last = i + 1;
                while let Some(cells) = lines.get(last + 1).and_then(|l| row_cells(l.text)) {
                    last += 1;
                    let off = lines[last].start - line.start;
                    rows.push(cells.iter().map(|r| off + r.start..off + r.end).collect());
                }
                if rows.len() * align.len() <= MAX_TABLE_CELLS {
                    out.blocks.push(block(
                        Kind::Table(Table { align, rows }),
                        2,
                        line,
                        &lines[last],
                    ));
                }
                i = last + 1;
                paragraph = false;
                continue;
            }
        }
        // A picture or embed alone on its line.
        if !blank {
            if let Some(kind) = embed_line(line.text) {
                let tag = if matches!(kind, Kind::Picture { .. }) {
                    0
                } else {
                    1
                };
                out.blocks.push(block(kind, tag, line, line));
                i += 1;
                paragraph = false;
                continue;
            }
        }
        // A callout: `> [!kind]` and the quoted lines after it.
        if cols <= 3 {
            if let Some(body) = trimmed.strip_prefix('>') {
                let body = body.strip_prefix(' ').unwrap_or(body);
                if let Some(kind) = callout_kind(body) {
                    let mut last = i;
                    let mut marks = vec![];
                    for (j, l) in lines.iter().enumerate().skip(i) {
                        let (c, t) = indent(l.text);
                        if c > 3 || !t.starts_with('>') || (j > i && callout_kind_line(t)) {
                            break;
                        }
                        let at = l.start + l.text.len() - t.len();
                        let len = 1 + usize::from(t[1..].starts_with(' '));
                        marks.push((at..at + len, l.chars..l.end_chars()));
                        last = j;
                    }
                    let icon = line.start + line.text.len() - body.len();
                    out.callouts.push(Callout {
                        span: span(line, &lines[last]),
                        kind: kind.to_lowercase(),
                        marks,
                        icon,
                        icon_char: line.chars + line.text[..icon - line.start].chars().count(),
                    });
                    for l in &lines[i..=last] {
                        inline_math(l, &mut out.inline);
                    }
                    i = last + 1;
                    paragraph = false;
                    continue;
                }
            }
        }
        if cols <= 3 && !blank {
            if let Some(c) = rule(trimmed) {
                // `---` right under a paragraph underlines it as a heading.
                if !(c == b'-' && paragraph) {
                    out.rules.push(span(line, line));
                    i += 1;
                    paragraph = false;
                    continue;
                }
            }
        }
        // A task: `- [ ]`, `* [x]`, `1. [X]`.
        if let Some(n) = list_marker(trimmed) {
            let after = &trimmed[n..];
            let b = after.as_bytes();
            if b.len() >= 3
                && b[0] == b'['
                && matches!(b[1], b' ' | b'x' | b'X')
                && b[2] == b']'
                && matches!(b.get(3), None | Some(b' ' | b'\t'))
            {
                let start = line.start + line.text.len() - trimmed.len();
                let start_chars = line.chars + line.text[..start - line.start].chars().count();
                let end = start + n + 3;
                out.tasks.push(Task {
                    marker: start..end,
                    marker_chars: start_chars..start_chars + n + 3,
                    mark: start + n + 1,
                    done: b[1] != b' ',
                    text: (end + usize::from(b.len() > 3)).min(line.end())..line.end(),
                });
            }
        }
        inline_math(line, &mut out.inline);
        paragraph = !blank
            && !heading(trimmed)
            && list_marker(trimmed).is_none()
            && !trimmed.starts_with('>')
            && cols <= 3;
        i += 1;
    }
    out.inline.truncate(MAX_ITEMS);
    out
}

/// A quoted line that starts another callout.
fn callout_kind_line(t: &str) -> bool {
    let body = t[1..].strip_prefix(' ').unwrap_or(&t[1..]);
    callout_kind(body).is_some()
}

/// The structure of the text last laid out in one editor, kept with an
/// exact copy of that text: a comparison decides whether it still applies.
struct Cached {
    text: String,
    structure: Arc<Structure>,
}
pub(super) fn structure(ctx: &egui::Context, editor: egui::Id, text: &str) -> Arc<Structure> {
    let slot = egui::Id::new(("live_widgets_structure", editor));
    if let Some(hit) = ctx.data(|d| d.get_temp::<Arc<Cached>>(slot)) {
        if hit.text == text {
            return hit.structure.clone();
        }
    }
    let structure = Arc::new(scan(text));
    let cached = Arc::new(Cached {
        text: text.to_owned(),
        structure: structure.clone(),
    });
    ctx.data_mut(|d| d.insert_temp(slot, cached));
    structure
}

// ---------------------------------------------------------------- reveal

/// Which parts show their Markdown for these caret and selection ranges
/// (characters, sorted ends): a block or formula with the caret or either
/// end of a selection in it (its ends included), a callout line or rule a
/// range touches (as the Markdown styling shows syntax), a task box with
/// the caret or a selection's end strictly inside its marker. A selection
/// that only passes over a block keeps its widget
/// (drawn selected), so dragging a selection across a picture does not
/// change the layout under the pointer.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Revealed {
    pub blocks: Vec<bool>,
    pub tasks: Vec<bool>,
    pub rules: Vec<bool>,
    pub inline: Vec<bool>,
    /// Per callout: whether its first line shows its Markdown.
    pub callouts: Vec<bool>,
}
pub(super) fn touches(carets: &[Range<usize>], r: &Range<usize>) -> bool {
    carets.iter().any(|c| c.start <= r.end && r.start <= c.end)
}
/// The caret or an end of a selection is in `r` (ends included).
fn holds(carets: &[Range<usize>], r: &Range<usize>) -> bool {
    let within = |p: usize| r.start <= p && p <= r.end;
    carets.iter().any(|c| within(c.start) || within(c.end))
}
/// A selection covers all of `r` without an end inside it.
pub(super) fn covers(carets: &[Range<usize>], r: &Range<usize>) -> bool {
    carets.iter().any(|c| c.start < r.start && r.end < c.end)
}
/// The caret or an end of a selection is strictly inside `r`.
fn inside(carets: &[Range<usize>], r: &Range<usize>) -> bool {
    let within = |p: usize| r.start < p && p < r.end;
    carets.iter().any(|c| within(c.start) || within(c.end))
}
pub(super) fn revealed(s: &Structure, carets: &[Range<usize>]) -> Revealed {
    if carets.is_empty() {
        return Revealed {
            blocks: vec![false; s.blocks.len()],
            tasks: vec![false; s.tasks.len()],
            rules: vec![false; s.rules.len()],
            inline: vec![false; s.inline.len()],
            callouts: vec![false; s.callouts.len()],
        };
    }
    Revealed {
        blocks: s.blocks.iter().map(|b| holds(carets, &b.chars)).collect(),
        tasks: s
            .tasks
            .iter()
            .map(|t| inside(carets, &t.marker_chars))
            .collect(),
        rules: s.rules.iter().map(|r| touches(carets, &r.chars)).collect(),
        inline: s.inline.iter().map(|m| holds(carets, &m.chars)).collect(),
        callouts: s
            .callouts
            .iter()
            .map(|c| c.marks.first().is_some_and(|(_, l)| touches(carets, l)))
            .collect(),
    }
}

// ---------------------------------------------------------------- layout

/// How a run of the layout changes.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Op {
    /// Laid out as nearly nothing: no pixels, no advance, no height.
    Hide,
    /// Hidden, on a row this tall (a widget's row).
    Spacer(f32),
    /// Hidden, after this much space, on a row at least this tall.
    Inline { width: f32, height: f32 },
    /// As it is, after this much space.
    Gap(f32),
    /// Its place kept, drawn transparent (a box or line goes over it).
    Clear,
    /// A done task's words.
    Done,
    /// Centred in a taller row.
    Center,
}

fn hidden() -> TextFormat {
    TextFormat {
        // Rasterizes to no pixels at any display scale up to 4×.
        font_id: egui::FontId::proportional(0.1),
        color: Color32::TRANSPARENT,
        line_height: Some(0.0),
        ..Default::default()
    }
}

/// Change one piece of a run.
fn apply_op(piece: &mut egui::epaint::text::LayoutSection, op: Op, first: bool) {
    let f = &mut piece.format;
    match op {
        Op::Hide => {
            *f = hidden();
            piece.leading_space = 0.0;
        }
        Op::Spacer(height) => {
            *f = TextFormat {
                line_height: Some(height),
                ..hidden()
            };
            piece.leading_space = 0.0;
        }
        Op::Inline { width, height } => {
            *f = TextFormat {
                line_height: Some(height),
                ..hidden()
            };
            piece.leading_space = if first { width } else { 0.0 };
        }
        Op::Gap(width) => {
            if first {
                piece.leading_space = width;
            }
        }
        Op::Clear => {
            f.color = Color32::TRANSPARENT;
            f.background = Color32::TRANSPARENT;
            f.underline = egui::Stroke::NONE;
            f.strikethrough = egui::Stroke::NONE;
        }
        Op::Done => {
            f.color = super::theme::strike_ink();
            f.strikethrough = egui::Stroke::new(1.0, super::theme::strike_ink());
        }
        Op::Center => f.valign = egui::Align::Center,
    }
}

/// Apply layers of changes (each sorted, non-overlapping byte ranges; a
/// later layer applies after an earlier one where both cover a byte) to
/// the job's runs in one pass. Runs are split at range edges, runs that no
/// range touches are kept as they are, and the text itself is untouched.
fn restyle(job: &mut LayoutJob, layers: &[&[(Range<usize>, Op)]]) {
    let count: usize = layers.iter().map(|l| l.len()).sum();
    if count == 0 {
        return;
    }
    let mut out = Vec::with_capacity(job.sections.len() + 2 * count);
    let mut next_op = vec![0usize; layers.len()];
    for section in job.sections.drain(..) {
        let (start, end) = (section.byte_range.start, section.byte_range.end);
        let mut touched = false;
        for (layer, k) in layers.iter().zip(next_op.iter_mut()) {
            while *k < layer.len() && layer[*k].0.end <= start {
                *k += 1;
            }
            touched |= layer.get(*k).is_some_and(|(r, _)| r.start < end);
        }
        if start == end || !touched {
            out.push(section);
            continue;
        }
        let mut at = start;
        while at < end {
            let mut next = end;
            let mut covering: [Option<(Op, bool)>; 4] = [None; 4];
            for (l, (layer, k)) in layers.iter().zip(next_op.iter_mut()).enumerate() {
                while *k < layer.len() && layer[*k].0.end <= at {
                    *k += 1;
                }
                match layer.get(*k) {
                    Some((r, op)) if r.start <= at => {
                        next = next.min(r.end);
                        if l < covering.len() {
                            covering[l] = Some((*op, r.start == at));
                        }
                    }
                    Some((r, _)) => next = next.min(r.start),
                    None => {}
                }
            }
            let mut piece = section.clone();
            piece.byte_range = at..next;
            if at != start {
                // Only the first piece keeps the run's leading space.
                piece.leading_space = 0.0;
            }
            for (op, first) in covering.into_iter().flatten() {
                apply_op(&mut piece, op, first);
            }
            out.push(piece);
            at = next;
        }
    }
    job.sections = out;
}

/// Sort `ops` and drop any that overlaps the one before it.
fn tidy(ops: &mut Vec<(Range<usize>, Op)>) {
    ops.sort_by_key(|(r, _)| (r.start, r.end));
    let mut end = 0;
    ops.retain(|(r, _)| {
        let keep = r.start >= end && r.start < r.end;
        if keep {
            end = r.end;
        }
        keep
    });
}

/// The width of the first character at byte `at`.
fn first_char(text: &str, at: usize) -> usize {
    text[at..].chars().next().map_or(1, char::len_utf8)
}

/// The run of `job` holding byte `at`.
fn format_at(job: &LayoutJob, at: usize) -> Option<&TextFormat> {
    let i = job
        .sections
        .partition_point(|s| s.byte_range.end <= at)
        .min(job.sections.len().checked_sub(1)?);
    Some(&job.sections[i].format)
}

/// How an inline formula was laid out.
#[derive(Clone, Debug)]
pub(super) struct InlineLaid {
    pub width: f32,
    pub size: f32,
    /// The row height the formula asked for.
    pub height: f32,
    /// The text's own line height there.
    pub line: f32,
    /// Text ascent at `size`: where the baseline falls in a row of text.
    pub ascent: f32,
}

/// What one layout of the note left room for (read after the text box).
pub(super) struct Laid {
    pub structure: Arc<Structure>,
    pub text_len: usize,
    pub wrap: f32,
    pub body: f32,
    pub revealed: Revealed,
    /// The caret and selections the layout was made for (characters).
    pub carets: Vec<Range<usize>>,
    /// Per block: the row height kept for its widget, when drawn as one.
    pub blocks: Vec<Option<f32>>,
    pub inline: Vec<Option<InlineLaid>>,
    /// Per callout: whether its icon has room before the title.
    pub icons: Vec<bool>,
}

/// The Write view's widgets for one frame of one editor: made before the
/// text box, used by its layouter, and drawn after it.
pub(super) struct Widgets {
    pub(super) on: bool,
    pub(super) note: String,
    /// The note's path, for pictures relative to its folder.
    pub(super) path: String,
    pub(super) editor: egui::Id,
    /// The caret or selection, in characters, when the editor has focus.
    caret: Option<Range<usize>>,
    /// ⌘D selections (bytes).
    extras: Vec<Range<usize>>,
    /// A place under the text for code and callout panels.
    pub(super) background: Option<egui::layers::ShapeIdx>,
    pub(super) laid: RefCell<Option<Laid>>,
}

impl Widgets {
    pub(super) fn new(
        on: bool,
        note: &str,
        path: &str,
        editor: egui::Id,
        caret: Option<Range<usize>>,
        extras: Vec<Range<usize>>,
    ) -> Self {
        Self {
            on,
            note: note.to_owned(),
            path: path.to_owned(),
            editor,
            caret,
            extras,
            background: None,
            laid: RefCell::new(None),
        }
    }

    /// The caret, selection and ⌘D selections as character ranges.
    pub(super) fn carets(
        caret: Option<Range<usize>>,
        extras: &[Range<usize>],
        s: &Structure,
        text: &str,
    ) -> Vec<Range<usize>> {
        let mut out: Vec<Range<usize>> = caret.into_iter().collect();
        for r in extras {
            if r.end <= text.len() && text.is_char_boundary(r.start) && text.is_char_boundary(r.end)
            {
                out.push(s.char_at(text, r.start)..s.char_at(text, r.end));
            }
        }
        out
    }

    /// In the layouter, after the Markdown styling: lay each widget block
    /// out as one row of its widget's height, and the inline marks around
    /// their boxes, lines and formulas.
    pub(super) fn apply(
        &self,
        ui: &egui::Ui,
        text: &str,
        wrap: f32,
        body: f32,
        job: &mut LayoutJob,
    ) {
        *self.laid.borrow_mut() = None;
        if !self.on || text.is_empty() || text.len() > STYLE_LIMIT {
            return;
        }
        // Profiles measure an unstyled editor too.
        #[cfg(test)]
        if super::markdown_style::PLAIN_FOR_PROFILE.with(std::cell::Cell::get) {
            return;
        }
        let s = structure(ui.ctx(), self.editor, text);
        if s.is_empty() {
            return;
        }
        let carets = Self::carets(self.caret.clone(), &self.extras, &s, text);
        let revealed = revealed(&s, &carets);
        let broken = draw::broken(ui.ctx(), self.editor, text.len(), wrap);
        let mut ops: Vec<(Range<usize>, Op)> = Vec::new();
        let mut lines: Vec<(Range<usize>, Op)> = Vec::new();
        let mut done: Vec<(Range<usize>, Op)> = Vec::new();
        // Widget blocks: one row of the widget's height.
        let mut heights = Vec::with_capacity(s.blocks.len());
        let sizes = draw::sizes(ui.ctx());
        for (b, shown) in s.blocks.iter().zip(&revealed.blocks) {
            if *shown {
                heights.push(None);
                continue;
            }
            let h = draw::reserve(ui, &sizes, b, text, wrap, body, &self.path);
            let first = first_char(text, b.bytes.start);
            ops.push((b.bytes.start..b.bytes.start + first, Op::Spacer(h)));
            ops.push((b.bytes.start + first..b.bytes.end, Op::Hide));
            heights.push(Some(h));
        }
        for (t, shown) in s.tasks.iter().zip(&revealed.tasks) {
            if !*shown {
                ops.push((t.marker.clone(), Op::Clear));
                if t.done {
                    done.push((t.text.clone(), Op::Done));
                }
            }
        }
        for (r, shown) in s.rules.iter().zip(&revealed.rules) {
            if !*shown {
                ops.push((r.bytes.clone(), Op::Clear));
            }
        }
        let mut icons = Vec::with_capacity(s.callouts.len());
        for (c, header) in s.callouts.iter().zip(&revealed.callouts) {
            for (mark, line) in &c.marks {
                if !touches(&carets, line) {
                    ops.push((mark.clone(), Op::Clear));
                }
            }
            icons.push(!*header);
            if !*header {
                ops.push((c.icon..c.icon + 1, Op::Gap(ICON_GAP)));
            }
        }
        let mut inline = Vec::with_capacity(s.inline.len());
        let mut ascents = Vec::new();
        for (k, (m, shown)) in s.inline.iter().zip(&revealed.inline).enumerate() {
            let size = format_at(job, m.bytes.start).map_or(body, |f| f.font_id.size);
            let row = format_at(job, m.bytes.start)
                .and_then(|f| f.line_height)
                .unwrap_or(size * 1.3);
            let laid = (!*shown && !broken.contains(&k))
                .then(|| draw::inline_size(ui, &m.tex, size, row, &mut ascents))
                .flatten()
                .filter(|l| l.width < wrap * 0.9);
            if let Some(l) = &laid {
                let second = m.bytes.start + 1;
                let len = first_char(text, second);
                ops.push((m.bytes.start..second, Op::Hide));
                ops.push((
                    second..second + len,
                    Op::Inline {
                        width: l.width,
                        height: l.height,
                    },
                ));
                ops.push((second + len..m.bytes.end, Op::Hide));
                lines.push((m.line.clone(), Op::Center));
            }
            inline.push(laid);
        }
        drop(sizes);
        tidy(&mut lines);
        tidy(&mut done);
        tidy(&mut ops);
        restyle(job, &[&lines, &done, &ops]);
        *self.laid.borrow_mut() = Some(Laid {
            structure: s,
            text_len: text.len(),
            wrap,
            body,
            revealed,
            carets,
            blocks: heights,
            inline,
            icons,
        });
    }
}

// ---------------------------------------------------------------- edits

/// The picture line `line` with its display width set to `width` (`|300`
/// in `![[x.png|300]]` or `![alt|300](x.png)`); other text is kept.
pub(super) fn resize_source(line: &str, width: u32) -> Option<String> {
    let lead = &line[..line.len() - line.trim_start().len()];
    let tail = &line[line.trim_end().len()..];
    let t = line.trim();
    let sized = |alt: &str| -> String {
        // A trailing `|300` or `|300x200`, or the whole text being a size.
        match alt.rsplit_once('|') {
            Some((text, size)) if super::images::parse_width(size).is_some() => {
                format!("{text}|{width}")
            }
            _ if super::images::parse_width(alt).is_some() => width.to_string(),
            _ if alt.trim().is_empty() => width.to_string(),
            _ => format!("{alt}|{width}"),
        }
    };
    if let Some(inner) = t.strip_prefix("![[").and_then(|r| r.strip_suffix("]]")) {
        let new = match inner.split_once('|') {
            Some((target, alt)) => format!("{target}|{}", sized(alt)),
            None => format!("{inner}|{width}"),
        };
        return Some(format!("{lead}![[{new}]]{tail}"));
    }
    let rest = t.strip_prefix("![")?;
    let close = rest.find("](")?;
    let alt = &rest[..close];
    Some(format!(
        "{lead}![{}]({}{tail}",
        sized(alt),
        &rest[close + 2..]
    ))
}

/// The note with task box at byte `mark` ticked or cleared.
pub(super) fn toggle_task(text: &str, mark: usize, done: bool) -> Option<String> {
    let now = *text.as_bytes().get(mark)?;
    let expected = if done {
        matches!(now, b'x' | b'X')
    } else {
        now == b' '
    };
    if !expected || text.as_bytes().get(mark.wrapping_sub(1)) != Some(&b'[') {
        return None;
    }
    let mut out = text.to_owned();
    out.replace_range(mark..mark + 1, if done { " " } else { "x" });
    Some(out)
}

/// The character in `text` where a click at `(row, char)` of a table's
/// cell lands: the cell's start plus the offset into its text.
pub(super) fn cell_char(
    text: &str,
    block: &Block,
    table: &Table,
    row: usize,
    column: usize,
    offset: usize,
) -> Option<usize> {
    let cell = table.rows.get(row)?.get(column)?;
    let source = text.get(block.bytes.clone())?;
    let before = source.get(..cell.start)?.chars().count();
    let len = source.get(cell.clone())?.chars().count();
    Some(block.chars.start + before + offset.min(len))
}

#[cfg(test)]
#[path = "desktop_live_widgets_tests.rs"]
mod tests;
