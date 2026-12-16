//! Native graph canvas: bounded interaction work, background force simulation,
//! stable note identities and exact source-graph projection.
use super::{
    blue, chrome,
    graph_layout::{self, mark_radius_scaled, Forces, GraphData, NodeKind, Projection, Simulation},
    ink, muted, red,
    theme::{canvas, edge, rule, slate, CONTROL},
};

use crate::graph_preferences::{
    ColorBy, GraphGroup, GraphPreferences, HubLinks, LabelMode, DEFAULT_HUB_PERCENT,
    DEFAULT_LABEL_DENSITY, DEFAULT_LABEL_SIZE, DEFAULT_LABEL_ZOOM,
};
use crate::Snapshot;
use eframe::egui::{self, Color32, Pos2, Rect, RichText, Vec2};
use std::{
    collections::{HashMap, HashSet},
    sync::{mpsc, Arc, Mutex},
    time::Duration,
};
#[path = "desktop_graph_edges.rs"]
mod edge_cache;
use edge_cache::{EdgeCache, EdgeKey};
// Graph slice (wave 2): the search filter, groups, and their controls.
#[path = "desktop_graph_filters.rs"]
mod filters;
#[path = "desktop_graph_panel.rs"]
mod panel;
// Panes slice: tag nodes, link directions, the timelapse, screenshots.
#[path = "desktop_graph_extras.rs"]
pub(super) mod extras;
// Graph navigation slice: find, focus, clusters, minimap, legend.
#[path = "desktop_graph_nav.rs"]
mod nav;
#[path = "graph_overview.rs"]
mod overview;
// Graph labels slice: placing labels and fitting their text (pure), and
// drawing them, the region names, the hub arrangement and the neighbour list.
#[path = "graph_labels.rs"]
mod glabels;
#[path = "desktop_graph_labels.rs"]
mod labels;
use nav::{Goal, Overview, Paint};
use overview::Unit;

enum Command {
    Stop,
    Forces(Forces),
    Pin(usize, Option<Vec2>),
    /// Graph navigation slice: each node's cluster, for the folder pull.
    Clusters(Vec<u16>),
}
#[derive(Clone, Default)]
struct Frame {
    // One immutable publication per simulation step. Redraws share the positions
    // instead of allocating and copying the whole layout under the worker mutex.
    positions: Arc<[Vec2]>,
    running: bool,
}
struct Worker {
    tx: mpsc::Sender<Command>,
    frame: Arc<Mutex<Frame>>,
}
/// Layouts up to this size animate as they settle; larger ones settle in
/// the background and publish about twice a second.
const ANIMATE_UP_TO: usize = 2_500;
/// Simulation work per published animation frame, at most.
const FRAME_BUDGET: Duration = Duration::from_millis(8);
/// Steps per published animation frame, at most.
const STEPS_PER_FRAME: usize = 2;
/// About 60 published frames a second while animating.
const FRAME_INTERVAL: Duration = Duration::from_millis(16);
/// Large layouts publish progress this often.
const LARGE_INTERVAL: Duration = Duration::from_millis(500);
impl Worker {
    fn new(
        data: Arc<GraphData>,
        old: HashMap<String, Vec2>,
        forces: Forces,
        anchor: Option<usize>,
        clusters: Vec<u16>,
        ctx: egui::Context,
    ) -> Self {
        let mut simulation = Simulation::with_anchor(&data, &old, forces, anchor);
        // Before any step, so the settled layout never depends on timing.
        simulation.set_clusters(clusters);
        let frame = Arc::new(Mutex::new(Frame {
            positions: Arc::from(simulation.positions.as_slice()),
            running: simulation.running(),
        }));
        let shared = frame.clone();
        let (tx, rx) = mpsc::channel();
        let small = data.nodes.len() <= ANIMATE_UP_TO;
        std::thread::spawn(move || {
            // Apply waiting commands; false means stop.
            let apply = |simulation: &mut Simulation, command: Command| match command {
                Command::Stop => false,
                Command::Forces(f) => {
                    simulation.forces = f;
                    simulation.reheat();
                    true
                }
                Command::Pin(index, position) => {
                    simulation.pin(index, position);
                    true
                }
                Command::Clusters(clusters) => {
                    simulation.set_clusters(clusters);
                    true
                }
            };
            loop {
                if !simulation.running() {
                    // Settled: nothing to compute or repaint until asked.
                    let keep = rx.recv().is_ok_and(|c| apply(&mut simulation, c));
                    if !keep {
                        return;
                    }
                }
                for c in rx.try_iter() {
                    if !apply(&mut simulation, c) {
                        return;
                    }
                }
                let start = std::time::Instant::now();
                // Small layouts (and any drag) animate: a bounded amount of
                // work per published frame. Large ones settle out of sight.
                let animate = small || simulation.dragging();
                let (budget, steps) = if animate {
                    (FRAME_BUDGET, STEPS_PER_FRAME)
                } else {
                    (LARGE_INTERVAL, usize::MAX)
                };
                let mut done = 0;
                while simulation.running() && done < steps && start.elapsed() < budget {
                    simulation.step();
                    done += 1;
                    if !animate {
                        for c in rx.try_iter() {
                            if !apply(&mut simulation, c) {
                                return;
                            }
                        }
                    }
                }
                let next = Frame {
                    positions: Arc::from(simulation.positions.as_slice()),
                    running: simulation.running(),
                };
                *shared.lock().unwrap_or_else(|e| e.into_inner()) = next;
                ctx.request_repaint();
                if animate && simulation.running() {
                    std::thread::sleep(FRAME_INTERVAL.saturating_sub(start.elapsed()));
                }
            }
        });
        Self { tx, frame }
    }
    fn send(&self, command: Command) {
        let _ = self.tx.send(command);
    }
    fn frame(&self) -> Frame {
        self.frame.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }
}
impl Drop for Worker {
    fn drop(&mut self) {
        self.send(Command::Stop);
    }
}

#[derive(Clone, PartialEq)]
struct Key {
    revision: String,
    local: Option<(String, usize)>,
    query: String,
    hide_orphans: bool,
    attachments: bool,
    unresolved: bool,
    /// Panes slice: incoming, outgoing, neighbour links; tag nodes.
    directions: (bool, bool, bool),
    tag_nodes: bool,
}
pub(super) struct GraphCanvas {
    local: bool,
    depth: usize,
    query: String,
    controls: bool,
    hide_orphans: bool,
    /// Graph navigation slice: Auto, All or None (was "always show labels").
    labels: LabelMode,
    arrows: bool,
    folder_colors: bool,
    node_scale: f32,
    edge_scale: f32,
    attachments: bool,
    unresolved: bool,
    groups: Vec<GraphGroup>,
    label_zoom: f32,
    size_by_links: bool,
    forces: Forces,
    // Graph navigation slice: saved choices, and the session's state.
    color_by: ColorBy,
    hub_links: HubLinks,
    hub_percent: f32,
    hide_cross_links: bool,
    focus_hops: usize,
    cluster_view: bool,
    minimap: bool,
    nav: nav::Nav,
    key: Option<Key>,
    data: Arc<GraphData>,
    /// Counts data rebuilds, so group colours follow the data they describe.
    generation: u64,
    /// Filter and group query results, over one cached search corpus.
    queries: filters::QueryCache,
    /// What the search filter kept, for the controls panel.
    filter: filters::Outcome,
    group_state: filters::GroupState,
    /// An attachment or unresolved link chosen in the graph, with the note
    /// that was open then (a note choice opens the note instead).
    picked: Option<(String, String)>,
    /// The group whose colour choices are open.
    palette: Option<usize>,
    /// A new group's search field takes the keyboard on the next frame.
    focus_group: Option<usize>,
    worker: Option<Worker>,
    pan: Vec2,
    zoom: f32,
    auto_fit: bool,
    initial_fit: bool,
    dragged_node: Option<usize>,
    dragging_background: bool,
    keyboard_navigation: bool,
    edge_cache: EdgeCache,
    /// The last emphasised node, kept while its hover emphasis fades out.
    faded: Option<usize>,
    /// The local graph's note is kept in the middle (and the fit centres it).
    anchored: bool,
    /// Where nodes were drawn before the data changed, and when: they glide
    /// to their new places instead of jumping.
    transition: Option<(Vec<Option<Vec2>>, f64)>,
    // Panes slice: link directions, tag nodes, timelapse, app requests.
    incoming: bool,
    outgoing: bool,
    neighbor_links: bool,
    tag_nodes: bool,
    extras: extras::Extras,
    // Graph labels slice: text size and label density (saved), what
    // labelling remembers between frames, and notes labelled always.
    label_size: f32,
    label_density: f32,
    label_memory: labels::Memory,
    always: Vec<String>,
    /// `always` as node indices, for the data and list it was found from.
    always_found: Option<(u64, Arc<[usize]>)>,
}
impl Default for GraphCanvas {
    fn default() -> Self {
        Self {
            local: false,
            depth: 1,
            query: String::new(),
            controls: false,
            hide_orphans: false,
            labels: LabelMode::Auto,
            arrows: false,
            folder_colors: true,
            node_scale: 1.0,
            edge_scale: 1.0,
            attachments: false,
            unresolved: false,
            groups: Vec::new(),
            label_zoom: DEFAULT_LABEL_ZOOM,
            size_by_links: true,
            forces: Forces::default(),
            color_by: ColorBy::Auto,
            hub_links: HubLinks::Show,
            hub_percent: DEFAULT_HUB_PERCENT,
            hide_cross_links: false,
            focus_hops: 1,
            cluster_view: true,
            minimap: true,
            nav: nav::Nav::default(),
            key: None,
            data: Arc::new(GraphData::default()),
            generation: 0,
            queries: filters::QueryCache::default(),
            filter: filters::Outcome::Empty,
            group_state: filters::GroupState::default(),
            picked: None,
            palette: None,
            focus_group: None,
            worker: None,
            pan: Vec2::ZERO,
            zoom: 1.0,
            auto_fit: true,
            initial_fit: true,
            dragged_node: None,
            dragging_background: false,
            keyboard_navigation: false,
            edge_cache: EdgeCache::default(),
            faded: None,
            anchored: false,
            transition: None,
            incoming: true,
            outgoing: true,
            neighbor_links: true,
            tag_nodes: false,
            extras: Default::default(),
            label_size: DEFAULT_LABEL_SIZE,
            label_density: DEFAULT_LABEL_DENSITY,
            label_memory: Default::default(),
            always: Vec::new(),
            always_found: None,
        }
    }
}
/// What the graph's keys did this frame.
#[derive(Default)]
struct Keys {
    /// A node chosen (and whether to open it).
    pick: Option<(usize, bool)>,
    /// A key was used here (so Space and Enter are not also clicks).
    handled: bool,
}
pub(super) struct Action {
    pub note_id: String,
    pub open: bool,
    /// An attachment to open with the system, by notebook path (then
    /// `note_id` is empty).
    pub file: Option<String>,
}

