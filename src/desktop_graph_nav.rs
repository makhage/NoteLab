//! Graph navigation slice: reading and moving around a large, densely linked
//! graph. Find in graph (names, aliases and paths; the query language when
//! the text starts with an operator), focus mode (a note's neighbourhood
//! lit, stepped through by keyboard, with a history), cluster view (folders
//! or groups as bubbles with aggregated links), the minimap, and the colour
//! legend that isolates a folder, tag or group. The pure logic lives in
//! `graph_overview.rs`; this file holds the state and draws the controls.
use super::filters::group_color;
use super::overview::{self, Adjacency, Clusters, FindItem, MiniMap, Unit};
use super::*;
use crate::graph_preferences::{ColorBy, GroupColor, CLUSTER_VIEW_NOTES};
use std::collections::BTreeSet;

/// The find field's placeholder.
pub(super) const FIND_HINT: &str = "Find a note";
/// Suggestions listed under the find field, at most.
const SUGGESTIONS: usize = 8;
/// Earlier focuses kept for Back, at most.
const HISTORY: usize = 24;
/// The minimap's largest size.
const MINIMAP: Vec2 = Vec2::new(176.0, 116.0);
/// Minimap density cells, in map points.
const MINIMAP_CELL: f32 = 3.0;

/// Focus mode: a note whose neighbourhood stays lit, the note the keyboard
/// is on within it, and the earlier focuses (for Back).
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Focus {
    pub centre: String,
    pub cursor: String,
    pub history: Vec<String>,
}

/// What colours notes, in effect.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum Paint {
    Folder,
    Tag,
    Group,
    Plain,
}

/// A note's colour: a palette slot, a group's colour, or neutral.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Slot {
    Neutral,
    Palette(u8),
    Group(GroupColor),
}

/// Twelve hues for folders and tags, chosen to stay apart in lightness as
/// well as hue (so most pairs survive colour blindness), each lifted for
/// dark paper. The largest categories take the first, most distinct ones.
const PALETTE: [((u8, u8, u8), (u8, u8, u8)); 12] = [
    ((68, 84, 186), (140, 150, 245)),  // indigo
    ((214, 128, 24), (242, 168, 82)),  // orange
    ((26, 150, 128), (78, 204, 176)),  // teal
    ((196, 82, 112), (236, 132, 156)), // rose
    ((56, 148, 206), (118, 194, 238)), // sky
    ((128, 128, 34), (190, 190, 92)),  // olive
    ((150, 72, 160), (208, 132, 216)), // purple
    ((44, 120, 62), (104, 190, 120)),  // green
    ((150, 44, 82), (220, 106, 146)),  // wine
    ((188, 156, 40), (226, 202, 104)), // sand
    ((136, 96, 62), (196, 152, 112)),  // brown
    ((84, 108, 140), (152, 172, 198)), // steel
];

pub(super) fn palette(index: u8) -> Color32 {
    let (light, dark) = PALETTE[index as usize % PALETTE.len()];
    super::super::theme::pick(light, dark)
}
pub(super) fn slot_color(slot: Slot) -> Color32 {
    match slot {
        Slot::Neutral => slate(),
        Slot::Palette(i) => palette(i),
        Slot::Group(g) => group_color(g),
    }
}
/// A colour darkened (light paper) or lifted (dark paper) for text.
pub(super) fn text_tone(c: Color32) -> Color32 {
    let (k, base) = if super::super::theme::dark() {
        (0.75, 255.0 * 0.25)
    } else {
        (0.72, 0.0)
    };
    let f = |v: u8| (f32::from(v) * k + base).round().min(255.0) as u8;
    Color32::from_rgb(f(c.r()), f(c.g()), f(c.b()))
}
/// `a` mixed toward `b` by `t`.
pub(super) fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    let m = |x: u8, y: u8| (f32::from(x) + (f32::from(y) - f32::from(x)) * t).round() as u8;
    Color32::from_rgb(m(a.r(), b.r()), m(a.g(), b.g()), m(a.b(), b.b()))
}

/// Per data generation, groups and colouring: what the graph needs to read
/// a large picture, computed once.
pub(super) struct Overview {
    pub key: (u64, u64, Paint),
    pub adjacency: Adjacency,
    /// Nodes by importance, most important first, and each node's place.
    pub order: Vec<usize>,
    pub place: Vec<u32>,
    /// Layout clusters and cluster view bubbles: groups when any are set,
    /// else top-level folders.
    pub clusters: Clusters,
    /// Colour categories (folders or tags) for the legend, and the notes in
    /// each (attachments and unresolved links have their own colours).
    pub categories: Clusters,
    pub category_notes: Vec<usize>,
    pub paint: Paint,
    /// Each node's colour slot, and each cluster's (shared by all its
    /// notes, else neutral).
    pub slots: Vec<Slot>,
    pub cluster_slots: Vec<Slot>,
    pub size_scale: f32,
    /// Per link: its ends lie in different clusters.
    pub cross: Vec<bool>,
    /// Links in drawing order: across clusters first, so links inside a
    /// cluster draw over them.
    pub edge_order: Vec<u32>,
    /// Links inside each cluster and to other clusters.
    pub inside: Vec<usize>,
    pub outside: Vec<usize>,
}

/// One find result, for a data generation and text.
pub(super) struct Found {
    pub generation: u64,
    pub text: String,
    pub ranked: Vec<usize>,
    pub matched: Arc<Vec<bool>>,
    pub count: usize,
    /// Why a query was not applied.
    pub problem: Option<String>,
}

/// Where the camera is gliding.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Goal {
    /// A node in the middle, at least at this zoom.
    Node(usize, f32),
    /// These nodes framed.
    Nodes(Vec<usize>),
    /// Graph labels slice: this world point in the middle of the room
    /// below the header, at this zoom (a hub's arrangement).
    Point(Vec2, f32),
    /// Graph labels slice: back to this pan and zoom (after an unlock).
    Camera(Vec2, f32),
}

/// What the legend isolates.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum Isolate {
    Category(u16),
    Group(u8),
}

