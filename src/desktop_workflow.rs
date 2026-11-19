//! Workflow slice: templates with `{{date:…}}` patterns and merged
//! properties, inserting the date or time, unique notes and links to them,
//! extracting a heading into its own note, merging at the top or bottom,
//! file recovery (retention, clearing, deleted notes' history), pinned and
//! recent palette commands, and a workspaces manager. Canvas and Bases
//! follow-ups live in `desktop_canvas_more.rs` and `desktop_bases_more.rs`;
//! their palette entries and background results pass through here.
//!
//! Every change to a note is one `apply_edit` (undoable) or a guarded,
//! revision-checked `Vault` call off the UI thread, and each says what it did.
use super::chrome::{self, Action, Role};
use super::daily::Extract;
use super::palette::{Command, Entry};
use super::*;
use crate::settings::{clean_folder, Settings};
use crate::storage::{Attached, DeletedNote, HistoryEntry, HistoryVersion};
use crate::workflow as wf;

/// Saved copies are tidied at most this often while a notebook is open.
const PRUNE_EVERY: Duration = Duration::from_secs(3600);
/// Deleted notes listed per page.
const DELETED_PER_PAGE: usize = 12;

/// The workflow slice's palette actions.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Act {
    InsertDate,
    InsertTime,
    UniqueLink,
    ExtractHeading,
    DeletedHistory,
    Workspaces,
    CanvasExport,
    CanvasJump,
    CanvasAlign(crate::canvas_ops::Align),
    CanvasDistribute(bool),
    CanvasReadOnly,
    CanvasDuplicate,
    BaseNewNote,
    /// Copy the table: as Markdown (true) or tab-separated text.
    BaseCopy(bool),
    BaseCsv,
}

/// Results of the slice's background work.
pub(super) enum Event {
    DeletedListed {
        key: u64,
        result: crate::Result<Vec<DeletedNote>>,
    },
    DeletedVersions {
        key: u64,
        note_id: String,
        result: crate::Result<Vec<HistoryEntry>>,
    },
    DeletedRead {
        key: u64,
        result: crate::Result<HistoryVersion>,
    },
    Restored {
        result: crate::Result<(Note, Snapshot)>,
    },
    Cleared(crate::Result<usize>),
    /// A canvas text card became a note.
    CardConverted {
        board: String,
        card: String,
        result: crate::Result<(Note, Snapshot)>,
    },
    /// A file written into the attachments folder (canvas PNG, table CSV).
    Exported {
        what: String,
        result: crate::Result<Attached>,
    },
    /// A note made from a base's view.
    BaseNote {
        result: crate::Result<(Note, Snapshot)>,
    },
}

#[derive(Default)]
pub(super) struct State {
    /// Palette commands run this session, latest first.
    recent: Vec<String>,
    prune: Prune,
    deleted: Option<Deleted>,
    manager: Option<Manager>,
    /// The workspace last loaded or saved from the manager.
    active_workspace: Option<String>,
    next_key: u64,
    /// Pinned command ids and their titles, for the settings page.
    pinned_titles: (Vec<String>, Vec<String>),
}
impl State {
    /// Whether one of the slice's dialogs is showing (the palette waits).
    pub(super) fn dialog_open(&self) -> bool {
        self.deleted.is_some() || self.manager.is_some()
    }
}

#[derive(Default)]
struct Prune {
    key: Option<(PathBuf, u64, wf::Retention)>,
    last: Option<Instant>,
    inflight: Option<mpsc::Receiver<crate::Result<usize>>>,
    status: Option<String>,
}

/// The deleted notes' history dialog.
struct Deleted {
    key: u64,
    notes: Vec<DeletedNote>,
    page: usize,
    chosen: Option<String>,
    versions: Vec<HistoryEntry>,
    selected: Option<HistoryVersion>,
    error: Option<String>,
    loading: bool,
}

/// The workspaces manager.
#[derive(Default)]
struct Manager {
    renaming: Option<(String, String)>,
    deleting: Option<String>,
    error: Option<String>,
}

/// What a settings page asks the app to do.
pub(super) enum PageAction {
    ClearHistory,
}

/// What the Workflow settings page shows besides the settings.
pub(super) struct PageStatus {
    tidy: String,
    /// Titles of the pinned commands, in pinned order.
    pinned: Vec<String>,
}

fn char_to_byte(text: &str, c: usize) -> usize {
    text.char_indices().nth(c).map_or(text.len(), |(i, _)| i)
}

impl NoteLabApp {
    // ------------------------------------------------------------ frames

