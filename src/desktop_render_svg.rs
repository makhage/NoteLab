//! SVG pictures (render slice): a small subset of SVG read and drawn by
//! Note Lab itself, as egui triangles and lines. It understands paths,
//! rectangles, circles, ellipses, lines, polylines and polygons, solid
//! fills and strokes (with opacity and the fill rule), `viewBox`, nested
//! groups and transforms. Text, images, `<use>`, filters, masks, scripts and
//! anything that refers outside the file are ignored: nothing is run or
//! fetched. Gradients draw in their first colour.
//!
//! Bounded throughout: file size, elements, nesting, points, edges per
//! fill and triangles; a picture past a bound draws what fit.
use super::super::{egui, theme, Color32, Vec2};
use egui::{pos2, Pos2};
use std::{
    cell::RefCell,
    collections::HashMap,
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant, SystemTime},
};

pub(in crate::desktop) const MAX_BYTES: u64 = 2 * 1024 * 1024;
const MAX_ELEMENTS: usize = 20_000;
const MAX_DEPTH: usize = 64;
const MAX_POINTS: usize = 200_000;
const MAX_FILL_EDGES: usize = 8_000;
const MAX_TRIANGLES: usize = 400_000;
const MAX_INTERSECT_EDGES: usize = 1_500;
/// Bands (vertex and crossing heights) and band work per fill, at most.
const MAX_BANDS: usize = 20_000;
const MAX_BAND_WORK: usize = 4_000_000;

