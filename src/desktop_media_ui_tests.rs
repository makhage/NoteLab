//! Media slice, through the app's real frames: an animated GIF advancing
//! and pausing, reduced motion, PDF previews turning pages, the PDF viewer
//! opening and zooming, and sound and video players (with a fake engine, so
//! nothing sounds).
use super::*;
use crate::desktop::media::{pdf, player};
use std::collections::HashSet;

fn work() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(".test-work")
}
fn notebook(files: &[(&str, &[u8])]) -> tempfile::TempDir {
    let dir = tempfile::tempdir_in(work()).unwrap();
    for (path, bytes) in files {
        let path = dir.path().join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, bytes).unwrap();
    }
    dir
}
/// Textured shapes drawn this frame other than text.
fn pictures(s: &Shell) -> Vec<(egui::TextureId, egui::Rect)> {
    fn visit(shape: &egui::Shape, out: &mut Vec<(egui::TextureId, egui::Rect)>) {
        match shape {
            egui::Shape::Mesh(mesh) if mesh.texture_id != egui::TextureId::default() => {
                out.push((mesh.texture_id, mesh.calc_bounds()));
            }
            egui::Shape::Vec(shapes) => shapes.iter().for_each(|s| visit(s, out)),
            _ => {}
        }
    }
    let mut out = vec![];
    for clipped in &s.output.shapes {
        visit(&clipped.shape, &mut out);
    }
    out
}
/// The texture drawn at about `size`.
fn drawn_at(s: &Shell, size: Vec2) -> Option<egui::TextureId> {
    pictures(s)
        .into_iter()
        .find(|(_, r)| (r.size() - size).length() < 1.0)
        .map(|(t, _)| t)
}
fn until(s: &mut Shell, what: &str, done: impl Fn(&Shell) -> bool) {
    let start = std::time::Instant::now();
    while !done(s) {
        assert!(
            start.elapsed() < Duration::from_secs(15),
            "timed out waiting for {what}"
        );
        std::thread::sleep(Duration::from_millis(15));
        s.frame(vec![]);
    }
}
fn has_node(s: &Shell, name: &str) -> bool {
    s.output
        .platform_output
        .accesskit_update
        .as_ref()
        .is_some_and(|u| u.nodes.iter().any(|(_, n)| n.label() == Some(name)))
}
fn showing(s: &Shell, text: &str) -> bool {
    s.texts().iter().any(|(t, _)| t == text)
}
fn press(s: &mut Shell, key: egui::Key) {
    for pressed in [true, false] {
        s.frame(vec![egui::Event::Key {
            key,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers: Default::default(),
        }]);
    }
}
/// The raster's copy of a texture: its centre pixel.
fn centre(s: &Shell, id: egui::TextureId) -> Option<Color32> {
    let (w, h, px) = s.raster.textures.get(&id)?;
    px.get((h / 2) * w + w / 2).copied()
}
fn repaint_delay(s: &Shell) -> Duration {
    s.output
        .viewport_output
        .get(&egui::ViewportId::ROOT)
        .map_or(Duration::MAX, |v| v.repaint_delay)
}

#[cfg(target_os = "macos")]
fn spin_gif() -> Vec<u8> {
    crate::desktop::media::tests::three_frame_gif(120, 90)
}

