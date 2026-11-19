//! The editing slice driven through the real app with the `Shell` harness:
//! the editor menu, table editing, line numbers, HTML paste, find (Match
//! case, select all, Read view), coloured highlights, Insert tag, folding
//! properties, the last note and the Spelling page.
use super::super::editing::EditCommand;
use super::super::palette::Command;
use super::*;
use egui::text::{CCursor, CCursorRange};
use egui::{Event, Key, Modifiers, PointerButton};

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
fn select(s: &mut Shell, id: &str, from: usize, to: usize) {
    let mut state = egui::text_edit::TextEditState::load(&s.ctx, editor(id)).unwrap_or_default();
    state.cursor.set_char_range(Some(CCursorRange::two(
        CCursor::new(from),
        CCursor::new(to),
    )));
    state.store(&s.ctx, editor(id));
    s.ctx.memory_mut(|m| m.request_focus(editor(id)));
    s.settle();
}
fn selection(s: &Shell, id: &str) -> (usize, usize) {
    let r = egui::text_edit::TextEditState::load(&s.ctx, editor(id))
        .and_then(|st| st.cursor.char_range())
        .unwrap();
    (r.secondary.index, r.primary.index)
}
fn chars_to(t: &str, marker: &str) -> usize {
    t[..t.find(marker).unwrap()].chars().count()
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
const CMD: Modifiers = Modifiers {
    alt: false,
    ctrl: false,
    shift: false,
    mac_cmd: true,
    command: true,
};

/// Every text shape, nested ones too.
fn galleys(s: &Shell) -> Vec<(Arc<egui::Galley>, egui::Pos2)> {
    fn visit(shape: &egui::Shape, out: &mut Vec<(Arc<egui::Galley>, egui::Pos2)>) {
        match shape {
            egui::Shape::Text(t) => out.push((t.galley.clone(), t.pos)),
            egui::Shape::Vec(v) => v.iter().for_each(|s| visit(s, out)),
            _ => {}
        }
    }
    let mut out = Vec::new();
    for c in &s.output.shapes {
        visit(&c.shape, &mut out);
    }
    out
}
/// The screen position of character `index` of the note's laid-out text.
fn char_pos(s: &Shell, note_text: &str, index: usize) -> egui::Pos2 {
    let (galley, pos) = galleys(s)
        .into_iter()
        .find(|(g, _)| g.job.text == note_text)
        .expect("the note text is drawn");
    let r = galley.pos_from_ccursor(CCursor::new(index));
    pos + r.center().to_vec2() + Vec2::new(1.0, 0.0)
}
fn right_click(s: &mut Shell, at: egui::Pos2) {
    s.frame(vec![Event::PointerMoved(at)]);
    for pressed in [true, false] {
        s.frame(vec![Event::PointerButton {
            pos: at,
            button: PointerButton::Secondary,
            pressed,
            modifiers: Modifiers::NONE,
        }]);
    }
    s.settle();
}
fn hover(s: &mut Shell, name: &str) {
    let at = s.node(name).center();
    s.frame(vec![Event::PointerMoved(at)]);
    s.settle();
}
fn has_node(s: &Shell, name: &str) -> bool {
    s.output
        .platform_output
        .accesskit_update
        .as_ref()
        .is_some_and(|u| u.nodes.iter().any(|(_, n)| n.label() == Some(name)))
}

#[test]
fn right_click_format_bold_bolds_the_selection_and_the_menu_lists_its_parts() {
    let start = "# Welcome\n\nmake this bold\n";
    let (mut s, id) = writer(&[("Welcome.md", start)]);
    let (a, z) = (chars_to(start, "this"), chars_to(start, " bold"));
    select(&mut s, &id, a, z);
    let at = char_pos(&s, start, a + 2);
    right_click(&mut s, at);
    // Right-clicking inside the selection kept it.
    assert_eq!(selection(&s, &id), (a, z));
    for part in [
        "Cut",
        "Copy",
        "Paste",
        "Paste as plain text",
        "Select all",
        "Format",
        "Paragraph",
        "Insert",
    ] {
        assert!(has_node(&s, part), "{part} is in the menu");
    }
    hover(&mut s, "Format");
    for part in [
        "Italic",
        "Strikethrough",
        "Highlight",
        "Code",
        "Math",
        "Comment",
    ] {
        assert!(has_node(&s, part), "{part} is under Format");
    }
    s.click("Bold");
    assert_eq!(text(&s, &id), "# Welcome\n\nmake **this** bold\n");
    // One undo step.
    press(&mut s, Key::Z, CMD);
    assert_eq!(text(&s, &id), start);
    // ⇧F10 opens the same menu at the caret; Paragraph ▸ Quote.
    select(&mut s, &id, a, a);
    press(&mut s, Key::F10, Modifiers::SHIFT);
    hover(&mut s, "Paragraph");
    s.click("Quote");
    assert_eq!(text(&s, &id), "# Welcome\n\n> make this bold\n");
}

#[test]
fn right_click_on_a_link_opens_it_in_a_new_tab() {
    let start = "# Welcome\n\nSee [[Other]] now\n";
    let (mut s, id) = writer(&[("Welcome.md", start), ("Other.md", "# Other\n\nThere.\n")]);
    let at = char_pos(&s, start, chars_to(start, "Other]]") + 2);
    right_click(&mut s, at);
    for part in ["Open link", "Open to the right", "Edit link", "Copy URL"] {
        assert!(has_node(&s, part), "{part} is in the link menu");
    }
    s.click("Open in new tab");
    let other = s
        .app
        .snapshot
        .as_ref()
        .unwrap()
        .notes
        .iter()
        .find(|n| n.path == "Other.md")
        .unwrap()
        .id
        .clone();
    assert_eq!(s.app.current.as_deref(), Some(other.as_str()));
    let tabs = super::super::tabs::load(&s.ctx);
    assert!(
        tabs.ids.contains(&id) && tabs.ids.contains(&other),
        "{:?}",
        tabs.ids
    );
}

#[test]
fn the_table_toolbar_inserts_a_column_lined_up_and_one_undo_takes_it_back() {
    let start = "# T\n\n| a | b |\n|---|---|\n| 1 | 2 |\n";
    let (mut s, id) = writer(&[("Welcome.md", start)]);
    let caret = chars_to(start, " | 2 |");
    select(&mut s, &id, caret, caret);
    assert!(has_node(&s, "Insert column right"), "the toolbar shows");
    s.click("Insert column right");
    assert_eq!(
        text(&s, &id),
        "# T\n\n| a   |     | b   |\n| --- | --- | --- |\n| 1   |     | 2   |\n"
    );
    press(&mut s, Key::Z, CMD);
    assert_eq!(text(&s, &id), start);
    // Away from the table the toolbar goes.
    select(&mut s, &id, 1, 1);
    assert!(!has_node(&s, "Insert column right"));
}

#[test]
fn tab_moves_between_table_cells_and_return_adds_a_row() {
    let start = "# T\n\n| a   | b   |\n| --- | --- |\n| 1   | 2   |\n\nAfter\n";
    let (mut s, id) = writer(&[("Welcome.md", start)]);
    let a = chars_to(start, "a   |") + 1;
    select(&mut s, &id, a, a);
    press(&mut s, Key::Tab, Modifiers::NONE);
    let b = chars_to(start, "b   |");
    assert_eq!(selection(&s, &id), (b, b + 1), "the next cell is selected");
    assert!(
        s.ctx.memory(|m| m.has_focus(editor(&id))),
        "Tab stayed in the note"
    );
    press(&mut s, Key::Tab, Modifiers::SHIFT);
    assert_eq!(selection(&s, &id), (a - 1, a));
    // Return from the last row adds one.
    let two = chars_to(start, "2   |") + 1;
    select(&mut s, &id, two, two);
    press(&mut s, Key::Enter, Modifiers::NONE);
    assert_eq!(
        text(&s, &id),
        "# T\n\n| a   | b   |\n| --- | --- |\n| 1   | 2   |\n|     |     |\n\nAfter\n"
    );
    assert_eq!(text(&s, &id).len(), start.len() + 14);
}

#[test]
fn line_numbers_show_in_the_gutter_for_each_line() {
    let start = "# Welcome\n\nline two\nline three\n";
    let (mut s, _) = writer(&[("Welcome.md", start)]);
    let numbers = |s: &Shell| -> Vec<String> {
        s.texts()
            .into_iter()
            .filter(|(t, r)| t.parse::<u32>().is_ok() && r.left() > 200.0)
            .map(|(t, _)| t)
            .collect()
    };
    let before = numbers(&s);
    assert!(!before.contains(&"5".to_owned()), "{before:?}");
    let text_x = |s: &Shell| {
        galleys(s)
            .into_iter()
            .find(|(g, _)| g.job.text == start)
            .unwrap()
            .1
            .x
    };
    let left_before = text_x(&s);
    s.app
        .run_command(&s.ctx.clone(), Command::Editing(EditCommand::LineNumbers));
    s.settle();
    assert!(s.app.notebook_settings.settings.editor.line_numbers);
    let shown = numbers(&s);
    for n in ["1", "2", "3", "4", "5"] {
        assert!(shown.contains(&n.to_owned()), "{n} in {shown:?}");
    }
    // The numbers sit left of the text, which moved over for them.
    let three = s
        .texts()
        .into_iter()
        .find(|(t, r)| t == "3" && r.left() > 200.0)
        .unwrap()
        .1;
    let line = s
        .texts()
        .into_iter()
        .find(|(t, _)| t.starts_with("# Welcome"))
        .unwrap()
        .1;
    assert!(three.right() < line.left(), "{three:?} {line:?}");
    assert!(text_x(&s) > left_before + 20.0);
}

#[test]
fn pasting_html_gives_markdown_and_shift_command_v_the_plain_text() {
    let start = "# Welcome\n\n";
    let (mut s, id) = writer(&[("Welcome.md", start)]);
    let end = start.chars().count();
    select(&mut s, &id, end, end);
    super::super::editing::inject_clipboard(
        &s.ctx,
        Some("Hi there\none"),
        Some("<meta charset='utf-8'><p>Hi <b>there</b></p><ul><li>one</li></ul>"),
    );
    s.frame(vec![Event::Paste("Hi there\none".into())]);
    s.settle();
    assert_eq!(text(&s, &id), "# Welcome\n\nHi **there**\n\n- one");
    press(&mut s, Key::Z, CMD);
    assert_eq!(text(&s, &id), start);
    // ⇧⌘V: the plain text.
    select(&mut s, &id, end, end);
    s.held = Modifiers::SHIFT | CMD;
    s.frame(vec![Event::Paste("Hi there\none".into())]);
    s.held = Modifiers::NONE;
    s.settle();
    assert_eq!(text(&s, &id), "# Welcome\n\nHi there\none");
}

#[test]
fn option_return_in_find_puts_a_caret_at_every_match() {
    let start = "# Welcome\n\nCat dog cat bird cat\n";
    let (mut s, id) = writer(&[("Welcome.md", start)]);
    press(&mut s, Key::F, CMD);
    s.frame(vec![Event::Text("cat".into())]);
    s.settle();
    // Match case narrows the matches.
    s.click("Match case");
    assert_eq!(
        NoteLabApp::find_highlights(&s.ctx, &text(&s, &id)).0.len(),
        2
    );
    s.click("Match case");
    assert_eq!(
        NoteLabApp::find_highlights(&s.ctx, &text(&s, &id)).0.len(),
        3
    );
    // Back in the query field (⌘F again), ⌥↵.
    press(&mut s, Key::F, CMD);
    press(&mut s, Key::Enter, Modifiers::ALT);
    let multi = super::super::multi::load(&s.ctx, &id).expect("extra selections");
    assert_eq!(multi.extra.len(), 2);
    assert!(s.ctx.memory(|m| m.has_focus(editor(&id))));
    s.frame(vec![Event::Text("fox".into())]);
    s.settle();
    assert_eq!(text(&s, &id), "# Welcome\n\nfox dog fox bird fox\n");
    press(&mut s, Key::Z, CMD);
    assert_eq!(text(&s, &id), start);
}

#[test]
fn command_f_in_read_view_highlights_and_steps_through_matches() {
    let start = "# Welcome\n\nA needle here.\n\nSome **needle** there and a needle.\n";
    let (mut s, _) = writer(&[("Welcome.md", start)]);
    s.app.mode = Mode::Read;
    s.settle();
    press(&mut s, Key::F, CMD);
    assert_eq!(s.app.mode, Mode::Read, "⌘F stays in Read view");
    assert!(super::super::reader::read_find::is_open(&s.ctx));
    s.frame(vec![Event::Text("needle".into())]);
    s.settle();
    let marked = |s: &Shell, strong: bool| -> usize {
        let color = super::super::reader::read_find::found_color(if strong { 2 } else { 1 });
        galleys(s)
            .iter()
            .flat_map(|(g, _)| {
                g.job
                    .sections
                    .iter()
                    .filter(|sec| sec.format.background == color)
                    .map(|sec| g.job.text[sec.byte_range.clone()].to_owned())
                    .collect::<Vec<_>>()
            })
            .filter(|t| t == "needle")
            .count()
    };
    assert_eq!(marked(&s, true), 1, "the current match");
    assert_eq!(marked(&s, false), 2, "the other matches");
    assert!(s.texts().iter().any(|(t, _)| t == "1 of 3"));
    s.click("Next");
    assert!(s.texts().iter().any(|(t, _)| t == "2 of 3"));
    assert_eq!(marked(&s, true), 1);
}

#[test]
fn a_coloured_highlight_renders_in_read_view_and_live_preview() {
    let start = "# Welcome\n\nSay <mark class=\"red\">hot</mark> and ==warm== words.\n";
    let (mut s, id) = writer(&[("Welcome.md", start)]);
    let red = super::super::highlight::Color::Red.fill();
    let ground = |s: &Shell, word: &str| -> Vec<egui::Color32> {
        galleys(s)
            .iter()
            .flat_map(|(g, _)| {
                g.job
                    .sections
                    .iter()
                    .filter(|sec| &g.job.text[sec.byte_range.clone()] == word)
                    .map(|sec| sec.format.background)
                    .collect::<Vec<_>>()
            })
            .collect()
    };
    // Live Preview (Write view).
    select(&mut s, &id, 0, 0);
    assert!(ground(&s, "hot").contains(&red), "{:?}", ground(&s, "hot"));
    s.app.mode = Mode::Read;
    s.settle();
    assert!(ground(&s, "hot").contains(&red), "{:?}", ground(&s, "hot"));
    assert!(ground(&s, "warm").contains(&theme::highlight_bg()));
    // The tags themselves are not shown as text in Read view.
    assert!(!s.texts().iter().any(|(t, _)| t.contains("<mark")));
}

#[test]
fn insert_tag_lists_tags_and_fold_properties_and_last_note_work() {
    let start = "---\ntitle: W\nstatus: draft\n---\n# Welcome\n\nText\n";
    let (mut s, id) = writer(&[
        ("Welcome.md", start),
        ("Other.md", "# Other\n\n#idea here\n"),
    ]);
    let end = start.chars().count();
    select(&mut s, &id, end, end);
    press(&mut s, Key::J, Modifiers::SHIFT | CMD);
    assert_eq!(text(&s, &id), format!("{start}#"));
    assert!(
        has_node(&s, "Tag #idea, 1 notes"),
        "tag suggestions are open"
    );
    // Fold properties.
    s.app.run_command(
        &s.ctx.clone(),
        Command::Fold(super::super::write_folds::FoldCommand::Properties),
    );
    s.settle();
    assert!(super::super::write_folds::has_folds(&s.ctx, &id));
    // Focus on last note goes back and forth.
    let other = s
        .app
        .snapshot
        .as_ref()
        .unwrap()
        .notes
        .iter()
        .find(|n| n.path == "Other.md")
        .unwrap()
        .id
        .clone();
    s.app.visit(&id, false);
    s.app.visit(&other, false);
    s.settle();
    s.app
        .run_command(&s.ctx.clone(), Command::Editing(EditCommand::FocusLastNote));
    s.settle();
    assert_eq!(s.app.current.as_deref(), Some(id.as_str()));
    s.app
        .run_command(&s.ctx.clone(), Command::Editing(EditCommand::FocusLastNote));
    s.settle();
    assert_eq!(s.app.current.as_deref(), Some(other.as_str()));
}

#[test]
fn the_spelling_page_lists_learned_words_and_removes_them() {
    let (mut s, _) = writer(&[("Welcome.md", "# Welcome\n")]);
    let mut next = s.app.notebook_settings.settings.clone();
    next.editor.learned_words = vec!["Kuna".into(), "Notelab".into()];
    s.app.change_settings(&s.ctx.clone(), next);
    s.app.open_settings(&s.ctx.clone());
    s.settle();
    s.click("Spelling");
    assert!(s.texts().iter().any(|(t, _)| t == "Kuna"));
    s.click("Remove Kuna");
    assert_eq!(
        s.app.notebook_settings.settings.editor.learned_words,
        ["Notelab"]
    );
    let taught = super::super::spell::TAUGHT.with(|t| t.borrow().clone());
    assert!(taught.contains(&"-Kuna".to_owned()), "{taught:?}");
}

#[test]
fn the_slash_menu_lists_palette_commands_after_its_formats() {
    let start = "# Welcome\n\n";
    let (mut s, id) = writer(&[("Welcome.md", start)]);
    let end = start.chars().count();
    select(&mut s, &id, end, end);
    for c in "/line num".chars() {
        s.frame(vec![Event::Text(c.to_string())]);
    }
    s.settle();
    assert!(
        has_node(&s, "Command Show line numbers"),
        "palette command listed"
    );
    press(&mut s, Key::Enter, Modifiers::NONE);
    assert_eq!(text(&s, &id), start, "the typed /query went");
    assert!(s.app.notebook_settings.settings.editor.line_numbers);
}