#[derive(Default)]
pub(super) struct Nav {
    pub overview: Option<Arc<Overview>>,
    pub groups_version: u64,
    pub hubs: Option<(u64, f32, Arc<Vec<bool>>)>,
    // Find.
    pub find: String,
    pub find_focus: bool,
    pub popup: bool,
    pub popup_rect: Area,
    pub pick: usize,
    pub find_items: Option<(u64, Arc<Vec<FindItem>>)>,
    pub found: Option<Found>,
    // Focus.
    pub focus: Option<Focus>,
    pub only: bool,
    pub lit: Option<(u64, String, usize, Arc<Vec<u8>>)>,
    pub last_current: Option<String>,
    pub requested: Option<String>,
    // Clusters.
    pub clusters_on: bool,
    pub decided: bool,
    pub expanded: BTreeSet<u16>,
    pub aggregate: Option<(u64, Arc<Vec<(Unit, Unit, u32)>>)>,
    pub sent_clusters: Option<Vec<u16>>,
    // Legend.
    pub isolate: Option<Isolate>,
    // Camera.
    pub goal: Option<Goal>,
    pub fit_zoom: f32,
    // Minimap.
    pub minimap: Option<(u64, Arc<Vec<(Rect, Color32)>>)>,
    pub minimap_rect: Area,
    // Pointer state for bubbles and the context menu.
    pub bubble_click: Option<(u16, f64, Pos2)>,
    /// When a bubble's double-click was taken: its click is not a click.
    pub swallow: Option<f64>,
    // "Look closer".
    pub closer: Option<Closer>,
    pub now: f64,
    /// Positions as drawn last frame (layout, or arranged by Look closer).
    pub world: Option<Arc<[Vec2]>>,
    /// The folder legend is open (None: open when the canvas is large).
    pub legend_open: Option<bool>,
    /// The part of the canvas the camera frames (beside the controls and
    /// the legend), and the room in it for notes.
    pub view: Area,
    pub room: Vec2,
    pub bubble_hover: Option<u16>,
    pub menu: Option<usize>,
    // Graph labels slice: the lock last arranged or framed, a request to
    // arrange again (the room changed), the find's own framing, the room
    // for a hub's arrangement and its centre, the canvas, the neighbour
    // list (open or not, its rows, the row under the pointer) and the note
    // under the pointer on the graph.
    pub handled_lock: Option<String>,
    pub rearrange: bool,
    pub skip_frame: bool,
    pub arc_room: Vec2,
    pub arc_centre: Vec2,
    pub canvas: Area,
    pub neighbours: Option<Arc<super::labels::Neighbours>>,
    pub list_open: Option<bool>,
    #[allow(clippy::type_complexity)]
    pub list_rows: Option<(
        ((u64, usize), (u64, u64, Paint)),
        Arc<Vec<super::labels::ListRow>>,
    )>,
    pub list_hover: Option<usize>,
    pub graph_hover: Option<usize>,
    /// A click's lock waits until then to be framed (a double-click may
    /// still come).
    pub defer_until: f64,
    /// The camera before a lock moved it, and whether it was moved by hand
    /// since (then an unlock leaves it).
    pub camera_before: Option<(Vec2, f32)>,
    pub camera_touched: bool,
    /// The link line under the pointer, its sentence (cached), a path
    /// being picked from a note, and the path shown.
    pub link_hover: Option<(usize, usize)>,
    #[allow(clippy::type_complexity)]
    pub link_text: Option<((u64, usize, usize), Option<Arc<(String, String)>>)>,
    pub path_from: Option<String>,
    /// While picking: the note last clicked that no path reaches.
    pub path_miss: Option<String>,
    pub path: Option<(u64, Arc<Vec<usize>>)>,
    /// The find field, and the widget that had the keyboard last frame
    /// (an Escape that leaves a text field does not also unlock).
    pub find_id: Option<egui::Id>,
    pub prev_focus: Option<egui::Id>,
    /// Where the pointer rests and since when.
    pub pointer_rest: Option<(Pos2, f64)>,
}

/// "Look closer": the locked neighbourhood arranged in rings, gliding in
/// (or back out to the layout when leaving).
pub(super) struct Closer {
    pub from: Arc<Vec<Vec2>>,
    pub to: Arc<Vec<Option<Vec2>>>,
    pub start: f64,
    pub leaving: bool,
    /// The settled arrangement (for the layout positions it was made from).
    pub settled: Option<(usize, Arc<[Vec2]>)>,
    /// Graph labels slice: a hub's neighbours in folder arcs (else rings),
    /// and whether Look closer asked for it (else a lock of a hub did).
    pub arcs: Option<Arc<super::labels::ArcView>>,
    pub explicit: bool,
}
/// How long the arrangement takes to glide.
const CLOSER_SECONDS: f64 = 0.45;

/// A screen area remembered between frames (none at first).
#[derive(Clone, Copy, Debug)]
pub(super) struct Area(pub Rect);
impl Default for Area {
    fn default() -> Self {
        Self(Rect::NOTHING)
    }
}

/// A cluster in cluster view: collapsed (one bubble) or open (a ring).
#[derive(Clone, Debug)]
pub(super) struct Bubble {
    pub cluster: u16,
    pub centre: Pos2,
    pub radius: f32,
    pub count: usize,
    pub collapsed: bool,
    /// A locked neighbourhood reaches into it.
    pub lit: bool,
}

pub(super) fn hash_of(value: impl std::hash::Hash) -> u64 {
    use std::hash::Hasher;
    let mut h = std::collections::hash_map::DefaultHasher::new();
    value.hash(&mut h);
    h.finish()
}

impl GraphCanvas {
    /// The displayed data's identity: its generation and allocation, so
    /// caches follow data replaced in place too.
    pub(super) fn data_key(&self) -> u64 {
        hash_of((self.generation, Arc::as_ptr(&self.data) as usize))
    }
    /// What colours the notes now.
    pub(super) fn paint(&self) -> Paint {
        let grouped = self.grouped();
        match self.color_by {
            ColorBy::Auto if grouped => Paint::Group,
            ColorBy::Auto if self.folder_colors => Paint::Folder,
            ColorBy::Auto => Paint::Plain,
            ColorBy::Folder => Paint::Folder,
            ColorBy::Tag => Paint::Tag,
            ColorBy::Group => Paint::Group,
        }
    }
    pub(super) fn grouped(&self) -> bool {
        self.group_state
            .legend
            .iter()
            .any(|row| !row.query.is_empty())
    }
    /// The overview for the data shown now, computed when the data, the
    /// groups or the colouring change.
    pub(super) fn refresh_overview(&mut self, s: &Snapshot) -> Arc<Overview> {
        let paint = self.paint();
        let key = (self.data_key(), self.nav.groups_version, paint);
        if let Some(o) = self.nav.overview.as_ref().filter(|o| o.key == key) {
            return o.clone();
        }
        let data = self.data.clone();
        let n = data.nodes.len();
        let reuse = self
            .nav
            .overview
            .as_ref()
            .filter(|o| o.key.0 == self.data_key());
        let (adjacency, order, place, size_scale) = match reuse {
            Some(o) => (
                o.adjacency.clone(),
                o.order.clone(),
                o.place.clone(),
                o.size_scale,
            ),
            None => {
                let adjacency = Adjacency::new(n, &data.edges);
                let (order, place) = overview::importance(&adjacency);
                (adjacency, order, place, graph_layout::size_scale(&data))
            }
        };
        let grouped = self.grouped();
        let group_names: Vec<String> = self
            .group_state
            .legend
            .iter()
            .enumerate()
            .map(|(k, row)| {
                if row.query.is_empty() {
                    format!("Group {}", k + 1)
                } else {
                    row.query.clone()
                }
            })
            .collect();
        let group_keys = overview::group_keys(&self.group_state.index, &group_names);
        let folder_keys = overview::folder_keys(&data);
        let clusters = Clusters::from_keys(
            if grouped { &group_keys } else { &folder_keys },
            overview::MAX_CLUSTERS,
        );
        let categories = match paint {
            Paint::Folder => Clusters::from_keys(&folder_keys, overview::MAX_CATEGORIES),
            Paint::Tag => {
                let tags = self.extras.note_tags(s);
                let per_node: Vec<Vec<String>> = data
                    .nodes
                    .iter()
                    .map(|node| {
                        node.note
                            .and_then(|k| tags.get(k).cloned())
                            .unwrap_or_default()
                    })
                    .collect();
                Clusters::from_keys(&overview::tag_keys(&per_node), overview::MAX_CATEGORIES)
            }
            Paint::Group | Paint::Plain => Clusters {
                of: vec![0; n],
                names: vec![String::new()],
                sizes: vec![n],
            },
        };
        let slots: Vec<Slot> = (0..n)
            .map(|i| match paint {
                Paint::Folder | Paint::Tag => {
                    let c = categories.of[i];
                    if categories.names[c as usize] == overview::OTHER_NAME {
                        Slot::Neutral
                    } else {
                        Slot::Palette(c as u8)
                    }
                }
                Paint::Group => self
                    .group_state
                    .colors
                    .get(i)
                    .copied()
                    .flatten()
                    .map_or(Slot::Neutral, Slot::Group),
                Paint::Plain => Slot::Neutral,
            })
            .collect();
        let mut cluster_slots: Vec<Option<Slot>> = vec![None; clusters.len()];
        let mut mixed = vec![false; clusters.len()];
        for (i, node) in data.nodes.iter().enumerate() {
            if node.kind != NodeKind::Note {
                continue;
            }
            let c = clusters.of[i] as usize;
            match cluster_slots[c] {
                None => cluster_slots[c] = Some(slots[i]),
                Some(s) if s != slots[i] => mixed[c] = true,
                _ => {}
            }
        }
        let cluster_slots = cluster_slots
            .into_iter()
            .zip(mixed)
            .map(|(s, m)| {
                if m {
                    Slot::Neutral
                } else {
                    s.unwrap_or(Slot::Neutral)
                }
            })
            .collect();
        let mut category_notes = vec![0; categories.len()];
        for (i, node) in data.nodes.iter().enumerate() {
            if node.kind == NodeKind::Note {
                category_notes[categories.of[i] as usize] += 1;
            }
        }
        let cross: Vec<bool> = data
            .edges
            .iter()
            .map(|&(a, b)| clusters.of[a] != clusters.of[b])
            .collect();
        let mut inside = vec![0; clusters.len()];
        let mut outside = vec![0; clusters.len()];
        for (&(a, b), &x) in data.edges.iter().zip(&cross) {
            if x {
                outside[clusters.of[a] as usize] += 1;
                outside[clusters.of[b] as usize] += 1;
            } else {
                inside[clusters.of[a] as usize] += 1;
            }
        }
        let edge_order = (0..data.edges.len() as u32)
            .filter(|e| cross[*e as usize])
            .chain((0..data.edges.len() as u32).filter(|e| !cross[*e as usize]))
            .collect();
        let o = Arc::new(Overview {
            key,
            adjacency,
            order,
            place,
            clusters,
            categories,
            category_notes,
            paint,
            slots,
            cluster_slots,
            size_scale,
            cross,
            edge_order,
            inside,
            outside,
        });
        self.nav.overview = Some(o.clone());
        self.nav.aggregate = None;
        self.nav.minimap = None;
        // A changed legend can no longer isolate what it named.
        if matches!(self.nav.isolate, Some(Isolate::Category(c)) if c as usize >= o.categories.len())
        {
            self.nav.isolate = None;
        }
        // Large notebooks open in cluster view (once, unless turned off).
        if !self.nav.decided && n > 0 {
            self.nav.decided = true;
            self.nav.clusters_on = self.cluster_view
                && !self.local
                && self.data.total_notes > CLUSTER_VIEW_NOTES
                && o.clusters.len() >= 2;
        }
        o
    }
    /// Each node's cluster for the layout's folder pull (none around a
    /// local note).
    pub(super) fn layout_clusters(&self, o: &Overview) -> Vec<u16> {
        if self.local {
            vec![graph_layout::NO_CLUSTER; o.clusters.of.len()]
        } else {
            o.clusters.of.clone()
        }
    }
    /// Tell the running layout when clusters change (groups edited).
    pub(super) fn sync_clusters(&mut self, o: &Overview) {
        let layout = self.layout_clusters(o);
        if self.nav.sent_clusters.as_ref() != Some(&layout) {
            if let Some(worker) = &self.worker {
                worker.send(Command::Clusters(layout.clone()));
            }
            self.nav.sent_clusters = Some(layout);
        }
    }
    /// Hubs at the current threshold, once per data generation and change.
    pub(super) fn hub_flags(&mut self) -> Arc<Vec<bool>> {
        let percent = self.hub_percent;
        let key = self.data_key();
        if let Some((g, p, flags)) = &self.nav.hubs {
            if *g == key && *p == percent {
                return flags.clone();
            }
        }
        let degrees: Vec<usize> = self.data.nodes.iter().map(|n| n.degree).collect();
        let flags = Arc::new(overview::hubs(&degrees, percent));
        self.nav.hubs = Some((key, percent, flags.clone()));
        flags
    }
    /// Whether cluster view applies now.
    pub(super) fn cluster_view_on(&self, o: &Overview) -> bool {
        self.nav.clusters_on && !self.local && o.clusters.len() >= 2
    }

