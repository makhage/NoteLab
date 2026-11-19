//! Venn diagrams (mm-charts slice, `venn-beta`): up to eight sets as
//! circles (`set A["Label"]:20`), overlaps named and sized with
//! `union A,B["Label"]:3` (two sets or more), `text` lines listed under the
//! set or union above them, and `style` with `fill`, `color`, `stroke`,
//! `stroke-width` and `fill-opacity`. Circle areas follow the sizes and
//! each pair's overlap follows its union's size (a bounded fit of the
//! pairwise distances); with three sets the triple overlap's size is fitted
//! too (its area worked out exactly). Circles are see-through, so overlaps
//! blend their sets' colours; labels go where their region is roomiest.
//! Settings: `venn.width`, `height`, `padding` and `useDebugLayout`.
use super::charts_kit::{self as kit, number, split_list};
use super::egui::{pos2, Pos2};
use super::{
    clean_label, fail, parse_alpha, parse_color, quote, ParseError, Placed, PlacedShape,
    PlacedText, ShapeKind, Tone, Vec2, MAX_ITEMS,
};

pub(crate) const MAX_SETS: usize = 8;

#[derive(Clone, Debug, PartialEq, Default)]
pub(crate) struct VStyle {
    pub fill: Option<[u8; 3]>,
    pub color: Option<[u8; 3]>,
    pub stroke: Option<[u8; 3]>,
    pub stroke_width: Option<f32>,
    pub fill_opacity: Option<f32>,
}
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct VText {
    pub id: String,
    pub label: String,
    pub color: Option<[u8; 3]>,
}
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct VRegion {
    /// Set indices: one for a set, two or more for a union.
    pub sets: Vec<usize>,
    pub id: String,
    pub label: String,
    pub size: Option<f64>,
    pub texts: Vec<VText>,
    pub style: VStyle,
}
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Venn {
    pub title: Option<String>,
    /// The sets first (`sets` holds just their own index), then unions.
    pub regions: Vec<VRegion>,
    pub set_count: usize,
    pub style: VennStyle,
}
/// The Venn's settings, in Mermaid's pixels, and its theme's colours.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct VennStyle {
    pub width: f32,
    pub height: f32,
    pub padding: f32,
    /// `useDebugLayout`: centres and radii drawn.
    pub debug: bool,
    pub series: [[u8; 3]; 8],
}

/// `Id`, `"Quoted id"`, `Id["Label"]`, each optionally followed by `:N`.
fn head(text: &str) -> Result<(String, String, Option<f64>), String> {
    let t = text.trim();
    // The size: `:N` after the id or the label, outside quotes and brackets.
    let (mut depth, mut quote_on, mut colon) = (0i32, false, None);
    for (i, c) in t.char_indices() {
        match c {
            '"' => quote_on = !quote_on,
            '[' if !quote_on => depth += 1,
            ']' if !quote_on => depth -= 1,
            ':' if !quote_on && depth == 0 => colon = Some(i),
            _ => {}
        }
    }
    let (main, size) = match colon {
        Some(i) => {
            let v = t[i + 1..].trim();
            let n = number(v).ok_or_else(|| format!("`{}` is not a size", quote(v)))?;
            if n < 0.0 {
                return Err("a size cannot be negative".into());
            }
            (&t[..i], Some(n))
        }
        None => (t, None),
    };
    let (id, label) = kit::id_label(main)?;
    if id.trim().is_empty() {
        return Err("a name is missing".into());
    }
    Ok((id.trim().to_owned(), label, size))
}

fn style_of(text: &str) -> VStyle {
    let mut s = VStyle::default();
    for part in text.split(',') {
        let Some((k, v)) = part.split_once(':') else {
            continue;
        };
        let v = v.trim().trim_end_matches(';');
        match k.trim() {
            "fill" => {
                s.fill = parse_color(v);
                if let Some(a) = parse_alpha(v) {
                    s.fill_opacity = Some(a);
                }
            }
            "color" => s.color = parse_color(v),
            "stroke" => s.stroke = parse_color(v),
            "stroke-width" => {
                s.stroke_width =
                    number(v.trim_end_matches("px")).map(|w| (w as f32).clamp(0.0, 8.0))
            }
            "fill-opacity" => s.fill_opacity = number(v).map(|o| (o as f32).clamp(0.0, 1.0)),
            _ => {}
        }
    }
    s
}
fn over(base: &mut VStyle, top: VStyle) {
    base.fill = top.fill.or(base.fill);
    base.color = top.color.or(base.color);
    base.stroke = top.stroke.or(base.stroke);
    base.stroke_width = top.stroke_width.or(base.stroke_width);
    base.fill_opacity = top.fill_opacity.or(base.fill_opacity);
}

