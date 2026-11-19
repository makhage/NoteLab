//! Settings through the app's real frames (settings slice): the dialog,
//! saving and reopening, custom shortcuts, daily notes, new notes, pasting a
//! picture and opening attachments.
use super::*;
use crate::desktop::palette;
use serde_json::Value;

fn work() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(".test-work")
}
fn notebook(files: &[(&str, &str)]) -> tempfile::TempDir {
    let dir = tempfile::tempdir_in(work()).unwrap();
    for (path, text) in files {
        let path = dir.path().join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
    dir
}
fn showing(s: &Shell, text: &str) -> bool {
    s.texts().iter().any(|(t, _)| t == text)
}
fn has_node(s: &Shell, name: &str) -> bool {
    s.output
        .platform_output
        .accesskit_update
        .as_ref()
        .is_some_and(|u| u.nodes.iter().any(|(_, n)| n.label() == Some(name)))
}
fn root(s: &Shell) -> PathBuf {
    s.app.vault.as_ref().unwrap().root().to_path_buf()
}
/// Frames until the settings file holds every change.
fn wait_saved(s: &mut Shell) {
    let start = std::time::Instant::now();
    while s.app.notebook_settings.pending() {
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "settings never saved"
        );
        std::thread::sleep(Duration::from_millis(20));
        s.frame(vec![]);
    }
}
fn saved_json(s: &Shell) -> Value {
    let text = fs::read_to_string(root(s).join(".note-lab/settings.json")).unwrap();
    serde_json::from_str(&text).unwrap()
}
fn open_settings(s: &mut Shell) {
    s.frame(vec![key(egui::Key::Comma, true)]);
    s.settle();
    assert!(s.app.settings_open(), "⌘, opens Settings");
}
/// The text field with this accessible label (its caption has the same words).
fn field(s: &Shell, name: &str) -> egui::Pos2 {
    let update = s.output.platform_output.accesskit_update.as_ref().unwrap();
    let (_, node) = update
        .nodes
        .iter()
        .find(|(_, n)| n.role() == egui::accesskit::Role::TextInput && n.label() == Some(name))
        .unwrap_or_else(|| panic!("no field {name:?}"));
    let b = node.bounds().unwrap();
    egui::pos2(((b.x0 + b.x1) / 2.0) as f32, ((b.y0 + b.y1) / 2.0) as f32)
}
/// Replace a settings field's text and press Return.
fn type_into(s: &mut Shell, name: &str, text: &str) {
    let at = field(s, name);
    s.frame(vec![egui::Event::PointerMoved(at)]);
    for pressed in [true, false] {
        s.frame(vec![egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        }]);
    }
    s.frame(vec![egui::Event::PointerGone]);
    s.frame(vec![key(egui::Key::A, true)]);
    s.frame(vec![egui::Event::Text(text.into())]);
    s.frame(vec![key(egui::Key::Enter, false)]);
    s.settle();
}
fn chord(key: egui::Key, modifiers: egui::Modifiers) -> egui::Event {
    egui::Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers,
    }
}
fn cmd() -> egui::Modifiers {
    egui::Modifiers {
        mac_cmd: true,
        command: true,
        ..Default::default()
    }
}
/// The font of the first text shape whose text is exactly `text`.
fn font_of(s: &Shell, text: &str) -> Option<egui::FontId> {
    fn visit(shape: &egui::Shape, text: &str) -> Option<egui::FontId> {
        match shape {
            egui::Shape::Text(t) if t.galley.job.text == text => {
                Some(t.galley.job.sections.first()?.format.font_id.clone())
            }
            egui::Shape::Vec(v) => v.iter().find_map(|s| visit(s, text)),
            _ => None,
        }
    }
    s.output.shapes.iter().find_map(|c| visit(&c.shape, text))
}

const PARAGRAPH: &str = "A good notebook helps ideas stay close to the work that gives them meaning. Note Lab keeps your writing in ordinary Markdown files and makes the paths between notes easy to follow.";

