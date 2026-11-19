//! Media slice: the pure modules (animation timing and bounds, PDF page
//! navigation and zoom, the player's state machine, seeking and time text),
//! and macOS's decoders on real small files made by the tests themselves.
use super::*;

// ---------------------------------------------------------------- animation timing

#[test]
fn frame_delays_read_like_a_browser_and_stay_bounded() {
    assert_eq!(anim::delay(Some(0.05)), 0.05);
    // Zero, missing, tiny and broken delays show for 100 ms.
    for d in [Some(0.0), None, Some(0.01), Some(f64::NAN), Some(-1.0)] {
        assert_eq!(anim::delay(d), 0.1, "{d:?}");
    }
    assert_eq!(anim::delay(Some(3600.0)), 60.0);
}

#[test]
fn timelines_pick_the_due_frame_wrap_and_finish() {
    let t = anim::Timeline::new(&[0.1, 0.2, 0.05], 0);
    assert_eq!(t.frames(), 3);
    assert!((t.duration() - 0.35).abs() < 1e-9);
    let at = |s: f64| t.at(s);
    assert_eq!(at(0.0).0, 0);
    assert!((at(0.0).1.unwrap() - 0.1).abs() < 1e-9);
    assert_eq!(at(0.099).0, 0);
    assert_eq!(at(0.1).0, 1);
    assert!((at(0.15).1.unwrap() - 0.15).abs() < 1e-9);
    assert_eq!(at(0.31).0, 2);
    // For ever: it wraps.
    assert_eq!(at(0.36).0, 0);
    assert_eq!(at(10.0 * 0.35 + 0.12).0, 1);
    // Twice, then it rests on its last frame and asks for nothing more.
    let twice = anim::Timeline::new(&[0.1, 0.1], 2);
    let (frame, next) = twice.at(0.15);
    assert_eq!(frame, 1);
    assert!((next.unwrap() - 0.05).abs() < 1e-9);
    assert_eq!(twice.at(0.45), (1, None));
    // One frame, or none: nothing to schedule.
    assert_eq!(anim::Timeline::new(&[0.1], 0).at(5.0), (0, None));
    assert_eq!(anim::Timeline::new(&[], 0).at(5.0), (0, None));
    // Work per lookup is a binary search over at most MAX_FRAMES starts.
    let long = anim::Timeline::new(&vec![0.02; anim::MAX_FRAMES], 0);
    assert_eq!(long.at(0.02 * 150.0 + 0.001).0, 150);
}

#[test]
fn animation_plans_keep_within_frame_and_memory_bounds() {
    // Small: as decoded.
    assert_eq!(
        anim::plan([320, 240], 30),
        anim::Plan::Animate { size: [320, 240] }
    );
    // Too many frames: the first only, saying why.
    match anim::plan([16, 16], anim::MAX_FRAMES + 1) {
        anim::Plan::Still(why) => assert!(why.contains("201 frames"), "{why}"),
        other => panic!("{other:?}"),
    }
    // A little over the memory bound: frames shrink to fit.
    let anim::Plan::Animate { size } = anim::plan([1000, 1000], 40) else {
        panic!("should shrink");
    };
    assert!(size[0] < 1000 && size[0] >= 500, "{size:?}");
    assert!(size[0] as usize * size[1] as usize * 4 * 40 <= anim::MAX_BYTES);
    // Far over: the first frame only.
    assert!(matches!(
        anim::plan([2048, 2048], 200),
        anim::Plan::Still(_)
    ));
}

#[test]
fn playback_pauses_resumes_and_follows_reduced_motion() {
    let mut p = anim::Playback::new(10.0);
    assert!(p.playing(true));
    assert!((p.elapsed(10.5, true) - 0.5).abs() < 1e-9);
    // A click pauses where it is…
    p.toggle(10.5, true);
    assert!(!p.playing(true));
    assert!((p.elapsed(20.0, true) - 0.5).abs() < 1e-9);
    // …and plays on from there.
    p.toggle(30.0, true);
    assert!(p.playing(true));
    assert!((p.elapsed(30.25, true) - 0.75).abs() < 1e-9);
    // Not playing by itself: rests on the first frame until clicked.
    let mut q = anim::Playback::new(0.0);
    assert!(!q.playing(false));
    assert_eq!(q.elapsed(5.0, false), 0.0);
    q.toggle(5.0, false);
    assert!(q.playing(false));
    assert!((q.elapsed(5.3, false) - 0.3).abs() < 1e-9);
    // The settings: off, reduced by the setting, or by macOS.
    assert!(anim::auto_play(true, "system", false));
    assert!(!anim::auto_play(true, "system", true));
    assert!(!anim::auto_play(true, "on", false));
    assert!(anim::auto_play(true, "off", true));
    assert!(!anim::auto_play(false, "off", false));
}

