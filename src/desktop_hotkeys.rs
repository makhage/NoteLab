//! Keyboard shortcuts for palette commands (settings slice).
//!
//! A shortcut is a `Chord`: modifiers plus one key, written in settings as
//! `Cmd+Shift+K` and shown the macOS way (`⇧⌘K`). Every palette command has
//! an id (its `Command` written out, with names for notes, canvases and
//! workspaces). Custom shortcuts live in settings by id; a command listed
//! there replaces its built-in shortcut, and a command listed with none has
//! it removed. Custom shortcuts are matched before any other key handling
//! and run through the palette's `run_command`; a built-in shortcut that was
//! replaced or removed is swallowed so it no longer acts.
use super::palette::{Command, Entry};
use super::*;
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) struct Chord {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    pub cmd: bool,
    pub key: egui::Key,
}

/// Modifier words accepted when reading a chord, lowercase.
const WORDS: [(&str, u8); 9] = [
    ("cmd", 3),
    ("command", 3),
    ("ctrl", 0),
    ("control", 0),
    ("alt", 1),
    ("option", 1),
    ("opt", 1),
    ("shift", 2),
    ("super", 3),
];

impl Chord {
    /// `Cmd+Shift+K`, `⇧⌘K`, `Option-Up`, `⌘+`, `Ctrl+Alt+F5`, …
    pub fn parse(text: &str) -> Option<Self> {
        let mut mods = [false; 4];
        let mut rest = text.trim();
        loop {
            if let Some(c) = rest.chars().next() {
                let slot = match c {
                    '⌃' => Some(0),
                    '⌥' => Some(1),
                    '⇧' => Some(2),
                    '⌘' => Some(3),
                    _ => None,
                };
                if let Some(slot) = slot {
                    mods[slot] = true;
                    rest = &rest[c.len_utf8()..];
                    continue;
                }
            }
            let lower = rest.to_ascii_lowercase();
            let word = WORDS.iter().find(|(w, _)| {
                lower.starts_with(w)
                    && matches!(lower.as_bytes().get(w.len()), Some(b'+' | b'-'))
                    && rest.len() > w.len() + 1
            });
            match word {
                Some((w, slot)) => {
                    mods[*slot as usize] = true;
                    rest = &rest[w.len() + 1..];
                }
                None => break,
            }
        }
        let key = egui::Key::from_name(rest.trim())
            .or_else(|| egui::Key::from_name(&rest.trim().to_ascii_uppercase()))?;
        Some(Self {
            ctrl: mods[0],
            alt: mods[1],
            shift: mods[2],
            cmd: mods[3],
            key,
        })
    }
    /// The settings spelling: `Ctrl+Alt+Shift+Cmd+Key`.
    pub fn canonical(&self) -> String {
        let mut out = String::new();
        for (on, word) in [
            (self.ctrl, "Ctrl+"),
            (self.alt, "Alt+"),
            (self.shift, "Shift+"),
            (self.cmd, "Cmd+"),
        ] {
            if on {
                out.push_str(word);
            }
        }
        out.push_str(self.key.name());
        out
    }
    /// How the chord reads on a Mac: `⌃⌥⇧⌘K`.
    pub fn label(&self) -> String {
        let mut out = String::new();
        for (on, mark) in [
            (self.ctrl, '⌃'),
            (self.alt, '⌥'),
            (self.shift, '⇧'),
            (self.cmd, '⌘'),
        ] {
            if on {
                out.push(mark);
            }
        }
        out.push_str(match self.key {
            egui::Key::ArrowUp => "↑",
            egui::Key::ArrowDown => "↓",
            egui::Key::ArrowLeft => "←",
            egui::Key::ArrowRight => "→",
            egui::Key::Space => "Space",
            egui::Key::Enter => "Return",
            key => key.symbol_or_name(),
        });
        out
    }
    /// The chord a key event makes.
    pub fn from_event(key: egui::Key, m: egui::Modifiers) -> Self {
        Self {
            ctrl: m.ctrl,
            alt: m.alt,
            shift: m.shift,
            cmd: m.mac_cmd || (m.command && !m.ctrl),
            key,
        }
    }
    fn is_function_key(&self) -> bool {
        use egui::Key::*;
        matches!(
            self.key,
            F1 | F2
                | F3
                | F4
                | F5
                | F6
                | F7
                | F8
                | F9
                | F10
                | F11
                | F12
                | F13
                | F14
                | F15
                | F16
                | F17
                | F18
                | F19
                | F20
        )
    }
}

