//! Vim key bindings in the Write view (vim slice): the hooks between the
//! editors and the pure engine (`crate::vim`).
//!
//! `vim_before` runs first in `edit_note` and `pane_editor`. It hands this
//! frame's keys to the engine and applies its answers: a Normal-mode edit
//! is one undoable step through `apply_edit_in`; Insert-mode edits group
//! like typing; caret moves go through the text box's state; `u` and
//! Ctrl-R walk the editor's own history. Insert-mode keys the engine
//! passes stay in the input, so smart lists, pairing, suggestions and the
//! Live Preview widgets work as without Vim.
//!
//! `vim_after` runs after the text box: it keeps Escape and Tab in the
//! editor outside Insert mode, draws the block caret and search matches,
//! scrolls, and runs `:w`, `:q`, `:e`, `:sp`, `:vs` and `:set nu`.
//!
//! With the setting off both return at once, so the cost is one check.
//!
//! Keys and the app's shortcuts:
//! - ⌘ shortcuts never reach the engine: they act as without Vim.
//! - Escape: Vim's first (Insert → Normal, leave Visual, drop pending
//!   keys); the editor keeps the keyboard. In Insert mode an open link,
//!   tag or slash suggestion list takes the first Escape, as it does
//!   without Vim; the next one leaves Insert mode.
//! - ⌃Tab, ⌃⇧Tab, ⌃1–⌃9 and ⌃⌘arrows stay the app's in every mode (the tab
//!   and pane keys run before the editor): Vim has no meaning for them.
//!   Vim's Ctrl-I is ⌃I (or Tab in Normal mode), never ⌃Tab.
//! - Ctrl-D/U/F/B/E/Y/O/I/R/A/X/V/W are Vim's while the Write view has the
//!   keyboard outside Insert mode (no built-in shortcut uses them; the text
//!   box's own ⌃H/⌃K/⌃U/⌃W line editing is replaced there). In Insert mode
//!   Vim takes ⌃W, ⌃U, ⌃O, ⌃R, ⌃T and ⌃D; other ⌃ keys stay the text box's.
//! - Custom shortcuts (Settings → Hotkeys) run before the editor and win.
//! - While an input method is composing, every key is the input method's.
use super::*;
use crate::vim::{self as engine, Action, Align, Key, Mode as VimMode, Outcome, Undo, Vim};
use egui::text::{CCursor, CCursorRange};

/// Matches highlighted at most.
const MAX_MARKED: usize = 2000;

/// Where the text was laid out last frame (display rows for the engine).
struct Laid {
    editor: egui::Id,
    galley: Arc<egui::Galley>,
    origin: egui::Pos2,
    clip: egui::Rect,
}

#[derive(Default)]
struct Marks {
    /// (editor activity, text length, pattern, ignore case, whole words)
    key: (u64, usize, String, bool, bool),
    ranges: Vec<(usize, usize)>,
    galley: usize,
    rects: Vec<egui::Rect>,
}

/// The engine and what the hooks remember between frames.
#[derive(Default)]
struct Desk {
    vim: Vim,
    editor: Option<egui::Id>,
    note: String,
    pass: u64,
    /// The selection the engine last showed; anything else is a click.
    shown: Option<(usize, usize)>,
    cursor: usize,
    had_focus: Option<egui::Id>,
    composing: bool,
    laid: Option<Laid>,
    maps: Vec<String>,
    since: f64,
    scroll: Vec<Action>,
    reveal: bool,
    deferred: Vec<(String, egui::Id, Action)>,
    marks: Option<Marks>,
}

type Shared = Arc<Mutex<Desk>>;

fn shared(ctx: &egui::Context) -> Shared {
    ctx.data_mut(|d| {
        d.get_temp_mut_or_default::<Shared>(egui::Id::new("vim_engine"))
            .clone()
    })
}

/// What `vim_before` hands to `vim_after` for one editor this frame.
pub(super) struct VimFrame {
    editor: egui::Id,
    stroke: egui::Stroke,
}

