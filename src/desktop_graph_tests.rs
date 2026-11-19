//! Headless input tests against the real egui graph view. No OS window, GPU,
//! desktop automation, network or personal notebook is involved.
use super::*;
use crate::graph::Note;

#[path = "desktop_graph_profile.rs"]
mod profile;

struct Harness {
    ctx: egui::Context,
    graph: GraphCanvas,
    snapshot: Snapshot,
    current: String,
    time: f64,
    size: Vec2,
    output: egui::FullOutput,
    commands: mpsc::Receiver<Command>,
    preferences_enabled: bool,
}
impl Harness {
    fn new() -> Self {
        let snapshot = Snapshot::new(vec![
            Note::new("a".into(), "A.md".into(), "# Alpha\n\n[[B]]".into()),
            Note::new("b".into(), "B.md".into(), "# Beta\n\n[[C]]".into()),
            Note::new("c".into(), "C.md".into(), "# Gamma".into()),
            Note::new("d".into(), "D.md".into(), "# Isolated".into()),
        ]);
        let data = Arc::new(GraphData::project(&snapshot, &Projection::default()));
        let (tx, commands) = mpsc::channel();
        let graph = GraphCanvas {
            key: Some(Key {
                revision: snapshot.graph_revision.clone(),
                local: None,
                query: String::new(),
                hide_orphans: false,
                attachments: false,
                unresolved: false,
                // Panes slice.
                directions: (true, true, true),
                tag_nodes: false,
            }),
            data,
            worker: Some(Worker {
                tx,
                frame: Arc::new(Mutex::new(Frame {
                    positions: vec![
                        Vec2::new(-160.0, 0.0),
                        Vec2::ZERO,
                        Vec2::new(160.0, 0.0),
                        Vec2::new(0.0, 150.0),
                    ]
                    .into(),
                    running: false,
                })),
            }),
            auto_fit: false,
            ..GraphCanvas::default()
        };
        let mut h = Self {
            ctx: egui::Context::default(),
            graph,
            snapshot,
            current: "a".into(),
            time: 0.0,
            size: Vec2::new(1100.0, 720.0),
            output: egui::FullOutput::default(),
            commands,
            preferences_enabled: true,
        };
        // Warm-up lets egui establish hit regions and font layout.
        h.frame(vec![]);
        h.frame(vec![]);
        h
    }
    fn frame(&mut self, events: Vec<egui::Event>) -> Option<Action> {
        self.time += 1.0 / 60.0;
        let mut action = None;
        self.output = self.ctx.run(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, self.size)),
                time: Some(self.time),
                events,
                focused: true,
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    action = self.graph.show(
                        ui,
                        &self.snapshot,
                        &self.current,
                        self.preferences_enabled,
                    );
                });
            },
        );
        action
    }
    fn shapes(&self) -> Vec<&egui::Shape> {
        fn visit<'a>(shape: &'a egui::Shape, result: &mut Vec<&'a egui::Shape>) {
            if let egui::Shape::Vec(children) = shape {
                for child in children {
                    visit(child, result);
                }
            } else {
                result.push(shape);
            }
        }
        let mut shapes = vec![];
        for shape in &self.output.shapes {
            visit(&shape.shape, &mut shapes);
        }
        shapes
    }
    fn canvas(&self) -> Rect {
        self.shapes()
            .into_iter()
            .find_map(|shape| match shape {
                egui::Shape::Rect(r) if r.fill == canvas() => Some(r.rect),
                _ => None,
            })
            .expect("graph canvas is painted")
    }
    fn text(&self, text: &str) -> Rect {
        self.shapes()
            .into_iter()
            .find_map(|shape| match shape {
                egui::Shape::Text(t) if t.galley.text() == text => {
                    Some(Rect::from_min_size(t.pos, t.galley.size()))
                }
                _ => None,
            })
            .unwrap_or_else(|| panic!("text {text:?} is painted"))
    }
    fn button(p: Pos2, pressed: bool) -> egui::Event {
        egui::Event::PointerButton {
            pos: p,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        }
    }
    fn click(&mut self, p: Pos2) -> Option<Action> {
        self.frame(vec![egui::Event::PointerMoved(p), Self::button(p, true)]);
        self.frame(vec![Self::button(p, false)])
    }
    fn click_text(&mut self, text: &str) {
        self.click(self.text(text).center());
    }
    fn node(&self, index: usize) -> Pos2 {
        self.canvas().center()
            + self.graph.pan
            + self.graph.worker.as_ref().unwrap().frame().positions[index] * self.graph.zoom
    }
    fn key(&mut self, key: egui::Key, modifiers: egui::Modifiers) -> Option<Action> {
        self.frame(
            vec![true, false]
                .into_iter()
                .map(|pressed| egui::Event::Key {
                    key,
                    physical_key: None,
                    pressed,
                    repeat: false,
                    modifiers,
                })
                .collect(),
        )
    }
    fn focus_graph(&mut self) {
        self.click(self.canvas().left_top() + Vec2::new(60.0, 90.0));
        self.frame(vec![egui::Event::PointerGone]);
        assert!(self.ctx.memory(|m| m.focused()).is_some());
    }
}

