//! Text helpers for the Vim engine (`vim.rs`): lines, character classes,
//! display widths, motions and text objects over a slice of characters.
//! Every position is a character index; nothing here allocates more than
//! one pass over the text, and nothing indexes past the slice.

/// Tab stops for display columns (as the editor's list indentation uses).
pub(super) const TAB: usize = 4;
const ZWJ: char = '\u{200D}';

// ---------------------------------------------------------------- lines

pub(super) fn line_start(c: &[char], p: usize) -> usize {
    let p = p.min(c.len());
    c[..p].iter().rposition(|&x| x == '\n').map_or(0, |i| i + 1)
}
/// Index of the line's newline, or the text's end.
pub(super) fn line_end(c: &[char], p: usize) -> usize {
    let p = p.min(c.len());
    c[p..]
        .iter()
        .position(|&x| x == '\n')
        .map_or(c.len(), |i| p + i)
}
pub(super) fn line_of(c: &[char], p: usize) -> usize {
    c[..p.min(c.len())].iter().filter(|&&x| x == '\n').count()
}
pub(super) fn line_count(c: &[char]) -> usize {
    line_of(c, c.len()) + 1
}
/// Start of line `n` (from 0), or of the last line.
pub(super) fn line_at(c: &[char], n: usize) -> usize {
    if n == 0 {
        return 0;
    }
    let mut seen = 0;
    let mut last = 0;
    for (i, &x) in c.iter().enumerate() {
        if x == '\n' {
            seen += 1;
            last = i + 1;
            if seen == n {
                return last;
            }
        }
    }
    last
}
pub(super) fn first_nonblank(c: &[char], ls: usize) -> usize {
    let le = line_end(c, ls);
    (ls.min(le)..le)
        .find(|&i| !matches!(c[i], ' ' | '\t'))
        .unwrap_or(le)
}
/// Whether the line starting at `ls` holds nothing at all.
pub(super) fn empty_line(c: &[char], ls: usize) -> bool {
    c.get(ls).is_none_or(|&x| x == '\n')
}
fn blank_line(c: &[char], ls: usize) -> bool {
    let le = line_end(c, ls);
    c[ls.min(le)..le].iter().all(|x| x.is_whitespace())
}

// ---------------------------------------------------------------- characters

/// Combining marks, joiners and variation selectors: they belong to the
/// character before them.
pub(super) fn is_mark(ch: char) -> bool {
    matches!(ch as u32,
        0x300..=0x36F | 0x483..=0x489 | 0x591..=0x5BD | 0x610..=0x61A | 0x64B..=0x65F
        | 0x670 | 0x6D6..=0x6DC | 0x6DF..=0x6E4 | 0x900..=0x903 | 0x93A..=0x94F
        | 0x951..=0x957 | 0x981..=0x983 | 0x9BC..=0x9D7 | 0xE31 | 0xE34..=0xE3A
        | 0xE47..=0xE4E | 0x1AB0..=0x1AFF | 0x1DC0..=0x1DFF | 0x200C | 0x200D
        | 0x20D0..=0x20FF | 0x3099 | 0x309A | 0xFE00..=0xFE0F | 0xFE20..=0xFE2F
        | 0x1F3FB..=0x1F3FF | 0xE0020..=0xE007F | 0xE0100..=0xE01EF)
}
/// Characters two columns wide (East Asian wide and full-width forms, and
/// the common emoji blocks).
pub(super) fn width(ch: char) -> usize {
    if is_mark(ch) {
        return 0;
    }
    let wide = matches!(ch as u32,
        0x1100..=0x115F | 0x2E80..=0x303E | 0x3041..=0x33FF | 0x3400..=0x4DBF
        | 0x4E00..=0x9FFF | 0xA000..=0xA4CF | 0xAC00..=0xD7A3 | 0xF900..=0xFAFF
        | 0xFE30..=0xFE4F | 0xFF00..=0xFF60 | 0xFFE0..=0xFFE6 | 0x1F300..=0x1F64F
        | 0x1F900..=0x1F9FF | 0x20000..=0x3FFFD);
    if wide {
        2
    } else {
        1
    }
}
/// The first character of the cluster holding `p`.
pub(super) fn cluster_start(c: &[char], p: usize) -> usize {
    let mut p = p.min(c.len());
    while p > 0 && p < c.len() && (is_mark(c[p]) || c[p - 1] == ZWJ) {
        p -= 1;
    }
    p
}
/// Just past the cluster starting at `p`.
pub(super) fn cluster_end(c: &[char], p: usize) -> usize {
    let n = c.len();
    if p >= n {
        return n;
    }
    let mut i = p + 1;
    while i < n && c[i] != '\n' && (is_mark(c[i]) || c[i - 1] == ZWJ) {
        i += 1;
    }
    i
}
/// Display column of `p` on the line starting at `ls`.
pub(super) fn vcol(c: &[char], ls: usize, p: usize) -> usize {
    let e = p.min(c.len());
    c[ls.min(e)..e].iter().fold(0, |w, &ch| {
        if ch == '\t' {
            w + TAB - w % TAB
        } else {
            w + width(ch)
        }
    })
}
/// The character covering display column `want` on the line `ls..le`, or
/// `le` when the line is shorter.
pub(super) fn at_vcol(c: &[char], ls: usize, le: usize, want: usize) -> usize {
    let mut w = 0;
    for i in ls..le.min(c.len()) {
        let ch = c[i];
        let next = if ch == '\t' {
            w + TAB - w % TAB
        } else {
            w + width(ch)
        };
        if next > want && width(ch) > 0 {
            return cluster_start(c, i);
        }
        w = next;
    }
    le
}
/// 0 for blanks, 1 for word characters, 2 for punctuation (with `big`,
/// everything that is not blank is 1).
pub(super) fn class(ch: char, big: bool) -> u8 {
    if ch.is_whitespace() {
        0
    } else if big || ch.is_alphanumeric() || ch == '_' || is_mark(ch) {
        1
    } else {
        2
    }
}
pub(super) fn is_word(ch: char) -> bool {
    ch.is_alphanumeric() || ch == '_'
}

