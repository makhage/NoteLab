//! Panes slice: page previews everywhere. A view offers a note while the
//! pointer rests on it (with ⌘ held, or on hover alone, per source in
//! Settings › Panes); after a short wait a card shows the note rendered as
//! in Read view (the first 60 blocks, scrollable). A link inside a card
//! opens a card of its own beside it, up to three deep; clicking a link
//! opens that note. A card stays while the pointer is on what opened it,
//! on the card, or on a card it opened, and closes a moment after it leaves.
use super::*;
use crate::panes::PaneSettings;

/// Wait before a card opens on hover alone, and with ⌘ held.
const DELAY: f64 = 0.45;
const COMMAND_DELAY: f64 = 0.12;
/// Time to cross from a row to its card before the card closes.
const GRACE: f64 = 0.35;
/// Cards open at once, at most.
pub(in crate::desktop) const MAX_LEVELS: usize = 3;
/// Blocks a card renders at most.
pub(in crate::desktop) const MAX_BLOCKS: usize = 60;
const WIDTH: f32 = 380.0;
const HEIGHT: f32 = 320.0;

#[derive(Clone)]
struct Offer {
    note: String,
    anchor: egui::Rect,
    level: usize,
    since: f64,
    pass: u64,
}

#[derive(Clone)]
struct Card {
    note: String,
    anchor: egui::Rect,
    rect: egui::Rect,
    away: Option<f64>,
}

#[derive(Clone, Default)]
struct Stack {
    cards: Vec<Card>,
    offer: Option<Offer>,
}

fn key() -> egui::Id {
    egui::Id::new("nav_page_previews")
}

/// A row for `note` drawn with `response`: offer its preview while hovered.
pub(in crate::desktop) fn source(
    response: &egui::Response,
    note: &str,
    source: &str,
    settings: &PaneSettings,
) {
    if response.hovered() {
        offer(&response.ctx, note, response.rect, source, settings);
    }
}

/// Offer `note`'s preview beside `anchor` (the pointer is on it).
pub(in crate::desktop) fn offer(
    ctx: &egui::Context,
    note: &str,
    anchor: egui::Rect,
    source: &str,
    settings: &PaneSettings,
) {
    let mode = settings.preview(source);
    let command = ctx.input(|i| i.modifiers.command);
    if mode == "off" || (mode == "cmd" && !command) {
        return;
    }
    record(ctx, note, anchor, 0);
}

fn record(ctx: &egui::Context, note: &str, anchor: egui::Rect, level: usize) {
    if level >= MAX_LEVELS {
        return;
    }
    let now = ctx.input(|i| i.time);
    let pass = ctx.cumulative_pass_nr();
    ctx.data_mut(|d| {
        let stack = d.get_temp_mut_or_default::<Stack>(key());
        let since = stack
            .offer
            .as_ref()
            .filter(|o| o.note == note && o.level == level && o.pass + 1 >= pass)
            .map_or(now, |o| o.since);
        stack.offer = Some(Offer {
            note: note.to_owned(),
            anchor,
            level,
            since,
            pass,
        });
    });
}

/// The notes whose cards are open, shallowest first (for tests and checks).
#[cfg(test)]
pub(in crate::desktop) fn open_cards(ctx: &egui::Context) -> Vec<String> {
    ctx.data(|d| d.get_temp::<Stack>(key()))
        .unwrap_or_default()
        .cards
        .into_iter()
        .map(|c| c.note)
        .collect()
}

impl NoteLabApp {
    /// Open, draw and close the preview cards.
    pub(in crate::desktop) fn hover_previews(&mut self, ctx: &egui::Context) {
        let mut stack: Stack = ctx.data(|d| d.get_temp(key())).unwrap_or_default();
        if stack.cards.is_empty() && stack.offer.is_none() {
            return;
        }
        let Some(s) = self.snapshot.clone() else {
            return;
        };
        let now = ctx.input(|i| i.time);
        let pass = ctx.cumulative_pass_nr();
        if let Some(o) = stack.offer.clone() {
            if o.pass + 1 < pass || s.note(&o.note).is_err() {
                stack.offer = None;
            } else {
                let wait = if ctx.input(|i| i.modifiers.command) {
                    COMMAND_DELAY
                } else {
                    DELAY
                };
                let waited = now - o.since;
                if waited >= wait {
                    if stack.cards.get(o.level).is_none_or(|c| c.note != o.note) {
                        stack.cards.truncate(o.level);
                        stack.cards.push(Card {
                            note: o.note.clone(),
                            anchor: o.anchor,
                            rect: o.anchor,
                            away: None,
                        });
                    } else if let Some(c) = stack.cards.get_mut(o.level) {
                        c.anchor = o.anchor;
                    }
                    stack.offer = None;
                } else {
                    ctx.request_repaint_after(std::time::Duration::from_secs_f64(wait - waited));
                }
            }
        }
        // Draw each card; a link inside one offers the next card.
        let mut open = None;
        for level in 0..stack.cards.len() {
            let card = stack.cards[level].clone();
            let Ok(note) = s.note(&card.note) else {
                stack.cards.truncate(level);
                break;
            };
            let (rect, clicked) = self.preview_card(ctx, &s, note, card.anchor, level);
            stack.cards[level].rect = rect;
            if let Some(link) = clicked {
                open = Some(link);
            }
            if let Some((link, at)) = super::super::preview::take_hover_in(ctx, rect) {
                if let Some(target) = resolve(&s, &note.id, &link) {
                    // Offers persist through `record`; keep the stack's view.
                    ctx.data_mut(|d| d.insert_temp(key(), stack.clone()));
                    record(ctx, &target, at, level + 1);
                    stack.offer = ctx
                        .data(|d| d.get_temp::<Stack>(key()))
                        .and_then(|s| s.offer);
                }
            }
        }
        // Close cards the pointer has left (deepest first).
        let pointer = ctx.pointer_hover_pos();
        let mut inside_deeper = stack
            .offer
            .as_ref()
            .is_some_and(|o| o.pass + 1 >= pass && o.level >= stack.cards.len());
        for level in (0..stack.cards.len()).rev() {
            let c = &mut stack.cards[level];
            let here = pointer.is_some_and(|p| {
                c.rect.expand(4.0).contains(p) || c.anchor.expand(2.0).contains(p)
            }) || stack
                .offer
                .as_ref()
                .is_some_and(|o| o.level == level && o.note == c.note);
            if here || inside_deeper {
                c.away = None;
                inside_deeper = true;
            } else {
                let since = *c.away.get_or_insert(now);
                if now - since > GRACE {
                    stack.cards.truncate(level);
                } else {
                    ctx.request_repaint_after(std::time::Duration::from_secs_f64(GRACE));
                }
            }
        }
        if let Some(id) = open {
            stack = Stack::default();
            self.nav.asks.push(Ask::Open {
                id,
                new_tab: ctx.input(|i| i.modifiers.command),
            });
        }
        ctx.data_mut(|d| d.insert_temp(key(), stack));
    }

