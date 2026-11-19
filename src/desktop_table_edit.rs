//! Markdown tables while writing (editing slice): pure transforms over the
//! table around the caret, so they are easy to test and apply as one
//! undoable edit.
//!
//! A table is a run of lines that each hold an unescaped `|`, whose second
//! line is the alignment row (`| --- | :-: |`). Cells are split at unescaped
//! pipes only, so `\|` stays inside its cell; a row with fewer cells than
//! the widest row gets empty ones (nothing is ever dropped). Every operation
//! writes the table back re-padded, so its columns line up: widths are
//! counted in display columns (wide East Asian characters and most emoji
//! count two, combining marks none), and each cell is padded the way its
//! column is aligned.
//!
//! Positions in and out are character indices into the note, like the
//! other formatting commands (`desktop_format.rs`).
use super::format::Edit;
use std::ops::Range;

/// A table larger than this is left alone (operations stay quick).
const MAX_TABLE_BYTES: usize = 256 * 1024;
const MAX_ROWS: usize = 4096;
const MAX_COLUMNS: usize = 128;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Align {
    #[default]
    None,
    Left,
    Center,
    Right,
}

/// What a table command does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum TableOp {
    RowAbove,
    RowBelow,
    RowUp,
    RowDown,
    RowDuplicate,
    RowDelete,
    ColumnLeft,
    ColumnRight,
    ColumnMoveLeft,
    ColumnMoveRight,
    ColumnDuplicate,
    ColumnDelete,
    AlignLeft,
    AlignCenter,
    AlignRight,
    /// Only re-pad the table.
    Tidy,
}

/// Every operation with its title (palette, menus, toolbar names).
pub(super) const OPS: [(TableOp, &str); 16] = [
    (TableOp::RowAbove, "Insert row above"),
    (TableOp::RowBelow, "Insert row below"),
    (TableOp::RowUp, "Move row up"),
    (TableOp::RowDown, "Move row down"),
    (TableOp::RowDuplicate, "Duplicate row"),
    (TableOp::RowDelete, "Delete row"),
    (TableOp::ColumnLeft, "Insert column left"),
    (TableOp::ColumnRight, "Insert column right"),
    (TableOp::ColumnMoveLeft, "Move column left"),
    (TableOp::ColumnMoveRight, "Move column right"),
    (TableOp::ColumnDuplicate, "Duplicate column"),
    (TableOp::ColumnDelete, "Delete column"),
    (TableOp::AlignLeft, "Align column left"),
    (TableOp::AlignCenter, "Align column centre"),
    (TableOp::AlignRight, "Align column right"),
    (TableOp::Tidy, "Line up table columns"),
];

pub(super) fn title(op: TableOp) -> &'static str {
    OPS.iter().find(|(o, _)| *o == op).map_or("", |(_, t)| t)
}

/// One table of a note.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Table {
    /// Bytes from the start of the first line to the end of the last line
    /// (without its line break).
    pub span: Range<usize>,
    /// Indentation written before every row (the header's).
    pub indent: String,
    /// The header, then the body rows; every row has `align.len()` cells.
    pub rows: Vec<Vec<String>>,
    pub align: Vec<Align>,
}

// ---------------------------------------------------------------- widths

