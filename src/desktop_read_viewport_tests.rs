use super::*;
use sha2::{Digest, Sha256};

struct Page {
    app: NoteLabApp,
    ctx: egui::Context,
    out: egui::FullOutput,
    time: f64,
    size: Vec2,
}
impl Page {
    fn new(disabled: bool, access: bool) -> Self {
        let mut text=String::from("# Source\n\nA visible paragraph for selecting words and copying them.\n\n[Jump to end](#Late-heading).\n\n");
        for i in 0..200 {
            text.push_str(&format!("Paragraph {i:03} keeps its own source context, emphasis and supporting material while the notebook remains open.\n\n"));
            if i % 40 == 0 {
                text.push_str("> A quoted context.\n\n- [x] Completed source task\n- A list item\n\n| Key | Value |\n|---|---|\n| Source | Text |\n\n```rust\nlet kept = true;\n```\n\n");
            }
        }
        text.push_str("## Late heading\n\nA destination near the end.\n\n");
        text.push_str(&"Material following the destination.\n\n".repeat(20));
        let mut app = NoteLabApp::empty();
        app.apply_snapshot(Snapshot::new(vec![Note::new(
            "source".into(),
            "Source.md".into(),
            text,
        )]));
        app.select("source");
        app.read_viewport.disabled = disabled;
        let ctx = egui::Context::default();
        ctx.set_os(egui::os::OperatingSystem::Mac);
        if access {
            ctx.enable_accesskit();
        }
        NoteLabApp::configure_style(&ctx);
        let mut p = Self {
            app,
            ctx,
            out: Default::default(),
            time: 0.0,
            size: Vec2::new(760.0, 520.0),
        };
        p.settle();
        p
    }
    fn frame(&mut self, events: Vec<egui::Event>) {
        self.time += 0.1;
        let modifiers = events
            .iter()
            .find_map(|e| {
                if let egui::Event::Key { modifiers, .. } = e {
                    Some(*modifiers)
                } else {
                    None
                }
            })
            .unwrap_or_default();
        self.out = self.ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, self.size)),
                time: Some(self.time),
                focused: true,
                modifiers,
                events,
                ..Default::default()
            },
            |ctx| {
                self.app.shortcuts(ctx);
                self.app.toolbar(ctx);
                self.app.status(ctx);
                if !self.app.focus {
                    self.app.navigation(ctx);
                    if ctx.screen_rect().width() >= 1050.0 {
                        self.app.connections(ctx);
                    }
                }
                self.app.document(ctx);
            },
        );
    }
    fn settle(&mut self) {
        for _ in 0..5 {
            self.frame(vec![]);
        }
    }
    fn geometry(&self) -> String {
        let mut hash = Sha256::new();
        for p in self
            .ctx
            .tessellate(self.out.shapes.clone(), self.out.pixels_per_point)
        {
            for f in [
                p.clip_rect.min.x,
                p.clip_rect.min.y,
                p.clip_rect.max.x,
                p.clip_rect.max.y,
            ] {
                hash.update(f.to_le_bytes());
            }
            if let egui::epaint::Primitive::Mesh(m) = p.primitive {
                for v in m.vertices {
                    for f in [v.pos.x, v.pos.y, v.uv.x, v.uv.y] {
                        hash.update(f.to_le_bytes());
                    }
                    hash.update(v.color.to_array());
                }
                for i in m.indices {
                    hash.update(i.to_le_bytes());
                }
            }
        }
        format!("{:x}", hash.finalize())
    }
    fn labels(&self) -> Vec<String> {
        let mut labels = self
            .out
            .platform_output
            .accesskit_update
            .as_ref()
            .unwrap()
            .nodes
            .iter()
            .filter_map(|(_, n)| n.label().or(n.value()).map(str::to_owned))
            .collect::<Vec<_>>();
        labels.sort();
        labels
    }
    fn text_rect(&self, text: &str) -> egui::Rect {
        fn find(s: &egui::Shape, text: &str) -> Option<egui::Rect> {
            match s {
                egui::Shape::Text(t) if t.galley.text() == text => {
                    Some(t.galley.mesh_bounds.translate(t.pos.to_vec2()))
                }
                egui::Shape::Vec(v) => v.iter().find_map(|s| find(s, text)),
                _ => None,
            }
        }
        self.out
            .shapes
            .iter()
            .find_map(|s| find(&s.shape, text).filter(|r| s.clip_rect.intersects(*r)))
            .unwrap_or_else(|| panic!("not visible: {text}"))
    }
}

