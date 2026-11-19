//! Compact, shared shell controls: buttons with a clear role, segmented
//! choices, the search field and a few drawn icons. Every control has a real
//! accessible name and the keyboard focus ring.
use super::theme::{
    accent_down, accent_fill, accent_hover, backdrop, border_hover, focus, hover, rule_strong,
    segment_hover, surface, surface_hover, track, CONTROL,
};
use super::{blue, egui, ink, muted, nav, selected, Color32, Vec2};
use egui::{FontId, Rect, Sense, Stroke};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Role {
    /// The one main action of a region (ink-blue).
    Primary,
    /// A bordered white control.
    Secondary,
    /// No frame until hovered: secondary actions that should stay quiet.
    Quiet,
}

/// Small drawn icons, so they never depend on font glyph coverage.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Icon {
    Plus,
    Search,
    Close,
    /// Two chevrons pointing together: collapse.
    Collapse,
}

pub(super) fn paint_icon(painter: &egui::Painter, icon: Icon, center: egui::Pos2, color: Color32) {
    let stroke = Stroke::new(1.5, color);
    match icon {
        Icon::Plus => {
            painter.line_segment(
                [center - Vec2::new(4.5, 0.0), center + Vec2::new(4.5, 0.0)],
                stroke,
            );
            painter.line_segment(
                [center - Vec2::new(0.0, 4.5), center + Vec2::new(0.0, 4.5)],
                stroke,
            );
        }
        Icon::Search => {
            let c = center - Vec2::new(1.0, 1.0);
            painter.circle_stroke(c, 4.2, stroke);
            painter.line_segment([c + Vec2::new(3.1, 3.1), c + Vec2::new(6.2, 6.2)], stroke);
        }
        Icon::Collapse => {
            // Flat chevrons with a clear gap, so it never reads as a cross.
            for (y, dy) in [(-2.4, -3.0), (2.4, 3.0)] {
                let tip = center + Vec2::new(0.0, y);
                painter.line(
                    vec![tip + Vec2::new(-4.2, dy), tip, tip + Vec2::new(4.2, dy)],
                    stroke,
                );
            }
        }
        Icon::Close => {
            for d in [Vec2::new(4.0, 4.0), Vec2::new(4.0, -4.0)] {
                painter.line_segment([center - d, center + d], stroke);
            }
        }
    }
}

fn focus_ring(painter: &egui::Painter, rect: Rect, radius: u8) {
    painter.rect_stroke(
        rect.expand(2.0),
        radius + 2,
        Stroke::new(1.5, focus()),
        egui::StrokeKind::Outside,
    );
}

