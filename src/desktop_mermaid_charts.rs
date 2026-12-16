//! Charts (mermaid slice): pie charts (`title`, `showData`, slices with
//! values, percentages and a legend), quadrant charts (axes, quadrant
//! labels, points between 0 and 1), XY charts (`xychart-beta`: bars and
//! lines over categories or a numeric axis, vertical or horizontal) and
//! Sankey diagrams (`sankey-beta`: flows read as CSV).
use super::egui::{pos2, Pos2, Rect};
use super::{
    clean_label, fail, parse_color, quote, Align, ParseError, Placed, PlacedLine, PlacedShape,
    PlacedText, ShapeKind, Tone, Vec2, MAX_EDGES, MAX_ITEMS, MAX_NODES,
};
use std::collections::HashMap;
use std::f32::consts::TAU;

const MARGIN: f32 = 16.0;
/// The largest Sankey flow or treemap value: sums of hundreds of them stay
/// finite even in f32.
pub(crate) const MAX_VALUE: f64 = 1e30;

fn number(text: &str) -> Option<f64> {
    let v: f64 = text.trim().parse().ok()?;
    v.is_finite().then_some(v)
}
fn unquote(text: &str) -> String {
    clean_label(text.trim())
}
/// A short number for labels: `1.5k`, `12`, `0.35`.
fn short(v: f64) -> String {
    let a = v.abs();
    if a >= 1e9 {
        format!("{:.1}B", v / 1e9)
    } else if a >= 1e6 {
        format!("{:.1}M", v / 1e6)
    } else if a >= 1e4 {
        format!("{:.0}k", v / 1e3)
    } else if (v - v.round()).abs() < 1e-9 {
        format!("{v:.0}")
    } else if a >= 10.0 {
        format!("{v:.1}")
    } else {
        let s = format!("{v:.2}");
        s.trim_end_matches('0').trim_end_matches('.').to_owned()
    }
}
fn title_text(
    placed: &mut Placed,
    title: Option<&str>,
    center_x: f32,
    y: &mut f32,
    measure: &dyn Fn(&str) -> Vec2,
) {
    if let Some(t) = title.filter(|t| !t.trim().is_empty()) {
        let s = measure(&super::label::bold(t)) * 1.25;
        placed.texts.push(
            PlacedText::new(t, pos2(center_x, *y + s.y / 2.0))
                .size(1.25)
                .strong()
                .color(Tone::Ink),
        );
        *y += s.y + 14.0;
    }
}
fn fit(placed: &mut Placed, measure: &dyn Fn(&str) -> Vec2, at_least: Vec2) {
    let mut size = at_least;
    for t in &placed.texts {
        let s = measure(&t.text) * t.size;
        size = size.max(t.center.to_vec2() + s / 2.0 + Vec2::splat(MARGIN));
    }
    let mut min_x: f32 = 0.0;
    for t in &placed.texts {
        min_x = min_x.min(t.center.x - measure(&t.text).x * t.size / 2.0 - MARGIN);
    }
    if min_x < 0.0 {
        super::paint::translate(placed, Vec2::new(-min_x, 0.0));
        size.x -= min_x;
    }
    placed.size = size;
}

// ---------------------------------------------------------------- pie

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Pie {
    pub title: Option<String>,
    pub show_data: bool,
    pub slices: Vec<(String, f64)>,
    /// mm-polish: `pie.textPosition`: how far out the percentages sit
    /// (0 is the centre, 1 the rim).
    pub text_position: f32,
}

pub(crate) fn parse_pie(header: &str, lines: &[(usize, &str)]) -> Result<Pie, ParseError> {
    let mut pie = Pie {
        title: None,
        show_data: false,
        slices: Vec::new(),
        text_position: 0.66,
    };
    let mut head = header.trim();
    if let Some(r) = head.strip_prefix("showData") {
        pie.show_data = true;
        head = r.trim();
    }
    if let Some(t) = head.strip_prefix("title") {
        pie.title = Some(clean_label(t));
    }
    for &(no, line) in lines {
        let st = line.trim();
        if st.is_empty() || st.starts_with("%%") {
            continue;
        }
        if st == "showData" {
            pie.show_data = true;
            continue;
        }
        if let Some(t) = st.strip_prefix("title") {
            if t.is_empty() || t.starts_with(char::is_whitespace) {
                pie.title = Some(clean_label(t));
                continue;
            }
        }
        let Some((label, value)) = st.rsplit_once(':') else {
            return fail(
                no,
                format!("`{}` is not a slice; write `\"Label\" : 42`", quote(st)),
            );
        };
        let Some(v) = number(value) else {
            return fail(no, format!("`{}` is not a number", quote(value)));
        };
        if v < 0.0 {
            return fail(no, "a slice's value cannot be negative");
        }
        if pie.slices.len() < 100 {
            pie.slices.push((unquote(label), v));
        }
    }
    if !pie.slices.is_empty() && pie.slices.iter().all(|s| s.1 == 0.0) {
        let no = lines.last().map_or(1, |l| l.0);
        return fail(no, "the slices add up to nothing");
    }
    Ok(pie)
}

pub(crate) fn layout_pie(pie: &Pie, measure: &dyn Fn(&str) -> Vec2) -> Placed {
    let mut placed = Placed::default();
    let total: f64 = pie.slices.iter().map(|s| s.1).sum();
    let radius = 118.0;
    let legend: Vec<String> = pie
        .slices
        .iter()
        .map(|(l, v)| {
            if pie.show_data {
                format!("{l}  [{}]", short(*v))
            } else {
                l.clone()
            }
        })
        .collect();
    // fin-polish: the pie's theme variables.
    use super::{var_number, var_tone};
    let px = |name: &str, base: f32| var_number(name).map(|v| (v / base).clamp(0.4, 3.0));
    let k_legend = px("pieLegendTextSize", 17.0).unwrap_or(1.0);
    let k_section = px("pieSectionTextSize", 17.0).unwrap_or(1.0);
    let opacity = var_number("pieOpacity").map(|o| (o.clamp(0.05, 1.0) * 255.0).round() as u8);
    let legend_w = legend
        .iter()
        .map(|l| measure(l).x * k_legend)
        .fold(0.0, f32::max)
        + 26.0;
    let width = MARGIN * 2.0 + radius * 2.0 + 40.0 + legend_w;
    let mut y = MARGIN;
    let before = placed.texts.len();
    title_text(
        &mut placed,
        pie.title.as_deref(),
        width / 2.0,
        &mut y,
        measure,
    );
    if let Some(t) = placed.texts.get_mut(before) {
        if let Some(k) = px("pieTitleTextSize", 16.0) {
            t.size = k;
        }
        t.color = var_tone("pieTitleTextColor").or(t.color);
    }
    let center = pos2(MARGIN + radius + 4.0, y + radius + 4.0);
    let mut angle = 0.0f32;
    for (i, (_, v)) in pie.slices.iter().enumerate() {
        let share = if total > 0.0 {
            (*v / total) as f32
        } else {
            0.0
        };
        let end = if i + 1 == pie.slices.len() {
            TAU
        } else {
            angle + share * TAU
        };
        if share > 0.0 {
            placed.shapes.push(
                PlacedShape::new(ShapeKind::Wedge {
                    center,
                    radius,
                    start: angle,
                    end,
                })
                .fill(match opacity {
                    Some(a) => Tone::SeriesAlpha((i % 8) as u8, a),
                    None => Tone::Series((i % 8) as u8),
                })
                .stroke(
                    var_tone("pieStrokeColor").unwrap_or(Tone::Paper),
                    var_number("pieStrokeWidth").map_or(1.5, |w| w.clamp(0.0, 10.0)),
                ),
            );
            if share >= 0.035 {
                let mid = (angle + end) / 2.0;
                let k = pie.text_position;
                let at = pos2(
                    center.x + radius * k * mid.sin(),
                    center.y - radius * k * mid.cos(),
                );
                let pct = share * 100.0;
                let text = if pct < 10.0 {
                    format!("{pct:.1}%")
                } else {
                    format!("{pct:.0}%")
                };
                placed.texts.push(
                    PlacedText::new(text, at)
                        .strong()
                        .size(k_section)
                        .color(var_tone("pieSectionTextColor").unwrap_or(Tone::OnSeries)),
                );
            }
        }
        angle = end;
    }
    // The legend, beside the pie and centred on it.
    let row = measure("Ag").y + 8.0;
    let lx = center.x + radius + 40.0;
    let mut ly = center.y - row * pie.slices.len() as f32 / 2.0 + row / 2.0;
    for (i, l) in legend.iter().enumerate() {
        placed.shapes.push(
            PlacedShape::new(ShapeKind::Rect {
                rect: Rect::from_center_size(pos2(lx + 6.0, ly), Vec2::splat(12.0)),
                radius: 2.5,
            })
            .fill(Tone::Series((i % 8) as u8)),
        );
        let s = measure(l) * k_legend;
        placed.texts.push(
            PlacedText::new(l.clone(), pos2(lx + 20.0 + s.x / 2.0, ly))
                .size(k_legend)
                .color(var_tone("pieLegendTextColor").unwrap_or(Tone::Ink))
                .align(Align::Left),
        );
        ly += row;
    }
    // fin-polish: the outer rim (`pieOuterStrokeColor`, `…Width`).
    let rim = var_tone("pieOuterStrokeColor");
    let rim_w = var_number("pieOuterStrokeWidth");
    if rim.is_some() || rim_w.is_some() {
        placed.shapes.push(
            PlacedShape::new(ShapeKind::Ellipse {
                center,
                radius: Vec2::splat(radius),
            })
            .stroke(
                rim.unwrap_or(Tone::Ink),
                rim_w.map_or(2.0, |w| w.clamp(0.0, 12.0)),
            ),
        );
    }
    let bottom = (center.y + radius).max(ly) + MARGIN;
    fit(&mut placed, measure, Vec2::new(width, bottom));
    placed
}

