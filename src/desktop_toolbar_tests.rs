//! The editing toolbar (toolbar slice) driven through the real app with
//! the `Shell` harness: Top, Following and Floating bars, the dropdowns,
//! colours in the Read view and Live Preview, the format brush, added
//! commands, Settings → Toolbar and the feature switch. Also the review
//! shots and the Write view profile (both opt-in).
use super::*;
use egui::text::{CCursor, CCursorRange};
use egui::{Event, Key, Modifiers, PointerButton};
use serde_json::Value;

fn writer(text: &str, position: &str) -> (Shell, String) {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let dir = tempfile::tempdir_in(root.join(".test-work")).unwrap();
    fs::write(dir.path().join("Welcome.md"), text).unwrap();
    let mut s = Shell::open(dir, Vec2::new(1280.0, 850.0), 1.0);
    s.app.notebook_settings.settings.toolbar.position = position.into();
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
fn chars_to(t: &str, marker: &str) -> usize {
    t[..t.find(marker).unwrap()].chars().count()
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
fn focused(s: &Shell, id: &str) -> bool {
    s.ctx.memory(|m| m.has_focus(editor(id)))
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
fn has_node(s: &Shell, name: &str) -> bool {
    s.output
        .platform_output
        .accesskit_update
        .as_ref()
        .is_some_and(|u| u.nodes.iter().any(|(_, n)| n.label() == Some(name)))
}
/// Every text shape, with where it is drawn.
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
/// The screen rect of characters `[from, to)` of the note's laid-out text.
fn char_rect(s: &Shell, note_text: &str, from: usize, to: usize) -> egui::Rect {
    let (galley, pos) = galleys(s)
        .into_iter()
        .find(|(g, _)| g.job.text == note_text)
        .expect("the note text is drawn");
    let a = galley.pos_from_ccursor(CCursor::new(from));
    let b = galley.pos_from_ccursor(CCursor::new(to));
    a.union(b).translate(pos.to_vec2())
}
/// The colour of the laid-out run holding `word` in any drawn text.
fn colours_of(s: &Shell, word: &str) -> Vec<Color32> {
    let mut out = Vec::new();
    for (g, _) in galleys(s) {
        for section in &g.job.sections {
            if g.job.text[section.byte_range.clone()].contains(word) {
                out.push(section.format.color);
            }
        }
    }
    out
}
fn drag(s: &mut Shell, from: egui::Pos2, to: egui::Pos2) {
    s.frame(vec![Event::PointerMoved(from)]);
    s.frame(vec![Event::PointerButton {
        pos: from,
        button: PointerButton::Primary,
        pressed: true,
        modifiers: Modifiers::NONE,
    }]);
    for k in 1..=8 {
        let at = from + (to - from) * (k as f32 / 8.0);
        s.frame(vec![Event::PointerMoved(at)]);
    }
    s.frame(vec![Event::PointerButton {
        pos: to,
        button: PointerButton::Primary,
        pressed: false,
        modifiers: Modifiers::NONE,
    }]);
    s.frame(vec![Event::PointerGone]);
    s.settle();
}
/// Click a text field by its accessible name and type into it.
fn type_into(s: &mut Shell, name: &str, text: &str) {
    let at = s.node(name).center();
    s.frame(vec![Event::PointerMoved(at)]);
    for pressed in [true, false] {
        s.frame(vec![Event::PointerButton {
            pos: at,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        }]);
    }
    s.frame(vec![Event::Text(text.into())]);
    s.settle();
}
fn root(s: &Shell) -> PathBuf {
    s.app.vault.as_ref().unwrap().root().to_path_buf()
}
fn saved(s: &mut Shell) -> Value {
    s.app.flush_settings();
    let text = fs::read_to_string(root(s).join(".note-lab/settings.json")).unwrap();
    serde_json::from_str(&text).unwrap()
}

#[test]
fn top_bold_keeps_the_selection_and_focus_and_one_undo_takes_it_back() {
    let start = "# Welcome\n\nmake this bold\n";
    let (mut s, id) = writer(start, "top");
    let (a, z) = (chars_to(start, "this"), chars_to(start, " bold"));
    select(&mut s, &id, a, z);
    // The bar sits under the document bar, above the writing.
    let bold = s.node("Bold");
    let line = char_rect(&s, start, a, z);
    assert!(bold.bottom() < line.top(), "{bold:?} {line:?}");
    s.click("Bold");
    assert_eq!(text(&s, &id), "# Welcome\n\nmake **this** bold\n");
    assert_eq!(
        selection(&s, &id),
        (a + 2, z + 2),
        "the word stays selected"
    );
    assert!(focused(&s, &id), "the note kept the keyboard");
    // One undo step.
    press(&mut s, Key::Z, CMD);
    assert_eq!(text(&s, &id), start);
    // The toolbar's own Undo and Redo use the same history.
    s.click("Redo");
    assert_eq!(text(&s, &id), "# Welcome\n\nmake **this** bold\n");
    s.click("Undo");
    assert_eq!(text(&s, &id), start);
    assert!(focused(&s, &id));
}

#[test]
fn the_headings_dropdown_sets_heading_2() {
    let start = "# Welcome\n\nA section title\n\nBody.\n";
    let (mut s, id) = writer(start, "top");
    let caret = chars_to(start, "section");
    select(&mut s, &id, caret, caret);
    s.click("Headings");
    assert!(has_node(&s, "Heading 2") && has_node(&s, "Body text"));
    s.click("Heading 2");
    assert_eq!(text(&s, &id), "# Welcome\n\n## A section title\n\nBody.\n");
    assert!(!has_node(&s, "Heading 2"), "the dropdown closed");
    assert!(focused(&s, &id));
}

#[test]
fn following_appears_above_the_selection_and_bold_works_from_it() {
    let start = "# Welcome\n\nFirst line here.\n\nmake this bold\n";
    let (mut s, id) = writer(start, "following");
    let caret = chars_to(start, "First");
    select(&mut s, &id, caret, caret);
    assert!(!has_node(&s, "Bold"), "no bar for a caret");
    let (a, z) = (chars_to(start, "this"), chars_to(start, " bold"));
    select(&mut s, &id, a, z);
    assert!(has_node(&s, "Bold"), "a selection brings the bar");
    let bar = s.node("Bold");
    let picked = char_rect(&s, start, a, z);
    assert!(bar.bottom() <= picked.top(), "above it: {bar:?} {picked:?}");
    assert!((bar.left() - picked.left()).abs() < 200.0, "near it");
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, s.size);
    assert!(screen.contains_rect(bar));
    s.click("Bold");
    assert_eq!(
        text(&s, &id),
        "# Welcome\n\nFirst line here.\n\nmake **this** bold\n"
    );
    assert!(focused(&s, &id));
    assert_eq!(selection(&s, &id), (a + 2, z + 2));
    assert!(has_node(&s, "Bold"), "still beside the selection");
}

#[test]
fn floating_can_be_dragged_and_its_place_persists() {
    let start = "# Welcome\n\nSome words.\n";
    let (mut s, id) = writer(start, "floating");
    select(&mut s, &id, 3, 3);
    let grip = s.node("Move the toolbar");
    let target = grip.center() + Vec2::new(-260.0, 220.0);
    drag(&mut s, grip.center(), target);
    let moved = s.node("Move the toolbar");
    assert!(
        (moved.center() - target).length() < 2.0,
        "{moved:?} {target:?}"
    );
    let json = saved(&mut s);
    let at = json["toolbar"]["floating"].as_array().unwrap().clone();
    assert_eq!(at.len(), 2);
    // Reopening: settings read again, the toolbar's state new.
    s.app.notebook_settings.reload();
    s.app.editing_toolbar = Default::default();
    s.wait_idle();
    s.settle();
    let again = s.node("Move the toolbar");
    assert!(
        (again.center() - moved.center()).length() < 1.5,
        "{again:?} {moved:?}"
    );
    // It still formats.
    let (a, z) = (chars_to(start, "Some"), chars_to(start, " words"));
    select(&mut s, &id, a, z);
    s.click("Italic");
    assert_eq!(text(&s, &id), "# Welcome\n\n*Some* words.\n");
}

#[test]
fn red_text_writes_the_span_and_read_and_live_preview_paint_it_red() {
    let start = "# Welcome\n\nmake this red\n";
    let (mut s, id) = writer(start, "top");
    let (a, z) = (chars_to(start, "this"), chars_to(start, " red"));
    select(&mut s, &id, a, z);
    s.click("Text colour");
    assert!(has_node(&s, "Text colour: Red") && has_node(&s, "Remove text colour"));
    s.click("Text colour: Red");
    assert_eq!(
        text(&s, &id),
        "# Welcome\n\nmake <span style=\"color: #c82828\">this</span> red\n"
    );
    let red = Color32::from_rgb(0xc8, 0x28, 0x28);
    // Live Preview paints the word red (light paper keeps the colour).
    assert!(
        colours_of(&s, "this").contains(&red),
        "{:?}",
        colours_of(&s, "this")
    );
    // With the caret elsewhere the tags fold away and the word stays red.
    select(&mut s, &id, 2, 2);
    assert!(colours_of(&s, "this").contains(&red));
    // The Read view too.
    s.app.mode = Mode::Read;
    s.settle();
    assert!(
        colours_of(&s, "this").contains(&red),
        "{:?}",
        colours_of(&s, "this")
    );
    assert!(
        !s.texts().iter().any(|(t, _)| t.contains("<span")),
        "no tags shown"
    );
    // Dark: lighter, still the same hue, readable on the paper.
    s.ctx.set_theme(egui::Theme::Dark);
    s.settle();
    let dark = colours_of(&s, "this");
    let shown = dark
        .iter()
        .find(|c| c.r() > c.g() + 40)
        .copied()
        .expect("a red run");
    let paper = theme::paper();
    let ratio = crate::theme_file::contrast(
        [shown.r(), shown.g(), shown.b()],
        [paper.r(), paper.g(), paper.b()],
    );
    assert!(ratio >= 4.5, "{shown:?} on {paper:?} is {ratio}");
}

#[test]
fn the_format_brush_copies_bold_and_italic_onto_another_word() {
    let start = "# Welcome\n\n***styled*** and plain\n";
    let (mut s, id) = writer(start, "top");
    let caret = chars_to(start, "yled");
    select(&mut s, &id, caret, caret);
    s.click("Format brush");
    assert!(s.app.editing_toolbar.brush.is_some(), "armed");
    let (a, z) = (chars_to(start, "plain"), chars_to(start, "plain") + 5);
    select(&mut s, &id, a, z);
    assert_eq!(text(&s, &id), "# Welcome\n\n***styled*** and ***plain***\n");
    assert!(s.app.editing_toolbar.brush.is_none(), "used once");
    // Esc cancels an armed brush.
    select(&mut s, &id, caret, caret);
    s.click("Format brush");
    assert!(s.app.editing_toolbar.brush.is_some());
    press(&mut s, Key::Escape, Modifiers::NONE);
    assert!(s.app.editing_toolbar.brush.is_none());
    select(&mut s, &id, 1, 3);
    assert_eq!(text(&s, &id), "# Welcome\n\n***styled*** and ***plain***\n");
}

#[test]
fn a_command_added_in_settings_gets_a_button_that_runs_it() {
    let (mut s, _id) = writer("# Welcome\n\nText.\n", "top");
    s.app.open_settings(&s.ctx.clone());
    s.settle();
    s.click("Toolbar");
    assert_eq!(s.app.settings_page(), Some("Toolbar"));
    // Settings search finds the row and brings it into view.
    type_into(&mut s, "Search settings", "add command");
    s.click("Add command…");
    assert_eq!(s.app.settings_page(), Some("Toolbar"));
    type_into(&mut s, "Find a command to add", "line numbers");
    s.click("Add Show line numbers");
    s.click("Done");
    assert!(!s.app.settings_open());
    let items = s
        .app
        .notebook_settings
        .settings
        .toolbar
        .items
        .clone()
        .unwrap();
    assert_eq!(items.last().unwrap().command, "Editing(LineNumbers)");
    // The bar is full at this width: the new button is under ».
    if !has_node(&s, "Show line numbers") {
        s.click("More tools");
    }
    assert!(has_node(&s, "Show line numbers"));
    assert!(!s.app.notebook_settings.settings.editor.line_numbers);
    s.click("Show line numbers");
    assert!(
        s.app.notebook_settings.settings.editor.line_numbers,
        "it ran"
    );
}

#[test]
fn reordering_in_settings_persists() {
    let (mut s, _id) = writer("# Welcome\n\nText.\n", "top");
    let (undo, redo) = (s.node("Undo"), s.node("Redo"));
    assert!(undo.left() < redo.left());
    s.app.open_settings(&s.ctx.clone());
    s.settle();
    s.click("Toolbar");
    // Drag Redo's handle above Undo's row.
    let from = s.node("Drag Redo").center();
    let to = s.node("Drag Undo").center() - Vec2::new(0.0, 10.0);
    drag(&mut s, from, to);
    let items = s
        .app
        .notebook_settings
        .settings
        .toolbar
        .items
        .clone()
        .unwrap();
    assert_eq!(items[0].command, "Toolbar(Redo)");
    assert_eq!(items[1].command, "Toolbar(Undo)");
    // The arrows move rows too.
    s.click("Move Undo down");
    let items = s
        .app
        .notebook_settings
        .settings
        .toolbar
        .items
        .clone()
        .unwrap();
    assert_eq!(items[2].command, "Toolbar(Undo)", "{:?}", &items[..3]);
    s.click("Move Undo up");
    s.click("Done");
    let json = saved(&mut s);
    assert_eq!(json["toolbar"]["items"][0]["command"], "Toolbar(Redo)");
    assert_eq!(json["toolbar"]["items"][1]["command"], "Toolbar(Undo)");
    assert_eq!(json["toolbar"]["version"], 1);
    // Read again from the file, the bar shows the new order.
    s.app.notebook_settings.reload();
    s.wait_idle();
    s.settle();
    assert!(s.node("Redo").left() < s.node("Undo").left());
}

#[test]
fn turning_the_feature_off_hides_the_toolbar() {
    let (mut s, _id) = writer("# Welcome\n\nText.\n", "top");
    assert!(has_node(&s, "Bold"));
    let mut next = s.app.notebook_settings.settings.clone();
    next.features.set("editing_toolbar", false);
    s.app.change_settings(&s.ctx.clone(), next);
    s.settle();
    assert!(!has_node(&s, "Bold") && !has_node(&s, "Headings"));
    // Its own palette commands go too; formatting commands stay.
    let entries = s.app.current_entries(&s.ctx.clone());
    assert!(!entries
        .iter()
        .any(|e| e.title == "Editing toolbar: position…"));
    assert!(entries.iter().any(|e| e.title == "Underline"));
    let mut next = s.app.notebook_settings.settings.clone();
    next.features.set("editing_toolbar", true);
    s.app.change_settings(&s.ctx.clone(), next);
    s.settle();
    assert!(has_node(&s, "Bold"));
    // Off as a position: no bar, the palette still formats.
    s.app.notebook_settings.settings.toolbar.position = "off".into();
    s.settle();
    assert!(!has_node(&s, "Bold"));
}

#[test]
fn the_position_command_opens_a_chooser_and_carets_explain_one_caret_tools() {
    let start = "# Welcome\n\ntwo words two\n";
    let (mut s, id) = writer(start, "top");
    s.app.run_command(
        &s.ctx.clone(),
        super::super::palette::Command::Toolbar(super::super::editing_toolbar::Act::Position),
    );
    s.settle();
    assert!(has_node(&s, "Following"));
    s.click("Following");
    assert_eq!(
        s.app.notebook_settings.settings.toolbar.position,
        "following"
    );
    // ⌘D selections: Bold repeats at each; a table explains itself.
    s.app.notebook_settings.settings.toolbar.position = "top".into();
    let a = chars_to(start, "two");
    select(&mut s, &id, a, a + 3);
    press(&mut s, Key::D, CMD);
    s.click("Bold");
    assert_eq!(text(&s, &id), "# Welcome\n\n**two** words **two**\n");
    let before = text(&s, &id);
    // A code block needs one caret (it is under » at this width).
    if !has_node(&s, "Code block") {
        s.click("More tools");
    }
    s.click("Code block");
    assert_eq!(text(&s, &id), before, "one caret only");
    assert!(s.app.notice.as_deref().unwrap_or("").contains("one caret"));
}

#[test]
fn the_pane_editor_has_its_own_top_bar() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let dir = tempfile::tempdir_in(root.join(".test-work")).unwrap();
    let main = "# Welcome\n\nMain words.\n";
    fs::write(dir.path().join("Welcome.md"), main).unwrap();
    let side = "# Side\n\nsome word here\n";
    fs::write(dir.path().join("Side.md"), side).unwrap();
    let mut s = Shell::open(dir, Vec2::new(1400.0, 850.0), 1.0);
    s.app.mode = Mode::Write;
    s.settle();
    let side_id = s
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
    let main_id = s.app.current.clone().unwrap();
    super::super::split::open(&s.ctx, &side_id);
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
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        }]);
    }
    s.settle();
    let split = super::super::split::editor_id(&side_id);
    let (a, z) = (chars_to(side, "word"), chars_to(side, " here"));
    let mut state = egui::text_edit::TextEditState::load(&s.ctx, split).unwrap_or_default();
    state
        .cursor
        .set_char_range(Some(CCursorRange::two(CCursor::new(a), CCursor::new(z))));
    state.store(&s.ctx, split);
    s.ctx.memory_mut(|m| m.request_focus(split));
    s.settle();
    // Two bars: the right-most Bold is the pane's.
    let bolds: Vec<egui::Rect> = s
        .output
        .platform_output
        .accesskit_update
        .as_ref()
        .unwrap()
        .nodes
        .iter()
        .filter(|(_, n)| n.label() == Some("Bold"))
        .filter_map(|(_, n)| n.bounds())
        .map(|b| {
            egui::Rect::from_min_max(
                egui::pos2(b.x0 as f32, b.y0 as f32),
                egui::pos2(b.x1 as f32, b.y1 as f32),
            )
        })
        .collect();
    assert_eq!(bolds.len(), 2, "{bolds:?}");
    let at = bolds
        .iter()
        .max_by(|a, b| a.left().total_cmp(&b.left()))
        .unwrap()
        .center();
    s.frame(vec![Event::PointerMoved(at)]);
    for pressed in [true, false] {
        s.frame(vec![Event::PointerButton {
            pos: at,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        }]);
    }
    s.frame(vec![Event::PointerGone]);
    s.settle();
    assert_eq!(
        s.app.buffers[&side_id].text,
        "# Side\n\nsome **word** here\n"
    );
    assert_eq!(
        s.app.buffers[&main_id].text, main,
        "the main note is untouched"
    );
    assert!(
        s.ctx.memory(|m| m.has_focus(split)),
        "the pane kept the keyboard"
    );
}

