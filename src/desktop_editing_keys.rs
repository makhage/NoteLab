//! Writing keys for the Write view, beyond what the text box does itself:
//!
//! - Return continues a list item, task or quote with the same indentation
//!   and marker; numbers count on and the rest of that list is renumbered.
//!   On an item holding only its marker, Return ends the list (or outdents a
//!   nested item). Shift-Return still makes a plain line break.
//! - Tab and Shift-Tab indent and outdent whole list items together with
//!   their nested lines, renumbering numbered lists. Outside lists Tab still
//!   moves the keyboard to the next control.
//! - Brackets and quotes pair as you type, a closing one steps over the same
//!   character, Backspace removes an empty pair, and typing a bracket, quote
//!   or emphasis mark over a selection wraps it. Never inside code; the
//!   palette turns all of this off.
//! - ⌥-click adds a caret; ⌥⌘↑ and ⌥⌘↓ add one on the line above or below.
//!   Edits then repeat at every caret through `desktop_multi.rs`.
//!
//! The text logic is pure (character selections in, `format::Edit` out) and
//! each result is applied as one undoable step through `apply_edit`.
use super::super::format::Edit;
use super::super::{multi, palette};
use super::*;
use std::cmp::Ordering;
use std::hash::{Hash, Hasher};
use std::ops::Range;

/// Lines a list may reach above and below the edited lines.
const SCAN: usize = 4096;

/// Typed characters that open a pair, with the character that closes it.
const PAIRS: [(char, char); 5] = [('(', ')'), ('[', ']'), ('{', '}'), ('"', '"'), ('`', '`')];
/// Editing slice: Markdown marks that pair when typed twice (`**`, `==`, `~~`).
const DOUBLED: [char; 3] = ['*', '=', '~'];

/// Editing slice: which pairs are on. Brackets and quotes follow "Pair
/// brackets and quotes"; backticks and the doubled marks follow "Pair
/// Markdown syntax".
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::desktop) struct Pairs {
    pub brackets: bool,
    pub markdown: bool,
}
impl Pairs {
    #[cfg(test)]
    const ALL: Self = Self {
        brackets: true,
        markdown: true,
    };
    fn allows(self, ch: char) -> bool {
        if ch == '`' || DOUBLED.contains(&ch) || ch == '_' {
            self.markdown
        } else {
            self.brackets
        }
    }
}

/// Editing slice: how Tab nests list items (Settings → Writing).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::desktop) struct Indent {
    /// A tab per level (unless the list already nests with spaces).
    pub tabs: bool,
    /// Spaces per level otherwise.
    pub width: usize,
}
impl Default for Indent {
    fn default() -> Self {
        Self {
            tabs: true,
            width: 4,
        }
    }
}
/// Typed over a selection, these wrap it instead of replacing it.
const WRAPS: [char; 9] = ['(', '[', '{', '"', '`', '*', '_', '=', '~'];

fn byte_at(text: &str, chars: usize) -> usize {
    text.char_indices()
        .nth(chars)
        .map_or(text.len(), |(b, _)| b)
}
fn chars(s: &str) -> usize {
    s.chars().count()
}
fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}
/// Display columns of indentation, with tab stops every four.
fn columns(s: &str) -> usize {
    s.chars()
        .fold(0, |w, c| if c == '\t' { w + 4 - w % 4 } else { w + 1 })
}

// ---------------------------------------------------------------- list lines

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Marker {
    /// `-`, `*` or `+`.
    Bullet,
    /// A bullet with `[ ]`, `[x]` or `[X]`.
    Task,
    /// The number, the byte length of its digits, and `.` or `)`.
    Ordered(u64, usize, u8),
}

/// How one line starts: quote markers, indentation, then a list marker.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Line {
    /// End of the quote markers (`> > `); 0 without a quote.
    quote: usize,
    depth: usize,
    /// End of the indentation after the quote markers.
    lead: usize,
    marker: Option<Marker>,
    /// Where the line's own text starts, after the marker and its spaces.
    body: usize,
}

impl Line {
    fn parse(line: &str) -> Self {
        let b = line.as_bytes();
        let ws = |mut i: usize| {
            while matches!(b.get(i), Some(b' ' | b'\t')) {
                i += 1;
            }
            i
        };
        let (mut quote, mut depth) = (0, 0);
        loop {
            let i = ws(quote);
            if b.get(i) != Some(&b'>') {
                break;
            }
            quote = i + 1;
            if b.get(quote) == Some(&b' ') {
                quote += 1;
            }
            depth += 1;
        }
        let lead = ws(quote);
        let (marker, body) = match marker_at(line, lead) {
            Some((m, body)) => (Some(m), body),
            None => (None, lead),
        };
        Self {
            quote,
            depth,
            lead,
            marker,
            body,
        }
    }
    /// A list item or a quoted line: Return continues these.
    fn is_item(&self) -> bool {
        self.marker.is_some() || self.depth > 0
    }
    fn width(&self, line: &str) -> usize {
        columns(&line[self.quote..self.lead])
    }
    fn blank(&self, line: &str) -> bool {
        self.marker.is_none() && line[self.lead..].trim().is_empty()
    }
}

/// The list marker at byte `i`, with where the item's text starts.
fn marker_at(line: &str, i: usize) -> Option<(Marker, usize)> {
    let b = line.as_bytes();
    let spaced = |j: usize| matches!(b.get(j), Some(b' ' | b'\t'));
    let after = |mut j: usize| {
        while spaced(j) {
            j += 1;
        }
        j
    };
    let c = *b.get(i)?;
    match c {
        b'-' | b'*' | b'+' if spaced(i + 1) => {
            // `- - -` and `* * *` are rules, not lists.
            let rest = &line[i..];
            if rest.bytes().filter(|x| *x == c).count() >= 3
                && rest.bytes().all(|x| x == c || x == b' ' || x == b'\t')
            {
                return None;
            }
            let j = after(i + 1);
            let task = ["[ ]", "[x]", "[X]"]
                .iter()
                .any(|t| line[j..].starts_with(t));
            if task && (j + 3 == b.len() || spaced(j + 3)) {
                return Some((Marker::Task, after(j + 3)));
            }
            Some((Marker::Bullet, j))
        }
        b'0'..=b'9' => {
            let digits = b[i..].iter().take_while(|x| x.is_ascii_digit()).count();
            let delim = *b.get(i + digits)?;
            if digits > 9 || !matches!(delim, b'.' | b')') || !spaced(i + digits + 1) {
                return None;
            }
            let n = line[i..i + digits].parse().ok()?;
            Some((Marker::Ordered(n, digits, delim), after(i + digits + 1)))
        }
        _ => None,
    }
}

