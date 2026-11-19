//! Slides slice, end to end through the real app with the `Shell` harness:
//! presenting a note, folding in the Write view, the split editor's writing
//! keys, and the Connections excerpt's glyphs.
use super::*;
use egui::text::{CCursor, CCursorRange};
use egui::{Event, Key, Modifiers};

fn notebook(files: &[(&str, &str)]) -> Shell {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let dir = tempfile::tempdir_in(root.join(".test-work")).unwrap();
    for (path, text) in files {
        fs::write(dir.path().join(path), text).unwrap();
    }
    Shell::open(dir, Vec2::new(1280.0, 850.0), 1.0)
}
fn id_of(s: &Shell, path: &str) -> String {
    s.app
        .snapshot
        .as_ref()
        .unwrap()
        .notes
        .iter()
        .find(|n| n.path == path)
        .unwrap()
        .id
        .clone()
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
/// Run a palette command by typing its name.
fn palette(s: &mut Shell, query: &str) {
    s.frame(vec![key(Key::P, true)]);
    s.settle();
    s.frame(vec![Event::Text(query.into())]);
    s.frame(vec![key(Key::Enter, false)]);
    s.settle();
}
fn presenting(s: &Shell) -> Option<(usize, usize)> {
    super::super::slides::showing(&s.ctx)
}
fn visible(s: &Shell, text: &str) -> bool {
    s.texts().iter().any(|(t, _)| t.contains(text))
}

#[test]
fn a_presentation_shows_each_slide_moves_by_key_and_click_and_ends() {
    let deck = "---\ntags: [talk]\n---\n# Deck\n\nOpening words.\n\n---\n\n## Second\n\nThe middle, with $x_i^2$ and [[Other]].\n\n---\n\nClosing words.\n";
    let mut s = notebook(&[
        ("Welcome.md", deck),
        ("Other.md", "# Other\n\nElsewhere.\n"),
    ]);
    s.app.mode = Mode::Read;
    s.settle();
    palette(&mut s, "start presentation");
    assert_eq!(presenting(&s), Some((0, 3)));
    s.node("Slide 1 of 3");
    assert!(visible(&s, "Opening words."));
    // The slide covers the window: the document bar is gone, and it is
    // drawn larger than the Read view draws it.
    assert!(!s.texts().iter().any(|(t, _)| t == "Graph"));
    assert!(s.ctx.zoom_factor() > 1.2, "{}", s.ctx.zoom_factor());
    press(&mut s, Key::ArrowRight, Modifiers::NONE);
    assert_eq!(presenting(&s), Some((1, 3)));
    s.node("Slide 2 of 3");
    assert!(visible(&s, "middle"));
    assert!(!visible(&s, "Opening words."));
    // End, Home, Space, and the halves of the window.
    press(&mut s, Key::End, Modifiers::NONE);
    assert_eq!(presenting(&s), Some((2, 3)));
    press(&mut s, Key::ArrowRight, Modifiers::NONE);
    assert_eq!(presenting(&s), Some((2, 3)), "the last slide stays");
    press(&mut s, Key::Home, Modifiers::NONE);
    assert_eq!(presenting(&s), Some((0, 3)));
    press(&mut s, Key::Space, Modifiers::NONE);
    assert_eq!(presenting(&s), Some((1, 3)));
    press(&mut s, Key::PageUp, Modifiers::NONE);
    assert_eq!(presenting(&s), Some((0, 3)));
    let tap = |s: &mut Shell, at: egui::Pos2| {
        s.frame(vec![Event::PointerMoved(at)]);
        for pressed in [true, false] {
            s.frame(vec![Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            }]);
        }
        s.settle();
    };
    let screen = s.ctx.screen_rect();
    tap(&mut s, egui::pos2(screen.right() - 40.0, screen.center().y));
    assert_eq!(presenting(&s), Some((1, 3)));
    tap(&mut s, egui::pos2(screen.left() + 40.0, screen.center().y));
    assert_eq!(presenting(&s), Some((0, 3)));
    // Escape ends it and gives the window its zoom back.
    press(&mut s, Key::Escape, Modifiers::NONE);
    assert_eq!(presenting(&s), None);
    s.settle();
    assert_eq!(s.ctx.zoom_factor(), 1.0);
    s.node("Graph");
    // A link on a slide opens its note and ends the presentation.
    palette(&mut s, "start presentation");
    press(&mut s, Key::ArrowRight, Modifiers::NONE);
    s.node("xᵢ²");
    s.click("Other");
    assert_eq!(presenting(&s), None);
    assert_eq!(s.app.current, Some(id_of(&s, "Other.md")));
    s.settle();
    assert_eq!(s.ctx.zoom_factor(), 1.0);
}

