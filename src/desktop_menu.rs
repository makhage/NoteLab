//! Shell slice: the macOS menu bar's model, generated from the command
//! palette. Every item that runs a command takes the palette entry's
//! title (or a shorter menu title), its availability and the shortcut the
//! hotkeys table has in force (custom shortcuts included). A command the
//! palette does not list right now (a feature turned off, a slice not
//! built) leaves no item. Only the AppKit side (`desktop_appkit.rs`) knows
//! about NSMenu; this model is plain data and is tested as such.
use super::super::hotkeys::{Binding, Chord};
use super::super::palette::{Command, Entry};
use super::*;

/// What choosing an item does.
#[derive(Clone, Debug, PartialEq)]
pub(in crate::desktop) enum Action {
    /// Run a palette command (through the queue and `run_command`).
    Command(Command),
    /// A text-editing action, given to the focused text field as keys.
    Edit(EditKey),
    /// A standard AppKit action sent along the responder chain (About,
    /// Hide, Quit as a window close, Minimize).
    Standard(&'static str),
    /// Open a recent notebook (its index in the app's list).
    Recent(usize),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::desktop) enum EditKey {
    Undo,
    Redo,
    Cut,
    Copy,
    Paste,
    SelectAll,
}

/// One menu item; `action: None` is a separator, a non-empty `submenu`
/// makes a submenu.
#[derive(Clone, Debug, PartialEq)]
pub(in crate::desktop) struct Item {
    pub title: String,
    pub action: Option<Action>,
    pub chord: Option<Chord>,
    pub enabled: bool,
    pub submenu: Vec<Item>,
}

#[derive(Clone, Debug, PartialEq)]
pub(in crate::desktop) struct Menu {
    pub title: &'static str,
    pub items: Vec<Item>,
}

/// How a menu lists its items.
enum Spec {
    /// A palette command, with an optional shorter title.
    Cmd(Command, Option<&'static str>),
    /// Every palette command this picks, in palette order.
    Each(fn(&Command) -> bool),
    Edit(EditKey, &'static str, &'static str),
    Standard(&'static str, &'static str, &'static str),
    Recent,
    Submenu(&'static str, Vec<Spec>),
    Separator,
}

fn is_format(c: &Command) -> bool {
    matches!(c, Command::Format(_))
}

fn specs() -> Vec<(&'static str, Vec<Spec>)> {
    use super::super::editing::EditCommand as E;
    use super::super::workbench_view::Act as W;
    use super::super::write_folds::FoldCommand;
    use super::Cmd as S;
    use crate::workbench::Axis;
    use Spec::*;
    vec![
        (
            "Note Lab",
            vec![
                Standard("About Note Lab", "orderFrontStandardAboutPanel:", ""),
                Separator,
                Cmd(Command::Settings, Some("Settings…")),
                Separator,
                Standard("Hide Note Lab", "hide:", "⌘H"),
                Separator,
                Standard("Quit Note Lab", "performClose:", "⌘Q"),
            ],
        ),
        (
            "File",
            vec![
                Cmd(Command::NewNote, Some("New note")),
                Cmd(Command::NewTab, Some("New tab")),
                Cmd(Command::Workbench(W::OpenInWindow), Some("New window")),
                Separator,
                Cmd(Command::OpenFolder, Some("Open notebook…")),
                Submenu("Open recent", vec![Recent]),
                Cmd(Command::Shell(S::OpenFile), Some("Open file…")),
                Cmd(
                    Command::Shell(S::ManageNotebooks),
                    Some("Manage notebooks…"),
                ),
                Separator,
                Cmd(Command::Save, Some("Save")),
                Cmd(Command::CloseTab, Some("Close tab")),
                Separator,
                Cmd(Command::Export(false), Some("Export…")),
                // PDF slice: the native PDF export.
                Cmd(
                    Command::Pdf(super::pdf_export::PdfAct::Export),
                    Some("Export to PDF…"),
                ),
                Cmd(Command::Export(true), Some("Print…")),
            ],
        ),
        (
            "Edit",
            vec![
                Edit(EditKey::Undo, "Undo", "⌘Z"),
                Edit(EditKey::Redo, "Redo", "⇧⌘Z"),
                Separator,
                Edit(EditKey::Cut, "Cut", "⌘X"),
                Edit(EditKey::Copy, "Copy", "⌘C"),
                Edit(EditKey::Paste, "Paste", "⌘V"),
                Cmd(Command::Editing(E::PastePlain), Some("Paste as plain text")),
                Edit(EditKey::SelectAll, "Select all", "⌘A"),
                Separator,
                Cmd(Command::Find(false), Some("Find")),
                Cmd(Command::Find(true), Some("Replace")),
            ],
        ),
        ("Format", vec![Each(is_format)]),
        (
            "View",
            vec![
                Cmd(Command::Write, Some("Write")),
                Cmd(Command::Read, Some("Read")),
                Cmd(Command::Source, None),
                Cmd(Command::Graph, Some("Graph")),
                Separator,
                Cmd(Command::View(super::super::palette::VIEW_HIDE_LEFT), None),
                Cmd(Command::View(super::super::palette::VIEW_HIDE_RIGHT), None),
                Separator,
                Cmd(Command::Zoom(1), Some("Zoom in")),
                Cmd(Command::Zoom(-1), Some("Zoom out")),
                Cmd(Command::Zoom(0), Some("Actual size")),
                Cmd(Command::Shell(S::TextSize(1)), None),
                Cmd(Command::Shell(S::TextSize(-1)), None),
                Separator,
                Cmd(Command::Fold(FoldCommand::All), Some("Fold all")),
                Cmd(Command::Fold(FoldCommand::None), Some("Unfold all")),
                Separator,
                Cmd(Command::Present, Some("Start presentation")),
                Cmd(Command::Shell(S::FullScreen), Some("Full screen")),
            ],
        ),
        (
            "Go",
            vec![
                Cmd(Command::Shell(S::Back), Some("Back")),
                Cmd(Command::Shell(S::Forward), Some("Forward")),
                Separator,
                Cmd(Command::Search, Some("Quick switcher")),
                Cmd(Command::Daily(0), Some("Daily note")),
                Separator,
                Cmd(Command::Shell(S::NextTab), Some("Next tab")),
                Cmd(Command::Shell(S::PreviousTab), Some("Previous tab")),
            ],
        ),
        (
            "Window",
            vec![
                Standard("Minimize", "performMiniaturize:", "⌘M"),
                Separator,
                Cmd(Command::Workbench(W::Split(Axis::Row)), Some("Split right")),
                Cmd(
                    Command::Workbench(W::Split(Axis::Column)),
                    Some("Split down"),
                ),
                Cmd(
                    Command::Workbench(W::MoveToWindow),
                    Some("Move to new window"),
                ),
                Cmd(Command::Workbench(W::OnTop), None),
            ],
        ),
        (
            "Help",
            vec![
                Cmd(Command::Shell(S::Help), None),
                Cmd(Command::Shell(S::ReleaseNotes), None),
                Cmd(Command::Shell(S::DebugInfo), Some("Show debug info")),
                Cmd(Command::Shell(S::Reload), None),
            ],
        ),
    ]
}

fn chord(text: &str) -> Option<Chord> {
    (!text.is_empty()).then(|| Chord::parse(text)).flatten()
}

/// The menu bar for these palette entries (`ids` beside them) and shortcut
/// bindings, with the recent notebooks' paths for File ▸ Open recent.
pub(in crate::desktop) fn build(
    entries: &[Entry],
    ids: &[String],
    bound: &[Binding],
    recent: &[String],
) -> Vec<Menu> {
    let shortcut = |k: usize| {
        ids.get(k)
            .and_then(|id| bound.iter().find(|b| b.id == *id))
            .and_then(|b| b.chords.first().copied())
    };
    let command_item = |k: usize, title: Option<&str>| Item {
        title: title.map_or_else(|| entries[k].title.clone(), str::to_owned),
        action: Some(Action::Command(entries[k].command)),
        chord: shortcut(k),
        enabled: entries[k].unavailable.is_none(),
        submenu: Vec::new(),
    };
    fn items(
        specs: Vec<Spec>,
        entries: &[Entry],
        recent: &[String],
        command_item: &dyn Fn(usize, Option<&str>) -> Item,
    ) -> Vec<Item> {
        let mut out: Vec<Item> = Vec::new();
        for spec in specs {
            match spec {
                Spec::Cmd(command, title) => {
                    if let Some(k) = entries.iter().position(|e| e.command == command) {
                        out.push(command_item(k, title));
                    }
                }
                Spec::Each(pick) => {
                    for (k, e) in entries.iter().enumerate() {
                        if pick(&e.command) {
                            out.push(command_item(k, None));
                        }
                    }
                }
                Spec::Edit(key, title, keys) => out.push(Item {
                    title: title.into(),
                    action: Some(Action::Edit(key)),
                    chord: chord(keys),
                    enabled: true,
                    submenu: Vec::new(),
                }),
                Spec::Standard(title, selector, keys) => out.push(Item {
                    title: title.into(),
                    action: Some(Action::Standard(selector)),
                    chord: chord(keys),
                    enabled: true,
                    submenu: Vec::new(),
                }),
                Spec::Recent => {
                    for (i, path) in recent.iter().enumerate() {
                        let name = std::path::Path::new(path)
                            .file_name()
                            .map_or_else(|| path.clone(), |n| n.to_string_lossy().into_owned());
                        out.push(Item {
                            title: name,
                            action: Some(Action::Recent(i)),
                            chord: None,
                            enabled: std::path::Path::new(path).is_dir(),
                            submenu: Vec::new(),
                        });
                    }
                }
                Spec::Submenu(title, inner) => {
                    let submenu = items(inner, entries, recent, command_item);
                    out.push(Item {
                        title: title.into(),
                        action: None,
                        chord: None,
                        enabled: !submenu.is_empty(),
                        submenu: if submenu.is_empty() {
                            vec![Item {
                                title: "No recent notebooks".into(),
                                action: Some(Action::Standard("noop:")),
                                chord: None,
                                enabled: false,
                                submenu: Vec::new(),
                            }]
                        } else {
                            submenu
                        },
                    });
                }
                Spec::Separator => {
                    // No leading, trailing or doubled separators.
                    if out
                        .last()
                        .is_some_and(|i| i.action.is_some() || !i.submenu.is_empty())
                    {
                        out.push(Item {
                            title: String::new(),
                            action: None,
                            chord: None,
                            enabled: false,
                            submenu: Vec::new(),
                        });
                    }
                }
            }
        }
        while out
            .last()
            .is_some_and(|i| i.action.is_none() && i.submenu.is_empty())
        {
            out.pop();
        }
        out
    }
    specs()
        .into_iter()
        .map(|(title, specs)| Menu {
            title,
            items: items(specs, entries, recent, &command_item),
        })
        .filter(|m| !m.items.is_empty())
        .collect()
}

/// Every item that reaches the app (all but standard AppKit actions),
/// depth first: an item's tag is its index here.
pub(in crate::desktop) fn actions(menus: &[Menu]) -> Vec<Action> {
    fn walk(items: &[Item], out: &mut Vec<Action>) {
        for item in items {
            match &item.action {
                Some(Action::Standard(_)) | None => {}
                Some(a) => out.push(a.clone()),
            }
            walk(&item.submenu, out);
        }
    }
    let mut out = Vec::new();
    for m in menus {
        walk(&m.items, &mut out);
    }
    out
}

/// AppKit's modifier flags.
pub(in crate::desktop) const SHIFT: usize = 1 << 17;
pub(in crate::desktop) const CONTROL: usize = 1 << 18;
pub(in crate::desktop) const OPTION: usize = 1 << 19;
pub(in crate::desktop) const COMMAND: usize = 1 << 20;

/// An NSMenuItem key equivalent for a chord: (key, modifier mask), or
/// `None` for a key a menu cannot show.
pub(in crate::desktop) fn key_equivalent(chord: &Chord) -> Option<(String, usize)> {
    use egui::Key::*;
    let function = |n: u32| char::from_u32(0xF704 + n - 1).map(String::from);
    let key: String = match chord.key {
        ArrowUp => "\u{F700}".into(),
        ArrowDown => "\u{F701}".into(),
        ArrowLeft => "\u{F702}".into(),
        ArrowRight => "\u{F703}".into(),
        Tab => "\t".into(),
        Enter => "\r".into(),
        Space => " ".into(),
        Escape => "\u{1b}".into(),
        Backspace => "\u{8}".into(),
        Delete => "\u{7f}".into(),
        F1 => function(1)?,
        F2 => function(2)?,
        F3 => function(3)?,
        F4 => function(4)?,
        F5 => function(5)?,
        F6 => function(6)?,
        F7 => function(7)?,
        F8 => function(8)?,
        F9 => function(9)?,
        F10 => function(10)?,
        F11 => function(11)?,
        F12 => function(12)?,
        Plus | Equals => "=".into(),
        Minus => "-".into(),
        Comma => ",".into(),
        Period => ".".into(),
        Slash => "/".into(),
        Backslash => "\\".into(),
        Semicolon => ";".into(),
        Quote => "'".into(),
        Backtick => "`".into(),
        OpenBracket => "[".into(),
        CloseBracket => "]".into(),
        key => {
            let name = key.name();
            let mut chars = name.chars();
            match (chars.next(), chars.next()) {
                (Some(c), None) if c.is_ascii_alphanumeric() => c.to_ascii_lowercase().to_string(),
                _ => return None,
            }
        }
    };
    let mut mask = 0;
    for (on, bit) in [
        (chord.shift, SHIFT),
        (chord.ctrl, CONTROL),
        (chord.alt, OPTION),
        (chord.cmd, COMMAND),
    ] {
        if on {
            mask |= bit;
        }
    }
    Some((key, mask))
}

/// Give a text-editing action to the focused field as the keys it would
/// get, at the start of this frame (before any widget reads input).
pub(in crate::desktop) fn inject(ctx: &egui::Context, edit: EditKey) {
    let key = |key: egui::Key, shift: bool| egui::Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers {
            mac_cmd: true,
            command: true,
            shift,
            ..Default::default()
        },
    };
    let events = match edit {
        EditKey::Undo => vec![key(egui::Key::Z, false)],
        EditKey::Redo => vec![key(egui::Key::Z, true)],
        EditKey::Cut => vec![egui::Event::Cut],
        EditKey::Copy => vec![egui::Event::Copy],
        EditKey::SelectAll => vec![key(egui::Key::A, false)],
        EditKey::Paste => {
            match super::super::editing::clipboard_text(ctx)
                .filter(|t| t.len() <= crate::storage::MAX_NOTE_BYTES)
            {
                Some(text) => vec![egui::Event::Paste(text)],
                None => Vec::new(),
            }
        }
    };
    ctx.input_mut(|i| i.events.extend(events));
}

#[cfg(test)]
mod tests {
    use super::super::super::format::Format;
    use super::*;

    fn entry(
        command: Command,
        title: &str,
        shortcut: &'static str,
        unavailable: Option<&'static str>,
    ) -> Entry {
        Entry {
            command,
            title: title.into(),
            shortcut,
            unavailable,
        }
    }

    fn find<'a>(menus: &'a [Menu], menu: &str, title: &str) -> Option<&'a Item> {
        menus
            .iter()
            .find(|m| m.title == menu)?
            .items
            .iter()
            .find(|i| i.title == title)
    }

