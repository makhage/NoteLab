//! Display-only Markdown styling for the Write view. Headings are set at
//! heading sizes, syntax marks are muted, links read as links and code reads
//! as code, while the note stays plain text. In Live Preview, syntax that
//! only frames words (heading marks, link brackets and targets, emphasis,
//! code, strike and highlight marks) folds away on lines that are not being
//! edited: it is still in the text, drawn transparent at a hairline width. Every byte of the note appears
//! exactly once and in order in the layout, so cursor positions, selections,
//! undo and `[[` link detection see the same characters as before.
use super::theme::{
    blue, bullet_ink, code_bg, code_ink, highlight_bg, ink, mark_ink, quote_ink, strike_ink,
};
use super::{egui, Color32};
use egui::text::{LayoutJob, TextFormat};
use egui::{FontFamily, FontId, Stroke};

/// The type for one line: size, ink and line height (1.55× body text, the
/// comfortable measure for long-form writing; headings are set tighter).
#[derive(Clone, Copy)]
struct Line {
    size: f32,
    color: Color32,
    height: f32,
    /// Live Preview folds this line's framing syntax.
    fold: bool,
}
impl Line {
    fn format(self, color: Color32) -> TextFormat {
        TextFormat {
            // Settings slice: the notes' reading face.
            font_id: FontId::new(self.size, super::theme::reading_family()),
            color,
            line_height: Some(self.height),
            ..Default::default()
        }
    }
    fn text(self) -> TextFormat {
        self.format(self.color)
    }
    fn mark(self) -> TextFormat {
        self.format(mark_ink())
    }
    /// Framing syntax: muted, or folded to a transparent hairline when this
    /// line is not being edited.
    fn syntax(self) -> TextFormat {
        if self.fold {
            TextFormat {
                font_id: FontId::proportional(1.0),
                color: Color32::TRANSPARENT,
                line_height: Some(self.height),
                // Cancels most of each hairline glyph's advance, so a folded
                // link target leaves no visible gap.
                extra_letter_spacing: -0.6,
                ..Default::default()
            }
        } else {
            self.mark()
        }
    }
    /// An inline code span, on a tinted ground.
    fn code(self) -> TextFormat {
        TextFormat {
            background: code_bg(),
            ..self.block(code_ink())
        }
    }
    /// A line of a fenced block (a per-line ground would look ragged).
    fn block(self, color: Color32) -> TextFormat {
        TextFormat {
            font_id: FontId::new(self.size * 0.88, FontFamily::Monospace),
            color,
            line_height: Some(self.height),
            ..Default::default()
        }
    }
}

/// ATX heading level and the length of its marker (`## `), if this line is one.
fn heading(line: &str) -> Option<(usize, usize)> {
    let level = line.bytes().take_while(|b| *b == b'#').count();
    if !(1..=6).contains(&level) {
        return None;
    }
    match line.as_bytes().get(level) {
        None => Some((level, level)),
        Some(b' ' | b'\t') => Some((level, level + 1)),
        _ => None,
    }
}

