//! Graph labels slice (graphlabels): review shots and frame times of the
//! atlas notebook's labels and neighbourhoods. A child of the graph
//! navigation tests, so it shares their atlas helpers.
use super::*;

/// The views the labels slice is judged by, in one theme and size.
fn shoot_views(s: &mut Shell, out: &Path, name: &str, tone: &str, full: bool) {
    let shoot = |s: &mut Shell, what: &str| {
        s.shoot(&out.join(format!("{name}-{tone}-{what}.png")));
    };
    // Cluster view first (how a large notebook opens).
    if full && s.app.graph_canvas.clusters_shown() {
        shoot(s, "clusters");
    }
    notes_view(s);
    s.frame(vec![egui::Event::PointerMoved(away(s))]);
    for _ in 0..10 {
        s.frame(vec![]);
    }
    shoot(s, "fit");
    if full {
        pinch(s, 2.2);
        for _ in 0..6 {
            s.frame(vec![]);
        }
        shoot(s, "mid");
        pinch(s, 2.4);
        for _ in 0..6 {
            s.frame(vec![]);
        }
        shoot(s, "close");
        s.click("Fit");
        for _ in 0..30 {
            s.frame(vec![]);
        }
    }
    // The hub with the most links, locked; the pointer leaves.
    let hub = "Least Squares Adjustment";
    let at = at_note(s, hub);
    click_at(s, at);
    for _ in 0..30 {
        s.frame(vec![egui::Event::PointerMoved(away(s))]);
    }
    shoot(s, "hub-locked");
    if full {
        // The neighbour list: hovering a row lights its note (where the
        // list exists; before this slice the view is the same as above).
        if let Some(row) = s
            .output
            .platform_output
            .accesskit_update
            .as_ref()
            .unwrap()
            .nodes
            .iter()
            .find(|(_, n)| {
                n.label().is_some_and(|l| l.starts_with("Lock on ")) && n.bounds().is_some()
            })
            .and_then(|(_, n)| n.bounds())
        {
            let p = egui::pos2(
                ((row.x0 + row.x1) / 2.0) as f32,
                ((row.y0 + row.y1) / 2.0) as f32,
            );
            for _ in 0..8 {
                s.frame(vec![egui::Event::PointerMoved(p)]);
            }
        }
        shoot(s, "hub-list");
    }
    s.frame(vec![key(egui::Key::Escape, false)]);
    for _ in 0..20 {
        s.frame(vec![egui::Event::PointerMoved(away(s))]);
    }
    // A small note, locked.
    let small = "Carl Friedrich Gauss";
    let at = at_note(s, small);
    click_at(s, at);
    for _ in 0..30 {
        s.frame(vec![egui::Event::PointerMoved(away(s))]);
    }
    shoot(s, "small-locked");
    s.frame(vec![key(egui::Key::Escape, false)]);
    for _ in 0..20 {
        s.frame(vec![egui::Event::PointerMoved(away(s))]);
    }
    if full {
        // Look closer (double-click).
        s.click("Fit");
        for _ in 0..30 {
            s.frame(vec![]);
        }
        let at = at_note(s, "Geoid Undulation");
        s.frame(vec![egui::Event::PointerMoved(at)]);
        for _ in 0..2 {
            press(s, at, true);
            press(s, at, false);
        }
        for _ in 0..30 {
            s.frame(vec![egui::Event::PointerMoved(away(s))]);
        }
        shoot(s, "look-closer");
        s.frame(vec![key(egui::Key::Escape, false)]);
        for _ in 0..20 {
            s.frame(vec![egui::Event::PointerMoved(away(s))]);
        }
        s.click("Fit");
        for _ in 0..30 {
            s.frame(vec![]);
        }
        // Find: typing fades the rest and labels what it finds.
        let field = s.text(crate::desktop::graph_view::nav_hint());
        click_at(s, field.center());
        type_text(s, "Control");
        s.frame(vec![egui::Event::PointerMoved(away(s))]);
        for _ in 0..6 {
            s.frame(vec![]);
        }
        shoot(s, "find");
        s.frame(vec![key(egui::Key::Escape, false)]);
        s.frame(vec![key(egui::Key::Escape, false)]);
        for _ in 0..6 {
            s.frame(vec![]);
        }
        assert_eq!(s.app.graph_canvas.find_faded(), 0, "Escape cleared find");
        let has = |s: &Shell, name: &str| {
            s.output
                .platform_output
                .accesskit_update
                .as_ref()
                .unwrap()
                .nodes
                .iter()
                .any(|(_, n)| n.label() == Some(name))
        };
        // The extras, where they exist: a path between two notes, and the
        // sentence a link comes from.
        let at = at_note(s, "Geoid Undulation");
        s.frame(vec![egui::Event::PointerMoved(at)]);
        for pressed in [true, false] {
            s.frame(vec![egui::Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Secondary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            }]);
        }
        for _ in 0..3 {
            s.frame(vec![]);
        }
        if has(s, "Path from here…") {
            s.click("Path from here…");
            let at = at_note(s, "Carl Friedrich Gauss");
            click_at(s, at);
            for _ in 0..30 {
                s.frame(vec![egui::Event::PointerMoved(away(s))]);
            }
            shoot(s, "path");
            s.click("Clear path");
            for _ in 0..20 {
                s.frame(vec![]);
            }
            let hub = "Least Squares Adjustment";
            let at = at_note(s, hub);
            click_at(s, at);
            for _ in 0..30 {
                s.frame(vec![egui::Event::PointerMoved(away(s))]);
            }
            let middle = at_note(s, hub) + (at_note(s, "Weight Matrix") - at_note(s, hub)) * 0.55;
            s.frame(vec![egui::Event::PointerMoved(middle)]);
            for _ in 0..5 {
                s.frame(vec![]);
            }
            shoot(s, "link-sentence");
            s.frame(vec![key(egui::Key::Escape, false)]);
            for _ in 0..20 {
                s.frame(vec![egui::Event::PointerMoved(away(s))]);
            }
        } else {
            s.frame(vec![key(egui::Key::Escape, false)]);
        }
        // The local graph: the same labels and gestures.
        s.click("Local");
        settle_layout(s);
        shoot(s, "local");
        let at = at_note(s, "Least Squares Adjustment");
        click_at(s, at);
        for _ in 0..30 {
            s.frame(vec![egui::Event::PointerMoved(away(s))]);
        }
        shoot(s, "local-locked");
        s.frame(vec![key(egui::Key::Escape, false)]);
        s.click("All notes");
        settle_layout(s);
    }
}