#[derive(Clone, Copy, Debug, PartialEq)]
struct Affine([f32; 6]);
impl Affine {
    const IDENTITY: Self = Self([1.0, 0.0, 0.0, 1.0, 0.0, 0.0]);
    fn then(self, inner: Affine) -> Affine {
        // self ∘ inner: apply inner first.
        let [a, b, c, d, e, f] = self.0;
        let [a2, b2, c2, d2, e2, f2] = inner.0;
        Affine([
            a * a2 + c * b2,
            b * a2 + d * b2,
            a * c2 + c * d2,
            b * c2 + d * d2,
            a * e2 + c * f2 + e,
            b * e2 + d * f2 + f,
        ])
    }
    fn apply(&self, p: Pos2) -> Pos2 {
        let [a, b, c, d, e, f] = self.0;
        pos2(a * p.x + c * p.y + e, b * p.x + d * p.y + f)
    }
    fn scale(&self) -> f32 {
        let [a, b, c, d, ..] = self.0;
        ((a * d - b * c).abs()).sqrt().max(1e-6)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Paint {
    None,
    Color(Color32),
    Current,
}
#[derive(Clone, Debug)]
struct Style {
    fill: Paint,
    stroke: Paint,
    stroke_width: f32,
    opacity: f32,
    fill_opacity: f32,
    stroke_opacity: f32,
    evenodd: bool,
    transform: Affine,
    hidden: bool,
}
impl Default for Style {
    fn default() -> Self {
        Self {
            fill: Paint::Color(Color32::BLACK),
            stroke: Paint::None,
            stroke_width: 1.0,
            opacity: 1.0,
            fill_opacity: 1.0,
            stroke_opacity: 1.0,
            evenodd: false,
            transform: Affine::IDENTITY,
            hidden: false,
        }
    }
}

/// What an SVG file draws, in its own (viewBox) units.
#[derive(Clone, Debug)]
pub(in crate::desktop) struct Drawing {
    /// The viewBox: origin and size.
    pub view: egui::Rect,
    /// Natural display size in points.
    pub size: Vec2,
    pub fills: Vec<(Vec<[Pos2; 3]>, Color32)>,
    pub strokes: Vec<(Vec<Pos2>, bool, f32, Color32)>,
    /// Elements skipped because they are outside the subset.
    pub skipped: usize,
}
impl Default for Drawing {
    fn default() -> Self {
        Self {
            view: egui::Rect::NOTHING,
            size: Vec2::ZERO,
            fills: Vec::new(),
            strokes: Vec::new(),
            skipped: 0,
        }
    }
}
impl Drawing {
    pub fn triangles(&self) -> usize {
        self.fills.iter().map(|(t, _)| t.len()).sum()
    }
}

// ---------------------------------------------------------------- parsing helpers

fn named(name: &str) -> Option<Color32> {
    let rgb = |r, g, b| Some(Color32::from_rgb(r, g, b));
    match name {
        "black" => rgb(0, 0, 0),
        "white" => rgb(255, 255, 255),
        "red" => rgb(255, 0, 0),
        "green" => rgb(0, 128, 0),
        "lime" => rgb(0, 255, 0),
        "blue" => rgb(0, 0, 255),
        "yellow" => rgb(255, 255, 0),
        "orange" => rgb(255, 165, 0),
        "purple" => rgb(128, 0, 128),
        "gray" | "grey" => rgb(128, 128, 128),
        "silver" => rgb(192, 192, 192),
        "maroon" => rgb(128, 0, 0),
        "navy" => rgb(0, 0, 128),
        "teal" => rgb(0, 128, 128),
        "olive" => rgb(128, 128, 0),
        "aqua" | "cyan" => rgb(0, 255, 255),
        "fuchsia" | "magenta" => rgb(255, 0, 255),
        "pink" => rgb(255, 192, 203),
        "brown" => rgb(165, 42, 42),
        "gold" => rgb(255, 215, 0),
        "darkgray" | "darkgrey" => rgb(169, 169, 169),
        "lightgray" | "lightgrey" => rgb(211, 211, 211),
        "darkblue" => rgb(0, 0, 139),
        "darkgreen" => rgb(0, 100, 0),
        "darkred" => rgb(139, 0, 0),
        "skyblue" => rgb(135, 206, 235),
        "steelblue" => rgb(70, 130, 180),
        "tomato" => rgb(255, 99, 71),
        "crimson" => rgb(220, 20, 60),
        "coral" => rgb(255, 127, 80),
        "indigo" => rgb(75, 0, 130),
        "violet" => rgb(238, 130, 238),
        "tan" => rgb(210, 180, 140),
        "beige" => rgb(245, 245, 220),
        "transparent" => Some(Color32::TRANSPARENT),
        _ => None,
    }
}
fn hex(h: &str) -> Option<Color32> {
    let v: Vec<u8> = h
        .chars()
        .map(|c| c.to_digit(16).map(|d| d as u8))
        .collect::<Option<_>>()?;
    match v.len() {
        3 => Some(Color32::from_rgb(v[0] * 17, v[1] * 17, v[2] * 17)),
        4 => Some(Color32::from_rgba_unmultiplied(
            v[0] * 17,
            v[1] * 17,
            v[2] * 17,
            v[3] * 17,
        )),
        6 => Some(Color32::from_rgb(
            v[0] * 16 + v[1],
            v[2] * 16 + v[3],
            v[4] * 16 + v[5],
        )),
        8 => Some(Color32::from_rgba_unmultiplied(
            v[0] * 16 + v[1],
            v[2] * 16 + v[3],
            v[4] * 16 + v[5],
            v[6] * 16 + v[7],
        )),
        _ => None,
    }
}
fn color(value: &str, gradients: &HashMap<String, Color32>) -> Option<Paint> {
    let v = value.trim();
    let lower = v.to_ascii_lowercase();
    if lower == "none" {
        return Some(Paint::None);
    }
    if lower == "currentcolor" {
        return Some(Paint::Current);
    }
    if let Some(h) = v.strip_prefix('#') {
        return hex(h).map(Paint::Color);
    }
    if let Some(inner) = lower
        .strip_prefix("rgb(")
        .or_else(|| lower.strip_prefix("rgba("))
        .and_then(|r| r.strip_suffix(')'))
    {
        let parts: Vec<f32> = inner
            .split([',', ' ', '/'])
            .filter(|p| !p.is_empty())
            .filter_map(|p| match p.strip_suffix('%') {
                Some(n) => n.parse::<f32>().ok().map(|x| x * 2.55),
                None => p.parse::<f32>().ok(),
            })
            .collect();
        if parts.len() >= 3 {
            let c = |x: f32| x.clamp(0.0, 255.0) as u8;
            let a = parts
                .get(3)
                .map_or(255, |&a| if a <= 1.0 { (a * 255.0) as u8 } else { c(a) });
            return Some(Paint::Color(Color32::from_rgba_unmultiplied(
                c(parts[0]),
                c(parts[1]),
                c(parts[2]),
                a,
            )));
        }
        return None;
    }
    if let Some(id) = v
        .strip_prefix("url(")
        .and_then(|r| r.split(')').next())
        .map(|r| r.trim().trim_matches(['\'', '"']).trim_start_matches('#'))
    {
        return Some(Paint::Color(
            gradients
                .get(id)
                .copied()
                .unwrap_or(Color32::from_rgb(128, 128, 128)),
        ));
    }
    named(&lower).map(Paint::Color)
}

/// Numbers in a list (`1.5,-2e3 .5.5`), bounded.
fn numbers(s: &str, max: usize) -> Vec<f32> {
    let mut out = Vec::new();
    let b = s.as_bytes();
    let mut i = 0;
    while i < b.len() && out.len() < max {
        let c = b[i];
        if c.is_ascii_digit() || matches!(c, b'-' | b'+' | b'.') {
            let start = i;
            i += 1;
            let mut dot = c == b'.';
            let mut exp = false;
            while i < b.len() {
                let d = b[i];
                if d.is_ascii_digit() {
                    i += 1;
                } else if d == b'.' && !dot && !exp {
                    dot = true;
                    i += 1;
                } else if (d == b'e' || d == b'E') && !exp {
                    exp = true;
                    i += 1;
                    if i < b.len() && matches!(b[i], b'-' | b'+') {
                        i += 1;
                    }
                } else {
                    break;
                }
            }
            if let Ok(v) = s[start..i].parse::<f32>() {
                if v.is_finite() {
                    out.push(v);
                }
            }
        } else {
            i += 1;
        }
    }
    out
}
fn length(value: Option<&str>) -> Option<f32> {
    let v = value?.trim();
    if v.ends_with('%') {
        return None;
    }
    let n = numbers(v, 1).first().copied()?;
    let scale = if v.ends_with("pt") {
        4.0 / 3.0
    } else if v.ends_with("em") {
        16.0
    } else if v.ends_with("in") {
        96.0
    } else if v.ends_with("cm") {
        37.8
    } else if v.ends_with("mm") {
        3.78
    } else {
        1.0
    };
    Some(n * scale).filter(|n| n.is_finite())
}
fn transform(value: &str) -> Affine {
    let mut t = Affine::IDENTITY;
    let mut rest = value;
    for _ in 0..32 {
        let Some(open) = rest.find('(') else {
            break;
        };
        let Some(close) = rest[open..].find(')').map(|c| open + c) else {
            break;
        };
        let name = rest[..open].trim().trim_start_matches(',').trim();
        let n = numbers(&rest[open + 1..close], 6);
        let get = |i: usize, d: f32| n.get(i).copied().unwrap_or(d);
        let m = match name {
            "matrix" if n.len() == 6 => Affine([n[0], n[1], n[2], n[3], n[4], n[5]]),
            "translate" => Affine([1.0, 0.0, 0.0, 1.0, get(0, 0.0), get(1, 0.0)]),
            "scale" => {
                let sx = get(0, 1.0);
                Affine([sx, 0.0, 0.0, get(1, sx), 0.0, 0.0])
            }
            "rotate" => {
                let (s, c) = get(0, 0.0).to_radians().sin_cos();
                let (cx, cy) = (get(1, 0.0), get(2, 0.0));
                let r = Affine([c, s, -s, c, 0.0, 0.0]);
                Affine([1.0, 0.0, 0.0, 1.0, cx, cy])
                    .then(r)
                    .then(Affine([1.0, 0.0, 0.0, 1.0, -cx, -cy]))
            }
            "skewX" => Affine([1.0, 0.0, get(0, 0.0).to_radians().tan(), 1.0, 0.0, 0.0]),
            "skewY" => Affine([1.0, get(0, 0.0).to_radians().tan(), 0.0, 1.0, 0.0, 0.0]),
            _ => Affine::IDENTITY,
        };
        t = t.then(m);
        rest = &rest[close + 1..];
    }
    t
}

// ---------------------------------------------------------------- path data

/// Subpaths (each a list of points and whether it is closed) of `d`.
fn path_data(d: &str, budget: &mut usize) -> Vec<(Vec<Pos2>, bool)> {
    let b = d.as_bytes();
    let mut out: Vec<(Vec<Pos2>, bool)> = Vec::new();
    let mut current: Vec<Pos2> = Vec::new();
    let mut pen = Pos2::ZERO;
    let mut start = Pos2::ZERO;
    let mut last_ctrl: Option<(u8, Pos2)> = None;
    let mut i = 0;
    let mut cmd = b'M';
    let push = |current: &mut Vec<Pos2>, p: Pos2, budget: &mut usize| {
        if *budget > 0 {
            *budget -= 1;
            current.push(p);
        }
    };
    let finish = |current: &mut Vec<Pos2>, out: &mut Vec<(Vec<Pos2>, bool)>, closed: bool| {
        if current.len() >= 2 {
            out.push((std::mem::take(current), closed));
        } else {
            current.clear();
        }
    };
    // Read numbers (and arc flags) after a command.
    let take = |i: &mut usize, flag: bool| -> Option<f32> {
        while *i < b.len() && (b[*i].is_ascii_whitespace() || b[*i] == b',') {
            *i += 1;
        }
        if *i >= b.len() {
            return None;
        }
        if flag && matches!(b[*i], b'0' | b'1') {
            *i += 1;
            return Some(f32::from(b[*i - 1] - b'0'));
        }
        let c = b[*i];
        if !(c.is_ascii_digit() || matches!(c, b'-' | b'+' | b'.')) {
            return None;
        }
        let start = *i;
        *i += 1;
        let (mut dot, mut exp) = (c == b'.', false);
        while *i < b.len() {
            let d = b[*i];
            if d.is_ascii_digit() {
                *i += 1;
            } else if d == b'.' && !dot && !exp {
                dot = true;
                *i += 1;
            } else if (d == b'e' || d == b'E') && !exp {
                exp = true;
                *i += 1;
                if *i < b.len() && matches!(b[*i], b'-' | b'+') {
                    *i += 1;
                }
            } else {
                break;
            }
        }
        d[start..*i].parse::<f32>().ok().filter(|v| v.is_finite())
    };
    let mut steps = 0usize;
    while i < b.len() && *budget > 0 {
        steps += 1;
        if steps > 1_000_000 {
            break;
        }
        while i < b.len() && (b[i].is_ascii_whitespace() || b[i] == b',') {
            i += 1;
        }
        if i >= b.len() {
            break;
        }
        if b[i].is_ascii_alphabetic() {
            cmd = b[i];
            i += 1;
            if matches!(cmd, b'Z' | b'z') {
                if !current.is_empty() {
                    let first = current[0];
                    push(&mut current, first, budget);
                }
                finish(&mut current, &mut out, true);
                pen = start;
                last_ctrl = None;
                continue;
            }
        }
        let rel = cmd.is_ascii_lowercase();
        let base = if rel { pen.to_vec2() } else { Vec2::ZERO };
        let before = i;
        match cmd.to_ascii_uppercase() {
            b'M' => {
                let (Some(x), Some(y)) = (take(&mut i, false), take(&mut i, false)) else {
                    break;
                };
                finish(&mut current, &mut out, false);
                pen = pos2(x, y) + base;
                start = pen;
                push(&mut current, pen, budget);
                // Further pairs are lines.
                cmd = if rel { b'l' } else { b'L' };
                last_ctrl = None;
            }
            b'L' => {
                let (Some(x), Some(y)) = (take(&mut i, false), take(&mut i, false)) else {
                    break;
                };
                pen = pos2(x, y) + base;
                push(&mut current, pen, budget);
                last_ctrl = None;
            }
            b'H' => {
                let Some(x) = take(&mut i, false) else { break };
                pen.x = x + base.x;
                push(&mut current, pen, budget);
                last_ctrl = None;
            }
            b'V' => {
                let Some(y) = take(&mut i, false) else { break };
                pen.y = y + base.y;
                push(&mut current, pen, budget);
                last_ctrl = None;
            }
            c @ (b'C' | b'S') => {
                let first = if c == b'C' {
                    let (Some(x1), Some(y1)) = (take(&mut i, false), take(&mut i, false)) else {
                        break;
                    };
                    pos2(x1, y1) + base
                } else {
                    match last_ctrl {
                        Some((b'C', p)) => pen + (pen - p),
                        _ => pen,
                    }
                };
                let (Some(x2), Some(y2), Some(x), Some(y)) = (
                    take(&mut i, false),
                    take(&mut i, false),
                    take(&mut i, false),
                    take(&mut i, false),
                ) else {
                    break;
                };
                let (c2, end) = (pos2(x2, y2) + base, pos2(x, y) + base);
                if current.is_empty() {
                    push(&mut current, pen, budget);
                }
                for k in 1..=12 {
                    let t = k as f32 / 12.0;
                    let u = 1.0 - t;
                    let p = pen.to_vec2() * (u * u * u)
                        + first.to_vec2() * (3.0 * u * u * t)
                        + c2.to_vec2() * (3.0 * u * t * t)
                        + end.to_vec2() * (t * t * t);
                    push(&mut current, p.to_pos2(), budget);
                }
                last_ctrl = Some((b'C', c2));
                pen = end;
            }
            c @ (b'Q' | b'T') => {
                let ctrl = if c == b'Q' {
                    let (Some(x1), Some(y1)) = (take(&mut i, false), take(&mut i, false)) else {
                        break;
                    };
                    pos2(x1, y1) + base
                } else {
                    match last_ctrl {
                        Some((b'Q', p)) => pen + (pen - p),
                        _ => pen,
                    }
                };
                let (Some(x), Some(y)) = (take(&mut i, false), take(&mut i, false)) else {
                    break;
                };
                let end = pos2(x, y) + base;
                if current.is_empty() {
                    push(&mut current, pen, budget);
                }
                for k in 1..=10 {
                    let t = k as f32 / 10.0;
                    let u = 1.0 - t;
                    let p = pen.to_vec2() * (u * u)
                        + ctrl.to_vec2() * (2.0 * u * t)
                        + end.to_vec2() * (t * t);
                    push(&mut current, p.to_pos2(), budget);
                }
                last_ctrl = Some((b'Q', ctrl));
                pen = end;
            }
            b'A' => {
                let (Some(rx), Some(ry), Some(rot), Some(large), Some(sweep), Some(x), Some(y)) = (
                    take(&mut i, false),
                    take(&mut i, false),
                    take(&mut i, false),
                    take(&mut i, true),
                    take(&mut i, true),
                    take(&mut i, false),
                    take(&mut i, false),
                ) else {
                    break;
                };
                let end = pos2(x, y) + base;
                if current.is_empty() {
                    push(&mut current, pen, budget);
                }
                for p in arc(pen, end, rx, ry, rot, large != 0.0, sweep != 0.0) {
                    push(&mut current, p, budget);
                }
                pen = end;
                last_ctrl = None;
            }
            _ => {
                // An unknown command: skip a character.
                i += 1;
            }
        }
        if i == before && !b.get(i).is_some_and(u8::is_ascii_alphabetic) {
            // Nothing read: stop rather than loop.
            break;
        }
    }
    finish(&mut current, &mut out, false);
    out
}

/// Points along an elliptical arc (SVG's endpoint form), end included.
fn arc(from: Pos2, to: Pos2, rx: f32, ry: f32, rot: f32, large: bool, sweep: bool) -> Vec<Pos2> {
    let (mut rx, mut ry) = (rx.abs(), ry.abs());
    if rx < 1e-6 || ry < 1e-6 || (from - to).length_sq() < 1e-12 {
        return vec![to];
    }
    let (s, c) = rot.to_radians().sin_cos();
    let d = (from - to) / 2.0;
    let x1 = c * d.x + s * d.y;
    let y1 = -s * d.x + c * d.y;
    let lambda = (x1 * x1) / (rx * rx) + (y1 * y1) / (ry * ry);
    if lambda > 1.0 {
        rx *= lambda.sqrt();
        ry *= lambda.sqrt();
    }
    let num = rx * rx * ry * ry - rx * rx * y1 * y1 - ry * ry * x1 * x1;
    let den = rx * rx * y1 * y1 + ry * ry * x1 * x1;
    let mut k = (num / den.max(1e-12)).max(0.0).sqrt();
    if large == sweep {
        k = -k;
    }
    let cx1 = k * rx * y1 / ry;
    let cy1 = -k * ry * x1 / rx;
    let mid = (from.to_vec2() + to.to_vec2()) / 2.0;
    let center = pos2(c * cx1 - s * cy1 + mid.x, s * cx1 + c * cy1 + mid.y);
    let angle = |ux: f32, uy: f32, vx: f32, vy: f32| {
        let a = (ux * vy - uy * vx).atan2(ux * vx + uy * vy);
        if a.is_finite() {
            a
        } else {
            0.0
        }
    };
    let theta = angle(1.0, 0.0, (x1 - cx1) / rx, (y1 - cy1) / ry);
    let mut delta = angle(
        (x1 - cx1) / rx,
        (y1 - cy1) / ry,
        (-x1 - cx1) / rx,
        (-y1 - cy1) / ry,
    );
    if !sweep && delta > 0.0 {
        delta -= std::f32::consts::TAU;
    } else if sweep && delta < 0.0 {
        delta += std::f32::consts::TAU;
    }
    let steps = ((delta.abs() / 0.17).ceil() as usize).clamp(2, 64);
    let mut out = Vec::with_capacity(steps);
    for k in 1..=steps {
        let t = theta + delta * k as f32 / steps as f32;
        let (st, ct) = t.sin_cos();
        out.push(pos2(
            center.x + c * rx * ct - s * ry * st,
            center.y + s * rx * ct + c * ry * st,
        ));
    }
    if let Some(last) = out.last_mut() {
        *last = to;
    }
    out
}

fn ellipse(cx: f32, cy: f32, rx: f32, ry: f32) -> Vec<Pos2> {
    let steps = 48;
    (0..=steps)
        .map(|k| {
            let t = std::f32::consts::TAU * k as f32 / steps as f32;
            pos2(cx + rx * t.cos(), cy + ry * t.sin())
        })
        .collect()
}

// ---------------------------------------------------------------- filling

/// Triangles covering `polygons` under the fill rule: the plane is cut into
/// horizontal bands at every vertex and crossing, and each band's inside
/// spans become trapezoids.
pub(in crate::desktop) fn fill(polygons: &[Vec<Pos2>], evenodd: bool) -> Vec<[Pos2; 3]> {
    let mut edges: Vec<(Pos2, Pos2, i32)> = Vec::new();
    for poly in polygons {
        let n = poly.len();
        if n < 3 {
            continue;
        }
        for k in 0..n {
            let (a, b) = (poly[k], poly[(k + 1) % n]);
            if !(a.x.is_finite() && a.y.is_finite() && b.x.is_finite() && b.y.is_finite()) {
                continue;
            }
            if (a.y - b.y).abs() < 1e-7 {
                continue;
            }
            if a.y < b.y {
                edges.push((a, b, 1));
            } else {
                edges.push((b, a, -1));
            }
            if edges.len() > MAX_FILL_EDGES {
                return Vec::new();
            }
        }
    }
    if edges.is_empty() {
        return Vec::new();
    }
    let mut ys: Vec<f32> = edges.iter().flat_map(|e| [e.0.y, e.1.y]).collect();
    if edges.len() <= MAX_INTERSECT_EDGES {
        for i in 0..edges.len() {
            for j in i + 1..edges.len() {
                let (a, b) = (edges[i], edges[j]);
                let lo = a.0.y.max(b.0.y);
                let hi = a.1.y.min(b.1.y);
                if lo >= hi {
                    continue;
                }
                let x = |e: (Pos2, Pos2, i32), y: f32| {
                    e.0.x + (e.1.x - e.0.x) * (y - e.0.y) / (e.1.y - e.0.y)
                };
                let (d0, d1) = (x(a, lo) - x(b, lo), x(a, hi) - x(b, hi));
                if d0 * d1 < 0.0 {
                    let t = d0 / (d0 - d1);
                    ys.push(lo + (hi - lo) * t);
                }
                if ys.len() > MAX_BANDS * 2 {
                    return Vec::new();
                }
            }
        }
    }
    ys.sort_by(f32::total_cmp);
    ys.dedup_by(|a, b| (*a - *b).abs() < 1e-5);
    if ys.len() > MAX_BANDS {
        return Vec::new();
    }
    let mut work = 0usize;
    edges.sort_by(|a, b| a.0.y.total_cmp(&b.0.y));
    let mut out = Vec::new();
    let mut next = 0;
    let mut active: Vec<usize> = Vec::new();
    let mut crossings: Vec<(f32, f32, f32, i32)> = Vec::new();
    for w in ys.windows(2) {
        let (y0, y1) = (w[0], w[1]);
        if y1 - y0 < 1e-6 {
            continue;
        }
        let mid = (y0 + y1) / 2.0;
        while next < edges.len() && edges[next].0.y <= mid {
            active.push(next);
            next += 1;
        }
        active.retain(|&k| edges[k].1.y > mid);
        crossings.clear();
        work += active.len();
        if work > MAX_BAND_WORK {
            return out;
        }
        for &k in &active {
            let e = edges[k];
            if e.0.y > mid {
                continue;
            }
            let x = |y: f32| e.0.x + (e.1.x - e.0.x) * (y - e.0.y) / (e.1.y - e.0.y);
            crossings.push((x(mid), x(y0), x(y1), e.2));
        }
        crossings.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut winding = 0;
        let mut left: Option<(f32, f32)> = None;
        for &(_, x0, x1, dir) in &crossings {
            let was = if evenodd {
                winding % 2 != 0
            } else {
                winding != 0
            };
            winding += dir;
            let now = if evenodd {
                winding % 2 != 0
            } else {
                winding != 0
            };
            match (was, now) {
                (false, true) => left = Some((x0, x1)),
                (true, false) => {
                    if let Some((l0, l1)) = left.take() {
                        let (a, b, c, d) = (pos2(l0, y0), pos2(x0, y0), pos2(x1, y1), pos2(l1, y1));
                        out.push([a, b, c]);
                        out.push([a, c, d]);
                        if out.len() > MAX_TRIANGLES {
                            return out;
                        }
                    }
                }
                _ => {}
            }
        }
    }
    out
}

// ---------------------------------------------------------------- the document

struct Tag<'a> {
    name: &'a str,
    attrs: Vec<(&'a str, &'a str)>,
    closing: bool,
    empty: bool,
}
fn tags(source: &str) -> impl Iterator<Item = Tag<'_>> {
    let mut rest = source;
    std::iter::from_fn(move || loop {
        let open = rest.find('<')?;
        rest = &rest[open..];
        for (start, end) in [
            ("<!--", "-->"),
            ("<![CDATA[", "]]>"),
            ("<?", "?>"),
            ("<!", ">"),
        ] {
            if rest.starts_with(start) {
                let skip = rest.find(end).map_or(rest.len(), |p| p + end.len());
                rest = &rest[skip..];
                break;
            }
        }
        if !rest.starts_with('<') || rest.starts_with("<!") || rest.starts_with("<?") {
            continue;
        }
        // The tag's end, respecting quoted attribute values.
        let b = rest.as_bytes();
        let mut i = 1;
        let mut quote = 0u8;
        while i < b.len() {
            match b[i] {
                q @ (b'"' | b'\'') if quote == 0 => quote = q,
                q if q == quote => quote = 0,
                b'>' if quote == 0 => break,
                _ => {}
            }
            i += 1;
        }
        let inner = &rest[1..i.min(rest.len())];
        rest = &rest[(i + 1).min(rest.len())..];
        let closing = inner.starts_with('/');
        let empty = inner.ends_with('/');
        let inner = inner.trim_start_matches('/').trim_end_matches('/');
        let name_end = inner
            .find(|c: char| c.is_whitespace())
            .unwrap_or(inner.len());
        let name = &inner[..name_end];
        let mut attrs = Vec::new();
        let mut a = &inner[name_end..];
        while attrs.len() < 64 {
            a = a.trim_start();
            let Some(eq) = a.find('=') else { break };
            let key = a[..eq].trim();
            let after = a[eq + 1..].trim_start();
            let Some(q) = after.chars().next().filter(|c| *c == '"' || *c == '\'') else {
                break;
            };
            let Some(close) = after[1..].find(q) else {
                break;
            };
            attrs.push((key, &after[1..1 + close]));
            a = &after[close + 2..];
        }
        // Drop the namespace prefix (`svg:rect`).
        let name = name.rsplit(':').next().unwrap_or(name);
        return Some(Tag {
            name,
            attrs,
            closing,
            empty,
        });
    })
}

