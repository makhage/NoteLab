//! fin-polish: diagrams in PDF keep turned labels turned (through the text
//! matrix) and translucent marks see-through (an ExtGState with `/ca` and
//! `/CA`), so overlaps keep their alpha.
use super::*;

/// Every page's drawing operators, decoded.
fn drawing(parsed: &pdf::Parsed) -> String {
    let mut out = String::new();
    for &page in &parsed.pages {
        let Some(content) = parsed
            .get(page)
            .and_then(|p| p.get("Contents"))
            .and_then(Obj::as_ref)
        else {
            continue;
        };
        if let Some(bytes) = parsed.decoded(content) {
            out.push_str(&String::from_utf8_lossy(&bytes));
            out.push('\n');
        }
    }
    out
}

#[test]
fn turned_labels_and_translucent_marks_reach_the_pdf() {
    let note = "# Diagrams\n\n```mermaid\ngitGraph\n  commit id: \"first commit\"\n  commit id: \"second one\"\n```\n\n```mermaid\nsankey-beta\nSolar,Grid,40\nWind,Grid,30\nGrid,Homes,70\n```\n";
    let dir = notebook(&[("Diagrams.md", note.as_bytes())]);
    let req = request(dir.path(), "Diagrams.md", Settings::default());
    let built = build(&req, &AtomicUsize::new(0)).unwrap();
    let parsed = pdf::check(&built.bytes).unwrap();
    let ops = drawing(&parsed);
    // A turned text matrix: not `1 0 0 1` (nor the slanted `1 0 0.2 1`).
    let turned = ops.lines().chain(ops.split(" ET")).any(|l| {
        l.contains(" Tm") && {
            let before: Vec<&str> = l
                .split(" Tm")
                .next()
                .unwrap_or("")
                .split_whitespace()
                .collect();
            before.len() >= 6 && before[before.len() - 6] != "1"
        }
    });
    assert!(
        turned,
        "no turned text matrix in\n{}",
        &ops[..ops.len().min(3000)]
    );
    // Sankey ribbons: an opacity state is set and named in the resources.
    assert!(
        ops.contains(" gs") && ops.contains("/GA"),
        "no opacity state"
    );
    let raw = String::from_utf8_lossy(&built.bytes);
    assert!(
        raw.contains("/ExtGState") && raw.contains("/ca 0."),
        "no ExtGState"
    );
    let text = (0..parsed.pages.len())
        .map(|p| parsed.page_text(p))
        .collect::<String>();
    assert!(
        text.contains("first commit") && text.contains("Solar"),
        "{text}"
    );
}

// fin2: a diagram's `fontFamily` face is embedded (subset) when its licence
// allows; a restricted one is not, and the export says why; a per-kind
// family (`actorFontFamily`) sets just those labels.
#[test]
fn diagram_font_families_are_embedded_when_their_licence_allows() {
    use super::super::mermaid::typefaces;
    if std::env::var_os("NOTE_LAB_BUILTIN_FONTS").is_some()
        || typefaces::pick("Chalkduster").is_none()
    {
        return;
    }
    let export = |note: &str| {
        let dir = notebook(&[("Font.md", note.as_bytes())]);
        let req = request(dir.path(), "Font.md", Settings::default());
        build(&req, &AtomicUsize::new(0)).unwrap()
    };
    let chalk = export("# F\n\n```mermaid\n%%{init: {'fontFamily': 'Chalkduster'}}%%\nflowchart LR\n  A[Chalk label] --> B[Second]\n```\n");
    // For review: the page, when shots are being taken.
    if let Some(out) = std::env::var_os("NOTE_LAB_SHOTS") {
        let _ = fs::write(
            std::path::Path::new(&out).join("fin2-font-family.pdf"),
            &chalk.bytes,
        );
    }
    assert!(
        chalk.fonts.iter().any(|f| f.contains("Chalkduster")),
        "{:?}",
        chalk.fonts
    );
    let raw = String::from_utf8_lossy(&chalk.bytes);
    assert!(raw.contains("Chalkduster") && raw.contains("/FontFile2"));
    let parsed = pdf::check(&chalk.bytes).unwrap();
    let text = (0..parsed.pages.len())
        .map(|i| parsed.page_text(i))
        .collect::<String>();
    assert!(text.contains("Chalk label"), "{text}");
    // Restricted (`fsType` 2): the PDF's own faces, and the reason.
    if typefaces::pick("Ayuthaya").is_some() {
        let thai = export("# F\n\n```mermaid\n%%{init: {'fontFamily': 'Ayuthaya'}}%%\nflowchart LR\n  A[Kept label] --> B\n```\n");
        assert!(
            !thai.fonts.iter().any(|f| f.contains("Ayuthaya")),
            "{:?}",
            thai.fonts
        );
        assert!(
            thai.skipped
                .iter()
                .any(|s| s.contains("Ayuthaya") && s.contains("licence")),
            "{:?}",
            thai.skipped
        );
        let parsed = pdf::check(&thai.bytes).unwrap();
        assert!((0..parsed.pages.len()).any(|i| parsed.page_text(i).contains("Kept label")));
    }
    // Only the actors in the face named for them.
    let seq = export("# F\n\n```mermaid\n%%{init: {'sequence': {'actorFontFamily': 'Chalkduster'}}}%%\nsequenceDiagram\n  Alice->>Bob: Hello there\n```\n");
    assert!(
        seq.fonts.iter().any(|f| f.contains("Chalkduster")),
        "{:?}",
        seq.fonts
    );
    assert!(seq.fonts.len() >= 2, "{:?}", seq.fonts);
    if let Some(out) = std::env::var_os("NOTE_LAB_SHOTS") {
        let _ = fs::write(
            std::path::Path::new(&out).join("fin2-actor-family.pdf"),
            &seq.bytes,
        );
    }
}