// ---------------------------------------------------------------- quadrant

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Point {
    pub label: String,
    pub x: f32,
    pub y: f32,
    pub color: Option<[u8; 3]>,
    pub radius: Option<f32>,
    /// mm-polish: `stroke-color` and `stroke-width`, written or from a
    /// class (`Point:::hot: [0.2, 0.4]` with `classDef hot …`).
    pub stroke: Option<[u8; 3]>,
    pub stroke_width: Option<f32>,
}
/// mm-polish: a point's look: `color`, `radius`, `stroke-color`,
/// `stroke-width` (`key: value` pairs, commas between).
#[derive(Clone, Copy, Debug, PartialEq, Default)]
struct PointLook {
    color: Option<[u8; 3]>,
    radius: Option<f32>,
    stroke: Option<[u8; 3]>,
    stroke_width: Option<f32>,
}
fn point_look(text: &str) -> PointLook {
    let mut out = PointLook::default();
    for part in text.split(',') {
        if let Some((k, v)) = part.split_once(':') {
            let v = v.trim();
            match k.trim() {
                "color" => out.color = parse_color(v),
                "radius" => out.radius = number(v).map(|r| (r as f32).clamp(2.0, 30.0)),
                "stroke-color" => out.stroke = parse_color(v),
                "stroke-width" => {
                    out.stroke_width =
                        number(v.trim_end_matches("px")).map(|w| (w as f32).clamp(0.0, 12.0))
                }
                _ => {}
            }
        }
    }
    out
}
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Quadrant {
    pub title: Option<String>,
    pub x_axis: (String, String),
    pub y_axis: (String, String),
    /// Quadrants 1 (top right), 2 (top left), 3 (bottom left), 4 (bottom right).
    pub quadrants: [String; 4],
    pub points: Vec<Point>,
}

fn axis_pair(text: &str) -> (String, String) {
    match text.split_once("-->") {
        Some((a, b)) => (unquote(a), unquote(b)),
        None => (unquote(text), String::new()),
    }
}

pub(crate) fn parse_quadrant(lines: &[(usize, &str)]) -> Result<Quadrant, ParseError> {
    let mut q = Quadrant {
        title: None,
        x_axis: (String::new(), String::new()),
        y_axis: (String::new(), String::new()),
        quadrants: Default::default(),
        points: Vec::new(),
    };
    let mut defs: HashMap<String, PointLook> = HashMap::new();
    let mut classed: Vec<(usize, Vec<String>)> = Vec::new();
    for &(no, line) in lines {
        let st = line.trim();
        if st.is_empty() || st.starts_with("%%") {
            continue;
        }
        let word = st.split_whitespace().next().unwrap_or("");
        let rest = st[word.len()..].trim();
        match word {
            "title" => {
                q.title = Some(unquote(rest));
                continue;
            }
            "x-axis" => {
                q.x_axis = axis_pair(rest);
                continue;
            }
            "y-axis" => {
                q.y_axis = axis_pair(rest);
                continue;
            }
            "quadrant-1" | "quadrant-2" | "quadrant-3" | "quadrant-4" => {
                let k = usize::from(word.as_bytes()[9] - b'1');
                q.quadrants[k] = unquote(rest);
                continue;
            }
            // mm-polish: point classes.
            "classDef" => {
                let (names, style) = rest.split_once(char::is_whitespace).unwrap_or((rest, ""));
                for n in names.split(',') {
                    if defs.len() < 256 {
                        defs.insert(n.trim().to_owned(), point_look(style));
                    }
                }
                continue;
            }
            _ => {}
        }
        // `Label: [0.3, 0.6]` with optional `radius: 10, color: #f00`.
        let Some(open) = st.find('[') else {
            return fail(
                no,
                format!("`{}` is not a point; write `Name: [0.3, 0.6]`", quote(st)),
            );
        };
        let Some(close) = st[open..].find(']').map(|c| c + open) else {
            return fail(no, "the point's `[` is never closed");
        };
        let label = st[..open].trim().trim_end_matches(':').trim();
        let classes: Vec<String> = label
            .split_once(":::")
            .map(|(_, c)| c.split(',').map(|x| x.trim().to_owned()).take(8).collect())
            .unwrap_or_default();
        let label = label.split(":::").next().unwrap_or(label);
        let coords: Vec<&str> = st[open + 1..close].split(',').collect();
        let (Some(x), Some(y)) = (
            coords.first().and_then(|c| number(c)),
            coords.get(1).and_then(|c| number(c)),
        ) else {
            return fail(no, "a point needs two numbers, like [0.3, 0.6]");
        };
        if coords.len() != 2 || !(0.0..=1.0).contains(&x) || !(0.0..=1.0).contains(&y) {
            return fail(no, "a point's coordinates are two numbers from 0 to 1");
        }
        let own = point_look(&st[close + 1..]);
        let point = Point {
            label: unquote(label),
            x: x as f32,
            y: y as f32,
            color: own.color,
            radius: own.radius,
            stroke: own.stroke,
            stroke_width: own.stroke_width,
        };
        if q.points.len() < MAX_ITEMS {
            if !classes.is_empty() {
                classed.push((q.points.len(), classes));
            }
            q.points.push(point);
        }
    }
    // Written styles win over a class's.
    for (i, classes) in classed {
        for c in classes {
            if let Some(d) = defs.get(&c) {
                let p = &mut q.points[i];
                p.color = p.color.or(d.color);
                p.radius = p.radius.or(d.radius);
                p.stroke = p.stroke.or(d.stroke);
                p.stroke_width = p.stroke_width.or(d.stroke_width);
            }
        }
    }
    Ok(q)
}

