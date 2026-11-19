//! Slash commands while writing: `/` at the start of a word opens a short
//! list of formatting and insert commands that narrows as you type
//! (`/tab` → Table). Up and Down choose; Return or Tab runs the command in
//! place of the typed `/word`, as one undoable edit; Escape dismisses.
//! Editing slice: after the formatting entries, every palette command that
//! can run now and matches the typed words is listed too; choosing one
//! removes the typed `/word` and runs it.
use super::format::Format;
use super::*;

const SHOWN: usize = 8;

/// (name, Format) pairs offered after `/`.
const COMMANDS: [(&str, Format); 20] = [
    ("Heading 1", Format::Heading(1)),
    ("Heading 2", Format::Heading(2)),
    ("Heading 3", Format::Heading(3)),
    ("Bulleted list", Format::Bullet),
    ("Numbered list", Format::Numbered),
    ("Checklist", Format::Checklist),
    ("Table", Format::Table),
    ("Code block", Format::CodeBlock),
    ("Callout", Format::Callout),
    ("Divider (horizontal rule)", Format::Rule),
    ("Link", Format::Link),
    ("Footnote", Format::Footnote),
    ("Bold", Format::Bold),
    ("Italic", Format::Italic),
    ("Strikethrough", Format::Strike),
    ("Highlight", Format::Highlight),
    ("Inline code", Format::Code),
    ("Indent", Format::Indent),
    ("Outdent", Format::Unindent),
    ("Plain text (remove heading)", Format::Heading(0)),
];

#[derive(Clone, Default)]
struct Slash {
    note_id: String,
    /// Char index of the `/` and of the caret.
    start: usize,
    end: usize,
    choices: Vec<usize>,
    /// Editing slice: palette commands after the formatting entries.
    commands: Vec<(super::palette::Command, String)>,
    selected: usize,
    anchor: egui::Pos2,
}
impl Slash {
    fn count(&self) -> usize {
        self.choices.len() + self.commands.len()
    }
}

/// Editing slice: whether every typed word starts a word of `title`.
fn palette_match(title: &str, query: &str) -> bool {
    let title = title.to_lowercase();
    query.to_lowercase().split_whitespace().all(|w| {
        title
            .split(|c: char| !c.is_alphanumeric())
            .any(|part| part.starts_with(w))
    })
}

fn key() -> egui::Id {
    egui::Id::new("slash_commands")
}
fn load(ctx: &egui::Context) -> Option<Slash> {
    ctx.data(|d| d.get_temp::<Option<Slash>>(key())).flatten()
}
fn store(ctx: &egui::Context, s: Option<Slash>) {
    ctx.data_mut(|d| d.insert_temp(key(), s));
}

/// The `/query` ending at char `caret`, if it starts a word: (char index of
/// the `/`, query). Not inside inline code or a fenced block, and not part
/// of a path or URL.
pub(super) fn pending_slash(text: &str, caret: usize) -> Option<(usize, String)> {
    let byte = text
        .char_indices()
        .nth(caret)
        .map_or(text.len(), |(b, _)| b);
    let before = &text[..byte];
    let slash = before.rfind('/')?;
    let query = &before[slash + 1..];
    if query.chars().count() > 24 || !query.chars().all(|c| c.is_alphanumeric() || c == ' ') {
        return None;
    }
    if query.starts_with(' ') || query.ends_with("  ") {
        return None;
    }
    let prior = before[..slash].chars().next_back();
    if !prior.is_none_or(|c| c == '\n' || c == ' ' || c == '\t') {
        return None;
    }
    let line = &before[before[..slash].rfind('\n').map_or(0, |i| i + 1)..slash];
    if line.matches('`').count() % 2 == 1
        || before
            .lines()
            .filter(|l| l.trim_start().starts_with("```"))
            .count()
            % 2
            == 1
    {
        return None;
    }
    Some((before[..slash].chars().count(), query.to_owned()))
}