/// Opt-in review renders of the atlas's labels: fit, mid and close zoom, a
/// locked hub and its neighbour list, a locked small note, Look closer and
/// find, in light and dark, wide and small. Set NOTE_LAB_GRAPH_SHOTS (output
/// folder) and NOTE_LAB_ATLAS (the generated notebook).
#[test]
#[ignore = "writes review screenshots; set NOTE_LAB_GRAPH_SHOTS and NOTE_LAB_ATLAS"]
fn render_graphlabels_shots() {
    let (Some(out), Some(fixture)) = (
        std::env::var_os("NOTE_LAB_GRAPH_SHOTS").map(PathBuf::from),
        atlas_fixture(),
    ) else {
        return;
    };
    fs::create_dir_all(&out).unwrap();
    let only = std::env::var("NOTE_LAB_GRAPH_SHOTS_ONLY").ok();
    for (name, size, ppp, full) in [
        ("wide", Vec2::new(1280.0, 850.0), 1.0, true),
        ("small", Vec2::new(760.0, 520.0), 2.0, false),
    ] {
        for dark in [false, true] {
            let tone = if dark { "dark" } else { "light" };
            if only
                .as_deref()
                .is_some_and(|o| !o.contains(name) || !o.contains(tone))
            {
                continue;
            }
            let mut s = Shell::open(copy_of(&fixture), size, ppp);
            if dark {
                s.ctx.set_theme(egui::Theme::Dark);
            }
            s.app.mode = Mode::Map;
            settle_layout(&mut s);
            shoot_views(&mut s, &out, name, tone, full);
        }
    }
}

