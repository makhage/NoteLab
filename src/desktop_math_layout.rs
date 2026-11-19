//! Typesetting: a parsed formula as boxes with a width, ascent and descent,
//! measured with egui's fonts and positioned by TeX's rules, simplified:
//! spacing by atom class, script shifts, fraction and radical clearances,
//! limits, stretchy delimiters and arrays. Glyph runs are egui galleys;
//! rules, radicals, large delimiters and accents are drawn shapes.
//!
//! Coordinates inside a box are relative to its left end on the baseline,
//! with y pointing down (so the top of a box is at `-ascent`).
use super::egui;
use super::parse::{styled_char, Accent, Array, ArrayKind, Class, Limits, Node, Style, Variant};
use egui::epaint::{
    text::{LayoutJob, TextFormat},
    Fonts, Galley, Mesh, Shape, Stroke,
};
use egui::{pos2, vec2, Color32, FontFamily, FontId, Pos2, Vec2};
use std::sync::Arc;

/// A formula larger than this (points, items) is shown as plain text.
pub(super) const MAX_EXTENT: f32 = 12_000.0;
pub(super) const MAX_ITEMS: usize = 20_000;

/// One painted piece of a formula.
pub(super) enum Item {
    /// A glyph run; `pos` is the galley's top-left corner.
    Text { pos: Pos2, galley: Arc<Galley> },
    Line {
        a: Pos2,
        b: Pos2,
        width: f32,
        color: Color32,
    },
    Path {
        points: Vec<Pos2>,
        width: f32,
        color: Color32,
    },
    /// A stroke of varying width: its two edges, point by point.
    Fill {
        left: Vec<Pos2>,
        right: Vec<Pos2>,
        color: Color32,
    },
    Dot {
        center: Pos2,
        radius: f32,
        color: Color32,
    },
}

impl Item {
    fn shift(&mut self, d: Vec2) {
        match self {
            Item::Text { pos, .. } => *pos += d,
            Item::Line { a, b, .. } => {
                *a += d;
                *b += d;
            }
            Item::Path { points, .. } => points.iter_mut().for_each(|p| *p += d),
            Item::Fill { left, right, .. } => {
                left.iter_mut().for_each(|p| *p += d);
                right.iter_mut().for_each(|p| *p += d);
            }
            Item::Dot { center, .. } => *center += d,
        }
    }
}

/// A laid-out box.
#[derive(Default)]
pub(super) struct MBox {
    pub width: f32,
    pub ascent: f32,
    pub descent: f32,
    /// How far the ink leans past the advance (italic correction).
    pub italic: f32,
    pub items: Vec<Item>,
}

impl MBox {
    fn space(width: f32) -> Self {
        Self {
            width,
            ..Self::default()
        }
    }
    pub(super) fn height(&self) -> f32 {
        self.ascent + self.descent
    }
    /// Add `other` with its origin at (`dx`, `dy`) (y down).
    fn add(&mut self, other: MBox, dx: f32, dy: f32) {
        self.ascent = self.ascent.max(other.ascent - dy);
        self.descent = self.descent.max(other.descent + dy);
        let d = vec2(dx, dy);
        self.items.extend(other.items.into_iter().map(|mut item| {
            item.shift(d);
            item
        }));
    }
    fn line(&mut self, a: Pos2, b: Pos2, width: f32, color: Color32) {
        self.items.push(Item::Line { a, b, width, color });
    }
    fn path(&mut self, points: Vec<Pos2>, width: f32, color: Color32) {
        self.items.push(Item::Path {
            points,
            width,
            color,
        });
    }
    /// Move the contents down by `dy` (up when negative).
    fn lower(mut self, dy: f32) -> Self {
        let d = vec2(0.0, dy);
        self.items.iter_mut().for_each(|i| i.shift(d));
        self.ascent -= dy;
        self.descent += dy;
        self
    }
}

/// Fonts, sizes and colors for one formula, measured once.
pub(super) struct Kit {
    math: FontFamily,
    text: FontFamily,
    /// Whether the math face (with Unicode math letters) is present.
    unicode: bool,
    /// The text-style em, in points.
    size: f32,
    /// Text inside formulas keeps the paragraph's size.
    text_scale: f32,
    pub ink: Color32,
    muted: Color32,
    ppp: f32,
    /// Math axis and x-height as fractions of the em.
    axis: f32,
    x_height: f32,
}

/// Ink extent (ascent, descent) of a galley's first row, from its baseline.
fn ink(galley: &Galley) -> Option<(f32, f32)> {
    let row = galley.rows.first()?;
    let baseline = row.glyphs.first()?.pos.y;
    let bounds = galley.mesh_bounds;
    (bounds.is_positive() && bounds.is_finite())
        .then(|| (baseline - bounds.min.y, bounds.max.y - baseline))
}

impl Kit {
    pub(super) fn new(fonts: &Fonts, size: f32, ink_color: Color32, muted: Color32) -> Self {
        let name = FontFamily::Name(super::FAMILY.into());
        let unicode = fonts.families().contains(&name);
        let math = if unicode {
            name
        } else {
            FontFamily::Proportional
        };
        let probe = 48.0;
        let measure = |family: &FontFamily, text: &str| {
            ink(&fonts.layout_no_wrap(
                text.into(),
                FontId::new(probe, family.clone()),
                Color32::WHITE,
            ))
        };
        let x_math = measure(&math, if unicode { "𝑥" } else { "x" })
            .map(|(a, _)| a / probe)
            .filter(|v| (0.3..0.7).contains(v))
            .unwrap_or(0.45);
        let x_text = measure(&FontFamily::Proportional, "x")
            .map(|(a, _)| a / probe)
            .filter(|v| (0.3..0.7).contains(v))
            .unwrap_or(x_math);
        // Match the math face's x-height to the text's, as browsers' math
        // renderers do, so formulas sit evenly in a line of text.
        let scale = if unicode {
            (x_text / x_math).clamp(1.0, 1.2)
        } else {
            1.0
        };
        let axis = measure(&math, "+")
            .map(|(a, d)| (a - d) / 2.0 / probe)
            .filter(|v| (0.15..0.4).contains(v))
            .unwrap_or(0.25);
        let size = if size.is_finite() {
            size.clamp(4.0, 200.0)
        } else {
            17.0
        };
        Self {
            math,
            text: FontFamily::Proportional,
            unicode,
            size: size * scale,
            text_scale: 1.0 / scale,
            ink: ink_color,
            muted,
            ppp: fonts.pixels_per_point().max(0.5),
            axis,
            x_height: x_math,
        }
    }
}

/// Typeset `nodes`. `None` when the result is too large to show.
pub(super) fn typeset(fonts: &Fonts, kit: &Kit, nodes: &[Node], display: bool) -> Option<MBox> {
    let cx = Cx {
        fonts,
        kit,
        style: if display { Style::Display } else { Style::Text },
        cramped: false,
        color: kit.ink,
    };
    let mut b = cx.hlist(nodes, None);
    b.width = b.width.max(0.0);
    let fits = b.width.is_finite()
        && b.ascent.is_finite()
        && b.descent.is_finite()
        && b.width <= MAX_EXTENT
        && b.height() <= MAX_EXTENT
        && b.items.len() <= MAX_ITEMS;
    fits.then_some(b)
}

