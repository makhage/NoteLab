//! Rich labels (mm-polish): Markdown strings (`"`**bold** _italic_`"`),
//! `<b>`, `<i>`, `<strong>`, `<em>` and `<br>` tags, entity codes (`#quot;`,
//! `#9829;`, `&amp;`) and `fa:fa-…` icons. `clean_label` reads them once
//! into plain text with a few private-use marks: a bold toggle, an italic
//! toggle and an icon's name between two marks. Every measurer and renderer
//! understands the marks, so every diagram type gets formatting through the
//! shared helpers; a label without marks is plain text, exactly as before.
//!
//! Also here: Helvetica's advance widths (the metric-compatible family that
//! exported SVG names), so exported labels fit their boxes in a browser.
use super::egui::Vec2;

/// Toggles bold.
pub(crate) const BOLD: char = '\u{E000}';
/// Toggles italics.
pub(crate) const ITALIC: char = '\u{E001}';
/// Starts an icon's name; `END` ends it.
pub(crate) const ICON: char = '\u{E002}';
pub(crate) const END: char = '\u{E003}';
/// An icon's width, in ems.
pub(crate) const ICON_EM: f32 = 1.2;
/// Markdown strings wrap at about this many characters.
pub(crate) const MARKDOWN_WRAP: usize = 28;

pub(crate) fn is_mark(c: char) -> bool {
    ('\u{E000}'..='\u{E003}').contains(&c)
}
pub(crate) fn has_marks(text: &str) -> bool {
    text.chars().any(is_mark)
}

/// The text without marks; icons become nothing (`with_icons`: their name).
pub(crate) fn plain_with(text: &str, with_icons: bool) -> String {
    if !has_marks(text) {
        return text.to_owned();
    }
    let mut out = String::with_capacity(text.len());
    let mut in_icon = false;
    for c in text.chars() {
        match c {
            ICON => in_icon = true,
            END => in_icon = false,
            BOLD | ITALIC => {}
            c if in_icon => {
                if with_icons {
                    out.push(c);
                }
            }
            c => out.push(c),
        }
    }
    out
}
/// The text a reader sees, without marks or icons.
pub(crate) fn plain(text: &str) -> String {
    plain_with(text, false).trim().to_owned()
}

/// A label marked bold all through (to measure text drawn `strong` in the
/// face that draws it).
pub(crate) fn bold(text: &str) -> String {
    if text.is_empty() {
        return String::new();
    }
    let mut out = String::with_capacity(text.len() + 6);
    out.push(BOLD);
    out.push_str(text);
    out.push(BOLD);
    out
}

/// How many characters a word takes when wrapping (an icon counts as two).
pub(crate) fn visible_len(word: &str) -> usize {
    let mut n = 0;
    let mut in_icon = false;
    for c in word.chars() {
        match c {
            ICON => {
                in_icon = true;
                n += 2;
            }
            END => in_icon = false,
            BOLD | ITALIC => {}
            _ if in_icon => {}
            _ => n += 1,
        }
    }
    n
}

/// A stretch of one style, or an icon (`icon`: `text` is its name).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Run {
    pub text: String,
    pub bold: bool,
    pub italic: bool,
    pub icon: bool,
}

