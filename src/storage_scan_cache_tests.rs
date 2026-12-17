//! MCP speed slice: the scan cache gives what a full scan gives, after
//! every kind of change, and re-reads only what it must.
use super::*;
use crate::{Policy, RetrievalBudget};

fn notebook() -> (tempfile::TempDir, Vault) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::create_dir(root.join("Places")).unwrap();
    fs::write(
        root.join("Alpha.md"),
        "# Alpha\n\nThe river delta is wide. See [[Beta]] and [[Places/Gamma]].\n\n![map](map.png)\n",
    )
    .unwrap();
    fs::write(
        root.join("Beta.md"),
        "# Beta\n\nThe river source lies in the hills. Back to [[Alpha]].\n",
    )
    .unwrap();
    fs::write(
        root.join("Places/Gamma.md"),
        "# Gamma\n\nA town on the river, near [[Delta]].\n",
    )
    .unwrap();
    fs::write(root.join("map.png"), b"not really a picture").unwrap();
    fs::write(root.join(".hidden.md"), "# Hidden\n").unwrap();
    let vault = Vault::open(root).unwrap();
    (dir, vault)
}

/// Everything a reader can see of a snapshot, as JSON.
fn view(s: &Snapshot) -> serde_json::Value {
    let budget = RetrievalBudget::default();
    let contexts: Vec<_> = [
        Policy::Lexical,
        Policy::GraphFixed,
        Policy::GraphAdaptive,
        Policy::GraphLinks,
        Policy::GraphNotebook,
    ]
    .into_iter()
    .map(|p| {
        serde_json::to_value(
            s.build_context("river delta town hills", p, budget.clone())
                .unwrap(),
        )
        .unwrap()
    })
    .collect();
    serde_json::json!({
        "graph_revision": s.graph_revision,
        "notes": s.notes,
        "connections": s.connections,
        "file_links": s.file_links,
        "files": s.files(),
        "contexts": contexts,
    })
}

/// The cached refresh, then a full scan of the same files: equal.
fn check(vault: &Vault, cache: &mut ScanCache) -> Arc<Snapshot> {
    let cached = vault.refresh_cached(cache).unwrap();
    let full = vault.snapshot().unwrap();
    assert_eq!(view(&cached), view(&full));
    cached
}

/// Treat folder and ledger stamps as checked long ago (no waiting).
fn age_folders_and_ledger(cache: &mut ScanCache) {
    let long_ago = now_ns() + 10 * MARGIN_NS;
    for listing in cache.folders.values_mut() {
        listing.verified = long_ago;
    }
    if let Some(ledger) = &mut cache.ledger {
        ledger.verified = long_ago;
    }
}
/// Treat every stamp the cache holds as checked long ago.
fn age(cache: &mut ScanCache) {
    age_folders_and_ledger(cache);
    let long_ago = now_ns() + 10 * MARGIN_NS;
    for k in &mut cache.notes {
        k.verified = long_ago;
    }
}

fn note_id(s: &Snapshot, path: &str) -> (String, String) {
    let n = s.notes.iter().find(|n| n.path == path).unwrap();
    (n.id.clone(), n.revision.clone())
}

#[test]
fn an_unchanged_notebook_is_one_stat_per_note_and_the_same_snapshot() {
    let (_dir, vault) = notebook();
    let mut cache = ScanCache::default();
    let first = check(&vault, &mut cache);
    assert_eq!(cache.last_refresh().notes_read, 3);
    assert!(cache.last_refresh().rebuilt);
    // Just written: nothing is settled yet, so everything is read again.
    let again = vault.refresh_cached(&mut cache).unwrap();
    assert!(Arc::ptr_eq(&first, &again));
    assert_eq!(cache.last_refresh().notes_read, 3);
    assert_eq!(cache.last_refresh().folders_listed, 2);
    // Settled: no listing, no read, the very same snapshot.
    age(&mut cache);
    let settled = vault.refresh_cached(&mut cache).unwrap();
    assert!(Arc::ptr_eq(&first, &settled));
    let stats = cache.last_refresh();
    assert_eq!(
        (stats.notes, stats.notes_read, stats.folders_listed),
        (3, 0, 0)
    );
    assert!(!stats.rebuilt);
    assert_eq!(first.files(), ["map.png"]);
}

