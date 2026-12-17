//! Shell and graph redesign checks, plus an opt-in headless screenshot pass.
//!
//! `render_review_shots` paints real egui frames offscreen with egui-wgpu
//! (`desktop_offscreen`), falling back to a CPU rasterizer of egui's own
//! tessellated meshes, and writes PNG files for visual critique. It runs only
//! when `NOTE_LAB_SHOTS` names an output folder.
use super::*;
use std::{collections::HashMap, fs, path::Path};

#[path = "desktop_offscreen.rs"]
mod offscreen;
// Search slice: end-to-end checks for the ⌘K query language.
#[path = "desktop_search_tests.rs"]
mod search_tests;

// End-to-end checks of the Write view's editing keys.
#[path = "desktop_editing_keys_tests.rs"]
mod editing_keys_tests;
// Pictures and attachments, driven through this harness (images slice).
#[path = "desktop_images_ui_tests.rs"]
mod images_ui;
// Settings, shortcuts, pasting and opening files (settings slice).
#[path = "desktop_settings_tests.rs"]
mod settings_tests;
// Bases and canvas depth, driven through this harness (depth slice).
#[path = "desktop_depth_tests.rs"]
mod depth_tests;
// Slides, Write-view folding, split editing keys and excerpt glyphs (slides slice).
#[path = "desktop_slides_tests.rs"]
mod slides_tests;
// Graph filters, groups, attachments and Connections files (graph slice).
#[path = "desktop_graph_ui_tests.rs"]
mod graph_ui;
// Link settings, blocks, suggestions, renames and following (links slice).
#[path = "desktop_links_ui_tests.rs"]
mod links_tests;
// The file tree and file management, driven through this harness (files slice).
#[path = "desktop_files_tests.rs"]
mod files_tests;
// Templates, composer, palette pins, canvas and Bases follow-ups (workflow slice).
#[path = "desktop_workflow_tests.rs"]
mod workflow_tests;
// Session restore, tabs, panes and windows (session slice).
#[path = "desktop_session_tests.rs"]
mod session_tests;
// Editor menu, tables, paste, find and writing settings (editing slice).
#[path = "desktop_editing_tests.rs"]
mod editing_tests;
// Navigation panes, previews, sidebars and graph extras (panes slice).
#[path = "desktop_nav_tests.rs"]
mod nav_tests;
// Rendering, embeds, the inline title, status counts and header (render slice).
#[path = "desktop_render_ui_tests.rs"]
mod render_ui;
// Every view, dialog and palette command keeps its text apart.
#[path = "desktop_layout_sweep_tests.rs"]
mod layout_sweep;
// Live Preview widgets in the Write view (preview slice).
#[path = "desktop_live_widgets_ui_tests.rs"]
mod live_widgets_ui;
// Menu bar, links, outside files, settings search, features, themes (shell slice).
#[path = "desktop_shell_tests.rs"]
mod shell_tests;
// Appshell slice: the translucent window, end to end.
#[path = "desktop_appshell_tests.rs"]
mod appshell_tests;
// PDF slice: "Export to PDF…" end to end.
#[path = "desktop_pdf_ui_tests.rs"]
mod pdf_ui;
// Vim key bindings in the Write view (vim slice).
#[path = "desktop_vim_tests.rs"]
mod vim_ui;
// Graph navigation for large notebooks (graphnav slice).
#[path = "desktop_graphnav_ui_tests.rs"]
mod graphnav_ui;
// Animations, PDF previews and viewer, sound and video players (media slice).
#[path = "desktop_media_ui_tests.rs"]
mod media_ui;
// The editing toolbar (toolbar slice).
#[path = "desktop_toolbar_tests.rs"]
mod toolbar_tests;
// Every Mermaid diagram type in the Read view, Live Preview and export (mermaid slice).
#[path = "desktop_mermaid_ui_tests.rs"]
mod mermaid_ui;
// Mermaid configuration, labels, internal links and newer options (mm-polish).
#[path = "desktop_mermaid_polish_ui_tests.rs"]
mod mermaid_polish_ui;
// mm-charts: Kanban, radar, treemap, Venn, Ishikawa, Wardley, Cynefin and tree views.
#[path = "desktop_mermaid_charts_ui_tests.rs"]
mod mermaid_charts_ui;

// ---------------------------------------------------------------- rendering

/// Premultiplied RGBA canvas in gamma space, as egui's colors are.
struct Raster {
    w: usize,
    h: usize,
    px: Vec<[f32; 4]>,
    textures: HashMap<egui::TextureId, (usize, usize, Vec<Color32>)>,
}
impl Raster {
    fn new(w: usize, h: usize) -> Self {
        Self {
            w,
            h,
            px: vec![[1.0, 1.0, 1.0, 1.0]; w * h],
            textures: HashMap::new(),
        }
    }
    fn textures(&mut self, delta: &egui::TexturesDelta) {
        for (id, d) in &delta.set {
            let (size, pixels): ([usize; 2], Vec<Color32>) = match &d.image {
                egui::ImageData::Color(c) => (c.size, c.pixels.clone()),
                egui::ImageData::Font(f) => (f.size, f.srgba_pixels(None).collect()),
            };
            match d.pos {
                None => {
                    self.textures.insert(*id, (size[0], size[1], pixels));
                }
                Some([x0, y0]) => {
                    if let Some((w, _, data)) = self.textures.get_mut(id) {
                        for y in 0..size[1] {
                            for x in 0..size[0] {
                                data[(y0 + y) * *w + x0 + x] = pixels[y * size[0] + x];
                            }
                        }
                    }
                }
            }
        }
        for id in &delta.free {
            self.textures.remove(id);
        }
    }
    fn paint(&mut self, primitives: &[egui::ClippedPrimitive], ppp: f32) {
        for p in primitives {
            let egui::epaint::Primitive::Mesh(mesh) = &p.primitive else {
                continue;
            };
            let clip = [
                (p.clip_rect.min.x * ppp).floor().max(0.0) as i64,
                (p.clip_rect.min.y * ppp).floor().max(0.0) as i64,
                ((p.clip_rect.max.x * ppp).ceil() as i64).min(self.w as i64),
                ((p.clip_rect.max.y * ppp).ceil() as i64).min(self.h as i64),
            ];
            for t in mesh.indices.chunks_exact(3) {
                let v = [
                    mesh.vertices[t[0] as usize],
                    mesh.vertices[t[1] as usize],
                    mesh.vertices[t[2] as usize],
                ];
                self.triangle(v, clip, mesh.texture_id, ppp);
            }
        }
    }
    fn triangle(
        &mut self,
        v: [egui::epaint::Vertex; 3],
        clip: [i64; 4],
        texture: egui::TextureId,
        ppp: f32,
    ) {
        let p: Vec<_> = v.iter().map(|v| (v.pos.x * ppp, v.pos.y * ppp)).collect();
        let area = (p[1].0 - p[0].0) * (p[2].1 - p[0].1) - (p[2].0 - p[0].0) * (p[1].1 - p[0].1);
        if area.abs() < 1e-6 {
            return;
        }
        let x0 = (p.iter().map(|q| q.0).fold(f32::MAX, f32::min).floor() as i64).max(clip[0]);
        let x1 = (p.iter().map(|q| q.0).fold(f32::MIN, f32::max).ceil() as i64).min(clip[2]);
        let y0 = (p.iter().map(|q| q.1).fold(f32::MAX, f32::min).floor() as i64).max(clip[1]);
        let y1 = (p.iter().map(|q| q.1).fold(f32::MIN, f32::max).ceil() as i64).min(clip[3]);
        let tex = self.textures.get(&texture).cloned();
        for y in y0..y1 {
            for x in x0..x1 {
                let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
                let edge = |a: (f32, f32), b: (f32, f32)| {
                    ((b.0 - a.0) * (py - a.1) - (b.1 - a.1) * (px - a.0)) / area
                };
                let w0 = edge(p[1], p[2]);
                let w1 = edge(p[2], p[0]);
                let w2 = edge(p[0], p[1]);
                if w0 < 0.0 || w1 < 0.0 || w2 < 0.0 {
                    continue;
                }
                let mut c = [0.0f32; 4];
                for (i, w) in [w0, w1, w2].into_iter().enumerate() {
                    let rgba = v[i].color.to_array();
                    for k in 0..4 {
                        c[k] += f32::from(rgba[k]) / 255.0 * w;
                    }
                }
                if let Some((tw, th, data)) = &tex {
                    let u = v[0].uv.x * w0 + v[1].uv.x * w1 + v[2].uv.x * w2;
                    let t = v[0].uv.y * w0 + v[1].uv.y * w1 + v[2].uv.y * w2;
                    let tx = ((u * *tw as f32) as usize).min(tw - 1);
                    let ty = ((t * *th as f32) as usize).min(th - 1);
                    let s = data[ty * tw + tx].to_array();
                    for k in 0..4 {
                        c[k] *= f32::from(s[k]) / 255.0;
                    }
                }
                let d = &mut self.px[y as usize * self.w + x as usize];
                for k in 0..4 {
                    d[k] = c[k] + d[k] * (1.0 - c[3]);
                }
            }
        }
    }
    fn png(&self, path: &Path) {
        let mut raw = Vec::with_capacity((self.w * 4 + 1) * self.h);
        for y in 0..self.h {
            raw.push(0);
            for x in 0..self.w {
                let c = self.px[y * self.w + x];
                let a = c[3].clamp(1e-6, 1.0);
                for k in 0..3 {
                    raw.push(((c[k] / a).clamp(0.0, 1.0) * 255.0).round() as u8);
                }
                raw.push(255);
            }
        }
        fs::write(path, png_bytes(self.w as u32, self.h as u32, &raw)).unwrap();
    }
}

fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = 0xffff_ffffu32;
    for &b in bytes {
        crc ^= u32::from(b);
        for _ in 0..8 {
            crc = if crc & 1 == 1 {
                (crc >> 1) ^ 0xedb8_8320
            } else {
                crc >> 1
            };
        }
    }
    !crc
}
/// An uncompressed (stored-deflate) RGBA PNG: valid, dependency-free, large.
fn png_bytes(w: u32, h: u32, raw: &[u8]) -> Vec<u8> {
    let mut zlib = vec![0x78, 0x01];
    let blocks: Vec<_> = raw.chunks(65_535).collect();
    for (i, block) in blocks.iter().enumerate() {
        let len = block.len() as u16;
        zlib.push(u8::from(i + 1 == blocks.len()));
        zlib.extend(len.to_le_bytes());
        zlib.extend((!len).to_le_bytes());
        zlib.extend_from_slice(block);
    }
    let (mut a, mut b) = (1u32, 0u32);
    for &byte in raw {
        a = (a + u32::from(byte)) % 65_521;
        b = (b + a) % 65_521;
    }
    zlib.extend(((b << 16) | a).to_be_bytes());
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut chunk = |kind: &[u8], data: &[u8]| {
        out.extend((data.len() as u32).to_be_bytes());
        let mut body = kind.to_vec();
        body.extend_from_slice(data);
        out.extend_from_slice(&body);
        out.extend(crc32(&body).to_be_bytes());
    };
    let mut header = Vec::new();
    header.extend(w.to_be_bytes());
    header.extend(h.to_be_bytes());
    header.extend([8, 6, 0, 0, 0]);
    chunk(b"IHDR", &header);
    chunk(b"IDAT", &zlib);
    chunk(b"IEND", &[]);
    out
}

// ---------------------------------------------------------------- app harness

