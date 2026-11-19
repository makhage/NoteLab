//! Ishikawa (fishbone) diagrams (mm-charts slice, `ishikawa-beta` or
//! `ishikawa`): the first line names the effect, drawn as the head at the
//! right end of the spine; the lines at the shallowest indentation after
//! it are the categories, drawn as bones above and below the spine in
//! turn; deeper lines are causes, nested by indentation, each on its own
//! row along its bone (sub-causes hang from their cause by a twig).
//! Settings: `ishikawa.diagramPadding` (`useMaxWidth` has nothing to do:
//! a diagram always fits its note's column).
use super::charts_kit::{self as kit, fit_lines, right_text};
use super::egui::{pos2, Rect};
use super::{
    clean_label, Placed, PlacedLine, PlacedShape, PlacedText, ShapeKind, Tone, Vec2, MAX_DEPTH,
    MAX_NODES,
};

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Cause {
    pub label: String,
    /// `None` for a category.
    pub parent: Option<usize>,
    /// 0 for a category.
    pub depth: usize,
}
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Ishikawa {
    pub effect: String,
    pub causes: Vec<Cause>,
    /// `ishikawa.diagramPadding`, in Mermaid's pixels.
    pub padding: f32,
}
impl Ishikawa {
    pub(crate) fn categories(&self) -> usize {
        self.causes.iter().filter(|c| c.parent.is_none()).count()
    }
}

pub(crate) fn parse(lines: &[(usize, &str)]) -> Result<Ishikawa, super::ParseError> {
    let lines: Vec<(usize, &str)> = lines
        .iter()
        .copied()
        .filter(|(_, l)| !l.trim().is_empty() && !l.trim().starts_with("%%"))
        .collect();
    let padding = kit::num(&kit::config(), &["ishikawa.diagramPadding"])
        .map_or(20.0, |p| p.clamp(0.0, 400.0));
    let Some(&(_, first)) = lines.first() else {
        return Ok(Ishikawa {
            effect: String::new(),
            causes: Vec::new(),
            padding,
        });
    };
    let mut fish = Ishikawa {
        effect: clean_label(first),
        causes: Vec::new(),
        padding,
    };
    let base = lines[1..]
        .iter()
        .map(|(_, l)| kit::indent(l))
        .min()
        .unwrap_or(0);
    let mut stack: Vec<(usize, usize)> = Vec::new();
    for &(_, line) in &lines[1..] {
        if fish.causes.len() >= MAX_NODES {
            break;
        }
        let ind = kit::indent(line);
        while stack.last().is_some_and(|&(d, _)| d >= ind) {
            stack.pop();
        }
        let mut parent = if ind <= base {
            None
        } else {
            stack.last().map(|&(_, i)| i)
        };
        while let Some(p) = parent {
            if fish.causes[p].depth + 1 < MAX_DEPTH {
                break;
            }
            parent = fish.causes[p].parent;
        }
        let depth = parent.map_or(0, |p| fish.causes[p].depth + 1);
        fish.causes.push(Cause {
            label: clean_label(line),
            parent,
            depth,
        });
        stack.push((ind, fish.causes.len() - 1));
    }
    Ok(fish)
}

/// How far a bone leans left for each point it rises.
const SLOPE: f32 = 0.5;
const TWIG: f32 = 16.0;

/// A cause on its bone, in reading order: its fitted label, depth, the row
/// of its parent cause (`None` under the category) and its label's width.
struct Row {
    label: String,
    depth: usize,
    parent_row: Option<usize>,
    width: f32,
}

fn rows_of(fish: &Ishikawa, cat: usize, measure: &dyn Fn(&str) -> Vec2) -> Vec<Row> {
    let mut out = Vec::new();
    let mut kids: Vec<Vec<usize>> = vec![Vec::new(); fish.causes.len()];
    for (i, c) in fish.causes.iter().enumerate() {
        if let Some(p) = c.parent {
            kids[p].push(i);
        }
    }
    // Depth first, bounded by the node cap.
    let mut todo: Vec<(usize, Option<usize>)> =
        kids[cat].iter().rev().map(|&k| (k, None)).collect();
    while let Some((i, parent_row)) = todo.pop() {
        let c = &fish.causes[i];
        let size = if c.depth <= 1 { 1.0 } else { 0.9 };
        let label = fit_lines(&c.label, 210.0, 2, size, measure).replace('\n', " ");
        let label = kit::elide(&label, 230.0, size, measure);
        let width = kit::measured(&label, size, measure).x;
        out.push(Row {
            label,
            depth: c.depth,
            parent_row,
            width,
        });
        let row = out.len() - 1;
        for &k in kids[i].iter().rev() {
            todo.push((k, Some(row)));
        }
    }
    out
}

