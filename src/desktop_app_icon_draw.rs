//! Appshell slice: the app icon's generator, a tiny vector rasterizer
//! (signed distances, analytic edge coverage and supersampling, blended in
//! sRGB as design tools do). Plain Rust with no dependency, so it gives the
//! same pixels wherever it runs.

/// Every picture an `.iconset` holds: (file name, pixels).
pub const SET: [(&str, u32); 10] = [
    ("icon_16x16.png", 16),
    ("icon_16x16@2x.png", 32),
    ("icon_32x32.png", 32),
    ("icon_32x32@2x.png", 64),
    ("icon_128x128.png", 128),
    ("icon_128x128@2x.png", 256),
    ("icon_256x256.png", 256),
    ("icon_256x256@2x.png", 512),
    ("icon_512x512.png", 512),
    ("icon_512x512@2x.png", 1024),
];

/// Design units: the 1024-point macOS icon canvas.
const CANVAS: f32 = 1024.0;
/// The rounded-square tile: centre, half its 824-point side, and the
/// superellipse exponent that matches Apple's continuous corners.
const TILE_C: f32 = 512.0;
const TILE_HALF: f32 = 412.0;
const TILE_N: f32 = 5.0;

type Rgb = [f32; 3];
const fn rgb(r: u8, g: u8, b: u8) -> Rgb {
    [r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0]
}

/// The colours: the graph view's paper and ruling, the ink-blue accent.
struct Palette {
    paper_top: Rgb,
    paper_bottom: Rgb,
    ruling: Rgb,
    /// Minor and major ruling opacity.
    ruling_alpha: [f32; 2],
    rim: Rgb,
    link: Rgb,
    dot_top: Rgb,
    dot_bottom: Rgb,
    shade: Rgb,
    /// The notes' highlight opacity.
    gloss: f32,
}
const PAPER: Palette = Palette {
    paper_top: rgb(255, 255, 255),
    paper_bottom: rgb(232, 238, 247),
    ruling: rgb(51, 85, 204),
    ruling_alpha: [0.065, 0.12],
    rim: rgb(26, 42, 63),
    link: rgb(60, 94, 212),
    dot_top: rgb(84, 118, 236),
    dot_bottom: rgb(40, 70, 186),
    shade: rgb(26, 42, 63),
    gloss: 0.16,
};

/// The mark's three notes (apex, left, right) and their radii, in design
/// units. Small sizes move them onto the pixel grid.
#[derive(Clone, Copy, Debug)]
struct Mark {
    notes: [[f32; 2]; 3],
    radii: [f32; 3],
    half_line: f32,
}
fn mark(px: u32) -> Mark {
    match px {
        // 16 px: 3-pixel notes at (8, 5), (4.5, 10.5) and (11.5, 10.5),
        // 1.1-pixel links, edges as near the pixel grid as the apex allows.
        0..=16 => Mark {
            notes: [[512.0, 320.0], [288.0, 672.0], [736.0, 672.0]],
            radii: [104.0, 100.0, 100.0],
            half_line: 36.0,
        },
        // 32 px: a 6-pixel apex at (16, 10), 5-pixel notes at (9.5, 21.5)
        // and (22.5, 21.5), 1.5-pixel links.
        17..=32 => Mark {
            notes: [[512.0, 320.0], [304.0, 688.0], [720.0, 688.0]],
            radii: [96.0, 80.0, 80.0],
            half_line: 24.0,
        },
        _ => Mark {
            notes: [[512.0, 320.0], [304.0, 688.0], [720.0, 688.0]],
            radii: [74.0; 3],
            half_line: 16.0 + (if px <= 64 { 6.0 } else { 0.0 }),
        },
    }
}

/// What else changes with the pixel size.
#[derive(Clone, Copy, Debug)]
struct Look {
    /// Graph ruling on (64 px and up) and the marks' soft shadows.
    ruling: bool,
    mark_shadow: f32,
    /// The tile's inner rim: width (design units) and opacity.
    rim: f32,
    rim_alpha: f32,
    /// The tile's drop shadow: offset, softness (sigma), opacity.
    shadow_y: f32,
    shadow_sigma: f32,
    shadow_alpha: f32,
    /// Samples per pixel along each axis.
    samples: u32,
}
fn look(px: u32) -> Look {
    let unit = CANVAS / px as f32; // design units per pixel
    Look {
        ruling: px >= 128,
        mark_shadow: if px < 64 { 0.0 } else { 0.20 },
        rim: (4.0f32).max(unit),
        rim_alpha: match px {
            0..=32 => 0.20,
            33..=64 => 0.12,
            _ => 0.07,
        },
        shadow_y: (10.0f32).max(0.5 * unit),
        shadow_sigma: (9.0f32).max(0.6 * unit),
        shadow_alpha: if px <= 32 { 0.22 } else { 0.30 },
        samples: match px {
            0..=64 => 8,
            65..=256 => 4,
            _ => 3,
        },
    }
}

