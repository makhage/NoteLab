//! The Write view's menu (editing slice): right-click, Ctrl-click, ⇧F10 or
//! the palette's "Show the editor menu at the caret".
//!
//! From the top: spelling suggestions when the word is misspelled; what is
//! under the pointer (a link, a tag, an embedded picture or file, a
//! footnote reference); the clipboard; Format, Paragraph and Insert
//! submenus; the table operations inside a table; and, on macOS, "Look up"
//! in the system dictionary. What is under the pointer is read once, when
//! the menu opens; every change is one undoable edit.
use super::editing::{clipboard_text, selection};
use super::format::{Edit, Format};
use super::table_edit::{self, TableOp};
use super::*;
use std::ops::Range;

/// What the menu was opened on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Spot {
    /// A link to a note or a web page (also `![[note]]` embeds).
    Link {
        destination: String,
        wiki: bool,
        span: Range<usize>,
    },
    /// An embedded picture or attached file.
    Picture {
        destination: String,
        span: Range<usize>,
    },
    Tag(String),
    /// A footnote reference `[^label]`.
    Footnote {
        label: String,
        span: Range<usize>,
    },
    Nothing,
}

/// The footnote reference holding byte `at`.
fn footnote_at(text: &str, at: usize) -> Option<(String, Range<usize>)> {
    let start = text[..at].rfind('\n').map_or(0, |i| i + 1);
    let end = text[at..].find('\n').map_or(text.len(), |i| at + i);
    let line = &text[start..end];
    let offset = at - start;
    for (i, _) in line.match_indices("[^") {
        if i > offset {
            break;
        }
        let Some(close) = line[i + 2..].find(']') else {
            continue;
        };
        let stop = i + 2 + close + 1;
        let label = &line[i + 2..i + 2 + close];
        let definition = i == 0 && line[stop..].starts_with(':');
        if offset < stop
            && !definition
            && !label.is_empty()
            && !label.contains(|c: char| c.is_whitespace() || c == '[' || c == '^')
        {
            return Some((label.to_owned(), start + i..start + stop));
        }
    }
    None
}

/// The `#tag` holding byte `at`, outside inline code.
fn tag_at(text: &str, at: usize) -> Option<String> {
    let is_tag = |c: char| c.is_alphanumeric() || matches!(c, '_' | '-' | '/');
    let at = if text[at..].starts_with('#') {
        at + 1
    } else {
        at
    };
    let start = text[..at]
        .char_indices()
        .rev()
        .take_while(|(_, c)| is_tag(*c))
        .last()
        .map_or(at, |(i, _)| i);
    let end = text[at..]
        .char_indices()
        .find(|(_, c)| !is_tag(*c))
        .map_or(text.len(), |(i, _)| at + i);
    let hash = start.checked_sub(1)?;
    if text.as_bytes()[hash] != b'#' {
        return None;
    }
    let before = text[..hash].chars().next_back();
    if !before.is_none_or(|c| c.is_whitespace() || "([{,;:'\"".contains(c)) {
        return None;
    }
    let tag = text[start..end].trim_end_matches(['/', '-']);
    let line = &text[text[..hash].rfind('\n').map_or(0, |i| i + 1)..hash];
    let first = tag.chars().next()?;
    (!(first.is_ascii_digit() && tag.chars().all(|c| c.is_ascii_digit()))
        && line.matches('`').count() % 2 == 0)
        .then(|| tag.to_owned())
}

