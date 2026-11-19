//! Heading and search bookmarks: guarded storage beside the notebook.
use note_lab::bookmarks::{Bookmark, Bookmarks};
use note_lab::Vault;
use std::{fs, path::PathBuf};

fn vault() -> (tempfile::TempDir, Vault) {
    let parent = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(".test-work");
    fs::create_dir_all(&parent).unwrap();
    let dir = tempfile::tempdir_in(parent).unwrap();
    fs::write(dir.path().join("Note.md"), "# Note\n\n## Plan\n").unwrap();
    let v = Vault::open(dir.path()).unwrap();
    (dir, v)
}

#[test]
fn bookmarks_round_trip_and_refuse_stale_or_invalid_writes() {
    let (dir, v) = vault();
    let id = v.snapshot().unwrap().notes[0].id.clone();
    let empty = v.bookmarks().unwrap();
    assert!(empty.revision.is_none() && empty.settings.items.is_empty());
    let mut b = Bookmarks::default();
    b.toggle(Bookmark::Heading {
        note_id: id,
        anchor: "plan".into(),
        title: "Plan".into(),
    });
    b.toggle(Bookmark::Search {
        query: "#research".into(),
    });
    let saved = v.save_bookmarks(None, &b).unwrap();
    assert_eq!(v.bookmarks().unwrap().settings, b);
    // A writer holding an old revision cannot overwrite a newer file.
    assert!(v.save_bookmarks(None, &Bookmarks::default()).is_err());
    let mut next = b.clone();
    next.toggle(Bookmark::Search {
        query: "#research".into(),
    });
    let saved2 = v.save_bookmarks(saved.revision.as_deref(), &next).unwrap();
    assert!(v.save_bookmarks(saved.revision.as_deref(), &b).is_err());
    assert_eq!(v.bookmarks().unwrap().revision, saved2.revision);
    // Invalid content is refused, and a corrupt file is reported, not reset.
    let bad = Bookmarks {
        items: vec![Bookmark::Search { query: "  ".into() }],
        ..Default::default()
    };
    assert!(v.save_bookmarks(saved2.revision.as_deref(), &bad).is_err());
    fs::write(dir.path().join(".note-lab/bookmarks.json"), "{not json").unwrap();
    assert!(v.bookmarks().is_err());
}

/// The bookmarks reader of builds before version 2, as they have it: only
/// version 1, only headings and searches, no unknown fields.
mod earlier {
    use serde::Deserialize;
    #[derive(Debug, Deserialize)]
    #[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
    #[allow(dead_code)]
    pub enum Bookmark {
        Heading {
            note_id: String,
            anchor: String,
            title: String,
        },
        Search {
            query: String,
        },
    }
    #[derive(Debug, Deserialize)]
    #[serde(deny_unknown_fields)]
    #[allow(dead_code)]
    pub struct Bookmarks {
        pub items: Vec<Bookmark>,
    }
    #[derive(Debug, Deserialize)]
    #[serde(deny_unknown_fields)]
    pub struct Document {
        pub version: u32,
        pub bookmarks: Bookmarks,
    }
    pub fn read(text: &str) -> Result<Bookmarks, String> {
        let d: Document = serde_json::from_str(text).map_err(|e| e.to_string())?;
        if d.version != 1 {
            return Err("Unsupported bookmarks version".into());
        }
        Ok(d.bookmarks)
    }
}

