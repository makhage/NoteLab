use super::*;
use std::fs;

#[path = "desktop_link_creation_tests.rs"]
mod creation_tests;

struct Writer {
    dir: tempfile::TempDir,
    app: NoteLabApp,
    ctx: egui::Context,
    source: String,
    output: egui::FullOutput,
    time: f64,
}
impl Writer {
    fn new(extra: usize) -> Self {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(".test-work");
        let dir = tempfile::tempdir_in(root).unwrap();
        for (path, text) in [
            ("work/Source.md", "# Source\n\nCafé 🌳 "),
            ("one/Reading.md", "# Reading\n\nFirst source."),
            ("two/Reading.md", "# Reading\n\nSecond source."),
            ("special/Café %20.md", "# Café 🌊\n\nUnicode source."),
        ] {
            let path = dir.path().join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }
        for i in 0..extra {
            fs::write(
                dir.path().join(format!("Item {i:02}.md")),
                format!("# Item {i:02}\n\nBody {i}."),
            )
            .unwrap();
        }
        let vault = Vault::open(dir.path()).unwrap();
        let snapshot = vault.snapshot().unwrap();
        let source = snapshot
            .notes
            .iter()
            .find(|n| n.path == "work/Source.md")
            .unwrap()
            .id
            .clone();
        let mut app = NoteLabApp::empty();
        app.vault = Some(vault);
        app.apply_snapshot(snapshot);
        app.select(&source);
        app.mode = Mode::Write;
        app.editor_focus = true;
        let ctx = egui::Context::default();
        ctx.set_os(egui::os::OperatingSystem::Mac);
        ctx.enable_accesskit();
        NoteLabApp::configure_style(&ctx);
        let mut w = Self {
            dir,
            app,
            ctx,
            source,
            output: Default::default(),
            time: 0.0,
        };
        w.settle();
        w.caret(w.text().chars().count());
        w
    }
    fn frame(&mut self, events: Vec<egui::Event>) {
        self.time += 0.1;
        let modifiers = events
            .iter()
            .find_map(|e| {
                if let egui::Event::Key { modifiers, .. } = e {
                    Some(*modifiers)
                } else {
                    None
                }
            })
            .unwrap_or_default();
        self.output = self.ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    Vec2::new(760.0, 520.0),
                )),
                focused: true,
                time: Some(self.time),
                events,
                modifiers,
                ..Default::default()
            },
            |ctx| {
                self.app.toolbar(ctx);
                self.app.status(ctx);
                self.app.navigation(ctx);
                self.app.document(ctx);
            },
        );
    }
    fn settle(&mut self) {
        for _ in 0..4 {
            self.frame(vec![]);
        }
    }
    fn text(&self) -> &str {
        &self.app.buffers[&self.source].text
    }
    fn type_text(&mut self, text: &str) {
        self.frame(vec![egui::Event::Text(text.into())]);
        self.settle();
    }
    fn key(&mut self, key: egui::Key, modifiers: egui::Modifiers) {
        self.frame(vec![egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers,
        }]);
        self.frame(vec![egui::Event::Key {
            key,
            physical_key: None,
            pressed: false,
            repeat: false,
            modifiers,
        }]);
        self.settle();
    }
    fn caret(&mut self, at: usize) {
        let id = editor_id(&self.source);
        let mut state = egui::text_edit::TextEditState::load(&self.ctx, id).unwrap();
        state
            .cursor
            .set_char_range(Some(CCursorRange::one(CCursor::new(at))));
        state.store(&self.ctx, id);
        self.ctx.memory_mut(|m| m.request_focus(id));
        self.settle();
    }
    fn view(&self) -> &Suggestions {
        self.app.link_editor.view.as_ref().expect("suggestions")
    }
    fn target(&self, path: &str) -> String {
        self.app
            .snapshot
            .as_ref()
            .unwrap()
            .notes
            .iter()
            .find(|n| n.path == path)
            .unwrap()
            .id
            .clone()
    }
    fn glyph(&self, text: &str, popup_only: bool) -> egui::Rect {
        fn find(s: &egui::Shape, text: &str, out: &mut Vec<egui::Rect>) {
            match s {
                egui::Shape::Text(t) if t.galley.job.text == text => {
                    out.push(t.galley.mesh_bounds.translate(t.pos.to_vec2()))
                }
                egui::Shape::Vec(v) => {
                    for s in v {
                        find(s, text, out);
                    }
                }
                _ => {}
            }
        }
        let mut found = vec![];
        for s in &self.output.shapes {
            let mut rects = vec![];
            find(&s.shape, text, &mut rects);
            found.extend(
                rects
                    .into_iter()
                    .filter(|r| s.clip_rect.expand(1.0).contains_rect(*r)),
            );
        }
        found
            .into_iter()
            .find(|r| !popup_only || self.view().popup.contains_rect(*r))
            .unwrap_or_else(|| panic!("visible glyph {text:?}"))
    }
    fn click_path(&mut self, path: &str) {
        let pos = self.glyph(path, true).center();
        let pointer = |pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        self.frame(vec![egui::Event::PointerMoved(pos), pointer(true)]);
        self.frame(vec![pointer(false)]);
        self.settle();
    }
}