/// What is at byte `at` of the note.
pub(super) fn spot_at(text: &str, at: usize) -> Spot {
    use pulldown_cmark::{Event, LinkType, Options, Parser, Tag};
    let at = at.min(text.len());
    if let Some((label, span)) = footnote_at(text, at) {
        return Spot::Footnote { label, span };
    }
    for (event, span) in Parser::new_ext(text, Options::ENABLE_WIKILINKS).into_offset_iter() {
        if span.start > at {
            break;
        }
        let (image, link_type, dest) = match event {
            Event::Start(Tag::Link {
                link_type,
                dest_url,
                ..
            }) => (false, link_type, dest_url),
            Event::Start(Tag::Image {
                link_type,
                dest_url,
                ..
            }) => (true, link_type, dest_url),
            _ => continue,
        };
        // A wikilink's span can stop before its last `]`.
        let end = span.end + usize::from(text[span.end..].starts_with(']'));
        if !(span.start <= at && at < end) {
            continue;
        }
        let wiki = matches!(link_type, LinkType::WikiLink { .. });
        let destination = crate::graph::link_destination(link_type, &dest).to_owned();
        let span = span.start..end;
        return if image && super::images::is_embedded_file(&destination) {
            Spot::Picture { destination, span }
        } else {
            Spot::Link {
                destination,
                wiki,
                span,
            }
        };
    }
    match tag_at(text, at) {
        Some(tag) => Spot::Tag(tag),
        None => Spot::Nothing,
    }
}

/// Where a footnote's definition text starts (bytes), if it has one.
pub(super) fn footnote_definition(text: &str, label: &str) -> Option<usize> {
    let mark = format!("[^{label}]:");
    let mut at = 0;
    for line in text.split_inclusive('\n') {
        if line.starts_with(&mark) {
            let rest = &line[mark.len()..];
            return Some(at + mark.len() + (rest.len() - rest.trim_start_matches(' ').len()));
        }
        at += line.len();
    }
    None
}

/// The note without the footnote reference at `reference` and without its
/// definition (the `[^label]:` line and its indented continuation lines).
pub(super) fn delete_footnote(text: &str, label: &str, reference: Range<usize>) -> Edit {
    let mut cuts = vec![reference.clone()];
    if let Some(content) = footnote_definition(text, label) {
        let start = text[..content].rfind('\n').map_or(0, |i| i + 1);
        let mut end = text[content..]
            .find('\n')
            .map_or(text.len(), |i| content + i + 1);
        // Indented lines continue the definition.
        while end < text.len() {
            let next = &text[end..];
            let line = &next[..next.find('\n').map_or(next.len(), |i| i + 1)];
            if line.starts_with([' ', '\t']) && !line.trim().is_empty() {
                end += line.len();
            } else {
                break;
            }
        }
        if !(start < reference.end && reference.start < end) {
            cuts.push(start..end);
        }
    }
    cuts.sort_by_key(|r| r.start);
    let mut out = String::with_capacity(text.len());
    let mut last = 0;
    for r in &cuts {
        out.push_str(&text[last..r.start]);
        last = r.end;
    }
    out.push_str(&text[last..]);
    // The caret stays where the reference was.
    let removed_before: usize = cuts
        .iter()
        .filter(|r| r.end <= reference.start)
        .map(|r| text[r.clone()].chars().count())
        .sum();
    let caret = text[..reference.start].chars().count() - removed_before;
    Edit {
        text: out,
        selection: (caret, caret),
    }
}

/// What the menu shows, read when it opens.
#[derive(Clone, Debug)]
struct Info {
    note: String,
    /// The spot where the menu opened (bytes) and its screen position.
    at: usize,
    pos: egui::Pos2,
    spot: Spot,
    /// A misspelled word: (line start, line, range in the line, guesses).
    spelling: Option<(usize, String, Range<usize>, Vec<String>)>,
    table: bool,
    selected: bool,
    /// The word or selection to look up.
    look_up: Option<String>,
}

fn info_key(id: &str) -> egui::Id {
    egui::Id::new(("editor_menu_info", id))
}
/// egui keeps the open context menu here (`egui::menu`, 0.31).
fn context_menu_id() -> egui::Id {
    egui::Id::new("__egui::context_menu")
}

#[derive(Clone, Debug)]
enum Act {
    Correct(String),
    Learn,
    Cut,
    Copy,
    Paste,
    PastePlain,
    SelectAll,
    Format(Format),
    Embed,
    Table(TableOp),
    Open(How),
    EditLink,
    CopyText(String),
    SearchTag(String),
    RemoveSpan(Range<usize>),
    FootnoteGo(String),
    FootnoteDelete(String, Range<usize>),
    LookUp(String),
}
#[derive(Clone, Copy, Debug)]
enum How {
    Here,
    Tab,
    Split,
}

