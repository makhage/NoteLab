//! Opt-in profile of the Write view on long notes: whole-frame CPU time
//! (UI and tessellation) in Live Preview and Source mode, idle and while
//! typing, plus the cost of building the styled layout description against a
//! plain one. No timing threshold: this records evidence, not a test.
use super::*;
use std::time::Instant;

fn long_note(target: usize) -> String {
    let mut text = String::from("# Long writing\n\n");
    let mut i = 0;
    while text.len() < target {
        text.push_str(&format!(
            "## Section {i}\n\nA paragraph with **strong words**, *emphasis*, `inline code` and a \
             [[Linked note {i}]] that runs on for a while to fill the line. It also points to \
             [a reference](Notes/Ref%20{i}.md).\n\n- First item with a #tag\n- [x] Done task\n\
             > A quoted thought for section {i}.\n\n"
        ));
        i += 1;
    }
    text
}

fn median(mut values: Vec<f64>) -> f64 {
    values.sort_by(f64::total_cmp);
    values[values.len() / 2]
}

/// Preview slice: a note with 200 pictures and 50 tables, the case Live
/// Preview widgets make heavier.
fn media_note() -> String {
    let mut text = String::from("# Pictures and tables\n\nAn opening paragraph to type in.\n\n");
    for i in 0..50 {
        text.push_str(&format!(
            "## Part {i}\n\nSome words before the pictures of part {i}.\n\n"
        ));
        for j in 0..4 {
            text.push_str(&format!(
                "![[pic{}.png|{}]]\n\n",
                (i * 4 + j) % 10,
                200 + 20 * j
            ));
        }
        text.push_str("| Name | Count | Notes |\n| --- | ---: | --- |\n");
        for r in 0..5 {
            text.push_str(&format!(
                "| Row {r} | {} | **bold** and [[Link {i}]] |\n",
                i * r
            ));
        }
        text.push('\n');
    }
    text
}

/// A notebook holding the media note and its ten pictures.
fn media_notebook() -> (tempfile::TempDir, crate::storage::Vault) {
    let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(".test-work");
    std::fs::create_dir_all(&root).unwrap();
    let dir = tempfile::tempdir_in(root).unwrap();
    std::fs::write(dir.path().join("Media.md"), media_note()).unwrap();
    for k in 0..10u8 {
        let picture =
            image::RgbaImage::from_pixel(320, 180, image::Rgba([40 + 20 * k, 90, 160, 255]));
        let mut bytes = std::io::Cursor::new(Vec::new());
        picture
            .write_to(&mut bytes, image::ImageFormat::Png)
            .unwrap();
        std::fs::write(dir.path().join(format!("pic{k}.png")), bytes.into_inner()).unwrap();
    }
    let vault = crate::storage::Vault::open(dir.path()).unwrap();
    (dir, vault)
}

/// Whole-frame times for the media note with the caret in its first
/// paragraph (pictures and tables on screen below it), idle and typing.
fn profile_media(rows: &mut Vec<serde_json::Value>, source: bool, widgets: bool) {
    let (_dir, vault) = media_notebook();
    let snapshot = vault.snapshot().unwrap();
    let id = snapshot.notes[0].id.clone();
    let bytes = snapshot.notes[0].text.len();
    let mut app = NoteLabApp::empty();
    app.vault = Some(vault);
    app.apply_snapshot(snapshot);
    app.select(&id);
    app.notebook_settings.settings.editor.render_widgets = widgets;
    app.mode = Mode::Write;
    app.editor_focus = true;
    let ctx = egui::Context::default();
    ctx.set_os(egui::os::OperatingSystem::Mac);
    NoteLabApp::configure_style(&ctx);
    markdown_style::set_source_mode(&ctx, source);
    let caret = "# Pictures and tables\n\nAn opening paragraph to type in."
        .chars()
        .count();
    let frame = |app: &mut NoteLabApp, n: usize, events: Vec<egui::Event>| {
        let started = Instant::now();
        let out = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    Vec2::new(1280.0, 850.0),
                )),
                time: Some(n as f64 * 0.1),
                focused: true,
                events,
                ..Default::default()
            },
            |ctx| {
                app.update_images(ctx);
                app.toolbar(ctx);
                app.status(ctx);
                app.navigation(ctx);
                app.document(ctx);
            },
        );
        let passes = out.platform_output.num_completed_passes;
        std::hint::black_box(ctx.tessellate(out.shapes, out.pixels_per_point));
        (started.elapsed().as_secs_f64() * 1000.0, passes)
    };
    // Warm up: the file list is read in the background, pictures decode.
    let mut n = 0;
    let warm = Instant::now();
    while warm.elapsed() < std::time::Duration::from_secs(3) {
        let _ = frame(&mut app, n, vec![]);
        n += 1;
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    let editor = link_editor::editor_id(&id);
    let mut state = egui::text_edit::TextEditState::load(&ctx, editor).unwrap_or_default();
    state
        .cursor
        .set_char_range(Some(egui::text::CCursorRange::one(
            egui::text::CCursor::new(caret),
        )));
    state.store(&ctx, editor);
    let (mut idle, mut typing, mut multipass) = (vec![], vec![], 0);
    for k in 0..44 {
        let events = if k >= 24 {
            vec![egui::Event::Text("a".into())]
        } else {
            vec![]
        };
        let (ms, passes) = frame(&mut app, n, events);
        multipass += usize::from(passes > 1 && k >= 8);
        n += 1;
        if (8..24).contains(&k) {
            idle.push(ms);
        } else if k >= 28 {
            typing.push(ms);
        }
    }
    assert!(
        app.buffers[&id].text.len() > bytes,
        "typing reached the editor"
    );
    rows.push(serde_json::json!({
        "bytes": bytes,
        "pictures": 200,
        "tables": 50,
        "measure": "whole_frame",
        "mode": if source { "source" } else if widgets { "live_preview" } else { "live_preview_widgets_off" },
        "idle_median_ms": median(idle),
        "typing_median_ms": median(typing),
        "frames_with_a_second_pass": multipass,
    }));
}

