use note_lab::{
    graph_preferences::{ColorBy, GraphGroup, GraphPreferences, GroupColor, HubLinks, LabelMode},
    Vault,
};
use std::{fs, path::PathBuf};

fn fixture() -> tempfile::TempDir {
    let parent = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(".test-work");
    assert!(parent.parent().unwrap().is_dir());
    fs::create_dir_all(&parent).unwrap();
    tempfile::tempdir_in(parent).unwrap()
}

#[test]
fn view_preferences_survive_reopen_without_changing_notes_or_graph_revision() {
    let dir = fixture();
    fs::write(dir.path().join("A.md"), "# A\n\n[[B]]").unwrap();
    fs::write(dir.path().join("B.md"), "# B\n\nCafé 🌳").unwrap();
    let vault = Vault::open(dir.path()).unwrap();
    let before = vault.snapshot().unwrap();
    let ledger = fs::read(dir.path().join(".note-lab/identities.json")).unwrap();
    let empty = vault.graph_preferences().unwrap();
    assert!(empty.revision.is_none());
    assert!(!dir.path().join(".note-lab/graph-preferences.json").exists());
    let settings = GraphPreferences {
        local: true,
        depth: 3,
        controls: true,
        hide_orphans: true,
        always_labels: true,
        arrows: true,
        folder_colors: false,
        node_scale: 1.7,
        edge_scale: 0.5,
        spacing: 200.0,
        repulsion: 2.4,
        search: "tag:#idea -path:Archive".into(),
        attachments: true,
        unresolved: true,
        groups: vec![
            GraphGroup {
                query: "path:Work".into(),
                color: GroupColor::Teal,
            },
            GraphGroup {
                query: "\"café 🌳\"".into(),
                color: GroupColor::Pink,
            },
        ],
        label_zoom: 0.75,
        size_by_links: false,
        center_force: 0.8,
        link_force: 0.35,
        // Panes slice (version 3).
        incoming: true,
        outgoing: false,
        neighbor_links: false,
        tag_nodes: true,
        // Graph navigation slice (version 4).
        cluster_force: 0.25,
        color_by: ColorBy::Tag,
        hub_links: HubLinks::Dim,
        hub_percent: 7.5,
        hide_cross_links: true,
        focus_hops: 2,
        cluster_view: false,
        minimap: false,
        labels: LabelMode::None,
        // Graph labels slice (version 5).
        label_size: 1.25,
        label_density: 0.8,
    };
    let saved = vault.save_graph_preferences(None, &settings).unwrap();
    let reopened = Vault::open(dir.path()).unwrap();
    let loaded = reopened.graph_preferences().unwrap();
    assert_eq!(loaded.settings, settings);
    assert_eq!(loaded.revision, saved.revision);
    assert_eq!(
        reopened.snapshot().unwrap().graph_revision,
        before.graph_revision
    );
    assert_eq!(
        fs::read(dir.path().join(".note-lab/identities.json")).unwrap(),
        ledger
    );
    for n in before.notes {
        assert_eq!(fs::read_to_string(dir.path().join(n.path)).unwrap(), n.text);
    }
}

#[test]
fn a_second_writer_cannot_overwrite_settings_it_did_not_read() {
    let dir = fixture();
    let one = Vault::open(dir.path()).unwrap();
    let two = Vault::open(dir.path()).unwrap();
    let first = one
        .save_graph_preferences(None, &GraphPreferences::default())
        .unwrap();
    assert!(two
        .save_graph_preferences(None, &GraphPreferences::default())
        .is_err());
    let changed = GraphPreferences {
        arrows: true,
        ..GraphPreferences::default()
    };
    two.save_graph_preferences(first.revision.as_deref(), &changed)
        .unwrap();
    assert!(one
        .save_graph_preferences(first.revision.as_deref(), &GraphPreferences::default())
        .is_err());
    assert_eq!(one.graph_preferences().unwrap().settings, changed);
}

