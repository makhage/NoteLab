use super::chrome::{self, Action, Role};
use super::*;

pub(super) enum PinAction {
    Toggle(String),
    Remove(String),
    Move(String, bool),
}
fn action_button(ui: &mut egui::Ui, text: &str, label: String, enabled: bool) -> egui::Response {
    let role = if text == "Remove" {
        Role::Quiet
    } else {
        Role::Secondary
    };
    let response = ui.add_enabled(enabled, Action::new(text).role(role).small());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, enabled, &label));
    response.on_hover_text(label)
}
impl NoteLabApp {
    pub(super) fn pin_ids(&self) -> &[String] {
        self.pin_session
            .as_ref()
            .map(|s| s.settings().ids.as_slice())
            .unwrap_or(&[])
    }
    pub(super) fn change_pin(&mut self, action: PinAction) {
        if self.busy.is_some() {
            return;
        }
        let Some(session) = &mut self.pin_session else {
            return;
        };
        let mut target = session.settings().clone();
        match action {
            PinAction::Toggle(id) => {
                if let Some(index) = target.ids.iter().position(|p| p == &id) {
                    target.ids.remove(index);
                } else if self.snapshot.as_ref().is_some_and(|s| s.note(&id).is_ok()) {
                    target.ids.push(id);
                }
            }
            PinAction::Remove(id) => target.ids.retain(|p| p != &id),
            PinAction::Move(id, up) => {
                if let Some(index) = target.ids.iter().position(|p| p == &id) {
                    let to = if up {
                        index.saturating_sub(1)
                    } else {
                        (index + 1).min(target.ids.len() - 1)
                    };
                    target.ids.swap(index, to);
                }
            }
        }
        if let Err(error) = target.validate() {
            self.notice = Some(error.to_string());
            return;
        }
        session.observe(target);
        self.navigation_reveal = true;
    }
    pub(super) fn pin_request(&mut self) -> Option<preferences::PinWriteRequest> {
        self.pin_session.as_mut()?.request(true)
    }
    pub(super) fn update_pins(&mut self, ctx: &egui::Context) {
        if let Some(request) = self.pin_session.as_mut().and_then(|s| s.request(false)) {
            self.dispatch_preferences(ctx, request);
        }
    }
    pub(super) fn pins_saved(&mut self, receipt: preferences::PinWriteReceipt) {
        if let Some(session) = &mut self.pin_session {
            if let Some(message) = session.accept(receipt) {
                self.notice = Some(message);
            }
        }
    }
    pub(super) fn pin_dialog(&mut self, ctx: &egui::Context) {
        if !self.pin_manager {
            return;
        }
        let mut open = true;
        let mut done = false;
        let mut action = None;
        let mut selected = None;
        let ids = self.pin_ids().to_vec();
        let enabled = self.busy.is_none();
        let free_height = (ctx.screen_rect().height() - 250.0).max(80.0);
        chrome::dialog(
            ctx,
            "pins_window",
            "Arrange pinned notes",
            520.0,
            chrome::Place::Centre,
            Some(&mut open),
            |ui| {
                chrome::note(ui, "Keep useful starting points in the order you prefer.");
                ui.add_space(10.0);
                egui::ScrollArea::vertical()
                    .max_height(free_height)
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 2.0;
                        if ids.is_empty() {
                            ui.label(RichText::new("Nothing is pinned yet.").size(14.5));
                            chrome::note(ui, "Open a note and choose Pin to add it here.");
                        }
                        for (index, id) in ids.iter().enumerate() {
                            ui.push_id(id, |ui| {
                                let note = self.snapshot.as_ref().and_then(|s| s.note(id).ok());
                                let name =
                                    note.map(|n| n.title.as_str()).unwrap_or("unavailable note");
                                ui.allocate_ui_with_layout(
                                    Vec2::new(ui.available_width(), 46.0),
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        if action_button(
                                            ui,
                                            "Remove",
                                            format!("Remove {name} from Pinned"),
                                            enabled,
                                        )
                                        .clicked()
                                        {
                                            action = Some(PinAction::Remove(id.clone()));
                                        }
                                        if action_button(
                                            ui,
                                            "Down",
                                            format!("Move {name} down"),
                                            enabled && index + 1 < ids.len(),
                                        )
                                        .clicked()
                                        {
                                            action = Some(PinAction::Move(id.clone(), false));
                                        }
                                        if action_button(
                                            ui,
                                            "Up",
                                            format!("Move {name} up"),
                                            enabled && index > 0,
                                        )
                                        .clicked()
                                        {
                                            action = Some(PinAction::Move(id.clone(), true));
                                        }
                                        ui.with_layout(
                                            egui::Layout::left_to_right(egui::Align::Center),
                                            |ui| match note {
                                                Some(note) => {
                                                    if chrome::list_row(
                                                        ui,
                                                        false,
                                                        &note.title,
                                                        &note.path,
                                                    )
                                                    .on_hover_text(&note.path)
                                                    .clicked()
                                                    {
                                                        selected = Some(id.clone());
                                                    }
                                                }
                                                None => {
                                                    ui.add_enabled_ui(false, |ui| {
                                                        chrome::list_row(
                                                            ui,
                                                            false,
                                                            "Note unavailable",
                                                            id,
                                                        )
                                                    })
                                                    .inner
                                                    .on_hover_text(id);
                                                }
                                            },
                                        );
                                    },
                                );
                            });
                        }
                    });
                chrome::footer(ui, |ui| {
                    done = ui.add(Action::new("Done").role(Role::Primary)).clicked();
                    if let Some(session) = &self.pin_session {
                        ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                        let failed = session.error.is_some();
                        let status = ui.label(RichText::new(session.status()).size(12.0).color(if failed { red() } else { muted() }));
                        if let Some(error) = &session.error {
                            status.on_hover_text(format!("Pins could not be saved. Reopen the notebook after resolving the storage problem.\n{error}"));
                        }
                    });
                    }
                });
                if let Some(session) = &self.pin_session {
                    if session.error.is_some() {
                        ui.add_space(6.0);
                        ui.label(RichText::new("Pins could not be saved. Reopen the notebook after resolving the storage problem.").size(12.0).color(red()));
                    }
                }
            },
        );
        if let Some(action) = action {
            self.change_pin(action);
        }
        if let Some(id) = selected {
            self.select(&id);
            done = true;
        }
        self.pin_manager = open && !done;
    }
}

#[cfg(test)]
#[path = "desktop_pin_tests.rs"]
mod tests;
