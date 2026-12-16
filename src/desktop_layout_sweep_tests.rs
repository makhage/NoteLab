//! Layout sweep: the main views, the dialogs and every palette command
//! that can run headless, at small and large windows, on notes with long
//! names, deep folders and long tags. Nothing may draw text over other
//! text, no text may run across the edge of a control it is not part of,
//! and no command may panic. (The bug that started this: a long folder
//! path drawn under Write / Read / Graph and Pin / History.)
use super::*;
use egui::accesskit::Role;
use std::collections::BTreeMap;
use std::panic::{catch_unwind, AssertUnwindSafe};

const DEEP: &str = "PROFESSIONAL EXAM/EAK TOPICS/WATER BOUNDARIES/\
                    Case Laws (Water Boundaries, OTHERS)/Tiny (Township) v. Battaglia, 2013.md";
const LONG: &str = "An extremely long note title that goes on and on to see how \
                    every header, tab and list copes with it.md";
const LONG_TAG: &str = "#a-very-long-tag-name/with/several/nested/levels-that-keep-going";

fn deep_text() -> String {
    format!(
        "---\nstatus: an unusually long property value that keeps going well past the width \
         of the properties table\ntags: [Intent, case-law, water-boundaries]\n\
         aliases: [Battaglia]\n---\n\
         # Tiny (Township) v. Battaglia, 2013\n\n\
         [[Welcome]]\n\n#Intent {LONG_TAG}\n\n\
         ## A heading long enough to wrap across the whole width of the reading column in most windows\n\n\
         Paragraph with **bold**, *italic*, `code`, a link to [[Welcome]], and an address \
         https://example.com/a/very/long/path/that/does/not/break/anywhere/because/it/has/no/spaces.\n\n\
         - [ ] A task item with a long description that wraps onto a second line in narrow windows\n\
         - [x] A finished item\n\n\
         | Column one | A much longer column heading | Three |\n| --- | --- | --- |\n\
         | short | a long cell value that should scroll rather than overlap anything | 3 |\n\n\
         > [!note] A callout title that is quite long as well, to see it wrap\n> The callout's body.\n\n\
         ```rust\nfn a_long_line_of_code() {{ let value = \"long enough to need horizontal scrolling in the reader\"; }}\n```\n\n\
         A footnote reference[^1].\n\n[^1]: The footnote's text.\n"
    )
}

fn notebook() -> tempfile::TempDir {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let dir = tempfile::tempdir_in(root.join(".test-work")).unwrap();
    let write = |path: &str, text: &str| {
        let path = dir.path().join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    };
    let long_title = LONG.strip_suffix(".md").unwrap();
    write(
        "Welcome.md",
        &format!(
            "# Welcome\n\nStart with [[Tiny (Township) v. Battaglia, 2013]] or [[{long_title}]].\n"
        ),
    );
    write(DEEP, &deep_text());
    write(
        LONG,
        &format!("# {long_title}\n\nBack to [[Welcome]]. {LONG_TAG}\n"),
    );
    write("one/Reading.md", "# Reading\n\nFirst. [[Welcome]]\n");
    write("two/Reading.md", "# Reading\n\nSecond. [[Welcome]]\n");
    for i in 0..24 {
        write(
            &format!("Topics/Topic {i:02} with a fairly long name.md"),
            &format!(
                "# Topic {i:02} with a fairly long name\n\nSee [[Topic {:02} with a fairly long name]] \
                 and [[Welcome]]. #topic/{}\n",
                (i + 1) % 24,
                i % 4
            ),
        );
    }
    dir
}

fn shell(size: Vec2, mode: Mode) -> Shell {
    let mut s = Shell::open(notebook(), size, 1.0);
    s.select(DEEP);
    s.app.mode = mode;
    if mode == Mode::Map {
        s.settle_graph();
    } else {
        s.settle();
    }
    s
}

fn short(text: &str) -> String {
    let mut t: String = text.chars().take(48).collect();
    if t.len() < text.len() {
        t.push('…');
    }
    t.replace('\n', "⏎")
}

