//! Graph navigation slice: review shots of a large, densely linked notebook.
use super::*;

use egui::Color32;

/// The atlas notebook to copy (from `make_atlas.py`), when set.
fn atlas_fixture() -> Option<PathBuf> {
    std::env::var_os("NOTE_LAB_ATLAS").map(PathBuf::from)
}

fn copy_of(fixture: &Path) -> tempfile::TempDir {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(".test-work");
    let dir = tempfile::tempdir_in(root).unwrap();
    copy_tree(fixture, dir.path());
    dir
}

/// Let the layout settle (it stops on its own), then the camera.
fn settle_layout(s: &mut Shell) {
    let start = std::time::Instant::now();
    s.frame(vec![]);
    while s.app.graph_canvas.arranging() && start.elapsed() < Duration::from_secs(60) {
        std::thread::sleep(Duration::from_millis(30));
        s.frame(vec![]);
    }
    for _ in 0..40 {
        s.frame(vec![]);
    }
}

/// The graph paper's bounds.
fn paper(s: &Shell) -> egui::Rect {
    s.output
        .shapes
        .iter()
        .find_map(|c| match &c.shape {
            egui::Shape::Vec(v) => v.iter().find_map(|s| match s {
                egui::Shape::Rect(r) if r.fill == theme::canvas() => Some(r.rect),
                _ => None,
            }),
            _ => None,
        })
        .expect("graph paper")
}

/// Zoom about the middle of the paper, as a pinch does.
fn pinch(s: &mut Shell, factor: f32) {
    let at = paper(s).center();
    s.frame(vec![egui::Event::PointerMoved(at)]);
    s.frame(vec![egui::Event::Zoom(factor)]);
    s.frame(vec![egui::Event::PointerGone]);
    for _ in 0..6 {
        s.frame(vec![]);
    }
}

