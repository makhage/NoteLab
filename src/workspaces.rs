//! Workspaces: named window layouts (open tabs, the split, the view, the
//! sidebar and view controls) kept in `.note-lab/workspaces.json`, bounded
//! and validated like the other notebook preferences.
use crate::{Error, Result};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

pub const MAX_WORKSPACES: usize = 50;
pub const MAX_TABS: usize = 50;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Workspace {
    pub name: String,
    /// Open tabs, by stable note id, and the active one.
    pub tabs: Vec<String>,
    pub active: usize,
    /// The note shown to the right, if any.
    pub split: Option<String>,
    /// "write", "read" or "graph".
    pub view: String,
    /// 0 notes, 1 tags, 2 bookmarks.
    pub sidebar: u8,
    pub wide_text: bool,
    pub hide_left: bool,
    pub hide_right: bool,
    /// The properties table, when it was open: a saved view.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub table: Option<TableLayout>,
}

/// A saved properties-table view.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TableLayout {
    pub columns: Vec<String>,
    pub sort: Option<String>,
    pub descending: bool,
    pub filter: String,
    pub tag: Option<String>,
    /// The `.base` file the table showed (depth slice).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base: Option<String>,
    /// The rest of a plain table's view (filters, formulas, layout,
    /// grouping, summaries) as `.base` text (depth slice).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub view: Option<String>,
}

/// The longest view text a workspace keeps.
pub const MAX_VIEW_TEXT: usize = 64 * 1024;

impl TableLayout {
    fn valid(&self) -> bool {
        let text = |s: &str| s.chars().count() <= 200;
        self.columns.len() <= 40
            && self.columns.iter().all(|c| !c.trim().is_empty() && text(c))
            && self.sort.as_deref().is_none_or(text)
            && text(&self.filter)
            && self.tag.as_deref().is_none_or(text)
            && self
                .base
                .as_deref()
                .is_none_or(|b| b.chars().count() <= 1_000 && b.ends_with(".base"))
            && self.view.as_deref().is_none_or(|v| {
                v.len() <= MAX_VIEW_TEXT
                    && crate::bases::read(v).is_ok_and(|l| l.problems.is_empty())
            })
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Workspaces {
    pub items: Vec<Workspace>,
}

fn canonical(id: &str) -> bool {
    Uuid::parse_str(id).is_ok_and(|u| u.to_string() == id)
}

impl Workspaces {
    pub fn validate(&self) -> Result<()> {
        if self.items.len() > MAX_WORKSPACES {
            return Err(Error::Invalid(format!(
                "At most {MAX_WORKSPACES} workspaces can be kept"
            )));
        }
        for (i, w) in self.items.iter().enumerate() {
            let name = w.name.trim();
            let valid = !name.is_empty()
                && name.chars().count() <= 80
                && w.tabs.len() <= MAX_TABS
                && w.tabs.iter().all(|t| canonical(t))
                && (w.tabs.is_empty() || w.active < w.tabs.len())
                && w.split.as_deref().is_none_or(canonical)
                && matches!(w.view.as_str(), "write" | "read" | "graph")
                && w.sidebar <= 2
                && w.table.as_ref().is_none_or(TableLayout::valid);
            let duplicate = self.items[..i]
                .iter()
                .any(|o| o.name.trim().eq_ignore_ascii_case(name));
            if !valid || duplicate {
                return Err(Error::Invalid(
                    "Workspaces need unique names and valid, bounded layouts".into(),
                ));
            }
        }
        Ok(())
    }
    /// Keep `w` under its name, replacing a workspace of the same name.
    pub fn put(&mut self, w: Workspace) {
        match self
            .items
            .iter_mut()
            .find(|o| o.name.trim().eq_ignore_ascii_case(w.name.trim()))
        {
            Some(slot) => *slot = w,
            None => self.items.push(w),
        }
    }
    pub fn remove(&mut self, name: &str) -> bool {
        let before = self.items.len();
        self.items.retain(|w| !w.name.eq_ignore_ascii_case(name));
        self.items.len() != before
    }
}

#[derive(Clone, Debug, Default)]
pub struct SavedWorkspaces {
    pub settings: Workspaces,
    pub revision: Option<String>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Document {
    pub version: u32,
    pub workspaces: Workspaces,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn workspaces_validate_replace_by_name_and_remove() {
        let id = Uuid::new_v4().to_string();
        let w = Workspace {
            name: "Writing".into(),
            tabs: vec![id.clone()],
            active: 0,
            split: Some(id.clone()),
            view: "write".into(),
            ..Default::default()
        };
        let mut all = Workspaces::default();
        all.put(w.clone());
        all.put(Workspace {
            name: "writing".into(),
            view: "read".into(),
            ..w.clone()
        });
        assert_eq!(all.items.len(), 1);
        assert_eq!(all.items[0].view, "read");
        all.validate().unwrap();
        for bad in [
            Workspace {
                name: " ".into(),
                ..w.clone()
            },
            Workspace {
                active: 3,
                ..w.clone()
            },
            Workspace {
                view: "map".into(),
                ..w.clone()
            },
            Workspace {
                tabs: vec!["x".into()],
                ..w.clone()
            },
            Workspace {
                sidebar: 7,
                ..w.clone()
            },
            Workspace {
                table: Some(TableLayout {
                    view: Some("views: [\n".into()),
                    ..Default::default()
                }),
                ..w.clone()
            },
            Workspace {
                table: Some(TableLayout {
                    base: Some("notes.md".into()),
                    ..Default::default()
                }),
                ..w.clone()
            },
        ] {
            assert!(Workspaces { items: vec![bad] }.validate().is_err());
        }
        assert!(all.remove("WRITING"));
        assert!(all.items.is_empty());
    }
}
