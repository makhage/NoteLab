use super::*;
use std::fs;

fn fixture() -> (tempfile::TempDir, NoteLabApp, String) {
    let parent = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(".test-work");
    assert!(parent.is_dir());
    let dir = tempfile::tempdir_in(parent).unwrap();
    for (path, text) in [
        ("Source.md", "# Source\n\n[[Percent%2520name]] [[Percent%20name]] [café](Caf%C3%A9%20%F0%9F%8C%B3.md#Context)\n\n[[Twin.md]] [missing relative](Twin.md)\n\n[[Duplicate]] [[Missing]] [[Bad%ZZ]]\n"),
        ("Percent name.md", "# Percent name\n"),
        ("Percent%20name.md", "# Percent%20name\n"),
        ("Café 🌳.md", "# Café 🌳\n\n## Context\n\nSource.\n"),
        ("folder/Twin.md", "# Twin\n"),
        ("first/Duplicate.md", "# Duplicate\n"),
        ("second/Duplicate.md", "# Duplicate\n"),
    ] {
        let path = dir.path().join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
    let vault = Vault::open(dir.path()).unwrap();
    let snapshot = vault.snapshot().unwrap();
    let source = snapshot
        .notes
        .iter()
        .find(|n| n.path == "Source.md")
        .unwrap()
        .id
        .clone();
    let mut app = NoteLabApp::empty();
    app.vault = Some(vault);
    app.apply_snapshot(snapshot);
    app.select(&source);
    (dir, app, source)
}
fn follow(app: &mut NoteLabApp, target: &str, wiki: bool) {
    app.follow_link(&reader::ReadLink {
        destination: target.into(),
        wiki,
    });
}
fn current_path(app: &NoteLabApp) -> &str {
    &app.snapshot
        .as_ref()
        .unwrap()
        .note(app.current.as_deref().unwrap())
        .unwrap()
        .path
}

#[test]
fn percent_and_unicode_destinations_decode_exactly_once_without_losing_drafts() {
    let (dir, mut app, source) = fixture();
    let original = fs::read_to_string(dir.path().join("Source.md")).unwrap();
    let unsaved = format!("{original}\nUnsaved draft\n");
    app.buffers.get_mut(&source).unwrap().text = unsaved.clone();
    for (target, wiki, expected) in [
        ("Percent%20name", true, "Percent name.md"),
        ("Percent%2520name", true, "Percent%20name.md"),
        ("Caf%C3%A9%20%F0%9F%8C%B3.md#Context", false, "Café 🌳.md"),
    ] {
        app.select(&source);
        follow(&mut app, target, wiki);
        assert_eq!(current_path(&app), expected);
        assert_eq!(app.buffers[&source].text, unsaved);
        assert!(app.buffers[&source].dirty());
    }
    assert_eq!(
        fs::read_to_string(dir.path().join("Source.md")).unwrap(),
        original
    );
}

#[test]
fn same_destination_uses_its_syntax_provenance_and_never_guesses_missing_or_ambiguous_notes() {
    let (_dir, mut app, source) = fixture();
    follow(&mut app, "Twin.md", true);
    assert_eq!(current_path(&app), "folder/Twin.md");
    app.select(&source);
    // Links slice: a Markdown link by file name alone now resolves too, as
    // notebooks written with "shortest path" links expect.
    follow(&mut app, "Twin.md", false);
    assert_eq!(current_path(&app), "folder/Twin.md");
    app.select(&source);
    for (target, notice) in [
        ("Duplicate", "Several notes"),
        ("Missing", "Could not resolve"),
        ("Bad%ZZ", "invalid"),
        ("%C3%28", "invalid"),
    ] {
        follow(&mut app, target, true);
        assert_eq!(app.current.as_deref(), Some(source.as_str()));
        assert!(app.notice.as_ref().unwrap().contains(notice));
    }
    // A newly typed link isn't present in the persisted graph yet.
    app.buffers
        .get_mut(&source)
        .unwrap()
        .text
        .push_str("[[folder/Twin]]");
    follow(&mut app, "folder/Twin", true);
    assert_eq!(app.current.as_deref(), Some(source.as_str()));
}
