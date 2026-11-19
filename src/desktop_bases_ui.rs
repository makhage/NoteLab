//! Drawing for bases (depth slice): the filter editor, the formula editor,
//! the Cards layout, group headers and column summaries.
use super::*;
use crate::bases::{Op, Rule, Summary};
use crate::desktop::images::{self, Found, ImageRef, Shown};
use chrome::{Action, Icon, Role};

/// Card size in the Cards layout.
const CARD_W: f32 = 220.0;
const COVER_H: f32 = 118.0;
const TITLE_H: f32 = 24.0;
const PROP_H: f32 = 19.0;
const GAP: f32 = 14.0;
const HEAD_H: f32 = 34.0;
/// Properties shown on a card, at most.
const CARD_PROPS: usize = 4;

const KINDS: [&str; 6] = [
    "Property",
    "Has tag",
    "In folder",
    "Links to",
    "File name contains",
    "Expression",
];
fn kind_of(r: &Rule) -> usize {
    match r {
        Rule::Property { .. } => 0,
        Rule::HasTag(_) => 1,
        Rule::InFolder(_) => 2,
        Rule::LinksTo(_) => 3,
        Rule::NameContains(_) => 4,
        Rule::Expr(_) => 5,
    }
}
fn rule_of_kind(kind: usize, first: &str, old: &Rule) -> Rule {
    let text = match old {
        Rule::Property { value, .. } => value.clone(),
        Rule::HasTag(t) | Rule::InFolder(t) | Rule::LinksTo(t) | Rule::NameContains(t) => t.clone(),
        Rule::Expr(_) => String::new(),
    };
    match kind {
        0 => Rule::Property {
            name: first.to_owned(),
            op: Op::Eq,
            value: text,
        },
        1 => Rule::HasTag(text),
        2 => Rule::InFolder(text),
        3 => Rule::LinksTo(text),
        4 => Rule::NameContains(text),
        _ => Rule::Expr(old.source()),
    }
}

/// A short single-line text, cut with an ellipsis to `width`.
fn one_line(
    painter: &egui::Painter,
    text: &str,
    size: f32,
    color: Color32,
    width: f32,
) -> Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::single_section(
        text.replace('\n', " "),
        egui::TextFormat::simple(egui::FontId::proportional(size), color),
    );
    job.wrap = egui::text::TextWrapping {
        max_width: width.max(1.0),
        max_rows: 1,
        break_anywhere: true,
        overflow_character: Some('…'),
    };
    painter.layout_job(job)
}

/// The filter editor: groups of conditions joined by all, any or none.
pub(in crate::desktop) fn filter_panel(ui: &mut egui::Ui, v: &mut TableView, choices: &[String]) {
    let first = choices.first().cloned().unwrap_or_else(|| "status".into());
    let mut focus = std::mem::take(&mut v.focus);
    if !matches!(v.rules, Filter::Group(..)) {
        let rule = std::mem::take(&mut v.rules);
        v.rules = Filter::Group(bases::Join::All, vec![rule]);
    }
    let Filter::Group(join, items) = &mut v.rules else {
        return;
    };
    let mut path = Vec::new();
    group_ui(ui, join, items, choices, &first, 0, &mut path, &mut focus);
    v.focus = focus;
}