fn named(s: &Shell, name: &str) -> bool {
    s.output
        .platform_output
        .accesskit_update
        .as_ref()
        .is_some_and(|u| u.nodes.iter().any(|(_, n)| n.label() == Some(name)))
}

fn rect(b: egui::accesskit::Rect) -> egui::Rect {
    egui::Rect::from_min_max(
        egui::pos2(b.x0 as f32, b.y0 as f32),
        egui::pos2(b.x1 as f32, b.y1 as f32),
    )
}

/// One run of visibly inked glyphs (a word, or less) of one text shape.
struct Ink {
    /// Index of its text shape, in paint order.
    shape: usize,
    order: usize,
    text: String,
    rect: egui::Rect,
    clip: egui::Rect,
}

/// The words each text shape visibly paints: glyphs with ink (not spaces,
/// not transparent hidden markup), split at spaces and hidden glyphs, as
/// the band from cap height to just below the baseline, inside the clip.
fn inks(t: &egui::epaint::TextShape, clip: egui::Rect, shape: usize, order: usize) -> Vec<Ink> {
    let galley = &t.galley;
    let color = |g: &egui::epaint::text::Glyph| {
        let c = t.override_text_color.unwrap_or_else(|| {
            let c = galley.job.sections[g.section_index as usize].format.color;
            if c == egui::Color32::PLACEHOLDER {
                t.fallback_color
            } else {
                c
            }
        });
        c.a() as f32 * t.opacity_factor
    };
    let mut out = Vec::new();
    for row in &galley.rows {
        let mut run: Option<egui::Rect> = None;
        let mut flush = |run: &mut Option<egui::Rect>| {
            if let Some(r) = run.take() {
                let r = r.translate(t.pos.to_vec2()).intersect(clip);
                if r.width() > 1.0 && r.height() > 1.0 {
                    out.push(Ink {
                        shape,
                        order,
                        text: galley.job.text.clone(),
                        rect: r,
                        clip,
                    });
                }
            }
        };
        for g in &row.glyphs {
            if g.chr.is_whitespace() || color(g) < 8.0 {
                flush(&mut run);
                continue;
            }
            let ink = egui::Rect::from_min_max(
                egui::pos2(g.pos.x, g.pos.y - 0.75 * g.font_ascent),
                egui::pos2(g.max_x(), g.pos.y + 0.15 * g.font_height),
            );
            run = Some(run.map_or(ink, |r| r.union(ink)));
        }
        flush(&mut run);
    }
    out
}