/// Whether a fenced code block is still open after these lines.
fn fenced<'a>(lines: impl Iterator<Item = &'a str>) -> bool {
    let mut open: Option<(char, usize)> = None;
    for l in lines {
        let t = l.trim_start_matches([' ', '\t']);
        let Some(c) = t.chars().next().filter(|c| *c == '`' || *c == '~') else {
            continue;
        };
        let n = t.chars().take_while(|x| *x == c).count();
        if n < 3 {
            continue;
        }
        match open {
            None => open = Some((c, n)),
            Some((oc, on)) if oc == c && n >= on && t[n..].trim().is_empty() => open = None,
            _ => {}
        }
    }
    open.is_some()
}

/// The text with its line starts.
struct Doc<'a> {
    text: &'a str,
    starts: Vec<usize>,
}

impl<'a> Doc<'a> {
    fn new(text: &'a str) -> Self {
        let mut starts = vec![0];
        starts.extend(text.match_indices('\n').map(|(i, _)| i + 1));
        Self { text, starts }
    }
    fn len(&self) -> usize {
        self.starts.len()
    }
    fn end(&self, i: usize) -> usize {
        self.starts.get(i + 1).map_or(self.text.len(), |s| s - 1)
    }
    fn line(&self, i: usize) -> &'a str {
        &self.text[self.starts[i]..self.end(i)]
    }
    fn line_of(&self, byte: usize) -> usize {
        self.starts.partition_point(|&s| s <= byte) - 1
    }
    /// First and last line a selection touches; one that ends at the start
    /// of a line leaves that line out.
    fn touched(&self, a: usize, b: usize) -> (usize, usize) {
        let first = self.line_of(a);
        let mut last = self.line_of(b);
        if b > a && last > first && self.starts[last] == b {
            last -= 1;
        }
        (first, last)
    }
    fn in_fence(&self, i: usize) -> bool {
        fenced((0..i).map(|k| self.line(k)))
    }
    /// The lines of the list around `first..=last`: items, quoted and
    /// indented lines and blank lines, up to a plain paragraph.
    fn block(&self, first: usize, last: usize) -> Range<usize> {
        let part = |k: usize| {
            let l = self.line(k);
            let p = Line::parse(l);
            p.is_item() || p.blank(l) || p.width(l) > 0
        };
        let mut lo = first;
        while lo > 0 && first - lo < SCAN && part(lo - 1) {
            lo -= 1;
        }
        let mut hi = last + 1;
        while hi < self.len() && hi - last < SCAN && part(hi) {
            hi += 1;
        }
        lo..hi
    }
    /// The text with the lines in `range` replaced.
    fn splice(&self, range: &Range<usize>, lines: &[String]) -> String {
        let (s, e) = (self.starts[range.start], self.end(range.end - 1));
        let mut out = String::with_capacity(self.text.len() + 64);
        out.push_str(&self.text[..s]);
        out.push_str(&lines.join("\n"));
        out.push_str(&self.text[e..]);
        out
    }
    /// Where old byte `p` lands after `splice` with the same number of lines:
    /// on a rewritten line it keeps its distance from the line's end.
    fn map(&self, range: &Range<usize>, lines: &[String], p: usize) -> usize {
        let k = self.line_of(p);
        if k < range.start {
            return p;
        }
        let s = self.starts[range.start];
        if k >= range.end {
            let new_len = lines.iter().map(|l| l.len() + 1).sum::<usize>() - 1;
            return p + new_len - (self.end(range.end - 1) - s);
        }
        let r = k - range.start;
        let line = &lines[r];
        let mut off = line.len().saturating_sub(self.end(k) - p);
        while !line.is_char_boundary(off) {
            off -= 1;
        }
        s + lines[..r].iter().map(|l| l.len() + 1).sum::<usize>() + off
    }
}

/// Visit the numbered items of `lines` in list order. `assign(line, number,
/// open)` returns the number the item gets; `open` is the next number and
/// whether a blank line came since, when the item continues a numbering at
/// its level.
fn walk<S: AsRef<str>>(
    lines: &[S],
    mut assign: impl FnMut(usize, u64, Option<(u64, bool)>) -> u64,
) {
    struct Level {
        depth: usize,
        width: usize,
        ordered: Option<(u8, u64)>,
        blank: bool,
    }
    let mut stack: Vec<Level> = Vec::new();
    for (i, line) in lines.iter().enumerate() {
        let line = line.as_ref();
        let p = Line::parse(line);
        if p.blank(line) {
            stack.iter_mut().for_each(|l| l.blank = true);
            continue;
        }
        if stack.last().is_some_and(|l| l.depth != p.depth) {
            stack.clear();
        }
        let w = p.width(line);
        let Some(marker) = p.marker else {
            // Text at or left of a level ends that level's list.
            stack.retain(|l| l.width < w);
            continue;
        };
        while stack.last().is_some_and(|l| l.width > w) {
            stack.pop();
        }
        if stack.last().is_none_or(|l| l.width < w) {
            stack.push(Level {
                depth: p.depth,
                width: w,
                ordered: None,
                blank: false,
            });
            if let Marker::Ordered(n, _, delim) = marker {
                let m = assign(i, n, None);
                stack.last_mut().unwrap().ordered = Some((delim, m + 1));
            }
            continue;
        }
        let level = stack.last_mut().unwrap();
        match marker {
            Marker::Ordered(n, _, delim) => {
                let open = level
                    .ordered
                    .filter(|(d, _)| *d == delim)
                    .map(|(_, next)| (next, level.blank));
                let m = assign(i, n, open);
                level.ordered = Some((delim, m + 1));
            }
            _ => level.ordered = None,
        }
        level.blank = false;
    }
}

/// Numbered items that begin a numbering of their own: the first at their
/// level, or one after a blank line that does not count on.
fn sequence_starts(lines: &[&str]) -> Vec<bool> {
    let mut first = vec![false; lines.len()];
    walk(lines, |i, n, open| {
        first[i] = open.is_none_or(|(next, blank)| blank && n != next);
        n
    });
    first
}

/// Number every list consecutively. Items for which `keep` holds start a
/// numbering at their own number; other items count on from the item
/// before at their level, or start at 1.
fn renumber(lines: &mut [String], keep: impl Fn(usize) -> bool) {
    let mut fixes = Vec::new();
    walk(&*lines, |i, n, open| {
        let m = match open {
            _ if keep(i) => n,
            Some((next, _)) => next,
            None => 1,
        };
        if m != n {
            fixes.push((i, m));
        }
        m
    });
    for (i, m) in fixes {
        let p = Line::parse(&lines[i]);
        if let Some(Marker::Ordered(_, digits, _)) = p.marker {
            lines[i].replace_range(p.lead..p.lead + digits, &m.to_string());
        }
    }
}

/// The line after item `k` that its nested lines end before.
fn subtree_end(lines: &[&str], k: usize) -> usize {
    let p = Line::parse(lines[k]);
    let w = p.width(lines[k]);
    let mut end = k + 1;
    for (j, l) in lines.iter().enumerate().skip(k + 1) {
        let q = Line::parse(l);
        if q.blank(l) {
            continue;
        }
        if q.depth != p.depth || q.width(l) <= w {
            break;
        }
        end = j + 1;
    }
    end
}

