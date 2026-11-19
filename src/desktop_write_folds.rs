//! Folding in the Write view. A heading folds its section, down to the next
//! heading at its level or above; a list item with nested lines folds them.
//! A chevron in the left gutter (on hover, and always while folded) toggles
//! a fold, and a "…" marker follows each folded line.
//!
//! Folded text stays in the buffer untouched. It is laid out as nearly
//! nothing, the way Live Preview folds syntax (`desktop_markdown_style.rs`):
//! still in the layout, once and in order, but at a size egui rasterizes to
//! no pixels and on rows of no height. Cursor positions, selections, undo,
//! find and saving see exactly the same characters as before. A caret or a
//! find match inside folded text unfolds it.
//!
//! Folds are kept per note for the session, by the folded line's start and
//! text, and follow edits elsewhere in the note. The note's structure is one
//! linear pass, cached against the exact text; a note without folds pays
//! nothing, and its layout is not touched.
use super::*;
use egui::text::{CCursor, CCursorRange, LayoutJob, TextFormat};
use std::ops::Range;

/// Palette commands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum FoldCommand {
    /// Fold every heading.
    All,
    /// Unfold everything in the note.
    None,
    /// Fold or unfold at the caret.
    Here,
    /// Editing slice: fold or unfold the note's properties (front matter).
    Properties,
}

/// What a foldable line is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    Heading(u8),
    Item,
    /// Editing slice: the front matter, folded below its first `---`.
    Properties,
}

/// One line that can fold, and what folding it hides.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Region {
    pub kind: Kind,
    /// The line's paragraph index, as egui counts `\n`-separated paragraphs.
    pub line: usize,
    /// Where the line starts, in bytes and in characters.
    pub start: usize,
    pub start_chars: usize,
    /// What folding hides: from the line's own line break to the end of the
    /// last line with text in its section (or of its last nested line), in
    /// bytes and in characters. Ending on text keeps every hidden row at no
    /// height: a visible line break after a hidden empty line would leave a
    /// blank row.
    pub hidden: Range<usize>,
    pub hidden_chars: Range<usize>,
}
impl Region {
    /// The folding line itself (without its line break).
    fn header<'a>(&self, text: &'a str) -> &'a str {
        &text[self.start..self.hidden.start]
    }
    /// A caret at character `at` sits inside the hidden text. The end of
    /// the folding line itself (`hidden_chars.start`) is still visible.
    fn hides(&self, at: usize) -> bool {
        self.hidden_chars.start < at && at <= self.hidden_chars.end
    }
    fn same_class(&self, kind: Kind) -> bool {
        matches!(
            (self.kind, kind),
            (Kind::Heading(_), Kind::Heading(_))
                | (Kind::Item, Kind::Item)
                | (Kind::Properties, Kind::Properties)
        )
    }
}

/// Display columns of indentation, with tab stops every four.
fn columns(s: &str) -> usize {
    s.chars()
        .fold(0, |w, c| if c == '\t' { w + 4 - w % 4 } else { w + 1 })
}

/// ATX heading level of a line, if it is one (as the Write view styles it).
fn heading(line: &str) -> Option<u8> {
    let level = line.bytes().take_while(|b| *b == b'#').count();
    ((1..=6).contains(&level) && matches!(line.as_bytes().get(level), None | Some(b' ' | b'\t')))
        .then_some(level as u8)
}

/// A list item's marker starts this (indentation-trimmed) line.
fn item(line: &str) -> bool {
    let b = line.as_bytes();
    let spaced = |i: usize| matches!(b.get(i), Some(b' ' | b'\t'));
    match b.first() {
        Some(&c @ (b'-' | b'*' | b'+')) if spaced(1) => {
            // `- - -` and `* * *` are rules, not lists.
            !(b.iter().filter(|x| **x == c).count() >= 3
                && b.iter().all(|x| *x == c || x.is_ascii_whitespace()))
        }
        Some(b'0'..=b'9') => {
            let digits = b.iter().take_while(|c| c.is_ascii_digit()).count();
            digits <= 9 && matches!(b.get(digits), Some(b'.' | b')')) && spaced(digits + 1)
        }
        _ => false,
    }
}

/// A fence line: its character and length.
fn fence(line: &str) -> Option<(u8, usize)> {
    let c = *line.as_bytes().first()?;
    let n = line.bytes().take_while(|b| *b == c).count();
    (matches!(c, b'`' | b'~') && n >= 3).then_some((c, n))
}

