//! Shell slice, end to end through the app's real frames: the menu bar's
//! queue, `notelab://` links, outside files, settings search, features,
//! theme files, several chords per command and managing notebooks.
use super::*;
use crate::desktop::format::Format;
use crate::desktop::palette::Command;
use crate::desktop::shell_view::{self, menu, Event};
use egui::text::{CCursor, CCursorRange};

fn work() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(".test-work")
}
fn folder(files: &[(&str, &str)]) -> tempfile::TempDir {
    let dir = tempfile::tempdir_in(work()).unwrap();
    for (path, text) in files {
        let path = dir.path().join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
    dir
}
fn shell(files: &[(&str, &str)]) -> Shell {
    Shell::open(folder(files), Vec2::new(1280.0, 850.0), 1.0)
}
fn root(s: &Shell) -> PathBuf {
    s.app.vault.as_ref().unwrap().root().to_path_buf()
}
fn showing(s: &Shell, text: &str) -> bool {
    s.texts().iter().any(|(t, _)| t == text)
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
fn press(s: &mut Shell, event: egui::Event) {
    s.frame(vec![event]);
    s.settle();
}
/// Click the centre of an accessible node with this role and label.
fn click_role(s: &mut Shell, role: egui::accesskit::Role, name: &str) {
    let update = s.output.platform_output.accesskit_update.as_ref().unwrap();
    let (_, node) = update
        .nodes
        .iter()
        .find(|(_, n)| n.role() == role && n.label() == Some(name))
        .unwrap_or_else(|| panic!("no {role:?} {name:?}"));
    let b = node.bounds().unwrap();
    let at = egui::pos2(((b.x0 + b.x1) / 2.0) as f32, ((b.y0 + b.y1) / 2.0) as f32);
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
    s.settle();
}
/// Replace a text field's text (found by its accessible label).
fn type_into(s: &mut Shell, name: &str, text: &str) {
    click_role(s, egui::accesskit::Role::TextInput, name);
    s.frame(vec![chord(egui::Key::A, cmd())]);
    s.frame(vec![egui::Event::Text(text.into())]);
    s.settle();
}
fn select(s: &mut Shell, id: &str, from: usize, to: usize) {
    let editor = crate::desktop::link_editor::editor_id(id);
    let mut state = egui::text_edit::TextEditState::load(&s.ctx, editor).unwrap_or_default();
    state.cursor.set_char_range(Some(CCursorRange::two(
        CCursor::new(from),
        CCursor::new(to),
    )));
    state.store(&s.ctx, editor);
    s.ctx.memory_mut(|m| m.request_focus(editor));
    s.settle();
}
fn writer(text: &str) -> (Shell, String) {
    let mut s = shell(&[("Note.md", text)]);
    s.app.mode = Mode::Write;
    s.app.editor_focus = true;
    s.settle();
    let id = s.app.current.clone().unwrap();
    (s, id)
}
fn wait_for(s: &mut Shell, what: &str, done: impl Fn(&Shell) -> bool) {
    let start = std::time::Instant::now();
    while !done(s) {
        assert!(start.elapsed() < Duration::from_secs(10), "{what}");
        std::thread::sleep(Duration::from_millis(20));
        s.frame(vec![]);
    }
    s.settle();
}
fn menu_item<'a>(menus: &'a [menu::Menu], title: &str) -> Option<&'a menu::Item> {
    fn find<'a>(items: &'a [menu::Item], title: &str) -> Option<&'a menu::Item> {
        items.iter().find_map(|i| {
            (i.title == title)
                .then_some(i)
                .or_else(|| find(&i.submenu, title))
        })
    }
    menus.iter().find_map(|m| find(&m.items, title))
}
/// The menu bar's model as it is now.
fn menus(s: &mut Shell) -> Vec<menu::Menu> {
    s.app.shell.menu_at = None;
    s.frame(vec![]);
    s.app.shell.menu.clone()
}

