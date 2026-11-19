//! Shell slice: help, release notes and debug info.
//!
//! The help notebook is a set of short original pages bundled with the app
//! (`docs/help/`), shown read-only in its own window with links between its
//! pages; it never touches a notebook. Release notes come from
//! `CHANGELOG.md`. Debug info is copied, never sent, and holds no note text.
use super::*;

/// The help notebook: (title, Markdown), the first page first.
pub(in crate::desktop) const HELP: &[(&str, &str)] = &[
    ("Start here", include_str!("../docs/help/Start here.md")),
    (
        "Writing and formatting",
        include_str!("../docs/help/Writing and formatting.md"),
    ),
    (
        "Links, tags and search",
        include_str!("../docs/help/Links, tags and search.md"),
    ),
    (
        "Notebooks and files",
        include_str!("../docs/help/Notebooks and files.md"),
    ),
    (
        "Shortcuts and the menu bar",
        include_str!("../docs/help/Shortcuts and the menu bar.md"),
    ),
    (
        "Themes and appearance",
        include_str!("../docs/help/Themes and appearance.md"),
    ),
    (
        "Features and settings",
        include_str!("../docs/help/Features and settings.md"),
    ),
    (
        "Links from other apps",
        include_str!("../docs/help/Links from other apps.md"),
    ),
    (
        "The command line",
        include_str!("../docs/help/The command line.md"),
    ),
];

pub(in crate::desktop) const RELEASE_NOTES: &str = include_str!("../CHANGELOG.md");

/// The help window or the release notes.
pub(in crate::desktop) struct Viewer {
    notes: bool,
    pub page: usize,
    blocks: Option<(usize, Arc<Vec<ReadBlock>>)>,
}
impl Viewer {
    pub(in crate::desktop) fn help() -> Self {
        Self {
            notes: false,
            page: 0,
            blocks: None,
        }
    }
    pub(in crate::desktop) fn release_notes() -> Self {
        Self {
            notes: true,
            page: 0,
            blocks: None,
        }
    }
    fn text(&self) -> &'static str {
        if self.notes {
            RELEASE_NOTES
        } else {
            HELP.get(self.page).map_or("", |(_, t)| t)
        }
    }
}

/// The help page a link names (`[[Title]]`, any case), if any.
pub(in crate::desktop) fn page_named(destination: &str) -> Option<usize> {
    let wanted = destination
        .split(['#', '|'])
        .next()
        .unwrap_or("")
        .trim()
        .trim_end_matches(".md")
        .to_lowercase();
    HELP.iter()
        .position(|(title, _)| title.to_lowercase() == wanted)
}

impl NoteLabApp {
    pub(in crate::desktop) fn help_dialog(&mut self, ctx: &egui::Context) {
        let Some(mut viewer) = self.shell.help.take() else {
            return;
        };
        if viewer
            .blocks
            .as_ref()
            .is_none_or(|(p, _)| *p != viewer.page)
        {
            viewer.blocks = Some((
                viewer.page,
                Arc::new(super::super::reader::read_blocks(viewer.text())),
            ));
        }
        let blocks = viewer
            .blocks
            .as_ref()
            .map(|(_, b)| b.clone())
            .unwrap_or_default();
        let mut open = true;
        let mut clicked = None;
        let mut picked = None;
        let title = if viewer.notes {
            "Release notes"
        } else {
            "Note Lab help"
        };
        let screen = ctx.screen_rect();
        let height = (screen.height() - 200.0).clamp(200.0, 560.0);
        chrome::dialog(
            ctx,
            "shell_help",
            title,
            820.0,
            chrome::Place::Centre,
            Some(&mut open),
            |ui| {
                ui.horizontal_top(|ui| {
                    if !viewer.notes {
                        ui.allocate_ui_with_layout(
                            Vec2::new(190.0, height),
                            egui::Layout::top_down(egui::Align::Min),
                            |ui| {
                                ui.set_width(190.0);
                                ui.spacing_mut().item_spacing.y = 2.0;
                                for (i, (page, _)) in HELP.iter().enumerate() {
                                    if chrome::list_row(ui, i == viewer.page, page, "").clicked() {
                                        picked = Some(i);
                                    }
                                }
                                ui.add_space(8.0);
                                chrome::note(ui, "Read-only. Your notebooks are not changed.");
                            },
                        );
                        ui.add_space(10.0);
                    }
                    ui.vertical(|ui| {
                        egui::ScrollArea::vertical()
                            .id_salt(("shell_help_page", viewer.notes, viewer.page))
                            .max_height(height)
                            .auto_shrink([false, true])
                            .show(ui, |ui| {
                                let mut nav = super::super::reader::ReadNavigation::default();
                                for block in blocks.iter() {
                                    if let Some(link) =
                                        super::super::reader::draw_read_block(ui, block, &mut nav)
                                    {
                                        clicked = Some(link);
                                    }
                                }
                            });
                    });
                });
            },
        );
        if let Some(i) = picked {
            viewer.page = i;
        }
        if let Some(link) = clicked {
            if link.is_external() {
                ctx.open_url(egui::OpenUrl::new_tab(&link.destination));
            } else if let Some(i) = page_named(&link.destination) {
                viewer.page = i;
            }
        }
        let escape = ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
        if open && !escape {
            self.shell.help = Some(viewer);
        }
    }