/// Every foldable line of `text`, in order, with what it hides. One pass
/// over the text; fenced code and front matter never fold.
pub(super) fn regions(text: &str) -> Vec<Region> {
    let body = crate::tags::front_matter(text).map_or(0, |(_, end)| end);
    let mut out: Vec<Region> = Vec::new();
    // Editing slice: the front matter folds below its opening line.
    if body > 0 {
        let first = text.find('\n').unwrap_or(0);
        let last = text[..body].trim_end_matches(['\n', '\r']).len();
        if last > first {
            out.push(Region {
                kind: Kind::Properties,
                line: 0,
                start: 0,
                start_chars: 0,
                hidden: first..last,
                hidden_chars: text[..first].chars().count()..text[..last].chars().count(),
            });
        }
    }
    // Open headings (region, level) and list items (region, indentation).
    let mut headings: Vec<(usize, u8)> = Vec::new();
    let mut items: Vec<(usize, usize)> = Vec::new();
    let mut open_fence: Option<(u8, usize)> = None;
    // The end (bytes, characters) of the last line with any text.
    let mut last_text = (0usize, 0usize);
    let (mut byte, mut chars) = (0usize, 0usize);
    let close = |out: &mut Vec<Region>, at: usize, end: (usize, usize)| {
        let r = &mut out[at];
        r.hidden.end = end.0.max(r.hidden.start);
        r.hidden_chars.end = end.1.max(r.hidden_chars.start);
    };
    for (line, whole) in text.split_inclusive('\n').enumerate() {
        let content = whole.strip_suffix('\n').unwrap_or(whole);
        let count = content.chars().count();
        let start = (byte, chars);
        let end = (byte + content.len(), chars + count);
        byte += whole.len();
        chars += count + usize::from(whole.len() > content.len());
        if start.0 < body {
            continue;
        }
        let trimmed = content.trim_start_matches([' ', '\t']);
        if let Some((c, n)) = open_fence {
            if fence(trimmed).is_some_and(|(fc, fnum)| fc == c && fnum >= n)
                && trimmed.trim_start_matches(c as char).trim().is_empty()
            {
                open_fence = None;
            }
            if !trimmed.trim().is_empty() {
                last_text = end;
            }
            continue;
        }
        if trimmed.trim().is_empty() {
            continue;
        }
        // Any line with text ends the list items indented as deep or deeper.
        let indent = columns(&content[..content.len() - trimmed.len()]);
        while let Some(&(at, depth)) = items.last() {
            if depth < indent {
                break;
            }
            close(&mut out, at, last_text);
            items.pop();
        }
        if let Some(open) = fence(trimmed) {
            open_fence = Some(open);
        } else if let Some(level) = heading(content) {
            // A heading ends the sections at its level and below. Blank
            // lines before it stay, as the space between sections.
            while let Some(&(at, deeper)) = headings.last() {
                if deeper < level {
                    break;
                }
                close(&mut out, at, last_text);
                headings.pop();
            }
            headings.push((out.len(), level));
            out.push(Region {
                kind: Kind::Heading(level),
                line,
                start: start.0,
                start_chars: start.1,
                hidden: end.0..end.0,
                hidden_chars: end.1..end.1,
            });
        } else if item(trimmed) {
            items.push((out.len(), indent));
            out.push(Region {
                kind: Kind::Item,
                line,
                start: start.0,
                start_chars: start.1,
                hidden: end.0..end.0,
                hidden_chars: end.1..end.1,
            });
        }
        last_text = end;
    }
    // At the end, the line breaks after the last text stay visible, so
    // writing can go on after a folded last section.
    for (at, _) in items
        .into_iter()
        .chain(headings.into_iter().map(|(at, _)| (at, 0)))
    {
        close(&mut out, at, last_text);
    }
    out.retain(|r| !r.hidden.is_empty());
    out
}

// ---------------------------------------------------------------- state

/// One folded line, known by where it starts and what it says.
#[derive(Clone, Debug, PartialEq)]
struct Fold {
    at: usize,
    header: String,
    kind: Kind,
}

/// A note's folds, and the length of the text they were last matched to.
#[derive(Clone, Debug, Default)]
struct NoteFolds {
    folds: Vec<Fold>,
    len: usize,
}

fn folds_key(note: &str) -> egui::Id {
    egui::Id::new(("write_folds", note))
}
/// Shared, so reading the folds every frame copies nothing.
fn shared(ctx: &egui::Context, note: &str) -> Arc<NoteFolds> {
    ctx.data(|d| d.get_temp(folds_key(note)))
        .unwrap_or_default()
}
fn load(ctx: &egui::Context, note: &str) -> NoteFolds {
    (*shared(ctx, note)).clone()
}
fn store(ctx: &egui::Context, note: &str, folds: NoteFolds) {
    ctx.data_mut(|d| d.insert_temp(folds_key(note), Arc::new(folds)));
}
/// Whether the note has any folds.
#[cfg(test)]
pub(super) fn has_folds(ctx: &egui::Context, note: &str) -> bool {
    !shared(ctx, note).folds.is_empty()
}

/// The regions of the text last asked about, kept with an exact copy of
/// that text: a cheap comparison decides whether they still apply.
struct Cached {
    text: String,
    regions: Arc<Vec<Region>>,
}
fn structure(ctx: &egui::Context, text: &str) -> Arc<Vec<Region>> {
    let key = egui::Id::new("write_fold_structure");
    if let Some(hit) = ctx.data(|d| d.get_temp::<Arc<Cached>>(key)) {
        if hit.text == text {
            return hit.regions.clone();
        }
    }
    let regions = Arc::new(regions(text));
    let cached = Arc::new(Cached {
        text: text.to_owned(),
        regions: regions.clone(),
    });
    ctx.data_mut(|d| d.insert_temp(key, cached));
    regions
}

