//! Editor commands and writing settings (editing slice).
//!
//! - Palette commands: blockquote, `%%comment%%`, inline math, math block,
//!   six coloured highlights (`desktop_highlight.rs`), list → task → plain
//!   cycling, "Insert tag", the editor menu at the caret, the table
//!   operations (`desktop_table_edit.rs`), paste as plain text, select all
//!   find matches, line numbers and "Focus on last note".
//! - In the Write view: Tab, Shift-Tab and Return inside a Markdown table
//!   move between cells (adding a row from the last one), a small floating
//!   toolbar edits the table at the caret, and pasting HTML gives Markdown
//!   (`desktop_html_md.rs`; ⇧⌘V and a setting give the plain text).
//! - Line numbers in the Write view's gutter, aligned with wrapped lines,
//!   and indentation guides under nested lists. Both read only the rows on
//!   screen; the row-to-line table is built once per laid-out text.
//! - Settings → Writing (indentation, Markdown pairing, HTML paste, default
//!   editing mode, gutter) and Settings → Spelling (learned words).
//!
//! Every text change is one undoable edit through `apply_edit`.
use super::format::{Edit, Format};
use super::palette::{Command, Entry};
use super::table_edit::{self, TableOp};
use super::*;
use egui::text::{CCursor, CCursorRange};
use std::hash::{Hash, Hasher};

/// Palette commands of this slice (besides `Command::Format` ones).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum EditCommand {
    /// Show the editor's menu at the caret.
    ContextMenu,
    /// Start a tag at the caret and list the notebook's tags.
    InsertTag,
    Table(TableOp),
    PastePlain,
    /// Turn every find match into a selection.
    SelectAllMatches,
    LineNumbers,
    /// Go back to the note open before this one.
    FocusLastNote,
}

// ---------------------------------------------------------------- helpers

fn byte_at(text: &str, chars: usize) -> usize {
    text.char_indices()
        .nth(chars)
        .map_or(text.len(), |(b, _)| b)
}

/// The note editor's selection: (secondary, primary) in characters.
pub(super) fn selection(ctx: &egui::Context, id: &str) -> Option<(usize, usize)> {
    egui::text_edit::TextEditState::load(ctx, super::link_editor::editor_id(id))
        .and_then(|s| s.cursor.char_range())
        .map(|r| (r.secondary.index, r.primary.index))
}

/// Indentation for list Tab, from settings.
pub(super) fn indent(e: &crate::settings::Editor) -> super::link_editor::editing_keys::Indent {
    super::link_editor::editing_keys::Indent {
        tabs: e.indent_tabs,
        width: e.indent_width(),
    }
}

/// The left margin of the note text: room for line numbers and the fold
/// chevrons beside them, or the editor's usual margin.
pub(super) fn text_margin(gutter: f32) -> egui::Margin {
    egui::Margin {
        left: (4.0 + gutter).round().clamp(0.0, 120.0) as i8,
        right: 4,
        top: 2,
        bottom: 2,
    }
}

/// Room the fold chevrons take left of the text (`desktop_write_folds.rs`).
const FOLD_GUTTER: f32 = 26.0;

fn number_font(ctx: &egui::Context) -> egui::FontId {
    let body = egui::TextStyle::Body.resolve(&ctx.style()).size * theme::text_scale();
    egui::FontId::monospace((body * 0.72).clamp(10.0, 16.0))
}

// ---------------------------------------------------------------- clipboard

/// What tests put on the clipboard: (text, HTML). The real clipboard is
/// never read in tests.
#[cfg(test)]
pub(super) fn inject_clipboard(ctx: &egui::Context, text: Option<&str>, html: Option<&str>) {
    let value = (text.map(str::to_owned), html.map(str::to_owned));
    ctx.data_mut(|d| d.insert_temp(egui::Id::new("editing_test_clipboard"), value));
}
#[cfg(test)]
fn clipboard(ctx: &egui::Context) -> (Option<String>, Option<String>) {
    ctx.data(|d| d.get_temp(egui::Id::new("editing_test_clipboard")))
        .unwrap_or_default()
}
#[cfg(not(test))]
fn clipboard(_ctx: &egui::Context) -> (Option<String>, Option<String>) {
    let Ok(mut board) = arboard::Clipboard::new() else {
        return (None, None);
    };
    let html = board.get().html().ok();
    let text = board.get_text().ok();
    (text, html)
}
pub(super) fn clipboard_text(ctx: &egui::Context) -> Option<String> {
    clipboard(ctx).0.map(|t| t.replace("\r\n", "\n"))
}
fn clipboard_html(ctx: &egui::Context) -> Option<String> {
    clipboard(ctx)
        .1
        .filter(|h| h.len() <= super::html_md::MAX_INPUT)
}

