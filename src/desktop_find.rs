//! Find and replace in the note being written (⌘F, ⌥⌘F). Matches are
//! case-insensitive, highlighted in the editor through its styling pass, and
//! stepped through with Return / Shift-Return. Replace and Replace all are
//! single undoable edits through the editor's own undo history.
use super::*;
use std::ops::Range;

/// At most this many matches are counted and highlighted.
const MAX_MATCHES: usize = 10_000;

#[derive(Clone, Default)]
pub(super) struct FindState {
    pub open: bool,
    pub query: String,
    pub replacement: String,
    pub replace: bool,
    pub current: usize,
    pub focus: bool,
    /// Scroll the editor to the current match on the next frame.
    pub reveal: bool,
    /// Editing slice: matches must have the query's letter case.
    pub case: bool,
}

fn key() -> egui::Id {
    egui::Id::new("note_find_bar")
}
pub(super) fn state(ctx: &egui::Context) -> FindState {
    ctx.data(|d| d.get_temp(key())).unwrap_or_default()
}
fn store(ctx: &egui::Context, state: FindState) {
    ctx.data_mut(|d| d.insert_temp(key(), state));
}
/// Editing slice: close the bar (after "Select all matches").
pub(super) fn close(ctx: &egui::Context) {
    let mut find = state(ctx);
    find.open = false;
    store(ctx, find);
}

/// Editing slice: matches with Match case on (exact) or off.
pub(super) fn matches_in(text: &str, query: &str, case: bool) -> Vec<Range<usize>> {
    if !case {
        return matches(text, query);
    }
    if query.is_empty() {
        return Vec::new();
    }
    text.match_indices(query)
        .take(MAX_MATCHES)
        .map(|(at, m)| at..at + m.len())
        .collect()
}

/// Case-insensitive, non-overlapping matches of `query` in `text`, as byte
/// ranges of `text`. Characters whose lowercase form has a different UTF-8
/// length are compared exactly, so byte offsets always line up.
pub(super) fn matches(text: &str, query: &str) -> Vec<Range<usize>> {
    if query.is_empty() {
        return Vec::new();
    }
    let fold = |s: &str| -> String {
        s.chars()
            .map(|c| {
                let mut lower = c.to_lowercase();
                match (lower.next(), lower.next()) {
                    (Some(l), None) if l.len_utf8() == c.len_utf8() => l,
                    _ => c,
                }
            })
            .collect()
    };
    let (hay, needle) = (fold(text), fold(query));
    hay.match_indices(&needle)
        .take(MAX_MATCHES)
        .map(|(at, m)| at..at + m.len())
        .collect()
}

impl NoteLabApp {
    /// Open the find bar (with replace when asked) for the current note.
    pub(super) fn open_find(&mut self, ctx: &egui::Context, replace: bool) {
        if self.current.is_none() {
            return;
        }
        // Editing slice: ⌘F while reading finds in the Read view.
        if self.mode == Mode::Read && !replace {
            super::reader::read_find::open(ctx);
            return;
        }
        self.mode = Mode::Write;
        let mut find = state(ctx);
        find.open = true;
        find.replace |= replace;
        find.focus = true;
        store(ctx, find);
    }

