//! Pictures and attachments through the app's real frames (images slice):
//! pictures drawn in Read view and on canvas cards, files dropped on the
//! Write view, and the attachments list.
use super::*;
use crate::desktop::images::{self, lock};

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
/// A real PNG of one color, from the harness's own encoder.
fn png(w: u32, h: u32, color: [u8; 4]) -> Vec<u8> {
    let mut raw = Vec::new();
    for _ in 0..h {
        raw.push(0);
        for _ in 0..w {
            raw.extend(color);
        }
    }
    png_bytes(w, h, &raw)
}
/// Textured shapes drawn this frame other than text: the pictures.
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
/// Frames until `done` holds: file lists and large pictures load in the background.
fn until(s: &mut Shell, what: &str, done: impl Fn(&Shell) -> bool) {
    let start = std::time::Instant::now();
    while !done(s) {
        assert!(
            start.elapsed() < Duration::from_secs(10),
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
/// Click a control, gathering what the app asked of the platform meanwhile.
fn click_commands(s: &mut Shell, name: &str) -> Vec<egui::OutputCommand> {
    let at = s.node(name).center();
    let mut commands = vec![];
    let mut step = |s: &mut Shell, event: egui::Event| {
        s.frame(vec![event]);
        commands.extend(s.output.platform_output.commands.clone());
    };
    step(s, egui::Event::PointerMoved(at));
    for pressed in [true, false] {
        step(
            s,
            egui::Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: Default::default(),
            },
        );
    }
    step(s, egui::Event::PointerGone);
    s.settle();
    commands
}
fn opened(commands: &[egui::OutputCommand]) -> Vec<String> {
    commands
        .iter()
        .filter_map(|c| match c {
            egui::OutputCommand::OpenUrl(open) => Some(open.url.clone()),
            _ => None,
        })
        .collect()
}
fn copied(commands: &[egui::OutputCommand]) -> Vec<String> {
    commands
        .iter()
        .filter_map(|c| match c {
            egui::OutputCommand::CopyText(text) => Some(text.clone()),
            _ => None,
        })
        .collect()
}

#[test]
fn pictures_show_in_read_view_at_their_size_and_other_files_as_cards() {
    let red = png(8, 4, [220, 20, 20, 255]);
    let blue = png(4, 2, [20, 20, 220, 255]);
    let note = "# Welcome\n\nBefore the picture.\n\n![A red bar](img/red.png)\n\n![[blue.png|40]]\n\n![[nowhere.png]]\n\n![remote](https://example.invalid/x.png)\n\n![[sketch.heic]]\n";
    let dir = notebook(&[
        ("Welcome.md", note.as_bytes()),
        ("img/red.png", &red),
        ("deep/folder/blue.png", &blue),
        ("sketch.heic", b"not decoded here"),
    ]);
    // Narrow enough that Connections (which lists embeds by name) is hidden.
    let mut s = Shell::open(dir, Vec2::new(1000.0, 800.0), 1.0);
    s.app.mode = Mode::Read;
    s.settle();
    // `blue.png` is found by name once the file list is read.
    until(&mut s, "both pictures", |s| pictures(s).len() >= 2);
    // A pixel to a point, like a web page; `|40` sets the width, shape kept.
    let red_at = s.node("A red bar");
    assert_eq!(red_at.size(), Vec2::new(8.0, 4.0));
    let blue_at = s.node("blue.png");
    assert_eq!(blue_at.size(), Vec2::new(40.0, 20.0));
    let drawn = pictures(&s);
    for at in [red_at, blue_at] {
        assert!(
            drawn
                .iter()
                .any(|(_, r)| (r.center() - at.center()).length() < 1.0),
            "{drawn:?}"
        );
    }
    // The textures hold the decoded pixels.
    let textures = &s.raster.textures;
    assert!(textures
        .values()
        .any(|(w, h, px)| (*w, *h) == (8, 4) && px[0] == Color32::from_rgb(220, 20, 20)));
    assert!(textures
        .values()
        .any(|(w, h, px)| (*w, *h) == (4, 2) && px[0] == Color32::from_rgb(20, 20, 220)));
    // Text around pictures reads as before; a missing picture says so.
    assert!(showing(&s, "Before the picture."));
    assert!(showing(&s, "Not found in this notebook: nowhere.png"));
    // A remote picture stays a link: no texture, nothing fetched.
    assert!(has_node(&s, "[Image: remote]"));
    assert_eq!(pictures(&s).len(), 2);
    // A format Note Lab does not draw is a card that opens the file.
    // Media slice: on macOS, ImageIO tries it (in the background) and the
    // card says why it could not.
    let card = if cfg!(target_os = "macos") {
        "Could not show this picture: macOS cannot read this picture"
    } else {
        // Render slice: GIF, BMP and SVG are drawn too now.
        "HEIC picture · open it to view; Note Lab draws PNG, JPEG, GIF, BMP and SVG"
    };
    until(&mut s, "the HEIC card", |s| showing(s, card));
    let urls = opened(&click_commands(&mut s, "Open sketch.heic"));
    assert_eq!(urls.len(), 1, "{urls:?}");
    assert!(urls[0].starts_with("file:///") && urls[0].ends_with("/sketch.heic"));
    // Both pictures are cached, within bounds.
    let (bytes, entries) = lock(&images::library(&s.ctx)).cache_use();
    assert!(
        bytes >= (8 * 4 + 4 * 2) * 4 && entries >= 2,
        "{bytes} {entries}"
    );
}

#[test]
fn a_large_picture_decodes_off_the_ui_thread_shrinks_and_fits_the_column() {
    // 2600 × 130 stored without compression: well over the size decoded at once.
    let wide = png(2600, 130, [30, 120, 200, 255]);
    assert!(wide.len() > 1_000_000);
    let dir = notebook(&[
        ("Welcome.md", b"# Welcome\n\n![Wide view](wide.png)\n"),
        ("wide.png", &wide),
    ]);
    let mut s = Shell::open(dir, Vec2::new(1000.0, 800.0), 1.0);
    s.app.mode = Mode::Read;
    s.settle();
    until(&mut s, "the picture", |s| !pictures(s).is_empty());
    // As wide as the reading column, its shape kept (20:1).
    let at = s.node("Wide view");
    assert!(at.width() > 400.0 && at.width() <= 720.0, "{at:?}");
    assert!((at.width() / at.height() - 20.0).abs() < 0.2, "{at:?}");
    // The texture is at most 2048 pixels on its longest side.
    assert!(s
        .raster
        .textures
        .values()
        .any(|(w, h, _)| (*w, *h) == (2048, 102)));
    assert!(!s.raster.textures.values().any(|(w, _, _)| *w > 2048));
}

#[test]
fn a_changed_picture_file_is_drawn_again() {
    let dir = notebook(&[
        ("Welcome.md", b"# Welcome\n\n![Dot](dot.png)\n"),
        ("dot.png", &png(2, 2, [0, 0, 0, 255])),
    ]);
    let root = dir.path().to_path_buf();
    let mut s = Shell::open(dir, Vec2::new(1280.0, 850.0), 1.0);
    s.app.mode = Mode::Read;
    s.settle();
    until(&mut s, "the picture", |s| !pictures(s).is_empty());
    assert_eq!(s.node("Dot").size(), Vec2::new(2.0, 2.0));
    // Same path, new size and contents: checked again within a second.
    fs::write(root.join("dot.png"), png(6, 3, [0, 0, 0, 255])).unwrap();
    until(&mut s, "the new picture", |s| {
        has_node(s, "Dot") && s.node("Dot").size() == Vec2::new(6.0, 3.0)
    });
}

#[test]
fn a_canvas_card_for_a_picture_shows_the_picture() {
    let board = r#"{"nodes":[{"id":"p1","type":"file","file":"img/red.png","x":0,"y":0,"width":300,"height":200}],"edges":[]}"#;
    let dir = notebook(&[
        ("Welcome.md", b"# Welcome\n"),
        ("img/red.png", &png(30, 20, [220, 20, 20, 255])),
        ("Board.canvas", board.as_bytes()),
    ]);
    let mut s = Shell::open(dir, Vec2::new(1280.0, 850.0), 1.0);
    let ctx = s.ctx.clone();
    s.app.open_canvas(&ctx, "Board.canvas");
    s.wait_idle();
    until(&mut s, "the picture card", |s| !pictures(s).is_empty());
    let card = s.node("file card img/red.png");
    let (_, picture) = pictures(&s)[0];
    assert!(
        card.expand(1.0).contains_rect(picture),
        "{card:?} {picture:?}"
    );
    // Fitted inside the card with its shape kept (3:2).
    assert!((picture.width() / picture.height() - 1.5).abs() < 0.03);
    assert!(picture.width() > card.width() * 0.5);
    // Double-clicking it opens the file with the system.
    let at = card.center();
    let mut commands = vec![];
    s.frame(vec![egui::Event::PointerMoved(at)]);
    for _ in 0..2 {
        for pressed in [true, false] {
            s.frame(vec![egui::Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            }]);
            commands.extend(s.output.platform_output.commands.clone());
        }
    }
    let urls = opened(&commands);
    assert!(urls.iter().any(|u| u.ends_with("/img/red.png")), "{urls:?}");
}

#[test]
fn dropped_files_are_copied_into_attachments_and_linked_at_the_caret_in_one_undo() {
    let start = "# Welcome\n\nStart here.\n";
    let dir = notebook(&[("Welcome.md", start.as_bytes())]);
    let root = dir.path().to_path_buf();
    let outside = tempfile::tempdir_in(work()).unwrap();
    let photo = outside.path().join("photo.png");
    fs::write(&photo, png(6, 3, [10, 160, 90, 255])).unwrap();
    let pdf = outside.path().join("Field notes.pdf");
    fs::write(&pdf, b"%PDF-1.4 test").unwrap();
    let markdown = outside.path().join("Idea.md");
    fs::write(&markdown, "# Idea\n").unwrap();
    let mut s = Shell::open(dir, Vec2::new(1280.0, 850.0), 1.0);
    s.app.mode = Mode::Write;
    s.app.editor_focus = true;
    s.settle();
    let id = s.app.current.clone().unwrap();
    let editor = crate::desktop::link_editor::editor_id(&id);
    let place_caret = |s: &mut Shell, at: usize| {
        let mut state = egui::text_edit::TextEditState::load(&s.ctx, editor).unwrap_or_default();
        state
            .cursor
            .set_char_range(Some(egui::text::CCursorRange::one(
                egui::text::CCursor::new(at),
            )));
        state.store(&s.ctx, editor);
        s.settle();
    };
    let drop = |s: &mut Shell, files: &[&Path]| {
        let dropped: Vec<_> = files
            .iter()
            .map(|p| egui::DroppedFile {
                path: Some(p.to_path_buf()),
                ..Default::default()
            })
            .collect();
        s.frame_with(vec![], |raw| raw.dropped_files = dropped);
        s.wait_idle();
    };
    // The caret right after "Start here.".
    place_caret(
        &mut s,
        start.find("Start here.").unwrap() + "Start here.".len(),
    );
    drop(&mut s, &[&photo, &pdf]);
    assert_eq!(
        fs::read(root.join("attachments/photo.png")).unwrap(),
        fs::read(&photo).unwrap()
    );
    assert!(root.join("attachments/Field notes.pdf").is_file());
    assert_eq!(
        s.app.buffers[&id].text,
        "# Welcome\n\nStart here.![[photo.png]]\n[[Field notes.pdf]]\n"
    );
    let notice = s.app.notice.clone().unwrap();
    assert!(
        notice.starts_with("Attached 2 files in attachments/."),
        "{notice}"
    );
    // The original stays where it was; the note is not saved by this.
    assert!(photo.is_file());
    assert_eq!(fs::read_to_string(root.join("Welcome.md")).unwrap(), start);
    // Both links came in as one edit: one undo removes them.
    s.frame(vec![key(egui::Key::Z, true)]);
    s.settle();
    assert_eq!(s.app.buffers[&id].text, start);
    // The same picture again: a second copy under a free name.
    place_caret(&mut s, start.chars().count());
    drop(&mut s, &[&photo]);
    assert!(root.join("attachments/photo 2.png").is_file());
    assert_eq!(
        fs::read(root.join("attachments/photo.png")).unwrap(),
        fs::read(&photo).unwrap()
    );
    assert_eq!(s.app.buffers[&id].text, format!("{start}![[photo 2.png]]"));
    // A Markdown file is refused and the writing is unchanged.
    let before = s.app.buffers[&id].text.clone();
    drop(&mut s, &[&markdown]);
    assert_eq!(s.app.buffers[&id].text, before);
    let notice = s.app.notice.clone().unwrap();
    assert!(notice.contains("Idea.md is a Markdown file"), "{notice}");
    assert!(!root.join("attachments/Idea.md").exists());
    // Read view draws the new picture.
    s.app.mode = Mode::Read;
    s.settle();
    until(&mut s, "the dropped picture", |s| !pictures(s).is_empty());
    assert_eq!(s.node("photo 2.png").size(), Vec2::new(6.0, 3.0));
    // Dropped on Read view: nothing is copied, and the notice says where to drop.
    drop(&mut s, &[&photo]);
    assert!(s
        .app
        .notice
        .as_deref()
        .unwrap()
        .contains("open a note in Write view"));
    assert!(!root.join("attachments/photo 3.png").exists());
}

#[test]
fn show_attachments_lists_files_that_are_not_notes_to_open_or_copy_as_links() {
    let dir = notebook(&[
        ("Welcome.md", b"# Welcome\n"),
        ("attachments/photo.png", &png(2, 2, [1, 2, 3, 255])),
        ("docs/Plan.pdf", b"%PDF-1.4"),
        ("Board.canvas", br#"{"nodes":[],"edges":[]}"#),
        ("notes/Other.md", b"# Other\n"),
    ]);
    let mut s = Shell::open(dir, Vec2::new(1280.0, 850.0), 1.0);
    s.frame(vec![key(egui::Key::P, true)]);
    s.settle();
    s.frame(vec![egui::Event::Text("show attachments".into())]);
    s.frame(vec![key(egui::Key::Enter, false)]);
    s.settle();
    until(&mut s, "the list", |s| has_node(s, "Open photo.png"));
    assert!(showing(
        &s,
        "2 files in this notebook that are not notes. Open one, or copy a link to paste into a note."
    ));
    assert!(has_node(&s, "Open Plan.pdf"));
    assert!(!has_node(&s, "Open Board.canvas") && !has_node(&s, "Open Other.md"));
    // Typing narrows the list.
    s.frame(vec![egui::Event::Text("plan".into())]);
    s.settle();
    assert!(has_node(&s, "Open Plan.pdf") && !has_node(&s, "Open photo.png"));
    for _ in 0..4 {
        s.frame(vec![key(egui::Key::Backspace, false)]);
    }
    s.settle();
    assert!(has_node(&s, "Open photo.png"));
    // Copy a link; open a file with the system.
    let commands = click_commands(&mut s, "Copy link to photo.png");
    assert_eq!(copied(&commands), ["![[photo.png]]"]);
    let commands = click_commands(&mut s, "Copy link to Plan.pdf");
    assert_eq!(copied(&commands), ["[[Plan.pdf]]"]);
    let urls = opened(&click_commands(&mut s, "Open Plan.pdf"));
    assert_eq!(urls.len(), 1);
    assert!(urls[0].ends_with("/docs/Plan.pdf"), "{urls:?}");
    // Escape closes it.
    s.frame(vec![key(egui::Key::Escape, false)]);
    s.settle();
    assert!(!has_node(&s, "Open Plan.pdf"));
}

#[test]
fn links_to_attached_files_open_them_from_read_view() {
    let dir = notebook(&[
        (
            "Welcome.md",
            b"# Welcome\n\nSee [[Plan.pdf]] for the plan.\n",
        ),
        ("docs/Plan.pdf", b"%PDF-1.4"),
    ]);
    // Narrow enough that Connections (which lists the link too) is hidden.
    let mut s = Shell::open(dir, Vec2::new(1000.0, 800.0), 1.0);
    s.app.mode = Mode::Read;
    s.settle();
    until(&mut s, "the file list", |s| {
        lock(&images::library(&s.ctx)).index().files().len() == 1
    });
    let urls = opened(&click_commands(&mut s, "Plan.pdf"));
    assert_eq!(urls.len(), 1, "{urls:?}");
    assert!(urls[0].ends_with("/docs/Plan.pdf"));
    // The note did not change and no error was shown.
    assert!(s.app.notice.is_none(), "{:?}", s.app.notice);
}

#[test]
#[ignore = "writes review screenshots; set NOTE_LAB_SHOTS to an output folder"]
fn render_picture_shots() {
    let Some(out) = std::env::var_os("NOTE_LAB_SHOTS").map(PathBuf::from) else {
        return;
    };
    fs::create_dir_all(&out).unwrap();
    let mut raw = Vec::new();
    for y in 0..160u32 {
        raw.push(0);
        for x in 0..300u32 {
            raw.extend([(x * 255 / 300) as u8, (y * 255 / 160) as u8, 180, 255]);
        }
    }
    let note = "# Field trip\n\nThe ridge at dawn, before the fog lifted.\n\n![The ridge at dawn](img/ridge.png)\n\nA smaller copy: ![[ridge.png|120]]\n\n![[sketch.heic]]\n\n![[Survey.pdf]]\n\n![[lost.png]]\n\n![Map tile](https://example.invalid/tile.png)\n";
    let dir = notebook(&[
        ("Field trip.md", note.as_bytes()),
        ("Welcome.md", b"# Welcome\n"),
        ("img/ridge.png", &png_bytes(300, 160, &raw)),
        ("sketch.heic", b"x"),
        ("attachments/Survey.pdf", b"%PDF"),
    ]);
    let mut s = Shell::open(dir, Vec2::new(1000.0, 800.0), 1.0);
    s.select("Field trip.md");
    s.app.mode = Mode::Read;
    s.settle();
    until(&mut s, "pictures", |s| pictures(s).len() >= 2);
    s.shoot(&out.join("pictures-read.png"));
    s.app.show_attachments(&s.ctx.clone());
    s.settle();
    until(&mut s, "the list", |s| has_node(s, "Open Survey.pdf"));
    s.shoot(&out.join("pictures-attachments.png"));
}