pub(super) struct Shell {
    _dir: Option<tempfile::TempDir>,
    pub app: NoteLabApp,
    pub ctx: egui::Context,
    pub size: Vec2,
    pub ppp: f32,
    pub output: egui::FullOutput,
    time: f64,
    /// Texture state from the very first frame: egui uploads the whole font
    /// atlas once, then only patches it.
    raster: Raster,
    /// Every frame's texture changes, for the real egui-wgpu capture.
    frames: Vec<egui::FullOutput>,
    /// Modifier keys held down (as the platform reports them each frame).
    pub held: egui::Modifiers,
}
impl Shell {
    /// The six original sample notes plus two notes sharing the title
    /// "Reading", matching the eight-note window the user reviewed.
    pub fn eight(size: Vec2, ppp: f32) -> Self {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        let dir = tempfile::tempdir_in(root.join(".test-work")).unwrap();
        for entry in fs::read_dir(root.join("sample-vault")).unwrap() {
            let path = entry.unwrap().path();
            if path.extension().is_some_and(|e| e == "md") {
                fs::copy(&path, dir.path().join(path.file_name().unwrap())).unwrap();
            }
        }
        for (folder, line) in [("one", "First"), ("two", "Second")] {
            fs::create_dir_all(dir.path().join(folder)).unwrap();
            fs::write(
                dir.path().join(folder).join("Reading.md"),
                format!("# Reading\n\n{line} source of the duplicate title.\n"),
            )
            .unwrap();
        }
        Self::open(dir, size, ppp)
    }
    pub fn open(dir: tempfile::TempDir, size: Vec2, ppp: f32) -> Self {
        let vault = Vault::open(dir.path()).unwrap();
        let snapshot = vault.snapshot().unwrap();
        let first = snapshot
            .notes
            .iter()
            .find(|n| n.path == "Welcome.md")
            .unwrap_or(&snapshot.notes[0])
            .id
            .clone();
        let mut app = NoteLabApp::empty();
        // As `open` does for a real notebook: graph settings and pins too.
        let settings = GraphSession::load(&vault);
        app.graph_canvas = GraphCanvas::from_preferences(settings.settings());
        app.graph_preferences = Some(settings);
        app.pin_session = Some(PinSession::load(&vault));
        app.vault = Some(vault);
        app.apply_snapshot(snapshot);
        app.select(&first);
        Self::start(app, Some(dir), size, ppp)
    }
    /// The first-run window: no notebook open.
    pub fn welcome(size: Vec2, ppp: f32) -> Self {
        Self::start(NoteLabApp::empty(), None, size, ppp)
    }
    fn start(app: NoteLabApp, dir: Option<tempfile::TempDir>, size: Vec2, ppp: f32) -> Self {
        let ctx = egui::Context::default();
        ctx.set_os(egui::os::OperatingSystem::Mac);
        ctx.enable_accesskit();
        NoteLabApp::configure_style(&ctx);
        // Review renders of the dark appearance.
        if std::env::var_os("NOTE_LAB_SHOTS_DARK").is_some() {
            ctx.set_theme(egui::Theme::Dark);
        }
        let mut shell = Self {
            _dir: dir,
            app,
            ctx,
            size,
            ppp,
            output: Default::default(),
            time: 0.0,
            raster: Raster::new(
                (size.x * ppp).round() as usize,
                (size.y * ppp).round() as usize,
            ),
            frames: Vec::new(),
            held: egui::Modifiers::NONE,
        };
        shell.settle();
        shell
    }
    pub fn frame(&mut self, events: Vec<egui::Event>) {
        self.frame_with(events, |_| {});
    }
    /// One frame with more platform input, such as dropped files (images slice).
    pub fn frame_with(&mut self, events: Vec<egui::Event>, more: impl FnOnce(&mut egui::RawInput)) {
        self.time += 0.1;
        let mut viewports = egui::ViewportIdMap::default();
        viewports.insert(
            egui::ViewportId::ROOT,
            egui::ViewportInfo {
                native_pixels_per_point: Some(self.ppp),
                ..Default::default()
            },
        );
        let mut input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, self.size)),
            focused: true,
            time: Some(self.time),
            events,
            viewports,
            modifiers: self.held,
            ..Default::default()
        };
        more(&mut input);
        // Exactly the app's own frame (`update` calls `draw`).
        self.output = self.ctx.run(input, |ctx| self.app.draw(ctx));
        self.raster.textures(&self.output.textures_delta);
        self.frames.push(egui::FullOutput {
            textures_delta: self.output.textures_delta.clone(),
            pixels_per_point: self.ppp,
            ..Default::default()
        });
    }
    /// Run frames until background work (loading, saving) has finished.
    pub fn wait_idle(&mut self) {
        let start = std::time::Instant::now();
        while start.elapsed() < Duration::from_secs(8) {
            std::thread::sleep(Duration::from_millis(20));
            self.frame(vec![]);
            if self.app.busy.is_none() {
                break;
            }
        }
        self.settle();
    }
    pub fn settle(&mut self) {
        for _ in 0..4 {
            self.frame(vec![]);
        }
    }
    /// Let the background layout finish, redrawing as it publishes.
    pub fn settle_graph(&mut self) {
        let start = std::time::Instant::now();
        while start.elapsed() < Duration::from_secs(6) {
            std::thread::sleep(Duration::from_millis(30));
            self.frame(vec![]);
        }
        self.settle();
    }
    pub fn select(&mut self, path: &str) {
        let id = self
            .app
            .snapshot
            .as_ref()
            .unwrap()
            .notes
            .iter()
            .find(|n| n.path == path)
            .unwrap()
            .id
            .clone();
        self.app.select(&id);
        self.settle();
    }
    /// Paint the current frame with real egui-wgpu (`desktop_offscreen`), or
    /// with the CPU rasterizer when no graphics adapter is available or
    /// `NOTE_LAB_SHOTS_CPU` is set.
    /// Click the centre of the accessible control with this name.
    pub fn click(&mut self, name: &str) {
        // `node` reads the previous frame. A control that has just appeared
        // (a dialog sizing itself around a freshly loaded list) can still move
        // for a frame or two, so wait until its bounds hold still; otherwise
        // the click lands beside it and is lost without any message.
        let mut seen = self.node(name);
        let mut steady = 0;
        for _ in 0..30 {
            self.frame(vec![]);
            let now = self.node(name);
            steady = if now == seen { steady + 1 } else { 0 };
            seen = now;
            if steady >= 3 {
                break;
            }
        }
        assert!(
            steady >= 3,
            "control {name:?} never held still for 3 frames within 30 frames (last bounds {seen:?}); \
             clicking where it happened to be would be unreliable"
        );
        let at = seen.center();
        self.frame(vec![egui::Event::PointerMoved(at)]);
        for pressed in [true, false] {
            self.frame(vec![egui::Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: Default::default(),
            }]);
        }
        self.frame(vec![egui::Event::PointerGone]);
        self.settle();
    }
    pub fn shoot(&mut self, path: &Path) {
        self.frame(vec![]);
        if std::env::var_os("NOTE_LAB_SHOTS_CPU").is_none() {
            let mut frames = self.frames.clone();
            frames.last_mut().unwrap().shapes = self.output.shapes.clone();
            let px = [
                (self.size.x * self.ppp).round() as u32,
                (self.size.y * self.ppp).round() as u32,
            ];
            let _ = fs::remove_file(path);
            match offscreen::capture(&self.ctx, &frames, px, path) {
                Ok(_) => return,
                Err(e) => eprintln!("GPU capture unavailable ({e}); using the CPU rasterizer"),
            }
        }
        let shapes = std::mem::take(&mut self.output.shapes);
        let primitives = self.ctx.tessellate(shapes, self.ppp);
        let raster = &mut self.raster;
        raster.px.iter_mut().for_each(|p| *p = [1.0, 1.0, 1.0, 1.0]);
        raster.paint(&primitives, self.ppp);
        raster.png(path);
    }
}

#[test]
#[ignore = "writes review screenshots; set NOTE_LAB_SHOTS to an output folder"]
fn render_review_shots() {
    let Some(out) = std::env::var_os("NOTE_LAB_SHOTS").map(PathBuf::from) else {
        return;
    };
    fs::create_dir_all(&out).unwrap();
    for (name, size, ppp) in [
        ("wide", Vec2::new(1280.0, 850.0), 1.0),
        ("small", Vec2::new(760.0, 520.0), 2.0),
    ] {
        let mut s = Shell::eight(size, ppp);
        s.app.mode = Mode::Write;
        s.settle();
        s.shoot(&out.join(format!("{name}-write.png")));
        s.app.mode = Mode::Read;
        s.settle();
        s.shoot(&out.join(format!("{name}-read.png")));
        s.app.mode = Mode::Map;
        s.settle_graph();
        s.shoot(&out.join(format!("{name}-graph.png")));
        s.select("one/Reading.md");
        s.settle_graph();
        s.shoot(&out.join(format!("{name}-graph-orphan.png")));
        s.app.mode = Mode::Read;
        s.app.search_open = true;
        s.app.search_focus = true;
        s.app.query = "rea".into();
        s.settle();
        s.shoot(&out.join(format!("{name}-search.png")));
    }
    // The 37-note review notebook (UI-FIXTURE.md), copied, never modified.
    let Some(fixture) = std::env::var_os("NOTE_LAB_SHOTS_FIXTURE").map(PathBuf::from) else {
        return;
    };
    for (name, size, ppp) in [
        ("desk-wide", Vec2::new(1280.0, 850.0), 1.0),
        ("desk-small", Vec2::new(760.0, 520.0), 2.0),
    ] {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        let dir = tempfile::tempdir_in(root.join(".test-work")).unwrap();
        copy_tree(&fixture, dir.path());
        let mut s = Shell::open(dir, size, ppp);
        s.app.mode = Mode::Read;
        s.settle();
        s.shoot(&out.join(format!("{name}-welcome-read.png")));
        s.select("Research/Methods.md");
        s.shoot(&out.join(format!("{name}-methods-read.png")));
        s.app.mode = Mode::Write;
        s.settle();
        s.shoot(&out.join(format!("{name}-methods-write.png")));
        // With the caret in the editor, its line shows its Markdown.
        s.app.editor_focus = true;
        s.settle();
        s.shoot(&out.join(format!("{name}-methods-write-caret.png")));
        s.app.mode = Mode::Map;
        s.settle_graph();
        s.shoot(&out.join(format!("{name}-graph.png")));
        s.click("Local");
        s.settle_graph();
        s.shoot(&out.join(format!("{name}-graph-local.png")));
        // Find and replace, the Tags view, and the file dialogs, on a copy
        // whose notes carry a few tags.
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        let dir = tempfile::tempdir_in(root.join(".test-work")).unwrap();
        copy_tree(&fixture, dir.path());
        let tags = [
            "#research",
            "#research/methods",
            "#writing",
            "#review",
            "#ideas",
            "#research/sources",
        ];
        let mut notes: Vec<_> = walk(dir.path())
            .into_iter()
            .filter(|p| p.extension().is_some_and(|e| e == "md"))
            .collect();
        notes.sort();
        for (i, path) in notes.iter().enumerate() {
            let mut text = fs::read_to_string(path).unwrap();
            text.push_str(&format!("\n{}\n", tags[i % tags.len()]));
            fs::write(path, text).unwrap();
        }
        fs::write(
            dir.path().join("Research/Showcase.md"),
            "---\nstatus: draft\ntags: [research, showcase]\nreviewed: 2026-11-17\n---\n# Showcase\n\nA claim worth checking[^1], with ==the key phrase== marked. See [[Methods]] and [[Evidence]].\n\nThe rate grows as $r_{n+1} = r_n^2 + \\alpha$, where $\\alpha \\le \\frac{1}{2}$.\n\n> [!tip] Keep evidence close\n> Quote the source next to the claim it supports.\n\n> [!warning]\n> Unverified numbers stay out of the summary.\n\n> [!example] A worked case\n> Two sources disagree; both are linked.\n\n> A plain quotation stays a quotation.\n\n![[Questions]]\n\n[^1]: Reading notes, page 12.\n",
        )
        .unwrap();
        let mut s = Shell::open(dir, size, ppp);
        s.select("Research/Showcase.md");
        s.app.mode = Mode::Read;
        s.settle();
        s.shoot(&out.join(format!("{name}-read-blocks.png")));
        // The link in the note text, not the one in Connections.
        let texts = s.texts();
        let title = texts
            .iter()
            .filter(|(t, _)| t == "Showcase")
            .map(|(_, r)| *r)
            .max_by(|a, b| a.height().total_cmp(&b.height()))
            .unwrap();
        // The first paragraph's link, just under the title.
        let at = texts
            .iter()
            .filter(|(t, r)| {
                t == "Evidence" && r.left() >= title.left() && r.top() < title.bottom() + 320.0
            })
            .map(|(_, r)| r.center())
            .min_by(|a, b| a.x.total_cmp(&b.x))
            .unwrap();
        s.frame(vec![egui::Event::PointerMoved(at)]);
        for _ in 0..6 {
            s.frame(vec![]);
        }
        s.shoot(&out.join(format!("{name}-preview.png")));
        s.frame(vec![egui::Event::PointerMoved(egui::pos2(2.0, 2.0))]);
        // Two tabs, the Showcase in Write view (front matter styled quietly).
        let evidence = s
            .app
            .snapshot
            .as_ref()
            .unwrap()
            .notes
            .iter()
            .find(|n| n.path == "Research/Evidence.md")
            .unwrap()
            .id
            .clone();
        let showcase = s.app.current.clone().unwrap();
        s.app.open_in_new_tab(&s.ctx.clone(), &evidence);
        s.app.select(&showcase);
        s.app.mode = Mode::Write;
        s.settle();
        s.shoot(&out.join(format!("{name}-tabs-write.png")));
        super::super::split::open(&s.ctx, &evidence);
        s.settle();
        s.shoot(&out.join(format!("{name}-split.png")));
        super::super::split::close(&s.ctx);
        s.select("Research/Methods.md");
        s.app.mode = Mode::Write;
        s.settle();
        s.frame(vec![key(egui::Key::F, true), key(egui::Key::F, true)]);
        s.frame(vec![egui::Event::Text("the".into())]);
        s.settle();
        s.click("Replace…");
        s.settle();
        s.shoot(&out.join(format!("{name}-find.png")));
        s.frame(vec![key(egui::Key::Escape, false)]);
        super::super::tags_view::show(&s.ctx, true);
        s.settle();
        // The fixture's tagged notes, plus the Showcase's front-matter tag.
        let research = (0..notes.len())
            .filter(|i| tags[i % tags.len()].starts_with("#research"))
            .count()
            + 1;
        s.click(&format!("#research tag, {research} notes"));
        s.settle();
        s.shoot(&out.join(format!("{name}-tags.png")));
        super::super::tags_view::show(&s.ctx, false);
        s.app.start_rename(&s.ctx.clone());
        s.settle();
        s.shoot(&out.join(format!("{name}-rename.png")));
        s.frame(vec![key(egui::Key::Escape, false)]);
        s.app.start_trash(&s.ctx.clone());
        s.settle();
        s.shoot(&out.join(format!("{name}-trash.png")));
        s.frame(vec![key(egui::Key::Escape, false)]);
        s.settle();
        // The properties table, on a copy where some notes have properties.
        let dir = tempfile::tempdir_in(root.join(".test-work")).unwrap();
        copy_tree(&fixture, dir.path());
        let mut notes: Vec<_> = walk(dir.path())
            .into_iter()
            .filter(|p| p.extension().is_some_and(|e| e == "md"))
            .collect();
        notes.sort();
        let statuses = ["draft", "review", "done"];
        for (i, path) in notes.iter().enumerate().filter(|(i, _)| i % 2 == 0) {
            let text = fs::read_to_string(path).unwrap();
            let front = format!(
                "---\nstatus: {}\npriority: {}\ndue: 2027-0{}-1{}\nowner: {}\n---\n",
                statuses[i % 3],
                (i * 7) % 10 + 1,
                i % 9 + 1,
                i % 10,
                ["Ana", "Ben", "Chen"][i % 3]
            );
            fs::write(path, front + &text).unwrap();
        }
        let mut s = Shell::open(dir, size, ppp);
        s.settle();
        super::super::table::store(
            &s.ctx,
            super::super::table::TableView {
                open: true,
                sort: Some(("priority".into(), false)),
                ..Default::default()
            },
        );
        s.settle();
        s.shoot(&out.join(format!("{name}-table.png")));
        // A canvas board with a group, text, note and link cards and edges.
        super::super::table::store(&s.ctx, Default::default());
        let board = r###"{"nodes":[
          {"id":"g","type":"group","x":-40,"y":-60,"width":980,"height":520,"label":"Research week"},
          {"id":"q","type":"text","x":0,"y":0,"width":260,"height":140,"text":"## Question\nDoes the fixed graph beat adaptive retrieval on fresh tasks?","color":"5"},
          {"id":"m","type":"file","x":340,"y":-20,"width":300,"height":220,"file":"Research/Methods.md"},
          {"id":"e","type":"file","x":340,"y":230,"width":300,"height":200,"file":"Research/Evidence.md","color":"4"},
          {"id":"n","type":"text","x":700,"y":40,"width":220,"height":120,"text":"Next: compare on 50 new tasks.","color":"2"},
          {"id":"l","type":"link","x":0,"y":220,"width":260,"height":80,"url":"https://jsoncanvas.org"}
        ],"edges":[
          {"id":"1","fromNode":"q","toNode":"m","label":"method"},
          {"id":"2","fromNode":"m","toNode":"e"},
          {"id":"3","fromNode":"m","toNode":"n","label":"then"}
        ]}"###;
        let vault_root = s.app.vault.as_ref().unwrap().root().to_path_buf();
        fs::write(vault_root.join("Research week.canvas"), board).unwrap();
        let ctx = s.ctx.clone();
        s.app.open_canvas(&ctx, "Research week.canvas");
        s.settle();
        s.shoot(&out.join(format!("{name}-canvas.png")));
        super::super::canvas_view::close(&s.ctx);
    }
}

// ---------------------------------------------------------------- checks

impl Shell {
    /// (job text, glyph bounds) for every text fully inside its clip.
    fn texts(&self) -> Vec<(String, egui::Rect)> {
        fn visit(s: &egui::Shape, clip: egui::Rect, out: &mut Vec<(String, egui::Rect)>) {
            match s {
                egui::Shape::Text(t) => {
                    let r = t.galley.mesh_bounds.translate(t.pos.to_vec2());
                    if clip.expand(1.0).contains_rect(r) {
                        out.push((t.galley.job.text.clone(), r));
                    }
                }
                egui::Shape::Vec(v) => v.iter().for_each(|s| visit(s, clip, out)),
                _ => {}
            }
        }
        let mut out = vec![];
        for s in &self.output.shapes {
            visit(&s.shape, s.clip_rect, &mut out);
        }
        out
    }
    fn text(&self, text: &str) -> egui::Rect {
        self.texts()
            .into_iter()
            .find(|(t, _)| t == text)
            .map(|(_, r)| r)
            .unwrap_or_else(|| panic!("{text:?} is not visible"))
    }
    /// Bounds of the AccessKit node with this label or value.
    fn node(&self, name: &str) -> egui::Rect {
        let update = self
            .output
            .platform_output
            .accesskit_update
            .as_ref()
            .unwrap();
        let (_, node) = update
            .nodes
            .iter()
            .find(|(_, n)| n.label().or(n.value()) == Some(name))
            .unwrap_or_else(|| panic!("no accessible {name:?}"));
        let b = node.bounds().unwrap();
        egui::Rect::from_min_max(
            egui::pos2(b.x0 as f32, b.y0 as f32),
            egui::pos2(b.x1 as f32, b.y1 as f32),
        )
    }
}

