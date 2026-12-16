//! Unlinked mentions: other notes that name a note (its title or file name)
//! as a whole word in their prose, but do not link to it. Code, links and
//! front matter are not searched. A mention can be turned into a link that
//! is verified to resolve to exactly that note before it is offered.
use crate::graph::Snapshot;
use crate::linking::{wiki_candidates, wiki_target_text};
use pulldown_cmark::{Event, Options, Parser, Tag, TagEnd};
use std::ops::Range;

/// Names shorter than this are too common to be useful mentions.
const MIN_NAME_CHARS: usize = 3;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mention {
    pub source_id: String,
    /// Byte ranges of each mention in the source text.
    pub ranges: Vec<Range<usize>>,
    /// The line around the first mention.
    pub excerpt: String,
}

/// Lowercase each char when that keeps its UTF-8 length, so byte offsets in
/// the folded text are byte offsets in the original.
fn fold(s: &str) -> String {
    s.chars()
        .map(|c| {
            let mut lower = c.to_lowercase();
            match (lower.next(), lower.next()) {
                (Some(l), None) if l.len_utf8() == c.len_utf8() => l,
                _ => c,
            }
        })
        .collect()
}

/// Prose byte ranges: text outside code, links, images and front matter.
fn prose(text: &str) -> Vec<Range<usize>> {
    let body = crate::tags::front_matter(text).map_or(0, |(_, end)| end);
    let mut out = Vec::new();
    let (mut code, mut link) = (0usize, 0usize);
    for (event, span) in
        Parser::new_ext(&text[body..], Options::ENABLE_WIKILINKS).into_offset_iter()
    {
        match event {
            Event::Start(Tag::CodeBlock(_)) => code += 1,
            Event::End(TagEnd::CodeBlock) => code = code.saturating_sub(1),
            Event::Start(Tag::Link { .. } | Tag::Image { .. }) => link += 1,
            Event::End(TagEnd::Link | TagEnd::Image) => link = link.saturating_sub(1),
            Event::Text(_) if code == 0 && link == 0 => {
                out.push(span.start + body..span.end + body)
            }
            _ => {}
        }
    }
    out
}

/// Whole-word, case-insensitive occurrences of `name` in the prose of `text`.
pub fn mentions_in(text: &str, name: &str) -> Vec<Range<usize>> {
    let needle = fold(name.trim());
    if needle.chars().count() < MIN_NAME_CHARS {
        return Vec::new();
    }
    let word = |c: Option<char>| c.is_some_and(|c| c.is_alphanumeric() || c == '_');
    let mut out = Vec::new();
    for span in prose(text) {
        let chunk = &text[span.clone()];
        let hay = fold(chunk);
        for (at, m) in hay.match_indices(&needle) {
            let before = chunk[..at].chars().next_back();
            let after = chunk[at + m.len()..].chars().next();
            // Not part of a #tag or a path: the word's token must not start
            // with `#`, and `/` must not join it to another word.
            let token = chunk[..at].rfind(char::is_whitespace).map_or(0, |i| i + 1);
            let tagged = chunk[token..].starts_with('#');
            let joined = before == Some('/') || after == Some('/');
            if !word(before) && !word(after) && !tagged && !joined {
                out.push(span.start + at..span.start + at + m.len());
            }
        }
    }
    out
}

/// Notes that mention `note_id` without linking to it, at most `limit`.
pub fn unlinked_mentions(snapshot: &Snapshot, note_id: &str, limit: usize) -> Vec<Mention> {
    let Ok(note) = snapshot.note(note_id) else {
        return Vec::new();
    };
    let stem = std::path::Path::new(&note.path)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or_default();
    let mut names = vec![note.title.as_str()];
    if !stem.eq_ignore_ascii_case(&note.title) {
        names.push(stem);
    }
    let linked: std::collections::HashSet<&str> = snapshot
        .neighbors(note_id, true)
        .unwrap_or_default()
        .into_iter()
        .map(|c| c.source_id.as_str())
        .collect();
    let mut out = Vec::new();
    for source in &snapshot.notes {
        if source.id == note_id || linked.contains(source.id.as_str()) {
            continue;
        }
        let mut ranges: Vec<_> = names
            .iter()
            .flat_map(|name| mentions_in(&source.text, name))
            .collect();
        if ranges.is_empty() {
            continue;
        }
        ranges.sort_by_key(|r| r.start);
        ranges.dedup_by(|b, a| b.start < a.end);
        let first = ranges[0].start;
        let line_start = source.text[..first].rfind('\n').map_or(0, |i| i + 1);
        let line_end = source.text[first..]
            .find('\n')
            .map_or(source.text.len(), |i| first + i);
        out.push(Mention {
            source_id: source.id.clone(),
            ranges,
            excerpt: source.text[line_start..line_end]
                .trim()
                .chars()
                .take(240)
                .collect(),
        });
        if out.len() >= limit {
            break;
        }
    }
    out
}

