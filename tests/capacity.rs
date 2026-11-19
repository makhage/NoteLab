//! Real default-limit files, not substituted small policy values.
use note_lab::{revision, Error, Vault};
use std::{
    fs,
    path::PathBuf,
    sync::{Arc, Barrier, Mutex},
};

const NOTE: usize = 2 * 1024 * 1024;
const TOTAL: usize = 128 * 1024 * 1024;
// Keep the real 128 MiB fixtures from competing for memory in one test process.
static FIXTURES: Mutex<()> = Mutex::new(());

fn directory() -> tempfile::TempDir {
    let base = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(".test-work");
    fs::create_dir_all(&base).unwrap();
    tempfile::tempdir_in(base).unwrap()
}
fn byte_fixture(target: usize) -> (tempfile::TempDir, Vault) {
    let dir = directory();
    let full = " ".repeat(NOTE);
    for i in 0..63 {
        fs::write(dir.path().join(format!("Full {i:02}.md")), &full).unwrap();
    }
    fs::write(dir.path().join("Target.md"), " ".repeat(target)).unwrap();
    fs::write(dir.path().join("Spare.md"), " ".repeat(NOTE / 2)).unwrap();
    let vault = Vault::open(dir.path()).unwrap();
    (dir, vault)
}

#[test]
fn create_at_ten_thousand_notes_rejects_before_the_file_and_keeps_the_vault_readable() {
    let _serial = FIXTURES.lock().unwrap_or_else(|p| p.into_inner());
    let dir = directory();
    for i in 0..10_000 {
        fs::write(dir.path().join(format!("Note {i:05}.md")), "").unwrap();
    }
    let vault = Vault::open(dir.path()).unwrap();
    assert_eq!(vault.snapshot().unwrap().notes.len(), 10_000);
    assert!(matches!(
        vault.create("Overflow.md", "# Keep out"),
        Err(Error::Invalid(_))
    ));
    assert!(
        !dir.path().join("Overflow.md").exists(),
        "a rejected create wrote the over-limit note"
    );
    assert_eq!(vault.snapshot().unwrap().notes.len(), 10_000);
    let (id, base) = {
        let s = vault.snapshot().unwrap();
        let n = s.notes.iter().find(|n| n.path == "Note 00001.md").unwrap();
        (n.id.clone(), n.revision.clone())
    };
    assert_eq!(
        vault.save(&id, &base, "# Updated").unwrap().text,
        "# Updated"
    );
    fs::remove_file(dir.path().join("Note 00000.md")).unwrap();
    let barrier = Arc::new(Barrier::new(2));
    let jobs: Vec<_> = ["First slot.md", "Second slot.md"]
        .into_iter()
        .map(|path| {
            let v = vault.clone();
            let barrier = barrier.clone();
            std::thread::spawn(move || {
                barrier.wait();
                (path, v.create(path, "# New"))
            })
        })
        .collect();
    let results: Vec<_> = jobs.into_iter().map(|h| h.join().unwrap()).collect();
    assert_eq!(results.iter().filter(|(_, r)| r.is_ok()).count(), 1);
    for (path, result) in results {
        if result.is_err() {
            assert!(!dir.path().join(path).exists());
            assert!(matches!(
                vault.create(path, "# Retry"),
                Err(Error::Invalid(_))
            ));
        }
    }
    assert_eq!(vault.snapshot().unwrap().notes.len(), 10_000);
}

#[test]
fn aggregate_byte_create_rejection_leaves_no_file_and_all_existing_notes_readable() {
    let _serial = FIXTURES.lock().unwrap_or_else(|p| p.into_inner());
    let (dir, vault) = byte_fixture(NOTE / 2);
    {
        let s = vault.snapshot().unwrap();
        assert_eq!(s.notes.iter().map(|n| n.text.len()).sum::<usize>(), TOTAL);
    }
    assert!(matches!(
        vault.create("Overflow.md", "x"),
        Err(Error::Invalid(_))
    ));
    assert!(
        !dir.path().join("Overflow.md").exists(),
        "a rejected create wrote the over-budget byte"
    );
    let s = vault.snapshot().unwrap();
    assert_eq!(s.notes.len(), 65);
    assert_eq!(s.notes.iter().map(|n| n.text.len()).sum::<usize>(), TOTAL);
}