enum Decoded {
    /// Not a key for the engine (⌘ shortcuts, releases, pastes, …).
    Not,
    /// A key press whose text comes as its own event: taken outside
    /// Insert mode so the text box does nothing with it.
    Swallow,
    Keys(Vec<Key>),
}

fn decode(event: &egui::Event) -> Decoded {
    use egui::Key as K;
    match event {
        egui::Event::Text(t) => {
            let keys: Vec<Key> = t
                .chars()
                .filter(|c| !c.is_control())
                .map(Key::Char)
                .collect();
            if keys.is_empty() {
                Decoded::Not
            } else {
                Decoded::Keys(keys)
            }
        }
        egui::Event::Key {
            key,
            pressed: true,
            modifiers: m,
            ..
        } => {
            if m.mac_cmd || (m.command && !m.ctrl) {
                return Decoded::Not;
            }
            if m.ctrl && !m.alt {
                if *key == K::OpenBracket {
                    return Decoded::Keys(vec![Key::Esc]);
                }
                let mut name = key.name().chars();
                return match (name.next(), name.next()) {
                    (Some(c), None) if c.is_ascii_alphabetic() => Decoded::Keys(vec![Key::ctrl(c)]),
                    _ => Decoded::Not,
                };
            }
            if m.alt || m.ctrl {
                return Decoded::Not;
            }
            let shifted = m.shift;
            let k = match key {
                K::Escape => Key::Esc,
                K::Enter => Key::Enter,
                K::Backspace => Key::Backspace,
                K::Delete => Key::Delete,
                K::Tab
                | K::ArrowUp
                | K::ArrowDown
                | K::ArrowLeft
                | K::ArrowRight
                | K::Home
                | K::End
                | K::PageUp
                | K::PageDown
                    if shifted =>
                {
                    // Shift with these extends the text box's selection.
                    return Decoded::Not;
                }
                K::Tab => Key::Tab,
                K::ArrowUp => Key::Up,
                K::ArrowDown => Key::Down,
                K::ArrowLeft => Key::Left,
                K::ArrowRight => Key::Right,
                K::Home => Key::Home,
                K::End => Key::End,
                K::PageUp => Key::PageUp,
                K::PageDown => Key::PageDown,
                _ => return Decoded::Swallow,
            };
            Decoded::Keys(vec![k])
        }
        _ => Decoded::Not,
    }
}

/// The clipboard and the editor's display rows, read only when a key
/// needs them.
struct DeskHost<'a> {
    ctx: &'a egui::Context,
    laid: Option<&'a Laid>,
    editor: egui::Id,
    bytes: usize,
}
impl engine::Host for DeskHost<'_> {
    fn clipboard(&mut self) -> Option<String> {
        super::editing::clipboard_text(self.ctx)
    }
    fn rows(&mut self) -> engine::Rows {
        let Some(l) = self
            .laid
            .filter(|l| l.editor == self.editor && l.galley.job.text.len() == self.bytes)
        else {
            return engine::Rows::default();
        };
        let (top_y, bottom_y) = (l.clip.top() - l.origin.y, l.clip.bottom() - l.origin.y);
        let mut starts = Vec::with_capacity(l.galley.rows.len());
        let mut at = 0;
        let (mut top, mut height) = (None, 0);
        for (i, row) in l.galley.rows.iter().enumerate() {
            starts.push(at);
            at += row.char_count_including_newline();
            if row.max_y() > top_y + 1.0 && row.min_y() < bottom_y - 1.0 {
                top.get_or_insert(i);
                height += 1;
            }
        }
        engine::Rows {
            starts,
            top: top.unwrap_or(0),
            height: height.max(1),
        }
    }
}

fn selection(ctx: &egui::Context, editor: egui::Id) -> (usize, usize) {
    egui::text_edit::TextEditState::load(ctx, editor)
        .and_then(|s| s.cursor.char_range())
        .map_or((0, 0), |r| (r.secondary.index, r.primary.index))
}
fn set_selection(ctx: &egui::Context, editor: egui::Id, sel: (usize, usize)) {
    let mut state = egui::text_edit::TextEditState::load(ctx, editor).unwrap_or_default();
    state.cursor.set_char_range(Some(CCursorRange::two(
        CCursor::new(sel.0),
        CCursor::new(sel.1),
    )));
    state.store(ctx, editor);
}