pub(crate) fn layout_quadrant(q: &Quadrant, measure: &dyn Fn(&str) -> Vec2) -> Placed {
    let mut placed = Placed::default();
    // fin-polish: `quadrantChart` settings and theme variables (Mermaid's
    // defaults give Note Lab's own sizes).
    use super::{setting, var_tone};
    let q_set = |k: &str, lo: f32, hi: f32| setting(&[&format!("quadrantChart.{k}")], lo, hi);
    let w = q_set("chartWidth", 100.0, 2000.0).map_or(380.0, |v| v * 0.76);
    let h = q_set("chartHeight", 100.0, 2000.0).map_or(380.0, |v| v * 0.76);
    let k_axis_x = q_set("xAxisLabelFontSize", 6.0, 48.0).map_or(1.0, |v| v / 16.0);
    let k_axis_y = q_set("yAxisLabelFontSize", 6.0, 48.0).map_or(1.0, |v| v / 16.0);
    let k_quad = q_set("quadrantLabelFontSize", 6.0, 48.0).map_or(1.0, |v| v / 16.0);
    let k_point = q_set("pointLabelFontSize", 6.0, 48.0).map_or(0.9, |v| v / 12.0 * 0.9);
    let point_r = q_set("pointRadius", 1.0, 40.0).map_or(5.5, |v| v * 1.1);
    let pad = q_set("quadrantPadding", 0.0, 60.0).unwrap_or(0.0);
    let text_top = q_set("quadrantTextTopPadding", 0.0, 80.0).map_or(12.0, |v| v * 2.4);
    let point_pad = q_set("pointTextPadding", 0.0, 40.0).unwrap_or(5.0);
    let inner_w = q_set("quadrantInternalBorderStrokeWidth", 0.0, 10.0);
    let outer_w = q_set("quadrantExternalBorderStrokeWidth", 0.0, 12.0);
    let x_top = super::setting_text(&["quadrantChart.xAxisPosition"]).as_deref() == Some("top");
    let y_right = super::setting_text(&["quadrantChart.yAxisPosition"]).as_deref() == Some("right");
    let y_label_w = [&q.y_axis.0, &q.y_axis.1]
        .iter()
        .map(|t| measure(t).x * k_axis_y)
        .fold(0.0, f32::max);
    let side_room = if y_label_w > 0.0 {
        y_label_w + 14.0
    } else {
        0.0
    };
    let left = MARGIN + if y_right { 0.0 } else { side_room };
    let mut y = MARGIN;
    title_text(
        &mut placed,
        q.title.as_deref(),
        left + w / 2.0,
        &mut y,
        measure,
    );
    if let (Some(t), Some(tone)) = (placed.texts.last_mut(), var_tone("quadrantTitleFill")) {
        t.color = Some(tone);
    }
    let x_axis_room = if x_top {
        measure("Ag").y * k_axis_x + 14.0
    } else {
        0.0
    };
    let plot = Rect::from_min_size(pos2(left, y + x_axis_room), Vec2::new(w, h));
    let side = w;
    let half = w / 2.0;
    let half_h = h / 2.0;
    let quad_size = Vec2::new(half - pad, half_h - pad);
    let quads = [
        Rect::from_min_size(pos2(plot.left() + half + pad, plot.top()), quad_size),
        Rect::from_min_size(plot.min, quad_size),
        Rect::from_min_size(pos2(plot.left(), plot.top() + half_h + pad), quad_size),
        Rect::from_min_size(
            pos2(plot.left() + half + pad, plot.top() + half_h + pad),
            quad_size,
        ),
    ];
    for (k, r) in quads.iter().enumerate() {
        placed.shapes.push(
            PlacedShape::new(ShapeKind::Rect {
                rect: *r,
                radius: 0.0,
            })
            .fill(
                var_tone(&format!("quadrant{}Fill", k + 1))
                    .unwrap_or(Tone::Soft([0u8, 1, 3, 2][k])),
            )
            .back(),
        );
        let label = &q.quadrants[k];
        if !label.is_empty() {
            let text = super::wrap(label, 26);
            let s = measure(&super::label::bold(&text)) * k_quad;
            let at = if q.points.is_empty() {
                r.center()
            } else {
                pos2(r.center().x, r.top() + text_top + s.y / 2.0)
            };
            placed.texts.push(
                PlacedText::new(text, at)
                    .strong()
                    .size(k_quad)
                    .color(var_tone(&format!("quadrant{}TextFill", k + 1)).unwrap_or(Tone::Ink)),
            );
        }
    }
    let outer = placed.lines.len();
    placed.lines.push(
        PlacedLine::new(vec![
            plot.left_top(),
            plot.right_top(),
            plot.right_bottom(),
            plot.left_bottom(),
            plot.left_top(),
        ])
        .color(var_tone("quadrantExternalBorderStrokeFill").unwrap_or(Tone::Line)),
    );
    let inner_tone = var_tone("quadrantInternalBorderStrokeFill");
    let inner = placed.lines.len();
    let mut l1 = PlacedLine::new(vec![
        pos2(plot.center().x, plot.top()),
        pos2(plot.center().x, plot.bottom()),
    ])
    .quiet();
    l1.color = inner_tone;
    placed.lines.push(l1);
    let mut l2 = PlacedLine::new(vec![
        pos2(plot.left(), plot.center().y),
        pos2(plot.right(), plot.center().y),
    ])
    .quiet();
    l2.color = inner_tone;
    placed.lines.push(l2);
    if let Some(w) = outer_w {
        placed.style_line(
            outer,
            super::LineStyle {
                width: Some(w),
                ..Default::default()
            },
        );
    }
    if let Some(w) = inner_w {
        for i in [inner, inner + 1] {
            placed.style_line(
                i,
                super::LineStyle {
                    width: Some(w),
                    ..Default::default()
                },
            );
        }
    }
    // Axis labels: x under each half, y beside each half.
    let ax_x = var_tone("quadrantXAxisTextFill").unwrap_or(Tone::Muted);
    let ax_y = var_tone("quadrantYAxisTextFill").unwrap_or(Tone::Muted);
    let ax = |t: &str| PlacedText::new(t, Pos2::ZERO).color(Tone::Muted);
    let xs = [
        (&q.x_axis.0, plot.left() + half / 2.0),
        (&q.x_axis.1, plot.left() + half * 1.5),
    ];
    for (t, x) in xs {
        if !t.is_empty() {
            let s = measure(t) * k_axis_x;
            let mut p = ax(t).size(k_axis_x).color(ax_x);
            p.center = if x_top {
                pos2(x, plot.top() - 10.0 - s.y / 2.0)
            } else {
                pos2(x, plot.bottom() + 10.0 + s.y / 2.0)
            };
            placed.texts.push(p);
        }
    }
    let ys = [
        (&q.y_axis.0, plot.top() + half_h * 1.5),
        (&q.y_axis.1, plot.top() + half_h / 2.0),
    ];
    for (t, cy) in ys {
        if !t.is_empty() {
            let s = measure(t) * k_axis_y;
            let mut p = ax(t).size(k_axis_y).color(ax_y);
            p.center = if y_right {
                pos2(plot.right() + 10.0 + s.x / 2.0, cy)
            } else {
                pos2(plot.left() - 10.0 - s.x / 2.0, cy)
            };
            p.align = if y_right { Align::Left } else { Align::Right };
            placed.texts.push(p);
        }
    }
    for p in &q.points {
        let c = pos2(plot.left() + p.x * side, plot.bottom() - p.y * h);
        let r = p.radius.unwrap_or(point_r);
        let fill = p
            .color
            .map(|[r, g, b]| Tone::Rgb(r, g, b, 255))
            .or(var_tone("quadrantPointFill"))
            .unwrap_or(Tone::Accent);
        placed.shapes.push(
            PlacedShape::new(ShapeKind::Ellipse {
                center: c,
                radius: Vec2::splat(r),
            })
            .fill(fill)
            .stroke(
                p.stroke
                    .map_or(Tone::Paper, |[r, g, b]| Tone::Rgb(r, g, b, 255)),
                p.stroke_width.unwrap_or(1.2),
            ),
        );
        if !p.label.is_empty() {
            let s = measure(&p.label) * k_point;
            let right = c.x + r + point_pad + 1.0 + s.x <= plot.right() - 2.0;
            let at = if right {
                pos2(c.x + r + point_pad + s.x / 2.0, c.y)
            } else {
                pos2(c.x - r - point_pad - s.x / 2.0, c.y)
            };
            placed.texts.push(
                PlacedText::new(p.label.clone(), at)
                    .size(k_point)
                    .color(var_tone("quadrantPointTextFill").unwrap_or(Tone::Ink))
                    .ground(),
            );
        }
    }
    fit(
        &mut placed,
        measure,
        Vec2::new(
            plot.right() + MARGIN + if y_right { side_room } else { 0.0 },
            plot.bottom() + 40.0,
        ),
    );
    placed
}

