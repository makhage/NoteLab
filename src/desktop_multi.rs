//! Multiple selections while writing: ⌘D selects the word at the caret,
//! then adds the next occurrence of the selected text each time; ⌥-click
//! and ⌥⌘↑/↓ add carets (`desktop_editing_keys.rs`). Typing, Backspace and
//! Delete then change every selection the same way, as one undoable step.
//! Escape (or moving the caret elsewhere) goes back to one.
use super::*;
use std::ops::Range;

#[derive(Clone, Default, Debug, PartialEq)]
pub(super) struct Multi {
    pub note_id: String,
    /// Extra selections (byte ranges) besides the editor's own; empty
    /// ranges are carets.
    pub extra: Vec<Range<usize>>,
}

fn key() -> egui::Id {
    egui::Id::new("multi_selections")
}
/// The main editor keeps one slot for every note; another editor of a note
/// (the split's) has its own, so its carets never leak into the main one.
fn slot(note: &str, editor: egui::Id) -> egui::Id {
    if editor == super::link_editor::editor_id(note) {
        key()
    } else {
        key().with(editor)
    }
}
pub(super) fn load(ctx: &egui::Context, note: &str) -> Option<Multi> {
    load_in(ctx, note, super::link_editor::editor_id(note))
}
pub(super) fn load_in(ctx: &egui::Context, note: &str, editor: egui::Id) -> Option<Multi> {
    ctx.data(|d| d.get_temp::<Option<Multi>>(slot(note, editor)))
        .flatten()
        .filter(|m| m.note_id == note && !m.extra.is_empty())
}
fn store(ctx: &egui::Context, note: &str, editor: egui::Id, m: Option<Multi>) {
    ctx.data_mut(|d| d.insert_temp(slot(note, editor), m));
}
/// Editing slice: make `extra` (byte ranges) the extra selections, as
/// find's "Select all matches" does; none goes back to one selection.
pub(super) fn set_selections(
    ctx: &egui::Context,
    note: &str,
    editor: egui::Id,
    extra: Vec<Range<usize>>,
) {
    let m = (!extra.is_empty()).then(|| Multi {
        note_id: note.to_owned(),
        extra,
    });
    store(ctx, note, editor, m);
}

fn byte(text: &str, chars: usize) -> usize {
    text.char_indices()
        .nth(chars)
        .map_or(text.len(), |(b, _)| b)
}

/// The word around byte `at`.
fn word_at(text: &str, at: usize) -> Range<usize> {
    let is_word = |c: char| c.is_alphanumeric() || c == '_';
    let start = text[..at]
        .char_indices()
        .rev()
        .take_while(|(_, c)| is_word(*c))
        .last()
        .map_or(at, |(i, _)| i);
    let end = text[at..]
        .char_indices()
        .take_while(|(_, c)| is_word(*c))
        .last()
        .map_or(at, |(i, c)| at + i + c.len_utf8());
    start..end
}

/// The next occurrence of `needle` after `from`, wrapping, avoiding `taken`.
fn next_occurrence(
    text: &str,
    needle: &str,
    from: usize,
    taken: &[Range<usize>],
) -> Option<Range<usize>> {
    if needle.is_empty() {
        return None;
    }
    let free = |r: &Range<usize>| !taken.iter().any(|t| t.start < r.end && r.start < t.end);
    text[from..]
        .match_indices(needle)
        .map(|(i, m)| from + i..from + i + m.len())
        .chain(
            text[..from]
                .match_indices(needle)
                .map(|(i, m)| i..i + m.len()),
        )
        .find(free)
}

/// One edit made around the primary selection: the old text from `before`
/// characters ahead of it to `after` characters past it became `inserted`.
#[derive(Debug, PartialEq)]
pub(super) struct Change {
    before: usize,
    after: usize,
    inserted: String,
}