/// The fallback: plain Unicode text in italics.
pub(super) fn plain(fonts: &Fonts, kit: &Kit, text: &str) -> MBox {
    let cx = Cx {
        fonts,
        kit,
        style: Style::Text,
        cramped: false,
        color: kit.ink,
    };
    cx.run(text, &kit.text, kit.size * kit.text_scale, true, kit.ink)
}

/// TeX's spacing between atom classes, in mu (1/18 em). Negative entries
/// apply only in display and text styles.
fn space(left: Class, right: Class, tight: bool) -> f32 {
    use Class::*;
    let index = |c: Class| match c {
        Ord => 0,
        Op => 1,
        Bin => 2,
        Rel => 3,
        Open => 4,
        Close => 5,
        Punct => 6,
        Inner => 7,
    };
    const TABLE: [[i8; 8]; 8] = [
        [0, 1, -2, -3, 0, 0, 0, -1],
        [1, 1, 0, -3, 0, 0, 0, -1],
        [-2, -2, 0, 0, -2, 0, 0, -2],
        [-3, -3, 0, 0, -3, 0, 0, -3],
        [0, 0, 0, 0, 0, 0, 0, 0],
        [0, 1, -2, -3, 0, 0, 0, -1],
        [-1, -1, 0, -1, -1, -1, -1, -1],
        [-1, 1, -2, -3, -1, 0, -1, -1],
    ];
    let v = TABLE[index(left)][index(right)];
    if v < 0 && tight {
        return 0.0;
    }
    match v.abs() {
        1 => 3.0,
        2 => 4.0,
        3 => 5.0,
        _ => 0.0,
    }
}

#[derive(Clone, Copy)]
struct Cx<'a> {
    fonts: &'a Fonts,
    kit: &'a Kit,
    style: Style,
    cramped: bool,
    color: Color32,
}

fn smaller(style: Style) -> Style {
    match style {
        Style::Display | Style::Text => Style::Script,
        _ => Style::ScriptScript,
    }
}
fn fraction_style(style: Style) -> Style {
    match style {
        Style::Display => Style::Text,
        Style::Text => Style::Script,
        _ => Style::ScriptScript,
    }
}

impl<'a> Cx<'a> {
    fn em(&self) -> f32 {
        let factor = match self.style {
            Style::Display | Style::Text => 1.0,
            Style::Script => 0.7,
            Style::ScriptScript => 0.5,
        };
        // Quarter-point steps keep the glyph atlas small.
        ((self.kit.size * factor) * 4.0).round().max(4.0) / 4.0
    }
    fn with(&self, style: Style, cramped: bool) -> Self {
        Self {
            style,
            cramped,
            ..*self
        }
    }
    fn axis(&self) -> f32 {
        self.kit.axis * self.em()
    }
    fn x_height(&self) -> f32 {
        self.kit.x_height * self.em()
    }
    fn rule(&self) -> f32 {
        (0.045 * self.em()).max(1.0 / self.kit.ppp)
    }
    fn tight(&self) -> bool {
        self.style >= Style::Script
    }

    /// A run of glyphs in one face.
    fn run(
        &self,
        text: &str,
        family: &FontFamily,
        size: f32,
        italics: bool,
        color: Color32,
    ) -> MBox {
        let job = LayoutJob::single_section(
            text.to_owned(),
            TextFormat {
                font_id: FontId::new(size, family.clone()),
                color,
                italics,
                ..Default::default()
            },
        );
        let galley = self.fonts.layout_job(job);
        let (baseline, width) = galley.rows.first().map_or((size * 0.8, 0.0), |row| {
            (
                row.glyphs.first().map_or(size * 0.8, |g| g.pos.y),
                row.rect.width(),
            )
        });
        let (ascent, descent) = ink(&galley).unwrap_or((0.0, 0.0));
        let italic = (galley.mesh_bounds.max.x - width).max(0.0);
        MBox {
            width,
            ascent: ascent.max(0.0),
            descent: descent.max(0.0),
            italic: if italic.is_finite() { italic } else { 0.0 },
            items: vec![Item::Text {
                pos: pos2(0.0, -baseline),
                galley,
            }],
        }
    }

    /// Letters, digits or a symbol in a math face.
    fn atom(&self, text: &str, variant: Variant) -> MBox {
        let em = self.em();
        let font = FontId::new(em, self.kit.math.clone());
        let mut mapped = String::with_capacity(text.len());
        let (mut faux_italic, mut faux_bold) = (false, false);
        for c in text.chars() {
            let styled = styled_char(c, variant)
                .filter(|s| self.kit.unicode && *s != c && self.fonts.has_glyph(&font, *s));
            match styled {
                Some(s) => mapped.push(s),
                None => {
                    mapped.push(c);
                    let letter = c.is_alphabetic();
                    faux_italic |= letter
                        && match variant {
                            Variant::Normal => {
                                c.is_ascii_alphabetic() || styled_char(c, Variant::Normal).is_some()
                            }
                            Variant::Italic | Variant::BoldItalic => true,
                            _ => false,
                        };
                    faux_bold |= matches!(variant, Variant::Bold | Variant::BoldItalic);
                }
            }
        }
        let mut b = self.run(&mapped, &self.kit.math, em, faux_italic, self.color);
        if faux_bold {
            embolden(&mut b, 0.035 * em);
        }
        b
    }

    fn hlist(&self, nodes: &[Node], lead: Option<Class>) -> MBox {
        let parts: Vec<(MBox, Option<Class>)> = nodes.iter().map(|n| self.node(n)).collect();
        let mut classes: Vec<Option<Class>> = parts.iter().map(|(_, c)| *c).collect();
        // A binary operator with nothing to combine on its left is ordinary.
        let mut prev = lead;
        for class in classes.iter_mut().flatten() {
            if *class == Class::Bin
                && matches!(
                    prev,
                    None | Some(Class::Bin | Class::Op | Class::Rel | Class::Open | Class::Punct)
                )
            {
                *class = Class::Ord;
            }
            prev = Some(*class);
        }
        let mut next = None;
        for class in classes.iter_mut().rev().flatten() {
            if *class == Class::Bin
                && matches!(next, None | Some(Class::Rel | Class::Close | Class::Punct))
            {
                *class = Class::Ord;
            }
            next = Some(*class);
        }
        let tight = self.tight();
        let mu = self.em() / 18.0;
        let mut out = MBox::default();
        let mut x = 0.0;
        let mut prev = lead;
        let single = parts.len() == 1;
        for ((b, _), class) in parts.into_iter().zip(classes) {
            if let Some(class) = class {
                if let Some(p) = prev {
                    x += space(p, class, tight) * mu;
                }
                prev = Some(class);
            }
            let width = b.width;
            if single {
                out.italic = b.italic;
            }
            out.add(b, x, 0.0);
            x += width;
        }
        out.width = x;
        out
    }