#[test]
fn restored_controls_and_the_search_filter_affect_the_graph_but_the_camera_resets() {
    let mut h = Harness::new();
    h.click_text("Controls");
    h.frame(vec![]);
    h.click_text("Hide unlinked notes");
    h.click_text("Show link direction");
    // Wave 2: the search filter is a saved setting too.
    h.graph.query = "Alpha OR Beta".into();
    let preferences = h.graph.preferences();
    assert!(preferences.hide_orphans && preferences.arrows && preferences.controls);
    assert_eq!(preferences.search, "Alpha OR Beta");
    h.graph.pan = Vec2::new(100.0, 90.0);
    h.graph = GraphCanvas::from_preferences(&preferences);
    assert_eq!(h.graph.query, "Alpha OR Beta");
    assert_eq!(h.graph.pan, Vec2::ZERO);
    h.frame(vec![]);
    assert_eq!(h.graph.data.nodes.len(), 2);
    assert_eq!(h.graph.preferences(), preferences);
    h.preferences_enabled = false;
    h.frame(vec![]);
    h.click_text("Local");
    h.click_text("Show link direction");
    assert_eq!(
        h.graph.preferences(),
        preferences,
        "foreground transitions freeze persisted controls"
    );
    h.preferences_enabled = true;
    h.frame(vec![]);
    h.click_text("Show link direction");
    assert!(!h.graph.preferences().arrows);
}

#[test]
fn headless_click_locks_double_click_looks_closer_and_command_click_opens() {
    // Graph navigation slice: a double-click no longer opens the note (the
    // user asked for it to lock and look closer); ⌘-click and Enter open.
    let mut h = Harness::new();
    let point = h.node(1);
    let first = h.click(point).expect("node click produces navigation");
    assert_eq!(first.note_id, "b");
    assert!(!first.open);
    assert_eq!(h.graph.nav.focus.as_ref().unwrap().centre, "b", "locked");
    assert_eq!(h.graph.pan, Vec2::ZERO, "a single click keeps the camera");
    let second = h.click(point).expect("second click produces navigation");
    assert_eq!(second.note_id, "b");
    assert!(!second.open, "a double-click locks instead of opening");
    assert!(
        matches!(h.graph.nav.goal, Some(nav::Goal::Nodes(ref v)) if v.len() == 3),
        "and frames Beta with its two neighbours"
    );
    // Graph labels slice: the neighbour list now takes the left of the
    // view, so the camera glides; ⌘-click Beta where it is drawn now.
    for _ in 0..90 {
        h.frame(vec![egui::Event::PointerGone]);
    }
    let point = h.node(1);
    let command = egui::Modifiers::COMMAND;
    h.frame(vec![
        egui::Event::PointerMoved(point),
        egui::Event::PointerButton {
            pos: point,
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: command,
        },
    ]);
    let opened = h
        .frame(vec![egui::Event::PointerButton {
            pos: point,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: command,
        }])
        .map(|a| (a.note_id, a.open));
    assert_eq!(opened, Some(("b".into(), true)), "⌘-click opens");
}

#[test]
fn headless_fast_node_drag_pins_the_pressed_node_and_never_pans() {
    let mut h = Harness::new();
    let start = h.node(0);
    let end = start + Vec2::new(95.0, 60.0);
    h.frame(vec![
        egui::Event::PointerMoved(start),
        Harness::button(start, true),
    ]);
    h.frame(vec![egui::Event::PointerMoved(end)]);
    assert_eq!(
        h.graph.pan,
        Vec2::ZERO,
        "a fast node drag must not become a canvas pan"
    );
    let commands: Vec<_> = h.commands.try_iter().collect();
    let expected = (end - h.canvas().center()) / h.graph.zoom;
    assert!(commands
        .iter()
        .any(|c| matches!(c,Command::Pin(0,Some(p)) if (*p-expected).length()<0.01)));
    h.frame(vec![Harness::button(end, false)]);
    assert!(h
        .commands
        .try_iter()
        .any(|c| matches!(c, Command::Pin(0, None))));
}

#[test]
fn headless_background_drag_and_cursor_zoom_preserve_the_camera_contract() {
    let mut h = Harness::new();
    let start = h.canvas().left_top() + Vec2::new(60.0, 90.0);
    let delta = Vec2::new(80.0, 45.0);
    h.frame(vec![
        egui::Event::PointerMoved(start),
        Harness::button(start, true),
    ]);
    h.frame(vec![egui::Event::PointerMoved(start + delta)]);
    assert_eq!(h.graph.pan, delta);
    h.frame(vec![egui::Event::PointerMoved(start + delta)]);
    assert_eq!(
        h.graph.pan, delta,
        "stationary pointer cannot accumulate pan"
    );
    h.frame(vec![Harness::button(start + delta, false)]);
    let pointer = h.canvas().center() + Vec2::new(90.0, 35.0);
    let before = (pointer - h.canvas().center() - h.graph.pan) / h.graph.zoom;
    h.frame(vec![
        egui::Event::PointerMoved(pointer),
        egui::Event::Zoom(1.5),
    ]);
    let after = (pointer - h.canvas().center() - h.graph.pan) / h.graph.zoom;
    assert!((before - after).length() < 0.001);
    assert_eq!(h.graph.zoom, 1.5);
}

