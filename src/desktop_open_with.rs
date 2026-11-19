//! Opening attachments in their own app (settings slice, attachments
//! follow-up). On macOS a file opens with the system's default app through
//! `NSWorkspace`, but only documents, pictures and media: anything else (an
//! app, a script, an archive, a file of unknown kind) is shown selected in
//! Finder instead, and nothing is ever run. Elsewhere the default browser
//! opens allowed files, as before.
use super::*;
use std::path::Path;

/// Extensions opened in their default app: documents and plain data,
/// pictures, then sound and video. Web pages and SVG (which can run
/// scripts), archives, and anything executable are not on it.
const ALLOWED: &[&str] = &[
    "pdf", "txt", "rtf", "csv", "tsv", "epub", "doc", "docx", "odt", "xls", "xlsx", "ods", "ppt",
    "pptx", "odp", "key", "pages", "numbers", "png", "jpg", "jpeg", "gif", "webp", "bmp", "tif",
    "tiff", "heic", "heif", "avif", "ico", "mp3", "m4a", "aac", "wav", "aif", "aiff", "flac",
    "ogg", "opus", "mp4", "m4v", "mov", "webm", "mkv", "avi",
];

/// What opening a file came to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Opening {
    /// Opened in its default app.
    Opened,
    /// Not a kind Note Lab opens: shown in Finder.
    Revealed,
    /// Not done, with the reason.
    Refused(String),
}

/// The lowercase extension of a file name, if it has one.
fn extension(path: &Path) -> Option<String> {
    path.extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
}

/// Whether a file of this name may be opened in its default app.
pub(super) fn allowed(path: &Path) -> bool {
    extension(path).is_some_and(|e| ALLOWED.contains(&e.as_str()))
}

/// What to do with `path`: open it, reveal it, or refuse (with why).
pub(super) fn decide(path: &Path) -> Opening {
    let name = path.file_name().map_or_else(
        || path.display().to_string(),
        |n| n.to_string_lossy().into_owned(),
    );
    match std::fs::symlink_metadata(path) {
        Err(_) => Opening::Refused(format!("{name} is no longer in this notebook.")),
        Ok(m) if m.file_type().is_symlink() => Opening::Refused(format!(
            "{name} is a symbolic link; Note Lab does not open links to other places."
        )),
        // An app or other bundle is a folder: never opened from here.
        Ok(m) if !m.is_file() => Opening::Revealed,
        Ok(_) if allowed(path) => Opening::Opened,
        Ok(_) => Opening::Revealed,
    }
}

/// Show a folder or file selected in Finder (session slice: the opening
/// screen's recent notebooks). Nothing is opened or run.
pub(super) fn reveal_folder(ctx: &egui::Context, path: &Path) -> Result<(), String> {
    launch(ctx, path, true)
}

fn notice_key() -> egui::Id {
    egui::Id::new("open_with_notice")
}

/// A message about the last opening, for the window's notice.
pub(super) fn take_notice(ctx: &egui::Context) -> Option<String> {
    ctx.data_mut(|d| d.remove_temp::<String>(notice_key()))
}

/// Open a notebook file the safe way (see the module comment).
pub(super) fn open(ctx: &egui::Context, path: &Path) {
    let name = path.file_name().map_or_else(
        || path.display().to_string(),
        |n| n.to_string_lossy().into_owned(),
    );
    let message = match decide(path) {
        Opening::Opened => match launch(ctx, path, false) {
            Ok(()) => None,
            Err(e) => Some(format!("Could not open {name}: {e}")),
        },
        Opening::Revealed => Some(match launch(ctx, path, true) {
            Ok(()) => format!(
                "Note Lab opens documents, pictures and media only, so {name} is shown in Finder instead."
            ),
            Err(e) => format!(
                "Note Lab opens documents, pictures and media only, and {name} could not be shown in Finder: {e}"
            ),
        }),
        Opening::Refused(why) => Some(why),
    };
    if let Some(message) = message {
        ctx.data_mut(|d| d.insert_temp(notice_key(), message));
    }
}

/// Files slice: show `path` selected in Finder (never opened or run). A
/// symbolic link or a missing file is refused, as for opening.
pub(super) fn reveal(ctx: &egui::Context, path: &Path) {
    let name = path.file_name().map_or_else(
        || path.display().to_string(),
        |n| n.to_string_lossy().into_owned(),
    );
    let message = match decide(path) {
        Opening::Refused(why) => Some(why),
        _ => launch(ctx, path, true)
            .err()
            .map(|e| format!("Could not show {name} in Finder: {e}")),
    };
    if let Some(message) = message {
        ctx.data_mut(|d| d.insert_temp(notice_key(), message));
    }
}

