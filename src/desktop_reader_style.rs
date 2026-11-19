//! Toolbar slice, in the reader: coloured text and grounds
//! (`<span style="color: …">`, `<mark style="background: …">`) and aligned
//! paragraphs (`<p align="…">…</p>`), read strictly by
//! `desktop_html_style.rs`. An aligned paragraph's text is Markdown: it is
//! parsed like the note, and becomes aligned paragraphs and headings
//! (anything else inside, such as a list, keeps the block as it was).
use super::super::html_style::{self, Align, Colors};
use super::*;
use std::cell::Cell;

thread_local! {
    /// Aligned paragraphs being parsed (one level is read; deeper ones stay
    /// as they were).
    static DEPTH: Cell<usize> = const { Cell::new(0) };
}

/// The colours a span is drawn with, as written (for a light page): its
/// text colour, and its ground (a custom one, a preset highlight's colour,
/// or the plain highlight colour). PDF and other exporters can use it.
#[cfg_attr(not(test), allow(dead_code))]
pub(in crate::desktop) fn span_colors(span: &Inline) -> Colors {
    let ground = span.ground.or_else(|| {
        span.highlight.then(|| match span.mark {
            Some(c) => crate::settings_shell::parse_hex(&c.css()).unwrap_or([0xff, 0xec, 0xa8]),
            None => [0xff, 0xec, 0xa8],
        })
    });
    Colors {
        text: span.color,
        ground,
    }
}

#[cfg(test)]
impl Inline {
    /// Tests: the span's text and emphasis.
    pub(in crate::desktop) fn text(&self) -> &str {
        &self.text
    }
    pub(in crate::desktop) fn is_bold(&self) -> bool {
        self.bold
    }
    pub(in crate::desktop) fn is_italic(&self) -> bool {
        self.italic
    }
}

impl Inlines {
    /// The text colour of the innermost coloured span open now.
    pub(super) fn text_color(&self) -> Option<[u8; 3]> {
        self.colors
            .iter()
            .rev()
            .find_map(|c| c.and_then(|c| c.text))
    }
    /// The ground: an open mark's, else the innermost span's.
    pub(super) fn ground(&self) -> Option<[u8; 3]> {
        if self.mark.is_some() {
            return self.mark_ground;
        }
        self.colors
            .iter()
            .rev()
            .find_map(|c| c.and_then(|c| c.ground))
    }
}

/// A `<span>` or `</span>` (inline HTML): coloured ones colour their text;
/// others show their text only, as before.
pub(super) fn span(inl: &mut Inlines, tag: &html::HtmlTag) {
    if tag.closing {
        inl.colors.pop();
    } else if inl.colors.len() < 64 {
        inl.colors.push(html_style::span_colors(tag));
    }
}

/// An HTML block that is one aligned paragraph: its text as aligned
/// blocks. False (nothing pushed) for anything else.
pub(super) fn aligned_block(source: &str, blocks: &mut Vec<ReadBlock>) -> bool {
    let Some((align, inner)) = html_style::aligned(source) else {
        return false;
    };
    if DEPTH.with(Cell::get) > 0 || inner.trim().is_empty() {
        return false;
    }
    DEPTH.with(|d| d.set(d.get() + 1));
    let mut events = Parser::new_ext(
        inner,
        Options::ENABLE_WIKILINKS
            | Options::ENABLE_STRIKETHROUGH
            | Options::ENABLE_TASKLISTS
            | Options::ENABLE_TABLES
            | Options::ENABLE_FOOTNOTES
            | Options::ENABLE_MATH,
    )
    .collect::<Vec<_>>()
    .into_iter()
    .peekable();
    let parsed = blocks_until(&mut events, None, MAX_CONTAINER_DEPTH - 2);
    DEPTH.with(|d| d.set(d.get() - 1));
    let Ok((mut inside, _)) = parsed else {
        return false;
    };
    if inside.is_empty() || !inside.iter().all(|b| matches!(b, ReadBlock::Text { .. })) {
        return false;
    }
    for block in &mut inside {
        if let ReadBlock::Text { spans, .. } = block {
            for span in spans {
                span.align = Some(align);
            }
        }
    }
    blocks.extend(inside);
    true
}

/// How a run of spans lines up across the column.
pub(super) fn layout_align(spans: &[Inline]) -> egui::Align {
    match spans.first().and_then(|s| s.align) {
        Some(Align::Center) => egui::Align::Center,
        Some(Align::Right) => egui::Align::Max,
        _ => egui::Align::Min,
    }
}
pub(super) fn justified(spans: &[Inline]) -> bool {
    spans.first().and_then(|s| s.align) == Some(Align::Justify)
}

/// `text` with the span's colours, adjusted to read in this appearance.
pub(super) fn colored(text: RichText, span: &Inline) -> RichText {
    let mut text = text;
    if let Some(rgb) = span.color {
        text = text.color(html_style::text_on_paper(rgb));
    }
    if let Some(rgb) = span.ground {
        text = text.background_color(html_style::ground_under_ink(rgb));
    }
    text
}

