//! Cynefin maps (mm-charts slice, `cynefin-beta`): the Complex (top left),
//! Complicated (top right), Chaotic (bottom left) and Clear (bottom right)
//! domains with wavy borders and the cliff between Clear and Chaotic,
//! Confusion as an ellipse in the middle (three items, then `+N more`),
//! quoted items listed under their domain, and movements between domains
//! (`complex --> complicated : "Pattern found"`) drawn as curved arrows,
//! each on an arc of its own with its label where nothing else is.
//!
//! Settings (`cynefin.…`): `width`, `height`, `padding`,
//! `showDomainDescriptions`, `boundaryAmplitude` and `seed`; theme
//! variables (`themeVariables.cynefin.…`): `complexBg`, `complicatedBg`,
//! `clearBg`, `chaoticBg`, `confusionBg`, `boundaryColor`,
//! `boundaryWidth`, `cliffColor`, `cliffWidth`, `arrowColor`,
//! `arrowWidth`, `labelColor`, `textColor`, `domainFontSize` and
//! `itemFontSize`.
use super::charts_kit::{self as kit, fit_lines, left_text, right_text};
use super::egui::{pos2, Pos2, Rect};
use super::paint::LineStyle;
use super::{
    clean_label, fail, quote, ParseError, Placed, PlacedLine, PlacedShape, PlacedText, ShapeKind,
    Tone, Vec2, MAX_EDGES, MAX_ITEMS,
};

/// Complex, complicated, chaotic, clear, confusion.
pub(crate) const DOMAINS: [&str; 5] = ["complex", "complicated", "chaotic", "clear", "confusion"];
const TITLES: [&str; 5] = ["Complex", "Complicated", "Chaotic", "Clear", "Confusion"];
const STEPS: [&str; 5] = [
    "Probe – Sense – Respond",
    "Sense – Analyse – Respond",
    "Act – Sense – Respond",
    "Sense – Categorise – Respond",
    "",
];
const PRACTICE: [&str; 5] = [
    "Emergent practice",
    "Good practice",
    "Novel practice",
    "Best practice",
    "",
];
const HUES: [u8; 4] = [3, 0, 4, 1];

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Cynefin {
    pub title: Option<String>,
    /// Items per domain, in `DOMAINS` order.
    pub items: [Vec<String>; 5],
    pub declared: [bool; 5],
    /// (from, to, label).
    pub moves: Vec<(usize, usize, String)>,
    pub descriptions: bool,
    pub amplitude: f32,
    pub style: CynefinStyle,
}
/// The map's settings (Mermaid's pixels) and theme colours.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct CynefinStyle {
    pub width: f32,
    pub height: f32,
    pub padding: f32,
    pub seed: f32,
    /// Complex, complicated, chaotic, clear, confusion grounds.
    pub grounds: [Option<Tone>; 5],
    pub boundary: Option<Tone>,
    pub boundary_width: f32,
    pub cliff: Option<Tone>,
    pub cliff_width: f32,
    pub arrow: Option<Tone>,
    pub arrow_width: f32,
    pub label: Option<Tone>,
    pub text: Option<Tone>,
    /// Domain names' and items' sizes as multiples of the diagram font.
    pub domain_size: f32,
    pub item_size: f32,
}

fn domain(word: &str) -> Option<usize> {
    let w = word.trim().to_ascii_lowercase();
    DOMAINS.iter().position(|d| *d == w)
}