    /// The bar above the editor: query, count, previous/next, optional
    /// replacement with Replace / Replace all, and close.
    pub(super) fn find_bar(&mut self, ui: &mut egui::Ui, id: &str) {
        let ctx = ui.ctx().clone();
        let mut find = state(&ctx);
        if !find.open {
            return;
        }
        let Some(text) = self.buffers.get(id).map(|b| b.text.clone()) else {
            return;
        };
        let found = matches_in(&text, &find.query, find.case);
        find.current = find.current.min(found.len().saturating_sub(1));
        let mut step: Option<bool> = None;
        let mut select_all = false;
        let mut replace_one = false;
        let mut replace_all = false;
        let mut close = false;
        let mut typing_here = false;
        egui::Frame::NONE
            .fill(theme::rail())
            .stroke(egui::Stroke::new(1.0, theme::rule()))
            .corner_radius(8)
            .inner_margin(egui::Margin::symmetric(10, 6))
            .show(ui, |ui| {
                // A narrow column wraps the bar onto more rows rather than
                // drawing its buttons over each other.
                let field_width = (ui.available_width() * 0.45).clamp(120.0, 220.0);
                ui.horizontal_wrapped(|ui| {
                    let field = ui.add(
                        chrome::text_field(&mut find.query, "Find in this note")
                            .desired_width(field_width)
                            .id_salt("find_query"),
                    );
                    if find.focus {
                        field.request_focus();
                        find.focus = false;
                    }
                    typing_here |= field.has_focus();
                    if field.changed() {
                        find.current = 0;
                        find.reveal = true;
                    }
                    if field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                        // Editing slice: ⌥↵ selects every match.
                        if ui.input(|i| i.modifiers.alt) {
                            select_all = true;
                        } else {
                            step = Some(!ui.input(|i| i.modifiers.shift));
                            field.request_focus();
                        }
                    }
                    let count = if find.query.is_empty() {
                        String::new()
                    } else if found.is_empty() {
                        "No matches".into()
                    } else {
                        format!(
                            "{} of {}{}",
                            find.current + 1,
                            found.len(),
                            if found.len() == MAX_MATCHES { "+" } else { "" }
                        )
                    };
                    ui.label(RichText::new(count).size(12.0).color(muted()));
                    let any = !found.is_empty();
                    if ui
                        .add_enabled(any, chrome::Action::new("Previous").small())
                        .clicked()
                    {
                        step = Some(false);
                    }
                    if ui
                        .add_enabled(any, chrome::Action::new("Next").small())
                        .clicked()
                    {
                        step = Some(true);
                    }
                    // Editing slice: Match case and Select all (⌥↵).
                    if ui
                        .add(chrome::Action::new("Match case").small().toggle(find.case))
                        .clicked()
                    {
                        find.case = !find.case;
                        find.current = 0;
                        find.reveal = true;
                    }
                    if ui
                        .add_enabled(
                            any,
                            chrome::Action::new("Select all")
                                .small()
                                .tooltip("Select every match (⌥↵)"),
                        )
                        .clicked()
                    {
                        select_all = true;
                    }
                    // Replace… and close keep to the right, on a row of their
                    // own when this one is full.
                    if ui.available_width() < 130.0 {
                        ui.end_row();
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        close =
                            chrome::icon_button(ui, chrome::Icon::Close, "Close find").clicked();
                        if !find.replace
                            && ui
                                .add(
                                    chrome::Action::new("Replace…")
                                        .role(chrome::Role::Quiet)
                                        .small(),
                                )
                                .clicked()
                        {
                            find.replace = true;
                        }
                    });
                });
                if find.replace {
                    ui.horizontal_wrapped(|ui| {
                        typing_here |= ui
                            .add(
                                chrome::text_field(&mut find.replacement, "Replace with")
                                    .desired_width(field_width)
                                    .id_salt("find_replacement"),
                            )
                            .has_focus();
                        let any = !found.is_empty();
                        replace_one = ui
                            .add_enabled(any, chrome::Action::new("Replace").small())
                            .clicked();
                        replace_all = ui
                            .add_enabled(any, chrome::Action::new("Replace all").small())
                            .clicked();
                    });
                }
            });
        // Escape closes the bar from its fields, the note text, or when
        // nothing else holds the keyboard (egui releases focus on Escape).
        let editor = super::link_editor::editor_id(id);
        let focus = ctx.memory(|m| m.focused());
        if (typing_here || focus.is_none() || focus == Some(editor))
            && ctx.input(|i| i.key_pressed(egui::Key::Escape))
        {
            close = true;
        }
        if close {
            find.open = false;
            store(&ctx, find);
            ctx.memory_mut(|m| m.request_focus(super::link_editor::editor_id(id)));
            return;
        }
        if select_all && !found.is_empty() {
            store(&ctx, find);
            self.select_all_matches(&ctx, id);
            return;
        }
        if let Some(forward) = step {
            if !found.is_empty() {
                find.current = if forward {
                    (find.current + 1) % found.len()
                } else {
                    (find.current + found.len() - 1) % found.len()
                };
                find.reveal = true;
            }
        }
        if replace_all && !found.is_empty() {
            let mut out = String::with_capacity(text.len());
            let mut last = 0;
            for r in &found {
                out.push_str(&text[last..r.start]);
                out.push_str(&find.replacement);
                last = r.end;
            }
            out.push_str(&text[last..]);
            let caret = out
                .chars()
                .count()
                .min(text[..found[0].start].chars().count());
            self.notice = Some(format!(
                "Replaced {} match{}.",
                found.len(),
                if found.len() == 1 { "" } else { "es" }
            ));
            self.apply_edit(
                &ctx,
                id,
                super::format::Edit {
                    text: out,
                    selection: (caret, caret),
                },
            );
            find.current = 0;
        } else if replace_one && !found.is_empty() {
            let r = found[find.current].clone();
            let mut out = text.clone();
            out.replace_range(r.clone(), &find.replacement);
            let start = text[..r.start].chars().count();
            let end = start + find.replacement.chars().count();
            self.apply_edit(
                &ctx,
                id,
                super::format::Edit {
                    text: out,
                    selection: (start, end),
                },
            );
            find.reveal = true;
        }
        // Select the current match in the editor, so it is where editing
        // resumes and where the view scrolls.
        if find.reveal {
            let now = self
                .buffers
                .get(id)
                .map(|b| b.text.clone())
                .unwrap_or_default();
            let found = matches_in(&now, &find.query, find.case);
            if let Some(r) = found.get(find.current.min(found.len().saturating_sub(1))) {
                let editor = super::link_editor::editor_id(id);
                let mut edit_state =
                    egui::text_edit::TextEditState::load(&ctx, editor).unwrap_or_default();
                let start = now[..r.start].chars().count();
                let end = start + now[r.clone()].chars().count();
                edit_state
                    .cursor
                    .set_char_range(Some(egui::text::CCursorRange::two(
                        egui::text::CCursor::new(start),
                        egui::text::CCursor::new(end),
                    )));
                edit_state.store(&ctx, editor);
            }
        }
        store(&ctx, find);
    }

    /// Byte ranges to highlight in the editor, and which one is current.
    pub(super) fn find_highlights(ctx: &egui::Context, text: &str) -> (Vec<Range<usize>>, usize) {
        let find = state(ctx);
        if !find.open || find.query.is_empty() {
            return (Vec::new(), 0);
        }
        let found = matches_in(text, &find.query, find.case);
        let current = find.current.min(found.len().saturating_sub(1));
        (found, current)
    }

    /// Whether the editor should scroll to the current match (consumed).
    pub(super) fn take_find_reveal(ctx: &egui::Context) -> bool {
        let mut find = state(ctx);
        let reveal = std::mem::take(&mut find.reveal);
        store(ctx, find);
        reveal
    }
}

