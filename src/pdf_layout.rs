//! PDF slice: a note laid out on pages.
//!
//! The Read view's blocks arrive as `Block`s (see `desktop_reader_pdf.rs`).
//! Each block becomes "units": a line of text, a table row, a code line, a
//! picture, a formula, a diagram, or a gap. A unit is a list of drawing
//! operations at positions relative to its top, with its height, the space
//! above it (dropped at the top of a page), whether it must stay on the
//! same page as the next unit, and the boxes it sits in (quotes, callouts,
//! code blocks, embeds), which are drawn per page around their units.
//!
//! Pagination walks the units: a run of units that must stay together
//! moves to the next page when it does not fit (headings with what follows,
//! the first and last two lines of a paragraph), a table's header row is
//! repeated at the top of each page it continues on, and a unit taller than
//! a page is drawn in slices. Then each page is painted into a PDF content
//! stream, with page numbers, links and the outline.
//!
//! Text is set glyph by glyph from the system faces (`FontBook`): each
//! character's face is the style's face when it has the glyph, else the
//! first fallback that does. Lines break greedily at spaces, after hyphens,
//! between CJK characters and around emoji, and inside a word only when it
//! is longer than the line. Everything is bounded.
use super::font::{Embedding, Face, Outlines};
use super::pdf::{self, Content, Doc, Mark, Page, Rgb, Target};
use eframe::egui;
use std::collections::{BTreeMap, HashMap};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

/// Units laid out, at most (a 2 MiB note needs well under a million).
const MAX_UNITS: usize = 1_500_000;
/// Characters set, at most.
const MAX_GLYPHS: usize = 12_000_000;
const MAX_DEPTH: usize = 24;
const MAX_FORMULAS: usize = 4_000;
const MAX_DIAGRAMS: usize = 200;
const MAX_COLUMNS: usize = 64;
/// A chain of units kept together, at most.
const MAX_CHAIN: usize = 40;

// ---------------------------------------------------------------- colours

pub(super) const INK: Rgb = [0x1a, 0x2a, 0x3f];
pub(super) const MUTED: Rgb = [0x5a, 0x6a, 0x80];
pub(super) const LINK: Rgb = [0x33, 0x55, 0xcc];
const CODE_BG: Rgb = [0xf1, 0xf3, 0xf7];
const RULE: Rgb = [0xd5, 0xdb, 0xe5];
const QUOTE_BAR: Rgb = [0xb8, 0xc2, 0xd3];
const QUOTE_INK: Rgb = [0x46, 0x56, 0x6c];
/// The plain `==highlight==` colour.
pub(in crate::desktop) const HIGHLIGHT: Rgb = [0xff, 0xec, 0xa8];
const HEAD_BG: Rgb = [0xf3, 0xf5, 0xf9];
const WHITE: Rgb = [0xff, 0xff, 0xff];

/// Light-appearance colours of code runs (the export stylesheet's).
pub(super) fn syntax_rgb(kind: super::super::syntax::Kind) -> Rgb {
    use super::super::syntax::Kind;
    match kind {
        Kind::Keyword | Kind::Tag | Kind::Heading => [0xa0, 0x28, 0x78],
        Kind::String => [0x1e, 0x6e, 0x32],
        Kind::Number | Kind::Literal => [0xa0, 0x48, 0x00],
        Kind::Comment => [0x5c, 0x66, 0x76],
        Kind::Type | Kind::Variable => [0x00, 0x6e, 0x8c],
        Kind::Function => [0x32, 0x50, 0xbe],
        Kind::Attr => [0x78, 0x46, 0xaa],
    }
}

/// A callout's accent in the light appearance (the Read view's kinds).
pub(super) fn callout_rgb(kind: &str) -> Rgb {
    match kind {
        "tip" | "hint" | "important" | "success" | "check" | "done" => [26, 127, 75],
        "warning" | "caution" | "attention" | "question" | "help" | "faq" => [168, 98, 0],
        "danger" | "error" | "failure" | "fail" | "missing" | "bug" => [185, 38, 38],
        "example" => [111, 66, 193],
        "quote" | "cite" => [96, 104, 118],
        "abstract" | "summary" | "tldr" => [14, 116, 144],
        _ => [0x33, 0x55, 0xcc],
    }
}

/// `c` at `alpha` over white paper.
fn tint(c: Rgb, alpha: f32) -> Rgb {
    let mix = |v: u8| {
        (255.0 - (255.0 - f32::from(v)) * alpha)
            .round()
            .clamp(0.0, 255.0) as u8
    };
    [mix(c[0]), mix(c[1]), mix(c[2])]
}

/// `#rrggbb` as a colour.
pub(in crate::desktop) fn hex(css: &str) -> Option<Rgb> {
    let h = css.strip_prefix('#')?;
    if h.len() != 6 {
        return None;
    }
    let v = |i: usize| u8::from_str_radix(h.get(i..i + 2)?, 16).ok();
    Some([v(0)?, v(2)?, v(4)?])
}

// ---------------------------------------------------------------- the model

#[derive(Clone, Debug, PartialEq)]
pub(in crate::desktop) enum LinkTo {
    /// A web or mail address.
    Web(String),
    /// A heading of this document, by its text.
    Heading(String),
    /// A footnote of this document, by its label.
    Footnote(String),
    /// Another note: shown as a link, with nowhere to go in a PDF.
    Note,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(in crate::desktop) struct Span {
    pub text: String,
    pub bold: bool,
    pub italic: bool,
    pub code: bool,
    pub strike: bool,
    pub underline: bool,
    pub highlight: Option<Rgb>,
    pub sup: bool,
    pub sub: bool,
    pub kbd: bool,
    pub link: Option<LinkTo>,
    /// Inline TeX, typeset in place (`text` is its Unicode reading).
    pub math: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::desktop) enum Align {
    Left,
    Center,
    Right,
}

/// A picture, found and read by the caller.
#[derive(Clone, Debug)]
pub(in crate::desktop) enum Pixels {
    Jpeg {
        bytes: Arc<Vec<u8>>,
        width: u32,
        height: u32,
        components: u8,
    },
    Rgba {
        rgba: Arc<Vec<u8>>,
        width: u32,
        height: u32,
    },
}

#[derive(Clone, Debug)]
pub(in crate::desktop) struct Picture {
    /// What the note names (a path or a file name).
    pub target: String,
    pub wiki: bool,
    pub alt: String,
    /// `|300`: the width the note asks for, in CSS pixels.
    pub width: Option<u32>,
    /// The file's path in the notebook, once found; the same file is
    /// embedded once.
    pub key: Option<String>,
    pub pixels: Option<Pixels>,
    /// Why it is not shown, when it is not.
    pub problem: Option<String>,
    pub link: Option<LinkTo>,
}

#[derive(Clone, Debug)]
pub(in crate::desktop) struct Item {
    pub checked: Option<bool>,
    pub blocks: Vec<Block>,
}

#[derive(Clone, Debug)]
pub(in crate::desktop) enum Block {
    Paragraph(Vec<Span>),
    Heading(u8, Vec<Span>),
    List {
        start: Option<u64>,
        items: Vec<Item>,
    },
    Quote(Vec<Block>),
    Callout {
        kind: String,
        title: Vec<Span>,
        blocks: Vec<Block>,
    },
    Details {
        summary: Vec<Span>,
        open: bool,
        blocks: Vec<Block>,
    },
    Code {
        language: String,
        text: String,
    },
    Diagram(String),
    Table {
        align: Vec<Align>,
        header: Vec<Vec<Span>>,
        rows: Vec<Vec<Vec<Span>>>,
    },
    Rule,
    Math(Vec<String>),
    Properties(Vec<(String, String)>),
    Footnote {
        label: String,
        blocks: Vec<Block>,
    },
    Picture(Picture),
    /// `![[note]]`: the note's blocks, once found (`None`: not found).
    Embed {
        target: String,
        title: String,
        blocks: Option<Vec<Block>>,
    },
    /// Markdown shown as written (too deeply nested to format).
    Plain(String),
}

/// A typeset formula, from the math layout (`desktop_math_pdf.rs`), in
/// points with y down from the baseline.
#[derive(Clone, Debug, Default)]
pub(in crate::desktop) struct MathDraw {
    pub width: f32,
    pub ascent: f32,
    pub descent: f32,
    pub glyphs: Vec<MathGlyph>,
    /// Polylines: points and stroke width.
    pub lines: Vec<(Vec<(f32, f32)>, f32)>,
    /// Filled outlines.
    pub fills: Vec<Vec<(f32, f32)>>,
    /// Dots: centre and radius.
    pub dots: Vec<((f32, f32), f32)>,
}

#[derive(Clone, Debug)]
pub(in crate::desktop) struct MathGlyph {
    pub ch: char,
    pub x: f32,
    pub y: f32,
    /// The size the layout asked for (egui's points: the face's line height).
    pub size: f32,
    /// From the math family (else the text family).
    pub math: bool,
}

/// Typesets TeX at an egui font size: (tex, display, size).
pub(in crate::desktop) type Typeset<'a> = dyn FnMut(&str, bool, f32) -> Option<MathDraw> + 'a;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(in crate::desktop) struct Options {
    /// Page width and height, in points.
    pub page: (f32, f32),
    /// Margin on each side, in points.
    pub margin: f32,
    /// Everything scaled by this (the "downscale percent", 0.25 to 2).
    pub scale: f32,
    pub page_numbers: bool,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            page: (612.0, 792.0),
            margin: 54.0,
            scale: 1.0,
            page_numbers: true,
        }
    }
}

// ---------------------------------------------------------------- fonts

/// What a run of text is set in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(in crate::desktop) enum Role {
    Text,
    TextItalic,
    Mono,
    MonoBold,
    MonoItalic,
    MonoBoldItalic,
    Math,
    /// fin2: an installed face a diagram's `fontFamily` names (an index
    /// into the book's chosen faces).
    Chosen(u8),
}

