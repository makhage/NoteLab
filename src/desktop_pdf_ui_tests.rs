//! PDF slice: "Export to PDF…" end to end through the real app with the
//! `Shell` harness. A test hook stands in for the save dialog.
use super::super::pdf_export::{self, pdf, pdf::Obj};
use super::*;

fn notebook(files: &[(&str, &[u8])]) -> Shell {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let dir = tempfile::tempdir_in(root.join(".test-work")).unwrap();
    for (path, bytes) in files {
        let path = dir.path().join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, bytes).unwrap();
    }
    Shell::open(dir, Vec2::new(1280.0, 850.0), 1.0)
}
fn has(s: &Shell, name: &str) -> bool {
    s.output
        .platform_output
        .accesskit_update
        .as_ref()
        .is_some_and(|u| u.nodes.iter().any(|(_, n)| n.label() == Some(name)))
}
fn palette(s: &mut Shell, query: &str) {
    s.frame(vec![key(egui::Key::P, true)]);
    s.settle();
    s.frame(vec![egui::Event::Text(query.into())]);
    s.frame(vec![key(egui::Key::Enter, false)]);
    s.settle();
}
/// Frames until the export has finished; its notice.
fn finish(s: &mut Shell) -> String {
    let start = std::time::Instant::now();
    while start.elapsed() < Duration::from_secs(120) {
        std::thread::sleep(Duration::from_millis(20));
        s.frame(vec![]);
        if !pdf_export::running(&s.ctx) {
            break;
        }
    }
    s.settle();
    s.app.notice.clone().unwrap_or_default()
}
fn save_to(path: &Path) {
    pdf_export::TEST_PATH.with(|p| *p.borrow_mut() = Some(path.to_path_buf()));
}

#[test]
fn export_to_pdf_from_the_palette_writes_a_checked_searchable_file() {
    let mut note = String::from("# Long\n\nSee [the guide](https://example.org/guide) and ![[Inset]].\n\n![[photo.jpg]]\n\n![[Inset]]\n\n");
    for i in 0..300 {
        note.push_str(&format!("Line {i} of the long note.\n\n"));
    }
    let jpeg = super::super::pdf_export::tests::tiny_jpeg();
    let mut s = notebook(&[
        ("Long.md", note.as_bytes()),
        ("Inset.md", b"# Inset\n\nEmbedded words.\n"),
        ("photo.jpg", &jpeg),
    ]);
    s.select("Long.md");
    let out =
        tempfile::tempdir_in(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(".test-work")).unwrap();
    let target = out.path().join("Long export");
    save_to(&target);
    palette(&mut s, "Export to PDF");
    assert!(has(&s, "File name as title") && has(&s, "Export…"));
    // Page numbers off for this one, through the dialog.
    s.click("Page numbers");
    s.click("Export…");
    let notice = finish(&mut s);
    assert!(notice.starts_with("Exported “Long” to PDF"), "{notice}");
    // `.pdf` was added to the chosen name.
    let bytes = fs::read(out.path().join("Long export.pdf")).unwrap();
    let parsed = pdf::check(&bytes).unwrap();
    // 300 one-line paragraphs at Letter size: eleven pages, give or take
    // the title and the picture.
    assert!(
        (10..=13).contains(&parsed.pages.len()),
        "{}",
        parsed.pages.len()
    );
    assert!(
        notice.contains(&format!("{} pages", parsed.pages.len())),
        "{notice}"
    );
    let first = parsed.page_text(0);
    assert!(
        first.contains("the guide") && first.contains("Embedded words"),
        "{first}"
    );
    let last = parsed.page_text(parsed.pages.len() - 1);
    assert!(last.contains("Line 299 of the long note."), "{last}");
    assert!(
        !last.contains(" / "),
        "page numbers were turned off: {last}"
    );
    let objects: Vec<&Obj> = parsed.objects.values().map(|(o, _)| o).collect();
    assert!(objects.iter().any(|o| o.get("ToUnicode").is_some()));
    assert!(objects
        .iter()
        .any(|o| o.get("Subtype").and_then(Obj::as_name) == Some("Image")));
    let page = parsed.get(parsed.pages[0]).unwrap();
    let Some(Obj::Array(annots)) = page.get("Annots") else {
        panic!("no link annotation");
    };
    let link = parsed.get(annots[0].as_ref().unwrap()).unwrap();
    assert_eq!(link.get("Subtype").and_then(Obj::as_name), Some("Link"));
    // The choice is remembered for the next export.
    s.app.start_pdf(&s.ctx.clone());
    s.settle();
    assert!(has(&s, "Page numbers"));
    s.click("Cancel");
    assert!(!has(&s, "Export…"));
}

#[test]
fn the_note_menu_exports_into_the_notebook_without_replacing_a_file() {
    let mut s = notebook(&[
        ("Plan.md", b"# Plan\n\nShort plan.\n"),
        ("Plan.pdf", b"old"),
    ]);
    s.select("Plan.md");
    s.app.mode = Mode::Read;
    s.settle();
    let root = s.app.vault.as_ref().unwrap().root().to_path_buf();
    save_to(&root.join("Plan.pdf"));
    s.click("More note actions");
    s.click("Export to PDF…");
    assert!(has(&s, "Include properties"));
    s.click("Export…");
    let notice = finish(&mut s);
    assert!(notice.contains("Plan 2.pdf"), "{notice}");
    assert_eq!(fs::read(root.join("Plan.pdf")).unwrap(), b"old");
    let bytes = fs::read(root.join("Plan 2.pdf")).unwrap();
    let parsed = pdf::check(&bytes).unwrap();
    assert_eq!(parsed.pages.len(), 1);
    assert!(parsed.page_text(0).contains("Short plan."));
    // The palette lists the command next to the HTML export.
    let entries = s.app.current_entries(&s.ctx.clone());
    let html = entries
        .iter()
        .position(|e| e.title == "Export this note for printing or PDF…")
        .unwrap();
    assert_eq!(entries[html + 1].title, "Export to PDF…");
}
