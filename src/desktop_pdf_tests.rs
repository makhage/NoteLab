//! PDF slice: the exporter without the UI: embeds three levels deep,
//! pictures from the notebook (JPEG passed through, PNG with transparency),
//! the title and properties options, saving inside and outside a notebook,
//! and a long note's page count and time.
use super::pdf::Obj;
use super::*;
use std::fs;

#[path = "desktop_mermaid_flows_pdf_tests.rs"] // mm-flows
mod mm_flows; // mm-flows

/// An 8×6 baseline JPEG of a colour ramp (made with `sips`), with an EXIF
/// block that does not turn it.
const TINY_JPEG: &str = "ffd8ffe000104a46494600010100004800480000ffe1004c4578696600004d4d002a00000008000187690004000000010000001a000000000003a00100030000000100010000a00200040000000100000008a0030004000000010000000600000000ffed003850686f746f73686f7020332e30003842494d04040000000000003842494d0425000000000010d41d8cd98f00b204e9800998ecf8427effc00011080006000803012200021101031101ffc4001f0000010501010101010100000000000000000102030405060708090a0bffc400b5100002010303020403050504040000017d01020300041105122131410613516107227114328191a1082342b1c11552d1f02433627282090a161718191a25262728292a3435363738393a434445464748494a535455565758595a636465666768696a737475767778797a838485868788898a92939495969798999aa2a3a4a5a6a7a8a9aab2b3b4b5b6b7b8b9bac2c3c4c5c6c7c8c9cad2d3d4d5d6d7d8d9dae1e2e3e4e5e6e7e8e9eaf1f2f3f4f5f6f7f8f9faffc4001f0100030101010101010101010000000000000102030405060708090a0bffc400b51100020102040403040705040400010277000102031104052131061241510761711322328108144291a1b1c109233352f0156272d10a162434e125f11718191a262728292a35363738393a434445464748494a535455565758595a636465666768696a737475767778797a82838485868788898a92939495969798999aa2a3a4a5a6a7a8a9aab2b3b4b5b6b7b8b9bac2c3c4c5c6c7c8c9cad2d3d4d5d6d7d8d9dae2e3e4e5e6e7e8e9eaf2f3f4f5f6f7f8f9faffdb004300020202020202030202030403030304050404040405070505050505070807070707070708080808080808080a0a0a0a0a0a0b0b0b0b0b0d0d0d0d0d0d0d0d0d0dffdb004301020202030303060303060d0907090d0d0d0d0d0d0d0d0d0d0d0d0d0d0d0d0d0d0d0d0d0d0d0d0d0d0d0d0d0d0d0d0d0d0d0d0d0d0d0d0d0d0d0d0d0d0d0d0d0dffdd00040001ffda000c03010002110311003f00f47f03fc01d0ff0077cc7dbb1ff0af55ff008505a1fac7f91ff0aebfc0fd23fc2bd56bf19f1af89f35ff005b311fbf97f4d9d9e06f19675fea8e1ffda65fd247ffd9";

pub(in crate::desktop) fn tiny_jpeg() -> Vec<u8> {
    (0..TINY_JPEG.len() / 2)
        .map(|i| u8::from_str_radix(&TINY_JPEG[2 * i..2 * i + 2], 16).unwrap())
        .collect()
}

/// A 6×4 PNG whose left half is transparent.
pub(super) fn alpha_png() -> Vec<u8> {
    use image::{codecs::png::PngEncoder, ExtendedColorType, ImageEncoder};
    let rgba: Vec<u8> = (0..24)
        .flat_map(|i| [30, 120, 220, if i % 6 < 3 { 0 } else { 255 }])
        .collect();
    let mut out = Vec::new();
    PngEncoder::new(&mut out)
        .write_image(&rgba, 6, 4, ExtendedColorType::Rgba8)
        .unwrap();
    out
}

fn notebook(files: &[(&str, &[u8])]) -> tempfile::TempDir {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let dir = tempfile::tempdir_in(root.join(".test-work")).unwrap();
    for (path, bytes) in files {
        let path = dir.path().join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, bytes).unwrap();
    }
    dir
}

