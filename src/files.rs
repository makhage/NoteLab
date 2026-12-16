//! Files slice: the pure rules behind the file explorer and file management.
//!
//! - **Sort orders** for the tree: by name either way, by modified time or by
//!   created time, newest or oldest first. Folders always come first.
//! - **Excluded files**: path patterns hidden from the tree, search, the graph
//!   and link suggestions. A pattern is a folder or file path (`Archive`,
//!   `Archive/`), or a glob with `*` and `?`: without a `/` it matches any
//!   file or folder name (`*.pdf`, `_drafts*`), with one it matches the
//!   whole path (`Projects/*/old*`). Matching ignores case and is bounded.
//! - **Attachment location**: one fixed folder, the note's own folder, or a
//!   subfolder beside the note.
//! - **Links to files that move**: `![[…]]`, `[[…]]`, `![](…)` and `[](…)`
//!   references to attachments are found the way the app resolves them and
//!   rewritten to reach the file at its new path, each new form verified.
use crate::graph::{decode_destination, link_destination, Snapshot};
use crate::link_rewrite::{RewritePlan, SourceRewrite};
use pulldown_cmark::{Event, LinkType, Options, Parser, Tag};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::ops::Range;

/// Excluded-file patterns kept, at most.
pub const MAX_EXCLUDED: usize = 64;
/// Longest kept pattern, in characters.
pub const MAX_PATTERN_CHARS: usize = 240;
/// Above this many moved files, every note is parsed instead of prefiltered.
const PREFILTER_NAMES: usize = 64;

// ---------------------------------------------------------------- sorting

/// How the tree orders the items inside each folder.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum SortOrder {
    #[default]
    NameAsc,
    NameDesc,
    ModifiedNew,
    ModifiedOld,
    CreatedNew,
    CreatedOld,
}

impl SortOrder {
    pub const ALL: [SortOrder; 6] = [
        SortOrder::NameAsc,
        SortOrder::NameDesc,
        SortOrder::ModifiedNew,
        SortOrder::ModifiedOld,
        SortOrder::CreatedNew,
        SortOrder::CreatedOld,
    ];
    /// The word kept in settings.
    pub fn word(self) -> &'static str {
        match self {
            SortOrder::NameAsc => "name",
            SortOrder::NameDesc => "name-desc",
            SortOrder::ModifiedNew => "modified-new",
            SortOrder::ModifiedOld => "modified-old",
            SortOrder::CreatedNew => "created-new",
            SortOrder::CreatedOld => "created-old",
        }
    }
    /// The order a settings word names; anything unknown sorts by name.
    pub fn from_word(word: &str) -> Self {
        Self::ALL
            .into_iter()
            .find(|o| o.word() == word.trim())
            .unwrap_or_default()
    }
    pub fn label(self) -> &'static str {
        match self {
            SortOrder::NameAsc => "Name, A to Z",
            SortOrder::NameDesc => "Name, Z to A",
            SortOrder::ModifiedNew => "Modified, newest first",
            SortOrder::ModifiedOld => "Modified, oldest first",
            SortOrder::CreatedNew => "Created, newest first",
            SortOrder::CreatedOld => "Created, oldest first",
        }
    }
}

/// One item to order: its name and its modified and created times (any
/// consistent unit; 0 when unknown).
#[derive(Clone, Copy, Debug)]
pub struct SortKey<'a> {
    pub name: &'a str,
    pub folder: bool,
    pub modified: i64,
    pub created: i64,
}

/// Names compared without case, then exactly, so the order is total.
fn by_name(a: &str, b: &str) -> std::cmp::Ordering {
    a.to_lowercase()
        .cmp(&b.to_lowercase())
        .then_with(|| a.cmp(b))
}

/// Folders first (by name; Z to A only for that order), then files in
/// `order`, ties broken by name.
pub fn compare(order: SortOrder, a: &SortKey, b: &SortKey) -> std::cmp::Ordering {
    use std::cmp::Ordering;
    match (a.folder, b.folder) {
        (true, false) => return Ordering::Less,
        (false, true) => return Ordering::Greater,
        (true, true) => {
            return if order == SortOrder::NameDesc {
                by_name(b.name, a.name)
            } else {
                by_name(a.name, b.name)
            }
        }
        _ => {}
    }
    let name = || by_name(a.name, b.name);
    match order {
        SortOrder::NameAsc => name(),
        SortOrder::NameDesc => by_name(b.name, a.name),
        SortOrder::ModifiedNew => b.modified.cmp(&a.modified).then_with(name),
        SortOrder::ModifiedOld => a.modified.cmp(&b.modified).then_with(name),
        SortOrder::CreatedNew => b.created.cmp(&a.created).then_with(name),
        SortOrder::CreatedOld => a.created.cmp(&b.created).then_with(name),
    }
}

