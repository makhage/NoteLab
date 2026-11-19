use super::*;

fn frame(w: &mut Writer, events: Vec<egui::Event>) {
    w.time += 0.1;
    let modifiers = events
        .iter()
        .find_map(|e| match e {
            egui::Event::Key { modifiers, .. } => Some(*modifiers),
            _ => None,
        })
        .unwrap_or_default();
    w.output = w.ctx.run(
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                Vec2::new(760.0, 520.0),
            )),
            focused: true,
            time: Some(w.time),
            events,
            modifiers,
            ..Default::default()
        },
        |ctx| {
            w.app.toolbar(ctx);
            w.app.status(ctx);
            w.app.navigation(ctx);
            w.app.document(ctx);
            w.app.new_dialog(ctx);
        },
    );
}

fn open(w: &mut Writer, query: &str) -> String {
    w.type_text(query);
    let path = w.view().create.clone().expect("Create row");
    let before = w.text().to_owned();
    // The create row follows ordinary matches; selecting it remains explicit.
    w.app.link_editor.view.as_mut().unwrap().selected = w.view().choices.len();
    w.key(egui::Key::Enter, egui::Modifiers::NONE);
    assert!(w.app.new_note.as_ref().unwrap().link.is_some());
    assert_eq!(w.text(), before);
    assert!(!w.dir.path().join(&path).exists());
    frame(w, vec![]);
    frame(w, vec![]);
    path
}

fn event(w: &Writer) -> AppEvent {
    w.app.rx.recv_timeout(Duration::from_secs(10)).unwrap()
}

/// Process events as the app does right after a job finishes. Production
/// `poll` also starts an idle autosave (1.2 s) or refresh (3 s) measured in
/// wall-clock time, while these tests advance simulated frame time; on a
/// loaded machine a test step can exceed 1.2 s and save the source mid-flow.
/// These tests model a promptly finishing job, so "now" is frozen at the
/// last activity: no idle time passes. (`last_edit` itself must not change;
/// the create token compares it.) `an_idle_autosave_before_the_receipt_…`
/// covers a real idle period explicitly.
fn prompt_poll(w: &mut Writer) {
    if w.app.frozen_now.is_none() {
        w.app.frozen_now = Some(w.app.last_edit.min(w.app.last_refresh));
    }
    w.app.poll(&w.ctx);
}

fn deliver(w: &mut Writer, event: AppEvent) {
    w.app.tx.send(event).unwrap();
    prompt_poll(w);
    frame(w, vec![]);
}

#[test]
fn create_and_link_preserves_source_and_undo_file_and_saved_graph_identity() {
    let mut w = Writer::new(0);
    let disk = fs::read_to_string(w.dir.path().join("work/Source.md")).unwrap();
    let path = open(&mut w, "[[New café|my café");
    let before = w.text().to_owned();
    w.app.start_note_creation(&w.ctx);
    let receipt = event(&w);
    deliver(&mut w, receipt);
    let after = format!("{disk}[my café](New%20caf%C3%A9.md)");
    assert_eq!(w.text(), after);
    assert_eq!(w.app.current.as_ref(), Some(&w.source));
    assert_eq!(w.app.mode, Mode::Write);
    assert!(w.app.new_note.is_none());
    assert_eq!(
        fs::read_to_string(w.dir.path().join("work/Source.md")).unwrap(),
        disk
    );
    let target = w.target(&path);
    w.key(egui::Key::Z, egui::Modifiers::COMMAND);
    assert_eq!(w.text(), before);
    assert!(w.dir.path().join(&path).exists());
    w.key(
        egui::Key::Z,
        egui::Modifiers::COMMAND | egui::Modifiers::SHIFT,
    );
    assert_eq!(w.text(), after);
    let vault = w.app.vault.as_ref().unwrap();
    let saved = vault
        .save(&w.source, &w.app.buffers[&w.source].base_revision, w.text())
        .unwrap();
    assert_eq!(saved.text, after);
    let snapshot = vault.snapshot().unwrap();
    assert!(snapshot.connections.iter().any(|c| c.source_id == w.source
        && c.target_id.as_deref() == Some(&target)
        && c.resolution == "resolved"));
}

#[test]
fn cancelling_before_submit_does_not_create_or_edit_any_file() {
    let mut w = Writer::new(0);
    let path = open(&mut w, "[[No file yet");
    let before = w.text().to_owned();
    w.app.new_note = None;
    frame(&mut w, vec![]);
    assert!(!w.dir.path().join(path).exists());
    assert_eq!(w.text(), before);
    assert!(w.app.busy.is_none());
}

