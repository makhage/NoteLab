//! Bounded, passive Markdown context for Connections and Search.
use super::{egui, muted, read_blocks, rich, Inline, ReadBlock};
use std::{collections::HashMap, sync::Arc};

const MAX_CHARS: usize = 512;
const MAX_ENTRIES: usize = 128;

#[derive(Default)]
pub(in crate::desktop) struct ExcerptCache {
    entries: HashMap<String, Arc<Preview>>,
}
struct Preview {
    source: String,
    spans: Vec<Inline>,
}
impl ExcerptCache {
    fn get(&mut self, source: &str) -> Arc<Preview> {
        let source = bounded(source);
        if let Some(preview) = self.entries.get(&source) {
            return preview.clone();
        }
        if self.entries.len() == MAX_ENTRIES {
            self.entries.clear();
        }
        let preview = Arc::new(preview(source.clone()));
        self.entries.insert(source, preview.clone());
        preview
    }
    pub(in crate::desktop) fn clear(&mut self) {
        self.entries.clear();
    }
    pub(in crate::desktop) fn draw(&mut self, ui: &mut egui::Ui, source: &str) -> egui::Response {
        let preview = self.get(source);
        let mut job = egui::text::LayoutJob::default();
        for span in &preview.spans {
            let mut text = rich(span, 13.0, false);
            if !span.bold {
                text = text.color(muted());
            }
            text.append_to(
                &mut job,
                ui.style(),
                egui::FontSelection::Default,
                egui::Align::Center,
            );
        }
        ui.add(egui::Label::new(job).wrap())
            .on_hover_text(&preview.source)
    }
}

/// Connection and evidence excerpts (`graph.rs`, `retrieval.rs`) keep this
/// many characters of their line, so one this long may end mid-formula.
const UPSTREAM_CHARS: usize = 240;

fn bounded(source: &str) -> String {
    let mut chars = source.chars();
    let mut result: String = chars.by_ref().take(MAX_CHARS).collect();
    let cut_here = chars.next().is_some();
    let cut_before = !cut_here && result.chars().count() == UPSTREAM_CHARS;
    // Slides slice: never end inside `$…$`, where the formula would show as
    // raw TeX. A formula the cut reached is dropped, with the ellipsis.
    if cut_here || cut_before {
        if let Some(open) = open_math(&result) {
            let tail = &result[open..];
            if cut_here || tail.contains(['\\', '^', '_', '{']) {
                result.truncate(open);
                result.truncate(result.trim_end().len());
                result.push('…');
                return result;
            }
        }
    }
    if cut_here {
        result.push('…');
    }
    result
}

/// Where a `$…$` or `$$…$$` formula that never closes starts (outside code
/// spans and escapes), as the Markdown reader would see it.
fn open_math(s: &str) -> Option<usize> {
    let b = s.as_bytes();
    let run = |at: usize, c: u8| b[at..].iter().take_while(|x| **x == c).count();
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'\\' => i += 2,
            b'`' => {
                // A code span closes at the next run of as many backticks.
                let n = run(i, b'`');
                let mut j = i + n;
                i = loop {
                    match b[j.min(b.len())..].iter().position(|x| *x == b'`') {
                        Some(k) => {
                            let at = j + k;
                            let m = run(at, b'`');
                            if m == n {
                                break at + m;
                            }
                            j = at + m;
                        }
                        // Unclosed: the backticks are literal text.
                        None => break i + n,
                    }
                };
            }
            b'$' => {
                let display = b.get(i + 1) == Some(&b'$');
                let after = i + if display { 2 } else { 1 };
                if !display && b.get(after).is_none_or(|c| c.is_ascii_whitespace()) {
                    i += 1;
                    continue;
                }
                let mut j = after;
                let close = loop {
                    let Some(k) = b[j.min(b.len())..]
                        .iter()
                        .position(|x| matches!(x, b'$' | b'\\'))
                    else {
                        break None;
                    };
                    let at = j + k;
                    if b[at] == b'\\' {
                        j = at + 2;
                    } else if display {
                        if b.get(at + 1) == Some(&b'$') {
                            break Some(at + 2);
                        }
                        j = at + 1;
                    } else if !b[at - 1].is_ascii_whitespace() {
                        break Some(at + 1);
                    } else {
                        j = at + 1;
                    }
                };
                match close {
                    Some(end) => i = end,
                    None => return Some(i),
                }
            }
            _ => i += 1,
        }
    }
    None
}

