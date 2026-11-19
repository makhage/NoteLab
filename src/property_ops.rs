//! Panes slice: properties across the notebook. Every property name with
//! how many notes use it and the values they give; plans that rename or
//! delete a property in every note (each note's change is only its own
//! property lines; the plan is written with each note's revision checked);
//! and property types, kept in `.note-lab/types.json`.
//!
//! The types file is versioned like the other notebook files: `version` is
//! the format that wrote it and `compatible` the oldest format that may
//! change it. A file this build cannot change is read but never replaced.
//! Type words this build does not know are kept as written and treated as
//! text.
use crate::graph::Snapshot;
use crate::link_rewrite::SourceRewrite;
use crate::{Error, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::ops::Range;

/// The types format this build reads and writes.
pub const TYPES_FORMAT: u32 = 1;
/// Types kept, at most.
pub const MAX_TYPES: usize = 500;
/// Longest property name, in characters.
pub const MAX_NAME_CHARS: usize = 120;
/// Values remembered per property for suggestions.
pub const MAX_VALUES: usize = 50;
/// Property names listed at most.
pub const MAX_NAMES: usize = 2000;

/// One property in a note's front matter, with where it is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PropertyLine {
    pub key: String,
    /// The key's bytes on its line.
    pub key_range: Range<usize>,
    /// The key line and any indented or list lines under it.
    pub range: Range<usize>,
    /// Its values (one per list item), unquoted.
    pub values: Vec<String>,
    /// Written as a list (`[a, b]` or `- item` lines).
    pub list: bool,
}

fn unquote(s: &str) -> &str {
    let s = s.trim();
    for q in ['"', '\''] {
        if let Some(rest) = s.strip_prefix(q) {
            return rest.find(q).map_or(rest, |end| &rest[..end]);
        }
    }
    s.find(" #").map_or(s, |i| s[..i].trim_end())
}

/// The front matter's properties, in order.
pub fn property_lines(text: &str) -> Vec<PropertyLine> {
    let Some((yaml, _)) = crate::tags::front_matter(text) else {
        return Vec::new();
    };
    let start = yaml.as_ptr() as usize - text.as_ptr() as usize;
    let mut out: Vec<PropertyLine> = Vec::new();
    let mut at = start;
    for raw in yaml.split_inclusive('\n') {
        let line = raw.trim_end_matches(['\n', '\r']);
        let here = at;
        at += raw.len();
        if line.trim().is_empty() || line.trim_start().starts_with('#') {
            continue;
        }
        let top = !line.starts_with([' ', '\t', '-']);
        match (top, line.split_once(':')) {
            (true, Some((key, value))) => {
                let lead = key.len() - key.trim_start().len();
                let name = key.trim();
                let value = value.trim();
                let (values, list) = match value.strip_prefix('[').and_then(|v| v.strip_suffix(']'))
                {
                    Some(items) => (
                        items
                            .split(',')
                            .map(unquote)
                            .filter(|v| !v.is_empty())
                            .map(str::to_owned)
                            .collect(),
                        true,
                    ),
                    None if unquote(value).is_empty() => (Vec::new(), false),
                    None => (vec![unquote(value).to_owned()], false),
                };
                out.push(PropertyLine {
                    key: name.to_owned(),
                    key_range: here + lead..here + lead + name.len(),
                    range: here..here + raw.len(),
                    values,
                    list,
                });
            }
            _ => {
                if let Some(p) = out.last_mut() {
                    p.range.end = here + raw.len();
                    if line.trim_start().starts_with('-') {
                        p.list = true;
                    }
                    let item = unquote(line.trim().trim_start_matches('-'));
                    if !item.is_empty() {
                        p.values.push(item.to_owned());
                    }
                }
            }
        }
    }
    out
}

/// A property name with the notes that use it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PropertyCount {
    pub name: String,
    /// Positions (in the notes given) of notes with this property.
    pub notes: Vec<usize>,
    /// Distinct values with how many notes give each, most used first
    /// (at most `MAX_VALUES`).
    pub values: Vec<(String, usize)>,
    /// How the values look, when every value agrees.
    pub inferred: PropertyType,
}