    // ------------------------------------------------------------ focus

    /// The node a focus names, if displayed.
    pub(super) fn index_of(&self, id: &str) -> Option<usize> {
        self.data.nodes.iter().position(|n| n.id == id)
    }
    /// Focus on `id`: its neighbourhood lights up. An earlier focus goes to
    /// the history (for Back) unless it is the same note.
    pub(super) fn focus_on(&mut self, id: &str) {
        // Graph labels slice: a lock and a path are not shown together.
        self.nav.path = None;
        self.nav.path_from = None;
        // Graph labels slice: `lock_changed` arranges or frames the new lock
        // (Looking closer follows it there).
        match &mut self.nav.focus {
            Some(f) if f.centre == id => f.cursor = id.to_owned(),
            Some(f) => {
                let old = std::mem::replace(&mut f.centre, id.to_owned());
                f.history.push(old);
                if f.history.len() > HISTORY {
                    f.history.remove(0);
                }
                f.cursor = id.to_owned();
            }
            None => {
                self.nav.focus = Some(Focus {
                    centre: id.to_owned(),
                    cursor: id.to_owned(),
                    history: Vec::new(),
                })
            }
        }
    }
    /// Back to the previous focus. Returns its node.
    pub(super) fn focus_back(&mut self) -> Option<usize> {
        let f = self.nav.focus.as_mut()?;
        let previous = f.history.pop()?;
        f.centre.clone_from(&previous);
        f.cursor = previous;
        self.index_of(&self.nav.focus.as_ref()?.centre.clone())
    }
    /// Jump to an earlier focus in the history (dropping the later ones).
    pub(super) fn focus_history(&mut self, at: usize) -> Option<usize> {
        let f = self.nav.focus.as_mut()?;
        if at >= f.history.len() {
            return None;
        }
        let id = f.history[at].clone();
        f.history.truncate(at);
        f.centre.clone_from(&id);
        f.cursor = id;
        self.index_of(&self.nav.focus.as_ref()?.centre.clone())
    }
    pub(super) fn clear_focus(&mut self) {
        self.nav.focus = None;
        self.nav.only = false;
        self.leave_closer();
        // Graph labels slice: the camera glides back to where it was before
        // the lock moved it, unless it was moved by hand meanwhile.
        if let Some((pan, zoom)) = self.nav.camera_before.take() {
            if !self.nav.camera_touched && !self.auto_fit {
                self.nav.goal = Some(Goal::Camera(pan, zoom));
            }
        }
    }
    /// Look closer: arrange the locked neighbourhood in rings around its
    /// note (gliding there) and frame it.
    pub(super) fn look_closer(&mut self, ui: &egui::Ui, s: &Snapshot, o: &Overview, real: &[Vec2]) {
        // Graph labels slice: a hub's many neighbours go in folder arcs.
        self.nav.handled_lock = self.nav.focus.as_ref().map(|f| f.centre.clone());
        if self.arrange_hub(ui, s, o, real, true) {
            return;
        }
        let Some(centre) = self
            .nav
            .focus
            .as_ref()
            .and_then(|f| self.index_of(&f.centre))
        else {
            return;
        };
        let Some(lit) = self.lit(o) else {
            return;
        };
        if real.len() != lit.len() {
            return;
        }
        // Stretch the rings to the view, leaving room beside them for labels.
        let room = self.nav.room;
        let aspect = if room.y > 1.0 {
            (room.x - 160.0).max(room.y * 0.5) / room.y
        } else {
            1.0
        };
        let to = overview::rings(centre, &lit, real, self.forces.spacing.max(1.0), aspect);
        let from: Vec<Vec2> = self
            .nav
            .world
            .as_ref()
            .filter(|w| w.len() == real.len())
            .map_or_else(|| real.to_vec(), |w| w.to_vec());
        let members: Vec<usize> = (0..lit.len()).filter(|&i| lit[i] != u8::MAX).collect();
        self.nav.closer = Some(Closer {
            from: Arc::new(from),
            to: Arc::new(to),
            start: self.nav.now,
            leaving: false,
            settled: None,
            arcs: None,
            explicit: true,
        });
        self.nav.goal = Some(Goal::Nodes(members));
        self.auto_fit = false;
    }
    /// Glide the arranged notes back to their layout places.
    pub(super) fn leave_closer(&mut self) {
        let Some(c) = &self.nav.closer else {
            return;
        };
        if c.leaving {
            return;
        }
        match self.nav.world.clone() {
            Some(world) => {
                self.nav.closer = Some(Closer {
                    from: Arc::new(world.to_vec()),
                    to: Arc::new(vec![None; world.len()]),
                    start: self.nav.now,
                    leaving: true,
                    settled: None,
                    arcs: None,
                    explicit: false,
                })
            }
            None => self.nav.closer = None,
        }
    }
    /// Whether the notes are arranged to look closer (not leaving).
    pub(super) fn closer_on(&self) -> bool {
        self.nav.closer.as_ref().is_some_and(|c| !c.leaving)
    }
    /// Positions as drawn: the layout's, or arranged to look closer (and
    /// whether they are still gliding).
    pub(super) fn closer_world(&mut self, real: &Arc<[Vec2]>) -> (Arc<[Vec2]>, bool) {
        let now = self.nav.now;
        let Some(c) = &mut self.nav.closer else {
            return (real.clone(), false);
        };
        let t = ((now - c.start) / CLOSER_SECONDS).clamp(0.0, 1.0) as f32;
        if t >= 1.0 && c.leaving {
            self.nav.closer = None;
            return (real.clone(), false);
        }
        let key = Arc::as_ptr(real) as *const u8 as usize;
        if t >= 1.0 {
            if let Some((k, settled)) = &c.settled {
                if *k == key && settled.len() == real.len() {
                    return (settled.clone(), false);
                }
            }
        }
        let e = 1.0 - (1.0 - t).powi(3);
        let world: Vec<Vec2> = (0..real.len())
            .map(|i| {
                let to = c.to.get(i).copied().flatten().unwrap_or(real[i]);
                let from = c.from.get(i).copied().unwrap_or(real[i]);
                from + (to - from) * e
            })
            .collect();
        let world: Arc<[Vec2]> = world.into();
        if t >= 1.0 {
            c.settled = Some((key, world.clone()));
        }
        (world, t < 1.0)
    }
    /// Keep focus only while its notes are displayed and the open note was
    /// not changed from outside the graph.
    pub(super) fn check_focus(&mut self, current: &str) {
        let changed = self.nav.last_current.as_deref() != Some(current);
        if changed {
            let ours = self.nav.requested.as_deref() == Some(current);
            let first = self.nav.last_current.is_none();
            if !ours && !first {
                self.clear_focus();
            }
            self.nav.requested = None;
            self.nav.last_current = Some(current.to_owned());
        }
        let gone = self.nav.focus.as_ref().is_some_and(|f| {
            self.index_of(&f.centre).is_none() || self.index_of(&f.cursor).is_none()
        });
        if gone {
            self.clear_focus();
        }
    }
    /// Hop distances from the focus (or the local graph's note), cached per
    /// data generation, note and depth.
    pub(super) fn lit(&mut self, o: &Overview) -> Option<Arc<Vec<u8>>> {
        let centre = match &self.nav.focus {
            Some(f) => f.centre.clone(),
            None if self.local && self.anchored => self.key.as_ref()?.local.as_ref()?.0.clone(),
            None => return None,
        };
        let hops = self.focus_hops.clamp(1, 2);
        let key = self.data_key();
        if let Some((g, c, h, lit)) = &self.nav.lit {
            if *g == key && *c == centre && *h == hops {
                return Some(lit.clone());
            }
        }
        let index = self.index_of(&centre)?;
        let lit = Arc::new(overview::neighbourhood(&o.adjacency, index, hops as u8));
        self.nav.lit = Some((key, centre, hops, lit.clone()));
        Some(lit)
    }

