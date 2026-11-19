//! Panes slice: graph extras. Tags as nodes (each note's tags, read once per
//! notebook revision), a timelapse that shows notes in the order they were
//! created, a screenshot of the graph drawn offscreen, the note under the
//! pointer (for its page preview), and requests the app carries out
//! (copying a screenshot, bookmarking the view, searching a tag).
use super::*;

/// How long a timelapse runs.
pub(in crate::desktop) const TIMELAPSE_SECONDS: f64 = 8.0;
/// Largest screenshot side, in pixels.
const MAX_SHOT_SIDE: f32 = 4096.0;

/// Something the graph asks the app to do.
#[derive(Clone, Debug, PartialEq)]
pub(in crate::desktop) enum Request {
    CopyScreenshot,
    Bookmark,
    Animate,
    SearchTag(String),
}

/// The picture of one frame of the graph, ready to draw offscreen.
pub(in crate::desktop) struct Shot {
    pub rect: Rect,
    pub shapes: Vec<egui::Shape>,
    pub pixels_per_point: f32,
}

struct Timelapse {
    start: f64,
    generation: u64,
    /// Note nodes in creation order.
    order: Vec<usize>,
}

#[derive(Default)]
pub(super) struct Extras {
    tags: Option<(String, Arc<Vec<Vec<String>>>)>,
    timelapse: Option<Timelapse>,
    pub(super) request: Option<Request>,
    want_shot: bool,
    shot: Option<Shot>,
    /// The note under the pointer and its mark.
    pub(super) hovered: Option<(String, Rect)>,
    /// Creation times by path, for the next timelapse.
    created: Option<HashMap<String, i64>>,
}

pub(super) fn tag_color() -> Color32 {
    filters::group_color(crate::graph_preferences::GroupColor::Green)
}

/// A tag's mark: a small diamond with a paper rim.
pub(super) fn tag_mark(shapes: &mut Vec<egui::Shape>, p: Pos2, radius: f32, color: Color32) {
    let r = radius * 1.15;
    let points = |r: f32| {
        vec![
            p + Vec2::new(0.0, -r),
            p + Vec2::new(r, 0.0),
            p + Vec2::new(0.0, r),
            p + Vec2::new(-r, 0.0),
        ]
    };
    if radius >= 3.0 {
        shapes.push(egui::Shape::convex_polygon(
            points(r + 1.5),
            canvas(),
            egui::Stroke::NONE,
        ));
    }
    shapes.push(egui::Shape::convex_polygon(
        points(r),
        color,
        egui::Stroke::NONE,
    ));
}

impl Extras {
    /// Each note's tags (by snapshot position), read once per revision.
    pub(super) fn note_tags(&mut self, s: &Snapshot) -> Arc<Vec<Vec<String>>> {
        if let Some((revision, tags)) = &self.tags {
            if *revision == s.graph_revision && tags.len() == s.notes.len() {
                return tags.clone();
            }
        }
        let tags = Arc::new(
            s.notes
                .iter()
                .map(|n| crate::tags::note_tags(&n.text))
                .collect::<Vec<_>>(),
        );
        self.tags = Some((s.graph_revision.clone(), tags.clone()));
        tags
    }

    /// Which nodes a running timelapse shows now (`None`: not running).
    /// Notes appear oldest first; other nodes with the first note they link.
    pub(super) fn timelapse(&mut self, ctx: &egui::Context, data: &GraphData) -> Option<Vec<bool>> {
        if let Some(created) = self.created.take() {
            let items: Vec<(&str, i64)> = data
                .nodes
                .iter()
                .filter(|n| n.kind == NodeKind::Note)
                .map(|n| (n.path.as_str(), created.get(&n.path).copied().unwrap_or(0)))
                .collect();
            let notes: Vec<usize> = data
                .nodes
                .iter()
                .enumerate()
                .filter(|(_, n)| n.kind == NodeKind::Note)
                .map(|(i, _)| i)
                .collect();
            let order = crate::panes::creation_order(&items)
                .into_iter()
                .map(|k| notes[k])
                .collect();
            self.timelapse = Some(Timelapse {
                start: ctx.input(|i| i.time),
                generation: data.nodes.len() as u64,
                order,
            });
        }
        let t = self.timelapse.as_ref()?;
        if t.generation != data.nodes.len() as u64 {
            self.timelapse = None;
            return None;
        }
        let elapsed = ctx.input(|i| i.time) - t.start;
        if elapsed >= TIMELAPSE_SECONDS {
            self.timelapse = None;
            return None;
        }
        let count = crate::panes::shown_at(elapsed, t.order.len(), TIMELAPSE_SECONDS);
        let mut shown = vec![false; data.nodes.len()];
        for &i in &t.order[..count] {
            shown[i] = true;
        }
        for &(a, b) in &data.edges {
            for (x, y) in [(a, b), (b, a)] {
                if data.nodes[x].kind != NodeKind::Note
                    && shown[y]
                    && data.nodes[y].kind == NodeKind::Note
                {
                    shown[x] = true;
                }
            }
        }
        ctx.request_repaint();
        Some(shown)
    }