// ---------------------------------------------------------------- exclusions

#[derive(Clone, Debug, PartialEq, Eq)]
enum Pattern {
    /// A path and everything inside it (lowercase, no slashes at the ends).
    Path(String),
    /// A glob matched against every file and folder name.
    Name(Vec<char>),
    /// A glob matched against the whole path.
    Whole(Vec<char>),
}

/// Path patterns whose matches are hidden (see the module comment).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Exclusions {
    patterns: Vec<Pattern>,
}

/// Patterns as kept in settings: trimmed, without blanks or repeats, at most
/// `MAX_EXCLUDED` of at most `MAX_PATTERN_CHARS` characters each.
pub fn clean_patterns<'a>(lines: impl IntoIterator<Item = &'a str>) -> Vec<String> {
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    for line in lines {
        let line = line.trim();
        if line.is_empty()
            || line.chars().count() > MAX_PATTERN_CHARS
            || line.contains(['\0', '\\'])
            || !seen.insert(line.to_lowercase())
        {
            continue;
        }
        out.push(line.to_owned());
        if out.len() == MAX_EXCLUDED {
            break;
        }
    }
    out
}

impl Exclusions {
    pub fn new(patterns: &[String]) -> Self {
        let patterns = clean_patterns(patterns.iter().map(String::as_str))
            .into_iter()
            .filter_map(|p| {
                let p = p.trim().trim_matches('/').to_lowercase();
                if p.is_empty() {
                    None
                } else if p.contains(['*', '?']) {
                    let chars: Vec<char> = p.chars().collect();
                    Some(if p.contains('/') {
                        Pattern::Whole(chars)
                    } else {
                        Pattern::Name(chars)
                    })
                } else {
                    Some(Pattern::Path(p))
                }
            })
            .collect();
        Self { patterns }
    }
    pub fn is_empty(&self) -> bool {
        self.patterns.is_empty()
    }
    /// Whether this notebook path (a note, file or folder) is hidden.
    pub fn excludes(&self, path: &str) -> bool {
        if self.patterns.is_empty() {
            return false;
        }
        let lower = path.trim_matches('/').to_lowercase();
        let chars: Vec<char> = lower.chars().collect();
        self.patterns.iter().any(|p| match p {
            Pattern::Path(prefix) => {
                lower == *prefix
                    || (lower.starts_with(prefix.as_str())
                        && lower[prefix.len()..].starts_with('/'))
            }
            Pattern::Name(glob) => lower.split('/').any(|name| {
                let name: Vec<char> = name.chars().collect();
                glob_match(glob, &name)
            }),
            Pattern::Whole(glob) => {
                // The path itself, or a folder it is inside.
                glob_match(glob, &chars)
                    || chars
                        .iter()
                        .enumerate()
                        .filter(|(_, c)| **c == '/')
                        .any(|(i, _)| glob_match(glob, &chars[..i]))
            }
        })
    }
}

/// `*` matches any run of characters (slashes too), `?` any one. Linear in
/// practice: one backtrack point, as in a classic wildcard matcher.
fn glob_match(pattern: &[char], text: &[char]) -> bool {
    let (mut p, mut t) = (0, 0);
    let mut star: Option<(usize, usize)> = None;
    while t < text.len() {
        if p < pattern.len() && (pattern[p] == '?' || pattern[p] == text[t]) {
            p += 1;
            t += 1;
        } else if p < pattern.len() && pattern[p] == '*' {
            star = Some((p, t));
            p += 1;
        } else if let Some((sp, st)) = star {
            p = sp + 1;
            t = st + 1;
            star = Some((sp, st + 1));
        } else {
            return false;
        }
    }
    while p < pattern.len() && pattern[p] == '*' {
        p += 1;
    }
    p == pattern.len()
}

/// The ids of the notes these patterns hide (computed once per revision by
/// the caller).
pub fn excluded_ids(snapshot: &Snapshot, exclusions: &Exclusions) -> HashSet<String> {
    if exclusions.is_empty() {
        return HashSet::new();
    }
    snapshot
        .notes
        .iter()
        .filter(|n| exclusions.excludes(&n.path))
        .map(|n| n.id.clone())
        .collect()
}

