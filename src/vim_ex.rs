//! Key notation, mappings, plain-text search and `:s` substitution for the
//! Vim engine (`vim.rs`). Substitution runs the query language's regular
//! expressions (`crate::query::regex`) one line at a time, with its step
//! budget, so no pattern can hang the window.
use super::text::is_word;
use super::Key;
use crate::query::regex::{Budget, Regex};

/// Mappings kept, at most.
pub const MAX_MAPS: usize = 64;
/// Keys on the left of one mapping, at most.
pub const MAX_LHS: usize = 8;
/// Keys on the right of one mapping, at most.
pub const MAX_RHS: usize = 64;

// ---------------------------------------------------------------- key notation

fn named_key(name: &str) -> Option<Key> {
    let lower = name.to_ascii_lowercase();
    Some(match lower.as_str() {
        "esc" => Key::Esc,
        "cr" | "enter" | "return" => Key::Enter,
        "bs" | "backspace" => Key::Backspace,
        "del" | "delete" => Key::Delete,
        "tab" => Key::Tab,
        "space" => Key::Char(' '),
        "lt" => Key::Char('<'),
        "bar" => Key::Char('|'),
        "bslash" | "leader" => Key::Char('\\'),
        "up" => Key::Up,
        "down" => Key::Down,
        "left" => Key::Left,
        "right" => Key::Right,
        "home" => Key::Home,
        "end" => Key::End,
        "pageup" => Key::PageUp,
        "pagedown" => Key::PageDown,
        _ => {
            let rest = lower.strip_prefix("c-")?;
            let mut it = rest.chars();
            match (it.next(), it.next()) {
                (Some(c), None) if c.is_ascii_graphic() => Key::ctrl(c),
                _ => return None,
            }
        }
    })
}

/// Keys written the vimrc way: characters, and `<Esc>`, `<CR>`, `<C-w>`,
/// `<Space>`, `<lt>` and the like. An unknown `<…>` is typed as written.
pub fn parse_keys(s: &str) -> Vec<Key> {
    let chars: Vec<char> = s.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '<' {
            if let Some(len) = chars[i..].iter().take(16).position(|&c| c == '>') {
                let name: String = chars[i + 1..i + len].iter().collect();
                if let Some(k) = named_key(&name) {
                    out.push(k);
                    i += len + 1;
                    continue;
                }
            }
        }
        out.push(Key::Char(chars[i]));
        i += 1;
    }
    out
}

/// How a key shows in the status bar while a command is being typed.
pub fn key_label(k: Key) -> String {
    match k {
        Key::Char(c) => c.to_string(),
        Key::Ctrl(c) => format!("^{}", c.to_ascii_uppercase()),
        Key::Esc => "^[".into(),
        Key::Enter => "^M".into(),
        Key::Backspace => "<BS>".into(),
        Key::Delete => "<Del>".into(),
        Key::Tab => "^I".into(),
        Key::Up => "<Up>".into(),
        Key::Down => "<Down>".into(),
        Key::Left => "<Left>".into(),
        Key::Right => "<Right>".into(),
        Key::Home => "<Home>".into(),
        Key::End => "<End>".into(),
        Key::PageUp => "<PageUp>".into(),
        Key::PageDown => "<PageDown>".into(),
    }
}

const SPECIALS: [Key; 8] = [
    Key::Up,
    Key::Down,
    Key::Left,
    Key::Right,
    Key::Home,
    Key::End,
    Key::PageUp,
    Key::PageDown,
];

