//! Daily notes, templates, duplicating a note and copying its path.
//!
//! A daily note is any note whose file name is a date (`2027-03-01.md`), in
//! any folder. Today's note opens if it exists; otherwise it is created in
//! the folder that already holds most daily notes (the notebook root at
//! first), from `Templates/Daily.md` or `Templates/Daily note.md` when one
//! exists. Templates are the notes in a top-level `Templates` folder; their
//! `{{title}}`, `{{date}}` and `{{time}}` are filled in when inserted.
//!
//! Settings slice: the daily folder, the name's date format, the template
//! note, the templates folder and the `{{date}}`/`{{time}}` formats are
//! settings; the defaults are the conventions above. With a daily folder
//! set, only notes directly in it are daily notes.
use super::settings_view::{DailyRules, Formats};
use super::*;
use crate::dates::Date;

/// A selection waiting to become a link once its new note exists.
#[derive(Clone)]
pub(super) struct Extract {
    pub note_id: String,
    /// The selection, in characters.
    pub range: (usize, usize),
    /// The note's text when the selection was taken.
    pub text: String,
    pub path: String,
    /// Workflow slice: what replaces the range (`link`, `embed`, `none`).
    pub leave: String,
}

/// Daily notes by date (then path): (date, index into `notes`).
#[cfg(test)]
pub(super) fn daily_notes(notes: &[Note]) -> Vec<(Date, usize)> {
    daily_notes_by(notes, &DailyRules::default())
}

/// Daily notes named by `rules.format` (in `rules.folder` when it is set).
pub(super) fn daily_notes_by(notes: &[Note], rules: &DailyRules) -> Vec<(Date, usize)> {
    let mut found: Vec<_> = notes
        .iter()
        .enumerate()
        .filter_map(|(i, n)| {
            let (folder, file) = n.path.rsplit_once('/').unwrap_or(("", &n.path));
            if !rules.folder.is_empty() && !folder.eq_ignore_ascii_case(&rules.folder) {
                return None;
            }
            let stem = std::path::Path::new(file).file_stem()?.to_str()?;
            Some((crate::date_format::parse(stem, &rules.format)?, i))
        })
        .collect();
    found.sort_by(|a, b| {
        a.0.cmp(&b.0)
            .then_with(|| notes[a.1].path.cmp(&notes[b.1].path))
    });
    found
}

/// The folder holding the most daily notes ("" for the notebook root).
pub(super) fn daily_folder(notes: &[Note], daily: &[(Date, usize)]) -> String {
    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    for (_, i) in daily {
        let folder = notes[*i].path.rsplit_once('/').map_or("", |(f, _)| f);
        *counts.entry(folder.to_owned()).or_default() += 1;
    }
    counts
        .into_iter()
        .max_by(|a, b| a.1.cmp(&b.1).then_with(|| b.0.cmp(&a.0)))
        .map(|(f, _)| f)
        .unwrap_or_default()
}

/// Notes in the templates folder (`Templates` by default; any letter
/// case), and in folders inside it, by path.
pub(super) fn templates(notes: &[Note], folder: &str) -> Vec<usize> {
    let prefix = format!("{}/", folder.to_lowercase());
    notes
        .iter()
        .enumerate()
        .filter(|(_, n)| n.path.to_lowercase().starts_with(&prefix))
        .map(|(i, _)| i)
        .collect()
}

/// A template with its placeholders filled.
#[cfg(test)]
pub(super) fn fill(template: &str, title: &str, date: Date, time: (u32, u32)) -> String {
    fill_with(template, title, date, time, &Formats::default())
}

/// `fill`, with the `{{date}}` and `{{time}}` formats from settings.
pub(super) fn fill_with(
    template: &str,
    title: &str,
    date: Date,
    time: (u32, u32),
    formats: &Formats,
) -> String {
    // Workflow slice: `{{date:PATTERN}}` and `{{time:PATTERN}}` too.
    crate::workflow::fill_template(template, title, date, time, &formats.date, &formats.time)
}