/// The word around byte `at`, for "Look up".
fn word_around(text: &str, at: usize) -> Option<String> {
    let is_word = |c: char| c.is_alphanumeric() || c == '\'' || c == '-';
    let start = text[..at]
        .char_indices()
        .rev()
        .take_while(|(_, c)| is_word(*c))
        .last()
        .map_or(at, |(i, _)| i);
    let end = text[at..]
        .char_indices()
        .find(|(_, c)| !is_word(*c))
        .map_or(text.len(), |(i, _)| at + i);
    let word = text[start..end].trim_matches(['\'', '-']);
    (!word.is_empty() && word.chars().any(char::is_alphabetic)).then(|| word.to_owned())
}

impl NoteLabApp {
    fn menu_info(
        &self,
        id: &str,
        at: usize,
        pos: egui::Pos2,
        spelling: bool,
        sel: Option<(usize, usize)>,
    ) -> Option<Info> {
        let text = &self.buffers.get(id)?.text;
        let at = at.min(text.len());
        let spell = spelling
            .then(|| super::spell::word_at(text, at))
            .flatten()
            .map(|(start, line, range)| {
                let guesses = super::spell::guesses(&line, range.clone());
                (start, line, range, guesses)
            });
        let selected_text = sel.filter(|(a, z)| a != z).map(|(a, z)| {
            let b = |c: usize| text.char_indices().nth(c).map_or(text.len(), |(b, _)| b);
            text[b(a.min(z))..b(a.max(z))].to_owned()
        });
        let look_up = selected_text
            .clone()
            .filter(|s| s.chars().count() <= 80 && !s.contains('\n'))
            .or_else(|| word_around(text, at));
        Some(Info {
            note: id.to_owned(),
            at,
            pos,
            spot: spot_at(text, at),
            spelling: spell,
            table: table_edit::find(text, at).is_some(),
            selected: selected_text.is_some(),
            look_up,
        })
    }

    /// The menu itself (called every frame from `editing_after`). `request`:
    /// open it now, at a point or (`None`) at the caret.
    pub(super) fn editor_menu(
        &mut self,
        ui: &egui::Ui,
        id: &str,
        out: &egui::text_edit::TextEditOutput,
        spelling: bool,
        request: Option<Option<egui::Pos2>>,
    ) {
        let ctx = ui.ctx().clone();
        let text_byte = |pos: egui::Pos2| {
            let cursor = out.galley.cursor_from_pos(pos - out.galley_pos);
            let text = out.galley.job.text.as_str();
            text.char_indices()
                .nth(cursor.ccursor.index)
                .map_or(text.len(), |(b, _)| b)
        };
        let sel = out
            .state
            .cursor
            .char_range()
            .map(|r| (r.secondary.index, r.primary.index));
        let opening = if out.response.secondary_clicked() {
            ctx.input(|i| i.pointer.interact_pos())
                .map(|p| (text_byte(p), p, false))
        } else {
            request.map(|pointer| match pointer {
                Some(p) => (text_byte(p), p, true),
                None => {
                    let caret = sel.map_or(0, |(_, p)| p);
                    let rect = out
                        .galley
                        .pos_from_ccursor(egui::text::CCursor::new(caret))
                        .translate(out.galley_pos.to_vec2());
                    let text = out.galley.job.text.as_str();
                    let byte = text
                        .char_indices()
                        .nth(caret)
                        .map_or(text.len(), |(b, _)| b);
                    (byte, rect.left_bottom() + Vec2::new(0.0, 2.0), true)
                }
            })
        };
        if let Some((at, pos, open_now)) = opening {
            let info = self.menu_info(id, at, pos, spelling, sel);
            ctx.data_mut(|d| d.insert_temp(info_key(id), info));
            if open_now {
                let mut bar = egui::menu::BarState::load(&ctx, context_menu_id());
                **bar = Some(egui::menu::MenuRoot::new(pos, out.response.id));
                bar.store(&ctx, context_menu_id());
                ctx.memory_mut(|m| m.request_focus(out.response.id));
            }
        }
        let info: Option<Info> = ctx
            .data(|d| d.get_temp::<Option<Info>>(info_key(id)))
            .flatten()
            .filter(|i| i.note == id);
        let mut act: Option<Act> = None;
        out.response.context_menu(|ui| {
            let Some(info) = &info else {
                ui.label("Right-click again");
                return;
            };
            menu_contents(ui, info, &mut act);
        });
        if let (Some(act), Some(info)) = (act, info) {
            self.menu_act(&ctx, id, &info, act);
        }
    }