#[test]
fn headless_controls_filter_text_local_neighbors_and_unlinked_notes() {
    let mut h = Harness::new();
    h.click_text("Local");
    assert_eq!(
        h.graph
            .data
            .nodes
            .iter()
            .map(|n| n.id.as_str())
            .collect::<Vec<_>>(),
        vec!["a", "b"]
    );
    h.click_text("All notes");
    h.click_text("Controls");
    h.frame(vec![]);
    h.click_text("Hide unlinked notes");
    assert_eq!(h.graph.data.nodes.len(), 3);
    h.click_text(panel::FILTER_HINT);
    h.frame(vec![egui::Event::Text("Beta".into())]);
    assert_eq!(h.graph.query, "Beta");
    assert_eq!(h.graph.data.nodes.len(), 1);
    assert_eq!(h.graph.data.nodes[0].id, "b");
    assert!(h.graph.data.edges.is_empty());
    h.frame(vec![egui::Event::Text(" no matching title".into())]);
    assert!(h.graph.data.nodes.is_empty());
    h.text("No notes match these graph filters.");
}

#[test]
fn headless_controls_fit_a_narrow_canvas_and_do_not_zoom_it() {
    let mut h = Harness::new();
    h.size = Vec2::new(510.0, 380.0);
    h.frame(vec![]);
    h.frame(vec![]);
    h.click_text("Controls");
    h.frame(vec![]);
    let field = h.text(panel::FILTER_HINT);
    assert!(h.canvas().contains_rect(field));
    let zoom = h.graph.zoom;
    h.frame(vec![
        egui::Event::PointerMoved(field.center()),
        egui::Event::Zoom(1.5),
    ]);
    assert_eq!(
        h.graph.zoom, zoom,
        "gestures above controls cannot zoom the graph"
    );
}

#[test]
fn keyboard_arrows_choose_spatial_notes_and_enter_ignores_a_stale_hover() {
    let mut h = Harness::new();
    h.click(h.node(0));
    h.frame(vec![]);
    let first = h
        .key(egui::Key::ArrowRight, egui::Modifiers::NONE)
        .expect("right selects Beta");
    assert_eq!(first.note_id, "b");
    assert!(!first.open);
    h.current = first.note_id;
    let opened = h
        .key(egui::Key::Enter, egui::Modifiers::NONE)
        .expect("Enter opens selection");
    assert_eq!(opened.note_id, "b", "pointer still hovers Alpha");
    assert!(opened.open);
    Arc::make_mut(
        &mut h
            .graph
            .worker
            .as_ref()
            .unwrap()
            .frame
            .lock()
            .unwrap()
            .positions,
    )[2] = Vec2::new(5000.0, 0.0);
    let next = h
        .key(egui::Key::ArrowRight, egui::Modifiers::NONE)
        .expect("right selects offscreen Gamma");
    assert_eq!(next.note_id, "c");
    assert!(
        h.canvas().shrink(35.0).contains(h.node(2)),
        "keyboard choice is brought into view"
    );
}

#[test]
fn keyboard_cycle_reaches_isolated_and_coincident_notes_and_handles_no_selection() {
    let mut h = Harness::new();
    h.focus_graph();
    Arc::make_mut(
        &mut h
            .graph
            .worker
            .as_ref()
            .unwrap()
            .frame
            .lock()
            .unwrap()
            .positions,
    )
    .fill(Vec2::ZERO);
    let mut visited = vec![];
    for _ in 0..4 {
        let next = h.key(egui::Key::PageDown, egui::Modifiers::NONE).unwrap();
        visited.push(next.note_id.clone());
        h.current = next.note_id;
    }
    assert_eq!(visited, vec!["b", "c", "d", "a"]);
    assert_eq!(
        h.key(egui::Key::PageUp, egui::Modifiers::NONE)
            .unwrap()
            .note_id,
        "d"
    );
    h.current = "not-in-view".into();
    assert!(h.key(egui::Key::Enter, egui::Modifiers::NONE).is_none());
    // Graph navigation slice: with nothing locked, arrows pan; Page Down
    // still starts from the first note.
    let pan = h.graph.pan;
    assert!(h
        .key(egui::Key::ArrowRight, egui::Modifiers::NONE)
        .is_none());
    assert_eq!(h.graph.pan, pan + Vec2::new(60.0, 0.0));
    assert_eq!(
        h.key(egui::Key::PageDown, egui::Modifiers::NONE)
            .unwrap()
            .note_id,
        "a"
    );
}

#[test]
fn keyboard_camera_shortcuts_are_focused_and_modifier_scoped() {
    let mut h = Harness::new();
    assert!(h
        .key(egui::Key::ArrowRight, egui::Modifiers::NONE)
        .is_none());
    h.key(egui::Key::Plus, egui::Modifiers::NONE);
    assert_eq!(h.graph.zoom, 1.0);
    h.focus_graph();
    let start = h.graph.pan;
    assert!(h
        .key(egui::Key::ArrowRight, egui::Modifiers::SHIFT)
        .is_none());
    assert_eq!(h.graph.pan, start + Vec2::new(60.0, 0.0));
    h.key(egui::Key::Plus, egui::Modifiers::NONE);
    assert_eq!(h.graph.zoom, 1.2);
    h.key(egui::Key::Minus, egui::Modifiers::NONE);
    assert!((h.graph.zoom - 1.0).abs() < 0.001);
    assert!(h
        .key(egui::Key::ArrowLeft, egui::Modifiers::COMMAND)
        .is_none());
    h.key(egui::Key::Plus, egui::Modifiers::COMMAND);
    assert!((h.graph.zoom - 1.0).abs() < 0.001);
    h.key(egui::Key::Home, egui::Modifiers::NONE);
    h.frame(vec![]);
    assert!(h.graph.auto_fit);
    for i in 0..4 {
        assert!(h.canvas().contains(h.node(i)));
    }
}