/// The block caret: the character's cell, or half a row past a line's end.
fn caret_rect(galley: &egui::Galley, at: usize) -> egui::Rect {
    let a = galley.pos_from_ccursor(CCursor::new(at));
    let b = galley.pos_from_ccursor(CCursor::new(at + 1));
    let width = if (b.min.y - a.min.y).abs() < 0.5 && b.min.x > a.min.x {
        b.min.x - a.min.x
    } else {
        a.height() * 0.5
    };
    egui::Rect::from_min_size(a.min, Vec2::new(width.max(2.0), a.height()))
}

/// Rectangles (in galley coordinates) over character ranges, in one walk.
fn match_rects(galley: &egui::Galley, ranges: &[(usize, usize)]) -> Vec<egui::Rect> {
    let mut out = Vec::new();
    let (mut start, mut k) = (0usize, 0usize);
    for row in &galley.rows {
        if k >= ranges.len() {
            break;
        }
        let end = start + row.char_count_excluding_newline();
        let next = start + row.char_count_including_newline();
        while k < ranges.len() {
            let (s, e) = ranges[k];
            if s >= next {
                break;
            }
            let (a, b) = (s.max(start), e.min(end));
            if b > a {
                out.push(egui::Rect::from_min_max(
                    egui::pos2(row.x_offset(a - start), row.min_y()),
                    egui::pos2(row.x_offset(b - start), row.max_y()),
                ));
            }
            if e <= next {
                k += 1;
            } else {
                break;
            }
        }
        start = next;
    }
    out
}

/// The note `:e` names: its path (with or without `.md`), title or file
/// name, ignoring case.
fn find_note(snapshot: &Snapshot, name: &str) -> Option<String> {
    let name = name.trim();
    let lower = name.to_lowercase();
    let stem = |p: &str| {
        let file = p.rsplit('/').next().unwrap_or(p);
        file.strip_suffix(".md").unwrap_or(file).to_lowercase()
    };
    let notes = &snapshot.notes;
    notes
        .iter()
        .find(|n| n.path == name || n.path == format!("{name}.md"))
        .or_else(|| notes.iter().find(|n| n.path.to_lowercase() == lower))
        .or_else(|| notes.iter().find(|n| n.title.to_lowercase() == lower))
        .or_else(|| notes.iter().find(|n| stem(&n.path) == lower))
        .map(|n| n.id.clone())
}