    /// Keep this frame's picture when a screenshot was asked for.
    pub(super) fn capture(&mut self, rect: Rect, shapes: &[egui::Shape], pixels_per_point: f32) {
        if std::mem::take(&mut self.want_shot) {
            self.shot = Some(Shot {
                rect,
                shapes: shapes.to_vec(),
                pixels_per_point,
            });
        }
    }
}

impl GraphCanvas {
    /// What the graph asked the app to do, once.
    pub(in crate::desktop) fn take_request(&mut self) -> Option<Request> {
        self.extras.request.take()
    }
    /// Ask for a screenshot (drawn on the graph's next frame).
    pub(in crate::desktop) fn request_shot(&mut self) {
        self.extras.want_shot = true;
    }
    /// A picture taken for a screenshot, once.
    pub(in crate::desktop) fn take_shot(&mut self) -> Option<Shot> {
        self.extras.shot.take()
    }
    /// Play the timelapse with these creation times (by path).
    pub(in crate::desktop) fn start_timelapse(&mut self, created: HashMap<String, i64>) {
        self.extras.created = Some(created);
    }
    #[cfg(test)]
    pub(in crate::desktop) fn timelapse_running(&self) -> bool {
        self.extras.timelapse.is_some() || self.extras.created.is_some()
    }
    /// The note under the pointer and where it is drawn.
    pub(in crate::desktop) fn hovered_note(&self) -> Option<(String, Rect)> {
        self.extras.hovered.clone()
    }
    /// The view as a bookmark: its filter, whole or local around `note`.
    pub(in crate::desktop) fn bookmark(&self, note: Option<&str>) -> crate::bookmarks::Bookmark {
        crate::bookmarks::Bookmark::Graph {
            query: self.query.trim().to_owned(),
            local: self.local,
            note_id: note.filter(|_| self.local).map(str::to_owned),
        }
    }
    /// Show a bookmarked view: its filter, whole or local.
    pub(in crate::desktop) fn show_bookmark(&mut self, query: &str, local: bool) {
        self.query = query.to_owned();
        self.local = local;
        self.auto_fit = true;
    }
    /// Tag nodes now displayed.
    #[cfg(test)]
    pub(in crate::desktop) fn tag_nodes_shown(&self) -> Vec<String> {
        self.data
            .nodes
            .iter()
            .filter(|n| n.kind == NodeKind::Tag)
            .map(|n| n.title.clone())
            .collect()
    }
}

