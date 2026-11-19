use note_lab::{outline::SectionReadOptions, Vault};
use std::{collections::BTreeSet, fs, path::PathBuf};

fn fixture(text: &str) -> (tempfile::TempDir, Vault) {
    let parent = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(".test-work");
    assert!(parent.parent().unwrap().is_dir());
    fs::create_dir_all(&parent).unwrap();
    let dir = tempfile::tempdir_in(parent).unwrap();
    fs::write(dir.path().join("Guide.md"), text).unwrap();
    let vault = Vault::open(dir.path()).unwrap();
    (dir, vault)
}

#[test]
fn hierarchy_and_duplicate_headings_identify_exact_sections() {
    let text = "Preamble.\n\n# Guide\n\nIntroduction.\n\n## Setup\n\nFirst setup.\n\n### Check\n\nFirst check.\n\n## Setup\n\nSecond setup.\n\n### Check\n\nSecond check.\n";
    let (_dir, v) = fixture(text);
    let snapshot = v.snapshot().unwrap();
    let note = &snapshot.notes[0];
    let outline = note.outline().unwrap();
    let sections = &outline.sections;
    assert_eq!(
        sections.iter().map(|s| s.level).collect::<Vec<_>>(),
        vec![1, 2, 3, 2, 3]
    );
    assert_eq!(
        sections
            .iter()
            .map(|s| &s.id)
            .collect::<BTreeSet<_>>()
            .len(),
        5
    );
    assert_eq!(outline.document.child_count, 1);
    assert_eq!(sections[0].child_count, 2);
    assert_eq!(sections[1].parent_id.as_ref(), Some(&sections[0].id));
    assert_eq!(sections[2].parent_id.as_ref(), Some(&sections[1].id));
    assert_eq!(sections[4].parent_id.as_ref(), Some(&sections[3].id));
    let setup = note
        .read_section(&sections[1].id, SectionReadOptions::default())
        .unwrap();
    assert_eq!(
        setup.text,
        "## Setup\n\nFirst setup.\n\n### Check\n\nFirst check.\n\n"
    );
    assert_eq!((setup.range.line_start, setup.range.line_end), (7, 13));
    let own = note
        .read_section(
            &sections[1].id,
            SectionReadOptions {
                include_children: false,
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(own.text, "## Setup\n\nFirst setup.\n\n");
    let preamble = note
        .read_section(
            &outline.document.id,
            SectionReadOptions {
                include_children: false,
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(preamble.text, "Preamble.\n\n");
    for s in sections {
        assert_eq!(
            s.source_words,
            text[s.range.byte_start..s.range.byte_end]
                .split_whitespace()
                .count()
        );
        assert!(s.heading_end <= s.own_byte_end && s.own_byte_end <= s.range.byte_end);
    }
}

#[test]
fn markdown_outline_excludes_code_and_bounds_display_titles() {
    let text=format!("Guide\n=====\n\n## **Café** `🌳`\n\nA source.\n\n```text\n# Not a heading\n```\n\n## {}\n\nLong title body.\n", "界".repeat(300));
    let (_dir, v) = fixture(&text);
    let s = v.snapshot().unwrap();
    let outline = s.notes[0].outline().unwrap();
    assert_eq!(outline.sections.len(), 3);
    assert_eq!(outline.sections[0].level, 1);
    assert_eq!(outline.sections[1].title, "Café 🌳");
    assert_eq!(outline.sections[2].title.chars().count(), 160);
    let page = s.notes[0]
        .read_section(&outline.sections[2].id, SectionReadOptions::default())
        .unwrap();
    assert!(
        page.text.contains(&"界".repeat(300)),
        "Only metadata titles are shortened"
    );
}

#[test]
fn section_pages_reconstruct_unicode_and_crlf_under_both_limits() {
    let text = format!(
        "# Guide\r\n\r\n## Data\r\n\r\n{}{}\r\n\r\n## Other\r\n\r\nUnrelated.\r\n",
        "é🌳 café \r\n".repeat(20),
        "界".repeat(50)
    );
    let (_dir, v) = fixture(&text);
    let s = v.snapshot().unwrap();
    let n = &s.notes[0];
    let outline = n.outline().unwrap();
    let section = outline.sections.iter().find(|s| s.title == "Data").unwrap();
    for (max_words, max_text_bytes) in [(1, 4), (3, 17), (600, 64000)] {
        let mut offset = 0;
        let mut joined = String::new();
        let mut seen = BTreeSet::new();
        loop {
            assert!(seen.insert(offset));
            let page = n
                .read_section(
                    &section.id,
                    SectionReadOptions {
                        offset,
                        max_words,
                        max_text_bytes,
                        ..Default::default()
                    },
                )
                .unwrap();
            assert!(page.source_words <= max_words && page.source_bytes <= max_text_bytes);
            assert_eq!(page.source_bytes, page.text.len());
            assert_eq!(page.source_words, page.text.split_whitespace().count());
            assert_eq!(page.text, &text[page.range.byte_start..page.range.byte_end]);
            assert!(page.range.line_start <= page.range.line_end);
            joined.push_str(&page.text);
            match page.next_offset {
                Some(next) => {
                    assert!(next > offset);
                    offset = next;
                }
                None => break,
            }
        }
        assert_eq!(
            joined,
            &text[section.range.byte_start..section.range.byte_end]
        );
        assert!(!joined.contains("Unrelated"));
    }
}

#[test]
fn flat_and_empty_notes_have_a_readable_document_section() {
    for text in ["", "A plain note.\n\nNo headings."] {
        let (_dir, v) = fixture(text);
        let s = v.snapshot().unwrap();
        let n = &s.notes[0];
        let outline = n.outline().unwrap();
        assert!(outline.sections.is_empty());
        let page = n
            .read_section(
                &outline.document.id,
                SectionReadOptions {
                    include_children: false,
                    ..Default::default()
                },
            )
            .unwrap();
        assert_eq!(page.text, text);
        assert_eq!(page.next_offset, None);
    }
}

#[test]
fn section_reads_reject_invalid_ids_offsets_and_limits() {
    let (_dir, v) = fixture("é🌳 source");
    let s = v.snapshot().unwrap();
    let n = &s.notes[0];
    let id = n.outline().unwrap().document.id;
    for offset in [1, 3, usize::MAX] {
        assert!(n
            .read_section(
                &id,
                SectionReadOptions {
                    offset,
                    ..Default::default()
                }
            )
            .is_err());
    }
    for (max_words, max_text_bytes) in [(0, 100), (6001, 100), (20, 3), (20, 64001)] {
        assert!(n
            .read_section(
                &id,
                SectionReadOptions {
                    max_words,
                    max_text_bytes,
                    ..Default::default()
                }
            )
            .is_err());
    }
    assert!(n
        .read_section("another-note:document-v1", SectionReadOptions::default())
        .is_err());
}

#[test]
fn section_ids_survive_body_edits_but_old_graph_revisions_do_not() {
    let (_dir, v) = fixture("# Guide\n\n## Recovery\n\nOriginal instructions.\n");
    let before = v.snapshot().unwrap();
    let n = &before.notes[0];
    let section = n.outline().unwrap().sections[1].id.clone();
    v.save(
        &n.id,
        &n.revision,
        "A new preamble.\n\n# Guide\n\n## Recovery\n\nUpdated instructions.\n",
    )
    .unwrap();
    let after = v.snapshot().unwrap();
    assert!(after.verify_revision(Some(&before.graph_revision)).is_err());
    let current = after.note(&n.id).unwrap();
    let page = current
        .read_section(&section, SectionReadOptions::default())
        .unwrap();
    assert!(page.text.contains("Updated instructions."));
    assert_eq!(current.id, n.id);
}

#[test]
fn excessive_headings_fail_explicitly_instead_of_returning_a_partial_outline() {
    let (_dir, v) = fixture(&"# Heading\n".repeat(4097));
    let s = v.snapshot().unwrap();
    let error = s.notes[0].outline().unwrap_err().to_string();
    assert!(error.contains("4096") && error.contains("paginated fetch"));
}
