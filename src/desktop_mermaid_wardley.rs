//! Wardley maps (mm-charts slice, `wardley-beta`): the evolution axis
//! (Genesis → Commodity, or the stages of `evolution A -> B@0.4 -> …`, with
//! `/` for two-line names) and the visibility axis; `anchor`s and
//! `component`s at `[visibility, evolution]` with `label [dx, dy]` offsets
//! and the decorators `(inertia)`, `(build)`, `(buy)`, `(outsource)` and
//! `(market)`; links (`->`, `-->`, `-.->`, `+>`, `+<`, `+<>`, `+'text'>`,
//! `A -> B; note`); `evolve Name 0.8`; trends (`Name -.- (x, y)`);
//! `pipeline Name { component "X" [0.4] }`; `note`, `annotations`,
//! `annotation`, `accelerator` and `deaccelerator`; `size [w, h]`.
//!
//! Settings (`wardley-beta.…` or `wardley.…`): `width`, `height` (when no
//! `size` is written), `padding`, `nodeRadius`, `nodeLabelOffset`,
//! `axisFontSize`, `labelFontSize` and `showGrid`. Colours follow the
//! diagram's theme. Labels are placed together, so none crosses a line or
//! another label where a place free of both exists.
use super::charts_kit::{self as kit, find_outside, left_text, number, split_list};
use super::egui::{pos2, Pos2, Rect};
use super::{
    clean_label, fail, quote, ParseError, Placed, PlacedLine, PlacedShape, PlacedText, ShapeKind,
    Tone, Vec2, MAX_EDGES, MAX_ITEMS, MAX_NODES,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Sourcing {
    Build,
    Buy,
    Outsource,
    Market,
}
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct WComponent {
    pub name: String,
    pub vis: f32,
    pub evo: f32,
    pub anchor: bool,
    pub label: Option<(f32, f32)>,
    pub inertia: bool,
    pub sourcing: Option<Sourcing>,
    /// A pipeline's member: drawn inside its parent's pipeline.
    pub in_pipeline: bool,
    /// How many pipeline boxes down it is drawn: 0 on its own row, 1 in
    /// its parent's box, 2 in the box of a member's own pipeline, …
    pub nest: u16,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum LinkKind {
    Plain,
    Dashed,
    Flow,
    FlowBack,
    FlowBoth,
}
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct WLink {
    pub from: usize,
    pub to: usize,
    pub kind: LinkKind,
    pub label: Option<String>,
}
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct WNote {
    pub text: String,
    pub vis: f32,
    pub evo: f32,
}
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Annotation {
    pub number: u32,
    pub points: Vec<(f32, f32)>,
    pub text: String,
}
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Force {
    pub name: String,
    pub vis: f32,
    pub evo: f32,
    pub speeds_up: bool,
}
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Wardley {
    pub title: Option<String>,
    pub size: (f32, f32),
    pub style: WardleyStyle,
    /// Stage names (a `\n` between two names) and where each ends (0–1).
    pub stages: Vec<(String, f32)>,
    pub components: Vec<WComponent>,
    pub links: Vec<WLink>,
    pub evolves: Vec<(usize, f32)>,
    /// Predicted positions: (component, evolution, visibility).
    pub trends: Vec<(usize, f32, f32)>,
    pub pipelines: Vec<(usize, Vec<usize>)>,
    pub notes: Vec<WNote>,
    pub annotations: Vec<Annotation>,
    pub annotations_at: Option<(f32, f32)>,
    pub forces: Vec<Force>,
}

/// The map's settings, in Mermaid's pixels.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct WardleyStyle {
    pub padding: f32,
    pub node_radius: f32,
    pub label_offset: f32,
    pub axis_font: f32,
    pub label_font: f32,
    pub grid: bool,
}

fn default_stages() -> Vec<(String, f32)> {
    ["Genesis", "Custom", "Product", "Commodity"]
        .iter()
        .enumerate()
        .map(|(i, s)| ((*s).to_owned(), (i + 1) as f32 / 4.0))
        .collect()
}

/// `[a, b]` at the start of `text`: the two numbers and the rest.
fn pair(text: &str) -> Result<((f32, f32), &str), String> {
    let t = text.trim_start();
    let Some(inner) = t.strip_prefix('[') else {
        return Err(format!(
            "`{}` should be coordinates like [0.6, 0.4]",
            quote(t)
        ));
    };
    let Some(end) = inner.find(']') else {
        return Err("the `[` is never closed with `]`".into());
    };
    let parts: Vec<&str> = inner[..end].split(',').collect();
    let nums: Vec<f64> = parts.iter().filter_map(|p| number(p)).collect();
    if parts.len() != 2 || nums.len() != 2 {
        return Err(format!(
            "`[{}]` should be two numbers, like [0.6, 0.4]",
            quote(&inner[..end])
        ));
    }
    Ok(((nums[0] as f32, nums[1] as f32), &inner[end + 1..]))
}
fn unit(v: (f32, f32)) -> Result<(f32, f32), String> {
    if (0.0..=1.0).contains(&v.0) && (0.0..=1.0).contains(&v.1) {
        Ok(v)
    } else {
        Err("map coordinates are [visibility, evolution], each from 0 to 1".into())
    }
}
/// A name, quoted or not, up to `[`.
fn name_before_bracket(text: &str) -> Result<(String, &str), String> {
    let t = text.trim_start();
    if let Some(r) = t.strip_prefix('"') {
        let end = r
            .find('"')
            .ok_or_else(|| format!("the quote in `{}` is never closed", quote(t)))?;
        return Ok((r[..end].to_owned(), &r[end + 1..]));
    }
    let end = t.find('[').unwrap_or(t.len());
    Ok((t[..end].trim().to_owned(), &t[end..]))
}
fn quoted(text: &str) -> Result<(String, &str), String> {
    let t = text.trim_start();
    let Some(r) = t.strip_prefix('"') else {
        return Err(format!("`{}` should be quoted text", quote(t)));
    };
    let end = r.find('"').ok_or("the quote is never closed")?;
    Ok((clean_label(&r[..end]), &r[end + 1..]))
}
fn bare(name: &str) -> String {
    name.trim().trim_matches('"').trim().to_owned()
}

struct Pending {
    line: usize,
    from: String,
    to: String,
    kind: LinkKind,
    label: Option<String>,
}

/// The link arrow in `t`, earliest first: (at, length, kind, label).
fn find_arrow(t: &str) -> Option<(usize, usize, LinkKind, Option<String>)> {
    let mut best: Option<(usize, usize, LinkKind, Option<String>)> = None;
    let mut consider = |at: usize, len: usize, kind: LinkKind, label: Option<String>| {
        let better = match &best {
            None => true,
            Some((b, bl, _, _)) => at < *b || (at == *b && len > *bl),
        };
        if better {
            best = Some((at, len, kind, label));
        }
    };
    for (token, kind) in [
        ("+<>", LinkKind::FlowBoth),
        ("+<", LinkKind::FlowBack),
        ("+>", LinkKind::Flow),
        ("-.->", LinkKind::Dashed),
        ("-->", LinkKind::Plain),
        ("->", LinkKind::Plain),
    ] {
        if let Some(at) = find_outside(t, token) {
            consider(at, token.len(), kind, None);
        }
    }
    if let Some(at) = t.find("+'") {
        if let Some(end) = t[at + 2..].find("'>") {
            let label = clean_label(&t[at + 2..at + 2 + end]);
            consider(at, end + 4, LinkKind::Flow, Some(label));
        }
    }
    best
}

pub(crate) fn parse(lines: &[(usize, &str)]) -> Result<Wardley, ParseError> {
    let cfg = kit::config();
    let n = |k: &str| {
        kit::num(
            &cfg,
            &[&format!("wardley-beta.{k}"), &format!("wardley.{k}")],
        )
    };
    let mut w = Wardley {
        title: None,
        size: (
            n("width").map_or(1100.0, |v| v.clamp(200.0, 4000.0)),
            n("height").map_or(600.0, |v| v.clamp(150.0, 4000.0)),
        ),
        style: WardleyStyle {
            padding: n("padding").map_or(48.0, |v| v.clamp(0.0, 400.0)),
            node_radius: n("nodeRadius").map_or(6.0, |v| v.clamp(1.0, 30.0)),
            label_offset: n("nodeLabelOffset").map_or(8.0, |v| v.clamp(0.0, 60.0)),
            axis_font: n("axisFontSize").map_or(12.0, |v| v.clamp(6.0, 40.0)),
            label_font: n("labelFontSize").map_or(10.0, |v| v.clamp(5.0, 40.0)),
            grid: kit::flag(&cfg, &["wardley-beta.showGrid", "wardley.showGrid"]).unwrap_or(false),
        },
        stages: default_stages(),
        components: Vec::new(),
        links: Vec::new(),
        evolves: Vec::new(),
        trends: Vec::new(),
        pipelines: Vec::new(),
        notes: Vec::new(),
        annotations: Vec::new(),
        annotations_at: None,
        forces: Vec::new(),
    };
    let mut links: Vec<Pending> = Vec::new();
    let mut evolves: Vec<(usize, String, f32)> = Vec::new();
    let mut trends: Vec<(usize, String, f32, f32)> = Vec::new();
    // The pipeline being read: its parent's name and members.
    let mut pipeline: Option<(usize, String, Vec<usize>)> = None;
    let mut pipelines: Vec<(usize, String, Vec<usize>)> = Vec::new();
    for &(no, line) in lines {
        let t = line.trim();
        if t.is_empty() || t.starts_with("%%") {
            continue;
        }
        // A trailing `%% comment`.
        let t = match find_outside(t, "%%") {
            Some(i) => t[..i].trim(),
            None => t,
        };
        let e = |message: String| ParseError { line: no, message };
        if let Some((_, _, members)) = pipeline.as_mut() {
            if t == "}" {
                pipelines.push(pipeline.take().unwrap_or_default());
                continue;
            }
            let Some(rest) = t.strip_prefix("component") else {
                return fail(
                    no,
                    "a pipeline holds `component \"Name\" [evolution]` lines, closed by `}`",
                );
            };
            let (name, after) = name_before_bracket(rest).map_err(e)?;
            let after = after.trim();
            let evo = after
                .strip_prefix('[')
                .and_then(|r| r.split(']').next())
                .and_then(number)
                .filter(|v| (0.0..=1.0).contains(v))
                .ok_or_else(|| ParseError {
                    line: no,
                    message: "a pipeline member's evolution is one number from 0 to 1, like [0.4]"
                        .into(),
                })?;
            if w.components.len() < MAX_NODES {
                w.components.push(WComponent {
                    name: clean_label(&name),
                    vis: 0.0,
                    evo: evo as f32,
                    anchor: false,
                    label: None,
                    inertia: false,
                    sourcing: None,
                    in_pipeline: true,
                    nest: 1,
                });
                members.push(w.components.len() - 1);
            }
            continue;
        }
        let word = t.split_whitespace().next().unwrap_or("");
        let rest = t[word.len()..].trim();
        match word {
            "title" => {
                w.title = Some(clean_label(rest)).filter(|s| !s.is_empty());
                continue;
            }
            "size" => {
                let ((a, b), _) = pair(rest).map_err(e)?;
                if a <= 0.0 || b <= 0.0 {
                    return fail(no, "a size is two positive numbers, like [1100, 600]");
                }
                w.size = (a.clamp(200.0, 4000.0), b.clamp(150.0, 4000.0));
                continue;
            }
            "evolution" => {
                let mut stages = Vec::new();
                let parts: Vec<&str> = rest.split("->").collect();
                for (i, part) in parts.iter().enumerate() {
                    let (name, end) =
                        match part.rsplit_once('@') {
                            Some((n, v)) => (
                                n,
                                Some(number(v).filter(|x| (0.0..=1.0).contains(x)).ok_or_else(
                                    || e(format!("`{}` is not a stage end from 0 to 1", quote(v))),
                                )? as f32),
                            ),
                            None => (*part, None),
                        };
                    let name = name
                        .split('/')
                        .map(clean_label)
                        .filter(|s| !s.is_empty())
                        .collect::<Vec<_>>()
                        .join("\n");
                    if name.is_empty() {
                        return fail(no, "a stage needs a name, like `evolution A -> B -> C`");
                    }
                    let end = end.unwrap_or((i + 1) as f32 / parts.len() as f32);
                    if stages.len() < 12 {
                        stages.push((name, end));
                    }
                }
                if stages.len() < 2 {
                    return fail(no, "write two stages or more: `evolution A -> B -> C`");
                }
                if stages.windows(2).any(|s| s[1].1 <= s[0].1) {
                    return fail(no, "stage ends must grow from left to right");
                }
                if let Some(last) = stages.last_mut() {
                    last.1 = last.1.max(1.0);
                }
                w.stages = stages;
                continue;
            }
            "anchor" | "component" => {
                let (name, after) = name_before_bracket(rest).map_err(e)?;
                let name = clean_label(&name);
                if name.is_empty() {
                    return fail(no, format!("{word} needs a name before its coordinates"));
                }
                let ((vis, evo), mut after) = pair(after).map_err(e)?;
                let (vis, evo) = unit((vis, evo)).map_err(e)?;
                let mut c = WComponent {
                    name,
                    vis,
                    evo,
                    anchor: word == "anchor",
                    label: None,
                    inertia: false,
                    sourcing: None,
                    in_pipeline: false,
                    nest: 0,
                };
                loop {
                    let a = after.trim_start();
                    if let Some(r) = a.strip_prefix("label") {
                        let ((dx, dy), r) = pair(r).map_err(e)?;
                        c.label = Some((dx.clamp(-400.0, 400.0), dy.clamp(-400.0, 400.0)));
                        after = r;
                    } else if let Some(r) = a.strip_prefix('(') {
                        let Some(end) = r.find(')') else {
                            return fail(no, "the `(` is never closed with `)`");
                        };
                        match r[..end].trim() {
                            "inertia" => c.inertia = true,
                            "build" => c.sourcing = Some(Sourcing::Build),
                            "buy" => c.sourcing = Some(Sourcing::Buy),
                            "outsource" => c.sourcing = Some(Sourcing::Outsource),
                            "market" => c.sourcing = Some(Sourcing::Market),
                            other => {
                                return fail(
                                    no,
                                    format!(
                                        "`({})` is not inertia, build, buy, outsource or market",
                                        quote(other)
                                    ),
                                )
                            }
                        }
                        after = &r[end + 1..];
                    } else if a.is_empty() {
                        break;
                    } else {
                        return fail(no, format!("`{}` is not understood here", quote(a)));
                    }
                }
                if w.components.len() < MAX_NODES {
                    w.components.push(c);
                }
                continue;
            }
            "evolve" => {
                let Some((name, v)) = rest.rsplit_once(char::is_whitespace) else {
                    return fail(no, "write `evolve Name 0.8`");
                };
                let Some(v) = number(v).filter(|v| (0.0..=1.0).contains(v)) else {
                    return fail(
                        no,
                        format!("`{}` is not an evolution from 0 to 1", quote(v)),
                    );
                };
                if evolves.len() < MAX_ITEMS {
                    evolves.push((no, bare(name), v as f32));
                }
                continue;
            }
            "pipeline" => {
                let Some(name) = rest.strip_suffix('{') else {
                    return fail(
                        no,
                        "write `pipeline Name {` and its members on the lines after",
                    );
                };
                pipeline = Some((no, bare(name), Vec::new()));
                continue;
            }
            "note" => {
                let (text, after) = quoted(rest).map_err(e)?;
                let (at, _) = pair(after).map_err(e)?;
                let (vis, evo) = unit(at).map_err(e)?;
                if w.notes.len() < MAX_ITEMS {
                    w.notes.push(WNote { text, vis, evo });
                }
                continue;
            }
            "annotations" => {
                let (at, _) = pair(rest).map_err(e)?;
                w.annotations_at = Some(unit(at).map_err(e)?);
                continue;
            }
            "annotation" => {
                let Some((n, after)) = rest.split_once(',') else {
                    return fail(no, "write `annotation 1,[0.5, 0.4] \"Text\"`");
                };
                let Some(n) = number(n).filter(|n| *n >= 0.0 && *n < 1e6) else {
                    return fail(no, format!("`{}` is not an annotation number", quote(n)));
                };
                let after = after.trim_start();
                let mut points = Vec::new();
                let tail = if let Some(inner) = after.strip_prefix("[[") {
                    // Several places: [[v, e], [v, e]].
                    let Some(end) = inner.find("]]") else {
                        return fail(no, "the `[[` is never closed with `]]`");
                    };
                    for p in split_list(&format!("[{}]", &inner[..end]), ',') {
                        let (pt, _) = pair(p).map_err(e)?;
                        points.push(unit(pt).map_err(e)?);
                    }
                    &inner[end + 2..]
                } else {
                    let (pt, r) = pair(after).map_err(e)?;
                    points.push(unit(pt).map_err(e)?);
                    r
                };
                let text = if tail.trim().is_empty() {
                    String::new()
                } else {
                    quoted(tail).map_err(e)?.0
                };
                if w.annotations.len() < MAX_ITEMS {
                    w.annotations.push(Annotation {
                        number: n as u32,
                        points,
                        text,
                    });
                }
                continue;
            }
            "accelerator" | "deaccelerator" => {
                let (name, after) = quoted(rest).map_err(e)?;
                let (at, _) = pair(after).map_err(e)?;
                let (vis, evo) = unit(at).map_err(e)?;
                if w.forces.len() < MAX_ITEMS {
                    w.forces.push(Force {
                        name,
                        vis,
                        evo,
                        speeds_up: word == "accelerator",
                    });
                }
                continue;
            }
            _ => {}
        }
        // A trend: `Name -.- (x, y)` (evolution, then visibility).
        if !t.contains("-.->") {
            if let Some(at) = find_outside(t, "-.-") {
                let target = t[at + 3..].trim();
                let Some(inner) = target.strip_prefix('(').and_then(|r| r.strip_suffix(')')) else {
                    return fail(no, "a trend is `Name -.- (evolution, visibility)`");
                };
                let nums: Vec<f64> = inner.split(',').filter_map(number).collect();
                if nums.len() != 2 || nums.iter().any(|v| !(0.0..=1.0).contains(v)) {
                    return fail(no, "a trend's place is two numbers from 0 to 1");
                }
                if trends.len() < MAX_ITEMS {
                    trends.push((no, bare(&t[..at]), nums[0] as f32, nums[1] as f32));
                }
                continue;
            }
        }
        // A link.
        let Some((at, len, kind, flow_label)) = find_arrow(t) else {
            return fail(
                no,
                format!(
                    "`{}` is not a Wardley statement (component, anchor, a link like `A -> B`, evolve, pipeline, note, …)",
                    quote(t)
                ),
            );
        };
        let from = bare(&t[..at]);
        let after = &t[at + len..];
        let (to, label) = match find_outside(after, ";") {
            Some(i) => (bare(&after[..i]), Some(clean_label(&after[i + 1..]))),
            None => (bare(after), None),
        };
        if from.is_empty() || to.is_empty() {
            return fail(no, "a link needs a component on each side, like `A -> B`");
        }
        if links.len() < MAX_EDGES {
            links.push(Pending {
                line: no,
                from,
                to,
                kind,
                label: flow_label.or(label).filter(|l| !l.is_empty()),
            });
        }
    }
    if let Some((no, _, _)) = pipeline {
        return fail(no, "the pipeline's `{` is never closed with `}`");
    }
    let find = |name: &str, line: usize, w: &Wardley| -> Result<usize, ParseError> {
        w.components
            .iter()
            .position(|c| !c.in_pipeline && c.name == name)
            .or_else(|| w.components.iter().position(|c| c.name == name))
            .ok_or_else(|| ParseError {
                line,
                message: format!("`{}` is not a component or an anchor", quote(name)),
            })
    };
    for (no, name, members) in pipelines {
        let parent = find(&name, no, &w)?;
        let vis = w.components[parent].vis;
        // A member's own pipeline hangs one box lower again.
        let nest = w.components[parent].nest.saturating_add(1);
        for &m in &members {
            w.components[m].vis = vis;
            w.components[m].nest = nest;
        }
        w.pipelines.push((parent, members));
    }
    for p in links {
        let from = find(&p.from, p.line, &w)?;
        let to = find(&p.to, p.line, &w)?;
        w.links.push(WLink {
            from,
            to,
            kind: p.kind,
            label: p.label,
        });
    }
    for (no, name, v) in evolves {
        let c = find(&name, no, &w)?;
        w.evolves.push((c, v));
    }
    for (no, name, x, y) in trends {
        let c = find(&name, no, &w)?;
        w.trends.push((c, x, y));
    }
    Ok(w)
}

fn sourcing_tone(s: Sourcing) -> u8 {
    match s {
        Sourcing::Build => 2,
        Sourcing::Buy => 0,
        Sourcing::Outsource => 3,
        Sourcing::Market => 1,
    }
}
fn sourcing_mark(s: Sourcing, c: Pos2, r: f32) -> ShapeKind {
    match s {
        Sourcing::Build => ShapeKind::Polygon(vec![
            pos2(c.x, c.y - r * 1.15),
            pos2(c.x + r, c.y + r * 0.7),
            pos2(c.x - r, c.y + r * 0.7),
        ]),
        Sourcing::Buy => ShapeKind::Polygon(vec![
            pos2(c.x, c.y - r),
            pos2(c.x + r, c.y),
            pos2(c.x, c.y + r),
            pos2(c.x - r, c.y),
        ]),
        Sourcing::Outsource => ShapeKind::Rect {
            rect: Rect::from_center_size(c, Vec2::splat(r * 1.6)),
            radius: 2.0,
        },
        Sourcing::Market => ShapeKind::Ellipse {
            center: c,
            radius: Vec2::splat(r),
        },
    }
}

/// Whether the segment from `a` to `b` touches `r`.
pub(crate) fn crosses(a: Pos2, b: Pos2, r: Rect) -> bool {
    if r.contains(a) || r.contains(b) {
        return true;
    }
    let side = |p: Pos2, q: Pos2, x: Pos2| (q.x - p.x) * (x.y - p.y) - (q.y - p.y) * (x.x - p.x);
    let cut = |p: Pos2, q: Pos2| {
        let (d1, d2) = (side(a, b, p), side(a, b, q));
        let (d3, d4) = (side(p, q, a), side(p, q, b));
        d1 * d2 < 0.0 && d3 * d4 < 0.0
    };
    let c = [
        r.left_top(),
        r.right_top(),
        r.right_bottom(),
        r.left_bottom(),
    ];
    (0..4).any(|i| cut(c[i], c[(i + 1) % 4]))
}

/// `p` moved `by` towards `q`.
fn toward(p: Pos2, q: Pos2, by: f32) -> Pos2 {
    let d = q - p;
    if d.length() < 1e-3 {
        p
    } else {
        p + d.normalized() * by.min(d.length() / 2.0)
    }
}

/// Where the segment from `inside` (in `r`) towards `out` leaves `r`.
fn exit_point(inside: Pos2, out: Pos2, r: Rect) -> Pos2 {
    let d = out - inside;
    let mut t = 1.0f32;
    if d.x.abs() > 1e-6 {
        let edge = if d.x > 0.0 { r.right() } else { r.left() };
        t = t.min(((edge - inside.x) / d.x).max(0.0));
    }
    if d.y.abs() > 1e-6 {
        let edge = if d.y > 0.0 { r.bottom() } else { r.top() };
        t = t.min(((edge - inside.y) / d.y).max(0.0));
    }
    inside + d * t
}

/// A label to place: its size, the point it belongs to, where it may go
/// (centres relative to that point), and the segments it may lie on (a
/// link's own label).
struct Slot {
    at: Pos2,
    size: Vec2,
    candidates: Vec<Vec2>,
    own: Vec<usize>,
    /// The mark it labels (kept clear), if any.
    mark: Option<(Pos2, f32)>,
    chosen: usize,
}

/// Everything a label must keep clear of.
struct Obstacles {
    segments: Vec<(Pos2, Pos2)>,
    rects: Vec<Rect>,
    marks: Vec<(Pos2, f32)>,
    map: Rect,
}

/// How bad a label is at `r`: line crossings worst, then overlaps with
/// labels and marks, then leaving the map.
fn badness(r: Rect, slot: &Slot, ob: &Obstacles, others: &[Rect]) -> f32 {
    let r = r.expand(1.5);
    let mut bad = 0.0;
    for (k, (a, b)) in ob.segments.iter().enumerate() {
        if !slot.own.contains(&k) && crosses(*a, *b, r) {
            bad += 100.0;
        }
    }
    bad += 60.0 * ob.rects.iter().filter(|o| o.intersects(r)).count() as f32;
    bad += 60.0 * others.iter().filter(|o| o.intersects(r)).count() as f32;
    for &(m, rad) in &ob.marks {
        let own = slot.mark.is_some_and(|(p, _)| (p - m).length() < 0.5);
        if r.expand(rad + if own { 1.0 } else { 0.0 }).contains(m) {
            bad += if own { 80.0 } else { 40.0 };
        }
    }
    if !ob.map.contains_rect(r) {
        bad += 30.0;
    }
    bad
}

/// Place every slot together: each takes its best place given the others,
/// round after round until none moves (bounded rounds; one greedy pass for
/// very large maps).
fn place_labels(slots: &mut [Slot], ob: &Obstacles) {
    let rect_of = |s: &Slot, k: usize| Rect::from_center_size(s.at + s.candidates[k], s.size);
    let work: usize = slots.iter().map(|s| s.candidates.len()).sum::<usize>()
        * (ob.segments.len() + ob.rects.len() + slots.len() + 1);
    let rounds = if work > 3_000_000 { 1 } else { 8 };
    let mut placed: Vec<Option<Rect>> = vec![None; slots.len()];
    for round in 0..rounds {
        let mut moved = false;
        for i in 0..slots.len() {
            let others: Vec<Rect> = placed
                .iter()
                .enumerate()
                .filter(|(j, _)| *j != i)
                .filter_map(|(_, r)| *r)
                .collect();
            let s = &slots[i];
            let (mut best, mut best_bad) = (s.chosen, f32::INFINITY);
            for k in 0..s.candidates.len() {
                let bad = badness(rect_of(s, k), s, ob, &others) + k as f32 * 0.25;
                if bad < best_bad - 1e-3 {
                    best = k;
                    best_bad = bad;
                }
            }
            if round == 0 || best != slots[i].chosen {
                moved |= round > 0;
                slots[i].chosen = best;
                placed[i] = Some(rect_of(&slots[i], best));
            }
        }
        if round > 0 && !moved {
            break;
        }
    }
}

/// Where a mark's label may go: the eight ways round it, near first, then
/// a step and two steps further out.
fn around(s: Vec2, right: f32, lift: f32) -> Vec<Vec2> {
    let mut out = Vec::with_capacity(24);
    for far in [0.0, 10.0, 22.0] {
        let (r, l) = (right + far, lift + far);
        out.extend([
            Vec2::new(r + s.x / 2.0, -l),
            Vec2::new(r + s.x / 2.0, l),
            Vec2::new(-r - s.x / 2.0, -l),
            Vec2::new(-r - s.x / 2.0, l),
            Vec2::new(0.0, -l - s.y / 2.0),
            Vec2::new(0.0, l + s.y / 2.0),
            Vec2::new(r + 2.0 + s.x / 2.0, 0.0),
            Vec2::new(-r - 2.0 - s.x / 2.0, 0.0),
        ]);
    }
    out
}

pub(crate) fn layout(w: &Wardley, measure: &dyn Fn(&str) -> Vec2) -> Placed {
    let mut placed = Placed::default();
    let st = &w.style;
    // The canvas size sets the map's shape; its scale suits a note's column.
    let width = (w.size.0 * 0.52).clamp(380.0, 860.0);
    let height = (w.size.1 * width / w.size.0).clamp(300.0, 900.0);
    let at = |vis: f32, evo: f32| pos2(evo * width, (1.0 - vis) * height);
    let line_h = measure("Ag").y;
    // Mermaid's pixels as these points: labels 10 and axes 12 show at 0.92.
    let label_size = (st.label_font / 10.0 * 0.92).clamp(0.5, 3.0);
    let axis_size = (st.axis_font / 12.0 * 0.92).clamp(0.5, 3.0);
    let radius = st.node_radius * 0.92;
    let offset = st.label_offset + 1.0;
    let bold = kit::bolded(measure);
    // `showGrid`: a light grid every tenth.
    if st.grid {
        for k in 1..10 {
            let f = k as f32 / 10.0;
            for line in [
                vec![pos2(f * width, 0.0), pos2(f * width, height)],
                vec![pos2(0.0, f * height), pos2(width, f * height)],
            ] {
                placed.shapes.push(
                    PlacedShape::new(ShapeKind::Polyline(line))
                        .stroke(Tone::Quiet, 0.6)
                        .back(),
                );
            }
        }
    }
    // Stages: dashed boundaries and names under the axis.
    let mut start = 0.0f32;
    let mut name_bottom: f32 = height;
    for (k, (name, end)) in w.stages.iter().enumerate() {
        let end = end.clamp(0.0, 1.0);
        if k + 1 < w.stages.len() {
            placed.shapes.push(
                PlacedShape::new(ShapeKind::Polyline(vec![
                    pos2(end * width, 0.0),
                    pos2(end * width, height),
                ]))
                .stroke(Tone::Quiet, 1.0)
                .dashed()
                .back(),
            );
        }
        let cx = (start + end) / 2.0 * width;
        let room = ((end - start) * width - 6.0).max(30.0);
        let text = name
            .lines()
            .map(|l| kit::elide(l, room, axis_size, measure))
            .collect::<Vec<_>>()
            .join("\n");
        let s = kit::measured(&text, axis_size, measure);
        placed.texts.push(
            PlacedText::new(text, pos2(cx, height + 10.0 + s.y / 2.0))
                .size(axis_size)
                .color(Tone::Muted),
        );
        name_bottom = name_bottom.max(height + 10.0 + s.y);
        start = end;
    }
    // The axes, with their arrow heads.
    placed.lines.push(
        PlacedLine::new(vec![pos2(0.0, height), pos2(0.0, -6.0)])
            .arrow()
            .color(Tone::Ink),
    );
    placed.lines.push(
        PlacedLine::new(vec![pos2(0.0, height), pos2(width + 6.0, height)])
            .arrow()
            .color(Tone::Ink),
    );
    let title_size = axis_size * 0.92;
    placed.texts.push(
        kit::right_text("Visible", -10.0, 8.0, title_size, measure)
            .color(Tone::Muted)
            .italic(),
    );
    placed.texts.push(
        kit::right_text("Invisible", -10.0, height - 8.0, title_size, measure)
            .color(Tone::Muted)
            .italic(),
    );
    placed
        .texts
        .push(kit::left_bold("Value chain", 8.0, -12.0, title_size, measure).color(Tone::Muted));
    let key_y = name_bottom + 6.0 + line_h * title_size / 2.0;
    placed.texts.push(
        kit::right_bold("Evolution", width + 6.0, key_y, title_size, measure).color(Tone::Muted),
    );
    // A pipeline member is drawn in its parent's pipeline box (the box
    // spans 11 to 31 below the parent, its centre 21 below), and a member's
    // own pipeline one box lower, so links and arrows meet it there.
    let pos = |c: &WComponent| at(c.vis, c.evo) + Vec2::new(0.0, 21.0 * f32::from(c.nest));
    let anchor_rect = |c: &WComponent| {
        let text = kit::elide(&c.name, 180.0, 1.0, &bold);
        let s = kit::measured_bold(&text, 1.0, measure);
        let mut center = pos(c);
        if let Some((dx, dy)) = c.label {
            center += Vec2::new(dx, dy);
        }
        (
            text,
            Rect::from_center_size(center, s + Vec2::new(8.0, 3.0)),
        )
    };
    // Where a link meets a component: an anchor's label edge, or just
    // outside a component's mark.
    let end_of = |c: &WComponent, other: Pos2| {
        if c.anchor {
            exit_point(pos(c), other, anchor_rect(c).1.expand(2.0))
        } else {
            toward(pos(c), other, radius + 1.0)
        }
    };
    let mut ob = Obstacles {
        segments: Vec::new(),
        rects: Vec::new(),
        marks: Vec::new(),
        map: Rect::from_min_max(pos2(-4.0, -8.0), pos2(width + 60.0, height)),
    };
    // Sourcing marks behind their components.
    let mark_size = 13.0 * radius / 5.5;
    for c in w.components.iter().filter(|c| !c.in_pipeline) {
        if let Some(s) = c.sourcing {
            let hue = sourcing_tone(s);
            placed.shapes.push(
                PlacedShape::new(sourcing_mark(s, pos(c), mark_size))
                    .fill(Tone::Soft(hue))
                    .stroke(Tone::Series(hue), 1.0)
                    .back(),
            );
            ob.marks.push((pos(c), mark_size));
        }
    }
    // Pipelines: a box under the parent holding its members.
    let mut pipe_labels: Vec<(String, Pos2, f32)> = Vec::new();
    for (parent, members) in &w.pipelines {
        if members.is_empty() {
            continue;
        }
        let p = pos(&w.components[*parent]);
        let (lo, hi) = members.iter().fold((1.0f32, 0.0f32), |(l, h), &m| {
            (l.min(w.components[m].evo), h.max(w.components[m].evo))
        });
        let r = Rect::from_min_max(
            pos2(lo * width - 14.0, p.y + 11.0),
            pos2(hi * width + 14.0, p.y + 31.0),
        );
        placed.shapes.push(
            PlacedShape::new(ShapeKind::Rect {
                rect: r,
                radius: 3.0,
            })
            .fill(Tone::Paper)
            .stroke(Tone::Ink, 1.0)
            .back(),
        );
        ob.rects.push(r);
        placed
            .lines
            .push(PlacedLine::new(vec![pos2(p.x, p.y + radius), pos2(p.x, r.top())]).quiet());
        ob.segments
            .push((pos2(p.x, p.y + radius), pos2(p.x, r.top())));
        for &m in members {
            let c = &w.components[m];
            let q = pos2(c.evo * width, r.center().y);
            placed.shapes.push(
                PlacedShape::new(ShapeKind::Ellipse {
                    center: q,
                    radius: Vec2::splat(4.5),
                })
                .fill(Tone::Paper)
                .stroke(Tone::Ink, 1.3),
            );
            ob.marks.push((q, 5.5));
            pipe_labels.push((
                kit::elide(&c.name, 120.0, 0.85, measure),
                q,
                r.bottom() + 4.0 + line_h * 0.85 / 2.0 - q.y,
            ));
        }
    }
    // Links, under the components.
    let mut link_segment = Vec::new();
    for l in &w.links {
        let (fc, tc) = (&w.components[l.from], &w.components[l.to]);
        let (a, b) = (pos(fc), pos(tc));
        let (a2, b2) = (end_of(fc, b), end_of(tc, a));
        let mut line = PlacedLine::new(vec![a2, b2]);
        match l.kind {
            LinkKind::Plain => line = line.color(Tone::Line),
            LinkKind::Dashed => line = line.dashed().color(Tone::Line),
            LinkKind::Flow => line = line.arrow().color(Tone::Accent),
            LinkKind::FlowBack => {
                line = line.color(Tone::Accent);
                line.arrow_start = true;
            }
            LinkKind::FlowBoth => {
                line = line.arrow().color(Tone::Accent);
                line.arrow_start = true;
            }
        }
        placed.lines.push(line);
        link_segment.push(ob.segments.len());
        ob.segments.push((a2, b2));
    }
    // Where components are going: red dashed arrows to a ghost; trends.
    let mut ghosts: Vec<(usize, Pos2)> = Vec::new();
    for &(c, to) in &w.evolves {
        let comp = &w.components[c];
        let a = pos(comp);
        // The ghost sits on the same row as the component's mark.
        let b = pos2(to * width, a.y);
        if (b - a).length() < 2.0 * radius {
            continue;
        }
        let (a2, b2) = (toward(a, b, radius + 2.0), toward(b, a, radius + 2.0));
        placed.lines.push(
            PlacedLine::new(vec![a2, b2])
                .arrow()
                .dashed()
                .color(Tone::Crit),
        );
        ob.segments.push((a2, b2));
        placed.shapes.push(
            PlacedShape::new(ShapeKind::Ellipse {
                center: b,
                radius: Vec2::splat(radius),
            })
            .fill(Tone::Paper)
            .stroke(Tone::Crit, 1.4),
        );
        ob.marks.push((b, radius + 2.0));
        ghosts.push((c, b));
    }
    for &(c, x, y) in &w.trends {
        let a = pos(&w.components[c]);
        let b = at(y, x);
        let (a2, b2) = (toward(a, b, radius + 2.0), toward(b, a, radius + 2.0));
        placed
            .lines
            .push(PlacedLine::new(vec![a2, b2]).dashed().color(Tone::Muted));
        ob.segments.push((a2, b2));
        placed.shapes.push(
            PlacedShape::new(ShapeKind::Ellipse {
                center: b,
                radius: Vec2::splat(radius - 1.0),
            })
            .stroke(Tone::Muted, 1.2)
            .dashed(),
        );
        ob.marks.push((b, radius));
    }
    // Components and anchors.
    for c in w.components.iter().filter(|c| !c.in_pipeline) {
        let p = pos(c);
        if c.anchor {
            let (text, r) = anchor_rect(c);
            placed.texts.push(
                PlacedText::new(text, r.center())
                    .strong()
                    .color(Tone::Ink)
                    .ground(),
            );
            ob.rects.push(r);
            continue;
        }
        placed.shapes.push(
            PlacedShape::new(ShapeKind::Ellipse {
                center: p,
                radius: Vec2::splat(radius),
            })
            .fill(Tone::Paper)
            .stroke(Tone::Ink, 1.5),
        );
        ob.marks.push((p, radius + 1.0));
        if c.inertia {
            let bar = Rect::from_center_size(
                pos2(p.x + radius + 11.5, p.y),
                Vec2::new(4.0, radius * 4.0),
            );
            placed.shapes.push(
                PlacedShape::new(ShapeKind::Rect {
                    rect: bar,
                    radius: 1.0,
                })
                .fill(Tone::Ink),
            );
            ob.rects.push(bar.expand(1.0));
        }
    }
    // Forces: a broad arrow pointing the way evolution is pushed.
    for f in &w.forces {
        let p = at(f.vis, f.evo);
        let (len, half) = (64.0f32, 9.0f32);
        let sign = if f.speeds_up { 1.0 } else { -1.0 };
        let hue = if f.speeds_up { 5 } else { 4 };
        let shaft_end = p.x + sign * (len / 2.0 - 16.0);
        placed.shapes.push(
            PlacedShape::new(ShapeKind::Rect {
                rect: Rect::from_two_pos(
                    pos2(p.x - sign * len / 2.0, p.y - half * 0.55),
                    pos2(shaft_end, p.y + half * 0.55),
                ),
                radius: 1.0,
            })
            .fill(Tone::Series(hue)),
        );
        placed.shapes.push(
            PlacedShape::new(ShapeKind::Polygon(vec![
                pos2(shaft_end - sign * 0.5, p.y - half * 1.3),
                pos2(p.x + sign * len / 2.0, p.y),
                pos2(shaft_end - sign * 0.5, p.y + half * 1.3),
            ]))
            .fill(Tone::Series(hue)),
        );
        ob.rects.push(Rect::from_center_size(
            p,
            Vec2::new(len + 2.0, half * 2.6 + 2.0),
        ));
        let t = PlacedText::new(
            kit::elide(&f.name, 160.0, 0.85, &bold),
            pos2(p.x, p.y + half * 1.3 + 4.0 + line_h * 0.85 / 2.0),
        )
        .size(0.85)
        .strong()
        .color(Tone::Series(hue));
        ob.rects.push(kit::text_rect(&t, measure));
        placed.texts.push(t);
    }
    // Notes, on a ground so lines under them do not cut them.
    for n in &w.notes {
        let p = at(n.vis, n.evo);
        let text = kit::fit_lines(&n.text, 200.0, 3, 0.92, &bold);
        let s = kit::measured_bold(&text, 0.92, measure);
        let mut t = PlacedText::new(text, pos2(p.x + s.x / 2.0, p.y))
            .size(0.92)
            .strong()
            .color(Tone::Ink)
            .align(super::Align::Left);
        t.ground = true;
        ob.rects.push(kit::text_rect(&t, measure));
        placed.texts.push(t);
    }
    // Annotations: numbered marks, and their list.
    for a in &w.annotations {
        for &(vis, evo) in &a.points {
            let p = at(vis, evo);
            placed.shapes.push(
                PlacedShape::new(ShapeKind::Ellipse {
                    center: p,
                    radius: Vec2::splat(9.0),
                })
                .fill(Tone::Paper)
                .stroke(Tone::Accent, 1.4),
            );
            placed.texts.push(
                PlacedText::new(a.number.to_string(), p)
                    .size(0.8)
                    .strong()
                    .color(Tone::Accent),
            );
            ob.rects.push(Rect::from_center_size(p, Vec2::splat(20.0)));
        }
    }
    if !w.annotations.is_empty() {
        let mut list: Vec<&Annotation> = w.annotations.iter().collect();
        list.sort_by_key(|a| a.number);
        let rows: Vec<String> = list
            .iter()
            .filter(|a| !a.text.is_empty())
            .map(|a| kit::elide(&format!("{}. {}", a.number, a.text), 240.0, 0.85, measure))
            .collect();
        if !rows.is_empty() {
            let (vis, evo) = w.annotations_at.unwrap_or((0.98, 0.02));
            let corner = at(vis, evo);
            let row_h = line_h * 0.85 + 5.0;
            let title_w = kit::measured_bold("Annotations", 0.85, measure).x;
            let wide = rows
                .iter()
                .map(|r| kit::measured(r, 0.85, measure).x)
                .fold(title_w, f32::max);
            let title_h = line_h * 0.85 + 6.0;
            let r = Rect::from_min_size(
                corner,
                Vec2::new(wide + 20.0, title_h + rows.len() as f32 * row_h + 10.0),
            );
            // Kept inside the map.
            let dx = (width - r.right()).min(0.0) + (-r.left()).max(0.0);
            let dy = (height - r.bottom()).min(0.0) + (-r.top()).max(0.0);
            let r = r.translate(Vec2::new(dx, dy));
            placed.shapes.push(
                PlacedShape::new(ShapeKind::Rect {
                    rect: r,
                    radius: 4.0,
                })
                .fill(Tone::Paper)
                .stroke(Tone::Quiet, 1.0),
            );
            ob.rects.push(r);
            placed.texts.push(
                kit::left_bold(
                    "Annotations",
                    r.left() + 10.0,
                    r.top() + 5.0 + title_h / 2.0,
                    0.85,
                    measure,
                )
                .color(Tone::Accent),
            );
            for (k, row) in rows.into_iter().enumerate() {
                placed.texts.push(
                    left_text(
                        row,
                        r.left() + 10.0,
                        r.top() + 5.0 + title_h + row_h * (k as f32 + 0.5),
                        0.85,
                        measure,
                    )
                    .color(Tone::Ink),
                );
            }
        }
    }
    // Labels, placed together: components (an author's offset is kept),
    // the ghosts of evolving ones, and the links' own labels.
    enum Owner {
        Component,
        Ghost,
        Link,
        Pipe,
    }
    let mut slots: Vec<Slot> = Vec::new();
    let mut owners: Vec<(Owner, String)> = Vec::new();
    let component_slot = |c: &WComponent, at: Pos2, ghost: bool| -> (Slot, String) {
        let text = kit::elide(&c.name, 170.0, label_size, measure);
        let s = kit::measured(&text, label_size, measure);
        let right = offset
            + if c.inertia && !ghost { 14.0 } else { 0.0 }
            + if c.sourcing.is_some() && !ghost {
                6.0
            } else {
                0.0
            };
        let lift = offset
            + 3.0
            + if c.sourcing.is_some() && !ghost {
                4.0
            } else {
                0.0
            };
        let candidates = match c.label.filter(|_| !ghost) {
            Some((dx, dy)) => vec![Vec2::new(dx + s.x / 2.0, dy)],
            None => around(s, right, lift),
        };
        (
            Slot {
                at,
                size: s,
                candidates,
                own: Vec::new(),
                mark: Some((at, radius + 1.0)),
                chosen: 0,
            },
            text,
        )
    };
    for c in &w.components {
        if c.in_pipeline || c.anchor {
            continue;
        }
        let (slot, text) = component_slot(c, pos(c), false);
        slots.push(slot);
        owners.push((Owner::Component, text));
    }
    for &(c, b) in &ghosts {
        let (slot, text) = component_slot(&w.components[c], b, true);
        slots.push(slot);
        owners.push((Owner::Ghost, text));
    }
    for (l, link) in w.links.iter().enumerate() {
        let Some(label) = &link.label else { continue };
        let (a, b) = ob.segments[link_segment[l]];
        let text = kit::elide(label, 160.0, 0.85, measure);
        let s = kit::measured(&text, 0.85, measure) + Vec2::new(8.0, 3.0);
        let d = b - a;
        let normal = if d.length() > 1e-3 {
            Vec2::new(-d.y, d.x).normalized()
        } else {
            Vec2::new(0.0, 1.0)
        };
        let mid = a + d * 0.5;
        let mut candidates = Vec::new();
        for t in [0.5, 0.38, 0.62, 0.28, 0.72] {
            for side in [0.0, 1.0, -1.0] {
                candidates.push(a + d * t - mid + normal * side * (s.y / 2.0 + 5.0));
            }
        }
        slots.push(Slot {
            at: mid,
            size: s,
            candidates,
            own: vec![link_segment[l]],
            mark: None,
            chosen: 0,
        });
        owners.push((Owner::Link, text));
    }
    // A pipeline member's label: under the box, centred or to one side.
    for (text, q, dy) in pipe_labels {
        let s = kit::measured(&text, 0.85, measure) + Vec2::new(8.0, 3.0);
        let (side, clear) = (s.x / 2.0 - 6.0, s.x / 2.0 + 4.0);
        slots.push(Slot {
            at: q,
            size: s,
            candidates: vec![
                Vec2::new(0.0, dy),
                Vec2::new(side, dy),
                Vec2::new(-side, dy),
                Vec2::new(clear, dy),
                Vec2::new(-clear, dy),
                Vec2::new(0.0, dy + s.y),
                Vec2::new(clear, dy + s.y),
                Vec2::new(-clear, dy + s.y),
            ],
            own: Vec::new(),
            mark: None,
            chosen: 0,
        });
        owners.push((Owner::Pipe, text));
    }
    place_labels(&mut slots, &ob);
    for (slot, (owner, text)) in slots.iter().zip(owners) {
        let center = slot.at + slot.candidates[slot.chosen];
        let t = match owner {
            Owner::Component => PlacedText::new(text, center)
                .size(label_size)
                .color(Tone::Ink),
            Owner::Ghost => PlacedText::new(text, center)
                .size(label_size)
                .color(Tone::Crit),
            Owner::Link => PlacedText::new(text, center)
                .size(0.85)
                .color(Tone::Muted)
                .ground(),
            Owner::Pipe => PlacedText::new(text, center)
                .size(0.85)
                .color(Tone::Ink)
                .ground(),
        };
        placed.texts.push(t);
    }
    // A key to the sourcing marks in use.
    let used: Vec<Sourcing> = [
        Sourcing::Build,
        Sourcing::Buy,
        Sourcing::Outsource,
        Sourcing::Market,
    ]
    .into_iter()
    .filter(|s| w.components.iter().any(|c| c.sourcing == Some(*s)))
    .collect();
    if !used.is_empty() {
        let mut x = 0.0;
        for s in used {
            let hue = sourcing_tone(s);
            placed.shapes.push(
                PlacedShape::new(sourcing_mark(s, pos2(x + 7.0, key_y), 6.5))
                    .fill(Tone::Soft(hue))
                    .stroke(Tone::Series(hue), 1.0),
            );
            let name = match s {
                Sourcing::Build => "Build",
                Sourcing::Buy => "Buy",
                Sourcing::Outsource => "Outsource",
                Sourcing::Market => "Market",
            };
            placed
                .texts
                .push(left_text(name, x + 18.0, key_y, title_size, measure).color(Tone::Muted));
            x += 18.0 + kit::measured(name, title_size, measure).x + 18.0;
        }
    }
    kit::finish(&mut placed, measure, st.padding / 3.0);
    kit::add_title(&mut placed, w.title.as_deref(), 1.25, Tone::Ink, measure);
    placed
}