#[test]
fn cached_paragraphs_preserve_geometry_height_and_accessible_content_while_scrolling() {
    for access in [false, true] {
        let mut cached = Page::new(false, access);
        let mut direct = Page::new(true, access);
        for y in [0.0, 500.0, 5000.0, 13000.0, 0.0] {
            for p in [&mut cached, &mut direct] {
                p.app.trail.restore = Some(y);
                p.settle();
            }
            assert!(if access {
                cached.app.read_viewport.skipped == 0
            } else {
                cached.app.read_viewport.skipped > 150
            });
            assert_eq!(
                cached.geometry(),
                direct.geometry(),
                "at {y}, access {access}"
            );
            if access {
                assert_eq!(cached.labels(), direct.labels());
                assert!(cached
                    .labels()
                    .iter()
                    .any(|l| l.starts_with("Paragraph 199")));
            }
        }
    }
}

#[test]
fn note_text_width_scale_style_and_focus_changes_invalidate_measurements() {
    let mut cached = Page::new(false, false);
    let mut direct = Page::new(true, false);
    for case in 0..5 {
        for p in [&mut cached, &mut direct] {
            match case {
                0 => p.size = Vec2::new(1250.0, 800.0),
                1 => p.app.focus = true,
                2 => p.ctx.set_pixels_per_point(1.5),
                3 => {
                    let mut style = (*p.ctx.style()).clone();
                    style.spacing.item_spacing.y = 12.5;
                    p.ctx.set_style(style);
                }
                _ => p
                    .app
                    .buffers
                    .get_mut("source")
                    .unwrap()
                    .text
                    .push_str("\n## Added\n\nA new paragraph with café 🌳.\n"),
            };
            p.settle();
        }
        assert_eq!(cached.geometry(), direct.geometry(), "case {case}");
    }
}

#[test]
fn heading_jump_and_back_preserve_exact_visible_targets_with_cached_paragraphs() {
    let mut cached = Page::new(false, false);
    let mut direct = Page::new(true, false);
    for p in [&mut cached, &mut direct] {
        p.app.select_reference("source", Some("Late heading"), true);
        p.settle();
        p.text_rect("Late heading");
    }
    assert_eq!(cached.geometry(), direct.geometry());
    for p in [&mut cached, &mut direct] {
        let modifiers = egui::Modifiers {
            mac_cmd: true,
            command: true,
            ..Default::default()
        };
        for pressed in [true, false] {
            p.frame(vec![egui::Event::Key {
                key: egui::Key::OpenBracket,
                physical_key: None,
                pressed,
                repeat: false,
                modifiers,
            }]);
        }
        p.settle();
        p.text_rect("Jump to end");
    }
    assert_eq!(cached.geometry(), direct.geometry());
}

#[test]
fn selection_drag_uses_ordinary_widgets_and_copies_the_same_text() {
    let mut cached = Page::new(false, false);
    let mut direct = Page::new(true, false);
    let mut copies = Vec::new();
    for p in [&mut cached, &mut direct] {
        let rect = p.text_rect("A visible paragraph for selecting words and copying them.");
        let start = rect.min + Vec2::new(1.0, 8.0);
        let end = start + Vec2::new(90.0, 0.0);
        p.frame(vec![
            egui::Event::PointerMoved(start),
            egui::Event::PointerButton {
                pos: start,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            },
        ]);
        assert_eq!(p.app.read_viewport.skipped, 0);
        p.frame(vec![egui::Event::PointerMoved(end)]);
        assert_eq!(p.app.read_viewport.skipped, 0);
        p.frame(vec![egui::Event::PointerButton {
            pos: end,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: egui::Modifiers::NONE,
        }]);
        p.frame(vec![egui::Event::Copy]);
        copies.push(
            p.out
                .platform_output
                .commands
                .iter()
                .filter_map(|c| {
                    if let egui::OutputCommand::CopyText(t) = c {
                        Some(t.clone())
                    } else {
                        None
                    }
                })
                .collect::<Vec<_>>(),
        );
    }
    assert!(!copies[0].is_empty());
    assert_eq!(copies[0], copies[1]);
}

#[test]
fn cache_memory_fallback_keeps_the_original_render_path() {
    let mut cached = Page::new(false, false);
    let mut direct = Page::new(true, false);
    let text = format!(
        "# Many paragraphs\n\n{}",
        "x\n\n".repeat(MAX_BYTES / std::mem::size_of::<Option<Vec2>>() + 1)
    );
    assert!(text.len() < crate::storage::MAX_NOTE_BYTES);
    for p in [&mut cached, &mut direct] {
        p.app.buffers.get_mut("source").unwrap().text = text.clone();
        p.settle();
    }
    assert!(cached.app.read_viewport.sizes.is_empty());
    assert_eq!(cached.app.read_viewport.skipped, 0);
    assert_eq!(cached.geometry(), direct.geometry());
}
