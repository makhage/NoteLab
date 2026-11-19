//! PDF slice: the Read view's blocks as the PDF layout's blocks. Pictures
//! and display formulas inside a paragraph become blocks of their own, as
//! the Read view draws them; `![[note]]` paragraphs become embeds the
//! exporter fills in; callouts and `<details>` print as written.
use super::*;
use crate::desktop::pdf_export::layout as out;

fn link_to(link: &ReadLink) -> out::LinkTo {
    let d = link.destination.trim();
    let mail = d
        .get(..7)
        .is_some_and(|p| p.eq_ignore_ascii_case("mailto:"));
    if link.is_external() || mail {
        return out::LinkTo::Web(d.to_owned());
    }
    match d.strip_prefix('#') {
        Some(h) if !h.starts_with('^') && !h.is_empty() => {
            let h = crate::graph::decode_destination(h).unwrap_or_else(|| h.to_owned());
            out::LinkTo::Heading(h)
        }
        _ => out::LinkTo::Note,
    }
}

fn span(s: &Inline) -> out::Span {
    let footnote = s.footnote.then(|| {
        s.text
            .trim()
            .trim_start_matches('[')
            .trim_end_matches(']')
            .to_owned()
    });
    out::Span {
        text: footnote.clone().unwrap_or_else(|| s.text.clone()),
        bold: s.bold,
        italic: s.italic && s.math.is_none(),
        code: s.code,
        strike: s.strike,
        underline: s.underline,
        highlight: s.highlight.then(|| {
            s.mark
                .and_then(|c| out::hex(&c.css()))
                .unwrap_or(out::HIGHLIGHT)
        }),
        sup: s.sup || footnote.is_some(),
        sub: s.sub,
        kbd: s.kbd,
        link: match footnote {
            Some(label) => Some(out::LinkTo::Footnote(label)),
            None => s.link.as_ref().map(link_to),
        },
        math: s
            .math
            .as_ref()
            .filter(|t| !t.display)
            .map(|t| t.source.clone()),
    }
}

/// A paragraph's spans, split where a picture or a display formula sits.
fn paragraph(spans: &[Inline], heading: Option<u8>, blocks: &mut Vec<out::Block>) {
    let mut run: Vec<out::Span> = Vec::new();
    let flush = |run: &mut Vec<out::Span>, blocks: &mut Vec<out::Block>| {
        if run
            .iter()
            .all(|s| s.text.trim().is_empty() && s.math.is_none())
        {
            run.clear();
            return;
        }
        let spans = std::mem::take(run);
        blocks.push(match heading {
            Some(level) => out::Block::Heading(level, spans),
            None => out::Block::Paragraph(spans),
        });
    };
    for s in spans {
        if let Some(image) = &s.image {
            flush(&mut run, blocks);
            if image.is_picture() {
                blocks.push(out::Block::Picture(out::Picture {
                    target: image.target.clone(),
                    wiki: image.wiki,
                    alt: image.alt.clone(),
                    width: image.width,
                    key: None,
                    pixels: None,
                    problem: None,
                    link: s.link.as_ref().map(link_to),
                }));
            } else {
                blocks.push(out::Block::Paragraph(vec![out::Span {
                    text: image.label(),
                    italic: true,
                    ..Default::default()
                }]));
            }
            continue;
        }
        if let Some(tex) = s.math.as_ref().filter(|t| t.display) {
            flush(&mut run, blocks);
            blocks.push(out::Block::Math(vec![tex.source.clone()]));
            continue;
        }
        run.push(span(s));
    }
    flush(&mut run, blocks);
}

/// `blocks` for the PDF layout.
pub(in crate::desktop) fn pdf_blocks(blocks: &[ReadBlock]) -> Vec<out::Block> {
    let mut result = Vec::with_capacity(blocks.len());
    for block in blocks {
        convert(block, &mut result);
    }
    result
}

