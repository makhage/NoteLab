//! Markdown formatting commands for the Write view: pure text transforms over
//! the note and its selection (character indices), so they are easy to test
//! and apply as one undoable edit. Bold, italic, strikethrough, highlight and
//! code toggle on the selection; headings, lists, checklists, indentation and
//! line moves act on every line the selection touches; inserts replace it.

use super::egui;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Format {
    Bold,
    Italic,
    Strike,
    Highlight,
    Code,
    /// 0 makes ordinary text.
    Heading(u8),
    Bullet,
    Numbered,
    Checklist,
    CycleChecklist,
    Indent,
    Unindent,
    LineUp,
    LineDown,
    Table,
    CodeBlock,
    Rule,
    Callout,
    ClearFormatting,
    /// `[selection]()` with the caret in the parentheses, or `[[` to start
    /// link completion.
    Link,
    /// The next `[^n]` at the caret and its definition at the end.
    Footnote,
    /// Remove the lines the selection touches.
    DeleteLines,
    /// Editing slice: `> ` on the touched lines, or off when all have it.
    Quote,
    /// Editing slice: `%%comment%%` around the selection.
    Comment,
    /// Editing slice: `$math$` around the selection.
    InlineMath,
    /// Editing slice: a `$$` block around the selection.
    MathBlock,
    /// Editing slice: plain → bullet → checklist → plain on touched lines.
    CycleList,
    /// Editing slice: a coloured highlight (`desktop_highlight.rs`).
    Mark(super::highlight::Color),
}

/// The editor's keyboard shortcuts. Consumes the key that matched.
pub(super) fn shortcut(ctx: &egui::Context) -> Option<Format> {
    use egui::{Key, Modifiers};
    let shift = Modifiers::COMMAND | Modifiers::SHIFT;
    // ⌘0 stays egui's zoom reset; body text is in the palette.
    // Editing slice: the Shift and Option variants come first, because a
    // plain ⌘ chord also matches them (egui ignores extra Shift/Option).
    let table: [(Modifiers, Key, Format); 19] = [
        (shift, Key::L, Format::CycleList),
        (shift, Key::U, Format::Quote),
        (shift, Key::M, Format::InlineMath),
        (
            Modifiers::COMMAND | Modifiers::ALT,
            Key::M,
            Format::MathBlock,
        ),
        (Modifiers::COMMAND, Key::Slash, Format::Comment),
        (Modifiers::COMMAND, Key::B, Format::Bold),
        (Modifiers::COMMAND, Key::I, Format::Italic),
        (shift, Key::X, Format::Strike),
        (shift, Key::H, Format::Highlight),
        (Modifiers::COMMAND, Key::L, Format::CycleChecklist),
        (Modifiers::COMMAND, Key::Num1, Format::Heading(1)),
        (Modifiers::COMMAND, Key::Num2, Format::Heading(2)),
        (Modifiers::COMMAND, Key::Num3, Format::Heading(3)),
        (Modifiers::COMMAND, Key::Num4, Format::Heading(4)),
        (Modifiers::COMMAND, Key::Num5, Format::Heading(5)),
        (Modifiers::COMMAND, Key::Num6, Format::Heading(6)),
        (Modifiers::ALT, Key::ArrowUp, Format::LineUp),
        (Modifiers::ALT, Key::ArrowDown, Format::LineDown),
        (Modifiers::COMMAND, Key::E, Format::Code),
    ];
    ctx.input_mut(|i| {
        table
            .into_iter()
            .find(|(m, k, _)| i.consume_key(*m, *k))
            .map(|(_, _, f)| f)
    })
}

/// The note after a command, with the new selection (character indices).
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Edit {
    pub text: String,
    pub selection: (usize, usize),
}

fn byte_at(text: &str, chars: usize) -> usize {
    text.char_indices()
        .nth(chars)
        .map_or(text.len(), |(b, _)| b)
}
fn chars_in(text: &str) -> usize {
    text.chars().count()
}