// ---------------------------------------------------------------- XY chart

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SeriesKind {
    Bar,
    Line,
}
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Series {
    pub kind: SeriesKind,
    pub values: Vec<f64>,
}
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct XyChart {
    pub title: Option<String>,
    pub horizontal: bool,
    pub x_title: String,
    pub categories: Vec<String>,
    pub x_range: Option<(f64, f64)>,
    pub y_title: String,
    pub y_range: Option<(f64, f64)>,
    pub series: Vec<Series>,
    /// mm-polish: `xyChart.width` and `height` (the plot's size).
    pub width: Option<f32>,
    pub height: Option<f32>,
}

/// `"Title" [a, b, c]`, `"Title" 1 --> 12`, `[a, b]` or `Title`.
fn axis(text: &str) -> Result<(String, Vec<String>, Option<(f64, f64)>), String> {
    let t = text.trim();
    let (title, rest) = if let Some(q) = t.strip_prefix('"') {
        let close = q.find('"').ok_or("the axis title has no closing `\"`")?;
        (q[..close].to_owned(), q[close + 1..].trim())
    } else if t.starts_with('[')
        || t.chars()
            .next()
            .is_some_and(|c| c.is_ascii_digit() || c == '-')
    {
        (String::new(), t)
    } else {
        let end = t.find(['[']).unwrap_or(t.len());
        let words = &t[..end];
        // A bare title may be followed by a range.
        match words.find("-->") {
            Some(_) => {
                let first = words.split_whitespace().next().unwrap_or("");
                (first.to_owned(), t[first.len()..].trim())
            }
            None => (words.trim().to_owned(), &t[end..]),
        }
    };
    if let Some(list) = rest.strip_prefix('[') {
        let list = list
            .strip_suffix(']')
            .ok_or("the list's `[` is never closed")?;
        let items: Vec<String> = list
            .split(',')
            .map(unquote)
            .filter(|s| !s.is_empty())
            .take(MAX_ITEMS)
            .collect();
        return Ok((title, items, None));
    }
    if let Some((a, b)) = rest.split_once("-->") {
        let (a, b) = (
            number(a).ok_or("a range is two numbers, like 0 --> 100")?,
            number(b).ok_or("a range is two numbers, like 0 --> 100")?,
        );
        if a == b {
            return Err("a range needs two different numbers".into());
        }
        return Ok((title, Vec::new(), Some((a, b))));
    }
    if !rest.is_empty() {
        return Err(format!("`{}` is not an axis", quote(rest)));
    }
    Ok((title, Vec::new(), None))
}

pub(crate) fn parse_xy(header: &str, lines: &[(usize, &str)]) -> Result<XyChart, ParseError> {
    let mut x = XyChart {
        title: None,
        horizontal: header.trim() == "horizontal",
        x_title: String::new(),
        categories: Vec::new(),
        x_range: None,
        y_title: String::new(),
        y_range: None,
        series: Vec::new(),
        width: None,
        height: None,
    };
    for &(no, line) in lines {
        let st = line.trim();
        if st.is_empty() || st.starts_with("%%") {
            continue;
        }
        let word = st.split_whitespace().next().unwrap_or("");
        let rest = st[word.len()..].trim();
        match word {
            "title" => x.title = Some(unquote(rest)),
            "x-axis" => {
                let (t, cats, range) = axis(rest).map_err(|m| ParseError {
                    line: no,
                    message: m,
                })?;
                x.x_title = t;
                x.categories = cats;
                x.x_range = range;
            }
            "y-axis" => {
                let (t, cats, range) = axis(rest).map_err(|m| ParseError {
                    line: no,
                    message: m,
                })?;
                if !cats.is_empty() {
                    return fail(no, "the y-axis takes a range, like 0 --> 100");
                }
                x.y_title = t;
                x.y_range = range;
            }
            "bar" | "line" => {
                let list = rest.find('[').map(|i| &rest[i + 1..]);
                let Some(list) = list.and_then(|l| l.strip_suffix(']')) else {
                    return fail(no, format!("write `{word} [1, 2, 3]`"));
                };
                let mut values = Vec::new();
                for v in list
                    .split(',')
                    .filter(|v| !v.trim().is_empty())
                    .take(MAX_ITEMS)
                {
                    match number(v) {
                        Some(n) => values.push(n),
                        None => return fail(no, format!("`{}` is not a number", quote(v))),
                    }
                }
                if x.series.len() < 12 {
                    x.series.push(Series {
                        kind: if word == "bar" {
                            SeriesKind::Bar
                        } else {
                            SeriesKind::Line
                        },
                        values,
                    });
                }
            }
            _ => return fail(no, format!("`{}` is not part of an XY chart", quote(st))),
        }
    }
    Ok(x)
}

/// Tick labels in one unit (k, M, B) and one precision.
fn tick_labels(ticks: &[f64]) -> Vec<String> {
    let top = ticks.iter().fold(0f64, |m, t| m.max(t.abs()));
    let (div, suffix) = if top >= 1e9 {
        (1e9, "B")
    } else if top >= 1e6 {
        (1e6, "M")
    } else if top >= 1e4 {
        (1e3, "k")
    } else {
        (1.0, "")
    };
    let step = if ticks.len() >= 2 {
        (ticks[1] - ticks[0]).abs() / div
    } else {
        1.0
    };
    let places = if step > 0.0 {
        (-step.log10().floor()).clamp(0.0, 6.0) as usize
    } else {
        0
    };
    ticks
        .iter()
        .map(|t| format!("{:.*}{suffix}", places, t / div))
        .collect()
}

/// Round tick values covering `lo..hi`.
fn nice_ticks(lo: f64, hi: f64, count: usize) -> Vec<f64> {
    let span = (hi - lo).abs().max(1e-9);
    let raw = span / count.max(1) as f64;
    let mag = 10f64.powf(raw.log10().floor());
    let step = [1.0, 2.0, 2.5, 5.0, 10.0]
        .iter()
        .map(|m| m * mag)
        .find(|s| *s >= raw)
        .unwrap_or(10.0 * mag);
    let start = (lo.min(hi) / step).ceil() * step;
    let mut out = Vec::new();
    let mut v = start;
    while v <= lo.max(hi) + step * 1e-6 && out.len() < 50 {
        out.push(if v.abs() < step * 1e-9 { 0.0 } else { v });
        v += step;
    }
    out
}

