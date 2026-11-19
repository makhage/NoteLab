//! Links slice: the link settings, the extra rows in `[[` suggestions
//! (aliases and attached files), suggestions after `![[`, `#^` and `[^`,
//! following links from the Write view, offering to create a note for an
//! unresolved link, renaming a heading with every link to it, adding an
//! alias, and the Read view's jump to a block.
//!
//! Every edit goes through `apply_edit` (one undoable step) or a guarded,
//! revision-checked vault write. Per-frame work is limited to the open
//! popup; anything that reads a whole note runs when the caret moves.
use super::chrome::{Action, Role};
use super::*;
use crate::block_refs::{self, BlockKind};
use crate::link_format::{self, Fragment, LinkRequest, LinkStyle, PathFormat};
use std::ops::Range;

#[path = "desktop_links_edit.rs"]
mod edit;
pub(super) use edit::add_alias;

/// Rows of each extra kind shown at most.
const EXTRA_ROWS: usize = 4;
const POPUP_ROWS: usize = 10;
/// How long a linked block stays highlighted, in seconds.
const HIGHLIGHT: f64 = 1.8;

// ---------------------------------------------------------------- settings

/// The Files page's "Links" section.
pub(super) fn link_settings(ui: &mut egui::Ui, f: &mut crate::settings::Files) {
    ui.add_space(12.0);
    ui.label(RichText::new("Links").size(13.5).strong().color(ink()));
    ui.add_space(4.0);
    ui.checkbox(&mut f.wikilinks, "Use [[wikilinks]]");
    super::chrome::note(
        ui,
        "Off: new links are written as Markdown links, [text](note.md), which other apps read too.",
    );
    ui.add_space(8.0);
    ui.label(RichText::new("New link format").size(13.0).color(ink()));
    let mut format = PathFormat::from_word(&f.link_format).word();
    if let Some(picked) = super::chrome::segmented(
        ui,
        &mut format,
        &[
            ("shortest", "Shortest possible"),
            ("relative", "Relative to the note"),
            ("absolute", "From the notebook folder"),
        ],
    ) {
        f.link_format = picked.into();
    }
    super::chrome::note(
        ui,
        "Shortest uses the note's name unless another note shares it. Renaming a note keeps each existing link in the form it was written.",
    );
}

// ---------------------------------------------------------------- aliases

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Alias {
    pub alias: String,
    pub note_id: String,
}

/// Every note's aliases, read once per snapshot.
pub(super) fn alias_index(ctx: &egui::Context, snapshot: &Snapshot) -> Arc<Vec<Alias>> {
    let key = egui::Id::new("links_alias_index");
    if let Some((rev, index)) = ctx.data(|d| d.get_temp::<(String, Arc<Vec<Alias>>)>(key)) {
        if rev == snapshot.graph_revision {
            return index;
        }
    }
    let index: Arc<Vec<Alias>> = Arc::new(
        snapshot
            .notes
            .iter()
            .flat_map(|n| {
                link_format::aliases(&n.text)
                    .into_iter()
                    .map(|alias| Alias {
                        alias,
                        note_id: n.id.clone(),
                    })
            })
            .collect(),
    );
    ctx.data_mut(|d| d.insert_temp(key, (snapshot.graph_revision.clone(), index.clone())));
    index
}

/// Aliases holding every word of `query`: exact first, then prefix, then
/// the rest. Returns the shown ones and how many matched.
fn matching_aliases<'a>(index: &'a [Alias], query: &str, limit: usize) -> (Vec<&'a Alias>, usize) {
    let query = query.trim().to_lowercase();
    if query.is_empty() {
        return (Vec::new(), 0);
    }
    let words: Vec<_> = query.split_whitespace().collect();
    let mut found: Vec<_> = index
        .iter()
        .filter_map(|a| {
            let lower = a.alias.to_lowercase();
            words.iter().all(|w| lower.contains(w)).then(|| {
                let rank = if lower == query {
                    0
                } else if lower.starts_with(&query) {
                    1
                } else {
                    2
                };
                (rank, lower, a)
            })
        })
        .collect();
    found.sort_by(|a, b| (a.0, &a.1).cmp(&(b.0, &b.1)));
    let total = found.len();
    (
        found.into_iter().take(limit).map(|(_, _, a)| a).collect(),
        total,
    )
}

impl NoteLabApp {
    /// ⌘K: notes found by an alias, labelled "alias of" their title. Plain
    /// words only; prefix matches lead, others follow the found notes.
    pub(super) fn alias_search_rows(&mut self, ctx: &egui::Context) {
        let query = self.query.trim();
        if query.is_empty() || query.contains([':', '"', '/', '(', ')']) || query.starts_with('-') {
            return;
        }
        let Some(s) = self.snapshot.clone() else {
            return;
        };
        let index = alias_index(ctx, &s);
        let (found, _) = matching_aliases(&index, query, 5);
        let lower = query.to_lowercase();
        let mut front = 0;
        for a in found {
            let Ok(note) = s.note(&a.note_id) else {
                continue;
            };
            let row = SearchRow {
                id: note.id.clone(),
                title: a.alias.clone(),
                path: note.path.clone(),
                excerpt: format!("alias of {}", note.title),
                count: 0,
                snippets: Vec::new(),
            };
            if a.alias.to_lowercase().starts_with(&lower) {
                self.search_rows.insert(front, row);
                front += 1;
            } else {
                self.search_rows.push(row);
            }
        }
    }
}

// ---------------------------------------------------------------- `[[` rows

/// A `[[` suggestion that is not a note or heading.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(super) enum Special {
    /// The note (the row's note) by this alias: `[[Note|alias]]`.
    Alias(String),
    /// A file that is not a note, by its notebook path.
    File(String),
}

/// Aliases and attached files matching a plain `[[query` (after the notes),
/// as (row note, special, why it can't be linked) with the matching total.
pub(super) fn more_choices(
    ctx: &egui::Context,
    snapshot: &Snapshot,
    style: LinkStyle,
    note_id: &str,
    query: &str,
    label: Option<&str>,
) -> (Vec<(String, Special, Option<String>)>, usize) {
    let mut out = Vec::new();
    let index = alias_index(ctx, snapshot);
    let (aliases, mut total) = matching_aliases(&index, query, EXTRA_ROWS);
    for a in aliases {
        let error = link_format::note_link(
            snapshot,
            note_id,
            style,
            &LinkRequest {
                target_id: &a.note_id,
                fragment: Fragment::None,
                label: Some(label.unwrap_or(&a.alias)),
                embed: false,
            },
        )
        .err()
        .map(|e| e.to_string());
        out.push((a.note_id.clone(), Special::Alias(a.alias.clone()), error));
    }
    let (files, more) = matching_files(ctx, query, EXTRA_ROWS);
    total += more;
    for path in files {
        out.push((note_id.to_owned(), Special::File(path), None));
    }
    (out, total)
}

