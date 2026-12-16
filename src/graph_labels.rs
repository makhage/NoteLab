//! Graph labels slice (graphlabels): the pure side of labelling a dense
//! graph.
//!
//! - A label placer: each label tries spots around its mark (right, left,
//!   below, above, the diagonals, then further out with a leader line),
//!   greedily in priority order, against a uniform grid of what is already
//!   taken (controls, marks, labels), so the work stays near-linear. Labels
//!   never leave the view, and a label keeps last frame's spot while it is
//!   still free, so labels do not jump while the camera moves.
//! - Text fitting: a title wraps onto two lines (preferring a break at a
//!   separator such as " — "); when a cut is unavoidable the distinctive
//!   part stays (a part shared with other visible labels is shortened
//!   first, else the middle is elided).
//! - The hub arrangement: a locked note's many neighbours in two columns
//!   that curve around it, grouped by folder, labels facing outward.
//! - Region anchors: where a folder's name goes (its notes' median).
//!
//! Everything here is deterministic and bounded by its input.
use eframe::egui::{Pos2, Rect, Vec2};
use std::collections::HashMap;

// ------------------------------------------------------------------ the grid

/// What a rectangle in the grid is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// A control floating on the paper (header, legend, card, minimap).
    Overlay,
    /// A note's mark, by node.
    Mark(u32),
    /// A placed label, by node (or a heading, `u32::MAX`).
    Label(u32),
    /// Text a label should avoid if it can (a region's name).
    Soft,
}

/// A uniform grid over the view: each cell lists the rectangles touching it.
pub struct Grid {
    bounds: Rect,
    cell: f32,
    cols: usize,
    rows: usize,
    cells: Vec<Vec<u32>>,
    items: Vec<(Rect, Kind)>,
}
impl Grid {
    pub fn new(bounds: Rect, cell: f32) -> Self {
        let cell = cell.max(4.0);
        let cols = ((bounds.width() / cell).ceil() as usize).clamp(1, 4096);
        let rows = ((bounds.height() / cell).ceil() as usize).clamp(1, 4096);
        Self {
            bounds,
            cell,
            cols,
            rows,
            cells: vec![Vec::new(); cols * rows],
            items: Vec::new(),
        }
    }
    /// The cells a rectangle touches, clamped to the grid; None when it
    /// lies wholly outside.
    fn span(&self, r: Rect) -> Option<(usize, usize, usize, usize)> {
        if !r.is_finite() || !r.intersects(self.bounds) {
            return None;
        }
        let at = |v: f32, origin: f32, n: usize| {
            (((v - origin) / self.cell).floor().max(0.0) as usize).min(n - 1)
        };
        Some((
            at(r.left(), self.bounds.left(), self.cols),
            at(r.right(), self.bounds.left(), self.cols),
            at(r.top(), self.bounds.top(), self.rows),
            at(r.bottom(), self.bounds.top(), self.rows),
        ))
    }
    pub fn insert(&mut self, r: Rect, kind: Kind) {
        let Some((x0, x1, y0, y1)) = self.span(r) else {
            return;
        };
        let index = self.items.len() as u32;
        self.items.push((r, kind));
        for y in y0..=y1 {
            for x in x0..=x1 {
                self.cells[y * self.cols + x].push(index);
            }
        }
    }
    /// Whatever overlaps `r`, except the mark `own`; soft items count only
    /// when `soft` is set.
    pub fn hits(&self, r: Rect, own: Option<u32>, soft: bool) -> bool {
        self.first_hit(r, own, soft).is_some()
    }
    /// Whether anything of the kinds `which` accepts overlaps `r`.
    pub fn collides(&self, r: Rect, which: impl Fn(Kind) -> bool) -> bool {
        let Some((x0, x1, y0, y1)) = self.span(r) else {
            return false;
        };
        for y in y0..=y1 {
            for x in x0..=x1 {
                for &k in &self.cells[y * self.cols + x] {
                    let (other, kind) = self.items[k as usize];
                    if which(kind) && other.intersects(r) {
                        return true;
                    }
                }
            }
        }
        false
    }
    fn first_hit(&self, r: Rect, own: Option<u32>, soft: bool) -> Option<Kind> {
        let (x0, x1, y0, y1) = self.span(r)?;
        for y in y0..=y1 {
            for x in x0..=x1 {
                for &k in &self.cells[y * self.cols + x] {
                    let (other, kind) = self.items[k as usize];
                    let skip = match kind {
                        Kind::Mark(m) => Some(m) == own,
                        Kind::Soft => !soft,
                        _ => false,
                    };
                    if !skip && other.intersects(r) {
                        return Some(kind);
                    }
                }
            }
        }
        None
    }
    /// How badly `r` collides: labels and controls weigh most, marks less.
    fn cost(&self, r: Rect, own: Option<u32>) -> usize {
        let Some((x0, x1, y0, y1)) = self.span(r) else {
            return 0;
        };
        let mut cost = 0;
        for y in y0..=y1 {
            for x in x0..=x1 {
                for &k in &self.cells[y * self.cols + x] {
                    let (other, kind) = self.items[k as usize];
                    // Each item once: only in the first cell (row by row)
                    // that it and `r` share. Its cells are the ones it was
                    // inserted into, so this needs no list of those seen.
                    let Some((ox0, _, oy0, _)) = self.span(other) else {
                        continue;
                    };
                    if (x, y) != (ox0.max(x0), oy0.max(y0)) {
                        continue;
                    }
                    if !other.intersects(r) {
                        continue;
                    }
                    cost += match kind {
                        Kind::Overlay => 40,
                        Kind::Label(_) => 20,
                        Kind::Mark(m) if Some(m) == own => 0,
                        Kind::Mark(_) => 2,
                        Kind::Soft => 1,
                    };
                }
            }
        }
        cost
    }
}

// ----------------------------------------------------------------- placement

/// Where a label sits around its mark.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Side {
    Right,
    Left,
    Below,
    Above,
    AboveRight,
    BelowRight,
    AboveLeft,
    BelowLeft,
}
pub const SIDES: [Side; 8] = [
    Side::Right,
    Side::Left,
    Side::Below,
    Side::Above,
    Side::AboveRight,
    Side::BelowRight,
    Side::AboveLeft,
    Side::BelowLeft,
];
impl Side {
    /// How text lines align on this side: -1 left, 0 centre, 1 right.
    pub fn align(self) -> i8 {
        match self {
            Side::Right | Side::AboveRight | Side::BelowRight => -1,
            Side::Left | Side::AboveLeft | Side::BelowLeft => 1,
            Side::Above | Side::Below => 0,
        }
    }
    /// The side facing away from `from` (for labels around a centre).
    pub fn outward(at: Pos2, from: Pos2) -> Side {
        let d = at - from;
        if d.x.abs() > d.y.abs() * 0.6 {
            if d.x >= 0.0 {
                Side::Right
            } else {
                Side::Left
            }
        } else if d.y > 0.0 {
            Side::Below
        } else {
            Side::Above
        }
    }
}

/// A spot: a side, and how far out (ring 0 beside the mark; further rings
/// leave room and draw a leader line back).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Slot {
    pub side: Side,
    pub ring: u8,
}
/// Extra distance of each ring, in points.
const RINGS: [f32; 6] = [0.0, 12.0, 28.0, 48.0, 76.0, 112.0];
/// Space between a mark and its label.
const GAP: f32 = 3.0;

/// The label's rectangle for a slot.
pub fn spot(anchor: Pos2, radius: f32, size: Vec2, slot: Slot) -> Rect {
    let g = radius + GAP + RINGS[(slot.ring as usize).min(RINGS.len() - 1)];
    let d = g * std::f32::consts::FRAC_1_SQRT_2;
    let (w, h) = (size.x, size.y);
    let min = match slot.side {
        Side::Right => Pos2::new(anchor.x + g, anchor.y - h / 2.0),
        Side::Left => Pos2::new(anchor.x - g - w, anchor.y - h / 2.0),
        Side::Below => Pos2::new(anchor.x - w / 2.0, anchor.y + g),
        Side::Above => Pos2::new(anchor.x - w / 2.0, anchor.y - g - h),
        Side::AboveRight => Pos2::new(anchor.x + d, anchor.y - d - h),
        Side::BelowRight => Pos2::new(anchor.x + d, anchor.y + d),
        Side::AboveLeft => Pos2::new(anchor.x - d - w, anchor.y - d - h),
        Side::BelowLeft => Pos2::new(anchor.x - d - w, anchor.y + d),
    };
    Rect::from_min_size(min, size)
}