// A graph excerpt is a single line, without a table header. Recognize only
// complete outer-delimited rows, leaving escaped/code/link pipes untouched.
fn compact_row(source: &str) -> String {
    // Preserve leading indentation and hard breaks outside complete rows.
    let trimmed = source.trim();
    if !trimmed.starts_with('|')
        || !trimmed.ends_with('|')
        || trimmed.len() < 2
        || source.starts_with("    ")
        || source.starts_with('\t')
    {
        return source.into();
    }
    let source = trimmed;
    let mut chars = source.char_indices().peekable();
    let mut pipes = Vec::new();
    let (mut code, mut square, mut paren, mut angle) = (0, 0usize, 0usize, 0usize);
    while let Some((index, ch)) = chars.next() {
        if ch == '`' {
            let mut run = 1;
            while chars.peek().is_some_and(|(_, c)| *c == '`') {
                chars.next();
                run += 1;
            }
            if code == 0 {
                code = run;
            } else if code == run {
                code = 0;
            }
            continue;
        }
        if code > 0 {
            continue;
        }
        match ch {
            '\\' => {
                chars.next();
            }
            '[' => square += 1,
            ']' => square = square.saturating_sub(1),
            '(' => paren += 1,
            ')' => paren = paren.saturating_sub(1),
            '<' => angle += 1,
            '>' => angle = angle.saturating_sub(1),
            '|' if square == 0 && paren == 0 && angle == 0 => pipes.push(index),
            _ => {}
        }
    }
    if code > 0
        || square > 0
        || paren > 0
        || angle > 0
        || pipes.first() != Some(&0)
        || pipes.last() != Some(&(source.len() - 1))
    {
        return source.into();
    }
    pipes
        .windows(2)
        .map(|pair| source[pair[0] + 1..pair[1]].trim())
        .collect::<Vec<_>>()
        .join(" · ")
}

fn plain(spans: &mut Vec<Inline>, text: impl Into<String>) {
    spans.push(Inline {
        text: text.into(),
        ..Default::default()
    });
}
fn flatten(blocks: Vec<ReadBlock>, out: &mut Vec<Inline>) {
    for (index, block) in blocks.into_iter().enumerate() {
        if index > 0 {
            plain(out, " · ");
        }
        match block {
            ReadBlock::Text { spans, .. } => out.extend(spans),
            ReadBlock::List { start, items } => {
                for (index, item) in items.into_iter().enumerate() {
                    if index > 0 {
                        plain(out, " · ");
                    }
                    if let Some(start) = start {
                        plain(out, format!("{}. ", start.saturating_add(index as u64)));
                    }
                    if let Some(done) = item.checked {
                        plain(out, if done { "[x] " } else { "[ ] " });
                    } else if start.is_none() {
                        plain(out, "• ");
                    }
                    flatten(item.blocks, out);
                }
            }
            ReadBlock::Quote(blocks) => {
                plain(out, "“");
                flatten(blocks, out);
                plain(out, "”");
            }
            ReadBlock::Callout { title, blocks, .. } => {
                out.extend(title);
                plain(out, ": ");
                flatten(blocks, out);
            }
            // Render slice: `<details>` reads like a callout.
            ReadBlock::Details {
                summary, blocks, ..
            } => {
                out.extend(summary);
                plain(out, ": ");
                flatten(blocks, out);
            }
            ReadBlock::Footnote { label, blocks } => {
                plain(out, &format!("[{label}] "));
                flatten(blocks, out);
            }
            ReadBlock::Properties(_) => {}
            ReadBlock::Math { text, .. } => plain(out, text),
            ReadBlock::Code { text, .. } => out.push(Inline {
                text,
                code: true,
                ..Default::default()
            }),
            ReadBlock::Table(table) => {
                for (index, row) in std::iter::once(table.header).chain(table.rows).enumerate() {
                    if index > 0 {
                        plain(out, " · ");
                    }
                    for (index, cell) in row.into_iter().enumerate() {
                        if index > 0 {
                            plain(out, " · ");
                        }
                        out.extend(cell);
                    }
                }
            }
            ReadBlock::Rule => plain(out, "—"),
            ReadBlock::OriginalMarkdown(text) => plain(out, text),
        }
    }
}
fn preview(source: String) -> Preview {
    // Multi-line fragments retain table/fence context; only isolated source
    // lines need the compact-row interpretation.
    let fragment = if source.lines().count() == 1 {
        compact_row(&source)
    } else {
        source.clone()
    };
    let mut spans = Vec::new();
    flatten(read_blocks(&fragment), &mut spans);
    for span in &mut spans {
        span.link = None; // Context is passive; the note title owns navigation.
    }
    Preview { source, spans }
}
pub(in crate::desktop) fn excerpt_text(source: &str) -> String {
    preview(bounded(source))
        .spans
        .into_iter()
        .map(|s| s.text)
        .collect()
}

#[cfg(test)]
#[path = "desktop_excerpt_tests.rs"]
mod tests;