#[test]
fn invalid_future_and_oversized_metadata_remains_untouched() {
    let dir = fixture();
    let vault = Vault::open(dir.path()).unwrap();
    let path = dir.path().join(".note-lab/graph-preferences.json");
    let valid = serde_json::json!({"version":1,"graph":GraphPreferences::default()});
    let mut future = valid.clone();
    future["version"] = 99.into();
    let mut unknown = valid.clone();
    unknown["graph"]["future_choice"] = true.into();
    let mut invalid = valid.clone();
    invalid["graph"]["spacing"] = 0.into();
    for text in [
        "not json".to_string(),
        future.to_string(),
        unknown.to_string(),
        invalid.to_string(),
        " ".repeat(16385),
    ] {
        fs::write(&path, &text).unwrap();
        assert!(vault.graph_preferences().is_err());
        assert!(vault
            .save_graph_preferences(None, &GraphPreferences::default())
            .is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), text);
    }
    for settings in [
        GraphPreferences {
            repulsion: f32::NAN,
            ..GraphPreferences::default()
        },
        GraphPreferences {
            node_scale: f32::INFINITY,
            ..GraphPreferences::default()
        },
        // Panes slice: depths up to 5 are valid (version 3); 6 is not.
        GraphPreferences {
            depth: 6,
            ..GraphPreferences::default()
        },
    ] {
        assert!(vault.save_graph_preferences(None, &settings).is_err());
    }
}

#[cfg(unix)]
#[test]
fn symlink_and_replaced_notebook_paths_never_receive_settings() {
    use std::os::unix::fs::symlink;
    let dir = fixture();
    let root = dir.path().join("Notebook");
    fs::create_dir(&root).unwrap();
    let vault = Vault::open(&root).unwrap();
    let external = dir.path().join("external.json");
    fs::write(&external, "Keep this").unwrap();
    let settings = root.join(".note-lab/graph-preferences.json");
    symlink(&external, &settings).unwrap();
    assert!(vault.graph_preferences().is_err());
    assert!(vault
        .save_graph_preferences(None, &GraphPreferences::default())
        .is_err());
    assert_eq!(fs::read_to_string(external).unwrap(), "Keep this");
    fs::rename(&root, dir.path().join("Moved")).unwrap();
    fs::create_dir(&root).unwrap();
    assert!(vault
        .save_graph_preferences(None, &GraphPreferences::default())
        .is_err());
    assert_eq!(fs::read_dir(&root).unwrap().count(), 0);
    fs::remove_dir(&root).unwrap();
    assert!(vault
        .save_graph_preferences(None, &GraphPreferences::default())
        .is_err());
    assert!(!root.exists());
}

#[test]
fn earlier_files_load_and_choices_without_filters_stay_readable_by_earlier_builds() {
    let dir = fixture();
    let vault = Vault::open(dir.path()).unwrap();
    let path = dir.path().join(".note-lab/graph-preferences.json");
    // Exactly what an earlier build wrote.
    let earlier = "{\n  \"version\": 1,\n  \"graph\": {\n    \"local\": true,\n    \"depth\": 2,\n    \"controls\": true,\n    \"hide_orphans\": true,\n    \"always_labels\": false,\n    \"arrows\": true,\n    \"folder_colors\": true,\n    \"node_scale\": 1.0,\n    \"edge_scale\": 1.0,\n    \"spacing\": 135.0,\n    \"repulsion\": 1.0\n  }\n}\n";
    fs::write(&path, earlier).unwrap();
    let loaded = vault.graph_preferences().unwrap();
    assert!(loaded.settings.local && loaded.settings.hide_orphans && loaded.settings.arrows);
    assert!(loaded.settings.groups.is_empty() && loaded.settings.search.is_empty());
    assert!(loaded.settings.size_by_links);
    // Saving the same choices rewrites the same version 1 bytes.
    let resaved = vault
        .save_graph_preferences(loaded.revision.as_deref(), &loaded.settings)
        .unwrap();
    assert_eq!(fs::read_to_string(&path).unwrap(), earlier);
    // Using a filter moves the file to version 2 ...
    let filtered = GraphPreferences {
        attachments: true,
        groups: vec![GraphGroup {
            query: "tag:#work".into(),
            color: GroupColor::Blue,
        }],
        ..loaded.settings.clone()
    };
    let second = vault
        .save_graph_preferences(resaved.revision.as_deref(), &filtered)
        .unwrap();
    let text = fs::read_to_string(&path).unwrap();
    assert!(text.contains("\"version\": 2") && text.contains("\"color\": \"blue\""));
    assert_eq!(vault.graph_preferences().unwrap().settings, filtered);
    // ... and clearing every version 2 choice moves it back to version 1.
    vault
        .save_graph_preferences(second.revision.as_deref(), &loaded.settings)
        .unwrap();
    assert_eq!(fs::read_to_string(&path).unwrap(), earlier);
    // A version 2 document that is too long or malformed is never written.
    let current = vault.graph_preferences().unwrap();
    let invalid = GraphPreferences {
        search: "x".repeat(5000),
        ..GraphPreferences::default()
    };
    assert!(vault
        .save_graph_preferences(current.revision.as_deref(), &invalid)
        .is_err());
    assert_eq!(fs::read_to_string(&path).unwrap(), earlier);
}

