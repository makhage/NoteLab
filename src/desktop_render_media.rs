//! Pictures and media for the render slice: GIF (first frame) and BMP
//! decoders written for Note Lab, typed cards for sound, video and PDF
//! embeds (with the length or page count read from the file's own header,
//! off the UI thread), and a small read-only preview of a canvas board.
use super::super::*;
use super::text;
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::SystemTime,
};

/// Pixels decoded from one GIF or BMP, at most.
const MAX_PIXELS: u64 = 64_000_000;
/// GIF image data read, at most.
const MAX_GIF_DATA: usize = 32 * 1024 * 1024;

// ---------------------------------------------------------------- GIF

fn u16le(b: &[u8], i: usize) -> Option<u16> {
    Some(u16::from_le_bytes(b.get(i..i + 2)?.try_into().ok()?))
}
fn u32le(b: &[u8], i: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(i..i + 4)?.try_into().ok()?))
}

pub(in crate::desktop) fn is_gif(b: &[u8]) -> bool {
    b.starts_with(b"GIF87a") || b.starts_with(b"GIF89a")
}
pub(in crate::desktop) fn gif_size(b: &[u8]) -> Option<[u32; 2]> {
    is_gif(b).then(|| Some([u32::from(u16le(b, 6)?), u32::from(u16le(b, 8)?)]))?
}

/// GIF's LZW: codes of growing width, least significant bit first.
fn lzw(data: &[u8], min_size: u8, out: &mut Vec<u8>, limit: usize) -> Result<(), String> {
    if !(1..=11).contains(&min_size) {
        return Err("its picture data is damaged".into());
    }
    let clear = 1u16 << min_size;
    let end = clear + 1;
    let mut prefix = [0u16; 4096];
    let mut suffix = [0u8; 4096];
    let mut first = [0u8; 4096];
    let mut length = [0u16; 4096];
    for c in 0..clear {
        suffix[c as usize] = c as u8;
        first[c as usize] = c as u8;
        length[c as usize] = 1;
    }
    let mut size = u32::from(min_size) + 1;
    let mut next = end + 1;
    let mut prev: Option<u16> = None;
    let (mut bits, mut count, mut pos) = (0u32, 0u32, 0usize);
    fn emit(
        code: u16,
        out: &mut Vec<u8>,
        limit: usize,
        prefix: &[u16; 4096],
        suffix: &[u8; 4096],
        length: &[u16; 4096],
    ) {
        let len = usize::from(length[code as usize]);
        let start = out.len();
        let room = limit.saturating_sub(start);
        out.resize(start + len.min(room), 0);
        let mut c = code;
        for k in (0..len).rev() {
            if k < room {
                out[start + k] = suffix[c as usize];
            }
            c = prefix[c as usize];
        }
    }
    while out.len() < limit {
        while count < size {
            let Some(&byte) = data.get(pos) else {
                return Ok(());
            };
            pos += 1;
            bits |= u32::from(byte) << count;
            count += 8;
        }
        let code = (bits & ((1 << size) - 1)) as u16;
        bits >>= size;
        count -= size;
        if code == clear {
            size = u32::from(min_size) + 1;
            next = end + 1;
            prev = None;
            continue;
        }
        if code == end {
            return Ok(());
        }
        let Some(p) = prev else {
            if code >= clear {
                return Err("its picture data is damaged".into());
            }
            emit(code, out, limit, &prefix, &suffix, &length);
            prev = Some(code);
            continue;
        };
        let known = code < next;
        if !known && code != next {
            return Err("its picture data is damaged".into());
        }
        let head = if known {
            first[code as usize]
        } else {
            first[p as usize]
        };
        if next < 4096 {
            let n = next as usize;
            prefix[n] = p;
            suffix[n] = head;
            first[n] = first[p as usize];
            length[n] = length[p as usize].saturating_add(1);
            next += 1;
            if u32::from(next) == 1 << size && size < 12 {
                size += 1;
            }
        }
        emit(code, out, limit, &prefix, &suffix, &length);
        prev = Some(code);
    }
    Ok(())
}