#[test]
fn one_document_bar_fits_the_minimum_window_and_writing_starts_near_the_top() {
    let mut s = Shell::eight(Vec2::new(760.0, 520.0), 1.0);
    s.app.mode = Mode::Write;
    s.settle();
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, s.size);
    let bar: Vec<_> = [
        "Back",
        "Forward",
        "Write",
        "Read",
        "Graph",
        "Pin",
        "History…",
        "Save",
    ]
    .into_iter()
    .map(|name| (name, s.node(name)))
    .collect();
    for (name, rect) in &bar {
        assert!(screen.contains_rect(*rect), "{name} {rect:?}");
        // One band directly under the 40pt toolbar.
        assert!(
            rect.center().y > 40.0 && rect.center().y < 80.0,
            "{name} {rect:?}"
        );
    }
    let lefts: Vec<_> = bar.iter().map(|(_, r)| r.left()).collect();
    assert!(
        lefts.windows(2).all(|w| w[0] < w[1]),
        "left-to-right order {lefts:?}"
    );
    // Write mode shows no duplicate title: the editor's first line is the title.
    // Toolbar slice: the editing toolbar's Top bar sits between them.
    let toolbar = s.node("Undo");
    assert!(
        toolbar.top() > 78.0 && toolbar.bottom() < 120.0,
        "{toolbar:?}"
    );
    let editor = s.node("Note text");
    assert!(editor.top() < 140.0 + toolbar.height() + 9.0, "{editor:?}");
    // Toolbar actions stay in the toolbar.
    for name in ["Search notes (⌘K)", "New note", "Focus"] {
        assert!(s.node(name).bottom() <= 40.5, "{name}");
    }
}

#[test]
fn sidebar_outline_opens_folders_and_reveals_the_current_note() {
    let mut s = Shell::eight(Vec2::new(760.0, 520.0), 1.0);
    let in_sidebar = |s: &Shell, text: &str| -> Vec<egui::Rect> {
        s.texts()
            .into_iter()
            .filter(|(t, r)| t == text && r.right() <= 220.0)
            .map(|(_, r)| r)
            .collect()
    };
    // Folders come first and start closed: the notes inside them are hidden.
    let one = s.text("one");
    let two = s.text("two");
    assert!(one.right() <= 220.0 && two.right() <= 220.0);
    let stride = two.center().y - one.center().y;
    assert!((28.0..=32.0).contains(&stride), "row stride {stride}");
    assert!(in_sidebar(&s, "Reading").is_empty());
    // Activating a folder opens it; its note is indented beneath it.
    s.click("one folder, 1 note");
    let reading = in_sidebar(&s, "Reading");
    assert_eq!(reading.len(), 1);
    assert!(reading[0].left() >= s.text("one").left() && reading[0].top() > one.top());
    // Opening a note elsewhere reveals its folder too.
    s.select("two/Reading.md");
    assert_eq!(in_sidebar(&s, "Reading").len(), 2);
    // Closing a folder hides its notes again; Collapse all closes the rest.
    s.click("one folder, 1 note");
    assert_eq!(in_sidebar(&s, "Reading").len(), 1);
    s.click("Collapse all folders");
    assert!(in_sidebar(&s, "Reading").is_empty());
    // Root notes line up with folder names, past the chevron gutter.
    assert!((s.text("Idea garden").left() - s.text("one").left()).abs() < 1.5);
    // Every top-level note and the footer still fit at the minimum height.
    for title in [
        "Idea garden",
        "Quiet systems",
        "Weekly review",
        "Welcome to Note Lab",
    ] {
        assert!(s.text(title).bottom() < 470.0, "{title}");
    }
    for name in ["Open folder…", "New notebook…"] {
        assert!(s.text(name).bottom() < 496.0, "{name}");
    }
}

#[test]
fn small_graph_keeps_every_note_and_gives_the_linked_notes_a_useful_scale() {
    let mut s = Shell::eight(Vec2::new(1280.0, 850.0), 1.0);
    s.app.mode = Mode::Map;
    s.settle_graph();
    let canvas = s
        .output
        .shapes
        .iter()
        .find_map(|c| match &c.shape {
            egui::Shape::Vec(v) => v.iter().find_map(|s| match s {
                egui::Shape::Rect(r) if r.fill == theme::canvas() => Some(r.rect),
                _ => None,
            }),
            _ => None,
        })
        .expect("graph paper");
    let on_paper = |line: &str| {
        s.texts()
            .into_iter()
            .find(|(t, r)| {
                (t == line || t.starts_with(&format!("{line}\n"))) && canvas.contains_rect(*r)
            })
            .map(|(_, r)| r)
            .unwrap_or_else(|| panic!("{line:?} is not labelled on the graph"))
    };
    let linked = [
        "Welcome to Note Lab",
        "Weekly review",
        "Reading notes",
        "Idea garden",
        "Quiet systems",
    ];
    // Graph slice redesign: labels are titles only (the card and hover show
    // paths), so both "Reading" notes are labelled "Reading".
    let satellites = ["Reference maps", "Reading"];
    for label in linked.iter().chain(&satellites) {
        on_paper(label);
    }
    // (Each label is drawn over a thin halo of copies; count places.)
    let mut readings: Vec<egui::Pos2> = vec![];
    for (t, r) in s.texts() {
        if t == "Reading"
            && canvas.contains_rect(r)
            && readings.iter().all(|c| c.distance(r.center()) > 3.0)
        {
            readings.push(r.center());
        }
    }
    assert_eq!(readings.len(), 2, "both notes titled Reading are labelled");
    let group = linked
        .iter()
        .map(|l| on_paper(l))
        .reduce(|a, b| a.union(b))
        .unwrap();
    assert!(
        group.width() > canvas.width() * 0.2 && group.height() > canvas.height() * 0.2,
        "linked notes occupy {group:?} of {canvas:?}"
    );
    // The selected note's card names it, its path and its links.
    s.text("Welcome.md");
    s.text("1 incoming, 2 outgoing links");
    s.text("8 notes    9 links");
}

#[test]
fn sidebar_hints_name_the_folder_and_the_path_only_when_names_differ() {
    let shared: HashSet<String> = ["reading".to_owned()].into();
    let note = |path: &str, text: &str| Note::new(path.into(), path.into(), text.into());
    let hint = |path: &str, text: &str| aside(&note(path, text), &shared);
    assert_eq!(
        hint("one/Reading.md", "# Reading\n").as_deref(),
        Some("one")
    );
    assert_eq!(
        hint("Reading.md", "# Reading\n").as_deref(),
        Some("Top level")
    );
    assert_eq!(
        hint("Notes/a.md", "# Reading\n").as_deref(),
        Some("Notes/a")
    );
    assert_eq!(
        hint("Inbox/Idea 01.md", "# A loose thought\n").as_deref(),
        Some("Inbox")
    );
    assert_eq!(hint("Welcome.md", "# Welcome\n"), None);
}

/// Save Welcome.md twice so History has two earlier copies to show.
fn with_history(dir: &Path) {
    let vault = Vault::open(dir).unwrap();
    for line in ["A first revision.", "A second revision."] {
        let note = vault
            .snapshot()
            .unwrap()
            .notes
            .into_iter()
            .find(|n| n.path == "Welcome.md")
            .unwrap();
        let text = format!("{}\n{line}\n", note.text);
        vault
            .save_and_snapshot(&note.id, &note.revision, &text)
            .unwrap();
    }
}

#[test]
#[ignore = "writes dialog screenshots; set NOTE_LAB_SHOTS to an output folder"]
fn render_dialog_shots() {
    let Some(out) = std::env::var_os("NOTE_LAB_SHOTS").map(PathBuf::from) else {
        return;
    };
    fs::create_dir_all(&out).unwrap();
    for (name, size, ppp) in [
        ("wide", Vec2::new(1280.0, 850.0), 1.0),
        ("small", Vec2::new(760.0, 520.0), 2.0),
    ] {
        let shot = |s: &mut Shell, what: &str| s.shoot(&out.join(format!("{name}-{what}.png")));
        let mut s = Shell::welcome(size, ppp);
        shot(&mut s, "welcome");
        s.app.new_notebook = Some(NewNotebook::default());
        s.settle();
        shot(&mut s, "new-notebook");

        let mut s = Shell::eight(size, ppp);
        s.app.search_open = true;
        s.app.search_focus = true;
        s.app.query = "rea".into();
        s.settle();
        shot(&mut s, "search");
        s.app.search_open = false;
        s.app.show_new(None, None, None);
        s.settle();
        shot(&mut s, "new-note");
        s.app.new_note = None;
        s.settle();
        s.app.reload_note = s.app.current.clone();
        s.settle();
        shot(&mut s, "reload");
        s.app.reload_note = None;
        let id = s.app.current.clone().unwrap();
        s.app
            .buffers
            .get_mut(&id)
            .unwrap()
            .text
            .push_str("\nUnsaved line.\n");
        s.app.leave = Some(Destination::Quit);
        s.settle();
        shot(&mut s, "leave");
        s.app.leave = None;
        s.frame(vec![key(egui::Key::P, true)]);
        s.settle();
        shot(&mut s, "palette");
        s.frame(vec![key(egui::Key::Escape, false)]);
        s.app.mode = Mode::Map;
        s.settle_graph();
        s.click("Controls");
        shot(&mut s, "graph-controls");

        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        let dir = tempfile::tempdir_in(root.join(".test-work")).unwrap();
        for entry in fs::read_dir(root.join("sample-vault")).unwrap() {
            let path = entry.unwrap().path();
            if path.extension().is_some_and(|e| e == "md") {
                fs::copy(&path, dir.path().join(path.file_name().unwrap())).unwrap();
            }
        }
        with_history(dir.path());
        let mut s = Shell::open(dir, size, ppp);
        s.app.show_history(&s.ctx.clone());
        s.wait_idle();
        shot(&mut s, "history");
        s.app.pin_manager = true;
        s.app.history = None;
        s.settle();
        shot(&mut s, "pins-empty");
        s.app.pin_manager = false;
        s.app.notice = Some("Created notebook at ~/Notes/Field notes.".into());
        s.settle();
        shot(&mut s, "notice");

        // Five real pins from the 37-note review notebook (copied).
        if let Some(fixture) = std::env::var_os("NOTE_LAB_SHOTS_FIXTURE").map(PathBuf::from) {
            let dir = tempfile::tempdir_in(root.join(".test-work")).unwrap();
            copy_tree(&fixture, dir.path());
            let mut s = Shell::open(dir, size, ppp);
            s.app.pin_manager = true;
            s.settle();
            shot(&mut s, "pins");
        }
    }
}

fn copy_tree(from: &Path, to: &Path) {
    for entry in fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            fs::create_dir_all(&target).unwrap();
            copy_tree(&entry.path(), &target);
        } else {
            fs::copy(entry.path(), target).unwrap();
        }
    }
}

fn key(key: egui::Key, command: bool) -> egui::Event {
    egui::Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: if command {
            egui::Modifiers {
                mac_cmd: true,
                command: true,
                ..Default::default()
            }
        } else {
            egui::Modifiers::NONE
        },
    }
}

#[test]
fn command_palette_runs_actions_by_name_and_explains_unavailable_ones() {
    let mut s = Shell::eight(Vec2::new(760.0, 520.0), 1.0);
    let showing = |s: &Shell, text: &str| s.texts().iter().any(|(t, _)| t == text);
    s.frame(vec![key(egui::Key::P, true)]);
    s.settle();
    assert!(showing(&s, "Command palette"));
    // Actions that cannot run stay listed, with the reason.
    assert!(showing(&s, "Save this note") && showing(&s, "Nothing new to save"));
    assert!(showing(&s, "This view is already showing"));
    // The whole dialog fits the minimum window; the list scrolls inside it.
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, s.size);
    assert!(screen.contains_rect(s.text("Up/Down to choose  ·  Return to run  ·  Esc to close")));
    assert!(!showing(&s, "Collapse all folders"));
    s.frame(vec![egui::Event::Text("collapse".into())]);
    s.settle();
    assert!(screen.contains_rect(s.text("Collapse all folders")));
    s.frame(vec![key(egui::Key::Escape, false)]);
    s.frame(vec![key(egui::Key::P, true)]);
    s.settle();
    // Typing narrows the list; Return runs the chosen action.
    s.frame(vec![egui::Event::Text("graph".into())]);
    s.settle();
    assert!(showing(&s, "Show Graph view") && !showing(&s, "Collapse all folders"));
    s.frame(vec![key(egui::Key::Enter, false)]);
    s.settle();
    assert_eq!(s.app.mode, Mode::Map);
    assert!(!showing(&s, "Command palette"));
    // Arrows choose; Return on an unavailable action keeps the palette open.
    // (Workflow slice: the command just run now leads the list, so Save is
    // one further down.)
    s.frame(vec![key(egui::Key::P, true)]);
    s.settle();
    assert!(s.node("Show Graph view").top() < s.node("Search notes").top());
    s.frame(vec![key(egui::Key::ArrowDown, false)]);
    s.frame(vec![key(egui::Key::ArrowDown, false)]);
    s.frame(vec![key(egui::Key::ArrowDown, false)]);
    s.frame(vec![key(egui::Key::Enter, false)]);
    s.settle();
    assert!(
        showing(&s, "Command palette"),
        "Save is unavailable, so nothing ran"
    );
    // Esc closes without running anything.
    s.frame(vec![key(egui::Key::Escape, false)]);
    s.settle();
    assert!(!showing(&s, "Command palette"));
    assert_eq!(s.app.mode, Mode::Map);
    // A second action by name.
    s.frame(vec![key(egui::Key::P, true)]);
    s.settle();
    s.frame(vec![egui::Event::Text("focus".into())]);
    s.frame(vec![key(egui::Key::Enter, false)]);
    s.settle();
    assert!(s.app.focus);
}