#[test]
fn every_kind_of_change_matches_a_full_scan() {
    let (dir, vault) = notebook();
    let root = dir.path();
    let mut cache = ScanCache::default();
    check(&vault, &mut cache);

    // The app's own write paths.
    age(&mut cache);
    let s = vault.snapshot().unwrap();
    let (id, rev) = note_id(&s, "Beta.md");
    vault
        .save(
            &id,
            &rev,
            "# Beta\n\nThe river source lies in the high hills.\n",
        )
        .unwrap();
    let after = check(&vault, &mut cache);
    assert!(cache.last_refresh().rebuilt);
    assert_eq!(
        cache.last_refresh().notes_parsed,
        1,
        "only the saved note is parsed again"
    );
    assert!(after.notes.iter().any(|n| n.text.contains("high hills")));

    age(&mut cache);
    vault
        .create(
            "Places/Delta.md",
            "# Delta\n\nWhere the river meets the sea.\n",
        )
        .unwrap();
    check(&vault, &mut cache);

    age(&mut cache);
    let s = vault.snapshot().unwrap();
    let (id, rev) = note_id(&s, "Places/Gamma.md");
    vault.rename(&id, &rev, "Places/Gamma town.md").unwrap();
    let renamed = check(&vault, &mut cache);
    assert_eq!(
        note_id(&renamed, "Places/Gamma town.md").0,
        id,
        "identity moves"
    );

    age(&mut cache);
    let (id, rev) = note_id(&renamed, "Places/Delta.md");
    vault.trash(&id, &rev).unwrap();
    check(&vault, &mut cache);

    // Plain outside writes.
    age(&mut cache);
    fs::write(
        root.join("Alpha.md"),
        "# Alpha\n\nRewritten outside the app.\n",
    )
    .unwrap();
    check(&vault, &mut cache);

    age(&mut cache);
    fs::write(
        root.join("Epsilon.md"),
        "# Epsilon\n\nA new river note. [[Beta]]\n",
    )
    .unwrap();
    check(&vault, &mut cache);

    age(&mut cache);
    let before = vault.snapshot().unwrap();
    let epsilon = note_id(&before, "Epsilon.md").0;
    fs::rename(root.join("Epsilon.md"), root.join("Places/Epsilon.md")).unwrap();
    let moved = check(&vault, &mut cache);
    assert_eq!(
        note_id(&moved, "Places/Epsilon.md").0,
        epsilon,
        "a moved file keeps its id"
    );

    age(&mut cache);
    fs::remove_file(root.join("Beta.md")).unwrap();
    check(&vault, &mut cache);

    age(&mut cache);
    fs::create_dir_all(root.join("New/Deeper")).unwrap();
    fs::write(
        root.join("New/Deeper/Zeta.md"),
        "# Zeta\n\nRiver of [[Alpha]].\n",
    )
    .unwrap();
    fs::write(root.join("New/notes.pdf"), b"pdf").unwrap();
    check(&vault, &mut cache);

    age(&mut cache);
    fs::remove_dir_all(root.join("New")).unwrap();
    check(&vault, &mut cache);

    // Another file (the snapshot lists them; links to them are file links).
    age(&mut cache);
    fs::remove_file(root.join("map.png")).unwrap();
    let gone = check(&vault, &mut cache);
    assert!(gone.files().is_empty());

    // A hidden file is ignored; a note renamed to a hidden name disappears.
    age(&mut cache);
    fs::write(root.join(".hidden.md"), "# Hidden, edited\n").unwrap();
    fs::rename(root.join("Alpha.md"), root.join(".Alpha.md")).unwrap();
    check(&vault, &mut cache);

    // The identity ledger removed outside the app: ids are given again.
    age(&mut cache);
    fs::remove_file(root.join(".note-lab/identities.json")).unwrap();
    let fresh = check(&vault, &mut cache);
    assert!(fresh.notes.iter().all(|n| n.id != epsilon));
}