// ---------------------------------------------------------------- words

/// Start of the next word (`w`, `W`); an empty line counts as a word.
pub(super) fn word_fwd(c: &[char], p: usize, big: bool) -> usize {
    let n = c.len();
    if p >= n {
        return n;
    }
    let k = class(c[p], big);
    let mut i = p;
    if k != 0 {
        while i < n && class(c[i], big) == k {
            i += 1;
        }
    }
    while i < n && class(c[i], big) == 0 {
        if c[i] == '\n' && i + 1 < n && c[i + 1] == '\n' && i + 1 > p {
            return i + 1;
        }
        i += 1;
    }
    i
}
/// Start of this or the previous word (`b`, `B`).
pub(super) fn word_back(c: &[char], p: usize, big: bool) -> usize {
    let mut i = p.min(c.len());
    if i == 0 {
        return 0;
    }
    i -= 1;
    while i > 0 && class(c[i], big) == 0 {
        if c[i] == '\n' && c[i - 1] == '\n' {
            return i;
        }
        i -= 1;
    }
    if class(c[i], big) == 0 {
        return i;
    }
    let k = class(c[i], big);
    while i > 0 && class(c[i - 1], big) == k {
        i -= 1;
    }
    i
}
/// End of this or the next word (`e`, `E`).
pub(super) fn word_end(c: &[char], p: usize, big: bool) -> usize {
    let n = c.len();
    if n == 0 {
        return 0;
    }
    let mut i = p + 1;
    while i < n && class(c[i], big) == 0 {
        i += 1;
    }
    if i >= n {
        return n - 1;
    }
    let k = class(c[i], big);
    while i + 1 < n && class(c[i + 1], big) == k {
        i += 1;
    }
    i
}
/// End of the previous word (`ge`, `gE`).
pub(super) fn word_end_back(c: &[char], p: usize, big: bool) -> usize {
    let n = c.len();
    let mut i = p.min(n);
    if i < n {
        let k = class(c[i], big);
        if k != 0 {
            while i > 0 && class(c[i - 1], big) == k {
                i -= 1;
            }
        }
    }
    if i == 0 {
        return 0;
    }
    i -= 1;
    while i > 0 && class(c[i], big) == 0 {
        if c[i] == '\n' && c[i - 1] == '\n' {
            return i;
        }
        i -= 1;
    }
    i
}

