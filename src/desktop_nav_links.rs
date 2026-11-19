//! Panes slice: backlinks and outgoing links. The backlinks pane (and the
//! Connections rail's "Linked from") filter, sort by file name or modified
//! time, fold, and show more context around each link; it counts linked and
//! unlinked mentions and links an unlinked one with one guarded save. The
//! outgoing pane lists this note's links and the notes it names without
//! linking them, each with a Link action that is one undoable edit of this
//! note. Linked mentions can also be drawn under the note in Read view.
use super::*;
use crate::mentions::Mention;
use crate::panes::{OutgoingMention, ResultSort};
use std::collections::HashMap;

/// Unlinked mentions found at most.
const LIMIT: usize = 50;
/// Notes linking here listed at most.
const SHOWN: usize = 100;
/// Find unlinked mentions on their own in notebooks up to this size.
const AUTO_NOTES: usize = 3_000;
/// Lines around a link with more context.
const AROUND: usize = 1;

/// How backlinks are ordered (a subset of the search pane's orders).
const SORTS: [ResultSort; 4] = [
    ResultSort::NameAsc,
    ResultSort::NameDesc,
    ResultSort::ModifiedNew,
    ResultSort::ModifiedOld,
];

#[derive(Clone)]
pub(in crate::desktop) struct LinkView {
    pub filter: String,
    pub sort: ResultSort,
    pub collapsed: bool,
    pub context: bool,
}
impl Default for LinkView {
    fn default() -> Self {
        Self {
            filter: String::new(),
            sort: ResultSort::NameAsc,
            collapsed: false,
            context: false,
        }
    }
}

#[derive(Default)]
pub(in crate::desktop) struct LinksState {
    views: HashMap<Host, LinkView>,
    pub(in crate::desktop) rail: LinkView,
    unlinked: Option<(String, String, Arc<Vec<Mention>>)>,
    outgoing: Option<(String, String, Arc<Vec<OutgoingMention>>)>,
}

/// One note linking here, with its links (excerpt, line).
#[derive(Clone)]
struct Source {
    id: String,
    title: String,
    path: String,
    links: Vec<(String, usize)>,
}

/// `sources` kept by notebook revision and note.
fn cached_sources(ctx: &egui::Context, s: &Snapshot, note: &str) -> Arc<Vec<Source>> {
    type Cached = (String, String, Arc<Vec<Source>>);
    let key = egui::Id::new("nav_backlink_sources");
    if let Some((rev, id, found)) = ctx.data(|d| d.get_temp::<Cached>(key)) {
        if rev == s.graph_revision && id == note {
            return found;
        }
    }
    let found = Arc::new(sources(s, note));
    ctx.data_mut(|d| {
        d.insert_temp(
            key,
            (s.graph_revision.clone(), note.to_owned(), found.clone()),
        )
    });
    found
}

fn sources(s: &Snapshot, note: &str) -> Vec<Source> {
    let mut out: Vec<Source> = Vec::new();
    let mut at: HashMap<String, usize> = HashMap::new();
    for c in s.neighbors(note, true).unwrap_or_default() {
        let Ok(n) = s.note(&c.source_id) else {
            continue;
        };
        let i = *at.entry(n.id.clone()).or_insert_with(|| {
            out.push(Source {
                id: n.id.clone(),
                title: n.title.clone(),
                path: n.path.clone(),
                links: Vec::new(),
            });
            out.len() - 1
        });
        out[i]
            .links
            .push((super::super::reader::excerpt_text(&c.excerpt), c.line));
    }
    out
}

/// The sort control for backlinks.
fn sort_menu(ui: &mut egui::Ui, sort: &mut ResultSort, name: &str) {
    ui.menu_button("Sort", |ui| {
        for s in SORTS {
            if ui.radio(*sort == s, s.label()).clicked() {
                *sort = s;
                ui.close_menu();
            }
        }
    })
    .response
    .widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, name));
}

