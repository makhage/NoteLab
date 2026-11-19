//! Rename, move, trash and new folders: identity, links and safety.
use note_lab::{Error, Vault};
use std::{fs, path::PathBuf};
use tempfile::TempDir;

fn fixture(notes: &[(&str, &str)]) -> (TempDir, Vault) {
    let parent = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(".test-work");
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
fn id_of(v: &Vault, path: &str) -> (String, String) {
    let s = v.snapshot().unwrap();
    let n = s.notes.iter().find(|n| n.path == path).unwrap();
    (n.id.clone(), n.revision.clone())
}

#[test]
fn renaming_keeps_identity_and_rewrites_links_in_other_notes() {
    let (dir, v) = fixture(&[
        ("Plans/Old name.md", "# Plan\n\nSee [[Other]]."),
        (
            "Other.md",
            "Back to [[Old name]] and [the plan](Plans/Old%20name.md#plan).",
        ),
    ]);
    let (id, rev) = id_of(&v, "Plans/Old name.md");
    let report = v.rename(&id, &rev, "Plans/New name.md").unwrap();
    assert_eq!(report.note.id, id);
    assert_eq!(report.note.path, "Plans/New name.md");
    assert!(!dir.path().join("Plans/Old name.md").exists());
    assert_eq!(report.links_updated, 2);
    assert_eq!(report.notes_updated, vec!["Other.md".to_owned()]);
    assert!(report.unresolved.is_empty() && report.failed.is_empty());
    assert_eq!(
        fs::read_to_string(dir.path().join("Other.md")).unwrap(),
        "Back to [[New name]] and [the plan](Plans/New%20name.md#plan)."
    );
    // The graph still connects the same notes, and the identity survives a reopen.
    let s = Vault::open(dir.path()).unwrap().snapshot().unwrap();
    assert_eq!(
        s.notes
            .iter()
            .find(|n| n.path == "Plans/New name.md")
            .unwrap()
            .id,
        id
    );
    assert!(s.connections.iter().all(|c| c.resolution == "resolved"));
}

#[test]
fn moving_to_another_folder_updates_relative_links_both_ways() {
    let (dir, v) = fixture(&[
        ("A/Note.md", "To [o](Other.md)."),
        ("A/Other.md", "To [n](Note.md)."),
    ]);
    fs::create_dir(dir.path().join("B")).unwrap();
    let (id, rev) = id_of(&v, "A/Note.md");
    let report = v.rename(&id, &rev, "B/Note.md").unwrap();
    assert_eq!(report.links_updated, 2);
    assert_eq!(
        fs::read_to_string(dir.path().join("B/Note.md")).unwrap(),
        "To [o](../A/Other.md)."
    );
    assert_eq!(
        fs::read_to_string(dir.path().join("A/Other.md")).unwrap(),
        "To [n](../B/Note.md)."
    );
}

#[test]
fn rename_refuses_collisions_missing_folders_stale_revisions_and_bad_paths() {
    let (dir, v) = fixture(&[("One.md", "one"), ("Two.md", "two")]);
    let (id, rev) = id_of(&v, "One.md");
    for (path, why) in [
        ("two.md", "another note uses it, ignoring case"),
        ("Missing/One.md", "missing folder"),
        ("../One.md", "outside the notebook"),
        (".hidden.md", "hidden"),
        ("One.txt", "not Markdown"),
    ] {
        assert!(v.rename(&id, &rev, path).is_err(), "{why}");
    }
    fs::write(dir.path().join("One.md"), "changed outside").unwrap();
    assert!(matches!(
        v.rename(&id, &rev, "Three.md"),
        Err(Error::Conflict { .. })
    ));
    // Nothing moved or changed.
    assert_eq!(
        fs::read_to_string(dir.path().join("Two.md")).unwrap(),
        "two"
    );
    assert!(dir.path().join("One.md").exists() && !dir.path().join("Three.md").exists());
}

#[test]
fn a_non_note_file_at_the_destination_is_never_overwritten() {
    let (dir, v) = fixture(&[("One.md", "one")]);
    fs::create_dir(dir.path().join("Sub")).unwrap();
    // A hidden-folder file is not a note, but a plain file with the name is
    // still in the way once it exists.
    let (id, rev) = id_of(&v, "One.md");
    fs::write(dir.path().join("Sub/Taken.md"), "external").unwrap();
    let Err(err) = v.rename(&id, &rev, "Sub/Taken.md") else {
        panic!("renamed over an existing file");
    };
    assert!(err.to_string().contains("already"), "{err}");
    assert_eq!(
        fs::read_to_string(dir.path().join("Sub/Taken.md")).unwrap(),
        "external"
    );
}

#[test]
fn changing_only_letter_case_renames_in_place() {
    let (dir, v) = fixture(&[("note.md", "text"), ("Link.md", "[n](note.md)")]);
    let (id, rev) = id_of(&v, "note.md");
    let report = v.rename(&id, &rev, "Note.md").unwrap();
    assert_eq!(report.note.id, id);
    assert_eq!(report.note.path, "Note.md");
    let names: Vec<_> = fs::read_dir(dir.path())
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|n| n.ends_with(".md"))
        .collect();
    assert!(names.contains(&"Note.md".to_owned()), "{names:?}");
    assert!(!names.contains(&"note.md".to_owned()), "{names:?}");
}