/// Draw `shot` offscreen with egui's own tessellation and font atlas, into
/// straight (not premultiplied) RGBA pixels: (width, height, pixels).
pub(in crate::desktop) fn render(ctx: &egui::Context, shot: &Shot) -> (u32, u32, Vec<u8>) {
    let scale = shot
        .pixels_per_point
        .min(MAX_SHOT_SIDE / shot.rect.width().max(1.0))
        .min(MAX_SHOT_SIDE / shot.rect.height().max(1.0))
        .max(0.1);
    let w = (shot.rect.width() * scale).round().max(1.0) as usize;
    let h = (shot.rect.height() * scale).round().max(1.0) as usize;
    let offset = shot.rect.min.to_vec2();
    let shapes: Vec<egui::Shape> = shot
        .shapes
        .iter()
        .cloned()
        .map(|mut s| {
            s.translate(-offset);
            s
        })
        .collect();
    let clip = Rect::from_min_size(Pos2::ZERO, shot.rect.size());
    let primitives = ctx.tessellate(
        vec![egui::epaint::ClippedShape {
            clip_rect: clip,
            shape: egui::Shape::Vec(shapes),
        }],
        scale,
    );
    let atlas = ctx.fonts(|f| f.image());
    let (tw, th) = (atlas.size[0], atlas.size[1]);
    let texels: Vec<Color32> = atlas.srgba_pixels(None).collect();
    let mut px = vec![[1.0f32, 1.0, 1.0, 1.0]; w * h];
    for p in &primitives {
        let egui::epaint::Primitive::Mesh(mesh) = &p.primitive else {
            continue;
        };
        let textured = mesh.texture_id == egui::TextureId::default();
        for t in mesh.indices.chunks_exact(3) {
            let v = [
                mesh.vertices[t[0] as usize],
                mesh.vertices[t[1] as usize],
                mesh.vertices[t[2] as usize],
            ];
            let q: Vec<(f32, f32)> = v
                .iter()
                .map(|v| (v.pos.x * scale, v.pos.y * scale))
                .collect();
            let area =
                (q[1].0 - q[0].0) * (q[2].1 - q[0].1) - (q[2].0 - q[0].0) * (q[1].1 - q[0].1);
            if area.abs() < 1e-6 {
                continue;
            }
            let x0 = (q
                .iter()
                .map(|a| a.0)
                .fold(f32::MAX, f32::min)
                .floor()
                .max(0.0)) as usize;
            let x1 = (q.iter().map(|a| a.0).fold(f32::MIN, f32::max).ceil() as usize).min(w);
            let y0 = (q
                .iter()
                .map(|a| a.1)
                .fold(f32::MAX, f32::min)
                .floor()
                .max(0.0)) as usize;
            let y1 = (q.iter().map(|a| a.1).fold(f32::MIN, f32::max).ceil() as usize).min(h);
            for y in y0..y1 {
                for x in x0..x1 {
                    let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
                    let edge = |a: (f32, f32), b: (f32, f32)| {
                        ((b.0 - a.0) * (fy - a.1) - (b.1 - a.1) * (fx - a.0)) / area
                    };
                    let w0 = edge(q[1], q[2]);
                    let w1 = edge(q[2], q[0]);
                    let w2 = edge(q[0], q[1]);
                    if w0 < 0.0 || w1 < 0.0 || w2 < 0.0 {
                        continue;
                    }
                    let mut c = [0.0f32; 4];
                    for (i, wt) in [w0, w1, w2].into_iter().enumerate() {
                        let rgba = v[i].color.to_array();
                        for k in 0..4 {
                            c[k] += f32::from(rgba[k]) / 255.0 * wt;
                        }
                    }
                    if textured && tw > 0 && th > 0 {
                        let u = v[0].uv.x * w0 + v[1].uv.x * w1 + v[2].uv.x * w2;
                        let s = v[0].uv.y * w0 + v[1].uv.y * w1 + v[2].uv.y * w2;
                        let tx = ((u * tw as f32) as usize).min(tw - 1);
                        let ty = ((s * th as f32) as usize).min(th - 1);
                        let sample = texels[ty * tw + tx].to_array();
                        for k in 0..4 {
                            c[k] *= f32::from(sample[k]) / 255.0;
                        }
                    }
                    let d = &mut px[y * w + x];
                    for k in 0..4 {
                        d[k] = c[k] + d[k] * (1.0 - c[3]);
                    }
                }
            }
        }
    }
    let mut out = Vec::with_capacity(w * h * 4);
    for c in px {
        let a = c[3].clamp(1e-6, 1.0);
        for k in 0..3 {
            out.push(((c[k] / a).clamp(0.0, 1.0) * 255.0).round() as u8);
        }
        out.push(255);
    }
    (w as u32, h as u32, out)
}

/// RGBA pixels as a PNG file.
pub(in crate::desktop) fn png(width: u32, height: u32, rgba: &[u8]) -> Result<Vec<u8>, String> {
    use image::ImageEncoder;
    let mut out = Vec::new();
    image::codecs::png::PngEncoder::new(&mut out)
        .write_image(rgba, width, height, image::ExtendedColorType::Rgba8)
        .map_err(|e| e.to_string())?;
    Ok(out)
}