#[test]
fn graph_shortcuts_never_steal_filter_editing_keys() {
    let mut h = Harness::new();
    h.focus_graph();
    h.click_text("Controls");
    h.frame(vec![]);
    h.click_text(panel::FILTER_HINT);
    h.frame(vec![egui::Event::Text("Beta".into())]);
    h.graph.auto_fit = false;
    assert!(h.key(egui::Key::Home, egui::Modifiers::NONE).is_none());
    h.frame(vec![egui::Event::Text("X".into())]);
    assert_eq!(
        h.graph.query, "XBeta",
        "Home belongs to the filter's text cursor"
    );
    h.graph.auto_fit = false;
    h.frame(vec![]);
    let after_filter = (h.graph.pan, h.graph.zoom);
    assert!(h.key(egui::Key::Enter, egui::Modifiers::NONE).is_none());
    h.key(egui::Key::Plus, egui::Modifiers::NONE);
    h.key(egui::Key::ArrowDown, egui::Modifiers::SHIFT);
    assert_eq!((h.graph.pan, h.graph.zoom), after_filter);
}

#[test]
fn graph_keyboard_focus_can_be_entered_and_left_with_tab_and_escape() {
    let mut h = Harness::new();
    h.ctx.enable_accesskit();
    h.frame(vec![]);
    let graph_id = h
        .output
        .platform_output
        .accesskit_update
        .as_ref()
        .unwrap()
        .nodes
        .iter()
        .find(|(_, n)| n.role() == egui::accesskit::Role::GraphicsDocument)
        .unwrap()
        .0;
    for _ in 0..10 {
        if h.ctx
            .memory(|m| m.focused())
            .is_some_and(|id| id.value() == graph_id.0)
        {
            break;
        }
        h.key(egui::Key::Tab, egui::Modifiers::NONE);
        h.frame(vec![]);
    }
    assert!(h
        .ctx
        .memory(|m| m.focused())
        .is_some_and(|id| id.value() == graph_id.0));
    assert_eq!(
        h.key(egui::Key::PageDown, egui::Modifiers::NONE)
            .unwrap()
            .note_id,
        "b"
    );
    let nodes = &h
        .output
        .platform_output
        .accesskit_update
        .as_ref()
        .unwrap()
        .nodes;
    let graphs: Vec<_> = nodes
        .iter()
        .filter(|(_, n)| n.role() == egui::accesskit::Role::GraphicsDocument)
        .collect();
    assert_eq!(
        graphs.len(),
        1,
        "one bounded focus surface, not one widget per note"
    );
    assert!(graphs[0]
        .1
        .label()
        .unwrap()
        .contains("Selected: Beta, B.md"));
    h.key(egui::Key::Tab, egui::Modifiers::NONE);
    assert!(!h
        .ctx
        .memory(|m| m.focused())
        .is_some_and(|id| id.value() == graph_id.0));
    h.focus_graph();
    h.key(egui::Key::Escape, egui::Modifiers::NONE);
    assert!(!h
        .ctx
        .memory(|m| m.focused())
        .is_some_and(|id| id.value() == graph_id.0));
}

#[test]
fn keyboard_navigation_is_bounded_to_the_filtered_view_including_empty_results() {
    let mut h = Harness::new();
    h.click_text("Controls");
    h.frame(vec![]);
    h.click_text(panel::FILTER_HINT);
    h.frame(vec![egui::Event::Text("Beta".into())]);
    h.focus_graph();
    assert!(
        h.key(egui::Key::Enter, egui::Modifiers::NONE).is_none(),
        "Alpha is outside the filtered view"
    );
    let selected = h.key(egui::Key::PageDown, egui::Modifiers::NONE).unwrap();
    assert_eq!(selected.note_id, "b");
    h.current = selected.note_id;
    assert_eq!(
        h.key(egui::Key::PageDown, egui::Modifiers::NONE)
            .unwrap()
            .note_id,
        "b"
    );
    h.graph.query = "nothing matches".into();
    h.frame(vec![]);
    assert!(h.graph.data.nodes.is_empty());
    for key in [
        egui::Key::PageDown,
        egui::Key::PageUp,
        egui::Key::ArrowLeft,
        egui::Key::Enter,
    ] {
        assert!(h.key(key, egui::Modifiers::NONE).is_none());
    }
}

#[test]
fn assistive_activation_opens_the_selected_visible_note_without_pointer_targeting() {
    let mut h = Harness::new();
    h.ctx.enable_accesskit();
    h.click(h.node(0));
    h.frame(vec![]);
    h.current = "c".into();
    h.frame(vec![]);
    let target = h
        .output
        .platform_output
        .accesskit_update
        .as_ref()
        .unwrap()
        .nodes
        .iter()
        .find(|(_, n)| n.role() == egui::accesskit::Role::GraphicsDocument)
        .unwrap()
        .0;
    let activate = || {
        egui::Event::AccessKitActionRequest(egui::accesskit::ActionRequest {
            action: egui::accesskit::Action::Click,
            target,
            data: None,
        })
    };
    let opened = h
        .frame(vec![activate()])
        .expect("assistive click opens selected Gamma");
    assert_eq!(opened.note_id, "c");
    assert!(opened.open);
    h.current = "not-in-view".into();
    assert!(h.frame(vec![activate()]).is_none());
}

