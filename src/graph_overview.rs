//! Graph navigation slice: the pure side of reading a large graph. Clusters
//! (top-level folders, or groups), categories for colour (folders, tags or
//! groups), importance (a PageRank-like centrality), hubs, focus
//! neighbourhoods, links aggregated between clusters, find suggestions and
//! the minimap's mapping. Everything here runs once per data generation (or
//! once per keystroke, for suggestions), is linear in the graph or bounded,
//! and is deterministic: ties always fall back to node order.
use super::graph_layout::{GraphData, NodeKind};
use eframe::egui::{Pos2, Rect, Vec2};
use std::collections::{BTreeMap, HashMap};

/// Clusters kept at most; the smallest beyond this share one "Other" cluster.
pub const MAX_CLUSTERS: usize = 24;
/// Colour categories kept at most; the rest share one neutral category.
pub const MAX_CATEGORIES: usize = 12;
/// Iterations of the importance ranking (a fixed, bounded amount of work).
const RANK_ITERATIONS: usize = 24;
/// A node needs at least this many links to count as a hub.
pub const MIN_HUB_DEGREE: usize = 8;
/// Name of the cluster of notes directly in the notebook folder.
pub const ROOT_NAME: &str = "Top level";
pub const OTHER_NAME: &str = "Other";

/// A partition of the displayed nodes: each node's cluster, and per cluster
/// its name and size. Clusters are ordered largest first (then by name).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Clusters {
    pub of: Vec<u16>,
    pub names: Vec<String>,
    pub sizes: Vec<usize>,
}
impl Clusters {
    pub fn len(&self) -> usize {
        self.names.len()
    }
    /// Build from one key per node (`None`: the node joins no cluster and
    /// counts in "Other"). Keys are ordered by size, then name; past `max`
    /// the smallest merge into "Other".
    pub fn from_keys(keys: &[Option<String>], max: usize) -> Self {
        let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
        for key in keys.iter().flatten() {
            *counts.entry(key.as_str()).or_default() += 1;
        }
        let mut order: Vec<(&str, usize)> = counts.into_iter().collect();
        order.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(b.0)));
        let unkeyed = keys.iter().any(Option::is_none);
        let keep = if order.len() > max || (unkeyed && order.len() >= max) {
            max.saturating_sub(1)
        } else {
            order.len()
        };
        let mut names: Vec<String> = order[..keep].iter().map(|(k, _)| k.to_string()).collect();
        let index: HashMap<&str, u16> = order[..keep]
            .iter()
            .enumerate()
            .map(|(i, (k, _))| (*k, i as u16))
            .collect();
        let other = if keep < order.len() || unkeyed {
            names.push(OTHER_NAME.to_owned());
            Some((names.len() - 1) as u16)
        } else {
            None
        };
        let of: Vec<u16> = keys
            .iter()
            .map(|k| {
                k.as_deref()
                    .and_then(|k| index.get(k).copied())
                    .or(other)
                    .unwrap_or(0)
            })
            .collect();
        let mut sizes = vec![0; names.len()];
        for &c in &of {
            sizes[c as usize] += 1;
        }
        Self { of, names, sizes }
    }
}

/// The top-level folder of a notebook path ("" for the notebook folder).
fn top_folder(path: &str) -> &str {
    path.split_once('/').map_or("", |(top, _)| top)
}

