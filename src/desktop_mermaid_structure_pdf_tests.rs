//! mm-structure slice: C4, architecture, block and packet diagrams reach PDF
//! export through the shared primitives: their labels are in the page text,
//! their shapes in the page drawing, and a mistake shows its line.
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
/// How many paths the drawing paints: rectangles and moved-to outlines.
fn paths(drawing: &str) -> usize {
    drawing
        .split(|c: char| c.is_whitespace())
        .filter(|w| *w == "re" || *w == "m")
        .count()
}
fn export(note: &str) -> (String, String) {
    let dir = notebook(&[("Note.md", note.as_bytes())]);
    let req = request(dir.path(), "Note.md", Settings::default());
    let built = build(&req, &AtomicUsize::new(0)).unwrap();
    let parsed = pdf::check(&built.bytes).unwrap();
    (all_text(&parsed), drawing(&parsed))
}

#[test]
fn structure_diagrams_export_through_primitives() {
    use crate::desktop::mermaid::structure_examples as ex;
    let plain = "# Diagrams\n\nSome words.\n";
    let (_, base) = export(plain);
    for (source, words) in [
        (
            ex::C4_CONTEXT,
            &[
                "Field surveyor",
                "Survey Hub",
                "Software System",
                "Uploads points",
            ][..],
        ),
        (
            ex::C4_DEPLOYMENT,
            &["Cloud region", "Kubernetes cluster", "Nightly snapshot"][..],
        ),
        (
            ex::ARCHITECTURE,
            &["Gateway", "Orders DB", "logos:aws-lambda", "calls"][..],
        ),
        (ex::BLOCK, &["Sensors", "readings", "Time series"][..]),
        (
            ex::C4_TAGS,
            &[
                "Legend",
                "legacy system",
                "asynchronous",
                "Owner: Fleet team",
            ][..],
        ),
        (ex::BLOCK_ROUTES, &["Intake", "audit", "Report"][..]),
        (ex::ARCHITECTURE_STYLED, &["API", "PDF", "Ledger"][..]),
        (
            ex::PACKET_STYLED,
            &["Instruction word", "Opcode", "Offset"][..],
        ),
        (ex::BLOCK_SHAPES, &["Stadium", "Trapezoid top", "Cross"][..]),
        (
            ex::PACKET,
            &[
                "Telemetry record",
                "Version",
                "Checksum",
                "Payload (variable)",
            ][..],
        ),
    ] {
        let note = format!("{plain}\n```mermaid\n{source}```\n");
        let (text, draw) = export(&note);
        for w in words {
            assert!(text.contains(w), "{w} missing from {text}");
        }
        assert!(
            paths(&draw) >= paths(&base) + 10,
            "{}: {} paths against {} without the diagram",
            source.lines().next().unwrap(),
            paths(&draw),
            paths(&base)
        );
    }
    // C4's own colours reach the page: the person's dark blue fill.
    let (_, draw) = export(&format!("```mermaid\n{}```\n", ex::C4_CONTEXT));
    assert!(draw.contains(" rg"), "fills are drawn");
}

#[test]
fn structure_mistakes_export_with_their_line() {
    let note = "# Mistakes\n\n```mermaid\nC4Context\n  Person(a, \"A\")\n  Rel(a, nowhere, \"Uses\")\n```\n\n```mermaid\npacket\n  0-7: \"A\"\n  10-15: \"B\"\n```\n\n```mermaid\nblock-beta\n  a\n  end\n```\n\n```mermaid\narchitecture-beta\n  service a\n  a:R --> L:b\n```\n";
    let (text, _) = export(note);
    for w in [
        "Line 3:",
        "is not an element or boundary",
        "this field starts at bit 10",
        "this `end` closes no block",
        "is not a service declared",
    ] {
        assert!(text.contains(w), "{w} missing from {text}");
    }
    // The source is shown under the reason.
    assert!(text.contains("Rel(a, nowhere"), "{text}");
}