    // ------------------------------------------------------------- find

    /// Ask for the find field to take the keyboard (⌘F).
    pub(in crate::desktop) fn open_find(&mut self) {
        self.nav.find_focus = true;
        self.nav.popup = true;
    }
    /// What find looks at, built the first time find is used on this data.
    fn find_items(&mut self, s: &Snapshot, o: &Overview) -> Arc<Vec<FindItem>> {
        let key = self.data_key();
        if let Some((g, items)) = &self.nav.find_items {
            if *g == key {
                return items.clone();
            }
        }
        let items = Arc::new(
            self.data
                .nodes
                .iter()
                .enumerate()
                .map(|(i, node)| FindItem {
                    title: node.title.clone(),
                    aliases: node
                        .note
                        .and_then(|k| s.notes.get(k))
                        .map(|n| crate::link_format::aliases(&n.text))
                        .unwrap_or_default(),
                    path: node.path.clone(),
                    place: o.place.get(i).copied().unwrap_or(u32::MAX),
                })
                .collect::<Vec<_>>(),
        );
        self.nav.find_items = Some((key, items.clone()));
        items
    }
    /// Find results for the text typed now (cached until either changes).
    /// Text starting with an operator runs the query language instead.
    pub(super) fn found(&mut self, s: &Snapshot, o: &Overview) -> Option<&Found> {
        let text = self.nav.find.trim().to_owned();
        if text.is_empty() {
            self.nav.found = None;
            return None;
        }
        let fresh = self
            .nav
            .found
            .as_ref()
            .is_some_and(|f| f.generation == self.data_key() && f.text == text);
        if !fresh {
            let found = if overview::is_query(&text) {
                match self.queries.evaluate(s, &text) {
                    filters::Outcome::Kept(m) => {
                        let matched: Vec<bool> = self
                            .data
                            .nodes
                            .iter()
                            .map(|n| {
                                n.note
                                    .is_some_and(|k| m.notes.get(k).copied().unwrap_or(false))
                            })
                            .collect();
                        let ranked: Vec<usize> = o
                            .order
                            .iter()
                            .copied()
                            .filter(|&i| matched[i])
                            .take(SUGGESTIONS)
                            .collect();
                        Found {
                            generation: self.data_key(),
                            text: text.clone(),
                            count: matched.iter().filter(|m| **m).count(),
                            ranked,
                            matched: Arc::new(matched),
                            problem: None,
                        }
                    }
                    filters::Outcome::Invalid(e) => Found {
                        generation: self.data_key(),
                        text: text.clone(),
                        ranked: Vec::new(),
                        matched: Arc::new(vec![true; self.data.nodes.len()]),
                        count: 0,
                        problem: Some(e),
                    },
                    filters::Outcome::Empty => return None,
                }
            } else {
                let items = self.find_items(s, o);
                let (ranked, matched) = overview::suggest(&text, &items, SUGGESTIONS);
                Found {
                    generation: self.data_key(),
                    text: text.clone(),
                    count: matched.iter().filter(|m| **m).count(),
                    ranked,
                    matched: Arc::new(matched),
                    problem: None,
                }
            };
            self.nav.found = Some(found);
            self.nav.pick = 0;
            let used: Vec<&str> = std::iter::once(self.query.as_str())
                .chain(self.groups.iter().map(|g| g.query.as_str()))
                .chain(std::iter::once(text.as_str()))
                .collect();
            self.queries.retain(&used);
        }
        self.nav.found.as_ref()
    }
    /// Go to a node: focus on it, open its cluster, and glide the camera
    /// there. Returns the app action for choosing it.
    pub(super) fn go_to(&mut self, index: usize, current: &str, o: &Overview) -> Option<Action> {
        let node = self.data.nodes.get(index)?;
        let id = node.id.clone();
        if self.cluster_view_on(o) {
            self.nav.expanded.insert(o.clusters.of[index]);
        }
        if let Some(Isolate::Category(c)) = self.nav.isolate {
            if o.categories.of.get(index) != Some(&c) {
                self.nav.isolate = None;
            }
        }
        self.focus_on(&id);
        // Graph labels slice: find centres the note (no framing of its
        // neighbourhood; a hub still gets its arrangement).
        self.nav.skip_frame = true;
        let zoom = self.zoom.max((self.nav.fit_zoom * 2.5).clamp(0.5, 1.2));
        self.nav.goal = Some(Goal::Node(index, zoom));
        self.auto_fit = false;
        self.nav.find.clear();
        self.nav.found = None;
        self.nav.popup = false;
        self.nav.requested = Some(id);
        self.pick(index, false, current)
    }
}

