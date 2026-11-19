//! How new links are written (links slice): as `[[wikilinks]]` or Markdown
//! links, with the note named by its shortest unique name, by a path from
//! the linking note, or by a path from the notebook folder. Every form is
//! checked against the graph's own resolution rules before it is used, and
//! falls back to a longer form rather than write a link that would reach a
//! different note or several notes.
use crate::linking::{
    encode, escape_label, link_candidates, markdown_link_to, relative_path_between, LinkSpec,
};
use crate::{Error, Note, Result, Snapshot};

/// Longest destination the graph indexes (`graph::build_connections`).
const MAX_DESTINATION_BYTES: usize = 4096;
const MAX_LABEL_CHARS: usize = 1024;
/// Aliases kept per note, and their longest length.
pub const MAX_ALIASES: usize = 32;
const MAX_ALIAS_CHARS: usize = 200;

/// Which path a new link names its note by.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PathFormat {
    /// The file name alone when no other note shares it; else the path from
    /// the notebook folder.
    Shortest,
    /// The path from the linking note's folder (the format links always had).
    #[default]
    Relative,
    /// The path from the notebook folder.
    Absolute,
}
impl PathFormat {
    /// A settings word; anything unknown reads as the default.
    pub fn from_word(word: &str) -> Self {
        match word {
            "shortest" => Self::Shortest,
            "absolute" => Self::Absolute,
            _ => Self::Relative,
        }
    }
    pub fn word(self) -> &'static str {
        match self {
            Self::Shortest => "shortest",
            Self::Relative => "relative",
            Self::Absolute => "absolute",
        }
    }
}

/// The notebook's link settings.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LinkStyle {
    pub wiki: bool,
    pub format: PathFormat,
}

/// The part of a note a link points into.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fragment<'a> {
    None,
    /// A heading: its displayed text and its Markdown anchor.
    Heading {
        title: &'a str,
        anchor: &'a str,
    },
    /// A named block (without the `^`).
    Block(&'a str),
}

#[derive(Clone, Copy, Debug)]
pub struct LinkRequest<'a> {
    pub target_id: &'a str,
    pub fragment: Fragment<'a>,
    /// Display text; blank means none (Markdown links then show the title).
    pub label: Option<&'a str>,
    /// `![[…]]`: always written as a wikilink embed.
    pub embed: bool,
}

fn stem(path: &str) -> &str {
    if path.len() >= 3 && path.as_bytes()[path.len() - 3..].eq_ignore_ascii_case(b".md") {
        &path[..path.len() - 3]
    } else {
        path
    }
}
fn file_name(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}
fn only(found: &[&Note], target: &Note) -> bool {
    matches!(found, [n] if n.id == target.id)
}
/// Text a wikilink target may hold, with `%` kept through the graph's single decode.
fn wiki_text(text: &str) -> Option<String> {
    (!text.is_empty()
        && !text.contains(['[', ']', '|', '#', '^', '\\', '\r', '\n'])
        && text.len() <= MAX_DESTINATION_BYTES)
        .then(|| text.replace('%', "%25"))
}

/// The note part of a wikilink naming `target_id` from `source_id`, in
/// `format` when that names it uniquely, else the next longer form.
pub fn wiki_name(
    snapshot: &Snapshot,
    source_id: &str,
    target_id: &str,
    format: PathFormat,
) -> Result<String> {
    let source = snapshot.note(source_id)?;
    let target = snapshot.note(target_id)?;
    let short = || wiki_text(stem(file_name(&target.path)));
    let absolute = || wiki_text(stem(&target.path));
    let relative = || {
        relative_path_between(&source.path, &target.path)
            .ok()
            .and_then(|p| wiki_text(stem(&p)))
    };
    let tries: Vec<Option<String>> = match format {
        PathFormat::Shortest => vec![short(), absolute(), relative()],
        PathFormat::Absolute => vec![absolute(), relative()],
        PathFormat::Relative => vec![relative(), absolute()],
    };
    for text in tries.into_iter().flatten() {
        if link_candidates(snapshot, source_id, &text, true).is_ok_and(|f| only(&f, target)) {
            return Ok(text);
        }
    }
    Err(Error::Invalid(
        "This note can't be named uniquely from the current note".into(),
    ))
}