    /// Version, system, graphics, notebook size and a settings summary;
    /// never note text, note names or folder names.
    pub(in crate::desktop) fn debug_info(&self, ctx: &egui::Context) -> String {
        let mut out = format!("Note Lab {}\n", env!("CARGO_PKG_VERSION"));
        out.push_str(&format!(
            "System: {} {} ({})\n",
            std::env::consts::OS,
            macos_version().unwrap_or_default(),
            std::env::consts::ARCH
        ));
        out.push_str(&format!(
            "Graphics: {}\n",
            super::GPU
                .get()
                .map_or("not known (headless)", String::as_str)
        ));
        out.push_str(&format!(
            "Window: {:.0}×{:.0} points at {:.1}×, zoom {:.2}\n",
            ctx.screen_rect().width(),
            ctx.screen_rect().height(),
            ctx.pixels_per_point(),
            ctx.zoom_factor()
        ));
        match &self.snapshot {
            Some(s) => {
                let bytes: usize = s.notes.iter().map(|n| n.text.len()).sum();
                out.push_str(&format!(
                    "Notebook: {} notes, {:.1} MiB of Markdown, {} other files, {} links\n",
                    s.notes.len(),
                    bytes as f64 / (1024.0 * 1024.0),
                    s.files().len(),
                    s.connections.len()
                ));
            }
            None => out.push_str("Notebook: none open\n"),
        }
        let st = &self.notebook_settings.settings;
        let off = if st.features.off.is_empty() {
            "none".to_owned()
        } else {
            st.features.off.join(", ")
        };
        out.push_str(&format!(
            "Settings: theme {}, accent {}{}, text {:.0} pt, reading font {}, view {}, editing {}, spellcheck {}, line numbers {}, wikilinks {}, link format {}, {} custom shortcuts\n",
            st.appearance.theme,
            st.appearance.accent,
            if st.look.accent_color.is_empty() { String::new() } else { " (custom colour)".into() },
            st.text_size(),
            st.appearance.reading_font,
            st.editor.default_view,
            st.editor.editing_mode,
            st.editor.spellcheck,
            st.editor.line_numbers,
            st.files.wikilinks,
            st.files.link_format,
            st.hotkeys.len()
        ));
        out.push_str(&format!(
            "Features off: {off}\nFonts: interface {}, code {}\nTheme file: {}\nRecent notebooks: {}\n",
            if st.look.interface_font.is_empty() { "system" } else { "chosen" },
            if st.look.mono_font.is_empty() { "system" } else { "chosen" },
            self.shell.theme.summary(),
            self.workbench.app.recent.len()
        ));
        out
    }
}

/// The macOS version, read from the system's version file (bounded).
fn macos_version() -> Option<String> {
    if !cfg!(target_os = "macos") {
        return None;
    }
    use std::io::Read;
    let mut text = String::new();
    std::fs::File::open("/System/Library/CoreServices/SystemVersion.plist")
        .ok()?
        .take(16 * 1024)
        .read_to_string(&mut text)
        .ok()?;
    let at = text.find("<key>ProductVersion</key>")?;
    let rest = &text[at..];
    let start = rest.find("<string>")? + "<string>".len();
    let end = rest[start..].find("</string>")?;
    let version = &rest[start..start + end];
    (version.len() <= 32).then(|| version.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_help_notebook_links_only_to_its_own_pages() {
        assert_eq!(HELP[0].0, "Start here");
        for (title, text) in HELP {
            assert!(text.starts_with(&format!("# {title}\n")), "{title}");
            assert!(text.len() < 4000, "{title} stays short");
            let mut rest = *text;
            while let Some(at) = rest.find("[[") {
                let inner = &rest[at + 2..];
                // `[[` written as code is not a link.
                if rest[..at].ends_with('`') {
                    rest = inner;
                    continue;
                }
                let end = inner.find("]]").unwrap();
                assert!(
                    page_named(&inner[..end]).is_some(),
                    "{title}: {}",
                    &inner[..end]
                );
                rest = &inner[end..];
            }
        }
        assert!(RELEASE_NOTES.starts_with("# What's new in Note Lab"));
        assert_eq!(page_named("the command line"), Some(8));
        assert_eq!(page_named("Nowhere"), None);
    }
}