// ------------------------------------------------------------------ drawing

/// Row 2 of the header: the counts, or the focus trail and its controls.
pub(super) struct FocusBar {
    pub back: bool,
    pub jump: Option<usize>,
    pub exit: bool,
    pub only: bool,
    pub hops: Option<usize>,
}

impl GraphCanvas {
    /// The find field in the header. Arrow keys move through suggestions,
    /// Enter goes to the highlighted one, Escape clears.
    pub(super) fn find_field(
        &mut self,
        ui: &mut egui::Ui,
        s: &Snapshot,
        o: &Overview,
        width: f32,
    ) -> (egui::Response, Option<usize>) {
        let id = ui.make_persistent_id("graph_find");
        // Graph labels slice: egui lets go of the field on Escape before it
        // sees the key, so a field focused last frame takes it too (Escape
        // clears the text, as it says).
        let focused = ui.memory(|m| m.has_focus(id) || m.had_focus_last_frame(id));
        self.nav.find_id = Some(id);
        let mut chosen = None;
        let mut moved: i32 = 0;
        let mut enter = false;
        let mut escape = false;
        if focused {
            ui.input_mut(|i| {
                i.events.retain(|e| match e {
                    egui::Event::Key {
                        key: egui::Key::ArrowDown,
                        pressed: true,
                        ..
                    } => {
                        moved += 1;
                        false
                    }
                    egui::Event::Key {
                        key: egui::Key::ArrowUp,
                        pressed: true,
                        ..
                    } => {
                        moved -= 1;
                        false
                    }
                    egui::Event::Key {
                        key: egui::Key::Enter,
                        pressed: true,
                        ..
                    } => {
                        enter = true;
                        false
                    }
                    egui::Event::Key {
                        key: egui::Key::Escape,
                        pressed: true,
                        ..
                    } => {
                        escape = true;
                        false
                    }
                    _ => true,
                })
            });
        }
        let response = ui.add(
            egui::TextEdit::singleline(&mut self.nav.find)
                .id(id)
                .hint_text(FIND_HINT)
                .font(egui::FontId::proportional(13.0))
                .char_limit(200)
                .desired_width(width)
                .margin(Vec2::new(8.0, 5.0)),
        );
        let response = response.on_hover_text(
            "Find a note by its name, alias or path (⌘F). Start with an operator such as tag: or path: to search with the query language.",
        );
        if std::mem::take(&mut self.nav.find_focus) {
            response.request_focus();
        }
        if response.changed() || response.gained_focus() {
            self.nav.popup = true;
        }
        if escape {
            if self.nav.find.is_empty() {
                response.surrender_focus();
                self.nav.popup = false;
            } else {
                self.nav.find.clear();
                self.nav.found = None;
            }
        }
        let count = self.found(s, o).map_or(0, |f| f.ranked.len());
        if count > 0 {
            let pick = self.nav.pick as i32 + moved;
            self.nav.pick = pick.rem_euclid(count as i32) as usize;
        }
        if enter {
            chosen = self
                .nav
                .found
                .as_ref()
                .and_then(|f| f.ranked.get(self.nav.pick).copied());
        }
        // The suggestions stay while the pointer is on them (a click there
        // takes the keyboard from the field first).
        let over_popup = ui
            .input(|i| i.pointer.hover_pos())
            .is_some_and(|p| self.nav.popup_rect.0.contains(p));
        if response.lost_focus() && !over_popup {
            self.nav.popup = false;
        }
        (response, chosen)
    }

    /// The suggestions under the find field. Returns a clicked node.
    pub(super) fn find_popup(&mut self, ui: &mut egui::Ui, field: Rect) -> Option<usize> {
        let Some(found) = self.nav.found.as_ref() else {
            self.nav.popup_rect = Area(Rect::NOTHING);
            return None;
        };
        if !self.nav.popup {
            self.nav.popup_rect = Area(Rect::NOTHING);
            return None;
        }
        let rows: Vec<(usize, String, String)> = found
            .ranked
            .iter()
            .map(|&i| {
                let n = &self.data.nodes[i];
                (i, n.title.clone(), n.path.clone())
            })
            .collect();
        let header = match (&found.problem, overview::is_query(&found.text)) {
            (Some(e), _) => Some(format!("Not applied. {e}")),
            (None, true) => Some(format!(
                "{} note{} match",
                found.count,
                if found.count == 1 { "" } else { "s" }
            )),
            (None, false) if rows.is_empty() => Some("No note has that name".to_owned()),
            _ => None,
        };
        let pick = self.nav.pick;
        let mut chosen = None;
        let area = egui::Area::new(ui.id().with("graph_find_popup"))
            .order(egui::Order::Foreground)
            .fixed_pos(field.left_bottom() + Vec2::new(0.0, 4.0))
            .show(ui.ctx(), |ui| {
                egui::Frame::NONE
                    .fill(super::super::theme::surface())
                    .stroke(egui::Stroke::new(1.0, rule()))
                    .corner_radius(8)
                    .inner_margin(egui::Margin::symmetric(4, 4))
                    .shadow(egui::Shadow {
                        offset: [0, 4],
                        blur: 14,
                        spread: 0,
                        color: super::super::theme::shadow_ink(28),
                    })
                    .show(ui, |ui| {
                        let width = field.width().max(280.0);
                        ui.set_width(width);
                        ui.spacing_mut().item_spacing.y = 0.0;
                        if let Some(h) = &header {
                            ui.add_space(3.0);
                            ui.horizontal(|ui| {
                                ui.add_space(8.0);
                                ui.label(RichText::new(h).size(11.5).color(muted()));
                            });
                            ui.add_space(3.0);
                        }
                        for (k, (i, title, path)) in rows.iter().enumerate() {
                            let (rect, response) = ui
                                .allocate_exact_size(Vec2::new(width, 38.0), egui::Sense::click());
                            response.widget_info(|| {
                                egui::WidgetInfo::labeled(
                                    egui::WidgetType::Button,
                                    true,
                                    format!("Go to {title}"),
                                )
                            });
                            if k == pick || response.hovered() {
                                ui.painter()
                                    .rect_filled(rect, 5.0, super::super::theme::hover());
                            }
                            let painter = ui.painter();
                            let t = ui.fonts(|f| {
                                f.layout_no_wrap(
                                    title.clone(),
                                    egui::FontId::proportional(13.0),
                                    ink(),
                                )
                            });
                            let mut job = egui::text::LayoutJob::simple_singleline(
                                path.clone(),
                                egui::FontId::proportional(11.0),
                                muted(),
                            );
                            job.wrap.max_width = width - 20.0;
                            job.wrap.max_rows = 1;
                            job.wrap.break_anywhere = true;
                            let p = ui.fonts(|f| f.layout_job(job));
                            painter.galley(rect.left_top() + Vec2::new(10.0, 4.0), t, ink());
                            painter.galley(rect.left_top() + Vec2::new(10.0, 21.0), p, muted());
                            if response.clicked() {
                                chosen = Some(*i);
                            }
                        }
                    })
            });
        self.nav.popup_rect = Area(area.response.rect);
        chosen
    }