/// A label's lines, each as runs; styles carry over line breaks. Bounded
/// by the label's own (already bounded) length.
pub(crate) fn lines(text: &str) -> Vec<Vec<Run>> {
    let (mut bold, mut italic) = (false, false);
    let mut out = Vec::new();
    for line in text.split('\n') {
        let mut runs: Vec<Run> = Vec::new();
        let mut cur = String::new();
        let mut icon: Option<String> = None;
        let flush = |cur: &mut String, runs: &mut Vec<Run>, bold: bool, italic: bool| {
            if !cur.is_empty() {
                runs.push(Run {
                    text: std::mem::take(cur),
                    bold,
                    italic,
                    icon: false,
                });
            }
        };
        for c in line.chars() {
            if let Some(name) = icon.as_mut() {
                if c == END {
                    runs.push(Run {
                        text: icon.take().unwrap_or_default(),
                        bold,
                        italic,
                        icon: true,
                    });
                } else if !is_mark(c) && name.len() < 40 {
                    name.push(c);
                }
                continue;
            }
            match c {
                BOLD => {
                    flush(&mut cur, &mut runs, bold, italic);
                    bold = !bold;
                }
                ITALIC => {
                    flush(&mut cur, &mut runs, bold, italic);
                    italic = !italic;
                }
                ICON => {
                    flush(&mut cur, &mut runs, bold, italic);
                    icon = Some(String::new());
                }
                END => {}
                c => cur.push(c),
            }
        }
        if let Some(name) = icon.take() {
            runs.push(Run {
                text: name,
                bold,
                italic,
                icon: true,
            });
        }
        flush(&mut cur, &mut runs, bold, italic);
        out.push(runs);
    }
    out
}

/// A label's size: `width` measures a plain run (bold or not) at `size`
/// times the diagram font, `row` is a line's height.
pub(crate) fn measure_with(
    text: &str,
    size: f32,
    row: f32,
    width: &dyn Fn(&str, bool) -> f32,
) -> Vec2 {
    let all = lines(text);
    let widest = all
        .iter()
        .map(|l| line_width(l, size, width))
        .fold(0.0, f32::max);
    Vec2::new(widest, row * all.len().max(1) as f32)
}
/// One line's width.
pub(crate) fn line_width(runs: &[Run], size: f32, width: &dyn Fn(&str, bool) -> f32) -> f32 {
    runs.iter()
        .map(|r| {
            if r.icon {
                ICON_EM * super::FONT * size
            } else {
                width(&r.text, r.bold)
            }
        })
        .sum()
}

// ---------------------------------------------------------------- reading

/// Entity names Mermaid labels use most (`#name;` or `&name;`).
const ENTITIES: [(&str, char); 72] = [
    ("quot", '"'),
    ("amp", '&'),
    ("lt", '<'),
    ("gt", '>'),
    ("apos", '\''),
    ("nbsp", '\u{a0}'),
    ("copy", '©'),
    ("reg", '®'),
    ("trade", '™'),
    ("hearts", '♥'),
    ("spades", '♠'),
    ("clubs", '♣'),
    ("diams", '♦'),
    ("infin", '∞'),
    ("deg", '°'),
    ("plusmn", '±'),
    ("times", '×'),
    ("divide", '÷'),
    ("larr", '←'),
    ("rarr", '→'),
    ("uarr", '↑'),
    ("darr", '↓'),
    ("harr", '↔'),
    ("lArr", '⇐'),
    ("rArr", '⇒'),
    ("hArr", '⇔'),
    ("ne", '≠'),
    ("le", '≤'),
    ("ge", '≥'),
    ("asymp", '≈'),
    ("sum", '∑'),
    ("prod", '∏'),
    ("radic", '√'),
    ("part", '∂'),
    ("nabla", '∇'),
    ("isin", '∈'),
    ("notin", '∉'),
    ("cap", '∩'),
    ("cup", '∪'),
    ("and", '∧'),
    ("or", '∨'),
    ("not", '¬'),
    ("forall", '∀'),
    ("exist", '∃'),
    ("empty", '∅'),
    ("micro", 'µ'),
    ("para", '¶'),
    ("sect", '§'),
    ("middot", '·'),
    ("bull", '•'),
    ("hellip", '…'),
    ("ndash", '–'),
    ("mdash", '—'),
    ("lsquo", '‘'),
    ("rsquo", '’'),
    ("ldquo", '“'),
    ("rdquo", '”'),
    ("laquo", '«'),
    ("raquo", '»'),
    ("euro", '€'),
    ("pound", '£'),
    ("yen", '¥'),
    ("cent", '¢'),
    ("check", '✓'),
    ("star", '☆'),
    ("starf", '★'),
    ("alpha", 'α'),
    ("beta", 'β'),
    ("gamma", 'γ'),
    ("delta", 'δ'),
    ("lambda", 'λ'),
    ("pi", 'π'),
];

