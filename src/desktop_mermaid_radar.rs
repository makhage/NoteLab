//! Radar charts (mm-charts slice, `radar-beta`): axes with labels, curves
//! with values (in axis order or `{ axis: value }`), `min`/`max`, the
//! `graticule` as circles or polygons with `ticks` rings, `showLegend`, and
//! series colours (the theme's, or `themeVariables.cScale0…`). With
//! circles the curves are drawn rounded (`curveTension`).
//!
//! Settings: `radar.width`, `height`, `marginTop`/`Right`/`Bottom`/`Left`,
//! `axisScaleFactor`, `axisLabelFactor` and `curveTension`; and
//! `themeVariables.radar.axisColor`, `axisStrokeWidth`, `axisLabelFontSize`,
//! `curveOpacity`, `curveStrokeWidth`, `graticuleColor`, `graticuleOpacity`,
//! `graticuleStrokeWidth`, `legendBoxSize` and `legendFontSize`, with the
//! title's `fontSize` and `titleColor`.
use super::charts_kit::{self as kit, id_label, left_text, number, split_list};
use super::egui::{pos2, Pos2, Rect};
use super::{
    fail, parse_color, quote, Align, ParseError, Placed, PlacedShape, PlacedText, ShapeKind, Tone,
    Vec2,
};
use std::f32::consts::{FRAC_PI_2, TAU};

const MAX_AXES: usize = 64;
const MAX_CURVES: usize = 32;

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct RadarCurve {
    pub id: String,
    pub label: String,
    /// One per axis.
    pub values: Vec<f64>,
}
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Radar {
    pub title: Option<String>,
    pub axes: Vec<(String, String)>,
    pub curves: Vec<RadarCurve>,
    pub min: f64,
    pub max: Option<f64>,
    pub polygon: bool,
    pub ticks: usize,
    pub legend: bool,
    /// Author colours per curve (`cScale0`, …).
    pub colors: Vec<Option<[u8; 3]>>,
    pub style: RadarStyle,
}

/// The radar's settings and theme variables, in Mermaid's units.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct RadarStyle {
    pub width: f32,
    pub height: f32,
    /// Top, right, bottom, left.
    pub margins: [f32; 4],
    pub axis_scale: f32,
    pub label_factor: f32,
    pub tension: f32,
    pub axis_color: Option<Tone>,
    pub axis_width: f32,
    /// Axis labels' size as a multiple of the diagram font.
    pub axis_label_size: f32,
    /// How opaque curve fills are (0 draws none).
    pub curve_opacity: f32,
    pub curve_width: f32,
    pub graticule: Option<Tone>,
    pub graticule_width: f32,
    pub legend_box: f32,
    pub legend_size: f32,
    pub title_size: f32,
    pub title_color: Option<Tone>,
    /// The theme's series colours on paper (the washes' hues).
    pub series: [[u8; 3]; 8],
}