#[allow(clippy::too_many_arguments)]
fn group_ui(
    ui: &mut egui::Ui,
    join: &mut bases::Join,
    items: &mut Vec<Filter>,
    choices: &[String],
    first: &str,
    depth: usize,
    path: &mut Vec<usize>,
    focus: &mut bool,
) {
    ui.horizontal(|ui| {
        if depth == 0 {
            ui.add_space(14.0);
        }
        ui.label(
            RichText::new(if depth == 0 {
                "Show notes matching"
            } else {
                "Matching"
            })
            .size(13.0)
            .color(muted()),
        );
        egui::ComboBox::from_id_salt(("filter_join", path.clone()))
            .selected_text(join.label())
            .width(70.0)
            .show_ui(ui, |ui| {
                for j in [bases::Join::All, bases::Join::Any, bases::Join::None] {
                    ui.selectable_value(join, j, j.label());
                }
            });
        ui.label(RichText::new("of these").size(13.0).color(muted()));
    });
    let mut remove = None;
    for (i, item) in items.iter_mut().enumerate() {
        path.push(i);
        ui.horizontal(|ui| {
            ui.add_space(14.0 + 18.0 * depth as f32);
            match item {
                Filter::Rule(rule) => rule_ui(ui, rule, choices, first, path, focus),
                Filter::Group(j, inner) => {
                    egui::Frame::NONE
                        .stroke(egui::Stroke::new(1.0, theme::rule()))
                        .corner_radius(6)
                        .inner_margin(egui::Margin::same(6))
                        .show(ui, |ui| {
                            ui.vertical(|ui| {
                                group_ui(ui, j, inner, choices, first, depth + 1, path, focus)
                            });
                        });
                }
            }
            let label = if matches!(item, Filter::Group(..)) {
                "Remove group"
            } else {
                "Remove condition"
            };
            if chrome::icon_button(ui, Icon::Close, label).clicked() {
                remove = Some(i);
            }
        });
        path.pop();
    }
    if let Some(i) = remove {
        items.remove(i);
    }
    ui.horizontal(|ui| {
        ui.add_space(14.0 + 18.0 * depth as f32);
        let full = items.len() >= bases::MAX_RULES;
        if ui
            .add_enabled(
                !full,
                Action::new(if depth == 0 {
                    "Add condition"
                } else {
                    "Add condition to group"
                })
                .role(Role::Quiet)
                .small(),
            )
            .clicked()
        {
            items.push(Filter::Rule(Rule::Property {
                name: first.to_owned(),
                op: Op::Eq,
                value: String::new(),
            }));
            *focus = true;
        }
        if depth < 2
            && ui
                .add_enabled(!full, Action::new("Add group").role(Role::Quiet).small())
                .clicked()
        {
            items.push(Filter::Group(
                bases::Join::Any,
                vec![Filter::Rule(Rule::Property {
                    name: first.to_owned(),
                    op: Op::Eq,
                    value: String::new(),
                })],
            ));
        }
    });
}

fn rule_ui(
    ui: &mut egui::Ui,
    rule: &mut Rule,
    choices: &[String],
    first: &str,
    path: &[usize],
    focus: &mut bool,
) {
    let mut kind = kind_of(rule);
    egui::ComboBox::from_id_salt(("filter_kind", path.to_vec()))
        .selected_text(KINDS[kind])
        .width(130.0)
        .show_ui(ui, |ui| {
            for (k, label) in KINDS.iter().enumerate() {
                ui.selectable_value(&mut kind, k, *label);
            }
        });
    if kind != kind_of(rule) {
        *rule = rule_of_kind(kind, first, rule);
    }
    let field = |ui: &mut egui::Ui, text: &mut String, hint: &str, width: f32, focus: &mut bool| {
        let r = ui.add(
            egui::TextEdit::singleline(text)
                .hint_text(hint)
                .desired_width(width)
                .id_salt(("filter_value", path.to_vec())),
        );
        if std::mem::take(focus) {
            r.request_focus();
        }
        r
    };
    match rule {
        Rule::Property { name, op, value } => {
            egui::ComboBox::from_id_salt(("filter_property", path.to_vec()))
                .selected_text(name.as_str())
                .width(130.0)
                .show_ui(ui, |ui| {
                    for c in choices.iter().take(200) {
                        ui.selectable_value(name, c.clone(), c);
                    }
                });
            egui::ComboBox::from_id_salt(("filter_op", path.to_vec()))
                .selected_text(op.label())
                .width(96.0)
                .show_ui(ui, |ui| {
                    for o in Op::ALL {
                        ui.selectable_value(op, o, o.label());
                    }
                });
            if op.takes_value() {
                field(ui, value, "value", 150.0, focus);
            }
        }
        Rule::HasTag(t) => {
            field(ui, t, "tag", 180.0, focus);
        }
        Rule::InFolder(t) => {
            field(ui, t, "folder", 180.0, focus);
        }
        Rule::LinksTo(t) => {
            field(ui, t, "note", 180.0, focus);
        }
        Rule::NameContains(t) => {
            field(ui, t, "text", 180.0, focus);
        }
        Rule::Expr(source) => {
            field(ui, source, "expression, e.g. pages > 300", 300.0, focus);
            if let Err(e) = expr::parse(source) {
                ui.label(RichText::new(e).size(12.0).color(red()));
            }
        }
    }
}

