//! Graph labels slice (graphlabels): the graph's text, drawn.
//!
//! - Note labels: placed by `graph_labels::Placer` in priority order (the
//!   locked note, the hovered one, find's choice, then find matches, the
//!   lit neighbourhood and the most important notes), on soft plates in
//!   the paper colour so links never run through text; they fade in and out
//!   (not with Reduce motion) and keep their spots while the camera moves.
//! - Their text: a `graph-label:` or `short:` property, else the title
//!   (wrapped onto two lines; when a cut is unavoidable the distinctive part
//!   stays, or a shorter first alias stands in). The locked note gets its
//!   folder as a muted second line.
//! - Region names: folder names at overview, subfolder names at mid zoom,
//!   cross-fading into note labels as the graph is zoomed in.
//! - The hub arrangement: a locked note with many neighbours has them in
//!   folder arcs around it, labels facing outward.
//! - The neighbour list: the locked note's neighbours, incoming and
//!   outgoing, by folder; hovering a row lights its note, a click locks it.
use super::glabels::{self as gl, Kind};
use super::nav::{mix, slot_color, text_tone, Bubble, Closer, Goal, Overview};
use super::*;
use eframe::egui::text::{LayoutJob, TextFormat};

/// How long a label takes to fade in or out.
const FADE_SECONDS: f32 = 0.15;
/// A locked note with at least this many direct links has them arranged.
pub(super) const HUB_NEIGHBOURS: usize = 16;
/// Room around a label's text inside its plate.
const PAD: Vec2 = Vec2::new(3.5, 1.0);
/// Labels drawn per frame beyond the locked or hovered neighbourhood.
const MAX_RANKED_LABELS: usize = 300;
/// Labels drawn per frame in a neighbourhood (or with Labels: All).
const MAX_NEIGHBOURHOOD_LABELS: usize = 1500;
/// Labels Auto shows on a large graph at fit, at the middle density.
const OVERVIEW_LABELS: f32 = 14.0;
/// The widest a note label grows (two lines of this), at text size 1.
const LABEL_WIDTH: f32 = 190.0;
/// Fitted texts kept at most (cleared beyond).
const FITTED_LIMIT: usize = 20_000;
/// Ids for the arrangement's folder headings (never a node).
const HEADING_ID: u32 = u32::MAX - 4096;

/// What the label pass needs to know about this frame.
pub(super) struct LabelState<'a> {
    pub highlight: Option<usize>,
    pub active: Option<usize>,
    pub cursor: Option<usize>,
    pub centre: Option<usize>,
    pub lit: Option<&'a [u8]>,
    pub gentle: bool,
    pub neighbors: Option<&'a [bool]>,
    pub fade: f32,
    pub matched: Option<&'a [bool]>,
    /// Find's highlighted suggestion.
    pub pick: Option<usize>,
    pub bubbles: &'a [Bubble],
    pub positions: &'a [Vec2],
    pub filtered: &'a [bool],
    /// Looking closer: the locked note on screen; labels face away from it.
    pub outward: Option<Pos2>,
    /// Marks drawn faint (outside a lock): not in a label's way.
    pub dim: &'a [bool],
    /// The hub arrangement shown now.
    pub arcs: Option<&'a ArcView>,
    /// Notes labelled always (the context menu) and a path's notes.
    pub always: &'a [usize],
    pub clustering: bool,
}

/// The hub arrangement: which column each neighbour is in, the folder
/// headings, and the text it was laid out with.
#[derive(Clone, Debug)]
pub(super) struct ArcView {
    pub right: HashMap<usize, bool>,
    /// (text, colour, place in the world, right column; None: centred).
    pub headings: Vec<(String, Color32, Vec2, Option<bool>)>,
    /// Each group's run of notes in one column, top to bottom, and its colour.
    pub runs: Vec<(Vec<usize>, Color32, bool)>,
    /// Label width and text size of the arranged notes.
    pub width: f32,
    pub font: f32,
    /// Marks no larger than this (rows are close).
    pub radius: f32,
    /// Neighbours without a row, in the block under the hub.
    pub block: Vec<usize>,
    /// The room it was made for.
    pub room: Vec2,
    pub zoom: f32,
}

/// A label fading in or out, and where it was last drawn.
struct Fade {
    alpha: f32,
    plate: Rect,
    galley: Arc<egui::Galley>,
    leader: Option<(Pos2, Pos2)>,
}

type FitKey = (u32, u32, u32, u8, gl::Shared, bool);

/// What labelling remembers between frames.
#[derive(Default)]
pub(super) struct Memory {
    key: u64,
    previous: HashMap<u32, gl::Slot>,
    fades: HashMap<u32, Fade>,
    fitted: HashMap<FitKey, Arc<str>>,
    /// Per node: its label text (a property or the title), whether that is
    /// a property, and its first alias.
    sources: Vec<Option<(Arc<str>, bool, Option<Arc<str>>)>>,
    /// Labels painted last frame: (node, plate, text). Headings use ids
    /// at `HEADING_ID` and above.
    pub placed: Vec<(u32, Rect, Arc<str>)>,
    regions: Option<(u64, Arc<Regions>)>,
    /// The bold face this frame (or the interface face).
    bold: egui::FontFamily,
    last: Option<f64>,
    /// No fades on the first frame of new data.
    pub fresh: bool,
    pub animating: bool,
    /// Tests: the marks labels kept clear of last frame, and the note lit
    /// as hovered.
    #[cfg(test)]
    pub marks: Vec<(u32, Rect)>,
    #[cfg(test)]
    pub highlight: Option<usize>,
}
impl Memory {
    fn reset(&mut self, key: u64, n: usize) {
        if self.key != key || self.sources.len() != n {
            *self = Self {
                key,
                sources: vec![None; n],
                fresh: true,
                ..Default::default()
            };
        }
    }
}

/// Folder and subfolder names and where they go.
struct Regions {
    /// Subfolder names and parents, and the subfolders with an anchor,
    /// most notes first (worked out once, not on every frame).
    sub_names: Vec<String>,
    sub_parent: Vec<u16>,
    sub_order: Vec<usize>,
    /// Each folder's and subfolder's anchor and spread (world).
    top: Vec<Option<(Vec2, Vec2)>>,
    sub: Vec<Option<(Vec2, Vec2)>>,
}

/// A label's text: a `graph-label:` (or `short:`) property in the note's
/// front matter, if any.
pub(super) fn explicit_label(text: &str) -> Option<String> {
    let (yaml, _) = crate::tags::front_matter(text)?;
    for key in ["graph-label:", "short:"] {
        for line in yaml.lines() {
            let Some(value) = line.strip_prefix(key) else {
                continue;
            };
            let mut v = value.trim();
            for q in ['"', '\''] {
                if let Some(inner) = v.strip_prefix(q).and_then(|r| r.strip_suffix(q)) {
                    v = inner.trim();
                }
            }
            let plain = !v.is_empty()
                && v.chars().count() <= 80
                && !v.contains(char::is_control)
                && !v.starts_with(['[', '{', '|', '>', '&', '*', '#']);
            if plain {
                return Some(v.to_owned());
            }
        }
    }
    None
}

/// The muted second line: where a note lives ("Surveying › Adjustment"),
/// leaving out folders its title already names; its first tag when it
/// lives at the top.
pub(super) fn folder_line(path: &str, title: &str, tag: Option<&str>) -> Option<String> {
    let mut folders: Vec<&str> = path.split('/').collect();
    folders.pop();
    let lower = title.to_lowercase();
    while folders
        .last()
        .is_some_and(|f| folders.len() > 1 && lower.starts_with(&f.to_lowercase()))
    {
        folders.pop();
    }
    if folders.is_empty() {
        return tag.map(|t| format!("#{}", t.trim_start_matches('#')));
    }
    Some(folders.join(" › "))
}

/// Text laid out for a label: its lines (and a muted second line), in the
/// interface face or its bold face, aligned for the side it sits on.
#[allow(clippy::too_many_arguments)]
fn label_galley(
    ui: &egui::Ui,
    text: &str,
    second: Option<&str>,
    size: f32,
    bold: Option<&egui::FontFamily>,
    colour: Color32,
    second_colour: Color32,
    align: i8,
) -> Arc<egui::Galley> {
    let mut job = LayoutJob::default();
    job.append(
        text,
        0.0,
        TextFormat {
            font_id: egui::FontId::new(
                size,
                bold.cloned().unwrap_or(egui::FontFamily::Proportional),
            ),
            color: colour,
            ..Default::default()
        },
    );
    if let Some(s) = second {
        job.append(
            &format!("\n{s}"),
            0.0,
            TextFormat {
                font_id: egui::FontId::proportional((size * 0.84).max(10.0)),
                color: second_colour,
                ..Default::default()
            },
        );
    }
    job.halign = match align {
        a if a < 0 => egui::Align::LEFT,
        0 => egui::Align::Center,
        _ => egui::Align::RIGHT,
    };
    ui.fonts(|f| f.layout_job(job))
}

