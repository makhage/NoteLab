//! Explicit link authoring, using the same path identity rules as the source graph.
use crate::{Error, Note, Result, Snapshot};
use pulldown_cmark::{Event, Parser, Tag};
use std::ops::Range;

/// Longest destination the graph indexes (`graph::build_connections`).
const MAX_DESTINATION_BYTES: usize = 4096;
const MAX_LABEL_CHARS: usize = 1024;
/// Longest note-part text a "choose this note" rewrite may type.
const MAX_TARGET_TEXT_CHARS: usize = 200;

/// A collapsed caret inside an unfinished `[[target#fragment|label` query, or
/// inside a closed `[[…]]` target. The part holding the caret is cut at the
/// caret; the other parts are complete, so a completion never silently
/// discards an existing fragment or label.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PendingLink {
    /// The complete `[[…` (or closed `[[…]]`) span a completion replaces.
    pub bytes: Range<usize>,
    /// The note part.
    pub query: String,
    /// Byte range of the complete note part.
    pub target: Range<usize>,
    /// Text after `#`, when present.
    pub fragment: Option<String>,
    /// Byte range of the complete fragment part (after `#`), when present.
    pub fragment_bytes: Option<Range<usize>>,
    /// Display text after `|`, when present.
    pub label: Option<String>,
}

/// A collapsed character cursor inside an unfinished, ordinary wiki-link query.
/// The renderer may propose a standard Markdown replacement for this exact range.
pub fn pending_link(text: &str, cursor: usize) -> Option<PendingLink> {
    let byte = text
        .char_indices()
        .nth(cursor)
        .map(|(i, _)| i)
        .or_else(|| (cursor == text.chars().count()).then_some(text.len()))?;
    let line_start = text[..byte].rfind('\n').map_or(0, |i| i + 1);
    let start = line_start + text[line_start..byte].rfind("[[")?;
    let typed = &text[start + 2..byte];
    if typed.len() > 1024
        || typed.chars().count() > 256
        || typed.contains(['[', ']', '\\', '\r'])
        || text[..start].ends_with('!')
        || text[..start]
            .chars()
            .rev()
            .take_while(|&c| c == '\\')
            .count()
            % 2
            == 1
    {
        return None;
    }
    // Inspect actual parser spans instead of guessing about backticks/fences.
    // CommonMark here also protects an existing Markdown label containing [[...]]:
    // enabling wiki parsing would let its inner wiki syntax hide the outer link.
    for (event, span) in Parser::new(text).into_offset_iter() {
        if span.start > start {
            break;
        }
        if span.contains(&start)
            && matches!(
                event,
                Event::Code(_)
                    | Event::Start(Tag::CodeBlock(_) | Tag::HtmlBlock | Tag::Image { .. })
                    | Event::Start(Tag::Link { .. })
            )
        {
            return None;
        }
    }
    let rest = text[byte..].split('\n').next().unwrap_or_default();
    // Editing a closed wiki target replaces its complete target, including
    // characters after the caret; its fragment and label stay in the query.
    let (body_end, end) = match rest.find("]]") {
        Some(close) => (byte + close, byte + close + 2),
        None => (byte, byte),
    };
    let body = &text[start + 2..body_end];
    if body.len() > 1024 || body.chars().count() > 256 || body.contains(['[', ']', '\\', '\r']) {
        return None;
    }
    let pipe = body.find('|');
    if pipe.is_some_and(|p| body[p + 1..].contains('|')) {
        return None;
    }
    let base = start + 2;
    let left = pipe.unwrap_or(body.len());
    let hash = body[..left].find('#');
    let target = base..base + hash.unwrap_or(left);
    let fragment_bytes = hash.map(|h| base + h + 1..base + left);
    let label_bytes = pipe.map(|p| base + p + 1..base + body.len());
    let part = |r: &Range<usize>| {
        if r.start <= byte && byte <= r.end {
            text[r.start..byte].to_owned()
        } else {
            text[r.clone()].to_owned()
        }
    };
    Some(PendingLink {
        bytes: start..end,
        query: part(&target),
        fragment: fragment_bytes.as_ref().map(part),
        label: label_bytes.as_ref().map(part),
        target,
        fragment_bytes,
    })
}