/// A text button with a visual role. `toggle` marks a pressed/unpressed state
/// (for example Pin/Pinned) for assistive technology and drawing.
pub(super) struct Action<'a> {
    text: &'a str,
    role: Role,
    toggle: Option<bool>,
    icon: Option<Icon>,
    small: bool,
    tooltip: Option<&'a str>,
}
impl<'a> Action<'a> {
    pub(super) fn new(text: &'a str) -> Self {
        Self {
            text,
            role: Role::Secondary,
            toggle: None,
            icon: None,
            small: false,
            tooltip: None,
        }
    }
    pub(super) fn role(mut self, role: Role) -> Self {
        self.role = role;
        self
    }
    pub(super) fn toggle(mut self, on: bool) -> Self {
        self.toggle = Some(on);
        self
    }
    pub(super) fn icon(mut self, icon: Icon) -> Self {
        self.icon = Some(icon);
        self
    }
    pub(super) fn small(mut self) -> Self {
        self.small = true;
        self
    }
    pub(super) fn tooltip(mut self, text: &'a str) -> Self {
        self.tooltip = Some(text);
        self
    }
}
impl egui::Widget for Action<'_> {
    fn ui(self, ui: &mut egui::Ui) -> egui::Response {
        let font = FontId::proportional(if self.small { 12.5 } else { 13.5 });
        let galley =
            ui.fonts(|f| f.layout_no_wrap(self.text.to_owned(), font, Color32::PLACEHOLDER));
        let pad = if self.small { 8.0 } else { 10.0 };
        let icon_width = if self.icon.is_some() { 16.0 } else { 0.0 };
        let size = Vec2::new(
            galley.size().x + 2.0 * pad + icon_width,
            if self.small { 22.0 } else { CONTROL },
        );
        let (rect, mut response) = ui.allocate_exact_size(size, Sense::click());
        let enabled = ui.is_enabled();
        let text = self.text;
        match self.toggle {
            Some(on) => response.widget_info(|| {
                egui::WidgetInfo::selected(egui::WidgetType::Button, enabled, on, text)
            }),
            None => response
                .widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, enabled, text)),
        }
        if ui.is_rect_visible(rect) {
            let hovered = enabled && response.hovered();
            let down = enabled && response.is_pointer_button_down_on();
            let on = self.toggle == Some(true);
            let (fill, stroke, color) = match (self.role, enabled) {
                (Role::Primary, true) => (
                    if down {
                        accent_down()
                    } else if hovered {
                        accent_hover()
                    } else {
                        accent_fill()
                    },
                    Stroke::NONE,
                    Color32::WHITE,
                ),
                (Role::Primary, false) => (track(), Stroke::NONE, muted()),
                (Role::Secondary, _) => (
                    if down {
                        hover()
                    } else if hovered {
                        surface_hover()
                    } else {
                        surface()
                    },
                    Stroke::new(
                        1.0,
                        if hovered {
                            border_hover()
                        } else {
                            rule_strong()
                        },
                    ),
                    if enabled { ink() } else { muted() },
                ),
                (Role::Quiet, _) => (
                    if on {
                        selected()
                    } else if down || hovered {
                        hover()
                    } else {
                        Color32::TRANSPARENT
                    },
                    Stroke::NONE,
                    match (enabled, on) {
                        (false, _) => muted(),
                        (true, true) => blue(),
                        (true, false) => ink(),
                    },
                ),
            };
            let painter = ui.painter();
            painter.rect(rect, 6, fill, stroke, egui::StrokeKind::Inside);
            if response.has_focus() {
                focus_ring(painter, rect, 6);
            }
            let mut x = rect.left() + pad;
            if let Some(icon) = self.icon {
                paint_icon(painter, icon, egui::pos2(x + 6.0, rect.center().y), color);
                x += icon_width;
            }
            let y = rect.center().y - galley.size().y / 2.0;
            painter.galley(egui::pos2(x, y), galley, color);
        }
        if let Some(tip) = self.tooltip {
            response = response.on_hover_text(tip);
        }
        response
    }
}

/// One choice among a few, drawn as a recessed track with a raised selected
/// segment. Returns the newly chosen value when the choice changed.
pub(super) fn segmented<T: PartialEq + Copy>(
    ui: &mut egui::Ui,
    value: &mut T,
    options: &[(T, &str)],
) -> Option<T> {
    const PAD: f32 = 11.0;
    const INSET: f32 = 2.0;
    let font = FontId::proportional(13.0);
    let galleys: Vec<_> = options
        .iter()
        .map(|(_, t)| {
            ui.fonts(|f| f.layout_no_wrap((*t).to_owned(), font.clone(), Color32::PLACEHOLDER))
        })
        .collect();
    let widths: Vec<f32> = galleys.iter().map(|g| g.size().x + 2.0 * PAD).collect();
    let total = Vec2::new(widths.iter().sum::<f32>() + 2.0 * INSET, CONTROL);
    let (rect, _) = ui.allocate_exact_size(total, Sense::hover());
    let enabled = ui.is_enabled();
    ui.painter().rect_filled(rect, 7, track());
    let mut x = rect.left() + INSET;
    let mut changed = None;
    for (i, ((option, label), galley)) in options.iter().zip(galleys).enumerate() {
        let segment = Rect::from_min_size(
            egui::pos2(x, rect.top() + INSET),
            Vec2::new(widths[i], CONTROL - 2.0 * INSET),
        );
        x += widths[i];
        let response = ui.interact(
            segment,
            ui.make_persistent_id(("segment", *label)),
            Sense::click(),
        );
        let selected = *value == *option;
        response.widget_info(|| {
            egui::WidgetInfo::selected(egui::WidgetType::SelectableLabel, enabled, selected, *label)
        });
        if response.clicked() && !selected {
            *value = *option;
            changed = Some(*option);
        }
        let painter = ui.painter();
        if selected {
            painter.rect(
                segment,
                5,
                surface(),
                Stroke::new(1.0, rule_strong()),
                egui::StrokeKind::Inside,
            );
        } else if enabled && response.hovered() {
            painter.rect_filled(segment, 5, segment_hover());
        }
        if response.has_focus() {
            focus_ring(painter, segment, 5);
        }
        let color = if !enabled {
            muted()
        } else if selected || response.hovered() {
            ink()
        } else {
            muted()
        };
        painter.galley(segment.center() - galley.size() / 2.0, galley, color);
    }
    changed
}

