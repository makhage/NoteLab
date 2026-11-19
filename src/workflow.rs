//! Workflow slice: the pure parts of templates, unique notes, the note
//! composer, file recovery, the command palette and table sharing. The app
//! (`desktop_workflow.rs`) calls these; they read and return text only.
use crate::date_format;
use crate::dates::Date;
use std::collections::{BTreeMap, HashSet};

// ---------------------------------------------------------------- templates

/// Placeholders a template may hold, filled in this order: `{{title}}`,
/// `{{date}}`, `{{time}}`, and `{{date:PATTERN}}` / `{{time:PATTERN}}`
/// with any `date_format` pattern. A placeholder whose pattern is too long
/// stays as written.
pub fn fill_template(
    template: &str,
    title: &str,
    date: Date,
    time: (u32, u32),
    date_pattern: &str,
    time_pattern: &str,
) -> String {
    let mut out = String::with_capacity(template.len());
    let mut rest = template;
    while let Some(at) = rest.find("{{") {
        out.push_str(&rest[..at]);
        let after = &rest[at + 2..];
        let Some(end) = after.find("}}") else {
            out.push_str(&rest[at..]);
            return out;
        };
        let inner = &after[..end];
        let filled = match inner.trim() {
            "title" => Some(title.to_owned()),
            "date" => Some(date_format::format(date_pattern, date, time)),
            "time" => Some(date_format::format(time_pattern, date, time)),
            other => other
                .strip_prefix("date:")
                .or_else(|| other.strip_prefix("time:"))
                .filter(|p| date_format::check_length(p.trim()).is_ok() && !p.trim().is_empty())
                .map(|p| date_format::format(p.trim(), date, time)),
        };
        match filled {
            Some(text) => out.push_str(&text),
            None => out.push_str(&rest[at..at + 2 + end + 2]),
        }
        rest = &after[end + 2..];
    }
    out.push_str(rest);
    out
}

/// A template's front matter (its YAML lines) and its body.
pub fn split_front_matter(text: &str) -> (Option<&str>, &str) {
    match crate::tags::front_matter(text) {
        Some((yaml, end)) => (Some(yaml), &text[end..]),
        None => (None, text),
    }
}

/// The top-level keys of a YAML block and each key's lines (the key line
/// plus the indented or list lines under it), as written.
pub fn yaml_entries(yaml: &str) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    for line in yaml.split_inclusive('\n') {
        let top = !line.starts_with([' ', '\t', '-']) && !line.trim().is_empty();
        match line
            .split_once(':')
            .filter(|_| top && !line.trim_start().starts_with('#'))
        {
            Some((key, _)) => out.push((key.trim().to_owned(), line.to_owned())),
            None => {
                if let Some(last) = out.last_mut() {
                    if line.starts_with([' ', '\t', '-']) {
                        last.1.push_str(line);
                    }
                }
            }
        }
    }
    out
}

/// `note` with the template's properties merged into its front matter: the
/// note's own values stay, keys it lacks are added (as the template wrote
/// them) at the end of its properties, or as new front matter at the top.
/// Returns the text, where the added bytes start, and how many there are.
pub fn merge_properties(note: &str, template_yaml: &str) -> (String, usize, usize) {
    let wanted = yaml_entries(template_yaml);
    if wanted.is_empty() {
        return (note.to_owned(), 0, 0);
    }
    match crate::tags::front_matter(note) {
        Some((yaml, _)) => {
            let have: HashSet<String> = yaml_entries(yaml)
                .into_iter()
                .map(|(k, _)| k.to_lowercase())
                .collect();
            let mut added = String::new();
            for (key, lines) in wanted {
                if !have.contains(&key.to_lowercase()) {
                    added.push_str(&lines);
                    if !added.ends_with('\n') {
                        added.push('\n');
                    }
                }
            }
            let start = yaml.as_ptr() as usize - note.as_ptr() as usize;
            let at = start + yaml.len();
            let mut out = String::with_capacity(note.len() + added.len());
            out.push_str(&note[..at]);
            // A block that does not end its last line gets one first.
            let mut lead = 0;
            if !yaml.is_empty() && !yaml.ends_with('\n') && !added.is_empty() {
                out.push('\n');
                lead = 1;
            }
            out.push_str(&added);
            out.push_str(&note[at..]);
            (out, at, added.len() + lead)
        }
        None => {
            let mut block = String::from("---\n");
            for (_, lines) in wanted {
                block.push_str(&lines);
                if !block.ends_with('\n') {
                    block.push('\n');
                }
            }
            block.push_str("---\n");
            let len = block.len();
            (format!("{block}{note}"), 0, len)
        }
    }
}

