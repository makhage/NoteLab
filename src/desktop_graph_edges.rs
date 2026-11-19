//! Reuse settled edge meshes. The key compares immutable publication identities,
//! not every shape/position. Nodes and text keep egui's normal font-atlas path.
use super::*;

pub(super) struct EdgeKey {
    pub data: Arc<GraphData>,
    pub positions: Arc<[Vec2]>,
    pub rect: Rect,
    pub clip_rect: Rect,
    pub pan: Vec2,
    pub zoom: f32,
    pub node_scale: f32,
    pub edge_scale: f32,
    pub arrows: bool,
    pub highlight: Option<usize>,
    pub pixels_per_point: f32,
    pub options: egui::epaint::TessellationOptions,
    /// Edge colors differ by appearance.
    pub dark: bool,
    /// Graph navigation slice: everything else that styles links (lock,
    /// find, clusters, hub and cross-cluster choices, density), hashed.
    pub style: u64,
}
impl PartialEq for EdgeKey {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.data, &other.data)
            && Arc::ptr_eq(&self.positions, &other.positions)
            && self.rect == other.rect
            && self.clip_rect == other.clip_rect
            && self.pan == other.pan
            && self.zoom == other.zoom
            && self.node_scale == other.node_scale
            && self.edge_scale == other.edge_scale
            && self.arrows == other.arrows
            && self.highlight == other.highlight
            && self.pixels_per_point == other.pixels_per_point
            && self.options == other.options
            && self.dark == other.dark
            && self.style == other.style
    }
}

pub(super) struct EdgeCache {
    previous: Option<EdgeKey>,
    meshes: Option<Vec<egui::Shape>>,
    too_large: bool,
    pub(super) limit_bytes: usize,
}
impl Default for EdgeCache {
    fn default() -> Self {
        Self {
            previous: None,
            meshes: None,
            too_large: false,
            limit_bytes: 16 * 1024 * 1024,
        }
    }
}
impl EdgeCache {
    pub fn draw(
        &mut self,
        ctx: &egui::Context,
        key: EdgeKey,
        running: bool,
        shapes: &mut Vec<egui::Shape>,
        draw: impl FnOnce(&mut Vec<egui::Shape>),
    ) {
        // Small diagrams and moving layouts use the ordinary path. Changes to
        // the camera/hover also need two matching frames before creating a cache,
        // avoiding extra tessellation work during continuous pan/zoom/dragging.
        let stable =
            !running && key.data.edges.len() >= 512 && self.previous.as_ref() == Some(&key);
        if stable {
            if self.too_large {
                draw(shapes);
                return;
            }
            if let Some(meshes) = &self.meshes {
                shapes.extend(meshes.iter().cloned()); // Shared mesh vertices.
                return;
            }
            let mut raw = Vec::new();
            draw(&mut raw);
            let meshes = ctx
                .tessellate(
                    vec![egui::epaint::ClippedShape {
                        clip_rect: key.clip_rect,
                        shape: egui::Shape::Vec(raw),
                    }],
                    key.pixels_per_point,
                )
                .into_iter()
                .map(|p| match p.primitive {
                    egui::epaint::Primitive::Mesh(mesh) => {
                        // Only solid strokes enter this cache. Their WHITE_UV does
                        // not move when later text expands or rebuilds the atlas.
                        debug_assert!(mesh.vertices.iter().all(|v| v.uv == egui::epaint::WHITE_UV));
                        egui::Shape::Mesh(Arc::new(mesh))
                    }
                    egui::epaint::Primitive::Callback(_) => {
                        unreachable!("edges contain only strokes")
                    }
                })
                .collect::<Vec<_>>();
            let bytes = meshes
                .iter()
                .map(|shape| match shape {
                    egui::Shape::Mesh(mesh) => {
                        mesh.vertices.capacity() * std::mem::size_of::<egui::epaint::Vertex>()
                            + mesh.indices.capacity() * std::mem::size_of::<u32>()
                    }
                    _ => 0,
                })
                .sum::<usize>();
            if bytes <= self.limit_bytes {
                self.meshes = Some(meshes.clone());
            } else {
                // Still draw every edge, but retain no oversized mesh and use
                // the ordinary path until this view changes again.
                self.too_large = true;
            }
            shapes.extend(meshes);
            return;
        }
        self.previous = Some(key);
        self.meshes = None;
        self.too_large = false;
        // Keep the original single output vector on cache misses. A temporary
        // edge vector here adds allocation/copying during every pan/layout frame.
        draw(shapes)
    }
    #[cfg(test)]
    pub fn ready(&self) -> bool {
        self.meshes.is_some()
    }
}
