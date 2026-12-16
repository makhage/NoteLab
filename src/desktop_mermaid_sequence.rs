//! Sequence diagrams: participants and actors, messages of every arrow
//! kind, notes, `loop`/`alt`/`opt`/`par`/`critical`/`break`/`rect` frames,
//! activation bars, `autonumber` and participant boxes (render slice; frames,
//! activations, numbers, boxes and errors: mermaid slice).
use super::egui::{pos2, Pos2, Rect};
use super::{
    clean_label, fail, parse_color, quote, Align, BoxKind, ParseError, Placed, PlacedBox,
    PlacedLine, PlacedShape, PlacedText, ShapeKind, Tone, Vec2, MAX_DEPTH, MAX_ITEMS,
    MAX_PARTICIPANTS,
};
use std::collections::HashMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Side {
    Over,
    Left,
    Right,
}
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Item {
    Message {
        from: usize,
        to: usize,
        text: String,
        dashed: bool,
        arrow: bool,
        /// `-x`: a cross at the end; `-)`: an open (async) head; `<<->>`:
        /// heads at both ends.
        cross: bool,
        open: bool,
        both: bool,
        /// Its `autonumber` number.
        number: Option<u32>,
        /// mm-polish: a half arrowhead (`-|\`, `-//` …): on the upper
        /// side or not, a stick (open) or filled, at the start or the end.
        half: Option<Half>,
        /// mm-polish: `()` at the sender's or receiver's end (a central
        /// connection, drawn as a small circle on the lifeline).
        central: (bool, bool),
    },
    Note {
        from: usize,
        to: usize,
        text: String,
        side: Side,
    },
}
/// mm-polish: a half arrowhead.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Half {
    pub upper: bool,
    pub stick: bool,
    pub at_start: bool,
}
/// mm-polish: how a participant's head is drawn (`actor` and the
/// `participant X@{ "type": … }` stereotypes).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub(crate) enum Kind {
    #[default]
    Participant,
    Actor,
    Boundary,
    Control,
    Entity,
    Database,
    Collections,
    Queue,
}
impl Kind {
    fn named(t: &str) -> Kind {
        match t
            .trim()
            .trim_matches(['"', '\''])
            .to_ascii_lowercase()
            .as_str()
        {
            "actor" => Kind::Actor,
            "boundary" => Kind::Boundary,
            "control" => Kind::Control,
            "entity" => Kind::Entity,
            "database" => Kind::Database,
            "collections" => Kind::Collections,
            "queue" => Kind::Queue,
            _ => Kind::Participant,
        }
    }
    /// A figure with its name under it (not a box with the name inside).
    fn figure(self) -> bool {
        !matches!(self, Kind::Participant)
    }
}

/// A block around messages: `loop`, `alt`, `opt`, `par`, `critical`,
/// `break` or `rect` (a coloured background).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Frame {
    pub kind: String,
    pub label: String,
    pub color: Option<[u8; 4]>,
}
/// What happens, in order.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Event {
    Item(usize),
    Open(usize),
    /// `else`, `and` or `option` inside a frame, with its label.
    Section(usize, String),
    Close(usize),
    Activate(usize),
    Deactivate(usize),
}
/// `box Colour Label` … `end` around participants.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct PBox {
    pub label: String,
    pub members: Vec<usize>,
    pub color: Option<[u8; 4]>,
}
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Sequence {
    /// Each participant's id and label.
    pub participants: Vec<(String, String)>,
    /// Messages and notes.
    pub items: Vec<Item>,
    pub actors: Vec<bool>,
    pub frames: Vec<Frame>,
    pub events: Vec<Event>,
    pub boxes: Vec<PBox>,
    pub title: Option<String>,
    /// mm-polish: each participant's figure, the message that creates it
    /// (`create`) and the one after which it ends (`destroy`), by item.
    pub kinds: Vec<Kind>,
    pub created: Vec<Option<usize>>,
    pub destroyed: Vec<Option<usize>>,
    /// mm-polish: `mirrorActors` (heads again at the bottom).
    pub mirror: bool,
    /// fin-polish: numbers with decimals (`autonumber 1.5 0.25`), by item.
    pub decimal_numbers: Vec<(usize, String)>,
}

// Mermaid slice (gaps): `par_over` is `par` whose branches overlap in time.
const FRAMES: [&str; 8] = [
    "loop", "alt", "opt", "par", "par_over", "critical", "break", "rect",
];

