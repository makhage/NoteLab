//! Toolbar slice: the editing toolbar's icons, drawn with egui shapes
//! (strokes, curves and the app's own font for a digit or letter), so they
//! follow the ink, the accent and any size. Each icon is laid out on a unit
//! square and drawn into the icon's rectangle.
use super::super::{egui, Color32};
use egui::epaint::{CubicBezierShape, PathStroke};
use egui::{vec2, Painter, Pos2, Rect, Shape, Stroke};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::desktop) enum Icon {
    Undo,
    Redo,
    Brush,
    Clear,
    Heading(u8),
    Bold,
    Italic,
    Strike,
    Highlight(Option<Color32>),
    Code,
    Underline,
    Sup,
    Sub,
    TextColor(Color32),
    Ground(Color32),
    Bullet,
    Numbered,
    Task,
    Indent,
    Outdent,
    Quote,
    Callout,
    CodeBlock,
    Math,
    MathBlock,
    Rule,
    Link,
    Wikilink,
    Embed,
    Table,
    Footnote,
    AlignLeft,
    AlignCenter,
    AlignRight,
    Justify,
    Focus,
    Source,
    Comment,
    /// Any other command: a small spark.
    Command,
    More,
    Chevron,
    Grip,
}

/// Draws one icon on a unit square.
struct Pen<'p> {
    painter: &'p Painter,
    rect: Rect,
    color: Color32,
    width: f32,
}
impl Pen<'_> {
    fn p(&self, x: f32, y: f32) -> Pos2 {
        self.rect.min + vec2(x * self.rect.width(), y * self.rect.height())
    }
    fn stroke(&self) -> Stroke {
        Stroke::new(self.width, self.color)
    }
    fn line(&self, points: &[(f32, f32)]) {
        let pts: Vec<Pos2> = points.iter().map(|(x, y)| self.p(*x, *y)).collect();
        self.painter.add(Shape::line(pts, self.stroke()));
    }
    fn thick(&self, points: &[(f32, f32)], k: f32) {
        let pts: Vec<Pos2> = points.iter().map(|(x, y)| self.p(*x, *y)).collect();
        self.painter
            .add(Shape::line(pts, Stroke::new(self.width * k, self.color)));
    }
    fn closed(&self, points: &[(f32, f32)]) {
        let pts: Vec<Pos2> = points.iter().map(|(x, y)| self.p(*x, *y)).collect();
        self.painter.add(Shape::closed_line(pts, self.stroke()));
    }
    fn curve(&self, points: [(f32, f32); 4], k: f32) {
        let pts = points.map(|(x, y)| self.p(x, y));
        self.painter.add(CubicBezierShape::from_points_stroke(
            pts,
            false,
            Color32::TRANSPARENT,
            PathStroke::new(self.width * k, self.color),
        ));
    }
    fn dot(&self, x: f32, y: f32, r: f32) {
        self.painter
            .circle_filled(self.p(x, y), r * self.rect.width(), self.color);
    }
    fn frame(&self, x0: f32, y0: f32, x1: f32, y1: f32, radius: f32) {
        let r = Rect::from_min_max(self.p(x0, y0), self.p(x1, y1));
        self.painter.rect_stroke(
            r,
            radius * self.rect.width(),
            self.stroke(),
            egui::StrokeKind::Middle,
        );
    }
    fn fill(&self, x0: f32, y0: f32, x1: f32, y1: f32, radius: f32, color: Color32) {
        let r = Rect::from_min_max(self.p(x0, y0), self.p(x1, y1));
        self.painter
            .rect_filled(r, radius * self.rect.width(), color);
    }
    fn glyph(&self, x: f32, y: f32, text: &str, size: f32) {
        self.painter.text(
            self.p(x, y),
            egui::Align2::CENTER_CENTER,
            text,
            egui::FontId::proportional((size * self.rect.width()).max(6.0)),
            self.color,
        );
    }
    /// Lines of text at these heights, from `x0` to the given ends.
    fn rows(&self, rows: &[(f32, f32, f32)]) {
        for (y, x0, x1) in rows {
            self.line(&[(*x0, *y), (*x1, *y)]);
        }
    }
}