/// Where a face comes from: a system file, or one of egui's own faces
/// (already part of the app), as a last resort.
#[derive(Clone, Copy, Debug)]
enum Source {
    File(&'static str, u32),
    Builtin(&'static str),
}

const SANS: &[Source] = &[
    Source::File("/System/Library/Fonts/SFNS.ttf", 0),
    Source::File("/System/Library/Fonts/Helvetica.ttc", 0),
    Source::File("/System/Library/Fonts/Supplemental/Arial.ttf", 0),
    Source::Builtin("Ubuntu-Light"),
];
const SANS_ITALIC: &[Source] = &[
    Source::File("/System/Library/Fonts/SFNSItalic.ttf", 0),
    Source::File("/System/Library/Fonts/Helvetica.ttc", 2),
    Source::File("/System/Library/Fonts/Supplemental/Arial Italic.ttf", 0),
];
const SERIF: &[Source] = &[
    Source::File("/System/Library/Fonts/NewYork.ttf", 0),
    Source::File("/System/Library/Fonts/Supplemental/Charter.ttc", 0),
    Source::File("/System/Library/Fonts/Times.ttc", 0),
];
const SERIF_ITALIC: &[Source] = &[
    Source::File("/System/Library/Fonts/NewYorkItalic.ttf", 0),
    Source::File("/System/Library/Fonts/Supplemental/Charter.ttc", 1),
    Source::File("/System/Library/Fonts/Times.ttc", 2),
];
const MONO: &[Source] = &[
    Source::File("/System/Library/Fonts/Menlo.ttc", 0),
    Source::File("/System/Library/Fonts/SFNSMono.ttf", 0),
    Source::File("/System/Library/Fonts/Courier.ttc", 0),
    Source::Builtin("Hack"),
];
const MONO_BOLD: &[Source] = &[Source::File("/System/Library/Fonts/Menlo.ttc", 1)];
const MONO_ITALIC: &[Source] = &[Source::File("/System/Library/Fonts/Menlo.ttc", 2)];
const MONO_BOLD_ITALIC: &[Source] = &[Source::File("/System/Library/Fonts/Menlo.ttc", 3)];
const MATH: &[Source] = &[Source::File(
    "/System/Library/Fonts/Supplemental/STIXTwoMath.otf",
    0,
)];
/// Faces for characters a style's face lacks, tried in order.
const FALLBACKS: &[Source] = &[
    Source::File("/System/Library/Fonts/Supplemental/STIXTwoMath.otf", 0),
    Source::File("/System/Library/Fonts/Apple Symbols.ttf", 0),
    Source::Builtin("NotoEmoji-Regular"),
    Source::Builtin("emoji-icon-font"),
    Source::File("/System/Library/Fonts/STHeiti Light.ttc", 1),
    Source::File("/System/Library/Fonts/Supplemental/Arial Unicode.ttf", 0),
    Source::File("/System/Library/Fonts/Geneva.ttf", 0),
    Source::Builtin("Ubuntu-Light"),
    Source::Builtin("Hack"),
];

fn system_fonts_allowed() -> bool {
    cfg!(target_os = "macos") && std::env::var_os("NOTE_LAB_BUILTIN_FONTS").is_none()
}

/// The faces a document is set in, loaded on first use and checked for
/// embedding permission. Glyph choices are remembered per character.
pub(super) struct FontBook {
    faces: Vec<Arc<Face>>,
    /// Glyphs each face draws and the text they stand for (ToUnicode).
    used: Vec<BTreeMap<u16, String>>,
    roles: HashMap<Role, Option<usize>>,
    fallbacks: Vec<Option<Option<usize>>>,
    files: HashMap<&'static str, Option<Arc<Vec<u8>>>>,
    cache: HashMap<(Role, char), (usize, u16)>,
    serif: bool,
    /// fin2: installed faces diagrams asked for (`Role::Chosen`).
    chosen: Vec<Source>,
    /// Faces passed over, and why (for the export's report).
    pub skipped: Vec<String>,
}

impl FontBook {
    pub(super) fn new(serif: bool) -> Self {
        Self {
            faces: Vec::new(),
            used: Vec::new(),
            roles: HashMap::new(),
            fallbacks: vec![None; FALLBACKS.len()],
            files: HashMap::new(),
            cache: HashMap::new(),
            serif,
            chosen: Vec::new(),
            skipped: Vec::new(),
        }
    }

    fn load(&mut self, source: Source) -> Option<usize> {
        let (key, index) = match source {
            Source::File(path, index) => {
                if !system_fonts_allowed() {
                    return None;
                }
                (path, index)
            }
            Source::Builtin(name) => (name, 0),
        };
        let data = match self.files.get(key) {
            Some(d) => d.clone(),
            None => {
                let d = match source {
                    Source::File(path, _) => {
                        super::font::read_file(std::path::Path::new(path)).ok()
                    }
                    Source::Builtin(name) => egui::FontDefinitions::default()
                        .font_data
                        .get(name)
                        .map(|f| Arc::new(f.font.to_vec())),
                };
                self.files.insert(key, d.clone());
                d
            }
        }?;
        if let Some(i) = self
            .faces
            .iter()
            .position(|f| Face::parse(data.clone(), index).is_ok_and(|g| g.same_as(f)))
        {
            return Some(i);
        }
        let face = match Face::parse(data, index) {
            Ok(face) => face,
            Err(e) => {
                self.skipped.push(format!("{key}: {e}"));
                return None;
            }
        };
        let label = if face.postscript_name.is_empty() {
            key.to_owned()
        } else {
            face.postscript_name.clone()
        };
        match face.embedding() {
            Embedding::Refused(why) => {
                self.skipped.push(format!("{label}: {why}"));
                return None;
            }
            Embedding::WholeOnly | Embedding::Allowed => {}
        }
        if face.outlines == Outlines::Cff && face.cid_keyed {
            self.skipped
                .push(format!("{label}: CID-keyed CFF outlines are not embedded"));
            return None;
        }
        self.faces.push(Arc::new(face));
        self.used.push(BTreeMap::new());
        Some(self.faces.len() - 1)
    }

    fn role(&mut self, role: Role) -> Option<usize> {
        if let Some(r) = self.roles.get(&role) {
            return *r;
        }
        // fin2: loaded (and checked for embedding) on first use.
        if let Role::Chosen(i) = role {
            let found = self
                .chosen
                .get(usize::from(i))
                .copied()
                .and_then(|s| self.load(s));
            self.roles.insert(role, found);
            return found;
        }
        let lists: &[&[Source]] = match (role, self.serif) {
            (Role::Text, true) => &[SERIF, SANS],
            (Role::Text, false) => &[SANS],
            (Role::TextItalic, true) => &[SERIF_ITALIC],
            (Role::TextItalic, false) => &[SANS_ITALIC],
            (Role::Mono, _) => &[MONO],
            (Role::MonoBold, _) => &[MONO_BOLD],
            (Role::MonoItalic, _) => &[MONO_ITALIC],
            (Role::MonoBoldItalic, _) => &[MONO_BOLD_ITALIC],
            (Role::Math, _) => &[MATH],
            (Role::Chosen(_), _) => &[],
        };
        let found = lists
            .iter()
            .flat_map(|l| l.iter())
            .find_map(|s| self.load(*s));
        self.roles.insert(role, found);
        found
    }

    /// The face a style stands on: its own, or the plainer one it is made
    /// from (an italic or bold made by slanting or stroking).
    fn base(&mut self, role: Role) -> (Option<usize>, bool, bool) {
        if let Some(f) = self.role(role) {
            return (Some(f), false, false);
        }
        match role {
            Role::TextItalic => (self.role(Role::Text), false, true),
            Role::MonoBold => (self.role(Role::Mono), true, false),
            Role::MonoItalic => (self.role(Role::Mono), false, true),
            Role::MonoBoldItalic => {
                let (f, _, _) = self.base(Role::MonoItalic);
                if self.role(Role::MonoItalic).is_some() {
                    (f, true, false)
                } else {
                    (self.role(Role::Mono), true, true)
                }
            }
            Role::Math => (self.role(Role::Text), false, false),
            // fin2: a face the PDF may not carry: the plain one.
            Role::Chosen(_) => (self.role(Role::Text), false, false),
            _ => (None, false, false),
        }
    }

    /// Whether this style is drawn by stroking (bold) or slanting (italic)
    /// a plainer face.
    fn synthetic(&mut self, role: Role) -> (bool, bool) {
        let (_, bold, slant) = self.base(role);
        (bold, slant)
    }

    /// The face and glyph for `c` in `role`, falling back face by face; the
    /// style's missing glyph when no face has it.
    fn glyph(&mut self, role: Role, c: char) -> Option<(usize, u16)> {
        if let Some(hit) = self.cache.get(&(role, c)) {
            return Some(*hit);
        }
        let (base, _, _) = self.base(role);
        let mut found = base.and_then(|f| {
            let g = self.faces[f].gid(c);
            (g != 0).then_some((f, g))
        });
        // Text in formulas and in the plain face share their fallbacks.
        if found.is_none() && role == Role::Math {
            found = self.role(Role::Text).and_then(|f| {
                let g = self.faces[f].gid(c);
                (g != 0).then_some((f, g))
            });
        }
        if found.is_none() {
            for i in 0..FALLBACKS.len() {
                let f = match self.fallbacks[i] {
                    Some(f) => f,
                    None => {
                        let f = self.load(FALLBACKS[i]);
                        self.fallbacks[i] = Some(f);
                        f
                    }
                };
                if let Some(f) = f {
                    let g = self.faces[f].gid(c);
                    if g != 0 {
                        found = Some((f, g));
                        break;
                    }
                }
            }
        }
        let result = found.or_else(|| base.map(|f| (f, 0)))?;
        if self.cache.len() < 200_000 {
            self.cache.insert((role, c), result);
        }
        Some(result)
    }

    fn face(&self, f: usize) -> &Face {
        &self.faces[f]
    }

    /// fin2: the role a diagram label set in the font list `list` takes:
    /// monospace, or an installed face when it loads and may be embedded
    /// (otherwise the plain face, and the report says why).
    fn diagram_role(&mut self, list: &str) -> Option<Role> {
        use super::super::mermaid::typefaces::{self, Pick};
        let path = match typefaces::pick(list)? {
            Pick::Sans => return None,
            Pick::Mono => return Some(Role::Mono),
            Pick::Installed(_, path) => path.to_str()?,
        };
        let source = Source::File(path, 0);
        let i = match self
            .chosen
            .iter()
            .position(|s| matches!(s, Source::File(p, 0) if *p == path))
        {
            Some(i) => i,
            None if self.chosen.len() < 8 => {
                self.chosen.push(source);
                self.chosen.len() - 1
            }
            None => return None,
        };
        let role = Role::Chosen(i as u8);
        self.role(role).map(|_| role)
    }

    /// Note that glyph `g` of face `f` stands for `text`.
    fn mark(&mut self, f: usize, g: u16, text: char) {
        if let Some(map) = self.used.get_mut(f) {
            map.entry(g).or_insert_with(|| {
                if text.is_control() {
                    " ".into()
                } else {
                    text.to_string()
                }
            });
        }
    }

    /// The faces in use, for the export's report.
    pub(super) fn report(&self) -> Vec<String> {
        self.faces
            .iter()
            .zip(&self.used)
            .filter(|(_, u)| !u.is_empty())
            .map(|(f, u)| {
                let kind = match f.outlines {
                    Outlines::Glyf { .. } => "TrueType",
                    Outlines::Cff => "OpenType CFF",
                };
                format!("{} ({kind}, {} glyphs)", f.base_name(), u.len())
            })
            .collect()
    }

    /// Ascent and descent of the plain face, per em.
    fn metrics(&mut self) -> (f32, f32) {
        match self.role(Role::Text) {
            Some(f) => {
                let face = &self.faces[f];
                let upem = f32::from(face.upem);
                (
                    f32::from(face.ascent) / upem,
                    -f32::from(face.descent) / upem,
                )
            }
            None => (0.9, 0.25),
        }
    }

    /// The em of egui's text at size 1 in face `f` (egui sizes a face by
    /// its ascent minus descent).
    fn egui_em(&self, f: usize) -> f32 {
        let face = &self.faces[f];
        let height = f32::from(face.ascent) - f32::from(face.descent);
        if height > 0.0 {
            f32::from(face.upem) / height
        } else {
            1.0
        }
    }
}

// ---------------------------------------------------------------- drawing

/// One drawing operation, x from the page's left edge, y down from the
/// top of its unit.
#[derive(Clone, Debug)]
enum Draw {
    Text {
        font: usize,
        size: f32,
        x: f32,
        y: f32,
        gids: Vec<u16>,
        color: Rgb,
        bold: bool,
        slant: bool,
        /// fin-polish: turned (radians, counter-clockwise on the page).
        angle: f32,
    },
    /// fin-polish: the fill and stroke opacity of what follows (1 is
    /// opaque), through an ExtGState.
    Alpha { fill: f32, stroke: f32 },
    Rect {
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        fill: Option<Rgb>,
        stroke: Option<(Rgb, f32)>,
        radius: f32,
    },
    Line {
        a: (f32, f32),
        b: (f32, f32),
        width: f32,
        color: Rgb,
        dash: bool,
    },
    Poly {
        points: Vec<(f32, f32)>,
        width: f32,
        stroke: Option<Rgb>,
        fill: Option<Rgb>,
        close: bool,
    },
    Ellipse {
        cx: f32,
        cy: f32,
        rx: f32,
        ry: f32,
        fill: Option<Rgb>,
        stroke: Option<(Rgb, f32)>,
    },
    Image {
        picture: usize,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
    },
    Link {
        x0: f32,
        y0: f32,
        x1: f32,
        y1: f32,
        to: LinkTo,
    },
}

/// A box drawn around units on each page they reach.
#[derive(Clone, Debug)]
enum Decor {
    Bar {
        x: f32,
        width: f32,
        color: Rgb,
    },
    Panel {
        x0: f32,
        x1: f32,
        fill: Option<Rgb>,
        stroke: Option<Rgb>,
        radius: f32,
        bar: Option<Rgb>,
    },
}

#[derive(Clone, Debug, Default)]
struct Unit {
    height: f32,
    /// Space above, dropped at the top of a page.
    space: f32,
    /// Stay on the same page as the next unit.
    keep: bool,
    draws: Vec<Draw>,
    /// The boxes this unit sits in, outermost first.
    decor: Vec<u32>,
    /// A table's header row, repeated when this row opens a page.
    header: Option<usize>,
    /// Where links to a heading or footnote land.
    anchor: Option<String>,
    /// An outline entry (level, title).
    mark: Option<(u8, String)>,
    /// The first baseline, for list markers.
    baseline: f32,
}

// ---------------------------------------------------------------- text

#[derive(Clone, Copy, Debug, PartialEq)]
struct Style {
    role: Role,
    size: f32,
    color: Rgb,
    bold: bool,
    slant: bool,
    underline: bool,
    strike: bool,
    background: Option<Rgb>,
    /// Inline code or a key: a rounded ground.
    boxed: bool,
    rise: f32,
    link: Option<u32>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    Glyph,
    Space,
    Break,
    Formula(u32),
}

#[derive(Clone, Copy, Debug)]
struct Piece {
    style: u32,
    font: u32,
    gid: u16,
    ch: char,
    width: f32,
    kind: Kind,
}

/// Text set and ready to break into lines.
#[derive(Default)]
struct Shaped {
    pieces: Vec<Piece>,
    styles: Vec<Style>,
    /// Break allowed before each piece.
    breaks: Vec<bool>,
}

#[derive(Clone, Debug)]
struct Line {
    start: usize,
    end: usize,
    width: f32,
    ascent: f32,
    descent: f32,
}

/// A block's base text style.
#[derive(Clone, Copy, Debug)]
struct Ctx {
    size: f32,
    color: Rgb,
    bold: bool,
    italic: bool,
    mono: bool,
    line: f32,
}

fn is_cjk(c: char) -> bool {
    matches!(c as u32,
        0x1100..=0x11FF | 0x2E80..=0x2FFF | 0x3000..=0x303F | 0x3040..=0x30FF | 0x3100..=0x31FF
        | 0x3200..=0x9FFF | 0xA960..=0xA97F | 0xAC00..=0xD7FF | 0xF900..=0xFAFF
        | 0xFF00..=0xFFEF | 0x20000..=0x3FFFF)
}
fn is_emoji(c: char) -> bool {
    matches!(c as u32, 0x1F000..=0x1FAFF | 0x2600..=0x27BF)
}
/// Not to start a line (closing marks, small kana, CJK punctuation).
fn no_break_before(c: char) -> bool {
    matches!(
        c,
        '、' | '。'
            | '，'
            | '．'
            | '：'
            | '；'
            | '？'
            | '！'
            | '）'
            | '」'
            | '』'
            | '】'
            | '〕'
            | '》'
            | '〉'
            | 'ー'
            | 'ぁ'
            | 'ぃ'
            | 'ぅ'
            | 'ぇ'
            | 'ぉ'
            | 'っ'
            | 'ゃ'
            | 'ゅ'
            | 'ょ'
            | 'ァ'
            | 'ィ'
            | 'ゥ'
            | 'ェ'
            | 'ォ'
            | 'ッ'
            | 'ャ'
            | 'ュ'
            | 'ョ'
            | '・'
            | ')'
            | ']'
            | '}'
            | ','
            | '.'
            | ';'
            | ':'
            | '!'
            | '?'
            | '%'
    )
}
/// Not to end a line (opening marks).
fn no_break_after(c: char) -> bool {
    matches!(
        c,
        '（' | '「' | '『' | '【' | '〔' | '《' | '〈' | '(' | '[' | '{' | '“' | '‘'
    )
}
/// Characters that draw nothing.
fn invisible(c: char) -> bool {
    matches!(c, '\u{200B}'..='\u{200F}' | '\u{2060}'..='\u{2064}' | '\u{FE00}'..='\u{FE0F}' | '\u{00AD}' | '\u{FEFF}')
        || (c.is_control() && c != '\n' && c != '\t')
}

impl Shaped {
    /// Break opportunities, after the pieces are in.
    fn finish(&mut self) {
        let n = self.pieces.len();
        self.breaks = vec![false; n];
        for i in 1..n {
            let (a, b) = (self.pieces[i - 1], self.pieces[i]);
            let ok = match (a.kind, b.kind) {
                (Kind::Space, Kind::Space) => false,
                (Kind::Space, _) => true,
                (Kind::Break, _) => true,
                (_, Kind::Space) | (_, Kind::Break) => false,
                (Kind::Glyph, Kind::Glyph) => {
                    let (x, y) = (a.ch, b.ch);
                    let after_dash = matches!(x, '-' | '–' | '—' | '/')
                        && i >= 2
                        && self.pieces[i - 2].ch.is_alphanumeric()
                        && y.is_alphanumeric();
                    let wide = (is_cjk(x) || is_cjk(y) || is_emoji(x) || is_emoji(y))
                        && !no_break_before(y)
                        && !no_break_after(x);
                    after_dash || wide
                }
                _ => false,
            };
            self.breaks[i] = ok;
        }
    }
}

// ---------------------------------------------------------------- the engine

struct Engine<'a, 't> {
    book: &'a mut FontBook,
    typeset: &'a mut Typeset<'t>,
    units: Vec<Unit>,
    decor: Vec<Decor>,
    stack: Vec<u32>,
    links: Vec<LinkTo>,
    formulas: Vec<MathDraw>,
    pictures: Vec<pdf::Picture>,
    picture_keys: HashMap<String, (usize, u32, u32)>,
    glyphs: usize,
    diagrams: usize,
    /// Body size, points.
    body: f32,
    /// Ascent and descent of the plain face, per em.
    metrics: (f32, f32),
    /// Usable height of a page, points.
    page_height: f32,
    /// After a heading: the next block sits closer.
    after_heading: bool,
    truncated: bool,
    /// fin2: the face diagram labels are set in, while one is drawn.
    diagram_role: Option<Role>,
}

/// Where to lay out: left edge and width.
#[derive(Clone, Copy, Debug)]
struct Col {
    x: f32,
    w: f32,
}

impl Col {
    fn inset(self, left: f32, right: f32) -> Col {
        let w = (self.w - left - right).max(24.0_f32.min(self.w));
        Col {
            x: self.x + left.min(self.w - w).max(0.0),
            w,
        }
    }
}

fn plain(spans: &[Span]) -> String {
    spans.iter().map(|s| s.text.as_str()).collect::<String>()
}

/// A heading's anchor, as `[[#Heading]]` links name it.
pub(in crate::desktop) fn slug(text: &str) -> String {
    text.trim_start_matches('#')
        .trim()
        .to_lowercase()
        .chars()
        .filter_map(|c| match c {
            c if c.is_alphanumeric() => Some(c),
            ' ' | '-' => Some('-'),
            _ => None,
        })
        .collect()
}

impl<'a, 't> Engine<'a, 't> {
    fn new(
        book: &'a mut FontBook,
        typeset: &'a mut Typeset<'t>,
        body: f32,
        page_height: f32,
    ) -> Self {
        let metrics = book.metrics();
        Engine {
            book,
            typeset,
            units: Vec::new(),
            decor: Vec::new(),
            stack: Vec::new(),
            links: Vec::new(),
            formulas: Vec::new(),
            pictures: Vec::new(),
            picture_keys: HashMap::new(),
            glyphs: 0,
            diagrams: 0,
            body,
            metrics,
            page_height,
            after_heading: false,
            truncated: false,
            diagram_role: None,
        }
    }

    fn ctx(&self) -> Ctx {
        Ctx {
            size: self.body,
            color: INK,
            bold: false,
            italic: false,
            mono: false,
            line: 1.5,
        }
    }

    fn full(&self) -> bool {
        self.units.len() >= MAX_UNITS || self.glyphs >= MAX_GLYPHS
    }

    fn push(&mut self, mut unit: Unit) -> usize {
        if self.units.len() >= MAX_UNITS {
            self.truncated = true;
            return self.units.len().saturating_sub(1);
        }
        unit.decor = self.stack.clone();
        self.units.push(unit);
        self.units.len() - 1
    }

    fn gap(&mut self, height: f32, keep: bool) {
        self.push(Unit {
            height,
            keep,
            ..Default::default()
        });
    }

    fn open(&mut self, d: Decor) {
        self.decor.push(d);
        self.stack.push((self.decor.len() - 1) as u32);
    }
    fn close(&mut self) {
        self.stack.pop();
    }

    fn style_of(&mut self, span: &Span, ctx: &Ctx) -> Style {
        let mono = ctx.mono || span.code || span.kbd;
        let bold = ctx.bold || span.bold;
        let italic = ctx.italic || span.italic;
        let role = match (mono, bold, italic) {
            (true, true, true) => Role::MonoBoldItalic,
            (true, true, false) => Role::MonoBold,
            (true, false, true) => Role::MonoItalic,
            (true, false, false) => Role::Mono,
            (false, _, true) => Role::TextItalic,
            (false, _, false) => Role::Text,
        };
        let (role, (syn_bold, syn_slant)) = match self.diagram_role {
            // fin2: a diagram's own face; its bold and italics simulated.
            Some(r @ Role::Chosen(_)) if !mono => (r, (bold, italic)),
            _ => (role, self.book.synthetic(role)),
        };
        let small = span.sup || span.sub;
        let mut size = ctx.size;
        if mono && !ctx.mono {
            size *= 0.88;
        }
        if small {
            size *= 0.72;
        }
        let rise = if span.sup {
            ctx.size * 0.36
        } else if span.sub {
            -ctx.size * 0.18
        } else {
            0.0
        };
        let link = span.link.clone().map(|l| {
            self.links.push(l);
            (self.links.len() - 1) as u32
        });
        Style {
            role,
            size,
            color: if span.link.is_some() { LINK } else { ctx.color },
            bold: (bold && !mono) || syn_bold,
            slant: syn_slant,
            underline: span.underline || matches!(span.link, Some(LinkTo::Web(_))),
            strike: span.strike,
            background: span.highlight,
            boxed: (span.code || span.kbd) && !ctx.mono,
            rise,
            link,
        }
    }

    /// Set `spans` in `ctx`'s style.
    fn shape(&mut self, spans: &[Span], ctx: &Ctx) -> Shaped {
        let mut out = Shaped::default();
        for span in spans {
            if self.glyphs >= MAX_GLYPHS {
                self.truncated = true;
                break;
            }
            let style = self.style_of(span, ctx);
            let index = out.styles.len() as u32;
            out.styles.push(style);
            if let Some(tex) = &span.math {
                if self.formulas.len() < MAX_FORMULAS {
                    // egui's size for this em in the plain face.
                    let em = self
                        .book
                        .role(Role::Text)
                        .map_or(1.0, |f| self.book.egui_em(f));
                    if let Some(f) = (self.typeset)(tex, false, style.size / em) {
                        self.formulas.push(f);
                        let w = self.formulas.last().map_or(0.0, |f| f.width);
                        out.pieces.push(Piece {
                            style: index,
                            font: 0,
                            gid: 0,
                            ch: '\u{FFFC}',
                            width: w,
                            kind: Kind::Formula((self.formulas.len() - 1) as u32),
                        });
                        continue;
                    }
                }
            }
            self.shape_text(&span.text, style.role, index, &mut out);
        }
        out.finish();
        out
    }

    fn shape_text(&mut self, text: &str, role: Role, style: u32, out: &mut Shaped) {
        let size = out.styles[style as usize].size;
        for c in text.chars() {
            if self.glyphs >= MAX_GLYPHS {
                self.truncated = true;
                return;
            }
            self.glyphs += 1;
            if c == '\n' {
                out.pieces.push(Piece {
                    style,
                    font: 0,
                    gid: 0,
                    ch: '\n',
                    width: 0.0,
                    kind: Kind::Break,
                });
                continue;
            }
            if invisible(c) {
                continue;
            }
            let (count, c) = if c == '\t' { (4, ' ') } else { (1, c) };
            let space = c == ' ' || c == '\u{3000}' || (c.is_whitespace() && c != '\u{A0}');
            let shown = if space && c != '\u{3000}' { ' ' } else { c };
            let Some((font, gid)) = self.book.glyph(role, shown) else {
                continue;
            };
            self.book.mark(font, gid, shown);
            let face = self.book.face(font);
            let width = f32::from(face.advance(gid)) * size / f32::from(face.upem);
            for _ in 0..count {
                out.pieces.push(Piece {
                    style,
                    font: font as u32,
                    gid,
                    ch: shown,
                    width,
                    kind: if space { Kind::Space } else { Kind::Glyph },
                });
            }
        }
    }

    /// Greedy lines of at most `width`.
    fn lines(&self, s: &Shaped, width: f32, ctx: &Ctx) -> Vec<Line> {
        let n = s.pieces.len();
        let mut lines = Vec::new();
        let mut start = 0;
        let width = width.max(1.0);
        while start < n && lines.len() < 1_000_000 {
            // Spaces after a soft break do not start a line.
            while start < n && s.pieces[start].kind == Kind::Space && !lines.is_empty() {
                start += 1;
            }
            if start >= n {
                break;
            }
            let mut x = 0.0;
            let mut i = start;
            let mut last_break = None;
            let mut end = n;
            let mut next = n;
            while i < n {
                let p = &s.pieces[i];
                if p.kind == Kind::Break {
                    end = i;
                    next = i + 1;
                    break;
                }
                if i > start && s.breaks[i] {
                    last_break = Some(i);
                }
                // A hair of tolerance: a column set to its text's natural
                // width must not wrap its last letter.
                if x + p.width > width + 0.01 && i > start && p.kind != Kind::Space {
                    let at = last_break.filter(|b| *b > start).unwrap_or(i);
                    end = at;
                    next = at;
                    break;
                }
                x += p.width;
                i += 1;
            }
            // Trailing spaces neither show nor count.
            let mut trimmed = end;
            while trimmed > start && s.pieces[trimmed - 1].kind == Kind::Space {
                trimmed -= 1;
            }
            lines.push(self.measure(s, start, trimmed, ctx));
            if next <= start {
                next = start + 1;
            }
            start = next;
            // A hard break at the very end leaves an empty last line.
            if start == n && end < n && s.pieces[end].kind == Kind::Break {
                lines.push(self.measure(s, n, n, ctx));
            }
        }
        if lines.is_empty() {
            lines.push(self.measure(s, 0, 0, ctx));
        }
        lines
    }

    fn measure(&self, s: &Shaped, start: usize, end: usize, ctx: &Ctx) -> Line {
        let (asc, desc) = self.metrics;
        let lead = |size: f32, factor: f32| {
            let half = (factor - (asc + desc)) * size / 2.0;
            (asc * size + half, desc * size + half)
        };
        let (mut ascent, mut descent) = lead(ctx.size, ctx.line);
        let mut width = 0.0;
        for p in &s.pieces[start..end] {
            width += p.width;
            match p.kind {
                Kind::Formula(f) => {
                    if let Some(f) = self.formulas.get(f as usize) {
                        ascent = ascent.max(f.ascent + ctx.size * 0.2);
                        descent = descent.max(f.descent + ctx.size * 0.15);
                    }
                }
                _ => {
                    let st = &s.styles[p.style as usize];
                    if st.rise == 0.0 {
                        let (a, d) = lead(st.size, ctx.line);
                        ascent = ascent.max(a);
                        descent = descent.max(d);
                    }
                }
            }
        }
        Line {
            start,
            end,
            width,
            ascent,
            descent,
        }
    }

    /// The drawing of one line with its baseline at `baseline` (unit y) and
    /// left end at `x`.
    fn draw_line(&mut self, s: &Shaped, line: &Line, x: f32, baseline: f32, out: &mut Vec<Draw>) {
        let pieces = &s.pieces[line.start..line.end];
        // Grounds first (highlights, code), then text, then lines over it.
        let mut at = x;
        let mut i = 0;
        let mut texts: Vec<Draw> = Vec::new();
        let mut overs: Vec<Draw> = Vec::new();
        while i < pieces.len() {
            let p = pieces[i];
            if let Kind::Formula(f) = p.kind {
                let color = s.styles[p.style as usize].color;
                if let Some(f) = self.formulas.get(f as usize).cloned() {
                    self.formula(&f, at, baseline, 1.0, color, &mut texts);
                }
                at += p.width;
                i += 1;
                continue;
            }
            // A run: same style and face.
            let mut j = i;
            let mut w = 0.0;
            while j < pieces.len()
                && pieces[j].style == p.style
                && pieces[j].font == p.font
                && !matches!(pieces[j].kind, Kind::Formula(_))
            {
                w += pieces[j].width;
                j += 1;
            }
            let st = s.styles[p.style as usize];
            let y = baseline - st.rise;
            if let Some(bg) = st.background {
                out.push(Draw::Rect {
                    x: at,
                    y: y - st.size * 0.92,
                    w,
                    h: st.size * 1.18,
                    fill: Some(bg),
                    stroke: None,
                    radius: 0.0,
                });
            }
            if st.boxed {
                out.push(Draw::Rect {
                    x: at - 1.0,
                    y: y - st.size * 0.86,
                    w: w + 2.0,
                    h: st.size * 1.14,
                    fill: Some(CODE_BG),
                    stroke: None,
                    radius: 2.0,
                });
            }
            let gids: Vec<u16> = pieces[i..j].iter().map(|p| p.gid).collect();
            texts.push(Draw::Text {
                font: p.font as usize,
                size: st.size,
                x: at,
                y,
                gids,
                color: st.color,
                bold: st.bold,
                slant: st.slant,
                angle: 0.0,
            });
            let thick = (st.size * 0.06).max(0.4);
            if st.underline {
                overs.push(Draw::Line {
                    a: (at, y + st.size * 0.13),
                    b: (at + w, y + st.size * 0.13),
                    width: thick,
                    color: st.color,
                    dash: false,
                });
            }
            if st.strike {
                overs.push(Draw::Line {
                    a: (at, y - st.size * 0.3),
                    b: (at + w, y - st.size * 0.3),
                    width: thick,
                    color: st.color,
                    dash: false,
                });
            }
            at += w;
            i = j;
        }
        out.extend(texts);
        out.extend(overs);
        // Links: one area per run of the same link.
        let mut at = x;
        let mut i = 0;
        while i < pieces.len() {
            let link = s.styles[pieces[i].style as usize].link;
            let mut j = i;
            let mut w = 0.0;
            while j < pieces.len() && s.styles[pieces[j].style as usize].link == link {
                w += pieces[j].width;
                j += 1;
            }
            if let Some(l) = link.and_then(|l| self.links.get(l as usize)) {
                if *l != LinkTo::Note {
                    out.push(Draw::Link {
                        x0: at,
                        y0: baseline - line.ascent,
                        x1: at + w,
                        y1: baseline + line.descent,
                        to: l.clone(),
                    });
                }
            }
            at += w;
            i = j;
        }
    }

    /// A typeset formula's drawing at (`x`, `baseline`), scaled.
    fn formula(
        &mut self,
        f: &MathDraw,
        x: f32,
        baseline: f32,
        k: f32,
        color: Rgb,
        out: &mut Vec<Draw>,
    ) {
        for g in &f.glyphs {
            let role = if g.math { Role::Math } else { Role::Text };
            let Some((font, gid)) = self.book.glyph(role, g.ch) else {
                continue;
            };
            self.book.mark(font, gid, g.ch);
            let em = g.size * self.book.egui_em(font);
            out.push(Draw::Text {
                font,
                size: em * k,
                x: x + g.x * k,
                y: baseline + g.y * k,
                gids: vec![gid],
                color,
                bold: false,
                slant: false,
                angle: 0.0,
            });
        }
        let at = |p: &(f32, f32)| (x + p.0 * k, baseline + p.1 * k);
        for (points, width) in &f.lines {
            out.push(Draw::Poly {
                points: points.iter().map(at).collect(),
                width: width * k,
                stroke: Some(color),
                fill: None,
                close: false,
            });
        }
        for points in &f.fills {
            out.push(Draw::Poly {
                points: points.iter().map(at).collect(),
                width: 0.0,
                stroke: None,
                fill: Some(color),
                close: true,
            });
        }
        for (c, r) in &f.dots {
            let (cx, cy) = at(c);
            out.push(Draw::Ellipse {
                cx,
                cy,
                rx: r * k,
                ry: r * k,
                fill: Some(color),
                stroke: None,
            });
        }
    }

    /// A paragraph's lines as units. `keep_all` keeps them together and
    /// with what follows (headings). Returns the first unit's index.
    #[allow(clippy::too_many_arguments)]
    fn paragraph(
        &mut self,
        spans: &[Span],
        col: Col,
        ctx: &Ctx,
        space: f32,
        keep_all: bool,
        align: Align,
    ) -> Option<usize> {
        if self.full() {
            self.truncated = true;
            return None;
        }
        let shaped = self.shape(spans, ctx);
        let lines = self.lines(&shaped, col.w, ctx);
        let n = lines.len();
        let mut first = None;
        for (i, line) in lines.iter().enumerate() {
            let mut draws = Vec::new();
            let dx = match align {
                Align::Left => 0.0,
                Align::Center => ((col.w - line.width) / 2.0).max(0.0),
                Align::Right => (col.w - line.width).max(0.0),
            };
            self.draw_line(&shaped, line, col.x + dx, line.ascent, &mut draws);
            // Orphans and widows: the first two and the last two lines of a
            // paragraph stay together; short paragraphs stay whole.
            let keep = keep_all || n <= 3 && i + 1 < n || i == 0 && n > 1 || i + 2 == n && n > 1;
            let at = self.push(Unit {
                height: line.ascent + line.descent,
                space: if i == 0 { space } else { 0.0 },
                keep,
                draws,
                baseline: line.ascent,
                ..Default::default()
            });
            first.get_or_insert(at);
        }
        first
    }

    fn block_space(&mut self, normal: f32) -> f32 {
        if std::mem::take(&mut self.after_heading) {
            normal * 0.4
        } else {
            normal
        }
    }

    fn blocks(&mut self, blocks: &[Block], col: Col, ctx: &Ctx, depth: usize) {
        for block in blocks {
            if self.full() {
                self.truncated = true;
                return;
            }
            self.block(block, col, ctx, depth);
        }
    }

    fn block(&mut self, block: &Block, col: Col, ctx: &Ctx, depth: usize) {
        if depth > MAX_DEPTH {
            return;
        }
        let gap = ctx.size * 0.7;
        match block {
            Block::Paragraph(spans) => {
                if spans
                    .iter()
                    .all(|s| s.text.trim().is_empty() && s.math.is_none())
                {
                    return;
                }
                let space = self.block_space(gap);
                self.paragraph(spans, col, ctx, space, false, Align::Left);
            }
            Block::Heading(level, spans) => {
                let level = (*level).clamp(1, 6);
                let factor = [2.0, 1.6, 1.33, 1.16, 1.06, 1.0][level as usize - 1];
                let h = Ctx {
                    size: ctx.size * factor,
                    bold: true,
                    line: 1.3,
                    ..*ctx
                };
                let space = if self.units.is_empty() {
                    0.0
                } else {
                    ctx.size * [1.6, 1.4, 1.2, 1.0, 1.0, 1.0][level as usize - 1]
                };
                self.after_heading = false;
                let first = self.paragraph(spans, col, &h, space, true, Align::Left);
                if let Some(first) = first {
                    let title = plain(spans);
                    if let Some(u) = self.units.get_mut(first) {
                        u.anchor = Some(slug(&title));
                        u.mark = Some((level, title.trim().to_owned()));
                    }
                }
                if level <= 2 {
                    // A hairline under the two top levels.
                    let w = col.w;
                    self.push(Unit {
                        height: 5.0,
                        keep: true,
                        draws: vec![Draw::Line {
                            a: (col.x, 3.0),
                            b: (col.x + w, 3.0),
                            width: 0.5,
                            color: RULE,
                            dash: false,
                        }],
                        ..Default::default()
                    });
                }
                self.after_heading = true;
            }
            Block::List { start, items } => self.list(*start, items, col, ctx, depth),
            Block::Quote(blocks) => {
                let space = self.block_space(gap);
                self.gap(space.max(2.0), true);
                self.open(Decor::Bar {
                    x: col.x + 1.0,
                    width: 2.5,
                    color: QUOTE_BAR,
                });
                let inner = Ctx {
                    color: QUOTE_INK,
                    ..*ctx
                };
                self.after_heading = true;
                self.blocks(blocks, col.inset(14.0, 0.0), &inner, depth + 1);
                self.close();
            }
            Block::Callout {
                kind,
                title,
                blocks,
            } => {
                let accent = callout_rgb(kind);
                let space = self.block_space(gap);
                self.gap(space, true);
                self.open(Decor::Panel {
                    x0: col.x,
                    x1: col.x + col.w,
                    fill: Some(tint(accent, 0.09)),
                    stroke: None,
                    radius: 4.0,
                    bar: Some(accent),
                });
                self.gap(ctx.size * 0.6, true);
                let inner = col.inset(14.0, 12.0);
                let title: Vec<Span> = if title.is_empty() {
                    let mut name = kind.clone();
                    if let Some(first) = name.get_mut(..1) {
                        first.make_ascii_uppercase();
                    }
                    vec![Span {
                        text: name,
                        ..Default::default()
                    }]
                } else {
                    title.clone()
                };
                let head = Ctx {
                    bold: true,
                    color: accent,
                    size: ctx.size * 0.95,
                    ..*ctx
                };
                self.paragraph(&title, inner, &head, 0.0, true, Align::Left);
                self.after_heading = true;
                self.blocks(blocks, inner, ctx, depth + 1);
                self.end_panel(ctx.size * 0.6);
                self.close();
            }
            Block::Details {
                summary,
                open,
                blocks,
            } => {
                let space = self.block_space(gap);
                let mut head = vec![Span {
                    text: if *open { "▾ " } else { "▸ " }.into(),
                    ..Default::default()
                }];
                head.extend(summary.iter().cloned());
                let bold = Ctx { bold: true, ..*ctx };
                self.paragraph(&head, col, &bold, space, *open, Align::Left);
                if *open {
                    self.after_heading = true;
                    self.blocks(blocks, col.inset(14.0, 0.0), ctx, depth + 1);
                }
            }
            Block::Code { language, text } => self.code(language, text, col, ctx),
            Block::Diagram(source) => self.diagram(source, col, ctx),
            Block::Table {
                align,
                header,
                rows,
            } => self.table(align, header, rows, col, ctx),
            Block::Rule => {
                let space = self.block_space(gap);
                self.push(Unit {
                    height: ctx.size,
                    space,
                    draws: vec![Draw::Line {
                        a: (col.x, ctx.size / 2.0),
                        b: (col.x + col.w, ctx.size / 2.0),
                        width: 0.75,
                        color: RULE,
                        dash: false,
                    }],
                    ..Default::default()
                });
            }
            Block::Math(tex) => {
                let space = self.block_space(gap);
                for (i, t) in tex.iter().enumerate() {
                    self.display_math(t, col, ctx, if i == 0 { space } else { 2.0 });
                }
            }
            Block::Properties(rows) => self.properties(rows, col, ctx),
            Block::Footnote { label, blocks } => {
                let small = Ctx {
                    size: ctx.size * 0.85,
                    ..*ctx
                };
                let first = self.units.len();
                self.after_heading = true;
                self.blocks(blocks, col.inset(small.size * 2.2, 0.0), &small, depth + 1);
                if first >= self.units.len() {
                    self.paragraph(
                        &[],
                        col.inset(small.size * 2.2, 0.0),
                        &small,
                        4.0,
                        false,
                        Align::Left,
                    );
                }
                if let Some(u) = self.units.get(first).map(|u| u.baseline) {
                    let marker = vec![Span {
                        text: format!("{label}."),
                        ..Default::default()
                    }];
                    let muted = Ctx {
                        color: MUTED,
                        ..small
                    };
                    self.marker(first, &marker, col.x, small.size * 2.0, u, &muted);
                    self.units[first].anchor = Some(format!("fn:{label}"));
                }
            }
            Block::Picture(p) => self.picture(p, col, ctx),
            Block::Embed {
                target,
                title,
                blocks,
            } => {
                let space = self.block_space(gap);
                match blocks {
                    Some(inner) if depth < MAX_DEPTH => {
                        self.gap(space, true);
                        self.open(Decor::Panel {
                            x0: col.x,
                            x1: col.x + col.w,
                            fill: None,
                            stroke: Some(RULE),
                            radius: 6.0,
                            bar: None,
                        });
                        self.gap(ctx.size * 0.6, true);
                        let inset = col.inset(12.0, 12.0);
                        let head = Ctx {
                            size: ctx.size * 0.85,
                            bold: true,
                            color: LINK,
                            ..*ctx
                        };
                        self.paragraph(
                            &[Span {
                                text: title.clone(),
                                ..Default::default()
                            }],
                            inset,
                            &head,
                            0.0,
                            true,
                            Align::Left,
                        );
                        self.after_heading = true;
                        self.blocks(inner, inset, ctx, depth + 1);
                        self.end_panel(ctx.size * 0.5);
                        self.close();
                    }
                    _ => {
                        let muted = Ctx {
                            color: MUTED,
                            italic: true,
                            ..*ctx
                        };
                        self.paragraph(
                            &[Span {
                                text: format!("Embedded: {target}"),
                                ..Default::default()
                            }],
                            col,
                            &muted,
                            space,
                            false,
                            Align::Left,
                        );
                    }
                }
            }
            Block::Plain(text) => self.code("", text, col, ctx),
        }
    }

    /// The bottom padding of a box: the last unit inside stays with it.
    fn end_panel(&mut self, pad: f32) {
        if let Some(last) = self.units.last_mut() {
            last.keep = true;
        }
        self.gap(pad, false);
    }

    /// A marker (bullet, number, box, label) in the column left of unit
    /// `at`, on its first baseline.
    fn marker(&mut self, at: usize, spans: &[Span], x: f32, width: f32, baseline: f32, ctx: &Ctx) {
        let shaped = self.shape(spans, ctx);
        let line = self.measure(&shaped, 0, shaped.pieces.len(), ctx);
        let mut draws = Vec::new();
        let left = x + (width - line.width - ctx.size * 0.4).max(0.0);
        self.draw_line(&shaped, &line, left, baseline, &mut draws);
        if let Some(u) = self.units.get_mut(at) {
            u.draws.extend(draws);
        }
    }

    fn list(&mut self, start: Option<u64>, items: &[Item], col: Col, ctx: &Ctx, depth: usize) {
        let last = start.map(|s| s.saturating_add(items.len().saturating_sub(1) as u64));
        let digits = last.map_or(1, |n| n.to_string().len()) as f32;
        let tasks = items.iter().any(|i| i.checked.is_some());
        let mut indent = match start {
            Some(_) => ctx.size * (0.62 * digits + 1.0),
            None => ctx.size * 1.4,
        };
        if tasks && start.is_some() {
            indent += ctx.size * 1.3;
        }
        let bullets = ["•", "◦", "▪"];
        let level = self.stack.len() + depth;
        let space = self.block_space(ctx.size * 0.5);
        for (i, item) in items.iter().enumerate() {
            if self.full() {
                self.truncated = true;
                return;
            }
            let first = self.units.len();
            let inner = col.inset(indent, 0.0);
            self.after_heading = true;
            if item.blocks.is_empty() {
                self.paragraph(&[], inner, ctx, 0.0, false, Align::Left);
            } else {
                self.blocks(&item.blocks, inner, ctx, depth + 1);
            }
            if first >= self.units.len() {
                continue;
            }
            // Items sit close together; the first keeps the list's space.
            self.units[first].space = if i == 0 { space } else { ctx.size * 0.2 };
            let baseline = self.units[first].baseline.max(ctx.size);
            let number = start.map(|s| format!("{}.", s.saturating_add(i as u64)));
            match item.checked {
                Some(done) => {
                    let side = ctx.size * 0.78;
                    let x = inner.x - side - ctx.size * 0.45;
                    let y = baseline - side * 0.92;
                    let mut draws = vec![Draw::Rect {
                        x,
                        y,
                        w: side,
                        h: side,
                        fill: done.then_some(LINK),
                        stroke: Some((if done { LINK } else { MUTED }, 0.8)),
                        radius: side * 0.2,
                    }];
                    if done {
                        draws.push(Draw::Poly {
                            points: vec![
                                (x + side * 0.22, y + side * 0.52),
                                (x + side * 0.42, y + side * 0.72),
                                (x + side * 0.78, y + side * 0.3),
                            ],
                            width: side * 0.14,
                            stroke: Some(WHITE),
                            fill: None,
                            close: false,
                        });
                    }
                    self.units[first].draws.extend(draws);
                    if let Some(n) = number {
                        let c = Ctx {
                            color: MUTED,
                            ..*ctx
                        };
                        self.marker(
                            first,
                            &[Span {
                                text: n,
                                ..Default::default()
                            }],
                            col.x,
                            indent - ctx.size * 1.3,
                            baseline,
                            &c,
                        );
                    }
                }
                None => {
                    let text = number.unwrap_or_else(|| bullets[level % 3].to_owned());
                    let c = Ctx {
                        color: MUTED,
                        ..*ctx
                    };
                    self.marker(
                        first,
                        &[Span {
                            text,
                            ..Default::default()
                        }],
                        col.x,
                        indent,
                        baseline,
                        &c,
                    );
                }
            }
        }
        self.after_heading = false;
    }

    fn code(&mut self, language: &str, text: &str, col: Col, ctx: &Ctx) {
        let space = self.block_space(ctx.size * 0.7);
        let text = text.strip_suffix('\n').unwrap_or(text);
        let mono = Ctx {
            size: ctx.size * 0.82,
            color: INK,
            mono: true,
            line: 1.4,
            bold: false,
            italic: false,
        };
        self.gap(space, true);
        self.open(Decor::Panel {
            x0: col.x,
            x1: col.x + col.w,
            fill: Some(CODE_BG),
            stroke: None,
            radius: 4.0,
            bar: None,
        });
        let pad = mono.size * 0.9;
        self.gap(pad, true);
        let inner = col.inset(pad, pad);
        let source = self.code_lines(text, language);
        let total = source.len();
        for (i, runs) in source.iter().enumerate() {
            if self.full() {
                self.truncated = true;
                break;
            }
            let spans: Vec<Span> = runs.iter().map(|(s, _)| s.clone()).collect();
            let mut shaped = self.shape(&spans, &mono);
            for (st, (_, color)) in shaped.styles.iter_mut().zip(runs) {
                st.color = *color;
            }
            // Long lines wrap; the first two and last two lines stay together.
            let lines = self.lines(&shaped, inner.w, &mono);
            let n = lines.len();
            for (j, line) in lines.iter().enumerate() {
                let mut draws = Vec::new();
                self.draw_line(&shaped, line, inner.x, line.ascent, &mut draws);
                let last = j + 1 == n;
                let keep = (i == 0 && j == 0) || (i + 2 == total && last) || (!last && n <= 3);
                self.push(Unit {
                    height: line.ascent + line.descent,
                    keep,
                    draws,
                    baseline: line.ascent,
                    ..Default::default()
                });
            }
        }
        self.end_panel(pad);
        self.close();
    }

    /// The source's lines, each as runs of text with their colours
    /// (comments in italics).
    fn code_lines(&self, text: &str, language: &str) -> Vec<Vec<(Span, Rgb)>> {
        use super::super::syntax;
        let runs = syntax::highlight(text, syntax::language(language));
        let mut pieces: Vec<(usize, usize, Option<syntax::Kind>)> = Vec::new();
        let mut at = 0;
        for r in runs.iter() {
            let (s, e) = (r.start as usize, r.end as usize);
            if s > at {
                pieces.push((at, s, None));
            }
            pieces.push((s, e, Some(r.kind)));
            at = e;
        }
        if at < text.len() {
            pieces.push((at, text.len(), None));
        }
        let mut out: Vec<Vec<(Span, Rgb)>> = vec![Vec::new()];
        for (s, e, kind) in pieces {
            for (k, piece) in text[s..e].split('\n').enumerate() {
                if k > 0 {
                    out.push(Vec::new());
                }
                if piece.is_empty() {
                    continue;
                }
                if let Some(line) = out.last_mut() {
                    line.push((
                        Span {
                            text: piece.to_owned(),
                            italic: kind == Some(syntax::Kind::Comment),
                            ..Default::default()
                        },
                        kind.map_or(INK, syntax_rgb),
                    ));
                }
            }
        }
        out
    }

    fn display_math(&mut self, tex: &str, col: Col, ctx: &Ctx, space: f32) {
        let em = self
            .book
            .role(Role::Text)
            .map_or(1.0, |f| self.book.egui_em(f));
        let size = ctx.size * 1.05 / em;
        let typeset = if self.formulas.len() < MAX_FORMULAS {
            (self.typeset)(tex, true, size)
        } else {
            None
        };
        let Some(f) = typeset else {
            let muted = Ctx {
                italic: true,
                ..*ctx
            };
            self.paragraph(
                &[Span {
                    text: tex.to_owned(),
                    ..Default::default()
                }],
                col,
                &muted,
                space,
                false,
                Align::Center,
            );
            return;
        };
        let k = if f.width > col.w {
            col.w / f.width
        } else {
            1.0
        };
        let height = (f.ascent + f.descent) * k;
        let limit = self.page_height * 0.95;
        let k = if height > limit {
            k * limit / height
        } else {
            k
        };
        let pad = ctx.size * 0.4;
        let x = col.x + (col.w - f.width * k).max(0.0) / 2.0;
        let baseline = pad + f.ascent * k;
        let mut draws = Vec::new();
        self.formula(&f, x, baseline, k, ctx.color, &mut draws);
        self.formulas.push(f.clone());
        self.push(Unit {
            height: (f.ascent + f.descent) * k + 2.0 * pad,
            space,
            draws,
            baseline,
            ..Default::default()
        });
    }

    fn properties(&mut self, rows: &[(String, String)], col: Col, ctx: &Ctx) {
        if rows.is_empty() {
            return;
        }
        let space = self.block_space(ctx.size * 0.7);
        self.gap(space, true);
        self.open(Decor::Panel {
            x0: col.x,
            x1: col.x + col.w,
            fill: Some(CODE_BG),
            stroke: None,
            radius: 4.0,
            bar: None,
        });
        let small = Ctx {
            size: ctx.size * 0.82,
            line: 1.45,
            ..*ctx
        };
        self.gap(small.size * 0.6, true);
        let inner = col.inset(small.size, small.size);
        let key_w = (inner.w * 0.3).min(small.size * 11.0);
        for (i, (key, value)) in rows.iter().enumerate() {
            let k = Ctx {
                color: MUTED,
                ..small
            };
            let ks = self.shape(
                &[Span {
                    text: key.clone(),
                    ..Default::default()
                }],
                &k,
            );
            let vs = self.shape(
                &[Span {
                    text: value.clone(),
                    ..Default::default()
                }],
                &small,
            );
            let kl = self.lines(&ks, key_w - small.size * 0.6, &k);
            let vl = self.lines(&vs, inner.w - key_w, &small);
            let mut draws = Vec::new();
            let mut y = 0.0;
            for l in &kl {
                self.draw_line(&ks, l, inner.x, y + l.ascent, &mut draws);
                y += l.ascent + l.descent;
            }
            let hk = y;
            let mut y = 0.0;
            for l in &vl {
                self.draw_line(&vs, l, inner.x + key_w, y + l.ascent, &mut draws);
                y += l.ascent + l.descent;
            }
            self.push(Unit {
                height: hk.max(y),
                keep: i == 0,
                draws,
                baseline: kl.first().map_or(0.0, |l| l.ascent),
                ..Default::default()
            });
        }
        self.end_panel(small.size * 0.6);
        self.close();
    }

    fn picture(&mut self, p: &Picture, col: Col, ctx: &Ctx) {
        let space = self.block_space(ctx.size * 0.7);
        let shown = match (&p.pixels, &p.key) {
            (Some(px), Some(key)) => Some((px, key)),
            _ => None,
        };
        let Some((pixels, key)) = shown else {
            let muted = Ctx {
                color: MUTED,
                italic: true,
                ..*ctx
            };
            let text = match &p.problem {
                Some(why) => format!("[Image: {}] ({why})", p.alt),
                None => format!("[Image: {}]", p.alt),
            };
            self.paragraph(
                &[Span {
                    text,
                    link: p.link.clone(),
                    ..Default::default()
                }],
                col,
                &muted,
                space,
                false,
                Align::Left,
            );
            return;
        };
        let (index, pw, ph) = match self.picture_keys.get(key) {
            Some(hit) => *hit,
            None => {
                let (picture, w, h) = match pixels {
                    Pixels::Jpeg {
                        bytes,
                        width,
                        height,
                        components,
                    } => (
                        pdf::Picture::Jpeg {
                            bytes: bytes.to_vec(),
                            width: *width,
                            height: *height,
                            components: *components,
                        },
                        *width,
                        *height,
                    ),
                    Pixels::Rgba {
                        rgba,
                        width,
                        height,
                    } => {
                        let n = (*width as usize) * (*height as usize);
                        if rgba.len() < n * 4 {
                            return;
                        }
                        let mut rgb = Vec::with_capacity(n * 3);
                        let mut alpha = Vec::with_capacity(n);
                        let mut opaque = true;
                        for px in rgba.chunks_exact(4).take(n) {
                            rgb.extend_from_slice(&px[..3]);
                            alpha.push(px[3]);
                            opaque &= px[3] == 255;
                        }
                        (
                            pdf::Picture::Rgb {
                                width: *width,
                                height: *height,
                                rgb,
                                alpha: (!opaque).then_some(alpha),
                            },
                            *width,
                            *height,
                        )
                    }
                };
                self.pictures.push(picture);
                let hit = (self.pictures.len() - 1, w.max(1), h.max(1));
                self.picture_keys.insert(key.clone(), hit);
                hit
            }
        };
        // CSS pixels at 96 per inch; never wider than the column or taller
        // than a page.
        let want = p.width.map_or(pw as f32 * 0.75, |w| w as f32 * 0.75) * self.body / 11.0;
        let mut w = want.min(col.w);
        let mut h = w * ph as f32 / pw as f32;
        let limit = self.page_height * 0.92;
        if h > limit {
            w *= limit / h;
            h = limit;
        }
        let mut draws = vec![Draw::Image {
            picture: index,
            x: col.x,
            y: 0.0,
            w,
            h,
        }];
        if let Some(link) = &p.link {
            if *link != LinkTo::Note {
                draws.push(Draw::Link {
                    x0: col.x,
                    y0: 0.0,
                    x1: col.x + w,
                    y1: h,
                    to: link.clone(),
                });
            }
        }
        self.push(Unit {
            height: h,
            space,
            draws,
            ..Default::default()
        });
    }

    fn table(
        &mut self,
        align: &[Align],
        header: &[Vec<Span>],
        rows: &[Vec<Vec<Span>>],
        col: Col,
        ctx: &Ctx,
    ) {
        let columns = header
            .len()
            .max(rows.iter().map(Vec::len).max().unwrap_or(0))
            .clamp(1, MAX_COLUMNS);
        let space = self.block_space(ctx.size * 0.7);
        let text = Ctx {
            size: ctx.size * 0.9,
            line: 1.4,
            ..*ctx
        };
        let head = Ctx { bold: true, ..text };
        let pad = text.size * 0.5;
        // Set every cell once.
        let mut cells: Vec<Vec<Shaped>> = Vec::with_capacity(rows.len() + 1);
        for (r, row) in std::iter::once(header)
            .chain(rows.iter().map(Vec::as_slice))
            .enumerate()
        {
            if self.full() {
                self.truncated = true;
                break;
            }
            let c = if r == 0 { &head } else { &text };
            let shaped: Vec<Shaped> = (0..columns)
                .map(|i| self.shape(row.get(i).map_or(&[][..], Vec::as_slice), c))
                .collect();
            cells.push(shaped);
        }
        // Natural and smallest widths per column.
        let mut natural = vec![0.0f32; columns];
        let mut least = vec![0.0f32; columns];
        for row in &cells {
            for (i, s) in row.iter().enumerate() {
                let (mut line, mut word) = (0.0f32, 0.0f32);
                for (k, p) in s.pieces.iter().enumerate() {
                    if p.kind == Kind::Break {
                        natural[i] = natural[i].max(line);
                        line = 0.0;
                    }
                    if s.breaks.get(k).copied().unwrap_or(false) || p.kind != Kind::Glyph {
                        least[i] = least[i].max(word);
                        word = 0.0;
                    }
                    line += p.width;
                    if p.kind == Kind::Glyph || matches!(p.kind, Kind::Formula(_)) {
                        word += p.width;
                    }
                }
                natural[i] = natural[i].max(line);
                least[i] = least[i].max(word);
            }
        }
        let available = (col.w - 2.0 * pad * columns as f32).max(columns as f32 * 6.0);
        let sum_nat: f32 = natural.iter().sum();
        let sum_least: f32 = least.iter().sum();
        let widths: Vec<f32> = if sum_nat <= available {
            natural.clone()
        } else if sum_least >= available {
            least
                .iter()
                .map(|l| available * l / sum_least.max(0.001))
                .collect()
        } else {
            let extra = available - sum_least;
            let flex: f32 = natural.iter().zip(&least).map(|(n, l)| n - l).sum();
            natural
                .iter()
                .zip(&least)
                .map(|(n, l)| l + extra * (n - l) / flex.max(0.001))
                .collect()
        };
        let widths: Vec<f32> = widths.iter().map(|w| w.max(4.0) + 2.0 * pad).collect();
        let total: f32 = widths.iter().sum();
        let mut header_unit = None;
        for (r, row) in cells.iter().enumerate() {
            let mut draws = Vec::new();
            let mut x = col.x;
            let mut height = 0.0f32;
            let mut laid: Vec<(Vec<Line>, f32)> = Vec::with_capacity(columns);
            for (i, s) in row.iter().enumerate() {
                let c = if r == 0 { &head } else { &text };
                let lines = self.lines(s, widths[i] - 2.0 * pad, c);
                let h: f32 = lines.iter().map(|l| l.ascent + l.descent).sum();
                height = height.max(h);
                laid.push((lines, x));
                x += widths[i];
            }
            let height = height + 2.0 * pad;
            if r == 0 {
                draws.push(Draw::Rect {
                    x: col.x,
                    y: 0.0,
                    w: total,
                    h: height,
                    fill: Some(HEAD_BG),
                    stroke: None,
                    radius: 0.0,
                });
            }
            for (i, (lines, x0)) in laid.iter().enumerate() {
                let mut y = pad;
                for l in lines {
                    let dx = match align.get(i).copied().unwrap_or(Align::Left) {
                        Align::Left => 0.0,
                        Align::Center => ((widths[i] - 2.0 * pad - l.width) / 2.0).max(0.0),
                        Align::Right => (widths[i] - 2.0 * pad - l.width).max(0.0),
                    };
                    self.draw_line(&row[i], l, x0 + pad + dx, y + l.ascent, &mut draws);
                    y += l.ascent + l.descent;
                }
            }
            // Borders: each row draws its own, so a split table stays boxed.
            let mut x = col.x;
            for w in widths.iter().chain(std::iter::once(&0.0)) {
                draws.push(Draw::Line {
                    a: (x, 0.0),
                    b: (x, height),
                    width: 0.5,
                    color: RULE,
                    dash: false,
                });
                x += w;
            }
            for y in [0.0, height] {
                draws.push(Draw::Line {
                    a: (col.x, y),
                    b: (col.x + total, y),
                    width: 0.5,
                    color: RULE,
                    dash: false,
                });
            }
            let at = self.push(Unit {
                height,
                space: if r == 0 { space } else { 0.0 },
                keep: r == 0,
                draws,
                header: header_unit,
                baseline: pad + ctx.size,
                ..Default::default()
            });
            if r == 0 {
                header_unit = Some(at);
            }
        }
    }

    /// Text centred on a point, for diagrams.
    #[allow(clippy::too_many_arguments)]
    fn label(
        &mut self,
        text: &str,
        center: (f32, f32),
        size: f32,
        color: Rgb,
        bold: bool,
        italic: bool,
        mono: bool,
        out: &mut Vec<Draw>,
    ) {
        // fin2: italic labels in italics; monospace families in the
        // monospace faces.
        let ctx = Ctx {
            size,
            color,
            bold,
            italic,
            mono,
            line: 1.2,
        };
        let lines: Vec<&str> = text.lines().take(40).collect();
        let step = size * 1.2;
        let top = center.1 - step * lines.len() as f32 / 2.0;
        for (i, l) in lines.iter().enumerate() {
            let shaped = self.shape(
                &[Span {
                    text: (*l).to_owned(),
                    bold,
                    ..Default::default()
                }],
                &ctx,
            );
            let line = self.measure(&shaped, 0, shaped.pieces.len(), &ctx);
            let x = center.0 - line.width / 2.0;
            let baseline = top + step * i as f32 + step * 0.78;
            self.draw_line(&shaped, &line, x, baseline, out);
        }
    }

    fn diagram(&mut self, source: &str, col: Col, ctx: &Ctx) {
        use super::super::mermaid;
        if self.diagrams >= MAX_DIAGRAMS {
            return self.code("mermaid", source, col, ctx);
        }
        self.diagrams += 1;
        // Labels are measured as egui would at the diagram's size (13), in
        // the plain face.
        let ee = self
            .book
            .role(Role::Text)
            .map_or(0.85, |f| self.book.egui_em(f));
        // fin2: or in the face its `fontFamily` names, when the PDF may
        // carry it.
        let family = mermaid::config::font_family(&mermaid::config::read(source));
        let face_role = family.as_deref().and_then(|f| self.book.diagram_role(f));
        let measure_role = face_role.unwrap_or(Role::Text);
        let ee_measure = self
            .book
            .role(measure_role)
            .map_or(ee, |f| self.book.egui_em(f));
        let (diagram, placed) = {
            let ee = ee_measure;
            let book = &mut *self.book;
            let mut cache: HashMap<char, f32> = HashMap::new();
            let measure = std::cell::RefCell::new(move |text: &str| -> egui::Vec2 {
                let size = 13.0 * ee;
                let mut widest = 0.0f32;
                let mut lines = 0;
                for line in text.lines().take(200) {
                    lines += 1;
                    let mut w = 0.0;
                    // mm-polish: formatting marks take no room; an icon
                    // takes about an em.
                    let icons = line.matches(mermaid::label::ICON).count();
                    w += icons as f32 * mermaid::label::ICON_EM * size;
                    let line = mermaid::label::plain(line);
                    for c in line.chars().take(400) {
                        let a =
                            *cache
                                .entry(c)
                                .or_insert_with(|| match book.glyph(measure_role, c) {
                                    Some((f, g)) => {
                                        let face = book.face(f);
                                        f32::from(face.advance(g)) / f32::from(face.upem)
                                    }
                                    None => 0.55,
                                });
                        w += a * size;
                    }
                    widest = widest.max(w);
                }
                egui::Vec2::new(widest, lines.max(1) as f32 * 13.0)
            });
            let call = |t: &str| {
                let mut f = measure.borrow_mut();
                (*f)(t)
            };
            mermaid::typefaces::for_pdf(|| mermaid::prepare(source, &call))
        };
        let Some(placed) = placed else {
            // The same reason the app shows, with its line for a mistake.
            let note = diagram.problem().unwrap_or_else(|| {
                "This diagram has nothing Note Lab can draw. Showing its source.".into()
            });
            let muted = Ctx {
                color: MUTED,
                size: ctx.size * 0.85,
                ..*ctx
            };
            let space = self.block_space(ctx.size * 0.7);
            self.paragraph(
                &[Span {
                    text: note,
                    ..Default::default()
                }],
                col,
                &muted,
                space,
                true,
                Align::Left,
            );
            self.after_heading = true;
            return self.code("mermaid", source, col, ctx);
        };
        let space = self.block_space(ctx.size * 0.7);
        // Diagram points to page points: as the Read view sizes it next to
        // body text, never wider than the column or taller than a page.
        let base = self.body / (17.0 * ee);
        let mut k = base.min(col.w / placed.size.x.max(1.0));
        if placed.size.y * k > self.page_height * 0.92 {
            k = self.page_height * 0.92 / placed.size.y.max(1.0);
        }
        let x0 = col.x + (col.w - placed.size.x * k).max(0.0) / 2.0;
        let at = |p: egui::Pos2| (x0 + p.x * k, p.y * k);
        // Every diagram type draws through the mermaid slice's primitives:
        // shapes, lines, arrow heads and labels in draw order with their
        // colours resolved (light palette, as on paper).
        use super::super::mermaid::paint::{self, PrimKind, ShapeKind};
        // fin-polish: colours as written; translucent marks keep their
        // alpha (an ExtGState), so overlaps show through.
        let rgb = |c: [u8; 4]| -> Rgb { [c[0], c[1], c[2]] };
        let measure = |t: &str, size: f32| mermaid::estimate(t) * (size / 13.0);
        let prims = paint::primitives(&placed, &paint::Palette::light(), &measure);
        let mut draws = Vec::new();
        let mut alpha = (1.0f32, 1.0f32);
        for prim in prims {
            let want = (
                prim.fill.map_or(1.0, |c| f32::from(c[3]) / 255.0),
                prim.stroke.map_or(1.0, |c| f32::from(c[3]) / 255.0),
            );
            let want = if matches!(prim.kind, PrimKind::Text { .. }) {
                (want.0, want.0)
            } else {
                want
            };
            if (want.0 - alpha.0).abs() > 0.004 || (want.1 - alpha.1).abs() > 0.004 {
                draws.push(Draw::Alpha {
                    fill: want.0,
                    stroke: want.1,
                });
                alpha = want;
            }
            let fill = prim.fill.map(rgb);
            let stroke = prim.stroke.map(rgb);
            let width = (prim.width * k).max(0.3);
            let dashed_outline = |pts: &[(f32, f32)], close: bool, draws: &mut Vec<Draw>| {
                if let Some(color) = stroke {
                    let n = pts.len();
                    let segs = if close { n } else { n.saturating_sub(1) };
                    for i in 0..segs {
                        draws.push(Draw::Line {
                            a: pts[i],
                            b: pts[(i + 1) % n],
                            width,
                            color,
                            dash: true,
                        });
                    }
                }
            };
            match prim.kind {
                PrimKind::Shape(ShapeKind::Rect { rect, radius }) => {
                    let (x, y) = at(rect.min);
                    draws.push(Draw::Rect {
                        x,
                        y,
                        w: rect.width() * k,
                        h: rect.height() * k,
                        fill,
                        stroke: if prim.dashed {
                            None
                        } else {
                            stroke.map(|c| (c, width))
                        },
                        radius: radius * k,
                    });
                    if prim.dashed {
                        let r = rect;
                        let pts: Vec<(f32, f32)> = [
                            r.left_top(),
                            r.right_top(),
                            r.right_bottom(),
                            r.left_bottom(),
                        ]
                        .into_iter()
                        .map(at)
                        .collect();
                        dashed_outline(&pts, true, &mut draws);
                    }
                }
                PrimKind::Shape(ShapeKind::Ellipse { center, radius }) => {
                    let (cx, cy) = at(center);
                    draws.push(Draw::Ellipse {
                        cx,
                        cy,
                        rx: radius.x * k,
                        ry: radius.y * k,
                        fill,
                        stroke: stroke.map(|c| (c, width)),
                    });
                }
                PrimKind::Shape(ShapeKind::Polyline(points)) => {
                    let pts: Vec<(f32, f32)> = points.iter().map(|p| at(*p)).collect();
                    if prim.dashed {
                        dashed_outline(&pts, false, &mut draws);
                    } else if let Some(color) = stroke {
                        draws.push(Draw::Poly {
                            points: pts,
                            width,
                            stroke: Some(color),
                            fill: None,
                            close: false,
                        });
                    }
                }
                PrimKind::Shape(shape) => {
                    // Polygons, pie wedges and Sankey bands as closed outlines.
                    let pts: Vec<(f32, f32)> = shape.outline().into_iter().map(at).collect();
                    if pts.len() < 3 {
                        continue;
                    }
                    draws.push(Draw::Poly {
                        points: pts.clone(),
                        width,
                        stroke: if prim.dashed { None } else { stroke },
                        fill,
                        close: true,
                    });
                    if prim.dashed {
                        dashed_outline(&pts, true, &mut draws);
                    }
                }
                PrimKind::Text {
                    text,
                    center,
                    size,
                    bold,
                    italic,
                    angle,
                    ..
                } => {
                    if text.is_empty() {
                        continue;
                    }
                    let color = fill.unwrap_or(INK);
                    let from = draws.len();
                    let c = at(center);
                    // fin2: in its own family's face, or the diagram's.
                    let role = match prim.font.as_deref() {
                        Some(f) => self.book.diagram_role(f),
                        None => face_role,
                    };
                    let em = role
                        .and_then(|r| self.book.role(r))
                        .map_or(ee, |f| self.book.egui_em(f));
                    self.diagram_role = role;
                    let mono = role == Some(Role::Mono);
                    self.label(
                        &text,
                        c,
                        size * em * k,
                        color,
                        bold,
                        italic,
                        mono,
                        &mut draws,
                    );
                    self.diagram_role = None;
                    // fin-polish: a turned label turns about its centre (the
                    // page's y grows upward, so the angle changes sign).
                    if angle != 0.0 {
                        let (sin, cos) = angle.sin_cos();
                        for d in &mut draws[from..] {
                            if let Draw::Text { x, y, angle: a, .. } = d {
                                let (dx, dy) = (*x - c.0, *y - c.1);
                                *x = c.0 + dx * cos - dy * sin;
                                *y = c.1 + dx * sin + dy * cos;
                                *a = -angle;
                            }
                        }
                    }
                }
            }
        }
        if alpha != (1.0, 1.0) {
            draws.push(Draw::Alpha {
                fill: 1.0,
                stroke: 1.0,
            });
        }
        self.push(Unit {
            height: placed.size.y * k + 4.0,
            space,
            draws,
            ..Default::default()
        });
    }
}

// ---------------------------------------------------------------- pages

/// Where a unit went: page, top (from the content area's top) and, for a
/// unit taller than a page, how far into it this slice starts.
#[derive(Clone, Copy, Debug)]
struct Placement {
    unit: usize,
    page: usize,
    top: f32,
    slice: f32,
}

fn paginate(units: &[Unit], height: f32) -> Vec<Placement> {
    let mut out = Vec::with_capacity(units.len() + 16);
    let (mut page, mut y) = (0usize, 0.0f32);
    // Whether the unit about to be placed is inside a run already checked.
    let mut in_run = false;
    // The header row last placed, and on which page.
    let mut header_page: Option<(usize, usize)> = None;
    let mut i = 0;
    while i < units.len() && page < pdf::MAX_PAGES {
        let u = &units[i];
        if !in_run {
            // The run that must stay together, starting here: it moves to
            // the next page whole when it does not fit but would there.
            let mut total = 0.0;
            let mut j = i;
            while j < units.len() && j - i < MAX_CHAIN {
                total += units[j].height
                    + if j == i && y == 0.0 {
                        0.0
                    } else {
                        units[j].space
                    };
                if !units[j].keep {
                    break;
                }
                j += 1;
            }
            if y > 0.0 && y + total > height && total <= height {
                page += 1;
                y = 0.0;
            }
        }
        in_run = u.keep;
        if y > 0.0 && y + u.space + u.height > height {
            page += 1;
            y = 0.0;
        }
        // A table row opening a page brings its header row along.
        if y == 0.0 {
            if let Some(h) = u.header.filter(|h| *h < i) {
                if header_page != Some((h, page)) && units[h].height < height / 2.0 {
                    out.push(Placement {
                        unit: h,
                        page,
                        top: 0.0,
                        slice: 0.0,
                    });
                    y = units[h].height;
                    header_page = Some((h, page));
                }
            }
        }
        let space = if y == 0.0 { 0.0 } else { u.space };
        if u.height > height {
            // Taller than a page: in slices, a page each.
            if y > 0.0 {
                page += 1;
            }
            let mut done = 0.0;
            loop {
                out.push(Placement {
                    unit: i,
                    page,
                    top: 0.0,
                    slice: done,
                });
                done += height;
                if done >= u.height || page + 1 >= pdf::MAX_PAGES {
                    break;
                }
                page += 1;
            }
            y = (u.height - (done - height)).clamp(0.0, height);
        } else {
            out.push(Placement {
                unit: i,
                page,
                top: y + space,
                slice: 0.0,
            });
            y += space + u.height;
        }
        if units.get(i + 1).is_some_and(|n| n.header == Some(i)) {
            header_page = Some((i, page));
        }
        i += 1;
    }
    out
}

/// What layout and painting produced.
pub(super) struct Rendered {
    pub doc: Doc,
    pub truncated: bool,
}

/// Lay out `blocks` and paint them. `progress` counts units laid out and
/// pages painted.
pub(super) fn render(
    blocks: &[Block],
    title: &str,
    opts: &Options,
    book: &mut FontBook,
    typeset: &mut Typeset<'_>,
    progress: &AtomicUsize,
) -> Result<Rendered, String> {
    let (pw, ph) = (
        opts.page.0.clamp(72.0, 14_400.0),
        opts.page.1.clamp(72.0, 14_400.0),
    );
    let scale = opts.scale.clamp(0.25, 2.0);
    let margin = opts.margin.clamp(0.0, pw.min(ph) / 3.0);
    // Page numbers need room under the text.
    let footer = if opts.page_numbers {
        (24.0 - margin).max(0.0)
    } else {
        0.0
    };
    let content_h = ph - 2.0 * margin - footer;
    let col = Col {
        x: margin,
        w: pw - 2.0 * margin,
    };
    if content_h < 36.0 || col.w < 36.0 {
        return Err("the margins leave no room on the page".into());
    }
    if book.role(Role::Text).is_none() {
        return Err("no usable font was found to set the text".into());
    }
    let mut engine = Engine::new(book, typeset, 11.0 * scale, content_h);
    let ctx = engine.ctx();
    // Footnotes go last, under a short rule.
    let (notes, body): (Vec<&Block>, Vec<&Block>) = blocks
        .iter()
        .partition(|b| matches!(b, Block::Footnote { .. }));
    for b in body {
        if engine.full() {
            engine.truncated = true;
            break;
        }
        engine.block(b, col, &ctx, 0);
        progress.store(engine.units.len(), Ordering::Relaxed);
    }
    if !notes.is_empty() && !engine.full() {
        engine.push(Unit {
            height: ctx.size,
            space: ctx.size,
            keep: true,
            draws: vec![Draw::Line {
                a: (col.x, ctx.size / 2.0),
                b: (col.x + col.w / 3.0, ctx.size / 2.0),
                width: 0.5,
                color: RULE,
                dash: false,
            }],
            ..Default::default()
        });
        for b in notes {
            engine.block(b, col, &ctx, 0);
        }
    }
    if engine.truncated {
        let muted = Ctx {
            color: MUTED,
            italic: true,
            ..ctx
        };
        engine.units.truncate(MAX_UNITS - 64);
        engine.glyphs = 0;
        engine.paragraph(
            &[Span {
                text: "The rest of this note was left out: it is too long to export.".into(),
                ..Default::default()
            }],
            col,
            &muted,
            ctx.size,
            false,
            Align::Left,
        );
        engine.truncated = true;
    }
    if engine.units.is_empty() {
        engine.gap(1.0, false);
    }
    let placements = paginate(&engine.units, content_h);
    let pages = placements.last().map_or(1, |p| p.page + 1);
    if pages >= pdf::MAX_PAGES {
        return Err(format!("the note needs more than {} pages", pdf::MAX_PAGES));
    }
    // Page numbers, set before painting.
    let mut footers: Vec<Vec<Draw>> = Vec::new();
    if opts.page_numbers {
        let size = (8.5 * scale).clamp(6.0, 14.0);
        let fctx = Ctx {
            size,
            color: MUTED,
            bold: false,
            italic: false,
            mono: false,
            line: 1.2,
        };
        for i in 0..pages {
            let shaped = engine.shape(
                &[Span {
                    text: format!("{} / {}", i + 1, pages),
                    ..Default::default()
                }],
                &fctx,
            );
            let line = engine.measure(&shaped, 0, shaped.pieces.len(), &fctx);
            let mut draws = Vec::new();
            engine.draw_line(&shaped, &line, (pw - line.width) / 2.0, 0.0, &mut draws);
            footers.push(draws);
        }
    }
    // Where each anchor landed.
    let mut anchors: HashMap<String, (usize, f32)> = HashMap::new();
    for p in &placements {
        if let Some(a) = &engine.units[p.unit].anchor {
            anchors
                .entry(a.clone())
                .or_insert((p.page, ph - margin - p.top));
        }
    }
    // Box extents per page.
    let mut extents: BTreeMap<(usize, u32), (f32, f32)> = BTreeMap::new();
    for p in &placements {
        let u = &engine.units[p.unit];
        let top = p.top;
        let bottom = (p.top + u.height - p.slice).min(content_h);
        for d in &u.decor {
            let e = extents.entry((p.page, *d)).or_insert((top, bottom));
            e.0 = e.0.min(top);
            e.1 = e.1.max(bottom);
        }
    }
    let mut doc = Doc {
        title: title.to_owned(),
        ..Default::default()
    };
    let mut fonts = Fonts {
        map: Vec::new(),
        order: Vec::new(),
    };
    let mut pages_out: Vec<Page> = (0..pages)
        .map(|_| Page {
            width: pw,
            height: ph,
            ..Default::default()
        })
        .collect();
    let mut contents: Vec<Content> = (0..pages).map(|_| Content::default()).collect();
    // Boxes under their units, outer boxes first.
    for ((page, d), (top, bottom)) in &extents {
        let c = &mut contents[*page];
        let y0 = ph - margin - bottom;
        let h = bottom - top;
        match &engine.decor[*d as usize] {
            Decor::Bar { x, width, color } => c.fill_rect(*x, y0, *width, h, *color),
            Decor::Panel {
                x0,
                x1,
                fill,
                stroke,
                radius,
                bar,
            } => {
                c.round_rect(
                    *x0,
                    y0,
                    x1 - x0,
                    h,
                    *radius,
                    *fill,
                    stroke.map(|s| (s, 0.75)),
                );
                if let Some(b) = bar {
                    c.fill_rect(*x0, y0, 3.0, h, *b);
                }
            }
        }
    }
    for p in &placements {
        let u = &engine.units[p.unit];
        let origin = ph - margin - p.top + p.slice;
        let sliced = u.height > content_h;
        let (c, page) = (&mut contents[p.page], &mut pages_out[p.page]);
        if sliced {
            c.save();
            c.clip(0.0, margin + footer, pw, content_h);
        }
        for d in &u.draws {
            paint(d, origin, c, page, &mut fonts, &anchors);
        }
        if sliced {
            c.restore();
        }
        if let Some((level, title)) = &u.mark {
            if p.slice == 0.0 {
                doc.outline.push(Mark {
                    level: *level,
                    title: title.clone(),
                    page: p.page,
                    y: (origin + 4.0).min(ph),
                });
            }
        }
    }
    let baseline = ((margin + footer) / 2.0).max(10.0) - (8.5 * scale).clamp(6.0, 14.0) * 0.3;
    for (i, draws) in footers.iter().enumerate() {
        for d in draws {
            paint(
                d,
                baseline,
                &mut contents[i],
                &mut pages_out[i],
                &mut fonts,
                &anchors,
            );
        }
    }
    for (page, content) in pages_out.iter_mut().zip(contents) {
        page.content = content.ops;
        progress.fetch_add(1, Ordering::Relaxed);
    }
    doc.pages = pages_out;
    doc.pictures = std::mem::take(&mut engine.pictures);
    // Fonts in the order the pages name them, with the glyphs they use.
    doc.fonts = fonts
        .order
        .iter()
        .map(|&b| pdf::FontUse {
            face: engine.book.faces[b].clone(),
            glyphs: engine.book.used[b].clone(),
        })
        .collect();
    Ok(Rendered {
        doc,
        truncated: engine.truncated,
    })
}

/// The document's font numbers for the book's faces, given on first use.
struct Fonts {
    map: Vec<Option<usize>>,
    order: Vec<usize>,
}
impl Fonts {
    fn number(&mut self, face: usize) -> usize {
        if face >= self.map.len() {
            self.map.resize(face + 1, None);
        }
        *self.map[face].get_or_insert_with(|| {
            self.order.push(face);
            self.order.len() - 1
        })
    }
}

/// Paint one drawing with its unit's top at `origin` (PDF y).
fn paint(
    d: &Draw,
    origin: f32,
    c: &mut Content,
    page: &mut Page,
    fonts: &mut Fonts,
    anchors: &HashMap<String, (usize, f32)>,
) {
    let y = |v: f32| origin - v;
    match d {
        Draw::Text {
            font,
            size,
            x,
            y: by,
            gids,
            color,
            bold,
            slant,
            angle,
        } => {
            let index = fonts.number(*font);
            page.fonts.insert(index);
            c.glyphs_turned(
                index,
                *size,
                *x,
                y(*by),
                gids,
                *color,
                *bold,
                *slant,
                *angle,
            );
        }
        Draw::Alpha { fill, stroke } => c.alpha(*fill, *stroke),
        Draw::Rect {
            x,
            y: ry,
            w,
            h,
            fill,
            stroke,
            radius,
        } => c.round_rect(*x, y(ry + h), *w, *h, *radius, *fill, *stroke),
        Draw::Line {
            a,
            b,
            width,
            color,
            dash,
        } => c.line((a.0, y(a.1)), (b.0, y(b.1)), *width, *color, *dash),
        Draw::Poly {
            points,
            width,
            stroke,
            fill,
            close,
        } => {
            let pts: Vec<(f32, f32)> = points.iter().map(|p| (p.0, y(p.1))).collect();
            c.poly(&pts, *width, *stroke, *fill, *close);
        }
        Draw::Ellipse {
            cx,
            cy,
            rx,
            ry,
            fill,
            stroke,
        } => c.ellipse(*cx, y(*cy), *rx, *ry, *fill, *stroke),
        Draw::Image {
            picture,
            x,
            y: iy,
            w,
            h,
        } => {
            page.images.insert(*picture);
            c.image(*picture, *x, y(iy + h), *w, *h);
        }
        Draw::Link { x0, y0, x1, y1, to } => {
            let target = match to {
                LinkTo::Web(url) => Some(Target::Uri(url.clone())),
                LinkTo::Heading(h) => anchors
                    .get(&slug(h))
                    .map(|(p, top)| Target::Page { page: *p, y: *top }),
                LinkTo::Footnote(l) => anchors
                    .get(&format!("fn:{l}"))
                    .map(|(p, top)| Target::Page { page: *p, y: *top }),
                LinkTo::Note => None,
            };
            if let Some(target) = target {
                page.links.push(pdf::Link {
                    rect: [*x0, y(*y1), *x1, y(*y0)],
                    target,
                });
            }
        }
    }
}

#[cfg(test)]
#[path = "pdf_layout_tests.rs"]
mod tests;