// ---------------------------------------------------------------- shapes

/// Approximate signed distance to the superellipse tile (design units):
/// the implicit function over its gradient, exact on the edge.
fn tile_distance(x: f32, y: f32) -> f32 {
    let (qx, qy) = (
        ((x - TILE_C) / TILE_HALF).abs(),
        ((y - TILE_C) / TILE_HALF).abs(),
    );
    let g = (qx.powf(TILE_N) + qy.powf(TILE_N)).powf(1.0 / TILE_N);
    if g < 1e-4 {
        return -TILE_HALF;
    }
    let gx = (qx / g).powf(TILE_N - 1.0);
    let gy = (qy / g).powf(TILE_N - 1.0);
    TILE_HALF * (g - 1.0) / (gx * gx + gy * gy).sqrt().max(1e-4)
}
fn segment_distance(p: [f32; 2], a: [f32; 2], b: [f32; 2]) -> f32 {
    let (px, py) = (p[0] - a[0], p[1] - a[1]);
    let (bx, by) = (b[0] - a[0], b[1] - a[1]);
    let t = ((px * bx + py * by) / (bx * bx + by * by)).clamp(0.0, 1.0);
    let (dx, dy) = (px - bx * t, py - by * t);
    (dx * dx + dy * dy).sqrt()
}
fn circle_distance(p: [f32; 2], c: [f32; 2], r: f32) -> f32 {
    ((p[0] - c[0]).powi(2) + (p[1] - c[1]).powi(2)).sqrt() - r
}
/// How much of a sample (`aa` design units wide) a shape covers.
fn cover(d: f32, aa: f32) -> f32 {
    (0.5 - d / aa).clamp(0.0, 1.0)
}
/// A blurred edge's opacity: the shape convolved with a Gaussian.
fn soft(d: f32, sigma: f32) -> f32 {
    0.5 * erfc(d / (sigma * std::f32::consts::SQRT_2))
}
fn erfc(x: f32) -> f32 {
    // Abramowitz and Stegun 7.1.26 (error below 1.5e-7).
    let t = 1.0 / (1.0 + 0.327_591_1 * x.abs());
    let poly = t
        * (0.254_829_6
            + t * (-0.284_496_7 + t * (1.421_413_7 + t * (-1.453_152 + t * 1.061_405_4))));
    let e = poly * (-x * x).exp();
    if x >= 0.0 {
        e
    } else {
        2.0 - e
    }
}
fn mix(a: Rgb, b: Rgb, t: f32) -> Rgb {
    [
        a[0] + (b[0] - a[0]) * t,
        a[1] + (b[1] - a[1]) * t,
        a[2] + (b[2] - a[2]) * t,
    ]
}
/// `c` at `alpha` over `under` (both opaque colours).
fn over(under: Rgb, c: Rgb, alpha: f32) -> Rgb {
    mix(under, c, alpha.clamp(0.0, 1.0))
}

