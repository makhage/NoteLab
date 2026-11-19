//! Media slice: animated pictures, every picture format macOS reads, PDF
//! page previews and a PDF viewer, and sound and video players in notes.
//!
//! All of it uses macOS's own frameworks, reached without new crates:
//! ImageIO and CoreGraphics (`desktop_media_sys.rs`) and AVFoundation
//! (`desktop_media_av.rs`). Other platforms keep the cards they had. The
//! timing, bounds and state machines are pure modules with their own tests.
//!
//! Hooks elsewhere (each marked "Media slice"): `desktop.rs` declares this
//! module and calls `update_media` once a frame; `desktop_images.rs` sends
//! formats it does not decode here and draws animation frames;
//! `desktop_canvas.rs` draws PDF pages on file cards; Live Preview leaves a
//! click that paused an animation alone; settings gain a `media` section.
use super::*;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

#[path = "desktop_media_anim.rs"]
pub(super) mod anim;
#[cfg(target_os = "macos")]
#[path = "desktop_media_av.rs"]
pub(super) mod av;
#[path = "desktop_media_pdf.rs"]
pub(super) mod pdf;
#[path = "desktop_media_player.rs"]
pub(super) mod player;
#[cfg(target_os = "macos")]
#[path = "desktop_media_sys.rs"]
pub(super) mod sys;
#[cfg(test)]
#[path = "desktop_media_tests.rs"]
pub(super) mod tests;

// ---------------------------------------------------------------- motion

#[derive(Clone, Copy, Debug)]
struct Motion {
    auto: bool,
    system_reduces: bool,
    checked: Option<Instant>,
    /// graphlabels: motion is reduced (the setting, or macOS when it follows).
    reduced: bool,
}
fn motion_id() -> egui::Id {
    egui::Id::new("media_motion")
}
/// graphlabels: whether motion is reduced this frame (the graph's labels
/// then appear and go without fading).
pub(super) fn reduced_motion(ctx: &egui::Context) -> bool {
    ctx.data(|d| d.get_temp::<Motion>(motion_id()))
        .is_some_and(|m| m.reduced)
}
/// Whether animations play by themselves this frame.
pub(super) fn auto_play(ctx: &egui::Context) -> bool {
    ctx.data(|d| d.get_temp::<Motion>(motion_id()))
        .is_none_or(|m| m.auto)
}

/// macOS's Reduce motion (Accessibility ▸ Display), read through
/// `NSWorkspace` by message: a cheap property read.
fn system_reduces_motion() -> bool {
    #[cfg(target_os = "macos")]
    {
        use objc2::msg_send;
        use objc2::runtime::{AnyClass, AnyObject, Bool};
        let Some(class) = AnyClass::get(c"NSWorkspace") else {
            return false;
        };
        // SAFETY: `sharedWorkspace` returns the shared instance (or nil,
        // checked); the property is a plain BOOL read.
        unsafe {
            let shared: *mut AnyObject = msg_send![class, sharedWorkspace];
            if shared.is_null() {
                return false;
            }
            let reduce: Bool = msg_send![shared, accessibilityDisplayShouldReduceMotion];
            reduce.as_bool()
        }
    }
    #[cfg(not(target_os = "macos"))]
    {
        false
    }
}

/// A click that paused or played an animation this frame: Live Preview then
/// leaves it alone rather than selecting the picture's Markdown.
pub(super) fn took_click(ctx: &egui::Context, response: &egui::Response) -> bool {
    ctx.data(|d| d.get_temp::<egui::Id>(egui::Id::new("media_took_click"))) == Some(response.id)
}
pub(super) fn take_click(ctx: &egui::Context, id: egui::Id) {
    ctx.data_mut(|d| d.insert_temp(egui::Id::new("media_took_click"), id));
}

