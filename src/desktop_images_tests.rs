//! Pictures: references, resolution, the cache bounds, decoding and export.
use super::*;
use std::collections::BTreeSet;

fn image(target: &str, wiki: bool, alt: &str) -> ImageRef {
    let mut image = ImageRef::new(target, wiki);
    image.alt = alt.to_owned();
    image.finish()
}
fn index(paths: &[&str]) -> FileIndex {
    FileIndex::new(
        paths
            .iter()
            .map(|p| NotebookFile {
                path: (*p).to_owned(),
                bytes: 1,
            })
            .collect(),
        false,
    )
}
/// Resolve against an imaginary notebook holding exactly `files`.
fn find(image: &ImageRef, note: &str, files: &[&str]) -> Found {
    let set: BTreeSet<String> = files.iter().map(|f| f.to_lowercase()).collect();
    let index = index(files);
    resolve(image, Some(note), &index, &mut |p| {
        if set.contains(&p.to_lowercase()) {
            Probe::File
        } else {
            Probe::Absent
        }
    })
}
fn file(path: &str) -> Found {
    Found::File(path.to_owned())
}

#[test]
fn widths_and_descriptions_come_from_the_text_after_a_bar() {
    assert_eq!(parse_width("300"), Some(300));
    assert_eq!(parse_width(" 300x200 "), Some(300));
    assert_eq!(parse_width("300X200"), Some(300));
    for bad in [
        "", "x200", "300x", "abc", "-3", "0", "123456", "30 0", "3.5",
    ] {
        assert_eq!(parse_width(bad), None, "{bad:?}");
    }
    // `![[file.png]]`: the text is the name itself.
    let plain = image("folder/cat.png", true, "folder/cat.png");
    assert_eq!((plain.alt.as_str(), plain.width), ("cat.png", None));
    let sized = image("cat.png", true, "300");
    assert_eq!((sized.alt.as_str(), sized.width), ("cat.png", Some(300)));
    let both = image("cat.png", true, "A sleeping cat|240x100");
    assert_eq!(
        (both.alt.as_str(), both.width),
        ("A sleeping cat", Some(240))
    );
    // A bar that is not a size stays in the description.
    let bar = image("cat.png", true, "left|right");
    assert_eq!((bar.alt.as_str(), bar.width), ("left|right", None));
    // Markdown pictures: alt text, an optional `|width`, percent-decoding.
    let md = image("my%20cat.png", false, "Cat|120");
    assert_eq!(md.target, "my cat.png");
    assert_eq!((md.alt.as_str(), md.width), ("Cat", Some(120)));
    assert_eq!(image("img/a.png", false, "").alt, "a.png");
    assert_eq!(md.label(), "[Image: Cat]");
    assert_eq!(
        image("report.pdf", true, "report.pdf").label(),
        "[File: report.pdf]"
    );
}

#[test]
fn remote_pictures_are_links_and_only_web_addresses_are_offered() {
    let web = image("https://example.invalid/a.png", false, "A");
    assert!(web.is_remote());
    assert_eq!(web.web_address(), Some("https://example.invalid/a.png"));
    let data = image("data:image/png;base64,AAAA", false, "");
    assert!(data.is_remote() && data.web_address().is_none());
    let file = image("file:///etc/passwd.png", false, "");
    assert!(file.is_remote() && file.web_address().is_none());
    assert!(!image("img/a.png", false, "").is_remote());
    // A Windows drive letter is not a scheme.
    assert!(!image("C:/pictures/a.png", false, "").is_remote());
    assert!(is_picture("A.JPEG") && is_picture("x.heic#frag"));
    assert!(
        is_embedded_file("deck.pdf")
            && !is_embedded_file("Ideas")
            && !is_embedded_file("v1.2 plan")
    );
}

