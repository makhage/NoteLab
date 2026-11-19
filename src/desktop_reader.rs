//! Structured, read-only Markdown. Source storage and graph parsing are independent.
use super::{blue, egui, ink, muted, nav, RichText, Vec2};
use pulldown_cmark::{Alignment, CodeBlockKind, Event, LinkType, Options, Parser, Tag, TagEnd};

const MAX_CONTAINER_DEPTH: usize = 32;
#[path = "desktop_excerpts.rs"]
mod excerpts;
pub(super) use excerpts::{excerpt_text, ExcerptCache};
#[path = "desktop_anchors.rs"]
mod anchors;
// Pictures drawn in place in paragraphs (images slice).
#[path = "desktop_reader_pictures.rs"]
mod pictures;
pub(super) use anchors::{
    heading_anchors, resolve_anchor, HeadingAnchor, PendingReadJump, ReadNavigation, ScrollTarget,
};
use pictures::{draw_pictures, picture_span};
// Links slice: `^name` block markers, hidden and highlighted.
#[path = "desktop_reader_blocks.rs"]
mod block_ids;
// Editing slice: find in Read view.
#[path = "desktop_read_find.rs"]
pub(super) mod read_find;
pub(super) use block_ids::{has_block, mark_before_marker, marked};
// Render slice: safe HTML, `<details>`, inline footnotes and task offsets.
#[path = "desktop_reader_html.rs"]
mod html;
pub(super) use html::{decode_entities, footnotes, heading_text, parse_tag, safe_href};
// Toolbar slice: tags read by `desktop_html_style.rs`; coloured spans and
// aligned paragraphs.
pub(super) use html::HtmlTag;
#[path = "desktop_reader_style.rs"]
mod style;
pub(super) use style::draw_aligned_source;
// For exporters (PDF): a span's colours as written.
#[allow(unused_imports)]
pub(super) use style::span_colors;
// PDF slice: these blocks for the PDF layout.
#[path = "desktop_reader_pdf.rs"]
mod pdf_view;
pub(super) use pdf_view::pdf_blocks;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct ReadLink {
    pub destination: String,
    pub wiki: bool,
}
impl ReadLink {
    pub fn provenance(&self) -> &'static str {
        if self.wiki {
            "explicit_wikilink"
        } else {
            "explicit_markdown_link"
        }
    }
    pub fn is_external(&self) -> bool {
        !self.wiki
            && ["https://", "http://"].iter().any(|prefix| {
                self.destination
                    .get(..prefix.len())
                    .is_some_and(|s| s.eq_ignore_ascii_case(prefix))
            })
    }
}

#[derive(Clone, Debug, Default)]
pub(super) struct Inline {
    text: String,
    bold: bool,
    italic: bool,
    strike: bool,
    code: bool,
    link: Option<ReadLink>,
    /// `==marked==` text.
    highlight: bool,
    /// A footnote reference, drawn small and raised.
    footnote: bool,
    /// A picture or attached file, drawn in place (images slice).
    image: Option<Box<super::images::ImageRef>>,
    /// A formula (math slice): typeset in paragraphs; `text` keeps its
    /// Unicode reading for plain-text uses.
    math: Option<super::math::Tex>,
    /// Links slice: the paragraph's `^name`, kept on its last span.
    block_id: Option<String>,
    /// Editing slice: a `<mark class="colour">` highlight's colour.
    mark: Option<super::highlight::Color>,
    /// Editing slice: a find match (1), the current one (2).
    found: u8,
    /// Render slice: `<u>`, `<sub>`, `<sup>` and `<kbd>` text.
    underline: bool,
    sub: bool,
    sup: bool,
    kbd: bool,
    /// Toolbar slice: `<span style="color">` text, a custom ground, and a
    /// `<p align>` paragraph's alignment.
    color: Option<[u8; 3]>,
    ground: Option<[u8; 3]>,
    align: Option<super::html_style::Align>,
}
#[derive(Clone, Debug)]
pub(super) struct ReadItem {
    blocks: Vec<ReadBlock>,
    checked: Option<bool>,
    /// Render slice: the task box's `[` in the note's text.
    task: Option<usize>,
}
#[derive(Clone, Debug)]
pub(super) struct ReadTable {
    alignments: Vec<Alignment>,
    header: Vec<Vec<Inline>>,
    rows: Vec<Vec<Vec<Inline>>>,
}
#[derive(Clone, Debug)]
pub(super) enum ReadBlock {
    Text {
        heading: Option<u8>,
        spans: Vec<Inline>,
    },
    List {
        start: Option<u64>,
        items: Vec<ReadItem>,
    },
    Quote(Vec<ReadBlock>),
    Code {
        language: String,
        text: String,
    },
    Table(ReadTable),
    Rule,
    /// `> [!kind] Title` followed by the callout's contents.
    Callout {
        kind: String,
        title: Vec<Inline>,
        blocks: Vec<ReadBlock>,
        /// Render slice: `+` (folds, starts open) or `-` (starts closed).
        fold: Option<bool>,
    },
    /// Render slice: HTML `<details>` with its `<summary>`.
    Details {
        summary: Vec<Inline>,
        open: bool,
        blocks: Vec<ReadBlock>,
    },
    /// A footnote definition (`[^label]: text`).
    Footnote {
        label: String,
        blocks: Vec<ReadBlock>,
    },
    /// Front matter as (property, value) rows.
    Properties(Vec<(String, String)>),
    /// A paragraph that is only display math (`$$…$$`): the formulas' TeX
    /// and their Unicode reading for plain-text uses.
    Math {
        tex: Vec<String>,
        text: String,
    },
    OriginalMarkdown(String),
}
impl ReadBlock {
    /// The note an `![[embed]]` paragraph embeds, when the embed is the
    /// whole paragraph.
    pub fn embed_target(&self) -> Option<&ReadLink> {
        let Self::Text {
            heading: None,
            spans,
        } = self
        else {
            return None;
        };
        let first = spans.first()?;
        let link = first.link.as_ref().filter(|l| l.wiki)?;
        (first.text == "Embedded: " && spans.iter().all(|s| s.link.as_ref() == Some(link)))
            .then_some(link)
    }
    /// The heading level, for a heading block.
    pub fn heading_level(&self) -> Option<u8> {
        match self {
            Self::Text { heading, .. } => *heading,
            _ => None,
        }
    }
    pub fn is_title(&self) -> bool {
        matches!(
            self,
            Self::Text {
                heading: Some(1),
                ..
            }
        )
    }
    /// The text pieces of an ordinary paragraph without links, in the order
    /// the single paragraph label concatenates them. Read-only and borrowed,
    /// so callers copy text only when accessibility asks for it.
    pub(super) fn plain_paragraph(&self) -> Option<impl Iterator<Item = &str>> {
        let Self::Text {
            heading: None,
            spans,
        } = self
        else {
            return None;
        };
        if spans.iter().any(|s| s.link.is_some() || s.image.is_some()) {
            return None;
        }
        Some(spans.iter().map(|s| s.text.as_str()))
    }
}

