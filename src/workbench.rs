//! Tabs, panes and their history as plain data (session slice): a window
//! holds up to four panes in a simple tree of side-by-side and stacked
//! splits; each pane is a group of tabs, and each tab shows one view (a
//! note, the graph, a canvas, a table, search results, …). Pinned tabs
//! stay open and keep their place; closed tabs can be reopened. No egui
//! here: the desktop module draws this and keeps it in step with the app.
use crate::session::{Extra, SavedLayout, SavedPane, SavedTab, Session, MAX_PANES, MAX_TABS};

/// Closed tabs that ⇧⌘T can reopen.
pub const MAX_CLOSED: usize = 10;
/// Second windows open at once.
pub const MAX_WINDOWS: usize = 4;
/// A pane never shrinks below this share of its split.
pub const MIN_RATIO: f32 = 0.15;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum NoteMode {
    Write,
    Read,
    Source,
}

/// What a tab shows.
#[derive(Clone, Debug, PartialEq)]
pub enum View {
    Note {
        id: String,
        mode: NoteMode,
    },
    /// The graph: every note, or the note's neighbourhood.
    Graph {
        local: bool,
        note: Option<String>,
    },
    Canvas {
        path: String,
    },
    /// The properties table (`base: None`) or a `.base` file.
    Table {
        base: Option<String>,
    },
    Search {
        query: String,
    },
    /// The tab's own back/forward history.
    Trail,
    /// A note's headings, or its links (usually linked to another pane).
    Outline {
        note: Option<String>,
    },
    Connections {
        note: Option<String>,
    },
    /// Panes slice: a navigation pane (backlinks, outgoing links, tags, all
    /// properties, bookmarks); `note` is the note it describes, if any.
    Pane {
        kind: crate::panes::PaneKind,
        note: Option<String>,
    },
    /// The new-tab page.
    Empty,
}
impl View {
    /// The note this view shows or describes.
    pub fn note(&self) -> Option<&str> {
        match self {
            View::Note { id, .. } => Some(id),
            View::Graph { note, .. } | View::Outline { note } | View::Connections { note } => {
                note.as_deref()
            }
            View::Pane { note, .. } => note.as_deref(),
            _ => None,
        }
    }
    /// Views that follow the note of the active pane when their pane is linked.
    pub fn follows(&self) -> bool {
        matches!(
            self,
            View::Graph { local: true, .. } | View::Outline { .. } | View::Connections { .. }
        ) || matches!(self, View::Pane { kind, .. } if kind.follows())
    }
    /// Views the app's document area does not draw itself.
    pub fn special(&self) -> bool {
        matches!(
            self,
            View::Search { .. }
                | View::Trail
                | View::Outline { .. }
                | View::Connections { .. }
                | View::Pane { .. }
                | View::Empty
        )
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Tab {
    pub id: u64,
    pub view: View,
    pub pinned: bool,
    /// Last known vertical scroll position.
    pub scroll: f32,
    /// Fields a newer build wrote for this tab, kept as written.
    pub extra: Extra,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Pane {
    pub id: u64,
    pub tabs: Vec<Tab>,
    pub active: usize,
    /// Follows the note of the active pane.
    pub linked: bool,
    pub extra: Extra,
}
impl Pane {
    pub fn active_tab(&self) -> Option<&Tab> {
        self.tabs.get(self.active)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Axis {
    /// Side by side ("split right").
    Row,
    /// One above the other ("split down").
    Column,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Layout {
    Pane(u64),
    Split {
        axis: Axis,
        /// The first child's share.
        ratio: f32,
        first: Box<Layout>,
        second: Box<Layout>,
    },
}
impl Layout {
    fn panes(&self, out: &mut Vec<u64>) {
        match self {
            Layout::Pane(id) => out.push(*id),
            Layout::Split { first, second, .. } => {
                first.panes(out);
                second.panes(out);
            }
        }
    }
    fn first_pane(&self) -> u64 {
        match self {
            Layout::Pane(id) => *id,
            Layout::Split { first, .. } => first.first_pane(),
        }
    }
    /// Replace the leaf `pane` by `with(leaf)`.
    fn replace(&mut self, pane: u64, with: impl FnOnce(Layout) -> Layout) -> bool {
        let mut with = Some(with);
        self.replace_inner(pane, &mut with)
    }
    fn replace_inner<F: FnOnce(Layout) -> Layout>(
        &mut self,
        pane: u64,
        with: &mut Option<F>,
    ) -> bool {
        match self {
            Layout::Pane(id) if *id == pane => {
                let leaf = std::mem::replace(self, Layout::Pane(0));
                if let Some(f) = with.take() {
                    *self = f(leaf);
                }
                true
            }
            Layout::Pane(_) => false,
            Layout::Split { first, second, .. } => {
                first.replace_inner(pane, with) || second.replace_inner(pane, with)
            }
        }
    }
    /// Remove the leaf `pane`; its sibling takes the split's place.
    fn remove(&mut self, pane: u64) -> bool {
        match self {
            Layout::Pane(_) => false,
            Layout::Split { first, second, .. } => {
                if **first == Layout::Pane(pane) {
                    *self = std::mem::replace(second.as_mut(), Layout::Pane(0));
                    true
                } else if **second == Layout::Pane(pane) {
                    *self = std::mem::replace(first.as_mut(), Layout::Pane(0));
                    true
                } else {
                    first.remove(pane) || second.remove(pane)
                }
            }
        }
    }
    fn split_at_mut(&mut self, path: &[bool]) -> Option<&mut Layout> {
        let Some((step, rest)) = path.split_first() else {
            return Some(self);
        };
        match self {
            Layout::Pane(_) => None,
            Layout::Split { first, second, .. } => {
                if *step {
                    second.split_at_mut(rest)
                } else {
                    first.split_at_mut(rest)
                }
            }
        }
    }
}

/// A rectangle in any unit (the desktop passes points).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Area {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}
impl Area {
    pub fn right(&self) -> f32 {
        self.x + self.w
    }
    pub fn bottom(&self) -> f32 {
        self.y + self.h
    }
}

/// A border between two parts of a split, to drag.
#[derive(Clone, Debug, PartialEq)]
pub struct Divider {
    /// From the root: `false` takes the first child, `true` the second.
    pub path: Vec<bool>,
    pub axis: Axis,
    /// The whole split's area.
    pub area: Area,
    pub ratio: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    Left,
    Right,
    Up,
    Down,
}

/// A closed tab, to reopen where it was.
#[derive(Clone, Debug, PartialEq)]
pub struct Closed {
    pub view: View,
    pub pinned: bool,
    pub pane: u64,
    pub index: usize,
    pub scroll: f32,
}

/// A second window: its own tabs.
#[derive(Clone, Debug, PartialEq)]
pub struct NoteWindow {
    pub id: u64,
    pub tabs: Vec<Tab>,
    pub active: usize,
}

/// Why a tab stayed open.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kept {
    Pinned,
    Missing,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Workbench {
    pub panes: Vec<Pane>,
    pub layout: Layout,
    /// The pane with the keyboard; its active tab is what the app shows.
    pub focused: u64,
    /// Closed tabs, oldest first.
    pub closed: Vec<Closed>,
    pub windows: Vec<NoteWindow>,
    next: u64,
}
impl Default for Workbench {
    fn default() -> Self {
        Self {
            panes: vec![Pane {
                id: 1,
                tabs: Vec::new(),
                active: 0,
                linked: false,
                extra: Extra::new(),
            }],
            layout: Layout::Pane(1),
            focused: 1,
            closed: Vec::new(),
            windows: Vec::new(),
            next: 2,
        }
    }
}

impl Workbench {
    pub fn fresh_id(&mut self) -> u64 {
        let id = self.next;
        self.next += 1;
        id
    }
    pub fn tab(&mut self, view: View) -> Tab {
        Tab {
            id: self.fresh_id(),
            view,
            pinned: false,
            scroll: 0.0,
            extra: Extra::new(),
        }
    }
    pub fn pane(&self, id: u64) -> Option<&Pane> {
        self.panes.iter().find(|p| p.id == id)
    }
    pub fn pane_mut(&mut self, id: u64) -> Option<&mut Pane> {
        self.panes.iter_mut().find(|p| p.id == id)
    }
    pub fn focused_pane(&self) -> &Pane {
        self.pane(self.focused).unwrap_or(&self.panes[0])
    }
    fn focused_mut(&mut self) -> &mut Pane {
        let id = self.focused_pane().id;
        self.pane_mut(id).expect("the focused pane exists")
    }
    /// The tab the app shows: the focused pane's active tab.
    pub fn live(&self) -> Option<&Tab> {
        self.focused_pane().active_tab()
    }
    pub fn live_mut(&mut self) -> Option<&mut Tab> {
        let pane = self.focused_mut();
        let at = pane.active;
        pane.tabs.get_mut(at)
    }
    /// Panes in layout order (left to right, top to bottom).
    pub fn order(&self) -> Vec<u64> {
        let mut out = Vec::new();
        self.layout.panes(&mut out);
        out
    }
    /// Where a tab is: (pane, index).
    pub fn find(&self, tab: u64) -> Option<(u64, usize)> {
        self.panes
            .iter()
            .find_map(|p| p.tabs.iter().position(|t| t.id == tab).map(|i| (p.id, i)))
    }

    /// Open `view` in a new tab after the pane's active one; with `focus`
    /// (or in an empty pane) it becomes active. `None` when the pane is full.
    pub fn open(&mut self, pane: u64, view: View, focus: bool) -> Option<u64> {
        let tab = self.tab(view);
        let id = tab.id;
        let p = self.pane_mut(pane)?;
        if p.tabs.len() >= MAX_TABS {
            return None;
        }
        let at = if p.tabs.is_empty() {
            0
        } else {
            (p.active + 1).min(p.tabs.len())
        };
        p.tabs.insert(at, tab);
        if focus || p.tabs.len() == 1 {
            p.active = at;
        } else if at <= p.active {
            p.active += 1;
        }
        Some(id)
    }

    fn remember(&mut self, pane: u64, index: usize, tab: Tab) {
        if tab.view == View::Empty {
            return;
        }
        self.closed.push(Closed {
            view: tab.view,
            pinned: tab.pinned,
            pane,
            index,
            scroll: tab.scroll,
        });
        if self.closed.len() > MAX_CLOSED {
            self.closed.remove(0);
        }
    }

    /// Close one tab. A pinned tab stays unless `force` (its own menu).
    /// A pane left without tabs closes, unless it is the last one, which
    /// shows the new-tab page instead.
    pub fn close(&mut self, pane: u64, index: usize, force: bool) -> Result<(), Kept> {
        self.close_inner(pane, index, force, true)
    }
    /// Remove a tab without remembering it (it moved to a window, or its
    /// note or file is gone).
    pub fn discard(&mut self, tab: u64) -> bool {
        let Some((pane, index)) = self.find(tab) else {
            return false;
        };
        self.close_inner(pane, index, true, false).is_ok()
    }
    fn close_inner(
        &mut self,
        pane: u64,
        index: usize,
        force: bool,
        remember: bool,
    ) -> Result<(), Kept> {
        let Some(p) = self.pane_mut(pane) else {
            return Err(Kept::Missing);
        };
        let Some(tab) = p.tabs.get(index) else {
            return Err(Kept::Missing);
        };
        if tab.pinned && !force {
            return Err(Kept::Pinned);
        }
        let tab = p.tabs.remove(index);
        if index < p.active || p.active >= p.tabs.len() {
            p.active = p.active.saturating_sub(1);
        }
        let empty = p.tabs.is_empty();
        if remember {
            self.remember(pane, index, tab);
        }
        if empty {
            if self.panes.len() > 1 {
                self.drop_pane(pane);
            } else {
                let blank = self.tab(View::Empty);
                if let Some(p) = self.pane_mut(pane) {
                    p.tabs.push(blank);
                    p.active = 0;
                }
            }
        }
        Ok(())
    }
    /// Close the unpinned tabs `keep` says no to; the active tab moves to
    /// the first kept tab at or before it. Returns how many closed.
    fn close_where(&mut self, pane: u64, keep: impl Fn(usize, &Tab) -> bool) -> usize {
        let Some(p) = self.pane(pane) else {
            return 0;
        };
        let doomed: Vec<usize> = p
            .tabs
            .iter()
            .enumerate()
            .filter(|(i, t)| !t.pinned && !keep(*i, t))
            .map(|(i, _)| i)
            .collect();
        for &i in doomed.iter().rev() {
            let _ = self.close(pane, i, false);
        }
        doomed.len()
    }
    /// Close every unpinned tab but `index`, which becomes active.
    pub fn close_others(&mut self, pane: u64, index: usize) -> usize {
        let Some(id) = self
            .pane(pane)
            .and_then(|p| p.tabs.get(index))
            .map(|t| t.id)
        else {
            return 0;
        };
        let n = self.close_where(pane, |i, _| i == index);
        self.activate_tab(id);
        n
    }
    /// Close the unpinned tabs to the right of `index`.
    pub fn close_right(&mut self, pane: u64, index: usize) -> usize {
        self.close_where(pane, |i, _| i <= index)
    }
    /// Close every unpinned tab of the pane.
    pub fn close_all(&mut self, pane: u64) -> usize {
        self.close_where(pane, |_, _| false)
    }
    /// Make `tab` the active tab of its pane, and focus that pane.
    pub fn activate_tab(&mut self, tab: u64) -> bool {
        let Some((pane, index)) = self.find(tab) else {
            return false;
        };
        if let Some(p) = self.pane_mut(pane) {
            p.active = index;
        }
        self.focused = pane;
        true
    }
    pub fn set_pinned(&mut self, pane: u64, index: usize, pinned: bool) {
        if let Some(t) = self.pane_mut(pane).and_then(|p| p.tabs.get_mut(index)) {
            t.pinned = pinned;
        }
    }
    /// A copy of the tab right after it, made active.
    pub fn duplicate(&mut self, pane: u64, index: usize) -> Option<u64> {
        let tab = self.pane(pane)?.tabs.get(index)?.clone();
        let mut copy = self.tab(tab.view);
        copy.scroll = tab.scroll;
        let id = copy.id;
        let p = self.pane_mut(pane)?;
        if p.tabs.len() >= MAX_TABS {
            return None;
        }
        p.tabs.insert(index + 1, copy);
        p.active = index + 1;
        Some(id)
    }
    /// Move a tab to `to_index` of `to_pane` (the same pane reorders it).
    /// It becomes that pane's active tab; a pane left empty closes.
    pub fn move_tab(&mut self, tab: u64, to_pane: u64, to_index: usize) -> bool {
        let Some((from, index)) = self.find(tab) else {
            return false;
        };
        if from != to_pane && self.pane(to_pane).is_none_or(|p| p.tabs.len() >= MAX_TABS) {
            return false;
        }
        let was_live = self.live().is_some_and(|t| t.id == tab);
        let Some(p) = self.pane_mut(from) else {
            return false;
        };
        let active_id = p.tabs.get(p.active).map(|t| t.id);
        let moved = p.tabs.remove(index);
        let left_empty = p.tabs.is_empty();
        if let Some(i) = active_id.and_then(|a| p.tabs.iter().position(|t| t.id == a)) {
            p.active = i;
        } else {
            p.active = p.active.min(p.tabs.len().saturating_sub(1));
        }
        let Some(target) = self.pane_mut(to_pane) else {
            return false;
        };
        let at = to_index.min(target.tabs.len());
        target.tabs.insert(at, moved);
        target.active = at;
        if from != to_pane && left_empty {
            self.drop_pane(from);
        }
        if was_live || from != to_pane {
            self.focused = to_pane;
        }
        true
    }
    /// Reopen the last closed tab where it was. Returns its id.
    pub fn reopen(&mut self) -> Option<u64> {
        let closed = self.closed.pop()?;
        let pane = if self.pane(closed.pane).is_some() {
            closed.pane
        } else {
            self.focused
        };
        let mut tab = self.tab(closed.view);
        tab.pinned = closed.pinned;
        tab.scroll = closed.scroll;
        let id = tab.id;
        let p = self.pane_mut(pane)?;
        if p.tabs.len() >= MAX_TABS {
            return None;
        }
        // A lone new-tab page gives way to the reopened tab.
        if p.tabs.len() == 1 && p.tabs[0].view == View::Empty {
            p.tabs.clear();
        }
        let at = closed.index.min(p.tabs.len());
        p.tabs.insert(at, tab);
        p.active = at;
        self.focused = pane;
        Some(id)
    }
    /// Go to tab `n` (1–8) of the focused pane, or its last tab (9).
    pub fn go_to(&mut self, n: usize) -> bool {
        let p = self.focused_mut();
        let at = match n {
            9 => p.tabs.len().checked_sub(1),
            1..=8 => Some(n - 1).filter(|&i| i < p.tabs.len()),
            _ => None,
        };
        match at {
            Some(i) if i != p.active => {
                p.active = i;
                true
            }
            _ => false,
        }
    }
    /// The next (or previous) tab of the focused pane, wrapping.
    pub fn step(&mut self, forward: bool) -> bool {
        let p = self.focused_mut();
        let n = p.tabs.len();
        if n < 2 {
            return false;
        }
        p.active = if forward {
            (p.active + 1) % n
        } else {
            (p.active + n - 1) % n
        };
        true
    }

    /// Split `pane`: a new pane beside it (`Row`) or below it (`Column`)
    /// showing `view`. Focus stays. `None` at the pane limit.
    pub fn split(&mut self, pane: u64, axis: Axis, view: View) -> Option<u64> {
        if self.panes.len() >= MAX_PANES || self.pane(pane).is_none() {
            return None;
        }
        let id = self.fresh_id();
        let tab = self.tab(view);
        self.panes.push(Pane {
            id,
            tabs: vec![tab],
            active: 0,
            linked: false,
            extra: Extra::new(),
        });
        self.layout.replace(pane, |leaf| Layout::Split {
            axis,
            ratio: 0.5,
            first: Box::new(leaf),
            second: Box::new(Layout::Pane(id)),
        });
        Some(id)
    }
    fn drop_pane(&mut self, pane: u64) {
        if self.panes.len() < 2 {
            return;
        }
        let sibling = self.neighbour_after_removal(pane);
        self.layout.remove(pane);
        self.panes.retain(|p| p.id != pane);
        if self.focused == pane {
            self.focused = sibling.unwrap_or_else(|| self.layout.first_pane());
        }
    }
    fn neighbour_after_removal(&self, pane: u64) -> Option<u64> {
        fn find(l: &Layout, pane: u64) -> Option<u64> {
            match l {
                Layout::Pane(_) => None,
                Layout::Split { first, second, .. } => {
                    if **first == Layout::Pane(pane) {
                        Some(second.first_pane())
                    } else if **second == Layout::Pane(pane) {
                        Some(first.first_pane())
                    } else {
                        find(first, pane).or_else(|| find(second, pane))
                    }
                }
            }
        }
        find(&self.layout, pane)
    }
    /// Close a pane and its tabs (they can be reopened). The last pane stays.
    pub fn close_pane(&mut self, pane: u64) -> bool {
        if self.panes.len() < 2 {
            return false;
        }
        let Some(p) = self.pane(pane).cloned() else {
            return false;
        };
        for (i, t) in p.tabs.into_iter().enumerate() {
            self.remember(pane, i, t);
        }
        self.drop_pane(pane);
        true
    }
    /// Close every pane but the focused one.
    pub fn close_other_panes(&mut self) -> usize {
        let others: Vec<u64> = self
            .order()
            .into_iter()
            .filter(|&p| p != self.focused)
            .collect();
        for &p in &others {
            self.close_pane(p);
        }
        others.len()
    }

    /// Each pane's area within `area`.
    pub fn areas(&self, area: Area) -> Vec<(u64, Area)> {
        fn walk(l: &Layout, a: Area, out: &mut Vec<(u64, Area)>) {
            match l {
                Layout::Pane(id) => out.push((*id, a)),
                Layout::Split {
                    axis,
                    ratio,
                    first,
                    second,
                } => {
                    let (x, y) = halves(a, *axis, *ratio);
                    walk(first, x, out);
                    walk(second, y, out);
                }
            }
        }
        let mut out = Vec::new();
        walk(&self.layout, area, &mut out);
        out
    }
    /// The borders between panes within `area`.
    pub fn dividers(&self, area: Area) -> Vec<Divider> {
        fn walk(l: &Layout, a: Area, path: &mut Vec<bool>, out: &mut Vec<Divider>) {
            if let Layout::Split {
                axis,
                ratio,
                first,
                second,
            } = l
            {
                out.push(Divider {
                    path: path.clone(),
                    axis: *axis,
                    area: a,
                    ratio: *ratio,
                });
                let (x, y) = halves(a, *axis, *ratio);
                path.push(false);
                walk(first, x, path, out);
                path.pop();
                path.push(true);
                walk(second, y, path, out);
                path.pop();
            }
        }
        let mut out = Vec::new();
        walk(&self.layout, area, &mut Vec::new(), &mut out);
        out
    }
    /// Set a split's ratio (kept within `MIN_RATIO` of either edge).
    pub fn resize(&mut self, path: &[bool], ratio: f32) -> bool {
        match self.layout.split_at_mut(path) {
            Some(Layout::Split { ratio: r, .. }) if ratio.is_finite() => {
                *r = ratio.clamp(MIN_RATIO, 1.0 - MIN_RATIO);
                true
            }
            _ => false,
        }
    }
    /// The pane next to `from` in `dir`: the one sharing the most edge,
    /// then the nearest.
    pub fn neighbour(&self, from: u64, dir: Direction) -> Option<u64> {
        let areas = self.areas(Area {
            x: 0.0,
            y: 0.0,
            w: 1.0,
            h: 1.0,
        });
        let (_, a) = *areas.iter().find(|(id, _)| *id == from)?;
        let eps = 1e-4;
        areas
            .iter()
            .filter(|(id, _)| *id != from)
            .filter_map(|(id, b)| {
                let (gap, overlap) = match dir {
                    Direction::Left => (a.x - b.right(), span(a.y, a.bottom(), b.y, b.bottom())),
                    Direction::Right => (b.x - a.right(), span(a.y, a.bottom(), b.y, b.bottom())),
                    Direction::Up => (a.y - b.bottom(), span(a.x, a.right(), b.x, b.right())),
                    Direction::Down => (b.y - a.bottom(), span(a.x, a.right(), b.x, b.right())),
                };
                (gap > -eps && overlap > eps).then_some((*id, gap, overlap))
            })
            .min_by(|x, y| {
                x.1.total_cmp(&y.1)
                    .then(y.2.total_cmp(&x.2))
                    .then(x.0.cmp(&y.0))
            })
            .map(|(id, _, _)| id)
    }
    /// Linked panes (other than the focused one) follow `note`. Returns
    /// whether any view changed.
    pub fn follow(&mut self, note: &str) -> bool {
        let focused = self.focused;
        let mut changed = false;
        for p in self
            .panes
            .iter_mut()
            .filter(|p| p.linked && p.id != focused)
        {
            let at = p.active;
            if let Some(t) = p.tabs.get_mut(at).filter(|t| t.view.follows()) {
                let slot = match &mut t.view {
                    View::Graph { note, .. }
                    | View::Outline { note }
                    | View::Connections { note }
                    | View::Pane { note, .. } => note,
                    _ => continue,
                };
                if slot.as_deref() != Some(note) {
                    *slot = Some(note.to_owned());
                    changed = true;
                }
            }
        }
        changed
    }
    /// Drop tabs whose view `keep` refuses (a note that left the notebook).
    /// Panes left empty close; the last pane gets the new-tab page.
    pub fn retain(&mut self, keep: impl Fn(&View) -> bool) -> usize {
        let mut dropped = 0;
        for pane in self.order() {
            let Some(p) = self.pane_mut(pane) else {
                continue;
            };
            let active = p.tabs.get(p.active).map(|t| t.id);
            let before = p.tabs.len();
            p.tabs.retain(|t| keep(&t.view));
            dropped += before - p.tabs.len();
            p.active = active
                .and_then(|a| p.tabs.iter().position(|t| t.id == a))
                .unwrap_or_else(|| p.active.min(p.tabs.len().saturating_sub(1)));
            if p.tabs.is_empty() {
                if self.panes.len() > 1 {
                    self.drop_pane(pane);
                } else {
                    let blank = self.tab(View::Empty);
                    if let Some(p) = self.pane_mut(pane) {
                        p.tabs.push(blank);
                        p.active = 0;
                    }
                }
            }
        }
        self.closed.retain(|c| keep(&c.view));
        for w in &mut self.windows {
            w.tabs.retain(|t| keep(&t.view));
            w.active = w.active.min(w.tabs.len().saturating_sub(1));
        }
        self.windows.retain(|w| !w.tabs.is_empty());
        dropped
    }

    /// A second window showing `view`. `None` at the window limit.
    pub fn open_window(&mut self, view: View) -> Option<u64> {
        if self.windows.len() >= MAX_WINDOWS {
            return None;
        }
        let id = self.fresh_id();
        let tab = self.tab(view);
        self.windows.push(NoteWindow {
            id,
            tabs: vec![tab],
            active: 0,
        });
        Some(id)
    }
    /// Close tab `index` of a window; a window left without tabs closes.
    pub fn close_window_tab(&mut self, window: u64, index: usize) {
        if let Some(w) = self.windows.iter_mut().find(|w| w.id == window) {
            if index < w.tabs.len() {
                w.tabs.remove(index);
                if index < w.active || w.active >= w.tabs.len() {
                    w.active = w.active.saturating_sub(1);
                }
            }
        }
        self.windows.retain(|w| !w.tabs.is_empty());
    }

    /// The session parts this layout makes: panes, layout and the focused index.
    pub fn to_saved(&self, scroll: impl Fn(&Tab) -> f32) -> (Vec<SavedPane>, SavedLayout, usize) {
        let order = self.order();
        let panes = order
            .iter()
            .filter_map(|id| self.pane(*id))
            .map(|p| SavedPane {
                tabs: p
                    .tabs
                    .iter()
                    .map(|t| {
                        let mut s = saved_tab(&t.view);
                        s.pinned = t.pinned;
                        let y = scroll(t);
                        s.scroll = if y.is_finite() {
                            y.max(0.0).round()
                        } else {
                            0.0
                        };
                        s.extra = t.extra.clone();
                        s
                    })
                    .collect(),
                active: p.active,
                linked: p.linked,
                extra: p.extra.clone(),
            })
            .collect();
        fn layout(l: &Layout, order: &[u64]) -> SavedLayout {
            match l {
                Layout::Pane(id) => SavedLayout {
                    pane: order.iter().position(|p| p == id),
                    ..Default::default()
                },
                Layout::Split {
                    axis,
                    ratio,
                    first,
                    second,
                } => SavedLayout {
                    pane: None,
                    axis: match axis {
                        Axis::Row => "row".into(),
                        Axis::Column => "column".into(),
                    },
                    ratio: (*ratio * 1000.0).round() / 1000.0,
                    children: vec![layout(first, order), layout(second, order)],
                },
            }
        }
        let focused = order.iter().position(|p| *p == self.focused).unwrap_or(0);
        (panes, layout(&self.layout, &order), focused)
    }

    /// The layout a session describes. Tabs `keep` refuses (missing notes,
    /// kinds from newer builds) are dropped quietly; a damaged layout falls
    /// back to the panes side by side.
    pub fn from_saved(session: &Session, keep: impl Fn(&View) -> bool) -> Self {
        let mut wb = Workbench {
            panes: Vec::new(),
            layout: Layout::Pane(0),
            focused: 0,
            closed: Vec::new(),
            windows: Vec::new(),
            next: 1,
        };
        let mut ids = Vec::new();
        for saved in session.panes.iter().take(MAX_PANES) {
            let id = wb.fresh_id();
            let mut tabs = Vec::new();
            // The saved active tab, else the next kept tab, else the one before.
            let (mut exact, mut after, mut before) = (None, None, None);
            for (i, s) in saved.tabs.iter().take(MAX_TABS).enumerate() {
                let Some(view) = view_of(s).filter(|v| keep(v)) else {
                    continue;
                };
                match i.cmp(&saved.active) {
                    std::cmp::Ordering::Equal => exact = Some(tabs.len()),
                    std::cmp::Ordering::Less => before = Some(tabs.len()),
                    std::cmp::Ordering::Greater => after = after.or(Some(tabs.len())),
                }
                let mut tab = wb.tab(view);
                tab.pinned = s.pinned;
                tab.scroll = if s.scroll.is_finite() {
                    s.scroll.max(0.0)
                } else {
                    0.0
                };
                tab.extra = s.extra.clone();
                tabs.push(tab);
            }
            ids.push((id, !tabs.is_empty()));
            let active = exact.or(after).or(before).unwrap_or(0);
            wb.panes.push(Pane {
                id,
                tabs,
                active,
                linked: saved.linked,
                extra: saved.extra.clone(),
            });
        }
        let pane_ids: Vec<u64> = ids.iter().map(|(id, _)| *id).collect();
        let built = session.layout.as_ref().and_then(|l| {
            let mut used = Vec::new();
            let layout = layout_of(l, &pane_ids, &mut used, 0)?;
            (used.len() == pane_ids.len()).then_some(layout)
        });
        wb.layout = built.unwrap_or_else(|| {
            let mut ids = pane_ids.iter().rev();
            let mut layout = ids.next().map_or(Layout::Pane(0), |id| Layout::Pane(*id));
            for id in ids {
                layout = Layout::Split {
                    axis: Axis::Row,
                    ratio: 0.5,
                    first: Box::new(Layout::Pane(*id)),
                    second: Box::new(layout),
                };
            }
            layout
        });
        wb.focused = pane_ids
            .get(session.focused)
            .copied()
            .unwrap_or_else(|| pane_ids.first().copied().unwrap_or(0));
        // Panes whose tabs all went close; an empty window starts fresh.
        for (id, has_tabs) in ids {
            if !has_tabs {
                wb.drop_pane(id);
            }
        }
        if wb.panes.is_empty() || wb.panes.iter().all(|p| p.tabs.is_empty()) {
            return Workbench::default();
        }
        if wb.pane(wb.focused).is_none() {
            wb.focused = wb.layout.first_pane();
        }
        wb
    }
}

fn span(a0: f32, a1: f32, b0: f32, b1: f32) -> f32 {
    (a1.min(b1) - a0.max(b0)).max(0.0)
}

fn halves(a: Area, axis: Axis, ratio: f32) -> (Area, Area) {
    let r = ratio.clamp(MIN_RATIO, 1.0 - MIN_RATIO);
    match axis {
        Axis::Row => {
            let w = a.w * r;
            (
                Area { w, ..a },
                Area {
                    x: a.x + w,
                    w: a.w - w,
                    ..a
                },
            )
        }
        Axis::Column => {
            let h = a.h * r;
            (
                Area { h, ..a },
                Area {
                    y: a.y + h,
                    h: a.h - h,
                    ..a
                },
            )
        }
    }
}

fn layout_of(l: &SavedLayout, panes: &[u64], used: &mut Vec<u64>, depth: usize) -> Option<Layout> {
    if depth > 6 {
        return None;
    }
    if let Some(i) = l.pane {
        let id = *panes.get(i)?;
        if used.contains(&id) {
            return None;
        }
        used.push(id);
        return Some(Layout::Pane(id));
    }
    let [a, b] = l.children.as_slice() else {
        return None;
    };
    let axis = match l.axis.as_str() {
        "column" => Axis::Column,
        _ => Axis::Row,
    };
    let ratio = if l.ratio.is_finite() && l.ratio > 0.0 {
        l.ratio.clamp(MIN_RATIO, 1.0 - MIN_RATIO)
    } else {
        0.5
    };
    Some(Layout::Split {
        axis,
        ratio,
        first: Box::new(layout_of(a, panes, used, depth + 1)?),
        second: Box::new(layout_of(b, panes, used, depth + 1)?),
    })
}

fn mode_word(m: NoteMode) -> &'static str {
    match m {
        NoteMode::Write => "write",
        NoteMode::Read => "read",
        NoteMode::Source => "source",
    }
}

/// How a view is written in the session file.
pub fn saved_tab(view: &View) -> SavedTab {
    let mut s = SavedTab::default();
    let opt = |n: &Option<String>| n.clone().unwrap_or_default();
    match view {
        View::Note { id, mode } => {
            s.kind = "note".into();
            s.note = id.clone();
            s.mode = mode_word(*mode).into();
        }
        View::Graph { local, note } => {
            s.kind = "graph".into();
            s.local = *local;
            s.note = opt(note);
        }
        View::Canvas { path } => {
            s.kind = "canvas".into();
            s.path = path.clone();
        }
        View::Table { base } => {
            s.kind = "table".into();
            s.path = opt(base);
        }
        View::Search { query } => {
            s.kind = "search".into();
            s.query = query.clone();
        }
        View::Trail => s.kind = "trail".into(),
        View::Outline { note } => {
            s.kind = "outline".into();
            s.note = opt(note);
        }
        View::Connections { note } => {
            s.kind = "connections".into();
            s.note = opt(note);
        }
        // Panes slice: earlier builds skip these kinds.
        View::Pane { kind, note } => {
            s.kind = kind.word().into();
            s.note = opt(note);
        }
        View::Empty => s.kind = "empty".into(),
    }
    s
}

/// The view a saved tab describes; `None` for a kind this build does not know.
pub fn view_of(s: &SavedTab) -> Option<View> {
    let note = (!s.note.is_empty()).then(|| s.note.clone());
    Some(match s.kind.as_str() {
        "note" => View::Note {
            id: note?,
            mode: match s.mode.as_str() {
                "write" => NoteMode::Write,
                "source" => NoteMode::Source,
                _ => NoteMode::Read,
            },
        },
        "graph" => View::Graph {
            local: s.local,
            note,
        },
        "canvas" if !s.path.is_empty() => View::Canvas {
            path: s.path.clone(),
        },
        "table" => View::Table {
            base: (!s.path.is_empty()).then(|| s.path.clone()),
        },
        "search" => View::Search {
            query: s.query.clone(),
        },
        "trail" => View::Trail,
        "outline" => View::Outline { note },
        "connections" => View::Connections { note },
        "empty" => View::Empty,
        // Panes slice.
        word => View::Pane {
            kind: crate::panes::PaneKind::from_word(word)?,
            note,
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn note(id: &str) -> View {
        View::Note {
            id: id.into(),
            mode: NoteMode::Read,
        }
    }
    fn notes(wb: &Workbench, pane: u64) -> Vec<String> {
        wb.pane(pane)
            .unwrap()
            .tabs
            .iter()
            .map(|t| match &t.view {
                View::Note { id, .. } => id.clone(),
                other => format!("{other:?}"),
            })
            .collect()
    }
    fn three() -> Workbench {
        let mut wb = Workbench::default();
        for id in ["a", "b", "c"] {
            wb.open(1, note(id), true);
        }
        wb
    }

    #[test]
    fn tabs_open_after_the_active_one_and_focus_is_optional() {
        let mut wb = three();
        assert_eq!(notes(&wb, 1), ["a", "b", "c"]);
        assert_eq!(wb.focused_pane().active, 2);
        wb.go_to(1);
        // A background tab opens after the active one; the active one stays.
        wb.open(1, note("d"), false);
        assert_eq!(notes(&wb, 1), ["a", "d", "b", "c"]);
        assert_eq!(wb.focused_pane().active, 0);
        // Go to tab 2, to the last tab (9), and past the end (nothing).
        assert!(wb.go_to(2));
        assert_eq!(wb.live().unwrap().view, note("d"));
        assert!(wb.go_to(9));
        assert_eq!(wb.live().unwrap().view, note("c"));
        assert!(!wb.go_to(7));
        assert!(wb.step(true));
        assert_eq!(wb.live().unwrap().view, note("a"));
        // A full pane refuses more tabs.
        for i in 0..MAX_TABS {
            wb.open(1, note(&format!("n{i}")), false);
        }
        assert_eq!(wb.focused_pane().tabs.len(), MAX_TABS);
        assert!(wb.open(1, note("x"), true).is_none());
    }

    #[test]
    fn pinned_tabs_survive_close_commands_and_keep_their_place() {
        let mut wb = three();
        wb.set_pinned(1, 0, true);
        // ⌘W on a pinned tab is refused; its own menu can still close it.
        assert_eq!(wb.close(1, 0, false), Err(Kept::Pinned));
        assert_eq!(notes(&wb, 1), ["a", "b", "c"]);
        assert_eq!(wb.close_others(1, 2), 1);
        assert_eq!(notes(&wb, 1), ["a", "c"]);
        assert_eq!(wb.live().unwrap().view, note("c"));
        wb.open(1, note("d"), true);
        wb.open(1, note("e"), true);
        assert_eq!(wb.close_right(1, 1), 2);
        assert_eq!(notes(&wb, 1), ["a", "c"]);
        assert_eq!(wb.close_all(1), 1);
        assert_eq!(notes(&wb, 1), ["a"]);
        assert!(wb.pane(1).unwrap().tabs[0].pinned);
        // Closing everything, pinned included, leaves the new-tab page.
        wb.close(1, 0, true).unwrap();
        assert_eq!(wb.live().unwrap().view, View::Empty);
    }

    #[test]
    fn closing_shows_a_neighbour_and_undo_reopens_up_to_ten() {
        let mut wb = three();
        wb.go_to(2);
        // Closing the active middle tab shows the one after; the last, the one before.
        wb.close(1, 1, false).unwrap();
        assert_eq!(wb.live().unwrap().view, note("c"));
        wb.close(1, 1, false).unwrap();
        assert_eq!(wb.live().unwrap().view, note("a"));
        assert_eq!(wb.reopen(), Some(wb.live().unwrap().id));
        assert_eq!(notes(&wb, 1), ["a", "c"]);
        wb.reopen();
        assert_eq!(notes(&wb, 1), ["a", "b", "c"]);
        assert_eq!(wb.live().unwrap().view, note("b"));
        assert!(wb.reopen().is_none());
        // The history keeps the ten most recent closings.
        for i in 0..15 {
            wb.open(1, note(&format!("t{i}")), true);
            let at = wb.focused_pane().active;
            wb.close(1, at, false).unwrap();
        }
        assert_eq!(wb.closed.len(), MAX_CLOSED);
        assert_eq!(wb.closed.last().unwrap().view, note("t14"));
        assert_eq!(wb.closed[0].view, note("t5"));
        // A discarded tab is not remembered either.
        let before = wb.closed.len();
        let id = wb.open(1, note("gone"), true).unwrap();
        assert!(wb.discard(id));
        assert_eq!(wb.closed.len(), before);
        assert!(!wb.discard(id));
        // The new-tab page is not remembered.
        let before = wb.closed.len();
        wb.open(1, View::Empty, true);
        let at = wb.focused_pane().active;
        wb.close(1, at, false).unwrap();
        assert_eq!(wb.closed.len(), before);
    }

    #[test]
    fn duplicating_and_dragging_tabs_reorders_and_moves_them_between_panes() {
        let mut wb = three();
        let b = wb.pane(1).unwrap().tabs[1].id;
        wb.duplicate(1, 1).unwrap();
        assert_eq!(notes(&wb, 1), ["a", "b", "b", "c"]);
        assert_eq!(wb.focused_pane().active, 2);
        // Reorder within the pane.
        assert!(wb.move_tab(b, 1, 4));
        assert_eq!(notes(&wb, 1), ["a", "b", "c", "b"]);
        // Drop on another pane: it moves there and that pane takes focus.
        let right = wb.split(1, Axis::Row, note("z")).unwrap();
        assert!(wb.move_tab(b, right, 0));
        assert_eq!(notes(&wb, right), ["b", "z"]);
        assert_eq!(notes(&wb, 1), ["a", "b", "c"]);
        assert_eq!(wb.focused, right);
        // Moving a pane's last tab away closes that pane.
        let z = wb.pane(right).unwrap().tabs[1].id;
        let b2 = wb.pane(right).unwrap().tabs[0].id;
        assert!(wb.move_tab(z, 1, 0));
        assert!(wb.move_tab(b2, 1, 0));
        assert!(wb.pane(right).is_none());
        assert_eq!(wb.panes.len(), 1);
        assert_eq!(wb.layout, Layout::Pane(1));
    }

    #[test]
    fn the_pane_tree_splits_closes_resizes_and_focuses_by_direction() {
        let mut wb = three();
        // [1 | 2], then 2 split down: [1 | 2 / 3], then 1 split down: [1 / 4 | 2 / 3].
        let two = wb.split(1, Axis::Row, note("r")).unwrap();
        let three = wb.split(two, Axis::Column, note("d")).unwrap();
        let four = wb.split(1, Axis::Column, note("e")).unwrap();
        assert_eq!(wb.order(), [1, four, two, three]);
        assert!(
            wb.split(1, Axis::Row, note("x")).is_none(),
            "four panes at most"
        );
        let unit = Area {
            x: 0.0,
            y: 0.0,
            w: 1000.0,
            h: 800.0,
        };
        let areas = wb.areas(unit);
        assert_eq!(
            areas[0].1,
            Area {
                x: 0.0,
                y: 0.0,
                w: 500.0,
                h: 400.0
            }
        );
        assert_eq!(
            areas[3].1,
            Area {
                x: 500.0,
                y: 400.0,
                w: 500.0,
                h: 400.0
            }
        );
        // Focus by direction.
        assert_eq!(wb.neighbour(1, Direction::Right), Some(two));
        assert_eq!(wb.neighbour(1, Direction::Down), Some(four));
        assert_eq!(wb.neighbour(four, Direction::Right), Some(three));
        assert_eq!(wb.neighbour(three, Direction::Up), Some(two));
        assert_eq!(wb.neighbour(three, Direction::Left), Some(four));
        assert_eq!(wb.neighbour(1, Direction::Left), None);
        assert_eq!(wb.neighbour(1, Direction::Up), None);
        // Resize the outer split; it stays within bounds.
        let dividers = wb.dividers(unit);
        assert_eq!(dividers.len(), 3);
        assert!(wb.resize(&[], 0.7));
        assert!((wb.areas(unit)[0].1.w - 700.0).abs() < 0.01);
        assert!(wb.resize(&[true], 0.01));
        assert!((wb.areas(unit)[2].1.h - 800.0 * MIN_RATIO).abs() < 0.01);
        assert!(!wb.resize(&[true, true], 0.4), "a pane has no ratio");
        // Close a pane: its sibling takes the space, its tabs can be reopened.
        wb.focused = two;
        assert!(wb.close_pane(two));
        assert_eq!(wb.focused, three);
        assert_eq!(wb.order(), [1, four, three]);
        assert_eq!(wb.areas(unit)[2].1.h, 800.0);
        assert_eq!(wb.closed.last().unwrap().view, note("r"));
        assert_eq!(wb.close_other_panes(), 2);
        assert_eq!(wb.order(), [three]);
        assert!(!wb.close_pane(three), "the last pane stays");
    }

    #[test]
    fn linked_panes_follow_the_active_note() {
        let mut wb = three();
        let side = wb
            .split(
                1,
                Axis::Row,
                View::Graph {
                    local: true,
                    note: Some("a".into()),
                },
            )
            .unwrap();
        wb.pane_mut(side).unwrap().linked = true;
        assert!(wb.follow("b"));
        assert_eq!(wb.pane(side).unwrap().tabs[0].view.note(), Some("b"));
        assert!(!wb.follow("b"));
        // The focused pane never follows itself.
        wb.focused = side;
        assert!(!wb.follow("c"));
    }

    #[test]
    fn a_layout_saves_and_restores_dropping_missing_notes() {
        let mut wb = three();
        wb.set_pinned(1, 0, true);
        let two = wb
            .split(
                1,
                Axis::Row,
                View::Canvas {
                    path: "Board.canvas".into(),
                },
            )
            .unwrap();
        wb.split(
            two,
            Axis::Column,
            View::Search {
                query: "tag:x".into(),
            },
        );
        wb.resize(&[], 0.6);
        wb.focused = two;
        let (panes, layout, focused) = wb.to_saved(|t| if t.pinned { 40.0 } else { 0.0 });
        let session = Session {
            panes,
            layout: Some(layout),
            focused,
            ..Default::default()
        };
        session.validate().unwrap();
        let text = serde_json::to_string(&session).unwrap();
        let back: Session = serde_json::from_str(&text).unwrap();
        let restored = Workbench::from_saved(&back, |v| v.note() != Some("b"));
        assert_eq!(restored.panes.len(), 3);
        let first = restored.order()[0];
        assert_eq!(notes(&restored, first), ["a", "c"]);
        assert!(restored.pane(first).unwrap().tabs[0].pinned);
        assert_eq!(restored.pane(first).unwrap().tabs[0].scroll, 40.0);
        // "c" was active and stays active.
        assert_eq!(restored.pane(first).unwrap().active, 1);
        assert_eq!(
            restored.pane(restored.focused).unwrap().tabs[0].view,
            View::Canvas {
                path: "Board.canvas".into()
            }
        );
        let unit = Area {
            x: 0.0,
            y: 0.0,
            w: 1.0,
            h: 1.0,
        };
        assert!((restored.areas(unit)[0].1.w - 0.6).abs() < 1e-6);
        // A pane whose every tab is gone closes; nothing left is a fresh start.
        let gone = Workbench::from_saved(&back, |v| matches!(v, View::Note { .. }));
        assert_eq!(gone.panes.len(), 1);
        assert_eq!(
            Workbench::from_saved(&back, |_| false),
            Workbench::default()
        );
        // A damaged layout falls back to the panes side by side.
        let mut damaged = back.clone();
        damaged.layout = Some(SavedLayout {
            pane: Some(7),
            ..Default::default()
        });
        assert_eq!(Workbench::from_saved(&damaged, |_| true).panes.len(), 3);
        // Kinds from newer builds are skipped.
        let mut newer = back;
        newer.panes[0].tabs.push(SavedTab {
            kind: "hologram".into(),
            ..Default::default()
        });
        assert_eq!(
            Workbench::from_saved(&newer, |_| true)
                .pane(first)
                .unwrap()
                .tabs
                .len(),
            3
        );
    }
}
