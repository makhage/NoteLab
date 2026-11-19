//! Appshell slice: Note Lab's app icon, drawn in code.
//!
//! The icon is Note Lab's own mark, three linked notes, in the ink-blue
//! accent on a sheet of the graph view's paper, filling the macOS
//! rounded-square grid (an 824-point superellipse tile on the 1024-point
//! canvas, with a soft drop shadow). Every size is drawn natively, not
//! scaled down: below 128 pixels the ruling goes, below 64 the shadows and
//! highlights go and the lines and notes thicken onto the pixel grid, so
//! the mark still reads at 16 pixels.
//!
//! `draw` (tests only) is the generator. The opt-in `write_app_icon` test
//! writes `scripts/icon/AppIcon.iconset/*.png` and builds
//! `scripts/icon/AppIcon.icns` from it with `/usr/bin/iconutil`:
//!
//! ```sh
//! NOTE_LAB_ICON_WRITE=1 cargo test --features desktop,mcp --lib -- --ignored write_app_icon
//! ```
//!
//! A regular test checks that the committed small sizes still match the
//! drawing, so the pictures cannot drift from their source.
use eframe::egui;

/// The running app's window and Dock picture: the iconset's 512-pixel one.
const WINDOW_PNG: &[u8] = include_bytes!("../scripts/icon/AppIcon.iconset/icon_512x512.png");

/// The window and Dock icon while running (`None` if the picture is unreadable).
pub(super) fn window_icon() -> Option<egui::IconData> {
    eframe::icon_data::from_png_bytes(WINDOW_PNG).ok()
}

#[cfg(test)]
#[path = "desktop_app_icon_draw.rs"]
pub(super) mod draw;

#[cfg(test)]
mod tests {
    use super::draw::{render, SET};
    use std::{fs, path::PathBuf, process::Command};