/// Chords that stay with editing, the window or navigation, with what they do.
const RESERVED: [(&str, &str); 18] = [
    ("Cmd+C", "Copy"),
    ("Cmd+X", "Cut"),
    ("Cmd+V", "Paste"),
    ("Cmd+A", "Select all"),
    ("Cmd+Z", "Undo"),
    ("Shift+Cmd+Z", "Redo"),
    ("Cmd+Y", "Redo"),
    ("Cmd+Q", "Quit"),
    ("Cmd+H", "Hide Note Lab"),
    ("Cmd+M", "Minimize"),
    ("Cmd+P", "The command palette"),
    ("Cmd+D", "Select the next match"),
    ("Cmd+OpenBracket", "Back"),
    ("Cmd+CloseBracket", "Forward"),
    ("Alt+Cmd+Up", "Add a caret above"),
    ("Alt+Cmd+Down", "Add a caret below"),
    ("Cmd+Tab", "Switch apps"),
    ("Cmd+Space", "Spotlight"),
];

/// Why a chord cannot be a shortcut at all, if it cannot.
pub(super) fn refused(chord: &Chord) -> Option<String> {
    if let Some((_, what)) = RESERVED
        .iter()
        .find(|(text, _)| Chord::parse(text).as_ref() == Some(chord))
    {
        return Some(format!("{} is kept for {what}.", chord.label()));
    }
    if !(chord.cmd || chord.ctrl || chord.alt || chord.is_function_key()) {
        return Some(format!(
            "{} alone would type text. Hold ⌘, ⌃ or ⌥ with it (function keys work alone).",
            chord.label()
        ));
    }
    use egui::Key::*;
    if matches!(chord.key, Escape | Tab | Backspace | Delete | Enter) && !chord.cmd && !chord.ctrl {
        return Some(format!("{} moves through the window.", chord.label()));
    }
    None
}

/// A palette command's shortcuts in force, and whether they are its own
/// (built-in) or chosen in settings.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Binding {
    pub id: String,
    pub chords: Vec<Chord>,
    pub custom: bool,
}

/// The shortcuts in force: each command's built-in chords unless settings
/// list it (then exactly the parseable chords listed there). Commands only
/// in settings (not built in) keep their custom chords too.
pub(super) fn bindings(
    builtins: &[(String, Vec<Chord>)],
    custom: &BTreeMap<String, Vec<String>>,
) -> Vec<Binding> {
    let mut out: Vec<Binding> = builtins
        .iter()
        .map(|(id, chords)| match custom.get(id) {
            Some(listed) => Binding {
                id: id.clone(),
                chords: listed.iter().filter_map(|c| Chord::parse(c)).collect(),
                custom: true,
            },
            None => Binding {
                id: id.clone(),
                chords: chords.clone(),
                custom: false,
            },
        })
        .collect();
    for (id, listed) in custom {
        if !builtins.iter().any(|(b, _)| b == id) {
            out.push(Binding {
                id: id.clone(),
                chords: listed.iter().filter_map(|c| Chord::parse(c)).collect(),
                custom: true,
            });
        }
    }
    out
}

/// Another command that already uses `chord`: (its id, whether the use is
/// a custom shortcut rather than a built-in one).
pub(super) fn conflict(bindings: &[Binding], id: &str, chord: &Chord) -> Option<(String, bool)> {
    bindings
        .iter()
        .find(|b| b.id != id && b.chords.contains(chord))
        .map(|b| (b.id.clone(), b.custom))
}