#[cfg(target_os = "macos")]
#[test]
fn an_animated_gif_advances_frames_only_on_screen_and_pauses_on_click() {
    let note = "# Welcome\n\n![[spin.gif]]\n";
    let dir = notebook(&[("Welcome.md", note.as_bytes()), ("spin.gif", &spin_gif())]);
    let mut s = Shell::open(dir, Vec2::new(1000.0, 800.0), 1.0);
    s.app.mode = Mode::Read;
    s.settle();
    let size = Vec2::new(120.0, 90.0);
    // Every frame arrives (decoded in the background) and each shows in
    // turn: the harness's clock moves 100 ms a frame, one GIF frame.
    let mut seen = HashSet::new();
    let start = std::time::Instant::now();
    while seen.len() < 3 {
        assert!(start.elapsed() < Duration::from_secs(15), "frames {seen:?}");
        std::thread::sleep(Duration::from_millis(10));
        s.frame(vec![]);
        if let Some(t) = drawn_at(&s, size) {
            seen.insert(t);
        }
    }
    // The red, green and blue frames were uploaded.
    let colours: HashSet<_> = seen.iter().filter_map(|t| centre(&s, *t)).collect();
    assert_eq!(colours.len(), 3, "{colours:?}");
    // The next frame is asked for at its own time, not in a loop.
    let mut delays = vec![];
    for _ in 0..6 {
        s.frame(vec![]);
        delays.push(repaint_delay(&s));
    }
    eprintln!("repaint delays while animating: {delays:?}");
    assert!(
        delays
            .iter()
            .any(|d| *d > Duration::ZERO && *d <= Duration::from_millis(100)),
        "{delays:?}"
    );
    // Its badge pauses it: the picture stays, and no early repaint is asked.
    assert!(has_node(&s, "Pause animation spin.gif"));
    s.click("Pause animation spin.gif");
    assert!(has_node(&s, "Play animation spin.gif"));
    let still = drawn_at(&s, size).unwrap();
    for _ in 0..6 {
        s.frame(vec![]);
        assert_eq!(drawn_at(&s, size), Some(still));
    }
    // Only the app's own quarter-second refresh is left (egui takes a
    // predicted frame time off every delay).
    let idle = repaint_delay(&s);
    assert!(idle >= Duration::from_millis(200), "{idle:?}");
    // A click on the picture itself plays it on.
    s.click("spin.gif");
    assert!(has_node(&s, "Pause animation spin.gif"));
    let mut moved = HashSet::new();
    for _ in 0..6 {
        s.frame(vec![]);
        moved.extend(drawn_at(&s, size));
    }
    assert!(moved.len() >= 2, "{moved:?}");
    // Live Preview plays it too.
    s.app.mode = Mode::Write;
    s.settle();
    let mut live = HashSet::new();
    for _ in 0..8 {
        s.frame(vec![]);
        live.extend(drawn_at(&s, size));
    }
    assert!(live.len() >= 2, "Live Preview animates: {live:?}");
    // Its frames are counted in the picture cache's bounded bytes.
    let (bytes, _) = images::lock(&images::library(&s.ctx)).cache_use();
    assert!(bytes >= 3 * 120 * 90 * 4, "{bytes}");
}

#[cfg(target_os = "macos")]
#[test]
fn reduced_motion_rests_on_the_first_frame_with_a_play_button() {
    let note = "# Welcome\n\n![[spin.gif]]\n";
    let dir = notebook(&[("Welcome.md", note.as_bytes()), ("spin.gif", &spin_gif())]);
    let mut s = Shell::open(dir, Vec2::new(1000.0, 800.0), 1.0);
    let mut next = s.app.notebook_settings.settings.clone();
    next.media.reduce_motion = "on".into();
    s.app.change_settings(&s.ctx.clone(), next);
    s.app.mode = Mode::Read;
    s.settle();
    assert!(!crate::desktop::media::auto_play(&s.ctx));
    let size = Vec2::new(120.0, 90.0);
    until(&mut s, "the picture", |s| drawn_at(s, size).is_some());
    assert!(has_node(&s, "Play animation spin.gif"));
    let first = drawn_at(&s, size).unwrap();
    for _ in 0..8 {
        std::thread::sleep(Duration::from_millis(10));
        s.frame(vec![]);
        assert_eq!(drawn_at(&s, size), Some(first), "it waits on frame one");
    }
    assert!(
        centre(&s, first).is_some_and(|c| c.r() > 200 && c.g() < 60),
        "the first (red) frame"
    );
    // The reader can still play it.
    s.click("Play animation spin.gif");
    let mut seen = HashSet::new();
    let start = std::time::Instant::now();
    while seen.len() < 2 {
        assert!(start.elapsed() < Duration::from_secs(15), "it plays");
        std::thread::sleep(Duration::from_millis(10));
        s.frame(vec![]);
        seen.extend(drawn_at(&s, size));
    }
    // Back to normal motion, and "Play animations" off instead: still waits.
    let mut next = s.app.notebook_settings.settings.clone();
    next.media.reduce_motion = "off".into();
    next.media.play_animations = false;
    s.app.change_settings(&s.ctx.clone(), next);
    s.settle();
    assert!(!crate::desktop::media::auto_play(&s.ctx));
    let mut next = s.app.notebook_settings.settings.clone();
    next.media.play_animations = true;
    s.app.change_settings(&s.ctx.clone(), next);
    s.settle();
    assert!(crate::desktop::media::auto_play(&s.ctx));
}

