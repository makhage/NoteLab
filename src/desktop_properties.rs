//! Editing a note's properties (front matter) from the Read view. Only the
//! lines of properties that changed are rewritten; every other byte of the
//! note, including the other properties' formatting and comments, stays as
//! it was. Saving is one undoable edit of the note.
use super::*;

/// One property line group in the front matter: its key and byte range in
/// the note text (the key line plus any indented or list lines under it).
struct Entry {
    key: String,
    range: std::ops::Range<usize>,
    list: bool,
}

fn entries(text: &str) -> Option<(Vec<Entry>, usize, usize)> {
    let (yaml, end) = crate::tags::front_matter(text)?;
    // `yaml` is a slice of `text`: its offset is where the properties start.
    let start = yaml.as_ptr() as usize - text.as_ptr() as usize;
    let yaml_end = start + yaml.len();
    let mut out: Vec<Entry> = Vec::new();
    let mut at = start;
    for line in yaml.split_inclusive('\n') {
        let top = !line.starts_with([' ', '\t', '-']) && !line.trim().is_empty();
        match line
            .split_once(':')
            .filter(|_| top && !line.trim_start().starts_with('#'))
        {
            Some((key, value)) => out.push(Entry {
                key: key.trim().to_owned(),
                range: at..at + line.len(),
                list: value.trim().starts_with('['),
            }),
            None => {
                if let Some(last) = out.last_mut() {
                    if line.starts_with([' ', '\t', '-']) {
                        last.range.end = at + line.len();
                        last.list |= line.trim_start().starts_with('-');
                    }
                }
            }
        }
        at += line.len();
    }
    Some((out, yaml_end, end))
}

fn format_value(key: &str, value: &str, list: bool) -> String {
    let value = value.trim();
    let listy = list || matches!(key, "tags" | "aliases" | "cssclasses");
    if listy && (value.contains(',') || list) {
        let items: Vec<_> = value
            .split(',')
            .map(str::trim)
            .filter(|v| !v.is_empty())
            .collect();
        return format!("[{}]", items.join(", "));
    }
    let plain = !value.is_empty()
        && !value.starts_with([
            '#', '[', '{', '"', '\'', '-', '&', '*', '!', '|', '>', '%', '@',
        ])
        && !value.contains(": ")
        && !value.contains(" #");
    if plain || value.is_empty() {
        value.to_owned()
    } else {
        format!("\"{}\"", value.replace('\\', "\\\\").replace('"', "\\\""))
    }
}

/// `text` with its properties set to `rows` (key, value): changed values
/// rewrite only their own lines, removed keys lose their lines, new keys
/// are added at the end of the front matter (created when missing).
pub(super) fn set_properties(text: &str, rows: &[(String, String)]) -> String {
    let rows: Vec<(String, String)> = rows
        .iter()
        .map(|(k, v)| (k.trim().to_owned(), v.trim().to_owned()))
        .filter(|(k, _)| !k.is_empty() && !k.contains(':') && !k.contains('\n'))
        .collect();
    let Some((entries, yaml_end, _)) = entries(text) else {
        if rows.is_empty() {
            return text.to_owned();
        }
        let lines: String = rows
            .iter()
            .map(|(k, v)| format!("{k}: {}\n", format_value(k, v, false)))
            .collect();
        return format!("---\n{lines}---\n{text}");
    };
    let old = super::reader::properties(crate::tags::front_matter(text).map_or("", |(y, _)| y));
    let mut out = String::with_capacity(text.len() + 64);
    let mut at = 0;
    for entry in &entries {
        out.push_str(&text[at..entry.range.start]);
        at = entry.range.end;
        let before = old
            .iter()
            .find(|(k, _)| *k == entry.key)
            .map(|(_, v)| v.as_str());
        match rows.iter().find(|(k, _)| *k == entry.key) {
            // Unchanged: keep the original lines byte for byte.
            Some((_, v)) if Some(v.as_str()) == before => out.push_str(&text[entry.range.clone()]),
            Some((k, v)) => out.push_str(&format!("{k}: {}\n", format_value(k, v, entry.list))),
            None => {}
        }
    }
    out.push_str(&text[at..yaml_end]);
    let mut added = String::new();
    for (k, v) in &rows {
        if !entries.iter().any(|e| e.key == *k) {
            added.push_str(&format!("{k}: {}\n", format_value(k, v, false)));
        }
    }
    if !added.is_empty() && !out.ends_with('\n') {
        out.push('\n');
    }
    out.push_str(&added);
    out.push_str(&text[yaml_end..]);
    out
}

