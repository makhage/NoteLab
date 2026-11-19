//! The graph's controls panel (filters, groups, display, layout) and the
//! groups legend on the graph paper. Editing here only changes settings;
//! the filter and group queries run once per change, in `rebuild` and
//! `refresh_groups`, never while a frame is drawn.
use super::filters::{group_color, Outcome};
use super::*;
use crate::graph_preferences::{
    ColorBy, GraphGroup, GroupColor, HubLinks, DEFAULT_HUB_PERCENT, MAX_GROUPS,
};

/// The filter field's placeholder.
pub(super) const FILTER_HINT: &str = "Search, e.g. tag:#idea";
const FILTER_HELP: &str = "Only notes matching this search, and the links between them. Words match titles, paths and text. tag:#name keeps a tag and the tags nested under it; also path:folder, file:name, \"an exact phrase\", -word to leave out, a OR b.";
/// Characters typed at most: four bytes each still fit the stored limits.
const FILTER_CHARS: usize = crate::graph_preferences::MAX_FILTER_BYTES / 4;
const GROUP_CHARS: usize = crate::graph_preferences::MAX_GROUP_QUERY_BYTES / 4;
const TAG_MENU: &str = "Filter by tag…";
/// Tags offered in the tag menu, at most.
const TAGS_LISTED: usize = 200;

enum GroupEdit {
    Up(usize),
    Down(usize),
    Remove(usize),
    Color(usize, GroupColor),
}
#[derive(Clone, Copy)]
enum Glyph {
    Up,
    Down,
    Remove,
}

fn heading(ui: &mut egui::Ui, text: &str) {
    ui.label(RichText::new(text).size(12.5).color(muted()));
}
fn small(ui: &mut egui::Ui, text: &str, color: Color32) {
    ui.add(egui::Label::new(RichText::new(text).small().color(color)).wrap());
}
fn rule_line(ui: &mut egui::Ui) {
    ui.add_space(4.0);
    ui.separator();
    ui.add_space(2.0);
}

/// A round colour button with an accessible name.
fn swatch(ui: &mut egui::Ui, color: Color32, label: &str, selected: bool) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(18.0), egui::Sense::click());
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::WidgetType::Button, ui.is_enabled(), selected, label)
    });
    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        let c = rect.center();
        if response.has_focus() {
            painter.circle_stroke(c, 9.0, egui::Stroke::new(1.5, blue()));
        } else if selected || response.hovered() {
            painter.circle_stroke(c, 8.5, egui::Stroke::new(1.5, ink()));
        }
        painter.circle_filled(c, 6.0, color);
    }
    response.on_hover_text(label)
}

/// A small drawn icon button (move up, move down, remove).
fn glyph_button(ui: &mut egui::Ui, glyph: Glyph, label: &str, enabled: bool) -> egui::Response {
    let sense = if enabled {
        egui::Sense::click()
    } else {
        egui::Sense::hover()
    };
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(18.0), sense);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, enabled, label));
    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        if enabled && (response.hovered() || response.has_focus()) {
            painter.rect_filled(rect, 4.0, super::super::theme::hover());
        }
        let color = if enabled { muted() } else { rule() };
        let stroke = egui::Stroke::new(1.4, color);
        let c = rect.center();
        match glyph {
            Glyph::Up | Glyph::Down => {
                let dy = if matches!(glyph, Glyph::Up) {
                    -2.0
                } else {
                    2.0
                };
                painter.line(
                    vec![
                        c + Vec2::new(-4.0, -dy),
                        c + Vec2::new(0.0, dy),
                        c + Vec2::new(4.0, -dy),
                    ],
                    stroke,
                );
            }
            Glyph::Remove => {
                for d in [Vec2::new(3.5, 3.5), Vec2::new(3.5, -3.5)] {
                    painter.line_segment([c - d, c + d], stroke);
                }
            }
        }
    }
    response.on_hover_text(label)
}

