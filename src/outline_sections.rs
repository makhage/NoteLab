//! Panes slice: a note's headings with their places in the text, for the
//! outline pane. A heading's section runs from its line to the next
//! heading at its level or above; moving a section moves those bytes, its
//! subsections included, to just before another heading (or the end).
//! Links are not touched: the text only moves within the note.
use pulldown_cmark::{Event, HeadingLevel, Options, Parser, Tag, TagEnd};
use std::ops::Range;

/// Headings read at most.
pub const MAX_HEADINGS: usize = 2000;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Heading {
    pub level: u8,
    pub title: String,
    /// The heading's own text, from the start of its line.
    pub line: Range<usize>,
}

/// The note's headings in order (front matter and code are not headings).
pub fn headings(text: &str) -> Vec<Heading> {
    let body = crate::graph::body_start(text);
    let mut out = Vec::new();
    let mut current: Option<Heading> = None;
    for (event, span) in
        Parser::new_ext(&text[body..], Options::ENABLE_WIKILINKS).into_offset_iter()
    {
        match event {
            Event::Start(Tag::Heading { level, .. }) => {
                if out.len() >= MAX_HEADINGS {
                    break;
                }
                let start = span.start + body;
                let line_start = text[..start].rfind('\n').map_or(0, |i| i + 1);
                current = Some(Heading {
                    level: match level {
                        HeadingLevel::H1 => 1,
                        HeadingLevel::H2 => 2,
                        HeadingLevel::H3 => 3,
                        HeadingLevel::H4 => 4,
                        HeadingLevel::H5 => 5,
                        HeadingLevel::H6 => 6,
                    },
                    title: String::new(),
                    line: line_start..span.end + body,
                });
            }
            Event::Text(t) | Event::Code(t) => {
                if let Some(h) = &mut current {
                    if h.title.chars().count() < 200 {
                        h.title.push_str(&t);
                    }
                }
            }
            Event::SoftBreak | Event::HardBreak => {
                if let Some(h) = &mut current {
                    h.title.push(' ');
                }
            }
            Event::End(TagEnd::Heading(_)) => {
                if let Some(mut h) = current.take() {
                    h.title = h.title.trim().to_owned();
                    out.push(h);
                }
            }
            _ => {}
        }
    }
    out
}

/// Byte range of heading `i`'s section in `text`.
pub fn section(text: &str, headings: &[Heading], i: usize) -> Range<usize> {
    let h = &headings[i];
    let end = headings[i + 1..]
        .iter()
        .find(|n| n.level <= h.level)
        .map_or(text.len(), |n| n.line.start);
    h.line.start..end
}

/// The heading whose section holds byte `at` (the nearest heading at or
/// before it), if any.
pub fn containing(headings: &[Heading], at: usize) -> Option<usize> {
    headings.iter().rposition(|h| h.line.start <= at)
}