#[derive(Default)]
struct Inlines {
    spans: Vec<Inline>,
    bold: usize,
    italic: usize,
    strike: usize,
    link: Option<ReadLink>,
    image_depth: usize,
    /// Inside `![[note]]`: drawn as a link to the note, not an image.
    embed: bool,
    /// Inside a picture: its text is the description (images slice).
    picture: Option<super::images::ImageRef>,
    /// Editing slice: inside `<mark>` (with its colour, if any).
    mark: Option<Option<super::highlight::Color>>,
    /// Render slice: open HTML tags of the subset (`html_mark` is a
    /// `<mark>` the editing slice's coloured-highlight arm did not take).
    underline: usize,
    html_mark: usize,
    sub: usize,
    sup: usize,
    kbd: usize,
    code_tag: usize,
    html_link: bool,
    /// Toolbar slice: open `<span>`s (with their colours), the open mark's
    /// custom ground.
    colors: Vec<Option<super::html_style::Colors>>,
    mark_ground: Option<[u8; 3]>,
}
impl Inlines {
    fn text(&mut self, text: String, code: bool) {
        if let Some(picture) = &mut self.picture {
            picture.alt.push_str(&text);
            return;
        }
        self.spans.push(Inline {
            text,
            bold: self.bold > 0,
            italic: self.italic > 0,
            strike: self.strike > 0,
            code: code || self.code_tag > 0,
            link: self.link.clone(),
            highlight: self.mark.is_some() || self.html_mark > 0,
            mark: self.mark.flatten(),
            underline: self.underline > 0,
            sub: self.sub > 0,
            sup: self.sup > 0,
            kbd: self.kbd > 0,
            // Toolbar slice.
            color: self.text_color(),
            ground: self.ground(),
            ..Inline::default()
        });
    }
    fn event(&mut self, event: Event<'_>) {
        match event {
            Event::Start(Tag::Strong) => self.bold += 1,
            Event::End(TagEnd::Strong) => self.bold = self.bold.saturating_sub(1),
            Event::Start(Tag::Emphasis) => self.italic += 1,
            Event::End(TagEnd::Emphasis) => self.italic = self.italic.saturating_sub(1),
            Event::Start(Tag::Strikethrough) => self.strike += 1,
            Event::End(TagEnd::Strikethrough) => self.strike = self.strike.saturating_sub(1),
            Event::Start(Tag::Link {
                link_type,
                dest_url,
                ..
            }) if self.image_depth == 0 => {
                self.link = Some(ReadLink {
                    destination: crate::graph::link_destination(link_type, &dest_url).into(),
                    wiki: matches!(link_type, LinkType::WikiLink { .. }),
                });
            }
            Event::End(TagEnd::Link) => self.link = None,
            Event::Start(Tag::Image {
                link_type: link_type @ LinkType::WikiLink { .. },
                dest_url,
                ..
            }) if self.image_depth == 0 && !is_image_file(&dest_url) => {
                // `![[note]]` embeds a note: show a link to it (with its
                // preview on hover) rather than calling it an image.
                self.embed = true;
                self.image_depth += 1;
                self.link = Some(ReadLink {
                    destination: crate::graph::link_destination(link_type, &dest_url).into(),
                    wiki: true,
                });
                self.text("Embedded: ".into(), false);
            }
            // Pictures and attached files draw in place (images slice).
            Event::Start(Tag::Image {
                link_type,
                dest_url,
                ..
            }) if self.image_depth == 0 => {
                let wiki = matches!(link_type, LinkType::WikiLink { .. });
                let target = crate::graph::link_destination(link_type, &dest_url);
                self.picture = Some(super::images::ImageRef::new(target, wiki));
                self.image_depth += 1;
            }
            Event::End(TagEnd::Image) if self.image_depth == 1 && self.picture.is_some() => {
                self.image_depth = 0;
                if let Some(picture) = self.picture.take() {
                    let span = picture_span(picture.finish(), self.link.clone());
                    self.spans.push(span);
                }
            }
            Event::Start(Tag::Image { .. }) => {
                self.image_depth += 1;
                self.text("[Image: ".into(), false);
            }
            Event::End(TagEnd::Image) if self.embed && self.image_depth == 1 => {
                self.embed = false;
                self.link = None;
                self.image_depth = 0;
            }
            Event::End(TagEnd::Image) => {
                self.text("]".into(), false);
                self.image_depth = self.image_depth.saturating_sub(1);
            }
            Event::InlineMath(tex) => {
                self.spans.push(Inline {
                    text: super::math::render(&tex),
                    italic: true,
                    math: Some(super::math::Tex {
                        source: tex.into_string(),
                        display: false,
                    }),
                    ..Inline::default()
                });
            }
            Event::DisplayMath(tex) => {
                // Display math on its own line within the paragraph.
                let lead = if self.spans.is_empty() { "" } else { "\n" };
                self.spans.push(Inline {
                    text: format!("{lead}{}\n", super::math::render(tex.trim())),
                    italic: true,
                    math: Some(super::math::Tex {
                        source: tex.trim().to_owned(),
                        display: true,
                    }),
                    ..Inline::default()
                });
            }
            Event::FootnoteReference(label) => {
                self.spans.push(Inline {
                    text: format!("[{label}]"),
                    footnote: true,
                    ..Inline::default()
                });
            }
            // Editing slice: coloured highlights.
            Event::InlineHtml(tag) if super::highlight::open_tag(&tag).is_some() => {
                self.mark = super::highlight::open_tag(&tag);
                // Toolbar slice: `<mark style="background: …">`.
                self.mark_ground = super::html_style::raw_mark_ground(&tag);
            }
            Event::InlineHtml(tag) if super::highlight::is_close(&tag) => {
                self.mark = None;
                self.mark_ground = None;
            }
            // Render slice: tags of the safe subset style the text.
            Event::InlineHtml(tag) if html::inline_tag(self, &tag) => {}
            Event::Text(text) | Event::Html(text) | Event::InlineHtml(text) => {
                self.text(text.into_string(), false);
            }
            Event::Code(text) => self.text(text.into_string(), true),
            Event::SoftBreak => self.text(" ".into(), false),
            Event::HardBreak => self.text("\n".into(), false),
            _ => {}
        }
    }
    fn flush(&mut self, blocks: &mut Vec<ReadBlock>) {
        if !self.spans.is_empty() {
            // Links slice: a trailing `^name` is hidden.
            block_ids::push_text(blocks, highlights(std::mem::take(&mut self.spans)), false);
        }
        *self = Self::default();
    }
}