pub(crate) fn layout_xy(x: &XyChart, measure: &dyn Fn(&str) -> Vec2) -> Placed {
    let mut placed = Placed::default();
    // fin-polish: `xyChart` settings (titles, labels, ticks, axis lines,
    // data labels) and its theme variables. The categories are the x axis,
    // the values the y axis, whichever way the chart lies.
    use super::{setting, setting_flag, var_tone};
    let flag = |k: &str, d: bool| setting_flag(&[&format!("xyChart.{k}")]).unwrap_or(d);
    let mut xc = x.clone();
    if !flag("showTitle", true) {
        xc.title = None;
    }
    if !flag("xAxis.showTitle", true) {
        xc.x_title.clear();
    }
    if !flag("yAxis.showTitle", true) {
        xc.y_title.clear();
    }
    let x = &xc;
    let k_x =
        setting(&["xyChart.xAxis.labelFontSize"], 6.0, 40.0).map_or(0.85, |v| v / 14.0 * 0.85);
    let k_y =
        setting(&["xyChart.yAxis.labelFontSize"], 6.0, 40.0).map_or(0.85, |v| v / 14.0 * 0.85);
    let x_labels = flag("xAxis.showLabel", true);
    let y_labels = flag("yAxis.showLabel", true);
    let x_line = flag("xAxis.showAxisLine", true);
    let y_line = flag("yAxis.showAxisLine", true);
    let x_ticks = flag("xAxis.showTick", true);
    let y_ticks = flag("yAxis.showTick", true);
    let x_tick_len = setting(&["xyChart.xAxis.tickLength"], 0.0, 30.0).unwrap_or(4.0);
    let y_tick_len = setting(&["xyChart.yAxis.tickLength"], 0.0, 30.0).unwrap_or(4.0);
    let data_labels = flag("showDataLabel", false);
    let xv = |k: &str| var_tone(&format!("xyChart.{k}"));
    let n = x
        .series
        .iter()
        .map(|s| s.values.len())
        .max()
        .unwrap_or(0)
        .max(x.categories.len())
        .max(1);
    let categories: Vec<String> = if !x.categories.is_empty() {
        x.categories.clone()
    } else if let Some((a, b)) = x.x_range {
        (0..n)
            .map(|i| short(a + (b - a) * i as f64 / (n.max(2) - 1) as f64))
            .collect()
    } else {
        (1..=n).map(|i| i.to_string()).collect()
    };
    let values = x.series.iter().flat_map(|s| s.values.iter().copied());
    let (dmin, dmax) = values.fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), v| {
        (a.min(v), b.max(v))
    });
    let (lo, hi) = match x.y_range {
        Some((a, b)) => (a.min(b), a.max(b)),
        None if dmin.is_finite() => {
            // From zero to the data, with room above the highest value;
            // all-negative data hangs from zero.
            let lo = dmin.min(0.0);
            let hi = dmax.max(0.0) * 1.05;
            let hi = if hi > lo { hi } else { lo + 1.0 };
            (lo, hi)
        }
        None => (0.0, 1.0),
    };
    let ticks = nice_ticks(lo, hi, 5);
    let (lo, hi) = (
        lo.min(ticks.first().copied().unwrap_or(lo)),
        hi.max(ticks.last().copied().unwrap_or(hi)),
    );
    let labels = tick_labels(&ticks);
    let tick_w = labels
        .iter()
        .map(|t| measure(t).x * 0.85)
        .fold(0.0, f32::max);
    let cat_w = categories
        .iter()
        .map(|c| measure(c).x * 0.85)
        .fold(0.0, f32::max);
    // Along the value axis and across the categories.
    let (mut value_len, band) = if x.horizontal {
        (520.0, (22.0f32).max(measure("Ag").y + 10.0))
    } else {
        (300.0, (cat_w + 12.0).max(36.0))
    };
    let mut cat_len =
        (band * categories.len() as f32).max(if x.horizontal { 120.0 } else { 360.0 });
    // mm-polish: a size of the author's (the plot gets most of it).
    let along = |v: f32| (v * 0.82).clamp(120.0, 1600.0);
    if x.horizontal {
        if let Some(w) = x.width {
            value_len = along(w);
        }
        if let Some(h) = x.height {
            cat_len = along(h).max(band * 0.6 * categories.len() as f32);
        }
    } else {
        if let Some(w) = x.width {
            cat_len = along(w).max(band * 0.6 * categories.len() as f32);
        }
        if let Some(h) = x.height {
            value_len = along(h);
        }
    }
    let band = cat_len / categories.len().max(1) as f32;
    let mut y = MARGIN;
    let total_w_guess = if x.horizontal {
        cat_w + value_len + 60.0
    } else {
        tick_w + cat_len + 60.0
    };
    title_text(
        &mut placed,
        x.title.as_deref(),
        MARGIN + total_w_guess / 2.0,
        &mut y,
        measure,
    );
    // fin2: room for the title at its `titleFontSize`, and `titlePadding`
    // (10 by default) above and below it; the axis titles at theirs, with
    // `titlePadding` (5 by default) beside them.
    let k_title = setting(&["xyChart.titleFontSize"], 6.0, 60.0).map(|v| v / 16.0);
    let pad_title = setting(&["xyChart.titlePadding"], 0.0, 80.0).map(|v| v - 10.0);
    let k_x_title = setting(&["xyChart.xAxis.titleFontSize"], 6.0, 48.0).map_or(1.0, |v| v / 16.0);
    let k_y_title = setting(&["xyChart.yAxis.titleFontSize"], 6.0, 48.0).map_or(1.0, |v| v / 16.0);
    let pad_x =
        setting(&["xyChart.xAxis.titlePadding"], 0.0, 60.0).map_or(0.0, |v| 2.0 * (v - 5.0));
    let pad_y =
        setting(&["xyChart.yAxis.titlePadding"], 0.0, 60.0).map_or(0.0, |v| 2.0 * (v - 5.0));
    if let Some(t) = x.title.as_deref().filter(|t| !t.trim().is_empty()) {
        if let Some(last) = placed.texts.last_mut() {
            let grow = k_title.map_or(0.0, |k| measure(&super::label::bold(t)).y * (k - 1.25));
            let pad = pad_title.unwrap_or(0.0).max(-6.0);
            last.center.y += pad + grow / 2.0;
            y += 2.0 * pad + grow;
        }
    }
    let y_title_h = if x.y_title.is_empty() {
        0.0
    } else {
        measure(&x.y_title).y * k_y_title + 8.0 + if x.horizontal { 0.0 } else { pad_y.max(-6.0) }
    } + if x.horizontal && !x.x_title.is_empty() {
        pad_x.max(-6.0)
    } else {
        0.0
    };
    let top = y + y_title_h;
    let (left, plot) = if x.horizontal {
        let left = MARGIN + cat_w + 12.0;
        (
            left,
            Rect::from_min_size(pos2(left, top), Vec2::new(value_len, cat_len)),
        )
    } else {
        let left = MARGIN + tick_w + 12.0;
        (
            left,
            Rect::from_min_size(pos2(left, top), Vec2::new(cat_len, value_len)),
        )
    };
    let _ = left;
    // Value to page and category centre to page.
    let v_at = |v: f64| -> f32 {
        let k = ((v - lo) / (hi - lo).max(1e-12)) as f32;
        if x.horizontal {
            plot.left() + k * plot.width()
        } else {
            plot.bottom() - k * plot.height()
        }
    };
    let c_at = |i: usize| -> f32 {
        if x.horizontal {
            plot.top() + band * (i as f32 + 0.5)
        } else {
            plot.left() + band * (i as f32 + 0.5)
        }
    };
    for (t, label) in ticks.iter().zip(labels) {
        let p = v_at(*t);
        let (a, b) = if x.horizontal {
            (pos2(p, plot.top()), pos2(p, plot.bottom()))
        } else {
            (pos2(plot.left(), p), pos2(plot.right(), p))
        };
        placed.lines.push(PlacedLine::new(vec![a, b]).quiet());
        // A tick on the value axis.
        if y_ticks && y_tick_len > 0.0 {
            let (t0, t1) = if x.horizontal {
                (pos2(p, plot.bottom()), pos2(p, plot.bottom() + y_tick_len))
            } else {
                (pos2(plot.left() - y_tick_len, p), pos2(plot.left(), p))
            };
            let mut t = PlacedLine::new(vec![t0, t1]);
            t.color = xv("yAxisTickColor");
            placed.lines.push(t);
            // fin2: `yAxis.tickWidth`.
            if let Some(w) = setting(&["xyChart.yAxis.tickWidth"], 0.1, 10.0) {
                placed.style_line(
                    placed.lines.len() - 1,
                    super::LineStyle {
                        width: Some(w),
                        ..Default::default()
                    },
                );
            }
        }
        if !y_labels {
            continue;
        }
        let s = measure(&label) * k_y;
        let at = if x.horizontal {
            pos2(p, plot.bottom() + 8.0 + y_tick_len.min(20.0) + s.y / 2.0)
        } else {
            pos2(plot.left() - 8.0 - y_tick_len.min(20.0) - s.x / 2.0, p)
        };
        placed.texts.push(
            PlacedText::new(label, at)
                .size(k_y)
                .color(xv("yAxisLabelColor").unwrap_or(Tone::Muted)),
        );
    }
    // The axes: the value axis and the category axis, each when shown.
    let (cat_line, val_line) = if x.horizontal {
        (
            vec![plot.left_top(), plot.left_bottom()],
            vec![plot.left_bottom(), plot.right_bottom()],
        )
    } else {
        (
            vec![plot.left_bottom(), plot.right_bottom()],
            vec![plot.left_top(), plot.left_bottom()],
        )
    };
    // fin2: `axisLineWidth` per axis.
    if x_line {
        let mut l = PlacedLine::new(cat_line);
        l.color = xv("xAxisLineColor");
        placed.lines.push(l);
        if let Some(w) = setting(&["xyChart.xAxis.axisLineWidth"], 0.1, 12.0) {
            placed.style_line(
                placed.lines.len() - 1,
                super::LineStyle {
                    width: Some(w),
                    ..Default::default()
                },
            );
        }
    }
    if y_line {
        let mut l = PlacedLine::new(val_line);
        l.color = xv("yAxisLineColor");
        placed.lines.push(l);
        if let Some(w) = setting(&["xyChart.yAxis.axisLineWidth"], 0.1, 12.0) {
            placed.style_line(
                placed.lines.len() - 1,
                super::LineStyle {
                    width: Some(w),
                    ..Default::default()
                },
            );
        }
    }
    for (i, c) in categories.iter().enumerate() {
        if x_ticks && x_tick_len > 0.0 {
            let (t0, t1) = if x.horizontal {
                (
                    pos2(plot.left() - x_tick_len, c_at(i)),
                    pos2(plot.left(), c_at(i)),
                )
            } else {
                (
                    pos2(c_at(i), plot.bottom()),
                    pos2(c_at(i), plot.bottom() + x_tick_len),
                )
            };
            let mut t = PlacedLine::new(vec![t0, t1]);
            t.color = xv("xAxisTickColor");
            placed.lines.push(t);
            // fin2: `xAxis.tickWidth`.
            if let Some(w) = setting(&["xyChart.xAxis.tickWidth"], 0.1, 10.0) {
                placed.style_line(
                    placed.lines.len() - 1,
                    super::LineStyle {
                        width: Some(w),
                        ..Default::default()
                    },
                );
            }
        }
        if !x_labels {
            continue;
        }
        let s = measure(c) * k_x;
        let at = if x.horizontal {
            pos2(
                plot.left() - 8.0 - x_tick_len.min(20.0) - s.x / 2.0,
                c_at(i),
            )
        } else {
            pos2(
                c_at(i),
                plot.bottom() + 8.0 + x_tick_len.min(20.0) + s.y / 2.0,
            )
        };
        placed.texts.push(
            PlacedText::new(c.clone(), at)
                .size(k_x)
                .color(xv("xAxisLabelColor").unwrap_or(Tone::Ink)),
        );
    }
    let bars: Vec<&Series> = x
        .series
        .iter()
        .filter(|s| s.kind == SeriesKind::Bar)
        .collect();
    let group = band * 0.72;
    let each = group / bars.len().max(1) as f32;
    let zero = v_at(0.0f64.clamp(lo, hi));
    for (k, s) in bars.iter().enumerate() {
        let tone = (k % 8) as u8;
        for (i, v) in s.values.iter().enumerate().take(categories.len()) {
            let a = c_at(i) - group / 2.0 + each * k as f32 + 1.0;
            let b = a + each - 2.0;
            let p = v_at(v.clamp(lo, hi));
            let rect = if x.horizontal {
                Rect::from_min_max(pos2(zero.min(p), a), pos2(zero.max(p), b))
            } else {
                Rect::from_min_max(pos2(a, zero.min(p)), pos2(b, zero.max(p)))
            };
            placed.shapes.push(
                PlacedShape::new(ShapeKind::Rect { rect, radius: 2.0 }).fill(Tone::Series(tone)),
            );
            // fin-polish: `showDataLabel`: the value at the bar's end.
            if data_labels {
                let text = short(*v);
                let ts = measure(&text) * 0.8;
                let at = if x.horizontal {
                    pos2(rect.right() + 4.0 + ts.x / 2.0, rect.center().y)
                } else {
                    pos2(rect.center().x, rect.top() - 4.0 - ts.y / 2.0)
                };
                placed
                    .texts
                    .push(PlacedText::new(text, at).size(0.8).color(Tone::Ink));
            }
        }
    }
    let first_line = bars.len();
    for (k, s) in x
        .series
        .iter()
        .filter(|s| s.kind == SeriesKind::Line)
        .enumerate()
    {
        let tone = ((first_line + k) % 8) as u8;
        let pts: Vec<Pos2> = s
            .values
            .iter()
            .enumerate()
            .take(categories.len())
            .map(|(i, v)| {
                let p = v_at(v.clamp(lo, hi));
                if x.horizontal {
                    pos2(p, c_at(i))
                } else {
                    pos2(c_at(i), p)
                }
            })
            .collect();
        if pts.len() >= 2 {
            placed.shapes.push(
                PlacedShape::new(ShapeKind::Polyline(pts.clone())).stroke(Tone::Series(tone), 2.2),
            );
        }
        for p in pts {
            placed.shapes.push(
                PlacedShape::new(ShapeKind::Ellipse {
                    center: p,
                    radius: Vec2::splat(3.5),
                })
                .fill(Tone::Series(tone))
                .stroke(Tone::Paper, 1.2),
            );
        }
    }
    if !x.y_title.is_empty() {
        let s = measure(&super::label::bold(&x.y_title)) * k_y_title;
        let at = if x.horizontal {
            pos2(
                plot.center().x,
                plot.bottom() + 30.0 + pad_y.max(-6.0) + s.y / 2.0,
            )
        } else {
            pos2(
                plot.left() - 8.0 + s.x / 2.0 - tick_w.min(s.x / 2.0),
                top - y_title_h / 2.0 - 2.0,
            )
        };
        placed.texts.push(
            PlacedText::new(x.y_title.clone(), at)
                .strong()
                .color(Tone::Muted),
        );
    }
    if !x.x_title.is_empty() {
        let s = measure(&super::label::bold(&x.x_title)) * k_x_title;
        let at = if x.horizontal {
            pos2(
                MARGIN + s.x / 2.0,
                top - y_title_h.max(s.y + 8.0) / 2.0 - 2.0,
            )
        } else {
            pos2(
                plot.center().x,
                plot.bottom() + 30.0 + pad_x.max(-6.0) + s.y / 2.0,
            )
        };
        placed.texts.push(
            PlacedText::new(x.x_title.clone(), at)
                .strong()
                .color(Tone::Muted),
        );
    }
    // fin-polish: title and axis-title colours, and the chart's ground.
    // fin2: and their font sizes (`titleFontSize`, per axis too).
    let title_k = setting(&["xyChart.titleFontSize"], 6.0, 60.0).map(|v| v / 16.0);
    let x_title_k = setting(&["xyChart.xAxis.titleFontSize"], 6.0, 48.0).map(|v| v / 16.0);
    let y_title_k = setting(&["xyChart.yAxis.titleFontSize"], 6.0, 48.0).map(|v| v / 16.0);
    if let Some(t) = placed.texts.iter_mut().find(|t| t.size > 1.2) {
        if let Some(tone) = xv("titleColor") {
            t.color = Some(tone);
        }
        if let Some(k) = title_k {
            t.size = k;
        }
    }
    for t in &mut placed.texts {
        if t.strong && t.size <= 1.0 {
            if t.text == x.x_title {
                t.color = xv("xAxisTitleColor").or(t.color);
                t.size = x_title_k.unwrap_or(t.size);
            } else if t.text == x.y_title {
                t.color = xv("yAxisTitleColor").or(t.color);
                t.size = y_title_k.unwrap_or(t.size);
            }
        }
    }
    fit(
        &mut placed,
        measure,
        Vec2::new(plot.right() + MARGIN, plot.bottom() + 36.0),
    );
    if let Some(bg) = xv("backgroundColor") {
        placed.shapes.insert(
            0,
            PlacedShape::new(ShapeKind::Rect {
                rect: Rect::from_min_size(Pos2::ZERO, placed.size),
                radius: 4.0,
            })
            .fill(bg)
            .back(),
        );
    }
    placed
}