#[test]
fn settings_changed_in_the_dialog_apply_at_once_save_and_return_on_reopen() {
    let mut s = Shell::eight(Vec2::new(1280.0, 850.0), 1.0);
    s.app.mode = Mode::Read;
    s.settle();
    let body = font_of(&s, PARAGRAPH).expect("the paragraph in Read view");
    assert_eq!(body.size, 17.0);
    assert_eq!(body.family, egui::FontFamily::Proportional);
    open_settings(&mut s);
    assert!(showing(&s, "Settings") && has_node(&s, "Appearance") && has_node(&s, "Hotkeys"));
    // Appearance: each choice shows at once.
    s.click("Dark");
    assert_eq!(
        s.ctx.options(|o| o.theme_preference),
        egui::ThemePreference::Dark
    );
    assert!(theme::dark());
    s.click("Accent: Teal");
    assert_eq!(theme::blue(), Color32::from_rgb(84, 196, 204));
    assert_eq!(s.ctx.style().visuals.hyperlink_color, theme::blue());
    s.click("Larger text");
    s.click("Larger text");
    assert!(showing(&s, "18 pt"));
    let body = font_of(&s, PARAGRAPH).expect("the paragraph in Read view");
    assert_eq!(body.size, 17.0 * 18.0 / 16.0);
    s.click("Serif");
    s.settle();
    if fonts::serif_available() {
        let body = font_of(&s, PARAGRAPH).unwrap();
        assert_eq!(body.family, egui::FontFamily::Name(fonts::READING.into()));
    }
    // Writing: the same switches the palette uses.
    s.click("Writing");
    s.click("Check spelling");
    assert!(palette::view_flag(&s.ctx, palette::VIEW_NO_SPELLCHECK));
    s.click("Smart lists");
    assert!(palette::view_flag(&s.ctx, palette::VIEW_NO_SMART_LISTS));
    s.click("Write view");
    // Done writes the file at once.
    s.click("Done");
    assert!(!s.app.settings_open());
    wait_saved(&mut s);
    let json = saved_json(&s);
    assert_eq!(json["version"], 1);
    assert_eq!(json["appearance"]["theme"], "dark");
    assert_eq!(json["appearance"]["accent"], "teal");
    assert_eq!(json["appearance"]["text_size"], 18.0);
    assert_eq!(json["appearance"]["reading_font"], "serif");
    assert_eq!(json["editor"]["spellcheck"], false);
    assert_eq!(json["editor"]["smart_lists"], false);
    assert_eq!(json["editor"]["auto_pair"], true);
    assert_eq!(json["editor"]["default_view"], "write");
    // Opening another note now opens it in Write view.
    assert_eq!(s.app.mode, Mode::Read);
    s.select("Idea garden.md");
    assert_eq!(s.app.mode, Mode::Write);

    // Reopen the notebook in a fresh window: everything comes back.
    let dir = s._dir.take().unwrap();
    drop(s);
    theme::set_accent(0);
    theme::set_text_scale(1.0);
    let s = Shell::open(dir, Vec2::new(1280.0, 850.0), 1.0);
    assert_eq!(
        s.ctx.options(|o| o.theme_preference),
        egui::ThemePreference::Dark
    );
    assert_eq!(theme::blue(), Color32::from_rgb(84, 196, 204));
    assert_eq!(theme::text_scale(), 18.0 / 16.0);
    assert!(palette::view_flag(&s.ctx, palette::VIEW_NO_SPELLCHECK));
    assert!(palette::view_flag(&s.ctx, palette::VIEW_NO_SMART_LISTS));
    assert!(!palette::view_flag(&s.ctx, palette::VIEW_NO_AUTOPAIR));
    // The notebook opens in the chosen view, with the larger type.
    assert_eq!(s.app.mode, Mode::Write);
    let job = super::super::markdown_style::layout("Plain words", 16.0, 400.0);
    assert_eq!(job.sections[0].format.font_id.size, 18.0);
    // Nothing was changed, so nothing is written again.
    assert!(!s.app.notebook_settings.pending());
}

