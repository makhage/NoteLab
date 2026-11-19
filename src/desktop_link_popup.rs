//! The `[[` link-suggestion popup. Presentation only.
//!
//! The parent `LinkEditor` owns keys, IME, matching, eligibility and insertion.
//! This module draws the candidates beside the caret, forwards pointer or
//! assistive activation to `insert_link`, and records its complete outer bounds
//! in `view.popup` so pointer use keeps the suggestions alive. It never edits
//! the buffer and performs no file I/O.
use super::*;
use egui::{text::LayoutJob, FontId, Galley, Rect, Sense, Stroke, TextFormat, TextStyle};
use std::ops::Range;

/// Widest popup; narrower windows use the full usable width.
const MAX_WIDTH: f32 = 440.0;
/// Inset from the window edge.
const SCREEN_INSET: f32 = 8.0;
/// Space between the caret's line box and the popup edge.
const CARET_GAP: f32 = 5.0;
const MARGIN: i8 = 6;
const MODE_HEIGHT: f32 = 26.0;
const FOOTER_HEIGHT: f32 = 30.0;
const LIST_PAD: f32 = 2.0;
/// Minimum row height, matching the sidebar's title/path rhythm.
const ROW_HEIGHT: f32 = 50.0;
const ROW_GAP: f32 = 2.0;
const ROW_TOP: f32 = 7.0;
const LINE_GAP: f32 = 5.0;
const ROW_BOTTOM: f32 = 8.0;
const TEXT_X: f32 = 12.0;
/// Rows shown before the list scrolls; the partial row signals more below.
const VISIBLE_ROWS: f32 = 5.5;
const QUERY_PREVIEW_CHARS: usize = 40;
const PATH_SIZE: f32 = 11.0;
const CAP_PAD: f32 = 5.0;
const CAP_HEIGHT: f32 = 18.0;

/// Font roles derived from the root theme (`NoteLabApp::configure_style`).
struct Type {
    title: FontId,
    small: FontId,
    path: FontId,
    key: FontId,
    title_row: f32,
    small_row: f32,
    path_row: f32,
}
impl Type {
    fn new(ctx: &egui::Context) -> Self {
        let style = ctx.style();
        let title = TextStyle::Button.resolve(&style);
        let small = TextStyle::Small.resolve(&style);
        let path = FontId::proportional(PATH_SIZE.min(small.size));
        let key = FontId::proportional(small.size - 1.0);
        let (title_row, small_row, path_row) = ctx.fonts(|f| {
            (
                f.row_height(&title),
                f.row_height(&small),
                f.row_height(&path),
            )
        });
        Self {
            title,
            small,
            path,
            key,
            title_row,
            small_row,
            path_row,
        }
    }
    fn path_y(&self) -> f32 {
        ROW_TOP + self.title_row + LINE_GAP
    }
    fn reason_y(&self) -> f32 {
        self.path_y() + self.path_row + LINE_GAP
    }
}

/// One displayed candidate. `index` is its position in `view.choices`, which
/// is what the parent's `selected` refers to.
struct Row<'a> {
    index: usize,
    choice: &'a Choice,
    note: &'a Note,
    /// The current note itself (a `[[#heading` row).
    here: bool,
    height: f32,
}

struct Empty {
    headline: Arc<Galley>,
    hint: Arc<Galley>,
    label: String,
    height: f32,
}

fn layout(ctx: &egui::Context, job: LayoutJob) -> Arc<Galley> {
    ctx.fonts(|f| f.layout_job(job))
}

/// Text limited to `rows` lines of `width`, elided with "…" beyond that.
fn text(
    ctx: &egui::Context,
    text: impl Into<String>,
    font: &FontId,
    color: Color32,
    width: f32,
    rows: usize,
) -> Arc<Galley> {
    let mut job = LayoutJob::simple(text.into(), font.clone(), color, width);
    job.wrap.max_rows = rows;
    job.wrap.break_anywhere = rows == 1;
    layout(ctx, job)
}

fn terms(query: &str) -> Vec<String> {
    query
        .trim()
        .to_lowercase()
        .split_whitespace()
        .map(str::to_owned)
        .collect()
}