// ---------------------------------------------------------------- Sankey

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Sankey {
    pub nodes: Vec<String>,
    pub flows: Vec<(usize, usize, f64)>,
    /// mm-polish: `sankey.showValues` and `sankey.linkColor` (`source`,
    /// `target`, `gradient` or a colour).
    pub show_values: bool,
    pub link_color: LinkColor,
}
/// mm-polish: how Sankey links are coloured.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub(crate) enum LinkColor {
    #[default]
    Source,
    Target,
    Gradient,
    Fixed([u8; 3]),
}

/// One CSV record: fields split at commas outside double quotes (`""` is
/// a quote inside one).
fn csv(line: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut field = String::new();
    let mut quoted = false;
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '"' if quoted && chars.peek() == Some(&'"') => {
                field.push('"');
                chars.next();
            }
            '"' => quoted = !quoted,
            ',' if !quoted => out.push(std::mem::take(&mut field)),
            c => field.push(c),
        }
    }
    out.push(field);
    out
}

pub(crate) fn parse_sankey(lines: &[(usize, &str)]) -> Result<Sankey, ParseError> {
    let mut s = Sankey {
        nodes: Vec::new(),
        flows: Vec::new(),
        show_values: true,
        link_color: LinkColor::Source,
    };
    let mut ids: HashMap<String, usize> = HashMap::new();
    let mut lines_of: Vec<usize> = Vec::new();
    for &(no, line) in lines {
        let st = line.trim();
        if st.is_empty() || st.starts_with("%%") {
            continue;
        }
        let f = csv(st);
        if f.len() != 3 {
            return fail(no, "a flow is written `source,target,value`");
        }
        let Some(v) = number(&f[2]) else {
            return fail(no, format!("`{}` is not a number", quote(&f[2])));
        };
        if v < 0.0 {
            return fail(no, "a flow's value cannot be negative");
        }
        // Sums of flows are drawn in f32: keep them finite.
        if v > MAX_VALUE {
            return fail(no, "a flow's value is at most 1e30");
        }
        let (a, b) = (f[0].trim(), f[1].trim());
        if a.is_empty() || b.is_empty() {
            return fail(no, "a flow needs a source and a target");
        }
        if a == b {
            return fail(no, "a flow cannot go back to where it starts");
        }
        let mut node = |name: &str| -> Option<usize> {
            if let Some(&i) = ids.get(name) {
                return Some(i);
            }
            if s.nodes.len() >= MAX_NODES {
                return None;
            }
            s.nodes.push(name.chars().take(super::MAX_LABEL).collect());
            ids.insert(name.to_owned(), s.nodes.len() - 1);
            Some(s.nodes.len() - 1)
        };
        let (Some(x), Some(y)) = (node(a), node(b)) else {
            continue;
        };
        if s.flows.len() < MAX_EDGES {
            s.flows.push((x, y, v));
            lines_of.push(no);
        }
    }
    // Flows must not loop: find a back edge by a depth-first walk.
    let n = s.nodes.len();
    let mut out: Vec<Vec<(usize, usize)>> = vec![Vec::new(); n];
    for (k, &(a, b, _)) in s.flows.iter().enumerate() {
        out[a].push((b, k));
    }
    let mut state = vec![0u8; n];
    for root in 0..n {
        if state[root] != 0 {
            continue;
        }
        let mut stack = vec![(root, 0usize)];
        state[root] = 1;
        while let Some((v, i)) = stack.pop() {
            if i < out[v].len() {
                stack.push((v, i + 1));
                let (w, k) = out[v][i];
                match state[w] {
                    0 => {
                        state[w] = 1;
                        stack.push((w, 0));
                    }
                    1 => {
                        return fail(
                            lines_of[k],
                            "this flow makes a loop; Sankey flows only go forward",
                        )
                    }
                    _ => {}
                }
            } else {
                state[v] = 2;
            }
        }
    }
    Ok(s)
}