#[test]
fn a_save_from_the_dialog_keeps_what_a_newer_build_wrote() {
    let newer = r#"{
  "version": 3,
  "compatible": 1,
  "sync": {"provider": "none", "interval": 30},
  "appearance": {"theme": "sepia", "contrast": "high"},
  "editor": {"vim": true},
  "hotkeys": {"Summarize": ["Cmd+Shift+U"]}
}"#;
    let dir = notebook(&[
        ("Welcome.md", "# Welcome\n"),
        (".note-lab/settings.json", newer),
    ]);
    let mut s = Shell::open(dir, Vec2::new(1280.0, 850.0), 1.0);
    // An unknown theme follows the system; it is not rewritten by opening.
    assert_eq!(
        s.ctx.options(|o| o.theme_preference),
        egui::ThemePreference::System
    );
    assert!(!s.app.notebook_settings.pending());
    open_settings(&mut s);
    s.click("Accent: Violet");
    s.frame(vec![key(egui::Key::Escape, false)]);
    s.settle();
    assert!(!s.app.settings_open());
    wait_saved(&mut s);
    let json = saved_json(&s);
    assert_eq!(json["version"], 3);
    assert_eq!(json["sync"]["provider"], "none");
    assert_eq!(json["sync"]["interval"], 30);
    assert_eq!(json["appearance"]["theme"], "sepia");
    assert_eq!(json["appearance"]["contrast"], "high");
    assert_eq!(json["appearance"]["accent"], "violet");
    assert_eq!(json["editor"]["vim"], true);
    assert_eq!(json["hotkeys"]["Summarize"][0], "Cmd+Shift+U");
}

#[test]
fn a_file_changed_elsewhere_is_not_overwritten() {
    let dir = notebook(&[("Welcome.md", "# Welcome\n")]);
    let mut s = Shell::open(dir, Vec2::new(1280.0, 850.0), 1.0);
    open_settings(&mut s);
    s.click("Accent: Green");
    s.click("Done");
    wait_saved(&mut s);
    // Another window saves its own settings meanwhile.
    let path = root(&s).join(".note-lab/settings.json");
    let elsewhere = fs::read_to_string(&path)
        .unwrap()
        .replace("\"green\"", "\"rose\"");
    fs::write(&path, &elsewhere).unwrap();
    open_settings(&mut s);
    s.click("Accent: Amber");
    s.click("Done");
    let start = std::time::Instant::now();
    while s.app.notice.is_none() {
        assert!(start.elapsed() < Duration::from_secs(10));
        std::thread::sleep(Duration::from_millis(20));
        s.frame(vec![]);
    }
    let notice = s.app.notice.clone().unwrap();
    assert!(notice.contains("changed in another window"), "{notice}");
    assert_eq!(fs::read_to_string(&path).unwrap(), elsewhere);
    // The choice still applies in this window.
    assert_eq!(theme::accent_now(), theme::accent_index("amber"));
}

