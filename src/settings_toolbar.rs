//! Toolbar slice: the editing toolbar's settings, kept in the notebook's
//! settings (`.note-lab/settings.json`, section `toolbar`).
//!
//! The section is versioned and shared by older and newer builds the way
//! the rest of the settings are: fields this build does not know are kept
//! (`extra`, on the section and on every item), missing fields take their
//! defaults, and choices are words, so a newer build's word is kept as
//! written and read here as the default. Buttons are stored by the stable
//! command id the Hotkeys page uses (`"Format(Bold)"`), so any palette
//! command can be a button. With no `items`, the toolbar shows the built-in
//! list, so a later build's better defaults reach everyone who never
//! customised it.
use crate::settings::Extra;
use serde::{Deserialize, Serialize};

/// The section format this build writes.
pub const FORMAT: u32 = 1;
/// Top-level items kept, at most.
pub const MAX_ITEMS: usize = 160;
/// Buttons in one group, at most.
pub const MAX_GROUP: usize = 64;
/// Longest kept text value, in characters.
const MAX_TEXT: usize = 240;

/// Where the toolbar shows: under the document bar, beside the selection,
/// as a palette dragged anywhere, or nowhere.
pub const POSITIONS: [&str; 4] = ["top", "following", "floating", "off"];
pub const ICON_SIZES: [&str; 3] = ["small", "medium", "large"];
/// Wrap onto more rows, or one row with the rest in a » menu.
pub const ROWS: [&str; 2] = ["wrap", "overflow"];
pub const BACKGROUNDS: [&str; 3] = ["none", "subtle", "accent"];