pub(crate) fn parse(lines: &[(usize, &str)]) -> Result<Cynefin, ParseError> {
    let cfg = kit::config();
    let n = |k: &str| kit::num(&cfg, &[&format!("cynefin.{k}")]);
    let v = |k: &str| format!("themeVariables.cynefin.{k}");
    let tone = |k: &str| kit::color_tone(&cfg, &[&v(k)]);
    let width = |k: &str, d: f32| kit::num(&cfg, &[&v(k)]).map_or(d, |w| w.clamp(0.0, 16.0));
    let style = CynefinStyle {
        width: n("width").map_or(800.0, |w| w.clamp(300.0, 4000.0)),
        height: n("height").map_or(600.0, |h| h.clamp(200.0, 4000.0)),
        padding: n("padding").map_or(40.0, |p| p.clamp(0.0, 200.0)),
        seed: n("seed").unwrap_or(0.0),
        grounds: [
            "complexBg",
            "complicatedBg",
            "chaoticBg",
            "clearBg",
            "confusionBg",
        ]
        .map(tone),
        boundary: tone("boundaryColor"),
        boundary_width: width("boundaryWidth", 1.3),
        cliff: tone("cliffColor"),
        cliff_width: width("cliffWidth", 2.6),
        arrow: tone("arrowColor"),
        arrow_width: width("arrowWidth", 1.3),
        label: tone("labelColor"),
        text: tone("textColor"),
        domain_size: kit::font_size(&cfg, &[&v("domainFontSize")], 16.0, 1.15).unwrap_or(1.15),
        item_size: kit::font_size(&cfg, &[&v("itemFontSize")], 13.0, 0.92).unwrap_or(0.92),
    };
    let mut c = Cynefin {
        title: None,
        items: Default::default(),
        declared: [false; 5],
        moves: Vec::new(),
        descriptions: kit::flag(&cfg, &["cynefin.showDomainDescriptions"]).unwrap_or(true),
        amplitude: n("boundaryAmplitude").map_or(8.0, |a| a.clamp(0.0, 50.0)),
        style,
    };
    let mut current: Option<usize> = None;
    let mut count = 0usize;
    for &(no, line) in lines {
        let t = line.trim();
        if t.is_empty() || t.starts_with("%%") {
            continue;
        }
        if let Some(rest) = t.strip_prefix("title") {
            if rest.is_empty() || rest.starts_with(char::is_whitespace) {
                c.title = Some(clean_label(rest)).filter(|s| !s.is_empty());
                continue;
            }
        }
        if let Some(d) = domain(t) {
            c.declared[d] = true;
            current = Some(d);
            continue;
        }
        if t.starts_with('"') {
            let Some(d) = current else {
                return fail(
                    no,
                    "an item belongs under a domain (complex, complicated, clear, chaotic or confusion)",
                );
            };
            if !(t.len() >= 2 && t.ends_with('"')) {
                return fail(no, format!("the quote in `{}` is never closed", quote(t)));
            }
            if count < MAX_ITEMS {
                count += 1;
                c.items[d].push(clean_label(t));
            }
            continue;
        }
        if let Some((a, rest)) = t.split_once("-->") {
            let (b, label) = match rest.split_once(':') {
                Some((b, l)) => (b, clean_label(l)),
                None => (rest, String::new()),
            };
            let (Some(from), Some(to)) = (domain(a), domain(b)) else {
                let bad = if domain(a).is_none() { a } else { b };
                return fail(
                    no,
                    format!(
                        "`{}` is not a domain (complex, complicated, clear, chaotic, confusion)",
                        quote(bad)
                    ),
                );
            };
            // A movement into its own domain is not drawn.
            if from != to && c.moves.len() < MAX_EDGES.min(64) {
                c.moves.push((from, to, label));
            }
            continue;
        }
        return fail(
            no,
            format!(
                "`{}` is not a domain, a quoted item or a movement like `complex --> clear`",
                quote(t)
            ),
        );
    }
    Ok(c)
}

/// A wavy border from `a` to `b`: points displaced across the line by a
/// fixed sum of waves (the same input always draws the same border).
fn wavy(a: Pos2, b: Pos2, amplitude: f32, phase: f32) -> Vec<Pos2> {
    let d = b - a;
    let n = Vec2::new(-d.y, d.x).normalized();
    let steps = 32;
    (0..=steps)
        .map(|i| {
            let t = i as f32 / steps as f32;
            // Zero at both ends, so borders meet cleanly.
            let env = (t * std::f32::consts::PI).sin();
            let wave = (t * 9.0 + phase).sin() * 0.7 + (t * 17.0 + phase * 1.7).sin() * 0.3;
            a + d * t + n * wave * amplitude * env
        })
        .collect()
}

