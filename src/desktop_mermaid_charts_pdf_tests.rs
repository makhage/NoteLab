//! mm-charts slice: every type this slice draws reaches the PDF export
//! through the shared primitives (its labels in the page text, its marks
//! as painted paths in several colours), and a diagram that cannot be read
//! shows its line and reason on the page.
use super::pdf::Obj;
use super::*;
use std::fs;

use crate::desktop::mermaid::charts_examples::CHARTS;

fn notebook(files: &[(&str, &[u8])]) -> tempfile::TempDir {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let dir = tempfile::tempdir_in(root.join(".test-work")).unwrap();
    for (path, bytes) in files {
        fs::write(dir.path().join(path), bytes).unwrap();
    }
    dir
}

fn request(dir: &Path, note: &str) -> Request {
    let vault = Vault::open(dir).unwrap();
    let snapshot = vault.snapshot().unwrap();
    let n = snapshot
        .notes
        .iter()
        .find(|n| n.path == note)
        .unwrap()
        .clone();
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
        index: Arc::new(images::FileIndex::new(Vec::new(), false)),
        settings: Settings::default(),
        serif: false,
        created: 1_795_000_000,
    }
}

/// The exported note's text and, over its pages, how many paths are
/// painted and in how many fill colours.
fn export(note: &str) -> (String, usize, usize) {
    let dir = notebook(&[("Chart.md", note.as_bytes())]);
    let built = build(&request(dir.path(), "Chart.md"), &AtomicUsize::new(0)).unwrap();
    let parsed = pdf::check(&built.bytes).unwrap();
    let mut text = String::new();
    let (mut paints, mut fills) = (0usize, std::collections::BTreeSet::new());
    for (i, &page) in parsed.pages.iter().enumerate() {
        text.push_str(&parsed.page_text(i));
        text.push('\n');
        let Some(content) = parsed
            .get(page)
            .and_then(|p| p.get("Contents"))
            .and_then(Obj::as_ref)
        else {
            continue;
        };
        let ops =
            String::from_utf8_lossy(&parsed.decoded(content).unwrap_or_default()).into_owned();
        for line in ops.lines() {
            let last = line.split_whitespace().last().unwrap_or("");
            // A path's painting operator ends its line (text runs end in `ET`).
            if matches!(last, "f" | "b" | "B" | "S" | "s") {
                paints += 1;
            }
            if let Some(rg) = line.strip_suffix(" rg") {
                fills.insert(
                    rg.split_whitespace()
                        .rev()
                        .take(3)
                        .collect::<Vec<_>>()
                        .join(" "),
                );
            } else if let Some(i) = line.find(" rg ") {
                let head: Vec<&str> = line[..i].split_whitespace().rev().take(3).collect();
                fills.insert(head.join(" "));
            }
        }
    }
    (text, paints, fills.len())
}

#[test]
fn every_chart_type_reaches_the_pdf_with_its_labels_and_marks() {
    let (_, base_paints, base_fills) = export("# Chart\n\nJust words on the page.\n");
    for (name, source, labels) in CHARTS {
        let note =
            format!("# Chart\n\nAbove the diagram.\n\n```mermaid\n{source}```\n\nBelow it.\n");
        let (text, paints, fills) = export(&note);
        let flat = text.split_whitespace().collect::<Vec<_>>().join(" ");
        for label in labels {
            let want = label.split_whitespace().collect::<Vec<_>>().join(" ");
            assert!(
                flat.contains(&want),
                "{name}: {label:?} missing from the PDF: {flat}"
            );
        }
        assert!(flat.contains("Below it."), "{name}");
        assert!(
            paints >= base_paints + 6,
            "{name}: only {paints} painted paths (a page of words has {base_paints})"
        );
        assert!(
            fills >= base_fills + 3,
            "{name}: {fills} fill colours (a page of words has {base_fills})"
        );
    }
}

#[test]
fn a_chart_that_cannot_be_read_shows_its_line_in_the_pdf() {
    let note = "# Chart\n\n```mermaid\nradar-beta\n  axis a, b\n  curve x{ a: 1, z: 2 }\n```\n\n```mermaid\nwardley-beta\ncomponent A [1.5, 0.2]\n```\n";
    let (text, _, _) = export(note);
    let flat = text.split_whitespace().collect::<Vec<_>>().join(" ");
    assert!(
        flat.contains("Line 3:") && flat.contains("is not an axis"),
        "{flat}"
    );
    assert!(
        flat.contains("Line 2:") && flat.contains("each from 0 to 1"),
        "{flat}"
    );
    // The source is shown under the reason.
    assert!(flat.contains("curve x{ a: 1, z: 2 }"), "{flat}");
}
