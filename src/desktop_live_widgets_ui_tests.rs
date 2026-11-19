//! Live Preview widgets through the app's real frames (preview slice):
//! pictures, tables, math, task boxes, embeds and properties drawn in the
//! Write view, their Markdown shown where the caret is, and every edit one
//! undoable step.
use super::*;
use egui::text::{CCursor, CCursorRange};
use egui::{Event, Key, Modifiers};

fn writer(files: &[(&str, &[u8])]) -> (Shell, String) {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let dir = tempfile::tempdir_in(root.join(".test-work")).unwrap();
    for (path, bytes) in files {
        let path = dir.path().join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, bytes).unwrap();
    }
    let mut s = Shell::open(dir, Vec2::new(1280.0, 850.0), 1.0);
    s.app.mode = Mode::Write;
    s.settle();
    let id = s.app.current.clone().unwrap();
    (s, id)
}
fn png(w: u32, h: u32, color: [u8; 4]) -> Vec<u8> {
    let mut raw = Vec::new();
    for _ in 0..h {
        raw.push(0);
        for _ in 0..w {
            raw.extend(color);
        }
    }
    png_bytes(w, h, &raw)
}
fn editor(id: &str) -> egui::Id {
    super::super::link_editor::editor_id(id)
}
fn text(s: &Shell, id: &str) -> String {
    s.app.buffers[id].text.clone()
}
fn select(s: &mut Shell, id: &str, from: usize, to: usize) {
    let mut state = egui::text_edit::TextEditState::load(&s.ctx, editor(id)).unwrap_or_default();
    state.cursor.set_char_range(Some(CCursorRange::two(
        CCursor::new(from),
        CCursor::new(to),
    )));
    state.store(&s.ctx, editor(id));
    s.ctx.memory_mut(|m| m.request_focus(editor(id)));
    s.settle();
}
fn caret(s: &Shell, id: &str) -> (usize, usize) {
    let r = egui::text_edit::TextEditState::load(&s.ctx, editor(id))
        .and_then(|st| st.cursor.char_range())
        .unwrap();
    (r.secondary.index, r.primary.index)
}
fn chars_to(t: &str, marker: &str) -> usize {
    t[..t.find(marker).unwrap()].chars().count()
}
fn press(s: &mut Shell, key: Key, modifiers: Modifiers) {
    s.held = modifiers;
    for pressed in [true, false] {
        s.frame(vec![Event::Key {
            key,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers,
        }]);
    }
    s.held = Modifiers::NONE;
    s.settle();
}
/// Textured meshes drawn this frame other than text: the pictures.
fn pictures(s: &Shell) -> Vec<egui::Rect> {
    fn visit(shape: &egui::Shape, out: &mut Vec<egui::Rect>) {
        match shape {
            egui::Shape::Mesh(mesh) if mesh.texture_id != egui::TextureId::default() => {
                out.push(mesh.calc_bounds());
            }
            egui::Shape::Vec(shapes) => shapes.iter().for_each(|s| visit(s, out)),
            _ => {}
        }
    }
    let mut out = vec![];
    for clipped in &s.output.shapes {
        visit(&clipped.shape, &mut out);
    }
    out
}
fn until(s: &mut Shell, what: &str, done: impl Fn(&Shell) -> bool) {
    let start = std::time::Instant::now();
    while !done(s) {
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "timed out waiting for {what}"
        );
        std::thread::sleep(Duration::from_millis(15));
        s.frame(vec![]);
    }
}
fn has_node(s: &Shell, name: &str) -> bool {
    s.output
        .platform_output
        .accesskit_update
        .as_ref()
        .is_some_and(|u| {
            u.nodes
                .iter()
                .any(|(_, n)| n.label().or(n.value()) == Some(name))
        })
}
/// The note's galley as painted, and where.
fn galley(s: &Shell, note: &str) -> (std::sync::Arc<egui::Galley>, egui::Pos2) {
    fn find(shape: &egui::Shape, note: &str) -> Option<(std::sync::Arc<egui::Galley>, egui::Pos2)> {
        match shape {
            egui::Shape::Text(t) if t.galley.job.text == note => Some((t.galley.clone(), t.pos)),
            egui::Shape::Vec(v) => v.iter().find_map(|s| find(s, note)),
            _ => None,
        }
    }
    s.output
        .shapes
        .iter()
        .find_map(|c| find(&c.shape, note))
        .expect("the note's text is painted")
}
/// The height of the row holding character `at`, and its top on screen.
fn row_at(s: &Shell, note: &str, at: usize) -> (f32, f32) {
    let (g, pos) = galley(s, note);
    let rect = g.pos_from_ccursor(CCursor::new(at));
    (rect.height(), pos.y + rect.top())
}