/// The first frame of a GIF, as RGBA rows at the picture's size
/// (transparent where the frame does not cover it).
pub(in crate::desktop) fn gif_first_frame(b: &[u8]) -> Result<(u32, u32, Vec<u8>), String> {
    let [w, h] = gif_size(b).ok_or("this file is not a GIF picture")?;
    if w == 0 || h == 0 || u64::from(w) * u64::from(h) > MAX_PIXELS {
        return Err("its size is out of range".into());
    }
    let packed = *b.get(10).ok_or("its header is cut short")?;
    let mut i = 13;
    let mut global: &[u8] = &[];
    if packed & 0x80 != 0 {
        let n = 3 * (1usize << ((packed & 7) + 1));
        global = b.get(i..i + n).ok_or("its colours are cut short")?;
        i += n;
    }
    let mut transparent: Option<u8> = None;
    for _ in 0..4096 {
        match *b.get(i).ok_or("it has no picture in it")? {
            0x21 => {
                let label = *b.get(i + 1).ok_or("it is cut short")?;
                i += 2;
                if label == 0xF9 && b.get(i) == Some(&4) {
                    let flags = *b.get(i + 1).ok_or("it is cut short")?;
                    if flags & 1 == 1 {
                        transparent = b.get(i + 4).copied();
                    }
                }
                // Skip the extension's sub-blocks.
                loop {
                    let n = usize::from(*b.get(i).ok_or("it is cut short")?);
                    i += 1 + n;
                    if n == 0 {
                        break;
                    }
                }
            }
            0x2C => {
                let (left, top) = (
                    u32::from(u16le(b, i + 1).ok_or("cut short")?),
                    u32::from(u16le(b, i + 3).ok_or("cut short")?),
                );
                let (fw, fh) = (
                    u32::from(u16le(b, i + 5).ok_or("cut short")?),
                    u32::from(u16le(b, i + 7).ok_or("cut short")?),
                );
                let flags = *b.get(i + 9).ok_or("it is cut short")?;
                i += 10;
                let mut table = global;
                if flags & 0x80 != 0 {
                    let n = 3 * (1usize << ((flags & 7) + 1));
                    table = b.get(i..i + n).ok_or("its colours are cut short")?;
                    i += n;
                }
                let min = *b.get(i).ok_or("it is cut short")?;
                i += 1;
                let mut data = Vec::new();
                loop {
                    let n = usize::from(*b.get(i).unwrap_or(&0));
                    i += 1;
                    if n == 0 {
                        break;
                    }
                    let end = (i + n).min(b.len());
                    data.extend_from_slice(&b[i.min(end)..end]);
                    i += n;
                    if data.len() > MAX_GIF_DATA || i >= b.len() {
                        break;
                    }
                }
                let frame_pixels = (fw as usize) * (fh as usize);
                if frame_pixels as u64 > MAX_PIXELS {
                    return Err("its size is out of range".into());
                }
                let mut indices = Vec::with_capacity(frame_pixels.min(data.len() * 64));
                lzw(&data, min, &mut indices, frame_pixels)?;
                // A huge picture claimed by a few bytes is refused before
                // anything that size is made.
                if u64::from(w) * u64::from(h) > (indices.len() as u64).max(65_536) * 64 {
                    return Err("its size does not match its picture data".into());
                }
                let mut rgba = vec![0u8; (w as usize) * (h as usize) * 4];
                // Interlaced rows come in four passes.
                let rows: Vec<u32> = if flags & 0x40 != 0 {
                    let mut r = Vec::with_capacity(fh as usize);
                    for (start, step) in [(0, 8), (4, 8), (2, 4), (1, 2)] {
                        r.extend((start..fh).step_by(step));
                    }
                    r
                } else {
                    (0..fh).collect()
                };
                for (k, &row) in rows.iter().enumerate() {
                    let y = top + row;
                    if y >= h {
                        continue;
                    }
                    for x in 0..fw {
                        let Some(&index) = indices.get(k * fw as usize + x as usize) else {
                            break;
                        };
                        let px = left + x;
                        if px >= w || Some(index) == transparent {
                            continue;
                        }
                        let c = usize::from(index) * 3;
                        if let Some(rgb) = table.get(c..c + 3) {
                            let o = ((y * w + px) as usize) * 4;
                            rgba[o..o + 4].copy_from_slice(&[rgb[0], rgb[1], rgb[2], 255]);
                        }
                    }
                }
                return Ok((w, h, rgba));
            }
            0x3B => return Err("it has no picture in it".into()),
            _ => return Err("its picture data is damaged".into()),
        }
    }
    Err("it has no picture in it".into())
}

// ---------------------------------------------------------------- BMP

