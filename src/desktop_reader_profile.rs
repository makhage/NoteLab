//! Opt-in profile of full document UI generation and CPU tessellation.
use super::*;
use sha2::{Digest, Sha256};

fn geometry(primitives: &[egui::ClippedPrimitive]) -> String {
    let mut hash = Sha256::new();
    for p in primitives {
        for f in [
            p.clip_rect.min.x,
            p.clip_rect.min.y,
            p.clip_rect.max.x,
            p.clip_rect.max.y,
        ] {
            hash.update(f.to_le_bytes());
        }
        if let egui::epaint::Primitive::Mesh(mesh) = &p.primitive {
            for v in &mesh.vertices {
                for f in [v.pos.x, v.pos.y, v.uv.x, v.uv.y] {
                    hash.update(f.to_le_bytes());
                }
                hash.update(v.color.to_array());
            }
            for i in &mesh.indices {
                hash.update(i.to_le_bytes());
            }
        } else {
            panic!("expected only native meshes");
        }
    }
    format!("{:x}", hash.finalize())
}

#[test]
#[ignore = "Opt-in long-note CPU profile, not a correctness test"]
fn profile_long_read() {
    for paragraphs in [100, 1000, 10000] {
        let mut text = String::from("# Long reading\n\n");
        for i in 0..paragraphs {
            text.push_str(&format!("Paragraph {i:05} follows an idea through its evidence, context and related questions. Keep the original material available while reading.\n\n"));
        }
        assert!(text.len() < crate::storage::MAX_NOTE_BYTES);
        let mut app = NoteLabApp::empty();
        app.apply_snapshot(Snapshot::new(vec![Note::new(
            "source".into(),
            "Long reading.md".into(),
            text.clone(),
        )]));
        app.select("source");
        let ctx = egui::Context::default();
        ctx.set_os(egui::os::OperatingSystem::Mac);
        NoteLabApp::configure_style(&ctx);
        let mut times = Vec::new();
        let mut digest = String::new();
        let mut cold = 0.0;
        let mut min_skipped = usize::MAX;
        for frame in 0..26 {
            let started = Instant::now();
            let out = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        Vec2::new(760.0, 520.0),
                    )),
                    time: Some(frame as f64 * 0.1),
                    focused: true,
                    ..Default::default()
                },
                |ctx| {
                    app.toolbar(ctx);
                    app.status(ctx);
                    app.navigation(ctx);
                    app.document(ctx);
                },
            );
            let meshes = ctx.tessellate(out.shapes, out.pixels_per_point);
            let elapsed = started.elapsed().as_secs_f64() * 1000.0;
            if frame == 0 {
                cold = elapsed;
            }
            if frame >= 6 {
                min_skipped = min_skipped.min(app.read_viewport.skipped);
                times.push(elapsed);
            }
            if frame == 25 {
                digest = geometry(&meshes);
            }
        }
        times.sort_by(f64::total_cmp);
        println!(
            "READER_PROFILE {}",
            serde_json::json!({"package":env!("CARGO_PKG_NAME"),"manifest":env!("CARGO_MANIFEST_DIR"),"paragraphs":paragraphs,"source_bytes":text.len(),"source_words":text.split_whitespace().count(),"source_sha256":crate::revision(&text),"cold_ms":cold,"median_ms":(times[9]+times[10])/2.0,"p95_ms":times[18],"measured_frames":times.len(),"min_skipped":min_skipped,"geometry_sha256":digest})
        );
    }
}