#[test]
fn outline_lists_headings_and_jumps_to_them_in_read_view() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let dir = tempfile::tempdir_in(root.join(".test-work")).unwrap();
    let filler = "A paragraph that takes some room on the page. ".repeat(6);
    let mut text = String::from("# Long reading\n\n");
    for section in ["Early part", "Middle part", "Target heading"] {
        text.push_str(&format!("## {section}\n\n"));
        for _ in 0..12 {
            text.push_str(&format!("{filler}\n\n"));
        }
    }
    text.push_str("### Detail under the target\n\nShort.\n");
    fs::write(dir.path().join("Welcome.md"), &text).unwrap();
    let mut s = Shell::open(dir, Vec2::new(1280.0, 850.0), 1.0);
    s.app.mode = Mode::Read;
    s.settle();
    let rail = |s: &Shell, t: &str| {
        s.texts()
            .into_iter()
            .any(|(text, r)| text == t && r.left() > 1000.0)
    };
    assert!(rail(&s, "On this page"));
    for heading in [
        "Long reading",
        "Early part",
        "Target heading",
        "Detail under the target",
    ] {
        assert!(rail(&s, heading), "{heading} in the outline");
    }
    // Deeper headings are indented under their parents.
    let x = |s: &Shell, t: &str| {
        s.texts()
            .into_iter()
            .find(|(text, r)| text == t && r.left() > 1000.0)
            .unwrap()
            .1
            .left()
    };
    assert!(x(&s, "Detail under the target") > x(&s, "Target heading"));
    // The target starts far below the fold; the outline jumps to it.
    let in_document = |s: &Shell, t: &str| {
        s.texts()
            .into_iter()
            .find(|(text, r)| text == t && r.left() < 1000.0 && r.left() > 220.0)
            .map(|(_, r)| r)
    };
    assert!(in_document(&s, "Target heading").is_none());
    s.click("Go to heading Target heading");
    s.settle();
    assert_eq!(s.app.mode, Mode::Read);
    let target = in_document(&s, "Target heading").expect("scrolled into view");
    assert!(target.top() < 400.0, "{target:?}");
    // Editing the note updates the outline.
    let id = s.app.current.clone().unwrap();
    s.app
        .buffers
        .get_mut(&id)
        .unwrap()
        .text
        .push_str("\n## Added later\n");
    s.settle();
    assert!(rail(&s, "Added later"));
}

/// Whether the editor's heading mark is folded (Live Preview) right now.
fn heading_mark_folded(s: &Shell) -> bool {
    fn visit(shape: &egui::Shape, out: &mut Option<bool>) {
        match shape {
            egui::Shape::Text(t) if t.galley.job.text.starts_with("# Welcome") => {
                let job = &t.galley.job;
                *out = job
                    .sections
                    .iter()
                    .find(|sec| &job.text[sec.byte_range.clone()] == "# ")
                    .map(|sec| sec.format.color == Color32::TRANSPARENT);
            }
            egui::Shape::Vec(v) => v.iter().for_each(|s| visit(s, out)),
            _ => {}
        }
    }
    let mut out = None;
    for s in &s.output.shapes {
        visit(&s.shape, &mut out);
    }
    out.expect("the editor shows Welcome.md")
}

#[test]
fn notices_float_above_the_status_bar_and_source_mode_shows_every_mark() {
    let mut s = Shell::eight(Vec2::new(760.0, 520.0), 1.0);
    s.app.mode = Mode::Write;
    s.settle();
    let bar = s.node("Write");
    let message = "Created notebook at ~/Notes/Field notes.";
    s.app.notice = Some(message.into());
    s.settle();
    // The notice floats: the document bar does not move.
    assert_eq!(s.node("Write"), bar);
    let card = s.text(message);
    assert!(card.left() > 300.0 && card.right() <= 760.0, "{card:?}");
    assert!(
        card.bottom() <= 520.0 - 24.0,
        "above the status bar: {card:?}"
    );
    s.click("Dismiss");
    assert!(s.app.notice.is_none());
    // Live Preview folds the heading mark; Source mode shows every mark.
    assert!(heading_mark_folded(&s));
    s.click("Source mode");
    assert!(!heading_mark_folded(&s));
    s.click("Source mode");
    assert!(heading_mark_folded(&s));
}

/// WCAG contrast ratio between two opaque colors.
fn contrast(a: Color32, b: Color32) -> f32 {
    fn luminance(c: Color32) -> f32 {
        let channel = |v: u8| {
            let v = f32::from(v) / 255.0;
            if v <= 0.03928 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * channel(c.r()) + 0.7152 * channel(c.g()) + 0.0722 * channel(c.b())
    }
    let (x, y) = (luminance(a), luminance(b));
    (x.max(y) + 0.05) / (x.min(y) + 0.05)
}

#[test]
fn both_appearances_keep_text_readable_and_light_is_unchanged() {
    // Light mode keeps the original palette exactly.
    theme::set_dark(false);
    assert_eq!(theme::paper(), Color32::from_rgb(251, 252, 254));
    assert_eq!(theme::ink(), Color32::from_rgb(26, 42, 63));
    assert_eq!(theme::blue(), Color32::from_rgb(51, 85, 204));
    assert_eq!(theme::surface(), Color32::WHITE);
    for dark in [false, true] {
        theme::set_dark(dark);
        let grounds = [
            theme::paper(),
            theme::nav(),
            theme::surface(),
            theme::rail(),
            theme::canvas(),
        ];
        for ground in grounds {
            assert!(contrast(theme::ink(), ground) >= 7.0, "ink, dark={dark}");
            assert!(
                contrast(theme::muted(), ground) >= 4.5,
                "muted, dark={dark}"
            );
            assert!(
                contrast(theme::blue(), ground) >= 4.5,
                "accent, dark={dark}"
            );
            assert!(contrast(theme::red(), ground) >= 4.5, "red, dark={dark}");
        }
        assert!(contrast(Color32::WHITE, theme::accent_fill()) >= 4.5);
        assert!(contrast(theme::muted_on_fill(), theme::selected()) >= 4.5);
        assert!(contrast(theme::blue(), theme::selected()) >= 3.0);
        assert!(contrast(theme::saved(), theme::nav()) >= 4.5);
        assert!(contrast(theme::unsaved(), theme::nav()) >= 4.5);
    }
    theme::set_dark(false);
}

#[test]
fn the_window_follows_the_system_appearance_live() {
    let mut s = Shell::eight(Vec2::new(760.0, 520.0), 1.0);
    assert!(
        !theme::dark(),
        "unknown system appearance falls back to light"
    );
    s.ctx.set_theme(egui::Theme::Dark);
    s.settle();
    assert!(theme::dark());
    assert_eq!(s.ctx.style().visuals.panel_fill, theme::paper());
    assert!(
        contrast(
            s.ctx.style().visuals.override_text_color.unwrap(),
            theme::paper()
        ) >= 7.0
    );
    s.ctx.set_theme(egui::Theme::Light);
    s.settle();
    assert!(!theme::dark());
    assert_eq!(
        s.ctx.style().visuals.panel_fill,
        Color32::from_rgb(251, 252, 254)
    );
}

#[test]
fn formatting_shortcuts_and_palette_edit_the_note_as_undoable_steps() {
    use egui::text::{CCursor, CCursorRange};
    let mut s = Shell::eight(Vec2::new(1280.0, 850.0), 1.0);
    s.app.mode = Mode::Write;
    s.app.editor_focus = true;
    s.settle();
    let id = s.app.current.clone().unwrap();
    let editor = super::super::link_editor::editor_id(&id);
    let select = |s: &mut Shell, from: usize, to: usize| {
        let mut state = egui::text_edit::TextEditState::load(&s.ctx, editor).unwrap();
        state.cursor.set_char_range(Some(CCursorRange::two(
            CCursor::new(from),
            CCursor::new(to),
        )));
        state.store(&s.ctx, editor);
    };
    let text = |s: &Shell| s.app.buffers[&id].text.clone();
    let original = text(&s);
    assert!(original.starts_with("# Welcome to Note Lab\n"));
    // ⌘B wraps the selected word; the note is now unsaved.
    select(&mut s, 2, 9);
    s.frame(vec![key(egui::Key::B, true)]);
    s.settle();
    assert!(
        text(&s).starts_with("# **Welcome** to Note Lab\n"),
        "{:?}",
        &text(&s)[..30]
    );
    assert!(s.app.buffers[&id].dirty());
    // One ⌘Z restores the exact text.
    s.frame(vec![key(egui::Key::Z, true)]);
    s.settle();
    assert_eq!(text(&s), original);
    // ⌘2 changes the heading level of the caret's line.
    select(&mut s, 3, 3);
    s.frame(vec![key(egui::Key::Num2, true)]);
    s.settle();
    assert!(text(&s).starts_with("## Welcome to Note Lab\n"));
    // The palette runs a list command on the same selection.
    s.frame(vec![key(egui::Key::P, true)]);
    s.settle();
    s.frame(vec![egui::Event::Text("checklist".into())]);
    s.frame(vec![key(egui::Key::Enter, false)]);
    s.settle();
    assert!(
        text(&s).starts_with("- [ ] ## Welcome"),
        "{:?}",
        &text(&s)[..30]
    );
}

#[test]
fn find_highlights_steps_and_replaces_as_one_undoable_edit() {
    let mut s = Shell::eight(Vec2::new(1280.0, 850.0), 1.0);
    s.app.mode = Mode::Write;
    s.app.editor_focus = true;
    s.settle();
    let id = s.app.current.clone().unwrap();
    let original = s.app.buffers[&id].text.clone();
    let expected = super::super::find::matches(&original, "note").len();
    assert!(expected >= 3);
    // ⌘F opens the bar with its field focused; typing counts the matches.
    s.frame(vec![key(egui::Key::F, true)]);
    s.settle();
    s.frame(vec![egui::Event::Text("note".into())]);
    s.settle();
    assert!(s
        .texts()
        .iter()
        .any(|(t, _)| t == &format!("1 of {expected}")));
    // Return steps to the next match.
    s.frame(vec![key(egui::Key::Enter, false)]);
    s.settle();
    assert!(s
        .texts()
        .iter()
        .any(|(t, _)| t == &format!("2 of {expected}")));
    // The editor's styling paints the matches (a background on each).
    let painted = s
        .output
        .shapes
        .iter()
        .filter_map(|c| match &c.shape {
            egui::Shape::Text(t) if t.galley.job.text == original => Some(t.galley.job.clone()),
            _ => None,
        })
        .next()
        .expect("editor galley");
    let marked = painted
        .sections
        .iter()
        .filter(|sec| sec.format.background != Color32::TRANSPARENT)
        .filter(|sec| painted.text[sec.byte_range.clone()].eq_ignore_ascii_case("note"))
        .count();
    assert_eq!(marked, expected);
    // Replace all replaces every counted match in one undoable step.
    s.click("Replace…");
    s.frame(vec![key(egui::Key::Tab, false)]);
    s.app.mode = Mode::Write;
    {
        let mut find = super::super::find::state(&s.ctx);
        find.replacement = "page".into();
        s.ctx
            .data_mut(|d| d.insert_temp(egui::Id::new("note_find_bar"), find));
    }
    s.settle();
    s.click("Replace all");
    let replaced = s.app.buffers[&id].text.clone();
    assert_eq!(super::super::find::matches(&replaced, "note").len(), 0);
    assert_eq!(
        super::super::find::matches(&replaced, "page").len(),
        expected + super::super::find::matches(&original, "page").len()
    );
    // One ⌘Z (with the editor focused) restores the exact text.
    s.ctx
        .memory_mut(|m| m.request_focus(super::super::link_editor::editor_id(&id)));
    s.settle();
    s.frame(vec![key(egui::Key::Z, true)]);
    s.settle();
    assert_eq!(s.app.buffers[&id].text, original);
}

#[test]
fn palette_view_controls_change_appearance_sidebars_and_text_width() {
    let mut s = Shell::eight(Vec2::new(1280.0, 850.0), 1.0);
    s.app.mode = Mode::Write;
    s.settle();
    let run = |s: &mut Shell, query: &str| {
        s.frame(vec![key(egui::Key::P, true)]);
        s.settle();
        s.frame(vec![egui::Event::Text(query.into())]);
        s.frame(vec![key(egui::Key::Enter, false)]);
        s.settle();
    };
    run(&mut s, "dark appearance");
    assert!(theme::dark());
    run(&mut s, "light appearance");
    assert!(!theme::dark());
    let in_sidebar = |s: &Shell| {
        s.texts()
            .iter()
            .any(|(t, r)| t == "Idea garden" && r.right() <= 230.0)
    };
    assert!(in_sidebar(&s));
    run(&mut s, "hide the notes sidebar");
    assert!(!in_sidebar(&s));
    run(&mut s, "show the notes sidebar");
    assert!(in_sidebar(&s));
    // With the rail hidden the column is wider than the reading limit.
    run(&mut s, "hide the connections rail");
    let editor = s.node("Note text").width();
    run(&mut s, "full width");
    assert!(s.node("Note text").width() > editor + 100.0);
}

#[test]
fn rename_and_trash_from_the_palette_keep_links_and_files_safe() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let dir = tempfile::tempdir_in(root.join(".test-work")).unwrap();
    let welcome = "# Welcome\n\nSee [the garden](Idea%20garden.md) and [[Idea garden]].\n";
    fs::write(dir.path().join("Welcome.md"), welcome).unwrap();
    fs::write(
        dir.path().join("Idea garden.md"),
        "# Idea garden\n\nSeeds.\n",
    )
    .unwrap();
    fs::create_dir(dir.path().join("Archive")).unwrap();
    let base = dir.path().to_path_buf();
    let mut s = Shell::open(dir, Vec2::new(1280.0, 850.0), 1.0);
    s.settle();
    let garden = s
        .app
        .snapshot
        .as_ref()
        .unwrap()
        .notes
        .iter()
        .find(|n| n.path == "Idea garden.md")
        .unwrap()
        .id
        .clone();
    s.app.select(&garden);
    s.settle();
    let run = |s: &mut Shell, query: &str| {
        s.frame(vec![key(egui::Key::P, true)]);
        s.settle();
        s.frame(vec![egui::Event::Text(query.into())]);
        s.frame(vec![key(egui::Key::Enter, false)]);
        s.settle();
    };
    run(&mut s, "rename or move");
    assert!(s.texts().iter().any(|(t, _)| t == "Rename or move"));
    assert!(s
        .texts()
        .iter()
        .any(|(t, _)| t.starts_with("2 links in 1 note point here")));
    s.frame(vec![key(egui::Key::A, true)]);
    s.frame(vec![egui::Event::Text("Archive/Garden".into())]);
    s.settle();
    s.click("Rename");
    s.wait_idle();
    assert!(base.join("Archive/Garden.md").exists());
    assert!(!base.join("Idea garden.md").exists());
    // The path link is rewritten; the title link still resolves as written.
    assert_eq!(
        fs::read_to_string(base.join("Welcome.md")).unwrap(),
        "# Welcome\n\nSee [the garden](Archive/Garden.md) and [[Idea garden]].\n"
    );
    assert_eq!(s.app.current.as_deref(), Some(garden.as_str()));
    assert_eq!(s.app.buffers[&garden].path, "Archive/Garden.md");
    let notice = s.app.notice.clone().unwrap_or_default();
    assert!(notice.contains("Updated 1 link in 1 note"), "{notice}");
    // Trash keeps the bytes inside the notebook and leaves the note.
    run(&mut s, "move this note to the trash");
    assert!(s
        .texts()
        .iter()
        .any(|(t, _)| t == "Move this note to the trash"));
    s.click("Move to trash");
    s.wait_idle();
    assert!(!base.join("Archive/Garden.md").exists());
    let trash: Vec<_> = walk(&base.join(".note-lab/trash"));
    assert_eq!(trash.len(), 1, "{trash:?}");
    assert_eq!(
        fs::read_to_string(&trash[0]).unwrap(),
        "# Idea garden\n\nSeeds.\n"
    );
    assert_ne!(s.app.current.as_deref(), Some(garden.as_str()));
    assert!(!s.app.buffers.contains_key(&garden));
}