fn tint(c: Color32, alpha: f32) -> Color32 {
    // Composite onto the fixed canvas before painting. This keeps faint strokes
    // and glyphs predictable across native GPU transparency paths.
    let alpha = alpha.clamp(0.0, 1.0);
    let channel = |value: u8, background: f32| {
        (background + (f32::from(value) - background) * alpha).round() as u8
    };
    Color32::from_rgb(
        channel(c.r(), f32::from(canvas().r())),
        channel(c.g(), f32::from(canvas().g())),
        channel(c.b(), f32::from(canvas().b())),
    )
}
fn text_shape(
    ui: &egui::Ui,
    position: Pos2,
    text: &str,
    size: f32,
    color: Color32,
) -> (egui::Shape, Rect) {
    let mut job = egui::text::LayoutJob::simple_singleline(
        text.into(),
        egui::FontId::proportional(size),
        color,
    );
    job.wrap.max_width = 190.0;
    job.wrap.max_rows = 1;
    job.wrap.break_anywhere = true;
    let galley = ui.fonts(|f| f.layout_job(job));
    let origin = position - Vec2::new(galley.size().x * 0.5, 0.0);
    let rect = Rect::from_min_size(origin, galley.size());
    (egui::Shape::galley(origin, galley, color), rect)
}
impl GraphCanvas {
    /// Session slice: a graph tab shows the local or the whole graph.
    pub(super) fn is_local(&self) -> bool {
        self.local
    }
    pub(super) fn set_local(&mut self, local: bool) {
        self.local = local;
    }
    pub(super) fn preferences(&self) -> GraphPreferences {
        GraphPreferences {
            local: self.local,
            depth: self.depth,
            controls: self.controls,
            hide_orphans: self.hide_orphans,
            always_labels: self.labels == LabelMode::All,
            arrows: self.arrows,
            folder_colors: self.folder_colors,
            node_scale: self.node_scale,
            edge_scale: self.edge_scale,
            spacing: self.forces.spacing,
            repulsion: self.forces.repulsion,
            search: self.query.clone(),
            attachments: self.attachments,
            unresolved: self.unresolved,
            groups: self.groups.clone(),
            label_zoom: self.label_zoom,
            size_by_links: self.size_by_links,
            center_force: self.forces.center,
            link_force: self.forces.link,
            incoming: self.incoming,
            outgoing: self.outgoing,
            neighbor_links: self.neighbor_links,
            tag_nodes: self.tag_nodes,
            cluster_force: self.forces.cluster,
            color_by: self.color_by,
            hub_links: self.hub_links,
            hub_percent: self.hub_percent,
            hide_cross_links: self.hide_cross_links,
            focus_hops: self.focus_hops,
            cluster_view: self.cluster_view,
            minimap: self.minimap,
            labels: if self.labels == LabelMode::None {
                LabelMode::None
            } else {
                LabelMode::Auto
            },
            label_size: self.label_size,
            label_density: self.label_density,
        }
        .bounded()
    }
    pub(super) fn from_preferences(p: &GraphPreferences) -> Self {
        Self {
            local: p.local,
            depth: p.depth,
            controls: p.controls,
            hide_orphans: p.hide_orphans,
            labels: if p.always_labels {
                LabelMode::All
            } else {
                p.labels
            },
            arrows: p.arrows,
            folder_colors: p.folder_colors,
            node_scale: p.node_scale,
            edge_scale: p.edge_scale,
            forces: Forces {
                spacing: p.spacing,
                repulsion: p.repulsion,
                center: p.center_force,
                link: p.link_force,
                cluster: p.cluster_force,
            },
            query: p.search.clone(),
            attachments: p.attachments,
            unresolved: p.unresolved,
            groups: p.groups.clone(),
            label_zoom: p.label_zoom,
            size_by_links: p.size_by_links,
            incoming: p.incoming,
            outgoing: p.outgoing,
            neighbor_links: p.neighbor_links,
            tag_nodes: p.tag_nodes,
            color_by: p.color_by,
            hub_links: p.hub_links,
            hub_percent: p.hub_percent,
            hide_cross_links: p.hide_cross_links,
            focus_hops: p.focus_hops,
            cluster_view: p.cluster_view,
            minimap: p.minimap,
            label_size: p.label_size,
            label_density: p.label_density,
            ..Self::default()
        }
    }
    fn rebuild(&mut self, s: &Snapshot, current: &str, ctx: &egui::Context) {
        let key = Key {
            revision: s.graph_revision.clone(),
            local: self.local.then(|| (current.into(), self.depth)),
            query: self.query.clone(),
            hide_orphans: self.hide_orphans,
            attachments: self.attachments,
            unresolved: self.unresolved,
            directions: (self.incoming, self.outgoing, self.neighbor_links),
            tag_nodes: self.tag_nodes,
        };
        if self.key.as_ref() == Some(&key) {
            return;
        }
        // Panes slice: each note's tags, once per notebook revision.
        let tags = self.tag_nodes.then(|| self.extras.note_tags(s));
        // The search filter runs here, once per revision and settings change.
        self.filter = self.queries.evaluate(s, &key.query);
        let mut old: HashMap<String, Vec2> = self
            .worker
            .as_ref()
            .map(|w| {
                self.data
                    .nodes
                    .iter()
                    .zip(w.frame().positions.iter().copied())
                    .map(|(n, p)| (n.id.clone(), p))
                    .collect()
            })
            .unwrap_or_default();
        let data = Arc::new(GraphData::project(
            s,
            &Projection {
                local: key.local.as_ref().map(|(id, d)| (id.as_str(), *d)),
                keep: self.filter.kept().map(|m| m.notes.as_slice()),
                hide_orphans: key.hide_orphans,
                attachments: key.attachments,
                unresolved: key.unresolved,
                skip_incoming: !key.directions.0,
                skip_outgoing: !key.directions.1,
                skip_neighbor_links: !key.directions.2,
                tags: tags.as_deref().map(Vec::as_slice),
            },
        ));
        // The local graph centres on its note: the kept layout shifts so that
        // note sits in the middle, and the camera shifts with it so nothing
        // jumps; the view then eases to fit. New notes join their neighbours
        // (see `Simulation::new`), and the layout restarts warm.
        let anchor = key
            .local
            .as_ref()
            .and_then(|(id, _)| data.nodes.iter().position(|n| &n.id == id));
        if let Some(at) = anchor.and_then(|a| old.get(&data.nodes[a].id).copied()) {
            for p in old.values_mut() {
                *p -= at;
            }
            self.pan += at * self.zoom;
        }
        let first = old.is_empty();
        // Nodes that stay glide from where they were drawn.
        let from: Vec<Option<Vec2>> = data.nodes.iter().map(|n| old.get(&n.id).copied()).collect();
        if !first && from.iter().any(Option::is_some) {
            self.transition = Some((from, ctx.input(|i| i.time)));
        } else {
            self.transition = None;
        }
        if let Some(a) = anchor {
            seed_local(&data, a, &mut old, self.forces.spacing);
        }
        self.anchored = anchor.is_some();
        // Graph navigation slice: groups and clusters of the new data first,
        // so the layout gathers by folder (or group) from its first step.
        self.data = data.clone();
        self.generation += 1;
        // A path that was missing may exist in the new data: forget the miss
        // (picking itself goes on).
        self.nav.path_miss = None;
        self.key = Some(key.clone());
        self.refresh_groups(s);
        let o = self.refresh_overview(s);
        let clusters = self.layout_clusters(&o);
        self.nav.sent_clusters = Some(clusters.clone());
        self.worker = Some(Worker::new(
            data,
            old,
            self.forces,
            anchor,
            clusters,
            ctx.clone(),
        ));
        self.edge_cache = EdgeCache::default();
        self.nav.closer = None;
        self.nav.world = None;
        self.key = Some(key);
        self.auto_fit = true;
        self.initial_fit = first;
        self.dragged_node = None;
        self.dragging_background = false;
        self.faded = None;
    }
    fn zoom_at(&mut self, pointer: Pos2, rect: Rect, multiplier: f32) {
        self.nav.camera_touched = true;
        let old = self.zoom;
        self.zoom = (old * multiplier).clamp(0.015, 6.0);
        let world = (pointer - rect.center() - self.pan) / old;
        self.pan = pointer - rect.center() - world * self.zoom;
        self.auto_fit = false;
    }
    /// Keys while the graph has the keyboard. Outside focus mode arrows pan;
    /// in focus mode arrows and Tab step through the lit neighbourhood (a
    /// step past its edge follows the link and focuses there), Space
    /// focuses on the stepped-to note, Backspace goes back, and Escape
    /// leaves focus mode. Enter opens; +/− zoom; 0 and Home fit.
    #[allow(clippy::too_many_arguments)]
    fn keyboard(
        &mut self,
        ui: &egui::Ui,
        response: &egui::Response,
        rect: Rect,
        controls: Rect,
        positions: &[Vec2],
        mut selected: Option<usize>,
        o: &Overview,
        lit: Option<&[u8]>,
        current: &str,
    ) -> Keys {
        let mut out = Keys::default();
        if !response.has_focus() {
            return out;
        }
        let focusing = self.nav.focus.is_some();
        ui.memory_mut(|m| {
            m.set_focus_lock_filter(
                response.id,
                egui::EventFilter {
                    horizontal_arrows: true,
                    vertical_arrows: true,
                    // In focus mode Tab steps and Escape leaves focus mode
                    // (a second Escape then leaves the graph).
                    tab: focusing,
                    escape: focusing,
                },
            )
        });
        if response.gained_focus() {
            // Install the focus filter on the next frame before the next key.
            ui.ctx().request_repaint();
        }
        let keys = ui.input_mut(|input| {
            let mut keys = Vec::new();
            input.events.retain(|event| {
                if let egui::Event::Key {
                    key,
                    modifiers,
                    pressed: true,
                    ..
                } = event
                {
                    let find = modifiers.command && *key == egui::Key::F;
                    let back = modifiers.alt
                        && !modifiers.command
                        && !modifiers.ctrl
                        && *key == egui::Key::ArrowLeft;
                    let plain = !modifiers.command && !modifiers.ctrl && !modifiers.alt;
                    let wanted = matches!(
                        key,
                        egui::Key::ArrowLeft
                            | egui::Key::ArrowRight
                            | egui::Key::ArrowUp
                            | egui::Key::ArrowDown
                            | egui::Key::PageUp
                            | egui::Key::PageDown
                            | egui::Key::Enter
                            | egui::Key::Home
                            | egui::Key::Plus
                            | egui::Key::Equals
                            | egui::Key::Minus
                            | egui::Key::Num0
                            | egui::Key::Space
                            | egui::Key::Backspace
                            | egui::Key::Z
                    ) || (focusing
                        && matches!(key, egui::Key::Tab | egui::Key::Escape));
                    if find {
                        keys.push((egui::Key::F, false));
                        return false;
                    }
                    if back {
                        keys.push((egui::Key::Backspace, false));
                        return false;
                    }
                    if plain && wanted {
                        keys.push((*key, modifiers.shift));
                        return false;
                    }
                }
                true
            });
            keys
        });
        if keys.is_empty() {
            return out;
        }
        out.handled = true;
        self.keyboard_navigation = true;
        let view = if controls.is_positive() && controls.left() > rect.left() + 150.0 {
            Rect::from_min_max(rect.min, egui::pos2(controls.left() - 12.0, rect.bottom()))
        } else {
            rect
        };
        for (key, shift) in keys {
            let focusing = self.nav.focus.is_some();
            let direction = match key {
                egui::Key::ArrowLeft => Some(Vec2::new(-1.0, 0.0)),
                egui::Key::ArrowRight => Some(Vec2::new(1.0, 0.0)),
                egui::Key::ArrowUp => Some(Vec2::new(0.0, -1.0)),
                egui::Key::ArrowDown => Some(Vec2::new(0.0, 1.0)),
                _ => None,
            };
            // Arrows pan unless a note is focused; Shift+arrows always pan.
            if let Some(direction) = direction.filter(|_| shift || !focusing) {
                self.nav.camera_touched = true;
                self.pan += direction * 60.0;
                self.auto_fit = false;
                self.nav.goal = None;
                continue;
            }
            match key {
                egui::Key::F => {
                    self.open_find();
                    continue;
                }
                egui::Key::Home | egui::Key::Num0 => {
                    // The view glides to fit (see the camera in `show`).
                    self.auto_fit = true;
                    self.nav.goal = None;
                    ui.ctx().request_repaint();
                    continue;
                }
                egui::Key::Plus | egui::Key::Equals | egui::Key::Minus => {
                    self.zoom_at(
                        view.center(),
                        rect,
                        if key == egui::Key::Minus {
                            1.0 / 1.2
                        } else {
                            1.2
                        },
                    );
                    continue;
                }
                egui::Key::Enter => {
                    let target = self
                        .nav
                        .focus
                        .as_ref()
                        .and_then(|f| self.index_of(&f.cursor))
                        .or(selected);
                    if let Some(index) = target {
                        out.pick = Some((index, true));
                        return out;
                    }
                    continue;
                }
                egui::Key::Escape => {
                    self.clear_focus();
                    // Graph labels slice: and a path, or picking one.
                    self.nav.path = None;
                    self.nav.path_from = None;
                    continue;
                }
                egui::Key::Space => {
                    // Focus on the stepped-to note (or the selection).
                    let target = self
                        .nav
                        .focus
                        .as_ref()
                        .map(|f| f.cursor.clone())
                        .or_else(|| selected.map(|i| self.data.nodes[i].id.clone()));
                    if let Some(id) = target {
                        self.focus_on(&id);
                    }
                    continue;
                }
                egui::Key::Z => {
                    // Zoom to the selection (Shift: to its cluster).
                    let target = self
                        .nav
                        .focus
                        .as_ref()
                        .and_then(|f| self.index_of(&f.cursor))
                        .or(selected);
                    if let Some(index) = target {
                        self.zoom_to(index, shift, o);
                    }
                    continue;
                }
                egui::Key::Backspace => {
                    if let Some(index) = self.focus_back() {
                        self.keep_in_view(index, positions, rect, view);
                        out.pick = Some((index, false));
                    }
                    continue;
                }
                _ => {}
            }
            if positions.is_empty() {
                continue;
            }
            let cursor = self
                .nav
                .focus
                .as_ref()
                .and_then(|f| self.index_of(&f.cursor));
            let next = match key {
                egui::Key::PageDown => Some(selected.map_or(0, |i| (i + 1) % positions.len())),
                egui::Key::PageUp => Some(selected.map_or(positions.len() - 1, |i| {
                    (i + positions.len() - 1) % positions.len()
                })),
                egui::Key::Tab => {
                    // Around the focus, clockwise from the top; nearer hops
                    // first. The focus itself comes first.
                    let centre = self
                        .nav
                        .focus
                        .as_ref()
                        .and_then(|f| self.index_of(&f.centre));
                    match (centre, lit) {
                        (Some(c), Some(lit)) => {
                            let mut ring: Vec<(u8, f32, usize)> = lit
                                .iter()
                                .enumerate()
                                .filter(|(i, d)| **d != u8::MAX && *i != c)
                                .map(|(i, d)| {
                                    let v = positions[i] - positions[c];
                                    let angle = v.x.atan2(-v.y).rem_euclid(std::f32::consts::TAU);
                                    (*d, angle, i)
                                })
                                .collect();
                            ring.sort_by(|a, b| {
                                a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)).then(a.2.cmp(&b.2))
                            });
                            let order: Vec<usize> = std::iter::once(c)
                                .chain(ring.into_iter().map(|r| r.2))
                                .collect();
                            let at = cursor
                                .and_then(|k| order.iter().position(|&i| i == k))
                                .unwrap_or(0);
                            let len = order.len();
                            Some(
                                order[if shift {
                                    (at + len - 1) % len
                                } else {
                                    (at + 1) % len
                                }],
                            )
                        }
                        _ => None,
                    }
                }
                _ => direction.and_then(|direction| {
                    // The best note in that direction among the lit ones and
                    // the stepped-to note's own links.
                    let from = cursor.or(selected)?;
                    let linked = o.adjacency.of(from);
                    positions
                        .iter()
                        .enumerate()
                        .filter(|(i, _)| {
                            lit.is_some_and(|lit| lit.get(*i).is_some_and(|d| *d != u8::MAX))
                                || linked.binary_search(&(*i as u32)).is_ok()
                        })
                        .filter_map(|(i, p)| {
                            let delta = *p - positions[from];
                            let forward = delta.dot(direction);
                            let sideways = delta.x * direction.y - delta.y * direction.x;
                            (i != from && forward > 0.001)
                                .then_some((i, delta.length() + sideways.abs() * 2.0))
                        })
                        .min_by(|a, b| a.1.total_cmp(&b.1).then(a.0.cmp(&b.0)))
                        .map(|(i, _)| i)
                }),
            };
            if let Some(index) = next {
                let id = self.data.nodes[index].id.clone();
                let outside = lit.is_none_or(|lit| lit.get(index).is_none_or(|d| *d == u8::MAX));
                if matches!(key, egui::Key::PageDown | egui::Key::PageUp) {
                    if self.nav.focus.is_some() {
                        self.focus_on(&id);
                    }
                } else if outside {
                    // Past the neighbourhood's edge: follow the link there.
                    self.focus_on(&id);
                } else if let Some(f) = &mut self.nav.focus {
                    f.cursor = id;
                }
                if self.cluster_view_on(o) {
                    self.nav.expanded.insert(o.clusters.of[index]);
                }
                self.keep_in_view(index, positions, rect, view);
                selected = Some(index);
                out.pick = Some((index, false));
            }
        }
        let _ = current;
        out
    }
    /// Graph labels slice: an Escape the graph may use (to unlock or clear
    /// a path): pressed while no other widget keeps the keyboard, no popup
    /// is open, and it did not just leave the find field or a field in the
    /// controls.
    fn escape_for_graph(&self, ui: &egui::Ui, response: &egui::Response, controls: Rect) -> bool {
        let left_a_field = self.nav.prev_focus.is_some_and(|id| {
            Some(id) == self.nav.find_id
                || ui
                    .ctx()
                    .read_response(id)
                    .is_some_and(|r| controls.contains(r.rect.center()))
        });
        ui.input(|i| i.key_pressed(egui::Key::Escape))
            && !response.has_focus()
            && !left_a_field
            && !self.nav.popup
            && ui.memory(|m| m.focused().is_none() && !m.any_popup_open())
    }
    /// Pan just enough to keep a node inside the view's safe area.
    fn keep_in_view(&mut self, index: usize, positions: &[Vec2], rect: Rect, view: Rect) {
        let Some(p) = positions.get(index) else {
            return;
        };
        let point = rect.center() + self.pan + *p * self.zoom;
        let safe = view.shrink2((view.size() * 0.2).min(Vec2::splat(36.0)));
        self.pan += safe.clamp(point) - point;
        self.auto_fit = false;
        self.nav.goal = None;
    }
    /// Recolour displayed notes when the data or the groups change; group
    /// queries run here (cached), never per frame.
    fn refresh_groups(&mut self, s: &Snapshot) {
        let fresh = self
            .group_state
            .key
            .as_ref()
            .is_some_and(|(generation, groups)| {
                *generation == self.generation && *groups == self.groups
            });
        if fresh {
            return;
        }
        self.group_state = filters::assign(
            &mut self.queries,
            s,
            &self.data,
            &self.groups,
            self.generation,
        );
        self.nav.groups_version += 1;
        let used: Vec<&str> = std::iter::once(self.query.as_str())
            .chain(self.groups.iter().map(|g| g.query.as_str()))
            .collect();
        self.queries.retain(&used);
    }
    /// Choose a displayed node. A note becomes an action for the app; an
    /// attachment or an unresolved link stays chosen here, and opening an
    /// attachment asks the app to open its file.
    fn pick(&mut self, index: usize, open: bool, current: &str) -> Option<Action> {
        let node = self.data.nodes.get(index)?;
        match node.kind {
            NodeKind::Note => {
                self.picked = None;
                // Graph navigation slice: the open note changes because the
                // graph asked (focus mode stays).
                self.nav.requested = Some(node.id.clone());
                Some(Action {
                    note_id: node.id.clone(),
                    open,
                    file: None,
                })
            }
            NodeKind::File => {
                let file = node.path.clone();
                self.picked = Some((node.id.clone(), current.to_owned()));
                open.then_some(Action {
                    note_id: String::new(),
                    open,
                    file: Some(file),
                })
            }
            NodeKind::Ghost => {
                self.picked = Some((node.id.clone(), current.to_owned()));
                None
            }
            // Panes slice: a tag is chosen here; opening it searches the tag.
            NodeKind::Tag => {
                self.picked = Some((node.id.clone(), current.to_owned()));
                if open {
                    self.extras.request = Some(extras::Request::SearchTag(
                        node.title.trim_start_matches('#').to_owned(),
                    ));
                }
                None
            }
        }
    }
    pub fn show(
        &mut self,
        ui: &mut egui::Ui,
        s: &Snapshot,
        current: &str,
        preferences_enabled: bool,
    ) -> Option<Action> {
        let size = ui.available_size().max(Vec2::new(1.0, 1.0));
        let (_, rect) = ui.allocate_space(size);
        self.nav.canvas = nav::Area(rect);
        let response = ui.interact(
            rect,
            ui.make_persistent_id("note_graph_canvas"),
            egui::Sense::click_and_drag(),
        );
        let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
        let drawing = painter.add(egui::Shape::Noop);
        let now = ui.input(|i| i.time);
        self.nav.now = now;
        // Controls float on the graph paper. They are added after the canvas,
        // so they receive the pointer first; the canvas ignores points under them.
        let mut overlays = Vec::new();
        let top = Rect::from_min_size(
            rect.left_top() + Vec2::new(12.0, 10.0),
            Vec2::new((rect.width() - 24.0).max(0.0), CONTROL),
        );
        let scope = ui
            .scope_builder(
                egui::UiBuilder::new()
                    .id_salt("graph_scope")
                    .max_rect(top)
                    .layout(egui::Layout::left_to_right(egui::Align::Center)),
                |ui| {
                    if !preferences_enabled {
                        ui.disable();
                    }
                    chrome::segmented(
                        ui,
                        &mut self.local,
                        &[(false, "All notes"), (true, "Local")],
                    );
                },
            )
            .response
            .rect;
        overlays.push(scope);
        let right = ui
            .scope_builder(
                egui::UiBuilder::new()
                    .id_salt("graph_view_buttons")
                    .max_rect(top)
                    .layout(egui::Layout::right_to_left(egui::Align::Center)),
                |ui| {
                    if !preferences_enabled {
                        ui.disable();
                    }
                    if ui
                        .add(
                            chrome::Action::new("Controls")
                                .toggle(self.controls)
                                .tooltip("Filter, display and layout settings"),
                        )
                        .clicked()
                    {
                        self.controls = !self.controls;
                    }
                    if ui
                        .add(chrome::Action::new("Fit").tooltip("Fit every displayed note (0)"))
                        .clicked()
                    {
                        self.auto_fit = true;
                        self.nav.goal = None;
                    }
                },
            )
            .response
            .rect;
        overlays.push(right);
        // Graph navigation slice, row 2 (right): labels and cluster view.
        let row2 = Rect::from_min_size(
            egui::pos2(top.left(), top.bottom() + 6.0),
            Vec2::new(top.width(), CONTROL),
        );
        let previous = self.nav.overview.clone();
        let row2_right = ui
            .scope_builder(
                egui::UiBuilder::new()
                    .id_salt("graph_row_two")
                    .max_rect(row2)
                    .layout(egui::Layout::right_to_left(egui::Align::Center)),
                |ui| {
                    if !preferences_enabled {
                        ui.disable();
                    }
                    let can =
                        !self.local && previous.as_ref().is_some_and(|o| o.clusters.len() >= 2);
                    let on = can && self.nav.clusters_on;
                    if ui
                        .add_enabled(
                            can,
                            chrome::Action::new("Clusters")
                                .toggle(on)
                                .tooltip("Show each folder (or group) as one bubble"),
                        )
                        .clicked()
                    {
                        self.nav.clusters_on = !on;
                        self.nav.decided = true;
                        self.auto_fit = true;
                        self.nav.goal = None;
                    }
                    ui.add_space(4.0);
                    chrome::segmented(
                        ui,
                        &mut self.labels,
                        &[
                            (LabelMode::Auto, "Auto"),
                            (LabelMode::All, "All"),
                            (LabelMode::None, "None"),
                        ],
                    );
                    ui.label(RichText::new("Labels").size(12.0).color(muted()));
                },
            )
            .response
            .rect;
        overlays.push(row2_right);
        let mut control_rect = Rect::NOTHING;
        if self.controls {
            let panel = Rect::from_min_size(
                egui::pos2(rect.right() - 238.0, row2.bottom() + 8.0),
                Vec2::new(226.0, (rect.bottom() - row2.bottom() - 20.0).max(80.0)),
            );
            let mut force_changed = false;
            control_rect = ui
                .scope_builder(
                    egui::UiBuilder::new()
                        .id_salt("graph_controls")
                        .max_rect(panel),
                    |ui| {
                        if !preferences_enabled {
                            ui.disable();
                        }
                        egui::Frame::NONE
                            .fill(super::theme::surface())
                            .stroke(egui::Stroke::new(1.0, rule()))
                            .corner_radius(8)
                            .inner_margin(12)
                            .shadow(egui::Shadow {
                                offset: [0, 4],
                                blur: 14,
                                spread: 0,
                                color: super::theme::shadow_ink(24),
                            })
                            .show(ui, |ui| {
                                ui.set_width(200.0);
                                ui.style_mut().spacing.slider_width = 70.0;
                                for (kind, size) in [
                                    (egui::TextStyle::Body, 13.5),
                                    (egui::TextStyle::Button, 12.5),
                                    (egui::TextStyle::Small, 11.0),
                                ] {
                                    ui.style_mut()
                                        .text_styles
                                        .insert(kind, egui::FontId::proportional(size));
                                }
                                egui::ScrollArea::vertical()
                                    .max_height((panel.height() - 26.0).max(60.0))
                                    .show(ui, |ui| {
                                        force_changed |= self.controls_body(ui, s);
                                    });
                            })
                            .response
                            .rect
                    },
                )
                .inner;
            if force_changed {
                if let Some(worker) = &self.worker {
                    worker.send(Command::Forces(self.forces));
                }
            }
        }
        self.rebuild(s, current, ui.ctx());
        self.refresh_groups(s);
        let o = self.refresh_overview(s);
        self.sync_clusters(&o);
        self.check_focus(current);
        let n = self.data.nodes.len();
        let mut action: Option<Action> = None;
        // Row 1, middle: find in graph.
        let find_room = Rect::from_min_max(
            egui::pos2(scope.right() + 12.0, top.top()),
            egui::pos2(right.left() - 12.0, top.bottom()),
        );
        let mut field_rect = Rect::NOTHING;
        let mut chosen = None;
        if find_room.width() >= 120.0 {
            let width = find_room.width().min(300.0) - 18.0;
            let (field, pick) = ui
                .scope_builder(
                    egui::UiBuilder::new()
                        .id_salt("graph_find_row")
                        .max_rect(find_room)
                        .layout(egui::Layout::left_to_right(egui::Align::Center)),
                    |ui| self.find_field(ui, s, &o, width),
                )
                .inner;
            field_rect = field.rect;
            chosen = pick;
            overlays.push(field_rect);
        }
        // Row 3 in focus mode: the lock's trail and controls.
        let mut below = row2.bottom();
        if self.nav.focus.is_some() {
            let row3 = Rect::from_min_size(
                egui::pos2(top.left(), row2.bottom() + 6.0),
                Vec2::new(top.width(), 22.0),
            );
            let (bar, bar_rect) = ui
                .scope_builder(
                    egui::UiBuilder::new()
                        .id_salt("graph_focus_bar")
                        .max_rect(row3)
                        .layout(egui::Layout::left_to_right(egui::Align::Center)),
                    |ui| {
                        let bar = self.focus_bar(ui);
                        (bar, ui.min_rect())
                    },
                )
                .inner;
            overlays.push(bar_rect);
            below = row3.bottom();
            if bar.back {
                if let Some(i) = self.focus_back() {
                    action = action.or_else(|| self.pick(i, false, current));
                }
            }
            if let Some(k) = bar.jump {
                if let Some(i) = self.focus_history(k) {
                    action = action.or_else(|| self.pick(i, false, current));
                }
            }
            if let Some(h) = bar.hops {
                self.focus_hops = h;
                if self.nav.only {
                    self.fit_neighbourhood(&o);
                }
            }
            if bar.only {
                self.nav.only = !self.nav.only;
                if self.nav.only {
                    self.fit_neighbourhood(&o);
                } else {
                    self.auto_fit = true;
                    self.nav.goal = None;
                }
            }
            if bar.exit {
                self.clear_focus();
            }
            // Graph labels slice: Escape also unlocks after using the
            // neighbour list or the lock bar (when nothing else takes it).
            if self.escape_for_graph(ui, &response, control_rect) {
                self.clear_focus();
            }
        } else if self.nav.path_from.is_some() || self.path_now().is_some() {
            // Graph labels slice: picking a path, or the path shown.
            let row3 = Rect::from_min_size(
                egui::pos2(top.left(), row2.bottom() + 6.0),
                Vec2::new(top.width(), 22.0),
            );
            let (clear, bar_rect) = ui
                .scope_builder(
                    egui::UiBuilder::new()
                        .id_salt("graph_path_bar")
                        .max_rect(row3)
                        .layout(egui::Layout::left_to_right(egui::Align::Center)),
                    |ui| {
                        let text = match (&self.nav.path_from, self.path_now()) {
                            (Some(from), _) => match &self.nav.path_miss {
                                Some(miss) => format!(
                                    "No path from {} to {}: click another note",
                                    nav::short(&self.title_from(from), 30),
                                    nav::short(&self.title_from(miss), 30)
                                ),
                                None => format!(
                                    "Path from {}: click another note",
                                    nav::short(&self.title_from(from), 40)
                                ),
                            },
                            (None, Some(path)) => format!(
                                "Path: {} → {} · {} step{}",
                                nav::short(&self.data.nodes[path[0]].title, 30),
                                nav::short(&self.data.nodes[*path.last().unwrap()].title, 30),
                                path.len() - 1,
                                if path.len() == 2 { "" } else { "s" }
                            ),
                            _ => String::new(),
                        };
                        ui.spacing_mut().item_spacing.x = 8.0;
                        ui.label(RichText::new(text).size(12.5).color(ink()));
                        let clear = ui
                            .add(
                                chrome::Action::new(if self.nav.path_from.is_some() {
                                    "Cancel"
                                } else {
                                    "Clear path"
                                })
                                .small()
                                .tooltip("Escape"),
                            )
                            .clicked();
                        (clear, ui.min_rect())
                    },
                )
                .inner;
            overlays.push(bar_rect);
            below = row3.bottom();
            let escape = self.escape_for_graph(ui, &response, control_rect);
            if clear || escape {
                self.nav.path = None;
                self.nav.path_from = None;
                if let Some((pan, zoom)) = self.nav.camera_before.take() {
                    if !self.nav.camera_touched {
                        self.nav.goal = Some(Goal::Camera(pan, zoom));
                    }
                }
            }
        }
        // The legend, top left under the header.
        let legend_at = egui::pos2(top.left(), below + 8.0);
        let legend_max = Vec2::new(
            (if control_rect.is_positive() {
                control_rect.left() - 12.0
            } else {
                rect.right() - 12.0
            } - top.left())
            .min(240.0),
            (rect.bottom() - legend_at.y - 90.0).max(0.0),
        );
        // Graph labels slice: while a note is locked, its neighbour list
        // takes the legend's place (and the note card's job).
        let mut list_open = false;
        self.nav.list_hover = None;
        let legend = if self.nav.focus.is_some() {
            let room = Vec2::new(
                (legend_max.x + 8.0).min(248.0),
                (rect.bottom() - legend_at.y - 12.0).max(0.0),
            );
            let (r, out) = self.neighbour_list(ui, &o, legend_at, room);
            list_open = r.height() > 60.0;
            self.nav.list_hover = out.hover;
            if let Some(i) = out.chosen {
                let id = self.data.nodes[i].id.clone();
                self.focus_on(&id);
                action = action.or_else(|| self.pick(i, false, current));
            }
            if out.open {
                if let Some(c) = self.nav.neighbours.as_ref().map(|nb| nb.centre) {
                    action = self.pick(c, true, current).or(action);
                }
            }
            r
        } else if o.paint == Paint::Group {
            self.legend(ui, legend_at, legend_max)
        } else {
            self.category_legend(ui, &o, legend_at, legend_max)
        };
        if legend.is_positive() {
            overlays.push(legend);
        }
        if field_rect.is_positive() {
            if let Some(i) = self.find_popup(ui, field_rect) {
                chosen = Some(i);
            }
        }
        if self.nav.popup_rect.0.is_positive() {
            overlays.push(self.nav.popup_rect.0);
        }
        if let Some(i) = chosen {
            action = action.or_else(|| self.go_to(i, current, &o));
        }
        let frame = self.worker.as_ref().map(Worker::frame).unwrap_or_default();
        let real: Arc<[Vec2]> = if frame.positions.len() == n {
            frame.positions.clone()
        } else {
            Arc::from(Vec::new())
        };
        // Looking closer arranges the lit notes in rings; everything below
        // draws and fits the positions as arranged (the minimap and the
        // bubbles keep the layout's).
        let (positions, closing) = self.closer_world(&real);
        self.nav.world = Some(positions.clone());
        let lit = self.lit(&o);
        // What is left out: another folder while the legend isolates one,
        // everything beyond a lock's neighbourhood with "Only these".
        let filtered: Vec<bool> = (0..n)
            .map(|i| {
                self.nav
                    .isolate
                    .is_some_and(|what| !self.isolated_in(i, &o, what))
                    || (self.nav.only
                        && self.nav.focus.is_some()
                        && lit.as_ref().is_some_and(|l| l[i] == u8::MAX))
            })
            .collect();
        // The view beside open controls (and an open legend).
        let mut view = if control_rect.is_positive() && control_rect.left() > rect.left() + 260.0 {
            Rect::from_min_max(
                rect.min,
                egui::pos2(control_rect.left() - 4.0, rect.bottom()),
            )
        } else {
            rect
        };
        if legend.height() > 120.0 && view.right() - legend.right() > 480.0 {
            view.min.x = legend.right() + 8.0;
        }
        self.nav.view = nav::Area(view);
        let shift = view.center() - rect.center();
        // Leave room for the two header rows above and the two-line note
        // card below, and centre the notes in what remains, with a margin
        // for labels.
        const ABOVE: f32 = FIT_ABOVE;
        const BELOW: f32 = FIT_BELOW;
        let room = Vec2::new(
            (view.width() - 140.0).max(100.0),
            (view.height() - ABOVE - BELOW - 40.0).max(80.0),
        );
        // Goals (a note, a neighbourhood, a cluster) also clear the rows
        // a lock adds to the header.
        let extra = (below - row2.bottom()).max(0.0);
        let goal_room = Vec2::new(room.x, (room.y - extra).max(80.0));
        self.nav.room = goal_room;
        // Graph labels slice: the room for a hub's arrangement (below the
        // header, above the note card unless the list does its job) and
        // its middle; a changed room arranges it again.
        let arc_bottom = rect.bottom() - 14.0 - if list_open { 0.0 } else { 66.0 };
        let arc_room = Vec2::new(
            (view.width() - 24.0).max(0.0),
            (arc_bottom - (below + 10.0)).max(0.0),
        );
        if self
            .arcs_view()
            .is_some_and(|a| (a.room - arc_room).abs().max_elem() > 48.0)
        {
            self.nav.rearrange = true;
        }
        self.nav.arc_room = arc_room;
        self.nav.arc_centre = Vec2::new(
            view.center().x - rect.center().x,
            (below + 10.0 + arc_bottom) / 2.0 - rect.center().y,
        );
        let bounds = |members: &mut dyn Iterator<Item = Vec2>| {
            members.fold(
                (Vec2::splat(f32::INFINITY), Vec2::splat(f32::NEG_INFINITY)),
                |(a, b), p| (a.min(p), b.max(p)),
            )
        };
        let fit_for = |min: Vec2, max: Vec2| {
            let extent = (max - min).max(Vec2::splat(160.0));
            (room.x / extent.x)
                .min(room.y / extent.y)
                .clamp(0.015, MAX_FIT_ZOOM)
        };
        if !positions.is_empty() {
            let (min, max) = bounds(&mut positions.iter().copied());
            self.nav.fit_zoom = fit_for(min, max);
        }
        // The camera glides to its goal: everything (Fit), some notes, or
        // one note in the middle.
        let target = if self.auto_fit && !positions.is_empty() {
            let (mut min, mut max) = bounds(
                &mut positions
                    .iter()
                    .enumerate()
                    .filter(|(i, _)| !filtered[*i])
                    .map(|(_, p)| *p),
            );
            if !min.x.is_finite() {
                (min, max) = bounds(&mut positions.iter().copied());
            }
            if self.anchored {
                // The local graph is framed around its note.
                let half = min.abs().max(max.abs());
                (min, max) = (-half, half);
            }
            let zoom = fit_for(min, max);
            Some((
                zoom,
                -(min + max) * 0.5 * zoom + Vec2::new(shift.x, (ABOVE - BELOW) / 2.0),
            ))
        } else {
            match &self.nav.goal {
                Some(Goal::Node(i, zoom)) => positions
                    .get(*i)
                    .map(|p| (*zoom, view.center() - rect.center() - *p * *zoom)),
                Some(Goal::Nodes(list)) => {
                    let (min, max) =
                        bounds(&mut list.iter().filter_map(|i| positions.get(*i).copied()));
                    min.x.is_finite().then(|| {
                        let extent = (max - min).max(Vec2::splat(160.0));
                        let zoom = (goal_room.x / extent.x)
                            .min(goal_room.y / extent.y)
                            .clamp(0.015, 1.6);
                        (
                            zoom,
                            -(min + max) * 0.5 * zoom
                                + Vec2::new(shift.x, (ABOVE + extra - BELOW) / 2.0),
                        )
                    })
                }
                Some(Goal::Point(world, zoom)) => {
                    Some((*zoom, self.nav.arc_centre - *world * *zoom))
                }
                Some(Goal::Camera(pan, zoom)) => Some((*zoom, *pan)),
                None => None,
            }
        };
        if let Some((zoom, pan)) = target {
            // The first view of a graph is placed at once; later changes
            // glide there (time-based, so any frame rate).
            let blend = if self.initial_fit && self.auto_fit {
                1.0
            } else {
                1.0 - (-ui.input(|i| i.stable_dt).min(0.1) * 9.0).exp()
            };
            self.zoom += (zoom - self.zoom) * blend;
            self.pan += (pan - self.pan) * blend;
            if self.auto_fit {
                self.initial_fit = false;
            }
            let moving = (zoom - self.zoom).abs() > zoom * 0.002 || (pan - self.pan).length() > 0.5;
            if moving {
                ui.ctx().request_repaint();
            } else if !self.auto_fit && !frame.running {
                self.nav.goal = None;
            }
        }
        let pointer = ui.input(|i| i.pointer.hover_pos());
        // Graph labels slice: an arranged hub uses the whole room (the
        // minimap comes back when it is unlocked).
        let arcs_before = self.arcs_view();
        let mini = if arcs_before.is_some() {
            Rect::NOTHING
        } else {
            self.minimap_frame(rect, n)
        };
        if mini.is_positive() {
            overlays.push(mini);
        }
        let can_point = pointer.is_some_and(|p| {
            rect.contains(p) && !control_rect.contains(p) && !overlays.iter().any(|r| r.contains(p))
        });
        if can_point && ui.input(|i| i.pointer.delta() != Vec2::ZERO || i.pointer.any_pressed()) {
            self.keyboard_navigation = false;
        }
        if response.is_pointer_button_down_on() && can_point {
            response.request_focus();
        }
        // The selection: an attachment or unresolved link chosen here while
        // this note stays open, else the open note.
        if self
            .picked
            .as_ref()
            .is_some_and(|(_, at)| at.as_str() != current)
        {
            self.picked = None;
        }
        let selection = self.picked.as_ref().map_or(current, |(id, _)| id.as_str());
        let selected_index = self.data.nodes.iter().position(|n| n.id == selection);
        let keys = self.keyboard(
            ui,
            &response,
            rect,
            control_rect,
            &positions,
            selected_index,
            &o,
            lit.as_deref().map(Vec::as_slice),
            current,
        );
        let keyboard_pick = keys.pick;
        if let Some((index, open)) = keyboard_pick {
            action = self.pick(index, open, current).or(action);
        }
        if can_point {
            let (wheel, pinch) = ui.input(|i| (i.smooth_scroll_delta.y, i.zoom_delta()));
            if pinch != 1.0 || wheel != 0.0 {
                self.zoom_at(
                    pointer.unwrap(),
                    rect,
                    if pinch != 1.0 {
                        pinch
                    } else {
                        (wheel * 0.0025).exp()
                    },
                );
                self.nav.goal = None;
            }
        }
        let screen_pan = self.pan;
        // While a transition runs, kept nodes glide from their old places.
        let mut gliding = false;
        let progress = self.transition.as_ref().map(|(_, start)| {
            let t = ((now - start) / TRANSITION_SECONDS).clamp(0.0, 1.0) as f32;
            1.0 - (1.0 - t).powi(3)
        });
        if progress.is_some_and(|t| t >= 1.0) {
            self.transition = None;
        }
        let mut screen: Vec<_> = positions
            .iter()
            .enumerate()
            .map(|(i, p)| {
                let mut at = *p;
                if let (Some((from, _)), Some(t)) = (&self.transition, progress) {
                    if let Some(Some(f)) = from.get(i) {
                        at = *f + (at - *f) * t;
                        gliding = true;
                    }
                }
                rect.center() + self.pan + at * self.zoom
            })
            .collect();
        if gliding || closing {
            ui.ctx().request_repaint();
        }
        let mut radii: Vec<_> = self
            .data
            .nodes
            .iter()
            .map(|n| {
                mark_radius_scaled(n.degree, o.size_scale, self.size_by_links)
                    * match n.kind {
                    NodeKind::Note => 1.0,
                    NodeKind::File => 0.7,
                    NodeKind::Ghost => 0.85,
                    NodeKind::Tag => 0.75,
                } * self.node_scale
                    // Marks shrink with deep zoom-outs (large notebooks), where
                    // thousands of overlapping full-size discs cost far more
                    // to tessellate and read worse.
                    * self.zoom.sqrt().clamp(0.35, 1.6)
            })
            .collect();
        // Arranged notes sit a row apart: their marks stay within it.
        if let Some(a) = &arcs_before {
            let scale = (self.zoom / a.zoom.max(1e-3)).max(0.5);
            let (cap, small) = (a.radius * scale, 4.5 * scale);
            for &i in a.right.keys() {
                if let Some(r) = radii.get_mut(i) {
                    *r = r.min(cap);
                }
            }
            for &i in &a.block {
                if let Some(r) = radii.get_mut(i) {
                    *r = r.min(small);
                }
            }
        }
        // Panes slice: a running timelapse shows notes oldest first.
        let shown = self.extras.timelapse(ui.ctx(), &self.data);
        let clustering = self.cluster_view_on(&o);
        // In cluster view, notes of a collapsed cluster are drawn as its
        // bubble, except those a lock keeps lit.
        let individual = |nav: &nav::Nav, lit: Option<&Arc<Vec<u8>>>, i: usize| {
            !clustering
                || nav.expanded.contains(&o.clusters.of[i])
                || (nav.focus.is_some() && lit.is_some_and(|l| l[i] != u8::MAX))
        };
        let hidden_now = |nav: &nav::Nav, lit: Option<&Arc<Vec<u8>>>, i: usize| {
            shown.as_ref().is_some_and(|v| !v[i]) || filtered[i] || !individual(nav, lit, i)
        };
        let closer = self.closer_on();
        let hovered = pointer.filter(|_| can_point).and_then(|p| {
            screen
                .iter()
                .enumerate()
                .filter(|(i, _)| !hidden_now(&self.nav, lit.as_ref(), *i))
                .filter(|(i, _)| !closer || lit.as_ref().is_some_and(|l| l[*i] != u8::MAX))
                .filter_map(|(i, n)| {
                    let d = n.distance(p);
                    (d < radii[i].max(8.0) + 3.0).then_some((i, d))
                })
                .min_by(|a, b| a.1.total_cmp(&b.1))
                .map(|(i, _)| i)
        });
        // Graph labels slice: the link line under the pointer (when no note
        // is), for the sentence it comes from.
        // It shows once the pointer rests there, below the header.
        let rest = match (pointer, self.nav.pointer_rest) {
            (Some(p), Some((q, t))) if p.distance(q) < 1.5 => Some((q, t)),
            (Some(p), _) => Some((p, now)),
            (None, _) => None,
        };
        self.nav.pointer_rest = rest;
        let resting = rest.is_some_and(|(_, t)| now - t > 0.3);
        if !resting && hovered.is_none() && pointer.is_some() {
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(320));
        }
        let hovered_link = if hovered.is_none()
            && can_point
            && resting
            && !response.dragged()
            && !self.cluster_view_on(&o)
            && pointer.is_some_and(|p| p.y > below + 6.0)
        {
            pointer.and_then(|p| {
                let lit_only = lit.as_ref().filter(|_| self.nav.focus.is_some());
                let mut best: Option<(f32, usize, usize)> = None;
                for &(a, b) in &self.data.edges {
                    let (s0, s1) = (screen[a], screen[b]);
                    if !Rect::from_two_pos(s0, s1).expand(6.0).contains(p)
                        || hidden_now(&self.nav, lit.as_ref(), a)
                        || hidden_now(&self.nav, lit.as_ref(), b)
                        || lit_only.is_some_and(|l| l[a] == u8::MAX || l[b] == u8::MAX)
                    {
                        continue;
                    }
                    let d = segment_distance(p, s0, s1);
                    if d < 5.0 && best.is_none_or(|(bd, ..)| d < bd) {
                        best = Some((d, a, b));
                    }
                }
                best.map(|(_, a, b)| (a, b))
            })
        } else {
            None
        };
        self.nav.link_hover = hovered_link;
        // Capture the target on press, before egui's drag threshold is crossed.
        // A fast first movement may already be well outside the node's radius.
        if response.is_pointer_button_down_on()
            && ui.input(|i| i.pointer.any_pressed())
            && can_point
        {
            self.dragged_node = hovered;
            self.dragging_background = hovered.is_none();
        }
        if response.drag_started() {
            self.auto_fit = false;
            self.nav.goal = None;
            if self.dragged_node.is_some() {
                // A dragged note goes back to the layout's places.
                self.leave_closer();
            }
        }
        if response.dragged() {
            if let (Some(index), Some(p), Some(worker)) = (self.dragged_node, pointer, &self.worker)
            {
                worker.send(Command::Pin(
                    index,
                    Some((p - rect.center() - self.pan) / self.zoom),
                ));
            } else if self.dragging_background {
                self.pan += response.drag_delta();
                self.nav.camera_touched = true;
            }
        }
        if response.drag_stopped() {
            if let (Some(index), Some(worker)) = (self.dragged_node.take(), &self.worker) {
                worker.send(Command::Pin(index, None));
            }
            self.dragging_background = false;
        } else if ui.input(|i| i.pointer.any_released()) {
            // A simple click never pinned the node; discard its pending drag.
            self.dragged_node = None;
            self.dragging_background = false;
        }
        // A dragged note follows the pointer exactly, ahead of the layout.
        if let (Some(index), Some(p), true) = (self.dragged_node, pointer, response.dragged()) {
            if let Some(at) = screen.get_mut(index) {
                *at = p;
            }
        }
        // Pointer gestures, before drawing so a lock shows at once. A click
        // locks the note's neighbourhood (another note moves the lock), a
        // double-click also frames it, ⌘-click opens, and a click on empty
        // paper unlocks. The second click of a bubble's double-click zooms
        // into that cluster instead.
        // A bubble opens on its first click, so its double-click is seen as
        // a second press there soon after; the click that follows is not a
        // click on what now lies under the pointer.
        if let Some((c, t, p)) = self.nav.bubble_click {
            if now - t > 0.5 {
                self.nav.bubble_click = None;
            } else if ui.input(|i| i.pointer.any_pressed())
                && pointer.is_some_and(|q| q.distance(p) < 12.0)
            {
                self.nav.bubble_click = None;
                self.nav.swallow = Some(now);
                self.zoom_to_cluster(c, &o);
            }
        }
        let mut primary = can_point && response.clicked_by(egui::PointerButton::Primary);
        if primary {
            if let Some(t) = self.nav.swallow.take() {
                primary = now - t > 0.6;
            }
        }
        if primary && !keys.handled {
            if let Some(index) = hovered {
                // ⌘ as the platform reports it, or on the click itself.
                let open = ui.input(|i| {
                    i.modifiers.command
                        || i.events.iter().any(|e| {
                            matches!(e, egui::Event::PointerButton { modifiers, .. } if modifiers.command)
                        })
                });
                if open {
                    action = self.pick(index, true, current).or(action);
                } else if let Some(from) =
                    self.nav.path_from.take().and_then(|id| self.index_of(&id))
                {
                    // Graph labels slice: the second note of a path.
                    self.show_path(&o, from, index);
                } else {
                    let id = self.data.nodes[index].id.clone();
                    self.focus_on(&id);
                    if response.double_clicked() {
                        self.look_closer(ui, s, &o, &real);
                    } else {
                        // Graph labels slice: the lock is framed (or a hub
                        // arranged) once a double-click can no longer come,
                        // so the second click still lands on its note.
                        self.nav.defer_until = now + DOUBLE_CLICK_SECONDS;
                    }
                    action = self.pick(index, false, current).or(action);
                }
            } else {
                self.clear_focus();
                self.nav.path = None;
                self.nav.path_from = None;
            }
        }
        // Assistive activation acts on the selection, never a stale pointer
        // position (pointer clicks above keep their hit-tested target).
        if response.clicked() && !response.clicked_by(egui::PointerButton::Primary) && !keys.handled
        {
            if let Some(index) = selected_index {
                action = self.pick(index, true, current).or(action);
            }
        }
        // A right-click names the note the context menu acts on.
        if response.secondary_clicked() {
            self.nav.menu = hovered;
        }
        // Graph labels slice: a new lock is arranged (a hub) or framed.
        self.lock_changed(ui, s, &o, &real);
        let closer = self.closer_on();
        let arcs_now = self.arcs_view();
        // The lock may have changed: light its neighbourhood now.
        let lit = self.lit(&o);
        let locked = self.nav.focus.is_some();
        let lit_ref = lit.as_deref().map(Vec::as_slice);
        // The local graph's note is lit like a lock, more gently.
        let gentle = !locked && lit.is_some();
        let hidden: Vec<bool> = (0..n)
            .map(|i| hidden_now(&self.nav, lit.as_ref(), i))
            .collect();
        let cursor = self
            .nav
            .focus
            .as_ref()
            .and_then(|f| self.index_of(&f.cursor));
        let centre = self
            .nav
            .focus
            .as_ref()
            .and_then(|f| self.index_of(&f.centre));
        let active = keyboard_pick
            .map(|(index, _)| index)
            .or(cursor)
            .or(selected_index);
        // Graph labels slice: a row hovered in the neighbour list lights
        // its note too.
        self.nav.graph_hover = hovered;
        let highlight = self
            .dragged_node
            .or(self.nav.list_hover.filter(|i| *i < n))
            .or(if self.keyboard_navigation && response.has_focus() {
                active
            } else {
                hovered
            });
        // Hover emphasis eases in and out: everything but the hovered note,
        // its neighbours and their links fades back (a lock keeps its own).
        if highlight.is_some() {
            self.faded = highlight;
        }
        let fade = ui.ctx().animate_bool_with_time(
            response.id.with("hover_fade"),
            highlight.is_some() && !locked,
            0.18,
        );
        let focus = if locked {
            highlight
        } else {
            highlight.or(self.faded.filter(|_| fade > 0.0))
        };
        // The hovered note and its neighbours, as flags.
        let mut neighbors = vec![false; n];
        if let Some(index) = focus {
            neighbors[index] = true;
            for &j in o.adjacency.of(index) {
                neighbors[j as usize] = true;
            }
        }
        // Find: notes that do not match fade while typing.
        // Graph labels slice: a path shown fades the rest as find does.
        let path = self.path_now();
        let matched = self.found(s, &o).map(|f| f.matched.clone()).or_else(|| {
            path.as_ref().map(|p| {
                let mut mask = vec![false; n];
                for &i in p.iter() {
                    if let Some(m) = mask.get_mut(i) {
                        *m = true;
                    }
                }
                Arc::new(mask)
            })
        });
        let path_pairs: HashSet<(usize, usize)> = path
            .as_ref()
            .map(|p| {
                p.windows(2)
                    .flat_map(|w| [(w[0], w[1]), (w[1], w[0])])
                    .collect()
            })
            .unwrap_or_default();
        let matched_ref = matched.as_deref().map(Vec::as_slice);
        let hubs = self.hub_flags();
        // Flat paper: no ruling, so the notes and links carry the picture.
        let mut shapes = vec![egui::Shape::rect_filled(rect, 0.0, canvas())];
        if response.has_focus() {
            shapes.push(egui::Shape::rect_stroke(
                rect.shrink(1.0),
                0.0,
                egui::Stroke::new(1.5, tint(blue(), 0.6)),
                egui::StrokeKind::Inside,
            ));
        }
        // Cluster view: one bubble per collapsed cluster, a ring around each
        // open one.
        let bubbles = if clustering {
            self.bubbles(&o, &real, &filtered, rect)
        } else {
            Vec::new()
        };
        for b in bubbles.iter().filter(|b| !b.collapsed) {
            let colour = nav::slot_color(o.cluster_slots[b.cluster as usize]);
            shapes.push(egui::Shape::Circle(egui::epaint::CircleShape {
                center: b.centre,
                radius: b.radius,
                fill: tint(colour, 0.06),
                stroke: egui::Stroke::new(1.2, tint(colour, 0.45)),
            }));
        }
        // How faint ordinary links are: fewer on screen, stronger.
        let on_screen = (0..n)
            .filter(|&i| !hidden[i] && screen.get(i).is_some_and(|p| rect.contains(*p)))
            .count();
        let shown_nodes = (0..n).filter(|&i| !hidden[i]).count().max(1);
        let visible_edges =
            (self.data.edges.len() as f32 * on_screen as f32 / shown_nodes as f32).max(1.0);
        let base = (420.0 / visible_edges).sqrt().clamp(0.12, 0.85);
        let style = nav::hash_of((
            (
                o.key,
                self.nav
                    .focus
                    .as_ref()
                    .map(|f| (f.centre.clone(), f.cursor.clone())),
                self.focus_hops,
                self.nav.found.as_ref().map(|f| f.text.clone()),
                self.nav.isolate,
                clustering,
            ),
            (
                self.nav.expanded.iter().copied().collect::<Vec<_>>(),
                self.hub_links,
                self.hide_cross_links,
                self.hub_percent.to_bits(),
                self.nav.only,
                (base * 50.0).round() as u32,
                gentle,
                arcs_now.is_some(),
                (hovered_link, path.as_ref().map(|p| p.len())),
            ),
            bubbles
                .iter()
                .map(|b| {
                    (
                        b.centre.x.to_bits(),
                        b.centre.y.to_bits(),
                        b.radius.to_bits(),
                    )
                })
                .collect::<Vec<_>>(),
        ));
        let edge_key = EdgeKey {
            data: self.data.clone(),
            positions: positions.clone(),
            rect,
            clip_rect: painter.clip_rect(),
            pan: screen_pan,
            zoom: self.zoom,
            node_scale: self.node_scale,
            edge_scale: self.edge_scale,
            arrows: self.arrows,
            highlight,
            pixels_per_point: ui.ctx().pixels_per_point(),
            options: ui.ctx().options(|o| o.tessellation_options),
            dark: super::theme::dark(),
            style,
        };
        let aggregate = clustering.then(|| self.aggregate(&o, &hidden, &filtered, lit.as_ref()));
        // Links between bubbles: thicker and stronger the more there are,
        // relative to the busiest pair.
        let strongest = aggregate.as_ref().map_or(1.0, |a| {
            a.iter()
                .filter(|e| matches!((e.0, e.1), (Unit::Cluster(_), Unit::Cluster(_))))
                .map(|e| e.2)
                .max()
                .unwrap_or(1) as f32
        });
        let edge_scale = self.edge_scale;
        let arrows = self.arrows && self.zoom > 0.25;
        let hide_cross = self.hide_cross_links;
        let hub_links = self.hub_links;
        let data = self.data.clone();
        let lit_for_edges = lit.clone();
        // Graph labels slice: which way each of the locked note's links
        // goes (drawn solid with an arrow out, dashed in).
        let lock_dirs = if locked { self.neighbours() } else { None };
        let arcs_on = arcs_now.is_some();
        self.edge_cache.draw(
            ui.ctx(),
            edge_key,
            frame.running || gliding || closing || shown.is_some(),
            &mut shapes,
            |shapes| {
                let lit = lit_for_edges.as_deref().map(Vec::as_slice);
                // One link's colour and width, or None when it is not drawn.
                let style = |a: usize, b: usize, cross: bool| -> Option<(Color32, f32, bool)> {
                    if hovered_link == Some((a, b)) || path_pairs.contains(&(a, b)) {
                        return Some((tint(blue(), 0.9), 1.7, true));
                    }
                    let incident = |i: usize| {
                        highlight == Some(i) || (locked && (centre == Some(i) || cursor == Some(i)))
                    };
                    if incident(a) || incident(b) {
                        return Some((tint(blue(), 0.9), 1.7, true));
                    }
                    let mut alpha = base;
                    let mut colour = link_ink();
                    if cross {
                        if hide_cross {
                            return None;
                        }
                        alpha *= 0.4;
                    } else {
                        let slot = o.cluster_slots[o.clusters.of[a] as usize];
                        if slot != nav::Slot::Neutral {
                            colour = nav::mix(link_ink(), nav::slot_color(slot), 0.5);
                        }
                    }
                    if hubs.get(a).copied().unwrap_or(false)
                        || hubs.get(b).copied().unwrap_or(false)
                    {
                        match hub_links {
                            HubLinks::Hide => return None,
                            HubLinks::Dim => alpha *= 0.25,
                            HubLinks::Show => {}
                        }
                    }
                    if let Some(lit) = lit {
                        if lit[a] != u8::MAX && lit[b] != u8::MAX {
                            alpha = alpha.max(if gentle {
                                base
                            } else if arcs_on {
                                0.16
                            } else {
                                0.55
                            });
                        } else {
                            alpha *= if gentle {
                                0.45
                            } else if closer {
                                0.0
                            } else {
                                0.12
                            };
                        }
                    } else if highlight.is_some() {
                        alpha = 0.14;
                    }
                    if let Some(m) = matched_ref {
                        if !(m[a] && m[b]) {
                            alpha *= 0.15;
                        }
                    }
                    (alpha >= 0.015).then_some((tint(colour, alpha), 1.15, false))
                };
                let mut emphasised = Vec::new();
                let line = |shapes: &mut Vec<egui::Shape>,
                            start: Pos2,
                            end: Pos2,
                            colour: Color32,
                            width: f32,
                            tip: Option<f32>| {
                    let stroke = egui::Stroke::new(edge_scale * width, colour);
                    shapes.push(egui::Shape::line_segment([start, end], stroke));
                    if let (true, Some(r)) = (arrows, tip) {
                        let direction = (end - start).normalized();
                        let tip = end - direction * (r + 3.0);
                        let back = tip - direction * 7.0;
                        let side = Vec2::new(-direction.y, direction.x) * 3.0;
                        shapes.push(egui::Shape::line(
                            vec![back + side, tip, back - side],
                            stroke,
                        ));
                    }
                };
                if let Some(aggregate) = &aggregate {
                    let at = |u: Unit| match u {
                        Unit::Node(i) => screen.get(i as usize).copied(),
                        Unit::Cluster(c) => bubbles
                            .iter()
                            .find(|b| b.cluster == c && b.collapsed)
                            .map(|b| b.centre),
                    };
                    for &(ua, ub, count) in aggregate.iter() {
                        let (Some(start), Some(end)) = (at(ua), at(ub)) else {
                            continue;
                        };
                        if !Rect::from_two_pos(start, end).expand(2.0).intersects(rect) {
                            continue;
                        }
                        let count = count as f32;
                        let share = (count.ln_1p() / strongest.ln_1p().max(1e-3)).min(1.0);
                        match (ua, ub) {
                            (Unit::Node(a), Unit::Node(b)) => {
                                let (a, b) = (a as usize, b as usize);
                                let cross = o.clusters.of[a] != o.clusters.of[b];
                                if let Some((colour, width, strong)) = style(a, b, cross) {
                                    if strong {
                                        emphasised.push((start, end, None, None));
                                    } else {
                                        line(shapes, start, end, colour, width, None);
                                    }
                                }
                            }
                            (Unit::Cluster(_), Unit::Cluster(_)) => line(
                                shapes,
                                start,
                                end,
                                tint(link_ink(), 0.1 + 0.5 * share * share),
                                0.8 + 6.0 * share * share,
                                None,
                            ),
                            (Unit::Node(i), _) | (_, Unit::Node(i)) => {
                                let i = i as usize;
                                let strong = highlight == Some(i)
                                    || (locked && (centre == Some(i) || cursor == Some(i)));
                                if strong {
                                    emphasised.push((start, end, None, None));
                                } else {
                                    line(
                                        shapes,
                                        start,
                                        end,
                                        tint(link_ink(), (base * 0.8).max(0.18)),
                                        (0.8 + 0.5 * count.ln()).min(4.0),
                                        None,
                                    );
                                }
                            }
                        }
                    }
                } else {
                    for &e in &o.edge_order {
                        let (a, b) = data.edges[e as usize];
                        if hidden[a] || hidden[b] {
                            continue;
                        }
                        let (start, end) = (screen[a], screen[b]);
                        if !Rect::from_two_pos(start, end).expand(2.0).intersects(rect) {
                            continue;
                        }
                        let Some((colour, width, strong)) = style(a, b, o.cross[e as usize]) else {
                            continue;
                        };
                        if strong {
                            emphasised.push((start, end, Some(radii[b]), Some((a, b))));
                        } else {
                            line(shapes, start, end, colour, width, Some(radii[b]));
                        }
                    }
                }
                // The hovered and locked notes' links, fully and on top. The
                // locked note's own links show which way they go: out of it
                // solid with an arrow at the far note, into it dashed, both
                // ways solid with arrows each way (once per pair).
                let accent = tint(blue(), 0.9);
                let stroke = egui::Stroke::new(edge_scale * 1.7, accent);
                let head = |shapes: &mut Vec<egui::Shape>, tip: Pos2, towards: Vec2| {
                    let d = towards.normalized();
                    let back = tip - d * 7.0;
                    let side = Vec2::new(-d.y, d.x) * 3.5;
                    shapes.push(egui::Shape::line(
                        vec![back + side, tip, back - side],
                        stroke,
                    ));
                };
                for (start, end, tip, pair) in emphasised {
                    let dir = pair.and_then(|(a, b)| {
                        let nb = lock_dirs.as_ref()?;
                        if a == nb.centre {
                            Some((
                                b,
                                nb.dirs.get(&b).copied().unwrap_or(labels::OUTGOING),
                                false,
                            ))
                        } else if b == nb.centre {
                            Some((
                                a,
                                nb.dirs.get(&a).copied().unwrap_or(labels::INCOMING),
                                true,
                            ))
                        } else {
                            None
                        }
                    });
                    let Some((other, d, into)) = dir else {
                        line(shapes, start, end, accent, 1.7, tip);
                        continue;
                    };
                    let both = d == labels::INCOMING | labels::OUTGOING;
                    if both && into {
                        continue;
                    }
                    let (from, to) = if into { (end, start) } else { (start, end) };
                    let v = to - from;
                    if v.length() < 1.0 {
                        continue;
                    }
                    if d == labels::INCOMING {
                        shapes.extend(egui::Shape::dashed_line(&[from, to], stroke, 5.0, 4.0));
                    } else {
                        shapes.push(egui::Shape::line_segment([from, to], stroke));
                        let r = radii.get(other).copied().unwrap_or(4.0);
                        head(shapes, to - v.normalized() * (r + 2.5), v);
                    }
                    if d & labels::INCOMING != 0 && v.length() > 60.0 {
                        head(shapes, from + v * 0.5 - v.normalized() * 3.0, -v);
                    }
                }
            },
        );
        // Collapsed clusters: a bubble sized by its notes.
        for b in bubbles.iter().filter(|b| b.collapsed) {
            let colour = nav::slot_color(o.cluster_slots[b.cluster as usize]);
            let dim = if locked && !b.lit { 0.4 } else { 1.0 };
            let hot = self.nav.bubble_hover == Some(b.cluster);
            shapes.push(egui::Shape::circle_filled(
                b.centre,
                b.radius + 1.5,
                canvas(),
            ));
            shapes.push(egui::Shape::Circle(egui::epaint::CircleShape {
                center: b.centre,
                radius: b.radius,
                fill: tint(colour, 0.22 * dim + if hot { 0.08 } else { 0.0 }),
                stroke: if hot {
                    egui::Stroke::new(2.5, blue())
                } else {
                    egui::Stroke::new(1.6, tint(colour, 0.9 * dim))
                },
            }));
        }
        // Graph labels slice: each folder's run of arranged notes is held
        // by a thin arc in its colour, just inside the marks.
        if let Some(a) = &arcs_now {
            for (run, colour, right) in &a.runs {
                let points: Vec<Pos2> = run
                    .iter()
                    .filter_map(|&i| screen.get(i).copied())
                    .map(|p| p + Vec2::new(if *right { -11.0 } else { 11.0 }, 0.0))
                    .collect();
                if points.len() >= 2 {
                    shapes.push(egui::Shape::line(
                        points,
                        egui::Stroke::new(2.0, tint(*colour, 0.42)),
                    ));
                }
            }
        }
        for (i, node) in self.data.nodes.iter().enumerate() {
            let Some(&p) = screen.get(i) else {
                break;
            };
            let radius = radii[i];
            if !rect.expand(radius + 6.0).contains(p) || hidden[i] {
                continue;
            }
            let mut alpha = 1.0;
            if let Some(lit) = lit_ref {
                if lit[i] == u8::MAX {
                    alpha = if gentle {
                        0.45
                    } else if closer {
                        0.07
                    } else {
                        0.14
                    };
                } else if lit[i] == 2 {
                    alpha = if arcs_now.is_some() { 0.22 } else { 0.85 };
                }
                if highlight == Some(i) {
                    alpha = 1.0;
                }
            } else if focus.is_some() && !neighbors[i] {
                alpha = 1.0 - 0.8 * fade;
            }
            if matched_ref.is_some_and(|m| !m[i]) {
                alpha *= 0.18;
            }
            let color = match node.kind {
                NodeKind::File => filters::file_color(),
                NodeKind::Ghost => muted(),
                NodeKind::Tag => extras::tag_color(),
                NodeKind::Note => nav::slot_color(o.slots[i]),
            };
            // The locked note sits in a soft accent halo.
            if locked && centre == Some(i) {
                shapes.push(egui::Shape::circle_filled(
                    p,
                    radius + 9.0,
                    tint(blue(), 0.16),
                ));
            }
            // A paper rim separates a mark from the lines beneath it; on
            // marks this small it is invisible, so it is not drawn.
            match node.kind {
                NodeKind::Note => {
                    if radius >= 3.0 {
                        shapes.push(egui::Shape::circle_filled(p, radius + 1.5, canvas()));
                    }
                    shapes.push(egui::Shape::circle_filled(p, radius, tint(color, alpha)));
                }
                // Attachments: small rounded squares.
                NodeKind::File => {
                    let square = Rect::from_center_size(p, Vec2::splat(radius * 1.8));
                    if radius >= 3.0 {
                        shapes.push(egui::Shape::rect_filled(
                            square.expand(1.5),
                            radius * 0.45,
                            canvas(),
                        ));
                    }
                    shapes.push(egui::Shape::rect_filled(
                        square,
                        radius * 0.35,
                        tint(color, alpha),
                    ));
                }
                // Panes slice: tags are small diamonds.
                NodeKind::Tag => extras::tag_mark(&mut shapes, p, radius, tint(color, alpha)),
                // Unresolved links: hollow rings, a note not yet written.
                NodeKind::Ghost => {
                    shapes.push(egui::Shape::circle_filled(p, radius + 1.0, canvas()));
                    shapes.push(egui::Shape::circle_stroke(
                        p,
                        (radius - 0.75).max(0.5),
                        egui::Stroke::new(1.5, tint(color, alpha * 0.9)),
                    ));
                }
            }
            if active == Some(i) {
                shapes.push(egui::Shape::circle_stroke(
                    p,
                    radius + 3.5,
                    egui::Stroke::new(2.0, blue()),
                ));
            } else if highlight == Some(i) || (locked && centre == Some(i)) {
                shapes.push(egui::Shape::circle_stroke(
                    p,
                    radius + 3.0,
                    egui::Stroke::new(1.5, tint(blue(), 0.65)),
                ));
            }
        }
        // The note under the pointer, or the selected note (or the bubble
        // under the pointer): who it is and how it connects, in one place,
        // with an Open button. Placed before labels so they avoid it.
        let mut card_width = 0.0;
        let mut card_shapes = Vec::new();
        let mut card_rect = Rect::NOTHING;
        let mut card_open = None;
        let card_lines = if let Some(c) = self.nav.bubble_hover {
            let c = c as usize;
            Some((
                o.clusters.names[c].clone(),
                format!(
                    "{} links inside, {} to other clusters",
                    o.inside[c], o.outside[c]
                ),
                nav::notes(o.clusters.sizes[c]),
                None,
            ))
        } else if let Some(i) = if list_open && locked {
            // Graph labels slice: the open list names the locked note.
            None
        } else {
            highlight.or(active)
        } {
            let node = &self.data.nodes[i];
            let (incoming, outgoing) = self.data.edges.iter().fold((0, 0), |(a, b), e| {
                (a + usize::from(e.1 == i), b + usize::from(e.0 == i))
            });
            let plural = |n: usize| if n == 1 { "" } else { "s" };
            let links = match (node.kind, incoming, outgoing) {
                (NodeKind::File, i, _) => format!("Attachment, linked from {i} note{}", plural(i)),
                (NodeKind::Ghost, i, _) => format!("Not created yet, {i} link{}", plural(i)),
                (NodeKind::Tag, i, _) => format!("Tag on {i} note{}", plural(i)),
                (_, 0, 0) => "No links yet".to_owned(),
                (_, i, o) => format!("{i} incoming, {o} outgoing link{}", plural(o)),
            };
            let path = if node.kind == NodeKind::Ghost {
                "Unresolved link".to_owned()
            } else if node.kind == NodeKind::Tag {
                "Double-click to search it".to_owned()
            } else {
                node.path.clone()
            };
            let openable = matches!(node.kind, NodeKind::Note | NodeKind::File);
            Some((node.title.clone(), links, path, openable.then_some(i)))
        } else {
            None
        };
        if let Some((title, links, path, open)) = card_lines {
            // Two lines: the title, then where it lives and how it connects.
            let line = |text: &str, size: f32, color: Color32, width: f32| {
                let mut job = egui::text::LayoutJob::simple_singleline(
                    text.to_owned(),
                    egui::FontId::proportional(size),
                    color,
                );
                job.wrap.max_width = width;
                job.wrap.max_rows = 1;
                job.wrap.break_anywhere = true;
                ui.fonts(|f| f.layout_job(job))
            };
            let button = if open.is_some() { 92.0 } else { 0.0 };
            // The card stops short of the minimap and the Controls panel
            // when they reach down to its row (a small window).
            let room = [mini, control_rect]
                .into_iter()
                .filter(|r| r.is_positive() && r.bottom() > rect.bottom() - 120.0)
                .map(|r| r.left() - 8.0)
                .fold(rect.right() - 12.0, f32::min)
                - (rect.left() + 12.0);
            let limit = (rect.width() * 0.55)
                .clamp(140.0, 360.0)
                .min(room - 24.0 - button)
                .max(60.0);
            let title = line(&title, 13.5, ink(), limit);
            let links = line(&links, 11.5, muted(), limit);
            let path = line(
                &path,
                11.5,
                muted(),
                (limit - links.size().x - 18.0).max(40.0),
            );
            let second = path.size().x + 18.0 + links.size().x;
            let width = title.size().x.max(second) + 24.0 + button;
            let height = title.size().y + 3.0 + path.size().y + 18.0;
            let card = Rect::from_min_size(
                rect.left_bottom() + Vec2::new(12.0, -12.0 - height),
                Vec2::new(width, height),
            );
            if card.top() > below + 8.0 {
                card_width = width + 12.0;
                card_rect = card;
                card_shapes.push(egui::Shape::rect_filled(
                    card.translate(Vec2::new(0.0, 2.0)),
                    8.0,
                    super::theme::shadow_ink(14),
                ));
                card_shapes.push(egui::Shape::Rect(egui::epaint::RectShape::new(
                    card,
                    8.0,
                    super::theme::surface(),
                    egui::Stroke::new(1.0, rule()),
                    egui::StrokeKind::Inside,
                )));
                let left = card.left() + 12.0;
                let y = card.top() + 9.0;
                let below_title = y + title.size().y + 3.0;
                card_shapes.push(egui::Shape::circle_filled(
                    egui::pos2(
                        left + path.size().x + 9.0,
                        below_title + path.size().y / 2.0,
                    ),
                    1.5,
                    muted(),
                ));
                let at = egui::pos2(left + path.size().x + 18.0, below_title);
                card_shapes.push(egui::Shape::galley(egui::pos2(left, y), title, ink()));
                card_shapes.push(egui::Shape::galley(
                    egui::pos2(left, below_title),
                    path,
                    muted(),
                ));
                card_shapes.push(egui::Shape::galley(at, links, muted()));
                card_open = open.map(|i| {
                    (
                        i,
                        Rect::from_center_size(
                            egui::pos2(card.right() - 12.0 - 38.0, card.center().y),
                            Vec2::new(76.0, 24.0),
                        ),
                    )
                });
            }
        }
        // Graph labels slice: the help line is placed first, so labels keep
        // clear of it (an arranged hub leaves it out).
        let help = if locked {
            "Arrows or Tab step · Space locks there · Enter opens · Esc unlocks"
        } else if response.has_focus() {
            "Arrows pan · +/− zoom · 0 fits · Page Down chooses · Space locks"
        } else {
            "Click locks a note's links · double-click looks closer · ⌘-click opens"
        };
        let help_galley =
            ui.fonts(|f| f.layout_no_wrap(help.into(), egui::FontId::proportional(11.0), muted()));
        // Bottom right (left of the minimap), or beside the open controls;
        // only where it fits.
        let right_edge = if control_rect.is_positive() {
            control_rect.left() - 12.0
        } else if mini.is_positive() {
            mini.left() - 12.0
        } else {
            rect.right() - 14.0
        };
        let help_at = (arcs_now.is_none()
            && help_galley.size().x < right_edge - rect.left() - 26.0 - card_width)
            .then(|| {
                egui::pos2(
                    right_edge - help_galley.size().x,
                    rect.bottom() - 12.0 - help_galley.size().y,
                )
            });
        let help_rect = help_at.map_or(Rect::NOTHING, |at| {
            Rect::from_min_size(at, help_galley.size()).expand(2.0)
        });
        // Counts on row 2, left.
        let mut count = if self.data.notes == self.data.total_notes {
            format!("{} notes", self.data.notes)
        } else {
            format!("{} of {} notes", self.data.notes, self.data.total_notes)
        };
        if self.data.files > 0 {
            count += &format!("    {} files", self.data.files);
        }
        if self.data.ghosts > 0 {
            count += &format!("    {} unresolved", self.data.ghosts);
        }
        let summary = format!(
            "{count}    {} links{}",
            self.data.edges.len(),
            if frame.running {
                "    arranging…"
            } else {
                ""
            }
        );
        let summary_galley =
            ui.fonts(|f| f.layout_no_wrap(summary, egui::FontId::proportional(12.0), muted()));
        // Graph labels slice: placed before the labels, which keep clear.
        let summary_at =
            (summary_galley.size().x < row2_right.left() - row2.left() - 12.0).then(|| {
                (
                    egui::pos2(
                        row2.left() + 2.0,
                        row2.center().y - summary_galley.size().y / 2.0,
                    ),
                    summary_galley,
                )
            });
        let summary_rect = summary_at.as_ref().map_or(Rect::NOTHING, |(at, g)| {
            Rect::from_min_size(*at, g.size()).expand(2.0)
        });
        // Labels.
        let mut obstacles = overlays.clone();
        obstacles.extend([card_rect, control_rect, mini, help_rect, summary_rect]);
        let dim: Vec<bool> = (0..n)
            .map(|i| {
                (locked
                    && lit_ref
                        .is_some_and(|l| l[i] == u8::MAX || (arcs_now.is_some() && l[i] == 2)))
                    || (!locked && focus.is_some() && fade > 0.5 && !neighbors[i])
                    || matched_ref.is_some_and(|m| !m[i])
            })
            .collect();
        let pick = self
            .nav
            .found
            .as_ref()
            .filter(|_| self.nav.popup)
            .and_then(|f| f.ranked.get(self.nav.pick).copied());
        let mut always: Vec<usize> = path.as_ref().map(|p| p.to_vec()).unwrap_or_default();
        always.extend_from_slice(&self.always_indices());
        let label_shapes = self.labels_pass(
            ui,
            s,
            &o,
            rect,
            &screen,
            &radii,
            &hidden,
            &obstacles,
            labels::LabelState {
                highlight,
                active,
                cursor,
                centre,
                lit: lit_ref,
                gentle,
                neighbors: focus.map(|_| neighbors.as_slice()),
                fade,
                matched: matched_ref,
                pick,
                bubbles: &bubbles,
                positions: &positions,
                filtered: &filtered,
                outward: centre
                    .filter(|_| closer && arcs_now.is_none())
                    .and_then(|c| screen.get(c).copied()),
                dim: &dim,
                arcs: arcs_now.as_deref(),
                always: &always,
                clustering,
            },
        );
        shapes.extend(label_shapes);
        // Graph labels slice: the sentence of the link under the pointer.
        if let (Some(link), Some(p)) = (hovered_link, pointer) {
            self.link_card(ui, s, rect, p, link, &mut shapes);
        }
        if self.data.nodes.is_empty() {
            shapes.push(
                text_shape(
                    ui,
                    rect.center(),
                    "No notes match these graph filters.",
                    15.0,
                    muted(),
                )
                .0,
            );
        }
        if let Some((at, galley)) = summary_at {
            halo_text(&mut shapes, at, galley, canvas());
        }
        shapes.extend(card_shapes);
        // The minimap, bottom right.
        if mini.is_positive() {
            let shown_map: Vec<bool> = filtered.iter().map(|f| !f).collect();
            self.minimap(ui, &o, rect, view, &real, &shown_map, mini, &mut shapes);
        }
        if let Some(at) = help_at {
            halo_text(&mut shapes, at, help_galley, canvas());
        }
        // Panes slice: a screenshot asked for takes this frame's picture, and
        // the note under the pointer can show its preview.
        self.extras
            .capture(rect, &shapes, ui.ctx().pixels_per_point());
        self.extras.hovered = hovered
            .filter(|&i| self.data.nodes[i].kind == NodeKind::Note)
            .map(|i| {
                (
                    self.data.nodes[i].id.clone(),
                    Rect::from_center_size(screen[i], Vec2::splat(radii[i] * 2.0 + 4.0)),
                )
            });
        painter.set(drawing, egui::Shape::Vec(shapes));
        // Widgets on the paper, after it: bubbles, the card's Open button.
        if let Some(c) = self.bubble_widgets(ui, &o, &bubbles) {
            self.nav.bubble_click = Some((c, now, pointer.unwrap_or_default()));
        }
        if let Some((i, at)) = card_open {
            let label = if self.data.nodes[i].kind == NodeKind::File {
                "Open file"
            } else {
                "Open note"
            };
            if ui
                .put(at, chrome::Action::new(label).small())
                .on_hover_text("Open it (also Enter, or ⌘-click the note)")
                .clicked()
            {
                action = self.pick(i, true, current).or(action);
            }
        }
        // The context menu of the note right-clicked.
        if let Some(i) = self.nav.menu.filter(|i| *i < n) {
            let mut chosen = None;
            response.context_menu(|ui| {
                let node = &self.data.nodes[i];
                ui.label(RichText::new(nav::short(&node.title, 40)).strong());
                if matches!(node.kind, NodeKind::Note | NodeKind::File)
                    && ui.button("Open note").clicked()
                {
                    chosen = Some(0);
                    ui.close_menu();
                }
                if ui.button("Lock on this note").clicked() {
                    chosen = Some(1);
                    ui.close_menu();
                }
                // Graph labels slice: the shortest path between two notes.
                if let Some(from) = self.nav.path_from.clone().filter(|f| *f != node.id) {
                    if ui
                        .button(format!(
                            "Path to here from {}",
                            nav::short(&self.title_from(&from), 24)
                        ))
                        .clicked()
                    {
                        chosen = Some(8);
                        ui.close_menu();
                    }
                } else if ui.button("Path from here…").clicked() {
                    chosen = Some(7);
                    ui.close_menu();
                }
                if ui.button("Look closer").clicked() {
                    chosen = Some(2);
                    ui.close_menu();
                }
                if ui.button("Zoom to this note").clicked() {
                    chosen = Some(4);
                    ui.close_menu();
                }
                if ui.button("Zoom to its cluster").clicked() {
                    chosen = Some(5);
                    ui.close_menu();
                }
                // Graph labels slice: a note can keep its label always.
                let always = self.always.contains(&node.id);
                if ui
                    .button(if always {
                        "Stop labelling always"
                    } else {
                        "Always label"
                    })
                    .clicked()
                {
                    chosen = Some(6);
                    ui.close_menu();
                }
                if self.nav.focus.is_some() && ui.button("Unlock").clicked() {
                    chosen = Some(3);
                    ui.close_menu();
                }
            });
            match chosen {
                Some(0) => action = self.pick(i, true, current).or(action),
                Some(k @ (1 | 2)) => {
                    let id = self.data.nodes[i].id.clone();
                    self.focus_on(&id);
                    if k == 2 {
                        self.look_closer(ui, s, &o, &real);
                    }
                    action = self.pick(i, false, current).or(action);
                }
                Some(4) => self.zoom_to(i, false, &o),
                Some(5) => self.zoom_to(i, true, &o),
                Some(7) => {
                    self.clear_focus();
                    self.nav.path = None;
                    self.nav.path_from = Some(self.data.nodes[i].id.clone());
                    self.nav.path_miss = None;
                }
                Some(8) => {
                    if let Some(from) = self.nav.path_from.take().and_then(|id| self.index_of(&id))
                    {
                        self.show_path(&o, from, i);
                    }
                }
                Some(6) => {
                    let id = self.data.nodes[i].id.clone();
                    if let Some(k) = self.always.iter().position(|a| *a == id) {
                        self.always.remove(k);
                    } else if self.always.len() < 200 {
                        self.always.push(id);
                    }
                }
                Some(_) => self.clear_focus(),
                None => {}
            }
        }
        let selected = active.map(|i| &self.data.nodes[i]);
        let mut label = format!(
            "Note graph. {} displayed notes.{} {}",
            self.data.notes,
            if self.data.files + self.data.ghosts > 0 {
                format!(
                    " {} attachments, {} unresolved links.",
                    self.data.files, self.data.ghosts
                )
            } else {
                String::new()
            },
            selected.map_or_else(
                || "No displayed note selected.".into(),
                |n| format!(
                    "Selected: {}, {}. {} visible connections.",
                    n.title, n.path, n.degree
                )
            )
        );
        if let (Some(c), Some(lit)) = (centre, lit_ref) {
            let linked = lit.iter().filter(|d| **d != u8::MAX).count() - 1;
            label += &format!(
                " Locked on {}, {linked} linked notes within {} hop{}.",
                self.data.nodes[c].title,
                self.focus_hops,
                if self.focus_hops == 1 { "" } else { "s" }
            );
        }
        if clustering {
            label += &format!(" Cluster view: {} clusters.", o.clusters.len());
        }
        response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Other, true, &label));
        // Graph labels slice: who has the keyboard, for the next Escape.
        self.nav.prev_focus = ui.memory(|m| m.focused());
        ui.ctx().accesskit_node_builder(response.id, |node| {
            node.set_role(egui::accesskit::Role::GraphicsDocument);
            node.set_live(egui::accesskit::Live::Polite);
            node.set_description("Click a note to lock its links; double-click to look closer; Command-click or Enter opens it. Arrows pan. With a note locked, arrows or Tab step through its neighbours, Space locks on the stepped-to note, Backspace goes back, Escape unlocks. Page Up and Page Down cycle through all displayed notes. Z zooms to the selected note, Shift-Z to its cluster. Plus and minus zoom. 0 or Home fits. Command-F finds a note.");
        });
        if hovered.is_some() {
            // The note card says who it is; no tooltip on top of it.
            ui.ctx().set_cursor_icon(if response.dragged() {
                egui::CursorIcon::Grabbing
            } else {
                egui::CursorIcon::PointingHand
            });
        } else if response.dragged() && self.dragging_background {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
        }
        action
    }
}

