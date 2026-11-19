//! User journeys and timelines (mermaid slice).
//!
//! Journeys: a title, sections, and tasks with a score from 1 to 5 and the
//! actors taking part, drawn as cards with a face per task, higher for a
//! better score. Timelines: a title, sections, and periods with one or more
//! events, drawn as columns.
use super::egui::{pos2, Pos2, Rect};
use super::{
    clean_label, fail, quote, Align, BoxKind, Paint, ParseError, Placed, PlacedBox, PlacedLine,
    PlacedShape, PlacedText, Shape, ShapeKind, Tone, Vec2, MAX_ITEMS,
};

const MARGIN: f32 = 16.0;

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct JTask {
    pub label: String,
    pub score: u8,
    pub actors: Vec<usize>,
    pub section: usize,
}
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Journey {
    pub title: Option<String>,
    pub sections: Vec<String>,
    pub actors: Vec<String>,
    pub tasks: Vec<JTask>,
}

pub(crate) fn parse_journey(lines: &[(usize, &str)]) -> Result<Journey, ParseError> {
    let mut j = Journey {
        title: None,
        sections: Vec::new(),
        actors: Vec::new(),
        tasks: Vec::new(),
    };
    for &(no, line) in lines {
        let st = line.trim();
        if st.is_empty() || st.starts_with("%%") {
            continue;
        }
        let word = st.split_whitespace().next().unwrap_or("");
        let rest = st[word.len()..].trim();
        match word {
            "title" => {
                j.title = Some(clean_label(rest));
                continue;
            }
            "section" => {
                if j.sections.len() < 64 {
                    j.sections.push(clean_label(rest));
                }
                continue;
            }
            _ => {}
        }
        let mut parts = st.splitn(3, ':');
        let label = parts.next().unwrap_or("").trim();
        let Some(score) = parts.next() else {
            return fail(
                no,
                format!("`{}` is not a task; write `Task: 5: Actor`", quote(st)),
            );
        };
        let score: u8 = match score.trim().parse() {
            Ok(s @ 1..=5) => s,
            _ => return fail(no, format!("`{}` is not a score from 1 to 5", quote(score))),
        };
        if label.is_empty() {
            return fail(no, "a task needs a name before its score");
        }
        let mut actors = Vec::new();
        for a in parts.next().unwrap_or("").split(',') {
            let a = a.trim();
            if a.is_empty() {
                continue;
            }
            let i = match j.actors.iter().position(|x| x == a) {
                Some(i) => i,
                None if j.actors.len() < 16 => {
                    j.actors.push(a.chars().take(60).collect());
                    j.actors.len() - 1
                }
                None => continue,
            };
            if !actors.contains(&i) {
                actors.push(i);
            }
        }
        if j.sections.is_empty() {
            j.sections.push(String::new());
        }
        if j.tasks.len() < MAX_ITEMS {
            j.tasks.push(JTask {
                label: super::wrap(&clean_label(label), 15),
                score,
                actors,
                section: j.sections.len() - 1,
            });
        }
    }
    Ok(j)
}

/// A face for a score: round, with eyes and a mouth that smiles at 4 and
/// 5, is straight at 3 and frowns below.
fn face(center: Pos2, score: u8, out: &mut Vec<PlacedShape>) {
    let r = 15.0;
    out.push(
        PlacedShape::new(ShapeKind::Ellipse {
            center,
            radius: Vec2::splat(r),
        })
        .fill(Tone::Rgb(250, 214, 92, 255))
        .stroke(Tone::Rgb(160, 120, 20, 255), 1.3),
    );
    let ink = Tone::Rgb(60, 44, 10, 255);
    for dx in [-5.0, 5.0] {
        out.push(
            PlacedShape::new(ShapeKind::Ellipse {
                center: center + Vec2::new(dx, -4.0),
                radius: Vec2::splat(1.8),
            })
            .fill(ink),
        );
    }
    let mouth: Vec<Pos2> = match score {
        3 => vec![center + Vec2::new(-6.0, 6.0), center + Vec2::new(6.0, 6.0)],
        s => {
            let happy = s >= 4;
            (0..=10)
                .map(|i| {
                    let t = std::f32::consts::PI * i as f32 / 10.0;
                    let x = -6.5 * t.cos();
                    let y = if happy {
                        3.5 + 4.0 * t.sin()
                    } else {
                        9.0 - 4.0 * t.sin()
                    };
                    center + Vec2::new(x, y)
                })
                .collect()
        }
    };
    out.push(PlacedShape::new(ShapeKind::Polyline(mouth)).stroke(ink, 1.6));
}