/// Byte length of a list marker (with its space and any task box), if any.
fn list_marker(line: &str) -> Option<usize> {
    let b = line.as_bytes();
    let mut end = match b.first()? {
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
    if !matches!(b.get(end), Some(b' ' | b'\t')) {
        return None;
    }
    end += 1;
    if matches!(b.get(end..end + 4), Some(b"[ ] " | b"[x] " | b"[X] ")) {
        end += 4;
    }
    Some(end)
}

fn rule(line: &str) -> bool {
    let t = line.trim();
    let Some(first) = t.bytes().next() else {
        return false;
    };
    matches!(first, b'-' | b'*' | b'_')
        && t.bytes().filter(|b| *b == first).count() >= 3
        && t.bytes().all(|b| b == first || b == b' ' || b == b'\t')
}

/// Notes larger than this are shown as plain text: styling is a display
/// aid, and very large notes keep the old editor's per-frame cost.
const STYLE_LIMIT: usize = 512 * 1024;
/// At most this many styled runs; the rest of the note is plain text. This
/// bounds the layout description egui keeps with each laid-out note.
const MAX_SECTIONS: usize = 16_384;

/// The layout being built, with the parsing work done so far (bytes
/// examined), which tests bound to a small multiple of the note length.
struct Builder {
    job: LayoutJob,
    work: usize,
}
impl Builder {
    fn push(&mut self, text: &str, format: TextFormat) {
        if !text.is_empty() {
            self.job.append(text, 0.0, format);
        }
    }
    fn full(&self) -> bool {
        self.job.sections.len() >= MAX_SECTIONS
    }
}

/// Which lines show their framing syntax.
enum Reveal {
    /// Source mode: every line.
    All,
    /// Live Preview: only lines touching this byte range (cursor/selection).
    Around(std::ops::Range<usize>),
    /// Live Preview with no caret: none.
    Nothing,
}
impl Reveal {
    fn shows(&self, start: usize, end: usize) -> bool {
        match self {
            Reveal::All => true,
            Reveal::Around(r) => start <= r.end && r.start <= end,
            Reveal::Nothing => false,
        }
    }
}

/// Give `ranges` (sorted, non-overlapping byte ranges of the job's text) a
/// background, `current` a stronger one: find-in-note highlights. Sections
/// are split at range edges; the text itself is untouched.
pub(super) fn mark_ranges(job: &mut LayoutJob, ranges: &[std::ops::Range<usize>], current: usize) {
    if ranges.is_empty() {
        return;
    }
    let match_bg = super::theme::pick((255, 233, 150), (92, 76, 20));
    let current_bg = super::theme::pick((255, 196, 80), (160, 116, 24));
    let mut out = Vec::with_capacity(job.sections.len() + 2 * ranges.len());
    let mut r = 0;
    for section in job.sections.drain(..) {
        let (mut at, end) = (section.byte_range.start, section.byte_range.end);
        while at < end {
            while r < ranges.len() && ranges[r].end <= at {
                r += 1;
            }
            let (next, background) = match ranges.get(r) {
                Some(m) if m.start <= at => (
                    m.end.min(end),
                    Some(if r == current { current_bg } else { match_bg }),
                ),
                Some(m) => (m.start.min(end), None),
                None => (end, None),
            };
            let mut piece = section.clone();
            piece.byte_range = at..next;
            if let Some(bg) = background {
                piece.format.background = bg;
            }
            out.push(piece);
            at = next;
        }
        if section.byte_range.is_empty() {
            out.push(section);
        }
    }
    job.sections = out;
}

/// Underline `ranges` (sorted byte ranges of the job's text) in red, for
/// misspelled words. The text and its other styling are unchanged.
pub(super) fn underline_ranges(job: &mut LayoutJob, ranges: &[std::ops::Range<usize>]) {
    if ranges.is_empty() {
        return;
    }
    let stroke = egui::Stroke::new(1.2, super::theme::pick((214, 58, 58), (240, 110, 110)));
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
            let (next, marked) = match ranges.get(r) {
                Some(m) if m.start <= at => (m.end.min(end), true),
                Some(m) => (m.start.min(end), false),
                None => (end, false),
            };
            let mut piece = section.clone();
            piece.byte_range = at..next;
            if marked {
                piece.format.underline = stroke;
            }
            out.push(piece);
            at = next;
        }
    }
    job.sections = out;
}

/// Whether the Write view shows Markdown source instead of Live Preview
/// (for this session).
pub(super) fn source_mode(ctx: &egui::Context) -> bool {
    ctx.data(|d| d.get_temp::<bool>(egui::Id::new("write_source_mode")))
        .unwrap_or(false)
}
pub(super) fn set_source_mode(ctx: &egui::Context, on: bool) {
    ctx.data_mut(|d| d.insert_temp(egui::Id::new("write_source_mode"), on));
}

/// Lay out a note for the editor at `body` points, wrapped at `wrap_width`,
/// with all syntax shown (Source mode).
pub(super) fn layout(text: &str, body: f32, wrap_width: f32) -> LayoutJob {
    layout_counted(text, body, wrap_width, &Reveal::All).0
}

/// Live Preview: syntax shows on the lines touched by `cursor` (a character
/// range; `None` when the editor has no caret) and folds elsewhere.
pub(super) fn live(
    text: &str,
    body: f32,
    wrap_width: f32,
    cursor: Option<std::ops::Range<usize>>,
) -> LayoutJob {
    let reveal = match cursor {
        None => Reveal::Nothing,
        Some(chars) => {
            // One pass from character to byte offsets.
            let mut bytes = text.char_indices().map(|(b, _)| b).chain([text.len()]);
            let start = bytes.nth(chars.start).unwrap_or(text.len());
            let end = bytes
                .nth(chars.end.saturating_sub(chars.start + 1))
                .filter(|_| chars.end > chars.start)
                .unwrap_or(start);
            Reveal::Around(start..end.max(start))
        }
    };
    layout_counted(text, body, wrap_width, &reveal).0
}