// ---------------------------------------------------------------- paragraphs, sentences

/// The next empty line after this paragraph (`}`), or the end.
pub(super) fn para_next(c: &[char], p: usize) -> usize {
    let n = c.len();
    let mut ls = line_start(c, p);
    while ls < n && c[ls] == '\n' {
        ls += 1;
    }
    loop {
        let le = line_end(c, ls);
        if le >= n || le + 1 >= n {
            return n;
        }
        ls = le + 1;
        if c[ls] == '\n' {
            return ls;
        }
    }
}
/// The empty line before this paragraph (`{`), or the start.
pub(super) fn para_prev(c: &[char], p: usize) -> usize {
    let mut l = line_start(c, p);
    // From an empty line, first pass the empty lines above it.
    while l > 0 && empty_line(c, l) {
        let up = line_start(c, l - 1);
        if empty_line(c, up) {
            l = up;
        } else {
            break;
        }
    }
    while l > 0 {
        let up = line_start(c, l - 1);
        if empty_line(c, up) {
            return up;
        }
        l = up;
    }
    0
}
/// Where sentences start: after `.`, `!` or `?` (and closing brackets or
/// quotes) followed by a blank, at the first character after an empty
/// line, and at empty lines themselves.
pub(super) fn sentence_starts(c: &[char]) -> Vec<usize> {
    let n = c.len();
    let mut out = Vec::new();
    let (mut at_start, mut ended) = (true, false);
    let mut i = 0;
    while i < n {
        let ch = c[i];
        if ch.is_whitespace() {
            if ch == '\n' && (i == 0 || c[i - 1] == '\n') {
                out.push(i);
                at_start = true;
            }
            if ended {
                at_start = true;
            }
            i += 1;
            continue;
        }
        if at_start {
            out.push(i);
            at_start = false;
        }
        ended = false;
        if matches!(ch, '.' | '!' | '?') {
            let mut j = i + 1;
            while j < n && matches!(c[j], ')' | ']' | '"' | '\'' | '\u{201D}' | '\u{2019}') {
                j += 1;
            }
            if j >= n || c[j].is_whitespace() {
                ended = true;
                i = j;
                continue;
            }
        }
        i += 1;
    }
    out
}

// ---------------------------------------------------------------- brackets

pub(super) const BRACKETS: [(char, char); 4] = [('(', ')'), ('[', ']'), ('{', '}'), ('<', '>')];

/// The `count`-th unmatched `open` around `p` (a bracket under the
/// cursor counts as around it).
pub(super) fn enclosing_open(
    c: &[char],
    p: usize,
    open: char,
    close: char,
    count: usize,
) -> Option<usize> {
    let mut need = count.max(1);
    if c.get(p) == Some(&open) {
        need -= 1;
        if need == 0 {
            return Some(p);
        }
    }
    let mut depth = 0usize;
    let mut i = p.min(c.len());
    while i > 0 {
        i -= 1;
        if c[i] == close {
            depth += 1;
        } else if c[i] == open {
            if depth == 0 {
                need -= 1;
                if need == 0 {
                    return Some(i);
                }
            } else {
                depth -= 1;
            }
        }
    }
    None
}
pub(super) fn matching_close(c: &[char], a: usize, open: char, close: char) -> Option<usize> {
    let mut depth = 0usize;
    for (i, &ch) in c.iter().enumerate().skip(a + 1) {
        if ch == open {
            depth += 1;
        } else if ch == close {
            if depth == 0 {
                return Some(i);
            }
            depth -= 1;
        }
    }
    None
}
/// `%`: the bracket matching the first bracket at or after `p` on its line.
pub(super) fn match_bracket(c: &[char], p: usize) -> Option<usize> {
    let le = line_end(c, p);
    let at = (p..le).find(|&i| BRACKETS[..3].iter().any(|&(o, z)| c[i] == o || c[i] == z))?;
    let ch = c[at];
    for &(o, z) in &BRACKETS[..3] {
        if ch == o {
            return matching_close(c, at, o, z);
        }
        if ch == z {
            let mut depth = 0usize;
            let mut i = at;
            while i > 0 {
                i -= 1;
                if c[i] == z {
                    depth += 1;
                } else if c[i] == o {
                    if depth == 0 {
                        return Some(i);
                    }
                    depth -= 1;
                }
            }
            return None;
        }
    }
    None
}