/// Byte ranges of `text` where each query term first occurs, ignoring case,
/// sorted and merged. Lowercasing can change lengths, so offsets map back
/// through the original characters. Mirrors the parent's term matching.
fn term_ranges(text: &str, terms: &[String]) -> Vec<Range<usize>> {
    let mut lower = String::new();
    let mut spans = Vec::new();
    for (i, c) in text.char_indices() {
        for l in c.to_lowercase() {
            spans.push((lower.len(), i..i + c.len_utf8()));
            lower.push(l);
        }
    }
    let origin = |pos: usize| {
        spans[spans.partition_point(|(s, _)| *s <= pos) - 1]
            .1
            .clone()
    };
    let mut ranges: Vec<_> = terms
        .iter()
        .filter(|t| !t.is_empty())
        .filter_map(|t| {
            let start = lower.find(t.as_str())?;
            Some(origin(start).start..origin(start + t.len() - 1).end)
        })
        .collect();
    ranges.sort_by_key(|r| r.start);
    let mut merged: Vec<Range<usize>> = Vec::new();
    for r in ranges {
        match merged.last_mut() {
            Some(last) if r.start <= last.end => last.end = last.end.max(r.end),
            _ => merged.push(r),
        }
    }
    merged
}

/// One line with the matched query terms drawn in the action blue.
fn highlighted(
    ctx: &egui::Context,
    text: &str,
    terms: &[String],
    font: &FontId,
    color: Color32,
    width: f32,
) -> Arc<Galley> {
    let mut job = LayoutJob::default();
    let mut push = |s: &str, c: Color32| {
        if !s.is_empty() {
            job.append(s, 0.0, TextFormat::simple(font.clone(), c));
        }
    };
    let mut at = 0;
    for r in term_ranges(text, terms) {
        push(&text[at..r.start], color);
        push(&text[r.clone()], blue());
        at = r.end;
    }
    push(&text[at..], color);
    job.wrap.max_width = width;
    job.wrap.max_rows = 1;
    job.wrap.break_anywhere = true;
    layout(ctx, job)
}

/// A path that keeps its file name visible: long folders are shortened in the
/// middle ("Projects/Cli…/Kickoff.md") because the trailing name is what tells
/// duplicate titles apart. Returns the display text and whether it was shortened.
fn fit_path(ctx: &egui::Context, path: &str, font: &FontId, width: f32) -> (String, bool) {
    let fits = |s: &str| text(ctx, s, font, muted(), f32::INFINITY, 1).size().x <= width;
    if fits(path) {
        return (path.to_owned(), false);
    }
    let Some((folder, file)) = path.rsplit_once('/') else {
        return (path.to_owned(), true);
    };
    let shortened = |keep: usize| {
        let head = folder
            .char_indices()
            .nth(keep)
            .map_or(folder, |(i, _)| &folder[..i]);
        format!("{head}…/{file}")
    };
    if !fits(&shortened(0)) {
        // Even the bare name overflows; the single-line layout elides its end.
        return (path.to_owned(), true);
    }
    let (mut lo, mut hi) = (0, folder.chars().count());
    while lo < hi {
        let mid = (lo + hi).div_ceil(2);
        if fits(&shortened(mid)) {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    (shortened(lo), true)
}

fn reason_text(
    ctx: &egui::Context,
    reason: &str,
    ty: &Type,
    color: Color32,
    width: f32,
) -> Arc<Galley> {
    let mut job = LayoutJob::default();
    job.append(
        "Can't link: ",
        0.0,
        TextFormat::simple(ty.small.clone(), ink()),
    );
    job.append(reason, 0.0, TextFormat::simple(ty.small.clone(), color));
    job.wrap.max_width = width;
    job.wrap.max_rows = 2;
    layout(ctx, job)
}

fn preview(query: &str) -> String {
    if query.chars().count() <= QUERY_PREVIEW_CHARS {
        query.to_owned()
    } else {
        let cut: String = query.chars().take(QUERY_PREVIEW_CHARS - 1).collect();
        format!("{}…", cut.trim_end())
    }
}

/// A small keycap-style tag ("#", "H2"), drawn at `x` centred on `cy`.
fn cap(painter: &egui::Painter, galley: Arc<Galley>, x: f32, cy: f32) -> Rect {
    let rect = Rect::from_min_size(
        egui::pos2(x, cy - CAP_HEIGHT / 2.0),
        Vec2::new(galley.size().x + 2.0 * CAP_PAD, CAP_HEIGHT),
    );
    painter.rect(
        rect,
        4,
        nav(),
        Stroke::new(1.0, popup_border()),
        egui::StrokeKind::Inside,
    );
    let y = cy - galley.size().y / 2.0;
    painter.galley(egui::pos2(rect.left() + CAP_PAD, y), galley, ink());
    rect
}

impl Empty {
    fn new(ctx: &egui::Context, view: &Suggestions, ty: &Type, width: f32) -> Self {
        let query = view.pending.query.trim();
        let (headline, hint) = match &view.kind {
            Kind::Invalid(reason) => (
                reason.clone(),
                "Edit the note name, or press Esc to keep writing.",
            ),
            Kind::Headings { waiting, .. } if *waiting > 0 => (
                "Reading headings…".to_owned(),
                "Long notes take a moment. Keep typing, or press Esc to keep writing.",
            ),
            Kind::Headings { .. } => {
                let fragment = view.pending.fragment.as_deref().unwrap_or_default().trim();
                (
                    if fragment.is_empty() {
                        "No headings to link yet".to_owned()
                    } else {
                        format!("No headings match “{}”", preview(fragment))
                    },
                    "Keep typing to refine, or press Esc to keep writing.",
                )
            }
            Kind::Notes | Kind::ChooseNote => (
                if query.is_empty() {
                    "No notes to link yet".to_owned()
                } else {
                    format!("No notes match “{}”", preview(query))
                },
                "Keep typing to refine, or press Esc to keep writing.",
            ),
        };
        let label = format!("{headline}. {hint}");
        let headline = text(ctx, headline, &ty.title, ink(), width, 1);
        let hint = text(ctx, hint, &ty.small, muted(), width, 2);
        let height = 2.0 * (ROW_TOP + 3.0) + headline.size().y + LINE_GAP + hint.size().y;
        Self {
            headline,
            hint,
            label,
            height,
        }
    }
    fn show(&self, ui: &mut egui::Ui) {
        let (rect, response) =
            ui.allocate_exact_size(Vec2::new(ui.available_width(), self.height), Sense::hover());
        response
            .widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Label, true, &self.label));
        let painter = ui.painter();
        let top = rect.min + Vec2::new(TEXT_X, ROW_TOP + 3.0);
        painter.galley(top, self.headline.clone(), ink());
        painter.galley(
            top + Vec2::new(0.0, self.headline.size().y + LINE_GAP),
            self.hint.clone(),
            muted(),
        );
    }
}