#[test]
fn a_queued_menu_action_runs_bold() {
    let (mut s, id) = writer("# Note\n\nHello world\n");
    let bar = menus(&mut s);
    let titles: Vec<&str> = bar.iter().map(|m| m.title).collect();
    assert_eq!(
        titles,
        ["Note Lab", "File", "Edit", "Format", "View", "Go", "Window", "Help"]
    );
    let bold = menu_item(&bar, "Bold").unwrap();
    assert!(bold.enabled);
    assert_eq!(bold.chord, crate::desktop::hotkeys::Chord::parse("⌘B"));
    assert!(menu_item(&bar, "Settings…").is_some());
    assert!(menu_item(&bar, "Quick switcher").is_some());
    // The item's tag is its index among the actions the queue carries.
    let tag = menu::actions(&bar)
        .iter()
        .position(|a| *a == menu::Action::Command(Command::Format(Format::Bold)))
        .unwrap();
    let start = s.app.buffers[&id].text.find("world").unwrap();
    select(&mut s, &id, start, start + 5);
    // AppKit's side only queues the tag (from any thread).
    let queue = s.app.shell.queue.clone();
    std::thread::spawn(move || queue.push(Event::Menu(tag)))
        .join()
        .unwrap();
    s.settle();
    assert_eq!(s.app.buffers[&id].text, "# Note\n\nHello **world**\n");
    // In Read view the same item is disabled, and a queued click explains.
    s.app.mode = Mode::Read;
    let bar = menus(&mut s);
    assert!(!menu_item(&bar, "Bold").unwrap().enabled);
    s.app.shell.queue.push(Event::Menu(tag));
    s.settle();
    assert!(s
        .app
        .notice
        .as_deref()
        .unwrap_or("")
        .contains("Switch to Write view"));
    assert_eq!(s.app.buffers[&id].text, "# Note\n\nHello **world**\n");
}

#[test]
fn a_queued_uri_new_creates_a_note_after_confirmation() {
    let mut s = shell(&[("Welcome.md", "# Welcome\n")]);
    let link = "notelab://new?name=From%20a%20link&content=%23%20Linked%0A%0AHello%20from%20outside.&x-success=https%3A%2F%2Fexample.org%2Fdone";
    s.app.shell.queue.push(Event::Uri {
        text: link.into(),
        background: true,
    });
    s.settle();
    // Nothing is made until the user agrees.
    assert!(s.app.shell.confirm.is_some());
    assert!(showing(&s, "Create a note from a link?"));
    assert!(!root(&s).join("From a link.md").exists());
    click_role(
        &mut s,
        egui::accesskit::Role::CheckBox,
        "Don't ask again for this notebook",
    );
    s.click("Create note");
    s.wait_idle();
    assert_eq!(
        fs::read_to_string(root(&s).join("From a link.md")).unwrap(),
        "# Linked\n\nHello from outside."
    );
    let note = s
        .app
        .snapshot
        .as_ref()
        .unwrap()
        .notes
        .iter()
        .find(|n| n.path == "From a link.md")
        .unwrap()
        .id
        .clone();
    assert_eq!(s.app.current.as_deref(), Some(note.as_str()));
    // The success callback names the note and its link.
    let vault = root(&s).file_name().unwrap().to_string_lossy().into_owned();
    assert_eq!(
        s.app.shell.opened,
        vec![format!(
            "https://example.org/done?name=From%20a%20link.md&url={}",
            crate::uri::encode(&crate::uri::note_uri(&vault, "From a link.md"))
        )]
    );
    // This notebook is trusted now: the next link creates without asking,
    // and a taken name gets a number rather than replacing the note.
    s.app.shell.queue.push(Event::Uri {
        text: "notelab://new?name=From%20a%20link&content=Second".into(),
        background: true,
    });
    s.settle();
    s.wait_idle();
    assert!(s.app.shell.confirm.is_none());
    assert_eq!(
        fs::read_to_string(root(&s).join("From a link 2.md")).unwrap(),
        "Second"
    );
    assert_eq!(
        fs::read_to_string(root(&s).join("From a link.md")).unwrap(),
        "# Linked\n\nHello from outside."
    );
    // Hostile links are refused before anything happens; the error
    // callback of another app's scheme waits for the user's consent.
    let before = fs::read_dir(root(&s)).unwrap().count();
    for bad in [
        "notelab://new?name=..%2Fescape&content=x",
        "notelab://new?name=%2Ftmp%2Fescape",
        "notelab://new?name=x&vault=Elsewhere&x-error=shortcuts%3A%2F%2Ffailed",
    ] {
        s.app.shell.queue.push(Event::Uri {
            text: bad.into(),
            background: false,
        });
        s.settle();
    }
    s.wait_idle();
    assert_eq!(fs::read_dir(root(&s)).unwrap().count(), before);
    assert!(!work().join("escape.md").exists());
    let (scheme, url) = s.app.shell.scheme.clone().unwrap();
    assert_eq!(scheme, "shortcuts");
    assert!(url.starts_with("shortcuts://failed?errorMessage="), "{url}");
    s.click("Don't open");
    assert!(s.app.shell.scheme.is_none());
    assert_eq!(s.app.shell.opened.len(), 1, "nothing else was opened");
    // open and search links act on the open notebook.
    s.app.shell.queue.push(Event::Uri {
        text: "notelab://open?file=welcome".into(),
        background: true,
    });
    s.settle();
    let welcome = &s
        .app
        .snapshot
        .as_ref()
        .unwrap()
        .notes
        .iter()
        .find(|n| n.path == "Welcome.md")
        .unwrap()
        .id;
    assert_eq!(s.app.current.as_ref(), Some(welcome));
    s.app.shell.queue.push(Event::Uri {
        text: "notelab://search?query=outside".into(),
        background: false,
    });
    s.settle();
    assert!(s.app.search_open && s.app.query == "outside");
}