// ---------------------------------------------------------------- unique notes

/// A unique note's name from the prefix pattern (characters a file name
/// cannot hold become `-`).
pub fn unique_stem(pattern: &str, date: Date, time: (u32, u32)) -> String {
    let pattern = if pattern.trim().is_empty() || date_format::check_length(pattern).is_err() {
        "YYYYMMDDHHmm"
    } else {
        pattern
    };
    let raw = date_format::format(pattern, date, time);
    let cleaned: String = raw
        .chars()
        .map(|c| match c {
            '/' | '\\' | ':' | '[' | ']' | '#' | '|' | '^' | '*' | '?' | '"' | '<' | '>' => '-',
            c if c.is_control() => '-',
            c => c,
        })
        .collect();
    let cleaned = cleaned.trim().trim_start_matches('.').trim().to_owned();
    if cleaned.is_empty() {
        "Unique note".into()
    } else {
        cleaned
    }
}

/// The first free path for a unique note: `folder/stem.md`, then
/// `stem-2.md`, `stem-3.md`, … (paths compared without letter case).
pub fn unique_path(folder: &str, stem: &str, taken: &HashSet<String>) -> String {
    let folder = folder.trim_matches('/');
    let at = |name: String| {
        if folder.is_empty() {
            name
        } else {
            format!("{folder}/{name}")
        }
    };
    std::iter::once(at(format!("{stem}.md")))
        .chain((2..10_000).map(|n| at(format!("{stem}-{n}.md"))))
        .find(|p| !taken.contains(&p.to_lowercase()))
        .unwrap_or_else(|| at(format!("{stem}-{}.md", uuid::Uuid::new_v4().simple())))
}

// ---------------------------------------------------------------- composer

/// A heading's section in a note: the heading line through the line before
/// the next heading of the same or a higher level (or the end).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Section {
    pub level: u8,
    pub title: String,
    /// Byte range of the whole section, heading line included.
    pub range: std::ops::Range<usize>,
    /// Where the text under the heading starts.
    pub body: usize,
}

/// ATX headings outside front matter and fenced code: (level, title, line range).
fn headings(text: &str) -> Vec<(u8, String, std::ops::Range<usize>)> {
    let start = crate::tags::front_matter(text).map_or(0, |(_, end)| end);
    let mut out = Vec::new();
    let mut fence: Option<&str> = None;
    let mut at = start;
    for line in text[start..].split_inclusive('\n') {
        let trimmed = line.trim_start();
        let indent = line.len() - trimmed.len();
        if indent < 4 {
            for marker in ["```", "~~~"] {
                if trimmed.starts_with(marker) {
                    match fence {
                        Some(open) if open == marker => fence = None,
                        None => fence = Some(marker),
                        _ => {}
                    }
                }
            }
        }
        if fence.is_none() && indent < 4 && trimmed.starts_with('#') {
            let level = trimmed.chars().take_while(|c| *c == '#').count();
            let rest = &trimmed[level..];
            if (1..=6).contains(&level) && (rest.starts_with([' ', '\t']) || rest.trim().is_empty())
            {
                let title = rest.trim().trim_end_matches('#').trim().to_owned();
                out.push((level as u8, title, at..at + line.len()));
            }
        }
        at += line.len();
    }
    out
}