/// A formula name: letters, digits and `_` only.
fn clean_name(name: &str) -> String {
    let n: String = name
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || c == '_' {
                c
            } else {
                '_'
            }
        })
        .take(60)
        .collect();
    n
}

fn rename_column(v: &mut TableView, from: &str, to: &str) {
    let swap = |c: &mut String| {
        if c == from {
            *c = to.to_owned();
        }
    };
    v.columns.iter_mut().for_each(swap);
    if let Some((c, _)) = v.sort.as_mut() {
        swap(c);
    }
    if let Some((c, _)) = v.group.as_mut() {
        swap(c);
    }
    v.summaries.iter_mut().for_each(|(c, _)| swap(c));
    if let Some(c) = v.cover.as_mut() {
        swap(c);
    }
}

/// The formula editor: name = expression, with the first row's result or
/// the error. A new formula becomes a column.
pub(in crate::desktop) fn formula_panel(
    ui: &mut egui::Ui,
    v: &mut TableView,
    eval: &Eval,
    shown_columns: &[String],
) {
    let mut focus = std::mem::take(&mut v.focus);
    let mut remove = None;
    let count = v.formulas.len();
    for i in 0..count {
        ui.horizontal(|ui| {
            ui.add_space(14.0);
            let (old, mut source) = v.formulas[i].clone();
            let mut name = old.clone();
            let named = ui.add(
                egui::TextEdit::singleline(&mut name)
                    .hint_text("name")
                    .desired_width(120.0)
                    .id_salt(("formula_name", i)),
            );
            if named.changed() {
                let clean = clean_name(&name);
                let taken = v
                    .formulas
                    .iter()
                    .enumerate()
                    .any(|(j, (n, _))| j != i && *n == clean);
                if !clean.is_empty() && !taken {
                    rename_column(v, &format!("formula.{old}"), &format!("formula.{clean}"));
                    v.formulas[i].0 = clean;
                }
            }
            ui.label(RichText::new("=").size(14.0).color(muted()));
            let edit = ui.add(
                egui::TextEdit::singleline(&mut source)
                    .hint_text("expression, e.g. price * qty")
                    .desired_width(340.0)
                    .id_salt(("formula_source", i)),
            );
            if focus && i + 1 == count {
                edit.request_focus();
                focus = false;
            }
            if edit.changed() {
                v.formulas[i].1 = source.clone();
            }
            let column = format!("formula.{}", v.formulas[i].0);
            let status = if source.trim().is_empty() {
                None
            } else {
                match expr::parse(&source) {
                    Err(e) => Some((e, true)),
                    Ok(_) => match eval.computed_value(0, &column) {
                        Some(Ok(value)) => Some((format!("First row: {}", value.display()), false)),
                        Some(Err(e)) => Some((e.clone(), true)),
                        None => None,
                    },
                }
            };
            if let Some((text, bad)) = status {
                ui.label(
                    RichText::new(text)
                        .size(12.0)
                        .color(if bad { red() } else { muted() }),
                );
            }
            if chrome::icon_button(ui, Icon::Close, "Remove formula").clicked() {
                remove = Some(i);
            }
        });
    }
    if let Some(i) = remove {
        let (name, _) = v.formulas.remove(i);
        let column = format!("formula.{name}");
        v.columns.retain(|c| *c != column);
        v.summaries.retain(|(c, _)| *c != column);
        if v.sort.as_ref().is_some_and(|(c, _)| *c == column) {
            v.sort = None;
        }
        if v.group.as_ref().is_some_and(|(c, _)| *c == column) {
            v.group = None;
        }
    }
    ui.horizontal(|ui| {
        ui.add_space(14.0);
        let full = v.formulas.len() >= bases::MAX_FORMULAS;
        if ui
            .add_enabled(!full, Action::new("Add formula").role(Role::Quiet).small())
            .clicked()
        {
            let name = (1..)
                .map(|n| format!("formula{n}"))
                .find(|n| !v.formulas.iter().any(|(x, _)| x == n))
                .unwrap_or_default();
            if v.columns.is_empty() {
                v.columns = shown_columns.to_vec();
            }
            v.columns.push(format!("formula.{name}"));
            v.formulas.push((name, String::new()));
            focus = true;
        }
        chrome::note(
            ui,
            "Properties by name; + - * /, comparisons, and, or, not; if(c, a, b), len, lower, upper, round, today(), now(), days(a, b), link(…), file.name",
        );
    });
    v.focus = focus;
}

