//! Workflow slice: canvas operations that need no window — copying cards
//! (with the connections between them) as JSON Canvas text and pasting
//! them back as copies, aligning and distributing a selection, snapping a
//! moved card to the grid or to other cards' edges, connection arrowheads,
//! groups, heading-scoped note cards and the kind of a file card.
use crate::canvas::{Canvas, Edge, Node, MAX_EDGES, MAX_NODES};
use serde_json::Value;
use std::collections::{BTreeSet, HashMap};

/// The cards `ids` and the connections that join two of them.
pub fn copy_selection(canvas: &Canvas, ids: &BTreeSet<String>) -> Canvas {
    Canvas {
        nodes: canvas
            .nodes
            .iter()
            .filter(|n| ids.contains(&n.id))
            .cloned()
            .collect(),
        edges: canvas
            .edges
            .iter()
            .filter(|e| ids.contains(&e.from_node) && ids.contains(&e.to_node))
            .cloned()
            .collect(),
        extra: Default::default(),
    }
}

/// Cards copied as JSON Canvas text, which other boards and apps read.
pub fn clipboard_text(copied: &Canvas) -> String {
    serde_json::to_string_pretty(copied).unwrap_or_default()
}

/// JSON Canvas text from the clipboard, when it holds at least one card.
pub fn parse_clipboard(text: &str) -> Option<Canvas> {
    let t = text.trim();
    if !t.starts_with('{') || !t.contains("\"nodes\"") {
        return None;
    }
    Canvas::parse(t).ok().filter(|c| !c.nodes.is_empty())
}

/// Bounds (x, y, right, bottom) of some cards.
pub fn bounds<'a>(nodes: impl IntoIterator<Item = &'a Node>) -> Option<(i64, i64, i64, i64)> {
    nodes.into_iter().fold(None, |acc, n| {
        let r = (n.x, n.y, n.x + n.width, n.y + n.height);
        Some(acc.map_or(r, |a: (i64, i64, i64, i64)| {
            (a.0.min(r.0), a.1.min(r.1), a.2.max(r.2), a.3.max(r.3))
        }))
    })
}