#[test]
fn an_outside_markdown_file_opens_in_a_tab_and_saves_back() {
    let mut s = shell(&[("Inside.md", "# Inside\n\nIn the notebook.\n")]);
    let elsewhere = folder(&[("Loose.md", "# Loose\n\nFrom elsewhere.\n")]);
    let path = elsewhere.path().join("Loose.md");
    s.app.shell.queue.push(Event::OpenFile(path.clone()));
    s.settle();
    assert_eq!(s.app.shell.files.active(), Some(0));
    assert!(showing(&s, "Loose.md"), "the tab shows the file's name");
    assert!(showing(&s, "From elsewhere."), "it opens in Preview");
    // Nothing was added to the notebook or beside the file.
    assert!(!elsewhere.path().join(".note-lab").exists());
    assert_eq!(s.app.snapshot.as_ref().unwrap().notes.len(), 1);
    // Edit it and save it back with ⌘S.
    s.click("Edit file");
    let editor = shell_view::standalone_editor_id(&path);
    let mut state = egui::text_edit::TextEditState::load(&s.ctx, editor).unwrap_or_default();
    let end = "# Loose\n\nFrom elsewhere.\n".chars().count();
    state
        .cursor
        .set_char_range(Some(CCursorRange::one(CCursor::new(end))));
    state.store(&s.ctx, editor);
    s.ctx.memory_mut(|m| m.request_focus(editor));
    s.frame(vec![]);
    s.frame(vec![egui::Event::Text("Saved back.".into())]);
    s.settle();
    assert!(showing(&s, "Unsaved writing"));
    press(&mut s, chord(egui::Key::S, cmd()));
    wait_for(&mut s, "the file saved", |s| {
        s.app.shell.files.open.first().is_some_and(|f| !f.dirty())
    });
    assert_eq!(
        fs::read_to_string(&path).unwrap(),
        "# Loose\n\nFrom elsewhere.\nSaved back."
    );
    assert!(showing(&s, "Saved to its own file"));
    // A change made elsewhere is never overwritten.
    fs::write(&path, "Changed in another app.\n").unwrap();
    s.app.shell.files.open[0].text.push_str(" More.");
    press(&mut s, chord(egui::Key::S, cmd()));
    wait_for(&mut s, "the conflict reported", |s| {
        s.app.shell.files.open[0].error.is_some()
    });
    assert_eq!(
        fs::read_to_string(&path).unwrap(),
        "Changed in another app.\n"
    );
    // Back to the notebook; a file inside it opens as its note.
    s.click("Back to the notebook");
    assert!(s.app.shell.files.active().is_none());
    s.app
        .shell
        .queue
        .push(Event::OpenFile(root(&s).join("Inside.md")));
    s.settle();
    assert!(s.app.shell.files.active().is_none());
    assert!(s.app.current.is_some());
    // A Markdown file dropped on the window (in Read view) opens in a tab.
    let dropped = folder(&[("Dropped.md", "# Dropped\n")]);
    let file = egui::DroppedFile {
        path: Some(dropped.path().join("Dropped.md")),
        ..Default::default()
    };
    s.app.mode = Mode::Read;
    s.frame_with(vec![], |raw| raw.dropped_files = vec![file]);
    s.settle();
    assert_eq!(s.app.shell.files.open.len(), 2);
    assert!(showing(&s, "Dropped.md"));
}

