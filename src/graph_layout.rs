//! Original native graph projection and force layout. Source relationships are
//! explicit resolved note links; visual forces never create semantic edges.
use crate::Snapshot;
use eframe::egui::Vec2;
use std::collections::{BTreeSet, HashMap, VecDeque};

/// What a graph node stands for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum NodeKind {
    #[default]
    Note,
    /// A notebook file linked from a note (a picture, a PDF).
    File,
    /// A link target with no note yet.
    Ghost,
    /// Panes slice: a tag, linked to the notes that carry it.
    Tag,
}
#[derive(Clone, Debug, Default)]
pub struct Node {
    pub id: String,
    pub title: String,
    pub path: String,
    pub degree: usize,
    pub kind: NodeKind,
    /// The note's position in the snapshot (notes only).
    pub note: Option<usize>,
}
/// Attachment and ghost nodes shown at most; more are counted, not drawn.
pub const MAX_EXTRA_NODES: usize = 5_000;
#[derive(Clone, Default)]
pub struct GraphData {
    pub nodes: Vec<Node>,
    pub edges: Vec<(usize, usize)>,
    pub total_notes: usize,
    /// Links to no single note (missing, ambiguous, invalid), files excepted.
    pub unresolved: usize,
    /// Displayed nodes of each kind.
    pub notes: usize,
    pub files: usize,
    pub ghosts: usize,
    /// Panes slice: tag nodes shown.
    pub tags: usize,
    /// Attachment and ghost nodes left out beyond `MAX_EXTRA_NODES`.
    pub omitted: usize,
}
/// What the graph shows.
#[derive(Clone, Copy, Default)]
pub struct Projection<'a> {
    /// A note and a link depth: only notes that near it.
    pub local: Option<(&'a str, usize)>,
    /// Notes the search filter keeps, by snapshot position; None keeps all.
    pub keep: Option<&'a [bool]>,
    pub hide_orphans: bool,
    /// Files linked from displayed notes, as their own nodes.
    pub attachments: bool,
    /// Missing link targets of displayed notes, as ghost nodes.
    pub unresolved: bool,
    // Panes slice: the local graph's link directions, and tags as nodes.
    /// The local graph does not follow links into a note.
    pub skip_incoming: bool,
    /// The local graph does not follow links out of a note.
    pub skip_outgoing: bool,
    /// The local graph leaves out links between its note's neighbours.
    pub skip_neighbor_links: bool,
    /// Each note's tags (by snapshot position), shown as tag nodes.
    pub tags: Option<&'a [Vec<String>]>,
}
impl GraphData {
    pub fn project(s: &Snapshot, p: &Projection) -> Self {
        let lookup: HashMap<_, _> = s
            .notes
            .iter()
            .enumerate()
            .map(|(i, n)| (n.id.as_str(), i))
            .collect();
        let mut edges = BTreeSet::new();
        let mut adjacency = vec![Vec::new(); s.notes.len()];
        // Panes slice: which way each link goes, for the local graph.
        let mut outgoing = vec![Vec::new(); s.notes.len()];
        let mut incoming = vec![Vec::new(); s.notes.len()];
        let mut unresolved = 0;
        // (note position, node id, title, path, kind) for attachments and ghosts.
        let mut extra = Vec::new();
        for c in &s.connections {
            if c.resolution != "resolved" {
                if c.target_file.is_some() {
                    continue;
                }
                unresolved += 1;
                let target = c.target_text.split('#').next().unwrap_or("").trim();
                if p.unresolved && c.resolution == "missing" && !target.is_empty() {
                    if let Some(&a) = lookup.get(c.source_id.as_str()) {
                        let title = target.strip_suffix(".md").unwrap_or(target);
                        extra.push((
                            a,
                            format!("ghost:{}", crate::graph::key(target)),
                            title.to_owned(),
                            String::new(),
                            NodeKind::Ghost,
                        ));
                    }
                }
                continue;
            }
            if let (Some(&a), Some(&b)) = (
                lookup.get(c.source_id.as_str()),
                c.target_id.as_deref().and_then(|id| lookup.get(id)),
            ) {
                if a != b && edges.insert((a, b)) {
                    adjacency[a].push(b);
                    adjacency[b].push(a);
                    outgoing[a].push(b);
                    incoming[b].push(a);
                }
            }
        }
        if p.attachments {
            for f in &s.file_links {
                if let Some(&a) = lookup.get(f.source_id.as_str()) {
                    let name = f.path.rsplit('/').next().unwrap_or(&f.path);
                    extra.push((
                        a,
                        format!("file:{}", f.path),
                        name.to_owned(),
                        f.path.clone(),
                        NodeKind::File,
                    ));
                }
            }
        }
        // Panes slice: tags of every note as extra nodes (kept for shown notes).
        if let Some(tags) = p.tags {
            for (a, list) in tags.iter().enumerate().take(s.notes.len()) {
                for tag in list {
                    extra.push((
                        a,
                        format!("tag:{}", tag.to_lowercase()),
                        format!("#{tag}"),
                        String::new(),
                        NodeKind::Tag,
                    ));
                }
            }
        }
        let mut linked: Vec<bool> = adjacency.iter().map(|a| !a.is_empty()).collect();
        for (a, ..) in &extra {
            linked[*a] = true;
        }
        let mut included = vec![p.local.is_none(); s.notes.len()];
        if let Some((id, depth)) = p.local {
            if let Some(&start) = lookup.get(id) {
                included[start] = true;
                let mut queue = VecDeque::from([(start, 0)]);
                while let Some((i, d)) = queue.pop_front() {
                    if d >= depth {
                        continue;
                    }
                    // Panes slice: only the link directions asked for.
                    let ways = (!p.skip_outgoing)
                        .then_some(&outgoing[i])
                        .into_iter()
                        .chain((!p.skip_incoming).then_some(&incoming[i]));
                    for &j in ways.flatten() {
                        if !included[j] {
                            included[j] = true;
                            queue.push_back((j, d + 1));
                        }
                    }
                }
            }
        }
        let mut result = Self {
            total_notes: s.notes.len(),
            unresolved,
            ..Default::default()
        };
        let mut remap = vec![None; s.notes.len()];
        for (i, n) in s.notes.iter().enumerate() {
            if !included[i]
                || (p.hide_orphans && !linked[i])
                || p.keep
                    .is_some_and(|keep| !keep.get(i).copied().unwrap_or(false))
            {
                continue;
            }
            remap[i] = Some(result.nodes.len());
            result.nodes.push(Node {
                id: n.id.clone(),
                title: n.title.clone(),
                path: n.path.clone(),
                degree: 0,
                kind: NodeKind::Note,
                note: Some(i),
            });
        }
        result.notes = result.nodes.len();
        // Panes slice: the local graph may leave out links between neighbours.
        let centre = p
            .local
            .filter(|_| p.skip_neighbor_links)
            .and_then(|(id, _)| lookup.get(id).copied());
        for (a, b) in edges {
            if centre.is_some_and(|c| a != c && b != c) {
                continue;
            }
            if let (Some(a), Some(b)) = (remap[a], remap[b]) {
                result.edges.push((a, b));
            }
        }
        // Attachments and ghosts of displayed notes, in a stable order (files,
        // then ghosts, each by name), each linked from every note naming it.
        let mut wanted = std::collections::BTreeMap::new();
        let mut pairs = BTreeSet::new();
        for (a, id, title, path, kind) in extra {
            let Some(a) = remap[a] else {
                continue;
            };
            pairs.insert((a, id.clone()));
            wanted.entry(id).or_insert((title, path, kind));
        }
        let mut placed = HashMap::new();
        for (id, (title, path, kind)) in wanted {
            if placed.len() >= MAX_EXTRA_NODES {
                result.omitted += 1;
                continue;
            }
            placed.insert(id.clone(), result.nodes.len());
            match kind {
                NodeKind::File => result.files += 1,
                NodeKind::Tag => result.tags += 1,
                _ => result.ghosts += 1,
            }
            result.nodes.push(Node {
                id,
                title,
                path,
                degree: 0,
                kind,
                note: None,
            });
        }
        for (a, id) in pairs {
            if let Some(&b) = placed.get(&id) {
                result.edges.push((a, b));
            }
        }
        for &(a, b) in &result.edges {
            result.nodes[a].degree += 1;
            result.nodes[b].degree += 1;
        }
        result
    }
}