/// Apply `format` to `text` with the selection `[from, to)` in characters.
pub(super) fn apply(text: &str, selection: (usize, usize), format: Format) -> Option<Edit> {
    let (from, to) = (selection.0.min(selection.1), selection.0.max(selection.1));
    let (a, b) = (byte_at(text, from), byte_at(text, to));
    match format {
        Format::Bold => Some(wrap(text, a, b, "**")),
        Format::Italic => Some(italic(text, a, b)),
        Format::Strike => Some(wrap(text, a, b, "~~")),
        Format::Highlight => Some(wrap(text, a, b, "==")),
        Format::Code => Some(wrap(text, a, b, "`")),
        Format::Heading(level) => Some(lines(text, a, b, |_, line| {
            let rest = strip_heading(line);
            if level == 0 {
                rest.to_owned()
            } else {
                format!("{} {rest}", "#".repeat(usize::from(level.min(6))))
            }
        })),
        Format::Bullet | Format::Numbered | Format::Checklist => Some(list(text, a, b, format)),
        Format::CycleChecklist => Some(lines(text, a, b, |_, line| {
            let (indent, rest) = split_indent(line);
            let next = if let Some(r) = rest.strip_prefix("- [ ] ") {
                format!("- [x] {r}")
            } else if let Some(r) = rest
                .strip_prefix("- [x] ")
                .or_else(|| rest.strip_prefix("- [X] "))
            {
                format!("- [ ] {r}")
            } else {
                format!("- [ ] {}", strip_list(rest))
            };
            format!("{indent}{next}")
        })),
        Format::Indent => Some(lines(text, a, b, |_, line| format!("\t{line}"))),
        Format::Unindent => Some(lines(text, a, b, |_, line| {
            if let Some(rest) = line.strip_prefix('\t') {
                rest.to_owned()
            } else {
                let spaces = line.bytes().take(4).take_while(|c| *c == b' ').count();
                line[spaces..].to_owned()
            }
        })),
        Format::LineUp => move_lines(text, a, b, true),
        Format::LineDown => move_lines(text, a, b, false),
        Format::Table => Some(insert(
            text,
            a,
            b,
            "| Column | Column |\n| --- | --- |\n|  |  |\n",
        )),
        Format::CodeBlock => {
            let body = &text[a..b];
            Some(insert(text, a, b, &format!("```\n{body}\n```")))
        }
        Format::Rule => Some(insert(text, a, b, "\n---\n")),
        Format::Callout => {
            let body = text[a..b].replace('\n', "\n> ");
            Some(insert(text, a, b, &format!("> [!note]\n> {body}")))
        }
        Format::Link => {
            if b > a {
                let label = &text[a..b];
                let caret = from + chars_in(label) + 3;
                Some(Edit {
                    text: format!("{}[{label}](){}", &text[..a], &text[b..]),
                    selection: (caret, caret),
                })
            } else {
                Some(insert(text, a, b, "[["))
            }
        }
        Format::Footnote => {
            let mut n = 1;
            while text.contains(&format!("[^{n}]")) {
                n += 1;
            }
            let marker = format!("[^{n}]");
            let mut out = format!("{}{marker}{}", &text[..b], &text[b..]);
            if !out.ends_with('\n') {
                out.push('\n');
            }
            out.push_str(&format!("\n{marker}: "));
            let caret = chars_in(&out);
            Some(Edit {
                text: out,
                selection: (caret, caret),
            })
        }
        Format::DeleteLines => {
            let (start, end) = line_span(text, a, b);
            // Take the line break after the lines, or else the one before.
            let (start, end) = if end < text.len() {
                (start, end + 1)
            } else {
                (start.saturating_sub(usize::from(start > 0)), end)
            };
            let caret = chars_in(&text[..start]);
            Some(Edit {
                text: format!("{}{}", &text[..start], &text[end..]),
                selection: (caret, caret),
            })
        }
        // Editing slice.
        Format::Quote => Some(quote(text, a, b)),
        Format::Comment => Some(wrap(text, a, b, "%%")),
        Format::InlineMath => Some(wrap(text, a, b, "$")),
        Format::MathBlock => {
            let body = &text[a..b];
            Some(insert(text, a, b, &format!("$$\n{body}\n$$")))
        }
        Format::CycleList => Some(cycle_list(text, a, b)),
        Format::Mark(color) => Some(super::highlight::toggle(text, a, b, color)),
        // Toolbar slice: marks and tags around the selection come off too.
        Format::ClearFormatting => Some(super::toolbar_edit::clear(text, (from, to))),
    }
}