#[test]
fn settings_search_jumps_to_line_numbers() {
    // A short window: the Writing page scrolls.
    let mut s = Shell::open(folder(&[("A.md", "# A\n")]), Vec2::new(1280.0, 620.0), 1.0);
    press(&mut s, chord(egui::Key::Comma, cmd()));
    assert!(s.app.settings_open());
    s.click("Writing");
    assert!(!showing(&s, "Line numbers"), "the row starts out of view");
    s.click("Appearance");
    type_into(&mut s, "Search settings", "line num");
    // Only matching rows show, with their page.
    assert!(showing(&s, "Line numbers"));
    assert!(showing(&s, "Writing · Numbers in the Write view's gutter."));
    assert!(!showing(&s, "Check spelling"));
    s.click("Line numbers");
    assert_eq!(s.app.settings_page(), Some("Writing"));
    // The row is in view (fully painted inside the page's viewport).
    let line = s
        .texts()
        .into_iter()
        .find(|(t, _)| t == "Line numbers")
        .map(|(_, r)| r)
        .expect("Line numbers is in view");
    assert!(line.max.y <= 620.0);
    // A feature switch is found as well.
    type_into(&mut s, "Search settings", "slash");
    s.click("Slash menu");
    assert_eq!(s.app.settings_page(), Some("Features"));
}

#[test]
fn turning_off_canvas_hides_its_palette_entries() {
    let mut s = shell(&[
        ("A.md", "# A\n"),
        ("Board.canvas", "{\"nodes\":[],\"edges\":[]}"),
    ]);
    let canvas_commands = |s: &mut Shell| {
        let ctx = s.ctx.clone();
        s.app
            .current_entries(&ctx)
            .iter()
            .filter(|e| matches!(e.command, Command::NewCanvas | Command::OpenCanvas(_)))
            .count()
    };
    assert!(canvas_commands(&mut s) >= 1);
    press(&mut s, chord(egui::Key::Comma, cmd()));
    s.click("Features");
    click_role(&mut s, egui::accesskit::Role::CheckBox, "Canvas");
    press(&mut s, key(egui::Key::Escape, false));
    assert!(!s.app.settings_open());
    assert_eq!(s.app.notebook_settings.settings.features.off, ["canvas"]);
    assert_eq!(canvas_commands(&mut s), 0);
    let bar = menus(&mut s);
    let actions = menu::actions(&bar);
    assert!(!actions
        .iter()
        .any(|a| matches!(a, menu::Action::Command(Command::NewCanvas))));
    // The palette no longer offers it either.
    press(&mut s, key(egui::Key::P, true));
    s.frame(vec![egui::Event::Text("canvas".into())]);
    s.settle();
    assert!(!showing(&s, "New canvas"));
    press(&mut s, key(egui::Key::Escape, false));
    // Nothing was deleted, and turning it back on brings it back.
    assert!(root(&s).join("Board.canvas").is_file());
    let mut next = s.app.notebook_settings.settings.clone();
    next.features.set("canvas", true);
    let ctx = s.ctx.clone();
    s.app.change_settings(&ctx, next);
    s.settle();
    assert!(canvas_commands(&mut s) >= 1);
}