// ------------------------------------------------ wave 2: filters and groups

fn circles_filled(h: &Harness, color: Color32) -> Vec<(Pos2, f32)> {
    h.shapes()
        .into_iter()
        .filter_map(|shape| match shape {
            egui::Shape::Circle(c) if c.fill == color => Some((c.center, c.radius)),
            _ => None,
        })
        .collect()
}
fn accessible_label(h: &Harness) -> String {
    h.output
        .platform_output
        .accesskit_update
        .as_ref()
        .unwrap()
        .nodes
        .iter()
        .find(|(_, n)| n.role() == egui::accesskit::Role::GraphicsDocument)
        .and_then(|(_, n)| n.label().map(str::to_owned))
        .unwrap()
}

#[test]
fn filters_and_groups_run_once_per_change_and_never_per_frame() {
    use crate::graph_preferences::{GraphGroup, GroupColor};
    let mut h = Harness::new();
    h.current = "d".into();
    h.graph.query = "Alpha OR Beta".into();
    h.graph.groups = vec![
        GraphGroup {
            query: "Gamma".into(),
            color: GroupColor::Teal,
        },
        GraphGroup {
            query: "Alpha".into(),
            color: GroupColor::Pink,
        },
    ];
    for _ in 0..6 {
        h.frame(vec![egui::Event::PointerGone]);
    }
    assert_eq!(h.graph.queries.runs, 3, "one filter and two groups, once");
    let ids: Vec<_> = h.graph.data.nodes.iter().map(|n| n.id.as_str()).collect();
    assert_eq!(ids, vec!["a", "b"], "only matching notes are shown");
    assert_eq!(
        h.graph.data.edges,
        vec![(0, 1)],
        "with the link between them"
    );
    assert_eq!(
        h.graph.group_state.colors,
        vec![Some(GroupColor::Pink), None],
        "Gamma is filtered out, so its group colours nothing shown"
    );
    // The legend lists each group with how many shown notes it colours,
    // and the coloured mark is drawn in the group's tone.
    h.text("Gamma · 0");
    h.text("Alpha · 1");
    let pink = filters::group_color(GroupColor::Pink);
    assert_eq!(
        circles_filled(&h, pink).len(),
        2,
        "Alpha's mark and its legend dot"
    );
    // Groups beat folder colours; changing one group runs only that query.
    h.graph.groups[0].query = "Beta".into();
    for _ in 0..4 {
        h.frame(vec![]);
    }
    assert_eq!(h.graph.queries.runs, 4);
    assert_eq!(
        h.graph.group_state.colors,
        vec![Some(GroupColor::Pink), Some(GroupColor::Teal)]
    );
    // Reordering, display changes and redraws run nothing.
    h.graph.groups.swap(0, 1);
    h.graph.arrows = true;
    h.graph.label_zoom = 0.9;
    for _ in 0..4 {
        h.frame(vec![]);
    }
    assert_eq!(h.graph.queries.runs, 4);
    // An unreadable filter is reported and not applied.
    h.graph.query = "\"unclosed".into();
    h.click_text("Controls");
    h.frame(vec![]);
    assert_eq!(h.graph.data.nodes.len(), 4);
    assert!(h
        .shapes()
        .into_iter()
        .any(|s| matches!(s, egui::Shape::Text(t) if t.galley.text().starts_with("Not applied."))));
}