#[derive(Clone, Default)]
struct Editing {
    note_id: String,
    rows: Vec<(String, String)>,
    /// Put the keyboard in the first empty property name.
    focus: bool,
}

fn key() -> egui::Id {
    egui::Id::new("editing_properties")
}

/// Whether `note_id`'s properties are being edited.
pub(super) fn editing(ctx: &egui::Context, note_id: &str) -> bool {
    ctx.data(|d| d.get_temp::<Option<Editing>>(key()))
        .flatten()
        .is_some_and(|e| e.note_id == note_id)
}

/// Start editing properties (with an empty row to fill in).
pub(super) fn begin(ctx: &egui::Context, note_id: &str, rows: &[(String, String)]) {
    let mut rows = rows.to_vec();
    rows.push(Default::default());
    ctx.data_mut(|d| {
        d.insert_temp(
            key(),
            Some(Editing {
                note_id: note_id.to_owned(),
                rows,
                focus: true,
            }),
        )
    });
}

impl NoteLabApp {
    /// The Properties card in Read view, viewable or editable. Returns the
    /// note's new text when properties were applied; the caller applies it
    /// once it has finished drawing the note.
    pub(super) fn properties_card(
        &mut self,
        ui: &mut egui::Ui,
        id: &str,
        rows: &[(String, String)],
    ) -> Option<super::format::Edit> {
        let ctx = ui.ctx().clone();
        let mut editing: Option<Editing> = ctx
            .data(|d| d.get_temp::<Option<Editing>>(key()))
            .flatten()
            .filter(|e| e.note_id == id);
        let mut save = false;
        let mut cancel = false;
        let mut start = false;
        // Panes slice: widgets by property type, and suggestions.
        let helper = editing.is_some().then(|| self.card_helper(&ctx));
        egui::Frame::NONE
            .fill(nav())
            .corner_radius(6)
            .inner_margin(egui::Margin::symmetric(12, 8))
            .show(ui, |ui| {
                ui.set_width(ui.available_width().max(1.0));
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Properties").size(12.5).color(muted()));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if editing.is_some() {
                            save = ui
                                .add(
                                    chrome::Action::new("Apply")
                                        .role(chrome::Role::Primary)
                                        .small()
                                        .tooltip("Write these properties into the note"),
                                )
                                .clicked();
                            cancel = ui.add(chrome::Action::new("Cancel").small()).clicked();
                        } else if ui
                            .add(
                                chrome::Action::new("Edit")
                                    .role(chrome::Role::Quiet)
                                    .small()
                                    .tooltip("Change this note's properties"),
                            )
                            .clicked()
                        {
                            start = true;
                        }
                    });
                });
                ui.add_space(2.0);
                match &mut editing {
                    Some(e) => {
                        let mut remove = None;
                        let mut focus = std::mem::take(&mut e.focus);
                        let taken: Vec<String> =
                            e.rows.iter().map(|(k, _)| k.trim().to_owned()).collect();
                        for (i, (k, v)) in e.rows.iter_mut().enumerate() {
                            ui.horizontal(|ui| {
                                let name = ui.add(
                                    chrome::text_field(k, "property")
                                        .desired_width(120.0)
                                        .id_salt(("property_key", i)),
                                );
                                if focus && k.is_empty() {
                                    name.request_focus();
                                    focus = false;
                                }
                                // Panes slice: names in use, and a widget for the type.
                                if let Some(helper) = &helper {
                                    helper.name_suggestions(ui, &name, k, &taken);
                                    helper.value(ui, i, k, v);
                                } else {
                                    ui.add(
                                        chrome::text_field(v, "value")
                                            .desired_width((ui.available_width() - 40.0).max(80.0))
                                            .id_salt(("property_value", i)),
                                    );
                                }
                                if chrome::icon_button(ui, chrome::Icon::Close, "Remove property")
                                    .clicked()
                                {
                                    remove = Some(i);
                                }
                            });
                        }
                        if let Some(i) = remove {
                            e.rows.remove(i);
                        }
                        if ui
                            .add(
                                chrome::Action::new("Add property")
                                    .role(chrome::Role::Quiet)
                                    .small(),
                            )
                            .clicked()
                        {
                            e.rows.push(Default::default());
                            e.focus = true;
                        }
                    }
                    None => {
                        egui::Grid::new(("note_properties", id))
                            .num_columns(2)
                            .spacing(Vec2::new(18.0, 4.0))
                            .show(ui, |ui| {
                                for (k, v) in rows {
                                    ui.label(RichText::new(k).size(13.5).color(muted()));
                                    ui.add(
                                        egui::Label::new(RichText::new(v).size(13.5).color(ink()))
                                            .wrap(),
                                    );
                                    ui.end_row();
                                }
                            });
                    }
                }
            });
        ui.add_space(12.0);
        let mut applied = None;
        if save {
            if let (Some(e), Some(text)) = (&editing, self.buffers.get(id).map(|b| b.text.clone()))
            {
                let next = set_properties(&text, &e.rows);
                if next != text {
                    let caret = next.chars().count();
                    applied = Some(super::format::Edit {
                        text: next,
                        selection: (caret, caret),
                    });
                }
            }
            editing = None;
        } else if cancel {
            editing = None;
        } else if start {
            let mut rows = rows.to_vec();
            rows.push(Default::default());
            editing = Some(Editing {
                note_id: id.to_owned(),
                rows,
                focus: false,
            });
        }
        ctx.data_mut(|d| d.insert_temp(key(), editing));
        applied
    }
}

