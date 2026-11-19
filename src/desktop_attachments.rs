//! Attachments. Files dropped on the Write view are copied into the
//! notebook's attachments folder (`attachments/` unless Settings choose
//! another; made on first use, never overwriting)
//! and linked at the caret as one undoable edit: `![[photo.png]]` for a
//! picture, `[[report.pdf]]` for anything else. "Show attachments" lists the
//! notebook's other files to open or copy as a link.
//!
//! A picture on the clipboard pastes with ⌘V (`desktop_paste.rs`), and the
//! attachments folder is a setting (settings slice).
use super::images::{self, lock};
use super::*;
use crate::storage::Attached;
use chrome::{Action, Role};

/// Files taken from one drop, at most.
const MAX_DROPPED: usize = 20;
/// Rows the attachments list shows, at most.
pub(super) const MAX_LISTED: usize = 1_000;
const ROW: f32 = 42.0;

/// Files dropped on a note: where to link them and what became of each.
pub(super) struct Dropped {
    /// The notebook they were copied into.
    root: PathBuf,
    note: String,
    /// The caret (in characters) and the text's revision when they were dropped.
    caret: Option<(usize, String)>,
    results: Vec<(String, crate::Result<Attached>)>,
    left_out: usize,
    /// A picture pasted from the clipboard (settings slice).
    pasted: bool,
}
impl Dropped {
    /// A pasted picture, saved (or not) as `name`.
    pub(super) fn pasted(
        root: PathBuf,
        note: String,
        caret: Option<(usize, String)>,
        name: String,
        result: crate::Result<Attached>,
    ) -> Self {
        Self {
            root,
            note,
            caret,
            results: vec![(name, result)],
            left_out: 0,
            pasted: true,
        }
    }
}

/// How to write a link to a notebook file in a note: by name when the name
/// is unique, by path otherwise, as a Markdown link when the name holds
/// characters a wiki link cannot.
pub(super) fn link_text(index: &images::FileIndex, path: &str) -> String {
    let name = path.rsplit('/').next().unwrap_or(path);
    let picture = images::is_picture(path);
    let target = if index.same_name(name) > 1 {
        path
    } else {
        name
    };
    if target.contains(['[', ']', '|', '#', '^', '\n']) {
        let mut encoded = String::new();
        for b in path.bytes() {
            match b {
                b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'/' | b'-' | b'_' | b'.' | b'~' => {
                    encoded.push(b as char)
                }
                b => encoded.push_str(&format!("%{b:02X}")),
            }
        }
        let label = name.replace('[', "\\[").replace(']', "\\]");
        return if picture {
            format!("![{label}]({encoded})")
        } else {
            format!("[{label}]({encoded})")
        };
    }
    if picture {
        format!("![[{target}]]")
    } else {
        format!("[[{target}]]")
    }
}

fn plural(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}
fn human_size(bytes: u64) -> String {
    match bytes {
        1 => "1 byte".into(),
        b if b < 1024 => format!("{b} bytes"),
        b if b < 1024 * 1024 => format!("{:.0} KB", b as f64 / 1024.0),
        b => format!("{:.1} MB", b as f64 / (1024.0 * 1024.0)),
    }
}

#[derive(Clone, Default)]
struct ListState {
    open: bool,
    filter: String,
    focus: bool,
    /// Rows matching (filter, file list generation), and how many files there are.
    rows: Option<(String, u64, Arc<Vec<usize>>, usize)>,
}
fn list_key() -> egui::Id {
    egui::Id::new("attachments_list")
}
enum ListAction {
    Open(String),
    Copy(String),
}

impl NoteLabApp {
    /// Each frame: keep pictures on the open notebook, take dropped files,
    /// and draw the attachments list when it is open.
    pub(super) fn update_images(&mut self, ctx: &egui::Context) {
        {
            let shared = images::library(ctx);
            let mut lib = lock(&shared);
            lib.sync(ctx, self.vault.as_ref());
            lib.poll(ctx);
            lib.next_frame();
        }
        self.drop_hint(ctx);
        self.take_drops(ctx);
        // Settings slice: ⌘V with a picture on the clipboard.
        self.paste_picture_keys(ctx);
        self.attachments_dialog(ctx);
    }

    /// Files slice: where files attached to this note go.
    pub(super) fn attachment_folder_of(&self, note: &str) -> String {
        let path = self
            .snapshot
            .as_ref()
            .and_then(|s| s.note(note).ok())
            .map(|n| n.path.clone());
        self.notebook_settings
            .attachments_folder_for(path.as_deref())
    }