#[test]
fn markdown_paths_resolve_from_the_note_then_the_notebook_top() {
    let files = ["notes/img/a.png", "img/a.png", "img/b.png", "deep/c.png"];
    let a = image("img/a.png", false, "");
    // Beside the note first.
    assert_eq!(find(&a, "notes/Day.md", &files), file("notes/img/a.png"));
    // From the notebook's top when not beside the note.
    let b = image("img/b.png", false, "");
    assert_eq!(find(&b, "notes/Day.md", &files), file("img/b.png"));
    // `..` climbs, a leading `/` starts at the top.
    assert_eq!(
        find(&image("../img/b.png", false, ""), "notes/Day.md", &files),
        file("img/b.png")
    );
    assert_eq!(
        find(&image("/img/a.png", false, ""), "notes/Day.md", &files),
        file("img/a.png")
    );
    // A bare name falls back to the name anywhere.
    assert_eq!(
        find(&image("c.png", false, ""), "notes/Day.md", &files),
        file("deep/c.png")
    );
    // A fragment or query is tried without it.
    assert_eq!(
        find(&image("img/b.png#center", false, ""), "Top.md", &files),
        file("img/b.png")
    );
    // Above the notebook: refused, never read.
    assert_eq!(
        find(
            &image("../../outside.png", false, ""),
            "notes/Day.md",
            &files
        ),
        Found::Refused
    );
    assert_eq!(
        find(&image("img/zzz.png", false, ""), "notes/Day.md", &files),
        Found::Missing
    );
    assert_eq!(
        normalize("a/b", "./c/../d.png").as_deref(),
        Some("a/b/d.png")
    );
    assert_eq!(normalize("", "../x.png"), None);
}

#[test]
fn wiki_embeds_resolve_by_name_anywhere_and_the_shortest_path_wins() {
    let files = [
        "projects/2026/photo.png",
        "attachments/photo.png",
        "z/photo.png",
        "archive/old/Diagram.PNG",
        "attachments/b/x.png",
        "attachments/a/x.png",
    ];
    // Same depth: fewer characters wins ("z/photo.png").
    let photo = image("photo.png", true, "photo.png");
    assert_eq!(find(&photo, "notes/Day.md", &files), file("z/photo.png"));
    // Case does not matter.
    assert_eq!(
        find(&image("diagram.png", true, ""), "Day.md", &files),
        file("archive/old/Diagram.PNG")
    );
    // Equal depth and length: by name.
    assert_eq!(
        find(&image("x.png", true, ""), "Day.md", &files),
        file("attachments/a/x.png")
    );
    // A partial path narrows the choice.
    assert_eq!(
        find(&image("2026/photo.png", true, ""), "Day.md", &files),
        file("projects/2026/photo.png")
    );
    assert_eq!(
        find(&image("attachments/photo.png", true, ""), "Day.md", &files),
        file("attachments/photo.png")
    );
    // Wiki embeds ignore the note's folder.
    assert_eq!(
        find(
            &image("photo.png", true, ""),
            "projects/2026/Plan.md",
            &files
        ),
        file("z/photo.png")
    );
    assert_eq!(
        find(&image("none.png", true, ""), "Day.md", &files),
        Found::Missing
    );
    let idx = index(&files);
    assert_eq!(idx.same_name("PHOTO.png"), 3);
    assert_eq!(idx.named("x.png"), Some("attachments/a/x.png"));
}

#[test]
fn links_and_hidden_targets_on_disk_are_refused() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::fs::create_dir_all(root.join("img")).unwrap();
    std::fs::write(root.join("img/a.png"), b"x").unwrap();
    assert_eq!(probe_disk(root, "img/a.png"), Probe::File);
    assert_eq!(probe_disk(root, "img"), Probe::Absent);
    assert_eq!(probe_disk(root, "img/none.png"), Probe::Absent);
    #[cfg(unix)]
    {
        let outside = tempfile::tempdir().unwrap();
        std::fs::write(outside.path().join("secret.png"), b"x").unwrap();
        std::os::unix::fs::symlink(outside.path(), root.join("linked")).unwrap();
        std::os::unix::fs::symlink(root.join("img/a.png"), root.join("alias.png")).unwrap();
        assert_eq!(probe_disk(root, "linked/secret.png"), Probe::Refused);
        assert_eq!(probe_disk(root, "alias.png"), Probe::Refused);
        let found = resolve(
            &image("linked/secret.png", false, ""),
            Some("Day.md"),
            &FileIndex::default(),
            &mut |p| probe_disk(root, p),
        );
        assert_eq!(found, Found::Refused);
    }
}