#[test]
fn an_edit_that_keeps_size_and_modification_time_is_still_read() {
    let (dir, vault) = notebook();
    let path = dir.path().join("Beta.md");
    let mut cache = ScanCache::default();
    check(&vault, &mut cache);
    age(&mut cache);
    let old = fs::read_to_string(&path).unwrap();
    let modified = fs::metadata(&path).unwrap().modified().unwrap();
    // Same size, written in place, modification time put back.
    let new = old.replace("hills", "HILLS");
    assert_eq!(new.len(), old.len());
    let mut file = OpenOptions::new().write(true).open(&path).unwrap();
    file.write_all(new.as_bytes()).unwrap();
    file.set_modified(modified).unwrap();
    drop(file);
    assert_eq!(fs::metadata(&path).unwrap().modified().unwrap(), modified);
    // The change time still moved.
    let after = check(&vault, &mut cache);
    assert!(after.notes.iter().any(|n| n.text.contains("HILLS")));
    assert_eq!(cache.last_refresh().notes_read, 1);
}

#[test]
fn a_stamp_too_recent_to_trust_is_read_again() {
    // A filesystem with coarse times could leave the stamp exactly as it
    // was after a quick second edit. Model that: the cache holds the current
    // stamp but an older revision, checked just after the stamp's time.
    let (dir, vault) = notebook();
    let path = dir.path().join("Beta.md");
    let mut cache = ScanCache::default();
    check(&vault, &mut cache);
    fs::write(&path, "# Beta\n\nThe river source lies in the dunes.\n").unwrap();
    let stamp = Stamp::of(&fs::symlink_metadata(&path).unwrap());
    let i = cache
        .notes
        .iter()
        .position(|k| k.path == "Beta.md")
        .unwrap();
    cache.notes[i].stamp = Some(stamp);
    cache.notes[i].verified = stamp.changed.max(stamp.modified) + MARGIN_NS / 2;
    let after = check(&vault, &mut cache);
    assert!(after.notes.iter().any(|n| n.text.contains("dunes")));

    // A check more than the margin after the stamp's time trusts an equal
    // stamp: no read at all (the assumption the cache rests on).
    fs::write(&path, "# Beta\n\nThe river source lies in the marsh.\n").unwrap();
    let stamp = Stamp::of(&fs::symlink_metadata(&path).unwrap());
    let i = cache
        .notes
        .iter()
        .position(|k| k.path == "Beta.md")
        .unwrap();
    cache.notes[i].stamp = Some(stamp);
    cache.notes[i].verified = stamp.changed.max(stamp.modified) + 2 * MARGIN_NS;
    for (j, k) in cache.notes.iter_mut().enumerate() {
        if j != i {
            k.verified = now_ns() + 10 * MARGIN_NS;
        }
    }
    age_folders_and_ledger(&mut cache);
    let trusted = vault.refresh_cached(&mut cache).unwrap();
    assert_eq!(cache.last_refresh().notes_read, 0);
    assert!(trusted.notes.iter().all(|n| !n.text.contains("marsh")));
}

#[test]
fn settled_means_older_than_the_margin_before_the_check() {
    let stamp = Stamp {
        len: 1,
        modified: 10 * MARGIN_NS,
        changed: 11 * MARGIN_NS,
        inode: 1,
        device: 1,
    };
    // The change time counts even when the modification time is older.
    assert!(!stamp.settled(12 * MARGIN_NS));
    assert!(stamp.settled(12 * MARGIN_NS + 1));
    // A time after the check never settles.
    assert!(!stamp.settled(5 * MARGIN_NS));
    assert!(!stamp.settled(i128::MIN));
}

#[test]
fn an_error_drops_the_cache_and_the_next_refresh_starts_over() {
    let (dir, vault) = notebook();
    let mut cache = ScanCache::default();
    check(&vault, &mut cache);
    age(&mut cache);
    let big = dir.path().join("Big.md");
    fs::write(&big, " ".repeat(MAX_NOTE_BYTES + 1)).unwrap();
    assert!(vault.refresh_cached(&mut cache).is_err());
    assert!(cache.snapshot().is_none() && cache.notes.is_empty());
    fs::remove_file(&big).unwrap();
    check(&vault, &mut cache);
    assert_eq!(cache.last_refresh().notes_read, 3);
}