/// The mode row: what is listed on the left; on the right, the syntax that
/// switches mode, or the display text already typed.
fn mode_row(ui: &mut egui::Ui, ty: &Type, view: &Suggestions, snapshot: &Snapshot) {
    const LABEL_GAP: f32 = 5.0;
    const GROUP_GAP: f32 = 12.0;
    let (rect, response) =
        ui.allocate_exact_size(Vec2::new(ui.available_width(), MODE_HEIGHT), Sense::hover());
    let title_of = |id: &str| snapshot.note(id).map(|n| n.title.as_str()).unwrap_or("");
    let mut left = match &view.kind {
        Kind::Notes => "Notes".to_owned(),
        Kind::ChooseNote => "Choose a note for its headings".to_owned(),
        Kind::Invalid(_) => "Headings".to_owned(),
        Kind::Headings { notes, .. } if notes.len() == 1 && notes[0] == view.note_id => {
            "Headings in this note".to_owned()
        }
        Kind::Headings { notes, .. } if notes.len() == 1 => {
            format!("Headings in {}", title_of(&notes[0]))
        }
        Kind::Headings { notes, named, .. } => {
            let shown = if *named > notes.len() {
                format!(" (showing {})", notes.len())
            } else {
                String::new()
            };
            format!(
                "Headings in {named} notes named “{}”{shown}",
                preview(view.pending.query.trim())
            )
        }
    };
    if let Kind::Headings { waiting, .. } = &view.kind {
        if *waiting > 0 {
            left.push_str(&format!(" · reading {waiting} more…"));
        }
    }
    let label = view
        .pending
        .label
        .as_deref()
        .map(str::trim)
        .filter(|l| !l.is_empty());
    let hints: &[(&str, &str)] = match (&view.kind, label) {
        (_, Some(_)) => &[],
        (Kind::Notes, None) => &[("#", "Heading"), ("|", "Display text")],
        (Kind::Headings { .. }, None) => &[("|", "Display text")],
        _ => &[],
    };
    let spoken = match label {
        Some(label) => format!("{left}. Display text: {label}"),
        None if hints.is_empty() => left.clone(),
        None => format!(
            "{left}. Type {}",
            hints
                .iter()
                .map(|(k, a)| format!("{k} for {}", a.to_lowercase()))
                .collect::<Vec<_>>()
                .join(" or ")
        ),
    };
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Label, true, &spoken));

    let ctx = ui.ctx().clone();
    let inner = rect.width() - 2.0 * TEXT_X;
    let cy = rect.center().y;
    let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
    let mut right = rect.right() - TEXT_X;
    if let Some(label) = label {
        let shown = text(
            &ctx,
            format!("as “{label}”"),
            &ty.small,
            muted(),
            inner * 0.45,
            1,
        );
        right -= shown.size().x;
        painter.galley(egui::pos2(right, cy - shown.size().y / 2.0), shown, muted());
        right -= GROUP_GAP;
    } else {
        let built: Vec<_> = hints
            .iter()
            .map(|(k, a)| {
                (
                    text(&ctx, *k, &ty.key, ink(), f32::INFINITY, 1),
                    text(&ctx, *a, &ty.small, muted(), f32::INFINITY, 1),
                )
            })
            .collect();
        let width: f32 = built
            .iter()
            .map(|(k, a)| k.size().x + 2.0 * CAP_PAD + LABEL_GAP + a.size().x + GROUP_GAP)
            .sum();
        // Hints give way before the description is cut.
        if width <= inner * 0.55 {
            let mut x = rect.right() - TEXT_X - width + GROUP_GAP;
            for (key, action) in built {
                x = cap(&painter, key, x, cy).right() + LABEL_GAP;
                let w = action.size().x;
                painter.galley(egui::pos2(x, cy - action.size().y / 2.0), action, muted());
                x += w + GROUP_GAP;
            }
            right = rect.right() - TEXT_X - width;
        }
    }
    let left = text(
        &ctx,
        left,
        &ty.small,
        ink(),
        (right - rect.left() - TEXT_X).max(0.0),
        1,
    );
    painter.galley(
        egui::pos2(rect.left() + TEXT_X, cy - left.size().y / 2.0),
        left,
        ink(),
    );
    let edge = f32::from(MARGIN);
    ui.painter().hline(
        egui::Rangef::new(rect.left() - edge, rect.right() + edge),
        rect.bottom() - 0.5,
        Stroke::new(1.0, popup_rule()),
    );
}

