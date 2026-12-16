//! Layered layout for the box-and-arrow diagrams (flowcharts, class, state,
//! entity and requirement diagrams), written for Note Lab.
//!
//! Groups (subgraphs, namespaces, composite states) are laid out as blocks:
//! each group's members are laid out on their own first, and the group then
//! takes part in its parent's layout as one box of that size. Groups can
//! therefore never overlap anything outside them.
//!
//! Inside a block, the classic layered steps run on its items:
//!
//! 1. ranks: cycles are broken by reversing the edges a depth-first walk
//!    finds going back, then each item gets the longest path from a source;
//! 2. edges that span several ranks get a placeholder in every rank between
//!    (a labelled edge's middle placeholder is its label), and an edge that
//!    leaves the block gets a corridor of placeholders to the block's side;
//! 3. a fixed number of barycentre sweeps order each rank, keeping the
//!    order with the fewest crossings;
//! 4. each rank is placed across by a weighted least-squares fit to its
//!    neighbours that keeps the order and the gaps (pool-adjacent-violators);
//! 5. ranks are placed along the flow with room for labels and elbows.
//!
//! An edge's line then follows its placeholders through the free space
//! between ranks, so it never crosses a box, and starts and ends on its
//! nodes' borders. Lines are drawn as smooth curves or as elbows on tracks
//! that keep parallel runs apart.
//!
//! Every step is bounded: placeholders are capped (`MAX_DUMMIES`), sweeps and
//! passes are fixed in number, and each is near-linear in the block's size.
use super::egui::{pos2, vec2, Pos2, Rect, Vec2};
use super::{Dir, Shape, MAX_DEPTH};
use std::collections::HashMap;

/// Most placeholders over all blocks; edges past it are drawn straight.
pub(crate) const MAX_DUMMIES: usize = 6000;
const SWEEPS: usize = 8;
const PASSES: usize = 6;
/// Room around the whole drawing.
pub(crate) const MARGIN: f32 = 12.0;
/// Room inside a group's box around its members.
const PAD: f32 = 14.0;
/// How far a self loop reaches out of its node.
const LOOP: f32 = 24.0;
/// The across size of an edge's placeholder: parallel edges keep this apart.
const LANE: f32 = 10.0;
/// mm-polish: extra room between an edge on a group's outer lane and the
/// group's border.
const CLEAR: f32 = 12.0;
/// mm-polish: work allowed for the transpose and straightening passes.
const BUDGET: usize = 400_000;

/// mm-polish: crossings between the edges of `u` and `v` (in that order)
/// toward one neighbouring rank.
fn pair_crossings(nu: &[usize], nv: &[usize], at: &[usize], work: &mut usize) -> usize {
    let mut c = 0;
    for &a in nu {
        for &b in nv {
            *work += 1;
            if at[a] > at[b] {
                c += 1;
            }
        }
    }
    c
}

/// mm-polish: swap neighbours in a rank while that lowers the crossings
/// with the ranks above and below (a fixed number of rounds, within
/// `BUDGET`). Pinned entries (notes and their hosts) stay.
fn transpose(
    layers: &mut [Vec<usize>],
    ups: &[Vec<usize>],
    downs: &[Vec<usize>],
    at: &mut [usize],
    pinned: &[bool],
) {
    let mut work = 0usize;
    for _round in 0..4 {
        let mut improved = false;
        for r in 0..layers.len() {
            let len = layers[r].len();
            for i in 0..len.saturating_sub(1) {
                if work > BUDGET {
                    return;
                }
                let (u, v) = (layers[r][i], layers[r][i + 1]);
                if pinned[u] || pinned[v] {
                    continue;
                }
                let before = pair_crossings(&ups[u], &ups[v], at, &mut work)
                    + pair_crossings(&downs[u], &downs[v], at, &mut work);
                let after = pair_crossings(&ups[v], &ups[u], at, &mut work)
                    + pair_crossings(&downs[v], &downs[u], at, &mut work);
                if after < before {
                    layers[r].swap(i, i + 1);
                    at[u] = i + 1;
                    at[v] = i;
                    improved = true;
                }
            }
        }
        if !improved {
            break;
        }
    }
}

