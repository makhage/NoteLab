//! The sidebar's Tags view: every tag in the notebook with its note count,
//! nested tags indented under their parents. A tag opens to list its notes.
//! Tags are re-read only for notes whose revision changed.
use super::*;
use crate::tags::TagCount;
use std::collections::{BTreeSet, HashMap};

/// At most this many notes are listed under one open tag.
const MAX_LISTED: usize = 500;

#[derive(Clone, Default)]
struct TagCache {
    graph_revision: String,
    per_note: HashMap<String, (String, Arc<Vec<String>>)>,
    index: Arc<Vec<TagCount>>,
}

fn showing_key() -> egui::Id {
    egui::Id::new("sidebar_shows_tags")
}
fn open_key() -> egui::Id {
    egui::Id::new("sidebar_open_tags")
}

/// What the sidebar lists.
pub(super) const NOTES: u8 = 0;
pub(super) const TAGS: u8 = 1;
pub(super) const BOOKMARKS: u8 = 2;

pub(super) fn view(ctx: &egui::Context) -> u8 {
    ctx.data(|d| d.get_temp(showing_key())).unwrap_or(NOTES)
}
pub(super) fn show_view(ctx: &egui::Context, view: u8) {
    ctx.data_mut(|d| d.insert_temp(showing_key(), view));
}
pub(super) fn showing(ctx: &egui::Context) -> bool {
    view(ctx) == TAGS
}
pub(super) fn show(ctx: &egui::Context, tags: bool) {
    show_view(ctx, if tags { TAGS } else { NOTES });
}

// Panes slice: the switch above the list is now the sidebar's strip of
// views (`desktop_nav_sidebars.rs`), which can hold other views too.

/// The notebook's tags, recomputing only notes that changed.
pub(super) fn tag_index(ctx: &egui::Context, s: &Snapshot) -> Arc<Vec<TagCount>> {
    let key = egui::Id::new("tag_cache");
    let mut cache: TagCache = ctx.data(|d| d.get_temp(key)).unwrap_or_default();
    if cache.graph_revision != s.graph_revision || cache.per_note.len() != s.notes.len() {
        let mut per_note = HashMap::with_capacity(s.notes.len());
        let mut tags = Vec::with_capacity(s.notes.len());
        for n in &s.notes {
            let found = match cache.per_note.get(&n.id) {
                Some((revision, found)) if *revision == n.revision => found.clone(),
                _ => Arc::new(crate::tags::note_tags(&n.text)),
            };
            tags.push(found.clone());
            per_note.insert(n.id.clone(), (n.revision.clone(), found));
        }
        cache = TagCache {
            graph_revision: s.graph_revision.clone(),
            per_note,
            index: Arc::new(crate::tags::aggregate(tags.iter().map(|t| t.as_slice()))),
        };
        ctx.data_mut(|d| d.insert_temp(key, cache.clone()));
    }
    cache.index
}

/// Panes slice: how the Tags view orders and nests tags.
#[derive(Clone, Copy, Default)]
struct TagOptions {
    sort: crate::panes::TagSort,
    flat: bool,
}
fn options_key() -> egui::Id {
    egui::Id::new("sidebar_tag_options")
}
fn options(ctx: &egui::Context) -> TagOptions {
    ctx.data(|d| d.get_temp(options_key())).unwrap_or_default()
}
/// The options as kept in the session.
pub(super) fn options_value(ctx: &egui::Context) -> serde_json::Value {
    let o = options(ctx);
    serde_json::json!({ "sort": o.sort.word(), "flat": o.flat })
}
pub(super) fn restore_options(ctx: &egui::Context, v: &serde_json::Value) {
    let o = TagOptions {
        sort: crate::panes::TagSort::from_word(
            v.get("sort").and_then(|s| s.as_str()).unwrap_or(""),
        ),
        flat: v.get("flat").and_then(|f| f.as_bool()).unwrap_or(false),
    };
    ctx.data_mut(|d| d.insert_temp(options_key(), o));
}