#[test]
fn attachments_and_unresolved_links_are_chosen_by_keyboard_and_files_open() {
    let mut h = Harness::new();
    h.ctx.enable_accesskit();
    h.snapshot = Snapshot::with_files(
        vec![
            Note::new(
                "a".into(),
                "A.md".into(),
                "# Alpha\n\n[[B]] ![[photo.png]] [[Later]]".into(),
            ),
            Note::new("b".into(), "B.md".into(), "# Beta".into()),
        ],
        vec!["img/photo.png".into()],
    );
    h.graph = GraphCanvas {
        attachments: true,
        unresolved: true,
        auto_fit: false,
        ..GraphCanvas::default()
    };
    h.frame(vec![]);
    h.frame(vec![]);
    let kinds: Vec<_> = h
        .graph
        .data
        .nodes
        .iter()
        .map(|n| (n.title.as_str(), n.kind))
        .collect();
    assert_eq!(
        kinds,
        vec![
            ("Alpha", NodeKind::Note),
            ("Beta", NodeKind::Note),
            ("photo.png", NodeKind::File),
            ("Later", NodeKind::Ghost),
        ]
    );
    // Freeze the layout so drawing and keyboard choices are deterministic.
    let (tx, commands) = mpsc::channel();
    h.commands = commands;
    h.graph.worker = Some(Worker {
        tx,
        frame: Arc::new(Mutex::new(Frame {
            positions: vec![
                Vec2::new(-150.0, 0.0),
                Vec2::new(150.0, 0.0),
                Vec2::new(0.0, 120.0),
                Vec2::new(0.0, -120.0),
            ]
            .into(),
            running: false,
        })),
    });
    h.frame(vec![egui::Event::PointerGone]);
    assert!(accessible_label(&h).contains("2 displayed notes. 1 attachments, 1 unresolved links."));
    h.text("2 notes    1 files    1 unresolved    3 links");
    // Attachments are small rounded squares; ghosts hollow rings.
    let squares = h
        .shapes()
        .into_iter()
        .filter(|s| matches!(s, egui::Shape::Rect(r) if r.fill == filters::file_color()))
        .count();
    assert_eq!(squares, 1);
    let rings = h
        .shapes()
        .into_iter()
        .filter(|s| matches!(s, egui::Shape::Circle(c) if c.fill == Color32::TRANSPARENT && c.stroke.color == tint(muted(), 0.9)))
        .count();
    assert_eq!(rings, 1);
    h.focus_graph();
    let beta = h.key(egui::Key::PageDown, egui::Modifiers::NONE).unwrap();
    assert_eq!((beta.note_id.as_str(), beta.file.is_none()), ("b", true));
    h.current = beta.note_id;
    // An attachment is chosen in the graph without leaving the note ...
    assert!(h.key(egui::Key::PageDown, egui::Modifiers::NONE).is_none());
    assert!(accessible_label(&h).contains("Selected: photo.png, img/photo.png"));
    // ... and Enter opens its file.
    let open = h.key(egui::Key::Enter, egui::Modifiers::NONE).unwrap();
    assert_eq!(open.file.as_deref(), Some("img/photo.png"));
    assert!(open.open && open.note_id.is_empty());
    // An unresolved link is chosen; Enter has nothing to open.
    assert!(h.key(egui::Key::PageDown, egui::Modifiers::NONE).is_none());
    assert!(accessible_label(&h).contains("Selected: Later"));
    assert!(h.key(egui::Key::Enter, egui::Modifiers::NONE).is_none());
    // Choosing a note again hands it to the app.
    let alpha = h.key(egui::Key::PageDown, egui::Modifiers::NONE).unwrap();
    assert_eq!(alpha.note_id, "a");
    // Turning both off leaves the notes.
    h.graph.attachments = false;
    h.graph.unresolved = false;
    h.frame(vec![]);
    assert_eq!(h.graph.data.nodes.len(), 2);
    assert!(accessible_label(&h).starts_with("Note graph. 2 displayed notes. Selected"));
}

#[test]
fn labels_follow_the_label_choice_and_sizing_by_links_can_be_turned_off() {
    let mut h = Harness::new();
    h.frame(vec![egui::Event::PointerGone]);
    let shown = |h: &Harness, text: &str| {
        h.shapes()
            .into_iter()
            .any(|s| matches!(s, egui::Shape::Text(t) if t.galley.text() == text))
    };
    // Graph navigation slice: Labels Auto / All / None in the header
    // replace the label zoom threshold. A small graph is labelled in full.
    assert!(shown(&h, "Gamma"), "Auto labels a small graph");
    h.click_text("None");
    h.frame(vec![]);
    // (The note card still names the selected note.)
    assert!(
        !shown(&h, "Gamma") && !shown(&h, "Isolated"),
        "None labels none"
    );
    h.click_text("All");
    h.frame(vec![]);
    assert!(
        shown(&h, "Gamma") && shown(&h, "Isolated"),
        "All labels all"
    );
    // Beta has two links, Isolated none: sized by links they differ.
    let radius = |h: &Harness, i: usize| {
        let at = h.node(i);
        h.shapes()
            .into_iter()
            .filter_map(|s| match s {
                egui::Shape::Circle(c)
                    if c.fill != canvas()
                        && c.fill != Color32::TRANSPARENT
                        && (c.center - at).length() < 0.5 =>
                {
                    Some(c.radius)
                }
                _ => None,
            })
            .next()
            .unwrap()
    };
    assert!(radius(&h, 1) > radius(&h, 3) + 1.0);
    h.graph.size_by_links = false;
    h.frame(vec![]);
    assert_eq!(radius(&h, 1), radius(&h, 3));
    let p = h.graph.preferences();
    assert!(
        !p.size_by_links && p.always_labels,
        "All is saved as before"
    );
    h.graph.labels = LabelMode::None;
    let p = h.graph.preferences();
    assert!(!p.always_labels && p.labels == LabelMode::None);
    assert_eq!(GraphCanvas::from_preferences(&p).labels, LabelMode::None);
}

// ------------------------------------------------ redesign: look and motion

/// A few frames without input: egui itself repaints once after widgets
/// move or the pointer leaves, so only then does a request mean motion.
fn idle(h: &mut Harness) {
    for _ in 0..3 {
        h.frame(vec![]);
    }
}
fn repaint_wanted(h: &Harness) -> bool {
    h.output
        .viewport_output
        .get(&egui::ViewportId::ROOT)
        .is_some_and(|v| v.repaint_delay < Duration::from_secs(1))
}