/// Each node's folder cluster: notes and files by their top-level folder,
/// unresolved links together, tags together. A top-level folder holding
/// more than half of the notes, in two or more subfolders, is split by its
/// subfolders so one folder does not swallow the picture.
pub fn folder_keys(data: &GraphData) -> Vec<Option<String>> {
    let notes = data.nodes.iter().filter(|n| n.kind == NodeKind::Note);
    let mut per_top: HashMap<&str, (usize, BTreeMap<&str, usize>)> = HashMap::new();
    let mut total = 0;
    for n in notes {
        total += 1;
        let top = top_folder(&n.path);
        let entry = per_top.entry(top).or_default();
        entry.0 += 1;
        if let Some(rest) = n.path.strip_prefix(top).and_then(|r| r.strip_prefix('/')) {
            if let Some((sub, _)) = rest.split_once('/') {
                *entry.1.entry(sub).or_default() += 1;
            }
        }
    }
    let split: Vec<&str> = per_top
        .iter()
        .filter(|(top, (count, subs))| !top.is_empty() && *count * 2 > total && subs.len() >= 2)
        .map(|(top, _)| *top)
        .collect();
    data.nodes
        .iter()
        .map(|n| {
            Some(match n.kind {
                NodeKind::Ghost => "Unresolved".to_owned(),
                NodeKind::Tag => "Tags".to_owned(),
                NodeKind::Note | NodeKind::File => {
                    let top = top_folder(&n.path);
                    if top.is_empty() {
                        ROOT_NAME.to_owned()
                    } else if split.contains(&top) {
                        let rest = &n.path[top.len() + 1..];
                        match rest.split_once('/') {
                            Some((sub, _)) => format!("{top}/{sub}"),
                            None => top.to_owned(),
                        }
                    } else {
                        top.to_owned()
                    }
                }
            })
        })
        .collect()
}

/// Each node's group (by the group's position), as group names.
pub fn group_keys(index: &[Option<u8>], names: &[String]) -> Vec<Option<String>> {
    index
        .iter()
        .map(|g| g.and_then(|g| names.get(g as usize).cloned()))
        .collect()
}

/// Each note's colour key from its tags: the tag that the most notes in
/// the notebook carry (ties by name). `tags` holds each node's tags.
pub fn tag_keys(tags: &[Vec<String>]) -> Vec<Option<String>> {
    let mut counts: HashMap<String, usize> = HashMap::new();
    for list in tags {
        for t in list {
            *counts.entry(t.to_lowercase()).or_default() += 1;
        }
    }
    tags.iter()
        .map(|list| {
            list.iter()
                .map(|t| t.to_lowercase())
                .max_by(|a, b| counts[a].cmp(&counts[b]).then(b.cmp(a)))
                .map(|t| format!("#{t}"))
        })
        .collect()
}

/// Undirected adjacency in one flat array (compressed rows), with each
/// node's neighbours in ascending order and no repeats.
#[derive(Clone, Debug, Default)]
pub struct Adjacency {
    offsets: Vec<u32>,
    targets: Vec<u32>,
}
impl Adjacency {
    pub fn new(nodes: usize, edges: &[(usize, usize)]) -> Self {
        let mut lists = vec![Vec::new(); nodes];
        for &(a, b) in edges {
            if a < nodes && b < nodes && a != b {
                lists[a].push(b as u32);
                lists[b].push(a as u32);
            }
        }
        let mut offsets = Vec::with_capacity(nodes + 1);
        let mut targets = Vec::new();
        offsets.push(0);
        for mut list in lists {
            list.sort_unstable();
            list.dedup();
            targets.extend(list);
            offsets.push(targets.len() as u32);
        }
        Self { offsets, targets }
    }
    pub fn of(&self, node: usize) -> &[u32] {
        match (self.offsets.get(node), self.offsets.get(node + 1)) {
            (Some(&a), Some(&b)) => &self.targets[a as usize..b as usize],
            _ => &[],
        }
    }
    pub fn len(&self) -> usize {
        self.offsets.len().saturating_sub(1)
    }
}

/// Hop distance from `centre` for nodes within `hops` (0 for the centre),
/// `u8::MAX` for the rest. Reads only the neighbourhood itself.
pub fn neighbourhood(adjacency: &Adjacency, centre: usize, hops: u8) -> Vec<u8> {
    let mut depth = vec![u8::MAX; adjacency.len()];
    if centre >= depth.len() {
        return depth;
    }
    depth[centre] = 0;
    let mut frontier = vec![centre];
    for d in 1..=hops {
        let mut next = Vec::new();
        for &i in &frontier {
            for &j in adjacency.of(i) {
                if depth[j as usize] == u8::MAX {
                    depth[j as usize] = d;
                    next.push(j as usize);
                }
            }
        }
        frontier = next;
    }
    depth
}

