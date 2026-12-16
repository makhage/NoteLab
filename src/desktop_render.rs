//! Render slice: what joins the Read view's new rendering to the app.
//!
//! - Task boxes in the Read view switch `- [ ]`/`- [x]` in the note: an
//!   open note through `apply_edit` (one undoable step, ⌘Z works in the
//!   Read view too), an embedded note that is not open through a
//!   revision-checked save.
//! - The inline title: the note's file name above the text, editable; a
//!   new name renames through the guarded rename that keeps links working.
//! - "Properties in document": visible, hidden or source.
//! - The status bar's counts, cached by text and selection.
//! - The footnotes pane, the document bar's breadcrumb and its ⋯ menu.
//! - Exported pages: comments hidden, inline footnotes numbered, code
//!   coloured, diagrams as SVG and the HTML subset kept safe.
use super::*;
use pulldown_cmark::{CodeBlockKind, CowStr, Event, LinkType, Tag, TagEnd};
use std::cell::RefCell;

#[path = "desktop_render_media.rs"]
pub(super) mod media;
#[path = "desktop_render_svg.rs"]
pub(super) mod svg;
#[cfg(test)]
#[path = "desktop_render_tests.rs"]
mod tests;
#[path = "desktop_render_text.rs"]
pub(super) mod text;

// ---------------------------------------------------------------- task boxes

thread_local! {
    /// While a note's blocks are drawn: the note and where its blocks'
    /// text starts in it (an embed shows a section of its note).
    static TASKS: RefCell<Option<(String, usize)>> = const { RefCell::new(None) };
}
/// Task boxes drawn while this lives belong to `note`.
pub(super) struct TaskScope(Option<(String, usize)>);
impl TaskScope {
    pub fn enter(note: &str, base: usize) -> Self {
        Self(TASKS.with(|t| t.replace(Some((note.to_owned(), base)))))
    }
}
impl Drop for TaskScope {
    fn drop(&mut self) {
        let previous = self.0.take();
        TASKS.with(|t| *t.borrow_mut() = previous);
    }
}
/// Whether task boxes drawn now can be switched.
pub(super) fn tasks_live() -> bool {
    TASKS.with(|t| t.borrow().is_some())
}
#[derive(Clone, Debug)]
struct Toggle {
    note: String,
    offset: usize,
    was: bool,
}
fn toggles_id() -> egui::Id {
    egui::Id::new("render_task_toggles")
}
/// A task box at `offset` (in the blocks' text) was clicked.
pub(super) fn request_task(ctx: &egui::Context, offset: usize, was: bool) {
    let Some((note, base)) = TASKS.with(|t| t.borrow().clone()) else {
        return;
    };
    ctx.data_mut(|d| {
        let list = d.get_temp_mut_or_default::<Vec<Toggle>>(toggles_id());
        if list.len() < 64 {
            list.push(Toggle {
                note,
                offset: base + offset,
                was,
            });
        }
    });
}

// ---------------------------------------------------------------- footnote jumps

#[derive(Clone, Debug, PartialEq)]
struct FootnoteJump {
    note: String,
    block: usize,
}
fn jump_id() -> egui::Id {
    egui::Id::new("render_footnote_jump")
}
/// A footnote jump waits for this note: draw every block, unfold all.
pub(super) fn footnote_jump_pending(ctx: &egui::Context, note: &str) -> bool {
    ctx.data(|d| d.get_temp::<FootnoteJump>(jump_id()))
        .is_some_and(|j| j.note == note)
}
/// After drawing block `index`: scroll to it when a footnote jump wants it.
pub(super) fn after_block(ui: &egui::Ui, note: &str, index: usize, rect: egui::Rect) {
    let Some(jump) = ui.ctx().data(|d| d.get_temp::<FootnoteJump>(jump_id())) else {
        return;
    };
    if jump.note == note && jump.block == index {
        ui.scroll_to_rect(rect, Some(egui::Align::Center));
        ui.ctx().data_mut(|d| d.remove::<FootnoteJump>(jump_id()));
    }
}

// ---------------------------------------------------------------- settings

/// How front matter shows in the Read view.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum PropertiesMode {
    Visible,
    Hidden,
    Source,
}
pub(super) fn properties_mode(word: &str) -> PropertiesMode {
    match word {
        "hidden" => PropertiesMode::Hidden,
        "source" => PropertiesMode::Source,
        _ => PropertiesMode::Visible,
    }
}
/// Rows for the Settings dialog's Writing page.
pub(super) fn settings_rows(ui: &mut egui::Ui, e: &mut crate::settings::Editor) {
    ui.add_space(12.0);
    ui.label(
        RichText::new("In the document")
            .size(13.5)
            .strong()
            .color(ink()),
    );
    ui.add_space(4.0);
    ui.checkbox(&mut e.inline_title, "Show inline title");
    chrome::note(
        ui,
        "The note's file name above its text; edit it to rename the note.",
    );
    ui.add_space(6.0);
    ui.label(
        RichText::new("Properties in document")
            .size(13.0)
            .color(ink()),
    );
    let mut mode = match properties_mode(&e.properties_in_document) {
        PropertiesMode::Visible => "visible",
        PropertiesMode::Hidden => "hidden",
        PropertiesMode::Source => "source",
    };
    if let Some(picked) = chrome::segmented(
        ui,
        &mut mode,
        &[
            ("visible", "Visible"),
            ("hidden", "Hidden"),
            ("source", "Source"),
        ],
    ) {
        e.properties_in_document = picked.into();
    }
}

