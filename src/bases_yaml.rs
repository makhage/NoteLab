//! A small, bounded YAML subset for `.base` files, read and written without
//! a YAML crate. It covers what these files use: block mappings and
//! sequences, plain, quoted and block (`|`, `>`) scalars, one-line flow
//! lists and maps, and comments. Comments, blank lines, key order and the
//! style of each scalar are kept, so a file written elsewhere comes back
//! as it was apart from the values that changed.
//!
//! Anchors, aliases, tags, complex keys and multi-line flow collections are
//! refused with the line they are on: a caller can then keep the file
//! read-only instead of guessing.
use std::fmt;

/// The largest file read.
pub const MAX_BYTES: usize = 512 * 1024;
/// Nesting deeper than this is refused.
pub const MAX_DEPTH: usize = 24;
/// More values than this are refused.
pub const MAX_NODES: usize = 20_000;
const MAX_LINES: usize = 40_000;

/// How a scalar was (or will be) written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Style {
    Plain,
    Single,
    Double,
    /// `|`: newlines kept.
    Literal,
    /// `>`: lines folded into spaces.
    Folded,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Scalar {
    pub text: String,
    pub style: Style,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Node {
    Scalar(Scalar),
    Seq(Seq),
    Map(Map),
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Seq {
    pub items: Vec<Item>,
    /// Written on one line, `[a, b]`.
    pub flow: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    /// Comment and blank lines before the item (`""` is a blank line).
    pub comments: Vec<String>,
    pub value: Node,
    /// A `# comment` after a one-line value.
    pub comment: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Map {
    pub entries: Vec<Entry>,
    /// Written on one line, `{a: b}`.
    pub flow: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub comments: Vec<String>,
    pub key: String,
    pub key_style: Style,
    pub value: Node,
    /// A `# comment` after the value (or after `key:` for a block value).
    pub comment: Option<String>,
}

/// A whole file: its top-level mapping and the comments around it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Document {
    pub root: Map,
    /// The file began with `---`.
    pub marker: bool,
    /// Comment and blank lines after the last value.
    pub tail: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct YamlError {
    /// 1-based line number (0 when not tied to a line).
    pub line: usize,
    pub message: String,
}
impl fmt::Display for YamlError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.line > 0 {
            write!(f, "line {}: {}", self.line, self.message)
        } else {
            write!(f, "{}", self.message)
        }
    }
}
type Res<T> = Result<T, YamlError>;
fn err<T>(line: usize, message: impl Into<String>) -> Res<T> {
    Err(YamlError {
        line,
        message: message.into(),
    })
}

impl Scalar {
    pub fn null() -> Self {
        Scalar {
            text: String::new(),
            style: Style::Plain,
        }
    }
    /// A string value: plain when that reads back as the same string,
    /// quoted otherwise (including text other readers would take for a
    /// number, a truth value or nothing).
    pub fn string(text: &str) -> Self {
        let style = if plain_safe(text) && !looks_typed(text) {
            Style::Plain
        } else if !text.contains(['\'', '\n']) && !text.chars().any(char::is_control) {
            Style::Single
        } else {
            Style::Double
        };
        Scalar {
            text: text.to_owned(),
            style,
        }
    }
    /// A bare value (a number, a word) written plain when it can be.
    pub fn plain(text: &str) -> Self {
        if plain_safe(text) {
            Scalar {
                text: text.to_owned(),
                style: Style::Plain,
            }
        } else {
            Scalar::string(text)
        }
    }
    pub fn is_null(&self) -> bool {
        self.style == Style::Plain
            && matches!(self.text.as_str(), "" | "~" | "null" | "Null" | "NULL")
    }
}

impl Node {
    pub fn str(text: &str) -> Self {
        Node::Scalar(Scalar::string(text))
    }
    pub fn plain(text: &str) -> Self {
        Node::Scalar(Scalar::plain(text))
    }
    pub fn null() -> Self {
        Node::Scalar(Scalar::null())
    }
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Node::Scalar(s) if !s.is_null() => Some(&s.text),
            _ => None,
        }
    }
    pub fn as_map(&self) -> Option<&Map> {
        match self {
            Node::Map(m) => Some(m),
            _ => None,
        }
    }
    pub fn as_seq(&self) -> Option<&Seq> {
        match self {
            Node::Seq(s) => Some(s),
            _ => None,
        }
    }
    pub fn is_null(&self) -> bool {
        matches!(self, Node::Scalar(s) if s.is_null())
    }
    /// Same values, ignoring comments and how scalars are quoted.
    pub fn same(&self, other: &Node) -> bool {
        match (self, other) {
            (Node::Scalar(a), Node::Scalar(b)) => {
                (a.is_null() && b.is_null()) || (!a.is_null() && !b.is_null() && a.text == b.text)
            }
            (Node::Seq(a), Node::Seq(b)) => {
                a.items.len() == b.items.len()
                    && a.items
                        .iter()
                        .zip(&b.items)
                        .all(|(x, y)| x.value.same(&y.value))
            }
            (Node::Map(a), Node::Map(b)) => {
                a.entries.len() == b.entries.len()
                    && a.entries
                        .iter()
                        .zip(&b.entries)
                        .all(|(x, y)| x.key == y.key && x.value.same(&y.value))
            }
            _ => false,
        }
    }
    fn count(&self) -> usize {
        match self {
            Node::Scalar(_) => 1,
            Node::Seq(s) => 1 + s.items.iter().map(|i| i.value.count()).sum::<usize>(),
            Node::Map(m) => 1 + m.entries.iter().map(|e| e.value.count()).sum::<usize>(),
        }
    }
}

