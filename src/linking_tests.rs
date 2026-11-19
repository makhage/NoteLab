use super::*;
use crate::{Note, Vault};
use std::{fs, path::PathBuf};

fn note(id: &str, path: &str, text: &str) -> Note {
    Note::new(id.into(), path.into(), text.into())
}
fn cursor(text: &str, needle: &str) -> usize {
    text[..text.find(needle).unwrap()].chars().count()
}

#[test]
fn pending_queries_keep_unicode_byte_ranges_and_replace_complete_closed_targets() {
    let text = "Café 🌳 [[Rea]] after";
    let p = pending_link(text, cursor(text, "]]")).unwrap();
    assert_eq!(&text[p.bytes.clone()], "[[Rea]]");
    assert_eq!(p.query, "Rea");
    let text = "Before [[Reading]] after";
    let p = pending_link(text, cursor(text, "ding")).unwrap();
    assert_eq!(&text[p.bytes], "[[Reading]]");
    assert_eq!(p.query, "Rea");
    assert_eq!(pending_link("[[", 2).unwrap().bytes, 0..2);
    assert!(pending_link("[[A", 999).is_none());
    assert_eq!(pending_link("| [[Café", 8).unwrap().query, "Café");
}

#[test]
fn context_detection_excludes_code_escapes_embeds_links_and_existing_aliases() {
    for text in [
        "`[[Rea§`",
        "``[[Rea§``",
        "```md\n[[Rea§\n```",
        "~~~\n[[Rea§\n~~~",
        "    [[Rea§",
        "> ```\n> [[Rea§\n> ```",
        "\\[[Rea§",
        "![[Rea§",
        "[label [[Rea§]]](Target.md)",
        "[label](folder/[[Rea§.md)",
        "<!-- [[Rea§ -->",
        "<div>\n[[Rea§\n</div>",
        // `#heading` and `|display text` are completion syntax now; a second
        // pipe, an escaped pipe and stray brackets still are not.
        "[[Rea|alias|more§",
        "[[Rea§|alias|more]]",
        "[[Rea\\|alias§",
        "[[Rea#Heading]x§",
        "[[Rea\ntext§",
        "[[Rea]]§",
        "[[one]§",
    ] {
        let at = cursor(text, "§");
        let text = text.replace('§', "");
        assert!(
            pending_link(&text, at).is_none(),
            "unexpected completion: {text:?}"
        );
    }
    let text = "\\\\[[Rea";
    assert!(pending_link(text, text.chars().count()).is_some());
    let huge = format!("[[{}", "a".repeat(257));
    assert!(pending_link(&huge, huge.chars().count()).is_none());
    assert!(pending_link("## [[Rea", 8).is_some());
}

#[test]
fn generated_markdown_resolves_nested_duplicate_titles_and_encoded_paths_exactly() {
    let targets = [
        "Target.md",
        "nested/Target.md",
        "Café 🌳 %20 (draft) [v2] & more.md",
        "folder/a|b.md",
        "folder/A~B!.md",
    ];
    for source in ["Source.md", "folder/Source.md", "deep/folder/Source.md"] {
        for target in targets {
            let snapshot = Snapshot::new(vec![
                note("source", source, "# Source"),
                note("target", target, "# Shared [label] `code` & café"),
                note(
                    "other",
                    "another/Unrelated.md",
                    "# Shared [label] `code` & café",
                ),
            ]);
            let link = markdown_link(&snapshot, "source", "target").unwrap();
            let rendered = Snapshot::new(vec![
                note(
                    "source",
                    source,
                    &format!("# Source\n\nBefore {link} after."),
                ),
                note("target", target, "# Target"),
                note("other", "another/Unrelated.md", "# Shared"),
            ]);
            let links = rendered.neighbors("source", false).unwrap();
            assert_eq!(links.len(), 1, "{source} → {target}: {link}");
            assert_eq!(
                links[0].target_id.as_deref(),
                Some("target"),
                "{link}: {}",
                links[0].resolution
            );
            assert_eq!(links[0].resolution, "resolved");
            let label: String = Parser::new(&link)
                .filter_map(|e| {
                    if let Event::Text(t) = e {
                        Some(t.into_string())
                    } else {
                        None
                    }
                })
                .collect();
            assert_eq!(label, snapshot.note("target").unwrap().title);
        }
    }
    // A hash in a shared folder need not appear in the relative destination.
    // Do not reject links which the current graph can represent exactly.
    let a = note("a", "scope#one/A.md", "source");
    let b = note("b", "scope#one/B.md", "# Target");
    let snapshot = Snapshot::new(vec![a.clone(), b.clone()]);
    let link = markdown_link(&snapshot, "a", "b").unwrap();
    let snapshot = Snapshot::new(vec![note("a", &a.path, &link), b]);
    assert_eq!(snapshot.connections[0].target_id.as_deref(), Some("b"));
}