/// What a paste of the clipboard inserts: its HTML as Markdown when there
/// is HTML and the setting allows it, else its text (the editor menu).
pub(super) fn paste_text_for_menu(ctx: &egui::Context, html: bool) -> Option<String> {
    if html {
        if let Some(md) = clipboard_html(ctx).and_then(|h| super::html_md::to_markdown(&h)) {
            return Some(md);
        }
    }
    clipboard_text(ctx)
}

// ---------------------------------------------------------------- caches

/// The table at the caret, recomputed only when the text or caret moves:
/// (first character of the table, row, column).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct TableAt {
    pub start: usize,
    pub row: usize,
    pub column: usize,
}

fn key_of(parts: impl Hash) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    parts.hash(&mut h);
    h.finish()
}

impl NoteLabApp {
    /// The table holding the caret of note `id`, if any (cached).
    pub(super) fn table_at(&self, ctx: &egui::Context, id: &str) -> Option<TableAt> {
        let (_, caret) = selection(ctx, id)?;
        self.table_at_caret(ctx, id, caret)
    }

    /// `table_at` for a known caret (characters), without loading the
    /// editor's state (which copies its undo history).
    fn table_at_caret(&self, ctx: &egui::Context, id: &str, caret: usize) -> Option<TableAt> {
        let text = &self.buffers.get(id)?.text;
        let key = key_of((id, caret, text.len(), self.editor_activity));
        let slot = egui::Id::new("editing_table_at");
        if let Some((k, v)) = ctx.data(|d| d.get_temp::<(u64, Option<TableAt>)>(slot)) {
            if k == key {
                return v;
            }
        }
        let at = byte_at(text, caret);
        let found = table_edit::find(text, at).map(|t| {
            let (row, column) = table_edit::cell_at(text, &t, at);
            TableAt {
                start: text[..t.span.start].chars().count(),
                row,
                column,
            }
        });
        ctx.data_mut(|d| d.insert_temp(slot, (key, found)));
        found
    }

    /// Apply a table operation at the caret of the current note.
    pub(super) fn table_op(&mut self, ctx: &egui::Context, id: &str, op: TableOp) {
        let Some((_, caret)) = selection(ctx, id) else {
            return;
        };
        let Some(text) = self.buffers.get(id).map(|b| b.text.clone()) else {
            return;
        };
        match table_edit::apply(&text, caret, op) {
            Some(edit) => {
                self.apply_edit(ctx, id, edit);
            }
            None if self.table_at(ctx, id).is_none() => {
                self.notice = Some("Put the caret in a table first.".into());
            }
            None => {
                self.notice = Some(format!(
                    "{} doesn't apply here: the header row stays first and a table keeps one column.",
                    table_edit::title(op)
                ));
            }
        }
    }
}

// ---------------------------------------------------------------- palette