#[test]
fn trash_moves_the_note_out_of_the_notebook_and_keeps_its_bytes() {
    let (dir, v) = fixture(&[("Folder/Gone.md", "keep these bytes"), ("Stay.md", "stay")]);
    let (id, rev) = id_of(&v, "Folder/Gone.md");
    assert!(matches!(v.trash(&id, "stale"), Err(Error::Conflict { .. })));
    let (relative, snapshot) = v.trash(&id, &rev).unwrap();
    assert!(relative.starts_with(".note-lab/trash/"));
    assert!(!dir.path().join("Folder/Gone.md").exists());
    assert_eq!(
        fs::read_to_string(dir.path().join(&relative)).unwrap(),
        "keep these bytes"
    );
    assert_eq!(snapshot.notes.len(), 1);
    assert_eq!(snapshot.notes[0].path, "Stay.md");
}

#[test]
fn new_folders_need_an_existing_parent_and_a_free_visible_name() {
    let (dir, v) = fixture(&[("One.md", "one")]);
    v.create_folder("Projects").unwrap();
    assert!(dir.path().join("Projects").is_dir());
    v.create_folder("Projects/2027").unwrap();
    assert!(v.create_folder("Projects").is_err());
    assert!(v.create_folder("Missing/Child").is_err());
    assert!(v.create_folder(".secret").is_err());
    assert!(v.create_folder("../Outside").is_err());
    assert!(v.create_folder("One.md").is_err());
}

#[test]
fn merging_appends_the_text_retargets_links_and_trashes_the_merged_note() {
    let (dir, v) = fixture(&[
        ("Into.md", "# Into\n\nKept.\n"),
        (
            "Sub/From.md",
            "---\ntags: [x]\n---\n# From\n\nSee [o](../Other.md) and [[Into]].\n",
        ),
        (
            "Other.md",
            "# Other\n\nTo [[From]] and [f](Sub/From.md#from).\n",
        ),
    ]);
    let (from, from_rev) = id_of(&v, "Sub/From.md");
    let (into, into_rev) = id_of(&v, "Into.md");
    assert!(v.merge(&from, &from_rev, &from, &from_rev).is_err());
    assert!(matches!(
        v.merge(&from, "stale", &into, &into_rev),
        Err(Error::Conflict { .. })
    ));
    let report = v.merge(&from, &from_rev, &into, &into_rev).unwrap();
    // The text moved without its front matter; its relative link was fixed.
    assert_eq!(
        fs::read_to_string(dir.path().join("Into.md")).unwrap(),
        "# Into\n\nKept.\n\n# From\n\nSee [o](Other.md) and [[Into]].\n"
    );
    // Links that reached From now reach Into, keeping labels and fragments.
    assert_eq!(
        fs::read_to_string(dir.path().join("Other.md")).unwrap(),
        "# Other\n\nTo [[Into]] and [f](Into.md#from).\n"
    );
    assert!(!dir.path().join("Sub/From.md").exists());
    assert!(dir.path().join(&report.trashed).exists());
    assert_eq!(report.into.id, into);
    assert!(report.unresolved.is_empty() && report.failed.is_empty());
    let s = Vault::open(dir.path()).unwrap().snapshot().unwrap();
    assert!(s.connections.iter().all(|c| c.resolution == "resolved"));
}