/// The bold face when this context has one (the app loads static bold
/// faces), else the interface face. Looked up once a frame.
fn bold_family(ui: &egui::Ui) -> egui::FontFamily {
    let name = super::super::fonts::BOLD;
    let found = ui.fonts(|f| {
        f.families()
            .iter()
            .any(|fam| matches!(fam, egui::FontFamily::Name(n) if &**n == name))
    });
    if found {
        egui::FontFamily::Name(name.into())
    } else {
        egui::FontFamily::Proportional
    }
}
/// The face for a label: bold or the interface face.
fn face(bold: bool, family: &egui::FontFamily) -> egui::FontFamily {
    if bold {
        family.clone()
    } else {
        egui::FontFamily::Proportional
    }
}

/// A label drawn: its plate in the paper colour, then its text, and a thin
/// leader line back to its mark when it moved out.
fn draw_label(
    shapes: &mut Vec<egui::Shape>,
    plate: Rect,
    galley: Arc<egui::Galley>,
    alpha: f32,
    leader: Option<(Pos2, Pos2)>,
) {
    if let Some((a, b)) = leader {
        shapes.push(egui::Shape::line_segment(
            [a, b],
            egui::Stroke::new(0.9, tint(muted(), 0.6 * alpha)),
        ));
    }
    shapes.push(egui::Shape::Rect(egui::epaint::RectShape::filled(
        plate,
        4.0,
        canvas().gamma_multiply(0.9 * alpha),
    )));
    let at = plate.min + PAD - galley.rect.min.to_vec2();
    shapes.push(if alpha >= 0.999 {
        egui::Shape::galley(at, galley, ink())
    } else {
        egui::Shape::Text(
            egui::epaint::TextShape::new(at, galley, ink()).with_opacity_factor(alpha),
        )
    });
}

/// A region name: one line, with letter spacing.
fn region_galley(
    ui: &egui::Ui,
    text: &str,
    size: f32,
    family: egui::FontFamily,
    colour: Color32,
    spacing: f32,
) -> Arc<egui::Galley> {
    let mut job = LayoutJob::default();
    job.append(
        text,
        0.0,
        TextFormat {
            font_id: egui::FontId::new(size, family),
            color: colour,
            extra_letter_spacing: spacing,
            ..Default::default()
        },
    );
    ui.fonts(|f| f.layout_job(job))
}

/// The italic face when this context has one, else the interface face.
fn italic_family(ui: &egui::Ui) -> egui::FontFamily {
    let name = super::super::fonts::ITALIC;
    let found = ui.fonts(|f| {
        f.families()
            .iter()
            .any(|fam| matches!(fam, egui::FontFamily::Name(n) if &**n == name))
    });
    if found {
        egui::FontFamily::Name(name.into())
    } else {
        egui::FontFamily::Proportional
    }
}

/// A faint name over the graph: a thin halo in the paper colour and the
/// text, both at `alpha` (truly see-through, so a fading name never cuts
/// a pale hole into the links).
fn faint(shapes: &mut Vec<egui::Shape>, at: Pos2, galley: Arc<egui::Galley>, alpha: f32) {
    let paper = canvas();
    for (dx, dy) in [(-0.8, -0.8), (0.8, -0.8), (-0.8, 0.8), (0.8, 0.8)] {
        shapes.push(egui::Shape::Text(
            egui::epaint::TextShape::new(at + Vec2::new(dx, dy), galley.clone(), paper)
                .with_override_text_color(paper)
                .with_opacity_factor(alpha * 0.85),
        ));
    }
    shapes.push(egui::Shape::Text(
        egui::epaint::TextShape::new(at, galley, ink()).with_opacity_factor(alpha),
    ));
}

/// Text with a thin halo in the paper colour (for region and bubble names).
fn halo(shapes: &mut Vec<egui::Shape>, at: Pos2, galley: Arc<egui::Galley>, width: f32) {
    let paper = canvas();
    for (dx, dy) in [
        (-width, -width),
        (width, -width),
        (-width, width),
        (width, width),
    ] {
        shapes.push(egui::Shape::Text(
            egui::epaint::TextShape::new(at + Vec2::new(dx, dy), galley.clone(), paper)
                .with_override_text_color(paper),
        ));
    }
    shapes.push(egui::Shape::galley(at, galley, ink()));
}

/// One line of text in the interface face (or bold), cut at `width`.
fn line_galley(
    ui: &egui::Ui,
    text: &str,
    size: f32,
    bold: Option<&egui::FontFamily>,
    color: Color32,
    width: f32,
) -> Arc<egui::Galley> {
    let mut job = LayoutJob::simple_singleline(
        text.to_owned(),
        egui::FontId::new(
            size,
            bold.cloned().unwrap_or(egui::FontFamily::Proportional),
        ),
        color,
    );
    job.wrap.max_width = width;
    job.wrap.max_rows = 1;
    job.wrap.break_anywhere = true;
    ui.fonts(|f| f.layout_job(job))
}

/// Ordinary label ink: between the ink and the muted tone.
fn label_ink() -> Color32 {
    mix(ink(), muted(), 0.35)
}