fn is_image_file(destination: &str) -> bool {
    // Pictures and attached files, not notes (images slice).
    super::images::is_embedded_file(destination)
}

/// Mark `==text==` as highlighted. Markers pair up left to right outside
/// code and links; an unpaired last marker stays as written.
fn highlights(spans: Vec<Inline>) -> Vec<Inline> {
    // Render slice: `^[inline footnotes]` first.
    let spans = html::inline_notes(spans);
    let plain = |s: &Inline| !s.code && s.link.is_none() && s.image.is_none();
    let markers: usize = spans
        .iter()
        .filter(|s| plain(s))
        .map(|s| s.text.matches("==").count())
        .sum();
    if markers < 2 {
        return spans;
    }
    let usable = markers - markers % 2;
    let (mut seen, mut on) = (0, false);
    let mut out = Vec::with_capacity(spans.len() + markers);
    for span in spans {
        if !plain(&span) || !span.text.contains("==") {
            out.push(Inline {
                highlight: on || span.highlight,
                ..span
            });
            continue;
        }
        let mut rest = span.text.as_str();
        loop {
            match rest.find("==") {
                Some(i) if seen < usable => {
                    if i > 0 {
                        out.push(Inline {
                            text: rest[..i].to_owned(),
                            highlight: on || span.highlight,
                            ..span.clone()
                        });
                    }
                    on = !on;
                    seen += 1;
                    rest = &rest[i + 2..];
                }
                _ => {
                    if !rest.is_empty() {
                        out.push(Inline {
                            text: rest.to_owned(),
                            highlight: on || span.highlight,
                            ..span.clone()
                        });
                    }
                    break;
                }
            }
        }
    }
    out
}

/// Events are buffered so a block (a callout's header) can be inspected
/// before it is parsed.
type Events<'a> = std::iter::Peekable<std::vec::IntoIter<Event<'a>>>;

fn inline_until(events: &mut Events<'_>, end: TagEnd) -> Vec<Inline> {
    let mut inlines = Inlines::default();
    for event in events.by_ref() {
        if matches!(event, Event::End(tag) if tag == end) {
            break;
        }
        inlines.event(event);
    }
    highlights(inlines.spans)
}

/// The events of one block quote, up to (not including) its end.
fn quote_events<'a>(
    events: &mut Events<'a>,
    kind: Option<pulldown_cmark::BlockQuoteKind>,
) -> Vec<Event<'a>> {
    let mut depth = 0usize;
    let mut out = Vec::new();
    for event in events.by_ref() {
        match &event {
            Event::Start(Tag::BlockQuote(_)) => depth += 1,
            Event::End(TagEnd::BlockQuote(k)) if depth == 0 && *k == kind => break,
            Event::End(TagEnd::BlockQuote(_)) => depth = depth.saturating_sub(1),
            _ => {}
        }
        out.push(event);
    }
    out
}

/// Split a callout header (`[!kind]`, an optional `+`/`-`, then a title up
/// to the end of the first line) off a quote's events.
fn callout<'a>(events: &mut Vec<Event<'a>>) -> Option<(String, Vec<Inline>, Option<bool>)> {
    if !matches!(events.first(), Some(Event::Start(Tag::Paragraph))) {
        return None;
    }
    let mut lead = String::new();
    let mut first_other = events.len();
    for (i, event) in events.iter().enumerate().skip(1) {
        match event {
            Event::Text(t) => lead.push_str(t),
            _ => {
                first_other = i;
                break;
            }
        }
    }
    let rest = lead.strip_prefix("[!")?;
    let close = rest.find(']')?;
    let kind = &rest[..close];
    if kind.is_empty()
        || kind.len() > 40
        || !kind
            .chars()
            .all(|c| c.is_alphanumeric() || c == '-' || c == '_')
    {
        return None;
    }
    // Render slice: `+` and `-` make the callout foldable.
    let fold = match rest[close + 1..].chars().next() {
        Some('+') => Some(true),
        Some('-') => Some(false),
        _ => None,
    };
    let after = rest[close + 1..]
        .trim_start_matches(['+', '-'])
        .trim_start();
    let line_end = events
        .iter()
        .enumerate()
        .skip(1)
        .find(|(_, e)| {
            matches!(
                e,
                Event::SoftBreak | Event::HardBreak | Event::End(TagEnd::Paragraph)
            )
        })
        .map(|(i, _)| i)?;
    let mut title = Inlines::default();
    if !after.is_empty() {
        title.event(Event::Text(after.to_owned().into()));
    }
    for event in events[first_other.min(line_end)..line_end].iter().cloned() {
        title.event(event);
    }
    let ends_paragraph = matches!(events[line_end], Event::End(TagEnd::Paragraph));
    if ends_paragraph {
        events.drain(..=line_end);
    } else {
        events.drain(1..=line_end);
    }
    Some((kind.to_lowercase(), highlights(title.spans), fold))
}

