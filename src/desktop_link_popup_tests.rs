//! Popup geometry, glyph and accessibility regressions contributed by Claude.
use super::*;
use std::fs;

struct W {
    _dir: tempfile::TempDir,
    app: NoteLabApp,
    ctx: egui::Context,
    source: String,
    out: egui::FullOutput,
    t: f64,
    size: Vec2,
}

impl W {
    fn new(size: Vec2, source_text: &str, files: &[(String, String)]) -> Self {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(".test-work");
        let dir = tempfile::tempdir_in(root).unwrap();
        let mut all = vec![
            ("work/Source.md".to_string(), source_text.to_string()),
            ("one/Reading.md".into(), "# Reading\n\nFirst.".into()),
            ("two/Reading.md".into(), "# Reading\n\nSecond.".into()),
        ];
        all.extend(files.iter().cloned());
        for (path, text) in all {
            let path = dir.path().join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }
        let vault = Vault::open(dir.path()).unwrap();
        let snapshot = vault.snapshot().unwrap();
        let source = snapshot
            .notes
            .iter()
            .find(|n| n.path == "work/Source.md")
            .unwrap()
            .id
            .clone();
        let mut app = NoteLabApp::empty();
        app.vault = Some(vault);
        app.apply_snapshot(snapshot);
        app.select(&source);
        app.mode = Mode::Write;
        app.editor_focus = true;
        let ctx = egui::Context::default();
        ctx.set_os(egui::os::OperatingSystem::Mac);
        ctx.enable_accesskit();
        NoteLabApp::configure_style(&ctx);
        let mut w = Self {
            _dir: dir,
            app,
            ctx,
            source,
            out: Default::default(),
            t: 0.0,
            size,
        };
        w.settle();
        let end = w.app.buffers[&w.source].text.chars().count();
        w.caret(end);
        w
    }
    fn frame(&mut self, events: Vec<egui::Event>) {
        self.t += 0.1;
        let size = self.size;
        self.out = self.ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
                focused: true,
                time: Some(self.t),
                events,
                ..Default::default()
            },
            |ctx| {
                self.app.toolbar(ctx);
                self.app.status(ctx);
                self.app.navigation(ctx);
                self.app.document(ctx);
            },
        );
    }
    fn settle(&mut self) {
        for _ in 0..4 {
            self.frame(vec![]);
        }
    }
    fn caret(&mut self, at: usize) {
        let id = editor_id(&self.source);
        let mut state = egui::text_edit::TextEditState::load(&self.ctx, id).unwrap();
        state
            .cursor
            .set_char_range(Some(CCursorRange::one(CCursor::new(at))));
        state.store(&self.ctx, id);
        self.ctx.memory_mut(|m| m.request_focus(id));
        self.settle();
    }
    fn type_text(&mut self, text: &str) {
        self.frame(vec![egui::Event::Text(text.into())]);
        self.settle();
    }
    fn key(&mut self, key: egui::Key) {
        for pressed in [true, false] {
            self.frame(vec![egui::Event::Key {
                key,
                physical_key: None,
                pressed,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }]);
        }
        self.settle();
    }
    fn view(&self) -> &Suggestions {
        self.app
            .link_editor
            .view
            .as_ref()
            .expect("suggestions open")
    }
    /// (job text, glyph bounds, clip rect) for every text shape.
    fn texts(&self) -> Vec<(String, egui::Rect, egui::Rect)> {
        fn visit(
            s: &egui::Shape,
            clip: egui::Rect,
            out: &mut Vec<(String, egui::Rect, egui::Rect)>,
        ) {
            match s {
                egui::Shape::Text(t) => out.push((
                    t.galley.job.text.clone(),
                    t.galley.mesh_bounds.translate(t.pos.to_vec2()),
                    clip,
                )),
                egui::Shape::Vec(v) => v.iter().for_each(|s| visit(s, clip, out)),
                _ => {}
            }
        }
        let mut out = vec![];
        for s in &self.out.shapes {
            visit(&s.shape, s.clip_rect, &mut out);
        }
        out
    }
    /// A text drawn fully visible (inside its clip) and inside the popup.
    fn in_popup(&self, pred: impl Fn(&str) -> bool) -> (String, egui::Rect) {
        let popup = self.view().popup;
        self.texts()
            .into_iter()
            .find(|(t, r, clip)| {
                pred(t) && clip.expand(1.0).contains_rect(*r) && popup.expand(0.5).contains_rect(*r)
            })
            .map(|(t, r, _)| (t, r))
            .unwrap_or_else(|| {
                let near: Vec<_> = self
                    .texts()
                    .into_iter()
                    .filter(|(_, r, _)| popup.intersects(*r))
                    .map(|(t, r, c)| format!("{t:?} {r:?} clip {c:?}"))
                    .collect();
                panic!(
                    "no matching visible text in popup {popup:?}; popup texts:\n{}",
                    near.join("\n")
                )
            })
    }
    fn report(&self, name: &str) {
        let v = self.view();
        let side = if v.popup.top() >= v.caret.bottom() {
            "below"
        } else if v.popup.bottom() <= v.caret.top() {
            "above"
        } else {
            "OVERLAPS caret"
        };
        println!(
            "[{name}] window {:?} caret {:?} popup {:?} ({:.0}x{:.0}) {side}; shown {} total {}",
            self.size,
            v.caret,
            v.popup,
            v.popup.width(),
            v.popup.height(),
            v.choices.len(),
            v.total
        );
    }
    fn assert_contained(&self) {
        let v = self.view();
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, self.size).shrink(8.0);
        assert!(
            screen.expand(0.5).contains_rect(v.popup),
            "popup {:?} not inside {screen:?}",
            v.popup
        );
        assert!(
            !v.popup.intersects(v.caret),
            "popup {:?} covers caret {:?}",
            v.popup,
            v.caret
        );
        // Footer: the count and every visible hint glyph must sit inside the popup unclipped.
        let count = self
            .in_popup(|t| t.ends_with(" match") || t.ends_with(" matches"))
            .1;
        assert!(count.bottom() <= v.popup.bottom() - 6.0);
    }
}