impl NoteLabApp {
    /// This slice's palette entries (added in `current_entries`).
    pub(super) fn editing_entries(&mut self, ctx: &egui::Context) -> Vec<Entry> {
        let current = self.current.clone();
        let no_note = current.is_none().then_some("Open a note first");
        let busy = self
            .busy
            .is_some()
            .then_some("Wait for the current operation to finish");
        let writing = no_note
            .or(busy)
            .or((self.mode != Mode::Write).then_some("Switch to Write view to format"));
        let entry = |command, title: &str, shortcut, unavailable| Entry {
            command,
            title: title.to_owned(),
            shortcut,
            unavailable,
        };
        let mut out = Vec::new();
        use Format as F;
        for (title, shortcut, format) in [
            ("Toggle blockquote", "⇧⌘U", F::Quote),
            ("Toggle comment", "⌘/", F::Comment),
            ("Toggle inline math", "⇧⌘M", F::InlineMath),
            ("Insert math block", "⌥⌘M", F::MathBlock),
            (
                "Cycle bullet, checklist and plain text",
                "⇧⌘L",
                F::CycleList,
            ),
        ] {
            out.push(entry(Command::Format(format), title, shortcut, writing));
        }
        for color in super::highlight::COLORS {
            out.push(entry(
                Command::Format(F::Mark(color)),
                color.title(),
                "",
                writing,
            ));
        }
        let e = |c| Command::Editing(c);
        out.push(entry(
            e(EditCommand::InsertTag),
            "Insert tag",
            "⇧⌘J",
            writing,
        ));
        out.push(entry(
            e(EditCommand::ContextMenu),
            "Show the editor menu at the caret",
            "⇧F10",
            writing,
        ));
        out.push(entry(
            e(EditCommand::PastePlain),
            "Paste as plain text",
            "⇧⌘V",
            writing,
        ));
        let find = super::find::state(ctx);
        out.push(entry(
            e(EditCommand::SelectAllMatches),
            "Select all find matches",
            "⌥↵",
            writing.or((!find.open || find.query.is_empty())
                .then_some("Find something in this note first (⌘F)")),
        ));
        let lines = self.notebook_settings.settings.editor.line_numbers;
        out.push(entry(
            e(EditCommand::LineNumbers),
            if lines {
                "Hide line numbers"
            } else {
                "Show line numbers"
            },
            "",
            None,
        ));
        out.push(entry(
            Command::Fold(super::write_folds::FoldCommand::Properties),
            "Fold properties",
            "",
            no_note.or((self.mode != Mode::Write).then_some("Switch to Write view to fold")),
        ));
        out.push(entry(
            e(EditCommand::FocusLastNote),
            "Focus on last note",
            "",
            self.last_other_note()
                .is_none()
                .then_some("No other note was open before this one"),
        ));
        let in_table = current
            .as_deref()
            .and_then(|id| self.table_at(ctx, id))
            .is_some();
        let table = writing.or((!in_table).then_some("Put the caret in a table"));
        for (op, title) in table_edit::OPS {
            out.push(entry(
                e(EditCommand::Table(op)),
                &format!("Table: {title}"),
                "",
                table,
            ));
        }
        out
    }

    pub(super) fn run_editing_command(&mut self, ctx: &egui::Context, command: EditCommand) {
        let Some(id) = self.current.clone() else {
            return;
        };
        match command {
            EditCommand::ContextMenu => {
                self.mode = Mode::Write;
                request_menu(ctx, &id, None);
            }
            EditCommand::InsertTag => self.insert_tag(ctx, &id),
            EditCommand::Table(op) => self.table_op(ctx, &id, op),
            EditCommand::PastePlain => {
                if let Some(text) = clipboard_text(ctx) {
                    self.replace_selection(ctx, &id, &text);
                }
            }
            EditCommand::SelectAllMatches => self.select_all_matches(ctx, &id),
            EditCommand::LineNumbers => {
                let mut next = self.notebook_settings.settings.clone();
                next.editor.line_numbers = !next.editor.line_numbers;
                self.change_settings(ctx, next);
            }
            EditCommand::FocusLastNote => match self.last_other_note() {
                Some(other) => {
                    self.visit(&other, false);
                    self.editor_focus = self.mode == Mode::Write;
                }
                None => self.notice = Some("No other note was open before this one.".into()),
            },
        }
    }

    /// Replace the selection with `text`, as one undoable edit.
    pub(super) fn replace_selection(&mut self, ctx: &egui::Context, id: &str, text: &str) {
        let Some((a, z)) = selection(ctx, id) else {
            return;
        };
        let Some(note) = self.buffers.get(id).map(|b| b.text.clone()) else {
            return;
        };
        let (from, to) = (a.min(z), a.max(z));
        let (x, y) = (byte_at(&note, from), byte_at(&note, to));
        let out = format!("{}{text}{}", &note[..x], &note[y..]);
        let caret = from + text.chars().count();
        self.apply_edit(
            ctx,
            id,
            Edit {
                text: out,
                selection: (caret, caret),
            },
        );
    }

    /// Type `#` at the caret (after a space when needed) and list tags.
    pub(super) fn insert_tag(&mut self, ctx: &egui::Context, id: &str) {
        let Some((a, z)) = selection(ctx, id) else {
            return;
        };
        let Some(note) = self.buffers.get(id).map(|b| b.text.clone()) else {
            return;
        };
        let at = byte_at(&note, a.max(z));
        let spaced = note[..at]
            .chars()
            .next_back()
            .is_some_and(|c| !c.is_whitespace());
        let insert = if spaced { " #" } else { "#" };
        let out = format!("{}{insert}{}", &note[..at], &note[at..]);
        let caret = a.max(z) + insert.chars().count();
        self.mode = Mode::Write;
        if self.apply_edit(
            ctx,
            id,
            Edit {
                text: out,
                selection: (caret, caret),
            },
        ) {
            super::tag_complete::open_after_insert(ctx, id, caret);
        }
    }