/// Display columns of one character: 0 for combining marks and zero-width
/// characters, 2 for wide East Asian characters and emoji, else 1.
fn char_width(c: char) -> usize {
    let u = c as u32;
    let zero = matches!(u,
        0x0300..=0x036F | 0x0483..=0x0489 | 0x0591..=0x05BD | 0x0610..=0x061A
        | 0x064B..=0x065F | 0x0E31 | 0x0E34..=0x0E3A | 0x0E47..=0x0E4E
        | 0x1AB0..=0x1AFF | 0x1DC0..=0x1DFF | 0x200B..=0x200F | 0x202A..=0x202E
        | 0x2060..=0x2064 | 0x20D0..=0x20FF | 0xFE00..=0xFE0F | 0xFE20..=0xFE2F
        | 0xFEFF | 0xE0100..=0xE01EF);
    if zero || c.is_control() {
        return 0;
    }
    let wide = matches!(u,
        0x1100..=0x115F | 0x231A..=0x231B | 0x2329..=0x232A | 0x23E9..=0x23EC
        | 0x23F0 | 0x23F3 | 0x25FD..=0x25FE | 0x2614..=0x2615 | 0x2648..=0x2653
        | 0x267F | 0x2693 | 0x26A1 | 0x26AA..=0x26AB | 0x26BD..=0x26BE
        | 0x26C4..=0x26C5 | 0x26CE | 0x26D4 | 0x26EA | 0x26F2..=0x26F3 | 0x26F5
        | 0x26FA | 0x26FD | 0x2705 | 0x270A..=0x270B | 0x2728 | 0x274C | 0x274E
        | 0x2753..=0x2755 | 0x2757 | 0x2795..=0x2797 | 0x27B0 | 0x27BF
        | 0x2B1B..=0x2B1C | 0x2B50 | 0x2B55 | 0x2E80..=0x303E | 0x3041..=0x33FF
        | 0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xA000..=0xA4CF | 0xA960..=0xA97F
        | 0xAC00..=0xD7A3 | 0xF900..=0xFAFF | 0xFE10..=0xFE19 | 0xFE30..=0xFE6F
        | 0xFF00..=0xFF60 | 0xFFE0..=0xFFE6 | 0x1F004 | 0x1F0CF | 0x1F18E
        | 0x1F191..=0x1F19A | 0x1F200..=0x1F251 | 0x1F300..=0x1F64F
        | 0x1F680..=0x1F6FF | 0x1F900..=0x1F9FF | 0x1FA70..=0x1FAFF
        | 0x20000..=0x3FFFD);
    if wide {
        2
    } else {
        1
    }
}

/// Display columns of a cell's text.
pub(super) fn width(s: &str) -> usize {
    s.chars().map(char_width).sum()
}

// ---------------------------------------------------------------- reading

/// Whether `line[i]` is a pipe that is not escaped by a backslash.
fn pipes(line: &str) -> impl Iterator<Item = usize> + '_ {
    let b = line.as_bytes();
    let mut escaped = false;
    (0..b.len()).filter(move |&i| {
        let c = b[i];
        let hit = c == b'|' && !escaped;
        escaped = c == b'\\' && !escaped;
        hit
    })
}

fn is_row(line: &str) -> bool {
    !line.trim().is_empty() && pipes(line).next().is_some()
}

/// The cells of one row, trimmed, with escapes kept as written.
pub(super) fn split_row(line: &str) -> Vec<String> {
    let t = line.trim();
    let cuts: Vec<usize> = pipes(t).collect();
    let mut bounds = Vec::with_capacity(cuts.len() + 2);
    // A leading and a trailing pipe frame the row; they hold no cell.
    let start = usize::from(cuts.first() == Some(&0));
    let end = if cuts.last() == Some(&(t.len().wrapping_sub(1))) && t.len() > start {
        t.len() - 1
    } else {
        t.len()
    };
    bounds.push(start);
    bounds.extend(
        cuts.iter()
            .filter(|&&c| c >= start && c < end)
            .map(|c| c + 1),
    );
    let mut cells = Vec::with_capacity(bounds.len());
    for (k, &from) in bounds.iter().enumerate() {
        let to = bounds.get(k + 1).map_or(end, |next| next - 1);
        cells.push(t[from.min(to)..to].trim().to_owned());
    }
    cells
}

/// The alignment row's cells, when `cells` is one.
fn alignments(cells: &[String]) -> Option<Vec<Align>> {
    cells
        .iter()
        .map(|c| {
            let c = c.trim();
            let left = c.starts_with(':');
            let right = c.len() > 1 && c.ends_with(':');
            let dashes = &c[usize::from(left)..c.len() - usize::from(right)];
            (!dashes.is_empty() && dashes.bytes().all(|b| b == b'-')).then_some(
                match (left, right) {
                    (true, true) => Align::Center,
                    (true, false) => Align::Left,
                    (false, true) => Align::Right,
                    (false, false) => Align::None,
                },
            )
        })
        .collect()
}

/// Line starts of `text`.
fn line_starts(text: &str) -> Vec<usize> {
    let mut starts = vec![0];
    starts.extend(text.match_indices('\n').map(|(i, _)| i + 1));
    starts
}