pub(crate) fn parse(lines: &[(usize, &str)]) -> Result<Venn, ParseError> {
    let cfg = kit::config();
    let n = |k: &str| kit::num(&cfg, &[&format!("venn.{k}")]);
    let mut v = Venn {
        title: None,
        regions: Vec::new(),
        set_count: 0,
        style: VennStyle {
            width: n("width").map_or(800.0, |w| w.clamp(100.0, 4000.0)),
            height: n("height").map_or(450.0, |h| h.clamp(80.0, 4000.0)),
            padding: n("padding").map_or(8.0, |p| p.clamp(0.0, 200.0)),
            debug: kit::flag(&cfg, &["venn.useDebugLayout"]).unwrap_or(false),
            series: kit::series_light(&cfg, "venn-beta"),
        },
    };
    let err = |no: usize| move |message: String| ParseError { line: no, message };
    let mut texts = 0usize;
    for &(no, line) in lines {
        let t = line.trim();
        if t.is_empty() || t.starts_with("%%") {
            continue;
        }
        let word = t.split_whitespace().next().unwrap_or("");
        let rest = t[word.len()..].trim();
        match word {
            "title" => v.title = Some(clean_label(rest)).filter(|s| !s.is_empty()),
            "set" => {
                if v.regions.len() > v.set_count {
                    return fail(no, "declare every `set` before the first `union`");
                }
                let (id, label, size) = head(rest).map_err(err(no))?;
                if v.regions.iter().any(|r| r.id == id) {
                    return fail(no, format!("the set `{}` is declared twice", quote(&id)));
                }
                if v.set_count >= MAX_SETS {
                    return fail(no, format!("Note Lab draws at most {MAX_SETS} sets"));
                }
                v.regions.push(VRegion {
                    sets: vec![v.set_count],
                    id,
                    label,
                    size,
                    texts: Vec::new(),
                    style: VStyle::default(),
                });
                v.set_count += 1;
            }
            "union" => {
                let mut parts = split_list(rest, ',');
                let last = parts.pop().unwrap_or("");
                let (last_id, label, size) = head(last).map_err(err(no))?;
                let mut sets = Vec::new();
                for id in parts
                    .iter()
                    .map(|p| p.trim().trim_matches('"').to_owned())
                    .chain(std::iter::once(last_id))
                {
                    let Some(k) = v.regions[..v.set_count].iter().position(|r| r.id == id) else {
                        return fail(
                            no,
                            format!("`{}` is not a set; declare it with `set` first", quote(&id)),
                        );
                    };
                    if !sets.contains(&k) {
                        sets.push(k);
                    }
                }
                if sets.len() < 2 {
                    return fail(no, "a union needs two sets or more, like `union A,B`");
                }
                sets.sort_unstable();
                let explicit = last.contains('[');
                let id = sets
                    .iter()
                    .map(|&k| v.regions[k].id.clone())
                    .collect::<Vec<_>>()
                    .join(",");
                let label = if explicit { label } else { String::new() };
                if let Some(r) = v.regions.iter_mut().find(|r| r.sets == sets) {
                    r.label = label;
                    r.size = size.or(r.size);
                } else if v.regions.len() < 256 {
                    v.regions.push(VRegion {
                        sets,
                        id,
                        label,
                        size,
                        texts: Vec::new(),
                        style: VStyle::default(),
                    });
                }
            }
            "text" => {
                let Some(r) = v.regions.last_mut() else {
                    return fail(no, "a `text` line belongs under a `set` or `union`");
                };
                let (id, label, _) = head(rest).map_err(err(no))?;
                if texts < MAX_ITEMS && r.texts.len() < 24 {
                    texts += 1;
                    r.texts.push(VText {
                        id,
                        label,
                        color: None,
                    });
                }
            }
            "style" => {
                let (targets, props) = rest.split_once(char::is_whitespace).unwrap_or((rest, ""));
                let style = style_of(props);
                let ids: Vec<String> = split_list(targets, ',')
                    .iter()
                    .map(|s| s.trim().trim_matches('"').to_owned())
                    .collect();
                let sets: Option<Vec<usize>> = ids
                    .iter()
                    .map(|id| v.regions[..v.set_count].iter().position(|r| &r.id == id))
                    .collect();
                if let Some(mut sets) = sets {
                    sets.sort_unstable();
                    sets.dedup();
                    match v.regions.iter_mut().find(|r| r.sets == sets) {
                        Some(r) => over(&mut r.style, style),
                        // `style A,B …` for a pair with no union: each set.
                        None => {
                            for k in sets {
                                over(&mut v.regions[k].style, style.clone());
                            }
                        }
                    }
                    continue;
                }
                let mut found = false;
                for r in &mut v.regions {
                    for x in &mut r.texts {
                        if ids.contains(&x.id) {
                            x.color = style.color.or(x.color);
                            found = true;
                        }
                    }
                }
                if !found {
                    return fail(
                        no,
                        format!("`{}` is not a set, a union or a text", quote(targets)),
                    );
                }
            }
            _ => {
                return fail(
                    no,
                    format!(
                        "`{}` is not a Venn statement (set, union, text, style, title)",
                        quote(t)
                    ),
                )
            }
        }
    }
    Ok(v)
}