    /// Select every match of the find bar's query in the note: the current
    /// one is the editor's selection, the others become extra selections.
    pub(super) fn select_all_matches(&mut self, ctx: &egui::Context, id: &str) {
        let find = super::find::state(ctx);
        let Some(text) = self.buffers.get(id).map(|b| b.text.clone()) else {
            return;
        };
        let found = super::find::matches_in(&text, &find.query, find.case);
        if found.is_empty() {
            self.notice = Some("Nothing matches to select.".into());
            return;
        }
        // The ⌥↵ that asked must not also reach the note as a line break.
        ctx.input_mut(|i| {
            i.events.retain(|e| {
                !matches!(
                    e,
                    egui::Event::Key {
                        key: egui::Key::Enter,
                        pressed: true,
                        ..
                    }
                )
            })
        });
        let current = find.current.min(found.len() - 1);
        let primary = found[current].clone();
        let extras: Vec<_> = found
            .iter()
            .enumerate()
            .filter(|(k, _)| *k != current)
            .map(|(_, r)| r.clone())
            .collect();
        let start = text[..primary.start].chars().count();
        let end = start + text[primary.clone()].chars().count();
        self.mode = Mode::Write;
        self.apply_edit(
            ctx,
            id,
            Edit {
                text: text.clone(),
                selection: (start, end),
            },
        );
        let editor = super::link_editor::editor_id(id);
        super::multi::set_selections(ctx, id, editor, extras);
        super::find::close(ctx);
        self.notice = Some(format!(
            "{} selections. Type to change them all; Escape for one.",
            found.len()
        ));
    }
}

// ---------------------------------------------------------------- keys

/// A request to open the editor menu next frame: at the caret, or at a
/// point (Ctrl-click).
#[derive(Clone, Copy, Debug, PartialEq)]
struct MenuRequest {
    pointer: Option<egui::Pos2>,
}
fn request_key(id: &str) -> egui::Id {
    egui::Id::new(("editing_menu_request", id))
}
pub(super) fn request_menu(ctx: &egui::Context, id: &str, pointer: Option<egui::Pos2>) {
    ctx.data_mut(|d| d.insert_temp(request_key(id), Some(MenuRequest { pointer })));
    ctx.request_repaint();
}
fn take_menu_request(ctx: &egui::Context, id: &str) -> Option<MenuRequest> {
    ctx.data_mut(|d| {
        d.get_temp_mut_or_default::<Option<MenuRequest>>(request_key(id))
            .take()
    })
}

/// The one key event this frame matching `key` and `modifiers` exactly.
fn key_event(
    ctx: &egui::Context,
    key: egui::Key,
    modifiers: egui::Modifiers,
) -> Option<egui::Event> {
    ctx.input(|i| {
        i.events
            .iter()
            .find(|e| {
                matches!(e, egui::Event::Key { key: k, pressed: true, modifiers: m, .. }
                    if *k == key && m.matches_exact(modifiers))
            })
            .cloned()
    })
}
fn consume(ctx: &egui::Context, event: &egui::Event) {
    ctx.input_mut(|i| {
        if let Some(k) = i.events.iter().position(|e| e == event) {
            i.events.remove(k);
        }
    });
}