#[test]
fn animated_pngs_are_told_from_still_ones() {
    let mut still = b"\x89PNG\r\n\x1a\n".to_vec();
    let chunk = |out: &mut Vec<u8>, tag: &[u8], len: u32| {
        out.extend(len.to_be_bytes());
        out.extend(tag);
        out.extend(std::iter::repeat_n(0u8, len as usize + 4));
    };
    chunk(&mut still, b"IHDR", 13);
    let mut animated = still.clone();
    chunk(&mut still, b"IDAT", 4);
    chunk(&mut animated, b"acTL", 8);
    chunk(&mut animated, b"IDAT", 4);
    assert!(!is_apng(&still));
    assert!(is_apng(&animated));
    // A huge chunk length never reads past the bytes.
    let mut hostile = b"\x89PNG\r\n\x1a\n".to_vec();
    hostile.extend(u32::MAX.to_be_bytes());
    hostile.extend(b"zzzz");
    assert!(!is_apng(&hostile));
    if cfg!(target_os = "macos") {
        assert!(system_decodes(&animated) && !system_decodes(&still));
        assert!(system_decodes(b"GIF89a.."));
        assert!(!system_decodes(&[0xFF, 0xD8, 0xFF, 0xE0]));
        assert!(system_decodes(b"RIFF\0\0\0\0WEBPVP8 "));
    }
}

// ---------------------------------------------------------------- PDF navigation

#[test]
fn pdf_zoom_fits_and_steps() {
    let page = [600.0, 800.0];
    assert!((pdf::scale(pdf::Zoom::FitWidth, page, [900.0, 400.0]) - 1.5).abs() < 1e-6);
    assert!((pdf::scale(pdf::Zoom::FitPage, page, [900.0, 400.0]) - 0.5).abs() < 1e-6);
    assert_eq!(pdf::scale(pdf::Zoom::Scale(1.25), page, [1.0, 1.0]), 1.25);
    // Bounded both ways.
    assert_eq!(pdf::scale(pdf::Zoom::Scale(99.0), page, [1.0, 1.0]), 4.0);
    assert_eq!(pdf::step_zoom(1.0, true), 1.1);
    assert_eq!(pdf::step_zoom(1.0, false), 0.9);
    assert_eq!(pdf::step_zoom(1.17, true), 1.25);
    assert_eq!(pdf::step_zoom(4.0, true), 4.0);
    assert_eq!(pdf::step_zoom(0.25, false), 0.25);
}

#[test]
fn pdf_pages_step_parse_and_are_found_by_scroll() {
    assert_eq!(pdf::step_page(1, -1, 5), 1);
    assert_eq!(pdf::step_page(4, 1, 5), 5);
    assert_eq!(pdf::step_page(5, 1, 5), 5);
    assert_eq!(pdf::step_page(3, 1, 0), 1);
    assert_eq!(pdf::parse_page(" 3 ", 9), Some(3));
    assert_eq!(pdf::parse_page("p. 4", 9), Some(4));
    assert_eq!(pdf::parse_page("0", 9), None);
    assert_eq!(pdf::parse_page("10", 9), None);
    assert_eq!(pdf::parse_page("x", 9), None);
    assert_eq!(pdf::width_bucket(1.0), 64);
    assert_eq!(pdf::width_bucket(560.0), 576);
    assert_eq!(pdf::width_bucket(1e9), pdf::MAX_WIDTH);
    assert_eq!(pdf::width_bucket(f32::NAN), 64);
    // Never a side past the GPU's largest texture: a tall page narrows.
    assert_eq!(pdf::fit_width(560.0, 1.5, 8192), 576);
    let w = pdf::fit_width(1856.0, 1.294, 2048);
    assert!(
        w % 64 == 0 && (w as f32 * 1.294) < 2048.0 && w >= 1536,
        "{w}"
    );
    assert!(pdf::fit_width(4000.0, 0.5, 16384) <= pdf::MAX_WIDTH);
    assert!((pdf::fit_width(500.0, 100.0, 2048) as f32 * 100.0) < 2048.0);
    let at = pdf::offsets(&[100.0, 200.0, 50.0], 10.0);
    assert_eq!(at, vec![0.0, 110.0, 320.0, 380.0]);
    assert_eq!(pdf::page_at(&at, 0.0), 1);
    assert_eq!(pdf::page_at(&at, 109.0), 1);
    assert_eq!(pdf::page_at(&at, 110.0), 2);
    assert_eq!(pdf::page_at(&at, 1000.0), 3);
    assert_eq!(pdf::page_at(&at, -50.0), 1);
    assert_eq!(pdf::page_text(2, 9), "PDF · page 2 of 9");
}

