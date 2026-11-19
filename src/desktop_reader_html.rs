//! Render slice, in the reader: a safe subset of HTML, `<details>`,
//! inline footnotes (`^[text]`), task box offsets and the footnote list.
//!
//! HTML policy: `<br>`, `<b>`/`<strong>`, `<i>`/`<em>`, `<u>`, `<s>`,
//! `<mark>`, `<sub>`, `<sup>`, `<kbd>`, `<code>`, `<details>`/`<summary>`,
//! `<span>` and `<div>` (their text only), `<img src>` for pictures in the
//! notebook and `<a href>` to web pages are drawn; every other tag shows as
//! the text it is. Nothing is run and nothing remote is fetched.
use super::*;
use std::cell::RefCell;

/// Longest tag read as a tag; longer ones stay text.
const MAX_TAG: usize = 4096;
/// `<details>` nesting kept; deeper ones are flattened.
const MAX_DETAILS: usize = 16;
/// Inline footnotes per note, at most.
const MAX_NOTES: usize = 1024;
/// How far a `^[` looks for its `]`, in spans.
const NOTE_REACH: usize = 64;

// ---------------------------------------------------------------- tags

/// One HTML tag, as written.
#[derive(Debug, PartialEq, Eq)]
pub(in crate::desktop) struct HtmlTag {
    pub name: String,
    pub closing: bool,
    pub attrs: Vec<(String, String)>,
}
impl HtmlTag {
    pub fn attr(&self, name: &str) -> Option<&str> {
        self.attrs
            .iter()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.as_str())
    }
}
/// A whole tag (`<b>`, `</a>`, `<img src="x.png" />`), or `None` when the
/// text is not exactly one tag.
pub(in crate::desktop) fn parse_tag(source: &str) -> Option<HtmlTag> {
    let s = source.trim();
    if s.len() > MAX_TAG || !s.starts_with('<') || !s.ends_with('>') {
        return None;
    }
    let inner = s[1..s.len() - 1].trim_end_matches('/').trim();
    let (closing, inner) = match inner.strip_prefix('/') {
        Some(rest) => (true, rest.trim_start()),
        None => (false, inner),
    };
    let name_len = inner
        .bytes()
        .take_while(|b| b.is_ascii_alphanumeric() || *b == b'-')
        .count();
    if name_len == 0 || !inner.as_bytes()[0].is_ascii_alphabetic() {
        return None;
    }
    let name = inner[..name_len].to_ascii_lowercase();
    let mut attrs = Vec::new();
    let b = inner.as_bytes();
    let mut i = name_len;
    while i < b.len() {
        if b[i].is_ascii_whitespace() {
            i += 1;
            continue;
        }
        let start = i;
        while i < b.len() && !b[i].is_ascii_whitespace() && b[i] != b'=' {
            i += 1;
        }
        let key = inner[start..i].to_ascii_lowercase();
        while i < b.len() && b[i].is_ascii_whitespace() {
            i += 1;
        }
        let mut value = String::new();
        if b.get(i) == Some(&b'=') {
            i += 1;
            while i < b.len() && b[i].is_ascii_whitespace() {
                i += 1;
            }
            match b.get(i) {
                Some(&q @ (b'"' | b'\'')) => {
                    let end = inner[i + 1..]
                        .find(q as char)
                        .map_or(b.len(), |p| i + 1 + p);
                    value = inner[i + 1..end].to_owned();
                    i = (end + 1).min(b.len());
                }
                _ => {
                    let start = i;
                    while i < b.len() && !b[i].is_ascii_whitespace() {
                        i += 1;
                    }
                    value = inner[start..i].to_owned();
                }
            }
        }
        if !key.is_empty() && attrs.len() < 32 {
            attrs.push((key, decode_entities(&value)));
        }
    }
    Some(HtmlTag {
        name,
        closing,
        attrs,
    })
}