    /// Each frame: tidy saved history when the policy asks, take results.
    pub(super) fn update_workflow(&mut self, ctx: &egui::Context) {
        let state = &mut self.workflow.prune;
        if let Some(rx) = &state.inflight {
            match rx.try_recv() {
                Ok(result) => {
                    state.inflight = None;
                    state.status = Some(match result {
                        Ok(0) => "Saved history is tidy.".into(),
                        Ok(n) => {
                            format!("Removed {n} saved copies the history settings no longer keep.")
                        }
                        Err(crate::Error::Busy) => {
                            state.last = None;
                            state.key = None;
                            "Saved history will be tidied in a moment.".into()
                        }
                        Err(e) => format!("Saved history could not be tidied: {e}"),
                    });
                }
                Err(mpsc::TryRecvError::Empty) => return,
                Err(mpsc::TryRecvError::Disconnected) => state.inflight = None,
            }
        }
        let Some(vault) = self.vault.clone() else {
            return;
        };
        if !self
            .notebook_settings
            .ready_for(vault.root(), self.notebook_epoch)
        {
            return;
        }
        let r = &self.notebook_settings.settings.recovery;
        let policy = wf::Retention {
            interval_minutes: r
                .interval_minutes
                .min(crate::settings_workflow::MAX_INTERVAL_MINUTES),
            keep_days: r.keep_days.min(crate::settings_workflow::MAX_KEEP_DAYS),
        };
        let key = (vault.root().to_path_buf(), self.notebook_epoch, policy);
        let state = &mut self.workflow.prune;
        let due = state.key.as_ref() != Some(&key)
            || state.last.is_none_or(|t| t.elapsed() >= PRUNE_EVERY);
        if !due {
            return;
        }
        state.key = Some(key);
        state.last = Some(Instant::now());
        if !policy.active() {
            return;
        }
        let (tx, rx) = mpsc::channel();
        let gate = self.io_gate.clone();
        let repaint = ctx.clone();
        std::thread::spawn(move || {
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_secs());
            let result = {
                let _guard = gate.lock().unwrap_or_else(|e| e.into_inner());
                vault.prune_history(policy, now)
            };
            let _ = tx.send(result);
            repaint.request_repaint();
        });
        self.workflow.prune.inflight = Some(rx);
    }

    /// The slice's dialogs.
    pub(super) fn workflow_dialogs(&mut self, ctx: &egui::Context) {
        self.deleted_dialog(ctx);
        self.workspaces_dialog(ctx);
        super::canvas_view::jump_dialog(self, ctx);
        self.base_new_note_dialog(ctx);
    }

    pub(super) fn workflow_event(&mut self, ctx: &egui::Context, event: Event) {
        match event {
            Event::DeletedListed { key, result } => {
                if let Some(d) = self.workflow.deleted.as_mut().filter(|d| d.key == key) {
                    d.loading = false;
                    match result {
                        Ok(notes) => d.notes = notes,
                        Err(e) => d.error = Some(e.to_string()),
                    }
                }
            }
            Event::DeletedVersions {
                key,
                note_id,
                result,
            } => {
                if let Some(d) = self.workflow.deleted.as_mut().filter(|d| d.key == key) {
                    d.loading = false;
                    if d.chosen.as_deref() == Some(note_id.as_str()) {
                        match result {
                            Ok(v) => d.versions = v,
                            Err(e) => d.error = Some(e.to_string()),
                        }
                    }
                }
            }
            Event::DeletedRead { key, result } => {
                if let Some(d) = self.workflow.deleted.as_mut().filter(|d| d.key == key) {
                    d.loading = false;
                    match result {
                        Ok(v) => d.selected = Some(v),
                        Err(e) => d.error = Some(e.to_string()),
                    }
                }
            }
            Event::Restored { result } => match result {
                Ok((note, snapshot)) => {
                    self.workflow.deleted = None;
                    self.apply_snapshot(snapshot);
                    self.select(&note.id);
                    self.notice = Some(format!(
                        "Restored a saved copy as {}. Its earlier history stays under Deleted notes.",
                        note.path
                    ));
                }
                Err(e) => {
                    if let Some(d) = self.workflow.deleted.as_mut() {
                        d.error = Some(format!("Not restored: {e}"));
                    } else {
                        self.notice = Some(format!("The note was not restored: {e}"));
                    }
                }
            },
            Event::Cleared(result) => {
                self.notice = Some(match result {
                    Ok(0) => "There was no saved history to clear.".into(),
                    Ok(n) => format!("Cleared saved history: removed {n} saved copies."),
                    Err(e) => format!("Saved history was not cleared: {e}"),
                });
            }
            Event::CardConverted {
                board,
                card,
                result,
            } => self.canvas_card_converted(ctx, board, card, result),
            Event::Exported { what, result } => {
                self.notice = Some(match result {
                    Ok(a) => format!("Exported {what} as {}.", a.path),
                    Err(e) => format!("{what} was not exported: {e}"),
                });
            }
            Event::BaseNote { result } => match result {
                Ok((note, snapshot)) => {
                    self.apply_snapshot(snapshot);
                    self.notice = Some(format!(
                        "Made {} with this view's properties; it shows in the view now.",
                        note.path
                    ));
                }
                Err(e) => self.notice = Some(format!("The note was not made: {e}")),
            },
        }
    }

    // ------------------------------------------------------------ palette

    /// Palette entries for the slice's actions.
    pub(super) fn workflow_entries(&mut self, ctx: &egui::Context) -> Vec<Entry> {
        let busy = self
            .busy
            .is_some()
            .then_some("Wait for the current operation to finish");
        let no_note = self.current.is_none().then_some("Open a note first");
        let writing = no_note
            .or(busy)
            .or((self.mode != Mode::Write).then_some("Switch to Write view to insert"));
        let entry = |act, title: &str, unavailable| Entry {
            command: Command::Workflow(act),
            title: title.to_owned(),
            shortcut: "",
            unavailable,
        };
        let mut out = vec![
            entry(Act::InsertDate, "Insert current date", writing),
            entry(Act::InsertTime, "Insert current time", writing),
            entry(Act::UniqueLink, "Insert link to new unique note", writing),
            entry(
                Act::ExtractHeading,
                "Extract this heading to a new note",
                no_note.or(busy).or((self.mode != Mode::Write)
                    .then_some("Switch to Write view and put the caret in a section")),
            ),
            entry(
                Act::DeletedHistory,
                "Browse saved history of deleted notes",
                busy,
            ),
            entry(Act::Workspaces, "Manage workspaces…", None),
        ];
        out.extend(self.canvas_entries(ctx));
        out.extend(self.base_more_entries(ctx));
        out
    }

    pub(super) fn run_workflow(&mut self, ctx: &egui::Context, act: Act) {
        match act {
            Act::InsertDate => self.insert_now(ctx, false),
            Act::InsertTime => self.insert_now(ctx, true),
            Act::UniqueLink => self.unique_note(ctx, true),
            Act::ExtractHeading => self.extract_heading(ctx),
            Act::DeletedHistory => self.show_deleted_history(ctx),
            Act::Workspaces => self.workflow.manager = Some(Manager::default()),
            Act::CanvasExport
            | Act::CanvasJump
            | Act::CanvasAlign(_)
            | Act::CanvasDistribute(_)
            | Act::CanvasReadOnly
            | Act::CanvasDuplicate => self.run_canvas_act(ctx, act),
            Act::BaseNewNote | Act::BaseCopy(_) | Act::BaseCsv => self.run_base_act(ctx, act),
        }
    }

    /// The palette's entries in the order to show them (pinned, recent,
    /// the rest), with each entry's id and whether it is pinned.
    pub(super) fn palette_arrange(
        &mut self,
        ctx: &egui::Context,
        entries: Vec<Entry>,
    ) -> (Vec<Entry>, Vec<(Command, String, bool)>) {
        let canvases = self.canvas_list(ctx);
        let workspaces = self.workspace_names(ctx);
        let bases = self.base_list(ctx);
        let notes = self.snapshot.clone();
        let ids: Vec<String> = entries
            .iter()
            .map(|e| {
                super::hotkeys::command_id(
                    e.command,
                    notes.as_ref().map(|s| s.notes.as_slice()),
                    &canvases,
                    &workspaces,
                    &bases,
                )
            })
            .collect();
        let pinned = &self.notebook_settings.settings.palette.pinned;
        let order = wf::palette_order(&ids, pinned, &self.workflow.recent);
        let mut slots: Vec<Option<Entry>> = entries.into_iter().map(Some).collect();
        let mut out = Vec::with_capacity(slots.len());
        let mut pins = Vec::with_capacity(slots.len());
        for i in order {
            if let Some(e) = slots[i].take() {
                pins.push((e.command, ids[i].clone(), pinned.contains(&ids[i])));
                out.push(e);
            }
        }
        (out, pins)
    }

    /// Pin or unpin a palette command (kept in settings).
    pub(super) fn toggle_pinned(&mut self, ctx: &egui::Context, id: &str) {
        let mut next = self.notebook_settings.settings.clone();
        let pinned = &mut next.palette.pinned;
        if let Some(at) = pinned.iter().position(|p| p == id) {
            pinned.remove(at);
        } else if pinned.len() < crate::settings_workflow::MAX_PINNED {
            pinned.push(id.to_owned());
        } else {
            self.notice = Some(format!(
                "At most {} commands can be pinned; unpin one first.",
                crate::settings_workflow::MAX_PINNED
            ));
            return;
        }
        self.change_settings(ctx, next);
    }

    /// A command run from the palette joins the recent ones.
    pub(super) fn note_recent_command(
        &mut self,
        command: Command,
        pins: &[(Command, String, bool)],
    ) {
        if let Some((_, id, _)) = pins.iter().find(|(c, _, _)| *c == command) {
            wf::note_recent(&mut self.workflow.recent, id);
        }
    }

    // ------------------------------------------------------------ writing

    /// The caret (or selection) in the current note, in characters.
    fn caret_range(&self, ctx: &egui::Context, id: &str) -> Option<(usize, usize)> {
        let b = self.buffers.get(id)?;
        let editor = super::link_editor::editor_id(id);
        Some(
            egui::text_edit::TextEditState::load(ctx, editor)
                .and_then(|st| st.cursor.char_range())
                .map(|r| {
                    let (a, z) = (r.primary.index, r.secondary.index);
                    (a.min(z), a.max(z))
                })
                .unwrap_or_else(|| {
                    let end = b.text.chars().count();
                    (end, end)
                }),
        )
    }

    /// Replace the selection (or insert at the caret) with `snippet`, as
    /// one undoable edit.
    fn insert_at_caret(&mut self, ctx: &egui::Context, snippet: &str) -> bool {
        let Some(id) = self.current.clone() else {
            return false;
        };
        let Some(range) = self.caret_range(ctx, &id) else {
            return false;
        };
        let b = &self.buffers[&id];
        let (from, to) = (
            char_to_byte(&b.text, range.0),
            char_to_byte(&b.text, range.1),
        );
        let text = format!("{}{snippet}{}", &b.text[..from], &b.text[to..]);
        let caret = range.0 + snippet.chars().count();
        self.apply_edit(
            ctx,
            &id,
            super::format::Edit {
                text,
                selection: (caret, caret),
            },
        )
    }

    fn insert_now(&mut self, ctx: &egui::Context, time: bool) {
        let formats = self.notebook_settings.formats();
        let (date, clock) = crate::dates::now();
        let pattern = if time { &formats.time } else { &formats.date };
        let text = crate::date_format::format(pattern, date, clock);
        if self.insert_at_caret(ctx, &text) {
            self.editor_focus = true;
        }
    }

    /// Insert a template at the caret: its placeholders filled, and its
    /// properties merged into the note's (the note's own values stay).
    pub(super) fn insert_template_merged(&mut self, ctx: &egui::Context, index: usize) {
        let (Some(s), Some(id)) = (self.snapshot.clone(), self.current.clone()) else {
            return;
        };
        let Some(template) = s.notes.get(index) else {
            return;
        };
        let Some(range) = self.caret_range(ctx, &id) else {
            return;
        };
        let b = &self.buffers[&id];
        let (today, time) = crate::dates::now();
        let formats = self.notebook_settings.formats();
        let fill =
            |t: &str| wf::fill_template(t, &b.title, today, time, &formats.date, &formats.time);
        let (yaml, body) = wf::split_front_matter(&template.text);
        let snippet = fill(body);
        let (from, to) = (
            char_to_byte(&b.text, range.0),
            char_to_byte(&b.text, range.1),
        );
        let mut text = format!("{}{snippet}{}", &b.text[..from], &b.text[to..]);
        let mut caret = from + snippet.len();
        let mut added = 0;
        if let Some(yaml) = yaml {
            let (merged, at, len) = wf::merge_properties(&text, &fill(yaml));
            if len > 0 {
                added = wf::yaml_entries(&merged[at..at + len]).len();
                if at <= from {
                    caret += len;
                }
                text = merged;
            }
        }
        let caret = text[..caret.min(text.len())].chars().count();
        let title = template.title.clone();
        if self.apply_edit(
            ctx,
            &id,
            super::format::Edit {
                text,
                selection: (caret, caret),
            },
        ) {
            self.notice = Some(match added {
                0 => format!("Inserted the template {title}."),
                1 => format!("Inserted the template {title} and added 1 property."),
                n => format!("Inserted the template {title} and added {n} properties."),
            });
        }
    }

    /// A new unique note (named by the prefix pattern, in the unique-notes
    /// folder, from its template); with `link`, a link to it goes in at
    /// the caret once it exists, and the current note stays open.
    pub(super) fn unique_note(&mut self, ctx: &egui::Context, link: bool) {
        let Some(s) = self.snapshot.clone() else {
            return;
        };
        let u = self.notebook_settings.settings.unique_notes.clone();
        let (date, time) = crate::dates::now();
        let stem = wf::unique_stem(&u.prefix, date, time);
        let folder = match clean_folder(&u.folder) {
            Ok(f) if !f.is_empty() => f,
            _ => self.new_note_folder().trim_end_matches('/').to_owned(),
        };
        let taken: std::collections::HashSet<String> =
            s.notes.iter().map(|n| n.path.to_lowercase()).collect();
        let path = wf::unique_path(&folder, &stem, &taken);
        let formats = self.notebook_settings.formats();
        let wanted = u.template.trim().trim_start_matches('/').to_lowercase();
        let template = (!wanted.is_empty())
            .then(|| {
                s.notes.iter().find(|n| {
                    let p = n.path.to_lowercase();
                    p == wanted || p.strip_suffix(".md") == Some(wanted.as_str())
                })
            })
            .flatten();
        let mut notice = format!("Started {path}.");
        let text = match template {
            Some(t) => wf::fill_template(&t.text, &stem, date, time, &formats.date, &formats.time),
            None => {
                if !wanted.is_empty() {
                    notice.push_str(&format!(
                        " The unique-note template {} was not found, so it starts empty.",
                        u.template
                    ));
                }
                format!("# {stem}\n\n")
            }
        };
        if link {
            let Some(id) = self.current.clone() else {
                return;
            };
            let Some(range) = self.caret_range(ctx, &id) else {
                return;
            };
            let pending = Extract {
                note_id: id.clone(),
                range: (range.1, range.1),
                text: self.buffers[&id].text.clone(),
                path: path.clone(),
                leave: "link".into(),
            };
            ctx.data_mut(|d| d.insert_temp(egui::Id::new("pending_extract"), Some(pending)));
            notice = format!("Made {path} and linked to it here.");
        }
        self.create_file(ctx, path, text, notice);
    }

    /// Move the section of the heading at the caret into a new note named
    /// after the heading; a link (or embed, or nothing, as set) is left in
    /// its place once the note exists, as one undoable edit.
    pub(super) fn extract_heading(&mut self, ctx: &egui::Context) {
        let Some(id) = self.current.clone() else {
            return;
        };
        let Some(range) = self.caret_range(ctx, &id) else {
            return;
        };
        let b = &self.buffers[&id];
        let caret = char_to_byte(&b.text, range.0);
        let Some(section) = wf::heading_section(&b.text, caret) else {
            self.notice = Some("Put the caret under a heading first.".into());
            return;
        };
        let name = wf::note_name(&section.title);
        let folder = b.path.rsplit_once('/').map(|(f, _)| f.to_owned());
        let taken: std::collections::HashSet<String> = self
            .snapshot
            .as_ref()
            .map(|s| s.notes.iter().map(|n| n.path.to_lowercase()).collect())
            .unwrap_or_default();
        let path = std::iter::once(name.clone())
            .chain((2..1000).map(|n| format!("{name} {n}")))
            .map(|stem| match &folder {
                Some(f) => format!("{f}/{stem}.md"),
                None => format!("{stem}.md"),
            })
            .find(|p| !taken.contains(&p.to_lowercase()))
            .unwrap_or_default();
        let content = b.text[section.body..section.range.end].trim();
        let body = if content.is_empty() {
            format!("# {}\n", section.title)
        } else {
            format!("# {}\n\n{content}\n", section.title)
        };
        let whole = &b.text[section.range.clone()];
        let end = section.range.start + whole.trim_end().len();
        let chars = |byte: usize| b.text[..byte].chars().count();
        let leave = self
            .notebook_settings
            .settings
            .composer
            .after_extract
            .clone();
        let pending = Extract {
            note_id: id,
            range: (chars(section.range.start), chars(end)),
            text: b.text.clone(),
            path: path.clone(),
            leave: leave.clone(),
        };
        ctx.data_mut(|d| d.insert_temp(egui::Id::new("pending_extract"), Some(pending)));
        let left = match leave.as_str() {
            "embed" => "an embed",
            "none" => "nothing",
            _ => "a link",
        };
        self.create_file(
            ctx,
            path.clone(),
            body,
            format!(
                "Moved the section “{}” into {path}; {left} is left in its place.",
                section.title
            ),
        );
    }

    /// What extracting leaves behind, as set (link, embed or nothing).
    pub(super) fn extract_leaves(&self) -> String {
        self.notebook_settings
            .settings
            .composer
            .after_extract
            .clone()
    }

    // ------------------------------------------------------------ recovery

    pub(super) fn show_deleted_history(&mut self, ctx: &egui::Context) {
        let Some(vault) = self.vault.clone() else {
            return;
        };
        if self.busy.is_some() {
            self.notice = Some("Wait for the current operation to finish.".into());
            return;
        }
        self.history = None;
        self.workflow.next_key += 1;
        let key = self.workflow.next_key;
        self.workflow.deleted = Some(Deleted {
            key,
            notes: Vec::new(),
            page: 0,
            chosen: None,
            versions: Vec::new(),
            selected: None,
            error: None,
            loading: true,
        });
        self.job(ctx, "Looking for deleted notes", move || {
            AppEvent::Workflow(Event::DeletedListed {
                key,
                result: vault.deleted_histories(),
            })
        });
    }

    fn deleted_dialog(&mut self, ctx: &egui::Context) {
        let Some(mut d) = self.workflow.deleted.take() else {
            return;
        };
        let available = self.busy.is_none();
        let mut open = true;
        let mut choose: Option<String> = None;
        let mut read: Option<String> = None;
        let mut restore = false;
        let mut copy: Option<String> = None;
        let taken: std::collections::HashSet<String> = self
            .snapshot
            .as_ref()
            .map(|s| s.notes.iter().map(|n| n.path.to_lowercase()).collect())
            .unwrap_or_default();
        chrome::dialog(
            ctx,
            "deleted_history_window",
            "Deleted notes",
            720.0,
            chrome::Place::Centre,
            Some(&mut open),
            |ui| {
                chrome::note(
                    ui,
                    "Notes no longer in this notebook whose saved copies are still kept.",
                );
                ui.add_space(8.0);
                if let Some(e) = &d.error {
                    ui.label(RichText::new(e).size(13.0).color(red()));
                }
                if d.loading || !available {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        chrome::note(ui, "Reading saved history…");
                    });
                }
                if !d.loading && d.notes.is_empty() && d.error.is_none() {
                    ui.label(RichText::new("No deleted note has saved copies.").size(14.5));
                }
                let pages = d.notes.len().div_ceil(DELETED_PER_PAGE).max(1);
                d.page = d.page.min(pages - 1);
                ui.spacing_mut().item_spacing.y = 2.0;
                egui::ScrollArea::vertical()
                    .id_salt("deleted_notes")
                    .max_height(200.0)
                    .show(ui, |ui| {
                        for n in d
                            .notes
                            .iter()
                            .skip(d.page * DELETED_PER_PAGE)
                            .take(DELETED_PER_PAGE)
                        {
                            let name = n
                                .path
                                .clone()
                                .unwrap_or_else(|| format!("A note (id {})", &n.note_id[..8]));
                            let detail = format!(
                                "{} saved {} · {}",
                                n.copies,
                                if n.copies == 1 { "copy" } else { "copies" },
                                super::history_view::kept_time(n.newest)
                            );
                            let selected = d.chosen.as_deref() == Some(n.note_id.as_str());
                            let row = ui
                                .add_enabled_ui(available, |ui| {
                                    chrome::list_row(ui, selected, &name, &detail)
                                })
                                .inner;
                            if row.clicked() {
                                choose = Some(n.note_id.clone());
                            }
                        }
                    });
                if pages > 1 {
                    ui.horizontal(|ui| {
                        chrome::note(ui, &format!("Page {} of {pages}", d.page + 1));
                        if ui
                            .add_enabled(d.page > 0, Action::new("Previous").small())
                            .clicked()
                        {
                            d.page -= 1;
                        }
                        if ui
                            .add_enabled(d.page + 1 < pages, Action::new("Next").small())
                            .clicked()
                        {
                            d.page += 1;
                        }
                    });
                }
                if d.chosen.is_some() {
                    ui.add_space(10.0);
                    chrome::field_label(ui, "Saved copies");
                    for v in d.versions.iter().take(40) {
                        let selected = d
                            .selected
                            .as_ref()
                            .is_some_and(|s| s.revision == v.revision);
                        let label = format!(
                            "{} · {} bytes",
                            super::history_view::kept_time(v.retained_unix_seconds),
                            v.bytes
                        );
                        let short: String = v.revision.chars().take(12).collect();
                        let row = ui
                            .add_enabled_ui(available, |ui| {
                                chrome::list_row(ui, selected, &label, &format!("Revision {short}"))
                            })
                            .inner;
                        if row.clicked() {
                            read = Some(v.revision.clone());
                        }
                    }
                }
                if let Some(v) = &d.selected {
                    ui.add_space(8.0);
                    let preview: String = v.text.chars().take(4000).collect();
                    egui::Frame::NONE
                        .fill(rail())
                        .stroke(egui::Stroke::new(1.0, rule()))
                        .corner_radius(8)
                        .inner_margin(egui::Margin::same(10))
                        .show(ui, |ui| {
                            egui::ScrollArea::vertical()
                                .id_salt(("deleted_text", &v.revision))
                                .max_height(150.0)
                                .show(ui, |ui| {
                                    ui.label(
                                        RichText::new(preview).monospace().size(12.5).color(ink()),
                                    );
                                });
                        });
                }
                chrome::footer(ui, |ui| {
                    if let Some(v) = &d.selected {
                        restore = ui
                            .add_enabled(
                                available,
                                Action::new("Restore as a new note").role(Role::Primary),
                            )
                            .clicked();
                        if ui
                            .add_enabled(available, Action::new("Copy into a new note…"))
                            .clicked()
                        {
                            copy = Some(v.text.clone());
                        }
                    }
                });
            },
        );
        let escape = ctx.input(|i| i.key_pressed(egui::Key::Escape));
        if !open || escape {
            return;
        }
        if let Some(note) = choose {
            if let Some(vault) = self.vault.clone() {
                d.chosen = Some(note.clone());
                d.versions.clear();
                d.selected = None;
                d.error = None;
                d.loading = true;
                let key = d.key;
                self.job(ctx, "Reading saved copies", move || {
                    AppEvent::Workflow(Event::DeletedVersions {
                        key,
                        result: vault.deleted_versions(&note),
                        note_id: note,
                    })
                });
            }
        }
        if let (Some(revision), Some(note)) = (read, d.chosen.clone()) {
            if let Some(vault) = self.vault.clone() {
                d.selected = None;
                d.loading = true;
                let key = d.key;
                self.job(ctx, "Reading saved copy", move || {
                    AppEvent::Workflow(Event::DeletedRead {
                        key,
                        result: vault.read_history_version(&note, &revision),
                    })
                });
            }
        }
        if restore {
            if let (Some(v), Some(vault)) = (&d.selected, self.vault.clone()) {
                let last = d
                    .notes
                    .iter()
                    .find(|n| n.note_id == v.note_id)
                    .and_then(|n| n.path.clone())
                    .unwrap_or_else(|| "Restored note.md".into());
                let path = free_path(&last, &taken);
                let (note, revision) = (v.note_id.clone(), v.revision.clone());
                d.error = None;
                self.job(ctx, "Restoring a deleted note", move || {
                    AppEvent::Workflow(Event::Restored {
                        result: vault.restore_deleted(&note, &revision, &path),
                    })
                });
            }
        }
        if let Some(text) = copy {
            self.show_new(Some(text), None, None);
            return;
        }
        self.workflow.deleted = Some(d);
    }

    /// Settings → Workflow: "Clear history…" was confirmed.
    pub(super) fn workflow_page_action(&mut self, ctx: &egui::Context, action: PageAction) {
        match action {
            PageAction::ClearHistory => {
                let Some(vault) = self.vault.clone() else {
                    return;
                };
                if self.busy.is_some() {
                    self.notice = Some("Wait for the current operation to finish.".into());
                    return;
                }
                self.job(ctx, "Clearing saved history", move || {
                    AppEvent::Workflow(Event::Cleared(vault.clear_history()))
                });
            }
        }
    }

    /// What the settings page shows: the tidying status, and the pinned
    /// commands' titles (looked up again only when the pins change).
    pub(super) fn workflow_status(&mut self, ctx: &egui::Context) -> PageStatus {
        let pinned = self.notebook_settings.settings.palette.pinned.clone();
        if self.workflow.pinned_titles.0 != pinned {
            let titles = if pinned.is_empty() {
                Vec::new()
            } else {
                let listing = self.palette_listing(ctx);
                pinned
                    .iter()
                    .map(|id| {
                        listing
                            .ids
                            .iter()
                            .position(|x| x == id)
                            .map_or_else(|| id.clone(), |i| listing.entries[i].title.clone())
                    })
                    .collect()
            };
            self.workflow.pinned_titles = (pinned, titles);
        }
        PageStatus {
            tidy: self.workflow.prune.status.clone().unwrap_or_default(),
            pinned: self.workflow.pinned_titles.1.clone(),
        }
    }

    // ------------------------------------------------------------ workspaces

    fn workspaces_dialog(&mut self, ctx: &egui::Context) {
        let Some(mut m) = self.workflow.manager.take() else {
            return;
        };
        let names = self.workspace_names(ctx);
        let unreadable = match self.workspaces_state(ctx) {
            Some(Err(e)) => Some(e),
            _ => None,
        };
        let active = self.workflow.active_workspace.clone();
        let available = self.busy.is_none();
        let mut open = true;
        let mut load: Option<String> = None;
        let mut save_over: Option<String> = None;
        let mut save_and_load: Option<String> = None;
        let mut rename: Option<(String, String)> = None;
        let mut delete: Option<String> = None;
        let mut save_new = false;
        chrome::dialog(
            ctx,
            "workspaces_window",
            "Workspaces",
            620.0,
            chrome::Place::Centre,
            Some(&mut open),
            |ui| {
                chrome::note(
                    ui,
                    "Each keeps the open tabs, the split, the view, the sidebar and the table or base shown.",
                );
                ui.add_space(8.0);
                if let Some(e) = unreadable.as_ref().or(m.error.as_ref()) {
                    ui.label(RichText::new(e).size(13.0).color(red()));
                }
                if names.is_empty() {
                    ui.label(RichText::new("No workspaces yet.").size(14.5));
                }
                egui::ScrollArea::vertical()
                    .id_salt("workspaces_list")
                    .max_height((ctx.screen_rect().height() - 260.0).clamp(120.0, 420.0))
                    .show(ui, |ui| {
                        for name in &names {
                            let current = active.as_deref() == Some(name.as_str());
                            ui.horizontal(|ui| {
                                if let Some((old, typed)) =
                                    m.renaming.as_mut().filter(|(o, _)| o == name)
                                {
                                    let field = ui.add(
                                        chrome::text_field(typed, "New name")
                                            .desired_width(220.0)
                                            .id_salt(("workspace_rename", old.as_str())),
                                    );
                                    field.request_focus();
                                    let done = ui
                                        .add_enabled(
                                            available && !typed.trim().is_empty(),
                                            Action::new("Rename").small().role(Role::Primary),
                                        )
                                        .clicked()
                                        || (field.lost_focus()
                                            && ui.input(|i| i.key_pressed(egui::Key::Enter)));
                                    if done && !typed.trim().is_empty() {
                                        rename = Some((old.clone(), typed.trim().to_owned()));
                                    }
                                    if ui.add(Action::new("Cancel").small()).clicked() {
                                        m.renaming = None;
                                    }
                                    return;
                                }
                                let title = if current {
                                    format!("{name} (current)")
                                } else {
                                    name.clone()
                                };
                                ui.add_sized(
                                    Vec2::new(170.0, 24.0),
                                    egui::Label::new(RichText::new(title).size(14.5).color(ink()))
                                        .truncate(),
                                );
                                if m.deleting.as_deref() == Some(name.as_str()) {
                                    chrome::note(ui, "Delete it?");
                                    if ui
                                        .add_enabled(
                                            available,
                                            Action::new(&format!("Delete {name}")).small(),
                                        )
                                        .clicked()
                                    {
                                        delete = Some(name.clone());
                                    }
                                    if ui.add(Action::new("Keep").small()).clicked() {
                                        m.deleting = None;
                                    }
                                    return;
                                }
                                let button = |ui: &mut egui::Ui, text: &str, label: String| {
                                    let r = ui.add_enabled(available, Action::new(text).small());
                                    r.widget_info(|| {
                                        egui::WidgetInfo::labeled(
                                            egui::WidgetType::Button,
                                            available,
                                            label.clone(),
                                        )
                                    });
                                    r.clicked()
                                };
                                if button(ui, "Load", format!("Load {name}")) {
                                    load = Some(name.clone());
                                }
                                if button(ui, "Save over", format!("Save over {name}")) {
                                    save_over = Some(name.clone());
                                }
                                if active.is_some()
                                    && !current
                                    && button(ui, "Save and load", format!("Save and load {name}"))
                                {
                                    save_and_load = Some(name.clone());
                                }
                                if button(ui, "Rename", format!("Rename {name}")) {
                                    m.renaming = Some((name.clone(), name.clone()));
                                }
                                if button(ui, "Delete", format!("Delete workspace {name}")) {
                                    m.deleting = Some(name.clone());
                                }
                            });
                        }
                    });
                chrome::footer(ui, |ui| {
                    save_new = ui
                        .add_enabled(available, Action::new("Save current layout as…"))
                        .clicked();
                });
            },
        );
        if !open || ctx.input(|i| i.key_pressed(egui::Key::Escape)) && m.renaming.is_none() {
            return;
        }
        let mut close = false;
        if let Some(name) = load {
            self.open_workspace(ctx, &name);
            self.workflow.active_workspace = Some(name);
            close = true;
        }
        if let Some(name) = save_over {
            let layout = self.capture_workspace(ctx, &name);
            let saved = name.clone();
            match self.change_workspaces(ctx, move |all| {
                all.put(layout);
                format!("Saved the layout over the workspace {saved}.")
            }) {
                Ok(()) => {
                    m.error = None;
                    self.workflow.active_workspace = Some(name);
                }
                Err(e) => m.error = Some(e),
            }
        }
        if let Some(name) = save_and_load {
            if let Some(current) = active.clone() {
                let layout = self.capture_workspace(ctx, &current);
                let target = name.clone();
                match self.change_workspaces(ctx, move |all| {
                    all.put(layout);
                    format!("Saved the workspace {current} and opened {target}.")
                }) {
                    Ok(()) => {
                        // The save's own notice follows once it is written.
                        self.open_workspace(ctx, &name);
                        self.workflow.active_workspace = Some(name);
                        close = true;
                    }
                    Err(e) => m.error = Some(e),
                }
            }
        }
        if let Some((old, new)) = rename {
            if names
                .iter()
                .any(|n| n.eq_ignore_ascii_case(&new) && !n.eq_ignore_ascii_case(&old))
            {
                m.error = Some(format!("A workspace is already called {new}."));
            } else {
                let (o, n) = (old.clone(), new.clone());
                match self.change_workspaces(ctx, move |all| {
                    if let Some(w) = all
                        .items
                        .iter_mut()
                        .find(|w| w.name.trim().eq_ignore_ascii_case(o.trim()))
                    {
                        w.name = n.clone();
                    }
                    format!("Renamed the workspace {o} to {n}.")
                }) {
                    Ok(()) => {
                        m.renaming = None;
                        m.error = None;
                        if active.as_deref() == Some(old.as_str()) {
                            self.workflow.active_workspace = Some(new);
                        }
                    }
                    Err(e) => m.error = Some(e),
                }
            }
        }
        if let Some(name) = delete {
            let n = name.clone();
            match self.change_workspaces(ctx, move |all| {
                all.remove(&n);
                format!("Deleted the workspace {n}.")
            }) {
                Ok(()) => {
                    m.deleting = None;
                    if active.as_deref() == Some(name.as_str()) {
                        self.workflow.active_workspace = None;
                    }
                }
                Err(e) => m.error = Some(e),
            }
        }
        if save_new {
            self.start_save_workspace(ctx);
            close = true;
        }
        if !close {
            self.workflow.manager = Some(m);
        }
    }
}

