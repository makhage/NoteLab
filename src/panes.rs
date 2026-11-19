//! Panes slice: the pure parts of the navigation panes. Kinds of pane a tab
//! or a sidebar holds, how search results are sorted and copied, the search
//! history, lines around a match, how tags are ordered, notes this note
//! names without linking them, and the order a graph timelapse shows notes.
//! Nothing here touches the screen or the disk.
use crate::graph::Snapshot;
use crate::tags::TagCount;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};
use std::ops::Range;

/// Queries kept in the search history.
pub const MAX_HISTORY: usize = 20;
/// Longest query kept in the history, in characters.
pub const MAX_HISTORY_CHARS: usize = 400;

/// A navigation pane a tab or a sidebar can hold (search and the outline
/// have views of their own).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PaneKind {
    Backlinks,
    Outgoing,
    Tags,
    Properties,
    Bookmarks,
}
impl PaneKind {
    pub const ALL: [PaneKind; 5] = [
        PaneKind::Backlinks,
        PaneKind::Outgoing,
        PaneKind::Tags,
        PaneKind::Properties,
        PaneKind::Bookmarks,
    ];
    /// How the session file names it.
    pub fn word(self) -> &'static str {
        match self {
            PaneKind::Backlinks => "backlinks",
            PaneKind::Outgoing => "outgoing",
            PaneKind::Tags => "tags",
            PaneKind::Properties => "properties",
            PaneKind::Bookmarks => "bookmarks",
        }
    }
    pub fn from_word(word: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|k| k.word() == word)
    }
    pub fn title(self) -> &'static str {
        match self {
            PaneKind::Backlinks => "Backlinks",
            PaneKind::Outgoing => "Outgoing links",
            PaneKind::Tags => "Tags",
            PaneKind::Properties => "All properties",
            PaneKind::Bookmarks => "Bookmarks",
        }
    }
    /// Panes that describe one note (and follow the active one when linked).
    pub fn follows(self) -> bool {
        matches!(self, PaneKind::Backlinks | PaneKind::Outgoing)
    }
}

// ---------------------------------------------------------------- settings

/// Where page previews come from. Each has its own setting.
pub const PREVIEW_SOURCES: [(&str, &str); 9] = [
    ("search", "Search results"),
    ("backlinks", "Backlinks"),
    ("outgoing", "Outgoing links"),
    ("files", "File tree"),
    ("graph", "Graph"),
    ("outline", "Outline"),
    ("properties", "All properties"),
    ("bookmarks", "Bookmarks"),
    ("tabs", "Tab titles"),
];

/// The panes' settings, kept in the notebook's settings file (`panes`).
/// Unknown fields are kept as written; an unknown preview word reads as
/// the default.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PaneSettings {
    /// Linked mentions drawn under the note in Read view.
    pub backlinks_in_document: bool,
    /// Page previews by source (`PREVIEW_SOURCES`): `"cmd"` (with ⌘ held,
    /// the default), `"hover"` (on hover alone) or `"off"`.
    pub previews: BTreeMap<String, String>,
    #[serde(flatten)]
    pub extra: crate::settings::Extra,
}
impl PaneSettings {
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }
    /// How previews from `source` open: `"cmd"`, `"hover"` or `"off"`.
    pub fn preview(&self, source: &str) -> &str {
        match self.previews.get(source).map(String::as_str) {
            Some(word @ ("hover" | "off" | "cmd")) => word,
            _ => "cmd",
        }
    }
    pub fn valid(&self) -> bool {
        self.previews.len() <= 64
            && self.extra.len() <= 100
            && self
                .previews
                .iter()
                .all(|(k, v)| k.chars().count() <= 64 && v.chars().count() <= 16)
    }
}

// ---------------------------------------------------------------- search results