/// Filter, sort, fold and context controls; returns whether anything changed.
fn controls(ui: &mut egui::Ui, view: &mut LinkView, what: &str) {
    ui.horizontal(|ui| {
        let field = ui.add(
            egui::TextEdit::singleline(&mut view.filter)
                .hint_text("Filter…")
                .desired_width((ui.available_width() - 4.0).max(60.0)),
        );
        let value = view.filter.clone();
        let name = format!("Filter {what}");
        field.widget_info(|| {
            let mut info = egui::WidgetInfo::labeled(egui::WidgetType::TextEdit, true, &name);
            info.current_text_value = Some(value.clone());
            info
        });
    });
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        sort_menu(ui, &mut view.sort, &format!("Sort {what}"));
        let fold = if view.collapsed { "Expand" } else { "Collapse" };
        if ui
            .add(
                chrome::Action::new(fold)
                    .role(chrome::Role::Quiet)
                    .small()
                    .tooltip("Fold or unfold every note's lines"),
            )
            .clicked()
        {
            view.collapsed = !view.collapsed;
        }
        if ui
            .add(
                chrome::Action::new("Context")
                    .role(chrome::Role::Quiet)
                    .small()
                    .toggle(view.context)
                    .tooltip("Show more context around each link"),
            )
            .clicked()
        {
            view.context = !view.context;
        }
    });
}

/// Modified and created times by path, from the file listing, kept until
/// the listing changes.
pub(in crate::desktop) fn times(ctx: &egui::Context) -> Arc<HashMap<String, (i64, i64)>> {
    type Cached = (u64, Arc<HashMap<String, (i64, i64)>>);
    let (listing, generation) = super::super::files_view::listing_with_generation(ctx);
    let key = egui::Id::new("nav_file_times");
    if let Some((g, times)) = ctx.data(|d| d.get_temp::<Cached>(key)) {
        if g == generation {
            return times;
        }
    }
    let times: Arc<HashMap<String, (i64, i64)>> = Arc::new(
        listing
            .entries
            .iter()
            .map(|e| (e.path.clone(), (e.modified, e.created)))
            .collect(),
    );
    ctx.data_mut(|d| d.insert_temp(key, (generation, times.clone())));
    times
}

/// Order of `list` (by path) for `sort`, with times from the file listing.
fn order_by<T>(ctx: &egui::Context, list: &mut [T], path: impl Fn(&T) -> &str, sort: ResultSort) {
    if list.len() < 2 {
        return;
    }
    let times = times(ctx);
    let keys: Vec<crate::panes::ResultKey> = list
        .iter()
        .enumerate()
        .map(|(rank, item)| {
            let p = path(item);
            let (modified, created) = times.get(p).copied().unwrap_or((0, 0));
            crate::panes::ResultKey {
                rank,
                path: p,
                modified,
                created,
            }
        })
        .collect();
    let order = crate::panes::sort_order(&keys, sort);
    // Apply the permutation in place.
    let mut rank = vec![0; order.len()];
    for (to, &from) in order.iter().enumerate() {
        rank[from] = to;
    }
    let mut i = 0;
    while i < rank.len() {
        let j = rank[i];
        if j == i {
            i += 1;
        } else {
            list.swap(i, j);
            rank.swap(i, j);
        }
    }
}

fn passes(filter: &str, src: &Source) -> bool {
    let f = filter.trim().to_lowercase();
    f.is_empty()
        || src.title.to_lowercase().contains(&f)
        || src.path.to_lowercase().contains(&f)
        || src.links.iter().any(|(e, _)| e.to_lowercase().contains(&f))
}

impl NoteLabApp {
    fn pane_note(&self, note: Option<String>) -> Option<String> {
        let s = self.snapshot.as_ref()?;
        note.filter(|id| s.note(id).is_ok())
            .or_else(|| self.current.clone().filter(|id| s.note(id).is_ok()))
    }

    /// Unlinked mentions of `note`, kept by notebook revision.
    fn unlinked_of(&mut self, s: &Snapshot, note: &str, find: bool) -> Option<Arc<Vec<Mention>>> {
        if let Some((rev, id, found)) = &self.nav.links.unlinked {
            if *rev == s.graph_revision && id == note {
                return Some(found.clone());
            }
        }
        if !find && s.notes.len() > AUTO_NOTES {
            return None;
        }
        let found = Arc::new(crate::mentions::unlinked_mentions(s, note, LIMIT));
        self.nav.links.unlinked = Some((s.graph_revision.clone(), note.to_owned(), found.clone()));
        Some(found)
    }