    fn node(&self, node: &Node) -> (MBox, Option<Class>) {
        let em = self.em();
        match node {
            Node::Atom {
                text,
                class,
                variant,
            } => (self.atom(text, *variant), Some(*class)),
            Node::Op {
                text,
                symbol,
                integral,
                ..
            } => (self.op(text, *symbol, *integral), Some(Class::Op)),
            Node::Group(nodes) => (self.hlist(nodes, None), Some(Class::Ord)),
            Node::Frac {
                num,
                den,
                rule,
                style,
                open,
                close,
            } => (
                self.frac(num, den, *rule, *style, open, close),
                Some(Class::Inner),
            ),
            Node::Scripts { base, sup, sub } => self.scripts(base, sup.as_deref(), sub.as_deref()),
            Node::Sqrt { index, body } => (self.sqrt(index.as_deref(), body), Some(Class::Ord)),
            Node::Fenced { open, body, close } => {
                (self.fenced(open, body, close), Some(Class::Inner))
            }
            Node::Middle(d) => (self.delimiter(d, 0.0), Some(Class::Rel)),
            Node::Big { delim, size, class } => {
                let target = [1.2, 1.8, 2.4, 3.0][usize::from((*size).clamp(1, 4) - 1)] * em;
                (self.sized_delimiter(delim, target), Some(*class))
            }
            Node::Array(array) => {
                let delimited = !array.open.is_empty() || !array.close.is_empty();
                (
                    self.array(array),
                    Some(if delimited { Class::Inner } else { Class::Ord }),
                )
            }
            Node::Accent { kind, body } => (self.accent(*kind, body), Some(Class::Ord)),
            Node::Text { text, bold, italic } => {
                let size = em * self.kit.text_scale;
                let mut b = self.run(text, &self.kit.text, size, *italic, self.color);
                if *bold {
                    embolden(&mut b, 0.035 * size);
                }
                (b, Some(Class::Ord))
            }
            Node::Space(w) => (MBox::space(w * em), None),
            Node::Styled { style, body } => (
                self.with(*style, self.cramped && *style == self.style)
                    .hlist(body, None),
                Some(Class::Ord),
            ),
            Node::Color { color, body } => {
                let color = color.map_or(self.kit.ink, |[r, g, b]| Color32::from_rgb(r, g, b));
                (
                    Cx { color, ..*self }.hlist(body, None),
                    first_class(body).or(Some(Class::Ord)),
                )
            }
            Node::Class { class, body } => (self.hlist(body, None), Some(*class)),
            Node::OverUnder {
                base,
                over,
                under,
                brace,
            } => {
                let class = match base.as_slice() {
                    [Node::Atom { class, .. }] => *class,
                    _ => Class::Ord,
                };
                (
                    self.over_under(base, over.as_deref(), under.as_deref(), *brace),
                    Some(class),
                )
            }
            Node::XArrow { left, over, under } => {
                (self.xarrow(*left, over, under), Some(Class::Rel))
            }
            Node::Boxed(body) => (self.boxed(body), Some(Class::Ord)),
            Node::Phantom {
                body,
                width,
                height,
            } => {
                let mut b = self.hlist(body, None);
                b.items.clear();
                if !width {
                    b.width = 0.0;
                }
                if !height {
                    b.ascent = 0.0;
                    b.descent = 0.0;
                }
                (b, Some(Class::Ord))
            }
            Node::Not(body) => {
                let class = first_class(body).unwrap_or(Class::Rel);
                let mut b = self.hlist(body, None);
                let w = b.width.max(0.5 * em);
                let c = pos2(w / 2.0, -self.axis());
                let (dx, dy) = (0.17 * em, 0.42 * em);
                b.line(
                    pos2(c.x - dx, c.y + dy),
                    pos2(c.x + dx, c.y - dy),
                    self.rule() * 1.2,
                    self.color,
                );
                b.width = w;
                b.ascent = b.ascent.max(self.axis() + dy);
                b.descent = b.descent.max(dy - self.axis());
                (b, Some(class))
            }
            Node::Cancel(body) => {
                let mut b = self.hlist(body, None);
                let (a, d, w) = (b.ascent, b.descent, b.width);
                b.line(pos2(0.0, d), pos2(w, -a), self.rule(), self.color);
                (b, Some(Class::Ord))
            }
            Node::Unknown(name) => (
                self.run(name, &self.kit.math, em, false, self.kit.muted),
                Some(Class::Ord),
            ),
        }
    }

    /// An operator name (upright), or a large operator symbol: larger in
    /// display style and centred on the math axis.
    fn op(&self, text: &str, symbol: bool, integral: bool) -> MBox {
        let em = self.em();
        if !symbol {
            let text = text.replace(' ', "\u{2009}");
            return self.atom(&text, Variant::Upright);
        }
        let natural = self.run(text, &self.kit.math, em, false, self.color);
        let height = natural.height();
        let target = match (self.style, integral) {
            (Style::Display, false) => 1.45 * em,
            (Style::Display, true) => 2.2 * em,
            (Style::Text, false) => 1.0 * em,
            (Style::Text, true) => 1.15 * em,
            _ => height,
        };
        let b = if height > 0.0 && target > height * 1.03 {
            let factor = (target / height).clamp(1.0, 3.0);
            self.run(
                text,
                &self.kit.math,
                ((em * factor) * 4.0).round() / 4.0,
                false,
                self.color,
            )
        } else {
            natural
        };
        let shift = (b.ascent - b.descent) / 2.0 - self.axis();
        b.lower(shift)
    }

    fn scripts(
        &self,
        base: &Node,
        sup: Option<&[Node]>,
        sub: Option<&[Node]>,
    ) -> (MBox, Option<Class>) {
        let (limits, integral) = match base {
            Node::Op {
                limits, integral, ..
            } => (
                match limits {
                    Limits::Above => true,
                    Limits::Beside => false,
                    Limits::Auto => self.style == Style::Display,
                },
                *integral,
            ),
            Node::OverUnder { brace: Some(_), .. } => (true, false),
            _ => (false, false),
        };
        let char_base = matches!(base, Node::Atom { .. });
        let (b, class) = self.node(base);
        let sup_cx = self.with(smaller(self.style), self.cramped);
        let sub_cx = self.with(smaller(self.style), true);
        let sup = sup.map(|s| sup_cx.hlist(s, None));
        let sub = sub.map(|s| sub_cx.hlist(s, None));
        let out = if limits {
            self.limits(b, sup, sub)
        } else {
            self.attach(b, char_base, integral, sup, sub)
        };
        (out, class)
    }

    /// Scripts beside the base (TeX's rule 18).
    fn attach(
        &self,
        base: MBox,
        char_base: bool,
        integral: bool,
        sup: Option<MBox>,
        sub: Option<MBox>,
    ) -> MBox {
        let em = self.em();
        let script_em = self.with(smaller(self.style), false).em();
        let x_height = self.x_height();
        let theta = self.rule();
        let (mut u, mut v) = if char_base {
            (0.0, 0.0)
        } else {
            (
                base.ascent - 0.386 * script_em,
                base.descent + 0.05 * script_em,
            )
        };
        if let Some(sup) = &sup {
            let p = if self.cramped {
                0.289
            } else if self.style == Style::Display {
                0.413
            } else {
                0.363
            } * em;
            u = u.max(p).max(sup.descent + 0.25 * x_height);
        }
        if let Some(sub) = &sub {
            if sup.is_none() {
                v = v.max(0.15 * em).max(sub.ascent - 0.8 * x_height);
            } else {
                v = v.max(0.247 * em);
            }
        }
        if let (Some(sup), Some(sub)) = (&sup, &sub) {
            let gap = (u - sup.descent) - (sub.ascent - v);
            if gap < 4.0 * theta {
                v += 4.0 * theta - gap;
                let psi = 0.8 * x_height - (u - sup.descent);
                if psi > 0.0 {
                    u += psi;
                    v -= psi;
                }
            }
        }
        let width = base.width;
        let italic = base.italic;
        let mut out = MBox::default();
        out.add(base, 0.0, 0.0);
        let script_space = 0.05 * em;
        let mut right = width;
        if let Some(sup) = sup {
            let x = width + italic;
            right = right.max(x + sup.width);
            out.add(sup, x, -u);
        }
        if let Some(sub) = sub {
            let x = if integral {
                width - italic * 0.8
            } else {
                width
            };
            right = right.max(x + sub.width);
            out.add(sub, x, v);
        }
        out.width = right + script_space;
        out
    }