#[test]
fn the_note_limit_applies_to_cached_and_full_scans_and_to_creates() {
    let (_dir, vault) = notebook();
    let small = vault.clone().with_note_limit(2);
    let mut cache = ScanCache::default();
    let Err(Error::Invalid(message)) = small.refresh_cached(&mut cache) else {
        panic!("three notes exceed a limit of two");
    };
    assert_eq!(message, "Vault exceeds the prototype limit of 2 notes");
    assert!(small.snapshot().is_err());
    let three = vault.clone().with_note_limit(3);
    let Err(Error::Invalid(message)) = three.create("Four.md", "# Four\n") else {
        panic!("a fourth note is refused at a limit of three");
    };
    assert!(message.starts_with("This notebook already has 3 notes."));
    assert_eq!(
        Vault::open(vault.root()).unwrap().note_limit(),
        DEFAULT_NOTE_LIMIT
    );
    assert_eq!(
        vault.clone().with_note_limit(usize::MAX).note_limit(),
        MAX_NOTE_LIMIT
    );
    assert_eq!(thousands(DEFAULT_NOTE_LIMIT), "10,000");
    assert_eq!(thousands(MAX_NOTE_LIMIT), "100,000");
    assert_eq!(thousands(7), "7");
}

#[test]
fn many_notes_take_the_threaded_paths_and_still_match() {
    let dir = tempfile::tempdir().unwrap();
    for i in 0..1500 {
        let folder = format!("F{}", i % 7);
        fs::create_dir_all(dir.path().join(&folder)).unwrap();
        fs::write(
            dir.path().join(format!("{folder}/Note {i:04}.md")),
            format!(
                "# Note {i}\n\nAbout rivers {} and [[Note {:04}]].\n",
                i % 13,
                (i * 7 + 1) % 1500
            ),
        )
        .unwrap();
    }
    let vault = Vault::open(dir.path()).unwrap();
    let mut cache = ScanCache::default();
    check(&vault, &mut cache);
    age(&mut cache);
    fs::write(
        dir.path().join("F3/Note 0003.md"),
        "# Note 3\n\nChanged rivers [[Note 0004]].\n",
    )
    .unwrap();
    check(&vault, &mut cache);
    assert_eq!(cache.last_refresh().notes_read, 1);
    assert_eq!(cache.last_refresh().notes_parsed, 1);
}

#[test]
fn a_cached_save_is_a_guarded_save() {
    let (dir, vault) = notebook();
    let mut cache = ScanCache::default();
    let s = check(&vault, &mut cache);
    let (id, rev) = note_id(&s, "Beta.md");
    // A stale revision is a conflict and writes nothing.
    let before = fs::read_to_string(dir.path().join("Beta.md")).unwrap();
    assert!(matches!(
        vault.save_cached(&mut cache, &id, &"0".repeat(64), "# Beta\n\nNo.\n"),
        Err(Error::Conflict { .. })
    ));
    assert_eq!(
        fs::read_to_string(dir.path().join("Beta.md")).unwrap(),
        before
    );
    // A good one writes, keeps the old bytes in history, and the cache sees it.
    let saved = vault
        .save_cached(
            &mut cache,
            &id,
            &rev,
            "# Beta\n\nSaved through the cache.\n",
        )
        .unwrap();
    assert_eq!(saved.text, "# Beta\n\nSaved through the cache.\n");
    assert_eq!(saved.id, id);
    assert!(dir
        .path()
        .join(format!(".note-lab/history/{id}-{rev}.md"))
        .exists());
    let after = check(&vault, &mut cache);
    assert_eq!(
        note_id(&after, "Beta.md"),
        (id.clone(), saved.revision.clone())
    );
    // The same text again is not a write.
    let again = vault
        .save_cached(&mut cache, &id, &saved.revision, &saved.text)
        .unwrap();
    assert_eq!(again.revision, saved.revision);
    // An outside edit since the read is a conflict too.
    fs::write(dir.path().join("Beta.md"), "# Beta\n\nOutside.\n").unwrap();
    assert!(matches!(
        vault.save_cached(&mut cache, &id, &saved.revision, "# Beta\n\nMine.\n"),
        Err(Error::Conflict { .. })
    ));
    assert_eq!(
        fs::read_to_string(dir.path().join("Beta.md")).unwrap(),
        "# Beta\n\nOutside.\n"
    );
    check(&vault, &mut cache);
}