    fn menu_act(&mut self, ctx: &egui::Context, id: &str, info: &Info, act: Act) {
        let Some(text) = self.buffers.get(id).map(|b| b.text.clone()) else {
            return;
        };
        let chars = |b: usize| text[..b.min(text.len())].chars().count();
        match act {
            Act::Correct(word) => {
                if let Some((start, _, range, _)) = &info.spelling {
                    let (from, to) = (start + range.start, start + range.end);
                    if to <= text.len() {
                        let mut next = text.clone();
                        next.replace_range(from..to, &word);
                        let caret = chars(from) + word.chars().count();
                        self.apply_edit(
                            ctx,
                            id,
                            Edit {
                                text: next,
                                selection: (caret, caret),
                            },
                        );
                    }
                }
            }
            Act::Learn => {
                if let Some((_, line, range, _)) = &info.spelling {
                    let word = line[range.clone()].to_owned();
                    super::spell::learn(&word);
                    super::spell::forget(line);
                    self.reader_cache = None;
                    let mut next = self.notebook_settings.settings.clone();
                    let words = &mut next.editor.learned_words;
                    if !words.contains(&word) && words.len() < crate::settings::MAX_LEARNED {
                        words.push(word);
                        words.sort_by_key(|w| w.to_lowercase());
                        self.change_settings(ctx, next);
                    }
                }
            }
            Act::Cut | Act::Copy => {
                if let Some((a, z)) = selection(ctx, id).filter(|(a, z)| a != z) {
                    let b = |c: usize| text.char_indices().nth(c).map_or(text.len(), |(b, _)| b);
                    ctx.copy_text(text[b(a.min(z))..b(a.max(z))].to_owned());
                    if matches!(act, Act::Cut) {
                        self.replace_selection(ctx, id, "");
                    }
                }
            }
            Act::Paste => {
                let html = self.notebook_settings.settings.editor.paste_html;
                if let Some(pasted) = super::editing::paste_text_for_menu(ctx, html) {
                    self.replace_selection(ctx, id, &pasted);
                }
            }
            Act::PastePlain => {
                if let Some(pasted) = clipboard_text(ctx) {
                    self.replace_selection(ctx, id, &pasted);
                }
            }
            Act::SelectAll => {
                let n = text.chars().count();
                self.apply_edit(
                    ctx,
                    id,
                    Edit {
                        text,
                        selection: (0, n),
                    },
                );
            }
            Act::Format(format) => {
                self.apply_format(ctx, id, format);
            }
            Act::Embed => self.run_link_command(ctx, super::links_view::LinkCommand::InsertEmbed),
            Act::Table(op) => self.table_op(ctx, id, op),
            Act::Open(how) => {
                if let Spot::Link {
                    destination, wiki, ..
                } = &info.spot
                {
                    self.open_link_from_menu(ctx, id, destination, *wiki, how);
                }
            }
            Act::EditLink => {
                if let Spot::Link {
                    destination, span, ..
                } = &info.spot
                {
                    if span.end <= text.len() {
                        let inside = &text[span.clone()];
                        let range = inside
                            .rfind(destination.as_str())
                            .filter(|_| !destination.is_empty())
                            .map_or(span.clone(), |i| {
                                span.start + i..span.start + i + destination.len()
                            });
                        self.apply_edit(
                            ctx,
                            id,
                            Edit {
                                selection: (chars(range.start), chars(range.end)),
                                text,
                            },
                        );
                    }
                }
            }
            Act::CopyText(value) => {
                ctx.copy_text(value);
                self.notice = Some("Copied.".into());
            }
            Act::SearchTag(tag) => {
                super::search::request(ctx, super::search::tag_query(&tag));
            }
            Act::RemoveSpan(span) => {
                if span.end <= text.len() {
                    let mut next = text.clone();
                    next.replace_range(span.clone(), "");
                    let caret = chars(span.start);
                    self.apply_edit(
                        ctx,
                        id,
                        Edit {
                            text: next,
                            selection: (caret, caret),
                        },
                    );
                }
            }
            Act::FootnoteGo(label) => match footnote_definition(&text, &label) {
                Some(at) => {
                    let caret = chars(at);
                    self.apply_edit(
                        ctx,
                        id,
                        Edit {
                            text,
                            selection: (caret, caret),
                        },
                    );
                    ctx.data_mut(|d| d.insert_temp(egui::Id::new("editing_reveal"), true));
                }
                None => self.notice = Some(format!("Footnote [^{label}] has no definition yet.")),
            },
            Act::FootnoteDelete(label, span) => {
                if span.end <= text.len() {
                    let edit = delete_footnote(&text, &label, span);
                    self.apply_edit(ctx, id, edit);
                }
            }
            Act::LookUp(word) => {
                if !look_up(ctx, &word, info.pos) {
                    self.notice = Some("Look up is available in the app window on macOS.".into());
                }
            }
        }
    }