pub(in crate::desktop) fn is_bmp(b: &[u8]) -> bool {
    b.starts_with(b"BM")
        && b.len() >= 26
        && matches!(u32le(b, 14), Some(12 | 40 | 52 | 56 | 108 | 124))
}
pub(in crate::desktop) fn bmp_size(b: &[u8]) -> Option<[u32; 2]> {
    if !is_bmp(b) {
        return None;
    }
    if u32le(b, 14)? == 12 {
        return Some([u32::from(u16le(b, 18)?), u32::from(u16le(b, 20)?)]);
    }
    let w = i32::from_le_bytes(b.get(18..22)?.try_into().ok()?);
    let h = i32::from_le_bytes(b.get(22..26)?.try_into().ok()?);
    Some([w.unsigned_abs(), h.unsigned_abs()])
}
/// An uncompressed BMP (1, 4, 8, 16, 24 or 32 bits) as RGBA rows.
pub(in crate::desktop) fn bmp(b: &[u8]) -> Result<(u32, u32, Vec<u8>), String> {
    let [w, h] = bmp_size(b).ok_or("this file is not a BMP picture")?;
    if w == 0 || h == 0 || u64::from(w) * u64::from(h) > MAX_PIXELS {
        return Err("its size is out of range".into());
    }
    let cut = || "it is cut short".to_owned();
    let header = u32le(b, 14).ok_or_else(cut)? as usize;
    let data = u32le(b, 10).ok_or_else(cut)? as usize;
    let core = header == 12;
    let (bpp, compression, top_down) = if core {
        (u16le(b, 24).ok_or_else(cut)?, 0, false)
    } else {
        let h = i32::from_le_bytes(
            b.get(22..26)
                .ok_or_else(cut)?
                .try_into()
                .map_err(|_| cut())?,
        );
        (
            u16le(b, 28).ok_or_else(cut)?,
            u32le(b, 30).ok_or_else(cut)?,
            h < 0,
        )
    };
    if !matches!(compression, 0 | 3 | 6) {
        return Err("compressed BMP pictures are not drawn; open it to view".into());
    }
    // Channel masks (16 and 32 bits).
    let masks = if compression == 3 || compression == 6 {
        let at = if header >= 52 { 14 + 40 } else { 14 + header };
        let m = |k: usize| u32le(b, at + 4 * k).unwrap_or(0);
        [
            m(0),
            m(1),
            m(2),
            if compression == 6 || header >= 56 {
                m(3)
            } else {
                0
            },
        ]
    } else if bpp == 16 {
        [0x7C00, 0x03E0, 0x001F, 0]
    } else {
        [0x00FF_0000, 0x0000_FF00, 0x0000_00FF, 0]
    };
    let palette_at = 14
        + header
        + if compression == 3 && header == 40 {
            12
        } else {
            0
        };
    let entry = if core { 3 } else { 4 };
    let colors = if bpp <= 8 {
        let used = if core {
            0
        } else {
            u32le(b, 46).unwrap_or(0) as usize
        };
        let n = if used == 0 {
            1usize << bpp
        } else {
            used.min(256)
        };
        (0..n)
            .map(|k| {
                let o = palette_at + k * entry;
                b.get(o..o + 3).map_or([0, 0, 0], |c| [c[2], c[1], c[0]])
            })
            .collect::<Vec<_>>()
    } else {
        Vec::new()
    };
    let stride = ((w as usize * usize::from(bpp)).div_ceil(32)) * 4;
    // The pixel rows must be in the file (the last row's padding may not).
    let need = data + stride * h as usize;
    if data >= b.len() || b.len() + stride < need {
        return Err(cut());
    }
    let channel = |v: u32, mask: u32| -> u8 {
        if mask == 0 {
            return 255;
        }
        let shift = mask.trailing_zeros();
        let bits = (mask >> shift).count_ones();
        let raw = (v & mask) >> shift;
        let max = (1u64 << bits) - 1;
        ((u64::from(raw) * 255 + max / 2) / max) as u8
    };
    let mut rgba = vec![0u8; w as usize * h as usize * 4];
    let mut any_alpha = false;
    for y in 0..h as usize {
        let src_row = if top_down { y } else { h as usize - 1 - y };
        let row = data + src_row * stride;
        for x in 0..w as usize {
            let px = match bpp {
                1 | 4 | 8 => {
                    let bit = x * usize::from(bpp);
                    let byte = *b.get(row + bit / 8).unwrap_or(&0);
                    let shift = 8 - usize::from(bpp) - bit % 8;
                    let index = usize::from((byte >> shift) & ((1u16 << bpp) - 1) as u8);
                    let c = colors.get(index).copied().unwrap_or([0, 0, 0]);
                    [c[0], c[1], c[2], 255]
                }
                16 => {
                    let v = u32::from(u16le(b, row + x * 2).unwrap_or(0));
                    [
                        channel(v, masks[0]),
                        channel(v, masks[1]),
                        channel(v, masks[2]),
                        255,
                    ]
                }
                24 => {
                    let o = row + x * 3;
                    match b.get(o..o + 3) {
                        Some(c) => [c[2], c[1], c[0], 255],
                        None => [0, 0, 0, 255],
                    }
                }
                32 => {
                    let v = u32le(b, row + x * 4).unwrap_or(0);
                    let a = if masks[3] != 0 {
                        channel(v, masks[3])
                    } else {
                        (v >> 24) as u8
                    };
                    any_alpha |= a != 0;
                    [
                        channel(v, masks[0]),
                        channel(v, masks[1]),
                        channel(v, masks[2]),
                        a,
                    ]
                }
                _ => return Err(format!("{bpp}-bit BMP pictures are not drawn")),
            };
            let o = (y * w as usize + x) * 4;
            rgba[o..o + 4].copy_from_slice(&px);
        }
    }
    // Plain 32-bit BMPs leave the fourth byte at zero: opaque, then.
    if bpp == 32 && !any_alpha {
        rgba.chunks_exact_mut(4).for_each(|p| p[3] = 255);
    }
    Ok((w, h, rgba))
}