// ---------------------------------------------------------------- folding

fn writer(text: &str) -> (Shell, String) {
    let mut s = notebook(&[("Welcome.md", text)]);
    s.app.mode = Mode::Write;
    s.app.editor_focus = true;
    s.settle();
    let id = s.app.current.clone().unwrap();
    (s, id)
}
fn editor(id: &str) -> egui::Id {
    super::super::link_editor::editor_id(id)
}
fn select(s: &mut Shell, id: &str, at: usize) {
    let mut state = egui::text_edit::TextEditState::load(&s.ctx, editor(id)).unwrap_or_default();
    state
        .cursor
        .set_char_range(Some(CCursorRange::one(CCursor::new(at))));
    state.store(&s.ctx, editor(id));
    s.settle();
}
fn chars_to(text: &str, marker: &str) -> usize {
    text[..text.find(marker).unwrap()].chars().count()
}
/// The painted note text: where it is and how it is laid out.
fn galley(s: &Shell, text: &str) -> (egui::Pos2, Arc<egui::Galley>) {
    fn find(shape: &egui::Shape, text: &str) -> Option<(egui::Pos2, Arc<egui::Galley>)> {
        match shape {
            egui::Shape::Text(t) if t.galley.job.text == text => Some((t.pos, t.galley.clone())),
            egui::Shape::Vec(v) => v.iter().find_map(|s| find(s, text)),
            _ => None,
        }
    }
    s.output
        .shapes
        .iter()
        .find_map(|c| find(&c.shape, text))
        .expect("the note text is painted")
}
/// The height of the row holding the first character of `marker`.
fn line_height(s: &Shell, text: &str, marker: &str) -> f32 {
    let (_, g) = galley(s, text);
    g.pos_from_ccursor(CCursor::new(chars_to(text, marker)))
        .height()
}
fn hover_line(s: &mut Shell, text: &str, marker: &str) {
    let (pos, g) = galley(s, text);
    let at = pos
        + g.pos_from_ccursor(CCursor::new(chars_to(text, marker) + 1))
            .center()
            .to_vec2();
    s.frame(vec![Event::PointerMoved(at)]);
    s.frame(vec![]);
}

