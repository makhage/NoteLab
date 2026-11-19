//! The Write view's editing keys (`desktop_editing_keys.rs`) driven through
//! the real app with the `Shell` harness: smart lists, list Tab, pairing and
//! added carets, each edit one undoable step.
use super::*;
use egui::text::{CCursor, CCursorRange};
use egui::{Event, Key, Modifiers};

fn writer(files: &[(&str, &str)]) -> (Shell, String) {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let dir = tempfile::tempdir_in(root.join(".test-work")).unwrap();
    for (path, text) in files {
        fs::write(dir.path().join(path), text).unwrap();
    }
    let mut s = Shell::open(dir, Vec2::new(1280.0, 850.0), 1.0);
    s.app.mode = Mode::Write;
    s.app.editor_focus = true;
    s.settle();
    let id = s.app.current.clone().unwrap();
    (s, id)
}
fn editor(id: &str) -> egui::Id {
    super::super::link_editor::editor_id(id)
}
fn text(s: &Shell, id: &str) -> String {
    s.app.buffers[id].text.clone()
}
/// Put the caret (or a selection) at these character positions.
fn select(s: &mut Shell, id: &str, from: usize, to: usize) {
    let mut state = egui::text_edit::TextEditState::load(&s.ctx, editor(id)).unwrap_or_default();
    state.cursor.set_char_range(Some(CCursorRange::two(
        CCursor::new(from),
        CCursor::new(to),
    )));
    state.store(&s.ctx, editor(id));
    s.settle();
}
/// The caret after `marker`'s first appearance.
fn caret_after(s: &mut Shell, id: &str, marker: &str) {
    let t = text(s, id);
    let at = t[..t.find(marker).unwrap() + marker.len()].chars().count();
    select(s, id, at, at);
}
fn selection(s: &Shell, id: &str) -> (usize, usize) {
    let r = egui::text_edit::TextEditState::load(&s.ctx, editor(id))
        .and_then(|st| st.cursor.char_range())
        .unwrap();
    (r.secondary.index, r.primary.index)
}
fn press(s: &mut Shell, key: Key, modifiers: Modifiers) {
    s.held = modifiers;
    for pressed in [true, false] {
        s.frame(vec![Event::Key {
            key,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers,
        }]);
    }
    s.held = Modifiers::NONE;
    s.settle();
}
/// Type one character per frame, as a keyboard does.
fn type_keys(s: &mut Shell, typed: &str) {
    for c in typed.chars() {
        s.frame(vec![Event::Text(c.to_string())]);
    }
    s.settle();
}
fn undo(s: &mut Shell) {
    press(s, Key::Z, Modifiers::MAC_CMD | Modifiers::COMMAND);
}
fn focused(s: &Shell, id: &str) -> bool {
    s.ctx.memory(|m| m.has_focus(editor(id)))
}
/// Where character `chars` of the painted note text is on screen.
fn point(s: &Shell, note: &str, chars: usize) -> egui::Pos2 {
    fn find(shape: &egui::Shape, note: &str) -> Option<(egui::Pos2, std::sync::Arc<egui::Galley>)> {
        match shape {
            egui::Shape::Text(t) if t.galley.job.text == note => Some((t.pos, t.galley.clone())),
            egui::Shape::Vec(v) => v.iter().find_map(|s| find(s, note)),
            _ => None,
        }
    }
    let (pos, galley) = s
        .output
        .shapes
        .iter()
        .find_map(|c| find(&c.shape, note))
        .expect("the note text is painted");
    pos + galley
        .pos_from_ccursor(CCursor::new(chars))
        .center()
        .to_vec2()
}

#[test]
fn return_continues_and_ends_lists_renumbering_as_one_undoable_step() {
    let start = "# Welcome\n\n- one\n\n1. a\n2. b\n3. c\n";
    let (mut s, id) = writer(&[("Welcome.md", start)]);
    caret_after(&mut s, &id, "- one");
    press(&mut s, Key::Enter, Modifiers::NONE);
    assert_eq!(
        text(&s, &id),
        "# Welcome\n\n- one\n- \n\n1. a\n2. b\n3. c\n"
    );
    assert_eq!(selection(&s, &id), (19, 19));
    // One ⌘Z restores the exact text.
    undo(&mut s);
    assert_eq!(text(&s, &id), start);
    caret_after(&mut s, &id, "- one");
    press(&mut s, Key::Enter, Modifiers::NONE);
    type_keys(&mut s, "two");
    assert_eq!(
        text(&s, &id),
        "# Welcome\n\n- one\n- two\n\n1. a\n2. b\n3. c\n"
    );
    // Return on an item with only its marker ends the list.
    press(&mut s, Key::Enter, Modifiers::NONE);
    press(&mut s, Key::Enter, Modifiers::NONE);
    assert_eq!(
        text(&s, &id),
        "# Welcome\n\n- one\n- two\n\n\n1. a\n2. b\n3. c\n"
    );
    // A new numbered item counts on and renumbers the rest of its list.
    caret_after(&mut s, &id, "1. a");
    press(&mut s, Key::Enter, Modifiers::NONE);
    let numbered = text(&s, &id);
    assert!(
        numbered.ends_with("1. a\n2. \n3. b\n4. c\n"),
        "{numbered:?}"
    );
    type_keys(&mut s, "new");
    assert!(text(&s, &id).ends_with("1. a\n2. new\n3. b\n4. c\n"));
    // Shift-Return is a plain line break.
    press(&mut s, Key::Enter, Modifiers::SHIFT);
    assert!(text(&s, &id).ends_with("1. a\n2. new\n\n3. b\n4. c\n"));
}

