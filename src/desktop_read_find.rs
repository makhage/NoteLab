//! Find in Read view (editing slice). ⌘F while reading opens a bar above
//! the rendered note: matches are counted across the note, highlighted in
//! the text on screen (the current one stronger), and Return, Shift-Return,
//! Next and Previous step through them, scrolling each into view. Matching
//! runs within each piece of styled text, so a phrase split by formatting is
//! not found; Match case is honoured. The note is never changed.
//!
//! Drawing stays as it was: `begin_block` and `block_drawn` (Read view
//! loop) bracket each top-level block, and `mark` (in `draw_inlines`) splits
//! the spans being drawn at their matches. Outside a bracketed block, or
//! with the bar closed, `mark` does nothing.
use super::super::find::matches_in;
use super::super::*;
use super::{Inline, ReadBlock};
use std::cell::RefCell;

#[derive(Clone, Default)]
struct ReadFind {
    open: bool,
    query: String,
    case: bool,
    current: usize,
    focus: bool,
    /// The block to scroll to, and the frame that asked.
    scroll: Option<(usize, u64)>,
}

fn key() -> egui::Id {
    egui::Id::new("read_find_bar")
}
fn load(ctx: &egui::Context) -> ReadFind {
    ctx.data(|d| d.get_temp(key())).unwrap_or_default()
}
fn store(ctx: &egui::Context, state: ReadFind) {
    ctx.data_mut(|d| d.insert_temp(key(), state));
}

/// Open the bar (⌘F in Read view).
pub(in crate::desktop) fn open(ctx: &egui::Context) {
    let mut state = load(ctx);
    state.open = true;
    state.focus = true;
    store(ctx, state);
}

/// Whether the bar is open (tests).
#[cfg(test)]
pub(in crate::desktop) fn is_open(ctx: &egui::Context) -> bool {
    load(ctx).open
}

/// The spans of a block in drawing order.
fn spans_of<'a>(block: &'a ReadBlock, out: &mut Vec<&'a Inline>, depth: usize) {
    if depth > 64 {
        return;
    }
    match block {
        ReadBlock::Text { spans, .. } => out.extend(spans),
        ReadBlock::List { items, .. } => {
            for item in items {
                for b in &item.blocks {
                    spans_of(b, out, depth + 1);
                }
            }
        }
        ReadBlock::Quote(blocks) | ReadBlock::Footnote { blocks, .. } => {
            for b in blocks {
                spans_of(b, out, depth + 1);
            }
        }
        ReadBlock::Callout { title, blocks, .. } => {
            out.extend(title);
            for b in blocks {
                spans_of(b, out, depth + 1);
            }
        }
        ReadBlock::Table(t) => {
            for cell in t.header.iter().chain(t.rows.iter().flatten()) {
                out.extend(cell);
            }
        }
        _ => {}
    }
}

/// Spans whose text is searched (pictures and formulas are not).
fn searched(span: &Inline) -> bool {
    span.image.is_none() && span.math.is_none()
}

/// Matches before each top-level block, and the total at the end.
struct Counts {
    revision: String,
    query: String,
    case: bool,
    before: Vec<usize>,
}
fn counts(
    ctx: &egui::Context,
    revision: &str,
    blocks: &[ReadBlock],
    query: &str,
    case: bool,
) -> Arc<Counts> {
    let slot = egui::Id::new("read_find_counts");
    if let Some(hit) = ctx.data(|d| d.get_temp::<Arc<Counts>>(slot)) {
        if hit.revision == revision && hit.query == query && hit.case == case {
            return hit;
        }
    }
    let mut before = Vec::with_capacity(blocks.len() + 1);
    let mut total = 0usize;
    for (i, block) in blocks.iter().enumerate() {
        before.push(total);
        // The title and whole-paragraph embeds are drawn another way.
        if (i == 0 && block.is_title()) || block.embed_target().is_some() {
            continue;
        }
        let mut spans = Vec::new();
        spans_of(block, &mut spans, 0);
        total += spans
            .iter()
            .filter(|s| searched(s))
            .map(|s| matches_in(&s.text, query, case).len())
            .sum::<usize>();
    }
    before.push(total);
    let built = Arc::new(Counts {
        revision: revision.to_owned(),
        query: query.to_owned(),
        case,
        before,
    });
    ctx.data_mut(|d| d.insert_temp(slot, built.clone()));
    built
}

/// The match marking for the block being drawn.
struct Active {
    query: String,
    case: bool,
    next: usize,
    current: usize,
}
thread_local! {
    static ACTIVE: RefCell<Option<Active>> = const { RefCell::new(None) };
}

/// Before the Read view draws top-level block `index`.
pub(in crate::desktop) fn begin_block(ctx: &egui::Context, index: usize) {
    let state = load(ctx);
    let active = (state.open && !state.query.is_empty())
        .then(|| {
            let counts: Arc<Counts> =
                ctx.data(|d| d.get_temp(egui::Id::new("read_find_counts")))?;
            (counts.query == state.query && counts.case == state.case).then(|| Active {
                next: counts.before.get(index).copied().unwrap_or(usize::MAX),
                current: state.current,
                query: state.query.clone(),
                case: state.case,
            })
        })
        .flatten();
    ACTIVE.with(|a| *a.borrow_mut() = active);
}