#[test]
fn cancelled_or_replaced_or_edited_form_keeps_created_file_and_new_work() {
    for change in 0..4 {
        let mut w = Writer::new(0);
        let path = open(&mut w, "[[Keep new file");
        let before = w.text().to_owned();
        let gate = w.app.io_gate.clone();
        let held = gate.lock().unwrap();
        w.app.start_note_creation(&w.ctx);
        assert!(!w.dir.path().join(&path).exists());
        match change {
            0 => w.app.new_note = None,
            1 => w.app.show_new(None, None, None),
            2 => w.app.new_note.as_mut().unwrap().path = "Different.md".into(),
            _ => {
                let original = w.app.new_note.as_ref().unwrap().path.clone();
                frame(&mut w, vec![egui::Event::Text("x".into())]);
                assert_ne!(w.app.new_note.as_ref().unwrap().path, original);
                frame(
                    &mut w,
                    vec![egui::Event::Key {
                        key: egui::Key::Z,
                        physical_key: None,
                        pressed: true,
                        repeat: false,
                        modifiers: egui::Modifiers::COMMAND,
                    }],
                );
                frame(
                    &mut w,
                    vec![egui::Event::Key {
                        key: egui::Key::Z,
                        physical_key: None,
                        pressed: false,
                        repeat: false,
                        modifiers: egui::Modifiers::COMMAND,
                    }],
                );
                assert_eq!(w.app.new_note.as_ref().unwrap().path, original);
            }
        }
        let form = w
            .app
            .new_note
            .as_ref()
            .map(|f| (f.key.clone(), f.path.clone()));
        drop(held);
        let receipt = event(&w);
        deliver(&mut w, receipt);
        assert!(w.dir.path().join(path).exists());
        assert_eq!(w.text(), before);
        assert_eq!(w.app.current.as_ref(), Some(&w.source));
        assert_eq!(
            w.app
                .new_note
                .as_ref()
                .map(|f| (f.key.clone(), f.path.clone())),
            form
        );
        assert!(w.app.created_link.is_none());
    }
}

#[test]
fn source_typing_cursor_history_navigation_and_view_changes_prevent_insertion() {
    for change in 0..7 {
        let mut w = Writer::new(0);
        let path = open(&mut w, "[[Context moved");
        w.app.start_note_creation(&w.ctx);
        let receipt = event(&w);
        match change {
            0 => {
                w.ctx.memory_mut(|m| m.request_focus(editor_id(&w.source)));
                w.type_text(" newer writing");
            }
            1 => {
                w.ctx.memory_mut(|m| m.request_focus(editor_id(&w.source)));
                w.key(egui::Key::ArrowLeft, egui::Modifiers::NONE);
            }
            2 => {
                w.ctx.memory_mut(|m| m.request_focus(editor_id(&w.source)));
                w.key(egui::Key::ArrowLeft, egui::Modifiers::NONE);
                w.key(egui::Key::ArrowRight, egui::Modifiers::NONE);
            }
            3 => {
                let other = w.target("one/Reading.md");
                w.app.select(&other);
                w.app.select(&w.source);
            }
            4 => w.app.mode = Mode::Read,
            5 => w.app.buffers.get_mut(&w.source).unwrap().conflict = true,
            _ => {
                let original = w.text().to_owned();
                w.ctx.memory_mut(|m| m.request_focus(editor_id(&w.source)));
                w.type_text(" append");
                w.key(egui::Key::Z, egui::Modifiers::COMMAND);
                assert_eq!(w.text(), original);
            }
        }
        let before = w.text().to_owned();
        let mode = w.app.mode;
        deliver(&mut w, receipt);
        assert!(w.dir.path().join(path).exists());
        assert_eq!(w.text(), before, "change {change}");
        assert_eq!(w.app.mode, mode);
    }
}

#[test]
fn same_frame_new_input_is_processed_before_pending_insertion() {
    let mut w = Writer::new(0);
    let path = open(&mut w, "[[Late receipt");
    w.app.start_note_creation(&w.ctx);
    let receipt = event(&w);
    w.app.tx.send(receipt).unwrap();
    prompt_poll(&mut w);
    assert!(w.app.created_link.is_some());
    let before = w.text().to_owned();
    w.ctx.memory_mut(|m| m.request_focus(editor_id(&w.source)));
    frame(&mut w, vec![egui::Event::Text(" new text".into())]);
    assert_eq!(w.text(), format!("{before} new text"));
    assert!(w.dir.path().join(path).exists());
    assert!(w.app.created_link.is_none());
}