fn count_text(shown: usize, total: usize) -> String {
    match (shown, total) {
        (1, 1) => "1 match".to_owned(),
        (s, t) if s == t => format!("{t} matches"),
        (s, t) => format!("{s} of {t} matches"),
    }
}

/// Key hints on the left, the real displayed/total count on the right. Words
/// are dropped before anything can clip; the count is always kept.
fn footer(ui: &mut egui::Ui, ty: &Type, shown: usize, total: usize, enter: &str) {
    const LABEL_GAP: f32 = 5.0;
    const GROUP_GAP: f32 = 14.0;
    let (rect, response) = ui.allocate_exact_size(
        Vec2::new(ui.available_width(), FOOTER_HEIGHT),
        Sense::hover(),
    );
    let count = count_text(shown, total);
    let spoken_action = if enter == "New note" {
        "opens New note".to_owned()
    } else {
        format!("{}s", enter.to_lowercase())
    };
    response.widget_info(|| {
        egui::WidgetInfo::labeled(
            egui::WidgetType::Label,
            true,
            format!("{count}. Up and Down choose, Enter {spoken_action}, Escape dismisses"),
        )
    });
    let ctx = ui.ctx().clone();
    let count = text(&ctx, count, &ty.small, muted(), f32::INFINITY, 1);
    // The theme's fonts lack U+2191/U+2193; these triangles come from egui's icon font.
    let hints: Vec<_> = [("⏶ ⏷", "Choose"), ("Enter", enter), ("Esc", "Dismiss")]
        .into_iter()
        .map(|(key, action)| {
            (
                text(&ctx, key, &ty.key, ink(), f32::INFINITY, 1),
                text(&ctx, action, &ty.small, muted(), f32::INFINITY, 1),
            )
        })
        .collect();
    let caps: f32 = hints
        .iter()
        .map(|(k, _)| k.size().x + 2.0 * CAP_PAD + GROUP_GAP)
        .sum();
    let words: f32 = hints.iter().map(|(_, a)| LABEL_GAP + a.size().x).sum();
    let room = rect.width() - 2.0 * TEXT_X - count.size().x;
    let (show_caps, show_words) = (caps <= room, caps + words <= room);

    let edge = f32::from(MARGIN);
    let painter = ui.painter();
    painter.hline(
        egui::Rangef::new(rect.left() - edge, rect.right() + edge),
        rect.top() + 0.5,
        Stroke::new(1.0, popup_rule()),
    );
    let cy = rect.center().y + 0.5;
    let at = |g: &Galley, x: f32| egui::pos2(x, cy - g.size().y / 2.0);
    let count_x = rect.right() - TEXT_X - count.size().x;
    painter.galley(at(&count, count_x), count, muted());
    if !show_caps {
        return;
    }
    let mut x = rect.left() + TEXT_X;
    for (key, action) in hints {
        x = cap(painter, key, x, cy).right();
        if show_words {
            x += LABEL_GAP;
            let width = action.size().x;
            painter.galley(at(&action, x), action, muted());
            x += width;
        }
        x += GROUP_GAP;
    }
}