fn section_at(text: &str, list: &[(u8, String, std::ops::Range<usize>)], k: usize) -> Section {
    let (level, title, line) = &list[k];
    let end = list[k + 1..]
        .iter()
        .find(|(l, _, _)| l <= level)
        .map_or(text.len(), |(_, _, r)| r.start);
    Section {
        level: *level,
        title: title.clone(),
        range: line.start..end,
        body: line.end,
    }
}

/// The section of the heading at or before byte `caret`.
pub fn heading_section(text: &str, caret: usize) -> Option<Section> {
    let list = headings(text);
    let k = list.iter().rposition(|(_, _, r)| r.start <= caret)?;
    Some(section_at(text, &list, k))
}

/// The section of the first heading called `title` (letter case ignored;
/// a leading `#` in `title` is allowed).
pub fn section_named(text: &str, title: &str) -> Option<Section> {
    let want = title.trim().trim_start_matches('#').trim().to_lowercase();
    let list = headings(text);
    let k = list.iter().position(|(_, t, _)| t.to_lowercase() == want)?;
    Some(section_at(text, &list, k))
}

/// Every heading's title, in order (for choosing a canvas card's heading).
pub fn heading_titles(text: &str, max: usize) -> Vec<String> {
    headings(text)
        .into_iter()
        .map(|(_, t, _)| t)
        .filter(|t| !t.is_empty())
        .take(max)
        .collect()
}

/// A note name from a heading title: characters links cannot hold are
/// dropped, at most 80 characters.
pub fn note_name(title: &str) -> String {
    let name: String = title
        .chars()
        .filter(|c| {
            !matches!(
                c,
                '/' | '\\' | ':' | '[' | ']' | '#' | '|' | '^' | '*' | '?'
            )
        })
        .take(80)
        .collect();
    let name = name.trim().trim_start_matches('.').trim().to_owned();
    if name.is_empty() {
        "Extracted".into()
    } else {
        name
    }
}

/// What extracted text leaves behind: a link, an embed or nothing.
pub fn leave_behind(after_extract: &str, target: &str) -> String {
    match after_extract {
        "embed" => format!("![[{target}]]"),
        "none" => String::new(),
        _ => format!("[[{target}]]"),
    }
}

// ---------------------------------------------------------------- recovery

/// How long saved copies are kept, and how far apart.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Retention {
    pub interval_minutes: u32,
    pub keep_days: u32,
}
impl Retention {
    pub fn active(&self) -> bool {
        self.interval_minutes > 0 || self.keep_days > 0
    }
}

/// Which saved copies to remove: `copies` are (note id, seconds kept).
/// Each note keeps its newest copy; older copies go when they are past
/// `keep_days`, or closer than `interval_minutes` to the next copy kept
/// after them.
pub fn plan_prune(copies: &[(String, u64)], policy: Retention, now: u64) -> Vec<usize> {
    if !policy.active() {
        return Vec::new();
    }
    let mut by_note: BTreeMap<&str, Vec<usize>> = BTreeMap::new();
    for (i, (id, _)) in copies.iter().enumerate() {
        by_note.entry(id.as_str()).or_default().push(i);
    }
    let interval = u64::from(policy.interval_minutes) * 60;
    let oldest =
        (policy.keep_days > 0).then(|| now.saturating_sub(u64::from(policy.keep_days) * 86_400));
    let mut out = Vec::new();
    for (_, mut list) in by_note {
        // Newest first.
        list.sort_by(|a, b| copies[*b].1.cmp(&copies[*a].1).then(b.cmp(a)));
        let mut kept_at = copies[list[0]].1;
        for &i in &list[1..] {
            let t = copies[i].1;
            let expired = oldest.is_some_and(|o| t < o);
            let crowded = interval > 0 && kept_at.saturating_sub(t) < interval;
            if expired || crowded {
                out.push(i);
            } else {
                kept_at = t;
            }
        }
    }
    out.sort_unstable();
    out
}

// ---------------------------------------------------------------- palette