// ---------------------------------------------------------------- attachments

/// Where dropped, pasted and picked files are copied.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AttachmentPlace {
    /// The one attachments folder.
    #[default]
    Folder,
    /// The note's own folder.
    SameFolder,
    /// A subfolder (named in settings) of the note's folder.
    Subfolder,
}

impl AttachmentPlace {
    pub fn word(self) -> &'static str {
        match self {
            AttachmentPlace::Folder => "folder",
            AttachmentPlace::SameFolder => "same",
            AttachmentPlace::Subfolder => "subfolder",
        }
    }
    pub fn from_word(word: &str) -> Self {
        match word.trim() {
            "same" => AttachmentPlace::SameFolder,
            "subfolder" => AttachmentPlace::Subfolder,
            _ => AttachmentPlace::Folder,
        }
    }
}

/// The folder a file attached to `note` goes in ("" is the notebook folder).
/// `fixed` and `subfolder` are already-cleaned settings; an empty subfolder
/// name means `attachments`.
pub fn attachment_folder(
    place: AttachmentPlace,
    fixed: &str,
    subfolder: &str,
    note: Option<&str>,
) -> String {
    let here = note.map(folder_of);
    match (place, here) {
        (AttachmentPlace::SameFolder, Some(here)) => here.to_owned(),
        (AttachmentPlace::Subfolder, Some(here)) => {
            let sub = if subfolder.trim().is_empty() {
                crate::storage::ATTACHMENT_FOLDER
            } else {
                subfolder
            };
            if here.is_empty() {
                sub.to_owned()
            } else {
                format!("{here}/{sub}")
            }
        }
        _ => fixed.to_owned(),
    }
}

/// The folder part of a notebook path ("" at the top).
pub fn folder_of(path: &str) -> &str {
    path.rfind('/').map_or("", |i| &path[..i])
}

fn name_of(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

// ---------------------------------------------------------------- file references

/// The notebook's files that are not notes, found the way links find them:
/// by path (ignoring case), by the end of a path, or by name anywhere, where
/// the shortest path wins.
#[derive(Clone, Debug, Default)]
pub struct FileSet {
    by_path: HashMap<String, String>,
    by_name: HashMap<String, Vec<String>>,
}

/// Shortest path first: fewest folders, then fewest characters, then by name.
fn shortest(a: &str, b: &str) -> std::cmp::Ordering {
    let depth = |p: &str| p.matches('/').count();
    (depth(a), a.len(), a.to_lowercase()).cmp(&(depth(b), b.len(), b.to_lowercase()))
}

/// Join a folder and a relative target lexically; `None` above the top.
fn normalize(base: &str, target: &str) -> Option<String> {
    let mut parts: Vec<&str> = Vec::new();
    let (base, target) = match target.strip_prefix('/') {
        Some(rest) => ("", rest),
        None => (base, target),
    };
    for part in base.split('/').chain(target.split('/')) {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            part => parts.push(part),
        }
    }
    (!parts.is_empty()).then(|| parts.join("/"))
}

/// A URL scheme (`https:`, `data:`): such targets are never notebook files.
fn has_scheme(target: &str) -> bool {
    let Some((scheme, _)) = target.split_once(':') else {
        return false;
    };
    scheme.len() >= 2
        && scheme.starts_with(|c: char| c.is_ascii_alphabetic())
        && scheme
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
}