#[test]
fn a_rebound_palette_command_runs_by_its_new_chord_after_conflicts_are_shown() {
    let mut s = Shell::eight(Vec2::new(1280.0, 850.0), 1.0);
    open_settings(&mut s);
    s.click("Hotkeys");
    // Every palette command is listed with its shortcut.
    type_into(&mut s, "Filter commands", "search notes");
    assert!(showing(&s, "Search notes") && showing(&s, "⌘K"));
    type_into(&mut s, "Filter commands", "show graph view");
    assert!(showing(&s, "No shortcut"));
    // Assign ⌥⌘G by pressing it.
    s.click("Assign shortcut for Show Graph view");
    assert!(showing(
        &s,
        "Press the new shortcut for Show Graph view. Esc cancels."
    ));
    s.frame(vec![chord(egui::Key::G, cmd() | egui::Modifiers::ALT)]);
    s.settle();
    assert!(showing(&s, "⌥⌘G"));
    // A built-in shortcut in use is shown before anything is saved.
    type_into(&mut s, "Filter commands", "show read view");
    s.click("Assign shortcut for Show Read view");
    s.frame(vec![chord(egui::Key::K, cmd())]);
    s.settle();
    assert!(showing(
        &s,
        "⌘K is the built-in shortcut for Search notes. Use it for Show Read view instead? Search notes will lose it."
    ));
    assert!(!s
        .app
        .notebook_settings
        .settings
        .hotkeys
        .contains_key("Read"));
    s.click("Assign anyway");
    // Typing keys and editing keys are refused with the reason.
    type_into(&mut s, "Filter commands", "focus mode");
    s.click("Assign shortcut for Enter focus mode");
    s.frame(vec![chord(egui::Key::C, cmd())]);
    s.settle();
    assert!(s
        .texts()
        .iter()
        .any(|(t, _)| t.starts_with("⌘C is kept for Copy.")));
    s.frame(vec![key(egui::Key::Escape, false)]);
    s.settle();
    assert!(s.app.settings_open(), "Esc cancels the capture first");
    s.click("Done");
    wait_saved(&mut s);
    let json = saved_json(&s);
    assert_eq!(json["hotkeys"]["Graph"][0], "Alt+Cmd+G");
    assert_eq!(json["hotkeys"]["Read"][0], "Cmd+K");
    assert_eq!(json["hotkeys"]["Search"], Value::Array(vec![]));
    // The new chord runs the command from anywhere in the window.
    assert_eq!(s.app.mode, Mode::Read);
    s.frame(vec![chord(egui::Key::G, cmd() | egui::Modifiers::ALT)]);
    s.settle();
    assert_eq!(s.app.mode, Mode::Map);
    // ⌘K now shows Read view and no longer opens search.
    s.frame(vec![key(egui::Key::K, true)]);
    s.settle();
    assert_eq!(s.app.mode, Mode::Read);
    assert!(!s.app.search_open);
    // Built-in shortcuts nobody changed keep working.
    s.frame(vec![key(egui::Key::P, true)]);
    s.settle();
    assert!(showing(&s, "Command palette"));
    // The palette shows the shortcuts in force.
    s.frame(vec![egui::Event::Text("view".into())]);
    s.settle();
    assert!(showing(&s, "⌥⌘G"));
    s.frame(vec![key(egui::Key::Escape, false)]);
    s.settle();
    // Removing the shortcut stops it; reset gives Search its own back.
    open_settings(&mut s);
    s.click("Hotkeys");
    type_into(&mut s, "Filter commands", "show graph view");
    s.click("Remove shortcut for Show Graph view");
    type_into(&mut s, "Filter commands", "search notes");
    s.click("Reset shortcut for Search notes");
    s.click("Done");
    wait_saved(&mut s);
    s.frame(vec![chord(egui::Key::G, cmd() | egui::Modifiers::ALT)]);
    s.settle();
    assert_eq!(s.app.mode, Mode::Read);
    // Search's ⌘K was given back, so Show Read view lost it.
    s.frame(vec![key(egui::Key::K, true)]);
    s.settle();
    assert!(s.app.search_open);
    let json = saved_json(&s);
    assert!(json["hotkeys"].get("Search").is_none(), "{json}");
}

#[test]
fn daily_notes_use_the_folder_format_and_template_from_settings() {
    let dir = notebook(&[
        ("Welcome.md", "# Welcome\n"),
        (
            "Patterns/Morning.md",
            "Started {{date}} at {{time}} for {{title}}.\n",
        ),
        ("2020-01-01.md", "# An old daily note\n"),
    ]);
    let mut s = Shell::open(dir, Vec2::new(1280.0, 850.0), 1.0);
    open_settings(&mut s);
    s.click("Templates");
    type_into(&mut s, "Templates folder", "Patterns");
    type_into(&mut s, "{{date}} format", "dddd D MMMM YYYY");
    s.click("Daily notes");
    type_into(&mut s, "Daily notes folder", "Journal/Days");
    type_into(&mut s, "Date format", "DD.MM.YYYY ddd");
    type_into(&mut s, "Daily template", "Patterns/Morning");
    // A pattern without a whole date is refused, and the last good one kept.
    type_into(&mut s, "Date format", "YYYY-MM");
    assert!(showing(
        &s,
        "A daily note name needs the year, month and day (like YYYY-MM-DD)."
    ));
    assert_eq!(
        s.app.notebook_settings.settings.daily.format,
        "DD.MM.YYYY ddd"
    );
    s.click("Done");
    wait_saved(&mut s);
    // Today's note is made in the new folder, named and filled as set.
    let (today, time) = crate::dates::now();
    let name = crate::date_format::format("DD.MM.YYYY ddd", today, time);
    s.frame(vec![key(egui::Key::P, true)]);
    s.settle();
    s.frame(vec![egui::Event::Text("open today's daily note".into())]);
    s.frame(vec![key(egui::Key::Enter, false)]);
    s.wait_idle();
    let path = root(&s).join(format!("Journal/Days/{name}.md"));
    let text = fs::read_to_string(&path).unwrap();
    let date = crate::date_format::format("dddd D MMMM YYYY", today, time);
    assert!(
        text.starts_with(&format!("Started {date} at "))
            && text.ends_with(&format!(" for {name}.\n")),
        "{text}"
    );
    let current = s.app.current.clone().unwrap();
    assert_eq!(
        s.app.buffers[&current].path,
        format!("Journal/Days/{name}.md")
    );
    // Opening it again finds it rather than making another.
    s.select("Welcome.md");
    s.frame(vec![key(egui::Key::P, true)]);
    s.settle();
    s.frame(vec![egui::Event::Text("open today's daily note".into())]);
    s.frame(vec![key(egui::Key::Enter, false)]);
    s.wait_idle();
    assert_eq!(s.app.current.as_ref(), Some(&current));
    assert_eq!(
        fs::read_dir(root(&s).join("Journal/Days")).unwrap().count(),
        1
    );
    // The template folder from settings feeds the palette.
    s.frame(vec![key(egui::Key::P, true)]);
    s.settle();
    s.frame(vec![egui::Event::Text("insert template".into())]);
    s.settle();
    assert!(showing(&s, "Insert template: Morning"));
}

