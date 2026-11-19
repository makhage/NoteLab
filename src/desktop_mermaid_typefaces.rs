//! fin2: the installed face a diagram's `fontFamily` names (or a family of
//! one kind of label: sequence `actorFontFamily`, C4 `personFontFamily`,
//! use case `usecaseFontFamily`…), read with the PDF slice's font reader.
//! Its advance widths size labels in the SVG and PDF exports (and labels of
//! a per-kind family on screen), so boxes fit the face that draws them; the
//! PDF embeds it when its licence allows (`fsType`), and otherwise keeps
//! the faces it has.
//!
//! Faces are read once (at most 16 files, each bounded in size); a missing,
//! unreadable or damaged file just leaves the current faces in place.
use std::cell::Cell;
use std::path::Path;
use std::sync::{Arc, Mutex, OnceLock};

use super::egui::Vec2;

use super::super::pdf_export::font::{Embedding, Face, Outlines};
use super::{label, FONT};

/// What a CSS font list asks for: the first of its names that is a generic
/// family or an installed face.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Pick {
    /// `sans-serif`, `system-ui`, Helvetica, Arial and friends: the
    /// interface faces.
    Sans,
    /// `monospace`, Menlo, Courier and friends.
    Mono,
    /// An installed face: its name (the file name without extension) and
    /// file.
    Installed(&'static str, &'static Path),
}

/// The names a font list may hold, cleaned (letters, digits, spaces and
/// hyphens) and at most six.
fn names(list: &str) -> Vec<String> {
    list.split(',')
        .map(|n| {
            n.chars()
                .filter(|c| c.is_alphanumeric() || matches!(c, ' ' | '-'))
                .take(60)
                .collect::<String>()
                .trim()
                .to_owned()
        })
        .filter(|n| !n.is_empty())
        .take(6)
        .collect()
}

/// The first name in `list` that is a generic family or an installed face.
pub(crate) fn pick(list: &str) -> Option<Pick> {
    pick_in(list, super::super::fonts::installed())
}

fn pick_in(list: &str, installed: &'static [(String, std::path::PathBuf)]) -> Option<Pick> {
    for name in names(list) {
        let lower = name.to_ascii_lowercase();
        match lower.as_str() {
            "sans-serif" | "system-ui" | "ui-sans-serif" | "-apple-system" | "helvetica"
            | "arial" | "inter" => return Some(Pick::Sans),
            "monospace" | "ui-monospace" | "menlo" | "courier" | "courier new" => {
                return Some(Pick::Mono)
            }
            _ => {}
        }
        let wanted: Vec<&str> = if lower == "serif" || lower == "ui-serif" {
            vec!["Georgia", "Times New Roman", "NewYork", "Times"]
        } else {
            vec![name.as_str()]
        };
        for want in wanted {
            if let Some((stem, path)) = installed.iter().find(|(n, _)| n.eq_ignore_ascii_case(want))
            {
                return Some(Pick::Installed(stem.as_str(), path.as_path()));
            }
        }
    }
    None
}

/// Faces read so far, by file.
type Read = Vec<(&'static Path, Option<Arc<Face>>)>;
fn read() -> &'static Mutex<Read> {
    static READ: OnceLock<Mutex<Read>> = OnceLock::new();
    READ.get_or_init(|| Mutex::new(Vec::new()))
}

/// The first face of an installed font file, parsed once; `None` when it
/// can't be read.
pub(crate) fn face(path: &'static Path) -> Option<Arc<Face>> {
    let mut read = read().lock().unwrap_or_else(|e| e.into_inner());
    if let Some((_, f)) = read.iter().find(|(p, _)| *p == path) {
        return f.clone();
    }
    if read.len() >= 16 {
        return None;
    }
    let face = super::super::pdf_export::font::read_file(path)
        .ok()
        .and_then(|data| Face::parse(data, 0).ok())
        .map(Arc::new);
    read.push((path, face.clone()));
    face
}

/// Whether a PDF may carry `face` (its licence, and outlines it can embed).
pub(crate) fn embeddable(face: &Face) -> bool {
    !matches!(face.embedding(), Embedding::Refused(_))
        && !(face.outlines == Outlines::Cff && face.cid_keyed)
}

thread_local! {
    /// Set while a diagram is laid out for a PDF: only faces it may embed
    /// measure labels (the others are drawn in the PDF's own faces).
    static FOR_PDF: Cell<bool> = const { Cell::new(false) };
}

/// Run `f` laying out for a PDF.
pub(crate) fn for_pdf<T>(f: impl FnOnce() -> T) -> T {
    let before = FOR_PDF.with(|p| p.replace(true));
    let out = f();
    FOR_PDF.with(|p| p.set(before));
    out
}

/// The face labels in `list` are measured with: an installed face, when it
/// can be read (and, for a PDF, embedded); for a monospace family, Menlo
/// (the monospace faces all advance about 0.6 em).
pub(crate) fn measuring_face(list: &str) -> Option<Arc<Face>> {
    let path = match pick(list)? {
        Pick::Installed(_, path) => path,
        Pick::Mono => super::super::fonts::installed()
            .iter()
            .find(|(n, _)| n == "Menlo")
            .map(|(_, p)| p.as_path())?,
        Pick::Sans => return None,
    };
    let pdf = FOR_PDF.with(Cell::get);
    if pdf && std::env::var_os("NOTE_LAB_BUILTIN_FONTS").is_some() {
        return None;
    }
    let face = face(path)?;
    (!pdf || embeddable(&face)).then_some(face)
}