/// The encoded destination path of a Markdown link to `target_id`.
pub fn markdown_path(
    snapshot: &Snapshot,
    source_id: &str,
    target_id: &str,
    format: PathFormat,
) -> Result<String> {
    let source = snapshot.note(source_id)?;
    let target = snapshot.note(target_id)?;
    let short = || Some(encode(file_name(&target.path)));
    let absolute = || Some(encode(&target.path));
    let relative = || {
        relative_path_between(&source.path, &target.path)
            .ok()
            .map(|p| encode(&p))
    };
    let tries: Vec<Option<String>> = match format {
        PathFormat::Shortest => vec![short(), absolute(), relative()],
        PathFormat::Absolute => vec![absolute(), relative()],
        PathFormat::Relative => vec![relative()],
    };
    for path in tries.into_iter().flatten() {
        if path.len() <= MAX_DESTINATION_BYTES
            && link_candidates(snapshot, source_id, &path, false).is_ok_and(|f| only(&f, target))
        {
            return Ok(path);
        }
    }
    Err(Error::Invalid("This file path collides with another note after case folding; choose a distinct filename before linking".into()))
}

fn label_of(label: Option<&str>) -> Option<&str> {
    label.map(str::trim).filter(|l| !l.is_empty())
}

/// A link to a note (or one of its headings or blocks) in `style`.
pub fn note_link(
    snapshot: &Snapshot,
    source_id: &str,
    style: LinkStyle,
    request: &LinkRequest,
) -> Result<String> {
    let source = snapshot.note(source_id)?;
    let target = snapshot.note(request.target_id)?;
    let same = source.id == target.id && request.fragment != Fragment::None;
    if !style.wiki && !request.embed {
        if style.format == PathFormat::Relative {
            if let Fragment::None | Fragment::Heading { .. } = request.fragment {
                // Exactly the links the app always wrote.
                return markdown_link_to(
                    snapshot,
                    source_id,
                    &LinkSpec {
                        target_id: request.target_id,
                        anchor: match request.fragment {
                            Fragment::Heading { anchor, .. } => Some(anchor),
                            _ => None,
                        },
                        label: request.label,
                    },
                );
            }
        }
        let mut destination = if same {
            String::new()
        } else {
            markdown_path(snapshot, source_id, request.target_id, style.format)?
        };
        match request.fragment {
            Fragment::None => {}
            Fragment::Heading { anchor, .. } => {
                if anchor.is_empty() {
                    return Err(Error::Invalid("This heading has no link anchor".into()));
                }
                destination.push('#');
                destination.push_str(&encode(anchor));
            }
            Fragment::Block(id) => {
                if !crate::block_refs::is_block_id(id) {
                    return Err(Error::Invalid("This block has no usable name".into()));
                }
                destination.push_str("#^");
                destination.push_str(id);
            }
        }
        if destination.len() > MAX_DESTINATION_BYTES {
            return Err(Error::Invalid(
                "This link would be too long for the notebook graph to index".into(),
            ));
        }
        let label = label_of(request.label).unwrap_or(&target.title);
        if label.chars().count() > MAX_LABEL_CHARS {
            return Err(Error::Invalid("The link text is too long".into()));
        }
        return Ok(format!("[{}]({destination})", escape_label(label)));
    }
    let name = if same {
        String::new()
    } else {
        wiki_name(snapshot, source_id, request.target_id, style.format)?
    };
    let fragment = match request.fragment {
        Fragment::None => String::new(),
        Fragment::Heading { title, anchor } => {
            // The heading's own words, as written; its anchor when the words
            // hold characters a wikilink cannot carry.
            let words = title.split_whitespace().collect::<Vec<_>>().join(" ");
            match wiki_text(&words) {
                Some(words) => format!("#{words}"),
                None if !anchor.is_empty() => format!("#{}", anchor.replace('%', "%25")),
                None => return Err(Error::Invalid("This heading has no link anchor".into())),
            }
        }
        Fragment::Block(id) => {
            if !crate::block_refs::is_block_id(id) {
                return Err(Error::Invalid("This block has no usable name".into()));
            }
            format!("#^{id}")
        }
    };
    let label = match label_of(request.label) {
        Some(l) if l.contains(['[', ']', '|', '\r', '\n']) => {
            return Err(Error::Invalid(
                "Display text in a wikilink can't hold [, ] or |".into(),
            ))
        }
        Some(l) if l.chars().count() > MAX_LABEL_CHARS => {
            return Err(Error::Invalid("The link text is too long".into()))
        }
        Some(l) => format!("|{l}"),
        None => String::new(),
    };
    if name.len() + fragment.len() > MAX_DESTINATION_BYTES {
        return Err(Error::Invalid(
            "This link would be too long for the notebook graph to index".into(),
        ));
    }
    let bang = if request.embed { "!" } else { "" };
    Ok(format!("{bang}[[{name}{fragment}{label}]]"))
}