/// Give `id` exactly `chord` (or no shortcut, with `None`), taking the
/// chord away from any other command that had it.
pub(super) fn assign(
    builtins: &[(String, Vec<Chord>)],
    custom: &mut BTreeMap<String, Vec<String>>,
    id: &str,
    chord: Option<Chord>,
) {
    if let Some(chord) = chord {
        for b in bindings(builtins, custom) {
            if b.id != id && b.chords.contains(&chord) {
                let kept = b
                    .chords
                    .iter()
                    .filter(|c| **c != chord)
                    .map(Chord::canonical)
                    .collect();
                custom.insert(b.id, kept);
            }
        }
    }
    custom.insert(id.to_owned(), chord.iter().map(Chord::canonical).collect());
    tidy(builtins, custom);
}

/// Shell slice: give `id` one more chord (its others stay, up to
/// `MAX_CHORDS`), taking the chord away from any other command that had it.
pub(super) fn add_chord(
    builtins: &[(String, Vec<Chord>)],
    custom: &mut BTreeMap<String, Vec<String>>,
    id: &str,
    chord: Chord,
) {
    let mut own: Vec<Chord> = bindings(builtins, custom)
        .into_iter()
        .find(|b| b.id == id)
        .map(|b| b.chords)
        .unwrap_or_default();
    if own.contains(&chord) {
        return;
    }
    own.truncate(crate::settings::MAX_CHORDS - 1);
    for b in bindings(builtins, custom) {
        if b.id != id && b.chords.contains(&chord) {
            let kept = b
                .chords
                .iter()
                .filter(|c| **c != chord)
                .map(Chord::canonical)
                .collect();
            custom.insert(b.id, kept);
        }
    }
    own.push(chord);
    custom.insert(id.to_owned(), own.iter().map(Chord::canonical).collect());
    tidy(builtins, custom);
}

/// Shell slice: the Hotkeys page's filters.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Filter {
    #[default]
    All,
    Assigned,
    Unassigned,
    /// Changed by the user.
    Changed,
    /// Sharing a chord with another command.
    Conflicts,
}

/// Whether the command `id` shows under `filter`.
pub(super) fn shown(bound: &[Binding], id: &str, filter: Filter) -> bool {
    let b = bound.iter().find(|b| b.id == id);
    let chords = b.map_or(&[][..], |b| b.chords.as_slice());
    match filter {
        Filter::All => true,
        Filter::Assigned => !chords.is_empty(),
        Filter::Unassigned => chords.is_empty(),
        Filter::Changed => b.is_some_and(|b| b.custom),
        Filter::Conflicts => chords.iter().any(|c| conflict(bound, id, c).is_some()),
    }
}

/// Back to the built-in shortcut, taking it from any command given it since.
pub(super) fn reset(
    builtins: &[(String, Vec<Chord>)],
    custom: &mut BTreeMap<String, Vec<String>>,
    id: &str,
) {
    custom.remove(id);
    let own: Vec<Chord> = builtins
        .iter()
        .find(|(b, _)| b == id)
        .map(|(_, chords)| chords.clone())
        .unwrap_or_default();
    for (other, listed) in custom.iter_mut() {
        if other != id {
            listed.retain(|c| Chord::parse(c).is_none_or(|c| !own.contains(&c)));
        }
    }
    tidy(builtins, custom);
}

/// Drop entries that only repeat a command's built-in shortcuts, so a
/// command reset by hand reads as built-in again. Unknown ids stay.
fn tidy(builtins: &[(String, Vec<Chord>)], custom: &mut BTreeMap<String, Vec<String>>) {
    custom.retain(|id, listed| {
        let parsed: Vec<Chord> = listed.iter().filter_map(|c| Chord::parse(c)).collect();
        match builtins.iter().find(|(b, _)| b == id) {
            Some((_, own)) => !(parsed.len() == listed.len() && parsed == *own),
            None => true,
        }
    });
}