/// A group's header: its value and how many notes it holds. Clicking
/// folds it.
pub(in crate::desktop) fn group_header(
    ui: &mut egui::Ui,
    rect: egui::Rect,
    label: &str,
    count: usize,
    collapsed: bool,
) -> bool {
    let r = ui.interact(
        rect,
        ui.id().with(("base_group", label)),
        egui::Sense::click(),
    );
    let noun = if count == 1 { "note" } else { "notes" };
    r.widget_info(|| {
        egui::WidgetInfo::labeled(
            egui::WidgetType::Button,
            true,
            format!("Group {label}, {count} {noun}"),
        )
    });
    let painter = ui.painter_at(rect);
    if r.hovered() {
        painter.rect_filled(rect, 4.0, theme::hover());
    }
    painter.hline(
        rect.x_range(),
        rect.bottom() - 0.5,
        egui::Stroke::new(1.0, theme::rule()),
    );
    let arrow = if collapsed { "▸" } else { "▾" };
    let mut x = rect.left() + 8.0;
    let y = rect.center().y;
    let a = painter.text(
        egui::pos2(x, y),
        egui::Align2::LEFT_CENTER,
        arrow,
        egui::FontId::proportional(13.0),
        muted(),
    );
    x = a.right() + 8.0;
    let g = one_line(&painter, label, 14.0, ink(), rect.width() * 0.6);
    let w = g.size().x;
    painter.galley(egui::pos2(x, y - g.size().y / 2.0), g, ink());
    x += w + 10.0;
    painter.text(
        egui::pos2(x, y),
        egui::Align2::LEFT_CENTER,
        count.to_string(),
        egui::FontId::proportional(12.5),
        muted(),
    );
    r.clicked()
}

/// A column's summary at the foot of the table: pick one from its menu.
pub(in crate::desktop) fn summary_cell(
    ui: &mut egui::Ui,
    column: &str,
    v: &mut TableView,
    eval: &Eval,
) {
    let current = v
        .summaries
        .iter()
        .find(|(c, _)| c == column)
        .map(|(_, s)| *s);
    let text = match current {
        Some(s) => {
            let value = eval
                .summaries
                .iter()
                .find(|(c, _)| c == column)
                .map(|(_, t)| t.as_str())
                .unwrap_or("");
            format!("{} {value}", s.name())
        }
        None => "Summarise".to_owned(),
    };
    let menu = ui.menu_button(
        RichText::new(text)
            .size(12.0)
            .color(if current.is_some() { ink() } else { muted() }),
        |ui| {
            ui.set_min_width(140.0);
            if ui
                .selectable_label(current.is_none(), "No summary")
                .clicked()
            {
                v.summaries.retain(|(c, _)| c != column);
                ui.close_menu();
            }
            for s in Summary::ALL {
                let item = ui.selectable_label(current == Some(s), s.name());
                if item.clicked() {
                    match v.summaries.iter_mut().find(|(c, _)| c == column) {
                        Some(slot) => slot.1 = s,
                        None => v.summaries.push((column.to_owned(), s)),
                    }
                    ui.close_menu();
                }
            }
        },
    );
    menu.response.widget_info(|| {
        egui::WidgetInfo::labeled(
            egui::WidgetType::Button,
            true,
            format!("Summary of {column}"),
        )
    });
}