/// How the search pane orders its results.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ResultSort {
    /// Title matches first, then the most matches (the engine's order).
    #[default]
    Relevance,
    NameAsc,
    NameDesc,
    ModifiedNew,
    ModifiedOld,
    CreatedNew,
    CreatedOld,
}
impl ResultSort {
    pub const ALL: [ResultSort; 7] = [
        ResultSort::Relevance,
        ResultSort::NameAsc,
        ResultSort::NameDesc,
        ResultSort::ModifiedNew,
        ResultSort::ModifiedOld,
        ResultSort::CreatedNew,
        ResultSort::CreatedOld,
    ];
    pub fn label(self) -> &'static str {
        match self {
            ResultSort::Relevance => "Relevance",
            ResultSort::NameAsc => "File name (A to Z)",
            ResultSort::NameDesc => "File name (Z to A)",
            ResultSort::ModifiedNew => "Modified time (new to old)",
            ResultSort::ModifiedOld => "Modified time (old to new)",
            ResultSort::CreatedNew => "Created time (new to old)",
            ResultSort::CreatedOld => "Created time (old to new)",
        }
    }
    pub fn word(self) -> &'static str {
        match self {
            ResultSort::Relevance => "relevance",
            ResultSort::NameAsc => "name",
            ResultSort::NameDesc => "name-desc",
            ResultSort::ModifiedNew => "modified-new",
            ResultSort::ModifiedOld => "modified-old",
            ResultSort::CreatedNew => "created-new",
            ResultSort::CreatedOld => "created-old",
        }
    }
    pub fn from_word(word: &str) -> Self {
        Self::ALL
            .into_iter()
            .find(|s| s.word() == word)
            .unwrap_or_default()
    }
}

/// What a result is sorted by. Times are milliseconds since 1970; 0 when
/// the system did not say (those sort last either way).
#[derive(Clone, Copy, Debug)]
pub struct ResultKey<'a> {
    /// The engine's position for the result.
    pub rank: usize,
    pub path: &'a str,
    pub modified: i64,
    pub created: i64,
}

