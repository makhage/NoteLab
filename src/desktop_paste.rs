//! Pasting a picture with ⌘V (settings slice, attachments follow-up).
//!
//! egui 0.31 turns ⌘V into a text paste and sends nothing when the
//! clipboard holds only a picture: no paste event and no key press. It does
//! still send the V key's release. So a V release with ⌘ held, without its
//! press and without a text paste since, is a ⌘V that brought no text; then the
//! clipboard's picture (read with `arboard`) is encoded as PNG, saved into
//! the attachments folder through `Vault::add_attachment_bytes`, and linked
//! at the caret as one undoable edit, like a dropped file.
use super::*;

/// Pictures larger than this many pixels are not pasted.
const MAX_PIXELS: usize = 64_000_000;

/// What the keys have shown since the last V release.
#[derive(Clone, Copy, Default)]
struct Watch {
    pressed: bool,
    text: bool,
}
fn watch_key() -> egui::Id {
    egui::Id::new("paste_picture_watch")
}

/// A picture as RGBA rows.
pub(super) struct Picture {
    pub width: usize,
    pub height: usize,
    pub rgba: Vec<u8>,
}

/// The PNG file for a picture.
pub(super) fn encode_png(picture: &Picture) -> Result<Vec<u8>, String> {
    use image::ImageEncoder;
    let (w, h) = (picture.width, picture.height);
    if w == 0 || h == 0 || w.saturating_mul(h) > MAX_PIXELS {
        return Err(format!(
            "a {w} × {h} picture is too large or empty to paste"
        ));
    }
    if picture.rgba.len() != w * h * 4 {
        return Err("the clipboard picture is incomplete".into());
    }
    let mut out = Vec::new();
    image::codecs::png::PngEncoder::new(&mut out)
        .write_image(
            &picture.rgba,
            w as u32,
            h as u32,
            image::ExtendedColorType::Rgba8,
        )
        .map_err(|e| e.to_string())?;
    Ok(out)
}

/// A file name for a picture pasted now.
pub(super) fn pasted_name(date: crate::dates::Date, time: (u32, u32)) -> String {
    format!(
        "Pasted picture {}.png",
        crate::date_format::format("YYYY-MM-DD HHmm", date, time)
    )
}

/// Tests put a picture "on the clipboard" here; the real clipboard is never read in tests.
#[cfg(test)]
pub(super) fn inject_picture(ctx: &egui::Context, picture: Picture) {
    ctx.data_mut(|d| {
        d.insert_temp(
            egui::Id::new("paste_test_picture"),
            Arc::new(Mutex::new(Some(picture))),
        )
    });
}

/// The clipboard's picture, read off the UI thread.
#[cfg(not(test))]
fn clipboard_reader(_ctx: &egui::Context) -> impl FnOnce() -> Result<Picture, String> + Send {
    || {
        let mut clipboard = arboard::Clipboard::new().map_err(|e| e.to_string())?;
        let image = clipboard
            .get_image()
            .map_err(|_| "the clipboard holds no text or picture to paste".to_owned())?;
        Ok(Picture {
            width: image.width,
            height: image.height,
            rgba: image.bytes.into_owned(),
        })
    }
}
#[cfg(test)]
fn clipboard_reader(ctx: &egui::Context) -> impl FnOnce() -> Result<Picture, String> + Send {
    let slot: Option<Arc<Mutex<Option<Picture>>>> =
        ctx.data(|d| d.get_temp(egui::Id::new("paste_test_picture")));
    move || {
        slot.and_then(|s| s.lock().unwrap().take())
            .ok_or_else(|| "the clipboard holds no text or picture to paste".to_owned())
    }
}

impl NoteLabApp {
    /// Each frame: notice a ⌘V that brought no text, and paste the
    /// clipboard's picture into the note being written.
    pub(super) fn paste_picture_keys(&mut self, ctx: &egui::Context) {
        let mut watch: Watch = ctx.data(|d| d.get_temp(watch_key())).unwrap_or_default();
        let mut paste = false;
        ctx.input(|i| {
            for e in &i.events {
                match e {
                    egui::Event::Paste(_) => watch.text = true,
                    egui::Event::Key {
                        key: egui::Key::V | egui::Key::Paste,
                        pressed: true,
                        ..
                    } => watch.pressed = true,
                    egui::Event::Key {
                        key: egui::Key::V | egui::Key::Paste,
                        pressed: false,
                        modifiers,
                        ..
                    } => {
                        // ⌘ still held: typing (or an input method taking
                        // the V press) never counts as a paste.
                        paste |= !watch.pressed && !watch.text && modifiers.command;
                        watch = Watch::default();
                    }
                    _ => {}
                }
            }
        });
        ctx.data_mut(|d| d.insert_temp(watch_key(), watch));
        if paste {
            self.paste_picture(ctx);
        }
    }

    fn paste_picture(&mut self, ctx: &egui::Context) {
        let Some(vault) = self.vault.clone() else {
            return;
        };
        let Some(note) = self.current.clone().filter(|_| {
            self.mode == Mode::Write
                && !super::canvas_view::is_open(ctx)
                && !super::table::is_open(ctx)
        }) else {
            return;
        };
        // Only while the note text has the keyboard.
        if !ctx.memory(|m| m.has_focus(super::link_editor::editor_id(&note))) {
            return;
        }
        if self.busy.is_some() {
            self.notice =
                Some("Wait for the current operation to finish, then paste again.".into());
            return;
        }
        let caret = egui::text_edit::TextEditState::load(ctx, super::link_editor::editor_id(&note))
            .and_then(|s| s.cursor.char_range())
            .map(|r| r.primary.index.max(r.secondary.index))
            .and_then(|c| Some((c, crate::revision(&self.buffers.get(&note)?.text))));
        // Files slice: the attachment location follows the note.
        let folder = self.attachment_folder_of(&note);
        let read = clipboard_reader(ctx);
        let root = vault.root().to_path_buf();
        let (date, time) = crate::dates::now();
        let name = pasted_name(date, time);
        self.job(ctx, "Pasting a picture", move || {
            let result = read()
                .and_then(|picture| encode_png(&picture))
                .map_err(crate::Error::Invalid)
                .and_then(|png| vault.add_attachment_bytes_at(&name, &png, &folder));
            AppEvent::FileOp(super::file_ops::Outcome::Attached(
                super::attachments::Dropped::pasted(root, note, caret, name, result),
            ))
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pictures_encode_as_png_within_limits() {
        let picture = Picture {
            width: 3,
            height: 2,
            rgba: [10u8, 200, 30, 255].repeat(6),
        };
        let png = encode_png(&picture).unwrap();
        assert!(png.starts_with(b"\x89PNG\r\n\x1a\n"));
        let decoded = image::load_from_memory_with_format(&png, image::ImageFormat::Png)
            .unwrap()
            .to_rgba8();
        assert_eq!(decoded.dimensions(), (3, 2));
        assert_eq!(decoded.get_pixel(2, 1).0, [10, 200, 30, 255]);
        let empty = Picture {
            width: 0,
            height: 4,
            rgba: vec![],
        };
        assert!(encode_png(&empty).is_err());
        let short = Picture {
            width: 2,
            height: 2,
            rgba: vec![0; 15],
        };
        assert!(encode_png(&short).is_err());
        let date = crate::dates::Date::parse("2027-03-01").unwrap();
        assert_eq!(
            pasted_name(date, (9, 5)),
            "Pasted picture 2027-03-01 0905.png"
        );
    }
}