impl NoteLabApp {
    /// Before the text box reads keys (from `edit_note`): the menu and tag
    /// shortcuts, Tab and Return in tables, ⌥↵ for find matches, and
    /// pasting HTML as Markdown. `suggesting`: link suggestions own Tab
    /// and Return now.
    pub(super) fn editing_before(&mut self, ctx: &egui::Context, id: &str, suggesting: bool) {
        let editor = super::link_editor::editor_id(id);
        if !ctx.memory(|m| m.has_focus(editor)) || self.link_editor.composing() {
            return;
        }
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::SHIFT, egui::Key::F10)) {
            request_menu(ctx, id, None);
        }
        if ctx.input_mut(|i| {
            i.consume_key(
                egui::Modifiers::COMMAND | egui::Modifiers::SHIFT,
                egui::Key::J,
            )
        }) {
            self.insert_tag(ctx, id);
            return;
        }
        let multi = super::multi::load(ctx, id).is_some();
        // ⌥↵ while finding: every match becomes a selection.
        if let Some(event) = key_event(ctx, egui::Key::Enter, egui::Modifiers::ALT) {
            if super::find::state(ctx).open {
                consume(ctx, &event);
                self.select_all_matches(ctx, id);
                return;
            }
        }
        if !multi {
            self.paste_html(ctx, id);
        }
        if suggesting || multi {
            return;
        }
        // Tables: Tab, Shift-Tab and Return move between cells.
        let tab = key_event(ctx, egui::Key::Tab, egui::Modifiers::NONE).map(|e| (e, Some(false)));
        let back = key_event(ctx, egui::Key::Tab, egui::Modifiers::SHIFT).map(|e| (e, Some(true)));
        let enter = key_event(ctx, egui::Key::Enter, egui::Modifiers::NONE).map(|e| (e, None));
        let Some((event, tab)) = tab.or(back).or(enter) else {
            return;
        };
        if self.table_at(ctx, id).is_none() {
            return;
        }
        let Some((a, z)) = selection(ctx, id) else {
            return;
        };
        let Some(text) = self.buffers.get(id).map(|b| b.text.clone()) else {
            return;
        };
        let caret = a.max(z);
        let edit = match tab {
            Some(back) => table_edit::tab(&text, caret, back),
            None => table_edit::enter(&text, caret),
        };
        if let Some(edit) = edit {
            consume(ctx, &event);
            self.apply_edit(ctx, id, edit);
        }
    }

    /// A paste (not ⇧⌘V) while the clipboard holds HTML: its Markdown.
    fn paste_html(&mut self, ctx: &egui::Context, id: &str) {
        if !self.notebook_settings.settings.editor.paste_html || ctx.input(|i| i.modifiers.shift) {
            return;
        }
        let Some(event) = ctx.input(|i| {
            i.events
                .iter()
                .find(|e| matches!(e, egui::Event::Paste(_)))
                .cloned()
        }) else {
            return;
        };
        let Some(markdown) = clipboard_html(ctx).and_then(|h| super::html_md::to_markdown(&h))
        else {
            return;
        };
        consume(ctx, &event);
        self.replace_selection(ctx, id, &markdown);
    }
}

// ---------------------------------------------------------------- after the text box

/// Line numbers per laid-out row (0-based), built once per galley.
struct RowLines {
    galley: usize,
    rows: usize,
    lines: Vec<u32>,
}
fn row_lines(ctx: &egui::Context, galley: &Arc<egui::Galley>) -> Arc<RowLines> {
    let slot = egui::Id::new("editing_row_lines");
    let ptr = Arc::as_ptr(galley) as usize;
    if let Some(hit) = ctx.data(|d| d.get_temp::<Arc<RowLines>>(slot)) {
        if hit.galley == ptr && hit.rows == galley.rows.len() {
            return hit;
        }
    }
    let mut lines = Vec::with_capacity(galley.rows.len());
    let mut line = 0u32;
    for row in &galley.rows {
        lines.push(line);
        if row.ends_with_newline {
            line = line.saturating_add(1);
        }
    }
    let built = Arc::new(RowLines {
        galley: ptr,
        rows: galley.rows.len(),
        lines,
    });
    ctx.data_mut(|d| d.insert_temp(slot, built.clone()));
    built
}

impl NoteLabApp {
    /// Width of the line-number gutter for note `id` (0 when off).
    pub(super) fn write_gutter(&self, ctx: &egui::Context, id: &str) -> f32 {
        if !self.notebook_settings.settings.editor.line_numbers {
            return 0.0;
        }
        let Some(text) = self.buffers.get(id).map(|b| b.text.as_str()) else {
            return 0.0;
        };
        // Lines counted again only when the length changes.
        let slot = egui::Id::new(("editing_line_count", id));
        let count = match ctx.data(|d| d.get_temp::<(usize, usize)>(slot)) {
            Some((len, count)) if len == text.len() => count,
            _ => {
                let count = text.bytes().filter(|b| *b == b'\n').count() + 1;
                ctx.data_mut(|d| d.insert_temp(slot, (text.len(), count)));
                count
            }
        };
        let digits = count.max(10).ilog10() as f32 + 1.0;
        let font = number_font(ctx);
        digits * font.size * 0.62 + 10.0 + FOLD_GUTTER
    }