#[test]
fn typing_and_keyboard_selection_insert_the_exact_duplicate_and_preserve_undo_redo() {
    let mut w = Writer::new(0);
    let original = w.text().to_string();
    w.type_text("[[Rea");
    assert_eq!(w.view().total, 2);
    w.key(egui::Key::ArrowDown, egui::Modifiers::NONE);
    assert_eq!(
        w.view().choices[w.view().selected].note,
        w.target("two/Reading.md")
    );
    w.settle(); // Selection must survive unchanged render frames.
    let before = w.text().to_string();
    w.key(egui::Key::Enter, egui::Modifiers::NONE);
    let after = format!("{original}[Reading](../two/Reading.md)");
    assert_eq!(w.text(), after);
    assert!(w.app.link_editor.view.is_none());
    assert!(w.ctx.memory(|m| m.has_focus(editor_id(&w.source))));
    w.key(egui::Key::Z, egui::Modifiers::COMMAND);
    assert_eq!(w.text(), before);
    w.key(
        egui::Key::Z,
        egui::Modifiers::COMMAND | egui::Modifiers::SHIFT,
    );
    assert_eq!(w.text(), after);
    assert_eq!(
        fs::read_to_string(w.dir.path().join("work/Source.md")).unwrap(),
        original
    );
}

#[test]
fn pointer_choice_inserts_unicode_and_restores_the_character_cursor() {
    let mut w = Writer::new(0);
    let original = w.text().to_string();
    w.type_text("[[Café");
    w.click_path("special/Café %20.md");
    assert_eq!(
        w.text(),
        format!("{original}[Café 🌊](../special/Caf%C3%A9%20%2520.md)")
    );
    let end = w.text().chars().count();
    assert_eq!(
        egui::text_edit::TextEditState::load(&w.ctx, editor_id(&w.source))
            .unwrap()
            .cursor
            .char_range()
            .unwrap()
            .primary
            .index,
        end
    );
    w.type_text(" after 🌳");
    assert!(w.text().ends_with(") after 🌳"));
}

#[test]
fn escape_and_tab_dismiss_without_reopening_or_stealing_ordinary_editing_keys() {
    let mut w = Writer::new(0);
    w.type_text("[[Rea");
    w.key(egui::Key::Escape, egui::Modifiers::NONE);
    assert!(w.app.link_editor.view.is_none());
    w.settle();
    assert!(w.app.link_editor.view.is_none());
    w.key(egui::Key::Enter, egui::Modifiers::NONE);
    assert!(w.text().ends_with("[[Rea\n"));
    w.type_text("[[Rea");
    assert!(w.app.link_editor.view.is_some());
    w.key(egui::Key::Tab, egui::Modifiers::NONE);
    assert!(w.app.link_editor.view.is_none());
    assert!(!w.text().contains("](../"));
}

