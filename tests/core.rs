use note_lab::{revision, Error, Policy, RetrievalBudget, Vault};
use std::{
    fs,
    path::PathBuf,
    sync::{Arc, Barrier},
};
use tempfile::TempDir;

fn fixture(notes: &[(&str, &str)]) -> (TempDir, Vault) {
    let parent = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(".test-work");
    assert!(parent.parent().unwrap().is_dir());
    if !parent.exists() {
        match fs::create_dir(&parent) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => panic!("{e}"),
        }
    }
    let dir = tempfile::tempdir_in(parent).unwrap();
    for (path, text) in notes {
        let path = dir.path().join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
    let vault = Vault::open(dir.path()).unwrap();
    (dir, vault)
}
fn budget(passages: usize, words: usize, hops: usize) -> RetrievalBudget {
    RetrievalBudget {
        max_passages: passages,
        max_context_words: words,
        max_graph_hops: hops,
    }
}

#[test]
fn exact_utf8_roundtrip_and_prior_content_survive_reopen() {
    let (dir, v) = fixture(&[("Résumé.md", "# Résumé\n\nBefore 🌳\r\n")]);
    let original = v.snapshot().unwrap().notes.remove(0);
    let text = "# Résumé\r\n\r\nAprès 🌊 — café\n";
    let saved = v.save(&original.id, &original.revision, text).unwrap();
    assert_eq!(saved.text, text);
    assert_eq!(saved.id, original.id);
    let reopened = Vault::open(dir.path()).unwrap().snapshot().unwrap();
    assert_eq!(reopened.note(&original.id).unwrap().text, text);
    let history = dir.path().join(format!(
        ".note-lab/history/{}-{}.md",
        original.id, original.revision
    ));
    assert_eq!(fs::read_to_string(history).unwrap(), original.text);
}
#[test]
fn stale_save_and_external_delete_never_replace_disk() {
    let (dir, v) = fixture(&[("A.md", "original")]);
    let n = v.snapshot().unwrap().notes.remove(0);
    fs::write(dir.path().join("A.md"), "external").unwrap();
    assert!(matches!(
        v.save(&n.id, &n.revision, "my unsaved buffer"),
        Err(Error::Conflict { .. })
    ));
    assert_eq!(
        fs::read_to_string(dir.path().join("A.md")).unwrap(),
        "external"
    );
    fs::remove_file(dir.path().join("A.md")).unwrap();
    assert!(v.save(&n.id, &n.revision, "my unsaved buffer").is_err());
    assert!(!dir.path().join("A.md").exists());
}
#[test]
fn cooperating_writers_cannot_both_commit_a_stale_revision() {
    let (_dir, v) = fixture(&[("A.md", "original")]);
    let n = v.snapshot().unwrap().notes.remove(0);
    let barrier = Arc::new(Barrier::new(2));
    let threads: Vec<_> = ["first", "second"]
        .into_iter()
        .map(|text| {
            let v = v.clone();
            let n = n.clone();
            let barrier = barrier.clone();
            std::thread::spawn(move || {
                barrier.wait();
                v.save(&n.id, &n.revision, text)
            })
        })
        .collect();
    let outcomes: Vec<_> = threads.into_iter().map(|t| t.join().unwrap()).collect();
    assert_eq!(outcomes.iter().filter(|r| r.is_ok()).count(), 1);
    assert!(outcomes
        .iter()
        .any(|r| matches!(r, Err(Error::Busy) | Err(Error::Conflict { .. }))));
    assert_ne!(
        v.snapshot().unwrap().note(&n.id).unwrap().revision,
        n.revision
    );
}
#[test]
fn unique_exact_rename_keeps_identity_but_ambiguous_rename_does_not_guess() {
    let (dir, v) = fixture(&[("A.md", "one"), ("B.md", "two"), ("C.md", "two")]);
    let before = v.snapshot().unwrap();
    let a = before.notes.iter().find(|n| n.path == "A.md").unwrap();
    let b = before.notes.iter().find(|n| n.path == "B.md").unwrap();
    fs::rename(dir.path().join("A.md"), dir.path().join("Moved.md")).unwrap();
    fs::rename(dir.path().join("B.md"), dir.path().join("MovedB.md")).unwrap();
    fs::rename(dir.path().join("C.md"), dir.path().join("MovedC.md")).unwrap();
    let after = v.snapshot().unwrap();
    assert_eq!(after.note(&a.id).unwrap().path, "Moved.md");
    assert!(after.note(&b.id).is_err());
    assert_ne!(before.graph_revision, after.graph_revision);
}
#[test]
fn malformed_identity_ledger_is_an_error_not_a_reset() {
    let (dir, v) = fixture(&[("A.md", "original")]);
    v.snapshot().unwrap();
    fs::write(dir.path().join(".note-lab/identities.json"), "{broken}").unwrap();
    assert!(v.snapshot().is_err());
    assert_eq!(
        fs::read_to_string(dir.path().join("A.md")).unwrap(),
        "original"
    );
}
#[test]
fn create_is_exclusive_and_rejects_escape_hidden_paths_and_missing_parents() {
    let (dir, v) = fixture(&[("A.md", "original")]);
    for path in [
        "A.md",
        "a.md",
        "../escape.md",
        "/escape.md",
        ".note-lab/no.md",
        "missing/child.md",
        "A.txt",
    ] {
        assert!(v.create(path, "new").is_err(), "accepted {path}");
    }
    let n = v.create("New.md", "# New\n\nText").unwrap();
    assert_eq!(
        v.snapshot().unwrap().note(&n.id).unwrap().text,
        "# New\n\nText"
    );
    assert_eq!(
        fs::read_to_string(dir.path().join("A.md")).unwrap(),
        "original"
    );
}

