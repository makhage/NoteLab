//! Event models (`eventmodeling`; mm-flows slice): a timeline of time
//! frames (`tf`/`timeframe`, reset frames `rf`/`resetframe`) holding UI
//! screens, automations (processors), commands, read models and events,
//! with inline data (`{ … }`, optionally typed with a backtick word),
//! `data` blocks referenced as `[[Name]]`, explicit relations (`->> 03`)
//! and namespaces (`Ns.Entity`), each namespace and entity group forming a
//! swimlane.
//!
//! Drawn as rows of swimlanes (UI and automations on top, commands and
//! read models in the middle, events at the bottom; namespaced lanes after
//! their group's plain lane, in the order they appear) with frames placed
//! left to right in their written order, each a sticky note in its role's
//! colour (commands blue, events orange, read models green, automations
//! purple, screens plain). Each frame follows from the one before it unless
//! it is a reset frame; explicit relations add more. Lines join stacked
//! notes straight across the lanes, or run along the gutters between lanes.
use super::egui::{pos2, Pos2, Rect};
use super::flowkit::{self, matching_brace, short};
use super::{
    fail, quote, Align, ParseError, Placed, PlacedLine, PlacedShape, PlacedText, ShapeKind, Tone,
    Vec2, MAX_ITEMS,
};
use std::collections::HashMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    Ui,
    Processor,
    Command,
    ReadModel,
    Event,
}
impl Kind {
    /// The lane group: UI and automation, command and read model, events.
    fn group(self) -> u8 {
        match self {
            Kind::Ui | Kind::Processor => 0,
            Kind::Command | Kind::ReadModel => 1,
            Kind::Event => 2,
        }
    }
    fn caption(self) -> &'static str {
        match self {
            Kind::Ui => "Screen",
            Kind::Processor => "Automation",
            Kind::Command => "Command",
            Kind::ReadModel => "Read model",
            Kind::Event => "Event",
        }
    }
}
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Frame {
    pub number: u64,
    /// As written (`03`).
    pub shown: String,
    pub reset: bool,
    pub kind: Kind,
    pub namespace: Option<String>,
    pub name: String,
    pub data: Vec<String>,
    /// Frames this one follows from (indices).
    pub sources: Vec<usize>,
    pub lane: usize,
}
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Lane {
    pub namespace: Option<String>,
    pub group: u8,
}
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct EventModel {
    pub frames: Vec<Frame>,
    pub lanes: Vec<Lane>,
}
impl EventModel {
    pub(crate) fn summary(&self) -> String {
        let n = |count: usize, one: &str, many: &str| {
            format!("{count} {}", if count == 1 { one } else { many })
        };
        format!(
            "Event model with {} in {}",
            n(self.frames.len(), "time frame", "time frames"),
            n(self.lanes.len(), "swimlane", "swimlanes")
        )
    }
}

/// `{ a: x, b: y }` or a block's lines as shown rows.
fn data_rows(inner: &str) -> Vec<String> {
    let mut rows = Vec::new();
    for line in inner.lines() {
        // Commas split fields on one line, not inside nested values.
        let mut depth = 0i32;
        let mut quote = None::<char>;
        let mut start = 0;
        let mut parts = Vec::new();
        let mut prev = None;
        for (i, c) in line.char_indices() {
            let before = std::mem::replace(&mut prev, Some(c));
            match (quote, c) {
                (Some(q), c) if c == q => quote = None,
                (Some(_), _) => {}
                (None, '"' | '\'') if super::opens_quote(before, c) => quote = Some(c),
                (None, '{' | '[') => depth += 1,
                (None, '}' | ']') => depth -= 1,
                (None, ',') if depth <= 0 => {
                    parts.push(&line[start..i]);
                    start = i + 1;
                }
                _ => {}
            }
        }
        parts.push(&line[start..]);
        for p in parts {
            let t = p.trim().trim_end_matches(',').trim();
            if !t.is_empty() && t != "{" && t != "}" && rows.len() < 12 {
                rows.push(short(&flowkit::label(t), 34));
            }
        }
    }
    rows
}