#[test]
fn navigation_choices_save_as_version_four_and_clearing_them_restores_earlier_bytes() {
    let dir = fixture();
    let vault = Vault::open(dir.path()).unwrap();
    let path = dir.path().join(".note-lab/graph-preferences.json");
    let earlier = "{\n  \"version\": 1,\n  \"graph\": {\n    \"local\": false,\n    \"depth\": 1,\n    \"controls\": false,\n    \"hide_orphans\": false,\n    \"always_labels\": false,\n    \"arrows\": false,\n    \"folder_colors\": true,\n    \"node_scale\": 1.0,\n    \"edge_scale\": 1.0,\n    \"spacing\": 135.0,\n    \"repulsion\": 1.0\n  }\n}\n";
    let first = vault
        .save_graph_preferences(None, &GraphPreferences::default())
        .unwrap();
    assert_eq!(fs::read_to_string(&path).unwrap(), earlier);
    let navigation = GraphPreferences {
        hub_links: HubLinks::Hide,
        minimap: false,
        ..GraphPreferences::default()
    };
    let second = vault
        .save_graph_preferences(first.revision.as_deref(), &navigation)
        .unwrap();
    let text = fs::read_to_string(&path).unwrap();
    assert!(text.contains("\"version\": 4"), "{text}");
    assert!(text.contains("\"hub_links\": \"hide\"") && text.contains("\"minimap\": false"));
    assert!(!text.contains("color_by"), "defaults are left out: {text}");
    assert_eq!(vault.graph_preferences().unwrap().settings, navigation);
    // A file from a later build is refused and left as it is (graph labels
    // slice: version 5 exists now, so the later build writes 6).
    let later = text.replace("\"version\": 4", "\"version\": 6");
    fs::write(&path, &later).unwrap();
    assert!(vault.graph_preferences().is_err());
    assert!(vault
        .save_graph_preferences(second.revision.as_deref(), &navigation)
        .is_err());
    assert_eq!(fs::read_to_string(&path).unwrap(), later);
    fs::write(&path, &text).unwrap();
    // Back to the defaults: the earlier bytes again.
    vault
        .save_graph_preferences(second.revision.as_deref(), &GraphPreferences::default())
        .unwrap();
    assert_eq!(fs::read_to_string(&path).unwrap(), earlier);
}

#[test]
fn label_choices_save_as_version_five_and_clearing_them_restores_earlier_bytes() {
    // Graph labels slice: label text size and density.
    let dir = fixture();
    let vault = Vault::open(dir.path()).unwrap();
    let path = dir.path().join(".note-lab/graph-preferences.json");
    let first = vault
        .save_graph_preferences(None, &GraphPreferences::default())
        .unwrap();
    let earlier = fs::read_to_string(&path).unwrap();
    assert!(earlier.contains("\"version\": 1"));
    let labels = GraphPreferences {
        label_size: 1.2,
        label_density: 0.25,
        ..GraphPreferences::default()
    };
    let second = vault
        .save_graph_preferences(first.revision.as_deref(), &labels)
        .unwrap();
    let text = fs::read_to_string(&path).unwrap();
    assert!(text.contains("\"version\": 5"), "{text}");
    assert!(text.contains("\"label_size\": 1.2") && text.contains("\"label_density\": 0.25"));
    assert!(!text.contains("hub_links"), "defaults are left out: {text}");
    assert_eq!(vault.graph_preferences().unwrap().settings, labels);
    // A file from a later build is refused and left as it is.
    let later = text.replace("\"version\": 5", "\"version\": 6");
    fs::write(&path, &later).unwrap();
    assert!(vault.graph_preferences().is_err());
    assert!(vault
        .save_graph_preferences(second.revision.as_deref(), &labels)
        .is_err());
    assert_eq!(fs::read_to_string(&path).unwrap(), later);
    fs::write(&path, &text).unwrap();
    // Back to the defaults: the earlier bytes again.
    vault
        .save_graph_preferences(second.revision.as_deref(), &GraphPreferences::default())
        .unwrap();
    assert_eq!(fs::read_to_string(&path).unwrap(), earlier);
}
