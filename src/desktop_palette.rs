//! The command palette (⌘P): every app action by name, with its shortcut,
//! narrowed as you type. Up/Down choose, Return runs, Esc closes. An action
//! that cannot run right now stays in the list with the reason, so the
//! palette also explains the app.
use super::chrome;
use super::pins_view::PinAction;
use super::*;

/// Session view preferences, kept in egui memory.
pub(super) const VIEW_WIDE_TEXT: &str = "view_wide_text";
pub(super) const VIEW_HIDE_LEFT: &str = "view_hide_left";
pub(super) const VIEW_HIDE_RIGHT: &str = "view_hide_right";
pub(super) const VIEW_NO_SPELLCHECK: &str = "view_no_spellcheck";
/// Bracket and quote pairing while writing (`desktop_editing_keys.rs`).
pub(super) const VIEW_NO_AUTOPAIR: &str = "view_no_autopair";
/// Smart lists: Return continues a list, Tab indents it (settings slice).
pub(super) const VIEW_NO_SMART_LISTS: &str = "view_no_smart_lists";
pub(super) fn view_flag(ctx: &egui::Context, flag: &'static str) -> bool {
    ctx.data(|d| d.get_temp::<bool>(egui::Id::new(flag)))
        .unwrap_or(false)
}
pub(super) fn set_view_flag(ctx: &egui::Context, flag: &'static str, on: bool) {
    ctx.data_mut(|d| d.insert_temp(egui::Id::new(flag), on));
}

/// Whether the palette is showing (settings slice: custom shortcuts wait).
pub(super) fn is_open(ctx: &egui::Context) -> bool {
    ctx.data(|d| d.get_temp::<PaletteState>(egui::Id::new("command_palette")))
        .is_some_and(|s| s.open)
}