/// The character an entity body names: `quot`, `9829`, `#9829`, `#x2665`.
fn entity(body: &str) -> Option<char> {
    let code = if let Some(hex) = body.strip_prefix("#x").or_else(|| body.strip_prefix("#X")) {
        u32::from_str_radix(hex, 16).ok()
    } else if let Some(dec) = body.strip_prefix('#') {
        dec.parse::<u32>().ok()
    } else if body.bytes().all(|b| b.is_ascii_digit()) {
        body.parse::<u32>().ok()
    } else {
        return ENTITIES.iter().find(|(n, _)| *n == body).map(|(_, c)| *c);
    };
    let c = char::from_u32(code?)?;
    // Never a control character or one of the label marks.
    (!c.is_control() && !is_mark(c) && !('\u{E000}'..='\u{F8FF}').contains(&c)).then_some(c)
}

/// `#quot;`, `#9829;`, `&amp;`, `&#9829;`, `&#x2665;` as characters.
pub(crate) fn entities(text: &str) -> String {
    if !text.contains(['#', '&']) || !text.contains(';') {
        return text.to_owned();
    }
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(i) = rest.find(['#', '&']) {
        out.push_str(&rest[..i]);
        let tail = &rest[i..];
        let lead = &tail[..1];
        let body_end = tail[1..]
            .char_indices()
            .take(12)
            .find(|(_, c)| !(c.is_ascii_alphanumeric() || *c == '#'))
            .map(|(k, c)| (k + 1, c));
        match body_end {
            Some((end, ';')) if end > 1 => {
                let body = &tail[1..end];
                if let Some(c) = entity(body) {
                    out.push(c);
                    rest = &tail[end + 1..];
                    continue;
                }
                out.push_str(lead);
                rest = &tail[1..];
            }
            _ => {
                out.push_str(lead);
                rest = &tail[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// `<br>` as a line break, `<b>`/`<strong>` and `<i>`/`<em>` (and their
/// closers) as marks. Other tags stay as written text.
pub(crate) fn tags(text: &str) -> String {
    if !text.contains('<') {
        return text.to_owned();
    }
    const TAGS: [(&str, Option<char>); 15] = [
        ("<br>", None),
        ("<br/>", None),
        ("<br />", None),
        ("<b>", Some(BOLD)),
        ("</b>", Some(BOLD)),
        ("<strong>", Some(BOLD)),
        ("</strong>", Some(BOLD)),
        ("<i>", Some(ITALIC)),
        ("</i>", Some(ITALIC)),
        ("<em>", Some(ITALIC)),
        ("</em>", Some(ITALIC)),
        ("</br>", None),
        ("<u>", Some('\0')),
        ("</u>", Some('\0')),
        ("<wbr>", Some('\0')),
    ];
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    'outer: while let Some(i) = rest.find('<') {
        out.push_str(&rest[..i]);
        let tail = &rest[i..];
        let lower = tail.get(..10).unwrap_or(tail).to_ascii_lowercase();
        for (tag, mark) in TAGS {
            if lower.starts_with(tag) {
                match mark {
                    None => out.push('\n'),
                    Some('\0') => {}
                    Some(m) => out.push(m),
                }
                rest = &tail[tag.len()..];
                continue 'outer;
            }
        }
        out.push('<');
        rest = &tail[1..];
    }
    out.push_str(rest);
    out
}

/// fin-polish: only `<br>` read (`htmlLabels: false`); other tags stay as
/// written text.
pub(crate) fn breaks(text: &str) -> String {
    if !text.contains('<') {
        return text.to_owned();
    }
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    'outer: while let Some(i) = rest.find('<') {
        out.push_str(&rest[..i]);
        let tail = &rest[i..];
        let lower = tail.get(..6).unwrap_or(tail).to_ascii_lowercase();
        for tag in ["<br />", "<br/>", "<br>"] {
            if lower.starts_with(tag) {
                out.push('\n');
                rest = &tail[tag.len()..];
                continue 'outer;
            }
        }
        out.push('<');
        rest = &tail[1..];
    }
    out.push_str(rest);
    out
}

/// A Markdown string's text: `**bold**`/`__bold__` and `*italic*`/
/// `_italic_` as marks; `<br>` still breaks a line.
pub(crate) fn markdown(text: &str) -> String {
    let text = tags(text);
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len() + 8);
    let mut i = 0;
    let word = |c: Option<&char>| c.is_some_and(|c| c.is_alphanumeric());
    let space = |c: Option<&char>| c.is_none_or(|c| c.is_whitespace());
    let (mut bold, mut italic) = (false, false);
    while i < chars.len() {
        let c = chars[i];
        let prev = i.checked_sub(1).and_then(|k| chars.get(k));
        if (c == '*' || c == '_') && chars.get(i + 1) == Some(&c) {
            // Opens before a word, closes after one.
            let ok = if bold {
                !space(prev)
            } else {
                !space(chars.get(i + 2))
            };
            if ok {
                out.push(BOLD);
                bold = !bold;
                i += 2;
                continue;
            }
        }
        if c == '*' || c == '_' {
            // `_` inside a word (`snake_case`) is a character, and so is a
            // lone `*` between spaces.
            let inner = c == '_' && word(prev) && word(chars.get(i + 1));
            let ok = if italic {
                !space(prev)
            } else {
                !space(chars.get(i + 1))
            };
            if !inner && ok {
                out.push(ITALIC);
                italic = !italic;
                i += 1;
                continue;
            }
        }
        if c == '\\' && matches!(chars.get(i + 1), Some('*' | '_')) {
            out.push(chars[i + 1]);
            i += 2;
            continue;
        }
        out.push(c);
        i += 1;
    }
    out
}

/// `fa:fa-user`, `fab:fa-github`, `fas:fa-house` … as icon marks.
pub(crate) fn icons(text: &str) -> String {
    if !text.contains(":fa-") {
        return text.to_owned();
    }
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(i) = rest.find(":fa-") {
        // The prefix: `fa`, `fab`, `fas`, `far`, `fal`, `fad`, `fak`.
        let before = &rest[..i];
        let start = before
            .char_indices()
            .rev()
            .take_while(|(_, c)| c.is_ascii_alphabetic())
            .last()
            .map_or(i, |(k, _)| k);
        let prefix = &before[start..];
        let known = matches!(prefix, "fa" | "fab" | "fas" | "far" | "fal" | "fad" | "fak");
        if !known {
            out.push_str(&rest[..i + 4]);
            rest = &rest[i + 4..];
            continue;
        }
        out.push_str(&before[..start]);
        let after = &rest[i + 4..];
        let len = after
            .char_indices()
            .find(|(_, c)| !(c.is_ascii_alphanumeric() || *c == '-'))
            .map_or(after.len(), |(k, _)| k);
        let name = &after[..len.min(40)];
        out.push(ICON);
        out.push_str(name);
        out.push(END);
        rest = &after[len..];
    }
    out.push_str(rest);
    out
}

/// Wrap each line of a label at about `max` visible characters.
pub(crate) fn wrap_lines(text: &str, max: usize) -> String {
    let mut out = String::with_capacity(text.len() + 8);
    for (i, line) in text.split('\n').enumerate() {
        if i > 0 {
            out.push('\n');
        }
        let mut n = 0usize;
        for (k, w) in line.split(' ').filter(|w| !w.is_empty()).enumerate() {
            let len = visible_len(w);
            if k > 0 && n + 1 + len > max && n > 0 {
                out.push('\n');
                n = 0;
            } else if k > 0 {
                out.push(' ');
                n += 1;
            }
            out.push_str(w);
            n += len;
        }
    }
    out
}

/// Cut a label to `max` characters without leaving half an icon.
pub(crate) fn cut(text: String, max: usize) -> String {
    if text.chars().count() <= max {
        return text;
    }
    let mut out: String = text.chars().take(max).collect();
    if let (Some(open), close) = (out.rfind(ICON), out.rfind(END)) {
        if close.is_none_or(|c| c < open) {
            out.truncate(open);
        }
    }
    out
}

// ---------------------------------------------------------------- metrics

/// Helvetica's advances (Arial and Liberation Sans share them), in
/// thousandths of an em, for the printable ASCII characters.
const REGULAR: [u16; 95] = [
    278, 278, 355, 556, 556, 889, 667, 191, 333, 333, 389, 584, 278, 333, 278,
    278, // ' '…'/'
    556, 556, 556, 556, 556, 556, 556, 556, 556, 556, // digits
    278, 278, 584, 584, 584, 556, 1015, // ':'…'@'
    667, 667, 722, 722, 667, 611, 778, 722, 278, 500, 667, 556, 833, // A…M
    722, 778, 667, 778, 722, 667, 611, 722, 667, 944, 667, 667, 611, // N…Z
    278, 278, 278, 469, 556, 333, // '['…'`'
    556, 556, 500, 556, 556, 278, 556, 556, 222, 222, 500, 222, 833, // a…m
    556, 556, 556, 556, 333, 500, 278, 556, 500, 722, 500, 500, 500, // n…z
    334, 260, 334, 584, // '{'…'~'
];
const BOLD_W: [u16; 95] = [
    278, 333, 474, 556, 556, 889, 722, 238, 333, 333, 389, 584, 278, 333, 278, 278, //
    556, 556, 556, 556, 556, 556, 556, 556, 556, 556, //
    333, 333, 584, 584, 584, 611, 975, //
    722, 722, 722, 722, 667, 611, 778, 722, 278, 556, 722, 611, 833, //
    722, 778, 667, 778, 722, 667, 611, 722, 667, 944, 667, 667, 611, //
    333, 278, 333, 584, 556, 333, //
    556, 611, 556, 611, 556, 333, 611, 611, 278, 278, 556, 278, 889, //
    611, 611, 611, 611, 389, 556, 333, 611, 556, 778, 556, 556, 500, //
    389, 280, 389, 584,
];

/// One character's advance in ems.
fn advance(c: char, bold: bool) -> f32 {
    let table = if bold { &BOLD_W } else { &REGULAR };
    match c as u32 {
        32..=126 => f32::from(table[(c as u32 - 32) as usize]) / 1000.0,
        0xA0 => 0.278,
        // Wide scripts and symbols.
        0x1100..=0x115F | 0x2E80..=0xA4CF | 0xAC00..=0xD7A3 | 0xF900..=0xFAFF | 0xFF00..=0xFF60 => {
            1.0
        }
        0x1F300..=0x1FAFF => 1.0,
        // Latin, Greek and Cyrillic letters with marks, punctuation.
        0x00C0..=0x024F | 0x0370..=0x04FF => {
            if c.is_uppercase() {
                0.7
            } else {
                0.556
            }
        }
        0x2190..=0x22FF => 0.584,
        _ => 0.6,
    }
}
/// A plain run's width in points at `size` points, in Helvetica.
pub(crate) fn helvetica(text: &str, size: f32, bold: bool) -> f32 {
    text.chars()
        .filter(|c| !is_mark(*c))
        .map(|c| advance(c, bold))
        .sum::<f32>()
        * size
}
/// A label's size at the diagram font in Helvetica (exported SVG): lines
/// are as tall as SVG export sets them.
pub(crate) fn svg_measure(text: &str) -> Vec2 {
    let font = super::FONT;
    measure_with(text, 1.0, font * 1.3, &|run, bold| {
        helvetica(run, font, bold)
    })
}