pub(crate) fn layout_journey(j: &Journey, measure: &dyn Fn(&str) -> Vec2) -> Placed {
    let mut placed = Placed::default();
    // fin2: `journey.width` (a task's card) and `taskMargin` (between).
    let card_w = super::setting(&["journey.width"], 50.0, 600.0).map_or(112.0, |w| w * 0.75);
    let col =
        card_w + super::setting(&["journey.taskMargin"], 0.0, 200.0).map_or(14.0, |m| m * 0.28);
    // fin2: `taskFontSize` (14 by default) and `taskFontFamily` for the
    // task cards, `height` (a card's least), `leftMargin` (room for the
    // actors) and `diagramMarginX`/`Y` (around it all).
    let task_k = super::setting(&["journey.taskFontSize"], 6.0, 48.0).map_or(1.0, |v| v / 14.0);
    let (task_font, task_measure) =
        super::typefaces::measure_for(&["journey.taskFontFamily"], measure);
    let legend_w = j.actors.iter().map(|a| measure(a).x).fold(0.0, f32::max)
        + if j.actors.is_empty() { 0.0 } else { 34.0 };
    let legend_w = match super::setting(&["journey.leftMargin"], 0.0, 600.0) {
        Some(m) if !j.actors.is_empty() => legend_w.max(m * 0.75),
        _ => legend_w,
    };
    let x0 = MARGIN + legend_w + if j.actors.is_empty() { 0.0 } else { 16.0 };
    let width = x0 + col * j.tasks.len().max(1) as f32 + MARGIN;
    let mut y = MARGIN;
    if let Some(t) = j.title.as_deref().filter(|t| !t.trim().is_empty()) {
        let s = measure(&super::label::bold(t)) * 1.25;
        placed.texts.push(
            PlacedText::new(t, pos2(width / 2.0, y + s.y / 2.0))
                .size(1.25)
                .strong()
                .color(Tone::Ink),
        );
        y += s.y + 14.0;
    }
    let top = y;
    // Actors: a dot of each one's colour and a name.
    let row = measure("Ag").y + 8.0;
    for (i, a) in j.actors.iter().enumerate() {
        let cy = top + 10.0 + row * i as f32;
        placed.shapes.push(
            PlacedShape::new(ShapeKind::Ellipse {
                center: pos2(MARGIN + 7.0, cy),
                radius: Vec2::splat(6.0),
            })
            .fill(Tone::Series(((i + 2) % 8) as u8)),
        );
        let s = measure(a);
        placed.texts.push(
            PlacedText::new(a.clone(), pos2(MARGIN + 20.0 + s.x / 2.0, cy))
                .color(Tone::Ink)
                .align(Align::Left),
        );
    }
    let card_h = (j
        .tasks
        .iter()
        .map(|t| task_measure(&t.label).y * task_k)
        .fold(0.0, f32::max)
        + 22.0)
        .max(super::setting(&["journey.height"], 10.0, 400.0).map_or(0.0, |h| h * 0.7));
    let section_h = row + 10.0;
    let card_top = top + section_h + 8.0;
    let faces_top = card_top + card_h + 30.0;
    let step = 32.0;
    let faces_bottom = faces_top + step * 4.0;
    // Section bars over their tasks.
    let mut start = 0;
    while start < j.tasks.len() {
        let s = j.tasks[start].section;
        let mut end = start;
        while end + 1 < j.tasks.len() && j.tasks[end + 1].section == s {
            end += 1;
        }
        let rect = Rect::from_min_max(
            pos2(x0 + col * start as f32, top),
            pos2(x0 + col * end as f32 + card_w, top + section_h),
        );
        let tone = (s % 8) as u8;
        placed.boxes.push(
            PlacedBox::new(rect, BoxKind::Node(Shape::Rect)).paint(Paint {
                fill: Some(Tone::Series(tone)),
                stroke: None,
            }),
        );
        if !j.sections[s].is_empty() {
            placed.texts.push(
                PlacedText::new(j.sections[s].clone(), rect.center())
                    .strong()
                    .color(Tone::OnSeries),
            );
        }
        start = end + 1;
    }
    for (i, t) in j.tasks.iter().enumerate() {
        let tone = (t.section % 8) as u8;
        let x = x0 + col * i as f32;
        let card = Rect::from_min_size(pos2(x, card_top), Vec2::new(card_w, card_h));
        placed.boxes.push(
            PlacedBox::new(card, BoxKind::Node(Shape::Round)).paint(Paint {
                fill: Some(Tone::Soft(tone)),
                stroke: Some(Tone::Series(tone)),
            }),
        );
        placed.texts.push(
            PlacedText::new(t.label.clone(), card.center() - Vec2::new(0.0, 3.0))
                .size(task_k)
                .color(Tone::Ink),
        );
        if let Some(f) = &task_font {
            placed.text_fonts.push((placed.texts.len() - 1, f.clone()));
        }
        for (k, a) in t.actors.iter().enumerate() {
            placed.shapes.push(
                PlacedShape::new(ShapeKind::Ellipse {
                    center: pos2(card.left() + 12.0 + 13.0 * k as f32, card.bottom() - 7.0),
                    radius: Vec2::splat(4.5),
                })
                .fill(Tone::Series(((a + 2) % 8) as u8))
                .stroke(Tone::Paper, 1.0),
            );
        }
        let fy = faces_top + step * (5 - t.score) as f32;
        let fx = card.center().x;
        placed.lines.push(
            PlacedLine::new(vec![pos2(fx, card.bottom()), pos2(fx, fy - 15.0)])
                .dashed()
                .quiet(),
        );
        face(pos2(fx, fy), t.score, &mut placed.shapes);
    }
    let axis_y = faces_bottom + 30.0;
    if !j.tasks.is_empty() {
        placed.lines.push(
            PlacedLine::new(vec![
                pos2(x0, axis_y),
                pos2(x0 + col * j.tasks.len() as f32 - 6.0, axis_y),
            ])
            .thick()
            .arrow(),
        );
    }
    let mut size = Vec2::new(width, axis_y + MARGIN + 4.0);
    for t in &placed.texts {
        let s = measure(&t.text) * t.size;
        size = size.max(t.center.to_vec2() + s / 2.0 + Vec2::splat(MARGIN));
    }
    placed.size = size;
    margins(&mut placed, "journey");
    placed
}