    /// Scripts above and below the base (TeX's rule 13a).
    fn limits(&self, base: MBox, sup: Option<MBox>, sub: Option<MBox>) -> MBox {
        let em = self.em();
        let width = base
            .width
            .max(sup.as_ref().map_or(0.0, |b| b.width))
            .max(sub.as_ref().map_or(0.0, |b| b.width));
        let (base_ascent, base_descent) = (base.ascent, base.descent);
        let mut out = MBox::default();
        out.add(base_center(base, width), 0.0, 0.0);
        if let Some(sup) = sup {
            let gap = (0.111 * em).max(0.2 * em - sup.descent);
            let y = -(base_ascent + gap + sup.descent);
            let top = -y + sup.ascent + 0.1 * em;
            out.add(base_center(sup, width), 0.0, y);
            out.ascent = out.ascent.max(top);
        }
        if let Some(sub) = sub {
            let gap = (0.167 * em).max(0.6 * em - sub.ascent);
            let y = base_descent + gap + sub.ascent;
            let bottom = y + sub.descent + 0.1 * em;
            out.add(base_center(sub, width), 0.0, y);
            out.descent = out.descent.max(bottom);
        }
        out.width = width;
        out
    }

    /// A fraction (TeX's rule 15), optionally without its rule (`\binom`)
    /// and between delimiters.
    fn frac(
        &self,
        num: &[Node],
        den: &[Node],
        rule: bool,
        style: Option<Style>,
        open: &str,
        close: &str,
    ) -> MBox {
        let cx = style.map_or(*self, |s| self.with(s, self.cramped));
        let em = cx.em();
        let display = cx.style == Style::Display;
        let n = cx
            .with(fraction_style(cx.style), cx.cramped)
            .hlist(num, None);
        let d = cx.with(fraction_style(cx.style), true).hlist(den, None);
        let theta = cx.rule();
        let axis = cx.axis();
        let (mut u, mut v) = if display {
            (0.677 * em, 0.686 * em)
        } else {
            (if rule { 0.394 } else { 0.444 } * em, 0.345 * em)
        };
        if rule {
            let phi = if display { 3.0 * theta } else { theta };
            let above = (u - n.descent) - (axis + theta / 2.0);
            if above < phi {
                u += phi - above;
            }
            let below = (axis - theta / 2.0) - (d.ascent - v);
            if below < phi {
                v += phi - below;
            }
        } else {
            let phi = if display { 7.0 * theta } else { 3.0 * theta };
            let clear = (u - n.descent) - (d.ascent - v);
            if clear < phi {
                u += (phi - clear) / 2.0;
                v += (phi - clear) / 2.0;
            }
        }
        let inner = n.width.max(d.width);
        let pad = 0.12 * em;
        let width = inner + 2.0 * pad;
        let mut out = MBox::default();
        let (nw, dw) = (n.width, d.width);
        out.add(n, (width - nw) / 2.0, -u);
        out.add(d, (width - dw) / 2.0, v);
        if rule {
            out.line(
                pos2(pad * 0.5, -axis),
                pos2(width - pad * 0.5, -axis),
                theta,
                cx.color,
            );
        }
        out.width = width;
        if open.is_empty() && close.is_empty() {
            return out;
        }
        cx.wrap(open, out, close)
    }

    /// `inner` between two delimiters sized to it.
    fn wrap(&self, open: &str, inner: MBox, close: &str) -> MBox {
        let target = self.delimiter_size(inner.ascent, inner.descent);
        let mut out = MBox::default();
        let mut x = 0.0;
        let gap = if open.is_empty() && close.is_empty() {
            0.0
        } else {
            0.04 * self.em()
        };
        for (part, pad) in [
            (self.delimiter(open, target), gap),
            (inner, gap),
            (self.delimiter(close, target), 0.0),
        ] {
            let w = part.width;
            out.add(part, x, 0.0);
            x += w + pad;
        }
        out.width = x;
        out
    }

    /// The size `\left`/`\right` give a delimiter around this extent.
    fn delimiter_size(&self, ascent: f32, descent: f32) -> f32 {
        let axis = self.axis();
        let total = 2.0 * (ascent - axis).max(descent + axis);
        (total * 0.901).max(total - 0.5 * self.em())
    }

    /// A delimiter at least `target` tall: the font's glyph when that is
    /// large enough, a drawn shape otherwise.
    fn delimiter(&self, d: &str, target: f32) -> MBox {
        if d.is_empty() {
            return MBox::space(0.12 * self.em());
        }
        let glyph = self.atom(d, Variant::Upright);
        if target <= glyph.height() * 1.08 {
            return glyph;
        }
        self.sized_delimiter(d, target)
    }

    /// A delimiter exactly `target` tall, centred on the axis.
    fn sized_delimiter(&self, d: &str, target: f32) -> MBox {
        let em = self.em();
        if d.is_empty() {
            return MBox::space(0.12 * em);
        }
        let target = target.clamp(0.6 * em, MAX_EXTENT / 2.0);
        if let Some(b) = self.drawn(d, target) {
            return b;
        }
        // No drawn shape for this one (arrows): scale the glyph.
        let natural = self.atom(d, Variant::Upright);
        let h = natural.height();
        if h <= 0.0 {
            return natural;
        }
        let size = (em * target / h).clamp(em, 6.0 * em);
        let b = self.run(
            d,
            &self.kit.math,
            (size * 4.0).round() / 4.0,
            false,
            self.color,
        );
        let shift = (b.ascent - b.descent) / 2.0 - self.axis();
        b.lower(shift)
    }