pub(crate) fn layout(fish: &Ishikawa, measure: &dyn Fn(&str) -> Vec2) -> Placed {
    let mut placed = Placed::default();
    let line_h = measure("Ag").y;
    // Above the spine a cause's label leans with its bone: it ends further
    // left so its top clears the bone.
    let lean = |top: bool, row: &Row| {
        if top && row.parent_row.is_none() {
            (line_h + 3.0) * SLOPE
        } else {
            0.0
        }
    };
    let row_h = line_h + 13.0;
    let cats: Vec<usize> = (0..fish.causes.len())
        .filter(|&i| fish.causes[i].parent.is_none())
        .collect();
    let rows: Vec<Vec<Row>> = cats.iter().map(|&c| rows_of(fish, c, measure)).collect();
    let labels: Vec<String> = cats
        .iter()
        .map(|&c| fit_lines(&fish.causes[c].label, 170.0, 2, 1.0, &kit::bolded(measure)))
        .collect();
    let label_h = |k: usize| labels[k].lines().count().max(1) as f32 * line_h + 12.0;
    // Bone heights: every bone on a side as tall as that side needs.
    let need = |k: usize| 14.0 + rows[k].len() as f32 * row_h + 12.0;
    let top_len = (0..cats.len()).step_by(2).map(need).fold(56.0f32, f32::max);
    let bottom_len = (1..cats.len()).step_by(2).map(need).fold(56.0f32, f32::max);
    // Each row's line: its distance from the spine, its right end (anchor)
    // relative to the bone's foot and its left end, for a bone of height
    // `len`. Above the spine rows run from the category down to the spine;
    // under it, from the spine down to the category, so both read top to
    // bottom with sub-causes under their cause, and labels sit on their
    // lines.
    let geometry = |k: usize, len: f32| -> Vec<(f32, f32, f32)> {
        let top = k % 2 == 0;
        let list = &rows[k];
        let h_of = |r: usize| {
            if top {
                len - 14.0 - (r as f32 + 1.0) * row_h + 6.0
            } else {
                (r as f32 + 1.0) * row_h + 6.0
            }
        };
        // The last row of each row's subtree (rows are depth first).
        let mut end: Vec<usize> = (0..list.len()).collect();
        for r in (0..list.len()).rev() {
            if let Some(p) = list[r].parent_row {
                end[p] = end[p].max(end[r]);
            }
        }
        let mut out: Vec<(f32, f32, f32)> = Vec::new();
        for (r, row) in list.iter().enumerate() {
            let h = h_of(r);
            let anchor = match row.parent_row {
                None => -h * SLOPE,
                // Under the spine the bone leans left as it goes down: the
                // twig keeps clear of it at the subtree's lowest row.
                Some(p) if !top => (out[p].1 - TWIG).min(-h_of(end[p]) * SLOPE - TWIG),
                Some(p) => out[p].1 - TWIG,
            };
            let left = anchor - lean(top, row) - 8.0 - row.width - 6.0;
            out.push((h, anchor, left));
        }
        out
    };
    // Pairs of bones (one above, one under) from the head leftwards.
    let mut x = 0.0f32;
    let mut feet = vec![0.0f32; cats.len()];
    let mut pair = 0;
    while pair * 2 < cats.len() {
        let members: Vec<usize> = (pair * 2..(pair * 2 + 2).min(cats.len())).collect();
        let reach_right = members
            .iter()
            .map(|&k| {
                let len = if k % 2 == 0 { top_len } else { bottom_len };
                let lw = kit::measured_bold(&labels[k], 1.0, measure).x + 22.0;
                (-len * SLOPE + lw / 2.0).max(0.0)
            })
            .fold(0.0f32, f32::max);
        let foot = x - reach_right - if pair == 0 { 40.0 } else { 26.0 };
        let reach_left = members
            .iter()
            .map(|&k| {
                let len = if k % 2 == 0 { top_len } else { bottom_len };
                let lw = kit::measured_bold(&labels[k], 1.0, measure).x + 22.0;
                geometry(k, len)
                    .iter()
                    .map(|g| -g.2)
                    .fold(len * SLOPE + lw / 2.0, f32::max)
            })
            .fold(0.0f32, f32::max);
        for &k in &members {
            feet[k] = foot;
        }
        x = foot - reach_left;
        pair += 1;
    }
    let spine_left = x - 16.0;
    let spine_y = 0.0f32;
    // The head: the effect in a pointed box at the spine's right end.
    let effect = fit_lines(&fish.effect, 170.0, 3, 1.05, &kit::bolded(measure));
    let es = kit::measured_bold(&effect, 1.05, measure);
    let tall = es.y + 26.0;
    let tip = tall / 2.0 * 0.7;
    let head = Rect::from_min_size(
        pos2(0.0, spine_y - tall / 2.0),
        Vec2::new(es.x + 32.0 + tip, tall),
    );
    placed.shapes.push(
        PlacedShape::new(ShapeKind::Polygon(vec![
            head.left_top(),
            pos2(head.right() - tip, head.top()),
            pos2(head.right(), head.center().y),
            pos2(head.right() - tip, head.bottom()),
            head.left_bottom(),
        ]))
        .fill(Tone::Soft(4))
        .stroke(Tone::Series(4), 1.6),
    );
    placed.texts.push(
        PlacedText::new(
            effect,
            pos2(
                head.left() + (head.width() - tip) / 2.0 + 2.0,
                head.center().y,
            ),
        )
        .size(1.05)
        .strong()
        .color(Tone::Ink),
    );
    placed.lines.push(
        PlacedLine::new(vec![pos2(spine_left, spine_y), pos2(head.left(), spine_y)])
            .thick()
            .color(Tone::Ink),
    );
    // A small tail.
    placed.shapes.push(
        PlacedShape::new(ShapeKind::Polygon(vec![
            pos2(spine_left, spine_y),
            pos2(spine_left - 16.0, spine_y - 12.0),
            pos2(spine_left - 10.0, spine_y),
            pos2(spine_left - 16.0, spine_y + 12.0),
        ]))
        .fill(Tone::Ink),
    );
    for k in 0..cats.len() {
        let top = k % 2 == 0;
        let s = if top { -1.0 } else { 1.0 };
        let len = if top { top_len } else { bottom_len };
        let foot = feet[k];
        let world = |dx: f32, h: f32| pos2(foot + dx, spine_y + s * h);
        let hue = (k % 8) as u8;
        placed.shapes.push(
            PlacedShape::new(ShapeKind::Polyline(vec![
                world(0.0, 0.0),
                world(-len * SLOPE, len),
            ]))
            .stroke(Tone::Series(hue), 2.0),
        );
        let lw = kit::measured_bold(&labels[k], 1.0, measure).x + 22.0;
        let lh = label_h(k);
        let end = world(-len * SLOPE, len);
        let label_rect =
            Rect::from_center_size(pos2(end.x, end.y + s * (lh / 2.0 + 1.0)), Vec2::new(lw, lh));
        placed.shapes.push(
            PlacedShape::new(ShapeKind::Rect {
                rect: label_rect,
                radius: 6.0,
            })
            .fill(Tone::Soft(hue))
            .stroke(Tone::Series(hue), 1.4),
        );
        placed.texts.push(
            PlacedText::new(labels[k].clone(), label_rect.center())
                .strong()
                .color(Tone::Ink),
        );
        let geo = geometry(k, len);
        for (r, row) in rows[k].iter().enumerate() {
            let (h, anchor, left) = geo[r];
            let line_y = spine_y + s * h;
            if let Some(p) = row.parent_row {
                // The twig from the parent's line down to this row.
                let ph = geo[p].0;
                placed
                    .lines
                    .push(PlacedLine::new(vec![world(anchor, ph), world(anchor, h)]));
            }
            placed
                .lines
                .push(PlacedLine::new(vec![world(left, h), world(anchor, h)]));
            let size = if row.depth <= 1 { 1.0 } else { 0.9 };
            let text_y = line_y - (line_h * size / 2.0 + 3.0);
            let mut t = right_text(
                row.label.clone(),
                foot + anchor - lean(top, row) - 8.0,
                text_y,
                size,
                measure,
            );
            t = t.color(if row.depth <= 1 {
                Tone::Ink
            } else {
                Tone::Muted
            });
            placed.texts.push(t);
        }
    }
    kit::finish(&mut placed, measure, fish.padding * 0.8);
    placed
}