pub fn hash(text: &str) -> u64 {
    text.bytes().fold(0xcbf29ce484222325, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(0x100000001b3)
    })
}
fn direction(seed: usize) -> Vec2 {
    let angle = seed as f32 * 2.399_963;
    Vec2::new(angle.cos(), angle.sin())
}

/// The layout's forces, as the controls set them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Forces {
    /// Link distance: the rest length of a link, in points at zoom 1.
    pub spacing: f32,
    /// Repel force between every pair of notes (Barnes–Hut).
    pub repulsion: f32,
    /// Center force, 0–1: how strongly everything is pulled to the middle,
    /// which keeps separate groups and unlinked notes close.
    pub center: f32,
    /// Link force, 0–1: how firmly links hold their distance.
    pub link: f32,
    /// Graph navigation slice: folder pull, 0–1. Notes are drawn toward the
    /// middle of their cluster (top-level folder or group), clusters keep a
    /// gap between them, and links across clusters pull less.
    pub cluster: f32,
}
impl Default for Forces {
    fn default() -> Self {
        Self {
            spacing: 135.0,
            repulsion: 1.0,
            center: crate::graph_preferences::DEFAULT_CENTER_FORCE,
            link: crate::graph_preferences::DEFAULT_LINK_FORCE,
            cluster: crate::graph_preferences::DEFAULT_CLUSTER_FORCE,
        }
    }
}

/// Below this the layout counts as settled and stops.
const ALPHA_MIN: f32 = 0.002;
/// Share of the way alpha moves to its target each step (about 200 steps
/// from a cold start to settled).
const ALPHA_DECAY: f32 = 0.03;
/// Velocity kept from one step to the next (the rest is friction).
const VELOCITY_KEEP: f32 = 0.6;
/// Fastest a node moves in one step, in points at zoom 1.
const MAX_SPEED: f32 = 80.0;
/// Alpha a changed graph or new forces restart from (positions are kept).
pub const WARM_ALPHA: f32 = 0.3;
/// Steps after which a layout stops even if it has not settled.
const MAX_STEPS: usize = 1_200;

/// A node's mark radius at zoom 1 (before the display's node size), shared
/// with drawing so collision keeps marks apart.
#[cfg(test)]
pub fn mark_radius(degree: usize, size_by_links: bool) -> f32 {
    mark_radius_scaled(degree, 1.0, size_by_links)
}
/// Graph navigation slice: the mark radius with link counts first scaled by
/// `scale` (see `size_scale`), so in a densely linked notebook only the real
/// hubs are drawn large.
pub fn mark_radius_scaled(degree: usize, scale: f32, size_by_links: bool) -> f32 {
    if size_by_links {
        (5.5 + (degree as f32 * scale).sqrt() * 2.4).min(24.0)
    } else {
        7.5
    }
}
/// How much to scale link counts before sizing marks: 1 for sparsely linked
/// graphs (unchanged), less when a typical note has many links, so that a
/// typical note stays small and the hubs stand out. Uses the upper quartile.
pub fn size_scale(data: &GraphData) -> f32 {
    let mut degrees: Vec<usize> = data.nodes.iter().map(|n| n.degree).collect();
    if degrees.len() < 8 {
        return 1.0;
    }
    let at = degrees.len() * 3 / 4;
    let (_, quartile, _) = degrees.select_nth_unstable(at);
    (6.0 / (*quartile).max(1) as f32).min(1.0)
}