/// Every property name across `per_note` (each note's property lines),
/// by name (case-insensitive), at most `MAX_NAMES`.
pub fn index<T: AsRef<[PropertyLine]>>(
    per_note: impl IntoIterator<Item = T>,
) -> Vec<PropertyCount> {
    let mut by_name: BTreeMap<String, (PropertyCount, BTreeMap<String, usize>, Vec<PropertyType>)> =
        BTreeMap::new();
    for (i, lines) in per_note.into_iter().enumerate() {
        for p in lines.as_ref() {
            let folded = p.key.to_lowercase();
            if !by_name.contains_key(&folded) && by_name.len() >= MAX_NAMES {
                continue;
            }
            let (count, values, kinds) = by_name.entry(folded).or_insert_with(|| {
                (
                    PropertyCount {
                        name: p.key.clone(),
                        ..Default::default()
                    },
                    BTreeMap::new(),
                    Vec::new(),
                )
            });
            if count.notes.last() != Some(&i) {
                count.notes.push(i);
            }
            for v in &p.values {
                if values.len() < MAX_VALUES * 4 || values.contains_key(v) {
                    *values.entry(v.clone()).or_default() += 1;
                }
            }
            if kinds.len() < 64 {
                kinds.push(infer(&p.key, &p.values, p.list));
            }
        }
    }
    by_name
        .into_values()
        .map(|(mut count, values, kinds)| {
            let mut values: Vec<_> = values.into_iter().collect();
            values.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
            values.truncate(MAX_VALUES);
            count.values = values;
            count.inferred = match kinds.first() {
                Some(first) if kinds.iter().all(|k| k == first) => *first,
                _ => PropertyType::Text,
            };
            count
        })
        .collect()
}

/// Property names match without regard to case, as the index groups them.
fn same(a: &str, b: &str) -> bool {
    a == b || a.to_lowercase() == b.to_lowercase()
}

/// `text` with property `from` renamed to `to` (its values untouched).
/// `None` when the note has no `from`, or already has another `to`.
pub fn rename_in(text: &str, from: &str, to: &str) -> Option<String> {
    let lines = property_lines(text);
    let p = lines.iter().find(|p| same(&p.key, from))?;
    if lines
        .iter()
        .any(|q| same(&q.key, to) && q.key_range != p.key_range)
    {
        return None;
    }
    let mut out = text.to_owned();
    out.replace_range(p.key_range.clone(), to);
    Some(out)
}

/// `text` without property `name` (all its lines). `None` without it.
pub fn delete_in(text: &str, name: &str) -> Option<String> {
    let p = property_lines(text)
        .into_iter()
        .find(|p| same(&p.key, name))?;
    let mut out = text.to_owned();
    out.replace_range(p.range, "");
    Some(out)
}

/// A rename or delete across the notebook: each note's new text with the
/// revision it was planned from, and the notes left as they are, with why.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PropertyPlan {
    pub rewrites: Vec<SourceRewrite>,
    pub skipped: Vec<(String, String)>,
}

/// Whether `name` can be a property name.
pub fn valid_name(name: &str) -> bool {
    let name = name.trim();
    !name.is_empty()
        && name.chars().count() <= MAX_NAME_CHARS
        && !name.contains([':', '\n', '\r', '#', '[', ']', '{', '}', ','])
        && !name.starts_with(['-', '?', '&', '*', '!', '|', '>', '\'', '"', '%', '@', '`'])
}

/// Rename property `from` to `to` in every note that has it.
pub fn rename_plan(s: &Snapshot, from: &str, to: &str) -> PropertyPlan {
    let mut plan = PropertyPlan::default();
    let to = to.trim();
    if !valid_name(to) || from == to {
        return plan;
    }
    for n in &s.notes {
        let lines = property_lines(&n.text);
        if !lines.iter().any(|p| same(&p.key, from)) {
            continue;
        }
        match rename_in(&n.text, from, to) {
            Some(text) => plan.rewrites.push(SourceRewrite {
                source_id: n.id.clone(),
                path: n.path.clone(),
                expected_revision: n.revision.clone(),
                text,
                links: 0,
            }),
            None => plan
                .skipped
                .push((n.path.clone(), format!("it already has a {to} property"))),
        }
    }
    plan
}

