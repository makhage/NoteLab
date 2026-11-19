//! Tags written in notes: inline `#tag` and `#nested/tag` in prose (never in
//! code, link destinations or URLs), plus a front-matter `tags:` field as an
//! inline list, a bracketed list or a block list. Tags compare without case.
use pulldown_cmark::{Event, Options, Parser, Tag, TagEnd};
use std::collections::BTreeMap;
use std::ops::Range;

const MAX_TAG_CHARS: usize = 120;

fn tag_char(c: char) -> bool {
    c.is_alphanumeric() || matches!(c, '_' | '-' | '/')
}

/// The tag starting just after a `#` at `rest`, if it is one: at least one
/// non-digit, no leading or trailing `/`, bounded length.
fn tag_at(rest: &str) -> Option<&str> {
    let end = rest
        .char_indices()
        .find(|(_, c)| !tag_char(*c))
        .map_or(rest.len(), |(i, _)| i);
    let tag = rest[..end].trim_end_matches('/');
    (!tag.is_empty()
        && !tag.starts_with('/')
        && !tag.contains("//")
        && tag.chars().any(|c| !c.is_ascii_digit())
        && tag.chars().count() <= MAX_TAG_CHARS)
        .then_some(tag)
}

/// Inline tags with the byte range of each (including the `#`).
pub fn inline_tags(text: &str) -> Vec<(String, Range<usize>)> {
    let mut out = Vec::new();
    let body = front_matter(text).map_or(0, |(_, end)| end);
    let mut in_code = 0usize;
    let mut in_link = 0usize;
    for (event, span) in
        Parser::new_ext(&text[body..], Options::ENABLE_WIKILINKS).into_offset_iter()
    {
        let span = span.start + body..span.end + body;
        match event {
            Event::Start(Tag::CodeBlock(_)) => in_code += 1,
            Event::End(TagEnd::CodeBlock) => in_code = in_code.saturating_sub(1),
            Event::Start(Tag::Link { .. } | Tag::Image { .. }) => in_link += 1,
            Event::End(TagEnd::Link | TagEnd::Image) => in_link = in_link.saturating_sub(1),
            Event::Text(_) if in_code == 0 && in_link == 0 => {
                let chunk = &text[span.clone()];
                for (i, _) in chunk.match_indices('#') {
                    let before = chunk[..i].chars().next_back();
                    // A tag starts a word: not "a#b", "##", or a URL fragment.
                    let starts_word = match before {
                        None => {
                            span.start == 0 || {
                                let prior = text[..span.start].chars().next_back();
                                prior.is_none_or(|c| c.is_whitespace() || "([{,;:'\"".contains(c))
                            }
                        }
                        Some(c) => c.is_whitespace() || "([{,;:'\"".contains(c),
                    };
                    if !starts_word {
                        continue;
                    }
                    if let Some(tag) = tag_at(&chunk[i + 1..]) {
                        let start = span.start + i;
                        out.push((tag.to_owned(), start..start + 1 + tag.len()));
                    }
                }
            }
            _ => {}
        }
    }
    out
}

/// The front matter's YAML text and the byte offset where the body starts.
pub(crate) fn front_matter(text: &str) -> Option<(&str, usize)> {
    let rest = text
        .strip_prefix("---\n")
        .or_else(|| text.strip_prefix("---\r\n"))?;
    let open = text.len() - rest.len();
    let mut at = 0;
    for line in rest.split_inclusive('\n') {
        if line.trim_end() == "---" || line.trim_end() == "..." {
            return Some((&rest[..at], open + at + line.len()));
        }
        at += line.len();
    }
    None
}

/// Tags named in the front matter's `tags:` (or `tag:`) field.
pub fn front_matter_tags(text: &str) -> Vec<String> {
    let Some((yaml, _)) = front_matter(text) else {
        return Vec::new();
    };
    let clean = |s: &str| {
        let s = s.trim().trim_matches(|c| c == '"' || c == '\'').trim();
        tag_at(s.strip_prefix('#').unwrap_or(s))
            .filter(|t| t.len() == s.trim_start_matches('#').len())
            .map(str::to_owned)
    };
    let mut out = Vec::new();
    let mut lines = yaml.lines().peekable();
    while let Some(line) = lines.next() {
        let Some(value) = line
            .strip_prefix("tags:")
            .or_else(|| line.strip_prefix("tag:"))
        else {
            continue;
        };
        let value = value.trim();
        if value.is_empty() {
            // A block list: following "- item" lines.
            while let Some(item) = lines.peek().and_then(|l| l.trim_start().strip_prefix("- ")) {
                out.extend(clean(item));
                lines.next();
            }
        } else {
            let value = value
                .strip_prefix('[')
                .and_then(|v| v.strip_suffix(']'))
                .unwrap_or(value);
            out.extend(
                value
                    .split([',', ' '])
                    .filter(|s| !s.trim().is_empty())
                    .filter_map(clean),
            );
        }
    }
    out
}