/// Opt-in frame times on the atlas for the labels slice: whole app frames
/// at fit, mid and close zoom, with the hub locked, a small note locked,
/// looking closer, and finding. Set NOTE_LAB_ATLAS.
#[test]
#[ignore = "opt-in frame profile; set NOTE_LAB_ATLAS to the atlas notebook"]
fn profile_graphlabels_frames() {
    let Some(fixture) = atlas_fixture() else {
        return;
    };
    let mut s = Shell::open(copy_of(&fixture), Vec2::new(1280.0, 850.0), 1.0);
    s.app.mode = Mode::Map;
    settle_layout(&mut s);
    // Each frame moves the pointer a little over empty paper, so labels are
    // placed afresh every frame (no frame is skipped as unchanged).
    let measure = |s: &mut Shell| {
        let base = away(s);
        let moved = |s: &mut Shell, k: usize| {
            s.frame(vec![egui::Event::PointerMoved(
                base + Vec2::new((k % 3) as f32, 0.0),
            )]);
        };
        for k in 0..5 {
            moved(s, k);
        }
        let mut times: Vec<f64> = (0..40)
            .map(|k| {
                let t = std::time::Instant::now();
                moved(s, k);
                t.elapsed().as_secs_f64() * 1e3
            })
            .collect();
        times.sort_by(f64::total_cmp);
        (times[20], times[38])
    };
    let mut rows = vec![];
    notes_view(&mut s);
    rows.push(("overview", measure(&mut s)));
    pinch(&mut s, 2.2);
    rows.push(("mid_zoom", measure(&mut s)));
    pinch(&mut s, 2.4);
    rows.push(("close_zoom", measure(&mut s)));
    s.click("Fit");
    for _ in 0..30 {
        s.frame(vec![]);
    }
    let at = at_note(&s, "Least Squares Adjustment");
    click_at(&mut s, at);
    for _ in 0..30 {
        s.frame(vec![egui::Event::PointerMoved(away(&s))]);
    }
    rows.push(("locked_hub", measure(&mut s)));
    s.frame(vec![key(egui::Key::Escape, false)]);
    for _ in 0..20 {
        s.frame(vec![egui::Event::PointerMoved(away(&s))]);
    }
    let at = at_note(&s, "Carl Friedrich Gauss");
    click_at(&mut s, at);
    for _ in 0..30 {
        s.frame(vec![egui::Event::PointerMoved(away(&s))]);
    }
    rows.push(("locked_small", measure(&mut s)));
    s.frame(vec![key(egui::Key::Escape, false)]);
    let field = s.text(crate::desktop::graph_view::nav_hint());
    click_at(&mut s, field.center());
    type_text(&mut s, "Control");
    rows.push(("find", measure(&mut s)));
    for (mode, (median, p95)) in rows {
        println!(
            "LABELS_FRAMES mode={mode} median_ms={median:.2} p95_ms={p95:.2} optimized={}",
            !cfg!(debug_assertions)
        );
    }
}

/// The atlas-like notebook with a hub shaped like the real atlas's "Least
/// Squares Adjustment": 40 links out to notes across the folders and 26 in
/// from others (66 links; a dozen notes link both ways).
fn atlas_with_hub() -> tempfile::TempDir {
    let dir = atlas_like();
    let mut notes: Vec<PathBuf> = walk(dir.path())
        .into_iter()
        .filter(|p| p.extension().is_some_and(|e| e == "md"))
        .filter(|p| {
            let s = p.to_string_lossy();
            !s.contains("00 Maps") && !s.ends_with("Welcome.md")
        })
        .collect();
    notes.sort();
    let title = |p: &PathBuf| p.file_stem().unwrap().to_string_lossy().into_owned();
    let out: Vec<String> = notes.iter().step_by(12).take(40).map(title).collect();
    let body: Vec<String> = out.iter().map(|t| format!("- [[{t}]]")).collect();
    fs::create_dir_all(dir.path().join("Surveying/Adjustment")).unwrap();
    fs::write(
        dir.path()
            .join("Surveying/Adjustment/Least Squares Adjustment.md"),
        format!(
            "---\naliases:\n  - LSA\n---\n# Least Squares Adjustment\n\n{}\n",
            body.join("\n")
        ),
    )
    .unwrap();
    // 26 notes link back: 12 of those it links to, and 14 others.
    let back: Vec<&PathBuf> = notes
        .iter()
        .step_by(12)
        .take(12)
        .chain(notes.iter().skip(5).step_by(17).take(14))
        .collect();
    for p in back {
        let mut text = fs::read_to_string(p).unwrap();
        text.push_str("\nSee [[Least Squares Adjustment]].\n");
        fs::write(p, text).unwrap();
    }
    dir
}