#[test]
fn pdf_search_finds_pages_in_any_case_within_a_bound() {
    let pages = vec![
        "Field notes".to_owned(),
        "The Transect map; transect two".to_owned(),
        String::new(),
        "end of transect".to_owned(),
    ];
    assert_eq!(pdf::find(&pages, "TRANSECT", 100), vec![(2, 2), (4, 1)]);
    assert_eq!(pdf::find(&pages, "  ", 100), vec![]);
    assert_eq!(pdf::find(&pages, "transect", 2), vec![(2, 2)]);
    assert_eq!(pdf::found_text(&[]), "No matches");
    assert_eq!(pdf::found_text(&[(2, 1)]), "1 match");
    assert_eq!(pdf::found_text(&[(2, 2)]), "2 matches on 1 page");
    assert_eq!(pdf::found_text(&[(2, 2), (4, 1)]), "3 matches on 2 pages");
}

// ---------------------------------------------------------------- the player

#[test]
fn time_text_speeds_and_seeks() {
    assert_eq!(player::clock(5.9, false), "0:05");
    assert_eq!(player::clock(65.0, false), "1:05");
    assert_eq!(player::clock(3723.0, false), "1:02:03");
    assert_eq!(player::clock(5.0, true), "0:00:05");
    assert_eq!(player::clock(f64::NAN, false), "0:00");
    assert_eq!(player::time_text(5.0, Some(185.0)), "0:05 / 3:05");
    assert_eq!(player::time_text(5.0, Some(3723.0)), "0:00:05 / 1:02:03");
    assert_eq!(player::time_text(5.0, None), "0:05");
    assert_eq!(player::next_speed(1.0), 1.25);
    assert_eq!(player::next_speed(2.0), 0.5);
    assert_eq!(player::next_speed(0.6), 0.75);
    assert_eq!(player::speed_text(1.0), "1×");
    assert_eq!(player::speed_text(0.75), "0.75×");
    assert_eq!(player::speed_text(1.5), "1.5×");
    assert_eq!(player::seek_target(3.0, -5.0, Some(10.0)), 0.0);
    assert_eq!(player::seek_target(8.0, 5.0, Some(10.0)), 10.0);
    assert_eq!(player::seek_target(8.0, 5.0, None), 13.0);
    assert_eq!(player::seek_target(1.0, f64::NAN, None), 0.0);
}

#[test]
fn the_player_state_machine_plays_pauses_ends_and_loops() {
    use player::{Cmd, Model, Status};
    let mut m = Model {
        status: Status::Ready,
        duration: Some(10.0),
        ..Model::default()
    };
    // Nothing plays by itself.
    assert!(!m.playing);
    assert_eq!(m.toggle(), vec![Cmd::Play]);
    m.apply(&Cmd::Play);
    assert!(m.playing);
    assert_eq!(m.toggle(), vec![Cmd::Pause]);
    assert!(m.tick(4.0, true).is_empty());
    assert_eq!(m.position, 4.0);
    assert_eq!(m.seek_by(player::SEEK_STEP), Cmd::Seek(9.0));
    assert_eq!(m.seek_by(-player::SEEK_STEP), Cmd::Seek(0.0));
    m.apply(&Cmd::Volume(3.0));
    m.apply(&Cmd::Rate(9.0));
    assert_eq!((m.volume, m.rate), (1.0, 2.0));
    // At the end it stops there, and play starts again from the top.
    assert!(m.tick(10.0, false).is_empty());
    assert!(!m.playing && m.ended);
    assert_eq!(m.toggle(), vec![Cmd::Seek(0.0), Cmd::Play]);
    m.apply(&Cmd::Play);
    assert!(m.playing && !m.ended && m.position == 0.0);
    // Looping: back to the start instead.
    m.apply(&Cmd::Loop(true));
    assert_eq!(m.tick(9.99, false), vec![Cmd::Seek(0.0), Cmd::Play]);
    assert!(m.playing);
    // Still moving near the end is not the end.
    m.apply(&Cmd::Loop(false));
    assert!(m.tick(9.99, true).is_empty() && m.playing);
    // Video pictures at the file's rate, never above 60 a second.
    let video = Model {
        status: Status::Ready,
        playing: true,
        fps: Some(240.0),
        ..Model::default()
    };
    assert_eq!(
        video.interval(true, true),
        Duration::from_secs_f32(1.0 / 60.0)
    );
    let video = Model {
        fps: Some(24.0),
        ..video
    };
    assert_eq!(
        video.interval(true, true),
        Duration::from_secs_f32(1.0 / 24.0)
    );
    // Off screen or paused: unhurried.
    assert_eq!(video.interval(true, false), Duration::from_millis(200));
    assert_eq!(
        Model::default().interval(true, true),
        Duration::from_millis(50)
    );
}