#[test]
fn edited_actual_path_is_validated_and_encoded_before_creation() {
    let mut w = Writer::new(0);
    open(&mut w, "[[A new destination");
    for path in ["one/READING.md", "bad#path.md", "../Outside.md"] {
        w.app.new_note.as_mut().unwrap().path = path.into();
        w.app.start_note_creation(&w.ctx);
        assert!(w.app.busy.is_none());
        assert!(w.app.new_note.as_ref().unwrap().error.is_some());
    }
    w.app.new_note.as_mut().unwrap().path = "Notes/Café %20.md".into();
    let before = w.text().to_owned();
    w.app.start_note_creation(&w.ctx);
    let failure = event(&w);
    deliver(&mut w, failure);
    assert_eq!(w.text(), before);
    assert!(w.app.new_note.as_ref().unwrap().error.is_some());
    assert!(!w.dir.path().join("Notes/Café %20.md").exists());
    fs::create_dir(w.dir.path().join("Notes")).unwrap();
    if w.dir.path().join("nOtEs").is_dir() {
        w.app.new_note.as_mut().unwrap().path = "nOtEs/Café %20.md".into();
    }
    w.app.start_note_creation(&w.ctx);
    let receipt = event(&w);
    deliver(&mut w, receipt);
    assert!(
        w.text()
            .ends_with("[Café \\%20](../Notes/Caf%C3%A9%20%2520.md)"),
        "text: {}; notice: {:?}",
        w.text(),
        w.app.notice
    );
    assert!(w.dir.path().join("Notes/Café %20.md").exists());
}

fn enter(pressed: bool, repeat: bool) -> egui::Event {
    egui::Event::Key {
        key: egui::Key::Enter,
        physical_key: None,
        pressed,
        repeat,
        modifiers: egui::Modifiers::NONE,
    }
}

#[test]
fn create_row_and_dialog_are_accessible_at_minimum_size_and_pointer_only_opens_the_form() {
    let mut w = Writer::new(0);
    w.type_text("[[Pointer thought");
    let path = w.view().create.clone().unwrap();
    let rect = w.glyph("Create “Pointer thought”…", true);
    assert!(
        egui::Rect::from_min_size(egui::Pos2::ZERO, Vec2::new(760.0, 520.0)).contains_rect(rect)
    );
    assert!(w
        .output
        .platform_output
        .accesskit_update
        .as_ref()
        .unwrap()
        .nodes
        .iter()
        .any(|(_, n)| n
            .label()
            .is_some_and(|s| s.starts_with("Create Pointer thought\nwork/Pointer thought.md"))
            && !n.is_disabled()));
    let before = w.text().to_owned();
    let at = rect.center();
    frame(
        &mut w,
        vec![
            egui::Event::PointerMoved(at),
            egui::Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            },
        ],
    );
    frame(
        &mut w,
        vec![egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: egui::Modifiers::NONE,
        }],
    );
    assert!(w.app.new_note.is_some());
    assert!(w.app.busy.is_none());
    assert!(!w.dir.path().join(path).exists());
    assert_eq!(w.text(), before);
    let nodes = &w
        .output
        .platform_output
        .accesskit_update
        .as_ref()
        .unwrap()
        .nodes;
    for label in ["Create note", "Cancel"] {
        let node = &nodes
            .iter()
            .find(|(_, n)| n.label() == Some(label))
            .unwrap()
            .1;
        let b = node.bounds().unwrap();
        assert!(b.x0 >= 0.0 && b.y0 >= 0.0 && b.x1 <= 760.0 && b.y1 <= 520.0);
    }
    assert!(nodes.iter().any(|(_, n)| n
        .label()
        .or(n.value())
        .is_some_and(|s| s.contains("undo keeps the new file"))));
}

#[test]
fn holding_the_activation_enter_cannot_commit_the_new_file() {
    let mut w = Writer::new(0);
    w.type_text("[[Held key");
    let path = w.view().create.clone().unwrap();
    frame(&mut w, vec![enter(true, false)]);
    assert!(w.app.new_note.is_some());
    assert!(w.app.busy.is_none());
    frame(&mut w, vec![enter(true, true)]);
    assert!(w.app.new_note.is_some());
    assert!(w.app.busy.is_none());
    assert!(!w.dir.path().join(&path).exists());
    frame(&mut w, vec![enter(false, false)]);
    frame(&mut w, vec![enter(true, false)]);
    assert!(w.app.busy.is_some());
    let receipt = event(&w);
    deliver(&mut w, receipt);
    assert!(w.dir.path().join(path).exists());
    assert!(w.text().ends_with("[Held key](Held%20key.md)"));
}

