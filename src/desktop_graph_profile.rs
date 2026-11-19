//! Opt-in CPU profile of the real egui graph and tessellator. Layout is fixed so
//! before/after runs compare the same work without a racing simulation or GPU.
use super::*;
use sha2::{Digest, Sha256};
use std::time::Instant;

fn fixture(count: usize) -> Harness {
    let mut h = Harness::new();
    h.snapshot = Snapshot::new(
        (0..count)
            .map(|i| {
                Note::new(
                    format!("n{i:05}"),
                    format!("Notes/N{i:05}.md"),
                    format!(
                        "# Note {i:05}\n\n[[N{:05}]] [[N{:05}]] [[N{:05}]]",
                        (i + 1) % count,
                        (i + 17) % count,
                        (i + 97) % count
                    ),
                )
            })
            .collect(),
    );
    h.current = format!("n{:05}", count / 2);
    h.graph.data = Arc::new(GraphData::project(&h.snapshot, &Projection::default()));
    h.graph.key = Some(Key {
        revision: h.snapshot.graph_revision.clone(),
        local: None,
        query: String::new(),
        hide_orphans: false,
        attachments: false,
        unresolved: false,
        // Panes slice.
        directions: (true, true, true),
        tag_nodes: false,
    });
    let width = (count as f32).sqrt().ceil() as usize;
    let positions: Vec<_> = (0..count)
        .map(|i| {
            Vec2::new(
                (i % width) as f32 - width as f32 * 0.5,
                (i / width) as f32 - width as f32 * 0.5,
            ) * 45.0
        })
        .collect();
    let (tx, commands) = mpsc::channel();
    h.commands = commands;
    h.graph.worker = Some(Worker {
        tx,
        frame: Arc::new(Mutex::new(Frame {
            positions: positions.into(),
            running: false,
        })),
    });
    h
}

fn tessellate(h: &Harness) -> Vec<egui::ClippedPrimitive> {
    h.ctx
        .tessellate(h.output.shapes.clone(), h.output.pixels_per_point)
}

fn geometry(primitives: &[egui::ClippedPrimitive]) -> (usize, usize, String) {
    let mut digest = Sha256::new();
    let mut vertices = 0;
    let mut indices = 0;
    for p in primitives {
        for value in [
            p.clip_rect.min.x,
            p.clip_rect.min.y,
            p.clip_rect.max.x,
            p.clip_rect.max.y,
        ] {
            digest.update(value.to_le_bytes());
        }
        if let egui::epaint::Primitive::Mesh(mesh) = &p.primitive {
            vertices += mesh.vertices.len();
            indices += mesh.indices.len();
            for v in &mesh.vertices {
                for value in [v.pos.x, v.pos.y, v.uv.x, v.uv.y] {
                    digest.update(value.to_le_bytes());
                }
                digest.update(v.color.to_array());
            }
            for i in &mesh.indices {
                digest.update(i.to_le_bytes());
            }
        } else {
            panic!("The graph profile must contain only native egui meshes");
        }
    }
    (vertices, indices, format!("{:x}", digest.finalize()))
}