pub(crate) fn parse(lines: &[(usize, &str)]) -> Result<Sequence, ParseError> {
    let mut seq = Sequence {
        participants: Vec::new(),
        items: Vec::new(),
        actors: Vec::new(),
        frames: Vec::new(),
        events: Vec::new(),
        boxes: Vec::new(),
        title: None,
        kinds: Vec::new(),
        created: Vec::new(),
        destroyed: Vec::new(),
        mirror: true,
        decimal_numbers: Vec::new(),
    };
    let mut index: HashMap<String, usize> = HashMap::new();
    // mm-polish: participants waiting for the message that creates or
    // destroys them.
    let mut creating: Vec<usize> = Vec::new();
    let mut destroying: Vec<usize> = Vec::new();
    let mut stack: Vec<(usize, usize)> = Vec::new();
    let mut open_box: Option<(usize, usize)> = None;
    let mut number: Option<(f64, f64)> = None;
    fn who(
        seq: &mut Sequence,
        index: &mut HashMap<String, usize>,
        id: &str,
        label: Option<&str>,
    ) -> Option<usize> {
        let id = id.trim();
        // mm-polish: `X@{ "type": "database", "alias": "Orders" }`.
        let (id, props) = match id.split_once("@{") {
            Some((a, b)) => (a.trim(), super::props(b.trim_end().trim_end_matches('}'))),
            None => (id, Vec::new()),
        };
        // `(end)` and friends quote a reserved word.
        let id = id
            .strip_prefix('(')
            .and_then(|x| x.strip_suffix(')'))
            .unwrap_or(id)
            .trim();
        if id.is_empty() {
            return None;
        }
        let kind = props
            .iter()
            .find(|(k, _)| k == "type")
            .map(|(_, v)| Kind::named(v));
        let alias = props
            .iter()
            .find(|(k, _)| k == "alias")
            .map(|(_, v)| v.as_str());
        let label = label.or(alias);
        if let Some(&i) = index.get(id) {
            if let Some(l) = label {
                seq.participants[i].1 = clean_label(l);
            }
            if let Some(k) = kind {
                seq.kinds[i] = k;
            }
            return Some(i);
        }
        if seq.participants.len() >= MAX_PARTICIPANTS {
            return None;
        }
        seq.participants
            .push((id.to_owned(), clean_label(label.unwrap_or(id))));
        seq.actors.push(false);
        seq.kinds.push(kind.unwrap_or_default());
        seq.created.push(None);
        seq.destroyed.push(None);
        index.insert(id.to_owned(), seq.participants.len() - 1);
        Some(seq.participants.len() - 1)
    }
    for &(no, line) in lines {
        let st = line.trim();
        if st.is_empty() || st.starts_with("%%") {
            continue;
        }
        if seq.items.len() >= MAX_ITEMS || seq.events.len() >= 4 * MAX_ITEMS {
            break;
        }
        let first = st.split_whitespace().next().unwrap_or("");
        let rest = st[first.len()..].trim();
        match first {
            "participant" | "actor" | "create" => {
                let (kind, rest) = if first == "create" {
                    let k = rest.split_whitespace().next().unwrap_or("");
                    (k, rest[k.len()..].trim())
                } else {
                    (first, rest)
                };
                if !matches!(kind, "participant" | "actor") {
                    return fail(no, "`create` is followed by `participant` or `actor`");
                }
                let i = match rest.split_once(" as ") {
                    Some((id, label)) => who(&mut seq, &mut index, id, Some(label)),
                    None => who(&mut seq, &mut index, rest, None),
                };
                if rest.is_empty() {
                    return fail(no, format!("`{kind}` needs a name"));
                }
                if let Some(i) = i {
                    seq.actors[i] = kind == "actor";
                    if kind == "actor" {
                        seq.kinds[i] = Kind::Actor;
                    }
                    if first == "create" && !creating.contains(&i) {
                        creating.push(i);
                    }
                    if let Some((b, _)) = open_box {
                        if !seq.boxes[b].members.contains(&i) {
                            seq.boxes[b].members.push(i);
                        }
                    }
                }
                continue;
            }
            "Note" | "note" => {
                let Some((place, text)) = rest.split_once(':') else {
                    return fail(no, "a note needs `:` before its text");
                };
                let place = place.trim();
                let (side, names) = if let Some(n) = place.strip_prefix("right of") {
                    (Side::Right, n)
                } else if let Some(n) = place.strip_prefix("left of") {
                    (Side::Left, n)
                } else if let Some(n) = place.strip_prefix("over") {
                    (Side::Over, n)
                } else {
                    return fail(
                        no,
                        "a note is `right of`, `left of` or `over` a participant",
                    );
                };
                let ids: Vec<usize> = names
                    .split(',')
                    .filter_map(|n| who(&mut seq, &mut index, n, None))
                    .collect();
                if let (Some(&a), Some(&b)) = (ids.first(), ids.last()) {
                    seq.events.push(Event::Item(seq.items.len()));
                    seq.items.push(Item::Note {
                        from: a.min(b),
                        to: a.max(b),
                        text: super::wrap(&clean_label(text), 40),
                        side,
                    });
                } else if names.trim().is_empty() {
                    return fail(no, "a note needs a participant to sit by");
                }
                continue;
            }
            k if FRAMES.contains(&k) => {
                if stack.len() >= MAX_DEPTH {
                    return fail(no, format!("blocks nest more than {MAX_DEPTH} deep"));
                }
                let color = if k == "rect" {
                    let c = parse_color(rest).unwrap_or([200, 210, 230]);
                    let a = super::parse_alpha(rest).map_or(70, |a| (a * 255.0) as u8);
                    Some([c[0], c[1], c[2], a.max(30)])
                } else {
                    None
                };
                seq.frames.push(Frame {
                    kind: k.to_owned(),
                    label: if k == "rect" {
                        String::new()
                    } else {
                        clean_label(rest)
                    },
                    color,
                });
                let f = seq.frames.len() - 1;
                seq.events.push(Event::Open(f));
                stack.push((f, no));
                continue;
            }
            "else" | "and" | "option" => {
                let needs = match first {
                    "else" => "alt",
                    "and" => "par",
                    _ => "critical",
                };
                match stack.last() {
                    Some(&(f, _))
                        if seq.frames[f].kind == needs
                            || (needs == "par" && seq.frames[f].kind == "par_over") =>
                    {
                        seq.events.push(Event::Section(f, clean_label(rest)));
                    }
                    _ => return fail(no, format!("`{first}` belongs inside a `{needs}` block")),
                }
                continue;
            }
            "end" => {
                if let Some((f, _)) = stack.pop() {
                    seq.events.push(Event::Close(f));
                } else if open_box.take().is_none() {
                    return fail(no, "`end` has no block to close");
                }
                continue;
            }
            "box" => {
                if open_box.is_some() {
                    return fail(no, "a `box` cannot hold another `box`");
                }
                let word = rest.split_whitespace().next().unwrap_or("");
                let mut alpha = None;
                let (color, label) = if rest.starts_with("rgb") || rest.starts_with("hsl") {
                    let close = rest.find(')').map_or(rest.len(), |i| i + 1);
                    alpha = super::parse_alpha(&rest[..close]);
                    (parse_color(&rest[..close]), rest[close..].trim())
                } else if let Some(c) = parse_color(word) {
                    (Some(c), rest[word.len()..].trim())
                } else if word.eq_ignore_ascii_case("transparent") {
                    (None, rest[word.len()..].trim())
                } else {
                    (None, rest)
                };
                seq.boxes.push(PBox {
                    label: clean_label(label),
                    members: Vec::new(),
                    color: color.map(|c| {
                        let a = alpha.map_or(60, |a| (a * 255.0).round() as u8);
                        [c[0], c[1], c[2], a]
                    }),
                });
                open_box = Some((seq.boxes.len() - 1, no));
                continue;
            }
            "activate" | "deactivate" => {
                if let Some(i) = who(&mut seq, &mut index, rest, None) {
                    seq.events.push(if first == "activate" {
                        Event::Activate(i)
                    } else {
                        Event::Deactivate(i)
                    });
                } else if rest.is_empty() {
                    return fail(no, format!("`{first}` needs a participant"));
                }
                continue;
            }
            "autonumber" => {
                if rest == "off" {
                    number = None;
                } else {
                    // fin-polish: a start and a step, with decimals to
                    // hundredths.
                    let mut nums = rest
                        .split_whitespace()
                        .filter_map(|w| w.parse::<f64>().ok())
                        .filter(|v| v.is_finite() && v.abs() < 1e9);
                    let start = nums.next().unwrap_or(1.0);
                    let step = nums.next().unwrap_or(1.0);
                    number = Some((start, step));
                }
                continue;
            }
            "title" | "title:" => {
                seq.title = Some(clean_label(rest.trim_start_matches(':')));
                continue;
            }
            // mm-polish: the lifeline ends at the next message it takes
            // part in.
            "destroy" => {
                if let Some(i) = who(&mut seq, &mut index, rest, None) {
                    if !destroying.contains(&i) {
                        destroying.push(i);
                    }
                } else if rest.is_empty() {
                    return fail(no, "`destroy` needs a participant");
                }
                continue;
            }
            // Menus of links are never followed.
            "links" | "link" | "properties" | "details" => continue,
            _ => {}
        }
        // A message: `A->>B: text` and its arrow kinds.
        let (head, text) = st.split_once(':').unwrap_or((st, ""));
        // mm-polish: half arrowheads (upper or lower, stick or filled, at
        // the start or the end).
        const HALVES: [(&str, bool, bool, bool, bool); 16] = [
            ("--|\\", true, true, false, false),
            ("-|\\", false, true, false, false),
            ("--|/", true, false, false, false),
            ("-|/", false, false, false, false),
            ("/|--", true, true, false, true),
            ("/|-", false, true, false, true),
            ("\\|--", true, false, false, true),
            ("\\|-", false, false, false, true),
            ("--\\\\", true, true, true, false),
            ("-\\\\", false, true, true, false),
            ("--//", true, false, true, false),
            ("-//", false, false, true, false),
            ("//--", true, true, true, true),
            ("//-", false, true, true, true),
            ("\\\\--", true, false, true, true),
            ("\\\\-", false, false, true, true),
        ];
        // (arrow, dashed, filled head, cross, open, both)
        const ARROWS: [(&str, bool, bool, bool, bool, bool); 10] = [
            ("<<-->>", true, true, false, false, true),
            ("<<->>", false, true, false, false, true),
            ("-->>", true, true, false, false, false),
            ("->>", false, true, false, false, false),
            ("--x", true, false, true, false, false),
            ("-x", false, false, true, false, false),
            ("--)", true, false, false, true, false),
            ("-)", false, false, false, true, false),
            ("-->", true, false, false, false, false),
            ("->", false, false, false, false, false),
        ];
        let half_found = HALVES
            .iter()
            .filter_map(|h| head.find(h.0).map(|i| (i, h)))
            .min_by_key(|(i, h)| (*i, usize::MAX - h.0.len()));
        let found = ARROWS
            .iter()
            .filter_map(|a| head.find(a.0).map(|i| (i, a)))
            .min_by_key(|(i, a)| (*i, usize::MAX - a.0.len()));
        let mut half = None;
        let found = match (half_found, found) {
            (Some((hi, h)), f)
                if f.is_none_or(|(fi, a)| hi < fi || (hi == fi && h.0.len() >= a.0.len())) =>
            {
                half = Some(Half {
                    upper: h.2,
                    stick: h.3,
                    at_start: h.4,
                });
                // A half arrow stands in for a whole one of its line.
                let stand_in: &'static (&str, bool, bool, bool, bool, bool) =
                    if h.1 { &ARROWS[8] } else { &ARROWS[9] };
                Some((hi, stand_in, h.0.len()))
            }
            (_, f) => f.map(|(i, a)| (i, a, a.0.len())),
        };
        let Some((at, &(_, dashed, arrow, cross, open, both), arrow_len)) = found else {
            return fail(
                no,
                format!("`{}` is not a message, a note or a statement", quote(st)),
            );
        };
        let from = head[..at].trim();
        let after = head[at + arrow_len..].trim();
        let activate = after.starts_with('+');
        let deactivate = after.starts_with('-');
        let to = after.trim_start_matches(['+', '-']).trim();
        // mm-polish: central connections, `A()->>()B`.
        let (from, c_from) = match from.strip_suffix("()") {
            Some(f) => (f.trim(), true),
            None => (from, false),
        };
        let (to, c_to) = match to.strip_prefix("()") {
            Some(t) => (t.trim(), true),
            None => (to, false),
        };
        if from.is_empty() || to.is_empty() {
            return fail(
                no,
                "a message needs a participant on both sides of its arrow",
            );
        }
        let (Some(a), Some(b)) = (
            who(&mut seq, &mut index, from, None),
            who(&mut seq, &mut index, to, None),
        ) else {
            continue;
        };
        let n = number.map(|(n, step)| {
            number = Some((n + step, step));
            n
        });
        let n = n.map(|v| {
            let v = (v * 100.0).round() / 100.0;
            if v.fract() != 0.0 || v < 0.0 {
                let text = format!("{v:.2}");
                let text = text.trim_end_matches('0').trim_end_matches('.').to_owned();
                seq.decimal_numbers.push((seq.items.len(), text));
            }
            v.max(0.0) as u32
        });
        let item = seq.items.len();
        // mm-polish: this message creates its receiver, or is the last one
        // a destroyed participant takes part in.
        if let Some(k) = creating.iter().position(|&c| c == b) {
            creating.remove(k);
            seq.created[b] = Some(item);
        }
        for p in [a, b] {
            if let Some(k) = destroying.iter().position(|&c| c == p) {
                destroying.remove(k);
                seq.destroyed[p] = Some(item);
            }
        }
        seq.events.push(Event::Item(item));
        seq.items.push(Item::Message {
            from: a,
            to: b,
            // fin-polish: `sequence.wrap` wraps long messages.
            // fin2: wrapped within the actor width less `wrapPadding`.
            text: if super::setting_flag(&["sequence.wrap", "wrap"]).unwrap_or(false) {
                let room = super::setting(&["sequence.width"], 40.0, 800.0).unwrap_or(150.0)
                    - 2.0 * super::setting(&["sequence.wrapPadding"], 0.0, 100.0).unwrap_or(10.0);
                super::wrap(
                    &clean_label(text),
                    ((room / 4.4).round() as usize).clamp(8, 120),
                )
            } else {
                clean_label(text)
            },
            dashed,
            arrow: arrow && half.is_none(),
            cross,
            open,
            both,
            number: n,
            half,
            central: (c_from, c_to),
        });
        if activate {
            seq.events.push(Event::Activate(b));
        }
        if deactivate {
            seq.events.push(Event::Deactivate(a));
        }
    }
    if let Some(&(f, no)) = stack.last() {
        return fail(
            no,
            format!("`{}` is never closed with `end`", seq.frames[f].kind),
        );
    }
    if let Some((_, no)) = open_box {
        return fail(no, "`box` is never closed with `end`");
    }
    Ok(seq)
}