// ---------------------------------------------------------------- macOS decoders

/// A solid colour's lossless WebP bitstream (VP8L): one-symbol prefix codes,
/// so every pixel costs no bits. Written by hand: ImageIO cannot write WebP.
#[cfg(target_os = "macos")]
fn vp8l_solid(w: u32, h: u32, [r, g, b, a]: [u8; 4]) -> Vec<u8> {
    struct Bits(Vec<u8>, u64, u32);
    impl Bits {
        fn put(&mut self, v: u32, n: u32) {
            self.1 |= u64::from(v) << self.2;
            self.2 += n;
            while self.2 >= 8 {
                self.0.push(self.1 as u8);
                self.1 >>= 8;
                self.2 -= 8;
            }
        }
    }
    let mut bits = Bits(Vec::new(), 0, 0);
    bits.put(0x2f, 8);
    bits.put(w - 1, 14);
    bits.put(h - 1, 14);
    bits.put(u32::from(a != 255), 1);
    bits.put(0, 3);
    // No transforms, no colour cache, no meta prefix codes.
    bits.put(0, 3);
    for v in [g, r, b, a] {
        // Simple code, one symbol, eight bits.
        bits.put(0b101, 3);
        bits.put(u32::from(v), 8);
    }
    // Distance: one symbol, 0.
    bits.put(0b001, 3);
    bits.put(0, 1);
    if bits.2 > 0 {
        bits.0.push(bits.1 as u8);
    }
    bits.0
}
/// An animated WebP of solid frames, each shown for its milliseconds.
#[cfg(target_os = "macos")]
pub(in crate::desktop) fn animated_webp(w: u32, h: u32, frames: &[([u8; 4], u32)]) -> Vec<u8> {
    fn chunk(out: &mut Vec<u8>, tag: &[u8], payload: &[u8]) {
        out.extend(tag);
        out.extend((payload.len() as u32).to_le_bytes());
        out.extend(payload);
        if payload.len() % 2 == 1 {
            out.push(0);
        }
    }
    let u24 = |v: u32| v.to_le_bytes()[..3].to_vec();
    let mut body = b"WEBP".to_vec();
    let mut vp8x = vec![0x02, 0, 0, 0];
    vp8x.extend(u24(w - 1));
    vp8x.extend(u24(h - 1));
    chunk(&mut body, b"VP8X", &vp8x);
    chunk(&mut body, b"ANIM", &[255, 255, 255, 255, 0, 0]);
    for (color, ms) in frames {
        let mut f = Vec::new();
        f.extend(u24(0));
        f.extend(u24(0));
        f.extend(u24(w - 1));
        f.extend(u24(h - 1));
        f.extend(u24(*ms));
        f.push(0b10);
        chunk(&mut f, b"VP8L", &vp8l_solid(w, h, *color));
        chunk(&mut body, b"ANMF", &f);
    }
    let mut out = b"RIFF".to_vec();
    out.extend((body.len() as u32).to_le_bytes());
    out.extend(body);
    out
}
#[cfg(target_os = "macos")]
pub(in crate::desktop) fn solid(w: u32, h: u32, c: [u8; 4]) -> Vec<u8> {
    (0..w * h).flat_map(|_| c).collect()
}
/// A three-frame GIF (red, green, blue; 100 ms each) made by ImageIO.
#[cfg(target_os = "macos")]
pub(in crate::desktop) fn three_frame_gif(w: u32, h: u32) -> Vec<u8> {
    let (r, g, b) = (
        solid(w, h, [230, 30, 30, 255]),
        solid(w, h, [30, 200, 60, 255]),
        solid(w, h, [40, 60, 230, 255]),
    );
    sys::encode(
        "com.compuserve.gif",
        [w, h],
        &[(&r, 0.1), (&g, 0.1), (&b, 0.1)],
    )
    .expect("ImageIO writes GIF")
}
/// A small PDF with a line of real text on each page (Helvetica), written
/// by hand so search has words to find.
#[cfg(target_os = "macos")]
pub(in crate::desktop) fn text_pdf(lines: &[&str]) -> Vec<u8> {
    let mut objects: Vec<String> = vec![
        "<< /Type /Catalog /Pages 2 0 R >>".into(),
        String::new(),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".into(),
    ];
    let mut kids = Vec::new();
    for line in lines {
        let content = format!("BT /F1 18 Tf 30 100 Td ({line}) Tj ET");
        objects.push(format!(
            "<< /Length {} >>\nstream\n{content}\nendstream",
            content.len()
        ));
        let contents = objects.len();
        objects.push(format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 400 200] /Contents {contents} 0 R /Resources << /Font << /F1 3 0 R >> >> >>"
        ));
        kids.push(format!("{} 0 R", objects.len()));
    }
    objects[1] = format!(
        "<< /Type /Pages /Kids [{}] /Count {} >>",
        kids.join(" "),
        lines.len()
    );
    let mut out = b"%PDF-1.4\n".to_vec();
    let mut offsets = Vec::new();
    for (i, body) in objects.iter().enumerate() {
        offsets.push(out.len());
        out.extend(format!("{} 0 obj\n{body}\nendobj\n", i + 1).bytes());
    }
    let xref = out.len();
    out.extend(format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).bytes());
    for o in offsets {
        out.extend(format!("{o:010} 00000 n \n").bytes());
    }
    out.extend(
        format!(
            "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n",
            objects.len() + 1
        )
        .bytes(),
    );
    out
}