#[test]
fn creation_receipt_uses_the_actual_existing_parent_casing() {
    let (dir, v) = fixture(&[("Folder/Source.md", "# Source")]);
    if dir.path().join("folder").is_dir() {
        let created = v
            .create("folder/New.md", "# New")
            .expect("return the actual created note");
        assert_eq!(created.path, "Folder/New.md");
        assert_eq!(
            v.snapshot().unwrap().note(&created.id).unwrap().path,
            created.path
        );
        assert_eq!(
            fs::read_to_string(dir.path().join("Folder/New.md")).unwrap(),
            "# New"
        );
    } else {
        assert!(v.create("folder/New.md", "# New").is_err());
        assert!(!dir.path().join("folder/New.md").exists());
    }
}
#[cfg(unix)]
#[test]
fn symlink_notes_and_metadata_are_not_followed() {
    use std::os::unix::fs::symlink;
    let (dir, v) = fixture(&[("A.md", "original")]);
    symlink("A.md", dir.path().join("Alias.md")).unwrap();
    assert_eq!(v.snapshot().unwrap().notes.len(), 1);
    assert!(v.create("Alias.md", "replace").is_err());
    fs::remove_file(dir.path().join(".note-lab/identities.json")).unwrap();
    symlink("../A.md", dir.path().join(".note-lab/identities.json")).unwrap();
    assert!(v.snapshot().is_err());
    assert_eq!(
        fs::read_to_string(dir.path().join("A.md")).unwrap(),
        "original"
    );
}
#[test]
fn replaced_root_is_not_silently_recreated_or_used() {
    let (dir, v) = fixture(&[("A.md", "original")]);
    let n = v.snapshot().unwrap().notes.remove(0);
    let moved = dir.path().with_extension("disconnected");
    fs::rename(dir.path(), &moved).unwrap();
    assert!(v.save(&n.id, &n.revision, "new").is_err());
    assert!(!dir.path().exists());
    fs::create_dir(dir.path()).unwrap();
    assert!(v.save(&n.id, &n.revision, "new").is_err());
    fs::remove_dir(dir.path()).unwrap();
    fs::rename(moved, dir.path()).unwrap();
}
#[test]
fn recovery_drafts_are_separate_from_canonical_notes() {
    let (_dir, v) = fixture(&[("A.md", "original")]);
    let n = v.snapshot().unwrap().notes.remove(0);
    let path = v
        .save_draft(
            &uuid::Uuid::new_v4().to_string(),
            &n.id,
            &n.revision,
            "unsaved",
        )
        .unwrap();
    let draft: serde_json::Value = serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
    assert_eq!(draft["text"], "unsaved");
    assert_eq!(v.snapshot().unwrap().note(&n.id).unwrap().text, "original");
}
#[test]
fn graph_resolves_local_links_and_marks_ambiguity_without_code_edges() {
    let (_dir,v)=fixture(&[
        ("Root.md","[[Twin]]\n\n[[Missing]]\n\n`[[Hidden]]`\n\n```md\n[[Hidden]]\n```\n\n[Local](folder/Target.md#heading)\n\n[Web](https://example.com)"),
        ("folder/Source.md","[[Target|Alias]] and [parent](../Root.md)"),
        ("folder/Target.md","# Target\n"),("one/Twin.md","# Twin\n"),("two/Twin.md","# Twin\n"),("Hidden.md","# Hidden\n")]);
    let s = v.snapshot().unwrap();
    assert_eq!(s.connections.len(), 5);
    let ambiguous = s
        .connections
        .iter()
        .find(|c| c.target_text == "Twin")
        .unwrap();
    assert_eq!(ambiguous.resolution, "ambiguous");
    assert_eq!(ambiguous.candidates.len(), 2);
    assert!(ambiguous.target_id.is_none());
    assert_eq!(
        s.connections
            .iter()
            .find(|c| c.target_text == "Missing")
            .unwrap()
            .resolution,
        "missing"
    );
    for c in &s.connections {
        let n = s.note(&c.source_id).unwrap();
        assert!(n.text[c.byte_start..c.byte_end].contains(&c.target_text));
        assert!(c.source_block_id.is_some());
        assert_eq!(n.revision, c.source_revision);
    }
    let target = s
        .notes
        .iter()
        .find(|n| n.path == "folder/Target.md")
        .unwrap();
    assert_eq!(s.neighbors(&target.id, true).unwrap().len(), 2);
}

