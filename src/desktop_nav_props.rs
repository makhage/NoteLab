//! Panes slice: properties across the notebook. The all-properties pane
//! lists every property name with how many notes use it (sortable,
//! filterable); choosing one searches `[name]`; its menu renames or deletes
//! it in every note (one guarded multi-note write, each note checked against
//! the revision it was planned from, with one report) and sets its type.
//! Types live in `.note-lab/types.json` (guarded and versioned) and give the
//! properties card its widgets: a checkbox, a date picker, a number field,
//! list chips; names and values are suggested while typing.
use super::*;
use crate::panes::TagSort;
use crate::property_ops::{self as ops, PropertyCount, PropertyLine, PropertyType, SavedTypes};
use std::collections::{HashMap, HashSet};

/// Notes listed under an opened property at most.
const NOTES_LISTED: usize = 30;
/// Suggestions shown at most.
const SUGGESTIONS: usize = 6;

enum Dialog {
    Rename {
        name: String,
        to: String,
        focus: bool,
    },
    Delete {
        name: String,
    },
}

#[derive(Default)]
pub(in crate::desktop) struct PropsState {
    per_note: HashMap<String, (String, Arc<Vec<PropertyLine>>)>,
    index: Option<(String, Arc<Vec<PropertyCount>>)>,
    /// The notebook's types: (root, notebook epoch, as read).
    types: Option<(PathBuf, u64, Result<SavedTypes, String>)>,
    filter: String,
    sort: TagSort,
    open: HashSet<String>,
    dialog: Option<Dialog>,
}

/// What the properties card needs to choose widgets and suggest.
#[derive(Clone, Default)]
pub(in crate::desktop) struct CardHelper {
    index: Arc<Vec<PropertyCount>>,
    types: crate::property_ops::PropertyTypes,
}
impl CardHelper {
    /// A property's type: chosen for the notebook, else as its values look.
    pub(in crate::desktop) fn kind(&self, name: &str, value: &str) -> PropertyType {
        if let Some(t) = self.types.get(name.trim()) {
            return t;
        }
        if let Some(p) = self.index.iter().find(|p| p.name == name.trim()) {
            return p.inferred;
        }
        let list = value.contains(',');
        let values: Vec<String> = value
            .split(',')
            .map(|v| v.trim().to_owned())
            .filter(|v| !v.is_empty())
            .collect();
        ops::infer(name, &values, list)
    }

    /// Suggestions under the property name field.
    pub(in crate::desktop) fn name_suggestions(
        &self,
        ui: &mut egui::Ui,
        field: &egui::Response,
        name: &mut String,
        taken: &[String],
    ) {
        let typed = name.trim().to_lowercase();
        let found: Vec<String> = self
            .index
            .iter()
            .filter(|p| {
                p.name.to_lowercase().starts_with(&typed)
                    && p.name != name.trim()
                    && !taken.contains(&p.name)
            })
            .take(SUGGESTIONS)
            .map(|p| p.name.clone())
            .collect();
        if let Some(choice) = suggestions(ui, field, &found) {
            *name = choice;
        }
    }

