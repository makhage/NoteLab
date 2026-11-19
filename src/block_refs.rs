//! Block references (links slice): a `^name` marker at the end of a
//! paragraph or list item, alone on the line right after it, or alone after
//! a blank line following a list, quote or table, names that block so links
//! can reach it as `[[Note#^name]]` (or `[text](Note.md#^name)`).
//!
//! Pure text functions over a note's Markdown. Lines are classified once
//! (front matter and fenced code are skipped), so every function here is
//! linear in the note's length.
use std::ops::Range;

/// Longest block name kept or written.
pub const MAX_ID: usize = 64;
/// Blocks listed from one note at most.
pub const MAX_BLOCKS: usize = 4096;
/// Characters in a block's excerpt.
const EXCERPT: usize = 120;

/// One block that can be linked: a paragraph, a list item, a quote or a
/// table, with its name when it has one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextBlock {
    /// Byte range of the block's text, without its marker.
    pub range: Range<usize>,
    /// The block's name (`^name`), when it has one.
    pub id: Option<String>,
    /// Byte range of the marker (` ^name`, or the line holding `^name`).
    pub marker: Option<Range<usize>>,
    pub kind: BlockKind,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlockKind {
    Paragraph,
    ListItem,
    Quote,
    Table,
}

/// Whether `id` is a usable block name: letters, digits and `-`.
pub fn is_block_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= MAX_ID
        && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
}

/// A trailing ` ^name` at the end of `line` (after trimming trailing
/// whitespace): the byte offset where the marker (with its leading space)
/// starts, and the name. A line that is only `^name` gives offset 0.
pub fn trailing_marker(line: &str) -> Option<(usize, &str)> {
    let trimmed = line.trim_end();
    let caret = trimmed.rfind('^')?;
    let id = &trimmed[caret + 1..];
    if !is_block_id(id) {
        return None;
    }
    let before = &trimmed[..caret];
    if before.is_empty() {
        return Some((0, id));
    }
    if !before.ends_with([' ', '\t']) {
        return None;
    }
    Some((before.trim_end().len(), id))
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Line {
    Blank,
    Heading,
    Fence,
    Rule,
    Item,
    Quote,
    Table,
    Text,
    /// Only `^name`.
    Marker,
}

fn classify(line: &str) -> Line {
    let t = line.trim();
    if t.is_empty() {
        return Line::Blank;
    }
    if trailing_marker(t).is_some_and(|(at, _)| at == 0) {
        return Line::Marker;
    }
    let indent = line.len() - line.trim_start().len();
    if indent < 4 {
        let hashes = t.bytes().take_while(|b| *b == b'#').count();
        if (1..=6).contains(&hashes) && t[hashes..].starts_with([' ', '\t']) || t == "#" {
            return Line::Heading;
        }
        if t.starts_with("```") || t.starts_with("~~~") {
            return Line::Fence;
        }
        let rule = t.chars().filter(|c| !c.is_whitespace()).collect::<String>();
        if rule.len() >= 3
            && (rule.bytes().all(|b| b == b'-')
                || rule.bytes().all(|b| b == b'*')
                || rule.bytes().all(|b| b == b'_'))
        {
            return Line::Rule;
        }
    }
    if t.starts_with('>') {
        return Line::Quote;
    }
    if t.starts_with('|') {
        return Line::Table;
    }
    let bullet = t.starts_with(['-', '*', '+']) && t[1..].starts_with([' ', '\t']);
    let digits = t.bytes().take_while(u8::is_ascii_digit).count();
    let ordered = (1..=9).contains(&digits)
        && t[digits..].starts_with(['.', ')'])
        && t[digits + 1..].starts_with([' ', '\t']);
    if bullet || ordered || matches!(t, "-" | "*" | "+") {
        return Line::Item;
    }
    Line::Text
}

/// Every linkable block in `text`, in order (at most `MAX_BLOCKS`).
pub fn blocks(text: &str) -> Vec<TextBlock> {
    let body = crate::graph::body_start(text);
    let mut out: Vec<TextBlock> = Vec::new();
    // The block being read: (kind, start, end of its last line).
    let mut open: Option<(BlockKind, usize, usize)> = None;
    // The last finished block, still waiting for a standalone marker.
    let mut last_closed: Option<usize> = None;
    let mut blank_since_close = false;
    let mut fence: Option<&str> = None;
    let mut at = body;
    let close = |open: &mut Option<(BlockKind, usize, usize)>, out: &mut Vec<TextBlock>| {
        let (kind, start, end) = open.take()?;
        if out.len() >= MAX_BLOCKS {
            return None;
        }
        let line_start = text[..end]
            .rfind('\n')
            .map_or(start, |i| (i + 1).max(start));
        let mut block = TextBlock {
            range: start..end,
            id: None,
            marker: None,
            kind,
        };
        if let Some((cut, id)) = trailing_marker(&text[line_start..end]) {
            let marker_start = line_start + cut;
            let kept = text[start..marker_start].trim_end().len();
            if kept > 0 {
                block.range = start..start + kept;
                block.id = Some(id.to_owned());
                block.marker =
                    Some(marker_start..line_start + text[line_start..end].trim_end().len());
            }
        }
        out.push(block);
        Some(out.len() - 1)
    };
    for raw in text[body..].split_inclusive('\n') {
        let line_start = at;
        at += raw.len();
        let line = raw.trim_end_matches(['\n', '\r']);
        let line_end = line_start + line.len();
        if let Some(marker) = fence {
            if line.trim_start().starts_with(marker) {
                fence = None;
            }
            continue;
        }
        let kind = classify(line);
        match kind {
            Line::Fence => {
                close(&mut open, &mut out);
                last_closed = None;
                blank_since_close = false;
                let t = line.trim_start();
                fence = Some(if t.starts_with("```") { "```" } else { "~~~" });
            }
            Line::Blank => {
                if let Some(i) = close(&mut open, &mut out) {
                    last_closed = Some(i);
                    blank_since_close = false;
                }
                if last_closed.is_some() {
                    blank_since_close = true;
                }
            }
            Line::Heading | Line::Rule => {
                close(&mut open, &mut out);
                last_closed = None;
            }
            Line::Marker => {
                let (_, id) = trailing_marker(line).expect("classified as a marker");
                let id = id.to_owned();
                // Right after a block: it names that block. After one blank
                // line: it names the block before the blank.
                let target = match close(&mut open, &mut out) {
                    Some(i) => Some(i),
                    None if blank_since_close => last_closed,
                    None => None,
                };
                if let Some(i) = target {
                    let block = &mut out[i];
                    if block.id.is_none() {
                        block.id = Some(id);
                        block.marker = Some(line_start..line_end);
                    }
                }
                last_closed = None;
                blank_since_close = false;
            }
            Line::Item => {
                close(&mut open, &mut out);
                last_closed = None;
                let content = line_start + (line.len() - line.trim_start().len());
                open = Some((BlockKind::ListItem, content, line_end));
            }
            Line::Quote | Line::Table => {
                let wanted = if kind == Line::Quote {
                    BlockKind::Quote
                } else {
                    BlockKind::Table
                };
                match &mut open {
                    Some((k, _, end)) if *k == wanted => *end = line_end,
                    _ => {
                        close(&mut open, &mut out);
                        last_closed = None;
                        open = Some((wanted, line_start, line_end));
                    }
                }
            }
            Line::Text => match &mut open {
                // Continuation of a paragraph or a list item (lazy or indented).
                Some((BlockKind::Paragraph | BlockKind::ListItem, _, end)) => *end = line_end,
                _ => {
                    close(&mut open, &mut out);
                    last_closed = None;
                    let content = line_start + (line.len() - line.trim_start().len());
                    open = Some((BlockKind::Paragraph, content, line_end));
                }
            },
        }
    }
    close(&mut open, &mut out);
    out
}

/// The block named `id` (names compare without regard to letter case).
pub fn find(text: &str, id: &str) -> Option<TextBlock> {
    blocks(text)
        .into_iter()
        .find(|b| b.id.as_deref().is_some_and(|b| b.eq_ignore_ascii_case(id)))
}

/// The Markdown an embed of block `id` shows: the block itself (with its
/// marker kept, which the reader hides).
pub fn block_text<'a>(text: &'a str, id: &str) -> Option<&'a str> {
    let block = find(text, id)?;
    let end = block
        .marker
        .map_or(block.range.end, |m| m.end.max(block.range.end));
    Some(&text[block.range.start..end])
}