#[test]
fn new_notes_go_to_the_folder_from_settings() {
    let dir = notebook(&[
        ("Welcome.md", "# Welcome\n"),
        ("Projects/Plan.md", "# Plan\n"),
    ]);
    fs::create_dir(dir.path().join("Inbox")).unwrap();
    let mut s = Shell::open(dir, Vec2::new(1280.0, 850.0), 1.0);
    open_settings(&mut s);
    s.click("Files");
    s.click("A chosen folder");
    type_into(&mut s, "Folder for new notes", "../outside");
    assert!(s
        .texts()
        .iter()
        .any(|(t, _)| t.starts_with("Use a folder inside this notebook")));
    type_into(&mut s, "Folder for new notes", "Inbox/");
    s.click("Done");
    wait_saved(&mut s);
    assert_eq!(saved_json(&s)["files"]["new_note_folder"], "Inbox");
    s.frame(vec![key(egui::Key::N, true)]);
    s.settle();
    assert_eq!(s.app.new_note.as_ref().unwrap().path, "Inbox/Untitled");
    s.click("Create note");
    s.wait_idle();
    assert!(root(&s).join("Inbox/Untitled.md").is_file());
    // "The current note's folder" follows the open note.
    open_settings(&mut s);
    s.click("Files");
    s.click("The current note's folder");
    s.click("Done");
    s.select("Projects/Plan.md");
    s.frame(vec![key(egui::Key::N, true)]);
    s.settle();
    assert_eq!(s.app.new_note.as_ref().unwrap().path, "Projects/Untitled");
}

#[test]
fn palette_toggles_and_the_dialog_stay_in_step() {
    let mut s = Shell::eight(Vec2::new(1280.0, 850.0), 1.0);
    let run = |s: &mut Shell, query: &str| {
        s.frame(vec![key(egui::Key::P, true)]);
        s.settle();
        s.frame(vec![egui::Event::Text(query.into())]);
        s.frame(vec![key(egui::Key::Enter, false)]);
        s.settle();
    };
    run(&mut s, "turn spellcheck off");
    run(&mut s, "turn smart lists off");
    run(&mut s, "use dark appearance");
    let e = &s.app.notebook_settings.settings.editor;
    assert!(!e.spellcheck && !e.smart_lists && e.auto_pair);
    assert_eq!(s.app.notebook_settings.settings.appearance.theme, "dark");
    wait_saved(&mut s);
    assert_eq!(saved_json(&s)["editor"]["spellcheck"], false);
    // The dialog shows the same switches; turning one back on reaches the palette.
    open_settings(&mut s);
    s.click("Writing");
    s.click("Check spelling");
    assert!(!palette::view_flag(&s.ctx, palette::VIEW_NO_SPELLCHECK));
    s.click("Done");
    s.frame(vec![key(egui::Key::P, true)]);
    s.settle();
    s.frame(vec![egui::Event::Text("spellcheck".into())]);
    s.settle();
    assert!(showing(&s, "Turn spellcheck off"));
    s.frame(vec![key(egui::Key::Escape, false)]);
    // Smart lists off: Return in a list is a plain new line.
    s.app.mode = Mode::Write;
    s.app.editor_focus = true;
    s.settle();
    let id = s.app.current.clone().unwrap();
    let editor = super::super::link_editor::editor_id(&id);
    s.app.buffers.get_mut(&id).unwrap().text = "- one".into();
    let mut state = egui::text_edit::TextEditState::load(&s.ctx, editor).unwrap_or_default();
    state
        .cursor
        .set_char_range(Some(egui::text::CCursorRange::one(
            egui::text::CCursor::new(5),
        )));
    state.store(&s.ctx, editor);
    s.settle();
    s.frame(vec![key(egui::Key::Enter, false)]);
    s.settle();
    assert_eq!(s.app.buffers[&id].text, "- one\n");
}