impl NoteLabApp {
    /// Media slice, once a frame after everything is drawn: the motion
    /// setting, the PDF viewer and full-window video, and pausing players
    /// that left the view.
    pub(super) fn update_media(&mut self, ctx: &egui::Context) {
        let settings = &self.notebook_settings.settings.media;
        let mut m = ctx
            .data(|d| d.get_temp::<Motion>(motion_id()))
            .unwrap_or(Motion {
                auto: true,
                system_reduces: false,
                checked: None,
                reduced: false,
            });
        if m.checked
            .is_none_or(|t| t.elapsed() > Duration::from_secs(2))
        {
            m.system_reduces = system_reduces_motion();
            m.checked = Some(Instant::now());
        }
        m.auto = anim::auto_play(
            settings.play_animations,
            &settings.reduce_motion,
            m.system_reduces,
        );
        // graphlabels: the same choice, for the graph's label fades.
        m.reduced = !anim::auto_play(true, &settings.reduce_motion, m.system_reduces);
        ctx.data_mut(|d| d.insert_temp(motion_id(), m));
        pdf::viewer(ctx);
        player::full_window(ctx);
        // What the window shows: another note, view or tab pauses players.
        let view = {
            use std::hash::{Hash, Hasher};
            let mut h = std::collections::hash_map::DefaultHasher::new();
            self.current.hash(&mut h);
            (self.mode as u8).hash(&mut h);
            canvas_view::is_open(ctx).hash(&mut h);
            table::is_open(ctx).hash(&mut h);
            h.finish()
        };
        let hidden = ctx.input(|i| i.viewport().minimized == Some(true));
        let players = player::players(ctx);
        player::lock(&players).end_frame(view, hidden);
        let pdfs = pdf::lib(ctx);
        pdf::lock(&pdfs).next_frame();
        ctx.data_mut(|d| d.remove::<egui::Id>(egui::Id::new("media_took_click")));
    }
}

/// Settings ▸ Appearance: how animations play.
pub(super) fn settings_rows(ui: &mut egui::Ui, m: &mut crate::settings_media::Media) {
    ui.add_space(12.0);
    ui.label(RichText::new("Motion").size(14.5).color(ink()));
    ui.add_space(2.0);
    ui.checkbox(&mut m.play_animations, "Play animations");
    chrome::note(
        ui,
        "GIF, animated WebP and animated PNG pictures move by themselves. Off, they wait on their first frame; click one to play it.",
    );
    ui.add_space(6.0);
    ui.label(RichText::new("Reduce motion").size(13.0).color(ink()));
    let mut choice = match m.reduce_motion.as_str() {
        "on" => "on",
        "off" => "off",
        _ => "system",
    };
    if let Some(picked) = chrome::segmented(
        ui,
        &mut choice,
        &[
            ("system", "Follow macOS"),
            ("on", "Reduce"),
            ("off", "Don't reduce"),
        ],
    ) {
        m.reduce_motion = picked.into();
    }
    chrome::note(
        ui,
        "With motion reduced, animations show their first frame and a play button.",
    );
}

// ---------------------------------------------------------------- embedded files

/// A PDF, sound or video file in the note, drawn by this slice; `None`
/// when it is something else or cannot be shown here (the caller then
/// shows the file's card).
pub(super) fn show_file(
    ui: &mut egui::Ui,
    image: &images::ImageRef,
    path: &Path,
) -> Option<egui::Response> {
    use super::render::media::{media_kind, Media};
    match media_kind(image.name())? {
        Media::Pdf if cfg!(target_os = "macos") => pdf::preview(ui, image, path),
        Media::Audio => player::show(ui, image, path, player::Kind::Sound),
        Media::Video => player::show(ui, image, path, player::Kind::Video),
        Media::Pdf => None,
    }
}

/// A canvas file card for a PDF: its page drawn in `rect`. False when the
/// file is not a PDF or cannot be drawn.
pub(super) fn canvas_file(
    ctx: &egui::Context,
    painter: &egui::Painter,
    file: &str,
    rect: egui::Rect,
) -> bool {
    if !cfg!(target_os = "macos")
        || !file
            .to_ascii_lowercase()
            .split('#')
            .next()
            .unwrap_or("")
            .ends_with(".pdf")
    {
        return false;
    }
    let shared = images::library(ctx);
    let (found, root) = {
        let mut lib = images::lock(&shared);
        let found = lib.resolve(ctx, &images::ImageRef::new(file, true), None);
        (found, lib.root().map(Path::to_path_buf))
    };
    let (images::Found::File(rel), Some(root)) = (found, root) else {
        return false;
    };
    let page = super::render::media::pdf_page(file).map_or(1, |p| p as usize);
    pdf::canvas_page(ctx, painter, &root.join(rel), page, rect)
}

// ---------------------------------------------------------------- pictures by ImageIO

/// What ImageIO decodes on macOS: animations (GIF, animated PNG) and the
/// formats `image`/`zune-jpeg` do not read. Still PNG and JPEG keep their
/// faster, tested path; BMP keeps the render slice's decoder.
pub(super) fn system_decodes(bytes: &[u8]) -> bool {
    if !cfg!(target_os = "macos") {
        return false;
    }
    let png = bytes.starts_with(b"\x89PNG\r\n\x1a\n");
    let jpeg = bytes.starts_with(&[0xFF, 0xD8, 0xFF]);
    if png {
        return is_apng(bytes);
    }
    !jpeg && !super::render::media::is_bmp(bytes)
}