#[cfg(target_os = "macos")]
#[test]
fn pdfkit_reads_each_pages_text_for_search() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("notes.pdf");
    std::fs::write(&path, text_pdf(&["Field notes", "The transect map"])).unwrap();
    // CoreGraphics reads the same file.
    assert_eq!(sys::Pdf::open(&path).unwrap().pages(), 2);
    let pages = av::pdf_text(&path, 100, 1 << 20).unwrap();
    assert_eq!(pages.len(), 2);
    assert!(pages[1].contains("transect"), "{pages:?}");
    assert_eq!(pdf::find(&pages, "Transect", 10), vec![(2, 1)]);
    // Bounded by pages.
    assert_eq!(av::pdf_text(&path, 1, 1 << 20).unwrap().len(), 1);
    let locked = dir.path().join("locked.pdf");
    std::fs::write(
        &locked,
        sys::make_pdf(&[([100.0, 100.0], [0.0, 1.0, 0.0])], Some("pw")).unwrap(),
    )
    .unwrap();
    assert!(av::pdf_text(&locked, 10, 1 << 20).is_err());
}

#[cfg(target_os = "macos")]
fn first_pixel(d: &images::Decoded) -> [u8; 4] {
    [d.rgba[0], d.rgba[1], d.rgba[2], d.rgba[3]]
}
#[cfg(target_os = "macos")]
fn close(a: [u8; 4], b: [u8; 4], within: u8) -> bool {
    a.iter().zip(b).all(|(x, y)| x.abs_diff(y) <= within)
}

#[cfg(target_os = "macos")]
#[test]
fn a_three_frame_gif_decodes_with_its_timing_and_every_frame() {
    let gif = three_frame_gif(12, 8);
    let d = images::decode(&gif).unwrap();
    assert_eq!((d.size, d.original), ([12, 8], [12, 8]));
    assert!(d.premultiplied);
    assert!(
        close(first_pixel(&d), [230, 30, 30, 255], 2),
        "{:?}",
        first_pixel(&d)
    );
    let frames = d.animation.expect("an animation");
    assert_eq!(frames.delays, vec![0.1, 0.1, 0.1]);
    assert_eq!((frames.loops, frames.size, frames.note), (0, [12, 8], None));
    // The other frames, decoded from the file in order.
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("spin.gif");
    std::fs::write(&path, &gif).unwrap();
    let mut got = Vec::new();
    decode_frames(&path, [12, 8], &AtomicBool::new(false), |i, px| {
        got.push((i, [px[0], px[1], px[2], px[3]]));
        true
    })
    .unwrap();
    assert_eq!(got.len(), 2);
    assert!(
        close(got[0].1, [30, 200, 60, 255], 2) && close(got[1].1, [40, 60, 230, 255], 2),
        "{got:?}"
    );
    // Cancelled: nothing more.
    let mut more = 0;
    decode_frames(&path, [12, 8], &AtomicBool::new(true), |_, _| {
        more += 1;
        true
    })
    .unwrap();
    assert_eq!(more, 0);
}

