//! Interface type. On macOS the system UI and monospaced faces are read at
//! runtime from the operating system's own font folder, the same faces native
//! apps and web views get for `-apple-system` and `ui-monospace`. Nothing is
//! bundled or copied into the app. egui's built-in fonts stay behind them as
//! fallbacks for missing glyphs, and are used alone when a system face is
//! absent or does not look like a readable font file.
use super::egui;
use egui::{FontData, FontDefinitions, FontFamily};
use std::sync::{Arc, OnceLock};

/// One system face: where it lives and which face of a collection to use.
struct Face {
    name: &'static str,
    path: &'static str,
    index: u32,
}

const SANS: Face = Face {
    name: "system-ui",
    path: "/System/Library/Fonts/SFNS.ttf",
    index: 0,
};
const MONO: Face = Face {
    name: "system-mono",
    path: "/System/Library/Fonts/Menlo.ttc",
    index: 0,
};
/// The system's math face, for typeset formulas (math slice).
const MATH: Face = Face {
    name: "system-math",
    path: "/System/Library/Fonts/Supplemental/STIXTwoMath.otf",
    index: 0,
};
/// A system face with the modifier letters the interface face lacks (the
/// raised and lowered letters ᵃ, ᵀ, ᵢ, ⱼ of the Unicode math reading).
const LETTERS: Face = Face {
    name: "system-letters",
    path: "/System/Library/Fonts/Geneva.ttf",
    index: 0,
};

/// Serif faces for reading (settings slice), tried in order: the system's
/// own serif, then two long-standing macOS faces.
const SERIFS: [Face; 3] = [
    Face {
        name: "system-serif",
        path: "/System/Library/Fonts/NewYork.ttf",
        index: 0,
    },
    Face {
        name: "system-serif",
        path: "/System/Library/Fonts/Supplemental/Charter.ttc",
        index: 0,
    },
    Face {
        name: "system-serif",
        path: "/System/Library/Fonts/Times.ttc",
        index: 0,
    },
];
/// mm-polish: static bold, italic and bold-italic faces. The interface face
/// is a variable font whose weight egui cannot pick, so these lead families
/// of their own (diagram labels use them), each tried in order; the
/// interface faces stay behind them for missing glyphs.
pub(super) const BOLD: &str = "ui-bold";
pub(super) const ITALIC: &str = "ui-italic";
pub(super) const BOLD_ITALIC: &str = "ui-bold-italic";
const STYLED: [(&str, [(&str, u32); 3]); 3] = [
    (
        BOLD,
        [
            ("/System/Library/Fonts/HelveticaNeue.ttc", 1),
            ("/System/Library/Fonts/Helvetica.ttc", 1),
            ("/System/Library/Fonts/Supplemental/Arial Bold.ttf", 0),
        ],
    ),
    (
        ITALIC,
        [
            ("/System/Library/Fonts/HelveticaNeue.ttc", 2),
            ("/System/Library/Fonts/Helvetica.ttc", 2),
            ("/System/Library/Fonts/Supplemental/Arial Italic.ttf", 0),
        ],
    ),
    (
        BOLD_ITALIC,
        [
            ("/System/Library/Fonts/HelveticaNeue.ttc", 3),
            ("/System/Library/Fonts/Helvetica.ttc", 3),
            (
                "/System/Library/Fonts/Supplemental/Arial Bold Italic.ttf",
                0,
            ),
        ],
    ),
];