    fn writing_note(&self, ctx: &egui::Context) -> Option<String> {
        let writing = self.mode == Mode::Write
            && !super::canvas_view::is_open(ctx)
            && !super::table::is_open(ctx);
        self.current.clone().filter(|_| writing)
    }

    /// The editor's caret (the end of any selection), in characters.
    fn caret(&self, ctx: &egui::Context, note: &str) -> Option<usize> {
        egui::text_edit::TextEditState::load(ctx, super::link_editor::editor_id(note))
            .and_then(|s| s.cursor.char_range())
            .map(|r| r.primary.index.max(r.secondary.index))
    }

    /// While files hover over the window: where they would go.
    fn drop_hint(&self, ctx: &egui::Context) {
        if self.vault.is_none() || ctx.input(|i| i.raw.hovered_files.is_empty()) {
            return;
        }
        let text = if super::canvas_view::is_open(ctx) {
            // Depth slice: drops on a canvas become cards.
            "Drop to add cards to this canvas"
        } else if self.writing_note(ctx).is_some() {
            "Drop to attach to this note"
        } else {
            "Open a note in Write view to attach files"
        };
        egui::Area::new(egui::Id::new("drop_hint"))
            .order(egui::Order::Foreground)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .interactable(false)
            .show(ctx, |ui| {
                chrome::dialog_frame(ui.style()).show(ui, |ui| {
                    ui.label(RichText::new(text).size(16.0).color(ink()));
                    chrome::note(ui, "Files are copied into the attachments folder.");
                });
            });
    }

    /// Copy dropped files in (off the UI thread), to link them once done.
    fn take_drops(&mut self, ctx: &egui::Context) {
        let dropped: Vec<PathBuf> = ctx.input(|i| {
            i.raw
                .dropped_files
                .iter()
                .filter_map(|f| f.path.clone())
                .collect()
        });
        if dropped.is_empty() {
            return;
        }
        // Depth slice: files dropped on a canvas become cards there.
        if super::canvas_view::is_open(ctx) {
            self.canvas_take_drops(ctx, dropped);
            return;
        }
        self.attach_files(ctx, dropped);
    }

    /// Copy these files in (off the UI thread) and link them at the caret
    /// of the note being written (files slice: also "Attach file…").
    pub(super) fn attach_files(&mut self, ctx: &egui::Context, dropped: Vec<PathBuf>) {
        let Some(vault) = self.vault.clone() else {
            return;
        };
        let Some(note) = self.writing_note(ctx) else {
            self.notice =
                Some("To attach files, open a note in Write view and drop them on it.".into());
            return;
        };
        if self.busy.is_some() {
            self.notice =
                Some("Wait for the current operation to finish, then drop the files again.".into());
            return;
        }
        let root = vault.root().to_path_buf();
        // Files slice: the attachment location follows the note.
        let folder = self.attachment_folder_of(&note);
        let left_out = dropped.len().saturating_sub(MAX_DROPPED);
        let files: Vec<PathBuf> = dropped.into_iter().take(MAX_DROPPED).collect();
        let caret = self.caret(ctx, &note).map(|c| {
            let text = &self.buffers[&note].text;
            (c, crate::revision(text))
        });
        self.job(ctx, "Attaching files", move || {
            let results = files
                .iter()
                .map(|f| {
                    let name = f.file_name().map_or_else(
                        || f.display().to_string(),
                        |n| n.to_string_lossy().into_owned(),
                    );
                    (name, vault.add_attachment_at(f, &folder))
                })
                .collect();
            AppEvent::FileOp(super::file_ops::Outcome::Attached(Dropped {
                root,
                note,
                caret,
                results,
                left_out,
                pasted: false,
            }))
        });
    }