#[cfg(target_os = "macos")]
fn two_page_pdf() -> Vec<u8> {
    crate::desktop::media::sys::make_pdf(
        &[
            ([300.0, 200.0], [0.9, 0.1, 0.1]),
            ([300.0, 200.0], [0.1, 0.1, 0.9]),
        ],
        None,
    )
    .unwrap()
}

#[cfg(target_os = "macos")]
#[test]
fn a_pdf_preview_draws_its_page_and_turns_pages() {
    let dir = notebook(&[
        ("Welcome.md", b"# Welcome\n\n![[doc.pdf]]\n"),
        ("Second.md", b"# Second\n\n![[doc.pdf#page=2]]\n"),
        ("doc.pdf", &two_page_pdf()),
    ]);
    let mut s = Shell::open(dir, Vec2::new(1000.0, 800.0), 1.0);
    s.app.mode = Mode::Read;
    s.settle();
    // Drawn 560 points wide, at its shape.
    let page = Vec2::new(560.0, 560.0 * 200.0 / 300.0);
    until(&mut s, "page one", |s| {
        showing(s, "PDF · page 1 of 2") && drawn_at(s, page).is_some()
    });
    let red = drawn_at(&s, page).unwrap();
    assert!(centre(&s, red).is_some_and(|c| c.r() > 200 && c.b() < 60));
    assert!(has_node(&s, "doc.pdf, page 1 of 2"));
    for name in [
        "Previous page of doc.pdf",
        "Next page of doc.pdf",
        "Expand doc.pdf",
        "Open doc.pdf",
    ] {
        assert!(has_node(&s, name), "{name}");
    }
    s.click("Next page of doc.pdf");
    until(&mut s, "page two", |s| {
        showing(s, "PDF · page 2 of 2")
            && drawn_at(s, page).is_some_and(|t| centre(s, t).is_some_and(|c| c.b() > 200))
    });
    // At the last page, › does nothing more.
    s.click("Next page of doc.pdf");
    assert!(showing(&s, "PDF · page 2 of 2"));
    s.click("Previous page of doc.pdf");
    until(&mut s, "page one again", |s| {
        showing(s, "PDF · page 1 of 2")
    });
    // `#page=2` starts there.
    s.select("Second.md");
    until(&mut s, "the named page", |s| {
        showing(s, "PDF · page 2 of 2") && drawn_at(s, page).is_some()
    });
    // Live Preview shows the same preview while writing.
    s.app.mode = Mode::Write;
    s.settle();
    until(&mut s, "the preview in Live Preview", |s| {
        showing(s, "PDF · page 2 of 2") && drawn_at(s, page).is_some()
    });
    // Pages are cached by file, page and width, within the bounds.
    let (bytes, entries) = pdf::lock(&pdf::lib(&s.ctx)).cache_use();
    assert!(
        entries >= 2 && bytes >= 2 * 576 * 384 * 4,
        "{bytes} {entries}"
    );
}