#[test]
fn a_picture_line_draws_its_picture_until_the_caret_enters_it() {
    let note =
        "# Welcome\n\nBefore the picture.\n\n![A red bar|120](red.png)\n\nAfter the picture.\n";
    let (mut s, id) = writer(&[
        ("Welcome.md", note.as_bytes()),
        ("red.png", &png(60, 30, [220, 20, 20, 255])),
    ]);
    // The caret in the paragraph above: the picture is drawn at its size.
    let above = chars_to(note, "Before") + 3;
    select(&mut s, &id, above, above);
    until(&mut s, "the picture", |s| !pictures(s).is_empty());
    let drawn = pictures(&s);
    assert_eq!(drawn.len(), 1, "{drawn:?}");
    assert_eq!(drawn[0].size(), Vec2::new(120.0, 60.0));
    let line = chars_to(note, "![A");
    let (height, top) = row_at(&s, note, line);
    assert!(
        height >= 60.0,
        "the row keeps the picture's height: {height}"
    );
    assert!(drawn[0].top() >= top && drawn[0].bottom() <= top + height + 0.5);
    // The text is unchanged.
    assert_eq!(text(&s, &id), note);
    // Arrow down twice: into the picture's line, which shows its Markdown.
    press(&mut s, Key::ArrowDown, Modifiers::NONE);
    press(&mut s, Key::ArrowDown, Modifiers::NONE);
    let (at, _) = caret(&s, &id);
    assert!(
        (line..=line + "![A red bar|120](red.png)".len()).contains(&at),
        "{at} {line}"
    );
    assert!(pictures(&s).is_empty(), "the source shows instead");
    let (height, _) = row_at(&s, note, line);
    assert!(height < 40.0, "{height}");
    assert_eq!(text(&s, &id), note);
    // Back up: the picture again.
    press(&mut s, Key::ArrowUp, Modifiers::NONE);
    press(&mut s, Key::ArrowUp, Modifiers::NONE);
    assert_eq!(pictures(&s).len(), 1);
    assert_eq!(text(&s, &id), note);
    // A selection passing over the picture keeps it drawn (selected).
    let after = chars_to(note, "After") + 3;
    select(&mut s, &id, above, after);
    assert_eq!(pictures(&s).len(), 1);
    press(&mut s, Key::A, Modifiers::MAC_CMD | Modifiers::COMMAND);
    assert_eq!(caret(&s, &id), (0, note.chars().count()));
    assert_eq!(pictures(&s).len(), 1, "select all keeps it too");
}

fn type_keys(s: &mut Shell, typed: &str) {
    for c in typed.chars() {
        s.frame(vec![Event::Text(c.to_string())]);
    }
    s.settle();
}
fn undo(s: &mut Shell) {
    press(s, Key::Z, Modifiers::MAC_CMD | Modifiers::COMMAND);
}
/// Press, drag and release the primary button along `path`.
fn drag(s: &mut Shell, path: &[egui::Pos2]) {
    s.frame(vec![Event::PointerMoved(path[0])]);
    s.frame(vec![Event::PointerButton {
        pos: path[0],
        button: egui::PointerButton::Primary,
        pressed: true,
        modifiers: Default::default(),
    }]);
    for at in &path[1..] {
        s.frame(vec![Event::PointerMoved(*at)]);
    }
    let last = *path.last().unwrap();
    s.frame(vec![Event::PointerButton {
        pos: last,
        button: egui::PointerButton::Primary,
        pressed: false,
        modifiers: Default::default(),
    }]);
    s.frame(vec![Event::PointerGone]);
    s.settle();
}

const TABLE: &str = "# Welcome\n\nAbove the table.\n\n| Name | Count |\n| --- | ---: |\n| Apples | 42 |\n| Pears | 7 |\n\nBelow the table.\n";