/// `Folder/Name 2.md` (or 3, …): the first copy name no note uses.
pub(super) fn copy_path(notes: &[Note], path: &str) -> String {
    let (folder, file) = path.rsplit_once('/').map_or(("", path), |(f, n)| (f, n));
    let stem = file
        .strip_suffix(".md")
        .or_else(|| file.strip_suffix(".MD"))
        .unwrap_or(file);
    let taken: std::collections::HashSet<String> =
        notes.iter().map(|n| n.path.to_lowercase()).collect();
    (2..)
        .map(|n| {
            let name = format!("{stem} {n}.md");
            if folder.is_empty() {
                name
            } else {
                format!("{folder}/{name}")
            }
        })
        .find(|p| !taken.contains(&p.to_lowercase()))
        .unwrap_or_default()
}

impl NoteLabApp {
    /// After a note is created: if it holds an extracted selection, replace
    /// that selection with a link to it (only when the writing is unchanged)
    /// and stay on the source note. Returns whether it was an extraction.
    pub(super) fn finish_extract(&mut self, ctx: &egui::Context, note: &Note) -> bool {
        let key = egui::Id::new("pending_extract");
        let Some(pending) = ctx
            .data_mut(|d| d.remove_temp::<Option<Extract>>(key))
            .flatten()
            .filter(|p| p.path.eq_ignore_ascii_case(&note.path))
        else {
            return false;
        };
        let Some(s) = self.snapshot.clone() else {
            return true;
        };
        let unchanged = self
            .buffers
            .get(&pending.note_id)
            .is_some_and(|b| b.text == pending.text);
        let target = crate::linking::wiki_target_text(&s, &pending.note_id, &note.id);
        match (unchanged, target) {
            (true, Ok(target)) => {
                // Workflow slice: a link, an embed or nothing, as set.
                let link = crate::workflow::leave_behind(&pending.leave, &target);
                let text = &pending.text;
                let byte = |c: usize| text.char_indices().nth(c).map_or(text.len(), |(i, _)| i);
                let (from, to) = (byte(pending.range.0), byte(pending.range.1));
                let out = format!("{}{link}{}", &text[..from], &text[to..]);
                let caret = pending.range.0 + link.chars().count();
                self.select(&pending.note_id);
                self.mode = Mode::Write;
                self.apply_edit(
                    ctx,
                    &pending.note_id,
                    super::format::Edit {
                        text: out,
                        selection: (caret, caret),
                    },
                );
            }
            _ => {
                self.select(&pending.note_id);
                self.notice = Some(format!(
                    "Made {}; your writing changed meanwhile, so the selection was left in place.",
                    note.path
                ));
            }
        }
        true
    }

    /// Open today's daily note, creating it when it does not exist yet.
    pub(super) fn open_daily(&mut self, ctx: &egui::Context) {
        let Some(s) = self.snapshot.clone() else {
            return;
        };
        let rules = self.notebook_settings.daily();
        let formats = self.notebook_settings.formats();
        let (today, time) = crate::dates::now();
        let name = crate::date_format::format(&rules.format, today, time);
        let daily = daily_notes_by(&s.notes, &rules);
        if let Some((_, i)) = daily.iter().find(|(d, _)| *d == today) {
            let id = s.notes[*i].id.clone();
            self.select(&id);
            return;
        }
        let folder = if rules.folder.is_empty() {
            daily_folder(&s.notes, &daily)
        } else {
            rules.folder.clone()
        };
        let path = if folder.is_empty() {
            format!("{name}.md")
        } else {
            format!("{folder}/{name}.md")
        };
        let mut missing = None;
        let template = if rules.template.is_empty() {
            templates(&s.notes, &self.notebook_settings.templates_folder())
                .into_iter()
                .map(|i| &s.notes[i])
                .find(|n| {
                    let stem = std::path::Path::new(&n.path)
                        .file_stem()
                        .and_then(|s| s.to_str())
                        .unwrap_or_default()
                        .to_lowercase();
                    stem == "daily" || stem == "daily note"
                })
        } else {
            let wanted = rules.template.to_lowercase();
            let found = s.notes.iter().find(|n| {
                let path = n.path.to_lowercase();
                path == wanted || path.strip_suffix(".md") == Some(wanted.as_str())
            });
            if found.is_none() {
                missing = Some(rules.template.clone());
            }
            found
        };
        let text = match template {
            Some(t) => fill_with(&t.text, &name, today, time, &formats),
            None => format!("# {name}\n\n"),
        };
        let mut notice = format!("Started today's note, {name}.");
        if let Some(t) = missing {
            notice.push_str(&format!(
                " The daily template {t} was not found, so it starts empty."
            ));
        }
        self.create_file(ctx, path, text, notice);
    }