/// The accessible node named `name` (with `role`, if given) on the graph
/// paper: its bounds.
fn on_paper(s: &Shell, name: &str, role: Option<egui::accesskit::Role>) -> egui::Rect {
    let paper = paper(s);
    s.output
        .platform_output
        .accesskit_update
        .as_ref()
        .unwrap()
        .nodes
        .iter()
        .filter(|(_, n)| n.label() == Some(name) && role.is_none_or(|r| n.role() == r))
        .filter_map(|(_, n)| {
            let b = n.bounds()?;
            Some(egui::Rect::from_min_max(
                egui::pos2(b.x0 as f32, b.y0 as f32),
                egui::pos2(b.x1 as f32, b.y1 as f32),
            ))
        })
        .find(|r| paper.contains(r.center()))
        .unwrap_or_else(|| panic!("no {name:?} on the graph"))
}

fn overlap(a: egui::Rect, b: egui::Rect) -> bool {
    a.intersects(b) && a.intersect(b).area() > 0.5
}

/// Painted labels never overlap one another, stay on the paper, and never
/// cover a mark kept clear (other than their own note's).
fn assert_clean_labels(s: &Shell) {
    let paper = paper(s);
    let texts = s.app.graph_canvas.painted_text_rects();
    for (k, (a, ra)) in texts.iter().enumerate() {
        assert!(
            paper.contains_rect(*ra),
            "{a:?} is clipped: {ra:?} / {paper:?}"
        );
        for (b, rb) in &texts[k + 1..] {
            assert!(!overlap(*ra, *rb), "{a:?} overlaps {b:?}");
        }
    }
    let marks = s.app.graph_canvas.label_marks();
    for (title, r, _) in s.app.graph_canvas.painted_labels() {
        for (other, m) in &marks {
            assert!(
                other == &title || !overlap(r, *m),
                "the label of {title:?} covers {other:?}"
            );
        }
    }
}