/// Recorded keys as register text: control keys as control characters
/// (Escape is `^[`, Return `^M`), arrows as private-use characters.
pub(super) fn keys_to_text(keys: &[Key]) -> String {
    keys.iter()
        .map(|&k| match k {
            Key::Char(c) => c,
            Key::Esc => '\u{1b}',
            Key::Enter => '\r',
            Key::Backspace => '\u{8}',
            Key::Delete => '\u{7f}',
            Key::Tab => '\t',
            Key::Ctrl(c) => match c {
                'a'..='z' => char::from(c as u8 - b'a' + 1),
                '\\' => '\u{1c}',
                ']' => '\u{1d}',
                '^' => '\u{1e}',
                '_' => '\u{1f}',
                _ => c,
            },
            other => {
                let at = SPECIALS.iter().position(|s| *s == other).unwrap_or(0);
                char::from_u32(0xE000 + at as u32).unwrap_or(' ')
            }
        })
        .collect()
}
/// Register text as keys to run (`@a`): the reverse of `keys_to_text`; a
/// line break runs as Return.
pub(super) fn text_to_keys(text: &str) -> Vec<Key> {
    text.chars()
        .map(|c| match c {
            '\u{1b}' => Key::Esc,
            '\r' | '\n' => Key::Enter,
            '\u{8}' => Key::Backspace,
            '\u{7f}' => Key::Delete,
            '\t' => Key::Tab,
            '\u{1}'..='\u{1a}' => Key::Ctrl(char::from(c as u8 - 1 + b'a')),
            '\u{1c}' => Key::Ctrl('\\'),
            '\u{1d}' => Key::Ctrl(']'),
            '\u{1e}' => Key::Ctrl('^'),
            '\u{1f}' => Key::Ctrl('_'),
            '\u{E000}'..='\u{E007}' => SPECIALS[(c as u32 - 0xE000) as usize],
            other => Key::Char(other),
        })
        .collect()
}

// ---------------------------------------------------------------- mappings

/// One key mapping from the settings' list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Map {
    pub normal: bool,
    pub visual: bool,
    pub insert: bool,
    pub lhs: Vec<Key>,
    pub rhs: Vec<Key>,
    /// The right side runs as written, without further mappings.
    pub noremap: bool,
}

/// Read vimrc-style mapping lines: `nmap`, `imap`, `vmap` (`xmap`), `map`
/// and their `noremap` forms, then the keys and what they type, as in
/// `imap jk <Esc>`. Blank lines and `"` comments are skipped. Returns the
/// mappings and one message per line that could not be used.
pub fn parse_maps(lines: &[String]) -> (Vec<Map>, Vec<String>) {
    let mut maps = Vec::new();
    let mut errors = Vec::new();
    for (n, line) in lines.iter().enumerate() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('"') {
            continue;
        }
        let n = n + 1;
        let (cmd, rest) = line
            .split_once(char::is_whitespace)
            .map_or((line, ""), |(a, b)| (a, b.trim_start()));
        let (normal, visual, insert, noremap) = match cmd {
            "map" => (true, true, false, false),
            "noremap" | "no" => (true, true, false, true),
            "nmap" | "nm" => (true, false, false, false),
            "nnoremap" | "nn" => (true, false, false, true),
            "vmap" | "vm" | "xmap" | "xm" => (false, true, false, false),
            "vnoremap" | "vn" | "xnoremap" | "xn" => (false, true, false, true),
            "imap" | "im" => (false, false, true, false),
            "inoremap" | "ino" => (false, false, true, true),
            _ => {
                errors.push(format!(
                    "Line {n}: “{cmd}” is not a mapping. Start with nmap, imap, vmap or map (or a noremap form)."
                ));
                continue;
            }
        };
        let (lhs, rhs) = rest
            .split_once(char::is_whitespace)
            .map_or((rest, ""), |(a, b)| (a, b.trim()));
        if lhs.is_empty() || rhs.is_empty() {
            errors.push(format!(
                "Line {n}: give the keys and what they type, as in “imap jk <Esc>”."
            ));
            continue;
        }
        let lhs = parse_keys(lhs);
        let rhs = if rhs.eq_ignore_ascii_case("<nop>") {
            Vec::new()
        } else {
            parse_keys(rhs)
        };
        if lhs.len() > MAX_LHS || rhs.len() > MAX_RHS {
            errors.push(format!(
                "Line {n}: mappings can use up to {MAX_LHS} keys and type up to {MAX_RHS}."
            ));
            continue;
        }
        if maps.len() >= MAX_MAPS {
            errors.push(format!(
                "Line {n}: only the first {MAX_MAPS} mappings are used."
            ));
            continue;
        }
        maps.push(Map {
            normal,
            visual,
            insert,
            lhs,
            rhs,
            noremap,
        });
    }
    (maps, errors)
}

// ---------------------------------------------------------------- plain search

