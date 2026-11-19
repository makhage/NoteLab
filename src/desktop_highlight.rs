//! Coloured highlights (editing slice).
//!
//! Syntax: `<mark class="red">text</mark>`, with one of six colour names:
//! red, orange, yellow, green, blue or purple. It is plain HTML, so any
//! other Markdown app shows it as an ordinary highlight (or, at worst, the
//! text itself), and Note Lab shows it in its colour in Read view, in Live
//! Preview and in exported HTML. The tag must be written exactly like this
//! (double or single quotes, any letter case in the tag and colour); other
//! classes and attributes are not read as colours. A plain `<mark>` is an
//! ordinary highlight. `==text==` stays the everyday highlight.
use super::egui::Color32;
use super::format::Edit;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum Color {
    Red,
    Orange,
    Yellow,
    Green,
    Blue,
    Purple,
}

pub(super) const COLORS: [Color; 6] = [
    Color::Red,
    Color::Orange,
    Color::Yellow,
    Color::Green,
    Color::Blue,
    Color::Purple,
];

impl Color {
    pub(super) fn name(self) -> &'static str {
        match self {
            Color::Red => "red",
            Color::Orange => "orange",
            Color::Yellow => "yellow",
            Color::Green => "green",
            Color::Blue => "blue",
            Color::Purple => "purple",
        }
    }
    /// The palette and menu title.
    pub(super) fn title(self) -> &'static str {
        match self {
            Color::Red => "Red highlight",
            Color::Orange => "Orange highlight",
            Color::Yellow => "Yellow highlight",
            Color::Green => "Green highlight",
            Color::Blue => "Blue highlight",
            Color::Purple => "Purple highlight",
        }
    }
    pub(super) fn from_name(name: &str) -> Option<Self> {
        COLORS
            .into_iter()
            .find(|c| c.name().eq_ignore_ascii_case(name.trim()))
    }
    /// The ground behind highlighted text, light and dark.
    fn rgb(self, dark: bool) -> (u8, u8, u8) {
        match (self, dark) {
            (Color::Red, false) => (255, 196, 196),
            (Color::Red, true) => (122, 38, 44),
            (Color::Orange, false) => (255, 214, 168),
            (Color::Orange, true) => (122, 70, 24),
            (Color::Yellow, false) => (255, 236, 150),
            (Color::Yellow, true) => (100, 84, 18),
            (Color::Green, false) => (188, 236, 190),
            (Color::Green, true) => (30, 92, 48),
            (Color::Blue, false) => (190, 216, 255),
            (Color::Blue, true) => (30, 64, 122),
            (Color::Purple, false) => (222, 202, 255),
            (Color::Purple, true) => (78, 46, 122),
        }
    }
    /// The ground in the current appearance.
    pub(super) fn fill(self) -> Color32 {
        super::theme::pick(self.rgb(false), self.rgb(true))
    }
    /// The colour for exported pages (light).
    pub(super) fn css(self) -> String {
        let (r, g, b) = self.rgb(false);
        format!("#{r:02x}{g:02x}{b:02x}")
    }
    /// The opening tag this build writes.
    pub(super) fn open_tag(self) -> String {
        format!("<mark class=\"{}\">", self.name())
    }
}

pub(super) const CLOSE: &str = "</mark>";

/// What an HTML tag is, when it is a highlight's: `Some(Some(colour))` for
/// a coloured opening tag, `Some(None)` for a plain `<mark>`.
pub(super) fn open_tag(tag: &str) -> Option<Option<Color>> {
    let t = tag.trim();
    let inner = t.strip_prefix('<')?.strip_suffix('>')?;
    let name_end = inner
        .find(|c: char| c.is_ascii_whitespace())
        .unwrap_or(inner.len());
    if !inner[..name_end].eq_ignore_ascii_case("mark") {
        return None;
    }
    Some(class_color(inner[name_end..].trim()))
}

/// The colour a tag's attributes name: exactly one `class="colour"`.
fn class_color(attributes: &str) -> Option<Color> {
    let value = attributes
        .get(..5)
        .filter(|p| p.eq_ignore_ascii_case("class"))
        .map(|_| &attributes[5..])?
        .trim_start()
        .strip_prefix('=')?
        .trim_start();
    let quote = value.chars().next().filter(|c| matches!(c, '"' | '\''))?;
    let value = value[1..].strip_suffix(quote)?;
    Color::from_name(value)
}

pub(super) fn is_close(tag: &str) -> bool {
    tag.trim().eq_ignore_ascii_case(CLOSE)
}

/// The highlight opening tag starting `s`, with its byte length.
pub(super) fn tag_at(s: &str) -> Option<(Option<Color>, usize)> {
    if !s.get(..5).is_some_and(|p| p.eq_ignore_ascii_case("<mark")) {
        return None;
    }
    let end = s.bytes().take(48).position(|b| b == b'>')?;
    let tag = &s[..=end];
    open_tag(tag).map(|c| (c, end + 1))
}

