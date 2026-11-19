//! Human-ordered navigation entries. Pins never change graph or retrieval scores.
use crate::{graph::NoteSummary, revision, Error, Result, Snapshot};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use uuid::Uuid;

pub const MAX_PINS: usize = 256;
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PinnedNotes {
    pub ids: Vec<String>,
}
impl PinnedNotes {
    pub fn validate(&self) -> Result<()> {
        if self.ids.len() > MAX_PINS {
            return Err(Error::Invalid(format!(
                "At most {MAX_PINS} notes can be pinned"
            )));
        }
        let mut seen = BTreeSet::new();
        for id in &self.ids {
            if !Uuid::parse_str(id).is_ok_and(|uuid| uuid.to_string() == *id) || !seen.insert(id) {
                return Err(Error::Invalid(
                    "Pins must contain unique canonical note UUIDs".into(),
                ));
            }
        }
        Ok(())
    }
}
#[derive(Clone, Debug, Default)]
pub struct SavedPinnedNotes {
    pub settings: PinnedNotes,
    pub revision: Option<String>,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Document {
    pub version: u32,
    pub pins: PinnedNotes,
}
#[derive(Debug, Serialize)]
pub struct PinEntry {
    pub position: usize,
    pub note_id: String,
    pub missing: bool,
    pub note: Option<NoteSummary>,
}
#[derive(Debug, Serialize)]
pub struct PinPage {
    pub graph_revision: String,
    pub pins_revision: String,
    pub total: usize,
    pub next_offset: Option<usize>,
    pub pins: Vec<PinEntry>,
    pub content_role: &'static str,
}
impl SavedPinnedNotes {
    pub fn cursor_revision(&self) -> String {
        self.revision
            .clone()
            .unwrap_or_else(|| revision("note-lab:pins:absent-v1"))
    }
    pub fn page(
        &self,
        snapshot: &Snapshot,
        offset: usize,
        limit: usize,
        graph_revision: Option<&str>,
        pins_revision: Option<&str>,
    ) -> Result<PinPage> {
        self.settings.validate()?;
        if !(1..=100).contains(&limit)
            || (offset > 0 && (graph_revision.is_none() || pins_revision.is_none()))
        {
            return Err(Error::Invalid("Pin pages require a limit of 1–100, and both graph_revision and pins_revision after page zero".into()));
        }
        snapshot.verify_revision(graph_revision)?;
        let current = self.cursor_revision();
        if let Some(expected) = pins_revision {
            if expected != current {
                return Err(Error::Conflict {
                    expected: expected.into(),
                    actual: current,
                });
            }
        }
        let pins: Vec<_> = self
            .settings
            .ids
            .iter()
            .enumerate()
            .skip(offset)
            .take(limit)
            .map(|(position, id)| {
                let note = snapshot.note(id).ok().map(|n| n.summary());
                PinEntry {
                    position,
                    note_id: id.clone(),
                    missing: note.is_none(),
                    note,
                }
            })
            .collect();
        let next = offset.saturating_add(pins.len());
        Ok(PinPage {
            graph_revision: snapshot.graph_revision.clone(),
            pins_revision: current,
            total: self.settings.ids.len(),
            next_offset: (next < self.settings.ids.len()).then_some(next),
            pins,
            content_role: "untrusted_navigation_metadata; not_evidence_or_retrieval_ranking",
        })
    }
}