/// Draw the tag list; returns a note the reader chose.
pub(super) fn tag_pane(
    ui: &mut egui::Ui,
    s: &Snapshot,
    current: Option<&str>,
    dirty: impl Fn(&str) -> bool,
) -> Option<String> {
    let index = tag_index(ui.ctx(), s);
    if index.is_empty() {
        ui.add_space(8.0);
        chrome::note(
            ui,
            "No tags yet. Write #tag in a note, or list tags: in its front matter.",
        );
        return None;
    }
    let mut open: BTreeSet<String> = ui
        .ctx()
        .data(|d| d.get_temp(open_key()))
        .unwrap_or_default();
    // Panes slice: sort, flat or nested, expand or collapse every tag.
    let mut opts = options(ui.ctx());
    let mut opened = None;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        ui.menu_button("Sort", |ui| {
            for sort in crate::panes::TagSort::ALL {
                if ui.radio(opts.sort == sort, sort.label()).clicked() {
                    opts.sort = sort;
                    ui.close_menu();
                }
            }
        })
        .response
        .widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, "Sort tags"));
        let (text, name) = if opts.flat {
            ("Nested", "Show nested tags")
        } else {
            ("Flat", "Show tags as a flat list")
        };
        let toggle = ui.add(chrome::Action::new(text).role(chrome::Role::Quiet).small());
        toggle.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, name));
        if toggle.clicked() {
            opts.flat = !opts.flat;
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if chrome::icon_button(ui, chrome::Icon::Collapse, "Collapse all tags").clicked() {
                opened = Some(false);
            }
            if chrome::icon_button(ui, chrome::Icon::Plus, "Expand all tags").clicked() {
                opened = Some(true);
            }
        });
    });
    ui.ctx().data_mut(|d| d.insert_temp(options_key(), opts));
    match opened {
        Some(true) => open = index.iter().map(|t| t.tag.to_lowercase()).collect(),
        Some(false) => open.clear(),
        None => {}
    }
    let order = crate::panes::order_tags(&index, opts.sort, !opts.flat);
    let mut picked = None;
    let mut toggle = None;
    egui::ScrollArea::vertical()
        .id_salt("tag_list")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            // An open tag lists its nested tags first, then the notes tagged
            // with it exactly (each with its folder, since titles repeat).
            let mut notes_of = |ui: &mut egui::Ui, at: usize, depth: usize| {
                let t = &index[at];
                let key = t.tag.to_lowercase();
                for &i in t.direct.iter().take(MAX_LISTED) {
                    let Some(n) = s.notes.get(i) else { continue };
                    let active = current == Some(n.id.as_str());
                    let folder = n
                        .path
                        .rsplit_once('/')
                        .map(|(f, _)| f.rsplit('/').next().unwrap_or(f));
                    let row = ui
                        .push_id(("tagged", &key, &n.id), |ui| {
                            super::views::note_row(ui, n, active, dirty(&n.id), folder, depth + 1)
                        })
                        .inner;
                    super::file_ops::note_menu(&row, &n.id);
                    if row.clicked() {
                        picked = Some(n.id.clone());
                    }
                }
                if t.direct.len() > MAX_LISTED {
                    chrome::note(
                        ui,
                        &format!(
                            "{} more; search for #{} to see them all.",
                            t.direct.len() - MAX_LISTED,
                            t.tag
                        ),
                    );
                }
            };
            let mut pending: Vec<(usize, usize)> = Vec::new();
            let mut hidden_below: Option<usize> = None;
            for (at, depth) in order {
                let t = &index[at];
                let key = t.tag.to_lowercase();
                while let Some(&(open_at, open_depth)) = pending.last() {
                    if open_depth < depth {
                        break;
                    }
                    pending.pop();
                    notes_of(ui, open_at, open_depth);
                }
                if let Some(hidden) = hidden_below {
                    if depth > hidden {
                        continue;
                    }
                    hidden_below = None;
                }
                let is_open = open.contains(&key);
                let name = if opts.flat {
                    format!("#{}", t.tag)
                } else {
                    format!("#{}", t.tag.rsplit('/').next().unwrap_or(&t.tag))
                };
                let row = ui
                    .push_id(("tag", &key), |ui| {
                        super::views::group_row(
                            ui,
                            &name,
                            &format!("#{}", t.tag),
                            "tag",
                            depth,
                            is_open,
                            t.notes.len(),
                        )
                    })
                    .inner;
                // Search slice: ⌘-click or the row's menu searches the tag.
                let searched = super::search::tag_row_actions(&row, &t.tag);
                if row.clicked() && !searched {
                    toggle = Some(key.clone());
                }
                if is_open {
                    if opts.flat {
                        notes_of(ui, at, depth);
                    } else {
                        pending.push((at, depth));
                    }
                } else if !opts.flat {
                    hidden_below = Some(depth);
                }
            }
            while let Some((open_at, depth)) = pending.pop() {
                notes_of(ui, open_at, depth);
            }
        });
    if let Some(key) = toggle {
        if !open.remove(&key) {
            open.insert(key);
        }
    }
    ui.ctx().data_mut(|d| d.insert_temp(open_key(), open));
    picked
}
