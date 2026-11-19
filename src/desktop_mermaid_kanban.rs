//! Kanban boards (mm-charts slice): columns at the first indentation,
//! cards indented under them (`id[Text]`, `[Text]` or bare text), card
//! metadata `@{ assigned: …, ticket: …, priority: … }` with the priority
//! drawn as a coloured edge, and the settings `kanban.ticketBaseUrl` (shown
//! under the board as plain text, never a link), `kanban.padding` and
//! `kanban.sectionWidth`. Each column's top edge takes its section colour
//! (`cScale0…` in a theme).
use super::charts_kit::{self as kit, find_outside, fit_lines, left_text, right_text, split_list};
use super::egui::{pos2, Rect};
use super::{
    clean_label, fail, quote, BoxKind, ParseError, Placed, PlacedBox, PlacedShape, PlacedText,
    ShapeKind, Tone, Vec2, MAX_ITEMS,
};

const MAX_COLUMNS: usize = 64;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Priority {
    VeryHigh,
    High,
    Medium,
    Low,
    VeryLow,
}
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Card {
    pub id: String,
    pub label: String,
    pub assigned: Option<String>,
    pub ticket: Option<String>,
    pub priority: Option<Priority>,
}
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Column {
    pub id: String,
    pub label: String,
    pub cards: Vec<Card>,
}
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Kanban {
    pub columns: Vec<Column>,
    /// `config.kanban.ticketBaseUrl`, shown as text.
    pub ticket_base: Option<String>,
    /// `kanban.padding` and `kanban.sectionWidth`, in Mermaid's pixels.
    pub padding: f32,
    pub section_width: f32,
}
impl Kanban {
    pub(crate) fn cards(&self) -> usize {
        self.columns.iter().map(|c| c.cards.len()).sum()
    }
}

fn priority(text: &str) -> Option<Priority> {
    let t: String = text
        .chars()
        .filter(|c| c.is_alphanumeric())
        .collect::<String>()
        .to_ascii_lowercase();
    match t.as_str() {
        "veryhigh" | "critical" | "highest" => Some(Priority::VeryHigh),
        "high" => Some(Priority::High),
        "medium" | "normal" => Some(Priority::Medium),
        "low" => Some(Priority::Low),
        "verylow" | "lowest" => Some(Priority::VeryLow),
        _ => None,
    }
}

/// `id[Text]@{ … }`, `[Text]` or `Text`: the id, the label and the
/// metadata pairs.
type NodeText = (String, String, Vec<(String, String)>);
fn node(text: &str) -> Result<NodeText, String> {
    let (head, meta) = match find_outside(text, "@{") {
        Some(at) => {
            let body = &text[at + 2..];
            let Some(end) = find_outside(body, "}") else {
                return Err("the `@{` is never closed with `}`".into());
            };
            if !body[end + 1..].trim().is_empty() {
                return Err(format!(
                    "`{}` after the metadata is not understood",
                    quote(&body[end + 1..])
                ));
            }
            (&text[..at], Some(&body[..end]))
        }
        None => (text, None),
    };
    let head = head.trim();
    let (id, mut label) = match head.find('[') {
        Some(open) => {
            let Some(close) = head.rfind(']').filter(|&c| c > open) else {
                return Err(format!(
                    "`[` after `{}` is never closed with `]`",
                    quote(&head[..open])
                ));
            };
            if !head[close + 1..].trim().is_empty() {
                return Err(format!(
                    "`{}` after the label is not understood",
                    quote(&head[close + 1..])
                ));
            }
            let label = clean_label(&head[open + 1..close]);
            let id = head[..open].trim();
            (
                if id.is_empty() {
                    label.clone()
                } else {
                    id.to_owned()
                },
                label,
            )
        }
        None => (head.to_owned(), clean_label(head)),
    };
    let mut pairs = Vec::new();
    for part in meta.map(|m| split_list(m, ',')).unwrap_or_default() {
        if part.trim().is_empty() {
            continue;
        }
        let Some((k, v)) = part.split_once(':') else {
            return Err(format!(
                "`{}` in the metadata should be `key: value`",
                quote(part)
            ));
        };
        let (k, v) = (k.trim().to_owned(), clean_label(v));
        if k == "label" {
            label = v.clone();
        }
        if pairs.len() < 16 {
            pairs.push((k, v));
        }
    }
    Ok((id, label, pairs))
}