impl GraphCanvas {
    /// The scrolling body of the controls panel. True when layout forces changed.
    pub(super) fn controls_body(&mut self, ui: &mut egui::Ui, s: &Snapshot) -> bool {
        let mut force_changed = false;
        heading(ui, "Filters");
        ui.add(
            egui::TextEdit::singleline(&mut self.query)
                .hint_text(FILTER_HINT)
                .char_limit(FILTER_CHARS)
                .desired_width(195.0),
        )
        .on_hover_text(FILTER_HELP);
        match &self.filter {
            Outcome::Invalid(e) => small(ui, &format!("Not applied. {e}"), red()),
            Outcome::Kept(m) if m.stopped_early => {
                small(ui, "Stopped early: some notes were not searched", muted())
            }
            Outcome::Kept(m) => small(
                ui,
                &format!("{} of {} notes match", m.count(), self.data.total_notes),
                muted(),
            ),
            Outcome::Empty => {}
        }
        self.tag_menu(ui, s);
        ui.checkbox(&mut self.attachments, "Show attachments")
            .on_hover_text("Pictures, PDFs and other files the shown notes link to");
        ui.checkbox(&mut self.unresolved, "Show unresolved links")
            .on_hover_text("Notes that are linked to but do not exist yet");
        ui.checkbox(&mut self.hide_orphans, "Hide unlinked notes");
        if self.local {
            // Panes slice: depth up to 5, and which links the local graph follows.
            ui.add(
                egui::Slider::new(&mut self.depth, 1..=crate::graph_preferences::MAX_DEPTH)
                    .text("Link depth"),
            );
            ui.checkbox(&mut self.incoming, "Incoming links")
                .on_hover_text("Notes that link to this one");
            ui.checkbox(&mut self.outgoing, "Outgoing links")
                .on_hover_text("Notes this one links to");
            ui.checkbox(&mut self.neighbor_links, "Neighbour links")
                .on_hover_text("Links between the notes around this one");
        }
        // Panes slice: tags as nodes.
        ui.checkbox(&mut self.tag_nodes, "Show tags")
            .on_hover_text("Each tag as a node, linked to the notes that carry it");
        if !self.unresolved && self.data.unresolved > 0 {
            small(
                ui,
                &format!("{} unresolved references omitted", self.data.unresolved),
                muted(),
            );
        }
        if self.data.omitted > 0 {
            small(
                ui,
                &format!(
                    "{} more attachments and unresolved links are not drawn",
                    self.data.omitted
                ),
                muted(),
            );
        }
        rule_line(ui);
        heading(ui, "Groups");
        self.group_rows(ui);
        rule_line(ui);
        heading(ui, "Display");
        ui.checkbox(&mut self.size_by_links, "Size by links")
            .on_hover_text("Notes with more links are drawn larger");
        ui.checkbox(&mut self.arrows, "Show link direction");
        ui.add(egui::Slider::new(&mut self.node_scale, 0.6..=2.0).text("Node size"));
        ui.add(egui::Slider::new(&mut self.edge_scale, 0.4..=2.0).text("Line width"));
        // Graph labels slice: label text size and density.
        ui.add(
            egui::Slider::new(&mut self.label_size, 0.8..=1.5)
                .step_by(0.05)
                .custom_formatter(|v, _| format!("{:.0} %", v * 100.0))
                .text("Text size"),
        )
        .on_hover_text("The size of note labels and folder names");
        ui.add(
            egui::Slider::new(&mut self.label_density, 0.0..=1.0)
                .step_by(0.05)
                .custom_formatter(|v, _| {
                    match v {
                        v if v < 0.2 => "Fewest",
                        v if v < 0.4 => "Fewer",
                        v if v <= 0.6 => "Usual",
                        v if v <= 0.8 => "More",
                        _ => "Most",
                    }
                    .to_owned()
                })
                .text("Label density"),
        )
        .on_hover_text(
            "Fewer or more note labels at each zoom; locked, hovered and found notes are always labelled",
        );
        rule_line(ui);
        heading(ui, "Forces");
        for (value, range, name, help) in [
            (
                &mut self.forces.center,
                0.0..=1.0,
                "Center force",
                "How strongly notes are drawn to the middle; higher packs separate groups closer",
            ),
            (
                &mut self.forces.repulsion,
                0.2..=3.0,
                "Repel force",
                "How strongly every note pushes the others away",
            ),
            (
                &mut self.forces.link,
                0.0..=1.0,
                "Link force",
                "How firmly links hold linked notes at the link distance",
            ),
            (
                &mut self.forces.spacing,
                60.0..=240.0,
                "Link distance",
                "The length links settle at",
            ),
            (
                &mut self.forces.cluster,
                0.0..=1.0,
                "Folder pull",
                "How strongly notes gather by folder (or group), with gaps between the clusters",
            ),
        ] {
            force_changed |= ui
                .add(egui::Slider::new(value, range).text(name))
                .on_hover_text(help)
                .changed();
        }
        if ui
            .add(chrome::Action::new("Reset display and forces").small())
            .clicked()
        {
            self.node_scale = 1.0;
            self.edge_scale = 1.0;
            self.labels = crate::graph_preferences::LabelMode::Auto;
            self.label_size = crate::graph_preferences::DEFAULT_LABEL_SIZE;
            self.label_density = crate::graph_preferences::DEFAULT_LABEL_DENSITY;
            self.size_by_links = true;
            self.folder_colors = true;
            self.arrows = false;
            self.color_by = ColorBy::Auto;
            self.hub_links = HubLinks::Show;
            self.hub_percent = DEFAULT_HUB_PERCENT;
            self.hide_cross_links = false;
            self.minimap = true;
            self.cluster_view = true;
            self.forces = Forces::default();
            force_changed = true;
            self.auto_fit = true;
        }
        // Graph navigation slice: what colours notes, links to hubs and
        // across clusters, the minimap and cluster view.
        rule_line(ui);
        heading(ui, "Large graphs");
        small(ui, "Color by", muted());
        let mut paint = match self.paint() {
            super::nav::Paint::Tag => ColorBy::Tag,
            super::nav::Paint::Group => ColorBy::Group,
            _ => ColorBy::Folder,
        };
        if chrome::segmented(
            ui,
            &mut paint,
            &[
                (ColorBy::Folder, "Folder"),
                (ColorBy::Tag, "Tag"),
                (ColorBy::Group, "Group"),
            ],
        )
        .is_some()
        {
            self.color_by = paint;
            self.folder_colors = true;
            self.nav.isolate = None;
        }
        ui.add_space(4.0);
        small(ui, "Links to hubs", muted());
        chrome::segmented(
            ui,
            &mut self.hub_links,
            &[
                (HubLinks::Show, "Show"),
                (HubLinks::Dim, "Dim"),
                (HubLinks::Hide, "Hide"),
            ],
        );
        ui.add(
            egui::Slider::new(&mut self.hub_percent, 0.5..=20.0)
                .suffix(" %")
                .text("Hubs"),
        )
        .on_hover_text("Hubs are the notes in this top share of link counts");
        ui.checkbox(&mut self.hide_cross_links, "Hide links between clusters")
            .on_hover_text(
                "Links between notes in different folders (or groups); otherwise drawn faint",
            );
        ui.checkbox(&mut self.minimap, "Minimap");
        ui.checkbox(&mut self.cluster_view, "Clusters for large notebooks")
            .on_hover_text(
                "Notebooks with more than 300 notes open with each folder as one bubble",
            );
        // Panes slice: timelapse, screenshot, bookmark.
        rule_line(ui);
        heading(ui, "Tools");
        ui.horizontal_wrapped(|ui| {
            if ui
                .add(chrome::Action::new("Animate").small())
                .on_hover_text("Show notes appearing in the order they were created")
                .clicked()
            {
                self.extras.request = Some(super::extras::Request::Animate);
            }
            if ui
                .add(chrome::Action::new("Copy screenshot").small())
                .on_hover_text("Copy a picture of the graph to the clipboard")
                .clicked()
            {
                self.request_shot();
                self.extras.request = Some(super::extras::Request::CopyScreenshot);
            }
            if ui
                .add(chrome::Action::new("Bookmark this view").small())
                .on_hover_text("Keep this graph view, with its filter, in Bookmarks")
                .clicked()
            {
                self.extras.request = Some(super::extras::Request::Bookmark);
            }
        });
        ui.collapsing("Keyboard", |ui| {
            ui.label("Click a note to lock its neighbourhood; double-click to look closer; ⌘-click or Enter opens it. ⌘F finds a note. Tab focuses the graph: arrows pan, Page Up/Down choose a note, Space locks on it, Z zooms to it and Shift+Z to its cluster. While locked, arrows and Tab step through the neighbours, Backspace goes back and Escape unlocks. +/− zoom; 0 or Home fits. Tab or Escape leaves the graph.");
        });
        force_changed
    }

