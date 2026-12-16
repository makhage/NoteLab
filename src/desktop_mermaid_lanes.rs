//! Swimlane diagrams (`swimlane-beta`; mm-flows slice): flowchart nodes,
//! shapes, edges and styles (read by the flowchart parser) in lanes, one
//! lane per top-level `subgraph`. Lanes run along the flow (columns for
//! `TB`/`BT`, rows for `LR`/`RL`); a subgraph inside a lane is a plain box;
//! a node listed in several lanes stays in the first.
//!
//! The layout ranks steps like a flowchart's (cycles broken, longest
//! paths), stacks them across inside each lane's cells (barycentre sweeps)
//! and packs each lane along the flow on its own, so a handoff between
//! lanes can be a short line straight across them. Lines that would pass
//! through a step, and lines back up the flow, are routed around the steps.
//! Every step is bounded.
use super::egui::{pos2, Pos2, Rect};
use super::flowkit::dir_word;
use super::{
    author_paint, node_size, parse_flow, BoxKind, Dir, Flow, ParseError, Placed, PlacedBox,
    PlacedLine, PlacedShape, PlacedText, Shape, ShapeKind, Tone, Variant, Vec2,
};
use std::collections::HashMap;

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Lane {
    pub title: String,
    /// The subgraph it comes from (none for the lane of nodes in no lane).
    pub group: Option<usize>,
}
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Swimlane {
    pub flow: Flow,
    pub lanes: Vec<Lane>,
    /// Each node's lane.
    pub lane_of: Vec<usize>,
    /// Subgraphs inside lanes, drawn as plain boxes: (group, lane).
    pub boxes: Vec<(usize, usize)>,
}
impl Swimlane {
    pub(crate) fn summary(&self) -> String {
        let n = |count: usize, one: &str, many: &str| {
            format!("{count} {}", if count == 1 { one } else { many })
        };
        format!(
            "Swimlane diagram with {}, {} and {}",
            n(self.lanes.len(), "lane", "lanes"),
            n(self.flow.nodes.len(), "step", "steps"),
            n(self.flow.edges.len(), "flow", "flows")
        )
    }
}

/// The ids each top-level lane lists, from its own lines.
fn lane_listings(lines: &[(usize, &str)], dir: Dir) -> Vec<Vec<String>> {
    let mut out = Vec::new();
    let mut depth = 0usize;
    let mut body: Vec<(usize, &str)> = Vec::new();
    for &(no, line) in lines {
        let word = line.split_whitespace().next().unwrap_or("");
        match word {
            "subgraph" => {
                if depth > 0 {
                    body.push((no, line));
                }
                depth += 1;
            }
            "end" if depth > 0 => {
                depth -= 1;
                if depth == 0 {
                    let ids = parse_flow(&body, dir)
                        .map(|f| f.nodes.into_iter().map(|n| n.id).collect())
                        .unwrap_or_default();
                    out.push(ids);
                    body.clear();
                } else {
                    body.push((no, line));
                }
            }
            _ if depth > 0 => body.push((no, line)),
            _ => {}
        }
    }
    out
}

pub(crate) fn parse(rest: &str, lines: &[(usize, &str)]) -> Result<Swimlane, ParseError> {
    let dir = rest
        .split(|c: char| c.is_whitespace() || c == ';')
        .next()
        .and_then(dir_word)
        .unwrap_or(Dir::Down);
    let flow = parse_flow(lines, dir)?;
    let listings = lane_listings(lines, dir);
    let tops: Vec<usize> = (0..flow.groups.len())
        .filter(|&g| flow.groups[g].parent.is_none())
        .collect();
    // Which lane lists each id first.
    let mut first: HashMap<&str, usize> = HashMap::new();
    for (k, ids) in listings.iter().enumerate() {
        for id in ids {
            first.entry(id.as_str()).or_insert(k);
        }
    }
    let top_of = |mut g: usize| {
        let mut guard = 0;
        while let Some(p) = flow.groups[g].parent {
            g = p;
            guard += 1;
            if guard > super::MAX_DEPTH {
                break;
            }
        }
        g
    };
    let mut lanes: Vec<Lane> = tops
        .iter()
        .map(|&g| Lane {
            title: flow.groups[g].title.clone(),
            group: Some(g),
        })
        .collect();
    let lane_index: HashMap<usize, usize> = tops.iter().enumerate().map(|(k, &g)| (g, k)).collect();
    let mut lane_of: Vec<usize> = Vec::with_capacity(flow.nodes.len());
    let mut loose = None;
    for node in &flow.nodes {
        let by_listing = first
            .get(node.id.as_str())
            .copied()
            .filter(|&k| k < lanes.len());
        let by_group = node
            .group
            .map(top_of)
            .and_then(|g| lane_index.get(&g).copied());
        let lane = match by_listing.or(by_group) {
            Some(l) => l,
            None => *loose.get_or_insert_with(|| {
                lanes.push(Lane {
                    title: String::new(),
                    group: None,
                });
                lanes.len() - 1
            }),
        };
        lane_of.push(lane);
    }
    // A lane left empty only because its nodes stayed in earlier lanes goes.
    let used: Vec<bool> = (0..lanes.len()).map(|l| lane_of.contains(&l)).collect();
    let keep: Vec<bool> = (0..lanes.len())
        .map(|l| used[l] || listings.get(l).is_none_or(|ids| ids.is_empty()))
        .collect();
    let mut new_index = vec![usize::MAX; lanes.len()];
    let mut kept = Vec::new();
    for (l, lane) in lanes.into_iter().enumerate() {
        if keep[l] {
            new_index[l] = kept.len();
            kept.push(lane);
        }
    }
    for l in &mut lane_of {
        *l = new_index[*l];
    }
    let boxes: Vec<(usize, usize)> = (0..flow.groups.len())
        .filter(|&g| flow.groups[g].parent.is_some())
        .filter_map(|g| {
            let lane = lane_index.get(&top_of(g)).map(|&l| new_index[l])?;
            (lane != usize::MAX).then_some((g, lane))
        })
        .collect();
    Ok(Swimlane {
        flow,
        lanes: kept,
        lane_of,
        boxes,
    })
}