fn table(events: &mut Events<'_>, alignments: Vec<Alignment>) -> ReadTable {
    let mut table = ReadTable {
        alignments,
        header: Vec::new(),
        rows: Vec::new(),
    };
    let mut row = Vec::new();
    while let Some(event) = events.next() {
        match event {
            Event::Start(Tag::TableCell) => row.push(inline_until(events, TagEnd::TableCell)),
            Event::End(TagEnd::TableHead) => table.header = std::mem::take(&mut row),
            Event::End(TagEnd::TableRow) => table.rows.push(std::mem::take(&mut row)),
            Event::End(TagEnd::Table) => break,
            _ => {}
        }
    }
    table
}

fn blocks_until(
    events: &mut Events<'_>,
    end: Option<TagEnd>,
    depth: usize,
) -> Result<(Vec<ReadBlock>, Option<bool>), ()> {
    if depth > MAX_CONTAINER_DEPTH {
        return Err(());
    }
    let mut blocks = Vec::new();
    let mut pending = Inlines::default();
    let mut checked = None;
    // Render slice: where `<details>` start and end among these blocks.
    let mut details = Vec::new();
    while let Some(event) = events.next() {
        if matches!(event, Event::End(tag) if Some(tag) == end) {
            break;
        }
        match event {
            Event::Start(Tag::Paragraph) => {
                pending.flush(&mut blocks);
                // Task markers in loose lists appear inside the paragraph.
                let mut inlines = Inlines::default();
                // A paragraph of display math alone shows as a centred formula.
                let (mut formulas, mut only_math) = (Vec::<String>::new(), true);
                for event in events.by_ref() {
                    match &event {
                        Event::DisplayMath(tex) => formulas.push(tex.trim().to_owned()),
                        Event::SoftBreak | Event::HardBreak => {}
                        Event::Text(t) if t.trim().is_empty() => {}
                        Event::End(TagEnd::Paragraph) => {}
                        _ => only_math = false,
                    }
                    match event {
                        Event::End(TagEnd::Paragraph) => break,
                        Event::TaskListMarker(done) => checked = Some(done),
                        event => inlines.event(event),
                    }
                }
                if only_math && !formulas.is_empty() {
                    let text = formulas
                        .iter()
                        .map(|tex| super::math::render(tex))
                        .collect::<Vec<_>>()
                        .join("\n");
                    blocks.push(ReadBlock::Math {
                        tex: formulas,
                        text,
                    });
                } else {
                    // Links slice: a trailing `^name` is hidden.
                    block_ids::push_text(&mut blocks, highlights(inlines.spans), true);
                }
            }
            Event::Start(Tag::Heading { level, .. }) => {
                pending.flush(&mut blocks);
                blocks.push(ReadBlock::Text {
                    heading: Some(level as u8),
                    spans: inline_until(events, TagEnd::Heading(level)),
                });
            }
            Event::Start(Tag::List(start)) => {
                pending.flush(&mut blocks);
                let mut items = Vec::new();
                while let Some(event) = events.next() {
                    match event {
                        Event::Start(Tag::Item) => {
                            let (blocks, checked) =
                                blocks_until(events, Some(TagEnd::Item), depth + 1)?;
                            items.push(ReadItem {
                                blocks,
                                checked,
                                task: None,
                            });
                        }
                        Event::End(TagEnd::List(_)) => break,
                        _ => {}
                    }
                }
                blocks.push(ReadBlock::List { start, items });
            }
            Event::Start(Tag::BlockQuote(kind)) => {
                pending.flush(&mut blocks);
                let mut inner = quote_events(events, kind);
                let header = callout(&mut inner);
                let mut inner = inner.into_iter().peekable();
                let (children, _) = blocks_until(&mut inner, None, depth + 1)?;
                blocks.push(match header {
                    Some((kind, title, fold)) => ReadBlock::Callout {
                        kind,
                        title,
                        blocks: children,
                        fold,
                    },
                    None => ReadBlock::Quote(children),
                });
            }
            Event::Start(Tag::FootnoteDefinition(label)) => {
                pending.flush(&mut blocks);
                let (children, _) =
                    blocks_until(events, Some(TagEnd::FootnoteDefinition), depth + 1)?;
                blocks.push(ReadBlock::Footnote {
                    label: label.into_string(),
                    blocks: children,
                });
            }
            Event::Start(Tag::CodeBlock(kind)) => {
                pending.flush(&mut blocks);
                let language = match kind {
                    CodeBlockKind::Fenced(info) => info
                        .split_whitespace()
                        .next()
                        .unwrap_or("")
                        .chars()
                        .take(80)
                        .collect(),
                    CodeBlockKind::Indented => String::new(),
                };
                let mut text = String::new();
                for event in events.by_ref() {
                    match event {
                        Event::End(TagEnd::CodeBlock) => break,
                        Event::Text(part) => text.push_str(&part),
                        _ => {}
                    }
                }
                blocks.push(ReadBlock::Code { language, text });
            }
            Event::Start(Tag::Table(alignments)) => {
                pending.flush(&mut blocks);
                blocks.push(ReadBlock::Table(table(events, alignments)));
            }
            Event::Rule => {
                pending.flush(&mut blocks);
                blocks.push(ReadBlock::Rule);
            }
            // Render slice: an HTML block in the safe subset.
            Event::Start(Tag::HtmlBlock) => {
                pending.flush(&mut blocks);
                let mut source = String::new();
                for event in events.by_ref() {
                    match event {
                        Event::End(TagEnd::HtmlBlock) => break,
                        Event::Html(part) | Event::Text(part) => source.push_str(&part),
                        _ => {}
                    }
                }
                html::block(&source, &mut blocks, &mut details);
            }
            Event::TaskListMarker(done) => checked = Some(done),
            event => pending.event(event),
        }
    }
    pending.flush(&mut blocks);
    Ok((html::fold(blocks, details), checked))
}