/// Tests record what would open (path, revealed) instead of starting any
/// app; an opened file is also handed to egui as a `file://` URL, which a
/// test harness only records, so earlier checks of that output still hold.
#[cfg(test)]
pub(super) fn opened(ctx: &egui::Context) -> Vec<(PathBuf, bool)> {
    ctx.data(|d| d.get_temp::<Vec<(PathBuf, bool)>>(egui::Id::new("open_with_log")))
        .unwrap_or_default()
}
#[cfg(test)]
fn launch(ctx: &egui::Context, path: &Path, reveal: bool) -> Result<(), String> {
    ctx.data_mut(|d| {
        d.get_temp_mut_or_default::<Vec<(PathBuf, bool)>>(egui::Id::new("open_with_log"))
            .push((path.to_path_buf(), reveal))
    });
    if !reveal {
        ctx.open_url(egui::OpenUrl::new_tab(super::images::file_url(path)));
    }
    Ok(())
}

#[cfg(all(not(test), target_os = "macos"))]
fn launch(_ctx: &egui::Context, path: &Path, reveal: bool) -> Result<(), String> {
    use objc2_app_kit::NSWorkspace;
    use objc2_foundation::{NSArray, NSString, NSURL};
    let text = path
        .to_str()
        .ok_or_else(|| "its path is not valid text".to_owned())?;
    let url = NSURL::fileURLWithPath(&NSString::from_str(text));
    let workspace = NSWorkspace::sharedWorkspace();
    if reveal {
        workspace.activateFileViewerSelectingURLs(&NSArray::from_retained_slice(&[url]));
        Ok(())
    } else if workspace.openURL(&url) {
        Ok(())
    } else {
        Err("no app on this Mac opens it".into())
    }
}

#[cfg(all(not(test), not(target_os = "macos")))]
fn launch(ctx: &egui::Context, path: &Path, reveal: bool) -> Result<(), String> {
    if reveal {
        return Err("showing files is only available on macOS".into());
    }
    ctx.open_url(egui::OpenUrl::new_tab(super::images::file_url(path)));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_documents_pictures_and_media_open_and_the_rest_is_revealed() {
        let dir = tempfile::tempdir().unwrap();
        let file = |name: &str| {
            let path = dir.path().join(name);
            std::fs::write(&path, b"x").unwrap();
            path
        };
        for name in [
            "Report.PDF",
            "photo.heic",
            "talk.m4a",
            "clip.mov",
            "data.csv",
            "Plan.docx",
        ] {
            assert_eq!(decide(&file(name)), Opening::Opened, "{name}");
        }
        for name in [
            "install.sh",
            "tool.command",
            "run.py",
            "setup.pkg",
            "Thing.exe",
            "archive.zip",
            "page.html",
            "drawing.svg",
            "README",
            "shortcut.webloc",
            "x.terminal",
            "script.applescript",
            "lib.dylib",
        ] {
            assert_eq!(decide(&file(name)), Opening::Revealed, "{name}");
        }
        // A bundle (an app is a folder) is never opened.
        let app = dir.path().join("Tool.app");
        std::fs::create_dir(&app).unwrap();
        assert_eq!(decide(&app), Opening::Revealed);
        // A folder named like a picture is not opened either.
        let odd = dir.path().join("odd.png");
        std::fs::create_dir(&odd).unwrap();
        assert_eq!(decide(&odd), Opening::Revealed);
        assert!(matches!(
            decide(&dir.path().join("gone.pdf")),
            Opening::Refused(_)
        ));
        #[cfg(unix)]
        {
            let link = dir.path().join("alias.pdf");
            std::os::unix::fs::symlink(file("real.pdf"), &link).unwrap();
            assert!(matches!(decide(&link), Opening::Refused(_)));
        }
    }

    #[test]
    fn opening_records_in_tests_and_explains_a_reveal() {
        let dir = tempfile::tempdir().unwrap();
        let pdf = dir.path().join("a.pdf");
        let script = dir.path().join("b.sh");
        std::fs::write(&pdf, b"%PDF").unwrap();
        std::fs::write(&script, b"echo").unwrap();
        let ctx = egui::Context::default();
        open(&ctx, &pdf);
        assert!(take_notice(&ctx).is_none());
        open(&ctx, &script);
        let notice = take_notice(&ctx).unwrap();
        assert!(notice.contains("shown in Finder"), "{notice}");
        assert_eq!(opened(&ctx), vec![(pdf, false), (script, true)]);
    }
}