/// A force-directed layout: repulsion between all notes (Barnes–Hut), link
/// springs with a rest length, a pull to the middle, and collision so marks
/// never overlap. Alpha cools each step; the layout stops once settled and
/// restarts warm (from the current positions) when the graph or the forces
/// change or a note is dragged. Forces never add or remove links.
///
/// Graph navigation slice: dense graphs. Notes are pulled toward the middle
/// of their cluster (a top-level folder or a group) and clusters are kept
/// apart with a gap; links across clusters and links to hubs pull less and
/// rest longer, and links between well-linked notes rest a little longer,
/// so a few hubs cannot fold the whole notebook into one ball. Repulsion
/// grows with how densely the graph is linked. All of it is deterministic.
pub struct Simulation {
    pub positions: Vec<Vec2>,
    velocities: Vec<Vec2>,
    /// Notes held in place: one being dragged, or the local graph's centre.
    pinned: HashMap<usize, Vec2>,
    /// The local graph's note, kept at the middle unless dragged.
    anchor: Option<usize>,
    edges: Vec<(usize, usize)>,
    /// Links per note (for spring strength and bias).
    links: Vec<f32>,
    radii: Vec<f32>,
    /// Graph navigation slice: each node's cluster (`NO_CLUSTER`: none).
    cluster: Vec<u16>,
    clusters: usize,
    /// Per link: rest length (as a share of the link distance) and strength
    /// (as a share of the link force), from link counts and hubs.
    rest: Vec<f32>,
    strength: Vec<f32>,
    /// Repulsion multiplier for how densely the graph is linked.
    density: f32,
    pub alpha: f32,
    alpha_target: f32,
    pub steps: usize,
    pub forces: Forces,
}
/// A node in no cluster (no folder pull).
pub const NO_CLUSTER: u16 = u16::MAX;
/// Hubs for the layout: nodes in this top share of link counts.
const LAYOUT_HUB_SHARE: f32 = 0.03;
impl Simulation {
    /// Start from `old` positions by node id; new nodes start beside a
    /// placed neighbour, or on a compact spiral. A mostly known layout
    /// starts warm instead of from scratch.
    #[cfg(test)]
    pub fn new(data: &GraphData, old: &HashMap<String, Vec2>, forces: Forces) -> Self {
        Self::with_anchor(data, old, forces, None)
    }
    pub fn with_anchor(
        data: &GraphData,
        old: &HashMap<String, Vec2>,
        forces: Forces,
        anchor: Option<usize>,
    ) -> Self {
        let n = data.nodes.len();
        let mut positions: Vec<Option<Vec2>> = data
            .nodes
            .iter()
            .map(|node| old.get(&node.id).copied())
            .collect();
        let known = positions.iter().filter(|p| p.is_some()).count();
        let mut neighbours = vec![Vec::new(); n];
        for &(a, b) in &data.edges {
            neighbours[a].push(b);
            neighbours[b].push(a);
        }
        // Beside a placed neighbour (two passes reach a little further).
        for _ in 0..2 {
            for i in 0..n {
                if positions[i].is_some() {
                    continue;
                }
                if let Some(at) = neighbours[i].iter().find_map(|&j| positions[j]) {
                    let seed = hash(&data.nodes[i].id) as usize;
                    positions[i] = Some(at + direction(seed) * forces.spacing * 0.5);
                }
            }
        }
        // The rest on a phyllotaxis spiral around the known layout's middle.
        let middle = if known > 0 {
            positions.iter().flatten().fold(Vec2::ZERO, |a, p| a + *p) / known as f32
        } else {
            Vec2::ZERO
        };
        let step = forces.spacing * 0.45;
        let mut k = 0;
        let positions: Vec<Vec2> = positions
            .into_iter()
            .map(|p| {
                p.unwrap_or_else(|| {
                    k += 1;
                    let radius = step * (k as f32 + 0.5).sqrt();
                    middle + direction(k) * radius
                })
            })
            .collect();
        let mut pinned = HashMap::new();
        if let Some(a) = anchor.filter(|a| *a < n) {
            pinned.insert(a, Vec2::ZERO);
        }
        let scale = size_scale(data);
        let links: Vec<f32> = neighbours.iter().map(|l| l.len().max(1) as f32).collect();
        // Layout hubs: the top few percent by links, with real reach.
        let mut sorted: Vec<usize> = neighbours.iter().map(Vec::len).collect();
        sorted.sort_unstable_by(|a, b| b.cmp(a));
        let hub_at = sorted
            .get(((n as f32 * LAYOUT_HUB_SHARE).ceil() as usize).saturating_sub(1))
            .copied()
            .unwrap_or(usize::MAX)
            .max(12);
        let hub = |i: usize| neighbours[i].len() >= hub_at;
        let mut rest = Vec::with_capacity(data.edges.len());
        let mut strength = Vec::with_capacity(data.edges.len());
        for &(a, b) in &data.edges {
            let busy = links[a].min(links[b]);
            // Well-linked pairs rest a little longer; links to hubs longer
            // still, and they pull far less.
            let mut r = 1.0 + 0.12 * busy.ln_1p().max(0.0) - 0.12 * 2f32.ln_1p();
            let mut s = 1.0;
            if hub(a) || hub(b) {
                r *= 1.35;
                s *= 0.35;
            }
            rest.push(r.clamp(0.9, 2.0));
            strength.push(s);
        }
        // Denser graphs push harder, so springs do not win everywhere.
        let mean_links = if n > 0 {
            2.0 * data.edges.len() as f32 / n as f32
        } else {
            0.0
        };
        let density = (mean_links / 4.0).max(1.0).sqrt().min(3.0);
        Self {
            radii: data
                .nodes
                .iter()
                .map(|node| mark_radius_scaled(node.degree, scale, true) + 6.0)
                .collect(),
            links,
            positions,
            velocities: vec![Vec2::ZERO; n],
            pinned,
            anchor: anchor.filter(|a| *a < n),
            edges: data.edges.clone(),
            cluster: vec![NO_CLUSTER; n],
            clusters: 0,
            rest,
            strength,
            density,
            alpha: if n > 0 && known * 2 > n {
                WARM_ALPHA
            } else {
                1.0
            },
            alpha_target: 0.0,
            steps: 0,
            forces,
        }
    }
    /// Graph navigation slice: each node's cluster (`NO_CLUSTER` for none).
    /// A changed assignment warms the layout so clusters can gather.
    pub fn set_clusters(&mut self, cluster: Vec<u16>) {
        if cluster.len() != self.positions.len() || cluster == self.cluster {
            return;
        }
        self.clusters = cluster
            .iter()
            .filter(|c| **c != NO_CLUSTER)
            .map(|c| *c as usize + 1)
            .max()
            .unwrap_or(0);
        self.cluster = cluster;
        if self.steps > 0 || self.alpha < 1.0 {
            self.reheat();
        }
    }
    pub fn reheat(&mut self) {
        self.alpha = self.alpha.max(WARM_ALPHA);
        self.steps = 0;
    }
    /// A note is being dragged: the layout stays warm around it.
    pub fn dragging(&self) -> bool {
        self.alpha_target > 0.0
    }
    pub fn running(&self) -> bool {
        !self.positions.is_empty()
            && self.steps < MAX_STEPS
            && (self.alpha >= ALPHA_MIN || self.alpha_target > 0.0)
    }
    /// Hold a note at `point` while it is dragged; `None` lets it go back
    /// to the forces (the local graph's centre returns to the middle).
    pub fn pin(&mut self, index: usize, point: Option<Vec2>) {
        if index >= self.positions.len() {
            return;
        }
        match point {
            Some(p) if p.is_finite() => {
                self.pinned.insert(index, p);
                self.positions[index] = p;
                self.velocities[index] = Vec2::ZERO;
                self.alpha_target = WARM_ALPHA;
            }
            _ => {
                if self.anchor == Some(index) {
                    self.pinned.insert(index, Vec2::ZERO);
                } else {
                    self.pinned.remove(&index);
                }
                self.alpha_target = 0.0;
            }
        }
        self.alpha = self.alpha.max(WARM_ALPHA);
        self.steps = 0;
    }
    pub fn step(&mut self) {
        if !self.running() {
            return;
        }
        self.alpha += (self.alpha_target - self.alpha) * ALPHA_DECAY;
        let alpha = self.alpha;
        let spacing = self.forces.spacing.max(1.0);
        // Repulsion: v += Σ k·d/|d|² over all notes, aggregated by the tree.
        let repel = 0.03 * spacing * spacing * self.forces.repulsion * self.density;
        // Pull to the middle, proportional to distance.
        let gravity = 0.004 + 0.15 * self.forces.center.clamp(0.0, 1.0);
        let tree = Tree::new(&self.positions);
        for (i, p) in self.positions.iter().enumerate() {
            self.velocities[i] += (tree.force(i, *p) * repel - *p * gravity) * alpha;
        }
        let pull = self.forces.cluster.clamp(0.0, 1.0);
        if pull > 0.0 && self.clusters > 1 {
            self.gather(pull, alpha, spacing);
        }
        // Link springs toward the link distance, split by how linked each end
        // is; links across clusters pull less while the folder pull is on.
        let strength = self.forces.link.clamp(0.0, 1.0);
        let across = 1.0 - 0.8 * pull;
        for (e, &(a, b)) in self.edges.iter().enumerate() {
            let delta =
                (self.positions[b] + self.velocities[b]) - (self.positions[a] + self.velocities[a]);
            let length = delta.length().max(0.5);
            let mut k = strength * self.strength[e] / self.links[a].min(self.links[b]);
            if self.cluster[a] != self.cluster[b] && self.clusters > 1 {
                k *= across;
            }
            let rest = spacing * self.rest[e];
            let shift = delta * ((length - rest) / length * alpha * k);
            let bias = self.links[a] / (self.links[a] + self.links[b]);
            self.velocities[b] -= shift * bias;
            self.velocities[a] += shift * (1.0 - bias);
        }
        for (i, v) in self.velocities.iter_mut().enumerate() {
            if self.pinned.contains_key(&i) {
                *v = Vec2::ZERO;
                continue;
            }
            *v *= VELOCITY_KEEP;
            let speed = v.length();
            if speed > MAX_SPEED {
                *v *= MAX_SPEED / speed;
            }
            self.positions[i] += *v;
        }
        self.collide();
        for (&i, p) in &self.pinned {
            self.positions[i] = *p;
        }
        self.steps += 1;
    }
    /// Folder pull: each note toward its cluster's middle, and clusters that
    /// crowd each other pushed apart as wholes until a gap shows. Linear in
    /// the notes plus the square of the (bounded) cluster count.
    fn gather(&mut self, pull: f32, alpha: f32, spacing: f32) {
        let k = self.clusters;
        let mut sum = vec![Vec2::ZERO; k];
        let mut count = vec![0usize; k];
        for (i, p) in self.positions.iter().enumerate() {
            let c = self.cluster[i];
            if c != NO_CLUSTER {
                sum[c as usize] += *p;
                count[c as usize] += 1;
            }
        }
        let centre: Vec<Vec2> = sum
            .iter()
            .zip(&count)
            .map(|(s, c)| if *c > 0 { *s / *c as f32 } else { Vec2::ZERO })
            .collect();
        // Each cluster's spread: the root mean square distance to its middle.
        let mut spread = vec![0.0f32; k];
        for (i, p) in self.positions.iter().enumerate() {
            let c = self.cluster[i];
            if c != NO_CLUSTER {
                spread[c as usize] += (*p - centre[c as usize]).length_sq();
            }
        }
        for (s, c) in spread.iter_mut().zip(&count) {
            *s = if *c > 0 { (*s / *c as f32).sqrt() } else { 0.0 };
        }
        // Push crowding clusters apart: their reach (1.5 spreads) plus a gap.
        let gap = spacing * 0.9;
        let mut offset = vec![Vec2::ZERO; k];
        for a in 0..k {
            if count[a] == 0 {
                continue;
            }
            for b in a + 1..k {
                if count[b] == 0 {
                    continue;
                }
                let mut d = centre[a] - centre[b];
                let distance = d.length();
                // Tiny clusters keep a smaller gap, so they are not flung far.
                let small = (count[a].min(count[b]) as f32).sqrt().clamp(1.0, 3.0) / 3.0;
                let want = 1.5 * (spread[a] + spread[b]) + gap * small;
                if distance >= want {
                    continue;
                }
                if distance < 0.01 {
                    d = direction(a * 31 + b + 1);
                }
                let push = d.normalized() * (want - distance) * 0.12 * pull * alpha;
                let (ma, mb) = (count[a] as f32, count[b] as f32);
                offset[a] += push * (mb / (ma + mb));
                offset[b] -= push * (ma / (ma + mb));
            }
        }
        let cohesion = 0.1 * pull;
        for (i, p) in self.positions.iter().enumerate() {
            let c = self.cluster[i];
            if c == NO_CLUSTER {
                continue;
            }
            let c = c as usize;
            self.velocities[i] += (centre[c] - *p) * cohesion * alpha + offset[c];
        }
    }
    /// Push overlapping marks apart, using a grid of cells as wide as the
    /// largest mark so each note checks only its neighbourhood.
    fn collide(&mut self) {
        let n = self.positions.len();
        if n < 2 {
            return;
        }
        let cell = self.radii.iter().copied().fold(1.0, f32::max) * 2.0;
        let key = |p: Vec2| ((p.x / cell).floor() as i64, (p.y / cell).floor() as i64);
        let mut grid: HashMap<(i64, i64), Vec<usize>> = HashMap::with_capacity(n);
        for (i, p) in self.positions.iter().enumerate() {
            grid.entry(key(*p)).or_default().push(i);
        }
        let mut shifts = vec![Vec2::ZERO; n];
        for i in 0..n {
            let p = self.positions[i];
            let (cx, cy) = key(p);
            for dx in -1..=1 {
                for dy in -1..=1 {
                    let Some(others) = grid.get(&(cx + dx, cy + dy)) else {
                        continue;
                    };
                    for &j in others {
                        if j <= i {
                            continue;
                        }
                        let mut delta = self.positions[j] - p;
                        let reach = self.radii[i] + self.radii[j];
                        let distance = delta.length();
                        if distance >= reach {
                            continue;
                        }
                        if distance < 0.01 {
                            delta = direction(i + j + 1) * 0.01;
                        }
                        let push = delta.normalized() * (reach - distance.max(0.01)) * 0.35;
                        shifts[i] -= push;
                        shifts[j] += push;
                    }
                }
            }
        }
        for (i, shift) in shifts.into_iter().enumerate() {
            if !self.pinned.contains_key(&i) {
                self.positions[i] += shift;
            }
        }
    }
}