/// Importance of each node: PageRank over the links (both ways, so a note
/// that links to many hubs and one that is linked from many both rise),
/// with a fixed number of iterations. Returns the order, most important
/// first (ties by node order), and each node's place in it.
pub fn importance(adjacency: &Adjacency) -> (Vec<usize>, Vec<u32>) {
    let n = adjacency.len();
    if n == 0 {
        return (Vec::new(), Vec::new());
    }
    let damping = 0.85f64;
    let mut score = vec![1.0 / n as f64; n];
    let mut next = vec![0.0f64; n];
    for _ in 0..RANK_ITERATIONS {
        let mut dangling = 0.0;
        next.iter_mut().for_each(|v| *v = 0.0);
        for (i, s) in score.iter().enumerate() {
            let out = adjacency.of(i);
            if out.is_empty() {
                dangling += s;
                continue;
            }
            let share = s / out.len() as f64;
            for &j in out {
                next[j as usize] += share;
            }
        }
        let base = (1.0 - damping) / n as f64 + damping * dangling / n as f64;
        for (s, v) in score.iter_mut().zip(&next) {
            *s = base + damping * v;
        }
    }
    let mut order: Vec<usize> = (0..n).collect();
    order.sort_by(|&a, &b| score[b].total_cmp(&score[a]).then(a.cmp(&b)));
    let mut place = vec![0u32; n];
    for (k, &i) in order.iter().enumerate() {
        place[i] = k as u32;
    }
    (order, place)
}

/// Hubs: nodes in the top `percent` of link counts (at least one node when
/// any qualifies), with at least `MIN_HUB_DEGREE` links.
pub fn hubs(degrees: &[usize], percent: f32) -> Vec<bool> {
    let n = degrees.len();
    if n == 0 {
        return Vec::new();
    }
    let mut sorted = degrees.to_vec();
    sorted.sort_unstable_by(|a, b| b.cmp(a));
    let take = ((n as f32 * percent.clamp(0.0, 100.0) / 100.0).ceil() as usize).clamp(1, n);
    let threshold = sorted[take - 1].max(MIN_HUB_DEGREE);
    degrees.iter().map(|&d| d >= threshold).collect()
}

/// One end of an aggregated link: a node drawn on its own, or a cluster
/// drawn as one bubble.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Unit {
    Node(u32),
    Cluster(u16),
}

/// Links between drawn units, counted: every link whose ends fall in the
/// same collapsed cluster disappears into it; the rest add up per pair of
/// units. Sorted, so the result does not depend on hashing.
pub fn aggregate(edges: &[(usize, usize)], unit: impl Fn(usize) -> Unit) -> Vec<(Unit, Unit, u32)> {
    let mut counts: HashMap<(Unit, Unit), u32> = HashMap::new();
    for &(a, b) in edges {
        let (ua, ub) = (unit(a), unit(b));
        if ua == ub {
            continue;
        }
        let key = if ua < ub { (ua, ub) } else { (ub, ua) };
        *counts.entry(key).or_default() += 1;
    }
    let mut out: Vec<_> = counts.into_iter().map(|((a, b), c)| (a, b, c)).collect();
    out.sort_unstable();
    out
}

/// "Look closer": the locked note's neighbourhood laid out in rings around
/// it (one ring per hop), in the order its notes already lie around it, so
/// the picture keeps its sense of direction, with room on each ring for a
/// label per note. The rings are stretched to `aspect` (width over height)
/// so they fill the view. Returns a place for each lit node (None for the
/// rest).
pub fn rings(
    centre: usize,
    lit: &[u8],
    positions: &[Vec2],
    spacing: f32,
    aspect: f32,
) -> Vec<Option<Vec2>> {
    let stretch = aspect.clamp(0.5, 2.5).sqrt();
    let n = positions.len().min(lit.len());
    let mut out = vec![None; positions.len()];
    if centre >= n {
        return out;
    }
    let at = positions[centre];
    out[centre] = Some(at);
    let mut radius = 0.0f32;
    for hop in 1..=2u8 {
        let mut ring: Vec<(f32, usize)> = (0..n)
            .filter(|&i| lit[i] == hop)
            .map(|i| {
                let d = positions[i] - at;
                (d.y.atan2(d.x), i)
            })
            .collect();
        if ring.is_empty() {
            continue;
        }
        ring.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        let count = ring.len() as f32;
        radius = (radius + spacing * 1.3).max(count * spacing * 0.16);
        let start = ring[0].0;
        for (k, (_, i)) in ring.into_iter().enumerate() {
            let angle = start + std::f32::consts::TAU * k as f32 / count;
            let d = Vec2::angled(angle);
            out[i] = Some(at + Vec2::new(d.x * stretch, d.y / stretch) * radius);
        }
    }
    out
}