    #[test]
    fn the_menu_bar_follows_the_palette_titles_shortcuts_and_availability() {
        let entries = vec![
            entry(Command::NewNote, "New note", "⌘N", None),
            entry(Command::Settings, "Open settings", "⌘,", None),
            entry(
                Command::Format(Format::Bold),
                "Bold",
                "⌘B",
                Some("Switch to Write view to format"),
            ),
            entry(Command::Format(Format::Italic), "Italic", "⌘I", None),
            entry(
                Command::Graph,
                "Show Graph view",
                "",
                Some("This view is already showing"),
            ),
            entry(Command::Daily(0), "Open today's daily note", "", None),
            entry(Command::Find(false), "Find in this note", "⌘F", None),
        ];
        let ids: Vec<String> = [
            "NewNote",
            "Settings",
            "Format(Bold)",
            "Format(Italic)",
            "Graph",
            "Daily(0)",
            "Find(false)",
        ]
        .map(String::from)
        .to_vec();
        let builtins: Vec<(String, Vec<Chord>)> = entries
            .iter()
            .zip(&ids)
            .filter_map(|(e, id)| Some((id.clone(), vec![Chord::parse(e.shortcut)?])))
            .collect();
        // A custom second shortcut for Italic, and Bold's moved elsewhere.
        let mut custom = std::collections::BTreeMap::new();
        custom.insert("Format(Bold)".to_string(), vec!["Ctrl+Alt+B".to_string()]);
        custom.insert(
            "Format(Italic)".to_string(),
            vec!["Cmd+I".to_string(), "Ctrl+I".to_string()],
        );
        let bound = super::super::super::hotkeys::bindings(&builtins, &custom);
        let menus = build(&entries, &ids, &bound, &["/nowhere/Old notes".to_string()]);
        let titles: Vec<&str> = menus.iter().map(|m| m.title).collect();
        // Help has none of its commands in this list, so it is left out.
        assert_eq!(
            titles,
            ["Note Lab", "File", "Edit", "Format", "View", "Go", "Window"]
        );
        let settings = find(&menus, "Note Lab", "Settings…").unwrap();
        assert_eq!(settings.chord, Chord::parse("⌘,"));
        assert!(settings.enabled);
        let new = find(&menus, "File", "New note").unwrap();
        assert_eq!(new.chord, Chord::parse("⌘N"));
        assert_eq!(new.action, Some(Action::Command(Command::NewNote)));
        // The Format menu lists every formatting command by its palette title.
        let format = &menus.iter().find(|m| m.title == "Format").unwrap().items;
        assert_eq!(
            format.iter().map(|i| i.title.as_str()).collect::<Vec<_>>(),
            ["Bold", "Italic"]
        );
        assert!(!format[0].enabled, "unavailable commands are disabled");
        assert_eq!(
            format[0].chord,
            Chord::parse("Ctrl+Alt+B"),
            "custom shortcuts win"
        );
        assert_eq!(format[1].chord, Chord::parse("⌘I"));
        let graph = find(&menus, "View", "Graph").unwrap();
        assert!(!graph.enabled && graph.chord.is_none());
        assert_eq!(
            find(&menus, "Go", "Daily note").unwrap().action,
            Some(Action::Command(Command::Daily(0)))
        );
        assert_eq!(
            find(&menus, "Edit", "Find").unwrap().chord,
            Chord::parse("⌘F")
        );
        assert_eq!(
            find(&menus, "Edit", "Copy").unwrap().action,
            Some(Action::Edit(EditKey::Copy))
        );
        // Commands the palette does not list leave no item (and no doubled
        // or trailing separators).
        assert!(find(&menus, "File", "Close tab").is_none());
        for m in &menus {
            let seps: Vec<bool> = m
                .items
                .iter()
                .map(|i| i.action.is_none() && i.submenu.is_empty())
                .collect();
            assert!(!seps.first().copied().unwrap_or(false), "{}", m.title);
            assert!(!seps.last().copied().unwrap_or(false), "{}", m.title);
            assert!(!seps.windows(2).any(|w| w[0] && w[1]), "{}", m.title);
        }
        // Open recent lists notebooks; a missing folder is disabled.
        let recent = find(&menus, "File", "Open recent").unwrap();
        assert_eq!(recent.submenu[0].title, "Old notes");
        assert!(!recent.submenu[0].enabled);
        // Tags are the items' order, depth first.
        let all = actions(&menus);
        assert_eq!(
            all.iter()
                .filter(|a| **a == Action::Command(Command::Format(Format::Italic)))
                .count(),
            1
        );
        assert!(all.contains(&Action::Recent(0)));
        assert!(!all.iter().any(|a| matches!(a, Action::Standard(_))));
    }

    #[test]
    fn chords_become_key_equivalents() {
        let k = |t: &str| key_equivalent(&Chord::parse(t).unwrap()).unwrap();
        assert_eq!(k("⌘B"), ("b".into(), COMMAND));
        assert_eq!(k("⇧⌘K"), ("k".into(), COMMAND | SHIFT));
        assert_eq!(k("⌃⌥⌘1"), ("1".into(), COMMAND | CONTROL | OPTION));
        assert_eq!(k("⌘,"), (",".into(), COMMAND));
        assert_eq!(k("⌘["), ("[".into(), COMMAND));
        assert_eq!(k("⌥Up"), ("\u{F700}".into(), OPTION));
        assert_eq!(k("F6"), ("\u{F709}".into(), 0));
        assert_eq!(k("⌃Tab"), ("\t".into(), CONTROL));
        assert_eq!(k("⌘+"), ("=".into(), COMMAND));
    }
}