/// Work out the edit the editor made, given its selection before and, when
/// known, its caret after (the end of what it inserted). The caret settles
/// edits a plain comparison cannot: Backspace and Delete beside a repeated
/// letter, or typing a letter next to the same letter.
pub(super) fn change(
    old: &str,
    new: &str,
    primary: Range<usize>,
    caret: Option<usize>,
) -> Option<Change> {
    if primary.start > primary.end || primary.end > old.len() {
        return None;
    }
    let mut prefix = old
        .bytes()
        .zip(new.bytes())
        .take_while(|(a, b)| a == b)
        .count();
    while !old.is_char_boundary(prefix) {
        prefix -= 1;
    }
    let mut suffix = old
        .bytes()
        .rev()
        .zip(new.bytes().rev())
        .take_while(|(a, b)| a == b)
        .count();
    while !old.is_char_boundary(old.len() - suffix) || !new.is_char_boundary(new.len() - suffix) {
        suffix -= 1;
    }
    // The edit replaced old[start..end] with new[start..new_end].
    let tail = |c: usize| new.len() - c;
    let (start, end, new_end) = match caret.filter(|&c| {
        c <= new.len()
            && new.is_char_boundary(c)
            && tail(c) <= suffix
            && tail(c) <= old.len() - primary.end
    }) {
        Some(c) => (prefix.min(primary.start).min(c), old.len() - tail(c), c),
        None => {
            // Prefer the longest unchanged text after the selection.
            let s = suffix.min(old.len() - primary.end);
            let start = prefix
                .min(primary.start)
                .min(old.len() - s)
                .min(new.len() - s);
            (start, old.len() - s, new.len() - s)
        }
    };
    if start > new_end || start > primary.start || end < primary.end {
        return None;
    }
    Some(Change {
        before: old[start..primary.start].chars().count(),
        after: old[primary.end..end].chars().count(),
        inserted: new[start..new_end].to_owned(),
    })
}

/// Apply `c` at the primary selection and at every extra selection of
/// `old`, returning the text, the extras' carets and the primary caret
/// (bytes). An edit reaching past the start or end of the text stops there
/// (Backspace at the very start does nothing); carets at one spot merge.
pub(super) fn apply_all(
    old: &str,
    primary: Range<usize>,
    extras: &[Range<usize>],
    c: &Change,
) -> Option<(String, Vec<Range<usize>>, usize)> {
    let fits = |r: &Range<usize>| {
        r.start <= r.end
            && r.end <= old.len()
            && old.is_char_boundary(r.start)
            && old.is_char_boundary(r.end)
    };
    if !fits(&primary) || !extras.iter().all(fits) {
        return None;
    }
    let back = |at: usize| match c.before {
        0 => at,
        n => old[..at]
            .char_indices()
            .rev()
            .nth(n - 1)
            .map_or(0, |(i, _)| i),
    };
    let forward = |at: usize| {
        old[at..]
            .char_indices()
            .nth(c.after)
            .map_or(old.len(), |(i, _)| at + i)
    };
    let mut edits: Vec<(Range<usize>, bool)> = extras
        .iter()
        .map(|r| (back(r.start)..forward(r.end), false))
        .collect();
    edits.push((back(primary.start)..forward(primary.end), true));
    // The primary first among equal ranges, so a duplicate extra goes.
    edits.sort_by_key(|(r, primary)| (r.start, r.end, !*primary));
    edits.dedup_by(|later, kept| later.0 == kept.0);
    // Overlapping selections cannot be edited together.
    if edits.windows(2).any(|w| w[0].0.end > w[1].0.start) {
        return None;
    }
    let mut text = String::with_capacity(old.len() + edits.len() * c.inserted.len());
    let (mut last, mut carets, mut caret) = (0, Vec::new(), 0);
    for (r, is_primary) in &edits {
        text.push_str(&old[last..r.start]);
        text.push_str(&c.inserted);
        last = r.end;
        if *is_primary {
            caret = text.len();
        } else {
            carets.push(text.len()..text.len());
        }
    }
    text.push_str(&old[last..]);
    Some((text, carets, caret))
}

/// The caret `column` characters into the line above (or below) the line
/// holding byte `at`, clamped to that line's length; `None` past the first
/// (last) line.
pub(super) fn caret_on_line(text: &str, at: usize, column: usize, down: bool) -> Option<usize> {
    let start = text[..at].rfind('\n').map_or(0, |i| i + 1);
    let (from, to) = if down {
        let next = at + text[at..].find('\n')? + 1;
        (
            next,
            text[next..].find('\n').map_or(text.len(), |i| next + i),
        )
    } else {
        let end = start.checked_sub(1)?;
        (text[..end].rfind('\n').map_or(0, |i| i + 1), end)
    };
    Some(
        text[from..to]
            .char_indices()
            .nth(column)
            .map_or(to, |(i, _)| from + i),
    )
}