/// Layout faults in the last frame: words painted over other words, and
/// words running across the edge of a control they are not part of. A
/// spot covered afterwards by an opaque panel (a dialog, a menu) is hidden,
/// so it does not count.
fn faults(s: &Shell) -> Vec<String> {
    fn visit(
        shape: &egui::Shape,
        clip: egui::Rect,
        order: &mut usize,
        inks_out: &mut Vec<Ink>,
        covers: &mut Vec<(egui::Rect, usize)>,
        shapes: &mut usize,
    ) {
        *order += 1;
        match shape {
            egui::Shape::Text(t) => {
                *shapes += 1;
                inks_out.extend(inks(t, clip, *shapes, *order));
            }
            egui::Shape::Rect(r) if r.fill.a() == 255 => {
                let area = r.rect.intersect(clip);
                if area.is_positive() {
                    covers.push((area, *order));
                }
            }
            egui::Shape::Vec(v) => v
                .iter()
                .for_each(|s| visit(s, clip, order, inks_out, covers, shapes)),
            _ => {}
        }
    }
    let (mut all, mut covers, mut order, mut shapes) = (Vec::new(), Vec::new(), 0, 0);
    for c in &s.output.shapes {
        visit(
            &c.shape,
            c.clip_rect,
            &mut order,
            &mut all,
            &mut covers,
            &mut shapes,
        );
    }
    let hidden = |spot: egui::Rect, after: usize| {
        covers
            .iter()
            .any(|(r, o)| *o > after && r.expand(0.5).contains_rect(spot))
    };
    let mut out = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for (i, a) in all.iter().enumerate() {
        for b in &all[i + 1..] {
            if a.shape == b.shape || seen.contains(&(a.shape, b.shape)) {
                continue;
            }
            let both = a.rect.intersect(b.rect);
            if both.width() <= 2.0 || both.height() <= 2.0 {
                continue;
            }
            // The same text drawn twice, a hair apart, is a shadow or halo.
            if a.text == b.text && (a.rect.center() - b.rect.center()).length() < 4.0 {
                continue;
            }
            if hidden(both, a.order.min(b.order)) {
                continue;
            }
            seen.insert((a.shape, b.shape));
            out.push(format!(
                "text {:?} overlaps text {:?} ({:?} / {:?})",
                short(&a.text),
                short(&b.text),
                a.rect,
                b.rect
            ));
        }
    }
    if let Some(update) = s.output.platform_output.accesskit_update.as_ref() {
        for (_, node) in &update.nodes {
            if !matches!(
                node.role(),
                Role::Button
                    | Role::CheckBox
                    | Role::RadioButton
                    | Role::ComboBox
                    | Role::Tab
                    | Role::MenuItem
                    | Role::MenuItemCheckBox
                    | Role::Switch
            ) {
                continue;
            }
            let Some(control) = node.bounds().map(rect) else {
                continue;
            };
            if control.width() < 4.0 || control.height() < 4.0 {
                continue;
            }
            // A control is known by its own label: where that shows is
            // where the control shows (accesskit bounds are not clipped),
            // and when it is painted is when the control is.
            let name = node.label().unwrap_or_default();
            let labels: Vec<&Ink> = all
                .iter()
                .filter(|t| {
                    let words = t.text.trim();
                    control.expand(1.5).contains_rect(t.rect)
                        && !words.is_empty()
                        && (name.contains(words) || words.contains(name.trim()))
                })
                .collect();
            let Some(painted) = labels.iter().map(|t| t.order).min() else {
                continue;
            };
            let shows = labels
                .iter()
                .fold(egui::Rect::NOTHING, |r, t| r.union(t.clip))
                .intersect(control);
            let own: std::collections::HashSet<usize> = labels.iter().map(|t| t.shape).collect();
            let mut crossed = std::collections::HashSet::new();
            for t in &all {
                let spot = t.rect.intersect(control.shrink(1.0)).intersect(shows);
                // Inside a control is its label; across its edge is a fault.
                // Text wholly inside a control is part of it (a count, a
                // shortcut, a hint); only text across its edge is a fault.
                if own.contains(&t.shape)
                    || control.expand(1.5).contains_rect(t.rect)
                    || !spot.is_positive()
                    || hidden(spot, t.order.min(painted))
                    || !crossed.insert(t.shape)
                {
                    continue;
                }
                out.push(format!(
                    "text {:?} crosses control {:?} ({:?} / {:?})",
                    short(&t.text),
                    node.label().unwrap_or_default(),
                    t.rect,
                    control
                ));
            }
        }
    }
    out
}

/// Run one state, recording its faults or its panic.
fn check(
    found: &mut BTreeMap<String, (String, usize)>,
    state: &str,
    run: impl FnOnce() -> Vec<String>,
) {
    let faults = catch_unwind(AssertUnwindSafe(run)).unwrap_or_else(|e| {
        let message = e
            .downcast_ref::<String>()
            .cloned()
            .or_else(|| e.downcast_ref::<&str>().map(|s| (*s).to_owned()))
            .unwrap_or_default();
        vec![format!("PANIC {}", short(&message))]
    });
    for fault in faults {
        // Group by what overlaps what, not by exact pixels.
        let key = fault.split(" ([[").next().unwrap_or(&fault).to_owned();
        let entry = found
            .entry(key)
            .or_insert_with(|| (format!("{state}: {fault}"), 0));
        entry.1 += 1;
    }
}

/// Commands left out: they open a system save/open dialog that would
/// block a headless run.
fn blocks_headless(title: &str) -> bool {
    let t = title.to_lowercase();
    ["export", "pdf", "open folder", "notebook", "print"]
        .iter()
        .any(|w| t.contains(w))
}

