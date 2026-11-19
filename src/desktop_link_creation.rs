//! A durable file receipt is not authority to edit a later source buffer.
use super::*;

#[derive(Clone)]
pub(in crate::desktop) struct CreateLinkToken {
    root: PathBuf,
    notebook: u64,
    selection: u64,
    activity: u64,
    last_edit: Instant,
    source: String,
    path: String,
    base_revision: String,
    text_revision: String,
    pending: PendingLink,
    original: String,
    cursor: CCursorRange,
    editor: egui::Id,
}

impl NoteLabApp {
    pub(in crate::desktop) fn begin_link_creation(&mut self, ctx: &egui::Context, path: &str) {
        if !self.links_enabled() || self.link_editor.ime_active {
            return;
        }
        let Some(view) = &self.link_editor.view else {
            return;
        };
        let Some(snapshot) = &self.snapshot else {
            return;
        };
        if self.current.as_deref() != Some(&view.note_id)
            || snapshot.graph_revision != view.graph
            || view.create.as_deref() != Some(path)
        {
            return;
        }
        let Some(vault) = &self.vault else {
            return;
        };
        let Some(buffer) = self.buffers.get(&view.note_id).filter(|b| !b.conflict) else {
            return;
        };
        let Some(note) = snapshot.note(&view.note_id).ok() else {
            return;
        };
        if note.path != buffer.path || note.revision != buffer.base_revision {
            return;
        }
        let Some(cursor) = egui::text_edit::TextEditState::load(ctx, view.editor)
            .and_then(|s| s.cursor.char_range())
            .filter(|c| c.primary.index == c.secondary.index)
        else {
            return;
        };
        if pending_link(&buffer.text, cursor.primary.index).as_ref() != Some(&view.pending)
            || crate::linking::create_path_suggestion(snapshot, &view.note_id, &view.pending)
                .as_deref()
                != Some(path)
        {
            return;
        }
        let token = CreateLinkToken {
            root: vault.root().into(),
            notebook: self.notebook_epoch,
            selection: self.selection_epoch,
            activity: self.editor_activity,
            last_edit: self.last_edit,
            source: view.note_id.clone(),
            path: note.path.clone(),
            base_revision: buffer.base_revision.clone(),
            text_revision: crate::revision(&buffer.text),
            pending: view.pending.clone(),
            original: buffer.text[view.pending.bytes.clone()].into(),
            cursor,
            editor: view.editor,
        };
        self.show_new(None, None, None);
        let form = self.new_note.as_mut().unwrap();
        form.path = path.into();
        form.link = Some(token);
        self.link_editor = Default::default();
        ctx.request_repaint();
    }

    pub(in crate::desktop) fn validate_link_creation_path(
        &self,
        token: &CreateLinkToken,
        path: &str,
    ) -> crate::Result<()> {
        let snapshot = self
            .snapshot
            .as_ref()
            .ok_or_else(|| crate::Error::Invalid("Open the source notebook first".into()))?;
        if self.notebook_epoch != token.notebook
            || self.vault.as_ref().is_none_or(|v| v.root() != token.root)
        {
            return Err(crate::Error::Invalid(
                "The source notebook changed; reopen Create from your writing".into(),
            ));
        }
        crate::linking::prospective_markdown_link(
            snapshot,
            &token.source,
            path,
            token.pending.label.as_deref(),
        )
        .map(|_| ())
    }

    fn complete_created_link(
        &mut self,
        ctx: &egui::Context,
        token: CreateLinkToken,
        target: &str,
    ) -> Result<(), String> {
        let stale = || {
            "Your source context changed. The new file is kept; your writing is unchanged."
                .to_owned()
        };
        if !self.links_enabled()
            || self.current.as_deref() != Some(&token.source)
            || self.notebook_epoch != token.notebook
            || self.selection_epoch != token.selection
            || self.editor_activity != token.activity
            || self.last_edit != token.last_edit
            || self.vault.as_ref().is_none_or(|v| v.root() != token.root)
            || ctx.input(|i| {
                i.events.iter().any(|e| {
                    matches!(
                        e,
                        egui::Event::Text(_)
                            | egui::Event::Paste(_)
                            | egui::Event::Cut
                            | egui::Event::Ime(_)
                            | egui::Event::Key { pressed: true, .. }
                            | egui::Event::PointerButton { .. }
                    )
                })
            })
        {
            return Err(stale());
        }
        let snapshot = self.snapshot.as_ref().ok_or_else(stale)?;
        let source = snapshot.note(&token.source).map_err(|_| stale())?;
        let buffer = self.buffers.get(&token.source).ok_or_else(stale)?;
        if buffer.conflict
            || source.path != token.path
            || buffer.path != token.path
            || source.revision != token.base_revision
            || buffer.base_revision != token.base_revision
            || crate::revision(&buffer.text) != token.text_revision
            || buffer.text.get(token.pending.bytes.clone()) != Some(token.original.as_str())
        {
            return Err(stale());
        }
        let state = egui::text_edit::TextEditState::load(ctx, token.editor).ok_or_else(stale)?;
        if state.cursor.char_range() != Some(token.cursor)
            || pending_link(&buffer.text, token.cursor.primary.index).as_ref()
                != Some(&token.pending)
        {
            return Err(stale());
        }
        // The new snapshot's graph revision intentionally differs. Validate
        // the actual stable target and current path collisions instead.
        // Links slice: written in the notebook's link format.
        let link = crate::link_format::note_link(
            snapshot,
            &token.source,
            self.notebook_settings.link_style(),
            &crate::link_format::LinkRequest {
                target_id: target,
                fragment: crate::link_format::Fragment::None,
                label: token.pending.label.as_deref(),
                embed: false,
            },
        )
        .map_err(|e| e.to_string())?;
        let caret = token.pending.bytes.start + link.len();
        if !self.replace_link_range(
            ctx,
            &token.source,
            token.editor,
            state,
            token.cursor,
            token.pending.bytes,
            &link,
            caret,
        ) {
            return Err(
                "The new file is kept, but the link could not fit in the source note.".into(),
            );
        }
        self.link_editor = Default::default();
        Ok(())
    }

    /// Called after this frame's document input, so typing/cursor changes
    /// arriving in the same frame as the receipt can invalidate continuation.
    pub(in crate::desktop) fn finish_created_link(&mut self, ctx: &egui::Context) {
        let Some((token, id, path, warning)) = self.created_link.take() else {
            return;
        };
        let same_notebook = self.notebook_epoch == token.notebook
            && self.vault.as_ref().is_some_and(|v| v.root() == token.root);
        let location = token.root.join(&path);
        let message = match self.complete_created_link(ctx, token, &id) {
            Ok(()) => {
                format!("Created {path} and added its link. Save this source note when ready.")
            }
            Err(reason) if !same_notebook => format!(
                "Created {}. {reason} Open its original notebook to find it.",
                location.display()
            ),
            Err(reason) => format!("Created {path}. {reason} Find the new note in Search."),
        };
        self.notice = Some(warning.map_or(message.clone(), |w| format!("{message}. {w}")));
    }
}