/// Rising from 0 at `a` to 1 at `b` (falling when `a` > `b`).
fn ramp(x: f32, a: f32, b: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// One planned label.
struct Item {
    node: usize,
    must: bool,
    alpha: f32,
    size: f32,
    bold: bool,
    colour: Color32,
    second: bool,
    prefer: Option<gl::Side>,
    rings: u8,
    width: f32,
    lines: usize,
}

impl GraphCanvas {
    /// The label text source of a node: a property, else its title; and
    /// its first alias.
    fn label_source(&mut self, s: &Snapshot, i: usize) -> (Arc<str>, bool, Option<Arc<str>>) {
        let key = self.data_key();
        self.label_memory.reset(key, self.data.nodes.len());
        if let Some(Some(found)) = self.label_memory.sources.get(i) {
            return found.clone();
        }
        let node = &self.data.nodes[i];
        let text = node
            .note
            .and_then(|k| s.notes.get(k))
            .map(|n| n.text.as_str());
        let explicit = text.and_then(explicit_label);
        let alias = text
            .filter(|_| explicit.is_none())
            .and_then(|t| crate::link_format::aliases(t).into_iter().next())
            .map(Arc::from);
        let found = match explicit {
            Some(e) => (Arc::from(e.as_str()), true, None),
            None => (Arc::from(node.title.as_str()), false, alias),
        };
        if let Some(slot) = self.label_memory.sources.get_mut(i) {
            *slot = Some(found.clone());
        }
        found
    }
    /// A node's label text fitted to `width` and `lines` (cached).
    #[allow(clippy::too_many_arguments)]
    fn fitted(
        &mut self,
        ui: &egui::Ui,
        s: &Snapshot,
        i: usize,
        width: f32,
        lines: usize,
        shared: gl::Shared,
        size: f32,
        bold: bool,
    ) -> Arc<str> {
        let key = (
            i as u32,
            size.to_bits(),
            width.to_bits(),
            lines as u8,
            shared,
            bold,
        );
        let data = self.data_key();
        self.label_memory.reset(data, self.data.nodes.len());
        if let Some(t) = self.label_memory.fitted.get(&key) {
            return t.clone();
        }
        let (base, explicit, alias) = self.label_source(s, i);
        let font = egui::FontId::new(size, face(bold, &self.label_memory.bold));
        let text = ui.fonts(|f| {
            let w = |t: &str| t.chars().map(|c| f.glyph_width(&font, c)).sum::<f32>();
            let first = gl::fit(&base, width, lines, shared, &w);
            // A cut title: a shorter first alias that fits whole stands in.
            if first.cut && !explicit {
                if let Some(a) = alias
                    .as_deref()
                    .filter(|a| a.chars().count() < base.chars().count())
                {
                    let whole = gl::fit(a, width, lines, gl::Shared::default(), &w);
                    if !whole.cut {
                        return whole.text;
                    }
                }
            }
            first.text
        });
        if self.label_memory.fitted.len() > FITTED_LIMIT {
            self.label_memory.fitted.clear();
        }
        let text: Arc<str> = text.into();
        self.label_memory.fitted.insert(key, text.clone());
        text
    }

    /// Label text size at the current zoom (quantised, so text caches stay
    /// small), before importance.
    pub(super) fn label_size_now(&self) -> f32 {
        let size = (12.0 * self.zoom.max(0.01).powf(0.22)).clamp(11.5, 14.0) * self.label_size;
        (size * 4.0).round() / 4.0
    }

    /// The labels, as shapes, and where they went (see the module notes).
    #[allow(clippy::too_many_arguments)]
    pub(super) fn labels_pass(
        &mut self,
        ui: &egui::Ui,
        s: &Snapshot,
        o: &Overview,
        rect: Rect,
        screen: &[Pos2],
        radii: &[f32],
        hidden: &[bool],
        overlays: &[Rect],
        st: LabelState,
    ) -> Vec<egui::Shape> {
        let mut shapes = Vec::new();
        let n = screen.len();
        let key = self.data_key();
        self.label_memory.reset(key, n);
        let now = self.nav.now;
        let dt = self
            .label_memory
            .last
            .map_or(0.0, |t| (now - t).clamp(0.0, 0.25) as f32);
        self.label_memory.last = Some(now);
        let instant = self.label_memory.fresh || super::super::media::reduced_motion(ui.ctx());
        let step = if instant { 1.0 } else { dt / FADE_SECONDS };
        let bounds = rect.shrink(4.0);
        let previous = std::mem::take(&mut self.label_memory.previous);
        let mut placer = gl::Placer::new(bounds, &previous);
        let bold = bold_family(ui);
        self.label_memory.bold = bold.clone();
        for r in overlays.iter().filter(|r| r.is_positive()) {
            placer.obstacle(r.expand(2.0), Kind::Overlay);
        }
        // Marks a label may not cover (faint ones excepted).
        let visible: Vec<usize> = (0..n)
            .filter(|&j| !hidden[j] && rect.contains(screen[j]))
            .collect();
        #[cfg(test)]
        {
            self.label_memory.marks.clear();
            self.label_memory.highlight = st.highlight;
        }
        for &j in &visible {
            if !st.dim.get(j).copied().unwrap_or(false) {
                let mark = Rect::from_center_size(screen[j], Vec2::splat(radii[j] * 2.0 + 3.0));
                placer.obstacle(mark, Kind::Mark(j as u32));
                #[cfg(test)]
                self.label_memory.marks.push((j as u32, mark));
            }
        }
        // Bubbles: their name and count, always.
        for b in st.bubbles.iter().filter(|b| b.collapsed) {
            let name = &o.clusters.names[b.cluster as usize];
            let dim = if st.lit.is_some() && !st.gentle && !b.lit {
                0.5
            } else {
                1.0
            };
            // Inside a bubble big enough for its whole name, else under it.
            let whole = line_galley(ui, name, 13.5, Some(&bold), tint(ink(), dim), 260.0);
            let inside = b.radius >= 34.0 && whole.size().x <= b.radius * 1.75;
            let width = if inside { b.radius * 1.75 } else { 260.0 };
            let title = whole;
            let count = line_galley(
                ui,
                &nav::notes(b.count),
                11.0,
                None,
                tint(muted(), dim),
                width,
            );
            let top = if inside {
                b.centre.y - (title.size().y + count.size().y) / 2.0
            } else {
                b.centre.y + b.radius + 4.0
            };
            let t_at = egui::pos2(b.centre.x - title.size().x / 2.0, top);
            let c_at = egui::pos2(b.centre.x - count.size().x / 2.0, top + title.size().y);
            placer.obstacle(
                Rect::from_min_size(t_at, title.size())
                    .union(Rect::from_min_size(c_at, count.size()))
                    .expand(2.0),
                Kind::Label(u32::MAX),
            );
            halo(&mut shapes, t_at, title, 0.9);
            halo(&mut shapes, c_at, count, 0.9);
        }
        let mut placed_now: Vec<(u32, Rect, Arc<str>)> = Vec::new();
        let mut slots: HashMap<u32, gl::Slot> = HashMap::new();
        // Region names go under the note labels (above links and marks):
        // placed now, so labels avoid them, and drawn once the labels are
        // placed, where no label took their place.
        let region_at = shapes.len();
        let names = if self.labels != LabelMode::None {
            self.region_names(ui, o, rect, &st, &mut placer)
        } else {
            Vec::new()
        };
        if self.labels == LabelMode::None {
            self.label_memory.placed = placed_now;
            self.label_memory.fades.clear();
            self.label_memory.fresh = false;
            self.label_memory.animating = false;
            return shapes;
        }
        let base = self.label_size_now();
        let usable = |i: usize| !hidden[i] && rect.shrink(6.0).contains(screen[i]);
        let mut done = vec![false; n];
        let mut queue: Vec<Item> = Vec::new();
        let width = (LABEL_WIDTH * self.label_size).round();
        let plain = |node: usize, colour: Color32| Item {
            node,
            must: false,
            alpha: 1.0,
            size: base,
            bold: false,
            colour,
            second: false,
            prefer: None,
            rings: 1,
            width,
            lines: 2,
        };
        let important = |i: usize| o.place.get(i).is_some_and(|p| *p < 8) && n > 60;
        let arranged = |i: usize| st.arcs.and_then(|a| a.right.get(&i).copied());
        let lit_count = st.lit.map_or(0, |l| l.iter().filter(|d| **d == 1).count());
        // 1. Must show: the locked note, the hovered note, the keyboard's
        // note and find's choice.
        for (k, i) in [st.centre, st.highlight, st.active, st.cursor, st.pick]
            .into_iter()
            .enumerate()
        {
            let Some(i) = i else { continue };
            if i >= n || done[i] || !usable(i) {
                continue;
            }
            if st.matched.is_some_and(|m| !m[i]) && k != 4 {
                continue;
            }
            done[i] = true;
            let centre = k == 0;
            let side = arranged(i).map(|r| if r { gl::Side::Right } else { gl::Side::Left });
            let (size, w, lines) = match (centre, st.arcs) {
                (false, Some(a)) if side.is_some() => (a.font + 0.5, a.width, 1),
                (true, _) => (base + 2.5, (width * 1.3).round(), 2),
                _ => (base + 1.0, width, 2),
            };
            queue.push(Item {
                must: true,
                size,
                bold: true,
                colour: ink(),
                second: centre && st.lit.is_some() && !st.gentle,
                prefer: if centre {
                    st.arcs.map(|_| gl::Side::Below)
                } else {
                    side.or_else(|| st.outward.map(|c| gl::Side::outward(screen[i], c)))
                },
                rings: 5,
                width: w,
                lines,
                ..plain(i, ink())
            });
        }
        // 2. Notes labelled always, and a path's notes.
        for &i in st.always {
            if i < n && !done[i] && usable(i) {
                done[i] = true;
                queue.push(Item {
                    rings: 3,
                    colour: ink(),
                    ..plain(i, ink())
                });
            }
        }
        // 3. What find finds (the most important 40).
        if let Some(m) = st.matched {
            for i in o.order.iter().copied().filter(|&i| m[i]).take(40) {
                if !done[i] && usable(i) {
                    done[i] = true;
                    queue.push(Item {
                        rings: 2,
                        bold: important(i),
                        size: if important(i) { base + 1.0 } else { base },
                        ..plain(i, ink())
                    });
                }
            }
        }
        // 4. The lit neighbourhood, nearer hops first, then the hovered
        // note's neighbours.
        let mut near: Vec<usize> = Vec::new();
        if let Some(lit) = st.lit {
            near = (0..n).filter(|&i| lit[i] != u8::MAX).collect();
            near.sort_by_key(|&i| (lit[i], o.place.get(i).copied().unwrap_or(u32::MAX)));
        }
        let hovering = st.highlight.is_some();
        if let (true, Some(neighbors)) = (hovering, st.neighbors) {
            // While locked, only those the lock lights (the rest stay quiet).
            let lit_only = st.lit.filter(|_| !st.gentle);
            let mut around: Vec<usize> = (0..n)
                .filter(|&i| neighbors[i] && lit_only.is_none_or(|l| l[i] != u8::MAX))
                .collect();
            around.sort_by_key(|&i| o.place.get(i).copied().unwrap_or(u32::MAX));
            near.extend(around);
        }
        for i in near {
            if done[i] || !usable(i) || queue.len() >= MAX_NEIGHBOURHOOD_LABELS {
                continue;
            }
            if st.matched.is_some_and(|m| !m[i]) {
                continue;
            }
            let outer = st.lit.is_some_and(|l| l[i] == 2);
            // Arranged around a hub, two hops stay quiet, and so do the
            // neighbours that had no row (listed in the panel).
            if st.arcs.is_some_and(|a| outer || !a.right.contains_key(&i)) {
                continue;
            }
            done[i] = true;
            let side = arranged(i).map(|r| if r { gl::Side::Right } else { gl::Side::Left });
            let mut item = Item {
                alpha: if outer { 0.85 } else { 1.0 },
                rings: 3,
                bold: important(i) && side.is_none(),
                size: if important(i) && side.is_none() {
                    base + 1.0
                } else {
                    base
                },
                second: !st.gentle
                    && st.lit.is_some_and(|l| l[i] == 1)
                    && st.arcs.is_none()
                    && lit_count < HUB_NEIGHBOURS,
                prefer: side.or_else(|| st.outward.map(|c| gl::Side::outward(screen[i], c))),
                ..plain(i, ink())
            };
            if let (Some(a), Some(_)) = (st.arcs, side) {
                item.size = a.font;
                item.width = a.width;
                item.lines = 1;
                item.rings = 1;
            }
            queue.push(item);
        }
        // Arranged notes keep their column's side and text, whichever tier
        // labels them.
        if let Some(a) = st.arcs {
            for item in &mut queue {
                if let Some(right) = a.right.get(&item.node) {
                    item.prefer = Some(if *right {
                        gl::Side::Right
                    } else {
                        gl::Side::Left
                    });
                    item.width = a.width;
                    item.lines = 1;
                    if !item.must {
                        item.size = a.font;
                        item.bold = false;
                        item.rings = 1;
                    }
                }
            }
        }
        let ranked_from = queue.len();
        // 5. The rest, most important first: all of them (Labels: All), or
        // with Auto a budget that grows with zoom and the density choice.
        let all = self.labels == LabelMode::All;
        let ratio = self.zoom / self.nav.fit_zoom.max(1e-3);
        let density = 3.0f32.powf((self.label_density - 0.5) * 2.0);
        let budget = if all || n <= 60 {
            n
        } else {
            ((OVERVIEW_LABELS * ratio * ratio * density) as usize)
                .clamp((OVERVIEW_LABELS * density.min(1.0)) as usize, n)
        };
        let limit = if all {
            MAX_NEIGHBOURHOOD_LABELS
        } else {
            MAX_RANKED_LABELS
        };
        let locked = st.lit.is_some() && !st.gentle;
        if !locked {
            let mut considered = 0;
            for (k, i) in o.order.iter().copied().enumerate() {
                if queue.len() - ranked_from >= limit || considered >= budget {
                    break;
                }
                if done[i] || !usable(i) {
                    continue;
                }
                considered += 1;
                done[i] = true;
                if st.matched.is_some_and(|m| !m[i]) {
                    continue;
                }
                let mut alpha = 1.0;
                if st.neighbors.is_some() {
                    alpha *= 1.0 - st.fade;
                }
                if st.gentle && st.lit.is_some_and(|l| l[i] == u8::MAX) {
                    alpha *= 0.6;
                }
                if alpha < 0.04 {
                    continue;
                }
                let hub = important(i);
                queue.push(Item {
                    alpha,
                    bold: hub,
                    size: if hub { base + 1.0 } else { base },
                    rings: if all { 2 } else { 1 },
                    ..plain(i, if hub || k < 40 { ink() } else { label_ink() })
                });
            }
        }
        // Shared heads and tails among what is about to be labelled.
        let titles: Vec<Arc<str>> = queue
            .iter()
            .map(|it| self.label_source(s, it.node).0)
            .collect();
        let mut parts = gl::Parts::default();
        for t in &titles {
            parts.add(t);
        }
        let shared: Vec<gl::Shared> = titles.iter().map(|t| parts.of(t)).collect();
        // The arrangement's folder headings come right after the must-show
        // labels.
        let musts = queue.iter().take_while(|it| it.must).count();
        let tags = st
            .centre
            .and_then(|c| self.data.nodes[c].note)
            .map(|_| self.extras.note_tags(s));
        let mut seen: HashSet<u32> = HashSet::new();
        for (k, item) in queue.iter().enumerate() {
            if k == musts {
                if let Some(a) = st.arcs {
                    self.headings(
                        ui,
                        a,
                        rect,
                        &mut placer,
                        &mut shapes,
                        &mut placed_now,
                        &mut seen,
                        step,
                        &bold,
                    );
                }
            }
            let i = item.node;
            let text = self.fitted(
                ui, s, i, item.width, item.lines, shared[k], item.size, item.bold,
            );
            let second = if item.second {
                let node = &self.data.nodes[i];
                let tag = tags
                    .as_ref()
                    .zip(node.note)
                    .and_then(|(t, k)| t.get(k))
                    .and_then(|t| t.first().cloned());
                folder_line(&node.path, &node.title, tag.as_deref())
            } else {
                None
            };
            let colour = tint(item.colour, item.alpha);
            let second_colour = tint(muted(), item.alpha);
            let galley = label_galley(
                ui,
                &text,
                second.as_deref(),
                item.size,
                item.bold.then_some(&bold),
                colour,
                second_colour,
                -1,
            );
            let mut radius = radii[i];
            if [st.active, st.centre].contains(&Some(i)) {
                radius += 4.0;
            }
            let request = gl::Request {
                id: i as u32,
                anchor: screen[i],
                radius,
                size: galley.rect.size() + PAD * 2.0,
                must: item.must,
                prefer: item.prefer,
                rings: item.rings,
            };
            let Some(p) = placer.place(&request) else {
                continue;
            };
            let multi = text.contains('\n') || second.is_some();
            let galley = if multi && p.slot.side.align() != -1 {
                label_galley(
                    ui,
                    &text,
                    second.as_deref(),
                    item.size,
                    item.bold.then_some(&bold),
                    colour,
                    second_colour,
                    p.slot.side.align(),
                )
            } else {
                galley
            };
            let fade = self.label_memory.fades.entry(i as u32).or_insert(Fade {
                alpha: 0.0,
                plate: p.rect,
                galley: galley.clone(),
                leader: p.leader,
            });
            fade.alpha = (fade.alpha + step).min(1.0);
            let alpha = fade.alpha;
            draw_label(&mut shapes, p.rect, galley.clone(), alpha, p.leader);
            *fade = Fade {
                alpha,
                plate: p.rect,
                galley,
                leader: p.leader,
            };
            seen.insert(i as u32);
            slots.insert(i as u32, p.slot);
            placed_now.push((i as u32, p.rect, text.clone()));
        }
        if queue.len() == musts {
            if let Some(a) = st.arcs {
                self.headings(
                    ui,
                    a,
                    rect,
                    &mut placer,
                    &mut shapes,
                    &mut placed_now,
                    &mut seen,
                    step,
                    &bold,
                );
            }
        }
        // Labels that went away fade out where they were, while that spot
        // is still free (in id order, so frames are drawn the same way).
        let mut animating = false;
        let grid = &placer.grid;
        let mut gone: Vec<u32> = Vec::new();
        let mut leaving: Vec<u32> = Vec::new();
        for (id, f) in self.label_memory.fades.iter_mut() {
            if seen.contains(id) {
                animating |= f.alpha < 1.0;
                continue;
            }
            f.alpha -= step;
            let free = f.alpha > 0.0
                && !grid.collides(f.plate, |k| matches!(k, Kind::Label(_) | Kind::Overlay));
            if free {
                leaving.push(*id);
            } else {
                gone.push(*id);
            }
        }
        for id in gone {
            self.label_memory.fades.remove(&id);
        }
        leaving.sort_unstable();
        for id in leaving {
            if let Some(f) = self.label_memory.fades.get(&id) {
                animating = true;
                draw_label(&mut shapes, f.plate, f.galley.clone(), f.alpha, f.leader);
            }
        }
        let mut regions = Vec::new();
        for (r, galley, origin, alpha, text) in names {
            if !placer
                .grid
                .collides(r, |k| matches!(k, Kind::Label(id) if id != u32::MAX))
            {
                faint(&mut regions, origin, galley, alpha);
                placed_now.push((u32::MAX, r, text.into()));
            }
        }
        shapes.splice(region_at..region_at, regions);
        // Each label keeps its spot next frame while it stays free.
        self.label_memory.previous = slots;
        self.label_memory.placed = placed_now;
        self.label_memory.fresh = false;
        self.label_memory.animating = animating;
        if animating {
            ui.ctx().request_repaint();
        }
        shapes
    }

    /// The arrangement's folder headings ("Projects · 14"), facing outward.
    #[allow(clippy::too_many_arguments)]
    fn headings(
        &mut self,
        ui: &egui::Ui,
        a: &ArcView,
        rect: Rect,
        placer: &mut gl::Placer,
        shapes: &mut Vec<egui::Shape>,
        placed: &mut Vec<(u32, Rect, Arc<str>)>,
        seen: &mut HashSet<u32>,
        step: f32,
        bold: &egui::FontFamily,
    ) {
        for (k, (text, colour, world, right)) in a.headings.iter().enumerate() {
            let at = rect.center() + self.pan + *world * self.zoom;
            let galley = label_galley(
                ui,
                text,
                None,
                (a.font - 1.0).max(10.5),
                right.is_some().then_some(bold),
                if right.is_some() {
                    text_tone(*colour)
                } else {
                    muted()
                },
                muted(),
                -1,
            );
            let id = HEADING_ID + k as u32;
            let request = gl::Request {
                id,
                anchor: at,
                radius: 2.0,
                size: galley.rect.size() + PAD * 2.0,
                must: false,
                prefer: Some(match right {
                    Some(true) => gl::Side::Right,
                    Some(false) => gl::Side::Left,
                    None => gl::Side::Below,
                }),
                rings: 0,
            };
            let Some(p) = placer.place(&request) else {
                continue;
            };
            let fade = self.label_memory.fades.entry(id).or_insert(Fade {
                alpha: 0.0,
                plate: p.rect,
                galley: galley.clone(),
                leader: None,
            });
            fade.alpha = (fade.alpha + step).min(1.0);
            let alpha = fade.alpha;
            draw_label(shapes, p.rect, galley.clone(), alpha, None);
            *fade = Fade {
                alpha,
                plate: p.rect,
                galley,
                leader: None,
            };
            seen.insert(id);
            placed.push((id, p.rect, text.as_str().into()));
        }
    }

    /// Folder names over their notes at overview (spaced capitals),
    /// subfolder names at mid zoom (italic), for large graphs outside
    /// cluster view, cross-fading as the graph is zoomed in. Each sits in
    /// its folder's space (its notes' median), clear of the controls and of
    /// each other; note labels avoid them. Returns what to draw: (rect,
    /// text, where, strength, name).
    fn region_names(
        &mut self,
        ui: &egui::Ui,
        o: &Overview,
        rect: Rect,
        st: &LabelState,
        placer: &mut gl::Placer,
    ) -> Vec<(Rect, Arc<egui::Galley>, Pos2, f32, String)> {
        let mut out = Vec::new();
        let n = st.positions.len();
        if st.clustering || n <= 60 || o.clusters.len() < 2 || st.arcs.is_some() {
            return out;
        }
        let ratio = self.zoom / self.nav.fit_zoom.max(1e-3);
        let quiet = if st.lit.is_some() && !st.gentle {
            0.35
        } else if st.matched.is_some() {
            0.5
        } else {
            1.0
        };
        let top_alpha = (1.0 - ramp(ratio, 1.5, 2.0)) * quiet;
        let sub_alpha = ramp(ratio, 1.55, 2.05) * (1.0 - ramp(ratio, 3.8, 5.0)) * quiet;
        if top_alpha < 0.05 && sub_alpha < 0.05 {
            return out;
        }
        let regions = self.regions(o, st);
        let italic = italic_family(ui);
        let inside = rect.shrink(12.0);
        let mut put = |placer: &mut gl::Placer,
                       at: Pos2,
                       galley: Arc<egui::Galley>,
                       alpha: f32,
                       text: &str| {
            let h = galley.size().y + 2.0;
            let spot = [0.0, -h, h, -2.0 * h, 2.0 * h].into_iter().find_map(|dy| {
                let origin = at - galley.size() / 2.0 + Vec2::new(0.0, dy);
                let r = Rect::from_min_size(origin, galley.size()).expand(2.0);
                (inside.contains_rect(r)
                    && !placer.grid.collides(r, |k| {
                        matches!(k, Kind::Overlay | Kind::Soft | Kind::Label(_))
                    }))
                .then_some((origin, r))
            });
            if let Some((origin, r)) = spot {
                placer.obstacle(r, Kind::Soft);
                out.push((r, galley, origin, alpha, text.to_owned()));
            }
        };
        let to_screen = |w: Vec2| rect.center() + self.pan + w * self.zoom;
        if top_alpha >= 0.05 {
            let size =
                (rect.width().min(rect.height() * 1.4) / 52.0).clamp(12.0, 19.0) * self.label_size;
            let mut order: Vec<usize> = (0..o.clusters.len())
                .filter(|&c| regions.top.get(c).copied().flatten().is_some())
                .collect();
            order.sort_by_key(|&c| std::cmp::Reverse(o.clusters.sizes[c]));
            for c in order {
                let Some((w, spread)) = regions.top[c] else {
                    continue;
                };
                let name = &o.clusters.names[c];
                let colour = tint(text_tone(slot_color(o.cluster_slots[c])), 0.66);
                let galley = region_galley(
                    ui,
                    &name.to_uppercase(),
                    size,
                    egui::FontFamily::Proportional,
                    colour,
                    size * 0.14,
                );
                // Only a name that fits its folder's dense part on screen.
                if galley.size().x > spread.x * self.zoom * 2.4 + 24.0 {
                    continue;
                }
                put(placer, to_screen(w), galley, top_alpha, name);
            }
        }
        if sub_alpha >= 0.05 {
            let size = (13.0 * self.label_size * 4.0).round() / 4.0;
            for &k in &regions.sub_order {
                let Some((w, spread)) = regions.sub[k] else {
                    continue;
                };
                let parent = regions.sub_parent[k] as usize;
                let colour = tint(
                    mix(text_tone(slot_color(o.cluster_slots[parent])), muted(), 0.3),
                    0.9,
                );
                let name = &regions.sub_names[k];
                let galley = region_galley(ui, name, size, italic.clone(), colour, 0.2);
                if galley.size().x > spread.x * self.zoom * 2.4 + 24.0 {
                    continue;
                }
                put(placer, to_screen(w), galley, sub_alpha, name);
            }
        }
        out
    }

    /// Folder and subfolder anchors (medians of their notes), cached while
    /// the drawn positions and filters stay.
    fn regions(&mut self, o: &Overview, st: &LabelState) -> Arc<Regions> {
        let key = nav::hash_of((
            self.data_key(),
            st.positions.as_ptr() as usize,
            st.positions.len(),
            st.filtered.iter().filter(|f| **f).count(),
            o.key,
        ));
        if let Some((k, r)) = &self.label_memory.regions {
            if *k == key {
                return r.clone();
            }
        }
        let n = self.data.nodes.len();
        // Subfolders: the second folder level within a top-level folder.
        let mut index: HashMap<(u16, &str), u16> = HashMap::new();
        let mut sub_names = Vec::new();
        let mut sub_parent = Vec::new();
        let mut sub_of = vec![u16::MAX; n];
        for (i, node) in self.data.nodes.iter().enumerate() {
            if node.kind != NodeKind::Note {
                continue;
            }
            let c = o.clusters.of[i];
            let top = o.clusters.names[c as usize].as_str();
            let Some(rest) = node
                .path
                .strip_prefix(top)
                .and_then(|r| r.strip_prefix('/'))
            else {
                continue;
            };
            let Some((sub, _)) = rest.split_once('/') else {
                continue;
            };
            let next = index.len() as u16;
            let k = *index.entry((c, sub)).or_insert_with(|| {
                sub_names.push(sub.to_owned());
                sub_parent.push(c);
                next
            });
            sub_of[i] = k;
        }
        let shown = |i: &usize| !st.filtered.get(*i).copied().unwrap_or(false);
        let top = gl::medians(
            (0..n)
                .filter(shown)
                .map(|i| (o.clusters.of[i] as usize, st.positions[i])),
            o.clusters.len(),
            3,
        );
        let sub = gl::medians(
            (0..n)
                .filter(shown)
                .filter(|&i| sub_of[i] != u16::MAX)
                .map(|i| (sub_of[i] as usize, st.positions[i])),
            sub_names.len(),
            3,
        );
        // Subfolders with an anchor, most notes first: one count each.
        let mut count = vec![0usize; sub_names.len()];
        for &k in &sub_of {
            if let Some(c) = count.get_mut(k as usize) {
                *c += 1;
            }
        }
        let mut sub_order: Vec<usize> = (0..sub_names.len())
            .filter(|&k| sub.get(k).copied().flatten().is_some())
            .collect();
        sub_order.sort_by_key(|&k| (std::cmp::Reverse(count[k]), k));
        let r = Arc::new(Regions {
            sub_names,
            sub_parent,
            sub_order,
            top,
            sub,
        });
        self.label_memory.regions = Some((key, r.clone()));
        r
    }

    // ------------------------------------------------------- arrangement

    /// Arrange a locked hub's neighbours in folder arcs around it and glide
    /// the camera to frame them. False when it has too few neighbours.
    pub(super) fn arrange_hub(
        &mut self,
        ui: &egui::Ui,
        s: &Snapshot,
        o: &Overview,
        real: &[Vec2],
        explicit: bool,
    ) -> bool {
        let Some(centre) = self
            .nav
            .focus
            .as_ref()
            .and_then(|f| self.index_of(&f.centre))
        else {
            return false;
        };
        let Some(lit) = self.lit(o) else {
            return false;
        };
        if real.len() != lit.len() || centre >= real.len() {
            return false;
        }
        let members: Vec<usize> = (0..lit.len()).filter(|&i| lit[i] == 1).collect();
        if members.len() < HUB_NEIGHBOURS {
            return false;
        }
        let room = self.nav.arc_room;
        if room.x < 200.0 || room.y < 120.0 {
            return false;
        }
        let zoom = self.zoom.clamp(0.35, 1.2);
        let hub = graph_layout::mark_radius_scaled(
            self.data.nodes[centre].degree,
            o.size_scale,
            self.size_by_links,
        ) * self.node_scale
            * zoom.sqrt().clamp(0.35, 1.6);
        // Groups: the clusters the neighbours fall in.
        let mut group_of: HashMap<u16, usize> = HashMap::new();
        let mut clusters: Vec<u16> = Vec::new();
        for &i in &members {
            let c = o.clusters.of[i];
            group_of.entry(c).or_insert_with(|| {
                clusters.push(c);
                clusters.len() - 1
            });
        }
        let at = real[centre];
        let base = (12.0 * self.label_size).clamp(10.5, 17.0);
        // The hub's own label sits under it, between the columns: keep its
        // width clear (as it will be drawn: bold, larger, two lines).
        let centre_size = self.label_size_now() + 2.5;
        let centre_text = self.fitted(
            ui,
            s,
            centre,
            (LABEL_WIDTH * self.label_size * 1.3).round(),
            2,
            gl::Shared::default(),
            centre_size,
            true,
        );
        let bold = face(true, &self.label_memory.bold);
        let centre_width = ui.fonts(|f| {
            let id = egui::FontId::new(centre_size, bold.clone());
            centre_text
                .lines()
                .map(|l| l.chars().map(|c| f.glyph_width(&id, c)).sum::<f32>())
                .fold(0.0f32, f32::max)
        }) + PAD.x * 2.0
            + 16.0;
        let x0 = hub + 26.0;
        let a_min = (centre_width / 2.0 + 14.0 - x0).max(36.0);
        let width = (room.x / 2.0 - x0 - a_min - 18.0).clamp(110.0, 300.0 * self.label_size);
        let titles: Vec<Arc<str>> = members.iter().map(|&i| self.label_source(s, i).0).collect();
        let mut parts = gl::Parts::default();
        for t in &titles {
            parts.add(t);
        }
        let shared: Vec<gl::Shared> = titles.iter().map(|t| parts.of(t)).collect();
        let mut font = base;
        let (arcs, font) = loop {
            let row_text = ui.fonts(|f| f.row_height(&egui::FontId::proportional(font)));
            let row = (row_text + PAD.y * 2.0 + 2.0).ceil();
            let heading = (row - 1.0).max(12.0);
            let mut list = Vec::with_capacity(members.len());
            for (k, &i) in members.iter().enumerate() {
                let text = self.fitted(ui, s, i, width, 1, shared[k], font, false);
                let w = ui.fonts(|f| {
                    let id = egui::FontId::proportional(font);
                    text.chars().map(|c| f.glyph_width(&id, c)).sum::<f32>()
                }) + PAD.x * 2.0
                    + 2.0;
                let d = real[i] - at;
                list.push(gl::Member {
                    node: i,
                    group: group_of[&o.clusters.of[i]],
                    angle: d.x.atan2(-d.y).rem_euclid(std::f32::consts::TAU),
                    width: w,
                    key: text.to_lowercase(),
                    rank: o.place.get(i).copied().unwrap_or(u32::MAX),
                });
            }
            let heading_width = 140.0 * self.label_size;
            let arcs = gl::arcs(
                &list,
                clusters.len(),
                gl::ArcRoom {
                    size: room,
                    row,
                    heading,
                    hub,
                    heading_width,
                    centre: centre_width,
                },
            );
            if arcs.overflow.is_empty() || font <= 11.0 {
                break (arcs, font);
            }
            font -= 0.5;
        };
        // Back to the world at the zoom it is framed at.
        let mut to: Vec<Option<Vec2>> = vec![None; real.len()];
        to[centre] = Some(at);
        let mut right = HashMap::new();
        let mut headings = Vec::new();
        let mut runs: Vec<(Vec<usize>, Color32, bool)> = Vec::new();
        for r in &arcs.rows {
            let world = at + r.at / zoom;
            let c = clusters[r.group];
            let colour = slot_color(o.cluster_slots[c as usize]);
            match r.node {
                Some(i) => {
                    to[i] = Some(world);
                    right.insert(i, r.right);
                    match runs.last_mut() {
                        Some((list, _, side)) if *side == r.right && runs_group(o, list, c) => {
                            list.push(i)
                        }
                        _ => runs.push((vec![i], colour, r.right)),
                    }
                }
                None => {
                    let count = members.iter().filter(|&&i| o.clusters.of[i] == c).count();
                    headings.push((
                        format!("{} · {count}", o.clusters.names[c as usize]),
                        colour,
                        world,
                        Some(r.right),
                    ));
                }
            }
        }
        for (i, off) in &arcs.overflow {
            to[*i] = Some(at + *off / zoom);
        }
        if !arcs.overflow.is_empty() {
            headings.push((
                format!("+{} more in the list", arcs.overflow.len()),
                muted(),
                at + Vec2::new(0.0, arcs.block_bottom + 2.0) / zoom,
                None,
            ));
        }
        let row = ui.fonts(|f| f.row_height(&egui::FontId::proportional(font)));
        let view = ArcView {
            right,
            headings,
            runs,
            width,
            font,
            radius: ((row + PAD.y * 2.0 + 2.0) / 2.0 - 1.5).max(3.0),
            block: arcs.overflow.iter().map(|(i, _)| *i).collect(),
            room,
            zoom,
        };
        let from: Vec<Vec2> = self
            .nav
            .world
            .as_ref()
            .filter(|w| w.len() == real.len())
            .map_or_else(|| real.to_vec(), |w| w.to_vec());
        self.nav.closer = Some(Closer {
            from: Arc::new(from),
            to: Arc::new(to),
            start: self.nav.now,
            leaving: false,
            settled: None,
            arcs: Some(Arc::new(view)),
            explicit,
        });
        let centre_world = at + arcs.bounds.center().to_vec2() / zoom;
        self.remember_camera();
        self.nav.goal = Some(Goal::Point(centre_world, zoom));
        self.auto_fit = false;
        true
    }

    /// Before a lock moves the camera: where it was, to go back on unlock
    /// (unless the camera is moved meanwhile).
    pub(super) fn remember_camera(&mut self) {
        if self.nav.camera_before.is_none() {
            self.nav.camera_before = Some((self.pan, self.zoom));
            self.nav.camera_touched = false;
        }
    }

    /// A lock moved (or began): arrange a hub's neighbours, else glide to
    /// frame the neighbourhood when it is not comfortably in view.
    pub(super) fn lock_changed(
        &mut self,
        ui: &egui::Ui,
        s: &Snapshot,
        o: &Overview,
        real: &[Vec2],
    ) {
        let centre = self.nav.focus.as_ref().map(|f| f.centre.clone());
        if self.nav.handled_lock == centre && !self.nav.rearrange {
            return;
        }
        if self.nav.defer_until > self.nav.now {
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_secs_f64(
                    self.nav.defer_until - self.nav.now,
                ));
            return;
        }
        self.nav.handled_lock = centre.clone();
        let rearrange = std::mem::take(&mut self.nav.rearrange);
        // Find frames its own choice (once).
        let skip = std::mem::take(&mut self.nav.skip_frame);
        if centre.is_none() {
            return;
        }
        let explicit = self
            .nav
            .closer
            .as_ref()
            .is_some_and(|c| !c.leaving && c.explicit);
        if explicit && !rearrange {
            // Looking closer follows the lock to its new note.
            self.look_closer(ui, s, o, real);
            return;
        }
        if self.arrange_hub(ui, s, o, real, explicit) {
            return;
        }
        if explicit {
            self.look_closer(ui, s, o, real);
            return;
        }
        // A smaller neighbourhood: the hub arrangement (if any) lets go.
        self.leave_closer();
        if skip {
            return;
        }
        self.frame_lock(o);
    }

    /// Glide to frame the lit neighbourhood, with room for its labels,
    /// unless it already sits comfortably in view.
    pub(super) fn frame_lock(&mut self, o: &Overview) {
        let Some(lit) = self.lit(o) else {
            return;
        };
        let Some(world) = self.nav.world.clone() else {
            return;
        };
        let members: Vec<usize> = (0..lit.len().min(world.len()))
            .filter(|&i| lit[i] != u8::MAX)
            .collect();
        if members.is_empty() {
            return;
        }
        let canvas = self.nav.canvas.0;
        let view = self.nav.view.0;
        if !canvas.is_positive() || !view.is_positive() {
            return;
        }
        let at = |i: usize| canvas.center() + self.pan + world[i] * self.zoom;
        let safe = Rect::from_min_max(
            egui::pos2(view.left() + 70.0, view.top() + FIT_ABOVE + 30.0),
            egui::pos2(view.right() - 70.0, view.bottom() - FIT_BELOW - 10.0),
        );
        let (min, max) = members.iter().fold(
            (
                Pos2::new(f32::INFINITY, f32::INFINITY),
                Pos2::new(f32::NEG_INFINITY, f32::NEG_INFINITY),
            ),
            |(a, b), &i| (a.min(at(i)), b.max(at(i))),
        );
        let inside = safe.is_positive() && safe.contains(min) && safe.contains(max);
        let room = self.nav.room;
        // Tiny on screen at a small zoom (a large notebook at fit): closer.
        let roomy = (max.x - min.x) >= room.x * 0.3 || (max.y - min.y) >= room.y * 0.3;
        if inside && (roomy || members.len() < 3 || self.zoom >= 0.9) {
            return;
        }
        self.remember_camera();
        self.nav.goal = Some(Goal::Nodes(members));
        self.auto_fit = false;
    }

    /// The arrangement shown now (not leaving).
    pub(super) fn arcs_view(&self) -> Option<Arc<ArcView>> {
        self.nav
            .closer
            .as_ref()
            .filter(|c| !c.leaving)
            .and_then(|c| c.arcs.clone())
    }

    // -------------------------------------------------- neighbour list

    /// The locked note's direct neighbours and which way each links,
    /// computed once per lock.
    pub(super) fn neighbours(&mut self) -> Option<Arc<Neighbours>> {
        let centre = self
            .nav
            .focus
            .as_ref()
            .and_then(|f| self.index_of(&f.centre))?;
        let key = (self.data_key(), centre);
        if let Some(nb) = self.nav.neighbours.as_ref().filter(|nb| nb.key == key) {
            return Some(nb.clone());
        }
        let mut dirs: HashMap<usize, u8> = HashMap::new();
        for &(a, b) in &self.data.edges {
            if a == centre && b != centre {
                *dirs.entry(b).or_default() |= OUTGOING;
            } else if b == centre && a != centre {
                *dirs.entry(a).or_default() |= INCOMING;
            }
        }
        let by_title = |list: &mut Vec<usize>| {
            list.sort_by(|a, b| {
                self.data.nodes[*a]
                    .title
                    .to_lowercase()
                    .cmp(&self.data.nodes[*b].title.to_lowercase())
                    .then(a.cmp(b))
            })
        };
        let mut incoming: Vec<usize> = dirs
            .iter()
            .filter(|(_, d)| **d & INCOMING != 0)
            .map(|(i, _)| *i)
            .collect();
        let mut outgoing: Vec<usize> = dirs
            .iter()
            .filter(|(_, d)| **d & OUTGOING != 0)
            .map(|(i, _)| *i)
            .collect();
        by_title(&mut incoming);
        by_title(&mut outgoing);
        let nb = Arc::new(Neighbours {
            key,
            centre,
            dirs,
            incoming,
            outgoing,
        });
        self.nav.neighbours = Some(nb.clone());
        Some(nb)
    }

    /// The neighbour list, in the legend's place while a note is locked.
    /// Returns the space it takes and what happened in it.
    pub(super) fn neighbour_list(
        &mut self,
        ui: &mut egui::Ui,
        o: &Overview,
        at: Pos2,
        max: Vec2,
    ) -> (Rect, ListOutcome) {
        let mut out = ListOutcome::default();
        let Some(nb) = self.neighbours() else {
            return (Rect::NOTHING, out);
        };
        if max.x < 160.0 || max.y < 60.0 {
            return (Rect::NOTHING, out);
        }
        let open = self
            .nav
            .list_open
            .unwrap_or(max.x >= 230.0 && max.y >= 300.0 && self.nav.canvas.0.width() >= 900.0);
        let rows = self.list_rows(o, &nb);
        let total = nb.dirs.len();
        let centre = nb.centre;
        let highlight = self.nav.graph_hover;
        let width = max.x.min(248.0);
        let mut toggle = false;
        let rect = ui
            .scope_builder(
                egui::UiBuilder::new()
                    .id_salt("graph_neighbour_list")
                    .max_rect(Rect::from_min_size(at, Vec2::new(width, max.y))),
                |ui| {
                    egui::Frame::NONE
                        .fill(super::super::theme::surface())
                        .stroke(egui::Stroke::new(1.0, rule()))
                        .corner_radius(8)
                        .inner_margin(egui::Margin::symmetric(8, 6))
                        .show(ui, |ui| {
                            ui.set_width(width - 16.0);
                            ui.spacing_mut().item_spacing.y = 0.0;
                            let heading = ui.add(
                                egui::Label::new(
                                    RichText::new(format!(
                                        "Linked notes · {total}   {}",
                                        if open { "Hide" } else { "Show" }
                                    ))
                                    .size(11.5)
                                    .color(muted()),
                                )
                                .sense(egui::Sense::click()),
                            );
                            let name = format!(
                                "{} the list of linked notes",
                                if open { "Hide" } else { "Show" }
                            );
                            heading.widget_info(|| {
                                egui::WidgetInfo::labeled(egui::WidgetType::Button, true, &name)
                            });
                            if heading.clicked() {
                                toggle = true;
                            }
                            if !open {
                                return;
                            }
                            // The locked note: its name, where it lives, how it
                            // links, and Open.
                            let node = &self.data.nodes[centre];
                            ui.add_space(4.0);
                            ui.add(
                                egui::Label::new(
                                    RichText::new(&node.title).size(13.5).strong().color(ink()),
                                )
                                .truncate(),
                            );
                            ui.add_space(1.0);
                            let place = folder_line(&node.path, &node.title, None)
                                .unwrap_or_else(|| "Top level".into());
                            ui.add(
                                egui::Label::new(
                                    RichText::new(format!(
                                        "{place} · {} in, {} out",
                                        nb.incoming.len(),
                                        nb.outgoing.len()
                                    ))
                                    .size(11.5)
                                    .color(muted()),
                                )
                                .truncate(),
                            );
                            ui.add_space(4.0);
                            if matches!(node.kind, NodeKind::Note | NodeKind::File)
                                && ui
                                    .add(chrome::Action::new("Open note").small())
                                    .on_hover_text("Open it (also Enter, or ⌘-click the note)")
                                    .clicked()
                            {
                                out.open = true;
                            }
                            ui.add_space(4.0);
                            let height = (max.y - 132.0).max(60.0);
                            egui::ScrollArea::vertical()
                                .id_salt("graph_neighbour_rows")
                                .max_height(height)
                                .auto_shrink([false, true])
                                .show_rows(ui, LIST_ROW, rows.len(), |ui, range| {
                                    for row in &rows[range] {
                                        list_row(ui, self, o, row, highlight, &mut out);
                                    }
                                });
                        })
                        .response
                        .rect
                },
            )
            .inner;
        if toggle {
            self.nav.list_open = Some(!open);
        }
        (rect, out)
    }

    /// The list's rows: incoming then outgoing, each by folder (largest
    /// first) and title.
    fn list_rows(&mut self, o: &Overview, nb: &Neighbours) -> Arc<Vec<ListRow>> {
        let key = (nb.key, o.key);
        if let Some((k, rows)) = &self.nav.list_rows {
            if *k == key {
                return rows.clone();
            }
        }
        let mut rows = Vec::new();
        for (incoming, list) in [(true, &nb.incoming), (false, &nb.outgoing)] {
            if list.is_empty() {
                continue;
            }
            rows.push(ListRow::Section(incoming, list.len()));
            let mut groups: Vec<(u16, Vec<usize>)> = Vec::new();
            for &i in list {
                let c = o.clusters.of[i];
                match groups.iter_mut().find(|g| g.0 == c) {
                    Some(g) => g.1.push(i),
                    None => groups.push((c, vec![i])),
                }
            }
            groups.sort_by(|a, b| b.1.len().cmp(&a.1.len()).then(a.0.cmp(&b.0)));
            for (c, members) in groups {
                rows.push(ListRow::Group(c, members.len()));
                for i in members {
                    rows.push(ListRow::Note(i, incoming));
                }
            }
        }
        let rows = Arc::new(rows);
        self.nav.list_rows = Some((key, rows.clone()));
        rows
    }
}