#[test]
fn the_paper_is_flat_labels_are_titles_with_a_halo_and_hover_fades_the_rest() {
    let mut h = Harness::new();
    h.current = "not-shown".into();
    for _ in 0..3 {
        h.frame(vec![egui::Event::PointerGone]);
    }
    let canvas_rect = h.canvas();
    // No ruling: no line crosses the whole paper.
    let ruled = h.shapes().into_iter().any(|s| match s {
        egui::Shape::LineSegment { points, .. } => {
            (points[0].x - points[1].x).abs() < 0.5
                && (points[1].y - points[0].y).abs() >= canvas_rect.height() - 1.0
        }
        _ => false,
    });
    assert!(!ruled, "the graph paper has no grid");
    // Graph labels slice: a label is its title alone, on a soft plate in
    // the paper colour (so links never run through it), with no halo.
    let copies: Vec<_> = h
        .shapes()
        .into_iter()
        .filter_map(|s| match s {
            egui::Shape::Text(t) if t.galley.text() == "Gamma" => Some((
                t.override_text_color,
                Rect::from_min_size(t.pos, t.galley.size()),
            )),
            _ => None,
        })
        .collect();
    assert_eq!(copies.len(), 1, "one label, no halo copies");
    assert!(copies[0].0.is_none());
    let text = copies[0].1;
    let plate = h.shapes().into_iter().any(|s| {
        matches!(s, egui::Shape::Rect(r)
            if r.rect.contains_rect(text.shrink(0.5))
                && r.rect.width() < text.width() + 12.0
                && r.fill == canvas().gamma_multiply(0.9))
    });
    assert!(plate, "the label sits on a plate");
    assert!(!h.shapes().into_iter().any(
        |s| matches!(s, egui::Shape::Text(t) if t.galley.text().contains('\n') && t.galley.text().starts_with("Gamma"))
    ));
    idle(&mut h);
    assert!(!repaint_wanted(&h), "a settled graph asks for no frames");
    // Hover Beta: it and its neighbours stay, Isolated fades back.
    let fill_at = |h: &Harness, i: usize| {
        let at = h.node(i);
        h.shapes()
            .into_iter()
            .find_map(|s| match s {
                egui::Shape::Circle(c)
                    if c.fill != canvas()
                        && c.fill != Color32::TRANSPARENT
                        && (c.center - at).length() < 0.5 =>
                {
                    Some(c.fill)
                }
                _ => None,
            })
            .unwrap()
    };
    let before = fill_at(&h, 3);
    let alpha_before = fill_at(&h, 0);
    let beta = h.node(1);
    h.frame(vec![egui::Event::PointerMoved(beta)]);
    assert!(repaint_wanted(&h), "the fade animates");
    for _ in 0..30 {
        h.frame(vec![egui::Event::PointerMoved(beta)]);
    }
    assert_ne!(fill_at(&h, 3), before, "Isolated fades back");
    assert_eq!(fill_at(&h, 0), alpha_before, "Alpha, a neighbour, stays");
    let gamma = h
        .shapes()
        .into_iter()
        .any(|s| matches!(s, egui::Shape::Text(t) if t.galley.text() == "Gamma"));
    assert!(gamma, "a neighbour keeps its label while hovering");
    let isolated_label = h
        .shapes()
        .into_iter()
        .any(|s| matches!(s, egui::Shape::Text(t) if t.galley.text() == "Isolated"));
    assert!(!isolated_label, "unrelated labels fade out");
    // The card (not a label) names the path.
    h.text("B.md");
    // Leaving fades everything back, then the graph rests.
    for _ in 0..30 {
        h.frame(vec![egui::Event::PointerGone]);
    }
    assert_eq!(fill_at(&h, 3), before);
    idle(&mut h);
    assert!(!repaint_wanted(&h));
}

#[test]
fn fit_glides_to_the_notes_and_a_dragged_note_follows_the_pointer() {
    let mut h = Harness::new();
    h.graph.initial_fit = false; // the graph was shown and fitted before
    h.graph.zoom = 0.3;
    h.graph.pan = Vec2::new(-200.0, 120.0);
    h.frame(vec![egui::Event::PointerGone]);
    h.click_text("Fit");
    let first = (h.graph.zoom, h.graph.pan);
    assert!(h.graph.auto_fit);
    assert!(repaint_wanted(&h), "the camera is moving");
    for _ in 0..90 {
        h.frame(vec![egui::Event::PointerGone]);
    }
    let settled = (h.graph.zoom, h.graph.pan);
    assert_ne!(first, settled, "Fit glides over several frames");
    assert!(first.0 < settled.0 && settled.0 <= MAX_FIT_ZOOM);
    for i in 0..4 {
        assert!(h.canvas().contains(h.node(i)));
    }
    idle(&mut h);
    assert!(!repaint_wanted(&h), "then rests");
    // Dragging draws the note under the pointer at once.
    let start = h.node(3);
    let end = start + Vec2::new(70.0, -40.0);
    h.frame(vec![
        egui::Event::PointerMoved(start),
        Harness::button(start, true),
    ]);
    h.frame(vec![egui::Event::PointerMoved(end)]);
    h.frame(vec![egui::Event::PointerMoved(end)]);
    let drawn = h.shapes().into_iter().any(|s| match s {
        egui::Shape::Circle(c) => c.fill != canvas() && (c.center - end).length() < 0.5,
        _ => false,
    });
    assert!(drawn, "the dragged mark sits under the pointer");
    h.frame(vec![Harness::button(end, false)]);
    assert!(h
        .commands
        .try_iter()
        .any(|c| matches!(c, Command::Pin(3, None))));
}