pub(crate) fn parse(lines: &[(usize, &str)]) -> Result<EventModel, ParseError> {
    let mut frames: Vec<Frame> = Vec::new();
    let mut by_number: HashMap<u64, (usize, usize)> = HashMap::new();
    let mut blocks: HashMap<String, Vec<String>> = HashMap::new();
    let mut refs: Vec<(usize, usize, String)> = Vec::new();
    for (no, text) in flowkit::join_open(lines, 200) {
        let st = text.trim();
        if st.is_empty() || st.starts_with("%%") {
            continue;
        }
        let word = st.split_whitespace().next().unwrap_or("");
        let rest = st[word.len()..].trim_start();
        match word {
            "tf" | "timeframe" | "rf" | "resetframe" => {
                if frames.len() >= MAX_ITEMS {
                    continue;
                }
                let frame = frame(word, rest, &frames, &by_number, no, &mut refs)
                    .map_err(|message| ParseError { line: no, message })?;
                if let Some(&(_, first)) = by_number.get(&frame.number) {
                    return fail(
                        no,
                        format!("time frame {} is already on line {first}", frame.shown),
                    );
                }
                by_number.insert(frame.number, (frames.len(), no));
                frames.push(frame);
            }
            "data" => {
                let name = flowkit::ident(rest);
                if name.is_empty() {
                    return fail(no, "`data` needs a name");
                }
                let mut r = rest[name.len()..].trim_start();
                if let Some(t) = r.strip_prefix('`') {
                    let end = t.find('`').ok_or(ParseError {
                        line: no,
                        message: "a data type is closed with a backtick".into(),
                    })?;
                    r = t[end + 1..].trim_start();
                }
                if !r.starts_with('{') {
                    return fail(no, "a data block is `data Name { … }`");
                }
                let Some(end) = matching_brace(r, 0) else {
                    return fail(no, "the data block is never closed with `}`");
                };
                if !r[end + 1..].trim().is_empty() {
                    return fail(no, "text follows the data block");
                }
                if blocks.len() < 256 {
                    blocks.insert(name.to_owned(), data_rows(&r[1..end]));
                }
            }
            "title" | "accTitle" | "accDescr" => {}
            _ => {
                return fail(
                    no,
                    format!(
                        "`{}` is not a time frame (`tf 01 cmd Name`) or a data block",
                        quote(st)
                    ),
                )
            }
        }
    }
    for (f, no, name) in refs {
        match blocks.get(&name) {
            Some(rows) => {
                let room = MAX_FRAME_ROWS.saturating_sub(frames[f].data.len());
                frames[f].data.extend(rows.iter().take(room).cloned());
            }
            None => return fail(no, format!("there is no data block `{name}`")),
        }
    }
    // Lanes: by group, then in the order they appear.
    let mut keys: Vec<(u8, Option<String>)> = Vec::new();
    for f in &frames {
        let k = (f.kind.group(), f.namespace.clone());
        if !keys.contains(&k) {
            keys.push(k);
        }
    }
    let mut ordered = keys.clone();
    ordered.sort_by_key(|k| k.0);
    let lanes: Vec<Lane> = ordered
        .iter()
        .map(|(g, ns)| Lane {
            namespace: ns.clone(),
            group: *g,
        })
        .collect();
    for f in &mut frames {
        let k = (f.kind.group(), f.namespace.clone());
        f.lane = ordered.iter().position(|x| *x == k).unwrap_or(0);
    }
    Ok(EventModel { frames, lanes })
}