impl NoteLabApp {
    /// Before the text box (and every other key hook): the engine takes
    /// this frame's keys. `None` when Vim key bindings are off.
    pub(super) fn vim_before(
        &mut self,
        ui: &mut egui::Ui,
        id: &str,
        editor: egui::Id,
        main: bool,
    ) -> Option<VimFrame> {
        if !self.notebook_settings.settings.editor.vim_bindings {
            return None;
        }
        let ctx = ui.ctx().clone();
        let shared = shared(&ctx);
        let mut desk = shared.lock().unwrap_or_else(|e| e.into_inner());
        let frame = VimFrame {
            editor,
            stroke: ui.visuals().text_cursor.stroke,
        };
        // Back in Write view (or Vim turned back on): Normal mode.
        let pass = ctx.cumulative_pass_nr();
        if pass > desk.pass + 1 {
            desk.vim.reset();
            desk.shown = None;
        }
        desk.pass = pass;
        let settings = &self.notebook_settings.settings.editor;
        if desk.maps != settings.vim_mappings {
            desk.maps = settings.vim_mappings.clone();
            let (maps, _) = engine::parse_maps(&desk.maps);
            desk.vim.set_maps(maps);
        }
        let unit = if settings.indent_tabs {
            "\t".to_owned()
        } else {
            " ".repeat(settings.indent_width())
        };
        if desk.vim.options.indent != unit {
            desk.vim.options.indent = unit;
        }
        ctx.input(|i| {
            for e in &i.events {
                if let egui::Event::Ime(ime) = e {
                    desk.composing = match ime {
                        egui::ImeEvent::Enabled => true,
                        egui::ImeEvent::Preedit(s) => !s.is_empty(),
                        egui::ImeEvent::Commit(_) | egui::ImeEvent::Disabled => false,
                    };
                }
            }
        });
        // egui lets go of the focused widget on Escape before anything
        // runs; Vim uses Escape, so the editor keeps the keyboard.
        let escape = ctx.input(|i| {
            i.events.iter().any(|e| {
                matches!(
                    e,
                    egui::Event::Key {
                        key: egui::Key::Escape,
                        pressed: true,
                        ..
                    }
                )
            })
        });
        if escape && desk.had_focus == Some(editor) && ctx.memory(|m| m.focused().is_none()) {
            ctx.memory_mut(|m| m.request_focus(editor));
        }
        if !ctx.memory(|m| m.has_focus(editor)) || !self.buffers.contains_key(id) {
            return Some(frame);
        }
        if desk.editor != Some(editor) || desk.note != id {
            if desk.editor != Some(editor) {
                desk.vim.reset();
            }
            desk.editor = Some(editor);
            desk.note = id.to_owned();
            desk.vim.set_note(id);
            desk.shown = None;
            desk.marks = None;
        }
        if desk.composing {
            return Some(frame);
        }
        let mut sel = selection(&ctx, editor);
        if desk.shown != Some(sel) {
            // A click, a drag, or another hook moved the caret.
            if let Some(s) = desk.vim.sync(&self.buffers[id].text, sel) {
                set_selection(&ctx, editor, s);
                sel = s;
            }
            desk.cursor = match desk.vim.mode() {
                VimMode::Visual | VimMode::VisualLine if sel.1 > sel.0 => sel.1 - 1,
                _ => sel.1,
            };
            desk.shown = Some(sel);
        }
        let now = ctx.input(|i| i.time);
        if desk.vim.waiting() {
            let left = engine::MAP_TIMEOUT - (now - desk.since);
            if left <= 0.0 {
                let out = {
                    let Desk { vim, laid, .. } = &mut *desk;
                    let text = &self.buffers[id].text;
                    let mut host = DeskHost {
                        ctx: &ctx,
                        laid: laid.as_ref(),
                        editor,
                        bytes: text.len(),
                    };
                    vim.timeout(text, sel, &mut host)
                };
                sel = self.vim_apply(&ctx, id, editor, &out, &mut desk);
            } else {
                ctx.request_repaint_after(Duration::from_secs_f64(left));
            }
        }
        let events: Vec<egui::Event> = ctx.input(|i| i.events.clone());
        let mut keep = vec![true; events.len()];
        // Insert-mode keys left to the text box this frame (it types them
        // after this hook).
        let mut boxed: Vec<usize> = Vec::new();
        for (n, event) in events.iter().enumerate() {
            let insert = desk.vim.mode() == VimMode::Insert;
            let keys = match decode(event) {
                Decoded::Not => continue,
                Decoded::Swallow => {
                    keep[n] = insert;
                    continue;
                }
                Decoded::Keys(keys) => keys,
            };
            // Several characters at once (an input method's text) are
            // typed as they are.
            if insert && keys.len() > 1 {
                boxed.push(n);
                continue;
            }
            if insert && keys == [Key::Esc] && main && self.vim_popup_open(&ctx, id, sel.1) {
                continue;
            }
            // A key Vim acts on needs the text as typed so far: what the
            // text box would type later this frame is typed now instead.
            if !boxed.is_empty() && !keys.iter().all(|k| desk.vim.would_pass(*k)) {
                for p in std::mem::take(&mut boxed) {
                    keep[p] = false;
                    let Decoded::Keys(typed) = decode(&events[p]) else {
                        continue;
                    };
                    for k in typed {
                        let out = {
                            let Desk { vim, laid, .. } = &mut *desk;
                            let text = &self.buffers[id].text;
                            let mut host = DeskHost {
                                ctx: &ctx,
                                laid: laid.as_ref(),
                                editor,
                                bytes: text.len(),
                            };
                            vim.type_now(text, sel, k, &mut host)
                        };
                        sel = self.vim_apply(&ctx, id, editor, &out, &mut desk);
                    }
                }
            }
            let escape = keys == [Key::Esc];
            let mut passed = true;
            for k in keys {
                if !self.buffers.contains_key(id) {
                    break;
                }
                let was_waiting = desk.vim.waiting();
                let out = {
                    let Desk { vim, laid, .. } = &mut *desk;
                    let text = &self.buffers[id].text;
                    let mut host = DeskHost {
                        ctx: &ctx,
                        laid: laid.as_ref(),
                        editor,
                        bytes: text.len(),
                    };
                    vim.key(text, sel, k, &mut host)
                };
                passed &= out.pass;
                sel = self.vim_apply(&ctx, id, editor, &out, &mut desk);
                if desk.vim.waiting() && !was_waiting {
                    desk.since = now;
                    ctx.request_repaint_after(Duration::from_secs_f64(engine::MAP_TIMEOUT));
                }
            }
            keep[n] = passed;
            if passed {
                boxed.push(n);
            } else if escape {
                // As without Vim, Escape also drops added carets.
                super::multi::set_selections(&ctx, id, editor, Vec::new());
            }
        }
        if keep.contains(&false) {
            ctx.input_mut(|i| {
                let mut k = 0;
                i.events.retain(|_| {
                    let kept = keep.get(k).copied().unwrap_or(true);
                    k += 1;
                    kept
                });
            });
        }
        if desk.vim.mode() != VimMode::Insert {
            // The block caret replaces the text box's line.
            ui.visuals_mut().text_cursor.stroke.color = Color32::TRANSPARENT;
        }
        Some(frame)
    }