/// Recently run commands kept for the session, at most.
pub const MAX_RECENT: usize = 8;

/// The order to show palette entries in: pinned ones (in pinned order),
/// then recent ones (latest first), then the rest as listed.
pub fn palette_order(ids: &[String], pinned: &[String], recent: &[String]) -> Vec<usize> {
    let mut out = Vec::with_capacity(ids.len());
    let mut used = vec![false; ids.len()];
    for want in pinned.iter().chain(recent) {
        if let Some(i) = ids.iter().position(|id| id == want) {
            if !used[i] {
                used[i] = true;
                out.push(i);
            }
        }
    }
    out.extend((0..ids.len()).filter(|&i| !used[i]));
    out
}

/// `recent` with `id` put first (once), at most `MAX_RECENT` long.
pub fn note_recent(recent: &mut Vec<String>, id: &str) {
    recent.retain(|r| r != id);
    recent.insert(0, id.to_owned());
    recent.truncate(MAX_RECENT);
}

// ---------------------------------------------------------------- sharing

fn cell_text(s: &str) -> String {
    s.replace(['\r', '\n'], " ")
}

/// Comma-separated values (RFC 4180 quoting), one line per row.
pub fn to_csv(header: &[String], rows: &[Vec<String>]) -> String {
    let field = |s: &str| {
        if s.contains([',', '"', '\n', '\r']) || s.starts_with(' ') || s.ends_with(' ') {
            format!("\"{}\"", s.replace('"', "\"\""))
        } else {
            s.to_owned()
        }
    };
    let mut out = String::new();
    for row in std::iter::once(header).chain(rows.iter().map(Vec::as_slice)) {
        let line: Vec<String> = row.iter().map(|c| field(c)).collect();
        out.push_str(&line.join(","));
        out.push_str("\r\n");
    }
    out
}

/// Tab-separated text (tabs and line breaks in cells become spaces).
pub fn to_tsv(header: &[String], rows: &[Vec<String>]) -> String {
    let mut out = String::new();
    for row in std::iter::once(header).chain(rows.iter().map(Vec::as_slice)) {
        let line: Vec<String> = row
            .iter()
            .map(|c| cell_text(c).replace('\t', " "))
            .collect();
        out.push_str(&line.join("\t"));
        out.push('\n');
    }
    out
}

/// A Markdown table (pipes in cells are escaped).
pub fn to_markdown_table(header: &[String], rows: &[Vec<String>]) -> String {
    let cell = |s: &str| {
        let t = cell_text(s).replace('|', "\\|");
        if t.trim().is_empty() {
            " ".to_owned()
        } else {
            t
        }
    };
    let line = |row: &[String]| {
        let cells: Vec<String> = row.iter().map(|c| cell(c)).collect();
        format!("| {} |\n", cells.join(" | "))
    };
    let mut out = line(header);
    out.push_str(&format!(
        "|{}\n",
        header.iter().map(|_| " --- |").collect::<String>()
    ));
    for row in rows {
        out.push_str(&line(row));
    }
    out
}

// ---------------------------------------------------------------- base embeds