/// `path` when no note uses it, else `Name (restored).md`, `Name (restored 2).md`, ….
fn free_path(path: &str, taken: &std::collections::HashSet<String>) -> String {
    if !taken.contains(&path.to_lowercase()) {
        return path.to_owned();
    }
    let (folder, file) = path.rsplit_once('/').map_or(("", path), |(f, n)| (f, n));
    let stem = file.strip_suffix(".md").unwrap_or(file);
    (1..1000)
        .map(|n| {
            let name = if n == 1 {
                format!("{stem} (restored).md")
            } else {
                format!("{stem} (restored {n}).md")
            };
            if folder.is_empty() {
                name
            } else {
                format!("{folder}/{name}")
            }
        })
        .find(|p| !taken.contains(&p.to_lowercase()))
        .unwrap_or_else(|| format!("Restored {}.md", uuid::Uuid::new_v4().simple()))
}

// ---------------------------------------------------------------- merging

fn merge_key() -> egui::Id {
    egui::Id::new("workflow_merge_top")
}
/// Whether a merge adds the text at the top of the other note.
pub(super) fn merge_at_top(ctx: &egui::Context) -> bool {
    ctx.data(|d| d.get_temp::<bool>(merge_key()))
        .unwrap_or(false)
}
/// The merge dialog's choice: at the bottom (as before) or at the top.
pub(super) fn merge_place(ui: &mut egui::Ui) {
    ui.add_space(8.0);
    let mut top = merge_at_top(ui.ctx());
    if let Some(picked) = chrome::segmented(
        ui,
        &mut top,
        &[(false, "Add at the bottom"), (true, "Add at the top")],
    ) {
        ui.data_mut(|d| d.insert_temp(merge_key(), picked));
    }
}

