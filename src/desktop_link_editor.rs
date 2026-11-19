use super::reader::HeadingAnchor;
use super::*;
use crate::linking::{pending_link, wiki_candidates, wiki_target_text, PendingLink};
// The default link format is exactly these Markdown links (tests compare).
#[cfg(test)]
use crate::linking::LinkSpec;
use egui::text::{CCursor, CCursorRange};
use std::sync::Weak;
#[path = "desktop_link_creation.rs"]
mod creation;
pub(super) use creation::CreateLinkToken;

const CHOICES: usize = 8;
/// Notes whose headings one query may list (an ambiguous name lists each).
const HEADING_NOTES: usize = 8;
/// Parsed heading lists kept for unchanged target text.
const HEADING_CACHE: usize = 16;
const UNAVAILABLE: &str = "Heading links are unavailable for this note's structure";

#[derive(Default)]
pub(super) struct LinkEditor {
    observed: Option<Observed>,
    view: Option<Suggestions>,
    ime_active: bool,
    headings: HeadingCache,
    /// Links slice: how new links are written (set each frame from settings).
    pub(super) style: crate::link_format::LinkStyle,
}
struct Observed {
    note_id: String,
    cursor: CCursorRange,
    galley: Weak<egui::Galley>,
    graph: String,
}

/// What the suggestions list.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Kind {
    /// `[[query`, optionally `|label`: notes ranked by title/path terms.
    Notes,
    /// `[[note#heading`: headings of the notes the note part names exactly,
    /// by the graph's wiki rules. `named` counts every such note; at most
    /// `HEADING_NOTES` are listed, each row showing its path. `waiting`
    /// counts listed notes whose headings are still being read (see
    /// `PARSE_BUDGET`); the list grows on the following frames.
    Headings {
        notes: Vec<String>,
        named: usize,
        waiting: usize,
    },
    /// `[[note#` whose note part names no note: choose one, then a heading.
    ChooseNote,
    /// `[[note#` whose note part the graph would index as invalid.
    Invalid(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct HeadingChoice {
    index: usize,
    title: String,
    anchor: String,
    level: u8,
    /// `crate::revision` of the target text the heading list came from.
    revision: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Choice {
    note: String,
    heading: Option<HeadingChoice>,
    /// Rewrite the typed note part to name this note instead of inserting.
    choose: bool,
    error: Option<String>,
    /// Links slice: an alias or attached-file row.
    special: Option<super::links_view::Special>,
}
impl Choice {
    #[cfg(test)]
    fn note(id: &str) -> Self {
        Self {
            note: id.into(),
            heading: None,
            choose: false,
            error: None,
            special: None,
        }
    }
}

struct Suggestions {
    pending: PendingLink,
    note_id: String,
    graph: String,
    kind: Kind,
    choices: Vec<Choice>,
    create: Option<String>,
    total: usize,
    selected: usize,
    reveal: bool,
    editor: egui::Id,
    caret: egui::Rect,
    popup: egui::Rect,
}

enum CompletionAction {
    Insert(Choice),
    Create(String),
}

/// Markdown parsed for heading suggestions per input frame. The first uncached
/// note is always parsed so suggestions make progress; further notes wait for
/// the next frames instead of stalling one frame on many large documents.
const PARSE_BUDGET: usize = 1 << 20;

/// One note's linkable headings, or `None` when the reader cannot address
/// its headings (deep-fallback structure or the 4096-heading ceiling).
type Headings = Option<Arc<Vec<HeadingAnchor>>>;

/// Linkable headings per note, keyed by the exact text revision they came from.
#[derive(Default)]
struct HeadingCache(Vec<(String, String, Headings)>);
impl HeadingCache {
    fn cached(&mut self, note_id: &str, revision: &str) -> Option<Headings> {
        let i = self
            .0
            .iter()
            .position(|(id, rev, _)| id == note_id && rev == revision)?;
        let entry = self.0.remove(i);
        let headings = entry.2.clone();
        self.0.push(entry);
        Some(headings)
    }
    /// Parse like the reader does. Only a leading title block is hidden, as
    /// in rendering, and it still takes part in anchor numbering.
    fn parse(&mut self, note_id: &str, revision: &str, text: &str) -> Headings {
        let blocks = super::reader::read_blocks(text);
        let titled = blocks.first().is_some_and(|b| b.is_title());
        let headings = super::reader::heading_anchors(&blocks).ok().map(|mut all| {
            if titled {
                all.retain(|h| h.index != 0);
            }
            Arc::new(all)
        });
        self.forget(note_id);
        if self.0.len() >= HEADING_CACHE {
            self.0.remove(0);
        }
        self.0
            .push((note_id.into(), revision.into(), headings.clone()));
        headings
    }
    fn forget(&mut self, note_id: &str) {
        self.0.retain(|(id, _, _)| id != note_id);
    }
}

/// The latest displayed text of a note and its content revision: its open
/// buffer, including unsaved writing, otherwise the snapshot. Known revisions
/// are reused; only edited buffers are hashed.
fn target_source<'a>(
    buffers: &'a BTreeMap<String, EditBuffer>,
    snapshot: &'a Snapshot,
    id: &str,
) -> Option<(&'a str, String)> {
    match buffers.get(id) {
        Some(b) if b.dirty() => Some((b.text.as_str(), crate::revision(&b.text))),
        Some(b) => Some((b.text.as_str(), b.base_revision.clone())),
        None => snapshot
            .note(id)
            .ok()
            .map(|n| (n.text.as_str(), n.revision.clone())),
    }
}

fn title_key(text: &str) -> String {
    text.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

/// Notes containing every query term in their title or path, ranked by exact
/// title, title prefix, then path.
fn rank_notes<'a>(snapshot: &'a Snapshot, query: &str) -> Vec<&'a Note> {
    let query = query.trim().to_lowercase();
    let terms: Vec<_> = query.split_whitespace().collect();
    let mut matches: Vec<_> = snapshot
        .notes
        .iter()
        // Files slice: excluded files are not suggested.
        .filter(|n| !super::files_view::hidden(&n.id))
        .filter_map(|n| {
            let title = n.title.to_lowercase();
            let path = n.path.to_lowercase();
            terms
                .iter()
                .all(|t| title.contains(t) || path.contains(t))
                .then_some((
                    if title == query {
                        0
                    } else if title.starts_with(&query) {
                        1
                    } else {
                        2
                    },
                    path,
                    n,
                ))
        })
        .collect();
    matches.sort_by(|a, b| (&a.0, &a.1, &a.2.id).cmp(&(&b.0, &b.1, &b.2.id)));
    matches.into_iter().map(|(_, _, n)| n).collect()
}