#[test]
fn stale_source_target_and_mode_changes_cannot_apply_a_cached_choice() {
    let mut w = Writer::new(0);
    w.type_text("[[Rea");
    let target = w.target("two/Reading.md");
    w.app.buffers.get_mut(&w.source).unwrap().text = "Newer unsaved text".into();
    w.app.insert_link(&w.ctx, &Choice::note(&target));
    assert_eq!(w.text(), "Newer unsaved text");
    w.caret(w.text().chars().count());
    w.type_text(" [[Rea");
    let pending = w.text().to_string();
    fs::remove_file(w.dir.path().join("two/Reading.md")).unwrap();
    let snapshot = w.app.vault.as_ref().unwrap().snapshot().unwrap();
    w.app.apply_snapshot(snapshot);
    w.app.insert_link(&w.ctx, &Choice::note(&target));
    assert_eq!(w.text(), pending);
    w.app.mode = Mode::Read;
    w.settle();
    assert!(w.app.link_editor.view.is_none());
    w.app.mode = Mode::Write;
    w.caret(w.text().chars().count());
    w.app.busy = Some("Opening notebook".into());
    w.settle();
    assert!(w.app.link_editor.view.is_none());
}

#[test]
fn bounded_suggestions_search_the_whole_notebook_and_fit_the_minimum_window() {
    let mut w = Writer::new(32);
    w.type_text("[[Item");
    assert_eq!(w.view().choices.len(), CHOICES);
    assert_eq!(w.view().total, 32);
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, Vec2::new(760.0, 520.0));
    assert!(screen.contains_rect(w.view().popup), "{:?}", w.view().popup);
    for _ in 0..7 {
        w.key(egui::Key::ArrowDown, egui::Modifiers::NONE);
    }
    w.glyph("Item 07.md", true);
    w.key(egui::Key::Escape, egui::Modifiers::NONE);
    w.type_text(" 31");
    assert_eq!(w.view().total, 1);
    assert_eq!(w.view().choices[0].note, w.target("Item 31.md"));
    w.glyph("Open folder…", false);
    w.key(egui::Key::Enter, egui::Modifiers::NONE);
    assert!(w.text().ends_with("[Item 31](../Item%2031.md)"));
}

#[test]
fn ime_composition_and_selected_text_keep_editor_ownership_of_input() {
    let mut w = Writer::new(0);
    w.type_text("[[Rea");
    w.frame(vec![
        egui::Event::Ime(egui::ImeEvent::Enabled),
        egui::Event::Ime(egui::ImeEvent::Preedit("読".into())),
    ]);
    assert!(w.app.link_editor.view.is_none());
    w.frame(vec![
        egui::Event::Ime(egui::ImeEvent::Commit("読".into())),
        egui::Event::Ime(egui::ImeEvent::Disabled),
    ]);
    assert!(!w.text().contains("](../"));
    let mut state = egui::text_edit::TextEditState::load(&w.ctx, editor_id(&w.source)).unwrap();
    state.cursor.set_char_range(Some(CCursorRange::two(
        CCursor::new(0),
        CCursor::new(w.text().chars().count()),
    )));
    state.store(&w.ctx, editor_id(&w.source));
    w.settle();
    assert!(w.app.link_editor.view.is_none());
    w.type_text("Replacement writing");
    assert_eq!(w.text(), "Replacement writing");
}