// ---------------------------------------------------------------- palette rows

/// The pin toggle drawn at the right end of a palette row. Returns the
/// command's id when it was clicked.
pub(super) fn pin_toggle(
    ui: &mut egui::Ui,
    row: &egui::Response,
    pins: &[(Command, String, bool)],
    e: &Entry,
) -> Option<String> {
    let (_, id, pinned) = pins.iter().find(|(c, _, _)| *c == e.command)?;
    let rect = egui::Rect::from_center_size(
        egui::pos2(row.rect.right() - 18.0, row.rect.center().y),
        Vec2::splat(22.0),
    );
    let response = ui.interact(
        rect,
        ui.id().with(("palette_pin", id.as_str())),
        egui::Sense::click(),
    );
    let label = if *pinned {
        format!("Unpin {}", e.title)
    } else {
        format!("Pin {}", e.title)
    };
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::WidgetType::Checkbox, true, *pinned, label.clone())
    });
    let show = *pinned || response.hovered() || row.hovered();
    if show && ui.is_rect_visible(rect) {
        let painter = ui.painter();
        if response.hovered() {
            painter.rect_filled(rect, 5, hover());
        }
        let c = rect.center();
        let color = if *pinned { blue() } else { muted() };
        // A drawing pin: a round head on a short needle.
        painter.line_segment(
            [c + Vec2::new(0.0, 1.0), c + Vec2::new(0.0, 7.0)],
            egui::Stroke::new(1.5, color),
        );
        if *pinned {
            painter.circle_filled(c - Vec2::new(0.0, 2.5), 4.0, color);
        } else {
            painter.circle_stroke(c - Vec2::new(0.0, 2.5), 4.0, egui::Stroke::new(1.5, color));
        }
    }
    response
        .on_hover_text(if *pinned {
            "Unpin: show it with the others"
        } else {
            "Pin: always show it first"
        })
        .clicked()
        .then(|| id.clone())
}