/// Display text for a heading link: typed text, else the heading itself in
/// the current note, or "Title › Heading" for another note.
fn heading_label(typed: Option<&str>, source_id: &str, note: &Note, heading: &str) -> String {
    match typed.map(str::trim).filter(|l| !l.is_empty()) {
        Some(label) => label.to_owned(),
        None if note.id == source_id => heading.to_owned(),
        None => format!("{} › {heading}", note.title),
    }
}

pub(super) fn editor_id(note_id: &str) -> egui::Id {
    egui::Id::new(("note_editor", note_id))
}
impl LinkEditor {
    /// Whether link suggestions are showing.
    pub(super) fn suggesting(&self) -> bool {
        self.view.is_some()
    }
    /// Editing slice: an input method is composing text.
    pub(super) fn composing(&self) -> bool {
        self.ime_active
    }
    fn keys(
        &mut self,
        ctx: &egui::Context,
        note_id: &str,
        graph: &str,
        text: &str,
    ) -> Option<CompletionAction> {
        let text_events = ctx.input(|i| {
            for e in &i.events {
                if let egui::Event::Ime(event) = e {
                    self.ime_active = match event {
                        egui::ImeEvent::Enabled => true,
                        egui::ImeEvent::Preedit(s) => !s.is_empty(),
                        egui::ImeEvent::Commit(_) | egui::ImeEvent::Disabled => false,
                    };
                }
            }
            i.events.iter().any(|e| {
                matches!(
                    e,
                    egui::Event::Text(_)
                        | egui::Event::Paste(_)
                        | egui::Event::Cut
                        | egui::Event::Ime(_)
                )
            })
        });
        if self.ime_active {
            self.view = None;
            return None;
        }
        let view = self.view.as_mut()?;
        if view.note_id != note_id || view.graph != graph {
            return None;
        }
        // egui releases focused widgets for Escape at frame start. Dismissing
        // this suggestion surface should leave the writer ready for more text.
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
            ctx.memory_mut(|m| m.request_focus(view.editor));
            self.view = None;
            return None;
        }
        if !ctx.memory(|m| m.has_focus(view.editor)) {
            return None;
        }
        if ctx.input(|i| i.key_pressed(egui::Key::Tab)) {
            self.view = None;
            return None;
        }
        if text_events || !ctx.input(|i| i.modifiers.is_none()) {
            return None;
        }
        let count = view.choices.len() + usize::from(view.create.is_some());
        if count == 0 {
            return None;
        }
        if ctx.input(|i| {
            [egui::Key::ArrowDown, egui::Key::ArrowUp, egui::Key::Enter]
                .iter()
                .any(|k| i.key_pressed(*k))
        }) {
            let current = egui::text_edit::TextEditState::load(ctx, view.editor)
                .and_then(|s| s.cursor.char_range())
                .filter(|r| r.primary.index == r.secondary.index)
                .and_then(|r| pending_link(text, r.primary.index));
            if current.as_ref() != Some(&view.pending) {
                self.view = None;
                self.observed = None;
                return None;
            }
        }
        let step = if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowDown))
        {
            1
        } else if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowUp)) {
            -1
        } else {
            0
        };
        if step != 0 {
            for _ in 0..count {
                view.selected = (view.selected as isize + step).rem_euclid(count as isize) as usize;
                if view.selected == view.choices.len()
                    || view.choices[view.selected].error.is_none()
                {
                    break;
                }
            }
            view.reveal = true;
        }
        if view.selected == view.choices.len() {
            return (ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Enter)))
                .then(|| CompletionAction::Create(view.create.clone().unwrap()));
        }
        let choice = view.choices.get(view.selected)?;
        if choice.error.is_none()
            && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Enter))
        {
            Some(CompletionAction::Insert(choice.clone()))
        } else {
            None
        }
    }
    /// Candidates for one pending query. Heading work reads only the named
    /// notes' displayed text (cached by revision), never files or the vault.
    fn suggest(
        &mut self,
        snapshot: &Snapshot,
        buffers: &BTreeMap<String, EditBuffer>,
        note_id: &str,
        pending: &PendingLink,
    ) -> (Kind, Vec<Choice>, usize) {
        let label = pending.label.as_deref();
        let Some(fragment) = &pending.fragment else {
            let notes = rank_notes(snapshot, &pending.query);
            let total = notes.len();
            let choices = notes
                .into_iter()
                .take(CHOICES)
                .map(|n| Choice {
                    error: crate::link_format::note_link(
                        snapshot,
                        note_id,
                        self.style,
                        &crate::link_format::LinkRequest {
                            target_id: &n.id,
                            fragment: crate::link_format::Fragment::None,
                            label,
                            embed: false,
                        },
                    )
                    .err()
                    .map(|e| e.to_string()),
                    note: n.id.clone(),
                    heading: None,
                    choose: false,
                    special: None,
                })
                .collect();
            return (Kind::Notes, choices, total);
        };
        // Explain syntax this pass deliberately does not support.
        if pending.query.is_empty() && fragment.starts_with('#') {
            return (
                Kind::Invalid("Type a note name before # to list its headings".into()),
                vec![],
                0,
            );
        }
        if fragment.starts_with('^') {
            return (
                Kind::Invalid("Block references aren't supported; link a heading".into()),
                vec![],
                0,
            );
        }
        let named = match wiki_candidates(snapshot, note_id, &pending.query) {
            Ok(named) => named,
            Err(e) => return (Kind::Invalid(e.to_string()), vec![], 0),
        };
        if named.is_empty() {
            let notes = rank_notes(snapshot, &pending.query);
            let total = notes.len();
            let choices = notes
                .into_iter()
                .take(CHOICES)
                .map(|n| Choice {
                    error: wiki_target_text(snapshot, note_id, &n.id)
                        .err()
                        .map(|e| e.to_string()),
                    note: n.id.clone(),
                    heading: None,
                    choose: true,
                    special: None,
                })
                .collect();
            return (Kind::ChooseNote, choices, total);
        }
        let query = title_key(fragment);
        let terms: Vec<_> = query.split(' ').filter(|t| !t.is_empty()).collect();
        let mut matches = Vec::new();
        let (mut budget, mut parsed, mut waiting) = (PARSE_BUDGET, false, 0);
        for (order, note) in named.iter().take(HEADING_NOTES).enumerate() {
            let Some((text, revision)) = target_source(buffers, snapshot, &note.id) else {
                continue;
            };
            let headings = match self.headings.cached(&note.id, &revision) {
                Some(headings) => headings,
                None if parsed && text.len() > budget => {
                    waiting += 1;
                    continue;
                }
                None => {
                    parsed = true;
                    budget = budget.saturating_sub(text.len());
                    self.headings.parse(&note.id, &revision, text)
                }
            };
            let Some(headings) = headings else {
                matches.push((
                    0,
                    order,
                    0,
                    Choice {
                        note: note.id.clone(),
                        heading: None,
                        choose: false,
                        error: Some(UNAVAILABLE.into()),
                        special: None,
                    },
                ));
                continue;
            };
            for h in headings.iter() {
                let key = title_key(&h.title);
                if !terms.iter().all(|t| key.contains(t)) {
                    continue;
                }
                let rank = if key == query {
                    0
                } else if key.starts_with(&query) {
                    1
                } else {
                    2
                };
                let text = heading_label(label, note_id, note, &h.title);
                let error = crate::link_format::note_link(
                    snapshot,
                    note_id,
                    self.style,
                    &crate::link_format::LinkRequest {
                        target_id: &note.id,
                        fragment: crate::link_format::Fragment::Heading {
                            title: &h.title,
                            anchor: &h.anchor,
                        },
                        label: if self.style.wiki { label } else { Some(&text) },
                        embed: false,
                    },
                )
                .err()
                .map(|e| e.to_string());
                matches.push((
                    rank,
                    order,
                    h.index,
                    Choice {
                        note: note.id.clone(),
                        heading: Some(HeadingChoice {
                            index: h.index,
                            title: h.title.clone(),
                            anchor: h.anchor.clone(),
                            level: h.level,
                            revision: revision.clone(),
                        }),
                        choose: false,
                        error,
                        special: None,
                    },
                ));
            }
        }
        matches.sort_by_key(|(rank, order, index, _)| (*rank, *order, *index));
        let total = matches.len();
        let choices = matches
            .into_iter()
            .take(CHOICES)
            .map(|(_, _, _, c)| c)
            .collect();
        let kind = Kind::Headings {
            notes: named
                .iter()
                .take(HEADING_NOTES)
                .map(|n| n.id.clone())
                .collect(),
            named: named.len(),
            waiting,
        };
        (kind, choices, total)
    }
    fn observe(
        &mut self,
        ctx: &egui::Context,
        note_id: &str,
        buffers: &BTreeMap<String, EditBuffer>,
        snapshot: &Snapshot,
        output: &egui::text_edit::TextEditOutput,
    ) {
        if self.ime_active {
            self.observed = None;
            self.view = None;
            return;
        }
        let pointer_in_popup = self.view.as_ref().is_some_and(|v| {
            ctx.input(|i| {
                i.pointer
                    .interact_pos()
                    .is_some_and(|p| v.popup.contains(p))
            })
        });
        if !output.response.has_focus() && !pointer_in_popup {
            self.view = None;
            self.observed = None;
            return;
        }
        let Some(cursor) = output
            .cursor_range
            .map(|r| r.as_ccursor_range())
            .or_else(|| {
                pointer_in_popup
                    .then(|| output.state.cursor.char_range())
                    .flatten()
            })
            .filter(|r| r.primary.index == r.secondary.index)
        else {
            self.observed = None;
            self.view = None;
            return;
        };
        let galley = Arc::downgrade(&output.galley);
        let unchanged = self.observed.as_ref().is_some_and(|o| {
            o.note_id == note_id
                && o.cursor == cursor
                && o.graph == snapshot.graph_revision
                && o.galley.ptr_eq(&galley)
        });
        if !unchanged {
            self.observed = Some(Observed {
                note_id: note_id.into(),
                cursor,
                galley,
                graph: snapshot.graph_revision.clone(),
            });
            let text = &buffers[note_id].text;
            self.view = match pending_link(text, cursor.primary.index) {
                None => None,
                // Links slice: `#^` lists blocks in its own suggestions.
                Some(pending)
                    if pending
                        .fragment
                        .as_deref()
                        .is_some_and(|f| f.starts_with('^')) =>
                {
                    None
                }
                Some(pending) => {
                    let (kind, mut choices, mut total) =
                        self.suggest(snapshot, buffers, note_id, &pending);
                    // Links slice: aliases and attached files after the notes.
                    if kind == Kind::Notes {
                        let (more, count) = super::links_view::more_choices(
                            ctx,
                            snapshot,
                            self.style,
                            note_id,
                            &pending.query,
                            pending.label.as_deref(),
                        );
                        total += count;
                        choices.extend(more.into_iter().map(|(note, special, error)| Choice {
                            note,
                            heading: None,
                            choose: false,
                            error,
                            special: Some(special),
                        }));
                    }
                    let create = buffers.get(note_id).filter(|b| !b.conflict).and_then(|_| {
                        crate::linking::create_path_suggestion(snapshot, note_id, &pending)
                    });
                    // Headings still being read: continue on the next frame,
                    // keeping the current selection while the list grows.
                    if matches!(kind, Kind::Headings { waiting, .. } if waiting > 0) {
                        self.observed = None;
                        ctx.request_repaint();
                    }
                    let kept = self
                        .view
                        .as_ref()
                        .filter(|v| v.pending == pending)
                        .and_then(|v| v.choices.get(v.selected))
                        .and_then(|old| choices.iter().position(|c| c == old));
                    let kept_create = self
                        .view
                        .as_ref()
                        .filter(|v| {
                            v.pending == pending
                                && v.selected == v.choices.len()
                                && v.create.is_some()
                                && v.create == create
                        })
                        .map(|_| choices.len());
                    let selected = kept
                        .or(kept_create)
                        .or_else(|| choices.iter().position(|c| c.error.is_none()))
                        .or_else(|| create.as_ref().map(|_| choices.len()))
                        .unwrap_or(0);
                    Some(Suggestions {
                        pending,
                        note_id: note_id.into(),
                        graph: snapshot.graph_revision.clone(),
                        kind,
                        choices,
                        create,
                        total,
                        selected,
                        reveal: true,
                        editor: output.response.id,
                        caret: egui::Rect::NOTHING,
                        popup: egui::Rect::NOTHING,
                    })
                }
            };
        }
        if let Some(view) = &mut self.view {
            view.caret = output
                .galley
                .pos_from_ccursor(cursor.primary)
                .translate(output.galley_pos.to_vec2());
            if !output.text_clip_rect.intersects(view.caret) {
                self.view = None;
            }
        }
    }
}