    /// Stroked or filled delimiter shapes, `h` tall around the axis.
    fn drawn(&self, d: &str, h: f32) -> Option<MBox> {
        let em = self.em();
        let top = -(self.axis() + h / 2.0);
        let bottom = h / 2.0 - self.axis();
        let mid = -self.axis();
        let color = self.color;
        let line = (0.05 * em).max(1.0 / self.kit.ppp);
        let heavy = ((0.07 + 0.008 * h / em).min(0.1) * em).max(1.2 / self.kit.ppp);
        let mut b = MBox {
            ascent: -top,
            descent: bottom,
            ..MBox::default()
        };
        let mirror = |points: Vec<Pos2>, w: f32| -> Vec<Pos2> {
            points.into_iter().map(|p| pos2(w - p.x, p.y)).collect()
        };
        match d {
            "(" | ")" | "⟮" | "⟯" => {
                let w = (0.3 + 0.05 * (h / em).min(6.0)).min(0.62) * em;
                let (xr, xl) = (w - 0.06 * em, 0.1 * em + heavy / 2.0);
                let r = (h / 2.0).min(1.1 * em);
                let mut center = Vec::new();
                quad(
                    &mut center,
                    pos2(xr, top + heavy * 0.3),
                    pos2(xl, top + r * 0.45),
                    pos2(xl, top + r),
                    12,
                );
                if bottom - r > top + r {
                    center.push(pos2(xl, bottom - r));
                }
                quad(
                    &mut center,
                    pos2(xl, bottom - r),
                    pos2(xl, bottom - r * 0.45),
                    pos2(xr, bottom - heavy * 0.3),
                    12,
                );
                let center = if d == "(" || d == "⟮" {
                    center
                } else {
                    mirror(center, w)
                };
                let widths = profile(&center, heavy * 0.32, heavy);
                b.items.push(tapered(&center, &widths, color));
                b.width = w;
            }
            "{" | "}" => {
                let w = (0.42 + 0.04 * (h / em).min(6.0)).min(0.7) * em;
                let (xr, xm, xl) = (w - 0.06 * em, w / 2.0, 0.08 * em);
                let r = (h / 4.0).min(0.3 * em);
                let mut center = Vec::new();
                quad(
                    &mut center,
                    pos2(xr, top + heavy * 0.3),
                    pos2(xm, top + heavy * 0.3),
                    pos2(xm, top + r),
                    8,
                );
                quad(
                    &mut center,
                    pos2(xm, mid - r),
                    pos2(xm, mid),
                    pos2(xl, mid),
                    8,
                );
                quad(
                    &mut center,
                    pos2(xl, mid),
                    pos2(xm, mid),
                    pos2(xm, mid + r),
                    8,
                );
                quad(
                    &mut center,
                    pos2(xm, bottom - r),
                    pos2(xm, bottom - heavy * 0.3),
                    pos2(xr, bottom - heavy * 0.3),
                    8,
                );
                let center = if d == "{" { center } else { mirror(center, w) };
                // Thin at the tips and the middle point, full on the spine.
                let n = center.len().max(1) as f32;
                let widths: Vec<f32> = (0..center.len())
                    .map(|i| {
                        let s = i as f32 / (n - 1.0).max(1.0);
                        let quarter = (s * 4.0).fract();
                        let k = match (s * 4.0) as usize {
                            0 => quarter,
                            1 => 1.0 - quarter,
                            2 => quarter,
                            _ => 1.0 - quarter,
                        };
                        heavy
                            * (0.3
                                + 0.7 * (k * std::f32::consts::FRAC_PI_2).sin().max(0.0).powf(0.6))
                    })
                    .collect();
                b.items.push(tapered(&center, &widths, color));
                b.width = w;
            }
            "[" | "]" | "⌊" | "⌋" | "⌈" | "⌉" => {
                let w = 0.38 * em;
                let (xl, xr) = (0.1 * em + line / 2.0, w - 0.05 * em);
                let (t, bt) = (top + line / 2.0, bottom - line / 2.0);
                let points = match d {
                    "[" | "]" => vec![pos2(xr, t), pos2(xl, t), pos2(xl, bt), pos2(xr, bt)],
                    "⌊" | "⌋" => vec![pos2(xl, top), pos2(xl, bt), pos2(xr, bt)],
                    _ => vec![pos2(xr, t), pos2(xl, t), pos2(xl, bottom)],
                };
                let points = if matches!(d, "[" | "⌊" | "⌈") {
                    points
                } else {
                    mirror(points, w)
                };
                b.path(points, line, color);
                b.width = w;
            }
            "|" => {
                let w = 0.28 * em;
                b.line(pos2(w / 2.0, top), pos2(w / 2.0, bottom), line, color);
                b.width = w;
            }
            "‖" => {
                let w = 0.44 * em;
                for x in [w / 2.0 - 0.08 * em, w / 2.0 + 0.08 * em] {
                    b.line(pos2(x, top), pos2(x, bottom), line, color);
                }
                b.width = w;
            }
            "⟨" | "⟩" => {
                let w = (0.3 + 0.07 * (h / em).min(5.0)).min(0.62) * em;
                let (xl, xr) = (0.08 * em, w - 0.08 * em);
                let points = vec![pos2(xr, top), pos2(xl, mid), pos2(xr, bottom)];
                let points = if d == "⟨" {
                    points
                } else {
                    mirror(points, w)
                };
                b.path(points, line, color);
                b.width = w;
            }
            "/" | "∖" => {
                let w = (0.1 * em + 0.3 * h).min(1.4 * em);
                let (xl, xr) = (0.05 * em, w - 0.05 * em);
                let points = if d == "/" {
                    vec![pos2(xr, top), pos2(xl, bottom)]
                } else {
                    vec![pos2(xl, top), pos2(xr, bottom)]
                };
                b.path(points, line, color);
                b.width = w;
            }
            _ => return None,
        }
        Some(b)
    }

    /// `\sqrt` with a drawn radical sign and overline (TeX's rule 11).
    fn sqrt(&self, index: Option<&[Node]>, body: &[Node]) -> MBox {
        let em = self.em();
        let body = self.with(self.style, true).hlist(body, None);
        let theta = self.rule();
        let gap = if self.style == Style::Display {
            theta + 0.25 * self.x_height()
        } else {
            1.25 * theta
        };
        let top = -(body.ascent.max(self.x_height()) + gap + theta / 2.0);
        let bottom = body.descent.max(0.05 * em) + 0.05 * em;
        let total = bottom - top;
        let sign = (0.5 * em + 0.08 * total).min(1.0 * em);
        let index = index.map(|i| self.with(Style::ScriptScript, false).hlist(i, None));
        let lead = index
            .as_ref()
            .map_or(0.0, |i| (0.1 * em + i.width - 0.55 * sign).max(0.0));
        let tick_y = bottom - (0.42 * total).min(0.55 * em);
        let heavy = theta * 2.0;
        let x0 = lead + 0.06 * em;
        let p1 = pos2(x0 + 0.14 * sign, tick_y - 0.04 * em);
        let p2 = pos2(x0 + 0.45 * sign, bottom);
        let p3 = pos2(lead + sign, top);
        let end = lead + sign + body.width + 0.1 * em;
        let mut out = MBox::default();
        if let Some(i) = index {
            let raise = bottom - 0.6 * total;
            let iw = i.width;
            out.add(
                i,
                (lead + 0.55 * sign - iw - 0.05 * em).max(0.0),
                raise - 0.05 * em,
            );
        }
        out.line(pos2(x0, tick_y + 0.02 * em), p1, theta, self.color);
        out.line(p1, p2, heavy, self.color);
        out.path(vec![p2, p3, pos2(end, top)], theta, self.color);
        let body_width = body.width;
        out.add(body, lead + sign + 0.04 * em, 0.0);
        out.ascent = out.ascent.max(-top + theta / 2.0 + theta);
        out.descent = out.descent.max(bottom + theta / 2.0);
        out.width = lead + sign + body_width + 0.15 * em;
        out
    }

