//! Appshell slice: the translucent window, end to end through the app's own
//! frames (the `Shell` harness): the Settings switch, the desk fills, the
//! paper, what the window is told, Reduce transparency and the cost per
//! frame. Real frosted glass needs a real window; the review shots paint a
//! stand-in backdrop (a wallpaper under the modelled material) instead.
use super::*;
use crate::desktop::appshell::{self, Glass, Why};
use std::path::PathBuf;

const SIZE: Vec2 = Vec2::new(1280.0, 820.0);

/// The first filled rectangle painted under `at` with at least `area`:
/// a panel's own fill, painted before anything inside it.
fn fill_at(s: &Shell, at: egui::Pos2, area: f32) -> Color32 {
    fn visit(shape: &egui::Shape, at: egui::Pos2, area: f32) -> Option<Color32> {
        match shape {
            egui::Shape::Rect(r) if r.rect.contains(at) && r.rect.area() >= area => Some(r.fill),
            egui::Shape::Vec(v) => v.iter().find_map(|s| visit(s, at, area)),
            _ => None,
        }
    }
    s.output
        .shapes
        .iter()
        .find_map(|c| visit(&c.shape, at, area))
        .unwrap_or_else(|| panic!("nothing painted under {at:?}"))
}
/// (toolbar, sidebar, Connections rail, status bar, paper) fills.
fn fills(s: &Shell) -> [Color32; 5] {
    [
        fill_at(s, egui::pos2(640.0, 20.0), 20_000.0),
        fill_at(s, egui::pos2(90.0, 420.0), 20_000.0),
        fill_at(s, egui::pos2(1200.0, 420.0), 20_000.0),
        fill_at(s, egui::pos2(640.0, 810.0), 20_000.0),
        fill_at(s, egui::pos2(640.0, 600.0), 100_000.0),
    ]
}
/// Whether an accessible control with this name exists (visible or not).
fn has_node(s: &Shell, name: &str) -> bool {
    let update = s.output.platform_output.accesskit_update.as_ref().unwrap();
    update
        .nodes
        .iter()
        .any(|(_, n)| n.label().or(n.value()) == Some(name))
}
/// The commands this frame sent to the main window.
fn commands(s: &Shell) -> Vec<egui::ViewportCommand> {
    s.output
        .viewport_output
        .get(&egui::ViewportId::ROOT)
        .map(|v| v.commands.clone())
        .unwrap_or_default()
}
/// Run frames, keeping every command sent to the main window.
fn frames(s: &mut Shell, events: Vec<Vec<egui::Event>>) -> Vec<egui::ViewportCommand> {
    let mut sent = vec![];
    for e in events {
        s.frame(e);
        sent.extend(commands(s));
    }
    for _ in 0..4 {
        s.frame(vec![]);
        sent.extend(commands(s));
    }
    sent
}
fn transparent(sent: &[egui::ViewportCommand]) -> Vec<bool> {
    sent.iter()
        .filter_map(|c| match c {
            egui::ViewportCommand::Transparent(on) => Some(*on),
            _ => None,
        })
        .collect()
}
/// Click the accessible control with this name, keeping the commands sent.
fn click(s: &mut Shell, name: &str) -> Vec<egui::ViewportCommand> {
    let at = s.node(name).center();
    let press = |pressed| egui::Event::PointerButton {
        pos: at,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: Default::default(),
    };
    frames(
        s,
        vec![
            vec![egui::Event::PointerMoved(at)],
            vec![press(true)],
            vec![press(false)],
            vec![egui::Event::PointerGone],
        ],
    )
}
/// Open Settings and bring "Translucent window" into view through search.
fn settings_at_glass(s: &mut Shell) {
    s.frame(vec![egui::Event::Key {
        key: egui::Key::Comma,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::COMMAND,
    }]);
    s.settle();
    assert!(s.app.settings_open());
    let field = s.node("Search settings").center();
    s.frame(vec![egui::Event::PointerMoved(field)]);
    for pressed in [true, false] {
        s.frame(vec![egui::Event::PointerButton {
            pos: field,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        }]);
    }
    s.frame(vec![egui::Event::Text("translucent".into())]);
    s.settle();
    // The search result, then the row on its page, brought into view.
    let result = s.text("Translucent window").center();
    s.frame(vec![egui::Event::PointerMoved(result)]);
    for pressed in [true, false] {
        s.frame(vec![egui::Event::PointerButton {
            pos: result,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        }]);
    }
    s.frame(vec![egui::Event::PointerGone]);
    for _ in 0..8 {
        s.frame(vec![]);
    }
    assert_eq!(s.app.settings_page(), Some("Appearance"));
}

