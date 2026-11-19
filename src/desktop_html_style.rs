//! Toolbar slice: the coloured and aligned HTML forms Note Lab writes, and
//! the strict reading of them shared by the Read view, Live Preview and
//! HTML export.
//!
//! Exactly these forms are drawn:
//!
//! - text colour: `<span style="color: #rrggbb">…</span>`;
//! - a coloured ground: `<mark style="background: #rrggbb">…</mark>` (the
//!   six preset grounds are the editing slice's `<mark class="red">`), and
//!   `background` (or `background-color`) on a span;
//! - alignment: `<p align="center">…</p>` (or `<div align>`), with `left`,
//!   `center`, `right` or `justify`.
//!
//! A colour is `#rgb`, `#rrggbb` or one of the named presets below. A
//! style holding anything else (another property, `url(…)`, `rgb(…)`, a
//! second declaration of the same property, an `!important`), or a tag
//! with any other attribute, is not read as a colour: the tag keeps its
//! earlier meaning (a span shows its text, a mark is a plain highlight).
//!
//! Colours are written for a light page. On screen they are adjusted for
//! the appearance: a text colour keeps its hue and saturation and moves its
//! lightness (HSL) just far enough to read at 4.5:1 on the paper; a ground
//! moves its lightness until the ink reads at 4.5:1 on it. PDF and HTML
//! export use the colours as written.
use super::reader::HtmlTag;
use std::borrow::Cow;

/// Longest style attribute read.
const MAX_STYLE: usize = 160;
/// Longest aligned paragraph read as one (bytes).
const MAX_ALIGNED: usize = 64 * 1024;
/// WCAG ratio colours are kept at on screen.
pub(super) const READABLE: f32 = 4.5;

/// Text colour presets: (word, title, colour on a light page).
pub(super) const PRESETS: [(&str, &str, [u8; 3]); 8] = [
    ("red", "Red", [0xc8, 0x28, 0x28]),
    ("orange", "Orange", [0xb0, 0x50, 0x00]),
    ("yellow", "Yellow", [0x8a, 0x66, 0x00]),
    ("green", "Green", [0x1e, 0x7a, 0x34]),
    ("blue", "Blue", [0x1f, 0x5f, 0xd0]),
    ("purple", "Purple", [0x7d, 0x3c, 0xc4]),
    ("pink", "Pink", [0xc0, 0x2c, 0x7c]),
    ("gray", "Grey", [0x6a, 0x72, 0x7e]),
];

/// A preset's colour by its word (any case; `grey` too).
pub(super) fn preset(word: &str) -> Option<[u8; 3]> {
    let w = word.trim().to_ascii_lowercase();
    let w = if w == "grey" { "gray".to_owned() } else { w };
    PRESETS.iter().find(|(k, _, _)| *k == w).map(|(_, _, c)| *c)
}

/// `#rgb`, `#rrggbb` or a preset name; nothing else.
pub(super) fn parse_color(value: &str) -> Option<[u8; 3]> {
    let v = value.trim();
    if v.starts_with('#') {
        crate::settings_shell::parse_hex(v)
    } else if v.bytes().all(|b| b.is_ascii_alphabetic()) {
        preset(v)
    } else {
        None
    }
}

pub(super) fn hex(rgb: [u8; 3]) -> String {
    crate::settings_shell::hex(rgb)
}

/// The colours a style attribute sets, when it is exactly declarations of
/// `color` and `background` (`background-color`), each at most once.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Colors {
    pub text: Option<[u8; 3]>,
    pub ground: Option<[u8; 3]>,
}
impl Colors {
    pub fn is_empty(&self) -> bool {
        self.text.is_none() && self.ground.is_none()
    }
}

pub(super) fn style_colors(style: &str) -> Option<Colors> {
    if style.len() > MAX_STYLE {
        return None;
    }
    let mut out = Colors::default();
    let mut any = false;
    for decl in style.split(';') {
        if decl.trim().is_empty() {
            continue;
        }
        let (prop, value) = decl.split_once(':')?;
        let color = parse_color(value)?;
        let slot = match prop.trim().to_ascii_lowercase().as_str() {
            "color" => &mut out.text,
            "background" | "background-color" => &mut out.ground,
            _ => return None,
        };
        if slot.replace(color).is_some() {
            return None;
        }
        any = true;
    }
    any.then_some(out)
}