fn request(dir: &Path, note: &str, settings: Settings) -> Request {
    let vault = Vault::open(dir).unwrap();
    let snapshot = vault.snapshot().unwrap();
    let n = snapshot
        .notes
        .iter()
        .find(|n| n.path == note)
        .unwrap()
        .clone();
    let mut files = Vec::new();
    for entry in walk(dir) {
        let rel = entry
            .strip_prefix(dir)
            .unwrap()
            .to_string_lossy()
            .replace('\\', "/");
        if !rel.ends_with(".md") && !rel.starts_with('.') {
            files.push(crate::storage::NotebookFile {
                path: rel,
                bytes: 1,
            });
        }
    }
    Request {
        title: Path::new(&n.path)
            .file_stem()
            .unwrap()
            .to_string_lossy()
            .into_owned(),
        note_id: n.id.clone(),
        note_path: n.path.clone(),
        text: n.text.to_string(),
        snapshot: Some(Arc::new(snapshot)),
        open_texts: BTreeMap::new(),
        root: Some(vault.root().to_path_buf()),
        index: Arc::new(images::FileIndex::new(files, false)),
        settings,
        serif: false,
        created: 1_795_000_000,
    }
}

fn walk(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for entry in fs::read_dir(dir).unwrap().flatten() {
        let path = entry.path();
        if path.is_dir() {
            if !entry.file_name().to_string_lossy().starts_with('.') {
                out.extend(walk(&path));
            }
        } else {
            out.push(path);
        }
    }
    out
}