pub(crate) fn parse(lines: &[(usize, &str)]) -> Result<Kanban, ParseError> {
    let cfg = kit::config();
    let mut board = Kanban {
        columns: Vec::new(),
        ticket_base: kit::text(&cfg, &["kanban.ticketBaseUrl"]).map(str::to_owned),
        padding: kit::num(&cfg, &["kanban.padding"]).map_or(8.0, |p| p.clamp(0.0, 40.0)),
        section_width: kit::num(&cfg, &["kanban.sectionWidth"])
            .map_or(200.0, |w| w.clamp(100.0, 520.0)),
    };
    let mut column_indent: Option<usize> = None;
    let mut cards = 0usize;
    for &(no, line) in lines {
        let t = line.trim();
        if t.is_empty() || t.starts_with("%%") {
            continue;
        }
        let ind = kit::indent(line);
        let (id, label, meta) = node(t).map_err(|message| ParseError { line: no, message })?;
        let base = *column_indent.get_or_insert(ind);
        if ind <= base {
            if board.columns.len() >= MAX_COLUMNS {
                continue;
            }
            column_indent = Some(ind);
            board.columns.push(Column {
                id,
                label,
                cards: Vec::new(),
            });
            continue;
        }
        let Some(column) = board.columns.last_mut() else {
            return fail(no, "a card needs a column above it");
        };
        if cards >= MAX_ITEMS {
            continue;
        }
        cards += 1;
        let mut card = Card {
            id,
            label,
            assigned: None,
            ticket: None,
            priority: None,
        };
        for (k, v) in meta {
            match k.as_str() {
                "assigned" if !v.trim().is_empty() => card.assigned = Some(v),
                "ticket" if !v.trim().is_empty() => card.ticket = Some(v),
                "priority" => card.priority = priority(&v),
                _ => {}
            }
        }
        column.cards.push(card);
    }
    Ok(board)
}

/// Priority colours: fixed, so a theme's section colours never change
/// what a priority means (mid tones that read on light and dark cards).
pub(crate) fn priority_tone(p: Priority) -> Tone {
    let [r, g, b] = match p {
        Priority::VeryHigh => [214, 57, 57],
        Priority::High => [232, 128, 36],
        Priority::Medium => [214, 170, 20],
        Priority::Low => [66, 133, 224],
        Priority::VeryLow => [140, 155, 175],
    };
    Tone::Rgb(r, g, b, 255)
}

const GAP: f32 = 10.0;
const HEAD: f32 = 36.0;
const CARD_GAP: f32 = 8.0;
const META: f32 = 0.85;