    /// An open link, tag or slash suggestion list (which takes Escape first).
    fn vim_popup_open(&self, ctx: &egui::Context, id: &str, caret: usize) -> bool {
        if self.link_editor.suggesting() || super::links_view::extra_open(ctx) {
            return true;
        }
        let text = &self.buffers[id].text;
        super::tag_complete::pending_tag(text, caret).is_some()
            || super::slash::pending_slash(text, caret).is_some()
    }

    /// Apply one engine answer; returns the selection now shown.
    fn vim_apply(
        &mut self,
        ctx: &egui::Context,
        id: &str,
        editor: egui::Id,
        out: &Outcome,
        desk: &mut Desk,
    ) -> (usize, usize) {
        let mut sel = selection(ctx, editor);
        if let Some(text) = &out.text {
            let s = out.sel.unwrap_or((out.cursor, out.cursor));
            if out.undo == Undo::Step {
                self.apply_edit_in(
                    ctx,
                    id,
                    editor,
                    super::format::Edit {
                        text: text.clone(),
                        selection: s,
                    },
                );
            } else {
                self.vim_set_text(ctx, id, editor, text.clone(), s, out.undo == Undo::Open);
            }
            sel = selection(ctx, editor);
        } else {
            if out.undo == Undo::Open {
                self.vim_undo_point(ctx, id, editor);
            }
            if let Some(s) = out.sel {
                set_selection(ctx, editor, s);
                sel = s;
            }
        }
        if out.sel.is_some() || out.text.is_some() {
            desk.reveal = true;
        }
        desk.cursor = out.cursor;
        for a in &out.actions {
            match a {
                Action::Undo(n) | Action::Redo(n) => {
                    sel = self.vim_undo(ctx, id, editor, matches!(a, Action::Redo(_)), *n, desk);
                }
                Action::Clipboard(t) => ctx.copy_text(t.clone()),
                Action::Scroll(_) | Action::Align(_) => desk.scroll.push(a.clone()),
                other => desk.deferred.push((id.to_owned(), editor, other.clone())),
            }
        }
        desk.shown = Some(sel);
        sel
    }

