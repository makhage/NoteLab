//! Flowchart node shapes (mm-polish): the whole `@{ shape: … }` catalogue
//! of the Mermaid docs, by every name and alias, each drawn with original
//! geometry over the node's box: its size for a label, its outline as
//! shapes, and where its label goes. The older bracket forms (`[(db)]`,
//! `[[sub]]`, `>odd]` …) map onto the same shapes.
use super::egui::{pos2, Pos2, Rect, Vec2};
use super::{Dir, PlacedShape, Shape, ShapeKind, Tone, Variant, FONT};
use std::f32::consts::{PI, TAU};

/// A shape name or alias (any case) as the box shape layouts route to and
/// the variant drawn over it.
pub(crate) fn named(name: &str) -> Option<(Shape, Variant)> {
    use Variant as V;
    let n = name.trim().trim_matches(['"', '\'']).to_ascii_lowercase();
    Some(match n.as_str() {
        "rect" | "proc" | "process" | "rectangle" | "square" => (Shape::Rect, V::Plain),
        "rounded" | "event" | "round" => (Shape::Round, V::Plain),
        "stadium" | "pill" | "terminal" => (Shape::Stadium, V::Plain),
        "circle" | "circ" => (Shape::Circle, V::Plain),
        "sm-circ" | "small-circle" | "start" => (Shape::Circle, V::SmallCircle),
        "dbl-circ" | "double-circle" => (Shape::Circle, V::DoubleCircle),
        "fr-circ" | "framed-circle" | "stop" => (Shape::Circle, V::FramedCircle),
        "f-circ" | "filled-circle" | "junction" => (Shape::Circle, V::FilledCircle),
        "cross-circ" | "crossed-circle" | "summary" => (Shape::Circle, V::CrossedCircle),
        "diam" | "diamond" | "decision" | "question" | "rhombus" => (Shape::Diamond, V::Plain),
        "hex" | "hexagon" | "prepare" => (Shape::Hexagon, V::Plain),
        "fr-rect" | "framed-rectangle" | "subproc" | "subprocess" | "subroutine" => {
            (Shape::Rect, V::Subroutine)
        }
        "cyl" | "cylinder" | "database" | "db" => (Shape::Rect, V::Cylinder),
        "h-cyl" | "das" | "horizontal-cylinder" => (Shape::Rect, V::HCylinder),
        "lin-cyl" | "disk" | "lined-cylinder" => (Shape::Rect, V::LinedCylinder),
        "lean-r" | "lean-right" | "in-out" => (Shape::Rect, V::LeanRight),
        "lean-l" | "lean-left" | "out-in" => (Shape::Rect, V::LeanLeft),
        "trap-b" | "trapezoid-bottom" | "priority" | "trapezoid" => (Shape::Rect, V::Trapezoid),
        "trap-t" | "trapezoid-top" | "manual" | "inv-trapezoid" => (Shape::Rect, V::TrapezoidDown),
        "odd" => (Shape::Rect, V::Flag),
        "flag" | "paper-tape" => (Shape::Rect, V::PaperTape),
        "bang" => (Shape::Rect, V::Bang),
        "browser" => (Shape::Rect, V::Browser),
        "bucket" => (Shape::Rect, V::Bucket),
        "notch-rect" | "card" | "notched-rectangle" => (Shape::Rect, V::Card),
        "cloud" => (Shape::Rect, V::Cloud),
        "hourglass" | "collate" => (Shape::Rect, V::Hourglass),
        "bolt" | "com-link" | "lightning-bolt" => (Shape::Rect, V::Bolt),
        "brace" | "brace-l" | "comment" => (Shape::Rect, V::BraceLeft),
        "brace-r" => (Shape::Rect, V::BraceRight),
        "braces" => (Shape::Rect, V::Braces),
        "console" => (Shape::Rect, V::Console),
        "datastore" | "data-store" => (Shape::Rect, V::DataStore),
        "delay" | "half-rounded-rectangle" => (Shape::Rect, V::Delay),
        "curv-trap" | "curved-trapezoid" | "display" => (Shape::Rect, V::Display),
        "div-rect" | "div-proc" | "divided-process" | "divided-rectangle" => {
            (Shape::Rect, V::Divided)
        }
        "doc" | "document" => (Shape::Rect, V::Document),
        "lin-doc" | "lined-document" => (Shape::Rect, V::LinedDocument),
        "tag-doc" | "tagged-document" => (Shape::Rect, V::TaggedDocument),
        "docs" | "documents" | "st-doc" | "stacked-document" => (Shape::Rect, V::Documents),
        "tri" | "extract" | "triangle" => (Shape::Rect, V::Triangle),
        "flip-tri" | "flipped-triangle" | "manual-file" => (Shape::Rect, V::FlippedTriangle),
        "folder" | "directory" => (Shape::Rect, V::Folder),
        "fork" | "join" => (Shape::Rect, V::Fork),
        "win-pane" | "internal-storage" | "window-pane" => (Shape::Rect, V::WindowPane),
        "lin-rect" | "lin-proc" | "lined-process" | "lined-rectangle" | "shaded-process" => {
            (Shape::Rect, V::LinedRect)
        }
        "notch-pent" | "loop-limit" | "notched-pentagon" => (Shape::Rect, V::LoopLimit),
        "sl-rect" | "manual-input" | "sloped-rectangle" => (Shape::Rect, V::ManualInput),
        "st-rect" | "processes" | "procs" | "stacked-rectangle" => (Shape::Rect, V::Stacked),
        "person" => (Shape::Rect, V::Person),
        "bow-rect" | "bow-tie-rectangle" | "stored-data" => (Shape::Rect, V::StoredData),
        "tag-rect" | "tag-proc" | "tagged-process" | "tagged-rectangle" => {
            (Shape::Rect, V::TaggedRect)
        }
        "text" => (Shape::Rect, V::Text),
        _ => return None,
    })
}

