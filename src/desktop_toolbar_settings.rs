//! Toolbar slice: Settings → Toolbar. Where the toolbar shows and how it
//! looks, and its buttons: shown or hidden, dragged into order, separators,
//! named groups (dropdowns), any palette command added by its title, and
//! Reset to defaults. Changes go into the notebook's settings like every
//! other page's.
use super::super::{chrome, egui, hover, ink, muted, theme, Color32, Vec2};
use super::icons::{self, Icon};
use super::{describe, What};
use crate::settings::Settings;
use crate::settings_toolbar::{Item, Toolbar};
use egui::{pos2, vec2, Rect, Sense, Stroke};

/// Typing and dragging on the page, kept between frames.
#[derive(Clone, Default)]
struct PageState {
    query: String,
    group: String,
    /// The top-level row being dragged.
    drag: Option<usize>,
}
fn state_id() -> egui::Id {
    egui::Id::new("toolbar_settings_page")
}

fn section(ui: &mut egui::Ui, title: &str) {
    ui.add_space(4.0);
    ui.label(egui::RichText::new(title).size(14.5).color(ink()));
    ui.add_space(2.0);
}

/// What a row asked for.
#[derive(Clone, Copy, Debug, PartialEq)]
enum RowAct {
    Toggle,
    Up,
    Down,
    Remove,
    /// Move this top-level button into the group at this index.
    Into(usize),
    /// Move this group member out, after its group.
    Out,
}

/// A small check box with an accessible name.
fn check(ui: &mut egui::Ui, on: bool, name: &str) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(18.0), Sense::click());
    response.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::Checkbox, true, on, name));
    let painter = ui.painter();
    let r = rect.shrink(1.5);
    if on {
        painter.rect_filled(r, 4, theme::accent_fill());
        painter.add(egui::Shape::line(
            vec![
                pos2(r.left() + 3.5, r.center().y),
                pos2(r.center().x - 1.0, r.bottom() - 4.0),
                pos2(r.right() - 3.0, r.top() + 4.0),
            ],
            Stroke::new(1.8, Color32::WHITE),
        ));
    } else {
        painter.rect_stroke(
            r,
            4,
            Stroke::new(1.0, theme::rule_strong()),
            egui::StrokeKind::Inside,
        );
    }
    if response.hovered() {
        painter.rect_stroke(
            rect,
            5,
            Stroke::new(1.0, theme::border_hover()),
            egui::StrokeKind::Inside,
        );
    }
    response
}

/// A square drawn-icon control.
fn icon_control(ui: &mut egui::Ui, icon: Icon, name: &str, sense: Sense) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(22.0), sense);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, name));
    if response.hovered() {
        ui.painter().rect_filled(rect, 5, hover());
    }
    icons::paint(
        ui.painter(),
        icon,
        Rect::from_center_size(rect.center(), Vec2::splat(13.0)),
        muted(),
    );
    response.on_hover_text(name)
}

/// An up or down chevron control.
fn arrow(ui: &mut egui::Ui, up: bool, name: &str, enabled: bool) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(22.0), Sense::click());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, enabled, name));
    if enabled && response.hovered() {
        ui.painter().rect_filled(rect, 5, hover());
    }
    let c = rect.center();
    let d = if up { 1.0 } else { -1.0 };
    let color = if enabled {
        muted()
    } else {
        muted().gamma_multiply(0.4)
    };
    ui.painter().add(egui::Shape::line(
        vec![
            c + vec2(-4.5, 2.5 * d),
            c + vec2(0.0, -2.5 * d),
            c + vec2(4.5, 2.5 * d),
        ],
        Stroke::new(1.5, color),
    ));
    response
}