/// The notebook's other files whose path holds every word of `query`.
fn matching_files(ctx: &egui::Context, query: &str, limit: usize) -> (Vec<String>, usize) {
    let query = query.trim().to_lowercase();
    if query.is_empty() {
        return (Vec::new(), 0);
    }
    let shared = super::images::library(ctx);
    let index = super::images::lock(&shared).index();
    let words: Vec<_> = query.split_whitespace().collect();
    let mut found: Vec<_> = index
        .files()
        .iter()
        .filter(|f| {
            let lower = f.path.to_lowercase();
            words.iter().all(|w| lower.contains(w))
        })
        .map(|f| {
            let name = f.path.rsplit('/').next().unwrap_or(&f.path).to_lowercase();
            (usize::from(!name.starts_with(&query)), f.path.clone())
        })
        .collect();
    found.sort();
    let total = found.len();
    (
        found.into_iter().take(limit).map(|(_, p)| p).collect(),
        total,
    )
}

fn same_name(ctx: &egui::Context, path: &str) -> usize {
    let shared = super::images::library(ctx);
    let index = super::images::lock(&shared).index();
    index.same_name(path.rsplit('/').next().unwrap_or(path))
}

/// The link a special `[[` row writes.
pub(super) fn special_link(
    ctx: &egui::Context,
    snapshot: &Snapshot,
    style: LinkStyle,
    source_id: &str,
    row_note: &str,
    special: &Special,
    typed_label: Option<&str>,
) -> crate::Result<String> {
    let typed = typed_label.map(str::trim).filter(|l| !l.is_empty());
    match special {
        Special::Alias(alias) => link_format::note_link(
            snapshot,
            source_id,
            style,
            &LinkRequest {
                target_id: row_note,
                fragment: Fragment::None,
                label: Some(typed.unwrap_or(alias)),
                embed: false,
            },
        ),
        Special::File(path) => {
            let source = snapshot.note(source_id)?;
            link_format::file_link(
                &source.path,
                path,
                same_name(ctx, path),
                style,
                typed,
                false,
            )
        }
    }
}

// ---------------------------------------------------------------- `![[`, `#^`, `[^`

/// What the caret is completing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Trigger {
    /// `![[query`: notes and files to embed.
    Embed { query: String },
    /// `[[note#^query` (or `![[note#^query`): the note's blocks.
    Block {
        note: String,
        query: String,
        embed: bool,
    },
    /// `[^query`: the note's footnotes, or a new one.
    Footnote { query: String },
}

fn char_byte(text: &str, chars: usize) -> Option<usize> {
    text.char_indices()
        .nth(chars)
        .map(|(b, _)| b)
        .or_else(|| (chars == text.chars().count()).then_some(text.len()))
}

/// Whether byte `at` is inside inline code on its line or a fenced block.
fn in_code(text: &str, line_start: usize, at: usize) -> bool {
    if text[line_start..at].matches('`').count() % 2 == 1 {
        return true;
    }
    text[..line_start]
        .lines()
        .filter(|l| {
            let t = l.trim_start();
            t.starts_with("```") || t.starts_with("~~~")
        })
        .count()
        % 2
        == 1
}

/// The trigger before char `caret` and the byte range a choice replaces
/// (including a closing `]]` or `]` right after the caret).
pub(super) fn trigger(text: &str, caret: usize) -> Option<(Trigger, Range<usize>)> {
    let byte = char_byte(text, caret)?;
    let line_start = text[..byte].rfind('\n').map_or(0, |i| i + 1);
    let before = &text[line_start..byte];
    if before.len() > 1024 {
        return None;
    }
    let rest = text[byte..].split('\n').next().unwrap_or_default();
    let found = (|| {
        let open = before.rfind("[[")?;
        let typed = &before[open + 2..];
        if typed.contains(['[', ']', '|', '\\']) {
            return None;
        }
        let start = line_start + open;
        let embed = text[..start].ends_with('!');
        let from = if embed { start - 1 } else { start };
        let end = byte + if rest.starts_with("]]") { 2 } else { 0 };
        match typed.split_once('#') {
            Some((note, fragment)) if fragment.starts_with('^') && !fragment.contains('#') => {
                Some((
                    Trigger::Block {
                        note: note.to_owned(),
                        query: fragment[1..].to_owned(),
                        embed,
                    },
                    from..end,
                ))
            }
            None if embed => Some((
                Trigger::Embed {
                    query: typed.to_owned(),
                },
                from..end,
            )),
            _ => None,
        }
    })()
    .or_else(|| {
        let open = before.rfind("[^")?;
        let typed = &before[open + 2..];
        let start = line_start + open;
        if text[..start].ends_with(['[', '\\'])
            || !typed
                .chars()
                .all(|c| c.is_alphanumeric() || c == '-' || c == '_')
        {
            return None;
        }
        let end = byte + usize::from(rest.starts_with(']'));
        Some((
            Trigger::Footnote {
                query: typed.to_owned(),
            },
            start..end,
        ))
    })?;
    (!in_code(text, line_start, found.1.start)).then_some(found)
}

/// A footnote label and its definition's text, in order of first use.
pub(super) fn footnotes(text: &str) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    let mut at = 0;
    while let Some(i) = text[at..].find("[^") {
        let start = at + i + 2;
        at = start;
        let label: String = text[start..]
            .chars()
            .take_while(|c| c.is_alphanumeric() || *c == '-' || *c == '_')
            .take(64)
            .collect();
        let after = start + label.len();
        if label.is_empty() || !text[after..].starts_with(']') {
            continue;
        }
        let line_start = text[..start - 2].rfind('\n').map_or(0, |i| i + 1);
        let definition =
            (line_start == start - 2 && text[after + 1..].starts_with(':')).then(|| {
                text[after + 2..]
                    .split('\n')
                    .next()
                    .unwrap_or_default()
                    .trim()
                    .chars()
                    .take(100)
                    .collect::<String>()
            });
        match out.iter_mut().find(|(l, _)| *l == label) {
            Some((_, d)) if d.is_empty() => *d = definition.unwrap_or_default(),
            Some(_) => {}
            None => out.push((label, definition.unwrap_or_default())),
        }
        if out.len() >= 200 {
            break;
        }
    }
    out
}

#[derive(Clone, Debug, PartialEq)]
enum Item {
    Note(String),
    File(String),
    Block {
        id: Option<String>,
        block: block_refs::TextBlock,
        excerpt: String,
    },
    Footnote(String, String),
    NewFootnote(String),
}

#[derive(Clone)]
struct Extra {
    note_id: String,
    trigger: Trigger,
    range: Range<usize>,
    /// Revision of the source text the suggestions describe.
    text_revision: String,
    /// For blocks: the note listed and the revision of its displayed text.
    target: Option<(String, String)>,
    items: Vec<Item>,
    selected: usize,
    anchor: egui::Pos2,
    popup: egui::Rect,
}

fn extra_key() -> egui::Id {
    egui::Id::new("links_extra_suggest")
}
fn load(ctx: &egui::Context) -> Option<Extra> {
    ctx.data(|d| d.get_temp::<Option<Extra>>(extra_key()))
        .flatten()
}
fn store(ctx: &egui::Context, e: Option<Extra>) {
    ctx.data_mut(|d| d.insert_temp(extra_key(), e));
}
fn request_key() -> egui::Id {
    egui::Id::new("links_extra_request")
}

/// Whether the extra suggestions are showing (other editing keys wait).
pub(super) fn extra_open(ctx: &egui::Context) -> bool {
    load(ctx).is_some_and(|e| !e.items.is_empty())
}