/// Toggle colour `color` on the selection `[a, b)` (bytes): wrap it in
/// a coloured mark; unwrap it when it is already marked in that colour;
/// recolour it when marked in another; turn `==text==` into the colour.
pub(super) fn toggle(text: &str, a: usize, b: usize, color: Color) -> Edit {
    let chars = |s: &str| s.chars().count();
    let from = chars(&text[..a]);
    let inner = &text[a..b];
    let open = color.open_tag();
    // The tags just outside the selection.
    let before = text[..a].rfind('<').filter(|&i| a - i <= 40).and_then(|i| {
        tag_at(&text[i..a])
            .filter(|(_, len)| i + len == a)
            .map(|(c, _)| (i, c))
    });
    if let (Some((start, current)), true) = (before, text[b..].starts_with(CLOSE)) {
        let replaced = if current == Some(color) {
            String::new()
        } else {
            open.clone()
        };
        let removed = !replaced.is_empty();
        let out = format!(
            "{}{replaced}{inner}{}{}",
            &text[..start],
            if removed { CLOSE } else { "" },
            &text[b + CLOSE.len()..]
        );
        let s = chars(&text[..start]) + chars(&replaced);
        return Edit {
            text: out,
            selection: (s, s + chars(inner)),
        };
    }
    // The tags as the selection's own ends.
    if let Some((current, len)) = tag_at(inner).filter(|_| inner.ends_with(CLOSE)) {
        if len + CLOSE.len() <= inner.len() {
            let body = &inner[len..inner.len() - CLOSE.len()];
            let wrapped = if current == Some(color) {
                body.to_owned()
            } else {
                format!("{open}{body}{CLOSE}")
            };
            return Edit {
                text: format!("{}{wrapped}{}", &text[..a], &text[b..]),
                selection: (from, from + chars(&wrapped)),
            };
        }
    }
    // `==text==` around or as the selection becomes coloured.
    if a >= 2 && text[..a].ends_with("==") && text[b..].starts_with("==") {
        let out = format!("{}{open}{inner}{CLOSE}{}", &text[..a - 2], &text[b + 2..]);
        let s = from - 2 + chars(&open);
        return Edit {
            text: out,
            selection: (s, s + chars(inner)),
        };
    }
    let out = format!("{}{open}{inner}{CLOSE}{}", &text[..a], &text[b..]);
    let s = from + chars(&open);
    Edit {
        text: out,
        selection: (s, s + chars(inner)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tags_are_read_exactly() {
        assert_eq!(open_tag("<mark class=\"red\">"), Some(Some(Color::Red)));
        assert_eq!(open_tag("<MARK class='Purple'>"), Some(Some(Color::Purple)));
        assert_eq!(open_tag("<mark>"), Some(None));
        // Unknown colours and other attributes are a plain highlight.
        assert_eq!(open_tag("<mark class=\"teal\">"), Some(None));
        assert_eq!(open_tag("<mark style=\"x\">"), Some(None));
        assert_eq!(open_tag("<marker>"), None);
        assert_eq!(open_tag("<b>"), None);
        assert!(is_close("</mark>") && is_close("</MARK>") && !is_close("</b>"));
        assert_eq!(
            tag_at("<mark class=\"green\">go</mark>"),
            Some((Some(Color::Green), 20))
        );
        assert_eq!(tag_at("<mark>x"), Some((None, 6)));
        assert_eq!(tag_at("<mar"), None);
        assert_eq!(tag_at(&format!("<mark{}>", " ".repeat(60))), None);
        for c in COLORS {
            assert_eq!(open_tag(&c.open_tag()), Some(Some(c)));
            assert_eq!(Color::from_name(c.name()), Some(c));
            assert!(c.css().starts_with('#') && c.css().len() == 7);
        }
    }

    fn run(text: &str, sel: (usize, usize), c: Color) -> (String, String) {
        let e = toggle(text, sel.0, sel.1, c);
        let picked: String = e
            .text
            .chars()
            .skip(e.selection.0)
            .take(e.selection.1 - e.selection.0)
            .collect();
        (e.text, picked)
    }

    #[test]
    fn toggling_wraps_recolours_and_unwraps() {
        let (text, sel) = run("say hello now", (4, 9), Color::Red);
        assert_eq!(text, "say <mark class=\"red\">hello</mark> now");
        assert_eq!(sel, "hello");
        let a = text.find("hello").unwrap();
        let (blue, sel) = run(&text, (a, a + 5), Color::Blue);
        assert_eq!(blue, "say <mark class=\"blue\">hello</mark> now");
        assert_eq!(sel, "hello");
        let a = blue.find("hello").unwrap();
        let (plain, sel) = run(&blue, (a, a + 5), Color::Blue);
        assert_eq!(plain, "say hello now");
        assert_eq!(sel, "hello");
        // The whole marked text selected.
        let whole = "x <mark class=\"red\">hi</mark> y";
        let (out, sel) = run(whole, (2, whole.len() - 2), Color::Red);
        assert_eq!(out, "x hi y");
        assert_eq!(sel, "hi");
        let (out, _) = run(whole, (2, whole.len() - 2), Color::Green);
        assert_eq!(out, "x <mark class=\"green\">hi</mark> y");
        // `==text==` takes the colour.
        let (out, sel) = run("a ==b== c", (4, 5), Color::Yellow);
        assert_eq!(out, "a <mark class=\"yellow\">b</mark> c");
        assert_eq!(sel, "b");
        // Nothing selected: an empty pair with the caret inside.
        let e = toggle("ab", 1, 1, Color::Orange);
        assert_eq!(e.text, "a<mark class=\"orange\"></mark>b");
        assert_eq!(e.selection.0, e.selection.1);
        assert_eq!(&e.text[..e.selection.0], "a<mark class=\"orange\">");
        // Multibyte text keeps character selections.
        let (out, sel) = run("é日本ü", (2, 8), Color::Purple);
        assert_eq!(out, "é<mark class=\"purple\">日本</mark>ü");
        assert_eq!(sel, "日本");
    }
}