/// Whether the shape shows no label (junctions and bars).
pub(crate) fn hides_label(v: Variant) -> bool {
    matches!(
        v,
        Variant::SmallCircle | Variant::FilledCircle | Variant::FramedCircle | Variant::Fork
    )
}
/// The figure's size for shapes whose label sits below it.
const FIGURE: f32 = 34.0;

/// The node's box for a label of size `text` (`dir`: the flow's direction,
/// for bars that lie across it). `None` keeps the older sizes.
pub(crate) fn size(variant: Variant, text: Vec2, dir: Dir) -> Option<Vec2> {
    use Variant as V;
    let (w, h) = (text.x.max(8.0), text.y.max(FONT));
    Some(match variant {
        V::SmallCircle => Vec2::splat(16.0),
        V::FilledCircle => Vec2::splat(14.0),
        V::FramedCircle => Vec2::splat(24.0),
        V::Fork => {
            if matches!(dir, Dir::Down | Dir::Up) {
                Vec2::new(76.0, 9.0)
            } else {
                Vec2::new(9.0, 76.0)
            }
        }
        V::Hourglass | V::Bolt | V::CrossedCircle => {
            let has = text.x > 8.5;
            Vec2::new(
                FIGURE.max(if has { w + 8.0 } else { 0.0 }),
                FIGURE + if has { h + 6.0 } else { 0.0 },
            )
        }
        V::Bang => Vec2::new(w + 56.0, h + 44.0),
        V::Cloud => Vec2::new(w + 52.0, h + 38.0),
        V::Browser | V::Console => Vec2::new(w + 28.0, h + 32.0),
        V::Bucket => Vec2::new(w + 40.0, h + 30.0),
        V::Card | V::LoopLimit => Vec2::new(w + 34.0, h + 22.0),
        V::BraceLeft | V::BraceRight => Vec2::new(w + 24.0, h + 16.0),
        V::Braces => Vec2::new(w + 36.0, h + 16.0),
        V::DataStore => Vec2::new(w + 30.0, h + 18.0),
        V::Delay | V::Display | V::StoredData => Vec2::new(w + 44.0, h + 20.0),
        V::HCylinder => Vec2::new(w + 44.0, h + 22.0),
        V::LinedCylinder => Vec2::new(w + 28.0, h + 34.0),
        V::Divided => Vec2::new(w + 28.0, h + 30.0),
        V::Document | V::LinedDocument | V::TaggedDocument => Vec2::new(w + 30.0, h + 28.0),
        V::Documents => Vec2::new(w + 38.0, h + 36.0),
        V::Stacked => Vec2::new(w + 36.0, h + 28.0),
        V::Triangle | V::FlippedTriangle => Vec2::new(w * 1.7 + 40.0, h * 1.9 + 34.0),
        V::Folder => Vec2::new(w + 30.0, h + 30.0),
        V::WindowPane => Vec2::new(w + 36.0, h + 30.0),
        V::LinedRect | V::TaggedRect => Vec2::new(w + 38.0, h + 18.0),
        V::ManualInput => Vec2::new(w + 28.0, h + 30.0),
        V::PaperTape => Vec2::new(w + 28.0, h + 30.0),
        V::Person => Vec2::new((w + 28.0).max(44.0), h + 46.0),
        V::Text => Vec2::new(w + 12.0, h + 8.0),
        V::Icon | V::Image => return None,
        _ => return None,
    })
}

