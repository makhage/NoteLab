//! PDF slice: a typeset formula for the PDF layout. The same layout the
//! Read view paints (`desktop_math_layout.rs`), read out as glyphs at
//! positions and as shapes, so the PDF sets the formula in the system math
//! face with the same spacing, rules, radicals and delimiters.
use super::layout::Item;
use super::{build, egui, FAMILY};
use crate::desktop::pdf_export::layout::{MathDraw, MathGlyph};

/// `tex` typeset at egui size `size`, in egui's points (y down from the
/// baseline).
pub(in crate::desktop) fn formula(
    fonts: &egui::epaint::Fonts,
    tex: &str,
    display: bool,
    size: f32,
) -> Option<MathDraw> {
    let ink = egui::Color32::BLACK;
    let f = build(fonts, tex, display, size, ink, egui::Color32::GRAY);
    let family = egui::FontFamily::Name(FAMILY.into());
    let mut out = MathDraw {
        width: f.width,
        ascent: f.ascent,
        descent: f.descent,
        ..Default::default()
    };
    for item in &f.items {
        match item {
            Item::Text { pos, galley } => {
                for row in &galley.rows {
                    for g in &row.glyphs {
                        if g.chr.is_whitespace() {
                            continue;
                        }
                        let Some(section) = galley.job.sections.get(g.section_index as usize)
                        else {
                            continue;
                        };
                        out.glyphs.push(MathGlyph {
                            ch: g.chr,
                            x: pos.x + g.pos.x,
                            y: pos.y + g.pos.y,
                            size: section.format.font_id.size,
                            math: section.format.font_id.family == family,
                        });
                    }
                }
            }
            Item::Line { a, b, width, .. } => {
                out.lines.push((vec![(a.x, a.y), (b.x, b.y)], *width));
            }
            Item::Path { points, width, .. } => {
                out.lines
                    .push((points.iter().map(|p| (p.x, p.y)).collect(), *width));
            }
            Item::Fill { left, right, .. } => {
                if left.len() >= 2 && left.len() == right.len() {
                    let mut outline: Vec<(f32, f32)> = left.iter().map(|p| (p.x, p.y)).collect();
                    outline.extend(right.iter().rev().map(|p| (p.x, p.y)));
                    out.fills.push(outline);
                }
            }
            Item::Dot { center, radius, .. } => {
                out.dots.push(((center.x, center.y), *radius));
            }
        }
    }
    let finite = out.width.is_finite() && out.ascent.is_finite() && out.descent.is_finite();
    finite.then_some(out)
}