/// Notes whose title or path holds every word of `query`, best first.
fn rank_notes<'a>(snapshot: &'a Snapshot, query: &str, limit: usize) -> Vec<&'a Note> {
    let query = query.trim().to_lowercase();
    let words: Vec<_> = query.split_whitespace().collect();
    let mut found: Vec<_> = snapshot
        .notes
        .iter()
        .filter_map(|n| {
            let title = n.title.to_lowercase();
            let path = n.path.to_lowercase();
            words
                .iter()
                .all(|w| title.contains(w) || path.contains(w))
                .then(|| {
                    let rank = if title == query {
                        0
                    } else if title.starts_with(&query) {
                        1
                    } else {
                        2
                    };
                    (rank, path, n)
                })
        })
        .collect();
    found.sort_by(|a, b| (a.0, &a.1).cmp(&(b.0, &b.1)));
    found.into_iter().take(limit).map(|(_, _, n)| n).collect()
}

/// The displayed text of a note: its open buffer, else the snapshot.
fn displayed<'a>(app: &'a NoteLabApp, snapshot: &'a Snapshot, id: &str) -> Option<&'a str> {
    app.buffers
        .get(id)
        .map(|b| b.text.as_str())
        .or_else(|| snapshot.note(id).ok().map(|n| n.text.as_str()))
}

impl NoteLabApp {
    fn extra_items(
        &self,
        ctx: &egui::Context,
        snapshot: &Snapshot,
        note_id: &str,
        trigger: &Trigger,
    ) -> Option<(Vec<Item>, Option<(String, String)>)> {
        match trigger {
            Trigger::Embed { query } => {
                let mut items: Vec<Item> = rank_notes(snapshot, query, 8)
                    .into_iter()
                    .filter(|n| n.id != note_id)
                    .map(|n| Item::Note(n.id.clone()))
                    .collect();
                let (files, _) = if query.trim().is_empty() {
                    let shared = super::images::library(ctx);
                    let index = super::images::lock(&shared).index();
                    let files: Vec<_> = index
                        .files()
                        .iter()
                        .take(EXTRA_ROWS)
                        .map(|f| f.path.clone())
                        .collect();
                    (files, 0)
                } else {
                    matching_files(ctx, query, 6)
                };
                items.extend(files.into_iter().map(Item::File));
                Some((items, None))
            }
            Trigger::Block { note, query, .. } => {
                let named = crate::linking::wiki_candidates(snapshot, note_id, note).ok()?;
                let [target] = named.as_slice() else {
                    return None;
                };
                let text = displayed(self, snapshot, &target.id)?;
                let words: Vec<String> = query
                    .to_lowercase()
                    .split_whitespace()
                    .map(str::to_owned)
                    .collect();
                let items = block_refs::blocks(text)
                    .into_iter()
                    .filter_map(|block| {
                        let excerpt = block_refs::excerpt(text, &block);
                        let hay = format!(
                            "{} {}",
                            excerpt.to_lowercase(),
                            block.id.as_deref().unwrap_or_default().to_lowercase()
                        );
                        (!excerpt.is_empty() && words.iter().all(|w| hay.contains(w))).then(|| {
                            Item::Block {
                                id: block.id.clone(),
                                block,
                                excerpt,
                            }
                        })
                    })
                    .take(40)
                    .collect();
                Some((items, Some((target.id.clone(), crate::revision(text)))))
            }
            Trigger::Footnote { query } => {
                let text = displayed(self, snapshot, note_id)?;
                let all = footnotes(text);
                let mut next = 1usize;
                while all.iter().any(|(l, _)| *l == next.to_string()) {
                    next += 1;
                }
                let lower = query.to_lowercase();
                let mut items: Vec<Item> = all
                    .into_iter()
                    .filter(|(l, _)| l.to_lowercase().starts_with(&lower))
                    .map(|(l, d)| Item::Footnote(l, d))
                    .collect();
                items.push(Item::NewFootnote(next.to_string()));
                Some((items, None))
            }
        }
    }