    /// Step to the previous or next existing daily note from the one shown
    /// (or from today).
    pub(super) fn step_daily(&mut self, ctx: &egui::Context, forward: bool) {
        let Some(s) = self.snapshot.clone() else {
            return;
        };
        let daily = daily_notes_by(&s.notes, &self.notebook_settings.daily());
        let here = self
            .current
            .as_deref()
            .and_then(|id| daily.iter().position(|(_, i)| s.notes[*i].id == id));
        let target = match here {
            Some(at) if forward => daily.get(at + 1),
            Some(at) => at.checked_sub(1).and_then(|i| daily.get(i)),
            None => {
                let (today, _) = crate::dates::now();
                if forward {
                    daily.iter().find(|(d, _)| *d > today)
                } else {
                    daily.iter().rev().find(|(d, _)| *d < today)
                }
            }
        };
        match target {
            Some((_, i)) => {
                let id = s.notes[*i].id.clone();
                self.select(&id);
            }
            None => {
                self.notice = Some(
                    if forward {
                        "No later daily note."
                    } else {
                        "No earlier daily note."
                    }
                    .into(),
                );
            }
        }
        let _ = ctx;
    }

    /// Insert template `index` (a note index) at the caret, as one edit
    /// (workflow slice: with its properties merged into the note's).
    pub(super) fn insert_template(&mut self, ctx: &egui::Context, index: usize) {
        self.insert_template_merged(ctx, index);
    }

    /// Create a copy of the current note next to it.
    pub(super) fn duplicate_note(&mut self, ctx: &egui::Context) {
        let (Some(s), Some(id)) = (self.snapshot.clone(), self.current.clone()) else {
            return;
        };
        let Some(b) = self.buffers.get(&id) else {
            return;
        };
        let path = copy_path(&s.notes, &b.path);
        let text = b.text.clone();
        self.create_file(ctx, path.clone(), text, format!("Made a copy: {path}."));
    }