/// The item before `k` at the same level, which `k` would nest under.
fn previous_sibling(lines: &[&str], k: usize) -> Option<Line> {
    let p = Line::parse(lines[k]);
    let w = p.width(lines[k]);
    for j in (0..k).rev() {
        let q = Line::parse(lines[j]);
        if q.blank(lines[j]) {
            continue;
        }
        let qw = q.width(lines[j]);
        if q.depth != p.depth || qw < w {
            return None;
        }
        if qw == w {
            return q.marker.is_some().then_some(q);
        }
    }
    None
}

/// One level of nesting: a tab, unless this list already nests with spaces,
/// then as many spaces as the sibling's marker takes. With spaces chosen in
/// settings: that many spaces, at least the sibling's marker width.
fn indent_unit(lines: &[&str], sibling: Line, indent: Indent) -> String {
    let marker = match sibling.marker {
        Some(Marker::Ordered(_, digits, _)) => digits + 2,
        _ => 2,
    };
    if !indent.tabs {
        return " ".repeat(indent.width.max(marker));
    }
    let spaces = lines
        .iter()
        .map(|l| (l, Line::parse(l)))
        .find(|(_, q)| q.marker.is_some() && q.lead > q.quote)
        .is_some_and(|(l, q)| !l[q.quote..q.lead].contains('\t'));
    if spaces {
        " ".repeat(marker)
    } else {
        "\t".into()
    }
}

/// Indentation with `amount` columns taken from its start.
fn remove_columns(indent: &str, amount: usize) -> String {
    let (mut col, mut cut) = (0, 0);
    for (i, c) in indent.char_indices() {
        if col >= amount {
            break;
        }
        col = if c == '\t' {
            col + 4 - col % 4
        } else {
            col + 1
        };
        cut = i + c.len_utf8();
    }
    let mut out = " ".repeat(col.saturating_sub(amount));
    out.push_str(&indent[cut..]);
    out
}

/// The marker a new item after this one starts with, after the same quote
/// markers and indentation: the next number, an open task box.
fn continuation(line: &str, p: &Line) -> String {
    let mut out = line[..p.lead].to_owned();
    let marker = &line[p.lead..p.body];
    match p.marker {
        None => {}
        Some(Marker::Bullet) => out.push_str(marker),
        Some(Marker::Task) => {
            let k = marker.find('[').unwrap_or(0);
            out.push_str(&marker[..k]);
            out.push_str("[ ]");
            out.push_str(&marker[k + 3..]);
        }
        Some(Marker::Ordered(n, digits, _)) => {
            out.push_str(&(n + 1).to_string());
            out.push_str(&marker[digits..]);
        }
    }
    if p.marker.is_some() && !out.ends_with([' ', '\t']) {
        out.push(' ');
    }
    out
}

// ---------------------------------------------------------------- keys

/// What a key does here: leave it to the text box, swallow it, or edit.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Outcome {
    Pass,
    Swallow,
    Edit(Edit),
}

/// Return in a list item or quote. `None` leaves the plain line break.
pub(super) fn on_return(text: &str, sel: (usize, usize)) -> Option<Edit> {
    let (from, to) = (sel.0.min(sel.1), sel.0.max(sel.1));
    let (a, b) = (byte_at(text, from), byte_at(text, to));
    // Return replaces a selection: decide on the text without it.
    let joined;
    let text = if a < b {
        joined = format!("{}{}", &text[..a], &text[b..]);
        joined.as_str()
    } else {
        text
    };
    let doc = Doc::new(text);
    let i = doc.line_of(a);
    let line = doc.line(i);
    let at = a - doc.starts[i];
    let p = Line::parse(line);
    if !p.is_item() || at < p.body || doc.in_fence(i) {
        return None;
    }
    if line[p.body..].trim().is_empty() {
        // Only the marker: end the list, or step a nested item out a level.
        if p.marker.is_some() && p.width(line) > 0 {
            return match on_tab(text, (from, from), true) {
                Outcome::Edit(edit) => Some(edit),
                _ => None,
            };
        }
        let kept = if p.marker.is_some() {
            line[..p.lead].to_owned()
        } else if p.depth > 1 {
            let q = &line[..p.quote];
            let k = q.rfind('>').unwrap_or(0);
            let rest = &q[k + 1..];
            format!("{}{}", &q[..k], rest.strip_prefix(' ').unwrap_or(rest))
        } else {
            String::new()
        };
        let start = doc.starts[i];
        let out = format!("{}{kept}{}", &text[..start], &text[doc.end(i)..]);
        let caret = chars(&text[..start]) + chars(&kept);
        return Some(Edit {
            text: out,
            selection: (caret, caret),
        });
    }
    let range = doc.block(i, i);
    let old: Vec<&str> = range.clone().map(|k| doc.line(k)).collect();
    let k = i - range.start;
    let carried = line[at..].trim_start_matches([' ', '\t']);
    let mut lines: Vec<String> = old.iter().map(|l| (*l).to_owned()).collect();
    lines[k] = line[..at].to_owned();
    lines.insert(k + 1, format!("{}{carried}", continuation(line, &p)));
    let starts = sequence_starts(&old);
    renumber(&mut lines, |j| match j.cmp(&(k + 1)) {
        Ordering::Less => starts[j],
        Ordering::Equal => false,
        Ordering::Greater => starts[j - 1],
    });
    let caret = doc.starts[range.start]
        + lines[..=k].iter().map(|l| l.len() + 1).sum::<usize>()
        + lines[k + 1].len()
        - carried.len();
    let out = doc.splice(&range, &lines);
    let caret = chars(&out[..caret]);
    Some(Edit {
        text: out,
        selection: (caret, caret),
    })
}

/// Whether Tab would act on the list item(s) under this selection. Reads
/// only the touched lines and the text before them, without allocating.
pub(super) fn tab_applies(text: &str, sel: (usize, usize)) -> bool {
    let (from, to) = (sel.0.min(sel.1), sel.0.max(sel.1));
    let (a, mut b) = (byte_at(text, from), byte_at(text, to));
    let start = text[..a].rfind('\n').map_or(0, |i| i + 1);
    // A selection ending at the start of a line leaves that line out.
    if b > a && text[..b].ends_with('\n') {
        b -= 1;
    }
    let end = text[b..].find('\n').map_or(text.len(), |i| b + i);
    text[start..end]
        .split('\n')
        .any(|l| Line::parse(l).marker.is_some())
        && !fenced(text[..start].split('\n'))
}

/// Tab (or Shift-Tab with `outdent`) on list items: each touched item moves
/// a level with its nested lines, and numbered lists are renumbered.
pub(super) fn on_tab(text: &str, sel: (usize, usize), outdent: bool) -> Outcome {
    on_tab_with(text, sel, outdent, Indent::default())
}

