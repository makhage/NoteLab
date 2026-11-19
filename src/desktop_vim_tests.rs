//! Vim key bindings in the Write view (vim slice), driven through the real
//! app with the `Shell` harness.
use super::*;
use egui::text::{CCursor, CCursorRange};
use egui::{Event, Key, Modifiers};

fn writer(text: &str, vim: bool) -> (Shell, String) {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let dir = tempfile::tempdir_in(root.join(".test-work")).unwrap();
    fs::write(dir.path().join("Welcome.md"), text).unwrap();
    let mut s = Shell::open(dir, Vec2::new(1280.0, 850.0), 1.0);
    s.app.notebook_settings.settings.editor.vim_bindings = vim;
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
/// Put the caret just after the first `marker`.
fn caret_after(s: &mut Shell, id: &str, marker: &str) {
    let t = text(s, id);
    let at = t[..t.find(marker).unwrap() + marker.len()].chars().count();
    let mut state = egui::text_edit::TextEditState::load(&s.ctx, editor(id)).unwrap_or_default();
    state
        .cursor
        .set_char_range(Some(CCursorRange::one(CCursor::new(at))));
    state.store(&s.ctx, editor(id));
    s.settle();
}
fn caret(s: &Shell, id: &str) -> usize {
    egui::text_edit::TextEditState::load(&s.ctx, editor(id))
        .and_then(|st| st.cursor.char_range())
        .unwrap()
        .primary
        .index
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
fn shows(s: &Shell, label: &str) -> bool {
    s.texts().iter().any(|(t, _)| t == label)
}
fn focused(s: &Shell, id: &str) -> bool {
    s.ctx.memory(|m| m.has_focus(editor(id)))
}

#[test]
fn vim_dd_deletes_a_line_and_u_restores_it() {
    let start = "# Welcome\n\none\ntwo\nthree\n";
    let (mut s, id) = writer(start, true);
    caret_after(&mut s, &id, "\nt");
    type_keys(&mut s, "dd");
    assert_eq!(text(&s, &id), "# Welcome\n\none\nthree\n");
    // The caret is on the line that moved up.
    assert_eq!(caret(&s, &id), "# Welcome\n\none\n".chars().count());
    type_keys(&mut s, "u");
    assert_eq!(text(&s, &id), start);
    // Ctrl-R redoes it, through the same history ⌘Z uses.
    press(&mut s, Key::R, Modifiers::CTRL);
    assert_eq!(text(&s, &id), "# Welcome\n\none\nthree\n");
    assert!(focused(&s, &id));
}

#[test]
fn vim_ciw_changes_a_word_and_escape_returns_to_normal() {
    let (mut s, id) = writer("# Welcome\n\nthe quick fox\n", true);
    caret_after(&mut s, &id, "qu");
    type_keys(&mut s, "ciw");
    assert_eq!(text(&s, &id), "# Welcome\n\nthe  fox\n");
    assert!(shows(&s, "-- INSERT --"));
    type_keys(&mut s, "slow");
    press(&mut s, Key::Escape, Modifiers::NONE);
    assert_eq!(text(&s, &id), "# Welcome\n\nthe slow fox\n");
    assert!(shows(&s, "-- NORMAL --"));
    // Escape left the keyboard in the editor; Normal keys work at once.
    assert!(focused(&s, &id));
    assert_eq!(caret(&s, &id), "# Welcome\n\nthe slo".chars().count());
    type_keys(&mut s, "x");
    assert_eq!(text(&s, &id), "# Welcome\n\nthe slo fox\n");
}

#[test]
fn vim_visual_yank_and_put_before() {
    let (mut s, id) = writer("# Welcome\n\nabcdef\n", true);
    caret_after(&mut s, &id, "\n\n");
    type_keys(&mut s, "v3l");
    assert!(shows(&s, "-- VISUAL --"));
    type_keys(&mut s, "y");
    assert!(shows(&s, "-- NORMAL --"));
    type_keys(&mut s, "P");
    assert_eq!(text(&s, &id), "# Welcome\n\nabcdabcdef\n");
}

#[test]
fn vim_search_then_n_jumps() {
    let (mut s, id) = writer("# Welcome\n\nword one\nword two\nword three\n", true);
    caret_after(&mut s, &id, "\n\nw");
    type_keys(&mut s, "/word");
    // The command line shows in the status bar while typing.
    assert!(shows(&s, "/word"));
    press(&mut s, Key::Enter, Modifiers::NONE);
    let t = text(&s, &id);
    let second = t[..t.find("word two").unwrap()].chars().count();
    assert_eq!(caret(&s, &id), second);
    type_keys(&mut s, "n");
    let third = t[..t.find("word three").unwrap()].chars().count();
    assert_eq!(caret(&s, &id), third);
    type_keys(&mut s, "N");
    assert_eq!(caret(&s, &id), second);
}

#[test]
fn vim_substitute_everywhere_undoes_in_one_command_z() {
    let start = "# Welcome\n\na cat\na bat\n";
    let (mut s, id) = writer(start, true);
    caret_after(&mut s, &id, "\n\n");
    type_keys(&mut s, ":%s/a/b/g");
    press(&mut s, Key::Enter, Modifiers::NONE);
    assert_eq!(text(&s, &id), "# Welcome\n\nb cbt\nb bbt\n");
    assert!(shows(&s, "4 substitutions on 2 lines"));
    press(&mut s, Key::Z, Modifiers::MAC_CMD | Modifiers::COMMAND);
    assert_eq!(text(&s, &id), start);
    // Unknown commands say so.
    type_keys(&mut s, ":frob");
    press(&mut s, Key::Enter, Modifiers::NONE);
    assert!(shows(&s, "Not a command: frob"));
    assert_eq!(text(&s, &id), start);
}

#[test]
fn vim_colon_w_saves_the_note() {
    let (mut s, id) = writer("# Welcome\n\nkeep this\n", true);
    caret_after(&mut s, &id, "\n\n");
    type_keys(&mut s, "x");
    assert!(s.app.buffers[&id].dirty());
    type_keys(&mut s, ":w");
    press(&mut s, Key::Enter, Modifiers::NONE);
    s.wait_idle();
    assert!(!s.app.buffers[&id].dirty());
    let root = s.app.vault.as_ref().unwrap().root().to_path_buf();
    assert_eq!(
        fs::read_to_string(root.join("Welcome.md")).unwrap(),
        "# Welcome\n\neep this\n"
    );
}

#[test]
fn vim_mode_shows_in_the_status_bar() {
    let (mut s, id) = writer("# Welcome\n\nabc\n", true);
    caret_after(&mut s, &id, "\n\n");
    assert!(shows(&s, "-- NORMAL --"));
    type_keys(&mut s, "i");
    assert!(shows(&s, "-- INSERT --"));
    // Insert mode types through the text box (smart lists and all).
    type_keys(&mut s, "x");
    assert_eq!(text(&s, &id), "# Welcome\n\nxabc\n");
    press(&mut s, Key::Escape, Modifiers::NONE);
    assert!(shows(&s, "-- NORMAL --"));
    // Pending keys and recording show too.
    type_keys(&mut s, "qa");
    assert!(shows(&s, "recording @a"));
    type_keys(&mut s, "q2d");
    assert!(shows(&s, "2d"));
}

#[test]
fn without_vim_typing_dd_inserts_text() {
    let (mut s, id) = writer("# Welcome\n\none\n", false);
    caret_after(&mut s, &id, "\n\n");
    type_keys(&mut s, "dd");
    assert_eq!(text(&s, &id), "# Welcome\n\nddone\n");
    assert!(!shows(&s, "-- NORMAL --"));
}

#[test]
fn vim_takes_keyboard_events_as_a_keyboard_sends_them() {
    let (mut s, id) = writer("# Welcome\n\nn 41\n- item\n", true);
    caret_after(&mut s, &id, "\n\n");
    // A real key press comes as a key event and a text event together.
    s.frame(vec![
        Event::Key {
            key: Key::W,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        },
        Event::Text("w".into()),
    ]);
    s.settle();
    assert_eq!(caret(&s, &id), "# Welcome\n\nn ".chars().count());
    // ⌃A increments the number under the caret.
    press(&mut s, Key::A, Modifiers::CTRL);
    assert_eq!(text(&s, &id), "# Welcome\n\nn 42\n- item\n");
    // Smart lists still continue a list in Insert mode.
    type_keys(&mut s, "jA");
    press(&mut s, Key::Enter, Modifiers::NONE);
    type_keys(&mut s, "next");
    assert_eq!(text(&s, &id), "# Welcome\n\nn 42\n- item\n- next\n");
    press(&mut s, Key::Escape, Modifiers::NONE);
    // Escape in Normal mode keeps the keyboard; Tab does not move it.
    press(&mut s, Key::Escape, Modifiers::NONE);
    press(&mut s, Key::Tab, Modifiers::NONE);
    assert!(focused(&s, &id));
    // ⌘ shortcuts are the app's: ⌘Z undoes in Normal mode.
    press(&mut s, Key::Z, Modifiers::MAC_CMD | Modifiers::COMMAND);
    assert_ne!(text(&s, &id), "# Welcome\n\nn 42\n- item\n- next\n");
}

#[test]
fn vim_key_bindings_setting_is_in_writing_and_off_by_default() {
    let (mut s, _) = writer("# Welcome\n", false);
    assert!(!crate::settings::Settings::default().editor.vim_bindings);
    let ctx = s.ctx.clone();
    s.app.open_settings(&ctx);
    s.settle();
    s.click("Writing");
    s.click("Vim key bindings");
    assert!(s.app.notebook_settings.settings.editor.vim_bindings);
    // Mappings appear while it is on, and are checked as typed.
    s.app.notebook_settings.settings.editor.vim_mappings =
        vec!["imap jk <Esc>".into(), "zap x y".into()];
    s.settle();
    assert!(shows(
        &s,
        "Line 2: “zap” is not a mapping. Start with nmap, imap, vmap or map (or a noremap form)."
    ));
}

#[test]
fn vim_mappings_from_settings_apply() {
    let (mut s, id) = writer("# Welcome\n\nabc\n", true);
    s.app.notebook_settings.settings.editor.vim_mappings = vec!["imap jk <Esc>".into()];
    caret_after(&mut s, &id, "\n\n");
    type_keys(&mut s, "ixyjk");
    assert_eq!(text(&s, &id), "# Welcome\n\nxyabc\n");
    assert!(shows(&s, "-- NORMAL --"));
    // A lone j is typed once the wait is over.
    type_keys(&mut s, "aj");
    for _ in 0..12 {
        s.frame(vec![]);
    }
    assert_eq!(text(&s, &id), "# Welcome\n\nxyjabc\n");
}

/// Textured meshes other than text: pictures drawn by Live Preview.
fn pictures(s: &Shell) -> usize {
    fn visit(shape: &egui::Shape, n: &mut usize) {
        match shape {
            egui::Shape::Mesh(mesh) if mesh.texture_id != egui::TextureId::default() => *n += 1,
            egui::Shape::Vec(shapes) => shapes.iter().for_each(|s| visit(s, n)),
            _ => {}
        }
    }
    let mut n = 0;
    for c in &s.output.shapes {
        visit(&c.shape, &mut n);
    }
    n
}

#[test]
fn vim_normal_mode_shows_a_widgets_source_when_the_caret_enters_it() {
    let note = "# Welcome\n\nAbove.\n\n![A bar|80](bar.png)\n\nBelow.\n";
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let dir = tempfile::tempdir_in(root.join(".test-work")).unwrap();
    fs::write(dir.path().join("Welcome.md"), note).unwrap();
    let mut raw = Vec::new();
    for _ in 0..20 {
        raw.push(0);
        for _ in 0..40 {
            raw.extend([20u8, 90, 200, 255]);
        }
    }
    fs::write(dir.path().join("bar.png"), png_bytes(40, 20, &raw)).unwrap();
    let mut s = Shell::open(dir, Vec2::new(1280.0, 850.0), 1.0);
    s.app.notebook_settings.settings.editor.vim_bindings = true;
    s.app.mode = Mode::Write;
    s.app.editor_focus = true;
    s.settle();
    let id = s.app.current.clone().unwrap();
    caret_after(&mut s, &id, "# Welcome\n\n");
    let start = std::time::Instant::now();
    while pictures(&s) == 0 && start.elapsed() < Duration::from_secs(8) {
        std::thread::sleep(Duration::from_millis(20));
        s.frame(vec![]);
    }
    assert_eq!(pictures(&s), 1, "the picture is drawn");
    // `2j` puts the caret on the picture's line: its Markdown shows.
    type_keys(&mut s, "2j");
    let line = note[..note.find("![").unwrap()].chars().count();
    assert_eq!(caret(&s, &id), line);
    assert_eq!(pictures(&s), 0, "the source shows instead");
    type_keys(&mut s, "2k");
    assert_eq!(pictures(&s), 1);
    assert_eq!(text(&s, &id), note);
}

#[test]
fn vim_leaves_keys_to_an_input_method_while_it_composes() {
    let (mut s, id) = writer("# Welcome\n\nabc\n", true);
    caret_after(&mut s, &id, "\n\n");
    s.frame(vec![
        Event::Ime(egui::ImeEvent::Enabled),
        Event::Ime(egui::ImeEvent::Preedit("か".into())),
    ]);
    // While composing, a key is not a Vim command.
    s.frame(vec![Event::Text("x".into())]);
    s.frame(vec![Event::Ime(egui::ImeEvent::Commit("か".into()))]);
    s.settle();
    assert!(
        text(&s, &id).contains("abc"),
        "x did not delete: {:?}",
        text(&s, &id)
    );
    // Composing over, keys are Vim's again.
    let before = text(&s, &id);
    type_keys(&mut s, "0x");
    assert_eq!(text(&s, &id).chars().count(), before.chars().count() - 1);
}

#[test]
fn vim_works_in_the_split_editor_too() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let dir = tempfile::tempdir_in(root.join(".test-work")).unwrap();
    fs::write(dir.path().join("Welcome.md"), "# Welcome\n\nMain.\n").unwrap();
    fs::write(dir.path().join("Side.md"), "# Side\n\none\ntwo\n").unwrap();
    let mut s = Shell::open(dir, Vec2::new(1400.0, 850.0), 1.0);
    s.app.notebook_settings.settings.editor.vim_bindings = true;
    s.settle();
    let side = s
        .app
        .snapshot
        .as_ref()
        .unwrap()
        .notes
        .iter()
        .find(|n| n.path == "Side.md")
        .unwrap()
        .id
        .clone();
    super::super::split::open(&s.ctx, &side);
    s.settle();
    // The split's own Write switch is the right-most "Write".
    let write = s
        .texts()
        .into_iter()
        .filter(|(t, _)| t == "Write")
        .max_by(|a, b| a.1.left().total_cmp(&b.1.left()))
        .unwrap()
        .1
        .center();
    s.frame(vec![Event::PointerMoved(write)]);
    for pressed in [true, false] {
        s.frame(vec![Event::PointerButton {
            pos: write,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        }]);
    }
    s.settle();
    s.click("Split note text");
    let split = super::super::split::editor_id(&side);
    assert!(s.ctx.memory(|m| m.has_focus(split)));
    let mut state = egui::text_edit::TextEditState::load(&s.ctx, split).unwrap_or_default();
    let at = "# Side\n\n".chars().count();
    state
        .cursor
        .set_char_range(Some(CCursorRange::one(CCursor::new(at))));
    state.store(&s.ctx, split);
    s.settle();
    type_keys(&mut s, "dd");
    assert_eq!(s.app.buffers[&side].text, "# Side\n\ntwo\n");
    type_keys(&mut s, "u");
    assert_eq!(s.app.buffers[&side].text, "# Side\n\none\ntwo\n");
    type_keys(&mut s, "A!");
    press(&mut s, Key::Escape, Modifiers::NONE);
    assert_eq!(s.app.buffers[&side].text, "# Side\n\none!\ntwo\n");
    assert!(s.ctx.memory(|m| m.has_focus(split)));
}

#[test]
fn vim_keys_arriving_in_one_frame_keep_their_order() {
    let (mut s, id) = writer("# Welcome\n\nabc\n", true);
    caret_after(&mut s, &id, "\n\n");
    type_keys(&mut s, "A");
    // A fast typist: two characters and Escape in the same frame.
    s.frame(vec![
        Event::Text("x".into()),
        Event::Text("y".into()),
        Event::Key {
            key: Key::Escape,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        },
    ]);
    s.settle();
    assert_eq!(text(&s, &id), "# Welcome\n\nabcxy\n");
    assert!(shows(&s, "-- NORMAL --"));
    assert_eq!(caret(&s, &id), "# Welcome\n\nabcx".chars().count());
    // And `.` repeats what was typed.
    type_keys(&mut s, "0.");
    assert_eq!(text(&s, &id), "# Welcome\n\nabcxyxy\n");
}