/// mm-polish: move entries onto a neighbour's line (above or below) when
/// their rank has room and more of their edges become straight, a fixed
/// number of rounds within `BUDGET`. `sep` is the least distance between
/// two neighbours in a rank.
fn straighten(
    layers: &[Vec<usize>],
    ups: &[Vec<usize>],
    downs: &[Vec<usize>],
    pos: &mut [f32],
    sep: &dyn Fn(usize, usize) -> f32,
    sides: &[Option<(usize, bool)>],
) {
    const STRAIGHT: f32 = 0.75;
    let mut work = 0usize;
    for round in 0..6 {
        let mut moved = false;
        let order: Vec<usize> = if round % 2 == 0 {
            (0..layers.len()).collect()
        } else {
            (0..layers.len()).rev().collect()
        };
        for r in order {
            let layer = &layers[r];
            for (k, &e) in layer.iter().enumerate() {
                if work > BUDGET {
                    return;
                }
                if sides[e].is_some() {
                    continue;
                }
                let lo = if k > 0 {
                    pos[layer[k - 1]] + sep(layer[k - 1], e)
                } else {
                    f32::NEG_INFINITY
                };
                let hi = if k + 1 < layer.len() {
                    pos[layer[k + 1]] - sep(e, layer[k + 1])
                } else {
                    f32::INFINITY
                };
                let near: Vec<usize> = ups[e].iter().chain(downs[e].iter()).copied().collect();
                if near.is_empty() || lo > hi {
                    continue;
                }
                // It may line up with its only parent, or its only child: a
                // node with several children stays centred over them, and
                // one with several parents among them.
                let mut targets: Vec<usize> = Vec::with_capacity(2);
                if ups[e].len() == 1 {
                    targets.push(ups[e][0]);
                }
                if downs[e].len() == 1 && ups[e].len() <= 1 {
                    targets.push(downs[e][0]);
                }
                let score = |x: f32, work: &mut usize| -> (usize, f32) {
                    let mut straight = 0;
                    let mut off = 0.0;
                    for &u in &near {
                        *work += 1;
                        let d = (pos[u] - x).abs();
                        if d < STRAIGHT {
                            straight += 1;
                        }
                        off += d.min(200.0);
                    }
                    (straight, off)
                };
                let now = score(pos[e], &mut work);
                let mut best = (pos[e], now);
                for &u in &targets {
                    let x = pos[u];
                    if x < lo - 0.01 || x > hi + 0.01 {
                        continue;
                    }
                    let s = score(x, &mut work);
                    let better = s.0 > best.1 .0 || (s.0 == best.1 .0 && s.1 + 1.0 < best.1 .1);
                    if better {
                        best = (x, s);
                    }
                }
                if (best.0 - pos[e]).abs() > 0.01 && best.1 .0 > now.0 {
                    pos[e] = best.0;
                    moved = true;
                }
            }
        }
        if !moved {
            break;
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum End {
    Node(usize),
    Cluster(usize),
}

#[derive(Clone, Debug)]
pub(crate) struct GNode {
    pub size: Vec2,
    pub cluster: Option<usize>,
    pub shape: Shape,
    /// Kept beside another node of its group in the same rank (a note):
    /// the host, and whether after it (right or below) or before it.
    pub beside: Option<(usize, bool)>,
}
#[derive(Clone, Debug)]
pub(crate) struct GCluster {
    pub parent: Option<usize>,
    /// The title's size; zero for none.
    pub title: Vec2,
    pub dir: Option<Dir>,
}
#[derive(Clone, Debug)]
pub(crate) struct GEdge {
    pub from: End,
    pub to: End,
    pub label: Option<Vec2>,
}
#[derive(Clone, Debug)]
pub(crate) struct Graph {
    pub dir: Dir,
    pub nodes: Vec<GNode>,
    pub clusters: Vec<GCluster>,
    pub edges: Vec<GEdge>,
    /// Space between neighbours in a rank.
    pub node_gap: f32,
    /// Space between ranks.
    pub rank_gap: f32,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Style {
    Curved,
    Orthogonal,
    /// mm-polish: straight segments between the waypoints
    /// (`curve: linear`).
    Linear,
}

/// mm-polish: per-edge settings beyond `GEdge`: how many ranks an edge
/// spans at least (`--->` is 2) and its own line style. Missing entries
/// keep the defaults (1 and the layout's style).
#[derive(Clone, Debug, Default)]
pub(crate) struct Extras {
    pub minlen: Vec<usize>,
    pub styles: Vec<Option<Style>>,
    /// mm-polish: `(a, b, after)`: node `b` shares node `a`'s rank, right
    /// of it (below it, left to right) when `after`, else left (above).
    /// Edges between the two are straight; both keep their other edges.
    /// Pairs across groups, chains of pairs and nodes kept beside a note
    /// host are skipped.
    pub same_rank: Vec<(usize, usize, bool)>,
}

/// Where everything went, in diagram points with the origin at the top left.
#[derive(Clone, Debug, Default)]
pub(crate) struct Laid {
    pub nodes: Vec<Rect>,
    pub clusters: Vec<Option<Rect>>,
    /// Each edge's line from its source's border to its target's (empty for
    /// an edge that cannot be drawn; one between a group and its own member
    /// runs from the member to the group's nearest side).
    pub lines: Vec<Vec<Pos2>>,
    /// Each labelled edge's label centre.
    pub labels: Vec<Option<Pos2>>,
    pub size: Vec2,
}

/// fin2: move node `n` by `by` once laid out: a line that ends on it bends
/// toward it (moved along its length; the whole line when both ends are
/// on it), its label follows halfway, and the groups holding it grow to
/// keep it inside.
pub(crate) fn shift_node(laid: &mut Laid, graph: &Graph, n: usize, by: Vec2) {
    if n >= laid.nodes.len() || !by.is_finite() {
        return;
    }
    laid.nodes[n] = laid.nodes[n].translate(by);
    for (k, e) in graph.edges.iter().enumerate() {
        let from = matches!(e.from, End::Node(i) if i == n);
        let to = matches!(e.to, End::Node(i) if i == n);
        if !from && !to {
            continue;
        }
        if let Some(line) = laid.lines.get_mut(k) {
            let mut run = vec![0.0f32];
            for w in line.windows(2) {
                let last = *run.last().unwrap_or(&0.0);
                run.push(last + w[0].distance(w[1]));
            }
            let total = run.last().copied().unwrap_or(0.0).max(1e-3);
            for (p, d) in line.iter_mut().zip(&run) {
                let t = d / total;
                let w = match (from, to) {
                    (true, true) => 1.0,
                    (false, true) => t,
                    _ => 1.0 - t,
                };
                *p += by * w;
            }
        }
        if let Some(Some(l)) = laid.labels.get_mut(k) {
            *l += by * if from && to { 1.0 } else { 0.5 };
        }
    }
    let mut group = graph.nodes.get(n).and_then(|g| g.cluster);
    let mut guard = 0;
    while let Some(g) = group {
        if let Some(Some(r)) = laid.clusters.get_mut(g) {
            *r = r.union(laid.nodes[n].expand(PAD));
        }
        group = graph.clusters.get(g).and_then(|c| c.parent);
        guard += 1;
        if guard > 64 {
            break;
        }
    }
    let r = laid.nodes[n];
    laid.size.x = laid.size.x.max(r.right() + MARGIN);
    laid.size.y = laid.size.y.max(r.bottom() + MARGIN);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Item {
    Node(usize),
    Cluster(usize),
}
#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    Item(Item),
    Dummy,
    Label,
}
#[derive(Clone, Debug)]
struct Entry {
    kind: Kind,
    rank: usize,
    across: f32,
    along: f32,
    pos: f32,
}
#[derive(Clone, Debug)]
struct Block {
    dir: Dir,
    entries: Vec<Entry>,
    layers: Vec<Vec<usize>>,
    /// Each rank's start and size along the flow.
    band: Vec<(f32, f32)>,
    /// Content size (across, along).
    size: (f32, f32),
    /// Where the content sits on the page, and its size there.
    origin: Pos2,
    abs: Vec2,
}
impl Block {
    fn new(dir: Dir) -> Self {
        Self {
            dir,
            entries: Vec::new(),
            layers: Vec::new(),
            band: Vec::new(),
            size: (0.0, 0.0),
            origin: Pos2::ZERO,
            abs: Vec2::ZERO,
        }
    }
    fn to_abs(&self, across: f32, along: f32) -> Pos2 {
        let (o, s) = (self.origin, self.abs);
        match self.dir {
            Dir::Down => pos2(o.x + across, o.y + along),
            Dir::Up => pos2(o.x + across, o.y + s.y - along),
            Dir::Right => pos2(o.x + along, o.y + across),
            Dir::Left => pos2(o.x + s.x - along, o.y + across),
        }
    }
    fn center(&self, e: usize) -> Pos2 {
        let en = &self.entries[e];
        let (start, size) = self.band.get(en.rank).copied().unwrap_or((0.0, 0.0));
        self.to_abs(en.pos, start + size / 2.0)
    }
}

fn vertical(dir: Dir) -> bool {
    matches!(dir, Dir::Down | Dir::Up)
}
/// A size as (across, along) for a flow direction.
fn split(dir: Dir, s: Vec2) -> (f32, f32) {
    if vertical(dir) {
        (s.x, s.y)
    } else {
        (s.y, s.x)
    }
}
fn join(dir: Dir, across: f32, along: f32) -> Vec2 {
    if vertical(dir) {
        vec2(across, along)
    } else {
        vec2(along, across)
    }
}
/// Page point to route space (across, along), where "along" grows down the flow.
fn to_route(dir: Dir, p: Pos2) -> (f32, f32) {
    match dir {
        Dir::Down => (p.x, p.y),
        Dir::Up => (p.x, -p.y),
        Dir::Right => (p.y, p.x),
        Dir::Left => (p.y, -p.x),
    }
}
fn from_route(dir: Dir, a: f32, l: f32) -> Pos2 {
    match dir {
        Dir::Down => pos2(a, l),
        Dir::Up => pos2(a, -l),
        Dir::Right => pos2(l, a),
        Dir::Left => pos2(-l, a),
    }
}

/// The point on a box's border on the line from its centre toward `toward`.
pub(crate) fn border(rect: Rect, shape: Shape, toward: Pos2) -> Pos2 {
    let c = rect.center();
    let d = toward - c;
    if d.length_sq() < 1e-6 {
        return c;
    }
    let (hw, hh) = (rect.width() / 2.0, rect.height() / 2.0);
    let t = match shape {
        Shape::Circle => hw.min(hh) / d.length(),
        Shape::Diamond => 1.0 / (d.x.abs() / hw.max(1e-3) + d.y.abs() / hh.max(1e-3)),
        _ => (hw / d.x.abs().max(1e-6)).min(hh / d.y.abs().max(1e-6)),
    };
    c + d * t.min(1.0)
}

/// How far a shape reaches along the flow from its centre, at `off` across
/// from the centre (`half` is its half size across and along).
fn reach(shape: Shape, half: (f32, f32), off: f32) -> f32 {
    let (ha, hl) = half;
    let o = off.abs().min(ha);
    match shape {
        Shape::Circle => {
            let r = ha.min(hl);
            (r * r - o.min(r) * o.min(r)).max(0.0).sqrt()
        }
        Shape::Diamond => hl * (1.0 - o / ha.max(1e-3)).max(0.0),
        Shape::Hexagon => {
            let k = (hl * 0.8).min(ha * 0.4).max(1e-3);
            if o <= ha - k {
                hl
            } else {
                hl * ((ha - o) / k).clamp(0.0, 1.0)
            }
        }
        _ => hl,
    }
}

/// Centres for a row kept in order, each as near its wish as the gaps
/// allow (weighted least squares; pool-adjacent-violators).
fn settle(want: &[f32], weight: &[f32], sep: &[f32]) -> Vec<f32> {
    let n = want.len();
    let mut off = vec![0f32; n];
    for i in 1..n {
        off[i] = off[i - 1] + sep[i - 1];
    }
    let mut pools: Vec<(f32, f32, usize)> = Vec::with_capacity(n);
    for i in 0..n {
        let w = weight[i].max(1e-3);
        pools.push((w, w * (want[i] - off[i]), 1));
        while pools.len() >= 2 {
            let (w2, s2, c2) = pools[pools.len() - 1];
            let (w1, s1, c1) = pools[pools.len() - 2];
            if s1 / w1 > s2 / w2 {
                pools.pop();
                *pools.last_mut().unwrap() = (w1 + w2, s1 + s2, c1 + c2);
            } else {
                break;
            }
        }
    }
    let mut out = Vec::with_capacity(n);
    let mut i = 0;
    for (w, s, c) in pools {
        for _ in 0..c {
            out.push(s / w + off[i]);
            i += 1;
        }
    }
    out
}

/// Crossings between neighbouring ranks (inversions, counted with a
/// Fenwick tree).
fn crossings(layers: &[Vec<usize>], down: &[Vec<usize>], at: &[usize]) -> usize {
    let mut total = 0;
    let mut pairs: Vec<(usize, usize)> = Vec::new();
    for r in 0..layers.len().saturating_sub(1) {
        pairs.clear();
        for &u in &layers[r] {
            for &v in &down[u] {
                pairs.push((at[u], at[v]));
            }
        }
        pairs.sort_unstable();
        // Past the placeholder limit an edge may skip ranks, so its end's
        // position can belong to a longer rank than the next one.
        let n = pairs
            .iter()
            .map(|&(_, q)| q + 1)
            .max()
            .unwrap_or(0)
            .max(layers[r + 1].len());
        let mut bit = vec![0usize; n + 2];
        for (i, &(_, q)) in pairs.iter().enumerate() {
            let mut s = 0;
            let mut k = q + 1;
            while k > 0 {
                s += bit[k];
                k &= k - 1;
            }
            total += i - s;
            let mut k = q + 1;
            while k <= n {
                bit[k] += 1;
                k += k & k.wrapping_neg();
            }
        }
    }
    total
}

fn cubic(p0: Pos2, p1: Pos2, p2: Pos2, p3: Pos2, steps: usize, out: &mut Vec<Pos2>) {
    for i in 1..=steps {
        let t = i as f32 / steps as f32;
        let u = 1.0 - t;
        let p = p0.to_vec2() * (u * u * u)
            + p1.to_vec2() * (3.0 * u * u * t)
            + p2.to_vec2() * (3.0 * u * t * t)
            + p3.to_vec2() * (t * t * t);
        out.push(p.to_pos2());
    }
}

/// A waypoint of an edge's route, resolved once everything is placed.
#[derive(Clone, Copy, Debug)]
enum Wp {
    /// Leaving an item on its far side (down the flow).
    Out { item: Item },
    /// Entering an item on its near side.
    In { item: Item },
    /// A rank's far or near boundary, straight on from the inner neighbour.
    Band {
        block: usize,
        rank: usize,
        far: bool,
    },
    /// Through a placeholder: its rank's near or far boundary.
    Pass {
        block: usize,
        entry: usize,
        far: bool,
    },
}

enum Class {
    Skip,
    SelfLoop(usize),
    Flat(usize, usize),
    Level {
        level: usize,
        a: Item,
        b: Item,
        ia: usize,
        ib: usize,
    },
}

/// Lay out `g`, drawing its edges in `style`.
pub(crate) fn layout(g: &Graph, style: Style) -> Laid {
    layout_with(g, style, &Extras::default())
}

/// mm-polish: `layout` with per-edge lengths and styles.
pub(crate) fn layout_with(g: &Graph, style: Style, extras: &Extras) -> Laid {
    let edge_len = |e: usize| extras.minlen.get(e).copied().unwrap_or(1).clamp(1, 8);
    let edge_style = |e: usize| extras.styles.get(e).copied().flatten().unwrap_or(style);
    let any_orthogonal =
        style == Style::Orthogonal || extras.styles.iter().any(|s| *s == Some(Style::Orthogonal));
    let nn = g.nodes.len();
    let nc = g.clusters.len();
    // Group parents, cut where they would loop or nest too deep.
    let mut parent: Vec<Option<usize>> = g
        .clusters
        .iter()
        .map(|c| c.parent.filter(|&p| p < nc))
        .collect();
    for c in 0..nc {
        let mut seen = 0;
        let mut p = parent[c];
        while let Some(q) = p {
            seen += 1;
            if q == c || seen > MAX_DEPTH {
                parent[c] = None;
                break;
            }
            p = parent[q];
        }
    }
    let blk = |c: Option<usize>| c.map_or(0, |c| c + 1);
    let node_cluster: Vec<Option<usize>> = g
        .nodes
        .iter()
        .map(|n| n.cluster.filter(|&c| c < nc))
        .collect();
    let nb = nc + 1;
    let up = |b: usize| -> usize {
        if b == 0 {
            0
        } else {
            blk(parent[b - 1])
        }
    };
    let depth: Vec<usize> = (0..nb)
        .map(|b| {
            let (mut b, mut d) = (b, 0);
            while b != 0 && d <= MAX_DEPTH + 1 {
                b = up(b);
                d += 1;
            }
            d
        })
        .collect();
    let chain = |e: End| -> Vec<(usize, Item)> {
        let (mut b, mut item) = match e {
            End::Node(v) => (blk(node_cluster[v]), Item::Node(v)),
            End::Cluster(c) => (blk(parent[c]), Item::Cluster(c)),
        };
        let mut out = vec![(b, item)];
        while b != 0 && out.len() <= MAX_DEPTH + 2 {
            item = Item::Cluster(b - 1);
            b = up(b);
            out.push((b, item));
        }
        out
    };
    let valid = |e: End| match e {
        End::Node(v) => v < nn,
        End::Cluster(c) => c < nc,
    };
    // Notes kept beside their host.
    let beside: Vec<Option<(usize, bool)>> = (0..nn)
        .map(|v| {
            g.nodes[v].beside.filter(|&(h, _)| {
                h < nn
                    && h != v
                    && node_cluster[h] == node_cluster[v]
                    && g.nodes[h].beside.is_none()
            })
        })
        .collect();
    // mm-polish: nodes pinned to another's rank (`Extras::same_rank`).
    let mut pinned: Vec<Option<(usize, bool)>> = vec![None; nn];
    for &(a, b, after) in extras.same_rank.iter().take(nn) {
        if a < nn
            && b < nn
            && a != b
            && node_cluster[a] == node_cluster[b]
            && beside[a].is_none()
            && beside[b].is_none()
            && pinned[a].is_none()
            && pinned[b].is_none()
            && !pinned.iter().any(|p| p.is_some_and(|(h, _)| h == b))
        {
            pinned[b] = Some((a, after));
        }
    }
    let pin_room: Vec<f32> = (0..nn)
        .map(|v| {
            let Some((h, _)) = pinned[v] else {
                return 0.0;
            };
            let host_dir = g.dir;
            let label = g
                .edges
                .iter()
                .filter(|e| {
                    matches!((e.from, e.to), (End::Node(x), End::Node(y)) if (x == v && y == h) || (x == h && y == v))
                })
                .filter_map(|e| e.label)
                .map(|s| split(host_dir, s).1.max(split(host_dir, s).0) + 16.0)
                .fold(0.0, f32::max);
            (g.node_gap * 1.5).max(label + 24.0)
        })
        .collect();
    let mut has_loop = vec![false; nn];
    let mut chains: Vec<(Vec<(usize, Item)>, Vec<(usize, Item)>)> =
        Vec::with_capacity(g.edges.len());
    let classes: Vec<Class> = g
        .edges
        .iter()
        .map(|e| {
            chains.push((Vec::new(), Vec::new()));
            if !valid(e.from) || !valid(e.to) {
                return Class::Skip;
            }
            if let (End::Node(a), End::Node(b)) = (e.from, e.to) {
                if a == b {
                    has_loop[a] = true;
                    return Class::SelfLoop(a);
                }
                if beside[a].is_some_and(|(h, _)| h == b)
                    || beside[b].is_some_and(|(h, _)| h == a)
                    || pinned[a].is_some_and(|(h, _)| h == b)
                    || pinned[b].is_some_and(|(h, _)| h == a)
                {
                    return Class::Flat(a, b);
                }
            }
            let (cf, ct) = (chain(e.from), chain(e.to));
            let mut found = None;
            for (i, (bf, _)) in cf.iter().enumerate() {
                if let Some(j) = ct.iter().position(|(bt, _)| bt == bf) {
                    found = Some((i, j));
                    break;
                }
            }
            let Some((i, j)) = found else {
                return Class::Skip;
            };
            let (a, b) = (cf[i].1, ct[j].1);
            if a == b {
                return Class::Skip;
            }
            let level = cf[i].0;
            let side = |x: Item| matches!(x, Item::Node(v) if beside[v].is_some());
            let class = if side(a) || side(b) {
                match (e.from, e.to) {
                    (End::Node(p), End::Node(q)) => Class::Flat(p, q),
                    _ => Class::Skip,
                }
            } else {
                Class::Level {
                    level,
                    a,
                    b,
                    ia: i,
                    ib: j,
                }
            };
            *chains.last_mut().unwrap() = (cf, ct);
            class
        })
        .collect();
    // Groups with edges to the outside follow their parent's direction.
    let mut external = vec![false; nc];
    for (e, class) in classes.iter().enumerate() {
        if let Class::Level { ia, ib, .. } = class {
            let (cf, ct) = &chains[e];
            for &(b, _) in cf[..*ia].iter().chain(ct[..*ib].iter()) {
                if b > 0 {
                    external[b - 1] = true;
                }
            }
        }
    }
    let mut by_depth: Vec<usize> = (0..nb).collect();
    by_depth.sort_by_key(|&b| (depth[b], b));
    let mut dirs = vec![g.dir; nb];
    for &b in &by_depth {
        if b > 0 {
            let p = dirs[up(b)];
            dirs[b] = if external[b - 1] {
                p
            } else {
                g.clusters[b - 1].dir.unwrap_or(p)
            };
        }
    }
    // Each block's items, in order of first appearance.
    let mut first = vec![usize::MAX; nc];
    for v in 0..nn {
        let mut c = node_cluster[v];
        let mut guard = 0;
        while let Some(k) = c {
            first[k] = first[k].min(v);
            c = parent[k];
            guard += 1;
            if guard > MAX_DEPTH + 1 {
                break;
            }
        }
    }
    let mut items: Vec<Vec<Item>> = vec![Vec::new(); nb];
    let mut keyed: Vec<(usize, usize, Item)> = Vec::with_capacity(nn + nc);
    for v in 0..nn {
        keyed.push((v, 0, Item::Node(v)));
    }
    for c in 0..nc {
        keyed.push((first[c], 1, Item::Cluster(c)));
    }
    keyed.sort_by_key(|k| (k.0, k.1));
    let mut local: HashMap<Item, usize> = HashMap::with_capacity(nn + nc);
    for (_, _, item) in keyed {
        let b = match item {
            Item::Node(v) => blk(node_cluster[v]),
            Item::Cluster(c) => blk(parent[c]),
        };
        local.insert(item, items[b].len());
        items[b].push(item);
    }
    let mut level_edges: Vec<Vec<usize>> = vec![Vec::new(); nb];
    for (e, class) in classes.iter().enumerate() {
        if let Class::Level { level, .. } = class {
            level_edges[*level].push(e);
        }
    }
    // Ranks per block.
    let mut rank_of: HashMap<Item, usize> = HashMap::with_capacity(nn + nc);
    let mut reversed = vec![false; g.edges.len()];
    let mut doubled = vec![false; nb];
    for b in 0..nb {
        let k = items[b].len();
        let dbl = level_edges[b].iter().any(|&e| g.edges[e].label.is_some());
        doubled[b] = dbl;
        let minlen = if dbl { 2 } else { 1 };
        // mm-polish: a pinned node ranks as its host (one node for ranking).
        let rep = |v: usize| -> usize {
            match items[b][v] {
                Item::Node(n) => pinned[n].map_or(v, |(h, _)| local[&Item::Node(h)]),
                _ => v,
            }
        };
        let mut out: Vec<Vec<(usize, usize)>> = vec![Vec::new(); k];
        for &e in &level_edges[b] {
            if let Class::Level { a, b: bb, .. } = classes[e] {
                let (x, y) = (rep(local[&a]), rep(local[&bb]));
                if x != y {
                    out[x].push((y, e));
                }
            }
        }
        // Back edges by an iterative depth-first walk.
        let mut state = vec![0u8; k];
        for root in 0..k {
            if state[root] != 0 {
                continue;
            }
            let mut stack = vec![(root, 0usize)];
            state[root] = 1;
            while let Some((v, i)) = stack.pop() {
                if i < out[v].len() {
                    stack.push((v, i + 1));
                    let (w, e) = out[v][i];
                    match state[w] {
                        0 => {
                            state[w] = 1;
                            stack.push((w, 0));
                        }
                        1 => reversed[e] = true,
                        _ => {}
                    }
                } else {
                    state[v] = 2;
                }
            }
        }
        // mm-polish: each edge spans at least its own length.
        let mut fwd: Vec<Vec<(usize, usize)>> = vec![Vec::new(); k];
        let mut indeg = vec![0usize; k];
        for (v, targets) in out.iter().enumerate() {
            for &(w, e) in targets {
                let (x, y) = if reversed[e] { (w, v) } else { (v, w) };
                fwd[x].push((y, minlen * edge_len(e)));
                indeg[y] += 1;
            }
        }
        let mut rank = vec![0usize; k];
        let mut queue: std::collections::VecDeque<usize> =
            (0..k).filter(|&v| indeg[v] == 0).collect();
        let mut topo = Vec::with_capacity(k);
        while let Some(v) = queue.pop_front() {
            topo.push(v);
            for &(w, len) in &fwd[v] {
                rank[w] = rank[w].max(rank[v] + len);
                indeg[w] -= 1;
                if indeg[w] == 0 {
                    queue.push_back(w);
                }
            }
        }
        // Sources sit just above their nearest successor.
        let mut has_in = vec![false; k];
        for targets in &fwd {
            for &(w, _) in targets {
                has_in[w] = true;
            }
        }
        for &v in topo.iter().rev() {
            if !has_in[v] && !fwd[v].is_empty() {
                let near = fwd[v]
                    .iter()
                    .map(|&(w, len)| rank[w].saturating_sub(len))
                    .min()
                    .unwrap_or(rank[v]);
                rank[v] = near.max(rank[v]);
            }
        }
        for v in 0..k {
            rank[v] = rank[rep(v)];
        }
        let low = (0..k)
            .filter(|&v| !matches!(items[b][v], Item::Node(n) if beside[n].is_some()))
            .map(|v| rank[v])
            .min()
            .unwrap_or(0);
        let low = if dbl { low - low % 2 } else { low };
        for v in 0..k {
            rank[v] -= low.min(rank[v]);
        }
        for (v, item) in items[b].iter().enumerate() {
            rank_of.insert(*item, rank[v]);
        }
        for item in &items[b] {
            if let Item::Node(n) = item {
                if let Some((h, _)) = beside[*n] {
                    let r = rank_of[&Item::Node(h)];
                    rank_of.insert(*item, r);
                }
            }
        }
    }
    // Corridors: an edge leaving a block runs to that block's side.
    // mm-polish: one corridor per edge (not per item), so edges leaving or
    // entering a group run in lanes of their own and fan out.
    let mut corridor_keys: Vec<Vec<(Item, bool, usize)>> = vec![Vec::new(); nb];
    let mut sides: Vec<(Vec<(usize, Item)>, Vec<(usize, Item)>)> =
        vec![(Vec::new(), Vec::new()); g.edges.len()];
    for (e, class) in classes.iter().enumerate() {
        if let Class::Level { ia, ib, .. } = class {
            let (cf, ct) = &chains[e];
            let (tail, head) = if reversed[e] {
                (&ct[..=*ib], &cf[..=*ia])
            } else {
                (&cf[..=*ia], &ct[..=*ib])
            };
            for &(b, item) in &tail[..tail.len() - 1] {
                if !corridor_keys[b].contains(&(item, true, e)) {
                    corridor_keys[b].push((item, true, e));
                }
            }
            for &(b, item) in &head[..head.len() - 1] {
                if !corridor_keys[b].contains(&(item, false, e)) {
                    corridor_keys[b].push((item, false, e));
                }
            }
            sides[e] = (tail.to_vec(), head.to_vec());
        }
    }
    // Lay out blocks, innermost first.
    let mut blocks: Vec<Block> = (0..nb).map(|b| Block::new(dirs[b])).collect();
    let mut boxes: Vec<Vec2> = vec![Vec2::ZERO; nc];
    let mut chain_entries: Vec<Vec<usize>> = vec![Vec::new(); g.edges.len()];
    let mut corridors: HashMap<(usize, Item, bool, usize), Vec<usize>> = HashMap::new();
    let mut dummies = 0usize;
    for &b in by_depth.iter().rev() {
        let dir = dirs[b];
        let mut block = Block::new(dir);
        let k = items[b].len();
        for item in &items[b] {
            let size = match item {
                Item::Node(v) => {
                    let (a, l) = split(dir, g.nodes[*v].size);
                    (a + if has_loop[*v] { 2.0 * LOOP } else { 0.0 }, l)
                }
                Item::Cluster(c) => split(dir, boxes[*c]),
            };
            block.entries.push(Entry {
                kind: Kind::Item(*item),
                rank: rank_of[item],
                across: size.0.max(1.0),
                along: size.1.max(1.0),
                pos: 0.0,
            });
        }
        let top = block.entries.iter().map(|e| e.rank).max().unwrap_or(0);
        let mut links: Vec<(usize, usize)> = Vec::new();
        let add = |block: &mut Block, kind: Kind, rank: usize, size: (f32, f32)| -> usize {
            block.entries.push(Entry {
                kind,
                rank,
                across: size.0,
                along: size.1,
                pos: 0.0,
            });
            block.entries.len() - 1
        };
        for &e in &level_edges[b] {
            let Class::Level { a, b: bb, .. } = classes[e] else {
                continue;
            };
            let (x, y) = if reversed[e] { (bb, a) } else { (a, bb) };
            let (ex, ey) = (local[&x], local[&y]);
            let (rx, ry) = (block.entries[ex].rank, block.entries[ey].rank);
            if ry <= rx + 1 || dummies + (ry - rx) > MAX_DUMMIES {
                links.push((ex, ey));
                continue;
            }
            let label_rank = rx + (ry - rx) / 2;
            let mut prev = ex;
            for r in rx + 1..ry {
                let entry = match g.edges[e].label {
                    Some(s) if r == label_rank => {
                        let (a, l) = split(dir, s);
                        add(&mut block, Kind::Label, r, (a + 10.0, l + 6.0))
                    }
                    _ => add(&mut block, Kind::Dummy, r, (LANE, 0.0)),
                };
                dummies += 1;
                chain_entries[e].push(entry);
                links.push((prev, entry));
                prev = entry;
            }
            links.push((prev, ey));
        }
        for &(item, tail, edge) in &corridor_keys[b] {
            let i = local[&item];
            let r = block.entries[i].rank;
            let ranks: Vec<usize> = if tail {
                (r + 1..=top).collect()
            } else {
                (0..r).rev().collect()
            };
            if dummies + ranks.len() > MAX_DUMMIES {
                corridors.insert((b, item, tail, edge), Vec::new());
                continue;
            }
            let mut list = Vec::with_capacity(ranks.len());
            let mut prev = i;
            for rr in ranks {
                let d = add(&mut block, Kind::Dummy, rr, (LANE, 0.0));
                dummies += 1;
                links.push(if tail { (prev, d) } else { (d, prev) });
                list.push(d);
                prev = d;
            }
            corridors.insert((b, item, tail, edge), list);
        }
        let n = block.entries.len();
        let mut ups: Vec<Vec<usize>> = vec![Vec::new(); n];
        let mut downs: Vec<Vec<usize>> = vec![Vec::new(); n];
        for &(u, v) in &links {
            if block.entries[u].rank < block.entries[v].rank {
                downs[u].push(v);
                ups[v].push(u);
            }
        }
        let mut layers: Vec<Vec<usize>> = vec![Vec::new(); if n == 0 { 0 } else { top + 1 }];
        for (i, en) in block.entries.iter().enumerate() {
            layers[en.rank].push(i);
        }
        // Beside notes stay next to their hosts.
        let side_of = |i: usize| -> Option<(usize, bool)> {
            match block.entries.get(i)?.kind {
                Kind::Item(Item::Node(v)) if i < k => beside[v]
                    .or(pinned[v])
                    .map(|(h, after)| (local[&Item::Node(h)], after)),
                _ => None,
            }
        };
        let sides_of: Vec<Option<(usize, bool)>> = (0..n).map(side_of).collect();
        let keep_beside = |layer: &mut Vec<usize>| {
            if !layer.iter().any(|&i| sides_of[i].is_some()) {
                return;
            }
            let notes: Vec<usize> = layer
                .iter()
                .copied()
                .filter(|&i| sides_of[i].is_some())
                .collect();
            layer.retain(|&i| sides_of[i].is_none());
            for note in notes {
                let (host, after) = sides_of[note].unwrap();
                let at = layer
                    .iter()
                    .position(|&i| i == host)
                    .map_or(layer.len(), |p| if after { p + 1 } else { p });
                layer.insert(at, note);
            }
        };
        for layer in &mut layers {
            keep_beside(layer);
        }
        // Order each rank: barycentre sweeps, keeping the best.
        let mut at = vec![0usize; n];
        let index = |layers: &[Vec<usize>], at: &mut Vec<usize>| {
            for layer in layers {
                for (i, &e) in layer.iter().enumerate() {
                    at[e] = i;
                }
            }
        };
        index(&layers, &mut at);
        let mut best = layers.clone();
        let mut best_c = crossings(&layers, &downs, &at);
        for sweep in 0..SWEEPS {
            if best_c == 0 {
                break;
            }
            let down = sweep % 2 == 0;
            let order: Vec<usize> = if down {
                (1..layers.len()).collect()
            } else {
                (0..layers.len().saturating_sub(1)).rev().collect()
            };
            for r in order {
                let mut keyed: Vec<(f32, usize, usize)> = layers[r]
                    .iter()
                    .map(|&e| {
                        let near = if down { &ups[e] } else { &downs[e] };
                        let bary = if near.is_empty() {
                            at[e] as f32
                        } else {
                            near.iter().map(|&u| at[u] as f32).sum::<f32>() / near.len() as f32
                        };
                        (bary, at[e], e)
                    })
                    .collect();
                keyed.sort_by(|x, y| x.0.total_cmp(&y.0).then(x.1.cmp(&y.1)));
                layers[r] = keyed.into_iter().map(|(_, _, e)| e).collect();
                keep_beside(&mut layers[r]);
                for (i, &e) in layers[r].iter().enumerate() {
                    at[e] = i;
                }
            }
            let c = crossings(&layers, &downs, &at);
            if c < best_c {
                best_c = c;
                best = layers.clone();
            }
        }
        layers = best;
        index(&layers, &mut at);
        // mm-polish: a bounded transpose sweep — neighbours in a rank swap
        // when that removes crossings with the ranks on both sides.
        if best_c > 0 {
            let pinned: Vec<bool> = (0..n)
                .map(|i| {
                    sides_of[i].is_some() || sides_of.iter().any(|s| s.is_some_and(|(h, _)| h == i))
                })
                .collect();
            transpose(&mut layers, &ups, &downs, &mut at, &pinned);
        }
        // Across: settle each rank toward its neighbours.
        let gap = |x: usize, y: usize| -> f32 {
            let item = |i: usize| matches!(block.entries[i].kind, Kind::Item(_) | Kind::Label);
            match (item(x), item(y)) {
                (true, true) => g.node_gap,
                (false, false) => 4.0,
                _ => g.node_gap * 0.45,
            }
        };
        let weight_of = |i: usize| match block.entries[i].kind {
            Kind::Dummy => 4.0,
            Kind::Label => 2.0,
            Kind::Item(_) => 1.0,
        };
        let mut pos = vec![0f32; n];
        let place = |layer: &[usize], want: &[f32], weight: &[f32], pos: &mut Vec<f32>| {
            let sep: Vec<f32> = layer
                .windows(2)
                .map(|w| {
                    (block.entries[w[0]].across + block.entries[w[1]].across) / 2.0
                        + gap(w[0], w[1])
                })
                .collect();
            let placed = settle(want, weight, &sep);
            for (i, &e) in layer.iter().enumerate() {
                pos[e] = placed[i];
            }
        };
        for layer in &layers {
            let zeros = vec![0.0; layer.len()];
            let ones = vec![1.0; layer.len()];
            place(layer, &zeros, &ones, &mut pos);
        }
        for pass in 0..=PASSES {
            let both = pass == PASSES;
            let down = pass % 2 == 0;
            let order: Vec<usize> = if both || down {
                (0..layers.len()).collect()
            } else {
                (0..layers.len()).rev().collect()
            };
            for r in order {
                let layer = &layers[r];
                let mut want = Vec::with_capacity(layer.len());
                let mut weight = Vec::with_capacity(layer.len());
                for &e in layer {
                    // A note stays right beside its host.
                    if let Some((host, after)) = sides_of[e] {
                        // mm-polish: a pinned node keeps room for its edge.
                        let room = match block.entries[e].kind {
                            Kind::Item(Item::Node(v)) if pinned[v].is_some() => pin_room[v],
                            _ => g.node_gap * 0.6,
                        };
                        let off =
                            (block.entries[host].across + block.entries[e].across) / 2.0 + room;
                        want.push(pos[host] + if after { off } else { -off });
                        weight.push(12.0);
                        continue;
                    }
                    let near: Vec<usize> = if both {
                        ups[e].iter().chain(downs[e].iter()).copied().collect()
                    } else if down {
                        ups[e].clone()
                    } else {
                        downs[e].clone()
                    };
                    if near.is_empty() {
                        want.push(pos[e]);
                        weight.push(0.3);
                    } else {
                        want.push(near.iter().map(|&u| pos[u]).sum::<f32>() / near.len() as f32);
                        weight.push(weight_of(e));
                    }
                }
                place(layer, &want, &weight, &mut pos);
            }
        }
        // mm-polish: straight runs — a node or placeholder moves onto a
        // neighbour's line wherever its rank has room, so chains run dead
        // straight and edges lose needless jogs.
        {
            let sep = |x: usize, y: usize| {
                (block.entries[x].across + block.entries[y].across) / 2.0 + gap(x, y)
            };
            straighten(&layers, &ups, &downs, &mut pos, &sep, &sides_of);
        }
        // Edges on a group's outer lanes keep clear of its border.
        let reach: Vec<f32> = (0..n)
            .map(|i| {
                block.entries[i].across / 2.0
                    + if b > 0 && block.entries[i].kind == Kind::Dummy {
                        CLEAR
                    } else {
                        0.0
                    }
            })
            .collect();
        let reach_of = |i: usize| reach[i];
        let left = (0..n)
            .map(|i| pos[i] - reach_of(i))
            .fold(f32::INFINITY, f32::min);
        let left = if left.is_finite() { left } else { 0.0 };
        let mut width = 0f32;
        for i in 0..n {
            block.entries[i].pos = pos[i] - left;
            width = width.max(block.entries[i].pos + reach_of(i));
        }
        // Along: bands and the gaps between them.
        let base = if doubled[b] {
            g.rank_gap / 2.0
        } else {
            g.rank_gap
        };
        let mut start = 0f32;
        for (r, layer) in layers.iter().enumerate() {
            let size = layer
                .iter()
                .map(|&e| block.entries[e].along)
                .fold(0.0, f32::max);
            block.band.push((start, size));
            let mut need = base;
            if any_orthogonal {
                let bends = layer
                    .iter()
                    .flat_map(|&u| downs[u].iter().map(move |&v| (u, v)))
                    .filter(|&(u, v)| (block.entries[u].pos - block.entries[v].pos).abs() > 1.0)
                    .count();
                // Room for straight ends (markers sit there) and tracks.
                need = need.max(40.0 + 8.0 * bends.min(8) as f32);
            }
            if r + 1 < layers.len() {
                start += size + need;
            } else {
                start += size;
            }
        }
        block.size = (width, start);
        block.layers = layers;
        if b > 0 {
            let c = b - 1;
            let content = join(dir, width, start);
            let title = g.clusters[c].title;
            let title_band = if title.y > 0.0 { title.y + 8.0 } else { 0.0 };
            let w = content
                .x
                .max(title.x + 8.0)
                .max(if k == 0 { 40.0 } else { 0.0 })
                + 2.0 * PAD;
            let h = content.y + 2.0 * PAD + title_band + if k == 0 { 10.0 } else { 0.0 };
            boxes[c] = vec2(w, h);
        }
        blocks[b] = block;
    }
    // Place blocks on the page, outermost first.
    let mut laid = Laid {
        nodes: vec![Rect::NOTHING; nn],
        clusters: vec![None; nc],
        lines: vec![Vec::new(); g.edges.len()],
        labels: vec![None; g.edges.len()],
        size: Vec2::ZERO,
    };
    {
        let root = &mut blocks[0];
        root.origin = pos2(MARGIN, MARGIN);
        root.abs = join(root.dir, root.size.0, root.size.1);
    }
    for &b in &by_depth {
        for i in 0..items[b].len() {
            let center = blocks[b].center(i);
            match items[b][i] {
                Item::Node(v) => laid.nodes[v] = Rect::from_center_size(center, g.nodes[v].size),
                Item::Cluster(c) => {
                    let rect = Rect::from_center_size(center, boxes[c]);
                    laid.clusters[c] = Some(rect);
                    let inner = &mut blocks[c + 1];
                    let content = join(inner.dir, inner.size.0, inner.size.1);
                    let title = g.clusters[c].title;
                    let title_band = if title.y > 0.0 { title.y + 8.0 } else { 0.0 };
                    let extra = ((rect.width() - 2.0 * PAD - content.x) / 2.0).max(0.0);
                    inner.origin = rect.min + vec2(PAD + extra, PAD + title_band);
                    inner.abs = content;
                }
            }
        }
    }
    // mm-polish: corridors leaving (or entering) the same item take their
    // lanes in the order of where their edges go, so they fan out without
    // touching or crossing.
    {
        let rect_of = |item: Item| match item {
            Item::Node(v) => laid.nodes[v],
            Item::Cluster(c) => laid.clusters[c].unwrap_or(Rect::NOTHING),
        };
        let mut groups: HashMap<(usize, Item, bool), Vec<(f32, usize)>> = HashMap::new();
        for (&(b, item, tail, e), list) in &corridors {
            if list.is_empty() {
                continue;
            }
            let (t, h) = &sides[e];
            let other = if tail { h.first() } else { t.first() }.map(|x| x.1);
            let Some(other) = other else { continue };
            let key = to_route(blocks[b].dir, rect_of(other).center()).0;
            groups.entry((b, item, tail)).or_default().push((key, e));
        }
        for ((b, item, tail), mut chains) in groups {
            if chains.len() < 2 {
                continue;
            }
            chains.sort_by(|x, y| x.0.total_cmp(&y.0).then(x.1.cmp(&y.1)));
            let lists: Vec<Vec<usize>> = chains
                .iter()
                .map(|(_, e)| corridors[&(b, item, tail, *e)].clone())
                .collect();
            let len = lists.iter().map(Vec::len).min().unwrap_or(0);
            for k in 0..len {
                let mut ps: Vec<f32> = lists.iter().map(|l| blocks[b].entries[l[k]].pos).collect();
                ps.sort_by(f32::total_cmp);
                for (j, l) in lists.iter().enumerate() {
                    blocks[b].entries[l[k]].pos = ps[j];
                }
            }
        }
    }
    let root = &blocks[0];
    let mut size = root.abs + Vec2::splat(2.0 * MARGIN);
    for r in laid.nodes.iter().chain(laid.clusters.iter().flatten()) {
        if r.is_positive() {
            size = size.max(r.max.to_vec2() + Vec2::splat(MARGIN));
        }
    }
    // Routes.
    let item_rect = |item: Item, laid: &Laid| -> Rect {
        match item {
            Item::Node(v) => laid.nodes[v],
            Item::Cluster(c) => laid.clusters[c].unwrap_or(Rect::NOTHING),
        }
    };
    let item_shape = |item: Item| match item {
        Item::Node(v) => g.nodes[v].shape,
        Item::Cluster(_) => Shape::Rect,
    };
    struct Route {
        edge: usize,
        dir: Dir,
        wps: Vec<Wp>,
        pts: Vec<(f32, f32)>,
    }
    let mut routes: Vec<Route> = Vec::new();
    for (e, class) in classes.iter().enumerate() {
        let Class::Level { level, .. } = class else {
            continue;
        };
        let (tail, head) = &sides[e];
        let mut wps = vec![Wp::Out { item: tail[0].1 }];
        for k in 0..tail.len() - 1 {
            let (bk, ik) = tail[k];
            wps.push(Wp::Band {
                block: bk,
                rank: rank_of[&ik],
                far: true,
            });
            for &d in corridors
                .get(&(bk, ik, true, e))
                .map_or(&[][..], |v| &v[..])
            {
                wps.push(Wp::Pass {
                    block: bk,
                    entry: d,
                    far: false,
                });
                wps.push(Wp::Pass {
                    block: bk,
                    entry: d,
                    far: true,
                });
            }
            wps.push(Wp::Out {
                item: tail[k + 1].1,
            });
        }
        let (a, bb) = (tail[tail.len() - 1].1, head[head.len() - 1].1);
        wps.push(Wp::Band {
            block: *level,
            rank: rank_of[&a],
            far: true,
        });
        for &d in &chain_entries[e] {
            wps.push(Wp::Pass {
                block: *level,
                entry: d,
                far: false,
            });
            wps.push(Wp::Pass {
                block: *level,
                entry: d,
                far: true,
            });
        }
        wps.push(Wp::Band {
            block: *level,
            rank: rank_of[&bb],
            far: false,
        });
        for k in (0..head.len() - 1).rev() {
            wps.push(Wp::In {
                item: head[k + 1].1,
            });
            let (bk, ik) = head[k];
            if let Some(list) = corridors.get(&(bk, ik, false, e)) {
                for &d in list.iter().rev() {
                    wps.push(Wp::Pass {
                        block: bk,
                        entry: d,
                        far: false,
                    });
                    wps.push(Wp::Pass {
                        block: bk,
                        entry: d,
                        far: true,
                    });
                }
            }
            wps.push(Wp::Band {
                block: bk,
                rank: rank_of[&ik],
                far: false,
            });
        }
        wps.push(Wp::In { item: head[0].1 });
        if let Some(&lab) = chain_entries[e]
            .iter()
            .find(|&&d| blocks[*level].entries[d].kind == Kind::Label)
        {
            laid.labels[e] = Some(blocks[*level].center(lab));
        }
        routes.push(Route {
            edge: e,
            dir: blocks[*level].dir,
            wps,
            pts: Vec::new(),
        });
    }
    // Ports: where each route leaves or enters a node, spread along its side.
    let mut offsets: HashMap<(usize, bool), f32> = HashMap::new();
    let resolve = |route: &Route,
                   offsets: &HashMap<(usize, bool), f32>,
                   laid: &Laid|
     -> Vec<(f32, f32)> {
        let dir = route.dir;
        let n = route.wps.len();
        let mut a: Vec<Option<f32>> = vec![None; n];
        let mut l: Vec<f32> = vec![0.0; n];
        for (i, wp) in route.wps.iter().enumerate() {
            match *wp {
                Wp::Pass { block, entry, far } => {
                    let bl = &blocks[block];
                    let c = to_route(dir, bl.center(entry));
                    let (start, size) = bl.band[bl.entries[entry].rank];
                    let p0 = to_route(dir, bl.to_abs(0.0, start));
                    let p1 = to_route(dir, bl.to_abs(0.0, start + size));
                    a[i] = Some(c.0);
                    l[i] = if far { p0.1.max(p1.1) } else { p0.1.min(p1.1) };
                }
                Wp::Band { block, rank, far } => {
                    let bl = &blocks[block];
                    let (start, size) = bl.band.get(rank).copied().unwrap_or((0.0, 0.0));
                    let p0 = to_route(dir, bl.to_abs(0.0, start));
                    let p1 = to_route(dir, bl.to_abs(0.0, start + size));
                    l[i] = if far { p0.1.max(p1.1) } else { p0.1.min(p1.1) };
                }
                Wp::Out { item, .. } | Wp::In { item, .. } => {
                    let far = matches!(wp, Wp::Out { .. });
                    let rect = item_rect(item, laid);
                    let c = to_route(dir, rect.center());
                    let (ha, hl) = {
                        let (x, y) = split(dir, rect.size());
                        (x / 2.0, y / 2.0)
                    };
                    let endpoint = (far && i == 0) || (!far && i == n - 1);
                    if let (true, Item::Node(v)) = (endpoint, item) {
                        let off = offsets.get(&(v, far)).copied().unwrap_or(0.0);
                        let r = reach(g.nodes[v].shape, (ha, hl), off);
                        a[i] = Some(c.0 + off);
                        l[i] = if far { c.1 + r } else { c.1 - r };
                    } else if endpoint {
                        a[i] = Some(c.0);
                        l[i] = if far { c.1 + hl } else { c.1 - hl };
                    } else {
                        l[i] = if far { c.1 + hl } else { c.1 - hl };
                    }
                }
            }
        }
        // Tail-side points without their own place go straight on from
        // the point before; head-side ones from the point after.
        let mid = route
            .wps
            .iter()
            .position(|w| matches!(w, Wp::Band { far: false, .. }) || matches!(w, Wp::In { .. }))
            .unwrap_or(n);
        for i in 0..mid {
            if a[i].is_none() {
                a[i] = if i > 0 { a[i - 1] } else { None };
            }
        }
        for i in (mid..n).rev() {
            if a[i].is_none() {
                a[i] = if i + 1 < n { a[i + 1] } else { None };
            }
        }
        for i in 0..n {
            if a[i].is_none() {
                a[i] = (0..n).filter_map(|j| a[j]).next();
            }
        }
        (0..n).map(|i| (a[i].unwrap_or(0.0), l[i])).collect()
    };
    for r in &mut routes {
        r.pts = resolve(r, &offsets, &laid);
    }
    let mut ports: HashMap<(usize, bool), Vec<(f32, usize)>> = HashMap::new();
    for (ri, r) in routes.iter().enumerate() {
        let n = r.pts.len();
        if let Wp::Out {
            item: Item::Node(v),
            ..
        } = r.wps[0]
        {
            let other = r.pts.get(2).or(r.pts.last()).map_or(0.0, |p| p.0);
            ports.entry((v, true)).or_default().push((other, ri));
        }
        if let Wp::In {
            item: Item::Node(v),
            ..
        } = r.wps[n - 1]
        {
            let other = r
                .pts
                .get(n.saturating_sub(3))
                .or(r.pts.first())
                .map_or(0.0, |p| p.0);
            ports.entry((v, false)).or_default().push((other, ri));
        }
    }
    let mut per_route: HashMap<(usize, bool), f32> = HashMap::new();
    for ((v, far), mut list) in ports {
        let count = list.len();
        if count < 2 {
            continue;
        }
        list.sort_by(|x, y| x.0.total_cmp(&y.0).then(x.1.cmp(&y.1)));
        let rect = laid.nodes[v];
        let (across, _) = split(blocks[0].dir, rect.size());
        let across = if routes[list[0].1].dir != blocks[0].dir {
            split(routes[list[0].1].dir, rect.size()).0
        } else {
            across
        };
        let share = match g.nodes[v].shape {
            Shape::Circle | Shape::Diamond | Shape::Hexagon => 0.3,
            _ => 0.6,
        };
        let cap = if any_orthogonal { 30.0 } else { 16.0 };
        let step = (across * share / (count - 1) as f32).min(cap);
        // mm-polish: an edge to a node straight across keeps the middle
        // port (a straight line); the others spread on their sides.
        let centre = to_route(routes[list[0].1].dir, rect.center()).0;
        let aligned = list.iter().position(|(o, _)| (o - centre).abs() < 1.5);
        for (i, (_, ri)) in list.iter().enumerate() {
            let off = match aligned {
                Some(a) => {
                    let reach = a.max(count - 1 - a).max(1) as f32;
                    let s2 = step.min(across * share / 2.0 / reach);
                    (i as f32 - a as f32) * s2
                }
                None => (i as f32 - (count - 1) as f32 / 2.0) * step,
            };
            per_route.insert((*ri, far), off);
        }
    }
    for (ri, r) in routes.iter_mut().enumerate() {
        let n = r.wps.len();
        let mut local_offsets = offsets.clone();
        if let Wp::Out {
            item: Item::Node(v),
            ..
        } = r.wps[0]
        {
            if let Some(&o) = per_route.get(&(ri, true)) {
                local_offsets.insert((v, true), o);
            }
        }
        if let Wp::In {
            item: Item::Node(v),
            ..
        } = r.wps[n - 1]
        {
            if let Some(&o) = per_route.get(&(ri, false)) {
                local_offsets.insert((v, false), o);
            }
        }
        r.pts = resolve(r, &local_offsets, &laid);
    }
    offsets.clear();
    // Elbow tracks: runs across the same gap keep apart.
    let mut tracks: HashMap<usize, (usize, usize)> = HashMap::new();
    if any_orthogonal {
        let mut gaps: HashMap<(i64, i64, u8), Vec<(f32, f32, usize)>> = HashMap::new();
        let mut leg = 0usize;
        for r in &routes {
            for w in r.pts.windows(2) {
                if (w[0].0 - w[1].0).abs() >= 0.5 && w[1].1 - w[0].1 >= 1.0 {
                    let key = (
                        (w[0].1 * 2.0).round() as i64,
                        (w[1].1 * 2.0).round() as i64,
                        r.dir as u8,
                    );
                    gaps.entry(key).or_default().push((
                        w[0].0.min(w[1].0),
                        w[0].0.max(w[1].0),
                        leg,
                    ));
                }
                leg += 1;
            }
        }
        for (_, mut list) in gaps {
            list.sort_by(|x, y| x.0.total_cmp(&y.0).then(x.1.total_cmp(&y.1)));
            let mut ends: Vec<f32> = Vec::new();
            let mut assigned = Vec::with_capacity(list.len());
            for (lo, hi, leg) in list {
                let t = ends
                    .iter()
                    .position(|&end| end < lo - 4.0)
                    .unwrap_or(ends.len());
                if t == ends.len() {
                    ends.push(hi);
                } else {
                    ends[t] = hi;
                }
                assigned.push((leg, t));
            }
            let count = ends.len();
            for (leg, t) in assigned {
                tracks.insert(leg, (t, count));
            }
        }
    }
    let mut leg = 0usize;
    for r in &routes {
        let dir = r.dir;
        let mut out: Vec<Pos2> = Vec::with_capacity(r.pts.len() * 4);
        out.push(from_route(dir, r.pts[0].0, r.pts[0].1));
        let count_pts = r.pts.len();
        for (i, w) in r.pts.windows(2).enumerate() {
            let (p, q) = (w[0], w[1]);
            let this = leg;
            leg += 1;
            // Nearly in line: a straight run (no tiny jog).
            if (p.0 - q.0).abs() < 2.5 || q.1 - p.1 < 1.0 {
                out.push(from_route(dir, q.0, q.1));
                continue;
            }
            match edge_style(r.edge) {
                Style::Linear => out.push(from_route(dir, q.0, q.1)),
                Style::Curved => {
                    let h = (q.1 - p.1) * 0.5;
                    let steps = (((p.0 - q.0).abs() + (q.1 - p.1)) / 6.0).clamp(6.0, 16.0) as usize;
                    cubic(
                        from_route(dir, p.0, p.1),
                        from_route(dir, p.0, p.1 + h),
                        from_route(dir, q.0, q.1 - h),
                        from_route(dir, q.0, q.1),
                        steps,
                        &mut out,
                    );
                }
                Style::Orthogonal => {
                    let (t, count) = tracks.get(&this).copied().unwrap_or((0, 1));
                    // Ends leave and reach their nodes straight for a while,
                    // so end markers sit on a straight run.
                    let first = r.pts[0].1;
                    let last = r.pts[count_pts - 1].1;
                    let m0 = if i <= 1 {
                        (20.0 - (p.1 - first)).max(4.0)
                    } else {
                        4.0
                    };
                    let m1 = if i + 3 >= count_pts {
                        (20.0 - (last - q.1)).max(4.0)
                    } else {
                        4.0
                    };
                    let (lo, hi) = (p.1 + m0, q.1 - m1);
                    let l = if hi > lo {
                        lo + (hi - lo) * (t + 1) as f32 / (count + 1) as f32
                    } else {
                        (p.1 + q.1) / 2.0
                    };
                    let rad = 5.0f32
                        .min((q.0 - p.0).abs() / 2.0)
                        .min(l - p.1)
                        .min(q.1 - l)
                        .max(0.0);
                    let s = (q.0 - p.0).signum();
                    // Down, a rounded corner, across, a rounded corner, down.
                    out.push(from_route(dir, p.0, l - rad));
                    out.push(from_route(dir, p.0 + s * rad * 0.3, l - rad * 0.3));
                    out.push(from_route(dir, p.0 + s * rad, l));
                    out.push(from_route(dir, q.0 - s * rad, l));
                    out.push(from_route(dir, q.0 - s * rad * 0.3, l + rad * 0.3));
                    out.push(from_route(dir, q.0, l + rad));
                    out.push(from_route(dir, q.0, q.1));
                }
            }
        }
        out.dedup_by(|x, y| (*x - *y).length_sq() < 0.01);
        // mm-polish: points in line with their neighbours add nothing (a
        // straight edge is one segment); elbows keep their corner points.
        if edge_style(r.edge) != Style::Orthogonal {
            simplify(&mut out);
        }
        if reversed[r.edge] {
            out.reverse();
        }
        laid.lines[r.edge] = out;
    }
    // Self loops, notes beside their hosts, and anything left: straight.
    for (e, class) in classes.iter().enumerate() {
        match *class {
            Class::SelfLoop(v) => {
                let rect = laid.nodes[v];
                let dir = blocks[blk(node_cluster[v])].dir;
                let (start, c1, c2, end, label) = if vertical(dir) {
                    let x = rect.right();
                    let y = rect.center().y;
                    let d = (rect.height() * 0.3).min(10.0);
                    (
                        pos2(x, y - d),
                        pos2(x + LOOP * 1.4, y - d - 14.0),
                        pos2(x + LOOP * 1.4, y + d + 14.0),
                        pos2(x, y + d),
                        pos2(x + LOOP * 1.2, y),
                    )
                } else {
                    let y = rect.bottom();
                    let x = rect.center().x;
                    let d = (rect.width() * 0.3).min(10.0);
                    (
                        pos2(x - d, y),
                        pos2(x - d - 14.0, y + LOOP * 1.4),
                        pos2(x + d + 14.0, y + LOOP * 1.4),
                        pos2(x + d, y),
                        pos2(x, y + LOOP * 1.2),
                    )
                };
                let mut pts = vec![start];
                cubic(start, c1, c2, end, 14, &mut pts);
                laid.lines[e] = pts;
                if let Some(s) = g.edges[e].label {
                    laid.labels[e] = Some(if vertical(dir) {
                        label + vec2(s.x / 2.0 + 4.0, 0.0)
                    } else {
                        label + vec2(0.0, s.y / 2.0 + 4.0)
                    });
                }
            }
            Class::Flat(a, b) => {
                let (ra, rb) = (laid.nodes[a], laid.nodes[b]);
                let p = border(ra, g.nodes[a].shape, rb.center());
                let q = border(rb, g.nodes[b].shape, ra.center());
                laid.lines[e] = vec![p, q];
                if g.edges[e].label.is_some() {
                    laid.labels[e] = Some(p + (q - p) * 0.5);
                }
            }
            _ => {}
        }
        if laid.lines[e].is_empty() {
            if let (Some(a), Some(b)) = (
                end_item(g.edges[e].from, nn, nc),
                end_item(g.edges[e].to, nn, nc),
            ) {
                let (ra, rb) = (item_rect(a, &laid), item_rect(b, &laid));
                if ra.is_positive()
                    && rb.is_positive()
                    && !ra.contains_rect(rb)
                    && !rb.contains_rect(ra)
                {
                    let p = border(ra, item_shape(a), rb.center());
                    let q = border(rb, item_shape(b), ra.center());
                    laid.lines[e] = vec![p, q];
                    if g.edges[e].label.is_some() && laid.labels[e].is_none() {
                        laid.labels[e] = Some(p + (q - p) * 0.5);
                    }
                } else if ra.is_positive() && rb.is_positive() && a != b {
                    // A group and its own member (a C4 element related to
                    // the boundary holding it): a short line from the
                    // member to the group's nearest side.
                    let (inner, outer) = if ra.contains_rect(rb) {
                        (rb, ra)
                    } else {
                        (ra, rb)
                    };
                    let (p, q) = to_own_group(inner, outer);
                    let (p, q) = if rb.contains_rect(ra) { (p, q) } else { (q, p) };
                    laid.lines[e] = vec![p, q];
                    if g.edges[e].label.is_some() && laid.labels[e].is_none() {
                        laid.labels[e] = Some(p + (q - p) * 0.5);
                    }
                }
            }
        }
    }
    for line in &laid.lines {
        for p in line {
            size = size.max(p.to_vec2() + Vec2::splat(MARGIN));
        }
    }
    for (e, l) in laid.labels.iter().enumerate() {
        if let (Some(c), Some(s)) = (l, g.edges[e].label) {
            size = size.max(c.to_vec2() + s / 2.0 + Vec2::splat(MARGIN));
        }
    }
    laid.size = size;
    laid
}

/// A line from a member's side to the nearest side of the group holding
/// it: (point on the member, point on the group).
fn to_own_group(inner: Rect, outer: Rect) -> (Pos2, Pos2) {
    let c = inner.center();
    [
        (
            inner.left() - outer.left(),
            pos2(inner.left(), c.y),
            pos2(outer.left(), c.y),
        ),
        (
            outer.right() - inner.right(),
            pos2(inner.right(), c.y),
            pos2(outer.right(), c.y),
        ),
        (
            inner.top() - outer.top(),
            pos2(c.x, inner.top()),
            pos2(c.x, outer.top()),
        ),
        (
            outer.bottom() - inner.bottom(),
            pos2(c.x, inner.bottom()),
            pos2(c.x, outer.bottom()),
        ),
    ]
    .into_iter()
    .min_by(|x, y| x.0.total_cmp(&y.0))
    .map(|(_, p, q)| (p, q))
    .unwrap_or((c, c))
}

/// mm-polish: drop interior points that lie on the straight line between
/// their neighbours (within a hair), keeping the ends.
fn simplify(points: &mut Vec<Pos2>) {
    if points.len() < 3 {
        return;
    }
    let mut out: Vec<Pos2> = Vec::with_capacity(points.len());
    out.push(points[0]);
    for i in 1..points.len() - 1 {
        let a = *out.last().unwrap_or(&points[0]);
        let (b, c) = (points[i], points[i + 1]);
        let (ab, bc) = (b - a, c - b);
        let cross = ab.x * bc.y - ab.y * bc.x;
        let along = ab.x * bc.x + ab.y * bc.y;
        let len = ab.length() * bc.length();
        if along > 0.0 && cross.abs() <= 0.02 * len.max(1e-6) {
            continue;
        }
        out.push(b);
    }
    out.push(points[points.len() - 1]);
    *points = out;
}

fn end_item(e: End, nn: usize, nc: usize) -> Option<Item> {
    match e {
        End::Node(v) if v < nn => Some(Item::Node(v)),
        End::Cluster(c) if c < nc => Some(Item::Cluster(c)),
        _ => None,
    }
}