    /// Insert-mode text from the engine: grouped with typing in the
    /// editor's history (`open` first marks the text before it).
    fn vim_set_text(
        &mut self,
        ctx: &egui::Context,
        id: &str,
        editor: egui::Id,
        text: String,
        sel: (usize, usize),
        open: bool,
    ) {
        if text.len() > crate::storage::MAX_NOTE_BYTES {
            self.notice = Some(
                "That change would exceed the note size limit. Your writing is unchanged.".into(),
            );
            return;
        }
        let mut state = egui::text_edit::TextEditState::load(ctx, editor).unwrap_or_default();
        let cursor = state
            .cursor
            .char_range()
            .unwrap_or(CCursorRange::one(CCursor::new(0)));
        let Some(b) = self.buffers.get_mut(id) else {
            return;
        };
        let mut undoer = state.undoer();
        if open {
            undoer.add_undo(&(cursor, b.text.clone()));
        }
        b.text = text;
        let next = CCursorRange::two(CCursor::new(sel.0), CCursor::new(sel.1));
        undoer.feed_state(ctx.input(|i| i.time), &(next, b.text.clone()));
        state.set_undoer(undoer);
        state.cursor.set_char_range(Some(next));
        state.store(ctx, editor);
        if !b.conflict {
            b.error = None;
        }
        self.vim_edited();
    }

    /// Bookkeeping every change of the note's text needs.
    fn vim_edited(&mut self) {
        self.last_edit = Instant::now();
        self.editor_activity = self.editor_activity.wrapping_add(1);
        self.reader_cache = None;
        // Suggestion lists described the old text.
        let style = self.link_editor.style;
        self.link_editor = Default::default();
        self.link_editor.style = style;
    }

    /// Insert mode begins: the text as it is now is an undo step.
    fn vim_undo_point(&mut self, ctx: &egui::Context, id: &str, editor: egui::Id) {
        let mut state = egui::text_edit::TextEditState::load(ctx, editor).unwrap_or_default();
        let cursor = state
            .cursor
            .char_range()
            .unwrap_or(CCursorRange::one(CCursor::new(0)));
        let Some(b) = self.buffers.get(id) else {
            return;
        };
        let mut undoer = state.undoer();
        undoer.add_undo(&(cursor, b.text.clone()));
        state.set_undoer(undoer);
        state.store(ctx, editor);
    }

    /// `u` and Ctrl-R: the editor's own undo history, `n` steps.
    fn vim_undo(
        &mut self,
        ctx: &egui::Context,
        id: &str,
        editor: egui::Id,
        redo: bool,
        n: usize,
        desk: &mut Desk,
    ) -> (usize, usize) {
        let mut done = 0;
        for _ in 0..n.clamp(1, 1000) {
            let Some(mut state) = egui::text_edit::TextEditState::load(ctx, editor) else {
                break;
            };
            let Some(b) = self.buffers.get_mut(id) else {
                break;
            };
            let cursor = state
                .cursor
                .char_range()
                .unwrap_or(CCursorRange::one(CCursor::new(0)));
            let current = (cursor, b.text.clone());
            let mut undoer = state.undoer();
            let restored = if redo {
                undoer.redo(&current).cloned()
            } else {
                undoer.undo(&current).cloned()
            };
            let Some((range, text)) = restored else {
                break;
            };
            b.text = text;
            if !b.conflict {
                b.error = None;
            }
            // A caret at the start of what changed, not a selection.
            let at = range.primary.index.min(range.secondary.index);
            state.set_undoer(undoer);
            state
                .cursor
                .set_char_range(Some(CCursorRange::one(CCursor::new(at))));
            state.store(ctx, editor);
            self.vim_edited();
            done += 1;
        }
        if done == 0 {
            desk.vim.say(if redo {
                "Already at the newest change"
            } else {
                "Already at the oldest change"
            });
        }
        let sel = selection(ctx, editor);
        let synced = self
            .buffers
            .get(id)
            .and_then(|b| desk.vim.sync(&b.text, sel));
        if let Some(s) = synced {
            set_selection(ctx, editor, s);
            desk.cursor = s.1;
            return s;
        }
        desk.cursor = sel.1;
        sel
    }