#[test]
fn locking_a_big_hub_arranges_and_labels_every_neighbour_without_overlap() {
    let mut s = Shell::open(atlas_with_hub(), Vec2::new(1280.0, 850.0), 1.0);
    s.app.mode = Mode::Map;
    settle_layout(&mut s);
    notes_view(&mut s);
    // Labels never overlap or clip in the overview either.
    assert_clean_labels(&s);
    let hub = "Least Squares Adjustment";
    let at = at_note(&s, hub);
    click_at(&mut s, at);
    for _ in 0..30 {
        s.frame(vec![egui::Event::PointerMoved(away(&s))]);
    }
    assert_eq!(s.app.graph_canvas.locked().as_deref(), Some(hub));
    let (incoming, outgoing) = s.app.graph_canvas.lock_links().unwrap();
    assert!(incoming + outgoing >= 60, "{incoming} + {outgoing} links");
    assert!(
        s.app.graph_canvas.arranged(),
        "a hub's neighbours are arranged"
    );
    let lit = s.app.graph_canvas.lit_titles();
    assert!(lit.len() > 40, "{}", lit.len());
    // Every neighbour is labelled, in full view, with nothing overlapping.
    let paper = paper(&s);
    for title in &lit {
        assert!(paper.contains(at_note(&s, title)), "{title} in view");
        assert!(s.app.graph_canvas.label_painted(title), "{title} labelled");
    }
    assert_clean_labels(&s);
    // The folders are named over their arcs.
    assert!(s
        .app
        .graph_canvas
        .painted_text_rects()
        .iter()
        .any(|(t, _)| t.starts_with("Surveying · ")));
    // The neighbour list: a named heading, and rows by folder, each a
    // focusable button named for what it does.
    s.node("Hide the list of linked notes");
    let rows: Vec<(String, egui::Rect)> = s
        .output
        .platform_output
        .accesskit_update
        .as_ref()
        .unwrap()
        .nodes
        .iter()
        .filter(|(_, n)| n.label().is_some_and(|l| l.starts_with("Lock on ")))
        .filter(|(_, n)| n.supports_action(egui::accesskit::Action::Focus))
        .filter_map(|(_, n)| {
            let b = n.bounds()?;
            Some((
                n.label().unwrap().to_owned(),
                egui::Rect::from_min_max(
                    egui::pos2(b.x0 as f32, b.y0 as f32),
                    egui::pos2(b.x1 as f32, b.y1 as f32),
                ),
            ))
        })
        .collect();
    assert!(rows.len() >= 8, "{rows:?}");
    assert!(rows.iter().any(|(l, _)| l.contains(", links here, ")));
    // Hovering a row lights its note on the graph.
    let (name, row) = rows[2].clone();
    let note = name
        .trim_start_matches("Lock on ")
        .split(", links ")
        .next()
        .unwrap()
        .to_owned();
    for _ in 0..4 {
        s.frame(vec![egui::Event::PointerMoved(row.center())]);
    }
    assert_eq!(
        s.app.graph_canvas.highlighted().as_deref(),
        Some(note.as_str())
    );
    assert!(s.app.graph_canvas.label_painted(&note));
    // A click there moves the lock; Back returns to the hub.
    click_at(&mut s, row.center());
    for _ in 0..20 {
        s.frame(vec![egui::Event::PointerMoved(away(&s))]);
    }
    assert_eq!(s.app.graph_canvas.locked().as_deref(), Some(note.as_str()));
    let back = on_paper(&s, "Back", None);
    click_at(&mut s, back.center());
    for _ in 0..20 {
        s.frame(vec![egui::Event::PointerMoved(away(&s))]);
    }
    assert_eq!(s.app.graph_canvas.locked().as_deref(), Some(hub));
    // The list can be put away (and the arrangement uses the room).
    s.click("Hide the list of linked notes");
    s.node("Show the list of linked notes");
    for _ in 0..20 {
        s.frame(vec![egui::Event::PointerMoved(away(&s))]);
    }
    for title in &lit {
        assert!(s.app.graph_canvas.label_painted(title), "{title} labelled");
    }
    assert_clean_labels(&s);
    // Unlocking glides everything back.
    s.frame(vec![key(egui::Key::Escape, false)]);
    for _ in 0..20 {
        s.frame(vec![egui::Event::PointerMoved(away(&s))]);
    }
    assert!(!s.app.graph_canvas.arranged());
    assert_eq!(s.app.graph_canvas.locked(), None);
}

/// Wait until the notebook's graph settings file holds `text`.
fn saved_contains(s: &mut Shell, text: &str) -> String {
    let path = s
        .app
        .vault
        .as_ref()
        .unwrap()
        .root()
        .join(".note-lab/graph-preferences.json");
    let start = std::time::Instant::now();
    loop {
        if let Ok(saved) = fs::read_to_string(&path) {
            if saved.contains(text) {
                return saved;
            }
        }
        assert!(
            start.elapsed() < Duration::from_secs(8),
            "graph settings never held {text:?}"
        );
        std::thread::sleep(Duration::from_millis(40));
        s.frame(vec![]);
    }
}