/// Wrap the selection in `marker`, or unwrap it when it is already wrapped
/// (markers inside the selection or just outside it). With no selection, a
/// marker pair is inserted and the caret placed between them.
fn wrap(text: &str, a: usize, b: usize, marker: &str) -> Edit {
    let m = marker.len();
    let from = chars_in(&text[..a]);
    let inner = &text[a..b];
    if b > a && inner.len() >= 2 * m && inner.starts_with(marker) && inner.ends_with(marker) {
        let unwrapped = &inner[m..inner.len() - m];
        return Edit {
            text: format!("{}{unwrapped}{}", &text[..a], &text[b..]),
            selection: (from, from + chars_in(unwrapped)),
        };
    }
    if a >= m && text[..a].ends_with(marker) && text[b..].starts_with(marker) {
        let start = a - m;
        return Edit {
            text: format!("{}{inner}{}", &text[..start], &text[b + m..]),
            selection: (from - m, from - m + chars_in(inner)),
        };
    }
    Edit {
        text: format!("{}{marker}{inner}{marker}{}", &text[..a], &text[b..]),
        selection: (from + m, from + m + chars_in(inner)),
    }
}

/// Italics with `*`, telling single stars from the doubled stars of bold.
fn italic(text: &str, a: usize, b: usize) -> Edit {
    let before = text[..a].bytes().rev().take_while(|c| *c == b'*').count();
    let after = text[b..].bytes().take_while(|c| *c == b'*').count();
    let from = chars_in(&text[..a]);
    let inner = &text[a..b];
    if before % 2 == 1 && after % 2 == 1 {
        return Edit {
            text: format!("{}{inner}{}", &text[..a - 1], &text[b + 1..]),
            selection: (from - 1, from - 1 + chars_in(inner)),
        };
    }
    let inside_before = inner.bytes().take_while(|c| *c == b'*').count();
    let inside_after = inner.bytes().rev().take_while(|c| *c == b'*').count();
    if b > a && inside_before % 2 == 1 && inside_after % 2 == 1 && inner.len() >= 2 {
        let unwrapped = &inner[1..inner.len() - 1];
        return Edit {
            text: format!("{}{unwrapped}{}", &text[..a], &text[b..]),
            selection: (from, from + chars_in(unwrapped)),
        };
    }
    Edit {
        text: format!("{}*{inner}*{}", &text[..a], &text[b..]),
        selection: (from + 1, from + 1 + chars_in(inner)),
    }
}

/// Replace the selection with `snippet`; the caret lands after it.
fn insert(text: &str, a: usize, b: usize, snippet: &str) -> Edit {
    let caret = chars_in(&text[..a]) + chars_in(snippet);
    Edit {
        text: format!("{}{snippet}{}", &text[..a], &text[b..]),
        selection: (caret, caret),
    }
}

/// The byte range of the whole lines the selection touches. A selection that
/// ends at the start of a line does not include that line.
fn line_span(text: &str, a: usize, b: usize) -> (usize, usize) {
    let start = text[..a].rfind('\n').map_or(0, |i| i + 1);
    let b = if b > a && text[..b].ends_with('\n') {
        b - 1
    } else {
        b
    };
    let end = text[b..].find('\n').map_or(text.len(), |i| b + i);
    (start, end.max(start))
}