/// Lowercase `c` when that keeps it one character.
pub(super) fn fold(c: char) -> char {
    let mut l = c.to_lowercase();
    match (l.next(), l.next()) {
        (Some(x), None) => x,
        _ => c,
    }
}

/// A plain-text pattern, found with a linear (Knuth–Morris–Pratt) scan.
#[derive(Clone, Debug)]
pub(super) struct Needle {
    pat: Vec<char>,
    fail: Vec<usize>,
    ignore: bool,
    whole: bool,
}
impl Needle {
    pub fn new(pattern: &str, ignore: bool, whole: bool) -> Option<Self> {
        let pat: Vec<char> = pattern
            .chars()
            .map(|c| if ignore { fold(c) } else { c })
            .collect();
        if pat.is_empty() {
            return None;
        }
        let mut fail = vec![0; pat.len()];
        let mut k = 0;
        for i in 1..pat.len() {
            while k > 0 && pat[i] != pat[k] {
                k = fail[k - 1];
            }
            if pat[i] == pat[k] {
                k += 1;
            }
            fail[i] = k;
        }
        Some(Self {
            pat,
            fail,
            ignore,
            whole,
        })
    }
    /// Every match start in order, at most `limit`.
    pub fn all(&self, c: &[char], limit: usize) -> Vec<usize> {
        let m = self.pat.len();
        let mut out = Vec::new();
        let mut k = 0;
        for (i, &raw) in c.iter().enumerate() {
            let ch = if self.ignore { fold(raw) } else { raw };
            while k > 0 && ch != self.pat[k] {
                k = self.fail[k - 1];
            }
            if ch == self.pat[k] {
                k += 1;
            }
            if k == m {
                let start = i + 1 - m;
                let ok = !self.whole
                    || ((start == 0 || !is_word(c[start - 1]))
                        && (i + 1 >= c.len() || !is_word(c[i + 1])));
                if ok {
                    out.push(start);
                    if out.len() >= limit {
                        break;
                    }
                }
                k = self.fail[k - 1];
            }
        }
        out
    }
}

// ---------------------------------------------------------------- substitution

/// A parsed `:s/pattern/replacement/flags`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Sub {
    pub pattern: String,
    pub replacement: String,
    pub global: bool,
    /// `i` (true) or `I` (false); otherwise matches keep their case.
    pub ignore: Option<bool>,
    /// `n`: count the matches without changing anything.
    pub count_only: bool,
}

/// `/pat/rep/flags` (any punctuation as the delimiter). `None` for empty
/// arguments, which repeat the last substitution.
pub(super) fn parse_sub(args: &str) -> Result<Option<Sub>, String> {
    let mut chars = args.chars();
    let Some(delim) = chars.next() else {
        return Ok(None);
    };
    if delim.is_alphanumeric() || delim.is_whitespace() || matches!(delim, '\\' | '"' | '|') {
        return Err(format!("“{delim}” can't separate a substitution; use /"));
    }
    let rest: Vec<char> = chars.collect();
    let mut parts: Vec<String> = vec![String::new()];
    let mut i = 0;
    while i < rest.len() && parts.len() <= 3 {
        let c = rest[i];
        if c == '\\' && i + 1 < rest.len() {
            if rest[i + 1] == delim {
                parts.last_mut().unwrap().push(delim);
            } else {
                parts.last_mut().unwrap().push('\\');
                parts.last_mut().unwrap().push(rest[i + 1]);
            }
            i += 2;
            continue;
        }
        if c == delim && parts.len() < 3 {
            parts.push(String::new());
        } else {
            parts.last_mut().unwrap().push(c);
        }
        i += 1;
    }
    let pattern = parts[0].clone();
    let replacement = parts.get(1).cloned().unwrap_or_default();
    let flags = parts.get(2).cloned().unwrap_or_default();
    let mut sub = Sub {
        pattern,
        replacement,
        global: false,
        ignore: None,
        count_only: false,
    };
    for f in flags.trim().chars() {
        match f {
            'g' => sub.global = !sub.global,
            'i' => sub.ignore = Some(true),
            'I' => sub.ignore = Some(false),
            'n' => sub.count_only = true,
            'e' | '&' => {}
            'c' => return Err("Confirming each substitution (c) isn't supported".into()),
            other => return Err(format!("Unknown substitution flag: {other}")),
        }
    }
    check_replacement(&sub.replacement)?;
    Ok(Some(sub))
}