fn items(n: usize) -> Vec<(String, String)> {
    (0..n)
        .map(|i| (format!("Item {i:02}.md"), format!("# Item {i:02}\n\nBody.")))
        .collect()
}

#[test]
fn fonts_have_popup_glyphs() {
    let w = W::new(Vec2::new(760.0, 520.0), "# Source\n\n", &[]);
    let small = egui::TextStyle::Small.resolve(&w.ctx.style());
    for c in ['⏶', '⏷', '…', '“', '”'] {
        assert!(
            w.ctx.fonts(|f| f.has_glyph(&small, c)),
            "missing glyph {c:?}"
        );
    }
}

#[test]
fn minimum_window_eight_results_scroll_and_stay_clear_of_caret() {
    let mut w = W::new(Vec2::new(760.0, 520.0), "# Source\n\n", &items(32));
    w.type_text("[[Item");
    w.report("760x520 8 of 32");
    w.assert_contained();
    assert_eq!(w.in_popup(|t| t == "8 of 32 matches").0, "8 of 32 matches");
    for word in ["Choose", "Insert", "Dismiss", "Enter", "Esc"] {
        w.in_popup(|t| t == word);
    }
    // Highlighted title still exposes its full text as one job.
    w.in_popup(|t| t == "Item 00");
    for _ in 0..7 {
        w.key(egui::Key::ArrowDown);
    }
    w.in_popup(|t| t == "Item 07.md");
    w.report("after 7 down");
    w.assert_contained();
}

#[test]
fn few_results_fit_below_and_low_caret_flips_above() {
    let mut w = W::new(Vec2::new(760.0, 520.0), "# Source\n\n", &[]);
    w.type_text("[[Rea");
    w.report("760x520 two results");
    w.assert_contained();
    // Below whenever the whole popup fits there, otherwise above.
    let v = w.view();
    let below = 520.0 - 8.0 - v.caret.bottom() - 5.0;
    if v.popup.height() <= below + 0.5 {
        assert!(v.popup.top() >= v.caret.bottom(), "prefers below");
    } else {
        assert!(v.popup.bottom() <= v.caret.top(), "otherwise above");
    }
    w.in_popup(|t| t == "2 matches");
    w.key(egui::Key::Escape);
    // One result always fits below the first line of the minimum window.
    w.type_text(" [[Source");
    w.report("760x520 one result");
    w.assert_contained();
    assert!(
        w.view().popup.top() >= w.view().caret.bottom(),
        "prefers below"
    );

    let long = format!("# Source\n\n{}", "A line of writing.\n".repeat(14));
    let mut w = W::new(Vec2::new(760.0, 520.0), &long, &[]);
    w.type_text("[[Rea");
    w.report("760x520 low caret");
    w.assert_contained();
}

#[test]
fn empty_and_disabled_states_are_visible() {
    let mut w = W::new(
        Vec2::new(760.0, 520.0),
        "# Source\n\n",
        &[("Bad # route.md".into(), "# Bad route".into())],
    );
    w.type_text("[[NoMatch#Heading");
    w.report("empty");
    w.assert_contained();
    w.in_popup(|t| t == "No notes match “NoMatch”");
    w.in_popup(|t| t.starts_with("Keep typing"));
    w.in_popup(|t| t == "0 matches");
    w.key(egui::Key::Escape);
    w.type_text(" [[Bad");
    w.report("disabled");
    w.assert_contained();
    let (reason, rect) = w.in_popup(|t| t.starts_with("Can't link: "));
    println!("disabled reason {reason:?} at {rect:?}");
    w.in_popup(|t| t == "Bad route");
}