    /// Follow a link from the menu: here, in a new tab or to the right.
    fn open_link_from_menu(
        &mut self,
        ctx: &egui::Context,
        id: &str,
        destination: &str,
        wiki: bool,
        how: How,
    ) {
        use super::links_view::Open;
        match how {
            How::Here => self.follow_destination(ctx, id, destination, wiki, Open::Here),
            How::Split => self.follow_destination(ctx, id, destination, wiki, Open::Split),
            How::Tab => {
                let link = super::reader::ReadLink {
                    destination: destination.to_owned(),
                    wiki,
                };
                if link.is_external() {
                    ctx.open_url(egui::OpenUrl::new_tab(destination));
                    return;
                }
                match self.resolve_link(id, destination, wiki) {
                    Some(target) => self.open_in_new_tab(ctx, &target),
                    // Unresolved or ambiguous: the usual explanation or offer.
                    None => self.follow_destination(ctx, id, destination, wiki, Open::Here),
                }
            }
        }
    }

    /// The one note a link from `source` names, as following it would.
    fn resolve_link(&self, source: &str, destination: &str, wiki: bool) -> Option<String> {
        let snapshot = self.snapshot.as_ref()?;
        let decoded = crate::graph::decode_destination(destination)?;
        let target = decoded.split('#').next().unwrap_or_default();
        if !wiki && !target.is_empty() && !target.to_lowercase().ends_with(".md") {
            return None;
        }
        let found =
            crate::linking::link_candidates(snapshot, source, &target.replace('%', "%25"), wiki)
                .ok()?;
        match found.as_slice() {
            [note] => Some(note.id.clone()),
            _ => None,
        }
    }
}

fn item(ui: &mut egui::Ui, label: &str, act: Act, out: &mut Option<Act>) {
    if ui.button(label).clicked() {
        *out = Some(act);
        ui.close_menu();
    }
}