#[test]
fn ambiguous_or_unrepresentable_paths_and_missing_identities_fail_without_guessing() {
    for target in ["folder/A#Heading.md", "A:B.md", "A\\B.md", ".hidden/A.md"] {
        let snapshot = Snapshot::new(vec![
            note("a", "Source.md", "source"),
            note("b", target, "target"),
        ]);
        assert!(markdown_link(&snapshot, "a", "b").is_err(), "{target}");
    }
    let snapshot = Snapshot::new(vec![
        note("a", "Source.md", "source"),
        note("b", "Folder/A.md", "# Same"),
        note("c", "folder/a.md", "# Same"),
    ]);
    assert!(markdown_link(&snapshot, "a", "b").is_err());
    assert!(markdown_link(&snapshot, "missing", "b").is_err());
    assert!(markdown_link(&snapshot, "a", "missing").is_err());
    assert!(markdown_link(&snapshot, "a", "a").is_ok());
}

#[test]
fn ordinary_save_and_reopen_keep_authored_links_and_leave_destinations_unchanged() {
    let parent = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(".test-work");
    let dir = tempfile::tempdir_in(parent).unwrap();
    fs::create_dir(dir.path().join("Work")).unwrap();
    fs::write(dir.path().join("Work/Source.md"), "# Source\n\nCafé 🌳 ").unwrap();
    fs::write(
        dir.path().join("Reading %20.md"),
        "# Reading\n\nOriginal source.",
    )
    .unwrap();
    let vault = Vault::open(dir.path()).unwrap();
    let snapshot = vault.snapshot().unwrap();
    let source = snapshot
        .notes
        .iter()
        .find(|n| n.path == "Work/Source.md")
        .unwrap();
    let target = snapshot
        .notes
        .iter()
        .find(|n| n.path == "Reading %20.md")
        .unwrap();
    let link = markdown_link(&snapshot, &source.id, &target.id).unwrap();
    let expected = format!("{}{link} preserved.", source.text);
    vault.save(&source.id, &source.revision, &expected).unwrap();
    let reopened = Vault::open(dir.path()).unwrap().snapshot().unwrap();
    assert_eq!(reopened.note(&source.id).unwrap().text, expected);
    assert_eq!(
        reopened.neighbors(&source.id, false).unwrap()[0]
            .target_id
            .as_ref(),
        Some(&target.id)
    );
    assert_eq!(reopened.note(&target.id).unwrap().text, target.text);
}

#[test]
fn heading_and_display_text_parts_parse_with_only_the_caret_part_cut() {
    let text = "Café 🌳 [[Reading#Été 2|see “it”";
    let p = pending_link(text, text.chars().count()).unwrap();
    assert_eq!(&text[p.bytes.clone()], "[[Reading#Été 2|see “it”");
    assert_eq!(p.query, "Reading");
    assert_eq!(&text[p.target.clone()], "Reading");
    assert_eq!(p.fragment.as_deref(), Some("Été 2"));
    assert_eq!(&text[p.fragment_bytes.clone().unwrap()], "Été 2");
    assert_eq!(p.label.as_deref(), Some("see “it”"));

    let p = pending_link("[[#Plan", 7).unwrap();
    assert_eq!(
        (p.query.as_str(), p.fragment.as_deref()),
        ("", Some("Plan"))
    );
    assert_eq!(p.label, None);
    let p = pending_link("[[Rea|Section #2", 16).unwrap();
    assert_eq!(p.fragment, None, "a # after | is display text");
    assert_eq!(p.label.as_deref(), Some("Section #2"));

    // Closed targets: the part holding the caret is cut there; the others
    // stay complete, so no existing fragment or label can be dropped.
    let text = "x [[Reading#Intro|see]] y";
    for (needle, query, fragment) in [
        ("ding#", "Rea", "Intro"),
        ("tro|", "Reading", "In"),
        ("Intro|", "Reading", ""),
    ] {
        let p = pending_link(text, cursor(text, needle)).unwrap();
        assert_eq!(&text[p.bytes.clone()], "[[Reading#Intro|see]]");
        assert_eq!(p.query, query, "{needle}");
        assert_eq!(p.fragment.as_deref(), Some(fragment), "{needle}");
        assert_eq!(p.label.as_deref(), Some("see"), "{needle}");
        assert_eq!(&text[p.fragment_bytes.clone().unwrap()], "Intro");
    }
    let p = pending_link(text, cursor(text, "ee]]")).unwrap();
    assert_eq!(
        (p.query.as_str(), p.fragment.as_deref(), p.label.as_deref()),
        ("Reading", Some("Intro"), Some("s"))
    );
}