/// Add a caret at byte `at`, or remove the extra caret already there,
/// keeping the editor's own selection `primary`. Returns how many carets
/// and selections there are now.
pub(super) fn toggle_caret(
    ctx: &egui::Context,
    note: &str,
    editor: egui::Id,
    at: usize,
    primary: Range<usize>,
) -> usize {
    let mut m = load_in(ctx, note, editor).unwrap_or(Multi {
        note_id: note.to_owned(),
        extra: Vec::new(),
    });
    if let Some(i) = m.extra.iter().position(|r| *r == (at..at)) {
        m.extra.remove(i);
    } else if !(primary.start <= at && at <= primary.end)
        && !m.extra.iter().any(|r| r.start <= at && at <= r.end)
    {
        m.extra.push(at..at);
    }
    let count = m.extra.len() + 1;
    store(ctx, note, editor, (!m.extra.is_empty()).then_some(m));
    count
}

impl NoteLabApp {
    /// ⌘D: select the word at the caret, then each next occurrence.
    pub(super) fn add_next_selection(&mut self, ctx: &egui::Context, id: &str) {
        self.add_next_selection_in(ctx, id, super::link_editor::editor_id(id));
    }
    /// ⌘D in another editor of the note (the split's).
    pub(super) fn add_next_selection_in(
        &mut self,
        ctx: &egui::Context,
        id: &str,
        editor: egui::Id,
    ) {
        let Some(mut state) = egui::text_edit::TextEditState::load(ctx, editor) else {
            return;
        };
        let Some(range) = state.cursor.char_range() else {
            return;
        };
        let Some(text) = self.buffers.get(id).map(|b| b.text.clone()) else {
            return;
        };
        let (a, z) = (
            range.primary.index.min(range.secondary.index),
            range.primary.index.max(range.secondary.index),
        );
        let (start, end) = (byte(&text, a), byte(&text, z));
        if start == end {
            // First press: select the word under the caret.
            let w = word_at(&text, start);
            if w.is_empty() {
                return;
            }
            let (ca, cz) = (
                text[..w.start].chars().count(),
                text[..w.end].chars().count(),
            );
            state
                .cursor
                .set_char_range(Some(egui::text::CCursorRange::two(
                    egui::text::CCursor::new(ca),
                    egui::text::CCursor::new(cz),
                )));
            state.store(ctx, editor);
            return;
        }
        let needle = &text[start..end];
        let mut m = load_in(ctx, id, editor).unwrap_or(Multi {
            note_id: id.to_owned(),
            extra: Vec::new(),
        });
        let mut taken = m.extra.clone();
        taken.push(start..end);
        let from = taken.iter().map(|r| r.end).max().unwrap_or(end);
        match next_occurrence(&text, needle, from, &taken) {
            Some(r) => {
                m.extra.push(r);
                self.notice = Some(format!(
                    "{} selections. Type to change them all; Escape for one.",
                    m.extra.len() + 1
                ));
                store(ctx, id, editor, Some(m));
            }
            None => self.notice = Some("No more occurrences.".into()),
        }
    }