#[cfg(target_os = "macos")]
#[test]
fn animated_png_and_webp_play_and_heic_tiff_ico_decode() {
    let (r, g) = (
        solid(10, 6, [250, 0, 0, 255]),
        solid(10, 6, [0, 0, 250, 255]),
    );
    // Animated PNG (ImageIO writes it).
    let apng = sys::encode("public.png", [10, 6], &[(&r, 0.05), (&g, 0.25)]).unwrap();
    assert!(is_apng(&apng));
    let d = images::decode(&apng).unwrap();
    let f = d.animation.expect("animated PNG");
    assert_eq!(f.delays.len(), 2);
    assert!((f.delays[1] - 0.25).abs() < 1e-6, "{:?}", f.delays);
    // Animated WebP (written by hand above; macOS reads WebP but cannot write it).
    let webp = animated_webp(9, 7, &[([0, 200, 0, 255], 40), ([200, 0, 200, 255], 300)]);
    let d = images::decode(&webp).expect("ImageIO reads an animated WebP");
    assert_eq!(d.size, [9, 7]);
    assert!(
        close(first_pixel(&d), [0, 200, 0, 255], 2),
        "{:?}",
        first_pixel(&d)
    );
    let f = d.animation.expect("animated WebP");
    assert_eq!(f.delays.len(), 2);
    assert!(
        (f.delays[0] - 0.04).abs() < 1e-6 && (f.delays[1] - 0.3).abs() < 1e-6,
        "{:?}",
        f.delays
    );
    // HEIC, a still: when this Mac can write it.
    if sys::writable_types().iter().any(|t| t == "public.heic") {
        let heic = sys::encode(
            "public.heic",
            [64, 48],
            &[(&solid(64, 48, [20, 120, 220, 255]), 0.0)],
        )
        .unwrap();
        let d = images::decode(&heic).unwrap();
        assert!(d.animation.is_none());
        assert_eq!(d.original, [64, 48]);
        assert!(
            close(first_pixel(&d), [20, 120, 220, 255], 8),
            "{:?}",
            first_pixel(&d)
        );
    } else {
        eprintln!("skipped: this Mac's ImageIO cannot write HEIC, so no HEIC was made to read");
    }
    // A HEIC sequence animates.
    if sys::writable_types().iter().any(|t| t == "public.heics") {
        let heics = sys::encode(
            "public.heics",
            [16, 16],
            &[
                (&solid(16, 16, [250, 0, 0, 255]), 0.1),
                (&solid(16, 16, [0, 250, 0, 255]), 0.1),
            ],
        )
        .unwrap();
        let d = images::decode(&heics).unwrap();
        assert_eq!(d.animation.map(|f| f.delays.len()), Some(2));
    } else {
        eprintln!("skipped: this Mac's ImageIO cannot write HEIC sequences");
    }
    // TIFF and ICO.
    let tiff = sys::encode("public.tiff", [10, 6], &[(&r, 0.0)]).unwrap();
    let d = images::decode(&tiff).unwrap();
    assert!(d.animation.is_none() && close(first_pixel(&d), [250, 0, 0, 255], 1));
    let ico = sys::encode(
        "com.microsoft.ico",
        [32, 32],
        &[(&solid(32, 32, [0, 0, 250, 255]), 0.0)],
    )
    .unwrap();
    let d = images::decode(&ico).unwrap();
    assert_eq!(d.original, [32, 32]);
    // Rubbish says so.
    assert!(images::decode(b"RIFF\0\0\0\0WEBPjunk").is_err());
}