/// Mirrors `graph::normalized_join`.
pub(crate) fn join(base: &str, target: &str) -> Option<String> {
    if target.starts_with('/') || target.contains(['\\', '\0', ':']) {
        return None;
    }
    let mut parts: Vec<_> = base.split('/').filter(|p| !p.is_empty()).collect();
    for part in target.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            p if p.starts_with('.') => return None,
            p => parts.push(p),
        }
    }
    Some(parts.join("/"))
}

/// The notes a typed wiki target names from `source_id`, by the graph's own
/// rules (`graph::build_connections`): decode once; empty means the source
/// note; then the source-relative path, the notebook-root path and, without a
/// `/`, a title or file stem. Sorted by path. Fails for a target the graph
/// would index as invalid.
pub fn wiki_candidates<'a>(
    snapshot: &'a Snapshot,
    source_id: &str,
    target: &str,
) -> Result<Vec<&'a Note>> {
    link_candidates(snapshot, source_id, target, true)
}

/// Links slice: `wiki_candidates` for either link kind. A Markdown target
/// falls back to the notebook-root path and then to a file name (never a
/// title), as `graph::build_connections` resolves it.
pub fn link_candidates<'a>(
    snapshot: &'a Snapshot,
    source_id: &str,
    target: &str,
    wiki: bool,
) -> Result<Vec<&'a Note>> {
    let source = snapshot.note(source_id)?;
    // An encoded `#` would split differently once the graph decodes it.
    let decoded = crate::graph::decode_destination(target)
        .filter(|d| !d.contains('#'))
        .ok_or_else(|| Error::Invalid("This note name has invalid percent-encoding".into()))?;
    if decoded.is_empty() {
        return Ok(vec![source]);
    }
    let base = source.path.rsplit_once('/').map_or("", |(p, _)| p);
    let sibling = join(base, &decoded).ok_or_else(|| {
        Error::Invalid("This note path cannot be resolved from the current note".into())
    })?;
    let key = crate::graph::key;
    let by_path = |path: &str| -> Vec<&'a Note> {
        let k = key(path);
        snapshot
            .notes
            .iter()
            .filter(|n| key(&n.path) == k)
            .collect()
    };
    let mut found = by_path(&sibling);
    if found.is_empty() {
        if let Some(root) = join("", &decoded) {
            found = by_path(&root);
        }
        if found.is_empty() && !decoded.contains('/') {
            let k = key(&decoded);
            found = snapshot
                .notes
                .iter()
                .filter(|n| {
                    let stem = std::path::Path::new(&n.path)
                        .file_stem()
                        .and_then(|s| s.to_str())
                        .unwrap_or_default();
                    key(stem) == k || (wiki && key(&n.title) == k)
                })
                .collect();
        }
    }
    found.sort_by(|a, b| (&a.path, &a.id).cmp(&(&b.path, &b.id)));
    Ok(found)
}

/// The source-relative path to `target`, or an error when the existing graph
/// would resolve it ambiguously or differently.
fn relative_path(snapshot: &Snapshot, source: &Note, target: &Note) -> Result<String> {
    let key = crate::graph::key(&target.path);
    if snapshot
        .notes
        .iter()
        .filter(|n| crate::graph::key(&n.path) == key)
        .count()
        != 1
    {
        return Err(Error::Invalid("This file path collides with another note after case folding; choose a distinct filename before linking".into()));
    }
    relative_path_between(&source.path, &target.path)
}

pub(crate) fn relative_path_between(source: &str, target: &str) -> Result<String> {
    let mut from: Vec<_> = source.split('/').collect();
    from.pop();
    let to: Vec<_> = target.split('/').collect();
    let shared = from.iter().zip(&to).take_while(|(a, b)| a == b).count();
    let path = std::iter::repeat_n("..", from.len() - shared)
        .chain(to[shared..].iter().copied())
        .collect::<Vec<_>>()
        .join("/");
    if path.contains(['#', ':', '\\', '\0'])
        || path.starts_with('/')
        || path
            .split('/')
            .any(|part| part.is_empty() || (part.starts_with('.') && part != ".."))
    {
        return Err(Error::Invalid(
            "This relative file path cannot be represented by the current note-link rules".into(),
        ));
    }
    Ok(path)
}