#[test]
fn a_table_is_a_grid_and_clicking_a_cell_puts_the_caret_in_its_text() {
    let (mut s, id) = writer(&[("Welcome.md", TABLE.as_bytes())]);
    let above = chars_to(TABLE, "Above");
    select(&mut s, &id, above, above);
    // The table's four lines are one row of the grid's height; each cell
    // is a control named by its text.
    let line = chars_to(TABLE, "| Name");
    let (height, _) = row_at(&s, TABLE, line);
    assert!(height > 70.0, "{height}");
    for cell in ["Name", "Count", "Apples", "42", "Pears", "7"] {
        assert!(has_node(&s, cell), "{cell}");
    }
    // Clicking "Pears" puts the caret in that cell's text.
    s.click("Pears");
    let (a, z) = caret(&s, &id);
    let pears = chars_to(TABLE, "Pears");
    assert_eq!(a, z);
    assert!((pears..=pears + 5).contains(&a), "{a} {pears}");
    assert!(s.ctx.memory(|m| m.has_focus(editor(&id))));
    // With the caret inside, the table shows its Markdown, line by line.
    assert!(!has_node(&s, "Pears"));
    let (height, _) = row_at(&s, TABLE, line);
    assert!(height < 40.0, "{height}");
    // Typing goes into that cell.
    type_keys(&mut s, "Z");
    let t = text(&s, &id);
    assert_eq!(t.replace('Z', ""), TABLE);
    assert_eq!(chars_to(&t, "Z"), a, "typed where the caret was");
}

#[test]
fn a_display_formula_shows_typeset_until_the_caret_enters_it() {
    let note = "# Welcome\n\nAbove.\n\n$$\n\\frac{a+b}{2} = x^2\n$$\n\nBelow.\n";
    let (mut s, id) = writer(&[("Welcome.md", note.as_bytes())]);
    let above = chars_to(note, "Above");
    select(&mut s, &id, above, above);
    let label = super::super::math::render("\\frac{a+b}{2} = x^2");
    assert!(
        has_node(&s, label.trim()),
        "the math widget, named by its reading"
    );
    let line = chars_to(note, "$$");
    let (height, _) = row_at(&s, note, line);
    assert!(height > 40.0, "{height}");
    // Clicking it shows the TeX, with the caret inside.
    s.click(label.trim());
    let (a, _) = caret(&s, &id);
    assert_eq!(a, line + 2);
    assert!(!has_node(&s, label.trim()));
    let (height, _) = row_at(&s, note, line);
    assert!(height < 40.0, "{height}");
    assert_eq!(text(&s, &id), note);
}

#[test]
fn a_task_box_toggles_in_one_undoable_step_without_moving_the_caret() {
    let note = "# Welcome\n\nPlans for today.\n\n- [ ] Water the plants\n- [x] Feed the cat\n";
    let (mut s, id) = writer(&[("Welcome.md", note.as_bytes())]);
    let at = chars_to(note, "today");
    select(&mut s, &id, at, at);
    assert!(has_node(&s, "Water the plants") && has_node(&s, "Feed the cat"));
    s.click("Water the plants");
    assert_eq!(
        text(&s, &id),
        note.replace("- [ ] Water", "- [x] Water"),
        "one box ticked"
    );
    assert_eq!(caret(&s, &id), (at, at), "the caret stays");
    assert!(s.ctx.memory(|m| m.has_focus(editor(&id))));
    // ⌘Z restores it in one step; the other box clears the same way.
    undo(&mut s);
    assert_eq!(text(&s, &id), note);
    s.click("Feed the cat");
    assert_eq!(text(&s, &id), note.replace("- [x] Feed", "- [ ] Feed"));
    undo(&mut s);
    assert_eq!(text(&s, &id), note);
}

const PICTURE: &str =
    "# Welcome\n\nBefore the picture.\n\n![[red.png|120]]\n\nAfter the picture.\n";