#[test]
fn escaped_wiki_aliases_resolve_without_accepting_literal_path_backslashes() {
    let source = "# Sources\n\n| Source | Finding |\n| --- | --- |\n| [[Target\\|Study]] | supported |\n\n[[Target|Unescaped]]\n\n[[Target\\\\|Literal slash]]\n\n[[Target\\]]\n\n[[Target\\#Literal]]\n\n[Invalid](Target%5C.md)\n";
    let (dir, vault) = fixture(&[("Source.md", source), ("Target.md", "# Target\n")]);
    let s = vault.snapshot().unwrap();
    let target = s.notes.iter().find(|n| n.path == "Target.md").unwrap();
    let edges: Vec<_> = s.connections.iter().collect();
    assert_eq!(edges.len(), 5);
    for edge in &edges[..2] {
        assert_eq!(edge.target_text, "Target");
        assert_eq!(edge.target_id.as_ref(), Some(&target.id));
        assert_eq!(edge.resolution, "resolved");
        let note = s.note(&edge.source_id).unwrap();
        assert!(note.text[edge.byte_start..edge.byte_end].contains("Target"));
    }
    for edge in &edges[2..] {
        assert_eq!(edge.resolution, "invalid");
        assert!(edge.target_id.is_none());
    }
    let fingerprint: Vec<_> = s
        .notes
        .iter()
        .map(|n| (&n.id, &n.path, &n.revision))
        .collect();
    let old = note_lab::revision(&format!(
        "graph-v2:{}",
        serde_json::to_string(&fingerprint).unwrap()
    ));
    assert!(matches!(
        s.verify_revision(Some(&old)),
        Err(note_lab::Error::Conflict { .. })
    ));
    assert_eq!(
        fs::read_to_string(dir.path().join("Source.md")).unwrap(),
        source
    );
}
#[test]
fn bounded_unicode_chunks_have_exact_reconstructable_citations() {
    let long = format!(
        "# Words\n\n{}\n\n{}",
        "é🌳 word ".repeat(500),
        "界".repeat(2000)
    );
    let (_dir, v) = fixture(&[("A.md", &long)]);
    let s = v.snapshot().unwrap();
    let n = &s.notes[0];
    assert!(n.blocks.len() > 5);
    assert_eq!(
        n.blocks.iter().map(|b| b.text.as_str()).collect::<String>(),
        long
    );
    for b in &n.blocks {
        assert_eq!(&long[b.byte_start..b.byte_end], b.text);
        assert!(b.text.len() <= 4003);
    }
}
#[test]
fn passage_identity_survives_unrelated_insertion() {
    let (_dir, v) = fixture(&[("A.md", "# A\n\nA paragraph to cite.\n\nLast paragraph.")]);
    let before = v.snapshot().unwrap();
    let n = &before.notes[0];
    let cited = n
        .blocks
        .iter()
        .find(|b| b.text.contains("A paragraph to cite."))
        .unwrap();
    let id = cited.id.clone();
    v.save(&n.id, &n.revision, &format!("Introduction.\n\n{}", n.text))
        .unwrap();
    let after = v.snapshot().unwrap();
    let b = after.block(&n.id, &id).unwrap();
    assert_eq!(b.text, cited.text);
    assert!(b.text.contains("A paragraph to cite."));
    assert!(b.line_start > cited.line_start);
}

