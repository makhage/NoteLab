//! Editor state independent of the UI. Background saves may finish after the user keeps typing.
use crate::Note;
#[cfg(feature = "desktop")]
use std::collections::BTreeMap;

/// The exact unsaved versions written to recovery storage before leaving a notebook.
/// A worker finishing does not imply it protected typing that happened after it started.
#[derive(Clone, Debug, Default)]
#[cfg(feature = "desktop")]
pub(crate) struct DraftCheckpoint(BTreeMap<String, (String, String)>);
#[cfg(feature = "desktop")]
impl DraftCheckpoint {
    pub(crate) fn capture<'a>(buffers: impl Iterator<Item = &'a EditBuffer>) -> Self {
        Self(
            buffers
                .filter(|b| b.dirty())
                .map(|b| {
                    (
                        b.note_id.clone(),
                        (b.base_revision.clone(), crate::revision(&b.text)),
                    )
                })
                .collect(),
        )
    }

    pub(crate) fn covers<'a>(&self, buffers: impl Iterator<Item = &'a EditBuffer>) -> bool {
        buffers.filter(|b| b.dirty()).all(|b| {
            self.0.get(&b.note_id).is_some_and(|(base, text)| {
                base == &b.base_revision && text == &crate::revision(&b.text)
            })
        })
    }
}
#[derive(Clone, Debug)]
pub struct EditBuffer {
    pub note_id: String,
    pub path: String,
    pub title: String,
    pub text: String,
    pub base_revision: String,
    base_text: String,
    pub conflict: bool,
    pub error: Option<String>,
}
impl EditBuffer {
    pub fn from_note(note: &Note) -> Self {
        Self {
            note_id: note.id.clone(),
            path: note.path.clone(),
            title: note.title.clone(),
            text: note.text.to_string(),
            base_revision: note.revision.clone(),
            base_text: note.text.to_string(),
            conflict: false,
            error: None,
        }
    }
    pub fn dirty(&self) -> bool {
        self.text != self.base_text
    }
    pub fn saved(&mut self, note: &Note) {
        // Never replace text here: it may contain typing newer than the submitted save.
        self.base_text = note.text.to_string();
        self.base_revision = note.revision.clone();
        self.path = note.path.clone();
        self.title = note.title.clone();
        self.conflict = false;
        self.error = None;
    }
    pub fn observe(&mut self, note: Option<&Note>) {
        match note {
            Some(n) if n.revision == self.base_revision => {
                // Exact-content renames preserve identity and must update the displayed path,
                // including while local text is dirty. A reappearing base also clears conflict.
                self.path = n.path.clone();
                self.title = n.title.clone();
                if self.conflict {
                    self.conflict = false;
                    self.error = None;
                }
            }
            Some(n) if !self.dirty() || self.text == n.text => {
                *self = Self::from_note(n);
            }
            Some(_) => {
                self.conflict = true;
                self.error = Some(
                    "This note changed outside the editor. Your writing is still here.".into(),
                );
            }
            None => {
                self.conflict = true;
                self.error = Some(
                    "This note is no longer in the folder. Your writing is still here.".into(),
                );
            }
        }
    }
    pub fn recover(note: &Note, text: String, base_revision: String) -> Self {
        let mut buffer = Self::from_note(note);
        buffer.text = text;
        buffer.conflict = buffer.dirty() && note.revision != base_revision;
        if buffer.conflict {
            buffer.base_revision = base_revision;
            buffer.error=Some("The file changed after this recovery draft was written. Save your draft as a new note or reload the file.".into());
        }
        buffer
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn note(text: &str) -> Note {
        Note::new("id".into(), "A.md".into(), text.into())
    }
    #[test]
    fn typing_during_save_survives_completion() {
        let mut b = EditBuffer::from_note(&note("base"));
        b.text = "first edit".into();
        let saved = note(&b.text);
        b.text.push_str(" plus newer typing");
        b.saved(&saved);
        assert_eq!(b.text, "first edit plus newer typing");
        assert!(b.dirty());
        assert_eq!(b.base_revision, saved.revision);
    }
    #[test]
    fn dirty_external_changes_and_deletes_preserve_buffer() {
        let mut b = EditBuffer::from_note(&note("base"));
        b.text = "my edit".into();
        b.observe(Some(&note("other edit")));
        assert!(b.conflict);
        assert_eq!(b.text, "my edit");
        b.observe(None);
        assert_eq!(b.text, "my edit");
    }
    #[test]
    fn clean_external_changes_refresh_without_becoming_unsaved() {
        let mut b = EditBuffer::from_note(&note("base"));
        b.observe(Some(&note("external")));
        assert_eq!(b.text, "external");
        assert!(!b.dirty());
    }
    #[test]
    fn stale_recovery_is_a_conflict() {
        let b = EditBuffer::recover(&note("external"), "draft".into(), note("base").revision);
        assert!(b.conflict && b.dirty());
        assert_eq!(b.text, "draft");
    }
    #[test]
    fn exact_rename_refreshes_path_without_losing_dirty_text() {
        let mut b = EditBuffer::from_note(&note("base"));
        b.text = "my writing".into();
        b.observe(None);
        assert!(b.conflict);
        let renamed = Note::new("id".into(), "Renamed.md".into(), "base".into());
        b.observe(Some(&renamed));
        assert_eq!(b.path, "Renamed.md");
        assert_eq!(b.title, "Renamed");
        assert_eq!(b.text, "my writing");
        assert!(b.dirty());
        assert!(!b.conflict && b.error.is_none());
    }
}