#[test]
fn typing_above_a_picture_keeps_it_in_place_and_ime_works_beside_it() {
    let (mut s, id) = writer(&[
        ("Welcome.md", PICTURE.as_bytes()),
        ("red.png", &png(60, 30, [220, 20, 20, 255])),
    ]);
    let end = chars_to(PICTURE, "Before the picture.") + "Before the picture.".len();
    select(&mut s, &id, end, end);
    until(&mut s, "the picture", |s| !pictures(s).is_empty());
    let before = pictures(&s);
    type_keys(&mut s, " More");
    assert_eq!(
        text(&s, &id),
        PICTURE.replace("picture.\n\n![[", "picture. More\n\n![[")
    );
    assert_eq!(pictures(&s), before, "drawn in the same place");
    // A new line above moves it down by one line, still drawn.
    press(&mut s, Key::Enter, Modifiers::NONE);
    let moved = pictures(&s);
    assert_eq!(moved.len(), 1);
    assert!(
        moved[0].top() > before[0].top() + 10.0,
        "{moved:?} {before:?}"
    );
    assert_eq!(moved[0].size(), before[0].size());
    // An input method composes in the paragraph below the picture.
    let t = text(&s, &id);
    let after = chars_to(&t, "After");
    select(&mut s, &id, after, after);
    s.frame(vec![
        Event::Ime(egui::ImeEvent::Enabled),
        Event::Ime(egui::ImeEvent::Preedit("か".into())),
    ]);
    s.frame(vec![Event::Ime(egui::ImeEvent::Preedit("かん".into()))]);
    assert_eq!(
        pictures(&s).len(),
        1,
        "composing beside the picture keeps it"
    );
    s.frame(vec![
        Event::Ime(egui::ImeEvent::Commit("漢".into())),
        Event::Ime(egui::ImeEvent::Disabled),
    ]);
    s.settle();
    assert_eq!(text(&s, &id), t.replace("After", "漢After"));
    assert_eq!(caret(&s, &id), (after + 1, after + 1));
    assert_eq!(pictures(&s).len(), 1);
    assert_eq!(pictures(&s)[0], moved[0]);
}

#[test]
fn the_setting_off_and_source_mode_show_plain_text() {
    let (mut s, id) = writer(&[
        ("Welcome.md", PICTURE.as_bytes()),
        ("red.png", &png(60, 30, [220, 20, 20, 255])),
    ]);
    until(&mut s, "the picture", |s| !pictures(s).is_empty());
    let line = chars_to(PICTURE, "![[");
    s.app.notebook_settings.settings.editor.render_widgets = false;
    s.settle();
    assert!(pictures(&s).is_empty());
    let (height, _) = row_at(&s, PICTURE, line);
    assert!(height < 40.0, "{height}");
    s.app.notebook_settings.settings.editor.render_widgets = true;
    s.settle();
    assert_eq!(pictures(&s).len(), 1);
    // Source mode: raw text, no widgets.
    super::super::markdown_style::set_source_mode(&s.ctx, true);
    s.settle();
    assert!(pictures(&s).is_empty());
    super::super::markdown_style::set_source_mode(&s.ctx, false);
    s.settle();
    assert_eq!(pictures(&s).len(), 1);
    assert_eq!(text(&s, &id), PICTURE);
    // The setting is a Writing switch in Settings.
    assert!(!s.app.notebook_settings.settings.editor.render_widgets == false);
}

#[test]
fn dragging_a_pictures_corner_rewrites_its_width_once() {
    let (mut s, id) = writer(&[
        ("Welcome.md", PICTURE.as_bytes()),
        ("red.png", &png(60, 30, [220, 20, 20, 255])),
    ]);
    until(&mut s, "the picture", |s| !pictures(s).is_empty());
    let at = pictures(&s)[0];
    assert_eq!(at.width(), 120.0);
    let handle = s.node("Resize picture");
    let start = handle.center();
    let path: Vec<egui::Pos2> = (0..=8)
        .map(|k| start + Vec2::new(10.0 * k as f32, 5.0 * k as f32))
        .collect();
    drag(&mut s, &path);
    assert_eq!(text(&s, &id), PICTURE.replace("|120]]", "|200]]"));
    until(&mut s, "the wider picture", |s| {
        pictures(s).first().is_some_and(|r| r.width() == 200.0)
    });
    // The caret went below the picture (it had none), which stays drawn;
    // one undoable step goes back to the old width.
    let below = chars_to(PICTURE, "![[") + "![[red.png|200]]".len() + 1;
    assert_eq!(caret(&s, &id), (below, below));
    undo(&mut s);
    assert_eq!(text(&s, &id), PICTURE);
    // Clicking the picture selects its Markdown, which then shows.
    s.settle();
    let pic = pictures(&s)[0];
    s.frame(vec![Event::PointerMoved(pic.center())]);
    for pressed in [true, false] {
        s.frame(vec![Event::PointerButton {
            pos: pic.center(),
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        }]);
    }
    s.settle();
    let start = chars_to(PICTURE, "![[");
    assert_eq!(caret(&s, &id), (start, start + "![[red.png|120]]".len()));
    assert!(pictures(&s).is_empty());
}

