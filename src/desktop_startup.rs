//! Opening screen and notebook creation, using the same guarded transition as open.
use super::chrome::{self, Action, Role};
use super::*;

pub(super) struct NewNotebook {
    pub name: String,
    pub parent: Option<NotebookParent>,
    pub examples: bool,
    pub error: Option<String>,
    focus: bool,
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    fn folder() -> tempfile::TempDir {
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(".test-work");
        assert!(path.parent().unwrap().is_dir());
        fs::create_dir_all(&path).unwrap();
        tempfile::tempdir_in(path).unwrap()
    }
    fn receive(app: &mut NoteLabApp, ctx: &egui::Context) {
        let event = app.rx.recv_timeout(Duration::from_secs(10)).unwrap();
        app.tx.send(event).unwrap();
        app.last_edit = Instant::now();
        app.last_refresh = Instant::now();
        app.poll(ctx);
    }
    fn frame(
        app: &mut NoteLabApp,
        ctx: &egui::Context,
        events: Vec<egui::Event>,
    ) -> egui::FullOutput {
        ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    Vec2::new(760.0, 520.0),
                )),
                focused: true,
                events,
                ..Default::default()
            },
            |ctx| {
                app.shortcuts(ctx);
                app.welcome(ctx);
                app.notebook_dialog(ctx);
            },
        )
    }
    fn key(key: egui::Key) -> Vec<egui::Event> {
        [true, false]
            .into_iter()
            .map(|pressed| egui::Event::Key {
                key,
                physical_key: None,
                pressed,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            })
            .collect()
    }
    fn text_rect(output: &egui::FullOutput, target: &str) -> egui::Rect {
        fn find(shape: &egui::Shape, text: &str) -> Option<egui::Rect> {
            match shape {
                egui::Shape::Vec(children) => children.iter().find_map(|s| find(s, text)),
                egui::Shape::Text(t) if t.galley.text() == text => {
                    Some(egui::Rect::from_min_size(t.pos, t.galley.size()))
                }
                _ => None,
            }
        }
        output
            .shapes
            .iter()
            .find_map(|s| find(&s.shape, target))
            .unwrap_or_else(|| panic!("Missing text: {target}"))
    }
    #[test]
    fn welcome_buttons_fit_and_creation_can_be_cancelled_without_io() {
        let mut app = NoteLabApp::empty();
        let ctx = egui::Context::default();
        frame(&mut app, &ctx, vec![]);
        let output = frame(&mut app, &ctx, vec![]);
        let rect = text_rect(&output, "Create a notebook…");
        assert!(
            egui::Rect::from_min_size(egui::Pos2::ZERO, Vec2::new(760.0, 520.0))
                .contains_rect(rect)
        );
        for pressed in [true, false] {
            frame(
                &mut app,
                &ctx,
                vec![
                    egui::Event::PointerMoved(rect.center()),
                    egui::Event::PointerButton {
                        pos: rect.center(),
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
            );
        }
        assert!(app.new_notebook.is_some());
        frame(&mut app, &ctx, vec![]);
        frame(&mut app, &ctx, key(egui::Key::Escape));
        assert!(app.new_notebook.is_none());
        assert!(app.busy.is_none());
        assert!(app.vault.is_none());
        assert!(app.rx.try_recv().is_err());
    }
    #[test]
    fn keyboard_creation_keeps_validation_errors_then_opens_examples() {
        let dir = folder();
        let ctx = egui::Context::default();
        let mut app = NoteLabApp::empty();
        app.new_notebook = Some(NewNotebook {
            name: String::new(),
            parent: Some(NotebookParent::open(dir.path()).unwrap()),
            ..NewNotebook::default()
        });
        frame(&mut app, &ctx, vec![]);
        frame(&mut app, &ctx, vec![]);
        frame(&mut app, &ctx, key(egui::Key::Enter));
        assert!(app.new_notebook.as_ref().unwrap().error.is_some());
        assert!(app.busy.is_none());
        app.new_notebook.as_mut().unwrap().focus = true;
        frame(&mut app, &ctx, vec![]);
        frame(
            &mut app,
            &ctx,
            vec![egui::Event::Text("Notebook 🌳".into())],
        );
        frame(&mut app, &ctx, key(egui::Key::Enter));
        assert!(app.busy.is_some());
        receive(&mut app, &ctx);
        assert_eq!(
            app.vault.as_ref().unwrap().root(),
            dir.path().join("Notebook 🌳")
        );
        assert_eq!(app.snapshot.as_ref().unwrap().notes.len(), 6);
        assert_eq!(
            app.buffers[app.current.as_ref().unwrap()].path,
            "Welcome.md"
        );
        assert!(app.new_notebook.is_none());
    }
    #[test]
    fn creation_collision_retains_the_form_and_existing_files() {
        let dir = folder();
        fs::create_dir(dir.path().join("Existing")).unwrap();
        let ctx = egui::Context::default();
        let mut app = NoteLabApp::empty();
        app.new_notebook = Some(NewNotebook {
            name: "Existing".into(),
            parent: Some(NotebookParent::open(dir.path()).unwrap()),
            examples: false,
            ..NewNotebook::default()
        });
        app.request_notebook(&ctx);
        receive(&mut app, &ctx);
        let form = app.new_notebook.as_ref().unwrap();
        assert_eq!(form.name, "Existing");
        assert!(!form.examples);
        assert!(form.error.as_ref().unwrap().contains("already exists"));
        assert_eq!(
            fs::read_dir(dir.path().join("Existing")).unwrap().count(),
            0
        );
        assert!(app.vault.is_none());
    }
    #[test]
    fn notebook_creation_preserves_typing_after_recovery_was_flushed() {
        let dir = folder();
        let old = dir.path().join("Original");
        fs::create_dir(&old).unwrap();
        fs::write(old.join("A.md"), "On disk").unwrap();
        let vault = Vault::open(&old).unwrap();
        let snapshot = vault.snapshot().unwrap();
        let id = snapshot.notes[0].id.clone();
        let ctx = egui::Context::default();
        let mut app = NoteLabApp::empty();
        app.vault = Some(vault);
        app.apply_snapshot(snapshot);
        app.select(&id);
        app.buffers.get_mut(&id).unwrap().text = "Protected writing".into();
        app.new_notebook = Some(NewNotebook {
            name: "Next".into(),
            parent: Some(NotebookParent::open(dir.path()).unwrap()),
            ..NewNotebook::default()
        });
        app.request_notebook(&ctx);
        assert!(!dir.path().join("Next").exists());
        assert!(app.busy.is_none());
        let destination = app.leave.take().unwrap();
        app.flush_drafts(&ctx, destination);
        let event = app.rx.recv_timeout(Duration::from_secs(10)).unwrap();
        let gate = app.io_gate.clone();
        let hold = gate.lock().unwrap();
        app.tx.send(event).unwrap();
        app.poll(&ctx);
        app.buffers.get_mut(&id).unwrap().text = "Newer writing during setup".into();
        drop(hold);
        receive(&mut app, &ctx);
        assert_eq!(app.vault.as_ref().unwrap().root(), old);
        assert_eq!(app.buffers[&id].text, "Newer writing during setup");
        assert_eq!(fs::read_to_string(old.join("A.md")).unwrap(), "On disk");
        assert_eq!(
            app.vault.as_ref().unwrap().recovery_drafts().unwrap()[0].text,
            "Protected writing"
        );
        assert_eq!(
            Vault::open(dir.path().join("Next"))
                .unwrap()
                .snapshot()
                .unwrap()
                .notes
                .len(),
            6
        );
        assert!(app.notice.as_ref().unwrap().contains("Created notebook at"));
    }
}
impl Default for NewNotebook {
    fn default() -> Self {
        Self {
            name: "My notebook".into(),
            parent: None,
            examples: true,
            error: None,
            focus: true,
        }
    }
}
impl NewNotebook {
    pub fn from_spec(spec: NotebookSpec, error: String) -> Self {
        Self {
            name: spec.name,
            parent: Some(spec.parent),
            examples: spec.examples,
            error: Some(error),
            focus: true,
        }
    }
}
impl NoteLabApp {
    pub(super) fn choose_notebook(&mut self, ctx: &egui::Context) {
        if self.busy.is_some() {
            return;
        }
        if let Some(path) = rfd::FileDialog::new()
            .set_title("Open a Markdown notebook")
            .pick_folder()
        {
            if self.dirty() {
                self.leave = Some(Destination::Folder(path));
            } else {
                self.open(ctx, path, DraftCheckpoint::default());
            }
        }
    }
    fn choose_parent(&mut self, ctx: &egui::Context, path: PathBuf) {
        self.job(ctx, "Checking location", move || {
            AppEvent::ParentChecked(NotebookParent::open(path))
        });
    }
    fn request_notebook(&mut self, ctx: &egui::Context) {
        if self.busy.is_some() {
            return;
        }
        let Some(form) = &mut self.new_notebook else {
            return;
        };
        if let Err(error) = crate::startup::validate_name(&form.name) {
            form.error = Some(error.to_string());
            return;
        }
        let Some(parent) = form.parent.clone() else {
            form.error = Some("Choose a location for the new notebook.".into());
            return;
        };
        let spec = NotebookSpec {
            parent,
            name: form.name.clone(),
            examples: form.examples,
        };
        self.new_notebook = None;
        if self.dirty() {
            self.leave = Some(Destination::Create(spec));
        } else {
            self.create_notebook(ctx, spec, DraftCheckpoint::default());
        }
    }
    pub(super) fn create_notebook(
        &mut self,
        ctx: &egui::Context,
        spec: NotebookSpec,
        protected: DraftCheckpoint,
    ) {
        let preferences = self.preference_request();
        let pins = self.pin_request();
        let tx = self.tx.clone();
        self.job(ctx, "Creating notebook", move || {
            let warnings: Vec<_> = [
                preferences.and_then(|request| request.flush(&tx)),
                pins.and_then(|request| request.flush(&tx)),
            ]
            .into_iter()
            .flatten()
            .collect();
            let warning = (!warnings.is_empty()).then(|| warnings.join("\n"));
            let result = spec.create().map(|(v, s)| {
                let settings = GraphSession::load(&v);
                let pins = PinSession::load(&v);
                (v, s, vec![], warning, settings, pins)
            });
            AppEvent::Opened {
                result,
                protected,
                creation: Some(spec),
            }
        });
    }
    pub(super) fn welcome(&mut self, ctx: &egui::Context) {
        let mut open = false;
        let mut create = false;
        let free = self.busy.is_none();
        // Appshell slice: glass while the window is translucent.
        egui::CentralPanel::default().frame(egui::Frame::NONE.fill(desk()).inner_margin(24)).show(ctx, |ui| {
            egui::ScrollArea::vertical().show(ui, |ui| {
                let width = ui.available_width().min(560.0);
                let top = ((ui.available_height() - 360.0) * 0.4).clamp(8.0, 140.0);
                ui.add_space(top);
                ui.horizontal(|ui| {
                    ui.add_space(((ui.available_width() - width) * 0.5).max(0.0));
                    ui.vertical(|ui| chrome::dialog_frame(ui.style()).inner_margin(egui::Margin::same(28)).show(ui, |ui| {
                        ui.set_width(width - 56.0);
                        ui.horizontal(|ui| {
                            chrome::mark(ui, 30.0);
                            ui.add_space(4.0);
                            ui.vertical(|ui| {
                                ui.label(RichText::new("Note Lab").size(22.0).color(ink()));
                                chrome::note(ui, "A notebook of your own, kept as Markdown files.");
                            });
                        });
                        ui.add_space(22.0);
                        let rows = [
                            ("Open a notebook", "Use any folder of Markdown notes you already have.", "Open a notebook…", true),
                            ("Create a notebook", "Start a new folder, with original example notes if you like.", "Create a notebook…", false),
                        ];
                        for (title, detail, action, primary) in rows {
                            ui.separator();
                            ui.add_space(8.0);
                            ui.allocate_ui_with_layout(
                                Vec2::new(ui.available_width(), 44.0),
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    let role = if primary { Role::Primary } else { Role::Secondary };
                                    let clicked = ui.add_enabled(free, Action::new(action).role(role)).clicked();
                                    if primary { open |= clicked } else { create |= clicked }
                                    ui.with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
                                        ui.add_space(3.0);
                                        ui.label(RichText::new(title).size(14.5).color(ink()));
                                        ui.add(egui::Label::new(RichText::new(detail).size(12.5).color(muted())).wrap());
                                    });
                                },
                            );
                            ui.add_space(8.0);
                        }
                        // Session slice: notebooks opened lately.
                        self.recent_notebooks(ui, free);
                        // Shell slice: rename, move and forget notebooks.
                        self.manage_notebooks_button(ui);
                        ui.separator();
                        ui.add_space(10.0);
                        chrome::note(ui, "Your notes stay ordinary Markdown files in a folder you choose. Nothing leaves this computer.");
                        if let Some(label) = &self.busy {
                            ui.add_space(12.0);
                            ui.horizontal(|ui| { ui.spinner(); ui.label(RichText::new(label).size(13.0)); });
                        }
                    }));
                });
            });
        });
        if open {
            self.choose_notebook(ctx);
        }
        if create {
            self.new_notebook = Some(NewNotebook::default());
        }
    }
    pub(super) fn notebook_dialog(&mut self, ctx: &egui::Context) {
        if self.leave.is_some() {
            return;
        }
        let Some(form) = &mut self.new_notebook else {
            return;
        };
        let available = self.busy.is_none();
        let mut choose = false;
        let mut create = false;
        let mut cancel = false;
        let response = chrome::modal(ctx, "new_notebook", "Create a notebook", 480.0, |ui| {
            egui::ScrollArea::vertical()
                .max_height((ctx.screen_rect().height() - 230.0).max(120.0))
                .show(ui, |ui| {
                    ui.add_enabled_ui(available, |ui| {
                        let name_label = chrome::field_label(ui, "Name");
                        let name = ui
                            .add(
                                chrome::text_field(&mut form.name, "Notebook name")
                                    .id_salt("notebook_name"),
                            )
                            .labelled_by(name_label.id);
                        if form.focus {
                            name.request_focus();
                            form.focus = false;
                        }
                        create |=
                            name.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                        ui.add_space(12.0);
                        chrome::field_label(ui, "Location");
                        ui.horizontal(|ui| {
                            choose = ui
                                .add(
                                    Action::new(if form.parent.is_some() {
                                        "Change location…"
                                    } else {
                                        "Choose location…"
                                    })
                                    .small(),
                                )
                                .clicked();
                            match &form.parent {
                                Some(parent) => {
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(parent.path().display().to_string())
                                                .size(13.0)
                                                .color(ink()),
                                        )
                                        .truncate(),
                                    );
                                }
                                None => {
                                    chrome::note(ui, "No folder chosen yet");
                                }
                            }
                        });
                        ui.add_space(12.0);
                        ui.checkbox(&mut form.examples, "Include example notes");
                        if let Some(parent) = &form.parent {
                            ui.add_space(8.0);
                            ui.add(
                                egui::Label::new(
                                    RichText::new(format!(
                                        "New folder: {}",
                                        parent.path().join(&form.name).display()
                                    ))
                                    .size(12.5)
                                    .color(muted()),
                                )
                                .truncate(),
                            );
                        }
                        if let Some(error) = &form.error {
                            ui.add_space(8.0);
                            ui.label(RichText::new(error).size(13.0).color(red()));
                        }
                    });
                    if !available {
                        ui.add_space(8.0);
                        ui.horizontal(|ui| {
                            ui.spinner();
                            chrome::note(ui, self.busy.as_deref().unwrap_or("Working…"));
                        });
                    }
                });
            // Actions stay outside the scrolling fields, always visible.
            ui.add_enabled_ui(available, |ui| {
                chrome::footer(ui, |ui| {
                    create |= ui
                        .add_enabled(
                            form.parent.is_some(),
                            Action::new("Create notebook").role(Role::Primary),
                        )
                        .clicked();
                    cancel = ui.add(Action::new("Cancel")).clicked();
                });
            });
        });
        if available && (cancel || response.should_close()) {
            self.new_notebook = None;
        } else if create {
            self.request_notebook(ctx);
        } else if choose {
            if let Some(path) = rfd::FileDialog::new()
                .set_title("Choose a location for the new notebook")
                .pick_folder()
            {
                self.choose_parent(ctx, path);
            }
        }
    }
}