// ---------------------------------------------------------------- layout

const MARGIN: f32 = 16.0;
const BAR: f32 = 5.0;

struct Open {
    frame: usize,
    top: f32,
    sections: Vec<(f32, String)>,
    left: f32,
    right: f32,
    inner: usize,
}

fn actor_figure(center: Pos2, out: &mut Vec<PlacedShape>) {
    // A person: head, body, arms and legs, in a 30×36 box centred on `center`.
    let top = center.y - 18.0;
    out.push(
        PlacedShape::new(ShapeKind::Ellipse {
            center: pos2(center.x, top + 6.0),
            radius: Vec2::splat(6.0),
        })
        .fill(Tone::Node)
        .stroke(Tone::Accent, 1.3),
    );
    let s = |pts: Vec<Pos2>| PlacedShape::new(ShapeKind::Polyline(pts)).stroke(Tone::Accent, 1.3);
    out.push(s(vec![
        pos2(center.x, top + 12.0),
        pos2(center.x, top + 25.0),
    ]));
    out.push(s(vec![
        pos2(center.x - 11.0, top + 16.0),
        pos2(center.x + 11.0, top + 16.0),
    ]));
    out.push(s(vec![
        pos2(center.x - 9.0, top + 36.0),
        pos2(center.x, top + 25.0),
        pos2(center.x + 9.0, top + 36.0),
    ]));
}