/// Rewrite each touched line with `f(index, line)`. A single-line edit keeps
/// the caret where it was relative to the line's end; a multi-line edit
/// selects the rewritten lines.
fn lines(text: &str, a: usize, b: usize, f: impl Fn(usize, &str) -> String) -> Edit {
    let (start, end) = line_span(text, a, b);
    let block = &text[start..end];
    let rewritten: Vec<String> = block
        .split('\n')
        .enumerate()
        .map(|(i, l)| f(i, l))
        .collect();
    let joined = rewritten.join("\n");
    let out = format!("{}{joined}{}", &text[..start], &text[end..]);
    let start_chars = chars_in(&text[..start]);
    let selection = if rewritten.len() == 1 {
        // Keep the caret's distance from the end of the line.
        let (aa, bb) = (a.clamp(start, end), b.clamp(start, end));
        let tail_a = chars_in(&text[aa..end]);
        let tail_b = chars_in(&text[bb..end]);
        let len = chars_in(&joined);
        (
            start_chars + len.saturating_sub(tail_a),
            start_chars + len.saturating_sub(tail_b),
        )
    } else {
        (start_chars, start_chars + chars_in(&joined))
    };
    Edit {
        text: out,
        selection,
    }
}

fn split_indent(line: &str) -> (&str, &str) {
    let n = line.len() - line.trim_start_matches([' ', '\t']).len();
    line.split_at(n)
}
fn strip_heading(line: &str) -> &str {
    let hashes = line.bytes().take_while(|c| *c == b'#').count();
    if (1..=6).contains(&hashes) {
        match line.as_bytes().get(hashes) {
            None => "",
            Some(b' ') => &line[hashes + 1..],
            _ => line,
        }
    } else {
        line
    }
}
/// The line without a list marker (`- `, `* `, `+ `, `N. `, task boxes).
fn strip_list(rest: &str) -> &str {
    let rest = rest
        .strip_prefix("- [ ] ")
        .or_else(|| rest.strip_prefix("- [x] "))
        .or_else(|| rest.strip_prefix("- [X] "))
        .unwrap_or(rest);
    for m in ["- ", "* ", "+ "] {
        if let Some(r) = rest.strip_prefix(m) {
            return r;
        }
    }
    let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
    if digits > 0 && rest[digits..].starts_with(". ") {
        return &rest[digits + 2..];
    }
    rest
}
fn list_kind(rest: &str) -> Option<Format> {
    if rest.starts_with("- [ ] ") || rest.starts_with("- [x] ") || rest.starts_with("- [X] ") {
        Some(Format::Checklist)
    } else if rest.starts_with("- ") || rest.starts_with("* ") || rest.starts_with("+ ") {
        Some(Format::Bullet)
    } else {
        let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
        (digits > 0 && rest[digits..].starts_with(". ")).then_some(Format::Numbered)
    }
}

/// Toggle a list kind on the touched lines: remove it when every non-empty
/// line already has it, otherwise give each non-empty line that marker.
fn list(text: &str, a: usize, b: usize, kind: Format) -> Edit {
    let (start, end) = line_span(text, a, b);
    let block = &text[start..end];
    let mut filled = block
        .split('\n')
        .filter(|l| !l.trim().is_empty())
        .peekable();
    let all = filled.peek().is_some() && filled.all(|l| list_kind(split_indent(l).1) == Some(kind));
    let numbered = std::cell::Cell::new(0);
    lines(text, a, b, |_, line| {
        let (indent, rest) = split_indent(line);
        if line.trim().is_empty() && block.contains('\n') {
            return line.to_owned();
        }
        let body = strip_list(rest);
        if all {
            return format!("{indent}{body}");
        }
        let marker = match kind {
            Format::Numbered => {
                numbered.set(numbered.get() + 1);
                format!("{}. ", numbered.get())
            }
            Format::Checklist => "- [ ] ".to_owned(),
            _ => "- ".to_owned(),
        };
        format!("{indent}{marker}{body}")
    })
}

/// Editing slice: quote the touched lines, or unquote them when every
/// line with text is already quoted.
fn quote(text: &str, a: usize, b: usize) -> Edit {
    let (start, end) = line_span(text, a, b);
    let block = &text[start..end];
    let mut filled = block
        .split('\n')
        .filter(|l| !l.trim().is_empty())
        .peekable();
    let all = filled.peek().is_some() && filled.all(|l| l.trim_start().starts_with('>'));
    let several = block.contains('\n');
    lines(text, a, b, |_, line| {
        if all {
            let (indent, rest) = split_indent(line);
            match rest.strip_prefix("> ").or_else(|| rest.strip_prefix('>')) {
                Some(r) => format!("{indent}{r}"),
                None => line.to_owned(),
            }
        } else if line.trim().is_empty() && several {
            ">".to_owned()
        } else {
            format!("> {line}")
        }
    })
}