#[test]
fn embeds_and_properties_draw_in_place_and_show_their_markdown_on_request() {
    let note = "---\ntitle: Trip\nseason: summer\n---\n# Welcome\n\nBefore.\n\n![[Lake]]\n\n![[Lake#Fishing]]\n\nAfter.\n";
    let lake = "# Lake\n\nA cold, clear lake.\n\n## Fishing\n\nBest at dusk.\n";
    let (mut s, id) = writer(&[
        ("Welcome.md", note.as_bytes()),
        ("Lake.md", lake.as_bytes()),
    ]);
    let before = chars_to(note, "Before");
    select(&mut s, &id, before, before);
    let shown = |s: &Shell, t: &str| s.texts().iter().any(|(x, _)| x == t);
    assert!(shown(&s, "A cold, clear lake."), "the whole note embedded");
    assert!(shown(&s, "Best at dusk."), "the section embedded");
    assert!(shown(&s, "summer"), "the properties card");
    assert!(shown(&s, "Properties"));
    // The first embed's Markdown, on request: the caret goes after it.
    let buttons: Vec<egui::Rect> = s
        .output
        .platform_output
        .accesskit_update
        .as_ref()
        .unwrap()
        .nodes
        .iter()
        .filter(|(_, n)| n.label() == Some("Edit the embed's Markdown"))
        .map(|(_, n)| {
            let b = n.bounds().unwrap();
            egui::Rect::from_min_max(
                egui::pos2(b.x0 as f32, b.y0 as f32),
                egui::pos2(b.x1 as f32, b.y1 as f32),
            )
        })
        .collect();
    assert_eq!(buttons.len(), 2);
    let first = buttons
        .iter()
        .min_by(|a, b| a.top().total_cmp(&b.top()))
        .unwrap();
    s.frame(vec![Event::PointerMoved(first.center())]);
    for pressed in [true, false] {
        s.frame(vec![Event::PointerButton {
            pos: first.center(),
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        }]);
    }
    s.settle();
    let end = chars_to(note, "![[Lake]]") + "![[Lake]]".len();
    assert_eq!(caret(&s, &id), (end, end));
    assert!(!shown(&s, "A cold, clear lake."));
    assert!(shown(&s, "Best at dusk."), "the other embed stays drawn");
    assert_eq!(text(&s, &id), note);
}

#[test]
fn an_inline_formula_is_typeset_in_its_line_until_the_caret_touches_it() {
    let note = "# Welcome\n\nEnergy is $E=mc^2$ here.\n\nNext line.\n";
    let (mut s, id) = writer(&[("Welcome.md", note.as_bytes())]);
    let next = chars_to(note, "Next");
    select(&mut s, &id, next, next);
    assert!(has_node(&s, "Formula E=mc^2"));
    // The words after it are pushed right by the formula's width only.
    let dollar = chars_to(note, "$E");
    let (height, _) = row_at(&s, note, dollar);
    assert!(height < 45.0, "{height}");
    select(&mut s, &id, dollar + 3, dollar + 3);
    assert!(
        !has_node(&s, "Formula E=mc^2"),
        "the TeX shows at the caret"
    );
    select(&mut s, &id, next, next);
    s.click("Formula E=mc^2");
    assert_eq!(caret(&s, &id), (dollar + 1, dollar + 1));
    assert_eq!(text(&s, &id), note);
}