/// One label to place.
#[derive(Clone, Copy, Debug)]
pub struct Request {
    pub id: u32,
    pub anchor: Pos2,
    pub radius: f32,
    /// The plate's size.
    pub size: Vec2,
    /// Always placed (moved out, or as best it can).
    pub must: bool,
    /// The side to try first (outward around a centre).
    pub prefer: Option<Side>,
    /// Rings tried at most (0: beside the mark only).
    pub rings: u8,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placed {
    pub id: u32,
    pub rect: Rect,
    pub slot: Slot,
    /// From the mark's rim to the label, when it moved out.
    pub leader: Option<(Pos2, Pos2)>,
    /// Placed although nothing was free (must-show only).
    pub forced: bool,
}

/// Places labels greedily: call `place` in priority order.
pub struct Placer<'a> {
    pub grid: Grid,
    bounds: Rect,
    previous: &'a HashMap<u32, Slot>,
}
impl<'a> Placer<'a> {
    /// `bounds`: where labels may go (the view, inset). `previous`: each
    /// label's spot last frame.
    pub fn new(bounds: Rect, previous: &'a HashMap<u32, Slot>) -> Self {
        Self {
            grid: Grid::new(bounds, 28.0),
            bounds,
            previous,
        }
    }
    pub fn obstacle(&mut self, r: Rect, kind: Kind) {
        if r.is_positive() {
            self.grid.insert(r, kind);
        }
    }
    /// The slots a request tries, in order: the preferred side (an
    /// arrangement's outward side wins over the past), last frame's, the
    /// rest beside the mark, then further out.
    fn order(&self, r: &Request) -> Vec<Slot> {
        let mut out: Vec<Slot> = Vec::with_capacity(8 * (r.rings as usize + 1) + 2);
        let push = |s: Slot, out: &mut Vec<Slot>| {
            if s.ring <= r.rings && !out.contains(&s) {
                out.push(s);
            }
        };
        if let Some(side) = r.prefer {
            push(Slot { side, ring: 0 }, &mut out);
        }
        if let Some(&s) = self.previous.get(&r.id) {
            push(s, &mut out);
        }
        for ring in 0..=r.rings {
            if let Some(side) = r.prefer {
                push(Slot { side, ring }, &mut out);
            }
            for side in SIDES {
                push(Slot { side, ring }, &mut out);
            }
        }
        out
    }
    /// Place one label, or None when it cannot fit (never for must-show).
    pub fn place(&mut self, r: &Request) -> Option<Placed> {
        let own = Some(r.id);
        let order = self.order(r);
        let inside = |rect: &Rect| self.bounds.contains_rect(*rect);
        // Free of everything (soft text too), then free of all but soft.
        let chosen = [true, false].into_iter().find_map(|soft| {
            order.iter().copied().find(|s| {
                let rect = spot(r.anchor, r.radius, r.size, *s);
                inside(&rect) && !self.grid.hits(rect, own, soft)
            })
        });
        let (slot, forced) = match chosen {
            Some(s) => (s, false),
            None if r.must => {
                // Nowhere free: the least crowded spot in view, else the
                // nearest one pushed into view.
                let best = order
                    .iter()
                    .copied()
                    .filter(|s| inside(&spot(r.anchor, r.radius, r.size, *s)))
                    .min_by_key(|s| self.grid.cost(spot(r.anchor, r.radius, r.size, *s), own));
                (
                    best.unwrap_or(Slot {
                        side: r.prefer.unwrap_or(Side::Right),
                        ring: 0,
                    }),
                    true,
                )
            }
            None => return None,
        };
        let mut rect = spot(r.anchor, r.radius, r.size, slot);
        if !inside(&rect) {
            rect = keep_inside(rect, self.bounds);
        }
        self.grid.insert(rect, Kind::Label(r.id));
        let leader = (slot.ring > 0 || forced).then(|| {
            let end = rect.clamp(r.anchor);
            let start = r.anchor + (end - r.anchor).normalized() * (r.radius + 1.0);
            (start, end)
        });
        Some(Placed {
            id: r.id,
            rect,
            slot,
            leader: leader.filter(|(a, b)| a.distance(*b) > 4.0),
            forced,
        })
    }
}

/// A rectangle moved (not resized) to lie inside `bounds` where it fits.
pub fn keep_inside(r: Rect, bounds: Rect) -> Rect {
    let dx = if r.left() < bounds.left() {
        bounds.left() - r.left()
    } else if r.right() > bounds.right() {
        bounds.right() - r.right()
    } else {
        0.0
    };
    let dy = if r.top() < bounds.top() {
        bounds.top() - r.top()
    } else if r.bottom() > bounds.bottom() {
        bounds.bottom() - r.bottom()
    } else {
        0.0
    };
    r.translate(Vec2::new(dx, dy))
}

// ------------------------------------------------------------------- text

/// Separators that split a title into a head and a tail, best first.
const SEPARATORS: [&str; 6] = [" — ", " – ", ": ", " | ", " - ", " · "];

/// A title's head, separator and tail ("Kestrel Dam — Overview").
pub fn split_parts(text: &str) -> Option<(&str, &str, &str)> {
    SEPARATORS.iter().find_map(|sep| {
        let at = text.find(sep)?;
        let (head, tail) = (&text[..at], &text[at + sep.len()..]);
        (!head.trim().is_empty() && !tail.trim().is_empty()).then_some((head, *sep, tail))
    })
}

/// How many visible labels share a title's head and its tail (1: only
/// this one).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Shared {
    pub head: u16,
    pub tail: u16,
}

/// Counts of heads and tails among the visible labels' texts.
#[derive(Default)]
pub struct Parts<'a> {
    heads: HashMap<&'a str, u32>,
    tails: HashMap<&'a str, u32>,
}
impl<'a> Parts<'a> {
    pub fn add(&mut self, text: &'a str) {
        if let Some((head, _, tail)) = split_parts(text) {
            *self.heads.entry(head).or_default() += 1;
            *self.tails.entry(tail).or_default() += 1;
        }
    }
    pub fn of(&self, text: &str) -> Shared {
        match split_parts(text) {
            Some((head, _, tail)) => Shared {
                head: self.heads.get(head).map_or(0, |c| (*c).min(999) as u16),
                tail: self.tails.get(tail).map_or(0, |c| (*c).min(999) as u16),
            },
            None => Shared::default(),
        }
    }
}

/// The text a label shows: lines joined by '\n', and whether it was cut.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fitted {
    pub text: String,
    pub cut: bool,
}

/// Break `text` into at most `lines` lines no wider than `max` (by
/// `width`), preferring a break at a separator, else the most even break
/// at a space. None when it does not fit.
pub fn wrap(text: &str, max: f32, lines: usize, width: &dyn Fn(&str) -> f32) -> Option<String> {
    if width(text) <= max {
        return Some(text.to_owned());
    }
    if lines < 2 {
        return None;
    }
    // A separator break: "Head —" / "Tail".
    if let Some((head, sep, tail)) = split_parts(text) {
        let first = format!("{head}{}", sep.trim_end());
        if width(&first) <= max && width(tail) <= max {
            return Some(format!("{first}\n{tail}"));
        }
    }
    // The most even break at a space.
    let mut best: Option<(f32, usize)> = None;
    for (i, c) in text.char_indices() {
        if c != ' ' {
            continue;
        }
        let (a, b) = (text[..i].trim_end(), text[i..].trim_start());
        if a.is_empty() || b.is_empty() {
            continue;
        }
        let (wa, wb) = (width(a), width(b));
        if wa <= max && wb <= max {
            let worst = wa.max(wb);
            if best.is_none_or(|(w, _)| worst < w) {
                best = Some((worst, i));
            }
        }
    }
    best.map(|(_, i)| format!("{}\n{}", text[..i].trim_end(), text[i..].trim_start()))
}