fn frame(
    word: &str,
    rest: &str,
    frames: &[Frame],
    by_number: &HashMap<u64, (usize, usize)>,
    no: usize,
    refs: &mut Vec<(usize, usize, String)>,
) -> Result<Frame, String> {
    let next = |s: &str| -> (String, usize) {
        let t = s.trim_start();
        let lead = s.len() - t.len();
        let end = t.find(char::is_whitespace).unwrap_or(t.len());
        (t[..end].to_owned(), lead + end)
    };
    let (shown, used) = next(rest);
    let rest2 = &rest[used..];
    let (kind_word, used2) = next(rest2);
    let tail_text = &rest2[used2..];
    let shown = shown.as_str();
    if shown.is_empty() || !shown.bytes().all(|b| b.is_ascii_digit()) || shown.len() > 9 {
        return Err(format!(
            "`{word}` is followed by its frame number, such as `01`"
        ));
    }
    let number: u64 = shown.parse().unwrap_or(0);
    let kind = match kind_word.as_str() {
        "ui" => Kind::Ui,
        "pcr" | "processor" => Kind::Processor,
        "cmd" | "command" => Kind::Command,
        "rmo" | "readmodel" => Kind::ReadModel,
        "evt" | "event" => Kind::Event,
        "" => return Err("a time frame needs an entity type: ui, pcr, cmd, rmo or evt".into()),
        other => {
            return Err(format!(
                "`{}` is not an entity type (ui, pcr, cmd, rmo or evt)",
                quote(other)
            ))
        }
    };
    let tail = tail_text.trim_start();
    let full = tail
        .char_indices()
        .find(|(_, c)| !(c.is_alphanumeric() || *c == '_' || *c == '.' || *c == '-'))
        .map_or(tail, |(i, _)| &tail[..i]);
    if full.is_empty() {
        return Err("a time frame needs an entity name".into());
    }
    let (namespace, name) = match full.split_once('.') {
        Some((ns, n)) if !ns.is_empty() && !n.is_empty() => (Some(ns.to_owned()), n.to_owned()),
        _ => (None, full.to_owned()),
    };
    let mut data = Vec::new();
    let mut sources: Vec<usize> = Vec::new();
    let reset = matches!(word, "rf" | "resetframe");
    let index = frames.len();
    if !reset && index > 0 {
        sources.push(index - 1);
    }
    let mut r = tail[full.len()..].trim_start();
    while !r.is_empty() {
        if let Some(t) = r.strip_prefix('`') {
            let end = t.find('`').ok_or("a data type is closed with a backtick")?;
            r = t[end + 1..].trim_start();
        } else if r.starts_with('{') {
            let end = matching_brace(r, 0).ok_or("the inline data is never closed with `}`")?;
            let room = MAX_FRAME_ROWS.saturating_sub(data.len());
            data.extend(data_rows(&r[1..end]).into_iter().take(room));
            r = r[end + 1..].trim_start();
        } else if let Some(t) = r.strip_prefix("[[") {
            let end = t.find("]]").ok_or("`[[` is never closed with `]]`")?;
            let name = t[..end].trim();
            if name.is_empty() {
                return Err("`[[ ]]` names a data block".into());
            }
            refs.push((index, no, name.to_owned()));
            r = t[end + 2..].trim_start();
        } else if let Some(t) = r.strip_prefix("->>") {
            let t = t.trim_start();
            let end = t.find(|c: char| !c.is_ascii_digit()).unwrap_or(t.len());
            if end == 0 {
                return Err("`->>` is followed by a frame number".into());
            }
            let target: u64 = t[..end].parse().unwrap_or(u64::MAX);
            match by_number.get(&target) {
                Some(&(k, _)) => {
                    if !sources.contains(&k) && sources.len() < 32 {
                        sources.push(k);
                    }
                }
                None => {
                    return Err(format!(
                        "`->> {}`: no time frame {} comes before this line",
                        &t[..end],
                        &t[..end]
                    ))
                }
            }
            r = t[end..].trim_start();
        } else {
            return Err(format!("`{}` does not belong in a time frame", quote(r)));
        }
    }
    Ok(Frame {
        number,
        shown: shown.to_owned(),
        reset,
        kind,
        namespace,
        name,
        data,
        sources,
        lane: 0,
    })
}

/// Data rows one frame shows, however many blocks and inline sets it names
/// (each holds at most 12): two full blocks.
const MAX_FRAME_ROWS: usize = 24;

// ---------------------------------------------------------------- layout

const LANE_PAD: f32 = 22.0;
const SAME_GAP: f32 = 36.0;
const MARGIN: f32 = 12.0;

fn colors(kind: Kind) -> (Tone, Tone) {
    match kind {
        Kind::Command => (Tone::Soft(0), Tone::Series(0)),
        Kind::Event => (Tone::Soft(2), Tone::Series(2)),
        Kind::ReadModel => (Tone::Soft(5), Tone::Series(5)),
        Kind::Processor => (Tone::Soft(3), Tone::Series(3)),
        Kind::Ui => (Tone::Node, Tone::Line),
    }
}

fn group_name(g: u8) -> &'static str {
    match g {
        0 => "UI / Automation",
        1 => "Commands / Read models",
        _ => "Events",
    }
}

