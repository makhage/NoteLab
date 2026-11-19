//! "Mentioned in" for the Connections rail: notes that name the current note
//! without linking to it, each with a Link action that turns the first
//! mention into a verified wiki link (one revision-checked save).
use super::*;
use crate::mentions::{link_mention, unlinked_mentions, Mention};
use chrome::{Action, Role};

/// Find mentions as soon as a note opens in notebooks up to this size;
/// larger ones search when asked.
const AUTO_NOTES: usize = 3_000;
const LIMIT: usize = 50;

#[derive(Clone, Default)]
struct Found {
    graph_revision: String,
    note_id: String,
    mentions: Option<std::sync::Arc<Vec<Mention>>>,
}

fn key() -> egui::Id {
    egui::Id::new("unlinked_mentions")
}

/// What the reader chose in the section.
pub(super) enum MentionAction {
    Open(String),
    Link(String, std::ops::Range<usize>),
}

/// Draw the section; returns what the reader chose.
pub(super) fn section(ui: &mut egui::Ui, s: &Snapshot, id: &str) -> Option<MentionAction> {
    let ctx = ui.ctx().clone();
    let mut found: Found = ctx.data(|d| d.get_temp(key())).unwrap_or_default();
    if found.graph_revision != s.graph_revision || found.note_id != id {
        found = Found {
            graph_revision: s.graph_revision.clone(),
            note_id: id.to_owned(),
            mentions: (s.notes.len() <= AUTO_NOTES)
                .then(|| std::sync::Arc::new(unlinked_mentions(s, id, LIMIT))),
        };
        ctx.data_mut(|d| d.insert_temp(key(), found.clone()));
    }
    let mut action = None;
    ui.horizontal(|ui| {
        ui.label(RichText::new("Mentioned in").size(12.5).color(muted()));
        if let Some(m) = &found.mentions {
            chrome::badge(ui, m.len());
        }
    });
    ui.add_space(2.0);
    let Some(mentions) = found.mentions.clone() else {
        if ui
            .add(
                Action::new("Find unlinked mentions")
                    .role(Role::Quiet)
                    .small(),
            )
            .clicked()
        {
            found.mentions = Some(std::sync::Arc::new(unlinked_mentions(s, id, LIMIT)));
            ctx.data_mut(|d| d.insert_temp(key(), found));
        }
        return None;
    };
    if mentions.is_empty() {
        ui.label(
            RichText::new("No other note names this one without linking it.")
                .size(13.0)
                .color(muted()),
        );
    }
    for m in mentions.iter() {
        let Ok(n) = s.note(&m.source_id) else {
            continue;
        };
        ui.spacing_mut().item_spacing.y = 2.0;
        ui.horizontal(|ui| {
            if ui
                .link(RichText::new(&n.title).size(14.0).color(blue()))
                .on_hover_text(&n.path)
                .clicked()
            {
                action = Some(MentionAction::Open(n.id.clone()));
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .add(
                        Action::new("Link")
                            .role(Role::Secondary)
                            .small()
                            .tooltip("Turn the first mention into a link to this note"),
                    )
                    .clicked()
                {
                    action = Some(MentionAction::Link(n.id.clone(), m.ranges[0].clone()));
                }
            });
        });
        ui.add(egui::Label::new(RichText::new(&m.excerpt).size(12.0).color(muted())).wrap());
        ui.spacing_mut().item_spacing.y = 6.0;
        ui.add_space(8.0);
    }
    if mentions.len() >= LIMIT {
        chrome::note(ui, &format!("Showing the first {LIMIT}."));
    }
    action
}

impl NoteLabApp {
    /// Link one mention in `source` to the current note, as a guarded save.
    pub(super) fn link_mention_in(
        &mut self,
        ctx: &egui::Context,
        source: &str,
        range: std::ops::Range<usize>,
    ) {
        let (Some(s), Some(target), Some(v)) = (
            self.snapshot.clone(),
            self.current.clone(),
            self.vault.clone(),
        ) else {
            return;
        };
        if self.busy.is_some() {
            self.notice = Some("Wait for the current operation to finish.".into());
            return;
        }
        let Ok(note) = s.note(source) else {
            return;
        };
        if self.buffers.get(source).is_some_and(EditBuffer::dirty) {
            self.notice = Some(format!("Save your writing in {} first.", note.title));
            return;
        }
        let Some(text) = link_mention(&s, source, &target, range) else {
            self.notice = Some(format!(
                "Could not make an unambiguous link to this note from {}.",
                note.title
            ));
            return;
        };
        let (source, revision, title) =
            (source.to_owned(), note.revision.clone(), note.title.clone());
        self.job(ctx, "Linking", move || {
            AppEvent::FileOp(super::file_ops::Outcome::Linked {
                result: v
                    .save_and_snapshot(&source, &revision, &text)
                    .map(|(_, s)| s),
                title,
            })
        });
    }
}
