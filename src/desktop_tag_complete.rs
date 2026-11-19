//! `#` completion while writing: after `#` and at least one tag character
//! at the start of a word, suggest the notebook's matching tags. Up and Down
//! choose, Return or Tab inserts (with a space), Escape dismisses. Insertion
//! is one undoable edit through `apply_edit`.
use super::*;

const SHOWN: usize = 6;

#[derive(Clone, Default)]
struct Suggest {
    note_id: String,
    /// Char index of the `#` and of the caret (the end of the partial tag).
    start: usize,
    end: usize,
    choices: Vec<(String, usize)>,
    selected: usize,
    anchor: egui::Pos2,
}

fn key() -> egui::Id {
    egui::Id::new("tag_suggest")
}
fn load(ctx: &egui::Context) -> Option<Suggest> {
    ctx.data(|d| d.get_temp::<Option<Suggest>>(key())).flatten()
}
fn store(ctx: &egui::Context, s: Option<Suggest>) {
    ctx.data_mut(|d| d.insert_temp(key(), s));
}

/// Editing slice: "Insert tag" typed `#` with the caret at char `caret`;
/// list the notebook's tags there even before a letter is typed.
pub(super) fn open_after_insert(ctx: &egui::Context, note: &str, caret: usize) {
    ctx.data_mut(|d| d.insert_temp(forced_key(), Some((note.to_owned(), caret))));
}
fn forced_key() -> egui::Id {
    egui::Id::new("tag_suggest_forced")
}

/// The partial tag ending at char `caret`: (char index of `#`, typed text).
pub(super) fn pending_tag(text: &str, caret: usize) -> Option<(usize, String)> {
    let byte = text
        .char_indices()
        .nth(caret)
        .map_or(text.len(), |(b, _)| b);
    let before = &text[..byte];
    let typed_start = before
        .char_indices()
        .rev()
        .find(|(_, c)| !(c.is_alphanumeric() || matches!(c, '_' | '-' | '/')))
        .map(|(i, c)| (i, c))?;
    let (hash, c) = typed_start;
    if c != '#' {
        return None;
    }
    let typed = &before[hash + 1..];
    if typed.is_empty() || typed.starts_with('/') || typed.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let prior = before[..hash].chars().next_back();
    if !prior.is_none_or(|c| c.is_whitespace() || "([{,;:'\"".contains(c)) {
        return None;
    }
    // Not inside inline code on this line, or a fenced block.
    let line = &before[before[..hash].rfind('\n').map_or(0, |i| i + 1)..hash];
    if line.matches('`').count() % 2 == 1 {
        return None;
    }
    if before
        .lines()
        .filter(|l| l.trim_start().starts_with("```"))
        .count()
        % 2
        == 1
    {
        return None;
    }
    Some((before[..hash].chars().count(), typed.to_owned()))
}

/// Tags that complete `typed`: prefix matches first, then other matches,
/// each by note count; never the exact tag already typed.
pub(super) fn choices(index: &[crate::tags::TagCount], typed: &str) -> Vec<(String, usize)> {
    let lower = typed.to_lowercase();
    let mut found: Vec<_> = index
        .iter()
        .filter_map(|t| {
            let tag = t.tag.to_lowercase();
            if tag == lower {
                None
            } else if tag.starts_with(&lower) {
                Some((0, t))
            } else if tag.contains(&lower) {
                Some((1, t))
            } else {
                None
            }
        })
        .collect();
    found.sort_by(|a, b| a.0.cmp(&b.0).then(b.1.notes.len().cmp(&a.1.notes.len())));
    found
        .into_iter()
        .take(SHOWN)
        .map(|(_, t)| (t.tag.clone(), t.notes.len()))
        .collect()
}