/// fin2: `diagramMarginX` and `diagramMarginY` (room around the drawing;
/// beyond their defaults, 50 and 10, the drawing gets more).
fn margins(placed: &mut Placed, section: &str) {
    let x = super::setting(&[&format!("{section}.diagramMarginX")], 0.0, 400.0);
    let y = super::setting(&[&format!("{section}.diagramMarginY")], 0.0, 400.0);
    if x.is_none() && y.is_none() {
        return;
    }
    let extra = Vec2::new(
        x.map_or(0.0, |v| ((v - 50.0) * 0.6).max(0.0)),
        y.map_or(0.0, |v| (v - 10.0).max(0.0)),
    );
    super::paint::translate(placed, extra);
    placed.size += extra * 2.0;
}

// ---------------------------------------------------------------- timeline

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Period {
    pub label: String,
    pub events: Vec<String>,
    pub section: Option<usize>,
}
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Timeline {
    pub title: Option<String>,
    pub sections: Vec<String>,
    pub periods: Vec<Period>,
    /// mm-polish: `timeline.disableMulticolor` (one colour for all).
    pub single_color: bool,
}

pub(crate) fn parse_timeline(lines: &[(usize, &str)]) -> Result<Timeline, ParseError> {
    let mut t = Timeline {
        title: None,
        sections: Vec::new(),
        periods: Vec::new(),
        single_color: false,
    };
    for &(no, line) in lines {
        let st = line.trim();
        if st.is_empty() || st.starts_with("%%") {
            continue;
        }
        let word = st.split_whitespace().next().unwrap_or("");
        let rest = st[word.len()..].trim();
        match word {
            "title" => {
                t.title = Some(clean_label(rest));
                continue;
            }
            "section" => {
                if t.sections.len() < 64 {
                    t.sections.push(clean_label(rest));
                }
                continue;
            }
            _ => {}
        }
        let mut parts = st.split(':');
        let head = parts.next().unwrap_or("").trim();
        let events: Vec<String> = parts
            .map(|e| super::wrap(&clean_label(e), 20))
            .filter(|e| !e.trim().is_empty())
            .collect();
        if head.is_empty() {
            // `: another event` for the period before.
            let Some(p) = t.periods.last_mut() else {
                return fail(no, "an event needs a period before it");
            };
            if events.is_empty() {
                return fail(no, format!("`{}` has no event after `:`", quote(st)));
            }
            for e in events {
                if p.events.len() < 40 {
                    p.events.push(e);
                }
            }
            continue;
        }
        if t.periods.len() >= MAX_ITEMS {
            continue;
        }
        t.periods.push(Period {
            label: super::wrap(&clean_label(head), 20),
            events: events.into_iter().take(40).collect(),
            section: t.sections.len().checked_sub(1),
        });
    }
    Ok(t)
}