    /// Before the editor reads keys: steer or accept an open suggestion.
    pub(super) fn extra_link_keys(&mut self, ctx: &egui::Context, id: &str) {
        let Some(mut e) = load(ctx).filter(|e| e.note_id == id && !e.items.is_empty()) else {
            return;
        };
        let editor = super::link_editor::editor_id(id);
        if !ctx.memory(|m| m.has_focus(editor)) || self.link_editor.suggesting() {
            return;
        }
        let pressed = |k: egui::Key| ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, k));
        if pressed(egui::Key::Escape) {
            store(ctx, None);
            ctx.memory_mut(|m| m.request_focus(editor));
            return;
        }
        let count = e.items.len();
        if pressed(egui::Key::ArrowDown) {
            e.selected = (e.selected + 1) % count;
        } else if pressed(egui::Key::ArrowUp) {
            e.selected = (e.selected + count - 1) % count;
        } else if pressed(egui::Key::Enter) || pressed(egui::Key::Tab) {
            let at = e.selected;
            self.accept_extra(ctx, &e, at);
            return;
        }
        store(ctx, Some(e));
    }

    /// After the editor: find a trigger at the caret and show its choices.
    pub(super) fn extra_link_suggestions(
        &mut self,
        ui: &egui::Ui,
        id: &str,
        out: &egui::text_edit::TextEditOutput,
        moved: bool,
    ) {
        let ctx = ui.ctx().clone();
        let requested = ctx.data_mut(|d| d.remove_temp::<bool>(request_key()).unwrap_or(false));
        let in_popup = load(&ctx).is_some_and(|e| {
            ctx.input(|i| {
                i.pointer
                    .interact_pos()
                    .is_some_and(|p| e.popup.contains(p))
            })
        });
        if (!out.response.has_focus() && !in_popup) || self.link_editor.suggesting() {
            if load(&ctx).is_some() {
                store(&ctx, None);
            }
            return;
        }
        if moved || requested {
            let next = (|| {
                let range = out.state.cursor.char_range()?;
                if range.primary.index != range.secondary.index {
                    return None;
                }
                let snapshot = self.snapshot.clone()?;
                let text = &self.buffers.get(id)?.text;
                let (trigger, replace) = trigger(text, range.primary.index)?;
                let text_revision = crate::revision(text);
                let (items, target) = self.extra_items(&ctx, &snapshot, id, &trigger)?;
                let caret = out
                    .galley
                    .pos_from_ccursor(range.primary)
                    .translate(out.galley_pos.to_vec2());
                let kept = load(&ctx)
                    .filter(|e| e.trigger == trigger)
                    .map_or(0, |e| e.selected.min(items.len().saturating_sub(1)));
                Some(Extra {
                    note_id: id.to_owned(),
                    trigger,
                    range: replace,
                    text_revision,
                    target,
                    items,
                    selected: kept,
                    anchor: caret.left_bottom() + Vec2::new(0.0, 4.0),
                    popup: egui::Rect::NOTHING,
                })
            })();
            store(&ctx, next);
        }
        let Some(mut e) = load(&ctx).filter(|e| e.note_id == id) else {
            return;
        };
        let Some(snapshot) = self.snapshot.clone() else {
            return;
        };
        let mut chosen = None;
        let heading = match &e.trigger {
            Trigger::Embed { .. } => "Embed a note or file".to_owned(),
            Trigger::Block { .. } => {
                match e.target.as_ref().and_then(|(t, _)| snapshot.note(t).ok()) {
                    Some(n) if n.id == id => "Blocks in this note".to_owned(),
                    Some(n) => format!("Blocks in {}", n.title),
                    None => "Blocks".to_owned(),
                }
            }
            Trigger::Footnote { .. } => "Footnotes".to_owned(),
        };
        let shown = egui::Area::new(egui::Id::new("links_extra_popup"))
            .order(egui::Order::Foreground)
            .fixed_pos(e.anchor)
            .constrain_to(ctx.screen_rect())
            .show(&ctx, |ui| {
                egui::Frame::popup(ui.style())
                    .fill(theme::surface())
                    .stroke(egui::Stroke::new(1.0, theme::popup_border()))
                    .corner_radius(8)
                    .inner_margin(egui::Margin::same(6))
                    .show(ui, |ui| {
                        ui.set_width(380.0_f32.min(ctx.screen_rect().width() - 32.0));
                        ui.label(RichText::new(&heading).size(12.0).color(muted()));
                        ui.add_space(2.0);
                        if e.items.is_empty() {
                            super::chrome::note(
                                ui,
                                "Nothing to link here yet. Keep typing, or press Esc.",
                            );
                            return;
                        }
                        egui::ScrollArea::vertical()
                            .max_height(POPUP_ROWS as f32 * 34.0)
                            .show(ui, |ui| {
                                ui.spacing_mut().item_spacing.y = 1.0;
                                for (i, item) in e.items.iter().enumerate() {
                                    let (title, detail) = describe(&snapshot, item);
                                    let row = ui
                                        .push_id(("links_extra_row", i), |ui| {
                                            super::chrome::list_row(
                                                ui,
                                                i == e.selected,
                                                &title,
                                                &detail,
                                            )
                                        })
                                        .inner;
                                    if i == e.selected {
                                        row.scroll_to_me(None);
                                    }
                                    if row.clicked() {
                                        chosen = Some(i);
                                    }
                                }
                            });
                    });
            });
        e.popup = shown.response.rect;
        store(&ctx, Some(e.clone()));
        if let Some(i) = chosen {
            self.accept_extra(&ctx, &e, i);
        }
    }

    fn accept_extra(&mut self, ctx: &egui::Context, e: &Extra, index: usize) {
        store(ctx, None);
        let Some(item) = e.items.get(index).cloned() else {
            return;
        };
        let Some(snapshot) = self.snapshot.clone() else {
            return;
        };
        let Some(text) = self.buffers.get(&e.note_id).map(|b| b.text.clone()) else {
            return;
        };
        if crate::revision(&text) != e.text_revision || e.range.end > text.len() {
            return;
        }
        let style = self.notebook_settings.link_style();
        let embed = matches!(
            e.trigger,
            Trigger::Embed { .. } | Trigger::Block { embed: true, .. }
        );
        let replace = |text: &str, with: &str| {
            let mut out = text.to_owned();
            out.replace_range(e.range.clone(), with);
            let caret = out[..e.range.start + with.len()].chars().count();
            (out, caret)
        };
        let result: crate::Result<(String, usize)> = match &item {
            Item::Note(target) => link_format::note_link(
                &snapshot,
                &e.note_id,
                style,
                &LinkRequest {
                    target_id: target,
                    fragment: Fragment::None,
                    label: None,
                    embed: true,
                },
            )
            .map(|link| replace(&text, &link)),
            Item::File(path) => snapshot.note(&e.note_id).and_then(|source| {
                link_format::file_link(&source.path, path, same_name(ctx, path), style, None, true)
                    .map(|link| replace(&text, &link))
            }),
            Item::Footnote(label, _) => Ok(replace(&text, &format!("[^{label}]"))),
            Item::NewFootnote(label) => {
                let (with_ref, _) = replace(&text, &format!("[^{label}]"));
                let body = with_ref.trim_end_matches(['\n', '\r', ' ', '\t']);
                let out = format!("{body}\n\n[^{label}]: ");
                let caret = out.chars().count();
                Ok((out, caret))
            }
            Item::Block { id, block, .. } => {
                let Some((target, revision)) = e.target.clone() else {
                    return;
                };
                match self.link_block(
                    ctx,
                    &snapshot,
                    e,
                    &text,
                    &target,
                    &revision,
                    id.clone(),
                    block,
                    style,
                    embed,
                ) {
                    Some(r) => r,
                    None => return,
                }
            }
        };
        match result {
            Ok((out, caret)) => {
                self.apply_edit(
                    ctx,
                    &e.note_id,
                    super::format::Edit {
                        text: out,
                        selection: (caret, caret),
                    },
                );
            }
            Err(err) => self.notice = Some(format!("{err}. Your writing is unchanged.")),
        }
    }

    /// A link to a block, naming the block first when it has no name yet.
    /// In this note, both changes are one edit; in another note, the name is
    /// written to that note's text and saved with its revision check.
    #[allow(clippy::too_many_arguments)]
    fn link_block(
        &mut self,
        ctx: &egui::Context,
        snapshot: &Snapshot,
        e: &Extra,
        text: &str,
        target: &str,
        revision: &str,
        id: Option<String>,
        block: &block_refs::TextBlock,
        style: LinkStyle,
        embed: bool,
    ) -> Option<crate::Result<(String, usize)>> {
        let current = displayed(self, snapshot, target)?.to_owned();
        if crate::revision(&current) != *revision {
            self.notice = Some(
                "That note changed. Choose the block again; your writing is unchanged.".into(),
            );
            return None;
        }
        let link_for = |name: &str| {
            link_format::note_link(
                snapshot,
                &e.note_id,
                style,
                &LinkRequest {
                    target_id: target,
                    fragment: Fragment::Block(name),
                    label: None,
                    embed,
                },
            )
        };
        let finish = |text: &str, link: &str, shift: usize| {
            let mut out = text.to_owned();
            let range = e.range.start + shift..e.range.end + shift;
            out.replace_range(range.clone(), link);
            let caret = out[..range.start + link.len()].chars().count();
            (out, caret)
        };
        if let Some(name) = id {
            return Some(link_for(&name).map(|link| finish(text, &link, 0)));
        }
        let name = block_refs::fresh_id(&current);
        let (at, insert) = block_refs::id_insertion(&current, block, &name)?;
        let link = match link_for(&name) {
            Ok(link) => link,
            Err(err) => return Some(Err(err)),
        };
        if target == e.note_id {
            // One undoable edit: the name and the link.
            let mut out = text.to_owned();
            if at <= e.range.start {
                out.insert_str(at, &insert);
                return Some(Ok(finish(&out, &link, insert.len())));
            }
            if at < e.range.end {
                self.notice =
                    Some("Choose a different block; this one holds the link being written.".into());
                return None;
            }
            out.insert_str(at, &insert);
            return Some(Ok(finish(&out, &link, 0)));
        }
        // Another note: name its block through its buffer and save it.
        if self.busy.is_some() {
            self.notice = Some(
                "Wait for the current operation to finish, then choose the block again.".into(),
            );
            return None;
        }
        let note = snapshot.note(target).ok()?.clone();
        let buffer = self
            .buffers
            .entry(target.to_owned())
            .or_insert_with(|| EditBuffer::from_note(&note));
        if buffer.conflict {
            self.notice = Some(format!(
                "{} has a conflict to resolve first; your writing is unchanged.",
                note.title
            ));
            return None;
        }
        let clean = !buffer.dirty();
        buffer.text.insert_str(at, &insert);
        if clean {
            self.save(ctx, target.to_owned());
            self.notice = Some(format!(
                "Named the block ^{name} in {} and linked to it.",
                note.title
            ));
        } else {
            self.notice = Some(format!(
                "Named the block ^{name} in {}'s unsaved writing; save {} to keep it.",
                note.title, note.title
            ));
        }
        Some(Ok(finish(text, &link, 0)))
    }

    /// Insert `![[` at the caret and list notes and files to embed.
    fn insert_embed(&mut self, ctx: &egui::Context) {
        let Some(id) = self.current.clone() else {
            return;
        };
        let editor = super::link_editor::editor_id(&id);
        let Some(text) = self.buffers.get(&id).map(|b| b.text.clone()) else {
            return;
        };
        let range = egui::text_edit::TextEditState::load(ctx, editor)
            .and_then(|s| s.cursor.char_range())
            .map(|r| {
                let (a, z) = (r.primary.index, r.secondary.index);
                (a.min(z), a.max(z))
            })
            .unwrap_or_else(|| {
                let n = text.chars().count();
                (n, n)
            });
        let (Some(from), Some(to)) = (char_byte(&text, range.0), char_byte(&text, range.1)) else {
            return;
        };
        let mut out = text.clone();
        out.replace_range(from..to, "![[]]");
        let caret = range.0 + 3;
        self.mode = Mode::Write;
        if self.apply_edit(
            ctx,
            &id,
            super::format::Edit {
                text: out,
                selection: (caret, caret),
            },
        ) {
            ctx.data_mut(|d| d.insert_temp(request_key(), true));
        }
    }
}