#[test]
fn tab_and_shift_tab_move_list_items_and_tab_elsewhere_still_moves_focus() {
    let start = "# Welcome\n\n- a\n- b\n\n1. x\n2. y\n3. z\n\nPlain text.\n";
    let (mut s, id) = writer(&[("Welcome.md", start)]);
    caret_after(&mut s, &id, "- b");
    press(&mut s, Key::Tab, Modifiers::NONE);
    assert!(text(&s, &id).starts_with("# Welcome\n\n- a\n\t- b\n"));
    assert!(focused(&s, &id), "Tab in a list keeps writing");
    press(&mut s, Key::Tab, Modifiers::SHIFT);
    assert_eq!(text(&s, &id), start);
    assert!(focused(&s, &id));
    // Numbered items renumber at both levels; one ⌘Z restores the text.
    caret_after(&mut s, &id, "2. y");
    press(&mut s, Key::Tab, Modifiers::NONE);
    assert!(
        text(&s, &id).contains("\n1. x\n\t1. y\n2. z\n"),
        "{:?}",
        text(&s, &id)
    );
    undo(&mut s);
    assert_eq!(text(&s, &id), start);
    // Outside lists Tab moves the keyboard on, as before.
    caret_after(&mut s, &id, "Plain");
    assert!(focused(&s, &id));
    press(&mut s, Key::Tab, Modifiers::NONE);
    assert_eq!(text(&s, &id), start);
    assert!(!focused(&s, &id));
}

#[test]
fn brackets_pair_step_over_and_wrap_and_the_palette_turns_pairing_off() {
    let start = "# Welcome\n\nsee \nword here\n";
    let (mut s, id) = writer(&[("Welcome.md", start)]);
    caret_after(&mut s, &id, "see ");
    type_keys(&mut s, "(");
    assert_eq!(text(&s, &id), "# Welcome\n\nsee ()\nword here\n");
    assert_eq!(selection(&s, &id), (16, 16));
    undo(&mut s);
    assert_eq!(text(&s, &id), start);
    caret_after(&mut s, &id, "see ");
    type_keys(&mut s, "(x)");
    assert_eq!(text(&s, &id), "# Welcome\n\nsee (x)\nword here\n");
    assert_eq!(selection(&s, &id), (18, 18), "the typed ) stepped over");
    // A selection is wrapped and stays selected: twice makes bold.
    let w = start.find("word").unwrap() + 3;
    select(&mut s, &id, w, w + 4);
    type_keys(&mut s, "*");
    assert_eq!(text(&s, &id), "# Welcome\n\nsee (x)\n*word* here\n");
    assert_eq!(selection(&s, &id), (w + 1, w + 5));
    type_keys(&mut s, "*");
    assert_eq!(text(&s, &id), "# Welcome\n\nsee (x)\n**word** here\n");
    // Backspace inside an empty pair removes both halves.
    caret_after(&mut s, &id, "here");
    type_keys(&mut s, " [");
    assert!(text(&s, &id).ends_with("here []\n"));
    press(&mut s, Key::Backspace, Modifiers::NONE);
    assert!(text(&s, &id).ends_with("here \n"));
    // The palette turns pairing off (and on again).
    s.frame(vec![key(Key::P, true)]);
    s.settle();
    s.frame(vec![Event::Text("auto-pairing".into())]);
    s.frame(vec![key(Key::Enter, false)]);
    s.settle();
    assert!(super::super::palette::view_flag(
        &s.ctx,
        super::super::palette::VIEW_NO_AUTOPAIR
    ));
    s.app.editor_focus = true;
    s.settle();
    caret_after(&mut s, &id, "here ");
    type_keys(&mut s, "(");
    assert!(text(&s, &id).ends_with("here (\n"));
}