/// Validate an explicit new path before creation without cloning/indexing a
/// hypothetical notebook. The actual receipt is linked again by its stable ID.
#[cfg(any(feature = "desktop", test))]
pub(crate) fn prospective_markdown_link(
    snapshot: &Snapshot,
    source_id: &str,
    target_path: &str,
    label: Option<&str>,
) -> Result<String> {
    crate::storage::validate_note_path(target_path)?;
    let source = snapshot.note(source_id)?;
    let key = crate::graph::key(target_path);
    if snapshot
        .notes
        .iter()
        .any(|n| crate::graph::key(&n.path) == key)
    {
        return Err(Error::Invalid(
            "That note path already exists or collides after case folding".into(),
        ));
    }
    let destination = encode(&relative_path_between(&source.path, target_path)?);
    if destination.len() > MAX_DESTINATION_BYTES {
        return Err(Error::Invalid(
            "The encoded note path is too long to link".into(),
        ));
    }
    let title = std::path::Path::new(target_path)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or_default();
    let label = label
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(title);
    if label.chars().count() > MAX_LABEL_CHARS {
        return Err(Error::Invalid("The link text is too long".into()));
    }
    Ok(format!("[{}]({destination})", escape_label(label)))
}

/// The wiki resolver's source-relative interpretation, decoded exactly once.
/// Existing or ambiguous targets, headings and unsupported names never create.
#[cfg(any(feature = "desktop", test))]
pub(crate) fn create_path_suggestion(
    snapshot: &Snapshot,
    source_id: &str,
    pending: &PendingLink,
) -> Option<String> {
    if pending.fragment.is_some()
        || pending.query.trim().is_empty()
        || !wiki_candidates(snapshot, source_id, pending.query.trim())
            .ok()?
            .is_empty()
    {
        return None;
    }
    let decoded = crate::graph::decode_destination(pending.query.trim())?;
    let decoded = decoded.trim();
    if decoded.chars().any(char::is_control)
        || decoded
            .rsplit('/')
            .next()
            .is_none_or(|p| p.is_empty() || p == "." || p == "..")
    {
        return None;
    }
    let source = snapshot.note(source_id).ok()?;
    let base = source.path.rsplit_once('/').map_or("", |(p, _)| p);
    let mut path = join(base, decoded)?;
    if !path.to_ascii_lowercase().ends_with(".md") {
        path.push_str(".md");
    }
    prospective_markdown_link(snapshot, source_id, &path, pending.label.as_deref()).ok()?;
    Some(path)
}

/// Percent-encode everything except ASCII alphanumerics and `-._~/`; the graph
/// decodes a destination exactly once.
pub(crate) fn encode(value: &str) -> String {
    let mut encoded = String::new();
    for byte in value.bytes() {
        if byte.is_ascii_alphanumeric() || b"-._~/".contains(&byte) {
            encoded.push(byte as char);
        } else {
            use std::fmt::Write;
            write!(&mut encoded, "%{byte:02X}").unwrap();
        }
    }
    encoded
}

/// Link text that cannot open new Markdown structure.
pub(crate) fn escape_label(text: &str) -> String {
    let mut label = String::new();
    for ch in text.chars() {
        if ch.is_ascii_punctuation() {
            label.push('\\');
        }
        label.push(if ch.is_control() { ' ' } else { ch });
    }
    label
}

/// What a completion links to: one exact note, optionally one of its headings
/// by its generated Markdown anchor, with optional unescaped display text.
#[derive(Clone, Copy, Debug)]
pub struct LinkSpec<'a> {
    pub target_id: &'a str,
    /// A reader heading anchor (`HeadingAnchor::anchor`), not yet encoded.
    pub anchor: Option<&'a str>,
    /// Display text; blank falls back to the target's title.
    pub label: Option<&'a str>,
}

/// Build a readable Markdown link to one exact note, or fail rather than create
/// a path that the existing graph would resolve ambiguously or differently.
pub fn markdown_link(snapshot: &Snapshot, source_id: &str, target_id: &str) -> Result<String> {
    markdown_link_to(
        snapshot,
        source_id,
        &LinkSpec {
            target_id,
            anchor: None,
            label: None,
        },
    )
}