/// Read an SVG document into a drawing. `current` is the colour of
/// `currentColor`.
pub(in crate::desktop) fn parse(source: &str, current: Color32) -> Result<Drawing, String> {
    if !source.contains("<svg") {
        return Err("this file is not an SVG picture".into());
    }
    // Gradients: their first stop colour.
    let mut gradients: HashMap<String, Color32> = HashMap::new();
    let mut in_gradient: Option<String> = None;
    for tag in tags(source).take(MAX_ELEMENTS * 2) {
        match (tag.name, tag.closing) {
            ("linearGradient" | "radialGradient", false) => {
                let id = tag
                    .attrs
                    .iter()
                    .find(|(k, _)| *k == "id")
                    .map(|(_, v)| v.to_string());
                in_gradient = id.filter(|_| !tag.empty);
            }
            ("linearGradient" | "radialGradient", true) => in_gradient = None,
            ("stop", false) => {
                if let Some(id) = &in_gradient {
                    if !gradients.contains_key(id) {
                        let mut value = tag
                            .attrs
                            .iter()
                            .find(|(k, _)| *k == "stop-color")
                            .map(|(_, v)| v.to_string());
                        if let Some(style) = tag.attrs.iter().find(|(k, _)| *k == "style") {
                            for decl in style.1.split(';') {
                                if let Some((k, v)) = decl.split_once(':') {
                                    if k.trim() == "stop-color" {
                                        value = Some(v.trim().to_owned());
                                    }
                                }
                            }
                        }
                        if let Some(Paint::Color(c)) =
                            value.and_then(|v| color(&v, &HashMap::new()))
                        {
                            gradients.insert(id.clone(), c);
                        }
                    }
                }
            }
            _ => {}
        }
    }
    let mut drawing = Drawing::default();
    let mut stack: Vec<Style> = vec![Style::default()];
    let mut skip_depth = 0usize;
    let mut root_seen = false;
    let mut budget = MAX_POINTS;
    let mut elements = 0usize;
    for tag in tags(source) {
        elements += 1;
        if elements > MAX_ELEMENTS {
            break;
        }
        if skip_depth > 0 {
            if !tag.empty {
                if tag.closing {
                    skip_depth -= 1;
                } else {
                    skip_depth += 1;
                }
            }
            continue;
        }
        if tag.closing {
            if matches!(tag.name, "svg" | "g" | "a" | "switch") && stack.len() > 1 {
                stack.pop();
            }
            continue;
        }
        let attr = |name: &str| tag.attrs.iter().find(|(k, _)| *k == name).map(|(_, v)| *v);
        // This element's style, from its parent's.
        let parent = stack.last().cloned().unwrap_or_default();
        let mut style = parent.clone();
        style.opacity = 1.0;
        let mut declarations: Vec<(&str, &str)> = tag.attrs.clone();
        if let Some(css) = attr("style") {
            for decl in css.split(';') {
                if let Some((k, v)) = decl.split_once(':') {
                    declarations.push((k.trim(), v.trim()));
                }
            }
        }
        for (k, v) in declarations {
            match k {
                "fill" => {
                    if let Some(p) = color(v, &gradients) {
                        style.fill = p;
                    }
                }
                "stroke" => {
                    if let Some(p) = color(v, &gradients) {
                        style.stroke = p;
                    }
                }
                "stroke-width" => {
                    if let Some(w) = length(Some(v)) {
                        style.stroke_width = w.clamp(0.0, 1000.0);
                    }
                }
                "opacity" => {
                    style.opacity = numbers(v, 1)
                        .first()
                        .copied()
                        .unwrap_or(1.0)
                        .clamp(0.0, 1.0)
                }
                "fill-opacity" => {
                    style.fill_opacity = numbers(v, 1)
                        .first()
                        .copied()
                        .unwrap_or(1.0)
                        .clamp(0.0, 1.0)
                }
                "stroke-opacity" => {
                    style.stroke_opacity = numbers(v, 1)
                        .first()
                        .copied()
                        .unwrap_or(1.0)
                        .clamp(0.0, 1.0)
                }
                "fill-rule" => style.evenodd = v.trim() == "evenodd",
                "display" if v.trim() == "none" => style.hidden = true,
                "visibility" if v.trim() == "hidden" => style.hidden = true,
                _ => {}
            }
        }
        // Opacity multiplies down the tree.
        style.opacity *= parent.opacity;
        if let Some(t) = attr("transform") {
            style.transform = parent.transform.then(transform(t));
        }
        let geometry: Option<Vec<(Vec<Pos2>, bool)>> = match tag.name {
            "svg" if !root_seen => {
                root_seen = true;
                let view = attr("viewBox")
                    .map(|v| numbers(v, 4))
                    .filter(|n| n.len() == 4);
                let w = length(attr("width"));
                let h = length(attr("height"));
                let (vx, vy, vw, vh) = match &view {
                    Some(n) if n[2] > 0.0 && n[3] > 0.0 => (n[0], n[1], n[2], n[3]),
                    _ => (
                        0.0,
                        0.0,
                        w.unwrap_or(300.0).max(1.0),
                        h.unwrap_or(150.0).max(1.0),
                    ),
                };
                drawing.view = egui::Rect::from_min_size(pos2(vx, vy), Vec2::new(vw, vh));
                let size = match (w, h) {
                    (Some(w), Some(h)) => Vec2::new(w, h),
                    (Some(w), None) => Vec2::new(w, w * vh / vw),
                    (None, Some(h)) => Vec2::new(h * vw / vh, h),
                    (None, None) => Vec2::new(vw, vh),
                };
                drawing.size = Vec2::new(size.x.clamp(1.0, 8192.0), size.y.clamp(1.0, 8192.0));
                if !tag.empty {
                    stack.push(style);
                }
                continue;
            }
            "svg" | "g" | "a" | "switch" => {
                if !tag.empty && stack.len() < MAX_DEPTH {
                    stack.push(style);
                } else if !tag.empty {
                    skip_depth = 1;
                }
                continue;
            }
            "path" => attr("d").map(|d| path_data(d, &mut budget)),
            "rect" => {
                let n = |k| length(attr(k)).unwrap_or(0.0);
                let (x, y, w, h) = (n("x"), n("y"), n("width"), n("height"));
                let rx = length(attr("rx")).or(length(attr("ry"))).unwrap_or(0.0);
                let ry = length(attr("ry")).unwrap_or(rx);
                let (rx, ry) = (rx.min(w / 2.0).max(0.0), ry.min(h / 2.0).max(0.0));
                (w > 0.0 && h > 0.0).then(|| {
                    if rx > 0.0 && ry > 0.0 {
                        let mut pts = Vec::new();
                        let corners = [
                            (x + w - rx, y + ry, -90.0f32),
                            (x + w - rx, y + h - ry, 0.0),
                            (x + rx, y + h - ry, 90.0),
                            (x + rx, y + ry, 180.0),
                        ];
                        for (cx, cy, start) in corners {
                            for k in 0..=6 {
                                let t = (start + 15.0 * k as f32).to_radians();
                                pts.push(pos2(cx + rx * t.cos(), cy + ry * t.sin()));
                            }
                        }
                        vec![(pts, true)]
                    } else {
                        vec![(
                            vec![
                                pos2(x, y),
                                pos2(x + w, y),
                                pos2(x + w, y + h),
                                pos2(x, y + h),
                            ],
                            true,
                        )]
                    }
                })
            }
            "circle" | "ellipse" => {
                let n = |k| length(attr(k)).unwrap_or(0.0);
                let (rx, ry) = if tag.name == "circle" {
                    (n("r"), n("r"))
                } else {
                    (n("rx"), n("ry"))
                };
                (rx > 0.0 && ry > 0.0).then(|| vec![(ellipse(n("cx"), n("cy"), rx, ry), true)])
            }
            "line" => {
                let n = |k| length(attr(k)).unwrap_or(0.0);
                Some(vec![(
                    vec![pos2(n("x1"), n("y1")), pos2(n("x2"), n("y2"))],
                    false,
                )])
            }
            "polyline" | "polygon" => attr("points").map(|p| {
                let v = numbers(p, 20_000);
                let pts: Vec<Pos2> = v.chunks_exact(2).map(|c| pos2(c[0], c[1])).collect();
                vec![(pts, tag.name == "polygon")]
            }),
            _ => {
                if !tag.empty {
                    skip_depth = 1;
                }
                drawing.skipped += 1;
                continue;
            }
        };
        if style.hidden {
            continue;
        }
        let Some(subpaths) = geometry else {
            continue;
        };
        let t = style.transform;
        let subpaths: Vec<(Vec<Pos2>, bool)> = subpaths
            .into_iter()
            .map(|(pts, closed)| (pts.into_iter().map(|p| t.apply(p)).collect(), closed))
            .collect();
        let resolve = |p: Paint, alpha: f32| -> Option<Color32> {
            let c = match p {
                Paint::None => return None,
                Paint::Color(c) => c,
                Paint::Current => current,
            };
            let a = (f32::from(c.a()) * alpha * style.opacity)
                .round()
                .clamp(0.0, 255.0) as u8;
            (a > 0).then(|| Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), a))
        };
        let is_line = matches!(tag.name, "line" | "polyline");
        if !is_line {
            if let Some(c) = resolve(style.fill, style.fill_opacity) {
                let polys: Vec<Vec<Pos2>> = subpaths
                    .iter()
                    .filter(|(p, _)| p.len() >= 3)
                    .map(|(p, _)| p.clone())
                    .collect();
                let tris = fill(&polys, style.evenodd);
                if !tris.is_empty() && drawing.triangles() + tris.len() <= MAX_TRIANGLES {
                    drawing.fills.push((tris, c));
                }
            }
        }
        if let Some(c) = resolve(style.stroke, style.stroke_opacity) {
            let width = style.stroke_width * t.scale();
            if width > 0.0 {
                for (pts, closed) in subpaths {
                    if pts.len() >= 2 {
                        drawing.strokes.push((pts, closed, width, c));
                    }
                }
            }
        }
    }
    if !root_seen {
        return Err("this file has no <svg> element".into());
    }
    Ok(drawing)
}