impl GraphCanvas {
    /// The sentence a link comes from: (from → to, the sentence), cached
    /// for the link under the pointer.
    pub(super) fn link_text(
        &mut self,
        s: &Snapshot,
        a: usize,
        b: usize,
    ) -> Option<Arc<(String, String)>> {
        let key = (self.data_key(), a, b);
        if let Some((k, text)) = &self.nav.link_text {
            if *k == key {
                return text.clone();
            }
        }
        let (from, to) = (self.data.nodes.get(a)?, self.data.nodes.get(b)?);
        let found = s
            .connections
            .iter()
            .find(|c| c.source_id == from.id && c.target_id.as_deref() == Some(to.id.as_str()))
            .and_then(|c| {
                let note = from.note.and_then(|k| s.notes.get(k))?;
                let sentence = gl::link_sentence(&note.text, c.byte_start, c.byte_end, 140);
                (!sentence.is_empty())
                    .then(|| Arc::new((format!("{} → {}", from.title, to.title), sentence)))
            });
        self.nav.link_text = Some((key, found.clone()));
        found
    }

    /// The card for the link under the pointer: which notes, and the
    /// sentence the link sits in.
    pub(super) fn link_card(
        &mut self,
        ui: &egui::Ui,
        s: &Snapshot,
        rect: Rect,
        pointer: Pos2,
        link: (usize, usize),
        shapes: &mut Vec<egui::Shape>,
    ) {
        let Some(text) = self.link_text(s, link.0, link.1) else {
            return;
        };
        let width = (rect.width() * 0.45).clamp(180.0, 340.0);
        let wrap = |t: &str, size: f32, colour: Color32, rows: usize| {
            let mut job = LayoutJob::simple(
                t.to_owned(),
                egui::FontId::proportional(size),
                colour,
                width - 20.0,
            );
            job.wrap.max_rows = rows;
            ui.fonts(|f| f.layout_job(job))
        };
        let head = wrap(&text.0, 11.0, muted(), 1);
        let body = wrap(&text.1, 12.5, ink(), 5);
        let size = Vec2::new(
            head.size().x.max(body.size().x) + 20.0,
            head.size().y + body.size().y + 18.0,
        );
        let mut at = pointer + Vec2::new(16.0, 18.0);
        let inside = rect.shrink(8.0);
        if at.x + size.x > inside.right() {
            at.x = pointer.x - 16.0 - size.x;
        }
        if at.y + size.y > inside.bottom() {
            at.y = pointer.y - 18.0 - size.y;
        }
        let card = gl::keep_inside(Rect::from_min_size(at, size), inside);
        shapes.push(egui::Shape::rect_filled(
            card.translate(Vec2::new(0.0, 2.0)),
            8.0,
            super::super::theme::shadow_ink(14),
        ));
        shapes.push(egui::Shape::Rect(egui::epaint::RectShape::new(
            card,
            8.0,
            super::super::theme::surface(),
            egui::Stroke::new(1.0, rule()),
            egui::StrokeKind::Inside,
        )));
        let top = card.min + Vec2::new(10.0, 8.0);
        let below = top + Vec2::new(0.0, head.size().y + 2.0);
        shapes.push(egui::Shape::galley(top, head, muted()));
        shapes.push(egui::Shape::galley(below, body, ink()));
    }