#[test]
fn pasting_a_picture_saves_it_in_the_attachments_folder_and_links_it_in_one_undo() {
    let start = "# Welcome\n\nStart here.\n";
    let dir = notebook(&[("Welcome.md", start)]);
    let mut s = Shell::open(dir, Vec2::new(1280.0, 850.0), 1.0);
    // The attachments folder is a setting.
    open_settings(&mut s);
    s.click("Files");
    type_into(&mut s, "Attachments folder", "Media/Pasted");
    s.click("Done");
    wait_saved(&mut s);
    s.app.mode = Mode::Write;
    s.app.editor_focus = true;
    s.settle();
    let id = s.app.current.clone().unwrap();
    let editor = super::super::link_editor::editor_id(&id);
    let mut state = egui::text_edit::TextEditState::load(&s.ctx, editor).unwrap_or_default();
    let at = start.find("Start here.").unwrap() + "Start here.".len();
    state
        .cursor
        .set_char_range(Some(egui::text::CCursorRange::one(
            egui::text::CCursor::new(at),
        )));
    state.store(&s.ctx, editor);
    s.settle();
    let release = |s: &mut Shell| {
        s.frame(vec![egui::Event::Key {
            key: egui::Key::V,
            physical_key: None,
            pressed: false,
            repeat: false,
            modifiers: cmd(),
        }]);
        s.wait_idle();
    };
    // ⌘V with text on the clipboard is a text paste, untouched.
    s.frame(vec![egui::Event::Paste("words".into())]);
    release(&mut s);
    assert!(s.app.buffers[&id].text.contains("Start here.words"));
    s.frame(vec![key(egui::Key::Z, true)]);
    s.settle();
    assert_eq!(s.app.buffers[&id].text, start);
    // A plain v typed (press and release) pastes nothing.
    s.frame(vec![key(egui::Key::V, false)]);
    release(&mut s);
    assert!(!root(&s).join("Media").exists());
    // ⌘V with only a picture: egui sends just the V release.
    let mut state = egui::text_edit::TextEditState::load(&s.ctx, editor).unwrap_or_default();
    state
        .cursor
        .set_char_range(Some(egui::text::CCursorRange::one(
            egui::text::CCursor::new(at),
        )));
    state.store(&s.ctx, editor);
    s.settle();
    super::super::paste::inject_picture(
        &s.ctx,
        super::super::paste::Picture {
            width: 4,
            height: 2,
            rgba: [200u8, 40, 40, 255].repeat(8),
        },
    );
    release(&mut s);
    let folder = root(&s).join("Media/Pasted");
    let files: Vec<_> = fs::read_dir(&folder)
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    assert_eq!(files.len(), 1, "{files:?}");
    let name = &files[0];
    assert!(
        name.starts_with("Pasted picture ") && name.ends_with(".png"),
        "{name}"
    );
    let picture = image::load_from_memory(&fs::read(folder.join(name)).unwrap())
        .unwrap()
        .to_rgba8();
    assert_eq!(picture.dimensions(), (4, 2));
    assert_eq!(picture.get_pixel(3, 1).0, [200, 40, 40, 255]);
    assert_eq!(
        s.app.buffers[&id].text,
        format!("# Welcome\n\nStart here.![[{name}]]\n")
    );
    let notice = s.app.notice.clone().unwrap();
    assert!(
        notice.starts_with("Pasted the picture into Media/Pasted/."),
        "{notice}"
    );
    // One undo takes the link out; the file stays.
    s.frame(vec![key(egui::Key::Z, true)]);
    s.settle();
    assert_eq!(s.app.buffers[&id].text, start);
    assert!(folder.join(name).is_file());
    // An empty clipboard pastes nothing and says why.
    release(&mut s);
    let notice = s.app.notice.clone().unwrap();
    assert!(notice.starts_with("Nothing pasted:"), "{notice}");
    assert_eq!(s.app.buffers[&id].text, start);
}