/// A GIF's first frame or a BMP, for the picture decoder.
pub(in crate::desktop) fn decode_still(b: &[u8]) -> Result<(u32, u32, Vec<u8>), String> {
    if is_gif(b) {
        gif_first_frame(b)
    } else if is_bmp(b) {
        bmp(b)
    } else {
        Err("this file is not a GIF or BMP picture".into())
    }
}

// ---------------------------------------------------------------- media cards

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::desktop) enum Media {
    Audio,
    Video,
    Pdf,
}
pub(in crate::desktop) fn media_kind(name: &str) -> Option<Media> {
    let ext = name
        .rsplit('.')
        .next()
        .unwrap_or("")
        .split(['#', '|'])
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    match ext.as_str() {
        "mp3" | "m4a" | "wav" | "ogg" | "oga" | "opus" | "flac" | "aac" | "aif" | "aiff" => {
            Some(Media::Audio)
        }
        "mp4" | "m4v" | "mov" | "webm" | "mkv" | "avi" | "ogv" => Some(Media::Video),
        "pdf" => Some(Media::Pdf),
        _ => None,
    }
}

#[derive(Clone, Debug, PartialEq)]
enum Info {
    Pending,
    Seconds(Option<f64>),
    Pages(Option<u32>),
}
type Infos = Arc<Mutex<HashMap<(PathBuf, Option<SystemTime>, u64), Info>>>;
fn infos(ctx: &egui::Context) -> Infos {
    ctx.data_mut(|d| {
        d.get_temp_mut_or_insert_with(egui::Id::new("render_media_info"), Infos::default)
            .clone()
    })
}
/// What a media file's header says, read once per version of the file on
/// a worker thread.
fn info(ctx: &egui::Context, path: &Path, kind: Media) -> Info {
    let Ok(meta) = std::fs::symlink_metadata(path) else {
        return Info::Seconds(None);
    };
    let key = (path.to_path_buf(), meta.modified().ok(), meta.len());
    let shared = infos(ctx);
    let mut map = shared.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(found) = map.get(&key) {
        return found.clone();
    }
    if map.len() >= 512 {
        map.clear();
    }
    map.insert(key.clone(), Info::Pending);
    drop(map);
    let (shared, ctx, path) = (shared.clone(), ctx.clone(), path.to_path_buf());
    std::thread::spawn(move || {
        let result = match kind {
            Media::Pdf => {
                use std::io::Read;
                let mut bytes = Vec::new();
                let read = std::fs::File::open(&path)
                    .and_then(|f| f.take(text::PDF_BYTES).read_to_end(&mut bytes));
                Info::Pages(read.ok().and_then(|_| text::pdf_pages(&bytes)))
            }
            _ => Info::Seconds(text::media_duration(&path)),
        };
        shared
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(key, result);
        ctx.request_repaint();
    });
    Info::Pending
}