#[test]
fn heading_context_preserves_exact_source_and_markdown_boundaries() {
    let text = "# Notebook\r\n\r\n## Calibration\r\n\r\nCafé 🌳 uses cobalt.\r\n\r\nStorage\r\n-------\r\n\r\nUse the blue cabinet.\r\n## Next\r\n\r\nRun tomorrow.\r\n\r\n# Pending\r\n";
    let code = "```text\n# literal\n\nnot a heading body\n```\n";
    let (_dir, v) = fixture(&[("A.md", text), ("Code.md", code)]);
    let s = v.snapshot().unwrap();
    let n = s.notes.iter().find(|n| n.path == "A.md").unwrap();
    assert_eq!(n.blocks.len(), 4);
    assert!(n.blocks[0]
        .text
        .starts_with("# Notebook\r\n\r\n## Calibration"));
    assert!(n.blocks[0].text.contains("Café 🌳 uses cobalt."));
    assert!(n.blocks[1].text.starts_with("Storage\r\n-------"));
    assert!(n.blocks[1].text.contains("blue cabinet"));
    assert!(n.blocks[2].text.starts_with("## Next"));
    assert_eq!(n.blocks[3].text, "# Pending\r\n");
    assert_eq!(
        n.blocks.iter().map(|b| b.text.as_str()).collect::<String>(),
        text
    );
    for b in &n.blocks {
        assert_eq!(&text[b.byte_start..b.byte_end], b.text);
    }
    let c = s.notes.iter().find(|n| n.path == "Code.md").unwrap();
    assert_eq!(c.blocks[0].text, "```text\n# literal\n\n");
}

#[test]
fn tight_budget_heading_fallback_is_exact_fetchable_and_not_duplicated() {
    let text = format!(
        "# Deadline: Tuesday\n\n{}",
        "Background planning material. ".repeat(80)
    );
    let (_dir, v) = fixture(&[("Deadline.md", &text)]);
    let s = v.snapshot().unwrap();
    for p in [
        Policy::Lexical,
        Policy::GraphFixed,
        Policy::GraphAdaptive,
        Policy::GraphAdaptiveStop,
    ] {
        let tight = s
            .build_context("Deadline Tuesday", p, budget(4, 8, 0))
            .unwrap();
        assert_eq!(tight.evidence.len(), 1);
        let e = &tight.evidence[0];
        assert_eq!(e.granularity, "heading_fragment");
        assert_eq!(e.text, "# Deadline: Tuesday\n");
        assert_eq!(
            s.block(&e.citation.note_id, &e.citation.block_id)
                .unwrap()
                .text,
            e.text
        );
        assert_eq!(&text[e.citation.byte_start..e.citation.byte_end], e.text);
        assert_eq!((e.citation.line_start, e.citation.line_end), (1, 1));
        assert!(tight.state.used_context_words <= 8);
        let roomy = s
            .build_context("Deadline Tuesday", p, budget(10, 1800, 0))
            .unwrap();
        assert!(roomy.evidence.iter().all(|e| e.granularity == "passage"));
        assert_eq!(
            roomy
                .evidence
                .iter()
                .filter(|e| e.text.contains("Deadline: Tuesday"))
                .count(),
            1
        );
    }
}