    /// After the text box (from `edit_note`): gutter numbers and list
    /// guides, the table toolbar, the editor menu, and keeping a right-click
    /// inside the selection from collapsing it.
    pub(super) fn editing_after(
        &mut self,
        ui: &mut egui::Ui,
        id: &str,
        out: &mut egui::text_edit::TextEditOutput,
        prior: Option<CCursorRange>,
        spelling: bool,
    ) {
        let ctx = ui.ctx().clone();
        // A right-click inside the selection keeps it (the text box moved
        // the caret to the pointer).
        if ctx.input(|i| i.pointer.button_pressed(egui::PointerButton::Secondary))
            && out.response.hovered()
        {
            if let (Some(prior), Some(pos)) = (prior, ctx.input(|i| i.pointer.interact_pos())) {
                let at = out
                    .galley
                    .cursor_from_pos(pos - out.galley_pos)
                    .ccursor
                    .index;
                let (a, z) = (prior.primary.index, prior.secondary.index);
                if a != z && a.min(z) <= at && at <= a.max(z) {
                    out.state.cursor.set_char_range(Some(prior));
                    out.state.clone().store(&ctx, out.response.id);
                }
            }
        }
        let e = &self.notebook_settings.settings.editor;
        let (numbers, guides) = (e.line_numbers, e.indent_guides);
        if numbers || guides {
            self.paint_gutter(ui, id, out, numbers, guides);
        }
        if let Some(reveal) =
            ctx.data_mut(|d| d.remove_temp::<bool>(egui::Id::new("editing_reveal")))
        {
            if reveal {
                if let Some(range) = out.state.cursor.char_range() {
                    let rect = out
                        .galley
                        .pos_from_ccursor(range.primary)
                        .translate(out.galley_pos.to_vec2());
                    ui.scroll_to_rect(rect.expand(48.0), Some(egui::Align::Center));
                }
            }
        }
        // Tab stays in the note while the caret is in a table.
        let table = out
            .state
            .cursor
            .char_range()
            .and_then(|r| self.table_at_caret(&ctx, id, r.primary.index));
        if out.response.has_focus() && table.is_some() {
            ctx.memory_mut(|m| {
                m.set_focus_lock_filter(
                    out.response.id,
                    egui::EventFilter {
                        tab: true,
                        horizontal_arrows: true,
                        vertical_arrows: true,
                        escape: false,
                    },
                )
            });
        }
        if let Some(table) = table {
            self.table_toolbar(ui, id, out, table);
        }
        // Ctrl-click opens the menu where it was clicked.
        if out.response.clicked()
            && ctx.input(|i| i.modifiers.ctrl && !i.modifiers.mac_cmd && !i.modifiers.alt)
        {
            if let Some(pos) = ctx.input(|i| i.pointer.interact_pos()) {
                request_menu(&ctx, id, Some(pos));
            }
        }
        self.editor_menu(
            ui,
            id,
            out,
            spelling,
            take_menu_request(&ctx, id).map(|r| r.pointer),
        );
    }