#[cfg(target_os = "macos")]
#[test]
fn system_pictures_shrink_and_refuse_like_the_others() {
    // Over 2048 px: shrunk through the draw size.
    let wide = sys::encode(
        "public.tiff",
        [3000, 10],
        &[(&solid(3000, 10, [9, 9, 9, 255]), 0.0)],
    )
    .unwrap();
    let d = images::decode(&wide).unwrap();
    assert_eq!(d.original, [3000, 10]);
    assert_eq!(d.size[0], images::MAX_SIDE);
    // An animation over the frame bound: the first frame and a note.
    // Each frame lights a different pixel, so none can be merged away.
    let frames: Vec<Vec<u8>> = (0..anim::MAX_FRAMES + 2)
        .map(|i| {
            let mut f = solid(16, 16, [0, 0, 0, 255]);
            f[(i % 256) * 4..(i % 256) * 4 + 3].copy_from_slice(&[255, 255, 255]);
            f
        })
        .collect();
    let list: Vec<(&[u8], f64)> = frames.iter().map(|f| (f.as_slice(), 0.02)).collect();
    let gif = sys::encode("com.compuserve.gif", [16, 16], &list).unwrap();
    let d = images::decode(&gif).unwrap();
    let f = d.animation.unwrap();
    assert!(
        f.delays.is_empty() && f.note.as_deref().is_some_and(|n| n.contains("202 frames")),
        "{f:?}"
    );
}

#[cfg(target_os = "macos")]
#[test]
fn pdf_pages_are_counted_measured_drawn_and_locked_ones_refused() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("two.pdf");
    let bytes = sys::make_pdf(
        &[
            ([200.0, 100.0], [1.0, 0.0, 0.0]),
            ([100.0, 300.0], [0.0, 0.0, 1.0]),
        ],
        None,
    )
    .unwrap();
    std::fs::write(&path, bytes).unwrap();
    let doc = sys::Pdf::open(&path).unwrap();
    assert_eq!(doc.pages(), 2);
    assert_eq!(doc.page_size(1), Some([200.0, 100.0]));
    assert_eq!(doc.page_size(2), Some([100.0, 300.0]));
    assert_eq!(doc.page_size(3), None);
    let (size, px) = doc.render(2, 50).unwrap();
    assert_eq!(size, [50, 150]);
    let mid = ((75 * 50 + 25) * 4) as usize;
    assert_eq!(&px[mid..mid + 4], &[0, 0, 255, 255]);
    // The margin is the page's white.
    assert_eq!(&px[..4], &[255, 255, 255, 255]);
    assert!(doc.render(0, 50).is_none() && doc.render(3, 50).is_none());
    let locked = dir.path().join("locked.pdf");
    std::fs::write(
        &locked,
        sys::make_pdf(&[([100.0, 100.0], [0.0, 1.0, 0.0])], Some("secret")).unwrap(),
    )
    .unwrap();
    assert_eq!(sys::Pdf::open(&locked).err(), Some(sys::PdfError::Locked));
    let junk = dir.path().join("junk.pdf");
    std::fs::write(
        &junk,
        b"%PDF-1.4\n1 0 obj << /Type /Pages /Count 3 >> endobj\n%%EOF\n",
    )
    .unwrap();
    assert!(sys::Pdf::open(&junk).is_err());
    assert!(sys::Pdf::open(&dir.path().join("missing.pdf")).is_err());
}

#[cfg(target_os = "macos")]
#[test]
fn rotated_pdf_pages_land_upright() {
    use sys::{page_transform, CGRect};
    let crop = CGRect::new(10.0, 20.0, 100.0, 50.0);
    let map = |t: sys::CGAffineTransform, x: f64, y: f64| {
        (t.a * x + t.c * y + t.tx, t.b * x + t.d * y + t.ty)
    };
    // Upright: the crop box's corner goes to the origin, scaled.
    let t = page_transform(crop, 0, 2.0);
    assert_eq!(map(t, 10.0, 20.0), (0.0, 0.0));
    assert_eq!(map(t, 110.0, 70.0), (200.0, 100.0));
    // A quarter turn clockwise: displayed 50 wide and 100 tall; the page's
    // top left lands top right, its bottom left top left.
    assert_eq!(sys::displayed_size(crop, 90), [50.0, 100.0]);
    let t = page_transform(crop, 90, 1.0);
    assert_eq!(map(t, 10.0, 70.0), (50.0, 100.0));
    assert_eq!(map(t, 10.0, 20.0), (0.0, 100.0));
    assert_eq!(map(t, 110.0, 20.0), (0.0, 0.0));
    let t = page_transform(crop, 180, 1.0);
    assert_eq!(map(t, 10.0, 20.0), (100.0, 50.0));
    let t = page_transform(crop, -90, 1.0);
    assert_eq!(map(t, 10.0, 20.0), (50.0, 0.0));
}

