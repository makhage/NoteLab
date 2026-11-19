//! Pasting HTML as Markdown (editing slice): a small, bounded converter
//! written for Note Lab. It reads what browsers and office apps put on the
//! clipboard and keeps the structure Markdown can hold: headings,
//! paragraphs, bold and italic, strikethrough, highlights, links, lists
//! (nested, numbered, tasks), inline and block code, quotes, rules and
//! tables. Pictures become ordinary links (`[alt](src)`), so nothing is
//! embedded or fetched. Scripts, styles and other non-content elements are
//! dropped, and raw HTML is never passed through.
//!
//! Every stage is bounded: the input is cut at `MAX_INPUT`, at most
//! `MAX_NODES` elements and text pieces are kept, nesting deeper than
//! `MAX_DEPTH` is flattened into its parent, and output past `MAX_OUTPUT`
//! gives up (the caller then pastes the plain text). Each stage is linear in
//! its input, so hostile clipboard content cannot stall the editor.
use super::table_edit::{self, Align};

pub(super) const MAX_INPUT: usize = 2 * 1024 * 1024;
const MAX_NODES: usize = 100_000;
const MAX_DEPTH: usize = 48;
const MAX_OUTPUT: usize = 4 * 1024 * 1024;

/// Elements that never hold content worth pasting.
const SKIPPED: [&str; 12] = [
    "script", "style", "head", "title", "template", "noscript", "svg", "iframe", "object",
    "select", "textarea", "canvas",
];
/// Elements with no closing tag.
const VOID: [&str; 14] = [
    "br", "hr", "img", "input", "meta", "link", "area", "base", "col", "embed", "param", "source",
    "track", "wbr",
];
/// Elements that start a block (a paragraph break before and after).
const BLOCKS: [&str; 36] = [
    "p",
    "div",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "ul",
    "ol",
    "li",
    "blockquote",
    "pre",
    "table",
    "thead",
    "tbody",
    "tfoot",
    "tr",
    "td",
    "th",
    "hr",
    "section",
    "article",
    "header",
    "footer",
    "main",
    "nav",
    "aside",
    "figure",
    "figcaption",
    "dl",
    "dt",
    "dd",
    "address",
    "details",
    "summary",
];

#[derive(Debug)]
enum Kind {
    Element {
        name: String,
        attrs: Vec<(String, String)>,
    },
    Text(String),
}

#[derive(Debug)]
struct Node {
    kind: Kind,
    children: Vec<usize>,
}

struct Tree {
    nodes: Vec<Node>,
}
impl Tree {
    fn name(&self, id: usize) -> &str {
        match &self.nodes[id].kind {
            Kind::Element { name, .. } => name,
            Kind::Text(_) => "",
        }
    }
    fn attr(&self, id: usize, key: &str) -> Option<&str> {
        match &self.nodes[id].kind {
            Kind::Element { attrs, .. } => attrs
                .iter()
                .find(|(k, _)| k == key)
                .map(|(_, v)| v.as_str()),
            Kind::Text(_) => None,
        }
    }
}

// ---------------------------------------------------------------- reading