#[cfg(target_os = "macos")]
#[test]
fn the_pdf_viewer_opens_pages_through_and_zooms() {
    let dir = notebook(&[
        ("Welcome.md", b"# Welcome\n\n![[doc.pdf]]\n"),
        ("doc.pdf", &two_page_pdf()),
    ]);
    let mut s = Shell::open(dir, Vec2::new(1200.0, 820.0), 1.0);
    s.app.mode = Mode::Read;
    s.settle();
    until(&mut s, "the preview", |s| has_node(s, "Expand doc.pdf"));
    s.click("Expand doc.pdf");
    until(&mut s, "the viewer", |s| {
        has_node(s, "Close PDF viewer") && has_node(s, "doc.pdf, page 1 of 2")
    });
    let viewer = |s: &Shell| pdf::lock(&pdf::lib(&s.ctx)).viewer.clone().unwrap();
    assert_eq!(viewer(&s).page, 1);
    // Thumbnails of every page, the page field and the zoom controls.
    for name in [
        "Go to page 1",
        "Go to page 2",
        "Go to page",
        "Zoom in",
        "Zoom out",
        "Open doc.pdf",
    ] {
        assert!(has_node(&s, name), "{name}");
    }
    // Fit width at first: a 300-point page fills the pane.
    let fit = viewer(&s).drawn_scale;
    assert!(fit > 2.0, "{fit}");
    s.click("Zoom out");
    let smaller = viewer(&s).drawn_scale;
    assert_eq!(smaller, pdf::step_zoom(fit, false));
    s.click("Zoom in");
    assert_eq!(viewer(&s).drawn_scale, pdf::step_zoom(smaller, true));
    s.click("Fit page");
    assert_eq!(viewer(&s).zoom, pdf::Zoom::FitPage);
    // Pages draw as they come into view.
    until(&mut s, "page pictures", |s| {
        pdf::lock(&pdf::lib(&s.ctx)).rendered >= 3
    });
    s.click("Go to page 2");
    until(&mut s, "page two", |s| {
        pdf::lock(&pdf::lib(&s.ctx))
            .viewer
            .as_ref()
            .is_some_and(|v| v.page == 2)
    });
    s.click("Go to page 1");
    until(&mut s, "page one", |s| viewer(s).page == 1);
    // Escape closes it.
    press(&mut s, egui::Key::Escape);
    s.settle();
    assert!(pdf::lock(&pdf::lib(&s.ctx)).viewer.is_none());
    assert!(!has_node(&s, "Close PDF viewer"));
}

#[cfg(target_os = "macos")]
#[test]
fn the_pdf_viewer_finds_text_and_goes_to_its_page() {
    let doc = crate::desktop::media::tests::text_pdf(&[
        "Field notes from the ridge",
        "The transect map",
        "Appendix",
    ]);
    let dir = notebook(&[
        ("Welcome.md", b"# Welcome\n\n![[notes.pdf]]\n"),
        ("notes.pdf", &doc),
    ]);
    let mut s = Shell::open(dir, Vec2::new(1200.0, 820.0), 1.0);
    s.app.mode = Mode::Read;
    s.settle();
    until(&mut s, "the preview", |s| has_node(s, "Expand notes.pdf"));
    s.click("Expand notes.pdf");
    until(&mut s, "the viewer", |s| has_node(s, "Find in PDF"));
    s.click("Find in PDF");
    s.frame(vec![egui::Event::Text("TRANSECT".into())]);
    press(&mut s, egui::Key::Enter);
    let viewer = |s: &Shell| pdf::lock(&pdf::lib(&s.ctx)).viewer.clone().unwrap();
    until(&mut s, "the match", |s| {
        viewer(s).hits.is_some_and(|h| h == vec![(2, 1)]) && viewer(s).page == 2
    });
    assert!(showing(&s, "1 match"));
    assert!(has_node(&s, "Next match") && has_node(&s, "Previous match"));
    // Something that is not there.
    for _ in 0..8 {
        press(&mut s, egui::Key::Backspace);
    }
    s.frame(vec![egui::Event::Text("glacier".into())]);
    press(&mut s, egui::Key::Enter);
    until(&mut s, "no match", |s| showing(s, "No matches"));
}