/// Points along an arc (`a0` to `a1` in radians; 0 points right, angles
/// grow clockwise on screen).
fn arc(c: Pos2, r: Vec2, a0: f32, a1: f32, steps: usize, out: &mut Vec<Pos2>) {
    for i in 0..=steps {
        let a = a0 + (a1 - a0) * i as f32 / steps as f32;
        out.push(pos2(c.x + r.x * a.cos(), c.y + r.y * a.sin()));
    }
}
/// A wave from `a` to `b` (one full period, `amp` across).
fn wave(a: Pos2, b: Pos2, amp: f32, out: &mut Vec<Pos2>) {
    let d = b - a;
    let n = Vec2::new(-d.y, d.x).normalized();
    for i in 0..=16 {
        let t = i as f32 / 16.0;
        out.push(a + d * t + n * (amp * (TAU * t).sin()));
    }
}

/// Draw `variant` over `rect` with these colours; returns where its label
/// goes (`None`: not shown).
pub(crate) fn draw(
    rect: Rect,
    variant: Variant,
    fill: Tone,
    stroke: Tone,
    width: f32,
    dashed: bool,
    out: &mut Vec<PlacedShape>,
) -> Option<Pos2> {
    use Variant as V;
    let poly = |points: Vec<Pos2>| {
        let s = PlacedShape::new(ShapeKind::Polygon(points))
            .fill(fill)
            .stroke(stroke, width);
        if dashed {
            s.dashed()
        } else {
            s
        }
    };
    let line = |points: Vec<Pos2>| {
        let s = PlacedShape::new(ShapeKind::Polyline(points)).stroke(stroke, width);
        if dashed {
            s.dashed()
        } else {
            s
        }
    };
    let ellipse = |center: Pos2, radius: Vec2, filled: Option<Tone>, stroked: bool| {
        let mut s = PlacedShape::new(ShapeKind::Ellipse { center, radius });
        if let Some(f) = filled {
            s = s.fill(f);
        }
        if stroked {
            s = s.stroke(stroke, width);
        }
        if dashed {
            s.dashed()
        } else {
            s
        }
    };
    let (l, r, t, b) = (rect.left(), rect.right(), rect.top(), rect.bottom());
    let c = rect.center();
    let (w, h) = (rect.width(), rect.height());
    let k = 12.0f32.min(w / 4.0);
    let mut label = Some(c);
    match variant {
        V::Plain | V::Icon | V::Image => return Some(c),
        V::Subroutine => {
            out.push(poly(vec![
                rect.left_top(),
                rect.right_top(),
                rect.right_bottom(),
                rect.left_bottom(),
            ]));
            for x in [l + 8.0, r - 8.0] {
                out.push(line(vec![pos2(x, t), pos2(x, b)]));
            }
        }
        V::Cylinder | V::LinedCylinder => {
            let ry = 7.0f32.min(h / 5.0);
            let rx = w / 2.0;
            // The left side, the bottom curve, the right side, the top's
            // far half.
            let mut body = vec![pos2(l, t + ry)];
            for i in 0..=16 {
                let a = PI * i as f32 / 16.0;
                body.push(pos2(c.x - rx * a.cos(), b - ry + ry * a.sin()));
            }
            body.push(pos2(r, t + ry));
            for i in 0..=16 {
                let a = PI * i as f32 / 16.0;
                body.push(pos2(c.x + rx * a.cos(), t + ry - ry * a.sin()));
            }
            out.push(poly(body));
            out.push(ellipse(
                pos2(c.x, t + ry),
                Vec2::new(rx, ry),
                Some(fill),
                true,
            ));
            if variant == V::LinedCylinder {
                let y = t + ry + 7.0;
                let lip: Vec<Pos2> = (0..=16)
                    .map(|i| {
                        let a = PI * i as f32 / 16.0;
                        pos2(c.x - rx * a.cos(), y + ry * a.sin())
                    })
                    .collect();
                out.push(line(lip));
            }
            label = Some(pos2(c.x, c.y + ry * 0.6));
        }
        V::HCylinder => {
            let rx = 8.0f32.min(w / 5.0);
            let ry = h / 2.0;
            let mut pts = vec![pos2(r - rx, t)];
            let mut back = Vec::new();
            arc(
                pos2(l + rx, c.y),
                Vec2::new(rx, ry),
                -PI / 2.0,
                -1.5 * PI,
                16,
                &mut back,
            );
            pts.extend(back);
            pts.push(pos2(r - rx, b));
            let mut front = Vec::new();
            arc(
                pos2(r - rx, c.y),
                Vec2::new(rx, ry),
                PI / 2.0,
                -PI / 2.0,
                16,
                &mut front,
            );
            pts.extend(front);
            out.push(poly(pts));
            out.push(ellipse(
                pos2(r - rx, c.y),
                Vec2::new(rx, ry),
                Some(fill),
                true,
            ));
            label = Some(pos2(c.x - rx * 0.5, c.y));
        }
        V::LeanRight => out.push(poly(vec![
            pos2(l + k, t),
            pos2(r, t),
            pos2(r - k, b),
            pos2(l, b),
        ])),
        V::LeanLeft => out.push(poly(vec![
            pos2(l, t),
            pos2(r - k, t),
            pos2(r, b),
            pos2(l + k, b),
        ])),
        V::Trapezoid => out.push(poly(vec![
            pos2(l + k, t),
            pos2(r - k, t),
            pos2(r, b),
            pos2(l, b),
        ])),
        V::TrapezoidDown => out.push(poly(vec![
            pos2(l, t),
            pos2(r, t),
            pos2(r - k, b),
            pos2(l + k, b),
        ])),
        V::Flag => {
            out.push(poly(vec![
                pos2(l, t),
                pos2(r, t),
                pos2(r, b),
                pos2(l, b),
                pos2(l + k, c.y),
            ]));
            label = Some(pos2(c.x + k * 0.3, c.y));
        }
        V::DoubleCircle => {
            let rad = w.min(h) / 2.0;
            out.push(ellipse(c, Vec2::splat(rad), Some(fill), true));
            out.push(ellipse(c, Vec2::splat(rad - 5.0), None, true));
        }
        V::SmallCircle => {
            out.push(ellipse(c, Vec2::splat(w.min(h) / 2.0), Some(stroke), false));
            label = None;
        }
        V::FilledCircle => {
            out.push(ellipse(c, Vec2::splat(w.min(h) / 2.0), Some(stroke), false));
            label = None;
        }
        V::FramedCircle => {
            let rad = w.min(h) / 2.0;
            out.push(ellipse(c, Vec2::splat(rad), Some(fill), true));
            out.push(ellipse(c, Vec2::splat(rad * 0.55), Some(stroke), false));
            label = None;
        }
        V::CrossedCircle | V::Hourglass | V::Bolt => {
            let fig =
                Rect::from_center_size(pos2(c.x, t + FIGURE / 2.0), Vec2::splat(FIGURE - 4.0));
            let fc = fig.center();
            let rad = fig.width() / 2.0;
            match variant {
                V::CrossedCircle => {
                    out.push(ellipse(fc, Vec2::splat(rad), Some(fill), true));
                    let d = rad * std::f32::consts::FRAC_1_SQRT_2;
                    out.push(line(vec![fc + Vec2::new(-d, -d), fc + Vec2::new(d, d)]));
                    out.push(line(vec![fc + Vec2::new(d, -d), fc + Vec2::new(-d, d)]));
                }
                V::Hourglass => {
                    let (fl, fr, ft, fb) =
                        (fig.left() + 3.0, fig.right() - 3.0, fig.top(), fig.bottom());
                    out.push(poly(vec![
                        pos2(fl, ft),
                        pos2(fr, ft),
                        fc,
                        pos2(fr, fb),
                        pos2(fl, fb),
                        fc,
                    ]));
                }
                _ => {
                    let p = |x: f32, y: f32| {
                        pos2(fig.left() + x * fig.width(), fig.top() + y * fig.height())
                    };
                    out.push(poly(vec![
                        p(0.62, 0.0),
                        p(0.18, 0.56),
                        p(0.46, 0.56),
                        p(0.34, 1.0),
                        p(0.84, 0.40),
                        p(0.55, 0.40),
                    ]));
                }
            }
            label = (h > FIGURE + 4.0).then(|| pos2(c.x, t + FIGURE + (h - FIGURE) / 2.0));
        }
        V::Bang => {
            let mut pts = Vec::with_capacity(32);
            let n = 14;
            for i in 0..n * 2 {
                let a = PI * i as f32 / n as f32 - PI / 2.0;
                let f = if i % 2 == 0 { 1.0 } else { 0.76 };
                pts.push(pos2(
                    c.x + w / 2.0 * f * a.cos(),
                    c.y + h / 2.0 * f * a.sin(),
                ));
            }
            out.push(poly(pts));
        }
        V::Cloud => {
            let mut pts = Vec::with_capacity(120);
            let bumps = 9;
            let (rx, ry) = (w / 2.0 * 0.88, h / 2.0 * 0.84);
            for i in 0..bumps {
                for j in 0..=8 {
                    let f = j as f32 / 8.0;
                    let a = TAU * (i as f32 + f) / bumps as f32 - PI / 2.0;
                    let bulge = 1.0 + 0.15 * (PI * f).sin();
                    pts.push(pos2(c.x + rx * bulge * a.cos(), c.y + ry * bulge * a.sin()));
                }
            }
            out.push(poly(pts));
        }
        V::Browser | V::Console => {
            out.push(poly(vec![
                rect.left_top(),
                rect.right_top(),
                rect.right_bottom(),
                rect.left_bottom(),
            ]));
            let bar = t + 13.0;
            out.push(line(vec![pos2(l, bar), pos2(r, bar)]));
            if variant == V::Browser {
                for i in 0..3 {
                    out.push(ellipse(
                        pos2(l + 8.0 + i as f32 * 7.0, t + 6.5),
                        Vec2::splat(2.2),
                        Some(stroke),
                        false,
                    ));
                }
            } else {
                out.push(line(vec![
                    pos2(l + 6.0, t + 3.5),
                    pos2(l + 10.0, t + 6.5),
                    pos2(l + 6.0, t + 9.5),
                ]));
                out.push(line(vec![pos2(l + 12.0, t + 9.5), pos2(l + 17.0, t + 9.5)]));
            }
            label = Some(pos2(c.x, (bar + b) / 2.0));
        }
        V::Bucket => {
            let ry = 6.0f32.min(h / 5.0);
            let inset = 8.0f32.min(w / 6.0);
            let (rx, bx) = (w / 2.0, w / 2.0 - inset);
            let mut body = vec![pos2(l, t + ry)];
            for i in 0..=16 {
                let a = PI * i as f32 / 16.0;
                body.push(pos2(c.x - bx * a.cos(), b - ry + ry * a.sin()));
            }
            body.push(pos2(r, t + ry));
            for i in 0..=16 {
                let a = PI * i as f32 / 16.0;
                body.push(pos2(c.x + rx * a.cos(), t + ry - ry * a.sin()));
            }
            out.push(poly(body));
            out.push(ellipse(
                pos2(c.x, t + ry),
                Vec2::new(rx, ry),
                Some(fill),
                true,
            ));
            label = Some(pos2(c.x, c.y + ry * 0.6));
        }
        V::Card => out.push(poly(vec![
            pos2(l + k, t),
            pos2(r, t),
            pos2(r, b),
            pos2(l, b),
            pos2(l, t + k),
        ])),
        V::LoopLimit => out.push(poly(vec![
            pos2(l + k, t),
            pos2(r - k, t),
            pos2(r, t + k),
            pos2(r, b),
            pos2(l, b),
            pos2(l, t + k),
        ])),
        V::BraceLeft | V::BraceRight | V::Braces => {
            // Only the braces: a comment has no box.
            let _ = fill;
            let brace = |x: f32, dir: f32| {
                let d = 6.0 * dir;
                let mut pts = vec![pos2(x + d, t)];
                pts.push(pos2(x + d * 0.4, t + 2.0));
                pts.push(pos2(x, t + 6.0));
                pts.push(pos2(x, c.y - 5.0));
                pts.push(pos2(x - d * 0.6, c.y - 1.0));
                pts.push(pos2(x - d, c.y));
                pts.push(pos2(x - d * 0.6, c.y + 1.0));
                pts.push(pos2(x, c.y + 5.0));
                pts.push(pos2(x, b - 6.0));
                pts.push(pos2(x + d * 0.4, b - 2.0));
                pts.push(pos2(x + d, b));
                pts
            };
            if matches!(variant, V::BraceLeft | V::Braces) {
                out.push(line(brace(l + 6.0, 1.0)));
            }
            if matches!(variant, V::BraceRight | V::Braces) {
                out.push(line(brace(r - 6.0, -1.0)));
            }
        }
        V::DataStore => {
            out.push(PlacedShape::new(ShapeKind::Rect { rect, radius: 0.0 }).fill(fill));
            out.push(line(vec![pos2(r, t), pos2(l, t), pos2(l, b), pos2(r, b)]));
            out.push(line(vec![pos2(l + 9.0, t), pos2(l + 9.0, b)]));
            label = Some(pos2(c.x + 4.0, c.y));
        }
        V::Delay => {
            let rr = (h / 2.0).min(w / 2.0);
            let mut pts = vec![pos2(l, t), pos2(r - rr, t)];
            arc(
                pos2(r - rr, c.y),
                Vec2::splat(rr),
                -PI / 2.0,
                PI / 2.0,
                16,
                &mut pts,
            );
            pts.push(pos2(l, b));
            out.push(poly(pts));
            label = Some(pos2(c.x - rr * 0.25, c.y));
        }
        V::Display => {
            let rr = (h / 2.0).min(w / 3.0);
            let mut pts = vec![pos2(l + k, t), pos2(r - rr, t)];
            arc(
                pos2(r - rr, c.y),
                Vec2::new(rr, h / 2.0),
                -PI / 2.0,
                PI / 2.0,
                16,
                &mut pts,
            );
            pts.push(pos2(l + k, b));
            pts.push(pos2(l, c.y));
            out.push(poly(pts));
        }
        V::StoredData => {
            let rr = 10.0f32.min(w / 5.0);
            let mut pts = vec![pos2(l + rr, t), pos2(r, t)];
            // The far side curves in, the near side out.
            arc(
                pos2(r, c.y),
                Vec2::new(rr, h / 2.0),
                -PI / 2.0,
                -1.5 * PI,
                16,
                &mut pts,
            );
            pts.push(pos2(l + rr, b));
            arc(
                pos2(l + rr, c.y),
                Vec2::new(rr, h / 2.0),
                PI / 2.0,
                1.5 * PI,
                16,
                &mut pts,
            );
            out.push(poly(pts));
        }
        V::Divided => {
            out.push(poly(vec![
                rect.left_top(),
                rect.right_top(),
                rect.right_bottom(),
                rect.left_bottom(),
            ]));
            let y = t + (h * 0.22).clamp(7.0, 14.0);
            out.push(line(vec![pos2(l, y), pos2(r, y)]));
            label = Some(pos2(c.x, (y + b) / 2.0));
        }
        V::Document | V::LinedDocument | V::TaggedDocument => {
            let amp = (h * 0.07).clamp(2.0, 5.0);
            let mut pts = vec![pos2(l, t), pos2(r, t), pos2(r, b - amp)];
            wave(pos2(r, b - amp), pos2(l, b - amp), amp, &mut pts);
            out.push(poly(pts));
            if variant == V::LinedDocument {
                out.push(line(vec![pos2(l + 9.0, t), pos2(l + 9.0, b - amp * 0.4)]));
                label = Some(pos2(c.x + 4.0, c.y - amp));
            } else {
                label = Some(pos2(c.x, c.y - amp));
            }
            if variant == V::TaggedDocument {
                let s = 11.0f32.min(h / 3.0);
                out.push(
                    PlacedShape::new(ShapeKind::Polygon(vec![
                        pos2(r, b - amp - s),
                        pos2(r, b - amp * 0.2),
                        pos2(r - s, b - amp * 0.2),
                    ]))
                    .fill(stroke),
                );
            }
        }
        V::Documents => {
            let amp = (h * 0.06).clamp(2.0, 4.0);
            for (i, o) in [8.0f32, 4.0, 0.0].into_iter().enumerate() {
                let (l2, r2, t2, b2) = (l + 8.0 - o, r - o, t + o, b - 8.0 + o);
                let mut pts = vec![pos2(l2, t2), pos2(r2, t2), pos2(r2, b2 - amp)];
                wave(pos2(r2, b2 - amp), pos2(l2, b2 - amp), amp, &mut pts);
                out.push(poly(pts));
                if i == 2 {
                    label = Some(pos2((l2 + r2) / 2.0, (t2 + b2) / 2.0 - amp));
                }
            }
        }
        V::Stacked => {
            for o in [8.0f32, 4.0, 0.0] {
                let rr = Rect::from_min_max(pos2(l + 8.0 - o, t + o), pos2(r - o, b - 8.0 + o));
                out.push(poly(vec![
                    rr.left_top(),
                    rr.right_top(),
                    rr.right_bottom(),
                    rr.left_bottom(),
                ]));
                label = Some(rr.center());
            }
        }
        V::Triangle => {
            out.push(poly(vec![pos2(c.x, t), pos2(r, b), pos2(l, b)]));
            label = Some(pos2(c.x, t + h * 0.66));
        }
        V::FlippedTriangle => {
            out.push(poly(vec![pos2(l, t), pos2(r, t), pos2(c.x, b)]));
            label = Some(pos2(c.x, t + h * 0.34));
        }
        V::Folder => {
            let tab = 9.0;
            let tw = (w * 0.38).clamp(20.0, 60.0);
            out.push(poly(vec![
                pos2(l, t),
                pos2(l + tw - 5.0, t),
                pos2(l + tw, t + tab),
                pos2(r, t + tab),
                pos2(r, b),
                pos2(l, b),
            ]));
            label = Some(pos2(c.x, (t + tab + b) / 2.0));
        }
        V::Fork => {
            out.push(PlacedShape::new(ShapeKind::Rect { rect, radius: 2.0 }).fill(stroke));
            label = None;
        }
        V::WindowPane => {
            out.push(poly(vec![
                rect.left_top(),
                rect.right_top(),
                rect.right_bottom(),
                rect.left_bottom(),
            ]));
            out.push(line(vec![pos2(l + 10.0, t), pos2(l + 10.0, b)]));
            out.push(line(vec![pos2(l, t + 10.0), pos2(r, t + 10.0)]));
            label = Some(pos2(c.x + 5.0, c.y + 5.0));
        }
        V::LinedRect => {
            out.push(poly(vec![
                rect.left_top(),
                rect.right_top(),
                rect.right_bottom(),
                rect.left_bottom(),
            ]));
            out.push(line(vec![pos2(l + 9.0, t), pos2(l + 9.0, b)]));
            label = Some(pos2(c.x + 4.5, c.y));
        }
        V::TaggedRect => {
            out.push(poly(vec![
                rect.left_top(),
                rect.right_top(),
                rect.right_bottom(),
                rect.left_bottom(),
            ]));
            let s = 10.0f32.min(h / 2.5);
            out.push(
                PlacedShape::new(ShapeKind::Polygon(vec![
                    pos2(r, b - s),
                    pos2(r, b),
                    pos2(r - s, b),
                ]))
                .fill(stroke),
            );
        }
        V::ManualInput => {
            let s = (h * 0.3).clamp(6.0, 16.0);
            out.push(poly(vec![
                pos2(l, t + s),
                pos2(r, t),
                pos2(r, b),
                pos2(l, b),
            ]));
            label = Some(pos2(c.x, c.y + s * 0.35));
        }
        V::PaperTape => {
            let amp = (h * 0.09).clamp(2.5, 6.0);
            let mut pts = Vec::with_capacity(40);
            wave(pos2(l, t + amp), pos2(r, t + amp), amp, &mut pts);
            wave(pos2(r, b - amp), pos2(l, b - amp), amp, &mut pts);
            out.push(poly(pts));
        }
        V::Person => {
            let head = 9.0;
            out.push(ellipse(
                pos2(c.x, t + head),
                Vec2::splat(head),
                Some(fill),
                true,
            ));
            let body = Rect::from_min_max(pos2(l, t + 2.0 * head + 3.0), pos2(r, b));
            out.push(
                PlacedShape::new(ShapeKind::Rect {
                    rect: body,
                    radius: 10.0f32.min(body.height() / 2.0),
                })
                .fill(fill)
                .stroke(stroke, width),
            );
            label = Some(body.center());
        }
        V::Text => {
            label = Some(c);
        }
    }
    label
}

/// The shape edges should end on, for a variant drawn over a box.
pub(crate) fn border_shape(shape: Shape, variant: Variant) -> Shape {
    match variant {
        Variant::SmallCircle | Variant::FilledCircle | Variant::FramedCircle => Shape::Circle,
        _ => shape,
    }
}