#[test]
// About 3 minutes and some 600 notebooks with their background workers: run
// it on its own (`--ignored every_view_dialog`), as the release gates do, so
// it cannot slow the timing-sensitive tests beside it.
#[ignore = "heavy layout sweep; run alone with --ignored"]
fn every_view_dialog_and_command_keeps_text_apart() {
    let mut found = BTreeMap::new();
    let sizes = [
        Vec2::new(760.0, 520.0),
        Vec2::new(1000.0, 700.0),
        Vec2::new(1280.0, 850.0),
        Vec2::new(1680.0, 1050.0),
    ];
    // The main views and dialogs.
    for size in sizes {
        let at = format!("{}x{}", size.x, size.y);
        for mode in [Mode::Read, Mode::Write, Mode::Map] {
            check(&mut found, &format!("{at} {mode:?}"), || {
                let mut s = shell(size, mode);
                if mode == Mode::Write {
                    s.app.editor_focus = true;
                    s.settle();
                }
                let mut f = faults(&s);
                if mode == Mode::Map {
                    for name in ["Local", "Controls"] {
                        if named(&s, name) {
                            s.click(name);
                            s.settle_graph();
                            f.extend(faults(&s));
                        }
                    }
                }
                f
            });
        }
        check(&mut found, &format!("{at} long title"), || {
            let mut s = shell(size, Mode::Read);
            s.select(LONG);
            let mut f = faults(&s);
            s.app.mode = Mode::Write;
            s.settle();
            f.extend(faults(&s));
            f
        });
        check(&mut found, &format!("{at} search"), || {
            let mut s = shell(size, Mode::Read);
            s.app.search_open = true;
            s.app.search_focus = true;
            s.app.query = "topic long".into();
            s.settle();
            faults(&s)
        });
        check(&mut found, &format!("{at} palette"), || {
            let mut s = shell(size, Mode::Read);
            s.frame(vec![key(egui::Key::P, true)]);
            s.settle();
            let mut f = faults(&s);
            s.frame(vec![egui::Event::Text("show".into())]);
            s.settle();
            f.extend(faults(&s));
            f
        });
        check(&mut found, &format!("{at} tabs"), || {
            let mut s = shell(size, Mode::Read);
            let ids: Vec<String> = [DEEP, LONG, "Welcome.md", "one/Reading.md", "two/Reading.md"]
                .iter()
                .map(|p| {
                    s.app
                        .snapshot
                        .as_ref()
                        .unwrap()
                        .notes
                        .iter()
                        .find(|n| n.path == *p)
                        .unwrap()
                        .id
                        .clone()
                })
                .collect();
            super::super::tabs::set(&s.ctx, ids, 1);
            s.settle();
            faults(&s)
        });
        check(&mut found, &format!("{at} dialogs"), || {
            let mut s = shell(size, Mode::Read);
            let mut f = Vec::new();
            s.app.show_new(None, None, None);
            s.settle();
            f.extend(faults(&s));
            s.app.new_note = None;
            s.app.reload_note = s.app.current.clone();
            s.settle();
            f.extend(faults(&s));
            s.app.reload_note = None;
            let id = s.app.current.clone().unwrap();
            s.app
                .buffers
                .get_mut(&id)
                .unwrap()
                .text
                .push_str("\nUnsaved line.\n");
            s.app.leave = Some(Destination::Quit);
            s.settle();
            f.extend(faults(&s));
            s.app.leave = None;
            s.app.pin_manager = true;
            s.settle();
            f.extend(faults(&s));
            s.app.pin_manager = false;
            s.app.notice = Some(format!(
                "Could not save {DEEP}: the folder is read-only. Your writing is kept as a recovery draft."
            ));
            s.settle();
            f.extend(faults(&s));
            f
        });
    }
    // Every palette command that can run headless, from Read and Write.
    let mut ran = 0;
    for size in [sizes[0], sizes[2]] {
        let at = format!("{}x{}", size.x, size.y);
        for mode in [Mode::Read, Mode::Write] {
            let mut s = shell(size, mode);
            let ctx = s.ctx.clone();
            let titles: Vec<(String, bool)> = s
                .app
                .current_entries(&ctx)
                .into_iter()
                .map(|e| (e.title, e.unavailable.is_none()))
                .collect();
            for (i, (title, available)) in titles.into_iter().enumerate() {
                if !available || blocks_headless(&title) {
                    continue;
                }
                ran += 1;
                check(&mut found, &format!("{at} {mode:?} [{title}]"), || {
                    let mut s = shell(size, mode);
                    let ctx = s.ctx.clone();
                    let entry = s.app.current_entries(&ctx).into_iter().nth(i).unwrap();
                    assert_eq!(entry.title, title, "palette order changed");
                    s.app.run_command(&ctx, entry.command);
                    s.wait_idle();
                    if s.app.mode == Mode::Map {
                        s.settle_graph();
                    }
                    faults(&s)
                });
            }
        }
    }
    let report: Vec<String> = found
        .values()
        .map(|(first, n)| format!("[{n}x] {first}"))
        .collect();
    let out = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(".test-work/layout-sweep.txt");
    fs::write(
        &out,
        format!("commands run: {ran}\n{}\n", report.join("\n")),
    )
    .unwrap();
    assert!(
        report.is_empty(),
        "{} layout faults ({} commands run); all in {}:\n{}",
        report.len(),
        ran,
        out.display(),
        report
            .iter()
            .take(60)
            .cloned()
            .collect::<Vec<_>>()
            .join("\n")
    );
}