#[cfg(target_os = "macos")]
#[test]
fn canvas_cards_show_a_pdf_page_and_play_a_gif() {
    let board = r#"{"nodes":[{"id":"d","type":"file","file":"doc.pdf","x":0,"y":0,"width":320,"height":260},{"id":"g","type":"file","file":"spin.gif","x":400,"y":0,"width":240,"height":200}],"edges":[]}"#;
    let dir = notebook(&[
        ("Welcome.md", b"# Welcome\n"),
        ("doc.pdf", &two_page_pdf()),
        ("spin.gif", &spin_gif()),
        ("Board.canvas", board.as_bytes()),
    ]);
    let mut s = Shell::open(dir, Vec2::new(1280.0, 850.0), 1.0);
    let ctx = s.ctx.clone();
    s.app.open_canvas(&ctx, "Board.canvas");
    s.wait_idle();
    until(&mut s, "the page", |s| {
        showing(s, "PDF · page 1 of 2") && pdf::lock(&pdf::lib(&s.ctx)).rendered >= 1
    });
    let card = s.node("file card doc.pdf");
    let red = pictures(&s)
        .into_iter()
        .find(|(t, r)| card.contains_rect(*r) && centre(&s, *t).is_some_and(|c| c.r() > 200))
        .expect("the first page inside its card");
    assert!(
        (red.1.width() / red.1.height() - 1.5).abs() < 0.05,
        "{red:?}"
    );
    // The GIF card moves on its own.
    let gif = s.node("file card spin.gif");
    let mut seen = HashSet::new();
    let start = std::time::Instant::now();
    while seen.len() < 3 {
        assert!(start.elapsed() < Duration::from_secs(15), "{seen:?}");
        std::thread::sleep(Duration::from_millis(10));
        s.frame(vec![]);
        seen.extend(
            pictures(&s)
                .into_iter()
                .filter(|(_, r)| gif.contains_rect(*r))
                .map(|(t, _)| t),
        );
    }
}

#[cfg(target_os = "macos")]
#[test]
fn a_password_protected_pdf_says_so_and_offers_open() {
    let locked =
        crate::desktop::media::sys::make_pdf(&[([100.0, 100.0], [0.0, 1.0, 0.0])], Some("secret"))
            .unwrap();
    let dir = notebook(&[
        ("Welcome.md", b"# Welcome\n\n![[locked.pdf]]\n"),
        ("locked.pdf", &locked),
    ]);
    let mut s = Shell::open(dir, Vec2::new(1000.0, 800.0), 1.0);
    s.app.mode = Mode::Read;
    s.settle();
    until(&mut s, "the card", |s| showing(s, "Password protected"));
    assert!(has_node(&s, "Open locked.pdf"));
}

fn fake(duration: f64, size: Option<[u32; 2]>) -> Arc<player::Fake> {
    Arc::new(player::Fake {
        duration,
        size,
        fail: None,
    })
}
fn playing(s: &Shell) -> usize {
    player::lock(&player::players(&s.ctx)).playing()
}
/// The most pictures any player has uploaded.
fn uploads(s: &Shell) -> u64 {
    let shared = player::players(&s.ctx);
    let p = player::lock(&shared);
    p.ids()
        .into_iter()
        .filter_map(|id| p.handle(id).map(|h| h.uploads))
        .max()
        .unwrap_or(0)
}