/// A font file's bytes, read once per process per path (collections give
/// several faces from one read).
fn file_bytes(path: &'static str) -> Option<&'static [u8]> {
    use std::sync::Mutex;
    static FILES: OnceLock<Mutex<Vec<(&'static str, Option<&'static [u8]>)>>> = OnceLock::new();
    let files = FILES.get_or_init(|| Mutex::new(Vec::new()));
    let mut files = files.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((_, b)) = files.iter().find(|(p, _)| *p == path) {
        return *b;
    }
    let bytes = std::fs::read(path)
        .ok()
        .filter(|b| b.len() as u64 <= MAX_FONT_BYTES)
        .map(|b| &*Box::leak(b.into_boxed_slice()));
    files.push((path, bytes));
    bytes
}

/// mm-polish: the static face for a style (`BOLD`, `ITALIC` or
/// `BOLD_ITALIC`): the first candidate that exists and passes `plausible`.
/// `None` off macOS or with `NOTE_LAB_BUILTIN_FONTS` (labels then simulate
/// bold by drawing twice, and italics by slanting).
fn styled_face(name: &str) -> Option<FontData> {
    static PICKED: OnceLock<[Option<(&'static [u8], u32)>; 3]> = OnceLock::new();
    let picked = PICKED.get_or_init(|| {
        let mut out = [None; 3];
        if !cfg!(target_os = "macos") || std::env::var_os("NOTE_LAB_BUILTIN_FONTS").is_some() {
            return out;
        }
        for (slot, (_, candidates)) in out.iter_mut().zip(STYLED.iter()) {
            *slot = candidates.iter().find_map(|&(path, index)| {
                let bytes = file_bytes(path)?;
                plausible(bytes, index).then_some((bytes, index))
            });
        }
        out
    });
    let i = STYLED.iter().position(|(n, _)| *n == name)?;
    let (bytes, index) = picked[i]?;
    let mut data = FontData::from_static(bytes);
    data.index = index;
    Some(data)
}

/// mm-polish: whether a static face for this style was found (diagram
/// labels then use the family of that name).
#[cfg_attr(not(test), allow(dead_code))]
pub(super) fn styled_available(name: &str) -> bool {
    styled_face(name).is_some()
}

/// The font family notes are set in (settings slice). It always exists: the
/// interface faces, led by a serif face when that is chosen and found.
pub(super) const READING: &str = "reading";

/// The whole file, read once per process and shared by every egui context.
fn load(face: &Face, cell: &'static OnceLock<Option<&'static [u8]>>) -> Option<FontData> {
    let bytes = (*cell.get_or_init(|| {
        if !cfg!(target_os = "macos") || std::env::var_os("NOTE_LAB_BUILTIN_FONTS").is_some() {
            return None;
        }
        let bytes = std::fs::read(face.path).ok()?;
        plausible(&bytes, face.index).then(|| &*Box::leak(bytes.into_boxed_slice()))
    }))?;
    let mut data = FontData::from_static(bytes);
    data.index = face.index;
    Some(data)
}

fn be16(b: &[u8], at: usize) -> Option<usize> {
    Some(u16::from_be_bytes(b.get(at..at + 2)?.try_into().ok()?) as usize)
}
fn be32(b: &[u8], at: usize) -> Option<usize> {
    Some(u32::from_be_bytes(b.get(at..at + 4)?.try_into().ok()?) as usize)
}

/// A structural check before egui sees the bytes (egui stops the app on a
/// font it cannot parse): a TrueType/OpenType face, or the requested face of a
/// collection, whose table directory is in bounds and has the tables a font
/// parser requires.
pub(super) fn plausible(bytes: &[u8], index: u32) -> bool {
    let start = if bytes.starts_with(b"ttcf") {
        match be32(bytes, 8) {
            Some(count) if (index as usize) < count => match be32(bytes, 12 + 4 * index as usize) {
                Some(at) => at,
                None => return false,
            },
            _ => return false,
        }
    } else if index == 0 {
        0
    } else {
        return false;
    };
    let Some(tag) = bytes.get(start..start + 4) else {
        return false;
    };
    if !matches!(tag, [0, 1, 0, 0] | b"true" | b"OTTO") {
        return false;
    }
    let Some(tables) = be16(bytes, start + 4) else {
        return false;
    };
    let mut found = [false; 4];
    for i in 0..tables {
        let record = start + 12 + 16 * i;
        let (Some(tag), Some(offset), Some(length)) = (
            bytes.get(record..record + 4),
            be32(bytes, record + 8),
            be32(bytes, record + 12),
        ) else {
            return false;
        };
        if offset
            .checked_add(length)
            .is_none_or(|end| end > bytes.len())
        {
            return false;
        }
        for (slot, name) in [b"head", b"hhea", b"maxp", b"cmap"].iter().enumerate() {
            found[slot] |= tag == *name;
        }
    }
    found.iter().all(|f| *f)
}

/// egui's fonts with the system faces placed first, when they are available.
pub(super) fn definitions() -> FontDefinitions {
    definitions_with(false)
}

/// The serif reading face, read once per process; `None` when no system
/// serif face is present (or fonts are forced to egui's own).
fn serif_face() -> Option<FontData> {
    static SERIF_BYTES: OnceLock<Option<(usize, &'static [u8])>> = OnceLock::new();
    let (which, bytes) = (*SERIF_BYTES.get_or_init(|| {
        if !cfg!(target_os = "macos") || std::env::var_os("NOTE_LAB_BUILTIN_FONTS").is_some() {
            return None;
        }
        SERIFS.iter().enumerate().find_map(|(i, face)| {
            let bytes = std::fs::read(face.path).ok()?;
            plausible(&bytes, face.index).then(|| (i, &*Box::leak(bytes.into_boxed_slice())))
        })
    }))?;
    let mut data = FontData::from_static(bytes);
    data.index = SERIFS[which].index;
    Some(data)
}

/// Whether a serif reading face can be used on this system.
pub(super) fn serif_available() -> bool {
    serif_face().is_some()
}

/// `definitions`, with notes set in the serif reading face when `serif` is
/// chosen and one is found (settings slice).
pub(super) fn definitions_with(serif: bool) -> FontDefinitions {
    static SANS_BYTES: OnceLock<Option<&'static [u8]>> = OnceLock::new();
    static MONO_BYTES: OnceLock<Option<&'static [u8]>> = OnceLock::new();
    let mut fonts = FontDefinitions::default();
    for (face, cell, family) in [
        (&SANS, &SANS_BYTES, FontFamily::Proportional),
        (&MONO, &MONO_BYTES, FontFamily::Monospace),
    ] {
        if let Some(data) = load(face, cell) {
            fonts.font_data.insert(face.name.into(), Arc::new(data));
            fonts
                .families
                .entry(family)
                .or_default()
                .insert(0, face.name.into());
        }
    }
    // Math slice: formulas get their own family, led by the math face with
    // the interface faces behind it for anything it lacks.
    static MATH_BYTES: OnceLock<Option<&'static [u8]>> = OnceLock::new();
    if let Some(data) = load(&MATH, &MATH_BYTES) {
        fonts.font_data.insert(MATH.name.into(), Arc::new(data));
        let mut chain = vec![MATH.name.to_owned()];
        chain.extend(
            fonts
                .families
                .get(&FontFamily::Proportional)
                .cloned()
                .unwrap_or_default(),
        );
        fonts
            .families
            .insert(FontFamily::Name(super::math::FAMILY.into()), chain);
    }
    // Slides slice: faces for the Unicode math reading's glyphs go last in the
    // interface families (before the notes' family copies them).
    unicode_fallbacks(&mut fonts);
    // Shell slice: installed faces chosen in Settings (or a theme file) lead
    // the interface and monospace families; the system faces stay behind.
    CHOSEN.with(|chosen| {
        let chosen = chosen.borrow();
        for (face, family, name) in [
            (&chosen.0, FontFamily::Proportional, "chosen-interface"),
            (&chosen.1, FontFamily::Monospace, "chosen-mono"),
        ] {
            if let Some(data) = face {
                fonts.font_data.insert(name.into(), data.clone());
                fonts
                    .families
                    .entry(family)
                    .or_default()
                    .insert(0, name.into());
            }
        }
    });
    // mm-polish: bold, italic and bold-italic families, each led by its
    // static face with the interface faces behind it.
    let proportional = fonts
        .families
        .get(&FontFamily::Proportional)
        .cloned()
        .unwrap_or_default();
    for (name, _) in STYLED {
        if let Some(data) = styled_face(name) {
            fonts.font_data.insert(name.into(), Arc::new(data));
            let mut chain = vec![name.to_owned()];
            chain.extend(proportional.iter().cloned());
            fonts.families.insert(FontFamily::Name(name.into()), chain);
        }
    }
    // Settings slice: the notes' family, the interface faces unless a serif
    // face leads them.
    let mut reading = fonts
        .families
        .get(&FontFamily::Proportional)
        .cloned()
        .unwrap_or_default();
    if let Some(data) = serif.then(serif_face).flatten() {
        fonts
            .font_data
            .insert(SERIFS[0].name.into(), Arc::new(data));
        reading.insert(0, SERIFS[0].name.into());
    }
    fonts
        .families
        .insert(FontFamily::Name(READING.into()), reading);
    fonts
}

/// Slides slice: the Unicode reading of formulas (subscript and superscript
/// letters such as ᵢ, double-struck capitals, operators) also appears in
/// ordinary text: excerpts, previews, table cells and labels. Faces that
/// have those glyphs go last in both interface families, so they only supply
/// glyphs every earlier face lacks and never change line metrics.
fn unicode_fallbacks(fonts: &mut FontDefinitions) {
    static LETTER_BYTES: OnceLock<Option<&'static [u8]>> = OnceLock::new();
    if let Some(data) = load(&LETTERS, &LETTER_BYTES) {
        fonts.font_data.insert(LETTERS.name.into(), Arc::new(data));
    }
    let both: [(FontFamily, &[&str]); 2] = [
        (FontFamily::Proportional, &[MATH.name, LETTERS.name]),
        // Monospaced text borrows the interface face's lowered letters too.
        (FontFamily::Monospace, &[SANS.name, MATH.name, LETTERS.name]),
    ];
    for (family, faces) in both {
        for &face in faces {
            if !fonts.font_data.contains_key(face) {
                continue;
            }
            let chain = fonts.families.entry(family.clone()).or_default();
            if !chain.iter().any(|f| f == face) {
                chain.push(face.into());
            }
        }
    }
}

// ---------------------------------------------------------------- chosen faces
// Shell slice: an interface and a monospace face chosen among the fonts
// installed on this Mac, read at runtime (never bundled), checked with
// `plausible` before egui sees them.

thread_local! {
    /// (interface, monospace) faces in use on this UI thread.
    static CHOSEN: std::cell::RefCell<(Option<Arc<FontData>>, Option<Arc<FontData>>)> =
        const { std::cell::RefCell::new((None, None)) };
}
/// Folders searched for installed fonts.
pub(super) const FONT_FOLDERS: [&str; 3] = [
    "/System/Library/Fonts",
    "/System/Library/Fonts/Supplemental",
    "/Library/Fonts",
];
/// Largest font file read.
const MAX_FONT_BYTES: u64 = 40 * 1024 * 1024;

/// Installed fonts by name (the file name without its extension), read once.
pub(super) fn installed() -> &'static [(String, std::path::PathBuf)] {
    static LIST: OnceLock<Vec<(String, std::path::PathBuf)>> = OnceLock::new();
    LIST.get_or_init(|| {
        let mut out: Vec<(String, std::path::PathBuf)> = Vec::new();
        if !cfg!(target_os = "macos") {
            return out;
        }
        for folder in FONT_FOLDERS {
            let Ok(entries) = std::fs::read_dir(folder) else {
                continue;
            };
            for entry in entries.flatten().take(2000) {
                let path = entry.path();
                let ext = path
                    .extension()
                    .and_then(|e| e.to_str())
                    .map(str::to_ascii_lowercase);
                if !matches!(ext.as_deref(), Some("ttf" | "otf" | "ttc")) {
                    continue;
                }
                let Some(name) = path.file_stem().and_then(|n| n.to_str()) else {
                    continue;
                };
                if name.starts_with('.') || out.iter().any(|(n, _)| n == name) {
                    continue;
                }
                out.push((name.to_owned(), path));
            }
        }
        out.sort_by_key(|(n, _)| n.to_lowercase());
        out.truncate(1000);
        out
    })
}

/// Read an installed font by name: its first face, when it looks like a
/// font egui can read. `None` for an unknown name or an unreadable file.
pub(super) fn load_installed(name: &str) -> Option<Arc<FontData>> {
    let (_, path) = installed().iter().find(|(n, _)| n == name)?;
    let meta = std::fs::symlink_metadata(path).ok()?;
    if !meta.is_file() || meta.len() > MAX_FONT_BYTES {
        return None;
    }
    let bytes = std::fs::read(path).ok()?;
    plausible(&bytes, 0).then(|| Arc::new(FontData::from_owned(bytes)))
}

/// Use these faces for the interface and code from the next `set_fonts`.
/// Returns whether anything changed.
pub(super) fn set_chosen(interface: Option<Arc<FontData>>, mono: Option<Arc<FontData>>) -> bool {
    CHOSEN.with(|c| {
        let mut c = c.borrow_mut();
        let same = |a: &Option<Arc<FontData>>, b: &Option<Arc<FontData>>| match (a, b) {
            (None, None) => true,
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            _ => false,
        };
        if same(&c.0, &interface) && same(&c.1, &mono) {
            return false;
        }
        *c = (interface, mono);
        true
    })
}

/// Whether the system interface face is in use (for tests and diagnostics).
#[cfg(test)]
pub(super) fn system_face_in_use(fonts: &FontDefinitions) -> bool {
    fonts
        .families
        .get(&FontFamily::Proportional)
        .and_then(|f| f.first())
        .is_some_and(|name| name == SANS.name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_system_face_leads_when_present_and_egui_fonts_remain_as_fallbacks() {
        let fonts = definitions();
        let present = cfg!(target_os = "macos")
            && std::path::Path::new(SANS.path).exists()
            && std::env::var_os("NOTE_LAB_BUILTIN_FONTS").is_none();
        assert_eq!(system_face_in_use(&fonts), present);
        for family in [FontFamily::Proportional, FontFamily::Monospace] {
            assert!(fonts.families[&family].iter().any(|f| f == "Ubuntu-Light"));
        }
    }

    /// mm-polish: static bold and italic faces lead families of their own
    /// when the system has them; with built-in fonts there are none.
    #[test]
    fn static_bold_and_italic_faces_lead_their_own_families_when_present() {
        let fonts = definitions();
        let builtin = std::env::var_os("NOTE_LAB_BUILTIN_FONTS").is_some();
        for (name, candidates) in STYLED {
            let present = cfg!(target_os = "macos")
                && !builtin
                && candidates
                    .iter()
                    .any(|(p, _)| std::path::Path::new(p).exists());
            assert_eq!(styled_available(name), present, "{name}");
            let family = fonts.families.get(&FontFamily::Name(name.into()));
            assert_eq!(family.is_some(), present, "{name}");
            if let Some(chain) = family {
                assert_eq!(chain[0], name);
                // The interface faces stay behind for missing glyphs.
                assert!(chain.iter().any(|f| f == "Ubuntu-Light"));
                assert!(fonts.font_data.contains_key(name));
            }
        }
    }

    /// Every character the Unicode math reading can produce (the script,
    /// double-struck and symbol tables of `desktop_math.rs`), read from the
    /// source so the check follows the tables.
    fn math_reading_chars() -> Vec<char> {
        let source = include_str!("desktop_math.rs");
        let mut out = Vec::new();
        // `'x' => 'ᵢ',` rows of the script and double-struck tables.
        for line in source.lines() {
            if let Some((_, after)) = line.split_once("=> '") {
                out.extend(after.chars().next());
            }
        }
        // `("name", "text", Class::…)` rows of the symbol table.
        let table = source
            .split_once("const SYMBOLS")
            .and_then(|(_, rest)| rest.split_once("\n];"))
            .map(|(table, _)| table)
            .unwrap_or_default();
        for line in table.lines() {
            let mut parts = line.trim().split('"');
            if let (Some("("), Some(_), Some(", "), Some(text)) =
                (parts.next(), parts.next(), parts.next(), parts.next())
            {
                out.extend(text.chars());
            }
        }
        out.retain(|c| !c.is_whitespace());
        out.sort_unstable();
        out.dedup();
        out
    }

    #[test]
    fn every_glyph_of_the_unicode_math_reading_has_a_face_in_interface_text() {
        let chars = math_reading_chars();
        assert!(chars.len() > 120, "{} characters", chars.len());
        assert!(chars.contains(&'ᵢ') && chars.contains(&'ℝ') && chars.contains(&'∑'));
        let present = cfg!(target_os = "macos")
            && std::path::Path::new(MATH.path).exists()
            && std::env::var_os("NOTE_LAB_BUILTIN_FONTS").is_none();
        let fonts = definitions();
        for family in [FontFamily::Proportional, FontFamily::Monospace] {
            // The fallbacks only ever trail the interface faces.
            let chain = &fonts.families[&family];
            assert_eq!(chain.iter().any(|f| f == MATH.name), present);
            for fallback in [MATH.name, LETTERS.name] {
                assert_ne!(chain.first().map(String::as_str), Some(fallback));
                if let Some(at) = chain.iter().position(|f| f == fallback) {
                    assert!(chain[..at].iter().any(|f| f == "Ubuntu-Light"));
                }
            }
        }
        if !present {
            return;
        }
        let ctx = egui::Context::default();
        ctx.set_fonts(fonts);
        let _ = ctx.run(Default::default(), |_| {});
        let missing: String = ctx.fonts(|f| {
            chars
                .iter()
                .filter(|c| {
                    [
                        egui::FontId::proportional(13.0),
                        egui::FontId::monospace(13.0),
                    ]
                    .iter()
                    .any(|font| !f.has_glyph(font, **c))
                })
                .collect()
        });
        assert!(missing.is_empty(), "no face for {missing:?}");
    }

    #[test]
    fn the_reading_family_always_exists_and_leads_with_serif_only_when_chosen() {
        let reading = FontFamily::Name(READING.into());
        let sans = definitions();
        assert_eq!(
            sans.families[&reading],
            sans.families[&FontFamily::Proportional]
        );
        let serif = definitions_with(true);
        if serif_available() {
            assert_eq!(serif.families[&reading][0], "system-serif");
            assert!(serif.font_data.contains_key("system-serif"));
            // The interface keeps its own face.
            assert_ne!(serif.families[&FontFamily::Proportional][0], "system-serif");
        } else {
            assert_eq!(
                serif.families[&reading],
                serif.families[&FontFamily::Proportional]
            );
        }
    }

    #[test]
    fn only_well_formed_font_tables_are_accepted() {
        assert!(!plausible(b"", 0));
        assert!(!plausible(b"not a font file at all", 0));
        // A header that claims a table beyond the end of the file.
        let mut face = vec![0, 1, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0];
        face.extend_from_slice(b"head");
        face.extend_from_slice(&[0, 0, 0, 0, 0, 0, 0, 28, 0, 0, 1, 0]);
        assert!(!plausible(&face, 0));
        // In bounds, but without the other required tables.
        let mut short = face.clone();
        short[27] = 4;
        short.extend_from_slice(&[0; 4]);
        assert!(!plausible(&short, 0));
        // A collection asked for a face it does not have.
        assert!(!plausible(b"ttcf\0\x01\0\0\0\0\0\x01\0\0\0\x10", 3));
        for (path, index) in [
            ("/System/Library/Fonts/SFNS.ttf", 0),
            ("/System/Library/Fonts/Menlo.ttc", 0),
        ] {
            if let Ok(bytes) = std::fs::read(path) {
                assert!(plausible(&bytes, index), "{path}");
            }
        }
    }
}