/// Whether a find text is a search in the query language (it starts with
/// an operator) rather than a name to look for.
pub fn is_query(text: &str) -> bool {
    let t = text.trim_start();
    const SCOPES: [&str; 13] = [
        "tag:",
        "path:",
        "file:",
        "content:",
        "line:",
        "section:",
        "block:",
        "task:",
        "task-todo:",
        "task-done:",
        "match-case:",
        "ignore-case:",
        "-",
    ];
    t.starts_with(['"', '/', '(', '['])
        || SCOPES
            .iter()
            .any(|s| t.len() > s.len() && t[..s.len()].eq_ignore_ascii_case(s))
}

/// What find looks at for one note.
#[derive(Clone, Debug, Default)]
pub struct FindItem {
    pub title: String,
    pub aliases: Vec<String>,
    pub path: String,
    /// Place in the importance order (lower is more important).
    pub place: u32,
}

/// How well `query` (already lowercase) names a note, best first; None when
/// it does not match. Exact title, title start, a title word's start, an
/// alias (exact, start, word start), anywhere in the title, then the path.
fn tier(query: &str, item: &FindItem) -> Option<u8> {
    let title = item.title.to_lowercase();
    let words = |text: &str| {
        text.split(|c: char| !c.is_alphanumeric())
            .any(|w| !w.is_empty() && w.starts_with(query))
    };
    if title == query {
        return Some(0);
    }
    if title.starts_with(query) {
        return Some(1);
    }
    if words(&title) {
        return Some(2);
    }
    let aliases: Vec<String> = item.aliases.iter().map(|a| a.to_lowercase()).collect();
    if aliases.iter().any(|a| a == query) {
        return Some(3);
    }
    if aliases.iter().any(|a| a.starts_with(query)) {
        return Some(4);
    }
    if aliases.iter().any(|a| words(a)) {
        return Some(5);
    }
    if title.contains(query) {
        return Some(6);
    }
    if aliases.iter().any(|a| a.contains(query)) {
        return Some(7);
    }
    if item.path.to_lowercase().contains(query) {
        return Some(8);
    }
    None
}

/// Notes matching a typed name, best first, at most `limit`: by how well
/// they match, then importance, then shorter titles, then node order.
/// Also says, per item, whether it matches at all (for fading the rest).
pub fn suggest(query: &str, items: &[FindItem], limit: usize) -> (Vec<usize>, Vec<bool>) {
    let query = query.trim().to_lowercase();
    if query.is_empty() {
        return (Vec::new(), vec![true; items.len()]);
    }
    let mut ranked = Vec::new();
    let mut matched = vec![false; items.len()];
    for (i, item) in items.iter().enumerate() {
        if let Some(t) = tier(&query, item) {
            matched[i] = true;
            ranked.push((t, item.place, item.title.chars().count(), i));
        }
    }
    ranked.sort_unstable();
    (
        ranked.into_iter().take(limit).map(|r| r.3).collect(),
        matched,
    )
}