/// The word `value` names among `known`, or the first (the default).
fn known(value: &str, known: &[&'static str]) -> &'static str {
    known
        .iter()
        .copied()
        .find(|k| *k == value)
        .unwrap_or(known[0])
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Toolbar {
    /// The newest section format that wrote it.
    pub version: u32,
    /// One of `POSITIONS`.
    pub position: String,
    /// Following: also show beside the caret when nothing is selected.
    pub follow_caret: bool,
    /// One of `ICON_SIZES`.
    pub icon_size: String,
    /// Names beside the icons.
    pub labels: bool,
    /// One of `ROWS`.
    pub rows: String,
    /// One of `BACKGROUNDS`.
    pub background: String,
    /// The buttons in order; `None` is the built-in list (`default_items`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub items: Option<Vec<Item>>,
    /// Where the floating palette was left (window points, top left).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub floating: Option<[f32; 2]>,
    #[serde(flatten)]
    pub extra: Extra,
}
impl Default for Toolbar {
    fn default() -> Self {
        Self {
            version: FORMAT,
            position: "top".into(),
            follow_caret: false,
            icon_size: "medium".into(),
            labels: false,
            rows: "overflow".into(),
            background: "subtle".into(),
            items: None,
            floating: None,
            extra: Extra::new(),
        }
    }
}

/// One toolbar entry: a button, a separator or a named group (a dropdown).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Item {
    /// `"button"`, `"separator"` or `"group"`. Kinds from a newer build are
    /// kept and not shown.
    pub kind: String,
    /// A button's command id (as the Hotkeys page stores it).
    #[serde(skip_serializing_if = "String::is_empty")]
    pub command: String,
    /// Shown in the toolbar (hidden items stay in the list).
    pub enabled: bool,
    /// A group's name, or the palette title a command had when it was added.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub title: String,
    /// A group's buttons.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub items: Vec<Item>,
    #[serde(flatten)]
    pub extra: Extra,
}
impl Default for Item {
    fn default() -> Self {
        Self {
            kind: "button".into(),
            command: String::new(),
            enabled: true,
            title: String::new(),
            items: Vec::new(),
            extra: Extra::new(),
        }
    }
}
impl Item {
    pub fn button(command: &str) -> Self {
        Self {
            command: command.to_owned(),
            ..Self::default()
        }
    }
    /// A command added from the palette, with the title it had then.
    pub fn command(command: &str, title: &str) -> Self {
        Self {
            command: command.to_owned(),
            title: title.to_owned(),
            ..Self::default()
        }
    }
    pub fn separator() -> Self {
        Self {
            kind: "separator".into(),
            ..Self::default()
        }
    }
    pub fn group(name: &str, items: Vec<Item>) -> Self {
        Self {
            kind: "group".into(),
            title: name.to_owned(),
            items,
            ..Self::default()
        }
    }
    pub fn is_button(&self) -> bool {
        self.kind == "button"
    }
    pub fn is_separator(&self) -> bool {
        self.kind == "separator"
    }
    pub fn is_group(&self) -> bool {
        self.kind == "group"
    }
}

/// The built-in buttons, in order. Ids are the palette's command ids;
/// `Toolbar(Menu(…))` are the built-in dropdowns.
pub const DEFAULT_LIST: &[&str] = &[
    "Toolbar(Undo)",
    "Toolbar(Redo)",
    "|",
    "Toolbar(Brush)",
    "Format(ClearFormatting)",
    "|",
    "Toolbar(Menu(Headings))",
    "|",
    "Format(Bold)",
    "Format(Italic)",
    "Format(Strike)",
    "Format(Highlight)",
    "Format(Code)",
    "Toolbar(Underline)",
    "Toolbar(Superscript)",
    "Toolbar(Subscript)",
    "|",
    "Toolbar(Menu(TextColor))",
    "Toolbar(Menu(Background))",
    "|",
    "Format(Bullet)",
    "Format(Numbered)",
    "Format(Checklist)",
    "Format(Indent)",
    "Format(Unindent)",
    "|",
    "Format(Quote)",
    "Toolbar(Menu(Callout))",
    "Format(CodeBlock)",
    "Math:Format(InlineMath),Format(MathBlock)",
    "Format(Rule)",
    "|",
    "Format(Link)",
    "Toolbar(Wikilink)",
    "Insert:Toolbar(Embed),Format(Table),Format(Footnote)",
    "|",
    "Alignment:Toolbar(Align(Left)),Toolbar(Align(Center)),Toolbar(Align(Right)),Toolbar(Align(Justify))",
    "|",
    "Focus",
    "Source",
];

/// The built-in list as items: `|` is a separator, `Name:a,b` a group.
pub fn default_items() -> Vec<Item> {
    DEFAULT_LIST
        .iter()
        .map(|entry| {
            if *entry == "|" {
                Item::separator()
            } else if let Some((name, list)) = entry.split_once(':').filter(|(n, _)| {
                // Command ids never hold a colon before their first bracket.
                !n.contains('(')
            }) {
                Item::group(name, list.split(',').map(Item::button).collect())
            } else {
                Item::button(entry)
            }
        })
        .collect()
}

impl Toolbar {
    /// The position word, read as the default when unknown.
    pub fn position(&self) -> &'static str {
        known(&self.position, &POSITIONS)
    }
    pub fn icon_size(&self) -> &'static str {
        match self.icon_size.as_str() {
            "small" => "small",
            "large" => "large",
            _ => "medium",
        }
    }
    pub fn rows(&self) -> &'static str {
        match self.rows.as_str() {
            "wrap" => "wrap",
            _ => "overflow",
        }
    }
    pub fn background(&self) -> &'static str {
        match self.background.as_str() {
            "none" => "none",
            "accent" => "accent",
            _ => "subtle",
        }
    }
    /// The buttons in order: the saved list, or the built-in one.
    pub fn items(&self) -> std::borrow::Cow<'_, [Item]> {
        match &self.items {
            Some(items) => std::borrow::Cow::Borrowed(items.as_slice()),
            None => std::borrow::Cow::Owned(default_items()),
        }
    }
    /// Mark the section as written by this build (a newer number stays).
    pub fn touch(&mut self) {
        self.version = self.version.max(FORMAT);
    }
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }
}

fn short(s: &str) -> bool {
    s.chars().count() <= MAX_TEXT && !s.contains('\0')
}

fn items_valid(items: &[Item], limit: usize, depth: usize) -> bool {
    items.len() <= limit
        && items.iter().all(|i| {
            short(&i.kind)
                && short(&i.command)
                && short(&i.title)
                && i.extra.len() <= 64
                && i.extra.keys().all(|k| short(k))
                && (i.items.is_empty()
                    || (depth < 2 && items_valid(&i.items, MAX_GROUP, depth + 1)))
        })
}