impl FileSet {
    pub fn new<S: AsRef<str>>(paths: impl IntoIterator<Item = S>) -> Self {
        let mut set = Self::default();
        for p in paths {
            set.insert(p.as_ref());
        }
        set
    }
    fn insert(&mut self, path: &str) {
        if self
            .by_path
            .insert(path.to_lowercase(), path.to_owned())
            .is_none()
        {
            self.by_name
                .entry(name_of(path).to_lowercase())
                .or_default()
                .push(path.to_owned());
        }
    }
    fn remove(&mut self, path: &str) {
        if let Some(actual) = self.by_path.remove(&path.to_lowercase()) {
            let key = name_of(&actual).to_lowercase();
            if let Some(list) = self.by_name.get_mut(&key) {
                list.retain(|p| *p != actual);
                if list.is_empty() {
                    self.by_name.remove(&key);
                }
            }
        }
    }
    pub fn len(&self) -> usize {
        self.by_path.len()
    }
    pub fn is_empty(&self) -> bool {
        self.by_path.is_empty()
    }
    pub fn contains(&self, path: &str) -> bool {
        self.by_path.contains_key(&path.to_lowercase())
    }
    fn exact(&self, path: &str) -> Option<&str> {
        self.by_path.get(&path.to_lowercase()).map(String::as_str)
    }
    fn named(&self, name: &str) -> Option<&str> {
        self.by_name
            .get(&name.to_lowercase())?
            .iter()
            .map(String::as_str)
            .min_by(|a, b| shortest(a, b))
    }
    /// How many files share this name.
    pub fn same_name(&self, name: &str) -> usize {
        self.by_name.get(&name.to_lowercase()).map_or(0, Vec::len)
    }
    fn ending(&self, partial: &str) -> Option<&str> {
        let lower = partial.trim_start_matches('/').to_lowercase();
        let suffix = format!("/{lower}");
        self.by_name
            .get(name_of(&lower))?
            .iter()
            .map(String::as_str)
            .filter(|p| {
                let p = p.to_lowercase();
                p == lower || p.ends_with(&suffix)
            })
            .min_by(|a, b| shortest(a, b))
    }
    /// The file `target` names from the note at `note` (a wiki target is a
    /// name or path; a Markdown target is decoded and relative to the note,
    /// then to the top).
    pub fn resolve(&self, target: &str, wiki: bool, note: &str) -> Option<String> {
        let target = target.trim();
        self.resolve_one(target, wiki, note).or_else(|| {
            let plain = target.split(['#', '?']).next()?;
            (plain != target)
                .then(|| self.resolve_one(plain, wiki, note))
                .flatten()
        })
    }
    fn resolve_one(&self, target: &str, wiki: bool, note: &str) -> Option<String> {
        if target.is_empty() || has_scheme(target) || target.contains('\\') {
            return None;
        }
        if wiki {
            if let Some(p) = normalize("", target).and_then(|p| self.exact(&p)) {
                return Some(p.to_owned());
            }
            let found = if target.contains('/') {
                self.ending(target)
            } else {
                self.named(target)
            };
            return found.map(str::to_owned);
        }
        let here = folder_of(note);
        let mut bases = vec![here];
        if !here.is_empty() {
            bases.push("");
        }
        for base in bases {
            if let Some(p) = normalize(base, target).and_then(|p| self.exact(&p)) {
                return Some(p.to_owned());
            }
        }
        if !target.contains('/') {
            return self.named(target).map(str::to_owned);
        }
        None
    }
}

/// One link-like reference in a note's text: its byte span, its target as
/// written (Markdown targets decoded) and whether it is a wiki link.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileLink {
    pub span: Range<usize>,
    pub target: String,
    pub wiki: bool,
}

/// Whether a target names a note rather than a file: Markdown and wiki
/// targets ending `.md`, and wiki targets without any extension.
fn names_note(target: &str, wiki: bool) -> bool {
    let plain = target.split(['#', '?']).next().unwrap_or(target);
    let name = name_of(plain).to_lowercase();
    name.ends_with(".md") || (wiki && !name.contains('.'))
}

/// Every link or embed in `text` that could name a file (not a note, not a
/// web address).
pub fn file_links(text: &str) -> Vec<FileLink> {
    let mut out = Vec::new();
    for (event, span) in Parser::new_ext(text, Options::ENABLE_WIKILINKS).into_offset_iter() {
        let (Event::Start(Tag::Link {
            link_type,
            dest_url,
            ..
        })
        | Event::Start(Tag::Image {
            link_type,
            dest_url,
            ..
        })) = event
        else {
            continue;
        };
        if matches!(link_type, LinkType::Autolink | LinkType::Email) || dest_url.len() > 4096 {
            continue;
        }
        let wiki = matches!(link_type, LinkType::WikiLink { .. });
        let raw = link_destination(link_type, &dest_url);
        let target = if wiki {
            raw.trim().to_owned()
        } else {
            match decode_destination(raw.trim()) {
                Some(t) => t,
                None => continue,
            }
        };
        if target.is_empty() || has_scheme(&target) || names_note(&target, wiki) {
            continue;
        }
        out.push(FileLink { span, target, wiki });
    }
    out
}

/// A Markdown destination for `path`: kept characters as they are, every
/// other byte percent-encoded (spaces, brackets, `#`, non-ASCII).
fn encode(path: &str) -> String {
    let mut out = String::new();
    for b in path.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'/' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char)
            }
            b => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// `to` written relative to the folder `from` (`../c/x.png`).
