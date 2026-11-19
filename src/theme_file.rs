//! Shell slice: a notebook's own theme, `.note-lab/theme.json`, laid over
//! Note Lab's built-in tokens. It is Note Lab's original, documented token
//! format (no CSS): colours per appearance, two fonts, two sizes and two
//! corner radii. The file is bounded, every value is checked, unknown or
//! bad values are listed and ignored (never fatal), and contrast that falls
//! below the readable minimum is reported as a warning.
//!
//! ```json
//! {
//!   "format": 1,
//!   "light": { "paper": "#fbf8f1", "ink": "#2b2a28", "accent": "#8a4b00" },
//!   "dark":  { "paper": "#1d1c1a" },
//!   "fonts": { "interface": "Avenir Next", "monospace": "Menlo" },
//!   "sizes": { "text": 17, "interface": 14 },
//!   "radii": { "controls": 4, "windows": 8 }
//! }
//! ```
//!
//! Colours are `#rgb` or `#rrggbb`. Tokens: see `TOKENS`. Fonts name a font
//! file installed in `/System/Library/Fonts` or `/Library/Fonts`. `text` is
//! the note text size in points (12–28), `interface` the interface text
//! size (11–18); radii are 0–16 points.
use crate::settings_shell::parse_hex;
use serde_json::Value;
use std::collections::BTreeMap;

/// Where a notebook's theme lives, inside the notebook.
pub const FILE: &str = ".note-lab/theme.json";
/// Largest theme file read.
pub const MAX_BYTES: u64 = 64 * 1024;
/// Problems listed, at most.
const MAX_PROBLEMS: usize = 20;

/// Colour tokens a theme may set: (name in the file, what it colours).
pub const TOKENS: [(&str, &str); 12] = [
    ("paper", "The page notes are written on"),
    ("desk", "Toolbar, sidebar and status bar"),
    ("rail", "The Connections rail"),
    ("surface", "Dialogs, fields and cards"),
    ("ink", "Main text"),
    ("muted", "Secondary text"),
    ("rule", "Dividing lines"),
    ("accent", "Links, marks and buttons"),
    ("selection", "Selected rows"),
    ("code", "Code background"),
    ("highlight", "Highlighted text background"),
    ("danger", "Errors"),
];

/// A checked theme. Missing values keep the built-in look.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Theme {
    /// Token → colour, for the light and the dark appearance.
    pub light: BTreeMap<String, [u8; 3]>,
    pub dark: BTreeMap<String, [u8; 3]>,
    pub interface_font: Option<String>,
    pub mono_font: Option<String>,
    pub text_size: Option<f32>,
    pub interface_size: Option<f32>,
    pub control_radius: Option<u8>,
    pub window_radius: Option<u8>,
}
impl Theme {
    pub fn is_empty(&self) -> bool {
        *self == Theme::default()
    }
    pub fn color(&self, token: &str, dark: bool) -> Option<[u8; 3]> {
        if dark { &self.dark } else { &self.light }
            .get(token)
            .copied()
    }
}

/// A theme read from its file, with what was ignored and why.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Loaded {
    pub theme: Theme,
    pub problems: Vec<String>,
}

fn font_name(text: &str) -> bool {
    !text.trim().is_empty()
        && text.chars().count() <= 120
        && !text.contains(['/', '\\', ':', '\0'])
        && !text.contains("..")
        && !text.chars().any(char::is_control)
}