    /// Row 2 in focus mode: Back, the trail of focuses, the depth, "Only
    /// these", and Exit. Each is a real control with an accessible name.
    pub(super) fn focus_bar(&mut self, ui: &mut egui::Ui) -> FocusBar {
        let mut bar = FocusBar {
            back: false,
            jump: None,
            exit: false,
            only: false,
            hops: None,
        };
        let Some(focus) = self.nav.focus.clone() else {
            return bar;
        };
        let title = |id: &str| {
            self.index_of(id)
                .map_or_else(|| id.to_owned(), |i| self.data.nodes[i].title.clone())
        };
        ui.spacing_mut().item_spacing.x = 4.0;
        if ui
            .add_enabled(
                !focus.history.is_empty(),
                chrome::Action::new("Back")
                    .small()
                    .tooltip("Back to the previous focus (Backspace)"),
            )
            .clicked()
        {
            bar.back = true;
        }
        // The trail: the last few focuses, then the focus itself.
        let shown = focus.history.len().saturating_sub(3);
        if shown > 0 {
            ui.label(RichText::new("…").size(12.0).color(muted()));
        }
        for (k, id) in focus.history.iter().enumerate().skip(shown) {
            let name = short(&title(id), 18);
            let r = ui.add(
                egui::Label::new(RichText::new(&name).size(12.0).color(muted()))
                    .sense(egui::Sense::click()),
            );
            r.widget_info(|| {
                egui::WidgetInfo::labeled(
                    egui::WidgetType::Button,
                    true,
                    format!("Focus on {}", title(id)),
                )
            });
            if r.clicked() {
                bar.jump = Some(k);
            }
            ui.label(RichText::new("›").size(12.0).color(muted()));
        }
        ui.label(
            RichText::new(short(&title(&focus.centre), 26))
                .size(12.5)
                .strong()
                .color(ink()),
        );
        ui.add_space(6.0);
        let mut hops = self.focus_hops.clamp(1, 2);
        if let Some(h) = chrome::segmented(ui, &mut hops, &[(1, "1 hop"), (2, "2 hops")]) {
            bar.hops = Some(h);
        }
        if ui
            .add(
                chrome::Action::new("Only these")
                    .small()
                    .toggle(self.nav.only)
                    .tooltip("Show only this neighbourhood and fit it"),
            )
            .clicked()
        {
            bar.only = true;
        }
        if ui
            .add(
                chrome::Action::new("Unlock")
                    .small()
                    .tooltip("Unlock: let go of these notes (Escape)"),
            )
            .clicked()
        {
            bar.exit = true;
        }
        bar
    }

    /// The colour legend for folders or tags: one row per category with its
    /// count; clicking a row shows only that category (again: everything).
    /// Returns the space it takes.
    pub(super) fn category_legend(
        &mut self,
        ui: &mut egui::Ui,
        o: &Overview,
        at: Pos2,
        max: Vec2,
    ) -> Rect {
        let named: Vec<usize> = (0..o.categories.len())
            .filter(|&c| o.category_notes[c] > 0)
            .collect();
        if !matches!(o.paint, Paint::Folder | Paint::Tag)
            || named.len() < 2
            || max.x < 120.0
            || max.y < 40.0
        {
            return Rect::NOTHING;
        }
        let rows = ((max.y - 34.0) / 20.0).floor().max(1.0) as usize;
        let mut chosen = None;
        let mut toggle = false;
        let open = self
            .nav
            .legend_open
            .unwrap_or(max.x >= 230.0 && max.y >= 420.0);
        let rect = ui
            .scope_builder(
                egui::UiBuilder::new()
                    .id_salt("graph_category_legend")
                    .max_rect(Rect::from_min_size(at, max)),
                |ui| {
                    egui::Frame::NONE
                        .fill(super::super::theme::surface())
                        .stroke(egui::Stroke::new(1.0, rule()))
                        .corner_radius(8)
                        .inner_margin(egui::Margin::symmetric(8, 6))
                        .show(ui, |ui| {
                            ui.spacing_mut().item_spacing.y = 0.0;
                            let what = if o.paint == Paint::Tag {
                                "Tags"
                            } else {
                                "Folders"
                            };
                            // The heading opens and closes the legend.
                            let heading = ui.add(
                                egui::Label::new(
                                    RichText::new(format!(
                                        "{what} · {}   {}",
                                        named.len(),
                                        if open { "Hide" } else { "Show" }
                                    ))
                                    .size(11.5)
                                    .color(muted()),
                                )
                                .sense(egui::Sense::click()),
                            );
                            let name = format!(
                                "{} {} legend",
                                if open { "Hide" } else { "Show" },
                                what.to_lowercase()
                            );
                            heading.widget_info(|| {
                                egui::WidgetInfo::labeled(egui::WidgetType::Button, true, &name)
                            });
                            if heading.clicked() {
                                toggle = true;
                            }
                            if !open {
                                return;
                            }
                            ui.add_space(2.0);
                            let count = named.len();
                            let fits = if count > rows { rows - 1 } else { count };
                            for &c in &named[..fits] {
                                let name = &o.categories.names[c];
                                let slot = if name == overview::OTHER_NAME {
                                    Slot::Neutral
                                } else {
                                    Slot::Palette(c as u8)
                                };
                                let on = self.nav.isolate == Some(Isolate::Category(c as u16));
                                let r = legend_row(
                                    ui,
                                    slot_color(slot),
                                    name,
                                    o.category_notes[c],
                                    on,
                                    self.nav.isolate.is_some() && !on,
                                );
                                if r.clicked() {
                                    chosen = Some(c as u16);
                                }
                            }
                            if fits < count {
                                let rest: usize =
                                    named[fits..].iter().map(|&c| o.category_notes[c]).sum();
                                ui.label(
                                    RichText::new(format!("+{} more · {rest}", count - fits))
                                        .size(11.5)
                                        .color(muted()),
                                );
                            }
                        })
                        .response
                        .rect
                },
            )
            .inner;
        if toggle {
            self.nav.legend_open = Some(!open);
        }
        if let Some(c) = chosen {
            self.isolate(Isolate::Category(c), o);
        }
        rect
    }

    /// Show only a category (or a group); the same again shows everything.
    pub(super) fn isolate(&mut self, what: Isolate, o: &Overview) {
        if self.nav.isolate == Some(what) {
            self.nav.isolate = None;
            self.auto_fit = true;
            self.nav.goal = None;
            return;
        }
        self.nav.isolate = Some(what);
        let members: Vec<usize> = (0..self.data.nodes.len())
            .filter(|&i| self.isolated_in(i, o, what))
            .collect();
        if self.cluster_view_on(o) {
            for &i in &members {
                self.nav.expanded.insert(o.clusters.of[i]);
            }
        }
        if !members.is_empty() {
            self.nav.goal = Some(Goal::Nodes(members));
            self.auto_fit = false;
        }
    }
    pub(super) fn isolated_in(&self, i: usize, o: &Overview, what: Isolate) -> bool {
        match what {
            Isolate::Category(c) => o.categories.of.get(i) == Some(&c),
            Isolate::Group(g) => self.group_state.index.get(i).copied().flatten() == Some(g),
        }
    }