    /// Dropped files are in: link them where the caret was, as one edit.
    pub(super) fn attachments_added(&mut self, ctx: &egui::Context, dropped: Dropped) {
        let Dropped {
            root,
            note,
            caret,
            results,
            left_out,
            pasted,
        } = dropped;
        let folder = match self.attachment_folder_of(&note) {
            f if f.is_empty() => "the notebook folder".to_owned(),
            f => format!("{f}/"),
        };
        if self.vault.as_ref().map(Vault::root) != Some(root.as_path()) {
            // Another notebook opened meanwhile: the copies stay where they went.
            self.notice = Some(format!(
                "Files were attached in {}, which is no longer open.",
                root.display()
            ));
            return;
        }
        let shared = images::library(ctx);
        let (mut links, mut problems, mut copied, mut in_place) = (vec![], vec![], 0, 0);
        for (name, result) in results {
            match result {
                Ok(attached) => {
                    let bytes = std::fs::metadata(root.join(&attached.path)).map_or(0, |m| m.len());
                    let mut lib = lock(&shared);
                    lib.add_file(&attached.path, bytes);
                    links.push(link_text(&lib.index(), &attached.path));
                    if attached.copied {
                        copied += 1;
                    } else {
                        in_place += 1;
                    }
                }
                Err(e) => problems.push(format!("{name}: {e}")),
            }
        }
        let mut message = Vec::new();
        if pasted && copied > 0 {
            message.push(format!("Pasted the picture into {folder}."));
        } else if copied > 0 {
            message.push(format!(
                "Attached {} in {folder}.",
                plural(copied, "file", "files")
            ));
        }
        if in_place > 0 {
            message.push(format!(
                "Linked {} already in this notebook.",
                plural(in_place, "file", "files")
            ));
        }
        if !links.is_empty() {
            let insertion = links.join("\n");
            let open = self.current.as_deref() == Some(note.as_str());
            match self.buffers.get(&note).filter(|_| open) {
                Some(b) => {
                    let text = &b.text;
                    let count = text.chars().count();
                    // Where the caret was at the drop, if the writing is unchanged.
                    let at = match caret {
                        Some((c, revision)) if revision == crate::revision(text) => c,
                        _ => self.caret(ctx, &note).unwrap_or(count),
                    }
                    .min(count);
                    let byte = text.char_indices().nth(at).map_or(text.len(), |(b, _)| b);
                    let mut next = text.clone();
                    next.insert_str(byte, &insertion);
                    let end = at + insertion.chars().count();
                    let edit = super::format::Edit {
                        text: next,
                        selection: (end, end),
                    };
                    if !self.apply_edit(ctx, &note, edit) {
                        ctx.copy_text(insertion);
                        message.push(
                            "The links would not fit in the note, so they are on the clipboard."
                                .into(),
                        );
                    }
                }
                None => {
                    ctx.copy_text(insertion);
                    message.push(
                        "That note is no longer in front, so the links are on the clipboard."
                            .into(),
                    );
                }
            }
        }
        if pasted && !problems.is_empty() {
            let why = problems.join("; ");
            let why = why.split_once(": ").map_or(why.as_str(), |(_, w)| w);
            message.push(format!("Nothing pasted: {why}."));
        } else if !problems.is_empty() {
            message.push(format!("Not attached: {}.", problems.join("; ")));
        }
        if left_out > 0 {
            message.push(format!(
                "{} left out: drop at most {MAX_DROPPED} at a time.",
                plural(left_out, "file was", "files were")
            ));
        }
        self.notice = Some(message.join(" "));
    }

    /// Open the list of the notebook's files that are not notes.
    pub(super) fn show_attachments(&mut self, ctx: &egui::Context) {
        let state = ListState {
            open: true,
            focus: true,
            ..Default::default()
        };
        ctx.data_mut(|d| d.insert_temp(list_key(), state));
        lock(&images::library(ctx)).request_index(ctx, true);
    }