/// Delete property `name` from every note that has it.
pub fn delete_plan(s: &Snapshot, name: &str) -> PropertyPlan {
    let mut plan = PropertyPlan::default();
    for n in &s.notes {
        if let Some(text) = delete_in(&n.text, name) {
            plan.rewrites.push(SourceRewrite {
                source_id: n.id.clone(),
                path: n.path.clone(),
                expected_revision: n.revision.clone(),
                text,
                links: 0,
            });
        }
    }
    plan
}

// ---------------------------------------------------------------- types

/// How a property's value is edited.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum PropertyType {
    #[default]
    Text,
    List,
    Number,
    Checkbox,
    Date,
    DateTime,
    Tags,
    Aliases,
}
impl PropertyType {
    pub const ALL: [PropertyType; 8] = [
        PropertyType::Text,
        PropertyType::List,
        PropertyType::Number,
        PropertyType::Checkbox,
        PropertyType::Date,
        PropertyType::DateTime,
        PropertyType::Tags,
        PropertyType::Aliases,
    ];
    pub fn word(self) -> &'static str {
        match self {
            PropertyType::Text => "text",
            PropertyType::List => "list",
            PropertyType::Number => "number",
            PropertyType::Checkbox => "checkbox",
            PropertyType::Date => "date",
            PropertyType::DateTime => "datetime",
            PropertyType::Tags => "tags",
            PropertyType::Aliases => "aliases",
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            PropertyType::Text => "Text",
            PropertyType::List => "List",
            PropertyType::Number => "Number",
            PropertyType::Checkbox => "Checkbox",
            PropertyType::Date => "Date",
            PropertyType::DateTime => "Date & time",
            PropertyType::Tags => "Tags",
            PropertyType::Aliases => "Aliases",
        }
    }
    pub fn from_word(word: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|t| t.word() == word)
    }
    /// Values written as a list.
    pub fn is_list(self) -> bool {
        matches!(
            self,
            PropertyType::List | PropertyType::Tags | PropertyType::Aliases
        )
    }
}

fn is_date(s: &str) -> bool {
    crate::dates::Date::parse(s).is_some()
}
fn is_datetime(s: &str) -> bool {
    let s = s.trim();
    let (date, time) = match s.split_once(['T', ' ']) {
        Some(parts) => parts,
        None => return false,
    };
    let b = time.as_bytes();
    is_date(date)
        && b.len() >= 5
        && b[2] == b':'
        && time[..2].parse::<u32>().is_ok_and(|h| h < 24)
        && time[3..5].parse::<u32>().is_ok_and(|m| m < 60)
}

/// The type a property's values suggest, for a name with no type set.
pub fn infer(name: &str, values: &[String], list: bool) -> PropertyType {
    match name.to_lowercase().as_str() {
        "tags" | "tag" => return PropertyType::Tags,
        "aliases" | "alias" => return PropertyType::Aliases,
        "cssclasses" => return PropertyType::List,
        _ => {}
    }
    if list {
        return PropertyType::List;
    }
    let Some(v) = values.first().map(|v| v.trim()) else {
        return PropertyType::Text;
    };
    if v == "true" || v == "false" {
        PropertyType::Checkbox
    } else if !v.is_empty() && v.parse::<f64>().is_ok_and(f64::is_finite) {
        PropertyType::Number
    } else if is_date(v) {
        PropertyType::Date
    } else if is_datetime(v) {
        PropertyType::DateTime
    } else {
        PropertyType::Text
    }
}

/// Whether `value` suits `kind` (lists are checked item by item elsewhere).
pub fn value_fits(kind: PropertyType, value: &str) -> bool {
    let v = value.trim();
    v.is_empty()
        || match kind {
            PropertyType::Number => v.parse::<f64>().is_ok_and(f64::is_finite),
            PropertyType::Checkbox => v == "true" || v == "false",
            PropertyType::Date => is_date(v),
            PropertyType::DateTime => is_datetime(v),
            _ => true,
        }
}