#[test]
fn a_theme_file_changes_the_paper_colour() {
    let mut s = shell(&[("A.md", "# A\n\nText.\n")]);
    let built_in = crate::desktop::theme::paper();
    let paper = Color32::from_rgb(0xf3, 0xea, 0xd7);
    assert_ne!(built_in, paper);
    fs::write(
        root(&s).join(".note-lab/theme.json"),
        r##"{"format":1,"light":{"paper":"#f3ead7","glow":"#fff"},"radii":{"controls":3}}"##,
    )
    .unwrap();
    wait_for(&mut s, "the theme file applied", |s| {
        s.ctx.style().visuals.panel_fill == paper
    });
    assert_eq!(crate::desktop::theme::paper(), paper);
    assert_eq!(
        s.ctx.style().visuals.widgets.inactive.corner_radius,
        egui::CornerRadius::same(3)
    );
    let status = s.app.appearance_status();
    assert!(status
        .theme
        .unwrap()
        .starts_with("Using .note-lab/theme.json"));
    assert!(status.problems.iter().any(|p| p.contains("glow")));
    // Hot reload: hard-to-read ink is used, and warned about.
    fs::write(
        root(&s).join(".note-lab/theme.json"),
        r##"{"light":{"ink":"#eeeeee"}}"##,
    )
    .unwrap();
    wait_for(&mut s, "the theme file reloaded", |s| {
        s.ctx.style().visuals.panel_fill == built_in
    });
    assert!(s
        .app
        .appearance_status()
        .warnings
        .iter()
        .any(|w| w.starts_with("light: ink on paper")));
    // Removing the file restores the built-in look.
    fs::remove_file(root(&s).join(".note-lab/theme.json")).unwrap();
    wait_for(&mut s, "the theme removed", |s| {
        s.app.appearance_status().theme.is_none()
    });
    assert_eq!(crate::desktop::theme::paper(), built_in);
}

#[test]
fn a_second_chord_for_a_command_works() {
    let (mut s, id) = writer("# Note\n\nOne two\n");
    press(&mut s, chord(egui::Key::Comma, cmd()));
    s.click("Hotkeys");
    type_into(&mut s, "Filter commands", "bold");
    s.click("Add shortcut for Bold");
    let ctrl_alt = egui::Modifiers {
        ctrl: true,
        alt: true,
        ..Default::default()
    };
    press(&mut s, chord(egui::Key::B, ctrl_alt));
    assert_eq!(
        s.app.notebook_settings.settings.hotkeys["Format(Bold)"],
        vec!["Cmd+B".to_string(), "Ctrl+Alt+B".into()]
    );
    assert!(showing(&s, "⌘B  ⌃⌥B"));
    // The Changed filter lists it.
    s.click("Changed by me");
    assert!(showing(&s, "Bold"));
    press(&mut s, key(egui::Key::Escape, false));
    press(&mut s, key(egui::Key::Escape, false));
    assert!(!s.app.settings_open());
    s.app.mode = Mode::Write;
    s.settle();
    // Both chords run Bold.
    let text = s.app.buffers[&id].text.clone();
    let one = text.find("One").unwrap();
    select(&mut s, &id, one, one + 3);
    press(&mut s, chord(egui::Key::B, ctrl_alt));
    assert_eq!(s.app.buffers[&id].text, "# Note\n\n**One** two\n");
    let text = s.app.buffers[&id].text.clone();
    let two = text.chars().count() - 4;
    select(&mut s, &id, two, two + 3);
    press(&mut s, chord(egui::Key::B, cmd()));
    assert_eq!(s.app.buffers[&id].text, "# Note\n\n**One** **two**\n");
    // The menu bar shows the first chord.
    let bar = menus(&mut s);
    assert_eq!(
        menu_item(&bar, "Bold").unwrap().chord,
        crate::desktop::hotkeys::Chord::parse("⌘B")
    );
}