/// How long kept nodes glide to new places after the graph changes.
const TRANSITION_SECONDS: f64 = 0.35;
/// Graph labels slice: a click's lock is framed after this long, once a
/// second click can no longer make it a double-click.
const DOUBLE_CLICK_SECONDS: f64 = 0.32;

/// The local graph starts as rings around its note: each note one link
/// distance further out per step from it, spread evenly around the circle
/// in the order they already had, so the layout begins tidy and centred
/// and only settles from there.
fn seed_local(data: &GraphData, anchor: usize, old: &mut HashMap<String, Vec2>, spacing: f32) {
    let n = data.nodes.len();
    let mut next = vec![Vec::new(); n];
    for &(a, b) in &data.edges {
        next[a].push(b);
        next[b].push(a);
    }
    let mut depth = vec![usize::MAX; n];
    depth[anchor] = 0;
    let mut queue = std::collections::VecDeque::from([anchor]);
    while let Some(i) = queue.pop_front() {
        for &j in &next[i] {
            if depth[j] == usize::MAX {
                depth[j] = depth[i] + 1;
                queue.push_back(j);
            }
        }
    }
    let mut rings: std::collections::BTreeMap<usize, Vec<(f32, usize)>> = Default::default();
    for (i, node) in data.nodes.iter().enumerate() {
        if i == anchor {
            continue;
        }
        let angle = old.get(&node.id).filter(|p| p.length() > 0.5).map_or_else(
            || (super::graph_layout::hash(&node.id) % 6283) as f32 / 1000.0,
            |p| p.y.atan2(p.x),
        );
        rings.entry(depth[i].min(4)).or_default().push((angle, i));
    }
    for (ring, mut members) in rings {
        members.sort_by(|a, b| a.0.total_cmp(&b.0));
        let start = members[0].0;
        let count = members.len() as f32;
        for (k, (_, i)) in members.into_iter().enumerate() {
            let angle = start + std::f32::consts::TAU * k as f32 / count;
            let radius = spacing * 0.9 * ring as f32;
            old.insert(data.nodes[i].id.clone(), Vec2::angled(angle) * radius);
        }
    }
    old.insert(data.nodes[anchor].id.clone(), Vec2::ZERO);
}

