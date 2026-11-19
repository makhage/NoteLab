use super::super::read_blocks;
use super::*;

#[test]
fn heading_text_and_unique_generated_anchors_have_explicit_precedence() {
    let blocks = read_blocks("# Title\n\n## Early **results**\n\n## Early results\n\n## Early results-1\n\n## café 🌳\n\n## Literal %20\n\n## !!!\n\n## _Ready_ `now`\n");
    for (fragment, wiki, target) in [
        ("", true, ScrollTarget::Top),
        ("title", false, ScrollTarget::Heading(0)),
        ("early-results", false, ScrollTarget::Heading(1)),
        ("early-results-1", false, ScrollTarget::Heading(2)),
        ("early-results-1-1", false, ScrollTarget::Heading(3)),
        ("Early results-1", true, ScrollTarget::Heading(3)),
        ("CAFÉ 🌳", true, ScrollTarget::Heading(4)),
        ("Literal %20", true, ScrollTarget::Heading(5)),
        ("section", false, ScrollTarget::Heading(6)),
        ("Ready now", true, ScrollTarget::Heading(7)),
        ("ready-now", true, ScrollTarget::Heading(7)),
    ] {
        assert_eq!(
            resolve_anchor(&blocks, fragment, wiki),
            Ok(target),
            "{fragment}"
        );
    }
    assert_eq!(
        resolve_anchor(&blocks, " early   RESULTS ", true),
        Err(AnchorError::Ambiguous)
    );
    assert_eq!(
        resolve_anchor(&blocks, "Literal   ", true),
        Err(AnchorError::Missing)
    );
    assert_eq!(
        resolve_anchor(&blocks, "absent", false),
        Err(AnchorError::Missing)
    );
}

#[test]
fn nested_and_setext_headings_are_targets_but_code_and_deep_fallback_are_not() {
    let blocks = read_blocks(
        "Setext\n======\n\n> ## Quoted\n\n- ### Nested\n\n```md\n# Not a heading\n```\n",
    );
    assert_eq!(
        resolve_anchor(&blocks, "setext", false),
        Ok(ScrollTarget::Heading(0))
    );
    assert_eq!(
        resolve_anchor(&blocks, "Quoted", true),
        Ok(ScrollTarget::Heading(1))
    );
    assert_eq!(
        resolve_anchor(&blocks, "Nested", true),
        Ok(ScrollTarget::Heading(2))
    );
    assert_eq!(
        resolve_anchor(&blocks, "Not a heading", true),
        Err(AnchorError::Missing)
    );
    let deep = read_blocks(&format!("{}# Hidden", "> ".repeat(40)));
    assert_eq!(
        resolve_anchor(&deep, "Hidden", true),
        Err(AnchorError::Unavailable)
    );
    assert_eq!(resolve_anchor(&deep, "", true), Ok(ScrollTarget::Top));
    let many = read_blocks(&"## Repeated\n\n".repeat(MAX_HEADINGS + 1));
    assert_eq!(
        resolve_anchor(&many, "Repeated", true),
        Err(AnchorError::Unavailable)
    );
    let boundary = read_blocks(&"## Repeated\n\n".repeat(MAX_HEADINGS));
    assert_eq!(
        resolve_anchor(&boundary, "repeated-4095", false),
        Ok(ScrollTarget::Heading(4095))
    );
}