/// `on_tab` with the indentation chosen in settings (editing slice).
pub(super) fn on_tab_with(
    text: &str,
    sel: (usize, usize),
    outdent: bool,
    indent: Indent,
) -> Outcome {
    let (unit_style, unit_width) = (indent, indent.width);
    let (from, to) = (sel.0.min(sel.1), sel.0.max(sel.1));
    let (a, b) = (byte_at(text, from), byte_at(text, to));
    let doc = Doc::new(text);
    let (first, last) = doc.touched(a, b);
    let items: Vec<usize> = (first..=last)
        .filter(|&k| Line::parse(doc.line(k)).marker.is_some())
        .collect();
    if items.is_empty() || doc.in_fence(first) {
        return Outcome::Pass;
    }
    let range = doc.block(first, last);
    let old: Vec<&str> = range.clone().map(|k| doc.line(k)).collect();
    let mut lines: Vec<String> = old.iter().map(|l| (*l).to_owned()).collect();
    // Items nested in an earlier touched item move with it.
    let mut tops = Vec::new();
    let mut covered = 0;
    for k in items.into_iter().map(|k| k - range.start) {
        if k >= covered {
            covered = subtree_end(&old, k);
            tops.push((k, covered));
        }
    }
    if outdent {
        for &(k, end) in &tops {
            let p = Line::parse(old[k]);
            let w = p.width(old[k]);
            if w == 0 {
                continue;
            }
            let parent = (0..k).rev().find_map(|j| {
                let q = Line::parse(old[j]);
                let qw = q.width(old[j]);
                (q.marker.is_some() && q.depth == p.depth && qw < w).then_some(qw)
            });
            let amount = parent.map_or_else(
                || {
                    let indent = &old[k][p.quote..p.lead];
                    if indent.starts_with('\t') {
                        4
                    } else {
                        indent
                            .bytes()
                            .take_while(|c| *c == b' ')
                            .count()
                            .clamp(1, unit_width.max(4))
                    }
                },
                |pw| w - pw,
            );
            for j in k..end {
                let q = Line::parse(old[j]);
                if !q.blank(old[j]) {
                    lines[j] = format!(
                        "{}{}{}",
                        &old[j][..q.quote],
                        remove_columns(&old[j][q.quote..q.lead], amount),
                        &old[j][q.lead..]
                    );
                }
            }
        }
    } else {
        let Some(sibling) = previous_sibling(&old, tops[0].0) else {
            // The first item of a list has nothing to nest under.
            return Outcome::Swallow;
        };
        let unit = indent_unit(&old, sibling, unit_style);
        for &(k, end) in &tops {
            for j in k..end {
                let q = Line::parse(old[j]);
                if !q.blank(old[j]) {
                    lines[j].insert_str(q.quote, &unit);
                }
            }
        }
    }
    let starts = sequence_starts(&old);
    let moved: Vec<bool> = lines.iter().zip(&old).map(|(n, o)| n != o).collect();
    renumber(&mut lines, |j| starts[j] && !moved[j]);
    let out = doc.splice(&range, &lines);
    if out == text {
        return Outcome::Swallow;
    }
    // Both ends keep their place in the text, and which end is the caret.
    let (s0, s1) = (byte_at(text, sel.0), byte_at(text, sel.1));
    let (n0, n1) = (doc.map(&range, &lines, s0), doc.map(&range, &lines, s1));
    Outcome::Edit(Edit {
        selection: (chars(&out[..n0]), chars(&out[..n1])),
        text: out,
    })
}

/// Inside inline code on this line (odd backticks before) or a fence.
fn in_code(text: &str, a: usize) -> bool {
    let start = text[..a].rfind('\n').map_or(0, |i| i + 1);
    text[start..a].matches('`').count() % 2 == 1 || fenced(text[..start].split('\n'))
}

/// A typed character that pairs, steps over its closing twin, or wraps the
/// selection. `None` leaves ordinary typing.
#[cfg(test)]
pub(super) fn on_char(text: &str, sel: (usize, usize), ch: char) -> Option<Edit> {
    on_char_with(text, sel, ch, Pairs::ALL)
}

/// `on_char` with only the pairs turned on in settings (editing slice):
/// also `**`, `==` and `~~`, which pair when their second mark is typed
/// and step over their closing marks, by the same rules as brackets.
pub(super) fn on_char_with(
    text: &str,
    sel: (usize, usize),
    ch: char,
    pairs: Pairs,
) -> Option<Edit> {
    if !pairs.allows(ch) {
        return None;
    }
    let (from, to) = (sel.0.min(sel.1), sel.0.max(sel.1));
    let (a, b) = (byte_at(text, from), byte_at(text, to));
    let close = PAIRS.iter().find(|p| p.0 == ch).map(|p| p.1);
    if a == b && DOUBLED.contains(&ch) && !in_code(text, a) {
        return doubled(text, a, from, ch);
    }
    if a < b {
        if !WRAPS.contains(&ch) || in_code(text, a) {
            return None;
        }
        let close = close.unwrap_or(ch);
        return Some(Edit {
            text: format!("{}{ch}{}{close}{}", &text[..a], &text[a..b], &text[b..]),
            // The caret stays at the same end of the selection.
            selection: (sel.0 + 1, sel.1 + 1),
        });
    }
    let next = text[a..].chars().next();
    let prev = text[..a].chars().next_back();
    let code = in_code(text, a);
    // A closing backtick ends the code span it is typed in.
    if next == Some(ch) && PAIRS.iter().any(|p| p.1 == ch) && (!code || ch == '`') {
        return Some(Edit {
            text: text.to_owned(),
            selection: (from + 1, from + 1),
        });
    }
    let close = close?;
    if code || next.is_some_and(is_word) {
        return None;
    }
    // A quote after a word closes it; a third backtick makes a fence.
    if (ch == '"' || ch == '`') && prev.is_some_and(|p| is_word(p) || p == ch) {
        return None;
    }
    Some(Edit {
        text: format!("{}{ch}{close}{}", &text[..a], &text[a..]),
        selection: (from + 1, from + 1),
    })
}

/// Editing slice: a doubled mark typed with no selection at byte `a`
/// (character `from`): the second of `**` adds the closing `**`; a mark
/// typed before the closing marks of a pair steps over one of them.
fn doubled(text: &str, a: usize, from: usize, ch: char) -> Option<Edit> {
    let before = text[..a].chars().rev().take_while(|c| *c == ch).count();
    let after = text[a..].chars().take_while(|c| *c == ch).count();
    if after >= 1 && before + after == 2 {
        return Some(Edit {
            text: text.to_owned(),
            selection: (from + 1, from + 1),
        });
    }
    let next = text[a..].chars().next();
    let lone = before == 1 && after == 0 && !next.is_some_and(is_word);
    // The mark before must start a word, not end one (`a*` is not `**`).
    let opens = text[..a - usize::from(before == 1)]
        .chars()
        .next_back()
        .is_none_or(|c| !is_word(c));
    if !(lone && opens) {
        return None;
    }
    Some(Edit {
        text: format!("{}{ch}{ch}{ch}{}", &text[..a], &text[a..]),
        selection: (from + 1, from + 1),
    })
}