fn file_name(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

/// Result positions in `sort` order. Ties fall back to the path, then the rank.
pub fn sort_order(keys: &[ResultKey], sort: ResultSort) -> Vec<usize> {
    let mut order: Vec<usize> = (0..keys.len()).collect();
    let name = |k: &ResultKey| file_name(k.path).to_lowercase();
    // Unknown times (0) go last in both directions.
    let time = |t: i64, newest: bool| -> (bool, i64) {
        if t <= 0 {
            (true, 0)
        } else if newest {
            (false, -t)
        } else {
            (false, t)
        }
    };
    order.sort_by(|&a, &b| {
        let (ka, kb) = (&keys[a], &keys[b]);
        let primary = match sort {
            ResultSort::Relevance => ka.rank.cmp(&kb.rank),
            ResultSort::NameAsc => name(ka).cmp(&name(kb)),
            ResultSort::NameDesc => name(kb).cmp(&name(ka)),
            ResultSort::ModifiedNew => time(ka.modified, true).cmp(&time(kb.modified, true)),
            ResultSort::ModifiedOld => time(ka.modified, false).cmp(&time(kb.modified, false)),
            ResultSort::CreatedNew => time(ka.created, true).cmp(&time(kb.created, true)),
            ResultSort::CreatedOld => time(ka.created, false).cmp(&time(kb.created, false)),
        };
        primary
            .then_with(|| ka.path.cmp(kb.path))
            .then(ka.rank.cmp(&kb.rank))
    });
    order
}

/// How "Copy results" writes the results.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum CopyFormat {
    /// One link per note (wiki or Markdown).
    #[default]
    Links,
    /// One notebook path per note.
    Paths,
    /// A Markdown section per note: a link heading and its matching lines
    /// as quotes.
    Markdown,
}
impl CopyFormat {
    pub const ALL: [CopyFormat; 3] = [CopyFormat::Links, CopyFormat::Paths, CopyFormat::Markdown];
    pub fn label(self) -> &'static str {
        match self {
            CopyFormat::Links => "List of links",
            CopyFormat::Paths => "Plain paths",
            CopyFormat::Markdown => "Markdown with matches",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct CopyOptions {
    /// Start each note with "- ".
    pub bullets: bool,
    /// `[[Title]]` links (else `[Title](path)`).
    pub wiki: bool,
    /// Add the matching lines under each note (links and paths).
    pub lines: bool,
}
impl Default for CopyOptions {
    fn default() -> Self {
        Self {
            bullets: true,
            wiki: true,
            lines: false,
        }
    }
}

/// One result to copy: its title, path and matching lines (line number, text).
#[derive(Clone, Debug)]
pub struct CopyItem<'a> {
    pub title: &'a str,
    pub path: &'a str,
    pub lines: &'a [(usize, String)],
}

fn markdown_destination(path: &str) -> String {
    let mut out = String::with_capacity(path.len());
    for c in path.chars() {
        match c {
            ' ' => out.push_str("%20"),
            '(' => out.push_str("%28"),
            ')' => out.push_str("%29"),
            c => out.push(c),
        }
    }
    out
}

/// The results as text to paste elsewhere.
pub fn copy_results(items: &[CopyItem], format: CopyFormat, options: CopyOptions) -> String {
    let link = |item: &CopyItem| {
        let stem = item.path.strip_suffix(".md").unwrap_or(item.path);
        if options.wiki {
            if file_name(stem).eq_ignore_ascii_case(item.title) || item.title.is_empty() {
                format!("[[{stem}]]")
            } else {
                format!("[[{stem}|{}]]", item.title)
            }
        } else {
            let title = item.title.replace(['[', ']'], "");
            format!("[{title}]({})", markdown_destination(item.path))
        }
    };
    let mut out = String::new();
    for item in items {
        match format {
            CopyFormat::Links | CopyFormat::Paths => {
                if options.bullets {
                    out.push_str("- ");
                }
                if format == CopyFormat::Links {
                    out.push_str(&link(item));
                } else {
                    out.push_str(item.path);
                }
                out.push('\n');
                if options.lines {
                    let indent = if options.bullets { "    - " } else { "    " };
                    for (n, text) in item.lines {
                        out.push_str(&format!("{indent}{n}: {}\n", text.trim()));
                    }
                }
            }
            CopyFormat::Markdown => {
                out.push_str(&format!("## {}\n\n", link(item)));
                for (_, text) in item.lines {
                    out.push_str(&format!("> {}\n", text.trim()));
                }
                if !item.lines.is_empty() {
                    out.push('\n');
                }
            }
        }
    }
    out.trim_end().to_owned() + if out.is_empty() { "" } else { "\n" }
}

/// Keep `query` as the newest history entry: trimmed, once, at most
/// `MAX_HISTORY` kept. Empty and very long queries are not kept.
pub fn push_history(history: &mut Vec<String>, query: &str) -> bool {
    let query = query.trim();
    if query.is_empty() || query.chars().count() > MAX_HISTORY_CHARS {
        return false;
    }
    if history.first().is_some_and(|q| q == query) {
        return false;
    }
    history.retain(|q| q != query);
    history.insert(0, query.to_owned());
    history.truncate(MAX_HISTORY);
    true
}

/// A history read from a session file: only well-formed, bounded entries.
pub fn clean_history(entries: impl IntoIterator<Item = String>) -> Vec<String> {
    let mut out = Vec::new();
    for q in entries {
        let q = q.trim();
        if !q.is_empty()
            && q.chars().count() <= MAX_HISTORY_CHARS
            && !q.contains(['\n', '\r'])
            && !out.iter().any(|o: &String| o == q)
        {
            out.push(q.to_owned());
        }
        if out.len() == MAX_HISTORY {
            break;
        }
    }
    out
}

/// Lines `line - around ..= line + around` (1-based) of `text`, each cut
/// to `max_chars` characters, with their line numbers.
pub fn context_lines(
    text: &str,
    line: usize,
    around: usize,
    max_chars: usize,
) -> Vec<(usize, String)> {
    let first = line.saturating_sub(around).max(1);
    let last = line + around;
    text.lines()
        .enumerate()
        .skip(first - 1)
        .take(last + 1 - first)
        .map(|(i, l)| {
            let mut s: String = l.chars().take(max_chars).collect();
            if l.chars().nth(max_chars).is_some() {
                s.push('…');
            }
            (i + 1, s)
        })
        .collect()
}

/// The query that finds notes inside `folder` (and its subfolders).
pub fn folder_query(folder: &str) -> String {
    let folder = folder.trim_matches('/');
    if folder.is_empty() {
        String::new()
    } else {
        format!("path:\"{folder}/\" ")
    }
}

// ---------------------------------------------------------------- tags

/// How the tags pane orders tags.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum TagSort {
    #[default]
    NameAsc,
    NameDesc,
    CountDesc,
    CountAsc,
}
impl TagSort {
    pub const ALL: [TagSort; 4] = [
        TagSort::NameAsc,
        TagSort::NameDesc,
        TagSort::CountDesc,
        TagSort::CountAsc,
    ];
    pub fn label(self) -> &'static str {
        match self {
            TagSort::NameAsc => "Name (A to Z)",
            TagSort::NameDesc => "Name (Z to A)",
            TagSort::CountDesc => "Most notes first",
            TagSort::CountAsc => "Fewest notes first",
        }
    }
    pub fn word(self) -> &'static str {
        match self {
            TagSort::NameAsc => "name",
            TagSort::NameDesc => "name-desc",
            TagSort::CountDesc => "count-desc",
            TagSort::CountAsc => "count",
        }
    }
    pub fn from_word(word: &str) -> Self {
        Self::ALL
            .into_iter()
            .find(|s| s.word() == word)
            .unwrap_or_default()
    }
}