fn describe(snapshot: &Snapshot, item: &Item) -> (String, String) {
    match item {
        Item::Note(id) => match snapshot.note(id) {
            Ok(n) => (n.title.clone(), n.path.clone()),
            Err(_) => (id.clone(), String::new()),
        },
        Item::File(path) => (
            path.rsplit('/').next().unwrap_or(path).to_owned(),
            format!("File · {path}"),
        ),
        Item::Block { id, block, excerpt } => {
            let kind = match block.kind {
                BlockKind::Paragraph => "Paragraph",
                BlockKind::ListItem => "List item",
                BlockKind::Quote => "Quote",
                BlockKind::Table => "Table",
            };
            (
                excerpt.clone(),
                match id {
                    Some(id) => format!("{kind} · ^{id}"),
                    None => format!("{kind} · gets a new name when linked"),
                },
            )
        }
        Item::Footnote(label, definition) => (
            format!("[^{label}]"),
            if definition.is_empty() {
                "Used in this note".to_owned()
            } else {
                definition.clone()
            },
        ),
        Item::NewFootnote(label) => (
            "New footnote".to_owned(),
            format!("Adds [^{label}] here and its text at the end of the note"),
        ),
    }
}

// ---------------------------------------------------------------- blocks in Read view

#[derive(Clone)]
struct Focus {
    id: String,
    scroll: bool,
    since: Option<f64>,
    created: f64,
}
fn focus_key() -> egui::Id {
    egui::Id::new("links_block_focus")
}

/// The block a link just opened, while it is highlighted.
pub(super) fn focused_block(ctx: &egui::Context) -> Option<String> {
    let focus: Focus = ctx.data(|d| d.get_temp(focus_key()))?;
    let now = ctx.input(|i| i.time);
    let alive = match focus.since {
        Some(since) => now - since < HIGHLIGHT,
        None => now - focus.created < 5.0,
    };
    if !alive {
        ctx.data_mut(|d| d.remove::<Focus>(focus_key()));
        return None;
    }
    Some(focus.id)
}

/// Whether a block jump still has to scroll (offscreen text must be drawn).
pub(super) fn block_scroll_pending(ctx: &egui::Context) -> bool {
    ctx.data(|d| d.get_temp::<Focus>(focus_key()))
        .is_some_and(|f| f.scroll)
}

/// The linked block was drawn at `rect`: scroll to it once; returns how
/// strong its highlight is now (1 fading to 0).
pub(super) fn block_shown(ui: &egui::Ui, rect: egui::Rect) -> f32 {
    let ctx = ui.ctx();
    let Some(mut focus) = ctx.data(|d| d.get_temp::<Focus>(focus_key())) else {
        return 0.0;
    };
    let now = ctx.input(|i| i.time);
    if focus.scroll {
        ui.scroll_to_rect(rect, Some(egui::Align::Center));
        focus.scroll = false;
        focus.since = Some(now);
        ctx.data_mut(|d| d.insert_temp(focus_key(), focus.clone()));
    }
    let age = now - focus.since.unwrap_or(now);
    ctx.request_repaint_after(std::time::Duration::from_millis(50));
    (1.0 - (age / HIGHLIGHT).clamp(0.0, 1.0)) as f32
}

/// A Read view jump to `#^name`: highlight and scroll to the block, or say
/// it is missing. Returns false for other fragments (headings).
pub(super) fn jump_to_block(
    ctx: &egui::Context,
    notice: &mut Option<String>,
    blocks: &[ReadBlock],
    fragment: &str,
) -> bool {
    let Some(id) = fragment.strip_prefix('^') else {
        return false;
    };
    if super::reader::has_block(blocks, id) {
        let created = ctx.input(|i| i.time);
        ctx.data_mut(|d| {
            d.insert_temp(
                focus_key(),
                Focus {
                    id: id.to_owned(),
                    scroll: true,
                    since: None,
                    created,
                },
            )
        });
        ctx.request_repaint();
    } else {
        let name: String = id.chars().take(64).collect();
        *notice = Some(format!(
            "Opened the note, but its block ^{name} was not found in the displayed text."
        ));
    }
    true
}

// ---------------------------------------------------------------- following links

/// Where a followed link opens.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Open {
    Here,
    Split,
}

/// The modifiers of this frame's click: (Command, Option).
fn click_modifiers(ctx: &egui::Context) -> (bool, bool) {
    ctx.input(|i| {
        let mut m = i.modifiers;
        for e in &i.events {
            if let egui::Event::PointerButton { modifiers, .. } = e {
                m = m.plus(*modifiers);
            }
        }
        (m.command, m.alt)
    })
}

/// The link whose source text holds byte `at`: (raw destination, wiki, span).
pub(super) fn link_at(text: &str, at: usize) -> Option<(String, bool, Range<usize>)> {
    use pulldown_cmark::{Event, LinkType, Options, Parser, Tag};
    for (event, span) in Parser::new_ext(text, Options::ENABLE_WIKILINKS).into_offset_iter() {
        if span.start > at {
            break;
        }
        if let Event::Start(
            Tag::Link {
                link_type,
                dest_url,
                ..
            }
            | Tag::Image {
                link_type,
                dest_url,
                ..
            },
        ) = event
        {
            // A wikilink's span can stop before its last `]`.
            let end = span.end + usize::from(text[span.end..].starts_with(']'));
            if span.start <= at && at < end {
                let wiki = matches!(link_type, LinkType::WikiLink { .. });
                return Some((
                    crate::graph::link_destination(link_type, &dest_url).to_owned(),
                    wiki,
                    span,
                ));
            }
        }
    }
    None
}