/// Property types chosen for this notebook, by property name.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PropertyTypes {
    pub version: u32,
    pub compatible: u32,
    /// Name → type word (`text`, `list`, `number`, `checkbox`, `date`,
    /// `datetime`, `tags`, `aliases`; others are kept as written).
    pub types: BTreeMap<String, String>,
    /// Fields a newer build wrote, kept as written.
    #[serde(flatten)]
    pub extra: crate::settings::Extra,
}
impl PropertyTypes {
    /// The type set for `name`, if this build knows its word.
    pub fn get(&self, name: &str) -> Option<PropertyType> {
        self.types
            .get(name)
            .and_then(|w| PropertyType::from_word(w))
    }
    pub fn set(&mut self, name: &str, kind: PropertyType) {
        self.types.insert(name.to_owned(), kind.word().to_owned());
    }
    /// After a rename across the notebook, the type follows the name.
    pub fn renamed(&mut self, from: &str, to: &str) {
        if let Some(word) = self.types.remove(from) {
            self.types.insert(to.to_owned(), word);
        }
    }
    /// Whether this build may replace a file holding these types.
    pub fn writable(&self) -> bool {
        self.compatible <= TYPES_FORMAT
    }
    pub fn validate(&self) -> Result<()> {
        let ok = self.types.len() <= MAX_TYPES
            && self.extra.len() <= 100
            && self.types.iter().all(|(k, v)| {
                valid_name(k) && !v.is_empty() && v.len() <= 40 && !v.contains(char::is_control)
            });
        if ok {
            Ok(())
        } else {
            Err(Error::Invalid(format!(
                "Property types are limited to {MAX_TYPES} names of up to {MAX_NAME_CHARS} characters"
            )))
        }
    }
    /// Ready to write: this build's format, kept compatible with format 1.
    pub fn for_writing(&self) -> Self {
        Self {
            version: self.version.max(TYPES_FORMAT),
            compatible: self.compatible.max(1),
            ..self.clone()
        }
    }
}

/// The types file as read, with its revision (`None`: there was no file).
#[derive(Clone, Debug, Default)]
pub struct SavedTypes {
    pub types: PropertyTypes,
    pub revision: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::graph::Note;

    const NOTE: &str = "---\nstatus: draft # todo\ntags: [a, b]\nauthors:\n  - Ann\n  - \"Bo\"\ndue: 2026-11-17\n---\n# T\n\nstatus: not a property\n";

    #[test]
    fn property_lines_know_keys_values_and_ranges() {
        let lines = property_lines(NOTE);
        let keys: Vec<_> = lines.iter().map(|p| p.key.as_str()).collect();
        assert_eq!(keys, ["status", "tags", "authors", "due"]);
        assert_eq!(lines[0].values, ["draft"]);
        assert_eq!(lines[1].values, ["a", "b"]);
        assert!(lines[1].list && lines[2].list && !lines[3].list);
        assert_eq!(lines[2].values, ["Ann", "Bo"]);
        assert_eq!(
            &NOTE[lines[2].range.clone()],
            "authors:\n  - Ann\n  - \"Bo\"\n"
        );
        assert_eq!(&NOTE[lines[3].key_range.clone()], "due");
        assert!(property_lines("# No front matter").is_empty());
    }

    #[test]
    fn rename_and_delete_touch_only_that_property() {
        assert_eq!(
            rename_in(NOTE, "status", "state").unwrap(),
            NOTE.replacen("status: draft", "state: draft", 1)
        );
        assert!(rename_in(NOTE, "status", "due").is_none(), "would collide");
        assert!(rename_in(NOTE, "missing", "x").is_none());
        let deleted = delete_in(NOTE, "authors").unwrap();
        assert_eq!(
            deleted,
            "---\nstatus: draft # todo\ntags: [a, b]\ndue: 2026-11-17\n---\n# T\n\nstatus: not a property\n"
        );
        assert!(delete_in(NOTE, "missing").is_none());
    }