#[test]
fn edge_cache_matches_uncached_geometry_through_view_and_graph_changes() {
    let mut cached = fixture(320);
    let mut direct = fixture(320);
    for case in 0..14 {
        for h in [&mut cached, &mut direct] {
            match case {
                1 => h.graph.pan = Vec2::new(31.0, -17.0),
                2 => h.graph.zoom = 0.63,
                3 => h.graph.arrows = true,
                4 => h.graph.node_scale = 1.8,
                5 => h.graph.edge_scale = 2.0,
                6 => h.current = "n00100".into(),
                7 => h.size = Vec2::new(840.0, 580.0),
                8 => h.ctx.set_pixels_per_point(1.5),
                9 => {
                    let mut data = (*h.graph.data).clone();
                    data.edges.reverse();
                    data.edges.truncate(700);
                    h.graph.data = Arc::new(data);
                }
                10 => {
                    let mut frame = h.graph.worker.as_ref().unwrap().frame.lock().unwrap();
                    Arc::make_mut(&mut frame.positions)[100] += Vec2::new(87.0, -42.0);
                }
                11 => h
                    .ctx
                    .options_mut(|o| o.tessellation_options.feathering = false),
                12 => {
                    h.graph
                        .worker
                        .as_ref()
                        .unwrap()
                        .frame
                        .lock()
                        .unwrap()
                        .running = true
                }
                13 => {
                    h.graph
                        .worker
                        .as_ref()
                        .unwrap()
                        .frame
                        .lock()
                        .unwrap()
                        .running = false;
                    h.graph.edge_cache = EdgeCache::default();
                    h.graph.edge_cache.limit_bytes = 1;
                }
                _ => {}
            }
        }
        // Compare both the invalidation frame and the subsequent cache hits.
        // The control redraws identical source primitives without caching.
        for pass in 0..3 {
            let point = cached.node(170);
            let events = if case == 6 {
                vec![egui::Event::PointerMoved(point)]
            } else {
                vec![egui::Event::PointerGone]
            };
            cached.frame(events.clone());
            direct.graph.edge_cache = EdgeCache::default();
            direct.frame(events);
            assert_eq!(
                geometry(&tessellate(&cached)),
                geometry(&tessellate(&direct)),
                "cache must preserve final geometry in case {case}, pass {pass}"
            );
        }
        assert_eq!(
            cached.graph.edge_cache.ready(),
            case < 12,
            "settled views cache; moving or over-budget views do not"
        );
    }
}

#[test]
fn a_large_overview_stays_within_its_geometry_budget() {
    // Zoomed all the way out on 10,000 notes, marks are specks: they shrink
    // and drop their paper rims, so the frame tessellates a bounded mesh
    // (about 320k vertices; 1.56M before marks had a level of detail).
    let mut h = fixture(10_000);
    h.graph.auto_fit = true;
    h.graph.initial_fit = true;
    h.frame(vec![egui::Event::PointerGone]);
    h.frame(vec![egui::Event::PointerGone]);
    let (vertices, _, _) = geometry(&tessellate(&h));
    assert!(vertices < 450_000, "{vertices} vertices");
}

#[test]
fn a_large_filtered_and_grouped_overview_queries_once_and_stays_within_budget() {
    use crate::graph_preferences::{GraphGroup, GroupColor};
    // 10,000 notes with a search filter that keeps them all and three
    // groups (words, a path, a pattern): each query reads the notebook once,
    // on the first frame; later frames only draw.
    let mut h = fixture(10_000);
    h.graph.key = None;
    h.graph.query = "-nothing-has-this-word".into();
    h.graph.groups = vec![
        GraphGroup {
            query: "\"Note 01\"".into(),
            color: GroupColor::Red,
        },
        GraphGroup {
            query: "path:Notes/N02".into(),
            color: GroupColor::Teal,
        },
        GraphGroup {
            query: "/N0[3-4]\\d{3}/".into(),
            color: GroupColor::Purple,
        },
    ];
    let start = Instant::now();
    h.frame(vec![egui::Event::PointerGone]);
    let first = start.elapsed();
    assert_eq!(h.graph.queries.runs, 4);
    assert_eq!(h.graph.data.nodes.len(), 10_000);
    let coloured = |c: GroupColor| {
        h.graph
            .group_state
            .colors
            .iter()
            .filter(|g| **g == Some(c))
            .count()
    };
    assert_eq!(
        (
            coloured(GroupColor::Red),
            coloured(GroupColor::Teal),
            coloured(GroupColor::Purple)
        ),
        (1000, 1000, 2000)
    );
    // The fixed grid layout, as in the unfiltered budget test.
    let width = 100;
    let positions: Vec<_> = (0..10_000)
        .map(|i| Vec2::new((i % width) as f32 - 50.0, (i / width) as f32 - 50.0) * 45.0)
        .collect();
    let (tx, commands) = mpsc::channel();
    h.commands = commands;
    h.graph.worker = Some(Worker {
        tx,
        frame: Arc::new(Mutex::new(Frame {
            positions: positions.into(),
            running: false,
        })),
    });
    h.graph.auto_fit = true;
    h.graph.initial_fit = true;
    let start = Instant::now();
    for _ in 0..5 {
        h.frame(vec![egui::Event::PointerGone]);
    }
    let later = start.elapsed() / 5;
    assert_eq!(h.graph.queries.runs, 4, "frames never run queries");
    let (vertices, _, _) = geometry(&tessellate(&h));
    assert!(vertices < 450_000, "{vertices} vertices");
    eprintln!(
        "GRAPH_FILTER_PROFILE first_frame_ms={:.1} later_frame_ms={:.1} vertices={vertices} optimized={}",
        first.as_secs_f64() * 1e3,
        later.as_secs_f64() * 1e3,
        !cfg!(debug_assertions)
    );
}