    /// Open a note chosen at random (never the one already shown).
    pub(super) fn open_random(&mut self, ctx: &egui::Context) {
        let Some(s) = self.snapshot.clone() else {
            return;
        };
        let others: Vec<_> = s
            .notes
            .iter()
            .filter(|n| Some(&n.id) != self.current.as_ref())
            .collect();
        if others.is_empty() {
            self.notice = Some("There is no other note to open.".into());
            return;
        }
        let seed = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos() as u64);
        let pick = (seed ^ (seed >> 29)).wrapping_mul(0x9e37_79b9_7f4a_7c15) as usize;
        let id = others[pick % others.len()].id.clone();
        self.select(&id);
        let _ = ctx;
    }

    /// A new note named by the current time (`202703011405.md`), the way a
    /// Zettelkasten names notes; a second one in the same minute gets a
    /// suffix (workflow slice: the name format, folder and template are
    /// settings).
    pub(super) fn new_unique_note(&mut self, ctx: &egui::Context) {
        self.unique_note(ctx, false);
    }

    /// Move the selected text into a new note and leave a link in its place.
    /// The new note is created first; the link replaces the selection only
    /// once the file exists, as one undoable edit.
    pub(super) fn extract_selection(&mut self, ctx: &egui::Context) {
        let Some(id) = self.current.clone() else {
            return;
        };
        let Some(b) = self.buffers.get(&id) else {
            return;
        };
        let editor = super::link_editor::editor_id(&id);
        let Some(range) = egui::text_edit::TextEditState::load(ctx, editor)
            .and_then(|st| st.cursor.char_range())
            .map(|r| {
                let (a, z) = (r.primary.index, r.secondary.index);
                (a.min(z), a.max(z))
            })
            .filter(|(a, z)| a < z)
        else {
            self.notice = Some("Select the text to move into a new note first.".into());
            return;
        };
        let byte = |c: usize| {
            b.text
                .char_indices()
                .nth(c)
                .map_or(b.text.len(), |(i, _)| i)
        };
        let selected = b.text[byte(range.0)..byte(range.1)].to_owned();
        // The first line names the note; a heading's marks are dropped.
        let first = selected
            .lines()
            .map(|l| l.trim().trim_start_matches('#').trim())
            .find(|l| !l.is_empty())
            .unwrap_or("Extracted")
            .chars()
            .filter(|c| !matches!(c, '/' | '\\' | ':' | '[' | ']' | '#' | '|' | '^'))
            .take(60)
            .collect::<String>();
        let first = first.trim().trim_start_matches('.').to_owned();
        let name = if first.is_empty() {
            "Extracted".to_owned()
        } else {
            first
        };
        let folder = b.path.rsplit_once('/').map(|(f, _)| f.to_owned());
        let taken: std::collections::HashSet<String> = self
            .snapshot
            .as_ref()
            .map(|s| s.notes.iter().map(|n| n.path.to_lowercase()).collect())
            .unwrap_or_default();
        let path = std::iter::once(name.clone())
            .chain((2..).map(|n| format!("{name} {n}")))
            .map(|stem| match &folder {
                Some(f) => format!("{f}/{stem}.md"),
                None => format!("{stem}.md"),
            })
            .find(|p| !taken.contains(&p.to_lowercase()))
            .unwrap_or_default();
        let body = if selected.trim_start().starts_with("# ") {
            selected.trim_start().to_owned()
        } else {
            format!("# {name}\n\n{}", selected.trim())
        };
        let pending = Extract {
            note_id: id,
            range,
            text: b.text.clone(),
            path: path.clone(),
            leave: self.extract_leaves(),
        };
        ctx.data_mut(|d| d.insert_temp(egui::Id::new("pending_extract"), Some(pending)));
        self.create_file(
            ctx,
            path.clone(),
            body,
            format!("Moved the selection into {path}."),
        );
    }

    pub(super) fn copy_note_path(&mut self, ctx: &egui::Context) {
        if let Some(path) = self
            .current
            .as_ref()
            .and_then(|id| self.buffers.get(id))
            .map(|b| b.path.clone())
        {
            ctx.copy_text(path.clone());
            self.notice = Some(format!("Copied the path {path}."));
        }
    }

    pub(super) fn create_file(
        &mut self,
        ctx: &egui::Context,
        path: String,
        text: String,
        notice: String,
    ) {
        if self.busy.is_some() {
            self.notice = Some("Wait for the current operation to finish.".into());
            return;
        }
        let Some(v) = self.vault.clone() else {
            return;
        };
        self.job(ctx, "Creating note", move || {
            let result = make_parents(&v, &path)
                .and_then(|()| v.create(&path, &text))
                .and_then(|note| Ok((note, v.snapshot()?)));
            AppEvent::FileOp(super::file_ops::Outcome::Created { result, notice })
        });
    }
}