#[test]
fn text_size_and_label_density_sliders_change_the_labels_and_are_saved() {
    let mut s = open_atlas();
    notes_view(&mut s);
    pinch(&mut s, 2.0);
    let before = s.app.graph_canvas.painted_labels();
    let height = |labels: &[(String, egui::Rect, String)]| {
        labels
            .iter()
            .filter(|(_, _, t)| !t.contains('\n'))
            .map(|(_, r, _)| r.height())
            .fold(f32::INFINITY, f32::min)
    };
    s.click("Controls");
    // Text size at its largest: taller labels.
    let slider = on_paper(&s, "Text size", Some(egui::accesskit::Role::Slider));
    click_at(&mut s, egui::pos2(slider.right() - 1.0, slider.center().y));
    s.frame(vec![egui::Event::PointerMoved(away(&s))]);
    for _ in 0..6 {
        s.frame(vec![]);
    }
    assert_eq!(s.app.graph_canvas.label_controls().0, 1.5);
    let larger = s.app.graph_canvas.painted_labels();
    assert!(height(&larger) > height(&before) + 3.0);
    // Density at its fewest: fewer labels.
    let slider = on_paper(&s, "Label density", Some(egui::accesskit::Role::Slider));
    click_at(&mut s, egui::pos2(slider.left() + 1.0, slider.center().y));
    s.frame(vec![egui::Event::PointerMoved(away(&s))]);
    for _ in 0..6 {
        s.frame(vec![]);
    }
    assert_eq!(s.app.graph_canvas.label_controls().1, 0.0);
    let fewer = s.app.graph_canvas.painted_labels();
    assert!(
        fewer.len() < larger.len(),
        "{} < {}",
        fewer.len(),
        larger.len()
    );
    assert_clean_labels(&s);
    // Both are saved (as version 5) and restored.
    let saved = saved_contains(&mut s, "\"label_density\": 0.0");
    assert!(saved.contains("\"version\": 5"), "{saved}");
    assert!(saved.contains("\"label_size\": 1.5"), "{saved}");
    let document: serde_json::Value = serde_json::from_str(&saved).unwrap();
    let restored: crate::graph_preferences::GraphPreferences =
        serde_json::from_value(document["graph"].clone()).unwrap();
    let canvas = crate::desktop::graph_view::GraphCanvas::from_preferences(&restored);
    assert_eq!(canvas.label_controls(), (1.5, 0.0));
}

#[test]
fn every_zoom_has_text_folders_then_subfolders_then_notes() {
    let mut s = open_atlas();
    notes_view(&mut s);
    let has = |s: &Shell, name: &str| {
        s.app
            .graph_canvas
            .painted_text_rects()
            .iter()
            .any(|(t, _)| t == name)
    };
    // At fit: folder names over their clusters, and a few hub labels.
    assert!(has(&s, "Surveying") && has(&s, "Field Logs"));
    assert!(!has(&s, "Geodesy"), "no subfolder names yet");
    assert!(!s.app.graph_canvas.painted_labels().is_empty());
    assert_clean_labels(&s);
    // Mid zoom: subfolder names take over.
    pinch(&mut s, 2.2);
    let subs = [
        "Geodesy",
        "Positioning",
        "Measurement",
        "Mapping",
        "Bridge",
        "Dam",
    ];
    assert!(
        subs.iter().any(|n| has(&s, n)),
        "{:?}",
        s.app.graph_canvas.painted_text_rects()
    );
    assert_clean_labels(&s);
    // Close: note labels, more of them.
    let mid = s.app.graph_canvas.painted_labels().len();
    pinch(&mut s, 2.5);
    assert!(subs.iter().all(|n| !has(&s, n)));
    assert!(s.app.graph_canvas.painted_labels().len() >= mid.min(20));
    assert_clean_labels(&s);
}

fn right_click(s: &mut Shell, at: egui::Pos2) {
    s.frame(vec![egui::Event::PointerMoved(at)]);
    for pressed in [true, false] {
        s.frame(vec![egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Secondary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        }]);
    }
    for _ in 0..3 {
        s.frame(vec![]);
    }
}

#[test]
fn a_path_between_two_notes_lights_up_with_every_label_and_clears() {
    let mut s = open_atlas();
    notes_view(&mut s);
    let (from, to) = ("Mathematic 003", "People 010");
    let at = at_note(&s, from);
    right_click(&mut s, at);
    s.click("Path from here…");
    assert!(painted(
        &s,
        &format!("Path from {from}: click another note")
    ));
    let at = at_note(&s, to);
    click_at(&mut s, at);
    for _ in 0..30 {
        s.frame(vec![egui::Event::PointerMoved(away(&s))]);
    }
    let path = s.app.graph_canvas.path_titles();
    assert_eq!(path.first().map(String::as_str), Some(from));
    assert_eq!(path.last().map(String::as_str), Some(to));
    assert!(path.len() >= 2);
    assert_eq!(s.app.graph_canvas.locked(), None, "a path is not a lock");
    for title in &path {
        assert!(s.app.graph_canvas.label_painted(title), "{title} labelled");
    }
    assert_clean_labels(&s);
    let steps = path.len() - 1;
    assert!(painted(
        &s,
        &format!(
            "Path: {from} → {to} · {steps} step{}",
            if steps == 1 { "" } else { "s" }
        )
    ));
    // Everything else fades back, as find does.
    assert!(s.app.graph_canvas.find_faded() == 0);
    s.click("Clear path");
    assert!(s.app.graph_canvas.path_titles().is_empty());
}