impl Seq {
    pub fn of(values: Vec<Node>) -> Self {
        Seq {
            items: values
                .into_iter()
                .map(|value| Item {
                    comments: Vec::new(),
                    value,
                    comment: None,
                })
                .collect(),
            flow: false,
        }
    }
}

impl Map {
    pub fn get(&self, key: &str) -> Option<&Node> {
        self.entries.iter().find(|e| e.key == key).map(|e| &e.value)
    }
    pub fn get_mut(&mut self, key: &str) -> Option<&mut Node> {
        self.entries
            .iter_mut()
            .find(|e| e.key == key)
            .map(|e| &mut e.value)
    }
    /// Replace the value of `key`, keeping its place and comments, or add it.
    pub fn set(&mut self, key: &str, value: Node) {
        match self.entries.iter_mut().find(|e| e.key == key) {
            Some(e) => {
                // A scalar's trailing comment does not suit a new block value.
                if !matches!(value, Node::Scalar(_)) && matches!(e.value, Node::Scalar(_)) {
                    e.comment = None;
                }
                e.value = value;
            }
            None => self.entries.push(Entry {
                comments: Vec::new(),
                key: key.to_owned(),
                key_style: if plain_safe(key) {
                    Style::Plain
                } else {
                    Style::Double
                },
                value,
                comment: None,
            }),
        }
    }
    /// Set `key` only when the value differs, so unchanged values keep
    /// their original form.
    pub fn update(&mut self, key: &str, value: Node) {
        if !self.get(key).is_some_and(|old| old.same(&value)) {
            self.set(key, value);
        }
    }
    pub fn remove(&mut self, key: &str) -> bool {
        let before = self.entries.len();
        self.entries.retain(|e| e.key != key);
        self.entries.len() != before
    }
}

// ---------------------------------------------------------------- reading

struct Line {
    /// 1-based.
    no: usize,
    indent: usize,
    /// Without its indentation or trailing spaces.
    text: String,
    raw: String,
}
impl Line {
    fn blank(&self) -> bool {
        self.text.is_empty()
    }
    fn comment(&self) -> bool {
        self.text.starts_with('#')
    }
    fn significant(&self) -> bool {
        !self.blank() && !self.comment()
    }
    fn seq_item(&self) -> bool {
        self.text == "-" || self.text.starts_with("- ")
    }
}

struct Parser {
    lines: Vec<Line>,
    pos: usize,
    nodes: usize,
}

/// Read a document.
pub fn parse(text: &str) -> Res<Document> {
    if text.len() > MAX_BYTES {
        return err(0, "the file is larger than 512 KiB");
    }
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut lines = Vec::new();
    for (i, raw) in text.lines().enumerate() {
        if i >= MAX_LINES {
            return err(i + 1, "too many lines");
        }
        let raw = raw.trim_end_matches('\r');
        let lead: String = raw
            .chars()
            .take_while(|c| *c == ' ' || *c == '\t')
            .collect();
        let rest = raw[lead.len()..].trim_end();
        if lead.contains('\t') && !rest.is_empty() {
            return err(i + 1, "tabs cannot indent YAML");
        }
        lines.push(Line {
            no: i + 1,
            indent: lead.len(),
            text: rest.to_owned(),
            raw: raw.to_owned(),
        });
    }
    let mut p = Parser {
        lines,
        pos: 0,
        nodes: 0,
    };
    let mut doc = Document::default();
    // A leading `---`, with comments before it kept as the first entry's.
    if let Some(j) = p.next_significant() {
        if p.lines[j].text == "---" && p.lines[j].indent == 0 {
            doc.marker = true;
            p.lines.remove(j);
        }
    }
    match p.next_significant() {
        None => {}
        Some(j) => {
            let indent = p.lines[j].indent;
            match p.block(indent, 0)? {
                Node::Map(m) => doc.root = m,
                _ => return err(p.lines[j].no, "a base file must be a mapping of keys"),
            }
        }
    }
    if let Some(j) = p.next_significant() {
        let line = &p.lines[j];
        return if matches!(line.text.as_str(), "---" | "...") {
            err(line.no, "only one document per file is supported")
        } else {
            err(
                line.no,
                "this line is indented differently from its neighbours",
            )
        };
    }
    doc.tail = p.take_comments();
    while doc.tail.last().is_some_and(String::is_empty) {
        doc.tail.pop();
    }
    Ok(doc)
}

impl Parser {
    fn next_significant(&self) -> Option<usize> {
        (self.pos..self.lines.len()).find(|&i| self.lines[i].significant())
    }
    fn take_comments(&mut self) -> Vec<String> {
        let mut out = Vec::new();
        while self.pos < self.lines.len() && !self.lines[self.pos].significant() {
            out.push(self.lines[self.pos].text.clone());
            self.pos += 1;
        }
        out
    }
    fn count(&mut self, line: usize) -> Res<()> {
        self.nodes += 1;
        if self.nodes > MAX_NODES {
            return err(line, "the file holds too many values");
        }
        Ok(())
    }