// Panes slice: version 2 (groups, folders, files, graphs, web pages, titles).
#[test]
fn version_two_bookmarks_load_here_and_earlier_builds_refuse_them_untouched() {
    let (dir, v) = vault();
    let id = v.snapshot().unwrap().notes[0].id.clone();
    let file = dir.path().join(".note-lab/bookmarks.json");
    // Only headings and searches: written as version 1, readable by earlier builds.
    let mut b = Bookmarks::default();
    b.toggle(Bookmark::Search {
        query: "#research".into(),
    });
    let saved = v.save_bookmarks(None, &b).unwrap();
    let text = fs::read_to_string(&file).unwrap();
    assert!(text.contains("\"version\": 1"), "{text}");
    assert_eq!(earlier::read(&text).unwrap().items.len(), 1);
    // A file an earlier build wrote loads here unchanged.
    let old = format!(
        r#"{{"version":1,"bookmarks":{{"items":[{{"kind":"heading","note_id":"{id}","anchor":"plan","title":"Plan"}}]}}}}"#
    );
    fs::write(&file, &old).unwrap();
    let loaded = v.bookmarks().unwrap();
    assert_eq!(loaded.settings.items.len(), 1);
    assert_ne!(loaded.revision, saved.revision);
    // Groups, a folder, a graph, a file, a web page and a title: version 2.
    let mut next = loaded.settings.clone();
    let group = next.add_group("Work", None).unwrap();
    next.toggle(Bookmark::Folder {
        path: "Projects".into(),
    });
    let folder_at = next.items.len() - 1;
    assert!(next.move_item(&[folder_at], &[group[0], 0]));
    next.toggle(Bookmark::Graph {
        query: "tag:#idea".into(),
        local: false,
        note_id: None,
    });
    next.toggle(Bookmark::File {
        path: "Boards/Plan.canvas".into(),
    });
    next.toggle(Bookmark::Url {
        url: "https://example.org/notes".into(),
    });
    let search = Bookmark::Note {
        note_id: id.clone(),
    };
    next.toggle(search.clone());
    assert!(next.set_title(&search, "The note"));
    let saved2 = v.save_bookmarks(loaded.revision.as_deref(), &next).unwrap();
    let text = fs::read_to_string(&file).unwrap();
    assert!(text.contains("\"version\": 2"), "{text}");
    assert_eq!(v.bookmarks().unwrap().settings, next);
    assert_eq!(v.bookmarks().unwrap().revision, saved2.revision);
    // An earlier build refuses the file, so it never writes over it.
    assert!(earlier::read(&text).is_err());
    assert_eq!(fs::read_to_string(&file).unwrap(), text);
    // Back to only version 1 bookmarks: version 1 again.
    let mut plain = Bookmarks::default();
    plain.toggle(Bookmark::Search { query: "x".into() });
    v.save_bookmarks(saved2.revision.as_deref(), &plain)
        .unwrap();
    assert!(earlier::read(&fs::read_to_string(&file).unwrap()).is_ok());
    // A version this build does not know is refused, not reset.
    fs::write(&file, r#"{"version":3,"bookmarks":{"items":[]}}"#).unwrap();
    assert!(v.bookmarks().is_err());
    assert!(fs::read_to_string(&file).unwrap().contains("\"version\":3"));
}

#[test]
fn workspaces_round_trip_and_refuse_stale_writes() {
    use note_lab::workspaces::{Workspace, Workspaces};
    let (_dir, v) = vault();
    let id = v.snapshot().unwrap().notes[0].id.clone();
    let mut all = Workspaces::default();
    all.put(Workspace {
        name: "Desk".into(),
        tabs: vec![id],
        view: "read".into(),
        ..Default::default()
    });
    let saved = v.save_workspaces(None, &all).unwrap();
    assert_eq!(v.workspaces().unwrap().settings, all);
    assert!(v.save_workspaces(None, &Workspaces::default()).is_err());
    v.save_workspaces(saved.revision.as_deref(), &Workspaces::default())
        .unwrap();
    assert!(v.workspaces().unwrap().settings.items.is_empty());
}

#[test]
fn canvases_are_listed_read_and_saved_with_revision_checks() {
    use note_lab::canvas::{Canvas, Node};
    let (dir, v) = vault();
    fs::create_dir(dir.path().join("Boards")).unwrap();
    fs::write(dir.path().join("Boards/Plan.canvas"), "").unwrap();
    fs::create_dir(dir.path().join(".hidden")).unwrap();
    fs::write(dir.path().join(".hidden/x.canvas"), "").unwrap();
    assert_eq!(v.canvases().unwrap(), ["Boards/Plan.canvas"]);
    let (canvas, rev) = v.read_canvas("Boards/Plan.canvas").unwrap();
    assert!(canvas.nodes.is_empty());
    let mut next = canvas.clone();
    next.nodes.push(Node {
        id: "a".into(),
        kind: "text".into(),
        width: 200,
        height: 80,
        text: Some("Hello".into()),
        ..Default::default()
    });
    let rev2 = v
        .save_canvas("Boards/Plan.canvas", Some(&rev), &next)
        .unwrap();
    // A stale writer cannot overwrite; a new canvas cannot replace a file.
    assert!(v
        .save_canvas("Boards/Plan.canvas", Some(&rev), &Canvas::default())
        .is_err());
    assert!(v
        .save_canvas("Boards/Plan.canvas", None, &Canvas::default())
        .is_err());
    assert_eq!(v.read_canvas("Boards/Plan.canvas").unwrap(), (next, rev2));
    v.save_canvas("New.canvas", None, &Canvas::default())
        .unwrap();
    assert!(v
        .save_canvas("Missing/New.canvas", None, &Canvas::default())
        .is_err());
    assert!(v
        .save_canvas("../Out.canvas", None, &Canvas::default())
        .is_err());
    assert!(v.save_canvas("Note.md", None, &Canvas::default()).is_err());
}