/// mm-polish: a stereotype's figure (`boundary`, `control`, `entity`,
/// `database`, `collections`, `queue`) in a 36 × 36 box on `center`.
fn stereotype_figure(kind: Kind, center: Pos2, out: &mut Vec<PlacedShape>) {
    let c = center;
    let stroke = |s: PlacedShape| s.stroke(Tone::Accent, 1.4);
    let circle = |at: Pos2, r: f32| {
        PlacedShape::new(ShapeKind::Ellipse {
            center: at,
            radius: Vec2::splat(r),
        })
        .fill(Tone::Node)
    };
    match kind {
        Kind::Boundary => {
            out.push(stroke(PlacedShape::new(ShapeKind::Polyline(vec![
                pos2(c.x - 16.0, c.y - 10.0),
                pos2(c.x - 16.0, c.y + 10.0),
            ]))));
            out.push(stroke(PlacedShape::new(ShapeKind::Polyline(vec![
                pos2(c.x - 16.0, c.y),
                pos2(c.x - 6.0, c.y),
            ]))));
            out.push(stroke(circle(pos2(c.x + 4.0, c.y), 10.0)));
        }
        Kind::Control => {
            out.push(stroke(circle(pos2(c.x, c.y + 2.0), 11.0)));
            out.push(
                PlacedShape::new(ShapeKind::Polygon(vec![
                    pos2(c.x + 1.0, c.y - 15.0),
                    pos2(c.x + 7.0, c.y - 9.0),
                    pos2(c.x + 1.0, c.y - 4.5),
                ]))
                .fill(Tone::Accent),
            );
        }
        Kind::Entity => {
            out.push(stroke(circle(pos2(c.x, c.y - 2.0), 11.0)));
            out.push(stroke(PlacedShape::new(ShapeKind::Polyline(vec![
                pos2(c.x - 12.0, c.y + 12.0),
                pos2(c.x + 12.0, c.y + 12.0),
            ]))));
        }
        Kind::Database => {
            let (rx, ry) = (13.0, 4.5);
            let (t, b) = (c.y - 13.0, c.y + 13.0);
            let mut body = vec![pos2(c.x - rx, t)];
            for i in 0..=12 {
                let a = std::f32::consts::PI * i as f32 / 12.0;
                body.push(pos2(c.x - rx * a.cos(), b + ry * a.sin()));
            }
            body.push(pos2(c.x + rx, t));
            out.push(stroke(
                PlacedShape::new(ShapeKind::Polygon(body)).fill(Tone::Node),
            ));
            out.push(stroke(
                PlacedShape::new(ShapeKind::Ellipse {
                    center: pos2(c.x, t),
                    radius: Vec2::new(rx, ry),
                })
                .fill(Tone::Node),
            ));
        }
        Kind::Collections => {
            for o in [5.0, 0.0] {
                out.push(stroke(
                    PlacedShape::new(ShapeKind::Rect {
                        rect: Rect::from_center_size(
                            pos2(c.x + o - 2.5, c.y - o + 2.5),
                            Vec2::new(26.0, 20.0),
                        ),
                        radius: 2.0,
                    })
                    .fill(Tone::Node),
                ));
            }
        }
        Kind::Queue => {
            let (rx, ry) = (4.5, 10.0);
            let (l, r) = (c.x - 15.0, c.x + 15.0);
            let mut body = vec![pos2(r, c.y - ry)];
            for i in 0..=12 {
                let a = std::f32::consts::PI * i as f32 / 12.0;
                body.push(pos2(l - rx * a.sin(), c.y - ry * a.cos()));
            }
            body.push(pos2(r, c.y + ry));
            out.push(stroke(
                PlacedShape::new(ShapeKind::Polygon(body)).fill(Tone::Node),
            ));
            out.push(stroke(
                PlacedShape::new(ShapeKind::Ellipse {
                    center: pos2(r, c.y),
                    radius: Vec2::new(rx, ry),
                })
                .fill(Tone::Node),
            ));
        }
        Kind::Participant | Kind::Actor => {}
    }
}