#[test]
fn attachments_open_in_their_app_and_anything_else_is_shown_in_finder() {
    let dir = notebook(&[("Welcome.md", "# Welcome\n")]);
    fs::write(dir.path().join("Plan.pdf"), b"%PDF-1.4").unwrap();
    fs::write(dir.path().join("install.sh"), b"echo hi").unwrap();
    let mut s = Shell::open(dir, Vec2::new(1280.0, 850.0), 1.0);
    s.frame(vec![key(egui::Key::P, true)]);
    s.settle();
    s.frame(vec![egui::Event::Text("show attachments".into())]);
    s.frame(vec![key(egui::Key::Enter, false)]);
    let start = std::time::Instant::now();
    while !has_node(&s, "Open install.sh") {
        assert!(start.elapsed() < Duration::from_secs(10));
        std::thread::sleep(Duration::from_millis(20));
        s.frame(vec![]);
    }
    s.settle();
    s.click("Open Plan.pdf");
    s.click("Open install.sh");
    let opened = super::super::open_with::opened(&s.ctx);
    let names: Vec<_> = opened
        .iter()
        .map(|(p, reveal)| {
            (
                p.file_name().unwrap().to_string_lossy().into_owned(),
                *reveal,
            )
        })
        .collect();
    assert_eq!(
        names,
        [
            ("Plan.pdf".to_string(), false),
            ("install.sh".to_string(), true)
        ]
    );
    let notice = s.app.notice.clone().unwrap();
    assert!(
        notice.contains("opens documents, pictures and media only")
            && notice.contains("shown in Finder"),
        "{notice}"
    );
}

#[test]
fn every_accent_keeps_text_readable_in_both_appearances() {
    for (i, accent) in theme::ACCENTS.iter().enumerate() {
        theme::set_accent(i);
        for dark in [false, true] {
            theme::set_dark(dark);
            for ground in [
                theme::paper(),
                theme::nav(),
                theme::surface(),
                theme::rail(),
                theme::canvas(),
            ] {
                assert!(
                    contrast(theme::blue(), ground) >= 4.5,
                    "{} accent, dark={dark}",
                    accent.name
                );
            }
            for fill in [theme::accent_fill(), theme::accent_down()] {
                assert!(
                    contrast(Color32::WHITE, fill) >= 4.5,
                    "{} fill",
                    accent.name
                );
            }
            assert!(contrast(theme::muted_on_fill(), theme::selected()) >= 4.5);
            assert!(contrast(theme::blue(), theme::selected()) >= 3.0);
        }
    }
    // The default accent is the original ink blue.
    theme::set_accent(0);
    theme::set_dark(false);
    assert_eq!(theme::blue(), Color32::from_rgb(51, 85, 204));
}

#[test]
fn todays_note_opens_with_the_notebook_when_set() {
    let settings = r#"{"version": 1, "daily": {"folder": "Days", "open_on_start": true}}"#;
    let dir = notebook(&[
        ("Welcome.md", "# Welcome\n"),
        (".note-lab/settings.json", settings),
    ]);
    let mut s = Shell::open(dir, Vec2::new(1280.0, 850.0), 1.0);
    s.wait_idle();
    let (today, _) = crate::dates::now();
    let path = format!("Days/{today}.md");
    assert!(root(&s).join(&path).is_file());
    let current = s.app.current.clone().unwrap();
    assert_eq!(s.app.buffers[&current].path, path);
    // Once per opening: it is not made again or reopened by later frames.
    s.select("Welcome.md");
    s.settle();
    assert_eq!(
        s.app.buffers[s.app.current.as_ref().unwrap()].path,
        "Welcome.md"
    );
}