    /// The block (mapping or sequence) whose first line is the next
    /// significant line, at `indent`.
    fn block(&mut self, indent: usize, depth: usize) -> Res<Node> {
        let j = self.next_significant().expect("a significant line");
        let line = &self.lines[j];
        if depth > MAX_DEPTH {
            return err(line.no, "values are nested too deeply");
        }
        if line.seq_item() {
            return Ok(Node::Seq(self.seq(indent, depth)?));
        }
        if key_split(&line.text).is_some() {
            return Ok(Node::Map(self.map(indent, depth)?));
        }
        // A lone scalar (or flow collection) below a key.
        let (no, text) = (line.no, line.text.clone());
        self.pos = j + 1;
        let (node, _) = self.inline_value(&text, indent.saturating_sub(1), no, depth)?;
        Ok(node)
    }

    fn map(&mut self, indent: usize, depth: usize) -> Res<Map> {
        let mut map = Map::default();
        loop {
            let Some(j) = self.next_significant() else {
                break;
            };
            let line = &self.lines[j];
            if line.indent != indent || line.seq_item() {
                if line.indent > indent {
                    return err(line.no, "this line is indented more than the keys above it");
                }
                break;
            }
            let no = line.no;
            let text = line.text.clone();
            if text.starts_with("? ") || text == "?" {
                return err(no, "complex keys are not supported");
            }
            let Some((key, key_style, rest)) = key_split(&text) else {
                return err(no, "expected `key: value`");
            };
            if map.entries.iter().any(|e| e.key == key) {
                return err(no, format!("the key {key} appears twice"));
            }
            self.count(no)?;
            let comments = self.take_comments();
            self.pos += 1;
            let (value, comment) = self.value_after(rest, indent, no, depth, true)?;
            map.entries.push(Entry {
                comments,
                key,
                key_style,
                value,
                comment,
            });
        }
        Ok(map)
    }

    fn seq(&mut self, indent: usize, depth: usize) -> Res<Seq> {
        let mut seq = Seq::default();
        loop {
            let Some(j) = self.next_significant() else {
                break;
            };
            let line = &self.lines[j];
            if line.indent != indent || !line.seq_item() {
                if line.indent > indent {
                    return err(
                        line.no,
                        "this line is indented more than the items above it",
                    );
                }
                break;
            }
            let no = line.no;
            self.count(no)?;
            let comments = self.take_comments();
            let text = self.lines[self.pos].text.clone();
            let rest = text[1..].trim_start();
            let offset = text.len() - rest.len();
            let (value, comment) = if !rest.is_empty()
                && !rest.starts_with('#')
                && (key_split(rest).is_some() || rest == "-" || rest.starts_with("- "))
            {
                // `- key: value` (or `- - x`): a block that starts on this
                // line; read it as if it began on a line of its own.
                let line = &mut self.lines[self.pos];
                line.indent = indent + offset;
                line.text = rest.to_owned();
                (self.block(indent + offset, depth + 1)?, None)
            } else {
                self.pos += 1;
                self.value_after(rest, indent, no, depth, false)?
            };
            seq.items.push(Item {
                comments,
                value,
                comment,
            });
        }
        Ok(seq)
    }

    /// The value after `key:` (or `- `) on line `no`: inline, or the block
    /// below it.
    fn value_after(
        &mut self,
        rest: &str,
        indent: usize,
        no: usize,
        depth: usize,
        in_map: bool,
    ) -> Res<(Node, Option<String>)> {
        let rest = rest.trim();
        if rest.is_empty() || rest.starts_with('#') {
            let comment = (!rest.is_empty()).then(|| rest.to_owned());
            let below = self.next_significant().map(|j| &self.lines[j]);
            let node = match below {
                Some(l) if l.indent > indent => {
                    let at = l.indent;
                    self.block(at, depth + 1)?
                }
                // A sequence may sit at its key's own indentation.
                Some(l) if in_map && l.indent == indent && l.seq_item() => {
                    Node::Seq(self.seq(indent, depth + 1)?)
                }
                _ => Node::null(),
            };
            return Ok((node, comment));
        }
        self.inline_value(rest, indent, no, depth)
    }

    fn inline_value(
        &mut self,
        rest: &str,
        indent: usize,
        no: usize,
        depth: usize,
    ) -> Res<(Node, Option<String>)> {
        let first = rest.chars().next().unwrap_or(' ');
        match first {
            '|' | '>' => self.block_scalar(rest, indent, no),
            '[' | '{' => {
                let mut flow = Flow {
                    chars: rest.chars().collect(),
                    at: 0,
                    no,
                };
                let node = flow.value(depth + 1, self)?;
                flow.space();
                let tail: String = flow.chars[flow.at..].iter().collect();
                let tail = tail.trim();
                if !tail.is_empty() && !tail.starts_with('#') {
                    return err(
                        no,
                        "unexpected text after a list or map; multi-line ones are not supported",
                    );
                }
                Ok((node, (!tail.is_empty()).then(|| tail.to_owned())))
            }
            '"' | '\'' => {
                let (text, after) = self.quoted(rest, indent, no)?;
                let after = after.trim();
                if !after.is_empty() && !after.starts_with('#') {
                    return err(no, "unexpected text after a quoted value");
                }
                let style = if first == '"' {
                    Style::Double
                } else {
                    Style::Single
                };
                Ok((
                    Node::Scalar(Scalar { text, style }),
                    (!after.is_empty()).then(|| after.to_owned()),
                ))
            }
            '&' | '*' | '!' | '%' | '@' | '`' => {
                err(no, "anchors, aliases and tags are not supported")
            }
            _ => {
                let (value, comment) = match rest.find(" #") {
                    Some(i) => (rest[..i].trim_end(), Some(rest[i..].trim().to_owned())),
                    None => (rest, None),
                };
                if value.contains(": ") || value.ends_with(':') {
                    return err(no, "a value cannot hold `: ` unless it is quoted");
                }
                let mut text = value.to_owned();
                // Continuation lines, folded with spaces.
                while comment.is_none() {
                    let Some(line) = self.lines.get(self.pos) else {
                        break;
                    };
                    if !line.significant() || line.indent <= indent {
                        break;
                    }
                    if line.text.contains(" #") || key_split(&line.text).is_some() {
                        return err(line.no, "this line is indented more than the keys above it");
                    }
                    text.push(' ');
                    text.push_str(&line.text);
                    self.pos += 1;
                }
                Ok((
                    Node::Scalar(Scalar {
                        text,
                        style: Style::Plain,
                    }),
                    comment,
                ))
            }
        }
    }