/// An animated PNG: an `acTL` chunk before the first `IDAT`.
pub(super) fn is_apng(bytes: &[u8]) -> bool {
    let mut i = 8usize;
    // Chunks up to the image data; bounded by the bytes given.
    while let Some(head) = bytes.get(i..i + 8) {
        let len = u32::from_be_bytes([head[0], head[1], head[2], head[3]]) as usize;
        match &head[4..8] {
            b"acTL" => return true,
            b"IDAT" | b"IEND" => return false,
            _ => {}
        }
        i = match i.checked_add(12).and_then(|n| n.checked_add(len)) {
            Some(n) => n,
            None => return false,
        };
    }
    false
}

/// Type identifiers whose extra frames are an animation (not pages or sizes).
#[cfg(target_os = "macos")]
fn animates(uti: Option<&str>) -> bool {
    matches!(
        uti,
        Some(
            "com.compuserve.gif"
                | "public.png"
                | "org.webmproject.webp"
                | "public.heics"
                | "public.avis"
        )
    )
}

/// Decode a picture with ImageIO: a still turned upright and shrunk to the
/// usual bounds, or an animation's first frame plus its timing (the other
/// frames come later, only if it plays).
#[cfg(target_os = "macos")]
pub(super) fn decode_system(bytes: &[u8]) -> Result<images::Decoded, String> {
    let source = sys::Source::new(bytes).ok_or("macOS cannot read this picture")?;
    let count = source.count();
    let uti = source.type_identifier();
    // An icon file holds several sizes: the largest.
    let index = if uti.as_deref() == Some("com.microsoft.ico") {
        (0..count.min(64))
            .max_by_key(|&i| {
                source
                    .size(i)
                    .map_or(0, |s| u64::from(s[0]) * u64::from(s[1]))
            })
            .unwrap_or(0)
    } else {
        0
    };
    let original = source.size(index).ok_or("its header is unreadable")?;
    let pixels = u64::from(original[0]) * u64::from(original[1]);
    if pixels > images::MAX_PIXELS {
        return Err(format!(
            "it is too large to show ({} megapixels)",
            pixels / 1_000_000
        ));
    }
    if count > 1 && animates(uti.as_deref()) {
        let size = images::fit(original, images::MAX_SIDE);
        let (size, note) = match anim::plan(size, count) {
            anim::Plan::Animate { size } => (size, None),
            anim::Plan::Still(note) => (size, Some(note)),
        };
        let rgba = source
            .frame(0, size)
            .ok_or("its first frame is unreadable")?;
        let delays: Vec<f64> = if note.is_some() {
            Vec::new()
        } else {
            (0..count).map(|i| anim::delay(source.delay(i))).collect()
        };
        return Ok(images::Decoded {
            rgba,
            size,
            original,
            premultiplied: true,
            animation: Some(anim::Frames {
                delays,
                loops: source.loop_count().unwrap_or(0),
                size,
                note,
            }),
        });
    }
    let (size, rgba) = if index == 0 {
        source.upright(images::MAX_SIDE)
    } else {
        let size = images::fit(original, images::MAX_SIDE);
        source.frame(index, size).map(|px| (size, px))
    }
    .ok_or("macOS could not draw this picture")?;
    // Turned upright: the original's sides follow the picture's.
    let original = if (size[0] > size[1]) != (original[0] > original[1]) && size[0] != size[1] {
        [original[1], original[0]]
    } else {
        original
    };
    Ok(images::Decoded {
        rgba,
        size,
        original,
        premultiplied: true,
        animation: None,
    })
}

/// The frames after the first, decoded in order at `size` and handed to
/// `each` (which returns false to stop); stops early when `cancel` is set.
#[cfg(target_os = "macos")]
pub(super) fn decode_frames(
    path: &Path,
    size: [u32; 2],
    cancel: &AtomicBool,
    mut each: impl FnMut(usize, Vec<u8>) -> bool,
) -> Result<(), String> {
    let bytes = images::read_bounded(path)?;
    let source = sys::Source::new(&bytes).ok_or("macOS cannot read this picture")?;
    for i in 1..source.count().min(anim::MAX_FRAMES) {
        if cancel.load(Ordering::Relaxed) {
            return Ok(());
        }
        let rgba = source.frame(i, size).ok_or("a frame is unreadable")?;
        if !each(i, rgba) {
            return Ok(());
        }
    }
    Ok(())
}
#[cfg(not(target_os = "macos"))]
pub(super) fn decode_frames(
    _path: &Path,
    _size: [u32; 2],
    _cancel: &AtomicBool,
    _each: impl FnMut(usize, Vec<u8>) -> bool,
) -> Result<(), String> {
    Err("animations play on macOS only".into())
}