#[test]
fn hovering_a_link_shows_the_sentence_it_comes_from() {
    let mut s = Shell::open(atlas_with_hub(), Vec2::new(1280.0, 850.0), 1.0);
    s.app.mode = Mode::Map;
    settle_layout(&mut s);
    notes_view(&mut s);
    let hub = "Least Squares Adjustment";
    let at = at_note(&s, hub);
    click_at(&mut s, at);
    for _ in 0..30 {
        s.frame(vec![egui::Event::PointerMoved(away(&s))]);
    }
    // Over the middle of a line from the hub to a note it links to: a card
    // names both and shows the sentence (here a list item) around the link.
    let lit = s.app.graph_canvas.lit_titles();
    let shown = lit.iter().filter(|t| *t != hub).take(16).find_map(|t| {
        let middle = at_note(&s, hub) + (at_note(&s, t) - at_note(&s, hub)) * 0.5;
        // The card waits for the pointer to rest.
        s.frame(vec![egui::Event::PointerMoved(middle)]);
        let early: Vec<String> = s
            .texts()
            .into_iter()
            .map(|(x, _)| x)
            .filter(|x| x.contains(" → "))
            .collect();
        assert!(early.is_empty(), "not while moving: {early:?}");
        for _ in 0..5 {
            s.frame(vec![]);
        }
        // Either way round (a note linking both ways has two links).
        let out = format!("{hub} → {t}");
        let back = format!("{t} → {hub}");
        let sentence = if painted(&s, &out) {
            t.clone()
        } else if painted(&s, &back) {
            "See Least Squares Adjustment.".to_owned()
        } else {
            return None;
        };
        painted(&s, &sentence).then(|| t.clone())
    });
    assert!(
        shown.is_some(),
        "a link's sentence shows: {:?}",
        s.texts()
            .iter()
            .map(|(t, _)| t.clone())
            .filter(|t| t.contains('→'))
            .collect::<Vec<_>>()
    );
}

#[test]
fn always_label_keeps_a_quiet_note_labelled_at_every_zoom() {
    let mut s = open_atlas();
    notes_view(&mut s);
    // A note the overview does not label.
    let quiet = [
        "Field Log 100",
        "Standard 005",
        "People 010",
        "Instrument 007",
    ]
    .into_iter()
    .find(|t| !s.app.graph_canvas.label_painted(t))
    .unwrap();
    let at = at_note(&s, quiet);
    right_click(&mut s, at);
    s.click("Always label");
    s.frame(vec![egui::Event::PointerMoved(away(&s))]);
    for _ in 0..6 {
        s.frame(vec![]);
    }
    assert!(
        s.app.graph_canvas.label_painted(quiet),
        "{quiet} is labelled"
    );
    assert_clean_labels(&s);
    let at = at_note(&s, quiet);
    right_click(&mut s, at);
    s.click("Stop labelling always");
    s.frame(vec![egui::Event::PointerMoved(away(&s))]);
    for _ in 0..6 {
        s.frame(vec![]);
    }
    assert!(!s.app.graph_canvas.label_painted(quiet));
}