/// One row of the button list. Returns its rect, its drag handle and what
/// it asked for.
#[allow(clippy::too_many_arguments)]
fn row(
    ui: &mut egui::Ui,
    item: &Item,
    depth: usize,
    first: bool,
    last: bool,
    groups: &[(usize, String)],
    dragging: bool,
) -> (Rect, Option<egui::Response>, Option<RowAct>) {
    let mut act = None;
    let mut handle = None;
    let (name, icon, known) = if item.is_separator() {
        ("Separator".to_owned(), None, true)
    } else if item.is_group() {
        (format!("Group: {}", item.title), Some(Icon::More), true)
    } else if item.is_button() {
        let (what, title) = describe(&item.command, &item.title);
        let known = !matches!(&what, What::Palette(id) if id.is_empty());
        let icon = match &what {
            What::Palette(_) => Icon::Command,
            other => super::icon_for_page(other),
        };
        (title, Some(icon), known)
    } else {
        ("Kept from a newer Note Lab".to_owned(), None, false)
    };
    let response = ui.horizontal(|ui| {
        ui.set_min_height(28.0);
        ui.spacing_mut().item_spacing.x = 4.0;
        ui.add_space(depth as f32 * 26.0);
        if depth == 0 {
            handle = Some(icon_control(
                ui,
                Icon::Grip,
                &format!("Drag {name}"),
                Sense::drag(),
            ));
            if let Some(h) = &handle {
                if h.hovered() || dragging {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
                }
            }
        } else {
            ui.add_space(22.0);
        }
        if item.is_button() || item.is_group() || item.is_separator() {
            if check(ui, item.enabled, &format!("Show {name}")).clicked() {
                act = Some(RowAct::Toggle);
            }
        }
        match icon {
            Some(icon) => {
                let (r, _) = ui.allocate_exact_size(Vec2::splat(20.0), Sense::hover());
                icons::paint(
                    ui.painter(),
                    icon,
                    Rect::from_center_size(r.center(), Vec2::splat(15.0)),
                    if item.enabled { ink() } else { muted() },
                );
            }
            None if item.is_separator() => {
                let (r, _) = ui.allocate_exact_size(vec2(20.0, 20.0), Sense::hover());
                ui.painter().vline(
                    r.center().x,
                    r.y_range().shrink(3.0),
                    Stroke::new(1.0, theme::rule_strong()),
                );
            }
            None => {
                ui.add_space(20.0);
            }
        }
        let color = if item.enabled && known {
            ink()
        } else {
            muted()
        };
        ui.label(egui::RichText::new(&name).size(13.5).color(color));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            if ui
                .add(
                    chrome::Action::new("Remove")
                        .role(chrome::Role::Quiet)
                        .small(),
                )
                .on_hover_text(format!("Remove {name} from the toolbar"))
                .clicked()
            {
                act = Some(RowAct::Remove);
            }
            if arrow(ui, false, &format!("Move {name} down"), !last).clicked() && !last {
                act = Some(RowAct::Down);
            }
            if arrow(ui, true, &format!("Move {name} up"), !first).clicked() && !first {
                act = Some(RowAct::Up);
            }
            if depth > 0 {
                if ui
                    .add(
                        chrome::Action::new("Out of group")
                            .role(chrome::Role::Quiet)
                            .small(),
                    )
                    .clicked()
                {
                    act = Some(RowAct::Out);
                }
            } else if item.is_button() && !groups.is_empty() {
                ui.menu_button("Into group", |ui| {
                    for (k, g) in groups {
                        if ui.button(g).clicked() {
                            act = Some(RowAct::Into(*k));
                            ui.close_menu();
                        }
                    }
                });
            }
        });
    });
    (response.response.rect, handle, act)
}

/// Every word of `query` is in `title` (any case).
fn matches(title: &str, query: &str) -> bool {
    let t = title.to_lowercase();
    let words: Vec<String> = query
        .to_lowercase()
        .split_whitespace()
        .map(str::to_owned)
        .collect();
    !words.is_empty() && words.iter().all(|w| t.contains(w.as_str()))
}