/// The page a PDF embed names (`doc.pdf#page=3`).
pub(in crate::desktop) fn pdf_page(target: &str) -> Option<u32> {
    let fragment = target.split_once('#')?.1;
    fragment
        .split('&')
        .find_map(|p| p.strip_prefix("page="))
        .and_then(|n| n.trim().parse().ok())
        .filter(|&n| n > 0)
}

fn glyph(painter: &egui::Painter, rect: egui::Rect, kind: Media, color: Color32) {
    let c = rect.center();
    match kind {
        Media::Audio => {
            // A note: stem, flag and head.
            let stroke = egui::Stroke::new(1.6, color);
            painter.line_segment([c + Vec2::new(3.0, -9.0), c + Vec2::new(3.0, 6.0)], stroke);
            painter.line_segment([c + Vec2::new(3.0, -9.0), c + Vec2::new(9.0, -6.0)], stroke);
            painter.circle_filled(c + Vec2::new(-0.5, 6.5), 3.6, color);
        }
        Media::Video => {
            let r = rect.shrink2(Vec2::new(4.0, 7.0));
            painter.rect_stroke(
                r,
                3,
                egui::Stroke::new(1.4, color),
                egui::StrokeKind::Inside,
            );
            painter.add(egui::Shape::convex_polygon(
                vec![
                    c + Vec2::new(-3.0, -5.0),
                    c + Vec2::new(5.0, 0.0),
                    c + Vec2::new(-3.0, 5.0),
                ],
                color,
                egui::Stroke::NONE,
            ));
        }
        Media::Pdf => {
            let r = rect.shrink2(Vec2::new(7.0, 4.0));
            painter.rect_stroke(
                r,
                2,
                egui::Stroke::new(1.4, color),
                egui::StrokeKind::Inside,
            );
            for k in 0..3 {
                let y = r.top() + 7.0 + k as f32 * 5.0;
                painter.line_segment(
                    [
                        egui::pos2(r.left() + 3.0, y),
                        egui::pos2(r.right() - 3.0, y),
                    ],
                    egui::Stroke::new(1.0, color),
                );
            }
        }
    }
}

/// A typed card for a sound, video or PDF embed: its name, what it is, its
/// length or pages, and Open (in the default app, by the allowlist).
pub(in crate::desktop) fn media_card(
    ui: &mut egui::Ui,
    image: &images::ImageRef,
    path: &Path,
) -> Option<egui::Response> {
    let kind = media_kind(image.name())?;
    let ext = image
        .name()
        .rsplit('.')
        .next()
        .unwrap_or("")
        .to_ascii_uppercase();
    let detail = match (kind, info(ui.ctx(), path, kind)) {
        (_, Info::Pending) => format!("{ext} · reading…"),
        (Media::Pdf, Info::Pages(pages)) => {
            let page = pdf_page(&image.target);
            match (pages, page) {
                (Some(n), Some(p)) => format!("PDF · page {p} of {n}"),
                (Some(n), None) => format!("PDF · {n} {}", if n == 1 { "page" } else { "pages" }),
                (None, Some(p)) => format!("PDF · page {p}"),
                (None, None) => "PDF document".to_owned(),
            }
        }
        (Media::Audio | Media::Video, Info::Seconds(s)) => {
            let what = if kind == Media::Audio {
                "Sound"
            } else {
                "Video"
            };
            match s {
                Some(s) => format!("{what} · {ext} · {}", text::clock(s)),
                None => format!("{what} · {ext}"),
            }
        }
        _ => ext.clone(),
    };
    let hint = match kind {
        Media::Pdf => "Opens in your PDF app",
        _ => "Plays in your default app",
    };
    let name = image.name().to_owned();
    let response = egui::Frame::NONE
        .fill(theme::surface())
        .stroke(egui::Stroke::new(1.0, theme::rule()))
        .corner_radius(8)
        .inner_margin(egui::Margin::symmetric(12, 9))
        .show(ui, |ui| {
            ui.set_width(ui.available_width().clamp(1.0, 560.0));
            ui.horizontal(|ui| {
                let (icon, _) = ui.allocate_exact_size(Vec2::splat(30.0), egui::Sense::hover());
                glyph(ui.painter(), icon, kind, blue());
                let room = (ui.available_width() - 58.0).max(40.0);
                ui.vertical(|ui| {
                    ui.set_width(room);
                    ui.add(
                        egui::Label::new(RichText::new(&image.alt).size(14.5).color(ink()))
                            .truncate(),
                    );
                    ui.add(
                        egui::Label::new(RichText::new(&detail).size(12.5).color(muted())).wrap(),
                    );
                });
                let open = ui.add(chrome::Action::new("Open").small());
                open.widget_info(|| {
                    egui::WidgetInfo::labeled(
                        egui::WidgetType::Button,
                        true,
                        format!("Open {name}"),
                    )
                });
                if open.on_hover_text(hint).clicked() {
                    open_with::open(ui.ctx(), path);
                }
            });
        })
        .response;
    response.widget_info(|| {
        egui::WidgetInfo::labeled(
            egui::WidgetType::Other,
            true,
            format!("{} — {detail}", image.alt),
        )
    });
    Some(response)
}