/// The one attribute a tag may carry to be read, with its value.
fn only_attr<'t>(tag: &'t HtmlTag, name: &str) -> Option<&'t str> {
    match tag.attrs.as_slice() {
        [(k, v)] if k == name => Some(v.as_str()),
        _ => None,
    }
}

/// A `<span style="…">` opening tag's colours.
pub(super) fn span_colors(tag: &HtmlTag) -> Option<Colors> {
    if tag.name != "span" || tag.closing {
        return None;
    }
    style_colors(only_attr(tag, "style")?)
}

/// A `<mark style="background: …">` opening tag's ground.
pub(super) fn mark_ground(tag: &HtmlTag) -> Option<[u8; 3]> {
    if tag.name != "mark" || tag.closing {
        return None;
    }
    let c = style_colors(only_attr(tag, "style")?)?;
    match c {
        Colors {
            text: None,
            ground: Some(g),
        } => Some(g),
        _ => None,
    }
}

/// The ground of a raw `<mark …>` opening tag (Live Preview, export).
pub(super) fn raw_mark_ground(raw: &str) -> Option<[u8; 3]> {
    mark_ground(&super::reader::parse_tag(raw)?)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum Align {
    Left,
    Center,
    Right,
    Justify,
}
pub(super) const ALIGNS: [Align; 4] = [Align::Left, Align::Center, Align::Right, Align::Justify];
impl Align {
    pub fn word(self) -> &'static str {
        match self {
            Align::Left => "left",
            Align::Center => "center",
            Align::Right => "right",
            Align::Justify => "justify",
        }
    }
    pub fn from_word(word: &str) -> Option<Self> {
        ALIGNS
            .into_iter()
            .find(|a| a.word().eq_ignore_ascii_case(word.trim()))
    }
}

/// A `<p align="…">` or `<div align="…">` opening tag's alignment.
pub(super) fn tag_align(tag: &HtmlTag) -> Option<Align> {
    if !matches!(tag.name.as_str(), "p" | "div") || tag.closing {
        return None;
    }
    Align::from_word(only_attr(tag, "align")?)
}

/// The opening tag the toolbar writes for an alignment.
pub(super) fn align_open(a: Align) -> String {
    format!("<p align=\"{}\">", a.word())
}
pub(super) const ALIGN_CLOSE: &str = "</p>";

/// An aligned paragraph: `<p align="center">` … `</p>` around the whole of
/// `source` (an HTML block, its lines without blank ones between), with
/// nothing else of `<p>` inside. Its alignment, the tag's name and what is
/// inside.
pub(super) fn aligned(source: &str) -> Option<(Align, &str)> {
    let s = source.trim();
    if s.len() > MAX_ALIGNED || !s.starts_with('<') {
        return None;
    }
    let open_end = s.find('>')? + 1;
    let tag = super::reader::parse_tag(&s[..open_end])?;
    let align = tag_align(&tag)?;
    let close = format!("</{}>", tag.name);
    let inner = s[open_end..].strip_suffix(close.as_str()).or_else(|| {
        // `</P>` and `</p >` close it too.
        let at = s.rfind("</").filter(|&at| at >= open_end)?;
        let end = super::reader::parse_tag(&s[at..])?;
        (end.closing && end.name == tag.name).then_some(&s[open_end..at])
    })?;
    let lower = inner.to_ascii_lowercase();
    let nested = |t: &str| lower.contains(&format!("<{t}")) || lower.contains(&format!("</{t}"));
    if nested("p") || nested("div") {
        return None;
    }
    Some((align, inner))
}

// ---------------------------------------------------------------- writing