/// Structural bounds (values a newer build may write are accepted).
pub fn valid(t: &Toolbar) -> bool {
    [&t.position, &t.icon_size, &t.rows, &t.background]
        .into_iter()
        .all(|s| short(s))
        && t.items
            .as_deref()
            .is_none_or(|items| items_valid(items, MAX_ITEMS, 0))
        && t.floating
            .is_none_or(|[x, y]| x.is_finite() && y.is_finite() && x.abs() < 1e6 && y.abs() < 1e6)
        && t.extra.len() <= 200
        && t.extra.keys().all(|k| short(k))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    #[test]
    fn defaults_round_trip_and_older_files_read_as_defaults() {
        let t = Toolbar::default();
        assert!(valid(&t) && t.is_default());
        let text = serde_json::to_string(&t).unwrap();
        // The built-in list is not written: later builds can improve it.
        assert!(!text.contains("items") && !text.contains("floating"));
        let back: Toolbar = serde_json::from_str(&text).unwrap();
        assert_eq!(back, t);
        // A settings file from before the toolbar reads as the defaults.
        let old: crate::settings::Settings =
            serde_json::from_str(r#"{"version":1,"editor":{"spellcheck":false}}"#).unwrap();
        assert!(old.toolbar.is_default());
        assert_eq!(old.toolbar.position(), "top");
        // An older section without some fields fills them in.
        let partial: Toolbar = serde_json::from_str(r#"{"position":"floating"}"#).unwrap();
        assert_eq!(partial.position(), "floating");
        assert_eq!(
            (partial.icon_size(), partial.rows()),
            ("medium", "overflow")
        );
        assert_eq!(partial.items().len(), default_items().len());
        assert_eq!(partial.version, FORMAT);
    }

    #[test]
    fn newer_sections_keep_what_this_build_does_not_know() {
        let newer = r#"{
            "version": 4,
            "position": "bottom",
            "icon_size": "huge",
            "rows": "grid",
            "background": "glass",
            "haptics": true,
            "items": [
                {"kind": "button", "command": "Format(Bold)", "colour": "red"},
                {"kind": "spacer", "width": 12},
                {"kind": "group", "title": "Mine", "items": [{"command": "Future(Thing)"}]}
            ]
        }"#;
        let t: Toolbar = serde_json::from_str(newer).unwrap();
        assert!(valid(&t));
        // Unknown words read as the defaults here and stay as written.
        assert_eq!(t.position(), "top");
        assert_eq!(
            (t.icon_size(), t.rows(), t.background()),
            ("medium", "overflow", "subtle")
        );
        let items = t.items();
        assert!(items[0].is_button() && items[0].enabled);
        assert!(!items[1].is_button() && !items[1].is_separator() && !items[1].is_group());
        assert!(items[2].is_group() && items[2].items[0].is_button());
        let mut changed = t.clone();
        changed.labels = true;
        changed.touch();
        let out: Value = serde_json::to_value(&changed).unwrap();
        assert_eq!(out["version"], 4, "a newer number stays");
        assert_eq!(out["position"], "bottom");
        assert_eq!(out["haptics"], true);
        assert_eq!(out["items"][0]["colour"], "red");
        assert_eq!(out["items"][1]["kind"], "spacer");
        assert_eq!(out["items"][1]["width"], 12);
        assert_eq!(out["items"][2]["items"][0]["command"], "Future(Thing)");
        let again: Toolbar = serde_json::from_value(out).unwrap();
        assert_eq!(again, changed);
        // Inside the whole settings file too.
        let file = format!(r#"{{"version":1,"toolbar":{newer}}}"#);
        let s: crate::settings::Settings = serde_json::from_str(&file).unwrap();
        s.validate().unwrap();
        let out = serde_json::to_value(&s).unwrap();
        assert_eq!(out["toolbar"]["items"][1]["kind"], "spacer");
    }

    #[test]
    fn bounds_hold() {
        let mut t = Toolbar {
            items: Some(vec![Item::button("Format(Bold)"); MAX_ITEMS + 1]),
            ..Toolbar::default()
        };
        assert!(!valid(&t));
        t.items = Some(vec![Item::group(
            "g",
            vec![Item::separator(); MAX_GROUP + 1],
        )]);
        assert!(!valid(&t));
        t.items = Some(vec![Item::button(&"x".repeat(MAX_TEXT + 1))]);
        assert!(!valid(&t));
        t.items = None;
        t.floating = Some([f32::NAN, 0.0]);
        assert!(!valid(&t));
        t.floating = Some([120.0, 80.0]);
        assert!(valid(&t));
        let mut s = crate::settings::Settings::default();
        s.toolbar.items = Some(vec![Item::separator(); MAX_ITEMS + 1]);
        assert!(s.validate().is_err());
    }

    #[test]
    fn the_default_list_parses_into_buttons_separators_and_groups() {
        let items = default_items();
        assert_eq!(items[0], Item::button("Toolbar(Undo)"));
        assert!(items.iter().any(|i| i.is_separator()));
        let groups: Vec<&Item> = items.iter().filter(|i| i.is_group()).collect();
        assert_eq!(
            groups.iter().map(|g| g.title.as_str()).collect::<Vec<_>>(),
            ["Math", "Insert", "Alignment"]
        );
        assert_eq!(groups[2].items.len(), 4);
        assert_eq!(groups[2].items[1].command, "Toolbar(Align(Center))");
        // No two buttons share a command.
        let mut ids: Vec<&str> = items
            .iter()
            .flat_map(|i| std::iter::once(i).chain(&i.items))
            .filter(|i| i.is_button())
            .map(|i| i.command.as_str())
            .collect();
        let n = ids.len();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), n);
    }
}