/// The waves' phases: fixed, or from a non-zero `seed` (the same seed
/// always draws the same borders).
fn phases(seed: f32) -> [f32; 4] {
    if seed == 0.0 || !seed.is_finite() {
        return [0.4, 2.1, 1.3, 3.7];
    }
    let mut x = (seed.to_bits() as u64) ^ 0x9e37_79b9_7f4a_7c15;
    std::array::from_fn(|_| {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        (x % 6283) as f32 / 1000.0
    })
}

/// A movement's arc: its points, and where its label may sit.
struct Arc {
    path: Vec<Pos2>,
    label: String,
}

pub(crate) fn layout(c: &Cynefin, measure: &dyn Fn(&str) -> Vec2) -> Placed {
    let mut placed = Placed::default();
    let st = &c.style;
    let line_h = measure("Ag").y;
    let bold = kit::bolded(measure);
    // Mermaid's 800 by 600 canvas shows as 660 across, each half at least
    // 210 tall; `padding` 40 keeps text 22 from the edges.
    let qw = (st.width * 0.825 / 2.0).max(150.0);
    let min_h = (st.height * 0.35).max(120.0);
    let inset = (st.padding * 0.55).max(4.0);
    let item_w = (qw * 0.58).clamp(110.0, 340.0);
    let (ds, is) = (st.domain_size, st.item_size);
    let ink = st.text.unwrap_or(Tone::Ink);
    // Each domain's text block: title, description, then items.
    let items: Vec<Vec<String>> = (0..4)
        .map(|d| {
            c.items[d]
                .iter()
                .map(|i| fit_lines(i, item_w - 16.0, 3, is, measure))
                .collect()
        })
        .collect();
    let head_h = line_h * ds
        + if c.descriptions {
            2.0 * line_h * 0.82 + 6.0
        } else {
            0.0
        };
    let block = |d: usize| {
        head_h
            + 10.0
            + items[d]
                .iter()
                .map(|i| i.lines().count() as f32 * line_h * is + 10.0 + 6.0)
                .sum::<f32>()
    };
    // Movements run on rings round Confusion, one ring each: the halves
    // grow so the outer ring clears the text blocks.
    let ring_room = |n: usize| {
        if n == 0 {
            0.0
        } else {
            (66.0 + 16.0 * (n as f32 - 1.0)) * 0.75 + 74.0
        }
    };
    let rings = c.moves.iter().filter(|m| m.0 < 4 && m.1 < 4).count();
    let top_h = (block(0).max(block(1)) + 28.0)
        .max(min_h)
        .max(block(0).max(block(1)) + ring_room(rings));
    let bottom_h = (block(2).max(block(3)) + 28.0)
        .max(min_h)
        .max(block(2).max(block(3)) + ring_room(rings));
    let (w, h) = (qw * 2.0, top_h + bottom_h);
    let mid = pos2(qw, top_h);
    let amp = c.amplitude;
    let ph = phases(st.seed);
    // Borders: the vertical one (top and bottom halves) and the horizontal.
    let up = wavy(pos2(mid.x, 0.0), mid, amp, ph[0]);
    let down = wavy(mid, pos2(mid.x, h), amp, ph[1]);
    let left = wavy(pos2(0.0, mid.y), mid, amp, ph[2]);
    let right = wavy(mid, pos2(w, mid.y), amp, ph[3]);
    let rev = |v: &[Pos2]| v.iter().rev().copied().collect::<Vec<_>>();
    // Domain grounds: each corner plus its two borders.
    let regions: [Vec<Pos2>; 4] = [
        // Complex: top left.
        [vec![pos2(0.0, 0.0)], up.clone(), rev(&left)].concat(),
        // Complicated: top right.
        [vec![pos2(w, 0.0)], rev(&right), rev(&up)].concat(),
        // Chaotic: bottom left.
        [vec![pos2(0.0, h)], left.clone(), down.clone()].concat(),
        // Clear: bottom right.
        [vec![pos2(w, h)], rev(&down), right.clone()].concat(),
    ];
    for (d, region) in regions.into_iter().enumerate() {
        placed.shapes.push(
            PlacedShape::new(ShapeKind::Polygon(region))
                .fill(st.grounds[d].unwrap_or(Tone::Soft(HUES[d])))
                .back(),
        );
    }
    placed.shapes.push(
        PlacedShape::new(ShapeKind::Rect {
            rect: Rect::from_min_size(Pos2::ZERO, Vec2::new(w, h)),
            radius: 0.0,
        })
        .stroke(Tone::Quiet, 1.2)
        .back(),
    );
    let boundary = st.boundary.unwrap_or(Tone::Line);
    if st.boundary_width > 0.0 {
        for border in [&up, &left, &right] {
            placed.shapes.push(
                PlacedShape::new(ShapeKind::Polyline(border.clone()))
                    .stroke(boundary, st.boundary_width)
                    .back(),
            );
        }
    }
    // The cliff: the fall from Clear into Chaos, drawn heavier with a fold
    // at its foot.
    let cliff = st.cliff.unwrap_or(Tone::Crit);
    if st.cliff_width > 0.0 {
        let foot = pos2(mid.x, h);
        for path in [
            down.clone(),
            kit::quad(
                pos2(foot.x + 26.0, h - 30.0),
                pos2(foot.x + 4.0, h - 26.0),
                pos2(foot.x, h - 2.0),
                12,
            ),
        ] {
            placed.shapes.push(
                PlacedShape::new(ShapeKind::Polyline(path))
                    .stroke(cliff, st.cliff_width)
                    .back(),
            );
        }
    }
    // Titles, descriptions and items, along each domain's outer side; their
    // boxes are kept for the movements' labels to avoid.
    let mut taken: Vec<Rect> = Vec::new();
    for d in 0..4 {
        let on_left = d % 2 == 0;
        let top = if d < 2 { 0.0 } else { mid.y };
        let edge = if on_left { inset } else { w - inset };
        let put = |text: String, y: f32, size: f32, strong: bool| match (on_left, strong) {
            (true, true) => kit::left_bold(text, edge, y, size, measure),
            (true, false) => left_text(text, edge, y, size, measure),
            (false, true) => kit::right_bold(text, edge, y, size, measure),
            (false, false) => right_text(text, edge, y, size, measure),
        };
        // On an author's ground, text that reads on it.
        let on_ground = match st.grounds[d] {
            Some(Tone::Rgb(r, g, b, _)) => Some(super::paint::readable_on([r, g, b])),
            _ => None,
        };
        let mut y = top + 20.0 + line_h * ds / 2.0;
        let title = put(TITLES[d].to_owned(), y, ds, true)
            .color(st.label.or(on_ground).unwrap_or(Tone::Series(HUES[d])));
        taken.push(kit::text_rect(&title, measure));
        placed.texts.push(title);
        y += line_h * ds / 2.0 + 4.0;
        if c.descriptions {
            for text in [STEPS[d], PRACTICE[d]] {
                y += line_h * 0.82 / 2.0;
                let t = put(text.to_owned(), y, 0.82, false)
                    .italic()
                    .color(st.text.or(on_ground).unwrap_or(Tone::Muted));
                taken.push(kit::text_rect(&t, measure));
                placed.texts.push(t);
                y += line_h * 0.82 / 2.0 + 3.0;
            }
        }
        y += 10.0;
        for item in &items[d] {
            let s = kit::measured(item, is, measure);
            let bw = s.x + 16.0;
            let bh = s.y + 10.0;
            let x0 = if on_left { edge } else { edge - bw };
            let r = Rect::from_min_size(pos2(x0, y), Vec2::new(bw, bh));
            placed.shapes.push(
                PlacedShape::new(ShapeKind::Rect {
                    rect: r,
                    radius: bh.min(22.0) / 2.0,
                })
                .fill(Tone::Paper)
                .stroke(Tone::Series(HUES[d]), 1.0),
            );
            taken.push(r);
            placed.texts.push(
                PlacedText::new(item.clone(), r.center())
                    .size(is)
                    .color(ink),
            );
            y += bh + 6.0;
        }
    }
    // Confusion in the middle: its title and up to three items.
    let shown: Vec<String> = c.items[4]
        .iter()
        .take(3)
        .map(|i| kit::elide(i, 150.0, 0.85, measure))
        .chain((c.items[4].len() > 3).then(|| format!("+{} more", c.items[4].len() - 3)))
        .collect();
    let inner_w = shown
        .iter()
        .map(|s| kit::measured(s, 0.85, measure).x)
        .fold(kit::measured_bold("Confusion", 1.0, measure).x, f32::max);
    let rx = (inner_w / 2.0 + 30.0).clamp(70.0, 120.0);
    let ry = ((1 + shown.len()) as f32 * line_h * 0.9 / 2.0 + 18.0).clamp(36.0, 70.0);
    placed.shapes.push(
        PlacedShape::new(ShapeKind::Polygon(kit::ellipse_points(mid, rx, ry)))
            .fill(st.grounds[4].unwrap_or(Tone::Group))
            .stroke(boundary, st.boundary_width.max(0.6)),
    );
    taken.push(Rect::from_center_size(mid, Vec2::new(rx * 1.7, ry * 1.7)));
    let rows = 1 + shown.len();
    let mut y = mid.y - rows as f32 * line_h * 0.9 / 2.0 + line_h * 0.45;
    // The author's text colours there only on the author's ground.
    let (confusion_label, confusion_ink) = match st.grounds[4] {
        Some(Tone::Rgb(r, g, b, _)) => {
            let on = super::paint::readable_on([r, g, b]);
            (st.label.unwrap_or(on), st.text.unwrap_or(on))
        }
        _ => (Tone::Muted, Tone::Ink),
    };
    placed.texts.push(
        PlacedText::new("Confusion", pos2(mid.x, y))
            .strong()
            .color(confusion_label),
    );
    for (k, s) in shown.into_iter().enumerate() {
        y += line_h * 0.9;
        let more = k == 3;
        let mut t = PlacedText::new(s, pos2(mid.x, y))
            .size(0.85)
            .color(confusion_ink);
        if more {
            t = t.italic().color(Tone::Muted);
        }
        placed.texts.push(t);
    }
    // Movements: each on a ring of its own round Confusion (rings never
    // meet), from its domain's side of the middle to the other's; a move
    // between opposite domains goes clockwise round. Moves into or out of
    // Confusion are short curves from its edge.
    let angle = |d: usize| -> f32 {
        use std::f32::consts::PI;
        match d {
            0 => -0.75 * PI,
            1 => -0.25 * PI,
            3 => 0.25 * PI,
            _ => 0.75 * PI,
        }
    };
    // Rings: moves between neighbours inside, the longer moves between
    // opposite domains outside them.
    let opposite = |a: usize, b: usize| matches!((a.min(b), a.max(b)), (0, 3) | (1, 2));
    let mut ring_of = vec![0usize; c.moves.len()];
    let mut next = 0usize;
    for long in [false, true] {
        for (k, (a, b, _)) in c.moves.iter().enumerate() {
            if *a < 4 && *b < 4 && opposite(*a, *b) == long {
                ring_of[k] = next;
                next += 1;
            }
        }
    }
    let mut arcs: Vec<Arc> = Vec::new();
    for (k, (from, to, label)) in c.moves.iter().enumerate() {
        if *from < 4 && *to < 4 {
            let ring = ring_of[k];
            let (rx_k, ry_k) = (
                rx + 26.0 + 16.0 * ring as f32,
                ry + 26.0 + 16.0 * ring as f32,
            );
            let a0 = angle(*from);
            let mut a1 = angle(*to);
            if opposite(*from, *to) {
                // Clockwise on screen: increasing angle.
                while a1 <= a0 {
                    a1 += std::f32::consts::TAU;
                }
            } else {
                // The short way.
                let mut d = a1 - a0;
                while d > std::f32::consts::PI {
                    d -= std::f32::consts::TAU;
                }
                while d < -std::f32::consts::PI {
                    d += std::f32::consts::TAU;
                }
                a1 = a0 + d;
            }
            // Start and end inside the two domains, short of their middles.
            let inset_angle = 0.26 * (a1 - a0).signum();
            let (b0, b1) = (a0 + inset_angle, a1 - inset_angle);
            let steps = 40;
            let path = (0..=steps)
                .map(|i| {
                    let t = b0 + (b1 - b0) * i as f32 / steps as f32;
                    pos2(mid.x + rx_k * t.cos(), mid.y + ry_k * t.sin())
                })
                .collect();
            arcs.push(Arc {
                path,
                label: label.clone(),
            });
        } else {
            // To or from Confusion: from its edge towards the domain.
            let d = if *from < 4 { *from } else { *to };
            let t = angle(d);
            let edge = pos2(mid.x + rx * t.cos(), mid.y + ry * t.sin());
            let far = pos2(mid.x + (rx + 56.0) * t.cos(), mid.y + (ry + 56.0) * t.sin());
            let side = Vec2::new(-t.sin(), t.cos()) * 14.0;
            let ctrl = pos2((edge.x + far.x) / 2.0, (edge.y + far.y) / 2.0) + side;
            let path = if *from == 4 {
                kit::quad(edge, ctrl, far, 16)
            } else {
                kit::quad(far, ctrl, edge, 16)
            };
            arcs.push(Arc {
                path,
                label: label.clone(),
            });
        }
    }
    let arrow = st.arrow.unwrap_or(Tone::Accent);
    for arc in &arcs {
        let index = placed.lines.len();
        placed
            .lines
            .push(PlacedLine::new(arc.path.clone()).arrow().color(arrow));
        if (st.arrow_width - 1.3).abs() > 0.01 {
            placed.line_styles.push((
                index,
                LineStyle {
                    width: Some(st.arrow_width),
                    ..LineStyle::default()
                },
            ));
        }
    }
    // Labels: along their arc where nothing else is (other labels, items,
    // titles, Confusion), nearest the middle first, then just off it.
    for arc in arcs.iter().filter(|a| !a.label.is_empty()) {
        let text = kit::elide(&arc.label, 170.0, 0.85, &bold);
        let s = kit::measured_bold(&text, 0.85, measure) + Vec2::new(8.0, 3.0);
        let n = arc.path.len() - 1;
        let mut best: Option<(f32, Pos2)> = None;
        for (k, t) in [0.5f32, 0.42, 0.58, 0.34, 0.66, 0.26, 0.74, 0.18, 0.82]
            .iter()
            .enumerate()
        {
            let i = ((n as f32 * t).round() as usize).min(n);
            let p = arc.path[i];
            let tangent = arc.path[(i + 1).min(n)] - arc.path[i.saturating_sub(1)];
            let normal = Vec2::new(-tangent.y, tangent.x).normalized();
            for (j, off) in [0.0f32, 1.0, -1.0].iter().enumerate() {
                let center = p + normal * *off * (s.y / 2.0 + 6.0);
                let r = Rect::from_center_size(center, s).expand(2.0);
                let clash = taken.iter().filter(|o| o.intersects(r)).count() as f32;
                let outside = !Rect::from_min_size(Pos2::ZERO, Vec2::new(w, h)).contains_rect(r);
                let bad =
                    clash * 100.0 + if outside { 50.0 } else { 0.0 } + k as f32 + j as f32 * 3.0;
                if best.is_none_or(|(b, _)| bad < b) {
                    best = Some((bad, center));
                }
            }
        }
        let Some((_, center)) = best else { continue };
        let t = PlacedText::new(text, center)
            .size(0.85)
            .strong()
            .color(arrow)
            .ground();
        taken.push(kit::text_rect(&t, measure).expand(1.0));
        placed.texts.push(t);
    }
    kit::finish(&mut placed, measure, 14.0);
    kit::add_title(&mut placed, c.title.as_deref(), 1.25, Tone::Ink, measure);
    placed
}