    /// A menu of the notebook's tags; choosing one adds `tag:#name` to the
    /// filter. The tag index is read only while the menu is open.
    fn tag_menu(&mut self, ui: &mut egui::Ui, s: &Snapshot) {
        let mut chosen = None;
        let menu = egui::ComboBox::from_id_salt("graph_tag_filter")
            .selected_text(TAG_MENU)
            .width(195.0)
            .height(260.0)
            .show_ui(ui, |ui| {
                let tags = super::super::tags_view::tag_index(ui.ctx(), s);
                if tags.is_empty() {
                    ui.label(RichText::new("No tags in this notebook").color(muted()));
                }
                for t in tags.iter().take(TAGS_LISTED) {
                    let label = format!(
                        "{}#{}  {}",
                        "  ".repeat(t.depth.min(4)),
                        t.tag.rsplit('/').next().unwrap_or(&t.tag),
                        t.notes.len()
                    );
                    if ui
                        .selectable_label(false, label)
                        .on_hover_text(format!("#{}", t.tag))
                        .clicked()
                    {
                        chosen = Some(t.tag.clone());
                    }
                }
            });
        // The menu has no visible label beside it; name it for assistive tools.
        menu.response.widget_info(|| {
            egui::WidgetInfo::labeled(egui::WidgetType::ComboBox, ui.is_enabled(), TAG_MENU)
        });
        if let Some(tag) = chosen {
            let term = super::super::search::tag_query(&tag);
            if !self.query.split_whitespace().any(|w| w == term) {
                let joined = if self.query.trim().is_empty() {
                    term
                } else {
                    format!("{} {term}", self.query.trim_end())
                };
                if joined.chars().count() <= FILTER_CHARS {
                    self.query = joined;
                }
            }
        }
    }