impl NoteLabApp {
    /// Before the editor reads keys: steer or accept an open suggestion.
    pub(super) fn tag_keys(&mut self, ctx: &egui::Context, id: &str) {
        let Some(mut s) = load(ctx).filter(|s| s.note_id == id) else {
            return;
        };
        if !ctx.memory(|m| m.has_focus(super::link_editor::editor_id(id)))
            || self.link_editor.suggesting()
        {
            return;
        }
        let pressed = |k: egui::Key| ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, k));
        if pressed(egui::Key::Escape) {
            store(ctx, None);
            ctx.memory_mut(|m| m.request_focus(super::link_editor::editor_id(id)));
            return;
        }
        let count = s.choices.len();
        if count == 0 {
            return;
        }
        if pressed(egui::Key::ArrowDown) {
            s.selected = (s.selected + 1) % count;
        } else if pressed(egui::Key::ArrowUp) {
            s.selected = (s.selected + count - 1) % count;
        } else if pressed(egui::Key::Enter) || pressed(egui::Key::Tab) {
            let tag = s.choices[s.selected].0.clone();
            self.accept_tag(ctx, &s, &tag);
            return;
        }
        store(ctx, Some(s));
    }

    /// After the editor: find a partial tag at the caret and show matches.
    pub(super) fn tag_suggestions(
        &mut self,
        ui: &egui::Ui,
        id: &str,
        out: &egui::text_edit::TextEditOutput,
        moved: bool,
    ) {
        let ctx = ui.ctx().clone();
        let focused = out.response.has_focus();
        if !focused || self.link_editor.suggesting() {
            if load(&ctx).is_some() && !focused {
                store(&ctx, None);
            }
            return;
        }
        // Editing slice: a `#` typed by "Insert tag" lists every tag.
        let forced = ctx
            .data_mut(|d| d.remove_temp::<Option<(String, usize)>>(forced_key()))
            .flatten()
            .filter(|(note, _)| note == id);
        if moved || forced.is_some() {
            let next = (|| {
                let range = out.state.cursor.char_range()?;
                if range.primary.index != range.secondary.index {
                    return None;
                }
                let text = &self.buffers.get(id)?.text;
                let (start, typed) = pending_tag(text, range.primary.index).or_else(|| {
                    let (_, at) = forced.as_ref()?;
                    (*at == range.primary.index && *at > 0).then(|| (at - 1, String::new()))
                })?;
                let snapshot = self.snapshot.clone()?;
                let index = super::tags_view::tag_index(&ctx, &snapshot);
                let choices = choices(&index, &typed);
                if choices.is_empty() {
                    return None;
                }
                let caret = out
                    .galley
                    .pos_from_ccursor(range.primary)
                    .translate(out.galley_pos.to_vec2());
                Some(Suggest {
                    note_id: id.to_owned(),
                    start,
                    end: range.primary.index,
                    choices,
                    selected: 0,
                    anchor: caret.left_bottom() + Vec2::new(0.0, 4.0),
                })
            })();
            store(&ctx, next);
        }
        let Some(s) = load(&ctx).filter(|s| s.note_id == id) else {
            return;
        };
        let mut chosen = None;
        egui::Area::new(egui::Id::new("tag_suggest_popup"))
            .order(egui::Order::Foreground)
            .fixed_pos(s.anchor)
            .show(&ctx, |ui| {
                egui::Frame::popup(ui.style())
                    .fill(theme::surface())
                    .stroke(egui::Stroke::new(1.0, theme::popup_border()))
                    .corner_radius(8)
                    .inner_margin(egui::Margin::same(4))
                    .show(ui, |ui| {
                        ui.set_min_width(180.0);
                        for (i, (tag, count)) in s.choices.iter().enumerate() {
                            let row = ui.add(
                                egui::Button::new(
                                    RichText::new(format!("#{tag}   {count}")).size(13.0),
                                )
                                .frame(i == s.selected)
                                .fill(theme::selected())
                                .min_size(Vec2::new(ui.available_width(), 24.0)),
                            );
                            row.widget_info(|| {
                                egui::WidgetInfo::selected(
                                    egui::WidgetType::Button,
                                    true,
                                    i == s.selected,
                                    format!("Tag #{tag}, {count} notes"),
                                )
                            });
                            if row.clicked() {
                                chosen = Some(tag.clone());
                            }
                        }
                    });
            });
        if let Some(tag) = chosen {
            self.accept_tag(&ctx, &s, &tag);
        }
    }

    fn accept_tag(&mut self, ctx: &egui::Context, s: &Suggest, tag: &str) {
        store(ctx, None);
        let Some(text) = self.buffers.get(&s.note_id).map(|b| b.text.clone()) else {
            return;
        };
        let byte = |c: usize| text.char_indices().nth(c).map_or(text.len(), |(b, _)| b);
        let (from, to) = (byte(s.start + 1), byte(s.end));
        if from > to || text.get(from..to).is_none() {
            return;
        }
        let spaced = !text[to..].starts_with(char::is_whitespace);
        let insert = if spaced {
            format!("{tag} ")
        } else {
            tag.to_owned()
        };
        let mut out = text.clone();
        out.replace_range(from..to, &insert);
        let caret = s.start + 1 + insert.chars().count();
        self.apply_edit(
            ctx,
            &s.note_id,
            super::format::Edit {
                text: out,
                selection: (caret, caret),
            },
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_partial_tag_is_found_only_at_a_word_start_outside_code() {
        let at = |t: &str| pending_tag(t, t.chars().count());
        assert_eq!(at("Plans #wo"), Some((6, "wo".into())));
        assert_eq!(at("#work/q"), Some((0, "work/q".into())));
        assert_eq!(at("café #é"), Some((5, "é".into())));
        for none in ["a#wo", "# ", "#", "#12", "`#co", "```\n#fence", "word"] {
            assert_eq!(at(none), None, "{none}");
        }
    }

    #[test]
    fn choices_prefer_prefixes_then_counts() {
        let index = crate::tags::index(["#work #working", "#work #homework", "#work"]);
        let found: Vec<_> = choices(&index, "wor").into_iter().map(|(t, _)| t).collect();
        assert_eq!(found, ["work", "working", "homework"]);
        assert!(choices(&index, "work").iter().all(|(t, _)| t != "work"));
    }
}