impl RadarStyle {
    fn read(cfg: &super::config::Config) -> Self {
        let n = |k: &str| kit::num(cfg, &[&format!("radar.{k}")]);
        let v = |k: &str| kit::num(cfg, &[&format!("themeVariables.radar.{k}")]);
        let graticule = match (
            kit::color(cfg, &["themeVariables.radar.graticuleColor"]),
            v("graticuleOpacity"),
        ) {
            (Some(([r, g, b], a)), o) => Some(Tone::Rgb(
                r,
                g,
                b,
                (o.or(a).unwrap_or(0.5).clamp(0.0, 1.0) * 255.0) as u8,
            )),
            (None, Some(o)) => Some(Tone::Rgb(128, 136, 150, (o.clamp(0.0, 1.0) * 255.0) as u8)),
            (None, None) => None,
        };
        RadarStyle {
            width: n("width").map_or(600.0, |w| w.clamp(100.0, 4000.0)),
            height: n("height").map_or(600.0, |h| h.clamp(100.0, 4000.0)),
            margins: ["marginTop", "marginRight", "marginBottom", "marginLeft"]
                .map(|k| n(k).map_or(50.0, |m| m.clamp(0.0, 1000.0))),
            axis_scale: n("axisScaleFactor").map_or(1.0, |f| f.clamp(0.0, 4.0)),
            label_factor: n("axisLabelFactor").map_or(1.05, |f| f.clamp(0.0, 4.0)),
            tension: n("curveTension").map_or(0.17, |t| t.clamp(0.0, 1.0)),
            axis_color: kit::color_tone(cfg, &["themeVariables.radar.axisColor"]),
            axis_width: v("axisStrokeWidth").map_or(1.0, |w| w.clamp(0.0, 12.0)),
            axis_label_size: kit::font_size(
                cfg,
                &["themeVariables.radar.axisLabelFontSize"],
                12.0,
                1.0,
            )
            .unwrap_or(1.0),
            // fin2: the documented default is 0.7.
            curve_opacity: v("curveOpacity").map_or(0.7, |o| o.clamp(0.0, 1.0)),
            curve_width: v("curveStrokeWidth").map_or(2.0, |w| w.clamp(0.0, 12.0)),
            graticule,
            graticule_width: v("graticuleStrokeWidth").map_or(1.0, |w| w.clamp(0.0, 12.0)),
            legend_box: v("legendBoxSize").map_or(12.0, |b| (b * 1.2).clamp(4.0, 60.0)),
            legend_size: kit::font_size(cfg, &["themeVariables.radar.legendFontSize"], 14.0, 1.0)
                .unwrap_or(1.0),
            title_size: kit::font_size(cfg, &["themeVariables.fontSize"], 16.0, 1.25)
                .unwrap_or(1.25),
            title_color: kit::color_tone(cfg, &["themeVariables.titleColor"]),
            series: kit::series_light(cfg, "radar-beta"),
        }
    }
}

enum Values {
    List(Vec<f64>),
    Keyed(Vec<(String, f64)>),
}