#[test]
fn option_click_adds_a_caret_and_typing_edits_both_until_escape() {
    let start = "# Welcome\n\nalpha\nbeta\n";
    let (mut s, id) = writer(&[("Welcome.md", start)]);
    caret_after(&mut s, &id, "alpha");
    let main = selection(&s, &id);
    let be = start.find("beta").unwrap() + 2;
    let at = point(&s, start, be);
    s.held = Modifiers::ALT;
    s.frame(vec![Event::PointerMoved(at)]);
    for pressed in [true, false] {
        s.frame(vec![Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Modifiers::ALT,
        }]);
    }
    s.held = Modifiers::NONE;
    s.frame(vec![Event::PointerGone]);
    s.settle();
    // The main caret stayed; the click point became a second caret.
    assert_eq!(selection(&s, &id), main);
    assert_eq!(
        super::super::multi::load(&s.ctx, &id).unwrap().extra,
        [be..be]
    );
    type_keys(&mut s, "X");
    assert_eq!(text(&s, &id), "# Welcome\n\nalphaX\nbeXta\n");
    press(&mut s, Key::Backspace, Modifiers::NONE);
    assert_eq!(text(&s, &id), start);
    type_keys(&mut s, "ok");
    assert_eq!(text(&s, &id), "# Welcome\n\nalphaok\nbeokta\n");
    // Escape goes back to one caret and keeps writing there.
    press(&mut s, Key::Escape, Modifiers::NONE);
    assert!(super::super::multi::load(&s.ctx, &id).is_none());
    assert!(focused(&s, &id));
    type_keys(&mut s, "!");
    assert_eq!(text(&s, &id), "# Welcome\n\nalphaok!\nbeokta\n");
}

#[test]
fn option_command_down_adds_carets_below_and_typing_edits_all_as_one_step() {
    let start = "# Welcome\n\nalpha\nbe\ngamma\n";
    let (mut s, id) = writer(&[("Welcome.md", start)]);
    caret_after(&mut s, &id, "al");
    let both = Modifiers::ALT | Modifiers::MAC_CMD | Modifiers::COMMAND;
    press(&mut s, Key::ArrowDown, both);
    press(&mut s, Key::ArrowDown, both);
    let be = start.find("be\n").unwrap() + 2;
    let ga = start.find("gamma").unwrap() + 2;
    assert_eq!(
        super::super::multi::load(&s.ctx, &id).unwrap().extra,
        [be..be, ga..ga],
        "same column, clamped to the short line"
    );
    assert_eq!(text(&s, &id), start);
    type_keys(&mut s, "-");
    assert_eq!(text(&s, &id), "# Welcome\n\nal-pha\nbe-\nga-mma\n");
    // One ⌘Z takes back the edit at every caret.
    undo(&mut s);
    assert_eq!(text(&s, &id), start);
    // ⌥⌘↑ from the top caret: the line above.
    caret_after(&mut s, &id, "gam");
    press(&mut s, Key::ArrowUp, both);
    type_keys(&mut s, "+");
    assert_eq!(text(&s, &id), "# Welcome\n\nalpha\nbe+\ngam+ma\n");
}

#[test]
fn paired_brackets_still_complete_links_and_return_belongs_to_suggestions() {
    let start = "# Welcome\n\n- see \n";
    let (mut s, id) = writer(&[
        ("Welcome.md", start),
        ("Other.md", "# Other\n\nA second note.\n"),
    ]);
    caret_after(&mut s, &id, "- see ");
    type_keys(&mut s, "[[");
    assert_eq!(text(&s, &id), "# Welcome\n\n- see [[]]\n");
    type_keys(&mut s, "Oth");
    assert_eq!(text(&s, &id), "# Welcome\n\n- see [[Oth]]\n");
    assert!(s.app.link_editor.suggesting());
    // Return picks the suggestion instead of starting a new item.
    press(&mut s, Key::Enter, Modifiers::NONE);
    let linked = text(&s, &id);
    assert!(linked.contains("Other.md)"), "{linked:?}");
    assert!(!linked.contains("]]"), "{linked:?}");
    assert_eq!(linked.lines().count(), start.lines().count(), "{linked:?}");
    // Then Return continues the list.
    press(&mut s, Key::Enter, Modifiers::NONE);
    assert!(text(&s, &id).ends_with(")\n- \n"), "{:?}", text(&s, &id));
}

#[test]
fn return_in_a_list_item_goes_to_open_tag_and_slash_suggestions_first() {
    let start = "# Welcome\n\n- item \n";
    let (mut s, id) = writer(&[
        ("Welcome.md", start),
        ("Other.md", "# Other\n\n#work plans.\n"),
    ]);
    caret_after(&mut s, &id, "- item ");
    type_keys(&mut s, "#wo");
    press(&mut s, Key::Enter, Modifiers::NONE);
    assert_eq!(text(&s, &id), "# Welcome\n\n- item #work\n");
    type_keys(&mut s, " /bold");
    press(&mut s, Key::Enter, Modifiers::NONE);
    assert_eq!(text(&s, &id), "# Welcome\n\n- item #work ****\n");
    // With nothing open, Return continues the list again.
    caret_after(&mut s, &id, "****");
    press(&mut s, Key::Enter, Modifiers::NONE);
    assert_eq!(text(&s, &id), "# Welcome\n\n- item #work ****\n- \n");
}