#[cfg(test)]
thread_local! {
    /// Profiles only: lay the note out as one plain run, like an unstyled
    /// editor, to measure what styling adds.
    pub(super) static PLAIN_FOR_PROFILE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

fn layout_counted(text: &str, body: f32, wrap_width: f32, reveal: &Reveal) -> (LayoutJob, usize) {
    // Settings slice: the notes' text size.
    let body = body * super::theme::text_scale();
    let mut out = Builder {
        job: LayoutJob::default(),
        work: 0,
    };
    out.job.wrap.max_width = wrap_width;
    let source = Line {
        size: body,
        color: ink(),
        height: (body * 1.55).round(),
        fold: false,
    };
    let plain = source;
    #[cfg(test)]
    let plain_for_profile = PLAIN_FOR_PROFILE.with(std::cell::Cell::get);
    #[cfg(not(test))]
    let plain_for_profile = false;
    // An empty note still needs one section so the caret has a height.
    if text.is_empty() || text.len() > STYLE_LIMIT || plain_for_profile {
        out.job.append(text, 0.0, plain.text());
        return (out.job, out.work);
    }
    let mut fenced: Option<u8> = None;
    // Render slice: a fenced block's colours (its start, runs, next run).
    let mut code: Option<(usize, std::sync::Arc<Vec<super::syntax::Span>>, usize)> = None;
    // Front matter (YAML properties) is shown as a quiet block, not Markdown.
    let front_matter_end = crate::tags::front_matter(text).map_or(0, |(_, end)| end);
    let mut line_start = 0;
    for whole in text.split_inclusive('\n') {
        let start = line_start;
        line_start += whole.len();
        let plain = Line {
            fold: !reveal.shows(start, start + whole.trim_end_matches('\n').len()),
            ..source
        };
        if out.full() {
            // Everything not yet laid out, unstyled but complete.
            let rest = &text[out.job.text.len()..];
            out.push(rest, plain.text());
            break;
        }
        // Line classification makes a few passes over the line.
        out.work += 4 * whole.len();
        let (line, newline) = match whole.strip_suffix('\n') {
            Some(line) => (line, "\n"),
            None => (whole, ""),
        };
        let content = line.trim_start_matches([' ', '\t']);
        let indent = &line[..line.len() - content.len()];
        let fence = content
            .bytes()
            .next()
            .filter(|b| matches!(b, b'`' | b'~'))
            .filter(|b| content.bytes().take_while(|c| c == b).count() >= 3);
        let mut style = plain;
        if start < front_matter_end {
            out.push(line, plain.block(mark_ink()));
        } else if let Some(open) = fenced {
            if fence == Some(open) {
                fenced = None;
                code = None;
                out.push(line, plain.block(mark_ink()));
            } else if let Some((block, spans, next)) = &mut code {
                super::syntax::append_line(
                    &mut out.job,
                    line,
                    start - *block,
                    spans,
                    next,
                    &plain.block(code_ink()),
                );
            } else {
                out.push(line, plain.block(code_ink()));
            }
        } else if let Some(mark) = fence {
            fenced = Some(mark);
            out.push(line, plain.block(mark_ink()));
            // Render slice: colour the block by its language.
            let lang = super::syntax::language(content.trim_start_matches(mark as char));
            if lang != super::syntax::Lang::Plain {
                let rest = &text[line_start..];
                let mut end = rest.len();
                let mut at = 0;
                for l in rest.split_inclusive('\n') {
                    let c = l.trim_start_matches([' ', '\t']);
                    if c.bytes().next() == Some(mark)
                        && c.bytes().take_while(|b| *b == mark).count() >= 3
                    {
                        end = at;
                        break;
                    }
                    at += l.len();
                }
                out.work += end;
                let spans = super::syntax::cached(&rest[..end], lang);
                code = Some((line_start, spans, 0));
            }
        } else if content.starts_with('|') {
            // Table rows: pipes and the alignment row are syntax.
            out.push(indent, plain.text());
            if content
                .bytes()
                .all(|b| matches!(b, b'|' | b':' | b'-' | b' ' | b'\t'))
            {
                out.push(content, plain.mark());
            } else {
                let mut at = 0;
                for cell in content.split_inclusive('|') {
                    if out.full() {
                        out.push(&content[at..], plain.text());
                        break;
                    }
                    at += cell.len();
                    match cell.strip_suffix('|') {
                        Some(text) => {
                            inline(&mut out, text, plain);
                            out.push("|", plain.mark());
                        }
                        None => inline(&mut out, cell, plain),
                    }
                }
            }
        } else if let Some((level, marker)) = heading(line) {
            let scale = [1.6, 1.35, 1.18, 1.06, 1.0, 1.0][level - 1];
            style = Line {
                size: (body * scale).round(),
                color: ink(),
                height: (body * scale * 1.3).round(),
                fold: plain.fold,
            };
            out.push(&line[..marker], style.syntax());
            inline(&mut out, &line[marker..], style);
        } else if rule(line) {
            out.push(line, plain.mark());
        } else if let Some(rest) = content.strip_prefix('>') {
            out.push(indent, plain.text());
            let space = usize::from(rest.starts_with(' '));
            out.push(&content[..1 + space], plain.mark());
            style = Line {
                color: quote_ink(),
                ..plain
            };
            let body = &rest[space..];
            // A callout header: `[!kind]` folds like syntax; the title takes
            // the callout's colour.
            let callout = body
                .strip_prefix("[!")
                .and_then(|r| r.find(']').map(|i| (&r[..i], 2 + i + 1)))
                .filter(|(kind, _)| {
                    !kind.is_empty()
                        && kind.len() <= 40
                        && kind
                            .chars()
                            .all(|c| c.is_alphanumeric() || c == '-' || c == '_')
                });
            if let Some((kind, marker)) = callout {
                let marker = marker
                    + body[marker..]
                        .bytes()
                        .take_while(|b| matches!(b, b'+' | b'-' | b' '))
                        .count();
                let accent = super::reader::callout_color(&kind.to_lowercase());
                if body[marker..].trim().is_empty() {
                    // No title: the kind itself is the heading.
                    out.push(
                        &body[..marker],
                        Line {
                            color: accent,
                            ..plain
                        }
                        .text(),
                    );
                } else {
                    out.push(&body[..marker], plain.syntax());
                }
                inline(
                    &mut out,
                    &body[marker..],
                    Line {
                        color: accent,
                        ..plain
                    },
                );
            } else {
                inline(&mut out, body, style);
            }
        } else if let Some(marker) = list_marker(content) {
            out.push(indent, plain.text());
            out.push(&content[..marker], plain.format(bullet_ink()));
            inline(&mut out, &content[marker..], plain);
        } else {
            inline(&mut out, line, plain);
        }
        out.push(newline, style.text());
    }
    // Render slice: `%%comments%%` dimmed.
    super::render::text::dim_comments(&mut out.job, text, mark_ink());
    (out.job, out.work)
}

/// Closing delimiters the inline pass looks for.
const PATTERNS: [&[u8]; 15] = [
    b"`", b"]]", b"]", b")", b"*", b"**", b"_", b"__", b"~~", b"==", b"</mark>",
    // Toolbar slice: the tags it writes.
    b"</span>", b"</u>", b"</sup>", b"</sub>",
];

/// The next occurrence of each closing delimiter at or after a position.
/// Within one line every lookup of a kind starts at or after the previous
/// one, and a remembered answer stays valid until the lookup passes it, so
/// each kind examines any byte at most once: the pass is linear even for
/// long lines of unmatched brackets or emphasis marks.
struct Closers {
    /// Per pattern: where the last search started and what it found.
    last: [(usize, Option<usize>); PATTERNS.len()],
}
impl Closers {
    fn new() -> Self {
        Self {
            last: [(usize::MAX, None); PATTERNS.len()],
        }
    }
    fn find(&mut self, b: &[u8], kind: usize, from: usize, work: &mut usize) -> Option<usize> {
        let (searched, found) = self.last[kind];
        if searched != usize::MAX && from >= searched && found.is_none_or(|f| f >= from) {
            return found;
        }
        let pattern = PATTERNS[kind];
        let mut at = from;
        let found = loop {
            if at + pattern.len() > b.len() {
                break None;
            }
            *work += 1;
            if &b[at..at + pattern.len()] == pattern {
                break Some(at);
            }
            at += 1;
        };
        self.last[kind] = (from, found);
        found
    }
}

/// Inline marks within one line: `code`, [[wiki links]], [text](target),
/// **strong**, *emphasis*, ~~strikethrough~~, ==highlight== and #tags.
/// Delimiters are ASCII, so every cut falls on a character boundary.
fn inline(out: &mut Builder, s: &str, line: Line) {
    let b = s.as_bytes();
    let mut closers = Closers::new();
    let mut start = 0;
    let mut i = 0;
    while i < b.len() {
        if out.full() {
            break;
        }
        // Toolbar slice: coloured spans, `<u>`, `<sup>`, `<sub>`, `<p align>`.
        if b[i] == b'<' && b.get(i + 1) != Some(&b'm') {
            if let Some(next) = toolbar_tag(out, s, i, start, line, &mut closers) {
                start = next;
                i = next;
                continue;
            }
        }
        out.work += 1;
        let work = &mut out.work;
        let matched = match b[i] {
            b'`' => closers.find(b, 0, i + 1, work).map(|end| {
                vec![
                    (i + 1, line.syntax()),
                    (end, line.code()),
                    (end + 1, line.syntax()),
                ]
            }),
            b'[' if b.get(i + 1) == Some(&b'[') => closers.find(b, 1, i + 2, work).map(|end| {
                vec![
                    (i + 2, line.syntax()),
                    (end, line.format(blue())),
                    (end + 2, line.syntax()),
                ]
            }),
            b'[' => closers.find(b, 2, i + 1, work).and_then(|label| {
                (b.get(label + 1) == Some(&b'('))
                    .then(|| closers.find(b, 3, label + 2, work))
                    .flatten()
                    .map(|end| {
                        vec![
                            (i + 1, line.syntax()),
                            (label, line.format(blue())),
                            (end + 1, line.syntax()),
                        ]
                    })
            }),
            c @ (b'*' | b'_' | b'~' | b'=') => {
                let double = b.get(i + 1) == Some(&c);
                let open = if double { 2 } else { 1 };
                let word_inside = i > 0 && b[i - 1].is_ascii_alphanumeric();
                let usable = match c {
                    b'*' => true,
                    b'_' => !word_inside,
                    _ => double,
                };
                let after = i + open;
                let starts_word = b.get(after).is_some_and(|n| !n.is_ascii_whitespace());
                let kind = match (c, double) {
                    (b'*', false) => 4,
                    (b'*', true) => 5,
                    (b'_', false) => 6,
                    (b'_', true) => 7,
                    (b'~', _) => 8,
                    _ => 9,
                };
                let close = if usable && starts_word {
                    closers.find(b, kind, after, work).filter(|&at| {
                        at > after
                            && !b[at - 1].is_ascii_whitespace()
                            && (double || b.get(at + 1) != Some(&c))
                    })
                } else {
                    None
                };
                close.map(|at| {
                    let mut inner = line.text();
                    match (c, double) {
                        (b'~', _) => inner.strikethrough = Stroke::new(1.0, strike_ink()),
                        (b'=', _) => inner.background = highlight_bg(),
                        (_, false) => inner.italics = true,
                        (_, true) => {}
                    }
                    // Strong text has no bold face to show, so its marks stay.
                    let marks = if double && matches!(c, b'*' | b'_') {
                        line.mark()
                    } else {
                        line.syntax()
                    };
                    vec![(after, marks.clone()), (at, inner), (at + open, marks)]
                })
            }
            // Editing slice: `<mark class="red">text</mark>` in its colour.
            b'<' if b.get(i + 1) == Some(&b'm') => {
                super::highlight::tag_at(&s[i..]).and_then(|(color, len)| {
                    let inner = i + len;
                    closers.find(b, 10, inner, work).map(|end| {
                        let mut marked = line.text();
                        marked.background = match color {
                            Some(c) => c.fill(),
                            // Toolbar slice: `<mark style="background: …">`.
                            None => super::html_style::raw_mark_ground(&s[i..inner])
                                .map_or_else(highlight_bg, super::html_style::ground_under_ink),
                        };
                        vec![
                            (inner, line.syntax()),
                            (end, marked),
                            (end + 7, line.syntax()),
                        ]
                    })
                })
            }
            b'#' if (i == 0 || b[i - 1].is_ascii_whitespace())
                && b.get(i + 1)
                    .is_some_and(|n| n.is_ascii_alphabetic() || *n >= 0x80) =>
            {
                // The loop resumes after the tag, so this scan is not repeated.
                let end = s[i..]
                    .find(|ch: char| ch.is_whitespace() || ",.;:!?()[]{}\"'".contains(ch))
                    .map_or(s.len(), |at| i + at);
                *work += end - i;
                Some(vec![(end, line.format(bullet_ink()))])
            }
            _ => None,
        };
        match matched {
            Some(parts) => {
                out.push(&s[start..i], line.text());
                let mut from = i;
                for (to, format) in parts {
                    out.push(&s[from..to], format);
                    from = to;
                }
                start = from;
                i = from;
            }
            None => i += 1,
        }
    }
    out.push(&s[start..], line.text());
}

thread_local! {
    /// Toolbar slice: tags being styled inside one another.
    static TAG_DEPTH: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Toolbar slice: a tag the toolbar writes, at byte `i` of the line `s`
/// (text from `start` not yet laid out): the tags as framing syntax, the
/// text between them styled (and its own Markdown kept). Returns where to
/// go on, or `None` to leave `<` as text. Other tags stay as they were.
fn toolbar_tag(
    out: &mut Builder,
    s: &str,
    i: usize,
    start: usize,
    line: Line,
    closers: &mut Closers,
) -> Option<usize> {
    let end = s.as_bytes()[i..]
        .iter()
        .take(200)
        .position(|c| *c == b'>')
        .map(|p| i + p + 1)?;
    out.work += end - i;
    let raw = &s[i..end];
    let tag = super::reader::parse_tag(raw)?;
    let aligned = super::html_style::tag_align(&tag).is_some();
    if aligned || (tag.closing && matches!(tag.name.as_str(), "p" | "div")) {
        out.push(&s[start..i], line.text());
        out.push(raw, line.syntax());
        return Some(end);
    }
    let kind = match tag.name.as_str() {
        _ if tag.closing => return None,
        "span" => 11,
        "u" => 12,
        "sup" => 13,
        "sub" => 14,
        _ => return None,
    };
    let colors = super::html_style::span_colors(&tag);
    if kind == 11 && colors.is_none() || TAG_DEPTH.with(std::cell::Cell::get) >= 4 {
        return None;
    }
    let close = closers.find(s.as_bytes(), kind, end, &mut out.work)?;
    out.push(&s[start..i], line.text());
    out.push(raw, line.syntax());
    let first = out.job.sections.len();
    let colors = colors.unwrap_or_default();
    let inner = Line {
        color: colors
            .text
            .map_or(line.color, super::html_style::text_on_paper),
        ..line
    };
    TAG_DEPTH.with(|d| d.set(d.get() + 1));
    inline(out, &s[end..close], inner);
    TAG_DEPTH.with(|d| d.set(d.get() - 1));
    let ground = colors.ground.map(super::html_style::ground_under_ink);
    for section in &mut out.job.sections[first..] {
        let f = &mut section.format;
        if f.color == Color32::TRANSPARENT {
            continue;
        }
        match kind {
            12 => f.underline = Stroke::new(1.0, f.color),
            13 | 14 => {
                f.font_id.size = (f.font_id.size * 0.72).round().max(6.0);
                f.valign = if kind == 13 {
                    egui::Align::TOP
                } else {
                    egui::Align::BOTTOM
                };
            }
            _ => {
                if let Some(g) = ground {
                    f.background = g;
                }
            }
        }
    }
    let close_len = PATTERNS[kind].len();
    out.push(&s[close..close + close_len], line.syntax());
    Some(close + close_len)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sections(text: &str) -> Vec<(String, f32, Color32, bool)> {
        let job = layout(text, 16.0, 600.0);
        job.sections
            .iter()
            .map(|s| {
                (
                    job.text[s.byte_range.clone()].to_owned(),
                    s.format.font_id.size,
                    s.format.color,
                    s.format.italics,
                )
            })
            .collect()
    }

    #[test]
    fn styling_never_changes_the_text_and_covers_every_byte_once() {
        let samples = [
            "",
            "plain",
            "# Title\n\nBody with **strong**, *em*, `code`, [[Note|alias]] and [a](b.md).\n",
            "## Two\n- item\n  1. nested [ ] x\n- [x] done\n> quote *em\n---\n",
            "```rust\nlet a = `x`;\n```\nafter ~~gone~~ ==marked== #tag snake_case_name\n",
            "unclosed ** and ` and [[ and [x]( and _ and ~~\n",
            "Ünïcødé — “quotes” **bøld** *ëm* #tåg [[Ñote]] `cødé`\r\n",
            "####### seven\n#nospace\n\n\n",
            "| a | `b|c` |\n|:--|--:|\n| [[x]] | **y** |",
        ];
        for text in samples {
            let job = layout(text, 16.0, 500.0);
            assert_eq!(job.text, text);
            let mut at = 0;
            for s in &job.sections {
                assert_eq!(s.byte_range.start, at, "{text:?}");
                assert!(text.is_char_boundary(s.byte_range.end));
                at = s.byte_range.end;
            }
            assert_eq!(at, text.len());
            assert!(!job.sections.is_empty());
        }
    }

    #[test]
    fn markdown_structure_is_visible() {
        let s = sections("# Title\nA [[Link]] and *em* `c`\n");
        assert_eq!(s[0], ("# ".into(), 26.0, mark_ink(), false));
        assert_eq!(s[1], ("Title".into(), 26.0, ink(), false));
        let find = |t: &str| s.iter().find(|x| x.0 == t).unwrap().clone();
        assert_eq!(find("Link").2, blue());
        assert_eq!(find("[[").2, mark_ink());
        assert!(find("em").3);
        assert_eq!(find("c").2, code_ink());
        assert_eq!(find("A ").1, 16.0);
        // Identifiers keep their underscores as text.
        let s = sections("snake_case_name\n");
        assert_eq!(s[0].0, "snake_case_name");
        // A fenced block is code until its closing fence, whatever it contains.
        let s = sections("```\n# not a heading\n```\n# heading\n");
        assert!(s
            .iter()
            .any(|x| x.0 == "# not a heading" && x.2 == code_ink()));
        assert!(s.iter().any(|x| x.0 == "```" && x.2 == mark_ink()));
        assert!(s.iter().any(|x| x.0 == "heading" && x.1 == 26.0));
        // Table pipes and the alignment row are muted; cells keep their marks.
        let s = sections("| a | [[b]] |\n|:--|--:|\n");
        assert!(s.iter().filter(|x| x.0 == "|").all(|x| x.2 == mark_ink()));
        assert!(s.iter().any(|x| x.0 == "b" && x.2 == blue()));
        assert!(s.iter().any(|x| x.0 == "|:--|--:|" && x.2 == mark_ink()));
    }

    /// Text preserved exactly, in contiguous runs on character boundaries.
    fn assert_faithful(text: &str, job: &LayoutJob) {
        assert_eq!(job.text, text);
        assert!(!job.sections.is_empty());
        let mut at = 0;
        for s in &job.sections {
            assert_eq!(s.byte_range.start, at, "{text:?}");
            assert!(text.is_char_boundary(s.byte_range.end), "{text:?}");
            at = s.byte_range.end;
        }
        assert_eq!(at, text.len());
    }

    #[test]
    fn parsing_work_stays_linear_on_long_unmatched_lines() {
        for (unit, repeats) in [
            ("[", 60_000),
            ("[[", 30_000),
            ("[a](", 15_000),
            ("[a] ", 15_000),
            ("](", 30_000),
            ("*a", 30_000),
            ("* a", 20_000),
            ("**a", 20_000),
            ("_a ", 20_000),
            (" __a", 15_000),
            ("~~a", 20_000),
            ("==a", 20_000),
            ("`a", 30_000),
            ("é[ü*", 15_000),
            ("#tág ", 12_000),
            ("| [ ", 15_000),
            ("# [[", 15_000),
            ("> *_[", 12_000),
        ] {
            let text = unit.repeat(repeats);
            // Live Preview with no caret folds the most syntax: the worst case.
            let (job, work) = layout_counted(&text, 16.0, 500.0, &Reveal::Nothing);
            assert_faithful(&text, &job);
            // A small multiple of the length; the previous suffix searches
            // examined on the order of length² / 2 bytes here.
            assert!(
                work <= 12 * text.len(),
                "{unit:?}: {work} bytes examined for {} bytes",
                text.len()
            );
        }
    }

    #[test]
    fn styled_runs_and_note_size_are_bounded_with_complete_plain_fallback() {
        for text in [
            "`a`".repeat(20_000),
            "`a`\n".repeat(20_000),
            "| `a` ".repeat(12_000),
            "*a* [[b]] ".repeat(6_000),
        ] {
            let job = layout(&text, 16.0, 500.0);
            assert_faithful(&text, &job);
            assert!(
                job.sections.len() <= MAX_SECTIONS + 8,
                "{}",
                job.sections.len()
            );
        }
        let large = "# Heading [[link]] *em*\n".repeat(STYLE_LIMIT / 20);
        assert!(large.len() > STYLE_LIMIT);
        let job = layout(&large, 16.0, 500.0);
        assert_faithful(&large, &job);
        assert_eq!(job.sections.len(), 1);
    }

    #[test]
    fn generated_markdown_and_utf8_mixtures_are_always_preserved() {
        const TOKENS: [&str; 26] = [
            "[",
            "]",
            "(",
            ")",
            "[[",
            "]]",
            "`",
            "*",
            "_",
            "~",
            "=",
            "#",
            "|",
            "é",
            "日本",
            "👩‍🔬",
            " ",
            "\n",
            "a",
            "> ",
            "- ",
            "1. ",
            "```",
            "\t",
            "\r\n",
            "[x] ",
        ];
        let mut seed = 0x2545_f491_4f6c_dd1du64;
        let mut next = |n: usize| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed % n as u64) as usize
        };
        for _ in 0..3_000 {
            let length = next(48);
            let text: String = (0..length).map(|_| TOKENS[next(TOKENS.len())]).collect();
            let (job, work) = layout_counted(&text, 16.0, 300.0, &Reveal::All);
            assert_faithful(&text, &job);
            // Live Preview around a seeded caret or selection.
            let chars = text.chars().count();
            let (a, b) = (next(chars + 1), next(chars + 1));
            assert_faithful(&text, &live(&text, 16.0, 300.0, Some(a.min(b)..a.max(b))));
            assert_faithful(&text, &live(&text, 16.0, 300.0, None));
            assert!(work <= 12 * text.len() + 1, "{text:?}");
        }
    }

    fn runs(job: &LayoutJob) -> Vec<(String, bool)> {
        job.sections
            .iter()
            .map(|s| {
                (
                    job.text[s.byte_range.clone()].to_owned(),
                    s.format.color == Color32::TRANSPARENT && s.format.font_id.size <= 1.0,
                )
            })
            .collect()
    }
    fn folded(job: &LayoutJob, text: &str) -> bool {
        runs(job).iter().any(|(t, f)| t == text && *f)
    }
    fn shown(job: &LayoutJob, text: &str) -> bool {
        runs(job).iter().any(|(t, f)| t == text && !*f)
    }

    #[test]
    fn live_preview_folds_framing_syntax_except_where_the_caret_is() {
        let text = "# Title\nA [[Link]] *em* `c` **b** [l](t.md)\n> quote\n- item\n";
        // No caret: framing syntax folds on every line; the words stay.
        let job = live(text, 16.0, 600.0, None);
        assert_faithful(text, &job);
        for syntax in ["# ", "[[", "]]", "*", "`", "[", "](t.md)"] {
            assert!(folded(&job, syntax), "{syntax:?} should fold");
        }
        for words in ["Title", "Link", "em", "c", "l"] {
            assert!(shown(&job, words), "{words:?} should show");
        }
        // Strong marks, quotes and list markers stay visible.
        for kept in ["**", "> ", "- "] {
            assert!(shown(&job, kept), "{kept:?} should stay");
        }
        // A caret on the second line shows that line's syntax only.
        let second = text.find('A').unwrap();
        let job = live(text, 16.0, 600.0, Some(second + 3..second + 3));
        assert!(shown(&job, "[[") && shown(&job, "](t.md)") && shown(&job, "`"));
        assert!(folded(&job, "# "));
        // A caret at the end of the heading (before its newline) shows it.
        let job = live(text, 16.0, 600.0, Some(7..7));
        assert!(shown(&job, "# ") && folded(&job, "[["));
        // A selection across both lines shows both.
        let job = live(text, 16.0, 600.0, Some(2..second + 2));
        assert!(shown(&job, "# ") && shown(&job, "[["));
        // Character offsets, not bytes: a caret after multibyte text.
        let text = "Ünï 🌳 [[x]]\n# H\n";
        let job = live(text, 16.0, 600.0, Some(4..4));
        assert!(shown(&job, "[[") && folded(&job, "# "));
        // Source view shows everything.
        assert!(shown(&layout(text, 16.0, 600.0), "# "));
    }
}