// ---------------------------------------------------------------- palette

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum RenderAct {
    Footnotes,
}
fn pane_id() -> egui::Id {
    egui::Id::new("render_footnotes_pane")
}

// ---------------------------------------------------------------- status

#[derive(Clone, Debug, PartialEq)]
struct StatusKey {
    note: String,
    len: usize,
    hash: u64,
    selection: Option<(usize, usize)>,
    graph: usize,
}
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct StatusLine {
    pub counts: text::Counts,
    pub selection: Option<text::Counts>,
    pub backlinks: usize,
    pub properties: usize,
}
/// The status line's numbers for a note (pure; cached by the caller).
pub(super) fn status_line(
    text_: &str,
    selection: Option<(usize, usize)>,
    backlinks: usize,
) -> StatusLine {
    StatusLine {
        counts: text::counts(text_),
        selection: selection.map(|(a, b)| text::selection_counts(text_, a, b)),
        backlinks,
        properties: crate::tags::front_matter(text_)
            .map_or(0, |(yaml, _)| super::reader::properties(yaml).len()),
    }
}
fn thousands(n: usize) -> String {
    let s = n.to_string();
    let mut out = String::with_capacity(s.len() + s.len() / 3);
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out
}
fn plural(n: usize, one: &str, many: &str) -> String {
    format!("{} {}", thousands(n), if n == 1 { one } else { many })
}

// ---------------------------------------------------------------- export

/// Source for an exported page: comments removed, inline footnotes as
/// numbered footnotes at the end (outside code).
pub(super) fn export_source(source: &str) -> String {
    let text = text::strip_comments(source).map_or_else(|| source.to_owned(), |s| s.text);
    if !text.contains("^[") {
        return text;
    }
    let mut out = String::with_capacity(text.len() + 64);
    let mut notes: Vec<String> = Vec::new();
    let mut fence: Option<(char, usize)> = None;
    for line in text.split_inclusive('\n') {
        let trimmed = line.trim_start();
        let mark = trimmed.chars().next().filter(|c| *c == '`' || *c == '~');
        let run = mark.map_or(0, |m| trimmed.chars().take_while(|c| *c == m).count());
        if let Some((m, n)) = fence {
            if mark == Some(m) && run >= n {
                fence = None;
            }
            out.push_str(line);
            continue;
        }
        if let (Some(m), true) = (mark, run >= 3) {
            fence = Some((m, run));
            out.push_str(line);
            continue;
        }
        // Outside code spans: `^[ … ]` with nested brackets.
        let b = line.as_bytes();
        let mut i = 0;
        let mut last = 0;
        while i < b.len() {
            if b[i] == b'`' {
                let n = b[i..].iter().take_while(|&&c| c == b'`').count();
                let close = line[i + n..].find(&"`".repeat(n)).map(|p| i + n + p + n);
                i = close.unwrap_or(i + n);
                continue;
            }
            if b[i] == b'^' && b.get(i + 1) == Some(&b'[') && notes.len() < 1024 {
                let mut depth = 0usize;
                let mut j = i + 2;
                let mut end = None;
                while j < b.len() {
                    match b[j] {
                        b'[' => depth += 1,
                        b']' if depth == 0 => {
                            end = Some(j);
                            break;
                        }
                        b']' => depth -= 1,
                        _ => {}
                    }
                    j += 1;
                }
                if let Some(end) = end.filter(|&e| e > i + 2) {
                    out.push_str(&line[last..i]);
                    notes.push(line[i + 2..end].to_owned());
                    out.push_str(&format!("[^note-lab-inline-{}]", notes.len()));
                    i = end + 1;
                    last = i;
                    continue;
                }
            }
            i += 1;
        }
        out.push_str(&line[last..]);
    }
    if !notes.is_empty() {
        if !out.ends_with('\n') {
            out.push('\n');
        }
        for (k, note) in notes.iter().enumerate() {
            out.push_str(&format!(
                "\n[^note-lab-inline-{}]: {}\n",
                k + 1,
                note.trim()
            ));
        }
    }
    out
}

fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            c => out.push(c),
        }
    }
    out
}

