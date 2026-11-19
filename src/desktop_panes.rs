//! Session slice: panes and tab bars in the document area, and the views
//! tabs add beyond the app's own (the new-tab page, search results, the
//! trail, an outline, connections). The focused pane's live tab is drawn
//! by the document area itself; other panes draw their tab here: a note
//! (the older split view, `desktop_split.rs`), a graph of its own, a card
//! for a canvas or table (one shows at a time), or one of these pages.
use super::chrome::{self, Action, Icon, Role};
use super::workbench_view::{change, model, Act, Pending};
use super::*;
use crate::workbench::{Area, Axis, NoteMode, Tab, View, Workbench, MIN_RATIO};

/// Panes smaller than this show only the focused one.
const MIN_PANE: Vec2 = Vec2::new(240.0, 150.0);
/// Rows a page lists at most.
const MAX_ROWS: usize = 50;

fn area(r: egui::Rect) -> Area {
    Area {
        x: r.left(),
        y: r.top(),
        w: r.width(),
        h: r.height(),
    }
}
fn rect(a: Area) -> egui::Rect {
    egui::Rect::from_min_size(egui::pos2(a.x, a.y), Vec2::new(a.w, a.h))
}

impl NoteLabApp {
    /// A tab's name in its tab bar.
    pub(super) fn tab_title(&self, view: &View) -> String {
        let note = |id: &str| {
            self.snapshot
                .as_ref()
                .and_then(|s| s.note(id).ok())
                .map(|n| n.title.clone())
                .or_else(|| self.buffers.get(id).map(|b| b.title.clone()))
                .unwrap_or_else(|| "Missing note".into())
        };
        let stem = |path: &str, ext: &str| {
            path.rsplit('/')
                .next()
                .unwrap_or(path)
                .trim_end_matches(ext)
                .to_owned()
        };
        match view {
            View::Note { id, .. } => note(id),
            View::Graph { local: false, .. } => "Graph".into(),
            View::Graph { local: true, .. } => "Local graph".into(),
            View::Canvas { path } => stem(path, ".canvas"),
            View::Table { base: None } => "Properties table".into(),
            View::Table { base: Some(path) } => stem(path, ".base"),
            View::Search { query } if query.trim().is_empty() => "Search".into(),
            View::Search { query } => {
                format!("Search: {}", query.chars().take(40).collect::<String>())
            }
            View::Trail => "Trail".into(),
            View::Outline { .. } => "Outline".into(),
            View::Connections { .. } => "Connections".into(),
            // Panes slice.
            View::Pane { kind, .. } => kind.title().into(),
            View::Empty => "New tab".into(),
        }
    }