    fn fenced(&self, open: &str, body: &[Node], close: &str) -> MBox {
        // Split at `\middle` so every delimiter gets one size.
        let mut segments: Vec<(MBox, Option<&str>)> = Vec::new();
        let mut start = 0;
        for (i, node) in body.iter().enumerate() {
            if let Node::Middle(d) = node {
                segments.push((self.hlist(&body[start..i], None), Some(d.as_str())));
                start = i + 1;
            }
        }
        segments.push((self.hlist(&body[start..], None), None));
        let ascent = segments.iter().map(|(b, _)| b.ascent).fold(0.0, f32::max);
        let descent = segments.iter().map(|(b, _)| b.descent).fold(0.0, f32::max);
        let target = self.delimiter_size(ascent, descent);
        let thin = 3.0 / 18.0 * self.em();
        let mut out = MBox::default();
        let mut x = 0.0;
        let open = self.delimiter(open, target);
        let w = open.width;
        out.add(open, x, 0.0);
        x += w;
        for (segment, middle) in segments {
            let w = segment.width;
            out.add(segment, x, 0.0);
            x += w;
            if let Some(d) = middle {
                let m = self.delimiter(d, target);
                let w = m.width;
                out.add(m, x + thin, 0.0);
                x += w + 2.0 * thin;
            }
        }
        let close = self.delimiter(close, target);
        let w = close.width;
        out.add(close, x, 0.0);
        out.width = x + w;
        out
    }

    fn array(&self, array: &Array) -> MBox {
        let (cell_style, strut, row_gap, col_gap) = match array.kind {
            ArrayKind::Matrix | ArrayKind::Array(_) | ArrayKind::Cases => {
                (Style::Text, (0.85, 0.35), 0.0, 1.0)
            }
            ArrayKind::Aligned | ArrayKind::Gathered => (Style::Display, (0.85, 0.35), 0.3, 1.0),
            ArrayKind::Small => (Style::Script, (0.6, 0.25), 0.0, 0.5),
        };
        let cell_style = cell_style.max(if array.kind == ArrayKind::Small {
            smaller(self.style)
        } else {
            self.style.max(Style::Text)
        });
        let cell_style = if matches!(array.kind, ArrayKind::Aligned | ArrayKind::Gathered) {
            Style::Display
        } else {
            cell_style
        };
        let cell = self.with(cell_style, false);
        let em = cell.em();
        let columns = array.rows.iter().map(Vec::len).max().unwrap_or(0);
        let mut boxes: Vec<Vec<MBox>> = Vec::with_capacity(array.rows.len());
        for row in &array.rows {
            boxes.push(
                row.iter()
                    .enumerate()
                    .map(|(c, nodes)| {
                        // The right half of an aligned pair continues the
                        // left half: `&=` keeps its spacing.
                        let lead =
                            (array.kind == ArrayKind::Aligned && c % 2 == 1).then_some(Class::Ord);
                        cell.hlist(nodes, lead)
                    })
                    .collect(),
            );
        }
        let mut widths = vec![0.0f32; columns];
        for row in &boxes {
            for (c, b) in row.iter().enumerate() {
                widths[c] = widths[c].max(b.width);
            }
        }
        let align = |c: usize| -> f32 {
            match &array.kind {
                ArrayKind::Cases => 0.0,
                ArrayKind::Aligned => {
                    if c % 2 == 0 {
                        1.0
                    } else {
                        0.0
                    }
                }
                ArrayKind::Array(spec) => match spec.get(c) {
                    Some('l') => 0.0,
                    Some('r') => 1.0,
                    _ => 0.5,
                },
                _ => 0.5,
            }
        };
        let gap_before = |c: usize| -> f32 {
            if c == 0 {
                0.0
            } else if array.kind == ArrayKind::Aligned {
                if c % 2 == 1 {
                    0.0
                } else {
                    col_gap * em
                }
            } else {
                col_gap * em
            }
        };
        let mut xs = Vec::with_capacity(columns);
        let mut x = 0.0;
        for (c, w) in widths.iter().enumerate() {
            x += gap_before(c);
            xs.push(x);
            x += w;
        }
        let inner_width = x;
        let rows: Vec<(f32, f32)> = boxes
            .iter()
            .map(|row| {
                row.iter().fold((strut.0 * em, strut.1 * em), |(a, d), b| {
                    (a.max(b.ascent), d.max(b.descent))
                })
            })
            .collect();
        let total: f32 = rows.iter().map(|(a, d)| a + d).sum::<f32>()
            + row_gap * em * rows.len().saturating_sub(1) as f32;
        let top = -(self.axis() + total / 2.0);
        let mut out = MBox::default();
        let mut y = top;
        for (row, (a, d)) in boxes.into_iter().zip(&rows) {
            let baseline = y + a;
            for (c, b) in row.into_iter().enumerate() {
                let free = widths[c] - b.width;
                out.add(b, xs[c] + free * align(c), baseline);
            }
            y += a + d + row_gap * em;
        }
        out.ascent = out.ascent.max(-top);
        out.descent = out.descent.max(top + total);
        out.width = inner_width;
        if array.open.is_empty() && array.close.is_empty() {
            return out;
        }
        let target = self.delimiter_size(out.ascent, out.descent).max(total);
        let pad = 0.08 * self.em();
        let mut wrapped = MBox::default();
        let mut x = 0.0;
        for (part, after) in [
            (self.delimiter(&array.open, target), pad),
            (out, pad),
            (self.delimiter(&array.close, target), 0.0),
        ] {
            let w = part.width;
            wrapped.add(part, x, 0.0);
            x += w + after;
        }
        wrapped.width = x;
        wrapped
    }

