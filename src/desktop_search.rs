//! The search dialog's query language (⌘K). Runs `crate::query` over the
//! snapshot, keeps its lowercased-text cache between keystrokes, and draws
//! the parts of the dialog that belong to it: the status line under the
//! field (the query's error, or what was found), the "?" operator help, and
//! result rows with highlighted matching lines. `search_dialog` in
//! `desktop_views.rs` calls in here.
use super::*;
use crate::query::{self, Corpus, Limits, Query, Snippet};
use eframe::egui::{text::LayoutJob, FontId, Sense, TextFormat};

/// Result rows shown in the dialog (the engine itself stops at 500 notes).
const SHOWN: usize = 50;
/// Rows listed for an empty query, as before.
const BROWSE: usize = 20;

#[derive(Default)]
pub(super) struct SearchState {
    corpus: Corpus,
    /// The snapshot the corpus was last synced with.
    corpus_revision: String,
    /// Why the query could not be read, shown under the field.
    pub error: Option<String>,
    /// What was found, shown under the field.
    pub summary: String,
    /// The operator list is open.
    pub help: bool,
}

fn request_key() -> egui::Id {
    egui::Id::new("search_request")
}

/// Ask the search dialog to open with `query` (used by the Tags view).
pub(super) fn request(ctx: &egui::Context, query: String) {
    ctx.data_mut(|d| d.insert_temp(request_key(), query));
}

/// The query that finds notes tagged `tag` (or a tag nested below it).
pub(super) fn tag_query(tag: &str) -> String {
    if tag
        .chars()
        .all(|c| c.is_alphanumeric() || "_-/".contains(c))
    {
        format!("tag:#{tag}")
    } else {
        format!("tag:\"#{tag}\"")
    }
}

/// A tag row's search actions: ⌘-click, or "Search notes tagged …" in its
/// menu, opens search with `tag:#name`. Returns true when it searched.
pub(super) fn tag_row_actions(row: &egui::Response, tag: &str) -> bool {
    let mut searched = row.clicked() && row.ctx.input(|i| i.modifiers.command);
    row.context_menu(|ui| {
        if ui.button(format!("Search notes tagged #{tag}")).clicked() {
            searched = true;
            ui.close_menu();
        }
    });
    if searched {
        request(&row.ctx, tag_query(tag));
    }
    searched
}