// ---------------------------------------------------------------- settings pages

/// A text setting committed when the field loses focus; the draft follows
/// the saved value while the field is not being typed in.
fn text_setting(
    ui: &mut egui::Ui,
    key: &'static str,
    label: &str,
    hint: &str,
    current: &str,
) -> Option<String> {
    let caption = chrome::field_label(ui, label);
    let id = egui::Id::new(("workflow_setting", key));
    let mut draft: String = ui
        .data(|d| d.get_temp(id))
        .unwrap_or_else(|| current.to_owned());
    let response = ui
        .add(chrome::text_field(&mut draft, hint).id_salt(("workflow_setting_field", key)))
        .labelled_by(caption.id);
    let value = draft.clone();
    response.widget_info(|| {
        let mut info = egui::WidgetInfo::labeled(egui::WidgetType::TextEdit, true, label);
        info.current_text_value = Some(value.clone());
        info
    });
    let committed = response.lost_focus() && value != current;
    if !response.has_focus() && !committed {
        draft = current.to_owned();
    }
    ui.data_mut(|d| d.insert_temp(id, draft));
    if let Some(e) = ui.data(|d| d.get_temp::<String>(id.with("error"))) {
        ui.label(RichText::new(e).size(12.5).color(red()));
    }
    committed.then_some(value)
}
fn set_error(ui: &egui::Ui, key: &'static str, error: Option<String>) {
    let id = egui::Id::new(("workflow_setting", key)).with("error");
    ui.data_mut(|d| match error {
        Some(e) => d.insert_temp(id, e),
        None => d.remove::<String>(id),
    });
}
fn number_setting(ui: &mut egui::Ui, key: &'static str, label: &str, value: &mut u32, max: u32) {
    if let Some(typed) = text_setting(ui, key, label, "0", &value.to_string()) {
        match typed.trim().parse::<u32>() {
            Ok(n) if n <= max => {
                set_error(ui, key, None);
                *value = n;
            }
            _ => set_error(
                ui,
                key,
                Some(format!("Enter a whole number from 0 to {max}.")),
            ),
        }
    }
}
fn folder_setting(
    ui: &mut egui::Ui,
    key: &'static str,
    label: &str,
    hint: &str,
    value: &mut String,
) {
    if let Some(typed) = text_setting(ui, key, label, hint, value) {
        match clean_folder(&typed) {
            Ok(f) => {
                set_error(ui, key, None);
                *value = f;
            }
            Err(e) => set_error(ui, key, Some(e.to_string())),
        }
    }
}