    /// The shortest path between two notes lights up (framed, every note
    /// on it labelled). When none joins them, picking goes on from `from`
    /// and the path bar says so.
    pub(super) fn show_path(&mut self, o: &Overview, from: usize, to: usize) -> bool {
        let n = self.data.nodes.len();
        let around = |i: usize| {
            o.adjacency
                .of(i)
                .iter()
                .map(|&j| j as usize)
                .collect::<Vec<_>>()
        };
        let Some(path) = gl::shortest_path(around, n, from, to) else {
            self.nav.path = None;
            self.nav.path_from = Some(self.data.nodes[from].id.clone());
            self.nav.path_miss = Some(self.data.nodes[to].id.clone());
            return false;
        };
        self.nav.path_miss = None;
        self.clear_focus();
        self.remember_camera();
        self.nav.goal = Some(Goal::Nodes(path.clone()));
        self.auto_fit = false;
        self.nav.path = Some((self.data_key(), Arc::new(path)));
        true
    }

    /// A displayed note's title by id (the id itself when not shown).
    pub(super) fn title_from(&self, id: &str) -> String {
        self.index_of(id)
            .map_or_else(|| id.to_owned(), |i| self.data.nodes[i].title.clone())
    }

    /// The path shown now (for this data).
    pub(super) fn path_now(&self) -> Option<Arc<Vec<usize>>> {
        self.nav
            .path
            .as_ref()
            .filter(|(k, _)| *k == self.data_key())
            .map(|(_, p)| p.clone())
    }
}

