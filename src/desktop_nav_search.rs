//! Panes slice: the search pane, a persistent view in a sidebar or a tab,
//! beside the ⌘K dialog. It runs the query language over the notebook
//! (cached by notebook revision and query, bounded by the engine's limits),
//! sorts results by relevance, file name, modified or created time, folds
//! them, shows lines around each match, copies them as links, paths or
//! Markdown, and keeps the last twenty queries. Choosing a match opens the
//! note in Write view with the match selected, highlighted and scrolled to;
//! with ⌘ held it opens in a new tab.
//!
//! The switcher's additions live here too: ⇧↵ creates a note named by the
//! query, ⌘↵ (or ⌘-click) opens a result in a new tab, recent notes are
//! listed while the query is empty, and attachments and other files can be
//! listed and opened.
use super::*;
use crate::panes::{CopyFormat, CopyItem, CopyOptions, ResultKey, ResultSort};
use eframe::egui::{text::LayoutJob, FontId, TextFormat};
use std::collections::{HashMap, HashSet};

/// Results drawn at most (the engine finds up to 500).
const SHOWN: usize = 100;
/// Matching lines kept per note.
const MATCH_LINES: usize = 5;
/// Lines shown above and below a match with "more context".
const AROUND: usize = 2;
/// Files listed by the switcher at most.
const FILE_ROWS: usize = 20;

#[derive(Default)]
pub(in crate::desktop) struct SearchState {
    panes: HashMap<Host, SearchPane>,
    /// The last queries, newest first (kept in the session).
    pub(in crate::desktop) history: Vec<String>,
    /// The match being shown in the editor: (note, bytes, the text's length).
    jump: Option<(String, Range<usize>, usize)>,
    /// Scroll the editor of this note to its selection on its next frame.
    reveal: Option<String>,
}
impl SearchState {
    pub(in crate::desktop) fn pane(&mut self, host: Host) -> &mut SearchPane {
        self.panes.entry(host).or_default()
    }
    /// Ranges to highlight in `note`'s editor (the match shown last).
    pub(in crate::desktop) fn marks(&self, note: &str, text_len: usize) -> Vec<Range<usize>> {
        match &self.jump {
            Some((id, r, len)) if id == note && *len == text_len => vec![r.clone()],
            _ => Vec::new(),
        }
    }
    /// Whether `note`'s editor should scroll to its selection now (once).
    pub(in crate::desktop) fn take_reveal(&mut self, note: &str) -> bool {
        if self.reveal.as_deref() == Some(note) {
            self.reveal = None;
            true
        } else {
            false
        }
    }
}

#[derive(Default)]
pub(in crate::desktop) struct SearchPane {
    /// The query (a sidebar's own; a tab keeps its query in its view).
    pub query: String,
    /// Give the field the keyboard on its next frame.
    pub focus: bool,
    sort: ResultSort,
    collapsed: bool,
    /// Results folded or unfolded against `collapsed`, by note.
    flipped: HashSet<String>,
    context: bool,
    copy_format: CopyFormat,
    copy_options: CopyOptions,
    results: Option<Arc<Results>>,
    /// (sort, results, listing) → display order.
    order: Option<(ResultSort, usize, u64, Arc<Vec<usize>>)>,
}

struct Match {
    line: usize,
    text: String,
    ranges: Vec<Range<usize>>,
    /// Lines around it, with their numbers.
    around: Vec<(usize, String)>,
    /// The first match's bytes in the note.
    at: Range<usize>,
}
struct Row {
    id: String,
    title: String,
    path: String,
    count: usize,
    capped: bool,
    matches: Vec<Match>,
}
struct Results {
    revision: String,
    query: String,
    rows: Vec<Row>,
    error: Option<String>,
    summary: String,
}

/// The byte range of `snippet`'s first highlighted words in `text`.
fn match_at(text: &str, s: &crate::query::Snippet) -> (Range<usize>, Vec<(usize, String)>) {
    let mut start = 0;
    for (i, line) in text.split_inclusive('\n').enumerate() {
        if i + 1 == s.line {
            let raw = line.trim_end_matches(['\n', '\r']);
            let words = s
                .ranges
                .first()
                .and_then(|r| s.text.get(r.clone()))
                .filter(|w| !w.is_empty());
            let at = words
                .and_then(|w| {
                    raw.find(w)
                        .or_else(|| {
                            let lower = raw.to_lowercase();
                            (lower.len() == raw.len())
                                .then(|| lower.find(&w.to_lowercase()))
                                .flatten()
                        })
                        .map(|i| start + i..start + i + w.len())
                })
                .unwrap_or(start..start + raw.len());
            return (at, crate::panes::context_lines(text, s.line, AROUND, 160));
        }
        start += line.len();
    }
    (0..0, Vec::new())
}

