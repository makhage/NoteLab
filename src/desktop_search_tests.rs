//! End-to-end checks for the ⌘K query language (search slice), driving the
//! real window through the `Shell` harness.
use super::*;

fn notebook() -> Shell {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let dir = tempfile::tempdir_in(root.join(".test-work")).unwrap();
    let base = dir.path();
    fs::write(base.join("Welcome.md"), "# Welcome\n\nStart here.\n").unwrap();
    fs::create_dir_all(base.join("Projects")).unwrap();
    fs::write(
        base.join("Projects/Garden.md"),
        "---\ntags: [project]\nstatus: active\n---\n# Garden\n\nPlant #garden/herbs in spring.\n\n## Plants\n\nBasil, mint and apple trees.\nMint keeps spreading.\n\n- [ ] Order seeds\n- [x] Buy a spade\n",
    )
    .unwrap();
    fs::write(
        base.join("Projects/Kitchen.md"),
        "# Kitchen\n\nBasil pesto.\nMint tea with basil.\n\n- [ ] Order more jars\n",
    )
    .unwrap();
    fs::write(
        base.join("Pie.md"),
        "# Apple pie\n\nApples, cinnamon and a little mint.\n",
    )
    .unwrap();
    let mut s = Shell::open(dir, Vec2::new(1280.0, 850.0), 1.0);
    s.settle();
    s
}

/// Open ⌘K and type `query`.
fn search_for(s: &mut Shell, query: &str) {
    s.frame(vec![key(egui::Key::K, true)]);
    s.settle();
    assert!(s.app.search_open);
    s.frame(vec![egui::Event::Text(query.into())]);
    s.settle();
}

fn result_paths(s: &Shell) -> Vec<String> {
    s.app.search_rows.iter().map(|r| r.path.clone()).collect()
}

fn showing(s: &Shell, text: &str) -> bool {
    s.texts().iter().any(|(t, _)| t == text)
}

/// The highlighted pieces of painted text whose whole line is `line`.
fn highlights(s: &Shell, line: &str) -> Vec<String> {
    fn visit(shape: &egui::Shape, line: &str, out: &mut Vec<String>) {
        match shape {
            egui::Shape::Text(t) if t.galley.job.text == line => {
                for section in &t.galley.job.sections {
                    if section.format.background != Color32::TRANSPARENT {
                        out.push(line[section.byte_range.clone()].to_owned());
                    }
                }
            }
            egui::Shape::Vec(v) => v.iter().for_each(|s| visit(s, line, out)),
            _ => {}
        }
    }
    let mut out = Vec::new();
    for clipped in &s.output.shapes {
        visit(&clipped.shape, line, &mut out);
    }
    out
}

#[test]
fn typing_an_operator_query_shows_the_right_notes_and_highlighted_lines() {
    let mut s = notebook();
    search_for(&mut s, "tag:#garden line:(basil mint)");
    assert_eq!(result_paths(&s), ["Projects/Garden.md"]);
    // The row: title, path with the match count, and the matching lines.
    assert!(showing(&s, "Garden"));
    let row = &s.app.search_rows[0];
    let detail = format!("Projects/Garden.md  ·  {} matches", row.count);
    assert!(showing(&s, &detail), "{:?}", s.texts());
    assert!(showing(&s, "Plant #garden/herbs in spring."));
    assert_eq!(
        highlights(&s, "Basil, mint and apple trees."),
        ["Basil", "mint"]
    );
    assert_eq!(
        highlights(&s, "Plant #garden/herbs in spring."),
        ["#garden/herbs"]
    );
    assert!(showing(&s, &format!("1 note · {} matches", row.count)));
    // Plain words still find notes by title, path and text, all of them.
    for _ in 0.."tag:#garden line:(basil mint)".chars().count() {
        s.frame(vec![key(egui::Key::Backspace, false)]);
    }
    s.frame(vec![egui::Event::Text("basil mint".into())]);
    s.settle();
    assert_eq!(
        result_paths(&s),
        ["Projects/Garden.md", "Projects/Kitchen.md"],
        "the note with more matches first"
    );
    s.frame(vec![egui::Event::Text(" -kitchen".into())]);
    s.settle();
    assert_eq!(result_paths(&s), ["Projects/Garden.md"]);
}

#[test]
fn an_unbalanced_parenthesis_explains_itself_under_the_field() {
    let mut s = notebook();
    search_for(&mut s, "line:(apple");
    let error = "Character 6: Missing ) to close this (";
    assert!(showing(&s, error), "{:?}", s.texts());
    assert!(s.app.search_rows.is_empty());
    assert!(!showing(&s, "No matching notes yet. Try a different word."));
    // Return with an error opens nothing.
    let before = s.app.current.clone();
    s.frame(vec![key(egui::Key::Enter, false)]);
    s.settle();
    assert_eq!(s.app.current, before);
    // Closing the group fixes it.
    s.app.search_focus = true;
    s.settle();
    s.frame(vec![egui::Event::Text(" pie)".into())]);
    s.settle();
    assert!(!showing(&s, error));
    assert_eq!(result_paths(&s), ["Pie.md"]);
}