/// Raw HTML from a note, made safe for an exported page: tags of the subset
/// kept (attributes only where safe), everything else escaped as text.
/// `<img>` becomes a picture event, so local pictures are included as
/// Markdown pictures are.
pub(super) fn export_html(raw: &str) -> Vec<Event<'static>> {
    let mut out: Vec<Event<'static>> = Vec::new();
    let mut html = String::new();
    let mut rest = raw;
    let flush = |html: &mut String, out: &mut Vec<Event<'static>>| {
        if !html.is_empty() {
            out.push(Event::Html(CowStr::from(std::mem::take(html))));
        }
    };
    while !rest.is_empty() {
        let next = rest.find('<').unwrap_or(rest.len());
        if next > 0 {
            html.push_str(&escape(&super::reader::decode_entities(&rest[..next])));
            rest = &rest[next..];
            continue;
        }
        if rest.starts_with("<!--") {
            let end = rest.find("-->").map_or(rest.len(), |p| p + 3);
            rest = &rest[end..];
            continue;
        }
        let end = rest[1..]
            .find(['>', '<'])
            .filter(|&p| rest.as_bytes()[1 + p] == b'>')
            .map(|p| p + 2);
        let Some(end) = end.filter(|&e| e <= 4096) else {
            html.push_str("&lt;");
            rest = &rest[1..];
            continue;
        };
        let source = &rest[..end];
        rest = &rest[end..];
        let Some(tag) = super::reader::parse_tag(source) else {
            html.push_str(&escape(source));
            continue;
        };
        let slash = if tag.closing { "/" } else { "" };
        // Toolbar slice: coloured spans and marks, aligned paragraphs.
        if let Some(open) = super::html_style::export_tag(&tag) {
            html.push_str(&open);
            continue;
        }
        match tag.name.as_str() {
            "b" | "strong" | "i" | "em" | "u" | "ins" | "s" | "del" | "strike" | "mark" | "sub"
            | "sup" | "kbd" | "code" | "span" | "div" | "p" | "summary" | "cite" => {
                html.push_str(&format!("<{slash}{}>", tag.name));
            }
            "br" => html.push_str("<br>"),
            "details" => {
                let open = if !tag.closing && tag.attr("open").is_some() {
                    " open"
                } else {
                    ""
                };
                html.push_str(&format!("<{slash}details{open}>"));
            }
            "a" if tag.closing => html.push_str("</a>"),
            "a" => match tag.attr("href").and_then(super::reader::safe_href) {
                Some(href) => html.push_str(&format!("<a href=\"{}\">", escape(href))),
                None => html.push_str("<a>"),
            },
            "img" if !tag.closing => {
                if let Some(src) = tag.attr("src").filter(|s| !s.trim().is_empty()) {
                    flush(&mut html, &mut out);
                    out.push(Event::Start(Tag::Image {
                        link_type: LinkType::Inline,
                        dest_url: CowStr::from(src.to_owned()),
                        title: CowStr::from(""),
                        id: CowStr::from(""),
                    }));
                    let alt = tag.attr("alt").unwrap_or("").to_owned();
                    if !alt.is_empty() {
                        out.push(Event::Text(CowStr::from(alt)));
                    }
                    out.push(Event::End(TagEnd::Image));
                }
            }
            _ => html.push_str(&escape(source)),
        }
    }
    flush(&mut html, &mut out);
    out
}

/// The exporter's events with code coloured, diagrams drawn and raw HTML
/// made safe.
pub(super) fn export_events<'a>(
    events: impl Iterator<Item = Event<'a>>,
) -> impl Iterator<Item = Event<'a>> {
    let mut code: Option<(String, String)> = None;
    events.flat_map(move |event| -> Vec<Event<'a>> {
        if let Some((_, text)) = &mut code {
            return match event {
                Event::Text(t) => {
                    text.push_str(&t);
                    Vec::new()
                }
                Event::End(TagEnd::CodeBlock) => {
                    let (info, text) = code.take().unwrap_or_default();
                    let html = if super::mermaid::is_mermaid(&info) {
                        super::mermaid::svg(&text).unwrap_or_else(|| {
                            // Mermaid slice: the reason, with its line.
                            format!(
                                "<p class=\"diagram-note\">{}</p>\n{}",
                                super::mermaid::paint::esc(&super::mermaid::export_note(&text)),
                                super::syntax::html(&text, "")
                            )
                        })
                    } else {
                        super::syntax::html(&text, &info)
                    };
                    vec![Event::Html(CowStr::from(html))]
                }
                _ => Vec::new(),
            };
        }
        match event {
            Event::Start(Tag::CodeBlock(kind)) => {
                let info = match kind {
                    CodeBlockKind::Fenced(info) => info.to_string(),
                    CodeBlockKind::Indented => String::new(),
                };
                code = Some((info, String::new()));
                Vec::new()
            }
            // Editing slice's highlights pass through whole: the exporter
            // writes them with their colour class.
            Event::InlineHtml(raw)
                if super::highlight::open_tag(&raw).is_some()
                    || super::highlight::is_close(&raw) =>
            {
                vec![Event::InlineHtml(raw)]
            }
            Event::Html(raw) | Event::InlineHtml(raw) => export_html(&raw)
                .into_iter()
                .map(|e| e as Event<'a>)
                .collect(),
            other => vec![other],
        }
    })
}

// ---------------------------------------------------------------- the app

#[derive(Clone, Debug)]
struct PendingRename {
    note: String,
    target: String,
}
fn rename_id() -> egui::Id {
    egui::Id::new("render_inline_rename")
}