/// `&amp;`, `&lt;`, `&#39;`, `&#x41;` and a few named ones; others stay.
pub(in crate::desktop) fn decode_entities(text: &str) -> String {
    if !text.contains('&') {
        return text.to_owned();
    }
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let end = rest.as_bytes().iter().take(12).position(|&c| c == b';');
        let decoded = end.and_then(|end| {
            let name = &rest[1..end];
            let c = match name {
                "amp" => Some('&'),
                "lt" => Some('<'),
                "gt" => Some('>'),
                "quot" => Some('"'),
                "apos" | "#39" => Some('\''),
                "nbsp" => Some('\u{a0}'),
                "mdash" => Some('—'),
                "ndash" => Some('–'),
                "hellip" => Some('…'),
                "copy" => Some('©'),
                _ => name
                    .strip_prefix("#x")
                    .or_else(|| name.strip_prefix("#X"))
                    .and_then(|h| u32::from_str_radix(h, 16).ok())
                    .or_else(|| name.strip_prefix('#').and_then(|d| d.parse().ok()))
                    .and_then(char::from_u32)
                    .filter(|c| !c.is_control() || *c == '\n'),
            }?;
            Some((c, end + 1))
        });
        match decoded {
            Some((c, len)) => {
                out.push(c);
                rest = &rest[len..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// Web links only: anything else (scripts, files, data) is not a link.
pub(in crate::desktop) fn safe_href(href: &str) -> Option<&str> {
    let h = href.trim();
    let lower = h.get(..8).unwrap_or(h).to_ascii_lowercase();
    (lower.starts_with("https://") || lower.starts_with("http://")).then_some(h)
}

/// Apply an inline tag to the run being built. False when the tag is not
/// in the subset (the caller shows it as text).
pub(super) fn inline_tag(inl: &mut Inlines, source: &str) -> bool {
    let s = source.trim();
    if s.starts_with("<!--") && s.ends_with("-->") {
        // An HTML comment is hidden, as in a browser.
        return true;
    }
    let Some(tag) = parse_tag(s) else {
        return false;
    };
    let step = |n: &mut usize, closing: bool| {
        if closing {
            *n = n.saturating_sub(1);
        } else {
            *n = (*n + 1).min(64);
        }
    };
    match tag.name.as_str() {
        "b" | "strong" => step(&mut inl.bold, tag.closing),
        "i" | "em" | "cite" => step(&mut inl.italic, tag.closing),
        "s" | "del" | "strike" => step(&mut inl.strike, tag.closing),
        "u" | "ins" => step(&mut inl.underline, tag.closing),
        "mark" => step(&mut inl.html_mark, tag.closing),
        "sub" => step(&mut inl.sub, tag.closing),
        "sup" => step(&mut inl.sup, tag.closing),
        "kbd" => step(&mut inl.kbd, tag.closing),
        "code" => step(&mut inl.code_tag, tag.closing),
        // Toolbar slice: coloured spans.
        "span" => style::span(inl, &tag),
        "div" | "p" => {}
        "br" => {
            if !tag.closing {
                inl.text("\n".into(), false);
            }
        }
        "a" if tag.closing => {
            if std::mem::take(&mut inl.html_link) {
                inl.link = None;
            }
        }
        "a" => {
            if let Some(href) = tag.attr("href").and_then(safe_href) {
                inl.link = Some(ReadLink {
                    destination: href.to_owned(),
                    wiki: false,
                });
                inl.html_link = true;
            }
        }
        "img" if !tag.closing => {
            let Some(src) = tag.attr("src").filter(|s| !s.trim().is_empty()) else {
                return true;
            };
            let mut image = super::super::images::ImageRef::new(src, false);
            image.alt = tag.attr("alt").unwrap_or("").to_owned();
            let width = tag
                .attr("width")
                .and_then(super::super::images::parse_width);
            let mut image = image.finish();
            if width.is_some() {
                image.width = width;
            }
            let span = picture_span(image, inl.link.clone());
            inl.spans.push(span);
        }
        "img" => {}
        _ => return false,
    }
    true
}

// ---------------------------------------------------------------- blocks

/// Where a `<details>` starts or ends among a level's blocks.
pub(super) enum Mark {
    Open { summary: Vec<Inline>, open: bool },
    Close,
}

/// Collapse runs of whitespace, as HTML does.
fn collapse(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut space = false;
    for c in text.chars() {
        if c.is_whitespace() && c != '\u{a0}' {
            space = true;
        } else {
            if space && !out.is_empty() {
                out.push(' ');
            }
            space = false;
            out.push(c);
        }
    }
    if space && !out.is_empty() {
        out.push(' ');
    }
    out
}

fn flush(inl: &mut Inlines, blocks: &mut Vec<ReadBlock>) {
    let spans = std::mem::take(&mut inl.spans);
    if spans
        .iter()
        .any(|s| !s.text.trim().is_empty() || s.image.is_some())
    {
        let mut spans = highlights(spans);
        if let Some(first) = spans.first_mut() {
            first.text = first.text.trim_start().to_owned();
        }
        if let Some(last) = spans.last_mut() {
            last.text = last.text.trim_end_matches(' ').to_owned();
        }
        blocks.push(ReadBlock::Text {
            heading: None,
            spans,
        });
    }
}

/// An HTML block: its paragraphs as text blocks, `<details>` as marks for
/// `fold`, and every tag outside the subset as text.
pub(super) fn block(source: &str, blocks: &mut Vec<ReadBlock>, marks: &mut Vec<(usize, Mark)>) {
    // Toolbar slice: `<p align="…">…</p>` reads its Markdown, aligned.
    if style::aligned_block(source, blocks) {
        return;
    }
    let mut inl = Inlines::default();
    let mut summary: Option<Inlines> = None;
    let mut rest = source;
    while !rest.is_empty() {
        let next = rest.find('<').unwrap_or(rest.len());
        if next > 0 {
            let text = collapse(&decode_entities(&rest[..next]));
            let target = summary.as_mut().unwrap_or(&mut inl);
            if !text.is_empty() && !(target.spans.is_empty() && text == " ") {
                target.text(text, target.code_tag > 0);
            }
            rest = &rest[next..];
            continue;
        }
        // A tag (or a lone `<`).
        let end = if rest.starts_with("<!--") {
            rest.find("-->").map(|p| p + 3)
        } else {
            rest[1..]
                .find(['>', '<'])
                .filter(|&p| rest.as_bytes()[1 + p] == b'>')
                .map(|p| p + 2)
        };
        let Some(end) = end.filter(|&e| e <= MAX_TAG) else {
            let target = summary.as_mut().unwrap_or(&mut inl);
            target.text("<".into(), false);
            rest = &rest[1..];
            continue;
        };
        let raw = &rest[..end];
        rest = &rest[end..];
        let tag = parse_tag(raw);
        match tag.as_ref().map(|t| (t.name.as_str(), t.closing)) {
            Some(("details", false)) => {
                flush(&mut inl, blocks);
                let open = tag.as_ref().is_some_and(|t| t.attr("open").is_some());
                marks.push((
                    blocks.len(),
                    Mark::Open {
                        summary: Vec::new(),
                        open,
                    },
                ));
            }
            Some(("details", true)) => {
                if let Some(s) = summary.take() {
                    set_summary(marks, s);
                }
                flush(&mut inl, blocks);
                marks.push((blocks.len(), Mark::Close));
            }
            Some(("summary", false)) => {
                flush(&mut inl, blocks);
                summary = Some(Inlines::default());
            }
            Some(("summary", true)) => {
                if let Some(s) = summary.take() {
                    set_summary(marks, s);
                }
            }
            Some(("p" | "div", _)) if summary.is_none() => flush(&mut inl, blocks),
            _ => {
                let target = summary.as_mut().unwrap_or(&mut inl);
                if !inline_tag(target, raw) {
                    target.text(raw.to_owned(), false);
                }
            }
        }
    }
    if let Some(s) = summary.take() {
        set_summary(marks, s);
    }
    flush(&mut inl, blocks);
}
fn set_summary(marks: &mut [(usize, Mark)], s: Inlines) {
    if let Some((_, Mark::Open { summary, .. })) = marks
        .iter_mut()
        .rev()
        .find(|(_, m)| matches!(m, Mark::Open { .. }))
    {
        let mut spans = highlights(s.spans);
        if let Some(first) = spans.first_mut() {
            first.text = first.text.trim_start().to_owned();
        }
        *summary = spans;
    }
}

/// Nest the blocks between `<details>` marks into `Details` blocks. A
/// details left open ends with its level; a stray close is dropped.
pub(super) fn fold(blocks: Vec<ReadBlock>, marks: Vec<(usize, Mark)>) -> Vec<ReadBlock> {
    if marks.is_empty() {
        return blocks;
    }
    struct Frame {
        summary: Vec<Inline>,
        open: bool,
        blocks: Vec<ReadBlock>,
    }
    let mut top = Vec::with_capacity(blocks.len());
    let mut stack: Vec<Frame> = Vec::new();
    let mut marks = marks.into_iter().peekable();
    let close = |stack: &mut Vec<Frame>, top: &mut Vec<ReadBlock>| {
        if let Some(f) = stack.pop() {
            let done = ReadBlock::Details {
                summary: f.summary,
                open: f.open,
                blocks: f.blocks,
            };
            match stack.last_mut() {
                Some(parent) => parent.blocks.push(done),
                None => top.push(done),
            }
        }
    };
    let count = blocks.len();
    let mut blocks = blocks.into_iter();
    for i in 0..=count {
        while marks.peek().is_some_and(|(at, _)| *at == i) {
            match marks.next().map(|(_, m)| m) {
                Some(Mark::Open { summary, open }) if stack.len() < MAX_DETAILS => {
                    stack.push(Frame {
                        summary,
                        open,
                        blocks: Vec::new(),
                    })
                }
                Some(Mark::Close) => close(&mut stack, &mut top),
                _ => {}
            }
        }
        if let Some(block) = blocks.next() {
            match stack.last_mut() {
                Some(f) => f.blocks.push(block),
                None => top.push(block),
            }
        }
    }
    while !stack.is_empty() {
        close(&mut stack, &mut top);
    }
    top
}

// ---------------------------------------------------------------- footnotes

thread_local! {
    /// While a note is parsed: the number before its first inline footnote,
    /// and the inline footnotes found so far.
    static NOTES: RefCell<Option<(usize, Vec<Vec<Inline>>)>> = const { RefCell::new(None) };
}
/// Collects a note's inline footnotes while it is parsed.
pub(super) struct Notes {
    previous: Option<(usize, Vec<Vec<Inline>>)>,
    done: bool,
}
impl Notes {
    /// `regular`: how many `[^label]` footnotes the note defines (inline
    /// ones are numbered after them).
    pub fn begin(regular: usize) -> Self {
        Self {
            previous: NOTES.with(|n| n.replace(Some((regular, Vec::new())))),
            done: false,
        }
    }
    /// The inline footnotes as footnote blocks, numbered.
    pub fn finish(mut self) -> Vec<ReadBlock> {
        self.done = true;
        let found = NOTES.with(|n| n.replace(self.previous.take()));
        let Some((regular, notes)) = found else {
            return Vec::new();
        };
        notes
            .into_iter()
            .enumerate()
            .map(|(k, spans)| ReadBlock::Footnote {
                label: (regular + k + 1).to_string(),
                blocks: vec![ReadBlock::Text {
                    heading: None,
                    spans,
                }],
            })
            .collect()
    }
}
impl Drop for Notes {
    fn drop(&mut self) {
        if !self.done {
            let previous = self.previous.take();
            NOTES.with(|n| *n.borrow_mut() = previous);
        }
    }
}
fn register(spans: Vec<Inline>) -> Option<usize> {
    NOTES.with(|n| {
        let mut n = n.borrow_mut();
        let (regular, notes) = n.as_mut()?;
        if notes.len() >= MAX_NOTES {
            return None;
        }
        notes.push(spans);
        Some(*regular + notes.len())
    })
}
fn plain(s: &Inline) -> bool {
    !s.code && s.link.is_none() && s.image.is_none() && s.math.is_none() && !s.footnote
}
/// Neighbouring plain runs of one style joined into one.
fn merge_plain(spans: Vec<Inline>) -> Vec<Inline> {
    let same = |a: &Inline, b: &Inline| {
        plain(a)
            && plain(b)
            && a.block_id.is_none()
            && (
                a.bold,
                a.italic,
                a.strike,
                a.highlight,
                a.underline,
                a.sub,
                a.sup,
                a.kbd,
            ) == (
                b.bold,
                b.italic,
                b.strike,
                b.highlight,
                b.underline,
                b.sub,
                b.sup,
                b.kbd,
            )
            // Toolbar slice: colours stay apart.
            && (a.color, a.ground, a.align) == (b.color, b.ground, b.align)
    };
    let mut out: Vec<Inline> = Vec::with_capacity(spans.len());
    for span in spans {
        match out.last_mut() {
            Some(last) if same(last, &span) => {
                last.text.push_str(&span.text);
                last.block_id = span.block_id;
            }
            _ => out.push(span),
        }
    }
    out
}

/// Turn each `^[text]` in a run into a numbered footnote mark, keeping its
/// text (with its styles) for the note's footnotes.
pub(super) fn inline_notes(spans: Vec<Inline>) -> Vec<Inline> {
    let active = NOTES.with(|n| n.borrow().is_some());
    // The parser hands `^` and `[` over as separate pieces of text.
    let split = spans.windows(2).any(|w| {
        plain(&w[0]) && plain(&w[1]) && w[0].text.ends_with('^') && w[1].text.starts_with('[')
    });
    if !active || !(split || spans.iter().any(|s| plain(s) && s.text.contains("^["))) {
        return spans;
    }
    let spans = merge_plain(spans);
    let mut queue: std::collections::VecDeque<Inline> = spans.into();
    let mut out = Vec::with_capacity(queue.len() + 2);
    while let Some(span) = queue.pop_front() {
        let at = if plain(&span) {
            span.text.find("^[")
        } else {
            None
        };
        let Some(at) = at else {
            out.push(span);
            continue;
        };
        let after = Inline {
            text: span.text[at + 2..].to_owned(),
            ..span.clone()
        };
        match close_note(after, &queue) {
            Some((inner, rest, used)) if !inner.is_empty() => {
                let number = register(inner);
                if at > 0 {
                    out.push(Inline {
                        text: span.text[..at].to_owned(),
                        ..span.clone()
                    });
                }
                match number {
                    Some(n) => out.push(Inline {
                        text: format!("[{n}]"),
                        footnote: true,
                        ..Inline::default()
                    }),
                    None => out.push(Inline {
                        text: "[…]".into(),
                        footnote: true,
                        ..Inline::default()
                    }),
                }
                queue.drain(..used);
                if let Some(rest) = rest {
                    queue.push_front(rest);
                }
            }
            _ => {
                out.push(Inline {
                    text: span.text[..at + 2].to_owned(),
                    ..span.clone()
                });
                let rest = &span.text[at + 2..];
                if !rest.is_empty() {
                    queue.push_front(Inline {
                        text: rest.to_owned(),
                        ..span
                    });
                }
            }
        }
    }
    out
}
/// The footnote's spans up to its closing `]`, what follows the bracket in
/// the closing span, and how many queued spans it used.
fn close_note(
    first: Inline,
    queue: &std::collections::VecDeque<Inline>,
) -> Option<(Vec<Inline>, Option<Inline>, usize)> {
    let mut depth = 0usize;
    let mut inner = Vec::new();
    let candidates = std::iter::once(&first).chain(queue.iter().take(NOTE_REACH));
    for (index, span) in candidates.enumerate() {
        if !plain(span) {
            inner.push(span.clone());
            continue;
        }
        for (i, c) in span.text.char_indices() {
            match c {
                '[' => depth += 1,
                ']' if depth == 0 => {
                    if i > 0 {
                        inner.push(Inline {
                            text: span.text[..i].to_owned(),
                            ..span.clone()
                        });
                    }
                    let rest = &span.text[i + 1..];
                    let rest = (!rest.is_empty()).then(|| Inline {
                        text: rest.to_owned(),
                        ..span.clone()
                    });
                    return Some((inner, rest, index));
                }
                ']' => depth -= 1,
                _ => {}
            }
        }
        if !span.text.is_empty() {
            inner.push(span.clone());
        }
    }
    None
}

/// The text of a heading block.
pub(in crate::desktop) fn heading_text(block: &ReadBlock) -> Option<String> {
    match block {
        ReadBlock::Text {
            heading: Some(_),
            spans,
        } => Some(spans.iter().map(|s| s.text.as_str()).collect()),
        _ => None,
    }
}

// ---------------------------------------------------------------- tasks

/// Give each task box, in document order, its source offset.
pub(super) fn assign_tasks(blocks: &mut [ReadBlock], offsets: &mut std::slice::Iter<'_, usize>) {
    for block in blocks {
        match block {
            ReadBlock::List { items, .. } => {
                for item in items {
                    if item.checked.is_some() {
                        item.task = offsets.next().copied();
                    }
                    assign_tasks(&mut item.blocks, offsets);
                }
            }
            ReadBlock::Quote(blocks)
            | ReadBlock::Callout { blocks, .. }
            | ReadBlock::Footnote { blocks, .. }
            | ReadBlock::Details { blocks, .. } => assign_tasks(blocks, offsets),
            _ => {}
        }
    }
}
/// Move every task offset by `by` (front matter before the body).
pub(super) fn shift_tasks(blocks: &mut [ReadBlock], by: usize) {
    for block in blocks {
        match block {
            ReadBlock::List { items, .. } => {
                for item in items {
                    if let Some(t) = &mut item.task {
                        *t += by;
                    }
                    shift_tasks(&mut item.blocks, by);
                }
            }
            ReadBlock::Quote(blocks)
            | ReadBlock::Callout { blocks, .. }
            | ReadBlock::Footnote { blocks, .. }
            | ReadBlock::Details { blocks, .. } => shift_tasks(blocks, by),
            _ => {}
        }
    }
}

/// A note's footnotes for the footnotes pane: (label, its text, the index
/// of the top-level block that holds it).
pub(in crate::desktop) fn footnotes(blocks: &[ReadBlock]) -> Vec<(String, String, usize)> {
    fn text(blocks: &[ReadBlock], out: &mut String) {
        for b in blocks {
            if out.len() > 400 {
                return;
            }
            match b {
                ReadBlock::Text { spans, .. } => {
                    if !out.is_empty() {
                        out.push(' ');
                    }
                    out.extend(spans.iter().map(|s| s.text.as_str()));
                }
                ReadBlock::List { items, .. } => {
                    for item in items {
                        text(&item.blocks, out);
                    }
                }
                ReadBlock::Quote(b)
                | ReadBlock::Callout { blocks: b, .. }
                | ReadBlock::Details { blocks: b, .. } => text(b, out),
                ReadBlock::Code { text: t, .. } => out.push_str(t),
                ReadBlock::Math { text: t, .. } => out.push_str(t),
                _ => {}
            }
        }
    }
    fn walk(blocks: &[ReadBlock], top: usize, out: &mut Vec<(String, String, usize)>) {
        for b in blocks {
            if out.len() >= 4096 {
                return;
            }
            match b {
                ReadBlock::Footnote { label, blocks } => {
                    let mut t = String::new();
                    text(blocks, &mut t);
                    let t: String = t.chars().take(200).collect();
                    out.push((label.clone(), t, top));
                }
                ReadBlock::Quote(b)
                | ReadBlock::Callout { blocks: b, .. }
                | ReadBlock::Details { blocks: b, .. } => walk(b, top, out),
                ReadBlock::List { items, .. } => {
                    for item in items {
                        walk(&item.blocks, top, out);
                    }
                }
                _ => {}
            }
        }
    }
    let mut out = Vec::new();
    for (i, b) in blocks.iter().enumerate() {
        walk(std::slice::from_ref(b), i, &mut out);
    }
    out
}

// ---------------------------------------------------------------- drawing

/// A header that opens and closes what follows (callouts, `<details>`):
/// state for this session, starting at `default`. True when open.
pub(super) fn foldable_header(
    ui: &mut egui::Ui,
    title: &str,
    default: bool,
    color: egui::Color32,
    size: f32,
) -> bool {
    let id = ui.make_persistent_id("fold_open");
    let mut open = ui.ctx().data(|d| d.get_temp::<bool>(id)).unwrap_or(default);
    let galley = ui.painter().layout(
        title.to_owned(),
        egui::FontId::proportional(size * super::super::theme::text_scale()),
        color,
        (ui.available_width() - 22.0).max(20.0),
    );
    let desired = Vec2::new(ui.available_width().max(1.0), galley.size().y.max(18.0));
    let (rect, response) = ui.allocate_exact_size(desired, egui::Sense::click());
    if response.clicked() {
        open = !open;
        ui.ctx().data_mut(|d| d.insert_temp(id, open));
    }
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::WidgetType::CollapsingHeader, true, open, title)
    });
    if ui.is_rect_visible(rect) {
        let c = egui::pos2(
            rect.left() + 7.0,
            rect.top() + galley.size().y.min(22.0) / 2.0 + 1.0,
        );
        let points = if open {
            vec![
                c + Vec2::new(-4.5, -2.5),
                c + Vec2::new(4.5, -2.5),
                c + Vec2::new(0.0, 3.5),
            ]
        } else {
            vec![
                c + Vec2::new(-2.5, -4.5),
                c + Vec2::new(3.5, 0.0),
                c + Vec2::new(-2.5, 4.5),
            ]
        };
        ui.painter().add(egui::Shape::convex_polygon(
            points,
            color,
            egui::Stroke::NONE,
        ));
        if response.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        ui.painter()
            .galley(rect.left_top() + Vec2::new(20.0, 0.0), galley, color);
    }
    open
}

/// `<details>`: its summary as a header; its contents when open.
pub(super) fn draw_details(
    ui: &mut egui::Ui,
    summary: &[Inline],
    default: bool,
    blocks: &[ReadBlock],
    navigation: &mut ReadNavigation,
) -> Option<ReadLink> {
    let title: String = if summary.is_empty() {
        "Details".into()
    } else {
        summary.iter().map(|s| s.text.as_str()).collect()
    };
    let mut clicked = None;
    egui::Frame::NONE
        .stroke(egui::Stroke::new(1.0, super::super::theme::rule()))
        .corner_radius(6)
        .inner_margin(egui::Margin::symmetric(12, 8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width().max(1.0));
            let open = foldable_header(ui, &title, default, ink(), 15.5);
            if open && !blocks.is_empty() {
                ui.add_space(6.0);
                clicked = children(ui, blocks, navigation);
            }
        });
    clicked
}