/// One line of plain text describing `block`: list and quote markers and
/// Markdown punctuation dropped, whitespace collapsed, cut to a short length.
pub fn excerpt(text: &str, block: &TextBlock) -> String {
    let mut words = Vec::new();
    for line in text[block.range.clone()].lines() {
        let mut t = line.trim();
        t = t.trim_start_matches('>').trim_start();
        if block.kind == BlockKind::ListItem && words.is_empty() {
            let digits = t.bytes().take_while(u8::is_ascii_digit).count();
            if t.starts_with(['-', '*', '+']) {
                t = t[1..].trim_start();
            } else if digits > 0 && t[digits..].starts_with(['.', ')']) {
                t = t[digits + 1..].trim_start();
            }
            for task in ["[ ] ", "[x] ", "[X] "] {
                if let Some(rest) = t.strip_prefix(task) {
                    t = rest;
                }
            }
        }
        words.extend(
            t.split_whitespace()
                .map(|w| w.trim_matches(['*', '_', '`', '|'])),
        );
    }
    let joined = words
        .into_iter()
        .filter(|w| !w.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    if joined.chars().count() > EXCERPT {
        let mut cut: String = joined.chars().take(EXCERPT - 1).collect();
        cut.push('…');
        cut
    } else {
        joined
    }
}

/// A new six-character block name that `text` does not use yet, from the
/// random bytes of a fresh UUID.
pub fn fresh_id(text: &str) -> String {
    const ALPHABET: &[u8] = b"abcdefghijklmnopqrstuvwxyz0123456789";
    loop {
        let bytes = uuid::Uuid::new_v4().into_bytes();
        let id: String = bytes[..6]
            .iter()
            .map(|b| ALPHABET[usize::from(*b) % ALPHABET.len()] as char)
            .collect();
        // Start with a letter, so the name never reads as a number.
        if !id.as_bytes()[0].is_ascii_alphabetic() {
            continue;
        }
        let marker = format!("^{id}");
        if !text.contains(&marker) {
            return id;
        }
    }
}

/// `text` with `id` added to `block`: at the end of its last line for a
/// paragraph, list item or quote; on its own line after a blank line for a
/// table, where a trailing name would read as another cell. Returns the new
/// text, or `None` when the block already has a name or is out of range.
pub fn with_id(text: &str, block: &TextBlock, id: &str) -> Option<String> {
    let (at, insert) = id_insertion(text, block, id)?;
    let mut out = String::with_capacity(text.len() + insert.len());
    out.push_str(&text[..at]);
    out.push_str(&insert);
    out.push_str(&text[at..]);
    Some(out)
}

/// Where `with_id` inserts the name, and what: (byte offset, text).
pub fn id_insertion(text: &str, block: &TextBlock, id: &str) -> Option<(usize, String)> {
    if block.id.is_some()
        || !is_block_id(id)
        || block.range.end > text.len()
        || !text.is_char_boundary(block.range.end)
    {
        return None;
    }
    let end = block.range.end;
    Some(match block.kind {
        BlockKind::Table => (end, format!("\n\n^{id}")),
        _ => {
            // After the line's last non-space character.
            let line_start = text[..end]
                .rfind('\n')
                .map_or(0, |i| i + 1)
                .max(block.range.start);
            (
                line_start + text[line_start..end].trim_end().len(),
                format!(" ^{id}"),
            )
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn markers_end_paragraphs_and_list_items_or_follow_on_their_own_line() {
        let text = "---\ntags: [x]\n---\n# Title\n\nFirst paragraph\ngoes on ^first\n\n- one item ^item-1\n- two\n  ^two\n\n> quoted\n> words\n\n^quote\n\n| a | b |\n|---|---|\n| 1 | 2 |\n\n^table\n\nPlain ending.\n^next\n\n```\ncode ^no\n```\nNo marker^here\n";
        let named: Vec<_> = blocks(text)
            .into_iter()
            .map(|b| (b.id, b.kind, text[b.range].to_owned()))
            .collect();
        let want =
            |id: Option<&str>, kind, body: &str| (id.map(str::to_owned), kind, body.to_owned());
        assert_eq!(
            named,
            vec![
                want(
                    Some("first"),
                    BlockKind::Paragraph,
                    "First paragraph\ngoes on"
                ),
                want(Some("item-1"), BlockKind::ListItem, "- one item"),
                want(Some("two"), BlockKind::ListItem, "- two"),
                want(Some("quote"), BlockKind::Quote, "> quoted\n> words"),
                want(
                    Some("table"),
                    BlockKind::Table,
                    "| a | b |\n|---|---|\n| 1 | 2 |"
                ),
                want(Some("next"), BlockKind::Paragraph, "Plain ending."),
                want(None, BlockKind::Paragraph, "No marker^here"),
            ]
        );
        assert_eq!(
            block_text(text, "FIRST"),
            Some("First paragraph\ngoes on ^first")
        );
        assert_eq!(block_text(text, "table").unwrap().lines().count(), 5);
        assert!(find(text, "no").is_none());
        assert_eq!(excerpt(text, &find(text, "item-1").unwrap()), "one item");
        assert_eq!(excerpt(text, &find(text, "quote").unwrap()), "quoted words");
        assert_eq!(trailing_marker("text ^a-1 "), Some((4, "a-1")));
        assert_eq!(trailing_marker("^solo"), Some((0, "solo")));
        assert_eq!(trailing_marker("x^glued"), None);
        assert_eq!(trailing_marker("bad ^under_score"), None);
    }

    #[test]
    fn fresh_names_are_new_and_are_added_where_the_reader_finds_them() {
        let text = "# T\n\nA paragraph.\n\n- item\n\n| a |\n|---|\n";
        let id = fresh_id(text);
        assert_eq!(id.len(), 6);
        assert!(is_block_id(&id) && id.as_bytes()[0].is_ascii_alphabetic());
        let all = blocks(text);
        let para = with_id(text, &all[0], &id).unwrap();
        assert!(para.contains(&format!("A paragraph. ^{id}\n")));
        assert_eq!(find(&para, &id).unwrap().range, all[0].range);
        let item = with_id(text, &all[1], "item-id").unwrap();
        assert!(item.contains("- item ^item-id\n"));
        let table = with_id(text, &all[2], "tbl").unwrap();
        assert!(table.ends_with("|---|\n\n^tbl\n"));
        assert_eq!(find(&table, "tbl").unwrap().kind, BlockKind::Table);
        // A named block is never renamed.
        let named = blocks(&para);
        assert!(with_id(&para, &named[0], "other").is_none());
    }
}