#[test]
fn folding_a_heading_hides_its_section_until_the_caret_goes_in() {
    let text = "# Notes\n\n## Plans\n\nalpha beta\n- item\n  - nested\n\n## Later\n\nomega\n";
    let (mut s, id) = writer(text);
    assert!(line_height(&s, text, "alpha") > 10.0);
    let gap = |s: &Shell, text: &str| {
        let (_, g) = galley(s, text);
        let plans = g.pos_from_ccursor(CCursor::new(chars_to(text, "## Plans")));
        let later = g.pos_from_ccursor(CCursor::new(chars_to(text, "## Later")));
        later.top() - plans.bottom()
    };
    assert!(gap(&s, text) > 90.0);
    // The chevron shows on hover over the heading line, in the gutter.
    hover_line(&mut s, text, "## Plans");
    let chevron = s.node("Fold Plans");
    let (pos, _) = galley(&s, text);
    assert!(
        chevron.right() <= pos.x,
        "{chevron:?} left of the text at {pos:?}"
    );
    s.click("Fold Plans");
    // The text is unchanged; the section's lines lay out as nothing.
    assert_eq!(s.app.buffers[&id].text, text);
    assert!(super::super::write_folds::has_folds(&s.ctx, &id));
    for hidden in ["alpha", "- item", "  - nested"] {
        assert_eq!(line_height(&s, text, hidden), 0.0, "{hidden:?}");
    }
    assert!(line_height(&s, text, "## Plans") > 10.0);
    assert!(line_height(&s, text, "## Later") > 10.0);
    assert!(line_height(&s, text, "omega") > 10.0);
    // The heading below moved up under the folded one, one blank line on.
    assert!(gap(&s, text) < 30.0, "{}", gap(&s, text));
    // While folded, its chevron and the "…" marker stay without hover.
    s.frame(vec![Event::PointerGone]);
    s.settle();
    s.node("Unfold Plans");
    s.node("Show the folded lines under Plans");
    // Typing in the folded heading keeps it folded.
    let end_of_heading = chars_to(text, "## Plans") + "## Plans".len();
    select(&mut s, &id, end_of_heading);
    s.frame(vec![Event::Text("!".into())]);
    s.settle();
    let typed = text.replace("## Plans", "## Plans!");
    assert_eq!(s.app.buffers[&id].text, typed);
    assert_eq!(line_height(&s, &typed, "alpha"), 0.0);
    // The caret moving into the folded text unfolds it.
    select(&mut s, &id, chars_to(&typed, "beta"));
    assert!(!super::super::write_folds::has_folds(&s.ctx, &id));
    assert!(line_height(&s, &typed, "alpha") > 10.0);
    assert_eq!(s.app.buffers[&id].text, typed);
}

#[test]
fn fold_all_unfold_all_and_the_toggle_shortcut() {
    let text = "# Notes\n\nintro\n\n## One\n\nfirst\n\n## Two\n\nsecond\n- a\n  - b\n";
    let (mut s, id) = writer(text);
    select(&mut s, &id, chars_to(text, "first"));
    palette(&mut s, "fold all headings");
    assert_eq!(s.app.buffers[&id].text, text);
    for hidden in ["intro", "## One", "first", "second", "  - b"] {
        assert_eq!(line_height(&s, text, hidden), 0.0, "{hidden:?}");
    }
    assert!(line_height(&s, text, "# Notes") > 10.0);
    // The caret left the folded text for the end of its folding line, so
    // nothing unfolded.
    let caret = egui::text_edit::TextEditState::load(&s.ctx, editor(&id))
        .and_then(|st| st.cursor.char_range())
        .unwrap();
    assert_eq!(caret.primary.index, "# Notes".len());
    palette(&mut s, "unfold all");
    for shown in ["intro", "## One", "first", "second", "  - b"] {
        assert!(line_height(&s, text, shown) > 10.0, "{shown:?}");
    }
    // ⌥⌘[ toggles the fold at the caret: here, the list item's nested line.
    s.app.editor_focus = true;
    s.settle();
    select(&mut s, &id, chars_to(text, "- a") + 2);
    press(
        &mut s,
        Key::OpenBracket,
        Modifiers::ALT | Modifiers::MAC_CMD | Modifiers::COMMAND,
    );
    assert_eq!(line_height(&s, text, "  - b"), 0.0);
    assert!(line_height(&s, text, "second") > 10.0);
    press(
        &mut s,
        Key::OpenBracket,
        Modifiers::ALT | Modifiers::MAC_CMD | Modifiers::COMMAND,
    );
    assert!(line_height(&s, text, "  - b") > 10.0);
    assert_eq!(s.app.buffers[&id].text, text);
}

#[test]
fn the_current_find_match_inside_a_fold_unfolds_it() {
    let text = "# Notes\n\n## Hidden\n\nneedle here\n\n## After\n\nmore\n";
    let (mut s, id) = writer(text);
    palette(&mut s, "fold all headings");
    assert_eq!(line_height(&s, text, "needle"), 0.0);
    s.frame(vec![key(Key::F, true)]);
    s.settle();
    s.frame(vec![Event::Text("needle".into())]);
    s.frame(vec![key(Key::Enter, false)]);
    s.settle();
    assert!(line_height(&s, text, "needle") > 10.0);
    assert_eq!(s.app.buffers[&id].text, text);
}