#[cfg(target_os = "macos")]
#[test]
fn avfoundation_reads_a_generated_mp4_and_wav_without_playing_them() {
    let dir = tempfile::tempdir().unwrap();
    let mp4 = dir.path().join("clip.mp4");
    let colors: Vec<[u8; 3]> = (0..30)
        .map(|i| if i < 15 { [220, 40, 40] } else { [40, 40, 220] })
        .collect();
    match av::write_mp4(&mp4, [64, 48], 30, &colors) {
        Ok(()) => {
            let probe = av::probe(&mp4).unwrap();
            assert_eq!(probe.size, Some([64, 48]));
            assert!(
                probe.duration.is_some_and(|d| (d - 1.0).abs() < 0.05),
                "{probe:?}"
            );
            assert!(
                probe.fps.is_some_and(|f| (f - 30.0).abs() < 1.0),
                "{probe:?}"
            );
            // The first picture, without playing.
            let player = av::AvPlayer::open(&mp4, true).unwrap();
            let (size, px) = player.poster(640).unwrap();
            assert_eq!(size, [64, 48]);
            let (mut r, mut b) = (0u64, 0u64);
            for p in px.chunks_exact(4) {
                r += u64::from(p[0]);
                b += u64::from(p[2]);
            }
            assert!(r > 2 * b, "the first frames are red: {r} {b}");
        }
        Err(e) => eprintln!("skipped: AVAssetWriter could not write an MP4 here ({e})"),
    }
    let wav = dir.path().join("talk.wav");
    std::fs::write(&wav, super::super::render::text::fixtures::wav(2)).unwrap();
    let probe = av::probe(&wav).unwrap();
    assert_eq!((probe.duration, probe.size), (Some(2.0), None));
    // A file macOS cannot play is refused with a reason.
    let ogg = dir.path().join("x.ogg");
    std::fs::write(&ogg, b"OggS not really").unwrap();
    assert!(av::probe(&ogg).is_err());
}

/// Decode timings for WebP, HEIC, GIF and PDF pages (best in release):
/// `cargo test --release --lib measure_media -- --ignored --nocapture`.
#[cfg(target_os = "macos")]
#[test]
#[ignore = "prints decode timings; run with --ignored --nocapture"]
fn measure_media_decoding() {
    fn time(label: &str, runs: u32, mut f: impl FnMut()) {
        f();
        let start = Instant::now();
        for _ in 0..runs {
            f();
        }
        println!(
            "{label}: {:.2} ms",
            start.elapsed().as_secs_f64() * 1000.0 / f64::from(runs)
        );
    }
    // A 1600×1200 picture with detail, so the codecs have work to do.
    let (w, h) = (1600u32, 1200u32);
    let px: Vec<u8> = (0..w * h)
        .flat_map(|i| {
            let (x, y) = (i % w, i / w);
            [
                (x * 255 / w) as u8,
                (y * 255 / h) as u8,
                ((x ^ y) & 255) as u8,
                255,
            ]
        })
        .collect();
    if let Some(heic) = sys::encode("public.heic", [w, h], &[(&px, 0.0)]) {
        time("HEIC 1600x1200 decode", 10, || {
            images::decode(&heic).unwrap();
        });
    }
    let webp = animated_webp(
        1600,
        1200,
        &[([10, 200, 30, 255], 100), ([200, 10, 30, 255], 100)],
    );
    time("animated WebP 1600x1200 first frame", 10, || {
        images::decode(&webp).unwrap();
    });
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("webp.webp");
    std::fs::write(&path, &webp).unwrap();
    time("animated WebP 1600x1200 second frame", 10, || {
        decode_frames(&path, [1600, 1200], &AtomicBool::new(false), |_, _| true).unwrap();
    });
    let gif = three_frame_gif(480, 360);
    time("GIF 480x360 decode (first frame)", 20, || {
        images::decode(&gif).unwrap();
    });
    let path = dir.path().join("doc.pdf");
    let pages: Vec<([f64; 2], [f64; 3])> = (0..20)
        .map(|i| ([612.0, 792.0], [i as f64 / 20.0, 0.4, 0.6]))
        .collect();
    std::fs::write(&path, sys::make_pdf(&pages, None).unwrap()).unwrap();
    time("PDF open", 20, || {
        sys::Pdf::open(&path).unwrap();
    });
    let doc = sys::Pdf::open(&path).unwrap();
    time("PDF letter page at 1152 px wide", 20, || {
        doc.render(3, 1152).unwrap();
    });
    time("PDF letter page at 256 px wide (thumbnail)", 20, || {
        doc.render(3, 256).unwrap();
    });
}