#[allow(clippy::too_many_arguments)]
fn row_ui(
    ui: &mut egui::Ui,
    row: &Row,
    ty: &Type,
    note_terms: &[String],
    heading_terms: &[String],
    label: Option<&str>,
    width: f32,
    selected: bool,
) -> egui::Response {
    let choice = row.choice;
    // Links slice: alias and attached-file rows.
    if let Some(special) = &choice.special {
        return special_row_ui(ui, row, special, ty, note_terms, width, selected);
    }
    let enabled = choice.error.is_none();
    let (rect, response) = ui.allocate_exact_size(
        Vec2::new(ui.available_width(), row.height),
        if enabled {
            Sense::click()
        } else {
            // Shown and explained, but never activatable.
            Sense::hover()
        },
    );
    let (title_color, detail_color) = match (enabled, selected) {
        (true, true) => (ink(), muted_on_fill()),
        (true, false) => (ink(), muted()),
        (false, true) => (muted_on_fill(), muted_on_fill()),
        (false, false) => (muted(), muted()),
    };
    let ctx = ui.ctx().clone();
    // A right-aligned tag: the heading level, or "#" for "choose this note".
    let tag = match (&choice.heading, choice.choose) {
        (Some(h), _) => Some(format!("H{}", h.level)),
        (None, true) => Some("#".to_owned()),
        _ => None,
    }
    .map(|t| text(&ctx, t, &ty.key, ink(), f32::INFINITY, 1));
    let tag_width = tag
        .as_ref()
        .map_or(0.0, |g| g.size().x + 2.0 * CAP_PAD + 8.0);
    // Disabled rows are not insertable, so they do not advertise a match.
    let none: &[String] = &[];
    let (title_text, title_terms) = match &choice.heading {
        Some(h) => (h.title.as_str(), heading_terms),
        None => (row.note.title.as_str(), note_terms),
    };
    let title_terms = if enabled { title_terms } else { none };
    let title = highlighted(
        &ctx,
        title_text,
        title_terms,
        &ty.title,
        title_color,
        (width - tag_width).max(0.0),
    );
    let prefix = if choice.heading.is_some() && row.here {
        "This note · "
    } else {
        ""
    };
    let prefix_width = text(&ctx, prefix, &ty.path, muted(), f32::INFINITY, 1)
        .size()
        .x;
    let (path, path_shortened) = fit_path(
        &ctx,
        &row.note.path,
        &ty.path,
        (width - prefix_width).max(0.0),
    );
    let path_terms = if enabled && choice.heading.is_none() {
        note_terms
    } else {
        none
    };
    let path = highlighted(
        &ctx,
        &format!("{prefix}{path}"),
        path_terms,
        &ty.path,
        detail_color,
        width,
    );
    let reason = choice
        .error
        .as_deref()
        .map(|r| reason_text(&ctx, r, ty, detail_color, width));
    let elided =
        title.elided || path.elided || path_shortened || reason.as_ref().is_some_and(|g| g.elided);
    if ui.is_rect_visible(rect) {
        let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
        if selected {
            painter.rect_filled(rect, 5, if enabled { theme::selected() } else { nav() });
            if enabled {
                let bar = Rect::from_min_max(
                    rect.left_top() + Vec2::new(0.0, 9.0),
                    egui::pos2(rect.left() + 3.0, rect.bottom() - 9.0),
                );
                painter.rect_filled(bar, 2, blue());
            }
        }
        if response.has_focus() {
            painter.rect_stroke(
                rect.shrink(1.0),
                5,
                Stroke::new(1.0, blue()),
                egui::StrokeKind::Inside,
            );
        }
        painter.galley(rect.min + Vec2::new(TEXT_X, ROW_TOP), title, title_color);
        if let Some(tag) = tag {
            let x = rect.right() - TEXT_X - tag.size().x - 2.0 * CAP_PAD;
            cap(&painter, tag, x, rect.top() + ROW_TOP + ty.title_row / 2.0);
        }
        painter.galley(
            rect.min + Vec2::new(TEXT_X, ty.path_y()),
            path,
            detail_color,
        );
        if let Some(reason) = reason {
            painter.galley(
                rect.min + Vec2::new(TEXT_X, ty.reason_y()),
                reason,
                detail_color,
            );
        }
    }
    let (title, path) = (&row.note.title, &row.note.path);
    let mut spoken = match (&choice.heading, choice.choose) {
        (Some(h), _) => format!("Insert link to heading {} in {title}\n{path}", h.title),
        (None, true) => format!("Show headings in {title}\n{path}"),
        (None, false) => format!("Insert link to {title}\n{path}"),
    };
    if let Some(label) = label.filter(|_| !choice.choose) {
        spoken.push_str(&format!("\nDisplay text: {label}"));
    }
    if let Some(reason) = &choice.error {
        spoken.push_str(&format!("\nUnavailable: {reason}"));
    }
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::WidgetType::Button, enabled, selected, &spoken)
    });
    if elided {
        let mut full = match &choice.heading {
            Some(h) => format!("{}\n{title}\n{path}", h.title),
            None => format!("{title}\n{path}"),
        };
        if let Some(reason) = &choice.error {
            full.push_str(&format!("\n\nCan't link: {reason}"));
        }
        response.on_hover_text(full)
    } else {
        response
    }
}

