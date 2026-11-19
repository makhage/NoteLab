//! Links slice: `^name` block markers in the Read view. A marker at the end
//! of a paragraph (or alone on the next line) is hidden and kept on the
//! paragraph's last span; a marker alone after a list, quote or table
//! becomes an invisible block that names the block before it. A link to a
//! block scrolls to it and highlights it for a moment.
use super::{egui, Inline, ReadBlock};
use crate::block_refs::trailing_marker;

/// Remove a trailing `^name` from a paragraph's spans and return the name.
fn take(spans: &mut Vec<Inline>) -> Option<String> {
    let last = spans.last()?;
    if last.code
        || last.link.is_some()
        || last.image.is_some()
        || last.math.is_some()
        || last.footnote
    {
        return None;
    }
    let (cut, id) = trailing_marker(&last.text)?;
    let id = id.to_owned();
    let keep = last.text[..cut].trim_end().to_owned();
    if keep.is_empty() {
        spans.pop();
        // The soft break before a marker on its own line.
        while spans.last().is_some_and(|s| {
            s.text.trim().is_empty() && s.link.is_none() && s.image.is_none() && s.math.is_none()
        }) {
            spans.pop();
        }
    } else if let Some(last) = spans.last_mut() {
        last.text = keep;
    }
    Some(id)
}

/// The name of an invisible marker block.
pub(in crate::desktop) fn marker(block: &ReadBlock) -> Option<&str> {
    match block {
        ReadBlock::Text {
            heading: None,
            spans,
        } if spans.len() == 1 && spans[0].text.is_empty() => spans[0].block_id.as_deref(),
        _ => None,
    }
}

/// The name a paragraph carries.
fn named(block: &ReadBlock) -> Option<&str> {
    match block {
        ReadBlock::Text {
            heading: None,
            spans,
        } => spans.last()?.block_id.as_deref(),
        _ => None,
    }
}

/// Push a paragraph, taking its block marker off. `always` keeps an empty
/// paragraph (as a parsed paragraph always was).
pub(super) fn push_text(blocks: &mut Vec<ReadBlock>, mut spans: Vec<Inline>, always: bool) {
    let Some(id) = take(&mut spans) else {
        if always || !spans.is_empty() {
            blocks.push(ReadBlock::Text {
                heading: None,
                spans,
            });
        }
        return;
    };
    if spans.is_empty() {
        // A marker alone: it names the paragraph right before it, or else
        // stays as an invisible block after a list, quote or table.
        if let Some(ReadBlock::Text {
            heading: None,
            spans: prev,
        }) = blocks.last_mut()
        {
            let real = prev.iter().any(|s| !s.text.is_empty());
            if let Some(last) = prev.last_mut().filter(|l| real && l.block_id.is_none()) {
                last.block_id = Some(id);
                return;
            }
        }
        blocks.push(ReadBlock::Text {
            heading: None,
            spans: vec![Inline {
                block_id: Some(id),
                ..Inline::default()
            }],
        });
        return;
    }
    if let Some(last) = spans.last_mut() {
        last.block_id = Some(id);
    }
    blocks.push(ReadBlock::Text {
        heading: None,
        spans,
    });
}

/// Whether `blocks` (at any depth) hold the block named `id`.
pub(in crate::desktop) fn has_block(blocks: &[ReadBlock], id: &str) -> bool {
    blocks.iter().any(|b| match b {
        ReadBlock::Text { spans, .. } => spans.iter().any(|s| {
            s.block_id
                .as_deref()
                .is_some_and(|b| b.eq_ignore_ascii_case(id))
        }),
        ReadBlock::List { items, .. } => items.iter().any(|i| has_block(&i.blocks, id)),
        ReadBlock::Quote(blocks)
        | ReadBlock::Callout { blocks, .. }
        | ReadBlock::Footnote { blocks, .. } => has_block(blocks, id),
        _ => false,
    })
}

/// A block being drawn that a link points at.
pub(in crate::desktop) struct Mark {
    shape: egui::layers::ShapeIdx,
    top: f32,
}

fn mark_if(ui: &mut egui::Ui, id: Option<&str>) -> Option<Mark> {
    let id = id?;
    let focus = crate::desktop::links_view::focused_block(ui.ctx())?;
    if !focus.eq_ignore_ascii_case(id) {
        return None;
    }
    Some(Mark {
        shape: ui.painter().add(egui::Shape::Noop),
        top: ui.next_widget_position().y,
    })
}

/// Before drawing `block`: a mark when it is the linked block.
pub(super) fn mark(ui: &mut egui::Ui, block: &ReadBlock) -> Option<Mark> {
    mark_if(ui, named(block))
}

/// Before drawing top-level block `i`: a mark when the invisible marker
/// after it names the linked block.
pub(in crate::desktop) fn mark_before_marker(
    ui: &mut egui::Ui,
    blocks: &[ReadBlock],
    i: usize,
) -> Option<Mark> {
    mark_if(ui, blocks.get(i + 1).and_then(marker))
}

/// After drawing a marked block: highlight it, and scroll to it once.
pub(in crate::desktop) fn marked(ui: &mut egui::Ui, mark: Option<Mark>) {
    let Some(mark) = mark else {
        return;
    };
    let full = ui.max_rect();
    let rect = egui::Rect::from_min_max(
        egui::pos2(full.left(), mark.top),
        egui::pos2(full.right(), ui.min_rect().bottom().max(mark.top + 4.0)),
    );
    let strength = crate::desktop::links_view::block_shown(ui, rect);
    ui.painter().set(
        mark.shape,
        egui::Shape::rect_filled(
            rect.expand2(egui::vec2(6.0, 2.0)),
            4.0,
            crate::desktop::theme::blue().gamma_multiply(0.16 * strength),
        ),
    );
}

#[cfg(test)]
mod tests {
    use super::super::read_blocks;
    use super::*;

    fn plain(block: &ReadBlock) -> String {
        match block {
            ReadBlock::Text { spans, .. } => spans.iter().map(|s| s.text.as_str()).collect(),
            ReadBlock::List { items, .. } => items
                .iter()
                .map(|i| i.blocks.iter().map(plain).collect::<String>())
                .collect::<Vec<_>>()
                .join("|"),
            _ => String::new(),
        }
    }

    #[test]
    fn markers_are_hidden_and_kept_on_their_block() {
        let blocks = read_blocks(
            "First paragraph ^one\n\nSecond\n^two\n\n- item ^three\n- other\n\n| a |\n|---|\n| 1 |\n\n^four\n\nAfter a paragraph.\n\n^five\n",
        );
        let shown: Vec<_> = blocks.iter().map(plain).collect();
        assert_eq!(
            shown,
            vec![
                "First paragraph",
                "Second",
                "item|other",
                "",
                "",
                "After a paragraph."
            ]
        );
        assert_eq!(named(&blocks[0]), Some("one"));
        assert_eq!(named(&blocks[1]), Some("two"));
        assert!(matches!(blocks[3], ReadBlock::Table(_)));
        assert_eq!(marker(&blocks[4]), Some("four"));
        assert_eq!(named(&blocks[5]), Some("five"));
        for id in ["one", "TWO", "three", "four", "five"] {
            assert!(has_block(&blocks, id), "{id}");
        }
        assert!(!has_block(&blocks, "six"));
        // Not a marker: glued to a word, or in code.
        let kept = read_blocks("x^glued and `code ^no`\n");
        assert_eq!(plain(&kept[0]), "x^glued and code ^no");
    }
}