/// The toolbar's search entry point: an input-shaped button that opens
/// search, with its shortcut shown as a key cap.
pub(super) fn search_field(ui: &mut egui::Ui, width: f32) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, 28.0), Sense::click());
    response.widget_info(|| {
        egui::WidgetInfo::labeled(
            egui::WidgetType::Button,
            ui.is_enabled(),
            "Search notes (⌘K)",
        )
    });
    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        let hovered = response.hovered();
        painter.rect(
            rect,
            7,
            surface(),
            Stroke::new(
                1.0,
                if hovered {
                    border_hover()
                } else {
                    rule_strong()
                },
            ),
            egui::StrokeKind::Inside,
        );
        if response.has_focus() {
            focus_ring(painter, rect, 7);
        }
        paint_icon(
            painter,
            Icon::Search,
            egui::pos2(rect.left() + 15.0, rect.center().y),
            muted(),
        );
        let label = ui.fonts(|f| {
            f.layout_no_wrap("Search notes".into(), FontId::proportional(13.0), muted())
        });
        let key = ui.fonts(|f| f.layout_no_wrap("⌘K".into(), FontId::proportional(11.5), muted()));
        let cap = Rect::from_min_size(
            egui::pos2(
                rect.right() - 8.0 - key.size().x - 10.0,
                rect.center().y - 9.0,
            ),
            Vec2::new(key.size().x + 10.0, 18.0),
        );
        if cap.left() > rect.left() + 30.0 + label.size().x {
            painter.rect_filled(cap, 4, nav());
            painter.galley(cap.center() - key.size() / 2.0, key, muted());
        }
        painter.galley(
            egui::pos2(rect.left() + 28.0, rect.center().y - label.size().y / 2.0),
            label,
            muted(),
        );
    }
    response.on_hover_text("Search note titles and text (⌘K)")
}

/// A small count shown beside a section label.
pub(super) fn badge(ui: &mut egui::Ui, count: usize) {
    let galley =
        ui.fonts(|f| f.layout_no_wrap(count.to_string(), FontId::proportional(11.0), muted()));
    let size = Vec2::new((galley.size().x + 10.0).max(18.0), 16.0);
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    ui.painter().rect_filled(rect, 8, track());
    ui.painter()
        .galley(rect.center() - galley.size() / 2.0, galley, muted());
}

// ---------------------------------------------------------------- dialogs

/// The dialog card: white, rounded, a hairline and a soft shadow, with
/// comfortable margins. Every window and modal uses it.
pub(super) fn dialog_frame(style: &egui::Style) -> egui::Frame {
    egui::Frame::window(style)
        .inner_margin(egui::Margin::same(20))
        .corner_radius(12)
}

/// Where a dialog sits: centred, or a fixed distance from the top (search).
#[derive(Clone, Copy)]
pub(super) enum Place {
    Centre,
    Top(f32),
}

/// A dialog without egui's title bar: our own header (title, optional
/// subtitle, close button when `open` is given), then `add`. The width
/// follows the window down to small sizes.
pub(super) fn dialog<R>(
    ctx: &egui::Context,
    id: &str,
    title: &str,
    width: f32,
    place: Place,
    open: Option<&mut bool>,
    add: impl FnOnce(&mut egui::Ui) -> R,
) -> Option<R> {
    let width = width.min(ctx.screen_rect().width() - 48.0).max(220.0) - 40.0;
    let (align, offset) = match place {
        Place::Centre => (egui::Align2::CENTER_CENTER, [0.0, 0.0]),
        Place::Top(y) => (egui::Align2::CENTER_TOP, [0.0, y]),
    };
    egui::Window::new(title)
        .id(egui::Id::new(id))
        .title_bar(false)
        .collapsible(false)
        .resizable(false)
        .frame(dialog_frame(&ctx.style()))
        .min_width(width)
        .max_width(width)
        .anchor(align, offset)
        .show(ctx, |ui| {
            ui.set_width(width);
            header(ui, title, open);
            add(ui)
        })
        .and_then(|r| r.inner)
}

/// A modal (dims the window behind it) with the same card and header.
pub(super) fn modal<R>(
    ctx: &egui::Context,
    id: &str,
    title: &str,
    width: f32,
    add: impl FnOnce(&mut egui::Ui) -> R,
) -> egui::ModalResponse<R> {
    let width = width.min(ctx.screen_rect().width() - 48.0).max(220.0) - 40.0;
    egui::Modal::new(egui::Id::new(id))
        .frame(dialog_frame(&ctx.style()))
        .backdrop_color(backdrop())
        .show(ctx, |ui| {
            ui.set_width(width);
            header(ui, title, None);
            add(ui)
        })
}