// ---------------------------------------------------------------- layout

/// Space between steps one after another in a lane.
const STEP_GAP: f32 = 26.0;
const NODE_GAP: f32 = 18.0;
const LANE_PAD: f32 = 16.0;
const MARGIN: f32 = 12.0;
/// Labels are wrapped at about this many characters, to keep steps narrow.
const WRAP: usize = 12;
/// Most edges taken around steps by the detour router.
const MAX_DETOURS: usize = 48;

/// How far a shape reaches along one axis from its centre at `off` along
/// the other (`ha`: its half size on the offset's axis, `hl`: on the
/// reach's axis).
fn reach(shape: Shape, ha: f32, hl: f32, off: f32) -> f32 {
    let o = off.abs().min(ha);
    match shape {
        Shape::Circle => {
            let r = ha.min(hl);
            (r * r - o.min(r) * o.min(r)).max(0.0).sqrt()
        }
        Shape::Diamond => hl * (1.0 - o / ha.max(1e-3)).max(0.0),
        _ => hl,
    }
}

/// Lay out a swimlane diagram. Steps are ranked along the flow (cycles
/// broken, longest paths) and stacked across inside their lane's cells;
/// along the flow each lane is packed on its own: a step comes after the
/// steps before it in its lane and after what flows into it, and a handoff
/// to another lane may start halfway along the step it comes from, so the
/// handoff is a short line straight across the lanes. Lines that would
/// pass through a step, and lines back up the flow, go around steps.
pub(crate) fn layout(s: &Swimlane, measure: &dyn Fn(&str) -> Vec2) -> Placed {
    let flow = &s.flow;
    let n = flow.nodes.len();
    let nl = s.lanes.len().max(1);
    let dir = flow.dir;
    let vertical = matches!(dir, Dir::Down | Dir::Up);
    let labels: Vec<String> = flow
        .nodes
        .iter()
        .map(|nd| super::wrap(&nd.label, WRAP))
        .collect();
    // Steps are sized and drawn as the flowchart's are (shapes, icons,
    // images), with their labels wrapped narrower.
    let label_size = |v: usize| {
        if labels[v].trim().is_empty() || super::shapes::hides_label(flow.nodes[v].variant) {
            Vec2::ZERO
        } else {
            measure(&labels[v])
        }
    };
    let sizes: Vec<Vec2> = (0..n)
        .map(|v| {
            let nd = &flow.nodes[v];
            match &nd.media {
                Some(m) => super::media_size(m, label_size(v)),
                None => super::shapes::size(nd.variant, label_size(v), dir)
                    .unwrap_or_else(|| node_size(nd.shape, nd.variant, measure(&labels[v]))),
            }
        })
        .collect();
    let border: Vec<Shape> = flow
        .nodes
        .iter()
        .map(|nd| super::shapes::border_shape(nd.shape, nd.variant))
        .collect();
    // (along, across) of a page size.
    let split = |v: Vec2| if vertical { (v.y, v.x) } else { (v.x, v.y) };
    let lane = |v: usize| s.lane_of.get(v).copied().unwrap_or(0).min(nl - 1);
    let usable: Vec<bool> = flow
        .edges
        .iter()
        .map(|e| !e.from_group && !e.to_group && e.from < n && e.to < n)
        .collect();
    // 1. Ranks: back edges found depth first, then longest paths.
    let mut out_edges: Vec<Vec<usize>> = vec![Vec::new(); n];
    for (k, e) in flow.edges.iter().enumerate() {
        if usable[k] && e.from != e.to {
            out_edges[e.from].push(k);
        }
    }
    let mut reversed = vec![false; flow.edges.len()];
    let mut state = vec![0u8; n];
    for root in 0..n {
        if state[root] != 0 {
            continue;
        }
        let mut stack: Vec<(usize, usize)> = vec![(root, 0)];
        state[root] = 1;
        while let Some(&mut (v, ref mut next)) = stack.last_mut() {
            if *next < out_edges[v].len() {
                let k = out_edges[v][*next];
                *next += 1;
                let w = flow.edges[k].to;
                match state[w] {
                    0 => {
                        state[w] = 1;
                        stack.push((w, 0));
                    }
                    1 => reversed[k] = true,
                    _ => {}
                }
            } else {
                state[v] = 2;
                stack.pop();
            }
        }
    }
    let dag: Vec<Option<(usize, usize)>> = flow
        .edges
        .iter()
        .enumerate()
        .map(|(k, e)| {
            (usable[k] && e.from != e.to).then(|| {
                if reversed[k] {
                    (e.to, e.from)
                } else {
                    (e.from, e.to)
                }
            })
        })
        .collect();
    let mut indeg = vec![0usize; n];
    let mut succ: Vec<Vec<usize>> = vec![Vec::new(); n];
    let mut preds: Vec<Vec<(usize, usize)>> = vec![Vec::new(); n];
    for (k, d) in dag.iter().enumerate() {
        if let Some((a, b)) = *d {
            indeg[b] += 1;
            succ[a].push(b);
            preds[b].push((a, k));
        }
    }
    let mut order: Vec<usize> = (0..n).filter(|&v| indeg[v] == 0).collect();
    let mut head = 0;
    let mut rank = vec![0usize; n];
    while head < order.len() {
        let v = order[head];
        head += 1;
        for &w in &succ[v] {
            rank[w] = rank[w].max(rank[v] + 1);
            indeg[w] -= 1;
            if indeg[w] == 0 {
                order.push(w);
            }
        }
    }
    // Sources move up next to their first successor.
    for &v in order.iter().rev() {
        if preds[v].is_empty() && !succ[v].is_empty() {
            let m = succ[v].iter().map(|&w| rank[w]).min().unwrap_or(1);
            rank[v] = rank[v].max(m.saturating_sub(1));
        }
    }
    let ranks = rank.iter().copied().max().map_or(1, |r| r + 1);
    // 2. Across: cells per rank and lane, ordered by barycentre sweeps.
    let mut cells: Vec<Vec<Vec<usize>>> = vec![vec![Vec::new(); nl]; ranks];
    for v in 0..n {
        cells[rank[v]][lane(v)].push(v);
    }
    let mut slot = vec![0f32; n];
    let renumber = |cells: &Vec<Vec<Vec<usize>>>, slot: &mut Vec<f32>| {
        for rank_cells in cells {
            for (l, cell) in rank_cells.iter().enumerate() {
                for (k, &v) in cell.iter().enumerate() {
                    slot[v] = l as f32 * 1000.0 + k as f32;
                }
            }
        }
    };
    renumber(&cells, &mut slot);
    for sweep in 0..8 {
        let downward = sweep % 2 == 0;
        let rs: Vec<usize> = if downward {
            (1..ranks).collect()
        } else {
            (0..ranks.saturating_sub(1)).rev().collect()
        };
        for r in rs {
            for l in 0..nl {
                if cells[r][l].len() < 2 {
                    continue;
                }
                let mut keyed: Vec<(f32, usize)> = cells[r][l]
                    .iter()
                    .enumerate()
                    .map(|(k, &v)| {
                        let near: Vec<usize> = if downward {
                            preds[v].iter().map(|p| p.0).collect()
                        } else {
                            succ[v].clone()
                        };
                        let key = if near.is_empty() {
                            l as f32 * 1000.0 + k as f32
                        } else {
                            near.iter().map(|&x| slot[x]).sum::<f32>() / near.len() as f32
                        };
                        (key, v)
                    })
                    .collect();
                keyed.sort_by(|a, b| a.0.total_cmp(&b.0));
                cells[r][l] = keyed.into_iter().map(|(_, v)| v).collect();
                for (k, &v) in cells[r][l].iter().enumerate() {
                    slot[v] = l as f32 * 1000.0 + k as f32;
                }
            }
        }
    }
    let titles: Vec<Vec2> = s
        .lanes
        .iter()
        .map(|l| {
            if l.title.trim().is_empty() {
                Vec2::ZERO
            } else {
                measure(&super::label::bold(&super::wrap(&l.title, 16)))
            }
        })
        .collect();
    let cell_thick = |cell: &Vec<usize>| {
        cell.iter().map(|&v| split(sizes[v]).1).sum::<f32>()
            + NODE_GAP * cell.len().saturating_sub(1) as f32
    };
    let mut thick = vec![36f32; nl];
    for rank_cells in &cells {
        for (l, cell) in rank_cells.iter().enumerate() {
            thick[l] = thick[l].max(cell_thick(cell));
        }
    }
    if vertical {
        for l in 0..nl {
            if let Some(t) = titles.get(l) {
                thick[l] = thick[l].max(t.x + 16.0 - 2.0 * LANE_PAD);
            }
        }
    }
    let mut lane_start = vec![0f32; nl];
    let mut c = 0.0;
    for l in 0..nl {
        lane_start[l] = c;
        c += thick[l] + 2.0 * LANE_PAD;
    }
    let mut across = vec![0f32; n];
    for rank_cells in &cells {
        for (l, cell) in rank_cells.iter().enumerate() {
            let mid = lane_start[l] + LANE_PAD + thick[l] / 2.0;
            let mut y = mid - cell_thick(cell) / 2.0;
            for &v in cell {
                let sz = split(sizes[v]).1;
                across[v] = y + sz / 2.0;
                y += sz + NODE_GAP;
            }
        }
    }
    // A lone step lines up with its neighbour in the lane when it can.
    for _ in 0..2 {
        for rank_cells in &cells {
            for (l, cell) in rank_cells.iter().enumerate() {
                if cell.len() != 1 {
                    continue;
                }
                let v = cell[0];
                let near: Vec<usize> = preds[v]
                    .iter()
                    .map(|p| p.0)
                    .chain(succ[v].iter().copied())
                    .filter(|&x| lane(x) == l)
                    .collect();
                if near.is_empty() {
                    continue;
                }
                let want = near.iter().map(|&x| across[x]).sum::<f32>() / near.len() as f32;
                let half = split(sizes[v]).1 / 2.0;
                let lo = lane_start[l] + LANE_PAD + half;
                let hi = lane_start[l] + LANE_PAD + thick[l] - half;
                if lo <= hi {
                    across[v] = want.clamp(lo, hi);
                }
            }
        }
    }
    // Subgraphs inside lanes keep room for their box and title.
    let in_box = |v: usize, g: usize| {
        let mut k = flow.nodes[v].group;
        let mut guard = 0;
        while let Some(x) = k {
            if x == g {
                return true;
            }
            k = flow.groups[x].parent;
            guard += 1;
            if guard > super::MAX_DEPTH {
                break;
            }
        }
        false
    };
    let mut lead = vec![0f32; n];
    for &(g, l) in &s.boxes {
        let members: Vec<usize> = (0..n).filter(|&v| lane(v) == l && in_box(v, g)).collect();
        let Some(lo) = members.iter().map(|&v| rank[v]).min() else {
            continue;
        };
        let title = &flow.groups[g].title;
        let th = if title.trim().is_empty() {
            0.0
        } else {
            measure(title).y * 0.85
        };
        for &v in &members {
            if rank[v] == lo {
                lead[v] = lead[v].max(if vertical { th + 12.0 } else { 12.0 });
            }
        }
        if !vertical {
            thick[l] += 2.0 * (th + 8.0);
        }
    }
    if !vertical && !s.boxes.is_empty() {
        let mut c = 0.0;
        for l in 0..nl {
            lane_start[l] = c;
            c += thick[l] + 2.0 * LANE_PAD;
        }
        for rank_cells in &cells {
            for (l, cell) in rank_cells.iter().enumerate() {
                let mid = lane_start[l] + LANE_PAD + thick[l] / 2.0;
                let mut y = mid - cell_thick(cell) / 2.0;
                for &v in cell {
                    let sz = split(sizes[v]).1;
                    across[v] = y + sz / 2.0;
                    y += sz + NODE_GAP;
                }
            }
        }
    }
    let total_across = lane_start[nl - 1] + thick[nl - 1] + 2.0 * LANE_PAD;
    // 3. Along: each lane packed on its own.
    let label_along: Vec<f32> = flow
        .edges
        .iter()
        .map(|e| {
            if e.label.is_empty() {
                0.0
            } else {
                split(measure(&e.label)).0
            }
        })
        .collect();
    let mut start = vec![0f32; n];
    let mut end = vec![0f32; n];
    let mut lane_done = vec![f32::NEG_INFINITY; nl];
    let mut lane_any = vec![f32::NEG_INFINITY; nl];
    for rank_cells in &cells {
        for (l, cell) in rank_cells.iter().enumerate() {
            for &v in cell {
                let mut st = LANE_PAD;
                if lane_done[l].is_finite() {
                    st = st.max(lane_done[l] + STEP_GAP);
                }
                for &(u, k) in &preds[v] {
                    let lu = lane(u);
                    if lu == l {
                        st = st.max(end[u] + STEP_GAP.max(label_along[k] + 22.0));
                    } else {
                        let along_u = end[u] - start[u];
                        st = st.max(start[u] + (along_u * 0.45).max(12.0));
                        for m in lu.min(l) + 1..lu.max(l) {
                            if lane_any[m].is_finite() {
                                st = st.max(lane_any[m] + STEP_GAP);
                            }
                        }
                    }
                }
                start[v] = st + lead[v];
                end[v] = start[v] + split(sizes[v]).0;
                lane_any[l] = lane_any[l].max(end[v]);
            }
        }
        for (l, cell) in rank_cells.iter().enumerate() {
            for &v in cell {
                lane_done[l] = lane_done[l].max(end[v]);
            }
        }
    }
    let content = end.iter().copied().fold(LANE_PAD + 40.0, f32::max) + LANE_PAD;
    let header = if s.lanes.iter().all(|l| l.title.trim().is_empty()) {
        0.0
    } else if vertical {
        titles.iter().map(|t| t.y).fold(0.0, f32::max) + 16.0
    } else {
        titles.iter().map(|t| t.x).fold(0.0, f32::max) + 20.0
    };
    let page = |a: f32, c: f32| -> Pos2 {
        let a = match dir {
            Dir::Up | Dir::Left => content - a,
            _ => a,
        };
        if vertical {
            pos2(MARGIN + c, MARGIN + header + a)
        } else {
            pos2(MARGIN + header + a, MARGIN + c)
        }
    };
    let node_rects: Vec<Rect> = (0..n)
        .map(|v| Rect::from_center_size(page((start[v] + end[v]) / 2.0, across[v]), sizes[v]))
        .collect();
    let mut placed = Placed::default();
    // Lanes.
    let total_along = header + content;
    let mut lane_rects: Vec<Rect> = Vec::with_capacity(nl);
    let mut head_rects: Vec<Rect> = Vec::with_capacity(nl);
    for (l, ln) in s.lanes.iter().enumerate() {
        let (c0, c1) = (lane_start[l], lane_start[l] + thick[l] + 2.0 * LANE_PAD);
        let rect = if vertical {
            Rect::from_min_max(
                pos2(MARGIN + c0, MARGIN),
                pos2(MARGIN + c1, MARGIN + total_along),
            )
        } else {
            Rect::from_min_max(
                pos2(MARGIN, MARGIN + c0),
                pos2(MARGIN + total_along, MARGIN + c1),
            )
        };
        let (paint, text) = ln
            .group
            .map(|g| author_paint(flow.groups[g].colors))
            .unwrap_or((None, None));
        lane_rects.push(rect);
        let body = paint.and_then(|p| p.fill).unwrap_or(if l % 2 == 0 {
            Tone::Group
        } else {
            Tone::Paper
        });
        placed.shapes.push(
            PlacedShape::new(ShapeKind::Rect { rect, radius: 0.0 })
                .fill(body)
                .back(),
        );
        if header > 0.0 {
            let head = if vertical {
                Rect::from_min_max(rect.min, pos2(rect.right(), rect.top() + header))
            } else {
                Rect::from_min_max(rect.min, pos2(rect.left() + header, rect.bottom()))
            };
            head_rects.push(head);
            placed.shapes.push(
                PlacedShape::new(ShapeKind::Rect {
                    rect: head,
                    radius: 0.0,
                })
                .fill(Tone::Soft(l as u8))
                .back(),
            );
            placed.texts.push(
                PlacedText::new(super::wrap(&ln.title, 16), head.center())
                    .strong()
                    .color(text.unwrap_or(Tone::Ink)),
            );
        }
        if l > 0 {
            let line = if vertical {
                vec![rect.left_top(), rect.left_bottom()]
            } else {
                vec![rect.left_top(), rect.right_top()]
            };
            placed.shapes.push(
                PlacedShape::new(ShapeKind::Polyline(line))
                    .stroke(Tone::Quiet, 1.0)
                    .back(),
            );
        }
    }
    let frame = if vertical {
        Rect::from_min_size(pos2(MARGIN, MARGIN), Vec2::new(total_across, total_along))
    } else {
        Rect::from_min_size(pos2(MARGIN, MARGIN), Vec2::new(total_along, total_across))
    };
    if header > 0.0 {
        let line = if vertical {
            vec![
                pos2(frame.left(), frame.top() + header),
                pos2(frame.right(), frame.top() + header),
            ]
        } else {
            vec![
                pos2(frame.left() + header, frame.top()),
                pos2(frame.left() + header, frame.bottom()),
            ]
        };
        placed.shapes.push(
            PlacedShape::new(ShapeKind::Polyline(line))
                .stroke(Tone::Quiet, 1.0)
                .back(),
        );
    }
    placed.shapes.push(
        PlacedShape::new(ShapeKind::Rect {
            rect: frame,
            radius: 4.0,
        })
        .stroke(Tone::Quiet, 1.2)
        .back(),
    );
    // Subgraphs inside lanes: plain boxes around their steps.
    let member = |v: usize, g: usize| {
        let mut k = flow.nodes[v].group;
        let mut guard = 0;
        while let Some(x) = k {
            if x == g {
                return true;
            }
            k = flow.groups[x].parent;
            guard += 1;
            if guard > super::MAX_DEPTH {
                break;
            }
        }
        false
    };
    let mut box_rects: Vec<Rect> = Vec::new();
    let mut box_of: Vec<usize> = Vec::new();
    let mut box_titles: Vec<(Rect, String, Vec2)> = Vec::new();
    for &(g, l) in &s.boxes {
        let mut r = Rect::NOTHING;
        for v in 0..n {
            if member(v, g) && lane(v) == l {
                r = r.union(node_rects[v]);
            }
        }
        if !r.is_positive() {
            continue;
        }
        let title = &flow.groups[g].title;
        let ts = if title.trim().is_empty() {
            Vec2::ZERO
        } else {
            measure(title) * 0.85
        };
        let r = Rect::from_min_max(r.min - Vec2::new(8.0, 8.0 + ts.y), r.max + Vec2::splat(8.0));
        box_rects.push(r);
        box_of.push(g);
        placed.shapes.push(
            PlacedShape::new(ShapeKind::Rect {
                rect: r,
                radius: 6.0,
            })
            .stroke(Tone::Line, 1.0)
            .dashed()
            .back(),
        );
        if ts.x > 0.0 {
            box_titles.push((r, title.clone(), ts));
        }
    }
    // 4. Edges. Ports spread along each step's sides by where the other
    // end is.
    let mut out_ports: Vec<Vec<(f32, usize)>> = vec![Vec::new(); n];
    let mut in_ports: Vec<Vec<(f32, usize)>> = vec![Vec::new(); n];
    for (k, d) in dag.iter().enumerate() {
        if let Some((a, b)) = *d {
            if !reversed[k] && lane(a) == lane(b) {
                out_ports[a].push((across[b], k));
                in_ports[b].push((across[a], k));
            }
        }
    }
    let mut out_off: HashMap<usize, f32> = HashMap::new();
    let mut in_off: HashMap<usize, f32> = HashMap::new();
    for v in 0..n {
        let half = split(sizes[v]).1 / 2.0;
        let room = match flow.nodes[v].shape {
            Shape::Diamond | Shape::Circle => half * 0.5,
            _ => half * 0.8,
        };
        for (list, map) in [
            (&mut out_ports[v], &mut out_off),
            (&mut in_ports[v], &mut in_off),
        ] {
            list.sort_by(|x, y| x.0.total_cmp(&y.0));
            let m = list.len();
            let step = if m > 1 {
                (2.0 * room / (m - 1) as f32).min(20.0)
            } else {
                0.0
            };
            for (i, &(_, k)) in list.iter().enumerate() {
                map.insert(k, (i as f32 - (m - 1) as f32 / 2.0) * step);
            }
        }
    }
    let mut grown: Vec<Rect> = node_rects.iter().map(|r| r.expand(4.0)).collect();
    // Walls outside the lanes keep detours inside them.
    let far = 1.0e4;
    let inner = frame.shrink(2.0);
    grown.extend([
        Rect::from_min_max(pos2(-far, -far), pos2(far, inner.top())),
        Rect::from_min_max(pos2(-far, inner.bottom()), pos2(far, far)),
        Rect::from_min_max(pos2(-far, -far), pos2(inner.left(), far)),
        Rect::from_min_max(pos2(inner.right(), -far), pos2(far, far)),
    ]);
    let others = |a: usize, b: usize| -> Vec<Rect> {
        grown
            .iter()
            .enumerate()
            .filter(|(i, _)| *i != a && *i != b)
            .map(|(_, r)| *r)
            .collect()
    };
    let (along_v, across_v) = {
        let a = match dir {
            Dir::Down => Vec2::new(0.0, 1.0),
            Dir::Up => Vec2::new(0.0, -1.0),
            Dir::Right => Vec2::new(1.0, 0.0),
            Dir::Left => Vec2::new(-1.0, 0.0),
        };
        (
            a,
            if vertical {
                Vec2::new(1.0, 0.0)
            } else {
                Vec2::new(0.0, 1.0)
            },
        )
    };
    let mut drawn: Vec<Vec<Pos2>> = Vec::new();
    let mut routes: Vec<Option<Vec<Pos2>>> = vec![None; flow.edges.len()];
    let mut detours = 0usize;
    // Forward edges first, then those running back up the flow, so these
    // can keep off the others.
    let curve_of = |k: usize| flow.edges[k].look.curve.unwrap_or(flow.curve);
    let mut order_k: Vec<usize> = (0..flow.edges.len()).filter(|&k| !reversed[k]).collect();
    order_k.extend((0..flow.edges.len()).filter(|&k| reversed[k]));
    for k in order_k {
        let e = &flow.edges[k];
        if !usable[k] || e.hidden {
            continue;
        }
        let (a, b) = (e.from, e.to);
        let pts: Vec<Pos2> = if a == b {
            let r = node_rects[a];
            let (p, q) = if vertical {
                (
                    pos2(r.right(), r.center().y - 6.0),
                    pos2(r.right(), r.center().y + 6.0),
                )
            } else {
                (
                    pos2(r.center().x - 6.0, r.bottom()),
                    pos2(r.center().x + 6.0, r.bottom()),
                )
            };
            let out = across_v * 26.0;
            let side = along_v.abs() * 14.0;
            super::flowkit::rounded(&[p, p + out - side, q + out + side, q], 8.0)
        } else if !reversed[k] {
            let (la, ca) = split(sizes[a]);
            let (lb, cb) = split(sizes[b]);
            let (ma, mb) = ((start[a] + end[a]) / 2.0, (start[b] + end[b]) / 2.0);
            let straight: Vec<Pos2> = if lane(a) == lane(b) {
                let oa = out_off.get(&k).copied().unwrap_or(0.0);
                let ob = in_off.get(&k).copied().unwrap_or(0.0);
                let p = (
                    ma + reach(border[a], ca / 2.0, la / 2.0, oa),
                    across[a] + oa,
                );
                let q = (
                    mb - reach(border[b], cb / 2.0, lb / 2.0, ob),
                    across[b] + ob,
                );
                let mut out = vec![page(p.0, p.1)];
                bend(p, q, curve_of(k), &page, &mut out);
                out
            } else {
                let lo = start[a].max(start[b]) + 5.0;
                let hi = end[a].min(end[b]) - 5.0;
                let down = across[b] > across[a];
                let sgn = if down { 1.0 } else { -1.0 };
                let near_b = mb - reach(border[b], cb / 2.0, lb / 2.0, 0.0);
                if lo > hi && start[b] < end[a] + 6.0 && ma + 6.0 < near_b {
                    // Out of the side towards the lane, then into the near
                    // end of the step.
                    let ra = reach(border[a], la / 2.0, ca / 2.0, 0.0);
                    super::flowkit::rounded(
                        &[
                            page(ma, across[a] + sgn * ra),
                            page(ma, across[b]),
                            page(near_b, across[b]),
                        ],
                        8.0,
                    )
                } else if lo <= hi {
                    // Straight across the lanes.
                    let x = (lo + hi) / 2.0;
                    let ra = reach(border[a], la / 2.0, ca / 2.0, x - ma);
                    let rb = reach(border[b], lb / 2.0, cb / 2.0, x - mb);
                    vec![page(x, across[a] + sgn * ra), page(x, across[b] - sgn * rb)]
                } else {
                    // Out of the far side, a bend, into the near side.
                    let p = (end[a], across[a]);
                    let q = (start[b], across[b]);
                    let mut out = vec![page(p.0, p.1)];
                    bend(p, q, curve_of(k), &page, &mut out);
                    out
                }
            };
            let obstacles = others(a, b);
            if super::flowkit::path_hits(&straight, &obstacles) && detours < MAX_DETOURS {
                detours += 1;
                super::flowkit::detour(
                    node_rects[a],
                    node_rects[b],
                    &obstacles,
                    &drawn,
                    &[along_v, across_v, -across_v],
                    &[-along_v, across_v, -across_v],
                )
                .map(|mut p| {
                    super::flowkit::onto_shape(&mut p, node_rects[b], flow.nodes[b].shape);
                    p
                })
                .unwrap_or(straight)
            } else {
                straight
            }
        } else {
            // Back up the flow: around the steps, out of the side or the
            // far end, into the target's side or its far end.
            let obstacles = others(a, b);
            let fallback = vec![
                super::flowkit::side_point(node_rects[a], -along_v),
                super::flowkit::side_point(node_rects[b], along_v),
            ];
            if detours < MAX_DETOURS {
                detours += 1;
                super::flowkit::detour(
                    node_rects[a],
                    node_rects[b],
                    &obstacles,
                    &drawn,
                    &[across_v, -across_v, along_v],
                    &[across_v, -across_v, along_v],
                )
                .map(|mut p| {
                    super::flowkit::onto_shape(&mut p, node_rects[b], flow.nodes[b].shape);
                    p
                })
                .unwrap_or(fallback)
            } else {
                fallback
            }
        };
        if pts.len() < 2 {
            continue;
        }
        drawn.push(pts.clone());
        routes[k] = Some(pts);
    }
    // Edges to or from a lane (to its border) or a box inside a lane.
    let group_rect = |g: usize| -> Option<Rect> {
        if let Some(l) = s.lanes.iter().position(|ln| ln.group == Some(g)) {
            return Some(lane_rects[l]);
        }
        box_of.iter().position(|&b| b == g).map(|i| box_rects[i])
    };
    for (k, e) in flow.edges.iter().enumerate() {
        if e.hidden || !(e.from_group || e.to_group) || detours >= MAX_DETOURS {
            continue;
        }
        let end_rect = |i: usize, group: bool| -> Option<(Rect, Option<usize>)> {
            if group {
                group_rect(i).map(|r| (r, None))
            } else {
                node_rects.get(i).map(|r| (*r, Some(i)))
            }
        };
        let (Some((ra, na)), Some((rb, nb))) =
            (end_rect(e.from, e.from_group), end_rect(e.to, e.to_group))
        else {
            continue;
        };
        // A step into the box or lane it is in draws nothing.
        if ra.contains_rect(rb.shrink(1.0)) || rb.contains_rect(ra.shrink(1.0)) {
            continue;
        }
        // Steps, and the lanes' headers, are in the way: the line ends on
        // the lane's or box's border, from outside it.
        let obstacles: Vec<Rect> = grown
            .iter()
            .enumerate()
            .filter(|(i, _)| Some(*i) != na && Some(*i) != nb)
            .map(|(_, r)| *r)
            .chain(head_rects.iter().map(|h| h.shrink(1.0)))
            .collect();
        detours += 1;
        if let Some(mut pts) = super::flowkit::detour(ra, rb, &obstacles, &drawn, &[], &[]) {
            if let Some(b) = nb {
                super::flowkit::onto_shape(&mut pts, node_rects[b], border[b]);
            }
            drawn.push(pts.clone());
            routes[k] = Some(pts);
        }
    }
    // Lines in edge order; labels after, clear of steps, labels and lines.
    let mut line_of: Vec<Option<usize>> = vec![None; flow.edges.len()];
    for (k, route) in routes.iter().enumerate() {
        let Some(pts) = route else { continue };
        let e = &flow.edges[k];
        let mut line = PlacedLine::new(pts.clone());
        line.arrow_end = e.arrow;
        line.arrow_start = e.both;
        line.dashed = e.dashed;
        line.thick = e.thick;
        line.color = e.look.color.map(|[r, g, b]| Tone::Rgb(r, g, b, 255));
        line_of[k] = Some(placed.lines.len());
        placed.lines.push(line);
        // Ends, widths, dashes and running dashes, as the flowchart's.
        let o = e.look.outline;
        let speed = o.flow.unwrap_or(0.0);
        let dash = o.dash.or((speed != 0.0).then_some((9.0, 5.0)));
        let index = placed.lines.len() - 1;
        placed.style_line(
            index,
            super::LineStyle {
                width: o.width,
                dash,
                flow: speed,
                start: e.start,
                end: e.end,
                // Coordinator merge: fin-polish's step-animation fields.
                ..Default::default()
            },
        );
    }
    // Box titles along their top, where no line crosses.
    let mut label_rects: Vec<Rect> = Vec::new();
    {
        let lines: Vec<&[Pos2]> = placed.lines.iter().map(|l| &l.points[..]).collect();
        for (r, title, ts) in &box_titles {
            let band = Rect::from_min_max(r.min, pos2(r.right(), r.top() + ts.y + 8.0));
            let (at, crossed) = super::title_spot(band, *ts, &lines, true);
            let at = pos2(at.x, r.top() + 4.0 + ts.y / 2.0);
            label_rects.push(Rect::from_center_size(at, *ts + Vec2::new(6.0, 2.0)));
            let mut t = PlacedText::new(title.clone(), at)
                .size(0.85)
                .color(Tone::Muted);
            t.ground = crossed;
            placed.texts.push(t);
        }
    }
    // Each line's bounds, so a label spot is tested only against the lines
    // near it (about 1,000 labelled links made this the slow part).
    let line_boxes: Vec<Rect> = placed
        .lines
        .iter()
        .map(|l| Rect::from_points(&l.points).expand(1.0))
        .collect();
    for (k, e) in flow.edges.iter().enumerate() {
        let (Some(own), false) = (line_of[k], e.label.is_empty()) else {
            continue;
        };
        let path = placed.lines[own].points.clone();
        let ls = measure(&e.label) + Vec2::new(8.0, 4.0);
        let total: f32 = path.windows(2).map(|w| (w[1] - w[0]).length()).sum();
        let point_at = |t: f32| {
            let mut left = total * t;
            for w in path.windows(2) {
                let d = (w[1] - w[0]).length();
                if d >= left {
                    return w[0] + (w[1] - w[0]) * (left / d.max(1e-3));
                }
                left -= d;
            }
            path[path.len() - 1]
        };
        let on_lines = |r: Rect| {
            placed.lines.iter().enumerate().any(|(i, l)| {
                i != own
                    && line_boxes[i].intersects(r)
                    && l.points.windows(2).any(|w| {
                        (0..=6).any(|s| r.contains(w[0] + (w[1] - w[0]) * (s as f32 / 6.0)))
                    })
            })
        };
        let mut best = None;
        for strict in [true, false] {
            for t in [0.5, 0.38, 0.62, 0.28, 0.72, 0.2, 0.8] {
                let p = point_at(t);
                let r = Rect::from_center_size(p, ls);
                if !label_rects.iter().any(|q| q.intersects(r))
                    && !node_rects.iter().any(|q| q.intersects(r))
                    && (!strict || !on_lines(r))
                {
                    best = Some(p);
                    break;
                }
            }
            if best.is_some() {
                break;
            }
        }
        let at = best.unwrap_or_else(|| point_at(0.5));
        label_rects.push(Rect::from_center_size(at, ls));
        let mut t = PlacedText::new(e.label.clone(), at).ground();
        t.color = e.look.text.map(|[r, g, b]| Tone::Rgb(r, g, b, 255));
        placed.texts.push(t);
    }
    // Steps.
    for (v, node) in flow.nodes.iter().enumerate() {
        draw_step(node, &labels[v], node_rects[v], label_size(v), &mut placed);
    }
    placed.size = frame.max.to_vec2() + Vec2::splat(MARGIN);
    for r in &node_rects {
        placed.size = placed.size.max(r.max.to_vec2() + Vec2::splat(MARGIN));
    }
    for l in &placed.lines {
        for p in &l.points {
            placed.size = placed.size.max(p.to_vec2() + Vec2::splat(MARGIN));
        }
    }
    placed
}