/// The minimap: the whole layout scaled uniformly into a small frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MiniMap {
    /// Screen point of the world origin.
    origin: Pos2,
    /// Screen points per world unit.
    pub scale: f32,
    pub frame: Rect,
}
impl MiniMap {
    /// Fit the world bounds `min`..`max` into `frame` with a small margin.
    pub fn new(min: Vec2, max: Vec2, frame: Rect) -> Self {
        let inner = frame.shrink(6.0);
        let extent = (max - min).max(Vec2::splat(1.0));
        let scale = (inner.width() / extent.x)
            .min(inner.height() / extent.y)
            .max(1e-6);
        let middle = (min + max) * 0.5;
        Self {
            origin: inner.center() - middle * scale,
            scale,
            frame,
        }
    }
    pub fn to_map(&self, world: Vec2) -> Pos2 {
        self.origin + world * self.scale
    }
    pub fn to_world(&self, p: Pos2) -> Vec2 {
        (p - self.origin) / self.scale
    }
    /// What the canvas `view` shows (at `pan` and `zoom`, with world points
    /// drawn at `canvas.center() + pan + world * zoom`), on the map.
    pub fn viewport(&self, canvas: Rect, view: Rect, pan: Vec2, zoom: f32) -> Rect {
        let world = |p: Pos2| (p - canvas.center() - pan) / zoom.max(1e-6);
        Rect::from_two_pos(self.to_map(world(view.min)), self.to_map(world(view.max)))
    }
    /// The pan that puts the world point under map point `p` in the middle
    /// of the canvas `view`.
    pub fn pan_to(&self, p: Pos2, canvas: Rect, view: Rect, zoom: f32) -> Vec2 {
        view.center() - canvas.center() - self.to_world(p) * zoom
    }
}

#[cfg(test)]
mod tests {
    use super::super::graph_layout::Node;
    use super::*;

    fn node(path: &str, kind: NodeKind) -> Node {
        Node {
            id: path.into(),
            title: path.rsplit('/').next().unwrap().into(),
            path: path.into(),
            kind,
            ..Node::default()
        }
    }

    #[test]
    fn clusters_follow_top_level_folders_and_bound_their_number() {
        let mut data = GraphData::default();
        for path in [
            "Work/A.md",
            "Work/B.md",
            "Work/Deep/C.md",
            "Home/D.md",
            "E.md",
            "Archive/F.md",
        ] {
            data.nodes.push(node(path, NodeKind::Note));
        }
        data.nodes.push(node("ghost:x", NodeKind::Ghost));
        data.nodes.push(node("pictures/p.png", NodeKind::File));
        let c = Clusters::from_keys(&folder_keys(&data), MAX_CLUSTERS);
        let name = |i: usize| c.names[c.of[i] as usize].as_str();
        assert_eq!(c.names[0], "Work", "largest first");
        assert_eq!(c.sizes[0], 3, "subfolders join their top-level folder");
        assert_eq!(
            (name(3), name(4), name(6)),
            ("Home", ROOT_NAME, "Unresolved")
        );
        assert_eq!(name(7), "pictures");
        // Past the limit the smallest share "Other"; nothing is lost.
        let bounded = Clusters::from_keys(&folder_keys(&data), 3);
        assert_eq!(bounded.names, vec!["Work", "Archive", OTHER_NAME]);
        assert_eq!(bounded.sizes.iter().sum::<usize>(), data.nodes.len());
        assert_eq!(bounded.sizes, vec![3, 1, 4]);
        // A folder holding most notes in several subfolders is split.
        let mut big = GraphData::default();
        for path in ["All/X/1.md", "All/X/2.md", "All/Y/3.md", "All/4.md", "B.md"] {
            big.nodes.push(node(path, NodeKind::Note));
        }
        let split = Clusters::from_keys(&folder_keys(&big), MAX_CLUSTERS);
        assert_eq!(split.names, vec!["All/X", "All", "All/Y", ROOT_NAME]);
        // Groups as keys: notes outside every group form "Other".
        let groups = group_keys(
            &[Some(1), None, Some(0), Some(1)],
            &["first".into(), "second".into()],
        );
        let g = Clusters::from_keys(&groups, MAX_CLUSTERS);
        assert_eq!(g.names, vec!["second", "first", OTHER_NAME]);
        assert_eq!(g.of, vec![0, 2, 1, 0]);
    }

    #[test]
    fn tag_keys_use_the_most_shared_tag() {
        let tags = vec![
            vec!["concept".into(), "maths".into()],
            vec!["Concept".into()],
            vec!["maths".into(), "rare".into()],
            vec![],
        ];
        let keys = tag_keys(&tags);
        assert_eq!(
            keys,
            vec![
                Some("#concept".into()),
                Some("#concept".into()),
                Some("#maths".into()),
                None
            ]
        );
    }