#[test]
fn the_sound_player_plays_pauses_seeks_and_never_plays_two_at_once() {
    let dir = notebook(&[
        (
            "Welcome.md",
            b"# Welcome\n\n![[talk.wav]]\n\n![[song.mp3]]\n",
        ),
        ("Second.md", b"# Second\n"),
        ("talk.wav", b"fake"),
        ("song.mp3", b"fake"),
    ]);
    let mut s = Shell::open(dir, Vec2::new(1000.0, 800.0), 1.0);
    player::install_backend(&s.ctx, fake(30.0, None));
    s.app.mode = Mode::Read;
    s.settle();
    until(&mut s, "the players", |s| {
        has_node(s, "Play talk.wav") && showing(s, "Sound · WAV · 0:30")
    });
    // Nothing plays by itself.
    assert_eq!(playing(&s), 0);
    for name in [
        "Position in talk.wav",
        "Volume of talk.wav",
        "Speed 1× for talk.wav",
        "Loop talk.wav",
        "Open talk.wav",
    ] {
        assert!(has_node(&s, name), "{name}");
    }
    s.click("Play talk.wav");
    assert!(has_node(&s, "Pause talk.wav"));
    assert_eq!(playing(&s), 1);
    // Its clock runs.
    until(&mut s, "a second", |s| showing(s, "0:01"));
    // Starting another pauses the first.
    s.click("Play song.mp3");
    assert!(has_node(&s, "Pause song.mp3") && has_node(&s, "Play talk.wav"));
    assert_eq!(playing(&s), 1);
    // Keys while it has focus: Space pauses, → seeks five seconds.
    press(&mut s, egui::Key::Space);
    s.settle();
    assert!(has_node(&s, "Play song.mp3"));
    assert_eq!(playing(&s), 0);
    press(&mut s, egui::Key::ArrowRight);
    s.settle();
    until(&mut s, "the seek", |s| {
        s.texts()
            .iter()
            .any(|(t, _)| t == "0:05" || t == "0:06" || t == "0:07")
    });
    press(&mut s, egui::Key::Space);
    s.settle();
    assert_eq!(playing(&s), 1);
    // Speed and loop.
    s.click("Speed 1× for song.mp3");
    assert!(has_node(&s, "Speed 1.25× for song.mp3"));
    s.click("Loop song.mp3");
    // Live Preview keeps the same player (still playing).
    s.app.mode = Mode::Write;
    s.settle();
    until(&mut s, "the player in Live Preview", |s| {
        has_node(s, "Pause song.mp3")
    });
    assert_eq!(playing(&s), 1);
    // Another note: it stops.
    s.select("Second.md");
    s.settle();
    assert_eq!(playing(&s), 0);
}

#[test]
fn a_video_shows_its_first_picture_then_new_frames_while_playing() {
    let dir = notebook(&[
        ("Welcome.md", b"# Welcome\n\n![[clip.mp4]]\n"),
        ("clip.mp4", b"fake"),
    ]);
    let mut s = Shell::open(dir, Vec2::new(1000.0, 800.0), 1.0);
    player::install_backend(&s.ctx, fake(4.0, Some([64, 36])));
    s.app.mode = Mode::Read;
    s.settle();
    until(&mut s, "the poster", |s| {
        has_node(s, "Video clip.mp4") && uploads(s) >= 1
    });
    // The first picture, at the video's shape.
    let video = s.node("Video clip.mp4");
    assert!(
        (video.width() / video.height() - 64.0 / 36.0).abs() < 0.05,
        "{video:?}"
    );
    let texture = drawn_at(&s, video.size()).expect("drawn in the player");
    assert_eq!(centre(&s, texture).map(|c| c.r()), Some(0), "the poster");
    assert_eq!(uploads(&s), 1);
    // Paused: no new pictures.
    for _ in 0..5 {
        std::thread::sleep(Duration::from_millis(20));
        s.frame(vec![]);
    }
    assert_eq!(uploads(&s), 1);
    s.click("Play clip.mp4");
    until(&mut s, "new frames", |s| uploads(s) >= 4);
    assert!(has_node(&s, "Video clip.mp4, playing"));
    s.frame(vec![]);
    assert!(
        centre(&s, texture).is_some_and(|c| c.r() >= 40),
        "a new frame"
    );
    s.click("Pause clip.mp4");
    let after = uploads(&s);
    for _ in 0..5 {
        std::thread::sleep(Duration::from_millis(40));
        s.frame(vec![]);
    }
    assert!(uploads(&s) <= after + 1, "frames stop when paused");
    // Full width, then over the whole window.
    let before = s.node("Video clip.mp4").width();
    s.click("Full width clip.mp4");
    assert!(s.node("Video clip.mp4").width() > before + 100.0);
    s.click("Full window clip.mp4");
    assert!(has_node(&s, "Close full window"));
    press(&mut s, egui::Key::Escape);
    s.settle();
    assert!(!has_node(&s, "Close full window"));
}