#[test]
#[ignore = "opt-in rendering profile; no timing threshold in the test suite"]
fn profile_graph_render() {
    let mut rows = vec![];
    for count in [1_000, 5_000, 10_000] {
        let mut h = fixture(count);
        for mode in [
            "overview",
            "detail",
            "hover",
            "all_labels",
            "pan",
            "arranging",
        ] {
            h.graph.auto_fit = mode == "overview";
            h.graph.initial_fit = true;
            h.graph.pan = Vec2::ZERO;
            h.graph.zoom = 1.0;
            h.graph.labels = if mode == "all_labels" {
                LabelMode::All
            } else {
                LabelMode::Auto
            };
            h.graph
                .worker
                .as_ref()
                .unwrap()
                .frame
                .lock()
                .unwrap()
                .running = mode == "arranging";
            h.frame(vec![egui::Event::PointerGone]);
            if mode == "hover" {
                // Odd grid widths put the canvas center between nodes. Target
                // an actual central node at every size, not an empty grid cell.
                let frame = h.graph.worker.as_ref().unwrap().frame();
                let at = frame
                    .positions
                    .iter()
                    .enumerate()
                    .min_by(|a, b| a.1.length_sq().total_cmp(&b.1.length_sq()))
                    .unwrap()
                    .0;
                h.frame(vec![egui::Event::PointerMoved(h.node(at))]);
            }
            for _ in 0..12 {
                if mode == "pan" {
                    h.graph.pan.x += 3.0;
                }
                h.frame(vec![]);
                std::hint::black_box(tessellate(&h));
            }
            let mut ui_us = Vec::new();
            let mut mesh_us = Vec::new();
            let mut total_us = Vec::new();
            let mut cached_frames = 0;
            for _ in 0..60 {
                if mode == "pan" {
                    h.graph.pan.x += 3.0;
                }
                let start = Instant::now();
                h.frame(vec![]);
                cached_frames += usize::from(h.graph.edge_cache.ready());
                ui_us.push(start.elapsed().as_secs_f64() * 1e6);
                let start = Instant::now();
                std::hint::black_box(tessellate(&h));
                mesh_us.push(start.elapsed().as_secs_f64() * 1e6);
                total_us.push(ui_us.last().unwrap() + mesh_us.last().unwrap());
            }
            ui_us.sort_by(f64::total_cmp);
            mesh_us.sort_by(f64::total_cmp);
            total_us.sort_by(f64::total_cmp);
            let (vertices, indices, digest) = geometry(&tessellate(&h));
            rows.push(serde_json::json!({
                "notes": count, "edges": h.graph.data.edges.len(), "mode": mode,
                "frames": 60, "ui_median_us": ui_us[30], "ui_p95_us": ui_us[57],
                "mesh_median_us": mesh_us[30], "mesh_p95_us": mesh_us[57],
                "total_median_us": total_us[30], "total_p95_us": total_us[57],
                "cached_frames": cached_frames,
                "vertices": vertices, "indices": indices, "geometry_sha256": digest,
            }));
        }
    }
    let result = serde_json::json!({
        "profile": "fixed-layout-egui-cpu-v4", "optimized": !cfg!(debug_assertions),
        "manifest_dir": env!("CARGO_MANIFEST_DIR"), "package": env!("CARGO_PKG_NAME"),
        "viewport": [1100, 720], "rows": rows,
        "excludes": ["GPU rendering", "window events", "layout simulation", "indexing", "retrieval"]
    });
    println!(
        "GRAPH_RENDER_PROFILE {}",
        serde_json::to_string(&result).unwrap()
    );
}