pub(crate) fn layout_sankey(s: &Sankey, measure: &dyn Fn(&str) -> Vec2) -> Placed {
    let mut placed = Placed::default();
    let n = s.nodes.len();
    if n == 0 {
        placed.size = Vec2::new(100.0, 40.0);
        return placed;
    }
    // Columns: longest path from a source; sinks go to the last column.
    let mut indeg = vec![0usize; n];
    let mut out: Vec<Vec<usize>> = vec![Vec::new(); n];
    for &(a, b, _) in &s.flows {
        out[a].push(b);
        indeg[b] += 1;
    }
    let mut col = vec![0usize; n];
    let mut queue: std::collections::VecDeque<usize> = (0..n).filter(|&v| indeg[v] == 0).collect();
    let mut left = indeg.clone();
    while let Some(v) = queue.pop_front() {
        for &w in &out[v] {
            col[w] = col[w].max(col[v] + 1);
            left[w] -= 1;
            if left[w] == 0 {
                queue.push_back(w);
            }
        }
    }
    let cols = col.iter().copied().max().unwrap_or(0) + 1;
    // fin-polish: `sankey.nodeAlignment`: justify (sinks last, the
    // default), left (each at its depth), right (each by its distance to a
    // sink) or center (sources just before their targets).
    let align = super::setting_text(&["sankey.nodeAlignment"]).unwrap_or_default();
    match align.trim() {
        "left" => {}
        "right" => {
            let mut to_sink = vec![0usize; n];
            for _ in 0..n.min(200) {
                let mut changed = false;
                for &(a, b, _) in &s.flows {
                    if to_sink[a] < to_sink[b] + 1 {
                        to_sink[a] = to_sink[b] + 1;
                        changed = true;
                    }
                }
                if !changed {
                    break;
                }
            }
            for v in 0..n {
                col[v] = (cols - 1).saturating_sub(to_sink[v].min(cols - 1));
            }
        }
        other => {
            for v in 0..n {
                if out[v].is_empty() && indeg[v] > 0 {
                    col[v] = cols - 1;
                }
            }
            if other == "center" {
                for v in 0..n {
                    if indeg[v] == 0 {
                        if let Some(m) = out[v].iter().map(|&w| col[w]).min() {
                            col[v] = m.saturating_sub(1);
                        }
                    }
                }
            }
        }
    }
    let mut inflow = vec![0f64; n];
    let mut outflow = vec![0f64; n];
    for &(a, b, v) in &s.flows {
        outflow[a] += v;
        inflow[b] += v;
    }
    let value: Vec<f64> = (0..n).map(|v| inflow[v].max(outflow[v])).collect();
    let mut columns: Vec<Vec<usize>> = vec![Vec::new(); cols];
    for v in 0..n {
        columns[col[v]].push(v);
    }
    let height = super::setting(&["sankey.height"], 60.0, 3000.0).map_or(380.0, |v| v * 0.95);
    let gap = 14.0f32;
    let scale = columns
        .iter()
        .map(|c| {
            let sum: f64 = c.iter().map(|&v| value[v]).sum();
            let room = height - gap * c.len().saturating_sub(1) as f32;
            if sum > 0.0 {
                room.max(20.0) / sum as f32
            } else {
                f32::INFINITY
            }
        })
        .fold(f32::INFINITY, f32::min);
    let scale = if scale.is_finite() { scale } else { 1.0 };
    let label_w = s.nodes.iter().map(|l| measure(l).x).fold(0.0, f32::max);
    let node_w = 12.0;
    let col_gap = (label_w + 70.0).max(150.0);
    let col_gap = match super::setting(&["sankey.width"], 100.0, 4000.0) {
        Some(w) if cols > 1 => {
            ((w * 0.95 - 2.0 * MARGIN - node_w) / (cols - 1) as f32).max(label_w + 40.0)
        }
        _ => col_gap,
    };
    let x0 = MARGIN;
    let mut rects = vec![Rect::NOTHING; n];
    // Order each column by where its flows come from.
    for c in 0..cols {
        if c > 0 {
            let mut keyed: Vec<(f32, usize)> = columns[c]
                .iter()
                .map(|&v| {
                    let (mut sum, mut w) = (0.0f32, 0.0f32);
                    for &(a, b, val) in &s.flows {
                        if b == v && rects[a].is_positive() {
                            sum += rects[a].center().y * val as f32;
                            w += val as f32;
                        }
                    }
                    (if w > 0.0 { sum / w } else { f32::MAX }, v)
                })
                .collect();
            keyed.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
            columns[c] = keyed.into_iter().map(|(_, v)| v).collect();
        }
        let total: f32 = columns[c]
            .iter()
            .map(|&v| (value[v] as f32 * scale).max(2.0))
            .sum::<f32>()
            + gap * columns[c].len().saturating_sub(1) as f32;
        let mut y = MARGIN + (height - total).max(0.0) / 2.0;
        let x = x0 + c as f32 * col_gap;
        for &v in &columns[c] {
            let h = (value[v] as f32 * scale).max(2.0);
            rects[v] = Rect::from_min_size(pos2(x, y), Vec2::new(node_w, h));
            y += h + gap;
        }
    }
    // Ribbons, stacked at each node in the order of the other ends.
    let mut out_at = vec![0f32; n];
    let mut in_at = vec![0f32; n];
    let mut flows: Vec<usize> = (0..s.flows.len()).collect();
    flows.sort_by(|&p, &q| {
        let (a, b) = (s.flows[p], s.flows[q]);
        rects[a.0]
            .top()
            .total_cmp(&rects[b.0].top())
            .then(rects[a.1].top().total_cmp(&rects[b.1].top()))
    });
    for k in flows {
        let (a, b, v) = s.flows[k];
        let h = v as f32 * scale;
        if h <= 0.0 {
            continue;
        }
        let (ra, rb) = (rects[a], rects[b]);
        let y0 = ra.top() + out_at[a];
        let y1 = rb.top() + in_at[b];
        out_at[a] += h;
        in_at[b] += h;
        let (xa, xb) = (ra.right(), rb.left());
        let mid = (xa + xb) / 2.0;
        let curve = |ya: f32, yb: f32| -> Vec<Pos2> {
            (0..=48)
                .map(|i| {
                    let t = i as f32 / 48.0;
                    let u = 1.0 - t;
                    let x = u * u * u * xa
                        + 3.0 * u * u * t * mid
                        + 3.0 * u * t * t * mid
                        + t * t * t * xb;
                    let y = u * u * u * ya
                        + 3.0 * u * u * t * ya
                        + 3.0 * u * t * t * yb
                        + t * t * t * yb;
                    pos2(x, y)
                })
                .collect()
        };
        let (top, bottom) = (curve(y0, y1), curve(y0 + h, y1 + h));
        match s.link_color {
            // A gradient as the source's colour giving way to the
            // target's, halfway.
            // fin-polish: a true gradient: 24 bands, each a step further
            // from the source's colour to the target's.
            LinkColor::Gradient => {
                for k in 0..24usize {
                    let range = 2 * k..2 * k + 3;
                    let t = (k as f32 / 23.0 * 255.0).round() as u8;
                    placed.shapes.push(
                        PlacedShape::new(ShapeKind::Band {
                            top: top[range.clone()].to_vec(),
                            bottom: bottom[range].to_vec(),
                        })
                        .fill(Tone::Blend((a % 8) as u8, (b % 8) as u8, t))
                        .back(),
                    );
                }
            }
            other => {
                let fill = match other {
                    LinkColor::Target => Tone::Faint((b % 8) as u8),
                    LinkColor::Fixed([r, g, bb]) => Tone::Rgb(r, g, bb, 110),
                    _ => Tone::Faint((a % 8) as u8),
                };
                placed.shapes.push(
                    PlacedShape::new(ShapeKind::Band { top, bottom })
                        .fill(fill)
                        .back(),
                );
            }
        }
    }
    for v in 0..n {
        let r = rects[v];
        placed.shapes.push(
            PlacedShape::new(ShapeKind::Rect {
                rect: r,
                radius: 1.5,
            })
            .fill(Tone::Series((v % 8) as u8)),
        );
        let label = if s.show_values {
            format!("{}  {}", s.nodes[v], short(value[v]))
        } else {
            s.nodes[v].clone()
        };
        let ls = measure(&label);
        let first = col[v] == 0 && cols > 1;
        let at = if first {
            pos2(r.left() - 8.0 - ls.x / 2.0, r.center().y)
        } else {
            pos2(r.right() + 8.0 + ls.x / 2.0, r.center().y)
        };
        placed
            .texts
            .push(PlacedText::new(label, at).color(Tone::Ink).ground());
    }
    let width = x0 + (cols - 1) as f32 * col_gap + node_w + MARGIN;
    fit(
        &mut placed,
        measure,
        Vec2::new(width, height + 2.0 * MARGIN),
    );
    placed
}