#[cfg(test)]
mod tests {
    use super::matches;

    #[test]
    fn matches_are_case_insensitive_byte_ranges_of_the_original_text() {
        let text = "Note, NOTE and note. Café CAFÉ café.";
        let found = matches(text, "note");
        assert_eq!(found.len(), 3);
        for r in &found {
            assert_eq!(text[r.clone()].to_lowercase(), "note");
        }
        let cafe = matches(text, "café");
        assert_eq!(cafe.len(), 3, "{cafe:?}");
        for r in &cafe {
            assert!(text.is_char_boundary(r.start) && text.is_char_boundary(r.end));
        }
        // A character whose lowercase form changes byte length is matched
        // exactly, never misaligned.
        let tricky = "İstanbul istanbul";
        for r in matches(tricky, "istanbul") {
            assert!(tricky.is_char_boundary(r.start) && tricky.is_char_boundary(r.end));
        }
        assert!(matches(text, "").is_empty());
        assert_eq!(matches("aaaa", "aa").len(), 2, "non-overlapping");
    }

    #[test]
    fn match_case_finds_only_the_same_letter_case() {
        use super::matches_in;
        let text = "Note, NOTE and note. Café CAFÉ café.";
        assert_eq!(matches_in(text, "note", false).len(), 3);
        let exact = matches_in(text, "note", true);
        assert_eq!(exact, vec![15..19]);
        assert_eq!(matches_in(text, "CAFÉ", true).len(), 1);
        assert!(matches_in(text, "", true).is_empty());
    }
}