// ---------------------------------------------------------------- shots

#[test]
#[ignore = "writes review screenshots; set NOTE_LAB_TOOLBAR_SHOTS to an output folder"]
fn toolbar_review_shots() {
    let Some(out) = std::env::var_os("NOTE_LAB_TOOLBAR_SHOTS").map(PathBuf::from) else {
        return;
    };
    fs::create_dir_all(&out).unwrap();
    let note = "# Field notes\n\nThe **morning** survey covered the *north* ridge. Two readings were <span style=\"color: #c82828\">out of range</span> and one was <mark class=\"yellow\">marked for review</mark>.\n\n<p align=\"center\">A centred line with ==a highlight== and <u>underlined</u> words.</p>\n\n- Recheck the gauges\n- [ ] File the report\n\n> [!tip] Keep the samples cold\n> They spoil within the day.\n";
    for dark in [false, true] {
        let mode = if dark { "dark" } else { "light" };
        for position in ["top", "following", "floating"] {
            let (mut s, id) = writer(note, position);
            if dark {
                s.ctx.set_theme(egui::Theme::Dark);
            }
            s.settle();
            let (a, z) = (chars_to(note, "survey"), chars_to(note, " covered"));
            select(&mut s, &id, a, z);
            if position == "floating" {
                s.app.editing_toolbar.float_pos = Some(egui::pos2(520.0, 360.0));
                s.settle();
            }
            s.shoot(&out.join(format!("toolbar-{position}-{mode}.png")));
            if position == "top" {
                s.click("Text colour");
                s.shoot(&out.join(format!("toolbar-colour-menu-{mode}.png")));
                s.frame(vec![Event::Key {
                    key: Key::Escape,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: Modifiers::NONE,
                }]);
                s.settle();
                s.click("Background colour");
                s.shoot(&out.join(format!("toolbar-ground-menu-{mode}.png")));
                s.frame(vec![Event::Key {
                    key: Key::Escape,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: Modifiers::NONE,
                }]);
                s.settle();
                s.click("More tools");
                s.shoot(&out.join(format!("toolbar-overflow-{mode}.png")));
                s.app.mode = Mode::Read;
                s.settle();
                s.shoot(&out.join(format!("toolbar-read-colours-{mode}.png")));
                s.app.mode = Mode::Write;
                s.app.notebook_settings.settings.toolbar.labels = true;
                s.app.notebook_settings.settings.toolbar.rows = "wrap".into();
                s.app.notebook_settings.settings.toolbar.background = "accent".into();
                s.settle();
                s.shoot(&out.join(format!("toolbar-top-labels-wrap-{mode}.png")));
                s.app.open_settings(&s.ctx.clone());
                s.settle();
                s.click("Toolbar");
                s.shoot(&out.join(format!("toolbar-settings-{mode}.png")));
            }
        }
    }
}