// ---------------------------------------------------------------- canvas preview

/// A board's nodes and edges drawn small and read-only inside `rect`.
pub(in crate::desktop) fn canvas_preview(
    painter: &egui::Painter,
    canvas: &crate::canvas::Canvas,
    rect: egui::Rect,
) {
    let nodes: Vec<&crate::canvas::Node> = canvas.nodes.iter().take(500).collect();
    if nodes.is_empty() {
        painter.text(
            rect.center(),
            egui::Align2::CENTER_CENTER,
            "This canvas is empty.",
            egui::FontId::proportional(12.5),
            muted(),
        );
        return;
    }
    let mut bounds = egui::Rect::NOTHING;
    for n in &nodes {
        bounds = bounds.union(egui::Rect::from_min_size(
            egui::pos2(n.x as f32, n.y as f32),
            Vec2::new(n.width.max(1) as f32, n.height.max(1) as f32),
        ));
    }
    let inner = rect.shrink(10.0);
    let scale = (inner.width() / bounds.width().max(1.0))
        .min(inner.height() / bounds.height().max(1.0))
        .min(1.0);
    let offset = inner.center() - bounds.center().to_vec2() * scale;
    let map = |n: &crate::canvas::Node| {
        egui::Rect::from_min_size(
            egui::pos2(n.x as f32, n.y as f32) * scale + offset.to_vec2(),
            Vec2::new(n.width.max(1) as f32, n.height.max(1) as f32) * scale,
        )
    };
    let by_id: HashMap<&str, egui::Rect> = nodes.iter().map(|n| (n.id.as_str(), map(n))).collect();
    // Groups first, then edges, then cards.
    for n in nodes.iter().filter(|n| n.kind == "group") {
        let r = map(n);
        painter.rect_stroke(
            r,
            4,
            egui::Stroke::new(1.0, theme::rule_strong()),
            egui::StrokeKind::Inside,
        );
        if let Some(label) = &n.label {
            painter.text(
                r.left_top() + Vec2::new(4.0, 2.0),
                egui::Align2::LEFT_TOP,
                label.chars().take(40).collect::<String>(),
                egui::FontId::proportional(10.0),
                muted(),
            );
        }
    }
    for e in canvas.edges.iter().take(1000) {
        if let (Some(a), Some(b)) = (
            by_id.get(e.from_node.as_str()),
            by_id.get(e.to_node.as_str()),
        ) {
            painter.line_segment(
                [a.center(), b.center()],
                egui::Stroke::new(1.0, theme::slate()),
            );
        }
    }
    for n in nodes.iter().filter(|n| n.kind != "group") {
        let r = map(n);
        painter.rect(
            r,
            3,
            theme::surface(),
            egui::Stroke::new(1.0, theme::rule_strong()),
            egui::StrokeKind::Inside,
        );
        let label = n
            .text
            .as_deref()
            .and_then(|t| t.lines().find(|l| !l.trim().is_empty()))
            .map(|l| l.trim_start_matches('#').trim().to_owned())
            .or_else(|| {
                n.file
                    .as_deref()
                    .map(|f| f.rsplit('/').next().unwrap_or(f).to_owned())
            })
            .or_else(|| n.url.clone())
            .unwrap_or_default();
        if r.width() > 24.0 && r.height() > 10.0 && !label.is_empty() {
            let galley = painter.layout(
                label.chars().take(80).collect(),
                egui::FontId::proportional(10.5),
                ink(),
                (r.width() - 6.0).max(10.0),
            );
            let clip = painter.with_clip_rect(r.shrink(2.0).intersect(painter.clip_rect()));
            clip.galley(r.left_top() + Vec2::new(3.0, 3.0), galley, ink());
        }
    }
}