fn check_replacement(rep: &str) -> Result<(), String> {
    let mut it = rep.chars();
    while let Some(c) = it.next() {
        if c == '\\' {
            if let Some(d @ '1'..='9') = it.next() {
                return Err(format!(
                    "Groups aren't captured, so \\{d} can't be used; use & or \\0 for the whole match"
                ));
            }
        }
    }
    Ok(())
}

fn expand(rep: &str, matched: &str, out: &mut String) {
    let mut it = rep.chars();
    while let Some(c) = it.next() {
        match c {
            '&' => out.push_str(matched),
            '\\' => match it.next() {
                Some('n' | 'r') => out.push('\n'),
                Some('t') => out.push('\t'),
                Some('0') => out.push_str(matched),
                Some(other) => out.push(other),
                None => out.push('\\'),
            },
            _ => out.push(c),
        }
    }
}

/// Lowercase each character whose lowercase has the same UTF-8 length, so
/// byte offsets stay those of the original line.
fn fold_line(line: &str) -> String {
    line.chars()
        .map(|c| {
            let l = fold(c);
            if l.len_utf8() == c.len_utf8() {
                l
            } else {
                c
            }
        })
        .collect()
}

/// What a substitution did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Substituted {
    pub text: String,
    pub count: usize,
    pub lines: usize,
    /// The last line (from 0, in the new text) that changed.
    pub last_line: usize,
}

/// Run `sub` over lines `first..=last` (from 0) of `text`. Vim's `\<` and
/// `\>` are word boundaries; everything else is the query language's
/// pattern syntax. Letter case follows the `i`/`I` flags, else it counts.
pub(super) fn substitute(
    text: &str,
    first: usize,
    last: usize,
    sub: &Sub,
    max_bytes: usize,
) -> Result<Substituted, String> {
    let pattern = sub.pattern.replace("\\<", "\\b").replace("\\>", "\\b");
    let ignore = sub.ignore.unwrap_or(false);
    let regex = Regex::new(&pattern, ignore).map_err(|e| format!("Pattern error: {e}"))?;
    let mut budget = Budget::default();
    let mut out = String::with_capacity(text.len());
    let (mut count, mut lines, mut last_line) = (0, 0, 0);
    let mut new_line_no = 0usize;
    for (n, raw) in text.split('\n').enumerate() {
        if n > 0 {
            out.push('\n');
            new_line_no += 1;
        }
        if n < first || n > last {
            out.push_str(raw);
            continue;
        }
        let hay = if ignore {
            std::borrow::Cow::Owned(fold_line(raw))
        } else {
            std::borrow::Cow::Borrowed(raw)
        };
        let mut pos = 0;
        let mut copied = 0;
        let mut here = 0;
        let mut prev_end: Option<usize> = None;
        let start_len = out.len();
        while pos <= raw.len() {
            let found = regex
                .find_at(&hay, pos, &mut budget)
                .map_err(|_| "The pattern needs too much work on this note".to_string())?;
            let Some(r) = found else {
                break;
            };
            if r.is_empty() && prev_end == Some(r.start) {
                // An empty match right after the last match: step on.
                pos = r.start + raw[r.start..].chars().next().map_or(1, char::len_utf8);
                continue;
            }
            out.push_str(&raw[copied..r.start]);
            if !sub.count_only {
                expand(&sub.replacement, &raw[r.clone()], &mut out);
            } else {
                out.push_str(&raw[r.clone()]);
            }
            copied = r.end;
            here += 1;
            prev_end = Some(r.end);
            if out.len() > max_bytes {
                return Err("That substitution would make the note too large".into());
            }
            if !sub.global {
                break;
            }
            pos = if r.is_empty() {
                r.end + raw[r.end..].chars().next().map_or(1, char::len_utf8)
            } else {
                r.end
            };
        }
        out.push_str(&raw[copied.min(raw.len())..]);
        if here > 0 {
            count += here;
            lines += 1;
            new_line_no += out[start_len..].matches('\n').count();
            last_line = new_line_no;
        }
    }
    Ok(Substituted {
        text: out,
        count,
        lines,
        last_line,
    })
}