    fn accent(&self, kind: Accent, body: &[Node]) -> MBox {
        let em = self.em();
        let base = self.with(self.style, true).hlist(body, None);
        let theta = self.rule();
        let line = (0.05 * em).max(1.0 / self.kit.ppp);
        let single = matches!(body, [Node::Atom { text, .. }] if text.chars().count() == 1);
        let skew = if single { base.italic * 0.5 } else { 0.0 };
        let cx = base.width / 2.0 + skew;
        let floor = base.ascent.max(self.x_height());
        let y0 = -(floor + 0.08 * em);
        let color = self.color;
        let mut out = MBox::default();
        let (bw, ba, bd) = (base.width, base.ascent, base.descent);
        let narrow = |w: f32| if single { w } else { bw.max(w) };
        out.add(base, 0.0, 0.0);
        let mut top = y0;
        match kind {
            Accent::Hat | Accent::WideHat | Accent::Check => {
                let wide = kind == Accent::WideHat;
                let w = if wide { bw.max(0.45 * em) } else { 0.42 * em };
                let h = if wide {
                    (0.18 + 0.03 * w / em).min(0.3) * em
                } else {
                    0.17 * em
                };
                let (edge, peak) = if kind == Accent::Check {
                    (y0 - h, y0)
                } else {
                    (y0, y0 - h)
                };
                out.path(
                    vec![
                        pos2(cx - w / 2.0, edge),
                        pos2(cx, peak),
                        pos2(cx + w / 2.0, edge),
                    ],
                    line,
                    color,
                );
                top = y0 - h;
            }
            Accent::Tilde | Accent::WideTilde => {
                let w = if kind == Accent::WideTilde {
                    bw.max(0.45 * em)
                } else {
                    0.42 * em
                };
                let h = 0.11 * em;
                let mid = y0 - h / 2.0 - 0.02 * em;
                let points = (0..=16)
                    .map(|i| {
                        let s = i as f32 / 16.0;
                        pos2(
                            cx - w / 2.0 + w * s,
                            mid - (h / 2.0) * (std::f32::consts::TAU * s).sin(),
                        )
                    })
                    .collect();
                out.path(points, line, color);
                top = mid - h / 2.0 - line;
            }
            Accent::Acute | Accent::Grave => {
                let dir = if kind == Accent::Acute { 1.0 } else { -1.0 };
                out.line(
                    pos2(cx - dir * 0.06 * em, y0),
                    pos2(cx + dir * 0.1 * em, y0 - 0.2 * em),
                    line,
                    color,
                );
                top = y0 - 0.2 * em;
            }
            Accent::Dot | Accent::DDot => {
                let r = 0.06 * em;
                let y = y0 - r - 0.02 * em;
                let xs: &[f32] = if kind == Accent::Dot {
                    &[0.0]
                } else {
                    &[-0.12, 0.12]
                };
                for dx in xs {
                    out.items.push(Item::Dot {
                        center: pos2(cx + dx * em, y),
                        radius: r,
                        color,
                    });
                }
                top = y - r;
            }
            Accent::Breve | Accent::Ring => {
                let r = if kind == Accent::Ring {
                    0.08 * em
                } else {
                    0.13 * em
                };
                let cy = y0 - if kind == Accent::Ring { r } else { 0.16 * em };
                let (from, to) = if kind == Accent::Ring {
                    (0.0, std::f32::consts::TAU)
                } else {
                    (0.0, std::f32::consts::PI)
                };
                let points = (0..=16)
                    .map(|i| {
                        let a = from + (to - from) * i as f32 / 16.0;
                        pos2(cx - r * a.cos(), cy + r * a.sin() * 0.85)
                    })
                    .collect();
                out.path(points, line, color);
                top = cy - r;
            }
            Accent::Bar => {
                let w = narrow(0.4 * em);
                let y = y0 - line;
                out.line(pos2(cx - w / 2.0, y), pos2(cx + w / 2.0, y), line, color);
                top = y - line;
            }
            Accent::Vec | Accent::RightArrow | Accent::LeftArrow | Accent::LeftRightArrow => {
                let w = if kind == Accent::Vec {
                    narrow(0.48 * em)
                } else {
                    bw.max(0.5 * em)
                };
                let (left, right) = if kind == Accent::Vec {
                    (cx - w / 2.0, cx + w / 2.0)
                } else {
                    (0.0, w)
                };
                let y = if kind == Accent::Vec {
                    y0 - 0.1 * em
                } else {
                    -(ba + 0.18 * em)
                };
                out.line(pos2(left, y), pos2(right, y), line, color);
                let head = 0.12 * em;
                if kind != Accent::LeftArrow {
                    out.path(
                        vec![
                            pos2(right - head, y - 0.8 * head),
                            pos2(right, y),
                            pos2(right - head, y + 0.8 * head),
                        ],
                        line,
                        color,
                    );
                }
                if matches!(kind, Accent::LeftArrow | Accent::LeftRightArrow) {
                    out.path(
                        vec![
                            pos2(left + head, y - 0.8 * head),
                            pos2(left, y),
                            pos2(left + head, y + 0.8 * head),
                        ],
                        line,
                        color,
                    );
                }
                top = y - head;
                out.width = out.width.max(right);
            }
            Accent::Overline => {
                let y = -(ba + 3.0 * theta + theta / 2.0);
                out.line(pos2(0.0, y), pos2(bw, y), theta, color);
                top = y - theta / 2.0 - theta;
            }
            Accent::Underline => {
                let y = bd + 3.0 * theta + theta / 2.0;
                out.line(pos2(0.0, y), pos2(bw, y), theta, color);
                out.descent = out.descent.max(y + theta / 2.0 + theta);
            }
        }
        out.ascent = out.ascent.max(-top);
        out.width = out.width.max(bw);
        out
    }

    fn over_under(
        &self,
        base: &[Node],
        over: Option<&[Node]>,
        under: Option<&[Node]>,
        brace: Option<bool>,
    ) -> MBox {
        let em = self.em();
        let small = self.with(smaller(self.style), self.cramped);
        let mut b = self.hlist(base, None);
        if let Some(above) = brace {
            let w = b.width.max(0.5 * em);
            let h = 0.28 * em;
            let heavy = (0.07 * em).max(1.2 / self.kit.ppp);
            let gap = 0.12 * em;
            let (edge, tip) = if above {
                let edge = -(b.ascent + gap);
                (edge, edge - h)
            } else {
                let edge = b.descent + gap;
                (edge, edge + h)
            };
            let mid = (edge + tip) / 2.0;
            let r = (w / 4.0).min(0.3 * em);
            let mut center = Vec::new();
            quad(
                &mut center,
                pos2(0.0, edge),
                pos2(0.0, mid),
                pos2(r, mid),
                6,
            );
            quad(
                &mut center,
                pos2(w / 2.0 - r, mid),
                pos2(w / 2.0, mid),
                pos2(w / 2.0, tip),
                6,
            );
            quad(
                &mut center,
                pos2(w / 2.0, tip),
                pos2(w / 2.0, mid),
                pos2(w / 2.0 + r, mid),
                6,
            );
            quad(
                &mut center,
                pos2(w - r, mid),
                pos2(w, mid),
                pos2(w, edge),
                6,
            );
            let widths = profile(&center, heavy * 0.35, heavy);
            b.items.push(tapered(&center, &widths, self.color));
            if above {
                b.ascent = b.ascent.max(-tip);
            } else {
                b.descent = b.descent.max(tip);
            }
            b.width = w;
        }
        let over = over.map(|o| small.hlist(o, None));
        let under = under.map(|u| small.hlist(u, None));
        if over.is_none() && under.is_none() {
            return b;
        }
        let width = b
            .width
            .max(over.as_ref().map_or(0.0, |o| o.width))
            .max(under.as_ref().map_or(0.0, |u| u.width));
        let (ba, bd) = (b.ascent, b.descent);
        let mut out = MBox::default();
        out.add(base_center(b, width), 0.0, 0.0);
        if let Some(o) = over {
            let y = -(ba + 0.12 * em + o.descent);
            out.add(base_center(o, width), 0.0, y);
        }
        if let Some(u) = under {
            let y = bd + 0.12 * em + u.ascent;
            out.add(base_center(u, width), 0.0, y);
        }
        out.width = width;
        out
    }