fn snippet_job(text: &str, ranges: &[Range<usize>], width: f32, strong: bool) -> LayoutJob {
    let plain = TextFormat {
        font_id: FontId::proportional(12.5),
        color: if strong { ink() } else { muted() },
        ..Default::default()
    };
    let marked = TextFormat {
        color: ink(),
        background: theme::highlight_bg(),
        ..plain.clone()
    };
    let mut job = LayoutJob::default();
    let mut at = 0;
    for r in ranges {
        if r.start < at
            || r.end > text.len()
            || !text.is_char_boundary(r.start)
            || !text.is_char_boundary(r.end)
        {
            continue;
        }
        if r.start > at {
            job.append(&text[at..r.start], 0.0, plain.clone());
        }
        job.append(&text[r.clone()], 0.0, marked.clone());
        at = r.end;
    }
    if at < text.len() {
        job.append(&text[at..], 0.0, plain);
    }
    job.wrap.max_width = width;
    job.wrap.max_rows = 2;
    job.wrap.break_anywhere = true;
    job.wrap.overflow_character = Some('…');
    job
}

impl NoteLabApp {
    /// The search corpus, kept by notebook revision (shared with the
    /// session slice's search tabs).
    fn search_corpus(&mut self, s: &Snapshot) -> Arc<crate::query::Corpus> {
        match &self.workbench.corpus {
            Some((revision, corpus)) if *revision == s.graph_revision => corpus.clone(),
            _ => {
                let corpus = Arc::new(crate::query::Corpus::new(&s.notes));
                self.workbench.corpus = Some((s.graph_revision.clone(), corpus.clone()));
                corpus
            }
        }
    }

    fn search_results(&mut self, query: &str) -> Arc<Results> {
        let s = self.snapshot.clone();
        let revision = s
            .as_ref()
            .map(|s| s.graph_revision.clone())
            .unwrap_or_default();
        let mut out = Results {
            revision,
            query: query.to_owned(),
            rows: Vec::new(),
            error: None,
            summary: String::new(),
        };
        let Some(s) = s else {
            return Arc::new(out);
        };
        if query.trim().is_empty() {
            return Arc::new(out);
        }
        let parsed = match crate::query::Query::parse(query) {
            Ok(q) => q,
            Err(e) => {
                out.error = Some(match e.column {
                    Some(c) => format!("Character {c}: {}", e.message),
                    None => e.message,
                });
                return Arc::new(out);
            }
        };
        let corpus = self.search_corpus(&s);
        let limits = crate::query::Limits {
            snippets: MATCH_LINES,
            ..Default::default()
        };
        match crate::query::search(&parsed, &s.notes, &corpus, &limits) {
            Err(e) => out.error = Some(e.message),
            Ok(outcome) => {
                for hit in &outcome.hits {
                    if super::super::files_view::hidden(&hit.note.id) {
                        continue;
                    }
                    let matches = hit
                        .snippets
                        .iter()
                        .map(|sn| {
                            let (at, around) = match_at(&hit.note.text, sn);
                            Match {
                                line: sn.line,
                                text: sn.text.clone(),
                                ranges: sn.ranges.clone(),
                                around,
                                at,
                            }
                        })
                        .collect();
                    out.rows.push(Row {
                        id: hit.note.id.clone(),
                        title: hit.note.title.clone(),
                        path: hit.note.path.clone(),
                        count: hit.count,
                        capped: hit.count_capped,
                        matches,
                    });
                }
                let notes = out.rows.len();
                let found: usize = out.rows.iter().map(|r| r.count).sum();
                out.summary = if notes == 0 {
                    "No notes match.".into()
                } else {
                    let mut s = format!(
                        "{}{}",
                        if outcome.more { "More than " } else { "" },
                        plural(notes, "note", "notes")
                    );
                    if found > 0 {
                        s.push_str(&format!(" · {}", plural(found, "match", "matches")));
                    }
                    if outcome.stopped_early {
                        s.push_str(" · stopped early");
                    }
                    s
                };
            }
        }
        Arc::new(out)
    }