/// The tags to list, as (position in `index`, indent depth). Nested: each
/// tag under its parent, siblings in `sort` order. Flat: every tag written
/// in a note, by its full name, depth 0.
pub fn order_tags(index: &[TagCount], sort: TagSort, nested: bool) -> Vec<(usize, usize)> {
    let cmp = |a: &TagCount, b: &TagCount| {
        let name = |t: &TagCount| t.tag.to_lowercase();
        let by_name = || name(a).cmp(&name(b));
        match sort {
            TagSort::NameAsc => by_name(),
            TagSort::NameDesc => by_name().reverse(),
            TagSort::CountDesc => b.notes.len().cmp(&a.notes.len()).then_with(by_name),
            TagSort::CountAsc => a.notes.len().cmp(&b.notes.len()).then_with(by_name),
        }
    };
    if !nested {
        let mut flat: Vec<usize> = (0..index.len())
            .filter(|&i| !index[i].direct.is_empty())
            .collect();
        flat.sort_by(|&a, &b| cmp(&index[a], &index[b]));
        return flat.into_iter().map(|i| (i, 0)).collect();
    }
    // Children of each tag (the index lists a parent before its children).
    let mut children: Vec<Vec<usize>> = vec![Vec::new(); index.len()];
    let mut roots = Vec::new();
    let mut stack: Vec<usize> = Vec::new();
    for (i, t) in index.iter().enumerate() {
        while let Some(&top) = stack.last() {
            if index[top].depth < t.depth {
                break;
            }
            stack.pop();
        }
        match stack.last() {
            Some(&parent) => children[parent].push(i),
            None => roots.push(i),
        }
        stack.push(i);
    }
    let mut out = Vec::with_capacity(index.len());
    fn walk(
        at: &[usize],
        depth: usize,
        index: &[TagCount],
        children: &[Vec<usize>],
        cmp: &dyn Fn(&TagCount, &TagCount) -> std::cmp::Ordering,
        out: &mut Vec<(usize, usize)>,
    ) {
        let mut sorted = at.to_vec();
        sorted.sort_by(|&a, &b| cmp(&index[a], &index[b]));
        for i in sorted {
            out.push((i, depth));
            walk(&children[i], depth + 1, index, children, cmp, out);
        }
    }
    walk(&roots, 0, index, &children, &cmp, &mut out);
    out
}

// ---------------------------------------------------------------- outgoing mentions

/// A note that `note_id` names in its prose without linking to it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OutgoingMention {
    pub target_id: String,
    /// Byte ranges of the mentions in the source text.
    pub ranges: Vec<Range<usize>>,
    /// The line around the first mention.
    pub excerpt: String,
}

fn fold_word(s: &str) -> String {
    s.chars().flat_map(char::to_lowercase).collect()
}