    /// A quoted scalar starting at `rest`, possibly running onto later
    /// lines. Returns its text and what follows the closing quote.
    fn quoted(&mut self, rest: &str, _indent: usize, no: usize) -> Res<(String, String)> {
        let quote = rest.chars().next().unwrap_or('"');
        let mut source = rest[1..].to_owned();
        let mut extra = 0;
        loop {
            if let Some((text, after)) = close_quote(&source, quote, no)? {
                return Ok((text, after));
            }
            let Some(line) = self.lines.get(self.pos) else {
                return err(no, "a quoted value is never closed");
            };
            extra += 1;
            if extra > 200 {
                return err(no, "a quoted value is never closed");
            }
            // A line break inside quotes reads as a space; a blank line as a newline.
            if line.blank() {
                source.push('\n');
            } else {
                if !source.ends_with('\n') {
                    source.push(' ');
                }
                source.push_str(&line.text);
            }
            self.pos += 1;
        }
    }

    fn block_scalar(
        &mut self,
        rest: &str,
        indent: usize,
        no: usize,
    ) -> Res<(Node, Option<String>)> {
        let folded = rest.starts_with('>');
        let header: String = rest[1..]
            .chars()
            .take_while(|c| !c.is_whitespace())
            .collect();
        let comment = rest[1 + header.len()..].trim();
        if !comment.is_empty() && !comment.starts_with('#') {
            return err(no, "unexpected text after a block value marker");
        }
        let mut chomp = ' ';
        let mut explicit = None;
        for c in header.chars() {
            match c {
                '-' | '+' if chomp == ' ' => chomp = c,
                '1'..='9' if explicit.is_none() => explicit = c.to_digit(10),
                _ => return err(no, "unknown block value marker"),
            }
        }
        // Lines that belong to the value: blank ones, and ones indented
        // further than the key.
        let mut taken: Vec<&Line> = Vec::new();
        let mut end = self.pos;
        let mut content_indent = explicit.map(|n| indent + n as usize);
        while let Some(line) = self.lines.get(end) {
            if line.blank() {
                taken.push(line);
                end += 1;
                continue;
            }
            let at = *content_indent.get_or_insert(line.indent);
            if line.indent <= indent || line.indent < at {
                break;
            }
            taken.push(line);
            end += 1;
        }
        let at = content_indent.unwrap_or(indent + 1);
        let rows: Vec<String> = taken
            .iter()
            .map(|l| {
                if l.blank() {
                    String::new()
                } else {
                    l.raw.get(at..).unwrap_or("").to_owned()
                }
            })
            .collect();
        // Trailing blank lines go back to the document (comments), apart
        // from those a keep (`+`) marker asks for.
        let mut content_rows = rows.len();
        while content_rows > 0 && rows[content_rows - 1].is_empty() {
            content_rows -= 1;
        }
        let trailing = rows.len() - content_rows;
        let mut text = String::new();
        if folded {
            let mut previous_blank = true;
            for row in &rows[..content_rows] {
                if row.is_empty() {
                    text.push('\n');
                    previous_blank = true;
                } else if row.starts_with(' ') {
                    // More-indented lines keep their breaks.
                    if !text.is_empty() && !text.ends_with('\n') {
                        text.push('\n');
                    }
                    text.push_str(row);
                    text.push('\n');
                    previous_blank = true;
                } else {
                    if !previous_blank {
                        text.push(' ');
                    }
                    text.push_str(row);
                    previous_blank = false;
                }
            }
            text = text.trim_end_matches('\n').to_owned();
        } else {
            text = rows[..content_rows].join("\n");
        }
        match chomp {
            '-' => {}
            '+' => {
                if content_rows > 0 {
                    text.push('\n');
                }
                text.push_str(&"\n".repeat(trailing));
            }
            _ => {
                if content_rows > 0 {
                    text.push('\n');
                }
            }
        }
        // Keep trailing blank lines as blank lines of the document unless
        // the value kept them.
        let consumed = if chomp == '+' { end } else { end - trailing };
        self.pos = consumed;
        Ok((
            Node::Scalar(Scalar {
                text,
                style: if folded {
                    Style::Folded
                } else {
                    Style::Literal
                },
            }),
            (!comment.is_empty()).then(|| comment.to_owned()),
        ))
    }
}

