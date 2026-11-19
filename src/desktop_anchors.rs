//! Display navigation only: fragments do not become graph evidence or source IDs.
use super::{egui, ReadBlock};
use std::collections::{BTreeMap, BTreeSet};

const MAX_HEADINGS: usize = 4096;

pub(in crate::desktop) struct PendingReadJump {
    pub note_id: String,
    /// Already decoded by graph indexing; never URL-decode this again.
    pub fragment: String,
    pub wiki: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::desktop) enum ScrollTarget {
    Top,
    Heading(usize),
}
#[derive(Debug, PartialEq, Eq)]
pub(in crate::desktop) enum AnchorError {
    Missing,
    Ambiguous,
    Unavailable,
}
impl AnchorError {
    pub(in crate::desktop) fn notice(&self, fragment: &str) -> String {
        let name: String = fragment.chars().take(160).collect();
        match self {
            Self::Missing => format!("Opened the note, but heading “{name}” was not found in the displayed text."),
            Self::Ambiguous => format!("Opened the note, but several headings match “{name}”. Use a distinct heading or its numbered Markdown anchor."),
            Self::Unavailable => "Opened the note, but heading navigation is unavailable for this document's structure. You can still read its text.".into(),
        }
    }
}

fn title_key(title: &str) -> String {
    title
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}
fn slug(title: &str) -> String {
    let result: String = title_key(title)
        .chars()
        .filter_map(|c| {
            if c == ' ' {
                Some('-')
            } else if c.is_alphanumeric() || matches!(c, '_' | '-') {
                Some(c)
            } else {
                None
            }
        })
        .collect();
    if result.is_empty() {
        "section".into()
    } else {
        result
    }
}
fn headings(blocks: &[ReadBlock], found: &mut Vec<(u8, String)>) -> Result<(), AnchorError> {
    for block in blocks {
        match block {
            ReadBlock::Text {
                heading: Some(level),
                spans,
            } => {
                if found.len() == MAX_HEADINGS {
                    return Err(AnchorError::Unavailable);
                }
                found.push((*level, spans.iter().map(|s| s.text.as_str()).collect()));
            }
            ReadBlock::Quote(blocks)
            | ReadBlock::Callout { blocks, .. }
            | ReadBlock::Footnote { blocks, .. } => headings(blocks, found)?,
            ReadBlock::List { items, .. } => {
                for item in items {
                    headings(&item.blocks, found)?;
                }
            }
            ReadBlock::OriginalMarkdown(_) => return Err(AnchorError::Unavailable),
            _ => {}
        }
    }
    Ok(())
}

/// One displayed heading and the Markdown anchor that `resolve_anchor` maps
/// back to it. This is the only anchor convention: reader navigation and link
/// authoring both use it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::desktop) struct HeadingAnchor {
    /// Document-order heading index, counting the hidden leading title.
    pub index: usize,
    pub level: u8,
    pub title: String,
    pub anchor: String,
}

/// Every heading in document order, including nested quote/list and setext
/// headings but never code. Anchors are lowercased, whitespace-normalized
/// slugs; repeats take the natural `-N` suffix, skipping anchors already used.
pub(in crate::desktop) fn heading_anchors(
    blocks: &[ReadBlock],
) -> Result<Vec<HeadingAnchor>, AnchorError> {
    let mut found = Vec::new();
    headings(blocks, &mut found)?;
    let mut used = BTreeSet::new();
    let mut suffixes = BTreeMap::<String, usize>::new();
    Ok(found
        .into_iter()
        .enumerate()
        .map(|(index, (level, title))| {
            let base = slug(&title);
            let suffix = suffixes.entry(base.clone()).or_default();
            let mut anchor = if *suffix > 0 {
                format!("{base}-{suffix}")
            } else {
                base.clone()
            };
            while !used.insert(anchor.clone()) {
                *suffix += 1;
                anchor = format!("{base}-{suffix}");
            }
            HeadingAnchor {
                index,
                level,
                title,
                anchor,
            }
        })
        .collect())
}

pub(in crate::desktop) fn resolve_anchor(
    blocks: &[ReadBlock],
    fragment: &str,
    wiki: bool,
) -> Result<ScrollTarget, AnchorError> {
    if fragment.is_empty() {
        return Ok(ScrollTarget::Top);
    }
    let headings = heading_anchors(blocks)?;
    let key = title_key(fragment);
    let matches: Vec<_> = headings
        .iter()
        .filter(|h| title_key(&h.title) == key)
        .map(|h| h.index)
        .collect();
    let exact = || match matches.as_slice() {
        [index] => Ok(ScrollTarget::Heading(*index)),
        [] => Err(AnchorError::Missing),
        _ => Err(AnchorError::Ambiguous),
    };
    if wiki && !matches.is_empty() {
        return exact();
    }
    // Anchors are unique, so the first equal anchor is the only one.
    if let Some(heading) = headings.iter().find(|h| h.anchor == key) {
        return Ok(ScrollTarget::Heading(heading.index));
    }
    exact()
}

#[derive(Default)]
pub(in crate::desktop) struct ReadNavigation {
    target: Option<ScrollTarget>,
    heading_index: usize,
}
impl ReadNavigation {
    pub(in crate::desktop) fn new(target: ScrollTarget) -> Self {
        Self {
            target: Some(target),
            ..Default::default()
        }
    }
    pub(in crate::desktop) fn begin(&mut self, ui: &mut egui::Ui) {
        if self.target == Some(ScrollTarget::Top) {
            ui.scroll_to_cursor(Some(egui::Align::Min));
            self.target = None;
        }
    }
    pub(super) fn heading(&mut self, ui: &mut egui::Ui, rect: egui::Rect) {
        if self.target == Some(ScrollTarget::Heading(self.heading_index)) {
            ui.scroll_to_rect(rect, Some(egui::Align::Min));
            self.target = None;
        }
        self.heading_index += 1;
    }
    pub(in crate::desktop) fn skip_title(&mut self, ui: &mut egui::Ui) {
        self.heading(
            ui,
            egui::Rect::from_min_size(ui.next_widget_position(), egui::vec2(1.0, 1.0)),
        );
    }
}

#[cfg(test)]
#[path = "desktop_anchor_tests.rs"]
mod tests;