#[test]
fn collision_after_submission_never_overwrites_and_retry_uses_the_new_actual_path() {
    let mut w = Writer::new(0);
    let path = open(&mut w, "[[Retry target");
    let before = w.text().to_owned();
    let gate = w.app.io_gate.clone();
    let held = gate.lock().unwrap();
    w.app.start_note_creation(&w.ctx);
    fs::write(
        w.dir.path().join(&path),
        "# An external note\n\nKeep this text.",
    )
    .unwrap();
    drop(held);
    let failure = event(&w);
    deliver(&mut w, failure);
    assert_eq!(w.text(), before);
    assert!(w.app.new_note.as_ref().unwrap().error.is_some());
    assert_eq!(
        fs::read_to_string(w.dir.path().join(&path)).unwrap(),
        "# An external note\n\nKeep this text."
    );
    w.app.new_note.as_mut().unwrap().path = "work/After collision.md".into();
    w.app.start_note_creation(&w.ctx);
    let receipt = event(&w);
    deliver(&mut w, receipt);
    assert!(w
        .text()
        .ends_with("[After collision](After%20collision.md)"));
    assert_eq!(
        fs::read_to_string(w.dir.path().join(path)).unwrap(),
        "# An external note\n\nKeep this text."
    );
}

#[test]
fn duplicate_link_receipt_cannot_retire_a_new_creation_or_insert_twice() {
    let mut w = Writer::new(0);
    open(&mut w, "[[First receipt");
    w.app.start_note_creation(&w.ctx);
    let receipt = event(&w);
    let duplicate = match &receipt {
        AppEvent::Created {
            request,
            result: Ok((note, snapshot)),
            ..
        } => AppEvent::Created {
            request: request.clone(),
            result: Ok((note.clone(), Snapshot::new(snapshot.notes.clone()))),
            copy_of: None,
            cleanup: DraftCleanup::default(),
        },
        _ => panic!("successful creation required"),
    };
    deliver(&mut w, receipt);
    let before = w.text().to_owned();
    let gate = w.app.io_gate.clone();
    let held = gate.lock().unwrap();
    w.app.show_new(None, None, None);
    w.app.new_note.as_mut().unwrap().path = "Second receipt".into();
    let key = w.app.new_note.as_ref().unwrap().key.clone();
    w.app.start_note_creation(&w.ctx);
    w.app.tx.send(duplicate).unwrap();
    prompt_poll(&mut w);
    assert!(w.app.busy.is_some());
    assert_eq!(w.app.new_note.as_ref().unwrap().key, key);
    assert_eq!(w.text(), before);
    drop(held);
    let final_receipt = event(&w);
    deliver(&mut w, final_receipt);
    assert_eq!(w.text(), before);
    assert!(w.dir.path().join("Second receipt.md").exists());
}

#[test]
fn observed_source_rename_removal_and_external_revision_keep_the_created_file_without_linking() {
    for change in 0..3 {
        let mut w = Writer::new(0);
        let path = open(&mut w, "[[External change");
        let before = w.text().to_owned();
        w.app.start_note_creation(&w.ctx);
        let mut receipt = event(&w);
        let source = w.dir.path().join("work/Source.md");
        match change {
            0 => fs::rename(&source, w.dir.path().join("work/Renamed.md")).unwrap(),
            1 => fs::remove_file(&source).unwrap(),
            _ => fs::write(&source, "# Source\n\nExternal writing.").unwrap(),
        }
        // Model a worker snapshot that observes the external mutation.
        if let AppEvent::Created {
            result: Ok((_, snapshot)),
            ..
        } = &mut receipt
        {
            *snapshot = w.app.vault.as_ref().unwrap().snapshot().unwrap();
        } else {
            panic!("successful file creation required");
        }
        deliver(&mut w, receipt);
        assert!(w.dir.path().join(path).exists());
        assert_eq!(w.text(), before, "change {change}");
        assert_eq!(w.app.current.as_ref(), Some(&w.source));
    }
}