    fn outgoing_of(
        &mut self,
        s: &Snapshot,
        note: &str,
        find: bool,
    ) -> Option<Arc<Vec<OutgoingMention>>> {
        if let Some((rev, id, found)) = &self.nav.links.outgoing {
            if *rev == s.graph_revision && id == note {
                return Some(found.clone());
            }
        }
        if !find && s.notes.len() > AUTO_NOTES {
            return None;
        }
        let found = Arc::new(crate::panes::unlinked_outgoing(s, note, LIMIT));
        self.nav.links.outgoing = Some((s.graph_revision.clone(), note.to_owned(), found.clone()));
        Some(found)
    }

    /// The backlinks pane: notes linking to this one, then unlinked mentions.
    pub(in crate::desktop) fn backlinks_pane(
        &mut self,
        ui: &mut egui::Ui,
        host: Host,
        note: Option<String>,
    ) {
        let ctx = ui.ctx().clone();
        let Some(s) = self.snapshot.clone() else {
            return;
        };
        let Some(id) = self.pane_note(note) else {
            chrome::note(ui, "Open a note to see what links to it.");
            return;
        };
        let title = s.note(&id).map(|n| n.title.clone()).unwrap_or_default();
        let mut view = self.nav.links.views.entry(host).or_default().clone();
        let mut list: Vec<Source> = cached_sources(&ctx, &s, &id).as_ref().clone();
        let find = ctx
            .data(|d| d.get_temp::<bool>(egui::Id::new(("nav_find_mentions", &id))))
            .unwrap_or(false);
        let unlinked = self.unlinked_of(&s, &id, find);
        ui.label(
            RichText::new(format!("Backlinks for {title}"))
                .size(if matches!(host, Host::Tab(_)) {
                    18.0
                } else {
                    13.5
                })
                .color(ink()),
        );
        let linked_count: usize = list.iter().map(|src| src.links.len()).sum();
        let counts = format!(
            "{} · {}",
            plural(linked_count, "linked mention", "linked mentions"),
            match &unlinked {
                Some(u) => plural(u.len(), "unlinked mention", "unlinked mentions"),
                None => "unlinked mentions not searched".into(),
            }
        );
        chrome::note(ui, &counts);
        ui.add_space(4.0);
        controls(ui, &mut view, "backlinks");
        list.retain(|src| passes(&view.filter, src));
        order_by(&ctx, &mut list, |src| src.path.as_str(), view.sort);
        let settings = self.notebook_settings.settings.panes.clone();
        let mut asks = Vec::new();
        let mut search_mentions = false;
        egui::ScrollArea::vertical()
            .id_salt(("nav_backlinks", host))
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.add_space(4.0);
                ui.label(RichText::new(format!("Linked mentions ({linked_count})")).size(12.5).color(muted()));
                if list.is_empty() {
                    chrome::note(ui, if view.filter.trim().is_empty() { "No notes link here yet." } else { "No linked mention matches the filter." });
                }
                for src in list.iter().take(SHOWN) {
                    self.source_rows(ui, &s, src, &view, &settings, "backlinks", &mut asks);
                }
                if list.len() > SHOWN {
                    chrome::note(ui, &format!("{} more; narrow the filter to see them.", list.len() - SHOWN));
                }
                ui.add_space(10.0);
                match &unlinked {
                    None => {
                        ui.label(RichText::new("Unlinked mentions").size(12.5).color(muted()));
                        search_mentions = ui.add(chrome::Action::new("Find unlinked mentions").role(chrome::Role::Quiet).small()).clicked();
                    }
                    Some(found) => {
                        let shown: Vec<&Mention> = found
                            .iter()
                            .filter(|m| {
                                let f = view.filter.trim().to_lowercase();
                                f.is_empty()
                                    || m.excerpt.to_lowercase().contains(&f)
                                    || s.note(&m.source_id).is_ok_and(|n| n.title.to_lowercase().contains(&f) || n.path.to_lowercase().contains(&f))
                            })
                            .collect();
                        ui.label(RichText::new(format!("Unlinked mentions ({})", found.len())).size(12.5).color(muted()));
                        if shown.is_empty() {
                            chrome::note(ui, "No other note names this one without linking it.");
                        }
                        for m in shown {
                            let Ok(n) = s.note(&m.source_id) else { continue };
                            ui.push_id(("unlinked", &n.id), |ui| {
                                ui.horizontal(|ui| {
                                    let row = ui.add(egui::Button::new(RichText::new(&n.title).size(13.5).color(blue())).frame(false));
                                    hover::source(&row, &n.id, "backlinks", &settings);
                                    if row.clicked() {
                                        asks.push(Ask::Open { id: n.id.clone(), new_tab: ui.input(|i| i.modifiers.command) });
                                    }
                                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                        let link = ui.add(chrome::Action::new("Link").role(chrome::Role::Secondary).small().tooltip("Turn the first mention into a link to this note"));
                                        let name = format!("Link mention in {}", n.title);
                                        link.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, &name));
                                        if link.clicked() {
                                            asks.push(Ask::LinkIncoming { source: n.id.clone(), target: id.clone(), range: m.ranges[0].clone() });
                                        }
                                    });
                                });
                                if !view.collapsed {
                                    ui.add(egui::Label::new(RichText::new(&m.excerpt).size(12.0).color(muted())).wrap());
                                }
                                ui.add_space(4.0);
                            });
                        }
                    }
                }
            });
        if search_mentions {
            ctx.data_mut(|d| d.insert_temp(egui::Id::new(("nav_find_mentions", &id)), true));
        }
        self.nav.links.views.insert(host, view);
        self.nav.asks.extend(asks);
    }

    /// One linking note: its title (opens it) and its linking lines.
    #[allow(clippy::too_many_arguments)]
    fn source_rows(
        &self,
        ui: &mut egui::Ui,
        s: &Snapshot,
        src: &Source,
        view: &LinkView,
        settings: &crate::panes::PaneSettings,
        source: &'static str,
        asks: &mut Vec<Ask>,
    ) {
        ui.push_id(("linked_source", &src.id), |ui| {
            ui.horizontal(|ui| {
                let row = ui.add(
                    egui::Button::new(RichText::new(&src.title).size(14.0).color(blue()))
                        .frame(false),
                );
                hover::source(&row, &src.id, source, settings);
                if row.clicked() {
                    asks.push(Ask::Open {
                        id: src.id.clone(),
                        new_tab: ui.input(|i| i.modifiers.command),
                    });
                }
                if src.links.len() > 1 {
                    ui.label(
                        RichText::new(format!("{}", src.links.len()))
                            .size(11.5)
                            .color(muted()),
                    );
                }
            });
            if view.collapsed {
                return;
            }
            ui.label(RichText::new(&src.path).size(11.0).color(muted()));
            for (excerpt, line) in src.links.iter().take(5) {
                if view.context {
                    let text = s.note(&src.id).map(|n| n.text.as_str()).unwrap_or("");
                    for (n, l) in crate::panes::context_lines(text, *line, AROUND, 160) {
                        let color = if n == *line { ink() } else { muted() };
                        ui.add(
                            egui::Label::new(
                                RichText::new(format!("{n}  {l}")).size(12.0).color(color),
                            )
                            .wrap(),
                        );
                    }
                    ui.add_space(2.0);
                } else {
                    ui.add(
                        egui::Label::new(RichText::new(excerpt).size(12.0).color(muted())).wrap(),
                    );
                }
            }
            ui.add_space(6.0);
        });
    }

    /// The outgoing links pane: this note's links, then notes it names
    /// without linking them.
    pub(in crate::desktop) fn outgoing_pane(
        &mut self,
        ui: &mut egui::Ui,
        host: Host,
        note: Option<String>,
    ) {
        let ctx = ui.ctx().clone();
        let Some(s) = self.snapshot.clone() else {
            return;
        };
        let Some(id) = self.pane_note(note) else {
            chrome::note(ui, "Open a note to see its links.");
            return;
        };
        let title = s.note(&id).map(|n| n.title.clone()).unwrap_or_default();
        let mut view = self.nav.links.views.entry(host).or_default().clone();
        let links: Vec<_> = s
            .neighbors(&id, false)
            .unwrap_or_default()
            .into_iter()
            .filter(|c| c.target_file.is_none())
            .cloned()
            .collect();
        let find = ctx
            .data(|d| d.get_temp::<bool>(egui::Id::new(("nav_find_outgoing", &id))))
            .unwrap_or(false);
        let mentions = self.outgoing_of(&s, &id, find);
        ui.label(
            RichText::new(format!("Outgoing links of {title}"))
                .size(if matches!(host, Host::Tab(_)) {
                    18.0
                } else {
                    13.5
                })
                .color(ink()),
        );
        chrome::note(
            ui,
            &format!(
                "{} · {}",
                plural(links.len(), "link", "links"),
                match &mentions {
                    Some(m) => plural(m.len(), "unlinked mention", "unlinked mentions"),
                    None => "unlinked mentions not searched".into(),
                }
            ),
        );
        ui.add_space(4.0);
        controls(ui, &mut view, "outgoing links");
        let f = view.filter.trim().to_lowercase();
        let settings = self.notebook_settings.settings.panes.clone();
        let clean = self.buffers.get(&id).is_none_or(|b| !b.dirty());
        let mut asks = Vec::new();
        let mut search = false;
        egui::ScrollArea::vertical()
            .id_salt(("nav_outgoing", host))
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.add_space(4.0);
                ui.label(
                    RichText::new(format!("Links ({})", links.len()))
                        .size(12.5)
                        .color(muted()),
                );
                let mut rows: Vec<(String, Option<String>, String, String)> = links
                    .iter()
                    .map(|c| {
                        let target = c.target_id.as_ref().and_then(|t| s.note(t).ok());
                        (
                            target.map_or_else(|| c.target_text.clone(), |n| n.title.clone()),
                            target.map(|n| n.id.clone()),
                            target.map_or_else(String::new, |n| n.path.clone()),
                            super::super::reader::excerpt_text(&c.excerpt),
                        )
                    })
                    .filter(|(t, _, p, e)| {
                        f.is_empty()
                            || t.to_lowercase().contains(&f)
                            || p.to_lowercase().contains(&f)
                            || e.to_lowercase().contains(&f)
                    })
                    .collect();
                if view.sort != ResultSort::Relevance {
                    order_by(&ctx, &mut rows, |r| r.2.as_str(), view.sort);
                }
                for (k, (title, target, path, excerpt)) in rows.iter().take(SHOWN).enumerate() {
                    ui.push_id(("outgoing_link", k), |ui| {
                        match target {
                            Some(t) => {
                                let row = ui.add(
                                    egui::Button::new(
                                        RichText::new(title).size(14.0).color(blue()),
                                    )
                                    .frame(false),
                                );
                                hover::source(&row, t, "outgoing", &settings);
                                if row.clicked() {
                                    asks.push(Ask::Open {
                                        id: t.clone(),
                                        new_tab: ui.input(|i| i.modifiers.command),
                                    });
                                }
                            }
                            None => {
                                ui.label(RichText::new(title).size(14.0).color(ink()));
                                ui.label(RichText::new("Not created yet").size(11.0).color(red()));
                            }
                        }
                        if !view.collapsed {
                            if !path.is_empty() {
                                ui.label(RichText::new(path).size(11.0).color(muted()));
                            }
                            ui.add(
                                egui::Label::new(RichText::new(excerpt).size(12.0).color(muted()))
                                    .wrap(),
                            );
                        }
                        ui.add_space(4.0);
                    });
                }
                ui.add_space(10.0);
                match &mentions {
                    None => {
                        ui.label(RichText::new("Unlinked mentions").size(12.5).color(muted()));
                        search = ui
                            .add(
                                chrome::Action::new("Find unlinked mentions")
                                    .role(chrome::Role::Quiet)
                                    .small(),
                            )
                            .clicked();
                    }
                    Some(found) => {
                        ui.label(
                            RichText::new(format!("Unlinked mentions ({})", found.len()))
                                .size(12.5)
                                .color(muted()),
                        );
                        if found.is_empty() {
                            chrome::note(ui, "This note names no other note without linking it.");
                        }
                        for m in found.iter() {
                            let Ok(n) = s.note(&m.target_id) else {
                                continue;
                            };
                            if !f.is_empty()
                                && !n.title.to_lowercase().contains(&f)
                                && !m.excerpt.to_lowercase().contains(&f)
                            {
                                continue;
                            }
                            ui.push_id(("outgoing_mention", &n.id), |ui| {
                                ui.horizontal(|ui| {
                                    let row = ui.add(
                                        egui::Button::new(
                                            RichText::new(&n.title).size(13.5).color(blue()),
                                        )
                                        .frame(false),
                                    );
                                    hover::source(&row, &n.id, "outgoing", &settings);
                                    if row.clicked() {
                                        asks.push(Ask::Open {
                                            id: n.id.clone(),
                                            new_tab: ui.input(|i| i.modifiers.command),
                                        });
                                    }
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            let link = ui.add_enabled(
                                                clean,
                                                chrome::Action::new("Link")
                                                    .role(chrome::Role::Secondary)
                                                    .small()
                                                    .tooltip(
                                                        "Link the first mention (one step to undo)",
                                                    ),
                                            );
                                            let name = format!("Link {}", n.title);
                                            link.widget_info(|| {
                                                egui::WidgetInfo::labeled(
                                                    egui::WidgetType::Button,
                                                    clean,
                                                    &name,
                                                )
                                            });
                                            if link.clicked() {
                                                asks.push(Ask::LinkOutgoing {
                                                    source: id.clone(),
                                                    target: n.id.clone(),
                                                    range: m.ranges[0].clone(),
                                                });
                                            }
                                        },
                                    );
                                });
                                if !view.collapsed {
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(&m.excerpt).size(12.0).color(muted()),
                                        )
                                        .wrap(),
                                    );
                                }
                                ui.add_space(4.0);
                            });
                        }
                        if !clean {
                            chrome::note(ui, "Save this note to link its mentions.");
                        }
                    }
                }
            });
        if search {
            ctx.data_mut(|d| d.insert_temp(egui::Id::new(("nav_find_outgoing", &id)), true));
        }
        self.nav.links.views.insert(host, view);
        self.nav.asks.extend(asks);
    }

    /// Link the mention at `range` in `source` to `target`: one guarded,
    /// revision-checked save of `source`.
    pub(in crate::desktop) fn link_incoming(
        &mut self,
        ctx: &egui::Context,
        source: &str,
        target: &str,
        range: Range<usize>,
    ) {
        if self.current.as_deref() == Some(target) {
            self.link_mention_in(ctx, source, range);
            return;
        }
        let (Some(s), Some(v)) = (self.snapshot.clone(), self.vault.clone()) else {
            return;
        };
        if self.busy.is_some() {
            self.notice = Some("Wait for the current operation to finish.".into());
            return;
        }
        let Ok(note) = s.note(source) else {
            return;
        };
        if self.buffers.get(source).is_some_and(EditBuffer::dirty) {
            self.notice = Some(format!("Save your writing in {} first.", note.title));
            return;
        }
        let Some(text) = crate::mentions::link_mention(&s, source, target, range) else {
            self.notice = Some(format!(
                "Could not make an unambiguous link from {}.",
                note.title
            ));
            return;
        };
        let (source, revision, title) =
            (source.to_owned(), note.revision.clone(), note.title.clone());
        self.job(ctx, "Linking", move || {
            AppEvent::FileOp(super::super::file_ops::Outcome::Linked {
                result: v
                    .save_and_snapshot(&source, &revision, &text)
                    .map(|(_, s)| s),
                title,
            })
        });
    }

    /// Link the mention of `target` at `range` in `source` (the note being
    /// written): one undoable edit of its text.
    pub(in crate::desktop) fn link_outgoing(
        &mut self,
        ctx: &egui::Context,
        source: &str,
        target: &str,
        range: Range<usize>,
    ) {
        let Some(s) = self.snapshot.clone() else {
            return;
        };
        let Some(b) = self.buffers.get(source) else {
            return;
        };
        let Ok(note) = s.note(source) else {
            return;
        };
        if b.dirty() || b.text != note.text {
            self.notice =
                Some("Save this note first; its links are found in the saved text.".into());
            return;
        }
        let Some(text) = crate::mentions::link_mention(&s, source, target, range.clone()) else {
            self.notice = Some("Could not make an unambiguous link to that note.".into());
            return;
        };
        // The caret after the new link.
        let grown = text.len() - note.text.len();
        let end = range.end + grown;
        let caret = text[..end.min(text.len())].chars().count();
        self.apply_edit(
            ctx,
            source,
            super::super::format::Edit {
                text,
                selection: (caret, caret),
            },
        );
    }

    // ------------------------------------------------------------ hooks

    /// Read view hook: linked mentions under the note, when the setting asks.
    pub(in crate::desktop) fn backlinks_in_document(&mut self, ui: &mut egui::Ui, id: &str) {
        if !self.notebook_settings.settings.panes.backlinks_in_document {
            return;
        }
        let Some(s) = self.snapshot.clone() else {
            return;
        };
        let list = cached_sources(ui.ctx(), &s, id);
        ui.add_space(28.0);
        ui.separator();
        ui.add_space(6.0);
        let count: usize = list.iter().map(|src| src.links.len()).sum();
        ui.label(
            RichText::new(format!("Linked mentions ({count})"))
                .size(15.0)
                .color(ink()),
        );
        if list.is_empty() {
            chrome::note(ui, "No notes link here yet.");
            return;
        }
        let view = LinkView::default();
        let settings = self.notebook_settings.settings.panes.clone();
        let mut asks = Vec::new();
        for src in list.iter().take(SHOWN) {
            self.source_rows(ui, &s, src, &view, &settings, "backlinks", &mut asks);
        }
        self.nav.asks.extend(asks);
    }
}