fn section(ui: &mut egui::Ui, title: &str) {
    ui.add_space(4.0);
    ui.label(RichText::new(title).size(14.5).color(ink()));
    ui.add_space(2.0);
}

/// Settings → Workflow: unique notes, the note composer, file recovery and
/// pinned palette commands.
pub(super) fn workflow_page(
    ui: &mut egui::Ui,
    next: &mut Settings,
    status: &PageStatus,
) -> Option<PageAction> {
    let mut action = None;
    section(ui, "Unique notes");
    let u = &mut next.unique_notes;
    if let Some(typed) = text_setting(
        ui,
        "unique_prefix",
        "Name format",
        "YYYYMMDDHHmm",
        &u.prefix,
    ) {
        match crate::date_format::check_length(&typed) {
            Ok(()) if !typed.trim().is_empty() => {
                set_error(ui, "unique_prefix", None);
                u.prefix = typed;
            }
            Ok(()) => set_error(ui, "unique_prefix", Some("Enter a format.".into())),
            Err(e) => set_error(ui, "unique_prefix", Some(e)),
        }
    }
    let (today, time) = crate::dates::now();
    chrome::note(
        ui,
        &format!("Now: {}.md", wf::unique_stem(&u.prefix, today, time)),
    );
    ui.add_space(6.0);
    if let Some(typed) = text_setting(
        ui,
        "unique_template",
        "Template",
        "Templates/Zettel.md",
        &u.template,
    ) {
        let typed = typed.trim().trim_start_matches('/').to_owned();
        if typed.contains("..") || typed.starts_with('.') {
            set_error(
                ui,
                "unique_template",
                Some("Use a note inside this notebook.".into()),
            );
        } else {
            set_error(ui, "unique_template", None);
            u.template = typed;
        }
    }
    ui.add_space(6.0);
    folder_setting(
        ui,
        "unique_folder",
        "Folder",
        "Where new notes go",
        &mut u.folder,
    );
    chrome::note(ui, "Empty: where new notes go. Made when needed.");
    ui.add_space(12.0);
    section(ui, "Note composer");
    chrome::field_label(ui, "After extracting text, leave");
    let c = &mut next.composer;
    let mut leave = match c.after_extract.as_str() {
        "embed" => "embed",
        "none" => "none",
        _ => "link",
    };
    if let Some(picked) = chrome::segmented(
        ui,
        &mut leave,
        &[
            ("link", "A link"),
            ("embed", "An embed"),
            ("none", "Nothing"),
        ],
    ) {
        c.after_extract = picked.into();
    }
    ui.add_space(12.0);
    section(ui, "File recovery");
    let r = &mut next.recovery;
    number_setting(
        ui,
        "recovery_interval",
        "Keep at most one saved copy every (minutes)",
        &mut r.interval_minutes,
        crate::settings_workflow::MAX_INTERVAL_MINUTES,
    );
    number_setting(
        ui,
        "recovery_days",
        "Keep saved copies for (days)",
        &mut r.keep_days,
        crate::settings_workflow::MAX_KEEP_DAYS,
    );
    chrome::note(
        ui,
        "0 keeps every saved copy. Each note always keeps its newest copy; tidying runs when the notebook opens and hourly.",
    );
    if !status.tidy.is_empty() {
        chrome::note(ui, &status.tidy);
    }
    let confirm_id = egui::Id::new("workflow_clear_history");
    let confirming = ui.data(|d| d.get_temp::<bool>(confirm_id)).unwrap_or(false);
    ui.horizontal(|ui| {
        if confirming {
            chrome::note(
                ui,
                "Remove every saved copy of every note? This cannot be undone.",
            );
            if ui.add(Action::new("Clear all saved history")).clicked() {
                action = Some(PageAction::ClearHistory);
                ui.data_mut(|d| d.insert_temp(confirm_id, false));
            }
            if ui.add(Action::new("Cancel").role(Role::Quiet)).clicked() {
                ui.data_mut(|d| d.insert_temp(confirm_id, false));
            }
        } else if ui.add(Action::new("Clear history…").small()).clicked() {
            ui.data_mut(|d| d.insert_temp(confirm_id, true));
        }
    });
    ui.add_space(12.0);
    section(ui, "Command palette");
    let pinned = &mut next.palette.pinned;
    if pinned.is_empty() {
        chrome::note(
            ui,
            "Pin a command with the pin at the end of its row in the palette.",
        );
    }
    let mut remove = None;
    for (i, id) in pinned.iter().enumerate() {
        let title = status.pinned.get(i).cloned().unwrap_or_else(|| id.clone());
        ui.horizontal(|ui| {
            ui.label(RichText::new(&title).size(13.0).color(ink()));
            let r = ui.add(Action::new("Unpin").small().role(Role::Quiet));
            r.widget_info(|| {
                egui::WidgetInfo::labeled(egui::WidgetType::Button, true, format!("Unpin {title}"))
            });
            if r.clicked() {
                remove = Some(i);
            }
        });
    }
    if let Some(i) = remove {
        pinned.remove(i);
    }
    action
}