/// Read a theme file's text. Only a file that is not a JSON object (or is a
/// newer format) is refused; any other problem is listed and skipped.
pub fn parse(text: &str) -> Result<Loaded, String> {
    if text.len() as u64 > MAX_BYTES {
        return Err(format!("The theme file is over {} KiB.", MAX_BYTES / 1024));
    }
    let value: Value =
        serde_json::from_str(text).map_err(|e| format!("The theme file is not valid JSON: {e}"))?;
    let Value::Object(root) = value else {
        return Err("The theme file must hold one JSON object.".into());
    };
    let mut out = Loaded::default();
    let mut problem = |p: String| {
        if out.problems.len() < MAX_PROBLEMS {
            out.problems.push(p);
        }
    };
    let mut theme = Theme::default();
    for (key, value) in &root {
        match key.as_str() {
            "format" => match value.as_u64() {
                Some(1) => {}
                Some(n) if n > 1 => {
                    return Err(format!(
                        "The theme file uses format {n}, newer than this Note Lab reads."
                    ))
                }
                _ => problem("format should be 1.".into()),
            },
            "light" | "dark" => {
                let Value::Object(colors) = value else {
                    problem(format!("{key} should hold colours by name."));
                    continue;
                };
                let target = if key == "light" {
                    &mut theme.light
                } else {
                    &mut theme.dark
                };
                for (token, color) in colors {
                    if !TOKENS.iter().any(|(t, _)| t == token) {
                        problem(format!("{key}.{token} is not a theme colour; ignored."));
                        continue;
                    }
                    match color.as_str().and_then(parse_hex) {
                        Some(rgb) => {
                            target.insert(token.clone(), rgb);
                        }
                        None => problem(format!(
                            "{key}.{token} should be a colour like #3355cc; ignored."
                        )),
                    }
                }
            }
            "fonts" => {
                let Value::Object(fonts) = value else {
                    problem("fonts should hold interface and monospace.".into());
                    continue;
                };
                for (k, v) in fonts {
                    let slot = match k.as_str() {
                        "interface" => &mut theme.interface_font,
                        "monospace" => &mut theme.mono_font,
                        _ => {
                            problem(format!("fonts.{k} is not known; ignored."));
                            continue;
                        }
                    };
                    match v.as_str().filter(|s| font_name(s)) {
                        Some(name) => *slot = Some(name.trim().to_owned()),
                        None => problem(format!("fonts.{k} should be a font's name; ignored.")),
                    }
                }
            }
            "sizes" => {
                let Value::Object(sizes) = value else {
                    problem("sizes should hold text and interface.".into());
                    continue;
                };
                for (k, v) in sizes {
                    let (slot, low, high) = match k.as_str() {
                        "text" => (&mut theme.text_size, 12.0, 28.0),
                        "interface" => (&mut theme.interface_size, 11.0, 18.0),
                        _ => {
                            problem(format!("sizes.{k} is not known; ignored."));
                            continue;
                        }
                    };
                    match v.as_f64().map(|f| f as f32) {
                        Some(size) if size.is_finite() && (low..=high).contains(&size) => {
                            *slot = Some(size)
                        }
                        _ => problem(format!(
                            "sizes.{k} should be a number from {low} to {high}; ignored."
                        )),
                    }
                }
            }
            "radii" => {
                let Value::Object(radii) = value else {
                    problem("radii should hold controls and windows.".into());
                    continue;
                };
                for (k, v) in radii {
                    let slot = match k.as_str() {
                        "controls" => &mut theme.control_radius,
                        "windows" => &mut theme.window_radius,
                        _ => {
                            problem(format!("radii.{k} is not known; ignored."));
                            continue;
                        }
                    };
                    match v.as_u64().filter(|r| *r <= 16) {
                        Some(r) => *slot = Some(r as u8),
                        None => {
                            problem(format!("radii.{k} should be a whole number from 0 to 16."))
                        }
                    }
                }
            }
            other => problem(format!("{other} is not part of the theme format; ignored.")),
        }
    }
    out.theme = theme;
    Ok(out)
}