pub(crate) fn parse(lines: &[(usize, &str)]) -> Result<Radar, ParseError> {
    let cfg = kit::config();
    let mut r = Radar {
        title: None,
        axes: Vec::new(),
        curves: Vec::new(),
        min: 0.0,
        max: None,
        polygon: false,
        ticks: 5,
        legend: true,
        colors: (0..MAX_CURVES)
            .map(|i| kit::text(&cfg, &[&format!("themeVariables.cScale{i}")]).and_then(parse_color))
            .collect(),
        style: RadarStyle::read(&cfg),
    };
    let mut pending: Vec<(usize, Values)> = Vec::new();
    let mut max_line = 0;
    for &(no, line) in lines {
        let t = line.trim();
        if t.is_empty() || t.starts_with("%%") {
            continue;
        }
        let word = t.split_whitespace().next().unwrap_or("");
        let rest = t[word.len()..].trim();
        match word {
            "title" => r.title = Some(super::clean_label(rest)).filter(|s| !s.is_empty()),
            "axis" => {
                for item in split_list(rest, ',') {
                    if item.trim().is_empty() {
                        return fail(no, "an axis needs a name, like `axis speed[\"Speed\"]`");
                    }
                    let (id, label) =
                        id_label(item).map_err(|message| ParseError { line: no, message })?;
                    if r.axes.len() < MAX_AXES {
                        r.axes.push((id, label));
                    }
                }
            }
            "curve" => {
                for item in split_list(rest, ',') {
                    let item = item.trim();
                    let Some(open) = item.find('{') else {
                        return fail(
                            no,
                            format!(
                                "`{}` needs its values in braces, like `a{{1, 2, 3}}`",
                                quote(item)
                            ),
                        );
                    };
                    let Some(close) = item.rfind('}').filter(|&c| c > open) else {
                        return fail(no, "the curve's `{` is never closed with `}`");
                    };
                    let (id, label) = id_label(&item[..open])
                        .map_err(|message| ParseError { line: no, message })?;
                    if id.is_empty() {
                        return fail(no, "a curve needs a name before its values");
                    }
                    let mut list = Vec::new();
                    let mut keyed = Vec::new();
                    for part in item[open + 1..close].split(',') {
                        let part = part.trim();
                        if part.is_empty() {
                            continue;
                        }
                        let (key, value) = match part.split_once(':') {
                            Some((k, v)) => (Some(k.trim()), v),
                            None => (None, part),
                        };
                        let Some(v) = number(value) else {
                            return fail(no, format!("`{}` is not a number", quote(value)));
                        };
                        match key {
                            Some(k) => keyed.push((k.to_owned(), v)),
                            None => list.push(v),
                        }
                    }
                    if !list.is_empty() && !keyed.is_empty() {
                        return fail(
                            no,
                            "a curve's values are either all in axis order or all `axis: value`",
                        );
                    }
                    if r.curves.len() < MAX_CURVES {
                        r.curves.push(RadarCurve {
                            id,
                            label,
                            values: Vec::new(),
                        });
                        pending.push((
                            no,
                            if keyed.is_empty() {
                                Values::List(list)
                            } else {
                                Values::Keyed(keyed)
                            },
                        ));
                    }
                }
            }
            "max" | "min" => {
                let Some(v) = number(rest) else {
                    return fail(no, format!("`{}` is not a number", quote(rest)));
                };
                if word == "max" {
                    r.max = Some(v);
                    max_line = no;
                } else {
                    r.min = v;
                }
            }
            "ticks" => {
                let Some(v) = number(rest).filter(|v| *v >= 1.0) else {
                    return fail(no, "`ticks` takes a whole number of rings, like `ticks 5`");
                };
                r.ticks = (v as usize).clamp(1, 20);
            }
            "graticule" => {
                r.polygon = match rest {
                    "polygon" => true,
                    "circle" => false,
                    other => {
                        return fail(
                            no,
                            format!("`{}` is not `circle` or `polygon`", quote(other)),
                        )
                    }
                }
            }
            "showLegend" => {
                r.legend = match rest {
                    "true" | "" => true,
                    "false" => false,
                    other => return fail(no, format!("`{}` is not true or false", quote(other))),
                }
            }
            _ => {
                return fail(
                    no,
                    format!(
                        "`{}` is not a radar statement (axis, curve, max, min, ticks, graticule, showLegend, title)",
                        quote(t)
                    ),
                )
            }
        }
    }
    let n = r.axes.len();
    for (curve, (no, values)) in r.curves.iter_mut().zip(pending) {
        let mut out = vec![r.min; n];
        match values {
            Values::List(list) => {
                if list.len() > n {
                    return fail(
                        no,
                        format!(
                            "the curve `{}` has {} values for {} axes",
                            quote(&curve.id),
                            list.len(),
                            n
                        ),
                    );
                }
                out[..list.len()].copy_from_slice(&list);
            }
            Values::Keyed(pairs) => {
                for (k, v) in pairs {
                    let Some(i) = r.axes.iter().position(|(id, _)| *id == k) else {
                        return fail(no, format!("`{}` is not an axis", quote(&k)));
                    };
                    out[i] = v;
                }
            }
        }
        curve.values = out;
    }
    if let Some(max) = r.max {
        if max <= r.min {
            return fail(max_line, "`max` must be more than `min`");
        }
    }
    Ok(r)
}

/// A round number at or above `v`, for a scale worked out from the data.
fn nice_ceil(v: f64) -> f64 {
    if v <= 0.0 {
        return 1.0;
    }
    let p = 10f64.powf(v.log10().floor());
    for k in [1.0, 2.0, 2.5, 5.0, 10.0] {
        if k * p >= v - 1e-9 {
            return k * p;
        }
    }
    10.0 * p
}

/// A rounded closed curve through `points` (cardinal, `tension`).
fn rounded(points: &[Pos2], tension: f32) -> Vec<Pos2> {
    let n = points.len();
    if n < 3 || tension <= 0.0 {
        let mut out = points.to_vec();
        if let Some(&first) = points.first() {
            out.push(first);
        }
        return out;
    }
    let mut out = Vec::with_capacity(n * 12 + 1);
    for i in 0..n {
        let (p0, p1, p2, p3) = (
            points[(i + n - 1) % n],
            points[i],
            points[(i + 1) % n],
            points[(i + 2) % n],
        );
        let c1 = p1 + (p2 - p0) * tension;
        let c2 = p2 - (p3 - p1) * tension;
        for k in 0..12 {
            let t = k as f32 / 12.0;
            let u = 1.0 - t;
            out.push(pos2(
                u * u * u * p1.x
                    + 3.0 * u * u * t * c1.x
                    + 3.0 * u * t * t * c2.x
                    + t * t * t * p2.x,
                u * u * u * p1.y
                    + 3.0 * u * u * t * c1.y
                    + 3.0 * u * t * t * c2.y
                    + t * t * t * p2.y,
            ));
        }
    }
    out.push(points[0]);
    out
}

