//! Links slice: text changes behind "Rename heading" and "Add alias".
use super::super::reader;
use crate::link_rewrite::{fragment_range, LinkEdit};
use crate::Snapshot;
use std::ops::Range;

const MAX_HEADING_CHARS: usize = 200;
const MAX_ALIAS_CHARS: usize = 200;

fn title_key(title: &str) -> String {
    title
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

/// The byte range of the words of the ATX heading (`## Words`) on the line
/// holding byte `at`, outside front matter and fenced code.
pub(in crate::desktop) fn heading_at(text: &str, at: usize) -> Option<Range<usize>> {
    let at = at.min(text.len());
    let start = text[..at].rfind('\n').map_or(0, |i| i + 1);
    let end = text[at..].find('\n').map_or(text.len(), |i| at + i);
    if start < crate::graph::body_start(text) {
        return None;
    }
    let fences = text[..start]
        .lines()
        .filter(|l| {
            let t = l.trim_start();
            t.starts_with("```") || t.starts_with("~~~")
        })
        .count();
    if fences % 2 == 1 {
        return None;
    }
    let line = text[start..end].trim_end_matches('\r');
    let indent = line.len() - line.trim_start().len();
    if indent > 3 {
        return None;
    }
    let after_indent = &line[indent..];
    let hashes = after_indent.bytes().take_while(|b| *b == b'#').count();
    if !(1..=6).contains(&hashes) || !after_indent[hashes..].starts_with([' ', '\t']) {
        return None;
    }
    let words_start = start + indent + hashes;
    let mut words = &text[words_start..start + line.len()];
    let lead = words.len() - words.trim_start().len();
    words = words.trim();
    // A closing run of `#` after a space is not part of the heading.
    let closing = words.trim_end_matches('#');
    if closing.len() < words.len() && (closing.is_empty() || closing.ends_with([' ', '\t'])) {
        words = closing.trim_end();
    }
    if words.is_empty() {
        return None;
    }
    let from = words_start + lead;
    Some(from..from + words.len())
}

/// The edits that rename the heading at `title` (a byte range of its words)
/// to `new_title`: the heading itself, and the fragment of every link that
/// reached a heading whose anchor or name changes, in this note or any
/// other. Links are matched by the reader's own anchor rules.
pub(in crate::desktop) fn heading_edits(
    snapshot: &Snapshot,
    note_id: &str,
    title: Range<usize>,
    new_title: &str,
) -> Result<Vec<LinkEdit>, String> {
    let note = snapshot.note(note_id).map_err(|e| e.to_string())?;
    let text = &note.text;
    if new_title.is_empty()
        || new_title.contains(['\n', '\r'])
        || new_title.chars().count() > MAX_HEADING_CHARS
    {
        return Err("Use a heading of one line, at most 200 characters".into());
    }
    if text.get(title.clone()).is_none() {
        return Err("The heading moved; close this and try again".into());
    }
    let mut renamed = text.to_string();
    renamed.replace_range(title.clone(), new_title);
    let old_blocks = reader::read_blocks(text);
    let new_blocks = reader::read_blocks(&renamed);
    let unavailable = |_| "Heading links are unavailable for this note's structure".to_owned();
    let old = reader::heading_anchors(&old_blocks).map_err(unavailable)?;
    let new = reader::heading_anchors(&new_blocks).map_err(unavailable)?;
    if old.len() != new.len() {
        return Err("That name would change the note's headings; use plain words".into());
    }
    let changed: Vec<usize> = (0..old.len())
        .filter(|&i| old[i].anchor != new[i].anchor || old[i].title != new[i].title)
        .collect();
    let renamed_at: Vec<usize> = changed
        .iter()
        .copied()
        .filter(|&i| title_key(&old[i].title) != title_key(&new[i].title))
        .collect();
    let [at] = renamed_at.as_slice() else {
        return Err("That name would change the note's headings; use plain words".into());
    };
    let key = title_key(&new[*at].title);
    if new
        .iter()
        .enumerate()
        .any(|(i, h)| i != *at && title_key(&h.title) == key)
    {
        return Err("Another heading in this note already has that name".into());
    }
    let mut edits = vec![LinkEdit {
        note_id: note_id.to_owned(),
        range: title,
        text: new_title.to_owned(),
        link: false,
    }];
    for c in snapshot
        .neighbors(note_id, true)
        .map_err(|e| e.to_string())?
    {
        let Some(fragment) = c
            .fragment
            .as_deref()
            .filter(|f| !f.is_empty() && !f.starts_with('^'))
        else {
            continue;
        };
        let wiki = c.provenance == "explicit_wikilink";
        let Ok(reader::ScrollTarget::Heading(i)) =
            reader::resolve_anchor(&old_blocks, fragment, wiki)
        else {
            continue;
        };
        if !changed.contains(&i) {
            continue;
        }
        let by_name = wiki && title_key(fragment) == title_key(&old[i].title);
        let words = new[i]
            .title
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        let written =
            if by_name && !words.is_empty() && !words.contains(['[', ']', '|', '#', '^', '\\']) {
                words.replace('%', "%25")
            } else if wiki {
                new[i].anchor.replace('%', "%25")
            } else {
                crate::linking::encode(&new[i].anchor)
            };
        let Ok(source) = snapshot.note(&c.source_id) else {
            continue;
        };
        let Some(range) = fragment_range(&source.text, c.byte_start..c.byte_end, wiki) else {
            continue;
        };
        edits.push(LinkEdit {
            note_id: c.source_id.clone(),
            range,
            text: written,
            link: true,
        });
    }
    Ok(edits)
}

/// A YAML scalar for `value`: as written when it is plainly safe, else in
/// double quotes.
fn scalar(value: &str) -> String {
    let plain = value.chars().next().is_some_and(char::is_alphanumeric)
        && value
            .chars()
            .all(|c| c.is_alphanumeric() || " -_.()'/".contains(c));
    if plain {
        value.to_owned()
    } else {
        format!("\"{}\"", value.replace('\\', "\\\\").replace('"', "\\\""))
    }
}

/// `text` with `alias` added to its front matter's `aliases` (made when
/// missing), keeping the list form the note already uses.
pub(in crate::desktop) fn add_alias(text: &str, alias: &str) -> Result<String, String> {
    let alias = alias.trim();
    if alias.is_empty() || alias.contains(['\n', '\r']) || alias.chars().count() > MAX_ALIAS_CHARS {
        return Err("Use an alias of one line, at most 200 characters".into());
    }
    if crate::link_format::aliases(text)
        .iter()
        .any(|a| a.eq_ignore_ascii_case(alias))
    {
        return Err("This note already has that alias".into());
    }
    if crate::link_format::aliases(text).len() >= crate::link_format::MAX_ALIASES {
        return Err("This note has as many aliases as Note Lab keeps".into());
    }
    let item = scalar(alias);
    let out = match crate::tags::front_matter(text) {
        None => format!("---\naliases:\n  - {item}\n---\n{text}"),
        Some((yaml, _)) => {
            let base = yaml.as_ptr() as usize - text.as_ptr() as usize;
            let mut lines = Vec::new();
            let mut at = base;
            for line in yaml.split_inclusive('\n') {
                lines.push((at, line));
                at += line.len();
            }
            let field = lines
                .iter()
                .position(|(_, l)| l.starts_with("aliases:") || l.starts_with("alias:"));
            let mut out = text.to_owned();
            match field {
                None => out.insert_str(base + yaml.len(), &format!("aliases:\n  - {item}\n")),
                Some(i) => {
                    let (start, line) = lines[i];
                    let colon = line.find(':').unwrap_or(0) + 1;
                    let value = line[colon..].trim();
                    let line_end = start + line.trim_end_matches(['\n', '\r']).len();
                    if let Some(inner) = value.strip_prefix('[').and_then(|v| v.strip_suffix(']')) {
                        let list = if inner.trim().is_empty() {
                            format!("[{item}]")
                        } else {
                            format!("[{}, {item}]", inner.trim_end())
                        };
                        out.replace_range(start..line_end, &format!("aliases: {list}"));
                    } else if value.is_empty() {
                        let mut last = (line_end, "  ".to_owned());
                        for (s, l) in &lines[i + 1..] {
                            let t = l.trim_start();
                            if !t.starts_with('-') || l.len() == t.len() && !l.starts_with('-') {
                                break;
                            }
                            let indent = l[..l.len() - t.len()].to_owned();
                            last = (s + l.trim_end_matches(['\n', '\r']).len(), indent);
                        }
                        out.insert_str(last.0, &format!("\n{}- {item}", last.1));
                    } else {
                        out.replace_range(
                            start..line_end,
                            &format!("aliases:\n  - {value}\n  - {item}"),
                        );
                    }
                }
            }
            out
        }
    };
    if crate::link_format::aliases(&out)
        .iter()
        .any(|a| a.eq_ignore_ascii_case(alias))
    {
        Ok(out)
    } else {
        Err("Could not add the alias to this note's properties".into())
    }
}