pub(super) fn span_open(rgb: [u8; 3]) -> String {
    format!("<span style=\"color: {}\">", hex(rgb))
}
pub(super) const SPAN_CLOSE: &str = "</span>";
pub(super) fn mark_open(rgb: [u8; 3]) -> String {
    format!("<mark style=\"background: {}\">", hex(rgb))
}

// ---------------------------------------------------------------- export

/// The exported form of a tag this module reads, normalised (attribute
/// values rebuilt from the parsed colours, so nothing else passes).
pub(super) fn export_tag(tag: &HtmlTag) -> Option<String> {
    if let Some(c) = span_colors(tag) {
        let mut parts = Vec::new();
        if let Some(t) = c.text {
            parts.push(format!("color: {}", hex(t)));
        }
        if let Some(g) = c.ground {
            parts.push(format!("background: {}", hex(g)));
        }
        return Some(format!("<span style=\"{}\">", parts.join("; ")));
    }
    if let Some(g) = mark_ground(tag) {
        return Some(format!("<mark style=\"background: {}\">", hex(g)));
    }
    tag_align(tag).map(|a| format!("<{} style=\"text-align: {}\">", tag.name, a.word()))
}

/// Export: each aligned paragraph (`<p align>…</p>` on lines of its own,
/// outside code) becomes a `<div align>` around its text with blank lines,
/// so its Markdown is formatted like any other paragraph's.
pub(super) fn export_aligned(text: &str) -> Cow<'_, str> {
    if !text.contains(" align") {
        return Cow::Borrowed(text);
    }
    let lines: Vec<&str> = text.split_inclusive('\n').collect();
    let mut out = String::with_capacity(text.len() + 64);
    let mut fence: Option<(u8, usize)> = None;
    let mut changed = false;
    let mut i = 0;
    while i < lines.len() {
        let line = lines[i];
        let t = line.trim_start_matches([' ', '\t']);
        let indent = line.len() - t.len();
        if let Some(f) = fence_of(t) {
            match fence {
                None => fence = Some(f),
                Some((c, n)) if f.0 == c && f.1 >= n => fence = None,
                _ => {}
            }
        }
        if fence.is_none() && indent <= 3 && t.starts_with('<') {
            // The paragraph runs to the first blank line.
            let mut end = i;
            while end + 1 < lines.len() && !lines[end + 1].trim().is_empty() {
                end += 1;
            }
            let block: String = lines[i..=end].concat();
            if let Some((a, inner)) = aligned(&block) {
                out.push_str(&format!(
                    "<div align=\"{}\">\n\n{}\n\n</div>\n",
                    a.word(),
                    inner.trim()
                ));
                changed = true;
                i = end + 1;
                continue;
            }
        }
        out.push_str(line);
        i += 1;
    }
    if changed {
        Cow::Owned(out)
    } else {
        Cow::Borrowed(text)
    }
}

/// A fence line's character and length.
fn fence_of(t: &str) -> Option<(u8, usize)> {
    let c = *t.as_bytes().first()?;
    let n = t.bytes().take_while(|b| *b == c).count();
    (matches!(c, b'`' | b'~') && n >= 3).then_some((c, n))
}

// ---------------------------------------------------------------- display

fn to_hsl(rgb: [u8; 3]) -> (f32, f32, f32) {
    let [r, g, b] = rgb.map(|c| f32::from(c) / 255.0);
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let l = (max + min) / 2.0;
    if (max - min).abs() < f32::EPSILON {
        return (0.0, 0.0, l);
    }
    let d = max - min;
    let s = if l > 0.5 {
        d / (2.0 - max - min)
    } else {
        d / (max + min)
    };
    let h = if max == r {
        (g - b) / d + if g < b { 6.0 } else { 0.0 }
    } else if max == g {
        (b - r) / d + 2.0
    } else {
        (r - g) / d + 4.0
    } / 6.0;
    (h, s, l)
}