/// `source`'s text with the mention at `range` turned into a wiki link to
/// `target`: `[[Name]]` when the words are the name, else `[[Name|words]]`.
/// The link is verified to resolve to `target` alone, or `None` is returned.
pub fn link_mention(
    snapshot: &Snapshot,
    source_id: &str,
    target_id: &str,
    range: Range<usize>,
) -> Option<String> {
    let source = snapshot.note(source_id).ok()?;
    let target = snapshot.note(target_id).ok()?;
    let words = source.text.get(range.clone())?;
    let unique = |name: &str| {
        wiki_candidates(snapshot, source_id, name)
            .ok()
            .is_some_and(|found| matches!(found.as_slice(), [only] if only.id == target.id))
    };
    let stem = std::path::Path::new(&target.path).file_stem()?.to_str()?;
    let name = [target.title.as_str(), stem]
        .into_iter()
        .find(|n| !n.contains(['[', ']', '|', '#']) && unique(n))
        .map(str::to_owned)
        .or_else(|| wiki_target_text(snapshot, source_id, target_id).ok())?;
    let link = if words == name {
        format!("[[{name}]]")
    } else {
        format!("[[{name}|{words}]]")
    };
    let mut text = source.text.to_string();
    text.replace_range(range.clone(), &link);
    // The new text must link to the target from exactly that place.
    let check = Snapshot::new(
        snapshot
            .notes
            .iter()
            .map(|n| {
                let body: crate::graph::Text = if n.id == source.id {
                    text.clone().into()
                } else {
                    n.text.clone()
                };
                crate::graph::Note::from_text(n.id.clone(), n.path.clone(), body)
            })
            .collect(),
    );
    let ok = check
        .neighbors(source_id, false)
        .ok()?
        .into_iter()
        .any(|c| c.target_id.as_deref() == Some(target_id) && c.byte_start == range.start);
    ok.then_some(text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::graph::Note;

    fn snapshot(notes: &[(&str, &str, &str)]) -> Snapshot {
        Snapshot::new(
            notes
                .iter()
                .map(|(id, path, text)| Note::new((*id).into(), (*path).into(), (*text).into()))
                .collect(),
        )
    }

    #[test]
    fn mentions_are_whole_words_in_prose_only() {
        let text = "Garden notes grow. garden NOTES too. Gardening notesy no.\n`garden notes` [garden notes](x.md) [[Garden notes]]\n```\ngarden notes\n```";
        let found = mentions_in(text, "Garden notes");
        assert_eq!(found.len(), 2, "{found:?}");
        for r in &found {
            assert!(text[r.clone()].eq_ignore_ascii_case("garden notes"));
        }
        assert!(
            mentions_in("an AI note", "AI").is_empty(),
            "short names are skipped"
        );
        assert_eq!(mentions_in("Café crème. café", "café").len(), 2);
        // Words inside tags and paths are not mentions.
        assert!(mentions_in("#research/methods and #methods", "methods").is_empty());
        assert!(mentions_in("see docs/methods/intro", "methods").is_empty());
        assert_eq!(mentions_in("(methods) and methods.", "methods").len(), 2);
    }

    #[test]
    fn unlinked_mentions_skip_linking_notes_and_the_note_itself() {
        let s = snapshot(&[
            ("t", "Garden.md", "# Idea garden\n\nThe Idea garden itself."),
            ("a", "A.md", "I keep an idea garden."),
            (
                "b",
                "B.md",
                "See [[Idea garden]]; the idea garden is linked.",
            ),
            ("c", "C.md", "Mentions the Garden file name."),
            ("d", "D.md", "Nothing here."),
        ]);
        let found = unlinked_mentions(&s, "t", 10);
        let ids: Vec<_> = found.iter().map(|m| m.source_id.as_str()).collect();
        assert_eq!(ids, ["a", "c"]);
        assert_eq!(found[0].excerpt, "I keep an idea garden.");
    }

    #[test]
    fn linking_a_mention_is_verified_and_keeps_the_words() {
        let s = snapshot(&[
            ("t", "Garden.md", "# Idea garden\n\nText."),
            ("a", "A.md", "I keep an idea garden."),
        ]);
        let m = &unlinked_mentions(&s, "t", 10)[0];
        let text = link_mention(&s, "a", "t", m.ranges[0].clone()).unwrap();
        assert_eq!(text, "I keep an [[Idea garden|idea garden]].");
        // A name that two notes share is not linked by name.
        let s = snapshot(&[
            ("t", "One/Same.md", "Plain."),
            ("u", "Two/Same.md", "Plain."),
            ("a", "A.md", "About Same things."),
        ]);
        let range = mentions_in(&s.note("a").unwrap().text, "Same")[0].clone();
        let text = link_mention(&s, "a", "t", range).unwrap();
        assert!(text.contains("[[One/Same|Same]]"), "{text}");
    }
}