/// Make the folders on the way to `path` that are missing (settings slice:
/// a daily folder from settings may not exist yet), one checked level at a
/// time through `Vault::create_folder`.
fn make_parents(v: &Vault, path: &str) -> crate::Result<()> {
    let Some((folder, _)) = path.rsplit_once('/') else {
        return Ok(());
    };
    let mut prefix = String::new();
    for part in folder.split('/') {
        if !prefix.is_empty() {
            prefix.push('/');
        }
        prefix.push_str(part);
        if !v.root().join(&prefix).is_dir() {
            match v.create_folder(&prefix) {
                Ok(()) => {}
                // Made meanwhile: fine; `create` checks the path again.
                Err(_) if v.root().join(&prefix).is_dir() => {}
                Err(e) => return Err(e),
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn notes(paths: &[&str]) -> Vec<Note> {
        paths
            .iter()
            .map(|p| Note::new(p.to_string(), p.to_string(), String::new()))
            .collect()
    }

    #[test]
    fn daily_notes_are_found_by_date_and_folder() {
        let n = notes(&[
            "Journal/2027-01-02.md",
            "Journal/2027-01-01.md",
            "2027-01-03.md",
            "Ideas.md",
            "2027-02-30.md",
        ]);
        let daily = daily_notes(&n);
        let dates: Vec<_> = daily.iter().map(|(d, _)| d.to_string()).collect();
        assert_eq!(dates, ["2027-01-01", "2027-01-02", "2027-01-03"]);
        assert_eq!(daily_folder(&n, &daily), "Journal");
        assert_eq!(daily_folder(&n, &[]), "");
    }

    #[test]
    fn daily_rules_from_settings_name_and_find_notes() {
        let n = notes(&[
            "Journal/Days/01.03.2027 Mon.md",
            "Journal/Days/02.03.2027 Tue.md",
            "Journal/Days/03.03.2027 Mon.md",
            "Elsewhere/04.03.2027 Thu.md",
            "2027-03-05.md",
        ]);
        let rules = DailyRules {
            folder: "Journal/Days".into(),
            format: "DD.MM.YYYY ddd".into(),
            template: String::new(),
        };
        // Only real dates with the right weekday, only in the folder.
        let dates: Vec<_> = daily_notes_by(&n, &rules)
            .iter()
            .map(|(d, _)| d.to_string())
            .collect();
        assert_eq!(dates, ["2027-03-01", "2027-03-02"]);
        // Without a folder, any folder; the default format is the old one.
        let anywhere = DailyRules {
            folder: String::new(),
            ..rules
        };
        assert_eq!(daily_notes_by(&n, &anywhere).len(), 3);
        assert_eq!(daily_notes(&n).len(), 1);
        let date = Date::parse("2027-03-01").unwrap();
        let formats = Formats {
            date: "dddd D MMMM YYYY".into(),
            time: "h:mm A".into(),
        };
        assert_eq!(
            fill_with(
                "{{date}} at {{time}} — {{title}}",
                "Plan",
                date,
                (14, 5),
                &formats
            ),
            "Monday 1 March 2027 at 2:05 PM — Plan"
        );
    }

    #[test]
    fn templates_copies_and_placeholders() {
        let n = notes(&[
            "Templates/Meeting.md",
            "templates/Daily.md",
            "Notes/Templates/x.md",
            "A.md",
            "A 2.md",
        ]);
        assert_eq!(templates(&n, "Templates"), [0, 1]);
        assert_eq!(templates(&n, "Notes/Templates"), [2]);
        assert_eq!(copy_path(&n, "A.md"), "A 3.md");
        assert_eq!(copy_path(&n, "Notes/B.md"), "Notes/B 2.md");
        let date = Date::parse("2027-03-01").unwrap();
        assert_eq!(
            fill("# {{title}}\n{{date}} {{time}}", "Plan", date, (9, 5)),
            "# Plan\n2027-03-01 09:05"
        );
    }
}