#[test]
fn up_down_and_return_open_the_chosen_result() {
    let mut s = notebook();
    search_for(&mut s, "task-todo:order");
    assert_eq!(
        result_paths(&s),
        ["Projects/Garden.md", "Projects/Kitchen.md"]
    );
    assert_eq!(
        highlights(&s, "- [ ] Order more jars"),
        ["Order"],
        "the task's text is highlighted, not its checkbox"
    );
    s.frame(vec![key(egui::Key::ArrowDown, false)]);
    s.frame(vec![key(egui::Key::ArrowDown, false)]);
    s.frame(vec![key(egui::Key::ArrowUp, false)]);
    s.frame(vec![key(egui::Key::ArrowDown, false)]);
    s.settle();
    s.frame(vec![key(egui::Key::Enter, false)]);
    s.settle();
    assert!(!s.app.search_open);
    let current = s.app.current.clone().unwrap();
    assert_eq!(s.app.buffers[&current].path, "Projects/Kitchen.md");
}

#[test]
fn the_help_lists_operators_and_typing_continues_in_the_field() {
    let mut s = notebook();
    search_for(&mut s, "mint");
    assert!(!showing(&s, "task:  task-todo:  task-done:"));
    s.click("Search syntax");
    assert!(showing(&s, "task:  task-todo:  task-done:"));
    assert!(showing(&s, "[status]  [status:done]"));
    s.frame(vec![egui::Event::Text(" [status]".into())]);
    s.settle();
    assert_eq!(s.app.query, "mint [status]");
    assert_eq!(result_paths(&s), ["Projects/Garden.md"]);
    s.click("Search syntax");
    assert!(!showing(&s, "task:  task-todo:  task-done:"));
}

#[test]
fn bookmark_search_keeps_the_query_text_exactly() {
    let mut s = notebook();
    let query = "tag:#garden \"apple trees\" -[status:done]";
    search_for(&mut s, query);
    assert_eq!(result_paths(&s), ["Projects/Garden.md"]);
    s.click("Bookmark search");
    s.wait_idle();
    let root = s.app.vault.as_ref().unwrap().root().to_path_buf();
    let saved = fs::read_to_string(root.join(".note-lab/bookmarks.json")).unwrap();
    let json: serde_json::Value = serde_json::from_str(&saved).unwrap();
    let queries: Vec<_> = json["bookmarks"]["items"]
        .as_array()
        .unwrap_or_else(|| panic!("{saved}"))
        .iter()
        .filter_map(|b| b.get("query").and_then(|q| q.as_str()))
        .collect();
    assert_eq!(queries, [query], "{saved}");
}

#[test]
fn a_tag_in_the_sidebar_opens_search_for_it() {
    let mut s = notebook();
    s.click("Tags");
    s.settle();
    // Right-click the tag, then choose to search for it.
    let tag = s.node("#garden tag, 1 note").center();
    s.frame(vec![egui::Event::PointerMoved(tag)]);
    for pressed in [true, false] {
        s.frame(vec![egui::Event::PointerButton {
            pos: tag,
            button: egui::PointerButton::Secondary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        }]);
    }
    s.settle();
    s.click("Search notes tagged #garden");
    assert!(s.app.search_open);
    assert_eq!(s.app.query, "tag:#garden");
    assert_eq!(result_paths(&s), ["Projects/Garden.md"]);
    // ⌘-click searches too, and does not open the tag's list.
    s.app.search_open = false;
    s.settle();
    let project = s.node("#project tag, 1 note").center();
    s.frame(vec![egui::Event::PointerMoved(project)]);
    s.held = egui::Modifiers::COMMAND;
    for pressed in [true, false] {
        s.frame(vec![egui::Event::PointerButton {
            pos: project,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::COMMAND,
        }]);
    }
    s.held = egui::Modifiers::NONE;
    s.settle();
    assert!(s.app.search_open);
    assert_eq!(s.app.query, "tag:#project");
    assert_eq!(result_paths(&s), ["Projects/Garden.md"]);
    // A plain click still opens the tag's list of notes.
    s.app.search_open = false;
    s.settle();
    s.click("#project tag, 1 note");
    assert!(!s.app.search_open);
    assert!(s
        .texts()
        .iter()
        .any(|(t, r)| t == "Garden" && r.right() < 260.0));
}

/// Opt-in review renders of the dialog (results, help, error), written
/// to the folder `NOTE_LAB_SHOTS` names, like `render_review_shots`.
#[test]
#[ignore = "writes search screenshots; set NOTE_LAB_SHOTS to an output folder"]
fn render_search_review_shots() {
    let Some(out) = std::env::var_os("NOTE_LAB_SHOTS").map(PathBuf::from) else {
        return;
    };
    fs::create_dir_all(&out).unwrap();
    let mut s = notebook();
    search_for(&mut s, "basil OR tag:#garden");
    s.shoot(&out.join("search-results.png"));
    s.click("Search syntax");
    s.shoot(&out.join("search-help.png"));
    s.click("Search syntax");
    s.frame(vec![egui::Event::Text(" line:(mint".into())]);
    s.settle();
    s.shoot(&out.join("search-error.png"));
    // The smallest window, with the operator list open.
    s.size = Vec2::new(760.0, 520.0);
    s.frame(vec![key(egui::Key::Backspace, false)]);
    for _ in 0..6 {
        s.frame(vec![key(egui::Key::Backspace, false)]);
    }
    s.settle();
    s.click("Search syntax");
    s.shoot(&out.join("search-small-help.png"));
}