fn from_hsl(h: f32, s: f32, l: f32) -> [u8; 3] {
    let to = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    if s <= 0.0 {
        return [to(l); 3];
    }
    let q = if l < 0.5 {
        l * (1.0 + s)
    } else {
        l + s - l * s
    };
    let p = 2.0 * l - q;
    let hue = |mut t: f32| {
        if t < 0.0 {
            t += 1.0;
        }
        if t > 1.0 {
            t -= 1.0;
        }
        if t < 1.0 / 6.0 {
            p + (q - p) * 6.0 * t
        } else if t < 0.5 {
            q
        } else if t < 2.0 / 3.0 {
            p + (q - p) * (2.0 / 3.0 - t) * 6.0
        } else {
            p
        }
    };
    [to(hue(h + 1.0 / 3.0)), to(hue(h)), to(hue(h - 1.0 / 3.0))]
}

/// `rgb` with its lightness moved toward `toward` (0 or 1) only as far as
/// needed for `ok` (a binary search over the lightness).
fn shift_lightness(rgb: [u8; 3], toward: f32, ok: impl Fn([u8; 3]) -> bool) -> [u8; 3] {
    if ok(rgb) {
        return rgb;
    }
    let (h, s, l) = to_hsl(rgb);
    let end = from_hsl(h, s, toward);
    if !ok(end) {
        // Even the extreme does not read: the plain extreme is the best.
        return if toward > 0.5 { [255; 3] } else { [0; 3] };
    }
    let (mut near, mut far) = (l, toward);
    for _ in 0..16 {
        let mid = (near + far) / 2.0;
        if ok(from_hsl(h, s, mid)) {
            far = mid;
        } else {
            near = mid;
        }
    }
    from_hsl(h, s, far)
}

/// A text colour as drawn on `ground`: lighter on a dark ground, darker on
/// a light one, until it reads at 4.5:1 (unchanged when it already does).
pub(super) fn readable_text(rgb: [u8; 3], ground: [u8; 3]) -> [u8; 3] {
    let dark = crate::theme_file::luminance(ground) < 0.2;
    shift_lightness(rgb, if dark { 1.0 } else { 0.0 }, |c| {
        crate::theme_file::contrast(c, ground) >= READABLE
    })
}

/// A ground colour as drawn under `ink`: darker under light ink, lighter
/// under dark ink, until the ink reads at 4.5:1 on it.
pub(super) fn readable_ground(rgb: [u8; 3], ink: [u8; 3]) -> [u8; 3] {
    let light_ink = crate::theme_file::luminance(ink) > 0.4;
    shift_lightness(rgb, if light_ink { 0.0 } else { 1.0 }, |c| {
        crate::theme_file::contrast(ink, c) >= READABLE
    })
}

pub(super) fn color32(rgb: [u8; 3]) -> super::Color32 {
    super::Color32::from_rgb(rgb[0], rgb[1], rgb[2])
}
fn rgb_of(c: super::Color32) -> [u8; 3] {
    [c.r(), c.g(), c.b()]
}
/// A written text colour as this frame draws it (on the paper).
pub(super) fn text_on_paper(rgb: [u8; 3]) -> super::Color32 {
    color32(readable_text(rgb, rgb_of(super::theme::paper())))
}
/// A written ground as this frame draws it (under the ink).
pub(super) fn ground_under_ink(rgb: [u8; 3]) -> super::Color32 {
    color32(readable_ground(rgb, rgb_of(super::theme::ink())))
}

#[cfg(test)]
mod tests {
    use super::super::reader::parse_tag;
    use super::*;

    fn span(raw: &str) -> Option<Colors> {
        span_colors(&parse_tag(raw)?)
    }