    /// The value widget for a property of its type.
    pub(in crate::desktop) fn value(
        &self,
        ui: &mut egui::Ui,
        row: usize,
        name: &str,
        value: &mut String,
    ) {
        let kind = self.kind(name, value);
        let label = format!("Value of {}", name.trim());
        match kind {
            PropertyType::Checkbox => {
                let mut on = value.trim() == "true";
                let r = ui.checkbox(&mut on, "");
                r.widget_info(|| {
                    egui::WidgetInfo::selected(egui::WidgetType::Checkbox, true, on, &label)
                });
                if r.changed() {
                    *value = on.to_string();
                }
            }
            PropertyType::Number => {
                let mut n: f64 = value.trim().parse().unwrap_or(0.0);
                let r = ui.add(egui::DragValue::new(&mut n).speed(0.1).max_decimals(6));
                r.widget_info(|| {
                    egui::WidgetInfo::labeled(egui::WidgetType::DragValue, true, &label)
                });
                if r.changed() || value.trim().is_empty() && r.has_focus() {
                    *value = if n.fract() == 0.0 && n.abs() < 1e15 {
                        format!("{}", n as i64)
                    } else {
                        format!("{n}")
                    };
                }
            }
            PropertyType::Date | PropertyType::DateTime => {
                let width = if kind == PropertyType::Date {
                    104.0
                } else {
                    150.0
                };
                let field = ui.add(
                    chrome::text_field(
                        value,
                        if kind == PropertyType::Date {
                            "YYYY-MM-DD"
                        } else {
                            "YYYY-MM-DD HH:MM"
                        },
                    )
                    .desired_width(width)
                    .id_salt(("property_value", row)),
                );
                field.widget_info(|| {
                    egui::WidgetInfo::labeled(egui::WidgetType::TextEdit, true, &label)
                });
                date_picker(ui, row, name.trim(), value, kind == PropertyType::DateTime);
            }
            PropertyType::List | PropertyType::Tags | PropertyType::Aliases => {
                chips(ui, row, name.trim(), value, kind);
            }
            PropertyType::Text => {
                let field = ui.add(
                    chrome::text_field(value, "value")
                        .desired_width((ui.available_width() - 40.0).max(80.0))
                        .id_salt(("property_value", row)),
                );
                field.widget_info(|| {
                    egui::WidgetInfo::labeled(egui::WidgetType::TextEdit, true, &label)
                });
                let typed = value.trim().to_lowercase();
                let found: Vec<String> = self
                    .index
                    .iter()
                    .find(|p| p.name == name.trim())
                    .map(|p| {
                        p.values
                            .iter()
                            .map(|(v, _)| v)
                            .filter(|v| v.to_lowercase().starts_with(&typed) && **v != value.trim())
                            .take(SUGGESTIONS)
                            .cloned()
                            .collect()
                    })
                    .unwrap_or_default();
                if let Some(choice) = suggestions(ui, &field, &found) {
                    *value = choice;
                }
            }
        }
    }
}

/// A short list under a field while it has the keyboard (or the pointer is
/// on the list); returns the suggestion chosen.
fn suggestions(ui: &mut egui::Ui, field: &egui::Response, found: &[String]) -> Option<String> {
    let id = field.id.with("suggestions");
    let shown: Option<egui::Rect> = ui.ctx().data(|d| d.get_temp(id));
    let pointer_on = shown
        .zip(ui.ctx().pointer_hover_pos())
        .is_some_and(|(r, p)| r.contains(p));
    if found.is_empty() || !(field.has_focus() || pointer_on) {
        ui.ctx().data_mut(|d| d.remove::<egui::Rect>(id));
        return None;
    }
    let mut chosen = None;
    let area = egui::Area::new(id)
        .order(egui::Order::Foreground)
        .fixed_pos(field.rect.left_bottom() + Vec2::new(0.0, 2.0))
        .show(ui.ctx(), |ui| {
            egui::Frame::popup(ui.style()).show(ui, |ui| {
                ui.set_min_width(field.rect.width().max(120.0));
                for s in found {
                    let r = ui.add(egui::Button::new(RichText::new(s).size(13.0)).frame(false));
                    let name = format!("Suggestion {s}");
                    r.widget_info(|| {
                        egui::WidgetInfo::labeled(egui::WidgetType::Button, true, &name)
                    });
                    if r.clicked() {
                        chosen = Some(s.clone());
                    }
                }
            });
        });
    ui.ctx().data_mut(|d| d.insert_temp(id, area.response.rect));
    if chosen.is_some() {
        ui.ctx().data_mut(|d| d.remove::<egui::Rect>(id));
    }
    chosen
}

fn days_in(year: i32, month: u32) -> u32 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if (year % 4 == 0 && year % 100 != 0) || year % 400 == 0 => 29,
        2 => 28,
        _ => 30,
    }
}