#[test]
fn folds_and_find_keep_working_around_widgets() {
    let note = "# Welcome\n\n## Pictures\n\n![[red.png|120]]\n\n## Other\n\nfind me here\n";
    let (mut s, id) = writer(&[
        ("Welcome.md", note.as_bytes()),
        ("red.png", &png(60, 30, [220, 20, 20, 255])),
    ]);
    let other = chars_to(note, "find");
    select(&mut s, &id, other, other);
    until(&mut s, "the picture", |s| !pictures(s).is_empty());
    // Folding every heading hides the picture; unfolding brings it back.
    let ctx = s.ctx.clone();
    s.app
        .run_fold(&ctx, super::super::write_folds::FoldCommand::All);
    s.settle();
    assert!(super::super::write_folds::has_folds(&s.ctx, &id));
    assert!(pictures(&s).is_empty());
    s.app
        .run_fold(&ctx, super::super::write_folds::FoldCommand::None);
    s.settle();
    assert_eq!(pictures(&s).len(), 1);
    // Find: the current match inside the picture's line selects it, which
    // shows its Markdown; a match elsewhere leaves the picture drawn.
    let pic = chars_to(note, "red.png");
    select(&mut s, &id, pic, pic + 3);
    assert!(pictures(&s).is_empty());
    let other = chars_to(note, "find");
    select(&mut s, &id, other, other + 4);
    assert_eq!(pictures(&s).len(), 1);
    assert_eq!(text(&s, &id), note);
}

#[test]
fn the_second_editor_draws_the_same_widgets_for_its_own_note() {
    let side = "# Side\n\n- [ ] Side task\n\n![[Lake]]\n\nword\n";
    let lake = "# Lake\n\nCold water below.\n";
    let (mut s, _) = writer(&[
        ("Welcome.md", b"# Welcome\n\nMain note.\n"),
        ("Side.md", side.as_bytes()),
        ("Lake.md", lake.as_bytes()),
    ]);
    let side_id = s
        .app
        .snapshot
        .as_ref()
        .unwrap()
        .notes
        .iter()
        .find(|n| n.path == "Side.md")
        .unwrap()
        .id
        .clone();
    super::super::split::open(&s.ctx, &side_id);
    s.settle();
    // The split's own Read / Write switch is the right-most "Write".
    let write = s
        .texts()
        .into_iter()
        .filter(|(t, _)| t == "Write")
        .max_by(|a, b| a.1.left().total_cmp(&b.1.left()))
        .unwrap()
        .1
        .center();
    s.frame(vec![Event::PointerMoved(write)]);
    for pressed in [true, false] {
        s.frame(vec![Event::PointerButton {
            pos: write,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        }]);
    }
    s.settle();
    assert!(has_node(&s, "Split note text"));
    // The embed resolves from the side note; its task box is a check box.
    assert!(s.texts().iter().any(|(t, _)| t == "Cold water below."));
    s.click("Side task");
    assert_eq!(s.app.buffers[&side_id].text, side.replace("- [ ]", "- [x]"));
    let split = super::super::split::editor_id(&side_id);
    assert!(s.ctx.memory(|m| m.has_focus(split)));
    press(&mut s, Key::Z, Modifiers::MAC_CMD | Modifiers::COMMAND);
    assert_eq!(s.app.buffers[&side_id].text, side);
}

#[test]
fn a_base_embed_shows_its_rows_and_a_canvas_embed_offers_to_open_it() {
    let note = "# Welcome\n\nTop.\n\n![[Tasks.base]]\n\n![[Board.canvas]]\n\nEnd.\n";
    let (mut s, id) = writer(&[
        ("Welcome.md", note.as_bytes()),
        ("Alpha.md", b"---\nstatus: open\n---\n# Alpha\n"),
        ("Beta.md", b"---\nstatus: done\n---\n# Beta\n"),
        ("Gamma.md", b"---\nstatus: open\n---\n# Gamma\n"),
        (
            "Tasks.base",
            b"filters:\n  and:\n    - status == \"open\"\nviews:\n  - type: table\n    name: Open\n    order:\n      - file.name\n      - note.status\n",
        ),
        ("Board.canvas", b"{\"nodes\":[],\"edges\":[]}"),
    ]);
    let top = chars_to(note, "Top");
    select(&mut s, &id, top, top);
    until(&mut s, "the embedded base", |s| {
        s.texts().iter().any(|(t, _)| t == "Tasks · Open · 2 notes")
    });
    assert!(s.texts().iter().any(|(t, _)| t == "Board.canvas"));
    s.click("Open canvas");
    assert!(super::super::canvas_view::is_open(&s.ctx));
    assert_eq!(text(&s, &id), note);
}