    /// After the editor ran: repeat its edit at every extra selection.
    pub(super) fn follow_multi(
        &mut self,
        ctx: &egui::Context,
        id: &str,
        before: Option<(String, Range<usize>)>,
        out: &egui::text_edit::TextEditOutput,
    ) {
        self.follow_multi_in(ctx, id, super::link_editor::editor_id(id), before, out);
    }
    /// `follow_multi` for another editor of the note (the split's).
    pub(super) fn follow_multi_in(
        &mut self,
        ctx: &egui::Context,
        id: &str,
        editor: egui::Id,
        before: Option<(String, Range<usize>)>,
        out: &egui::text_edit::TextEditOutput,
    ) {
        let Some(m) = load_in(ctx, id, editor) else {
            return;
        };
        let escape = ctx.input(|i| i.key_pressed(egui::Key::Escape));
        if escape || !out.response.has_focus() {
            store(ctx, id, editor, None);
            if escape {
                // Back to one caret, still writing.
                ctx.memory_mut(|mem| mem.request_focus(editor));
            }
            return;
        }
        let Some((old, primary)) = before else {
            return;
        };
        let Some(new) = self.buffers.get(id).map(|b| b.text.clone()) else {
            return;
        };
        // Undo and redo restore whole steps, already at every selection.
        let undo = ctx.input(|i| {
            i.events.iter().any(|e| {
                matches!(e, egui::Event::Key { key: egui::Key::Z | egui::Key::Y, pressed: true, modifiers, .. } if modifiers.command)
            })
        });
        if undo {
            store(ctx, id, editor, None);
            return;
        }
        if new == old {
            // The caret moved away from the selections: back to one.
            let moved = out.state.cursor.char_range().is_some_and(|r| {
                let at = byte(&new, r.primary.index);
                at < primary.start || at > primary.end
            });
            if moved && !ctx.input(|i| i.modifiers.command) {
                store(ctx, id, editor, None);
            }
            return;
        }
        let caret = out
            .state
            .cursor
            .char_range()
            .filter(|r| r.primary.index == r.secondary.index)
            .map(|r| byte(&new, r.primary.index));
        let applied = change(&old, &new, primary.clone(), caret)
            .and_then(|c| apply_all(&old, primary.clone(), &m.extra, &c));
        let Some((text, carets, caret)) = applied else {
            store(ctx, id, editor, None);
            return;
        };
        let caret_chars = text[..caret.min(text.len())].chars().count();
        // Replace the editor's own one-place edit with the all-places one.
        if let Some(b) = self.buffers.get_mut(id) {
            b.text = old.clone();
        }
        self.apply_edit_in(
            ctx,
            id,
            editor,
            super::format::Edit {
                text,
                selection: (caret_chars, caret_chars),
            },
        );
        store(
            ctx,
            id,
            editor,
            Some(Multi {
                note_id: id.to_owned(),
                extra: carets,
            }),
        );
    }