fn menu_contents(ui: &mut egui::Ui, info: &Info, act: &mut Option<Act>) {
    ui.set_min_width(210.0);
    if let Some((_, line, range, guesses)) = &info.spelling {
        ui.label(RichText::new(format!("“{}”", &line[range.clone()])).strong());
        if guesses.is_empty() {
            ui.label("No suggestions");
        }
        for guess in guesses {
            item(ui, guess, Act::Correct(guess.clone()), act);
        }
        item(ui, "Learn spelling", Act::Learn, act);
        ui.separator();
    }
    match &info.spot {
        Spot::Link {
            destination, span, ..
        } => {
            item(ui, "Open link", Act::Open(How::Here), act);
            item(ui, "Open in new tab", Act::Open(How::Tab), act);
            item(ui, "Open to the right", Act::Open(How::Split), act);
            item(ui, "Edit link", Act::EditLink, act);
            item(ui, "Copy URL", Act::CopyText(destination.clone()), act);
            let _ = span;
            ui.separator();
        }
        Spot::Picture { destination, span } => {
            item(ui, "Remove embed", Act::RemoveSpan(span.clone()), act);
            item(ui, "Copy path", Act::CopyText(destination.clone()), act);
            ui.separator();
        }
        Spot::Tag(tag) => {
            item(
                ui,
                &format!("Search for #{tag}"),
                Act::SearchTag(tag.clone()),
                act,
            );
            ui.separator();
        }
        Spot::Footnote { label, span } => {
            item(
                ui,
                "Go to footnote definition",
                Act::FootnoteGo(label.clone()),
                act,
            );
            item(
                ui,
                "Delete footnote and its definition",
                Act::FootnoteDelete(label.clone(), span.clone()),
                act,
            );
            ui.separator();
        }
        Spot::Nothing => {}
    }
    ui.add_enabled_ui(info.selected, |ui| {
        item(ui, "Cut", Act::Cut, act);
        item(ui, "Copy", Act::Copy, act);
    });
    item(ui, "Paste", Act::Paste, act);
    item(ui, "Paste as plain text", Act::PastePlain, act);
    item(ui, "Select all", Act::SelectAll, act);
    ui.separator();
    use Format as F;
    ui.menu_button("Format", |ui| {
        for (label, f) in [
            ("Bold", F::Bold),
            ("Italic", F::Italic),
            ("Strikethrough", F::Strike),
            ("Highlight", F::Highlight),
            ("Code", F::Code),
            ("Math", F::InlineMath),
            ("Comment", F::Comment),
        ] {
            item(ui, label, Act::Format(f), act);
        }
        ui.menu_button("Highlight colour", |ui| {
            for color in super::highlight::COLORS {
                item(ui, color.title(), Act::Format(F::Mark(color)), act);
            }
        });
        ui.separator();
        item(ui, "Clear formatting", Act::Format(F::ClearFormatting), act);
    });
    ui.menu_button("Paragraph", |ui| {
        item(ui, "Bullet list", Act::Format(F::Bullet), act);
        item(ui, "Numbered list", Act::Format(F::Numbered), act);
        item(ui, "Task list", Act::Format(F::Checklist), act);
        ui.separator();
        for level in 1..=6u8 {
            item(
                ui,
                &format!("Heading {level}"),
                Act::Format(F::Heading(level)),
                act,
            );
        }
        item(ui, "Body", Act::Format(F::Heading(0)), act);
        ui.separator();
        item(ui, "Quote", Act::Format(F::Quote), act);
    });
    ui.menu_button("Insert", |ui| {
        item(ui, "Link", Act::Format(F::Link), act);
        item(ui, "Embed", Act::Embed, act);
        item(ui, "Footnote", Act::Format(F::Footnote), act);
        item(ui, "Table", Act::Format(F::Table), act);
        item(ui, "Callout", Act::Format(F::Callout), act);
        item(ui, "Code block", Act::Format(F::CodeBlock), act);
        item(ui, "Math block", Act::Format(F::MathBlock), act);
        item(ui, "Horizontal rule", Act::Format(F::Rule), act);
    });
    if info.table {
        ui.menu_button("Table", |ui| {
            for (op, title) in table_edit::OPS {
                item(ui, title, Act::Table(op), act);
            }
        });
    }
    if cfg!(target_os = "macos") {
        if let Some(word) = &info.look_up {
            ui.separator();
            let shown: String = word.chars().take(24).collect();
            item(
                ui,
                &format!("Look up “{shown}”"),
                Act::LookUp(word.clone()),
                act,
            );
        }
    }
    let _ = info.at;
}