/// Dialog title, with a drawn close button when the dialog can be dismissed.
pub(super) fn header(ui: &mut egui::Ui, title: &str, open: Option<&mut bool>) {
    ui.horizontal(|ui| {
        ui.label(egui::RichText::new(title).size(17.0).color(ink()));
        if let Some(open) = open {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if icon_button(ui, Icon::Close, "Close").clicked() {
                    *open = false;
                }
            });
        }
    });
    ui.add_space(10.0);
}

/// A square, frameless icon control with an accessible name.
pub(super) fn icon_button(ui: &mut egui::Ui, icon: Icon, label: &str) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(24.0), Sense::click());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, label));
    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        if response.hovered() {
            painter.rect_filled(rect, 6, hover());
        }
        if response.has_focus() {
            focus_ring(painter, rect, 6);
        }
        paint_icon(painter, icon, rect.center(), muted());
    }
    response.on_hover_text(label)
}

/// Supporting text under a title or field.
pub(super) fn note(ui: &mut egui::Ui, text: &str) -> egui::Response {
    ui.label(egui::RichText::new(text).size(12.5).color(muted()))
}

/// A small field label; pass its id to `labelled_by` on the field.
pub(super) fn field_label(ui: &mut egui::Ui, text: &str) -> egui::Response {
    ui.label(egui::RichText::new(text).size(12.5).color(muted()))
}

/// A roomy single-line text field.
pub(super) fn text_field<'t>(text: &'t mut String, hint: &str) -> egui::TextEdit<'t> {
    egui::TextEdit::singleline(text)
        .hint_text(hint)
        .font(FontId::proportional(15.0))
        .margin(Vec2::new(10.0, 7.0))
        .desired_width(f32::INFINITY)
}

/// The dialog's actions, right-aligned. Add the main action first: it lands
/// on the far right.
pub(super) fn footer<R>(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    ui.add_space(18.0);
    ui.allocate_ui_with_layout(
        Vec2::new(ui.available_width(), CONTROL),
        egui::Layout::right_to_left(egui::Align::Center),
        add,
    )
    .inner
}

/// One choosable row in a dialog list: a title, a muted detail line, and
/// selection and hover states. Its accessible name is the title.
pub(super) fn list_row(
    ui: &mut egui::Ui,
    selected: bool,
    title: &str,
    detail: &str,
) -> egui::Response {
    let width = ui.available_width();
    let wrap = |text: &str, size: f32, width: f32| {
        let mut job = egui::text::LayoutJob::simple_singleline(
            text.to_owned(),
            FontId::proportional(size),
            Color32::PLACEHOLDER,
        );
        job.wrap.max_width = width;
        job.wrap.max_rows = 1;
        job.wrap.break_anywhere = true;
        ui.fonts(|f| f.layout_job(job))
    };
    let title_galley = wrap(title, 14.5, width - 24.0);
    let detail_galley = (!detail.is_empty()).then(|| wrap(detail, 12.0, width - 24.0));
    let height =
        14.0 + title_galley.size().y + detail_galley.as_ref().map_or(0.0, |g| g.size().y + 2.0);
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, height), Sense::click());
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::WidgetType::Button, ui.is_enabled(), selected, title)
    });
    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        if selected {
            painter.rect_filled(rect, 6, super::theme::selected());
        } else if response.hovered() {
            painter.rect_filled(rect, 6, hover());
        }
        if response.has_focus() {
            focus_ring(painter, rect, 6);
        }
        let mut y = rect.top() + 7.0;
        let h = title_galley.size().y;
        let ink = if ui.is_enabled() { ink() } else { muted() };
        painter.galley(egui::pos2(rect.left() + 12.0, y), title_galley, ink);
        y += h + 2.0;
        if let Some(g) = detail_galley {
            painter.galley(egui::pos2(rect.left() + 12.0, y), g, muted());
        }
    }
    response
}

/// Note Lab's mark, three linked notes, in a `size` square.
pub(super) fn mark(ui: &mut egui::Ui, size: f32) -> egui::Response {
    let (r, response) = ui.allocate_exact_size(Vec2::splat(size), Sense::hover());
    let k = size / 18.0;
    let p = [
        r.left_bottom() + Vec2::new(2.0, -3.0) * k,
        r.center_top() + Vec2::new(0.0, 3.0) * k,
        r.right_bottom() - Vec2::new(2.0, 3.0) * k,
    ];
    let stroke = Stroke::new(1.4 * k, blue());
    ui.painter().line_segment([p[0], p[1]], stroke);
    ui.painter().line_segment([p[1], p[2]], stroke);
    for p in p {
        ui.painter().circle_filled(p, 2.6 * k, blue());
    }
    response
}