#[test]
fn the_cache_stays_within_its_byte_budget_and_keeps_what_is_on_screen() {
    let mut lru: Lru<u32, &str> = Lru::new(100, 10);
    lru.insert(1, "a", 40);
    lru.next_frame();
    lru.insert(2, "b", 40);
    lru.next_frame();
    // 1 was used most recently; 2 is the oldest.
    assert!(lru.get(&1).is_some());
    lru.next_frame();
    lru.insert(3, "c", 40);
    assert_eq!(lru.bytes(), 80);
    assert!(lru.peek(&2).is_none() && lru.peek(&1).is_some() && lru.peek(&3).is_some());
    // Replacing an entry replaces its bytes.
    lru.insert(3, "c2", 10);
    assert_eq!(lru.bytes(), 50);
    // Everything touched this frame stays, even over budget...
    lru.get(&1);
    lru.insert(4, "d", 90);
    assert_eq!(lru.len(), 3);
    assert!(lru.bytes() > 100);
    // ...and the next insertion after the frame brings it back within.
    lru.next_frame();
    lru.get(&4);
    lru.insert(5, "e", 5);
    assert!(lru.bytes() <= 100, "{}", lru.bytes());
    assert!(lru.peek(&4).is_some() && lru.peek(&5).is_some());
    // The entry count is bounded too.
    let mut many: Lru<u32, ()> = Lru::new(usize::MAX, 3);
    for i in 0..10 {
        many.next_frame();
        many.insert(i, (), 1);
    }
    assert_eq!(many.len(), 3);
    assert!(many.peek(&9).is_some() && many.peek(&6).is_none());
    many.remove(&9);
    assert_eq!((many.len(), many.bytes()), (2, 2));
}

fn png(w: u32, h: u32, color: impl Fn(u32, u32) -> [u8; 4]) -> Vec<u8> {
    let image = image::RgbaImage::from_fn(w, h, |x, y| image::Rgba(color(x, y)));
    let mut out = std::io::Cursor::new(Vec::new());
    image.write_to(&mut out, image::ImageFormat::Png).unwrap();
    out.into_inner()
}

#[test]
fn png_decodes_and_large_pictures_shrink_to_2048_keeping_their_shape() {
    let small = png(3, 2, |x, _| {
        if x == 0 {
            [255, 0, 0, 255]
        } else {
            [0, 0, 255, 128]
        }
    });
    assert_eq!(dimensions(&small), Some([3, 2]));
    let d = decode(&small).unwrap();
    assert_eq!((d.size, d.original), ([3, 2], [3, 2]));
    assert_eq!(&d.rgba[..4], &[255, 0, 0, 255]);
    assert_eq!(&d.rgba[4..8], &[0, 0, 255, 128]);
    let wide = png(4100, 10, |_, _| [10, 200, 30, 255]);
    let d = decode(&wide).unwrap();
    assert_eq!(d.original, [4100, 10]);
    assert_eq!(d.size, [2048, 5]);
    assert_eq!(d.rgba.len(), 2048 * 5 * 4);
    assert_eq!(&d.rgba[..4], &[10, 200, 30, 255]);
    assert_eq!(fit([1000, 3000], 2048), [683, 2048]);
    assert_eq!(fit([20, 10], 2048), [20, 10]);
    // Not a picture, a truncated one, and one too large to decode.
    assert!(decode(b"GIF89a....").is_err());
    assert!(decode(&small[..30]).is_err());
    let mut huge = small.clone();
    huge[16..20].copy_from_slice(&20_000u32.to_be_bytes());
    huge[20..24].copy_from_slice(&20_000u32.to_be_bytes());
    assert!(decode(&huge).unwrap_err().contains("too large"));
}

