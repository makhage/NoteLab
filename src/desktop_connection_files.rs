//! Connections: the notebook files a note links to or embeds (pictures,
//! PDFs and other attachments) under their own small "Files" heading, each
//! with an Open action, rather than as notes that were not found. Wiki links
//! and Markdown links both count; the snapshot classifies them once.
use super::chrome::{self, Action};
use super::{images, ink, muted};
use crate::Snapshot;
use eframe::egui::{self, RichText, Vec2};
use std::path::Path;

/// Files listed under one note, at most.
const SHOWN: usize = 40;
const ROW: f32 = 36.0;

/// The Files heading and its rows for `note_id` (nothing when the note links
/// to no file). Returns the notebook path of a file to open.
pub(super) fn section(ui: &mut egui::Ui, s: &Snapshot, note_id: &str) -> Option<String> {
    let links = s.file_links(note_id);
    if links.is_empty() {
        return None;
    }
    // One row per file, in the order the note first names them.
    let mut seen = std::collections::HashSet::new();
    let files: Vec<_> = links
        .into_iter()
        .filter(|l| seen.insert(l.path.as_str()))
        .collect();
    let mut open = None;
    ui.horizontal(|ui| {
        ui.label(RichText::new("Files").size(12.5).color(muted()));
        chrome::badge(ui, files.len());
    });
    ui.add_space(2.0);
    for (k, link) in files.iter().take(SHOWN).enumerate() {
        let name = link.path.rsplit('/').next().unwrap_or(&link.path);
        let folder = link
            .path
            .rfind('/')
            .map_or("Notebook folder", |i| &link.path[..i]);
        let kind = match (images::is_picture(&link.path), link.embed) {
            (true, true) => "picture, shown in the note",
            (true, false) => "picture",
            (false, true) => "file, shown in the note",
            (false, false) => "file",
        };
        ui.push_id(("connection_file", k), |ui| {
            ui.allocate_ui_with_layout(
                Vec2::new(ui.available_width(), ROW),
                egui::Layout::right_to_left(egui::Align::Center),
                |ui| {
                    ui.set_height(ROW);
                    let button = ui.add(Action::new("Open").small());
                    button.widget_info(|| {
                        egui::WidgetInfo::labeled(
                            egui::WidgetType::Button,
                            true,
                            format!("Open {name}"),
                        )
                    });
                    if button.on_hover_text(&link.path).clicked() {
                        open = Some(link.path.clone());
                    }
                    ui.with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
                        ui.add_space(2.0);
                        ui.spacing_mut().item_spacing.y = 1.0;
                        ui.add(
                            egui::Label::new(RichText::new(name).size(14.0).color(ink()))
                                .truncate(),
                        )
                        .on_hover_text(&link.path);
                        ui.add(
                            egui::Label::new(
                                RichText::new(format!("{folder} · {kind}"))
                                    .size(11.0)
                                    .color(muted()),
                            )
                            .truncate(),
                        );
                    });
                },
            );
        });
        ui.add_space(4.0);
    }
    if files.len() > SHOWN {
        chrome::note(ui, &format!("{} more files", files.len() - SHOWN));
    }
    ui.add_space(14.0);
    open
}

/// A missing link target that names a file rather than a note.
pub(super) fn looks_like_file(target: &str) -> bool {
    let path = target.split('#').next().unwrap_or(target);
    images::is_embedded_file(path)
}

/// Open a notebook file with the system when it is still a regular file
/// inside the notebook, reached without symbolic links. False otherwise.
pub(super) fn open(ctx: &egui::Context, root: &Path, relative: &str) -> bool {
    let parts: Vec<&str> = relative.split('/').collect();
    let mut path = root.to_path_buf();
    for (i, part) in parts.iter().enumerate() {
        if part.is_empty() || *part == "." || *part == ".." {
            return false;
        }
        path.push(part);
        match std::fs::symlink_metadata(&path) {
            Ok(m) if m.file_type().is_symlink() => return false,
            Ok(m) if i + 1 == parts.len() => {
                if !m.is_file() {
                    return false;
                }
            }
            Ok(m) if m.is_dir() => {}
            _ => return false,
        }
    }
    images::open_file(ctx, &path);
    true
}