fn walk(dir: &std::path::Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
        let path = entry.path();
        if path.is_dir() {
            out.extend(walk(&path));
        } else {
            out.push(path);
        }
    }
    out
}

#[test]
fn tags_view_counts_notes_and_hash_completion_inserts_one_undoable_tag() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let dir = tempfile::tempdir_in(root.join(".test-work")).unwrap();
    let welcome = "# Welcome\n\nStart here #work and #reading.\n";
    fs::write(dir.path().join("Welcome.md"), welcome).unwrap();
    fs::write(dir.path().join("Other.md"), "# Other\n\n#work/q1 plans.\n").unwrap();
    let mut s = Shell::open(dir, Vec2::new(1280.0, 850.0), 1.0);
    s.settle();
    s.frame(vec![key(egui::Key::P, true)]);
    s.settle();
    s.frame(vec![egui::Event::Text("show tags".into())]);
    s.frame(vec![key(egui::Key::Enter, false)]);
    s.settle();
    // Parents count their nested tags' notes; children wait until opened.
    s.node("#work tag, 2 notes");
    s.node("#reading tag, 1 note");
    assert!(!s.texts().iter().any(|(t, _)| t == "#q1"));
    s.click("#work tag, 2 notes");
    s.settle();
    // Nested tags come first, then the notes tagged exactly #work.
    let nested = s.node("#q1 tag, 1 note");
    let direct = s.node("Welcome\nWelcome.md");
    assert!(nested.top() < direct.top());
    assert!(!s.texts().iter().any(|(t, _)| t == "Other"));
    s.click("#q1 tag, 1 note");
    s.settle();
    s.node("Other\nOther.md");
    // Typing # and a few letters offers the notebook's tags.
    let id = s.app.current.clone().unwrap();
    s.app.mode = Mode::Write;
    s.app.editor_focus = true;
    s.settle();
    let editor = super::super::link_editor::editor_id(&id);
    let mut state = egui::text_edit::TextEditState::load(&s.ctx, editor).unwrap_or_default();
    let end = egui::text::CCursor::new(welcome.chars().count());
    state
        .cursor
        .set_char_range(Some(egui::text::CCursorRange::one(end)));
    state.store(&s.ctx, editor);
    s.frame(vec![egui::Event::Text("More #wo".into())]);
    s.settle();
    assert!(
        s.texts().iter().any(|(t, _)| t == "#work   2"),
        "{:?}",
        s.texts()
    );
    s.frame(vec![key(egui::Key::Enter, false)]);
    s.settle();
    assert_eq!(s.app.buffers[&id].text, format!("{welcome}More #work "));
    s.frame(vec![key(egui::Key::Z, true)]);
    s.settle();
    assert_eq!(s.app.buffers[&id].text, format!("{welcome}More #wo"));
}

#[test]
fn daily_notes_templates_and_duplicates_run_from_the_palette() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let dir = tempfile::tempdir_in(root.join(".test-work")).unwrap();
    let base = dir.path().to_path_buf();
    fs::write(base.join("Welcome.md"), "# Welcome\n\nHello.\n").unwrap();
    fs::create_dir_all(base.join("Templates")).unwrap();
    fs::create_dir_all(base.join("Journal")).unwrap();
    fs::write(
        base.join("Templates/Daily.md"),
        "# {{date}}\n\nPlans for {{title}}.\n",
    )
    .unwrap();
    fs::write(base.join("Templates/Meeting.md"), "## Meeting {{date}}\n").unwrap();
    fs::write(base.join("Journal/2020-01-01.md"), "# Old day\n").unwrap();
    let mut s = Shell::open(dir, Vec2::new(1280.0, 850.0), 1.0);
    s.settle();
    let run = |s: &mut Shell, query: &str| {
        s.frame(vec![key(egui::Key::P, true)]);
        s.settle();
        s.frame(vec![egui::Event::Text(query.into())]);
        s.frame(vec![key(egui::Key::Enter, false)]);
        s.wait_idle();
    };
    let today = crate::dates::now().0.to_string();
    run(&mut s, "today's daily note");
    let made = base.join(format!("Journal/{today}.md"));
    assert_eq!(
        fs::read_to_string(&made).unwrap(),
        format!("# {today}\n\nPlans for {today}.\n")
    );
    let path_of = |s: &Shell| {
        let id = s.app.current.clone().unwrap();
        s.app.buffers[&id].path.clone()
    };
    assert_eq!(path_of(&s), format!("Journal/{today}.md"));
    assert_eq!(s.app.mode, Mode::Write);
    // Running it again opens the same note rather than another file.
    run(&mut s, "today's daily note");
    assert_eq!(walk(&base.join("Journal")).len(), 2);
    run(&mut s, "previous daily note");
    assert_eq!(path_of(&s), "Journal/2020-01-01.md");
    run(&mut s, "duplicate this note");
    assert_eq!(
        fs::read_to_string(base.join("Journal/2020-01-01 2.md")).unwrap(),
        "# Old day\n"
    );
    assert_eq!(path_of(&s), "Journal/2020-01-01 2.md");
    // A template is inserted at the caret, filled in.
    let id = s.app.current.clone().unwrap();
    let editor = super::super::link_editor::editor_id(&id);
    let mut state = egui::text_edit::TextEditState::load(&s.ctx, editor).unwrap_or_default();
    let end = egui::text::CCursor::new("# Old day\n".chars().count());
    state
        .cursor
        .set_char_range(Some(egui::text::CCursorRange::one(end)));
    state.store(&s.ctx, editor);
    run(&mut s, "insert template meeting");
    assert_eq!(
        s.app.buffers[&id].text,
        format!("# Old day\n## Meeting {today}\n")
    );
}

#[test]
fn link_previews_show_the_target_and_mentions_become_verified_links() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let dir = tempfile::tempdir_in(root.join(".test-work")).unwrap();
    let base = dir.path().to_path_buf();
    fs::write(
        base.join("Welcome.md"),
        "# Welcome\n\nSee [[Idea garden]] for seeds.\n",
    )
    .unwrap();
    fs::write(
        base.join("Idea garden.md"),
        "# Idea garden\n\nSeeds grow here.\n\n## Later\n\nMore.\n",
    )
    .unwrap();
    fs::write(
        base.join("Notes.md"),
        "# Notes\n\nMy idea garden is growing.\n",
    )
    .unwrap();
    let mut s = Shell::open(dir, Vec2::new(1280.0, 850.0), 1.0);
    s.app.mode = Mode::Read;
    s.settle();
    // Resting on the link in the note shows the linked note's opening text.
    let at = s
        .texts()
        .into_iter()
        .find(|(t, r)| t == "Idea garden" && r.left() > 240.0 && r.right() < 1000.0)
        .map(|(_, r)| r.center())
        .unwrap();
    s.frame(vec![egui::Event::PointerMoved(at)]);
    let previewing = |s: &Shell| {
        s.texts()
            .iter()
            .any(|(t, _)| t.starts_with("Seeds grow here.\n\nLater"))
    };
    assert!(!previewing(&s));
    for _ in 0..6 {
        s.frame(vec![]);
    }
    assert!(previewing(&s), "{:?}", s.texts());
    assert!(s.texts().iter().any(|(t, _)| t == "Idea garden.md"));
    s.frame(vec![egui::Event::PointerMoved(egui::pos2(5.0, 5.0))]);
    s.settle();
    assert!(!previewing(&s));
    // The garden's Connections list the unlinked mention; Link makes it a link.
    let garden = s
        .app
        .snapshot
        .as_ref()
        .unwrap()
        .notes
        .iter()
        .find(|n| n.path == "Idea garden.md")
        .unwrap()
        .id
        .clone();
    s.app.select(&garden);
    s.settle();
    assert!(s.texts().iter().any(|(t, _)| t == "Mentioned in"));
    assert!(s
        .texts()
        .iter()
        .any(|(t, _)| t == "My idea garden is growing."));
    s.click("Link");
    s.wait_idle();
    assert_eq!(
        fs::read_to_string(base.join("Notes.md")).unwrap(),
        "# Notes\n\nMy [[Idea garden|idea garden]] is growing.\n"
    );
    let incoming = s
        .app
        .snapshot
        .as_ref()
        .unwrap()
        .neighbors(&garden, true)
        .unwrap()
        .len();
    assert_eq!(incoming, 2);
    assert!(s
        .texts()
        .iter()
        .any(|(t, _)| t == "No other note names this one without linking it."));
}

#[test]
fn tabs_open_switch_and_close_and_a_selection_becomes_its_own_note() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let dir = tempfile::tempdir_in(root.join(".test-work")).unwrap();
    let base = dir.path().to_path_buf();
    fs::write(
        base.join("Welcome.md"),
        "# Welcome\n\nIntro.\n\nGarden ideas\nGrow beans.\n",
    )
    .unwrap();
    fs::write(base.join("Second.md"), "# Second\n\nMore.\n").unwrap();
    fs::write(base.join("Third.md"), "# Third\n\nEven more.\n").unwrap();
    let mut s = Shell::open(dir, Vec2::new(1280.0, 850.0), 1.0);
    s.settle();
    let id_of = |s: &Shell, path: &str| {
        s.app
            .snapshot
            .as_ref()
            .unwrap()
            .notes
            .iter()
            .find(|n| n.path == path)
            .unwrap()
            .id
            .clone()
    };
    let (welcome, second, third) = (
        id_of(&s, "Welcome.md"),
        id_of(&s, "Second.md"),
        id_of(&s, "Third.md"),
    );
    // One tab: no strip. A middle click in the sidebar opens a second tab
    // (files slice: ⌘-click now adds to the tree's selection).
    assert!(!s.texts().iter().any(|(t, _)| t == "Welcome tab"));
    let row = s.node("Second\nSecond.md").center();
    s.frame(vec![egui::Event::PointerMoved(row)]);
    for pressed in [true, false] {
        s.frame(vec![egui::Event::PointerButton {
            pos: row,
            button: egui::PointerButton::Middle,
            pressed,
            modifiers: egui::Modifiers::NONE,
        }]);
    }
    s.settle();
    assert_eq!(s.app.current.as_deref(), Some(second.as_str()));
    s.node("Welcome tab");
    s.node("Second tab");
    // Opening a note from the sidebar replaces the active tab's note.
    s.click("Third\nThird.md");
    s.settle();
    assert_eq!(
        super::super::tabs::load(&s.ctx).ids,
        [welcome.clone(), third.clone()]
    );
    // Control-Tab moves between tabs; ⌘W closes the active one.
    s.frame(vec![egui::Event::Key {
        key: egui::Key::Tab,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::CTRL,
    }]);
    s.settle();
    assert_eq!(s.app.current.as_deref(), Some(welcome.as_str()));
    s.frame(vec![key(egui::Key::W, true)]);
    s.settle();
    assert_eq!(super::super::tabs::load(&s.ctx).ids, [third.clone()]);
    assert_eq!(s.app.current.as_deref(), Some(third.as_str()));
    // Extract: the selected lines become a note, replaced by a link to it.
    s.app.select(&welcome);
    s.app.mode = Mode::Write;
    s.app.editor_focus = true;
    s.settle();
    let text = s.app.buffers[&welcome].text.clone();
    let start = text.find("Garden ideas").unwrap();
    let editor = super::super::link_editor::editor_id(&welcome);
    let mut state = egui::text_edit::TextEditState::load(&s.ctx, editor).unwrap_or_default();
    state
        .cursor
        .set_char_range(Some(egui::text::CCursorRange::two(
            egui::text::CCursor::new(text[..start].chars().count()),
            egui::text::CCursor::new(text.trim_end().chars().count()),
        )));
    state.store(&s.ctx, editor);
    s.frame(vec![key(egui::Key::P, true)]);
    s.settle();
    s.frame(vec![egui::Event::Text("extract selection".into())]);
    s.frame(vec![key(egui::Key::Enter, false)]);
    s.wait_idle();
    assert_eq!(
        fs::read_to_string(base.join("Garden ideas.md")).unwrap(),
        "# Garden ideas\n\nGarden ideas\nGrow beans."
    );
    assert_eq!(s.app.current.as_deref(), Some(welcome.as_str()));
    assert_eq!(
        s.app.buffers[&welcome].text,
        "# Welcome\n\nIntro.\n\n[[Garden ideas]]\n"
    );
    // One undo puts the selection back.
    s.frame(vec![key(egui::Key::Z, true)]);
    s.settle();
    assert_eq!(s.app.buffers[&welcome].text, text);
    // A unique note is named by the time; a random note is another note.
    s.frame(vec![key(egui::Key::P, true)]);
    s.settle();
    s.frame(vec![egui::Event::Text("new unique note".into())]);
    s.frame(vec![key(egui::Key::Enter, false)]);
    s.wait_idle();
    let unique = s.app.buffers[s.app.current.as_ref().unwrap()].path.clone();
    assert!(
        unique.len() == "202701010000.md".len()
            && unique.chars().take(12).all(|c| c.is_ascii_digit()),
        "{unique}"
    );
    let before = s.app.current.clone();
    s.app.open_random(&s.ctx.clone());
    assert_ne!(s.app.current, before);
}

#[test]
fn slash_commands_insert_in_place_and_read_view_sections_fold() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let dir = tempfile::tempdir_in(root.join(".test-work")).unwrap();
    let welcome = "# Welcome\n\n## First part\n\nAlpha text.\n\n### Inner\n\nInner text.\n\n## Second part\n\nBeta text.\n";
    fs::write(dir.path().join("Welcome.md"), welcome).unwrap();
    let mut s = Shell::open(dir, Vec2::new(1280.0, 850.0), 1.0);
    // Read view: folding a heading hides its section down to the next
    // heading at its level, and unfolding shows it again.
    s.app.mode = Mode::Read;
    s.settle();
    // Text in the note column (Connections lists the headings too).
    let shown = |s: &Shell, t: &str| s.texts().iter().any(|(x, r)| x == t && r.right() < 1000.0);
    assert!(shown(&s, "Alpha text.") && shown(&s, "Inner text."));
    // The heading in the note (not its entry in Connections' outline).
    let heading = s
        .texts()
        .into_iter()
        .find(|(t, r)| t == "First part" && r.right() < 1000.0)
        .unwrap()
        .1;
    let click = |s: &mut Shell, at: egui::Pos2| {
        s.frame(vec![egui::Event::PointerMoved(at)]);
        for pressed in [true, false] {
            s.frame(vec![egui::Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            }]);
        }
        s.settle();
    };
    // The chevron sits in the margin, level with the heading's first line.
    let chevron = egui::pos2(heading.left() - 14.0, heading.center().y);
    click(&mut s, chevron);
    assert!(!shown(&s, "Alpha text.") && !shown(&s, "Inner") && !shown(&s, "Inner text."));
    assert!(shown(&s, "Second part") && shown(&s, "Beta text."));
    click(&mut s, chevron);
    assert!(shown(&s, "Alpha text.") && shown(&s, "Inner text."));
    // Write view: "/tab" offers Table; Return replaces "/tab" with a table.
    let id = s.app.current.clone().unwrap();
    s.app.mode = Mode::Write;
    s.app.editor_focus = true;
    s.settle();
    let editor = super::super::link_editor::editor_id(&id);
    let mut state = egui::text_edit::TextEditState::load(&s.ctx, editor).unwrap_or_default();
    let end = egui::text::CCursor::new(welcome.chars().count());
    state
        .cursor
        .set_char_range(Some(egui::text::CCursorRange::one(end)));
    state.store(&s.ctx, editor);
    s.frame(vec![egui::Event::Text("/tab".into())]);
    s.settle();
    s.node("Command Table");
    s.frame(vec![key(egui::Key::Enter, false)]);
    s.settle();
    let text = s.app.buffers[&id].text.clone();
    assert!(text.starts_with(welcome), "{text}");
    assert!(!text.contains("/tab"));
    assert!(
        text[welcome.len()..].starts_with("| Column | Column |"),
        "{text}"
    );
    // Escape dismisses the list and keeps the typed text.
    s.frame(vec![egui::Event::Text("\n/che".into())]);
    s.settle();
    s.node("Command Checklist");
    s.frame(vec![key(egui::Key::Escape, false)]);
    s.settle();
    assert!(!s.texts().iter().any(|(t, _)| t == "Checklist"));
    assert!(s.app.buffers[&id].text.ends_with("/che"));
}