#[test]
fn typed_note_parts_name_the_same_notes_as_the_graph() {
    let notes = [
        ("source", "work/Source.md", "# Source"),
        ("one", "one/Reading.md", "# Reading"),
        ("two", "two/Reading.md", "# Reading"),
        ("local", "work/Local.md", "# Local"),
        ("rootlocal", "Local.md", "# Local root"),
        ("spaced", "Percent name.md", "# Percent name"),
        ("literal", "Percent%20name.md", "# Percent literal"),
        ("titled", "misc/file-name.md", "# Friendly Title"),
    ];
    let targets = [
        "Reading",
        "one/Reading",
        "../two/Reading",
        "one/Reading.md",
        "Local",
        "work/Local",
        "../Local",
        "Percent%20name",
        "Percent%2520name",
        "Percent name",
        "friendly title",
        "file-name",
        "Missing",
        "../../outside",
        "a:b",
        "Bad%ZZ",
    ];
    let body: String = targets.iter().map(|t| format!("[[{t}]]\n\n")).collect();
    let mut all: Vec<_> = notes.iter().map(|(i, p, t)| note(i, p, t)).collect();
    all[0] = note("source", "work/Source.md", &format!("# Source\n\n{body}"));
    let graph = Snapshot::new(all);
    let links = graph.neighbors("source", false).unwrap();
    for target in targets {
        let ours = wiki_candidates(&graph, "source", target);
        match links
            .iter()
            .find(|c| c.target_text == crate::graph::decode_destination(target).unwrap_or_default())
        {
            Some(link) if link.resolution == "invalid" => {
                assert!(ours.is_err(), "{target}: graph says invalid");
            }
            Some(link) => {
                let mut ids: Vec<_> = ours.unwrap().into_iter().map(|n| n.id.clone()).collect();
                let mut graph_ids = link.candidates.clone();
                ids.sort();
                graph_ids.sort();
                assert_eq!(ids, graph_ids, "{target}: {}", link.resolution);
            }
            // The graph does not index undecodable destinations at all.
            None => assert!(ours.is_err(), "{target}"),
        }
    }
    let here: Vec<_> = wiki_candidates(&graph, "source", "")
        .unwrap()
        .into_iter()
        .map(|n| n.id.clone())
        .collect();
    assert_eq!(here, ["source"]);
}

#[test]
fn heading_links_and_display_text_escape_structure_and_bound_their_size() {
    let snapshot = Snapshot::new(vec![
        note("source", "work/Source.md", "# Source"),
        note("target", "two/Reading.md", "# Reading"),
    ]);
    let spec = |anchor, label| LinkSpec {
        target_id: "target",
        anchor,
        label,
    };
    assert_eq!(
        markdown_link_to(&snapshot, "source", &spec(Some("método--data"), None)).unwrap(),
        "[Reading](../two/Reading.md#m%C3%A9todo--data)"
    );
    assert_eq!(
        markdown_link_to(&snapshot, "source", &spec(None, Some("  "))).unwrap(),
        "[Reading](../two/Reading.md)",
        "blank display text falls back to the title"
    );
    let here = LinkSpec {
        target_id: "source",
        anchor: Some("plan-1"),
        label: Some("Plan"),
    };
    assert_eq!(
        markdown_link_to(&snapshot, "source", &here).unwrap(),
        "[Plan](#plan-1)"
    );
    let tricky = "a [b](c) *d* `e` <f> #g |h \\i ![j] **k**";
    let link = markdown_link_to(&snapshot, "source", &spec(None, Some(tricky))).unwrap();
    let mut links = 0;
    let mut text = String::new();
    for event in Parser::new(&link) {
        match event {
            Event::Start(Tag::Link { .. }) => links += 1,
            Event::Text(t) => text.push_str(&t),
            Event::Start(_) if links == 1 => {}
            _ => {}
        }
    }
    assert_eq!((links, text.as_str()), (1, tricky));
    assert!(markdown_link_to(&snapshot, "source", &spec(Some(""), None)).is_err());
    let long = "x".repeat(5000);
    assert!(markdown_link_to(&snapshot, "source", &spec(Some(&long), None)).is_err());
    assert!(markdown_link_to(&snapshot, "source", &spec(None, Some(&"y".repeat(1025)))).is_err());
}

#[test]
fn choosing_a_note_types_a_target_that_names_only_that_note() {
    let snapshot = Snapshot::new(vec![
        note("source", "work/Source.md", "# Source"),
        note("one", "one/Reading.md", "# Reading"),
        note("two", "two/Reading.md", "# Reading"),
        note("pct", "special/Café %20.md", "# Café"),
        note("near", "work/Reading.md", "# Reading"),
    ]);
    for (id, typed) in [
        ("source", ""),
        ("one", "../one/Reading"),
        ("two", "../two/Reading"),
        ("near", "Reading"),
        ("pct", "../special/Café %2520"),
    ] {
        assert_eq!(wiki_target_text(&snapshot, "source", id).unwrap(), typed);
        let named: Vec<_> = wiki_candidates(&snapshot, "source", typed)
            .unwrap()
            .into_iter()
            .map(|n| n.id.as_str())
            .collect();
        assert_eq!(named, [id], "{typed}");
    }
}