fn plural(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

impl NoteLabApp {
    /// Open the dialog for a query another view asked for.
    pub(super) fn take_search_request(&mut self, ctx: &egui::Context) {
        if let Some(q) = ctx.data_mut(|d| d.remove_temp::<String>(request_key())) {
            self.query = q;
            self.search_revision.clear();
            ctx.data_mut(|d| d.insert_temp(egui::Id::new("search_chosen"), 0usize));
            self.show_search();
        }
    }

    /// Recompute `search_rows` for the current query and snapshot.
    pub(super) fn run_search(&mut self) {
        self.search_rows.clear();
        self.search_state.error = None;
        self.search_state.summary.clear();
        let Some(s) = self.snapshot.clone() else {
            return;
        };
        if self.query.trim().is_empty() {
            for n in s.notes.iter().take(BROWSE) {
                self.search_rows.push(SearchRow {
                    id: n.id.clone(),
                    title: n.title.clone(),
                    path: n.path.clone(),
                    excerpt: first_line(&n.text),
                    count: 0,
                    snippets: Vec::new(),
                });
            }
            return;
        }
        let parsed = match Query::parse(&self.query) {
            Ok(q) => q,
            Err(e) => {
                self.search_state.error = Some(match e.column {
                    Some(c) => format!("Character {c}: {}", e.message),
                    None => e.message,
                });
                return;
            }
        };
        let state = &mut self.search_state;
        if state.corpus_revision != s.graph_revision || state.corpus.len() != s.notes.len() {
            state.corpus.sync(&s.notes);
            state.corpus_revision = s.graph_revision.clone();
        }
        let outcome = match query::search(&parsed, &s.notes, &state.corpus, &Limits::default()) {
            Ok(o) => o,
            Err(e) => {
                state.error = Some(e.message);
                return;
            }
        };
        for hit in outcome.hits.iter().take(SHOWN) {
            self.search_rows.push(SearchRow {
                id: hit.note.id.clone(),
                title: hit.note.title.clone(),
                path: hit.note.path.clone(),
                excerpt: if hit.snippets.is_empty() {
                    first_line(&hit.note.text)
                } else {
                    String::new()
                },
                count: hit.count,
                snippets: hit.snippets.clone(),
            });
        }
        let notes = outcome.hits.len();
        let matches: usize = outcome.hits.iter().map(|h| h.count).sum();
        let mut summary = if outcome.more {
            format!("More than {notes} notes match")
        } else if notes > 0 {
            plural(notes, "note", "notes")
        } else {
            String::new()
        };
        if notes > 0 && matches > 0 {
            summary.push_str(&format!(" · {}", plural(matches, "match", "matches")));
        }
        if notes > SHOWN {
            summary.push_str(&format!(" · showing the first {SHOWN}"));
        }
        if outcome.more {
            summary.push_str("; add words to narrow it");
        }
        if outcome.stopped_early {
            summary.push_str(if notes > 0 {
                " · stopped early: the pattern takes too long to check every note"
            } else {
                "Stopped early: the pattern takes too long to check every note"
            });
        }
        // Plain words that no note holds together: offer the notes with
        // some of them, ranked as the search used to.
        if notes == 0 && parsed.is_plain() && self.query.split_whitespace().nth(1).is_some() {
            if let Ok(hits) = s.search(&self.query, 40) {
                let mut seen = BTreeSet::new();
                for h in hits {
                    if seen.insert(h.citation.note_id.clone()) && seen.len() <= BROWSE {
                        self.search_rows.push(SearchRow {
                            id: h.citation.note_id,
                            title: h.citation.title,
                            path: h.citation.path,
                            excerpt: super::reader::excerpt_text(&h.excerpt)
                                .chars()
                                .take(180)
                                .collect(),
                            count: 0,
                            snippets: Vec::new(),
                        });
                    }
                }
            }
            if !self.search_rows.is_empty() {
                summary = "No note has every word; these have some of them".into();
            }
        }
        self.search_state.summary = summary;
    }

    /// The line under the search field (error or summary) with the "?"
    /// button that shows the operator list (see `operator_help`).
    pub(super) fn search_status(&mut self, ui: &mut egui::Ui) {
        let width = ui.available_width();
        let mut toggle = false;
        ui.add_space(4.0);
        ui.horizontal_top(|ui| {
            ui.set_width(width);
            let text_width = (width - 34.0).max(80.0);
            ui.allocate_ui_with_layout(
                Vec2::new(text_width, 18.0),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    ui.set_width(text_width);
                    let line = match &self.search_state.error {
                        Some(e) => RichText::new(e).size(12.0).color(red()),
                        None => RichText::new(&self.search_state.summary)
                            .size(12.0)
                            .color(muted()),
                    };
                    ui.add(egui::Label::new(line).wrap());
                },
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| {
                toggle = help_button(ui, self.search_state.help).clicked();
            });
        });
        if toggle {
            self.search_state.help = !self.search_state.help;
            // Keep typing in the field after using the button.
            self.search_focus = true;
        }
    }
}

/// The operator list, drawn at the top of the results while "?" is on.
pub(super) fn operator_help(ui: &mut egui::Ui) {
    egui::Frame::new()
        .fill(nav())
        .corner_radius(8)
        .inner_margin(egui::Margin::symmetric(10, 8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            egui::Grid::new("search_operators")
                .num_columns(2)
                .spacing(Vec2::new(14.0, 3.0))
                .show(ui, |ui| {
                    for (syntax, meaning) in query::OPERATORS {
                        ui.label(
                            RichText::new(*syntax)
                                .font(FontId::monospace(11.5))
                                .color(ink()),
                        );
                        ui.label(RichText::new(*meaning).size(11.5).color(muted()));
                        ui.end_row();
                    }
                });
        });
    ui.add_space(6.0);
}

/// The first line of a note's body, as the dialog showed before.
fn first_line(text: &str) -> String {
    super::reader::excerpt_text(
        text.lines()
            .find(|l| !l.starts_with('#') && !l.trim().is_empty())
            .unwrap_or(""),
    )
    .chars()
    .take(180)
    .collect()
}