/// A 16 × 8 baseline JPEG (left half red, right half blue), made with the
/// system image tool and stripped of its metadata segments.
const WIDE_JPEG: &[u8] = b"\
    \xff\xd8\xff\xc0\x00\x11\x08\x00\x08\x00\x10\x03\x01\x22\x00\x02\x11\x01\x03\x11\x01\xff\
    \xc4\x00\x1f\x00\x00\x01\x05\x01\x01\x01\x01\x01\x01\x00\x00\x00\x00\x00\x00\x00\x00\x01\
    \x02\x03\x04\x05\x06\x07\x08\x09\x0a\x0b\xff\xc4\x00\xb5\x10\x00\x02\x01\x03\x03\x02\x04\
    \x03\x05\x05\x04\x04\x00\x00\x01\x7d\x01\x02\x03\x00\x04\x11\x05\x12\x21\x31\x41\x06\x13\
    \x51\x61\x07\x22\x71\x14\x32\x81\x91\xa1\x08\x23\x42\xb1\xc1\x15\x52\xd1\xf0\x24\x33\x62\
    \x72\x82\x09\x0a\x16\x17\x18\x19\x1a\x25\x26\x27\x28\x29\x2a\x34\x35\x36\x37\x38\x39\x3a\
    \x43\x44\x45\x46\x47\x48\x49\x4a\x53\x54\x55\x56\x57\x58\x59\x5a\x63\x64\x65\x66\x67\x68\
    \x69\x6a\x73\x74\x75\x76\x77\x78\x79\x7a\x83\x84\x85\x86\x87\x88\x89\x8a\x92\x93\x94\x95\
    \x96\x97\x98\x99\x9a\xa2\xa3\xa4\xa5\xa6\xa7\xa8\xa9\xaa\xb2\xb3\xb4\xb5\xb6\xb7\xb8\xb9\
    \xba\xc2\xc3\xc4\xc5\xc6\xc7\xc8\xc9\xca\xd2\xd3\xd4\xd5\xd6\xd7\xd8\xd9\xda\xe1\xe2\xe3\
    \xe4\xe5\xe6\xe7\xe8\xe9\xea\xf1\xf2\xf3\xf4\xf5\xf6\xf7\xf8\xf9\xfa\xff\xc4\x00\x1f\x01\
    \x00\x03\x01\x01\x01\x01\x01\x01\x01\x01\x01\x00\x00\x00\x00\x00\x00\x01\x02\x03\x04\x05\
    \x06\x07\x08\x09\x0a\x0b\xff\xc4\x00\xb5\x11\x00\x02\x01\x02\x04\x04\x03\x04\x07\x05\x04\
    \x04\x00\x01\x02\x77\x00\x01\x02\x03\x11\x04\x05\x21\x31\x06\x12\x41\x51\x07\x61\x71\x13\
    \x22\x32\x81\x08\x14\x42\x91\xa1\xb1\xc1\x09\x23\x33\x52\xf0\x15\x62\x72\xd1\x0a\x16\x24\
    \x34\xe1\x25\xf1\x17\x18\x19\x1a\x26\x27\x28\x29\x2a\x35\x36\x37\x38\x39\x3a\x43\x44\x45\
    \x46\x47\x48\x49\x4a\x53\x54\x55\x56\x57\x58\x59\x5a\x63\x64\x65\x66\x67\x68\x69\x6a\x73\
    \x74\x75\x76\x77\x78\x79\x7a\x82\x83\x84\x85\x86\x87\x88\x89\x8a\x92\x93\x94\x95\x96\x97\
    \x98\x99\x9a\xa2\xa3\xa4\xa5\xa6\xa7\xa8\xa9\xaa\xb2\xb3\xb4\xb5\xb6\xb7\xb8\xb9\xba\xc2\
    \xc3\xc4\xc5\xc6\xc7\xc8\xc9\xca\xd2\xd3\xd4\xd5\xd6\xd7\xd8\xd9\xda\xe2\xe3\xe4\xe5\xe6\
    \xe7\xe8\xe9\xea\xf2\xf3\xf4\xf5\xf6\xf7\xf8\xf9\xfa\xff\xdb\x00\x43\x00\x01\x01\x01\x01\
    \x01\x01\x02\x01\x01\x02\x03\x02\x02\x02\x03\x04\x03\x03\x03\x03\x04\x05\x04\x04\x04\x04\
    \x04\x05\x06\x05\x05\x05\x05\x05\x05\x06\x06\x06\x06\x06\x06\x06\x06\x07\x07\x07\x07\x07\
    \x07\x08\x08\x08\x08\x08\x09\x09\x09\x09\x09\x09\x09\x09\x09\x09\xff\xdb\x00\x43\x01\x01\
    \x01\x01\x02\x02\x02\x04\x02\x02\x04\x09\x06\x05\x06\x09\x09\x09\x09\x09\x09\x09\x09\x09\
    \x09\x09\x09\x09\x09\x09\x09\x09\x09\x09\x09\x09\x09\x09\x09\x09\x09\x09\x09\x09\x09\x09\
    \x09\x09\x09\x09\x09\x09\x09\x09\x09\x09\x09\x09\x09\x09\x09\x09\x09\x09\x09\xff\xdd\x00\
    \x04\x00\x01\xff\xda\x00\x0c\x03\x01\x00\x02\x11\x03\x11\x00\x3f\x00\xfc\x5f\xaf\xc8\x7a\
    \xfd\x78\xaf\xc8\x7a\xff\x00\x54\x3f\xd1\x97\xff\x00\x9a\xdb\xfe\xe9\xff\x00\xfb\xbc\x7f\
    \xb5\x1f\xe9\x0c\xff\x00\xcd\x21\xff\x00\x73\xdf\xfb\xa6\x7f\xff\xd9";