#[test]
fn fallback_heading_links_do_not_observe_links_in_unread_body() {
    let text = format!(
        "# Marker [[Bridge]]\n\n{}[[Hidden]]",
        "Unrelated filler. ".repeat(100)
    );
    let (_dir, v) = fixture(&[
        ("A.md", &text),
        ("Bridge.md", "visible conclusion"),
        ("Hidden.md", "hidden answer"),
    ]);
    let s = v.snapshot().unwrap();
    let b = s
        .build_context("Marker", Policy::GraphFixed, budget(4, 15, 2))
        .unwrap();
    assert_eq!(b.evidence.len(), 2);
    assert_eq!(b.evidence[0].granularity, "heading_fragment");
    assert_eq!(b.evidence[1].citation.path, "Bridge.md");
    let route = b.evidence[1].via.as_ref().unwrap();
    assert_eq!(
        route.source_block_id.as_ref(),
        Some(&b.evidence[0].citation.block_id)
    );
    assert!(
        route.byte_start >= b.evidence[0].citation.byte_start
            && route.byte_end <= b.evidence[0].citation.byte_end
    );
    assert!(!b.evidence.iter().any(|e| e.citation.path == "Hidden.md"));
}

#[test]
fn changed_passage_schema_rejects_old_graph_cursors() {
    let (_dir, v) = fixture(&[("A.md", "# A\n\nA source paragraph.")]);
    let s = v.snapshot().unwrap();
    let fingerprint: Vec<_> = s
        .notes
        .iter()
        .map(|n| (&n.id, &n.path, &n.revision))
        .collect();
    let old = revision(&format!(
        "graph-v1:{}",
        serde_json::to_string(&fingerprint).unwrap()
    ));
    assert!(s.verify_revision(Some(&old)).is_err());
}