/// A stable id for a palette command: the command written out, with the
/// note, canvas, base or workspace name in place of a list position.
pub(super) fn command_id(
    command: Command,
    notes: Option<&[Note]>,
    canvases: &[String],
    workspaces: &[String],
    bases: &[String],
) -> String {
    match command {
        Command::Template(i) => match notes.and_then(|n| n.get(i)) {
            Some(n) => format!("Template({:?})", n.path),
            None => format!("{command:?}"),
        },
        Command::OpenCanvas(i) => match canvases.get(i) {
            Some(path) => format!("OpenCanvas({path:?})"),
            None => format!("{command:?}"),
        },
        Command::OpenBase(i) => match bases.get(i) {
            Some(path) => format!("OpenBase({path:?})"),
            None => format!("{command:?}"),
        },
        Command::OpenWorkspace(i) => match workspaces.get(i) {
            Some(name) => format!("OpenWorkspace({name:?})"),
            None => format!("{command:?}"),
        },
        Command::DeleteWorkspace(i) => match workspaces.get(i) {
            Some(name) => format!("DeleteWorkspace({name:?})"),
            None => format!("{command:?}"),
        },
        // Session slice: ids written out (`Act::id`), never list positions.
        Command::Workbench(act) => act.id(),
        // Shell slice: the same.
        Command::Shell(cmd) => cmd.id(),
        other => format!("{other:?}"),
    }
}

/// The palette right now, with each entry's id.
pub(super) struct Listing {
    pub entries: Vec<Entry>,
    pub ids: Vec<String>,
}

/// What pressing keys in the Hotkeys page is doing.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Capture {
    /// Waiting for the chord for this command (id, title).
    Waiting(String, String),
    /// A chord was pressed; it is in use elsewhere or refused.
    Pressed {
        id: String,
        title: String,
        chord: Chord,
        /// The other command's title and whether its use is custom.
        conflict: Option<(String, String)>,
        refused: Option<String>,
    },
}

impl NoteLabApp {
    /// Every palette command now, with ids (titles follow the current state).
    pub(super) fn palette_listing(&mut self, ctx: &egui::Context) -> Listing {
        let entries = self.current_entries(ctx);
        let canvases = self.canvas_list(ctx);
        let workspaces = self.workspace_names(ctx);
        let bases = self.base_list(ctx);
        let notes = self.snapshot.clone();
        let ids = entries
            .iter()
            .map(|e| {
                command_id(
                    e.command,
                    notes.as_ref().map(|s| s.notes.as_slice()),
                    &canvases,
                    &workspaces,
                    &bases,
                )
            })
            .collect();
        Listing { entries, ids }
    }

    /// Built-in shortcuts by command id, read once from the palette.
    pub(super) fn builtin_shortcuts(
        &mut self,
        ctx: &egui::Context,
    ) -> Arc<Vec<(String, Vec<Chord>)>> {
        if let Some(table) = self.notebook_settings.builtins.clone() {
            return table;
        }
        let listing = self.palette_listing(ctx);
        let table: Vec<(String, Vec<Chord>)> = listing
            .entries
            .iter()
            .zip(listing.ids)
            .filter_map(|(e, id)| Some((id, vec![Chord::parse(e.shortcut)?])))
            .collect();
        let table = Arc::new(table);
        self.notebook_settings.builtins = Some(table.clone());
        table
    }

    /// Shortcut text for palette entries whose shortcuts were changed in
    /// settings (empty when none were).
    pub(super) fn custom_shortcut_labels(
        &mut self,
        ctx: &egui::Context,
        entries: &[Entry],
    ) -> Vec<(Command, String)> {
        if self.notebook_settings.settings.hotkeys.is_empty() {
            return Vec::new();
        }
        let canvases = self.canvas_list(ctx);
        let workspaces = self.workspace_names(ctx);
        let bases = self.base_list(ctx);
        let notes = self.snapshot.clone();
        let custom = &self.notebook_settings.settings.hotkeys;
        entries
            .iter()
            .filter_map(|e| {
                let id = command_id(
                    e.command,
                    notes.as_ref().map(|s| s.notes.as_slice()),
                    &canvases,
                    &workspaces,
                    &bases,
                );
                let listed = custom.get(&id)?;
                let text = listed
                    .iter()
                    .filter_map(|c| Chord::parse(c))
                    .map(|c| c.label())
                    .collect::<Vec<_>>()
                    .join("  ");
                Some((e.command, text))
            })
            .collect()
    }