/// The automatic fit never magnifies past this, so a few notes stay calm.
const MAX_FIT_ZOOM: f32 = 1.2;
/// The fit leaves this much room above the notes (the two header rows) and
/// below them (the note card).
const FIT_ABOVE: f32 = 82.0;
const FIT_BELOW: f32 = 68.0;

/// Graph labels slice: how far `p` is from the segment `a`–`b`.
fn segment_distance(p: Pos2, a: Pos2, b: Pos2) -> f32 {
    let ab = b - a;
    let t = if ab.length_sq() < 1e-6 {
        0.0
    } else {
        ((p - a).dot(ab) / ab.length_sq()).clamp(0.0, 1.0)
    };
    p.distance(a + ab * t)
}

/// Link lines: the edge tone, a little stronger toward the text ink.
fn link_ink() -> Color32 {
    let (a, b) = (edge(), muted());
    let mix = |x: u8, y: u8| ((f32::from(x) * 0.7) + (f32::from(y) * 0.3)).round() as u8;
    Color32::from_rgb(mix(a.r(), b.r()), mix(a.g(), b.g()), mix(a.b(), b.b()))
}

/// Text with a thin halo in the paper colour: the same galley drawn around
/// it first, so it reads over lines without a box.
fn halo_text(shapes: &mut Vec<egui::Shape>, at: Pos2, galley: Arc<egui::Galley>, paper: Color32) {
    // Four diagonal copies: a full enough halo at a quarter of the glyphs
    // eight would cost.
    for (dx, dy) in [(-0.9, -0.9), (0.9, -0.9), (-0.9, 0.9), (0.9, 0.9)] {
        shapes.push(egui::Shape::Text(
            egui::epaint::TextShape::new(at + Vec2::new(dx, dy), galley.clone(), paper)
                .with_override_text_color(paper),
        ));
    }
    let color = galley
        .job
        .sections
        .first()
        .map_or(muted(), |s| s.format.color);
    shapes.push(egui::Shape::galley(at, galley, color));
}