/// Notes whose title (or file name) appears in `note_id`'s prose as whole
/// words while the note does not link to them, at most `limit`, in the
/// order they first appear. Each candidate is checked only when its first
/// word occurs in the note, so the cost grows with the notebook's size by
/// one lookup per note.
pub fn unlinked_outgoing(s: &Snapshot, note_id: &str, limit: usize) -> Vec<OutgoingMention> {
    let Ok(source) = s.note(note_id) else {
        return Vec::new();
    };
    let words: HashSet<String> = source
        .text
        .split(|c: char| !(c.is_alphanumeric() || c == '_'))
        .filter(|w| !w.is_empty())
        .map(fold_word)
        .collect();
    let linked: HashSet<&str> = s
        .neighbors(note_id, false)
        .unwrap_or_default()
        .into_iter()
        .filter_map(|c| c.target_id.as_deref())
        .collect();
    let first_word = |name: &str| {
        name.split(|c: char| !(c.is_alphanumeric() || c == '_'))
            .find(|w| !w.is_empty())
            .map(fold_word)
    };
    let mut found = Vec::new();
    for target in &s.notes {
        if target.id == note_id || linked.contains(target.id.as_str()) {
            continue;
        }
        let stem = std::path::Path::new(&target.path)
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or_default();
        let mut names = vec![target.title.as_str()];
        if !stem.eq_ignore_ascii_case(&target.title) {
            names.push(stem);
        }
        let mut ranges: Vec<Range<usize>> = Vec::new();
        for name in names {
            if first_word(name).is_some_and(|w| words.contains(&w)) {
                ranges.extend(crate::mentions::mentions_in(&source.text, name));
            }
        }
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
        found.push(OutgoingMention {
            target_id: target.id.clone(),
            ranges,
            excerpt: source.text[line_start..line_end]
                .trim()
                .chars()
                .take(240)
                .collect(),
        });
    }
    found.sort_by_key(|m| m.ranges[0].start);
    found.truncate(limit);
    found
}

// ---------------------------------------------------------------- graph timelapse

/// The order a timelapse shows notes: oldest created first (unknown times
/// last), ties by path. `created` is in milliseconds since 1970, 0 unknown.
pub fn creation_order(items: &[(&str, i64)]) -> Vec<usize> {
    let mut order: Vec<usize> = (0..items.len()).collect();
    order.sort_by(|&a, &b| {
        let key = |i: usize| {
            let (path, t) = items[i];
            (t <= 0, t, path)
        };
        key(a).cmp(&key(b))
    });
    order
}