    /// The document area's panes: secondary panes are drawn here, then the
    /// focused pane's tab bar. Returns the area for the live tab's content,
    /// or `None` when a page drew it already.
    pub(super) fn pane_frame(&mut self, ui: &mut egui::Ui) -> Option<egui::Ui> {
        let ctx = ui.ctx().clone();
        let wb = model(&ctx);
        let full = ui.max_rect();
        self.workbench.slots.clear();
        self.workbench.pane_rects.clear();
        let mut areas: Vec<(u64, egui::Rect)> = wb
            .areas(area(full))
            .into_iter()
            .map(|(id, a)| (id, rect(a)))
            .collect();
        let fits = areas
            .iter()
            .all(|(_, r)| r.width() >= MIN_PANE.x && r.height() >= MIN_PANE.y);
        let solo = self.focus || areas.len() < 2 || !fits;
        if solo {
            areas = vec![(wb.focused, full)];
        } else {
            self.pane_dividers(ui, &wb, full);
        }
        let mut live = full;
        for (pane, r) in &areas {
            // Leave the borders to the dividers.
            let r = egui::Rect::from_min_max(
                egui::pos2(
                    r.left()
                        + if r.left() > full.left() + 1.0 {
                            4.0
                        } else {
                            0.0
                        },
                    r.top() + if r.top() > full.top() + 1.0 { 4.0 } else { 0.0 },
                ),
                egui::pos2(
                    r.right()
                        - if r.right() < full.right() - 1.0 {
                            4.0
                        } else {
                            0.0
                        },
                    r.bottom()
                        - if r.bottom() < full.bottom() - 1.0 {
                            4.0
                        } else {
                            0.0
                        },
                ),
            );
            self.workbench.pane_rects.push((*pane, r));
            if *pane == wb.focused {
                live = r;
                continue;
            }
            let inner = r.shrink2(Vec2::new(10.0, 4.0));
            let mut child = ui.new_child(
                egui::UiBuilder::new()
                    .max_rect(inner)
                    .id_salt(("pane", *pane))
                    .layout(egui::Layout::top_down(egui::Align::Min)),
            );
            child.set_clip_rect(inner.intersect(ui.clip_rect()));
            self.secondary_pane(&mut child, *pane);
        }
        let mut child = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(live)
                .id_salt("live_pane")
                .layout(*ui.layout()),
        );
        child.set_clip_rect(live.intersect(ui.clip_rect()));
        if !solo {
            // The focused pane: a quiet accent along its top.
            ui.painter().hline(
                live.x_range(),
                live.top() + 1.0,
                egui::Stroke::new(2.0, theme::blue().gamma_multiply(0.6)),
            );
        }
        self.tab_bar(&mut child, wb.focused, true);
        let page = wb
            .live()
            .filter(|t| {
                t.view.special()
                    && self
                        .workbench
                        .seen_tab
                        .as_ref()
                        .is_some_and(|(id, _)| *id == t.id)
            })
            .cloned();
        if let Some(tab) = page {
            self.special_view(&mut child, wb.focused, &tab, true);
            return None;
        }
        Some(child)
    }

    /// Borders between panes: drag (or focus and use the arrow keys) to resize.
    fn pane_dividers(&mut self, ui: &mut egui::Ui, wb: &Workbench, full: egui::Rect) {
        let ctx = ui.ctx().clone();
        for (k, d) in wb.dividers(area(full)).into_iter().enumerate() {
            let a = rect(d.area);
            let r = d.ratio.clamp(MIN_RATIO, 1.0 - MIN_RATIO);
            let (line, handle, cursor) = match d.axis {
                Axis::Row => {
                    let x = a.left() + a.width() * r;
                    (
                        [egui::pos2(x, a.top()), egui::pos2(x, a.bottom())],
                        egui::Rect::from_center_size(
                            egui::pos2(x, a.center().y),
                            Vec2::new(8.0, a.height()),
                        ),
                        egui::CursorIcon::ResizeHorizontal,
                    )
                }
                Axis::Column => {
                    let y = a.top() + a.height() * r;
                    (
                        [egui::pos2(a.left(), y), egui::pos2(a.right(), y)],
                        egui::Rect::from_center_size(
                            egui::pos2(a.center().x, y),
                            Vec2::new(a.width(), 8.0),
                        ),
                        egui::CursorIcon::ResizeVertical,
                    )
                }
            };
            let response = ui.interact(
                handle,
                ui.id().with(("pane_divider", k)),
                egui::Sense::click_and_drag(),
            );
            response.widget_info(|| {
                egui::WidgetInfo::labeled(egui::WidgetType::Other, true, "Resize panes")
            });
            let active = response.hovered() || response.dragged() || response.has_focus();
            if active {
                ctx.set_cursor_icon(cursor);
            }
            ui.painter().line_segment(
                line,
                egui::Stroke::new(
                    if active { 2.0 } else { 1.0 },
                    if response.has_focus() {
                        theme::focus()
                    } else if active {
                        theme::blue()
                    } else {
                        theme::rule()
                    },
                ),
            );
            let mut next = None;
            if response.dragged() {
                if let Some(p) = ctx.pointer_interact_pos() {
                    next = Some(match d.axis {
                        Axis::Row => (p.x - a.left()) / a.width().max(1.0),
                        Axis::Column => (p.y - a.top()) / a.height().max(1.0),
                    });
                }
            }
            if response.has_focus() {
                let (less, more) = match d.axis {
                    Axis::Row => (egui::Key::ArrowLeft, egui::Key::ArrowRight),
                    Axis::Column => (egui::Key::ArrowUp, egui::Key::ArrowDown),
                };
                if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, less)) {
                    next = Some(r - 0.05);
                } else if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, more)) {
                    next = Some(r + 0.05);
                }
            }
            if let Some(ratio) = next {
                change(&ctx, |w| w.resize(&d.path, ratio));
            }
        }
    }

    /// A pane other than the focused one. A click on its own background
    /// focuses it; links and writing inside it act there.
    fn secondary_pane(&mut self, ui: &mut egui::Ui, pane: u64) {
        let ctx = ui.ctx().clone();
        let background = ui.interact(
            ui.max_rect(),
            ui.id().with("focus_pane"),
            egui::Sense::click(),
        );
        background.widget_info(|| {
            egui::WidgetInfo::labeled(egui::WidgetType::Button, true, "Focus this pane")
        });
        self.tab_bar(ui, pane, false);
        let wb = model(&ctx);
        let Some(p) = wb.pane(pane) else {
            return;
        };
        let Some(tab) = p.active_tab().cloned() else {
            return;
        };
        match &tab.view {
            View::Note { .. } => self.note_pane(ui, pane, &tab),
            View::Graph { .. } => self.graph_pane(ui, pane, &tab, p.linked),
            View::Canvas { .. } | View::Table { .. } => self.parked_card(ui, pane, &tab),
            _ => self.special_view(ui, pane, &tab, false),
        }
        if background.clicked() {
            self.workbench.pending.push(Pending::Focus(pane));
        }
    }

    /// A pane's tab bar: shown always, or with two or more tabs (settings).
    /// Tabs open on click, close with their ×, reorder or move to another
    /// pane by dragging, and have a menu on right-click.
    pub(super) fn tab_bar(&mut self, ui: &mut egui::Ui, pane: u64, focused: bool) {
        let ctx = ui.ctx().clone();
        let wb = model(&ctx);
        let Some(p) = wb.pane(pane).cloned() else {
            return;
        };
        let always = self.notebook_settings.settings.tabs.tab_bar == "always";
        if p.tabs.len() < 2 && !always {
            return;
        }
        let mut pick = None;
        let mut close = None;
        let mut chosen = None;
        let mut new = false;
        let width = ui.available_width();
        let each = ((width - 48.0) / p.tabs.len() as f32).clamp(90.0, 200.0);
        egui::ScrollArea::horizontal()
            .id_salt(("tab_strip", pane))
            .auto_shrink([false, true])
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 2.0;
                    ui.add_space(8.0);
                    for (at, tab) in p.tabs.iter().enumerate() {
                        let title = self.tab_title(&tab.view);
                        let dirty = matches!(&tab.view, View::Note { id, .. }
                            if self.buffers.get(id).is_some_and(EditBuffer::dirty));
                        let active = at == p.active;
                        let (rect, response) = ui.allocate_exact_size(
                            Vec2::new(each, 30.0),
                            egui::Sense::click_and_drag(),
                        );
                        let name = if tab.pinned {
                            format!("{title} tab, pinned")
                        } else {
                            format!("{title} tab")
                        };
                        response.widget_info(|| {
                            egui::WidgetInfo::selected(
                                egui::WidgetType::Button,
                                true,
                                active,
                                &name,
                            )
                        });
                        self.workbench.slots.push((pane, at, rect));
                        // Panes slice: a note tab previews its note.
                        if let View::Note { id, .. } = &tab.view {
                            super::nav::hover::source(
                                &response,
                                id,
                                "tabs",
                                &self.notebook_settings.settings.panes,
                            );
                        }
                        let painter = ui.painter_at(rect);
                        let body = rect.shrink2(Vec2::new(0.0, 2.0));
                        if active {
                            painter.rect_filled(
                                body,
                                6.0,
                                if focused {
                                    theme::surface()
                                } else {
                                    theme::hover()
                                },
                            );
                            painter.rect_stroke(
                                body,
                                6.0,
                                egui::Stroke::new(1.0, theme::rule()),
                                egui::StrokeKind::Inside,
                            );
                        } else if response.hovered() {
                            painter.rect_filled(body, 6.0, theme::hover());
                        }
                        if response.has_focus() {
                            painter.rect_stroke(
                                body,
                                6.0,
                                egui::Stroke::new(2.0, theme::focus()),
                                egui::StrokeKind::Inside,
                            );
                        }
                        let mut job = egui::text::LayoutJob::simple_singleline(
                            format!("{}{title}", if dirty { "• " } else { "" }),
                            egui::FontId::proportional(13.0),
                            if active { ink() } else { muted() },
                        );
                        job.wrap.max_width = (each - 40.0).max(10.0);
                        job.wrap.max_rows = 1;
                        job.wrap.break_anywhere = true;
                        let galley = ui.fonts(|f| f.layout_job(job));
                        painter.galley(
                            egui::pos2(rect.left() + 10.0, rect.center().y - galley.size().y / 2.0),
                            galley,
                            ink(),
                        );
                        let corner = egui::pos2(rect.right() - 14.0, rect.center().y);
                        if tab.pinned {
                            // A pin: its head and point.
                            let stroke = egui::Stroke::new(1.3, muted());
                            painter.circle_filled(corner - Vec2::new(0.0, 2.5), 3.0, muted());
                            painter.line_segment(
                                [corner + Vec2::new(0.0, 0.5), corner + Vec2::new(0.0, 6.0)],
                                stroke,
                            );
                        } else {
                            let close_rect =
                                egui::Rect::from_center_size(corner, Vec2::splat(16.0));
                            let x = ui.interact(
                                close_rect,
                                ui.id().with(("close_tab", pane, at)),
                                egui::Sense::click(),
                            );
                            x.widget_info(|| {
                                egui::WidgetInfo::labeled(
                                    egui::WidgetType::Button,
                                    true,
                                    format!("Close {title}"),
                                )
                            });
                            if response.hovered() || x.hovered() || active {
                                let c = close_rect.center();
                                let stroke = egui::Stroke::new(
                                    1.3,
                                    if x.hovered() { ink() } else { muted() },
                                );
                                painter.line_segment(
                                    [c - Vec2::splat(3.5), c + Vec2::splat(3.5)],
                                    stroke,
                                );
                                painter.line_segment(
                                    [c + Vec2::new(-3.5, 3.5), c + Vec2::new(3.5, -3.5)],
                                    stroke,
                                );
                            }
                            if x.clicked() {
                                close = Some(at);
                            }
                        }
                        if response.clicked() && close.is_none() {
                            pick = Some(at);
                        }
                        if response.dragged() {
                            ctx.set_cursor_icon(egui::CursorIcon::Grabbing);
                            if let Some(at) = ctx.pointer_interact_pos() {
                                egui::Area::new(egui::Id::new("tab_drag_ghost"))
                                    .order(egui::Order::Tooltip)
                                    .fixed_pos(at + Vec2::new(10.0, 8.0))
                                    .interactable(false)
                                    .show(&ctx, |ui| {
                                        chrome::dialog_frame(ui.style())
                                            .inner_margin(egui::Margin::symmetric(10, 4))
                                            .show(ui, |ui| {
                                                ui.label(RichText::new(&title).size(13.0));
                                            });
                                    });
                            }
                        }
                        if response.drag_stopped() {
                            if let Some(at) = ctx.pointer_interact_pos() {
                                self.workbench.dropped = Some((tab.id, at));
                            }
                        }
                        let pinned = tab.pinned;
                        response.context_menu(|ui| {
                            let mut item = |ui: &mut egui::Ui, label: &str, act: Act| {
                                if ui.button(label).clicked() {
                                    chosen = Some((act, at));
                                    ui.close_menu();
                                }
                            };
                            item(ui, "Close", Act::Close);
                            item(ui, "Close others", Act::CloseOthers);
                            item(ui, "Close tabs to the right", Act::CloseRight);
                            item(ui, "Close all", Act::CloseAll);
                            ui.separator();
                            item(ui, if pinned { "Unpin" } else { "Pin" }, Act::Pin);
                            item(ui, "Duplicate tab", Act::Duplicate);
                            item(ui, "Open in right split", Act::OpenRight);
                            item(ui, "Move to new window", Act::MoveToWindow);
                            ui.separator();
                            item(ui, "Copy path", Act::CopyPath);
                            item(ui, "Reveal in sidebar", Act::Reveal);
                            item(ui, "Bookmark", Act::Bookmark);
                            ui.separator();
                            item(
                                ui,
                                if p.linked {
                                    "Unlink this pane"
                                } else {
                                    "Link with active pane"
                                },
                                Act::Link,
                            );
                        });
                    }
                    ui.add_space(4.0);
                    if chrome::icon_button(ui, Icon::Plus, "New tab").clicked() {
                        new = true;
                    }
                });
            });
        let pending = &mut self.workbench.pending;
        if let Some(at) = close {
            pending.push(Pending::Act(Act::Close, Some((pane, at))));
        } else if let Some(at) = pick {
            pending.push(Pending::Pick(pane, at));
        }
        if let Some((act, at)) = chosen {
            pending.push(Pending::Act(act, Some((pane, at))));
        }
        if new {
            pending.push(Pending::NewTab(pane));
        }
    }

    /// A graph in a pane of its own (often a local graph linked to the
    /// active pane). Choosing a note shows it in the focused pane.
    fn graph_pane(&mut self, ui: &mut egui::Ui, pane: u64, tab: &Tab, linked: bool) {
        let ctx = ui.ctx().clone();
        let View::Graph { local, note } = &tab.view else {
            return;
        };
        let Some(s) = self.snapshot.clone() else {
            return;
        };
        let note = note
            .clone()
            .filter(|n| s.note(n).is_ok())
            .or_else(|| self.current.clone());
        let title = note
            .as_deref()
            .and_then(|n| s.note(n).ok())
            .map(|n| n.title.clone())
            .unwrap_or_default();
        let mut close = false;
        ui.horizontal(|ui| {
            let heading = if *local {
                format!("Local graph of {title}")
            } else {
                "Graph".to_owned()
            };
            ui.add(
                egui::Label::new(RichText::new(heading).size(14.0).strong().color(ink()))
                    .truncate(),
            );
            if linked {
                ui.label(RichText::new("Linked").size(11.5).color(muted()));
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                close = chrome::icon_button(ui, Icon::Close, "Close this pane").clicked();
            });
        });
        if close {
            change(&ctx, |w| w.close_pane(pane));
            return;
        }
        let Some(note) = note else {
            chrome::note(ui, "Open a note to see its graph.");
            return;
        };
        let mut preferences = self.graph_canvas.preferences();
        preferences.local = *local;
        let graph = self
            .workbench
            .graphs
            .entry(pane)
            .or_insert_with(|| GraphCanvas::from_preferences(&preferences));
        graph.set_local(*local);
        let action = ui
            .push_id(("pane_graph", pane), |ui| graph.show(ui, &s, &note, true))
            .inner;
        let now_local = graph.is_local();
        if now_local != *local {
            let view = View::Graph {
                local: now_local,
                note: Some(note.clone()),
            };
            change(&ctx, |w| {
                if let Some((p, at)) = w.find(tab.id) {
                    if let Some(t) = w.pane_mut(p).and_then(|p| p.tabs.get_mut(at)) {
                        t.view = view;
                    }
                }
            });
        }
        if let Some(a) = action.filter(|a| a.file.is_none()) {
            self.workbench.pending.push(Pending::Select(a.note_id));
        }
    }

    /// A canvas or table in a pane other than the focused one: one shows
    /// at a time, so this pane offers to show it.
    fn parked_card(&mut self, ui: &mut egui::Ui, pane: u64, tab: &Tab) {
        let title = self.tab_title(&tab.view);
        ui.add_space(24.0);
        ui.label(RichText::new(&title).size(17.0).color(ink()));
        ui.add_space(4.0);
        chrome::note(
            ui,
            "Canvases and tables show in one pane at a time: the focused one.",
        );
        ui.add_space(8.0);
        let show = ui.add(Action::new("Show here").small());
        show.widget_info(|| {
            egui::WidgetInfo::labeled(egui::WidgetType::Button, true, format!("Show {title} here"))
        });
        if show.clicked() {
            self.workbench.pending.push(Pending::Focus(pane));
        }
    }

    /// A page the session slice draws: the new-tab page, search results,
    /// the trail, an outline or connections.
    pub(super) fn special_view(&mut self, ui: &mut egui::Ui, pane: u64, tab: &Tab, live: bool) {
        let ctx = ui.ctx().clone();
        let at = model(&ctx)
            .pane(pane)
            .and_then(|p| p.tabs.iter().position(|t| t.id == tab.id))
            .unwrap_or(0);
        egui::ScrollArea::vertical()
            .id_salt(("tab_page", tab.id))
            .auto_shrink([false, false])
            .show(ui, |ui| {
                egui::Frame::NONE
                    .inner_margin(egui::Margin::symmetric(28, 18))
                    .show(ui, |ui| {
                        ui.set_max_width(640.0);
                        match &tab.view {
                            View::Empty => self.new_tab_page(ui, pane, at, tab),
                            // Panes slice: the search and outline panes, and the others.
                            View::Search { query } => self.search_pane(
                                ui,
                                super::nav::Host::Tab(tab.id),
                                Some(query.as_str()),
                            ),
                            View::Trail => self.trail_page(ui, pane, tab, live),
                            View::Outline { note } => self.outline_tab(ui, tab.id, note.clone()),
                            View::Connections { note } => self.connections_page(ui, note.clone()),
                            View::Pane { kind, note } => self.nav_pane(
                                ui,
                                super::nav::Host::Tab(tab.id),
                                *kind,
                                note.clone(),
                            ),
                            _ => {}
                        }
                    });
            });
    }

    fn default_note_view(&self) -> NoteMode {
        if self.notebook_settings.settings.editor.default_view == "write" {
            NoteMode::Write
        } else {
            NoteMode::Read
        }
    }

    /// ⌘T: recent files, and what else this tab can show.
    fn new_tab_page(&mut self, ui: &mut egui::Ui, pane: u64, at: usize, tab: &Tab) {
        ui.label(RichText::new("New tab").size(24.0).color(ink()));
        ui.add_space(4.0);
        chrome::note(ui, "Open a recent note, or choose what this tab shows.");
        ui.add_space(12.0);
        let mut set = None;
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled(
                    self.busy.is_none(),
                    Action::new("New note")
                        .role(Role::Primary)
                        .icon(Icon::Plus)
                        .tooltip("New note (⌘N)"),
                )
                .clicked()
            {
                self.show_new(None, None, None);
            }
            if ui
                .add(Action::new("Search notes").icon(Icon::Search))
                .clicked()
            {
                set = Some(View::Search {
                    query: String::new(),
                });
            }
            if ui.add(Action::new("Open graph")).clicked() {
                set = Some(View::Graph {
                    local: false,
                    note: self.current.clone(),
                });
            }
            if ui
                .add(
                    Action::new("Close tab")
                        .role(Role::Quiet)
                        .tooltip("Close (⌘W)"),
                )
                .clicked()
            {
                self.workbench
                    .pending
                    .push(Pending::Act(Act::Close, Some((pane, at))));
            }
        });
        ui.add_space(18.0);
        ui.label(RichText::new("Recent files").size(14.5).color(ink()));
        ui.add_space(4.0);
        let rows: Vec<(String, String, String)> = self
            .snapshot
            .as_ref()
            .map(|s| {
                self.workbench
                    .recent
                    .iter()
                    .filter_map(|id| s.note(id).ok())
                    .take(10)
                    .map(|n| (n.id.clone(), n.title.clone(), n.path.clone()))
                    .collect()
            })
            .unwrap_or_default();
        if rows.is_empty() {
            chrome::note(ui, "Notes you open show here.");
        }
        let mode = self.default_note_view();
        for (id, title, path) in rows {
            if chrome::list_row(ui, false, &title, &path).clicked() {
                set = Some(View::Note { id, mode });
            }
        }
        if let Some(view) = set {
            self.workbench.pending.push(Pending::SetView(tab.id, view));
        }
    }

    /// The tab's back/forward history, newest first.
    fn trail_page(&mut self, ui: &mut egui::Ui, pane: u64, tab: &Tab, live: bool) {
        ui.label(RichText::new("Trail").size(22.0).color(ink()));
        ui.add_space(4.0);
        chrome::note(
            ui,
            "Where this tab has been. ⌘[ and ⌘] step back and forward.",
        );
        ui.add_space(10.0);
        let entries = if live {
            self.trail.entries()
        } else {
            self.workbench
                .trails
                .get(&tab.id)
                .map(super::trail::Trail::entries)
                .unwrap_or_default()
        };
        if entries.is_empty() {
            chrome::note(ui, "This tab has not shown a note yet.");
        }
        for (i, (id, here)) in entries.iter().enumerate().rev().take(MAX_ROWS) {
            let (title, path) = self
                .snapshot
                .as_ref()
                .and_then(|s| s.note(id).ok())
                .map(|n| (n.title.clone(), n.path.clone()))
                .unwrap_or_else(|| ("Missing note".into(), String::new()));
            let detail = if *here {
                format!("{path} · shown last")
            } else {
                path
            };
            if chrome::list_row(ui, *here, &title, &detail).clicked() {
                self.workbench.pending.push(if live {
                    Pending::Travel(i)
                } else {
                    Pending::Focus(pane)
                });
            }
        }
    }

    /// A note's links, both ways; choosing one shows it in the focused pane.
    fn connections_page(&mut self, ui: &mut egui::Ui, note: Option<String>) {
        let Some(s) = self.snapshot.clone() else {
            return;
        };
        let Some(id) = note
            .or_else(|| self.current.clone())
            .filter(|id| s.note(id).is_ok())
        else {
            chrome::note(ui, "Open a note to see its connections.");
            return;
        };
        let title = s.note(&id).map(|n| n.title.clone()).unwrap_or_default();
        ui.label(
            RichText::new(format!("Connections of {title}"))
                .size(18.0)
                .color(ink()),
        );
        for (incoming, label) in [(true, "Linked from"), (false, "Links in this note")] {
            ui.add_space(10.0);
            ui.label(RichText::new(label).size(12.5).color(muted()));
            let mut links = s.neighbors(&id, incoming).unwrap_or_default();
            links.retain(|c| c.target_file.is_none());
            if links.is_empty() {
                chrome::note(ui, "None yet.");
            }
            for (k, c) in links.iter().take(MAX_ROWS).enumerate() {
                let target = if incoming {
                    Some(c.source_id.as_str())
                } else {
                    c.target_id.as_deref()
                };
                if let Some(n) = target.and_then(|t| s.note(t).ok()) {
                    let row = ui
                        .push_id(("connection_row", incoming, k), |ui| {
                            ui.link(RichText::new(&n.title).size(14.0).color(blue()))
                        })
                        .inner;
                    if row.on_hover_text(&n.path).clicked() {
                        self.workbench.pending.push(Pending::Select(n.id.clone()));
                    }
                } else {
                    ui.label(RichText::new(&c.target_text).size(13.5).color(muted()));
                }
            }
        }
    }
}