#[test]
fn an_embedded_note_shows_inline_and_its_title_opens_it() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let dir = tempfile::tempdir_in(root.join(".test-work")).unwrap();
    fs::write(
        dir.path().join("Welcome.md"),
        "# Welcome\n\nBefore.\n\n![[Recipe]]\n\nAfter.\n",
    )
    .unwrap();
    fs::write(
        dir.path().join("Recipe.md"),
        "# Recipe\n\nMix the [flour](Flour.md) well.\n\n- Bake\n",
    )
    .unwrap();
    fs::write(dir.path().join("Flour.md"), "# Flour\n\nMilled grain.\n").unwrap();
    let mut s = Shell::open(dir, Vec2::new(1280.0, 850.0), 1.0);
    s.app.mode = Mode::Read;
    s.settle();
    let texts = s.texts();
    // The embedded note keeps its own layout: a link and a list.
    let in_note = |t: &str| texts.iter().any(|(x, r)| x == t && r.right() < 1000.0);
    assert!(
        in_note("Mix the ") && in_note("flour") && in_note("Bake"),
        "{texts:?}"
    );
    assert!(in_note("Recipe.md"));
    let id_of = |s: &Shell, path: &str| {
        s.app
            .snapshot
            .as_ref()
            .unwrap()
            .notes
            .iter()
            .find(|n| n.path == path)
            .unwrap()
            .id
            .clone()
    };
    let (welcome, recipe) = (id_of(&s, "Welcome.md"), id_of(&s, "Recipe.md"));
    let click = |s: &mut Shell, at: egui::Pos2| {
        s.frame(vec![egui::Event::PointerMoved(at)]);
        for pressed in [true, false] {
            s.frame(vec![egui::Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            }]);
        }
        s.settle();
    };
    // The card's title opens the embedded note.
    let title = s
        .texts()
        .into_iter()
        .find(|(t, r)| t == "Recipe" && r.left() > 240.0 && r.right() < 1000.0)
        .unwrap()
        .1
        .center();
    click(&mut s, title);
    assert_eq!(s.app.current.as_deref(), Some(recipe.as_str()));
    // A link inside an embed opens its target, resolved from the embedded note.
    s.app.select(&welcome);
    s.settle();
    let flour = s
        .texts()
        .into_iter()
        .find(|(t, r)| t == "flour" && r.right() < 1000.0)
        .unwrap()
        .1
        .center();
    click(&mut s, flour);
    assert_eq!(
        s.app.buffers[s.app.current.as_ref().unwrap()].path,
        "Flour.md"
    );
}

#[test]
fn a_note_opens_to_the_right_and_its_links_navigate_the_split() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let dir = tempfile::tempdir_in(root.join(".test-work")).unwrap();
    fs::write(
        dir.path().join("Welcome.md"),
        "# Welcome\n\nWriting here.\n",
    )
    .unwrap();
    fs::write(
        dir.path().join("Source.md"),
        "# Source\n\nReference text. See [[Detail]].\n",
    )
    .unwrap();
    fs::write(
        dir.path().join("Detail.md"),
        "# Detail\n\nThe fine print.\n",
    )
    .unwrap();
    let mut s = Shell::open(dir, Vec2::new(1400.0, 850.0), 1.0);
    s.settle();
    let id_of = |s: &Shell, path: &str| {
        s.app
            .snapshot
            .as_ref()
            .unwrap()
            .notes
            .iter()
            .find(|n| n.path == path)
            .unwrap()
            .id
            .clone()
    };
    let (welcome, source, detail) = (
        id_of(&s, "Welcome.md"),
        id_of(&s, "Source.md"),
        id_of(&s, "Detail.md"),
    );
    super::super::split::open(&s.ctx, &source);
    s.app.mode = Mode::Write;
    s.settle();
    // The main view keeps the note being written; the split reads Source.
    assert_eq!(s.app.current.as_deref(), Some(welcome.as_str()));
    let shown = |s: &Shell, t: &str| s.texts().iter().any(|(x, _)| x == t);
    assert!(shown(&s, "Reference text. See "));
    // A link in the split opens its target in the split.
    s.click("Detail");
    s.settle();
    assert!(shown(&s, "The fine print."));
    assert_eq!(s.app.current.as_deref(), Some(welcome.as_str()));
    // "Open here" moves it to the main view and closes the split.
    s.click("Open here");
    s.settle();
    assert_eq!(s.app.current.as_deref(), Some(detail.as_str()));
    assert!(!super::super::split::is_open(&s.ctx));
}

#[test]
fn properties_are_edited_in_place_and_added_to_notes_without_them() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let dir = tempfile::tempdir_in(root.join(".test-work")).unwrap();
    let welcome = "---\nstatus: draft  # keep me\ntags: [a]\n---\n# Welcome\n\nBody.\n";
    fs::write(dir.path().join("Welcome.md"), welcome).unwrap();
    fs::write(dir.path().join("Plain.md"), "# Plain\n\nNo properties.\n").unwrap();
    let mut s = Shell::open(dir, Vec2::new(1280.0, 850.0), 1.0);
    s.app.mode = Mode::Read;
    s.settle();
    let id = s.app.current.clone().unwrap();
    s.click("Edit");
    s.settle();
    // Change the status value: select all of it and type the new one.
    let field = s.node("draft");
    s.frame(vec![egui::Event::PointerMoved(field.center())]);
    for pressed in [true, false] {
        s.frame(vec![egui::Event::PointerButton {
            pos: field.center(),
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        }]);
    }
    s.frame(vec![key(egui::Key::A, true)]);
    s.frame(vec![egui::Event::Text("done".into())]);
    s.settle();
    s.click("Apply");
    s.settle();
    assert_eq!(
        s.app.buffers[&id].text,
        "---\nstatus: done\ntags: [a]\n---\n# Welcome\n\nBody.\n"
    );
    // One undo restores the original bytes, comment included.
    s.app.mode = Mode::Write;
    s.app.editor_focus = true;
    s.settle();
    s.frame(vec![key(egui::Key::Z, true)]);
    s.settle();
    assert_eq!(s.app.buffers[&id].text, welcome);
    // A note without front matter gains it from the palette.
    let plain = s
        .app
        .snapshot
        .as_ref()
        .unwrap()
        .notes
        .iter()
        .find(|n| n.path == "Plain.md")
        .unwrap()
        .id
        .clone();
    s.app.select(&plain);
    s.settle();
    s.frame(vec![key(egui::Key::P, true)]);
    s.settle();
    s.frame(vec![egui::Event::Text("edit properties".into())]);
    s.frame(vec![key(egui::Key::Enter, false)]);
    s.settle();
    assert_eq!(s.app.mode, Mode::Read);
    // The new row's name field has the keyboard.
    s.frame(vec![egui::Event::Text("status".into())]);
    s.frame(vec![key(egui::Key::Tab, false)]);
    s.frame(vec![egui::Event::Text("idea".into())]);
    s.settle();
    s.click("Apply");
    s.settle();
    assert_eq!(
        s.app.buffers[&plain].text,
        "---\nstatus: idea\n---\n# Plain\n\nNo properties.\n"
    );
}

#[test]
fn exporting_writes_a_page_and_reports_where() {
    let mut s = Shell::eight(Vec2::new(1280.0, 850.0), 1.0);
    s.settle();
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let out = tempfile::tempdir_in(root.join(".test-work")).unwrap();
    let path = out.path().join("Welcome.html");
    let id = s.app.current.clone().unwrap();
    let (title, text) = (
        s.app.buffers[&id].title.clone(),
        s.app.buffers[&id].text.clone(),
    );
    let ctx = s.ctx.clone();
    s.app.write_export(&ctx, &path, &title, &text, false);
    let page = fs::read_to_string(&path).unwrap();
    assert!(page.contains(&format!("<title>{title}</title>")));
    assert!(s.app.notice.as_deref().unwrap().starts_with("Exported to "));
    // A destination that cannot be written is reported, not ignored.
    s.app.write_export(
        &ctx,
        &out.path().join("missing/x.html"),
        &title,
        &text,
        false,
    );
    assert!(s
        .app
        .notice
        .as_deref()
        .unwrap()
        .starts_with("Could not export"));
}

#[test]
fn headings_and_searches_are_bookmarked_listed_opened_and_removed() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let dir = tempfile::tempdir_in(root.join(".test-work")).unwrap();
    let base = dir.path().to_path_buf();
    fs::write(
        base.join("Welcome.md"),
        "# Welcome\n\nIntro.\n\n## Weekly plan\n\nPlan text.\n",
    )
    .unwrap();
    fs::write(base.join("Other.md"), "# Other\n").unwrap();
    let mut s = Shell::open(dir, Vec2::new(1280.0, 850.0), 1.0);
    s.settle();
    let welcome = s.app.current.clone().unwrap();
    // Right-click the heading under On this page, then Bookmark this heading.
    let row = s
        .texts()
        .into_iter()
        .find(|(t, r)| t == "Weekly plan" && r.left() > 1000.0)
        .unwrap()
        .1;
    s.frame(vec![egui::Event::PointerMoved(row.center())]);
    for pressed in [true, false] {
        s.frame(vec![egui::Event::PointerButton {
            pos: row.center(),
            button: egui::PointerButton::Secondary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        }]);
    }
    s.settle();
    s.click("Bookmark this heading");
    s.wait_idle();
    // A search, bookmarked from the search dialog.
    s.app.query = "plan".into();
    s.app.search_open = true;
    s.settle();
    s.click("Bookmark search");
    s.wait_idle();
    s.app.search_open = false;
    let saved = fs::read_to_string(base.join(".note-lab/bookmarks.json")).unwrap();
    assert!(
        saved.contains("\"kind\": \"heading\"") && saved.contains("\"query\": \"plan\""),
        "{saved}"
    );
    // Both appear in the sidebar's Bookmarks view; the heading opens its note.
    let other = s
        .app
        .snapshot
        .as_ref()
        .unwrap()
        .notes
        .iter()
        .find(|n| n.path == "Other.md")
        .unwrap()
        .id
        .clone();
    s.app.select(&other);
    s.click("Bookmarks");
    s.settle();
    // Rows in the sidebar (the same titles appear in the note and outline).
    let in_sidebar = |s: &Shell, t: &str| {
        s.texts()
            .into_iter()
            .find(|(x, r)| x == t && r.right() < 220.0)
            .map(|(_, r)| r.center())
    };
    let press = |s: &mut Shell, at: egui::Pos2, button: egui::PointerButton| {
        s.frame(vec![egui::Event::PointerMoved(at)]);
        for pressed in [true, false] {
            s.frame(vec![egui::Event::PointerButton {
                pos: at,
                button,
                pressed,
                modifiers: egui::Modifiers::NONE,
            }]);
        }
        s.settle();
    };
    assert!(in_sidebar(&s, "Heading in Welcome").is_some());
    let heading = in_sidebar(&s, "Weekly plan").unwrap();
    press(&mut s, heading, egui::PointerButton::Primary);
    assert_eq!(s.app.current.as_deref(), Some(welcome.as_str()));
    assert_eq!(s.app.mode, Mode::Read);
    let search = in_sidebar(&s, "plan").unwrap();
    press(&mut s, search, egui::PointerButton::Primary);
    assert!(s.app.search_open && s.app.query == "plan");
    s.app.search_open = false;
    s.settle();
    // Remove the search bookmark from its menu.
    let search = in_sidebar(&s, "plan").unwrap();
    press(&mut s, search, egui::PointerButton::Secondary);
    s.click("Remove bookmark");
    s.wait_idle();
    let saved = fs::read_to_string(base.join(".note-lab/bookmarks.json")).unwrap();
    assert!(!saved.contains("\"query\""), "{saved}");
}

#[test]
fn command_hover_over_a_link_while_writing_previews_its_note() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let dir = tempfile::tempdir_in(root.join(".test-work")).unwrap();
    fs::write(
        dir.path().join("Welcome.md"),
        "# Welcome\n\nSee [[Idea garden]] for seeds.\n",
    )
    .unwrap();
    fs::write(
        dir.path().join("Idea garden.md"),
        "# Idea garden\n\nSeeds grow here.\n",
    )
    .unwrap();
    let mut s = Shell::open(dir, Vec2::new(1280.0, 850.0), 1.0);
    s.app.mode = Mode::Write;
    s.settle();
    // The link text as laid out in the editor (Live Preview hides the brackets).
    let at = s
        .texts()
        .into_iter()
        .filter(|(t, r)| t.contains("Idea garden") && r.left() > 240.0 && r.right() < 1000.0)
        .map(|(_, r)| r)
        .next()
        .unwrap();
    let previewing = |s: &Shell| {
        s.texts()
            .iter()
            .any(|(t, _)| t.starts_with("Seeds grow here."))
    };
    // The editor is one block of text; the link is on its last line, just
    // after "See " (Live Preview folds the brackets to hairlines).
    let target = egui::pos2(at.left() + 55.0, at.bottom() - 12.0);
    s.frame(vec![egui::Event::PointerMoved(target)]);
    for _ in 0..6 {
        s.frame(vec![]);
    }
    assert!(!previewing(&s), "no preview without Command");
    s.held = egui::Modifiers::COMMAND;
    for _ in 0..6 {
        s.frame(vec![egui::Event::PointerMoved(target)]);
    }
    assert!(previewing(&s), "{:?}", s.texts());
    s.held = egui::Modifiers::NONE;
    s.settle();
    assert!(!previewing(&s));
}