/// A step drawn as the flowchart draws its nodes: shapes, icons and images,
/// outlines, and the `internal-link` class.
fn draw_step(node: &super::Node, label: &str, rect: Rect, label_size: Vec2, placed: &mut Placed) {
    use super::{Media, Paint, PlacedLink};
    let (paint, mut text) = author_paint(node.colors);
    let mut b = PlacedBox::new(rect, BoxKind::Node(node.shape));
    b.paint = paint;
    let mut at = Some(rect.center());
    let o = node.outline;
    if let Some(m) = &node.media {
        b.paint = Some(Paint {
            fill: None,
            stroke: None,
        });
        at = Some(super::media_shapes(
            rect,
            m,
            label_size,
            paint,
            &mut placed.shapes,
        ));
    } else if node.variant != Variant::Plain || o.width.is_some() || o.dash.is_some() {
        b.paint = Some(Paint {
            fill: None,
            stroke: None,
        });
        let fill = paint.and_then(|p| p.fill).unwrap_or(Tone::Node);
        let stroke = paint.and_then(|p| p.stroke).unwrap_or(Tone::Accent);
        let width = o.width.unwrap_or(1.2);
        if node.variant == Variant::Plain {
            let mut sh = PlacedShape::new(super::box_outline(rect, node.shape))
                .fill(fill)
                .stroke(stroke, width);
            sh.dashed = o.dash.is_some();
            placed.shapes.push(sh);
        } else {
            at = super::shapes::draw(
                rect,
                node.variant,
                fill,
                stroke,
                width,
                o.dash.is_some(),
                &mut placed.shapes,
            );
        }
    }
    placed.boxes.push(b);
    if node.link {
        let target = super::label::plain(&node.label).replace('\n', " ");
        if !target.is_empty() {
            placed.links.push(PlacedLink { rect, target });
            if node.colors.color.is_none() {
                text = Some(Tone::Accent);
            }
        }
    }
    if let Some(at) = at {
        let mut t = PlacedText::new(label.to_owned(), at);
        t.color = text;
        placed.texts.push(t);
    }
    if let Some(Media {
        icon: Some(name), ..
    }) = &node.media
    {
        if node.label.trim().is_empty() && !super::icons::known(name) {
            placed.texts.push(
                PlacedText::new(
                    super::icons::base_name(name),
                    pos2(rect.center().x, rect.bottom() + 9.0),
                )
                .size(0.8)
                .color(Tone::Muted),
            );
        }
    }
}