/// What a link from `source_id` names: (target text, fragment), decoded once.
fn split_destination(destination: &str) -> Option<(String, Option<String>)> {
    let decoded = crate::graph::decode_destination(destination)?;
    Some(match decoded.split_once('#') {
        Some((t, f)) => (t.to_owned(), Some(f.to_owned())),
        None => (decoded, None),
    })
}

/// A new note's path for an unresolved link, by the graph's own reading of
/// it: a name goes where new notes go; a path is followed from the note
/// (Markdown) or from the notebook folder (wikilinks).
pub(super) fn create_path(
    snapshot: &Snapshot,
    source_id: &str,
    target: &str,
    wiki: bool,
    new_note_folder: &str,
) -> Option<String> {
    let target = target.trim();
    if target.is_empty()
        || target.chars().any(char::is_control)
        || super::images::is_embedded_file(target)
    {
        return None;
    }
    let source = snapshot.note(source_id).ok()?;
    let mut path = if wiki && !target.contains('/') {
        format!("{new_note_folder}{target}")
    } else {
        let base = if wiki {
            ""
        } else {
            source.path.rsplit_once('/').map_or("", |(p, _)| p)
        };
        crate::linking::join(base, target)?
    };
    if !path.to_lowercase().ends_with(".md") {
        if !wiki {
            return None;
        }
        path.push_str(".md");
    }
    crate::storage::validate_note_path(&path).ok()?;
    let lower = path.to_lowercase();
    (!snapshot
        .notes
        .iter()
        .any(|n| n.path.to_lowercase() == lower))
    .then_some(path)
}

/// An offer to create the note an unresolved link names.
#[derive(Clone, Debug)]
pub(super) struct CreateOffer {
    pub path: String,
    pub name: String,
}

impl NoteLabApp {
    /// Follow a link written in note `source_id`.
    pub(super) fn follow_destination(
        &mut self,
        ctx: &egui::Context,
        source_id: &str,
        destination: &str,
        wiki: bool,
        how: Open,
    ) {
        let link = reader::ReadLink {
            destination: destination.to_owned(),
            wiki,
        };
        if link.is_external() {
            ctx.open_url(egui::OpenUrl::new_tab(destination));
            return;
        }
        let Some((target, fragment)) = split_destination(destination) else {
            self.notice = Some("This link has an invalid destination.".into());
            return;
        };
        let Some(snapshot) = self.snapshot.clone() else {
            return;
        };
        if !target.is_empty() && !wiki && !target.to_lowercase().ends_with(".md") {
            self.notice = Some("Open files from Read view, or ⌘-click them there.".into());
            return;
        }
        let found = crate::linking::link_candidates(
            &snapshot,
            source_id,
            &target.replace('%', "%25"),
            wiki,
        )
        .unwrap_or_default();
        match found.as_slice() {
            [note] => {
                let id = note.id.clone();
                match how {
                    Open::Split => super::split::open(ctx, &id),
                    Open::Here => match fragment.filter(|f| !f.is_empty()) {
                        Some(f) => self.select_reference(&id, Some(&f), wiki),
                        None => self.select(&id),
                    },
                }
            }
            [] => self.offer_create(source_id, &target, wiki),
            _ => {
                let t: String = target.chars().take(160).collect();
                self.notice = Some(format!(
                    "Several notes match {t}. Choose a path in Connections."
                ));
            }
        }
    }

    /// Write view: ⌘-click follows the link under the pointer; ⌘⌥-click
    /// opens it in the right split.
    pub(super) fn write_link_click(
        &mut self,
        ui: &egui::Ui,
        id: &str,
        out: &egui::text_edit::TextEditOutput,
    ) {
        if !out.response.clicked() {
            return;
        }
        let ctx = ui.ctx().clone();
        let (command, option) = click_modifiers(&ctx);
        if !command {
            return;
        }
        let Some(pos) = ctx.input(|i| i.pointer.interact_pos()) else {
            return;
        };
        let cursor = out.galley.cursor_from_pos(pos - out.galley_pos);
        let Some(b) = self.buffers.get(id) else {
            return;
        };
        let Some(byte) = char_byte(&b.text, cursor.ccursor.index) else {
            return;
        };
        let Some((destination, wiki, _)) = link_at(&b.text, byte) else {
            return;
        };
        // Files open in their own app, as from Read view.
        let file = reader::ReadLink {
            destination: destination.clone(),
            wiki,
        };
        let _scope = super::images::NoteScope::enter(&b.path);
        if super::images::open_file_link(ui, &file) {
            return;
        }
        let how = if option { Open::Split } else { Open::Here };
        // Followed after this frame's drawing (`links_dialogs`).
        self.links.follow = Some((id.to_owned(), destination, wiki, how));
    }

    /// The palette's "Follow link at cursor".
    fn follow_link_at_cursor(&mut self, ctx: &egui::Context) {
        let Some(id) = self.current.clone() else {
            return;
        };
        let at = egui::text_edit::TextEditState::load(ctx, super::link_editor::editor_id(&id))
            .and_then(|s| s.cursor.char_range())
            .map(|r| r.primary.index);
        let found = at.and_then(|at| {
            let text = &self.buffers.get(&id)?.text;
            link_at(text, char_byte(text, at)?)
        });
        match found {
            Some((destination, wiki, _)) => {
                self.follow_destination(ctx, &id, &destination, wiki, Open::Here)
            }
            None => self.notice = Some("Put the caret in a link to follow it.".into()),
        }
    }

    /// Read view: a click follows the link; ⌘-click opens it in a new tab;
    /// an unresolved link offers to create its note.
    pub(super) fn follow_read_link(&mut self, ctx: &egui::Context, link: &reader::ReadLink) {
        let Some(current) = self.current.clone() else {
            return;
        };
        let (command, _) = click_modifiers(ctx);
        let connection = split_destination(&link.destination).and_then(|_| {
            let decoded = crate::graph::decode_destination(&link.destination)?;
            self.snapshot
                .as_ref()?
                .neighbors(&current, false)
                .ok()?
                .into_iter()
                .find(|c| c.target_text == decoded && c.provenance == link.provenance())
                .cloned()
        });
        match connection {
            Some(c) if c.resolution == "missing" => {
                let target = c
                    .target_text
                    .split('#')
                    .next()
                    .unwrap_or_default()
                    .to_owned();
                self.offer_create(&current, &target, link.wiki);
            }
            Some(c) if command && c.resolution == "resolved" => {
                if let Some(id) = c.target_id {
                    self.open_in_new_tab(ctx, &id);
                }
            }
            // mm-polish: a diagram's `internal-link` node names a note
            // without being a link in the note's text.
            None if link.wiki && self.note_named(&link.destination).is_some() => {
                let Some(id) = self.note_named(&link.destination) else {
                    return;
                };
                if command {
                    self.open_in_new_tab(ctx, &id);
                } else {
                    self.reader_jump = None;
                    self.select_reference(&id, None, true);
                }
            }
            _ => self.follow_link(link),
        }
    }