    /// Line numbers left of the text and guides under nested list levels,
    /// for the rows on screen only.
    fn paint_gutter(
        &self,
        ui: &egui::Ui,
        id: &str,
        out: &egui::text_edit::TextEditOutput,
        numbers: bool,
        guides: bool,
    ) {
        let ctx = ui.ctx();
        let galley = &out.galley;
        if galley.rows.is_empty() {
            return;
        }
        let origin = out.galley_pos;
        let clip = ui.clip_rect();
        let (top, bottom) = (clip.top() - origin.y, clip.bottom() - origin.y);
        let first = galley.rows.partition_point(|r| r.rect.max.y < top);
        // Row-to-line numbers are only needed when numbers show.
        let lines = numbers.then(|| row_lines(ctx, galley));
        // The caret's line, only when numbers show (a walk over the rows).
        let caret_line = out
            .state
            .cursor
            .char_range()
            .filter(|_| numbers)
            .map(|r| galley.from_ccursor(r.primary).rcursor.row)
            .and_then(|row| lines.as_ref()?.lines.get(row).copied());
        let font = number_font(ctx);
        let painter = ui.painter();
        let right = origin.x - FOLD_GUTTER - 4.0;
        let stroke = egui::Stroke::new(1.0, theme::rule_strong());
        let e = &self.notebook_settings.settings.editor;
        let unit_spaces = if e.indent_tabs { 0 } else { e.indent_width() };
        let mut levels: Vec<f32> = Vec::new();
        let _ = id;
        for (k, row) in galley.rows.iter().enumerate().skip(first) {
            if row.rect.min.y > bottom {
                break;
            }
            if row.rect.height() < 1.0 {
                continue;
            }
            let starts = k == 0 || galley.rows[k - 1].ends_with_newline;
            let rect = row.rect.translate(origin.to_vec2());
            if let (true, Some(lines)) = (starts, &lines) {
                let line = lines.lines[k];
                let color = if Some(line) == caret_line {
                    theme::ink()
                } else {
                    theme::mark_ink()
                };
                painter.text(
                    egui::pos2(right, rect.top() + (rect.height() - font.size) * 0.5),
                    egui::Align2::RIGHT_TOP,
                    (line + 1).to_string(),
                    font.clone(),
                    color,
                );
            }
            if !guides {
                continue;
            }
            if starts {
                levels = list_guides(row, unit_spaces);
            }
            for x in &levels {
                let x = origin.x + x;
                painter.line_segment(
                    [egui::pos2(x, rect.top()), egui::pos2(x, rect.bottom())],
                    stroke,
                );
            }
        }
    }

    /// The floating toolbar over a table holding the caret.
    fn table_toolbar(
        &mut self,
        ui: &egui::Ui,
        id: &str,
        out: &egui::text_edit::TextEditOutput,
        table: TableAt,
    ) {
        let ctx = ui.ctx().clone();
        let slot = egui::Id::new(("editing_table_toolbar", id));
        let last: Option<egui::Rect> = ctx.data(|d| d.get_temp(slot));
        let near = last.is_some_and(|r| {
            ctx.input(|i| {
                i.pointer
                    .hover_pos()
                    .is_some_and(|p| r.expand(4.0).contains(p))
            })
        });
        if !out.response.has_focus() && !near {
            return;
        }
        let at = out
            .galley
            .pos_from_ccursor(CCursor::new(table.start))
            .translate(out.galley_pos.to_vec2());
        let clip = ui.clip_rect();
        if !clip.intersects(at.expand(40.0)) {
            return;
        }
        let pos = egui::pos2(at.left(), (at.top() - 32.0).max(clip.top() + 2.0));
        let mut chosen = None;
        let shown = egui::Area::new(egui::Id::new(("table_toolbar", id)))
            .order(egui::Order::Foreground)
            .fixed_pos(pos)
            .show(&ctx, |ui| {
                egui::Frame::popup(ui.style())
                    .fill(theme::surface())
                    .stroke(egui::Stroke::new(1.0, theme::popup_border()))
                    .corner_radius(8)
                    .inner_margin(egui::Margin::symmetric(4, 3))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 2.0;
                            for (label, op) in [
                                ("Row ↑", TableOp::RowAbove),
                                ("Row ↓", TableOp::RowBelow),
                                ("Col ←", TableOp::ColumnLeft),
                                ("Col →", TableOp::ColumnRight),
                                ("Delete row", TableOp::RowDelete),
                                ("Delete col", TableOp::ColumnDelete),
                                ("Left", TableOp::AlignLeft),
                                ("Centre", TableOp::AlignCenter),
                                ("Right", TableOp::AlignRight),
                            ] {
                                let title = table_edit::title(op);
                                let b = ui.add(
                                    chrome::Action::new(label)
                                        .role(chrome::Role::Quiet)
                                        .small()
                                        .tooltip(title),
                                );
                                b.widget_info(|| {
                                    egui::WidgetInfo::labeled(egui::WidgetType::Button, true, title)
                                });
                                if b.clicked() {
                                    chosen = Some(op);
                                }
                            }
                            ui.menu_button("More…", |ui| {
                                for (op, title) in table_edit::OPS {
                                    if ui.button(title).clicked() {
                                        chosen = Some(op);
                                        ui.close_menu();
                                    }
                                }
                            });
                        });
                    });
            });
        ctx.data_mut(|d| d.insert_temp(slot, shown.response.rect));
        if let Some(op) = chosen {
            self.table_op(&ctx, id, op);
        }
    }
}