#[test]
fn merge_from_the_palette_chooses_a_target_confirms_and_lands_on_it() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let dir = tempfile::tempdir_in(root.join(".test-work")).unwrap();
    let base = dir.path().to_path_buf();
    fs::write(base.join("Welcome.md"), "# Welcome\n\nSee [[Scrap]].\n").unwrap();
    fs::write(base.join("Scrap.md"), "# Scrap\n\nA loose thought.\n").unwrap();
    fs::write(base.join("Garden.md"), "# Garden\n\nMain note.\n").unwrap();
    let mut s = Shell::open(dir, Vec2::new(1280.0, 850.0), 1.0);
    s.settle();
    let id_of = |s: &Shell, path: &str| {
        s.app
            .snapshot
            .as_ref()
            .unwrap()
            .notes
            .iter()
            .find(|n| n.path == path)
            .unwrap()
            .id
            .clone()
    };
    let (scrap, garden) = (id_of(&s, "Scrap.md"), id_of(&s, "Garden.md"));
    s.app.select(&scrap);
    s.settle();
    s.frame(vec![key(egui::Key::P, true)]);
    s.settle();
    s.frame(vec![egui::Event::Text("merge this note".into())]);
    s.frame(vec![key(egui::Key::Enter, false)]);
    s.settle();
    assert!(s.app.search_open);
    s.frame(vec![egui::Event::Text("Garden".into())]);
    s.settle();
    s.frame(vec![key(egui::Key::Enter, false)]);
    s.settle();
    assert!(s
        .texts()
        .iter()
        .any(|(t, _)| t == "Merge “Scrap” into “Garden”?"));
    s.click("Merge");
    s.wait_idle();
    assert_eq!(
        fs::read_to_string(base.join("Garden.md")).unwrap(),
        "# Garden\n\nMain note.\n\n# Scrap\n\nA loose thought.\n"
    );
    assert_eq!(
        fs::read_to_string(base.join("Welcome.md")).unwrap(),
        "# Welcome\n\nSee [[Garden]].\n"
    );
    assert!(!base.join("Scrap.md").exists());
    assert_eq!(s.app.current.as_deref(), Some(garden.as_str()));
    assert!(!s.app.buffers.contains_key(&scrap));
    assert!(s
        .app
        .notice
        .as_deref()
        .unwrap_or("")
        .starts_with("Merged “Scrap” into Garden.md"));
}

#[test]
fn a_saved_workspace_restores_tabs_split_view_and_sidebar() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let dir = tempfile::tempdir_in(root.join(".test-work")).unwrap();
    let base = dir.path().to_path_buf();
    for name in ["Welcome", "Second", "Third"] {
        fs::write(
            base.join(format!("{name}.md")),
            format!("# {name}\n\nText.\n"),
        )
        .unwrap();
    }
    let mut s = Shell::open(dir, Vec2::new(1400.0, 850.0), 1.0);
    s.settle();
    let id_of = |s: &Shell, path: &str| {
        s.app
            .snapshot
            .as_ref()
            .unwrap()
            .notes
            .iter()
            .find(|n| n.path == path)
            .unwrap()
            .id
            .clone()
    };
    let (welcome, second, third) = (
        id_of(&s, "Welcome.md"),
        id_of(&s, "Second.md"),
        id_of(&s, "Third.md"),
    );
    let ctx = s.ctx.clone();
    s.app.open_in_new_tab(&ctx, &second);
    super::super::split::open(&ctx, &third);
    super::super::tags_view::show_view(&ctx, super::super::tags_view::TAGS);
    s.app.mode = Mode::Read;
    s.settle();
    let run = |s: &mut Shell, query: &str| {
        s.frame(vec![key(egui::Key::P, true)]);
        s.settle();
        s.frame(vec![egui::Event::Text(query.into())]);
        s.frame(vec![key(egui::Key::Enter, false)]);
        s.settle();
    };
    run(&mut s, "save layout as workspace");
    s.frame(vec![egui::Event::Text("Research desk".into())]);
    s.frame(vec![key(egui::Key::Enter, false)]);
    s.wait_idle();
    let saved = fs::read_to_string(base.join(".note-lab/workspaces.json")).unwrap();
    assert!(saved.contains("\"name\": \"Research desk\""), "{saved}");
    // Change everything, then open the workspace again.
    super::super::tabs::set(&ctx, vec![welcome.clone()], 0);
    super::super::split::close(&ctx);
    super::super::tags_view::show_view(&ctx, super::super::tags_view::NOTES);
    s.app.select(&welcome);
    s.app.mode = Mode::Write;
    s.settle();
    run(&mut s, "open workspace research");
    s.settle();
    assert_eq!(
        super::super::tabs::load(&ctx).ids,
        [welcome.clone(), second.clone()]
    );
    assert_eq!(s.app.current.as_deref(), Some(second.as_str()));
    assert_eq!(
        super::super::split::note_id(&ctx).as_deref(),
        Some(third.as_str())
    );
    assert!(super::super::tags_view::showing(&ctx));
    assert_eq!(s.app.mode, Mode::Read);
    // Delete it from the palette.
    // A workspace also keeps the properties table as a saved view.
    super::super::table::store(
        &ctx,
        super::super::table::TableView {
            open: true,
            columns: vec!["status".into()],
            sort: Some(("status".into(), true)),
            filter: "draft".into(),
            ..Default::default()
        },
    );
    s.settle();
    run(&mut s, "save layout as workspace");
    s.frame(vec![egui::Event::Text("Table view".into())]);
    s.frame(vec![key(egui::Key::Enter, false)]);
    s.wait_idle();
    super::super::table::store(&ctx, Default::default());
    run(&mut s, "open workspace table view");
    let t = super::super::table::view(&ctx);
    assert!(t.open && t.filter == "draft" && t.sort == Some(("status".into(), true)));
    assert_eq!(t.columns, ["status"]);
    run(&mut s, "delete workspace research");
    s.wait_idle();
    let saved = fs::read_to_string(base.join(".note-lab/workspaces.json")).unwrap();
    assert!(!saved.contains("Research desk"), "{saved}");
}

#[test]
fn the_properties_table_lists_sorts_edits_and_opens_notes() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let dir = tempfile::tempdir_in(root.join(".test-work")).unwrap();
    let base = dir.path().to_path_buf();
    fs::write(base.join("Welcome.md"), "# Welcome\n\nStart.\n").unwrap();
    fs::write(
        base.join("Alpha.md"),
        "---\nstatus: draft  # keep\npriority: 10\n---\n# Alpha\n",
    )
    .unwrap();
    fs::write(
        base.join("Beta.md"),
        "---\nstatus: done\npriority: 9\n---\n# Beta\n",
    )
    .unwrap();
    let mut s = Shell::open(dir, Vec2::new(1280.0, 850.0), 1.0);
    s.settle();
    s.frame(vec![key(egui::Key::P, true)]);
    s.settle();
    s.frame(vec![egui::Event::Text("properties table".into())]);
    s.frame(vec![key(egui::Key::Enter, false)]);
    s.settle();
    assert!(s.texts().iter().any(|(t, _)| t == "3 of 3 notes"));
    // Sort by priority: 9 before 10.
    s.click("priority");
    s.settle();
    let row_y = |s: &Shell, t: &str| {
        s.texts()
            .into_iter()
            .find(|(x, r)| x == t && r.left() > 230.0 && r.right() < 1000.0)
            .unwrap()
            .1
            .top()
    };
    assert!(row_y(&s, "Beta") < row_y(&s, "Alpha"));
    // Double-click Alpha's status, type, Return: only that line changes.
    let cell = s.node("Alpha status").center();
    s.frame(vec![egui::Event::PointerMoved(cell)]);
    for _ in 0..2 {
        for pressed in [true, false] {
            s.frame(vec![egui::Event::PointerButton {
                pos: cell,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            }]);
        }
    }
    s.settle();
    s.frame(vec![key(egui::Key::A, true)]);
    s.frame(vec![egui::Event::Text("review".into())]);
    s.frame(vec![key(egui::Key::Enter, false)]);
    s.wait_idle();
    assert_eq!(
        fs::read_to_string(base.join("Alpha.md")).unwrap(),
        "---\nstatus: review\npriority: 10\n---\n# Alpha\n"
    );
    // A note's title opens it and closes the table.
    s.click("Beta");
    s.settle();
    assert!(!super::super::table::is_open(&s.ctx));
    assert_eq!(
        s.app.buffers[s.app.current.as_ref().unwrap()].path,
        "Beta.md"
    );
}

#[cfg(target_os = "macos")]
#[test]
fn misspelled_words_are_underlined_corrected_from_their_menu_and_spellcheck_turns_off() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let dir = tempfile::tempdir_in(root.join(".test-work")).unwrap();
    let welcome = "# Welcome\n\nThis is definately right.\n";
    fs::write(dir.path().join("Welcome.md"), welcome).unwrap();
    let mut s = Shell::open(dir, Vec2::new(1280.0, 850.0), 1.0);
    s.app.mode = Mode::Write;
    s.settle();
    let id = s.app.current.clone().unwrap();
    let underlined = |s: &Shell| -> Vec<String> {
        s.output
            .shapes
            .iter()
            .filter_map(|c| match &c.shape {
                egui::Shape::Text(t) if t.galley.job.text.starts_with("# Welcome") => {
                    Some(t.galley.job.clone())
                }
                _ => None,
            })
            .flat_map(|job| {
                job.sections
                    .iter()
                    .filter(|sec| sec.format.underline.width > 0.0)
                    .map(|sec| job.text[sec.byte_range.clone()].to_owned())
                    .collect::<Vec<_>>()
            })
            .collect()
    };
    assert_eq!(underlined(&s), ["definately"]);
    // Right-click the word, then choose the suggestion.
    let block = s
        .texts()
        .into_iter()
        .find(|(t, r)| t.starts_with("# Welcome") && r.left() > 240.0)
        .unwrap()
        .1;
    let at = egui::pos2(block.left() + 60.0, block.bottom() - 10.0);
    s.frame(vec![egui::Event::PointerMoved(at)]);
    for pressed in [true, false] {
        s.frame(vec![egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Secondary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        }]);
    }
    s.settle();
    s.click("definitely");
    s.settle();
    assert_eq!(
        s.app.buffers[&id].text,
        "# Welcome\n\nThis is definitely right.\n"
    );
    assert!(underlined(&s).is_empty());
    // Turning spellcheck off removes underlines everywhere.
    s.app.buffers.get_mut(&id).unwrap().text = welcome.into();
    s.settle();
    assert_eq!(underlined(&s), ["definately"]);
    s.frame(vec![key(egui::Key::P, true)]);
    s.settle();
    s.frame(vec![egui::Event::Text("turn spellcheck off".into())]);
    s.frame(vec![key(egui::Key::Enter, false)]);
    s.settle();
    assert!(underlined(&s).is_empty());
}

#[test]
fn a_canvas_is_made_edited_connected_saved_and_reopened() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let dir = tempfile::tempdir_in(root.join(".test-work")).unwrap();
    let base = dir.path().to_path_buf();
    fs::write(base.join("Welcome.md"), "# Welcome\n\nStart here.\n").unwrap();
    let mut s = Shell::open(dir, Vec2::new(1280.0, 850.0), 1.0);
    s.settle();
    let welcome = s.app.current.clone().unwrap();
    let run = |s: &mut Shell, query: &str| {
        s.frame(vec![key(egui::Key::P, true)]);
        s.settle();
        s.frame(vec![egui::Event::Text(query.into())]);
        s.frame(vec![key(egui::Key::Enter, false)]);
        s.settle();
    };
    let press = |s: &mut Shell, at: egui::Pos2, times: usize| {
        s.frame(vec![egui::Event::PointerMoved(at)]);
        for _ in 0..times {
            for pressed in [true, false] {
                s.frame(vec![egui::Event::PointerButton {
                    pos: at,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                }]);
            }
        }
        s.settle();
    };
    let saved = |s: &mut Shell| {
        for _ in 0..12 {
            s.frame(vec![]);
        }
        s.wait_idle();
        crate::canvas::Canvas::parse(
            &fs::read_to_string(base.join("Untitled canvas.canvas")).unwrap(),
        )
        .unwrap()
    };
    run(&mut s, "new canvas");
    assert!(base.join("Untitled canvas.canvas").exists());
    assert!(super::super::canvas_view::is_open(&s.ctx));
    // Double-click the board: a text card, ready for typing.
    press(&mut s, egui::pos2(500.0, 400.0), 2);
    s.frame(vec![egui::Event::Text("Big idea".into())]);
    s.settle();
    press(&mut s, egui::pos2(300.0, 700.0), 1);
    let c = saved(&mut s);
    assert_eq!(c.nodes.len(), 1);
    assert_eq!(c.nodes[0].text.as_deref(), Some("Big idea"));
    // A note card, chosen in search.
    s.click("Note card…");
    s.settle();
    s.frame(vec![egui::Event::Text("Welcome".into())]);
    s.settle();
    s.frame(vec![key(egui::Key::Enter, false)]);
    s.settle();
    let c = saved(&mut s);
    assert_eq!(c.nodes.len(), 2);
    assert_eq!(c.nodes[1].file.as_deref(), Some("Welcome.md"));
    // Connect the text card to the note card.
    let text_card = s.node("text card Big idea").center();
    press(&mut s, text_card, 1);
    s.click("Connect");
    let note_card = s.node("file card Welcome.md").center();
    press(&mut s, note_card, 1);
    let c = saved(&mut s);
    assert_eq!(c.edges.len(), 1);
    assert_eq!(
        (c.edges[0].from_node.as_str(), c.edges[0].to_node.as_str()),
        (c.nodes[0].id.as_str(), c.nodes[1].id.as_str())
    );
    // Drag the text card to the right.
    let before = c.nodes[0].x;
    let text_card = s.node("text card Big idea").center();
    s.frame(vec![egui::Event::PointerMoved(text_card)]);
    s.frame(vec![egui::Event::PointerButton {
        pos: text_card,
        button: egui::PointerButton::Primary,
        pressed: true,
        modifiers: egui::Modifiers::NONE,
    }]);
    for step in 1..=5 {
        s.frame(vec![egui::Event::PointerMoved(
            text_card + Vec2::new(20.0 * step as f32, 0.0),
        )]);
    }
    s.frame(vec![egui::Event::PointerButton {
        pos: text_card + Vec2::new(100.0, 0.0),
        button: egui::PointerButton::Primary,
        pressed: false,
        modifiers: egui::Modifiers::NONE,
    }]);
    let c = saved(&mut s);
    assert!(c.nodes[0].x > before + 40, "{} -> {}", before, c.nodes[0].x);
    // Double-clicking the note card opens the note.
    super::super::canvas_view::close(&s.ctx);
    run(&mut s, "open canvas untitled");
    assert!(super::super::canvas_view::is_open(&s.ctx));
    let note_card = s.node("file card Welcome.md").center();
    press(&mut s, note_card, 2);
    assert!(!super::super::canvas_view::is_open(&s.ctx));
    assert_eq!(s.app.current.as_deref(), Some(welcome.as_str()));
}