    /// One card: the note rendered, beside its anchor. Returns where it is
    /// and a note a link in it asks to open.
    fn preview_card(
        &self,
        ctx: &egui::Context,
        s: &Snapshot,
        note: &Note,
        anchor: egui::Rect,
        level: usize,
    ) -> (egui::Rect, Option<String>) {
        let screen = ctx.screen_rect();
        let width = WIDTH.min(screen.width() - 24.0);
        let mut at = egui::pos2(anchor.right() + 10.0, anchor.top() - 8.0);
        if at.x + width > screen.right() - 8.0 {
            at.x = (anchor.left() - width - 10.0).max(screen.left() + 8.0);
        }
        at.y =
            at.y.min(screen.bottom() - HEIGHT - 60.0)
                .max(screen.top() + 8.0);
        // An open note shows its current writing.
        let (text, revision) = match self.buffers.get(&note.id).filter(|b| b.dirty()) {
            Some(b) => (b.text.as_str(), crate::revision(&b.text)),
            None => (note.text.as_str(), note.revision.clone()),
        };
        let cache = egui::Id::new(("nav_preview_blocks", &note.id));
        type Cached = (String, Arc<Vec<ReadBlock>>);
        let blocks = match ctx.data(|d| d.get_temp::<Cached>(cache)) {
            Some((r, b)) if r == revision => b,
            _ => {
                let b = Arc::new(super::super::reader::read_blocks(text));
                ctx.data_mut(|d| d.insert_temp(cache, (revision, b.clone())));
                b
            }
        };
        let mut clicked = None;
        let response = egui::Area::new(egui::Id::new(("nav_preview_card", level)))
            .order(egui::Order::Foreground)
            .fixed_pos(at)
            .show(ctx, |ui| {
                egui::Frame::popup(ui.style())
                    .fill(theme::surface())
                    .stroke(egui::Stroke::new(1.0, theme::popup_border()))
                    .corner_radius(10)
                    .inner_margin(egui::Margin::same(14))
                    .show(ui, |ui| {
                        ui.set_width(width - 28.0);
                        let title = ui.add(
                            egui::Label::new(
                                RichText::new(&note.title).size(15.5).strong().color(ink()),
                            )
                            .truncate()
                            .sense(egui::Sense::click()),
                        );
                        title.widget_info(|| {
                            egui::WidgetInfo::labeled(
                                egui::WidgetType::Button,
                                true,
                                format!("Preview of {}", note.title),
                            )
                        });
                        if title.clicked() {
                            clicked = Some(note.id.clone());
                        }
                        ui.label(RichText::new(&note.path).size(11.0).color(muted()));
                        ui.add_space(6.0);
                        egui::ScrollArea::vertical()
                            .id_salt(("nav_preview_scroll", level, &note.id))
                            .max_height(HEIGHT)
                            .auto_shrink([false, true])
                            .show(ui, |ui| {
                                let mut navigation =
                                    super::super::reader::ReadNavigation::default();
                                let _pictures = super::super::images::NoteScope::enter(&note.path);
                                let skip =
                                    usize::from(blocks.first().is_some_and(|b| b.is_title()));
                                for (i, block) in
                                    blocks.iter().skip(skip).take(MAX_BLOCKS).enumerate()
                                {
                                    let link = ui
                                        .push_id(("nav_preview_block", level, i), |ui| {
                                            super::super::reader::draw_read_block(
                                                ui,
                                                block,
                                                &mut navigation,
                                            )
                                        })
                                        .inner;
                                    if let Some(link) = link {
                                        if let Some(target) = resolve(s, &note.id, &link) {
                                            clicked = Some(target);
                                        }
                                    }
                                }
                                if blocks.len() > MAX_BLOCKS + skip {
                                    chrome::note(ui, "More in the note.");
                                }
                                if blocks.len() <= skip {
                                    chrome::note(ui, "This note is empty.");
                                }
                            });
                    });
            })
            .response;
        (response.rect, clicked)
    }
}

/// The note a link in `from` reaches, when it reaches exactly one.
fn resolve(s: &Snapshot, from: &str, link: &super::super::reader::ReadLink) -> Option<String> {
    let target = crate::graph::decode_destination(&link.destination)?;
    s.neighbors(from, false)
        .ok()?
        .into_iter()
        .find(|c| {
            c.target_text == target
                && c.provenance == link.provenance()
                && c.resolution == "resolved"
        })
        .and_then(|c| c.target_id.clone())
}