/// Show the system dictionary's definition of `word` near `pos` (macOS,
/// through `NSView showDefinitionForAttributedString:atPoint:`).
#[cfg(all(target_os = "macos", not(test)))]
fn look_up(ctx: &egui::Context, word: &str, pos: egui::Pos2) -> bool {
    use objc2::MainThreadMarker;
    use objc2_app_kit::NSApplication;
    use objc2_foundation::{NSAttributedString, NSPoint, NSString};
    let Some(main) = MainThreadMarker::new() else {
        return false;
    };
    let app = NSApplication::sharedApplication(main);
    let Some(window) = app.keyWindow().or_else(|| app.mainWindow()) else {
        return false;
    };
    let Some(view) = window.contentView() else {
        return false;
    };
    let zoom = f64::from(ctx.zoom_factor());
    let (x, y) = (f64::from(pos.x) * zoom, f64::from(pos.y) * zoom);
    let y = if view.isFlipped() {
        y
    } else {
        view.frame().size.height - y
    };
    let text = NSAttributedString::from_nsstring(&NSString::from_str(word));
    view.showDefinitionForAttributedString_atPoint(Some(&text), NSPoint::new(x, y));
    true
}
#[cfg(not(all(target_os = "macos", not(test))))]
fn look_up(_ctx: &egui::Context, _word: &str, _pos: egui::Pos2) -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_spot_under_the_pointer_is_found() {
        let text = "See [[Other note]] and [site](https://x.org) with #idea/sub, ![[cat.png]] and ![[Embedded]] and a note[^1].\n\n[^1]: The note.\n";
        let at = |s: &str| text.find(s).unwrap() + 1;
        assert_eq!(
            spot_at(text, at("Other")),
            Spot::Link {
                destination: "Other note".into(),
                wiki: true,
                span: text.find("[[Other").unwrap()..text.find(" and [site").unwrap(),
            }
        );
        match spot_at(text, at("site")) {
            Spot::Link {
                destination, wiki, ..
            } => {
                assert_eq!(destination, "https://x.org");
                assert!(!wiki);
            }
            other => panic!("{other:?}"),
        }
        assert_eq!(spot_at(text, at("idea")), Spot::Tag("idea/sub".into()));
        assert_eq!(
            spot_at(text, text.find("#idea").unwrap()),
            Spot::Tag("idea/sub".into())
        );
        match spot_at(text, at("cat.png")) {
            Spot::Picture { destination, span } => {
                assert_eq!(destination, "cat.png");
                assert_eq!(&text[span], "![[cat.png]]");
            }
            other => panic!("{other:?}"),
        }
        assert!(matches!(
            spot_at(text, at("Embedded")),
            Spot::Link { wiki: true, .. }
        ));
        assert_eq!(
            spot_at(text, text.find("[^1]").unwrap() + 2),
            Spot::Footnote {
                label: "1".into(),
                span: text.find("[^1]").unwrap()..text.find("[^1]").unwrap() + 4,
            }
        );
        // The definition itself is not a reference.
        assert_eq!(
            spot_at(text, text.find("[^1]:").unwrap() + 1),
            Spot::Nothing
        );
        assert_eq!(spot_at(text, 1), Spot::Nothing);
        // Not a tag: inside code, a heading mark, digits only.
        assert_eq!(spot_at("`#code`", 2), Spot::Nothing);
        assert_eq!(spot_at("# Heading", 3), Spot::Nothing);
        assert_eq!(spot_at("issue #123", 8), Spot::Nothing);
    }

    #[test]
    fn footnotes_are_found_and_deleted_with_their_definitions() {
        let text = "One[^a] two[^b].\n\n[^a]: First\n    more of it\n[^b]: Second\n";
        assert_eq!(
            &text[footnote_definition(text, "a").unwrap()..][..5],
            "First"
        );
        assert_eq!(footnote_definition(text, "zz"), None);
        let r = text.find("[^a]").unwrap();
        let e = delete_footnote(text, "a", r..r + 4);
        assert_eq!(e.text, "One two[^b].\n\n[^b]: Second\n");
        assert_eq!(e.selection, (3, 3));
        let r = text.find("[^b]").unwrap();
        let e = delete_footnote(text, "b", r..r + 4);
        assert_eq!(e.text, "One[^a] two.\n\n[^a]: First\n    more of it\n");
        // No definition: only the reference goes.
        let e = delete_footnote("x[^q]y", "q", 1..5);
        assert_eq!(e.text, "xy");
    }

    #[test]
    fn look_up_takes_the_word_around_the_caret() {
        assert_eq!(word_around("say hello there", 6).as_deref(), Some("hello"));
        assert_eq!(word_around("it's fine", 1).as_deref(), Some("it's"));
        assert_eq!(word_around("   ", 1), None);
        assert_eq!(word_around("12 34", 1), None);
    }
}
