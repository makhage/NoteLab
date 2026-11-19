//! `note-lab-cli` (shell slice): every command on a temporary notebook,
//! through the real executable, with refusals and the JSON output.
use serde_json::Value;
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};
use tempfile::TempDir;

fn notebook(notes: &[(&str, &str)]) -> TempDir {
    let parent = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(".test-work");
    fs::create_dir_all(&parent).unwrap();
    let dir = tempfile::tempdir_in(parent).unwrap();
    for (path, text) in notes {
        let path = dir.path().join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
    dir
}

struct Ran {
    code: i32,
    out: String,
    err: String,
}

fn cli(dir: &Path, args: &[&str]) -> Ran {
    let output = Command::new(env!("CARGO_BIN_EXE_note-lab-cli"))
        .arg("--notebook")
        .arg(dir)
        .args(args)
        .output()
        .unwrap();
    Ran {
        code: output.status.code().unwrap_or(-1),
        out: String::from_utf8(output.stdout).unwrap(),
        err: String::from_utf8(output.stderr).unwrap(),
    }
}

fn ok(dir: &Path, args: &[&str]) -> String {
    let r = cli(dir, args);
    assert_eq!(r.code, 0, "{args:?}: {}", r.err);
    r.out
}

fn json(dir: &Path, args: &[&str]) -> Value {
    let mut all = vec!["--json"];
    all.extend_from_slice(args);
    serde_json::from_str(&ok(dir, &all)).unwrap()
}

fn sample() -> TempDir {
    notebook(&[
        (
            "Plan.md",
            "---\nstatus: draft\ntags: [work]\n---\n# Plan\n\nSee [[Ideas]] and [[Missing note]].\n\n## Steps\n\n- [ ] Write the outline\n- [x] Choose a title\n\n### Later\n\nMore #work/deep words here.\n",
        ),
        (
            "Ideas.md",
            "# Ideas\n\nBack to [[Plan]]. A #garden of thoughts.\n\n- [ ] Plant one\n",
        ),
        ("Loose.md", "# Loose\n\nNobody links here.\n"),
        ("Archive/Old.md", "---\nstatus: done\n---\n# Old\n\nKept.\n"),
        ("picture.png", "not really a picture"),
    ])
}

#[test]
fn reading_commands_print_text_and_json() {
    let dir = sample();
    let d = dir.path();
    let files = ok(d, &["files"]);
    for path in ["Plan.md", "Ideas.md", "Archive/Old.md", "picture.png"] {
        assert!(files.lines().any(|l| l == path), "{path} in {files}");
    }
    let listed = json(d, &["files"]);
    assert_eq!(listed["notes"].as_array().unwrap().len(), 4);
    assert_eq!(listed["files"][0], "picture.png");

    assert!(ok(d, &["read", "plan"]).starts_with("---\nstatus: draft"));
    let read = json(d, &["read", "Archive/Old"]);
    assert_eq!(read["path"], "Archive/Old.md");
    assert_eq!(read["title"], "Old");
    assert!(read["revision"].as_str().unwrap().len() == 64);

    let found = json(d, &["search", "outline"]);
    assert_eq!(found["results"][0]["path"], "Plan.md");
    assert!(ok(d, &["search", "tag:#garden"]).contains("Ideas.md"));

    let back = json(d, &["backlinks", "Plan"]);
    assert_eq!(back[0]["source"], "Ideas.md");
    let links = json(d, &["links", "Plan"]);
    let targets: Vec<&str> = links
        .as_array()
        .unwrap()
        .iter()
        .map(|l| l["target"].as_str().unwrap())
        .collect();
    assert_eq!(targets, ["Ideas", "Missing note"]);
    assert_eq!(links[0]["path"], "Ideas.md");
    assert!(links[1]["path"].is_null());

    let tags = ok(d, &["tags"]);
    for line in ["#work 1", "#work/deep 1", "#garden 1"] {
        assert!(tags.lines().any(|l| l == line), "{line} in {tags}");
    }
    let todo = json(d, &["tasks", "--todo"]);
    assert_eq!(todo.as_array().unwrap().len(), 2);
    let done = ok(d, &["tasks", "--done"]);
    assert_eq!(done, "Plan.md:12: [x] Choose a title\n");

    let props = ok(d, &["properties"]);
    assert!(
        props.contains("status 2") && props.contains("tags 1"),
        "{props}"
    );
    let one = json(d, &["properties", "Plan"]);
    assert_eq!(one["status"], "draft");

    let unresolved = ok(d, &["unresolved"]);
    assert!(
        unresolved.contains("Plan.md:7: Missing note"),
        "{unresolved}"
    );
    let orphans = json(d, &["orphans"]);
    let orphans: Vec<&str> = orphans
        .as_array()
        .unwrap()
        .iter()
        .map(|o| o.as_str().unwrap())
        .collect();
    assert_eq!(orphans, ["Archive/Old.md", "Loose.md"]);

    let outline = ok(d, &["outline", "Plan"]);
    assert_eq!(outline, "# Plan\n  ## Steps\n    ### Later\n");
    let count = json(d, &["wordcount", "Loose"]);
    assert_eq!(count["words"], 5);
}

#[test]
fn writing_commands_go_through_the_guarded_vault() {
    let dir = sample();
    let d = dir.path();
    // create
    let r = cli(d, &["create", "Ideas"]);
    assert_eq!(r.code, 1, "an existing note is never replaced");
    let made = json(d, &["create", "New note", "--content", "# New\n\nHello.\n"]);
    assert_eq!(made["path"], "New note.md");
    assert_eq!(
        fs::read_to_string(d.join("New note.md")).unwrap(),
        "# New\n\nHello.\n"
    );
    // append and prepend (after the properties)
    ok(d, &["append", "Loose", "Added at the end."]);
    assert!(fs::read_to_string(d.join("Loose.md"))
        .unwrap()
        .ends_with("Nobody links here.\nAdded at the end.\n"));
    ok(d, &["prepend", "Archive/Old", "First line."]);
    assert_eq!(
        fs::read_to_string(d.join("Archive/Old.md")).unwrap(),
        "---\nstatus: done\n---\nFirst line.\n# Old\n\nKept.\n"
    );
    // properties
    ok(d, &["property:set", "Plan", "status", "final"]);
    ok(d, &["property:set", "Loose", "owner", "Sam: lead"]);
    let plan = fs::read_to_string(d.join("Plan.md")).unwrap();
    assert!(
        plan.starts_with("---\nstatus: final\ntags: [work]\n---\n"),
        "{plan}"
    );
    assert!(fs::read_to_string(d.join("Loose.md"))
        .unwrap()
        .starts_with("---\nowner: \"Sam: lead\"\n---\n# Loose"));
    ok(d, &["property:remove", "Plan", "tags"]);
    assert!(!fs::read_to_string(d.join("Plan.md"))
        .unwrap()
        .contains("tags:"));
    assert_eq!(cli(d, &["property:remove", "Plan", "nope"]).code, 1);
    assert_eq!(cli(d, &["property:set", "Plan", "bad:key", "v"]).code, 2);
    // rename updates links
    let renamed = json(d, &["rename", "Ideas", "Thoughts"]);
    assert_eq!(renamed["path"], "Thoughts.md");
    assert!(renamed["links_updated"].is_number());
    // The link in Plan still reaches the renamed note.
    assert_eq!(json(d, &["links", "Plan"])[0]["path"], "Thoughts.md");
    // move into a folder
    let moved = json(d, &["move", "Loose", "Archive"]);
    assert_eq!(moved["path"], "Archive/Loose.md");
    assert_eq!(cli(d, &["move", "Plan", "No such folder"]).code, 1);
    // delete goes to the notebook trash, never removed outright
    let gone = json(d, &["delete", "Archive/Loose"]);
    assert!(gone["trash"]
        .as_str()
        .unwrap()
        .starts_with(".note-lab/trash/"));
    assert!(!d.join("Archive/Loose.md").exists());
    assert!(d.join(gone["trash"].as_str().unwrap()).is_file());
}

#[test]
fn daily_notes_follow_the_notebook_settings() {
    let dir = notebook(&[
        ("Journal/2020-01-01.md", "# old day\n"),
        ("Templates/Daily.md", "# {{title}}\n\nPlans:\n"),
    ]);
    let d = dir.path();
    let first = json(d, &["daily"]);
    let path = first["path"].as_str().unwrap().to_owned();
    assert!(path.starts_with("Journal/"), "{path}");
    assert_eq!(first["done"], "Created");
    let stem = path.trim_start_matches("Journal/").trim_end_matches(".md");
    assert_eq!(
        fs::read_to_string(d.join(&path)).unwrap(),
        format!("# {stem}\n\nPlans:\n")
    );
    let again = json(d, &["daily", "--append", "- [ ] Call back"]);
    assert_eq!(again["path"], path.as_str());
    assert!(fs::read_to_string(d.join(&path))
        .unwrap()
        .ends_with("Plans:\n- [ ] Call back\n"));
}

#[test]
fn untrusted_arguments_are_refused() {
    let dir = sample();
    let d = dir.path();
    for args in [
        &["read", "../outside"][..],
        &["read", "/etc/passwd"],
        &["create", "../escape"],
        &["create", "/tmp/escape"],
        &["create", ".note-lab/settings"],
        &["create", "a\\b"],
        &["rename", "Plan", "../Up"],
        &["move", "Plan", "../.."],
        &["read", "Nothing here"],
    ] {
        let r = cli(d, args);
        assert_ne!(r.code, 0, "{args:?}");
        assert!(!r.err.is_empty(), "{args:?}");
    }
    assert!(!d.parent().unwrap().join("escape.md").exists());
    assert!(!d.parent().unwrap().join("Up.md").exists());
    // Usage errors: status 2, with the usage text.
    for args in [
        &["frobnicate"][..],
        &["read"],
        &["read", "Plan", "extra"],
        &["tasks", "--todo", "--done"],
        &["files", "--content", "x"],
        &["search"],
    ] {
        let r = cli(d, args);
        assert_eq!(r.code, 2, "{args:?}: {}", r.err);
        assert!(r.err.contains("Usage:"));
    }
    // A missing folder is refused, and JSON errors are JSON.
    let missing = Command::new(env!("CARGO_BIN_EXE_note-lab-cli"))
        .args(["--json", "--notebook", "/nonexistent/notebook", "files"])
        .output()
        .unwrap();
    assert_eq!(missing.status.code(), Some(1));
    let error: Value = serde_json::from_slice(&missing.stdout).unwrap();
    assert!(error["error"].as_str().unwrap().contains("not a folder"));
    // Note text is bounded: the vault refuses over 2 MiB (through the
    // library, as the system limits the size of a command line).
    let huge = "x".repeat(2 * 1024 * 1024 - 10);
    let out = note_lab::cli::run(
        ["--notebook", d.to_str().unwrap(), "append", "Plan", &huge].map(String::from),
    );
    assert_eq!(out.code, 1, "{}", out.stderr);
    assert!(!fs::read_to_string(d.join("Plan.md"))
        .unwrap()
        .contains("xxxx"));
}