    #[test]
    fn plans_cover_every_note_with_the_property() {
        let s = Snapshot::new(vec![
            Note::new("a".into(), "A.md".into(), "---\nstatus: one\n---\nA".into()),
            Note::new(
                "b".into(),
                "B.md".into(),
                "---\nstatus: two\nstate: x\n---\nB".into(),
            ),
            Note::new("c".into(), "C.md".into(), "---\nother: 1\n---\nC".into()),
            Note::new("d".into(), "D.md".into(), "No front matter.".into()),
        ]);
        let plan = rename_plan(&s, "status", "state");
        assert_eq!(plan.rewrites.len(), 1);
        assert_eq!(plan.rewrites[0].path, "A.md");
        assert_eq!(plan.rewrites[0].text, "---\nstate: one\n---\nA");
        assert_eq!(
            plan.rewrites[0].expected_revision,
            s.note("a").unwrap().revision
        );
        assert_eq!(plan.skipped.len(), 1);
        assert_eq!(plan.skipped[0].0, "B.md");
        assert!(rename_plan(&s, "status", "bad: name").rewrites.is_empty());
        assert!(rename_plan(&s, "status", "status").rewrites.is_empty());
        let plan = delete_plan(&s, "status");
        let paths: Vec<_> = plan.rewrites.iter().map(|r| r.path.as_str()).collect();
        assert_eq!(paths, ["A.md", "B.md"]);
        assert_eq!(plan.rewrites[1].text, "---\nstate: x\n---\nB");
    }

    #[test]
    fn the_index_counts_notes_and_values_and_infers_types() {
        let texts = [
            "---\nstatus: draft\ndue: 2026-01-02\ndone: true\n---\n",
            "---\nStatus: done\ndue: 2026-02-03\ncount: 4\n---\n",
            "---\nstatus: draft\ntags: [x]\nwhen: 2026-01-02T09:30\n---\n",
        ];
        let per: Vec<_> = texts.iter().map(|t| property_lines(t)).collect();
        let index = index(&per);
        let find = |name: &str| {
            index
                .iter()
                .find(|p| p.name.eq_ignore_ascii_case(name))
                .unwrap()
        };
        assert_eq!(find("status").notes, [0, 1, 2]);
        assert_eq!(find("status").values[0], ("draft".to_owned(), 2));
        assert_eq!(find("due").inferred, PropertyType::Date);
        assert_eq!(find("done").inferred, PropertyType::Checkbox);
        assert_eq!(find("count").inferred, PropertyType::Number);
        assert_eq!(find("tags").inferred, PropertyType::Tags);
        assert_eq!(find("when").inferred, PropertyType::DateTime);
        assert!(value_fits(PropertyType::Number, "3.5"));
        assert!(!value_fits(PropertyType::Number, "three"));
        assert!(!value_fits(PropertyType::Date, "2026-02-30"));
        assert!(value_fits(PropertyType::DateTime, "2026-02-03 10:05"));
    }

    #[test]
    fn types_files_keep_unknown_words_and_newer_fields() {
        let newer = r#"{"version":3,"compatible":1,"types":{"due":"date","mood":"emoji"},"colors":{"due":"red"}}"#;
        let t: PropertyTypes = serde_json::from_str(newer).unwrap();
        t.validate().unwrap();
        assert_eq!(t.get("due"), Some(PropertyType::Date));
        assert_eq!(t.get("mood"), None, "an unknown type reads as text");
        assert!(t.writable());
        let mut changed = t.clone();
        changed.set("score", PropertyType::Number);
        let text = serde_json::to_string(&changed.for_writing()).unwrap();
        assert!(text.contains("\"mood\":\"emoji\""), "{text}");
        assert!(text.contains("\"colors\""), "{text}");
        assert!(text.contains("\"version\":3"), "{text}");
        let locked: PropertyTypes =
            serde_json::from_str(r#"{"version":2,"compatible":2,"types":{}}"#).unwrap();
        assert!(!locked.writable());
        let mut renamed = changed.clone();
        renamed.renamed("due", "deadline");
        assert_eq!(renamed.get("deadline"), Some(PropertyType::Date));
        assert!(PropertyTypes {
            types: [("bad:name".to_owned(), "text".to_owned())].into(),
            ..Default::default()
        }
        .validate()
        .is_err());
        for kind in PropertyType::ALL {
            assert_eq!(PropertyType::from_word(kind.word()), Some(kind));
        }
    }
}