#[test]
fn research_follow_up_does_not_recharge_a_heading_from_observed_content() {
    use note_lab::research::{ResearchBudget, ResearchSession};
    let (_dir, v) = fixture(&[(
        "A.md",
        "# Topic\n\nThis is the complete original evidence for the question.",
    )]);
    let s = v.snapshot().unwrap();
    let (mut session, first) = ResearchSession::start(
        &s,
        "Topic",
        ResearchBudget {
            max_follow_ups: 2,
            max_passages: 4,
            max_context_words: 18,
            max_graph_hops: 1,
        },
    )
    .unwrap();
    assert_eq!(first.step.evidence.len(), 1);
    assert_eq!(first.step.evidence[0].granularity, "passage");
    let next = session.follow_up(&s, "again", 0, "Topic", None).unwrap();
    assert!(next.step.evidence.is_empty());
    assert_eq!(
        next.progress.used_context_words,
        first.progress.used_context_words
    );
}
#[test]
fn observed_links_enable_bounded_navigation_and_all_policies_obey_budgets() {
    let (_dir, v) = fixture(&[
        ("A.md", "needle [[B]]"),
        ("B.md", "bridge [[C]]"),
        ("C.md", "conclusion"),
        ("Distractor.md", "nothing relevant"),
    ]);
    let s = v.snapshot().unwrap();
    let lexical = s
        .build_context("needle", Policy::Lexical, budget(6, 100, 2))
        .unwrap();
    assert_eq!(lexical.evidence.len(), 1);
    let graph = s
        .build_context("needle", Policy::GraphFixed, budget(6, 100, 2))
        .unwrap();
    assert_eq!(graph.evidence.len(), 3);
    assert_eq!(graph.evidence[2].graph_hops, 2);
    for p in [
        Policy::Lexical,
        Policy::GraphFixed,
        Policy::GraphAdaptive,
        Policy::GraphAdaptiveStop,
    ] {
        let b = s
            .build_context("needle bridge", p, budget(2, 10, 1))
            .unwrap();
        assert!(b.evidence.len() <= 2);
        assert!(b.state.used_context_words <= 10);
        let mut observed = std::collections::BTreeSet::new();
        for e in &b.evidence {
            assert_eq!(
                s.note(&e.citation.note_id).unwrap().revision,
                e.citation.revision
            );
            assert_eq!(
                s.block(&e.citation.note_id, &e.citation.block_id)
                    .unwrap()
                    .text,
                e.text
            );
            if let Some(via) = &e.via {
                assert!(observed.contains(&via.source_block_id.clone().unwrap()));
            }
            observed.insert(e.citation.block_id.clone());
            assert!(e.graph_hops <= 1);
        }
        assert_eq!(
            b.state.used_context_words,
            b.evidence
                .iter()
                .map(|e| e.text.split_whitespace().count()
                    + e.citation.title.split_whitespace().count())
                .sum::<usize>()
        );
    }
    assert_eq!(
        s.build_context("needle", Policy::GraphFixed, budget(6, 100, 0))
            .unwrap()
            .evidence
            .len(),
        1
    );
}
#[test]
fn unread_links_cannot_expand_the_graph() {
    let (_dir, v) = fixture(&[
        ("A.md", "needle\n\nAn unrelated paragraph [[B]]."),
        ("B.md", "secret"),
    ]);
    let s = v.snapshot().unwrap();
    let b = s
        .build_context("needle", Policy::GraphFixed, budget(6, 100, 2))
        .unwrap();
    assert_eq!(b.evidence.len(), 1);
    assert!(b.evidence[0].text.starts_with("needle"));
    assert_eq!(b.stop_reason, "no_retrieval_signal");
}
#[test]
fn no_signal_and_insufficient_budget_do_not_claim_sufficiency() {
    let (_dir, v) = fixture(&[("A.md", "needle here and some other words")]);
    let s = v.snapshot().unwrap();
    assert_eq!(
        s.build_context("unknown", Policy::GraphFixed, budget(6, 100, 2))
            .unwrap()
            .stop_reason,
        "no_retrieval_signal"
    );
    let b = s
        .build_context("needle", Policy::GraphFixed, budget(6, 1, 2))
        .unwrap();
    assert_eq!(b.stop_reason, "context_budget");
    assert!(b.evidence.is_empty());
    assert!(b.state.unresolved_query_terms.contains("needle"));
    assert!(s
        .build_context("needle", Policy::GraphFixed, budget(41, 100, 2))
        .is_err());
    assert!(s.search("", 10).is_err());
}
#[test]
fn revision_preconditions_detect_changes_between_navigation_calls() {
    let (_dir, v) = fixture(&[("A.md", "needle")]);
    let before = v.snapshot().unwrap();
    let n = &before.notes[0];
    assert!(before.verify_revision(Some(&before.graph_revision)).is_ok());
    v.save(&n.id, &n.revision, "changed").unwrap();
    let after = v.snapshot().unwrap();
    assert!(matches!(
        after.verify_revision(Some(&before.graph_revision)),
        Err(Error::Conflict { .. })
    ));
    assert_eq!(after.note(&n.id).unwrap().revision, revision("changed"));
}