    /// Before any other key handling: the Hotkeys page's chord capture,
    /// custom shortcuts (run through `run_command`), replaced built-in
    /// shortcuts (swallowed), and ⌘, for Settings.
    pub(super) fn hotkey_keys(&mut self, ctx: &egui::Context) {
        if self.vault.is_none() {
            return;
        }
        let presses: Vec<(egui::Event, Chord)> = ctx.input(|i| {
            i.events
                .iter()
                .filter_map(|e| match e {
                    egui::Event::Key {
                        key,
                        pressed: true,
                        modifiers,
                        ..
                    } => Some((e.clone(), Chord::from_event(*key, *modifiers))),
                    _ => None,
                })
                .collect()
        });
        if self.capture_chord(ctx, &presses) {
            return;
        }
        if presses.is_empty() || self.hotkeys_blocked(ctx) {
            return;
        }
        let custom = &self.notebook_settings.settings.hotkeys;
        let settings_chord = Chord::parse("Cmd+Comma");
        let wanted = |c: &Chord| !custom.is_empty() || Some(*c) == settings_chord;
        if !presses.iter().any(|(_, c)| wanted(c)) {
            return;
        }
        let builtins = self.builtin_shortcuts(ctx);
        let bound = bindings(&builtins, &self.notebook_settings.settings.hotkeys);
        for (event, chord) in presses {
            let Some(binding) = bound.iter().find(|b| b.chords.contains(&chord)) else {
                // A built-in chord its command no longer uses does nothing.
                if builtins.iter().any(|(_, own)| own.contains(&chord)) {
                    consume(ctx, &event);
                }
                continue;
            };
            if !binding.custom && binding.id != format!("{:?}", Command::Settings) {
                // Built-in and unchanged: its own handler acts on it.
                continue;
            }
            consume(ctx, &event);
            let listing = self.palette_listing(ctx);
            let Some(k) = listing.ids.iter().position(|id| *id == binding.id) else {
                continue;
            };
            let entry = &listing.entries[k];
            match entry.unavailable {
                None => self.run_command(ctx, entry.command),
                Some(why) => self.notice = Some(format!("{}: {why}.", entry.title)),
            }
        }
    }

    /// Whether a modal step owns the keyboard (the same rule as the palette).
    fn hotkeys_blocked(&self, ctx: &egui::Context) -> bool {
        self.new_note.is_some()
            || self.new_notebook.is_some()
            || self.history.is_some()
            || self.pin_manager
            || self.leave.is_some()
            || self.recovery_open
            || self.reload_note.is_some()
            || super::palette::is_open(ctx)
    }

    /// While the Hotkeys page waits for a chord, the next key press is the
    /// chord (Escape cancels). Returns whether keys were taken.
    fn capture_chord(&mut self, ctx: &egui::Context, presses: &[(egui::Event, Chord)]) -> bool {
        let (id, title) = match self.notebook_settings.capture.clone() {
            Some(Capture::Waiting(id, title)) | Some(Capture::Pressed { id, title, .. }) => {
                (id, title)
            }
            None => return false,
        };
        // Typing must not reach a field while a chord is captured.
        ctx.input_mut(|i| {
            i.events
                .retain(|e| !matches!(e, egui::Event::Text(_) | egui::Event::Paste(_)))
        });
        let Some((_, chord)) = presses.iter().find(|(_, c)| {
            !matches!(c.key, egui::Key::Escape) || c.cmd || c.ctrl || c.alt || c.shift
        }) else {
            if presses.iter().any(|(_, c)| c.key == egui::Key::Escape) {
                for (event, _) in presses {
                    consume(ctx, event);
                }
                self.notebook_settings.capture = None;
            }
            return true;
        };
        for (event, _) in presses {
            consume(ctx, event);
        }
        let refusal = refused(chord);
        let builtins = self.builtin_shortcuts(ctx);
        let bound = bindings(&builtins, &self.notebook_settings.settings.hotkeys);
        let clash = conflict(&bound, &id, chord).map(|(other, custom)| {
            let listing = self.palette_listing(ctx);
            let name = listing
                .ids
                .iter()
                .position(|i| *i == other)
                .map_or(other.clone(), |k| listing.entries[k].title.clone());
            let kind = if custom { "custom" } else { "built-in" };
            (name, kind.to_owned())
        });
        if refusal.is_none() && clash.is_none() {
            self.notebook_settings.capture = None;
            self.set_hotkey(ctx, &id, Some(*chord));
        } else {
            self.notebook_settings.capture = Some(Capture::Pressed {
                id,
                title,
                chord: *chord,
                conflict: clash,
                refused: refusal,
            });
        }
        true
    }