/// Live Preview: an aligned paragraph's source drawn as the Read view
/// draws it. Parsed blocks are kept by the block's key.
pub(in crate::desktop) fn draw_aligned_source(
    ui: &mut egui::Ui,
    key: u64,
    source: &str,
) -> Option<ReadLink> {
    let slot = egui::Id::new(("aligned_paragraph", key));
    let blocks = match ui
        .ctx()
        .data(|d| d.get_temp::<std::sync::Arc<Vec<ReadBlock>>>(slot))
    {
        Some(b) => b,
        None => {
            let b = std::sync::Arc::new(read_blocks(source));
            ui.ctx().data_mut(|d| d.insert_temp(slot, b.clone()));
            b
        }
    };
    let mut navigation = ReadNavigation::default();
    let mut clicked = None;
    for (i, block) in blocks.iter().enumerate() {
        if let Some(link) = ui
            .push_id(("aligned", i), |ui| {
                draw_read_block(ui, block, &mut navigation)
            })
            .inner
        {
            clicked = Some(link);
        }
    }
    clicked
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spans(text: &str) -> Vec<Inline> {
        match read_blocks(text).into_iter().next() {
            Some(ReadBlock::Text { spans, .. }) => spans,
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn coloured_spans_and_grounds_are_read_and_others_stay_text() {
        let s = spans("a <span style=\"color: #c82828\">red **bold**</span> b");
        let red = s.iter().find(|x| x.text == "red ").unwrap();
        assert_eq!(span_colors(red).text, Some([0xc8, 0x28, 0x28]));
        let bold = s.iter().find(|x| x.text == "bold").unwrap();
        assert!(bold.bold && bold.color == Some([0xc8, 0x28, 0x28]));
        assert_eq!(s.iter().find(|x| x.text == " b").unwrap().color, None);
        // Nested spans: the inner colour wins inside, the outer returns.
        let s = spans(
            "<span style=\"color: #111111\">o<span style=\"color: #222222\">i</span>o2</span>",
        );
        let colors: Vec<_> = s.iter().map(|x| (x.text.as_str(), x.color)).collect();
        assert_eq!(
            colors,
            [
                ("o", Some([0x11; 3])),
                ("i", Some([0x22; 3])),
                ("o2", Some([0x11; 3]))
            ]
        );
        // A custom ground.
        let s = spans("x <mark style=\"background: #ffee00\">g</mark> y");
        let g = s.iter().find(|x| x.text == "g").unwrap();
        assert!(g.highlight && g.ground == Some([0xff, 0xee, 0]));
        assert_eq!(span_colors(g).ground, Some([0xff, 0xee, 0]));
        // A preset mark's colour is reported too.
        let s = spans("<mark class=\"blue\">b</mark>");
        assert!(span_colors(&s[0]).ground.is_some());
        // Hostile styles: the text shows, uncoloured; unknown tags are text.
        let s = spans("<span style=\"color: red; background: url(x)\">t</span> <blink>z</blink>");
        assert!(s.iter().all(|x| x.color.is_none() && x.ground.is_none()));
        let all: String = s.iter().map(|x| x.text.as_str()).collect();
        assert_eq!(all, "t <blink>z</blink>");
    }

    #[test]
    fn aligned_paragraphs_read_their_markdown() {
        let blocks =
            read_blocks("before\n\n<p align=\"center\">Hello **you** [[Link]]</p>\n\nafter\n");
        assert_eq!(blocks.len(), 3);
        let ReadBlock::Text { spans, .. } = &blocks[1] else {
            panic!("{blocks:?}");
        };
        assert!(spans.iter().all(|s| s.align == Some(Align::Center)));
        assert!(spans.iter().any(|s| s.text == "you" && s.bold));
        assert!(spans.iter().any(|s| s.link.is_some()));
        assert_eq!(layout_align(spans), egui::Align::Center);
        // A heading inside aligns too.
        let blocks = read_blocks("<p align=\"right\"># Title</p>\n");
        assert!(
            matches!(&blocks[0], ReadBlock::Text { heading: Some(1), spans } if spans[0].align == Some(Align::Right))
        );
        // Lists inside, or a bad alignment, keep the old reading.
        let blocks = read_blocks("<p align=\"center\">- a</p>\n");
        assert!(matches!(&blocks[0], ReadBlock::Text { spans, .. } if spans[0].align.is_none()));
        let blocks = read_blocks("<p align=\"middle\">x</p>\n");
        assert!(matches!(&blocks[0], ReadBlock::Text { spans, .. } if spans[0].align.is_none()));
        // Task offsets after an aligned paragraph still point at their boxes.
        let text = "<p align=\"center\">x</p>\n\n- [ ] task\n";
        let blocks = read_blocks(text);
        let task = blocks
            .iter()
            .find_map(|b| match b {
                ReadBlock::List { items, .. } => items[0].task,
                _ => None,
            })
            .unwrap();
        assert_eq!(&text[task..task + 3], "[ ]");
    }
}
