//! Git graphs (mermaid slice): `commit` (with `id`, `type` and `tag`),
//! `branch` (with `order`), `checkout`/`switch`, `merge` and `cherry-pick`,
//! drawn left to right (or `TB:`/`BT:`) with a coloured lane per branch.
use super::egui::{pos2, Pos2, Rect};
use super::{
    clean_label, fail, quote, Align, ParseError, Placed, PlacedLine, PlacedShape, PlacedText,
    ShapeKind, Tone, Vec2, MAX_ITEMS,
};
use std::collections::HashMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    Normal,
    Reverse,
    Highlight,
}
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Commit {
    pub id: String,
    /// Whether the id was written (generated ones are not shown).
    pub named: bool,
    pub branch: usize,
    pub parents: Vec<usize>,
    pub kind: Kind,
    pub tags: Vec<String>,
    pub merge: bool,
    pub cherry: Option<usize>,
}
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Branch {
    pub name: String,
    pub order: Option<f32>,
    /// The commit it starts from.
    pub from: Option<usize>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Flow {
    LeftRight,
    TopBottom,
    BottomTop,
}
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Git {
    pub flow: Flow,
    pub commits: Vec<Commit>,
    pub branches: Vec<Branch>,
    /// mm-polish: `showBranches`, `showCommitLabel`, `rotateCommitLabel`
    /// and `parallelCommits`.
    pub show_branches: bool,
    pub show_labels: bool,
    pub rotate: bool,
    pub parallel: bool,
}

/// mm-polish: a commit's generated id, as Mermaid shows one (its number and
/// seven hex digits), but the same every time the diagram is read.
fn generated_id(seq: usize, branch: &str) -> String {
    let mut h: u32 = 0x811c_9dc5;
    for b in branch.bytes().chain((seq as u32).to_le_bytes()) {
        h ^= u32::from(b);
        h = h.wrapping_mul(0x0100_0193);
    }
    h ^= h >> 13;
    h = h.wrapping_mul(0x5bd1_e995);
    h ^= h >> 15;
    format!("{seq}-{:07x}", h & 0x0fff_ffff)
}

/// `key: "value"` attributes after a statement.
fn attributes(text: &str) -> Result<Vec<(String, String)>, String> {
    let mut out = Vec::new();
    let mut rest = text.trim();
    while !rest.is_empty() {
        let Some(colon) = rest.find(':') else {
            return Err(format!("`{}` is not `name: value`", quote(rest)));
        };
        let key = rest[..colon].trim().to_owned();
        let after = rest[colon + 1..].trim_start();
        let (value, next) = if let Some(q) = after.strip_prefix('"') {
            let close = q.find('"').ok_or("a value's `\"` is never closed")?;
            (q[..close].to_owned(), &q[close + 1..])
        } else {
            let end = after.find(char::is_whitespace).unwrap_or(after.len());
            (after[..end].to_owned(), &after[end..])
        };
        out.push((key, value));
        rest = next.trim();
        if out.len() > 16 {
            break;
        }
    }
    Ok(out)
}

pub(crate) fn parse(header: &str, lines: &[(usize, &str)]) -> Result<Git, ParseError> {
    let flow = match header.trim().trim_end_matches(':') {
        "TB" => Flow::TopBottom,
        "BT" => Flow::BottomTop,
        _ => Flow::LeftRight,
    };
    // mm-polish: `mainBranchName` and `mainBranchOrder` change what the
    // first branch is called and where it sits.
    let (main, main_order) = super::reading_config(|c| {
        (
            c.get("gitGraph.mainBranchName")
                .map(|n| clean_label(n))
                .filter(|n| !n.trim().is_empty()),
            c.number(&["gitGraph.mainBranchOrder"]),
        )
    });
    let mut g = Git {
        flow,
        commits: Vec::new(),
        branches: vec![Branch {
            name: main.unwrap_or_else(|| "main".into()),
            order: main_order,
            from: None,
        }],
        show_branches: true,
        show_labels: true,
        rotate: true,
        parallel: false,
    };
    let mut heads: Vec<Option<usize>> = vec![None];
    let mut current = 0usize;
    let mut ids: HashMap<String, usize> = HashMap::new();
    let branch_of = |g: &Git, name: &str| g.branches.iter().position(|b| b.name == name);
    for &(no, line) in lines {
        let st = line.trim();
        if st.is_empty() || st.starts_with("%%") {
            continue;
        }
        if g.commits.len() >= MAX_ITEMS {
            break;
        }
        let word = st.split_whitespace().next().unwrap_or("");
        let rest = st[word.len()..].trim();
        let attrs = |text: &str| {
            attributes(text).map_err(|m| ParseError {
                line: no,
                message: m,
            })
        };
        let add = |g: &mut Git,
                   heads: &mut Vec<Option<usize>>,
                   ids: &mut HashMap<String, usize>,
                   attrs: &[(String, String)],
                   parents: Vec<usize>,
                   merge: bool,
                   cherry: Option<usize>|
         -> Result<(), ParseError> {
            let mut id = None;
            let mut kind = Kind::Normal;
            let mut tags = Vec::new();
            for (k, v) in attrs {
                match k.as_str() {
                    "id" => id = Some(v.clone()),
                    "tag" => tags.push(clean_label(v)),
                    "type" => {
                        kind = match v.as_str() {
                            "NORMAL" => Kind::Normal,
                            "REVERSE" => Kind::Reverse,
                            "HIGHLIGHT" => Kind::Highlight,
                            other => {
                                return Err(ParseError {
                                    line: no,
                                    message: format!(
                                        "`{}` is not a commit type (NORMAL, REVERSE, HIGHLIGHT)",
                                        quote(other)
                                    ),
                                })
                            }
                        }
                    }
                    "parent" | "order" => {}
                    other => {
                        return Err(ParseError {
                            line: no,
                            message: format!("`{}` is not a commit attribute", quote(other)),
                        })
                    }
                }
            }
            let named = id.is_some();
            let id = id.unwrap_or_else(|| generated_id(g.commits.len(), &g.branches[current].name));
            if ids.contains_key(&id) {
                return Err(ParseError {
                    line: no,
                    message: format!("a commit already has the id `{}`", quote(&id)),
                });
            }
            ids.insert(id.clone(), g.commits.len());
            g.commits.push(Commit {
                id: clean_label(&id),
                named,
                branch: current,
                parents,
                kind,
                tags,
                merge,
                cherry,
            });
            heads[current] = Some(g.commits.len() - 1);
            Ok(())
        };
        match word {
            "commit" => {
                let a = attrs(rest)?;
                let parents = heads[current].into_iter().collect();
                add(&mut g, &mut heads, &mut ids, &a, parents, false, None)?;
            }
            "branch" => {
                let name = rest.split_whitespace().next().unwrap_or("");
                if name.is_empty() {
                    return fail(no, "`branch` needs a name");
                }
                let name = clean_label(name);
                if branch_of(&g, &name).is_some() {
                    return fail(no, format!("there is already a branch `{}`", quote(&name)));
                }
                let a = attrs(rest[rest.find(char::is_whitespace).unwrap_or(rest.len())..].trim())?;
                let order = a
                    .iter()
                    .find(|(k, _)| k == "order")
                    .and_then(|(_, v)| v.parse::<f32>().ok());
                if g.branches.len() >= 32 {
                    return fail(no, "a git graph has at most 32 branches");
                }
                g.branches.push(Branch {
                    name,
                    order,
                    from: heads[current],
                });
                heads.push(heads[current]);
                current = g.branches.len() - 1;
            }
            "checkout" | "switch" => {
                let name = clean_label(rest);
                let Some(b) = branch_of(&g, &name) else {
                    return fail(no, format!("there is no branch `{}`", quote(&name)));
                };
                current = b;
            }
            "merge" => {
                let name = clean_label(rest.split_whitespace().next().unwrap_or(""));
                let Some(b) = branch_of(&g, &name) else {
                    return fail(
                        no,
                        format!("there is no branch `{}` to merge", quote(&name)),
                    );
                };
                if b == current {
                    return fail(no, "a branch cannot be merged into itself");
                }
                let Some(other) = heads[b] else {
                    return fail(
                        no,
                        format!("branch `{}` has no commits to merge", quote(&name)),
                    );
                };
                if heads[current] == Some(other) {
                    return fail(no, format!("`{}` is already merged here", quote(&name)));
                }
                let a = attrs(rest[rest.find(char::is_whitespace).unwrap_or(rest.len())..].trim())?;
                let mut parents: Vec<usize> = heads[current].into_iter().collect();
                parents.push(other);
                add(&mut g, &mut heads, &mut ids, &a, parents, true, None)?;
            }
            "cherry-pick" => {
                let a = attrs(rest)?;
                let Some(src) = a.iter().find(|(k, _)| k == "id").map(|(_, v)| v.clone()) else {
                    return fail(
                        no,
                        "`cherry-pick` needs the id of a commit: `cherry-pick id: \"x\"`",
                    );
                };
                let Some(&c) = ids.get(&src) else {
                    return fail(no, format!("no commit has the id `{}`", quote(&src)));
                };
                if g.commits[c].branch == current {
                    return fail(no, "a commit cannot be cherry-picked onto its own branch");
                }
                let tags: Vec<(String, String)> =
                    a.into_iter().filter(|(k, _)| k == "tag").collect();
                let mut attrs = tags;
                // The same commit may be picked onto several branches.
                let mut id = format!("{src}'");
                let mut k = 2;
                while ids.contains_key(&id) {
                    id = format!("{src}'{k}");
                    k += 1;
                }
                attrs.push(("id".into(), id));
                let parents = heads[current].into_iter().collect();
                add(
                    &mut g,
                    &mut heads,
                    &mut ids,
                    &attrs,
                    parents,
                    false,
                    Some(c),
                )?;
                if let Some(last) = g.commits.last_mut() {
                    last.named = false;
                }
            }
            _ => return fail(no, format!("`{}` is not a git graph statement", quote(st))),
        }
    }
    Ok(g)
}

/// fin-polish: a label's box of size `s` centred on `at`, turned by
/// `angle` (radians, clockwise).
fn turned_box(at: Pos2, s: Vec2, angle: f32) -> Vec<Pos2> {
    let (sin, cos) = angle.sin_cos();
    [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)]
        .iter()
        .map(|&(kx, ky)| {
            let (x, y) = (kx * s.x / 2.0, ky * s.y / 2.0);
            pos2(at.x + x * cos - y * sin, at.y + x * sin + y * cos)
        })
        .collect()
}
fn inside(poly: &[Pos2], q: Pos2) -> bool {
    let mut sign = 0.0f32;
    for i in 0..poly.len() {
        let (a, b) = (poly[i], poly[(i + 1) % poly.len()]);
        let c = (b - a).x * (q - a).y - (b - a).y * (q - a).x;
        if c.abs() < 1e-6 {
            continue;
        }
        if sign != 0.0 && c.signum() != sign {
            return false;
        }
        sign = c.signum();
    }
    true
}
/// fin-polish: whether a label box touches a lane or curve, a commit or
/// another label.
pub(crate) fn label_collides(
    poly: &[Pos2],
    lines: &[PlacedLine],
    commits: &[Pos2],
    labels: &[Vec<Pos2>],
) -> bool {
    let mut budget = 20_000usize;
    for l in lines {
        for w in l.points.windows(2) {
            let n = (((w[1] - w[0]).length() / 3.0).ceil() as usize).clamp(1, 400);
            for k in 0..=n {
                budget = budget.saturating_sub(1);
                if budget == 0 {
                    return false;
                }
                if inside(poly, w[0] + (w[1] - w[0]) * (k as f32 / n as f32)) {
                    return true;
                }
            }
        }
    }
    for c in commits {
        for k in 0..12 {
            let a = std::f32::consts::TAU * k as f32 / 12.0;
            if inside(poly, *c + Vec2::new(a.cos(), a.sin()) * 10.0) || inside(poly, *c) {
                return true;
            }
        }
    }
    // Labels: a corner inside the other, or edges that cross (an X).
    let cross = |a: Pos2, b: Pos2, c: Pos2, d: Pos2| {
        let o = |p: Pos2, q: Pos2, r: Pos2| (q - p).x * (r - p).y - (q - p).y * (r - p).x;
        o(a, b, c) * o(a, b, d) < 0.0 && o(c, d, a) * o(c, d, b) < 0.0
    };
    labels.iter().any(|other| {
        other.iter().any(|q| inside(poly, *q))
            || poly.iter().any(|q| inside(other, *q))
            || (0..poly.len()).any(|i| {
                (0..other.len()).any(|j| {
                    cross(
                        poly[i],
                        poly[(i + 1) % poly.len()],
                        other[j],
                        other[(j + 1) % other.len()],
                    )
                })
            })
    })
}

