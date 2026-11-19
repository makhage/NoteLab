//! Bounded, notebook-session navigation. Visits never own or write note text.
use super::*;

const MAX_VISITS: usize = 128;
#[derive(Default)]
pub(super) struct Trail {
    visits: Vec<Visit>,
    at: usize,
    pub(super) restore: Option<f32>,
}
struct Visit {
    id: String,
    mode: Mode,
    offsets: [Option<f32>; 2],
}
// Session slice: each tab keeps its own trail, shown as a page and saved
// with its scroll position.
impl Trail {
    pub(super) fn is_empty(&self) -> bool {
        self.visits.is_empty()
    }
    /// The current visit's scroll position in `mode`.
    pub(super) fn offset(&self, mode: Mode) -> Option<f32> {
        let v = self.visits.get(self.at)?;
        v.offsets[scroll_index(mode)?]
    }
    /// Every visit's note, and whether it is the current one.
    pub(super) fn entries(&self) -> Vec<(String, bool)> {
        self.visits
            .iter()
            .enumerate()
            .map(|(i, v)| (v.id.clone(), i == self.at))
            .collect()
    }
}
fn scroll_index(mode: Mode) -> Option<usize> {
    match mode {
        Mode::Read => Some(0),
        Mode::Write => Some(1),
        Mode::Map => None,
    }
}
impl NoteLabApp {
    pub(super) fn can_visit(&self, id: &str) -> bool {
        self.snapshot.as_ref().is_some_and(|s| s.note(id).is_ok())
            || self.buffers.get(id).is_some_and(EditBuffer::dirty)
    }
    fn remember_mode(&mut self) {
        if let Some(v) = self.trail.visits.get_mut(self.trail.at) {
            v.mode = self.mode;
        }
    }
    pub(super) fn visit(&mut self, id: &str, explicit_reference: bool) {
        if !self.can_visit(id) {
            return;
        }
        self.remember_mode();
        if explicit_reference || self.current.as_deref() != Some(id) {
            if !self.trail.visits.is_empty() {
                self.trail.visits.truncate(self.trail.at + 1);
            }
            self.trail.visits.push(Visit {
                id: id.into(),
                mode: self.mode,
                offsets: [None; 2],
            });
            if self.trail.visits.len() > MAX_VISITS {
                self.trail.visits.remove(0);
            }
            self.trail.at = self.trail.visits.len() - 1;
        }
        self.select_untracked(id);
    }
    /// Editing slice: the note visited most recently before this one
    /// ("Focus on last note"), if it can still open.
    pub(super) fn last_other_note(&self) -> Option<String> {
        let current = self.current.as_deref();
        let at = self.trail.at.min(self.trail.visits.len());
        self.trail.visits[..at]
            .iter()
            .rev()
            .chain(self.trail.visits[at..].iter())
            .map(|v| v.id.as_str())
            .find(|id| Some(*id) != current && self.can_visit(id))
            .map(str::to_owned)
    }
    pub(super) fn trail_scroll(&mut self, id: &str, y: f32) {
        let Some(index) = scroll_index(self.mode) else {
            return;
        };
        if let Some(v) = self.trail.visits.get_mut(self.trail.at) {
            if v.id == id && y.is_finite() {
                v.mode = self.mode;
                v.offsets[index] = Some(y.max(0.0));
            }
        }
    }
    fn trail_allowed(&self) -> bool {
        self.busy.is_none()
            && !self.allow_close
            && !self.search_open
            && self.new_note.is_none()
            && self.new_notebook.is_none()
            && self.leave.is_none()
            && self.leave_after_saves.is_none()
            && self.reload_note.is_none()
            && self.history.is_none()
            && !self.pin_manager
            && !self.recovery_open
            && self.evidence.is_none()
    }
    fn trail_target(&self, forward: bool) -> Option<usize> {
        if forward {
            (self.trail.at + 1..self.trail.visits.len())
                .find(|&i| self.can_visit(&self.trail.visits[i].id))
        } else {
            (0..self.trail.at)
                .rev()
                .find(|&i| self.can_visit(&self.trail.visits[i].id))
        }
    }
    pub(super) fn travel(&mut self, forward: bool) {
        if !self.trail_allowed() {
            return;
        }
        let Some(index) = self.trail_target(forward) else {
            return;
        };
        self.remember_mode();
        let v = &self.trail.visits[index];
        let (id, mode) = (v.id.clone(), v.mode);
        let offset = scroll_index(mode).map(|i| v.offsets[i].unwrap_or(0.0));
        self.select_untracked(&id);
        self.mode = mode;
        self.editor_focus = mode == Mode::Write;
        self.trail.at = index;
        self.trail.restore = offset;
    }
    /// Session slice: go to one visit of the trail (its page).
    pub(super) fn travel_to(&mut self, index: usize) {
        if !self.trail_allowed()
            || index >= self.trail.visits.len()
            || !self.can_visit(&self.trail.visits[index].id)
        {
            return;
        }
        self.remember_mode();
        let v = &self.trail.visits[index];
        let (id, mode) = (v.id.clone(), v.mode);
        let offset = scroll_index(mode).map(|i| v.offsets[i].unwrap_or(0.0));
        self.select_untracked(&id);
        self.mode = mode;
        self.editor_focus = mode == Mode::Write;
        self.trail.at = index;
        self.trail.restore = offset;
    }
    pub(super) fn trail_shortcuts(&mut self, ctx: &egui::Context) {
        if !self.trail_allowed() {
            return;
        }
        // consume_key's logical modifier matcher ignores extra Shift/Alt.
        // Require the exact navigation chord before consuming text input.
        if !ctx.input(|i| {
            i.modifiers.command
                && !i.modifiers.shift
                && !i.modifiers.alt
                && (!i.modifiers.mac_cmd || !i.modifiers.ctrl)
        }) {
            return;
        }
        for (key, forward) in [
            (egui::Key::OpenBracket, false),
            (egui::Key::CloseBracket, true),
        ] {
            if ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, key)) {
                self.travel(forward);
                break;
            }
        }
    }
    pub(super) fn trail_controls(&mut self, ui: &mut egui::Ui) {
        for forward in [false, true] {
            let target = self.trail_target(forward);
            let action = if forward { "Forward" } else { "Back" };
            let shortcut = if forward { "⌘]" } else { "⌘[" };
            let enabled = self.trail_allowed() && target.is_some();
            let response =
                ui.add_enabled(enabled, egui::Button::new("").min_size(Vec2::splat(26.0)));
            response.widget_info(|| {
                egui::WidgetInfo::labeled(egui::WidgetType::Button, enabled, action)
            });
            let c = response.rect.center();
            let d = if forward { 1.0 } else { -1.0 };
            let points = vec![
                c + Vec2::new(-d * 2.5, -4.5),
                c + Vec2::new(d * 2.5, 0.0),
                c + Vec2::new(-d * 2.5, 4.5),
            ];
            ui.painter().add(egui::Shape::line(
                points,
                egui::Stroke::new(
                    1.5,
                    if enabled {
                        ink()
                    } else {
                        muted().gamma_multiply(0.5)
                    },
                ),
            ));
            let destination = target.and_then(|i| {
                let id = &self.trail.visits[i].id;
                self.snapshot
                    .as_ref()
                    .and_then(|s| s.note(id).ok())
                    .map(|n| format!("{}\n{}", n.title, n.path))
                    .or_else(|| {
                        self.buffers
                            .get(id)
                            .map(|b| format!("{}\n{}\nUnsaved writing", b.title, b.path))
                    })
            });
            let tooltip = destination.map_or_else(
                || format!("{action} ({shortcut})"),
                |note| format!("{action} ({shortcut})\n{note}"),
            );
            if response.on_hover_text(tooltip).clicked() {
                self.travel(forward);
            }
        }
    }
}

#[cfg(test)]
#[path = "desktop_trail_tests.rs"]
mod tests;