/// `(key, style, rest after the colon)` when `text` starts with a key.
fn key_split(text: &str) -> Option<(String, Style, &str)> {
    if text.starts_with("- ") || text == "-" || text.starts_with(['[', '{', '#']) {
        return None;
    }
    let first = text.chars().next()?;
    if first == '"' || first == '\'' {
        let (key, after) = close_quote(&text[1..], first, 0).ok()??;
        let after_trim = after.trim_start();
        let rest = after_trim.strip_prefix(':')?;
        if !(rest.is_empty() || rest.starts_with(' ')) {
            return None;
        }
        let at = text.len() - rest.len();
        let style = if first == '"' {
            Style::Double
        } else {
            Style::Single
        };
        return Some((key, style, &text[at..]));
    }
    let bytes = text.as_bytes();
    for (i, &b) in bytes.iter().enumerate() {
        if b == b'#' && i > 0 && bytes[i - 1] == b' ' {
            return None;
        }
        if b == b':' && (i + 1 == bytes.len() || bytes[i + 1] == b' ') {
            let key = text[..i].trim_end();
            if key.is_empty() {
                return None;
            }
            return Some((key.to_owned(), Style::Plain, &text[i + 1..]));
        }
    }
    None
}

/// The text up to the closing `quote` and what follows it, or `None` when
/// the quote does not close in `source`.
fn close_quote(source: &str, quote: char, no: usize) -> Res<Option<(String, String)>> {
    let mut out = String::new();
    let mut chars = source.char_indices().peekable();
    while let Some((i, c)) = chars.next() {
        if quote == '\'' {
            if c == '\'' {
                if chars.peek().map(|(_, n)| *n) == Some('\'') {
                    chars.next();
                    out.push('\'');
                    continue;
                }
                return Ok(Some((out, source[i + 1..].to_owned())));
            }
            out.push(c);
            continue;
        }
        match c {
            '"' => return Ok(Some((out, source[i + 1..].to_owned()))),
            '\\' => {
                let Some((_, e)) = chars.next() else {
                    return Ok(None);
                };
                match e {
                    'n' => out.push('\n'),
                    't' => out.push('\t'),
                    'r' => out.push('\r'),
                    '0' => out.push('\0'),
                    '\\' => out.push('\\'),
                    '"' => out.push('"'),
                    '/' => out.push('/'),
                    ' ' => out.push(' '),
                    'u' | 'x' | 'U' => {
                        let n = match e {
                            'x' => 2,
                            'u' => 4,
                            _ => 8,
                        };
                        let hex: String = (0..n)
                            .filter_map(|_| chars.next().map(|(_, h)| h))
                            .collect();
                        let ch = u32::from_str_radix(&hex, 16).ok().and_then(char::from_u32);
                        match ch {
                            Some(ch) if hex.len() == n => out.push(ch),
                            _ => return err(no, "a quoted value has a bad \\u escape"),
                        }
                    }
                    _ => return err(no, format!("unknown escape \\{e} in a quoted value")),
                }
            }
            c => out.push(c),
        }
    }
    Ok(None)
}

/// One-line flow collections: `[a, "b", {c: d}]`.
struct Flow {
    chars: Vec<char>,
    at: usize,
    no: usize,
}
impl Flow {
    fn space(&mut self) {
        while self.chars.get(self.at).is_some_and(|c| *c == ' ') {
            self.at += 1;
        }
    }
    fn peek(&self) -> Option<char> {
        self.chars.get(self.at).copied()
    }
    fn value(&mut self, depth: usize, p: &mut Parser) -> Res<Node> {
        if depth > MAX_DEPTH {
            return err(self.no, "values are nested too deeply");
        }
        p.count(self.no)?;
        self.space();
        match self.peek() {
            Some('[') => {
                self.at += 1;
                let mut seq = Seq {
                    items: Vec::new(),
                    flow: true,
                };
                loop {
                    self.space();
                    if self.peek() == Some(']') {
                        self.at += 1;
                        return Ok(Node::Seq(seq));
                    }
                    let value = self.value(depth + 1, p)?;
                    seq.items.push(Item {
                        comments: Vec::new(),
                        value,
                        comment: None,
                    });
                    self.space();
                    match self.peek() {
                        Some(',') => self.at += 1,
                        Some(']') => {}
                        _ => {
                            return err(self.no, "a list needs `,` between items and a closing `]`")
                        }
                    }
                }
            }
            Some('{') => {
                self.at += 1;
                let mut map = Map {
                    entries: Vec::new(),
                    flow: true,
                };
                loop {
                    self.space();
                    if self.peek() == Some('}') {
                        self.at += 1;
                        return Ok(Node::Map(map));
                    }
                    let key = match self.value(depth + 1, p)? {
                        Node::Scalar(s) => s,
                        _ => return err(self.no, "map keys must be plain text"),
                    };
                    self.space();
                    let value = if self.peek() == Some(':') {
                        self.at += 1;
                        self.value(depth + 1, p)?
                    } else {
                        Node::null()
                    };
                    map.entries.push(Entry {
                        comments: Vec::new(),
                        key: key.text,
                        key_style: key.style,
                        value,
                        comment: None,
                    });
                    self.space();
                    match self.peek() {
                        Some(',') => self.at += 1,
                        Some('}') => {}
                        _ => {
                            return err(
                                self.no,
                                "a map needs `,` between entries and a closing `}`",
                            )
                        }
                    }
                }
            }
            Some(q @ ('"' | '\'')) => {
                let source: String = self.chars[self.at + 1..].iter().collect();
                let Some((text, after)) = close_quote(&source, q, self.no)? else {
                    return err(self.no, "a quoted value is never closed");
                };
                self.at = self.chars.len() - after.chars().count();
                Ok(Node::Scalar(Scalar {
                    text,
                    style: if q == '"' {
                        Style::Double
                    } else {
                        Style::Single
                    },
                }))
            }
            Some('&' | '*' | '!') => err(self.no, "anchors, aliases and tags are not supported"),
            _ => {
                let start = self.at;
                while let Some(c) = self.peek() {
                    if matches!(c, ',' | ']' | '}') {
                        break;
                    }
                    if c == ':' && self.chars.get(self.at + 1).is_none_or(|n| *n == ' ') {
                        break;
                    }
                    self.at += 1;
                }
                let text: String = self.chars[start..self.at].iter().collect();
                Ok(Node::Scalar(Scalar {
                    text: text.trim().to_owned(),
                    style: Style::Plain,
                }))
            }
        }
    }
}

