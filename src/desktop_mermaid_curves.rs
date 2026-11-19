//! Edge curves (fin-polish): the twelve d3 curve names Mermaid accepts
//! (`flowchart.curve`, an edge's `curve`), drawn from an edge's waypoints:
//! interpolating splines (cardinal, Catmull–Rom, natural, monotone), the
//! approximating B-spline (basis), bumps with level or upright tangents, and
//! the three steps. Every curve keeps the end points where they are, so
//! arrowheads stay on node borders. Output is bounded (16 samples a span).
use super::egui::{pos2, Pos2, Vec2};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    Basis,
    BumpX,
    BumpY,
    Cardinal,
    CatmullRom,
    Linear,
    MonotoneX,
    MonotoneY,
    Natural,
    Step,
    StepAfter,
    StepBefore,
}
impl Kind {
    pub(crate) fn named(name: &str) -> Option<Kind> {
        Some(match name.trim().trim_matches(['"', '\'']) {
            "basis" => Kind::Basis,
            "bumpX" => Kind::BumpX,
            "bumpY" => Kind::BumpY,
            "cardinal" => Kind::Cardinal,
            "catmullRom" => Kind::CatmullRom,
            "linear" => Kind::Linear,
            "monotoneX" => Kind::MonotoneX,
            "monotoneY" => Kind::MonotoneY,
            "natural" => Kind::Natural,
            "step" => Kind::Step,
            "stepAfter" => Kind::StepAfter,
            "stepBefore" => Kind::StepBefore,
            _ => return None,
        })
    }
}

const STEPS: usize = 16;

fn cubic(p0: Pos2, c1: Pos2, c2: Pos2, p3: Pos2, out: &mut Vec<Pos2>) {
    for i in 1..=STEPS {
        let t = i as f32 / STEPS as f32;
        let u = 1.0 - t;
        let p = p0.to_vec2() * (u * u * u)
            + c1.to_vec2() * (3.0 * u * u * t)
            + c2.to_vec2() * (3.0 * u * t * t)
            + p3.to_vec2() * (t * t * t);
        out.push(p.to_pos2());
    }
}

/// Hermite spans through `p` with tangents `m` (per point).
fn hermite(p: &[Pos2], m: &[Vec2], out: &mut Vec<Pos2>) {
    for i in 0..p.len() - 1 {
        let (a, b) = (p[i], p[i + 1]);
        cubic(a, a + m[i] / 3.0, b - m[i + 1] / 3.0, b, out);
    }
}

/// Monotone tangents along one axis (Fritsch–Carlson), as d3's
/// `monotoneX`/`monotoneY`; falls back to cardinal tangents when the points
/// do not run one way along it.
fn monotone(p: &[Pos2], along_x: bool) -> Option<Vec<Vec2>> {
    let n = p.len();
    let key = |q: Pos2| if along_x { (q.x, q.y) } else { (q.y, q.x) };
    let dir = (key(p[n - 1]).0 - key(p[0]).0).signum();
    if dir == 0.0 {
        return None;
    }
    let mut d = Vec::with_capacity(n - 1);
    for w in p.windows(2) {
        let (x0, y0) = key(w[0]);
        let (x1, y1) = key(w[1]);
        let h = x1 - x0;
        if h * dir <= 1e-3 {
            return None;
        }
        d.push((h, (y1 - y0) / h));
    }
    let mut s = vec![0f32; n];
    s[0] = d[0].1;
    s[n - 1] = d[n - 2].1;
    for i in 1..n - 1 {
        let (a, b) = (d[i - 1].1, d[i].1);
        s[i] = if a * b <= 0.0 {
            0.0
        } else {
            2.0 / (1.0 / a + 1.0 / b)
        };
    }
    Some(
        (0..n)
            .map(|i| {
                let h = if i + 1 < n { d[i].0 } else { d[i - 1].0 };
                let (dx, dy) = (h, s[i] * h);
                if along_x {
                    Vec2::new(dx, dy)
                } else {
                    Vec2::new(dy, dx)
                }
            })
            .collect(),
    )
}