#[test]
fn a_file_that_cannot_play_shows_its_card_with_the_reason() {
    let dir = notebook(&[
        ("Welcome.md", b"# Welcome\n\n![[talk.ogg]]\n"),
        ("talk.ogg", b"fake"),
    ]);
    let mut s = Shell::open(dir, Vec2::new(1000.0, 800.0), 1.0);
    player::install_backend(
        &s.ctx,
        Arc::new(player::Fake {
            duration: 1.0,
            size: None,
            fail: Some("macOS cannot play this file".into()),
        }),
    );
    s.app.mode = Mode::Read;
    s.settle();
    until(&mut s, "the card", |s| {
        showing(
            s,
            "Sound · could not play here: macOS cannot play this file",
        )
    });
    assert!(has_node(&s, "Open talk.ogg"));
}

/// Per-frame cost of the app with an animating GIF and a playing video,
/// against the same notes paused (debug build; `--ignored --nocapture`).
#[cfg(target_os = "macos")]
#[test]
#[ignore = "prints frame timings; run with --ignored --nocapture"]
fn measure_media_frame_cost() {
    fn frames(s: &mut Shell, n: usize, gap: Duration) -> f64 {
        let mut total = Duration::ZERO;
        for _ in 0..n {
            std::thread::sleep(gap);
            let t = std::time::Instant::now();
            s.frame(vec![]);
            total += t.elapsed();
        }
        total.as_secs_f64() * 1000.0 / n as f64
    }
    let gif = crate::desktop::media::tests::three_frame_gif(480, 360);
    let dir = notebook(&[
        (
            "Welcome.md",
            b"# Welcome\n\nA picture that moves.\n\n![[spin.gif]]\n",
        ),
        ("spin.gif", &gif),
    ]);
    let mut s = Shell::open(dir, Vec2::new(1000.0, 800.0), 1.0);
    s.app.mode = Mode::Read;
    s.settle();
    let size = Vec2::new(480.0, 360.0);
    let mut seen = HashSet::new();
    while seen.len() < 3 {
        s.frame(vec![]);
        seen.extend(drawn_at(&s, size));
    }
    let playing = frames(&mut s, 60, Duration::ZERO);
    s.click("Pause animation spin.gif");
    let paused = frames(&mut s, 60, Duration::ZERO);
    println!("GIF 480x360 in Read view: {playing:.2} ms a frame animating, {paused:.2} ms paused");
    let dir = notebook(&[
        ("Welcome.md", b"# Welcome\n\n![[clip.mp4]]\n"),
        ("clip.mp4", b"fake"),
    ]);
    let mut s = Shell::open(dir, Vec2::new(1000.0, 800.0), 1.0);
    player::install_backend(&s.ctx, fake(60.0, Some([1280, 720])));
    s.app.mode = Mode::Read;
    s.settle();
    until(&mut s, "the poster", |s| uploads(s) >= 1);
    let paused = frames(&mut s, 60, Duration::from_millis(16));
    s.click("Play clip.mp4");
    let before = uploads(&s);
    let playing = frames(&mut s, 60, Duration::from_millis(16));
    let got = uploads(&s) - before;
    println!(
        "Video 1280x720 (fake engine) in Read view: {playing:.2} ms a frame playing ({got} pictures uploaded in 60 frames), {paused:.2} ms paused"
    );
}