    #[test]
    fn exactly_the_colour_forms_are_read() {
        let red = Some([0xcc, 0, 0]);
        assert_eq!(span("<span style=\"color: #cc0000\">").unwrap().text, red);
        assert_eq!(span("<span style='color:#c00;'>").unwrap().text, red);
        assert_eq!(span("<SPAN STYLE=\"Color: #CC0000\">").unwrap().text, red);
        assert_eq!(
            span("<span style=\"color: red\">").unwrap().text,
            Some(PRESETS[0].2)
        );
        let both = span("<span style=\"color: #fff; background: #000\">").unwrap();
        assert_eq!((both.text, both.ground), (Some([255; 3]), Some([0; 3])));
        // Anything else is not a colour.
        for hostile in [
            "<span style=\"color: rgb(1,2,3)\">",
            "<span style=\"color: #cc0000; font-size: 90px\">",
            "<span style=\"color: #cc0000; color: #00cc00\">",
            "<span style=\"color: #cc0000 !important\">",
            "<span style=\"color: teal\">",
            "<span style=\"background: url(javascript:alert(1))\">",
            "<span style=\"color: expression(alert(1))\">",
            "<span style=\"color: #cc0000\" onclick=\"x\">",
            "<span class=\"x\" style=\"color: #cc0000\">",
            "<span style=\"\">",
            "<span style=\"color\">",
            "<span style=\"color: #12345\">",
            "<span>",
            "</span>",
            "<div style=\"color: #cc0000\">",
        ] {
            assert_eq!(span(hostile), None, "{hostile}");
        }
        let long = format!("<span style=\"color: #c00;{}\">", " ".repeat(MAX_STYLE));
        assert_eq!(span(&long), None);
        // Marks: only a ground.
        let mark = |raw: &str| raw_mark_ground(raw);
        assert_eq!(
            mark("<mark style=\"background: #ffee00\">"),
            Some([0xff, 0xee, 0])
        );
        assert_eq!(
            mark("<mark style=\"background-color: #fe0\">"),
            Some([0xff, 0xee, 0])
        );
        for hostile in [
            "<mark style=\"color: #ffee00\">",
            "<mark style=\"background: #ffee00; color: #000\">",
            "<mark class=\"red\" style=\"background: #ffee00\">",
            "<mark style=\"background: url(x.png)\">",
            "<mark>",
        ] {
            assert_eq!(mark(hostile), None, "{hostile}");
        }
    }

    #[test]
    fn exactly_the_alignment_forms_are_read() {
        let align = |raw: &str| tag_align(&parse_tag(raw).unwrap());
        assert_eq!(align("<p align=\"center\">"), Some(Align::Center));
        assert_eq!(align("<div align='RIGHT'>"), Some(Align::Right));
        assert_eq!(align("<p align=justify>"), Some(Align::Justify));
        for hostile in [
            "<p align=\"middle\">",
            "<p align=\"center\" onmouseover=\"x\">",
            "<p style=\"text-align: center\">",
            "<span align=\"center\">",
            "</p>",
        ] {
            assert_eq!(align(hostile), None, "{hostile}");
        }
        assert_eq!(
            aligned("<p align=\"center\">Hello **you**</p>"),
            Some((Align::Center, "Hello **you**"))
        );
        assert_eq!(
            aligned("<p align=\"right\">two\nlines</P>\n"),
            Some((Align::Right, "two\nlines"))
        );
        for hostile in [
            "<p align=\"center\">open",
            "<p align=\"center\">a</p><p>b</p>",
            "<p align=\"center\"><div>x</div></p>",
            "<p>plain</p>",
            "text <p align=\"center\">x</p>",
            "<p align=\"center\"></p",
            "<p align=\"center\">",
        ] {
            assert_eq!(aligned(hostile), None, "{hostile}");
        }
    }

    #[test]
    fn export_rebuilds_tags_from_parsed_values_only() {
        let out = |raw: &str| export_tag(&parse_tag(raw).unwrap());
        assert_eq!(
            out("<span style=\"COLOR:#C00\">").as_deref(),
            Some("<span style=\"color: #cc0000\">")
        );
        assert_eq!(
            out("<mark style=\"background: blue\">").as_deref(),
            Some("<mark style=\"background: #1f5fd0\">")
        );
        assert_eq!(
            out("<p align=\"center\">").as_deref(),
            Some("<p style=\"text-align: center\">")
        );
        assert_eq!(out("<span style=\"color: red; x: y\">"), None);
        // Aligned paragraphs export with their Markdown formatted.
        let text = "a\n\n<p align=\"center\">**b**</p>\n\n```\n<p align=\"center\">code</p>\n```\n";
        let got = export_aligned(text);
        assert!(
            got.contains("<div align=\"center\">\n\n**b**\n\n</div>\n"),
            "{got}"
        );
        assert!(
            got.contains("```\n<p align=\"center\">code</p>\n```"),
            "{got}"
        );
        assert!(matches!(export_aligned("no tags"), Cow::Borrowed(_)));
    }