    fn xarrow(&self, left: bool, over: &[Node], under: &[Node]) -> MBox {
        let em = self.em();
        let small = self.with(smaller(self.style), false);
        let over = small.hlist(over, None);
        let under = small.hlist(under, None);
        let width = (over.width.max(under.width) + 0.8 * em).max(1.4 * em);
        let y = -self.axis();
        let line = (0.05 * em).max(1.0 / self.kit.ppp);
        let head = 0.14 * em;
        let mut out = MBox::default();
        out.line(
            pos2(0.1 * em, y),
            pos2(width - 0.1 * em, y),
            line,
            self.color,
        );
        let (tip, back) = if left {
            (0.1 * em, 0.1 * em + head)
        } else {
            (width - 0.1 * em, width - 0.1 * em - head)
        };
        out.path(
            vec![
                pos2(back, y - 0.8 * head),
                pos2(tip, y),
                pos2(back, y + 0.8 * head),
            ],
            line,
            self.color,
        );
        out.ascent = -y + head;
        out.descent = (y + head).max(0.0);
        let (ow, uw) = (over.width, under.width);
        let oy = y - 0.15 * em - over.descent;
        let uy = y + 0.15 * em + under.ascent;
        if ow > 0.0 || over.height() > 0.0 {
            out.add(over, (width - ow) / 2.0, oy);
        }
        if uw > 0.0 || under.height() > 0.0 {
            out.add(under, (width - uw) / 2.0, uy);
        }
        out.width = width;
        out
    }

    fn boxed(&self, body: &[Node]) -> MBox {
        let em = self.em();
        let b = self.hlist(body, None);
        let pad = 0.25 * em;
        let theta = self.rule();
        let (w, a, d) = (b.width + 2.0 * pad, b.ascent + pad, b.descent + pad);
        let mut out = MBox::default();
        out.add(b, pad, 0.0);
        out.path(
            vec![
                pos2(0.0, -a),
                pos2(w, -a),
                pos2(w, d),
                pos2(0.0, d),
                pos2(0.0, -a),
            ],
            theta,
            self.color,
        );
        out.ascent = a + theta;
        out.descent = d + theta;
        out.width = w;
        out
    }
}

/// The class a list starts with, for spacing around wrappers.
fn first_class(nodes: &[Node]) -> Option<Class> {
    nodes.iter().find_map(|n| match n {
        Node::Atom { class, .. } => Some(*class),
        Node::Space(_) => None,
        Node::Op { .. } => Some(Class::Op),
        _ => Some(Class::Ord),
    })
}

/// `b` centred in `width`.
fn base_center(b: MBox, width: f32) -> MBox {
    let dx = (width - b.width) / 2.0;
    let mut out = MBox::default();
    let w = b.width;
    out.add(b, dx, 0.0);
    out.width = w + dx;
    out
}

/// Draw glyph runs twice, slightly apart: bold where no bold face exists.
fn embolden(b: &mut MBox, offset: f32) {
    let extra: Vec<Item> = b
        .items
        .iter()
        .filter_map(|item| match item {
            Item::Text { pos, galley } => Some(Item::Text {
                pos: *pos + vec2(offset, 0.0),
                galley: galley.clone(),
            }),
            _ => None,
        })
        .collect();
    b.items.extend(extra);
    b.width += offset;
}

/// Points of a quadratic Bézier curve (the start point included).
fn quad(out: &mut Vec<Pos2>, a: Pos2, c: Pos2, b: Pos2, steps: usize) {
    for i in 0..=steps {
        let t = i as f32 / steps as f32;
        let u = 1.0 - t;
        let p = pos2(
            u * u * a.x + 2.0 * u * t * c.x + t * t * b.x,
            u * u * a.y + 2.0 * u * t * c.y + t * t * b.y,
        );
        if out.last().is_none_or(|q: &Pos2| q.distance(p) > 1e-3) {
            out.push(p);
        }
    }
}

/// Stroke widths along a curve: thin at both ends, full in the middle.
fn profile(center: &[Pos2], thin: f32, full: f32) -> Vec<f32> {
    let n = center.len().max(2) as f32;
    (0..center.len())
        .map(|i| {
            let s = i as f32 / (n - 1.0);
            thin + (full - thin) * (std::f32::consts::PI * s).sin().max(0.0).sqrt()
        })
        .collect()
}

/// A stroke of varying width along `center`, as its two edges.
fn tapered(center: &[Pos2], widths: &[f32], color: Color32) -> Item {
    let mut left = Vec::with_capacity(center.len());
    let mut right = Vec::with_capacity(center.len());
    for (i, p) in center.iter().enumerate() {
        let prev = center[i.saturating_sub(1)];
        let next = center[(i + 1).min(center.len() - 1)];
        let d = next - prev;
        let len = d.length();
        let normal = if len > 1e-6 {
            vec2(-d.y / len, d.x / len)
        } else {
            vec2(1.0, 0.0)
        };
        let half = widths
            .get(i)
            .copied()
            .filter(|w| w.is_finite())
            .unwrap_or(1.0)
            .max(0.0)
            / 2.0;
        left.push(*p - normal * half);
        right.push(*p + normal * half);
    }
    Item::Fill { left, right, color }
}

/// Paint `items` with their box origin (left end of the baseline) at `origin`.
pub(super) fn paint(painter: &egui::Painter, items: &[Item], origin: Pos2) {
    let ppp = painter.ctx().pixels_per_point().max(0.5);
    let snap = |v: f32| (v * ppp).round() / ppp;
    let at = |p: Pos2| origin + p.to_vec2();
    for item in items {
        match item {
            Item::Text { pos, galley } => {
                let p = at(*pos);
                painter.galley(pos2(snap(p.x), snap(p.y)), galley.clone(), Color32::GRAY);
            }
            Item::Line { a, b, width, color } => {
                let (mut a, mut b, mut width) = (at(*a), at(*b), *width);
                // Rules cover whole pixels so they stay crisp.
                let pixels = (width * ppp).round().max(1.0);
                let crisp = |v: f32| ((v * ppp - pixels / 2.0).round() + pixels / 2.0) / ppp;
                if (a.y - b.y).abs() < 1e-3 {
                    a.y = crisp(a.y);
                    b.y = a.y;
                    width = pixels / ppp;
                } else if (a.x - b.x).abs() < 1e-3 {
                    a.x = crisp(a.x);
                    b.x = a.x;
                    width = pixels / ppp;
                }
                painter.line_segment([a, b], Stroke::new(width, *color));
            }
            Item::Path {
                points,
                width,
                color,
            } => {
                painter.add(Shape::line(
                    points.iter().map(|p| at(*p)).collect(),
                    Stroke::new(*width, *color),
                ));
            }
            Item::Fill { left, right, color } => {
                if left.len() < 2 || left.len() != right.len() {
                    continue;
                }
                let mut mesh = Mesh::default();
                for (l, r) in left.iter().zip(right) {
                    mesh.colored_vertex(at(*l), *color);
                    mesh.colored_vertex(at(*r), *color);
                }
                for i in 0..left.len() as u32 - 1 {
                    let k = 2 * i;
                    mesh.add_triangle(k, k + 1, k + 2);
                    mesh.add_triangle(k + 1, k + 3, k + 2);
                }
                painter.add(Shape::mesh(mesh));
                // Hairlines along both edges smooth them. (Open lines: a
                // closed outline would spike at the tips, where it turns
                // back on itself.)
                for edge in [left, right] {
                    painter.add(Shape::line(
                        edge.iter().map(|p| at(*p)).collect(),
                        Stroke::new(0.7 / ppp, *color),
                    ));
                }
            }
            Item::Dot {
                center,
                radius,
                color,
            } => {
                painter.circle_filled(at(*center), *radius, *color);
            }
        }
    }
}