// ---------------------------------------------------------------- writing

/// Text another YAML reader would take for a number, truth value or null.
fn looks_typed(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    matches!(
        lower.as_str(),
        "" | "~"
            | "null"
            | "true"
            | "false"
            | "yes"
            | "no"
            | "on"
            | "off"
            | ".nan"
            | ".inf"
            | "-.inf"
    ) || text.parse::<f64>().is_ok()
        || (text.starts_with("0x") || text.starts_with("0o"))
}

/// Text that reads back unchanged when written without quotes.
fn plain_safe(text: &str) -> bool {
    let Some(first) = text.chars().next() else {
        return false;
    };
    if text.trim() != text
        || text.chars().any(|c| c.is_control())
        || text.contains(": ")
        || text.contains(" #")
        || text.ends_with(':')
    {
        return false;
    }
    if "[]{},#&*!|>'\"%@`".contains(first) {
        return false;
    }
    if matches!(first, '-' | '?' | ':') {
        let second = text.chars().nth(1);
        if second.is_none_or(|c| c == ' ') {
            return false;
        }
    }
    !matches!(text, "---" | "...")
}

fn scalar_text(s: &Scalar, indent: usize, out: &mut String) {
    let style = match s.style {
        Style::Plain if s.is_null() => {
            return;
        }
        Style::Plain if plain_safe(&s.text) => Style::Plain,
        Style::Plain | Style::Single if s.text.contains('\n') => Style::Double,
        Style::Plain => Style::Double,
        Style::Single if s.text.chars().any(char::is_control) => Style::Double,
        Style::Folded if !s.text.trim_end_matches('\n').contains('\n') => Style::Folded,
        Style::Folded => Style::Literal,
        other => other,
    };
    out.push(' ');
    match style {
        Style::Plain => out.push_str(&s.text),
        Style::Single => {
            out.push('\'');
            out.push_str(&s.text.replace('\'', "''"));
            out.push('\'');
        }
        Style::Double => {
            out.push('"');
            for c in s.text.chars() {
                match c {
                    '"' => out.push_str("\\\""),
                    '\\' => out.push_str("\\\\"),
                    '\n' => out.push_str("\\n"),
                    '\t' => out.push_str("\\t"),
                    '\r' => out.push_str("\\r"),
                    c if c.is_control() => out.push_str(&format!("\\u{:04x}", c as u32)),
                    c => out.push(c),
                }
            }
            out.push('"');
        }
        Style::Literal | Style::Folded => {
            let body = s.text.trim_end_matches('\n');
            let newlines = s.text.len() - body.len();
            out.push(if style == Style::Literal { '|' } else { '>' });
            // A leading space would be read as indentation: say how much.
            if body.starts_with(' ') {
                out.push('2');
            }
            match newlines {
                0 => out.push('-'),
                1 => {}
                _ => out.push('+'),
            }
            for row in body.split('\n') {
                out.push('\n');
                if !row.is_empty() {
                    out.push_str(&" ".repeat(indent + 2));
                    out.push_str(row);
                }
            }
            for _ in 1..newlines.max(1) {
                out.push('\n');
            }
        }
    }
}

fn key_text(key: &str, style: Style) -> String {
    let quoted = matches!(style, Style::Single | Style::Double);
    if !quoted && plain_safe(key) {
        key.to_owned()
    } else if style == Style::Single && !key.contains('\n') {
        format!("'{}'", key.replace('\'', "''"))
    } else {
        let mut out = String::new();
        scalar_text(
            &Scalar {
                text: key.to_owned(),
                style: Style::Double,
            },
            0,
            &mut out,
        );
        out.trim_start().to_owned()
    }
}

