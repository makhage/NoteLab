#![cfg(feature = "desktop")]
use note_lab::{
    startup::{parse_args, validate_name, Launch, NotebookParent, NotebookSpec, EXAMPLES},
    Vault,
};
use std::{ffi::OsString, fs, path::PathBuf};

fn fixture() -> tempfile::TempDir {
    let parent = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(".test-work");
    assert!(parent.parent().unwrap().is_dir());
    fs::create_dir_all(&parent).unwrap();
    tempfile::tempdir_in(parent).unwrap()
}
#[test]
fn launch_arguments_require_an_explicit_notebook_or_show_welcome() {
    let parse = |items: &[&str]| parse_args(items.iter().map(OsString::from));
    assert_eq!(parse(&[]).unwrap(), Launch::Welcome);
    assert_eq!(parse(&["--help"]).unwrap(), Launch::Help);
    assert_eq!(parse(&["--version"]).unwrap(), Launch::Version);
    assert_eq!(
        parse(&["My notes 🌳"]).unwrap(),
        Launch::Notebook("My notes 🌳".into())
    );
    assert_eq!(
        parse(&["--notebook", "Notes"]).unwrap(),
        Launch::Notebook("Notes".into())
    );
    assert_eq!(
        parse(&["--", "-notes"]).unwrap(),
        Launch::Notebook("-notes".into())
    );
    for args in [
        &["--unknown"][..],
        &["--notebook"],
        &["--"],
        &["one", "two"],
        &["--help", "one"],
    ] {
        assert!(parse(args).is_err());
    }
}
#[test]
fn examples_are_exact_and_reopening_never_resets_edits() {
    let dir = fixture();
    let spec = NotebookSpec {
        parent: NotebookParent::open(dir.path()).unwrap(),
        name: "Café 🌳".into(),
        examples: true,
    };
    let (vault, snapshot) = spec.create().unwrap();
    assert_eq!(snapshot.notes.len(), EXAMPLES.len());
    assert!(snapshot
        .connections
        .iter()
        .all(|c| c.resolution == "resolved"));
    for &(name, text) in EXAMPLES {
        assert_eq!(fs::read_to_string(spec.path().join(name)).unwrap(), text);
    }
    let note = snapshot
        .notes
        .iter()
        .find(|n| n.path == "Welcome.md")
        .unwrap();
    vault
        .save(&note.id, &note.revision, "My own introduction 🌳")
        .unwrap();
    assert!(
        spec.create().is_err(),
        "creation must not reuse an existing notebook"
    );
    let reopened = Vault::open(spec.path()).unwrap().snapshot().unwrap();
    assert_eq!(
        reopened.note(&note.id).unwrap().text,
        "My own introduction 🌳"
    );
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
}
#[test]
fn blank_notebooks_and_existing_folder_collisions_stay_separate() {
    let dir = fixture();
    let spec = NotebookSpec {
        parent: NotebookParent::open(dir.path()).unwrap(),
        name: "Blank".into(),
        examples: false,
    };
    let (_, snapshot) = spec.create().unwrap();
    assert!(snapshot.notes.is_empty());
    let existing = dir.path().join("Existing");
    fs::create_dir(&existing).unwrap();
    fs::write(existing.join("Own.md"), "Keep me").unwrap();
    let spec = NotebookSpec {
        name: "Existing".into(),
        examples: true,
        ..spec
    };
    assert!(spec.create().is_err());
    assert_eq!(fs::read_dir(&existing).unwrap().count(), 1);
    assert_eq!(
        fs::read_to_string(existing.join("Own.md")).unwrap(),
        "Keep me"
    );
}
#[test]
fn invalid_names_and_missing_locations_create_nothing() {
    let dir = fixture();
    let parent = NotebookParent::open(dir.path()).unwrap();
    for name in [
        "",
        ".",
        "..",
        "../escape",
        "/tmp",
        "x/y",
        "x\\y",
        ".hidden",
        " spaces ",
        "x:y",
        "x\n",
    ] {
        assert!(validate_name(name).is_err());
        assert!(NotebookSpec {
            parent: parent.clone(),
            name: name.into(),
            examples: true
        }
        .create()
        .is_err());
    }
    assert!(validate_name(&"x".repeat(201)).is_err());
    assert!(NotebookParent::open(dir.path().join("missing/parent")).is_err());
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
}
#[cfg(unix)]
#[test]
fn replaced_parents_and_symlink_destinations_are_not_written() {
    use std::os::unix::fs::symlink;
    let dir = fixture();
    let selected = dir.path().join("selected");
    fs::create_dir(&selected).unwrap();
    let spec = NotebookSpec {
        parent: NotebookParent::open(&selected).unwrap(),
        name: "New".into(),
        examples: true,
    };
    let moved = dir.path().join("moved");
    fs::rename(&selected, &moved).unwrap();
    fs::create_dir(&selected).unwrap();
    assert!(spec.create().is_err());
    assert_eq!(fs::read_dir(&selected).unwrap().count(), 0);
    fs::remove_dir(&selected).unwrap();
    fs::rename(&moved, &selected).unwrap();
    let target = dir.path().join("target");
    fs::create_dir(&target).unwrap();
    fs::write(target.join("Own.md"), "Keep me").unwrap();
    symlink(&target, spec.path()).unwrap();
    assert!(spec.create().is_err());
    assert_eq!(fs::read_dir(&target).unwrap().count(), 1);
    fs::remove_file(spec.path()).unwrap();
    fs::remove_dir(&selected).unwrap();
    assert!(spec.create().is_err());
    assert!(!selected.exists());
}