/// Common prefix and suffix lengths (bytes, on character boundaries).
fn common_ends(a: &str, b: &str) -> (usize, usize) {
    let mut prefix = a.bytes().zip(b.bytes()).take_while(|(x, y)| x == y).count();
    while !a.is_char_boundary(prefix) || !b.is_char_boundary(prefix) {
        prefix -= 1;
    }
    let room = a.len().min(b.len()) - prefix;
    let mut suffix = a
        .bytes()
        .rev()
        .zip(b.bytes().rev())
        .take(room)
        .take_while(|(x, y)| x == y)
        .count();
    while !a.is_char_boundary(a.len() - suffix) || !b.is_char_boundary(b.len() - suffix) {
        suffix -= 1;
    }
    (prefix, suffix)
}

/// The folding line was edited in place by the note's only change: typing
/// or deleting inside it, or replacing a few characters.
fn edited(old: &str, new: &str, delta: isize) -> bool {
    if new.len() as isize - old.len() as isize != delta {
        return false;
    }
    let (p, s) = common_ends(old, new);
    p + s >= old.len().min(new.len()) || p + s + 8 >= old.len().max(new.len())
}

/// Match a note's folds to the regions of its current text, following
/// edits elsewhere. Returns the folded regions (indices, by start) and
/// whether the stored folds changed.
fn reconcile(state: &mut NoteFolds, regions: &[Region], text: &str) -> (Vec<usize>, bool) {
    let delta = text.len() as isize - state.len as isize;
    let at = |start: usize| regions.binary_search_by_key(&start, |r| r.start).ok();
    let mut changed = state.len != text.len();
    let mut found = Vec::with_capacity(state.folds.len());
    state.folds.retain_mut(|fold| {
        let same = |i: &usize| {
            regions[*i].same_class(fold.kind) && regions[*i].header(text) == fold.header
        };
        let shifted = usize::try_from(fold.at as isize + delta).ok();
        let hit = shifted
            .and_then(at)
            .filter(same)
            .or_else(|| at(fold.at).filter(same))
            .or_else(|| {
                at(fold.at).filter(|i| {
                    regions[*i].same_class(fold.kind)
                        && edited(&fold.header, regions[*i].header(text), delta)
                })
            })
            .or_else(|| {
                // Moved by a larger change: the nearest line saying the same.
                (0..regions.len())
                    .filter(same)
                    .min_by_key(|i| regions[*i].start.abs_diff(fold.at))
            });
        let Some(i) = hit else {
            changed = true;
            return false;
        };
        let r = &regions[i];
        if r.start != fold.at || r.header(text) != fold.header || r.kind != fold.kind {
            changed = true;
            fold.at = r.start;
            fold.header = r.header(text).to_owned();
            fold.kind = r.kind;
        }
        found.push(i);
        true
    });
    state.len = text.len();
    found.sort_unstable();
    found.dedup();
    state.folds.sort_by_key(|f| f.at);
    if found.len() != state.folds.len() {
        // Two folds came to name one line: keep one.
        state.folds.dedup_by_key(|f| f.at);
        changed = true;
    }
    (found, changed)
}

/// The note's folded regions in this text, or `None` without folds.
fn folded(ctx: &egui::Context, note: &str, text: &str) -> Option<(Arc<Vec<Region>>, Vec<usize>)> {
    let state = shared(ctx, note);
    if state.folds.is_empty() {
        return None;
    }
    let regions = structure(ctx, text);
    // Unchanged text (the usual frame): every fold is where it was.
    if state.len == text.len() {
        let found: Option<Vec<usize>> = state
            .folds
            .iter()
            .map(|f| {
                regions
                    .binary_search_by_key(&f.at, |r| r.start)
                    .ok()
                    .filter(|i| regions[*i].kind == f.kind && regions[*i].header(text) == f.header)
            })
            .collect();
        if let Some(found) = found {
            return Some((regions, found));
        }
    }
    let mut state = (*state).clone();
    let (found, changed) = reconcile(&mut state, &regions, text);
    if changed {
        store(ctx, note, state);
    }
    (!found.is_empty()).then_some((regions, found))
}

/// The hidden byte ranges of these folded regions, merged and in order.
fn merged(regions: &[Region], folded: &[usize]) -> Vec<Range<usize>> {
    let mut out: Vec<Range<usize>> = Vec::with_capacity(folded.len());
    for &i in folded {
        let r = regions[i].hidden.clone();
        match out.last_mut() {
            Some(last) if r.start <= last.end => last.end = last.end.max(r.end),
            _ => out.push(r),
        }
    }
    out
}