/// A note with every kind of widget.
const SHOWCASE: &str = "---\ntitle: Trip plan\ntags: [travel, summer]\n---\n# Trip plan\n\nThe budget grows as $c = a^2 + b^2$ when friends join, and $\\frac{1}{2}$ of it is food.\n\n![A ridge|320](ridge.png)\n\n| Day | Miles | Notes |\n| :-- | --: | :-: |\n| Monday | 12 | **long** climb |\n| Tuesday | 7 | rest by the [[Lake]] |\n\n$$\n\\sum_{i=1}^{n} x_i = \\frac{a+b}{2}\n$$\n\n> [!tip] Remember\n> Water before the climb.\n\n- [ ] Book the train\n- [x] Pack the tent\n\n---\n\n```rust\nfn main() {}\n```\n\n![[Lake]]\n\nThe end.\n";

#[test]
#[ignore = "writes review screenshots; set NOTE_LAB_PREVIEW_SHOTS to a folder"]
fn live_preview_review_shots() {
    let Some(out) = std::env::var_os("NOTE_LAB_PREVIEW_SHOTS").map(PathBuf::from) else {
        return;
    };
    fs::create_dir_all(&out).unwrap();
    let mut raw = Vec::new();
    for y in 0..160u32 {
        raw.push(0);
        for x in 0..300u32 {
            raw.extend([(40 + x / 3) as u8, (90 + y / 2) as u8, 170, 255]);
        }
    }
    let ridge = png_bytes(300, 160, &raw);
    let lake = b"# Lake\n\nA cold, clear lake below the ridge.\n\n- Swim at noon\n- Fish at dusk\n";
    let (mut s, id) = writer(&[
        ("Welcome.md", SHOWCASE.as_bytes()),
        ("ridge.png", &ridge),
        ("Lake.md", lake),
    ]);
    until(&mut s, "the picture", |s| !pictures(s).is_empty());
    s.settle();
    s.shoot(&out.join("preview-no-caret.png"));
    let at = chars_to(SHOWCASE, "The budget");
    select(&mut s, &id, at, at);
    s.shoot(&out.join("preview-caret-top.png"));
    let at = chars_to(SHOWCASE, "| Tuesday") + 4;
    select(&mut s, &id, at, at);
    s.shoot(&out.join("preview-caret-table.png"));
    press(
        &mut s,
        Key::ArrowDown,
        Modifiers::MAC_CMD | Modifiers::COMMAND,
    );
    s.shoot(&out.join("preview-end.png"));
    // Up into the code block: the panel stays; the embed shows its Markdown.
    press(&mut s, Key::ArrowUp, Modifiers::NONE);
    press(&mut s, Key::ArrowUp, Modifiers::NONE);
    s.shoot(&out.join("preview-end-embed-source.png"));
    s.app.notebook_settings.settings.editor.render_widgets = false;
    s.settle();
    s.shoot(&out.join("preview-off.png"));
}

#[test]
fn typing_beside_widgets_lays_out_once_per_frame() {
    let mut note = String::from("# Media\n\nAn opening paragraph to type in.\n\n");
    for i in 0..10 {
        note.push_str(&format!("![[pic{}.png|{}]]\n\n", i % 3, 200 + 20 * (i % 4)));
        note.push_str("| Name | Count |\n| --- | ---: |\n| Row | 1 |\n\n");
    }
    let (mut s, id) = writer(&[
        ("Welcome.md", note.as_bytes()),
        ("pic0.png", &png(320, 180, [200, 20, 20, 255])),
        ("pic1.png", &png(320, 180, [20, 200, 20, 255])),
        ("pic2.png", &png(320, 180, [20, 20, 200, 255])),
    ]);
    until(&mut s, "pictures", |s| pictures(s).len() >= 2);
    s.settle();
    let at = chars_to(&note, "type in.") + 8;
    select(&mut s, &id, at, at);
    let before = pictures(&s);
    // Widget sizes are kept by their text: typing above them changes no
    // size and asks for no second pass.
    let mut passes = vec![];
    for _ in 0..20 {
        s.frame(vec![Event::Text("a".into())]);
        passes.push(s.output.platform_output.num_completed_passes);
    }
    assert!(passes.iter().all(|p| *p == 1), "{passes:?}");
    assert!(text(&s, &id).contains(&format!("type in.{}", "a".repeat(20))));
    assert_eq!(pictures(&s).len(), before.len());
}