    /// The minimap: the whole layout as coloured density, the view as a
    /// rectangle; pressing or dragging on it moves the view there.
    /// Where the minimap goes (bottom right), or nothing when it is off or
    /// the canvas is too small for it.
    pub(super) fn minimap_frame(&self, rect: Rect, nodes: usize) -> Rect {
        let size = Vec2::new(
            MINIMAP.x.min(rect.width() * 0.3),
            MINIMAP.y.min(rect.height() * 0.24),
        );
        if !self.minimap || nodes == 0 || size.x < 90.0 || size.y < 60.0 {
            return Rect::NOTHING;
        }
        Rect::from_min_size(rect.right_bottom() - Vec2::new(12.0, 12.0) - size, size)
    }
    #[allow(clippy::too_many_arguments)]
    pub(super) fn minimap(
        &mut self,
        ui: &mut egui::Ui,
        o: &Overview,
        rect: Rect,
        view: Rect,
        positions: &Arc<[Vec2]>,
        shown: &[bool],
        frame: Rect,
        shapes: &mut Vec<egui::Shape>,
    ) -> Rect {
        let size = frame.size();
        if positions.is_empty() {
            self.nav.minimap_rect = Area(Rect::NOTHING);
            return Rect::NOTHING;
        }
        let (mut min, mut max) = (Vec2::splat(f32::INFINITY), Vec2::splat(f32::NEG_INFINITY));
        for (p, s) in positions.iter().zip(shown) {
            if *s {
                min = min.min(*p);
                max = max.max(*p);
            }
        }
        if !min.x.is_finite() {
            min = Vec2::ZERO;
            max = Vec2::ZERO;
        }
        let map = MiniMap::new(min, max, frame);
        let key = hash_of((
            Arc::as_ptr(positions) as *const u8 as usize,
            self.data_key(),
            o.key.1,
            o.paint,
            super::super::theme::dark(),
            frame.size().x.to_bits(),
            frame.size().y.to_bits(),
            shown.iter().filter(|s| !**s).count(),
            self.nav.isolate,
        ));
        let cells = match &self.nav.minimap {
            Some((k, cells)) if *k == key => cells.clone(),
            _ => {
                // Bin the shown nodes into small cells, coloured by the first
                // node's colour and stronger where more nodes fall.
                let local = MiniMap::new(min, max, Rect::from_min_size(Pos2::ZERO, size));
                let cols = (size.x / MINIMAP_CELL).ceil() as usize;
                let rows = (size.y / MINIMAP_CELL).ceil() as usize;
                let mut bins: Vec<(u32, Slot)> = vec![(0, Slot::Neutral); cols * rows];
                for (i, (p, s)) in positions.iter().zip(shown).enumerate() {
                    if !*s {
                        continue;
                    }
                    let q = local.to_map(*p);
                    let x = ((q.x / MINIMAP_CELL) as usize).min(cols - 1);
                    let y = ((q.y / MINIMAP_CELL) as usize).min(rows - 1);
                    let bin = &mut bins[y * cols + x];
                    if bin.0 == 0 {
                        bin.1 = o.slots.get(i).copied().unwrap_or(Slot::Neutral);
                    }
                    bin.0 += 1;
                }
                let cells: Vec<(Rect, Color32)> = bins
                    .iter()
                    .enumerate()
                    .filter(|(_, b)| b.0 > 0)
                    .map(|(k, (count, slot))| {
                        let strength = (0.45 + 0.2 * (*count as f32).ln()).min(1.0);
                        (
                            Rect::from_min_size(
                                Pos2::new(
                                    (k % cols) as f32 * MINIMAP_CELL,
                                    (k / cols) as f32 * MINIMAP_CELL,
                                ),
                                Vec2::splat(MINIMAP_CELL - 0.5),
                            ),
                            tint(slot_color(*slot), strength),
                        )
                    })
                    .collect();
                let cells = Arc::new(cells);
                self.nav.minimap = Some((key, cells.clone()));
                cells
            }
        };
        shapes.push(egui::Shape::rect_filled(
            frame.translate(Vec2::new(0.0, 2.0)),
            7.0,
            super::super::theme::shadow_ink(14),
        ));
        shapes.push(egui::Shape::Rect(egui::epaint::RectShape::new(
            frame,
            7.0,
            canvas(),
            egui::Stroke::new(1.0, rule()),
            egui::StrokeKind::Inside,
        )));
        for (r, c) in cells.iter() {
            shapes.push(egui::Shape::rect_filled(
                r.translate(frame.min.to_vec2()),
                0.0,
                *c,
            ));
        }
        let viewport = map
            .viewport(rect, view, self.pan, self.zoom)
            .intersect(frame.shrink(1.0));
        if viewport.is_positive() {
            shapes.push(egui::Shape::Rect(egui::epaint::RectShape::new(
                viewport,
                2.0,
                blue().gamma_multiply(0.10),
                egui::Stroke::new(1.5, blue()),
                egui::StrokeKind::Inside,
            )));
        }
        // Pressing or dragging moves the view.
        let response = ui.interact(
            frame,
            ui.make_persistent_id("graph_minimap"),
            egui::Sense::click_and_drag(),
        );
        response.widget_info(|| {
            egui::WidgetInfo::labeled(
                egui::WidgetType::Other,
                true,
                "Minimap: press or drag to move the view",
            )
        });
        if response.is_pointer_button_down_on() || response.dragged() || response.clicked() {
            if let Some(p) = response.interact_pointer_pos() {
                self.nav.camera_touched = true;
                self.pan = map.pan_to(frame.clamp(p), rect, view, self.zoom);
                self.auto_fit = false;
                self.nav.goal = None;
            }
        }
        if response.hovered() {
            ui.ctx().set_cursor_icon(if response.dragged() {
                egui::CursorIcon::Grabbing
            } else {
                egui::CursorIcon::Crosshair
            });
        }
        self.nav.minimap_rect = Area(frame);
        frame
    }
}

/// One legend row: a dot, the name and its count; clickable.
fn legend_row(
    ui: &mut egui::Ui,
    color: Color32,
    name: &str,
    count: usize,
    on: bool,
    faded: bool,
) -> egui::Response {
    let width = ui.available_width().clamp(120.0, 230.0);
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, 20.0), egui::Sense::click());
    response.widget_info(|| {
        egui::WidgetInfo::selected(
            egui::WidgetType::SelectableLabel,
            true,
            on,
            format!("Show only {name}"),
        )
    });
    let painter = ui.painter();
    if on {
        painter.rect_filled(rect, 4.0, super::super::theme::selected());
    } else if response.hovered() {
        painter.rect_filled(rect, 4.0, super::super::theme::hover());
    }
    let alpha = if faded { 0.45 } else { 1.0 };
    painter.circle_filled(
        egui::pos2(rect.left() + 9.0, rect.center().y),
        4.5,
        tint(color, alpha),
    );
    let count = ui
        .fonts(|f| f.layout_no_wrap(count.to_string(), egui::FontId::proportional(11.5), muted()));
    let mut job = egui::text::LayoutJob::simple_singleline(
        name.to_owned(),
        egui::FontId::proportional(12.0),
        tint(ink(), alpha),
    );
    job.wrap.max_width = width - 30.0 - count.size().x - 8.0;
    job.wrap.max_rows = 1;
    job.wrap.break_anywhere = true;
    let label = ui.fonts(|f| f.layout_job(job));
    painter.galley(
        egui::pos2(rect.left() + 20.0, rect.center().y - label.size().y / 2.0),
        label,
        ink(),
    );
    painter.galley(
        egui::pos2(
            rect.right() - 4.0 - count.size().x,
            rect.center().y - count.size().y / 2.0,
        ),
        count,
        muted(),
    );
    response
}

/// "1 note", "2 notes".
pub(super) fn notes(count: usize) -> String {
    format!("{count} note{}", if count == 1 { "" } else { "s" })
}

/// Text cut to `chars` characters with an ellipsis.
pub(super) fn short(text: &str, chars: usize) -> String {
    if text.chars().count() > chars {
        text.chars().take(chars - 1).chain(['…']).collect()
    } else {
        text.to_owned()
    }
}

// ------------------------------------------------- camera, bubbles, labels