// Barnes–Hut aggregation makes repulsion practical beyond tiny local diagrams.
// Partition indices in place; tree construction does not allocate a vector per cell.
struct Cell {
    center: Vec2,
    half: f32,
    mean: Vec2,
    mass: usize,
    body: Option<usize>,
    children: [usize; 4],
}
struct Tree {
    cells: Vec<Cell>,
}
const EMPTY: usize = usize::MAX;
fn partition(ids: &mut [usize], test: impl Fn(usize) -> bool) -> usize {
    let mut at = 0;
    for i in 0..ids.len() {
        if test(ids[i]) {
            ids.swap(at, i);
            at += 1;
        }
    }
    at
}
impl Tree {
    fn new(points: &[Vec2]) -> Self {
        let mut tree = Self {
            cells: Vec::with_capacity(points.len() * 2 + 1),
        };
        if points.is_empty() {
            return tree;
        }
        let min = points
            .iter()
            .fold(Vec2::splat(f32::INFINITY), |a, p| a.min(*p));
        let max = points
            .iter()
            .fold(Vec2::splat(f32::NEG_INFINITY), |a, p| a.max(*p));
        let mut ids: Vec<_> = (0..points.len()).collect();
        tree.build(
            &mut ids,
            points,
            (min + max) * 0.5,
            ((max - min).max_elem() * 0.5).max(1.0) + 0.01,
            0,
        );
        tree
    }
    fn build(
        &mut self,
        ids: &mut [usize],
        points: &[Vec2],
        center: Vec2,
        half: f32,
        depth: usize,
    ) -> usize {
        if ids.is_empty() {
            return EMPTY;
        }
        let at = self.cells.len();
        let mean = ids
            .iter()
            .map(|i| points[*i])
            .fold(Vec2::ZERO, |a, p| a + p)
            / ids.len() as f32;
        self.cells.push(Cell {
            center,
            half,
            mean,
            mass: ids.len(),
            body: (ids.len() == 1).then_some(ids[0]),
            children: [EMPTY; 4],
        });
        if ids.len() <= 1 || depth >= 24 || half < 0.02 {
            return at;
        }
        let middle = partition(ids, |i| points[i].x < center.x);
        let (left, right) = ids.split_at_mut(middle);
        let ly = partition(left, |i| points[i].y < center.y);
        let ry = partition(right, |i| points[i].y < center.y);
        let (lt, lb) = left.split_at_mut(ly);
        let (rt, rb) = right.split_at_mut(ry);
        for (k, part) in [lt, lb, rt, rb].into_iter().enumerate() {
            let offset = Vec2::new(
                if k < 2 { -1.0 } else { 1.0 },
                if k % 2 == 0 { -1.0 } else { 1.0 },
            ) * half
                * 0.5;
            self.cells[at].children[k] =
                self.build(part, points, center + offset, half * 0.5, depth + 1);
        }
        at
    }
    fn force(&self, index: usize, point: Vec2) -> Vec2 {
        if self.cells.is_empty() {
            return Vec2::ZERO;
        }
        let mut total = Vec2::ZERO;
        let mut stack = vec![0];
        while let Some(at) = stack.pop() {
            let c = &self.cells[at];
            if c.body == Some(index) {
                continue;
            }
            let inside = (point - c.center).abs().max_elem() <= c.half;
            let mut delta = point - c.mean;
            let d2 = delta.length_sq();
            let leaf = c.children.iter().all(|i| *i == EMPTY);
            if leaf || (!inside && 4.0 * c.half * c.half < d2 * 0.64) {
                let mass = c.mass - usize::from(inside && c.body.is_none());
                if d2 < 0.01 {
                    delta = direction(index + 1);
                }
                total += delta / delta.length_sq().max(64.0) * mass as f32;
            } else {
                stack.extend(c.children.iter().copied().filter(|i| *i != EMPTY));
            }
        }
        total
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::graph::Note;

    #[test]
    fn local_projection_keeps_only_observed_links_and_honors_depth_filter() {
        let s = Snapshot::new(vec![
            Note::new("a".into(), "Work/A.md".into(), "[[B]] [[Missing]]".into()),
            Note::new("b".into(), "Work/B.md".into(), "[[C]]".into()),
            Note::new("c".into(), "Home/C.md".into(), "Third".into()),
            Note::new("d".into(), "Home/D.md".into(), "Isolated".into()),
        ]);
        let local = |depth| Projection {
            local: Some(("a", depth)),
            ..Projection::default()
        };
        let one = GraphData::project(&s, &local(1));
        assert_eq!(one.nodes.len(), 2);
        assert_eq!(one.edges.len(), 1);
        assert_eq!(one.unresolved, 1);
        let two = GraphData::project(&s, &local(2));
        assert_eq!(two.nodes.len(), 3);
        assert_eq!(two.edges.len(), 2);
        // The search filter keeps notes by snapshot position (paths sort
        // Home/C, Home/D, Work/A, Work/B).
        let keep = [true, true, false, false];
        let filtered = GraphData::project(
            &s,
            &Projection {
                keep: Some(&keep),
                ..Projection::default()
            },
        );
        assert_eq!(filtered.nodes.len(), 2);
        assert!(filtered.edges.is_empty());
        let connected = GraphData::project(
            &s,
            &Projection {
                hide_orphans: true,
                ..Projection::default()
            },
        );
        assert_eq!(connected.nodes.len(), 3);
    }

    #[test]
    fn attachments_and_unresolved_links_become_their_own_nodes_on_request() {
        use NodeKind::{File, Ghost, Note as Page};
        let notes = vec![
            Note::new(
                "a".into(),
                "A.md".into(),
                "# A\n\n![[photo.png]] [[Plan.pdf]] [[Idea]] [[B]]".into(),
            ),
            Note::new(
                "b".into(),
                "B.md".into(),
                "# B\n\n[[Idea#Part]] ![](photo.png)".into(),
            ),
            Note::new(
                "c".into(),
                "C.md".into(),
                "# C\n\nOnly a [[ghost.md]].".into(),
            ),
        ];
        let s = Snapshot::with_files(notes, vec!["photo.png".into(), "docs/Plan.pdf".into()]);
        let plain = GraphData::project(&s, &Projection::default());
        assert_eq!((plain.notes, plain.files, plain.ghosts), (3, 0, 0));
        assert_eq!(plain.unresolved, 3, "links to files are not unresolved");
        let hidden = GraphData::project(
            &s,
            &Projection {
                hide_orphans: true,
                ..Projection::default()
            },
        );
        assert_eq!(hidden.notes, 2, "C links to no note");
        let all = GraphData::project(
            &s,
            &Projection {
                attachments: true,
                unresolved: true,
                ..Projection::default()
            },
        );
        let kinds: Vec<_> = all
            .nodes
            .iter()
            .map(|n| (n.title.as_str(), n.kind))
            .collect();
        assert_eq!(
            kinds,
            vec![
                ("A", Page),
                ("B", Page),
                ("C", Page),
                ("Plan.pdf", File),
                ("photo.png", File),
                ("ghost", Ghost),
                ("Idea", Ghost),
            ]
        );
        assert_eq!((all.notes, all.files, all.ghosts), (3, 2, 2));
        assert_eq!(all.nodes[3].path, "docs/Plan.pdf");
        assert_eq!(
            all.edges,
            vec![(0, 1), (0, 3), (0, 4), (0, 6), (1, 4), (1, 6), (2, 5)],
            "one node per file or missing name, linked from every note naming it"
        );
        assert_eq!((all.nodes[4].degree, all.nodes[6].degree), (2, 2));
        // Shown unresolved links keep C from counting as unlinked.
        let shown = GraphData::project(
            &s,
            &Projection {
                hide_orphans: true,
                unresolved: true,
                ..Projection::default()
            },
        );
        assert_eq!(shown.notes, 3);
        // The search filter applies to notes; attachments follow their notes.
        let keep = [false, true, false];
        let filtered = GraphData::project(
            &s,
            &Projection {
                keep: Some(&keep),
                attachments: true,
                unresolved: true,
                ..Projection::default()
            },
        );
        let titles: Vec<_> = filtered.nodes.iter().map(|n| n.title.as_str()).collect();
        assert_eq!(titles, vec!["B", "photo.png", "Idea"]);
        assert_eq!(filtered.edges, vec![(0, 1), (0, 2)]);
    }

    #[test]
    fn local_directions_neighbour_links_and_tag_nodes() {
        let s = Snapshot::new(vec![
            Note::new("a".into(), "A.md".into(), "[[B]] #idea".into()),
            Note::new("b".into(), "B.md".into(), "[[C]] #idea #work".into()),
            Note::new("c".into(), "C.md".into(), "[[A]]".into()),
            Note::new("d".into(), "D.md".into(), "[[B]]".into()),
        ]);
        let titles =
            |g: &GraphData| -> Vec<String> { g.nodes.iter().map(|n| n.title.clone()).collect() };
        let local = Projection {
            local: Some(("b", 1)),
            ..Projection::default()
        };
        // Both ways: A and D link in, C is linked out.
        assert_eq!(
            titles(&GraphData::project(&s, &local)),
            ["A", "B", "C", "D"]
        );
        let out = GraphData::project(
            &s,
            &Projection {
                skip_incoming: true,
                ..local
            },
        );
        assert_eq!(titles(&out), ["B", "C"]);
        let into = GraphData::project(
            &s,
            &Projection {
                skip_outgoing: true,
                ..local
            },
        );
        assert_eq!(titles(&into), ["A", "B", "D"]);
        // C links to A: a link between neighbours, left out on request.
        let all = GraphData::project(&s, &local);
        assert_eq!(all.edges.len(), 4);
        let centred = GraphData::project(
            &s,
            &Projection {
                skip_neighbor_links: true,
                ..local
            },
        );
        assert_eq!(centred.edges.len(), 3);
        // Tags as nodes, linked to every shown note that carries them.
        let tags: Vec<Vec<String>> = s
            .notes
            .iter()
            .map(|n| crate::tags::note_tags(&n.text))
            .collect();
        let tagged = GraphData::project(
            &s,
            &Projection {
                tags: Some(&tags),
                ..Projection::default()
            },
        );
        assert_eq!(tagged.tags, 2);
        let idea = tagged
            .nodes
            .iter()
            .position(|n| n.title == "#idea")
            .unwrap();
        assert_eq!(tagged.nodes[idea].kind, NodeKind::Tag);
        assert_eq!(tagged.nodes[idea].degree, 2);
        assert!(tagged.edges.contains(&(0, idea)) && tagged.edges.contains(&(1, idea)));
        // Local tag nodes come only from the notes shown.
        let near = GraphData::project(
            &s,
            &Projection {
                local: Some(("c", 1)),
                skip_incoming: true,
                tags: Some(&tags),
                ..Projection::default()
            },
        );
        assert_eq!(titles(&near), ["A", "C", "#idea"]);
    }

    fn eleven() -> GraphData {
        // Six linked notes, two notes in their own pair, three unlinked notes.
        let mut text = vec![
            "[[B]] [[C]]",
            "[[C]] [[D]]",
            "[[E]]",
            "[[F]]",
            "[[A]]",
            "",
            "[[H]]",
            "",
            "",
            "",
            "",
        ];
        let names = ["A", "B", "C", "D", "E", "F", "G", "H", "I", "J", "K"];
        let notes = names
            .iter()
            .zip(text.drain(..))
            .map(|(n, t)| Note::new((*n).into(), format!("{n}.md"), format!("# {n}\n\n{t}")))
            .collect();
        GraphData::project(&Snapshot::new(notes), &Projection::default())
    }

    #[test]
    fn the_layout_settles_compactly_without_overlap_or_new_links() {
        let data = eleven();
        assert_eq!(data.nodes.len(), 11, "every note stays");
        let edges = data.edges.clone();
        let mut sim = Simulation::new(&data, &HashMap::new(), Forces::default());
        assert_eq!(sim.alpha, 1.0, "a new layout starts cold");
        while sim.running() {
            sim.step();
        }
        assert!(sim.alpha < ALPHA_MIN && sim.steps < MAX_STEPS, "it settles");
        assert_eq!(sim.edges, edges, "layout never adds or removes links");
        assert!(sim.positions.iter().all(|p| p.is_finite()));
        let spacing = Forces::default().spacing;
        // Linked notes sit near the link distance; no marks overlap; the
        // unlinked notes stay close instead of drifting to the edges.
        for &(a, b) in &edges {
            let d = (sim.positions[a] - sim.positions[b]).length();
            assert!(
                d > spacing * 0.4 && d < spacing * 2.5,
                "link {a}-{b} at {d}"
            );
        }
        for a in 0..11 {
            for b in a + 1..11 {
                let d = (sim.positions[a] - sim.positions[b]).length();
                assert!(
                    d > (sim.radii[a] + sim.radii[b]) * 0.75,
                    "{a} and {b} overlap at {d}"
                );
            }
        }
        let centre = sim.positions.iter().fold(Vec2::ZERO, |a, p| a + *p) / 11.0;
        let reach = sim
            .positions
            .iter()
            .map(|p| (*p - centre).length())
            .fold(0.0, f32::max);
        assert!(reach < spacing * 4.0, "compact: reach {reach}");
        // A stronger center force packs it tighter.
        let mut tight = Simulation::new(
            &data,
            &HashMap::new(),
            Forces {
                center: 1.0,
                ..Forces::default()
            },
        );
        while tight.running() {
            tight.step();
        }
        let tight_reach = tight
            .positions
            .iter()
            .map(|p| p.length())
            .fold(0.0, f32::max);
        assert!(tight_reach < reach, "{tight_reach} vs {reach}");
    }

    #[test]
    fn a_changed_graph_starts_warm_from_known_positions_and_new_notes_join_neighbours() {
        let data = eleven();
        let mut old: HashMap<String, Vec2> = data
            .nodes
            .iter()
            .enumerate()
            .map(|(i, n)| (n.id.clone(), Vec2::new(i as f32 * 50.0, 0.0)))
            .collect();
        old.remove("b");
        let sim = Simulation::new(&data, &old, Forces::default());
        assert_eq!(sim.alpha, WARM_ALPHA, "mostly known: a warm start");
        assert_eq!(sim.positions[0], Vec2::new(0.0, 0.0));
        assert_eq!(sim.positions[2], Vec2::new(100.0, 0.0));
        // B links to A and C: it starts beside one of them, not far away.
        let b = sim.positions[1];
        assert!(
            (b - sim.positions[0]).length() < 100.0 || (b - sim.positions[2]).length() < 100.0,
            "{b:?}"
        );
    }

    #[test]
    fn the_local_centre_stays_in_the_middle_and_returns_after_a_drag() {
        let data = eleven();
        let mut sim = Simulation::with_anchor(&data, &HashMap::new(), Forces::default(), Some(2));
        for _ in 0..40 {
            sim.step();
        }
        assert_eq!(sim.positions[2], Vec2::ZERO);
        sim.pin(2, Some(Vec2::new(300.0, 40.0)));
        sim.step();
        assert_eq!(sim.positions[2], Vec2::new(300.0, 40.0));
        sim.pin(2, None);
        sim.step();
        assert_eq!(
            sim.positions[2],
            Vec2::ZERO,
            "the local note returns to the middle"
        );
    }

    #[test]
    fn coincident_nodes_separate_without_nan_and_dragging_is_exact() {
        let data = GraphData {
            nodes: (0..12)
                .map(|i| Node {
                    id: i.to_string(),
                    title: i.to_string(),
                    path: i.to_string(),
                    degree: 2,
                    ..Node::default()
                })
                .collect(),
            edges: (1..12).map(|i| (i - 1, i)).collect(),
            ..Default::default()
        };
        let old = data
            .nodes
            .iter()
            .map(|n| (n.id.clone(), Vec2::ZERO))
            .collect();
        let mut sim = Simulation::new(&data, &old, Forces::default());
        sim.pin(0, Some(Vec2::new(40.0, 80.0)));
        for _ in 0..250 {
            sim.step();
        }
        assert_eq!(sim.positions[0], Vec2::new(40.0, 80.0));
        assert!(sim.positions.iter().all(|p| p.is_finite()));
        assert!(sim.positions[1..].iter().any(|p| p.length() > 10.0));
        assert!(
            sim.dragging() && sim.running(),
            "a drag keeps the layout warm"
        );
        sim.pin(0, None);
        assert!(!sim.dragging() && sim.running());
        sim.step();
        assert_ne!(
            sim.positions[0],
            Vec2::new(40.0, 80.0),
            "released into the forces"
        );
        while sim.running() {
            sim.step();
        }
        assert!(sim.steps < MAX_STEPS, "it settles after the drag");
    }

    #[test]
    #[ignore = "opt-in layout profile; no timing threshold in the test suite"]
    fn profile_layout_steps() {
        // The fixture shape of the render profile: three links per note.
        for count in [1_000usize, 5_000, 10_000] {
            let data = GraphData {
                nodes: (0..count)
                    .map(|i| Node {
                        id: i.to_string(),
                        degree: 6,
                        ..Node::default()
                    })
                    .collect(),
                edges: (0..count)
                    .flat_map(|i| [1, 17, 97].map(|d| (i, (i + d) % count)))
                    .collect(),
                ..Default::default()
            };
            let mut sim = Simulation::new(&data, &HashMap::new(), Forces::default());
            let mut times = vec![];
            let start = std::time::Instant::now();
            while sim.running() {
                let step = std::time::Instant::now();
                sim.step();
                times.push(step.elapsed().as_secs_f64() * 1e3);
            }
            let total = start.elapsed().as_secs_f64();
            times.sort_by(f64::total_cmp);
            println!(
                "LAYOUT_PROFILE notes={count} steps={} step_median_ms={:.2} step_p95_ms={:.2} settle_s={total:.2} optimized={}",
                times.len(),
                times[times.len() / 2],
                times[times.len() * 95 / 100],
                !cfg!(debug_assertions)
            );
        }
    }

    /// Graph navigation slice: four folders of 30 notes, dense inside,
    /// one link out per note, and a hub linking 40 notes everywhere.
    fn folders() -> (GraphData, Vec<u16>) {
        let mut seed = 0x2545_f491_4f6c_dd1du64;
        let mut next = |n: usize| {
            seed = seed
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            ((seed >> 33) as usize) % n
        };
        let count = 121;
        let cluster: Vec<u16> = (0..count).map(|i| (i % 4) as u16).collect();
        let mut edges = std::collections::BTreeSet::new();
        for i in 0..120 {
            let c = i % 4;
            for _ in 0..4 {
                let j = next(30) * 4 + c;
                if j != i {
                    edges.insert((i.min(j), i.max(j)));
                }
            }
            let j = next(120);
            if j != i {
                edges.insert((i.min(j), i.max(j)));
            }
        }
        for k in 0..40 {
            edges.insert((k * 3, 120));
        }
        let mut data = GraphData {
            nodes: (0..count)
                .map(|i| Node {
                    id: format!("n{i}"),
                    ..Node::default()
                })
                .collect(),
            edges: edges.into_iter().collect(),
            ..Default::default()
        };
        for &(a, b) in &data.edges.clone() {
            data.nodes[a].degree += 1;
            data.nodes[b].degree += 1;
        }
        (data, cluster)
    }
    /// The worst-separated pair of clusters: centroid distance over the sum
    /// of their spreads (root mean square distance to the centroid).
    fn separation(positions: &[Vec2], cluster: &[u16]) -> f32 {
        let mut centre = [Vec2::ZERO; 4];
        let mut count = [0.0f32; 4];
        for (p, c) in positions.iter().zip(cluster).take(120) {
            centre[*c as usize] += *p;
            count[*c as usize] += 1.0;
        }
        for (c, n) in centre.iter_mut().zip(count) {
            *c /= n;
        }
        let mut spread = [0.0f32; 4];
        for (p, c) in positions.iter().zip(cluster).take(120) {
            spread[*c as usize] += (*p - centre[*c as usize]).length_sq();
        }
        for (s, n) in spread.iter_mut().zip(count) {
            *s = (*s / n).sqrt();
        }
        let mut worst = f32::INFINITY;
        for a in 0..4 {
            for b in a + 1..4 {
                worst = worst.min((centre[a] - centre[b]).length() / (spread[a] + spread[b]));
            }
        }
        worst
    }
    fn settle(data: &GraphData, cluster: &[u16], forces: Forces) -> Simulation {
        let mut sim = Simulation::new(data, &HashMap::new(), forces);
        let mut layout = cluster.to_vec();
        layout[120] = NO_CLUSTER;
        sim.set_clusters(layout);
        while sim.running() {
            sim.step();
        }
        sim
    }

    #[test]
    fn folder_gravity_keeps_clusters_apart_deterministically() {
        let (data, cluster) = folders();
        let gathered = settle(&data, &cluster, Forces::default());
        assert!(
            gathered.steps < MAX_STEPS,
            "it settles: {} steps",
            gathered.steps
        );
        assert!(gathered.positions.iter().all(|p| p.is_finite()));
        let apart = separation(&gathered.positions, &cluster);
        let loose = settle(
            &data,
            &cluster,
            Forces {
                cluster: 0.0,
                ..Forces::default()
            },
        );
        let mixed = separation(&loose.positions, &cluster);
        assert!(
            apart > 1.0,
            "each pair of clusters is further apart than their spreads: {apart}"
        );
        assert!(
            apart > mixed * 2.0,
            "the pull separates them: {apart} vs {mixed}"
        );
        // The same input settles to exactly the same layout.
        let again = settle(&data, &cluster, Forces::default());
        assert_eq!(again.positions, gathered.positions);
        assert_eq!(again.steps, gathered.steps);
        // No two marks overlap.
        for a in 0..data.nodes.len() {
            for b in a + 1..data.nodes.len() {
                let d = (gathered.positions[a] - gathered.positions[b]).length();
                assert!(
                    d > (gathered.radii[a] + gathered.radii[b]) * 0.6,
                    "{a} {b} {d}"
                );
            }
        }
    }

    #[test]
    fn hub_links_rest_longer_and_pull_less_and_sizes_scale_for_dense_graphs() {
        let (data, _) = folders();
        let sim = Simulation::new(&data, &HashMap::new(), Forces::default());
        let hub_edge = data.edges.iter().position(|e| e.1 == 120).unwrap();
        let plain = data
            .edges
            .iter()
            .position(|&(a, b)| a != 120 && b != 120)
            .unwrap();
        assert!(sim.strength[hub_edge] < sim.strength[plain]);
        assert!(sim.rest[hub_edge] > sim.rest[plain]);
        assert!(sim.density > 1.0, "a dense graph repels harder");
        // Sparse graphs keep their sizes; dense ones scale link counts down.
        assert_eq!(size_scale(&eleven()), 1.0);
        let scale = size_scale(&data);
        assert!(scale < 1.0);
        assert!(mark_radius_scaled(40, scale, true) > mark_radius_scaled(6, scale, true) + 4.0);
        assert!(mark_radius_scaled(6, scale, true) < mark_radius(6, true));
    }

    #[test]
    #[ignore = "opt-in settle-time probe; set NOTE_LAB_ATLAS to the atlas notebook"]
    fn probe_settle_times() {
        let mut cases: Vec<(String, GraphData, Vec<u16>)> = Vec::new();
        if let Some(path) = std::env::var_os("NOTE_LAB_ATLAS") {
            let vault = crate::Vault::open(std::path::Path::new(&path)).unwrap();
            let s = vault.snapshot().unwrap();
            let data = GraphData::project(&s, &Projection::default());
            let mut names: Vec<String> = Vec::new();
            let cluster = data
                .nodes
                .iter()
                .map(|n| {
                    let top = n.path.split_once('/').map_or("", |(t, _)| t).to_owned();
                    let at = names.iter().position(|x| *x == top).unwrap_or_else(|| {
                        names.push(top);
                        names.len() - 1
                    });
                    at as u16
                })
                .collect();
            cases.push(("atlas".into(), data, cluster));
        }
        for count in [1_000usize, 10_000] {
            let data = GraphData {
                nodes: (0..count)
                    .map(|i| Node {
                        id: i.to_string(),
                        degree: 6,
                        ..Node::default()
                    })
                    .collect(),
                edges: (0..count)
                    .flat_map(|i| [1, 17, 97].map(|d| (i, (i + d) % count)))
                    .collect(),
                ..Default::default()
            };
            let cluster = (0..count).map(|i| (i * 12 / count) as u16).collect();
            cases.push((format!("{count}"), data, cluster));
        }
        for (name, data, cluster) in cases {
            for pull in [0.0, crate::graph_preferences::DEFAULT_CLUSTER_FORCE] {
                let start = std::time::Instant::now();
                let mut sim = Simulation::new(
                    &data,
                    &HashMap::new(),
                    Forces {
                        cluster: pull,
                        ..Forces::default()
                    },
                );
                sim.set_clusters(cluster.clone());
                let mut times = vec![];
                while sim.running() {
                    let step = std::time::Instant::now();
                    sim.step();
                    times.push(step.elapsed().as_secs_f64() * 1e3);
                }
                times.sort_by(f64::total_cmp);
                println!(
                    "SETTLE_PROBE graph={name} nodes={} edges={} folder_pull={pull} steps={} step_median_ms={:.2} settle_s={:.2} optimized={}",
                    data.nodes.len(),
                    data.edges.len(),
                    times.len(),
                    times[times.len() / 2],
                    start.elapsed().as_secs_f64(),
                    !cfg!(debug_assertions)
                );
            }
        }
    }

    #[test]
    fn ten_thousand_nodes_get_finite_positions_without_truncation() {
        let data = GraphData {
            nodes: (0..10_000)
                .map(|i| Node {
                    id: i.to_string(),
                    degree: 1,
                    ..Node::default()
                })
                .collect(),
            edges: (1..10_000).map(|i| (i - 1, i)).collect(),
            ..Default::default()
        };
        let mut sim = Simulation::new(&data, &HashMap::new(), Forces::default());
        for _ in 0..3 {
            sim.step();
        }
        assert_eq!(sim.positions.len(), 10_000);
        assert!(sim.positions.iter().all(|p| p.is_finite()));
    }
}