/// The edge's line under `kind`, from its waypoints.
pub(crate) fn draw(kind: Kind, points: &[Pos2]) -> Vec<Pos2> {
    let p: Vec<Pos2> = points.iter().copied().take(400).collect();
    let n = p.len();
    if n < 2 {
        return p;
    }
    let mut out = vec![p[0]];
    match kind {
        Kind::Linear => out.extend_from_slice(&p[1..]),
        Kind::Step | Kind::StepAfter | Kind::StepBefore => {
            for w in p.windows(2) {
                let (a, b) = (w[0], w[1]);
                match kind {
                    Kind::StepAfter => out.push(pos2(b.x, a.y)),
                    Kind::StepBefore => out.push(pos2(a.x, b.y)),
                    _ => {
                        let mx = (a.x + b.x) / 2.0;
                        out.push(pos2(mx, a.y));
                        out.push(pos2(mx, b.y));
                    }
                }
                out.push(b);
            }
        }
        Kind::BumpX | Kind::BumpY => {
            for w in p.windows(2) {
                let (a, b) = (w[0], w[1]);
                let (c1, c2) = if kind == Kind::BumpX {
                    let mx = (a.x + b.x) / 2.0;
                    (pos2(mx, a.y), pos2(mx, b.y))
                } else {
                    let my = (a.y + b.y) / 2.0;
                    (pos2(a.x, my), pos2(b.x, my))
                };
                cubic(a, c1, c2, b, &mut out);
            }
        }
        Kind::Basis => {
            // A uniform cubic B-spline with the ends clamped (d3's basis).
            let mut q = vec![p[0], p[0]];
            q.extend_from_slice(&p);
            q.push(p[n - 1]);
            q.push(p[n - 1]);
            for i in 0..q.len() - 3 {
                let (a, b, c, d) = (q[i], q[i + 1], q[i + 2], q[i + 3]);
                let (a, b, c, d) = (a.to_vec2(), b.to_vec2(), c.to_vec2(), d.to_vec2());
                let s = (a + b * 4.0 + c) / 6.0;
                let e = (b + c * 4.0 + d) / 6.0;
                let c1 = (b * 2.0 + c) / 3.0;
                let c2 = (b + c * 2.0) / 3.0;
                if i == 0 {
                    out[0] = s.to_pos2();
                }
                cubic(
                    s.to_pos2(),
                    c1.to_pos2(),
                    c2.to_pos2(),
                    e.to_pos2(),
                    &mut out,
                );
            }
            out[0] = p[0];
            if let Some(last) = out.last_mut() {
                *last = p[n - 1];
            }
        }
        Kind::Cardinal | Kind::CatmullRom => {
            // Cardinal with tension 0 (d3's default); Catmull–Rom uses the
            // same tangents with centripetal spacing at uneven gaps.
            let m: Vec<Vec2> = (0..n)
                .map(|i| {
                    let a = p[i.saturating_sub(1)];
                    let b = p[(i + 1).min(n - 1)];
                    let span = if i == 0 || i == n - 1 { 1.0 } else { 0.5 };
                    let mut t = (b - a) * span;
                    if kind == Kind::CatmullRom && i > 0 && i + 1 < n {
                        let (l0, l1) = ((p[i] - a).length(), (b - p[i]).length());
                        let k = (2.0 * l0.min(l1) / (l0 + l1).max(1e-3)).sqrt();
                        t *= k;
                    }
                    t
                })
                .collect();
            hermite(&p, &m, &mut out);
        }
        Kind::Natural => {
            // A natural cubic spline in each axis (second derivative zero at
            // the ends), through every point.
            let solve = |v: &[f32]| -> Vec<f32> {
                // One control point per span: `n` spans for `n + 1` points.
                let n = v.len() - 1;
                let mut a = vec![0f32; n];
                let mut b = vec![0f32; n];
                let mut c = vec![0f32; n];
                let mut r = vec![0f32; n];
                b[0] = 2.0;
                c[0] = 1.0;
                r[0] = v[0] + 2.0 * v[1];
                for i in 1..n - 1 {
                    a[i] = 1.0;
                    b[i] = 4.0;
                    c[i] = 1.0;
                    r[i] = 4.0 * v[i] + 2.0 * v[i + 1];
                }
                a[n - 1] = 2.0;
                b[n - 1] = 7.0;
                r[n - 1] = 8.0 * v[n - 1] + v[n];
                for i in 1..n {
                    let m = a[i] / b[i - 1];
                    b[i] -= m * c[i - 1];
                    r[i] -= m * r[i - 1];
                }
                let mut x = vec![0f32; n];
                x[n - 1] = r[n - 1] / b[n - 1];
                for i in (0..n - 1).rev() {
                    x[i] = (r[i] - c[i] * x[i + 1]) / b[i];
                }
                x
            };
            if n == 2 {
                out.push(p[1]);
            } else {
                let xs: Vec<f32> = p.iter().map(|q| q.x).collect();
                let ys: Vec<f32> = p.iter().map(|q| q.y).collect();
                let (ax, ay) = (solve(&xs), solve(&ys));
                for i in 0..n - 1 {
                    let c1 = pos2(ax[i], ay[i]);
                    let c2 = if i + 1 < n - 1 {
                        pos2(2.0 * xs[i + 1] - ax[i + 1], 2.0 * ys[i + 1] - ay[i + 1])
                    } else {
                        pos2((xs[n - 1] + ax[n - 2]) / 2.0, (ys[n - 1] + ay[n - 2]) / 2.0)
                    };
                    cubic(p[i], c1, c2, p[i + 1], &mut out);
                }
            }
        }
        Kind::MonotoneX | Kind::MonotoneY => match monotone(&p, kind == Kind::MonotoneX) {
            Some(m) => hermite(&p, &m, &mut out),
            None => return draw(Kind::Cardinal, &p),
        },
    }
    out.dedup_by(|a, b| (*a - *b).length_sq() < 0.01);
    out.iter_mut().for_each(|q| {
        if !q.x.is_finite() || !q.y.is_finite() {
            *q = p[0];
        }
    });
    // The ends stay exactly where they were.
    if let Some(first) = out.first_mut() {
        *first = p[0];
    }
    if out.len() < 2 {
        out.push(p[n - 1]);
    } else if let Some(last) = out.last_mut() {
        *last = p[n - 1];
    }
    out
}