pub(crate) fn layout(g: &Git, measure: &dyn Fn(&str) -> Vec2) -> Placed {
    const MARGIN: f32 = 16.0;
    let mut placed = Placed::default();
    let horizontal = g.flow == Flow::LeftRight;
    // mm-polish: every commit's label (generated ids too), turned when
    // `rotateCommitLabel` is on in a left-to-right graph; otherwise the
    // steps widen until labels fit side by side.
    let label_of = |i: usize| -> Option<String> {
        let c = &g.commits[i];
        if let Some(src) = c.cherry {
            return Some(format!("cherry-pick: {}", g.commits[src].id));
        }
        g.show_labels.then(|| c.id.clone())
    };
    let turned = horizontal && g.rotate;
    let widest = (0..g.commits.len())
        .filter_map(label_of)
        .map(|l| measure(&l).x * 0.78)
        .fold(0.0, f32::max);
    let step_len: f32 = if turned || !horizontal {
        54.0
    } else {
        (widest + 14.0).clamp(54.0, 180.0)
    };
    // How far below the lanes turned labels reach.
    let hang = if turned {
        widest * std::f32::consts::FRAC_1_SQRT_2 + 14.0
    } else {
        0.0
    };
    // mm-polish: `parallelCommits` puts commits as far from their parents
    // on one level; otherwise every commit has its own step.
    let level: Vec<usize> = if g.parallel {
        let mut lv = vec![0usize; g.commits.len()];
        for (i, c) in g.commits.iter().enumerate() {
            lv[i] = c
                .parents
                .iter()
                .filter(|&&p| p < i)
                .map(|&p| lv[p] + 1)
                .max()
                .unwrap_or(0);
        }
        lv
    } else {
        (0..g.commits.len()).collect()
    };
    let levels = level.iter().copied().max().map_or(1, |m| m + 1);
    // Top to bottom, labels sit beside commits: lanes make room for them.
    #[allow(non_snake_case)]
    let LANE: f32 = if horizontal {
        52.0
    } else {
        (widest + 34.0).clamp(52.0, 220.0)
    };
    // Lanes: `order` first, then in order of creation; empty branches stay.
    let mut lanes: Vec<usize> = (0..g.branches.len()).collect();
    lanes.sort_by(|&a, &b| {
        let key = |i: usize| g.branches[i].order.unwrap_or(i as f32);
        key(a).total_cmp(&key(b)).then(a.cmp(&b))
    });
    let mut lane_of = vec![0usize; g.branches.len()];
    for (k, &b) in lanes.iter().enumerate() {
        lane_of[b] = k;
    }
    let name_w = g
        .branches
        .iter()
        .map(|b| measure(&b.name).x * 0.9)
        .fold(0.0, f32::max)
        + 22.0;
    let tag_room = if g.commits.iter().any(|c| !c.tags.is_empty()) {
        26.0
    } else {
        0.0
    };
    let n = g.commits.len();
    #[allow(non_snake_case)]
    let STEP = step_len;
    let steps_len = STEP * levels.max(1) as f32;
    // (lane, step) to the page.
    let at = |lane: usize, step: f32| -> Pos2 {
        let l = MARGIN + tag_room + LANE * lane as f32 + LANE / 2.0;
        let s = match g.flow {
            Flow::BottomTop => MARGIN + 30.0 + steps_len - step,
            _ => MARGIN + name_w + 24.0 + step,
        };
        if horizontal {
            pos2(s, l)
        } else {
            pos2(l + name_w * 0.0, s)
        }
    };
    let pos: Vec<Pos2> = g
        .commits
        .iter()
        .enumerate()
        .map(|(i, c)| at(lane_of[c.branch], STEP * level[i] as f32 + STEP / 2.0))
        .collect();
    let step_of = |i: usize| STEP * level[i] as f32 + STEP / 2.0;
    // Lane lines: from where each branch starts to its last commit.
    for (b, branch) in g.branches.iter().enumerate() {
        let tone = Tone::Series((lane_of[b] % 8) as u8);
        let mine: Vec<usize> = (0..n).filter(|&i| g.commits[i].branch == b).collect();
        let first_step = branch
            .from
            .map(step_of)
            .or_else(|| mine.first().map(|&i| step_of(i)))
            .unwrap_or(0.0);
        let last_step = mine
            .last()
            .map(|&i| step_of(i))
            .unwrap_or(first_step)
            .max(first_step);
        if !g.show_branches {
            continue;
        }
        let start = at(
            lane_of[b],
            if b == 0 { 0.0 } else { first_step + STEP * 0.5 },
        );
        let end = at(lane_of[b], last_step + STEP * 0.4);
        placed
            .lines
            .push(PlacedLine::new(vec![start, end]).color(tone).thick());
        // The branch's name at its lane's start.
        let label_at = if horizontal {
            pos2(MARGIN + name_w / 2.0, at(lane_of[b], 0.0).y)
        } else {
            let p = at(lane_of[b], 0.0);
            pos2(
                p.x,
                if g.flow == Flow::BottomTop {
                    p.y + 22.0
                } else {
                    MARGIN + 10.0
                },
            )
        };
        let s = measure(&branch.name) * 0.9;
        placed.shapes.push(
            PlacedShape::new(ShapeKind::Rect {
                rect: Rect::from_center_size(label_at, s + Vec2::new(14.0, 6.0)),
                radius: (s.y + 6.0) / 2.0,
            })
            .fill(tone),
        );
        placed.texts.push(
            PlacedText::new(branch.name.clone(), label_at)
                .size(0.9)
                .strong()
                // fin-polish: `gitBranchLabel0`…`7`.
                .color(
                    super::var_tone(&format!("gitBranchLabel{}", lane_of[b] % 8))
                        .unwrap_or(Tone::OnSeries),
                ),
        );
    }
    // Branch-offs and merges: curves between lanes.
    for (i, c) in g.commits.iter().enumerate() {
        for (k, &p) in c.parents.iter().enumerate() {
            let (a, b) = (pos[p], pos[i]);
            if g.commits[p].branch == c.branch {
                continue;
            }
            let from_lane = g.commits[p].branch;
            let tone = if k == 0 {
                Tone::Series((lane_of[c.branch] % 8) as u8)
            } else {
                Tone::Series((lane_of[from_lane] % 8) as u8)
            };
            let mut pts = vec![a];
            let (c1, c2) = if horizontal {
                (
                    pos2(a.x + (b.x - a.x) * 0.6, a.y),
                    pos2(a.x + (b.x - a.x) * 0.4, b.y),
                )
            } else {
                (
                    pos2(a.x, a.y + (b.y - a.y) * 0.6),
                    pos2(b.x, a.y + (b.y - a.y) * 0.4),
                )
            };
            for s in 1..=14 {
                let t = s as f32 / 14.0;
                let u = 1.0 - t;
                let q = a.to_vec2() * (u * u * u)
                    + c1.to_vec2() * (3.0 * u * u * t)
                    + c2.to_vec2() * (3.0 * u * t * t)
                    + b.to_vec2() * (t * t * t);
                pts.push(q.to_pos2());
            }
            placed.lines.push(PlacedLine::new(pts).color(tone).thick());
        }
        if let Some(src) = c.cherry {
            placed.lines.push(
                PlacedLine::new(vec![pos[src], pos[i]])
                    .color(Tone::Series((lane_of[g.commits[src].branch] % 8) as u8))
                    .dashed()
                    .quiet(),
            );
        }
    }
    let mut label_boxes: Vec<Vec<Pos2>> = Vec::new();
    for (i, c) in g.commits.iter().enumerate() {
        let tone = Tone::Series((lane_of[c.branch] % 8) as u8);
        let p = pos[i];
        match c.kind {
            Kind::Highlight => placed.shapes.push(
                PlacedShape::new(ShapeKind::Rect {
                    rect: Rect::from_center_size(p, Vec2::splat(16.0)),
                    radius: 2.0,
                })
                // fin-polish: `gitInv0`…`7`.
                .fill(super::var_tone(&format!("gitInv{}", lane_of[c.branch] % 8)).unwrap_or(tone))
                .stroke(Tone::Paper, 2.0),
            ),
            _ => placed.shapes.push(
                PlacedShape::new(ShapeKind::Ellipse {
                    center: p,
                    radius: Vec2::splat(if c.merge { 9.0 } else { 8.0 }),
                })
                .fill(if c.merge { Tone::Paper } else { tone })
                .stroke(
                    if c.merge { tone } else { Tone::Paper },
                    if c.merge { 3.0 } else { 2.0 },
                ),
            ),
        }
        if c.merge {
            placed.shapes.push(
                PlacedShape::new(ShapeKind::Ellipse {
                    center: p,
                    radius: Vec2::splat(3.5),
                })
                .fill(tone),
            );
        }
        if c.kind == Kind::Reverse {
            for (a, b) in [
                (Vec2::new(-4.0, -4.0), Vec2::new(4.0, 4.0)),
                (Vec2::new(-4.0, 4.0), Vec2::new(4.0, -4.0)),
            ] {
                placed.shapes.push(
                    PlacedShape::new(ShapeKind::Polyline(vec![p + a, p + b]))
                        .stroke(Tone::OnSeries, 2.0),
                );
            }
        }
        if c.cherry.is_some() {
            placed.shapes.push(
                PlacedShape::new(ShapeKind::Ellipse {
                    center: p,
                    radius: Vec2::splat(2.8),
                })
                .fill(Tone::OnSeries),
            );
        }
        // The id under the commit (turned to hang down to the right in a
        // left-to-right graph), tags above it.
        if let Some(label) = label_of(i) {
            // fin-polish: placed where it touches no lane, curve, commit or
            // other label (turned down to the right, down to the left, or
            // flat below or beside), on a ground of its own.
            let size = super::var_number("commitLabelFontSize")
                .map_or(0.78, |px| (px / 10.0 * 0.78).clamp(0.4, 2.0));
            let s = measure(&label) * size;
            let d = std::f32::consts::FRAC_1_SQRT_2;
            let q4 = std::f32::consts::FRAC_PI_4;
            let mut tries: Vec<(Pos2, f32)> = Vec::new();
            if turned {
                tries.push((
                    pos2(p.x - 4.0 + s.x / 2.0 * d, p.y + 12.0 + s.x / 2.0 * d),
                    q4,
                ));
                tries.push((
                    pos2(p.x + 4.0 - s.x / 2.0 * d, p.y + 12.0 + s.x / 2.0 * d),
                    -q4,
                ));
                tries.push((
                    pos2(p.x + 2.0 + s.x / 2.0 * d, p.y + 20.0 + s.x / 2.0 * d),
                    q4,
                ));
                if c.tags.is_empty() {
                    // Up the other way, when no tag sits above.
                    tries.push((
                        pos2(p.x - 4.0 + s.x / 2.0 * d, p.y - 12.0 - s.x / 2.0 * d),
                        -q4,
                    ));
                    tries.push((
                        pos2(p.x + 4.0 - s.x / 2.0 * d, p.y - 12.0 - s.x / 2.0 * d),
                        q4,
                    ));
                }
            }
            if horizontal {
                tries.push((pos2(p.x, p.y + 14.0 + s.y / 2.0), 0.0));
                if c.tags.is_empty() {
                    tries.push((pos2(p.x, p.y - 14.0 - s.y / 2.0), 0.0));
                }
            } else {
                tries.push((pos2(p.x + 14.0 + s.x / 2.0, p.y), 0.0));
                tries.push((pos2(p.x - 14.0 - s.x / 2.0, p.y), 0.0));
            }
            let pad = Vec2::new(3.0, 2.0);
            // Each place, and then each a little further from the lane.
            let fallback = tries[tries.len().min(if turned { 4 } else { 1 }) - 1];
            let mut chosen = None;
            'search: for extra in [0.0f32, 8.0, 16.0, 26.0, 38.0, 52.0, 70.0] {
                for &(at, a) in &tries {
                    let away = if horizontal {
                        Vec2::new(0.0, if at.y < p.y { -extra } else { extra })
                    } else {
                        Vec2::new(if at.x < p.x { -extra } else { extra }, 0.0)
                    };
                    let poly = turned_box(at + away, s + pad * 2.0, a);
                    if !label_collides(&poly, &placed.lines, &pos, &label_boxes) {
                        chosen = Some((at + away, a));
                        break 'search;
                    }
                }
            }
            let chosen = chosen.unwrap_or(fallback);
            let (at, angle) = chosen;
            let poly = turned_box(at, s + pad * 2.0, angle);
            placed.shapes.push(
                PlacedShape::new(ShapeKind::Polygon(poly.clone()))
                    .fill(super::var_tone("commitLabelBackground").unwrap_or(Tone::Paper)),
            );
            label_boxes.push(poly);
            placed.texts.push(
                PlacedText::new(label, at)
                    .size(size)
                    .color(super::var_tone("commitLabelColor").unwrap_or(Tone::Muted)),
            );
            if angle != 0.0 {
                let k = placed.texts.len() - 1;
                placed.text_angles.push((k, angle));
            }
        }
        let mut offset = 0.0;
        // fin-polish: `tagLabelFontSize`, `tagLabelBackground`,
        // `tagLabelBorder`, `tagLabelColor`.
        let tag_size = super::var_number("tagLabelFontSize")
            .map_or(0.8, |px| (px / 10.0 * 0.8).clamp(0.4, 2.0));
        for tag in &c.tags {
            let s = measure(tag) * tag_size;
            let center = if horizontal {
                pos2(p.x, p.y - 22.0 - s.y / 2.0 - offset)
            } else {
                pos2(p.x - 18.0 - s.x / 2.0 - 8.0, p.y - offset)
            };
            let r = Rect::from_center_size(center, s + Vec2::new(12.0, 6.0));
            let tip = 6.0;
            placed.shapes.push(
                PlacedShape::new(ShapeKind::Polygon(vec![
                    pos2(r.left() - tip, r.center().y),
                    r.left_top(),
                    r.right_top(),
                    r.right_bottom(),
                    r.left_bottom(),
                ]))
                .fill(super::var_tone("tagLabelBackground").unwrap_or(Tone::Note))
                .stroke(
                    super::var_tone("tagLabelBorder").unwrap_or(Tone::Quiet),
                    1.0,
                ),
            );
            placed.texts.push(
                PlacedText::new(tag.clone(), center)
                    .size(tag_size)
                    .color(super::var_tone("tagLabelColor").unwrap_or(Tone::Ink))
                    .align(Align::Center),
            );
            offset += s.y + 10.0;
        }
    }
    let mut size = Vec2::ZERO;
    for l in &placed.lines {
        for p in &l.points {
            size = size.max(p.to_vec2());
        }
    }
    for p in &pos {
        size = size.max(p.to_vec2() + Vec2::splat(12.0));
    }
    for t in &placed.texts {
        let s = measure(&t.text) * t.size;
        size = size.max(t.center.to_vec2() + s / 2.0);
    }
    let mut min = Vec2::splat(f32::INFINITY);
    for t in &placed.texts {
        let s = measure(&t.text) * t.size;
        min = min.min(t.center.to_vec2() - s / 2.0);
    }
    for p in &pos {
        min = min.min(p.to_vec2() - Vec2::splat(40.0));
    }
    if turned {
        for p in &pos {
            size.y = size.y.max(p.y + hang);
        }
    }
    let shift = Vec2::new((MARGIN - min.x).max(0.0), (MARGIN - min.y).max(0.0));
    if shift != Vec2::ZERO {
        super::paint::translate(&mut placed, shift);
        size += shift;
    }
    placed.size = size + Vec2::splat(MARGIN);
    // fin-polish: `gitGraph.diagramPadding`.
    super::pad_drawing(&mut placed, &["gitGraph.diagramPadding"]);
    placed
}

/// mm-polish: git graph settings (`gitGraph.showBranches`,
/// `showCommitLabel`, `rotateCommitLabel`, `parallelCommits`).
pub(crate) fn configure(g: &mut Git, cfg: &super::config::Config) {
    if let Some(v) = cfg.flag(&["gitGraph.showBranches", "showBranches"]) {
        g.show_branches = v;
    }
    if let Some(v) = cfg.flag(&["gitGraph.showCommitLabel", "showCommitLabel"]) {
        g.show_labels = v;
    }
    if let Some(v) = cfg.flag(&["gitGraph.rotateCommitLabel", "rotateCommitLabel"]) {
        g.rotate = v;
    }
    if let Some(v) = cfg.flag(&["gitGraph.parallelCommits", "parallelCommits"]) {
        g.parallel = v;
    }
}