impl GraphCanvas {
    /// Glide to frame the locked neighbourhood ("look closer").
    pub(super) fn fit_neighbourhood(&mut self, o: &Overview) {
        // Graph labels slice: an arranged hub is framed by its arrangement.
        if self.arcs_view().is_some() {
            self.nav.rearrange = true;
            return;
        }
        if let Some(lit) = self.lit(o) {
            let members: Vec<usize> = (0..lit.len()).filter(|&i| lit[i] != u8::MAX).collect();
            if !members.is_empty() {
                self.nav.goal = Some(Goal::Nodes(members));
                self.auto_fit = false;
            }
        }
    }
    /// Zoom to a note (in the middle, close enough to read its links) or,
    /// with `cluster`, frame its whole cluster.
    pub(super) fn zoom_to(&mut self, index: usize, cluster: bool, o: &Overview) {
        if cluster {
            if let Some(&c) = o.clusters.of.get(index) {
                self.zoom_to_cluster(c, o);
            }
        } else if index < self.data.nodes.len() {
            if self.cluster_view_on(o) {
                self.nav.expanded.insert(o.clusters.of[index]);
            }
            let zoom = self.zoom.max((self.nav.fit_zoom * 3.0).clamp(0.6, 1.4));
            self.nav.goal = Some(Goal::Node(index, zoom));
            self.auto_fit = false;
        }
    }
    /// Open a cluster and glide to frame its notes.
    pub(super) fn zoom_to_cluster(&mut self, c: u16, o: &Overview) {
        self.nav.expanded.insert(c);
        let members: Vec<usize> = (0..o.clusters.of.len())
            .filter(|&i| o.clusters.of[i] == c)
            .collect();
        if !members.is_empty() {
            self.nav.goal = Some(Goal::Nodes(members));
            self.auto_fit = false;
        }
    }
    /// Each cluster's bubble (collapsed) or ring (open), on screen. A bubble
    /// is sized by its notes and shrunk together with the others until no
    /// two overlap.
    pub(super) fn bubbles(
        &self,
        o: &Overview,
        positions: &[Vec2],
        filtered: &[bool],
        rect: Rect,
    ) -> Vec<Bubble> {
        let k = o.clusters.len();
        let mut sum = vec![Vec2::ZERO; k];
        let mut count = vec![0usize; k];
        for (i, p) in positions.iter().enumerate() {
            if !filtered[i] {
                let c = o.clusters.of[i] as usize;
                sum[c] += *p;
                count[c] += 1;
            }
        }
        let centre: Vec<Vec2> = sum
            .iter()
            .zip(&count)
            .map(|(s, c)| if *c > 0 { *s / *c as f32 } else { Vec2::ZERO })
            .collect();
        let mut reach = vec![0.0f32; k];
        for (i, p) in positions.iter().enumerate() {
            if !filtered[i] {
                let c = o.clusters.of[i] as usize;
                reach[c] = reach[c].max((*p - centre[c]).length());
            }
        }
        let spacing = self.forces.spacing.max(1.0);
        let world: Vec<f32> = count
            .iter()
            .map(|c| spacing * 0.3 * (*c as f32).sqrt())
            .collect();
        let mut scale = 1.0f32;
        for a in 0..k {
            for b in a + 1..k {
                if count[a] == 0 || count[b] == 0 {
                    continue;
                }
                let d = (centre[a] - centre[b]).length();
                scale = scale.min(0.92 * d / (world[a] + world[b]).max(1e-3));
            }
        }
        let lit = self
            .nav
            .focus
            .as_ref()
            .and_then(|_| self.nav.lit.as_ref())
            .map(|l| l.3.clone());
        let mut out = Vec::new();
        for c in 0..k {
            if count[c] == 0 {
                continue;
            }
            let collapsed = !self.nav.expanded.contains(&(c as u16));
            let at = rect.center() + self.pan + centre[c] * self.zoom;
            let radius = if collapsed {
                (world[c] * scale.max(0.05) * self.zoom).max(16.0)
            } else {
                reach[c] * self.zoom + 18.0
            };
            let lit_here = lit.as_ref().is_some_and(|l| {
                (0..l.len()).any(|i| l[i] != u8::MAX && o.clusters.of[i] as usize == c)
            });
            out.push(Bubble {
                cluster: c as u16,
                centre: at,
                radius,
                count: count[c],
                collapsed,
                lit: lit_here,
            });
        }
        out
    }
    /// Links between drawn units (notes on their own and collapsed
    /// clusters), counted, cached while the clusters and the lock stay.
    pub(super) fn aggregate(
        &mut self,
        o: &Overview,
        hidden: &[bool],
        filtered: &[bool],
        lit: Option<&Arc<Vec<u8>>>,
    ) -> Arc<Vec<(Unit, Unit, u32)>> {
        let key = hash_of((
            self.data_key(),
            o.key,
            self.nav.expanded.iter().copied().collect::<Vec<_>>(),
            self.nav.focus.as_ref().map(|f| f.centre.clone()),
            self.focus_hops,
            self.nav.isolate,
            self.nav.only,
            lit.map(|l| l.len()),
        ));
        if let Some((k, a)) = &self.nav.aggregate {
            if *k == key {
                return a.clone();
            }
        }
        let edges: Vec<(usize, usize)> = self
            .data
            .edges
            .iter()
            .copied()
            .filter(|&(a, b)| !filtered[a] && !filtered[b])
            .collect();
        let units = overview::aggregate(&edges, |i| {
            if hidden[i] {
                Unit::Cluster(o.clusters.of[i])
            } else {
                Unit::Node(i as u32)
            }
        });
        let units = Arc::new(units);
        self.nav.aggregate = Some((key, units.clone()));
        units
    }
    /// The bubbles as widgets: each has an accessible name, opens on a
    /// click, and an open cluster's name above its ring closes it again.
    /// Returns the bubble clicked open.
    pub(super) fn bubble_widgets(
        &mut self,
        ui: &mut egui::Ui,
        o: &Overview,
        bubbles: &[Bubble],
    ) -> Option<u16> {
        let mut opened = None;
        let mut hover = None;
        for b in bubbles {
            let name = &o.clusters.names[b.cluster as usize];
            if b.collapsed {
                let r = ui.interact(
                    Rect::from_center_size(b.centre, Vec2::splat(b.radius * 1.6)),
                    ui.make_persistent_id(("graph_bubble", b.cluster)),
                    egui::Sense::click(),
                );
                let label = format!("{name}, {}", notes(b.count));
                r.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, &label));
                if r.hovered() {
                    hover = Some(b.cluster);
                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                }
                if r.clicked() {
                    self.nav.expanded.insert(b.cluster);
                    opened = Some(b.cluster);
                }
            } else {
                // The open cluster's name, above its ring: click to close.
                let text = format!("{name} · {}   Close", b.count);
                let galley =
                    ui.fonts(|f| f.layout_no_wrap(text, egui::FontId::proportional(12.0), ink()));
                let at = egui::pos2(
                    b.centre.x - galley.size().x / 2.0,
                    b.centre.y - b.radius - galley.size().y - 6.0,
                );
                let plate = Rect::from_min_size(at, galley.size()).expand2(Vec2::new(8.0, 3.0));
                let r = ui.interact(
                    plate,
                    ui.make_persistent_id(("graph_bubble_close", b.cluster)),
                    egui::Sense::click(),
                );
                r.widget_info(|| {
                    egui::WidgetInfo::labeled(
                        egui::WidgetType::Button,
                        true,
                        format!("Close {name}"),
                    )
                });
                if ui.is_rect_visible(plate) {
                    let colour = slot_color(o.cluster_slots[b.cluster as usize]);
                    let painter = ui.painter();
                    painter.rect(
                        plate,
                        6.0,
                        super::super::theme::surface(),
                        egui::Stroke::new(
                            if r.hovered() { 1.5 } else { 1.0 },
                            if r.hovered() {
                                blue()
                            } else {
                                tint(colour, 0.7)
                            },
                        ),
                        egui::StrokeKind::Inside,
                    );
                    painter.galley(at, galley, ink());
                }
                if r.clicked() {
                    self.nav.expanded.remove(&b.cluster);
                }
            }
        }
        self.nav.bubble_hover = hover;
        opened
    }
}