/// A calendar under a date field: a month of days to choose from.
fn date_picker(ui: &mut egui::Ui, row: usize, name: &str, value: &mut String, time: bool) {
    let ctx = ui.ctx().clone();
    let key = egui::Id::new(("property_date_picker", row));
    // (year, month) shown, while open.
    let mut open: Option<(i32, u32)> = ctx.data(|d| d.get_temp(key));
    let button = ui.add(chrome::Action::new("Pick").small().tooltip("Choose a date"));
    let label = format!("Choose date for {name}");
    button.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, &label));
    let (date_part, time_part) = match value.trim().split_once(['T', ' ']) {
        Some((d, t)) => (d.to_owned(), t.to_owned()),
        None => (value.trim().to_owned(), String::new()),
    };
    let current = crate::dates::Date::parse(&date_part).unwrap_or_else(|| crate::dates::now().0);
    if button.clicked() {
        open = match open {
            Some(_) => None,
            None => Some((current.year, current.month)),
        };
    }
    let Some((mut year, mut month)) = open else {
        ctx.data_mut(|d| d.remove::<(i32, u32)>(key));
        return;
    };
    let mut chosen = None;
    let mut close = false;
    egui::Area::new(key.with("area"))
        .order(egui::Order::Foreground)
        .fixed_pos(button.rect.left_bottom() + Vec2::new(-120.0, 4.0))
        .show(&ctx, |ui| {
            egui::Frame::popup(ui.style()).show(ui, |ui| {
                let title = format!("Date picker for {name}");
                let heading = ui.label(
                    RichText::new(format!("{year}-{month:02}"))
                        .size(13.5)
                        .strong(),
                );
                heading.widget_info(|| {
                    egui::WidgetInfo::labeled(egui::WidgetType::Label, true, &title)
                });
                ui.horizontal(|ui| {
                    if ui
                        .small_button("‹")
                        .on_hover_text("Previous month")
                        .clicked()
                    {
                        if month == 1 {
                            month = 12;
                            year -= 1;
                        } else {
                            month -= 1;
                        }
                    }
                    if ui.small_button("›").on_hover_text("Next month").clicked() {
                        if month == 12 {
                            month = 1;
                            year += 1;
                        } else {
                            month += 1;
                        }
                    }
                    if ui.small_button("Today").clicked() {
                        chosen = Some(crate::dates::now().0);
                    }
                    if ui.small_button("Close").clicked() {
                        close = true;
                    }
                });
                let first = crate::dates::Date {
                    year,
                    month,
                    day: 1,
                };
                let lead = crate::date_format::weekday(first);
                egui::Grid::new(key.with("grid"))
                    .spacing(Vec2::new(2.0, 2.0))
                    .show(ui, |ui| {
                        for d in ["Mo", "Tu", "We", "Th", "Fr", "Sa", "Su"] {
                            ui.label(RichText::new(d).size(11.0).color(muted()));
                        }
                        ui.end_row();
                        for _ in 0..lead {
                            ui.label("");
                        }
                        for day in 1..=days_in(year, month) {
                            let date = crate::dates::Date { year, month, day };
                            let picked = date == current;
                            let r = ui.add(
                                egui::Button::new(RichText::new(day.to_string()).size(12.0))
                                    .selected(picked)
                                    .min_size(Vec2::new(24.0, 20.0)),
                            );
                            let name = date.to_string();
                            r.widget_info(|| {
                                egui::WidgetInfo::labeled(egui::WidgetType::Button, true, &name)
                            });
                            if r.clicked() {
                                chosen = Some(date);
                            }
                            if (lead + day as usize) % 7 == 0 {
                                ui.end_row();
                            }
                        }
                    });
            });
        });
    if let Some(date) = chosen {
        *value = if time {
            let t = if time_part.is_empty() {
                "09:00".to_owned()
            } else {
                time_part
            };
            format!("{date} {t}")
        } else {
            date.to_string()
        };
        close = true;
    }
    if close {
        ctx.data_mut(|d| d.remove::<(i32, u32)>(key));
    } else {
        ctx.data_mut(|d| d.insert_temp(key, (year, month)));
    }
}

/// List values as chips (each removable) and a field to add one.
fn chips(ui: &mut egui::Ui, row: usize, name: &str, value: &mut String, kind: PropertyType) {
    let mut items: Vec<String> = value
        .split(',')
        .map(|v| v.trim().to_owned())
        .filter(|v| !v.is_empty())
        .collect();
    let mut remove = None;
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = Vec2::new(4.0, 4.0);
        for (i, item) in items.iter().enumerate() {
            let shown = if kind == PropertyType::Tags {
                format!("#{} ×", item.trim_start_matches('#'))
            } else {
                format!("{item} ×")
            };
            let r = ui.add(egui::Button::new(RichText::new(shown).size(12.5)).corner_radius(10));
            let label = format!("Remove {item} from {name}");
            r.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, &label));
            if r.clicked() {
                remove = Some(i);
            }
        }
        let key = egui::Id::new(("property_chip_new", row));
        let mut typed: String = ui.ctx().data(|d| d.get_temp(key)).unwrap_or_default();
        let field = ui.add(
            egui::TextEdit::singleline(&mut typed)
                .hint_text("Add…")
                .desired_width(80.0)
                .id_salt(("property_value", row)),
        );
        let label = format!("Add to {name}");
        field.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::TextEdit, true, &label));
        let commit = (field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)))
            || typed.ends_with(',');
        if commit {
            let item = typed.trim().trim_end_matches(',').trim().to_owned();
            if !item.is_empty() && !items.contains(&item) {
                items.push(item);
            }
            typed.clear();
            if field.lost_focus() {
                field.request_focus();
            }
        }
        ui.ctx().data_mut(|d| d.insert_temp(key, typed));
    });
    if let Some(i) = remove {
        items.remove(i);
    }
    *value = items.join(", ");
}