/// A small round "?" that opens the operator list.
fn help_button(ui: &mut egui::Ui, open: bool) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(20.0), Sense::click());
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::WidgetType::Button, true, open, "Search syntax")
    });
    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        let fill = if open {
            selected()
        } else if response.hovered() {
            hover()
        } else {
            Color32::TRANSPARENT
        };
        painter.circle_filled(rect.center(), 9.0, fill);
        painter.circle_stroke(rect.center(), 8.5, egui::Stroke::new(1.0, rule_strong()));
        painter.text(
            rect.center(),
            egui::Align2::CENTER_CENTER,
            "?",
            FontId::proportional(12.0),
            if open { blue() } else { muted() },
        );
    }
    response.on_hover_text("Search syntax: operators you can type")
}

fn single_line(job: &mut LayoutJob, width: f32) {
    job.wrap.max_width = width;
    job.wrap.max_rows = 1;
    job.wrap.break_anywhere = true;
    job.wrap.overflow_character = Some('…');
}

/// A snippet with its matches on a highlight, the rest muted.
fn snippet_job(s: &Snippet, width: f32) -> LayoutJob {
    let plain = TextFormat {
        font_id: FontId::proportional(12.5),
        color: muted(),
        ..Default::default()
    };
    let marked = TextFormat {
        color: ink(),
        background: highlight_bg(),
        ..plain.clone()
    };
    let mut job = LayoutJob::default();
    let mut at = 0;
    for r in &s.ranges {
        if r.start < at || r.end > s.text.len() {
            continue;
        }
        if r.start > at {
            job.append(&s.text[at..r.start], 0.0, plain.clone());
        }
        job.append(&s.text[r.clone()], 0.0, marked.clone());
        at = r.end;
    }
    if at < s.text.len() {
        job.append(&s.text[at..], 0.0, plain);
    }
    single_line(&mut job, width);
    job
}

/// One result: the title, its path and match count (or an excerpt when
/// only the name matched), then up to three matching lines with the
/// matches highlighted. Its accessible name is the title, as before.
pub(super) fn result_row(ui: &mut egui::Ui, chosen: bool, row: &SearchRow) -> egui::Response {
    let width = ui.available_width();
    let inner = width - 24.0;
    let line = |text: String, size: f32| {
        let mut job =
            LayoutJob::simple_singleline(text, FontId::proportional(size), Color32::PLACEHOLDER);
        single_line(&mut job, inner);
        ui.fonts(|f| f.layout_job(job))
    };
    let title = line(row.title.clone(), 14.5);
    let mut detail = row.path.clone();
    if row.count > 0 {
        detail.push_str(&format!("  ·  {}", plural(row.count, "match", "matches")));
    } else if !row.excerpt.is_empty() {
        detail.push_str(&format!("  ·  {}", row.excerpt));
    }
    let detail = line(detail, 12.0);
    let snippets: Vec<_> = row
        .snippets
        .iter()
        .map(|s| ui.fonts(|f| f.layout_job(snippet_job(s, inner - 8.0))))
        .collect();
    let snippet_height: f32 = snippets.iter().map(|g| g.size().y + 2.0).sum();
    let height = 14.0
        + title.size().y
        + 2.0
        + detail.size().y
        + if snippets.is_empty() {
            0.0
        } else {
            4.0 + snippet_height
        };
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, height), Sense::click());
    response.widget_info(|| {
        egui::WidgetInfo::selected(
            egui::WidgetType::Button,
            ui.is_enabled(),
            chosen,
            &row.title,
        )
    });
    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        if chosen {
            painter.rect_filled(rect, 6, selected());
        } else if response.hovered() {
            painter.rect_filled(rect, 6, hover());
        }
        let x = rect.left() + 12.0;
        let mut y = rect.top() + 7.0;
        let h = title.size().y;
        painter.galley(egui::pos2(x, y), title, ink());
        y += h + 2.0;
        let h = detail.size().y;
        let detail_ink = if chosen { muted_on_fill() } else { muted() };
        painter.galley(egui::pos2(x, y), detail, detail_ink);
        y += h + 4.0;
        if !snippets.is_empty() {
            // A quiet rule ties the matching lines to their note.
            let top = y;
            for g in snippets {
                let h = g.size().y;
                painter.galley(egui::pos2(x + 8.0, y), g, muted());
                y += h + 2.0;
            }
            painter.line_segment(
                [egui::pos2(x + 1.0, top + 1.0), egui::pos2(x + 1.0, y - 3.0)],
                egui::Stroke::new(2.0, rule_strong()),
            );
        }
    }
    response
}