/// Readable plain text of `markdown` for previews: paragraphs, headings,
/// list items, quotes and callouts without Markdown syntax; code and tables
/// left out. At most `max_chars`, ending with "…" when cut.
pub(super) fn preview_text(markdown: &str, max_chars: usize) -> String {
    fn walk(blocks: &[ReadBlock], out: &mut Vec<String>, budget: usize) {
        for block in blocks {
            if out.iter().map(String::len).sum::<usize>() > budget {
                return;
            }
            let joined =
                |spans: &[Inline]| spans.iter().map(|s| s.text.as_str()).collect::<String>();
            match block {
                ReadBlock::Text { spans, .. } => out.push(joined(spans)),
                ReadBlock::List { start, items } => {
                    for (i, item) in items.iter().enumerate() {
                        let mut inner = Vec::new();
                        walk(&item.blocks, &mut inner, budget);
                        let marker = match (item.checked, start) {
                            (Some(true), _) => "☑ ".to_owned(),
                            (Some(false), _) => "☐ ".to_owned(),
                            (None, Some(n)) => format!("{}. ", n.saturating_add(i as u64)),
                            (None, None) => "• ".to_owned(),
                        };
                        out.push(format!("{marker}{}", inner.join(" ")));
                    }
                }
                ReadBlock::Callout { title, blocks, .. } => {
                    if !title.is_empty() {
                        out.push(joined(title));
                    }
                    walk(blocks, out, budget);
                }
                ReadBlock::Quote(blocks) | ReadBlock::Footnote { blocks, .. } => {
                    walk(blocks, out, budget)
                }
                ReadBlock::Details {
                    summary, blocks, ..
                } => {
                    out.push(joined(summary));
                    walk(blocks, out, budget);
                }
                ReadBlock::Math { text, .. } => out.push(text.clone()),
                _ => {}
            }
        }
    }
    // Parse only the opening of a long note.
    let mut cut = markdown.len().min(max_chars * 16);
    while !markdown.is_char_boundary(cut) {
        cut -= 1;
    }
    let mut parts = Vec::new();
    walk(&read_blocks(&markdown[..cut]), &mut parts, max_chars * 2);
    let text = parts
        .into_iter()
        .map(|p| p.trim().to_owned())
        .filter(|p| !p.is_empty())
        .collect::<Vec<_>>()
        .join("\n\n");
    if text.chars().count() > max_chars {
        let mut short: String = text.chars().take(max_chars).collect();
        short.push('…');
        short
    } else {
        text
    }
}

/// Front matter `key: value` lines as rows. Lists (inline or block) join
/// with commas; quotes are removed; nested lines join their property.
pub(super) fn properties(yaml: &str) -> Vec<(String, String)> {
    /// A YAML scalar's text: inside its quotes, or without a trailing
    /// ` # comment` when unquoted.
    fn unquote(s: &str) -> &str {
        let s = s.trim();
        for q in ['"', '\''] {
            if let Some(rest) = s.strip_prefix(q) {
                return rest.find(q).map_or(rest, |end| &rest[..end]);
            }
        }
        s.find(" #").map_or(s, |i| s[..i].trim_end())
    }
    let mut rows: Vec<(String, String)> = Vec::new();
    for line in yaml.lines() {
        if line.trim().is_empty() || line.trim_start().starts_with('#') {
            continue;
        }
        let top = !line.starts_with([' ', '\t', '-']);
        if let (true, Some((key, value))) = (top, line.split_once(':')) {
            let value = value.trim();
            let value = match value.strip_prefix('[').and_then(|v| v.strip_suffix(']')) {
                Some(list) => list
                    .split(',')
                    .map(unquote)
                    .filter(|v| !v.is_empty())
                    .collect::<Vec<_>>()
                    .join(", "),
                None => unquote(value).to_owned(),
            };
            rows.push((key.trim().to_owned(), value));
        } else if let Some((_, value)) = rows.last_mut() {
            let item = unquote(line.trim().trim_start_matches('-'));
            if !item.is_empty() {
                if !value.is_empty() {
                    value.push_str(", ");
                }
                value.push_str(item);
            }
        }
    }
    rows
}

pub(super) fn read_blocks(text: &str) -> Vec<ReadBlock> {
    // Front matter is shown as properties, not parsed as Markdown.
    // Properties sit under the title, as the note's first block after it.
    if let Some((yaml, end)) = crate::tags::front_matter(text) {
        let mut blocks = read_blocks(&text[end..]);
        html::shift_tasks(&mut blocks, end);
        let at = usize::from(blocks.first().is_some_and(ReadBlock::is_title));
        blocks.insert(at, ReadBlock::Properties(properties(yaml)));
        return blocks;
    }
    // Render slice: comments are hidden, task boxes keep their place in the
    // note's text, and inline footnotes are collected.
    let stripped = super::render::text::strip_comments(text);
    let source = stripped.as_ref().map_or(text, |s| s.text.as_str());
    let mut tasks = Vec::new();
    let mut regular = std::collections::BTreeSet::new();
    let mut events = Parser::new_ext(
        source,
        Options::ENABLE_WIKILINKS
            | Options::ENABLE_STRIKETHROUGH
            | Options::ENABLE_TASKLISTS
            | Options::ENABLE_TABLES
            | Options::ENABLE_FOOTNOTES
            | Options::ENABLE_MATH,
    )
    .into_offset_iter()
    .map(|(event, range)| {
        match &event {
            Event::TaskListMarker(_) => {
                let at = source.as_bytes()[range.start.min(source.len())..]
                    .iter()
                    .take(8)
                    .position(|&c| c == b'[')
                    .map_or(range.start, |p| range.start + p);
                tasks.push(stripped.as_ref().map_or(at, |s| s.original(at)));
            }
            Event::Start(Tag::FootnoteDefinition(label)) if regular.len() < 4096 => {
                regular.insert(label.to_string());
            }
            _ => {}
        }
        event
    })
    .collect::<Vec<_>>()
    .into_iter()
    .peekable();
    let notes = html::Notes::begin(regular.len());
    let parsed = blocks_until(&mut events, None, 0);
    let notes = notes.finish();
    match parsed {
        Ok((mut blocks, _)) => {
            html::assign_tasks(&mut blocks, &mut tasks.iter());
            blocks.extend(notes);
            blocks
        }
        Err(()) => vec![ReadBlock::OriginalMarkdown(text.to_owned())],
    }
}