/// Where guides go on a list item's first row: under each enclosing
/// level, at the start of that level's indentation (x in galley space).
/// Tabs are one level each; spaces count `unit` per level (0: four, or two
/// when the indentation is not a multiple of four).
fn list_guides(row: &egui::epaint::text::Row, unit: usize) -> Vec<f32> {
    let lead: Vec<&egui::epaint::text::Glyph> = row
        .glyphs
        .iter()
        .take_while(|g| g.chr == ' ' || g.chr == '\t')
        .take(64)
        .collect();
    let Some(next) = row.glyphs.get(lead.len()) else {
        return Vec::new();
    };
    let marker = matches!(next.chr, '-' | '*' | '+' | '0'..='9');
    if lead.is_empty() || !marker {
        return Vec::new();
    }
    let x = |g: &egui::epaint::text::Glyph| g.pos.x + 3.0;
    if lead.iter().all(|g| g.chr == '\t') {
        return lead.iter().map(|g| x(g)).collect();
    }
    let spaces = lead.len();
    let unit = match unit {
        0 if spaces % 4 == 0 => 4,
        0 => 2,
        u => u,
    };
    (0..spaces)
        .step_by(unit.max(1))
        .map(|k| x(lead[k]))
        .collect()
}

// ---------------------------------------------------------------- settings pages

/// Settings → Writing: this slice's rows (under the existing switches).
pub(super) fn writing_settings(ui: &mut egui::Ui, e: &mut crate::settings::Editor) {
    ui.checkbox(&mut e.pair_markdown, "Pair Markdown syntax");
    chrome::note(ui, "Typing ** == ~~ or ` adds the closing marks.");
    ui.checkbox(&mut e.paste_html, "Paste HTML as Markdown");
    chrome::note(ui, "⇧⌘V always pastes the plain text.");
    ui.add_space(12.0);
    ui.label(RichText::new("Editing mode").strong());
    let mut mode = if e.editing_mode == "source" {
        "source"
    } else {
        "live"
    };
    if let Some(picked) = chrome::segmented(
        ui,
        &mut mode,
        &[("live", "Live Preview"), ("source", "Source")],
    ) {
        e.editing_mode = picked.into();
    }
    ui.add_space(12.0);
    ui.label(RichText::new("Gutter and indentation").strong());
    ui.checkbox(&mut e.line_numbers, "Line numbers");
    ui.checkbox(&mut e.indent_guides, "Indentation guides");
    ui.checkbox(&mut e.indent_tabs, "Indent using tabs");
    ui.add_enabled_ui(!e.indent_tabs, |ui| {
        let mut width = e.indent_width();
        if let Some(picked) = chrome::segmented(
            ui,
            &mut width,
            &[(2, "2 spaces"), (4, "4 spaces"), (8, "8 spaces")],
        ) {
            e.indent_width = picked as u32;
        }
    });
    chrome::note(ui, "Tab and ⇧Tab indent list items by this much.");
}

/// Settings → Spelling: the words learned here, each with Remove.
pub(super) fn dictionary_page(ui: &mut egui::Ui, next: &mut crate::settings::Settings) {
    ui.label(RichText::new("Learned words").strong());
    chrome::note(
        ui,
        "Words you taught with “Learn spelling” in Note Lab. Removing one makes the system spell checker flag it again. Words learned in other apps are kept by macOS and are not listed.",
    );
    ui.add_space(8.0);
    let words = &mut next.editor.learned_words;
    if words.is_empty() {
        chrome::note(ui, "No learned words yet.");
        return;
    }
    let mut remove = None;
    for (k, word) in words.iter().enumerate() {
        ui.horizontal(|ui| {
            ui.label(word);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let b = ui.add(chrome::Action::new("Remove").small());
                b.widget_info(|| {
                    egui::WidgetInfo::labeled(
                        egui::WidgetType::Button,
                        true,
                        format!("Remove {word}"),
                    )
                });
                if b.clicked() {
                    remove = Some(k);
                }
            });
        });
    }
    if let Some(k) = remove {
        let word = words.remove(k);
        super::spell::unlearn(&word);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn margins_make_room_for_numbers_and_chevrons() {
        assert_eq!(text_margin(0.0).left, 4);
        assert_eq!(text_margin(50.0).left, 54);
        assert_eq!(text_margin(400.0).left, 120);
    }
}