/// Backspace between an empty pair removes both halves.
#[cfg(test)]
pub(super) fn on_backspace(text: &str, sel: (usize, usize)) -> Option<Edit> {
    on_backspace_with(text, sel, Pairs::ALL)
}

/// `on_backspace` with the pairs turned on in settings (editing slice): an
/// empty `****`, `====` or `~~~~` goes in one Backspace.
pub(super) fn on_backspace_with(text: &str, sel: (usize, usize), pairs: Pairs) -> Option<Edit> {
    if sel.0 != sel.1 || sel.0 == 0 {
        return None;
    }
    let a = byte_at(text, sel.0);
    let prev = text[..a].chars().next_back()?;
    let next = text[a..].chars().next()?;
    if pairs.markdown && prev == next && DOUBLED.contains(&prev) {
        let before = text[..a].chars().rev().take_while(|c| *c == prev).count();
        let after = text[a..].chars().take_while(|c| *c == prev).count();
        if before == 2 && after == 2 {
            return Some(Edit {
                text: format!("{}{}", &text[..a - 2], &text[a + 2..]),
                selection: (sel.0 - 2, sel.0 - 2),
            });
        }
    }
    if !PAIRS.contains(&(prev, next)) || !pairs.allows(prev) {
        return None;
    }
    let start = text[..a].rfind('\n').map_or(0, |i| i + 1);
    if fenced(text[..start].split('\n')) {
        return None;
    }
    Some(Edit {
        text: format!(
            "{}{}",
            &text[..a - prev.len_utf8()],
            &text[a + next.len_utf8()..]
        ),
        selection: (sel.0 - 1, sel.0 - 1),
    })
}

/// The one editing event this frame, if there is exactly one: keys are
/// only taken over when nothing else could reorder them.
fn single_edit(ctx: &egui::Context) -> Option<egui::Event> {
    use egui::{Event, Key};
    ctx.input(|i| {
        let mut edits = i.events.iter().filter(|e| match e {
            Event::Text(t) | Event::Paste(t) => !t.is_empty(),
            Event::Cut | Event::Ime(_) => true,
            Event::Key {
                key,
                pressed: true,
                modifiers,
                ..
            } => {
                matches!(key, Key::Enter | Key::Tab | Key::Backspace | Key::Delete)
                    || (modifiers.command && matches!(key, Key::Z | Key::Y))
            }
            _ => false,
        });
        let first = edits.next()?;
        edits.next().is_none().then(|| first.clone())
    })
}

fn consume(ctx: &egui::Context, event: &egui::Event) {
    ctx.input_mut(|i| {
        if let Some(k) = i.events.iter().position(|e| e == event) {
            i.events.remove(k);
        }
    });
}

impl NoteLabApp {
    /// Before the text box reads keys: smart lists, list indentation,
    /// pairing and added carets. `suggesting` tells whether link suggestions
    /// were open before their own keys ran; Return and Tab are theirs then.
    /// Returns whether the note text had the keyboard.
    pub(super) fn editing_keys(&mut self, ctx: &egui::Context, id: &str, suggesting: bool) -> bool {
        let composing = self.link_editor.ime_active;
        self.editing_keys_in(ctx, id, editor_id(id), suggesting, composing)
    }

    /// `editing_keys` for any editor of the note: the main one, or the
    /// split's (`desktop_split.rs`). `composing` is true while an input
    /// method is composing text; keys are left to it then.
    pub(in crate::desktop) fn editing_keys_in(
        &mut self,
        ctx: &egui::Context,
        id: &str,
        editor: egui::Id,
        suggesting: bool,
        composing: bool,
    ) -> bool {
        if !ctx.memory(|m| m.has_focus(editor)) {
            return false;
        }
        let both = egui::Modifiers::ALT | egui::Modifiers::COMMAND;
        for (key, down) in [(egui::Key::ArrowUp, false), (egui::Key::ArrowDown, true)] {
            if ctx.input_mut(|i| i.consume_key(both, key)) {
                self.add_caret_line_in(ctx, id, editor, down);
            }
        }
        // With extra carets, every key edits each of them plainly.
        if multi::load_in(ctx, id, editor).is_some() || composing {
            return true;
        }
        let Some(event) = single_edit(ctx) else {
            return true;
        };
        let Some(range) =
            egui::text_edit::TextEditState::load(ctx, editor).and_then(|s| s.cursor.char_range())
        else {
            return true;
        };
        let Some(text) = self.buffers.get(id).map(|b| b.text.as_str()) else {
            return true;
        };
        let sel = (range.secondary.index, range.primary.index);
        // Editing slice: Markdown pairs and indentation from settings.
        let writing = &self.notebook_settings.settings.editor;
        let pairs = Pairs {
            brackets: !palette::view_flag(ctx, palette::VIEW_NO_AUTOPAIR),
            markdown: writing.pair_markdown,
        };
        let indent = super::super::editing::indent(writing);
        let pairing = pairs.brackets || pairs.markdown;
        // Settings slice: smart lists can be turned off.
        let lists = !palette::view_flag(ctx, palette::VIEW_NO_SMART_LISTS);
        let edit = |e: Option<Edit>| e.map_or(Outcome::Pass, Outcome::Edit);
        let outcome = match &event {
            egui::Event::Key {
                key: egui::Key::Enter,
                modifiers,
                ..
            } if lists && modifiers.is_none() && !suggesting => edit(on_return(text, sel)),
            egui::Event::Key {
                key: egui::Key::Tab,
                modifiers,
                ..
            } if lists
                && !suggesting
                && (modifiers.is_none() || *modifiers == egui::Modifiers::SHIFT) =>
            {
                on_tab_with(text, sel, modifiers.shift, indent)
            }
            egui::Event::Key {
                key: egui::Key::Backspace,
                modifiers,
                ..
            } if pairing && modifiers.is_none() => edit(on_backspace_with(text, sel, pairs)),
            egui::Event::Text(t) if pairing => {
                let mut typed = t.chars();
                match (typed.next(), typed.next()) {
                    (Some(c), None) => edit(on_char_with(text, sel, c, pairs)),
                    _ => Outcome::Pass,
                }
            }
            _ => Outcome::Pass,
        };
        match outcome {
            Outcome::Pass => {}
            Outcome::Swallow => consume(ctx, &event),
            Outcome::Edit(e) => {
                consume(ctx, &event);
                self.apply_edit_in(ctx, id, editor, e);
            }
        }
        true
    }

    /// After the text box ran: an ⌥-click it treated as a caret move becomes
    /// an added caret and the main caret goes back; and while the caret is
    /// in a list, Tab stays in the text for the next frame.
    pub(super) fn after_editing(
        &mut self,
        ctx: &egui::Context,
        id: &str,
        focused: bool,
        prior: Option<CCursorRange>,
        out: &mut egui::text_edit::TextEditOutput,
    ) {
        self.after_editing_in(ctx, id, editor_id(id), focused, prior, out);
    }