    /// Group rows: colour, query, move up, move down, remove; then New group.
    fn group_rows(&mut self, ui: &mut egui::Ui) {
        let mut edit = None;
        let count = self.groups.len();
        for k in 0..count {
            let n = k + 1;
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 3.0;
                let color = self.groups[k].color;
                let open = self.palette == Some(k);
                if swatch(
                    ui,
                    group_color(color),
                    &format!("Group {n} color: {}", color.name()),
                    open,
                )
                .clicked()
                {
                    self.palette = if open { None } else { Some(k) };
                }
                // Leave room for the three small buttons and the field's margin.
                let room = ui.available_width() - 3.0 * (18.0 + 3.0) - 12.0;
                let field = ui.add(
                    egui::TextEdit::singleline(&mut self.groups[k].query)
                        .id_salt(("graph_group_query", k))
                        .hint_text(format!("Group {n} search"))
                        .char_limit(GROUP_CHARS)
                        .desired_width(room.max(40.0)),
                );
                if self.focus_group == Some(k) {
                    field.request_focus();
                    self.focus_group = None;
                }
                field.on_hover_text("Notes matching this search take its color");
                if glyph_button(ui, Glyph::Up, &format!("Move group {n} up"), k > 0).clicked() {
                    edit = Some(GroupEdit::Up(k));
                }
                if glyph_button(
                    ui,
                    Glyph::Down,
                    &format!("Move group {n} down"),
                    k + 1 < count,
                )
                .clicked()
                {
                    edit = Some(GroupEdit::Down(k));
                }
                if glyph_button(ui, Glyph::Remove, &format!("Remove group {n}"), true).clicked() {
                    edit = Some(GroupEdit::Remove(k));
                }
            });
            if let Some(problem) = self
                .group_state
                .legend
                .get(k)
                .filter(|row| row.query == self.groups[k].query.trim())
                .and_then(|row| row.problem.clone())
            {
                small(ui, &problem, red());
            }
            if self.palette == Some(k) {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    for color in GroupColor::ALL {
                        if swatch(
                            ui,
                            group_color(color),
                            color.name(),
                            color == self.groups[k].color,
                        )
                        .clicked()
                        {
                            edit = Some(GroupEdit::Color(k, color));
                        }
                    }
                });
            }
        }
        match edit {
            Some(GroupEdit::Up(k)) => {
                self.groups.swap(k - 1, k);
                self.palette = None;
            }
            Some(GroupEdit::Down(k)) => {
                self.groups.swap(k, k + 1);
                self.palette = None;
            }
            Some(GroupEdit::Remove(k)) => {
                self.groups.remove(k);
                self.palette = None;
            }
            Some(GroupEdit::Color(k, color)) => {
                self.groups[k].color = color;
                self.palette = None;
            }
            None => {}
        }
        if count == 0 {
            small(
                ui,
                "Color the notes a search finds. When several groups match a note, the first one wins.",
                muted(),
            );
        }
        if ui
            .add_enabled(
                self.groups.len() < MAX_GROUPS,
                chrome::Action::new("New group")
                    .icon(chrome::Icon::Plus)
                    .small(),
            )
            .clicked()
        {
            self.groups.push(GraphGroup {
                query: String::new(),
                color: GroupColor::next(&self.groups),
            });
            self.focus_group = Some(self.groups.len() - 1);
            self.palette = None;
        }
    }

    /// The groups and how many shown notes each colours, at the top left of
    /// the graph. Returns the space it takes (nothing without groups).
    pub(super) fn legend(&mut self, ui: &mut egui::Ui, at: Pos2, max: Vec2) -> Rect {
        let rows: Vec<_> = self
            .group_state
            .legend
            .iter()
            .enumerate()
            .filter(|(_, row)| !row.query.is_empty())
            .map(|(k, row)| {
                let query: String = if row.query.chars().count() > 30 {
                    row.query.chars().take(29).chain(['…']).collect()
                } else {
                    row.query.clone()
                };
                (k, row.color, format!("{query} · {}", row.count))
            })
            .collect();
        if rows.is_empty() || max.x < 80.0 || max.y < 30.0 {
            return Rect::NOTHING;
        }
        // Graph navigation slice: a row shows only its group (again: all).
        let mut chosen = None;
        let isolated = self.nav.isolate;
        let rect = ui
            .scope_builder(
                egui::UiBuilder::new()
                    .id_salt("graph_legend")
                    .max_rect(Rect::from_min_size(at, max)),
                |ui| {
                    egui::Frame::NONE
                        .fill(super::super::theme::surface())
                        .stroke(egui::Stroke::new(1.0, rule()))
                        .corner_radius(8)
                        .inner_margin(egui::Margin::symmetric(10, 6))
                        .show(ui, |ui| {
                            ui.spacing_mut().item_spacing.y = 2.0;
                            for (k, color, text) in rows {
                                let on = isolated == Some(super::nav::Isolate::Group(k as u8));
                                let row = ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = 6.0;
                                    let (dot, _) = ui.allocate_exact_size(
                                        Vec2::splat(10.0),
                                        egui::Sense::hover(),
                                    );
                                    ui.painter().circle_filled(
                                        dot.center(),
                                        4.5,
                                        group_color(color),
                                    );
                                    let text = RichText::new(text).size(12.0).color(ink());
                                    ui.add(
                                        egui::Label::new(if on { text.underline() } else { text })
                                            .sense(egui::Sense::click()),
                                    )
                                });
                                let r =
                                    row.inner.on_hover_text("Show only this group (again: all)");
                                if r.clicked() {
                                    chosen = Some(k as u8);
                                }
                            }
                        })
                        .response
                        .rect
                },
            )
            .inner;
        if let Some(k) = chosen {
            if let Some(o) = self.nav.overview.clone() {
                self.isolate(super::nav::Isolate::Group(k), &o);
            }
        }
        rect
    }
}