fn flow_text(node: &Node) -> String {
    match node {
        Node::Scalar(s) => {
            let mut out = String::new();
            let s = if s.style == Style::Plain && s.text.contains([',', '[', ']', '{', '}']) {
                Scalar {
                    text: s.text.clone(),
                    style: Style::Double,
                }
            } else if matches!(s.style, Style::Literal | Style::Folded) {
                Scalar {
                    text: s.text.clone(),
                    style: Style::Double,
                }
            } else {
                s.clone()
            };
            if s.is_null() {
                return "null".into();
            }
            scalar_text(&s, 0, &mut out);
            out.trim_start().to_owned()
        }
        Node::Seq(s) => format!(
            "[{}]",
            s.items
                .iter()
                .map(|i| flow_text(&i.value))
                .collect::<Vec<_>>()
                .join(", ")
        ),
        Node::Map(m) => format!(
            "{{{}}}",
            m.entries
                .iter()
                .map(|e| format!("{}: {}", key_text(&e.key, e.key_style), flow_text(&e.value)))
                .collect::<Vec<_>>()
                .join(", ")
        ),
    }
}

fn comments(lines: &[String], indent: usize, out: &mut String) {
    for c in lines {
        if !c.is_empty() {
            out.push_str(&" ".repeat(indent));
            out.push_str(c);
        }
        out.push('\n');
    }
}

/// After `key:` or `- `: the value, inline or as a block below.
fn value_text(value: &Node, comment: Option<&str>, indent: usize, out: &mut String) {
    let inline_comment = |out: &mut String| {
        if let Some(c) = comment {
            out.push(' ');
            out.push_str(c);
        }
    };
    match value {
        Node::Scalar(s) if matches!(s.style, Style::Literal | Style::Folded) => {
            // The comment goes on the marker line.
            let mut body = String::new();
            scalar_text(s, indent, &mut body);
            let (head, rest) = body.split_once('\n').unwrap_or((&body, ""));
            out.push_str(head);
            inline_comment(out);
            out.push('\n');
            out.push_str(rest);
            if !rest.is_empty() && !rest.ends_with('\n') {
                out.push('\n');
            }
        }
        Node::Scalar(s) => {
            scalar_text(s, indent, out);
            inline_comment(out);
            out.push('\n');
        }
        Node::Seq(s) if s.flow || s.items.is_empty() => {
            out.push(' ');
            out.push_str(&flow_text(value));
            inline_comment(out);
            out.push('\n');
        }
        Node::Map(m) if m.flow || m.entries.is_empty() => {
            out.push(' ');
            out.push_str(&flow_text(value));
            inline_comment(out);
            out.push('\n');
        }
        Node::Seq(s) => {
            inline_comment(out);
            out.push('\n');
            seq_text(s, indent + 2, out);
        }
        Node::Map(m) => {
            inline_comment(out);
            out.push('\n');
            map_text(m, indent + 2, out);
        }
    }
}

fn map_text(map: &Map, indent: usize, out: &mut String) {
    for e in &map.entries {
        comments(&e.comments, indent, out);
        out.push_str(&" ".repeat(indent));
        out.push_str(&key_text(&e.key, e.key_style));
        out.push(':');
        value_text(&e.value, e.comment.as_deref(), indent, out);
    }
}

fn seq_text(seq: &Seq, indent: usize, out: &mut String) {
    for item in &seq.items {
        comments(&item.comments, indent, out);
        out.push_str(&" ".repeat(indent));
        out.push('-');
        match &item.value {
            Node::Map(m) if !m.flow && !m.entries.is_empty() => {
                // `- key: value`, the rest of the map under the first key.
                let mut inner = String::new();
                map_text(m, indent + 2, &mut inner);
                let inner = inner
                    .strip_prefix(&" ".repeat(indent + 2))
                    .unwrap_or(&inner);
                if m.entries[0].comments.is_empty() {
                    out.push(' ');
                    out.push_str(inner);
                } else {
                    out.push('\n');
                    out.push_str(&" ".repeat(indent + 2));
                    out.push_str(inner);
                }
            }
            Node::Seq(s) if !s.flow && !s.items.is_empty() => {
                out.push('\n');
                seq_text(s, indent + 2, out);
            }
            value => value_text(value, item.comment.as_deref(), indent, out),
        }
    }
}

/// Write a document back as text.
pub fn write(doc: &Document) -> String {
    let mut out = String::new();
    if doc.marker {
        out.push_str("---\n");
    }
    map_text(&doc.root, 0, &mut out);
    comments(&doc.tail, 0, &mut out);
    out
}

