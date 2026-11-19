//! Panes slice: what each sidebar holds. The left one starts with Notes,
//! Tags and Bookmarks, the right one with Connections; the navigation panes
//! (search, backlinks, outgoing links, outline, all properties) join either
//! side. A view's header has a menu: move it to the other sidebar, open it
//! in a tab, close it, or add another view. Notes and Connections stay where
//! they are. The layout is kept in the session.
use super::*;

/// A view a sidebar can hold.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(in crate::desktop) enum SideView {
    Files,
    Tags,
    Bookmarks,
    Connections,
    Search,
    Backlinks,
    Outgoing,
    Outline,
    Properties,
}
impl SideView {
    pub(in crate::desktop) const ALL: [SideView; 9] = [
        SideView::Files,
        SideView::Search,
        SideView::Tags,
        SideView::Bookmarks,
        SideView::Connections,
        SideView::Backlinks,
        SideView::Outgoing,
        SideView::Outline,
        SideView::Properties,
    ];
    fn word(self) -> &'static str {
        match self {
            SideView::Files => "files",
            SideView::Tags => "tags",
            SideView::Bookmarks => "bookmarks",
            SideView::Connections => "connections",
            SideView::Search => "search",
            SideView::Backlinks => "backlinks",
            SideView::Outgoing => "outgoing",
            SideView::Outline => "outline",
            SideView::Properties => "properties",
        }
    }
    fn from_word(word: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|v| v.word() == word)
    }
    pub(in crate::desktop) fn title(self) -> &'static str {
        match self {
            SideView::Files => "Notes",
            SideView::Tags => "Tags",
            SideView::Bookmarks => "Bookmarks",
            SideView::Connections => "Connections",
            SideView::Search => "Search",
            SideView::Backlinks => "Backlinks",
            SideView::Outgoing => "Outgoing",
            SideView::Outline => "Outline",
            SideView::Properties => "Properties",
        }
    }
    /// Notes and Connections stay in their sidebars.
    pub(in crate::desktop) fn movable(self) -> bool {
        !matches!(self, SideView::Files | SideView::Connections)
    }
    /// Views that can be closed (and added back from a header's menu).
    fn closable(self) -> bool {
        !matches!(
            self,
            SideView::Files | SideView::Connections | SideView::Tags | SideView::Bookmarks
        )
    }
    /// The same view in a tab.
    fn tab_view(self, note: Option<String>) -> Option<View> {
        Some(match self {
            SideView::Files => return None,
            SideView::Tags => View::Pane {
                kind: PaneKind::Tags,
                note: None,
            },
            SideView::Bookmarks => View::Pane {
                kind: PaneKind::Bookmarks,
                note: None,
            },
            SideView::Connections => View::Connections { note },
            SideView::Search => View::Search {
                query: String::new(),
            },
            SideView::Backlinks => View::Pane {
                kind: PaneKind::Backlinks,
                note,
            },
            SideView::Outgoing => View::Pane {
                kind: PaneKind::Outgoing,
                note,
            },
            SideView::Outline => View::Outline { note },
            SideView::Properties => View::Pane {
                kind: PaneKind::Properties,
                note: None,
            },
        })
    }
    /// The left sidebar's own views, drawn by the sidebar itself.
    fn left_native(self) -> Option<u8> {
        match self {
            SideView::Files => Some(super::super::tags_view::NOTES),
            SideView::Tags => Some(super::super::tags_view::TAGS),
            SideView::Bookmarks => Some(super::super::tags_view::BOOKMARKS),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(in crate::desktop) enum Side {
    Left,
    Right,
}
impl Side {
    fn other(self) -> Side {
        match self {
            Side::Left => Side::Right,
            Side::Right => Side::Left,
        }
    }
}

/// The views of both sidebars and which each shows.
#[derive(Clone, Debug, PartialEq)]
pub(in crate::desktop) struct Sidebars {
    pub left: Vec<SideView>,
    pub right: Vec<SideView>,
    /// A view other than Notes, Tags and Bookmarks shown on the left (those
    /// three follow the sidebar's own choice).
    left_pane: Option<SideView>,
    right_active: SideView,
}
impl Default for Sidebars {
    fn default() -> Self {
        Self {
            left: vec![SideView::Files, SideView::Tags, SideView::Bookmarks],
            right: vec![SideView::Connections],
            left_pane: None,
            right_active: SideView::Connections,
        }
    }
}
impl Sidebars {
    pub(in crate::desktop) fn views(&self, side: Side) -> &[SideView] {
        match side {
            Side::Left => &self.left,
            Side::Right => &self.right,
        }
    }
    fn list(&mut self, side: Side) -> &mut Vec<SideView> {
        match side {
            Side::Left => &mut self.left,
            Side::Right => &mut self.right,
        }
    }
    pub(in crate::desktop) fn side_of(&self, view: SideView) -> Option<Side> {
        if self.left.contains(&view) {
            Some(Side::Left)
        } else if self.right.contains(&view) {
            Some(Side::Right)
        } else {
            None
        }
    }
    /// The view a sidebar shows.
    pub(in crate::desktop) fn active(&self, ctx: &egui::Context, side: Side) -> SideView {
        match side {
            Side::Left => {
                self.left_pane
                    .unwrap_or_else(|| match super::super::tags_view::view(ctx) {
                        super::super::tags_view::TAGS if self.left.contains(&SideView::Tags) => {
                            SideView::Tags
                        }
                        super::super::tags_view::BOOKMARKS
                            if self.left.contains(&SideView::Bookmarks) =>
                        {
                            SideView::Bookmarks
                        }
                        _ => SideView::Files,
                    })
            }
            Side::Right => self.right_active,
        }
    }
    /// Show `view` on `side` (it must be there).
    pub(in crate::desktop) fn select(&mut self, ctx: &egui::Context, side: Side, view: SideView) {
        match side {
            Side::Left => match view.left_native() {
                Some(native) => {
                    self.left_pane = None;
                    super::super::tags_view::show_view(ctx, native);
                }
                None => self.left_pane = Some(view),
            },
            Side::Right => self.right_active = view,
        }
    }
    /// Put `view` on `side` (from the other one) and show it there.
    pub(in crate::desktop) fn move_to(&mut self, ctx: &egui::Context, view: SideView, side: Side) {
        if !view.movable() || self.views(side).contains(&view) {
            return;
        }
        self.remove(ctx, view);
        self.list(side).push(view);
        self.select(ctx, side, view);
    }
    /// Take `view` out of its sidebar; that sidebar shows its first view.
    fn remove(&mut self, ctx: &egui::Context, view: SideView) {
        let Some(side) = self.side_of(view) else {
            return;
        };
        let was = self.active(ctx, side) == view;
        self.list(side).retain(|v| *v != view);
        if self.left_pane == Some(view) {
            self.left_pane = None;
        }
        if was {
            let first = self.views(side).first().copied();
            match (side, first) {
                (Side::Right, Some(f)) => self.right_active = f,
                (Side::Right, None) => self.right_active = SideView::Connections,
                (Side::Left, _) => {
                    super::super::tags_view::show_view(ctx, super::super::tags_view::NOTES)
                }
            }
        }
    }
    /// Show `view` where it is, or add it to `preferred`. Returns its side.
    pub(in crate::desktop) fn show(&mut self, view: SideView, preferred: Side) -> Side {
        let side = match self.side_of(view) {
            Some(side) => side,
            None => {
                self.list(preferred).push(view);
                preferred
            }
        };
        match side {
            Side::Left => {
                if view.left_native().is_none() {
                    self.left_pane = Some(view);
                }
            }
            Side::Right => self.right_active = view,
        }
        side
    }
    /// Keep the sidebar's own choice in step: a Tags or Bookmarks view asked
    /// for (by the palette, say) shows where it is now.
    fn reconcile(&mut self, ctx: &egui::Context) {
        let wanted = match super::super::tags_view::view(ctx) {
            super::super::tags_view::TAGS => SideView::Tags,
            super::super::tags_view::BOOKMARKS => SideView::Bookmarks,
            _ => return,
        };
        if self.right.contains(&wanted) {
            self.right_active = wanted;
            super::super::tags_view::show_view(ctx, super::super::tags_view::NOTES);
        } else if self.left.contains(&wanted) && self.left_pane.is_some() {
            // The sidebar's own choice was made after this pane was shown.
            self.left_pane = None;
        }
    }
    pub(in crate::desktop) fn to_value(&self) -> serde_json::Value {
        let words = |v: &[SideView]| v.iter().map(|v| v.word()).collect::<Vec<_>>();
        serde_json::json!({
            "left": words(&self.left),
            "right": words(&self.right),
            "left_pane": self.left_pane.map(SideView::word),
            "right_active": self.right_active.word(),
        })
    }
    /// A layout read from the session: unknown views are skipped, Notes stays
    /// on the left and Connections on the right.
    pub(in crate::desktop) fn from_value(v: &serde_json::Value) -> Option<Self> {
        let words = |key: &str| -> Vec<SideView> {
            v.get(key)
                .and_then(|l| l.as_array())
                .map(|l| {
                    l.iter()
                        .filter_map(|w| w.as_str().and_then(SideView::from_word))
                        .take(SideView::ALL.len())
                        .collect()
                })
                .unwrap_or_default()
        };
        let mut s = Sidebars {
            left: Vec::new(),
            right: Vec::new(),
            left_pane: None,
            right_active: SideView::Connections,
        };
        for view in words("left") {
            if view != SideView::Connections && !s.left.contains(&view) {
                s.left.push(view);
            }
        }
        for view in words("right") {
            if view != SideView::Files && !s.left.contains(&view) && !s.right.contains(&view) {
                s.right.push(view);
            }
        }
        if !s.left.contains(&SideView::Files) {
            s.left.insert(0, SideView::Files);
        }
        if !s.right.contains(&SideView::Connections) {
            s.right.insert(0, SideView::Connections);
        }
        s.left_pane = v
            .get("left_pane")
            .and_then(|w| w.as_str())
            .and_then(SideView::from_word)
            .filter(|w| w.left_native().is_none() && s.left.contains(w));
        if let Some(active) = v
            .get("right_active")
            .and_then(|w| w.as_str())
            .and_then(SideView::from_word)
            .filter(|w| s.right.contains(w))
        {
            s.right_active = active;
        }
        Some(s)
    }
}

/// What a header's menu asked for.
enum MenuAct {
    Move(SideView, Side),
    Tab(SideView),
    Close(SideView),
    Add(SideView, Side),
}

/// The sidebar's views as a segmented strip (one per view), each with
/// its menu. Returns the view chosen and the menu action.
fn strip(
    ui: &mut egui::Ui,
    side: Side,
    views: &[SideView],
    active: SideView,
    others: &[SideView],
) -> (Option<SideView>, Option<MenuAct>) {
    let font = egui::FontId::proportional(13.0);
    let galleys: Vec<_> = views
        .iter()
        .map(|v| {
            ui.fonts(|f| f.layout_no_wrap(v.title().to_owned(), font.clone(), Color32::PLACEHOLDER))
        })
        .collect();
    // Crowded sidebars use less padding, then scroll sideways.
    let room = ui.available_width();
    let text: f32 = galleys.iter().map(|g| g.size().x).sum();
    let pad = ((room - text - 4.0) / (2.0 * views.len() as f32)).clamp(5.0, 11.0);
    let widths: Vec<f32> = galleys.iter().map(|g| g.size().x + 2.0 * pad).collect();
    let mut chosen = None;
    let mut act = None;
    egui::ScrollArea::horizontal()
        .id_salt(("side_strip", side == Side::Left))
        .auto_shrink([false, true])
        .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
        .show(ui, |ui| {
            let total = Vec2::new(widths.iter().sum::<f32>() + 4.0, theme::CONTROL);
            let (rect, _) = ui.allocate_exact_size(total, egui::Sense::hover());
            ui.painter().rect_filled(rect, 7, theme::track());
            let mut x = rect.left() + 2.0;
            for (i, (view, galley)) in views.iter().zip(galleys).enumerate() {
                let segment = egui::Rect::from_min_size(
                    egui::pos2(x, rect.top() + 2.0),
                    Vec2::new(widths[i], theme::CONTROL - 4.0),
                );
                x += widths[i];
                let response = ui.interact(
                    segment,
                    ui.make_persistent_id(("side_segment", view.word())),
                    egui::Sense::click(),
                );
                let selected = *view == active;
                response.widget_info(|| {
                    egui::WidgetInfo::selected(
                        egui::WidgetType::SelectableLabel,
                        true,
                        selected,
                        view.title(),
                    )
                });
                if response.clicked() && !selected {
                    chosen = Some(*view);
                }
                let painter = ui.painter();
                if selected {
                    painter.rect(
                        segment,
                        5,
                        theme::surface(),
                        egui::Stroke::new(1.0, theme::rule_strong()),
                        egui::StrokeKind::Inside,
                    );
                } else if response.hovered() {
                    painter.rect_filled(segment, 5, theme::segment_hover());
                }
                let color = if selected || response.hovered() {
                    ink()
                } else {
                    muted()
                };
                painter.galley(segment.center() - galley.size() / 2.0, galley, color);
                response.context_menu(|ui| {
                    if let Some(a) = header_menu(ui, side, *view, others) {
                        act = Some(a);
                    }
                });
            }
        });
    (chosen, act)
}

fn header_menu(
    ui: &mut egui::Ui,
    side: Side,
    view: SideView,
    others: &[SideView],
) -> Option<MenuAct> {
    let mut act = None;
    if view.movable() {
        let label = match side {
            Side::Left => "Move to right sidebar",
            Side::Right => "Move to left sidebar",
        };
        if ui.button(label).clicked() {
            act = Some(MenuAct::Move(view, side.other()));
            ui.close_menu();
        }
    }
    if view.tab_view(None).is_some() && ui.button("Open in a tab").clicked() {
        act = Some(MenuAct::Tab(view));
        ui.close_menu();
    }
    if view.closable() && ui.button("Close").clicked() {
        act = Some(MenuAct::Close(view));
        ui.close_menu();
    }
    if !others.is_empty() {
        ui.separator();
        ui.menu_button("Add a view", |ui| {
            for v in others {
                if ui.button(v.title()).clicked() {
                    act = Some(MenuAct::Add(*v, side));
                    ui.close_menu();
                }
            }
        });
    }
    act
}

impl NoteLabApp {
    /// A sidebar's header: its views (or the one view's name), with menus.
    pub(in crate::desktop) fn side_switch(&mut self, ui: &mut egui::Ui, side: Side) {
        let ctx = ui.ctx().clone();
        self.nav.sidebars.reconcile(&ctx);
        // Shell slice: features turned off leave their views out.
        let views: Vec<SideView> = self
            .nav
            .sidebars
            .views(side)
            .iter()
            .copied()
            .filter(|v| match v {
                SideView::Tags => super::super::shell_view::feature(&ctx, "tags_pane"),
                SideView::Bookmarks => super::super::shell_view::feature(&ctx, "bookmarks"),
                _ => true,
            })
            .collect();
        let active = self.nav.sidebars.active(&ctx, side);
        let others: Vec<SideView> = SideView::ALL
            .into_iter()
            .filter(|v| self.nav.sidebars.side_of(*v).is_none())
            .collect();
        let (chosen, act) = if views.len() == 1 {
            // One view: its name, as before, with the same menu.
            let label = ui.add(
                egui::Label::new(RichText::new(active.title()).size(13.5).color(ink()))
                    .sense(egui::Sense::click()),
            );
            let mut act = None;
            label.context_menu(|ui| act = header_menu(ui, side, active, &others));
            (None, act)
        } else {
            strip(ui, side, &views, active, &others)
        };
        if let Some(view) = chosen {
            self.nav.sidebars.select(&ctx, side, view);
        }
        match act {
            Some(MenuAct::Move(view, to)) => {
                self.nav.sidebars.move_to(&ctx, view, to);
                let flag = match to {
                    Side::Left => palette::VIEW_HIDE_LEFT,
                    Side::Right => palette::VIEW_HIDE_RIGHT,
                };
                palette::set_view_flag(&ctx, flag, false);
            }
            Some(MenuAct::Tab(view)) => {
                let note = self.current.clone();
                if let Some(v) = view.tab_view(note) {
                    self.nav.asks.push(Ask::OpenView(v));
                }
            }
            Some(MenuAct::Close(view)) => self.nav.sidebars.remove(&ctx, view),
            Some(MenuAct::Add(view, side)) => {
                self.nav.sidebars.list(side).push(view);
                self.nav.sidebars.select(&ctx, side, view);
            }
            None => {}
        }
    }

    /// The left sidebar's list area: a navigation pane shown there. Returns
    /// whether it drew one (else the sidebar draws its own view).
    pub(in crate::desktop) fn side_body(&mut self, ui: &mut egui::Ui, side: Side) -> bool {
        let ctx = ui.ctx().clone();
        let view = self.nav.sidebars.active(&ctx, side);
        match (side, view) {
            (Side::Left, SideView::Files | SideView::Tags | SideView::Bookmarks)
            | (_, SideView::Connections) => false,
            (side, view) => {
                self.side_view(ui, side, view);
                true
            }
        }
    }

    fn side_view(&mut self, ui: &mut egui::Ui, side: Side, view: SideView) {
        let host = Host::Side(side);
        match view {
            SideView::Search => self.search_pane(ui, host, None),
            SideView::Backlinks => self.backlinks_pane(ui, host, None),
            SideView::Outgoing => self.outgoing_pane(ui, host, None),
            SideView::Outline => self.outline_pane(ui, host, None),
            SideView::Properties => self.properties_pane(ui, host),
            SideView::Tags => self.nav_pane(ui, host, PaneKind::Tags, None),
            SideView::Bookmarks => self.bookmarks_view(ui),
            SideView::Files | SideView::Connections => {}
        }
    }

    /// The right rail's header; when another view is chosen there, that
    /// view fills the rail and this returns true.
    pub(in crate::desktop) fn rail_header(&mut self, ui: &mut egui::Ui) -> bool {
        self.side_switch(ui, Side::Right);
        let ctx = ui.ctx().clone();
        if self.nav.sidebars.active(&ctx, Side::Right) == SideView::Connections {
            return false;
        }
        ui.add_space(6.0);
        self.side_body(ui, Side::Right)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn views_move_between_sidebars_and_survive_the_session() {
        let ctx = egui::Context::default();
        let mut s = Sidebars::default();
        assert_eq!(s.active(&ctx, Side::Left), SideView::Files);
        s.move_to(&ctx, SideView::Tags, Side::Right);
        assert_eq!(s.left, [SideView::Files, SideView::Bookmarks]);
        assert_eq!(s.right, [SideView::Connections, SideView::Tags]);
        assert_eq!(s.active(&ctx, Side::Right), SideView::Tags);
        // Notes and Connections stay put.
        s.move_to(&ctx, SideView::Files, Side::Right);
        s.move_to(&ctx, SideView::Connections, Side::Left);
        assert_eq!(s.left.len(), 2);
        assert_eq!(s.show(SideView::Backlinks, Side::Left), Side::Left);
        assert_eq!(s.active(&ctx, Side::Left), SideView::Backlinks);
        let back = Sidebars::from_value(&s.to_value()).unwrap();
        assert_eq!(back, s);
        // A layout from a newer build: unknown views are skipped.
        let odd = serde_json::json!({"left":["calendar","outline"],"right":["files"]});
        let read = Sidebars::from_value(&odd).unwrap();
        assert_eq!(read.left, [SideView::Files, SideView::Outline]);
        assert_eq!(read.right, [SideView::Connections]);
    }
}