/// Rail hook: the "Linked from" controls; filters and sorts `links`.
pub(in crate::desktop) fn rail_options(
    ui: &mut egui::Ui,
    s: &Snapshot,
    links: &mut Vec<&crate::Connection>,
    view: &mut LinkView,
) {
    controls(ui, view, "linked from");
    let f = view.filter.trim().to_lowercase();
    if !f.is_empty() {
        links.retain(|c| {
            s.note(&c.source_id).is_ok_and(|n| {
                n.title.to_lowercase().contains(&f) || n.path.to_lowercase().contains(&f)
            }) || c.excerpt.to_lowercase().contains(&f)
        });
    }
    let ctx = ui.ctx().clone();
    let mut keyed: Vec<(String, &crate::Connection)> = links
        .iter()
        .map(|c| {
            (
                s.note(&c.source_id)
                    .map(|n| n.path.clone())
                    .unwrap_or_default(),
                *c,
            )
        })
        .collect();
    order_by(&ctx, &mut keyed, |k| k.0.as_str(), view.sort);
    *links = keyed.into_iter().map(|(_, c)| c).collect();
}

/// Rail hook: a link's lines under "Linked from". Returns whether the
/// rail should draw its own excerpt (false: folded, or drawn here).
pub(in crate::desktop) fn rail_lines(
    ui: &mut egui::Ui,
    s: &Snapshot,
    c: &crate::Connection,
    view: &LinkView,
) -> bool {
    if view.collapsed {
        return false;
    }
    if !view.context {
        return true;
    }
    let text = s.note(&c.source_id).map(|n| n.text.as_str()).unwrap_or("");
    for (n, l) in crate::panes::context_lines(text, c.line, AROUND, 160) {
        let color = if n == c.line { ink() } else { muted() };
        ui.add(egui::Label::new(RichText::new(format!("{n}  {l}")).size(12.0).color(color)).wrap());
    }
    false
}