    /// `after_editing` for any editor of the note (see `editing_keys_in`).
    pub(in crate::desktop) fn after_editing_in(
        &mut self,
        ctx: &egui::Context,
        id: &str,
        editor: egui::Id,
        focused: bool,
        prior: Option<CCursorRange>,
        out: &mut egui::text_edit::TextEditOutput,
    ) {
        let slot = egui::Id::new(("option_click", id)).with(editor);
        let (pressed, down, released, alt) = ctx.input(|i| {
            let m = i.modifiers;
            (
                i.pointer.primary_pressed(),
                i.pointer.primary_down(),
                i.pointer.primary_released(),
                m.alt && !m.command && !m.ctrl && !m.shift,
            )
        });
        // A click still held (or let go this frame) since its ⌥-press.
        let mut hold: Option<CCursorRange> = ctx
            .data(|d| d.get_temp(slot))
            .flatten()
            .filter(|_| down || released);
        if pressed && alt && focused && out.response.contains_pointer() {
            let clicked = out.state.cursor.char_range();
            if let (Some(prior), Some(clicked), Some(b)) = (prior, clicked, self.buffers.get(id)) {
                let at = byte_at(&b.text, clicked.primary.index);
                let (x, y) = (prior.primary.index, prior.secondary.index);
                let primary = byte_at(&b.text, x.min(y))..byte_at(&b.text, x.max(y));
                let count = multi::toggle_caret(ctx, id, editor, at, primary);
                self.notice = Some(if count > 1 {
                    format!("{count} carets. Type to edit them all; Escape for one.")
                } else {
                    "One caret.".into()
                });
                hold = Some(prior);
            }
        }
        if let Some(prior) = hold {
            // Until the button is released, the main caret stays put.
            out.state.cursor.set_char_range(Some(prior));
            out.state.clone().store(ctx, editor);
            out.cursor_range = Some(egui::text_selection::CursorRange {
                primary: out.galley.from_ccursor(prior.primary),
                secondary: out.galley.from_ccursor(prior.secondary),
            });
            if !down {
                hold = None;
            }
        }
        ctx.data_mut(|d| d.insert_temp(slot, hold));
        // Tab moves focus at the start of a frame unless the focused widget
        // asked to keep it, so ask while the caret is in a list.
        let lists = !palette::view_flag(ctx, palette::VIEW_NO_SMART_LISTS);
        if out.response.has_focus() && lists {
            if let Some(range) = out.state.cursor.char_range() {
                if self.caret_in_list(ctx, id, editor, range) {
                    ctx.memory_mut(|m| {
                        m.set_focus_lock_filter(
                            editor,
                            egui::EventFilter {
                                tab: true,
                                horizontal_arrows: true,
                                vertical_arrows: true,
                                escape: false,
                            },
                        )
                    });
                }
            }
        }
    }