#[derive(Clone, Default)]
struct PaletteState {
    open: bool,
    query: String,
    chosen: usize,
    focus: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Command {
    Search,
    NewNote,
    Save,
    Write,
    Read,
    Graph,
    Focus,
    Pin,
    History,
    Arrange,
    Collapse,
    Source,
    Find(bool),
    Rename,
    Trash,
    NewFolder,
    Sidebar(bool),
    Daily(i8),
    NewTab,
    CloseTab,
    SplitRight,
    EditProperties,
    NewCanvas,
    OpenCanvas(usize),
    /// Bases (depth slice).
    NewBase,
    OpenBase(usize),
    Table,
    SaveWorkspace,
    OpenWorkspace(usize),
    DeleteWorkspace(usize),
    Merge,
    Bookmarks,
    /// The notebook's files that are not notes (images slice).
    Attachments,
    Export(bool),
    CloseSplit,
    Random,
    UniqueNote,
    Extract,
    Template(usize),
    Duplicate,
    CopyPath,
    Appearance(egui::ThemePreference),
    Zoom(i8),
    View(&'static str),
    Format(super::format::Format),
    OpenFolder,
    NewNotebook,
    /// The Settings dialog (settings slice).
    Settings,
    /// Links slice: rename heading, follow link, add alias, insert embed.
    Links(super::links_view::LinkCommand),
    /// Files slice: attach a file, the notebook trash, expand all.
    Files(super::files_view::FilesCommand),
    /// Slides slice: present the note, and fold in Write view.
    Present,
    Fold(super::write_folds::FoldCommand),
    /// Workflow slice: templates, composer, recovery, workspaces, canvas, bases.
    Workflow(super::workflow_view::Act),
    /// Session slice: tabs, panes and windows.
    Workbench(super::workbench_view::Act),
    /// Editing slice: menus, tables, paste, find matches, last note.
    Editing(super::editing::EditCommand),
    /// Panes slice: navigation panes, sidebars, graph extras.
    Panes(super::nav::PaneCommand),
    /// Render slice: the footnotes pane.
    Render(super::render::RenderAct),
    /// Shell slice: navigation, text size, help, notebooks, files.
    Shell(super::shell_view::Cmd),
    /// PDF slice: "Export to PDF…".
    Pdf(super::pdf_export::PdfAct),
    /// Toolbar slice: the editing toolbar's commands.
    Toolbar(super::editing_toolbar::Act),
}

pub(super) struct Entry {
    pub command: Command,
    pub title: String,
    pub shortcut: &'static str,
    /// Why the action cannot run now; `None` when it can.
    pub unavailable: Option<&'static str>,
}

/// Every word of the query appears in the title (case-insensitive).
fn matches(title: &str, query: &str) -> bool {
    let title = title.to_lowercase();
    query
        .to_lowercase()
        .split_whitespace()
        .all(|word| title.contains(word))
}

impl NoteLabApp {
    pub(super) fn palette_entries(
        &self,
        source: bool,
        theme: egui::ThemePreference,
        flags: &[&'static str],
        tab_count: usize,
        split_open: bool,
        workspaces: &[String],
        canvases: &[String],
    ) -> Vec<Entry> {
        let busy = self
            .busy
            .is_some()
            .then_some("Wait for the current operation to finish");
        let current = self.current.as_ref();
        let no_note = current.is_none().then_some("Open a note first");
        let dirty = current
            .and_then(|id| self.buffers.get(id))
            .is_some_and(EditBuffer::dirty);
        let pinned = current.is_some_and(|id| self.pin_ids().contains(id));
        let view =
            |mode: Mode| no_note.or((self.mode == mode).then_some("This view is already showing"));
        let entry = |command, title: &str, shortcut, unavailable| Entry {
            command,
            title: title.to_owned(),
            shortcut,
            unavailable,
        };
        let mut entries = vec![
            entry(Command::Search, "Search notes", "⌘K", None),
            entry(Command::NewNote, "New note", "⌘N", busy),
            entry(
                Command::Save,
                "Save this note",
                "⌘S",
                no_note
                    .or(busy)
                    .or((!dirty).then_some("Nothing new to save")),
            ),
            entry(Command::Write, "Show Write view", "", view(Mode::Write)),
            entry(Command::Read, "Show Read view", "", view(Mode::Read)),
            entry(Command::Graph, "Show Graph view", "", view(Mode::Map)),
            entry(
                Command::Focus,
                if self.focus {
                    "Leave focus mode"
                } else {
                    "Enter focus mode"
                },
                "⇧⌘F",
                None,
            ),
            entry(
                Command::Pin,
                if pinned {
                    "Unpin this note"
                } else {
                    "Pin this note"
                },
                "",
                no_note.or(busy).or(self
                    .pin_session
                    .is_none()
                    .then_some("Pins are still loading")),
            ),
            entry(
                Command::History,
                "Show saved history of this note",
                "",
                no_note.or(busy),
            ),
            entry(Command::Arrange, "Arrange pinned notes", "", None),
            entry(Command::Collapse, "Collapse all folders", "", None),
            entry(
                Command::Source,
                if source {
                    "Use Live Preview while writing"
                } else {
                    "Show Markdown source while writing"
                },
                "",
                no_note,
            ),
            entry(Command::OpenFolder, "Open folder…", "", busy),
            entry(Command::NewNotebook, "New notebook…", "", busy),
            // Settings slice.
            entry(Command::Settings, "Open settings", "⌘,", None),
        ];
        // View controls.

        for (pref, title) in [
            (egui::ThemePreference::Light, "Use light appearance"),
            (egui::ThemePreference::Dark, "Use dark appearance"),
            (
                egui::ThemePreference::System,
                "Follow the system appearance",
            ),
        ] {
            let already = (theme == pref).then_some("Already in use");
            entries.push(entry(Command::Appearance(pref), title, "", already));
        }
        entries.push(entry(Command::Zoom(1), "Zoom in", "⌘+", None));
        entries.push(entry(Command::Zoom(-1), "Zoom out", "⌘−", None));
        entries.push(entry(Command::Zoom(0), "Reset zoom", "⌘0", None));
        for (flag, on, off) in [
            (
                VIEW_WIDE_TEXT,
                "Use a readable line length",
                "Use the full width for text",
            ),
            (
                VIEW_HIDE_LEFT,
                "Show the notes sidebar",
                "Hide the notes sidebar",
            ),
            (
                VIEW_HIDE_RIGHT,
                "Show the Connections rail",
                "Hide the Connections rail",
            ),
            (
                VIEW_NO_SPELLCHECK,
                "Turn spellcheck on",
                "Turn spellcheck off",
            ),
            (
                VIEW_NO_AUTOPAIR,
                "Turn auto-pairing of brackets and quotes on",
                "Turn auto-pairing of brackets and quotes off",
            ),
            (
                VIEW_NO_SMART_LISTS,
                "Turn smart lists on",
                "Turn smart lists off",
            ),
        ] {
            let title = if flags.contains(&flag) { on } else { off };
            entries.push(entry(Command::View(flag), title, "", None));
        }
        entries.push(entry(
            Command::Rename,
            "Rename or move this note…",
            "",
            no_note,
        ));
        entries.push(entry(
            Command::Trash,
            "Move this note to the trash…",
            "",
            no_note,
        ));
        entries.push(entry(Command::NewFolder, "New folder…", "", None));
        entries.push(entry(Command::Sidebar(true), "Show tags", "", None));
        entries.push(entry(Command::Bookmarks, "Show bookmarks", "", None));
        // Images slice.
        entries.push(entry(Command::Attachments, "Show attachments", "", None));
        entries.push(entry(
            Command::Sidebar(false),
            "Show notes and folders",
            "",
            None,
        ));
        entries.push(entry(
            Command::Find(false),
            "Find in this note",
            "⌘F",
            no_note,
        ));
        entries.push(entry(
            Command::Find(true),
            "Replace in this note",
            "⌥⌘F",
            no_note,
        ));
        // Formatting acts on the note open in Write view.
        let writing = no_note
            .or(busy)
            .or((self.mode != Mode::Write).then_some("Switch to Write view to format"));
        use super::format::Format as F;
        let formats: [(&str, &'static str, F); 28] = [
            ("Bold", "⌘B", F::Bold),
            ("Italic", "⌘I", F::Italic),
            ("Strikethrough", "⇧⌘X", F::Strike),
            ("Highlight", "⇧⌘H", F::Highlight),
            ("Inline code", "⌘E", F::Code),
            ("Heading 1", "⌘1", F::Heading(1)),
            ("Heading 2", "⌘2", F::Heading(2)),
            ("Heading 3", "⌘3", F::Heading(3)),
            ("Heading 4", "⌘4", F::Heading(4)),
            ("Heading 5", "⌘5", F::Heading(5)),
            ("Heading 6", "⌘6", F::Heading(6)),
            ("Body text (remove heading)", "", F::Heading(0)),
            ("Bulleted list", "", F::Bullet),
            ("Numbered list", "", F::Numbered),
            ("Checklist", "", F::Checklist),
            ("Toggle checkbox", "⌘L", F::CycleChecklist),
            ("Indent lines", "", F::Indent),
            ("Outdent lines", "", F::Unindent),
            ("Move lines up", "Option-Up", F::LineUp),
            ("Move lines down", "Option-Down", F::LineDown),
            ("Insert table", "", F::Table),
            ("Insert code block", "", F::CodeBlock),
            ("Insert horizontal rule", "", F::Rule),
            ("Insert callout", "", F::Callout),
            ("Clear formatting", "", F::ClearFormatting),
            ("Insert link", "", F::Link),
            ("Insert footnote", "", F::Footnote),
            ("Delete paragraph", "", F::DeleteLines),
        ];
        for (title, shortcut, format) in formats {
            entries.push(entry(Command::Format(format), title, shortcut, writing));
        }
        // Slides slice: presenting, and folding in Write view.
        entries.push(entry(Command::Present, "Start presentation", "", no_note));
        let folding =
            no_note.or((self.mode != Mode::Write).then_some("Switch to Write view to fold"));
        for (fold, title, shortcut) in [
            (
                super::write_folds::FoldCommand::All,
                "Fold all headings",
                "",
            ),
            (super::write_folds::FoldCommand::None, "Unfold all", ""),
            (
                super::write_folds::FoldCommand::Here,
                "Toggle fold here",
                "⌥⌘[",
            ),
        ] {
            entries.push(entry(Command::Fold(fold), title, shortcut, folding));
        }
        entries.push(entry(
            Command::Daily(0),
            "Open today's daily note",
            "",
            busy,
        ));
        entries.push(entry(
            Command::Daily(-1),
            "Open previous daily note",
            "",
            None,
        ));
        entries.push(entry(Command::Daily(1), "Open next daily note", "", None));
        entries.push(entry(Command::NewTab, "New tab", "⌘T", None));
        entries.push(entry(
            Command::CloseTab,
            "Close this tab",
            "⌘W",
            (tab_count < 2).then_some("Only one tab is open"),
        ));
        entries.push(entry(
            Command::SplitRight,
            "Open this note to the right (split)",
            "",
            no_note,
        ));
        entries.push(entry(
            Command::CloseSplit,
            "Close the split",
            "",
            (!split_open).then_some("No split is open"),
        ));
        entries.push(entry(
            Command::EditProperties,
            "Edit properties (front matter)",
            "",
            no_note.or(busy),
        ));
        entries.push(entry(
            Command::Export(false),
            "Export this note as HTML…",
            "",
            no_note,
        ));
        entries.push(entry(
            Command::Export(true),
            "Export this note for printing or PDF…",
            "",
            no_note,
        ));
        entries.push(entry(
            Command::Merge,
            "Merge this note into another…",
            "",
            no_note.or(busy),
        ));
        entries.push(entry(
            Command::SaveWorkspace,
            "Save layout as workspace…",
            "",
            busy,
        ));
        for (i, name) in workspaces.iter().enumerate() {
            entries.push(entry(
                Command::OpenWorkspace(i),
                &format!("Open workspace: {name}"),
                "",
                None,
            ));
            entries.push(entry(
                Command::DeleteWorkspace(i),
                &format!("Delete workspace: {name}"),
                "",
                busy,
            ));
        }
        entries.push(entry(
            Command::Table,
            "Open properties table (all notes)",
            "",
            None,
        ));
        entries.push(entry(Command::NewCanvas, "New canvas", "", busy));
        for (i, path) in canvases.iter().enumerate() {
            entries.push(entry(
                Command::OpenCanvas(i),
                &format!("Open canvas: {}", path.trim_end_matches(".canvas")),
                "",
                None,
            ));
        }
        entries.push(entry(Command::Random, "Open a random note", "", None));
        entries.push(entry(
            Command::UniqueNote,
            "New unique note (timestamp name)",
            "",
            busy,
        ));
        entries.push(entry(
            Command::Extract,
            "Extract selection to a new note",
            "",
            no_note
                .or(busy)
                .or((self.mode != Mode::Write).then_some("Switch to Write view and select text")),
        ));
        entries.push(entry(
            Command::Duplicate,
            "Duplicate this note",
            "",
            no_note.or(busy),
        ));
        entries.push(entry(
            Command::CopyPath,
            "Copy this note's path",
            "",
            no_note,
        ));
        if let Some(s) = &self.snapshot {
            let writing = no_note
                .or(busy)
                .or((self.mode != Mode::Write).then_some("Switch to Write view to insert"));
            for i in super::daily::templates(&s.notes, &self.notebook_settings.templates_folder()) {
                let title = format!("Insert template: {}", s.notes[i].title);
                entries.push(entry(Command::Template(i), &title, "", writing));
            }
        }
        entries
    }

    pub(super) fn run_command(&mut self, ctx: &egui::Context, command: Command) {
        match command {
            Command::Search => self.show_search(),
            Command::NewNote => self.show_new(None, None, None),
            Command::Save => {
                if let Some(id) = self.current.clone() {
                    self.save(ctx, id);
                }
            }
            Command::Write => {
                self.mode = Mode::Write;
                self.editor_focus = true;
            }
            Command::Read => self.mode = Mode::Read,
            Command::Graph => self.mode = Mode::Map,
            Command::Focus => self.focus = !self.focus,
            Command::Pin => {
                if let Some(id) = self.current.clone() {
                    self.change_pin(PinAction::Toggle(id));
                }
            }
            Command::History => self.show_history(ctx),
            Command::Arrange => self.pin_manager = true,
            Command::Collapse => self.collapse_folders(ctx),
            Command::Source => {
                super::markdown_style::set_source_mode(
                    ctx,
                    !super::markdown_style::source_mode(ctx),
                );
                self.mode = Mode::Write;
                self.editor_focus = true;
                // Editing slice: the editing mode is kept in settings.
                self.settings_follow_palette(ctx);
            }
            Command::Find(replace) => self.open_find(ctx, replace),
            Command::Rename => self.start_rename(ctx),
            Command::Trash => self.start_trash(ctx),
            Command::NewFolder => self.start_new_folder(ctx),
            // Session slice: the new-tab page.
            Command::NewTab => self.new_tab(ctx),
            Command::CloseTab => self.close_tab(ctx),
            Command::SplitRight => {
                if let Some(id) = self.current.clone() {
                    super::split::open(ctx, &id);
                }
            }
            Command::CloseSplit => super::split::close(ctx),
            Command::NewCanvas => self.new_canvas(ctx),
            Command::OpenCanvas(i) => {
                if let Some(path) = self.canvas_list(ctx).get(i).cloned() {
                    self.open_canvas(ctx, &path);
                }
            }
            Command::Table => self.open_table(ctx),
            // Bases (depth slice).
            Command::NewBase => self.new_base(ctx),
            Command::OpenBase(i) => {
                if let Some(path) = self.base_list(ctx).get(i).cloned() {
                    self.open_base(ctx, &path);
                }
            }
            Command::SaveWorkspace => self.start_save_workspace(ctx),
            Command::OpenWorkspace(i) => {
                if let Some(name) = self.workspace_names(ctx).get(i).cloned() {
                    self.open_workspace(ctx, &name);
                }
            }
            Command::DeleteWorkspace(i) => {
                if let Some(name) = self.workspace_names(ctx).get(i).cloned() {
                    if let Err(e) = self.change_workspaces(ctx, move |all| {
                        all.remove(&name);
                        format!("Deleted the workspace {name}.")
                    }) {
                        self.notice = Some(e);
                    }
                }
            }
            Command::Merge => self.start_merge(ctx),
            Command::Attachments => self.show_attachments(ctx),
            Command::Export(print) => self.export_note(ctx, print),
            Command::EditProperties => {
                if let Some(id) = self.current.clone() {
                    // A note without front matter shows the card once editing.
                    let rows = self
                        .buffers
                        .get(&id)
                        .and_then(|b| crate::tags::front_matter(&b.text))
                        .map(|(yaml, _)| super::reader::properties(yaml))
                        .unwrap_or_default();
                    super::properties::begin(ctx, &id, &rows);
                    self.mode = Mode::Read;
                }
            }
            Command::Random => self.open_random(ctx),
            Command::UniqueNote => self.new_unique_note(ctx),
            Command::Extract => self.extract_selection(ctx),
            Command::Daily(0) => self.open_daily(ctx),
            Command::Daily(step) => self.step_daily(ctx, step > 0),
            Command::Template(index) => self.insert_template(ctx, index),
            Command::Duplicate => self.duplicate_note(ctx),
            Command::CopyPath => self.copy_note_path(ctx),
            Command::Bookmarks => {
                super::tags_view::show_view(ctx, super::tags_view::BOOKMARKS);
                set_view_flag(ctx, VIEW_HIDE_LEFT, false);
            }
            Command::Sidebar(tags) => {
                super::tags_view::show(ctx, tags);
                set_view_flag(ctx, VIEW_HIDE_LEFT, false);
            }
            Command::Appearance(pref) => {
                ctx.set_theme(pref);
                self.settings_follow_palette(ctx);
            }
            Command::Zoom(step) => match step {
                1 => egui::gui_zoom::zoom_in(ctx),
                -1 => egui::gui_zoom::zoom_out(ctx),
                _ => ctx.set_zoom_factor(1.0),
            },
            Command::View(flag) => {
                set_view_flag(ctx, flag, !view_flag(ctx, flag));
                self.settings_follow_palette(ctx);
            }
            Command::Format(format) => {
                if let Some(id) = self.current.clone() {
                    self.apply_format(ctx, &id, format);
                }
            }
            Command::OpenFolder => self.choose_notebook(ctx),
            Command::NewNotebook => self.new_notebook = Some(NewNotebook::default()),
            Command::Settings => self.open_settings(ctx),
            Command::Links(command) => self.run_link_command(ctx, command),
            Command::Files(command) => self.run_files_command(ctx, command),
            Command::Present => self.start_presentation(ctx),
            Command::Fold(fold) => {
                self.run_fold(ctx, fold);
                self.editor_focus = true;
            }
            Command::Workflow(act) => self.run_workflow(ctx, act),
            Command::Workbench(act) => self.run_act(ctx, act, None),
            Command::Editing(command) => self.run_editing_command(ctx, command),
            Command::Panes(command) => self.run_nav(ctx, command),
            Command::Render(act) => self.run_render(ctx, act),
            Command::Shell(cmd) => self.run_shell(ctx, cmd),
            // PDF slice.
            Command::Pdf(act) => self.run_pdf(ctx, act),
            Command::Toolbar(act) => self.run_toolbar(ctx, act),
        }
    }

    /// Every palette entry as it stands now (settings slice: also used for
    /// the Hotkeys page and custom shortcuts).
    pub(super) fn current_entries(&mut self, ctx: &egui::Context) -> Vec<Entry> {
        let flags: Vec<&'static str> = [
            VIEW_WIDE_TEXT,
            VIEW_HIDE_LEFT,
            VIEW_HIDE_RIGHT,
            VIEW_NO_SPELLCHECK,
            VIEW_NO_AUTOPAIR,
            VIEW_NO_SMART_LISTS,
        ]
        .into_iter()
        .filter(|f| view_flag(ctx, f))
        .collect();
        let canvases = self.canvas_list(ctx);
        let workspaces = self.workspace_names(ctx);
        let mut entries = self.palette_entries(
            super::markdown_style::source_mode(ctx),
            ctx.options(|o| o.theme_preference),
            &flags,
            super::tabs::count(ctx),
            super::split::is_open(ctx),
            &workspaces,
            &canvases,
        );
        // Bases (depth slice): "New base", "Open base: …".
        entries.extend(self.base_entries(ctx));
        // Links slice.
        entries.extend(self.link_entries());
        // Files slice: "Attach file…", "Show notebook trash", "Expand all folders".
        entries.extend(self.files_entries());
        // Workflow slice.
        entries.extend(self.workflow_entries(ctx));
        // Session slice: tabs, panes and windows.
        entries.extend(self.workbench_entries(ctx));
        // Editing slice.
        entries.extend(self.editing_entries(ctx));
        // Panes slice.
        entries.extend(self.nav_entries(ctx));
        // Render slice: "Show footnotes".
        entries.extend(self.render_entries());
        // PDF slice: "Export to PDF…", next to the HTML export.
        let at = entries
            .iter()
            .position(|e| e.command == Command::Export(true))
            .map_or(entries.len(), |i| i + 1);
        entries.splice(at..at, self.pdf_entries());
        // Toolbar slice.
        entries.extend(self.toolbar_entries(ctx));
        // Shell slice: its commands; features turned off hide theirs (last,
        // so it sees every slice's entries).
        entries.extend(self.shell_entries(ctx));
        self.shell_hide_features(&mut entries);
        entries
    }

    /// ⌘P toggles the palette while a notebook is open and no other dialog is.
    pub(super) fn palette_dialog(&mut self, ctx: &egui::Context) {
        let id = egui::Id::new("command_palette");
        let mut state: PaletteState = ctx.data(|d| d.get_temp(id)).unwrap_or_default();
        let blocked = self.vault.is_none()
            || self.search_open
            || self.new_note.is_some()
            || self.new_notebook.is_some()
            || self.history.is_some()
            || self.pin_manager
            || self.leave.is_some()
            || self.recovery_open
            || self.evidence.is_some()
            || self.reload_note.is_some()
            || self.workflow.dialog_open();
        if !blocked && ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::P)) {
            state = PaletteState {
                open: !state.open,
                focus: true,
                ..Default::default()
            };
        }
        if blocked || !state.open {
            state.open = false;
            ctx.data_mut(|d| d.insert_temp(id, state));
            return;
        }
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
            ctx.data_mut(|d| d.insert_temp(id, PaletteState::default()));
            return;
        }
        let (down, up) = ctx.input_mut(|i| {
            (
                i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowDown),
                i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowUp),
            )
        });
        let entries = self.current_entries(ctx);
        // Workflow slice: pinned, then recent commands first; a pin per row.
        let (entries, pins) = self.palette_arrange(ctx, entries);
        let mut pin = None;
        // Settings slice: shortcuts changed in settings.
        let custom = self.custom_shortcut_labels(ctx, &entries);
        let mut open = true;
        let mut run = None;
        let screen = ctx.screen_rect();
        chrome::dialog(
            ctx,
            "palette_window",
            "Command palette",
            560.0,
            chrome::Place::Top((screen.height() * 0.12).clamp(40.0, 110.0)),
            Some(&mut open),
            |ui| {
                let input = ui.add(
                    chrome::text_field(&mut state.query, "Type a command").id_salt("palette_query"),
                );
                if state.focus {
                    input.request_focus();
                    state.focus = false;
                }
                if input.changed() {
                    state.chosen = 0;
                }
                let shown: Vec<&Entry> = entries
                    .iter()
                    .filter(|e| matches(&e.title, &state.query))
                    .collect();
                if !shown.is_empty() {
                    if down {
                        state.chosen = (state.chosen + 1).min(shown.len() - 1);
                    }
                    if up {
                        state.chosen = state.chosen.saturating_sub(1);
                    }
                }
                state.chosen = state.chosen.min(shown.len().saturating_sub(1));
                if input.lost_focus() && ctx.input(|i| i.key_pressed(egui::Key::Enter)) {
                    run = shown
                        .get(state.chosen)
                        .filter(|e| e.unavailable.is_none())
                        .map(|e| e.command);
                    if run.is_none() {
                        state.focus = true;
                    }
                }
                ui.add_space(10.0);
                egui::ScrollArea::vertical()
                    .max_height((screen.height() - 250.0).clamp(140.0, 420.0))
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 2.0;
                        for (k, e) in shown.iter().enumerate() {
                            let shortcut = custom
                                .iter()
                                .find(|(c, _)| *c == e.command)
                                .map_or(e.shortcut, |(_, text)| text.as_str());
                            let detail = e.unavailable.unwrap_or(shortcut);
                            let row = ui
                                .add_enabled_ui(e.unavailable.is_none(), |ui| {
                                    chrome::list_row(ui, k == state.chosen, &e.title, detail)
                                })
                                .inner;
                            if (down || up) && k == state.chosen {
                                row.scroll_to_me(None);
                            }
                            if row.clicked() {
                                run = Some(e.command);
                            }
                            if let Some(id) = super::workflow_view::pin_toggle(ui, &row, &pins, e) {
                                pin = Some(id);
                            }
                        }
                        if shown.is_empty() {
                            ui.add_space(6.0);
                            chrome::note(ui, "No command matches. Try another word.");
                        }
                    });
                ui.add_space(14.0);
                ui.label(
                    RichText::new("Up/Down to choose  ·  Return to run  ·  Esc to close")
                        .size(11.5)
                        .color(muted()),
                );
            },
        );
        if let Some(pinned) = pin {
            self.toggle_pinned(ctx, &pinned);
            state.focus = true;
        }
        if let Some(command) = run {
            ctx.data_mut(|d| d.insert_temp(id, PaletteState::default()));
            self.note_recent_command(command, &pins);
            self.run_command(ctx, command);
            return;
        }
        state.open &= open;
        ctx.data_mut(|d| d.insert_temp(id, state));
    }
}

#[cfg(test)]
mod tests {
    use super::matches;

    #[test]
    fn every_query_word_must_appear_in_the_title() {
        assert!(matches("Show Graph view", "graph"));
        assert!(matches("Show Graph view", "VIEW gra"));
        assert!(matches("Search notes", ""));
        assert!(!matches("Search notes", "graph"));
        assert!(!matches("Pin this note", "pin folder"));
    }
}