/// Which way a neighbour links: into the locked note, out of it, or both.
pub(super) const INCOMING: u8 = 1;
pub(super) const OUTGOING: u8 = 2;

/// The locked note's direct neighbours.
pub(super) struct Neighbours {
    pub key: (u64, usize),
    pub centre: usize,
    pub dirs: HashMap<usize, u8>,
    pub incoming: Vec<usize>,
    pub outgoing: Vec<usize>,
}

/// One row of the neighbour list.
#[derive(Clone, Debug)]
pub(super) enum ListRow {
    /// Incoming (or outgoing), and how many.
    Section(bool, usize),
    /// A folder (cluster) and how many of its notes.
    Group(u16, usize),
    /// A note, listed as incoming (or outgoing).
    Note(usize, bool),
}
const LIST_ROW: f32 = 21.0;

/// What happened in the neighbour list this frame.
#[derive(Default)]
pub(super) struct ListOutcome {
    pub hover: Option<usize>,
    pub chosen: Option<usize>,
    pub open: bool,
}

/// One row of the list.
fn list_row(
    ui: &mut egui::Ui,
    g: &GraphCanvas,
    o: &Overview,
    row: &ListRow,
    highlight: Option<usize>,
    out: &mut ListOutcome,
) {
    let width = ui.available_width();
    match row {
        ListRow::Section(incoming, count) => {
            let (rect, _) =
                ui.allocate_exact_size(Vec2::new(width, LIST_ROW), egui::Sense::hover());
            let painter = ui.painter();
            let y = rect.center().y + 1.0;
            let x = rect.left() + 2.0;
            let stroke = egui::Stroke::new(1.5, tint(blue(), 0.9));
            if *incoming {
                painter.extend(egui::Shape::dashed_line(
                    &[egui::pos2(x, y), egui::pos2(x + 18.0, y)],
                    stroke,
                    4.0,
                    3.0,
                ));
            } else {
                painter.line_segment([egui::pos2(x, y), egui::pos2(x + 18.0, y)], stroke);
                painter.line(
                    vec![
                        egui::pos2(x + 13.0, y - 3.5),
                        egui::pos2(x + 18.0, y),
                        egui::pos2(x + 13.0, y + 3.5),
                    ],
                    stroke,
                );
            }
            let text = format!(
                "{} · {count}",
                if *incoming {
                    "Links here"
                } else {
                    "Links from here"
                }
            );
            painter.text(
                egui::pos2(x + 26.0, y),
                egui::Align2::LEFT_CENTER,
                text,
                egui::FontId::proportional(12.0),
                ink(),
            );
        }
        ListRow::Group(c, count) => {
            let (rect, _) =
                ui.allocate_exact_size(Vec2::new(width, LIST_ROW), egui::Sense::hover());
            let painter = ui.painter();
            let colour = slot_color(o.cluster_slots[*c as usize]);
            painter.text(
                egui::pos2(rect.left() + 8.0, rect.center().y),
                egui::Align2::LEFT_CENTER,
                format!("{} · {count}", o.clusters.names[*c as usize]),
                egui::FontId::proportional(11.5),
                text_tone(colour),
            );
        }
        ListRow::Note(i, incoming) => {
            let i = *i;
            let node = &g.data.nodes[i];
            let (rect, response) =
                ui.allocate_exact_size(Vec2::new(width, LIST_ROW), egui::Sense::click());
            let folder = &o.clusters.names[o.clusters.of[i] as usize];
            let name = format!(
                "Lock on {}, {}, {folder}",
                node.title,
                if *incoming {
                    "links here"
                } else {
                    "links from here"
                }
            );
            response
                .widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, &name));
            let response = response.on_hover_text(format!("{}\n{}", node.title, node.path));
            let painter = ui.painter();
            let hot = response.hovered() || response.has_focus() || highlight == Some(i);
            if hot {
                painter.rect_filled(rect, 4.0, super::super::theme::hover());
            }
            if response.has_focus() {
                painter.rect_stroke(
                    rect.shrink(0.5),
                    4.0,
                    egui::Stroke::new(1.5, blue()),
                    egui::StrokeKind::Inside,
                );
            }
            painter.circle_filled(
                egui::pos2(rect.left() + 14.0, rect.center().y),
                4.0,
                slot_color(o.slots[i]),
            );
            let mut job = LayoutJob::simple_singleline(
                node.title.clone(),
                egui::FontId::proportional(12.5),
                ink(),
            );
            job.wrap.max_width = rect.width() - 30.0;
            job.wrap.max_rows = 1;
            job.wrap.break_anywhere = true;
            let galley = ui.fonts(|f| f.layout_job(job));
            painter.galley(
                egui::pos2(rect.left() + 24.0, rect.center().y - galley.size().y / 2.0),
                galley,
                ink(),
            );
            if response.hovered() || response.has_focus() {
                out.hover = Some(i);
            }
            if response.clicked() {
                out.chosen = Some(i);
            }
        }
    }
}