/// Indices into COMMANDS whose names match `query` (every word a prefix of
/// some word in the name), names starting with it first.
pub(super) fn matching(query: &str) -> Vec<usize> {
    let q = query.trim().to_lowercase();
    let words: Vec<_> = q.split_whitespace().collect();
    let mut found: Vec<(bool, usize)> = COMMANDS
        .iter()
        .enumerate()
        .filter(|(_, (name, _))| {
            let name = name.to_lowercase();
            words.iter().all(|w| {
                name.split(|c: char| !c.is_alphanumeric())
                    .any(|part| part.starts_with(w))
            })
        })
        .map(|(i, (name, _))| (!name.to_lowercase().starts_with(&q), i))
        .collect();
    found.sort();
    found.into_iter().map(|(_, i)| i).take(SHOWN).collect()
}

impl NoteLabApp {
    /// Before the editor reads keys: steer or run an open command list.
    pub(super) fn slash_keys(&mut self, ctx: &egui::Context, id: &str) {
        let Some(mut s) = load(ctx).filter(|s| s.note_id == id) else {
            return;
        };
        if !ctx.memory(|m| m.has_focus(super::link_editor::editor_id(id))) {
            return;
        }
        let pressed = |k: egui::Key| ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, k));
        if pressed(egui::Key::Escape) {
            store(ctx, None);
            ctx.memory_mut(|m| m.request_focus(super::link_editor::editor_id(id)));
            return;
        }
        let count = s.count();
        if count == 0 {
            return;
        }
        if pressed(egui::Key::ArrowDown) {
            s.selected = (s.selected + 1) % count;
        } else if pressed(egui::Key::ArrowUp) {
            s.selected = (s.selected + count - 1) % count;
        } else if pressed(egui::Key::Enter) || pressed(egui::Key::Tab) {
            let choice = s.selected;
            self.run_slash(ctx, &s, choice);
            return;
        }
        store(ctx, Some(s));
    }

    /// After the editor: find `/query` at the caret and show matches.
    pub(super) fn slash_menu(
        &mut self,
        ui: &egui::Ui,
        id: &str,
        out: &egui::text_edit::TextEditOutput,
        moved: bool,
    ) {
        let ctx = ui.ctx().clone();
        // Shell slice: the slash menu is an optional feature.
        if !super::shell_view::feature(&ctx, "slash_menu") {
            return;
        }
        if !out.response.has_focus() {
            if load(&ctx).is_some() {
                store(&ctx, None);
            }
            return;
        }
        if moved {
            let pending = out
                .state
                .cursor
                .char_range()
                .filter(|r| r.primary.index == r.secondary.index)
                .and_then(|range| {
                    let text = &self.buffers.get(id)?.text;
                    let (start, query) = pending_slash(text, range.primary.index)?;
                    Some((range, start, query))
                });
            let next = pending.and_then(|(range, start, query)| {
                let choices = matching(&query);
                // Editing slice: the palette's commands that can run now.
                let commands: Vec<_> = self
                    .current_entries(&ctx)
                    .into_iter()
                    .filter(|e| e.unavailable.is_none() && palette_match(&e.title, &query))
                    .filter(|e| {
                        !matches!(e.command, super::palette::Command::Format(f)
                            if COMMANDS.iter().any(|(_, g)| *g == f))
                    })
                    .map(|e| (e.command, e.title))
                    .collect();
                if choices.is_empty() && commands.is_empty() {
                    return None;
                }
                let caret = out
                    .galley
                    .pos_from_ccursor(range.primary)
                    .translate(out.galley_pos.to_vec2());
                Some(Slash {
                    note_id: id.to_owned(),
                    start,
                    end: range.primary.index,
                    choices,
                    commands,
                    selected: 0,
                    anchor: caret.left_bottom() + Vec2::new(0.0, 4.0),
                })
            });
            store(&ctx, next);
        }
        let Some(s) = load(&ctx).filter(|s| s.note_id == id) else {
            return;
        };
        let mut chosen = None;
        egui::Area::new(egui::Id::new("slash_popup"))
            .order(egui::Order::Foreground)
            .fixed_pos(s.anchor)
            .show(&ctx, |ui| {
                egui::Frame::popup(ui.style())
                    .fill(theme::surface())
                    .stroke(egui::Stroke::new(1.0, theme::popup_border()))
                    .corner_radius(8)
                    .inner_margin(egui::Margin::same(4))
                    .show(ui, |ui| {
                        ui.set_min_width(220.0);
                        egui::ScrollArea::vertical()
                            .max_height(300.0)
                            .show(ui, |ui| {
                                let names = s
                                    .choices
                                    .iter()
                                    .map(|&i| COMMANDS[i].0)
                                    .chain(s.commands.iter().map(|(_, t)| t.as_str()));
                                for (row, name) in names.enumerate() {
                                    if row == s.choices.len() && row > 0 {
                                        ui.separator();
                                    }
                                    let button = ui.add(
                                        egui::Button::new(RichText::new(name).size(13.0))
                                            .frame(row == s.selected)
                                            .fill(theme::selected())
                                            .min_size(Vec2::new(ui.available_width(), 24.0)),
                                    );
                                    button.widget_info(|| {
                                        egui::WidgetInfo::selected(
                                            egui::WidgetType::Button,
                                            true,
                                            row == s.selected,
                                            format!("Command {name}"),
                                        )
                                    });
                                    if button.clicked() {
                                        chosen = Some(row);
                                    }
                                    if row == s.selected
                                        && ui.input(|i| {
                                            i.key_pressed(egui::Key::ArrowDown)
                                                || i.key_pressed(egui::Key::ArrowUp)
                                        })
                                    {
                                        button.scroll_to_me(None);
                                    }
                                }
                            });
                    });
            });
        if let Some(i) = chosen {
            self.run_slash(&ctx, &s, i);
        }
    }

    /// Remove the typed `/query`, then apply the command at that spot, as
    /// one undoable edit. `choice` counts the formatting entries, then the
    /// palette commands.
    fn run_slash(&mut self, ctx: &egui::Context, s: &Slash, choice: usize) {
        store(ctx, None);
        let Some(text) = self.buffers.get(&s.note_id).map(|b| b.text.clone()) else {
            return;
        };
        let byte = |c: usize| text.char_indices().nth(c).map_or(text.len(), |(b, _)| b);
        let (from, to) = (byte(s.start), byte(s.end));
        if from > to || text.get(from..to).is_none_or(|t| !t.starts_with('/')) {
            return;
        }
        let without = format!("{}{}", &text[..from], &text[to..]);
        if let Some(&i) = s.choices.get(choice) {
            self.run_format_slash(ctx, s, without, i);
        } else if let Some((command, _)) = s.commands.get(choice - s.choices.len()) {
            // Editing slice: the typed text goes, then the command runs.
            self.apply_edit(
                ctx,
                &s.note_id,
                super::format::Edit {
                    text: without,
                    selection: (s.start, s.start),
                },
            );
            self.run_command(ctx, *command);
        }
    }

    fn run_format_slash(&mut self, ctx: &egui::Context, s: &Slash, without: String, i: usize) {
        let edit = super::format::apply(&without, (s.start, s.start), COMMANDS[i].1).unwrap_or(
            super::format::Edit {
                text: without,
                selection: (s.start, s.start),
            },
        );
        self.apply_edit(ctx, &s.note_id, edit);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_slash_query_starts_a_word_outside_code_and_paths() {
        let at = |t: &str| pending_slash(t, t.chars().count());
        assert_eq!(at("/tab"), Some((0, "tab".into())));
        assert_eq!(at("Notes\n/head"), Some((6, "head".into())));
        assert_eq!(at("then /"), Some((5, String::new())));
        assert_eq!(at("see /code block"), Some((4, "code block".into())));
        for none in [
            "a/b",
            "https://x.org/pa",
            "`/co",
            "```\n/fe",
            "/ space",
            "/x!",
        ] {
            assert_eq!(at(none), None, "{none}");
        }
    }

    #[test]
    fn matching_prefers_names_that_start_with_the_query() {
        let names = |q: &str| {
            matching(q)
                .into_iter()
                .map(|i| COMMANDS[i].0)
                .collect::<Vec<_>>()
        };
        assert_eq!(names("tab")[0], "Table");
        assert_eq!(names("h2"), Vec::<&str>::new());
        assert_eq!(names("heading 2"), ["Heading 2"]);
        assert!(names("list").contains(&"Bulleted list"));
        assert_eq!(names("").len(), SHOWN);
    }
}