/// How many notes a timelapse of `total` notes lasting `seconds` shows
/// `elapsed` seconds in (at least one once it starts, all at the end).
pub fn shown_at(elapsed: f64, total: usize, seconds: f64) -> usize {
    if total == 0 {
        return 0;
    }
    if elapsed >= seconds || seconds <= 0.0 {
        return total;
    }
    let share = (elapsed.max(0.0) / seconds).clamp(0.0, 1.0);
    ((share * total as f64).ceil() as usize).clamp(1, total)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::graph::Note;

    fn key(rank: usize, path: &str, modified: i64, created: i64) -> (usize, String, i64, i64) {
        (rank, path.to_owned(), modified, created)
    }

    #[test]
    fn results_sort_by_name_times_and_relevance() {
        let rows = [
            key(0, "b/Zeta.md", 300, 10),
            key(1, "Alpha.md", 100, 30),
            key(2, "c/beta.md", 0, 20),
            key(3, "Gamma.md", 200, 0),
        ];
        let keys: Vec<ResultKey> = rows
            .iter()
            .map(|(rank, path, m, c)| ResultKey {
                rank: *rank,
                path,
                modified: *m,
                created: *c,
            })
            .collect();
        let paths = |sort| -> Vec<&str> {
            sort_order(&keys, sort)
                .into_iter()
                .map(|i| keys[i].path)
                .collect()
        };
        assert_eq!(
            paths(ResultSort::Relevance),
            ["b/Zeta.md", "Alpha.md", "c/beta.md", "Gamma.md"]
        );
        // By file name, not folder, and without regard to case.
        assert_eq!(
            paths(ResultSort::NameAsc),
            ["Alpha.md", "c/beta.md", "Gamma.md", "b/Zeta.md"]
        );
        assert_eq!(
            paths(ResultSort::NameDesc),
            ["b/Zeta.md", "Gamma.md", "c/beta.md", "Alpha.md"]
        );
        // Unknown times last, both ways.
        assert_eq!(
            paths(ResultSort::ModifiedNew),
            ["b/Zeta.md", "Gamma.md", "Alpha.md", "c/beta.md"]
        );
        assert_eq!(
            paths(ResultSort::ModifiedOld),
            ["Alpha.md", "Gamma.md", "b/Zeta.md", "c/beta.md"]
        );
        assert_eq!(
            paths(ResultSort::CreatedNew),
            ["Alpha.md", "c/beta.md", "b/Zeta.md", "Gamma.md"]
        );
        assert_eq!(
            paths(ResultSort::CreatedOld),
            ["b/Zeta.md", "c/beta.md", "Alpha.md", "Gamma.md"]
        );
        for sort in ResultSort::ALL {
            assert_eq!(ResultSort::from_word(sort.word()), sort);
        }
        assert_eq!(ResultSort::from_word("newer"), ResultSort::Relevance);
    }

    #[test]
    fn results_copy_as_links_paths_or_markdown() {
        let lines = vec![
            (3, "  the plan works ".to_owned()),
            (9, "plan B".to_owned()),
        ];
        let none = vec![];
        let items = [
            CopyItem {
                title: "Plan",
                path: "Work/Plan.md",
                lines: &lines,
            },
            CopyItem {
                title: "Other title",
                path: "Notes (old).md",
                lines: &none,
            },
        ];
        let o = CopyOptions::default();
        assert_eq!(
            copy_results(&items, CopyFormat::Links, o),
            "- [[Work/Plan]]\n- [[Notes (old)|Other title]]\n"
        );
        assert_eq!(
            copy_results(
                &items,
                CopyFormat::Links,
                CopyOptions {
                    wiki: false,
                    bullets: false,
                    lines: true
                }
            ),
            "[Plan](Work/Plan.md)\n    3: the plan works\n    9: plan B\n[Other title](Notes%20%28old%29.md)\n"
        );
        assert_eq!(
            copy_results(&items, CopyFormat::Paths, CopyOptions { lines: true, ..o }),
            "- Work/Plan.md\n    - 3: the plan works\n    - 9: plan B\n- Notes (old).md\n"
        );
        assert_eq!(
            copy_results(&items, CopyFormat::Markdown, o),
            "## [[Work/Plan]]\n\n> the plan works\n> plan B\n\n## [[Notes (old)|Other title]]\n"
        );
        assert_eq!(copy_results(&[], CopyFormat::Links, o), "");
    }

    #[test]
    fn history_keeps_the_last_twenty_distinct_queries() {
        let mut h = Vec::new();
        assert!(!push_history(&mut h, "   "));
        assert!(!push_history(&mut h, &"x".repeat(MAX_HISTORY_CHARS + 1)));
        for i in 0..25 {
            assert!(push_history(&mut h, &format!("query {i}")));
        }
        assert_eq!(h.len(), MAX_HISTORY);
        assert_eq!(h[0], "query 24");
        assert_eq!(h[MAX_HISTORY - 1], "query 5");
        // Again moves it to the front, once.
        assert!(push_history(&mut h, " query 10 "));
        assert_eq!(h[0], "query 10");
        assert_eq!(h.iter().filter(|q| *q == "query 10").count(), 1);
        assert!(!push_history(&mut h, "query 10"));
        let cleaned = clean_history(
            ["a", " a ", "", "b\nc", "d"]
                .into_iter()
                .map(String::from)
                .chain((0..40).map(|i| format!("q{i}"))),
        );
        assert_eq!(&cleaned[..2], ["a", "d"]);
        assert_eq!(cleaned.len(), MAX_HISTORY);
    }

    #[test]
    fn context_lines_surround_the_match() {
        let text = "one\ntwo\nthree\nfour\nfive";
        assert_eq!(
            context_lines(text, 3, 1, 80),
            [(2, "two".into()), (3, "three".into()), (4, "four".into())]
        );
        assert_eq!(
            context_lines(text, 1, 2, 3),
            [(1, "one".into()), (2, "two".into()), (3, "thr…".into())]
        );
        assert_eq!(context_lines(text, 5, 2, 80).len(), 3);
        assert_eq!(folder_query("Work/Projects/"), "path:\"Work/Projects/\" ");
        assert_eq!(folder_query(""), "");
    }

    #[test]
    fn tags_sort_by_name_or_count_nested_or_flat() {
        let index = crate::tags::index([
            "#research #writing",
            "#research/methods #ideas",
            "#research/sources",
            "#writing #ideas",
            "#ideas",
        ]);
        let names = |order: Vec<(usize, usize)>| -> Vec<String> {
            order
                .into_iter()
                .map(|(i, d)| format!("{}{}", "  ".repeat(d), index[i].tag))
                .collect()
        };
        assert_eq!(
            names(order_tags(&index, TagSort::NameAsc, true)),
            [
                "ideas",
                "research",
                "  research/methods",
                "  research/sources",
                "writing"
            ]
        );
        // research has 3 notes, ideas 3, writing 2: ties by name.
        assert_eq!(
            names(order_tags(&index, TagSort::CountDesc, true)),
            [
                "ideas",
                "research",
                "  research/methods",
                "  research/sources",
                "writing"
            ]
        );
        assert_eq!(
            names(order_tags(&index, TagSort::CountAsc, true)),
            [
                "writing",
                "ideas",
                "research",
                "  research/methods",
                "  research/sources"
            ]
        );
        assert_eq!(
            names(order_tags(&index, TagSort::NameDesc, false)),
            [
                "writing",
                "research/sources",
                "research/methods",
                "research",
                "ideas"
            ]
        );
        // Flat lists only tags written in notes: an implied parent is left out.
        let only_nested = crate::tags::index(["#a/b"]);
        assert_eq!(order_tags(&only_nested, TagSort::NameAsc, false).len(), 1);
        assert_eq!(order_tags(&only_nested, TagSort::NameAsc, true).len(), 2);
        for sort in TagSort::ALL {
            assert_eq!(TagSort::from_word(sort.word()), sort);
        }
    }

    #[test]
    fn unlinked_outgoing_mentions_are_named_but_not_linked() {
        let s = Snapshot::new(vec![
            Note::new(
                "src".into(),
                "Source.md".into(),
                "# Source\n\nThe Idea garden grows. See [[Linked note]]; the linked note is linked. A Methods chapter.\n`Idea garden` in code.".into(),
            ),
            Note::new("g".into(), "Garden.md".into(), "# Idea garden\n".into()),
            Note::new("l".into(), "Linked note.md".into(), "# Linked note\n".into()),
            Note::new("m".into(), "Methods.md".into(), "# Methods\n".into()),
            Note::new("x".into(), "Other.md".into(), "# Unrelated words\n".into()),
        ]);
        let found = unlinked_outgoing(&s, "src", 10);
        let ids: Vec<_> = found.iter().map(|m| m.target_id.as_str()).collect();
        assert_eq!(ids, ["g", "m"]);
        assert_eq!(found[0].ranges.len(), 1, "the mention in code is skipped");
        let text = &s.note("src").unwrap().text;
        assert_eq!(&text[found[0].ranges[0].clone()], "Idea garden");
        // Linking goes through the verified mention link.
        let linked =
            crate::mentions::link_mention(&s, "src", "g", found[0].ranges[0].clone()).unwrap();
        assert!(linked.contains("The [[Idea garden]] grows"), "{linked}");
        assert_eq!(unlinked_outgoing(&s, "src", 1).len(), 1);
        assert!(unlinked_outgoing(&s, "missing", 5).is_empty());
    }

    #[test]
    fn timelapse_shows_notes_oldest_first() {
        let items = [("c.md", 300), ("a.md", 0), ("b.md", 100), ("d.md", 100)];
        assert_eq!(creation_order(&items), [2, 3, 0, 1]);
        assert_eq!(shown_at(0.0, 10, 5.0), 1);
        assert_eq!(shown_at(2.5, 10, 5.0), 5);
        assert_eq!(shown_at(9.0, 10, 5.0), 10);
        assert_eq!(shown_at(1.0, 0, 5.0), 0);
        for k in PaneKind::ALL {
            assert_eq!(PaneKind::from_word(k.word()), Some(k));
        }
    }
}