fn rich(span: &Inline, size: f32, bold: bool) -> RichText {
    styled(RichText::new(&span.text), span, size, bold)
}

/// `text` in `span`'s style.
fn styled(text: RichText, span: &Inline, size: f32, bold: bool) -> RichText {
    // Settings slice: the notes' text size and reading face.
    let mut text = text.size(size * super::theme::text_scale());
    if !span.code && super::theme::reading_family() != egui::FontFamily::Proportional {
        text = text.family(super::theme::reading_family());
    }
    if span.bold || bold {
        text = text.strong();
    } else {
        text = text.color(ink());
    }
    if span.italic {
        text = text.italics();
    }
    if span.strike {
        text = text.strikethrough();
    }
    if span.code {
        text = text.monospace().background_color(nav());
    }
    if span.highlight {
        // Editing slice: a coloured highlight's own colour.
        let fill = span
            .mark
            .map_or_else(super::theme::highlight_bg, super::highlight::Color::fill);
        text = text.background_color(fill);
    }
    if span.found > 0 {
        text = text.background_color(read_find::found_color(span.found));
    }
    if span.footnote {
        text = text.small_raised().color(blue());
    }
    // Render slice: the HTML subset's styles.
    if span.underline {
        text = text.underline();
    }
    if span.sup {
        text = text.small_raised();
    } else if span.sub {
        text = text.small();
    }
    if span.kbd {
        text = text
            .monospace()
            .background_color(super::theme::code_bg())
            .color(ink());
    }
    // Toolbar slice: written colours, kept readable in this appearance.
    style::colored(text, span)
}

/// The accent for a callout kind (the standard kinds and their aliases).
pub(super) fn callout_color(kind: &str) -> egui::Color32 {
    let pick = super::theme::pick;
    match kind {
        "tip" | "hint" | "important" | "success" | "check" | "done" => {
            pick((26, 127, 75), (98, 196, 140))
        }
        "warning" | "caution" | "attention" | "question" | "help" | "faq" => {
            pick((168, 98, 0), (240, 176, 82))
        }
        "danger" | "error" | "failure" | "fail" | "missing" | "bug" => {
            pick((185, 38, 38), (240, 120, 120))
        }
        "example" => pick((111, 66, 193), (180, 150, 250)),
        "quote" | "cite" => pick((96, 104, 118), (160, 168, 182)),
        "abstract" | "summary" | "tldr" => pick((14, 116, 144), (96, 200, 220)),
        _ => blue(),
    }
}

fn draw_inlines(
    ui: &mut egui::Ui,
    spans: &[Inline],
    size: f32,
    bold: bool,
    align: egui::Align,
    math: bool,
) -> Option<ReadLink> {
    // Editing slice: find matches split out and marked.
    let found = read_find::mark(spans);
    let spans = found.as_deref().unwrap_or(spans);
    // Pictures draw in place, between runs of text (images slice).
    if spans.iter().any(|s| s.image.is_some()) {
        return draw_pictures(ui, spans, size, bold, align, math);
    }
    // Math slice: formulas are typeset in paragraphs (table cells keep their
    // Unicode reading), so such a paragraph becomes a wrapped row below.
    let math = math && spans.iter().any(|s| s.math.is_some());
    // Use one galley for ordinary text, preserving hard breaks and cell alignment.
    // Linked text retains native egui link widgets (keyboard and accessibility).
    if !math && spans.iter().all(|s| s.link.is_none()) {
        let mut job = egui::text::LayoutJob::default();
        for span in spans {
            rich(span, size, bold).append_to(
                &mut job,
                ui.style(),
                egui::FontSelection::Default,
                egui::Align::Center,
            );
        }
        // Toolbar slice: `<p align="justify">`.
        job.justify = style::justified(spans);
        ui.add(egui::Label::new(job).wrap().halign(align));
        return None;
    }
    // A cell/link can contain several styled spans. Keep it one native focus
    // target, and honor column alignment when the entire cell is the same link.
    if let Some(link) = spans.first().and_then(|s| s.link.as_ref()) {
        if spans.iter().all(|s| s.link.as_ref() == Some(link)) {
            let mut job = egui::text::LayoutJob::default();
            for span in spans {
                rich(span, size, bold).color(blue()).underline().append_to(
                    &mut job,
                    ui.style(),
                    egui::FontSelection::Default,
                    egui::Align::Center,
                );
            }
            return ui
                .with_layout(egui::Layout::top_down(align), |ui| {
                    if link.is_external() {
                        ui.hyperlink_to(job, &link.destination);
                        None
                    } else {
                        let response = ui.link(job);
                        super::preview::note_hover(&response, link);
                        response.clicked().then(|| link.clone())
                    }
                })
                .inner;
        }
    }
    let mut clicked = None;
    // Math slice: rows of one height, so text and formulas share a baseline.
    let row = math
        .then(|| super::math::MathRow::new(ui, spans.iter().map(|s| s.math.as_ref()), size))
        .flatten();
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        if let Some(row) = &row {
            row.begin(ui);
        }
        for (index, span) in spans.iter().enumerate() {
            let text = rich(span, size, bold);
            if let Some(row) = &row {
                if row.show(ui, index) {
                    continue;
                }
                if span.link.is_none() {
                    row.words(ui, &span.text, |word| {
                        styled(RichText::new(word), span, size, bold)
                    });
                    continue;
                }
            }
            if let Some(link) = &span.link {
                let text = text.color(blue()).underline();
                if link.is_external() {
                    ui.hyperlink_to(text, &link.destination);
                } else {
                    let response = ui.link(text);
                    super::preview::note_hover(&response, link);
                    if response.clicked() {
                        clicked = Some(link.clone());
                    }
                }
            } else {
                ui.add(egui::Label::new(text).wrap());
            }
        }
    });
    clicked
}