pub(crate) fn layout(board: &Kanban, measure: &dyn Fn(&str) -> Vec2) -> Placed {
    let mut placed = Placed::default();
    // Mermaid's pixels to these points: its 200-wide section and padding 8
    // show as 184 and 10.
    let column_w = board.section_width * 0.92;
    let pad = (board.padding * 1.25).max(4.0);
    let card_w = column_w - 2.0 * pad;
    let text_w = card_w - 24.0;
    let line_h = measure("Ag").y;
    let meta_h = line_h * META;
    // Card heights first: every column is as tall as the tallest.
    struct CardBox {
        label: String,
        height: f32,
    }
    let mut boxes: Vec<Vec<CardBox>> = Vec::new();
    let mut tallest: f32 = 0.0;
    for column in &board.columns {
        let mut list = Vec::new();
        let mut h = HEAD + 2.0;
        for card in &column.cards {
            let label = fit_lines(&card.label, text_w, 6, 1.0, measure);
            let lines = label.lines().count().max(1) as f32;
            let meta = card.ticket.is_some() || card.assigned.is_some();
            let height = 10.0 + lines * line_h + if meta { 7.0 + meta_h } else { 0.0 } + 10.0;
            h += height + CARD_GAP;
            list.push(CardBox { label, height });
        }
        if !list.is_empty() {
            h -= CARD_GAP;
        }
        tallest = tallest.max(h + pad);
        boxes.push(list);
    }
    let height = tallest.max(HEAD + 60.0);
    for (k, column) in board.columns.iter().enumerate() {
        let x = k as f32 * (column_w + GAP);
        let panel = Rect::from_min_size(pos2(x, 0.0), Vec2::new(column_w, height));
        placed.boxes.push(PlacedBox::new(panel, BoxKind::Group));
        // The section's colour along the column's top edge.
        placed.shapes.push(
            PlacedShape::new(ShapeKind::Rect {
                rect: Rect::from_min_size(pos2(x + 6.0, 0.0), Vec2::new(column_w - 12.0, 3.0)),
                radius: 1.5,
            })
            .fill(Tone::Series((k % 8) as u8)),
        );
        // The title, and how many cards the column holds.
        let count = column.cards.len().to_string();
        let count_w = kit::measured(&count, META, measure).x + 12.0;
        let title = kit::elide(
            &column.label.replace('\n', " "),
            column_w - 2.0 * pad - count_w - 8.0,
            1.0,
            &kit::bolded(measure),
        );
        let mid = HEAD / 2.0 + 2.0;
        placed
            .texts
            .push(kit::left_bold(title, x + pad + 2.0, mid, 1.0, measure).color(Tone::Ink));
        let badge = Rect::from_center_size(
            pos2(x + column_w - pad - count_w / 2.0, mid),
            Vec2::new(count_w, meta_h + 6.0),
        );
        placed.shapes.push(
            PlacedShape::new(ShapeKind::Rect {
                rect: badge,
                radius: badge.height() / 2.0,
            })
            .fill(Tone::Quiet),
        );
        placed.texts.push(
            PlacedText::new(count, badge.center())
                .size(META)
                .color(Tone::Ink),
        );
        let mut y = HEAD + 2.0;
        for (card, b) in column.cards.iter().zip(&boxes[k]) {
            let r = Rect::from_min_size(pos2(x + pad, y), Vec2::new(card_w, b.height));
            placed.shapes.push(
                PlacedShape::new(ShapeKind::Rect {
                    rect: r,
                    radius: 5.0,
                })
                .fill(Tone::Node)
                .stroke(Tone::Quiet, 1.0),
            );
            if let Some(p) = card.priority {
                // The priority edge, inside the card's left border.
                let edge = Rect::from_min_max(
                    pos2(r.left() + 1.0, r.top() + 1.0),
                    pos2(r.left() + 5.0, r.bottom() - 1.0),
                );
                placed.shapes.push(
                    PlacedShape::new(ShapeKind::Rect {
                        rect: edge,
                        radius: 2.5,
                    })
                    .fill(priority_tone(p)),
                );
            }
            let lines = b.label.lines().count().max(1) as f32;
            let text_top = r.top() + 10.0;
            placed.texts.push(
                left_text(
                    b.label.clone(),
                    r.left() + 14.0,
                    text_top + lines * line_h / 2.0,
                    1.0,
                    measure,
                )
                .color(Tone::Ink),
            );
            let meta_y = r.bottom() - 10.0 - meta_h / 2.0;
            let half = (text_w - 8.0) / 2.0;
            let (ticket, assigned) = match (&card.ticket, &card.assigned) {
                (Some(t), Some(a)) => (
                    Some(kit::elide(t, half, META, &kit::bolded(measure))),
                    Some(kit::elide(a, half, META, measure)),
                ),
                (t, a) => (
                    t.as_ref()
                        .map(|t| kit::elide(t, text_w, META, &kit::bolded(measure))),
                    a.as_ref().map(|a| kit::elide(a, text_w, META, measure)),
                ),
            };
            if let Some(t) = ticket.filter(|t| !t.is_empty()) {
                placed.texts.push(
                    kit::left_bold(t, r.left() + 14.0, meta_y, META, measure).color(Tone::Accent),
                );
            }
            if let Some(a) = assigned.filter(|a| !a.is_empty()) {
                placed.texts.push(
                    right_text(a, r.right() - 12.0, meta_y, META, measure).color(Tone::Muted),
                );
            }
            y += b.height + CARD_GAP;
        }
    }
    let width = board.columns.len().max(1) as f32 * (column_w + GAP) - GAP;
    if let Some(url) = &board.ticket_base {
        let text = format!("Tickets: {}", url.replace('\n', " "));
        let text = kit::elide(&text, width.max(240.0), META, measure);
        placed.texts.push(
            left_text(text, 2.0, height + 8.0 + meta_h / 2.0, META, measure)
                .color(Tone::Muted)
                .italic(),
        );
    }
    kit::finish(&mut placed, measure, 12.0);
    placed
}
