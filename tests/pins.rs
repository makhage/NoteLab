use note_lab::{
    pins::{PinnedNotes, MAX_PINS},
    Error, Vault,
};
use std::{fs, path::PathBuf};

fn fixture() -> tempfile::TempDir {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(".test-work");
    assert!(root.is_dir());
    tempfile::tempdir_in(root).unwrap()
}
fn pins(ids: &[String]) -> PinnedNotes {
    PinnedNotes { ids: ids.to_vec() }
}

#[test]
fn ordered_pins_survive_reopen_and_renames_without_changing_sources_or_graph() {
    let dir = fixture();
    fs::write(dir.path().join("A.md"), "# A\n\n[[B]]").unwrap();
    fs::write(dir.path().join("B.md"), "# B\n\nCafé 🌳").unwrap();
    let vault = Vault::open(dir.path()).unwrap();
    let before = vault.snapshot().unwrap();
    let ids: Vec<_> = before.notes.iter().map(|n| n.id.clone()).collect();
    let ledger = fs::read(dir.path().join(".note-lab/identities.json")).unwrap();
    let empty = vault.pinned_notes().unwrap();
    assert!(empty.revision.is_none());
    assert!(!dir.path().join(".note-lab/pinned-notes.json").exists());
    let saved = vault
        .save_pinned_notes(None, &pins(&[ids[1].clone(), ids[0].clone()]))
        .unwrap();
    let reopened = Vault::open(dir.path()).unwrap();
    assert_eq!(reopened.pinned_notes().unwrap().settings, saved.settings);
    assert_eq!(
        reopened.snapshot().unwrap().graph_revision,
        before.graph_revision
    );
    assert_eq!(
        fs::read(dir.path().join(".note-lab/identities.json")).unwrap(),
        ledger
    );
    for note in &before.notes {
        assert_eq!(
            fs::read_to_string(dir.path().join(&note.path)).unwrap(),
            note.text
        );
    }
    fs::rename(dir.path().join("B.md"), dir.path().join("Renamed.md")).unwrap();
    let renamed = reopened.snapshot().unwrap();
    let page = saved.page(&renamed, 0, 20, None, None).unwrap();
    assert_eq!(page.pins[0].note.as_ref().unwrap().path, "Renamed.md");
    assert_eq!(page.pins[0].note_id, ids[1]);
    fs::remove_file(dir.path().join("A.md")).unwrap();
    let missing = reopened.snapshot().unwrap();
    let page = reopened
        .pinned_notes()
        .unwrap()
        .page(&missing, 0, 20, None, None)
        .unwrap();
    assert!(page.pins[1].missing && page.pins[1].note.is_none());
    assert_eq!(page.pins[1].note_id, ids[0]);
    assert_eq!(reopened.pinned_notes().unwrap().settings, saved.settings);
}

#[test]
fn concurrent_writers_cannot_replace_a_newer_order() {
    let dir = fixture();
    let one = Vault::open(dir.path()).unwrap();
    let two = Vault::open(dir.path()).unwrap();
    let a = uuid::Uuid::new_v4().to_string();
    let b = uuid::Uuid::new_v4().to_string();
    let first = one
        .save_pinned_notes(None, &pins(&[a.clone(), b.clone()]))
        .unwrap();
    assert!(two
        .save_pinned_notes(None, &PinnedNotes::default())
        .is_err());
    let latest = two
        .save_pinned_notes(first.revision.as_deref(), &pins(&[b, a]))
        .unwrap();
    assert!(one
        .save_pinned_notes(first.revision.as_deref(), &PinnedNotes::default())
        .is_err());
    assert_eq!(one.pinned_notes().unwrap().settings, latest.settings);
}

#[test]
fn corrupt_future_duplicate_noncanonical_and_oversized_pins_are_preserved() {
    let dir = fixture();
    let vault = Vault::open(dir.path()).unwrap();
    let path = dir.path().join(".note-lab/pinned-notes.json");
    let id = "abcdef01-2345-4678-9012-abcdef012345";
    let doc =
        |ids: serde_json::Value| serde_json::json!({"version":1,"pins":{"ids":ids}}).to_string();
    for bytes in [
        b"not json".to_vec(),
        vec![0xff],
        br#"{"version":99,"pins":{"ids":[]}}"#.to_vec(),
        br#"{"version":1,"pins":{"ids":[],"future":true}}"#.to_vec(),
        doc(serde_json::json!([id, id])).into_bytes(),
        doc(serde_json::json!([id.to_uppercase()])).into_bytes(),
        doc(serde_json::json!(["not-an-id"])).into_bytes(),
        vec![b' '; 16385],
    ] {
        fs::write(&path, &bytes).unwrap();
        assert!(vault.pinned_notes().is_err());
        assert!(vault
            .save_pinned_notes(None, &PinnedNotes::default())
            .is_err());
        assert_eq!(fs::read(&path).unwrap(), bytes);
    }
    fs::remove_file(&path).unwrap();
    let ids: Vec<_> = (0..MAX_PINS)
        .map(|_| uuid::Uuid::new_v4().to_string())
        .collect();
    let saved = vault.save_pinned_notes(None, &pins(&ids)).unwrap();
    assert!(fs::metadata(&path).unwrap().len() <= 16384);
    let mut too_many = ids;
    too_many.push(uuid::Uuid::new_v4().to_string());
    assert!(vault
        .save_pinned_notes(saved.revision.as_deref(), &pins(&too_many))
        .is_err());
    assert_eq!(vault.pinned_notes().unwrap().settings, saved.settings);
}