/// An animation's frames and play state, kept with its picture.
pub(super) struct Anim {
    pub timeline: anim::Timeline,
    /// Uploaded frames, in order; the first is the picture's own texture.
    pub frames: Vec<egui::TextureHandle>,
    pub size: [u32; 2],
    pub playback: Option<anim::Playback>,
    /// The other frames were asked for.
    pub requested: bool,
    pub cancel: Arc<AtomicBool>,
    /// Why it does not play (too many frames, too large).
    pub note: Option<String>,
}
impl Anim {
    pub(super) fn new(first: egui::TextureHandle, frames: anim::Frames) -> Self {
        Self {
            timeline: anim::Timeline::new(&frames.delays, frames.loops),
            frames: vec![first],
            size: frames.size,
            playback: None,
            requested: false,
            cancel: Arc::new(AtomicBool::new(false)),
            note: frames.note,
        }
    }
    pub(super) fn animated(&self) -> bool {
        self.note.is_none() && self.timeline.frames() > 1
    }
    /// The frame to draw now, how long until the next one, and whether it
    /// plays.
    pub(super) fn view(&mut self, now: f64, auto: bool) -> AnimView {
        if !self.animated() {
            return AnimView {
                texture: self.frames[0].id(),
                next: None,
                playing: false,
                note: self.note.clone(),
                animated: false,
            };
        }
        let playback = self.playback.get_or_insert(anim::Playback::new(now));
        let playing = playback.playing(auto);
        let (frame, next) = self.timeline.at(playback.elapsed(now, auto));
        let loaded = self.frames.len();
        let (frame, next) = if frame < loaded {
            (frame, next)
        } else {
            // Still decoding: the newest frame, and look again soon.
            (loaded - 1, Some(0.05))
        };
        AnimView {
            texture: self.frames[frame].id(),
            next: if playing { next } else { None },
            playing,
            note: None,
            animated: true,
        }
    }
    pub(super) fn toggle(&mut self, now: f64, auto: bool) {
        self.playback
            .get_or_insert(anim::Playback::new(now))
            .toggle(now, auto);
    }
}
impl Drop for Anim {
    fn drop(&mut self) {
        // Frames still being decoded for it are no longer wanted.
        self.cancel.store(true, Ordering::Relaxed);
    }
}
/// What to draw for an animation this frame.
pub(super) struct AnimView {
    pub texture: egui::TextureId,
    pub next: Option<f64>,
    pub playing: bool,
    pub note: Option<String>,
    pub animated: bool,
}

/// The play/pause badge over an animated picture, with an accessible name.
/// True when it was clicked.
pub(super) fn animation_badge(
    ui: &mut egui::Ui,
    rect: egui::Rect,
    id: egui::Id,
    name: &str,
    playing: bool,
) -> bool {
    let size = if rect.width() < 60.0 || rect.height() < 60.0 {
        18.0
    } else {
        26.0
    };
    let badge = egui::Rect::from_min_size(
        egui::pos2(rect.right() - size - 6.0, rect.top() + 6.0),
        Vec2::splat(size),
    );
    let badge = if rect.contains_rect(badge) {
        badge
    } else {
        egui::Rect::from_center_size(
            rect.center(),
            Vec2::splat(size.min(rect.width()).min(rect.height())),
        )
    };
    let response = ui.interact(badge, id.with("animation_badge"), egui::Sense::click());
    let label = format!(
        "{} animation {name}",
        if playing { "Pause" } else { "Play" }
    );
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, &label));
    let show = !playing || response.hovered() || ui.rect_contains_pointer(rect);
    if show && ui.is_rect_visible(badge) {
        let painter = ui.painter();
        let c = badge.center();
        let r = badge.width() / 2.0;
        painter.circle_filled(
            c,
            r,
            Color32::from_black_alpha(if response.hovered() { 190 } else { 140 }),
        );
        let g = r * 0.42;
        if playing {
            for dx in [-0.45 * g, 0.45 * g] {
                painter.rect_filled(
                    egui::Rect::from_center_size(
                        c + Vec2::new(dx, 0.0),
                        Vec2::new(0.45 * g, 1.8 * g),
                    ),
                    1,
                    Color32::WHITE,
                );
            }
        } else {
            painter.add(egui::Shape::convex_polygon(
                vec![
                    c + Vec2::new(-0.55 * g, -g),
                    c + Vec2::new(g, 0.0),
                    c + Vec2::new(-0.55 * g, g),
                ],
                Color32::WHITE,
                egui::Stroke::NONE,
            ));
        }
        if response.has_focus() {
            painter.circle_stroke(c, r + 2.0, egui::Stroke::new(1.5, theme::focus()));
        }
    }
    response.on_hover_text(label).clicked()
}