/// Values in a document, for bounds checks on what is about to be written.
pub fn size(doc: &Document) -> usize {
    doc.root.entries.iter().map(|e| e.value.count() + 1).sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"# A reading list.
filters:
  and:
    - file.hasTag("book")
    - 'status != "done"'  # still to read
formulas:
  pages_left: pages - read
  label: "if(done, \"Read\", \"Open\")"
properties:
  note.status:
    displayName: Status
    width: 120
customThing: [1, two, "three"]
views:
  - type: table
    name: Reading
    order:
      - file.name
      - note.status

    sort:
      - property: note.pages
        direction: DESC
    rowHeight: tall
  - type: map
    name: Where
    center: {lat: 51.5, lng: -0.1}
notes: |
  Line one
    indented
  Line three
summary: >-
  folded
  text
# trailing
"#;

    #[test]
    fn a_base_file_round_trips_with_its_unknown_keys_and_comments() {
        let doc = parse(SAMPLE).unwrap();
        let root = &doc.root;
        let filters = root.get("filters").unwrap().as_map().unwrap();
        let and = filters.get("and").unwrap().as_seq().unwrap();
        assert_eq!(and.items[0].value.as_str(), Some("file.hasTag(\"book\")"));
        assert_eq!(and.items[1].value.as_str(), Some("status != \"done\""));
        let formulas = root.get("formulas").unwrap().as_map().unwrap();
        assert_eq!(
            formulas.get("label").unwrap().as_str(),
            Some("if(done, \"Read\", \"Open\")")
        );
        let views = root.get("views").unwrap().as_seq().unwrap();
        assert_eq!(views.items.len(), 2);
        let first = views.items[0].value.as_map().unwrap();
        assert_eq!(first.get("rowHeight").unwrap().as_str(), Some("tall"));
        let custom = root.get("customThing").unwrap().as_seq().unwrap();
        assert!(custom.flow && custom.items.len() == 3);
        assert_eq!(
            root.get("notes").unwrap().as_str(),
            Some("Line one\n  indented\nLine three\n")
        );
        assert_eq!(root.get("summary").unwrap().as_str(), Some("folded text"));
        // Written and read again: the same values, and the same text.
        let written = write(&doc);
        let again = parse(&written).unwrap();
        assert_eq!(again, doc, "{written}");
        assert_eq!(write(&again), written);
        for kept in [
            "# A reading list.",
            "# still to read",
            "rowHeight: tall",
            "center: {lat: 51.5, lng: -0.1}",
            "customThing: [1, two, \"three\"]",
            "width: 120",
            "# trailing",
        ] {
            assert!(written.contains(kept), "{kept} missing from\n{written}");
        }
        // Changing one value leaves the rest alone.
        let mut changed = doc.clone();
        let Node::Seq(views) = changed.root.get_mut("views").unwrap() else {
            panic!()
        };
        let Node::Map(first) = &mut views.items[0].value else {
            panic!()
        };
        first.set("name", Node::str("To read"));
        let text = write(&changed);
        assert!(text.contains("name: To read"));
        assert_eq!(text.replace("name: To read", "name: Reading"), written);
    }

    #[test]
    fn scalars_quote_only_when_needed_and_read_back_the_same() {
        for text in [
            "plain words",
            "status == \"done\"",
            "!done",
            "true",
            "10",
            "it's",
            "a: b",
            "x #y",
            "- dash",
            "line\nbreak",
            "tab\there",
            "",
            "  padded ",
            "[list]",
            "ünïcode ✓",
        ] {
            let mut doc = Document::default();
            doc.root.set("k", Node::str(text));
            let written = write(&doc);
            let back = parse(&written).unwrap();
            let value = back.root.get("k").unwrap();
            match value {
                Node::Scalar(s) => assert_eq!(s.text, text, "{written}"),
                _ => panic!("{written}"),
            }
            assert!(!value.is_null() || text.is_empty(), "{written}");
        }
        assert_eq!(Scalar::string("true").style, Style::Single);
        assert_eq!(Scalar::string("file.name").style, Style::Plain);
        assert_eq!(Scalar::plain("25").style, Style::Plain);
    }

    #[test]
    fn unsupported_yaml_is_refused_with_its_line() {
        for (text, line) in [
            ("a: &x 1\nb: *x\n", 1),
            ("a: !!str 1\n", 1),
            ("a:\n  - [1,\n  2]\n", 2),
            ("? complex\n: key\n", 1),
            ("a: 1\n---\nb: 2\n", 2),
            ("a: 1\na: 2\n", 2),
            ("- just\n- a list\n", 1),
            ("a:\n\tb: 1\n", 2),
            ("a: 1\n    b: 2\n", 2),
            ("a: \"never closed\n", 1),
        ] {
            let e = parse(text).unwrap_err();
            assert_eq!(e.line, line, "{text:?}: {e}");
        }
        // Bounds: depth and size.
        let mut deep = String::new();
        for i in 0..40 {
            deep.push_str(&format!("{}k{i}:\n", " ".repeat(i * 2)));
        }
        assert!(parse(&deep).unwrap_err().message.contains("deeply"));
        let big = "a: x\n".repeat(MAX_BYTES / 4);
        assert!(parse(&big).is_err());
        assert_eq!(parse("").unwrap(), Document::default());
        assert_eq!(
            parse("# only a comment\n").unwrap().tail,
            ["# only a comment"]
        );
    }

    #[test]
    fn compact_sequences_flow_maps_and_multiline_scalars_read() {
        let doc = parse(
            "---\nviews:\n- type: cards\n  name: \"Gallery\"\n  order: [file.name, note.cover]\nlong: one\n  two\nq: 'it''s'\nd: \"a\\tb \\u00e9\"\n",
        )
        .unwrap();
        assert!(doc.marker);
        let views = doc.root.get("views").unwrap().as_seq().unwrap();
        let first = views.items[0].value.as_map().unwrap();
        assert_eq!(first.get("name").unwrap().as_str(), Some("Gallery"));
        assert_eq!(first.get("order").unwrap().as_seq().unwrap().items.len(), 2);
        assert_eq!(doc.root.get("long").unwrap().as_str(), Some("one two"));
        assert_eq!(doc.root.get("q").unwrap().as_str(), Some("it's"));
        assert_eq!(doc.root.get("d").unwrap().as_str(), Some("a\tb é"));
        let again = parse(&write(&doc)).unwrap();
        assert!(Node::Map(again.root).same(&Node::Map(doc.root)));
    }
}