#[test]
fn a_new_notebook_invalidates_a_queued_link_and_names_its_original_location() {
    let mut w = Writer::new(0);
    let path = open(&mut w, "[[Other notebook");
    let before = w.text().to_owned();
    w.app.start_note_creation(&w.ctx);
    let receipt = event(&w);
    w.app.tx.send(receipt).unwrap();
    prompt_poll(&mut w);
    assert!(w.app.created_link.is_some());
    let parent = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(".test-work");
    let other = tempfile::tempdir_in(parent).unwrap();
    fs::write(
        other.path().join("Other.md"),
        "# Other notebook\n\nUntouched.",
    )
    .unwrap();
    let vault = Vault::open(other.path()).unwrap();
    let snapshot = vault.snapshot().unwrap();
    let id = snapshot.notes[0].id.clone();
    w.app.notebook_epoch += 1;
    w.app.vault = Some(vault);
    w.app.apply_snapshot(snapshot);
    w.app.select(&id);
    let other_text = w.app.buffers[&id].text.clone();
    frame(&mut w, vec![]);
    assert_eq!(w.text(), before);
    assert_eq!(w.app.buffers[&id].text, other_text);
    assert_eq!(w.app.current.as_ref(), Some(&id));
    assert!(w.dir.path().join(&path).exists());
    assert!(w
        .app
        .notice
        .as_ref()
        .unwrap()
        .contains(&w.dir.path().join(path).display().to_string()));
}

#[test]
fn duplicated_titles_link_the_actual_created_identity() {
    let mut w = Writer::new(0);
    open(&mut w, "[[Distinct new path");
    w.app.new_note.as_mut().unwrap().path = "work/Reading.md".into();
    w.app.start_note_creation(&w.ctx);
    let receipt = event(&w);
    deliver(&mut w, receipt);
    assert!(w.text().ends_with("[Reading](Reading.md)"));
    let target = w.target("work/Reading.md");
    let vault = w.app.vault.as_ref().unwrap();
    vault
        .save(&w.source, &w.app.buffers[&w.source].base_revision, w.text())
        .unwrap();
    let snapshot = vault.snapshot().unwrap();
    assert_eq!(
        snapshot
            .notes
            .iter()
            .filter(|n| n.title == "Reading")
            .count(),
        3
    );
    assert!(snapshot.connections.iter().any(|c| c.source_id == w.source
        && c.target_id.as_ref() == Some(&target)
        && c.resolution == "resolved"));
}

#[test]
fn source_size_limit_keeps_the_new_file_without_a_partial_insertion() {
    let mut w = Writer::new(0);
    w.type_text("[[Big");
    let path = w.view().create.clone().unwrap();
    let text = format!("{}[[Big", "a".repeat(crate::storage::MAX_NOTE_BYTES - 5));
    assert_eq!(text.len(), crate::storage::MAX_NOTE_BYTES);
    let cursor = CCursorRange::one(CCursor::new(text.chars().count()));
    let pending = pending_link(&text, cursor.primary.index).unwrap();
    w.app.buffers.get_mut(&w.source).unwrap().text = text.clone();
    w.app.link_editor.view.as_mut().unwrap().pending = pending;
    let editor = editor_id(&w.source);
    let mut state = egui::text_edit::TextEditState::load(&w.ctx, editor).unwrap();
    state.cursor.set_char_range(Some(cursor));
    state.store(&w.ctx, editor);
    // Exercise the size boundary without allocating a two-million-glyph galley.
    w.app.begin_link_creation(&w.ctx, &path);
    assert!(w.app.new_note.is_some());
    w.app.start_note_creation(&w.ctx);
    let receipt = event(&w);
    w.app.tx.send(receipt).unwrap();
    prompt_poll(&mut w);
    w.app.finish_created_link(&w.ctx);
    assert_eq!(w.text(), text);
    assert!(w.dir.path().join(path).exists());
    assert!(w.app.notice.as_ref().unwrap().contains("could not fit"));
}

#[test]
fn an_idle_autosave_before_the_receipt_keeps_the_file_and_writing_without_linking() {
    let mut w = Writer::new(0);
    let path = open(&mut w, "[[Idle receipt");
    let before = w.text().to_owned();
    w.app.start_note_creation(&w.ctx);
    let receipt = event(&w);
    assert!(w.dir.path().join(&path).exists());
    // The writer stayed idle past the autosave delay (but not the refresh
    // delay) while the file was created: the source autosaves first.
    w.app.last_refresh = w.app.last_edit;
    w.app.frozen_now = Some(w.app.last_edit + Duration::from_millis(1500));
    w.app.tx.send(receipt).unwrap();
    w.app.poll(&w.ctx);
    frame(&mut w, vec![]);
    // Finish the autosave the idle delay started, if it is still running.
    if w.app.busy.is_some() {
        let saved = event(&w);
        deliver(&mut w, saved);
    }
    // The guard keeps the new file and the writing, and does not link.
    assert!(w.dir.path().join(&path).exists());
    assert_eq!(w.text(), before);
    assert!(w.app.created_link.is_none());
    // The explanation survives the autosave that followed.
    let notice = w.app.notice.clone().unwrap_or_default();
    assert!(notice.contains("source context changed"), "{notice}");
    assert!(!w.app.buffers[&w.source].dirty());
}