    /// `tab_applies` for the current caret, recomputed only after the text
    /// or caret changes.
    fn caret_in_list(
        &self,
        ctx: &egui::Context,
        id: &str,
        editor: egui::Id,
        range: CCursorRange,
    ) -> bool {
        let Some(b) = self.buffers.get(id) else {
            return false;
        };
        let mut h = std::collections::hash_map::DefaultHasher::new();
        (
            id,
            editor,
            range.primary.index,
            range.secondary.index,
            b.text.len(),
            self.editor_activity,
        )
            .hash(&mut h);
        let key = h.finish();
        let slot = egui::Id::new("editing_keys_list_caret");
        if let Some((k, v)) = ctx.data(|d| d.get_temp::<(u64, bool)>(slot)) {
            if k == key {
                return v;
            }
        }
        let v = tab_applies(&b.text, (range.secondary.index, range.primary.index));
        ctx.data_mut(|d| d.insert_temp(slot, (key, v)));
        v
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Text with `|` marking the caret, or `[` `]` around a selection.
    fn at(marked: &str) -> (String, (usize, usize)) {
        let mut text = String::new();
        let (mut a, mut b) = (None, None);
        for c in marked.chars() {
            match c {
                '|' => {
                    a = Some(chars(&text));
                    b = a;
                }
                '‹' => a = Some(chars(&text)),
                '›' => b = Some(chars(&text)),
                _ => text.push(c),
            }
        }
        (text, (a.unwrap(), b.unwrap()))
    }
    /// The edit shown with `|` (or `‹…›` for a selection).
    fn shown(e: &Edit) -> String {
        let (a, b) = e.selection;
        let mut out = String::new();
        for (i, c) in e.text.chars().chain(std::iter::once('\0')).enumerate() {
            if a == b && i == a {
                out.push('|');
            } else if a != b && i == a.min(b) {
                out.push('‹');
            } else if a != b && i == a.max(b) {
                out.push('›');
            }
            if c != '\0' {
                out.push(c);
            }
        }
        out
    }
    fn ret(marked: &str) -> Option<String> {
        let (text, sel) = at(marked);
        on_return(&text, sel).map(|e| shown(&e))
    }
    fn tab(marked: &str, outdent: bool) -> Outcome {
        let (text, sel) = at(marked);
        on_tab(&text, sel, outdent)
    }
    fn tabbed(marked: &str, outdent: bool) -> String {
        match tab(marked, outdent) {
            Outcome::Edit(e) => shown(&e),
            other => panic!("{marked:?}: {other:?}"),
        }
    }
    fn typed(marked: &str, c: char) -> Option<String> {
        let (text, sel) = at(marked);
        on_char(&text, sel, c).map(|e| shown(&e))
    }
    fn back(marked: &str) -> Option<String> {
        let (text, sel) = at(marked);
        on_backspace(&text, sel).map(|e| shown(&e))
    }

    #[test]
    fn lines_parse_quotes_indents_and_markers() {
        let p = Line::parse("> > \t- [x] done");
        assert_eq!((p.quote, p.depth, p.lead), (4, 2, 5));
        assert_eq!(p.marker, Some(Marker::Task));
        assert_eq!(&"> > \t- [x] done"[p.body..], "done");
        assert_eq!(
            Line::parse("12) twelve").marker,
            Some(Marker::Ordered(12, 2, b')'))
        );
        for not in [
            "-not",
            "*emphasis*",
            "+1 vote",
            "- - -",
            "* * *",
            "1.5 litres",
            "#tag",
        ] {
            assert_eq!(Line::parse(not).marker, None, "{not}");
        }
        assert!(!Line::parse("plain").is_item());
        assert!(Line::parse("> quoted").is_item());
        assert_eq!(columns("\t  "), 6);
        assert_eq!(remove_columns("\t\t", 4), "\t");
        assert_eq!(remove_columns("      ", 4), "  ");
        assert_eq!(remove_columns("  \t", 2), "\t");
    }

    #[test]
    fn return_continues_bullets_tasks_numbers_and_quotes() {
        for (before, after) in [
            ("- one|", "- one\n- |"),
            ("* one|", "* one\n* |"),
            ("+ one|", "+ one\n+ |"),
            ("\t- nested|", "\t- nested\n\t- |"),
            ("- [ ] task|", "- [ ] task\n- [ ] |"),
            ("- [x] done|", "- [x] done\n- [ ] |"),
            ("1. one|", "1. one\n2. |"),
            ("9) nine|", "9) nine\n10) |"),
            ("> quote|", "> quote\n> |"),
            ("> > deeper|", "> > deeper\n> > |"),
            ("> - in a quote|", "> - in a quote\n> - |"),
            ("-   wide|", "-   wide\n-   |"),
        ] {
            assert_eq!(ret(before).as_deref(), Some(after), "{before:?}");
        }
        // Splitting carries the rest of the item into the new one.
        assert_eq!(ret("- split |here").as_deref(), Some("- split \n- |here"));
        assert_eq!(
            ret("1. ab|cd\n2. ef").as_deref(),
            Some("1. ab\n2. |cd\n3. ef")
        );
        // A selection is replaced first.
        assert_eq!(ret("- a‹bc›d").as_deref(), Some("- a\n- |d"));
        // Not a list, the caret before the marker, or code: a plain break.
        for plain in [
            "plain|",
            "|- item",
            "-| item",
            "```\n- code|\n```",
            "# heading|",
        ] {
            assert_eq!(ret(plain), None, "{plain:?}");
        }
        // After a closed fence, lists continue again.
        assert_eq!(
            ret("```\nx\n```\n- a|").as_deref(),
            Some("```\nx\n```\n- a\n- |")
        );
    }

    #[test]
    fn return_renumbers_the_rest_of_its_list_only() {
        assert_eq!(
            ret("1. a|\n2. b\n3. c").as_deref(),
            Some("1. a\n2. |\n3. b\n4. c")
        );
        // A list that starts elsewhere keeps its start.
        assert_eq!(ret("5. a|\n6. b").as_deref(), Some("5. a\n6. |\n7. b"));
        // Nested lists and other levels keep their own numbers.
        assert_eq!(
            ret("1. a|\n\t1. x\n\t2. y\n2. b").as_deref(),
            Some("1. a\n2. |\n\t1. x\n\t2. y\n3. b")
        );
        // A loose list counts on across its blank lines; a list that starts
        // again at 1 after a blank line is separate.
        assert_eq!(
            ret("1. a|\n\n2. b\n\n1. new").as_deref(),
            Some("1. a\n2. |\n\n3. b\n\n1. new")
        );
        // `)` and `.` numberings are separate lists.
        assert_eq!(ret("1) a|\n2) b").as_deref(), Some("1) a\n2) |\n3) b"));
        // Text after the list ends it.
        assert_eq!(
            ret("1. a|\n2. b\n\npara\n3. c").as_deref(),
            Some("1. a\n2. |\n3. b\n\npara\n3. c")
        );
    }

    #[test]
    fn return_on_an_empty_item_ends_the_list_or_outdents() {
        assert_eq!(ret("- a\n- |").as_deref(), Some("- a\n|"));
        assert_eq!(ret("- [ ] |").as_deref(), Some("|"));
        assert_eq!(ret("1. a\n2. |").as_deref(), Some("1. a\n|"));
        assert_eq!(ret("> - |").as_deref(), Some("> |"));
        assert_eq!(ret("> a\n> |").as_deref(), Some("> a\n|"));
        assert_eq!(ret("> > |").as_deref(), Some("> |"));
        // Nested: out one level, under the parent's numbering.
        assert_eq!(ret("- a\n\t- b\n\t- |").as_deref(), Some("- a\n\t- b\n- |"));
        assert_eq!(
            ret("1. a\n\t1. b\n\t2. |\n2. c").as_deref(),
            Some("1. a\n\t1. b\n2. |\n3. c")
        );
        assert_eq!(ret("- a\n  - |").as_deref(), Some("- a\n- |"));
    }

    #[test]
    fn tab_indents_and_outdents_whole_items_and_renumbers() {
        assert_eq!(tabbed("- a\n- b|", false), "- a\n\t- b|");
        assert_eq!(tabbed("- a\n\t- b|", true), "- a\n- b|");
        // The caret keeps its place in the text.
        assert_eq!(tabbed("- a\n- b|c", false), "- a\n\t- b|c");
        // Nested lines move with their item.
        assert_eq!(
            tabbed("- a\n- b|\n\t- c\n- d", false),
            "- a\n\t- b|\n\t\t- c\n- d"
        );
        assert_eq!(
            tabbed("- a\n\t- b|\n\t\t- c\n- d", true),
            "- a\n- b|\n\t- c\n- d"
        );
        // Numbered lists renumber on both levels.
        assert_eq!(tabbed("1. a\n2. b|\n3. c", false), "1. a\n\t1. b|\n2. c");
        assert_eq!(tabbed("1. a\n\t1. b|\n2. c", true), "1. a\n2. b|\n3. c");
        assert_eq!(
            tabbed("1. a\n\t1. b|\n\t2. c\n2. d", true),
            "1. a\n2. b|\n\t1. c\n3. d"
        );
        // A list nested with spaces keeps nesting with spaces.
        assert_eq!(tabbed("- a\n  - b\n- c|", false), "- a\n  - b\n  - c|");
        assert_eq!(
            tabbed("1. a\n   1. b\n2. c|", false),
            "1. a\n   1. b\n   2. c|"
        );
        assert_eq!(tabbed("- a\n  - b|", true), "- a\n- b|");
        // A selection moves every item it touches, once.
        assert_eq!(
            tabbed("1. a\n2. ‹b\n3. c›", false),
            "1. a\n\t1. ‹b\n\t2. c›"
        );
        assert_eq!(tabbed("> - a\n> - b|", false), "> - a\n> \t- b|");
        // A backward selection keeps its caret at the start.
        let Outcome::Edit(e) = on_tab("- a\n- bc", (8, 6), false) else {
            panic!()
        };
        assert_eq!((e.text.as_str(), e.selection), ("- a\n\t- bc", (9, 7)));
        // The first item cannot nest; a top-level item cannot outdent.
        assert_eq!(tab("- a|\n- b", false), Outcome::Swallow);
        assert_eq!(tab("- a|", true), Outcome::Swallow);
        // Outside lists Tab is left alone.
        assert_eq!(tab("plain|", false), Outcome::Pass);
        assert_eq!(tab("```\n- a\n- b|\n```", false), Outcome::Pass);
        assert!(tab_applies("x\n- a", (3, 3)));
        assert!(!tab_applies("x\n- a", (1, 1)));
    }

    #[test]
    fn indent_settings_choose_tabs_or_spaces_for_list_tab() {
        let with = |marked: &str, outdent: bool, indent: Indent| {
            let (text, sel) = at(marked);
            match on_tab_with(&text, sel, outdent, indent) {
                Outcome::Edit(e) => shown(&e),
                other => panic!("{marked:?}: {other:?}"),
            }
        };
        let spaces = |width| Indent { tabs: false, width };
        // Tabs (the default) nest with a tab.
        assert_eq!(with("- a\n- b|", false, Indent::default()), "- a\n\t- b|");
        for (width, pad) in [(2, "  "), (4, "    "), (8, "        ")] {
            assert_eq!(
                with("- a\n- b|", false, spaces(width)),
                format!("- a\n{pad}- b|")
            );
        }
        // Spaces never nest less than the parent's marker needs.
        assert_eq!(with("10. a\n11. b|", false, spaces(2)), "10. a\n    1. b|");
        // Outdent takes a whole level back, whatever the width.
        assert_eq!(with("- a\n        - b|", true, spaces(8)), "- a\n- b|");
        assert_eq!(with("- a\n  - b|", true, spaces(2)), "- a\n- b|");
    }

    #[test]
    fn markdown_marks_pair_step_over_and_follow_their_setting() {
        let md = |marked: &str, c: char, pairs: Pairs| {
            let (text, sel) = at(marked);
            on_char_with(&text, sel, c, pairs).map(|e| shown(&e))
        };
        let both = Pairs::ALL;
        // The second mark of ** == ~~ adds the closing pair.
        assert_eq!(md("say *|", '*', both).as_deref(), Some("say **|**"));
        assert_eq!(md("|", '*', both), None);
        assert_eq!(md("=|", '=', both).as_deref(), Some("==|=="));
        assert_eq!(md("a ~|", '~', both).as_deref(), Some("a ~~|~~"));
        // Closing marks are stepped over.
        assert_eq!(md("**bold|**", '*', both).as_deref(), Some("**bold*|*"));
        assert_eq!(md("**bold*|*", '*', both).as_deref(), Some("**bold**|"));
        // Not after a word, before a word or in code.
        assert_eq!(md("a*|", '*', both), None);
        assert_eq!(md("*|word", '*', both), None);
        assert_eq!(md("`x *|", '*', both), None);
        // Backticks follow the Markdown setting, brackets their own.
        let brackets = Pairs {
            brackets: true,
            markdown: false,
        };
        assert_eq!(md("|", '`', brackets), None);
        assert_eq!(md("say *|", '*', brackets), None);
        assert_eq!(md("|", '(', brackets).as_deref(), Some("(|)"));
        let markdown = Pairs {
            brackets: false,
            markdown: true,
        };
        assert_eq!(md("|", '(', markdown), None);
        assert_eq!(md("|", '`', markdown).as_deref(), Some("`|`"));
        // Backspace in an empty doubled pair removes it all.
        let (text, sel) = at("a **|** b");
        let e = on_backspace_with(&text, sel, both).unwrap();
        assert_eq!(shown(&e), "a | b");
        let (text, sel) = at("a **|** b");
        assert_eq!(on_backspace_with(&text, sel, brackets), None);
    }

    #[test]
    fn pairs_open_close_wrap_and_stay_out_of_code() {
        assert_eq!(typed("a |", '(').as_deref(), Some("a (|)"));
        assert_eq!(typed("|", '[').as_deref(), Some("[|]"));
        assert_eq!(typed("[|]", '[').as_deref(), Some("[[|]]"));
        assert_eq!(typed("|", '{').as_deref(), Some("{|}"));
        assert_eq!(typed("say |", '"').as_deref(), Some("say \"|\""));
        assert_eq!(typed("|", '`').as_deref(), Some("`|`"));
        // Closing twins are stepped over.
        assert_eq!(typed("(x|)", ')').as_deref(), Some("(x)|"));
        assert_eq!(typed("\"hi|\"", '"').as_deref(), Some("\"hi\"|"));
        assert_eq!(typed("`code|`", '`').as_deref(), Some("`code`|"));
        assert_eq!(typed("``|", '`'), None);
        // Before a word, after a word for quotes, and in code: plain typing.
        assert_eq!(typed("|word", '('), None);
        assert_eq!(typed("it|", '"'), None);
        assert_eq!(typed("`co|", '('), None);
        assert_eq!(typed("`f(x|)`", ')'), None);
        assert_eq!(typed("```\n|", '('), None);
        assert_eq!(
            typed("```\nx\n```\n|", '(').as_deref(),
            Some("```\nx\n```\n(|)")
        );
        assert_eq!(typed("a|", ')'), None);
        assert_eq!(typed("a|", '*'), None);
        // A selection is wrapped and stays selected.
        for (c, open, close) in [
            ('*', "*", "*"),
            ('_', "_", "_"),
            ('=', "=", "="),
            ('~', "~", "~"),
            ('(', "(", ")"),
            ('[', "[", "]"),
            ('{', "{", "}"),
            ('"', "\"", "\""),
            ('`', "`", "`"),
        ] {
            assert_eq!(
                typed("a ‹word› b", c).unwrap(),
                format!("a {open}‹word›{close} b")
            );
        }
        assert_eq!(typed("*‹w›*", '*').as_deref(), Some("**‹w›**"));
        assert_eq!(typed("café ‹🌳›", '(').as_deref(), Some("café (‹🌳›)"));
        assert_eq!(typed("`a ‹b›", '*'), None);
        // Backspace in an empty pair removes both.
        assert_eq!(back("f(|)").as_deref(), Some("f|"));
        assert_eq!(back("`|`").as_deref(), Some("|"));
        assert_eq!(back("(x|)"), None);
        assert_eq!(back("|()"), None);
        assert_eq!(back("```\n(|)"), None);
    }

    #[test]
    fn every_key_keeps_valid_text_and_selection_on_generated_input() {
        let tokens = [
            "a", "é", "🌳", " ", "\n", "\t", "- ", "1. ", "2) ", "- [ ] ", "> ", "(", ")", "[",
            "]", "`", "```\n", "\"", "*",
        ];
        let mut seed = 0x2545_f491_4f6c_dd1du64;
        let mut next = |n: usize| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed % n as u64) as usize
        };
        for _ in 0..3_000 {
            let text: String = (0..next(20)).map(|_| tokens[next(tokens.len())]).collect();
            let n = chars(&text);
            let sel = (next(n + 1), next(n + 1));
            let caret = (sel.0, sel.0);
            let mut results = vec![
                on_return(&text, sel),
                on_backspace(&text, caret),
                on_char(&text, sel, ['(', '"', '`', '*', ')'][next(5)]),
            ];
            assert_eq!(
                tab_applies(&text, sel),
                on_tab(&text, sel, false) != Outcome::Pass,
                "{text:?} {sel:?}"
            );
            for outdent in [false, true] {
                if let Outcome::Edit(e) = on_tab(&text, sel, outdent) {
                    // Indentation changes only whitespace and numbers.
                    let strip = |s: &str| {
                        s.chars()
                            .filter(|c| !c.is_whitespace() && !c.is_ascii_digit())
                            .collect::<String>()
                    };
                    assert_eq!(strip(&e.text), strip(&text), "{text:?} {sel:?}");
                    results.push(Some(e));
                }
            }
            for e in results.into_iter().flatten() {
                let m = chars(&e.text);
                assert!(
                    e.selection.0 <= m && e.selection.1 <= m,
                    "{text:?} {sel:?} {e:?}"
                );
            }
        }
    }
}