// ---------------------------------------------------------------- drawing

type Key = (PathBuf, Option<SystemTime>, u64, bool);
thread_local! {
    static CACHE: RefCell<HashMap<PathBuf, (Key, Instant, Result<Arc<Drawing>, String>)>> =
        RefCell::new(HashMap::new());
}
fn load(path: &Path) -> Result<Arc<Drawing>, String> {
    let meta = std::fs::symlink_metadata(path).map_err(|e| e.to_string())?;
    let key: Key = (
        path.to_path_buf(),
        meta.modified().ok(),
        meta.len(),
        theme::dark(),
    );
    let hit = CACHE.with(|c| {
        c.borrow().get(path).and_then(|(k, at, r)| {
            (*k == key || at.elapsed() < Duration::from_secs(1)).then(|| r.clone())
        })
    });
    if let Some(r) = hit {
        return r;
    }
    let result = if meta.len() > MAX_BYTES {
        Err("it is larger than 2 MiB".to_owned())
    } else {
        std::fs::read(path)
            .map_err(|e| e.to_string())
            .and_then(|b| String::from_utf8(b).map_err(|_| "it is not UTF-8 text".to_owned()))
            .and_then(|s| parse(&s, theme::ink()))
            .map(Arc::new)
    };
    CACHE.with(|c| {
        let mut c = c.borrow_mut();
        if c.len() >= 64 {
            c.clear();
        }
        c.insert(path.to_path_buf(), (key, Instant::now(), result.clone()));
    });
    result
}