impl GraphCanvas {
    /// The notes labelled always, as node indices. Looked up again only
    /// when the data or the list changes, not on every frame.
    fn always_indices(&mut self) -> Arc<[usize]> {
        let key = nav::hash_of((self.data_key(), &self.always));
        if let Some((k, found)) = &self.always_found {
            if *k == key {
                return found.clone();
            }
        }
        let found: Arc<[usize]> = self
            .always
            .iter()
            .filter_map(|id| self.index_of(id))
            .collect();
        self.always_found = Some((key, found.clone()));
        found
    }
}

/// The find field's placeholder (for the app-level tests).
#[cfg(test)]
pub(super) fn nav_hint() -> &'static str {
    nav::FIND_HINT
}

/// Test hooks for the app-level harness (review shots, hover checks).
#[cfg(test)]
impl GraphCanvas {
    /// Where the displayed node titled `title` is drawn, relative to the
    /// centre of the graph canvas.
    pub(super) fn offset_of(&self, title: &str) -> Option<Vec2> {
        let i = self.data.nodes.iter().position(|n| n.title == title)?;
        // As drawn (Look closer arranges some notes).
        let at = match self
            .nav
            .world
            .as_ref()
            .filter(|w| w.len() == self.data.nodes.len())
        {
            Some(world) => *world.get(i)?,
            None => *self.worker.as_ref()?.frame().positions.get(i)?,
        };
        Some(self.pan + at * self.zoom)
    }
    /// The displayed note with the most links.
    pub(super) fn busiest(&self) -> Option<String> {
        self.data
            .nodes
            .iter()
            .max_by_key(|n| n.degree)
            .map(|n| n.title.clone())
    }
    /// How many links the displayed note titled `title` has.
    pub(super) fn degree_of(&self, title: &str) -> Option<usize> {
        self.data
            .nodes
            .iter()
            .find(|n| n.title == title)
            .map(|n| n.degree)
    }
    /// Whether the layout is still moving.
    pub(super) fn arranging(&self) -> bool {
        self.worker.as_ref().is_some_and(|w| w.frame().running)
    }
    // Graph navigation slice hooks.
    fn title_of(&self, id: &str) -> Option<String> {
        self.index_of(id).map(|i| self.data.nodes[i].title.clone())
    }
    /// The locked note's title.
    pub(super) fn locked(&self) -> Option<String> {
        self.title_of(&self.nav.focus.as_ref()?.centre)
    }
    /// The title of the note the keyboard is on within the lock.
    pub(super) fn lock_cursor(&self) -> Option<String> {
        self.title_of(&self.nav.focus.as_ref()?.cursor)
    }
    /// Titles in the lit neighbourhood (as last drawn).
    pub(super) fn lit_titles(&self) -> Vec<String> {
        self.nav
            .lit
            .as_ref()
            .filter(|_| self.nav.focus.is_some())
            .map(|(_, _, _, lit)| {
                lit.iter()
                    .enumerate()
                    .filter(|(_, d)| **d != u8::MAX)
                    .map(|(i, _)| self.data.nodes[i].title.clone())
                    .collect()
            })
            .unwrap_or_default()
    }
    pub(super) fn camera(&self) -> (Vec2, f32) {
        (self.pan, self.zoom)
    }
    /// The part of the canvas the camera frames.
    pub(super) fn view_rect(&self) -> Rect {
        self.nav.view.0
    }
    /// Whether cluster view is showing, and which clusters are open.
    pub(super) fn clusters_shown(&self) -> bool {
        self.nav
            .overview
            .as_ref()
            .is_some_and(|o| self.cluster_view_on(o))
    }
    pub(super) fn open_clusters(&self) -> Vec<String> {
        let Some(o) = &self.nav.overview else {
            return Vec::new();
        };
        self.nav
            .expanded
            .iter()
            .map(|c| o.clusters.names[*c as usize].clone())
            .collect()
    }
    /// Displayed notes the legend's isolation leaves on the paper.
    pub(super) fn isolated_count(&self) -> usize {
        let Some(o) = &self.nav.overview else {
            return self.data.nodes.len();
        };
        (0..self.data.nodes.len())
            .filter(|&i| {
                self.nav
                    .isolate
                    .is_none_or(|what| self.isolated_in(i, o, what))
            })
            .count()
    }
    /// Notes find fades (they do not match the text typed).
    pub(super) fn find_faded(&self) -> usize {
        self.nav
            .found
            .as_ref()
            .map_or(0, |f| f.matched.iter().filter(|m| !**m).count())
    }
    // Graph labels slice hooks.
    /// Note labels painted last frame: (title, plate, the text shown).
    pub(super) fn painted_labels(&self) -> Vec<(String, Rect, String)> {
        self.label_memory
            .placed
            .iter()
            .filter(|(id, _, _)| (*id as usize) < self.data.nodes.len())
            .map(|(id, r, t)| {
                (
                    self.data.nodes[*id as usize].title.clone(),
                    *r,
                    t.to_string(),
                )
            })
            .collect()
    }
    /// Every label, heading and region name painted last frame.
    pub(super) fn painted_text_rects(&self) -> Vec<(String, Rect)> {
        self.label_memory
            .placed
            .iter()
            .map(|(_, r, t)| (t.to_string(), *r))
            .collect()
    }
    /// Whether the note titled `title` was labelled last frame.
    pub(super) fn label_painted(&self, title: &str) -> bool {
        self.painted_labels().iter().any(|(t, _, _)| t == title)
    }
    /// Whether a hub's neighbours are arranged in folder arcs now.
    pub(super) fn arranged(&self) -> bool {
        self.arcs_view().is_some()
    }
    /// Marks labels keep clear of (last frame), by title.
    pub(super) fn label_marks(&self) -> Vec<(String, Rect)> {
        self.label_memory
            .marks
            .iter()
            .map(|(i, r)| (self.data.nodes[*i as usize].title.clone(), *r))
            .collect()
    }
    /// The note lit as hovered last frame (on the graph or in the list).
    pub(super) fn highlighted(&self) -> Option<String> {
        self.label_memory
            .highlight
            .map(|i| self.data.nodes[i].title.clone())
    }
    /// The path shown, as titles.
    pub(super) fn path_titles(&self) -> Vec<String> {
        self.path_now()
            .map(|p| {
                p.iter()
                    .map(|&i| self.data.nodes[i].title.clone())
                    .collect()
            })
            .unwrap_or_default()
    }
    /// The locked note's links: (incoming, outgoing).
    pub(super) fn lock_links(&self) -> Option<(usize, usize)> {
        self.nav
            .neighbours
            .as_ref()
            .filter(|_| self.nav.focus.is_some())
            .map(|nb| (nb.incoming.len(), nb.outgoing.len()))
    }
    /// The label text size and label density settings.
    pub(super) fn label_controls(&self) -> (f32, f32) {
        (self.label_size, self.label_density)
    }
    /// The colour a node is drawn in at full strength.
    pub(super) fn full_color(&self, title: &str) -> Option<Color32> {
        let i = self.data.nodes.iter().position(|n| n.title == title)?;
        let o = self.nav.overview.as_ref()?;
        Some(nav::slot_color(*o.slots.get(i)?))
    }
}