pub fn relative_path(from: &str, to: &str) -> String {
    let from: Vec<&str> = from.split('/').filter(|p| !p.is_empty()).collect();
    let to_parts: Vec<&str> = to.split('/').filter(|p| !p.is_empty()).collect();
    let (to_folders, file) = to_parts.split_at(to_parts.len().saturating_sub(1));
    let common = from
        .iter()
        .zip(to_folders)
        .take_while(|(a, b)| a == b)
        .count();
    let mut parts: Vec<&str> = vec![".."; from.len() - common];
    parts.extend(&to_folders[common..]);
    parts.extend(file);
    parts.join("/")
}

/// The new text for one reference so it reaches `new_path` from `note`.
fn rewrite_reference(
    after: &FileSet,
    note: &str,
    original: &str,
    link: &FileLink,
    new_path: &str,
) -> Option<String> {
    let verify = |target: &str, wiki: bool| {
        after
            .resolve(target, wiki, note)
            .is_some_and(|p| p.eq_ignore_ascii_case(new_path))
    };
    // What follows the file in the target: `#page=2`, `?v=1`.
    let suffix = {
        let t = link.target.as_str();
        t.find(['#', '?']).map(|i| &t[i..]).unwrap_or("")
    };
    if link.wiki {
        let open = original.find("[[")?;
        let close = original.rfind("]]")?;
        let inner = original.get(open + 2..close)?;
        let end = inner.find(['|', '#']).unwrap_or(inner.len());
        let rest = &inner[end..];
        let name = name_of(new_path);
        let candidate = if after.same_name(name) == 1
            && !name.contains(['[', ']', '|', '#', '^'])
            && verify(name, true)
        {
            name.to_owned()
        } else if !new_path.contains(['[', ']', '|', '#', '^']) && verify(new_path, true) {
            new_path.to_owned()
        } else {
            return None;
        };
        return Some(format!(
            "{}[[{candidate}{rest}]]{}",
            &original[..open],
            &original[close + 2..]
        ));
    }
    let split = original.rfind("](")?;
    if !original.ends_with(')') {
        return None;
    }
    let destination = &original[split + 2..original.len() - 1];
    let destination = destination
        .strip_prefix('<')
        .and_then(|d| d.strip_suffix('>'))
        .unwrap_or(destination);
    // A title after the destination: left alone.
    if destination.contains([' ', '"', '\'']) {
        return None;
    }
    let relative = relative_path(folder_of(note), new_path);
    if !verify(&relative, false) {
        return None;
    }
    Some(format!(
        "{}]({}{suffix})",
        &original[..split],
        encode(&relative)
    ))
}