/// Move heading `from`'s section to just before heading `to` (or to the
/// end when `to == headings.len()`). Returns the new text and where the
/// moved section now starts; `None` when nothing would move (the place is
/// inside the section itself, or is where it already is).
pub fn move_section(
    text: &str,
    headings: &[Heading],
    from: usize,
    to: usize,
) -> Option<(String, usize)> {
    if from >= headings.len() || to > headings.len() {
        return None;
    }
    let moved = section(text, headings, from);
    let at = headings.get(to).map_or(text.len(), |h| h.line.start);
    if at >= moved.start && at <= moved.end {
        return None;
    }
    let mut block = text[moved.clone()].to_owned();
    if !block.ends_with('\n') {
        block.push('\n');
    }
    // What stays, with the section taken out.
    let mut rest = String::with_capacity(text.len() + 2);
    rest.push_str(&text[..moved.start]);
    rest.push_str(&text[moved.end..]);
    let at = if at > moved.end {
        at - (moved.end - moved.start)
    } else {
        at
    };
    let mut out = String::with_capacity(text.len() + 2);
    out.push_str(&rest[..at]);
    if !out.is_empty() && !out.ends_with('\n') {
        out.push('\n');
    }
    // Keep a blank line between a paragraph and the moved heading.
    if at == rest.len() && !out.is_empty() && !out.ends_with("\n\n") {
        out.push('\n');
    }
    let start = out.len();
    out.push_str(&block);
    if at < rest.len() && !block.ends_with("\n\n") {
        out.push('\n');
    }
    out.push_str(&rest[at..]);
    // A note that ended without a newline keeps that, unless the moved
    // section is now last.
    if !text.ends_with('\n') && at < rest.len() {
        while out.ends_with('\n') {
            out.pop();
        }
    }
    Some((out, start))
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOTE: &str = "---\ntitle: x\n---\n# Title\n\nIntro.\n\n## One\n\nFirst.\n\n### One a\n\nDeep.\n\n## Two\n\nSecond [[Link]].\n\n## Three\n\nThird.\n";

    fn titles(text: &str) -> Vec<String> {
        headings(text).into_iter().map(|h| h.title).collect()
    }

    #[test]
    fn headings_skip_front_matter_and_code() {
        let text = format!("{NOTE}\n```\n# not a heading\n```\nSetext\n---\n");
        let h = headings(&text);
        assert_eq!(
            titles(&text),
            ["Title", "One", "One a", "Two", "Three", "Setext"]
        );
        assert_eq!(&text[h[1].line.clone()], "## One\n");
        assert_eq!(h[2].level, 3);
        assert_eq!(
            &text[section(&text, &h, 1)],
            "## One\n\nFirst.\n\n### One a\n\nDeep.\n\n"
        );
        assert_eq!(containing(&h, text.find("Deep").unwrap()), Some(2));
        assert_eq!(containing(&h, 0), None);
    }

    #[test]
    fn a_section_moves_with_its_subsections_and_links() {
        let h = headings(NOTE);
        // "One" (with "One a") after "Two": before "Three".
        let (moved, start) = move_section(NOTE, &h, 1, 4).unwrap();
        assert_eq!(
            moved,
            "---\ntitle: x\n---\n# Title\n\nIntro.\n\n## Two\n\nSecond [[Link]].\n\n## One\n\nFirst.\n\n### One a\n\nDeep.\n\n## Three\n\nThird.\n"
        );
        assert!(moved[start..].starts_with("## One\n"));
        assert_eq!(moved.len(), NOTE.len());
        // "Three" to the top of the body (before "One").
        let (up, start) = move_section(NOTE, &h, 4, 1).unwrap();
        assert!(
            up.contains("Intro.\n\n## Three\n\nThird.\n\n## One"),
            "{up}"
        );
        assert!(up[start..].starts_with("## Three"));
        assert!(up.ends_with("Second [[Link]].\n\n"), "{up:?}");
        // To the end.
        let (end, _) = move_section(NOTE, &h, 1, h.len()).unwrap();
        assert!(
            end.ends_with("## Three\n\nThird.\n\n## One\n\nFirst.\n\n### One a\n\nDeep.\n\n"),
            "{end}"
        );
        // Into itself, or where it is: nothing moves.
        assert!(move_section(NOTE, &h, 1, 2).is_none());
        assert!(move_section(NOTE, &h, 1, 1).is_none());
        assert!(
            move_section(NOTE, &h, 1, 3).is_none(),
            "already right before Two"
        );
        assert!(move_section(NOTE, &h, 9, 0).is_none());
        // Every line is kept exactly once.
        let mut a: Vec<_> = NOTE.lines().filter(|l| !l.is_empty()).collect();
        let mut b: Vec<_> = up.lines().filter(|l| !l.is_empty()).collect();
        a.sort();
        b.sort();
        assert_eq!(a, b);
    }

    #[test]
    fn a_last_section_without_a_newline_moves_cleanly() {
        let text = "# A\n\nText a.\n\n# B\n\nText b.";
        let h = headings(text);
        let (moved, _) = move_section(text, &h, 1, 0).unwrap();
        assert_eq!(moved, "# B\n\nText b.\n\n# A\n\nText a.");
        let back = headings(&moved);
        let (again, _) = move_section(&moved, &back, 1, 0).unwrap();
        assert_eq!(again, "# A\n\nText a.\n\n# B\n\nText b.");
    }
}