    /// Ask whether to create the note an unresolved link names.
    pub(super) fn offer_create(&mut self, source_id: &str, target: &str, wiki: bool) {
        let Some(snapshot) = self.snapshot.clone() else {
            return;
        };
        let folder = if wiki && !target.contains('/') {
            self.new_note_folder()
        } else {
            String::new()
        };
        match create_path(&snapshot, source_id, target, wiki, &folder) {
            Some(path) => {
                let name = std::path::Path::new(&path)
                    .file_stem()
                    .map(|s| s.to_string_lossy().into_owned())
                    .unwrap_or_default();
                self.links.create = Some(CreateOffer { path, name });
            }
            None => {
                let t: String = target.chars().take(160).collect();
                self.notice = Some(format!(
                    "No note matches {t}, and that name can't be used for a new note here."
                ));
            }
        }
    }
}

// ---------------------------------------------------------------- state and dialogs

/// The links slice's dialogs.
#[derive(Default)]
pub(super) struct LinksState {
    pub create: Option<CreateOffer>,
    /// A Write view ⌘-click to follow: (source, destination, wiki, where).
    follow: Option<(String, String, bool, Open)>,
    heading: Option<HeadingRename>,
    alias: Option<AliasDialog>,
}

struct HeadingRename {
    note_id: String,
    revision: String,
    /// Byte range of the heading's words in the note.
    title: Range<usize>,
    old: String,
    typed: String,
    focus: bool,
    error: Option<String>,
}

struct AliasDialog {
    note_id: String,
    typed: String,
    focus: bool,
    error: Option<String>,
}

/// Background results.
pub(super) enum Done {
    Heading {
        title: String,
        own_links: usize,
        result: crate::Result<crate::storage::LinkPlanReport>,
    },
}

/// Palette commands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum LinkCommand {
    RenameHeading,
    FollowLink,
    AddAlias,
    InsertEmbed,
}

impl NoteLabApp {
    pub(super) fn link_entries(&self) -> Vec<super::palette::Entry> {
        let busy = self
            .busy
            .is_some()
            .then_some("Wait for the current operation to finish");
        let no_note = self.current.is_none().then_some("Open a note first");
        let write = (self.mode != Mode::Write).then_some("Switch to Write view");
        let entry = |command, title: &str, unavailable| super::palette::Entry {
            command: super::palette::Command::Links(command),
            title: title.to_owned(),
            shortcut: "",
            unavailable,
        };
        vec![
            entry(
                LinkCommand::RenameHeading,
                "Rename heading (updates links)…",
                no_note.or(busy).or(write),
            ),
            entry(
                LinkCommand::FollowLink,
                "Follow link at cursor",
                no_note.or(write),
            ),
            entry(LinkCommand::AddAlias, "Add alias…", no_note.or(busy)),
            entry(
                LinkCommand::InsertEmbed,
                "Insert embed",
                no_note.or(busy).or(write),
            ),
        ]
    }

    pub(super) fn run_link_command(&mut self, ctx: &egui::Context, command: LinkCommand) {
        match command {
            LinkCommand::RenameHeading => self.start_heading_rename(ctx),
            LinkCommand::FollowLink => self.follow_link_at_cursor(ctx),
            LinkCommand::AddAlias => {
                if let Some(id) = self.current.clone() {
                    self.links.alias = Some(AliasDialog {
                        note_id: id,
                        typed: String::new(),
                        focus: true,
                        error: None,
                    });
                }
            }
            LinkCommand::InsertEmbed => self.insert_embed(ctx),
        }
    }

    fn start_heading_rename(&mut self, ctx: &egui::Context) {
        let Some(id) = self.current.clone() else {
            return;
        };
        let Some(b) = self.buffers.get(&id) else {
            return;
        };
        if b.dirty() || b.conflict {
            self.notice = Some("Save this note first, then rename the heading.".into());
            return;
        }
        let caret = egui::text_edit::TextEditState::load(ctx, super::link_editor::editor_id(&id))
            .and_then(|s| s.cursor.char_range())
            .map(|r| r.primary.index);
        let found = caret.and_then(|c| edit::heading_at(&b.text, char_byte(&b.text, c)?));
        match found {
            Some(title) => {
                let old = b.text[title.clone()].to_owned();
                self.links.heading = Some(HeadingRename {
                    note_id: id,
                    revision: b.base_revision.clone(),
                    title,
                    typed: old.clone(),
                    old,
                    focus: true,
                    error: None,
                });
            }
            None => self.notice = Some("Put the caret on a heading line to rename it.".into()),
        }
    }

    /// The links slice's dialogs and continuations (called each frame).
    pub(super) fn links_dialogs(&mut self, ctx: &egui::Context) {
        if let Some((source, destination, wiki, how)) = self.links.follow.take() {
            self.follow_destination(ctx, &source, &destination, wiki, how);
        }
        self.create_dialog(ctx);
        self.heading_dialog(ctx);
        self.alias_dialog(ctx);
    }

    fn create_dialog(&mut self, ctx: &egui::Context) {
        let Some(offer) = self.links.create.clone() else {
            return;
        };
        let mut open = true;
        let (mut go, mut cancel) = (false, false);
        super::chrome::dialog(
            ctx,
            "links_create_window",
            "Create this note?",
            440.0,
            super::chrome::Place::Centre,
            Some(&mut open),
            |ui| {
                ui.label(
                    RichText::new(format!("No note is called “{}” yet.", offer.name)).size(14.5),
                );
                ui.add_space(6.0);
                super::chrome::note(
                    ui,
                    &format!("It will be made at {} and opened.", offer.path),
                );
                super::chrome::footer(ui, |ui| {
                    go = ui
                        .add_enabled(
                            self.busy.is_none(),
                            Action::new("Create and open").role(Role::Primary),
                        )
                        .clicked();
                    cancel = ui.add(Action::new("Cancel")).clicked();
                });
            },
        );
        if go {
            if let Some(v) = self.vault.clone() {
                let path = offer.path.clone();
                let text = format!("# {}\n\n", offer.name);
                self.job(ctx, "Creating note", move || {
                    AppEvent::FileOp(super::file_ops::Outcome::Created {
                        result: v.create(&path, &text).and_then(|n| Ok((n, v.snapshot()?))),
                        notice: format!("Created {path} for the link."),
                    })
                });
            }
            self.links.create = None;
        } else if cancel || !open {
            self.links.create = None;
        }
    }

