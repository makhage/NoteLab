//! The older tab helpers (session slice). Tabs now live in panes and can
//! hold any view (`desktop_workbench.rs`); these helpers keep their meaning
//! for callers: `load` lists the focused pane's note tabs, `set` replaces
//! them (restoring a workspace), `request_open` opens a note in a new tab on
//! this frame (a menu, a middle click in the file tree, Command-click on a
//! pinned note), `request_new` opens a new tab whose
//! next note fills it. ⌘T opens the new-tab page, ⌘W closes the active tab,
//! Control-Tab and Control-Shift-Tab move between tabs.
use super::workbench_view::{change, model};
use super::*;
use crate::workbench::{NoteMode, View};

/// The focused pane's note tabs.
#[derive(Clone, Default, Debug, PartialEq, Eq)]
pub(super) struct Tabs {
    pub ids: Vec<String>,
    pub active: usize,
    /// Kept for callers: a new tab waits for its note (always false here;
    /// `request_new` opens the tab at once).
    pub pending_new: bool,
}

/// The focused pane's tabs that show notes, and which one is active.
pub(super) fn load(ctx: &egui::Context) -> Tabs {
    let wb = model(ctx);
    let pane = wb.focused_pane();
    let mut tabs = Tabs::default();
    for (at, tab) in pane.tabs.iter().enumerate() {
        if let View::Note { id, .. } = &tab.view {
            if at == pane.active {
                tabs.active = tabs.ids.len();
            }
            tabs.ids.push(id.clone());
        }
    }
    tabs
}
/// How many tabs the focused pane has (any view).
pub(super) fn count(ctx: &egui::Context) -> usize {
    model(ctx).focused_pane().tabs.len()
}
fn open_key() -> egui::Id {
    egui::Id::new("tab_open_request")
}
/// Whether this frame's click was made with Command held (as the platform
/// reports it, or as the click event itself carries it).
pub(super) fn command_click(ui: &egui::Ui) -> bool {
    ui.input(|i| {
        i.modifiers.command
            || i.events.iter().any(
                |e| matches!(e, egui::Event::PointerButton { modifiers, .. } if modifiers.command),
            )
    })
}

/// Replace the focused pane's tabs with these notes (restoring a workspace).
/// Pinned tabs are replaced too.
pub(super) fn set(ctx: &egui::Context, ids: Vec<String>, active: usize) {
    change(ctx, |w| {
        let mode = match w.live().map(|t| &t.view) {
            Some(View::Note { mode, .. }) => *mode,
            _ => NoteMode::Read,
        };
        let tabs: Vec<_> = ids
            .into_iter()
            .take(crate::session::MAX_TABS)
            .map(|id| w.tab(View::Note { id, mode }))
            .collect();
        let focused = w.focused;
        if let Some(p) = w.pane_mut(focused) {
            p.active = active.min(tabs.len().saturating_sub(1));
            p.tabs = tabs;
        }
    });
}

/// A new tab; the next note opened (from search) shows in it. Kept for
/// callers in other slices (the palette now opens the new-tab page).
#[allow(dead_code)]
pub(super) fn request_new(ctx: &egui::Context) {
    change(ctx, |w| w.open(w.focused, View::Empty, true));
}
/// Open `id` in a new tab on this frame (from a menu, or Command-click).
pub(super) fn request_open(ctx: &egui::Context, id: &str) {
    ctx.data_mut(|d| d.insert_temp(open_key(), Some(id.to_owned())));
}

impl NoteLabApp {
    /// End of the frame: tabs asked for while drawing, then the layout's
    /// own work (`workbench_frame_end`).
    pub(super) fn update_tabs(&mut self, ctx: &egui::Context) {
        if let Some(id) = ctx
            .data_mut(|d| d.remove_temp::<Option<String>>(open_key()))
            .flatten()
        {
            self.open_in_new_tab(ctx, &id);
        }
        self.workbench_frame_end(ctx);
    }

    /// Close the active tab ("Close this tab"); a pinned tab stays.
    pub(super) fn close_tab(&mut self, ctx: &egui::Context) {
        if count(ctx) < 2 && model(ctx).panes.len() < 2 {
            return;
        }
        self.close_live(ctx);
    }

    /// Open a note in a new tab (from a menu or Command-click).
    pub(super) fn open_in_new_tab(&mut self, ctx: &egui::Context, id: &str) {
        self.open_note_in_new_tab(ctx, id);
    }

    /// Tab bars are drawn with the panes now (`desktop_panes.rs`).
    pub(super) fn tab_strip(&mut self, _ui: &mut egui::Ui) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_older_helpers_read_and_replace_the_focused_panes_note_tabs() {
        let ctx = egui::Context::default();
        assert_eq!(load(&ctx), Tabs::default());
        set(&ctx, vec!["a".into(), "b".into()], 1);
        assert_eq!(load(&ctx).ids, ["a", "b"]);
        assert_eq!(load(&ctx).active, 1);
        // Other views are tabs too, but not note tabs.
        request_new(&ctx);
        assert_eq!(count(&ctx), 3);
        assert_eq!(load(&ctx).ids, ["a", "b"]);
        assert_eq!(model(&ctx).live().unwrap().view, View::Empty);
        // A note shown beside: a second pane, and `close` closes it again.
        super::super::split::open(&ctx, "c");
        assert!(super::super::split::is_open(&ctx));
        assert_eq!(super::super::split::note_id(&ctx).as_deref(), Some("c"));
        assert_eq!(
            load(&ctx).ids,
            ["a", "b"],
            "the focused pane keeps the keyboard"
        );
        super::super::split::open(&ctx, "d");
        assert_eq!(
            model(&ctx).panes.len(),
            2,
            "the same pane shows the next note"
        );
        assert_eq!(super::super::split::note_id(&ctx).as_deref(), Some("d"));
        super::super::split::close(&ctx);
        assert!(!super::super::split::is_open(&ctx));
    }
}
