//! Panes slice: the outline pane. A note's headings, filtered, folded under
//! their parents, with the heading that holds the caret (Write view) or the
//! reading position (Read view) marked. Dragging a heading moves its whole
//! section to before another heading, as one undoable edit; links do not
//! change, because the text only moves within the note.
use super::*;
use crate::outline_sections::{self as sections, Heading};
use std::collections::HashSet;

/// Headings listed at most.
const SHOWN: usize = 400;
const ROW: f32 = 24.0;

#[derive(Default)]
pub(in crate::desktop) struct OutlineState {
    /// Headings by note: (note, text length, editor activity, revision) → headings.
    cache: Option<(String, usize, u64, String, Arc<Vec<Heading>>)>,
    filters: std::collections::HashMap<Host, String>,
    /// Folded headings, by note and heading line start.
    folded: HashSet<(String, usize)>,
    /// The caret's heading: (note, caret, editor activity, text length) → heading.
    caret: Option<(String, usize, u64, usize, Option<usize>)>,
}

/// Read view hook: heading block `index` of `note` is drawn at `rect`.
/// The last heading at or above the top of the view is the reading position.
pub(in crate::desktop) fn saw_heading(
    ctx: &egui::Context,
    note: &str,
    index: usize,
    rect: egui::Rect,
    top: f32,
) {
    if rect.top() <= top + 48.0 {
        let pass = ctx.cumulative_pass_nr();
        ctx.data_mut(|d| {
            d.insert_temp(
                egui::Id::new("nav_reading_heading"),
                (note.to_owned(), index, pass),
            )
        });
    }
}

impl NoteLabApp {
    fn outline_headings(&mut self, id: &str) -> Option<Arc<Vec<Heading>>> {
        let b = self.buffers.get(id);
        let (text, revision) = match b {
            Some(b) => (b.text.as_str(), b.base_revision.as_str()),
            None => {
                let n = self.snapshot.as_ref()?.note(id).ok()?;
                (n.text.as_str(), n.revision.as_str())
            }
        };
        let activity = if self.current.as_deref() == Some(id) {
            self.editor_activity
        } else {
            0
        };
        if let Some((n, len, act, rev, h)) = &self.nav.outline.cache {
            if n == id && *len == text.len() && *act == activity && rev == revision {
                return Some(h.clone());
            }
        }
        let headings = Arc::new(sections::headings(text));
        self.nav.outline.cache = Some((
            id.to_owned(),
            text.len(),
            activity,
            revision.to_owned(),
            headings.clone(),
        ));
        Some(headings)
    }

    /// The heading to mark: the caret's (Write) or the reading position (Read).
    fn outline_here(
        &mut self,
        ctx: &egui::Context,
        id: &str,
        headings: &[Heading],
    ) -> Option<usize> {
        if self.current.as_deref() != Some(id) {
            return None;
        }
        match self.mode {
            Mode::Write => {
                let text = &self.buffers.get(id)?.text;
                let state = egui::text_edit::TextEditState::load(
                    ctx,
                    super::super::link_editor::editor_id(id),
                )?;
                let caret = state.cursor.char_range()?.primary.index;
                // Kept until the caret, the text or the note moves.
                if let Some((n, c, a, len, here)) = &self.nav.outline.caret {
                    if n == id && *c == caret && *a == self.editor_activity && *len == text.len() {
                        return *here;
                    }
                }
                let byte = text
                    .char_indices()
                    .nth(caret)
                    .map_or(text.len(), |(b, _)| b);
                let here = sections::containing(headings, byte);
                self.nav.outline.caret =
                    Some((id.to_owned(), caret, self.editor_activity, text.len(), here));
                here
            }
            Mode::Read => {
                // No heading above the top of the view on the last frame: the
                // first heading (usually the title) is where reading is.
                let first = Some(0).filter(|_| !headings.is_empty());
                let Some((note, index, pass)) = ctx.data(|d| {
                    d.get_temp::<(String, usize, u64)>(egui::Id::new("nav_reading_heading"))
                }) else {
                    return first;
                };
                if note != id || pass + 1 < ctx.cumulative_pass_nr() {
                    return first;
                }
                let blocks = &self.reader_cache.as_ref()?.1;
                let ordinal = blocks
                    .iter()
                    .take(index + 1)
                    .filter(|b| b.heading_level().is_some())
                    .count();
                ordinal.checked_sub(1).filter(|o| *o < headings.len())
            }
            Mode::Map => None,
        }
    }