/// After the Read view drew block `index` at `rect`: stop marking, and
/// scroll to it when it holds the current match.
pub(in crate::desktop) fn block_drawn(ui: &egui::Ui, index: usize, rect: egui::Rect) {
    ACTIVE.with(|a| *a.borrow_mut() = None);
    let mut state = load(ui.ctx());
    if state.scroll.is_some_and(|(block, _)| block == index) {
        ui.scroll_to_rect(rect, Some(egui::Align::Center));
        state.scroll = None;
        store(ui.ctx(), state);
    }
}

/// Whether a match still has to be scrolled to (blocks must be drawn).
pub(in crate::desktop) fn scrolling(ctx: &egui::Context) -> bool {
    let state = load(ctx);
    match state.scroll {
        // Give up after a few frames (the block may be folded away).
        Some((_, asked)) if ctx.cumulative_pass_nr() > asked + 4 => {
            store(
                ctx,
                ReadFind {
                    scroll: None,
                    ..state
                },
            );
            false
        }
        Some(_) => true,
        None => false,
    }
}

/// The spans with matches split out and marked, when this block is being
/// searched and they hold any.
pub(super) fn mark(spans: &[Inline]) -> Option<Vec<Inline>> {
    ACTIVE.with(|a| {
        let mut active = a.borrow_mut();
        let active = active.as_mut()?;
        let mut out: Option<Vec<Inline>> = None;
        for (k, span) in spans.iter().enumerate() {
            let found = if searched(span) {
                matches_in(&span.text, &active.query, active.case)
            } else {
                Vec::new()
            };
            if found.is_empty() {
                if let Some(out) = &mut out {
                    out.push(span.clone());
                }
                continue;
            }
            let out = out.get_or_insert_with(|| spans[..k].to_vec());
            let mut last = 0;
            for r in found {
                if r.start > last {
                    out.push(Inline {
                        text: span.text[last..r.start].to_owned(),
                        ..span.clone()
                    });
                }
                let current = active.next == active.current;
                out.push(Inline {
                    text: span.text[r.clone()].to_owned(),
                    found: if current { 2 } else { 1 },
                    ..span.clone()
                });
                active.next = active.next.saturating_add(1);
                last = r.end;
            }
            if last < span.text.len() {
                out.push(Inline {
                    text: span.text[last..].to_owned(),
                    ..span.clone()
                });
            }
        }
        out
    })
}

/// The ground behind a match: 1 an ordinary one, 2 the current one.
pub(in crate::desktop) fn found_color(found: u8) -> egui::Color32 {
    if found >= 2 {
        theme::pick((255, 196, 80), (160, 116, 24))
    } else {
        theme::pick((255, 233, 150), (92, 76, 20))
    }
}

impl NoteLabApp {
    /// The bar above the rendered note (Read view).
    pub(in crate::desktop) fn read_find_bar(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let mut state = load(&ctx);
        if !state.open {
            return;
        }
        let Some((revision, blocks)) = &self.reader_cache else {
            return;
        };
        let counted = counts(&ctx, revision, blocks, &state.query, state.case);
        let total = *counted.before.last().unwrap_or(&0);
        state.current = state.current.min(total.saturating_sub(1));
        let mut step: Option<bool> = None;
        let mut close = false;
        let mut typing = false;
        egui::Frame::NONE
            .fill(theme::rail())
            .stroke(egui::Stroke::new(1.0, theme::rule()))
            .corner_radius(8)
            .inner_margin(egui::Margin::symmetric(10, 6))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    let field = ui.add(
                        chrome::text_field(&mut state.query, "Find in this note")
                            .desired_width(220.0)
                            .id_salt("read_find_query"),
                    );
                    if state.focus {
                        field.request_focus();
                        state.focus = false;
                    }
                    typing |= field.has_focus();
                    if field.changed() {
                        state.current = 0;
                        step = Some(true);
                        state.current = usize::MAX;
                    }
                    if field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                        step = Some(!ui.input(|i| i.modifiers.shift));
                        field.request_focus();
                    }
                    let count = if state.query.is_empty() {
                        String::new()
                    } else if total == 0 {
                        "No matches".into()
                    } else {
                        format!("{} of {total}", state.current.min(total - 1) + 1)
                    };
                    ui.label(RichText::new(count).size(12.0).color(muted()));
                    if ui
                        .add_enabled(total > 0, chrome::Action::new("Previous").small())
                        .clicked()
                    {
                        step = Some(false);
                    }
                    if ui
                        .add_enabled(total > 0, chrome::Action::new("Next").small())
                        .clicked()
                    {
                        step = Some(true);
                    }
                    if ui
                        .add(chrome::Action::new("Match case").small().toggle(state.case))
                        .clicked()
                    {
                        state.case = !state.case;
                        state.current = usize::MAX;
                        step = Some(true);
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        close =
                            chrome::icon_button(ui, chrome::Icon::Close, "Close find").clicked();
                    });
                });
            });
        let focus = ctx.memory(|m| m.focused());
        if (typing || focus.is_none()) && ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            close = true;
        }
        if close {
            store(&ctx, ReadFind::default());
            return;
        }
        if let Some(forward) = step {
            let counted = counts(&ctx, revision, blocks, &state.query, state.case);
            let total = *counted.before.last().unwrap_or(&0);
            if total > 0 {
                state.current = if state.current >= total {
                    0
                } else if forward {
                    (state.current + 1) % total
                } else {
                    (state.current + total - 1) % total
                };
                let block = counted.before.partition_point(|&b| b <= state.current) - 1;
                state.scroll = Some((block, ctx.cumulative_pass_nr()));
                ctx.request_repaint();
            } else {
                state.current = 0;
            }
        }
        store(&ctx, state);
    }
}