    /// Give a command a shortcut (or none) and save. Shell slice: after
    /// "Add", the chord joins the command's others instead.
    pub(super) fn set_hotkey(&mut self, ctx: &egui::Context, id: &str, chord: Option<Chord>) {
        let builtins = self.builtin_shortcuts(ctx);
        let mut next = self.notebook_settings.settings.clone();
        match chord {
            Some(chord) if std::mem::take(&mut self.notebook_settings.capture_add) => {
                add_chord(&builtins, &mut next.hotkeys, id, chord)
            }
            _ => assign(&builtins, &mut next.hotkeys, id, chord),
        }
        self.change_settings(ctx, next);
    }

    pub(super) fn reset_hotkey(&mut self, ctx: &egui::Context, id: &str) {
        let builtins = self.builtin_shortcuts(ctx);
        let mut next = self.notebook_settings.settings.clone();
        reset(&builtins, &mut next.hotkeys, id);
        self.change_settings(ctx, next);
    }
}

fn consume(ctx: &egui::Context, event: &egui::Event) {
    ctx.input_mut(|i| {
        if let Some(k) = i.events.iter().position(|e| e == event) {
            i.events.remove(k);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::Key;

    fn c(text: &str) -> Chord {
        Chord::parse(text).unwrap_or_else(|| panic!("{text}"))
    }

    #[test]
    fn chords_parse_in_every_spelling_and_print_canonically() {
        let k = c("Cmd+Shift+K");
        assert_eq!(
            (k.cmd, k.shift, k.alt, k.ctrl, k.key),
            (true, true, false, false, Key::K)
        );
        assert_eq!(c("⇧⌘K"), k);
        assert_eq!(c("shift+cmd+k"), k);
        assert_eq!(c("Command-Shift-K"), k);
        assert_eq!(k.canonical(), "Shift+Cmd+K");
        assert_eq!(k.label(), "⇧⌘K");
        assert_eq!(
            c("Option-Up"),
            Chord {
                alt: true,
                ..c("Up")
            }
        );
        assert_eq!(c("Option-Up").label(), "⌥↑");
        assert_eq!(c("⌘+").key, Key::Plus);
        assert_eq!(c("Cmd++").key, Key::Plus);
        assert_eq!(c("⌘−").key, Key::Minus);
        assert_eq!(c("Cmd+-").key, Key::Minus);
        assert_eq!(c("⌘,").key, Key::Comma);
        assert_eq!(
            c("Ctrl+Alt+F5"),
            Chord {
                ctrl: true,
                alt: true,
                ..c("F5")
            }
        );
        assert_eq!(c("⌥⌘F").canonical(), "Alt+Cmd+F");
        for bad in ["", "Cmd+", "Cmd+Shift", "Hyper+K", "⌘KK", "Cmd+Nope"] {
            assert!(Chord::parse(bad).is_none(), "{bad}");
        }
        // Every key egui knows survives the settings spelling.
        for key in Key::ALL {
            let chord = Chord {
                ctrl: false,
                alt: true,
                shift: false,
                cmd: true,
                key: *key,
            };
            assert_eq!(Chord::parse(&chord.canonical()), Some(chord), "{key:?}");
        }
        // Key events, as egui reports them on a Mac and in tests.
        let mac = egui::Modifiers {
            mac_cmd: true,
            command: true,
            shift: true,
            ..Default::default()
        };
        assert_eq!(Chord::from_event(Key::K, mac), k);
        assert_eq!(
            Chord::from_event(Key::K, egui::Modifiers::COMMAND | egui::Modifiers::SHIFT),
            k
        );
        let ctrl = Chord::from_event(Key::K, egui::Modifiers::CTRL);
        assert!(ctrl.ctrl && !ctrl.cmd);
    }

    #[test]
    fn typing_editing_and_window_keys_are_refused() {
        assert!(refused(&c("K")).is_some());
        assert!(refused(&c("Shift+K")).is_some());
        assert!(refused(&c("Cmd+C")).unwrap().contains("Copy"));
        assert!(refused(&c("Shift+Cmd+Z")).is_some());
        assert!(refused(&c("Cmd+OpenBracket")).is_some());
        assert!(refused(&c("Tab")).is_some());
        assert!(refused(&c("Alt+Enter")).is_some());
        assert!(refused(&c("F6")).is_none());
        assert!(refused(&c("Cmd+J")).is_none());
        assert!(refused(&c("Ctrl+Shift+G")).is_none());
        assert!(refused(&c("Alt+Cmd+J")).is_none());
    }

    fn builtins() -> Vec<(String, Vec<Chord>)> {
        vec![
            ("Search".into(), vec![c("Cmd+K")]),
            ("Format(Bold)".into(), vec![c("Cmd+B")]),
            ("Focus".into(), vec![c("Shift+Cmd+F")]),
        ]
    }

    #[test]
    fn conflicts_are_found_and_assigning_moves_the_chord() {
        let builtins = builtins();
        let mut custom = BTreeMap::new();
        let bound = bindings(&builtins, &custom);
        assert_eq!(
            conflict(&bound, "Graph", &c("Cmd+K")),
            Some(("Search".into(), false))
        );
        assert_eq!(conflict(&bound, "Search", &c("Cmd+K")), None);
        assert_eq!(conflict(&bound, "Graph", &c("Cmd+J")), None);
        // A new chord for a command with none built in.
        assign(&builtins, &mut custom, "Graph", Some(c("Cmd+J")));
        assert_eq!(custom["Graph"], vec!["Cmd+J".to_string()]);
        let bound = bindings(&builtins, &custom);
        assert_eq!(
            conflict(&bound, "Search", &c("Cmd+J")),
            Some(("Graph".into(), true))
        );
        // Taking Search's built-in chord removes it from Search.
        assign(&builtins, &mut custom, "Read", Some(c("Cmd+K")));
        assert_eq!(custom["Search"], Vec::<String>::new());
        assert_eq!(custom["Read"], vec!["Cmd+K".to_string()]);
        let bound = bindings(&builtins, &custom);
        let search = bound.iter().find(|b| b.id == "Search").unwrap();
        assert!(search.chords.is_empty() && search.custom);
        // Replacing a command's chord; removing it; resetting it.
        assign(&builtins, &mut custom, "Format(Bold)", Some(c("Cmd+J")));
        assert_eq!(custom["Format(Bold)"], vec!["Cmd+J".to_string()]);
        assert_eq!(custom["Graph"], Vec::<String>::new());
        assign(&builtins, &mut custom, "Focus", None);
        assert_eq!(custom["Focus"], Vec::<String>::new());
        reset(&builtins, &mut custom, "Search");
        assert!(!custom.contains_key("Search"));
        // Search's own chord is taken back from the command given it.
        assert_eq!(custom["Read"], Vec::<String>::new());
        // Giving a command back exactly its own chord reads as built-in.
        assign(&builtins, &mut custom, "Focus", Some(c("⇧⌘F")));
        assert!(!custom.contains_key("Focus"));
        // Commands this build does not know keep their shortcuts.
        custom.insert("Future".into(), vec!["Cmd+Hyper+J".into()]);
        assign(&builtins, &mut custom, "Search", Some(c("Cmd+L")));
        assert_eq!(custom["Future"], vec!["Cmd+Hyper+J".to_string()]);
    }

    #[test]
    fn several_chords_per_command_and_the_page_filters() {
        let builtins = builtins();
        let mut custom = BTreeMap::new();
        // A second chord keeps the first.
        add_chord(&builtins, &mut custom, "Format(Bold)", c("Ctrl+Alt+B"));
        assert_eq!(
            custom["Format(Bold)"],
            vec!["Cmd+B".to_string(), "Ctrl+Alt+B".into()]
        );
        let bound = bindings(&builtins, &custom);
        let bold = bound.iter().find(|b| b.id == "Format(Bold)").unwrap();
        assert_eq!(bold.chords, vec![c("⌘B"), c("⌃⌥B")]);
        // Adding a chord another command has takes it from that command.
        add_chord(&builtins, &mut custom, "Format(Bold)", c("Cmd+K"));
        assert_eq!(custom["Search"], Vec::<String>::new());
        assert_eq!(custom["Format(Bold)"].len(), 3);
        // At most MAX_CHORDS, the newest kept; adding one it has does nothing.
        add_chord(&builtins, &mut custom, "Format(Bold)", c("F7"));
        add_chord(&builtins, &mut custom, "Format(Bold)", c("F8"));
        assert_eq!(custom["Format(Bold)"].len(), crate::settings::MAX_CHORDS);
        assert_eq!(custom["Format(Bold)"].last().unwrap(), "F8");
        add_chord(&builtins, &mut custom, "Format(Bold)", c("F8"));
        assert_eq!(custom["Format(Bold)"].len(), crate::settings::MAX_CHORDS);
        // The settings format holds the list as written, and it validates.
        let mut s = crate::settings::Settings::default();
        s.hotkeys = custom.clone();
        s.validate().unwrap();
        // Filters.
        custom.insert("Read".into(), vec!["Cmd+J".into()]);
        custom.insert("Graph".into(), vec!["Cmd+J".into()]);
        let bound = bindings(&builtins, &custom);
        assert!(shown(&bound, "Focus", Filter::Assigned));
        assert!(!shown(&bound, "Focus", Filter::Changed));
        assert!(shown(&bound, "Search", Filter::Unassigned));
        assert!(shown(&bound, "Search", Filter::Changed));
        assert!(shown(&bound, "Read", Filter::Conflicts));
        assert!(shown(&bound, "Graph", Filter::Conflicts));
        assert!(!shown(&bound, "Focus", Filter::Conflicts));
        assert!(shown(&bound, "Unknown", Filter::Unassigned));
        assert!(shown(&bound, "Unknown", Filter::All));
    }

    #[test]
    fn command_ids_name_their_targets() {
        let notes = vec![Note::new(
            "id".into(),
            "Templates/Meeting.md".into(),
            String::new(),
        )];
        let canvases = vec!["Board.canvas".to_string()];
        let workspaces = vec!["Writing".to_string()];
        let bases = vec!["Projects.base".to_string()];
        let id = |c| command_id(c, Some(&notes), &canvases, &workspaces, &bases);
        assert_eq!(id(Command::Search), "Search");
        assert_eq!(id(Command::Daily(-1)), "Daily(-1)");
        assert_eq!(id(Command::Daily(1)), "Daily(1)");
        assert_eq!(
            id(Command::Template(0)),
            "Template(\"Templates/Meeting.md\")"
        );
        assert_eq!(id(Command::OpenCanvas(0)), "OpenCanvas(\"Board.canvas\")");
        assert_eq!(id(Command::OpenWorkspace(0)), "OpenWorkspace(\"Writing\")");
        assert_eq!(id(Command::OpenBase(0)), "OpenBase(\"Projects.base\")");
        assert_eq!(
            id(Command::DeleteWorkspace(0)),
            "DeleteWorkspace(\"Writing\")"
        );
        assert_eq!(
            id(Command::View(super::super::palette::VIEW_NO_SPELLCHECK)),
            "View(\"view_no_spellcheck\")"
        );
    }
}