pub(crate) fn layout(r: &Radar, measure: &dyn Fn(&str) -> Vec2) -> Placed {
    let mut placed = Placed::default();
    let st = &r.style;
    // Mermaid's plot (600 square less 50 on each side) is 150 points round
    // here; other sizes and margins scale it.
    let [mt, mr, mb, ml] = st.margins;
    let plot = (st.width - ml - mr).min(st.height - mt - mb).max(40.0);
    let k = 150.0 / 250.0;
    let radius = (plot / 2.0 * k).clamp(40.0, 420.0);
    let center = pos2(0.0, 0.0);
    let n = r.axes.len().max(1);
    let dir = |i: usize| {
        let a = -FRAC_PI_2 + TAU * i as f32 / n as f32;
        Vec2::new(a.cos(), a.sin())
    };
    let data_max = r
        .curves
        .iter()
        .flat_map(|c| c.values.iter().copied())
        .fold(f64::NEG_INFINITY, f64::max);
    let max = r.max.unwrap_or_else(|| {
        if data_max > r.min {
            r.min + nice_ceil(data_max - r.min)
        } else {
            r.min + 1.0
        }
    });
    let span = (max - r.min).max(1e-9);
    let ring = |k: usize| radius * k as f32 / r.ticks as f32;
    let shape_at = |rad: f32| -> ShapeKind {
        if r.polygon && n >= 3 {
            ShapeKind::Polygon((0..n).map(|i| center + dir(i) * rad).collect())
        } else {
            ShapeKind::Polygon(kit::ellipse_points(center, rad, rad))
        }
    };
    // The ground and the graticule.
    placed
        .shapes
        .push(PlacedShape::new(shape_at(radius)).fill(Tone::Group).back());
    // Rings go over the curves' fills (drawn below), so the scale stays in
    // sight.
    let ring_tone = st.graticule.unwrap_or(Tone::Quiet);
    let rings: Vec<PlacedShape> = (1..=r.ticks)
        .filter(|_| st.graticule_width > 0.0)
        .map(|k| {
            let w = st.graticule_width * if k == r.ticks { 1.2 } else { 1.0 };
            PlacedShape::new(shape_at(ring(k)))
                .stroke(ring_tone, w)
                .back()
        })
        .collect();
    // Axes over the fills too, as long as `axisScaleFactor` makes them.
    let axes: Vec<PlacedShape> = (0..n.min(r.axes.len()))
        .filter(|_| st.axis_width > 0.0 && st.axis_scale > 0.0)
        .map(|i| {
            PlacedShape::new(ShapeKind::Polyline(vec![
                center,
                center + dir(i) * radius * st.axis_scale,
            ]))
            .stroke(st.axis_color.unwrap_or(Tone::Quiet), st.axis_width)
        })
        .collect();
    // Curves: every fill first (see-through, largest first), then every
    // outline and its dots, so no curve hides another's line.
    let alpha = (st.curve_opacity * 255.0).round() as u8;
    let tone = |k: usize| match r.colors.get(k).copied().flatten() {
        Some([a, b, c]) => (Tone::Rgb(a, b, c, 255), Tone::Rgb(a, b, c, alpha)),
        None => {
            let [a, b, c] = st.series[k % 8];
            (Tone::Series((k % 8) as u8), Tone::Rgb(a, b, c, alpha))
        }
    };
    let mut outlines = Vec::new();
    let mut fills: Vec<(f32, PlacedShape)> = Vec::new();
    for (k, curve) in r.curves.iter().enumerate() {
        if r.axes.is_empty() {
            break;
        }
        let points: Vec<Pos2> = curve
            .values
            .iter()
            .enumerate()
            .map(|(i, v)| {
                let f = ((v - r.min) / span).clamp(0.0, 1.0) as f32;
                center + dir(i) * radius * f
            })
            .collect();
        let path = if r.polygon {
            rounded(&points, 0.0)
        } else {
            rounded(&points, st.tension)
        };
        let (strong, wash) = tone(k);
        if alpha > 0 && path.len() >= 3 {
            let area: f32 = path
                .windows(2)
                .map(|w| {
                    ((w[0] - center).x * (w[1] - center).y - (w[1] - center).x * (w[0] - center).y)
                        .abs()
                        / 2.0
                })
                .sum();
            // A fan from the centre: every curve is star-shaped around it.
            fills.push((
                area,
                PlacedShape::new(ShapeKind::Band {
                    top: path.clone(),
                    bottom: vec![center; path.len()],
                })
                .fill(wash),
            ));
        }
        if st.curve_width > 0.0 {
            outlines
                .push(PlacedShape::new(ShapeKind::Polyline(path)).stroke(strong, st.curve_width));
        }
        let dot = (st.curve_width * 1.6).clamp(2.4, 8.0);
        for p in points {
            outlines.push(
                PlacedShape::new(ShapeKind::Ellipse {
                    center: p,
                    radius: Vec2::splat(dot),
                })
                .fill(strong)
                .stroke(Tone::Paper, 1.0),
            );
        }
    }
    fills.sort_by(|a, b| b.0.total_cmp(&a.0));
    placed.shapes.extend(fills.into_iter().map(|f| f.1.back()));
    placed.shapes.extend(rings);
    placed.shapes.extend(axes);
    placed.shapes.extend(outlines);
    // Axis labels at `axisLabelFactor` times the rim, leaning away from it.
    let size = st.axis_label_size;
    let bold = kit::bolded(measure);
    for (i, (_, label)) in r.axes.iter().enumerate() {
        let d = dir(i);
        let label = kit::fit_lines(label, 150.0, 2, size, &bold);
        let s = kit::measured_bold(&label, size, measure);
        let at = center + d * (radius * st.label_factor + 4.0);
        let (x, align) = if d.x > 0.3 {
            (at.x + s.x / 2.0, Align::Left)
        } else if d.x < -0.3 {
            (at.x - s.x / 2.0, Align::Right)
        } else {
            (at.x, Align::Center)
        };
        let y = at.y + d.y * s.y / 2.0;
        placed.texts.push(
            PlacedText::new(label, pos2(x, y))
                .size(size)
                .strong()
                .color(Tone::Ink)
                .align(align),
        );
    }
    if r.legend && !r.curves.is_empty() {
        let right = placed
            .texts
            .iter()
            .map(|t| kit::text_rect(t, measure).right())
            .fold(center.x + radius, f32::max);
        let row = (measure("Ag").y * st.legend_size).max(st.legend_box) + 9.0;
        let x = right + 30.0;
        let mut y = center.y - row * r.curves.len() as f32 / 2.0 + row / 2.0;
        for (k, curve) in r.curves.iter().enumerate() {
            let (strong, wash) = tone(k);
            let b = st.legend_box;
            placed.shapes.push(
                PlacedShape::new(ShapeKind::Rect {
                    rect: Rect::from_center_size(pos2(x + b / 2.0, y), Vec2::splat(b)),
                    radius: (b * 0.2).min(3.0),
                })
                .fill(if alpha > 0 { wash } else { Tone::Paper })
                .stroke(strong, 1.6),
            );
            let label = kit::elide(
                &curve.label.replace('\n', " "),
                220.0,
                st.legend_size,
                measure,
            );
            placed
                .texts
                .push(left_text(label, x + b + 8.0, y, st.legend_size, measure).color(Tone::Ink));
            y += row;
        }
    }
    // The margins asked for, around the rim.
    let pad = |m: f32| m * k;
    let extent = Rect::from_min_max(
        pos2(-radius - pad(ml), -radius - pad(mt)),
        pos2(radius + pad(mr), radius + pad(mb)),
    );
    kit::finish_within(&mut placed, measure, 16.0, Some(extent));
    kit::add_title(
        &mut placed,
        r.title.as_deref(),
        st.title_size,
        st.title_color.unwrap_or(Tone::Ink),
        measure,
    );
    placed
}