#[cfg(test)]
#[path = "desktop_graph_tests.rs"]
mod interaction_tests;

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn published_layout_remains_immutable_while_the_worker_pins_a_node() {
        let snapshot = Snapshot::new(vec![
            crate::graph::Note::new("a".into(), "A.md".into(), "[[B]]".into()),
            crate::graph::Note::new("b".into(), "B.md".into(), "Second note".into()),
        ]);
        let worker = Worker::new(
            Arc::new(GraphData::project(&snapshot, &Projection::default())),
            HashMap::new(),
            Forces::default(),
            None,
            vec![graph_layout::NO_CLUSTER; 2],
            egui::Context::default(),
        );
        let published = worker.frame();
        let before = published.positions.to_vec();
        let target = Vec2::new(801.0, -432.0);
        worker.send(Command::Pin(0, Some(target)));
        let deadline = std::time::Instant::now() + Duration::from_secs(3);
        loop {
            if worker.frame().positions[0] == target {
                break;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "worker publishes the pin"
            );
            std::thread::sleep(Duration::from_millis(1));
        }
        assert_eq!(&*published.positions, before.as_slice());
    }

    #[test]
    fn cursor_zoom_preserves_the_world_point_under_the_pointer() {
        let mut graph = GraphCanvas::default();
        graph.pan = Vec2::new(12.0, -30.0);
        graph.zoom = 0.8;
        let rect = Rect::from_min_size(Pos2::new(20.0, 40.0), Vec2::new(800.0, 600.0));
        let pointer = Pos2::new(310.0, 290.0);
        let world = (pointer - rect.center() - graph.pan) / graph.zoom;
        graph.zoom_at(pointer, rect, 1.7);
        let after = (pointer - rect.center() - graph.pan) / graph.zoom;
        assert!((world - after).length() < 0.001);
        assert!(!graph.auto_fit);
    }
}