/// Lay out the job's `hidden` text (sorted, non-overlapping byte ranges) as
/// nearly nothing: no pixels, no advance, rows of no height. The text and
/// every other run are unchanged.
pub(super) fn fold_job(job: &mut LayoutJob, hidden: &[Range<usize>]) {
    if hidden.is_empty() {
        return;
    }
    // egui rasterizes this size to zero pixels at any display scale up to
    // 4×, so these glyphs have no image, no width and no mesh.
    let folded = TextFormat {
        font_id: egui::FontId::proportional(0.1),
        color: Color32::TRANSPARENT,
        line_height: Some(0.0),
        ..Default::default()
    };
    let mut out = Vec::with_capacity(job.sections.len() + 2 * hidden.len());
    let mut h = 0;
    for section in job.sections.drain(..) {
        let (mut at, end) = (section.byte_range.start, section.byte_range.end);
        if at == end {
            out.push(section);
            continue;
        }
        while at < end {
            while h < hidden.len() && hidden[h].end <= at {
                h += 1;
            }
            let (next, fold) = match hidden.get(h) {
                Some(r) if r.start <= at => (r.end.min(end), true),
                Some(r) => (r.start.min(end), false),
                None => (end, false),
            };
            let mut piece = section.clone();
            piece.byte_range = at..next;
            if fold {
                piece.format = folded.clone();
                piece.leading_space = 0.0;
            }
            out.push(piece);
            at = next;
        }
    }
    job.sections = out;
}

// ---------------------------------------------------------------- editor

/// The Write view's folds for one frame: made before the text box, used by
/// its layouter, and drawn (chevrons, markers) after it.
pub(super) struct Folding {
    note: String,
    editor: egui::Id,
    had_focus: bool,
}

/// Show the line's words, not its Markdown marks, in labels.
fn title(header: &str) -> String {
    let t = header.trim_start_matches([' ', '\t']);
    let t = t.trim_start_matches('#');
    let t = t
        .strip_prefix(['-', '*', '+'])
        .unwrap_or_else(|| t.trim_start_matches(|c: char| c.is_ascii_digit()))
        .trim_start_matches(['.', ')']);
    let t = t
        .trim_start()
        .trim_start_matches("[ ] ")
        .trim_start_matches("[x] ")
        .trim_start_matches("[X] ")
        .trim();
    let mut words: String = t.chars().take(60).collect();
    if words.is_empty() {
        words = "this line".into();
    }
    words
}

/// Move a caret or selection end that falls inside a newly folded region
/// to the end of that region's folding line.
fn caret_out(ctx: &egui::Context, editor: egui::Id, regions: &[Region], folded: &[usize]) {
    let Some(mut state) = egui::text_edit::TextEditState::load(ctx, editor) else {
        return;
    };
    let Some(range) = state.cursor.char_range() else {
        return;
    };
    // The outermost folded region hiding a point decides where it goes.
    let place = |at: usize| {
        folded
            .iter()
            .map(|&i| &regions[i])
            .find(|r| r.hides(at))
            .map_or(at, |r| r.hidden_chars.start)
    };
    let (p, s) = (place(range.primary.index), place(range.secondary.index));
    if (p, s) != (range.primary.index, range.secondary.index) {
        state
            .cursor
            .set_char_range(Some(CCursorRange::two(CCursor::new(s), CCursor::new(p))));
        state.store(ctx, editor);
    }
}

/// Fold (or unfold) the region starting at byte `start` of `text`.
fn set_fold(
    ctx: &egui::Context,
    note: &str,
    editor: egui::Id,
    text: &str,
    start: usize,
    fold: bool,
) {
    let regions = structure(ctx, text);
    let mut state = load(ctx, note);
    // Bring the stored folds up to date with this text first.
    let _ = reconcile(&mut state, &regions, text);
    state.folds.retain(|f| f.at != start);
    if fold {
        let Ok(i) = regions.binary_search_by_key(&start, |r| r.start) else {
            store(ctx, note, state);
            return;
        };
        let r = &regions[i];
        state.folds.push(Fold {
            at: r.start,
            header: r.header(text).to_owned(),
            kind: r.kind,
        });
        state.folds.sort_by_key(|f| f.at);
        caret_out(ctx, editor, &regions, &[i]);
    }
    store(ctx, note, state);
    ctx.request_repaint();
}

/// Unfold every fold hiding the caret or either end of the selection (the
/// find bar selects its current match, so this covers find too).
fn unfold_at_caret(ctx: &egui::Context, note: &str, editor: egui::Id, text: &str) {
    let Some(range) =
        egui::text_edit::TextEditState::load(ctx, editor).and_then(|s| s.cursor.char_range())
    else {
        return;
    };
    let Some((regions, folded)) = folded(ctx, note, text) else {
        return;
    };
    let points = [range.primary.index, range.secondary.index];
    let open: Vec<usize> = folded
        .iter()
        .map(|&i| &regions[i])
        .filter(|r| points.iter().any(|p| r.hides(*p)))
        .map(|r| r.start)
        .collect();
    if open.is_empty() {
        return;
    }
    let mut state = load(ctx, note);
    state.folds.retain(|f| !open.contains(&f.at));
    store(ctx, note, state);
    ctx.request_repaint();
}