/// The tile's colour at one sample point (opaque; the caller applies the
/// tile's own coverage).
fn tile_colour(p: [f32; 2], aa: f32, d: f32, m: &Mark, l: &Look, c: &Palette) -> Rgb {
    // The paper, lighter at the top.
    let t = ((p[1] - (TILE_C - TILE_HALF)) / (2.0 * TILE_HALF)).clamp(0.0, 1.0);
    let mut out = mix(c.paper_top, c.paper_bottom, t * t * 0.35 + t * 0.65);
    // Graph ruling, centred on the tile: 12 squares across, a stronger
    // line every 4.
    if l.ruling {
        let step = 2.0 * TILE_HALF / 12.0;
        let line = |v: f32, every: f32, half: f32| {
            let r = (v - TILE_C).rem_euclid(step * every);
            cover(r.min(step * every - r) - half, aa)
        };
        let minor = line(p[0], 1.0, 1.3).max(line(p[1], 1.0, 1.3));
        let major = line(p[0], 4.0, 1.6).max(line(p[1], 4.0, 1.6));
        out = over(out, c.ruling, c.ruling_alpha[0] * minor);
        out = over(
            out,
            c.ruling,
            (c.ruling_alpha[1] - c.ruling_alpha[0]) * major,
        );
    }
    // The rim keeps a light tile's edge visible on white.
    let rim = (cover(d, aa) - cover(d + l.rim, aa)).max(0.0);
    out = over(out, c.rim, l.rim_alpha * rim);
    let links = segment_distance(p, m.notes[0], m.notes[1])
        .min(segment_distance(p, m.notes[0], m.notes[2]))
        - m.half_line;
    // The marks' soft shadow, lit from above.
    if l.mark_shadow > 0.0 {
        let q = [p[0], p[1] - 12.0];
        let mut s = soft(
            segment_distance(q, m.notes[0], m.notes[1])
                .min(segment_distance(q, m.notes[0], m.notes[2]))
                - m.half_line,
            8.0,
        ) * 0.6;
        for (n, r) in m.notes.iter().zip(m.radii) {
            s = s.max(soft(circle_distance(q, *n, r - 2.0), 11.0));
        }
        out = over(out, c.shade, l.mark_shadow * s);
    }
    out = over(out, c.link, cover(links, aa));
    // The notes, each lighter at its top.
    let (mut nearest, mut at) = (f32::MAX, 0);
    for (i, (n, r)) in m.notes.iter().zip(m.radii).enumerate() {
        let d = circle_distance(p, *n, r);
        if d < nearest {
            (nearest, at) = (d, i);
        }
    }
    let (n, r) = (m.notes[at], m.radii[at]);
    let shade = ((p[1] - (n[1] - r)) / (2.0 * r)).clamp(0.0, 1.0);
    // Small sizes keep the notes flat, in the links' colour, for contrast.
    let mut dot = if l.mark_shadow > 0.0 {
        mix(c.dot_top, c.dot_bottom, shade)
    } else {
        c.link
    };
    // A soft highlight high on each note (large sizes only).
    if l.mark_shadow > 0.0 {
        let h = circle_distance(p, [n[0] - 0.22 * r, n[1] - 0.30 * r], 0.38 * r);
        dot = over(dot, [1.0; 3], c.gloss * soft(h, 0.22 * r));
    }
    over(out, dot, cover(nearest, aa))
}

/// The icon at `px` pixels square: straight-alpha RGBA, 8 bits.
pub fn render(px: u32) -> Vec<u8> {
    let (m, l, c) = (mark(px), look(px), &PAPER);
    let unit = CANVAS / px as f32;
    let n = l.samples;
    let aa = unit / n as f32;
    let mut out = Vec::with_capacity((px * px * 4) as usize);
    for y in 0..px {
        for x in 0..px {
            let (cx, cy) = ((x as f32 + 0.5) * unit, (y as f32 + 0.5) * unit);
            // The drop shadow, from the pixel centre (premultiplied black).
            let shadow = l.shadow_alpha * soft(tile_distance(cx, cy - l.shadow_y), l.shadow_sigma);
            // The tile, supersampled (premultiplied).
            let mut sum = [0.0f32; 4];
            for sy in 0..n {
                for sx in 0..n {
                    let p = [
                        (x as f32 + (sx as f32 + 0.5) / n as f32) * unit,
                        (y as f32 + (sy as f32 + 0.5) / n as f32) * unit,
                    ];
                    let d = tile_distance(p[0], p[1]);
                    let inside = cover(d, aa);
                    if inside > 0.0 {
                        let col = tile_colour(p, aa, d, &m, &l, c);
                        for k in 0..3 {
                            sum[k] += col[k] * inside;
                        }
                        sum[3] += inside;
                    }
                }
            }
            let count = (n * n) as f32;
            let tile = sum.map(|v| v / count);
            let a = tile[3] + shadow * (1.0 - tile[3]);
            for v in &tile[..3] {
                let v = if a > 0.0 { v / a } else { 0.0 };
                out.push((v.clamp(0.0, 1.0) * 255.0).round() as u8);
            }
            out.push((a.clamp(0.0, 1.0) * 255.0).round() as u8);
        }
    }
    out
}