/// Links slice: a row for a note by one of its aliases, or for a file
/// that is not a note.
fn special_row_ui(
    ui: &mut egui::Ui,
    row: &Row,
    special: &super::super::links_view::Special,
    ty: &Type,
    terms: &[String],
    width: f32,
    selected: bool,
) -> egui::Response {
    use super::super::links_view::Special;
    let enabled = row.choice.error.is_none();
    let (rect, response) = ui.allocate_exact_size(
        Vec2::new(ui.available_width(), row.height),
        if enabled {
            Sense::click()
        } else {
            Sense::hover()
        },
    );
    let ctx = ui.ctx().clone();
    let (title, detail, tag, spoken) = match special {
        Special::Alias(alias) => (
            alias.clone(),
            format!("alias of {} · {}", row.note.title, row.note.path),
            "Alias",
            format!(
                "Insert link to {} as {alias}\nalias of {}",
                row.note.title, row.note.title
            ),
        ),
        Special::File(path) => (
            path.rsplit('/').next().unwrap_or(path).to_owned(),
            path.clone(),
            "File",
            format!("Insert link to file {path}"),
        ),
    };
    let detail_color = if selected { muted_on_fill() } else { muted() };
    let tag = text(&ctx, tag, &ty.key, ink(), f32::INFINITY, 1);
    let tag_width = tag.size().x + 2.0 * CAP_PAD + 8.0;
    let none: &[String] = &[];
    let title = highlighted(
        &ctx,
        &title,
        if enabled { terms } else { none },
        &ty.title,
        if enabled { ink() } else { muted() },
        (width - tag_width).max(0.0),
    );
    let (shown, _) = fit_path(&ctx, &detail, &ty.path, width);
    let detail = text(&ctx, shown, &ty.path, detail_color, width, 1);
    let reason = row
        .choice
        .error
        .as_deref()
        .map(|r| reason_text(&ctx, r, ty, detail_color, width));
    if ui.is_rect_visible(rect) {
        let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
        if selected {
            painter.rect_filled(rect, 5, if enabled { theme::selected() } else { nav() });
            if enabled {
                let bar = Rect::from_min_max(
                    rect.left_top() + Vec2::new(0.0, 9.0),
                    egui::pos2(rect.left() + 3.0, rect.bottom() - 9.0),
                );
                painter.rect_filled(bar, 2, blue());
            }
        }
        painter.galley(rect.min + Vec2::new(TEXT_X, ROW_TOP), title, ink());
        let x = rect.right() - TEXT_X - tag.size().x - 2.0 * CAP_PAD;
        cap(&painter, tag, x, rect.top() + ROW_TOP + ty.title_row / 2.0);
        painter.galley(
            rect.min + Vec2::new(TEXT_X, ty.path_y()),
            detail,
            detail_color,
        );
        if let Some(reason) = reason {
            painter.galley(
                rect.min + Vec2::new(TEXT_X, ty.reason_y()),
                reason,
                detail_color,
            );
        }
    }
    let spoken = match &row.choice.error {
        Some(reason) => format!("{spoken}\nUnavailable: {reason}"),
        None => spoken,
    };
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::WidgetType::Button, enabled, selected, &spoken)
    });
    response
}