/// Run the palette command with this title.
fn run_titled(s: &mut Shell, title: &str) {
    let ctx = s.ctx.clone();
    let entry = s
        .app
        .current_entries(&ctx)
        .into_iter()
        .find(|e| e.title == title)
        .unwrap_or_else(|| panic!("no command {title:?}"));
    s.app.run_command(&ctx, entry.command);
    s.wait_idle();
}

#[test]
fn render_sweep_shots() {
    let Some(out) = std::env::var_os("NOTE_LAB_SWEEP_SHOTS").map(PathBuf::from) else {
        return;
    };
    fs::create_dir_all(&out).unwrap();
    let small = Vec2::new(760.0, 520.0);
    let mut s = shell(Vec2::new(1280.0, 850.0), Mode::Write);
    s.app.editor_focus = true;
    s.settle();
    s.shoot(&out.join("write-1280.png"));
    let mut s = shell(Vec2::new(1000.0, 700.0), Mode::Write);
    s.shoot(&out.join("write-1000.png"));
    for (name, mode, title) in [
        ("canvas-760", Mode::Read, "New canvas"),
        ("find-760", Mode::Write, "Find in this note"),
        (
            "split-760",
            Mode::Read,
            "Open this note to the right (split)",
        ),
        ("duplicate-760", Mode::Read, "Duplicate this note"),
    ] {
        let mut s = shell(small, mode);
        run_titled(&mut s, title);
        s.settle();
        s.shoot(&out.join(format!("{name}.png")));
    }
    let mut s = shell(small, Mode::Map);
    s.shoot(&out.join("map-760.png"));
    for size in [small, Vec2::new(1000.0, 700.0), Vec2::new(1680.0, 1050.0)] {
        let at = format!("{}", size.x);
        let mut s = shell(size, Mode::Read);
        s.frame(vec![key(egui::Key::P, true)]);
        s.settle();
        s.shoot(&out.join(format!("palette-{at}.png")));
        let mut s = shell(size, Mode::Read);
        s.app.search_open = true;
        s.app.search_focus = true;
        s.app.query = "topic long".into();
        s.settle();
        s.shoot(&out.join(format!("search-{at}.png")));
    }
    // After duplicating, once the notebook has been rescanned.
    let mut s = shell(small, Mode::Read);
    run_titled(&mut s, "Duplicate this note");
    for _ in 0..30 {
        std::thread::sleep(Duration::from_millis(100));
        s.frame(vec![]);
    }
    s.wait_idle();
    s.shoot(&out.join("duplicate-later-760.png"));
}