    fn icon_dir() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("scripts/icon")
    }
    fn encode(px: u32, rgba: &[u8]) -> Vec<u8> {
        use image::codecs::png::{CompressionType, FilterType, PngEncoder};
        use image::ImageEncoder;
        let mut out = Vec::new();
        PngEncoder::new_with_quality(&mut out, CompressionType::Best, FilterType::Adaptive)
            .write_image(rgba, px, px, image::ExtendedColorType::Rgba8)
            .unwrap();
        out
    }
    fn decode(bytes: &[u8]) -> (u32, u32, Vec<u8>) {
        let image = image::load_from_memory_with_format(bytes, image::ImageFormat::Png)
            .unwrap()
            .to_rgba8();
        (image.width(), image.height(), image.into_raw())
    }
    /// WCAG relative luminance of an sRGB colour.
    fn luminance(c: [u8; 3]) -> f32 {
        let lin = |v: u8| {
            let v = f32::from(v) / 255.0;
            if v <= 0.04045 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * lin(c[0]) + 0.7152 * lin(c[1]) + 0.0722 * lin(c[2])
    }
    fn at(rgba: &[u8], px: u32, x: u32, y: u32) -> [u8; 4] {
        let i = ((y * px + x) * 4) as usize;
        [rgba[i], rgba[i + 1], rgba[i + 2], rgba[i + 3]]
    }
    /// The icon composited over an opaque background colour.
    fn on(rgba: &[u8], bg: [u8; 3]) -> Vec<[u8; 3]> {
        rgba.chunks_exact(4)
            .map(|p| {
                let a = f32::from(p[3]) / 255.0;
                [0, 1, 2]
                    .map(|k| (f32::from(p[k]) * a + f32::from(bg[k]) * (1.0 - a)).round() as u8)
            })
            .collect()
    }

    #[test]
    fn the_committed_small_icons_still_match_their_drawing() {
        for (name, px) in SET.iter().filter(|(_, px)| *px <= 64) {
            let bytes = fs::read(icon_dir().join("AppIcon.iconset").join(name)).unwrap();
            let (w, h, file) = decode(&bytes);
            assert_eq!((w, h), (*px, *px), "{name}");
            let drawn = render(*px);
            let worst = file
                .iter()
                .zip(&drawn)
                .map(|(a, b)| a.abs_diff(*b))
                .max()
                .unwrap();
            assert!(
                worst <= 2,
                "{name} is {worst} levels off its drawing: run write_app_icon"
            );
        }
    }

    #[test]
    fn the_icon_fills_the_macos_grid_and_reads_on_light_and_dark() {
        for px in [16u32, 32, 128] {
            let icon = render(px);
            let k = px as f32 / 1024.0;
            // The canvas corners are clear; the tile's middle is opaque.
            assert_eq!(at(&icon, px, 0, 0)[3], 0, "{px}: corner");
            assert_eq!(at(&icon, px, px / 2, px / 2)[3], 255, "{px}: centre");
            // The tile's sides sit on the grid: 100 of 1024 points in.
            let row = px / 2;
            let first = (0..px).find(|x| at(&icon, px, *x, row)[3] > 128).unwrap();
            assert!(
                (first as f32 - 100.0 * k).abs() <= 1.0,
                "{px}: edge at {first}"
            );
            // On a light Dock the rim outlines the paper; on a dark one the
            // paper itself stands out. The mark reads on the paper.
            let contrast = |a: [u8; 3], b: [u8; 3]| {
                let (la, lb) = (luminance(a), luminance(b));
                (la.max(lb) + 0.05) / (la.min(lb) + 0.05)
            };
            for (bg, least) in [([236u8, 236, 238], 1.12), ([36, 36, 40], 3.0)] {
                let seen = on(&icon, bg);
                let edge = (first.saturating_sub(1)..=first + 1)
                    .map(|x| contrast(seen[(row * px + x) as usize], bg))
                    .fold(0.0f32, f32::max);
                assert!(edge >= least, "{px}: tile edge {edge:.2} on {bg:?}");
            }
            // Paper between the mark's legs, and the apex note.
            let paper = at(&icon, px, px / 2, (px as f32 * 0.55) as u32);
            let apex = at(&icon, px, px / 2, (px as f32 * 320.0 / 1024.0) as u32);
            let ratio = (luminance([paper[0], paper[1], paper[2]]) + 0.05)
                / (luminance([apex[0], apex[1], apex[2]]) + 0.05);
            assert!(ratio >= 4.5, "{px}: mark on paper {ratio:.2}");
            assert!(apex[2] > apex[0] + 80, "{px}: the mark is ink blue");
        }
    }

    #[test]
    fn the_window_icon_is_the_512_pixel_picture() {
        let icon = super::window_icon().expect("the embedded icon decodes");
        assert_eq!((icon.width, icon.height), (512, 512));
        assert_eq!(icon.rgba[3], 0, "transparent canvas corner");
        let centre = ((256 * 512 + 256) * 4) as usize;
        assert_eq!(icon.rgba[centre + 3], 255);
        let committed = fs::read(icon_dir().join("AppIcon.iconset/icon_512x512.png")).unwrap();
        assert_eq!(super::WINDOW_PNG, committed.as_slice());
    }

    /// The `.icns` types `iconutil` writes for a full iconset.
    #[test]
    fn the_icns_holds_every_size() {
        let bytes = fs::read(icon_dir().join("AppIcon.icns")).unwrap();
        assert_eq!(&bytes[..4], b"icns");
        let total = u32::from_be_bytes(bytes[4..8].try_into().unwrap()) as usize;
        assert_eq!(total, bytes.len());
        let mut kinds = Vec::new();
        let mut at = 8;
        while at + 8 <= bytes.len() {
            let len = u32::from_be_bytes(bytes[at + 4..at + 8].try_into().unwrap()) as usize;
            assert!(len >= 8 && at + len <= bytes.len());
            kinds.push(String::from_utf8_lossy(&bytes[at..at + 4]).into_owned());
            at += len;
        }
        assert_eq!(at, bytes.len());
        // 16, 32, 128, 256 and 512 points, each at 1x and 2x.
        for kind in [
            "ic04", "ic11", "ic05", "ic12", "ic07", "ic13", "ic08", "ic14", "ic09", "ic10",
        ] {
            assert!(kinds.iter().any(|k| k == kind), "{kind} in {kinds:?}");
        }
    }

    /// The packager copies the icon and names it in Info.plist.
    #[test]
    fn packaging_names_the_icon_in_the_info_plist() {
        let scripts = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("scripts");
        let out = Command::new("python3")
            .args(["-B", "-c"])
            .arg(
                "import json, sys; sys.path.insert(0, sys.argv[1]); import package_macos as p; \
                 print(json.dumps({'info': p.bundle_info(), 'icon': str(p.ICON)}))",
            )
            .arg(&scripts)
            .output()
            .expect("python3 runs the packager's own code");
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        let v: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
        assert_eq!(v["info"]["CFBundleIconFile"], "AppIcon");
        assert_eq!(v["info"]["CFBundleIconName"], "AppIcon");
        assert_eq!(v["info"]["CFBundleIdentifier"], "local.notelab.app");
        assert_eq!(v["info"]["CFBundleExecutable"], "note-lab");
        let icon = PathBuf::from(v["icon"].as_str().unwrap());
        assert_eq!(icon, icon_dir().join("AppIcon.icns"));
        assert!(icon.is_file());
    }

    /// Writes the iconset and builds `AppIcon.icns` (macOS, opt-in).
    #[test]
    #[ignore = "writes scripts/icon; set NOTE_LAB_ICON_WRITE=1"]
    fn write_app_icon() {
        if std::env::var_os("NOTE_LAB_ICON_WRITE").is_none() {
            return;
        }
        let set = icon_dir().join("AppIcon.iconset");
        fs::create_dir_all(&set).unwrap();
        let mut drawn = std::collections::BTreeMap::new();
        for (name, px) in SET {
            let png = drawn.entry(px).or_insert_with(|| encode(px, &render(px)));
            fs::write(set.join(name), &png).unwrap();
        }
        let icns = icon_dir().join("AppIcon.icns");
        let status = Command::new("/usr/bin/iconutil")
            .arg("-c")
            .arg("icns")
            .arg(&set)
            .arg("-o")
            .arg(&icns)
            .status()
            .unwrap();
        assert!(status.success(), "iconutil failed");
    }

    /// Review pictures: the icon at 1024, 256, 64, 32 and 16 pixels on
    /// light and dark backgrounds, the small sizes also enlarged.
    #[test]
    #[ignore = "writes review screenshots; set NOTE_LAB_SHOTS to an output folder"]
    fn app_icon_review_shots() {
        let Some(out) = std::env::var_os("NOTE_LAB_SHOTS").map(PathBuf::from) else {
            return;
        };
        fs::create_dir_all(&out).unwrap();
        let sizes = [1024u32, 256, 64, 32, 16];
        let icons: Vec<(u32, Vec<u8>)> = sizes.iter().map(|&s| (s, render(s))).collect();
        for (name, bg) in [("light", [236u8, 236, 238]), ("dark", [36u8, 36, 40])] {
            // Every size at 1:1, then 32 and 16 enlarged 4x and 8x.
            let (w, h) = (1024 + 256 + 64 + 32 + 16 + 128 + 128 + 8 * 32, 1024 + 64);
            let mut sheet: Vec<u8> = (0..w * h)
                .flat_map(|_| [bg[0], bg[1], bg[2], 255])
                .collect();
            let mut put = |x0: u32, y0: u32, px: u32, icon: &[u8], zoom: u32| {
                for y in 0..px * zoom {
                    for x in 0..px * zoom {
                        let s = (((y / zoom) * px + x / zoom) * 4) as usize;
                        let d = (((y0 + y) * w + x0 + x) * 4) as usize;
                        let a = f32::from(icon[s + 3]) / 255.0;
                        for k in 0..3 {
                            let under = f32::from(sheet[d + k]);
                            sheet[d + k] =
                                (f32::from(icon[s + k]) * a + under * (1.0 - a)).round() as u8;
                        }
                    }
                }
            };
            let mut x = 32;
            for (px, icon) in &icons {
                let y = if *px == 1024 {
                    32
                } else {
                    32 + (1024 - px) / 2
                };
                put(x, y, *px, icon, 1);
                x += px + 32;
            }
            put(x, 32 + 448, 32, &icons[3].1, 4);
            x += 128 + 32;
            put(x, 32 + 448, 16, &icons[4].1, 8);
            let file = out.join(format!("icon-sizes-{name}.png"));
            let png = {
                use image::ImageEncoder;
                let mut bytes = Vec::new();
                image::codecs::png::PngEncoder::new(&mut bytes)
                    .write_image(&sheet, w, h, image::ExtendedColorType::Rgba8)
                    .unwrap();
                bytes
            };
            fs::write(file, png).unwrap();
        }
        for (px, icon) in &icons {
            fs::write(out.join(format!("icon-{px}.png")), encode(*px, icon)).unwrap();
        }
    }
}