#[test]
fn the_local_graph_centres_on_its_note_and_forces_are_saved() {
    let mut h = Harness::new();
    h.click_text("Local");
    for _ in 0..120 {
        h.frame(vec![egui::Event::PointerGone]);
        std::thread::sleep(Duration::from_millis(4));
    }
    let ids: Vec<_> = h.graph.data.nodes.iter().map(|n| n.id.as_str()).collect();
    assert_eq!(ids, vec!["a", "b"]);
    assert!(h.graph.anchored);
    let positions = h.graph.worker.as_ref().unwrap().frame().positions;
    assert_eq!(positions[0], Vec2::ZERO, "the open note holds the middle");
    let centre = h.canvas().center() + Vec2::new(0.0, (FIT_ABOVE - FIT_BELOW) / 2.0);
    assert!(
        (h.node(0) - centre).length() < 2.0,
        "and the view centres on it: {:?} vs {centre:?}",
        h.node(0)
    );
    // Changing the open note re-centres smoothly: nodes glide.
    h.current = "b".into();
    h.frame(vec![]);
    assert!(h.graph.transition.is_some());
    // The four forces are graph settings.
    h.click_text("Controls");
    h.frame(vec![]);
    for name in ["Center force", "Repel force", "Link force", "Link distance"] {
        h.text(name);
    }
    h.graph.forces.center = 0.9;
    h.graph.forces.link = 0.2;
    let p = h.graph.preferences();
    assert_eq!((p.center_force, p.link_force), (0.9, 0.2));
    assert_eq!(GraphCanvas::from_preferences(&p).forces, h.graph.forces);
}

// ------------------------------------------------ graph navigation slice

#[test]
fn zoom_keys_go_to_the_selection_and_its_cluster_and_zero_fits() {
    let mut h = Harness::new();
    h.focus_graph();
    h.graph.zoom = 0.4;
    let chosen = h.key(egui::Key::PageDown, egui::Modifiers::NONE).unwrap();
    h.current = chosen.note_id;
    h.key(egui::Key::Z, egui::Modifiers::NONE);
    assert!(matches!(h.graph.nav.goal, Some(nav::Goal::Node(1, _))));
    for _ in 0..90 {
        h.frame(vec![]);
    }
    assert!(h.graph.zoom > 0.4, "zoomed in");
    assert!(
        (h.node(1) - h.canvas().center()).length() < 3.0,
        "Beta in the middle"
    );
    h.key(egui::Key::Z, egui::Modifiers::SHIFT);
    assert!(
        matches!(h.graph.nav.goal, Some(nav::Goal::Nodes(ref v)) if v.len() == 4),
        "all four notes share the top-level folder"
    );
    h.graph.zoom = 3.0;
    h.key(egui::Key::Num0, egui::Modifiers::NONE);
    assert!(h.graph.auto_fit, "0 fits");
}

#[test]
fn focus_mode_steps_with_tab_goes_back_and_only_these_hides_the_rest() {
    let mut h = Harness::new();
    h.ctx.enable_accesskit();
    // Alpha - Beta - Gamma, and Isolated.
    h.click(h.node(1));
    assert_eq!(h.graph.nav.focus.as_ref().unwrap().centre, "b");
    for _ in 0..3 {
        h.frame(vec![egui::Event::PointerGone]);
    }
    // Tab steps through Beta's neighbours (clockwise from the top), then
    // back to Beta; the stepped-to note is announced.
    let first = h.key(egui::Key::Tab, egui::Modifiers::NONE).unwrap();
    let second = h.key(egui::Key::Tab, egui::Modifiers::NONE).unwrap();
    let mut seen = vec![first.note_id.clone(), second.note_id.clone()];
    seen.sort();
    assert_eq!(seen, vec!["a", "c"]);
    h.current = second.note_id.clone();
    h.frame(vec![]);
    assert!(accessible_label(&h).contains("Locked on Beta, 2 linked notes within 1 hop."));
    // Space locks there (Beta goes to the history); Backspace goes back.
    h.key(egui::Key::Space, egui::Modifiers::NONE);
    assert_eq!(h.graph.nav.focus.as_ref().unwrap().centre, second.note_id);
    assert_eq!(h.graph.nav.focus.as_ref().unwrap().history, vec!["b"]);
    let back = h.key(egui::Key::Backspace, egui::Modifiers::NONE).unwrap();
    assert_eq!(back.note_id, "b");
    h.current = "b".into();
    h.frame(vec![]);
    assert_eq!(h.graph.nav.focus.as_ref().unwrap().centre, "b");
    // Two hops reach the whole chain; "Only these" hides Isolated.
    h.click_text("2 hops");
    assert_eq!(h.graph.focus_hops, 2);
    h.click_text("Only these");
    for _ in 0..3 {
        h.frame(vec![egui::Event::PointerGone]);
    }
    let isolated = h.node(3);
    assert!(
        !h.shapes()
            .into_iter()
            .any(|s| matches!(s, egui::Shape::Circle(c)
            if (c.center - isolated).length() < 0.5 && c.fill != canvas())),
        "Isolated is hidden"
    );
    // Unlock lets go; an outside change of the open note does too.
    h.click_text("Unlock");
    assert!(h.graph.nav.focus.is_none());
    // Graph labels slice: the neighbour list closes with the lock and the
    // view widens again; click Alpha where it is drawn once that settles.
    for _ in 0..90 {
        h.frame(vec![egui::Event::PointerGone]);
    }
    h.click(h.node(0));
    assert!(h.graph.nav.focus.is_some());
    h.current = "a".into();
    h.frame(vec![]);
    h.current = "d".into();
    h.frame(vec![]);
    assert!(h.graph.nav.focus.is_none(), "opened elsewhere: unlocked");
}