fn convert(block: &ReadBlock, out: &mut Vec<out::Block>) {
    if block_ids::marker(block).is_some() {
        return;
    }
    if let Some(link) = block.embed_target() {
        out.push(out::Block::Embed {
            target: link.destination.clone(),
            title: link.destination.clone(),
            blocks: None,
        });
        return;
    }
    let all = |blocks: &[ReadBlock]| pdf_blocks(blocks);
    let spans = |spans: &[Inline]| spans.iter().map(span).collect::<Vec<_>>();
    match block {
        ReadBlock::Text { heading, spans } => paragraph(spans, *heading, out),
        ReadBlock::List { start, items } => out.push(out::Block::List {
            start: *start,
            items: items
                .iter()
                .map(|i| out::Item {
                    checked: i.checked,
                    blocks: all(&i.blocks),
                })
                .collect(),
        }),
        ReadBlock::Quote(blocks) => out.push(out::Block::Quote(all(blocks))),
        ReadBlock::Code { language, text } if super::super::mermaid::is_mermaid(language) => {
            out.push(out::Block::Diagram(text.clone()))
        }
        ReadBlock::Code { language, text } => out.push(out::Block::Code {
            language: language.clone(),
            text: text.clone(),
        }),
        ReadBlock::Table(table) => out.push(out::Block::Table {
            align: table
                .alignments
                .iter()
                .map(|a| match a {
                    Alignment::Center => out::Align::Center,
                    Alignment::Right => out::Align::Right,
                    _ => out::Align::Left,
                })
                .collect(),
            header: table.header.iter().map(|c| spans(c)).collect(),
            rows: table
                .rows
                .iter()
                .map(|r| r.iter().map(|c| spans(c)).collect())
                .collect(),
        }),
        ReadBlock::Rule => out.push(out::Block::Rule),
        ReadBlock::Callout {
            kind,
            title,
            blocks,
            ..
        } => out.push(out::Block::Callout {
            kind: kind.clone(),
            title: spans(title),
            blocks: all(blocks),
        }),
        ReadBlock::Details {
            summary,
            open,
            blocks,
        } => out.push(out::Block::Details {
            summary: spans(summary),
            open: *open,
            blocks: all(blocks),
        }),
        ReadBlock::Footnote { label, blocks } => out.push(out::Block::Footnote {
            label: label.clone(),
            blocks: all(blocks),
        }),
        ReadBlock::Properties(rows) => out.push(out::Block::Properties(rows.clone())),
        ReadBlock::Math { tex, .. } => out.push(out::Block::Math(tex.clone())),
        ReadBlock::OriginalMarkdown(text) => out.push(out::Block::Plain(text.clone())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn read_blocks_become_layout_blocks() {
        let text = "---\nstatus: draft\n---\n# Title\n\nSome **bold** and ==marked== text with a [site](https://example.org), a [[#Plans|jump]] and a note[^1].\n\n![[pic.png|200]]\n\n- [x] done\n- [ ] open\n\n> [!tip] Hint\n> inside\n\n```mermaid\ngraph TD\nA-->B\n```\n\n$$x^2$$\n\n![[Other note]]\n\n[^1]: The note.\n";
        let blocks = pdf_blocks(&read_blocks(text));
        let kinds: Vec<&str> = blocks
            .iter()
            .map(|b| match b {
                out::Block::Heading(..) => "heading",
                out::Block::Properties(_) => "properties",
                out::Block::Paragraph(_) => "paragraph",
                out::Block::Picture(_) => "picture",
                out::Block::List { .. } => "list",
                out::Block::Callout { .. } => "callout",
                out::Block::Diagram(_) => "diagram",
                out::Block::Math(_) => "math",
                out::Block::Embed { .. } => "embed",
                out::Block::Footnote { .. } => "footnote",
                _ => "other",
            })
            .collect();
        assert_eq!(
            kinds,
            [
                "heading",
                "properties",
                "paragraph",
                "picture",
                "list",
                "callout",
                "diagram",
                "math",
                "embed",
                "footnote"
            ]
        );
        let out::Block::Paragraph(spans) = &blocks[2] else {
            panic!("{:?}", blocks[2])
        };
        assert!(spans.iter().any(|s| s.bold && s.text == "bold"));
        assert!(spans
            .iter()
            .any(|s| s.highlight.is_some() && s.text == "marked"));
        assert!(spans
            .iter()
            .any(|s| s.link == Some(out::LinkTo::Web("https://example.org".into()))));
        assert!(spans
            .iter()
            .any(|s| s.link == Some(out::LinkTo::Heading("Plans".into()))));
        assert!(spans
            .iter()
            .any(|s| s.link == Some(out::LinkTo::Footnote("1".into())) && s.sup));
        let out::Block::Picture(p) = &blocks[3] else {
            panic!("{:?}", blocks[3])
        };
        assert_eq!((p.target.as_str(), p.width), ("pic.png", Some(200)));
        let out::Block::List { items, .. } = &blocks[4] else {
            panic!("{:?}", blocks[4])
        };
        assert_eq!(items[0].checked, Some(true));
        assert_eq!(items[1].checked, Some(false));
    }
}