/// A small gear (automation) centred on `c`.
fn gear(c: Pos2, tone: Tone, out: &mut Vec<PlacedShape>) {
    let mut pts = Vec::with_capacity(48);
    let teeth = 8;
    for i in 0..teeth * 4 {
        let a = std::f32::consts::TAU * i as f32 / (teeth * 4) as f32;
        let r = if (i / 2) % 2 == 0 { 6.2 } else { 4.6 };
        pts.push(pos2(c.x + r * a.cos(), c.y + r * a.sin()));
    }
    out.push(PlacedShape::new(ShapeKind::Polygon(pts)).fill(tone));
    out.push(
        PlacedShape::new(ShapeKind::Ellipse {
            center: c,
            radius: Vec2::splat(2.0),
        })
        .fill(Tone::Paper),
    );
}

pub(crate) fn layout(m: &EventModel, measure: &dyn Fn(&str) -> Vec2) -> Placed {
    let nf = m.frames.len();
    let nl = m.lanes.len().max(1);
    let small = |t: &str| measure(t) * 0.78;
    let row = measure("Ag").y * 0.82;
    // Sizes.
    let sizes: Vec<Vec2> = m
        .frames
        .iter()
        .map(|f| {
            let cap = small(f.kind.caption());
            let name = measure(&super::label::bold(&f.name));
            let data_w = f
                .data
                .iter()
                .map(|d| measure(d).x * 0.82)
                .fold(0.0, f32::max);
            let w = (name.x.max(cap.x + 34.0).max(data_w) + 26.0).max(116.0);
            let h = 10.0
                + cap.y
                + 4.0
                + name.y
                + if f.data.is_empty() {
                    0.0
                } else {
                    6.0 + row * f.data.len() as f32
                }
                + 12.0;
            Vec2::new(w, h.max(66.0))
        })
        .collect();
    // Lane heights and header.
    let mut lane_h = vec![66.0f32; nl];
    for (f, s) in m.frames.iter().zip(&sizes) {
        lane_h[f.lane] = lane_h[f.lane].max(s.y);
    }
    let mut lane_top = vec![0f32; nl];
    let mut y = MARGIN;
    for l in 0..nl {
        lane_top[l] = y;
        y += lane_h[l] + 2.0 * LANE_PAD;
    }
    let bottom = y;
    let titles: Vec<(Option<String>, &str)> = m
        .lanes
        .iter()
        .map(|l| (l.namespace.clone(), group_name(l.group)))
        .collect();
    let header = titles
        .iter()
        .map(|(ns, g)| {
            let a = ns
                .as_deref()
                .map_or(0.0, |n| measure(&super::label::bold(n)).x);
            a.max(small(&super::label::bold(g)).x)
        })
        .fold(0.0, f32::max)
        + 28.0;
    // Frames left to right in their order; a frame after one in another
    // lane starts under its end, so the line between them is short.
    let x0 = MARGIN + header + 18.0;
    let mut lane_end: Vec<Option<f32>> = vec![None; nl];
    let mut xs = vec![0f32; nf];
    for k in 0..nf {
        let l = m.frames[k].lane;
        let mut x = lane_end[l].map_or(x0, |e| e + SAME_GAP);
        if k > 0 {
            let p = k - 1;
            let lp = m.frames[p].lane;
            if lp == l {
                x = x.max(xs[p] + sizes[p].x + SAME_GAP);
            } else {
                x = x.max(xs[p] + (sizes[p].x * 0.55).max(48.0));
                let (a, b) = (lp.min(l), lp.max(l));
                for mid in a + 1..b {
                    if let Some(e) = lane_end[mid] {
                        x = x.max(e + SAME_GAP);
                    }
                }
            }
        }
        xs[k] = x;
        lane_end[l] = Some(x + sizes[k].x);
    }
    let rect = |k: usize| {
        let l = m.frames[k].lane;
        let top = lane_top[l] + LANE_PAD + (lane_h[l] - sizes[k].y) / 2.0;
        Rect::from_min_size(pos2(xs[k], top), sizes[k])
    };
    let rects: Vec<Rect> = (0..nf).map(rect).collect();
    let right = rects.iter().map(|r| r.right()).fold(x0, f32::max) + 18.0;
    let mut placed = Placed::default();
    // Lanes: bands with their names at the left.
    for l in 0..nl {
        let band = Rect::from_min_max(
            pos2(MARGIN, lane_top[l]),
            pos2(right, lane_top[l] + lane_h[l] + 2.0 * LANE_PAD),
        );
        placed.shapes.push(
            PlacedShape::new(ShapeKind::Rect {
                rect: band,
                radius: 0.0,
            })
            .fill(if l % 2 == 0 { Tone::Group } else { Tone::Paper })
            .back(),
        );
        if l > 0 {
            placed.shapes.push(
                PlacedShape::new(ShapeKind::Polyline(vec![band.left_top(), band.right_top()]))
                    .stroke(Tone::Quiet, 1.0)
                    .back(),
            );
        }
        if let Some((ns, g)) = titles.get(l) {
            let cx = MARGIN + header / 2.0;
            let cy = band.center().y;
            match ns {
                Some(ns) => {
                    let a = measure(&super::label::bold(ns));
                    let b = small(g);
                    let top = cy - (a.y + b.y + 2.0) / 2.0;
                    placed.texts.push(
                        PlacedText::new(ns.clone(), pos2(cx, top + a.y / 2.0))
                            .strong()
                            .color(Tone::Ink),
                    );
                    placed.texts.push(
                        PlacedText::new(*g, pos2(cx, top + a.y + 2.0 + b.y / 2.0))
                            .size(0.78)
                            .color(Tone::Muted),
                    );
                }
                None => placed.texts.push(
                    PlacedText::new(*g, pos2(cx, cy))
                        .size(0.78)
                        .strong()
                        .color(Tone::Muted),
                ),
            }
        }
    }
    let frame_rect = Rect::from_min_max(pos2(MARGIN, MARGIN), pos2(right, bottom));
    placed.shapes.push(
        PlacedShape::new(ShapeKind::Polyline(vec![
            pos2(MARGIN + header, MARGIN),
            pos2(MARGIN + header, bottom),
        ]))
        .stroke(Tone::Quiet, 1.0)
        .back(),
    );
    placed.shapes.push(
        PlacedShape::new(ShapeKind::Rect {
            rect: frame_rect,
            radius: 4.0,
        })
        .stroke(Tone::Quiet, 1.2)
        .back(),
    );
    // Relations.
    let lane_bottom = |l: usize| lane_top[l] + lane_h[l] + 2.0 * LANE_PAD;
    // Horizontal runs already in each gutter (y, x range), to keep apart.
    let mut runs: HashMap<i32, Vec<(f32, f32, f32)>> = HashMap::new();
    let mut track = |gutter_y: f32, x1: f32, x2: f32| -> f32 {
        let key = gutter_y.round() as i32;
        let list = runs.entry(key).or_default();
        let (lo, hi) = (x1.min(x2) - 6.0, x1.max(x2) + 6.0);
        for k in 0..9 {
            let off = [0.0, -7.0, 7.0, -14.0, 14.0, -21.0, 21.0, -28.0, 28.0][k];
            let y = gutter_y + off;
            if !list
                .iter()
                .any(|&(yy, a, b)| (yy - y).abs() < 1.0 && a < hi && lo < b)
            {
                list.push((y, lo, hi));
                return y;
            }
        }
        gutter_y
    };
    let clear = |x: f32, y1: f32, y2: f32, skip: [usize; 2]| {
        let (lo, hi) = (y1.min(y2), y1.max(y2));
        !rects.iter().enumerate().any(|(i, r)| {
            !skip.contains(&i)
                && r.expand(3.0).x_range().contains(x)
                && r.top() < hi
                && r.bottom() > lo
        })
    };
    for (k, f) in m.frames.iter().enumerate() {
        for &s in &f.sources {
            let (a, b) = (rects[s], rects[k]);
            let (ls, lt) = (m.frames[s].lane, f.lane);
            let pts: Vec<Pos2> = if ls == lt {
                let between = rects.iter().enumerate().any(|(i, r)| {
                    m.frames[i].lane == ls
                        && i != s
                        && i != k
                        && r.left() > a.left()
                        && r.right() < b.right()
                });
                if !between {
                    vec![pos2(a.right(), a.center().y), pos2(b.left(), b.center().y)]
                } else {
                    // Over the lane's top, along the gutter above it.
                    let g = track(lane_top[ls] + 8.0, a.right() - 16.0, b.left() + 16.0);
                    flowkit::rounded(
                        &[
                            pos2(a.right() - 16.0, a.top()),
                            pos2(a.right() - 16.0, g),
                            pos2(b.left() + 16.0, g),
                            pos2(b.left() + 16.0, b.top()),
                        ],
                        8.0,
                    )
                }
            } else {
                let down = lt > ls;
                let (ya, yb) = if down {
                    (a.bottom(), b.top())
                } else {
                    (a.top(), b.bottom())
                };
                let lo = a.left().max(b.left()) + 8.0;
                let hi = a.right().min(b.right()) - 8.0;
                let straight_x = (lo + hi) / 2.0;
                if hi >= lo && clear(straight_x, ya, yb, [s, k]) {
                    vec![pos2(straight_x, ya), pos2(straight_x, yb)]
                } else {
                    // Out of the source, along the gutter next to its lane,
                    // then straight into the target.
                    let gutter = if down { lane_bottom(ls) } else { lane_top[ls] };
                    let xa = a.right() - 16.0;
                    let mut xb = b.left() + 16.0;
                    let mut found = false;
                    let mut cand = xb;
                    while cand <= b.right() - 12.0 {
                        if clear(cand, gutter, yb, [s, k]) {
                            xb = cand;
                            found = true;
                            break;
                        }
                        cand += 12.0;
                    }
                    if !found {
                        xb = b.left() + 16.0;
                    }
                    let g = track(gutter, xa, xb);
                    flowkit::rounded(&[pos2(xa, ya), pos2(xa, g), pos2(xb, g), pos2(xb, yb)], 8.0)
                }
            };
            placed.lines.push(PlacedLine::new(pts).arrow());
        }
    }
    // Notes.
    for (k, f) in m.frames.iter().enumerate() {
        let r = rects[k];
        let (fill, stroke) = colors(f.kind);
        placed.shapes.push(
            PlacedShape::new(ShapeKind::Rect {
                rect: r,
                radius: 4.0,
            })
            .fill(fill)
            .stroke(stroke, 1.3),
        );
        let cap = small(f.kind.caption());
        let mut cx = r.left() + 10.0;
        if f.kind == Kind::Processor {
            gear(
                pos2(cx + 6.0, r.top() + 10.0 + cap.y / 2.0),
                stroke,
                &mut placed.shapes,
            );
            cx += 16.0;
        }
        if f.kind == Kind::Ui {
            // A screen: a bar across its top.
            let yb = r.top() + 10.0 + cap.y + 2.0;
            placed.shapes.push(
                PlacedShape::new(ShapeKind::Polyline(vec![
                    pos2(r.left(), yb),
                    pos2(r.right(), yb),
                ]))
                .stroke(Tone::Quiet, 1.0),
            );
            for d in 0..3 {
                placed.shapes.push(
                    PlacedShape::new(ShapeKind::Ellipse {
                        center: pos2(
                            r.right() - 12.0 - 7.0 * d as f32,
                            r.top() + 10.0 + cap.y / 2.0,
                        ),
                        radius: Vec2::splat(2.0),
                    })
                    .fill(Tone::Quiet),
                );
            }
        }
        placed.texts.push(
            PlacedText::new(
                f.kind.caption(),
                pos2(cx + cap.x / 2.0, r.top() + 10.0 + cap.y / 2.0),
            )
            .size(0.78)
            .color(if f.kind == Kind::Ui {
                Tone::Muted
            } else {
                stroke
            })
            .align(Align::Left),
        );
        if f.kind != Kind::Ui {
            let num = small(&f.shown);
            placed.texts.push(
                PlacedText::new(
                    f.shown.clone(),
                    pos2(r.right() - 10.0 - num.x / 2.0, r.top() + 10.0 + cap.y / 2.0),
                )
                .size(0.78)
                .color(Tone::Muted),
            );
        }
        let name = measure(&super::label::bold(&f.name));
        let ny = r.top()
            + 10.0
            + cap.y
            + 4.0
            + name.y / 2.0
            + if f.data.is_empty() {
                (r.height() - (10.0 + cap.y + 4.0 + name.y + 12.0)) / 2.0
            } else {
                0.0
            };
        placed.texts.push(
            PlacedText::new(f.name.clone(), pos2(r.center().x, ny))
                .strong()
                .color(Tone::Ink),
        );
        let mut y = ny + name.y / 2.0 + 6.0;
        for d in &f.data {
            let s = measure(d) * 0.82;
            placed.texts.push(
                PlacedText::new(d.clone(), pos2(r.left() + 12.0 + s.x / 2.0, y + row / 2.0))
                    .size(0.82)
                    .align(Align::Left)
                    .color(Tone::Muted),
            );
            y += row;
        }
    }
    placed.size = Vec2::new(right + MARGIN, bottom + MARGIN);
    placed
}