/// Draw a picture filling `rect` (cropped to fit). False when there is
/// none to draw yet.
fn cover_picture(
    ctx: &egui::Context,
    painter: &egui::Painter,
    target: &str,
    wiki: bool,
    note: Option<&str>,
    rect: egui::Rect,
) -> bool {
    let shared = images::library(ctx);
    let mut lib = images::lock(&shared);
    let Some(root) = lib.root().map(std::path::Path::to_path_buf) else {
        return false;
    };
    let image = ImageRef::new(target, wiki);
    if image.is_remote() || !image.is_picture() {
        return false;
    }
    let rel = match lib.resolve(ctx, &image, note) {
        Found::File(rel) => rel,
        _ => return false,
    };
    match lib.picture(ctx, &root.join(rel)) {
        Shown::Ready { texture, original } => {
            let (ow, oh) = (original[0].max(1) as f32, original[1].max(1) as f32);
            let (pa, ra) = (ow / oh, rect.width() / rect.height().max(1.0));
            let uv = if pa > ra {
                let span = ra / pa;
                egui::Rect::from_min_max(
                    egui::pos2((1.0 - span) / 2.0, 0.0),
                    egui::pos2((1.0 + span) / 2.0, 1.0),
                )
            } else {
                let span = pa / ra;
                egui::Rect::from_min_max(
                    egui::pos2(0.0, (1.0 - span) / 2.0),
                    egui::pos2(1.0, (1.0 + span) / 2.0),
                )
            };
            painter.image(texture, rect, uv, Color32::WHITE);
            true
        }
        Shown::Loading(_) => {
            ctx.request_repaint_after(std::time::Duration::from_millis(80));
            false
        }
        _ => false,
    }
}

/// A picture named by a property: `![[a.png]]`, `[[a.png]]` or a path.
fn picture_in_value(text: &str) -> Option<String> {
    let t = text.trim().trim_start_matches('!');
    let t = t
        .strip_prefix("[[")
        .and_then(|x| x.strip_suffix("]]"))
        .unwrap_or(t);
    let t = t.split('|').next().unwrap_or("").trim();
    (!t.is_empty()).then(|| t.to_owned())
}

enum CardLine {
    Head(usize),
    Cards(Vec<usize>),
}

/// The Cards layout: a grid of cards with a cover picture, the title and
/// chosen properties. Returns a note to open.
#[allow(clippy::too_many_arguments)]
pub(in crate::desktop) fn cards(
    ui: &mut egui::Ui,
    s: &Snapshot,
    rows: &[Row],
    eval: &Eval,
    v: &mut TableView,
    columns: &[String],
    label_of: &dyn Fn(&str) -> String,
) -> Option<String> {
    let ctx = ui.ctx().clone();
    let width = (ui.available_width() - 28.0).max(CARD_W);
    let per = (((width + GAP) / (CARD_W + GAP)).floor() as usize).max(1);
    let props: Vec<&String> = columns.iter().take(CARD_PROPS).collect();
    let card_h = COVER_H + 10.0 + TITLE_H + PROP_H * props.len() as f32 + 12.0;
    let mut lines: Vec<CardLine> = Vec::new();
    if eval.groups.is_empty() {
        let all: Vec<usize> = (0..eval.shown.len()).collect();
        lines.extend(all.chunks(per).map(|c| CardLine::Cards(c.to_vec())));
    } else {
        for (g, (label, members)) in eval.groups.iter().enumerate() {
            lines.push(CardLine::Head(g));
            if !v.collapsed.contains(label) {
                lines.extend(members.chunks(per).map(|c| CardLine::Cards(c.to_vec())));
            }
        }
    }
    let heights: Vec<f32> = lines
        .iter()
        .map(|l| match l {
            CardLine::Head(_) => HEAD_H + 6.0,
            CardLine::Cards(_) => card_h + GAP,
        })
        .collect();
    let mut tops = Vec::with_capacity(lines.len());
    let mut total = 0.0;
    for h in &heights {
        tops.push(total);
        total += h;
    }
    let mut open = None;
    let mut toggle: Option<String> = None;
    let view: &TableView = v;
    egui::ScrollArea::vertical()
        .id_salt("base_cards")
        .auto_shrink([false, false])
        .show_viewport(ui, |ui, viewport| {
            let origin = ui.cursor().min;
            ui.allocate_space(Vec2::new(ui.available_width(), total.max(1.0)));
            let first = tops.partition_point(|t| *t + 400.0 < viewport.min.y);
            for li in first..lines.len() {
                let top = tops[li];
                if top > viewport.max.y {
                    break;
                }
                let at = origin + Vec2::new(14.0, top);
                match &lines[li] {
                    CardLine::Head(g) => {
                        let (label, members) = &eval.groups[*g];
                        let rect = egui::Rect::from_min_size(at, Vec2::new(width, HEAD_H));
                        let folded = view.collapsed.contains(label);
                        if group_header(ui, rect, label, members.len(), folded) {
                            toggle = Some(label.clone());
                        }
                    }
                    CardLine::Cards(positions) => {
                        for (k, &pos) in positions.iter().enumerate() {
                            let rect = egui::Rect::from_min_size(
                                at + Vec2::new(k as f32 * (CARD_W + GAP), 0.0),
                                Vec2::new(CARD_W, card_h),
                            );
                            if card(&ctx, ui, rect, s, rows, eval, pos, view, &props, label_of) {
                                open = Some(s.notes[rows[eval.shown[pos]].index].id.clone());
                            }
                        }
                    }
                }
            }
            if eval.shown.is_empty() {
                ui.put(
                    egui::Rect::from_min_size(
                        origin + Vec2::new(14.0, 20.0),
                        Vec2::new(400.0, 20.0),
                    ),
                    egui::Label::new(
                        RichText::new("No notes match these filters.")
                            .size(12.5)
                            .color(muted()),
                    ),
                );
            }
        });
    if let Some(label) = toggle {
        if !v.collapsed.remove(&label) {
            v.collapsed.insert(label);
        }
    }
    open
}