/// The first `n` characters.
fn first(text: &str, n: usize) -> &str {
    match text.char_indices().nth(n) {
        Some((at, _)) => &text[..at],
        None => text,
    }
}
/// The last `n` characters.
fn last(text: &str, n: usize) -> &str {
    let count = text.chars().count();
    if n >= count {
        return text;
    }
    match text.char_indices().nth(count - n) {
        Some((at, _)) => &text[at..],
        None => "",
    }
}

/// The largest `k` in 0..=`max` for which `fits(k)` holds (it holds for
/// smaller k whenever for larger), if any.
fn largest(max: usize, fits: impl Fn(usize) -> bool) -> Option<usize> {
    if !fits(0) {
        return None;
    }
    let (mut lo, mut hi) = (0, max);
    while lo < hi {
        let mid = (lo + hi).div_ceil(2);
        if fits(mid) {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    Some(lo)
}

/// Fit a title in `lines` lines of `max` width. It wraps when it can; when
/// a cut is unavoidable it keeps the distinctive part: the part fewer
/// other visible labels share stays whole and the other is shortened
/// (with the tail shared, the head stays; with the head shared, the tail);
/// otherwise the middle is elided, keeping both ends.
pub fn fit(
    text: &str,
    max: f32,
    lines: usize,
    shared: Shared,
    width: &dyn Fn(&str) -> f32,
) -> Fitted {
    let text = text.trim();
    if let Some(t) = wrap(text, max, lines, width) {
        return Fitted {
            text: t,
            cut: false,
        };
    }
    let try_wrap = |candidate: &str| wrap(candidate, max, lines, width);
    if let Some((head, sep, tail)) = split_parts(text) {
        let (h, t) = (shared.head > 1, shared.tail > 1);
        let keep_head = t && (!h || shared.head < shared.tail);
        let keep_tail = h && (!t || shared.tail < shared.head);
        if keep_head {
            let n = tail.chars().count();
            let made = |k: usize| format!("{head}{sep}{}…", first(tail, k).trim_end());
            if let Some(k) = largest(n.saturating_sub(1), |k| try_wrap(&made(k)).is_some()) {
                return Fitted {
                    text: try_wrap(&made(k)).unwrap_or_default(),
                    cut: true,
                };
            }
            // The head alone, marked as cut.
            if let Some(t) = try_wrap(&format!("{}…", head.trim_end())) {
                return Fitted { text: t, cut: true };
            }
        } else if keep_tail {
            let n = head.chars().count();
            let made = |k: usize| format!("{}…{sep}{tail}", first(head, k).trim_end());
            if let Some(k) = largest(n.saturating_sub(1), |k| try_wrap(&made(k)).is_some()) {
                return Fitted {
                    text: try_wrap(&made(k)).unwrap_or_default(),
                    cut: true,
                };
            }
        }
    }
    // The middle elided: as much of both ends as fits.
    let n = text.chars().count();
    let made = |k: usize| {
        let a = k.div_ceil(2);
        let b = k / 2;
        format!(
            "{}…{}",
            first(text, a).trim_end(),
            last(text, b).trim_start()
        )
    };
    match largest(n.saturating_sub(1), |k| try_wrap(&made(k)).is_some()) {
        Some(k) => Fitted {
            text: try_wrap(&made(k)).unwrap_or_default(),
            cut: true,
        },
        None => Fitted {
            text: "…".into(),
            cut: true,
        },
    }
}

// --------------------------------------------------------- hub arrangement

/// A neighbour of a locked hub, for the arrangement.
#[derive(Clone, Debug)]
pub struct Member {
    pub node: usize,
    pub group: usize,
    /// Its direction from the hub now, clockwise from the top (radians).
    pub angle: f32,
    /// Its label's width (screen points).
    pub width: f32,
    /// Order within its group (its title, say).
    pub key: String,
    /// Importance: lower keeps its row first when rows run out.
    pub rank: u32,
}

/// Where a row of the arrangement is, relative to the hub, in screen points.
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    /// The note on this row (None: the group's heading).
    pub node: Option<usize>,
    pub group: usize,
    /// The mark's (or the heading's anchor's) offset from the hub.
    pub at: Vec2,
    /// Right column: labels to the right; left column: to the left.
    pub right: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Arcs {
    pub rows: Vec<Row>,
    /// Members with no row (too many for the room): a compact block of
    /// marks under the hub's own label, without labels.
    pub overflow: Vec<(usize, Vec2)>,
    /// Where the block ends (below the hub), when there is one.
    pub block_bottom: f32,
    /// Everything with its labels, relative to the hub (screen points).
    pub bounds: Rect,
}

/// The layout constants of the arrangement.
#[derive(Clone, Copy, Debug)]
pub struct ArcRoom {
    /// The room for the whole arrangement (screen points).
    pub size: Vec2,
    /// Height of a note's row and of a heading's row.
    pub row: f32,
    pub heading: f32,
    /// The hub's mark radius.
    pub hub: f32,
    /// Widest heading text.
    pub heading_width: f32,
    /// Width kept clear around the hub (for its own label).
    pub centre: f32,
}

/// Arrange a hub's neighbours: two columns curving around it (like the
/// halves of an ellipse), right column top to bottom and left column top to
/// bottom, each group of a folder together under its heading, groups in the
/// order they lay around the hub (so the picture keeps its sense of
/// direction) and the columns balanced. Rows are evenly spaced, so no label
/// overlaps another or a mark, and lines from the hub to each mark never
/// cross a label: each label faces away from the hub, beyond its own mark.
pub fn arcs(members: &[Member], groups: usize, room: ArcRoom) -> Arcs {
    if members.is_empty() {
        return Arcs {
            rows: Vec::new(),
            overflow: Vec::new(),
            block_bottom: 0.0,
            bounds: Rect::from_center_size(Pos2::ZERO, Vec2::ZERO),
        };
    }
    let tau = std::f32::consts::TAU;
    // Each group's direction (circular mean) and members in order.
    let mut by_group: Vec<Vec<&Member>> = vec![Vec::new(); groups.max(1)];
    for m in members {
        by_group[m.group.min(groups.saturating_sub(1))].push(m);
    }
    let capacity = ((room.size.y / room.row).floor() as usize).max(2);
    // Too many: the least important go close to the hub, without a row.
    let mut overflow: Vec<usize> = Vec::new();
    let rows_needed = |by_group: &Vec<Vec<&Member>>| {
        by_group
            .iter()
            .filter(|g| !g.is_empty())
            .map(|g| g.len() as f32 * room.row + room.heading)
            .sum::<f32>()
    };
    let limit = capacity as f32 * room.row * 2.0;
    if rows_needed(&by_group) > limit {
        let mut all: Vec<&Member> = members.iter().collect();
        all.sort_by(|a, b| a.rank.cmp(&b.rank).then(a.node.cmp(&b.node)));
        // The most important `kept` members, still in their groups.
        let kept_of = |kept: usize| -> Vec<Vec<&Member>> {
            let keep: std::collections::HashSet<usize> =
                all[..kept].iter().map(|m| m.node).collect();
            by_group
                .iter()
                .map(|g| {
                    g.iter()
                        .copied()
                        .filter(|m| keep.contains(&m.node))
                        .collect()
                })
                .collect()
        };
        let fits = |kept: usize| rows_needed(&kept_of(kept)) <= limit;
        // Keep as many as fit. The rows needed only grow with the number
        // kept, so bisect for it (each trial is linear) rather than drop
        // one member at a time: a hub may have thousands of neighbours.
        if all.len() > 1 && fits(1) {
            // `lo` always fits; `hi` never does (all of them did not).
            let (mut lo, mut hi) = (1, all.len());
            while hi - lo > 1 {
                let mid = lo + (hi - lo) / 2;
                if fits(mid) {
                    lo = mid;
                } else {
                    hi = mid;
                }
            }
            let trial = kept_of(lo);
            overflow = all[lo..].iter().map(|m| m.node).collect();
            by_group = trial;
        }
    }
    for g in &mut by_group {
        g.sort_by(|a, b| a.key.cmp(&b.key).then(a.node.cmp(&b.node)));
    }
    let mut order: Vec<(f32, usize)> = by_group
        .iter()
        .enumerate()
        .filter(|(_, g)| !g.is_empty())
        .map(|(k, g)| {
            let (sx, sy) = g.iter().fold((0.0, 0.0), |(x, y), m| {
                (x + m.angle.sin(), y + m.angle.cos())
            });
            (sx.atan2(sy).rem_euclid(tau), k)
        })
        .collect();
    order.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
    // Right column: groups facing right, top to bottom; left: the rest,
    // top to bottom (angles descending).
    let height = |g: usize| by_group[g].len() as f32 * room.row + room.heading;
    let mut right: Vec<usize> = order
        .iter()
        .filter(|(a, _)| *a < std::f32::consts::PI)
        .map(|(_, g)| *g)
        .collect();
    let mut left: Vec<usize> = order
        .iter()
        .rev()
        .filter(|(a, _)| *a >= std::f32::consts::PI)
        .map(|(_, g)| *g)
        .collect();
    // Balance: move a group at a column's top or bottom to the other
    // column's same end while that evens them out.
    for _ in 0..groups * 2 {
        let (hr, hl): (f32, f32) = (
            right.iter().map(|&g| height(g)).sum(),
            left.iter().map(|&g| height(g)).sum(),
        );
        let gap = hr - hl;
        let (from, to) = if gap > 0.0 {
            (&mut right, &mut left)
        } else {
            (&mut left, &mut right)
        };
        if from.len() < 2 {
            break;
        }
        // Which end: the group whose move evens the columns most.
        let top = height(from[0]);
        let bottom = height(*from.last().unwrap());
        let better = |h: f32| (gap.abs() - 2.0 * h).abs() < gap.abs();
        if better(bottom) && (bottom <= top || !better(top)) {
            let g = from.pop().unwrap();
            to.push(g);
        } else if better(top) {
            let g = from.remove(0);
            to.insert(0, g);
        } else {
            break;
        }
    }
    // The rows of each column, as (node or heading, group).
    let column = |groups: &[usize]| {
        let mut out: Vec<(Option<usize>, usize, f32)> = Vec::new();
        for &g in groups {
            out.push((None, g, room.heading));
            for m in &by_group[g] {
                out.push((Some(m.node), g, room.row));
            }
        }
        out
    };
    let mut cols = [column(&right), column(&left)];
    // A column still too tall for the room: its last rows move to the
    // other column's end (the group continues there under its heading).
    let tall = |c: &[(Option<usize>, usize, f32)]| c.iter().map(|r| r.2).sum::<f32>();
    let max_height = room.size.y;
    for (a, b) in [(0usize, 1usize), (1, 0)] {
        while tall(&cols[a]) > max_height && tall(&cols[b]) + room.row * 2.0 <= max_height {
            let Some(moved) = cols[a].pop() else {
                break;
            };
            if moved.0.is_none() {
                continue;
            }
            let g = moved.1;
            let continues = cols[b].last().is_some_and(|r| r.1 == g);
            if !continues {
                cols[b].push((None, g, room.heading));
            }
            // Keep the group's order: insert after its heading.
            let at = cols[b]
                .iter()
                .rposition(|r| r.0.is_none() && r.1 == g)
                .map_or(cols[b].len(), |i| i + 1);
            cols[b].insert(at, moved);
        }
    }
    // Geometry: each column's rows evenly spaced and centred on the hub;
    // marks on a curve x(y) = x0 + a·√(1 − (y/b)²).
    let half = |c: &[(Option<usize>, usize, f32)]| tall(c) / 2.0;
    let b = half(&cols[0]).max(half(&cols[1])) + room.row;
    // Near the poles the columns come close to the hub; at their middle
    // (beside the hub's own label) they keep its width clear.
    let x0 = room.hub + 26.0;
    let a_min = (room.centre / 2.0 + 14.0 - x0).max(36.0);
    let widest = |c: &[(Option<usize>, usize, f32)]| {
        c.iter()
            .map(|r| match r.0 {
                Some(node) => members
                    .iter()
                    .find(|m| m.node == node)
                    .map_or(0.0, |m| m.width),
                None => room.heading_width,
            })
            .fold(0.0f32, f32::max)
    };
    let (wr, wl) = (widest(&cols[0]), widest(&cols[1]));
    let a = (room.size.x / 2.0 - x0 - wr.max(wl) - 16.0)
        .min(b * 0.9)
        .max(a_min);
    let mut rows = Vec::new();
    let mut bounds = Rect::from_center_size(Pos2::ZERO, Vec2::splat(room.hub * 2.0 + 8.0));
    for (k, column) in cols.iter().enumerate() {
        let right = k == 0;
        let total = tall(column);
        let mut y = -total / 2.0;
        for (node, group, h) in column {
            let middle = y + h / 2.0;
            y += h;
            let t = (middle / b).clamp(-1.0, 1.0);
            let x = x0 + a * (1.0 - t * t).max(0.0).sqrt();
            let at = Vec2::new(if right { x } else { -x }, middle);
            let w = match node {
                Some(n) => members
                    .iter()
                    .find(|m| m.node == *n)
                    .map_or(0.0, |m| m.width),
                None => room.heading_width,
            };
            let reach = Vec2::new(if right { x + 12.0 + w } else { -x - 12.0 - w }, middle);
            bounds = bounds
                .union(Rect::from_center_size(at.to_pos2(), Vec2::splat(room.row)))
                .union(Rect::from_center_size(
                    reach.to_pos2(),
                    Vec2::new(1.0, room.row),
                ));
            rows.push(Row {
                node: *node,
                group: *group,
                at,
                right,
            });
        }
    }
    // Overflow: rows of small marks under the hub's own label (most
    // important first), between the columns.
    const STEP: f32 = 12.0;
    let per_row = (((room.centre - 8.0) / STEP).floor() as usize).max(4);
    let top = room.hub + 3.0 + room.row * 2.0 + 12.0;
    let mut block_bottom = 0.0f32;
    let total = overflow.len();
    let overflow = overflow
        .into_iter()
        .enumerate()
        .map(|(k, node)| {
            let (col, line) = (k % per_row, k / per_row);
            // The last row is centred too.
            let in_row = (total - line * per_row).min(per_row).max(1);
            let x = (col as f32 - (in_row as f32 - 1.0) / 2.0) * STEP;
            let y = top + line as f32 * STEP;
            block_bottom = block_bottom.max(y + STEP / 2.0);
            (node, Vec2::new(x, y))
        })
        .collect();
    Arcs {
        rows,
        overflow,
        block_bottom,
        bounds,
    }
}

// ------------------------------------------------------------ regions

/// Each group's median position (by coordinate), for its name, and the
/// spread of its middle half (interquartile range per axis); None for
/// groups with fewer than `least` members.
pub fn medians(
    points: impl Iterator<Item = (usize, Vec2)>,
    groups: usize,
    least: usize,
) -> Vec<Option<(Vec2, Vec2)>> {
    let mut xs: Vec<Vec<f32>> = vec![Vec::new(); groups];
    let mut ys: Vec<Vec<f32>> = vec![Vec::new(); groups];
    for (g, p) in points {
        if g < groups && p.x.is_finite() && p.y.is_finite() {
            xs[g].push(p.x);
            ys[g].push(p.y);
        }
    }
    // The 25th, 50th and 75th percentiles.
    let quartiles = |v: &mut Vec<f32>| {
        let n = v.len();
        let mid = *v.select_nth_unstable_by(n / 2, f32::total_cmp).1;
        let low = *v.select_nth_unstable_by(n / 4, f32::total_cmp).1;
        let high = *v
            .select_nth_unstable_by((n * 3 / 4).min(n - 1), f32::total_cmp)
            .1;
        (low, mid, high)
    };
    xs.iter_mut()
        .zip(ys.iter_mut())
        .map(|(x, y)| {
            (x.len() >= least.max(1)).then(|| {
                let (x0, xm, x1) = quartiles(x);
                let (y0, ym, y1) = quartiles(y);
                (Vec2::new(xm, ym), Vec2::new(x1 - x0, y1 - y0))
            })
        })
        .collect()
}

// ------------------------------------------------------------ link text

/// The sentence a link sits in: the source text around `start..end` (the
/// link's bytes) back to the previous sentence end or line start and on to
/// the next, at most about `limit` characters each way (cut with "…"),
/// with links and emphasis shown as plain text.
pub fn link_sentence(text: &str, start: usize, end: usize, limit: usize) -> String {
    let start = start.min(text.len());
    let end = end.clamp(start, text.len());
    let boundary = |mut i: usize| {
        while i > 0 && !text.is_char_boundary(i) {
            i -= 1;
        }
        i
    };
    let (start, end) = (boundary(start), boundary(end));
    // Back to the sentence's start.
    let before = &text[..start];
    let mut from = before.rfind(['\n']).map_or(0, |i| i + 1);
    for (i, c) in before.char_indices().rev() {
        if i < from {
            break;
        }
        if matches!(c, '.' | '!' | '?') && before[i + c.len_utf8()..].starts_with(' ') {
            from = i + c.len_utf8();
            break;
        }
    }
    let mut cut_before = false;
    if before[from..].chars().count() > limit {
        let skip = before[from..].chars().count() - limit;
        from += before[from..]
            .char_indices()
            .nth(skip)
            .map_or(0, |(i, _)| i);
        cut_before = true;
    }
    // On to its end.
    let after = &text[end..];
    let mut to = after.find('\n').unwrap_or(after.len());
    let line = &after[..to];
    if let Some(i) = line
        .char_indices()
        .find(|&(i, c)| {
            let next = i + c.len_utf8();
            matches!(c, '.' | '!' | '?') && (next == line.len() || line[next..].starts_with(' '))
        })
        .map(|(i, c)| i + c.len_utf8())
    {
        to = i;
    }
    let mut cut_after = false;
    if after[..to].chars().count() > limit {
        to = after[..to].char_indices().nth(limit).map_or(to, |(i, _)| i);
        cut_after = true;
    }
    let raw = format!("{}{}{}", &before[from..], &text[start..end], &after[..to]);
    let mut out = plain(raw.trim());
    if cut_before {
        out.insert(0, '…');
    }
    if cut_after {
        out.push('…');
    }
    out
}

/// Markdown shown as plain text: wiki links by their shown name, links by
/// their text, emphasis and list or quote markers dropped.
fn plain(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text.trim_start_matches(['-', '*', '>', '#', ' ']);
    while !rest.is_empty() {
        if let Some(inner) = rest.strip_prefix("[[") {
            if let Some(close) = inner.find("]]") {
                let link = &inner[..close];
                let shown = link
                    .split_once('|')
                    .map_or_else(|| link.split('#').next().unwrap_or(link), |(_, a)| a);
                out.push_str(shown.rsplit('/').next().unwrap_or(shown).trim());
                rest = &inner[close + 2..];
                continue;
            }
        }
        if let Some(inner) = rest.strip_prefix('[') {
            if let Some(close) = inner.find("](") {
                if let Some(paren) = inner[close + 2..].find(')') {
                    out.push_str(&inner[..close]);
                    rest = &inner[close + 2 + paren + 1..];
                    continue;
                }
            }
        }
        let c = rest.chars().next().unwrap_or(' ');
        if !matches!(c, '*' | '_' | '`' | '=') {
            out.push(c);
        }
        rest = &rest[c.len_utf8()..];
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The shortest path between two nodes over the links (either way), as
/// the nodes along it; None when they are not connected.
pub fn shortest_path(
    neighbours: impl Fn(usize) -> Vec<usize>,
    n: usize,
    from: usize,
    to: usize,
) -> Option<Vec<usize>> {
    if from >= n || to >= n {
        return None;
    }
    let mut parent = vec![usize::MAX; n];
    parent[from] = from;
    let mut queue = std::collections::VecDeque::from([from]);
    while let Some(i) = queue.pop_front() {
        if i == to {
            break;
        }
        for j in neighbours(i) {
            if j < n && parent[j] == usize::MAX {
                parent[j] = i;
                queue.push_back(j);
            }
        }
    }
    if parent[to] == usize::MAX {
        return None;
    }
    let mut path = vec![to];
    while *path.last()? != from {
        let p = parent[*path.last()?];
        path.push(p);
    }
    path.reverse();
    Some(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Seven points per character, like a narrow monospace face.
    fn chars(text: &str) -> f32 {
        text.chars().count() as f32 * 7.0
    }

    fn overlap(a: Rect, b: Rect) -> bool {
        a.intersects(b) && a.intersect(b).area() > 0.01
    }

    /// A deterministic scatter of marks.
    fn scatter(n: usize, area: Rect, seed: u64) -> Vec<Pos2> {
        let mut s = seed;
        let mut next = move || {
            s = s
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            ((s >> 33) as f32) / (u32::MAX >> 1) as f32
        };
        (0..n)
            .map(|_| {
                Pos2::new(
                    area.left() + next() * area.width(),
                    area.top() + next() * area.height(),
                )
            })
            .collect()
    }

    struct Scene {
        bounds: Rect,
        marks: Vec<Pos2>,
        overlays: Vec<Rect>,
    }
    fn place_all(
        scene: &Scene,
        previous: &HashMap<u32, Slot>,
        offset: Vec2,
        must: &[u32],
    ) -> (Vec<Placed>, Vec<Rect>) {
        let mut placer = Placer::new(scene.bounds, previous);
        for r in &scene.overlays {
            placer.obstacle(*r, Kind::Overlay);
        }
        let marks: Vec<Pos2> = scene.marks.iter().map(|p| *p + offset).collect();
        let mut dots = Vec::new();
        for (i, p) in marks.iter().enumerate() {
            let dot = Rect::from_center_size(*p, Vec2::splat(9.0));
            placer.obstacle(dot, Kind::Mark(i as u32));
            dots.push(dot);
        }
        let mut order: Vec<u32> = must.to_vec();
        order.extend((0..marks.len() as u32).filter(|i| !must.contains(i)));
        let placed = order
            .iter()
            .filter_map(|&i| {
                let p = marks[i as usize];
                if !scene.bounds.contains(p) {
                    return None;
                }
                placer.place(&Request {
                    id: i,
                    anchor: p,
                    radius: 4.5,
                    size: Vec2::new(40.0 + (i % 7) as f32 * 16.0, 16.0),
                    must: must.contains(&i),
                    prefer: None,
                    rings: if must.contains(&i) { 5 } else { 1 },
                })
            })
            .collect();
        (placed, dots)
    }

    #[test]
    fn placed_labels_never_overlap_cover_marks_or_controls_or_leave_the_view() {
        let bounds = Rect::from_min_size(Pos2::new(0.0, 0.0), Vec2::new(900.0, 600.0));
        let scene = Scene {
            bounds,
            marks: scatter(420, bounds.expand(40.0), 7),
            overlays: vec![
                Rect::from_min_size(Pos2::new(10.0, 10.0), Vec2::new(880.0, 28.0)),
                Rect::from_min_size(Pos2::new(10.0, 50.0), Vec2::new(200.0, 260.0)),
                Rect::from_min_size(Pos2::new(700.0, 470.0), Vec2::new(180.0, 120.0)),
            ],
        };
        let must = [3u32, 11, 40];
        let (placed, dots) = place_all(&scene, &HashMap::new(), Vec2::ZERO, &must);
        assert!(placed.len() > 40, "a fair share fits: {}", placed.len());
        for (k, a) in placed.iter().enumerate() {
            assert!(bounds.contains_rect(a.rect), "inside the view: {a:?}");
            for b in &placed[k + 1..] {
                assert!(!overlap(a.rect, b.rect), "{a:?} overlaps {b:?}");
            }
            if !a.forced {
                for r in &scene.overlays {
                    assert!(!overlap(a.rect, *r), "{a:?} under a control");
                }
                for (j, d) in dots.iter().enumerate() {
                    if j as u32 != a.id && bounds.contains(d.center()) {
                        assert!(!overlap(a.rect, *d), "{a:?} covers mark {j}");
                    }
                }
            }
        }
        // Must-show labels are always placed.
        for m in must {
            if bounds.contains(scene.marks[m as usize]) {
                assert!(placed.iter().any(|p| p.id == m), "{m} must show");
            }
        }
        // Deterministic.
        let (again, _) = place_all(&scene, &HashMap::new(), Vec2::ZERO, &must);
        assert_eq!(placed, again);
    }

    #[test]
    fn a_label_near_the_edge_flips_inside_and_a_crowded_must_show_moves_out() {
        let bounds = Rect::from_min_size(Pos2::ZERO, Vec2::new(400.0, 300.0));
        let previous = HashMap::new();
        let mut placer = Placer::new(bounds, &previous);
        // A mark at the right edge: its label goes left.
        let r = Request {
            id: 0,
            anchor: Pos2::new(392.0, 150.0),
            radius: 4.0,
            size: Vec2::new(120.0, 16.0),
            must: false,
            prefer: None,
            rings: 1,
        };
        let p = placer.place(&r).unwrap();
        assert_eq!(p.slot.side, Side::Left);
        assert!(bounds.contains_rect(p.rect));
        // A must-show label whose every near spot is taken moves out, with a
        // leader line back to its mark.
        for (k, side) in SIDES.iter().enumerate() {
            let taken = spot(
                Pos2::new(200.0, 150.0),
                4.0,
                Vec2::new(60.0, 16.0),
                Slot {
                    side: *side,
                    ring: 0,
                },
            );
            placer.obstacle(taken, Kind::Label(100 + k as u32));
        }
        let crowded = Request {
            id: 1,
            anchor: Pos2::new(200.0, 150.0),
            radius: 4.0,
            size: Vec2::new(60.0, 16.0),
            must: true,
            prefer: None,
            rings: 5,
        };
        let p = placer.place(&crowded).unwrap();
        assert!(p.slot.ring > 0 && !p.forced, "{p:?}");
        assert!(p.leader.is_some());
        // An ordinary label there gives way instead.
        let ordinary = Request {
            id: 2,
            rings: 0,
            must: false,
            ..crowded
        };
        assert!(placer.place(&ordinary).is_none());
    }

    #[test]
    fn placement_is_stable_under_small_camera_moves() {
        let bounds = Rect::from_min_size(Pos2::ZERO, Vec2::new(900.0, 600.0));
        let scene = Scene {
            bounds,
            marks: scatter(260, bounds.shrink(60.0), 21),
            overlays: vec![],
        };
        let (first, _) = place_all(&scene, &HashMap::new(), Vec2::ZERO, &[]);
        let previous: HashMap<u32, Slot> = first.iter().map(|p| (p.id, p.slot)).collect();
        // Pan by a few points: every label kept stays on its side, and
        // almost the same labels show.
        let (moved, _) = place_all(&scene, &previous, Vec2::new(3.0, -2.0), &[]);
        let kept = moved
            .iter()
            .filter(|m| previous.get(&m.id) == Some(&m.slot))
            .count();
        assert!(
            kept * 100 >= moved.len() * 97,
            "{kept} of {} kept their spot",
            moved.len()
        );
        let shown_before: Vec<u32> = first.iter().map(|p| p.id).collect();
        let same = moved
            .iter()
            .filter(|m| shown_before.contains(&m.id))
            .count();
        assert!(same * 100 >= first.len() * 95, "{same} of {}", first.len());
        // Without hysteresis more labels change sides than with it.
        let (fresh, _) = place_all(&scene, &HashMap::new(), Vec2::new(3.0, -2.0), &[]);
        let fresh_kept = fresh
            .iter()
            .filter(|m| previous.get(&m.id) == Some(&m.slot))
            .count();
        assert!(kept >= fresh_kept);
    }

    #[test]
    fn titles_wrap_at_separators_and_cuts_keep_the_distinctive_part() {
        let w: &dyn Fn(&str) -> f32 = &chars;
        // Fits: unchanged.
        assert_eq!(fit("Geoid", 100.0, 2, Shared::default(), w).text, "Geoid");
        // Two lines, broken at the separator.
        let t = "Riverside Stormwater Upgrade — Control Network";
        let two = fit(t, 210.0, 2, Shared::default(), w);
        assert_eq!(two.text, "Riverside Stormwater Upgrade —\nControl Network");
        assert!(!two.cut);
        // No separator: the most even break at a space.
        let even = fit(
            "Integer Ambiguity Resolution",
            140.0,
            2,
            Shared::default(),
            w,
        );
        assert_eq!(even.text, "Integer Ambiguity\nResolution");
        // One line and a shared tail: the head stays whole.
        let one = fit(t, 36.0 * 7.0, 1, Shared { head: 1, tail: 9 }, w);
        assert!(one.cut);
        assert!(
            one.text.starts_with("Riverside Stormwater Upgrade — "),
            "{one:?}"
        );
        assert!(one.text.ends_with('…') && chars(&one.text) <= 252.0);
        // Narrower still: the head alone.
        let head = fit(t, 30.0 * 7.0, 1, Shared { head: 1, tail: 9 }, w);
        assert_eq!(head.text, "Riverside Stormwater Upgrade…");
        // A shared head: the tail stays whole.
        let tail = fit(
            "Airport Runway Extension — Meeting 2",
            24.0 * 7.0,
            1,
            Shared { head: 3, tail: 1 },
            w,
        );
        assert!(tail.text.ends_with("… — Meeting 2"), "{tail:?}");
        // Both shared: the rarer part stays (a project's name over the
        // "Control Network" many projects have).
        let both = fit(
            "Airport Runway Extension — Control Network",
            32.0 * 7.0,
            1,
            Shared { head: 2, tail: 12 },
            w,
        );
        assert!(
            both.text.starts_with("Airport Runway Extension — "),
            "{both:?}"
        );
        assert!(tail.text.starts_with("Airport"));
        // Nothing shared: both ends survive the cut.
        let middle = fit(
            "Westmoor Wind Farm Access Roads Method Statement",
            20.0 * 7.0,
            1,
            Shared::default(),
            w,
        );
        assert!(middle.text.starts_with("Westmoor") && middle.text.ends_with("Statement"));
        assert!(middle.text.contains('…') && chars(&middle.text) <= 140.0);
        // Two lines and still too long: each line fits.
        let long = fit(
            "An extremely long note title about the adjustment of very large control networks",
            120.0,
            2,
            Shared::default(),
            w,
        );
        assert!(long.cut);
        assert!(long.text.lines().count() <= 2);
        assert!(long.text.lines().all(|l| chars(l) <= 120.0), "{long:?}");
        // Characters, not bytes.
        let accents = fit(
            "Géodésie appliquée à l'ingénierie",
            10.0 * 7.0,
            1,
            Shared::default(),
            w,
        );
        assert!(chars(&accents.text) <= 70.0);
        // Visible parts: tails shared by two labels count as shared.
        let texts = [
            "Kestrel Dam Safety Review — Control Network",
            "Highway 9 Realignment — Control Network",
            "Kestrel Dam Safety Review — Meeting 2",
            "Geoid",
        ];
        let mut parts = Parts::default();
        for t in texts {
            parts.add(t);
        }
        assert_eq!(parts.of(texts[0]), Shared { head: 2, tail: 2 });
        assert_eq!(parts.of(texts[1]), Shared { head: 1, tail: 2 });
        assert_eq!(parts.of("Geoid"), Shared::default());
    }

    fn member(node: usize, group: usize, angle_deg: f32, width: f32) -> Member {
        Member {
            node,
            group,
            angle: angle_deg.to_radians(),
            width,
            key: format!("{node:03}"),
            rank: node as u32,
        }
    }

    #[test]
    fn hub_arcs_balance_columns_keep_groups_together_and_never_overlap() {
        // 66 neighbours in five folders around a hub.
        let groups = [
            (0usize, 14usize, 40.0f32),
            (1, 22, 120.0),
            (2, 9, 200.0),
            (3, 15, 290.0),
            (4, 6, 330.0),
        ];
        let mut members = Vec::new();
        let mut node = 1;
        for (g, count, angle) in groups {
            for k in 0..count {
                members.push(member(
                    node,
                    g,
                    angle + k as f32,
                    120.0 + (k % 5) as f32 * 30.0,
                ));
                node += 1;
            }
        }
        let room = ArcRoom {
            size: Vec2::new(800.0, 640.0),
            row: 17.0,
            heading: 15.0,
            hub: 18.0,
            heading_width: 90.0,
            centre: 150.0,
        };
        let arcs = arcs(&members, 5, room);
        assert!(arcs.overflow.is_empty(), "66 neighbours fit 640 points");
        let noted: Vec<&Row> = arcs.rows.iter().filter(|r| r.node.is_some()).collect();
        assert_eq!(noted.len(), 66);
        let right = arcs.rows.iter().filter(|r| r.right).count();
        let left = arcs.rows.len() - right;
        assert!(right.abs_diff(left) <= 16, "balanced: {right} / {left}");
        // Within a column, rows are at least a row apart and a group's
        // members follow its heading.
        for side in [true, false] {
            let column: Vec<&Row> = arcs.rows.iter().filter(|r| r.right == side).collect();
            for pair in column.windows(2) {
                assert!(pair[1].at.y - pair[0].at.y >= room.heading - 0.01);
                assert!(pair[0].at.x * pair[1].at.x > 0.0, "one side");
                assert!(pair[1].node.is_none() || pair[1].group == pair[0].group);
            }
        }
        // Labels face outward and never overlap one another or a mark; a
        // line from the hub to any mark never crosses a label.
        let label = |r: &Row| {
            let w = r
                .node
                .and_then(|n| members.iter().find(|m| m.node == n))
                .map_or(room.heading_width, |m| m.width);
            let h = if r.node.is_some() {
                room.row - 2.0
            } else {
                room.heading - 2.0
            };
            let x = if r.right {
                r.at.x + 10.0
            } else {
                r.at.x - 10.0 - w
            };
            Rect::from_min_size(Pos2::new(x, r.at.y - h / 2.0), Vec2::new(w, h))
        };
        for (k, a) in arcs.rows.iter().enumerate() {
            let la = label(a);
            for b in &arcs.rows[k + 1..] {
                assert!(!overlap(la, label(b)), "{a:?} / {b:?}");
                if let Some(_) = b.node {
                    let mark = Rect::from_center_size(b.at.to_pos2(), Vec2::splat(room.row - 3.0));
                    assert!(!overlap(la, mark), "label {a:?} on mark {b:?}");
                }
            }
            for b in arcs.rows.iter().filter(|r| r.node.is_some()) {
                // Sample the segment hub → mark.
                for s in 1..40 {
                    let p = (b.at * (s as f32 / 40.0)).to_pos2();
                    assert!(!la.shrink(0.5).contains(p), "line to {b:?} crosses {a:?}");
                }
            }
            assert!(arcs.bounds.expand(1.0).contains_rect(la));
        }
        assert!(
            arcs.bounds.width() <= room.size.x + 1.0,
            "{:?}",
            arcs.bounds
        );
        // The hub's own label (two rows under it) has room: no mark or
        // label there.
        let hub_label = Rect::from_min_size(
            Pos2::new(-room.centre / 2.0, room.hub + 3.0),
            Vec2::new(room.centre, room.row * 2.0),
        );
        for r in &arcs.rows {
            assert!(!overlap(hub_label, label(r)), "{r:?}");
            let mark = Rect::from_center_size(r.at.to_pos2(), Vec2::splat(room.row - 3.0));
            assert!(r.node.is_none() || !overlap(hub_label, mark), "{r:?}");
        }
        // Deterministic.
        assert_eq!(super::arcs(&members, 5, room), arcs);
        // Too little room: the least important lose their rows first.
        let short = super::arcs(
            &members,
            5,
            ArcRoom {
                size: Vec2::new(800.0, 300.0),
                ..room
            },
        );
        assert!(!short.overflow.is_empty());
        let ranks: Vec<u32> = short
            .overflow
            .iter()
            .map(|(n, _)| members.iter().find(|m| m.node == *n).unwrap().rank)
            .collect();
        let kept_worst = short
            .rows
            .iter()
            .filter_map(|r| r.node)
            .map(|n| members.iter().find(|m| m.node == n).unwrap().rank)
            .max()
            .unwrap();
        assert!(ranks.iter().all(|r| *r > kept_worst));
        // The rest sit in a block under the hub's label, between the columns.
        for (_, at) in &short.overflow {
            assert!(at.x.abs() <= room.centre / 2.0, "{at:?}");
            assert!(at.y > room.hub + room.row * 2.0 && at.y <= short.block_bottom);
        }
        let tallest = short
            .rows
            .iter()
            .map(|r| r.at.y.abs())
            .fold(0.0f32, f32::max);
        assert!(tallest * 2.0 <= 300.0 + room.row, "{tallest}");
    }

    #[test]
    fn region_medians_ignore_outliers_and_small_groups() {
        let points = vec![
            (0, Vec2::new(0.0, 0.0)),
            (0, Vec2::new(10.0, 2.0)),
            (0, Vec2::new(12.0, 4.0)),
            (0, Vec2::new(900.0, 900.0)),
            (0, Vec2::new(8.0, 3.0)),
            (1, Vec2::new(5.0, 5.0)),
        ];
        let m = medians(points.into_iter(), 3, 3);
        assert_eq!(
            m[0].map(|(at, _)| at),
            Some(Vec2::new(10.0, 3.0)),
            "the far note does not drag it"
        );
        let spread = m[0].unwrap().1;
        assert!(
            spread.x <= 12.0 && spread.y <= 4.0,
            "{spread:?}: the middle half only"
        );
        assert_eq!(m[1], None, "too few notes for a name");
        assert_eq!(m[2], None);
    }

    #[test]
    fn a_link_sentence_is_the_sentence_around_it_in_plain_text() {
        let text = "# Title\n\nFirst sentence here. The weights come from [[Weight Matrix|the weight matrix]] and **variance**. Last one.\n- A list item with [[Error Ellipse]] in it\n";
        let at = text.find("[[Weight").unwrap();
        let end = at + "[[Weight Matrix|the weight matrix]]".len();
        assert_eq!(
            link_sentence(text, at, end, 160),
            "The weights come from the weight matrix and variance."
        );
        let at = text.find("[[Error").unwrap();
        assert_eq!(
            link_sentence(text, at, at + "[[Error Ellipse]]".len(), 160),
            "A list item with Error Ellipse in it"
        );
        // Long text is cut, on character boundaries.
        let long = format!("{}[[X]]{}", "é".repeat(400), "ü".repeat(400));
        let at = long.find("[[X]]").unwrap();
        let s = link_sentence(&long, at, at + 5, 40);
        assert!(s.starts_with('…') && s.ends_with('…'));
        assert!(s.chars().count() <= 40 * 2 + 4, "{}", s.chars().count());
        // Out of range spans do not panic (the last sentence is given).
        assert_eq!(link_sentence("abc", 99, 120, 10), "abc");
    }

    #[test]
    fn the_shortest_path_follows_links_either_way() {
        // 0-1-2-3 and 0-4-3: the shorter way through 4; 5 stands alone.
        let edges = [(0usize, 1usize), (1, 2), (2, 3), (0, 4), (4, 3)];
        let around = |i: usize| {
            edges
                .iter()
                .filter_map(|&(a, b)| {
                    if a == i {
                        Some(b)
                    } else if b == i {
                        Some(a)
                    } else {
                        None
                    }
                })
                .collect::<Vec<_>>()
        };
        assert_eq!(shortest_path(around, 6, 0, 3), Some(vec![0, 4, 3]));
        assert_eq!(shortest_path(around, 6, 2, 0), Some(vec![2, 1, 0]));
        assert_eq!(shortest_path(around, 6, 0, 5), None);
        assert_eq!(shortest_path(around, 6, 3, 3), Some(vec![3]));
    }

    /// The members left without a row, chosen as the arrangement first did:
    /// drop the least important one at a time until the rest fit.
    fn overflow_by_dropping(members: &[Member], groups: usize, room: ArcRoom) -> Vec<usize> {
        let capacity = ((room.size.y / room.row).floor() as usize).max(2);
        let limit = capacity as f32 * room.row * 2.0;
        let needed = |kept: &[&Member]| {
            let mut count = vec![0usize; groups.max(1)];
            for m in kept {
                count[m.group.min(groups.saturating_sub(1))] += 1;
            }
            count
                .iter()
                .filter(|c| **c > 0)
                .map(|&c| c as f32 * room.row + room.heading)
                .sum::<f32>()
        };
        let mut all: Vec<&Member> = members.iter().collect();
        all.sort_by(|a, b| a.rank.cmp(&b.rank).then(a.node.cmp(&b.node)));
        if needed(&all) <= limit {
            return Vec::new();
        }
        let mut kept = all.len();
        while kept > 1 {
            kept -= 1;
            if needed(&all[..kept]) <= limit {
                return all[kept..].iter().map(|m| m.node).collect();
            }
        }
        Vec::new()
    }

    #[test]
    fn hub_arcs_keep_exactly_the_members_the_one_at_a_time_search_kept() {
        let room = ArcRoom {
            size: Vec2::new(800.0, 640.0),
            row: 17.0,
            heading: 15.0,
            hub: 18.0,
            heading_width: 90.0,
            centre: 150.0,
        };
        let mut cases = 0;
        for n in [1usize, 2, 3, 7, 40, 66, 75, 76, 77, 120, 300] {
            for groups in [1usize, 2, 5, 9] {
                for height in [60.0f32, 120.0, 300.0, 640.0] {
                    // Ties in rank (broken by node) and uneven groups.
                    let members: Vec<Member> = (0..n)
                        .map(|k| Member {
                            node: 1000 + k * 3,
                            group: (k * 7 + k / 3) % groups,
                            angle: (k as f32 * 0.37) % std::f32::consts::TAU,
                            width: 80.0 + (k % 6) as f32 * 20.0,
                            key: format!("{:04}", (k * 11) % 997),
                            rank: (k % 13) as u32,
                        })
                        .collect();
                    let room = ArcRoom {
                        size: Vec2::new(800.0, height),
                        ..room
                    };
                    let mut want = overflow_by_dropping(&members, groups, room);
                    let got = arcs(&members, groups, room);
                    let mut overflow: Vec<usize> = got.overflow.iter().map(|(m, _)| *m).collect();
                    // Same members, same order (most important first).
                    assert_eq!(overflow, want, "n={n} groups={groups} height={height}");
                    let mut placed: Vec<usize> = got.rows.iter().filter_map(|r| r.node).collect();
                    placed.append(&mut overflow);
                    placed.sort_unstable();
                    want = members.iter().map(|m| m.node).collect();
                    assert_eq!(placed, want, "every member once");
                    cases += 1;
                }
            }
        }
        assert_eq!(cases, 176);
    }

    #[test]
    fn a_hub_with_thousands_of_neighbours_is_arranged_without_stalling() {
        // One member at a time with a list lookup took about n³ steps here.
        let n = 6000;
        let members: Vec<Member> = (0..n)
            .map(|k| member(k + 1, k % 12, (k as f32 * 0.06) % 360.0, 140.0))
            .collect();
        let room = ArcRoom {
            size: Vec2::new(900.0, 700.0),
            row: 17.0,
            heading: 15.0,
            hub: 18.0,
            heading_width: 90.0,
            centre: 150.0,
        };
        let start = std::time::Instant::now();
        let got = arcs(&members, 12, room);
        let took = start.elapsed();
        let placed = got.rows.iter().filter(|r| r.node.is_some()).count();
        assert!(placed > 0 && placed < 100, "{placed} rows");
        assert_eq!(placed + got.overflow.len(), n);
        assert_eq!(
            got.overflow.iter().map(|(m, _)| *m).collect::<Vec<_>>(),
            overflow_by_dropping(&members, 12, room)
        );
        // Generous for a debug build on a busy machine; the old search
        // needed minutes.
        assert!(took.as_secs_f32() < 5.0, "{took:?}");
    }

    /// The collision cost as it was first written: each item once, found
    /// with a list of those already seen.
    fn cost_with_seen_list(grid: &Grid, r: Rect, own: Option<u32>) -> usize {
        let Some((x0, x1, y0, y1)) = grid.span(r) else {
            return 0;
        };
        let mut seen = Vec::new();
        let mut cost = 0;
        for y in y0..=y1 {
            for x in x0..=x1 {
                for &k in &grid.cells[y * grid.cols + x] {
                    if seen.contains(&k) {
                        continue;
                    }
                    seen.push(k);
                    let (other, kind) = grid.items[k as usize];
                    if !other.intersects(r) {
                        continue;
                    }
                    cost += match kind {
                        Kind::Overlay => 40,
                        Kind::Label(_) => 20,
                        Kind::Mark(m) if Some(m) == own => 0,
                        Kind::Mark(_) => 2,
                        Kind::Soft => 1,
                    };
                }
            }
        }
        cost
    }

    #[test]
    fn collision_cost_counts_each_item_once_as_before() {
        let bounds = Rect::from_min_size(Pos2::new(-30.0, 10.0), Vec2::new(900.0, 640.0));
        let mut grid = Grid::new(bounds, 28.0);
        let points = scatter(2400, bounds.expand(60.0), 7);
        for (k, p) in points.iter().enumerate() {
            // Marks, labels wider than a cell, overlays, soft text, and
            // some partly or wholly outside the grid.
            let (size, kind) = match k % 9 {
                0 => (Vec2::new(150.0, 16.0), Kind::Label(k as u32)),
                1 => (Vec2::new(260.0, 70.0), Kind::Overlay),
                2 => (Vec2::new(90.0, 20.0), Kind::Soft),
                _ => (Vec2::splat(6.0 + (k % 5) as f32), Kind::Mark(k as u32)),
            };
            grid.insert(Rect::from_center_size(*p, size), kind);
        }
        let probes = scatter(600, bounds.expand(120.0), 11);
        let mut nonzero = 0;
        for (k, p) in probes.iter().enumerate() {
            let size = Vec2::new(20.0 + (k % 17) as f32 * 14.0, 12.0 + (k % 3) as f32 * 9.0);
            let r = Rect::from_center_size(*p, size);
            for own in [None, Some((k * 9 % 2400) as u32 + 3)] {
                let want = cost_with_seen_list(&grid, r, own);
                assert_eq!(grid.cost(r, own), want, "{r:?} {own:?}");
                nonzero += usize::from(want > 0);
            }
        }
        assert!(nonzero > 600, "the probes hit something: {nonzero}");
        // Wholly outside, and not finite.
        let far = Rect::from_min_size(Pos2::new(5000.0, 5000.0), Vec2::splat(10.0));
        assert_eq!(grid.cost(far, None), 0);
        let nan = Rect::from_min_size(Pos2::new(f32::NAN, 0.0), Vec2::splat(10.0));
        assert_eq!(grid.cost(nan, None), 0);
    }
}