    fn heading_dialog(&mut self, ctx: &egui::Context) {
        let Some(mut d) = self.links.heading.take() else {
            return;
        };
        let mut open = true;
        let (mut go, mut cancel) = (false, false);
        let links = self
            .snapshot
            .as_ref()
            .and_then(|s| s.neighbors(&d.note_id, true).ok())
            .map_or(0, |l| l.iter().filter(|c| c.fragment.is_some()).count());
        super::chrome::dialog(
            ctx,
            "links_heading_window",
            "Rename heading",
            460.0,
            super::chrome::Place::Centre,
            Some(&mut open),
            |ui| {
                let label = super::chrome::field_label(ui, "New heading");
                let field = ui
                    .add(
                        super::chrome::text_field(&mut d.typed, &d.old)
                            .id_salt("links_heading_field"),
                    )
                    .labelled_by(label.id);
                if std::mem::take(&mut d.focus) {
                    field.request_focus();
                }
                ui.add_space(4.0);
                super::chrome::note(
                    ui,
                    &if links > 0 {
                        format!(
                            "Links to “{}” in every note are updated. {} into this note can point at a heading.",
                            d.old,
                            if links == 1 { "1 link".to_owned() } else { format!("{links} links") }
                        )
                    } else {
                        format!("Links to “{}” in every note are updated.", d.old)
                    },
                );
                if let Some(e) = &d.error {
                    ui.add_space(6.0);
                    ui.label(RichText::new(e).size(13.0).color(red()));
                }
                let changed = !d.typed.trim().is_empty() && d.typed.trim() != d.old.trim();
                super::chrome::footer(ui, |ui| {
                    go = ui
                        .add_enabled(
                            changed && self.busy.is_none(),
                            Action::new("Rename").role(Role::Primary),
                        )
                        .clicked();
                    cancel = ui.add(Action::new("Cancel")).clicked();
                });
                go |= changed
                    && self.busy.is_none()
                    && field.lost_focus()
                    && ui.input(|i| i.key_pressed(egui::Key::Enter));
            },
        );
        if cancel || !open {
            return;
        }
        if go {
            match self.plan_heading_rename(&d) {
                Ok((primary, plan, own_links)) => {
                    let (Some(v), id, rev) =
                        (self.vault.clone(), d.note_id.clone(), d.revision.clone())
                    else {
                        return;
                    };
                    let title = d.typed.trim().to_owned();
                    self.job(ctx, "Renaming heading", move || {
                        AppEvent::Links(Done::Heading {
                            result: v.apply_link_plan((&id, &rev, &primary), plan),
                            title,
                            own_links,
                        })
                    });
                    return;
                }
                Err(e) => d.error = Some(e),
            }
        }
        self.links.heading = Some(d);
    }

    /// The renamed note's new text, the rewrites of other notes' links, and
    /// how many links in the note itself changed.
    fn plan_heading_rename(
        &self,
        d: &HeadingRename,
    ) -> Result<(String, crate::link_rewrite::RewritePlan, usize), String> {
        let snapshot = self.snapshot.clone().ok_or("Open the notebook first")?;
        let note = snapshot.note(&d.note_id).map_err(|e| e.to_string())?;
        if note.revision != d.revision {
            return Err("This note changed. Close this and rename the heading again.".into());
        }
        let edits = edit::heading_edits(&snapshot, &d.note_id, d.title.clone(), d.typed.trim())?;
        let mut plan = crate::link_rewrite::edit_plan(&snapshot, edits)
            .ok_or("Some links overlap the heading; edit them first")?;
        let at = plan
            .rewrites
            .iter()
            .position(|r| r.source_id == d.note_id)
            .ok_or("The heading did not change")?;
        let primary = plan.rewrites.remove(at);
        Ok((primary.text, plan, primary.links))
    }

    pub(super) fn links_done(&mut self, ctx: &egui::Context, done: Done) {
        let _ = ctx;
        match done {
            Done::Heading {
                title,
                own_links,
                result,
            } => match result {
                Ok(report) => {
                    self.apply_snapshot(report.snapshot);
                    self.reader_cache = None;
                    let links = own_links + report.links_updated;
                    let notes = report.notes_updated.len() + usize::from(own_links > 0);
                    let mut message = format!("Renamed the heading to “{title}”.");
                    if links > 0 {
                        message.push_str(&format!(
                            " Updated {} in {}.",
                            if links == 1 {
                                "1 link".to_owned()
                            } else {
                                format!("{links} links")
                            },
                            if notes == 1 {
                                "1 note".to_owned()
                            } else {
                                format!("{notes} notes")
                            }
                        ));
                    }
                    for (path, e) in report.failed.iter().take(3) {
                        message.push_str(&format!(" Could not update links in {path}: {e}."));
                    }
                    self.notice = Some(message);
                }
                Err(e) => self.notice = Some(format!("The heading was not renamed: {e}")),
            },
        }
    }

    fn alias_dialog(&mut self, ctx: &egui::Context) {
        let Some(mut d) = self.links.alias.take() else {
            return;
        };
        let mut open = true;
        let (mut go, mut cancel) = (false, false);
        super::chrome::dialog(
            ctx,
            "links_alias_window",
            "Add alias",
            420.0,
            super::chrome::Place::Centre,
            Some(&mut open),
            |ui| {
                let label = super::chrome::field_label(ui, "Another name for this note");
                let field = ui
                    .add(
                        super::chrome::text_field(&mut d.typed, "Alias")
                            .id_salt("links_alias_field"),
                    )
                    .labelled_by(label.id);
                if std::mem::take(&mut d.focus) {
                    field.request_focus();
                }
                ui.add_space(4.0);
                super::chrome::note(
                    ui,
                    "Kept in the note's properties (aliases). It appears in [[ suggestions and in search.",
                );
                if let Some(e) = &d.error {
                    ui.add_space(6.0);
                    ui.label(RichText::new(e).size(13.0).color(red()));
                }
                let ready = !d.typed.trim().is_empty();
                super::chrome::footer(ui, |ui| {
                    go = ui
                        .add_enabled(ready, Action::new("Add alias").role(Role::Primary))
                        .clicked();
                    cancel = ui.add(Action::new("Cancel")).clicked();
                });
                go |= ready && field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            },
        );
        if cancel || !open {
            return;
        }
        if go {
            let alias = d.typed.trim().to_owned();
            let next = self
                .buffers
                .get(&d.note_id)
                .ok_or_else(|| "Open the note first".to_owned())
                .and_then(|b| add_alias(&b.text, &alias));
            match next {
                Ok(text) => {
                    let selection = egui::text_edit::TextEditState::load(
                        ctx,
                        super::link_editor::editor_id(&d.note_id),
                    )
                    .and_then(|s| s.cursor.char_range())
                    .map_or((0, 0), |r| (r.primary.index, r.primary.index));
                    let grown =
                        text.chars().count() - self.buffers[&d.note_id].text.chars().count();
                    let caret = selection.0 + grown;
                    if self.apply_edit(
                        ctx,
                        &d.note_id,
                        super::format::Edit {
                            text,
                            selection: (caret, caret),
                        },
                    ) {
                        self.notice = Some(format!("Added the alias “{alias}”."));
                    }
                    return;
                }
                Err(e) => d.error = Some(e),
            }
        }
        self.links.alias = Some(d);
    }

    /// After a rename changed canvases: an open board shows the new file.
    pub(super) fn reload_open_canvas(&mut self, ctx: &egui::Context, paths: &[String]) {
        if let Some(b) = super::canvas_view::board(ctx) {
            if paths.contains(&b.path) && !b.dirty && !b.saving {
                let path = b.path.clone();
                self.open_canvas(ctx, &path);
            }
        }
    }
}

#[cfg(test)]
#[path = "desktop_links_tests.rs"]
mod tests;