    #[test]
    fn aggregation_counts_links_between_units_and_drops_links_inside_bubbles() {
        // Clusters: 0 = {0, 1, 2}, 1 = {3, 4}, 2 = {5}.
        let cluster = [0u16, 0, 0, 1, 1, 2];
        let edges = [
            (0, 1),
            (0, 3),
            (1, 3),
            (2, 4),
            (4, 0),
            (5, 0),
            (3, 4),
            (5, 3),
        ];
        let collapsed = aggregate(&edges, |i| Unit::Cluster(cluster[i]));
        assert_eq!(
            collapsed,
            vec![
                (Unit::Cluster(0), Unit::Cluster(1), 4),
                (Unit::Cluster(0), Unit::Cluster(2), 1),
                (Unit::Cluster(1), Unit::Cluster(2), 1),
            ]
        );
        assert_eq!(
            collapsed.iter().map(|e| e.2).sum::<u32>() + 2,
            edges.len() as u32,
            "only the two links inside a bubble disappear"
        );
        // Cluster 0 expanded: its notes are drawn alone; links to the
        // others' bubbles are counted per note.
        let expanded = aggregate(&edges, |i| {
            if cluster[i] == 0 {
                Unit::Node(i as u32)
            } else {
                Unit::Cluster(cluster[i])
            }
        });
        assert_eq!(
            expanded,
            vec![
                (Unit::Node(0), Unit::Node(1), 1),
                (Unit::Node(0), Unit::Cluster(1), 2),
                (Unit::Node(0), Unit::Cluster(2), 1),
                (Unit::Node(1), Unit::Cluster(1), 1),
                (Unit::Node(2), Unit::Cluster(1), 1),
                (Unit::Cluster(1), Unit::Cluster(2), 1),
            ]
        );
    }

    #[test]
    fn importance_ranks_deterministically_and_hubs_follow_the_threshold() {
        // A star around 0, a chain 5-6-7, and an isolated 8.
        let edges = [(0, 1), (0, 2), (3, 0), (4, 0), (1, 2), (5, 6), (6, 7)];
        let adjacency = Adjacency::new(9, &edges);
        assert_eq!(adjacency.of(0), &[1, 2, 3, 4]);
        let (order, place) = importance(&adjacency);
        assert_eq!(order[0], 0, "the star's centre ranks first");
        assert_eq!(order.len(), 9);
        assert_eq!(place[order[3]], 3);
        assert!(
            place[6] < place[5] && place[6] < place[7],
            "the chain's middle"
        );
        assert_eq!(*order.last().unwrap(), 8, "the isolated note ranks last");
        assert_eq!(importance(&adjacency), (order.clone(), place.clone()));
        // Bounded: a large graph takes the same fixed number of passes.
        let big: Vec<_> = (0..20_000).map(|i| (i, (i * 7 + 1) % 20_000)).collect();
        let started = std::time::Instant::now();
        let (big_order, _) = importance(&Adjacency::new(20_000, &big));
        assert_eq!(big_order.len(), 20_000);
        assert!(started.elapsed() < std::time::Duration::from_secs(5));
        // Hubs: the top percent by links, never below the minimum degree.
        let degrees = [40, 3, 9, 12, 8, 1, 0, 2, 2, 2];
        assert_eq!(
            hubs(&degrees, 10.0),
            vec![true, false, false, false, false, false, false, false, false, false]
        );
        assert_eq!(
            hubs(&degrees, 30.0),
            vec![true, false, true, true, false, false, false, false, false, false]
        );
        assert!(
            hubs(&[3, 2, 1], 50.0).iter().all(|h| !h),
            "small degrees are never hubs"
        );
    }