    /// After the text box: keep Escape and Tab, draw the block caret and
    /// search matches, scroll, and run what the engine asked of the app.
    pub(super) fn vim_after(
        &mut self,
        ui: &mut egui::Ui,
        frame: Option<VimFrame>,
        out: &egui::text_edit::TextEditOutput,
    ) {
        let Some(f) = frame else {
            return;
        };
        ui.visuals_mut().text_cursor.stroke = f.stroke;
        let ctx = ui.ctx().clone();
        let shared = shared(&ctx);
        let mut desk = shared.lock().unwrap_or_else(|e| e.into_inner());
        let focused = out.response.has_focus();
        if focused {
            desk.had_focus = Some(f.editor);
        } else if desk.had_focus == Some(f.editor) {
            desk.had_focus = None;
        }
        if focused && desk.editor == Some(f.editor) {
            desk.laid = Some(Laid {
                editor: f.editor,
                galley: out.galley.clone(),
                origin: out.galley_pos,
                clip: ui.clip_rect(),
            });
            let mode = desk.vim.mode();
            let at = if desk.shown
                == out
                    .cursor_range
                    .map(|r| (r.secondary.ccursor.index, r.primary.ccursor.index))
            {
                desk.cursor
            } else {
                out.cursor_range
                    .map_or(desk.cursor, |r| r.primary.ccursor.index)
            };
            let caret = caret_rect(&out.galley, at).translate(out.galley_pos.to_vec2());
            if mode != VimMode::Insert {
                ctx.memory_mut(|m| {
                    m.set_focus_lock_filter(
                        f.editor,
                        egui::EventFilter {
                            tab: true,
                            horizontal_arrows: true,
                            vertical_arrows: true,
                            escape: true,
                        },
                    )
                });
                let shape = if mode == VimMode::Replace {
                    egui::Rect::from_min_max(
                        egui::pos2(caret.left(), caret.bottom() - 2.0),
                        caret.right_bottom(),
                    )
                } else {
                    caret
                };
                ui.painter()
                    .rect_filled(shape, 1.0, blue().gamma_multiply(0.45));
            }
            let mut scrolled = false;
            for a in std::mem::take(&mut desk.scroll) {
                scrolled = true;
                match a {
                    Action::Scroll(rows) => {
                        let h = caret.height().max(8.0);
                        ui.scroll_with_delta(Vec2::new(0.0, -(rows as f32) * h));
                    }
                    Action::Align(a) => ui.scroll_to_rect(
                        caret,
                        Some(match a {
                            Align::Top => egui::Align::Min,
                            Align::Center => egui::Align::Center,
                            Align::Bottom => egui::Align::Max,
                        }),
                    ),
                    _ => {}
                }
            }
            if std::mem::take(&mut desk.reveal) && !scrolled {
                ui.scroll_to_rect(caret.expand2(Vec2::new(0.0, 24.0)), None);
            }
            self.vim_marks(ui, &mut desk, out);
        }
        let deferred = std::mem::take(&mut desk.deferred);
        drop(desk);
        for (note, editor, action) in deferred {
            self.vim_run(&ctx, &note, editor, action);
        }
    }

    /// Search matches, highlighted until `:noh`.
    fn vim_marks(&self, ui: &egui::Ui, desk: &mut Desk, out: &egui::text_edit::TextEditOutput) {
        let Some((pattern, ignore, whole)) = desk.vim.highlight() else {
            desk.marks = None;
            return;
        };
        let text = &out.galley.job.text;
        let key = (self.editor_activity, text.len(), pattern, ignore, whole);
        let marks = desk.marks.get_or_insert_with(Marks::default);
        if marks.key != key {
            marks.ranges = engine::find_all(text, &key.2, ignore, whole, MAX_MARKED);
            marks.key = key;
            marks.galley = 0;
        }
        let galley = Arc::as_ptr(&out.galley) as usize;
        if marks.galley != galley {
            marks.rects = match_rects(&out.galley, &marks.ranges);
            marks.galley = galley;
        }
        let clip = ui.clip_rect();
        let offset = out.galley_pos.to_vec2();
        let fill = blue().gamma_multiply(0.22);
        for r in &marks.rects {
            let r = r.translate(offset);
            if r.intersects(clip) {
                ui.painter().rect_filled(r, 2.0, fill);
            }
        }
    }