/// A reader that already holds an equal snapshot (the desktop app's own) is
/// adopted, so only one copy is kept; a changed notebook is never adopted.
#[test]
fn an_equal_snapshot_is_adopted_and_kept_until_something_changes() {
    let (dir, vault) = notebook();
    let mut cache = ScanCache::default();
    assert!(
        !cache.adopt(&Arc::new(vault.snapshot().unwrap())),
        "nothing cached yet"
    );
    check(&vault, &mut cache);
    let held = Arc::new(vault.snapshot().unwrap());
    assert!(cache.adopt(&held));
    assert!(Arc::ptr_eq(&cache.snapshot().unwrap(), &held));
    age(&mut cache);
    assert!(Arc::ptr_eq(&check(&vault, &mut cache), &held));
    // Another notebook state is not adopted, and a change replaces the copy.
    fs::write(dir.path().join("Beta.md"), "# Beta\n\nChanged.\n").unwrap();
    let changed = check(&vault, &mut cache);
    assert!(!Arc::ptr_eq(&changed, &held));
    assert!(!cache.adopt(&held));
    assert!(changed.same_scan(&vault.snapshot().unwrap()));
    assert!(!changed.same_scan(&held));
}

/// A cache seeded with the reader's own snapshot reads every note once but
/// keeps that snapshot when nothing differs; a stale seed is rebuilt.
#[test]
fn a_seeded_cache_keeps_a_matching_snapshot_and_rebuilds_a_stale_one() {
    let (dir, vault) = notebook();
    let held = Arc::new(vault.snapshot().unwrap());
    let mut cache = ScanCache::default();
    cache.seed(held.clone());
    assert!(Arc::ptr_eq(&check(&vault, &mut cache), &held));
    let stats = cache.last_refresh();
    assert_eq!(
        (stats.notes_read, stats.rebuilt, stats.notes_parsed),
        (3, false, 0)
    );
    // Seeding a filled cache does nothing.
    cache.seed(Arc::new(vault.snapshot().unwrap()));
    assert!(Arc::ptr_eq(&cache.snapshot().unwrap(), &held));
    // A seed older than the files is rebuilt to match a full scan.
    fs::write(dir.path().join("Beta.md"), "# Beta\n\nNewer.\n").unwrap();
    let mut stale = ScanCache::default();
    stale.seed(held.clone());
    let fresh = check(&vault, &mut stale);
    assert!(!Arc::ptr_eq(&fresh, &held) && stale.last_refresh().rebuilt);
}

/// A note read from disk does not keep the room a growing buffer would leave.
#[test]
fn a_note_is_read_into_a_buffer_of_its_own_size() {
    let dir = tempfile::tempdir().unwrap();
    for len in [0usize, 1, 31, 32, 33, 4096, 5000, 70_000] {
        let path = dir.path().join("n.md");
        fs::write(&path, "é".repeat(len / 2) + &"x".repeat(len % 2)).unwrap();
        let text = read_note(&path).unwrap();
        assert_eq!(text.len(), len);
        assert_eq!(text.capacity(), len, "{len} bytes");
    }
    // The size limit still holds for a file larger than it.
    let path = dir.path().join("big.md");
    fs::write(&path, "x".repeat(MAX_NOTE_BYTES + 1)).unwrap();
    assert!(read_note(&path).is_err());
    fs::write(&path, "x".repeat(MAX_NOTE_BYTES)).unwrap();
    assert_eq!(read_note(&path).unwrap().len(), MAX_NOTE_BYTES);
}