pub(crate) fn layout_timeline(t: &Timeline, measure: &dyn Fn(&str) -> Vec2) -> Placed {
    let mut placed = Placed::default();
    // fin2: `timeline.width` (a period's box) and `boxMargin` (between).
    let box_w = super::setting(&["timeline.width"], 60.0, 600.0).unwrap_or(150.0);
    let col = box_w + super::setting(&["timeline.boxMargin"], 0.0, 100.0).map_or(20.0, |m| 2.0 * m);
    // fin2: `taskFontSize` and `taskFontFamily` for the events, `height`
    // (a period's least), `padding` (inside the boxes).
    let task_k = super::setting(&["timeline.taskFontSize"], 6.0, 48.0).map_or(1.0, |v| v / 14.0);
    let (task_font, task_measure) =
        super::typefaces::measure_for(&["timeline.taskFontFamily"], measure);
    let pad = super::setting(&["timeline.padding"], 0.0, 80.0)
        .map_or(Vec2::new(18.0, 14.0), |p| Vec2::new(p * 1.8, p * 1.4));
    let width = MARGIN * 2.0 + col * t.periods.len().max(1) as f32 - 20.0;
    let mut y = MARGIN;
    if let Some(title) = t.title.as_deref().filter(|s| !s.trim().is_empty()) {
        let s = measure(&super::label::bold(title)) * 1.25;
        placed.texts.push(
            PlacedText::new(title, pos2(width / 2.0, y + s.y / 2.0))
                .size(1.25)
                .strong()
                .color(Tone::Ink),
        );
        y += s.y + 14.0;
    }
    let has_sections = t.periods.iter().any(|p| p.section.is_some());
    let section_h = if has_sections {
        measure("Ag").y + 16.0
    } else {
        0.0
    };
    let tone_of = |i: usize, p: &Period| -> u8 {
        if t.single_color {
            return 0;
        }
        match p.section {
            Some(s) => (s % 8) as u8,
            None => (i % 8) as u8,
        }
    };
    if has_sections {
        let mut start = 0;
        while start < t.periods.len() {
            let s = t.periods[start].section;
            let mut end = start;
            while end + 1 < t.periods.len() && t.periods[end + 1].section == s {
                end += 1;
            }
            if let Some(s) = s {
                let rect = Rect::from_min_max(
                    pos2(MARGIN + col * start as f32, y),
                    pos2(MARGIN + col * end as f32 + box_w, y + section_h),
                );
                let tone = if t.single_color { 0 } else { (s % 8) as u8 };
                placed.boxes.push(
                    PlacedBox::new(rect, BoxKind::Node(Shape::Rect)).paint(Paint {
                        fill: Some(Tone::Series(tone)),
                        stroke: None,
                    }),
                );
                placed.texts.push(
                    PlacedText::new(t.sections[s].clone(), rect.center())
                        .strong()
                        // fin-polish: `cScaleLabel0`…`11`.
                        .color(
                            super::var_tone(&format!("cScaleLabel{tone}"))
                                .unwrap_or(Tone::OnSeries),
                        ),
                );
            }
            start = end + 1;
        }
        y += section_h + 12.0;
    }
    let period_h = t
        .periods
        .iter()
        .map(|p| measure(&p.label).y)
        .fold(0.0, f32::max)
        + 20.0;
    let period_h =
        period_h.max(super::setting(&["timeline.height"], 10.0, 400.0).map_or(0.0, |h| h * 0.7));
    let axis_y = y + period_h + 20.0;
    let mut bottom = axis_y + 10.0;
    for (i, p) in t.periods.iter().enumerate() {
        let tone = tone_of(i, p);
        let x = MARGIN + col * i as f32;
        let rect = Rect::from_min_size(pos2(x, y), Vec2::new(box_w, period_h));
        placed.boxes.push(
            PlacedBox::new(rect, BoxKind::Node(Shape::Round)).paint(Paint {
                fill: Some(Tone::Series(tone)),
                stroke: None,
            }),
        );
        placed.texts.push(
            PlacedText::new(p.label.clone(), rect.center())
                .strong()
                .color(
                    super::var_tone(&format!("cScaleLabel{}", tone_of(i, p)))
                        .unwrap_or(Tone::OnSeries),
                ),
        );
        let mut ey = axis_y + 22.0;
        let cx = rect.center().x;
        if !p.events.is_empty() {
            // fin2: the dashed line runs between the event cards, not
            // through them.
            let mut above = rect.bottom();
            for e in &p.events {
                let s = task_measure(e) * task_k + pad;
                let er = Rect::from_min_size(
                    pos2(cx - box_w / 2.0 + 6.0, ey),
                    Vec2::new(box_w - 12.0, s.y),
                );
                placed.boxes.push(
                    PlacedBox::new(er, BoxKind::Node(Shape::Round)).paint(Paint {
                        fill: Some(Tone::Soft(tone)),
                        stroke: Some(Tone::Series(tone)),
                    }),
                );
                placed.texts.push(
                    PlacedText::new(e.clone(), er.center())
                        .size(task_k)
                        .color(Tone::Ink),
                );
                if let Some(f) = &task_font {
                    placed.text_fonts.push((placed.texts.len() - 1, f.clone()));
                }
                let top = er.top();
                if top > above + 1.0 {
                    placed.lines.push(
                        PlacedLine::new(vec![pos2(cx, above), pos2(cx, top)])
                            .dashed()
                            .quiet(),
                    );
                }
                above = er.bottom();
                ey = er.bottom() + 10.0;
            }
        }
        // The period's mark on the timeline.
        placed.shapes.push(
            PlacedShape::new(ShapeKind::Ellipse {
                center: pos2(cx, axis_y),
                radius: Vec2::splat(5.0),
            })
            .fill(Tone::Series(tone))
            .stroke(Tone::Paper, 1.5),
        );
        bottom = bottom.max(ey);
    }
    if !t.periods.is_empty() {
        placed.lines.push(
            PlacedLine::new(vec![
                pos2(MARGIN - 4.0, axis_y),
                pos2(width - MARGIN + 10.0, axis_y),
            ])
            .thick()
            .arrow(),
        );
    }
    let mut size = Vec2::new(width + 12.0, bottom + MARGIN);
    for t in &placed.texts {
        let s = measure(&t.text) * t.size;
        size = size.max(t.center.to_vec2() + s / 2.0 + Vec2::splat(MARGIN));
    }
    placed.size = size;
    margins(&mut placed, "timeline");
    placed
}

/// mm-polish: `timeline.disableMulticolor`.
pub(crate) fn configure_timeline(t: &mut Timeline, cfg: &super::config::Config) {
    if let Some(v) = cfg.flag(&["timeline.disableMulticolor", "disableMulticolor"]) {
        t.single_color = v;
    }
}