#[test]
fn aggregate_byte_save_rejection_keeps_canonical_bytes_revision_and_history_unchanged() {
    let _serial = FIXTURES.lock().unwrap_or_else(|p| p.into_inner());
    let (dir, vault) = byte_fixture(NOTE / 2);
    let (id, base) = {
        let s = vault.snapshot().unwrap();
        let n = s.notes.iter().find(|n| n.path == "Target.md").unwrap();
        (n.id.clone(), n.revision.clone())
    };
    assert!(vault.history_versions(&id).unwrap().is_empty());
    assert!(matches!(
        vault.save(&id, &base, &" ".repeat(NOTE / 2 + 1)),
        Err(Error::Invalid(_))
    ));
    let bytes = fs::read(dir.path().join("Target.md")).unwrap();
    assert_eq!(
        bytes.len(),
        NOTE / 2,
        "a rejected save replaced the canonical text"
    );
    assert_eq!(revision(std::str::from_utf8(&bytes).unwrap()), base);
    assert!(
        vault.history_versions(&id).unwrap().is_empty(),
        "capacity rejection should happen before history/staging"
    );
    let s = vault.snapshot().unwrap();
    assert_eq!(s.note(&id).unwrap().revision, base);
    assert_eq!(s.notes.iter().map(|n| n.text.len()).sum::<usize>(), TOTAL);
    drop(s);
    let session = uuid::Uuid::new_v4().to_string();
    vault
        .save_draft(&session, &id, &base, "Unsaved café 🌳")
        .unwrap();
    assert!(vault
        .recovery_drafts()
        .unwrap()
        .iter()
        .any(|d| d.note_id == id && d.text == "Unsaved café 🌳"));
}

#[test]
fn exact_byte_boundary_noop_shrink_and_utf8_reuse_are_allowed() {
    let _serial = FIXTURES.lock().unwrap_or_else(|p| p.into_inner());
    let (_dir, vault) = byte_fixture(NOTE / 2 - 1);
    let (id, base) = {
        let s = vault.snapshot().unwrap();
        let n = s.notes.iter().find(|n| n.path == "Target.md").unwrap();
        (n.id.clone(), n.revision.clone())
    };
    let exact = " ".repeat(NOTE / 2);
    let n = vault.save(&id, &base, &exact).unwrap();
    assert_eq!(
        vault
            .snapshot()
            .unwrap()
            .notes
            .iter()
            .map(|n| n.text.len())
            .sum::<usize>(),
        TOTAL
    );
    assert_eq!(
        vault.save(&id, &n.revision, &exact).unwrap().revision,
        n.revision
    );
    let smaller = vault
        .save(&id, &n.revision, &" ".repeat(NOTE / 2 - 2))
        .unwrap();
    let added = vault.create("Unicode.md", "é").unwrap();
    assert_eq!(added.text.len(), 2);
    assert_eq!(vault.create("Empty.md", "").unwrap().text, "");
    let versions = vault.history_versions(&id).unwrap().len();
    assert!(matches!(
        vault.restore_history(&id, &n.revision, &smaller.revision),
        Err(Error::Invalid(_))
    ));
    assert_eq!(vault.history_versions(&id).unwrap().len(), versions);
    let s = vault.snapshot().unwrap();
    assert_eq!(s.notes.iter().map(|n| n.text.len()).sum::<usize>(), TOTAL);
    assert_eq!(s.note(&id).unwrap().revision, smaller.revision);
    assert_eq!(s.note(&added.id).unwrap().text, "é");
}
