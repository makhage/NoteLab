use note_lab::{revision, Error, Vault};
use std::{fs, path::PathBuf};

fn fixture() -> (tempfile::TempDir, Vault, note_lab::Note) {
    let base = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(".test-work");
    assert!(base.parent().unwrap().is_dir());
    fs::create_dir_all(&base).unwrap();
    let dir = tempfile::tempdir_in(base).unwrap();
    fs::write(dir.path().join("A.md"), "# Original\r\n\r\nCafé 🌳\r\n").unwrap();
    let vault = Vault::open(dir.path()).unwrap();
    let note = vault.snapshot().unwrap().notes.remove(0);
    (dir, vault, note)
}
fn copy_path(vault: &Vault, note: &note_lab::Note) -> PathBuf {
    vault.root().join(format!(
        ".note-lab/history/{}-{}.md",
        note.id, note.revision
    ))
}

#[test]
fn restoring_exact_history_retains_the_replaced_version_and_note_identity() {
    let (dir, vault, original) = fixture();
    assert!(vault.history_versions(&original.id).unwrap().is_empty());
    let latest = vault
        .save(&original.id, &original.revision, "# Latest\n\n[[B]]")
        .unwrap();
    let copies = vault.history_versions(&original.id).unwrap();
    assert_eq!(copies.len(), 1);
    assert_eq!(copies[0].revision, original.revision);
    assert_eq!(copies[0].bytes, original.text.len() as u64);
    assert_eq!(
        vault
            .read_history_version(&original.id, &original.revision)
            .unwrap()
            .text,
        original.text
    );
    let (restored, snapshot) = vault
        .restore_history(&original.id, &original.revision, &latest.revision)
        .unwrap();
    assert_eq!(restored.id, original.id);
    assert_eq!(restored.text, original.text);
    assert_eq!(
        snapshot.note(&original.id).unwrap().revision,
        original.revision
    );
    assert_eq!(
        fs::read(dir.path().join("A.md")).unwrap(),
        original.text.as_bytes()
    );
    assert_eq!(
        vault
            .read_history_version(&original.id, &latest.revision)
            .unwrap()
            .text,
        latest.text
    );
    assert_eq!(vault.history_versions(&original.id).unwrap().len(), 2);
    vault
        .restore_history(&original.id, &original.revision, &original.revision)
        .unwrap();
    assert_eq!(
        vault.history_versions(&original.id).unwrap().len(),
        2,
        "identical contents do not create duplicate copies"
    );
}

#[test]
fn stale_revision_and_removed_notes_cannot_be_restored_over_external_work() {
    let (dir, vault, original) = fixture();
    let latest = vault
        .save(&original.id, &original.revision, "Latest")
        .unwrap();
    fs::write(dir.path().join("A.md"), "External writing").unwrap();
    assert!(matches!(
        vault.restore_history(&original.id, &original.revision, &latest.revision),
        Err(Error::Conflict { .. })
    ));
    assert_eq!(
        fs::read_to_string(dir.path().join("A.md")).unwrap(),
        "External writing"
    );
    fs::remove_file(dir.path().join("A.md")).unwrap();
    assert!(vault
        .restore_history(&original.id, &original.revision, &latest.revision)
        .is_err());
    assert!(!dir.path().join("A.md").exists());
    assert_eq!(
        vault
            .read_history_version(&original.id, &original.revision)
            .unwrap()
            .text,
        original.text,
        "deleted notes still have readable retained copies"
    );
}

#[test]
fn changed_copy_invalid_text_and_oversize_are_rejected_without_writing() {
    let (_dir, vault, original) = fixture();
    let latest = vault
        .save(&original.id, &original.revision, "Latest")
        .unwrap();
    let path = copy_path(&vault, &original);
    for bytes in [
        b"tampered".to_vec(),
        vec![255],
        vec![b'x'; 2 * 1024 * 1024 + 1],
    ] {
        fs::write(&path, &bytes).unwrap();
        assert!(vault
            .read_history_version(&original.id, &original.revision)
            .is_err());
        assert!(vault
            .restore_history(&original.id, &original.revision, &latest.revision)
            .is_err());
        assert_eq!(
            fs::read_to_string(vault.root().join("A.md")).unwrap(),
            "Latest"
        );
        assert_eq!(fs::read(&path).unwrap(), bytes);
    }
    assert!(
        vault.history_versions(&original.id).is_err(),
        "oversized matching copies fail listing visibly"
    );
    for (id, rev) in [
        ("../escape", original.revision.as_str()),
        (original.id.as_str(), "../../escape"),
        (original.id.as_str(), "ffff"),
    ] {
        assert!(vault.read_history_version(id, rev).is_err());
    }
}

#[cfg(unix)]
#[test]
fn history_symlinks_and_a_replaced_notebook_are_never_followed() {
    use std::os::unix::fs::symlink;
    let (dir, vault, original) = fixture();
    let latest = vault
        .save(&original.id, &original.revision, "Latest")
        .unwrap();
    let path = copy_path(&vault, &original);
    fs::remove_file(&path).unwrap();
    let outside = dir.path().join("external");
    fs::write(&outside, original.text.as_bytes()).unwrap();
    symlink(&outside, &path).unwrap();
    assert!(vault.history_versions(&original.id).is_err());
    assert!(vault
        .read_history_version(&original.id, &original.revision)
        .is_err());
    assert!(vault
        .restore_history(&original.id, &original.revision, &latest.revision)
        .is_err());
    assert_eq!(fs::read_to_string(outside).unwrap(), original.text);
    let moved = dir.path().with_extension("moved-history-test");
    fs::rename(dir.path(), &moved).unwrap();
    fs::create_dir(dir.path()).unwrap();
    assert!(vault.history_versions(&original.id).is_err());
    assert!(vault
        .read_history_version(&original.id, &original.revision)
        .is_err());
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
    fs::remove_dir(dir.path()).unwrap();
    fs::rename(moved, dir.path()).unwrap();
}

#[test]
fn exact_renames_keep_the_same_history_and_restore_into_the_new_path() {
    let (dir, vault, original) = fixture();
    let latest = vault
        .save(&original.id, &original.revision, "Latest")
        .unwrap();
    fs::rename(dir.path().join("A.md"), dir.path().join("Renamed.md")).unwrap();
    let (restored, _) = vault
        .restore_history(&original.id, &original.revision, &latest.revision)
        .unwrap();
    assert_eq!(restored.path, "Renamed.md");
    assert_eq!(restored.revision, revision(&original.text));
    assert!(!dir.path().join("A.md").exists());
}