impl NoteLabApp {
    /// Every property in the notebook, recomputing only changed notes.
    fn property_index(&mut self) -> Arc<Vec<PropertyCount>> {
        let Some(s) = self.snapshot.clone() else {
            return Arc::default();
        };
        if let Some((rev, index)) = &self.nav.props.index {
            if *rev == s.graph_revision {
                return index.clone();
            }
        }
        let state = &mut self.nav.props;
        let mut per_note = HashMap::with_capacity(s.notes.len());
        let mut lines = Vec::with_capacity(s.notes.len());
        for n in &s.notes {
            let found = match state.per_note.get(&n.id) {
                Some((rev, found)) if *rev == n.revision => found.clone(),
                _ => Arc::new(ops::property_lines(&n.text)),
            };
            lines.push(found.clone());
            per_note.insert(n.id.clone(), (n.revision.clone(), found));
        }
        let index = Arc::new(ops::index(lines.iter().map(|l| l.as_slice())));
        state.per_note = per_note;
        state.index = Some((s.graph_revision.clone(), index.clone()));
        index
    }

    /// What the properties card uses: the index and the notebook's types.
    pub(in crate::desktop) fn card_helper(&mut self, ctx: &egui::Context) -> CardHelper {
        self.load_types(ctx);
        CardHelper {
            index: self.property_index(),
            types: self
                .saved_types()
                .map(|t| t.types.clone())
                .unwrap_or_default(),
        }
    }

    fn saved_types(&self) -> Option<&SavedTypes> {
        match &self.nav.props.types {
            Some((_, _, Ok(t))) => Some(t),
            _ => None,
        }
    }

    /// Read the notebook's types once per notebook.
    pub(in crate::desktop) fn load_types(&mut self, _ctx: &egui::Context) {
        let Some(v) = &self.vault else {
            return;
        };
        let root = v.root().to_path_buf();
        if self
            .nav
            .props
            .types
            .as_ref()
            .is_some_and(|(r, e, _)| *r == root && *e == self.notebook_epoch)
        {
            return;
        }
        let read = v.property_types().map_err(|e| e.to_string());
        self.nav.props.types = Some((root, self.notebook_epoch, read));
    }

    /// Set `name`'s type in the notebook's types file.
    pub(in crate::desktop) fn set_property_type(
        &mut self,
        ctx: &egui::Context,
        name: &str,
        kind: PropertyType,
    ) {
        self.load_types(ctx);
        if self.busy.is_some() {
            self.notice = Some("Wait for the current operation to finish.".into());
            return;
        }
        let saved = match &self.nav.props.types {
            Some((_, _, Ok(t))) => t.clone(),
            Some((_, _, Err(e))) => {
                self.notice = Some(format!("Property types could not be read: {e}"));
                return;
            }
            None => return,
        };
        let Some(v) = self.vault.clone() else {
            return;
        };
        let mut next = saved.types.clone();
        next.set(name, kind);
        let expected = saved.revision.clone();
        self.job(ctx, "Saving property types", move || {
            AppEvent::Panes(Done::Types(
                v.save_property_types(expected.as_deref(), &next),
            ))
        });
    }

    pub(in crate::desktop) fn types_saved(
        &mut self,
        _ctx: &egui::Context,
        result: crate::Result<SavedTypes>,
    ) {
        match result {
            Ok(saved) => {
                if let Some((_, _, t)) = &mut self.nav.props.types {
                    *t = Ok(saved);
                }
                self.notice = Some("Property type saved.".into());
            }
            Err(e) => {
                // Read again next time, in case another window changed them.
                self.nav.props.types = None;
                self.notice = Some(format!("Property types were not changed: {e}"));
            }
        }
    }