#[test]
fn completed_links_use_normal_save_reopen_and_graph_resolution_without_touching_targets() {
    let mut w = Writer::new(0);
    let target = w.target("two/Reading.md");
    let original_target = fs::read(w.dir.path().join("two/Reading.md")).unwrap();
    w.type_text("[[Rea");
    w.key(egui::Key::ArrowDown, egui::Modifiers::NONE);
    w.key(egui::Key::Enter, egui::Modifiers::NONE);
    let expected = w.text().to_string();
    w.app.save(&w.ctx, w.source.clone());
    while w.app.busy.is_some() {
        let event = w.app.rx.recv_timeout(Duration::from_secs(10)).unwrap();
        w.app.tx.send(event).unwrap();
        w.app.last_edit = Instant::now();
        w.app.last_refresh = Instant::now();
        w.app.poll(&w.ctx);
    }
    assert!(!w.app.buffers[&w.source].dirty());
    let snapshot = Vault::open(w.dir.path()).unwrap().snapshot().unwrap();
    assert_eq!(snapshot.note(&w.source).unwrap().text, expected);
    assert_eq!(
        snapshot.neighbors(&w.source, false).unwrap()[0]
            .target_id
            .as_ref(),
        Some(&target)
    );
    assert_eq!(
        fs::read(w.dir.path().join("two/Reading.md")).unwrap(),
        original_target
    );
}

#[test]
fn empty_and_disabled_results_leave_enter_with_the_editor_and_keep_conflicts() {
    let mut w = Writer::new(0);
    fs::write(w.dir.path().join("Bad # route.md"), "# Bad route").unwrap();
    let snapshot = w.app.vault.as_ref().unwrap().snapshot().unwrap();
    w.app.apply_snapshot(snapshot);
    w.type_text("[[NoMatch#Heading");
    assert_eq!(w.view().total, 0);
    w.key(egui::Key::Enter, egui::Modifiers::NONE);
    assert!(w.text().ends_with("[[NoMatch#Heading\n"));
    w.type_text("[[Bad route");
    assert_eq!(w.view().total, 1);
    assert!(w.view().choices[0].error.is_some());
    w.key(egui::Key::Enter, egui::Modifiers::NONE);
    assert!(w.text().ends_with("[[Bad route\n"));
    w.app.buffers.get_mut(&w.source).unwrap().conflict = true;
    w.app.buffers.get_mut(&w.source).unwrap().error = Some("External conflict".into());
    w.type_text("[[Rea");
    w.key(egui::Key::Enter, egui::Modifiers::NONE);
    assert!(w.text().ends_with("[Reading](../one/Reading.md)"));
    assert!(w.app.buffers[&w.source].conflict);
    assert_eq!(
        w.app.buffers[&w.source].error.as_deref(),
        Some("External conflict")
    );
}

#[test]
fn editing_a_closed_query_preserves_suffix_and_undo_restores_its_original_cursor() {
    let mut w = Writer::new(0);
    let before = "# Source\n\n🌳 [[Reading]] after";
    w.app.buffers.get_mut(&w.source).unwrap().text = before.into();
    let at = before[..before.find("ding").unwrap()].chars().count();
    w.caret(at);
    w.key(egui::Key::Enter, egui::Modifiers::NONE);
    assert_eq!(
        w.text(),
        "# Source\n\n🌳 [Reading](../one/Reading.md) after"
    );
    w.key(egui::Key::Z, egui::Modifiers::COMMAND);
    assert_eq!(w.text(), before);
    assert_eq!(
        egui::text_edit::TextEditState::load(&w.ctx, editor_id(&w.source))
            .unwrap()
            .cursor
            .char_range()
            .unwrap()
            .primary
            .index,
        at
    );
}

#[test]
fn typing_a_query_at_the_bottom_of_a_long_note_survives_editor_autoscroll() {
    let mut w = Writer::new(0);
    w.type_text(&"A longer note keeps growing.\n".repeat(50));
    w.type_text("\n[[Rea");
    assert_eq!(w.view().total, 2);
    assert!(w.view().popup.is_finite());
    w.key(egui::Key::Enter, egui::Modifiers::NONE);
    assert!(w.text().ends_with("[Reading](../one/Reading.md)"));
}