    /// `:w`, `:q`, `:e`, `:sp`, `:vs`, `:set nu`.
    fn vim_run(&mut self, ctx: &egui::Context, note: &str, editor: egui::Id, action: Action) {
        let say = |ctx: &egui::Context, text: String| {
            shared(ctx)
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .vim
                .say(text);
        };
        match action {
            Action::Save => self.save(ctx, note.to_owned()),
            Action::Close => {
                if editor == super::link_editor::editor_id(note) {
                    self.close_live(ctx);
                } else if editor == super::split::editor_id(note) {
                    super::split::close(ctx);
                } else {
                    say(ctx, "Close this window with ⌘W".into());
                }
            }
            Action::Open(name) => match self.snapshot.as_ref().and_then(|s| find_note(s, &name)) {
                Some(id) => self.select(&id),
                None => say(ctx, format!("No note named “{name}”")),
            },
            Action::Split { right } => {
                let axis = if right {
                    crate::workbench::Axis::Row
                } else {
                    crate::workbench::Axis::Column
                };
                self.run_act(ctx, super::workbench_view::Act::Split(axis), None);
            }
            Action::LineNumbers(on) => {
                let mut next = self.notebook_settings.settings.clone();
                next.editor.line_numbers = on.unwrap_or(!next.editor.line_numbers);
                self.change_settings(ctx, next);
            }
            _ => {}
        }
    }

    /// The mode, keys being typed, recording and the command line, in the
    /// status bar (right to left).
    pub(super) fn vim_status(&self, ui: &mut egui::Ui) {
        if !self.notebook_settings.settings.editor.vim_bindings {
            return;
        }
        let status = shared(ui.ctx())
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .vim
            .status();
        let small = |t: &str| RichText::new(t).size(11.5);
        if let Some(line) = &status.line {
            let shown: String = line.chars().take(90).collect();
            ui.add_space(8.0);
            ui.label(small(&shown).color(ink()));
        }
        if let Some(r) = status.recording {
            ui.add_space(8.0);
            ui.label(small(&format!("recording @{r}")).color(red()));
        }
        if !status.keys.is_empty() {
            ui.add_space(8.0);
            ui.label(small(&status.keys).color(ink()));
        }
        if !status.mode.is_empty() {
            ui.add_space(10.0);
            ui.label(small(status.mode).strong().color(muted()));
        }
    }
}

/// Settings → Writing: the switch, and the mappings while it is on.
pub(super) fn settings_rows(ui: &mut egui::Ui, e: &mut crate::settings::Editor) {
    ui.checkbox(&mut e.vim_bindings, "Vim key bindings");
    chrome::note(
        ui,
        "Normal, Insert and Visual modes, operators, registers, macros and : commands while writing. ⌘ shortcuts keep working; Escape goes to Vim first.",
    );
    if !e.vim_bindings {
        return;
    }
    let caption = chrome::field_label(ui, "Vim key mappings, one per line");
    let mut text = e.vim_mappings.join("\n");
    let response = ui
        .add(
            egui::TextEdit::multiline(&mut text)
                .id_salt("vim_key_mappings")
                .hint_text("imap jk <Esc>")
                .font(egui::TextStyle::Monospace)
                .desired_rows(3)
                .desired_width(f32::INFINITY),
        )
        .labelled_by(caption.id);
    if response.changed() {
        e.vim_mappings = text
            .split('\n')
            .take(crate::settings::MAX_VIM_KEYS)
            .map(|l| l.chars().take(crate::settings::MAX_TEXT).collect())
            .collect();
        if e.vim_mappings.iter().all(|l: &String| l.trim().is_empty()) {
            e.vim_mappings.clear();
        }
    }
    let (_, errors) = engine::parse_maps(&e.vim_mappings);
    for error in errors.iter().take(4) {
        ui.label(RichText::new(error).size(12.0).color(red()));
    }
    chrome::note(
        ui,
        "nmap, imap, vmap and map (and their noremap forms), with <Esc>, <CR>, <C-w> and <Space>.",
    );
}