#[test]
fn manage_notebooks_forgets_one() {
    let mut s = shell(&[("A.md", "# A\n")]);
    let other = folder(&[("B.md", "# B\n")]);
    fs::create_dir(other.path().join(".note-lab")).unwrap();
    let app_dir = tempfile::tempdir_in(work()).unwrap();
    let open = root(&s).to_str().unwrap().to_owned();
    let second = other.path().to_str().unwrap().to_owned();
    crate::session::AppState::update(app_dir.path(), |a| {
        a.remember(&second, 1);
        a.remember(&open, 2);
    })
    .unwrap();
    s.app.launch_from(Some(app_dir.path().to_path_buf()), None);
    let read_state = |dir: &Path| crate::session::AppState::read(dir).unwrap();
    // File ▸ Manage notebooks… (through the menu bar's queue).
    let bar = menus(&mut s);
    let tag = menu::actions(&bar)
        .iter()
        .position(|a| *a == menu::Action::Command(Command::Shell(shell_view::Cmd::ManageNotebooks)))
        .unwrap();
    s.app.shell.queue.push(Event::Menu(tag));
    s.settle();
    assert!(showing(&s, "Manage notebooks"));
    let name = |p: &str| {
        Path::new(p)
            .file_name()
            .unwrap()
            .to_string_lossy()
            .into_owned()
    };
    // The open notebook cannot be renamed or moved.
    let update = s.output.platform_output.accesskit_update.as_ref().unwrap();
    let rename_open = update
        .nodes
        .iter()
        .find(|(_, n)| n.label() == Some(format!("Rename {}", name(&open)).as_str()))
        .unwrap();
    assert!(rename_open.1.is_disabled());
    // Rename the other one: the folder moves and the list follows it.
    s.click(&format!("Rename {}", name(&second)));
    type_into(&mut s, "New notebook name", "Renamed book");
    s.click("Rename");
    let renamed = other.path().parent().unwrap().join("Renamed book");
    assert!(renamed.join("B.md").is_file());
    assert!(!other.path().exists());
    let renamed_text = renamed.to_str().unwrap().to_owned();
    wait_for(&mut s, "the list follows the rename", |_| {
        read_state(app_dir.path())
            .recent
            .iter()
            .any(|r| r.path == renamed_text)
    });
    // Forget it: only the list changes; the folder stays.
    s.click("Forget Renamed book");
    wait_for(&mut s, "the notebook forgotten", |_| {
        read_state(app_dir.path()).recent.len() == 1
    });
    assert_eq!(read_state(app_dir.path()).recent[0].path, open);
    assert!(renamed.join("B.md").is_file());
    assert!(!showing(&s, "Renamed book"));
    fs::remove_dir_all(&renamed).unwrap();
}

#[test]
fn text_size_commands_and_command_scroll_change_note_text() {
    let mut s = shell(&[("A.md", "# A\n\nText.\n")]);
    let size = |s: &Shell| s.app.notebook_settings.settings.text_size();
    assert_eq!(size(&s), 16.0);
    let ctx = s.ctx.clone();
    s.app
        .run_command(&ctx, Command::Shell(shell_view::Cmd::TextSize(1)));
    s.settle();
    assert_eq!(size(&s), 17.0);
    // ⌘-scroll (a zoom gesture) over the note.
    s.frame(vec![egui::Event::Zoom(1.2)]);
    s.settle();
    assert_eq!(size(&s), 18.0);
    s.frame(vec![egui::Event::Zoom(0.8)]);
    s.settle();
    assert_eq!(size(&s), 17.0);
    s.app
        .run_command(&ctx, Command::Shell(shell_view::Cmd::TextSize(0)));
    s.settle();
    assert_eq!(size(&s), 16.0);
    // Copy note URI and debug info, which holds no note text.
    s.app
        .run_command(&ctx, Command::Shell(shell_view::Cmd::CopyUri));
    s.settle();
    assert!(s
        .app
        .notice
        .as_deref()
        .unwrap()
        .contains("notelab://open?vault="));
    let info = s.app.debug_info(&ctx);
    assert!(info.contains("Note Lab ") && info.contains("1 notes"));
    assert!(!info.contains("Text."));
    // Help opens read-only and follows its own links.
    s.app
        .run_command(&ctx, Command::Shell(shell_view::Cmd::Help));
    s.settle();
    assert!(showing(&s, "Note Lab help"));
    s.click("Notebooks and files");
    assert!(showing(&s, "Managing notebooks"));
}