fn create_row_ui(
    ui: &mut egui::Ui,
    ty: &Type,
    path: &str,
    width: f32,
    selected: bool,
) -> egui::Response {
    let (rect, response) =
        ui.allocate_exact_size(Vec2::new(ui.available_width(), ROW_HEIGHT), Sense::click());
    let name = std::path::Path::new(path)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or(path);
    let title = text(
        ui.ctx(),
        format!("Create “{name}”…"),
        &ty.title,
        blue(),
        width,
        1,
    );
    let (shown, _) = fit_path(ui.ctx(), path, &ty.path, width);
    let detail = text(ui.ctx(), shown, &ty.path, muted_on_fill(), width, 1);
    if selected {
        ui.painter().rect_filled(rect, 5, theme::selected());
    }
    ui.painter()
        .galley(rect.min + Vec2::new(TEXT_X, ROW_TOP), title, blue());
    ui.painter().galley(
        rect.min + Vec2::new(TEXT_X, ty.path_y()),
        detail,
        muted_on_fill(),
    );
    response.widget_info(|| {
        egui::WidgetInfo::selected(
            egui::WidgetType::Button,
            true,
            selected,
            format!("Create {name}\n{path}\nOpens the New note dialog"),
        )
    });
    response.on_hover_text("Choose the path in New note before creating the file.")
}

/// Vertical placement as (top, outer height): below the caret when the whole
/// popup fits, else above; otherwise the roomier side with a scrolled list.
/// Only when neither side can hold one row does it overlap the caret.
fn place(caret: Rect, screen: Rect, wanted: f32, smallest: f32) -> (f32, f32) {
    let below = screen.bottom() - caret.bottom() - CARET_GAP;
    let above = caret.top() - CARET_GAP - screen.top();
    if below >= wanted {
        (caret.bottom() + CARET_GAP, wanted)
    } else if above >= wanted {
        (caret.top() - CARET_GAP - wanted, wanted)
    } else if below >= smallest && below >= above {
        (caret.bottom() + CARET_GAP, below)
    } else if above >= smallest {
        (screen.top(), above)
    } else {
        let height = wanted.min(screen.height());
        let top = (caret.bottom() + CARET_GAP)
            .min(screen.bottom() - height)
            .max(screen.top());
        (top, height)
    }
}