// ---------------------------------------------------------------- text objects

/// A range of characters `[start, end)`; linewise ranges cover whole lines.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Span {
    pub start: usize,
    pub end: usize,
    pub linewise: bool,
}
impl Span {
    pub fn chars(start: usize, end: usize) -> Self {
        Self {
            start,
            end,
            linewise: false,
        }
    }
}

/// `iw`, `aw`, `iW`, `aW`, kept to the cursor's line.
pub(super) fn word_object(
    c: &[char],
    p: usize,
    count: usize,
    big: bool,
    around: bool,
) -> Option<Span> {
    let n = c.len();
    if n == 0 {
        return None;
    }
    let p = cluster_start(c, p.min(n - 1));
    let (ls, le) = (line_start(c, p), line_end(c, p));
    if p >= le {
        return None;
    }
    let cls = |i: usize| class(c[i], big);
    let run_end = |mut e: usize| {
        if e < le {
            let k = cls(e);
            while e < le && cls(e) == k {
                e += 1;
            }
        }
        e
    };
    let k = cls(p);
    let mut s = p;
    while s > ls && cls(s - 1) == k {
        s -= 1;
    }
    let mut e = run_end(p);
    if around {
        if k != 0 {
            let trailing = if e < le && cls(e) == 0 { run_end(e) } else { e };
            if trailing > e {
                e = trailing;
            } else {
                while s > ls && cls(s - 1) == 0 {
                    s -= 1;
                }
            }
        } else {
            e = run_end(e);
        }
    }
    for _ in 1..count.min(10_000) {
        if e >= le {
            break;
        }
        e = run_end(e);
        if around && e < le && cls(e) == 0 {
            e = run_end(e);
        } else if around && e < le && cls(e - 1) == 0 {
            e = run_end(e);
        }
    }
    Some(Span::chars(s, e))
}

/// `i"`, `a"` and the other quotes: the quoted text around the cursor on
/// its line, or the next one after it.
pub(super) fn quote_object(c: &[char], p: usize, q: char, around: bool) -> Option<Span> {
    let p = p.min(c.len());
    let (ls, le) = (line_start(c, p), line_end(c, p));
    let mut quotes = Vec::new();
    let mut i = ls;
    while i < le {
        if c[i] == '\\' {
            i += 2;
            continue;
        }
        if c[i] == q {
            quotes.push(i);
        }
        i += 1;
    }
    let pairs: Vec<(usize, usize)> = quotes.chunks_exact(2).map(|w| (w[0], w[1])).collect();
    let (a, b) = pairs
        .iter()
        .find(|(a, b)| *a <= p && p <= *b)
        .or_else(|| pairs.iter().find(|(a, _)| *a > p))
        .copied()?;
    if !around {
        return Some(Span::chars(a + 1, b));
    }
    let (mut s, mut e) = (a, b + 1);
    if e < le && matches!(c[e], ' ' | '\t') {
        while e < le && matches!(c[e], ' ' | '\t') {
            e += 1;
        }
    } else {
        while s > ls && matches!(c[s - 1], ' ' | '\t') {
            s -= 1;
        }
    }
    Some(Span::chars(s, e))
}

/// `i(`, `a(` and the other brackets, `count` levels out. Inside a block
/// whose brackets sit on their own lines, the inner object is its lines.
pub(super) fn bracket_object(
    c: &[char],
    p: usize,
    open: char,
    close: char,
    count: usize,
    around: bool,
) -> Option<Span> {
    let a = enclosing_open(c, p, open, close, count)?;
    let b = matching_close(c, a, open, close)?;
    if around {
        return Some(Span::chars(a, b + 1));
    }
    let mut s = a + 1;
    let mut e = b;
    if c.get(s) == Some(&'\n') {
        s += 1;
        let lb = line_start(c, b);
        if lb >= s && c[lb..b].iter().all(|x| matches!(x, ' ' | '\t')) {
            e = lb;
        }
    }
    Some(Span::chars(s.min(e), e))
}