/// mm-polish: `pie.textPosition`.
pub(crate) fn configure_pie(p: &mut Pie, cfg: &super::config::Config) {
    if let Some(t) = cfg.number(&["pie.textPosition", "textPosition"]) {
        p.text_position = t.clamp(0.0, 1.0);
    }
}
/// mm-polish: `xyChart.chartOrientation`, `width` and `height`.
pub(crate) fn configure_xy(x: &mut XyChart, cfg: &super::config::Config) {
    if let Some(o) = cfg.get("xyChart.chartOrientation") {
        x.horizontal = o.trim() == "horizontal";
    }
    x.width = cfg.number(&["xyChart.width"]).or(x.width);
    x.height = cfg.number(&["xyChart.height"]).or(x.height);
}
/// mm-polish: `sankey.showValues` and `sankey.linkColor`.
pub(crate) fn configure_sankey(s: &mut Sankey, cfg: &super::config::Config) {
    if let Some(v) = cfg.flag(&["sankey.showValues"]) {
        s.show_values = v;
    }
    if let Some(c) = cfg.get("sankey.linkColor") {
        s.link_color = match c.trim() {
            "source" => LinkColor::Source,
            "target" => LinkColor::Target,
            "gradient" => LinkColor::Gradient,
            other => parse_color(other).map_or(LinkColor::Source, LinkColor::Fixed),
        };
    }
}
/// mm-polish: quadrant charts read no settings beyond the theme yet.
pub(crate) fn configure_quadrant(_q: &mut Quadrant, _cfg: &super::config::Config) {}