/// Paint `icon` centred in `rect` (a square) in `color`.
pub(in crate::desktop) fn paint(painter: &Painter, icon: Icon, rect: Rect, color: Color32) {
    let side = rect.width().min(rect.height());
    let rect = Rect::from_center_size(rect.center(), vec2(side, side));
    let pen = Pen {
        painter,
        rect,
        color,
        width: (side / 10.0).clamp(1.25, 2.1),
    };
    let mirror = |pts: &[(f32, f32)]| -> Vec<(f32, f32)> {
        pts.iter().map(|(x, y)| (1.0 - x, *y)).collect()
    };
    match icon {
        Icon::Undo | Icon::Redo => {
            // A hook: back along the top, round, and out along the bottom.
            let mut hook = vec![(0.24, 0.36), (0.62, 0.36)];
            for k in 0..=10 {
                let a = -std::f32::consts::FRAC_PI_2 + std::f32::consts::PI * k as f32 / 10.0;
                hook.push((0.62 + 0.21 * a.cos(), 0.57 + 0.21 * a.sin()));
            }
            hook.push((0.36, 0.78));
            let head = [(0.38, 0.22), (0.24, 0.36), (0.38, 0.5)];
            if icon == Icon::Undo {
                pen.line(&hook);
                pen.line(&head);
            } else {
                pen.line(&mirror(&hook));
                pen.line(&mirror(&head));
            }
        }
        Icon::Brush => {
            // A paint roller: the roller, its arm and the handle.
            pen.frame(0.14, 0.14, 0.72, 0.36, 0.06);
            pen.line(&[
                (0.72, 0.25),
                (0.86, 0.25),
                (0.86, 0.5),
                (0.5, 0.56),
                (0.5, 0.66),
            ]);
            pen.thick(&[(0.5, 0.66), (0.5, 0.88)], 1.9);
        }
        Icon::Clear => {
            // A T with a small cross: text without its formatting.
            pen.line(&[(0.16, 0.2), (0.66, 0.2)]);
            pen.line(&[(0.41, 0.2), (0.41, 0.8)]);
            pen.line(&[(0.6, 0.58), (0.86, 0.84)]);
            pen.line(&[(0.86, 0.58), (0.6, 0.84)]);
        }
        Icon::Heading(level) => {
            let right = if level == 0 { 0.74 } else { 0.6 };
            pen.line(&[(0.2, 0.2), (0.2, 0.8)]);
            pen.line(&[(right, 0.2), (right, 0.8)]);
            pen.line(&[(0.2, 0.5), (right, 0.5)]);
            if level > 0 {
                pen.glyph(0.82, 0.72, &level.to_string(), 0.42);
            }
        }
        Icon::Bold => {
            let k = 1.55;
            pen.thick(&[(0.3, 0.17), (0.3, 0.83)], k);
            pen.thick(&[(0.3, 0.17), (0.54, 0.17)], k);
            pen.curve([(0.54, 0.17), (0.72, 0.17), (0.72, 0.47), (0.54, 0.47)], k);
            pen.thick(&[(0.3, 0.47), (0.57, 0.47)], k);
            pen.curve([(0.57, 0.47), (0.78, 0.47), (0.78, 0.83), (0.57, 0.83)], k);
            pen.thick(&[(0.3, 0.83), (0.57, 0.83)], k);
        }
        Icon::Italic => {
            pen.line(&[(0.58, 0.18), (0.42, 0.82)]);
            pen.line(&[(0.44, 0.18), (0.74, 0.18)]);
            pen.line(&[(0.26, 0.82), (0.56, 0.82)]);
        }
        Icon::Strike => {
            pen.curve([(0.7, 0.29), (0.62, 0.14), (0.28, 0.15), (0.32, 0.36)], 1.0);
            pen.curve([(0.32, 0.36), (0.35, 0.47), (0.66, 0.5), (0.69, 0.63)], 1.0);
            pen.curve(
                [(0.69, 0.63), (0.73, 0.86), (0.34, 0.88), (0.28, 0.71)],
                1.0,
            );
            pen.line(&[(0.14, 0.5), (0.86, 0.5)]);
        }
        Icon::Highlight(ground) => {
            if let Some(g) = ground {
                pen.fill(0.12, 0.8, 0.88, 0.94, 0.03, g);
            } else {
                pen.line(&[(0.14, 0.88), (0.86, 0.88)]);
            }
            pen.closed(&[(0.34, 0.6), (0.64, 0.18), (0.82, 0.32), (0.52, 0.74)]);
            pen.closed(&[(0.34, 0.6), (0.52, 0.74), (0.3, 0.76)]);
        }
        Icon::Code => {
            pen.line(&[(0.34, 0.26), (0.12, 0.5), (0.34, 0.74)]);
            pen.line(&[(0.66, 0.26), (0.88, 0.5), (0.66, 0.74)]);
            pen.line(&[(0.57, 0.2), (0.43, 0.8)]);
        }
        Icon::Underline => {
            pen.line(&[(0.3, 0.16), (0.3, 0.52)]);
            pen.curve([(0.3, 0.52), (0.3, 0.76), (0.7, 0.76), (0.7, 0.52)], 1.0);
            pen.line(&[(0.7, 0.52), (0.7, 0.16)]);
            pen.line(&[(0.2, 0.88), (0.8, 0.88)]);
        }
        Icon::Sup | Icon::Sub => {
            pen.line(&[(0.14, 0.38), (0.52, 0.84)]);
            pen.line(&[(0.52, 0.38), (0.14, 0.84)]);
            let y = if icon == Icon::Sup { 0.26 } else { 0.8 };
            pen.glyph(0.76, y, "2", 0.42);
        }
        Icon::TextColor(c) => {
            pen.line(&[(0.26, 0.7), (0.5, 0.12), (0.74, 0.7)]);
            pen.line(&[(0.35, 0.49), (0.65, 0.49)]);
            pen.fill(0.14, 0.8, 0.86, 0.94, 0.03, c);
        }
        Icon::Ground(c) => {
            pen.fill(0.12, 0.12, 0.88, 0.88, 0.16, c);
            pen.frame(0.12, 0.12, 0.88, 0.88, 0.16);
            pen.line(&[(0.32, 0.72), (0.5, 0.26), (0.68, 0.72)]);
            pen.line(&[(0.39, 0.55), (0.61, 0.55)]);
        }
        Icon::Bullet => {
            for y in [0.24, 0.5, 0.76] {
                pen.dot(0.2, y, 0.065);
            }
            pen.rows(&[(0.24, 0.36, 0.86), (0.5, 0.36, 0.86), (0.76, 0.36, 0.86)]);
        }
        Icon::Numbered => {
            pen.glyph(0.18, 0.28, "1", 0.36);
            pen.glyph(0.18, 0.72, "2", 0.36);
            pen.rows(&[(0.28, 0.38, 0.86), (0.72, 0.38, 0.86)]);
        }
        Icon::Task => {
            // A ticked box and an empty one, each before a line.
            pen.frame(0.06, 0.08, 0.4, 0.42, 0.06);
            pen.line(&[(0.13, 0.25), (0.21, 0.33), (0.34, 0.15)]);
            pen.frame(0.06, 0.58, 0.4, 0.92, 0.06);
            pen.rows(&[(0.25, 0.52, 0.92), (0.75, 0.52, 0.92)]);
        }
        Icon::Indent | Icon::Outdent => {
            pen.rows(&[(0.18, 0.14, 0.86), (0.82, 0.14, 0.86)]);
            pen.rows(&[(0.4, 0.46, 0.86), (0.6, 0.46, 0.86)]);
            let arrow = if icon == Icon::Indent {
                [(0.14, 0.36), (0.32, 0.5), (0.14, 0.64)]
            } else {
                [(0.32, 0.36), (0.14, 0.5), (0.32, 0.64)]
            };
            pen.line(&arrow);
        }
        Icon::Quote => {
            pen.thick(&[(0.2, 0.18), (0.2, 0.82)], 1.6);
            pen.rows(&[(0.3, 0.36, 0.86), (0.5, 0.36, 0.86), (0.7, 0.36, 0.7)]);
        }
        Icon::Callout => {
            pen.frame(0.12, 0.18, 0.88, 0.82, 0.12);
            pen.line(&[(0.5, 0.32), (0.5, 0.56)]);
            pen.dot(0.5, 0.68, 0.055);
        }
        Icon::CodeBlock => {
            pen.frame(0.1, 0.18, 0.9, 0.82, 0.1);
            pen.line(&[(0.26, 0.38), (0.38, 0.5), (0.26, 0.62)]);
            pen.line(&[(0.46, 0.64), (0.7, 0.64)]);
        }
        Icon::Math => {
            pen.line(&[
                (0.74, 0.2),
                (0.26, 0.2),
                (0.52, 0.5),
                (0.26, 0.8),
                (0.74, 0.8),
            ]);
        }
        Icon::MathBlock => {
            pen.frame(0.08, 0.12, 0.92, 0.88, 0.1);
            pen.line(&[
                (0.66, 0.3),
                (0.34, 0.3),
                (0.52, 0.5),
                (0.34, 0.7),
                (0.66, 0.7),
            ]);
        }
        Icon::Rule => {
            pen.thick(&[(0.1, 0.5), (0.9, 0.5)], 1.3);
            let faint = Pen {
                color: color.gamma_multiply(0.45),
                ..pen
            };
            faint.rows(&[(0.24, 0.22, 0.78), (0.76, 0.22, 0.78)]);
        }
        Icon::Link => {
            pen.frame(0.08, 0.36, 0.56, 0.64, 0.14);
            pen.frame(0.44, 0.36, 0.92, 0.64, 0.14);
        }
        Icon::Wikilink => {
            pen.line(&[(0.26, 0.2), (0.12, 0.2), (0.12, 0.8), (0.26, 0.8)]);
            pen.line(&[(0.36, 0.28), (0.25, 0.28), (0.25, 0.72), (0.36, 0.72)]);
            pen.line(&[(0.74, 0.2), (0.88, 0.2), (0.88, 0.8), (0.74, 0.8)]);
            pen.line(&[(0.64, 0.28), (0.75, 0.28), (0.75, 0.72), (0.64, 0.72)]);
        }
        Icon::Embed => {
            pen.frame(0.1, 0.18, 0.9, 0.82, 0.08);
            pen.line(&[
                (0.18, 0.74),
                (0.4, 0.48),
                (0.55, 0.62),
                (0.66, 0.52),
                (0.82, 0.74),
            ]);
            pen.dot(0.66, 0.34, 0.06);
        }
        Icon::Table => {
            pen.frame(0.1, 0.18, 0.9, 0.82, 0.06);
            pen.line(&[(0.1, 0.4), (0.9, 0.4)]);
            pen.line(&[(0.1, 0.61), (0.9, 0.61)]);
            pen.line(&[(0.5, 0.18), (0.5, 0.82)]);
        }
        Icon::Footnote => {
            pen.rows(&[(0.5, 0.12, 0.62), (0.76, 0.12, 0.88)]);
            pen.glyph(0.8, 0.3, "1", 0.42);
        }
        Icon::AlignLeft => pen.rows(&[
            (0.2, 0.12, 0.88),
            (0.4, 0.12, 0.62),
            (0.6, 0.12, 0.88),
            (0.8, 0.12, 0.62),
        ]),
        Icon::AlignCenter => pen.rows(&[
            (0.2, 0.12, 0.88),
            (0.4, 0.25, 0.75),
            (0.6, 0.12, 0.88),
            (0.8, 0.25, 0.75),
        ]),
        Icon::AlignRight => pen.rows(&[
            (0.2, 0.12, 0.88),
            (0.4, 0.38, 0.88),
            (0.6, 0.12, 0.88),
            (0.8, 0.38, 0.88),
        ]),
        Icon::Justify => pen.rows(&[
            (0.2, 0.12, 0.88),
            (0.4, 0.12, 0.88),
            (0.6, 0.12, 0.88),
            (0.8, 0.12, 0.62),
        ]),
        Icon::Focus => {
            for (x, y, dx, dy) in [
                (0.14, 0.14, 1.0, 1.0),
                (0.86, 0.14, -1.0, 1.0),
                (0.14, 0.86, 1.0, -1.0),
                (0.86, 0.86, -1.0, -1.0),
            ] {
                pen.line(&[(x, y + 0.24 * dy), (x, y), (x + 0.24 * dx, y)]);
            }
        }
        Icon::Source => {
            pen.line(&[(0.4, 0.16), (0.32, 0.84)]);
            pen.line(&[(0.68, 0.16), (0.6, 0.84)]);
            pen.line(&[(0.18, 0.38), (0.84, 0.38)]);
            pen.line(&[(0.16, 0.62), (0.82, 0.62)]);
        }
        Icon::Comment => {
            pen.closed(&[
                (0.12, 0.2),
                (0.88, 0.2),
                (0.88, 0.66),
                (0.46, 0.66),
                (0.28, 0.84),
                (0.3, 0.66),
                (0.12, 0.66),
            ]);
        }
        Icon::Command => {
            pen.closed(&[
                (0.56, 0.1),
                (0.24, 0.56),
                (0.46, 0.56),
                (0.4, 0.9),
                (0.76, 0.42),
                (0.54, 0.42),
            ]);
        }
        Icon::More => {
            pen.line(&[(0.26, 0.3), (0.46, 0.5), (0.26, 0.7)]);
            pen.line(&[(0.54, 0.3), (0.74, 0.5), (0.54, 0.7)]);
        }
        Icon::Chevron => {
            pen.line(&[(0.25, 0.38), (0.5, 0.63), (0.75, 0.38)]);
        }
        Icon::Grip => {
            for x in [0.38, 0.62] {
                for y in [0.26, 0.5, 0.74] {
                    pen.dot(x, y, 0.07);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::pos2;

    #[test]
    fn every_icon_draws_inside_its_square() {
        let ctx = egui::Context::default();
        let icons = [
            Icon::Undo,
            Icon::Redo,
            Icon::Brush,
            Icon::Clear,
            Icon::Heading(0),
            Icon::Heading(2),
            Icon::Bold,
            Icon::Italic,
            Icon::Strike,
            Icon::Highlight(None),
            Icon::Highlight(Some(Color32::YELLOW)),
            Icon::Code,
            Icon::Underline,
            Icon::Sup,
            Icon::Sub,
            Icon::TextColor(Color32::RED),
            Icon::Ground(Color32::YELLOW),
            Icon::Bullet,
            Icon::Numbered,
            Icon::Task,
            Icon::Indent,
            Icon::Outdent,
            Icon::Quote,
            Icon::Callout,
            Icon::CodeBlock,
            Icon::Math,
            Icon::MathBlock,
            Icon::Rule,
            Icon::Link,
            Icon::Wikilink,
            Icon::Embed,
            Icon::Table,
            Icon::Footnote,
            Icon::AlignLeft,
            Icon::AlignCenter,
            Icon::AlignRight,
            Icon::Justify,
            Icon::Focus,
            Icon::Source,
            Icon::Comment,
            Icon::Command,
            Icon::More,
            Icon::Chevron,
            Icon::Grip,
        ];
        let rect = Rect::from_min_size(pos2(10.0, 10.0), vec2(16.0, 16.0));
        for icon in icons {
            let out = ctx.run(Default::default(), |ctx| {
                let painter = ctx.layer_painter(egui::LayerId::background());
                paint(&painter, icon, rect, Color32::BLACK);
            });
            assert!(!out.shapes.is_empty(), "{icon:?} drew nothing");
            for shape in &out.shapes {
                let r = shape.shape.visual_bounding_rect();
                assert!(rect.expand(3.0).contains_rect(r), "{icon:?} {r:?}");
            }
        }
    }
}