/// Review renders (`NOTE_LAB_SHOTS=dir`, and `NOTE_LAB_SHOTS_DARK=1` for
/// the dark appearance): a PDF preview, the PDF viewer, the sound player
/// and the video player showing a frame of a generated MP4.
#[cfg(target_os = "macos")]
#[test]
#[ignore = "writes review screenshots; set NOTE_LAB_SHOTS to an output folder"]
fn media_review_shots() {
    let Some(out) = std::env::var_os("NOTE_LAB_SHOTS").map(PathBuf::from) else {
        return;
    };
    fs::create_dir_all(&out).unwrap();
    let tone = if std::env::var_os("NOTE_LAB_SHOTS_DARK").is_some() {
        "dark"
    } else {
        "light"
    };
    let pdf_bytes = crate::desktop::media::sys::make_document_pdf(&[
        [0.16, 0.36, 0.62],
        [0.78, 0.45, 0.16],
        [0.22, 0.52, 0.36],
    ])
    .unwrap();
    let note = "# Field recording\n\nNotes from the ridge survey. The report is below; page 2 has the transect map.\n\n![[Survey report.pdf]]\n";
    let players = "# Interview and drone pass\n\nThe interview with the warden, then the morning drone pass over the ridge.\n\n![[Interview.wav]]\n\n![[Drone pass.mp4]]\n";
    let dir = notebook(&[
        ("Field recording.md", note.as_bytes()),
        ("Interview and drone pass.md", players.as_bytes()),
        ("Survey report.pdf", &pdf_bytes),
        (
            "Interview.wav",
            &crate::desktop::render::text::fixtures::wav(95),
        ),
    ]);
    let colors: Vec<[u8; 3]> = (0..48)
        .map(|i| [40 + i as u8 * 3, 120, 200 - i as u8 * 2])
        .collect();
    crate::desktop::media::av::write_mp4(
        &dir.path().join("Drone pass.mp4"),
        [640, 360],
        24,
        &colors,
    )
    .unwrap();
    let mut s = Shell::open(dir, Vec2::new(1180.0, 900.0), 2.0);
    s.app.mode = Mode::Read;
    s.select("Interview and drone pass.md");
    until(&mut s, "the players", |s| {
        has_node(s, "Video Drone pass.mp4") && uploads(s) >= 1 && showing(s, "Sound · WAV · 1:35")
    });
    for _ in 0..6 {
        std::thread::sleep(Duration::from_millis(30));
        s.frame(vec![]);
    }
    s.shoot(&out.join(format!("media-players-{tone}.png")));
    s.select("Field recording.md");
    until(&mut s, "the page", |s| {
        showing(s, "PDF · page 1 of 3") && pdf::lock(&pdf::lib(&s.ctx)).rendered >= 1
    });
    s.click("Next page of Survey report.pdf");
    until(&mut s, "page two", |s| {
        pdf::lock(&pdf::lib(&s.ctx)).rendered >= 2
    });
    for _ in 0..6 {
        std::thread::sleep(Duration::from_millis(30));
        s.frame(vec![]);
    }
    s.shoot(&out.join(format!("media-pdf-preview-{tone}.png")));
    s.click("Expand Survey report.pdf");
    until(&mut s, "the viewer", |s| {
        has_node(s, "Close PDF viewer") && pdf::lock(&pdf::lib(&s.ctx)).rendered >= 4
    });
    for _ in 0..10 {
        std::thread::sleep(Duration::from_millis(30));
        s.frame(vec![]);
    }
    s.shoot(&out.join(format!("media-pdf-viewer-{tone}.png")));
}