/// Paint a fold chevron: pointing right when folded, down when open.
fn chevron(painter: &egui::Painter, center: egui::Pos2, folded: bool, color: Color32) {
    let stroke = egui::Stroke::new(1.4, color);
    let (a, b, d) = if folded {
        (
            Vec2::new(-1.8, -3.5),
            Vec2::new(1.8, 0.0),
            Vec2::new(-1.8, 3.5),
        )
    } else {
        (
            Vec2::new(-3.5, -1.8),
            Vec2::new(0.0, 1.8),
            Vec2::new(3.5, -1.8),
        )
    };
    painter.line(vec![center + a, center + b, center + d], stroke);
}

/// The gutter left of the text where chevrons sit.
const GUTTER: f32 = 26.0;

impl Folding {
    /// In the layouter: fold the hidden text of `text` in `job`.
    pub(super) fn apply(&self, ctx: &egui::Context, text: &str, job: &mut LayoutJob) {
        if let Some((regions, folded)) = folded(ctx, &self.note, text) {
            fold_job(job, &merged(&regions, &folded));
        }
    }

    /// After the text box: chevrons in the gutter (on hover, always while
    /// folded) and a marker after each folded line; clicks toggle.
    pub(super) fn after(&self, ui: &mut egui::Ui, out: &egui::text_edit::TextEditOutput) {
        let ctx = ui.ctx().clone();
        let text = out.galley.job.text.as_str();
        let galley = &out.galley;
        let origin = out.galley_pos.to_vec2();
        let area = egui::Rect::from_min_max(
            egui::pos2(out.galley_pos.x - GUTTER, out.response.rect.top()),
            out.response.rect.right_bottom(),
        );
        // The line under the pointer, when it may fold: only then is the
        // note's structure needed for it.
        let hovered = ui
            .rect_contains_pointer(area)
            .then(|| ctx.input(|i| i.pointer.hover_pos()))
            .flatten()
            .map(|p| {
                galley
                    .cursor_from_pos((p - origin).to_vec2())
                    .pcursor
                    .paragraph
            })
            .filter(|&line| {
                let row = galley
                    .from_pcursor(egui::epaint::text::cursor::PCursor {
                        paragraph: line,
                        offset: 0,
                        prefer_next_row: false,
                    })
                    .rcursor
                    .row;
                galley.rows.get(row).is_some_and(|r| {
                    let first = r
                        .glyphs
                        .iter()
                        .map(|g| g.chr)
                        .find(|c| !matches!(c, ' ' | '\t'));
                    matches!(first, Some('#' | '-' | '*' | '+' | '0'..='9'))
                })
            });
        let folded = folded(&ctx, &self.note, text);
        if let (Some((regions, ids)), Some(range)) = (&folded, out.state.cursor.char_range()) {
            // The caret went into folded text this frame: lay out again
            // right away, unfolded (see `folds_before`).
            let points = [range.primary.index, range.secondary.index];
            if ids
                .iter()
                .any(|&i| points.iter().any(|p| regions[i].hides(*p)))
            {
                ctx.request_repaint();
            }
        }
        if hovered.is_none() && folded.is_none() {
            return;
        }
        let regions = folded
            .as_ref()
            .map_or_else(|| structure(&ctx, text), |(r, _)| r.clone());
        let folded_ids: Vec<usize> = folded.map(|(_, f)| f).unwrap_or_default();
        // Folded lines that are themselves visible (not inside another fold).
        let mut shown: Vec<(usize, bool)> = Vec::new();
        let mut reach = 0;
        for &i in &folded_ids {
            let r = &regions[i];
            if r.start >= reach {
                shown.push((i, true));
                reach = reach.max(r.hidden.end);
            }
        }
        if let Some(line) = hovered {
            if let Ok(i) = regions.binary_search_by_key(&line, |r| r.line) {
                if !shown.iter().any(|(j, _)| *j == i) && !folded_ids.contains(&i) {
                    shown.push((i, false));
                }
            }
        }
        shown.sort_by_key(|(i, _)| regions[*i].line);
        // One walk over the rows: each line's first and last row.
        let clip = ui.clip_rect();
        let mut toggle: Option<(usize, bool)> = None;
        let mut next = shown.iter().peekable();
        let mut line = 0;
        let mut first_row: Option<egui::Rect> = None;
        for row in &galley.rows {
            while next.peek().is_some_and(|(i, _)| regions[*i].line < line) {
                next.next();
            }
            let Some(&&(i, is_folded)) = next.peek() else {
                break;
            };
            if line == regions[i].line {
                let rect = row.rect.translate(origin);
                let first = *first_row.get_or_insert(rect);
                // The folding line's last row ends at its line break (for a
                // folded line, its own hidden one).
                if row.ends_with_newline {
                    if first.height() >= 1.0 && clip.intersects(first.union(rect)) {
                        let header = regions[i].header(text);
                        if let Some(fold) =
                            self.controls(ui, &regions[i], header, first, rect, is_folded)
                        {
                            toggle = Some((regions[i].start, fold));
                        }
                    }
                    next.next();
                    first_row = None;
                }
            }
            if row.ends_with_newline {
                line += 1;
                first_row = None;
            }
        }
        if let Some((start, fold)) = toggle {
            set_fold(&ctx, &self.note, self.editor, text, start, fold);
            if self.had_focus {
                ctx.memory_mut(|m| m.request_focus(self.editor));
            }
        }
    }