/// `it`, `at`: the HTML element around the cursor, `count` levels out.
pub(super) fn tag_object(c: &[char], p: usize, count: usize, around: bool) -> Option<Span> {
    const MAX_TAGS: usize = 100_000;
    struct Tag {
        start: usize,
        end: usize,
        name: String,
        closing: bool,
    }
    let n = c.len();
    let mut tags = Vec::new();
    let mut i = 0;
    while i < n && tags.len() < MAX_TAGS {
        if c[i] != '<' {
            i += 1;
            continue;
        }
        let mut j = i + 1;
        let closing = c.get(j) == Some(&'/');
        if closing {
            j += 1;
        }
        let name_start = j;
        while j < n && (c[j].is_alphanumeric() || matches!(c[j], '-' | '_' | ':' | '.')) {
            j += 1;
        }
        if j == name_start {
            i += 1;
            continue;
        }
        let name: String = c[name_start..j].iter().collect::<String>().to_lowercase();
        let Some(gt) = (j..n).take(4096).find(|&k| c[k] == '>' || c[k] == '<') else {
            i = j;
            continue;
        };
        if c[gt] == '<' {
            i = gt;
            continue;
        }
        let self_closing = gt > 0 && c[gt - 1] == '/';
        if !self_closing {
            tags.push(Tag {
                start: i,
                end: gt + 1,
                name,
                closing,
            });
        }
        i = gt + 1;
    }
    let mut stack: Vec<usize> = Vec::new();
    let mut pairs: Vec<(usize, usize, usize, usize)> = Vec::new();
    for (k, t) in tags.iter().enumerate() {
        if !t.closing {
            stack.push(k);
        } else if let Some(at) = stack.iter().rposition(|&o| tags[o].name == t.name) {
            let o = &tags[stack[at]];
            pairs.push((o.start, o.end, t.start, t.end));
            stack.truncate(at);
        }
    }
    let mut around_p: Vec<_> = pairs.into_iter().filter(|q| q.0 <= p && p < q.3).collect();
    around_p.sort_by(|x, y| y.0.cmp(&x.0));
    let &(os, oe, cs, ce) = around_p.get(count.max(1) - 1)?;
    Some(if around {
        Span::chars(os, ce)
    } else {
        Span::chars(oe, cs)
    })
}

/// `is`, `as`.
pub(super) fn sentence_object(c: &[char], p: usize, count: usize, around: bool) -> Option<Span> {
    let n = c.len();
    if n == 0 {
        return None;
    }
    let starts = sentence_starts(c);
    let s = starts.iter().rev().find(|&&s| s <= p).copied().unwrap_or(0);
    let mut e = s;
    for _ in 0..count.clamp(1, 10_000) {
        e = starts.iter().find(|&&x| x > e).copied().unwrap_or(n);
    }
    if !around {
        while e > s && c[e - 1].is_whitespace() {
            e -= 1;
        }
    }
    (e > s).then_some(Span::chars(s, e))
}

/// `ip`, `ap`: lines of the paragraph (or the blank lines) around the
/// cursor, as a range of whole lines `(first, last)`.
pub(super) fn para_object(c: &[char], p: usize, count: usize, around: bool) -> (usize, usize) {
    let starts = line_starts(c);
    let last = starts.len() - 1;
    let l = line_of(c, p).min(last);
    let blank = |k: usize| blank_line(c, starts[k]);
    let mut first = l;
    let kind = blank(l);
    while first > 0 && blank(first - 1) == kind {
        first -= 1;
    }
    let mut end = l;
    let mut runs = count.clamp(1, 10_000) * if around { 2 } else { 1 };
    let mut k = kind;
    loop {
        while end < last && blank(end + 1) == k {
            end += 1;
        }
        runs -= 1;
        if runs == 0 || end >= last {
            break;
        }
        end += 1;
        k = blank(end);
    }
    if around && runs > 0 && !kind {
        // No blank lines after: take the ones before instead.
        while first > 0 && blank(first - 1) {
            first -= 1;
        }
    }
    (first, end)
}

pub(super) fn line_starts(c: &[char]) -> Vec<usize> {
    let mut out = vec![0];
    out.extend(
        c.iter()
            .enumerate()
            .filter(|(_, &x)| x == '\n')
            .map(|(i, _)| i + 1),
    );
    out
}
