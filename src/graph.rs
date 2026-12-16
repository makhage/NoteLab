use crate::{retrieval::SearchIndex, revision, Error, Result};
use pulldown_cmark::{Event, HeadingLevel, LinkType, Options, Parser, Tag, TagEnd};
use serde::Serialize;
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
};

#[path = "graph_navigation.rs"]
pub mod navigation;
// Graph slice: links to notebook files that are not notes.
#[path = "graph_files.rs"]
pub mod files;
pub use files::FileLink;

/// Memory slice: a read-only view of a range of one shared note text. A note's
/// text and all its passages share one allocation instead of each holding a
/// copy. It reads and serializes exactly like the `str` it covers.
#[derive(Clone)]
pub struct Text {
    src: std::sync::Arc<String>,
    start: usize,
    end: usize,
}
impl Text {
    pub fn as_str(&self) -> &str {
        self
    }
    /// The sub-range `start..end` (byte offsets on char boundaries of `self`).
    pub(crate) fn slice(&self, start: usize, end: usize) -> Text {
        assert!(self.is_char_boundary(start) && self.is_char_boundary(end) && start <= end);
        Text {
            src: self.src.clone(),
            start: self.start + start,
            end: self.start + end,
        }
    }
}
impl std::ops::Deref for Text {
    type Target = str;
    fn deref(&self) -> &str {
        &self.src[self.start..self.end]
    }
}
impl From<String> for Text {
    fn from(mut s: String) -> Self {
        s.shrink_to_fit();
        let end = s.len();
        Text {
            src: std::sync::Arc::new(s),
            start: 0,
            end,
        }
    }
}
impl From<&str> for Text {
    fn from(s: &str) -> Self {
        Text::from(s.to_owned())
    }
}
impl Default for Text {
    fn default() -> Self {
        Text::from(String::new())
    }
}
impl std::fmt::Debug for Text {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::fmt::Debug::fmt(&**self, f)
    }
}
impl std::fmt::Display for Text {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::fmt::Display::fmt(&**self, f)
    }
}
impl Serialize for Text {
    fn serialize<S: serde::Serializer>(&self, s: S) -> std::result::Result<S::Ok, S::Error> {
        s.serialize_str(self)
    }
}
impl AsRef<str> for Text {
    fn as_ref(&self) -> &str {
        self
    }
}
impl std::borrow::Borrow<str> for Text {
    fn borrow(&self) -> &str {
        self
    }
}
impl PartialEq for Text {
    fn eq(&self, other: &Text) -> bool {
        **self == **other
    }
}
impl Eq for Text {}
impl PartialEq<str> for Text {
    fn eq(&self, other: &str) -> bool {
        **self == *other
    }
}
impl PartialEq<&str> for Text {
    fn eq(&self, other: &&str) -> bool {
        **self == **other
    }
}
impl PartialEq<String> for Text {
    fn eq(&self, other: &String) -> bool {
        **self == **other
    }
}
impl PartialEq<Text> for String {
    fn eq(&self, other: &Text) -> bool {
        **self == **other
    }
}
impl PartialEq<Text> for &str {
    fn eq(&self, other: &Text) -> bool {
        **self == **other
    }
}
impl PartialEq<Text> for str {
    fn eq(&self, other: &Text) -> bool {
        *self == **other
    }
}