/// The em at size 1 in `face` as the PDF slice sets diagram labels (by the
/// face's ascent minus descent; egui itself sizes faces by their em).
pub(crate) fn egui_em(face: &Face) -> f32 {
    let height = f32::from(face.ascent) - f32::from(face.descent);
    if height > 0.0 {
        f32::from(face.upem) / height
    } else {
        1.0
    }
}

/// Width of one line of plain text in `face`, in ems; a character the face
/// lacks takes about half an em.
pub(crate) fn em_width(face: &Face, line: &str) -> f32 {
    let upem = f32::from(face.upem.max(1));
    line.chars()
        .take(400)
        .map(|c| match face.gid(c) {
            0 if !c.is_whitespace() => 0.55,
            g => f32::from(face.advance(g)) / upem,
        })
        .sum()
}

/// A label's size in `list`'s face, as `measure` would give it at the
/// diagram's size: the face's advance widths across, `measure`'s rows down.
/// Without an installed face, `measure` itself.
pub(crate) fn measure_in(list: &str, text: &str, measure: &dyn Fn(&str) -> Vec2) -> Vec2 {
    let base = measure(text);
    let Some(face) = measuring_face(list) else {
        return base;
    };
    // On screen and in SVG a face is sized by its em; the PDF slice sets
    // labels by ascent minus descent.
    let k = if FOR_PDF.with(Cell::get) {
        egui_em(&face)
    } else {
        1.0
    };
    Vec2::new(width_in(&face, text) * k, base.y)
}

/// The widest line of `text` (formatting marks take no room; an icon about
/// an em) in `face` at the diagram's size, the face sized by its em.
pub(crate) fn width_in(face: &Face, text: &str) -> f32 {
    let em = FONT;
    text.lines()
        .take(200)
        .map(|line| {
            let icons = line.matches(label::ICON).count() as f32;
            em * em_width(face, &label::plain(line)) + icons * label::ICON_EM * FONT
        })
        .fold(0.0, f32::max)
}

/// A font list as written, cleaned; `None` when nothing is left.
pub(crate) fn clean(list: &str) -> Option<String> {
    let clean = names(list).join(", ");
    (!clean.is_empty()).then_some(clean)
}

/// `measure`, in `family` when there is one.
pub(crate) fn in_family<'a>(
    family: Option<&'a str>,
    measure: &'a dyn Fn(&str) -> Vec2,
) -> impl Fn(&str) -> Vec2 + 'a {
    move |t: &str| match family {
        Some(f) => measure_in(f, t, measure),
        None => measure(t),
    }
}

/// Mark the labels from `from` on that read `label` as set in `family`.
pub(crate) fn tag(placed: &mut super::Placed, from: usize, label: &str, family: Option<&str>) {
    let Some(f) = family else { return };
    for i in from..placed.texts.len() {
        if placed.texts[i].text == label {
            placed.text_fonts.push((i, f.to_owned()));
        }
    }
}

/// A per-kind family from the first of `keys` the diagram's config sets.
pub(crate) fn family(keys: &[&str]) -> Option<String> {
    let raw = super::setting_text(keys)?;
    let clean = names(&raw).join(", ");
    (!clean.is_empty()).then_some(clean)
}

/// `measure`, in the family the first of `keys` names (when it names one).
pub(crate) fn measure_for<'a>(
    keys: &'a [&'a str],
    measure: &'a dyn Fn(&str) -> Vec2,
) -> (Option<String>, impl Fn(&str) -> Vec2 + 'a) {
    let fam = family(keys);
    let list = fam.clone();
    (fam, move |t: &str| match &list {
        Some(l) => measure_in(l, t, measure),
        None => measure(t),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn font_lists_pick_a_generic_family_or_an_installed_face() {
        static LIST: OnceLock<Vec<(String, std::path::PathBuf)>> = OnceLock::new();
        let installed = LIST.get_or_init(|| {
            vec![
                ("Georgia".into(), "/nowhere/Georgia.ttf".into()),
                ("Papyrus".into(), "/nowhere/Papyrus.ttc".into()),
            ]
        });
        assert_eq!(
            pick_in("Trebuchet MS, sans-serif", installed),
            Some(Pick::Sans)
        );
        assert_eq!(
            pick_in("'Fira Code', monospace", installed),
            Some(Pick::Mono)
        );
        assert!(matches!(
            pick_in("\"Unknown Face\", papyrus, serif", installed),
            Some(Pick::Installed("Papyrus", _))
        ));
        assert!(matches!(
            pick_in("serif", installed),
            Some(Pick::Installed("Georgia", _))
        ));
        assert_eq!(pick_in("Nothing, Here", installed), None);
        assert_eq!(pick_in("", installed), None);
        // A missing file is no face, and measuring falls back.
        assert!(face(Path::new("/nowhere/at/all.ttf")).is_none());
        let fallback = |t: &str| Vec2::new(t.len() as f32, 13.0);
        assert_eq!(
            measure_in("Nothing", "abc", &fallback),
            Vec2::new(3.0, 13.0)
        );
    }
}