#[test]
fn long_titles_and_paths_keep_width_and_file_name() {
    let path = "Projects/2026 client engagements/Acme Holdings international/Quarterly planning/Kickoff.md";
    let title = "Kickoff meeting notes with a deliberately long title that must not widen anything";
    let mut w = W::new(
        Vec2::new(760.0, 520.0),
        "# Source\n\n",
        &[(path.into(), format!("# {title}\n"))],
    );
    w.type_text("[[Kickoff");
    w.report("long names");
    w.assert_contained();
    assert!(w.view().popup.width() <= 440.5);
    let (shown, _) = w.in_popup(|t| t.ends_with("…/Kickoff.md"));
    println!("shortened path {shown:?}");
    assert!(shown.starts_with("Projects/"));
    let (t, r) = w.in_popup(|t| t.starts_with("Kickoff meeting"));
    println!("elided title {t:?} width {:.0}", r.width());
}

#[test]
fn wide_and_narrow_windows() {
    let mut w = W::new(Vec2::new(1400.0, 900.0), "# Source\n\n", &items(32));
    w.type_text("[[Item");
    w.report("1400x900");
    w.assert_contained();
    assert!((w.view().popup.width() - 440.0).abs() < 1.0);

    let mut w = W::new(Vec2::new(420.0, 520.0), "# Source\n\n", &items(32));
    w.type_text("[[Item");
    w.report("420x520");
    let v = w.view();
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, w.size).shrink(8.0);
    assert!(screen.expand(0.5).contains_rect(v.popup), "{:?}", v.popup);
    w.in_popup(|t| t == "8 of 32 matches");
}

#[test]
fn pointer_motion_selects_but_resting_pointer_does_not() {
    let mut w = W::new(Vec2::new(760.0, 520.0), "# Source\n\n", &[]);
    w.type_text("[[Rea");
    assert_eq!(w.view().selected, 0);
    let pos = w.in_popup(|t| t == "two/Reading.md").1.center();
    w.frame(vec![egui::Event::PointerMoved(pos)]);
    w.settle();
    assert_eq!(w.view().selected, 1, "moving over a row selects it");
    w.key(egui::Key::ArrowUp);
    assert_eq!(
        w.view().selected,
        0,
        "keyboard wins while the pointer rests"
    );
    // Accessible labels: complete title/path, selected state.
    let labels: Vec<String> = w
        .out
        .platform_output
        .accesskit_update
        .as_ref()
        .map(|u| {
            u.nodes
                .iter()
                .filter_map(|(_, n)| n.label().or(n.value()).map(str::to_owned))
                .collect()
        })
        .unwrap_or_default();
    assert!(
        labels
            .iter()
            .any(|l| l == "Insert link to Reading\ntwo/Reading.md"),
        "{labels:#?}"
    );
    assert!(
        labels
            .iter()
            .any(|l| l.starts_with("2 matches. Up and Down")),
        "{labels:#?}"
    );
}

impl W {
    /// (text, disabled) for every AccessKit node carrying a label or value.
    fn access(&self) -> Vec<(String, bool)> {
        self.out
            .platform_output
            .accesskit_update
            .as_ref()
            .map(|u| {
                u.nodes
                    .iter()
                    .filter_map(|(_, n)| {
                        n.label()
                            .or(n.value())
                            .map(|t| (t.to_owned(), n.is_disabled()))
                    })
                    .collect()
            })
            .unwrap_or_default()
    }
}

#[test]
fn disabled_and_empty_states_reach_assistive_tech() {
    let mut w = W::new(
        Vec2::new(760.0, 520.0),
        "# Source\n\n",
        &[("Bad # route.md".into(), "# Bad route".into())],
    );
    w.type_text("[[NoMatch#Heading");
    let a = w.access();
    assert!(
        a.iter()
            .any(|(t, _)| t.starts_with("No notes match “NoMatch”. Keep typing")),
        "{a:#?}"
    );
    w.key(egui::Key::Escape);
    w.type_text(" [[Bad");
    let a = w.access();
    let row = a
        .iter()
        .find(|(t, _)| t.starts_with("Insert link to Bad route\nBad # route.md\nUnavailable: "))
        .unwrap_or_else(|| panic!("{a:#?}"));
    assert!(row.1, "disabled row is exposed as disabled");
    println!("disabled access label {:?}", row.0);
}