    /// The search pane. `tab_query` is a tab's own query (`None` in a sidebar).
    pub(in crate::desktop) fn search_pane(
        &mut self,
        ui: &mut egui::Ui,
        host: Host,
        tab_query: Option<&str>,
    ) {
        let ctx = ui.ctx().clone();
        let mut query = match tab_query {
            Some(q) => q.to_owned(),
            None => self.nav.search.pane(host).query.clone(),
        };
        let in_tab = matches!(host, Host::Tab(_));
        if in_tab {
            ui.label(RichText::new("Search").size(22.0).color(ink()));
            ui.add_space(8.0);
        }
        let mut submitted = false;
        let mut chosen_history = None;
        ui.horizontal(|ui| {
            let width = (ui.available_width() - 34.0).max(60.0);
            let field = ui.add(
                chrome::text_field(&mut query, "Search notes, tag:, path:, \"phrases\"…")
                    .desired_width(width)
                    .id_salt(("nav_search_field", host)),
            );
            let name = if in_tab {
                "Search in this tab"
            } else {
                "Search notes in the sidebar"
            };
            let value = query.clone();
            field.widget_info(|| {
                let mut info = egui::WidgetInfo::labeled(egui::WidgetType::TextEdit, true, name);
                info.current_text_value = Some(value.clone());
                info
            });
            let pane = self.nav.search.pane(host);
            if std::mem::take(&mut pane.focus)
                || (in_tab && query.is_empty() && ctx.memory(|m| m.focused().is_none()))
            {
                field.request_focus();
            }
            if field.lost_focus() && ctx.input(|i| i.key_pressed(egui::Key::Enter)) {
                submitted = true;
            }
            let history = self.nav.search.history.clone();
            ui.add_enabled_ui(!history.is_empty(), |ui| {
                ui.menu_button("▾", |ui| {
                    ui.label(RichText::new("Recent searches").size(12.0).color(muted()));
                    for q in &history {
                        if ui.button(q).clicked() {
                            chosen_history = Some(q.clone());
                            ui.close_menu();
                        }
                    }
                })
                .response
                .widget_info(|| {
                    egui::WidgetInfo::labeled(egui::WidgetType::Button, true, "Search history")
                });
            });
        });
        if let Some(q) = chosen_history {
            query = q;
        }
        // A tab keeps its query in its view; a sidebar in its pane.
        match host {
            Host::Tab(tab) => {
                if tab_query != Some(query.as_str()) {
                    let view = View::Search {
                        query: query.clone(),
                    };
                    super::super::workbench_view::change(&ctx, |w| {
                        if let Some((p, at)) = w.find(tab) {
                            if let Some(t) = w.pane_mut(p).and_then(|p| p.tabs.get_mut(at)) {
                                t.view = view;
                            }
                        }
                    });
                }
            }
            Host::Side(_) => self.nav.search.pane(host).query = query.clone(),
        }
        if submitted {
            crate::panes::push_history(&mut self.nav.search.history, &query);
        }
        if query.trim().is_empty() {
            ui.add_space(8.0);
            chrome::note(
                ui,
                "Type to search. Results stay here; choose one to open the note at the match.",
            );
            return;
        }
        // Results for this query and notebook revision.
        let revision = self
            .snapshot
            .as_ref()
            .map(|s| s.graph_revision.clone())
            .unwrap_or_default();
        let cached = self
            .nav
            .search
            .pane(host)
            .results
            .clone()
            .filter(|r| r.revision == revision && r.query == query);
        let results = match cached {
            Some(r) => r,
            None => {
                let r = self.search_results(&query);
                self.nav.search.pane(host).results = Some(r.clone());
                r
            }
        };
        // Controls: sort, fold, context, copy.
        let mut copy = None;
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            let pane = self.nav.search.pane(host);
            ui.menu_button("Sort", |ui| {
                for sort in ResultSort::ALL {
                    if ui.radio(pane.sort == sort, sort.label()).clicked() {
                        pane.sort = sort;
                        ui.close_menu();
                    }
                }
            })
            .response
            .widget_info(|| {
                egui::WidgetInfo::labeled(egui::WidgetType::Button, true, "Sort results")
            });
            let fold = if pane.collapsed {
                "Expand results"
            } else {
                "Collapse results"
            };
            if ui
                .add(
                    chrome::Action::new(if pane.collapsed { "Expand" } else { "Collapse" })
                        .role(chrome::Role::Quiet)
                        .small()
                        .tooltip(fold),
                )
                .clicked()
            {
                pane.collapsed = !pane.collapsed;
                pane.flipped.clear();
            }
            if ui
                .add(
                    chrome::Action::new("Context")
                        .role(chrome::Role::Quiet)
                        .small()
                        .toggle(pane.context)
                        .tooltip("Show more context: lines around each match"),
                )
                .clicked()
            {
                pane.context = !pane.context;
            }
            ui.menu_button("Copy", |ui| {
                for format in CopyFormat::ALL {
                    ui.radio_value(&mut pane.copy_format, format, format.label());
                }
                ui.separator();
                ui.checkbox(&mut pane.copy_options.bullets, "As a list");
                if pane.copy_format != CopyFormat::Paths {
                    ui.checkbox(&mut pane.copy_options.wiki, "Wiki links");
                }
                if pane.copy_format != CopyFormat::Markdown {
                    ui.checkbox(&mut pane.copy_options.lines, "Include matching lines");
                }
                if ui.button("Copy results").clicked() {
                    copy = Some((pane.copy_format, pane.copy_options));
                    ui.close_menu();
                }
            })
            .response
            .widget_info(|| {
                egui::WidgetInfo::labeled(egui::WidgetType::Button, true, "Copy results")
            });
        });
        match &results.error {
            Some(e) => {
                ui.label(RichText::new(e).size(12.5).color(red()));
                return;
            }
            None => {
                chrome::note(ui, &results.summary);
            }
        }
        let order = self.result_order(&ctx, host, &results);
        if let Some((format, options)) = copy {
            let lines: Vec<Vec<(usize, String)>> = order
                .iter()
                .map(|&i| {
                    results.rows[i]
                        .matches
                        .iter()
                        .map(|m| (m.line, m.text.clone()))
                        .collect()
                })
                .collect();
            let items: Vec<CopyItem> = order
                .iter()
                .zip(&lines)
                .map(|(&i, lines)| CopyItem {
                    title: &results.rows[i].title,
                    path: &results.rows[i].path,
                    lines,
                })
                .collect();
            ctx.copy_text(crate::panes::copy_results(&items, format, options));
            self.notice = Some(format!(
                "Copied {}.",
                plural(items.len(), "result", "results")
            ));
        }
        ui.add_space(4.0);
        let settings = self.notebook_settings.settings.panes.clone();
        let pane = self.nav.search.pane(host);
        let (collapsed, context) = (pane.collapsed, pane.context);
        let flipped = pane.flipped.clone();
        let mut toggle = None;
        let mut asks = Vec::new();
        let width = ui.available_width();
        egui::ScrollArea::vertical()
            .id_salt(("nav_search_results", host))
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                for &i in order.iter().take(SHOWN) {
                    let row = &results.rows[i];
                    let folded = collapsed != flipped.contains(&row.id);
                    ui.push_id(("search_row", &row.id), |ui| {
                        ui.horizontal(|ui| {
                            let arrow = ui.add(
                                egui::Button::new(
                                    RichText::new(if folded { "▸" } else { "▾" })
                                        .size(11.0)
                                        .color(muted()),
                                )
                                .frame(false),
                            );
                            let fold_name = format!(
                                "{} {}",
                                if folded { "Expand" } else { "Collapse" },
                                row.title
                            );
                            arrow.widget_info(|| {
                                egui::WidgetInfo::labeled(
                                    egui::WidgetType::Button,
                                    true,
                                    &fold_name,
                                )
                            });
                            if arrow.clicked() {
                                toggle = Some(row.id.clone());
                            }
                            let title = ui.add(
                                egui::Button::new(
                                    RichText::new(&row.title).size(14.0).color(ink()),
                                )
                                .frame(false)
                                .truncate(),
                            );
                            hover::source(&title, &row.id, "search", &settings);
                            if title.clicked() {
                                asks.push(Ask::Open {
                                    id: row.id.clone(),
                                    new_tab: ui.input(|i| i.modifiers.command),
                                });
                            }
                            if row.count > 0 {
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        ui.label(
                                            RichText::new(format!(
                                                "{}{}",
                                                row.count,
                                                if row.capped { "+" } else { "" }
                                            ))
                                            .size(11.5)
                                            .color(muted()),
                                        );
                                    },
                                );
                            }
                        });
                        if !folded {
                            ui.label(RichText::new(&row.path).size(11.0).color(muted()));
                            for (k, m) in row.matches.iter().enumerate() {
                                let lines: Vec<(String, Vec<Range<usize>>, bool)> = if context {
                                    m.around
                                        .iter()
                                        .map(|(n, text)| {
                                            if *n == m.line {
                                                (
                                                    format!("{n}  {}", m.text),
                                                    m.ranges
                                                        .iter()
                                                        .map(|r| {
                                                            r.start + format!("{n}  ").len()
                                                                ..r.end + format!("{n}  ").len()
                                                        })
                                                        .collect(),
                                                    true,
                                                )
                                            } else {
                                                (format!("{n}  {text}"), Vec::new(), false)
                                            }
                                        })
                                        .collect()
                                } else {
                                    vec![(m.text.clone(), m.ranges.clone(), true)]
                                };
                                let galleys: Vec<_> = lines
                                    .iter()
                                    .map(|(t, r, strong)| {
                                        ui.fonts(|f| {
                                            f.layout_job(snippet_job(t, r, width - 30.0, *strong))
                                        })
                                    })
                                    .collect();
                                let height: f32 =
                                    galleys.iter().map(|g| g.size().y + 2.0).sum::<f32>() + 6.0;
                                let (rect, response) = ui.allocate_exact_size(
                                    Vec2::new(width - 8.0, height),
                                    egui::Sense::click(),
                                );
                                let name = format!("Line {} of {}", m.line, row.title);
                                response.widget_info(|| {
                                    egui::WidgetInfo::labeled(egui::WidgetType::Button, true, &name)
                                });
                                if ui.is_rect_visible(rect) {
                                    let painter = ui.painter();
                                    if response.hovered() {
                                        painter.rect_filled(rect, 5, theme::hover());
                                    }
                                    painter.line_segment(
                                        [
                                            rect.left_top() + Vec2::new(14.0, 3.0),
                                            rect.left_bottom() + Vec2::new(14.0, -3.0),
                                        ],
                                        egui::Stroke::new(2.0, theme::rule_strong()),
                                    );
                                    let mut y = rect.top() + 3.0;
                                    for g in galleys {
                                        let h = g.size().y;
                                        painter.galley(
                                            egui::pos2(rect.left() + 22.0, y),
                                            g,
                                            muted(),
                                        );
                                        y += h + 2.0;
                                    }
                                }
                                if response.clicked() {
                                    asks.push(Ask::Jump {
                                        id: row.id.clone(),
                                        range: m.at.clone(),
                                        new_tab: ui.input(|i| i.modifiers.command),
                                    });
                                }
                                let _ = k;
                            }
                        }
                        ui.add_space(4.0);
                    });
                }
                if order.len() > SHOWN {
                    chrome::note(
                        ui,
                        &format!("The first {SHOWN} are shown; add words to narrow the search."),
                    );
                }
            });
        if let Some(id) = toggle {
            let pane = self.nav.search.pane(host);
            if !pane.flipped.remove(&id) {
                pane.flipped.insert(id);
            }
        }
        if !asks.is_empty() {
            crate::panes::push_history(&mut self.nav.search.history, &query);
        }
        // A search tab shows its note in place, as the session slice did;
        // ⌘ keeps the search and opens a new tab.
        for ask in asks {
            match (host, ask) {
                (Host::Tab(tab), Ask::Open { id, new_tab: false }) => {
                    let mode = super::super::workbench_view::note_mode(Mode::Read, false);
                    self.workbench
                        .pending
                        .push(super::super::workbench_view::Pending::SetView(
                            tab,
                            View::Note { id, mode },
                        ));
                }
                (_, ask) => self.nav.asks.push(ask),
            }
        }
    }

    /// Display order of `results` for the pane's sort (times from the file
    /// listing), kept until the results, sort or listing change.
    fn result_order(
        &mut self,
        ctx: &egui::Context,
        host: Host,
        results: &Arc<Results>,
    ) -> Arc<Vec<usize>> {
        let (_, generation) = super::super::files_view::listing_with_generation(ctx);
        let pane = self.nav.search.pane(host);
        let key = Arc::as_ptr(results) as usize;
        if let Some((sort, k, g, order)) = &pane.order {
            if *sort == pane.sort
                && *k == key
                && (*g == generation || pane.sort == ResultSort::Relevance)
            {
                return order.clone();
            }
        }
        let times = super::links::times(ctx);
        let keys: Vec<ResultKey> = results
            .rows
            .iter()
            .enumerate()
            .map(|(rank, r)| {
                let (modified, created) = times.get(&r.path).copied().unwrap_or((0, 0));
                ResultKey {
                    rank,
                    path: &r.path,
                    modified,
                    created,
                }
            })
            .collect();
        let order = Arc::new(crate::panes::sort_order(&keys, pane.sort));
        pane.order = Some((pane.sort, key, generation, order.clone()));
        order
    }

    /// Show `range` of `id` in the Write view: selected, highlighted and
    /// scrolled to.
    pub(in crate::desktop) fn jump_to(
        &mut self,
        ctx: &egui::Context,
        id: &str,
        range: Range<usize>,
    ) {
        let Some(text) = self.buffers.get(id).map(|b| b.text.clone()) else {
            return;
        };
        if range.end > text.len()
            || !text.is_char_boundary(range.start)
            || !text.is_char_boundary(range.end)
        {
            return;
        }
        self.mode = Mode::Write;
        self.editor_focus = true;
        let editor = super::super::link_editor::editor_id(id);
        let mut state = egui::text_edit::TextEditState::load(ctx, editor).unwrap_or_default();
        let start = text[..range.start].chars().count();
        let end = start + text[range.clone()].chars().count();
        state
            .cursor
            .set_char_range(Some(egui::text::CCursorRange::two(
                egui::text::CCursor::new(start),
                egui::text::CCursor::new(end),
            )));
        state.store(ctx, editor);
        self.nav.search.jump = Some((id.to_owned(), range, text.len()));
        self.nav.search.reveal = Some(id.to_owned());
    }

    // ------------------------------------------------------------ switcher

    /// The switcher's rows after a search: recent notes while the query is
    /// empty; attachments and other files when that is switched on.
    pub(in crate::desktop) fn switcher_rows(&mut self, ctx: &egui::Context) {
        let Some(s) = self.snapshot.clone() else {
            return;
        };
        if self.query.trim().is_empty() {
            let recent: Vec<SearchRow> = self
                .workbench
                .recent
                .iter()
                .filter(|id| self.current.as_ref() != Some(*id))
                .filter_map(|id| s.note(id).ok())
                .take(20)
                .map(|n| SearchRow {
                    id: n.id.clone(),
                    title: n.title.clone(),
                    path: n.path.clone(),
                    excerpt: "Opened recently".into(),
                    count: 0,
                    snippets: Vec::new(),
                })
                .collect();
            if !recent.is_empty() {
                self.search_rows
                    .retain(|r| !recent.iter().any(|q| q.id == r.id));
                let rest: Vec<SearchRow> = std::mem::take(&mut self.search_rows);
                self.search_rows = recent;
                self.search_rows.extend(rest);
                self.search_rows.truncate(30);
            }
            return;
        }
        if !files_shown(ctx) {
            return;
        }
        let wanted = self.query.trim().to_lowercase();
        for path in s
            .files()
            .iter()
            .filter(|p| p.to_lowercase().contains(&wanted))
            .take(FILE_ROWS)
        {
            let name = path.rsplit('/').next().unwrap_or(path).to_owned();
            let kind = if path.ends_with(".canvas") {
                "Canvas"
            } else if path.ends_with(".base") {
                "Base"
            } else {
                "File"
            };
            self.search_rows.push(SearchRow {
                id: format!("file:{path}"),
                title: name,
                path: path.clone(),
                excerpt: kind.into(),
                count: 0,
                snippets: Vec::new(),
            });
        }
    }

    /// The switcher's footer switch for attachments and other files.
    pub(in crate::desktop) fn switcher_footer(&mut self, ui: &mut egui::Ui) {
        let mut on = files_shown(ui.ctx());
        if ui
            .checkbox(&mut on, "Files")
            .on_hover_text("Also list attachments, canvases, bases and other files")
            .changed()
        {
            ui.ctx()
                .data_mut(|d| d.insert_temp(egui::Id::new("switcher_files"), on));
            self.search_revision.clear();
        }
    }

    /// What the switcher does with a choice: ⇧↵ creates a note named by the
    /// query; ⌘↵ or ⌘-click opens the note in a new tab; a file row opens
    /// the file. Returns the note to show as before, if any.
    pub(in crate::desktop) fn switcher_choice(
        &mut self,
        ctx: &egui::Context,
        select: Option<String>,
    ) -> Option<String> {
        let enter = ctx.input(|i| {
            i.events.iter().find_map(|e| match e {
                egui::Event::Key {
                    key: egui::Key::Enter,
                    pressed: true,
                    modifiers,
                    ..
                } => Some(*modifiers),
                _ => None,
            })
        });
        if enter.is_some_and(|m| m.shift) {
            let name = self.query.trim().trim_end_matches(".md").trim().to_owned();
            if name.is_empty() {
                return None;
            }
            self.search_open = false;
            self.query.clear();
            self.search_revision.clear();
            self.create_named_note(ctx, &name);
            return None;
        }
        // ⌘↵ keeps the field's focus: take the chosen row.
        let select = select.or_else(|| {
            enter.filter(|m| m.command)?;
            let index: usize = ctx
                .data(|d| d.get_temp(egui::Id::new("search_chosen")))
                .unwrap_or(0);
            self.search_rows.get(index).map(|r| r.id.clone())
        })?;
        if let Some(path) = select.strip_prefix("file:") {
            self.search_open = false;
            self.open_file_path(ctx, path);
            return None;
        }
        let command = enter.is_some_and(|m| m.command) || ctx.input(|i| i.modifiers.command);
        if command {
            self.search_open = false;
            crate::panes::push_history(&mut self.nav.search.history, &self.query);
            self.query.clear();
            self.search_revision.clear();
            self.open_note_in_new_tab(ctx, &select);
            return None;
        }
        Some(select)
    }

    /// Create `name.md` in the new-note folder and open it to write.
    pub(in crate::desktop) fn create_named_note(&mut self, ctx: &egui::Context, name: &str) {
        let Some(v) = self.vault.clone() else {
            return;
        };
        if self.busy.is_some() {
            self.notice = Some("Wait for the current operation to finish.".into());
            return;
        }
        let folder = self.new_note_folder();
        let path = format!("{folder}{name}.md");
        let title = name.rsplit('/').next().unwrap_or(name).to_owned();
        self.job(ctx, "Creating note", move || {
            AppEvent::FileOp(super::super::file_ops::Outcome::Created {
                result: v
                    .create(&path, &format!("# {title}\n\n"))
                    .and_then(|n| Ok((n, v.snapshot()?))),
                notice: format!("Created {path}."),
            })
        });
    }

    /// Open a notebook file that is not a note: a canvas or base here, any
    /// other file with its own app.
    pub(in crate::desktop) fn open_file_path(&mut self, ctx: &egui::Context, path: &str) {
        if path.ends_with(".canvas") {
            self.open_canvas(ctx, path);
        } else if path.ends_with(".base") {
            self.open_base(ctx, path);
        } else if let Some(v) = &self.vault {
            let root = v.root().to_path_buf();
            super::super::open_with::open(ctx, &root.join(path));
        }
    }
}

fn files_shown(ctx: &egui::Context) -> bool {
    ctx.data(|d| d.get_temp(egui::Id::new("switcher_files")))
        .unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_match_is_found_on_its_line_with_lines_around_it() {
        let text = "# Title\n\nFirst line.\nThe Garden grows here.\nLast line.\n";
        let s = crate::query::Snippet {
            line: 4,
            text: "The Garden grows here.".into(),
            ranges: vec![4..10],
        };
        let (at, around) = match_at(text, &s);
        assert_eq!(&text[at], "Garden");
        assert_eq!(around.len(), 4, "{around:?}");
        assert_eq!(around[1], (3, "First line.".to_owned()));
    }
}