    /// ⌥⌘↑ / ⌥⌘↓: a caret on the line above the highest caret (below the
    /// lowest), at the main caret's column or the end of a shorter line.
    /// In any editor of the note: the main one or the split's.
    pub(super) fn add_caret_line_in(
        &mut self,
        ctx: &egui::Context,
        id: &str,
        editor: egui::Id,
        down: bool,
    ) {
        let Some(range) =
            egui::text_edit::TextEditState::load(ctx, editor).and_then(|s| s.cursor.char_range())
        else {
            return;
        };
        let Some(text) = self.buffers.get(id).map(|b| b.text.as_str()) else {
            return;
        };
        let caret = byte(text, range.primary.index);
        let line_start = text[..caret].rfind('\n').map_or(0, |i| i + 1);
        let column = text[line_start..caret].chars().count();
        let mut m = load_in(ctx, id, editor).unwrap_or(Multi {
            note_id: id.to_owned(),
            extra: Vec::new(),
        });
        let edges = m.extra.iter().map(|r| if down { r.end } else { r.start });
        let from = if down {
            edges.chain([caret]).max()
        } else {
            edges.chain([caret]).min()
        };
        let Some(at) = from.and_then(|from| caret_on_line(text, from, column, down)) else {
            return;
        };
        let (a, z) = (range.primary.index, range.secondary.index);
        let primary = byte(text, a.min(z))..byte(text, a.max(z));
        if (primary.start <= at && at <= primary.end)
            || m.extra.iter().any(|r| r.start <= at && at <= r.end)
        {
            return;
        }
        m.extra.push(at..at);
        self.notice = Some(format!(
            "{} carets. Type to edit them all; Escape for one.",
            m.extra.len() + 1
        ));
        store(ctx, id, editor, Some(m));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_and_next_occurrences() {
        let text = "cat dog cat bird cat";
        assert_eq!(word_at(text, 1), 0..3);
        assert_eq!(word_at(text, 3), 0..3);
        assert_eq!(next_occurrence(text, "cat", 3, &[0..3]), Some(8..11));
        assert_eq!(
            next_occurrence(text, "cat", 20, &[0..3, 8..11]),
            Some(17..20)
        );
        assert_eq!(
            next_occurrence(text, "cat", 0, &[0..3, 8..11, 17..20]),
            None
        );
    }

    #[test]
    fn typing_replaces_every_selection_and_backspace_follows_carets() {
        // Primary selection "cat" at 0..3 replaced by "fox"; extras at 8..11, 17..20.
        let old = "cat dog cat bird cat";
        let new = "fox dog cat bird cat";
        let c = change(old, new, 0..3, Some(3)).unwrap();
        let (text, carets, caret) = apply_all(old, 0..3, &[8..11, 17..20], &c).unwrap();
        assert_eq!(text, "fox dog fox bird fox");
        assert_eq!(carets, [11..11, 20..20]);
        assert_eq!(caret, 3);
        // Then Backspace at every caret.
        let after = "fo dog fox bird fox";
        let c = change(&text, after, 3..3, Some(2)).unwrap();
        let (text, _, caret) = apply_all(&text, 3..3, &carets, &c).unwrap();
        assert_eq!(text, "fo dog fo bird fo");
        assert_eq!(caret, 2);
        // Primary not first: an extra before it shifts its caret.
        let old = "ab ab ab";
        let new = "ab ab Xb";
        let c = change(old, new, 6..7, None).unwrap();
        let (text, _, caret) = apply_all(old, 6..7, &[0..1, 3..4], &c).unwrap();
        assert_eq!(text, "Xb Xb Xb");
        assert_eq!(caret, 7);
    }

    /// Apply the editor's own edit at `primary` (given as the text it made
    /// and its caret after) at every caret too.
    fn everywhere(old: &str, primary: usize, new: &str, caret: usize, extras: &[usize]) -> String {
        let extras: Vec<_> = extras.iter().map(|&e| e..e).collect();
        let c = change(old, new, primary..primary, Some(caret)).unwrap();
        apply_all(old, primary..primary, &extras, &c).unwrap().0
    }

    #[test]
    fn carets_on_several_lines_type_and_delete_alike() {
        let old = "hello\nworld\nabc";
        // Carets after "hel", "wor" and "ab": typing "l" next to an "l"
        // must not be read as a change to the following letters.
        assert_eq!(
            everywhere(old, 3, "helllo\nworld\nabc", 4, &[9, 14]),
            "helllo\nworlld\nablc"
        );
        // Backspace and Delete beside a doubled letter differ only by caret.
        assert_eq!(
            everywhere(old, 3, "helo\nworld\nabc", 2, &[9, 14]),
            "helo\nwold\nac"
        );
        assert_eq!(
            everywhere(old, 3, "helo\nworld\nabc", 3, &[9, 14]),
            "helo\nword\nab"
        );
        // Return at each caret.
        assert_eq!(everywhere("ab\ncd", 1, "a\nb\ncd", 2, &[4]), "a\nb\nc\nd");
        // Backspace at the very start (or Delete at the end) does nothing there.
        assert_eq!(everywhere("ab\ncd", 1, "b\ncd", 0, &[0]), "b\ncd");
        assert_eq!(everywhere("ab\ncd", 1, "a\ncd", 1, &[5]), "a\ncd");
        // A wide character deleted at one caret deletes one character at each.
        assert_eq!(
            everywhere("🌳x\naé\nbc", 4, "x\naé\nbc", 0, &[9, 11]),
            "x\na\nc"
        );
        // Carets at one spot merge; overlapping selections refuse.
        assert_eq!(everywhere("ab\ncd", 1, "aXb\ncd", 2, &[4, 4]), "aXb\ncXd");
        let c = change("abcd", "aXcd", 1..2, Some(2)).unwrap();
        assert_eq!(apply_all("abcd", 1..2, &[1..3], &c), None);
    }

    #[test]
    fn carets_go_to_the_same_column_on_the_next_line() {
        let text = "alpha\nbe\ngamma ray\n🌳🌳🌳 x";
        assert_eq!(caret_on_line(text, 3, 3, true), Some(8)); // "be|" (clamped)
        assert_eq!(caret_on_line(text, 8, 3, true), Some(12)); // "gam|ma"
        assert_eq!(caret_on_line(text, 12, 3, true), Some(31)); // after three trees
        assert_eq!(caret_on_line(text, 31, 3, true), None);
        assert_eq!(caret_on_line(text, 12, 3, false), Some(8));
        assert_eq!(caret_on_line(text, 8, 1, false), Some(1));
        assert_eq!(caret_on_line(text, 1, 1, false), None);
        assert_eq!(caret_on_line("a\n", 0, 4, true), Some(2));
    }
}