/// Every tag in a note, once each, in first-seen spelling.
pub fn note_tags(text: &str) -> Vec<String> {
    let mut seen = BTreeMap::new();
    for tag in front_matter_tags(text)
        .into_iter()
        .chain(inline_tags(text).into_iter().map(|(t, _)| t))
    {
        seen.entry(tag.to_lowercase()).or_insert(tag);
    }
    let mut tags: Vec<_> = seen.into_values().collect();
    tags.sort_by_key(|t| t.to_lowercase());
    tags
}

/// One tag across a notebook: its spelling and the notes that use it
/// (directly or through a nested tag below it).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TagCount {
    pub tag: String,
    pub depth: usize,
    /// Notes with this tag or a tag nested below it.
    pub notes: Vec<usize>,
    /// Notes with exactly this tag.
    pub direct: Vec<usize>,
}

/// Tags across `texts` (by index), with each parent of a nested tag listed
/// before its children and counting their notes too. Sorted by path.
pub fn index<'a>(texts: impl IntoIterator<Item = &'a str>) -> Vec<TagCount> {
    aggregate(texts.into_iter().map(note_tags))
}

/// `index` from each note's `note_tags`, for callers that cache them.
pub fn aggregate<T: AsRef<[String]>>(per_note: impl IntoIterator<Item = T>) -> Vec<TagCount> {
    let mut tags: BTreeMap<String, TagCount> = BTreeMap::new();
    for (i, note) in per_note.into_iter().enumerate() {
        for tag in note.as_ref() {
            let mut prefix = String::new();
            let parts = tag.split('/').count();
            for (n, part) in tag.split('/').enumerate() {
                if n > 0 {
                    prefix.push('/');
                }
                prefix.push_str(part);
                let entry = tags
                    .entry(prefix.to_lowercase())
                    .or_insert_with(|| TagCount {
                        tag: prefix.clone(),
                        depth: n,
                        notes: Vec::new(),
                        direct: Vec::new(),
                    });
                if entry.notes.last() != Some(&i) {
                    entry.notes.push(i);
                }
                if n + 1 == parts && entry.direct.last() != Some(&i) {
                    entry.direct.push(i);
                }
            }
        }
    }
    // Order by path segments, so a tag's nested tags follow it directly
    // ("a", "a/b", then "a-c").
    let mut out: Vec<_> = tags.into_iter().collect();
    out.sort_by(|(a, _), (b, _)| a.split('/').cmp(b.split('/')));
    out.into_iter().map(|(_, t)| t).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inline_tags_are_found_in_prose_only() {
        let text = "# Heading\n\nPlans #work and #work/q1, (#idea) #2027 #ok-2027 a#b ##x\n\n`#code` and [#label](#frag) <https://x.org/#top>\n\n```\n#fenced\n```\n#end";
        let tags: Vec<_> = inline_tags(text).into_iter().map(|(t, _)| t).collect();
        assert_eq!(tags, ["work", "work/q1", "idea", "ok-2027", "end"]);
        for (tag, range) in inline_tags(text) {
            assert_eq!(&text[range], format!("#{tag}"));
        }
    }

    #[test]
    fn front_matter_tags_in_every_list_form() {
        assert_eq!(
            front_matter_tags("---\ntags: [alpha, \"beta\"]\n---\nBody"),
            ["alpha", "beta"]
        );
        assert_eq!(
            front_matter_tags("---\ntags: alpha, #beta\n---\n"),
            ["alpha", "beta"]
        );
        assert_eq!(
            front_matter_tags("---\ntitle: x\ntags:\n  - one\n  - two/three\n---\n"),
            ["one", "two/three"]
        );
        assert!(front_matter_tags("No front matter\ntags: x").is_empty());
        // Front matter is not scanned for inline tags.
        assert!(inline_tags("---\ncolor: #fff\n---\nBody #real")
            .iter()
            .all(|(t, _)| t == "real"));
    }

    #[test]
    fn the_index_counts_notes_once_and_rolls_nested_tags_up() {
        let notes = [
            "#Work #work/q1 #work",
            "#work/q2",
            "---\ntags: [reading]\n---\n#Work",
        ];
        let index = index(notes);
        let get = |t: &str| {
            index
                .iter()
                .find(|c| c.tag.eq_ignore_ascii_case(t))
                .unwrap()
                .clone()
        };
        assert_eq!(get("work").notes, [0, 1, 2]);
        assert_eq!(get("work/q1").notes, [0]);
        assert_eq!(get("work/q1").depth, 1);
        assert_eq!(get("reading").notes, [2]);
        assert_eq!(index.iter().position(|c| c.tag == "Work"), Some(1));
        assert_eq!(get("work").direct, [0, 2]);
        let order: Vec<_> = super::index(["#a-c #a/b #a"])
            .into_iter()
            .map(|t| t.tag)
            .collect();
        assert_eq!(order, ["a", "a/b", "a-c"]);
    }
}