/// Decode character references (`&amp;`, `&#233;`, `&#x1F600;`).
fn decode(text: &str) -> String {
    if !text.contains('&') {
        return text.to_owned();
    }
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        rest = &rest[i..];
        let end = rest[1..]
            .char_indices()
            .take(12)
            .find(|(_, c)| *c == ';')
            .map(|(k, _)| k + 1);
        let Some(end) = end else {
            out.push('&');
            rest = &rest[1..];
            continue;
        };
        let name = &rest[1..end];
        let named = match name {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            "nbsp" => Some(' '),
            "ndash" => Some('–'),
            "mdash" => Some('—'),
            "hellip" => Some('…'),
            "lsquo" => Some('‘'),
            "rsquo" => Some('’'),
            "ldquo" => Some('“'),
            "rdquo" => Some('”'),
            "copy" => Some('©'),
            "middot" => Some('·'),
            "bull" => Some('•'),
            _ => None,
        };
        let numeric = name.strip_prefix('#').and_then(|n| {
            let value = match n.strip_prefix(['x', 'X']) {
                Some(hex) => u32::from_str_radix(hex, 16).ok()?,
                None => n.parse::<u32>().ok()?,
            };
            Some(
                char::from_u32(value)
                    .filter(|c| *c != '\0')
                    .unwrap_or('\u{FFFD}'),
            )
        });
        match named.or(numeric) {
            Some(c) => {
                out.push(c);
                rest = &rest[end + 1..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// Attributes of a start tag's inside (after its name).
fn attributes(s: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let b = s.as_bytes();
    let mut i = 0;
    while i < b.len() && out.len() < 32 {
        while i < b.len() && (b[i].is_ascii_whitespace() || b[i] == b'/') {
            i += 1;
        }
        let start = i;
        while i < b.len() && !b[i].is_ascii_whitespace() && !matches!(b[i], b'=' | b'/' | b'>') {
            i += 1;
        }
        if start == i {
            i += 1;
            continue;
        }
        let key = s[start..i].to_ascii_lowercase();
        while i < b.len() && b[i].is_ascii_whitespace() {
            i += 1;
        }
        let mut value = String::new();
        if b.get(i) == Some(&b'=') {
            i += 1;
            while i < b.len() && b[i].is_ascii_whitespace() {
                i += 1;
            }
            match b.get(i) {
                Some(&q @ (b'"' | b'\'')) => {
                    let end = s[i + 1..].find(q as char).map_or(s.len(), |k| i + 1 + k);
                    value = decode(&s[i + 1..end]);
                    i = end + 1;
                }
                _ => {
                    let start = i;
                    while i < b.len() && !b[i].is_ascii_whitespace() && b[i] != b'>' {
                        i += 1;
                    }
                    value = decode(&s[start..i]);
                }
            }
        }
        out.push((key, value));
    }
    out
}

/// Parse into a tree, closing what the HTML leaves open. Linear: each tag
/// is examined once and closing a tag searches the open elements, which
/// are at most `MAX_DEPTH`.
fn parse(html: &str) -> Tree {
    let mut cut = html.len().min(MAX_INPUT);
    while !html.is_char_boundary(cut) {
        cut -= 1;
    }
    let html = &html[..cut];
    let lower = html.to_ascii_lowercase();
    let mut tree = Tree {
        nodes: vec![Node {
            kind: Kind::Element {
                name: "root".into(),
                attrs: Vec::new(),
            },
            children: Vec::new(),
        }],
    };
    let mut open: Vec<usize> = vec![0];
    // Elements past the depth limit: their tags are ignored, their text kept.
    let mut flattened = 0usize;
    let mut i = 0;
    let add = |tree: &mut Tree, open: &[usize], kind: Kind| -> Option<usize> {
        if tree.nodes.len() >= MAX_NODES {
            return None;
        }
        let id = tree.nodes.len();
        tree.nodes.push(Node {
            kind,
            children: Vec::new(),
        });
        let parent = *open.last().unwrap();
        tree.nodes[parent].children.push(id);
        Some(id)
    };
    while i < html.len() {
        let Some(lt) = html[i..].find('<').map(|k| i + k) else {
            add(&mut tree, &open, Kind::Text(decode(&html[i..])));
            break;
        };
        if lt > i {
            add(&mut tree, &open, Kind::Text(decode(&html[i..lt])));
        }
        let rest = &lower[lt..];
        if rest.starts_with("<!--") {
            i = lower[lt + 4..]
                .find("-->")
                .map_or(html.len(), |k| lt + 4 + k + 3);
            continue;
        }
        if rest.starts_with("<!") || rest.starts_with("<?") {
            i = html[lt..].find('>').map_or(html.len(), |k| lt + k + 1);
            continue;
        }
        let closing = rest.starts_with("</");
        let name_start = lt + if closing { 2 } else { 1 };
        let name_len = lower[name_start..]
            .bytes()
            .take_while(|b| b.is_ascii_alphanumeric() || *b == b'-')
            .count();
        if name_len == 0 || !lower.as_bytes()[name_start].is_ascii_alphabetic() {
            // A lone `<`: text.
            add(&mut tree, &open, Kind::Text("<".into()));
            i = lt + 1;
            continue;
        }
        let name = lower[name_start..name_start + name_len].to_owned();
        let end = html[name_start..]
            .find('>')
            .map_or(html.len(), |k| name_start + k);
        let inside = &html[name_start + name_len..end];
        i = (end + 1).min(html.len());
        if closing {
            if flattened > 0 {
                // Ends one of the elements past the depth limit.
                flattened -= 1;
            } else if let Some(k) = open.iter().rposition(|&id| tree.name(id) == name) {
                if k > 0 {
                    open.truncate(k);
                }
            }
            continue;
        }
        if SKIPPED.contains(&name.as_str()) {
            // Skip to the matching end tag.
            let close = format!("</{name}");
            i = lower[i..].find(&close).map_or(html.len(), |k| {
                let at = i + k;
                lower[at..].find('>').map_or(html.len(), |e| at + e + 1)
            });
            continue;
        }
        // A new item or paragraph closes the one still open.
        let implied: &[&str] = match name.as_str() {
            "li" => &["li"],
            "p" | "ul" | "ol" | "table" | "blockquote" | "pre" | "h1" | "h2" | "h3" | "h4"
            | "h5" | "h6" | "div" | "hr" => &["p"],
            "tr" => &["tr", "td", "th"],
            "td" | "th" => &["td", "th"],
            "dt" | "dd" => &["dt", "dd"],
            _ => &[],
        };
        if !implied.is_empty() {
            // Only within the nearest list or table.
            let scope = ["ul", "ol", "table", "dl"];
            let fence = open.iter().rposition(|&id| scope.contains(&tree.name(id)));
            // The outermost open element it closes, inside that scope.
            let from = fence.map_or(1, |f| f + 1);
            let found = (from..open.len()).find(|&k| implied.contains(&tree.name(open[k])));
            if let Some(k) = found {
                open.truncate(k);
            }
        }
        let void = VOID.contains(&name.as_str()) || inside.trim_end().ends_with('/');
        if open.len() > MAX_DEPTH && !void {
            flattened += 1;
            continue;
        }
        let kind = Kind::Element {
            attrs: attributes(inside),
            name,
        };
        if let Some(id) = add(&mut tree, &open, kind) {
            if !void {
                open.push(id);
            }
        }
    }
    tree
}

// ---------------------------------------------------------------- writing

/// Markdown punctuation that would change meaning in plain text.
fn escape(text: &str, table: bool) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        if matches!(c, '\\' | '*' | '_' | '`' | '[' | ']') || (table && c == '|') {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

/// Runs of whitespace as one space.
fn collapse(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut space = false;
    for c in text.chars() {
        if c.is_whitespace() {
            space = true;
        } else {
            if space {
                out.push(' ');
                space = false;
            }
            out.push(c);
        }
    }
    if space {
        out.push(' ');
    }
    out
}

/// A run of `c` one longer than any run of it in `text`.
fn fence_for(text: &str, c: char, min: usize) -> String {
    let (mut run, mut longest) = (0, 0);
    for ch in text.chars() {
        if ch == c {
            run += 1;
            longest = longest.max(run);
        } else {
            run = 0;
        }
    }
    std::iter::repeat_n(c, (longest + 1).max(min)).collect()
}

/// A link destination as Markdown writes it.
fn destination(url: &str) -> Option<String> {
    let url = url.trim();
    let lower = url.to_ascii_lowercase();
    if url.is_empty()
        || lower.starts_with("javascript:")
        || lower.starts_with("data:")
        || lower.starts_with("vbscript:")
        || url.len() > 4096
    {
        return None;
    }
    Some(if url.contains([' ', '(', ')', '<', '>']) {
        format!("<{}>", url.replace(['<', '>'], ""))
    } else {
        url.to_owned()
    })
}

/// The output so far, with its size watched.
struct Out {
    over: bool,
}
impl Out {
    fn check(&mut self, s: &str) {
        if s.len() > MAX_OUTPUT {
            self.over = true;
        }
    }
}

/// Wrap `inner` in `mark` on both sides, keeping its outer spaces outside.
fn emphasis(inner: &str, mark: &str) -> String {
    let core = inner.trim();
    if core.is_empty() {
        return inner.to_owned();
    }
    let lead = &inner[..inner.len() - inner.trim_start().len()];
    let tail = &inner[inner.trim_end().len()..];
    format!("{lead}{mark}{core}{mark}{tail}")
}

impl Tree {
    /// All text below `id`, as written (for `<pre>`).
    fn raw_text(&self, id: usize, out: &mut String, depth: usize) {
        match &self.nodes[id].kind {
            Kind::Text(t) => out.push_str(t),
            Kind::Element { name, .. } if name == "br" => out.push('\n'),
            Kind::Element { .. } => {
                if depth < MAX_DEPTH {
                    for &c in &self.nodes[id].children {
                        self.raw_text(c, out, depth + 1);
                    }
                }
            }
        }
    }

    /// Inline Markdown for `id` and below. `table`: inside a table cell
    /// (line breaks become spaces, pipes are escaped).
    fn inline(&self, id: usize, out: &mut String, table: bool, depth: usize, o: &mut Out) {
        if depth > MAX_DEPTH * 2 || o.over {
            return;
        }
        let name = match &self.nodes[id].kind {
            Kind::Text(t) => {
                let text = collapse(t);
                // No doubled spaces where pieces of text meet.
                let text = if out.ends_with(' ') {
                    text.trim_start()
                } else {
                    &text
                };
                out.push_str(&escape(text, table));
                o.check(out);
                return;
            }
            Kind::Element { name, .. } => name.as_str(),
        };
        let children = |out: &mut String, o: &mut Out| {
            for &c in &self.nodes[id].children {
                self.inline(c, out, table, depth + 1, o);
            }
        };
        let wrapped = |mark: &str, out: &mut String, o: &mut Out| {
            let mut inner = String::new();
            children(&mut inner, o);
            out.push_str(&emphasis(&inner, mark));
        };
        match name {
            "br" => out.push_str(if table { " " } else { "\n" }),
            "b" | "strong" => wrapped("**", out, o),
            "i" | "em" | "cite" | "dfn" | "var" => wrapped("*", out, o),
            "s" | "del" | "strike" => wrapped("~~", out, o),
            "mark" => wrapped("==", out, o),
            "code" | "kbd" | "samp" | "tt" => {
                let mut text = String::new();
                self.raw_text(id, &mut text, depth);
                let text = collapse(&text);
                if !text.trim().is_empty() {
                    let ticks = fence_for(&text, '`', 1);
                    let pad = if text.starts_with('`') || text.ends_with('`') {
                        " "
                    } else {
                        ""
                    };
                    let text = if table {
                        text.replace('|', "\\|")
                    } else {
                        text
                    };
                    out.push_str(&format!("{ticks}{pad}{text}{pad}{ticks}"));
                }
            }
            "a" => {
                let mut label = String::new();
                children(&mut label, o);
                let label = label.trim().to_owned();
                match self.attr(id, "href").and_then(destination) {
                    Some(href) if label.is_empty() => {
                        out.push_str(&format!("<{}>", href.trim_matches(['<', '>'])))
                    }
                    Some(href) => out.push_str(&format!("[{label}]({href})")),
                    None => out.push_str(&label),
                }
            }
            "img" => {
                let alt = collapse(self.attr(id, "alt").unwrap_or_default());
                let alt = escape(alt.trim(), table);
                match self.attr(id, "src").and_then(destination) {
                    Some(src) => {
                        let label = if alt.is_empty() { "image".into() } else { alt };
                        out.push_str(&format!("[{label}]({src})"));
                    }
                    None => out.push_str(&alt),
                }
            }
            "input" => {
                if self
                    .attr(id, "type")
                    .is_some_and(|t| t.eq_ignore_ascii_case("checkbox"))
                {
                    let checked = self.attr(id, "checked").is_some();
                    out.push_str(if checked { "[x] " } else { "[ ] " });
                }
            }
            "ul" | "ol" | "table" | "pre" | "blockquote" | "hr" => {
                // A block inside inline text: its text, spaced.
                let mut inner = String::new();
                children(&mut inner, o);
                out.push(' ');
                out.push_str(inner.trim());
                out.push(' ');
            }
            _ => children(out, o),
        }
        o.check(out);
    }

    /// The Markdown blocks for the children of `id`.
    fn blocks(&self, id: usize, depth: usize, o: &mut Out) -> Vec<String> {
        let mut blocks = Vec::new();
        let mut para = String::new();
        let flush = |para: &mut String, blocks: &mut Vec<String>| {
            let text = para
                .split('\n')
                .map(str::trim)
                .collect::<Vec<_>>()
                .join("\n");
            let text = text.trim();
            if !text.is_empty() {
                blocks.push(guard_start(text));
            }
            para.clear();
        };
        for &c in &self.nodes[id].children {
            if o.over {
                break;
            }
            let name = self.name(c);
            if !BLOCKS.contains(&name) || depth > MAX_DEPTH * 2 {
                self.inline(c, &mut para, false, depth + 1, o);
                continue;
            }
            flush(&mut para, &mut blocks);
            match name {
                "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
                    let level = usize::from(name.as_bytes()[1] - b'0');
                    let mut text = String::new();
                    self.inline(c, &mut text, false, depth + 1, o);
                    let text = collapse(&text.replace('\n', " "));
                    if !text.trim().is_empty() {
                        blocks.push(format!("{} {}", "#".repeat(level), text.trim()));
                    }
                }
                "ul" | "ol" => {
                    let list = self.list(c, depth + 1, o);
                    if !list.is_empty() {
                        blocks.push(list);
                    }
                }
                "li" => {
                    // An item outside a list: a bullet of its own.
                    let item = self.blocks(c, depth + 1, o).join("\n");
                    if !item.trim().is_empty() {
                        blocks.push(indent_item("- ", &item));
                    }
                }
                "blockquote" => {
                    let inner = self.blocks(c, depth + 1, o).join("\n\n");
                    if !inner.trim().is_empty() {
                        blocks.push(
                            inner
                                .lines()
                                .map(|l| {
                                    if l.is_empty() {
                                        ">".to_owned()
                                    } else {
                                        format!("> {l}")
                                    }
                                })
                                .collect::<Vec<_>>()
                                .join("\n"),
                        );
                    }
                }
                "pre" => {
                    let mut text = String::new();
                    self.raw_text(c, &mut text, depth);
                    let text = text.strip_suffix('\n').unwrap_or(&text);
                    let language = self.nodes[c]
                        .children
                        .iter()
                        .find(|&&k| self.name(k) == "code")
                        .and_then(|&k| self.attr(k, "class"))
                        .and_then(|class| {
                            class.split_whitespace().find_map(|w| {
                                w.strip_prefix("language-")
                                    .or_else(|| w.strip_prefix("lang-"))
                            })
                        })
                        .filter(|l| {
                            l.chars()
                                .all(|c| c.is_ascii_alphanumeric() || "+-#_.".contains(c))
                        })
                        .unwrap_or("");
                    let fence = fence_for(text, '`', 3);
                    blocks.push(format!("{fence}{language}\n{text}\n{fence}"));
                }
                "hr" => blocks.push("---".into()),
                "table" => {
                    if let Some(table) = self.table(c, depth + 1, o) {
                        blocks.push(table);
                    }
                }
                "dt" => {
                    let mut text = String::new();
                    self.inline(c, &mut text, false, depth + 1, o);
                    if !text.trim().is_empty() {
                        blocks.push(emphasis(text.trim(), "**"));
                    }
                }
                _ => blocks.extend(self.blocks(c, depth + 1, o)),
            }
        }
        flush(&mut para, &mut blocks);
        blocks
    }

    fn list(&self, id: usize, depth: usize, o: &mut Out) -> String {
        let ordered = self.name(id) == "ol";
        let mut number = self
            .attr(id, "start")
            .and_then(|s| s.trim().parse::<u64>().ok())
            .unwrap_or(1)
            .min(999_999_999);
        let mut items = Vec::new();
        for &c in &self.nodes[id].children {
            let name = self.name(c);
            let body = match name {
                "li" => self.blocks(c, depth + 1, o).join("\n"),
                // A list directly inside a list nests under the item before.
                "ul" | "ol" => {
                    let nested = self.list(c, depth + 1, o);
                    if let Some(last) = items.last_mut() {
                        let last: &mut String = last;
                        last.push('\n');
                        last.push_str(
                            &nested
                                .lines()
                                .map(|l| {
                                    if l.is_empty() {
                                        String::new()
                                    } else {
                                        format!("  {l}")
                                    }
                                })
                                .collect::<Vec<_>>()
                                .join("\n"),
                        );
                        continue;
                    }
                    nested
                }
                "" => {
                    let mut t = String::new();
                    self.inline(c, &mut t, false, depth + 1, o);
                    if t.trim().is_empty() {
                        continue;
                    }
                    t.trim().to_owned()
                }
                _ => self.blocks(c, depth + 1, o).join("\n"),
            };
            let marker = if ordered {
                let m = format!("{number}. ");
                number += 1;
                m
            } else {
                "- ".to_owned()
            };
            items.push(indent_item(&marker, body.trim()));
        }
        items.join("\n")
    }

    fn table(&self, id: usize, depth: usize, o: &mut Out) -> Option<String> {
        let mut rows: Vec<Vec<String>> = Vec::new();
        // Rows in document order, through thead/tbody/tfoot.
        let mut ordered = Vec::new();
        self.collect_rows(id, depth, &mut ordered);
        for tr in ordered.into_iter().take(4096) {
            let mut cells = Vec::new();
            for &cell in &self.nodes[tr].children {
                let name = self.name(cell);
                if name != "td" && name != "th" {
                    continue;
                }
                let mut text = String::new();
                self.inline(cell, &mut text, true, depth + 1, o);
                cells.push(collapse(&text.replace('\n', " ")).trim().to_owned());
                if cells.len() >= 64 {
                    break;
                }
            }
            if !cells.is_empty() {
                rows.push(cells);
            }
        }
        if rows.is_empty() {
            return None;
        }
        let columns = rows.iter().map(Vec::len).max().unwrap_or(1);
        Some(table_edit::from_cells(rows, vec![Align::None; columns]))
    }

    fn collect_rows(&self, id: usize, depth: usize, out: &mut Vec<usize>) {
        if depth > MAX_DEPTH * 2 {
            return;
        }
        for &c in &self.nodes[id].children {
            match self.name(c) {
                "tr" => out.push(c),
                "thead" | "tbody" | "tfoot" => self.collect_rows(c, depth + 1, out),
                _ => {}
            }
        }
    }
}

/// A list item: the marker, then its further lines indented under it.
fn indent_item(marker: &str, body: &str) -> String {
    let pad = " ".repeat(marker.len());
    let mut out = String::with_capacity(body.len() + marker.len());
    for (k, line) in body.lines().enumerate() {
        if k == 0 {
            out.push_str(marker);
            out.push_str(line);
        } else {
            out.push('\n');
            if !line.is_empty() {
                out.push_str(&pad);
                out.push_str(line);
            }
        }
    }
    if body.is_empty() {
        out.push_str(marker.trim_end());
    }
    out
}

/// A paragraph that would start a heading, quote or list item when
/// written as is gets its first mark escaped.
fn guard_start(text: &str) -> String {
    let first = text.as_bytes()[0];
    let numbered = {
        let digits = text.bytes().take_while(u8::is_ascii_digit).count();
        digits > 0 && text[digits..].starts_with(". ")
    };
    if matches!(first, b'#' | b'>') || text.starts_with("- ") || text.starts_with("+ ") {
        format!("\\{text}")
    } else if numbered {
        let digits = text.bytes().take_while(u8::is_ascii_digit).count();
        format!("{}\\{}", &text[..digits], &text[digits..])
    } else {
        text.to_owned()
    }
}

/// The Markdown for an HTML fragment, or `None` when it holds no text or
/// is too large to convert.
pub(super) fn to_markdown(html: &str) -> Option<String> {
    let tree = parse(html);
    let mut o = Out { over: false };
    let blocks = tree.blocks(0, 0, &mut o);
    if o.over {
        return None;
    }
    let mut out = String::new();
    for block in blocks {
        if !out.is_empty() {
            out.push_str("\n\n");
        }
        out.push_str(block.trim_end());
        if out.len() > MAX_OUTPUT {
            return None;
        }
    }
    // Trailing spaces on lines, and runs of blank lines.
    let mut tidy = String::with_capacity(out.len());
    let mut blank = 0;
    for line in out.lines() {
        let line = line.trim_end();
        if line.is_empty() {
            blank += 1;
            if blank > 1 {
                continue;
            }
        } else {
            blank = 0;
        }
        if !tidy.is_empty() {
            tidy.push('\n');
        }
        tidy.push_str(line);
    }
    let tidy = tidy.trim().to_owned();
    (!tidy.is_empty()).then_some(tidy)
}

#[cfg(test)]
mod tests {
    use super::to_markdown;

    fn md(html: &str) -> String {
        to_markdown(html).unwrap()
    }

    #[test]
    fn headings_paragraphs_and_emphasis() {
        assert_eq!(
            md("<h1>Title</h1><p>Some <b>bold</b> and <em>italic</em> text.</p><h3>Sub <i>part</i></h3>"),
            "# Title\n\nSome **bold** and *italic* text.\n\n### Sub *part*"
        );
        assert_eq!(
            md("<p><strong> spaced </strong>word</p>"),
            "**spaced** word"
        );
        assert_eq!(
            md("<p>a<del>gone</del> <s>x</s> <mark>hi</mark></p>"),
            "a~~gone~~ ~~x~~ ==hi=="
        );
        // Markdown marks in text are escaped; a paragraph is not a heading.
        assert_eq!(md("<p>2 * 3 = [six]</p>"), "2 \\* 3 = \\[six\\]");
        assert_eq!(
            md("<p># not a heading</p><p>1. not a list</p>"),
            "\\# not a heading\n\n1\\. not a list"
        );
        // Entities and whitespace.
        assert_eq!(
            md("<p>Fish&nbsp;&amp;&#32;chips&#x21;\n\n  ok &bogus; &#99999999;</p>"),
            "Fish & chips! ok &bogus; \u{FFFD}"
        );
    }

    #[test]
    fn links_images_code_quotes_and_rules() {
        assert_eq!(
            md("<p>See <a href=\"https://example.org/a b\">the site</a> or <a href=\"https://x.org\"></a>.</p>"),
            "See [the site](<https://example.org/a b>) or <https://x.org>."
        );
        assert_eq!(md("<a href=\"javascript:alert(1)\">click</a>"), "click");
        assert_eq!(
            md("<p><img src=\"https://x.org/cat.png\" alt=\"A cat\"> <img src=\"data:image/png;base64,AAAA\" alt=\"inline\"></p>"),
            "[A cat](https://x.org/cat.png) inline"
        );
        assert_eq!(md("<p>Use <code>a`b</code> here</p>"), "Use ``a`b`` here");
        assert_eq!(
            md("<pre><code class=\"language-rust\">fn main() {\n    println!(\"*\");\n}\n</code></pre>"),
            "```rust\nfn main() {\n    println!(\"*\");\n}\n```"
        );
        assert_eq!(
            md("<pre>has ``` inside</pre>"),
            "````\nhas ``` inside\n````"
        );
        assert_eq!(
            md("<blockquote><p>One</p><p>Two <b>b</b></p></blockquote><hr><p>after</p>"),
            "> One\n>\n> Two **b**\n\n---\n\nafter"
        );
    }

    #[test]
    fn lists_nest_number_and_hold_tasks() {
        assert_eq!(
            md("<ul><li>One</li><li>Two<ul><li>Inner <b>b</b></li><li>Inner 2<ol><li>Deep</li></ol></li></ul></li><li>Three</ul>"),
            "- One\n- Two\n  - Inner **b**\n  - Inner 2\n    1. Deep\n- Three"
        );
        assert_eq!(md("<ol start=\"3\"><li>c<li>d</ol>"), "3. c\n4. d");
        assert_eq!(
            md("<ul><li><input type=\"checkbox\" checked> done</li><li><input type=checkbox> todo</li></ul>"),
            "- [x] done\n- [ ] todo"
        );
        // A list placed directly inside a list nests under the item before.
        assert_eq!(md("<ul><li>a</li><ul><li>b</li></ul></ul>"), "- a\n  - b");
        // Paragraphs inside items stay under the item.
        assert_eq!(
            md("<ol><li><p>First</p><p>more</p></li></ol>"),
            "1. First\n   more"
        );
    }

    #[test]
    fn tables_become_lined_up_markdown_tables() {
        assert_eq!(
            md("<table><thead><tr><th>Name</th><th>Qty</th></tr></thead><tbody><tr><td>Tea | hot</td><td><b>2</b></td></tr><tr><td>Cake</td></tr></tbody></table>"),
            "| Name       | Qty   |\n| ---------- | ----- |\n| Tea \\| hot | **2** |\n| Cake       |       |"
        );
        // Rows without a header still make a table; implied closes work.
        assert_eq!(
            md("<table><tr><td>a<td>b<tr><td>c<td>d</table>"),
            "| a   | b   |\n| --- | --- |\n| c   | d   |"
        );
    }

    #[test]
    fn browser_clipboard_fragments_and_noise_are_handled() {
        let html = "<html><head><meta charset=\"utf-8\"><style>p{color:red}</style><title>x</title></head><body><!--StartFragment--><div><span style=\"font-weight:bold\">Hello</span> <span>world</span></div><script>alert('x')</script><!--EndFragment--></body></html>";
        assert_eq!(md(html), "Hello world");
        assert_eq!(md("<p>a<br>b</p>"), "a\nb");
        assert_eq!(md("<div>one</div><div>two</div>"), "one\n\ntwo");
        assert!(to_markdown("<p>   </p><script>x</script>").is_none());
        assert_eq!(md("plain < text > here"), "plain < text > here");
        assert_eq!(md("<P CLASS=x>Upper <B>case</B></P>"), "Upper **case**");
    }

    #[test]
    fn hostile_input_stays_bounded() {
        // Deep nesting is flattened, not recursed into.
        let deep = "<div>".repeat(200_000) + "core" + &"</div>".repeat(200_000);
        let started = std::time::Instant::now();
        assert_eq!(md(&deep), "core");
        let nested = "<ul><li>x".repeat(5_000);
        let out = md(&nested);
        assert!(out.starts_with("- x\n  - x"));
        // Nesting stops deepening at the limit; every item is kept.
        let deepest = out
            .lines()
            .map(|l| l.len() - l.trim_start().len())
            .max()
            .unwrap();
        assert!(deepest <= 2 * super::MAX_DEPTH, "{deepest}");
        assert!(out.lines().count() <= 5_000);
        // Unclosed tags, stray brackets, comment and tag storms.
        let storm =
            "<".repeat(100_000) + &"<!--".repeat(1000) + "<b><i><a href=x>" + &"&#".repeat(50_000);
        let _ = to_markdown(&storm);
        let attrs = format!("<p {}>t</p>", "a=b ".repeat(100_000));
        assert_eq!(md(&attrs), "t");
        // Huge input is cut at the limit; very many nodes are capped.
        let many = "<b>x</b>".repeat(400_000);
        let out = to_markdown(&many).unwrap();
        assert!(out.len() < super::MAX_INPUT);
        assert!(
            started.elapsed().as_secs() < 20,
            "took {:?}",
            started.elapsed()
        );
        // Never splits a character.
        let cut = "é".repeat(super::MAX_INPUT);
        assert!(to_markdown(&cut).is_some());
    }
}