/// Rewrites so that every note reference to a moved file still reaches it.
///
/// `snapshot` holds the notes as they are now. `note_paths_before` gives the
/// earlier path of any note that moved in the same operation (its own
/// relative references are judged from where it was). `files_before` lists
/// the files that are not notes before `moves` (old path → new path).
pub fn plan_file_moves(
    snapshot: &Snapshot,
    note_paths_before: &HashMap<String, String>,
    files_before: &[String],
    moves: &[(String, String)],
) -> RewritePlan {
    let before = FileSet::new(files_before);
    let mut after = before.clone();
    for (old, _) in moves {
        after.remove(old);
    }
    for (_, new) in moves {
        after.insert(new);
    }
    let moved: HashMap<String, &str> = moves
        .iter()
        .map(|(old, new)| (old.to_lowercase(), new.as_str()))
        .collect();
    let needles: Vec<String> = if moves.len() > PREFILTER_NAMES {
        Vec::new()
    } else {
        moves
            .iter()
            .flat_map(|(old, _)| {
                let name = name_of(old).to_lowercase();
                [encode(&name).to_lowercase(), name]
            })
            .collect()
    };
    let mut plan = RewritePlan::default();
    for note in &snapshot.notes {
        let from = note_paths_before.get(&note.id);
        let note_moved = from.is_some_and(|p| *p != note.path);
        if !note_moved && moves.len() <= PREFILTER_NAMES {
            if moves.is_empty() {
                continue;
            }
            let lower = note.text.to_lowercase();
            if !needles.iter().any(|n| lower.contains(n.as_str())) {
                continue;
            }
        }
        let old_note = from.map_or(note.path.as_str(), String::as_str);
        let mut edits: Vec<(Range<usize>, String)> = Vec::new();
        for link in file_links(&note.text) {
            let Some(was) = before.resolve(&link.target, link.wiki, old_note) else {
                continue;
            };
            let now = moved
                .get(&was.to_lowercase())
                .copied()
                .unwrap_or(was.as_str())
                .to_owned();
            if after
                .resolve(&link.target, link.wiki, &note.path)
                .is_some_and(|p| p.eq_ignore_ascii_case(&now))
            {
                continue;
            }
            let mut span = link.span.clone();
            // The parser's wiki span can stop before the final `]`.
            if link.wiki
                && note
                    .text
                    .get(span.clone())
                    .is_some_and(|t| !t.ends_with("]]"))
                && note
                    .text
                    .get(span.end..)
                    .is_some_and(|rest| rest.starts_with(']'))
            {
                span.end += 1;
            }
            let Some(original) = note.text.get(span.clone()) else {
                continue;
            };
            match rewrite_reference(&after, &note.path, original, &link, &now) {
                Some(new) if new != original => edits.push((span, new)),
                Some(_) => {}
                None => plan
                    .unresolved
                    .push((note.path.clone(), original.to_owned())),
            }
        }
        if edits.is_empty() {
            continue;
        }
        edits.sort_by(|a, b| b.0.start.cmp(&a.0.start));
        let mut text = note.text.to_string();
        let mut count = 0;
        let mut last = usize::MAX;
        for (span, new) in edits {
            // Nested spans (a picture inside a link) are fixed once.
            if span.end > last {
                continue;
            }
            last = span.start;
            text.replace_range(span, &new);
            count += 1;
        }
        plan.rewrites.push(SourceRewrite {
            source_id: note.id.clone(),
            path: note.path.clone(),
            expected_revision: note.revision.clone(),
            text,
            links: count,
        });
    }
    plan
}