#[test]
fn title_uses_real_heading_and_bounds_large_heading_metadata() {
    let (_dir, v) = fixture(&[
        ("A.md", "```md\n# Fake title\n```\n\n# Real **heading**\n"),
        ("Long.md", &format!("# {}", "界".repeat(4000))),
    ]);
    let s = v.snapshot().unwrap();
    assert_eq!(
        s.notes.iter().find(|n| n.path == "A.md").unwrap().title,
        "Real heading"
    );
    assert_eq!(
        s.notes
            .iter()
            .find(|n| n.path == "Long.md")
            .unwrap()
            .title
            .chars()
            .count(),
        160
    );
}

#[cfg(unix)]
#[test]
fn read_only_file_remains_unchanged() {
    use std::os::unix::fs::PermissionsExt;
    let (dir, v) = fixture(&[("A.md", "original")]);
    let n = v.snapshot().unwrap().notes.remove(0);
    let path = dir.path().join("A.md");
    fs::set_permissions(&path, fs::Permissions::from_mode(0o444)).unwrap();
    assert!(v.save(&n.id, &n.revision, "new").is_err());
    assert_eq!(fs::read_to_string(&path).unwrap(), "original");
    fs::set_permissions(path, fs::Permissions::from_mode(0o644)).unwrap();
}

#[test]
fn recovery_listing_and_acknowledgement_preserve_changed_drafts() {
    let (_dir, v) = fixture(&[("A.md", "original")]);
    let n = v.snapshot().unwrap().notes.remove(0);
    let session = uuid::Uuid::new_v4().to_string();
    v.save_draft(&session, &n.id, &n.revision, "draft").unwrap();
    let drafts = v.recovery_drafts().unwrap();
    assert_eq!(drafts.len(), 1);
    assert_eq!(drafts[0].text, "draft");
    v.save_draft(&session, &n.id, &n.revision, "newer draft")
        .unwrap();
    assert!(v.remove_draft(&drafts[0].key, &revision("draft")).is_err());
    assert_eq!(v.recovery_drafts().unwrap()[0].text, "newer draft");
    v.remove_draft(&drafts[0].key, &revision("newer draft"))
        .unwrap();
    assert!(v.recovery_drafts().unwrap().is_empty());
    assert_eq!(v.snapshot().unwrap().note(&n.id).unwrap().text, "original");
}

#[test]
fn refresh_reads_content_even_when_size_and_timestamp_match() {
    let (dir, v) = fixture(&[("A.md", "# A\n\norchid")]);
    let first = v.snapshot().unwrap();
    assert!(v.refresh_snapshot(&first).unwrap().is_none());
    let path = dir.path().join("A.md");
    let modified = fs::metadata(&path).unwrap().modified().unwrap();
    fs::write(&path, "# A\n\ncobalt").unwrap();
    fs::File::options()
        .write(true)
        .open(&path)
        .unwrap()
        .set_times(fs::FileTimes::new().set_modified(modified))
        .unwrap();
    assert_eq!(fs::metadata(&path).unwrap().modified().unwrap(), modified);
    let next = v.refresh_snapshot(&first).unwrap().unwrap();
    assert_ne!(first.graph_revision, next.graph_revision);
    assert!(!next.search("cobalt", 3).unwrap().is_empty());
    assert!(next.search("orchid", 3).unwrap().is_empty());
    assert!(!first.search("orchid", 3).unwrap().is_empty());
    assert!(v.refresh_snapshot(&next).unwrap().is_none());
}