    #[test]
    fn neighbourhoods_reach_one_or_two_hops_including_unresolved_nodes() {
        let mut data = GraphData::default();
        for path in ["A.md", "B.md", "C.md", "D.md"] {
            data.nodes.push(node(path, NodeKind::Note));
        }
        data.nodes.push(node("ghost:later", NodeKind::Ghost));
        // A-B, B-C, C-D, and A links to the unresolved "later".
        data.edges = vec![(0, 1), (1, 2), (2, 3), (0, 4)];
        let adjacency = Adjacency::new(data.nodes.len(), &data.edges);
        let one = neighbourhood(&adjacency, 0, 1);
        assert_eq!(one, vec![0, 1, u8::MAX, u8::MAX, 1]);
        let two = neighbourhood(&adjacency, 0, 2);
        assert_eq!(two, vec![0, 1, 2, u8::MAX, 1]);
        let from_ghost = neighbourhood(&adjacency, 4, 2);
        assert_eq!(from_ghost, vec![1, 2, u8::MAX, u8::MAX, 0]);
        assert!(neighbourhood(&adjacency, 99, 2)
            .iter()
            .all(|d| *d == u8::MAX));
    }

    #[test]
    fn looking_closer_rings_the_neighbourhood_in_its_own_order() {
        // A centre at (100, 0); neighbours east, north, west; one note two
        // hops out; one unrelated.
        let positions = vec![
            Vec2::new(100.0, 0.0),
            Vec2::new(300.0, 10.0),
            Vec2::new(90.0, -250.0),
            Vec2::new(-200.0, 5.0),
            Vec2::new(400.0, 400.0),
            Vec2::new(-900.0, -900.0),
        ];
        let lit = [0, 1, 1, 1, 2, u8::MAX];
        let placed = rings(0, &lit, &positions, 100.0, 1.0);
        assert_eq!(placed[0], Some(Vec2::new(100.0, 0.0)), "the centre stays");
        assert_eq!(placed[5], None, "unrelated notes keep their place");
        let at = |i: usize| placed[i].unwrap() - positions[0];
        let r1 = at(1).length();
        for i in 1..4 {
            assert!((at(i).length() - r1).abs() < 0.01, "one ring per hop");
        }
        assert!(
            at(4).length() > r1 + 100.0,
            "the second hop rings further out"
        );
        // Clockwise order as they lay: north (2), east (1), west (3).
        let angle = |i: usize| at(i).y.atan2(at(i).x).rem_euclid(std::f32::consts::TAU);
        let mut order = vec![1, 2, 3];
        order.sort_by(|a, b| angle(*a).total_cmp(&angle(*b)));
        let mut before = vec![1, 2, 3];
        let original = |i: usize| {
            let d = positions[i] - positions[0];
            d.y.atan2(d.x).rem_euclid(std::f32::consts::TAU)
        };
        before.sort_by(|a, b| original(*a).total_cmp(&original(*b)));
        // The same cyclic order (rotation allowed).
        let start = order.iter().position(|i| *i == before[0]).unwrap();
        order.rotate_left(start);
        assert_eq!(order, before);
        // Many neighbours: a wider ring, so labels have room.
        let many: Vec<Vec2> = (0..61)
            .map(|i| Vec2::angled(i as f32) * (50.0 + i as f32))
            .collect();
        let mut lit = vec![1u8; 61];
        lit[0] = 0;
        let wide = rings(0, &lit, &many, 100.0, 1.0);
        let r = (wide[1].unwrap() - many[0]).length();
        assert!(r >= 60.0 * 100.0 * 0.16 - 0.01, "{r}");
        assert_eq!(rings(0, &lit, &many, 100.0, 1.0), wide, "deterministic");
        // A wide view stretches the rings sideways.
        let stretched = rings(0, &lit, &many, 100.0, 2.0);
        let (xs, ys): (Vec<f32>, Vec<f32>) = stretched
            .iter()
            .flatten()
            .map(|p| ((*p - many[0]).x.abs(), (*p - many[0]).y.abs()))
            .unzip();
        let widest = xs.iter().copied().fold(0.0, f32::max);
        let tallest = ys.iter().copied().fold(0.0, f32::max);
        assert!(widest > tallest * 1.8, "{widest} {tallest}");
    }