/// `WIDE_JPEG` with an EXIF segment saying "rotate 90° clockwise to view".
fn rotated_jpeg() -> Vec<u8> {
    let mut tiff = b"MM\x00\x2a\x00\x00\x00\x08".to_vec();
    tiff.extend([0x00, 0x01]); // one entry
    tiff.extend([
        0x01, 0x12, 0x00, 0x03, 0x00, 0x00, 0x00, 0x01, 0x00, 0x06, 0x00, 0x00,
    ]);
    tiff.extend([0, 0, 0, 0]);
    let mut segment = b"Exif\x00\x00".to_vec();
    segment.extend(tiff);
    let mut out = WIDE_JPEG[..2].to_vec();
    out.extend([0xFF, 0xE1]);
    out.extend(((segment.len() + 2) as u16).to_be_bytes());
    out.extend(segment);
    out.extend(&WIDE_JPEG[2..]);
    out
}

#[test]
fn jpeg_decodes_and_turns_upright_by_its_orientation() {
    assert_eq!(dimensions(WIDE_JPEG), Some([16, 8]));
    let d = decode(WIDE_JPEG).unwrap();
    assert_eq!((d.size, d.original), ([16, 8], [16, 8]));
    let pixel = |d: &Decoded, x: u32, y: u32| {
        let i = ((y * d.size[0] + x) * 4) as usize;
        [d.rgba[i], d.rgba[i + 1], d.rgba[i + 2], d.rgba[i + 3]]
    };
    let left = pixel(&d, 1, 4);
    let right = pixel(&d, 14, 4);
    assert!(left[0] > 200 && left[2] < 60, "{left:?}");
    assert!(right[2] > 200 && right[0] < 60, "{right:?}");
    // Rotated a quarter turn clockwise: red on top, blue below.
    let d = decode(&rotated_jpeg()).unwrap();
    assert_eq!((d.size, d.original), ([8, 16], [8, 16]));
    let top = pixel(&d, 4, 1);
    let bottom = pixel(&d, 4, 14);
    assert!(top[0] > 200 && top[2] < 60, "{top:?}");
    assert!(bottom[2] > 200 && bottom[0] < 60, "{bottom:?}");
}

