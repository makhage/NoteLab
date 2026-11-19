//! Bookmarks: places to come back to. Kept in `.note-lab/bookmarks.json`,
//! bounded and validated like the other notebook preferences; bookmarks
//! never change graph or retrieval scores.
//!
//! Format versions: version 1 holds headings and searches. Version 2 (panes
//! slice) adds notes, folders, files (canvases, bases and others), graph
//! views with their filter, web addresses, groups (nested one level), and a
//! title the reader gives a bookmark. A file is written as version 1
//! whenever it holds only version 1 bookmarks, byte for byte as before, so
//! earlier builds keep reading it; otherwise as version 2, which earlier
//! builds refuse to read and therefore never replace. Both versions load here.
use crate::{Error, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use uuid::Uuid;

pub const MAX_BOOKMARKS: usize = 256;
const MAX_TEXT_CHARS: usize = 300;
const MAX_URL_CHARS: usize = 2000;
/// Headings and searches only.
pub const VERSION_1: u32 = 1;
/// Groups, more kinds and titles.
pub const VERSION_2: u32 = 2;

fn is_false(value: &bool) -> bool {
    !*value
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Bookmark {
    /// A heading: the note's stable id, the heading's anchor and its title.
    Heading {
        note_id: String,
        anchor: String,
        title: String,
    },
    /// A search query.
    Search { query: String },
    /// Version 2: a whole note, by its stable id.
    Note { note_id: String },
    /// Version 2: a folder, notebook-relative.
    Folder { path: String },
    /// Version 2: a canvas, a base or another file, notebook-relative.
    File { path: String },
    /// Version 2: the graph with its filter, whole or around a note.
    Graph {
        #[serde(default, skip_serializing_if = "String::is_empty")]
        query: String,
        #[serde(default, skip_serializing_if = "is_false")]
        local: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        note_id: Option<String>,
    },
    /// Version 2: a web address (`http` or `https`).
    Url { url: String },
    /// Version 2: a named group of bookmarks. A group inside a group holds
    /// no groups of its own.
    Group { title: String, items: Vec<Bookmark> },
}

impl Bookmark {
    /// Stable identity of a bookmark that is not a group (`None` for a group).
    pub fn key(&self) -> Option<String> {
        Some(match self {
            Bookmark::Heading {
                note_id, anchor, ..
            } => format!("heading:{note_id}#{anchor}"),
            Bookmark::Search { query } => format!("search:{query}"),
            Bookmark::Note { note_id } => format!("note:{note_id}"),
            Bookmark::Folder { path } => format!("folder:{path}"),
            Bookmark::File { path } => format!("file:{path}"),
            Bookmark::Graph {
                query,
                local,
                note_id,
            } => format!(
                "graph:{}:{}:{query}",
                if *local { "local" } else { "all" },
                note_id.as_deref().unwrap_or("")
            ),
            Bookmark::Url { url } => format!("url:{url}"),
            Bookmark::Group { .. } => return None,
        })
    }
    pub fn is_group(&self) -> bool {
        matches!(self, Bookmark::Group { .. })
    }
    fn version_one(&self) -> bool {
        matches!(self, Bookmark::Heading { .. } | Bookmark::Search { .. })
    }
    /// What kind of place this is, in words.
    pub fn kind_name(&self) -> &'static str {
        match self {
            Bookmark::Heading { .. } => "Heading",
            Bookmark::Search { .. } => "Search",
            Bookmark::Note { .. } => "Note",
            Bookmark::Folder { .. } => "Folder",
            Bookmark::File { .. } => "File",
            Bookmark::Graph { .. } => "Graph",
            Bookmark::Url { .. } => "Web page",
            Bookmark::Group { .. } => "Group",
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Bookmarks {
    pub items: Vec<Bookmark>,
    /// Version 2: a title the reader gave a bookmark, by its `key`.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub titles: BTreeMap<String, String>,
}

fn text_ok(s: &str) -> bool {
    !s.trim().is_empty() && s.chars().count() <= MAX_TEXT_CHARS && !s.contains(char::is_control)
}
fn uuid_ok(id: &str) -> bool {
    Uuid::parse_str(id).is_ok_and(|u| u.to_string() == id)
}
fn path_ok(path: &str) -> bool {
    text_ok(path)
        && !path.starts_with('/')
        && !path.contains('\\')
        && path
            .split('/')
            .all(|part| !part.is_empty() && part != "." && part != "..")
}

impl Bookmarks {
    /// Every bookmark and group, nested ones included.
    pub fn count(&self) -> usize {
        fn count(items: &[Bookmark]) -> usize {
            items
                .iter()
                .map(|b| match b {
                    Bookmark::Group { items, .. } => 1 + count(items),
                    _ => 1,
                })
                .sum()
        }
        count(&self.items)
    }
    /// The oldest format that holds these bookmarks.
    pub fn version(&self) -> u32 {
        if self.titles.is_empty() && self.items.iter().all(Bookmark::version_one) {
            VERSION_1
        } else {
            VERSION_2
        }
    }
    pub fn validate(&self) -> Result<()> {
        if self.count() > MAX_BOOKMARKS {
            return Err(Error::Invalid(format!(
                "At most {MAX_BOOKMARKS} bookmarks can be kept"
            )));
        }
        let mut keys = std::collections::HashSet::new();
        fn check(
            items: &[Bookmark],
            depth: usize,
            keys: &mut std::collections::HashSet<String>,
        ) -> bool {
            items.iter().all(|item| {
                let valid = match item {
                    Bookmark::Heading {
                        note_id,
                        anchor,
                        title,
                    } => uuid_ok(note_id) && text_ok(anchor) && text_ok(title),
                    Bookmark::Search { query } => text_ok(query),
                    Bookmark::Note { note_id } => uuid_ok(note_id),
                    Bookmark::Folder { path } | Bookmark::File { path } => path_ok(path),
                    Bookmark::Graph { query, note_id, .. } => {
                        query.chars().count() <= MAX_TEXT_CHARS
                            && !query.contains(char::is_control)
                            && note_id.as_deref().is_none_or(uuid_ok)
                    }
                    Bookmark::Url { url } => {
                        (url.starts_with("https://") || url.starts_with("http://"))
                            && url.len() > 8
                            && url.chars().count() <= MAX_URL_CHARS
                            && !url.contains(char::is_whitespace)
                    }
                    Bookmark::Group { title, items } => {
                        // Groups nest one level: a group in a group holds no groups.
                        text_ok(title)
                            && depth < 2
                            && (depth == 0 || !items.iter().any(Bookmark::is_group))
                            && check(items, depth + 1, keys)
                    }
                };
                // The same place is bookmarked once.
                valid && item.key().is_none_or(|k| keys.insert(k))
            })
        }
        if !check(&self.items, 0, &mut keys) {
            return Err(Error::Invalid(
                "Bookmarks must be unique, bounded places in this notebook, in groups nested at most one level".into(),
            ));
        }
        if self.titles.len() > MAX_BOOKMARKS
            || !self
                .titles
                .iter()
                .all(|(k, v)| keys.contains(k) && text_ok(v))
        {
            return Err(Error::Invalid(
                "Bookmark titles must belong to kept bookmarks and fit on one line".into(),
            ));
        }
        Ok(())
    }
    /// Whether `item` is kept anywhere (in a group too).
    pub fn contains(&self, item: &Bookmark) -> bool {
        self.path_of(item).is_some()
    }
    /// Where `item` is: its position, then its position in its group, …
    pub fn path_of(&self, item: &Bookmark) -> Option<Vec<usize>> {
        fn find(items: &[Bookmark], item: &Bookmark, path: &mut Vec<usize>) -> bool {
            for (i, b) in items.iter().enumerate() {
                path.push(i);
                if b == item {
                    return true;
                }
                if let Bookmark::Group { items, .. } = b {
                    if find(items, item, path) {
                        return true;
                    }
                }
                path.pop();
            }
            false
        }
        let mut path = Vec::new();
        find(&self.items, item, &mut path).then_some(path)
    }
    /// The item at `path`.
    pub fn get(&self, path: &[usize]) -> Option<&Bookmark> {
        let (first, rest) = path.split_first()?;
        let mut item = self.items.get(*first)?;
        for &i in rest {
            match item {
                Bookmark::Group { items, .. } => item = items.get(i)?,
                _ => return None,
            }
        }
        Some(item)
    }
    /// The list inside the group at `parent` (the top level for `[]`).
    fn list_mut(&mut self, parent: &[usize]) -> Option<&mut Vec<Bookmark>> {
        let mut list = &mut self.items;
        for &i in parent {
            match list.get_mut(i)? {
                Bookmark::Group { items, .. } => list = items,
                _ => return None,
            }
        }
        Some(list)
    }
    /// Add `item` (or remove it when already kept, wherever it is). Returns
    /// whether it is now kept.
    pub fn toggle(&mut self, item: Bookmark) -> bool {
        if let Some(path) = self.path_of(&item) {
            self.remove(&path);
            false
        } else {
            self.items.push(item);
            true
        }
    }
    /// Take out the item at `path` (and the titles it had).
    pub fn remove(&mut self, path: &[usize]) -> Option<Bookmark> {
        let (last, parent) = path.split_last()?;
        let list = self.list_mut(parent)?;
        if *last >= list.len() {
            return None;
        }
        let item = list.remove(*last);
        fn forget(titles: &mut BTreeMap<String, String>, item: &Bookmark) {
            if let Some(k) = item.key() {
                titles.remove(&k);
            }
            if let Bookmark::Group { items, .. } = item {
                for i in items {
                    forget(titles, i);
                }
            }
        }
        forget(&mut self.titles, &item);
        Some(item)
    }
    /// Move the item at `from` to `to` (a path to where it goes: `[i]` at
    /// the top, `[g, i]` inside group `g`, positions as they are before the
    /// move). Refused when it would put a group inside itself or nest groups
    /// more than one level. Returns whether it moved.
    pub fn move_item(&mut self, from: &[usize], to: &[usize]) -> bool {
        let Some(item) = self.get(from).cloned() else {
            return false;
        };
        if to.is_empty() || from.is_empty() || to.starts_with(from) {
            return false;
        }
        let (at, parent) = to.split_last().unwrap();
        // Where the target group is once the item is taken out.
        let mut parent = parent.to_vec();
        let (from_last, from_parent) = from.split_last().unwrap();
        if parent.len() > from_parent.len()
            && parent[..from_parent.len()] == *from_parent
            && parent[from_parent.len()] > *from_last
        {
            parent[from_parent.len()] -= 1;
        }
        let mut at = *at;
        if parent.as_slice() == from_parent && at > *from_last {
            at -= 1;
        }
        let titles = self.titles.clone();
        let mut next = self.clone();
        next.remove(from);
        next.titles = titles;
        let Some(list) = next.list_mut(&parent) else {
            return false;
        };
        list.insert(at.min(list.len()), item);
        if next.validate().is_err() || next == *self {
            return false;
        }
        *self = next;
        true
    }
    /// Add an empty group at the top level, or inside the top-level group
    /// `inside`. Returns its path.
    pub fn add_group(&mut self, title: &str, inside: Option<usize>) -> Option<Vec<usize>> {
        let group = Bookmark::Group {
            title: title.trim().to_owned(),
            items: Vec::new(),
        };
        let mut next = self.clone();
        let path = match inside {
            None => {
                next.items.push(group);
                vec![next.items.len() - 1]
            }
            Some(g) => {
                let list = next.list_mut(&[g])?;
                list.push(group);
                vec![g, list.len() - 1]
            }
        };
        next.validate().ok()?;
        *self = next;
        Some(path)
    }
    /// Rename the group at `path`.
    pub fn rename_group(&mut self, path: &[usize], title: &str) -> bool {
        let mut next = self.clone();
        let Some((last, parent)) = path.split_last() else {
            return false;
        };
        match next.list_mut(parent).and_then(|l| l.get_mut(*last)) {
            Some(Bookmark::Group { title: t, .. }) => *t = title.trim().to_owned(),
            _ => return false,
        }
        if next.validate().is_err() {
            return false;
        }
        *self = next;
        true
    }
    /// The title shown for `item`: the reader's own, if given.
    pub fn title_of(&self, item: &Bookmark) -> Option<&str> {
        item.key()
            .and_then(|k| self.titles.get(&k))
            .map(String::as_str)
    }
    /// Give `item` a title (an empty one removes it).
    pub fn set_title(&mut self, item: &Bookmark, title: &str) -> bool {
        let Some(key) = item.key() else {
            return false;
        };
        let title = title.trim();
        if title.is_empty() {
            return self.titles.remove(&key).is_some();
        }
        if !self.contains(item) || !text_ok(title) {
            return false;
        }
        self.titles.insert(key, title.to_owned());
        true
    }
}

#[derive(Clone, Debug, Default)]
pub struct SavedBookmarks {
    pub settings: Bookmarks,
    pub revision: Option<String>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Document {
    pub version: u32,
    pub bookmarks: Bookmarks,
}
impl Document {
    /// Check a document read from disk: a known version that can hold what
    /// it holds.
    pub(crate) fn check(&self) -> Result<()> {
        match self.version {
            VERSION_1 if self.bookmarks.version() != VERSION_1 => Err(Error::Invalid(
                "Bookmarks version 1 cannot hold groups, titles or other kinds".into(),
            )),
            VERSION_1 | VERSION_2 => self.bookmarks.validate(),
            _ => Err(Error::Invalid("Unsupported bookmarks version".into())),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn heading(id: &str) -> Bookmark {
        Bookmark::Heading {
            note_id: id.into(),
            anchor: "plan".into(),
            title: "Plan".into(),
        }
    }

    #[test]
    fn bookmarks_validate_and_toggle() {
        let id = Uuid::new_v4().to_string();
        let heading = heading(&id);
        let mut b = Bookmarks::default();
        assert!(b.toggle(heading.clone()));
        assert!(b.toggle(Bookmark::Search {
            query: "#research".into()
        }));
        b.validate().unwrap();
        assert!(!b.toggle(heading.clone()));
        assert_eq!(b.items.len(), 1);
        for bad in [
            Bookmark::Search { query: " ".into() },
            Bookmark::Search {
                query: "x".repeat(301),
            },
            Bookmark::Heading {
                note_id: "not-a-uuid".into(),
                anchor: "a".into(),
                title: "A".into(),
            },
            Bookmark::Folder {
                path: "../out".into(),
            },
            Bookmark::Url {
                url: "file:///etc".into(),
            },
        ] {
            assert!(Bookmarks {
                items: vec![bad],
                ..Default::default()
            }
            .validate()
            .is_err());
        }
        let dup = Bookmarks {
            items: vec![heading.clone(), heading],
            ..Default::default()
        };
        assert!(dup.validate().is_err());
        let json = serde_json::to_string(&Bookmark::Search { query: "q".into() }).unwrap();
        assert_eq!(json, r#"{"kind":"search","query":"q"}"#);
    }

    #[test]
    fn groups_nest_one_level_and_items_move_between_them() {
        let id = Uuid::new_v4().to_string();
        let mut b = Bookmarks::default();
        b.toggle(Bookmark::Search { query: "a".into() });
        b.toggle(Bookmark::Folder {
            path: "Work/Plans".into(),
        });
        b.toggle(heading(&id));
        let work = b.add_group("Work", None).unwrap();
        assert_eq!(work, [3]);
        let inner = b.add_group("Inner", Some(3)).unwrap();
        assert_eq!(inner, [3, 0]);
        // No third level.
        assert!(b.add_group("Deep", Some(0)).is_none(), "not a group");
        let mut deep = b.clone();
        if let Some(Bookmark::Group { items, .. }) = deep.items.get_mut(3) {
            if let Some(Bookmark::Group { items, .. }) = items.get_mut(0) {
                items.push(Bookmark::Group {
                    title: "Deep".into(),
                    items: vec![],
                });
            }
        }
        assert!(deep.validate().is_err());
        // The folder into the group (after Inner).
        assert!(b.move_item(&[1], &[3, 1]));
        assert_eq!(
            b.get(&[2, 1]),
            Some(&Bookmark::Folder {
                path: "Work/Plans".into()
            })
        );
        // The search to the end of the group.
        assert!(b.move_item(&[0], &[2, 2]));
        assert_eq!(b.items.len(), 2);
        assert_eq!(
            b.get(&[1, 2]),
            Some(&Bookmark::Search { query: "a".into() })
        );
        // Reorder at the top level: the group first.
        assert!(b.move_item(&[1], &[0]));
        assert!(b.get(&[0]).unwrap().is_group());
        // A group cannot go into itself; a group holding a group cannot go
        // into another group.
        assert!(!b.move_item(&[0], &[0, 0]));
        b.add_group("Other", None).unwrap();
        assert!(!b.move_item(&[0], &[2, 0]));
        assert!(b.contains(&Bookmark::Search { query: "a".into() }));
        assert_eq!(b.count(), 6);
        assert!(b.rename_group(&[0], "Projects"));
        assert!(!b.rename_group(&[0], "  "));
        assert!(!b.rename_group(&[1], "Not a group"));
        b.validate().unwrap();
        // Toggling a grouped bookmark removes it from its group.
        assert!(!b.toggle(Bookmark::Search { query: "a".into() }));
        assert_eq!(b.count(), 5);
    }

    #[test]
    fn titles_follow_bookmarks_and_choose_the_version() {
        let mut b = Bookmarks::default();
        let search = Bookmark::Search {
            query: "tag:#x".into(),
        };
        b.toggle(search.clone());
        assert_eq!(b.version(), VERSION_1);
        assert!(b.set_title(&search, "Tagged x"));
        assert_eq!(b.title_of(&search), Some("Tagged x"));
        assert_eq!(b.version(), VERSION_2);
        b.validate().unwrap();
        assert!(!b.set_title(
            &Bookmark::Search {
                query: "gone".into()
            },
            "No"
        ));
        assert!(b.set_title(&search, ""));
        assert_eq!(b.version(), VERSION_1);
        b.set_title(&search, "Again");
        b.toggle(search.clone());
        assert!(b.titles.is_empty(), "a removed bookmark's title goes too");
        for v2 in [
            Bookmark::Note {
                note_id: Uuid::new_v4().to_string(),
            },
            Bookmark::File {
                path: "Boards/Plan.canvas".into(),
            },
            Bookmark::Graph {
                query: "tag:#idea".into(),
                local: false,
                note_id: None,
            },
            Bookmark::Url {
                url: "https://example.org/a".into(),
            },
        ] {
            let b = Bookmarks {
                items: vec![v2],
                ..Default::default()
            };
            b.validate().unwrap();
            assert_eq!(b.version(), VERSION_2);
        }
        let mislabelled = Document {
            version: VERSION_1,
            bookmarks: Bookmarks {
                items: vec![Bookmark::Url {
                    url: "https://example.org".into(),
                }],
                ..Default::default()
            },
        };
        assert!(mislabelled.check().is_err());
        let future = Document {
            version: 3,
            bookmarks: Bookmarks::default(),
        };
        assert!(future.check().is_err());
    }
}