/// A typed title as a file name, or why it cannot be one.
pub(super) fn title_name(typed: &str) -> Result<String, &'static str> {
    let name = typed.trim();
    if name.is_empty() {
        return Err("A note needs a name.");
    }
    if name.contains(['/', '\\', ':']) || name.chars().any(char::is_control) {
        return Err(
            "A note's name can't contain / \\ or :. Use Rename or move to change its folder.",
        );
    }
    if name.starts_with('.') {
        return Err("A note's name can't start with a dot.");
    }
    if name.chars().count() > 200 {
        return Err("That name is too long.");
    }
    Ok(name.to_owned())
}

impl NoteLabApp {
    /// Render slice: whether the inline title shows.
    pub(super) fn inline_title_on(&self) -> bool {
        self.notebook_settings.settings.editor.inline_title
    }
    pub(super) fn properties_shown(&self) -> PropertiesMode {
        properties_mode(
            &self
                .notebook_settings
                .settings
                .editor
                .properties_in_document,
        )
    }

    /// Each frame before the views: ⌘Z and ⇧⌘Z in the Read view undo and
    /// redo the note's last edit (a task box switched there, say).
    pub(super) fn render_keys(&mut self, ctx: &egui::Context) {
        // Only the Read view of a note: a canvas or the table keeps its own.
        if self.mode != Mode::Read
            || super::canvas_view::is_open(ctx)
            || super::table::is_open(ctx)
            || super::palette::is_open(ctx)
        {
            return;
        }
        let Some(id) = self.current.clone() else {
            return;
        };
        let editor = super::link_editor::editor_id(&id);
        // A visible text field keeps its own undo.
        let field = ctx
            .memory(|m| m.focused())
            .filter(|&f| f != editor && egui::text_edit::TextEditState::load(ctx, f).is_some());
        if field.is_some() {
            return;
        }
        let redo = ctx.input_mut(|i| {
            i.consume_key(
                egui::Modifiers::COMMAND | egui::Modifiers::SHIFT,
                egui::Key::Z,
            )
        });
        let undo =
            !redo && ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::Z));
        if undo || redo {
            self.read_undo(ctx, &id, redo);
        }
    }

    /// Undo (or redo) through the note's editor history, as the Write view
    /// would. False when there is nothing to undo.
    fn read_undo(&mut self, ctx: &egui::Context, id: &str, redo: bool) -> bool {
        use egui::text::{CCursor, CCursorRange};
        let editor = super::link_editor::editor_id(id);
        let Some(mut state) = egui::text_edit::TextEditState::load(ctx, editor) else {
            return false;
        };
        let Some(b) = self.buffers.get_mut(id) else {
            return false;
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
            return false;
        };
        b.text = text;
        if !b.conflict {
            b.error = None;
        }
        state.set_undoer(undoer);
        state.cursor.set_char_range(Some(range));
        state.store(ctx, editor);
        self.last_edit = Instant::now();
        self.editor_activity = self.editor_activity.wrapping_add(1);
        self.reader_cache = None;
        true
    }

    /// Each frame after the views: switch clicked task boxes, rename from
    /// the inline title, and the footnotes pane.
    pub(super) fn update_render(&mut self, ctx: &egui::Context) {
        let toggles: Vec<Toggle> = ctx
            .data_mut(|d| d.remove_temp(toggles_id()))
            .unwrap_or_default();
        for t in toggles {
            self.switch_task(ctx, t);
        }
        self.inline_rename(ctx);
        self.footnotes_pane(ctx);
    }

    fn switch_task(&mut self, ctx: &egui::Context, t: Toggle) {
        let changed = "This task changed since it was shown. Look again and retry.";
        if let Some(b) = self.buffers.get(&t.note) {
            let Some(next) = text::toggle_task(&b.text, t.offset, t.was) else {
                self.notice = Some(changed.into());
                return;
            };
            let at = b.text[..t.offset].chars().count() + 3;
            self.apply_edit(
                ctx,
                &t.note,
                super::format::Edit {
                    text: next,
                    selection: (at, at),
                },
            );
            return;
        }
        // An embedded note that is not open: a revision-checked save.
        let Some(note) = self
            .snapshot
            .as_ref()
            .and_then(|s| s.note(&t.note).ok())
            .cloned()
        else {
            return;
        };
        let Some(v) = self.vault.clone() else {
            return;
        };
        if self.busy.is_some() {
            self.notice = Some("Wait for the current operation to finish, then try again.".into());
            return;
        }
        let Some(next) = text::toggle_task(&note.text, t.offset, t.was) else {
            self.notice = Some(changed.into());
            return;
        };
        let (id, revision) = (note.id.clone(), note.revision.clone());
        self.job(ctx, "Saving", move || AppEvent::Saved {
            result: v.save_and_snapshot(&id, &revision, &next),
            id,
            cleanup: DraftCleanup::default(),
        });
    }

    /// The inline title: the note's file name, editable. Enter (or leaving
    /// the field) renames the note; Escape puts the name back.
    pub(super) fn inline_title(
        &mut self,
        ui: &mut egui::Ui,
        id: &str,
        size: f32,
    ) -> egui::Response {
        let path = self
            .buffers
            .get(id)
            .map(|b| b.path.clone())
            .unwrap_or_default();
        let name = path.rsplit('/').next().unwrap_or(&path);
        let stem = name
            .strip_suffix(".md")
            .or_else(|| name.strip_suffix(".MD"))
            .unwrap_or(name)
            .to_owned();
        let key = egui::Id::new(("render_inline_title", id));
        let mut draft: String = ui
            .ctx()
            .data(|d| d.get_temp::<(String, String)>(key))
            .filter(|(p, _)| *p == path)
            .map_or_else(|| stem.clone(), |(_, t)| t);
        let response = ui.add(
            egui::TextEdit::singleline(&mut draft)
                .font(egui::FontId::proportional(size))
                .text_color(ink())
                .frame(false)
                .hint_text("Untitled")
                .desired_width(ui.available_width().max(40.0))
                .char_limit(240),
        );
        response.widget_info(|| {
            egui::WidgetInfo::labeled(egui::WidgetType::TextEdit, true, "Note title")
        });
        // The field gives up focus on Escape itself: that is not a rename.
        let escape = (response.has_focus() || response.lost_focus())
            && ui.input(|i| i.key_pressed(egui::Key::Escape));
        if escape {
            ui.ctx().data_mut(|d| d.remove::<(String, String)>(key));
            response.surrender_focus();
            return response;
        }
        if response.lost_focus() {
            ui.ctx().data_mut(|d| d.remove::<(String, String)>(key));
            if draft.trim() != stem {
                match title_name(&draft) {
                    Ok(new) => {
                        let folder = path.rsplit_once('/').map(|(f, _)| f);
                        let target = match folder {
                            Some(f) => format!("{f}/{new}.md"),
                            None => format!("{new}.md"),
                        };
                        ui.ctx().data_mut(|d| {
                            d.insert_temp(
                                rename_id(),
                                PendingRename {
                                    note: id.to_owned(),
                                    target,
                                },
                            )
                        });
                    }
                    Err(why) => self.notice = Some(why.into()),
                }
            }
        } else if response.has_focus() {
            ui.ctx()
                .data_mut(|d| d.insert_temp(key, (path.clone(), draft)));
        }
        response
    }

    /// A rename asked for by the inline title: once writing is saved and
    /// nothing else is running, the guarded rename (links kept working).
    fn inline_rename(&mut self, ctx: &egui::Context) {
        let Some(pending) = ctx.data(|d| d.get_temp::<PendingRename>(rename_id())) else {
            return;
        };
        if self.busy.is_some() {
            return;
        }
        let Some(note) = self
            .snapshot
            .as_ref()
            .and_then(|s| s.note(&pending.note).ok())
            .cloned()
        else {
            ctx.data_mut(|d| d.remove::<PendingRename>(rename_id()));
            return;
        };
        if let Some(b) = self.buffers.get(&pending.note).filter(|b| b.dirty()) {
            if b.conflict || b.error.is_some() {
                ctx.data_mut(|d| d.remove::<PendingRename>(rename_id()));
                self.notice =
                    Some("Resolve this note's unsaved writing before renaming it.".into());
            } else {
                self.save(ctx, pending.note.clone());
            }
            return;
        }
        ctx.data_mut(|d| d.remove::<PendingRename>(rename_id()));
        if note.path == pending.target {
            return;
        }
        let Some(v) = self.vault.clone() else {
            return;
        };
        let (id, revision, target) = (note.id.clone(), note.revision.clone(), pending.target);
        self.job(ctx, "Renaming", move || {
            AppEvent::FileOp(super::file_ops::Outcome::Renamed {
                result: v.rename(&id, &revision, &target),
                id,
            })
        });
    }

    /// The status bar's counts: words and characters (of the selection,
    /// when there is one), backlinks and properties. Cached by the note's
    /// text, the selection and the graph.
    pub(super) fn status_counts(&mut self, ui: &mut egui::Ui) {
        let Some(id) = self.current.clone() else {
            return;
        };
        let Some(b) = self.buffers.get(&id) else {
            return;
        };
        let selection = (self.mode == Mode::Write)
            .then(|| {
                egui::text_edit::TextEditState::load(ui.ctx(), super::link_editor::editor_id(&id))
            })
            .flatten()
            .and_then(|s| s.cursor.char_range())
            .filter(|r| r.primary.index != r.secondary.index)
            .map(|r| (r.primary.index, r.secondary.index));
        let key = StatusKey {
            note: id.clone(),
            len: b.text.len(),
            hash: super::syntax::quick_hash(b.text.as_bytes()),
            selection,
            graph: self
                .snapshot
                .as_ref()
                .map_or(0, |s| Arc::as_ptr(s) as usize),
        };
        let cache = egui::Id::new("render_status_line");
        let line = match ui
            .ctx()
            .data(|d| d.get_temp::<(StatusKey, StatusLine)>(cache))
        {
            Some((k, line)) if k == key => line,
            _ => {
                // One count for the status bar and the Backlinks pane
                // (panes slice): distinct notes linking here.
                let backlinks = self
                    .snapshot
                    .as_ref()
                    .map_or(0, |s| super::nav::backlink_count(s, &id));
                let line = status_line(&b.text, selection, backlinks);
                ui.ctx()
                    .data_mut(|d| d.insert_temp(cache, (key, line.clone())));
                line
            }
        };
        let label = |ui: &mut egui::Ui, text: String| {
            ui.add_space(10.0);
            ui.label(RichText::new(text).size(11.5).color(muted()))
        };
        // Shell slice: word and character counts are an optional feature.
        let counts = super::shell_view::feature(ui.ctx(), "word_count");
        match line.selection.filter(|_| counts) {
            Some(sel) => {
                label(
                    ui,
                    format!(
                        "{} · {} selected",
                        plural(sel.words, "word", "words"),
                        plural(sel.chars, "character", "characters")
                    ),
                );
            }
            None if counts => {
                label(ui, plural(line.counts.words, "word", "words"));
                label(ui, plural(line.counts.chars, "character", "characters"));
            }
            None => {}
        }
        label(ui, plural(line.backlinks, "backlink", "backlinks"))
            .on_hover_text("Links to this note from other notes");
        if line.properties > 0 {
            label(ui, plural(line.properties, "property", "properties"));
        }
    }

    /// The document bar's path: each folder reveals itself in the file
    /// tree; the file name ends it. The path fits the room the bar leaves
    /// it: the folders nearest the note stay, the rest fold into "…".
    pub(super) fn breadcrumb(&mut self, ui: &mut egui::Ui, path: &str, dirty: bool) {
        // The view switch and the note's actions sit just to the right: a
        // long path must never paint over them.
        let clip = ui.clip_rect().intersect(ui.max_rect());
        ui.set_clip_rect(clip);
        let parts: Vec<&str> = path.split('/').collect();
        let (folders, name) = parts.split_at(parts.len().saturating_sub(1));
        let name = name.first().copied().unwrap_or(path);
        let mut reveal = None;
        ui.spacing_mut().item_spacing.x = 2.0;
        let shown = crumb_start(ui, folders, name);
        let mut crumb = |ui: &mut egui::Ui, text: &str, full: String| {
            let response = ui
                .add(
                    egui::Button::new(RichText::new(text).size(12.5).color(muted()))
                        .frame(false)
                        .small(),
                )
                .on_hover_text(format!("Show {full} in the file tree"));
            let label = format!("Reveal folder {full}");
            response
                .widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, &label));
            if response.clicked() {
                reveal = Some(full);
            }
            ui.label(RichText::new("›").size(12.5).color(muted()));
        };
        if shown > 0 {
            // The folded folders: "…" reveals the deepest of them.
            crumb(ui, "…", folders[..shown].join("/"));
        }
        for (i, folder) in folders.iter().enumerate().skip(shown) {
            crumb(ui, folder, folders[..=i].join("/"));
        }
        ui.add(egui::Label::new(RichText::new(name).size(12.5).color(muted())).truncate())
            .on_hover_text(if dirty {
                format!("{path}\nUnsaved writing")
            } else {
                path.to_owned()
            });
        if let Some(folder) = reveal {
            self.reveal_folder(ui.ctx(), &folder);
        }
    }

    /// Show a folder in the file tree: the sidebar, the notes list, the
    /// folder and those around it open.
    pub(super) fn reveal_folder(&mut self, ctx: &egui::Context, folder: &str) {
        super::palette::set_view_flag(ctx, super::palette::VIEW_HIDE_LEFT, false);
        super::tags_view::show(ctx, false);
        let mut open = Vec::new();
        let mut at = String::new();
        for part in folder.split('/').take(64) {
            if !at.is_empty() {
                at.push('/');
            }
            at.push_str(part);
            open.push(at.clone());
        }
        self.open_folders(ctx, open);
    }

    /// The document bar's ⋯ menu: the note's commands in one place.
    pub(super) fn note_actions_menu(&mut self, ui: &mut egui::Ui, id: &str) {
        let Some(path) = self.buffers.get(id).map(|b| b.path.clone()) else {
            return;
        };
        let item = super::files_view::Item {
            path: path.clone(),
            kind: crate::storage::EntryKind::Note,
        };
        let button = egui::Button::new(RichText::new("•••").size(10.0).color(muted()))
            .frame(false)
            .min_size(Vec2::new(28.0, 24.0));
        let mut chosen: Option<&'static str> = None;
        let response = egui::menu::menu_custom_button(ui, button, |ui| {
            ui.set_min_width(200.0);
            for (word, label) in [
                ("rename", "Rename…"),
                ("move", "Move to…"),
                ("bookmark", "Bookmark"),
                ("copy", "Copy path"),
                ("open", "Open in default app"),
                ("reveal", "Reveal in Finder"),
                ("history", "History…"),
                ("export", "Export as HTML…"),
                // PDF slice.
                ("pdf", "Export to PDF…"),
                ("delete", "Delete…"),
            ] {
                if word == "history" || word == "delete" {
                    ui.separator();
                }
                if ui.button(label).clicked() {
                    chosen = Some(word);
                    ui.close_menu();
                }
            }
        })
        .response;
        response.widget_info(|| {
            egui::WidgetInfo::labeled(egui::WidgetType::Button, true, "More note actions")
        });
        let _ = response.on_hover_text("More note actions");
        let ctx = ui.ctx().clone();
        use super::files_view::{push, Action as FileAction};
        match chosen {
            Some("rename") => push(&ctx, FileAction::Rename(item)),
            Some("move") => push(&ctx, FileAction::MoveTo(vec![item])),
            Some("bookmark") => push(&ctx, FileAction::Bookmark(item)),
            Some("copy") => push(&ctx, FileAction::CopyPath(path, false)),
            Some("open") => push(&ctx, FileAction::OpenDefault(path)),
            Some("reveal") => push(&ctx, FileAction::Reveal(path)),
            Some("history") => self.show_history(&ctx),
            Some("export") => self.export_note(&ctx, false),
            Some("pdf") => self.start_pdf(&ctx),
            Some("delete") => push(&ctx, FileAction::Delete(vec![item])),
            _ => {}
        }
    }

    /// Front matter as its YAML source (Properties in document: Source).
    pub(super) fn properties_source(&self, ui: &mut egui::Ui, id: &str) {
        let Some(b) = self.buffers.get(id) else {
            return;
        };
        let Some((yaml, _)) = crate::tags::front_matter(&b.text) else {
            return;
        };
        let source = format!(
            "---\n{}---",
            if yaml.ends_with('\n') || yaml.is_empty() {
                yaml.to_owned()
            } else {
                format!("{yaml}\n")
            }
        );
        egui::Frame::NONE
            .fill(nav())
            .corner_radius(6)
            .inner_margin(12)
            .show(ui, |ui| {
                ui.set_width(ui.available_width().max(1.0));
                let job = super::syntax::job(
                    &source,
                    super::syntax::Lang::Yaml,
                    egui::FontId::monospace(13.5),
                    ui.visuals().text_color(),
                );
                ui.add(egui::Label::new(job).wrap());
            });
        ui.add_space(12.0);
    }

    /// Palette entries of this slice.
    pub(super) fn render_entries(&self) -> Vec<super::palette::Entry> {
        vec![super::palette::Entry {
            command: super::palette::Command::Render(RenderAct::Footnotes),
            title: "Show footnotes".into(),
            shortcut: "",
            unavailable: self.current.is_none().then_some("Open a note first"),
        }]
    }
    pub(super) fn run_render(&mut self, ctx: &egui::Context, act: RenderAct) {
        match act {
            RenderAct::Footnotes => ctx.data_mut(|d| d.insert_temp(pane_id(), true)),
        }
    }

    /// "Show footnotes": the note's footnotes; a click jumps to one.
    fn footnotes_pane(&mut self, ctx: &egui::Context) {
        if !ctx.data(|d| d.get_temp::<bool>(pane_id())).unwrap_or(false) {
            return;
        }
        let Some(id) = self.current.clone() else {
            ctx.data_mut(|d| d.remove::<bool>(pane_id()));
            return;
        };
        let Some(text) = self.buffers.get(&id).map(|b| b.text.clone()) else {
            return;
        };
        let cache = egui::Id::new(("render_footnotes", &id));
        let hash = super::syntax::quick_hash(text.as_bytes());
        type Notes = Arc<Vec<(String, String, usize)>>;
        let notes: Notes = match ctx.data(|d| d.get_temp::<(u64, Notes)>(cache)) {
            Some((h, n)) if h == hash => n,
            _ => {
                let n = Arc::new(super::reader::footnotes(&super::reader::read_blocks(&text)));
                ctx.data_mut(|d| d.insert_temp(cache, (hash, n.clone())));
                n
            }
        };
        let mut open = true;
        let mut jump = None;
        chrome::dialog(
            ctx,
            "render_footnotes_window",
            "Footnotes",
            380.0,
            chrome::Place::Top(64.0),
            Some(&mut open),
            |ui| {
                if notes.is_empty() {
                    chrome::note(ui, "This note has no footnotes.");
                    return;
                }
                egui::ScrollArea::vertical()
                    .max_height(360.0)
                    .show(ui, |ui| {
                        for (label, text, block) in notes.iter() {
                            let row = ui.add(
                                egui::Button::new(
                                    RichText::new(format!("{label}.  {text}"))
                                        .size(13.0)
                                        .color(ink()),
                                )
                                .frame(false)
                                .wrap(),
                            );
                            let name = format!("Footnote {label}");
                            row.widget_info(|| {
                                egui::WidgetInfo::labeled(egui::WidgetType::Button, true, &name)
                            });
                            if row.clicked() {
                                jump = Some(*block);
                            }
                        }
                    });
            },
        );
        if !open {
            ctx.data_mut(|d| d.remove::<bool>(pane_id()));
        }
        if let Some(block) = jump {
            self.mode = Mode::Read;
            ctx.data_mut(|d| {
                d.insert_temp(
                    jump_id(),
                    FootnoteJump {
                        note: id.clone(),
                        block,
                    },
                )
            });
        }
    }

    /// `![[Board.canvas]]`: a small read-only preview of the board; its
    /// name opens it.
    pub(super) fn canvas_embed(&mut self, ui: &mut egui::Ui, link: &super::reader::ReadLink) {
        let ctx = ui.ctx().clone();
        let target = crate::graph::decode_destination(&link.destination).unwrap_or_default();
        let target = target
            .split(['#', '|'])
            .next()
            .unwrap_or("")
            .trim()
            .to_owned();
        let list = self.canvas_list(&ctx);
        let lower = target.to_lowercase();
        let path = list
            .iter()
            .find(|p| p.to_lowercase() == lower)
            .or_else(|| {
                list.iter()
                    .find(|p| p.to_lowercase().ends_with(&format!("/{lower}")))
            })
            .cloned();
        let now = ctx.input(|i| i.time);
        let board = path.as_ref().and_then(|p| {
            let key = egui::Id::new(("render_canvas_embed", p));
            type Cached = (f64, Option<Arc<crate::canvas::Canvas>>);
            let cached = ctx.data(|d| d.get_temp::<Cached>(key));
            match cached {
                Some((at, c)) if now - at < 3.0 => c,
                cached => {
                    let c = match self.vault.as_ref().map(|v| v.read_canvas(p)) {
                        Some(Ok((c, _))) => Some(Arc::new(c)),
                        // Held by this app's own work: keep what was read.
                        Some(Err(crate::Error::Busy)) => cached.and_then(|(_, c)| c),
                        _ => None,
                    };
                    ctx.data_mut(|d| d.insert_temp(key, (now, c.clone())));
                    c
                }
            }
        });
        let mut open = false;
        egui::Frame::NONE
            .fill(theme::surface())
            .stroke(egui::Stroke::new(1.0, theme::rule()))
            .corner_radius(8)
            .inner_margin(egui::Margin::symmetric(14, 10))
            .show(ui, |ui| {
                ui.set_width(ui.available_width().max(1.0));
                ui.horizontal(|ui| {
                    let title = ui.link(RichText::new(&target).size(15.0).strong().color(blue()));
                    if title.clicked() && path.is_some() {
                        open = true;
                    }
                    let detail = match &board {
                        Some(b) => format!(
                            "Canvas · {} cards · {} connections",
                            b.nodes.len(),
                            b.edges.len()
                        ),
                        None => "Canvas not found in this notebook".to_owned(),
                    };
                    ui.label(RichText::new(detail).size(11.5).color(muted()));
                });
                if let Some(b) = &board {
                    ui.add_space(6.0);
                    let width = ui.available_width().max(60.0);
                    let (rect, response) =
                        ui.allocate_exact_size(Vec2::new(width, 220.0), egui::Sense::click());
                    let label = format!("Canvas preview of {target}");
                    response.widget_info(|| {
                        egui::WidgetInfo::labeled(egui::WidgetType::Image, true, &label)
                    });
                    if ui.is_rect_visible(rect) {
                        let painter = ui.painter_at(rect);
                        painter.rect_filled(rect, 6, theme::canvas());
                        media::canvas_preview(&painter, b, rect);
                    }
                    if response.double_clicked() {
                        open = true;
                    }
                }
            });
        ui.add_space(12.0);
        if let (true, Some(p)) = (open, path) {
            self.open_canvas(&ctx, &p);
        }
    }
}