/// A `![[x.base]]` embed's file and view (`x.base#View`), when it is one.
pub fn base_embed(destination: &str) -> Option<(String, Option<String>)> {
    let (path, view) = match destination.split_once('#') {
        Some((p, v)) => (p, Some(v.trim().to_owned()).filter(|v| !v.is_empty())),
        None => (destination, None),
    };
    let path = path.split('|').next().unwrap_or(path).trim();
    path.to_lowercase()
        .ends_with(".base")
        .then(|| (path.trim_start_matches('/').to_owned(), view))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(s: &str) -> Date {
        Date::parse(s).unwrap()
    }

    #[test]
    fn templates_fill_date_and_time_patterns() {
        let date = d("2027-03-01");
        let filled = fill_template(
            "# {{title}}\n{{date}} {{time}} · {{date:YYYY}} · {{date:dddd D MMMM}} · {{time:h:mm A}} · {{ date:[Week of] MM/DD }} · {{other}} · {{date:}}",
            "Plan",
            date,
            (14, 5),
            "YYYY-MM-DD",
            "HH:mm",
        );
        assert_eq!(
            filled,
            "# Plan\n2027-03-01 14:05 · 2027 · Monday 1 March · 2:05 PM · Week of 03/01 · {{other}} · {{date:}}"
        );
        // An unclosed placeholder stays as written.
        assert_eq!(
            fill_template("a {{date", "t", date, (0, 0), "YYYY", "HH"),
            "a {{date"
        );
        let long = format!("{{{{date:{}}}}}", "Y".repeat(100));
        assert_eq!(fill_template(&long, "t", date, (0, 0), "YYYY", "HH"), long);
    }

    #[test]
    fn template_properties_merge_keeps_the_notes_values_and_adds_missing_keys() {
        let note = "---\nstatus: draft\ntags:\n  - mine\n---\n# Note\n\nBody\n";
        let template =
            "status: template\ntype: meeting\nattendees:\n  - Ana\n  - Bo\n# a comment\n";
        let (merged, at, len) = merge_properties(note, template);
        assert_eq!(
            merged,
            "---\nstatus: draft\ntags:\n  - mine\ntype: meeting\nattendees:\n  - Ana\n  - Bo\n---\n# Note\n\nBody\n"
        );
        assert_eq!(
            &merged[at..at + len],
            "type: meeting\nattendees:\n  - Ana\n  - Bo\n"
        );
        // Without front matter, the template's becomes the note's.
        let (merged, at, len) = merge_properties("# Bare\n", "type: meeting\n");
        assert_eq!(merged, "---\ntype: meeting\n---\n# Bare\n");
        assert_eq!((at, len), (0, 22));
        // Nothing to add: unchanged.
        let (same, _, len) = merge_properties(note, "status: x\n");
        assert_eq!((same.as_str(), len), (note, 0));
        let (yaml, body) = split_front_matter("---\na: 1\n---\nText");
        assert_eq!((yaml, body), (Some("a: 1\n"), "Text"));
    }

    #[test]
    fn unique_note_prefixes_and_free_paths() {
        let date = d("2027-03-01");
        assert_eq!(unique_stem("YYYYMMDDHHmm", date, (9, 7)), "202703010907");
        assert_eq!(
            unique_stem("YYYY-MM-DD HH:mm", date, (9, 7)),
            "2027-03-01 09-07"
        );
        assert_eq!(unique_stem("", date, (9, 7)), "202703010907");
        assert_eq!(
            unique_stem("[Zettel] YYMMDD", date, (9, 7)),
            "Zettel 270301"
        );
        let taken: HashSet<String> = [
            "inbox/202703010907.md".to_owned(),
            "inbox/202703010907-2.md".to_owned(),
        ]
        .into_iter()
        .collect();
        assert_eq!(
            unique_path("Inbox/", "202703010907", &taken),
            "Inbox/202703010907-3.md"
        );
        assert_eq!(unique_path("", "x", &taken), "x.md");
    }

    #[test]
    fn heading_sections_end_at_the_next_heading_of_their_level() {
        let text = "---\ntitle: x\n---\n# Top\n\nIntro\n\n## Plan\n\nStep one\n\n### Detail\n\nMore\n\n```\n## not a heading\n```\n\n## Next\n\nLast\n";
        let at = text.find("Step one").unwrap();
        let s = heading_section(text, at).unwrap();
        assert_eq!((s.level, s.title.as_str()), (2, "Plan"));
        let body = &text[s.range.clone()];
        assert!(
            body.starts_with("## Plan\n") && body.ends_with("```\n\n"),
            "{body:?}"
        );
        assert!(body.contains("### Detail") && body.contains("## not a heading"));
        assert_eq!(&text[s.body..s.body + 1], "\n");
        let named = section_named(text, "#next").unwrap();
        assert_eq!(&text[named.range], "## Next\n\nLast\n");
        assert!(heading_section("No headings", 3).is_none());
        assert_eq!(heading_titles(text, 10), ["Top", "Plan", "Detail", "Next"]);
        assert_eq!(note_name("Plan: phase 1/2"), "Plan phase 12");
        assert_eq!(leave_behind("embed", "Plan"), "![[Plan]]");
        assert_eq!(leave_behind("none", "Plan"), "");
        assert_eq!(leave_behind("link", "Plan"), "[[Plan]]");
    }

    #[test]
    fn recovery_retention_keeps_each_notes_newest_and_thins_by_interval() {
        let day = 86_400;
        let now = 100 * day;
        let copies: Vec<(String, u64)> = vec![
            ("a".into(), now - 60),       // 0 newest a
            ("a".into(), now - 120),      // 1 within 5 min of 0
            ("a".into(), now - 900),      // 2 kept (15 min)
            ("a".into(), now - 10 * day), // 3 expired
            ("b".into(), now - 30 * day), // 4 b's only copy: kept
            ("b".into(), now - 31 * day), // 5 expired
        ];
        let keep_all = Retention::default();
        assert!(plan_prune(&copies, keep_all, now).is_empty());
        let policy = Retention {
            interval_minutes: 5,
            keep_days: 7,
        };
        assert_eq!(plan_prune(&copies, policy, now), [1, 3, 5]);
        let only_days = Retention {
            interval_minutes: 0,
            keep_days: 7,
        };
        assert_eq!(plan_prune(&copies, only_days, now), [3, 5]);
    }

    #[test]
    fn pinned_then_recent_then_the_rest() {
        let ids: Vec<String> = ["Search", "NewNote", "Save", "Graph", "Read"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        let pinned = vec!["Graph".to_owned(), "Gone".to_owned(), "Search".to_owned()];
        let mut recent = Vec::new();
        note_recent(&mut recent, "Save");
        note_recent(&mut recent, "Graph");
        note_recent(&mut recent, "Read");
        assert_eq!(recent, ["Read", "Graph", "Save"]);
        assert_eq!(palette_order(&ids, &pinned, &recent), [3, 0, 4, 2, 1]);
        assert_eq!(palette_order(&ids, &[], &[]), [0, 1, 2, 3, 4]);
        for k in 0..20 {
            note_recent(&mut recent, &format!("c{k}"));
        }
        assert_eq!(recent.len(), MAX_RECENT);
    }

    #[test]
    fn tables_copy_as_csv_tsv_and_markdown() {
        let header = vec!["Note".to_owned(), "status".to_owned()];
        let rows = vec![
            vec!["Alpha".to_owned(), "open, soon".to_owned()],
            vec!["Say \"hi\"".to_owned(), "a|b\nc".to_owned()],
            vec!["Empty".to_owned(), String::new()],
        ];
        assert_eq!(
            to_csv(&header, &rows),
            "Note,status\r\nAlpha,\"open, soon\"\r\n\"Say \"\"hi\"\"\",\"a|b\nc\"\r\nEmpty,\r\n"
        );
        assert_eq!(
            to_tsv(&header, &rows),
            "Note\tstatus\nAlpha\topen, soon\nSay \"hi\"\ta|b c\nEmpty\t\n"
        );
        assert_eq!(
            to_markdown_table(&header, &rows),
            "| Note | status |\n| --- | --- |\n| Alpha | open, soon |\n| Say \"hi\" | a\\|b c |\n| Empty |   |\n"
        );
    }

    #[test]
    fn base_embeds_name_a_base_file_and_view() {
        assert_eq!(
            base_embed("Projects.base"),
            Some(("Projects.base".into(), None))
        );
        assert_eq!(
            base_embed("Work/Tasks.base#Open"),
            Some(("Work/Tasks.base".into(), Some("Open".into())))
        );
        assert_eq!(base_embed("Plan"), None);
        assert_eq!(base_embed("Plan.md#base"), None);
    }
}
