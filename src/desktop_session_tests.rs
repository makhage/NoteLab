//! Session slice: session restore, tabs that hold any view, the tab menu,
//! pinned tabs, reopening, tab keys, panes, linked views, second windows
//! and the opening screen's recent notebooks, driven through the real UI.
use super::super::workbench_view::{change, model};
use super::*;
use crate::workbench::View;
use egui::{Event, Modifiers, PointerButton, Pos2};

fn notebook(notes: &[(&str, &str)]) -> tempfile::TempDir {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let dir = tempfile::tempdir_in(root.join(".test-work")).unwrap();
    for (path, text) in notes {
        let path = dir.path().join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
    dir
}
fn id_of(s: &Shell, path: &str) -> String {
    s.app
        .snapshot
        .as_ref()
        .unwrap()
        .notes
        .iter()
        .find(|n| n.path == path)
        .unwrap_or_else(|| panic!("no note {path}"))
        .id
        .clone()
}
fn press(s: &mut Shell, key: egui::Key, modifiers: Modifiers) {
    s.frame(vec![Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers,
    }]);
    s.settle();
}
const CMD: Modifiers = Modifiers {
    alt: false,
    ctrl: false,
    shift: false,
    mac_cmd: true,
    command: true,
};
const CTRL_CMD: Modifiers = Modifiers {
    alt: false,
    ctrl: true,
    shift: false,
    mac_cmd: true,
    command: true,
};
const SHIFT_CMD: Modifiers = Modifiers {
    alt: false,
    ctrl: false,
    shift: true,
    mac_cmd: true,
    command: true,
};
fn right_click(s: &mut Shell, name: &str) {
    let at = s.node(name).center();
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
fn drag(s: &mut Shell, from: Pos2, to: Pos2) {
    s.frame(vec![Event::PointerMoved(from)]);
    s.frame(vec![Event::PointerButton {
        pos: from,
        button: PointerButton::Primary,
        pressed: true,
        modifiers: Modifiers::NONE,
    }]);
    for k in 1..=8 {
        s.frame(vec![Event::PointerMoved(
            from + (to - from) * (k as f32 / 8.0),
        )]);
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
fn run(s: &mut Shell, query: &str) {
    s.frame(vec![key(egui::Key::P, true)]);
    s.settle();
    s.frame(vec![Event::Text(query.into())]);
    s.frame(vec![key(egui::Key::Enter, false)]);
    s.settle();
}
fn showing(s: &Shell, text: &str) -> bool {
    s.texts().iter().any(|(t, _)| t == text)
}
/// The focused pane's tabs, by title.
fn titles(s: &Shell) -> Vec<String> {
    let wb = model(&s.ctx);
    wb.focused_pane()
        .tabs
        .iter()
        .map(|t| s.app.tab_title(&t.view))
        .collect()
}

#[test]
fn a_reopened_notebook_restores_its_tabs_active_tab_split_and_scroll() {
    let long: String = std::iter::once("# Long\n\n".to_owned())
        .chain((0..160).map(|i| format!("Paragraph {i} of a long note.\n\n")))
        .collect();
    let dir = notebook(&[
        ("Welcome.md", "# Welcome\n\nStart here.\n"),
        ("Long.md", &long),
        ("Other.md", "# Other\n\nMore.\n"),
        ("Gone.md", "# Gone\n\nSoon deleted.\n"),
        ("Side.md", "# Side\n\nReference beside.\n"),
    ]);
    let mut s = Shell::open(dir, Vec2::new(1400.0, 850.0), 1.0);
    s.settle();
    let ctx = s.ctx.clone();
    let (welcome, long, other, gone, side) = (
        id_of(&s, "Welcome.md"),
        id_of(&s, "Long.md"),
        id_of(&s, "Other.md"),
        id_of(&s, "Gone.md"),
        id_of(&s, "Side.md"),
    );
    for id in [&long, &other, &gone] {
        s.app.open_in_new_tab(&ctx, id);
    }
    s.settle();
    super::super::split::open(&ctx, &side);
    // ⌃2: the second tab, scrolled down.
    press(&mut s, egui::Key::Num2, Modifiers::CTRL);
    assert_eq!(s.app.current.as_deref(), Some(long.as_str()));
    s.app.trail.restore = Some(420.0);
    s.settle();
    let scrolled = s.app.trail.offset(Mode::Read).unwrap();
    assert!((scrolled - 420.0).abs() < 1.0, "{scrolled}");
    // The notes sidebar is hidden; that comes back too.
    palette::set_view_flag(&ctx, palette::VIEW_HIDE_LEFT, true);
    s.settle();
    // A simulated quit writes the session; a note leaves before reopening.
    eframe::App::on_exit(&mut s.app);
    let dir = s._dir.take().unwrap();
    let saved = fs::read_to_string(dir.path().join(".note-lab/session.json")).unwrap();
    assert!(saved.contains("\"kind\": \"note\""), "{saved}");
    drop(s);
    fs::remove_file(dir.path().join("Gone.md")).unwrap();
    let mut s = Shell::open(dir, Vec2::new(1400.0, 850.0), 1.0);
    s.settle();
    // Three tabs come back (the missing note's tab is dropped quietly), with
    // the active one, the split and the scroll position.
    assert_eq!(
        super::super::tabs::load(&s.ctx).ids,
        [welcome.clone(), long.clone(), other.clone()]
    );
    assert_eq!(s.app.current.as_deref(), Some(long.as_str()));
    assert_eq!(
        super::super::split::note_id(&s.ctx).as_deref(),
        Some(side.as_str())
    );
    assert!(showing(&s, "Reference beside."));
    let restored = s.app.trail.offset(Mode::Read).unwrap();
    assert!((restored - 420.0).abs() < 1.0, "{restored}");
    assert!(s.app.notice.is_none(), "{:?}", s.app.notice);
    assert!(palette::view_flag(&s.ctx, palette::VIEW_HIDE_LEFT));
    // Each tab keeps its own place.
    press(&mut s, egui::Key::Num1, Modifiers::CTRL);
    assert_eq!(s.app.current.as_deref(), Some(welcome.as_str()));
}

#[test]
fn the_session_is_saved_in_the_background_after_a_quiet_moment() {
    let dir = notebook(&[
        ("Welcome.md", "# Welcome\n\nStart.\n"),
        ("Second.md", "# Second\n\nMore.\n"),
    ]);
    let mut s = Shell::open(dir, Vec2::new(1280.0, 850.0), 1.0);
    s.settle();
    let path = s
        .app
        .vault
        .as_ref()
        .unwrap()
        .root()
        .join(".note-lab/session.json");
    s.app.workbench.autosave = true;
    let second = id_of(&s, "Second.md");
    s.app.open_in_new_tab(&s.ctx.clone(), &second);
    let start = std::time::Instant::now();
    while !path.exists() && start.elapsed() < Duration::from_secs(8) {
        std::thread::sleep(Duration::from_millis(20));
        s.frame(vec![]);
    }
    let saved = fs::read_to_string(&path).unwrap();
    assert!(saved.contains(&second), "{saved}");
    // Unchanged, it is not written again.
    for _ in 0..10 {
        std::thread::sleep(Duration::from_millis(10));
        s.frame(vec![]);
    }
    let modified = fs::metadata(&path).unwrap().modified().unwrap();
    for _ in 0..20 {
        s.frame(vec![]);
    }
    std::thread::sleep(Duration::from_millis(50));
    s.frame(vec![]);
    assert_eq!(fs::metadata(&path).unwrap().modified().unwrap(), modified);
}

#[test]
fn graph_and_canvas_tabs_sit_beside_note_tabs() {
    let dir = notebook(&[
        ("Welcome.md", "# Welcome\n\nStart.\n"),
        ("Second.md", "# Second\n\nSee [[Welcome]].\n"),
        (
            "Board.canvas",
            r#"{"nodes":[{"id":"a","type":"text","text":"Card","x":0,"y":0,"width":200,"height":80}],"edges":[]}"#,
        ),
    ]);
    let mut s = Shell::open(dir, Vec2::new(1280.0, 850.0), 1.0);
    s.settle();
    let ctx = s.ctx.clone();
    // ⌘T: the new-tab page; "Open graph" turns it into a graph tab.
    press(&mut s, egui::Key::T, CMD);
    assert!(showing(&s, "New tab") && showing(&s, "Recent files"));
    s.click("Open graph");
    s.settle();
    assert_eq!(s.app.mode, Mode::Map);
    // Another new tab shows a canvas.
    press(&mut s, egui::Key::T, CMD);
    s.app.open_canvas(&ctx, "Board.canvas");
    s.settle();
    assert_eq!(titles(&s), ["Welcome", "Graph", "Board"]);
    s.node("Welcome tab");
    s.node("Graph tab");
    s.node("Board tab");
    // Each tab shows its own view.
    s.click("Welcome tab");
    assert!(!super::super::canvas_view::is_open(&ctx));
    assert_ne!(s.app.mode, Mode::Map);
    assert!(showing(&s, "Start."));
    s.click("Board tab");
    assert!(super::super::canvas_view::is_open(&ctx));
    assert_eq!(
        super::super::canvas_view::board(&ctx).unwrap().path,
        "Board.canvas"
    );
    s.click("Graph tab");
    assert!(!super::super::canvas_view::is_open(&ctx));
    assert_eq!(s.app.mode, Mode::Map);
    // The properties table is a tab view too.
    s.app.open_table(&ctx);
    s.settle();
    assert_eq!(titles(&s), ["Welcome", "Properties table", "Board"]);
    s.click("Welcome tab");
    assert!(!super::super::table::is_open(&ctx));
}

#[test]
fn the_tab_menu_closes_others_and_a_pinned_tab_survives_command_w() {
    let dir = notebook(&[
        ("Welcome.md", "# Welcome\n\nStart.\n"),
        ("Second.md", "# Second\n\nMore.\n"),
        ("Third.md", "# Third\n\nEven more.\n"),
        ("Fourth.md", "# Fourth\n\nLast.\n"),
    ]);
    let mut s = Shell::open(dir, Vec2::new(1280.0, 850.0), 1.0);
    s.settle();
    let ctx = s.ctx.clone();
    for path in ["Second.md", "Third.md", "Fourth.md"] {
        let id = id_of(&s, path);
        s.app.open_in_new_tab(&ctx, &id);
    }
    s.settle();
    assert_eq!(titles(&s), ["Welcome", "Second", "Third", "Fourth"]);
    // Pin Second from its menu: it shows a pin and says so.
    right_click(&mut s, "Second tab");
    // Two controls are named Pin: the document bar's and this menu's, which
    // opens below the tab (render slice: no longer rely on node order).
    let menu_pin = s
        .output
        .platform_output
        .accesskit_update
        .as_ref()
        .unwrap()
        .nodes
        .iter()
        .filter(|(_, n)| n.label() == Some("Pin"))
        .filter_map(|(_, n)| n.bounds())
        .max_by(|a, b| a.y0.total_cmp(&b.y0))
        .map(|b| Pos2::new(((b.x0 + b.x1) / 2.0) as f32, ((b.y0 + b.y1) / 2.0) as f32))
        .unwrap();
    s.frame(vec![Event::PointerMoved(menu_pin)]);
    for pressed in [true, false] {
        s.frame(vec![Event::PointerButton {
            pos: menu_pin,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        }]);
    }
    s.settle();
    s.node("Second tab, pinned");
    // Close others (from Third's menu) keeps the pinned tab.
    right_click(&mut s, "Third tab");
    s.click("Close others");
    assert_eq!(titles(&s), ["Second", "Third"]);
    assert_eq!(
        s.app.current.as_deref(),
        Some(id_of(&s, "Third.md").as_str())
    );
    // ⌘W closes Third, but not the pinned Second.
    press(&mut s, egui::Key::W, CMD);
    assert_eq!(titles(&s), ["Second"]);
    s.app.notice = None;
    press(&mut s, egui::Key::W, CMD);
    assert_eq!(titles(&s), ["Second"]);
    assert!(s.app.notice.as_deref().unwrap().contains("pinned"));
    // A lone tab has no tab bar (as before): unpin it from the palette,
    // then it closes to the new-tab page.
    run(&mut s, "unpin this tab");
    assert!(!model(&ctx).live().unwrap().pinned);
    press(&mut s, egui::Key::W, CMD);
    assert_eq!(titles(&s), ["New tab"]);
}

#[test]
fn shift_command_t_reopens_and_control_digits_go_to_tabs() {
    let dir = notebook(&[
        ("Welcome.md", "# Welcome\n\nStart.\n"),
        ("Second.md", "# Second\n\nMore.\n"),
        ("Third.md", "# Third\n\nEven more.\n"),
    ]);
    let mut s = Shell::open(dir, Vec2::new(1280.0, 850.0), 1.0);
    s.settle();
    let ctx = s.ctx.clone();
    let (welcome, second, third) = (
        id_of(&s, "Welcome.md"),
        id_of(&s, "Second.md"),
        id_of(&s, "Third.md"),
    );
    s.app.open_in_new_tab(&ctx, &second);
    s.app.open_in_new_tab(&ctx, &third);
    s.settle();
    // ⌃2 goes to tab 2, ⌃1 to tab 1, ⌃9 to the last.
    press(&mut s, egui::Key::Num2, Modifiers::CTRL);
    assert_eq!(s.app.current.as_deref(), Some(second.as_str()));
    press(&mut s, egui::Key::Num1, Modifiers::CTRL);
    assert_eq!(s.app.current.as_deref(), Some(welcome.as_str()));
    press(&mut s, egui::Key::Num9, Modifiers::CTRL);
    assert_eq!(s.app.current.as_deref(), Some(third.as_str()));
    // ⌘1 stays a heading shortcut: no tab change.
    press(&mut s, egui::Key::Num1, CMD);
    assert_eq!(s.app.current.as_deref(), Some(third.as_str()));
    // Close Second with its ×, then ⇧⌘T brings it back where it was.
    s.click("Close Second");
    assert_eq!(titles(&s), ["Welcome", "Third"]);
    press(&mut s, egui::Key::T, SHIFT_CMD);
    assert_eq!(titles(&s), ["Welcome", "Second", "Third"]);
    assert_eq!(s.app.current.as_deref(), Some(second.as_str()));
    // The palette lists the same, with the shortcut.
    s.frame(vec![key(egui::Key::P, true)]);
    s.settle();
    s.frame(vec![Event::Text("go to tab 2".into())]);
    s.settle();
    assert!(showing(&s, "Go to tab 2") && showing(&s, "⌃2"));
    s.frame(vec![key(egui::Key::Escape, false)]);
}

#[test]
fn tabs_drag_to_reorder_and_onto_the_split() {
    let dir = notebook(&[
        ("Welcome.md", "# Welcome\n\nStart.\n"),
        ("Second.md", "# Second\n\nMore.\n"),
        ("Third.md", "# Third\n\nEven more.\n"),
        ("Side.md", "# Side\n\nBeside.\n"),
    ]);
    let mut s = Shell::open(dir, Vec2::new(1400.0, 850.0), 1.0);
    s.settle();
    let ctx = s.ctx.clone();
    for path in ["Second.md", "Third.md"] {
        let id = id_of(&s, path);
        s.app.open_in_new_tab(&ctx, &id);
    }
    s.settle();
    // Drag Welcome past Third.
    let from = s.node("Welcome tab").center();
    let to = s.node("Third tab").right_center() - Vec2::new(4.0, 0.0);
    drag(&mut s, from, to);
    assert_eq!(titles(&s), ["Second", "Third", "Welcome"]);
    // Drop Second on the split: it moves there and that pane takes focus.
    let side = id_of(&s, "Side.md");
    super::super::split::open(&ctx, &side);
    s.settle();
    let wb = model(&ctx);
    let other = wb.order().into_iter().find(|p| *p != wb.focused).unwrap();
    let target = s
        .app
        .workbench
        .pane_rects
        .iter()
        .find(|(p, _)| *p == other)
        .unwrap()
        .1
        .center();
    let from = s.node("Second tab").center();
    drag(&mut s, from, target);
    let wb = model(&ctx);
    assert_eq!(wb.focused, other);
    let moved: Vec<String> = wb
        .pane(other)
        .unwrap()
        .tabs
        .iter()
        .map(|t| s.app.tab_title(&t.view))
        .collect();
    assert_eq!(moved, ["Side", "Second"]);
    assert_eq!(
        s.app.current.as_deref(),
        Some(id_of(&s, "Second.md").as_str())
    );
}

#[test]
fn split_down_then_focus_and_resize_by_direction() {
    let dir = notebook(&[
        ("Welcome.md", "# Welcome\n\nStart.\n"),
        ("Second.md", "# Second\n\nMore.\n"),
    ]);
    let mut s = Shell::open(dir, Vec2::new(1280.0, 850.0), 1.0);
    s.settle();
    let ctx = s.ctx.clone();
    let top = model(&ctx).focused;
    run(&mut s, "split down");
    let wb = model(&ctx);
    assert_eq!(wb.panes.len(), 2);
    let bottom = wb.focused;
    assert_ne!(bottom, top);
    // Each pane is a tab group.
    let second = id_of(&s, "Second.md");
    s.app.open_in_new_tab(&ctx, &second);
    s.settle();
    assert_eq!(model(&ctx).pane(bottom).unwrap().tabs.len(), 2);
    assert_eq!(model(&ctx).pane(top).unwrap().tabs.len(), 1);
    // ⌃⌘↑ and ⌃⌘↓ move between them; the focused pane's tab is live.
    press(&mut s, egui::Key::ArrowUp, CTRL_CMD);
    assert_eq!(model(&ctx).focused, top);
    assert_eq!(
        s.app.current.as_deref(),
        Some(id_of(&s, "Welcome.md").as_str())
    );
    press(&mut s, egui::Key::ArrowDown, CTRL_CMD);
    assert_eq!(model(&ctx).focused, bottom);
    assert_eq!(s.app.current.as_deref(), Some(second.as_str()));
    press(&mut s, egui::Key::ArrowLeft, CTRL_CMD);
    assert_eq!(model(&ctx).focused, bottom, "no pane to the left");
    // Drag the border down: the top pane grows, and the session keeps it.
    let border = s.node("Resize panes").center();
    drag(&mut s, border, border + Vec2::new(0.0, 120.0));
    let (_, layout, _) = model(&ctx).to_saved(|_| 0.0);
    assert!(layout.ratio > 0.6, "{}", layout.ratio);
    assert_eq!(layout.axis, "column");
    // Close the pane from the palette.
    run(&mut s, "close this pane");
    assert_eq!(model(&ctx).panes.len(), 1);
}

#[test]
fn a_linked_local_graph_follows_the_note() {
    let dir = notebook(&[
        ("Welcome.md", "# Welcome\n\nSee [[Second]].\n"),
        ("Second.md", "# Second\n\nBack to [[Welcome]].\n"),
    ]);
    let mut s = Shell::open(dir, Vec2::new(1400.0, 850.0), 1.0);
    s.settle();
    let ctx = s.ctx.clone();
    let focused = model(&ctx).focused;
    run(&mut s, "open linked view local graph");
    let wb = model(&ctx);
    assert_eq!(wb.focused, focused, "the note pane keeps the keyboard");
    let graph = wb.order().into_iter().find(|p| *p != focused).unwrap();
    assert!(wb.pane(graph).unwrap().linked);
    assert!(showing(&s, "Local graph of Welcome"));
    // Showing another note in the note pane moves the linked graph along.
    s.select("Second.md");
    s.settle();
    let second = id_of(&s, "Second.md");
    assert_eq!(
        model(&ctx).pane(graph).unwrap().tabs[0].view,
        View::Graph {
            local: true,
            note: Some(second.clone())
        }
    );
    assert!(showing(&s, "Local graph of Second"));
    // A linked outline follows too.
    run(&mut s, "open linked view outline");
    s.select("Welcome.md");
    s.settle();
    let welcome = id_of(&s, "Welcome.md");
    assert!(model(&ctx).panes.iter().any(|p| p.linked
        && p.tabs[0].view
            == View::Outline {
                note: Some(welcome.clone())
            }));
}

#[test]
fn a_note_tab_moves_to_a_second_window_that_shares_its_writing() {
    let dir = notebook(&[
        ("Welcome.md", "# Welcome\n\nStart.\n"),
        ("Second.md", "# Second\n\nMore.\n"),
    ]);
    let mut s = Shell::open(dir, Vec2::new(1280.0, 850.0), 1.0);
    s.settle();
    let ctx = s.ctx.clone();
    let second = id_of(&s, "Second.md");
    s.app.open_in_new_tab(&ctx, &second);
    s.settle();
    right_click(&mut s, "Second tab");
    s.click("Move to new window");
    let wb = model(&ctx);
    assert_eq!(wb.windows.len(), 1);
    assert_eq!(titles(&s), ["Welcome"]);
    // Headless, the window shows inside the main one, with its own tabs.
    s.node("Second window tab");
    assert!(showing(&s, "More."));
    // Writing there edits the same note buffer the main window saves.
    let window = wb.windows[0].id;
    change(&ctx, |w| {
        w.windows[0].tabs[0].view = View::Note {
            id: second.clone(),
            mode: crate::workbench::NoteMode::Write,
        }
    });
    s.settle();
    s.click("Window note text");
    let editor = super::super::windows::window_editor_id(window, &second);
    assert!(s.ctx.memory(|m| m.has_focus(editor)));
    s.frame(vec![key(egui::Key::End, true)]);
    s.frame(vec![Event::Text(" Written in the window.".into())]);
    s.settle();
    assert!(s.app.buffers[&second]
        .text
        .contains("Written in the window."));
    assert!(s.app.buffers[&second].dirty());
    // Closing its last tab closes the window; the writing stays.
    s.click("Close Second in this window");
    assert!(model(&ctx).windows.is_empty());
    assert!(s.app.buffers[&second]
        .text
        .contains("Written in the window."));
    // "Open in new window" opens the current note in one.
    run(&mut s, "open this note in a new window");
    assert_eq!(model(&ctx).windows.len(), 1);
}

#[test]
fn always_on_top_asks_the_platform_for_the_window_level() {
    let dir = notebook(&[("Welcome.md", "# Welcome\n\nStart.\n")]);
    let mut s = Shell::open(dir, Vec2::new(1280.0, 850.0), 1.0);
    s.settle();
    s.frame(vec![key(egui::Key::P, true)]);
    s.settle();
    s.frame(vec![Event::Text("keep the window on top".into())]);
    s.frame(vec![key(egui::Key::Enter, false)]);
    let commands = &s.output.viewport_output[&egui::ViewportId::ROOT].commands;
    assert!(commands.contains(&egui::ViewportCommand::WindowLevel(
        egui::WindowLevel::AlwaysOnTop
    )));
    assert!(s.app.workbench.app.always_on_top);
}

#[test]
fn settings_choose_the_file_to_open_the_tab_bar_and_background_tabs() {
    let dir = notebook(&[
        ("Welcome.md", "# Welcome\n\nStart.\n"),
        ("Home.md", "# Home\n\nThe chosen start.\n"),
        ("Second.md", "# Second\n\nMore.\n"),
        (
            ".note-lab/settings.json",
            r#"{"tabs": {"open_on_start": "note", "start_note": "Home", "tab_bar": "always", "focus_new": false}}"#,
        ),
    ]);
    let mut s = Shell::open(dir, Vec2::new(1280.0, 850.0), 1.0);
    s.settle();
    let ctx = s.ctx.clone();
    assert_eq!(
        s.app.current.as_deref(),
        Some(id_of(&s, "Home.md").as_str())
    );
    // The tab bar shows even with one tab.
    s.node("Home tab");
    // New tabs open behind the active one.
    let second = id_of(&s, "Second.md");
    s.app.open_in_new_tab(&ctx, &second);
    s.settle();
    assert_eq!(titles(&s), ["Home", "Second"]);
    assert_eq!(
        s.app.current.as_deref(),
        Some(id_of(&s, "Home.md").as_str())
    );
    // The new-tab page lists recent files; one opens in that tab.
    press(&mut s, egui::Key::T, CMD);
    s.click("Home");
    assert_eq!(titles(&s), ["Home", "Home", "Second"]);
}

#[test]
fn the_opening_screen_lists_recent_notebooks_to_open_reveal_and_remove() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let home = tempfile::tempdir_in(root.join(".test-work")).unwrap();
    let app_dir = home.path().join("Note Lab");
    let kept = notebook(&[("Welcome.md", "# Welcome\n\nKept notebook.\n")]);
    let kept_path = kept.path().canonicalize().unwrap();
    let missing = home.path().join("Gone notebook");
    let mut state = crate::session::AppState::default();
    state.remember(missing.to_str().unwrap(), 1);
    state.remember(kept_path.to_str().unwrap(), 2);
    state.write(&app_dir).unwrap();
    // Launch with no folder: the last notebook reopens while it is there.
    let mut app = NoteLabApp::empty();
    assert_eq!(
        app.launch_from(Some(app_dir.clone()), None),
        Some(kept_path.clone())
    );
    // When the last one is gone, the opening screen lists them instead.
    let mut gone = crate::session::AppState::read(&app_dir).unwrap();
    gone.last = missing.to_str().unwrap().to_owned();
    gone.write(&app_dir).unwrap();
    let mut app = NoteLabApp::empty();
    assert_eq!(app.launch_from(Some(app_dir.clone()), None), None);
    let mut s = Shell::start(app, None, Vec2::new(900.0, 760.0), 1.0);
    s.settle();
    let name = kept_path
        .file_name()
        .unwrap()
        .to_string_lossy()
        .into_owned();
    assert!(showing(&s, "Recent notebooks"));
    assert!(showing(&s, &format!("Missing: {}", missing.display())));
    // Reveal shows the folder in Finder (recorded, never run, in tests).
    s.click(&format!("Reveal {name} in Finder"));
    assert_eq!(
        super::super::open_with::opened(&s.ctx),
        [(kept_path.clone(), true)]
    );
    // Remove takes the missing notebook off the list (and off the file).
    s.click("Remove Gone notebook from the list");
    assert!(!showing(&s, &format!("Missing: {}", missing.display())));
    let wait_for = |check: &dyn Fn(&crate::session::AppState) -> bool| {
        let start = std::time::Instant::now();
        while start.elapsed() < Duration::from_secs(5) {
            if crate::session::AppState::read(&app_dir).is_ok_and(|a| check(&a)) {
                return true;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        false
    };
    assert!(wait_for(&|a| a.recent.len() == 1));
    // Open opens it, and it leads the list again.
    s.click(&format!("Open {name}"));
    s.wait_idle();
    assert_eq!(s.app.vault.as_ref().unwrap().root(), kept_path);
    let kept_text = kept_path.to_str().unwrap().to_owned();
    assert!(wait_for(
        &|a| a.last == kept_text && a.recent[0].path == kept_text
    ));
    drop(kept);
}

#[test]
fn a_thirty_tab_session_restores_without_loading_every_tab() {
    let mut notes: Vec<(String, String)> = (0..30)
        .map(|i| {
            (
                format!("Note {i:02}.md"),
                format!("# Note {i:02}\n\nText {i}.\n"),
            )
        })
        .collect();
    notes.push(("Welcome.md".into(), "# Welcome\n\nStart.\n".into()));
    let borrowed: Vec<(&str, &str)> = notes
        .iter()
        .map(|(p, t)| (p.as_str(), t.as_str()))
        .collect();
    let dir = notebook(&borrowed);
    // Write the session as an earlier window left it.
    let vault = Vault::open(dir.path()).unwrap();
    let snapshot = vault.snapshot().unwrap();
    let id = |path: &str| {
        snapshot
            .notes
            .iter()
            .find(|n| n.path == path)
            .unwrap()
            .id
            .clone()
    };
    let session = crate::session::Session {
        panes: vec![crate::session::SavedPane {
            tabs: (0..30)
                .map(|i| crate::session::SavedTab {
                    kind: "note".into(),
                    note: id(&format!("Note {i:02}.md")),
                    mode: "read".into(),
                    ..Default::default()
                })
                .collect(),
            active: 17,
            ..Default::default()
        }],
        ..Default::default()
    };
    vault.save_session(None, &session).unwrap();
    drop(vault);
    let mut s = Shell::open(dir, Vec2::new(1280.0, 850.0), 1.0);
    s.frame(vec![]);
    // The first frame shows the active tab; the other 29 hold only an id.
    assert_eq!(model(&s.ctx).focused_pane().tabs.len(), 30);
    assert_eq!(s.app.current.as_deref(), Some(id("Note 17.md").as_str()));
    assert!(s.app.buffers.len() <= 2, "{}", s.app.buffers.len());
    s.settle();
    assert!(showing(&s, "Text 17."));
    assert!(s.app.buffers.len() <= 2, "{}", s.app.buffers.len());
}

#[test]
fn writing_in_a_closed_tab_is_kept_and_still_asks_before_quitting() {
    let dir = notebook(&[
        ("Welcome.md", "# Welcome\n\nStart.\n"),
        ("Second.md", "# Second\n\nMore.\n"),
    ]);
    let mut s = Shell::open(dir, Vec2::new(1280.0, 850.0), 1.0);
    s.settle();
    let ctx = s.ctx.clone();
    let second = id_of(&s, "Second.md");
    s.app.open_in_new_tab(&ctx, &second);
    s.settle();
    s.app
        .buffers
        .get_mut(&second)
        .unwrap()
        .text
        .push_str("Unsaved words.");
    // Keep the idle autosave from saving it while we look.
    s.app.frozen_now = Some(std::time::Instant::now());
    s.app.last_edit = std::time::Instant::now();
    press(&mut s, egui::Key::W, CMD);
    assert_eq!(titles(&s), ["Welcome"]);
    // The writing stays in its buffer, unsaved, and quitting asks first.
    assert!(s.app.buffers[&second].dirty());
    assert!(s.app.buffers[&second].text.ends_with("Unsaved words."));
    s.frame_with(vec![], |input| {
        input
            .viewports
            .get_mut(&egui::ViewportId::ROOT)
            .unwrap()
            .events
            .push(egui::ViewportEvent::Close);
    });
    assert!(matches!(s.app.leave, Some(Destination::Quit)));
    // The leave dialog owns the keys until it is dismissed.
    press(&mut s, egui::Key::Escape, Modifiers::NONE);
    assert!(s.app.leave.is_none());
    // Reopening the tab shows the same writing.
    press(&mut s, egui::Key::T, SHIFT_CMD);
    assert_eq!(s.app.current.as_deref(), Some(second.as_str()));
    assert!(s.app.buffers[&second].text.ends_with("Unsaved words."));
}