/// Paint `drawing` into `rect` (the whole viewBox).
pub(in crate::desktop) fn paint(painter: &egui::Painter, drawing: &Drawing, rect: egui::Rect) {
    let view = drawing.view;
    if view.width() <= 0.0 || view.height() <= 0.0 {
        return;
    }
    let sx = rect.width() / view.width();
    let sy = rect.height() / view.height();
    let s = sx.min(sy);
    let offset =
        rect.min.to_vec2() + (rect.size() - view.size() * s) / 2.0 - view.min.to_vec2() * s;
    let map = |p: Pos2| pos2(p.x * s, p.y * s) + offset;
    for (tris, color) in &drawing.fills {
        let mut mesh = egui::Mesh::default();
        for t in tris {
            let base = mesh.vertices.len() as u32;
            for p in t {
                mesh.colored_vertex(map(*p), *color);
            }
            mesh.add_triangle(base, base + 1, base + 2);
            if mesh.vertices.len() > 60_000 {
                painter.add(egui::Shape::mesh(std::mem::take(&mut mesh)));
            }
        }
        if !mesh.is_empty() {
            painter.add(egui::Shape::mesh(mesh));
        }
    }
    for (pts, closed, width, color) in &drawing.strokes {
        let points: Vec<Pos2> = pts.iter().map(|&p| map(p)).collect();
        let stroke = egui::Stroke::new((width * s).max(0.5), *color);
        if *closed {
            painter.add(egui::Shape::closed_line(points, stroke));
        } else {
            painter.add(egui::Shape::line(points, stroke));
        }
    }
}

/// Draw an SVG picture at `path` in the reading column (requested width, or
/// its own, never wider than the column). An error names why it cannot.
pub(in crate::desktop) fn show(
    ui: &mut egui::Ui,
    image: &super::super::images::ImageRef,
    path: &Path,
) -> Result<egui::Response, String> {
    let drawing = load(path)?;
    let available = ui.available_width().max(16.0);
    let natural = drawing.size;
    let width = image
        .width
        .map_or(natural.x, |w| w as f32)
        .min(available)
        .max(1.0);
    let size = Vec2::new(width, width * natural.y / natural.x.max(1.0));
    let (rect, response) = ui.allocate_exact_size(size, egui::Sense::click());
    if ui.is_rect_visible(rect) {
        paint(&ui.painter_at(rect), &drawing, rect);
    }
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Image, true, &image.alt));
    Ok(response)
}