#[test]
fn file_addresses_and_base64_are_encoded_exactly() {
    assert_eq!(
        file_url(Path::new("/Notes/My photo #1.png")),
        "file:///Notes/My%20photo%20%231.png"
    );
    assert_eq!(file_url(Path::new("/a/é.png")), "file:///a/%C3%A9.png");
    for (raw, encoded) in [
        ("", ""),
        ("f", "Zg=="),
        ("fo", "Zm8="),
        ("foo", "Zm9v"),
        ("foob", "Zm9vYg=="),
        ("fooba", "Zm9vYmE="),
        ("foobar", "Zm9vYmFy"),
    ] {
        assert_eq!(base64(raw.as_bytes()), encoded);
    }
}

#[test]
fn exported_pages_embed_small_local_pictures_and_never_load_remote_ones() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::fs::create_dir_all(root.join("notes/img")).unwrap();
    std::fs::create_dir_all(root.join("attachments")).unwrap();
    let small = png(2, 2, |_, _| [1, 2, 3, 255]);
    std::fs::write(root.join("notes/img/dot.png"), &small).unwrap();
    std::fs::write(root.join("attachments/report.pdf"), b"%PDF").unwrap();
    let big = root.join("attachments/big.png");
    std::fs::File::create(&big)
        .unwrap()
        .set_len(EMBED_BYTES + 1)
        .unwrap();
    let files = index(&[
        "notes/img/dot.png",
        "attachments/report.pdf",
        "attachments/big.png",
    ]);
    let images = ExportImages::at(root, "notes/Day.md", files);
    let text = "![A dot](img/dot.png)\n\n![[big.png|300]]\n\n![remote](https://example.invalid/x.png)\n\n![[report.pdf]]\n\n![[Other note]]\n\n![gone](img/none.png)\n";
    let html = super::super::export::note_html_with("Day", text, &images);
    let data = format!("data:image/png;base64,{}", base64(&small));
    assert!(
        html.contains(&format!("<img src=\"{data}\" alt=\"A dot\">")),
        "{html}"
    );
    assert!(html.contains(&format!(
        "<img src=\"{}\" alt=\"big.png\" width=\"300\">",
        file_url(&root.join("attachments/big.png"))
    )));
    // A remote picture is a link only; nothing would load it.
    assert!(html.contains(
        "<a class=\"image-link\" href=\"https://example.invalid/x.png\">[Image: remote]</a>"
    ));
    assert!(!html.contains("<img src=\"https://"));
    assert!(html.contains(&format!(
        "<a href=\"{}\">report.pdf</a>",
        file_url(&root.join("attachments/report.pdf"))
    )));
    assert!(html.contains("<a class=\"note\" title=\"Other note\">Other note</a>"));
    assert!(html.contains("gone (picture not found: img/none.png)"));
    // Without a notebook (the plain export), no file is read at all.
    let plain = super::super::export::note_html("Day", text);
    assert!(!plain.contains("<img") && !plain.contains("data:"));
    assert!(plain.contains("[Image: remote]"));
}

#[test]
fn links_to_attachments_use_the_name_unless_it_is_shared_or_unsafe() {
    let idx = index(&[
        "attachments/photo.png",
        "attachments/doc.pdf",
        "a/x.png",
        "b/x.png",
        "attachments/odd [1].png",
    ]);
    let link = super::super::attachments::link_text;
    assert_eq!(link(&idx, "attachments/photo.png"), "![[photo.png]]");
    assert_eq!(link(&idx, "attachments/doc.pdf"), "[[doc.pdf]]");
    assert_eq!(link(&idx, "b/x.png"), "![[b/x.png]]");
    assert_eq!(
        link(&idx, "attachments/odd [1].png"),
        "![odd \\[1\\].png](attachments/odd%20%5B1%5D.png)"
    );
}

#[test]
fn notes_read_pictures_as_text_in_previews() {
    let text = super::super::reader::preview_text(
        "Look: ![[cat.png|200]] and ![A dog](img/dog.jpg).\n\n![[Notes/Plan]]\n",
        200,
    );
    assert!(text.contains("[Image: cat.png]"), "{text}");
    assert!(text.contains("[Image: A dog]"), "{text}");
    assert!(text.contains("Embedded: Notes/Plan"), "{text}");
}