    #[test]
    fn find_suggestions_rank_titles_then_aliases_then_paths() {
        let item = |title: &str, aliases: &[&str], path: &str, place: u32| FindItem {
            title: title.into(),
            aliases: aliases.iter().map(|a| a.to_string()).collect(),
            path: path.into(),
            place,
        };
        let items = vec![
            item(
                "Geoid",
                &["Mean sea level surface"],
                "Surveying/Geoid.md",
                5,
            ),
            item(
                "Geoid Undulation",
                &["N value"],
                "Surveying/Geoid Undulation.md",
                9,
            ),
            item(
                "Orthometric Height",
                &["Elevation"],
                "Surveying/Orthometric Height.md",
                2,
            ),
            item("Real Geoid Notes", &[], "Misc/Real Geoid Notes.md", 1),
            item("Field log", &[], "Field Logs/geoid-survey.md", 0),
            item("Undulating Ground", &[], "Misc/Undulating Ground.md", 3),
        ];
        let (ranked, matched) = suggest("geoid", &items, 10);
        assert_eq!(ranked, vec![0, 1, 3, 4], "exact, prefix, word start, path");
        assert_eq!(matched, vec![true, true, false, true, true, false]);
        // A title word start beats an alias; importance breaks ties.
        let (ranked, _) = suggest("undul", &items, 10);
        assert_eq!(ranked, vec![5, 1]);
        let (ranked, _) = suggest("Elev", &items, 10);
        assert_eq!(ranked, vec![2], "aliases are found");
        let (ranked, _) = suggest("sea level", &items, 10);
        assert_eq!(ranked, vec![0]);
        let (ranked, _) = suggest("geoid", &items, 2);
        assert_eq!(ranked, vec![0, 1], "bounded");
        let (none, all) = suggest("  ", &items, 10);
        assert!(none.is_empty() && all.iter().all(|m| *m));
        // Operators switch find to the query language.
        for q in [
            "tag:#x",
            "path:Work",
            "-draft",
            "\"exact\"",
            "/re/",
            "[status:done]",
        ] {
            assert!(is_query(q), "{q}");
        }
        for q in ["geoid", "tagging", "pathway", "a-b"] {
            assert!(!is_query(q), "{q}");
        }
    }

    #[test]
    fn the_minimap_maps_the_world_and_the_viewport_both_ways() {
        let frame = Rect::from_min_size(Pos2::new(900.0, 600.0), Vec2::new(172.0, 112.0));
        let map = MiniMap::new(Vec2::new(-500.0, -200.0), Vec2::new(500.0, 200.0), frame);
        // The world's middle is the map's middle; corners stay inside.
        assert!((map.to_map(Vec2::ZERO) - frame.shrink(6.0).center()).length() < 0.01);
        assert!(frame.contains(map.to_map(Vec2::new(-500.0, -200.0))));
        assert!(frame.contains(map.to_map(Vec2::new(500.0, 200.0))));
        let back = map.to_world(map.to_map(Vec2::new(123.0, -45.0)));
        assert!((back - Vec2::new(123.0, -45.0)).length() < 0.01);
        // The viewport of a canvas showing world x -250..250 at zoom 2.
        let canvas = Rect::from_min_size(Pos2::ZERO, Vec2::new(1000.0, 600.0));
        let pan = Vec2::new(0.0, 0.0);
        let viewport = map.viewport(canvas, canvas, pan, 2.0);
        let expect = Rect::from_two_pos(
            map.to_map(Vec2::new(-250.0, -150.0)),
            map.to_map(Vec2::new(250.0, 150.0)),
        );
        assert!((viewport.min - expect.min).length() < 0.01);
        assert!((viewport.max - expect.max).length() < 0.01);
        // Pointing at a map spot pans that world point to the view's middle.
        let spot = map.to_map(Vec2::new(300.0, 100.0));
        let pan = map.pan_to(spot, canvas, canvas, 2.0);
        let middle = canvas.center() + pan + Vec2::new(300.0, 100.0) * 2.0;
        assert!((middle - canvas.center()).length() < 0.01);
        // A view beside open controls centres in that view.
        let view = Rect::from_min_max(canvas.min, Pos2::new(700.0, 600.0));
        let pan = map.pan_to(spot, canvas, view, 2.0);
        let middle = canvas.center() + pan + Vec2::new(300.0, 100.0) * 2.0;
        assert!((middle - view.center()).length() < 0.01);
    }
}