/// Lay out a sequence diagram: participants in columns, messages, notes and
/// frames in rows, lifelines between the heads at top and bottom.
pub(crate) fn layout_sequence(seq: &Sequence, measure: &dyn Fn(&str) -> Vec2) -> Placed {
    // fin2: `actorFontFamily`, `messageFontFamily` and `noteFontFamily`:
    // those labels are measured and drawn in the face named.
    let (actor_font, m_actor) =
        super::typefaces::measure_for(&["sequence.actorFontFamily"], measure);
    let (msg_font, m_msg) = super::typefaces::measure_for(&["sequence.messageFontFamily"], measure);
    let (note_font, m_note) = super::typefaces::measure_for(&["sequence.noteFontFamily"], measure);
    let mut own_fonts: Vec<(usize, String)> = Vec::new();
    let n = seq.participants.len();
    let mut placed = Placed::default();
    if n == 0 {
        placed.size = Vec2::new(100.0, 40.0);
        return placed;
    }
    // fin-polish: the diagram's settings (Mermaid's defaults give Note
    // Lab's own spacing) and theme variables.
    use super::{setting, var_tone};
    let k_actor = setting(&["sequence.actorFontSize"], 6.0, 48.0).map_or(1.0, |v| v / 14.0);
    let k_note = setting(&["sequence.noteFontSize"], 6.0, 48.0).map_or(1.0, |v| v / 14.0);
    let k_msg = setting(&["sequence.messageFontSize"], 6.0, 48.0).map_or(1.0, |v| v / 16.0);
    let actor_gap = setting(&["sequence.actorMargin"], 0.0, 400.0).map_or(36.0, |v| v * 0.72);
    let min_w = setting(&["sequence.width"], 20.0, 600.0).map_or(90.0, |v| v * 0.6);
    let min_h = setting(&["sequence.height"], 10.0, 300.0).map_or(0.0, |v| v * 0.5);
    let msg_gap = setting(&["sequence.messageMargin"], 0.0, 200.0).map_or(20.0, |v| v * 0.57);
    let note_pad = setting(&["sequence.noteMargin"], 0.0, 80.0)
        .map_or(Vec2::new(20.0, 12.0), |v| Vec2::new(2.0 * v, 1.2 * v));
    let box_pad = setting(&["sequence.boxMargin"], 0.0, 80.0).map_or(12.0, |v| v * 1.2);
    let right_angles = super::setting_flag(&["sequence.rightAngles"]).unwrap_or(false);
    let actor_ink = var_tone("actorTextColor");
    let life_tone = var_tone("actorLineColor");
    let msg_ink = var_tone("signalTextColor");
    let label_fill = var_tone("labelBoxBkgColor");
    let label_line = var_tone("labelBoxBorderColor");
    let label_ink = var_tone("labelTextColor");
    let loop_ink = var_tone("loopTextColor");
    let bar_fill = var_tone("activationBkgColor");
    let bar_line = var_tone("activationBorderColor");
    let number_ink = var_tone("sequenceNumberColor");
    let note_line = var_tone("noteBorderColor");
    let note_ink = var_tone("noteTextColor");
    let label_sizes: Vec<Vec2> = seq
        .participants
        .iter()
        .map(|(_, l)| m_actor(&super::label::bold(l)) * k_actor)
        .collect();
    let kind = |i: usize| {
        if seq.actors[i] {
            Kind::Actor
        } else {
            seq.kinds.get(i).copied().unwrap_or_default()
        }
    };
    let widths: Vec<f32> = (0..n)
        .map(|i| {
            if kind(i).figure() {
                label_sizes[i].x.max(40.0) + 8.0
            } else {
                (label_sizes[i].x + 28.0).max(min_w)
            }
        })
        .collect();
    let box_h = (label_sizes.iter().map(|s| s.y).fold(0.0, f32::max) + 18.0).max(min_h);
    let actor_h = 40.0 + label_sizes.iter().map(|s| s.y).fold(0.0, f32::max);
    let head_h = if (0..n).any(|i| kind(i).figure()) {
        box_h.max(32.0).max(actor_h)
    } else {
        box_h.max(32.0)
    };
    // Centre distances between neighbouring columns.
    let mut gap: Vec<f32> = (0..n.saturating_sub(1))
        .map(|i| widths[i] / 2.0 + widths[i + 1] / 2.0 + actor_gap)
        .collect();
    let mut left_room = widths[0] / 2.0;
    let mut right_room = widths[n - 1] / 2.0;
    for item in &seq.items {
        match item {
            Item::Message { from, to, text, .. } => {
                let w = m_msg(text).x * k_msg;
                let (a, b) = (*from.min(to), *from.max(to));
                if a == b {
                    let need = 48.0 + w + 16.0;
                    if a + 1 < n {
                        gap[a] = gap[a].max(need);
                    } else {
                        right_room = right_room.max(need);
                    }
                    continue;
                }
                let need = (w + 44.0) / (b - a) as f32;
                for g in gap.iter_mut().take(b).skip(a) {
                    *g = g.max(need);
                }
            }
            Item::Note {
                from,
                to,
                text,
                side,
            } => {
                let w = m_note(text).x * k_note + note_pad.x;
                match side {
                    Side::Right => {
                        if *to + 1 < n {
                            gap[*to] = gap[*to].max(w + 30.0);
                        } else {
                            right_room = right_room.max(w + 20.0);
                        }
                    }
                    Side::Left => {
                        if *from > 0 {
                            gap[*from - 1] = gap[*from - 1].max(w + 30.0);
                        } else {
                            left_room = left_room.max(w + 20.0);
                        }
                    }
                    Side::Over if from == to => {
                        let half = w.max(90.0) / 2.0;
                        if *from > 0 {
                            gap[*from - 1] =
                                gap[*from - 1].max(half + widths[*from - 1] / 2.0 + 10.0);
                        } else {
                            left_room = left_room.max(half + 8.0);
                        }
                        if *from + 1 < n {
                            gap[*from] = gap[*from].max(half + widths[*from + 1] / 2.0 + 10.0);
                        } else {
                            right_room = right_room.max(half + 8.0);
                        }
                    }
                    Side::Over => {}
                }
            }
        }
    }
    // Frames reach a little past their outermost participants.
    let deepest = seq
        .events
        .iter()
        .fold((0usize, 0usize), |(d, m), e| match e {
            Event::Open(_) => (d + 1, m.max(d + 1)),
            Event::Close(_) => (d.saturating_sub(1), m),
            _ => (d, m),
        });
    let frame_room = 14.0 + 8.0 * deepest.1 as f32;
    left_room = left_room.max(frame_room + 8.0);
    right_room = right_room.max(frame_room + 8.0);
    let mut x = vec![0f32; n];
    x[0] = MARGIN + left_room;
    for i in 1..n {
        x[i] = x[i - 1] + gap[i - 1];
    }
    let width = x[n - 1] + right_room + MARGIN;
    // Participant boxes (`box … end`) sit behind their columns.
    let box_label_h = if seq.boxes.iter().any(|b| !b.label.is_empty()) {
        measure("Ag").y + 8.0
    } else if seq.boxes.is_empty() {
        0.0
    } else {
        4.0
    };
    let mut y0 = MARGIN;
    if let Some(t) = seq.title.as_deref().filter(|t| !t.trim().is_empty()) {
        let s = measure(t) * 1.25;
        placed.texts.push(
            PlacedText::new(t, pos2(width / 2.0, MARGIN + s.y / 2.0))
                .size(1.25)
                .strong()
                .color(Tone::Ink),
        );
        y0 += s.y + 12.0;
    }
    let head_top = y0 + box_label_h;
    let mut back_frames: Vec<PlacedShape> = Vec::new();
    let mut bars: Vec<PlacedShape> = Vec::new();
    let mut front: Vec<PlacedShape> = Vec::new();
    let mut lines: Vec<PlacedLine> = Vec::new();
    let mut texts: Vec<PlacedText> = Vec::new();
    let mut y = head_top + head_h + 22.0;
    let mut open: Vec<Open> = Vec::new();
    let mut active: Vec<Vec<f32>> = vec![Vec::new(); n];
    let mut gaps_in_life: Vec<Vec<(f32, f32)>> = vec![Vec::new(); n];
    let mut last_arrow: Option<(f32, usize, usize)> = None;
    // mm-polish: where each lifeline starts (below a head drawn where the
    // participant is created) and ends (where it is destroyed).
    let mut life_start: Vec<Option<f32>> = vec![None; n];
    let mut life_end: Vec<Option<f32>> = vec![None; n];
    let mut created_heads: Vec<(usize, f32)> = Vec::new();
    let widen = |open: &mut Vec<Open>, l: f32, r: f32| {
        if let Some(o) = open.last_mut() {
            o.left = o.left.min(l);
            o.right = o.right.max(r);
        }
    };
    let bar_x = |p: usize, depth: usize| x[p] + depth.saturating_sub(1) as f32 * BAR;
    for (ei, ev) in seq.events.iter().enumerate() {
        match ev {
            Event::Item(k) => match &seq.items[*k] {
                Item::Message {
                    from,
                    to,
                    text,
                    dashed,
                    arrow,
                    cross,
                    open: async_head,
                    both,
                    number,
                    half,
                    central,
                } => {
                    let (from, to) = (*from, *to);
                    let creates = seq.created.get(to).copied().flatten() == Some(*k);
                    if creates {
                        // Room for the head that appears here.
                        y += (head_h - measure("Ag").y).max(0.0) / 2.0;
                    }
                    let t = if text.is_empty() {
                        Vec2::ZERO
                    } else {
                        m_msg(text) * k_msg
                    };
                    // Activations that start with this message count for its ends.
                    let starting = seq.events[ei + 1..]
                        .iter()
                        .take(2)
                        .filter(|e| matches!(e, Event::Activate(p) if *p == to))
                        .count();
                    let ds = active[from].len();
                    let dt = active[to].len() + starting;
                    let line_y = y + t.y + 6.0;
                    let mut pts;
                    if from == to {
                        let sx = if ds > 0 {
                            bar_x(from, ds) + BAR
                        } else {
                            x[from]
                        };
                        let ex = if dt > 0 { bar_x(to, dt) + BAR } else { x[to] };
                        // fin-polish: a curve back to the lifeline unless
                        // `rightAngles` asks for square corners.
                        pts = if right_angles {
                            vec![
                                pos2(sx, line_y),
                                pos2(x[from] + 40.0, line_y),
                                pos2(x[from] + 40.0, line_y + 18.0),
                                pos2(ex, line_y + 18.0),
                            ]
                        } else {
                            let (a, b) = (pos2(sx, line_y), pos2(ex, line_y + 18.0));
                            let (c1, c2) = (
                                pos2(x[from] + 52.0, line_y - 4.0),
                                pos2(x[from] + 52.0, line_y + 22.0),
                            );
                            let mut v = vec![a];
                            for k in 1..=14 {
                                let t = k as f32 / 14.0;
                                let u = 1.0 - t;
                                let q = a.to_vec2() * (u * u * u)
                                    + c1.to_vec2() * (3.0 * u * u * t)
                                    + c2.to_vec2() * (3.0 * u * t * t)
                                    + b.to_vec2() * (t * t * t);
                                v.push(q.to_pos2());
                            }
                            v
                        };
                        if !text.is_empty() {
                            texts.push({
                                let mut m = PlacedText::new(
                                    text.clone(),
                                    pos2(x[from] + 46.0 + t.x / 2.0, y + t.y / 2.0 + 2.0),
                                )
                                .align(Align::Left)
                                .size(k_msg)
                                .ground();
                                m.color = msg_ink;
                                m
                            });
                            if let Some(f) = &msg_font {
                                own_fonts.push((texts.len() - 1, f.clone()));
                            }
                        }
                        widen(&mut open, x[from] - 10.0, x[from] + 52.0 + t.x);
                        y = line_y + 18.0 + 18.0;
                    } else {
                        let right = x[to] > x[from];
                        let sx = if ds > 0 {
                            bar_x(from, ds) + if right { BAR } else { -BAR }
                        } else {
                            x[from]
                        };
                        let mut ex = if dt > 0 {
                            bar_x(to, dt) + if right { -BAR } else { BAR }
                        } else {
                            x[to]
                        };
                        // A created participant's head appears on the
                        // message, which ends at its side.
                        if creates {
                            let half_w = if kind(to).figure() {
                                18.0
                            } else {
                                widths[to] / 2.0
                            };
                            ex = x[to] + if right { -half_w } else { half_w };
                            let top = line_y
                                - if kind(to).figure() {
                                    18.0
                                } else {
                                    head_h / 2.0
                                };
                            created_heads.push((to, top));
                            life_start[to] = Some(top + head_h);
                        }
                        pts = vec![pos2(sx, line_y), pos2(ex, line_y)];
                        if !text.is_empty() {
                            texts.push({
                                let mut m = PlacedText::new(
                                    text.clone(),
                                    pos2((x[from] + x[to]) / 2.0, y + t.y / 2.0),
                                )
                                .size(k_msg)
                                .ground();
                                m.color = msg_ink;
                                m
                            });
                            if let Some(f) = &msg_font {
                                own_fonts.push((texts.len() - 1, f.clone()));
                            }
                        }
                        widen(&mut open, x[from].min(x[to]), x[from].max(x[to]));
                        y = line_y + msg_gap;
                        if creates {
                            y = y.max(line_y + head_h / 2.0 + 16.0);
                        }
                    }
                    // mm-polish: a destroyed lifeline ends here, crossed.
                    for p in [from, to] {
                        if seq.destroyed.get(p).copied().flatten() == Some(*k) {
                            life_end[p] = Some(line_y);
                            let c = pos2(x[p], line_y);
                            for (a, b) in [
                                (Vec2::new(-7.0, -7.0), Vec2::new(7.0, 7.0)),
                                (Vec2::new(-7.0, 7.0), Vec2::new(7.0, -7.0)),
                            ] {
                                front.push(
                                    PlacedShape::new(ShapeKind::Polyline(vec![c + a, c + b]))
                                        .stroke(Tone::Crit, 2.2),
                                );
                            }
                        }
                    }
                    // mm-polish: central connections sit on the lifeline.
                    for (on, at) in [(central.0, pts[0]), (central.1, pts[pts.len() - 1])] {
                        if on {
                            front.push(
                                PlacedShape::new(ShapeKind::Ellipse {
                                    center: at,
                                    radius: Vec2::splat(4.0),
                                })
                                .fill(Tone::Node)
                                .stroke(Tone::Line, 1.3),
                            );
                        }
                    }
                    // mm-polish: half arrowheads.
                    if let Some(h) = half {
                        let (tip, before) = if h.at_start {
                            (pts[0], pts[1])
                        } else {
                            (pts[pts.len() - 1], pts[pts.len() - 2])
                        };
                        let d = (tip - before).normalized();
                        let up = Vec2::new(0.0, if h.upper { -1.0 } else { 1.0 });
                        let wing = tip - d * 10.0 + up * 5.5;
                        if h.stick {
                            front.push(
                                PlacedShape::new(ShapeKind::Polyline(vec![wing, tip]))
                                    .stroke(Tone::Line, 1.5),
                            );
                        } else {
                            front.push(
                                PlacedShape::new(ShapeKind::Polygon(vec![
                                    tip,
                                    tip - d * 10.0,
                                    wing,
                                ]))
                                .fill(Tone::Line),
                            );
                        }
                    }
                    if let Some(num) = number {
                        let c = pts[0];
                        // fin-polish: decimal numbers, `sequenceNumberColor`.
                        let label = seq
                            .decimal_numbers
                            .iter()
                            .find(|(i, _)| i == k)
                            .map_or_else(|| num.to_string(), |(_, t)| t.clone());
                        let r =
                            (measure(&super::label::bold(&label)).x * 0.75 / 2.0 + 3.5).max(8.5);
                        front.push(
                            PlacedShape::new(ShapeKind::Ellipse {
                                center: c,
                                radius: Vec2::new(r, 8.5),
                            })
                            .fill(Tone::Accent),
                        );
                        texts.push(
                            PlacedText::new(label, c)
                                .size(0.75)
                                .strong()
                                .color(number_ink.unwrap_or(Tone::Paper)),
                        );
                        if pts.len() == 2 {
                            let dir = (pts[1].x - pts[0].x).signum();
                            pts[0].x += dir * 8.5;
                        }
                    }
                    let tip = pts[pts.len() - 1];
                    let before = pts[pts.len() - 2];
                    let d = (tip - before).normalized();
                    if *cross {
                        let c = tip - d * 5.0;
                        for (a, b) in [
                            (Vec2::new(-4.5, -4.5), Vec2::new(4.5, 4.5)),
                            (Vec2::new(-4.5, 4.5), Vec2::new(4.5, -4.5)),
                        ] {
                            front.push(
                                PlacedShape::new(ShapeKind::Polyline(vec![c + a, c + b]))
                                    .stroke(Tone::Line, 1.6),
                            );
                        }
                    }
                    if *async_head {
                        let nrm = Vec2::new(-d.y, d.x);
                        front.push(
                            PlacedShape::new(ShapeKind::Polyline(vec![
                                tip - d * 9.0 + nrm * 4.5,
                                tip,
                                tip - d * 9.0 - nrm * 4.5,
                            ]))
                            .stroke(Tone::Line, 1.4),
                        );
                    }
                    let mut line = PlacedLine::new(pts);
                    line.arrow_end = *arrow;
                    line.arrow_start = *both;
                    line.dashed = *dashed;
                    lines.push(line);
                    last_arrow = Some((line_y, from, to));
                }
                Item::Note {
                    from,
                    to,
                    text,
                    side,
                } => {
                    let t = m_note(text) * k_note + note_pad;
                    let rect = match side {
                        Side::Right => Rect::from_min_size(pos2(x[*to] + 12.0, y), t),
                        Side::Left => Rect::from_min_size(pos2(x[*from] - 12.0 - t.x, y), t),
                        Side::Over => {
                            let (l, r) = if from == to {
                                (x[*from] - 45.0, x[*from] + 45.0)
                            } else {
                                (x[*from] - 40.0, x[*to] + 40.0)
                            };
                            let w = (r - l).max(t.x);
                            let mid = (l + r) / 2.0;
                            Rect::from_min_size(pos2(mid - w / 2.0, y), Vec2::new(w, t.y))
                        }
                    };
                    let mut nb = PlacedBox::new(rect, BoxKind::Note);
                    if note_line.is_some() {
                        nb.paint = Some(super::Paint {
                            fill: Some(Tone::Note),
                            stroke: note_line,
                        });
                    }
                    placed.boxes.push(nb);
                    let mut nt = PlacedText::new(text.clone(), rect.center()).size(k_note);
                    nt.color = note_ink;
                    texts.push(nt);
                    if let Some(f) = &note_font {
                        own_fonts.push((texts.len() - 1, f.clone()));
                    }
                    widen(&mut open, rect.left(), rect.right());
                    y = rect.bottom() + 14.0;
                    last_arrow = None;
                }
            },
            Event::Open(f) => {
                let rect_frame = seq.frames[*f].kind == "rect";
                y += 4.0;
                open.push(Open {
                    frame: *f,
                    top: y,
                    sections: Vec::new(),
                    left: f32::INFINITY,
                    right: f32::NEG_INFINITY,
                    inner: 0,
                });
                y += if rect_frame { 10.0 } else { 30.0 };
                last_arrow = None;
            }
            Event::Section(_, label) => {
                y += 4.0;
                if let Some(o) = open.last_mut() {
                    o.sections.push((y, label.clone()));
                }
                y += if label.is_empty() { 12.0 } else { 30.0 };
                last_arrow = None;
            }
            Event::Close(_) => {
                y += 8.0;
                let Some(o) = open.pop() else { continue };
                let frame = &seq.frames[o.frame];
                let pad = box_pad + 8.0 * o.inner as f32;
                let (mut l, mut r) = if o.left.is_finite() {
                    (o.left - pad, o.right + pad)
                } else {
                    (x[0] - 30.0, x[0] + 30.0)
                };
                // Mermaid slice (gaps): `par_over` reads `par` on its tab.
                let tab_text = if frame.kind == "par_over" {
                    "par".to_owned()
                } else {
                    frame.kind.clone()
                };
                // fin2: `sequence.boxTextMargin` around the tab's word.
                let tab = measure(&super::label::bold(&tab_text)).x * 0.9
                    + 8.0
                    + 2.0 * super::setting(&["sequence.boxTextMargin"], 0.0, 40.0).unwrap_or(5.0);
                let label_w = if frame.label.is_empty() {
                    0.0
                } else {
                    measure(&format!("[{}]", frame.label)).x + 12.0
                };
                r = r.max(l + tab + label_w + 12.0);
                l = l.max(4.0);
                let rect = Rect::from_min_max(pos2(l, o.top), pos2(r, y));
                if let Some(c) = frame.color {
                    back_frames.push(
                        PlacedShape::new(ShapeKind::Rect { rect, radius: 4.0 })
                            .fill(Tone::Rgb(c[0], c[1], c[2], c[3]))
                            .back(),
                    );
                } else {
                    back_frames.push(
                        PlacedShape::new(ShapeKind::Rect { rect, radius: 3.0 })
                            .stroke(label_line.unwrap_or(Tone::Line), 1.0)
                            .back(),
                    );
                    let th = 20.0;
                    front.push(
                        PlacedShape::new(ShapeKind::Polygon(vec![
                            pos2(l, o.top),
                            pos2(l + tab, o.top),
                            pos2(l + tab, o.top + th - 6.0),
                            pos2(l + tab - 6.0, o.top + th),
                            pos2(l, o.top + th),
                        ]))
                        .fill(label_fill.unwrap_or(Tone::Group))
                        .stroke(label_line.unwrap_or(Tone::Line), 1.0),
                    );
                    texts.push(
                        PlacedText::new(tab_text, pos2(l + tab / 2.0 - 2.0, o.top + th / 2.0))
                            .strong()
                            .size(0.9)
                            .color(label_ink.unwrap_or(Tone::Ink)),
                    );
                    if !frame.label.is_empty() {
                        let s = format!("[{}]", frame.label);
                        let w = measure(&s).x;
                        texts.push(
                            PlacedText::new(s, pos2(l + tab + 8.0 + w / 2.0, o.top + th / 2.0))
                                .color(loop_ink.unwrap_or(Tone::Muted))
                                .align(Align::Left)
                                .ground(),
                        );
                    }
                    for (sy, label) in &o.sections {
                        back_frames.push(
                            PlacedShape::new(ShapeKind::Polyline(vec![pos2(l, *sy), pos2(r, *sy)]))
                                .stroke(Tone::Line, 1.0)
                                .dashed()
                                .back(),
                        );
                        if !label.is_empty() {
                            texts.push(
                                PlacedText::new(
                                    format!("[{label}]"),
                                    pos2((l + r) / 2.0, sy + 12.0),
                                )
                                .color(Tone::Muted)
                                .ground(),
                            );
                        }
                    }
                }
                if let Some(parent) = open.last_mut() {
                    parent.left = parent.left.min(l);
                    parent.right = parent.right.max(r);
                    parent.inner = parent.inner.max(o.inner + 1);
                }
                y += 10.0;
                last_arrow = None;
            }
            Event::Activate(p) => {
                let start = match last_arrow {
                    Some((ay, a, b)) if a == *p || b == *p => ay,
                    _ => y - 6.0,
                };
                if active[*p].len() < 8 {
                    active[*p].push(start);
                }
            }
            Event::Deactivate(p) => {
                let end = match last_arrow {
                    Some((ay, a, b)) if a == *p || b == *p => ay,
                    _ => y - 6.0,
                };
                let depth = active[*p].len();
                if let Some(start) = active[*p].pop() {
                    let cx = bar_x(*p, depth);
                    let rect = Rect::from_min_max(
                        pos2(cx - BAR, start),
                        pos2(cx + BAR, end.max(start + 8.0)),
                    );
                    if depth == 1 {
                        gaps_in_life[*p].push((rect.top(), rect.bottom()));
                    }
                    bars.push(
                        PlacedShape::new(ShapeKind::Rect { rect, radius: 1.0 })
                            .fill(bar_fill.unwrap_or(Tone::Node))
                            .stroke(bar_line.unwrap_or(Tone::Line), 1.0)
                            .back(),
                    );
                }
            }
        }
    }
    // Activations still open run to the end.
    for p in 0..n {
        while let Some(start) = active[p].pop() {
            let depth = active[p].len() + 1;
            let cx = bar_x(p, depth);
            let rect = Rect::from_min_max(
                pos2(cx - BAR, start),
                pos2(cx + BAR, (y - 4.0).max(start + 8.0)),
            );
            if depth == 1 {
                gaps_in_life[p].push((rect.top(), rect.bottom()));
            }
            bars.push(
                PlacedShape::new(ShapeKind::Rect { rect, radius: 1.0 })
                    .fill(bar_fill.unwrap_or(Tone::Node))
                    .stroke(bar_line.unwrap_or(Tone::Line), 1.0)
                    .back(),
            );
        }
    }
    let bottom_top = y + 8.0;
    let mut back: Vec<PlacedShape> = Vec::new();
    for b in &seq.boxes {
        if b.members.is_empty() {
            continue;
        }
        let l = b
            .members
            .iter()
            .map(|&i| x[i] - widths[i] / 2.0)
            .fold(f32::INFINITY, f32::min)
            - 10.0;
        let r = b
            .members
            .iter()
            .map(|&i| x[i] + widths[i] / 2.0)
            .fold(f32::NEG_INFINITY, f32::max)
            + 10.0;
        let rect = Rect::from_min_max(pos2(l, y0 - 4.0), pos2(r, bottom_top + head_h + 6.0));
        let fill = b
            .color
            .map_or(Tone::Group, |c| Tone::Rgb(c[0], c[1], c[2], c[3]));
        back.push(
            PlacedShape::new(ShapeKind::Rect { rect, radius: 6.0 })
                .fill(fill)
                .stroke(Tone::Quiet, 1.0)
                .back(),
        );
        if !b.label.is_empty() {
            texts.push(
                PlacedText::new(
                    b.label.clone(),
                    pos2(rect.center().x, y0 + box_label_h / 2.0 - 2.0),
                )
                .strong()
                .color(Tone::Ink),
            );
        }
    }
    back.extend(back_frames);
    back.extend(bars);
    for i in 0..n {
        // mm-polish: heads at the top (or where created) and, unless
        // `mirrorActors` is off or the participant was destroyed, again at
        // the bottom.
        let mut tops = Vec::with_capacity(2);
        match created_heads.iter().find(|(p, _)| *p == i) {
            Some(&(_, t)) => tops.push(t),
            None => tops.push(head_top),
        }
        if seq.mirror && life_end[i].is_none() {
            tops.push(bottom_top);
        }
        for top in tops {
            if kind(i).figure() {
                let fig = pos2(x[i], top + 18.0);
                if kind(i) == Kind::Actor {
                    actor_figure(fig, &mut front);
                } else {
                    stereotype_figure(kind(i), fig, &mut front);
                }
                texts.push(
                    PlacedText::new(
                        seq.participants[i].1.clone(),
                        pos2(x[i], top + 40.0 + label_sizes[i].y / 2.0),
                    )
                    .size(k_actor)
                    .color(actor_ink.unwrap_or(Tone::Ink)),
                );
                if let Some(f) = &actor_font {
                    own_fonts.push((texts.len() - 1, f.clone()));
                }
            } else {
                let rect = Rect::from_min_size(
                    pos2(x[i] - widths[i] / 2.0, top),
                    Vec2::new(widths[i], head_h),
                );
                placed
                    .boxes
                    .push(PlacedBox::new(rect, BoxKind::Participant));
                {
                    let mut h = PlacedText::new(seq.participants[i].1.clone(), rect.center())
                        .strong()
                        .size(k_actor);
                    h.color = actor_ink;
                    texts.push(h);
                    if let Some(f) = &actor_font {
                        own_fonts.push((texts.len() - 1, f.clone()));
                    }
                }
            }
        }
        // The lifeline, broken where an activation bar covers it.
        let mut cuts = gaps_in_life[i].clone();
        cuts.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut from = life_start[i].unwrap_or(head_top + head_h);
        let end = life_end[i].unwrap_or(bottom_top);
        for (a, b) in cuts {
            let a = a.min(end);
            if a > from + 1.0 {
                lines.insert(0, {
                    let mut l = PlacedLine::new(vec![pos2(x[i], from), pos2(x[i], a)])
                        .dashed()
                        .quiet();
                    l.color = life_tone;
                    l
                });
            }
            from = from.max(b);
        }
        if end > from + 1.0 {
            lines.insert(0, {
                let mut l = PlacedLine::new(vec![pos2(x[i], from), pos2(x[i], end)])
                    .dashed()
                    .quiet();
                l.color = life_tone;
                l
            });
        }
    }
    placed.shapes = back;
    placed.shapes.extend(front);
    placed.lines = lines;
    let at = placed.texts.len();
    placed
        .text_fonts
        .extend(own_fonts.into_iter().map(|(i, f)| (at + i, f)));
    placed.texts.extend(texts);
    let bottom = if seq.mirror {
        bottom_top + head_h + MARGIN
    } else {
        bottom_top + MARGIN
    };
    let mut size = Vec2::new(width, bottom);
    for b in &placed.boxes {
        size = size.max(b.rect.max.to_vec2() + Vec2::splat(MARGIN));
    }
    for s in &placed.shapes {
        if let ShapeKind::Rect { rect, .. } = &s.kind {
            size = size.max(rect.max.to_vec2() + Vec2::splat(MARGIN));
        }
    }
    for t in &placed.texts {
        size.x = size
            .x
            .max(t.center.x + measure(&t.text).x * t.size / 2.0 + MARGIN);
    }
    placed.size = size;
    placed
}