/// The overlap area of two circles `d` apart.
fn lens(r1: f64, r2: f64, d: f64) -> f64 {
    if d >= r1 + r2 {
        return 0.0;
    }
    if d <= (r1 - r2).abs() {
        let r = r1.min(r2);
        return std::f64::consts::PI * r * r;
    }
    let a = ((d * d + r1 * r1 - r2 * r2) / (2.0 * d * r1))
        .clamp(-1.0, 1.0)
        .acos();
    let b = ((d * d + r2 * r2 - r1 * r1) / (2.0 * d * r2))
        .clamp(-1.0, 1.0)
        .acos();
    r1 * r1 * (a - a.sin() * a.cos()) + r2 * r2 * (b - b.sin() * b.cos())
}
/// The distance at which two circles overlap by `area`.
fn distance_for(r1: f64, r2: f64, area: f64) -> f64 {
    let (mut lo, mut hi) = ((r1 - r2).abs(), r1 + r2);
    for _ in 0..48 {
        let mid = (lo + hi) / 2.0;
        if lens(r1, r2, mid) > area {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    (lo + hi) / 2.0
}

/// Where two circles (x, y, r) cross.
fn crossings(a: (f64, f64, f64), b: (f64, f64, f64)) -> Vec<(f64, f64)> {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let d = (dx * dx + dy * dy).sqrt();
    if d < 1e-12 || d > a.2 + b.2 || d < (a.2 - b.2).abs() {
        return Vec::new();
    }
    let along = (a.2 * a.2 - b.2 * b.2 + d * d) / (2.0 * d);
    let h = (a.2 * a.2 - along * along).max(0.0).sqrt();
    let (mx, my) = (a.0 + dx * along / d, a.1 + dy * along / d);
    vec![
        (mx + h * dy / d, my - h * dx / d),
        (mx - h * dy / d, my + h * dx / d),
    ]
}

/// The area inside all three circles (x, y, r), exactly: the polygon of
/// the region's corners plus the circular segment of each arc between
/// them (the region is convex, and its arcs all run the same way round).
pub(crate) fn triple_area(c: &[(f64, f64, f64); 3]) -> f64 {
    use std::f64::consts::{PI, TAU};
    let scale = c.iter().map(|x| x.2).fold(0.0, f64::max).max(1e-12);
    let inside = |p: (f64, f64), k: usize| {
        let (x, y, r) = c[k];
        ((p.0 - x).powi(2) + (p.1 - y).powi(2)).sqrt() <= r + 1e-9 * scale
    };
    let mut corners: Vec<((f64, f64), [usize; 2])> = Vec::new();
    for (i, j, k) in [(0, 1, 2), (0, 2, 1), (1, 2, 0)] {
        for p in crossings(c[i], c[j]) {
            if inside(p, k) {
                corners.push((p, [i, j]));
            }
        }
    }
    if corners.len() < 2 {
        // No corners: the smallest circle lying inside both others, if any.
        return (0..3)
            .filter(|&k| {
                (0..3).filter(|&o| o != k).all(|o| {
                    let d = ((c[k].0 - c[o].0).powi(2) + (c[k].1 - c[o].1).powi(2)).sqrt();
                    d + c[k].2 <= c[o].2 + 1e-9 * scale
                })
            })
            .map(|k| PI * c[k].2 * c[k].2)
            .fold(0.0, |a, b| if a == 0.0 { b } else { a.min(b) });
    }
    if corners.len() == 2 && corners[0].1 == corners[1].1 {
        // A lens lying inside the third circle.
        let [i, j] = corners[0].1;
        let d = ((c[i].0 - c[j].0).powi(2) + (c[i].1 - c[j].1).powi(2)).sqrt();
        return lens(c[i].2, c[j].2, d);
    }
    let (sx, sy) = corners
        .iter()
        .fold((0.0, 0.0), |s, ((x, y), _)| (s.0 + x, s.1 + y));
    let (cx, cy) = (sx / corners.len() as f64, sy / corners.len() as f64);
    corners.sort_by(|a, b| {
        let ta = (a.0 .1 - cy).atan2(a.0 .0 - cx);
        let tb = (b.0 .1 - cy).atan2(b.0 .0 - cx);
        ta.total_cmp(&tb)
    });
    let m = corners.len();
    let mut area = 0.0;
    for q in 0..m {
        let (u, cu) = corners[q];
        let (v, cv) = corners[(q + 1) % m];
        area += (u.0 * v.1 - v.0 * u.1) / 2.0;
        // The arc's circle: one both corners lie on, whose arc between
        // them stays inside the other circles.
        for &k in cu.iter().filter(|k| cv.contains(k)) {
            let (x, y, r) = c[k];
            let a0 = (u.1 - y).atan2(u.0 - x);
            let a1 = (v.1 - y).atan2(v.0 - x);
            let theta = (a1 - a0).rem_euclid(TAU);
            let mid = a0 + theta / 2.0;
            let p = (x + r * mid.cos(), y + r * mid.sin());
            if (0..3).all(|o| o == k || inside(p, o)) {
                area += r * r / 2.0 * (theta - theta.sin());
                break;
            }
        }
    }
    area.max(0.0)
}

/// Circle centres and radii, in abstract units.
fn circles(v: &Venn) -> Vec<(Pos2, f32)> {
    let n = v.set_count;
    let given: Vec<f64> = v.regions[..n].iter().filter_map(|r| r.size).collect();
    let fallback = if given.is_empty() {
        10.0
    } else {
        given.iter().sum::<f64>() / given.len() as f64
    };
    let sizes: Vec<f64> = v.regions[..n]
        .iter()
        .map(|r| r.size.unwrap_or(fallback).max(fallback * 0.02).max(1e-6))
        .collect();
    let radii: Vec<f64> = sizes
        .iter()
        .map(|s| (s / std::f64::consts::PI).sqrt())
        .collect();
    // Each pair's wanted distance: from its union's size, or a pleasant
    // overlap when only a larger union names both; apart otherwise.
    let mut target = vec![vec![(0.0f64, false); n]; n];
    for i in 0..n {
        for j in i + 1..n {
            let small = sizes[i].min(sizes[j]);
            let exact = v.regions[n..]
                .iter()
                .find(|r| r.sets == [i, j])
                .map(|r| r.size);
            let wider = v.regions[n..]
                .iter()
                .filter(|r| r.sets.contains(&i) && r.sets.contains(&j))
                .map(|r| r.size.unwrap_or(0.0))
                .fold(None, |m: Option<f64>, s| Some(m.map_or(s, |m| m.max(s))));
            let area = match (exact, wider) {
                (Some(Some(s)), w) => Some(s.max(w.unwrap_or(0.0))),
                (Some(None), w) | (None, w @ Some(_)) => {
                    Some((small * 0.24).max(w.unwrap_or(0.0) * 1.6))
                }
                (None, None) => None,
            };
            let t = match area {
                Some(a) if a > 0.0 => {
                    let a = a.min(small * 0.98);
                    (distance_for(radii[i], radii[j], a), true)
                }
                _ => (radii[i] + radii[j] + 0.15 * (radii[i] + radii[j]), false),
            };
            target[i][j] = t;
            target[j][i] = t;
        }
    }
    // Start on a ring (two on top and one under for three, as usual), then
    // a fixed number of gradient steps on the pairwise distances.
    let mean_r = radii.iter().sum::<f64>() / n.max(1) as f64;
    let ring = if n <= 1 { 0.0 } else { mean_r * 1.2 };
    let mut pos: Vec<(f64, f64)> = (0..n)
        .map(|i| {
            let a = if n == 2 {
                std::f64::consts::PI * i as f64
            } else {
                std::f64::consts::PI * (7.0 / 6.0) + std::f64::consts::TAU * i as f64 / n as f64
            };
            (ring * a.cos(), ring * a.sin())
        })
        .collect();
    let step0 = 0.25;
    for it in 0..600 {
        let step = step0 * (1.0 - it as f64 / 700.0);
        let mut grad = vec![(0.0f64, 0.0f64); n];
        for i in 0..n {
            for j in i + 1..n {
                let (dx, dy) = (pos[j].0 - pos[i].0, pos[j].1 - pos[i].1);
                let d = (dx * dx + dy * dy).sqrt().max(1e-6);
                let (t, overlap) = target[i][j];
                let e = d - t;
                if !overlap && e >= 0.0 {
                    continue;
                }
                let (ux, uy) = (dx / d, dy / d);
                grad[i].0 += e * ux;
                grad[i].1 += e * uy;
                grad[j].0 -= e * ux;
                grad[j].1 -= e * uy;
            }
        }
        for i in 0..n {
            pos[i].0 += step * grad[i].0;
            pos[i].1 += step * grad[i].1;
        }
    }
    // Two sets side by side; the rest as fitted.
    if n == 2 {
        let d = ((pos[1].0 - pos[0].0).powi(2) + (pos[1].1 - pos[0].1).powi(2)).sqrt();
        pos = vec![(0.0, 0.0), (d, 0.0)];
    }
    // Three sets: every pair's overlap and the triple overlap fitted
    // together (a bounded pattern search over the three free coordinates,
    // each area exact).
    if n == 3 {
        let triple = v.regions[n..]
            .iter()
            .find(|r| r.sets == [0, 1, 2])
            .and_then(|r| r.size)
            .map(|t| t.min(sizes.iter().copied().fold(f64::INFINITY, f64::min) * 0.98));
        pos = fit_three(&pos, &radii, &target, &sizes, triple);
    }
    pos.iter()
        .zip(&radii)
        .map(|(p, r)| (pos2(p.0 as f32, p.1 as f32), *r as f32))
        .collect()
}

/// The three-set fit: from the pairwise layout, coordinates (0, 0),
/// (a, 0) and (b, c) moved until the pairs' overlaps (and the triple
/// overlap, when it is sized) have their areas. Pairs meant to stay apart
/// are pushed apart. Bounded: at most 2,400 tries, each worked out exactly.
fn fit_three(
    start: &[(f64, f64)],
    radii: &[f64],
    target: &[Vec<(f64, bool)>],
    sizes: &[f64],
    triple: Option<f64>,
) -> Vec<(f64, f64)> {
    let unit = sizes
        .iter()
        .copied()
        .fold(f64::INFINITY, f64::min)
        .max(1e-9);
    let wanted: Vec<(usize, usize, Option<f64>)> = [(0, 1), (0, 2), (1, 2)]
        .iter()
        .map(|&(i, j)| {
            let (t, overlap) = target[i][j];
            (i, j, overlap.then(|| lens(radii[i], radii[j], t)))
        })
        .collect();
    let at = |x: &[f64; 3]| [(0.0, 0.0), (x[0], 0.0), (x[1], x[2])];
    let loss = |x: &[f64; 3]| -> f64 {
        let p = at(x);
        let mut e = 0.0;
        for &(i, j, want) in &wanted {
            let d = ((p[i].0 - p[j].0).powi(2) + (p[i].1 - p[j].1).powi(2)).sqrt();
            let got = lens(radii[i], radii[j], d);
            e += match want {
                Some(a) => ((got - a) / unit).powi(2),
                None => (got / unit).powi(2) * 4.0,
            };
        }
        if let Some(t) = triple {
            let c = [
                (p[0].0, p[0].1, radii[0]),
                (p[1].0, p[1].1, radii[1]),
                (p[2].0, p[2].1, radii[2]),
            ];
            e += ((triple_area(&c) - t) / unit).powi(2);
        }
        e
    };
    // The start, turned so set 0 is at the origin and set 1 on the x axis,
    // with set 2 under them as usual.
    let (dx, dy) = (start[1].0 - start[0].0, start[1].1 - start[0].1);
    let a = (dx * dx + dy * dy).sqrt().max(1e-6);
    let (cos, sin) = (dx / a, dy / a);
    let (qx, qy) = (start[2].0 - start[0].0, start[2].1 - start[0].1);
    let mut x = [a, qx * cos + qy * sin, (-qx * sin + qy * cos).abs()];
    let mut best = loss(&x);
    let mean_r = radii.iter().sum::<f64>() / 3.0;
    let mut step = mean_r * 0.25;
    let mut evals = 0;
    while step > mean_r * 1e-5 && evals < 2400 {
        let mut moved = false;
        for k in 0..3 {
            for sign in [1.0, -1.0] {
                let mut y = x;
                y[k] += sign * step;
                if k == 0 && y[0] <= 1e-6 {
                    continue;
                }
                evals += 1;
                let e = loss(&y);
                if e < best {
                    best = e;
                    x = y;
                    moved = true;
                }
            }
        }
        if !moved {
            step *= 0.5;
        }
    }
    at(&x).to_vec()
}

pub(crate) fn layout(v: &Venn, measure: &dyn Fn(&str) -> Vec2) -> Placed {
    let mut placed = Placed::default();
    let n = v.set_count;
    if n == 0 {
        kit::finish(&mut placed, measure, 12.0);
        return placed;
    }
    let raw = circles(v);
    let st = &v.style;
    // Scale: the circles fill Mermaid's canvas (`width` by `height`) as it
    // shows here (800 by 450 shows as 576 by 360).
    let (mut lo, mut hi) = (pos2(f32::MAX, f32::MAX), pos2(f32::MIN, f32::MIN));
    for &(c, r) in &raw {
        lo = lo.min(c - Vec2::splat(r));
        hi = hi.max(c + Vec2::splat(r));
    }
    let span = (hi - lo).max(Vec2::splat(1e-6));
    let k = (st.width * 0.72 / span.x).min(st.height * 0.8 / span.y);
    let circles: Vec<(Pos2, f32)> = raw
        .iter()
        .map(|(p, r)| (pos2(p.x * k, p.y * k), (r * k).max(28.0)))
        .collect();
    let tone = |i: usize| (i % 8) as u8;
    // See-through grounds, so every overlap blends its sets' colours (an
    // author's fill at its own opacity), then the outlines over them all.
    let outlines: Vec<Vec<Pos2>> = circles
        .iter()
        .map(|&(c, r)| kit::ellipse_points(c, r, r))
        .collect();
    let alpha = |a: f32| (a.clamp(0.0, 1.0) * 255.0).round() as u8;
    for (i, outline) in outlines.iter().enumerate() {
        let rs = &v.regions[i].style;
        let fill = match rs.fill {
            Some([a, b, c]) => Tone::Rgb(a, b, c, alpha(rs.fill_opacity.unwrap_or(0.35))),
            None => {
                let [a, b, c] = st.series[i % 8];
                Tone::Rgb(a, b, c, alpha(rs.fill_opacity.unwrap_or(0.28)))
            }
        };
        placed.shapes.push(
            PlacedShape::new(ShapeKind::Polygon(outline.clone()))
                .fill(fill)
                .back(),
        );
    }
    for (i, outline) in outlines.iter().enumerate() {
        let rs = &v.regions[i].style;
        let stroke = match (rs.stroke, rs.fill) {
            (Some([a, b, cc]), _) | (None, Some([a, b, cc])) => Tone::Rgb(a, b, cc, 255),
            (None, None) => Tone::Series(tone(i)),
        };
        let width = rs.stroke_width.unwrap_or(1.8);
        if width > 0.0 {
            placed
                .shapes
                .push(PlacedShape::new(ShapeKind::Polygon(outline.clone())).stroke(stroke, width));
        }
    }
    // `useDebugLayout`: each centre and radius.
    if st.debug {
        for &(c, r) in &circles {
            for (a, b) in [
                (c - Vec2::new(5.0, 0.0), c + Vec2::new(5.0, 0.0)),
                (c - Vec2::new(0.0, 5.0), c + Vec2::new(0.0, 5.0)),
            ] {
                placed.shapes.push(
                    PlacedShape::new(ShapeKind::Polyline(vec![a, b])).stroke(Tone::Muted, 1.2),
                );
            }
            placed.shapes.push(
                PlacedShape::new(ShapeKind::Polyline(vec![c, c + Vec2::new(r, 0.0)]))
                    .stroke(Tone::Muted, 1.0)
                    .dashed(),
            );
        }
    }
    // Labels: the roomiest point of each region (inside its sets, outside
    // the others), searched on a fixed grid.
    let (mut lo, mut hi) = (pos2(f32::MAX, f32::MAX), pos2(f32::MIN, f32::MIN));
    for &(c, r) in &circles {
        lo = lo.min(c - Vec2::splat(r));
        hi = hi.max(c + Vec2::splat(r));
    }
    let margin = |p: Pos2, sets: &[usize]| -> f32 {
        let mut m = f32::MAX;
        for (i, &(c, r)) in circles.iter().enumerate() {
            let d = (p - c).length();
            m = m.min(if sets.contains(&i) { r - d } else { d - r });
        }
        m
    };
    let line_h = measure("Ag").y;
    const GRID: usize = 56;
    for region in &v.regions {
        let mut best = (circles[region.sets[0]].0, f32::MIN);
        for gy in 0..=GRID {
            for gx in 0..=GRID {
                let p = pos2(
                    lo.x + (hi.x - lo.x) * gx as f32 / GRID as f32,
                    lo.y + (hi.y - lo.y) * gy as f32 / GRID as f32,
                );
                let m = margin(p, &region.sets);
                if m > best.1 + 0.01 {
                    best = (p, m);
                }
            }
        }
        let single = region.sets.len() == 1;
        let ink = region
            .style
            .color
            .map_or(Tone::Ink, |[a, b, c]| Tone::Rgb(a, b, c, 255));
        // A region that does not exist in the drawing: its set's label
        // goes above the circle; a union's is dropped.
        let (at, room) = if best.1 >= 6.0 {
            (best.0, best.1)
        } else if single {
            let (c, r) = circles[region.sets[0]];
            (pos2(c.x, c.y - r - line_h), 200.0)
        } else {
            continue;
        };
        let width = (room * 2.0).clamp(60.0, 190.0);
        let label = if region.label.is_empty() {
            String::new()
        } else {
            kit::fit_lines(
                &region.label,
                width,
                2,
                if single { 1.1 } else { 1.0 },
                &kit::bolded(measure),
            )
        };
        let items: Vec<(String, Option<[u8; 3]>)> = region
            .texts
            .iter()
            .map(|t| (kit::elide(&t.label, width, 0.85, measure), t.color))
            .filter(|t| !t.0.is_empty())
            .collect();
        let label_h = label.lines().count() as f32 * line_h * if single { 1.1 } else { 1.0 };
        let total = label_h + items.len() as f32 * line_h * 0.95;
        let mut y = at.y - total / 2.0;
        if !label.is_empty() {
            let mut t = PlacedText::new(label, pos2(at.x, y + label_h / 2.0)).color(ink);
            if single {
                t = t.size(1.1).strong();
            } else {
                t = t.strong();
            }
            placed.texts.push(t);
            y += label_h;
        }
        for (text, color) in items {
            placed.texts.push(
                PlacedText::new(text, pos2(at.x, y + line_h * 0.475))
                    .size(0.85)
                    .color(color.map_or(Tone::Muted, |[a, b, c]| Tone::Rgb(a, b, c, 255))),
            );
            y += line_h * 0.95;
        }
    }
    kit::finish(&mut placed, measure, (v.style.padding * 2.0).max(4.0));
    kit::add_title(&mut placed, v.title.as_deref(), 1.25, Tone::Ink, measure);
    placed
}