#[test]
fn toggling_the_translucent_window_turns_the_desk_to_glass_and_keeps_the_paper_opaque() {
    let mut s = Shell::eight(SIZE, 1.0);
    // As a window that opened transparent (the setting was on at launch).
    s.app.appshell.opened_glass = true;
    let sent = frames(&mut s, vec![]);
    // Off: the window is told it is opaque, every fill is.
    assert_eq!(transparent(&sent), [false]);
    let off = fills(&s);
    assert!(off.iter().all(|c| c.a() == 255), "{off:?}");
    assert_eq!(off[0], theme::nav());
    assert_eq!(off[2], theme::rail());
    assert_eq!(off[4], theme::paper());

    settings_at_glass(&mut s);
    s.text("Translucent window");
    assert!(!has_node(&s, "Glass strength"), "no strength while off");
    let sent = click(&mut s, "Translucent window");
    assert!(s.app.workbench.app.translucent_window);
    assert_eq!(
        transparent(&sent),
        [true],
        "the live window turns see-through"
    );
    let on = fills(&s);
    for (i, c) in on[..4].iter().enumerate() {
        assert!(c.a() < 255 && c.a() >= 70, "desk area {i}: {c:?}");
    }
    assert_eq!(on[0], theme::desk());
    assert_eq!(on[1], theme::desk());
    assert_eq!(on[2], theme::rail_fill());
    assert_eq!(on[3], theme::status_fill());
    assert_ne!(on[0], off[0]);
    assert_eq!(on[4], theme::paper(), "the paper stays opaque");
    assert_eq!(on[4].a(), 255);
    assert!(has_node(&s, "Glass strength"));
    s.text("The desktop shows through frosted glass behind the sidebars, toolbar and status bar. Notes stay on opaque paper.");

    // Stronger glass shows more of the desktop.
    let before = on[0].a();
    s.app.workbench.app.glass_strength = 1.0;
    s.settle();
    assert!(fills(&s)[0].a() < before);

    // Off again: opaque at once, and the window is told.
    let sent = click(&mut s, "Translucent window");
    assert!(!s.app.workbench.app.translucent_window);
    assert_eq!(transparent(&sent), [false]);
    assert_eq!(fills(&s), off);
}

#[test]
fn a_window_that_opened_opaque_turns_see_through_after_reopening() {
    let mut s = Shell::eight(SIZE, 1.0);
    let off = fills(&s);
    settings_at_glass(&mut s);
    let sent = click(&mut s, "Translucent window");
    assert!(s.app.workbench.app.translucent_window, "the choice is kept");
    assert!(
        transparent(&sent).is_empty(),
        "an opaque window is left alone"
    );
    assert_eq!(s.app.appshell.glass, Some(Glass::Opaque(Why::NextLaunch)));
    assert_eq!(fills(&s), off);
    s.text("Takes effect when you reopen the window (quit Note Lab and open it again).");
}

#[test]
fn reduce_transparency_draws_the_window_opaque_and_says_why() {
    let mut s = Shell::eight(SIZE, 1.0);
    s.app.appshell.opened_glass = true;
    s.app.workbench.app.translucent_window = true;
    let sent = frames(&mut s, vec![]);
    assert_eq!(transparent(&sent), [true]);
    let glass = fills(&s);
    assert!(glass[0].a() < 255);
    // Reduce transparency turns on in System Settings: noticed on the frames
    // the app paints anyway, within two seconds (frames here are 0.1 s).
    appshell::TEST_REDUCE.with(|r| r.set(true));
    let sent = frames(&mut s, vec![vec![]; 24]);
    assert_eq!(transparent(&sent), [false]);
    assert!(fills(&s).iter().all(|c| c.a() == 255));
    settings_at_glass(&mut s);
    s.text("Reduce transparency is on in System Settings ▸ Accessibility ▸ Display, so the window stays opaque.");
    assert!(!has_node(&s, "Glass strength"));
    // And off again: the glass comes back.
    appshell::TEST_REDUCE.with(|r| r.set(false));
    let sent = frames(&mut s, vec![vec![]; 24]);
    assert_eq!(transparent(&sent), [true]);
    assert_eq!(fills(&s)[0], glass[0]);
}