// ---------------------------------------------------------------- split

#[test]
fn the_split_editor_has_the_writing_keys() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let dir = tempfile::tempdir_in(root.join(".test-work")).unwrap();
    fs::write(dir.path().join("Welcome.md"), "# Welcome\n\nMain.\n").unwrap();
    let start = "# Side\n\n- one\n- two\n\nword\n";
    fs::write(dir.path().join("Side.md"), start).unwrap();
    let mut s = Shell::open(dir, Vec2::new(1400.0, 850.0), 1.0);
    s.settle();
    let side = id_of(&s, "Side.md");
    super::super::split::open(&s.ctx, &side);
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
    s.click("Split note text");
    let split = super::super::split::editor_id(&side);
    assert!(s.ctx.memory(|m| m.has_focus(split)));
    let put = |s: &mut Shell, from: usize, to: usize| {
        let mut state = egui::text_edit::TextEditState::load(&s.ctx, split).unwrap_or_default();
        state.cursor.set_char_range(Some(CCursorRange::two(
            CCursor::new(from),
            CCursor::new(to),
        )));
        state.store(&s.ctx, split);
        s.settle();
    };
    let text = |s: &Shell| s.app.buffers[&side].text.clone();
    // Return continues the list, as one undoable step of the split editor.
    let at = "# Side\n\n- one\n- two".len();
    put(&mut s, at, at);
    press(&mut s, Key::Enter, Modifiers::NONE);
    assert_eq!(text(&s), "# Side\n\n- one\n- two\n- \n\nword\n");
    press(&mut s, Key::Z, Modifiers::MAC_CMD | Modifiers::COMMAND);
    assert_eq!(text(&s), start);
    // Tab nests the item under the one above; Shift-Tab brings it back.
    put(&mut s, at, at);
    press(&mut s, Key::Tab, Modifiers::NONE);
    assert_eq!(text(&s), "# Side\n\n- one\n\t- two\n\nword\n");
    assert!(
        s.ctx.memory(|m| m.has_focus(split)),
        "Tab stays in the text"
    );
    press(&mut s, Key::Tab, Modifiers::SHIFT);
    assert_eq!(text(&s), start);
    // ⌘B makes the selection strong; a bracket pairs.
    let word = start.find("word").unwrap();
    put(&mut s, word, word + 4);
    press(&mut s, Key::B, Modifiers::MAC_CMD | Modifiers::COMMAND);
    assert_eq!(text(&s), "# Side\n\n- one\n- two\n\n**word**\n");
    let end = text(&s).chars().count() - 1;
    put(&mut s, end, end);
    s.frame(vec![Event::Text("(".into())]);
    s.settle();
    assert_eq!(text(&s), "# Side\n\n- one\n- two\n\n**word**()\n");
    // ⌥⌘↓ adds a caret in this editor only.
    put(&mut s, 0, 0);
    press(
        &mut s,
        Key::ArrowDown,
        Modifiers::ALT | Modifiers::MAC_CMD | Modifiers::COMMAND,
    );
    assert!(super::super::multi::load_in(&s.ctx, &side, split).is_some());
    assert!(super::super::multi::load(&s.ctx, &side).is_none());
}

// ---------------------------------------------------------------- excerpts