/// A link to a file that is not a note (a picture, a PDF), from the note at
/// `source_path`. `same_name` counts the notebook's files with this file's
/// name. Wikilinks and embeds name the file from the notebook folder (or by
/// name alone), as attachments are found.
pub fn file_link(
    source_path: &str,
    file_path: &str,
    same_name: usize,
    style: LinkStyle,
    label: Option<&str>,
    embed: bool,
) -> Result<String> {
    let name = file_name(file_path);
    let unique = same_name <= 1;
    if style.wiki || embed {
        let text = if style.format == PathFormat::Shortest && unique {
            name
        } else {
            file_path
        };
        let text = wiki_text(text).ok_or_else(|| {
            Error::Invalid("This file's name can't be written in a wikilink".into())
        })?;
        let label = match label_of(label) {
            Some(l) if l.contains(['[', ']', '|']) => {
                return Err(Error::Invalid(
                    "Display text in a wikilink can't hold [, ] or |".into(),
                ))
            }
            Some(l) => format!("|{l}"),
            None => String::new(),
        };
        let bang = if embed { "!" } else { "" };
        return Ok(format!("{bang}[[{text}{label}]]"));
    }
    let path = match style.format {
        PathFormat::Relative => relative_path_between(source_path, file_path)?,
        PathFormat::Shortest if unique => name.to_owned(),
        _ => file_path.to_owned(),
    };
    let destination = encode(&path);
    if destination.len() > MAX_DESTINATION_BYTES {
        return Err(Error::Invalid(
            "The encoded file path is too long to link".into(),
        ));
    }
    let label = label_of(label).unwrap_or(name);
    Ok(format!("[{}]({destination})", escape_label(label)))
}

/// A note's aliases: the front matter's `aliases` (or `alias`) field, as a
/// single value, an inline `[a, b]` list or a block list.
pub fn aliases(text: &str) -> Vec<String> {
    let Some((yaml, _)) = crate::tags::front_matter(text) else {
        return Vec::new();
    };
    fn unquote(s: &str) -> &str {
        let s = s.trim();
        for q in ['"', '\''] {
            if let Some(inner) = s.strip_prefix(q).and_then(|r| r.strip_suffix(q)) {
                return inner.trim();
            }
        }
        s
    }
    let mut out: Vec<String> = Vec::new();
    let mut push = |value: &str| {
        let value = unquote(value);
        if !value.is_empty()
            && value.chars().count() <= MAX_ALIAS_CHARS
            && !value.contains(['\r', '\n'])
            && out.len() < MAX_ALIASES
            && !out.iter().any(|a| a.eq_ignore_ascii_case(value))
        {
            out.push(value.to_owned());
        }
    };
    let mut lines = yaml.lines().peekable();
    while let Some(line) = lines.next() {
        let Some(value) = line
            .strip_prefix("aliases:")
            .or_else(|| line.strip_prefix("alias:"))
        else {
            continue;
        };
        let value = value.trim();
        if value.is_empty() {
            while let Some(item) = lines
                .peek()
                .and_then(|l| l.trim_start().strip_prefix('-'))
                .map(str::to_owned)
            {
                push(&item);
                lines.next();
            }
        } else if let Some(list) = value.strip_prefix('[').and_then(|v| v.strip_suffix(']')) {
            list.split(',').for_each(&mut push);
        } else {
            push(value);
        }
    }
    out
}

#[cfg(test)]
#[path = "link_format_tests.rs"]
mod tests;