    /// The outline pane.
    pub(in crate::desktop) fn outline_pane(
        &mut self,
        ui: &mut egui::Ui,
        host: Host,
        note: Option<String>,
    ) {
        let ctx = ui.ctx().clone();
        let Some(id) = note
            .filter(|n| self.can_visit(n))
            .or_else(|| self.current.clone())
        else {
            chrome::note(ui, "Open a note to see its headings.");
            return;
        };
        let title = self.tab_title(&View::Note {
            id: id.clone(),
            mode: crate::workbench::NoteMode::Read,
        });
        if matches!(host, Host::Tab(_)) {
            ui.label(
                RichText::new(format!("Outline of {title}"))
                    .size(18.0)
                    .color(ink()),
            );
            ui.add_space(8.0);
        }
        let Some(headings) = self.outline_headings(&id) else {
            return;
        };
        let here = self.outline_here(&ctx, &id, &headings);
        let mut filter = self
            .nav
            .outline
            .filters
            .get(&host)
            .cloned()
            .unwrap_or_default();
        let mut fold_all = None;
        ui.horizontal(|ui| {
            let field = ui.add(
                egui::TextEdit::singleline(&mut filter)
                    .hint_text("Filter headings…")
                    .desired_width((ui.available_width() - 60.0).max(60.0)),
            );
            let value = filter.clone();
            field.widget_info(|| {
                let mut info =
                    egui::WidgetInfo::labeled(egui::WidgetType::TextEdit, true, "Filter headings");
                info.current_text_value = Some(value.clone());
                info
            });
            if chrome::icon_button(ui, chrome::Icon::Collapse, "Collapse all headings").clicked() {
                fold_all = Some(true);
            }
            if chrome::icon_button(ui, chrome::Icon::Plus, "Expand all headings").clicked() {
                fold_all = Some(false);
            }
        });
        self.nav.outline.filters.insert(host, filter.clone());
        match fold_all {
            Some(true) => {
                for (i, h) in headings.iter().enumerate() {
                    let has_children = headings.get(i + 1).is_some_and(|n| n.level > h.level);
                    if has_children {
                        self.nav.outline.folded.insert((id.clone(), h.line.start));
                    }
                }
            }
            Some(false) => self.nav.outline.folded.retain(|(n, _)| *n != id),
            None => {}
        }
        if headings.is_empty() {
            chrome::note(ui, "This note has no headings.");
            return;
        }
        let f = filter.trim().to_lowercase();
        let top = headings.iter().map(|h| h.level).min().unwrap_or(1);
        let settings = self.notebook_settings.settings.panes.clone();
        let editable = self.buffers.contains_key(&id);
        let mut rows: Vec<(usize, egui::Rect)> = Vec::new();
        let mut toggle = None;
        let mut picked = None;
        let mut dragged: Option<usize> = None;
        let mut dropped: Option<(usize, egui::Pos2)> = None;
        egui::ScrollArea::vertical()
            .id_salt(("nav_outline", host))
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                // A folded heading hides the headings under it.
                let mut hidden_below: Option<u8> = None;
                for (i, h) in headings.iter().enumerate().take(SHOWN) {
                    if let Some(level) = hidden_below {
                        if h.level > level {
                            continue;
                        }
                        hidden_below = None;
                    }
                    let folded = self
                        .nav
                        .outline
                        .folded
                        .contains(&(id.clone(), h.line.start));
                    let has_children = headings.get(i + 1).is_some_and(|n| n.level > h.level);
                    if f.is_empty() && folded && has_children {
                        hidden_below = Some(h.level);
                    }
                    if !f.is_empty() && !h.title.to_lowercase().contains(&f) {
                        continue;
                    }
                    let depth = if f.is_empty() {
                        f32::from(h.level.saturating_sub(top).min(5))
                    } else {
                        0.0
                    };
                    let (rect, _) = ui.allocate_exact_size(
                        Vec2::new(ui.available_width(), ROW),
                        egui::Sense::hover(),
                    );
                    let row = ui.interact(
                        rect,
                        ui.id().with(("outline_row", i)),
                        egui::Sense::click_and_drag(),
                    );
                    let name = format!("Heading {}", h.title);
                    row.widget_info(|| {
                        egui::WidgetInfo::selected(
                            egui::WidgetType::Button,
                            true,
                            here == Some(i),
                            &name,
                        )
                    });
                    rows.push((i, rect));
                    let arrow_rect = egui::Rect::from_min_size(
                        rect.left_top() + Vec2::new(depth * 14.0, 0.0),
                        Vec2::new(16.0, ROW),
                    );
                    if has_children && f.is_empty() {
                        let arrow = ui.interact(
                            arrow_rect,
                            ui.id().with(("outline_fold", i)),
                            egui::Sense::click(),
                        );
                        let fold_name =
                            format!("{} {}", if folded { "Expand" } else { "Collapse" }, h.title);
                        arrow.widget_info(|| {
                            egui::WidgetInfo::labeled(egui::WidgetType::Button, true, &fold_name)
                        });
                        if arrow.clicked() {
                            toggle = Some(h.line.start);
                        }
                    }
                    if ui.is_rect_visible(rect) {
                        let painter = ui.painter();
                        if here == Some(i) {
                            painter.rect_filled(rect, 5, theme::selected());
                            painter.rect_filled(
                                egui::Rect::from_min_size(
                                    rect.left_top() + Vec2::new(0.0, 5.0),
                                    Vec2::new(3.0, ROW - 10.0),
                                ),
                                1.5,
                                blue(),
                            );
                        } else if row.hovered() {
                            painter.rect_filled(rect, 5, theme::hover());
                        }
                        if has_children && f.is_empty() {
                            painter.text(
                                arrow_rect.center(),
                                egui::Align2::CENTER_CENTER,
                                if folded { "▸" } else { "▾" },
                                egui::FontId::proportional(10.5),
                                muted(),
                            );
                        }
                        let size = if h.level <= top + 1 { 13.5 } else { 12.5 };
                        let mut job = egui::text::LayoutJob::simple_singleline(
                            h.title.clone(),
                            egui::FontId::proportional(size),
                            ink(),
                        );
                        job.wrap.max_width = (rect.width() - depth * 14.0 - 22.0).max(10.0);
                        job.wrap.max_rows = 1;
                        job.wrap.break_anywhere = true;
                        let galley = ui.fonts(|fonts| fonts.layout_job(job));
                        painter.galley(
                            egui::pos2(
                                arrow_rect.right() + 2.0,
                                rect.center().y - galley.size().y / 2.0,
                            ),
                            galley,
                            ink(),
                        );
                    }
                    hover::source(&row, &id, "outline", &settings);
                    if row.clicked() {
                        picked = Some(i);
                    }
                    if row.dragged() && editable && f.is_empty() {
                        dragged = Some(i);
                        ctx.set_cursor_icon(egui::CursorIcon::Grabbing);
                    }
                    if row.drag_stopped() && editable && f.is_empty() {
                        if let Some(p) = ctx.pointer_interact_pos() {
                            dropped = Some((i, p));
                        }
                    }
                }
                // Where a dragged heading would go: a line between rows.
                if let (Some(from), Some(p)) = (dragged, ctx.pointer_interact_pos()) {
                    let to = drop_target(&rows, p, headings.len());
                    let y = rows
                        .iter()
                        .find(|(i, _)| *i == to)
                        .map_or(rows.last().map_or(0.0, |r| r.1.bottom()), |r| r.1.top());
                    if to != from {
                        let x = rows
                            .first()
                            .map_or(egui::Rangef::new(0.0, 0.0), |r| r.1.x_range());
                        ui.painter().hline(x, y, egui::Stroke::new(2.0, blue()));
                    }
                }
            });
        if let Some(start) = toggle {
            let key = (id.clone(), start);
            if !self.nav.outline.folded.remove(&key) {
                self.nav.outline.folded.insert(key);
            }
        }
        if let Some((from, p)) = dropped {
            let to = drop_target(&rows, p, headings.len());
            if to != from {
                self.nav.asks.push(Ask::MoveSection {
                    id: id.clone(),
                    from,
                    to,
                });
            }
        } else if let Some(i) = picked {
            self.outline_jump(&ctx, &id, &headings, i);
        }
    }

    /// Show heading `i`: its anchor in Read view, its line in Write view.
    fn outline_jump(&mut self, ctx: &egui::Context, id: &str, headings: &[Heading], i: usize) {
        if self.mode == Mode::Write && self.current.as_deref() == Some(id) {
            let h = &headings[i];
            self.jump_to(ctx, id, h.line.start..h.line.start);
            return;
        }
        // Read view: the reader's own anchors, matched by position.
        let text = self.buffers.get(id).map(|b| b.text.clone()).or_else(|| {
            self.snapshot
                .as_ref()
                .and_then(|s| s.note(id).ok())
                .map(|n| n.text.to_string())
        });
        let anchors = text
            .map(|t| {
                super::super::reader::heading_anchors(&super::super::reader::read_blocks(&t))
                    .unwrap_or_default()
            })
            .unwrap_or_default();
        match anchors.get(i) {
            Some(a) if anchors.len() == headings.len() => {
                self.workbench
                    .pending
                    .push(super::super::workbench_view::Pending::Jump(
                        id.to_owned(),
                        a.anchor.clone(),
                    ))
            }
            _ => {
                let h = &headings[i];
                self.nav.asks.push(Ask::Jump {
                    id: id.to_owned(),
                    range: h.line.start..h.line.start,
                    new_tab: false,
                });
            }
        }
    }

    /// Move heading `from`'s section before heading `to`: one undoable edit.
    pub(in crate::desktop) fn move_section(
        &mut self,
        ctx: &egui::Context,
        id: &str,
        from: usize,
        to: usize,
    ) {
        let Some(text) = self.buffers.get(id).map(|b| b.text.clone()) else {
            return;
        };
        let headings = sections::headings(&text);
        let Some((next, start)) = sections::move_section(&text, &headings, from, to) else {
            return;
        };
        let caret = next[..start].chars().count();
        if self.apply_edit(
            ctx,
            id,
            super::super::format::Edit {
                text: next,
                selection: (caret, caret),
            },
        ) {
            self.nav.outline.cache = None;
            if let Some(h) = headings.get(from) {
                self.notice = Some(format!(
                    "Moved the section {}. ⌘Z in Write view puts it back.",
                    h.title
                ));
            }
        }
    }
}

/// The heading a drop at `p` goes before (`count`: after the last row).
fn drop_target(rows: &[(usize, egui::Rect)], p: egui::Pos2, count: usize) -> usize {
    rows.iter()
        .find(|(_, r)| p.y < r.center().y)
        .map_or(count, |(i, _)| *i)
}