/// The bend between two route points `p` and `q` (along, across) in the
/// edge's curve style: eased, straight, or a step half way along.
fn bend(
    p: (f32, f32),
    q: (f32, f32),
    curve: super::Curve,
    page: &dyn Fn(f32, f32) -> Pos2,
    out: &mut Vec<Pos2>,
) {
    if (q.1 - p.1).abs() <= 0.5 {
        out.push(page(q.0, q.1));
        return;
    }
    match curve {
        super::Curve::Linear => out.push(page(q.0, q.1)),
        // Coordinator merge: fin-polish's named d3 curves, through the same
        // step-shaped waypoints the flowchart gives them.
        super::Curve::Named(k) => {
            let m = (p.0 + q.0) / 2.0;
            let pts = [page(p.0, p.1), page(m, p.1), page(m, q.1), page(q.0, q.1)];
            out.extend(super::curves::draw(k, &pts).into_iter().skip(1));
        }
        super::Curve::Step => {
            let m = (p.0 + q.0) / 2.0;
            let pts = [page(p.0, p.1), page(m, p.1), page(m, q.1), page(q.0, q.1)];
            out.extend(super::flowkit::rounded(&pts, 6.0).into_iter().skip(1));
        }
        super::Curve::Smooth => {
            for st in 1..=14 {
                let t = st as f32 / 14.0;
                let ease = t * t * (3.0 - 2.0 * t);
                out.push(page(p.0 + (q.0 - p.0) * t, p.1 + (q.1 - p.1) * ease));
            }
        }
    }
}