/// WCAG relative luminance of an sRGB colour.
pub fn luminance(rgb: [u8; 3]) -> f32 {
    let channel = |c: u8| {
        let c = f32::from(c) / 255.0;
        if c <= 0.03928 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * channel(rgb[0]) + 0.7152 * channel(rgb[1]) + 0.0722 * channel(rgb[2])
}

/// WCAG contrast ratio of two colours (1 to 21).
pub fn contrast(a: [u8; 3], b: [u8; 3]) -> f32 {
    let (la, lb) = (luminance(a), luminance(b));
    let (hi, lo) = if la > lb { (la, lb) } else { (lb, la) };
    (hi + 0.05) / (lo + 0.05)
}

/// Readable minimum for text.
pub const MIN_CONTRAST: f32 = 4.5;

/// Text-on-ground pairs whose contrast falls below 4.5:1, with this theme
/// over the built-in colours (`base(token, dark)`).
pub fn warnings(theme: &Theme, base: &dyn Fn(&str, bool) -> [u8; 3]) -> Vec<String> {
    let mut out = Vec::new();
    for dark in [false, true] {
        let get = |t: &str| theme.color(t, dark).unwrap_or_else(|| base(t, dark));
        let mode = if dark { "dark" } else { "light" };
        for (text, ground) in [
            ("ink", "paper"),
            ("ink", "desk"),
            ("muted", "paper"),
            ("muted", "desk"),
            ("accent", "paper"),
            ("ink", "surface"),
            ("ink", "code"),
        ] {
            // Only pairs the theme touches are its doing.
            if theme.color(text, dark).is_none() && theme.color(ground, dark).is_none() {
                continue;
            }
            let ratio = contrast(get(text), get(ground));
            if ratio < MIN_CONTRAST {
                out.push(format!(
                    "{mode}: {text} on {ground} is {ratio:.1}:1, below the readable {MIN_CONTRAST}:1."
                ));
            }
        }
    }
    out
}

fn mix(a: [u8; 3], b: [u8; 3], t: f32) -> [u8; 3] {
    let m = |x: u8, y: u8| (f32::from(x) * (1.0 - t) + f32::from(y) * t).round() as u8;
    [m(a[0], b[0]), m(a[1], b[1]), m(a[2], b[2])]
}

/// Move `c` toward black (or white) until it reaches `ratio` against `ground`.
fn until_readable(c: [u8; 3], ground: [u8; 3], ratio: f32, toward: [u8; 3]) -> [u8; 3] {
    let mut out = c;
    for step in 0..=20 {
        out = mix(c, toward, step as f32 / 20.0);
        if contrast(out, ground) >= ratio {
            break;
        }
    }
    out
}

/// One accent's colours, (light, dark) for each role.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AccentColors {
    pub text: [[u8; 3]; 2],
    pub selected: [[u8; 3]; 2],
    pub fill: [[u8; 3]; 2],
    pub hover: [[u8; 3]; 2],
    pub down: [[u8; 3]; 2],
    pub bullet: [[u8; 3]; 2],
}

/// A whole accent from one chosen colour per appearance, kept readable:
/// accent text reaches 4.5:1 on the paper and desk, and white text on the
/// button fill reaches 4.5:1. `grounds` are (paper, desk) per appearance.
pub fn derive_accent(chosen: [[u8; 3]; 2], grounds: [[[u8; 3]; 2]; 2]) -> AccentColors {
    const BLACK: [u8; 3] = [0, 0, 0];
    const WHITE: [u8; 3] = [255, 255, 255];
    let mut a = AccentColors {
        text: [[0; 3]; 2],
        selected: [[0; 3]; 2],
        fill: [[0; 3]; 2],
        hover: [[0; 3]; 2],
        down: [[0; 3]; 2],
        bullet: [[0; 3]; 2],
    };
    for (i, toward) in [(0, BLACK), (1, WHITE)] {
        let [paper, desk] = grounds[i];
        // Readable on the darker (light mode) or lighter (dark mode) ground.
        let ground = if (luminance(paper) < luminance(desk)) == (i == 0) {
            paper
        } else {
            desk
        };
        let text = until_readable(chosen[i], ground, MIN_CONTRAST, toward);
        let text = until_readable(text, paper, MIN_CONTRAST, toward);
        let fill = until_readable(chosen[i], WHITE, MIN_CONTRAST, BLACK);
        a.text[i] = text;
        a.fill[i] = fill;
        a.hover[i] = mix(fill, BLACK, 0.1);
        a.down[i] = mix(fill, BLACK, 0.2);
        a.selected[i] = mix(paper, chosen[i], if i == 0 { 0.16 } else { 0.32 });
        a.bullet[i] = mix(text, paper, 0.25);
    }
    a
}

#[cfg(test)]
mod tests {
    use super::*;

    fn base(token: &str, dark: bool) -> [u8; 3] {
        match (token, dark) {
            ("paper", false) => [251, 252, 254],
            ("paper", true) => [30, 32, 37],
            ("desk", false) => [237, 241, 246],
            ("desk", true) => [23, 25, 29],
            ("ink", false) => [26, 42, 63],
            ("ink", true) => [221, 225, 232],
            ("surface", false) => [255, 255, 255],
            ("surface", true) => [38, 41, 48],
            ("code", false) => [236, 240, 246],
            ("code", true) => [44, 48, 56],
            (_, false) => [88, 104, 125],
            (_, true) => [148, 157, 172],
        }
    }