fn children(
    ui: &mut egui::Ui,
    blocks: &[ReadBlock],
    navigation: &mut ReadNavigation,
) -> Option<ReadLink> {
    let mut clicked = None;
    for (i, block) in blocks.iter().enumerate() {
        if let Some(link) = ui
            .push_id(i, |ui| draw_read_block(ui, block, navigation))
            .inner
        {
            clicked = Some(link);
        }
    }
    clicked
}

fn draw_table(ui: &mut egui::Ui, table: &ReadTable) -> Option<ReadLink> {
    let columns = table.alignments.len().max(1);
    let available = ui.available_width();
    let cell_width = ((available - 12.0 * columns as f32) / columns as f32).max(130.0);
    let mut clicked = None;
    egui::ScrollArea::horizontal()
        .id_salt("table_scroll")
        .max_width(available)
        .auto_shrink([false, true])
        .show(ui, |ui| {
            egui::Grid::new("table")
                .striped(true)
                .spacing(Vec2::new(12.0, 10.0))
                .min_col_width(cell_width)
                .max_col_width(cell_width)
                .show(ui, |ui| {
                    for (row_index, row) in std::iter::once(&table.header)
                        .chain(&table.rows)
                        .enumerate()
                    {
                        for column in 0..columns {
                            let align = match table.alignments.get(column) {
                                Some(Alignment::Center) => egui::Align::Center,
                                Some(Alignment::Right) => egui::Align::Max,
                                _ => egui::Align::Min,
                            };
                            ui.allocate_ui_with_layout(
                                Vec2::new(cell_width, 0.0),
                                egui::Layout::top_down(align),
                                |ui| {
                                    ui.set_width(cell_width);
                                    if let Some(spans) = row.get(column) {
                                        if let Some(link) = draw_inlines(
                                            ui,
                                            spans,
                                            15.0,
                                            row_index == 0,
                                            align,
                                            false,
                                        ) {
                                            clicked = Some(link);
                                        }
                                    }
                                },
                            );
                        }
                        ui.end_row();
                    }
                });
        });
    clicked
}