#[test]
fn connection_excerpts_have_a_face_for_subscript_letters() {
    let mut s = notebook(&[
        (
            "Welcome.md",
            "# Welcome\n\nThe growth $x_i$ of [[Other]] and $\\mathbb{R}$.\n",
        ),
        ("Other.md", "# Other\n\nBody.\n"),
    ]);
    s.select("Other.md");
    let excerpt = s
        .texts()
        .into_iter()
        .find(|(t, _)| t.contains("xᵢ"))
        .map(|(t, _)| t)
        .expect("the excerpt is in the Connections rail");
    assert!(excerpt.contains("ℝ"), "{excerpt:?}");
    // The font each excerpt glyph is drawn in has a face for it.
    fn fonts_of(shape: &egui::Shape, text: &str, out: &mut Vec<(char, egui::FontId)>) {
        match shape {
            egui::Shape::Text(t) if t.galley.job.text == text => {
                for section in &t.galley.job.sections {
                    for c in text[section.byte_range.clone()].chars() {
                        out.push((c, section.format.font_id.clone()));
                    }
                }
            }
            egui::Shape::Vec(v) => v.iter().for_each(|s| fonts_of(s, text, out)),
            _ => {}
        }
    }
    let mut glyphs = Vec::new();
    for c in &s.output.shapes {
        fonts_of(&c.shape, &excerpt, &mut glyphs);
    }
    let missing: String = s.ctx.fonts(|f| {
        glyphs
            .iter()
            .filter(|(c, font)| !c.is_whitespace() && !f.has_glyph(font, *c))
            .map(|(c, _)| *c)
            .collect()
    });
    let system_faces = cfg!(target_os = "macos")
        && Path::new("/System/Library/Fonts/Geneva.ttf").exists()
        && std::env::var_os("NOTE_LAB_BUILTIN_FONTS").is_none();
    if system_faces {
        assert!(missing.is_empty(), "no face for {missing:?} in {excerpt:?}");
    }
}

#[test]
#[ignore = "writes review screenshots; set NOTE_LAB_SHOTS to an output folder"]
fn render_slides_review_shots() {
    let Some(out) = std::env::var_os("NOTE_LAB_SHOTS").map(PathBuf::from) else {
        return;
    };
    fs::create_dir_all(&out).unwrap();
    let deck = "# Field notes\n\nWhat we learned this season, in three slides.\n\n---\n\n## The growth rule\n\nEach step adds $r_{n+1} = r_n^2 + \\alpha$, where $\\alpha \\le \\frac{1}{2}$.\n\n> [!tip] Keep evidence close\n> Quote the source next to the claim, as in [[Other]].\n\n---\n\n## Next\n\n- Measure again in spring\n- Share the data\n";
    let writing = "# Plans\n\n## This week\n\nDraft the summary and send it.\n- Call the lab\n  - ask about samples\n  - book the room\n- Read two papers\n\n## Later\n\nSomething for next month.\n";
    for (name, ppp) in [("slides", 1.0), ("slides-retina", 2.0)] {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        let dir = tempfile::tempdir_in(root.join(".test-work")).unwrap();
        fs::write(dir.path().join("Welcome.md"), deck).unwrap();
        fs::write(dir.path().join("Other.md"), "# Other\n").unwrap();
        fs::write(dir.path().join("Plans.md"), writing).unwrap();
        let mut s = Shell::open(dir, Vec2::new(1280.0, 800.0), ppp);
        s.app.mode = Mode::Read;
        s.settle();
        palette(&mut s, "start presentation");
        s.shoot(&out.join(format!("{name}-1.png")));
        press(&mut s, Key::ArrowRight, Modifiers::NONE);
        s.shoot(&out.join(format!("{name}-2.png")));
        press(&mut s, Key::Escape, Modifiers::NONE);
        s.select("Plans.md");
        s.app.mode = Mode::Write;
        s.app.editor_focus = true;
        s.settle();
        let id = s.app.current.clone().unwrap();
        select(&mut s, &id, chars_to(writing, "Draft"));
        hover_line(&mut s, writing, "- Call");
        s.shoot(&out.join(format!("{name}-write-hover.png")));
        s.click("Fold Call the lab");
        hover_line(&mut s, writing, "## This week");
        s.shoot(&out.join(format!("{name}-write-folded-item.png")));
        palette(&mut s, "fold all headings");
        s.frame(vec![Event::PointerGone]);
        s.settle();
        s.shoot(&out.join(format!("{name}-write-all-folded.png")));
    }
}