/// The glass adds no work per frame: its opacity is worked out when its
/// inputs change, not on every frame, and idle frames still wait the app's
/// usual quarter second (no continuous repaints).
/// An idle window sleeps until its next check for outside changes instead
/// of redrawing four times a second; input, unsaved writing and background
/// work bring back the quick wake-up.
#[test]
fn an_idle_window_sleeps_until_the_next_check() {
    let delay = |s: &Shell| s.output.viewport_output[&egui::ViewportId::ROOT].repaint_delay;
    let mut s = Shell::eight(SIZE, 1.0);
    s.wait_idle();
    s.app.last_input = Instant::now() - Duration::from_secs(10);
    s.app.last_refresh = Instant::now();
    s.frame(vec![]);
    assert!(delay(&s) >= Duration::from_secs(2), "{:?}", delay(&s));
    // Recent input: the quick wake-up serves timers that follow it.
    s.frame(vec![egui::Event::PointerMoved(egui::pos2(400.0, 300.0))]);
    assert!(delay(&s) <= Duration::from_millis(250), "{:?}", delay(&s));
    // Unsaved writing keeps it too, with no input (once hover animations
    // from the pointer have finished).
    s.settle();
    s.app.last_input = Instant::now() - Duration::from_secs(10);
    s.app.last_refresh = Instant::now();
    s.frame(vec![]);
    assert!(delay(&s) >= Duration::from_secs(2), "{:?}", delay(&s));
    let id = s.app.current.clone().unwrap();
    let text = s.app.buffers[&id].text.clone() + " more";
    s.app.buffers.get_mut(&id).unwrap().text = text;
    s.app.last_edit = Instant::now();
    s.frame(vec![]);
    assert!(delay(&s) <= Duration::from_millis(250), "{:?}", delay(&s));
}

#[test]
fn translucency_costs_nothing_per_frame_and_never_forces_repaints() {
    let mut s = Shell::eight(SIZE, 1.0);
    // Wall-clock timers (the idle check for outside changes, whose worker asks
    // for a repaint when it finishes) must not fire between these frames.
    s.app.frozen_now = Some(std::time::Instant::now());
    s.app.appshell.opened_glass = true;
    s.app.workbench.app.translucent_window = true;
    // Let the opening work (scan, layout) finish: a worker that completes
    // between frames asks for a repaint, which is not what this test measures.
    s.wait_idle();
    let runs = appshell::ALPHA_RUNS.with(|r| r.get());
    for _ in 0..30 {
        s.frame(vec![]);
        let delay = s.output.viewport_output[&egui::ViewportId::ROOT].repaint_delay;
        assert!(delay >= Duration::from_millis(200), "{delay:?}");
    }
    assert_eq!(appshell::ALPHA_RUNS.with(|r| r.get()), runs, "no new work");
    // A new strength is worked out once.
    s.app.workbench.app.glass_strength = 0.9;
    s.settle();
    assert_eq!(appshell::ALPHA_RUNS.with(|r| r.get()), runs + 1);
}

#[test]
fn settings_search_finds_the_translucent_window() {
    let found = crate::desktop::shell_view::search_results("frosted", &[]);
    assert!(found
        .iter()
        .any(|r| r.0 == "Appearance" && r.1 == "Translucent window"));
    let found = crate::desktop::shell_view::search_results("glass strength", &[]);
    assert_eq!(found[0].1, "Glass strength");
}

// ---------------------------------------------------------------- review

/// A stand-in for the frosted desktop behind the window: a vivid wallpaper
/// under the material as `appshell` models it for contrast.
fn backdrop(ctx: &egui::Context, dark: bool) {
    let screen = ctx.screen_rect();
    let painter = ctx.layer_painter(egui::LayerId::background());
    let mut mesh = egui::Mesh::default();
    let (cols, rows) = (24u32, 14u32);
    let colour = |u: f32, v: f32| {
        // Sunset bands with a diagonal wash: blue, magenta, orange, teal.
        let stops = [
            [24.0, 52.0, 140.0],
            [190.0, 40.0, 140.0],
            [250.0, 150.0, 40.0],
            [20.0, 160.0, 150.0],
        ];
        let t = ((u * 0.55 + v * 0.75) * 3.0).clamp(0.0, 2.999);
        let (i, f) = (t.floor() as usize, t.fract());
        let c: [f32; 3] = [0, 1, 2].map(|k| stops[i][k] + (stops[i + 1][k] - stops[i][k]) * f);
        Color32::from_rgb(c[0] as u8, c[1] as u8, c[2] as u8)
    };
    for y in 0..=rows {
        for x in 0..=cols {
            let (u, v) = (x as f32 / cols as f32, y as f32 / rows as f32);
            mesh.colored_vertex(
                egui::pos2(
                    screen.left() + u * screen.width(),
                    screen.top() + v * screen.height(),
                ),
                colour(u, v),
            );
        }
    }
    for y in 0..rows {
        for x in 0..cols {
            let i = y * (cols + 1) + x;
            mesh.add_triangle(i, i + 1, i + cols + 1);
            mesh.add_triangle(i + 1, i + cols + 2, i + cols + 1);
        }
    }
    painter.add(mesh);
    let base = if dark { [30, 31, 34] } else { [246, 246, 248] };
    painter.rect_filled(
        screen,
        0,
        Color32::from_rgb(base[0], base[1], base[2]).gamma_multiply(0.8),
    );
}
/// One frame over the backdrop, recorded for the capture like `Shell::frame`.
fn frame_over(s: &mut Shell, dark: bool) {
    s.time += 0.1;
    let mut viewports = egui::ViewportIdMap::default();
    viewports.insert(
        egui::ViewportId::ROOT,
        egui::ViewportInfo {
            native_pixels_per_point: Some(s.ppp),
            ..Default::default()
        },
    );
    let input = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, s.size)),
        focused: true,
        time: Some(s.time),
        viewports,
        ..Default::default()
    };
    let app = &mut s.app;
    s.output = s.ctx.run(input, |ctx| {
        backdrop(ctx, dark);
        app.draw(ctx);
    });
    s.raster.textures(&s.output.textures_delta);
    s.frames.push(egui::FullOutput {
        textures_delta: s.output.textures_delta.clone(),
        pixels_per_point: s.ppp,
        ..Default::default()
    });
}
fn shoot_over(s: &mut Shell, dark: bool, path: &std::path::Path) {
    for _ in 0..3 {
        frame_over(s, dark);
    }
    let mut frames = s.frames.clone();
    frames.last_mut().unwrap().shapes = s.output.shapes.clone();
    let px = [
        (s.size.x * s.ppp).round() as u32,
        (s.size.y * s.ppp).round() as u32,
    ];
    let _ = std::fs::remove_file(path);
    super::offscreen::capture(&s.ctx, &frames, px, path).expect("offscreen capture");
}