/// mm-polish: `sequence.mirrorActors` (heads again at the bottom, the
/// default) and `showSequenceNumbers` (every message numbered).
pub(crate) fn configure(s: &mut Sequence, cfg: &super::config::Config) {
    // fin-polish: `hideUnusedParticipants`.
    if cfg.flag(&["sequence.hideUnusedParticipants", "hideUnusedParticipants"]) == Some(true) {
        hide_unused(s);
    }
    if let Some(m) = cfg.flag(&["sequence.mirrorActors", "mirrorActors"]) {
        s.mirror = m;
    }
    if cfg.flag(&["sequence.showSequenceNumbers", "showSequenceNumbers"]) == Some(true) {
        let mut n = 1;
        for item in &mut s.items {
            if let Item::Message { number, .. } = item {
                if number.is_none() {
                    *number = Some(n);
                }
                // Numbers stop at the largest rather than wrapping to 0.
                n = number.map_or(n, |k| k.saturating_add(1));
            }
        }
    }
}

/// fin-polish: drop participants no message or note names.
fn hide_unused(s: &mut Sequence) {
    let n = s.participants.len();
    let mut used = vec![false; n];
    for item in &s.items {
        match item {
            Item::Message { from, to, .. } | Item::Note { from, to, .. } => {
                for p in (*from).min(*to)..=(*from).max(*to) {
                    if matches!(item, Item::Note { .. }) || p == *from || p == *to {
                        if let Some(u) = used.get_mut(p) {
                            *u = true;
                        }
                    }
                }
            }
        }
    }
    if used.iter().all(|u| *u) {
        return;
    }
    let mut map = vec![usize::MAX; n];
    let mut k = 0;
    for (i, u) in used.iter().enumerate() {
        if *u {
            map[i] = k;
            k += 1;
        }
    }
    fn keep<T>(v: &mut Vec<T>, used: &[bool]) {
        let mut i = 0;
        v.retain(|_| {
            i += 1;
            used.get(i - 1).copied().unwrap_or(false)
        });
    }
    let mut parts = std::mem::take(&mut s.participants);
    keep(&mut parts, &used);
    s.participants = parts;
    let mut actors = std::mem::take(&mut s.actors);
    keep(&mut actors, &used);
    s.actors = actors;
    let mut kinds = std::mem::take(&mut s.kinds);
    keep(&mut kinds, &used);
    s.kinds = kinds;
    let mut created = std::mem::take(&mut s.created);
    keep(&mut created, &used);
    s.created = created;
    let mut destroyed = std::mem::take(&mut s.destroyed);
    keep(&mut destroyed, &used);
    s.destroyed = destroyed;
    for item in &mut s.items {
        match item {
            Item::Message { from, to, .. } | Item::Note { from, to, .. } => {
                *from = map[*from].min(k.saturating_sub(1));
                *to = map[*to].min(k.saturating_sub(1));
            }
        }
    }
    s.events.retain(|e| match e {
        Event::Activate(p) | Event::Deactivate(p) => map[*p] != usize::MAX,
        _ => true,
    });
    for e in &mut s.events {
        if let Event::Activate(p) | Event::Deactivate(p) = e {
            *p = map[*p];
        }
    }
    for b in &mut s.boxes {
        b.members = b
            .members
            .iter()
            .filter(|&&m| map[m] != usize::MAX)
            .map(|&m| map[m])
            .collect();
    }
}