    fn attachments_dialog(&mut self, ctx: &egui::Context) {
        let mut state: ListState = ctx.data(|d| d.get_temp(list_key())).unwrap_or_default();
        if !state.open {
            return;
        }
        let Some(root) = self.vault.as_ref().map(|v| v.root().to_path_buf()) else {
            ctx.data_mut(|d| d.remove::<ListState>(list_key()));
            return;
        };
        let (index, generation) = {
            let shared = images::library(ctx);
            let lib = lock(&shared);
            (lib.index(), lib.generation())
        };
        let filter = state.filter.trim().to_lowercase();
        let (rows, total) = match &state.rows {
            Some((f, g, rows, total)) if *f == filter && *g == generation => (rows.clone(), *total),
            _ => {
                // Canvases and bases (depth slice) are not attachments.
                let listed = |p: &str| {
                    let p = p.to_lowercase();
                    !p.ends_with(".canvas") && !p.ends_with(".base")
                };
                let total = index.files().iter().filter(|f| listed(&f.path)).count();
                let rows: Vec<usize> = index
                    .files()
                    .iter()
                    .enumerate()
                    .filter(|(_, f)| {
                        listed(&f.path)
                            && (filter.is_empty() || f.path.to_lowercase().contains(&filter))
                    })
                    .map(|(i, _)| i)
                    .take(MAX_LISTED + 1)
                    .collect();
                let rows = Arc::new(rows);
                state.rows = Some((filter.clone(), generation, rows.clone(), total));
                (rows, total)
            }
        };
        let mut open = !ctx.input(|i| i.key_pressed(egui::Key::Escape));
        let mut done = false;
        let mut action = None;
        let max_height = (ctx.screen_rect().height() - 280.0).max(ROW * 2.0);
        chrome::dialog(
            ctx,
            "attachments_window",
            "Attachments",
            600.0,
            chrome::Place::Centre,
            Some(&mut open),
            |ui| {
                let more = if index.truncated { " or more" } else { "" };
                chrome::note(
                    ui,
                    &format!(
                        "{}{more} in this notebook that are not notes. Open one, or copy a link to paste into a note.",
                        plural(total, "file", "files")
                    ),
                );
                ui.add_space(8.0);
                let field = ui.add(chrome::text_field(
                    &mut state.filter,
                    "Filter by name or folder",
                ));
                if std::mem::take(&mut state.focus) {
                    field.request_focus();
                }
                ui.add_space(8.0);
                if rows.is_empty() {
                    chrome::note(
                        ui,
                        if total == 0 {
                            "No attachments yet. Drop files on a note in Write view to add them."
                        } else {
                            "No files match."
                        },
                    );
                }
                let shown = rows.len().min(MAX_LISTED);
                egui::ScrollArea::vertical()
                    .max_height(max_height)
                    .auto_shrink([false, true])
                    .show_rows(ui, ROW, shown, |ui, range| {
                        for i in range {
                            let file = &index.files()[rows[i]];
                            ui.push_id(&file.path, |ui| attachment_row(ui, file, &mut action));
                        }
                    });
                if rows.len() > MAX_LISTED {
                    chrome::note(ui, "Showing the first 1,000. Type to narrow the list.");
                }
                chrome::footer(ui, |ui| {
                    done = ui.add(Action::new("Done").role(Role::Primary)).clicked();
                });
            },
        );
        state.open = open && !done;
        let open = state.open;
        if open {
            ctx.data_mut(|d| d.insert_temp(list_key(), state));
        } else {
            ctx.data_mut(|d| d.remove::<ListState>(list_key()));
        }
        match action {
            Some(ListAction::Open(path)) => images::open_file(ctx, &root.join(path)),
            Some(ListAction::Copy(path)) => {
                let link = link_text(&index, &path);
                ctx.copy_text(link.clone());
                self.notice = Some(format!(
                    "Copied {link}. Paste it into a note to link the file."
                ));
            }
            None => {}
        }
    }
}

fn attachment_row(
    ui: &mut egui::Ui,
    file: &crate::storage::NotebookFile,
    action: &mut Option<ListAction>,
) {
    let name = file.path.rsplit('/').next().unwrap_or(&file.path);
    let folder = file
        .path
        .rfind('/')
        .map_or("Notebook folder", |i| &file.path[..i]);
    ui.allocate_ui_with_layout(
        Vec2::new(ui.available_width(), ROW),
        egui::Layout::right_to_left(egui::Align::Center),
        |ui| {
            ui.set_height(ROW);
            let copy = ui.add(Action::new("Copy link").small());
            copy.widget_info(|| {
                egui::WidgetInfo::labeled(
                    egui::WidgetType::Button,
                    true,
                    format!("Copy link to {name}"),
                )
            });
            if copy.clicked() {
                *action = Some(ListAction::Copy(file.path.clone()));
            }
            let open = ui.add(Action::new("Open").small());
            open.widget_info(|| {
                egui::WidgetInfo::labeled(egui::WidgetType::Button, true, format!("Open {name}"))
            });
            if open.clicked() {
                *action = Some(ListAction::Open(file.path.clone()));
            }
            ui.with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
                ui.add_space(3.0);
                ui.spacing_mut().item_spacing.y = 1.0;
                ui.add(egui::Label::new(RichText::new(name).size(14.0).color(ink())).truncate());
                ui.add(
                    egui::Label::new(
                        RichText::new(format!("{folder} · {}", human_size(file.bytes)))
                            .size(12.0)
                            .color(muted()),
                    )
                    .truncate(),
                );
            });
        },
    );
}