fn all_text(parsed: &pdf::Parsed) -> String {
    (0..parsed.pages.len())
        .map(|p| parsed.page_text(p))
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn plain_jpegs_pass_through_and_others_are_decoded() {
    let jpeg = tiny_jpeg();
    assert_eq!(plain_jpeg(&jpeg), Some((8, 6, 3)));
    // Twelve-bit samples: decoded instead.
    let mut twelve = jpeg.clone();
    let sof = twelve.windows(2).position(|w| w == [0xFF, 0xC0]).unwrap();
    twelve[sof + 4] = 12;
    assert_eq!(plain_jpeg(&twelve), None);
    assert_eq!(plain_jpeg(b"\xFF\xD8\xFF"), None);
    assert_eq!(plain_jpeg(&alpha_png()), None);
    assert!(matches!(
        pixels(jpeg).unwrap(),
        Pixels::Jpeg { width: 8, .. }
    ));
    assert!(matches!(
        pixels(alpha_png()).unwrap(),
        Pixels::Rgba {
            width: 6,
            height: 4,
            ..
        }
    ));
    assert!(pixels(b"not a picture".to_vec()).is_err());
}

#[test]
fn a_note_exports_with_its_pictures_embeds_and_searchable_text() {
    let jpeg = tiny_jpeg();
    let png = alpha_png();
    let dir = notebook(&[
        (
            "Trip.md",
            b"---\nstatus: draft\nplace: Lisbon\n---\n# Trip\n\nWe walked to the [harbour](https://example.org/harbour).\n\n![[photo.jpg|300]]\n\n![logo](pics/logo.png)\n\n![[Day one]]\n\n![missing](nowhere.png)\n",
        ),
        (
            "Day one.md",
            b"# Day one\n\nMorning market notes.\n\n![[Day two#Evening]]\n",
        ),
        (
            "Day two.md",
            b"# Day two\n\nSkipped part.\n\n## Evening\n\nFado in Alfama.\n\n![[Day three]]\n",
        ),
        ("Day three.md", b"# Day three\n\nThird level text.\n\n![[Trip]]\n"),
        ("photo.jpg", &jpeg),
        ("pics/logo.png", &png),
    ]);
    let req = request(dir.path(), "Trip.md", Settings::default());
    let progress = AtomicUsize::new(0);
    let built = build(&req, &progress).unwrap();
    assert_eq!(built.missing_pictures, 1);
    let parsed = pdf::check(&built.bytes).unwrap();
    let text = all_text(&parsed);
    // The title, the properties and the body, embeds three levels deep.
    assert!(text.contains("Trip") && text.contains("Lisbon"), "{text}");
    assert!(text.contains("Morning market notes"), "{text}");
    assert!(
        text.contains("Fado in Alfama") && !text.contains("Skipped part"),
        "{text}"
    );
    assert!(text.contains("Third level text"), "{text}");
    assert!(text.contains("[Image: missing]"), "{text}");
    // The fourth level (Trip again) stays a reference, not a loop.
    assert_eq!(text.matches("We walked to the").count(), 1);
    // A JPEG passed through, a PNG with a soft mask, and the link.
    let images: Vec<&Obj> = parsed
        .objects
        .values()
        .map(|(o, _)| o)
        .filter(|o| o.get("Subtype").and_then(Obj::as_name) == Some("Image"))
        .collect();
    assert!(images
        .iter()
        .any(|o| o.get("Filter").and_then(Obj::as_name) == Some("DCTDecode")));
    assert!(images.iter().any(|o| o.get("SMask").is_some()));
    let page = parsed.get(parsed.pages[0]).unwrap();
    let Some(Obj::Array(annots)) = page.get("Annots") else {
        panic!("no link");
    };
    let link = parsed.get(annots[0].as_ref().unwrap()).unwrap();
    assert_eq!(
        link.get("A").and_then(|a| a.get("URI")),
        Some(&Obj::Str(b"https://example.org/harbour".to_vec()))
    );
    // Every font carries a ToUnicode map.
    for (o, _) in parsed.objects.values() {
        if o.get("Subtype").and_then(Obj::as_name) == Some("Type0") {
            assert!(o.get("ToUnicode").is_some());
        }
    }
    assert!(!built.fonts.is_empty());
}

#[test]
fn the_title_and_properties_follow_the_options() {
    let dir = notebook(&[(
        "Plan.md",
        b"---\nowner: Ana\n---\nNo heading here, just words.\n",
    )]);
    let progress = AtomicUsize::new(0);
    let with = build(
        &request(dir.path(), "Plan.md", Settings::default()),
        &progress,
    )
    .unwrap();
    let text = all_text(&pdf::check(&with.bytes).unwrap());
    assert!(text.contains("Plan") && text.contains("Ana"), "{text}");
    let without = Settings {
        title: false,
        properties: false,
        ..Default::default()
    };
    let bare = build(&request(dir.path(), "Plan.md", without), &progress).unwrap();
    let text = all_text(&pdf::check(&bare.bytes).unwrap());
    assert!(!text.contains("Plan") && !text.contains("Ana"), "{text}");
    assert!(text.contains("No heading here"));
    // A note that starts with its own title does not get it twice.
    let dir = notebook(&[("Plan.md", b"# Plan\n\nBody.\n")]);
    let built = build(
        &request(dir.path(), "Plan.md", Settings::default()),
        &progress,
    )
    .unwrap();
    let text = all_text(&pdf::check(&built.bytes).unwrap());
    assert_eq!(text.matches("Plan").count(), 1, "{text}");
}

#[test]
fn settings_shape_the_page() {
    let s = Settings {
        size: PageSize::A4,
        landscape: true,
        margins: Margins::Custom,
        custom_mm: 25.4,
        scale: 80,
        ..Default::default()
    };
    let o = s.options();
    assert_eq!(o.page, (841.89, 595.28));
    assert!((o.margin - 72.0).abs() < 0.01);
    assert!((o.scale - 0.8).abs() < 1e-6);
    assert_eq!(Settings::default().options().page, (612.0, 792.0));
    let none = Settings {
        margins: Margins::None,
        scale: 1000,
        ..Default::default()
    };
    assert_eq!(none.options().margin, 0.0);
    assert_eq!(none.options().scale, 2.0);
}

#[test]
fn saving_outside_replaces_atomically_and_inside_never_replaces() {
    let dir = notebook(&[("Note.md", b"# Note\n"), ("Note.pdf", b"old")]);
    let vault = Vault::open(dir.path()).unwrap();
    // Inside the notebook: the guarded write picks a free name.
    let (path, saved) = save(b"%PDF-new", &dir.path().join("Note.pdf"), Some(&vault)).unwrap();
    assert_eq!(saved.as_deref(), Some("Note 2.pdf"));
    assert_eq!(fs::read(dir.path().join("Note.pdf")).unwrap(), b"old");
    assert_eq!(fs::read(&path).unwrap(), b"%PDF-new");
    // Hidden folders inside are refused.
    assert!(save(b"x", &dir.path().join(".note-lab/Out.pdf"), Some(&vault)).is_err());
    // Outside: replaced as one step, nothing left beside it.
    let out = notebook(&[("Other.pdf", b"old")]);
    let target = out.path().join("Other.pdf");
    let (path, saved) = save(b"%PDF-replaced", &target, Some(&vault)).unwrap();
    assert_eq!((path.as_path(), saved), (target.as_path(), None));
    assert_eq!(fs::read(&target).unwrap(), b"%PDF-replaced");
    assert_eq!(fs::read_dir(out.path()).unwrap().count(), 1);
    assert!(save(b"x", Path::new("Out.pdf"), None).is_err());
}

/// A long note: 480 KB of headings, paragraphs, lists, code, tables,
/// quotes and formulas.
pub(super) fn long_note(bytes: usize) -> String {
    let mut text = String::from("# Field guide\n\n");
    let mut i = 0;
    while text.len() < bytes {
        text.push_str(&format!(
            "## Section {i}\n\nThe notebook keeps **plain Markdown** files close to hand, with [links](https://example.org/{i}) and `code` and ==marks== and $x_{i}^2$ in the text, while pages flow from one to the next without losing a word of section {i}.\n\n- first point {i}\n- second point with more words to wrap across the line\n  - nested point\n- [x] a finished task\n\n> A quotation that runs long enough to wrap onto a second line of the page {i}.\n\n```rust\nfn section_{i}(x: u32) -> u32 {{\n    x * {i} + 1 // comment\n}}\n```\n\n| Name | Count | Note |\n|---|---:|:---:|\n| a{i} | {i} | short |\n| b{i} | {} | a longer cell that wraps |\n\n",
            i * 3
        ));
        i += 1;
    }
    text
}

#[test]
fn a_long_note_exports_in_reasonable_time() {
    let note = long_note(480 * 1024);
    let dir = notebook(&[("Guide.md", note.as_bytes())]);
    let req = request(dir.path(), "Guide.md", Settings::default());
    let progress = AtomicUsize::new(0);
    let started = Instant::now();
    let built = build(&req, &progress).unwrap();
    let took = started.elapsed();
    eprintln!(
        "480 KB note: {} pages, {} bytes, {:.2} s",
        built.pages,
        built.bytes.len(),
        took.as_secs_f64()
    );
    assert!(built.pages > 150, "{} pages", built.pages);
    assert!(!built.truncated);
    // Generous for unoptimised test builds on a busy machine.
    assert!(took.as_secs() < 120, "{took:?}");
    let parsed = pdf::check(&built.bytes).unwrap();
    assert_eq!(parsed.pages.len(), built.pages);
    let last = parsed.page_text(built.pages - 1);
    assert!(last.contains(&format!("{0} / {0}", built.pages)), "{last}");
}

/// A showcase note with every kind of block.
fn showcase() -> String {
    "---\ntags: [demo, pdf]\nstatus: draft\n---\n# Showcase\n\nA claim worth checking[^1], with ==the key phrase== marked, some *italic*, **bold**, ~~struck~~ and `inline code`. See [the site](https://example.org) and [[#Tables|the tables]].\n\nThe rate grows as $r_{n+1} = r_n^2 + \\alpha$, where $\\alpha \\le \\frac{1}{2}$.\n\n$$\\int_0^1 x^2\\,dx = \\frac{1}{3}$$\n\n> [!tip] Keep evidence close\n> Quote the source next to the claim it supports.\n\n> A plain quotation stays a quotation.\n\n1. First\n2. Second\n   - nested bullet\n   - [x] done task\n   - [ ] open task\n\n```python\ndef area(r):\n    # a comment\n    return 3.14159 * r ** 2\n```\n\n## Tables\n\n| Name | Count | Note |\n|---|---:|:---:|\n| alpha | 1 | short |\n| beta | 22 | a longer cell that wraps onto another line |\n\n```mermaid\ngraph LR\nA[Start] --> B{Choose}\nB -->|yes| C(Done)\nB -->|no| D[Retry]\n```\n\n中文排版测试，日本語のテキスト。Emoji 😀 ✓.\n\n![[photo.jpg|240]]\n\n![logo](logo.png)\n\n---\n\n[^1]: Reading notes, page 12.\n".into()
}

/// Writes a sample PDF to `$NOTE_LAB_PDF_SAMPLE` for a look (opt-in).
#[test]
#[ignore = "writes a sample PDF; set NOTE_LAB_PDF_SAMPLE to its path"]
fn write_sample_pdf() {
    let Some(out) = std::env::var_os("NOTE_LAB_PDF_SAMPLE").map(PathBuf::from) else {
        return;
    };
    let jpeg = tiny_jpeg();
    let png = alpha_png();
    let note = showcase();
    let dir = notebook(&[
        ("Showcase.md", note.as_bytes()),
        ("photo.jpg", &jpeg),
        ("logo.png", &png),
    ]);
    let req = request(dir.path(), "Showcase.md", Settings::default());
    let progress = AtomicUsize::new(0);
    let built = build(&req, &progress).unwrap();
    eprintln!("fonts: {:?}\nskipped: {:?}", built.fonts, built.skipped);
    fs::write(out, &built.bytes).unwrap();
}

/// `qpdf --check` or `mutool info`, when either is installed (opt-in;
/// nothing is installed for it).
#[test]
#[ignore = "runs qpdf or mutool on an export when one is installed"]
fn external_tools_accept_the_output() {
    let tools: [(&str, &[&str]); 2] = [("qpdf", &["--check"]), ("mutool", &["info"])];
    let available: Vec<_> = tools
        .iter()
        .filter(|(t, _)| {
            std::process::Command::new(t)
                .arg("--version")
                .output()
                .is_ok()
        })
        .collect();
    if available.is_empty() {
        eprintln!("neither qpdf nor mutool is installed; nothing to run");
        return;
    }
    let note = showcase();
    let dir = notebook(&[("Showcase.md", note.as_bytes())]);
    let req = request(dir.path(), "Showcase.md", Settings::default());
    let built = build(&req, &AtomicUsize::new(0)).unwrap();
    let path = dir.path().join("out.pdf");
    fs::write(&path, &built.bytes).unwrap();
    for (tool, args) in available {
        let out = std::process::Command::new(tool)
            .args(*args)
            .arg(&path)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{tool}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
}

#[test]
fn the_showcase_exports_and_checks() {
    let jpeg = tiny_jpeg();
    let png = alpha_png();
    let note = showcase();
    let dir = notebook(&[
        ("Showcase.md", note.as_bytes()),
        ("photo.jpg", &jpeg),
        ("logo.png", &png),
    ]);
    let req = request(dir.path(), "Showcase.md", Settings::default());
    let built = build(&req, &AtomicUsize::new(0)).unwrap();
    let parsed = pdf::check(&built.bytes).unwrap();
    let text = all_text(&parsed);
    for words in [
        "Showcase",
        "the key phrase",
        "Keep evidence close",
        "nested bullet",
        "area",
        "longer cell",
        "Choose",
        "Reading notes, page 12.",
    ] {
        assert!(text.contains(words), "{words} missing from {text}");
    }
    // CJK needs a system face (STHeiti or Arial Unicode); with egui's built-in
    // fonts forced (the fallback-font gate) there is none to embed, so those
    // characters are left out rather than drawn as boxes.
    let system_fonts =
        cfg!(target_os = "macos") && std::env::var_os("NOTE_LAB_BUILTIN_FONTS").is_none();
    if system_fonts {
        assert!(text.contains("中文排版测试"), "CJK missing from {text}");
    }
    assert_eq!(built.missing_pictures, 0);
}

#[test]
fn another_reader_in_the_app_agrees_with_the_checker() {
    // The render slice's own page counter and inflater (written separately
    // for PDF cards) read the same file.
    let note = showcase();
    let dir = notebook(&[("Showcase.md", note.as_bytes())]);
    let req = request(dir.path(), "Showcase.md", Settings::default());
    let built = build(&req, &AtomicUsize::new(0)).unwrap();
    assert_eq!(
        crate::desktop::render::text::pdf_pages(&built.bytes),
        Some(built.pages as u32)
    );
    let parsed = pdf::check(&built.bytes).unwrap();
    let page = parsed.get(parsed.pages[0]).unwrap();
    let content = page.get("Contents").and_then(Obj::as_ref).unwrap();
    let raw = parsed.objects[&content].1.clone().unwrap();
    let ours = parsed.decoded(content).unwrap();
    // Rows of a filter byte (0: none) and 2048 bytes of content.
    let theirs = crate::desktop::render::text::inflate(&raw);
    assert_eq!(theirs.len(), ours.len() / 2048 * 2049);
    let rows: Vec<u8> = theirs
        .chunks(2049)
        .flat_map(|row| {
            assert_eq!(row[0], 0);
            row[1..].to_vec()
        })
        .collect();
    assert_eq!(rows, ours);
}

/// Coordinator: every Mermaid type draws through the mermaid slice's
/// primitives, so a pie chart's and a Gantt chart's labels reach the PDF.
#[test]
fn mermaid_charts_export_through_primitives() {
    let note = "# Charts\n\n```mermaid\npie title Budget\n  \"Survey\" : 40\n  \"Design\" : 35\n  \"Build\" : 25\n```\n\n```mermaid\ngantt\n  dateFormat YYYY-MM-DD\n  section Field\n  Control network :a1, 2026-01-05, 10d\n  Staking :after a1, 5d\n```\n";
    let dir = notebook(&[("Charts.md", note.as_bytes())]);
    let req = request(dir.path(), "Charts.md", Settings::default());
    let built = build(&req, &AtomicUsize::new(0)).unwrap();
    let parsed = pdf::check(&built.bytes).unwrap();
    let text = all_text(&parsed);
    for words in ["Budget", "Survey", "Design", "Control network", "Staking"] {
        assert!(text.contains(words), "{words} missing from {text}");
    }
}

#[path = "desktop_mermaid_fin_pdf_tests.rs"]
mod fin_polish_pdf;
#[path = "desktop_mermaid_structure_pdf_tests.rs"]
mod structure_pdf; // mm-structure // fin-polish