#[test]
fn refresh_updates_renames_ambiguity_additions_and_deletions_like_a_full_rebuild() {
    let (dir, v) = fixture(&[("A.md", "orchid [[B]]"), ("B.md", "bridge")]);
    let mut previous = v.snapshot().unwrap();
    let b_id = previous
        .notes
        .iter()
        .find(|n| n.path == "B.md")
        .unwrap()
        .id
        .clone();
    fs::rename(dir.path().join("B.md"), dir.path().join("C.md")).unwrap();
    let renamed = v.refresh_snapshot(&previous).unwrap().unwrap();
    assert_eq!(renamed.note(&b_id).unwrap().path, "C.md");
    assert_eq!(renamed.connections[0].resolution, "missing");
    previous = renamed;
    for (folder, resolution) in [("one", "resolved"), ("two", "ambiguous")] {
        fs::create_dir(dir.path().join(folder)).unwrap();
        fs::write(dir.path().join(folder).join("B.md"), "evidence").unwrap();
        let changed = v.refresh_snapshot(&previous).unwrap().unwrap();
        assert_eq!(changed.connections[0].resolution, resolution);
        let full = v.snapshot().unwrap();
        assert_eq!(changed.graph_revision, full.graph_revision);
        assert_eq!(
            serde_json::to_value(&changed.connections).unwrap(),
            serde_json::to_value(&full.connections).unwrap()
        );
        for policy in [
            Policy::Lexical,
            Policy::GraphFixed,
            Policy::GraphAdaptive,
            Policy::GraphAdaptiveStop,
        ] {
            assert_eq!(
                serde_json::to_value(
                    changed
                        .build_context("orchid", policy, budget(6, 1800, 2))
                        .unwrap()
                )
                .unwrap(),
                serde_json::to_value(
                    full.build_context("orchid", policy, budget(6, 1800, 2))
                        .unwrap()
                )
                .unwrap()
            );
        }
        previous = changed;
    }
    fs::remove_file(dir.path().join("one/B.md")).unwrap();
    let changed = v.refresh_snapshot(&previous).unwrap().unwrap();
    assert_eq!(changed.connections[0].resolution, "resolved");
    assert!(v.refresh_snapshot(&changed).unwrap().is_none());
}

#[test]
fn refresh_validates_metadata_and_identity_before_reusing_an_index() {
    let (dir, v) = fixture(&[("A.md", "orchid")]);
    let first = v.snapshot().unwrap();
    let path = dir.path().join(".note-lab/identities.json");
    let original = fs::read(&path).unwrap();
    fs::write(&path, "{broken}").unwrap();
    assert!(v.refresh_snapshot(&first).is_err());
    fs::write(&path, &original).unwrap();
    assert!(v.refresh_snapshot(&first).unwrap().is_none());
    let mut ledger: serde_json::Value = serde_json::from_slice(&original).unwrap();
    let new_id = uuid::Uuid::new_v4().to_string();
    ledger["notes"][0]["id"] = new_id.clone().into();
    fs::write(&path, serde_json::to_vec(&ledger).unwrap()).unwrap();
    let next = v.refresh_snapshot(&first).unwrap().unwrap();
    assert_ne!(first.graph_revision, next.graph_revision);
    assert!(next.note(&new_id).is_ok());
    assert!(next.note(&first.notes[0].id).is_err());
    fs::write(dir.path().join("A.md"), [0xff, 0xfe]).unwrap();
    assert!(v.refresh_snapshot(&next).is_err());
}

#[test]
fn front_matter_gives_no_title_or_headings_but_keeps_offsets() {
    let text = "---\ntitle: x\ntags: [a]\n---\n# Real title\n\n## Part\n\nBody [[Other]].\n";
    let (_dir, v) = fixture(&[("Note.md", text), ("Other.md", "# Other\n")]);
    let s = v.snapshot().unwrap();
    let note = s.notes.iter().find(|n| n.path == "Note.md").unwrap();
    assert_eq!(note.title, "Real title");
    let outline = note.outline().unwrap();
    let titles: Vec<_> = outline.sections.iter().map(|h| h.title.as_str()).collect();
    assert_eq!(titles, ["Real title", "Part"]);
    let part = outline.sections.iter().find(|h| h.title == "Part").unwrap();
    assert!(text[part.range.byte_start..].starts_with("## Part"));
    // Links still resolve, with spans in the original text.
    let link = s.neighbors(&note.id, false).unwrap()[0].clone();
    assert!(text[link.byte_start..link.byte_end].starts_with("[[Other"));
    // A note with front matter only is titled by its file name.
    let (_dir, v) = fixture(&[("Only props.md", "---\ntags: [a]\n---\n")]);
    assert_eq!(v.snapshot().unwrap().notes[0].title, "Only props");
}