impl NoteLabApp {
    pub(super) fn show_link_popup(&mut self, ctx: &egui::Context) {
        self.link_popup(ctx);
    }
    fn links_enabled(&self) -> bool {
        self.mode == Mode::Write
            && self.busy.is_none()
            && !self.search_open
            && self.new_note.is_none()
            && self.new_notebook.is_none()
            && self.history.is_none()
            && !self.pin_manager
            && self.leave.is_none()
            && !self.recovery_open
            && self.evidence.is_none()
            && self.reload_note.is_none()
            && !self.allow_close
    }
    pub(super) fn edit_note(&mut self, ui: &mut egui::Ui, id: &str, width: f32) {
        // The "Type [[ to link" hint now lives in the status bar while writing.
        let snapshot = self.snapshot.clone();
        let enabled = self.links_enabled();
        // Links slice: new links follow the notebook's link settings.
        self.link_editor.style = self.notebook_settings.link_style();
        // Editing keys: Return and Tab belong to open link suggestions.
        let suggesting = self.link_editor.suggesting() || super::links_view::extra_open(ui.ctx());
        // Vim slice: Vim keys go first (desktop_vim.rs); `None` when off.
        let vim = self.vim_before(ui, id, editor_id(id), true);
        let target = if enabled {
            snapshot.as_ref().and_then(|s| {
                self.link_editor
                    .keys(ui.ctx(), id, &s.graph_revision, &self.buffers[id].text)
            })
        } else {
            self.link_editor = Default::default();
            None
        };
        // Toolbar slice: clicks queued for this editor, the brush's Esc.
        self.toolbar_before(ui.ctx(), id, editor_id(id));
        if enabled {
            // Links slice: `![[`, `#^` and `[^` suggestions take keys first.
            self.extra_link_keys(ui.ctx(), id);
            self.tag_keys(ui.ctx(), id);
            self.slash_keys(ui.ctx(), id);
            // Editing slice: menu keys, table cells, HTML paste, ⌥↵.
            self.editing_before(ui.ctx(), id, suggesting);
        }
        // Formatting shortcuts act while the note text has the keyboard.
        if ui.ctx().memory(|m| m.has_focus(editor_id(id))) {
            if let Some(format) = super::format::shortcut(ui.ctx()) {
                self.apply_format(ui.ctx(), id, format);
            }
            if ui
                .ctx()
                .input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::D))
            {
                self.add_next_selection(ui.ctx(), id);
            }
        }
        // Smart lists, list Tab, pairing, added carets (desktop_editing_keys.rs).
        let focused = self.editing_keys(ui.ctx(), id, suggesting);
        // Slides slice: folded headings and lists (desktop_write_folds.rs).
        let folding = self.folds_before(ui.ctx(), id);
        let prior_cursor = egui::text_edit::TextEditState::load(ui.ctx(), editor_id(id))
            .and_then(|s| s.cursor.char_range());
        // Extra selections (⌘D): remember the text and selection the editor
        // starts from, so its edit can be repeated at each of them.
        let multi = super::multi::load(ui.ctx(), id);
        let multi_before = multi.as_ref().and_then(|_| {
            let r = prior_cursor?;
            let text = &self.buffers.get(id)?.text;
            let at = |c: usize| text.char_indices().nth(c).map_or(text.len(), |(b, _)| b);
            let (a, z) = (r.primary.index, r.secondary.index);
            Some((text.clone(), at(a.min(z))..at(a.max(z))))
        });
        let mut extras: Vec<std::ops::Range<usize>> = multi
            .as_ref()
            .map(|m| m.extra.iter().filter(|r| !r.is_empty()).cloned().collect())
            .unwrap_or_default();
        extras.sort_by_key(|r| r.start);
        // Editing slice: room for line numbers.
        let gutter = self.write_gutter(ui.ctx(), id);
        // Preview slice: widgets drawn while writing (desktop_live_widgets.rs).
        let source = super::markdown_style::source_mode(ui.ctx());
        let widgets = self.widgets_before(ui, id, editor_id(id), source);
        let b = self.buffers.get_mut(id).unwrap();
        let body = egui::TextStyle::Body.resolve(ui.style()).size;
        // Display only: the text, cursor and link detection are unchanged.
        // Live Preview: syntax shows on the lines with the caret or selection
        // and folds elsewhere; with no caret, it folds everywhere.
        let caret = ui
            .ctx()
            .memory(|m| m.has_focus(editor_id(id)))
            .then_some(prior_cursor)
            .flatten()
            .map(|r| {
                let (a, b) = (r.primary.index, r.secondary.index);
                a.min(b)..a.max(b)
            });
        let find_ctx = ui.ctx().clone();
        // Panes slice: the search match shown last stays highlighted.
        let jumped = self.nav.search.marks(id, b.text.len());
        let spelling = !super::palette::view_flag(ui.ctx(), super::palette::VIEW_NO_SPELLCHECK);
        let mut layouter = |ui: &egui::Ui, text: &str, wrap: f32| {
            let mut job = if source {
                super::markdown_style::layout(text, body, wrap)
            } else {
                super::markdown_style::live(text, body, wrap, caret.clone())
            };
            widgets.apply(ui, text, wrap, body, &mut job); // Preview slice.
            if spelling {
                let (bad, complete) = super::spell::misspelled(text);
                super::markdown_style::underline_ranges(&mut job, &bad);
                if !complete {
                    // More lines to check: lay out again shortly.
                    ui.ctx().request_repaint();
                }
            }
            let valid: Vec<_> = extras
                .iter()
                .filter(|r| {
                    r.end <= text.len()
                        && text.is_char_boundary(r.start)
                        && text.is_char_boundary(r.end)
                })
                .cloned()
                .collect();
            super::markdown_style::mark_ranges(&mut job, &valid, usize::MAX);
            let (found, current) = NoteLabApp::find_highlights(&find_ctx, text);
            super::markdown_style::mark_ranges(&mut job, &found, current);
            if jumped.iter().all(|r| r.end <= text.len()) {
                super::markdown_style::mark_ranges(&mut job, &jumped, 0);
            }
            folding.apply(ui.ctx(), text, &mut job);
            ui.fonts(|f| f.layout_job(job))
        };
        let mut out = egui::TextEdit::multiline(&mut b.text)
            .id(editor_id(id))
            .font(egui::TextStyle::Body)
            .desired_width(width)
            .desired_rows(24)
            .frame(false)
            .margin(super::editing::text_margin(gutter))
            .layouter(&mut layouter)
            .show(ui);
        // Toolbar slice: a press on the toolbar keeps the keyboard.
        self.editing_toolbar.keep_focus(ui.ctx(), editor_id(id));
        let moved = out.response.changed() || out.state.cursor.char_range() != prior_cursor;
        if moved {
            self.editor_activity = self.editor_activity.wrapping_add(1);
        }
        if self.editor_focus {
            out.response.request_focus();
            self.editor_focus = false;
        }
        // Bring the current find match into view.
        // Panes slice: `|` so a search match's reveal is taken as well.
        if NoteLabApp::take_find_reveal(ui.ctx()) | self.nav.search.take_reveal(id) {
            if let Some(range) = out.state.cursor.char_range() {
                let rect = out
                    .galley
                    .pos_from_ccursor(range.primary)
                    .translate(out.galley_pos.to_vec2());
                ui.scroll_to_rect(rect.expand(48.0), Some(egui::Align::Center));
            }
        }
        out.response.widget_info(|| {
            egui::WidgetInfo::labeled(egui::WidgetType::TextEdit, true, "Note text")
        });
        if out.response.changed() {
            self.last_edit = Instant::now();
            self.reader_cache = None;
            if !b.conflict {
                b.error = None;
            }
        }
        // Links slice: ⌘-click follows a link, ⌘⌥-click opens it to the right.
        self.write_link_click(ui, id, &out);
        // Files slice: a note or file dragged from the tree is linked here.
        self.tree_drop(ui.ctx(), id, &out);
        // ⌥-click adds a caret and keeps this one; Tab stays in lists.
        self.after_editing(ui.ctx(), id, focused, prior_cursor, &mut out);
        folding.after(ui, &out);
        if let Some(snapshot) = snapshot.filter(|_| enabled) {
            self.link_editor
                .observe(ui.ctx(), id, &self.buffers, &snapshot, &out);
        }
        if let Some(action) = target {
            match action {
                CompletionAction::Insert(choice) => self.insert_link(ui.ctx(), &choice),
                CompletionAction::Create(path) => self.begin_link_creation(ui.ctx(), &path),
            }
        }
        if enabled {
            // Links slice.
            self.extra_link_suggestions(ui, id, &out, moved);
            self.tag_suggestions(ui, id, &out, moved);
            self.slash_menu(ui, id, &out, moved);
        }
        // Repeat the editor's edit at every extra selection; draw extra carets.
        if multi.is_some() {
            self.follow_multi(ui.ctx(), id, multi_before, &out);
            if let Some(m) = super::multi::load(ui.ctx(), id) {
                let text = &out.galley.job.text;
                for r in m
                    .extra
                    .iter()
                    .filter(|r| r.is_empty() && r.start <= text.len())
                {
                    let chars = text[..r.start].chars().count();
                    let at = out
                        .galley
                        .pos_from_ccursor(egui::text::CCursor::new(chars))
                        .translate(out.galley_pos.to_vec2());
                    ui.painter().line_segment(
                        [at.center_top(), at.center_bottom()],
                        egui::Stroke::new(2.0, super::theme::blue()),
                    );
                }
            }
        }
        // Editing slice: the editor menu (with spelling suggestions), line
        // numbers, list guides and the table toolbar.
        self.editing_after(ui, id, &mut out, prior_cursor, spelling);
        // Command-hover over a link previews its note, as in Read view.
        if let Some(s) = &self.snapshot {
            let clean = self.buffers.get(id).is_some_and(|b| !b.dirty());
            super::preview::editor_hover(ui.ctx(), s, id, clean, &out);
        }
        // Preview slice: draw the widgets over the rows kept for them.
        let actions = self.widgets_after(ui, &widgets, &out);
        self.finish_widgets(ui.ctx(), id, editor_id(id), actions);
        // Toolbar slice: focus kept, the brush, Following and Floating bars.
        self.toolbar_after(ui, id, editor_id(id), &out);
        // Vim slice: block caret, scrolling and `:` commands.
        self.vim_after(ui, vim, &out);
    }
    /// Apply one listed choice as an ordinary undoable buffer edit: insert its
    /// Markdown link over the pending span, or, for a "choose this note" row,
    /// rewrite only the typed note part and keep the suggestions open.
    fn insert_link(&mut self, ctx: &egui::Context, choice: &Choice) {
        let Some(view) = &self.link_editor.view else {
            return;
        };
        if !self.links_enabled() || self.current.as_deref() != Some(&view.note_id) {
            return;
        }
        let Some(snapshot) = &self.snapshot else {
            return;
        };
        if snapshot.graph_revision != view.graph
            || choice.error.is_some()
            || !view.choices.contains(choice)
        {
            return;
        }
        let Some(state) = egui::text_edit::TextEditState::load(ctx, view.editor) else {
            return;
        };
        let Some(cursor) = state
            .cursor
            .char_range()
            .filter(|r| r.primary.index == r.secondary.index)
        else {
            return;
        };
        let text = &self.buffers[&view.note_id].text;
        if pending_link(text, cursor.primary.index).as_ref() != Some(&view.pending) {
            return;
        }
        let pending = &view.pending;
        let (range, replacement, caret) = if choice.choose {
            let typed = match wiki_target_text(snapshot, &view.note_id, &choice.note) {
                Ok(typed) => typed,
                Err(e) => {
                    self.notice = Some(e.to_string());
                    return;
                }
            };
            let closed = text[pending.bytes.clone()].ends_with("]]");
            let body =
                &text[pending.bytes.start + 2..pending.bytes.end - if closed { 2 } else { 0 }];
            if body.chars().count() - text[pending.target.clone()].chars().count()
                + typed.chars().count()
                > 256
            {
                self.notice = Some(
                    "That note's path is too long to type here; type its title instead. Your writing is unchanged.".into(),
                );
                return;
            }
            // Keep the caret after the heading text so its suggestions follow.
            let after = pending
                .fragment_bytes
                .as_ref()
                .map_or(pending.target.end, |r| r.end);
            let caret = after - pending.target.len() + typed.len();
            (pending.target.clone(), typed, caret)
        } else {
            let Ok(target) = snapshot.note(&choice.note) else {
                return;
            };
            let style = self.link_editor.style;
            let link = match &choice.heading {
                // Links slice: an alias or attached file.
                None if choice.special.is_some() => super::links_view::special_link(
                    ctx,
                    snapshot,
                    style,
                    &view.note_id,
                    &choice.note,
                    choice.special.as_ref().unwrap(),
                    pending.label.as_deref(),
                ),
                None => crate::link_format::note_link(
                    snapshot,
                    &view.note_id,
                    style,
                    &crate::link_format::LinkRequest {
                        target_id: &choice.note,
                        fragment: crate::link_format::Fragment::None,
                        label: pending.label.as_deref(),
                        embed: false,
                    },
                ),
                Some(heading) => {
                    // The heading must still be the one listed: recheck the
                    // target's displayed text rather than trusting the list.
                    let current = target_source(&self.buffers, snapshot, &choice.note);
                    if current.map(|(_, revision)| revision).as_deref()
                        != Some(heading.revision.as_str())
                    {
                        self.notice = Some(
                            "That note's headings changed. Choose the heading again; your writing is unchanged.".into(),
                        );
                        // Drop every row and parse from the old text, so no
                        // later action can pick an outdated heading.
                        self.link_editor.headings.forget(&choice.note);
                        self.link_editor.view = None;
                        self.link_editor.observed = None;
                        return;
                    }
                    let label = heading_label(
                        pending.label.as_deref(),
                        &view.note_id,
                        target,
                        &heading.title,
                    );
                    crate::link_format::note_link(
                        snapshot,
                        &view.note_id,
                        style,
                        &crate::link_format::LinkRequest {
                            target_id: &choice.note,
                            fragment: crate::link_format::Fragment::Heading {
                                title: &heading.title,
                                anchor: &heading.anchor,
                            },
                            // Wikilinks show the heading itself unless text is typed.
                            label: if style.wiki {
                                pending.label.as_deref()
                            } else {
                                Some(&label)
                            },
                            embed: false,
                        },
                    )
                }
            };
            let link = match link {
                Ok(link) => link,
                Err(e) => {
                    self.notice = Some(e.to_string());
                    return;
                }
            };
            if choice.note == view.note_id {
                if let Some(heading) = &choice.heading {
                    // Completing inside a heading can change that heading's
                    // slug or renumber another duplicate. Check the resulting
                    // document before committing a link to the old anchor.
                    let mut preview = text.clone();
                    preview.replace_range(pending.bytes.clone(), &link);
                    let blocks = super::reader::read_blocks(&preview);
                    let stable = super::reader::heading_anchors(&blocks)
                        .ok()
                        .is_some_and(|all| {
                            all.iter().any(|h| {
                                h.index == heading.index
                                    && h.anchor == heading.anchor
                                    && h.title == heading.title
                                    && h.level == heading.level
                            })
                        });
                    if !stable {
                        self.notice = Some("That insertion would change its destination heading. Add the link outside the heading; your writing is unchanged.".into());
                        return;
                    }
                }
            }
            let caret = pending.bytes.start + link.len();
            (pending.bytes.clone(), link, caret)
        };
        let editor = view.editor;
        let source = view.note_id.clone();
        let choose = choice.choose;
        if !self.replace_link_range(
            ctx,
            &source,
            editor,
            state,
            cursor,
            range,
            &replacement,
            caret,
        ) {
            return;
        }
        if choose {
            // The edited query reopens as heading suggestions next frame.
            self.link_editor.view = None;
            self.link_editor.observed = None;
        } else {
            self.link_editor = Default::default();
        }
    }

    /// Apply a formatting command to the note's text and selection as one
    /// undoable edit, through the same editor state the text box uses.
    pub(super) fn apply_format(
        &mut self,
        ctx: &egui::Context,
        id: &str,
        format: super::format::Format,
    ) -> bool {
        self.apply_format_in(ctx, id, editor_id(id), format)
    }

    /// `apply_format` in another editor of the note (the split's).
    pub(super) fn apply_format_in(
        &mut self,
        ctx: &egui::Context,
        id: &str,
        editor: egui::Id,
        format: super::format::Format,
    ) -> bool {
        let Some(cursor) =
            egui::text_edit::TextEditState::load(ctx, editor).and_then(|s| s.cursor.char_range())
        else {
            return false;
        };
        let Some(b) = self.buffers.get(id) else {
            return false;
        };
        let (a, z) = (cursor.primary.index, cursor.secondary.index);
        let Some(edit) = super::format::apply(&b.text, (a.min(z), a.max(z)), format) else {
            return false;
        };
        self.apply_edit_in(ctx, id, editor, edit)
    }

    /// Replace the note's text and selection as one undoable step, keeping
    /// every editor invariant (activity, recovery, suggestion reset).
    pub(super) fn apply_edit(
        &mut self,
        ctx: &egui::Context,
        id: &str,
        edit: super::format::Edit,
    ) -> bool {
        self.apply_edit_in(ctx, id, editor_id(id), edit)
    }

    /// `apply_edit` through another editor of the note (the split's), with
    /// that editor's own undo history and selection.
    pub(super) fn apply_edit_in(
        &mut self,
        ctx: &egui::Context,
        id: &str,
        editor: egui::Id,
        edit: super::format::Edit,
    ) -> bool {
        let mut state = egui::text_edit::TextEditState::load(ctx, editor).unwrap_or_default();
        let cursor = state
            .cursor
            .char_range()
            .unwrap_or(CCursorRange::one(CCursor::new(0)));
        let Some(b) = self.buffers.get_mut(id) else {
            return false;
        };
        if edit.text.len() > crate::storage::MAX_NOTE_BYTES {
            self.notice = Some(
                "That change would exceed the note size limit. Your writing is unchanged.".into(),
            );
            return false;
        }
        let next = CCursorRange::two(
            CCursor::new(edit.selection.0),
            CCursor::new(edit.selection.1),
        );
        if edit.text != b.text {
            let mut undoer = state.undoer();
            undoer.add_undo(&(cursor, b.text.clone()));
            b.text = edit.text;
            let after = (next, b.text.clone());
            undoer.feed_state(ctx.input(|i| i.time), &after);
            undoer.add_undo(&after);
            state.set_undoer(undoer);
            self.last_edit = Instant::now();
            self.editor_activity = self.editor_activity.wrapping_add(1);
            self.reader_cache = None;
            if !b.conflict {
                b.error = None;
            }
            // Any open suggestion list described the old text.
            self.link_editor.view = None;
            self.link_editor.observed = None;
        }
        state.cursor.set_char_range(Some(next));
        state.store(ctx, editor);
        ctx.memory_mut(|m| m.request_focus(editor));
        ctx.request_repaint();
        true
    }

    /// Shared transaction for existing-note completion and a guarded create
    /// receipt. Both retain the same editor undo/cursor/save/recovery path.
    #[allow(clippy::too_many_arguments)]
    fn replace_link_range(
        &mut self,
        ctx: &egui::Context,
        source: &str,
        editor: egui::Id,
        mut state: egui::text_edit::TextEditState,
        cursor: CCursorRange,
        range: std::ops::Range<usize>,
        replacement: &str,
        caret: usize,
    ) -> bool {
        let Some(b) = self.buffers.get_mut(source) else {
            return false;
        };
        if range.start > range.end
            || range.end > b.text.len()
            || !b.text.is_char_boundary(range.start)
            || !b.text.is_char_boundary(range.end)
        {
            return false;
        }
        if b.text.len() - range.len() + replacement.len() > crate::storage::MAX_NOTE_BYTES {
            self.notice = Some(
                "This link would exceed the note size limit. Your writing is unchanged.".into(),
            );
            return false;
        }
        let mut undoer = state.undoer();
        undoer.add_undo(&(cursor, b.text.clone()));
        b.text.replace_range(range, replacement);
        let next = CCursorRange::one(CCursor::new(b.text[..caret].chars().count()));
        let after = (next, b.text.clone());
        undoer.feed_state(ctx.input(|i| i.time), &after);
        undoer.add_undo(&after);
        state.set_undoer(undoer);
        state.cursor.set_char_range(Some(next));
        state.store(ctx, editor);
        ctx.memory_mut(|m| m.request_focus(editor));
        self.last_edit = Instant::now();
        self.editor_activity = self.editor_activity.wrapping_add(1);
        self.reader_cache = None;
        if !b.conflict {
            b.error = None;
        }
        ctx.request_repaint();
        true
    }
}

#[path = "desktop_link_popup.rs"]
mod popup;

#[path = "desktop_editing_keys.rs"]
pub(super) mod editing_keys;

#[cfg(test)]
#[path = "desktop_link_editor_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "desktop_link_editor_more_tests.rs"]
mod more_tests;