/// Editing slice: the next list kind for the touched lines, decided by
/// the first line with text: plain or numbered → bullet → checklist →
/// plain.
fn cycle_list(text: &str, a: usize, b: usize) -> Edit {
    let (start, end) = line_span(text, a, b);
    let first = text[start..end]
        .split('\n')
        .find(|l| !l.trim().is_empty())
        .map(|l| list_kind(split_indent(l).1));
    let several = text[start..end].contains('\n');
    lines(text, a, b, |_, line| {
        if line.trim().is_empty() && several {
            return line.to_owned();
        }
        let (indent, rest) = split_indent(line);
        let body = strip_list(rest);
        match first.flatten() {
            Some(Format::Bullet) => format!("{indent}- [ ] {body}"),
            Some(Format::Checklist) => format!("{indent}{body}"),
            _ => format!("{indent}- {body}"),
        }
    })
}

/// Move the touched lines up or down past one neighbouring line.
fn move_lines(text: &str, a: usize, b: usize, up: bool) -> Option<Edit> {
    let (start, end) = line_span(text, a, b);
    let block = &text[start..end];
    // The selection travels with the moved lines. One that ends at the start
    // of the next line (which `line_span` leaves out) stops at the block end.
    let (first, last) = (chars_in(&text[..start]), chars_in(&text[..end]));
    let (from, to) = (
        chars_in(&text[..a]).clamp(first, last),
        chars_in(&text[..b]).clamp(first, last),
    );
    if up {
        if start == 0 {
            return None;
        }
        let prev_start = text[..start - 1].rfind('\n').map_or(0, |i| i + 1);
        let prev = &text[prev_start..start - 1];
        let out = format!("{}{block}\n{prev}{}", &text[..prev_start], &text[end..]);
        let shift = chars_in(prev) + 1;
        Some(Edit {
            text: out,
            selection: (from - shift, to - shift),
        })
    } else {
        if end >= text.len() {
            return None;
        }
        let next_end = text[end + 1..]
            .find('\n')
            .map_or(text.len(), |i| end + 1 + i);
        let next = &text[end + 1..next_end];
        let out = format!("{}{next}\n{block}{}", &text[..start], &text[next_end..]);
        let shift = chars_in(next) + 1;
        Some(Edit {
            text: out,
            selection: (from + shift, to + shift),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(text: &str, sel: (usize, usize), f: Format) -> (String, (usize, usize)) {
        let e = apply(text, sel, f).unwrap();
        (e.text, e.selection)
    }

    #[test]
    fn emphasis_toggles_wrap_and_unwrap_the_selection() {
        assert_eq!(
            run("a word here", (2, 6), Format::Bold),
            ("a **word** here".into(), (4, 8))
        );
        // Toggling again (selection still on the word) removes the markers.
        assert_eq!(
            run("a **word** here", (4, 8), Format::Bold),
            ("a word here".into(), (2, 6))
        );
        // Selecting the markers too also unwraps.
        assert_eq!(
            run("a **word** here", (2, 10), Format::Bold),
            ("a word here".into(), (2, 6))
        );
        // No selection: a pair with the caret inside.
        assert_eq!(run("ab", (1, 1), Format::Bold), ("a****b".into(), (3, 3)));
        assert_eq!(run("x y", (0, 1), Format::Strike).0, "~~x~~ y");
        assert_eq!(run("x y", (0, 1), Format::Highlight).0, "==x== y");
        assert_eq!(run("x y", (0, 1), Format::Code).0, "`x` y");
        // Italic tells its single star from bold's double.
        assert_eq!(
            run("a word", (2, 6), Format::Italic),
            ("a *word*".into(), (3, 7))
        );
        assert_eq!(
            run("a *word*", (3, 7), Format::Italic),
            ("a word".into(), (2, 6))
        );
        assert_eq!(run("a **word**", (4, 8), Format::Italic).0, "a ***word***");
        assert_eq!(run("a ***word***", (5, 9), Format::Italic).0, "a **word**");
        // Multibyte text keeps character positions.
        assert_eq!(
            run("café 🌳 ok", (5, 6), Format::Bold),
            ("café **🌳** ok".into(), (7, 8))
        );
    }

    #[test]
    fn headings_and_lists_act_on_every_touched_line() {
        assert_eq!(
            run("Title\nbody", (2, 2), Format::Heading(2)),
            ("## Title\nbody".into(), (5, 5))
        );
        assert_eq!(run("## Title", (5, 5), Format::Heading(1)).0, "# Title");
        assert_eq!(run("## Title", (5, 5), Format::Heading(0)).0, "Title");
        let text = "one\ntwo\n\nthree";
        assert_eq!(
            run(text, (0, 13), Format::Bullet).0,
            "- one\n- two\n\n- three"
        );
        assert_eq!(run("- one\n- two", (0, 11), Format::Bullet).0, "one\ntwo");
        assert_eq!(
            run("one\ntwo", (0, 7), Format::Numbered).0,
            "1. one\n2. two"
        );
        assert_eq!(run("- one", (2, 2), Format::Checklist).0, "- [ ] one");
        assert_eq!(
            run("- [ ] one", (6, 6), Format::CycleChecklist).0,
            "- [x] one"
        );
        assert_eq!(
            run("- [x] one", (6, 6), Format::CycleChecklist).0,
            "- [ ] one"
        );
        assert_eq!(
            run("  plain", (3, 3), Format::CycleChecklist).0,
            "  - [ ] plain"
        );
        // A selection ending at the next line's start leaves that line alone.
        assert_eq!(run("a\nb", (0, 2), Format::Bullet).0, "- a\nb");
        assert_eq!(run("a\nb", (0, 3), Format::Indent).0, "\ta\n\tb");
        assert_eq!(run("\ta\n    b", (0, 7), Format::Unindent).0, "a\nb");
    }

    #[test]
    fn lines_move_and_inserts_replace_the_selection() {
        assert_eq!(
            run("a\nb\nc", (2, 2), Format::LineUp),
            ("b\na\nc".into(), (0, 0))
        );
        assert_eq!(
            run("a\nb\nc", (2, 2), Format::LineDown),
            ("a\nc\nb".into(), (4, 4))
        );
        // A selection ending at the next line's start moves with its lines.
        assert_eq!(
            run("*\n\ta`", (0, 2), Format::LineDown),
            ("\ta`\n*".into(), (4, 5))
        );
        assert!(apply("a\nb", (0, 0), Format::LineUp).is_none());
        assert!(apply("a\nb", (2, 2), Format::LineDown).is_none());
        assert_eq!(run("x", (0, 1), Format::CodeBlock).0, "```\nx\n```");
        assert_eq!(
            run("ab", (1, 1), Format::Rule),
            ("a\n---\nb".into(), (6, 6))
        );
        assert_eq!(run("hi", (0, 2), Format::Callout).0, "> [!note]\n> hi");
        assert!(run("", (0, 0), Format::Table).0.starts_with("| Column"));
        assert_eq!(
            run("**a** ~~b~~ `c`", (0, 15), Format::ClearFormatting).0,
            "a b c"
        );
        assert_eq!(
            run("see docs", (4, 8), Format::Link),
            ("see [docs]()".into(), (11, 11))
        );
        assert_eq!(run("see ", (4, 4), Format::Link), ("see [[".into(), (6, 6)));
        let (text, caret) = run("A claim.", (7, 7), Format::Footnote);
        assert_eq!(text, "A claim[^1].\n\n[^1]: ");
        assert_eq!(caret.0, text.chars().count());
        assert!(run("x[^1]", (5, 5), Format::Footnote).0.contains("[^2]: "));
        assert_eq!(
            run("a\nb\nc", (2, 2), Format::DeleteLines),
            ("a\nc".into(), (2, 2))
        );
        assert_eq!(
            run("a\nb", (2, 3), Format::DeleteLines),
            ("a".into(), (1, 1))
        );
        assert_eq!(
            run("only", (1, 1), Format::DeleteLines),
            ("".into(), (0, 0))
        );
    }

    #[test]
    fn quotes_comments_math_and_list_cycling() {
        assert_eq!(run("a\n\nb", (0, 4), Format::Quote).0, "> a\n>\n> b");
        assert_eq!(run("> a\n>\n> b", (0, 7), Format::Quote).0, "a\n\nb");
        assert_eq!(run("one", (1, 1), Format::Quote), ("> one".into(), (3, 3)));
        assert_eq!(run("> one", (3, 3), Format::Quote), ("one".into(), (1, 1)));
        assert_eq!(run("x y", (0, 1), Format::Comment).0, "%%x%% y");
        assert_eq!(run("%%x%% y", (2, 3), Format::Comment).0, "x y");
        assert_eq!(
            run("e = mc2", (4, 7), Format::InlineMath),
            ("e = $mc2$".into(), (5, 8))
        );
        assert_eq!(run("x", (0, 1), Format::MathBlock).0, "$$\nx\n$$");
        // Plain → bullet → checklist → plain, decided by the first line.
        let (bullets, _) = run("a\n\nb", (0, 4), Format::CycleList);
        assert_eq!(bullets, "- a\n\n- b");
        let (tasks, _) = run(&bullets, (0, 8), Format::CycleList);
        assert_eq!(tasks, "- [ ] a\n\n- [ ] b");
        let (plain, _) = run(&tasks, (0, 16), Format::CycleList);
        assert_eq!(plain, "a\n\nb");
        assert_eq!(run("1. x", (3, 3), Format::CycleList).0, "- x");
        assert_eq!(run("  - [x] done", (5, 5), Format::CycleList).0, "  done");
        assert_eq!(
            run(
                "say hi",
                (4, 6),
                Format::Mark(super::super::highlight::Color::Blue)
            )
            .0,
            "say <mark class=\"blue\">hi</mark>"
        );
    }

    #[test]
    fn every_command_keeps_valid_text_and_selection_on_generated_input() {
        const FORMATS: [Format; 29] = [
            Format::Bold,
            Format::Italic,
            Format::Strike,
            Format::Highlight,
            Format::Code,
            Format::Heading(0),
            Format::Heading(3),
            Format::Bullet,
            Format::Numbered,
            Format::Checklist,
            Format::CycleChecklist,
            Format::Indent,
            Format::Unindent,
            Format::LineUp,
            Format::LineDown,
            Format::Table,
            Format::CodeBlock,
            Format::Rule,
            Format::Callout,
            Format::ClearFormatting,
            Format::Link,
            Format::Footnote,
            Format::DeleteLines,
            Format::Quote,
            Format::Comment,
            Format::InlineMath,
            Format::MathBlock,
            Format::CycleList,
            Format::Mark(super::super::highlight::Color::Red),
        ];
        let tokens = [
            "a",
            "é",
            "🌳",
            " ",
            "\n",
            "*",
            "**",
            "#",
            "- ",
            "1. ",
            "- [ ] ",
            "\t",
            "`",
            "> ",
            "%%",
            "$",
            "==",
            "<mark class=\"red\">",
            "</mark>",
        ];
        let mut seed = 0x9e37_79b9_7f4a_7c15u64;
        let mut next = |n: usize| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed % n as u64) as usize
        };
        for _ in 0..2_000 {
            let text: String = (0..next(24)).map(|_| tokens[next(tokens.len())]).collect();
            let n = text.chars().count();
            let (x, y) = (next(n + 1), next(n + 1));
            let f = FORMATS[next(FORMATS.len())];
            if let Some(e) = apply(&text, (x, y), f) {
                let m = e.text.chars().count();
                assert!(
                    e.selection.0 <= m && e.selection.1 <= m,
                    "{text:?} {f:?} {e:?}"
                );
            }
        }
    }
}