/// `markdown_link` with an optional heading anchor and display text. A heading
/// in the source note itself links as `[label](#anchor)`, which the graph
/// resolves to the source.
pub fn markdown_link_to(snapshot: &Snapshot, source_id: &str, spec: &LinkSpec) -> Result<String> {
    let source = snapshot.note(source_id)?;
    let target = snapshot.note(spec.target_id)?;
    let mut destination = if spec.anchor.is_some() && source.id == target.id {
        String::new()
    } else {
        let encoded = encode(&relative_path(snapshot, source, target)?);
        if encoded.len() > MAX_DESTINATION_BYTES {
            return Err(Error::Invalid(
                "The encoded note path is too long to link".into(),
            ));
        }
        encoded
    };
    if let Some(anchor) = spec.anchor {
        if anchor.is_empty() {
            return Err(Error::Invalid("This heading has no link anchor".into()));
        }
        destination.push('#');
        destination.push_str(&encode(anchor));
        if destination.len() > MAX_DESTINATION_BYTES {
            return Err(Error::Invalid(
                "This heading link would be too long for the notebook graph to index".into(),
            ));
        }
    }
    let label = spec
        .label
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .unwrap_or(&target.title);
    if label.chars().count() > MAX_LABEL_CHARS {
        return Err(Error::Invalid("The link text is too long".into()));
    }
    Ok(format!("[{}]({destination})", escape_label(label)))
}

/// Typed note-part text that names exactly `target_id` from `source_id`, for
/// "choose this note, then a heading": empty for the source itself, otherwise
/// the source-relative path without `.md`, with `%` written as `%25` so the
/// graph's single decode restores it.
pub fn wiki_target_text(snapshot: &Snapshot, source_id: &str, target_id: &str) -> Result<String> {
    let source = snapshot.note(source_id)?;
    let target = snapshot.note(target_id)?;
    if source.id == target.id {
        return Ok(String::new());
    }
    let path = relative_path(snapshot, source, target)?;
    let stem = if path.len() >= 3 && path.as_bytes()[path.len() - 3..].eq_ignore_ascii_case(b".md")
    {
        &path[..path.len() - 3]
    } else {
        &path
    };
    let text = stem.replace('%', "%25");
    if text.contains(['[', ']', '|', '#', '\\', '\r', '\n'])
        || text.chars().count() > MAX_TARGET_TEXT_CHARS
    {
        return Err(Error::Invalid(
            "This note's path can't be typed as a link target here".into(),
        ));
    }
    match wiki_candidates(snapshot, source_id, &text)?.as_slice() {
        [only] if only.id == target.id => Ok(text),
        _ => Err(Error::Invalid(
            "This note can't be named uniquely from the current note".into(),
        )),
    }
}

/// Links slice: which of the graph's rules made a link reach `target`,
/// given that it does. The rules apply in order (the source itself, a path
/// from the source's folder, from the notebook folder, then a name), so the
/// first rule that names `target` is the one that matched. Constant time:
/// no scan of the notebook.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Resolved {
    /// An empty target: the source note itself.
    Source,
    /// A path from the source note's folder.
    Relative,
    /// A path from the notebook folder.
    Absolute,
    /// A file name (or, for a wikilink, a title).
    Name,
}
pub fn resolved_by(source_path: &str, decoded_target: &str, target_path: &str) -> Resolved {
    if decoded_target.is_empty() {
        return Resolved::Source;
    }
    let key = crate::graph::key;
    let base = source_path.rsplit_once('/').map_or("", |(p, _)| p);
    let wanted = key(target_path);
    if join(base, decoded_target).is_some_and(|p| key(&p) == wanted) {
        // From a note in the notebook folder both paths are the same text.
        return if base.is_empty() {
            Resolved::Absolute
        } else {
            Resolved::Relative
        };
    }
    if join("", decoded_target).is_some_and(|p| key(&p) == wanted) {
        return Resolved::Absolute;
    }
    Resolved::Name
}

#[cfg(test)]
#[path = "linking_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "link_create_path_tests.rs"]
mod create_tests;