    #[test]
    fn a_theme_file_reads_its_tokens_fonts_sizes_and_radii() {
        let loaded = parse(
            r##"{"format":1,
                "light":{"paper":"#fbf8f1","ink":"#222","accent":"#8a4b00"},
                "dark":{"paper":"#1d1c1a"},
                "fonts":{"interface":"Avenir Next","monospace":"Menlo"},
                "sizes":{"text":17,"interface":14},
                "radii":{"controls":4,"windows":8}}"##,
        )
        .unwrap();
        assert!(loaded.problems.is_empty(), "{:?}", loaded.problems);
        let t = &loaded.theme;
        assert_eq!(t.color("paper", false), Some([0xfb, 0xf8, 0xf1]));
        assert_eq!(t.color("ink", false), Some([0x22, 0x22, 0x22]));
        assert_eq!(t.color("paper", true), Some([0x1d, 0x1c, 0x1a]));
        assert_eq!(t.color("ink", true), None);
        assert_eq!(t.interface_font.as_deref(), Some("Avenir Next"));
        assert_eq!((t.text_size, t.interface_size), (Some(17.0), Some(14.0)));
        assert_eq!((t.control_radius, t.window_radius), (Some(4), Some(8)));
    }

    #[test]
    fn bad_values_are_listed_and_ignored_and_bad_files_refused() {
        let loaded = parse(
            r##"{"light":{"paper":"red","glow":"#fff","ink":"#000"},
                "fonts":{"interface":"../../etc/x","serif":"Times"},
                "sizes":{"text":400,"interface":"big"},
                "radii":{"controls":-1,"windows":99},
                "script":"alert(1)"}"##,
        )
        .unwrap();
        assert_eq!(loaded.theme.light.len(), 1, "only ink is kept");
        assert!(loaded.theme.interface_font.is_none());
        assert!(loaded.theme.text_size.is_none() && loaded.theme.control_radius.is_none());
        let text = loaded.problems.join("\n");
        for word in [
            "light.paper",
            "glow",
            "fonts.interface",
            "serif",
            "sizes.text",
            "radii.windows",
            "script",
        ] {
            assert!(text.contains(word), "{word}: {text}");
        }
        assert!(parse("[]").is_err());
        assert!(parse("{not json").is_err());
        assert!(parse(r#"{"format":2}"#).unwrap_err().contains("newer"));
        assert!(parse(&format!("{{\"x\":\"{}\"}}", "a".repeat(MAX_BYTES as usize))).is_err());
        // Problems stay bounded.
        let many: String = (0..100).map(|i| format!("\"k{i}\":1,")).collect();
        let loaded = parse(&format!("{{{many}\"format\":1}}")).unwrap();
        assert_eq!(loaded.problems.len(), MAX_PROBLEMS);
    }

    #[test]
    fn low_contrast_is_warned_about() {
        assert!((contrast([0, 0, 0], [255, 255, 255]) - 21.0).abs() < 0.01);
        assert!((contrast([10, 20, 30], [10, 20, 30]) - 1.0).abs() < 0.001);
        let fine = parse(r##"{"light":{"paper":"#fbf8f1","ink":"#202020"}}"##).unwrap();
        assert!(warnings(&fine.theme, &base).is_empty());
        let pale = parse(r##"{"light":{"ink":"#c8c8c8"},"dark":{"paper":"#9a9a9a"}}"##).unwrap();
        let found = warnings(&pale.theme, &base);
        assert!(
            found.iter().any(|w| w.starts_with("light: ink on paper")),
            "{found:?}"
        );
        assert!(
            found.iter().any(|w| w.starts_with("dark: ink on paper")),
            "{found:?}"
        );
        // Untouched pairs are not reported.
        assert!(warnings(&Theme::default(), &base).is_empty());
    }

    #[test]
    fn a_derived_accent_stays_readable() {
        let grounds = [
            [[251, 252, 254], [237, 241, 246]],
            [[30, 32, 37], [23, 25, 29]],
        ];
        for chosen in [
            [255, 230, 0],
            [0, 0, 255],
            [128, 128, 128],
            [255, 255, 255],
            [0, 0, 0],
        ] {
            let a = derive_accent([chosen, chosen], grounds);
            for i in 0..2 {
                for ground in grounds[i] {
                    assert!(
                        contrast(a.text[i], ground) >= MIN_CONTRAST - 0.05,
                        "{chosen:?} {i}"
                    );
                }
                assert!(contrast(a.fill[i], [255, 255, 255]) >= MIN_CONTRAST - 0.05);
            }
        }
    }
}