/// Whether a run of arranged notes belongs to cluster `c`.
fn runs_group(o: &Overview, list: &[usize], c: u16) -> bool {
    list.first().is_some_and(|&i| o.clusters.of[i] == c)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn explicit_labels_and_folder_lines() {
        assert_eq!(
            explicit_label("---\nshort: LSA\naliases: [x]\n---\n# Least"),
            Some("LSA".into())
        );
        assert_eq!(
            explicit_label("---\nshort: S\ngraph-label: \"Least squares\"\n---\n"),
            Some("Least squares".into()),
            "graph-label wins"
        );
        assert_eq!(explicit_label("---\nshort: [a, b]\n---\n"), None);
        assert_eq!(explicit_label("# No front matter\nshort: x"), None);
        assert_eq!(
            folder_line(
                "Surveying/Adjustment/Least Squares Adjustment.md",
                "Least Squares Adjustment",
                None
            ),
            Some("Surveying › Adjustment".into())
        );
        assert_eq!(
            folder_line(
                "Projects/Kestrel Dam Safety Review/Control Network.md",
                "Kestrel Dam Safety Review — Control Network",
                None
            ),
            Some("Projects".into()),
            "a folder the title names is left out"
        );
        assert_eq!(
            folder_line("Welcome.md", "Welcome", Some("moc")),
            Some("#moc".into())
        );
        assert_eq!(folder_line("Welcome.md", "Welcome", None), None);
    }
}