#[test]
fn canvas_cards_resize_and_changes_undo_and_redo() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let dir = tempfile::tempdir_in(root.join(".test-work")).unwrap();
    fs::write(dir.path().join("Welcome.md"), "# Welcome\n").unwrap();
    let mut s = Shell::open(dir, Vec2::new(1280.0, 850.0), 1.0);
    s.settle();
    let ctx = s.ctx.clone();
    s.app.new_canvas(&ctx);
    s.settle();
    let tap = |s: &mut Shell, at: egui::Pos2, times: usize| {
        s.frame(vec![egui::Event::PointerMoved(at)]);
        for _ in 0..times {
            for pressed in [true, false] {
                s.frame(vec![egui::Event::PointerButton {
                    pos: at,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                }]);
            }
        }
        s.settle();
    };
    let cards = |s: &Shell| {
        super::super::canvas_view::board(&s.ctx)
            .unwrap()
            .canvas
            .nodes
            .clone()
    };
    tap(&mut s, egui::pos2(500.0, 400.0), 2);
    s.frame(vec![egui::Event::Text("Card".into())]);
    tap(&mut s, egui::pos2(300.0, 750.0), 1);
    assert_eq!(cards(&s).len(), 1);
    // Select it and drag its corner.
    let card = s.node("text card Card").center();
    tap(&mut s, card, 1);
    let grip = s.node("Resize card").center();
    let width = cards(&s)[0].width;
    s.frame(vec![egui::Event::PointerMoved(grip)]);
    s.frame(vec![egui::Event::PointerButton {
        pos: grip,
        button: egui::PointerButton::Primary,
        pressed: true,
        modifiers: egui::Modifiers::NONE,
    }]);
    for step in 1..=4 {
        s.frame(vec![egui::Event::PointerMoved(
            grip + Vec2::new(25.0 * step as f32, 10.0 * step as f32),
        )]);
    }
    s.frame(vec![egui::Event::PointerButton {
        pos: grip + Vec2::new(100.0, 40.0),
        button: egui::PointerButton::Primary,
        pressed: false,
        modifiers: egui::Modifiers::NONE,
    }]);
    s.settle();
    assert!(
        cards(&s)[0].width > width + 50,
        "{width} -> {}",
        cards(&s)[0].width
    );
    // ⌘Z undoes the resize in one step, then the card itself; ⇧⌘Z redoes.
    s.frame(vec![key(egui::Key::Z, true)]);
    s.settle();
    assert_eq!(cards(&s)[0].width, width);
    s.frame(vec![key(egui::Key::Z, true)]);
    s.settle();
    assert!(cards(&s).iter().all(|n| n.text.as_deref() != Some("Card")));
    s.frame(vec![egui::Event::Key {
        key: egui::Key::Z,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::COMMAND | egui::Modifiers::SHIFT,
    }]);
    s.settle();
    assert_eq!(cards(&s).len(), 1);
}

#[test]
fn command_d_adds_selections_and_typing_changes_them_all_in_one_undo_step() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let dir = tempfile::tempdir_in(root.join(".test-work")).unwrap();
    let start = "# Welcome\n\ncat dog cat bird cat\n";
    fs::write(dir.path().join("Welcome.md"), start).unwrap();
    let mut s = Shell::open(dir, Vec2::new(1280.0, 850.0), 1.0);
    s.app.mode = Mode::Write;
    s.app.editor_focus = true;
    s.settle();
    let id = s.app.current.clone().unwrap();
    let editor = super::super::link_editor::editor_id(&id);
    let mut state = egui::text_edit::TextEditState::load(&s.ctx, editor).unwrap_or_default();
    let caret = start.find("cat").unwrap() + 1;
    state
        .cursor
        .set_char_range(Some(egui::text::CCursorRange::one(
            egui::text::CCursor::new(caret),
        )));
    state.store(&s.ctx, editor);
    s.settle();
    for _ in 0..3 {
        s.frame(vec![key(egui::Key::D, true)]);
        s.settle();
    }
    assert_eq!(
        super::super::multi::load(&s.ctx, &id).unwrap().extra.len(),
        2
    );
    s.frame(vec![egui::Event::Text("fox".into())]);
    s.settle();
    assert_eq!(
        s.app.buffers[&id].text,
        "# Welcome\n\nfox dog fox bird fox\n"
    );
    s.frame(vec![key(egui::Key::Backspace, false)]);
    s.settle();
    assert_eq!(s.app.buffers[&id].text, "# Welcome\n\nfo dog fo bird fo\n");
    // One undo step per edit, across every selection.
    s.frame(vec![key(egui::Key::Z, true)]);
    s.settle();
    assert_eq!(
        s.app.buffers[&id].text,
        "# Welcome\n\nfox dog fox bird fox\n"
    );
    s.frame(vec![key(egui::Key::Escape, false)]);
    s.settle();
    assert!(super::super::multi::load(&s.ctx, &id).is_none());
}

#[test]
fn the_split_can_write_and_its_writing_is_saved() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let dir = tempfile::tempdir_in(root.join(".test-work")).unwrap();
    let base = dir.path().to_path_buf();
    fs::write(base.join("Welcome.md"), "# Welcome\n\nMain.\n").unwrap();
    fs::write(base.join("Side.md"), "# Side\n\nReference.\n").unwrap();
    let mut s = Shell::open(dir, Vec2::new(1400.0, 850.0), 1.0);
    s.settle();
    let side = s
        .app
        .snapshot
        .as_ref()
        .unwrap()
        .notes
        .iter()
        .find(|n| n.path == "Side.md")
        .unwrap()
        .id
        .clone();
    super::super::split::open(&s.ctx, &side);
    s.settle();
    // The split's own Read / Write switch is the right-most "Write".
    let write = s
        .texts()
        .into_iter()
        .filter(|(t, _)| t == "Write")
        .max_by(|a, b| a.1.left().total_cmp(&b.1.left()))
        .unwrap()
        .1
        .center();
    s.frame(vec![egui::Event::PointerMoved(write)]);
    for pressed in [true, false] {
        s.frame(vec![egui::Event::PointerButton {
            pos: write,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        }]);
    }
    s.settle();
    let field = s.node("Split note text").center();
    s.frame(vec![egui::Event::PointerMoved(field)]);
    for pressed in [true, false] {
        s.frame(vec![egui::Event::PointerButton {
            pos: field,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        }]);
    }
    s.frame(vec![key(egui::Key::End, true)]);
    s.frame(vec![key(egui::Key::ArrowDown, true)]);
    s.frame(vec![egui::Event::Text("More.".into())]);
    s.settle();
    assert!(
        s.app.buffers[&side].text.ends_with("More."),
        "{:?}",
        s.app.buffers[&side].text
    );
    // Saving writes it (the idle autosave saves any note with new writing).
    s.app.save(&s.ctx.clone(), side.clone());
    s.wait_idle();
    assert!(fs::read_to_string(base.join("Side.md"))
        .unwrap()
        .ends_with("More."));
}

#[test]
fn canvas_connections_are_selected_labelled_and_deleted() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let dir = tempfile::tempdir_in(root.join(".test-work")).unwrap();
    let base = dir.path().to_path_buf();
    fs::write(base.join("Welcome.md"), "# Welcome\n").unwrap();
    fs::write(
        base.join("Board.canvas"),
        r#"{"nodes":[{"id":"a","type":"text","x":0,"y":0,"width":200,"height":100,"text":"A"},{"id":"b","type":"text","x":500,"y":0,"width":200,"height":100,"text":"B"}],"edges":[{"id":"e","fromNode":"a","toNode":"b"}]}"#,
    )
    .unwrap();
    let mut s = Shell::open(dir, Vec2::new(1280.0, 850.0), 1.0);
    s.settle();
    let ctx = s.ctx.clone();
    s.app.open_canvas(&ctx, "Board.canvas");
    s.settle();
    let a = s.node("text card A");
    let b = s.node("text card B");
    let middle = egui::pos2((a.right() + b.left()) / 2.0, a.center().y);
    let tap = |s: &mut Shell, at: egui::Pos2, times: usize| {
        s.frame(vec![egui::Event::PointerMoved(at)]);
        for _ in 0..times {
            for pressed in [true, false] {
                s.frame(vec![egui::Event::PointerButton {
                    pos: at,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                }]);
            }
        }
        s.settle();
    };
    let board = |s: &Shell| super::super::canvas_view::board(&s.ctx).unwrap();
    tap(&mut s, middle, 1);
    assert_eq!(board(&s).edge_selected.as_deref(), Some("e"));
    tap(&mut s, middle, 2);
    assert!(board(&s).edge_label.is_some());
    s.frame(vec![egui::Event::Text("leads to".into())]);
    s.frame(vec![key(egui::Key::Enter, false)]);
    s.settle();
    assert_eq!(board(&s).canvas.edges[0].label.as_deref(), Some("leads to"));
    assert_eq!(
        board(&s).canvas.nodes.len(),
        2,
        "a double-click on a connection adds no card"
    );
    tap(&mut s, middle, 1);
    s.frame(vec![key(egui::Key::Delete, false)]);
    s.settle();
    assert!(board(&s).canvas.edges.is_empty());
    // Saved to the file.
    for _ in 0..12 {
        s.frame(vec![]);
    }
    s.wait_idle();
    let saved =
        crate::canvas::Canvas::parse(&fs::read_to_string(base.join("Board.canvas")).unwrap())
            .unwrap();
    assert!(saved.edges.is_empty() && saved.nodes.len() == 2);
}

// ---------------------------------------------------------------- math slice

/// A note that exercises typeset math in the Read view.
const MATH_NOTE: &str = r"# Math

Inline: the energy $E = mc^2$, a ratio $\frac{a}{b}$, a root $\sqrt{x^2+y^2}$, a sum $\sum_{i=1}^{n} i = \frac{n(n+1)}{2}$, and $\alpha_i \le \beta^{2}$ sit on the text baseline. Integrals $\int_0^1 f(x)\,dx$ and limits $\lim_{x\to 0} \frac{\sin x}{x} = 1$ do too, and [[Welcome]] links still work.

$$\frac{a+b}{2}$$

$$x = \frac{-b \pm \sqrt{b^2 - 4ac}}{2a}$$

$$\sum_{k=0}^{\infty} \frac{x^k}{k!} = e^x \qquad \int_{-\infty}^{\infty} e^{-x^2}\,dx = \sqrt{\pi}$$

$$A = \begin{pmatrix} a_{11} & a_{12} \\ a_{21} & a_{22} \end{pmatrix}, \quad \det A = \begin{vmatrix} a & b \\ c & d \end{vmatrix} = ad - bc$$

$$f(x) = \begin{cases} x^2 & \text{if } x \ge 0 \\ -x & \text{otherwise} \end{cases}$$

$$\begin{aligned} (a+b)^2 &= a^2 + 2ab + b^2 \\ &\le 2(a^2 + b^2) \end{aligned}$$

$$\left( \frac{\partial^2 u}{\partial x^2} + \frac{\partial^2 u}{\partial y^2} \right) = \left\{ \nabla \cdot \vec{F} \right\} \quad \hat{x}, \bar{y}, \tilde{z}, \dot{a}, \overline{AB}$$

$$\mathbb{R}^n, \mathcal{L}, \mathbf{v}, \operatorname{rank}(A), \binom{n}{k}, \sqrt[3]{8} = 2, \lfloor x \rfloor, \langle u, v \rangle, \|v\|, \foo$$
";

/// Shapes painted inside `rect`.
fn shapes_in(output: &egui::FullOutput, rect: egui::Rect) -> Vec<egui::Shape> {
    fn visit(shape: &egui::Shape, rect: egui::Rect, out: &mut Vec<egui::Shape>) {
        match shape {
            egui::Shape::Vec(shapes) => shapes.iter().for_each(|s| visit(s, rect, out)),
            shape if rect.expand(2.0).contains_rect(shape.visual_bounding_rect()) => {
                out.push(shape.clone())
            }
            _ => {}
        }
    }
    let mut out = Vec::new();
    for clipped in &output.shapes {
        visit(&clipped.shape, rect, &mut out);
    }
    out
}

#[test]
fn read_view_typesets_inline_and_display_math() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let dir = tempfile::tempdir_in(root.join(".test-work")).unwrap();
    fs::write(dir.path().join("Welcome.md"), MATH_NOTE).unwrap();
    let mut s = Shell::open(dir, Vec2::new(1280.0, 850.0), 1.0);
    s.app.mode = Mode::Read;
    s.settle();
    // Display math: a centred formula with a drawn fraction rule.
    let display = s.node("(a+b)/2");
    let shapes = shapes_in(&s.output, display);
    let ink = shapes
        .iter()
        .filter(|sh| matches!(sh, egui::Shape::Text(_)))
        .fold(egui::Rect::NOTHING, |r, sh| {
            r.union(sh.visual_bounding_rect())
        });
    assert!(
        display.width() > 400.0 && (ink.center().x - display.center().x).abs() < 3.0,
        "display math is centred: {ink:?} in {display:?}"
    );
    let rules = shapes
        .iter()
        .filter(|sh| matches!(sh, egui::Shape::LineSegment { points, .. } if (points[0].y - points[1].y).abs() < 0.01))
        .count();
    let glyphs = shapes
        .iter()
        .filter(|sh| matches!(sh, egui::Shape::Text(_)))
        .count();
    assert!(
        rules >= 1 && glyphs >= 4,
        "{rules} rules, {glyphs} glyph runs"
    );
    // Inline math: its own accessible formula on the text's line.
    let inline = s.node("E = mc²");
    let energy = s
        .texts()
        .into_iter()
        .filter(|(t, _)| t == "energy ")
        .min_by(|a, b| a.1.left().total_cmp(&b.1.left()))
        .expect("the paragraph's words")
        .1;
    assert!(inline.left() > energy.left(), "{inline:?} vs {energy:?}");
    assert!(
        inline.top() < energy.bottom() && inline.bottom() > energy.top(),
        "inline math shares the first line: {inline:?} vs {energy:?}"
    );
    assert!(shapes_in(&s.output, inline)
        .iter()
        .any(|sh| matches!(sh, egui::Shape::Text(t) if t.galley.job.text.contains('2'))));
    // The quadratic formula's root draws its radical.
    let quadratic = s.node("x = (-b ± √(b² - 4ac))/2a");
    assert!(shapes_in(&s.output, quadratic)
        .iter()
        .any(|sh| matches!(sh, egui::Shape::Path(_))));
    // Links in a paragraph with math still work.
    s.node("Welcome");
    // Dark appearance: a fresh layout in the dark ink, no panic.
    s.ctx.set_theme(egui::Theme::Dark);
    s.settle();
    s.node("(a+b)/2");
    assert!(shapes_in(&s.output, s.node("(a+b)/2"))
        .iter()
        .any(|sh| matches!(sh, egui::Shape::Text(t) if t.galley.job.sections[0].format.color == super::theme::ink())));
}

#[test]
#[ignore = "writes review screenshots; set NOTE_LAB_SHOTS to an output folder"]
fn render_math_review_shots() {
    let Some(out) = std::env::var_os("NOTE_LAB_SHOTS").map(PathBuf::from) else {
        return;
    };
    fs::create_dir_all(&out).unwrap();
    for (name, size, ppp, dark) in [
        ("math-light", Vec2::new(1100.0, 1250.0), 1.0, false),
        ("math-retina", Vec2::new(900.0, 1250.0), 2.0, false),
        ("math-dark", Vec2::new(1100.0, 1250.0), 1.0, true),
    ] {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        let dir = tempfile::tempdir_in(root.join(".test-work")).unwrap();
        fs::write(dir.path().join("Welcome.md"), MATH_NOTE).unwrap();
        let mut s = Shell::open(dir, size, ppp);
        if dark {
            s.ctx.set_theme(egui::Theme::Dark);
        }
        s.app.mode = Mode::Read;
        s.settle();
        s.shoot(&out.join(format!("{name}.png")));
    }
}