/// Whether a fenced code block is open at byte `at` (lines before it).
fn in_fence(text: &str, at: usize) -> bool {
    let mut open: Option<(u8, usize)> = None;
    for line in text[..at].split('\n') {
        let t = line.trim_start_matches([' ', '\t']);
        let Some(&c) = t.as_bytes().first().filter(|c| matches!(c, b'`' | b'~')) else {
            continue;
        };
        let n = t.bytes().take_while(|b| *b == c).count();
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

/// Whether the line holding byte `at` could be part of a table: cheap, for
/// deciding whether `find` is worth running.
pub(super) fn maybe_row(text: &str, at: usize) -> bool {
    let at = at.min(text.len());
    let start = text[..at].rfind('\n').map_or(0, |i| i + 1);
    let end = text[at..].find('\n').map_or(text.len(), |i| at + i);
    end - start <= MAX_TABLE_BYTES && is_row(&text[start..end])
}

/// The table holding byte `at`, if any.
pub(super) fn find(text: &str, at: usize) -> Option<Table> {
    if !maybe_row(text, at) {
        return None;
    }
    let starts = line_starts(text);
    let line_end = |i: usize| starts.get(i + 1).map_or(text.len(), |s| s - 1);
    let line = |i: usize| &text[starts[i]..line_end(i)];
    let here = starts.partition_point(|&s| s <= at) - 1;
    let mut first = here;
    while first > 0 && here - first < MAX_ROWS && is_row(line(first - 1)) {
        first -= 1;
    }
    let mut last = here;
    while last + 1 < starts.len() && last - first < MAX_ROWS && is_row(line(last + 1)) {
        last += 1;
    }
    if last == first || line_end(last) - starts[first] > MAX_TABLE_BYTES {
        return None;
    }
    let body = crate::graph::body_start(text);
    if starts[first] < body || in_fence(text, starts[first]) {
        return None;
    }
    let header = split_row(line(first));
    let align = alignments(&split_row(line(first + 1)))?;
    let mut rows = vec![header];
    rows.extend((first + 2..=last).map(|i| split_row(line(i))));
    let columns = rows
        .iter()
        .map(Vec::len)
        .chain([align.len()])
        .max()
        .unwrap_or(1);
    if columns > MAX_COLUMNS {
        return None;
    }
    let mut align = align;
    align.resize(columns, Align::None);
    for row in &mut rows {
        row.resize(columns, String::new());
    }
    let head = line(first);
    let indent = head[..head.len() - head.trim_start_matches([' ', '\t']).len()].to_owned();
    Some(Table {
        span: starts[first]..line_end(last),
        indent,
        rows,
        align,
    })
}

/// The cell holding byte `at` of the note: (row, column), where row 0 is
/// the header and the alignment row counts as the header.
pub(super) fn cell_at(text: &str, table: &Table, at: usize) -> (usize, usize) {
    let at = at.clamp(table.span.start, table.span.end);
    let block = &text[table.span.clone()];
    let offset = at - table.span.start;
    let k = block[..offset].matches('\n').count();
    let row = k.saturating_sub(1);
    let line_start = block[..offset].rfind('\n').map_or(0, |i| i + 1);
    let line = &block[line_start..];
    let line = &line[..line.find('\n').unwrap_or(line.len())];
    let in_line = offset - line_start;
    let lead = line.len() - line.trim_start().len();
    let framed = line.trim_start().starts_with('|');
    let before = pipes(line).filter(|&p| p < in_line).count();
    let column = before.saturating_sub(usize::from(framed && in_line > lead));
    (
        row.min(table.rows.len() - 1),
        column.min(table.align.len() - 1),
    )
}

// ---------------------------------------------------------------- writing

/// The table written out, padded, with each cell's text range (bytes of
/// the result) by row and column.
pub(super) fn render(table: &Table) -> (String, Vec<Vec<Range<usize>>>) {
    let n = table.align.len();
    let mut widths = vec![3usize; n];
    for row in &table.rows {
        for (c, cell) in row.iter().enumerate() {
            widths[c] = widths[c].max(width(cell));
        }
    }
    let mut out = String::new();
    let mut cells = Vec::with_capacity(table.rows.len());
    for (r, row) in table.rows.iter().enumerate() {
        if r > 0 {
            out.push('\n');
        }
        out.push_str(&table.indent);
        out.push('|');
        let mut ranges = Vec::with_capacity(n);
        for (c, cell) in row.iter().enumerate() {
            let pad = widths[c] - width(cell);
            let (before, after) = match table.align[c] {
                Align::Right => (pad, 0),
                Align::Center => (pad / 2, pad - pad / 2),
                _ => (0, pad),
            };
            out.push(' ');
            out.extend(std::iter::repeat_n(' ', before));
            let start = out.len();
            out.push_str(cell);
            ranges.push(start..out.len());
            out.extend(std::iter::repeat_n(' ', after));
            out.push_str(" |");
        }
        cells.push(ranges);
        if r == 0 {
            out.push('\n');
            out.push_str(&table.indent);
            out.push('|');
            for (c, &w) in widths.iter().enumerate() {
                let (left, right) = match table.align[c] {
                    Align::Left => (true, false),
                    Align::Center => (true, true),
                    Align::Right => (false, true),
                    Align::None => (false, false),
                };
                out.push(' ');
                if left {
                    out.push(':');
                }
                let dashes = w - usize::from(left) - usize::from(right);
                out.extend(std::iter::repeat_n('-', dashes));
                if right {
                    out.push(':');
                }
                out.push_str(" |");
            }
        }
    }
    (out, cells)
}

/// How the caret lands after a change: in a cell, selecting its text or
/// at its end.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Land {
    End(usize, usize),
    Select(usize, usize),
}

/// The note with `table` written in place of its span, and the caret.
fn written(text: &str, table: &Table, land: Land) -> Edit {
    let (rendered, cells) = render(table);
    let mut out = String::with_capacity(text.len() + rendered.len());
    out.push_str(&text[..table.span.start]);
    out.push_str(&rendered);
    out.push_str(&text[table.span.end..]);
    let base = text[..table.span.start].chars().count();
    let at = |b: usize| base + rendered[..b].chars().count();
    let selection = match land {
        Land::End(r, c) => {
            let range = &cells[r.min(cells.len() - 1)][c.min(table.align.len() - 1)];
            (at(range.end), at(range.end))
        }
        Land::Select(r, c) => {
            let range = &cells[r.min(cells.len() - 1)][c.min(table.align.len() - 1)];
            (at(range.start), at(range.end))
        }
    };
    Edit {
        text: out,
        selection,
    }
}

/// The table and cell around a character selection's caret.
fn locate(text: &str, caret: usize) -> Option<(Table, usize, usize)> {
    let at = text
        .char_indices()
        .nth(caret)
        .map_or(text.len(), |(b, _)| b);
    let table = find(text, at)?;
    let (row, column) = cell_at(text, &table, at);
    Some((table, row, column))
}

/// Apply `op` to `table` at cell (`row`, `column`): the changed table and
/// the cell the caret goes to, or `None` when the operation does not apply
/// there (the header row cannot move or go, the last column stays).
pub(super) fn transform(
    table: &Table,
    row: usize,
    column: usize,
    op: TableOp,
) -> Option<(Table, usize, usize)> {
    let mut t = table.clone();
    let n = t.align.len();
    let blank = |n: usize| vec![String::new(); n];
    let (r, c) = (row.min(t.rows.len() - 1), column.min(n - 1));
    let to = match op {
        TableOp::RowAbove => {
            // Nothing goes above the header: a new first row instead.
            let at = r.max(1);
            t.rows.insert(at, blank(n));
            (at, c)
        }
        TableOp::RowBelow => {
            t.rows.insert(r + 1, blank(n));
            (r + 1, c)
        }
        TableOp::RowUp if r >= 2 => {
            t.rows.swap(r, r - 1);
            (r - 1, c)
        }
        TableOp::RowDown if r >= 1 && r + 1 < t.rows.len() => {
            t.rows.swap(r, r + 1);
            (r + 1, c)
        }
        TableOp::RowDuplicate if r >= 1 => {
            let copy = t.rows[r].clone();
            t.rows.insert(r + 1, copy);
            (r + 1, c)
        }
        TableOp::RowDelete if r >= 1 => {
            t.rows.remove(r);
            (r.min(t.rows.len() - 1), c)
        }
        TableOp::ColumnLeft | TableOp::ColumnRight => {
            let at = if op == TableOp::ColumnLeft { c } else { c + 1 };
            t.align.insert(at, Align::None);
            for row in &mut t.rows {
                row.insert(at, String::new());
            }
            (r, at)
        }
        TableOp::ColumnMoveLeft if c >= 1 => {
            t.align.swap(c, c - 1);
            t.rows.iter_mut().for_each(|row| row.swap(c, c - 1));
            (r, c - 1)
        }
        TableOp::ColumnMoveRight if c + 1 < n => {
            t.align.swap(c, c + 1);
            t.rows.iter_mut().for_each(|row| row.swap(c, c + 1));
            (r, c + 1)
        }
        TableOp::ColumnDuplicate => {
            t.align.insert(c + 1, t.align[c]);
            for row in &mut t.rows {
                let copy = row[c].clone();
                row.insert(c + 1, copy);
            }
            (r, c + 1)
        }
        TableOp::ColumnDelete if n > 1 => {
            t.align.remove(c);
            t.rows.iter_mut().for_each(|row| {
                row.remove(c);
            });
            (r, c.min(n - 2))
        }
        TableOp::AlignLeft => {
            t.align[c] = Align::Left;
            (r, c)
        }
        TableOp::AlignCenter => {
            t.align[c] = Align::Center;
            (r, c)
        }
        TableOp::AlignRight => {
            t.align[c] = Align::Right;
            (r, c)
        }
        TableOp::Tidy => (r, c),
        _ => return None,
    };
    (t.align.len() <= MAX_COLUMNS && t.rows.len() <= MAX_ROWS).then_some((t, to.0, to.1))
}

/// A table command at the caret (`caret` in characters), as one edit.
pub(super) fn apply(text: &str, caret: usize, op: TableOp) -> Option<Edit> {
    let (table, row, column) = locate(text, caret)?;
    let (next, r, c) = transform(&table, row, column, op)?;
    Some(written(text, &next, Land::End(r, c)))
}

/// Tab (or Shift-Tab with `back`) in a table: the next (previous) cell,
/// with its text selected; Tab in the last cell adds a row. The table is
/// lined up on the way.
pub(super) fn tab(text: &str, caret: usize, back: bool) -> Option<Edit> {
    let (mut table, r, c) = locate(text, caret)?;
    let n = table.align.len();
    let to = if back {
        match (r, c) {
            (0, 0) => (0, 0),
            (r, 0) => (r - 1, n - 1),
            (r, c) => (r, c - 1),
        }
    } else if c + 1 < n {
        (r, c + 1)
    } else {
        if r + 1 == table.rows.len() {
            table.rows.push(vec![String::new(); n]);
        }
        (r + 1, 0)
    };
    Some(written(text, &table, Land::Select(to.0, to.1)))
}

/// Return in a table: the same column of the next row. From the last row
/// it adds a row; from an empty last row it leaves the table, removing
/// that row, onto a new line below.
pub(super) fn enter(text: &str, caret: usize) -> Option<Edit> {
    let (mut table, r, c) = locate(text, caret)?;
    let last = r + 1 == table.rows.len();
    if last && r >= 1 && table.rows[r].iter().all(|cell| cell.is_empty()) {
        table.rows.pop();
        let (rendered, _) = render(&table);
        let mut out = String::with_capacity(text.len() + rendered.len() + 1);
        out.push_str(&text[..table.span.start]);
        out.push_str(&rendered);
        // The caret goes onto a new line of its own below the table.
        out.push('\n');
        let caret = out.chars().count();
        out.push_str(&text[table.span.end..]);
        return Some(Edit {
            text: out,
            selection: (caret, caret),
        });
    }
    if last {
        table.rows.push(vec![String::new(); table.align.len()]);
        return Some(written(text, &table, Land::End(r + 1, 0)));
    }
    Some(written(text, &table, Land::End(r + 1, c)))
}

/// A new table from rows of cells (the first is the header), as Markdown:
/// used by HTML pasting. Cells must not hold line breaks.
pub(super) fn from_cells(rows: Vec<Vec<String>>, align: Vec<Align>) -> String {
    let columns = rows
        .iter()
        .map(Vec::len)
        .chain([align.len()])
        .max()
        .unwrap_or(1)
        .clamp(1, MAX_COLUMNS);
    let mut rows = rows;
    if rows.is_empty() {
        rows.push(Vec::new());
    }
    for row in &mut rows {
        row.resize(columns, String::new());
    }
    let mut align = align;
    align.resize(columns, Align::None);
    render(&Table {
        span: 0..0,
        indent: String::new(),
        rows,
        align,
    })
    .0
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The caret is `|` written as `‸`.
    fn at(marked: &str) -> (String, usize) {
        let i = marked.find('‸').unwrap();
        let text = marked.replacen('‸', "", 1);
        let caret = marked[..i].chars().count();
        (text, caret)
    }
    fn shown(e: &Edit) -> String {
        let (a, b) = e.selection;
        let mut out = String::new();
        for (i, c) in e.text.chars().chain(['\0']).enumerate() {
            if a == b && i == a {
                out.push('‸');
            } else if a != b && i == a {
                out.push('‹');
            } else if a != b && i == b {
                out.push('›');
            }
            if c != '\0' {
                out.push(c);
            }
        }
        out
    }
    fn op(marked: &str, op: TableOp) -> Option<String> {
        let (text, caret) = at(marked);
        apply(&text, caret, op).map(|e| shown(&e))
    }

    const T: &str = "Intro\n\n| a | b |\n|---|---|\n| 1 | 2‸ |\n| 3 | 4 |\n\nAfter\n";

    #[test]
    fn tables_are_found_with_their_cells_alignments_and_bounds() {
        let (text, caret) = at(T);
        let byte = text.char_indices().nth(caret).unwrap().0;
        let t = find(&text, byte).unwrap();
        assert_eq!(
            &text[t.span.clone()],
            "| a | b |\n|---|---|\n| 1 | 2 |\n| 3 | 4 |"
        );
        assert_eq!(t.rows, vec![vec!["a", "b"], vec!["1", "2"], vec!["3", "4"]]);
        assert_eq!(t.align, vec![Align::None, Align::None]);
        assert_eq!(cell_at(&text, &t, byte), (1, 1));
        // The alignment row counts as the header; framing pipes hold no cell.
        let delim = text.find("|---|---|").unwrap() + 5;
        assert_eq!(cell_at(&text, &t, delim), (0, 1));
        assert_eq!(cell_at(&text, &t, text.find("| 3").unwrap()), (2, 0));
        // Prose, a pipe-less line or a table without an alignment row is not one.
        assert!(find(&text, 2).is_none());
        assert!(find("a | b\nc | d\n", 1).is_none());
        // Not inside fenced code or front matter.
        let fenced = "```\n| a | b |\n|---|---|\n```\n";
        assert!(find(fenced, 6).is_none());
        let props = "---\nx: | y\n---\n";
        assert!(find(props, 6).is_none());
        // Alignment rows.
        let aligned = "| a | b | c | d |\n|:--|:-:|--:|---|\n";
        let t = find(aligned, 1).unwrap();
        assert_eq!(
            t.align,
            vec![Align::Left, Align::Center, Align::Right, Align::None]
        );
        // Without framing pipes.
        let bare = "a | b\n--|--\n1 | 2\n";
        let t = find(bare, 0).unwrap();
        assert_eq!(t.rows, vec![vec!["a", "b"], vec!["1", "2"]]);
        assert_eq!(cell_at(bare, &t, bare.find('2').unwrap()), (1, 1));
    }

    #[test]
    fn escaped_pipes_stay_in_their_cells_and_survive_rewriting() {
        assert_eq!(split_row(r"| a \| b | c |"), vec![r"a \| b", "c"]);
        assert_eq!(split_row(r"| x \\| y |"), vec![r"x \\", "y"]);
        assert_eq!(split_row(r"| end \|"), vec![r"end \|"]);
        assert_eq!(split_row("|"), vec![""]);
        assert_eq!(split_row("||"), vec![""]);
        let text = "| a \\| b | c |\n|---|---|\n| `x\\|y` | z |\n";
        let edit = apply(text, 2, TableOp::Tidy).unwrap();
        assert_eq!(
            edit.text,
            "| a \\| b | c   |\n| ------ | --- |\n| `x\\|y` | z   |\n"
        );
    }

    #[test]
    fn ragged_rows_get_empty_cells_and_nothing_is_dropped() {
        let text = "| a | b |\n|---|\n| 1 |\n| 1 | 2 | 3 |\n";
        let edit = apply(text, 2, TableOp::Tidy).unwrap();
        assert_eq!(
            edit.text,
            "| a   | b   |     |\n| --- | --- | --- |\n| 1   |     |     |\n| 1   | 2   | 3   |\n"
        );
    }

    #[test]
    fn widths_count_display_columns_for_wide_and_combining_text() {
        assert_eq!(width("abc"), 3);
        assert_eq!(width("日本"), 4);
        assert_eq!(width("한글"), 4);
        assert_eq!(width("e\u{301}"), 1);
        assert_eq!(width("🙂"), 2);
        assert_eq!(width("ｱ"), 1);
        assert_eq!(width("Ａ"), 2);
        let text = "| 名前 | x |\n|---|---|\n| é | 🙂 |\n";
        let edit = apply(text, 2, TableOp::Tidy).unwrap();
        assert_eq!(
            edit.text,
            "| 名前 | x   |\n| ---- | --- |\n| é    | 🙂  |\n"
        );
    }

    #[test]
    fn alignment_rows_are_written_and_cells_padded_their_way() {
        let text = "| left | mid | right |\n|:-|:-:|-:|\n| a | b | c |\n";
        let edit = apply(text, 2, TableOp::Tidy).unwrap();
        assert_eq!(
            edit.text,
            "| left | mid | right |\n| :--- | :-: | ----: |\n| a    |  b  |     c |\n"
        );
        let edit = apply(text, 2, TableOp::AlignRight).unwrap();
        assert!(
            edit.text.starts_with("| left | mid | right |\n| ---: |"),
            "{}",
            edit.text
        );
        let centred = apply(text, 2, TableOp::AlignCenter).unwrap();
        assert!(centred.text.contains("| :--: |"), "{}", centred.text);
        let left = apply(text, 2, TableOp::AlignLeft).unwrap();
        assert!(left.text.contains("| :--- |"), "{}", left.text);
    }

    #[test]
    fn row_operations() {
        let above = op(T, TableOp::RowAbove).unwrap();
        assert_eq!(
            above,
            "Intro\n\n| a   | b   |\n| --- | --- |\n|     | ‸    |\n| 1   | 2   |\n| 3   | 4   |\n\nAfter\n"
        );
        let below = op(T, TableOp::RowBelow).unwrap();
        assert!(
            below.contains("| 1   | 2   |\n|     | ‸    |\n| 3   | 4   |"),
            "{below}"
        );
        let down = op(T, TableOp::RowDown).unwrap();
        assert!(down.contains("| 3   | 4   |\n| 1   | 2‸   |"), "{down}");
        let up = op(
            &T.replace("2‸", "2").replace("| 4 |", "| 4‸ |"),
            TableOp::RowUp,
        )
        .unwrap();
        assert!(
            up.contains("| --- | --- |\n| 3   | 4‸   |\n| 1   | 2   |"),
            "{up}"
        );
        let dup = op(T, TableOp::RowDuplicate).unwrap();
        assert!(dup.contains("| 1   | 2   |\n| 1   | 2‸   |\n| 3"), "{dup}");
        let deleted = op(T, TableOp::RowDelete).unwrap();
        assert!(
            deleted.contains("| --- | --- |\n| 3   | 4‸   |"),
            "{deleted}"
        );
        // The header neither moves nor goes; above it means a first row.
        let header = "| a‸ | b |\n|---|---|\n| 1 | 2 |\n";
        assert_eq!(op(header, TableOp::RowUp), None);
        assert_eq!(op(header, TableOp::RowDown), None);
        assert_eq!(op(header, TableOp::RowDelete), None);
        assert_eq!(op(header, TableOp::RowDuplicate), None);
        assert_eq!(
            op(header, TableOp::RowAbove).unwrap(),
            "| a   | b   |\n| --- | --- |\n| ‸    |     |\n| 1   | 2   |\n"
        );
        // The last row cannot move down.
        let last = "| a | b |\n|---|---|\n| 1‸ | 2 |\n";
        assert_eq!(op(last, TableOp::RowDown), None);
    }

    #[test]
    fn column_operations() {
        let right = op(T, TableOp::ColumnRight).unwrap();
        assert!(
            right.contains("| a   | b   |     |\n| --- | --- | --- |\n| 1   | 2   | ‸    |"),
            "{right}"
        );
        let left = op(T, TableOp::ColumnLeft).unwrap();
        assert!(
            left.contains("| a   |     | b   |\n| --- | --- | --- |\n| 1   | ‸    | 2   |"),
            "{left}"
        );
        let moved = op(T, TableOp::ColumnMoveLeft).unwrap();
        assert!(
            moved.contains("| b   | a   |\n| --- | --- |\n| 2‸   | 1   |"),
            "{moved}"
        );
        assert_eq!(op(T, TableOp::ColumnMoveRight), None);
        let first = T.replace("2‸", "2").replace("| 1 |", "| 1‸ |");
        let moved = op(&first, TableOp::ColumnMoveRight).unwrap();
        assert!(moved.contains("| b   | a   |"), "{moved}");
        let dup = op(T, TableOp::ColumnDuplicate).unwrap();
        assert!(
            dup.contains("| a   | b   | b   |\n| --- | --- | --- |\n| 1   | 2   | 2‸   |"),
            "{dup}"
        );
        let deleted = op(T, TableOp::ColumnDelete).unwrap();
        assert!(
            deleted.contains("| a   |\n| --- |\n| 1‸   |\n| 3   |"),
            "{deleted}"
        );
        // The last column stays.
        let one = "| a |\n|---|\n| 1‸ |\n";
        assert_eq!(op(one, TableOp::ColumnDelete), None);
        // Alignment moves with its column.
        let aligned = "| a | b‸ |\n|:-|-:|\n";
        let moved = op(aligned, TableOp::ColumnMoveLeft).unwrap();
        assert!(
            moved.contains("| ----: | :---- |")
                || moved.contains("| --: | :-- |")
                || moved.contains("| ---: | :--- |"),
            "{moved}"
        );
    }

    #[test]
    fn tab_and_return_move_between_cells_and_add_rows() {
        let (text, caret) = at(T);
        let next = tab(&text, caret, false).unwrap();
        assert!(shown(&next).contains("| ‹3›   | 4   |"), "{}", shown(&next));
        let back = tab(&text, caret, true).unwrap();
        assert!(shown(&back).contains("| ‹1›   | 2   |"), "{}", shown(&back));
        // From the last cell, Tab adds a row.
        let last = T.replace("2‸", "2").replace("| 4 |", "| 4‸ |");
        let (text, caret) = at(&last);
        let grown = tab(&text, caret, false).unwrap();
        assert!(
            shown(&grown).contains("| 3   | 4   |\n| ‸    |     |"),
            "{}",
            shown(&grown)
        );
        // Return goes down a row, adding one from the last row.
        let (text, caret) = at(T);
        let down = enter(&text, caret).unwrap();
        assert!(shown(&down).contains("| 3   | 4‸   |"), "{}", shown(&down));
        let (text, caret) = at(&last);
        let added = enter(&text, caret).unwrap();
        assert!(
            shown(&added).contains("| 3   | 4   |\n| ‸    |     |\n\nAfter"),
            "{}",
            shown(&added)
        );
        // Return in an empty last row leaves the table.
        let empty = "| a | b |\n|---|---|\n| 1 | 2 |\n|  ‸ |  |\nNext\n";
        let (text, caret) = at(empty);
        let out = enter(&text, caret).unwrap();
        assert_eq!(
            shown(&out),
            "| a   | b   |\n| --- | --- |\n| 1   | 2   |\n‸\nNext\n"
        );
        // Shift-Tab in the first cell stays there.
        let first = "| a‸ | b |\n|---|---|\n";
        let (text, caret) = at(first);
        assert!(shown(&tab(&text, caret, true).unwrap()).starts_with("| ‹a›"));
    }

    #[test]
    fn html_tables_render_through_the_same_writer() {
        let md = from_cells(
            vec![vec!["Name".into(), "Qty".into()], vec!["Tea".into()]],
            vec![Align::None, Align::Right],
        );
        assert_eq!(md, "| Name | Qty |\n| ---- | --: |\n| Tea  |     |");
    }

    #[test]
    fn every_operation_keeps_valid_text_and_selection_on_generated_input() {
        let pieces = [
            "| a | b |",
            "|---|:-:|",
            "| é | 日本 |",
            "|  |",
            "x | y",
            "\\|",
            "| 🙂 |",
            "text",
            "",
            "```",
            "| 1 | 2 | 3 |",
        ];
        let mut seed = 7u64;
        for _ in 0..300 {
            let mut text = String::new();
            for _ in 0..6 {
                seed = seed
                    .wrapping_mul(6364136223846793005)
                    .wrapping_add(1442695040888963407);
                text.push_str(pieces[(seed >> 33) as usize % pieces.len()]);
                text.push('\n');
            }
            let count = text.chars().count();
            for caret in 0..=count {
                for (o, _) in OPS {
                    if let Some(e) = apply(&text, caret, o) {
                        let n = e.text.chars().count();
                        assert!(e.selection.0 <= n && e.selection.1 <= n, "{text:?} {o:?}");
                        // The text outside the table is unchanged.
                        let at = text
                            .char_indices()
                            .nth(caret)
                            .map_or(text.len(), |(b, _)| b);
                        let t = find(&text, at).unwrap();
                        assert!(e.text.starts_with(&text[..t.span.start]));
                        assert!(e.text.ends_with(&text[t.span.end..]));
                    }
                }
                for back in [false, true] {
                    if let Some(e) = tab(&text, caret, back) {
                        assert!(e.selection.1 <= e.text.chars().count());
                    }
                }
                if let Some(e) = enter(&text, caret) {
                    assert!(e.selection.1 <= e.text.chars().count());
                }
            }
        }
    }
}