#[test]
fn pages_require_both_revisions_and_keep_missing_slots_and_positions() {
    let dir = fixture();
    let vault = Vault::open(dir.path()).unwrap();
    fs::write(dir.path().join("A.md"), "# A\n").unwrap();
    let snapshot = vault.snapshot().unwrap();
    let id = snapshot.notes[0].id.clone();
    let missing = uuid::Uuid::new_v4().to_string();
    let absent = vault.pinned_notes().unwrap().cursor_revision();
    let saved = vault
        .save_pinned_notes(None, &pins(&[missing.clone(), id]))
        .unwrap();
    let first = saved.page(&snapshot, 0, 1, None, None).unwrap();
    assert_eq!(first.next_offset, Some(1));
    assert_eq!(first.total, 2);
    assert!(first.pins[0].missing);
    assert_eq!(first.pins[0].position, 0);
    let second = saved
        .page(
            &snapshot,
            1,
            1,
            Some(&first.graph_revision),
            Some(&first.pins_revision),
        )
        .unwrap();
    assert_eq!(second.pins[0].position, 1);
    assert!(!second.pins[0].missing);
    assert_eq!(second.next_offset, None);
    for (offset, limit, graph, pins) in [
        (1, 1, None, Some(first.pins_revision.as_str())),
        (1, 1, Some(first.graph_revision.as_str()), None),
        (0, 0, None, None),
        (0, 101, None, None),
    ] {
        assert!(matches!(
            saved.page(&snapshot, offset, limit, graph, pins),
            Err(Error::Invalid(_))
        ));
    }
    assert!(matches!(
        saved.page(&snapshot, 0, 1, None, Some(&absent)),
        Err(Error::Conflict { .. })
    ));
    let changed = vault
        .save_pinned_notes(saved.revision.as_deref(), &pins(&[missing]))
        .unwrap();
    assert!(matches!(
        changed.page(
            &snapshot,
            1,
            1,
            Some(&first.graph_revision),
            Some(&first.pins_revision)
        ),
        Err(Error::Conflict { .. })
    ));
    fs::write(dir.path().join("A.md"), "# Changed\n").unwrap();
    let current = vault.snapshot().unwrap();
    assert!(matches!(
        saved.page(
            &current,
            1,
            1,
            Some(&first.graph_revision),
            Some(&first.pins_revision)
        ),
        Err(Error::Conflict { .. })
    ));
    assert!(saved
        .page(
            &snapshot,
            usize::MAX,
            100,
            Some(&first.graph_revision),
            Some(&first.pins_revision)
        )
        .unwrap()
        .pins
        .is_empty());
}

#[cfg(unix)]
#[test]
fn symlinks_missing_or_replaced_roots_and_lock_contention_do_not_receive_pins() {
    use fs2::FileExt;
    use std::os::unix::fs::symlink;
    let dir = fixture();
    let root = dir.path().join("Notebook");
    fs::create_dir(&root).unwrap();
    let vault = Vault::open(&root).unwrap();
    let target = dir.path().join("external.json");
    fs::write(&target, "Keep this").unwrap();
    let path = root.join(".note-lab/pinned-notes.json");
    symlink(&target, &path).unwrap();
    assert!(vault.pinned_notes().is_err());
    assert!(vault
        .save_pinned_notes(None, &PinnedNotes::default())
        .is_err());
    assert_eq!(fs::read_to_string(&target).unwrap(), "Keep this");
    fs::remove_file(&path).unwrap();
    let lock = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(root.join(".note-lab/lock"))
        .unwrap();
    lock.lock_exclusive().unwrap();
    assert!(matches!(
        vault.save_pinned_notes(None, &PinnedNotes::default()),
        Err(Error::Busy)
    ));
    FileExt::unlock(&lock).unwrap();
    fs::rename(&root, dir.path().join("Moved")).unwrap();
    fs::create_dir(&root).unwrap();
    assert!(vault
        .save_pinned_notes(None, &PinnedNotes::default())
        .is_err());
    assert_eq!(fs::read_dir(&root).unwrap().count(), 0);
    fs::remove_dir(&root).unwrap();
    assert!(vault.pinned_notes().is_err());
    assert!(!root.exists());
}