impl NoteLabApp {
    pub(super) fn link_popup(&mut self, ctx: &egui::Context) {
        if !self.links_enabled() {
            self.link_editor = Default::default();
            return;
        }
        let Some(view) = &mut self.link_editor.view else {
            return;
        };
        let Some(snapshot) = &self.snapshot else {
            return;
        };
        if view.graph != snapshot.graph_revision || self.current.as_deref() != Some(&view.note_id) {
            self.link_editor = Default::default();
            return;
        }
        // The editor measures the caret; without it there is nothing to anchor to.
        if !view.caret.is_finite() {
            return;
        }
        let ty = Type::new(ctx);
        let frame = egui::Frame::new()
            .fill(theme::surface())
            .stroke(Stroke::new(1.0, popup_border()))
            .corner_radius(8)
            .inner_margin(MARGIN)
            .shadow(egui::Shadow {
                offset: [0, 4],
                blur: 16,
                spread: 0,
                color: theme::shadow_ink(30),
            });
        let margin = frame.total_margin();
        let screen = ctx.screen_rect().shrink(SCREEN_INSET);
        let outer_width = MAX_WIDTH.min(screen.width()).max(0.0);
        let inner_width = (outer_width - margin.sum().x).max(0.0);
        let text_width = (inner_width - 2.0 * TEXT_X).max(0.0);

        let rows: Vec<Row> = view
            .choices
            .iter()
            .enumerate()
            .filter_map(|(index, choice)| {
                let note = snapshot.note(&choice.note).ok()?;
                let height = match &choice.error {
                    None => ROW_HEIGHT.max(ty.path_y() + ty.path_row + ROW_BOTTOM),
                    Some(r) => {
                        let lines = reason_text(ctx, r, &ty, muted(), text_width).size().y;
                        ty.reason_y() + lines.max(ty.small_row) + ROW_BOTTOM
                    }
                };
                Some(Row {
                    index,
                    choice,
                    note,
                    here: note.id == view.note_id,
                    height,
                })
            })
            .collect();
        let note_terms = terms(&view.pending.query);
        let heading_terms = terms(view.pending.fragment.as_deref().unwrap_or_default());
        let label = view
            .pending
            .label
            .as_deref()
            .map(str::trim)
            .filter(|l| !l.is_empty());
        let empty = rows
            .is_empty()
            .then_some(())
            .filter(|_| view.create.is_none())
            .map(|_| Empty::new(ctx, view, &ty, text_width));
        let list_height = match &empty {
            Some(empty) => empty.height,
            None => {
                2.0 * LIST_PAD
                    + rows.iter().map(|r| r.height).sum::<f32>()
                    + ROW_GAP * rows.len().saturating_sub(1) as f32
                    + view.create.as_ref().map_or(0.0, |_| {
                        ROW_HEIGHT + if rows.is_empty() { 0.0 } else { ROW_GAP }
                    })
            }
        };
        let chrome = margin.sum().y + MODE_HEIGHT + FOOTER_HEIGHT;
        let first = rows
            .first()
            .map_or(list_height, |r| 2.0 * LIST_PAD + r.height);
        let cap = (LIST_PAD + VISIBLE_ROWS * (ROW_HEIGHT + ROW_GAP)).max(first);
        let (top, height) = place(
            view.caret,
            screen,
            chrome + list_height.min(cap),
            chrome + list_height.min(first),
        );
        let list_view = (height - chrome).max(0.0);
        // Line the row text up under the caret, then keep the popup on screen.
        let left = (view.caret.left() - margin.left - TEXT_X)
            .min(screen.right() - outer_width)
            .max(screen.left());
        let enter = if view.create.is_some() && view.selected == view.choices.len() {
            "New note"
        } else if view.kind == Kind::ChooseNote {
            "Select"
        } else {
            "Insert"
        };

        let (selected, reveal, total) = (view.selected, view.reveal, view.total);
        // An actual move event, not a delta: the first pointer event has no delta,
        // and a list scrolling under a resting pointer must not change selection.
        let pointer_moved = ctx.input(|i| {
            i.events
                .iter()
                .any(|e| matches!(e, egui::Event::PointerMoved(_)))
        });
        let mut chosen = None;
        let mut create = false;
        let mut pointed = None;
        let out = egui::Area::new(egui::Id::new("note_link_suggestions"))
            .order(egui::Order::Foreground)
            .fixed_pos(egui::pos2(left, top))
            .constrain_to(screen)
            .show(ctx, |ui| {
                frame.show(ui, |ui| {
                    ui.spacing_mut().item_spacing = Vec2::ZERO;
                    ui.set_width(inner_width);
                    mode_row(ui, &ty, view, snapshot);
                    egui::ScrollArea::vertical()
                        .id_salt("link_choices")
                        .max_height(list_view)
                        .min_scrolled_height(list_view)
                        .auto_shrink([false, true])
                        .show(ui, |ui| {
                            if let Some(empty) = &empty {
                                empty.show(ui);
                                return;
                            }
                            ui.add_space(LIST_PAD);
                            for (n, row) in rows.iter().enumerate() {
                                if n > 0 {
                                    ui.add_space(ROW_GAP);
                                }
                                let is_selected = row.index == selected;
                                let response = ui
                                    .push_id(
                                        (
                                            &row.choice.note,
                                            row.choice.heading.as_ref().map(|h| &h.anchor),
                                            row.choice.choose,
                                            // Links slice.
                                            &row.choice.special,
                                        ),
                                        |ui| {
                                            row_ui(
                                                ui,
                                                row,
                                                &ty,
                                                &note_terms,
                                                &heading_terms,
                                                label,
                                                text_width,
                                                is_selected,
                                            )
                                        },
                                    )
                                    .inner;
                                if reveal && is_selected {
                                    response.scroll_to_me(None);
                                }
                                if response.clicked() {
                                    chosen = Some(row.choice.clone());
                                }
                                // Moving the pointer over an insertable row selects it;
                                // a resting pointer never takes over from the keyboard.
                                if pointer_moved
                                    && row.choice.error.is_none()
                                    && !is_selected
                                    && response.hovered()
                                {
                                    pointed = Some(row.index);
                                }
                            }
                            if let Some(path) = &view.create {
                                if !rows.is_empty() {
                                    ui.add_space(ROW_GAP);
                                }
                                let index = view.choices.len();
                                let response = ui
                                    .push_id("create_note_link", |ui| {
                                        create_row_ui(ui, &ty, path, text_width, selected == index)
                                    })
                                    .inner;
                                if reveal && selected == index {
                                    response.scroll_to_me(None);
                                }
                                if response.clicked() {
                                    create = true;
                                }
                                if pointer_moved && response.hovered() {
                                    pointed = Some(index);
                                }
                            }
                            ui.add_space(LIST_PAD);
                        });
                    footer(ui, &ty, rows.len(), total, enter);
                });
            });
        view.popup = out.response.rect;
        view.reveal = false;
        if let Some(index) = pointed {
            view.selected = index;
            ctx.request_repaint();
        }
        if let Some(choice) = chosen {
            self.insert_link(ctx, &choice);
        } else if create {
            let path = view.create.clone().unwrap();
            self.begin_link_creation(ctx, &path);
        }
    }
}

#[cfg(test)]
#[path = "desktop_link_popup_tests.rs"]
mod tests;