#[test]
fn a_path_to_a_note_nothing_joins_says_so_and_keeps_picking() {
    // The atlas, plus two notes linked only to each other: no path joins
    // them to the rest.
    let dir = atlas_like();
    for (name, other) in [
        ("Island North", "Island South"),
        ("Island South", "Island North"),
    ] {
        fs::write(
            dir.path().join(format!("{name}.md")),
            format!("# {name}\n\nSee [[{other}]].\n"),
        )
        .unwrap();
    }
    let island_note = dir.path().join("Island North.md");
    // Tall enough that the Controls panel shows its Minimap checkbox.
    let mut s = Shell::open(dir, Vec2::new(1280.0, 1400.0), 1.0);
    // No background refresh except the one this test asks for.
    s.app.frozen_now = Some(std::time::Instant::now());
    s.app.mode = Mode::Map;
    settle_layout(&mut s);
    notes_view(&mut s);
    // The island settles in a corner the minimap covers: hide the minimap
    // (and close Controls) so the clicks below reach the notes.
    s.click("Controls");
    s.click("Minimap");
    let minimap = s
        .output
        .platform_output
        .accesskit_update
        .as_ref()
        .unwrap()
        .nodes
        .iter()
        .find(|(_, n)| n.label() == Some("Minimap") && n.role() == egui::accesskit::Role::CheckBox)
        .and_then(|(_, n)| n.toggled());
    assert_eq!(
        minimap,
        Some(egui::accesskit::Toggled::False),
        "minimap off"
    );
    s.click("Controls");
    let (from, island, to) = ("Mathematic 003", "Island North", "People 010");
    let at = at_note(&s, from);
    right_click(&mut s, at);
    s.click("Path from here…");
    let at = at_note(&s, island);
    assert!(paper(&s).contains(at), "{island} is on the paper");
    click_at(&mut s, at);
    for _ in 0..10 {
        s.frame(vec![egui::Event::PointerMoved(away(&s))]);
    }
    // Nothing is drawn, the click did not lock the note instead, and the
    // bar says why while picking goes on.
    assert!(s.app.graph_canvas.path_titles().is_empty());
    assert_eq!(s.app.graph_canvas.locked(), None);
    let miss = format!("No path from {from} to {island}: click another note");
    assert!(
        painted(&s, &miss),
        "{:?}",
        s.texts()
            .iter()
            .map(|(t, _)| t.clone())
            .filter(|t| t.contains("path") || t.contains("Path"))
            .collect::<Vec<_>>()
    );
    assert!(painted(&s, "Cancel"));
    // A note that is joined still gives its path from the same start.
    let at = at_note(&s, to);
    click_at(&mut s, at);
    for _ in 0..30 {
        s.frame(vec![egui::Event::PointerMoved(away(&s))]);
    }
    let path = s.app.graph_canvas.path_titles();
    assert_eq!(path.first().map(String::as_str), Some(from));
    assert_eq!(path.last().map(String::as_str), Some(to));
    assert!(!painted(&s, &miss));
    s.click("Clear path");
    let picking = format!("Path from {from}: click another note");
    let pick_island = |s: &mut Shell| {
        let at = at_note(s, from);
        right_click(s, at);
        s.click("Path from here…");
        assert!(painted(s, &picking), "a fresh pick has no old message");
        let at = at_note(s, island);
        click_at(s, at);
        for _ in 0..10 {
            s.frame(vec![egui::Event::PointerMoved(away(s))]);
        }
        assert!(painted(s, &miss));
    };
    // A miss, then Cancel: the next pick starts without the old message.
    pick_island(&mut s);
    s.click("Cancel");
    assert!(!painted(&s, &miss) && !painted(&s, "Cancel"));
    pick_island(&mut s);
    // While picking, the island gains a link to the start. Once the graph
    // has the new link, the old message goes and the island can be picked.
    let degree = s.app.graph_canvas.degree_of(island).unwrap();
    let text = fs::read_to_string(&island_note).unwrap();
    fs::write(&island_note, format!("{text}\nAlso [[{from}]].\n")).unwrap();
    let ctx = s.ctx.clone();
    s.app.refresh(&ctx);
    let start = std::time::Instant::now();
    while s.app.graph_canvas.degree_of(island) == Some(degree)
        && start.elapsed() < Duration::from_secs(20)
    {
        std::thread::sleep(Duration::from_millis(30));
        s.frame(vec![]);
    }
    assert_eq!(s.app.graph_canvas.degree_of(island), Some(degree + 1));
    settle_layout(&mut s);
    assert!(!painted(&s, &miss), "no stale message after the refresh");
    assert!(painted(&s, &picking) && painted(&s, "Cancel"));
    let at = at_note(&s, island);
    assert!(paper(&s).contains(at), "{island} is on the paper");
    click_at(&mut s, at);
    for _ in 0..30 {
        s.frame(vec![egui::Event::PointerMoved(away(&s))]);
    }
    let path = s.app.graph_canvas.path_titles();
    assert_eq!(path.first().map(String::as_str), Some(from));
    assert_eq!(path.last().map(String::as_str), Some(island));
    s.click("Clear path");
    assert!(s.app.graph_canvas.path_titles().is_empty());
}