/// Add copies of `clip`'s cards to `canvas` with new ids (connections
/// follow their cards), moved so their top-left corner lands at `at`.
/// Returns the new cards' ids; cards past the board's limits are left out.
pub fn paste(canvas: &mut Canvas, clip: &Canvas, at: (i64, i64)) -> Vec<String> {
    let Some((x0, y0, _, _)) = bounds(&clip.nodes) else {
        return Vec::new();
    };
    let (dx, dy) = (at.0 - x0, at.1 - y0);
    let room = MAX_NODES.saturating_sub(canvas.nodes.len());
    let mut ids: HashMap<String, String> = HashMap::new();
    let mut added = Vec::new();
    for n in clip.nodes.iter().take(room) {
        let id = canvas.fresh_id();
        ids.insert(n.id.clone(), id.clone());
        let mut copy = n.clone();
        copy.id = id.clone();
        copy.x = (n.x + dx).clamp(-9_000_000, 9_000_000);
        copy.y = (n.y + dy).clamp(-9_000_000, 9_000_000);
        // Groups first, so they stay beneath the cards they hold.
        if copy.kind == "group" {
            canvas.nodes.insert(0, copy);
        } else {
            canvas.nodes.push(copy);
        }
        added.push(id);
    }
    for e in &clip.edges {
        if canvas.edges.len() >= MAX_EDGES {
            break;
        }
        if let (Some(from), Some(to)) = (ids.get(&e.from_node), ids.get(&e.to_node)) {
            let mut copy = e.clone();
            copy.id = canvas.fresh_id();
            copy.from_node = from.clone();
            copy.to_node = to.clone();
            canvas.edges.push(copy);
        }
    }
    added
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Align {
    Left,
    Centre,
    Right,
    Top,
    Middle,
    Bottom,
}
impl Align {
    pub const ALL: [(Align, &'static str); 6] = [
        (Align::Left, "Align left edges"),
        (Align::Centre, "Align centres"),
        (Align::Right, "Align right edges"),
        (Align::Top, "Align top edges"),
        (Align::Middle, "Align middles"),
        (Align::Bottom, "Align bottom edges"),
    ];
}

/// Line up the cards `ids` (at least two) along one edge or centre of
/// their bounds. Returns whether any card moved.
pub fn align(canvas: &mut Canvas, ids: &BTreeSet<String>, how: Align) -> bool {
    let chosen: Vec<&Node> = canvas
        .nodes
        .iter()
        .filter(|n| ids.contains(&n.id))
        .collect();
    if chosen.len() < 2 {
        return false;
    }
    let Some((x0, y0, x1, y1)) = bounds(chosen) else {
        return false;
    };
    let mut moved = false;
    for n in canvas.nodes.iter_mut().filter(|n| ids.contains(&n.id)) {
        let (x, y) = match how {
            Align::Left => (x0, n.y),
            Align::Right => (x1 - n.width, n.y),
            Align::Centre => ((x0 + x1) / 2 - n.width / 2, n.y),
            Align::Top => (n.x, y0),
            Align::Bottom => (n.x, y1 - n.height),
            Align::Middle => (n.x, (y0 + y1) / 2 - n.height / 2),
        };
        moved |= (x, y) != (n.x, n.y);
        n.x = x;
        n.y = y;
    }
    moved
}

/// Space the cards `ids` (at least three) evenly between the first and the
/// last, keeping the same gap between neighbours. Returns whether any moved.
pub fn distribute(canvas: &mut Canvas, ids: &BTreeSet<String>, horizontal: bool) -> bool {
    let mut chosen: Vec<usize> = (0..canvas.nodes.len())
        .filter(|&i| ids.contains(&canvas.nodes[i].id))
        .collect();
    if chosen.len() < 3 {
        return false;
    }
    let start = |n: &Node| if horizontal { n.x } else { n.y };
    let size = |n: &Node| if horizontal { n.width } else { n.height };
    chosen.sort_by_key(|&i| (start(&canvas.nodes[i]), i));
    let first = &canvas.nodes[chosen[0]];
    let last = &canvas.nodes[*chosen.last().unwrap()];
    let span = start(last) + size(last) - start(first);
    let total: i64 = chosen.iter().map(|&i| size(&canvas.nodes[i])).sum();
    let gaps = (chosen.len() - 1) as i64;
    let gap = (span - total) as f64 / gaps as f64;
    let mut at = start(first) as f64;
    let mut moved = false;
    for &i in &chosen {
        let n = &mut canvas.nodes[i];
        let to = at.round() as i64;
        at += size(n) as f64 + gap;
        let slot = if horizontal { &mut n.x } else { &mut n.y };
        moved |= *slot != to;
        *slot = to;
    }
    moved
}

/// Where a card being dragged to (x, y), sized (w, h), settles: on the
/// grid (`grid` units), or with an edge or centre within `reach` of another
/// card's matching edge or centre. Snapping to cards wins over the grid.
pub fn snap(
    at: (i64, i64),
    size: (i64, i64),
    others: &[(i64, i64, i64, i64)],
    grid: Option<i64>,
    edges: bool,
    reach: i64,
) -> (i64, i64) {
    let (mut x, mut y) = at;
    if let Some(g) = grid.filter(|g| *g > 1) {
        x = (at.0 as f64 / g as f64).round() as i64 * g;
        y = (at.1 as f64 / g as f64).round() as i64 * g;
    }
    if edges {
        let (w, h) = size;
        // Offsets of the moving card's left, centre and right (top, middle, bottom).
        let best = |pos: i64, len: i64, lines: &mut dyn Iterator<Item = i64>| {
            let mine = [0, len / 2, len];
            let mut found: Option<(i64, i64)> = None;
            for line in lines {
                for off in mine {
                    let d = (line - (pos + off)).abs();
                    if d <= reach && found.is_none_or(|(fd, _)| d < fd) {
                        found = Some((d, line - off));
                    }
                }
            }
            found.map(|(_, p)| p)
        };
        if let Some(sx) = best(
            at.0,
            w,
            &mut others
                .iter()
                .flat_map(|&(ox, _, ow, _)| [ox, ox + ow / 2, ox + ow]),
        ) {
            x = sx;
        }
        if let Some(sy) = best(
            at.1,
            h,
            &mut others
                .iter()
                .flat_map(|&(_, oy, _, oh)| [oy, oy + oh / 2, oy + oh]),
        ) {
            y = sy;
        }
    }
    (x, y)
}

/// A connection's arrowheads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Arrows {
    None,
    OneWay,
    Both,
}
impl Arrows {
    pub const ALL: [(Arrows, &'static str); 3] = [
        (Arrows::None, "No arrowheads"),
        (Arrows::OneWay, "Arrow at the end"),
        (Arrows::Both, "Arrows at both ends"),
    ];
}

fn end_is_arrow(e: &Edge, key: &str, default: bool) -> bool {
    match e.extra.get(key).and_then(Value::as_str) {
        Some("arrow") => true,
        Some("none") => false,
        _ => default,
    }
}
/// Whether (start, end) have arrowheads: JSON Canvas draws none at the
/// start and one at the end unless `fromEnd`/`toEnd` say otherwise.
pub fn arrow_ends(e: &Edge) -> (bool, bool) {
    (
        end_is_arrow(e, "fromEnd", false),
        end_is_arrow(e, "toEnd", true),
    )
}
pub fn arrows(e: &Edge) -> Arrows {
    match arrow_ends(e) {
        (false, false) => Arrows::None,
        (true, true) => Arrows::Both,
        _ => Arrows::OneWay,
    }
}
/// Set a connection's arrowheads (only what differs from the defaults is
/// written).
pub fn set_arrows(e: &mut Edge, kind: Arrows) {
    let (from, to) = match kind {
        Arrows::None => (false, false),
        Arrows::OneWay => (false, true),
        Arrows::Both => (true, true),
    };
    if from {
        e.extra
            .insert("fromEnd".into(), Value::String("arrow".into()));
    } else {
        e.extra.remove("fromEnd");
    }
    if to {
        e.extra.remove("toEnd");
    } else {
        e.extra.insert("toEnd".into(), Value::String("none".into()));
    }
}

/// The board's groups: (id, label), by label.
pub fn groups(canvas: &Canvas) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = canvas
        .nodes
        .iter()
        .filter(|n| n.kind == "group")
        .map(|n| {
            (
                n.id.clone(),
                n.label
                    .clone()
                    .filter(|l| !l.trim().is_empty())
                    .unwrap_or_else(|| "Untitled group".into()),
            )
        })
        .collect();
    out.sort_by(|a, b| {
        a.1.to_lowercase()
            .cmp(&b.1.to_lowercase())
            .then(a.0.cmp(&b.0))
    });
    out
}

/// A note card's heading (`subpath` `#Heading`), when it is narrowed to one.
pub fn subpath(n: &Node) -> Option<String> {
    n.extra
        .get("subpath")
        .and_then(Value::as_str)
        .map(|s| s.trim_start_matches('#').trim().to_owned())
        .filter(|s| !s.is_empty())
}
pub fn set_subpath(n: &mut Node, heading: Option<&str>) {
    match heading.map(str::trim).filter(|h| !h.is_empty()) {
        Some(h) => {
            n.extra
                .insert("subpath".into(), Value::String(format!("#{h}")));
        }
        None => {
            n.extra.remove("subpath");
        }
    }
}

/// What a file card shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileKind {
    Note,
    Picture,
    Pdf,
    Audio,
    Video,
    Other,
}
impl FileKind {
    pub fn of(path: &str) -> FileKind {
        let name = path.split(['#', '|']).next().unwrap_or(path);
        let ext = name
            .rsplit_once('.')
            .map(|(_, e)| e.to_lowercase())
            .unwrap_or_default();
        match ext.as_str() {
            "md" => FileKind::Note,
            "png" | "jpg" | "jpeg" | "gif" | "svg" | "webp" | "bmp" | "avif" | "heic" | "heif"
            | "tif" | "tiff" | "ico" => FileKind::Picture,
            "pdf" => FileKind::Pdf,
            "mp3" | "m4a" | "wav" | "ogg" | "flac" | "aac" => FileKind::Audio,
            "mp4" | "m4v" | "mov" | "webm" | "mkv" => FileKind::Video,
            _ => FileKind::Other,
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            FileKind::Note => "Note",
            FileKind::Picture => "Picture",
            FileKind::Pdf => "PDF document",
            FileKind::Audio => "Audio",
            FileKind::Video => "Video",
            FileKind::Other => "File",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn card(id: &str, x: i64, y: i64, w: i64, h: i64) -> Node {
        Node {
            id: id.into(),
            kind: "text".into(),
            x,
            y,
            width: w,
            height: h,
            text: Some(id.to_uppercase()),
            ..Default::default()
        }
    }
    fn board() -> Canvas {
        let mut c = Canvas::default();
        c.nodes = vec![
            card("a", 0, 0, 100, 50),
            card("b", 300, 40, 200, 80),
            card("c", 120, 200, 60, 60),
        ];
        c.edges = vec![
            Edge {
                id: "ab".into(),
                from_node: "a".into(),
                to_node: "b".into(),
                label: Some("then".into()),
                ..Default::default()
            },
            Edge {
                id: "bc".into(),
                from_node: "b".into(),
                to_node: "c".into(),
                ..Default::default()
            },
        ];
        c
    }
    fn set(ids: &[&str]) -> BTreeSet<String> {
        ids.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn copied_cards_round_trip_as_json_canvas_and_paste_as_new_copies() {
        let mut c = board();
        let copied = copy_selection(&c, &set(&["a", "b"]));
        assert_eq!(copied.nodes.len(), 2);
        assert_eq!(copied.edges.len(), 1, "only the connection between them");
        let text = clipboard_text(&copied);
        let back = parse_clipboard(&text).unwrap();
        assert_eq!(back, copied);
        assert!(parse_clipboard("just words").is_none());
        assert!(parse_clipboard("{\"nodes\":[]}").is_none());
        let added = paste(&mut c, &back, (1000, 500));
        assert_eq!(added.len(), 2);
        assert_eq!(c.nodes.len(), 5);
        assert_eq!(c.edges.len(), 3);
        c.validate().unwrap();
        let new: Vec<&Node> = c.nodes.iter().filter(|n| added.contains(&n.id)).collect();
        assert_eq!((new[0].x, new[0].y), (1000, 500));
        assert_eq!((new[1].x, new[1].y), (1300, 540));
        assert!(new.iter().all(|n| !["a", "b"].contains(&n.id.as_str())));
        let e = c.edges.last().unwrap();
        assert_eq!(
            (e.from_node.as_str(), e.to_node.as_str()),
            (added[0].as_str(), added[1].as_str())
        );
        assert_eq!(e.label.as_deref(), Some("then"));
    }

    #[test]
    fn selections_align_and_distribute() {
        let mut c = board();
        assert!(align(&mut c, &set(&["a", "b", "c"]), Align::Left));
        assert!(c.nodes.iter().all(|n| n.x == 0));
        assert!(!align(&mut c, &set(&["a"]), Align::Right), "one card stays");
        let mut c = board();
        align(&mut c, &set(&["a", "b"]), Align::Bottom);
        assert_eq!((c.nodes[0].y + 50, c.nodes[1].y + 80), (120, 120));
        let mut c = board();
        align(&mut c, &set(&["a", "b", "c"]), Align::Centre);
        let centres: Vec<i64> = c.nodes.iter().map(|n| n.x + n.width / 2).collect();
        assert_eq!(centres, [250, 250, 250]);
        let mut c = board();
        align(&mut c, &set(&["a", "c"]), Align::Middle);
        assert_eq!(c.nodes[0].y + 25, c.nodes[2].y + 30);
        // Distribute: equal gaps between a (0–100), c (120–180) and b (300–500).
        let mut c = board();
        assert!(distribute(&mut c, &set(&["a", "b", "c"]), true));
        let x = |id: &str| c.nodes.iter().find(|n| n.id == id).unwrap().x;
        assert_eq!((x("a"), x("c"), x("b")), (0, 170, 300));
        assert!(!distribute(&mut c, &set(&["a", "b"]), true));
        let mut c = board();
        distribute(&mut c, &set(&["a", "b", "c"]), false);
        let y = |id: &str| c.nodes.iter().find(|n| n.id == id).unwrap().y;
        // a 0–50, b 40–120, c 200–260: span 260, cards 190, gaps 35.
        assert_eq!((y("a"), y("b"), y("c")), (0, 85, 200));
    }

    #[test]
    fn dragged_cards_snap_to_the_grid_and_to_other_cards() {
        let others = [(300, 40, 200, 80)];
        assert_eq!(snap((37, 52), (100, 50), &[], Some(20), false, 8), (40, 60));
        // The left edge comes within reach of the other card's left edge.
        assert_eq!(
            snap((305, 400), (100, 50), &others, None, true, 8),
            (300, 400)
        );
        // The right edge meets its left edge.
        assert_eq!(
            snap((196, 400), (100, 50), &others, None, true, 8),
            (200, 400)
        );
        // Middles line up.
        assert_eq!(snap((0, 58), (100, 50), &others, None, true, 8), (0, 55));
        // Out of reach: the grid alone.
        assert_eq!(
            snap((120, 400), (100, 50), &others, Some(20), true, 8),
            (120, 400)
        );
        assert_eq!(
            snap((123, 403), (100, 50), &others, None, false, 8),
            (123, 403)
        );
    }

    #[test]
    fn arrowheads_groups_headings_and_file_kinds() {
        let mut e = Edge::default();
        assert_eq!(
            (arrow_ends(&e), arrows(&e)),
            ((false, true), Arrows::OneWay)
        );
        set_arrows(&mut e, Arrows::Both);
        assert_eq!(arrow_ends(&e), (true, true));
        assert_eq!(e.extra["fromEnd"], "arrow");
        set_arrows(&mut e, Arrows::None);
        assert_eq!((arrow_ends(&e), arrows(&e)), ((false, false), Arrows::None));
        assert_eq!(e.extra["toEnd"], "none");
        set_arrows(&mut e, Arrows::OneWay);
        assert!(e.extra.is_empty(), "the default writes nothing");
        let text = r#"{"nodes":[{"id":"g","type":"group","x":0,"y":0,"width":10,"height":10,"label":"Week"},{"id":"h","type":"group","x":0,"y":0,"width":10,"height":10}],"edges":[]}"#;
        let c = Canvas::parse(text).unwrap();
        assert_eq!(
            groups(&c),
            [
                ("h".to_owned(), "Untitled group".to_owned()),
                ("g".to_owned(), "Week".to_owned())
            ]
        );
        let mut n = card("n", 0, 0, 10, 10);
        assert_eq!(subpath(&n), None);
        set_subpath(&mut n, Some("Goals"));
        assert_eq!(n.extra["subpath"], "#Goals");
        assert_eq!(subpath(&n).as_deref(), Some("Goals"));
        set_subpath(&mut n, None);
        assert!(n.extra.is_empty());
        assert_eq!(FileKind::of("Docs/Spec.PDF"), FileKind::Pdf);
        assert_eq!(FileKind::of("talk.m4a"), FileKind::Audio);
        assert_eq!(FileKind::of("clip.mov"), FileKind::Video);
        assert_eq!(FileKind::of("a.png"), FileKind::Picture);
        assert_eq!(FileKind::of("Plan.md"), FileKind::Note);
        assert_eq!(FileKind::of("data.zip").label(), "File");
    }
}