#[cfg(test)]
mod tests {
    use super::set_properties;

    fn rows(pairs: &[(&str, &str)]) -> Vec<(String, String)> {
        pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect()
    }

    #[test]
    fn only_changed_properties_are_rewritten() {
        let text =
            "---\ntitle: \"Garden\"  # kept\ntags:\n  - a\n  - b\nstatus: draft\n---\n# Body\n";
        // Unchanged rows keep their bytes, including comments and list style.
        let same = set_properties(
            text,
            &rows(&[("title", "Garden"), ("tags", "a, b"), ("status", "draft")]),
        );
        assert_eq!(same, text);
        let changed = set_properties(
            text,
            &rows(&[("title", "Garden"), ("tags", "a, b, c"), ("status", "done")]),
        );
        assert_eq!(
            changed,
            "---\ntitle: \"Garden\"  # kept\ntags: [a, b, c]\nstatus: done\n---\n# Body\n"
        );
        // Removing and adding.
        let edited = set_properties(
            text,
            &rows(&[("title", "Garden"), ("tags", "a, b"), ("due", "2027-01-05")]),
        );
        assert_eq!(
            edited,
            "---\ntitle: \"Garden\"  # kept\ntags:\n  - a\n  - b\ndue: 2027-01-05\n---\n# Body\n"
        );
        // Values that YAML would misread are quoted.
        let quoted = set_properties(
            text,
            &rows(&[
                ("title", "Plan: phase 2"),
                ("tags", "a, b"),
                ("status", "draft"),
            ]),
        );
        assert!(quoted.contains("title: \"Plan: phase 2\"\n"), "{quoted}");
    }

    #[test]
    fn a_note_without_front_matter_gains_one_and_blank_keys_are_ignored() {
        assert_eq!(
            set_properties("# Note\n", &rows(&[("status", "draft"), ("", "ignored")])),
            "---\nstatus: draft\n---\n# Note\n"
        );
        assert_eq!(set_properties("# Note\n", &rows(&[("", "")])), "# Note\n");
    }
}