    #[test]
    fn html_export_writes_exactly_the_allowed_forms() {
        let html = super::super::export::note_html(
            "t",
            "Say <span style=\"color: #c82828\">hot</span>, <mark style=\"background: #ffee00\">lit</mark> and <mark class=\"red\">red</mark>.\n\n<p align=\"center\">A **bold** line</p>\n\n<span style=\"color: red; background: url(x)\">bad</span> <span style=\"color: #000\" onclick=\"x\">evil</span>\n\n<p align=\"middle\">odd</p>\n",
        );
        assert!(
            html.contains("<span style=\"color: #c82828\">hot</span>"),
            "{html}"
        );
        assert!(
            html.contains("<mark style=\"background: #ffee00\">lit</mark>"),
            "{html}"
        );
        assert!(html.contains("<mark class=\"hl-red\">red</mark>"), "{html}");
        assert!(
            html.contains("<div style=\"text-align: center\">"),
            "{html}"
        );
        assert!(
            html.contains("<strong>bold</strong>"),
            "the aligned line's Markdown: {html}"
        );
        // Anything else loses its attributes, as before.
        assert!(
            html.contains("<span>bad</span>") && html.contains("<span>evil</span>"),
            "{html}"
        );
        assert!(
            !html.contains("url(") && !html.contains("onclick"),
            "{html}"
        );
        assert!(
            html.contains("<p>odd</p>") && !html.contains("middle"),
            "{html}"
        );
    }

    #[test]
    fn dark_mode_moves_lightness_until_text_reads() {
        let paper_dark = [30, 32, 37];
        let paper_light = [251, 252, 254];
        for (_, _, c) in PRESETS {
            let shown = readable_text(c, paper_dark);
            assert!(
                crate::theme_file::contrast(shown, paper_dark) >= READABLE,
                "{c:?} -> {shown:?}"
            );
            // The hue stays (within rounding) and light pages keep presets.
            let (h0, _, _) = to_hsl(c);
            let (h1, _, _) = to_hsl(shown);
            assert!((h0 - h1).abs() < 0.02 || (h0 - h1).abs() > 0.98, "{c:?}");
            assert!(
                crate::theme_file::contrast(c, paper_light) >= READABLE,
                "{c:?}"
            );
            assert_eq!(readable_text(c, paper_light), c);
        }
        // A dark navy written for paper becomes a light blue in dark mode.
        let navy = [0x10, 0x20, 0x60];
        let shown = readable_text(navy, paper_dark);
        assert!(shown[2] > 0x80 && shown[2] > shown[0], "{shown:?}");
        // Pale grounds darken under light ink; ink stays readable on them.
        let ink_dark = [221, 225, 232];
        let ground = readable_ground([0xff, 0xee, 0x88], ink_dark);
        assert!(crate::theme_file::contrast(ink_dark, ground) >= READABLE);
        let ink_light = [26, 42, 63];
        assert_eq!(
            readable_ground([0xff, 0xee, 0x88], ink_light),
            [0xff, 0xee, 0x88]
        );
        // Already readable: unchanged.
        assert_eq!(readable_text([255, 255, 255], paper_dark), [255, 255, 255]);
        // Round trips through HSL keep colours.
        for c in [[0, 0, 0], [255, 255, 255], [12, 200, 99], [200, 40, 40]] {
            let (h, s, l) = to_hsl(c);
            let back = from_hsl(h, s, l);
            for k in 0..3 {
                assert!(
                    (i16::from(back[k]) - i16::from(c[k])).abs() <= 1,
                    "{c:?} {back:?}"
                );
            }
        }
    }
}