/// Whether `items` (or a group in them) hold a button for `id`.
fn holds(items: &[Item], id: &str) -> bool {
    items
        .iter()
        .any(|i| i.command == id || i.items.iter().any(|c| c.command == id))
}

/// Move the top-level item at `from` to before the row now at `to`.
pub(super) fn move_item(items: &mut Vec<Item>, from: usize, to: usize) -> bool {
    if from >= items.len() || to > items.len() || to == from || to == from + 1 {
        return false;
    }
    let item = items.remove(from);
    let to = if to > from { to - 1 } else { to };
    items.insert(to, item);
    true
}

/// Settings → Toolbar.
pub(in crate::desktop) fn toolbar_page(
    ui: &mut egui::Ui,
    next: &mut Settings,
    listing: Option<&super::super::hotkeys::Listing>,
) {
    let ctx = ui.ctx().clone();
    let mut page: PageState = ctx.data(|d| d.get_temp(state_id())).unwrap_or_default();
    let t = &mut next.toolbar;
    let mut touched = false;

    section(ui, "Toolbar position");
    let mut position = t.position();
    if let Some(p) = chrome::segmented(
        ui,
        &mut position,
        &[
            ("top", "Top"),
            ("following", "Following"),
            ("floating", "Floating"),
            ("off", "Off"),
        ],
    ) {
        t.position = p.into();
        touched = true;
    }
    chrome::note(
        ui,
        "Top sits under the document bar; Following appears above selected text; Floating stays where you drag it.",
    );
    if position == "following" {
        let mut caret = t.follow_caret;
        if ui
            .checkbox(&mut caret, "Show beside the caret too")
            .changed()
        {
            t.follow_caret = caret;
            touched = true;
        }
    }
    ui.add_space(8.0);
    // How it looks: one compact row each.
    egui::Grid::new("toolbar_look")
        .num_columns(2)
        .spacing(vec2(14.0, 6.0))
        .show(ui, |ui| {
            let label = |ui: &mut egui::Ui, text: &str| {
                ui.label(egui::RichText::new(text).size(13.5).color(ink()));
            };
            label(ui, "Icon size");
            let mut size = t.icon_size();
            if let Some(v) = chrome::segmented(
                ui,
                &mut size,
                &[("small", "Small"), ("medium", "Medium"), ("large", "Large")],
            ) {
                t.icon_size = v.into();
                touched = true;
            }
            ui.end_row();
            label(ui, "Show labels");
            let mut labels = t.labels;
            if ui.checkbox(&mut labels, "Names beside the icons").changed() {
                t.labels = labels;
                touched = true;
            }
            ui.end_row();
            label(ui, "Toolbar rows");
            let mut rows = t.rows();
            if let Some(v) = chrome::segmented(
                ui,
                &mut rows,
                &[
                    ("wrap", "Wrap onto more rows"),
                    ("overflow", "One row, more under »"),
                ],
            ) {
                t.rows = v.into();
                touched = true;
            }
            ui.end_row();
            label(ui, "Toolbar background");
            let mut background = t.background();
            if let Some(v) = chrome::segmented(
                ui,
                &mut background,
                &[
                    ("none", "None"),
                    ("subtle", "Subtle"),
                    ("accent", "Accent tint"),
                ],
            ) {
                t.background = v.into();
                touched = true;
            }
            ui.end_row();
        });

    // ------------------------------------------------------------ buttons
    ui.add_space(12.0);
    section(ui, "Toolbar buttons");
    chrome::note(
        ui,
        "Drag a row by its handle, or use the arrows, to change the order. Unchecked buttons stay listed but are hidden.",
    );
    ui.add_space(4.0);
    let mut items = t.items().into_owned();
    ui.horizontal(|ui| {
        if ui
            .add(chrome::Action::new("Add separator").small())
            .clicked()
            && items.len() < crate::settings_toolbar::MAX_ITEMS
        {
            items.push(Item::separator());
            t.items = Some(items.clone());
            touched = true;
        }
        ui.add_space(8.0);
        let field = ui.add(
            egui::TextEdit::singleline(&mut page.group)
                .hint_text("Group name")
                .desired_width(150.0),
        );
        field.widget_info(|| {
            egui::WidgetInfo::labeled(egui::WidgetType::TextEdit, true, "New group name")
        });
        let name = page.group.trim().to_owned();
        if ui
            .add_enabled(!name.is_empty(), chrome::Action::new("New group").small())
            .clicked()
            && items.len() < crate::settings_toolbar::MAX_ITEMS
        {
            items.push(Item::group(&name, Vec::new()));
            t.items = Some(items.clone());
            page.group.clear();
            touched = true;
        }
    });

    ui.add_space(6.0);
    let groups: Vec<(usize, String)> = items
        .iter()
        .enumerate()
        .filter(|(_, i)| i.is_group())
        .map(|(k, i)| (k, i.title.clone()))
        .collect();
    let mut acts: Vec<((usize, Option<usize>), RowAct)> = Vec::new();
    let mut rects: Vec<(usize, Rect)> = Vec::new();
    let mut started = None;
    let count = items.len();
    for (k, item) in items.iter().enumerate() {
        let (rect, handle, act) = ui
            .push_id(("toolbar_row", k), |ui| {
                row(
                    ui,
                    item,
                    0,
                    k == 0,
                    k + 1 == count,
                    &groups,
                    page.drag == Some(k),
                )
            })
            .inner;
        rects.push((k, rect));
        if let Some(h) = handle {
            if h.drag_started() {
                started = Some(k);
            }
        }
        if let Some(a) = act {
            acts.push(((k, None), a));
        }
        if item.is_group() {
            let n = item.items.len();
            for (c, child) in item.items.iter().enumerate() {
                let (_, _, act) = ui
                    .push_id(("toolbar_row", k, c), |ui| {
                        row(ui, child, 1, c == 0, c + 1 == n, &[], false)
                    })
                    .inner;
                if let Some(a) = act {
                    acts.push(((k, Some(c)), a));
                }
            }
            if n == 0 {
                ui.horizontal(|ui| {
                    ui.add_space(52.0);
                    chrome::note(ui, "Empty: move buttons in with Into group.");
                });
            }
        }
    }
    if let Some(k) = started {
        page.drag = Some(k);
    }
    // Dragging: a line where the row will go; letting go moves it.
    if let Some(from) = page.drag {
        let pointer = ctx.input(|i| i.pointer.interact_pos().or(i.pointer.hover_pos()));
        let to = pointer.map(|p| rects.iter().filter(|(_, r)| r.center().y < p.y).count());
        if let (Some(to), Some(first)) = (to, rects.first()) {
            let y = rects.get(to).map_or_else(
                || rects.last().map_or(first.1.bottom(), |r| r.1.bottom()),
                |r| r.1.top(),
            );
            ui.painter()
                .hline(first.1.x_range(), y, Stroke::new(2.0, theme::blue()));
        }
        if !ctx.input(|i| i.pointer.any_down()) {
            if let Some(to) = to {
                if move_item(&mut items, from, to) {
                    touched = true;
                    t.items = Some(items.clone());
                }
            }
            page.drag = None;
        }
    }
    // Row actions (one per frame: indexes after it have moved).
    if let Some(((k, child), act)) = acts.into_iter().next() {
        let done = match (child, act) {
            (None, RowAct::Toggle) => {
                items[k].enabled = !items[k].enabled;
                true
            }
            (Some(c), RowAct::Toggle) => {
                items[k].items[c].enabled = !items[k].items[c].enabled;
                true
            }
            (None, RowAct::Up) => move_item(&mut items, k, k - 1),
            (None, RowAct::Down) => move_item(&mut items, k, k + 2),
            (Some(c), RowAct::Up) if c > 0 => {
                items[k].items.swap(c, c - 1);
                true
            }
            (Some(c), RowAct::Down) if c + 1 < items[k].items.len() => {
                items[k].items.swap(c, c + 1);
                true
            }
            (None, RowAct::Remove) => {
                items.remove(k);
                true
            }
            (Some(c), RowAct::Remove) => {
                items[k].items.remove(c);
                true
            }
            (None, RowAct::Into(g)) if g < items.len() && g != k => {
                let item = items.remove(k);
                let g = if g > k { g - 1 } else { g };
                if items[g].items.len() < crate::settings_toolbar::MAX_GROUP {
                    items[g].items.push(item);
                } else {
                    items.insert(k, item);
                }
                true
            }
            (Some(c), RowAct::Out) => {
                let item = items[k].items.remove(c);
                items.insert(k + 1, item);
                true
            }
            _ => false,
        };
        if done {
            touched = true;
            t.items = Some(items.clone());
        }
    }
    // ------------------------------------------------------------ commands
    ui.add_space(12.0);
    section(ui, "Add command…");
    chrome::note(
        ui,
        "Any command from the palette can be a button. Find it by its name.",
    );
    let field = ui
        .add(chrome::text_field(&mut page.query, "Find a command").id_salt("toolbar_add_command"));
    field.widget_info(|| {
        egui::WidgetInfo::labeled(egui::WidgetType::TextEdit, true, "Find a command to add")
    });
    if let Some(listing) = listing {
        let mut shown = 0;
        for (entry, id) in listing.entries.iter().zip(&listing.ids) {
            if shown >= 8 || !matches(&entry.title, &page.query) || holds(&items, id) {
                continue;
            }
            shown += 1;
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new(&entry.title).size(13.5).color(ink()));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let add = ui.add(chrome::Action::new("Add").small());
                    add.widget_info(|| {
                        egui::WidgetInfo::labeled(
                            egui::WidgetType::Button,
                            true,
                            format!("Add {}", entry.title),
                        )
                    });
                    if add.clicked() && items.len() < crate::settings_toolbar::MAX_ITEMS {
                        items.push(Item::command(id, &entry.title));
                        t.items = Some(items.clone());
                        touched = true;
                    }
                });
            });
        }
        if shown == 0 && !page.query.trim().is_empty() {
            chrome::note(ui, "No command matches that is not already a button.");
        }
    }

    ui.add_space(14.0);
    if ui
        .add(chrome::Action::new("Reset toolbar"))
        .on_hover_text("The built-in buttons, position and look")
        .clicked()
    {
        let keep = (t.extra.clone(), t.version);
        *t = Toolbar {
            extra: keep.0,
            version: keep.1,
            ..Toolbar::default()
        };
        touched = true;
    }
    if touched {
        t.touch();
    }
    ctx.data_mut(|d| d.insert_temp(state_id(), page));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn moving_items_keeps_every_item_once() {
        let names =
            |items: &[Item]| -> Vec<String> { items.iter().map(|i| i.command.clone()).collect() };
        let mut items: Vec<Item> = ["a", "b", "c", "d"]
            .iter()
            .map(|c| Item::button(c))
            .collect();
        assert!(move_item(&mut items, 0, 3));
        assert_eq!(names(&items), ["b", "c", "a", "d"]);
        assert!(move_item(&mut items, 3, 0));
        assert_eq!(names(&items), ["d", "b", "c", "a"]);
        assert!(move_item(&mut items, 1, 4));
        assert_eq!(names(&items), ["d", "c", "a", "b"]);
        // Dropping a row where it already is changes nothing.
        assert!(!move_item(&mut items, 1, 1) && !move_item(&mut items, 1, 2));
        assert!(!move_item(&mut items, 9, 0) && !move_item(&mut items, 0, 9));
        assert!(matches("Show line numbers", "LINE num"));
        assert!(!matches("Show line numbers", ""));
        assert!(holds(&[Item::group("g", vec![Item::button("x")])], "x"));
    }
}