#[test]
#[ignore = "Opt-in Write view CPU profile, not a correctness test"]
fn profile_write_view() {
    let mut rows = vec![];
    for target in [200_000usize, 480_000] {
        let text = long_note(target);
        let (mut live, mut plain, mut folds) = (vec![], vec![], vec![]);
        let mut widgets = vec![];
        for _ in 0..15 {
            let started = Instant::now();
            std::hint::black_box(markdown_style::live(&text, 16.0, 680.0, None));
            live.push(started.elapsed().as_secs_f64() * 1000.0);
            // Slides slice: the folding pass over the whole note.
            let started = Instant::now();
            std::hint::black_box(write_folds::regions(&text));
            folds.push(started.elapsed().as_secs_f64() * 1000.0);
            // Preview slice: finding the widgets (once per text change).
            let started = Instant::now();
            std::hint::black_box(live_widgets::scan(&text));
            widgets.push(started.elapsed().as_secs_f64() * 1000.0);
            let started = Instant::now();
            std::hint::black_box(egui::text::LayoutJob::simple(
                text.clone(),
                egui::FontId::proportional(16.0),
                Color32::BLACK,
                680.0,
            ));
            plain.push(started.elapsed().as_secs_f64() * 1000.0);
        }
        rows.push(serde_json::json!({
            "bytes": text.len(),
            "measure": "layout_job_only",
            "live_preview_median_ms": median(live),
            "plain_median_ms": median(plain),
            "fold_regions_median_ms": median(folds),
            "widget_scan_median_ms": median(widgets),
        }));
        // Then Live Preview with every heading folded, (editing slice) Live
        // Preview and Source with line numbers, and (preview slice) Live
        // Preview without widgets.
        for (source, plain, folded, numbers, widgets) in [
            (false, false, false, false, true),
            (true, false, false, false, true),
            (false, true, false, false, true),
            (false, false, true, false, true),
            (false, false, false, true, true),
            (true, false, false, true, true),
            (false, false, false, false, false),
        ] {
            markdown_style::PLAIN_FOR_PROFILE.with(|p| p.set(plain));
            let mut app = NoteLabApp::empty();
            app.apply_snapshot(Snapshot::new(vec![Note::new(
                "w".into(),
                "Long writing.md".into(),
                text.clone(),
            )]));
            app.select("w");
            app.notebook_settings.settings.editor.render_widgets = widgets;
            app.mode = Mode::Write;
            app.editor_focus = true;
            app.notebook_settings.settings.editor.line_numbers = numbers;
            let ctx = egui::Context::default();
            ctx.set_os(egui::os::OperatingSystem::Mac);
            NoteLabApp::configure_style(&ctx);
            markdown_style::set_source_mode(&ctx, source);
            if folded {
                app.run_fold(&ctx, write_folds::FoldCommand::All);
            }
            let (mut idle, mut typing, mut multipass) = (vec![], vec![], 0);
            for frame in 0..44 {
                let events = if frame >= 24 {
                    vec![egui::Event::Text("a".into())]
                } else {
                    vec![]
                };
                let started = Instant::now();
                let out = ctx.run(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            Vec2::new(1280.0, 850.0),
                        )),
                        time: Some(frame as f64 * 0.1),
                        focused: true,
                        events,
                        ..Default::default()
                    },
                    |ctx| {
                        app.toolbar(ctx);
                        app.status(ctx);
                        app.navigation(ctx);
                        app.document(ctx);
                    },
                );
                multipass +=
                    usize::from(out.platform_output.num_completed_passes > 1 && frame >= 8);
                std::hint::black_box(ctx.tessellate(out.shapes, out.pixels_per_point));
                let ms = started.elapsed().as_secs_f64() * 1000.0;
                if (8..24).contains(&frame) {
                    idle.push(ms);
                } else if frame >= 28 {
                    typing.push(ms);
                }
            }
            assert!(
                app.buffers["w"].text.len() > text.len(),
                "typing reached the editor"
            );
            assert_eq!(
                write_folds::has_folds(&ctx, "w"),
                folded,
                "typing kept the folds"
            );
            rows.push(serde_json::json!({
                "bytes": text.len(),
                "measure": "whole_frame",
                "mode": if plain { "unstyled" } else if source { "source" } else if folded { "live_preview_all_folded" } else if widgets { "live_preview" } else { "live_preview_widgets_off" },
                "line_numbers": numbers,
                "idle_median_ms": median(idle),
                "typing_median_ms": median(typing),
                "frames_with_a_second_pass": multipass,
            }));
            markdown_style::PLAIN_FOR_PROFILE.with(|p| p.set(false));
        }
    }
    // Preview slice: 200 pictures and 50 tables.
    for (source, widgets) in [(false, true), (true, true), (false, false)] {
        profile_media(&mut rows, source, widgets);
    }
    println!(
        "WRITE_PROFILE {}",
        serde_json::json!({
            "optimized": !cfg!(debug_assertions),
            "viewport": [1280, 850],
            "excludes": ["GPU rendering", "window events", "disk I/O", "autosave"],
            "rows": rows,
        })
    );
}