    /// One folding line's chevron (and marker, while folded). Returns
    /// `Some(fold)` when clicked: fold it (`true`) or unfold it.
    fn controls(
        &self,
        ui: &mut egui::Ui,
        region: &Region,
        header: &str,
        first: egui::Rect,
        last: egui::Rect,
        folded: bool,
    ) -> Option<bool> {
        let words = title(header);
        let center = egui::pos2(first.left() - 14.0, first.center().y);
        let rect = egui::Rect::from_center_size(center, Vec2::splat(18.0));
        let id = ui.id().with(("write_fold", region.start));
        let response = ui.interact(rect, id, egui::Sense::click());
        response.widget_info(|| {
            egui::WidgetInfo::selected(
                egui::WidgetType::Button,
                true,
                folded,
                format!("{} {words}", if folded { "Unfold" } else { "Fold" }),
            )
        });
        let color = if response.hovered() { ink() } else { muted() };
        chevron(ui.painter(), center, folded, color);
        let mut clicked = response.clicked().then_some(!folded);
        if folded {
            // The marker after the line: the hidden text is still there.
            let size = Vec2::new(24.0, (last.height() * 0.62).clamp(12.0, 18.0));
            let marker = egui::Rect::from_min_size(
                egui::pos2(last.right() + 8.0, last.center().y - size.y / 2.0),
                size,
            );
            let response = ui.interact(marker, id.with("marker"), egui::Sense::click());
            response.widget_info(|| {
                egui::WidgetInfo::labeled(
                    egui::WidgetType::Button,
                    true,
                    format!("Show the folded lines under {words}"),
                )
            });
            let fill = if response.hovered() {
                theme::hover()
            } else {
                theme::code_bg()
            };
            ui.painter().rect_filled(marker, 4.0, fill);
            // "…", drawn as three dots so it sits in the middle of the pill.
            let ink = if response.hovered() { ink() } else { muted() };
            for dx in [-5.0, 0.0, 5.0] {
                ui.painter()
                    .circle_filled(marker.center() + Vec2::new(dx, 0.0), 1.4, ink);
            }
            if response.clicked() {
                clicked = Some(false);
            }
        }
        clicked
    }
}

impl NoteLabApp {
    /// Before the Write view's text box: the fold shortcut, and unfolding
    /// around the caret or the current find match, so this frame's layout
    /// already shows what the caret is in.
    pub(super) fn folds_before(&mut self, ctx: &egui::Context, id: &str) -> Folding {
        let editor = super::link_editor::editor_id(id);
        let focused = ctx.memory(|m| m.has_focus(editor));
        // A chevron click takes the keyboard from the text when the button
        // goes down; remember whether the text had it then, to give it back.
        let slot = egui::Id::new(("write_fold_press", id));
        if ctx.input(|i| i.pointer.any_pressed()) {
            ctx.data_mut(|d| d.insert_temp(slot, focused));
        }
        let had_focus = focused || ctx.data(|d| d.get_temp::<bool>(slot)).unwrap_or(false);
        if focused
            && ctx.input_mut(|i| {
                i.consume_key(
                    egui::Modifiers::ALT | egui::Modifiers::COMMAND,
                    egui::Key::OpenBracket,
                )
            })
        {
            self.run_fold(ctx, FoldCommand::Here);
        }
        if let Some(b) = self.buffers.get(id) {
            unfold_at_caret(ctx, id, editor, &b.text);
        }
        Folding {
            note: id.to_owned(),
            editor,
            had_focus,
        }
    }