    /// The all-properties pane.
    pub(in crate::desktop) fn properties_pane(&mut self, ui: &mut egui::Ui, host: Host) {
        let ctx = ui.ctx().clone();
        let Some(s) = self.snapshot.clone() else {
            return;
        };
        self.load_types(&ctx);
        let index = self.property_index();
        let types = self
            .saved_types()
            .map(|t| t.types.clone())
            .unwrap_or_default();
        if matches!(host, Host::Tab(_)) {
            ui.label(RichText::new("All properties").size(18.0).color(ink()));
        }
        chrome::note(ui, &plural(index.len(), "property", "properties"));
        let mut filter = self.nav.props.filter.clone();
        let mut sort = self.nav.props.sort;
        ui.horizontal(|ui| {
            let field = ui.add(
                egui::TextEdit::singleline(&mut filter)
                    .hint_text("Filter…")
                    .desired_width((ui.available_width() - 50.0).max(60.0)),
            );
            let value = filter.clone();
            field.widget_info(|| {
                let mut info = egui::WidgetInfo::labeled(
                    egui::WidgetType::TextEdit,
                    true,
                    "Filter properties",
                );
                info.current_text_value = Some(value.clone());
                info
            });
            ui.menu_button("Sort", |ui| {
                for t in TagSort::ALL {
                    let label = match t {
                        TagSort::NameAsc => "Name (A to Z)",
                        TagSort::NameDesc => "Name (Z to A)",
                        TagSort::CountDesc => "Most notes first",
                        TagSort::CountAsc => "Fewest notes first",
                    };
                    if ui.radio(sort == t, label).clicked() {
                        sort = t;
                        ui.close_menu();
                    }
                }
            })
            .response
            .widget_info(|| {
                egui::WidgetInfo::labeled(egui::WidgetType::Button, true, "Sort properties")
            });
        });
        self.nav.props.filter = filter.clone();
        self.nav.props.sort = sort;
        let f = filter.trim().to_lowercase();
        let mut order: Vec<usize> = (0..index.len())
            .filter(|&i| f.is_empty() || index[i].name.to_lowercase().contains(&f))
            .collect();
        order.sort_by(|&a, &b| {
            let (a, b) = (&index[a], &index[b]);
            let name = || a.name.to_lowercase().cmp(&b.name.to_lowercase());
            match sort {
                TagSort::NameAsc => name(),
                TagSort::NameDesc => name().reverse(),
                TagSort::CountDesc => b.notes.len().cmp(&a.notes.len()).then_with(name),
                TagSort::CountAsc => a.notes.len().cmp(&b.notes.len()).then_with(name),
            }
        });
        let settings = self.notebook_settings.settings.panes.clone();
        let mut search = None;
        let mut toggle = None;
        let mut dialog = None;
        let mut set_type = None;
        let mut asks = Vec::new();
        let open = self.nav.props.open.clone();
        egui::ScrollArea::vertical()
            .id_salt(("nav_properties", host))
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                if order.is_empty() {
                    chrome::note(
                        ui,
                        "No properties yet. Add some under a note's Properties in Read view.",
                    );
                }
                for &i in order.iter().take(500) {
                    let p = &index[i];
                    let kind = types.get(&p.name).unwrap_or(p.inferred);
                    let is_open = open.contains(&p.name);
                    ui.push_id(("property_row", &p.name), |ui| {
                        ui.horizontal(|ui| {
                            let arrow = ui.add(
                                egui::Button::new(
                                    RichText::new(if is_open { "▾" } else { "▸" })
                                        .size(11.0)
                                        .color(muted()),
                                )
                                .frame(false),
                            );
                            let notes_name = format!("Notes with {}", p.name);
                            arrow.widget_info(|| {
                                egui::WidgetInfo::labeled(
                                    egui::WidgetType::Button,
                                    true,
                                    &notes_name,
                                )
                            });
                            if arrow.clicked() {
                                toggle = Some(p.name.clone());
                            }
                            let row = ui.add(
                                egui::Button::new(RichText::new(&p.name).size(13.5).color(ink()))
                                    .frame(false),
                            );
                            let name = format!("Property {}", p.name);
                            row.widget_info(|| {
                                egui::WidgetInfo::labeled(egui::WidgetType::Button, true, &name)
                            });
                            if row.clicked() {
                                search = Some(format!("[{}]", p.name));
                            }
                            row.context_menu(|ui| {
                                if ui.button("Search notes with it").clicked() {
                                    search = Some(format!("[{}]", p.name));
                                    ui.close_menu();
                                }
                                if ui.button("Rename everywhere…").clicked() {
                                    dialog = Some(Dialog::Rename {
                                        name: p.name.clone(),
                                        to: p.name.clone(),
                                        focus: true,
                                    });
                                    ui.close_menu();
                                }
                                if ui.button("Delete everywhere…").clicked() {
                                    dialog = Some(Dialog::Delete {
                                        name: p.name.clone(),
                                    });
                                    ui.close_menu();
                                }
                                ui.separator();
                                ui.menu_button("Property type", |ui| {
                                    for t in PropertyType::ALL {
                                        if ui.radio(kind == t, t.label()).clicked() {
                                            set_type = Some((p.name.clone(), t));
                                            ui.close_menu();
                                        }
                                    }
                                });
                            });
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    ui.label(
                                        RichText::new(p.notes.len().to_string())
                                            .size(11.5)
                                            .color(muted()),
                                    );
                                    ui.label(RichText::new(kind.label()).size(11.0).color(muted()));
                                },
                            );
                        });
                        if is_open {
                            for &n in p.notes.iter().take(NOTES_LISTED) {
                                let Some(note) = s.notes.get(n) else { continue };
                                ui.horizontal(|ui| {
                                    ui.add_space(18.0);
                                    let r = ui.add(
                                        egui::Button::new(
                                            RichText::new(&note.title).size(13.0).color(blue()),
                                        )
                                        .frame(false),
                                    );
                                    hover::source(&r, &note.id, "properties", &settings);
                                    if r.clicked() {
                                        asks.push(Ask::Open {
                                            id: note.id.clone(),
                                            new_tab: ui.input(|i| i.modifiers.command),
                                        });
                                    }
                                });
                            }
                            if p.notes.len() > NOTES_LISTED {
                                chrome::note(ui, &format!("{} more", p.notes.len() - NOTES_LISTED));
                            }
                        }
                    });
                }
            });
        if let Some(name) = toggle {
            if !self.nav.props.open.remove(&name) {
                self.nav.props.open.insert(name);
            }
        }
        if let Some(q) = search {
            asks.push(Ask::Search(q));
        }
        if let Some(d) = dialog {
            self.nav.props.dialog = Some(d);
        }
        if let Some((name, kind)) = set_type {
            self.set_property_type(&ctx, &name, kind);
        }
        self.nav.asks.extend(asks);
    }

    /// The rename and delete dialogs.
    pub(in crate::desktop) fn property_dialogs(&mut self, ctx: &egui::Context) {
        let Some(dialog) = self.nav.props.dialog.take() else {
            return;
        };
        let index = self.property_index();
        let mut open = true;
        let mut go = false;
        let mut cancel = false;
        let mut dialog = dialog;
        let title = match &dialog {
            Dialog::Rename { .. } => "Rename property",
            Dialog::Delete { .. } => "Delete property",
        };
        chrome::dialog(
            ctx,
            "nav_property_dialog",
            title,
            420.0,
            chrome::Place::Centre,
            Some(&mut open),
            |ui| match &mut dialog {
                Dialog::Rename { name, to, focus } => {
                    let count = index
                        .iter()
                        .find(|p| p.name == *name)
                        .map_or(0, |p| p.notes.len());
                    chrome::note(
                        ui,
                        &format!("Renames {name} in {}.", plural(count, "note", "notes")),
                    );
                    ui.add_space(6.0);
                    let field =
                        ui.add(chrome::text_field(to, "New name").id_salt("nav_property_new_name"));
                    field.widget_info(|| {
                        egui::WidgetInfo::labeled(
                            egui::WidgetType::TextEdit,
                            true,
                            "New property name",
                        )
                    });
                    if std::mem::take(focus) {
                        field.request_focus();
                    }
                    let valid = ops::valid_name(to) && to.trim() != name;
                    if !ops::valid_name(to) && !to.trim().is_empty() {
                        ui.label(
                            RichText::new(
                                "Names cannot hold : # [ ] { } , or start with a symbol.",
                            )
                            .size(12.0)
                            .color(red()),
                        );
                    }
                    if field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) && valid
                    {
                        go = true;
                    }
                    chrome::footer(ui, |ui| {
                        go |= ui
                            .add_enabled(
                                valid && self.busy.is_none(),
                                chrome::Action::new("Rename").role(chrome::Role::Primary),
                            )
                            .clicked();
                        cancel = ui.add(chrome::Action::new("Cancel")).clicked();
                    });
                }
                Dialog::Delete { name } => {
                    let count = index
                        .iter()
                        .find(|p| p.name == *name)
                        .map_or(0, |p| p.notes.len());
                    ui.label(
                        RichText::new(format!(
                            "Delete {name} from {}?",
                            plural(count, "note", "notes")
                        ))
                        .size(14.0),
                    );
                    chrome::note(ui, "Each note's other properties and text stay as they are. Saved copies of each note are kept in its history.");
                    chrome::footer(ui, |ui| {
                        go = ui
                            .add_enabled(
                                self.busy.is_none(),
                                chrome::Action::new("Delete").role(chrome::Role::Primary),
                            )
                            .clicked();
                        cancel = ui.add(chrome::Action::new("Cancel")).clicked();
                    });
                }
            },
        );
        if go {
            match dialog {
                Dialog::Rename { name, to, .. } => {
                    self.change_property(ctx, &name, Some(to.trim().to_owned()))
                }
                Dialog::Delete { name } => self.change_property(ctx, &name, None),
            }
        } else if open && !cancel {
            self.nav.props.dialog = Some(dialog);
        }
    }

    /// Rename (`to`) or delete property `name` in every note: one guarded
    /// write under the vault lock, each note revision-checked.
    pub(in crate::desktop) fn change_property(
        &mut self,
        ctx: &egui::Context,
        name: &str,
        to: Option<String>,
    ) {
        let (Some(s), Some(v)) = (self.snapshot.clone(), self.vault.clone()) else {
            return;
        };
        if self.busy.is_some() {
            self.notice = Some("Wait for the current operation to finish.".into());
            return;
        }
        let plan = match &to {
            Some(to) => ops::rename_plan(&s, name, to),
            None => ops::delete_plan(&s, name),
        };
        let mut skipped = plan.skipped;
        let mut rewrites = Vec::new();
        for r in plan.rewrites {
            if self
                .buffers
                .get(&r.source_id)
                .is_some_and(EditBuffer::dirty)
            {
                skipped.push((r.path, "it has unsaved writing open".into()));
            } else {
                rewrites.push(r);
            }
        }
        if rewrites.is_empty() {
            self.notice = Some(match skipped.first() {
                Some((path, why)) => {
                    format!("Nothing was changed: {path} was left as it is because {why}.")
                }
                None => format!("No note has a {name} property."),
            });
            return;
        }
        let what = match &to {
            Some(to) => format!("Renamed {name} to {to}"),
            None => format!("Deleted {name}"),
        };
        let rename = to.map(|t| (name.to_owned(), t));
        self.job(ctx, "Changing a property", move || {
            AppEvent::Panes(Done::Properties {
                result: v.apply_rewrites(rewrites),
                what,
                skipped,
                rename,
            })
        });
    }

    pub(in crate::desktop) fn properties_done(
        &mut self,
        ctx: &egui::Context,
        result: crate::Result<crate::storage::RewriteReport>,
        what: String,
        skipped: Vec<(String, String)>,
        rename: Option<(String, String)>,
    ) {
        match result {
            Ok(report) => {
                let done = report.notes_updated.len();
                self.apply_snapshot(report.snapshot);
                let mut notice = format!("{what} in {}.", plural(done, "note", "notes"));
                for (path, why) in report.failed.iter().take(3) {
                    notice.push_str(&format!(" {path} was not changed: {why}."));
                }
                if report.failed.len() > 3 {
                    notice.push_str(&format!(
                        " {} more were not changed.",
                        report.failed.len() - 3
                    ));
                }
                for (path, why) in skipped.iter().take(3) {
                    notice.push_str(&format!(" {path} was left as it is: {why}."));
                }
                self.notice = Some(notice);
                // The type follows a renamed property.
                if let (Some((from, to)), Some(t)) = (rename, self.saved_types().cloned()) {
                    if t.types.types.contains_key(&from) {
                        if let Some(v) = self.vault.clone() {
                            let mut next = t.types.clone();
                            next.renamed(&from, &to);
                            let expected = t.revision.clone();
                            self.job(ctx, "Saving property types", move || {
                                AppEvent::Panes(Done::Types(
                                    v.save_property_types(expected.as_deref(), &next),
                                ))
                            });
                        }
                    }
                }
            }
            Err(e) => self.notice = Some(format!("{what} could not be done: {e}")),
        }
    }
}