pub(super) fn draw_read_block(
    ui: &mut egui::Ui,
    block: &ReadBlock,
    navigation: &mut ReadNavigation,
) -> Option<ReadLink> {
    // Links slice: a lone `^name` draws nothing; a linked block is marked.
    if block_ids::marker(block).is_some() {
        return None;
    }
    let mark = block_ids::mark(ui, block);
    let mut clicked = None;
    match block {
        ReadBlock::Text { heading, spans } => {
            let size = match heading {
                Some(1) => 28.0,
                Some(2) => 23.0,
                Some(_) => 19.0,
                None => 17.0,
            };
            // Toolbar slice: an aligned paragraph or heading.
            let align = style::layout_align(spans);
            if align != egui::Align::Min {
                let response = ui.with_layout(egui::Layout::top_down(align), |ui| {
                    draw_inlines(ui, spans, size, heading.is_some(), align, true)
                });
                if heading.is_some() {
                    navigation.heading(ui, response.response.rect);
                }
                clicked = response.inner;
            } else if heading.is_some() {
                let response =
                    ui.scope(|ui| draw_inlines(ui, spans, size, true, egui::Align::Min, true));
                navigation.heading(ui, response.response.rect);
                clicked = response.inner;
            } else {
                clicked = draw_inlines(ui, spans, size, false, egui::Align::Min, true);
            }
        }
        ReadBlock::List { start, items } => {
            let last =
                start.map(|start| start.saturating_add(items.len().saturating_sub(1) as u64));
            let marker_width = last
                .map(|n| (n.to_string().len() as f32 * 10.0 + 12.0).max(25.0))
                .unwrap_or(25.0)
                + if start.is_some() && items.iter().any(|item| item.checked.is_some()) {
                    24.0
                } else {
                    0.0
                };
            for (i, item) in items.iter().enumerate() {
                ui.push_id(i, |ui| {
                    ui.horizontal_top(|ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        ui.allocate_ui_with_layout(
                            Vec2::new(marker_width, 0.0),
                            egui::Layout::right_to_left(egui::Align::Min),
                            |ui| {
                                if let Some(mut done) = item.checked {
                                    // Render slice: a click switches the task in the note.
                                    let was = done;
                                    let can = item.task.is_some() && super::render::tasks_live();
                                    let response = ui
                                        .add_enabled(can, egui::Checkbox::without_text(&mut done))
                                        .on_hover_text(if can {
                                            "Mark this task done or not done"
                                        } else {
                                            "Task status from Markdown. Edit in Write mode."
                                        });
                                    if let (true, Some(at)) = (response.clicked(), item.task) {
                                        super::render::request_task(ui.ctx(), at, was);
                                    }
                                    response.widget_info(|| {
                                        egui::WidgetInfo::selected(
                                            egui::WidgetType::Checkbox,
                                            false,
                                            done,
                                            if done {
                                                "Completed task"
                                            } else {
                                                "Incomplete task"
                                            },
                                        )
                                    });
                                    if let Some(start) = start {
                                        ui.label(
                                            RichText::new(format!(
                                                "{}.",
                                                start.saturating_add(i as u64)
                                            ))
                                            .size(17.0)
                                            .color(blue()),
                                        );
                                    }
                                } else {
                                    let marker = start
                                        .map(|n| format!("{}.", n.saturating_add(i as u64)))
                                        .unwrap_or_else(|| "•".into());
                                    ui.label(RichText::new(marker).size(17.0).color(blue()));
                                }
                            },
                        );
                        ui.vertical(|ui| {
                            ui.set_width(ui.available_width().max(1.0));
                            ui.spacing_mut().item_spacing.y = 2.0;
                            if let Some(link) = children(ui, &item.blocks, navigation) {
                                clicked = Some(link);
                            }
                        });
                    });
                });
            }
        }
        ReadBlock::Quote(blocks) => {
            let response = ui
                .horizontal_top(|ui| {
                    ui.add_space(15.0);
                    ui.vertical(|ui| {
                        ui.set_width(ui.available_width().max(1.0));
                        clicked = children(ui, blocks, navigation);
                    });
                })
                .response;
            ui.painter().line_segment(
                [
                    response.rect.left_top() + Vec2::new(3.0, 0.0),
                    response.rect.left_bottom() + Vec2::new(3.0, -4.0),
                ],
                egui::Stroke::new(2.0, muted()),
            );
        }
        ReadBlock::Callout {
            kind,
            title,
            blocks,
            fold,
        } => {
            let accent = callout_color(kind);
            let response = egui::Frame::NONE
                .fill(accent.gamma_multiply(0.09))
                .corner_radius(6)
                .inner_margin(egui::Margin {
                    left: 14,
                    right: 12,
                    top: 10,
                    bottom: 4,
                })
                .show(ui, |ui| {
                    ui.set_width(ui.available_width().max(1.0));
                    let heading = if title.is_empty() {
                        let mut name = kind.clone();
                        if let Some(first) = name.get_mut(..1) {
                            first.make_ascii_uppercase();
                        }
                        name
                    } else {
                        title.iter().map(|s| s.text.as_str()).collect()
                    };
                    // Render slice: `+`/`-` callouts open and close.
                    let open = match fold {
                        Some(default) => {
                            html::foldable_header(ui, &heading, *default, accent, 15.5)
                        }
                        None => {
                            ui.label(RichText::new(heading).size(15.5).strong().color(accent));
                            true
                        }
                    };
                    if open && !blocks.is_empty() {
                        ui.add_space(4.0);
                        clicked = children(ui, blocks, navigation);
                    } else if !open {
                        ui.add_space(6.0);
                    }
                })
                .response;
            ui.painter().line_segment(
                [
                    response.rect.left_top() + Vec2::new(1.5, 2.0),
                    response.rect.left_bottom() + Vec2::new(1.5, -2.0),
                ],
                egui::Stroke::new(3.0, accent),
            );
        }
        ReadBlock::Math { tex, .. } => {
            // Math slice: typeset display formulas, centred.
            for (i, tex) in tex.iter().enumerate() {
                ui.push_id(i, |ui| super::math::math(ui, tex, true, 18.0));
            }
        }
        ReadBlock::Properties(rows) => {
            egui::Frame::NONE
                .fill(nav())
                .corner_radius(6)
                .inner_margin(egui::Margin::symmetric(12, 8))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width().max(1.0));
                    ui.label(RichText::new("Properties").size(12.5).color(muted()));
                    ui.add_space(2.0);
                    egui::Grid::new("note_properties")
                        .num_columns(2)
                        .spacing(Vec2::new(18.0, 4.0))
                        .show(ui, |ui| {
                            for (key, value) in rows {
                                ui.label(RichText::new(key).size(13.5).color(muted()));
                                ui.add(
                                    egui::Label::new(RichText::new(value).size(13.5).color(ink()))
                                        .wrap(),
                                );
                                ui.end_row();
                            }
                        });
                });
        }
        ReadBlock::Footnote { label, blocks } => {
            ui.horizontal_top(|ui| {
                ui.add_sized(
                    Vec2::new(26.0, 18.0),
                    egui::Label::new(RichText::new(format!("{label}.")).size(13.0).color(muted())),
                );
                ui.vertical(|ui| {
                    ui.set_width(ui.available_width().max(1.0));
                    ui.spacing_mut().item_spacing.y = 2.0;
                    clicked = children(ui, blocks, navigation);
                });
            });
        }
        // Render slice: diagrams.
        ReadBlock::Code { language, text } if super::mermaid::is_mermaid(language) => {
            // mm-polish: `internal-link` nodes open their note.
            clicked = super::mermaid::show_links(ui, text);
        }
        ReadBlock::Details {
            summary,
            open,
            blocks,
        } => {
            clicked = html::draw_details(ui, summary, *open, blocks, navigation);
        }
        ReadBlock::Code { language, text } => {
            egui::Frame::NONE
                .fill(nav())
                .inner_margin(12)
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.add(
                            egui::Label::new(RichText::new(language).size(12.0).color(muted()))
                                .truncate(),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.small_button("Copy code").clicked() {
                                ui.ctx().copy_text(text.clone());
                            }
                        });
                    });
                    egui::ScrollArea::horizontal()
                        .id_salt("code_scroll")
                        .max_width(ui.available_width())
                        .auto_shrink([false, true])
                        .show(ui, |ui| {
                            // Render slice: coloured by language.
                            let job = super::syntax::job(
                                text,
                                super::syntax::language(language),
                                egui::FontId::monospace(14.0),
                                ui.visuals().text_color(),
                            );
                            ui.add(egui::Label::new(job).extend());
                        });
                });
        }
        ReadBlock::Table(table) => {
            clicked = draw_table(ui, table);
        }
        ReadBlock::Rule => {
            ui.separator();
        }
        ReadBlock::OriginalMarkdown(text) => {
            ui.label(
                RichText::new(
                    "This note is nested too deeply to format. Showing original Markdown.",
                )
                .size(14.0)
                .color(muted()),
            );
            ui.add(egui::Label::new(RichText::new(text).monospace().size(14.0)).wrap());
        }
    }
    block_ids::marked(ui, mark);
    ui.add_space(match block {
        ReadBlock::Text {
            heading: Some(_), ..
        } => 8.0,
        ReadBlock::List { .. }
        | ReadBlock::Quote(_)
        | ReadBlock::Callout { .. }
        | ReadBlock::Details { .. }
        | ReadBlock::Properties(_)
        | ReadBlock::Table(_)
        | ReadBlock::Code { .. } => 12.0,
        _ => 5.0,
    });
    // Links to pictures and attached files open them (images slice).
    clicked.filter(|link| !super::images::open_file_link(ui, link))
}

#[cfg(test)]
#[path = "desktop_reader_tests.rs"]
mod tests;