/// Review renders: the translucent palette over the stand-in backdrop at
/// the default and the strongest glass, and Settings ▸ Appearance ▸ Window,
/// in light and dark (`NOTE_LAB_SHOTS=dir`).
#[test]
#[ignore = "writes review screenshots; set NOTE_LAB_SHOTS to an output folder"]
fn translucent_window_review_shots() {
    let Some(out) = std::env::var_os("NOTE_LAB_SHOTS").map(PathBuf::from) else {
        return;
    };
    std::fs::create_dir_all(&out).unwrap();
    for dark in [false, true] {
        let tone = if dark { "dark" } else { "light" };
        let mut s = Shell::eight(SIZE, 2.0);
        if dark {
            s.ctx.set_theme(egui::Theme::Dark);
        }
        s.app.appshell.opened_glass = true;
        s.app.workbench.app.translucent_window = true;
        s.settle();
        shoot_over(&mut s, dark, &out.join(format!("glass-{tone}.png")));
        s.app.workbench.app.glass_strength = 1.0;
        s.settle();
        shoot_over(
            &mut s,
            dark,
            &out.join(format!("glass-strongest-{tone}.png")),
        );
        s.app.workbench.app.translucent_window = false;
        s.settle();
        shoot_over(&mut s, dark, &out.join(format!("glass-off-{tone}.png")));
        s.app.workbench.app.translucent_window = true;
        s.app.workbench.app.glass_strength = appshell::DEFAULT_STRENGTH;
        s.settle();
        settings_at_glass(&mut s);
        // Down to the end of the page, so the whole Window section shows.
        let at = s.node("Translucent window").center();
        s.frame(vec![egui::Event::PointerMoved(at)]);
        s.frame(vec![egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: Vec2::new(0.0, -600.0),
            modifiers: Default::default(),
        }]);
        // Past the search's brief outline of the row.
        for _ in 0..20 {
            s.frame(vec![]);
        }
        shoot_over(&mut s, dark, &out.join(format!("settings-{tone}.png")));
    }
}

/// Frame times with the glass off and on (CPU side of each frame: the app's
/// frame and egui's tessellation), idle and typing. Prints; opt-in.
#[test]
#[ignore = "prints frame times"]
fn translucent_window_frame_times() {
    fn run(on: bool, typing: bool) -> (Duration, Duration) {
        let mut s = Shell::eight(SIZE, 2.0);
        s.app.appshell.opened_glass = true;
        s.app.workbench.app.translucent_window = on;
        s.app.mode = Mode::Write;
        s.settle();
        let mut times = vec![];
        for i in 0..240 {
            let events = if typing {
                vec![egui::Event::Text(if i % 9 == 8 { " " } else { "a" }.into())]
            } else {
                vec![]
            };
            let start = std::time::Instant::now();
            s.frame(events);
            let shapes = std::mem::take(&mut s.output.shapes);
            let _ = s.ctx.tessellate(shapes, s.ppp);
            times.push(start.elapsed());
        }
        times.drain(..40);
        times.sort();
        (times[times.len() / 2], times[times.len() * 95 / 100])
    }
    for typing in [false, true] {
        let off = run(false, typing);
        let on = run(true, typing);
        println!(
            "{}: glass off median {:?} p95 {:?}; on median {:?} p95 {:?}",
            if typing { "typing" } else { "idle" },
            off.0,
            off.1,
            on.0,
            on.1
        );
    }
}