/// A deterministic notebook shaped like the atlas: 515 notes in a dozen
/// top-level folders (three with subfolders), a map of content per folder
/// linking every note in it, a welcome note linking every map, dense links
/// inside folders and fewer across, aliases, and unresolved links.
fn atlas_like() -> tempfile::TempDir {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(".test-work");
    let dir = tempfile::tempdir_in(root).unwrap();
    let folders: [(&str, &[&str], usize); 10] = [
        ("Field Logs", &[], 145),
        (
            "Surveying",
            &["Geodesy", "Positioning", "Measurement", "Mapping"],
            108,
        ),
        ("Projects", &["Bridge", "Dam", "Tunnel", "Harbour"], 84),
        (
            "Engineering",
            &["Structural", "Geotechnical", "Hydraulics"],
            80,
        ),
        ("People", &[], 24),
        ("Instruments", &[], 24),
        ("Standards", &[], 18),
        ("Mathematics", &[], 11),
        ("Worked Examples", &[], 9),
        ("Templates", &[], 1),
    ];
    let mut seed = 0x9e37_79b9_7f4a_7c15u64;
    let mut next = move |n: usize| {
        seed = seed
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        ((seed >> 33) as usize) % n.max(1)
    };
    // (folder, path, title, top-level folder index)
    let mut notes: Vec<(String, String, usize)> = Vec::new();
    for (f, (top, subs, count)) in folders.iter().enumerate() {
        for k in 0..*count {
            let (folder, stem) = if subs.is_empty() {
                (top.to_string(), top.trim_end_matches('s').to_string())
            } else {
                let sub = subs[k % subs.len()];
                (format!("{top}/{sub}"), sub.to_string())
            };
            let title = if folder == "Surveying/Geodesy" && k == 0 {
                "Geoid Undulation".to_string()
            } else {
                format!("{stem} {k:03}")
            };
            notes.push((folder, title, f));
        }
    }
    let all = notes.len();
    let mut texts: Vec<String> = Vec::new();
    for (i, (_, title, f)) in notes.iter().enumerate() {
        let members: Vec<usize> = (0..all).filter(|&j| notes[j].2 == *f).collect();
        let mut links = Vec::new();
        for _ in 0..6 {
            let j = members[next(members.len())];
            if j != i {
                links.push(notes[j].1.clone());
            }
        }
        for _ in 0..2 {
            let j = next(all);
            if j != i {
                links.push(notes[j].1.clone());
            }
        }
        if i % 19 == 0 {
            links.push(format!("Missing topic {}", i / 19));
        }
        links.push(format!("{} map", folders[*f].0));
        let alias = if title == "Geoid Undulation" {
            "aliases:\n  - N value\n"
        } else {
            ""
        };
        let body: Vec<String> = links.iter().map(|l| format!("[[{l}]]")).collect();
        texts.push(format!(
            "---\ntags:\n  - {}\n{alias}---\n\n# {title}\n\n{}\n",
            folders[*f].0.to_lowercase().replace(' ', "-"),
            body.join(" ")
        ));
    }
    for ((folder, title, _), text) in notes.iter().zip(&texts) {
        let path = dir.path().join(folder).join(format!("{title}.md"));
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
    fs::create_dir_all(dir.path().join("00 Maps")).unwrap();
    let mut maps = Vec::new();
    for (f, (top, _, _)) in folders.iter().enumerate() {
        let members: Vec<String> = notes
            .iter()
            .filter(|n| n.2 == f)
            .map(|n| format!("- [[{}]]", n.1))
            .collect();
        fs::write(
            dir.path().join("00 Maps").join(format!("{top} map.md")),
            format!("# {top} map\n\n{}\n", members.join("\n")),
        )
        .unwrap();
        maps.push(format!("- [[{top} map]]"));
    }
    fs::write(
        dir.path().join("Welcome.md"),
        format!("# Welcome\n\n{}\n", maps.join("\n")),
    )
    .unwrap();
    dir
}

fn open_atlas() -> Shell {
    let mut s = Shell::open(atlas_like(), Vec2::new(1280.0, 850.0), 1.0);
    s.app.mode = Mode::Map;
    settle_layout(&mut s);
    s
}
fn press(s: &mut Shell, at: egui::Pos2, pressed: bool) {
    let modifiers = s.held;
    s.frame(vec![egui::Event::PointerButton {
        pos: at,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers,
    }]);
}
fn click_at(s: &mut Shell, at: egui::Pos2) {
    s.frame(vec![egui::Event::PointerMoved(at)]);
    press(s, at, true);
    press(s, at, false);
}
fn type_text(s: &mut Shell, text: &str) {
    s.frame(vec![egui::Event::Text(text.into())]);
    for _ in 0..3 {
        s.frame(vec![]);
    }
}
fn at_note(s: &Shell, title: &str) -> egui::Pos2 {
    paper(s).center() + s.app.graph_canvas.offset_of(title).unwrap()
}
/// Text painted on the graph paper.
fn painted(s: &Shell, text: &str) -> bool {
    let paper = paper(s);
    s.texts()
        .iter()
        .any(|(t, r)| t == text && paper.contains_rect(*r))
}
/// The fill of the mark drawn at `at` (not the paper rim or a halo).
fn fill_at(s: &Shell, at: egui::Pos2) -> Option<Color32> {
    fn visit(shape: &egui::Shape, at: egui::Pos2, out: &mut Option<(f32, Color32)>) {
        match shape {
            egui::Shape::Circle(c)
                if (c.center - at).length() < 0.6
                    && c.fill != theme::canvas()
                    && c.fill != Color32::TRANSPARENT =>
            {
                if out.is_none_or(|(r, _)| c.radius < r) {
                    *out = Some((c.radius, c.fill));
                }
            }
            egui::Shape::Vec(v) => v.iter().for_each(|s| visit(s, at, out)),
            _ => {}
        }
    }
    let mut out = None;
    for c in &s.output.shapes {
        visit(&c.shape, at, &mut out);
    }
    out.map(|(_, c)| c)
}
/// How far a colour is from the paper (0 = paper).
fn strength(c: Color32) -> u32 {
    let p = theme::canvas();
    (i32::from(c.r()) - i32::from(p.r())).unsigned_abs()
        + (i32::from(c.g()) - i32::from(p.g())).unsigned_abs()
        + (i32::from(c.b()) - i32::from(p.b())).unsigned_abs()
}
fn graph_label(s: &Shell) -> String {
    s.output
        .platform_output
        .accesskit_update
        .as_ref()
        .unwrap()
        .nodes
        .iter()
        .find(|(_, n)| n.role() == egui::accesskit::Role::GraphicsDocument)
        .and_then(|(_, n)| n.label().map(str::to_owned))
        .expect("the graph is drawn")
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
/// Cluster view off, so single notes show.
fn notes_view(s: &mut Shell) {
    if s.app.graph_canvas.clusters_shown() {
        s.click("Clusters");
    }
    for _ in 0..30 {
        s.frame(vec![]);
    }
    assert!(!s.app.graph_canvas.clusters_shown());
}
/// A quiet spot on the paper, away from the notes (graph labels slice: in
/// the header's empty middle, since a lock's neighbour list now fills the
/// left side).
fn away(s: &Shell) -> egui::Pos2 {
    let p = paper(s);
    egui::pos2(p.center().x + 40.0, p.top() + 52.0)
}

#[test]
fn find_goes_to_a_note_by_name_or_alias_selects_it_and_centres_it() {
    let mut s = open_atlas();
    assert!(
        s.app.graph_canvas.clusters_shown(),
        "a notebook of 515 notes opens in cluster view"
    );
    // ⌘F in the graph puts the keyboard in the find field.
    s.frame(vec![key(egui::Key::F, true)]);
    s.frame(vec![]);
    type_text(&mut s, "N value");
    s.node("Go to Geoid Undulation");
    for _ in 0.."N value".len() {
        s.frame(vec![key(egui::Key::Backspace, false)]);
    }
    type_text(&mut s, "Geoid");
    // The suggestion is listed and every other note fades.
    s.node("Go to Geoid Undulation");
    assert_eq!(s.app.graph_canvas.find_faded(), 514);
    s.frame(vec![key(egui::Key::Enter, false)]);
    for _ in 0..40 {
        s.frame(vec![]);
    }
    let id = id_of(&s, "Surveying/Geodesy/Geoid Undulation.md");
    assert_eq!(s.app.current.as_deref(), Some(id.as_str()), "selected");
    assert_eq!(
        s.app.graph_canvas.locked().as_deref(),
        Some("Geoid Undulation")
    );
    assert!(
        s.app
            .graph_canvas
            .open_clusters()
            .contains(&"Surveying".to_owned()),
        "its cluster opened"
    );
    let at = at_note(&s, "Geoid Undulation");
    let view = s.app.graph_canvas.view_rect();
    assert!(
        at.distance(view.center()) < 24.0,
        "centred: {at:?} vs {:?}",
        view.center()
    );
    assert!(s.app.graph_canvas.label_painted("Geoid Undulation"));
    assert_eq!(s.app.graph_canvas.find_faded(), 0, "find is cleared");
    // An operator switches to the query language: notes that match stay.
    let field = s.text(crate::desktop::graph_view::nav_hint());
    click_at(&mut s, field.center());
    type_text(&mut s, "tag:#mathematics");
    assert!(painted(&s, "11 notes match"));
    assert_eq!(s.app.graph_canvas.find_faded(), 504);
}

#[test]
fn a_click_locks_the_neighbourhood_lit_and_labelled_after_the_pointer_leaves() {
    let mut s = open_atlas();
    notes_view(&mut s);
    let target = "Geodesy 004";
    let at = at_note(&s, target);
    click_at(&mut s, at);
    for _ in 0..12 {
        s.frame(vec![egui::Event::PointerMoved(away(&s))]);
    }
    assert_eq!(s.app.graph_canvas.locked().as_deref(), Some(target));
    let lit = s.app.graph_canvas.lit_titles();
    assert!(lit.len() >= 5, "{lit:?}");
    // Labels on Auto: every note of the locked neighbourhood is labelled.
    for title in &lit {
        assert!(
            s.app.graph_canvas.label_painted(title),
            "{title} is labelled"
        );
    }
    assert!(graph_label(&s).contains(&format!("Locked on {target}")));
    // The neighbourhood stays at full strength, everything else is dimmed.
    let neighbour = lit.iter().find(|t| *t != target).unwrap();
    let outside = ["Field Log 100", "People 010", "Standard 005"]
        .into_iter()
        .find(|t| !lit.iter().any(|l| l == t))
        .unwrap();
    let lit_fill = fill_at(&s, at_note(&s, neighbour)).unwrap();
    assert_eq!(
        Some(lit_fill),
        s.app.graph_canvas.full_color(neighbour),
        "{neighbour} stays lit"
    );
    let dim = fill_at(&s, at_note(&s, outside)).unwrap();
    assert!(
        strength(dim) * 3 < strength(s.app.graph_canvas.full_color(outside).unwrap()),
        "{outside} is dimmed"
    );
    // Tab steps through the neighbourhood; Escape unlocks.
    s.frame(vec![key(egui::Key::Tab, false)]);
    s.frame(vec![]);
    let cursor = s.app.graph_canvas.lock_cursor().unwrap();
    assert_ne!(cursor, target, "the keyboard moved within the lock");
    // The arrow keys step to a lit note in their direction (or follow a
    // link past the neighbourhood's edge, which moves the lock).
    let before = (
        s.app.graph_canvas.locked(),
        s.app.graph_canvas.lock_cursor(),
    );
    let moved = [
        egui::Key::ArrowRight,
        egui::Key::ArrowLeft,
        egui::Key::ArrowDown,
        egui::Key::ArrowUp,
    ]
    .into_iter()
    .any(|k| {
        s.frame(vec![key(k, false)]);
        s.frame(vec![]);
        (
            s.app.graph_canvas.locked(),
            s.app.graph_canvas.lock_cursor(),
        ) != before
    });
    assert!(moved, "an arrow key stepped");
    assert!(
        s.app.graph_canvas.locked().is_some(),
        "arrows keep the lock"
    );
    s.frame(vec![key(egui::Key::Escape, false)]);
    s.frame(vec![]);
    assert_eq!(s.app.graph_canvas.locked(), None);
    // A click on empty paper unlocks too.
    let at = at_note(&s, target);
    click_at(&mut s, at);
    assert!(s.app.graph_canvas.locked().is_some());
    let empty = away(&s);
    click_at(&mut s, empty);
    assert_eq!(s.app.graph_canvas.locked(), None);
}

#[test]
fn a_double_click_locks_and_frames_the_neighbourhood_and_command_click_opens() {
    let mut s = open_atlas();
    notes_view(&mut s);
    let target = "Mathematic 003";
    let before = s.app.graph_canvas.camera();
    let at = at_note(&s, target);
    s.frame(vec![egui::Event::PointerMoved(at)]);
    for _ in 0..2 {
        press(&mut s, at, true);
        press(&mut s, at, false);
    }
    assert_eq!(s.app.mode, Mode::Map, "a double-click no longer opens");
    for _ in 0..40 {
        s.frame(vec![egui::Event::PointerMoved(away(&s))]);
    }
    assert_eq!(s.app.graph_canvas.locked().as_deref(), Some(target));
    let after = s.app.graph_canvas.camera();
    assert!(
        (after.1 - before.1).abs() > before.1 * 0.05 || (after.0 - before.0).length() > 20.0,
        "the camera moved: {before:?} -> {after:?}"
    );
    // The whole neighbourhood is in view, labelled.
    let paper = paper(&s);
    for title in s.app.graph_canvas.lit_titles() {
        assert!(paper.contains(at_note(&s, &title)), "{title} in view");
        assert!(s.app.graph_canvas.label_painted(&title), "{title} labelled");
    }
    // ⌘-click opens the note.
    let other = "Mathematic 005";
    let at = at_note(&s, other);
    s.held = egui::Modifiers::COMMAND;
    click_at(&mut s, at);
    s.held = egui::Modifiers::NONE;
    s.settle();
    assert_eq!(s.app.mode, Mode::Read);
    let id = id_of(&s, "Mathematics/Mathematic 005.md");
    assert_eq!(s.app.current.as_deref(), Some(id.as_str()));
}

#[test]
fn the_clusters_toggle_shows_bubbles_with_counts_and_a_click_opens_one() {
    let mut s = open_atlas();
    assert!(s.app.graph_canvas.clusters_shown());
    assert!(graph_label(&s).contains("Cluster view: 12 clusters."));
    for (name, count) in [("Field Logs", 145), ("Surveying", 108), ("00 Maps", 10)] {
        s.node(&format!("{name}, {count} notes"));
        assert!(painted(&s, &format!("{count} notes")), "{name}'s count");
    }
    assert!(painted(&s, "Field Logs"));
    // Clicking a bubble opens it in place; the others stay closed.
    s.click("Surveying, 108 notes");
    assert_eq!(s.app.graph_canvas.open_clusters(), vec!["Surveying"]);
    s.node("Close Surveying");
    s.node("Field Logs, 145 notes");
    let at = at_note(&s, "Geoid Undulation");
    for _ in 0..4 {
        s.frame(vec![egui::Event::PointerMoved(at)]);
    }
    assert!(
        s.app.graph_canvas.label_painted("Geoid Undulation"),
        "its notes show"
    );
    // Its name closes it again.
    s.frame(vec![egui::Event::PointerGone]);
    s.click("Close Surveying");
    assert!(s.app.graph_canvas.open_clusters().is_empty());
    // A double-click on a bubble opens it and zooms in.
    let before = s.app.graph_canvas.camera().1;
    let bubble = s.node("People, 24 notes").center();
    s.frame(vec![egui::Event::PointerMoved(bubble)]);
    for _ in 0..2 {
        press(&mut s, bubble, true);
        press(&mut s, bubble, false);
    }
    for _ in 0..40 {
        s.frame(vec![]);
    }
    assert_eq!(s.app.graph_canvas.open_clusters(), vec!["People"]);
    assert!(s.app.graph_canvas.camera().1 > before * 1.5, "zoomed in");
    // The toggle turns cluster view off.
    s.click("Clusters");
    assert!(!s.app.graph_canvas.clusters_shown());
}

#[test]
fn dragging_the_minimap_pans_the_view() {
    let mut s = open_atlas();
    notes_view(&mut s);
    let map = s.node("Minimap: press or drag to move the view");
    let (before, zoom) = s.app.graph_canvas.camera();
    let start = map.center();
    let end = map.left_top() + Vec2::new(14.0, 12.0);
    s.frame(vec![egui::Event::PointerMoved(start)]);
    press(&mut s, start, true);
    for k in 1..=6 {
        let p = start + (end - start) * (k as f32 / 6.0);
        s.frame(vec![egui::Event::PointerMoved(p)]);
    }
    press(&mut s, end, false);
    s.frame(vec![egui::Event::PointerGone]);
    let (after, still) = s.app.graph_canvas.camera();
    assert_eq!(zoom, still, "dragging the minimap only pans");
    // Towards the top left of the layout: the picture moves right and down.
    assert!(
        after.x > before.x + 40.0 && after.y > before.y + 20.0,
        "{before:?} -> {after:?}"
    );
    // And it stays there (the fit no longer pulls it back).
    for _ in 0..10 {
        s.frame(vec![]);
    }
    assert_eq!(s.app.graph_canvas.camera().0, after);
}

#[test]
fn clicking_a_legend_item_isolates_a_folder() {
    let mut s = open_atlas();
    notes_view(&mut s);
    assert_eq!(s.app.graph_canvas.isolated_count(), 515);
    s.click("Show only Mathematics");
    assert_eq!(
        s.app.graph_canvas.isolated_count(),
        11,
        "only the folder's notes stay"
    );
    for _ in 0..40 {
        s.frame(vec![]);
    }
    assert!(s.app.graph_canvas.label_painted("Mathematic 003"));
    assert!(!s.app.graph_canvas.label_painted("Field Log 100"));
    s.click("Show only Mathematics");
    assert_eq!(s.app.graph_canvas.isolated_count(), 515);
}

/// Opt-in review renders of the graph on the atlas notebook, in light and
/// dark, wide and small. Set NOTE_LAB_GRAPH_SHOTS (output folder) and
/// NOTE_LAB_ATLAS (the generated notebook).
#[test]
#[ignore = "writes review screenshots; set NOTE_LAB_GRAPH_SHOTS and NOTE_LAB_ATLAS"]
fn render_atlas_graph_shots() {
    let (Some(out), Some(fixture)) = (
        std::env::var_os("NOTE_LAB_GRAPH_SHOTS").map(PathBuf::from),
        atlas_fixture(),
    ) else {
        return;
    };
    fs::create_dir_all(&out).unwrap();
    for (name, size, ppp) in [
        ("wide", Vec2::new(1280.0, 850.0), 1.0),
        ("small", Vec2::new(760.0, 520.0), 2.0),
    ] {
        for dark in [false, true] {
            let tone = if dark { "dark" } else { "light" };
            let mut s = Shell::open(copy_of(&fixture), size, ppp);
            if dark {
                s.ctx.set_theme(egui::Theme::Dark);
            }
            s.app.mode = Mode::Map;
            let start = std::time::Instant::now();
            settle_layout(&mut s);
            eprintln!(
                "ATLAS_SETTLE {name} {tone} {:.2}s",
                start.elapsed().as_secs_f64()
            );
            let shoot = |s: &mut Shell, what: &str| {
                s.shoot(&out.join(format!("{name}-{tone}-{what}.png")));
            };
            // Cluster view, the overview a large notebook opens with.
            shoot(&mut s, "clusters");
            if let Some(at) = s
                .output
                .platform_output
                .accesskit_update
                .as_ref()
                .unwrap()
                .nodes
                .iter()
                .find(|(_, n)| n.label().is_some_and(|l| l.starts_with("Surveying, ")))
                .map(|(_, n)| n.label().unwrap().to_owned())
            {
                s.click(&at);
                for _ in 0..20 {
                    s.frame(vec![]);
                }
                shoot(&mut s, "clusters-one-open");
                s.click("Close Surveying");
            }
            // The same views as before: all notes at fit, 2× and 4×.
            notes_view(&mut s);
            shoot(&mut s, "fit");
            let title = s.app.graph_canvas.busiest().unwrap();
            let at = at_note(&s, &title);
            for _ in 0..20 {
                s.frame(vec![egui::Event::PointerMoved(at)]);
            }
            shoot(&mut s, "hover-hub");
            // A click locks; the pointer leaves; the lock stays.
            click_at(&mut s, at);
            for _ in 0..20 {
                s.frame(vec![egui::Event::PointerMoved(away(&s))]);
            }
            shoot(&mut s, "click-then-away");
            s.frame(vec![key(egui::Key::Escape, false)]);
            // A double-click looks closer at a smaller neighbourhood.
            let at = at_note(&s, "Geoid Undulation");
            s.frame(vec![egui::Event::PointerMoved(at)]);
            for _ in 0..2 {
                press(&mut s, at, true);
                press(&mut s, at, false);
            }
            for _ in 0..30 {
                s.frame(vec![egui::Event::PointerMoved(away(&s))]);
            }
            shoot(&mut s, "double-click-then-away");
            s.click("2 hops");
            for _ in 0..10 {
                s.frame(vec![]);
            }
            shoot(&mut s, "focus-2-hops");
            s.click("Unlock");
            s.click("Fit");
            s.frame(vec![egui::Event::PointerMoved(away(&s))]);
            for _ in 0..30 {
                s.frame(vec![]);
            }
            pinch(&mut s, 2.0);
            shoot(&mut s, "zoom2");
            pinch(&mut s, 2.0);
            shoot(&mut s, "zoom4");
            s.click("Fit");
            for _ in 0..30 {
                s.frame(vec![]);
            }
            // Find: typing fades the rest and lists suggestions.
            let field = s.text(crate::desktop::graph_view::nav_hint());
            click_at(&mut s, field.center());
            type_text(&mut s, "Least");
            shoot(&mut s, "find");
            s.frame(vec![key(egui::Key::Enter, false)]);
            for _ in 0..30 {
                s.frame(vec![egui::Event::PointerMoved(away(&s))]);
            }
            shoot(&mut s, "find-chosen");
        }
    }
}

/// Opt-in frame times on the atlas: whole app frames (graph included) in
/// the overview, with a hub locked, looking closer, in cluster view and
/// with find fading. Set NOTE_LAB_ATLAS.
#[test]
#[ignore = "opt-in frame profile; set NOTE_LAB_ATLAS to the atlas notebook"]
fn profile_atlas_frames() {
    let Some(fixture) = atlas_fixture() else {
        return;
    };
    let mut s = Shell::open(copy_of(&fixture), Vec2::new(1280.0, 850.0), 1.0);
    s.app.mode = Mode::Map;
    let start = std::time::Instant::now();
    settle_layout(&mut s);
    let settle = start.elapsed().as_secs_f64();
    let measure = |s: &mut Shell, events: &dyn Fn(&Shell) -> Vec<egui::Event>| {
        for _ in 0..5 {
            let e = events(s);
            s.frame(e);
        }
        let mut times: Vec<f64> = (0..40)
            .map(|_| {
                let e = events(s);
                let t = std::time::Instant::now();
                s.frame(e);
                t.elapsed().as_secs_f64() * 1e3
            })
            .collect();
        times.sort_by(f64::total_cmp);
        (times[20], times[38])
    };
    let mut rows = vec![];
    let quiet = |_: &Shell| vec![];
    rows.push(("clusters", measure(&mut s, &quiet)));
    notes_view(&mut s);
    rows.push(("overview", measure(&mut s, &quiet)));
    // Hovering moves the pointer a little each frame.
    let title = s.app.graph_canvas.busiest().unwrap();
    let hub = at_note(&s, &title);
    rows.push((
        "hover",
        measure(&mut s, &|s: &Shell| {
            vec![egui::Event::PointerMoved(
                hub + Vec2::new((s.ctx.cumulative_pass_nr() % 3) as f32, 0.0),
            )]
        }),
    ));
    click_at(&mut s, hub);
    let empty = away(&s);
    rows.push((
        "focus",
        measure(&mut s, &|_: &Shell| vec![egui::Event::PointerMoved(empty)]),
    ));
    s.frame(vec![key(egui::Key::Escape, false)]);
    let at = at_note(&s, "Geoid Undulation");
    s.frame(vec![egui::Event::PointerMoved(at)]);
    for _ in 0..2 {
        press(&mut s, at, true);
        press(&mut s, at, false);
    }
    for _ in 0..20 {
        s.frame(vec![]);
    }
    rows.push(("look_closer", measure(&mut s, &quiet)));
    s.frame(vec![key(egui::Key::Escape, false)]);
    let field = s.text(crate::desktop::graph_view::nav_hint());
    click_at(&mut s, field.center());
    type_text(&mut s, "Field");
    rows.push(("find", measure(&mut s, &quiet)));
    for (mode, (median, p95)) in rows {
        println!(
            "ATLAS_FRAMES mode={mode} median_ms={median:.1} p95_ms={p95:.1} settle_s={settle:.2} optimized={}",
            !cfg!(debug_assertions)
        );
    }
}

// Graph labels slice (graphlabels): shots, frame times and end-to-end checks.
#[path = "desktop_graphlabels_ui_tests.rs"]
mod graphlabels_ui;