    /// Fold all headings, unfold everything, or toggle at the caret, in the
    /// note open in Write view.
    pub(super) fn run_fold(&mut self, ctx: &egui::Context, command: FoldCommand) {
        let Some(id) = self.current.clone() else {
            return;
        };
        let Some(text) = self.buffers.get(&id).map(|b| b.text.as_str()) else {
            return;
        };
        let editor = super::link_editor::editor_id(&id);
        let regions = structure(ctx, text);
        match command {
            FoldCommand::None => store(ctx, &id, NoteFolds::default()),
            FoldCommand::All => {
                let headings: Vec<usize> = (0..regions.len())
                    .filter(|i| matches!(regions[*i].kind, Kind::Heading(_)))
                    .collect();
                if headings.is_empty() {
                    self.notice = Some("This note has no headings to fold.".into());
                    return;
                }
                let mut state = load(ctx, &id);
                let _ = reconcile(&mut state, &regions, text);
                for &i in &headings {
                    let r = &regions[i];
                    if !state.folds.iter().any(|f| f.at == r.start) {
                        state.folds.push(Fold {
                            at: r.start,
                            header: r.header(text).to_owned(),
                            kind: r.kind,
                        });
                    }
                }
                state.folds.sort_by_key(|f| f.at);
                store(ctx, &id, state);
                caret_out(ctx, editor, &regions, &headings);
            }
            FoldCommand::Here => {
                let caret = egui::text_edit::TextEditState::load(ctx, editor)
                    .and_then(|s| s.cursor.char_range())
                    .map_or(0, |r| r.primary.index);
                let folded_now = folded(ctx, &id, text).map(|(_, f)| f).unwrap_or_default();
                // The caret's own folding line, else the innermost region
                // around the caret.
                let own = regions
                    .iter()
                    .position(|r| r.start_chars <= caret && caret <= r.hidden_chars.start);
                let around = (0..regions.len()).rev().find(|i| regions[*i].hides(caret));
                match own.or(around) {
                    Some(i) => {
                        let fold = !folded_now.contains(&i);
                        set_fold(ctx, &id, editor, text, regions[i].start, fold);
                    }
                    None => {
                        self.notice =
                            Some("Nothing folds here: put the caret on a heading or a list item with nested lines.".into());
                    }
                }
            }
            FoldCommand::Properties => {
                match regions.iter().position(|r| r.kind == Kind::Properties) {
                    Some(i) => {
                        let folded_now = folded(ctx, &id, text).map(|(_, f)| f).unwrap_or_default();
                        let fold = !folded_now.contains(&i);
                        set_fold(ctx, &id, editor, text, regions[i].start, fold);
                    }
                    None => self.notice = Some("This note has no properties to fold.".into()),
                }
            }
        }
        ctx.request_repaint();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// (header text, hidden text) for every region.
    fn shown(text: &str) -> Vec<(String, String)> {
        regions(text)
            .iter()
            .map(|r| (r.header(text).to_owned(), text[r.hidden.clone()].to_owned()))
            .collect()
    }

    #[test]
    fn headings_fold_their_section_down_to_the_next_heading_at_their_level_or_above() {
        let text = "# Title\nintro\n## A\na1\n\n### A.1\ndeep\n## B\nb1\n# Next\nend\n";
        assert_eq!(
            shown(text),
            vec![
                (
                    "# Title".into(),
                    "\nintro\n## A\na1\n\n### A.1\ndeep\n## B\nb1".into()
                ),
                ("## A".into(), "\na1\n\n### A.1\ndeep".into()),
                ("### A.1".into(), "\ndeep".into()),
                ("## B".into(), "\nb1".into()),
                // The last section keeps the final line break visible.
                ("# Next".into(), "\nend".into()),
            ]
        );
        // Character offsets match byte offsets' characters.
        let text = "# Ünï 🌳\nbødy\n# B\n";
        for r in regions(text) {
            let chars: Vec<char> = text.chars().collect();
            let hidden: String = chars[r.hidden_chars.clone()].iter().collect();
            assert_eq!(hidden, text[r.hidden.clone()]);
            assert_eq!(text[..r.start].chars().count(), r.start_chars);
        }
        // A heading with nothing under it does not fold; nor does `#tag`.
        assert_eq!(shown("## A\n## B\nx"), vec![("## B".into(), "\nx".into())]);
        assert!(shown("## A\n\n\n## B\n").is_empty());
        // Blank lines before the next heading stay visible.
        assert_eq!(
            shown("## A\n\nx\n\n\n## B\ny"),
            vec![
                ("## A".into(), "\n\nx".into()),
                ("## B".into(), "\ny".into())
            ]
        );
        assert!(shown("#tag\ntext\n").is_empty());
        // No line break at the end: the section runs to the end.
        assert_eq!(shown("## A\nx"), vec![("## A".into(), "\nx".into())]);
    }

    #[test]
    fn list_items_fold_their_nested_lines_only() {
        let text = "- one\n  - one.a\n    deeper\n  - one.b\n- two\n\n1. first\n   detail\n\n   more\n2. second\n* * *\n";
        assert_eq!(
            shown(text),
            vec![
                ("- one".into(), "\n  - one.a\n    deeper\n  - one.b".into()),
                ("  - one.a".into(), "\n    deeper".into()),
                // Blank lines inside an item's nested lines fold with them,
                // a blank line after them stays.
                ("1. first".into(), "\n   detail\n\n   more".into()),
            ]
        );
        // Items inside a heading's section fold separately from it.
        let r = shown("## H\n- a\n  - b\ntext\n");
        assert_eq!(r[0], ("## H".into(), "\n- a\n  - b\ntext".into()));
        assert_eq!(r[1], ("- a".into(), "\n  - b".into()));
    }

    #[test]
    fn code_fences_and_front_matter_never_fold() {
        let text =
            "---\ntitle: x\n# not a heading\n---\n# Real\n```\n# fenced\n- x\n  - y\n```\nafter\n";
        // Editing slice: the front matter folds as a whole ("Fold
        // properties"); nothing inside it or a fence folds on its own.
        assert_eq!(
            shown(text),
            vec![
                ("---".into(), "\ntitle: x\n# not a heading\n---".into()),
                (
                    "# Real".into(),
                    "\n```\n# fenced\n- x\n  - y\n```\nafter".into()
                )
            ]
        );
        assert_eq!(regions(text)[0].kind, Kind::Properties);
    }

    #[test]
    fn regions_take_one_linear_pass_on_large_notes() {
        let mut text = String::new();
        for i in 0..4_000 {
            text.push_str(&format!("## S{i}\n- item\n  - nested {i}\n\ntext\n"));
        }
        let started = std::time::Instant::now();
        let r = regions(&text);
        assert_eq!(r.len(), 8_000);
        // Generous: a quadratic pass would take seconds here.
        assert!(started.elapsed() < std::time::Duration::from_secs(2));
    }

    fn faithful(text: &str, job: &LayoutJob) {
        assert_eq!(job.text, text);
        let mut at = 0;
        for s in &job.sections {
            assert_eq!(s.byte_range.start, at);
            at = s.byte_range.end;
        }
        assert_eq!(at, text.len());
    }

    #[test]
    fn folded_text_keeps_every_byte_and_lays_out_as_nothing() {
        let text = "# Title\n## A\nhidden **words** here\n- x\n## B\nshown\n";
        let mut job = super::super::markdown_style::live(text, 16.0, 600.0, None);
        let r = regions(text);
        let a = r.iter().position(|r| r.header(text) == "## A").unwrap();
        fold_job(&mut job, &merged(&r, &[a]));
        faithful(text, &job);
        let hidden = r[a].hidden.clone();
        for s in &job.sections {
            let inside = s.byte_range.start >= hidden.start && s.byte_range.end <= hidden.end;
            assert_eq!(
                inside,
                s.format.line_height == Some(0.0),
                "{:?}",
                &text[s.byte_range.clone()]
            );
        }
        // Laid out for real: hidden rows have no height and no ink.
        let ctx = egui::Context::default();
        let _ = ctx.run(Default::default(), |_| {});
        let galley = ctx.fonts(|f| f.layout_job(job));
        let height = |line: usize| {
            let mut paragraph = 0;
            let mut h = 0.0;
            for row in &galley.rows {
                if paragraph == line {
                    h += row.rect.height();
                }
                if row.ends_with_newline {
                    paragraph += 1;
                }
            }
            h
        };
        assert!(height(1) > 10.0, "the folding line shows");
        assert_eq!(height(2), 0.0);
        assert_eq!(height(3), 0.0);
        assert!(height(4) > 10.0, "the next heading shows");
        let ink: usize = galley
            .rows
            .iter()
            .filter(|r| r.rect.height() == 0.0)
            .map(|r| r.visuals.mesh.vertices.len())
            .sum();
        assert_eq!(ink, 0, "folded glyphs have no mesh");
    }

    #[test]
    fn folds_follow_edits_and_carets_inside_unfold() {
        let text = "# T\n## A\nbody a\n## B\nbody b\n";
        let r = regions(text);
        let b = r.iter().find(|r| r.header(text) == "## B").unwrap();
        let mut state = NoteFolds {
            folds: vec![Fold {
                at: b.start,
                header: "## B".into(),
                kind: b.kind,
            }],
            len: text.len(),
        };
        // Typing above the fold moves it with its line.
        let typed = "# T\n## A\nbody a, more\n## B\nbody b\n";
        let r2 = regions(typed);
        let (found, changed) = reconcile(&mut state, &r2, typed);
        assert!(changed);
        assert_eq!(r2[found[0]].header(typed), "## B");
        assert_eq!(state.folds[0].at, typed.find("## B").unwrap());
        // Typing in the folded heading itself keeps it folded.
        let renamed = "# T\n## A\nbody a, more\n## Beta\nbody b\n";
        let r3 = regions(renamed);
        let (found, _) = reconcile(&mut state, &r3, renamed);
        assert_eq!(found.len(), 1);
        assert_eq!(state.folds[0].header, "## Beta");
        // Deleting the heading drops the fold rather than folding another.
        let gone = "# T\n## A\nbody a, more\nbody b\n";
        let r4 = regions(gone);
        let (found, changed) = reconcile(&mut state, &r4, gone);
        assert!(found.is_empty() && changed && state.folds.is_empty());
        // Carets: the end of the folding line is visible; one past is not.
        let r = regions(text);
        let a = r.iter().find(|r| r.header(text) == "## A").unwrap();
        let end_of_line = text.find("## A").unwrap() + 4;
        assert!(!a.hides(end_of_line));
        assert!(a.hides(end_of_line + 1));
        assert!(a.hides(a.hidden_chars.end));
        assert!(!a.hides(a.hidden_chars.end + 1), "the next heading shows");
    }

    #[test]
    fn labels_name_the_line_by_its_words() {
        assert_eq!(title("## Plans for **May**"), "Plans for **May**");
        assert_eq!(title("  - [x] Done thing"), "Done thing");
        assert_eq!(title("12. Twelfth"), "Twelfth");
        assert_eq!(title("#"), "this line");
    }
}