/// Memory slice: one of a few fixed words (a link's resolution, relation or
/// provenance), kept as a static string instead of a heap copy per link.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Word(pub(crate) &'static str);
impl Word {
    pub fn as_str(&self) -> &str {
        self.0
    }
}
impl std::ops::Deref for Word {
    type Target = str;
    fn deref(&self) -> &str {
        self.0
    }
}
impl std::fmt::Debug for Word {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::fmt::Debug::fmt(self.0, f)
    }
}
impl std::fmt::Display for Word {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::fmt::Display::fmt(self.0, f)
    }
}
impl Serialize for Word {
    fn serialize<S: serde::Serializer>(&self, s: S) -> std::result::Result<S::Ok, S::Error> {
        s.serialize_str(self.0)
    }
}
impl PartialEq<str> for Word {
    fn eq(&self, other: &str) -> bool {
        self.0 == other
    }
}
impl PartialEq<&str> for Word {
    fn eq(&self, other: &&str) -> bool {
        self.0 == *other
    }
}
impl PartialEq<String> for Word {
    fn eq(&self, other: &String) -> bool {
        self.0 == other.as_str()
    }
}
impl From<Word> for String {
    fn from(t: Word) -> String {
        t.0.to_owned()
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct Block {
    pub id: String,
    pub byte_start: usize,
    pub byte_end: usize,
    pub line_start: usize,
    pub line_end: usize,
    pub text: Text,
}
#[derive(Clone, Debug, Serialize)]
pub struct Note {
    pub id: String,
    pub path: String,
    pub title: String,
    pub revision: String,
    pub text: Text,
    pub blocks: Vec<Block>,
    /// Exact heading slices used only when the enclosing passage cannot fit.
    /// Main passages stay non-overlapping; explicit fetch accepts either ID.
    #[serde(skip)]
    pub(crate) heading_fragments: Vec<HeadingFragment>,
}
#[derive(Clone, Debug)]
pub(crate) struct HeadingFragment {
    pub block: Block,
    pub parent: usize,
}
#[derive(Clone, Debug, Serialize)]
pub struct NoteSummary {
    pub id: String,
    pub path: String,
    pub title: String,
    pub revision: String,
    pub block_count: usize,
}
/// Where a note's Markdown starts: after its front matter, if any. Front
/// matter gives no title or headings (its links still count as links).
pub(crate) fn body_start(text: &str) -> usize {
    crate::tags::front_matter(text).map_or(0, |(_, end)| end)
}

impl Note {
    pub(crate) fn new(id: String, path: String, text: String) -> Self {
        Self::from_text(id, path, Text::from(text))
    }
    /// Like `new`, sharing an existing text allocation instead of copying it.
    pub(crate) fn from_text(id: String, path: String, text: Text) -> Self {
        let mut title = String::new();
        let mut heading = false;
        let body = body_start(&text);
        for event in Parser::new_ext(&text[body..], Options::ENABLE_WIKILINKS) {
            match event {
                Event::Start(Tag::Heading {
                    level: HeadingLevel::H1,
                    ..
                }) => heading = true,
                Event::End(TagEnd::Heading(HeadingLevel::H1)) if heading => break,
                Event::Text(t) | Event::Code(t) if heading => {
                    title.extend(
                        t.chars()
                            .take(160usize.saturating_sub(title.chars().count())),
                    );
                }
                _ => {}
            }
        }
        let title = if title.trim().is_empty() {
            Path::new(&path)
                .file_stem()
                .unwrap_or_default()
                .to_string_lossy()
                .chars()
                .take(160)
                .collect()
        } else {
            title.trim().to_owned()
        };
        let newlines: Vec<_> = text.match_indices('\n').map(|(i, _)| i).collect();
        let mut occurrences = BTreeMap::<String, usize>::new();
        let headings: Vec<_> = Parser::new_ext(&text[body..], Options::ENABLE_WIKILINKS)
            .into_offset_iter()
            .filter_map(|(event, span)| {
                matches!(event, Event::Start(Tag::Heading { .. }))
                    .then_some(span.start + body..span.end + body)
            })
            .collect();
        let mut make_block = |start, end, kind: &str| {
            let slice = &text[start..end];
            let digest = revision(slice);
            let count = occurrences.entry(format!("{kind}{digest}")).or_default();
            *count += 1;
            // Content-addressed passage identity. Citation also carries note revision and offsets.
            let mut block_id = format!("{id}:{kind}{}:{}", &digest[..24], count);
            block_id.shrink_to_fit();
            Block {
                id: block_id,
                byte_start: start,
                byte_end: end,
                line_start: newlines.partition_point(|i| *i < start) + 1,
                line_end: newlines
                    .partition_point(|i| *i < text[..end].trim_end_matches('\n').len())
                    + 1,
                text: text.slice(start, end),
            }
        };
        let mut blocks: Vec<_> = spans(&text, &headings)
            .into_iter()
            .filter(|(start, end)| !text[*start..*end].trim().is_empty())
            .map(|(start, end)| make_block(start, end, ""))
            .collect();
        blocks.shrink_to_fit();
        let mut heading_fragments: Vec<HeadingFragment> = headings
            .into_iter()
            .filter_map(|span| {
                let parent = blocks
                    .partition_point(|b| b.byte_start <= span.start)
                    .checked_sub(1)?;
                let block = &blocks[parent];
                if block.byte_end < span.end {
                    return None;
                }
                let heading = &text[span.clone()];
                if heading.trim() == block.text.trim()
                    || heading.len() > 4003
                    || heading.split_whitespace().count() > 160
                {
                    return None;
                }
                Some(HeadingFragment {
                    block: make_block(span.start, span.end, "h:"),
                    parent,
                })
            })
            .collect();
        heading_fragments.shrink_to_fit();
        Self {
            id,
            path,
            title,
            revision: revision(&text),
            text,
            blocks,
            heading_fragments,
        }
    }
    pub fn summary(&self) -> NoteSummary {
        NoteSummary {
            id: self.id.clone(),
            path: self.path.clone(),
            title: self.title.clone(),
            revision: self.revision.clone(),
            block_count: self.blocks.len(),
        }
    }
}

/// Chunks preserve exact UTF-8 slices. Headings introduce the following content,
/// so a blank line after a heading is not itself a passage boundary. Size limits
/// still apply to the combined span, and trailing headings remain retrievable.
/// Oversized single words are split at a character boundary to bound response bytes.
fn spans(text: &str, headings: &[std::ops::Range<usize>]) -> Vec<(usize, usize)> {
    let mut heading_index = 0;
    let mut result = Vec::new();
    let mut start = 0;
    let mut words = 0;
    let mut in_word = false;
    let mut previous_newline = false;
    let mut only_headings = true;
    let mut has_heading = false;
    for (offset, ch) in text.char_indices() {
        while headings.get(heading_index).is_some_and(|h| h.end <= offset) {
            heading_index += 1;
        }
        let heading = headings.get(heading_index);
        let in_heading = heading.is_some_and(|h| h.contains(&offset));
        let starts_heading = heading.is_some_and(|h| h.start == offset);
        let boundary = offset - start >= 4000
            || (words >= 160 && !in_word && !ch.is_whitespace())
            || (starts_heading && !only_headings);
        if boundary && offset > start {
            result.push((start, offset));
            start = offset;
            words = 0;
            in_word = false;
            only_headings = true;
            has_heading = false;
        }
        if !ch.is_whitespace() && !in_word {
            words += 1;
        }
        in_word = !ch.is_whitespace();
        if !ch.is_whitespace() {
            only_headings &= in_heading;
            has_heading |= in_heading;
        }
        if ch == '\n' && previous_newline && !(only_headings && has_heading) {
            let end = offset + 1;
            result.push((start, end));
            start = end;
            words = 0;
            in_word = false;
            only_headings = true;
            has_heading = false;
        }
        previous_newline = ch == '\n' || (previous_newline && ch == '\r');
    }
    if start < text.len() {
        result.push((start, text.len()));
    }
    result
}

#[derive(Clone, Debug, Serialize)]
pub struct Connection {
    pub id: String,
    pub source_id: String,
    pub source_revision: String,
    pub source_block_id: Option<String>,
    pub target_id: Option<String>,
    pub target_text: String,
    pub fragment: Option<String>,
    pub candidates: Vec<String>,
    pub candidate_count: usize,
    /// resolved, ambiguous, missing, or invalid. A resolved note does not validate its fragment.
    pub resolution: Word,
    pub relation: Word,
    pub provenance: Word,
    pub byte_start: usize,
    pub byte_end: usize,
    pub line: usize,
    pub excerpt: Text,
    /// A notebook file that is not a note (a picture, a PDF), when the link
    /// names no note but names that file. The resolution is unchanged
    /// (`missing`); this field is absent for every other link.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target_file: Option<String>,
}

pub struct Snapshot {
    pub graph_revision: String,
    pub notes: Vec<Note>,
    pub connections: Vec<Connection>,
    /// Links and embeds naming notebook files that are not notes, in source
    /// order. Wiki ones also have a connection record with `target_file`.
    pub file_links: Vec<FileLink>,
    /// The notebook's files that are not notes (at most `files::MAX_FILES`),
    /// sorted by path.
    pub(crate) files: Vec<String>,
    pub(crate) index: SearchIndex,
    note_positions: BTreeMap<String, usize>,
    outgoing_connections: Vec<Vec<usize>>,
    incoming_connections: Vec<Vec<usize>>,
    outgoing_files: Vec<Vec<usize>>,
    /// Graphnav slice: anchor, neighbour and link structures for the
    /// graph_links and graph_notebook policies, built on their first use and
    /// kept for this snapshot (one graph revision).
    pub(crate) graphnav: std::sync::OnceLock<crate::retrieval::GraphNavIndex>,
    /// graph_budget slice: sentence units, mention edges and the PageRank
    /// operator for graph_budget, built on first use like `graphnav`.
    pub(crate) graph_budget: std::sync::OnceLock<crate::retrieval::BudgetIndex>,
}
impl Snapshot {
    pub(crate) fn new(notes: Vec<Note>) -> Self {
        Self::with_files(notes, Vec::new())
    }
    /// A snapshot that also knows the notebook's other files, so links to
    /// them are file links rather than missing notes.
    pub(crate) fn with_files(mut notes: Vec<Note>, mut files: Vec<String>) -> Self {
        files.sort();
        files.dedup();
        notes.sort_by(|a, b| a.path.cmp(&b.path));
        let note_positions: BTreeMap<_, _> = notes
            .iter()
            .enumerate()
            .map(|(i, n)| (n.id.clone(), i))
            .collect();
        let (connections, file_links) = build_connections(&notes, &files::FileNames::new(&files));
        // Keep every record in original source order, including unresolved links,
        // repeated references and self-links. Navigation filters after indexing.
        let mut outgoing_connections = vec![Vec::new(); notes.len()];
        let mut incoming_connections = vec![Vec::new(); notes.len()];
        for (i, connection) in connections.iter().enumerate() {
            outgoing_connections[note_positions[&connection.source_id]].push(i);
            if let Some(target) = &connection.target_id {
                incoming_connections[note_positions[target]].push(i);
            }
        }
        for list in outgoing_connections
            .iter_mut()
            .chain(&mut incoming_connections)
        {
            list.shrink_to_fit();
        }
        let mut outgoing_files = vec![Vec::new(); notes.len()];
        for (i, link) in file_links.iter().enumerate() {
            outgoing_files[note_positions[&link.source_id]].push(i);
        }
        let fingerprint: Vec<_> = notes
            .iter()
            .map(|n| (&n.id, &n.path, &n.revision))
            .collect();
        // Which links name files changes connection output, so it is part of
        // the revision; notebooks without file links keep their revision.
        let file_part = if file_links.is_empty() {
            String::new()
        } else {
            let linked: Vec<_> = file_links
                .iter()
                .map(|f| (&f.source_id, f.byte_start, &f.path))
                .collect();
            format!(
                ":files:{}",
                revision(&serde_json::to_string(&linked).expect("serializable tuples"))
            )
        };
        let graph_revision = revision(&format!(
            // v3 also normalizes the escaped wiki alias delimiter used in tables.
            // v4 (links slice): Markdown links resolve from the notebook folder
            // and by file name too. Parsing changes invalidate old cursors
            // even with unchanged files.
            "graph-v4:{}{file_part}",
            serde_json::to_string(&fingerprint).expect("serializable tuples")
        ));
        let index = SearchIndex::new(&notes);
        Self {
            graph_revision,
            notes,
            connections,
            file_links,
            files,
            index,
            note_positions,
            outgoing_connections,
            incoming_connections,
            outgoing_files,
            graphnav: std::sync::OnceLock::new(),
            graph_budget: std::sync::OnceLock::new(),
        }
    }
    /// Graphnav slice: indexes into `connections` of the links written in
    /// the note at `position` (snapshot order), in source order.
    pub(crate) fn outgoing_connection_indices(&self, position: usize) -> &[usize] {
        &self.outgoing_connections[position]
    }
    /// MCP speed slice: the snapshot position of the note with this id.
    pub(crate) fn position(&self, id: &str) -> Option<usize> {
        self.note_positions.get(id).copied()
    }
    /// The notebook's files that are not notes, as listed for this snapshot.
    pub fn files(&self) -> &[String] {
        &self.files
    }
    /// The same notes (id, path and content revision, in order) and the same
    /// other files: what a refresh compares before keeping a snapshot.
    pub fn same_scan(&self, other: &Snapshot) -> bool {
        self.notes.len() == other.notes.len()
            && self
                .notes
                .iter()
                .zip(&other.notes)
                .all(|(a, b)| a.id == b.id && a.path == b.path && a.revision == b.revision)
            && self.files == other.files
    }
    /// Files this note links to or embeds, in source order (empty for an
    /// unknown note).
    pub fn file_links(&self, note_id: &str) -> Vec<&FileLink> {
        self.note_positions
            .get(note_id)
            .map(|&i| {
                self.outgoing_files[i]
                    .iter()
                    .map(|&k| &self.file_links[k])
                    .collect()
            })
            .unwrap_or_default()
    }
    pub fn note(&self, id: &str) -> Result<&Note> {
        self.note_positions
            .get(id)
            .map(|i| &self.notes[*i])
            .ok_or_else(|| Error::Missing(id.into()))
    }
    pub fn block(&self, note_id: &str, block_id: &str) -> Result<&Block> {
        let note = self.note(note_id)?;
        note.blocks
            .iter()
            .chain(note.heading_fragments.iter().map(|h| &h.block))
            .find(|b| b.id == block_id)
            .ok_or_else(|| Error::Missing(block_id.into()))
    }
    pub fn neighbors(&self, note_id: &str, incoming: bool) -> Result<Vec<&Connection>> {
        self.note(note_id)?;
        let position = self.note_positions[note_id];
        let records = if incoming {
            &self.incoming_connections[position]
        } else {
            &self.outgoing_connections[position]
        };
        Ok(records.iter().map(|i| &self.connections[*i]).collect())
    }
    pub fn verify_revision(&self, expected: Option<&str>) -> Result<()> {
        if let Some(expected) = expected {
            if expected != self.graph_revision {
                return Err(Error::Conflict {
                    expected: expected.into(),
                    actual: self.graph_revision.clone(),
                });
            }
        }
        Ok(())
    }
}

/// pulldown-cmark 0.13 leaves the escape before a wiki alias separator in
/// dest_url (e.g. [[Note\|Label]] -> "Note\\"). Tables require that escaped pipe.
/// Only remove the single delimiter escape on a labeled wiki link, never
/// backslashes in Markdown destinations or repeated/literal path separators.
pub(crate) fn link_destination(link_type: LinkType, destination: &str) -> &str {
    if matches!(link_type, LinkType::WikiLink { has_pothole: true }) {
        destination
            .strip_suffix('\\')
            .filter(|prefix| !prefix.ends_with('\\'))
            .unwrap_or(destination)
    } else {
        destination
    }
}

pub(crate) fn key(value: &str) -> String {
    let lower = value.trim().to_lowercase();
    lower.strip_suffix(".md").unwrap_or(&lower).to_owned()
}
/// Decode exactly once, shared by graph indexing and reader navigation.
pub(crate) fn decode_destination(value: &str) -> Option<String> {
    let mut bytes = Vec::new();
    let input = value.as_bytes();
    let mut i = 0;
    while i < input.len() {
        if input[i] == b'%' {
            let pair = input.get(i + 1..i + 3)?;
            bytes.push(u8::from_str_radix(std::str::from_utf8(pair).ok()?, 16).ok()?);
            i += 3;
        } else {
            bytes.push(input[i]);
            i += 1;
        }
    }
    String::from_utf8(bytes).ok()
}
fn normalized_join(base: &str, target: &str) -> Option<String> {
    if target.starts_with('/')
        || target.contains('\\')
        || target.contains('\0')
        || target.contains(':')
    {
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
fn build_connections(notes: &[Note], files: &files::FileNames) -> (Vec<Connection>, Vec<FileLink>) {
    let mut paths: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut names: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    // Links slice: file names alone, for Markdown links written as the
    // shortest path (`[x](Note.md)` from another folder).
    let mut stems: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for n in notes {
        paths.entry(key(&n.path)).or_default().push(n.id.clone());
        let stem = key(Path::new(&n.path)
            .file_stem()
            .unwrap_or_default()
            .to_str()
            .unwrap_or_default());
        names.entry(stem.clone()).or_default().insert(n.id.clone());
        stems.entry(stem).or_default().insert(n.id.clone());
        names.entry(key(&n.title)).or_default().insert(n.id.clone());
    }
    // MCP speed slice: each note's links are read on a few threads (the name
    // tables are shared and read-only), then joined in note order.
    let per_note = crate::parallel::map(notes, |note| {
        let mut connections = Vec::new();
        let mut file_links = Vec::new();
        let line_starts: Vec<_> = std::iter::once(0)
            .chain(note.text.match_indices('\n').map(|(i, _)| i + 1))
            .collect();
        for (event, span) in
            Parser::new_ext(&note.text, Options::ENABLE_WIKILINKS).into_offset_iter()
        {
            let (embed, link_type, dest_url) = match event {
                Event::Start(Tag::Link {
                    link_type,
                    dest_url,
                    ..
                }) => (false, link_type, dest_url),
                Event::Start(Tag::Image {
                    link_type,
                    dest_url,
                    ..
                }) => (true, link_type, dest_url),
                _ => continue,
            };
            let wiki = matches!(link_type, LinkType::WikiLink { .. });
            // A local filename cannot need an unbounded destination. Ignore oversized link syntax.
            if dest_url.len() > 4096 {
                continue;
            }
            let Some(dest) = decode_destination(link_destination(link_type, &dest_url)) else {
                continue;
            };
            let (target, fragment) = dest
                .split_once('#')
                .map(|(a, b)| (a, Some(b.to_owned())))
                .unwrap_or((&dest, None));
            let base = note.path.rsplit_once('/').map(|(p, _)| p).unwrap_or("");
            let line = line_starts.partition_point(|start| *start <= span.start);
            let file_link = |path: &str| FileLink {
                source_id: note.id.clone(),
                path: path.to_owned(),
                target_text: dest.clone(),
                embed,
                wiki,
                byte_start: span.start,
                byte_end: span.end,
                line,
            };
            if !wiki && !target.is_empty() && !target.to_lowercase().ends_with(".md") {
                // Graph slice: a Markdown link or picture naming a notebook
                // file. It gets no connection record, as before.
                if let Some(path) = files.resolve(target, false, base) {
                    file_links.push(file_link(path));
                }
                continue;
            }
            let sibling = normalized_join(base, target);
            let mut candidates = Vec::new();
            let invalid = sibling.is_none();
            if target.is_empty() {
                candidates.push(note.id.clone());
            } else if let Some(sibling) = sibling {
                if let Some(ids) = paths.get(&key(&sibling)) {
                    candidates = ids.clone();
                } else if let Some(ids) =
                    normalized_join("", target).and_then(|p| paths.get(&key(&p)))
                {
                    // Links slice: Markdown links also resolve from the
                    // notebook folder, as wikilinks always did.
                    candidates = ids.clone();
                } else if !target.contains('/') {
                    // Wikilinks by file name or title; Markdown links (links
                    // slice) by file name only.
                    let by = if wiki { &names } else { &stems };
                    candidates = by
                        .get(&key(target))
                        .map(|ids| ids.iter().cloned().collect())
                        .unwrap_or_default();
                }
            }
            let resolution = if invalid {
                "invalid"
            } else {
                match candidates.len() {
                    0 => "missing",
                    1 => "resolved",
                    _ => "ambiguous",
                }
            };
            // A wiki link naming no note but a notebook file is a file link.
            let target_file = (wiki && !invalid && candidates.is_empty() && !target.is_empty())
                .then(|| files.resolve(target, true, base))
                .flatten();
            if let Some(path) = target_file {
                file_links.push(file_link(path));
            }
            let block_index = note.blocks.partition_point(|b| b.byte_start <= span.start);
            let source_block_id = block_index
                .checked_sub(1)
                .and_then(|i| note.blocks.get(i))
                .filter(|b| span.start < b.byte_end)
                .map(|b| b.id.clone());
            let line_start = line_starts[line - 1];
            let line_end = line_starts.get(line).copied().unwrap_or(note.text.len());
            // Memory slice: the excerpt is a prefix of the source line, so it
            // shares the note's text instead of copying it.
            let line_text = note.text[line_start..line_end].trim_end();
            let excerpt_len = line_text
                .char_indices()
                .nth(240)
                .map_or(line_text.len(), |(i, _)| i);
            let excerpt = note.text.slice(line_start, line_start + excerpt_len);
            let candidate_count = candidates.len();
            connections.push(Connection {
                id: revision(&format!(
                    "{}:{}:{}:{}",
                    note.id, note.revision, span.start, dest
                )),
                source_id: note.id.clone(),
                source_revision: note.revision.clone(),
                source_block_id,
                target_id: if candidates.len() == 1 {
                    Some(candidates[0].clone())
                } else {
                    None
                },
                target_text: dest,
                fragment,
                candidates: {
                    let mut kept: Vec<String> = candidates.into_iter().take(20).collect();
                    kept.shrink_to_fit();
                    kept
                },
                candidate_count,
                resolution: Word(resolution),
                relation: Word("references"),
                provenance: Word(if wiki {
                    "explicit_wikilink"
                } else {
                    "explicit_markdown_link"
                }),
                byte_start: span.start,
                byte_end: span.end,
                line,
                excerpt,
                target_file: target_file.map(str::to_owned),
            });
        }
        (connections, file_links)
    });
    let mut connections = Vec::new();
    let mut file_links = Vec::new();
    for (c, f) in per_note {
        connections.extend(c);
        file_links.extend(f);
    }
    connections.shrink_to_fit();
    file_links.shrink_to_fit();
    (connections, file_links)
}