/// Settings → Canvas.
pub(super) fn canvas_page(ui: &mut egui::Ui, next: &mut Settings) {
    let c = &mut next.canvas;
    section(ui, "New canvases");
    folder_setting(ui, "canvas_folder", "Folder", "Canvases", &mut c.folder);
    chrome::note(ui, "Empty: the notebook folder. Made when needed.");
    ui.add_space(12.0);
    section(ui, "Moving cards");
    ui.checkbox(&mut c.snap_to_grid, "Snap to the grid");
    ui.checkbox(&mut c.snap_to_cards, "Snap to other cards' edges");
    chrome::note(ui, "Hold Option while dragging to place a card freely.");
    ui.add_space(12.0);
    section(ui, "Scroll wheel");
    let mut scroll = if c.scroll == "zoom" { "zoom" } else { "pan" };
    if let Some(picked) = chrome::segmented(
        ui,
        &mut scroll,
        &[("pan", "Pans (⌘ zooms)"), ("zoom", "Zooms (⌘ pans)")],
    ) {
        c.scroll = picked.into();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn restored_notes_never_take_a_used_path() {
        let taken: std::collections::HashSet<String> =
            ["notes/a.md".to_owned(), "notes/a (restored).md".to_owned()]
                .into_iter()
                .collect();
        assert_eq!(free_path("Notes/B.md", &taken), "Notes/B.md");
        assert_eq!(free_path("Notes/A.md", &taken), "Notes/A (restored 2).md");
    }
}
