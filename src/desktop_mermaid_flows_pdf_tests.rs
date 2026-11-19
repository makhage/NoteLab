//! mm-flows slice: use case, swimlane, ZenUML, event modeling and
//! agentflow diagrams reach PDF export through the shared primitives (their
//! labels in the text, their shapes in the drawing), and a diagram with a
//! mistake shows its line.
use super::*;
use crate::desktop::mermaid::flows_examples::FLOWS;

/// A page's content stream, decoded.
fn content(parsed: &pdf::Parsed, page: usize) -> String {
    let Some(p) = parsed.pages.get(page).and_then(|p| parsed.get(*p)) else {
        return String::new();
    };
    p.get("Contents")
        .and_then(Obj::as_ref)
        .and_then(|c| parsed.decoded(c))
        .map(|b| String::from_utf8_lossy(&b).into_owned())
        .unwrap_or_default()
}
/// Path operators drawn (moves, lines, curves, rectangles).
fn paths(stream: &str) -> usize {
    stream
        .split_whitespace()
        .filter(|w| matches!(*w, "m" | "l" | "c" | "re"))
        .count()
}

#[test]
fn mermaid_flows_export_through_primitives() {
    // A note with no diagram, for the drawing it has anyway.
    let plain = notebook(&[("Plain.md", b"# Plain\n\nJust words.\n")]);
    let built = build(
        &request(plain.path(), "Plain.md", Settings::default()),
        &AtomicUsize::new(0),
    )
    .unwrap();
    let parsed = pdf::check(&built.bytes).unwrap();
    let base = paths(&content(&parsed, 0));
    for (name, source, labels) in FLOWS {
        let note = format!("# {name}\n\n```mermaid\n{source}```\n");
        let dir = notebook(&[("Flow.md", note.as_bytes())]);
        let req = request(dir.path(), "Flow.md", Settings::default());
        let built = build(&req, &AtomicUsize::new(0)).unwrap();
        let parsed = pdf::check(&built.bytes).unwrap();
        let text = all_text(&parsed);
        for words in labels.iter().filter(|w| !w.contains('«')) {
            assert!(text.contains(words), "{name}: {words} missing from {text}");
        }
        let drawn: usize = (0..parsed.pages.len())
            .map(|p| paths(&content(&parsed, p)))
            .sum();
        assert!(
            drawn >= base + 40,
            "{name}: {drawn} path operators (a plain page has {base})"
        );
        assert!(
            !text.contains("Diagram type not supported"),
            "{name} is drawn, not shown as source"
        );
    }
}

#[test]
fn mermaid_flows_mistakes_show_their_line_in_pdf() {
    let note = "# Broken\n\n```mermaid\neventmodeling\ntf 01 ui A\ntf 02 widget B\n```\n";
    let dir = notebook(&[("Broken.md", note.as_bytes())]);
    let req = request(dir.path(), "Broken.md", Settings::default());
    let built = build(&req, &AtomicUsize::new(0)).unwrap();
    let parsed = pdf::check(&built.bytes).unwrap();
    let text = all_text(&parsed);
    assert!(text.contains("Line 3:"), "{text}");
    assert!(text.contains("is not an entity type"), "{text}");
    assert!(
        text.contains("tf 02 widget B"),
        "the source is shown: {text}"
    );
}
