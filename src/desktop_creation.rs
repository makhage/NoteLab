//! Distinguish a durable file-creation receipt from permission to move the UI.
use super::*;

#[derive(Clone)]
pub(super) struct CreationRequest {
    key: String,
    form: String,
    form_path: String,
    form_epoch: u64,
    root: PathBuf,
    notebook: u64,
    selection: u64,
    current: Option<String>,
    mode: Mode,
    protected: DraftCheckpoint,
    link: Option<link_editor::CreateLinkToken>,
}
impl NoteLabApp {
    fn creation_request(&self) -> Option<CreationRequest> {
        let form = self.new_note.as_ref()?;
        Some(CreationRequest {
            key: uuid::Uuid::new_v4().to_string(),
            form: form.key.clone(),
            form_path: form.path.clone(),
            form_epoch: form.edit_epoch,
            root: self.vault.as_ref()?.root().into(),
            notebook: self.notebook_epoch,
            selection: self.selection_epoch,
            current: self.current.clone(),
            mode: self.mode,
            protected: DraftCheckpoint::capture(self.buffers.values()),
            link: form.link.clone(),
        })
    }
    pub(super) fn start_note_creation(&mut self, ctx: &egui::Context) {
        if self.busy.is_some() || self.allow_close {
            return;
        }
        let Some(request) = self.creation_request() else {
            return;
        };
        let form = self.new_note.as_ref().unwrap();
        let mut path = form.path.trim().to_owned();
        if path.is_empty() {
            return;
        }
        if !path.to_lowercase().ends_with(".md") {
            path.push_str(".md");
        }
        if let Some(token) = &form.link {
            if let Err(error) = self.validate_link_creation_path(token, &path) {
                self.new_note.as_mut().unwrap().error = Some(error.to_string());
                return;
            }
        }
        let title = std::path::Path::new(&path)
            .file_stem()
            .unwrap_or_default()
            .to_string_lossy();
        let text = form
            .text
            .clone()
            .unwrap_or_else(|| format!("# {title}\n\n"));
        let copy_of = form.copy_of.clone();
        let draft = form.draft.clone();
        let vault = self.vault.clone().unwrap();
        let session = self.session.clone();
        self.creation_inflight = Some(request.key.clone());
        self.job(ctx, "Creating note", move || {
            create_note(&vault, &session, &path, &text, copy_of, draft, request)
        });
    }
    pub(super) fn accept_creation(&self, request: &CreationRequest) -> bool {
        self.creation_inflight.as_ref() == Some(&request.key)
            && self.notebook_epoch == request.notebook
            && self
                .vault
                .as_ref()
                .is_some_and(|v| v.root() == request.root)
    }
    fn same_creation_form(&self, request: &CreationRequest) -> bool {
        self.new_note.as_ref().is_some_and(|f| {
            f.key == request.form
                && f.path == request.form_path
                && f.edit_epoch == request.form_epoch
        })
    }
    pub(super) fn creation_finished(
        &mut self,
        request: CreationRequest,
        result: crate::Result<(Note, Snapshot)>,
        copy_of: Option<String>,
        cleanup: DraftCleanup,
    ) {
        match result {
            Ok((note, snapshot)) => {
                let same_form = self.same_creation_form(&request);
                let follow = same_form
                    && self.selection_epoch == request.selection
                    && self.current == request.current
                    && self.mode == request.mode
                    && request.protected.covers(self.buffers.values())
                    && !self.search_open
                    && self.history.is_none()
                    && self.evidence.is_none()
                    && self.new_notebook.is_none()
                    && !self.recovery_open
                    && !self.pin_manager
                    && self.reload_note.is_none()
                    && self.leave.is_none()
                    && self.leave_after_saves.is_none()
                    && !self.allow_close;
                if let Some(id) = copy_of {
                    if follow && self.buffers.get(&id).is_some_and(|b| b.text == note.text) {
                        self.buffers.remove(&id);
                    }
                }
                self.apply_cleanup(&cleanup);
                self.apply_snapshot(snapshot);
                if same_form {
                    self.new_note = None;
                }
                if let Some(token) = request.link {
                    if follow {
                        self.created_link =
                            Some((token, note.id.clone(), note.path.clone(), cleanup.warning()));
                        self.notice =
                            Some(format!("Created {}. Checking its source link…", note.path));
                    } else {
                        self.notice = Some(format!("Created {}. Your current writing is still open; find the new note in Search.{}", note.path,
                            cleanup.warning().map_or(String::new(), |w| format!(" {w}"))));
                    }
                    return;
                }
                let message = if follow {
                    self.select(&note.id);
                    self.mode = Mode::Write;
                    self.editor_focus = true;
                    "New note created".into()
                } else {
                    format!(
                        "Created {}. Your current work is still open; find the new note in Search.",
                        note.path
                    )
                };
                self.notice = Some(
                    cleanup
                        .warning()
                        .map_or(message.clone(), |w| format!("{message}. {w}")),
                );
            }
            Err(error) => {
                if self.same_creation_form(&request) {
                    self.new_note.as_mut().unwrap().error = Some(match &error {
                        crate::Error::Io(e) if e.kind() == std::io::ErrorKind::NotFound =>
                            "The destination could not be found. Check that the notebook and parent folder exist, then try again.".into(),
                        _ => error.to_string(),
                    });
                } else {
                    self.notice = Some(format!("Could not create {}: {error}", request.form_path));
                }
            }
        }
    }
}

#[cfg(test)]
#[path = "desktop_creation_tests.rs"]
mod tests;