/// The files `note_id` links to that no other note links to (canvases are
/// not looked at). `files` are the notebook's files that are not notes.
pub fn exclusive_files(snapshot: &Snapshot, files: &[String], note_id: &str) -> Vec<String> {
    let Ok(note) = snapshot.note(note_id) else {
        return Vec::new();
    };
    let set = FileSet::new(files);
    let mut mine: BTreeMap<String, String> = file_links(&note.text)
        .into_iter()
        .filter_map(|l| set.resolve(&l.target, l.wiki, &note.path))
        .map(|p| (p.to_lowercase(), p))
        .collect();
    if mine.is_empty() {
        return Vec::new();
    }
    let needles: Vec<String> = mine
        .values()
        .flat_map(|p| {
            let name = name_of(p).to_lowercase();
            [encode(&name).to_lowercase(), name]
        })
        .collect();
    for other in snapshot.notes.iter().filter(|n| n.id != note_id) {
        let lower = other.text.to_lowercase();
        if !needles.iter().any(|n| lower.contains(n.as_str())) {
            continue;
        }
        for l in file_links(&other.text) {
            if let Some(p) = set.resolve(&l.target, l.wiki, &other.path) {
                mine.remove(&p.to_lowercase());
            }
        }
        if mine.is_empty() {
            break;
        }
    }
    mine.into_values().collect()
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
    fn key<'a>(name: &'a str, folder: bool, modified: i64, created: i64) -> SortKey<'a> {
        SortKey {
            name,
            folder,
            modified,
            created,
        }
    }

    #[test]
    fn sort_orders_keep_folders_first_and_order_files_by_name_or_time() {
        let items = [
            key("beta.md", false, 30, 10),
            key("Alpha.md", false, 10, 30),
            key("zeta", true, 0, 0),
            key("gamma.md", false, 20, 20),
            key("Archive", true, 0, 0),
        ];
        let sorted = |order: SortOrder| {
            let mut v = items.to_vec();
            v.sort_by(|a, b| compare(order, a, b));
            v.iter().map(|k| k.name).collect::<Vec<_>>()
        };
        assert_eq!(
            sorted(SortOrder::NameAsc),
            ["Archive", "zeta", "Alpha.md", "beta.md", "gamma.md"]
        );
        assert_eq!(
            sorted(SortOrder::NameDesc),
            ["zeta", "Archive", "gamma.md", "beta.md", "Alpha.md"]
        );
        assert_eq!(
            sorted(SortOrder::ModifiedNew),
            ["Archive", "zeta", "beta.md", "gamma.md", "Alpha.md"]
        );
        assert_eq!(
            sorted(SortOrder::ModifiedOld),
            ["Archive", "zeta", "Alpha.md", "gamma.md", "beta.md"]
        );
        assert_eq!(
            sorted(SortOrder::CreatedNew),
            ["Archive", "zeta", "Alpha.md", "gamma.md", "beta.md"]
        );
        assert_eq!(
            sorted(SortOrder::CreatedOld),
            ["Archive", "zeta", "beta.md", "gamma.md", "Alpha.md"]
        );
        // Equal times fall back to the name; words round-trip.
        let mut tie = [key("b", false, 5, 5), key("a", false, 5, 5)];
        tie.sort_by(|a, b| compare(SortOrder::ModifiedNew, a, b));
        assert_eq!(tie[0].name, "a");
        for order in SortOrder::ALL {
            assert_eq!(SortOrder::from_word(order.word()), order);
        }
        assert_eq!(SortOrder::from_word("newest-ever"), SortOrder::NameAsc);
    }

    #[test]
    fn excluded_patterns_hide_paths_folders_names_and_globs_ignoring_case() {
        let ex = Exclusions::new(&[
            "Archive".into(),
            "Private/".into(),
            "*.PDF".into(),
            "_draft*".into(),
            "Projects/*/old*".into(),
            "  ".into(),
        ]);
        assert!(!ex.is_empty());
        for hidden in [
            "Archive",
            "archive/Old note.md",
            "Archive/deep/x.png",
            "Private/Diary.md",
            "docs/Manual.pdf",
            "_drafts/Idea.md",
            "Notes/_draft plan.md",
            "Projects/Garden/old plan.md",
            "Projects/Garden/older/Notes.md",
        ] {
            assert!(ex.excludes(hidden), "{hidden}");
        }
        for shown in [
            "Archived.md",
            "Notes/Archive.md",
            "Privateer.md",
            "pdf notes.md",
            "Projects/old.md",
            "Projects/Garden/plan.md",
        ] {
            assert!(!ex.excludes(shown), "{shown}");
        }
        assert!(!Exclusions::default().excludes("anything.md"));
        // Bounded: blanks and repeats dropped, at most MAX_EXCLUDED kept.
        let many: Vec<String> = (0..200).map(|i| format!("folder {i}")).collect();
        assert_eq!(
            clean_patterns(many.iter().map(String::as_str)).len(),
            MAX_EXCLUDED
        );
        assert_eq!(clean_patterns(["a", " A ", "", "b"]), ["a", "b"]);
        let long = "x".repeat(MAX_PATTERN_CHARS + 1);
        assert!(clean_patterns([long.as_str()]).is_empty());
        // Many stars cannot blow up.
        let stars = Exclusions::new(&["*a*a*a*a*a*a*a*a*b".into()]);
        assert!(!stars.excludes(&"a".repeat(200)));
        let s = snapshot(&[
            ("1", "Archive/a.md", "x"),
            ("2", "b.md", "y"),
            ("3", "_draft c.md", "z"),
        ]);
        let ids = excluded_ids(&s, &ex);
        assert_eq!(ids, ["1".to_owned(), "3".to_owned()].into());
    }

    #[test]
    fn attachment_location_modes_put_files_in_the_right_folder() {
        use AttachmentPlace::*;
        assert_eq!(
            attachment_folder(Folder, "attachments", "", Some("A/B/n.md")),
            "attachments"
        );
        assert_eq!(
            attachment_folder(SameFolder, "attachments", "", Some("A/B/n.md")),
            "A/B"
        );
        assert_eq!(
            attachment_folder(SameFolder, "attachments", "", Some("n.md")),
            ""
        );
        assert_eq!(
            attachment_folder(Subfolder, "attachments", "media", Some("A/n.md")),
            "A/media"
        );
        assert_eq!(
            attachment_folder(Subfolder, "attachments", "", Some("n.md")),
            "attachments"
        );
        assert_eq!(
            attachment_folder(Subfolder, "Files", "media", None),
            "Files"
        );
        for place in [Folder, SameFolder, Subfolder] {
            assert_eq!(AttachmentPlace::from_word(place.word()), place);
        }
        assert_eq!(AttachmentPlace::from_word("cloud"), Folder);
    }

    #[test]
    fn files_resolve_like_the_app_by_path_end_name_and_relative_path() {
        let set = FileSet::new([
            "attachments/photo.png",
            "deep/a/photo.png",
            "A/pic.png",
            "doc.pdf",
        ]);
        assert_eq!(
            set.resolve("photo.png", true, "x.md").as_deref(),
            Some("attachments/photo.png")
        );
        assert_eq!(
            set.resolve("a/photo.png", true, "x.md").as_deref(),
            Some("deep/a/photo.png")
        );
        assert_eq!(
            set.resolve("pic.png", false, "A/n.md").as_deref(),
            Some("A/pic.png")
        );
        assert_eq!(
            set.resolve("../doc.pdf", false, "A/n.md").as_deref(),
            Some("doc.pdf")
        );
        assert_eq!(
            set.resolve("doc.pdf#page=2", false, "n.md").as_deref(),
            Some("doc.pdf")
        );
        assert_eq!(set.resolve("https://x/photo.png", false, "n.md"), None);
        assert_eq!(relative_path("A/B", "A/C/x.png"), "../C/x.png");
        assert_eq!(relative_path("", "A/x.png"), "A/x.png");
        assert_eq!(relative_path("A", "x.png"), "../x.png");
    }

    #[test]
    fn renaming_an_attachment_rewrites_wiki_and_markdown_references_and_keeps_the_rest() {
        let files: Vec<String> = [
            "attachments/photo.png",
            "other/photo.png",
            "docs/Plan v1.pdf",
        ]
        .map(String::from)
        .into();
        let s = snapshot(&[
            (
                "a",
                "A/Note.md",
                "![[attachments/photo.png|300]] and ![alt](../attachments/photo.png) and [plan](../docs/Plan%20v1.pdf#page=2)\n\n`![[attachments/photo.png]]` in code stays.\n",
            ),
            ("b", "B.md", "![[Plan v1.pdf]] and [[Other note]] here."),
            ("c", "C.md", "Nothing to see."),
        ]);
        let moves = vec![
            (
                "attachments/photo.png".to_owned(),
                "pictures/garden.png".to_owned(),
            ),
            ("docs/Plan v1.pdf".to_owned(), "docs/Plan v2.pdf".to_owned()),
        ];
        let plan = plan_file_moves(&s, &HashMap::new(), &files, &moves);
        assert!(plan.unresolved.is_empty(), "{:?}", plan.unresolved);
        let get = |id: &str| {
            plan.rewrites
                .iter()
                .find(|r| r.source_id == id)
                .map(|r| r.text.clone())
        };
        assert_eq!(
            get("a").unwrap(),
            "![[garden.png|300]] and ![alt](../pictures/garden.png) and [plan](../docs/Plan%20v2.pdf#page=2)\n\n`![[attachments/photo.png]]` in code stays.\n"
        );
        assert_eq!(
            get("b").unwrap(),
            "![[Plan v2.pdf]] and [[Other note]] here."
        );
        assert!(get("c").is_none());
        assert_eq!(plan.links(), 4);
        // A name that would be shared after the move uses the full path.
        let plan = plan_file_moves(
            &s,
            &HashMap::new(),
            &files,
            &[(
                "attachments/photo.png".to_owned(),
                "pictures/photo.png".to_owned(),
            )],
        );
        assert!(get_text(&plan, "a").starts_with("![[pictures/photo.png|300]]"));
        // A note that moved judges its own relative links from where it was.
        let moved = snapshot(&[("a", "Z/Y/Note.md", "![p](../attachments/photo.png)")]);
        let before: HashMap<String, String> = [("a".to_owned(), "A/Note.md".to_owned())].into();
        let plan = plan_file_moves(&moved, &before, &files, &[]);
        assert_eq!(get_text(&plan, "a"), "![p](../../attachments/photo.png)");
    }

    fn get_text(plan: &RewritePlan, id: &str) -> String {
        plan.rewrites
            .iter()
            .find(|r| r.source_id == id)
            .unwrap()
            .text
            .clone()
    }

    #[test]
    fn files_only_one_note_uses_are_found() {
        let files: Vec<String> = ["a.png", "shared.png", "b.pdf"].map(String::from).into();
        let s = snapshot(&[
            ("1", "One.md", "![[a.png]] ![[shared.png]] [x](b.pdf)"),
            ("2", "Two.md", "![s](shared.png)"),
        ]);
        assert_eq!(exclusive_files(&s, &files, "1"), ["a.png", "b.pdf"]);
        assert!(exclusive_files(&s, &files, "2").is_empty());
        assert!(exclusive_files(&s, &files, "missing").is_empty());
    }
}