/// The first folder the breadcrumb shows by name: the folders nearest the
/// note that fit beside a readable start of its file name (at most 12).
/// Folders before it fold into one "…". Widths are measured generously,
/// and the bar clips the path as well, so it can never run under the
/// controls beside it.
pub(super) fn crumb_start(ui: &egui::Ui, folders: &[&str], name: &str) -> usize {
    let font = egui::FontId::proportional(12.5);
    let width = |text: &str| {
        ui.fonts(|f| {
            f.layout_no_wrap(text.to_owned(), font.clone(), egui::Color32::PLACEHOLDER)
                .size()
                .x
        })
    };
    let gap = ui.spacing().item_spacing.x;
    let pad = 2.0 * ui.spacing().button_padding.x;
    let separator = width("›") + gap;
    // One folder: its button, a gap, then the separator after it.
    let crumb = |text: &str| width(text) + pad + gap + separator;
    let mut room = ui.available_width() - (width(name).min(120.0) + gap);
    let mut start = folders.len();
    while start > 0 && folders.len() - start < 12 {
        let next = crumb(folders[start - 1]);
        // Any folder still hidden needs the "…" in front.
        let fold = if start > 1 { crumb("…") } else { 0.0 };
        if next + fold > room {
            break;
        }
        room -= next;
        start -= 1;
    }
    start
}

/// Whether an embed names a canvas board.
pub(super) fn is_canvas(destination: &str) -> bool {
    crate::graph::decode_destination(destination)
        .unwrap_or_default()
        .split(['#', '|'])
        .next()
        .unwrap_or("")
        .trim()
        .to_lowercase()
        .ends_with(".canvas")
}

/// Whether the reader's first heading only repeats the file name (the
/// inline title shows it already).
pub(super) fn title_repeats_name(block: &super::reader::ReadBlock, path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path);
    let stem = name.strip_suffix(".md").unwrap_or(name);
    super::reader::heading_text(block).is_some_and(|t| t.trim().eq_ignore_ascii_case(stem.trim()))
}