// ---------------------------------------------------------------- profile

/// A long note; with `colours`, each section has a coloured phrase.
fn long_note(target: usize, colours: bool) -> String {
    let mut text = String::from("# Long writing\n\n");
    let mut i = 0;
    while text.len() < target {
        let phrase = if colours {
            "<span style=\"color: #1f5fd0\">a coloured phrase</span>"
        } else {
            "a plain phrase of words"
        };
        text.push_str(&format!(
            "## Section {i}\n\nA paragraph with **strong words**, *emphasis*, `inline code` and a \
             [[Linked note {i}]] that runs on for a while to fill the line, with \
             {phrase} in it.\n\n- First item with a #tag\n\
             - [x] Done task\n> A quoted thought for section {i}.\n\n"
        ));
        i += 1;
    }
    text
}

#[test]
#[ignore = "Opt-in Write view CPU profile with the toolbar, not a correctness test"]
fn profile_write_view_with_the_toolbar() {
    fn median(mut v: Vec<f64>) -> f64 {
        v.sort_by(f64::total_cmp);
        v[v.len() / 2]
    }
    let plain = long_note(200_000, false);
    let coloured = long_note(200_000, true);
    // The styling pass alone, with and without coloured spans.
    let mut layout = vec![(vec![], "plain"), (vec![], "coloured")];
    for _ in 0..15 {
        for (k, text) in [&plain, &coloured].into_iter().enumerate() {
            let started = std::time::Instant::now();
            std::hint::black_box(markdown_style::live(text, 16.0, 680.0, None));
            layout[k].0.push(started.elapsed().as_secs_f64() * 1000.0);
        }
    }
    // (note, toolbar position, feature on)
    let configs = [
        ("plain", "off", false),
        ("plain", "off", true),
        ("plain", "top", true),
        ("plain", "following", true),
        ("coloured", "off", false),
        ("coloured", "top", true),
        ("coloured", "following", true),
        ("coloured", "floating", true),
    ];
    // Rounds alternate the configurations, so a busy machine slows each
    // alike; each round's medians are kept and their median reported.
    let mut runs: Vec<(Vec<f64>, Vec<f64>)> = vec![(vec![], vec![]); configs.len()];
    for _round in 0..5 {
        for (k, (note, position, feature)) in configs.iter().enumerate() {
            let text = if *note == "plain" { &plain } else { &coloured };
            let mut app = NoteLabApp::empty();
            app.apply_snapshot(Snapshot::new(vec![Note::new(
                "w".into(),
                "Long writing.md".into(),
                text.clone(),
            )]));
            app.select("w");
            app.mode = Mode::Write;
            app.editor_focus = true;
            app.notebook_settings.settings.toolbar.position = (*position).into();
            if !feature {
                app.notebook_settings
                    .settings
                    .features
                    .set(super::super::editing_toolbar::FEATURE, false);
            }
            let ctx = egui::Context::default();
            ctx.set_os(egui::os::OperatingSystem::Mac);
            NoteLabApp::configure_style(&ctx);
            let editor = super::super::link_editor::editor_id("w");
            let (mut idle, mut typing) = (vec![], vec![]);
            for frame in 0..44 {
                if frame == 4 {
                    // A selection near the top, so Following shows.
                    let mut state =
                        egui::text_edit::TextEditState::load(&ctx, editor).unwrap_or_default();
                    state.cursor.set_char_range(Some(CCursorRange::two(
                        CCursor::new(20),
                        CCursor::new(26),
                    )));
                    state.store(&ctx, editor);
                }
                let events = if frame >= 24 {
                    vec![Event::Text("a".into())]
                } else {
                    vec![]
                };
                let started = std::time::Instant::now();
                let out = ctx.run(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            Vec2::new(1280.0, 850.0),
                        )),
                        time: Some(frame as f64 * 0.1),
                        focused: true,
                        events,
                        ..Default::default()
                    },
                    |ctx| {
                        app.toolbar(ctx);
                        app.status(ctx);
                        app.navigation(ctx);
                        app.document(ctx);
                    },
                );
                std::hint::black_box(ctx.tessellate(out.shapes, out.pixels_per_point));
                let ms = started.elapsed().as_secs_f64() * 1000.0;
                if (8..24).contains(&frame) {
                    idle.push(ms);
                } else if frame >= 28 {
                    typing.push(ms);
                }
            }
            assert!(
                app.buffers["w"].text.len() > text.len(),
                "typing reached the editor"
            );
            runs[k].0.push(median(idle));
            runs[k].1.push(median(typing));
        }
    }
    let rows: Vec<serde_json::Value> = configs
        .iter()
        .zip(runs)
        .map(|((note, position, feature), (idle, typing))| {
            serde_json::json!({
                "note": note,
                "position": position,
                "feature_on": feature,
                "idle_median_ms": median(idle.clone()),
                "typing_median_ms": median(typing.clone()),
                "idle_rounds_ms": idle,
                "typing_rounds_ms": typing,
            })
        })
        .collect();
    let layout: Vec<serde_json::Value> = layout
        .into_iter()
        .map(|(v, note)| serde_json::json!({"note": note, "live_layout_median_ms": median(v)}))
        .collect();
    println!(
        "TOOLBAR_PROFILE {}",
        serde_json::json!({
            "optimized": !cfg!(debug_assertions),
            "bytes": plain.len(),
            "viewport": [1280, 850],
            "rounds": 5,
            "layout_only": layout,
            "rows": rows,
        })
    );
}