#[allow(clippy::too_many_arguments)]
fn card(
    ctx: &egui::Context,
    ui: &mut egui::Ui,
    rect: egui::Rect,
    s: &Snapshot,
    rows: &[Row],
    eval: &Eval,
    pos: usize,
    v: &TableView,
    props: &[&String],
    label_of: &dyn Fn(&str) -> String,
) -> bool {
    let row = &rows[eval.shown[pos]];
    let note = &s.notes[row.index];
    let r = ui.interact(
        rect,
        ui.id().with(("base_card", &note.id)),
        egui::Sense::click(),
    );
    r.widget_info(|| {
        egui::WidgetInfo::labeled(
            egui::WidgetType::Button,
            true,
            format!("Card {}", note.title),
        )
    });
    let painter = ui.painter_at(rect.expand(2.0));
    painter.rect(
        rect,
        10.0,
        theme::surface(),
        egui::Stroke::new(
            if r.hovered() { 1.5 } else { 1.0 },
            if r.hovered() {
                blue()
            } else {
                theme::rule_strong()
            },
        ),
        egui::StrokeKind::Inside,
    );
    let cover = egui::Rect::from_min_size(rect.min, Vec2::new(rect.width(), COVER_H)).shrink(1.0);
    let cover_painter = painter.with_clip_rect(cover);
    let drawn = match &v.cover {
        Some(column) => {
            let text = eval.value(s, rows, pos, column).display();
            picture_in_value(&text).is_some_and(|t| {
                cover_picture(ctx, &cover_painter, &t, true, Some(&note.path), cover)
            })
        }
        None => row.picture.as_ref().is_some_and(|(t, wiki)| {
            cover_picture(ctx, &cover_painter, t, *wiki, Some(&note.path), cover)
        }),
    };
    if !drawn {
        cover_painter.rect_filled(cover, 9.0, theme::track());
        let initial: String = note
            .title
            .chars()
            .take(1)
            .collect::<String>()
            .to_uppercase();
        cover_painter.text(
            cover.center(),
            egui::Align2::CENTER_CENTER,
            initial,
            egui::FontId::proportional(34.0),
            theme::rule_strong(),
        );
    }
    let inner_w = rect.width() - 24.0;
    let mut y = cover.bottom() + 10.0;
    let title = one_line(&painter, &note.title, 15.0, ink(), inner_w);
    painter.galley(egui::pos2(rect.left() + 12.0, y), title, ink());
    y += TITLE_H;
    for column in props {
        let (text, bad) = match eval.computed_value(pos, column) {
            Some(Err(e)) => (format!("Error: {e}"), true),
            _ => (eval.value(s, rows, pos, column).display(), false),
        };
        let name = one_line(&painter, &label_of(column), 12.0, muted(), inner_w * 0.42);
        let name_w = name.size().x;
        painter.galley(egui::pos2(rect.left() + 12.0, y + 1.0), name, muted());
        let value = one_line(
            &painter,
            &text,
            12.5,
            if bad { red() } else { ink() },
            inner_w - name_w - 8.0,
        );
        painter.galley(
            egui::pos2(rect.left() + 12.0 + name_w + 8.0, y),
            value,
            ink(),
        );
        y += PROP_H;
    }
    r.on_hover_text(note.path.as_str()).clicked()
}
