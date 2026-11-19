//! Note Lab's search query language: parse a query into a small syntax
//! tree, then evaluate it over a snapshot's notes. Pure and UI-free, so the
//! desktop search dialog and the MCP server can share it.
//!
//! Syntax (see [`OPERATORS`] for the one-line help shown in the app):
//! - `apple pie` — every word must appear (AND); words match the title,
//!   the path or the text, anywhere inside a word;
//! - `"apple pie"` — an exact phrase; `\"` inside a phrase is a quote;
//! - `apple OR pear` — either; `OR` binds looser than AND, so
//!   `a b OR c` is `(a b) OR c`; parentheses group;
//! - `-word`, `-"phrase"`, `-(group)`, `-file:x` — exclude;
//! - `file:`, `path:`, `content:`, `tag:`, `line:`, `block:`, `section:`,
//!   `task:`, `task-todo:`, `task-done:` — each takes a word, a "phrase",
//!   a /regex/ or a (group);
//! - `[property]` and `[property:value]` — front-matter properties;
//! - `match-case:` and `ignore-case:` — case sensitivity of their operand
//!   (the default ignores case);
//! - `/regex/` — see [`regex`] for what the engine supports.
//!
//! Units: a line is one line of the file; a block is a paragraph, a
//! heading, a list item (with its continuation lines), a fenced code block
//! or the front matter; a section runs from one heading to the next heading
//! of any level (text before the first heading is a section too); a task
//! is a list item with a `[ ]` checkbox, done when the box holds any other
//! character. Case-insensitive matching lowercases both sides character by
//! character (no accent folding or Unicode normalization).
use crate::graph::Note;
use std::{
    cell::OnceCell,
    collections::HashMap,
    fmt,
    ops::Range,
    sync::{Arc, OnceLock},
};

#[path = "query_regex.rs"]
pub mod regex;
#[cfg(test)]
#[path = "query_tests.rs"]
mod tests;
// Graph slice: membership-only evaluation for the graph's filter and groups.
#[path = "query_matching.rs"]
mod membership;
pub use membership::{matching, Matched};

use regex::{Budget, Regex, Stop};

/// Longest query accepted, in bytes.
pub const MAX_QUERY_BYTES: usize = 4096;
const MAX_TERMS: usize = 200;
const MAX_DEPTH: usize = 32;

/// Operator help: (syntax, what it does). Original wording for Note Lab.
pub const OPERATORS: &[(&str, &str)] = &[
    (
        "word word",
        "notes containing every word (title, path or text)",
    ),
    ("\"exact phrase\"", "the words together, in this order"),
    ("a OR b", "either one; ( ) groups terms"),
    ("-word  -(group)", "leave out notes that match"),
    ("file:  path:", "only the file name, or the folder path"),
    ("content:", "only the note's text"),
    ("tag:#name", "tagged #name or #name/anything"),
    (
        "line:( )  block:( )",
        "all terms on one line, or in one paragraph",
    ),
    ("section:( )", "all terms under one heading"),
    ("task:  task-todo:  task-done:", "inside checklist items"),
    (
        "[status]  [status:done]",
        "a front-matter property, or its value",
    ),
    (
        "match-case:  ignore-case:",
        "case for the next term (ignored by default)",
    ),
    (
        "/regex/",
        "a pattern: . [a-z] \\d \\w \\s ^ $ * + ? {m,n} ( ) |",
    ),
];

/// A query that could not be read, and roughly where.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QueryError {
    pub message: String,
    /// Character column (from 1) the message refers to, if one.
    pub column: Option<usize>,
}
impl fmt::Display for QueryError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}
impl std::error::Error for QueryError {}
impl QueryError {
    fn at(message: impl Into<String>, column: usize) -> Self {
        Self {
            message: message.into(),
            column: Some(column + 1),
        }
    }
    fn plain(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            column: None,
        }
    }
}

/// Where a scope operator looks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scope {
    File,
    Path,
    Content,
    Tag,
    Line,
    Block,
    Section,
    Task,
    TaskTodo,
    TaskDone,
}
impl Scope {
    fn name(self) -> &'static str {
        match self {
            Scope::File => "file",
            Scope::Path => "path",
            Scope::Content => "content",
            Scope::Tag => "tag",
            Scope::Line => "line",
            Scope::Block => "block",
            Scope::Section => "section",
            Scope::Task => "task",
            Scope::TaskTodo => "task-todo",
            Scope::TaskDone => "task-done",
        }
    }
    fn is_unit(self) -> bool {
        matches!(
            self,
            Scope::Line
                | Scope::Block
                | Scope::Section
                | Scope::Task
                | Scope::TaskTodo
                | Scope::TaskDone
        )
    }
}

/// A word or phrase to find.
#[derive(Clone, Debug)]
pub struct Text {
    /// As typed (without quotes).
    pub text: String,
    /// What is searched for: lowercased unless `match_case`.
    pub needle: String,
    pub match_case: bool,
    pub phrase: bool,
}

/// A parsed query.
#[derive(Clone, Debug)]
pub enum Node {
    And(Vec<Node>),
    Or(Vec<Node>),
    Not(Box<Node>),
    Text(Text),
    Regex(Box<Regex>),
    /// `[name]` (any value) or `[name:value]`.
    Property {
        name: String,
        folded: String,
        value: Option<Box<Node>>,
    },
    Scope(Scope, Box<Node>),
}
impl Node {
    /// A compact, stable rendering of the tree (used by tests and for
    /// debugging): `(and a (or b c))`, `"a phrase"`, `=CaseSensitive`.
    pub fn show(&self) -> String {
        match self {
            Node::And(items) => format!(
                "(and {})",
                items.iter().map(Node::show).collect::<Vec<_>>().join(" ")
            ),
            Node::Or(items) => format!(
                "(or {})",
                items.iter().map(Node::show).collect::<Vec<_>>().join(" ")
            ),
            Node::Not(inner) => format!("(not {})", inner.show()),
            Node::Text(t) => {
                let case = if t.match_case { "=" } else { "" };
                if t.phrase {
                    format!("{case}\"{}\"", t.needle)
                } else {
                    format!("{case}{}", t.needle)
                }
            }
            Node::Regex(r) => {
                let case = if r.ignores_case() { "" } else { "=" };
                format!("{case}/{}/", r.source())
            }
            Node::Property { name, value, .. } => match value {
                None => format!("[{name}]"),
                Some(v) => format!("[{name}: {}]", v.show()),
            },
            Node::Scope(scope, inner) => format!("({} {})", scope.name(), inner.show()),
        }
    }
    /// Rough evaluation cost, so cheap terms run first inside an AND.
    fn cost(&self) -> u8 {
        match self {
            Node::Text(_) => 0,
            Node::Property { .. } => 1,
            Node::Not(inner) => inner.cost(),
            Node::Regex(_) => 3,
            Node::Scope(Scope::File | Scope::Path, _) => 0,
            Node::Scope(Scope::Content, inner) => inner.cost(),
            Node::Scope(Scope::Tag, _) => 2,
            Node::Scope(..) => 4,
            Node::And(items) | Node::Or(items) => items.iter().map(Node::cost).max().unwrap_or(0),
        }
    }
}

/// A parsed query, ready to run.
#[derive(Clone, Debug)]
pub struct Query {
    source: String,
    root: Option<Node>,
}
impl Query {
    pub fn parse(source: &str) -> Result<Self, QueryError> {
        if source.len() > MAX_QUERY_BYTES {
            return Err(QueryError::plain(format!(
                "Queries longer than {MAX_QUERY_BYTES} characters are not supported"
            )));
        }
        let mut p = QueryParser {
            chars: source.chars().collect(),
            at: 0,
            depth: 0,
            match_case: false,
            in_tag: false,
            in_property: false,
            terms: 0,
        };
        p.skip_space();
        let root = if p.at == p.chars.len() {
            None
        } else {
            Some(p.or_expr(None)?)
        };
        p.skip_space();
        if let Some(c) = p.peek() {
            // or_expr stops only at a closer it was not expecting.
            return Err(QueryError::at(
                format!("Unexpected {c} without a matching opening one"),
                p.at,
            ));
        }
        Ok(Self {
            source: source.to_owned(),
            root,
        })
    }
    pub fn source(&self) -> &str {
        &self.source
    }
    pub fn root(&self) -> Option<&Node> {
        self.root.as_ref()
    }
    /// True when nothing but whitespace was typed.
    pub fn is_empty(&self) -> bool {
        self.root.is_none()
    }
    /// True for plain words and phrases only (no operators, OR, negation
    /// or patterns).
    pub fn is_plain(&self) -> bool {
        fn plain(n: &Node) -> bool {
            match n {
                Node::Text(t) => !t.match_case,
                Node::And(items) => items.iter().all(plain),
                _ => false,
            }
        }
        self.root.as_ref().is_none_or(plain)
    }
}

struct QueryParser {
    chars: Vec<char>,
    at: usize,
    depth: usize,
    match_case: bool,
    in_tag: bool,
    in_property: bool,
    terms: usize,
}

/// Scope operators, longest first so `task-todo:` wins over `task:`.
const SCOPES: &[(&str, Option<Scope>)] = &[
    ("ignore-case", None),
    ("match-case", None),
    ("task-todo", Some(Scope::TaskTodo)),
    ("task-done", Some(Scope::TaskDone)),
    ("content", Some(Scope::Content)),
    ("section", Some(Scope::Section)),
    ("block", Some(Scope::Block)),
    ("file", Some(Scope::File)),
    ("line", Some(Scope::Line)),
    ("path", Some(Scope::Path)),
    ("task", Some(Scope::Task)),
    ("tag", Some(Scope::Tag)),
];

impl QueryParser {
    fn peek(&self) -> Option<char> {
        self.chars.get(self.at).copied()
    }
    fn peek_at(&self, offset: usize) -> Option<char> {
        self.chars.get(self.at + offset).copied()
    }
    fn skip_space(&mut self) {
        while self.peek().is_some_and(char::is_whitespace) {
            self.at += 1;
        }
    }
    fn starts_with(&self, s: &str) -> bool {
        let mut i = self.at;
        for c in s.chars() {
            if self.chars.get(i) != Some(&c) {
                return false;
            }
            i += 1;
        }
        true
    }
    /// `OR` as an operator: upper case, standing alone.
    fn at_or(&self) -> bool {
        self.starts_with("OR")
            && self
                .peek_at(2)
                .is_none_or(|c| c.is_whitespace() || c == '(' || c == '"' || self.closer(c))
    }
    fn closer(&self, c: char) -> bool {
        c == ')' || (c == ']' && self.in_property)
    }
    fn or_expr(&mut self, close: Option<char>) -> Result<Node, QueryError> {
        let mut branches = Vec::new();
        loop {
            branches.push(self.and_expr(close)?);
            self.skip_space();
            if self.at_or() {
                let or = self.at;
                self.at += 2;
                self.skip_space();
                if self.peek().is_none_or(|c| self.closer(c)) || self.at_or() {
                    return Err(QueryError::at("OR needs a term on each side", or));
                }
                continue;
            }
            break;
        }
        Ok(if branches.len() == 1 {
            branches.pop().unwrap_or(Node::And(Vec::new()))
        } else {
            Node::Or(
                branches
                    .into_iter()
                    .flat_map(|b| match b {
                        Node::Or(inner) => inner,
                        other => vec![other],
                    })
                    .collect(),
            )
        })
    }
    fn and_expr(&mut self, close: Option<char>) -> Result<Node, QueryError> {
        let mut items = Vec::new();
        loop {
            self.skip_space();
            let Some(c) = self.peek() else { break };
            if self.closer(c) || self.at_or() {
                break;
            }
            items.push(self.unary()?);
        }
        if let Some(c) = self.peek().filter(|c| self.closer(*c) && close != Some(*c)) {
            return Err(QueryError::at(
                format!("Unexpected {c} without a matching opening one"),
                self.at,
            ));
        }
        if items.is_empty() {
            return Err(match self.peek() {
                _ if self.at_or() => QueryError::at("OR needs a term on each side", self.at),
                Some(')') => QueryError::at("Empty ( ); put a term inside", self.at),
                _ => QueryError::at("Expected a term here", self.at),
            });
        }
        let mut flat = Vec::new();
        for item in items {
            match item {
                Node::And(inner) => flat.extend(inner),
                other => flat.push(other),
            }
        }
        if flat.len() == 1 {
            return Ok(flat.pop().unwrap_or(Node::And(Vec::new())));
        }
        flat.sort_by_key(Node::cost);
        Ok(Node::And(flat))
    }
    fn unary(&mut self) -> Result<Node, QueryError> {
        if self.peek() == Some('-') {
            let next = self.peek_at(1);
            if next.is_none_or(|c| c.is_whitespace() || self.closer(c)) {
                return Err(QueryError::at(
                    "Put the term to leave out right after -, as in -draft",
                    self.at,
                ));
            }
            self.at += 1;
            return Ok(Node::Not(Box::new(self.unary()?)));
        }
        self.primary()
    }
    fn count_term(&mut self) -> Result<(), QueryError> {
        self.terms += 1;
        if self.terms > MAX_TERMS {
            return Err(QueryError::plain(format!(
                "Queries with more than {MAX_TERMS} terms are not supported"
            )));
        }
        Ok(())
    }
    fn primary(&mut self) -> Result<Node, QueryError> {
        let start = self.at;
        match self.peek() {
            Some('(') => return self.group(),
            Some('"') => return self.phrase(),
            Some('/') => return self.pattern(),
            Some('[') if !self.in_property && self.peek_at(1) != Some('[') => {
                return self.property();
            }
            _ => {}
        }
        for (name, scope) in SCOPES {
            if self.starts_with(name) && self.peek_at(name.chars().count()) == Some(':') {
                self.at += name.chars().count() + 1;
                return self.operand(name, *scope, start);
            }
        }
        self.word()
    }
    fn group(&mut self) -> Result<Node, QueryError> {
        let open = self.at;
        self.at += 1;
        self.depth += 1;
        if self.depth > MAX_DEPTH {
            return Err(QueryError::at("Parentheses are nested too deeply", open));
        }
        // A property value's ] does not close a group inside it.
        let in_property = std::mem::replace(&mut self.in_property, false);
        let inner = self.or_expr(Some(')'));
        self.in_property = in_property;
        let inner = inner?;
        self.skip_space();
        if self.peek() != Some(')') {
            return Err(QueryError::at("Missing ) to close this (", open));
        }
        self.at += 1;
        self.depth -= 1;
        Ok(inner)
    }
    fn phrase(&mut self) -> Result<Node, QueryError> {
        let open = self.at;
        self.at += 1;
        let mut text = String::new();
        loop {
            match self.peek() {
                None => {
                    return Err(QueryError::at("Missing closing \" for this phrase", open));
                }
                Some('"') => {
                    self.at += 1;
                    break;
                }
                Some('\\') if matches!(self.peek_at(1), Some('"' | '\\')) => {
                    text.push(self.peek_at(1).unwrap_or('"'));
                    self.at += 2;
                }
                Some(c) => {
                    text.push(c);
                    self.at += 1;
                }
            }
        }
        self.text(text, true)
    }
    fn pattern(&mut self) -> Result<Node, QueryError> {
        let open = self.at;
        self.at += 1;
        let mut source = String::new();
        loop {
            match self.peek() {
                None => {
                    return Err(QueryError::at("Missing closing / for this pattern", open));
                }
                Some('/') => {
                    self.at += 1;
                    break;
                }
                Some('\\') if self.peek_at(1) == Some('/') => {
                    source.push('/');
                    self.at += 2;
                }
                Some('\\') if self.peek_at(1).is_some() => {
                    source.push('\\');
                    source.push(self.peek_at(1).unwrap_or('\\'));
                    self.at += 2;
                }
                Some(c) => {
                    source.push(c);
                    self.at += 1;
                }
            }
        }
        if source.is_empty() {
            return Err(QueryError::at("Empty pattern; write one between / /", open));
        }
        self.count_term()?;
        let regex = Regex::new(&source, !self.match_case)
            .map_err(|e| QueryError::at(format!("Pattern: {e}"), open))?;
        Ok(Node::Regex(Box::new(regex)))
    }
    fn property(&mut self) -> Result<Node, QueryError> {
        let open = self.at;
        self.at += 1;
        let mut name = String::new();
        while let Some(c) = self.peek() {
            if c == ':' || c == ']' {
                break;
            }
            name.push(c);
            self.at += 1;
        }
        let name = name.trim().to_owned();
        if name.is_empty() {
            return Err(QueryError::at(
                "Put a property name inside [ ], as in [status]",
                open,
            ));
        }
        self.count_term()?;
        let folded = fold(&name);
        match self.peek() {
            None => Err(QueryError::at("Missing ] to close this [property]", open)),
            Some(']') => {
                self.at += 1;
                Ok(Node::Property {
                    name,
                    folded,
                    value: None,
                })
            }
            _ => {
                self.at += 1;
                self.skip_space();
                if self.peek() == Some(']') {
                    return Err(QueryError::at(
                        format!("Put a value after {name}:, or use [{name}] for any value"),
                        self.at,
                    ));
                }
                let in_property = std::mem::replace(&mut self.in_property, true);
                let value = self.or_expr(Some(']'));
                self.in_property = in_property;
                let value = value?;
                self.skip_space();
                if self.peek() != Some(']') {
                    return Err(QueryError::at("Missing ] to close this [property]", open));
                }
                self.at += 1;
                Ok(Node::Property {
                    name,
                    folded,
                    value: Some(Box::new(value)),
                })
            }
        }
    }
    fn operand(
        &mut self,
        name: &str,
        scope: Option<Scope>,
        start: usize,
    ) -> Result<Node, QueryError> {
        match self.peek() {
            None => {
                return Err(QueryError::at(
                    format!("{name}: needs a word, \"phrase\" or (group) right after it"),
                    start,
                ))
            }
            Some(c) if c.is_whitespace() || self.closer(c) => {
                return Err(QueryError::at(
                    format!("{name}: needs a word, \"phrase\" or (group) right after it"),
                    start,
                ))
            }
            Some('-') => {
                return Err(QueryError::at(
                    format!("Put - before the operator to leave notes out, as in -{name}:word"),
                    start,
                ))
            }
            _ => {}
        }
        let saved = (self.match_case, self.in_tag);
        match (name, scope) {
            ("match-case", _) => self.match_case = true,
            ("ignore-case", _) => self.match_case = false,
            (_, Some(Scope::Tag)) => self.in_tag = true,
            (_, Some(s)) if s.is_unit() || s == Scope::Content => self.in_tag = false,
            _ => {}
        }
        let inner = self.primary();
        (self.match_case, self.in_tag) = saved;
        let inner = inner?;
        Ok(match scope {
            Some(scope) => Node::Scope(scope, Box::new(inner)),
            None => inner,
        })
    }
    fn word(&mut self) -> Result<Node, QueryError> {
        let mut text = String::new();
        while let Some(c) = self.peek() {
            if c.is_whitespace() || c == '(' || c == ')' || (c == ']' && self.in_property) {
                break;
            }
            text.push(c);
            self.at += 1;
        }
        if text.is_empty() {
            return Err(QueryError::at("Expected a term here", self.at));
        }
        self.text(text, false)
    }
    fn text(&mut self, text: String, phrase: bool) -> Result<Node, QueryError> {
        self.count_term()?;
        let mut needle = if self.match_case {
            text.clone()
        } else {
            fold(&text)
        };
        if self.in_tag {
            needle = needle.trim_start_matches('#').to_owned();
        }
        Ok(Node::Text(Text {
            text,
            needle,
            match_case: self.match_case,
            phrase,
        }))
    }
}

// ------------------------------------------------------------- text helpers

/// Lowercase `text` one character at a time, as search compares it.
pub fn fold(text: &str) -> String {
    if text.is_ascii() {
        return text.to_ascii_lowercase();
    }
    text.chars().flat_map(char::to_lowercase).collect()
}

/// `text` lowercased, or `None` when that changes nothing, plus where the
/// byte offsets of the two drift apart: after each character whose
/// lowercase has a different length, the (original, folded) offsets.
fn fold_text(text: &str) -> (Option<String>, Vec<(usize, usize)>) {
    if text.is_ascii() {
        if !text.bytes().any(|b| b.is_ascii_uppercase()) {
            return (None, Vec::new());
        }
        return (Some(text.to_ascii_lowercase()), Vec::new());
    }
    let mut out = String::with_capacity(text.len());
    let mut map = Vec::new();
    let mut changed = false;
    for (i, c) in text.char_indices() {
        if c.is_ascii() {
            changed |= c.is_ascii_uppercase();
            out.push(c.to_ascii_lowercase());
            continue;
        }
        let before = out.len();
        for l in c.to_lowercase() {
            out.push(l);
        }
        let len = c.len_utf8();
        if out.len() - before != len {
            changed = true;
            map.push((i + len, out.len()));
        } else if out.as_bytes()[before..] != text.as_bytes()[i..i + len] {
            changed = true;
        }
    }
    (changed.then_some(out), map)
}

/// Rough commonness of a character in notes: higher is more common.
fn commonness(c: char) -> u8 {
    const COMMON: &[u8] = b"zqjxkvbpygfwmucldrhsnioate ";
    if !c.is_ascii() {
        return 0;
    }
    COMMON
        .iter()
        .position(|b| *b == c as u8)
        .map_or(1, |i| i as u8 + 2)
}

/// The first `needle` in `hay` at or after byte `from` (a char boundary).
/// Scans for the needle's rarest character with the standard library's
/// memchr-backed `find(char)`, then compares the whole needle.
pub fn find(hay: &str, needle: &str, from: usize) -> Option<usize> {
    if needle.is_empty() {
        return (from <= hay.len()).then_some(from);
    }
    if from > hay.len() || hay.len() - from < needle.len() {
        return None;
    }
    let (offset, rare) = needle.char_indices().min_by_key(|(_, c)| commonness(*c))?;
    let (hb, nb) = (hay.as_bytes(), needle.as_bytes());
    let mut at = from + offset;
    loop {
        while at < hay.len() && !hay.is_char_boundary(at) {
            at += 1;
        }
        if at >= hay.len() {
            return None;
        }
        let p = at + hay[at..].find(rare)?;
        let s = p - offset;
        if s + nb.len() <= hb.len() && &hb[s..s + nb.len()] == nb {
            return Some(s);
        }
        at = p + rare.len_utf8();
    }
}

// ------------------------------------------------------------- the corpus

#[derive(Clone, Debug)]
struct TagAt {
    name: String,
    folded: String,
    /// Inline tags only; front-matter tags have no range.
    range: Option<Range<usize>>,
}

#[derive(Clone, Debug)]
struct Property {
    folded_key: String,
    values: Vec<String>,
    folded_values: Vec<String>,
    key_range: Range<usize>,
}

/// One note's search data, reused while its text and path stay the same.
#[derive(Debug)]
pub struct Doc {
    id: String,
    revision: String,
    path: String,
    folded: Option<String>,
    map: Vec<(usize, usize)>,
    folded_title: String,
    folded_path: String,
    tags: OnceLock<Vec<TagAt>>,
    properties: OnceLock<Vec<Property>>,
}
impl Doc {
    pub fn new(note: &Note) -> Self {
        let (folded, map) = fold_text(&note.text);
        Self {
            id: note.id.clone(),
            revision: note.revision.clone(),
            path: note.path.clone(),
            folded,
            map,
            folded_title: fold(&note.title),
            folded_path: fold(&note.path),
            tags: OnceLock::new(),
            properties: OnceLock::new(),
        }
    }
    fn current(&self, note: &Note) -> bool {
        self.id == note.id && self.revision == note.revision && self.path == note.path
    }
    /// The text searched for a case mode: the folded copy, or the original.
    fn hay<'a>(&'a self, text: &'a str, match_case: bool) -> &'a str {
        if match_case {
            text
        } else {
            self.folded.as_deref().unwrap_or(text)
        }
    }
    fn to_folded(&self, match_case: bool, at: usize) -> usize {
        if match_case || self.map.is_empty() {
            return at;
        }
        match self.map.partition_point(|(o, _)| *o <= at) {
            0 => at,
            i => {
                let (o, f) = self.map[i - 1];
                f + (at - o)
            }
        }
    }
    fn to_original(&self, text: &str, match_case: bool, at: usize) -> usize {
        if match_case || self.map.is_empty() {
            return at;
        }
        let mut o = match self.map.partition_point(|(_, f)| *f <= at) {
            0 => at,
            i => {
                let (o, f) = self.map[i - 1];
                o + (at - f)
            }
        };
        o = o.min(text.len());
        while !text.is_char_boundary(o) {
            o -= 1;
        }
        o
    }
    fn tags(&self, text: &str) -> &[TagAt] {
        self.tags.get_or_init(|| {
            let front = crate::tags::front_matter_tags(text)
                .into_iter()
                .map(|t| (t, None));
            let inline = crate::tags::inline_tags(text)
                .into_iter()
                .map(|(t, r)| (t, Some(r)));
            front
                .chain(inline)
                .map(|(name, range)| TagAt {
                    folded: fold(&name),
                    name,
                    range,
                })
                .collect()
        })
    }
    fn properties(&self, text: &str) -> &[Property] {
        self.properties.get_or_init(|| properties(text))
    }
}

/// Front-matter `key: value` properties. Lists, inline (`[a, b]`) or as
/// `- item` lines, give one value per item; quotes and ` # comments` are
/// removed. Values are strings; there is no number or date comparison.
fn properties(text: &str) -> Vec<Property> {
    fn unquote(s: &str) -> &str {
        let s = s.trim();
        for q in ['"', '\''] {
            if let Some(rest) = s.strip_prefix(q) {
                return rest.find(q).map_or(rest, |end| &rest[..end]);
            }
        }
        s.find(" #").map_or(s, |i| s[..i].trim_end())
    }
    let Some((yaml, _)) = crate::tags::front_matter(text) else {
        return Vec::new();
    };
    // The YAML starts after the opening "---" line.
    let base = text.find('\n').map_or(0, |i| i + 1);
    let mut out: Vec<Property> = Vec::new();
    let mut offset = base;
    for line in yaml.split_inclusive('\n') {
        let start = offset;
        offset += line.len();
        let line = line.trim_end_matches(['\n', '\r']);
        if line.trim().is_empty() || line.trim_start().starts_with('#') {
            continue;
        }
        let top = !line.starts_with([' ', '\t', '-']);
        match (top, line.split_once(':')) {
            (true, Some((key, value))) => {
                let lead = key.len() - key.trim_start().len();
                let key_text = key.trim();
                let value = value.trim();
                let values: Vec<String> =
                    match value.strip_prefix('[').and_then(|v| v.strip_suffix(']')) {
                        Some(list) => list
                            .split(',')
                            .map(unquote)
                            .filter(|v| !v.is_empty())
                            .map(str::to_owned)
                            .collect(),
                        None if unquote(value).is_empty() => Vec::new(),
                        None => vec![unquote(value).to_owned()],
                    };
                out.push(Property {
                    folded_key: fold(key_text),
                    folded_values: values.iter().map(|v| fold(v)).collect(),
                    values,
                    key_range: start + lead..start + lead + key_text.len(),
                });
            }
            _ => {
                if let Some(p) = out.last_mut() {
                    let item = unquote(line.trim().trim_start_matches('-'));
                    if !item.is_empty() {
                        p.folded_values.push(fold(item));
                        p.values.push(item.to_owned());
                    }
                }
            }
        }
    }
    out
}

/// Search data for a notebook, kept between searches. Call [`Corpus::sync`]
/// with the notes before searching; only notes whose text or path changed
/// are lowercased again.
#[derive(Default)]
pub struct Corpus {
    docs: Vec<Arc<Doc>>,
    /// Every note's lowercased title and path, one line each, so the notes
    /// a query names are found with one scan.
    names: String,
    /// Per note: where its title, then its path, start in `names`, and where
    /// the path ends.
    spans: Vec<(usize, usize, usize)>,
}
impl Corpus {
    pub fn new(notes: &[Note]) -> Self {
        let mut corpus = Self::default();
        corpus.sync(notes);
        corpus
    }
    /// Bring the cache in line with `notes` (in the same order).
    pub fn sync(&mut self, notes: &[Note]) {
        if self.aligned(notes) {
            return;
        }
        let old: HashMap<&str, &Arc<Doc>> = self.docs.iter().map(|d| (d.id.as_str(), d)).collect();
        let docs: Vec<Arc<Doc>> = notes
            .iter()
            .map(|n| match old.get(n.id.as_str()) {
                Some(d) if d.current(n) => Arc::clone(d),
                _ => Arc::new(Doc::new(n)),
            })
            .collect();
        let mut names = String::new();
        let mut spans = Vec::with_capacity(docs.len());
        for d in &docs {
            let title = names.len();
            names.push_str(&d.folded_title);
            names.push('\n');
            let path = names.len();
            names.push_str(&d.folded_path);
            spans.push((title, path, names.len()));
            names.push('\n');
        }
        (self.docs, self.names, self.spans) = (docs, names, spans);
    }
    fn aligned(&self, notes: &[Note]) -> bool {
        self.docs.len() == notes.len() && self.docs.iter().zip(notes).all(|(d, n)| d.current(n))
    }
    pub fn len(&self) -> usize {
        self.docs.len()
    }
    pub fn is_empty(&self) -> bool {
        self.docs.is_empty()
    }
    /// For each note: 0 when its title holds every term, 1 when its path
    /// does, else 2.
    fn name_tiers(&self, terms: &[&Text], notes: &[Note]) -> Vec<u8> {
        let n = self.docs.len();
        if terms.is_empty() {
            return vec![2; n];
        }
        if terms.len() > 64
            || terms
                .iter()
                .any(|t| t.match_case || t.needle.contains('\n'))
        {
            return notes
                .iter()
                .zip(&self.docs)
                .map(|(note, d)| {
                    if contains_all(terms, &note.title, &d.folded_title) {
                        0
                    } else if contains_all(terms, &note.path, &d.folded_path) {
                        1
                    } else {
                        2
                    }
                })
                .collect();
        }
        let mut title = vec![0u64; n];
        let mut path = vec![0u64; n];
        for (k, t) in terms.iter().enumerate() {
            let mut at = 0;
            while let Some(p) = find(&self.names, &t.needle, at) {
                let i = self.spans.partition_point(|s| s.0 <= p) - 1;
                let (_, path_start, end) = self.spans[i];
                let e = p + t.needle.len();
                if e < path_start {
                    title[i] |= 1 << k;
                } else if p >= path_start && e <= end {
                    path[i] |= 1 << k;
                }
                at = e;
            }
        }
        let all = if terms.len() == 64 {
            u64::MAX
        } else {
            (1u64 << terms.len()) - 1
        };
        title
            .iter()
            .zip(&path)
            .map(|(t, p)| {
                if *t == all {
                    0
                } else if *p == all {
                    1
                } else {
                    2
                }
            })
            .collect()
    }
}

// ------------------------------------------------------------- results

/// How much work one search may do.
#[derive(Clone, Debug)]
pub struct Limits {
    /// Stop after this many matching notes (and report that there are more).
    pub max_notes: usize,
    /// Matching lines kept per note.
    pub snippets: usize,
    /// Only the best this-many notes get snippets (the rest are counted).
    pub snippet_notes: usize,
    /// Characters kept per snippet line.
    pub snippet_chars: usize,
    /// Matches counted per note.
    pub max_matches: usize,
    /// Pattern-matching work for the whole search.
    pub budget: Budget,
    /// Notebooks with at least this many notes are searched on several
    /// threads (the results are the same either way).
    pub parallel_from: usize,
}
impl Default for Limits {
    fn default() -> Self {
        Self {
            max_notes: 500,
            snippets: 3,
            snippet_notes: 100,
            snippet_chars: 160,
            max_matches: 999,
            budget: Budget::default(),
            parallel_from: 2048,
        }
    }
}

/// One matching line, ready to show.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Snippet {
    /// Line number in the file, from 1.
    pub line: usize,
    /// The line's text, trimmed and shortened (with `…`) to fit.
    pub text: String,
    /// Byte ranges in `text` to highlight.
    pub ranges: Vec<Range<usize>>,
}

/// One matching note.
#[derive(Clone, Debug)]
pub struct Hit<'a> {
    pub note: &'a Note,
    /// Highlighted matches in the note's text (at most `max_matches`).
    pub count: usize,
    /// True when counting stopped at `max_matches`.
    pub count_capped: bool,
    /// The query's plain words all appear in the title (or path).
    pub name_match: bool,
    pub snippets: Vec<Snippet>,
}

/// Matching notes, best first.
#[derive(Clone, Debug, Default)]
pub struct Outcome<'a> {
    pub hits: Vec<Hit<'a>>,
    /// More notes match than `max_notes`.
    pub more: bool,
    /// The pattern-matching budget ran out before every note was read.
    pub stopped_early: bool,
}

const TOO_COMPLEX: &str =
    "This pattern needs too much backtracking; simplify it (for example, avoid nested repeats like (a+)+)";

/// Run `query` over `notes`. `corpus` should have been synced with the same
/// notes; a stale one is replaced by a temporary one for this call.
pub fn search<'a>(
    query: &Query,
    notes: &'a [Note],
    corpus: &Corpus,
    limits: &Limits,
) -> Result<Outcome<'a>, QueryError> {
    let Some(root) = query.root() else {
        return Ok(Outcome::default());
    };
    let temporary;
    let corpus = if corpus.aligned(notes) {
        corpus
    } else {
        temporary = Corpus::new(notes);
        &temporary
    };
    // Notes named by the plain words come first, so a cap never hides them.
    let names = name_terms(root);
    let tiers = corpus.name_tiers(&names, notes);
    let order: Vec<usize> = (0..notes.len())
        .filter(|&i| tiers[i] < 2)
        .chain((0..notes.len()).filter(|&i| tiers[i] == 2))
        .collect();
    let threads = if notes.len() >= limits.parallel_from {
        std::thread::available_parallelism().map_or(1, |n| n.get().min(8))
    } else {
        1
    };
    let mut outcome = Outcome::default();
    // Find the matching notes. Each part stops one past the cap, so the
    // parts' results, joined in order, start exactly as a single scan's.
    let (parts, budget) = in_parts(&order, threads, &limits.budget, |part, budget| {
        let mut found = Vec::new();
        for &i in part {
            match Cx::new(&notes[i], &corpus.docs[i]).eval(root, Field::Any, None, budget, None) {
                Ok(true) => {
                    found.push(i);
                    if found.len() > limits.max_notes {
                        break;
                    }
                }
                Ok(false) => {}
                Err(stop) => return (found, Some(stop)),
            }
        }
        (found, None)
    });
    let mut found = Vec::new();
    for (part, stop) in parts {
        match stop {
            Some(Stop::TooComplex) => return Err(QueryError::plain(TOO_COMPLEX)),
            Some(Stop::Exhausted) => outcome.stopped_early = true,
            None => {}
        }
        found.extend(part);
        if found.len() > limits.max_notes {
            found.truncate(limits.max_notes);
            outcome.more = true;
            break;
        }
    }
    // Collect every match of the notes found, to count and rank them.
    let threads = if found.len() >= 64 { threads } else { 1 };
    let (parts, _) = in_parts(&found, threads, &budget, |part, budget| {
        let mut out = Vec::with_capacity(part.len());
        let mut stop = None;
        for &i in part {
            let mut ranges = Vec::new();
            let cx = Cx::new(&notes[i], &corpus.docs[i]);
            if let Err(s) = cx.eval(root, Field::Any, None, budget, Some(&mut ranges)) {
                stop = Some(s);
            }
            ranges.sort_unstable_by_key(|r| (r.start, r.end));
            let mut merged: Vec<Range<usize>> = Vec::with_capacity(ranges.len());
            for r in ranges.into_iter().filter(|r| r.start < r.end) {
                match merged.last_mut() {
                    // Overlaps merge; touching matches stay separate (and counted).
                    Some(last) if r.start < last.end => last.end = last.end.max(r.end),
                    _ => merged.push(r),
                }
            }
            let capped = merged.len() > limits.max_matches;
            merged.truncate(limits.max_matches);
            out.push((tiers[i], i, merged, capped));
            if stop == Some(Stop::TooComplex) {
                break;
            }
        }
        (out, stop)
    });
    let mut ranked = Vec::with_capacity(found.len());
    for (part, stop) in parts {
        match stop {
            Some(Stop::TooComplex) => return Err(QueryError::plain(TOO_COMPLEX)),
            Some(Stop::Exhausted) => outcome.stopped_early = true,
            None => {}
        }
        ranked.extend(part);
    }
    // Title matches, then path matches, then the most matches; ties by path.
    ranked.sort_by(|(ta, a, ra, _), (tb, b, rb, _)| {
        ta.cmp(tb)
            .then(rb.len().cmp(&ra.len()))
            .then(notes[*a].path.cmp(&notes[*b].path))
    });
    outcome.hits = ranked
        .into_iter()
        .enumerate()
        .map(|(rank, (tier, i, ranges, count_capped))| Hit {
            note: &notes[i],
            count: ranges.len(),
            count_capped,
            name_match: tier < 2,
            snippets: if rank < limits.snippet_notes {
                snippets(
                    &notes[i].text,
                    &ranges,
                    limits.snippets,
                    limits.snippet_chars,
                )
            } else {
                Vec::new()
            },
        })
        .collect();
    Ok(outcome)
}

/// Run `work` over consecutive parts of `items`, on scoped threads when
/// `threads > 1`, each with an equal share of the budget. Returns the
/// results in order and the budget left over.
fn in_parts<T: Send>(
    items: &[usize],
    threads: usize,
    budget: &Budget,
    work: impl Fn(&[usize], &mut Budget) -> T + Sync,
) -> (Vec<T>, Budget) {
    if threads <= 1 || items.len() < 2 {
        let mut b = budget.clone();
        let result = work(items, &mut b);
        return (vec![result], b);
    }
    let size = items.len().div_ceil(threads);
    let share = Budget {
        remaining: budget.remaining / threads as u64,
        per_attempt: budget.per_attempt,
    };
    let results: Vec<(T, Budget)> = std::thread::scope(|scope| {
        let handles: Vec<_> = items
            .chunks(size)
            .map(|part| {
                let mut b = share.clone();
                let work = &work;
                scope.spawn(move || {
                    let result = work(part, &mut b);
                    (result, b)
                })
            })
            .collect();
        handles
            .into_iter()
            .map(|h| h.join().unwrap_or_else(|e| std::panic::resume_unwind(e)))
            .collect()
    });
    let left = results.iter().map(|(_, b)| b.remaining).sum();
    (
        results.into_iter().map(|(r, _)| r).collect(),
        Budget {
            remaining: left,
            per_attempt: budget.per_attempt,
        },
    )
}

/// Positive plain words and phrases at the top of the query.
fn name_terms(root: &Node) -> Vec<&Text> {
    match root {
        Node::Text(t) if !t.needle.is_empty() => vec![t],
        Node::And(items) => items
            .iter()
            .filter_map(|n| match n {
                Node::Text(t) if !t.needle.is_empty() => Some(t),
                _ => None,
            })
            .collect(),
        _ => Vec::new(),
    }
}
fn contains_all(terms: &[&Text], original: &str, folded: &str) -> bool {
    !terms.is_empty()
        && terms.iter().all(|t| {
            let hay = if t.match_case { original } else { folded };
            find(hay, &t.needle, 0).is_some()
        })
}
// ------------------------------------------------------------- evaluation

#[derive(Clone, Copy)]
enum Field<'a> {
    /// Title, path or text (only the text inside a unit).
    Any,
    Content,
    File,
    Path,
    Tag,
    Value(&'a Property),
}

/// Lines, blocks, sections and tasks of one note, as byte ranges.
struct Structure {
    blocks: Vec<Range<usize>>,
    sections: Vec<Range<usize>>,
    /// Task text (after the checkbox) and whether it is done.
    tasks: Vec<(Range<usize>, bool)>,
}

struct Cx<'a> {
    note: &'a Note,
    doc: &'a Doc,
    lines: OnceCell<Vec<Range<usize>>>,
    structure: OnceCell<Structure>,
}

type Hits<'h> = Option<&'h mut Vec<Range<usize>>>;

impl<'a> Cx<'a> {
    fn new(note: &'a Note, doc: &'a Doc) -> Self {
        Self {
            note,
            doc,
            lines: OnceCell::new(),
            structure: OnceCell::new(),
        }
    }
    fn text(&self) -> &'a str {
        &self.note.text
    }
    fn lines(&self) -> &[Range<usize>] {
        self.lines.get_or_init(|| line_ranges(self.text()))
    }
    fn structure(&self) -> &Structure {
        self.structure
            .get_or_init(|| structure(self.text(), self.lines()))
    }
    fn file_name(&self) -> &'a str {
        let path = self.note.path.as_str();
        path.rsplit_once('/').map_or(path, |(_, f)| f)
    }
    fn folded_file_name(&self) -> &'a str {
        let path = self.doc.folded_path.as_str();
        path.rsplit_once('/').map_or(path, |(_, f)| f)
    }

    fn eval(
        &self,
        node: &Node,
        field: Field<'a>,
        region: Option<Range<usize>>,
        budget: &mut Budget,
        mut hits: Hits<'_>,
    ) -> Result<bool, Stop> {
        Ok(match node {
            Node::And(items) => {
                let mark = hits.as_ref().map_or(0, |h| h.len());
                for item in items {
                    if !self.eval(item, field, region.clone(), budget, hits.as_deref_mut())? {
                        if let Some(h) = hits {
                            h.truncate(mark);
                        }
                        return Ok(false);
                    }
                }
                true
            }
            Node::Or(items) => {
                let mut any = false;
                for item in items {
                    if self.eval(item, field, region.clone(), budget, hits.as_deref_mut())? {
                        any = true;
                        if hits.is_none() {
                            break;
                        }
                    }
                }
                any
            }
            Node::Not(inner) => !self.eval(inner, field, region, budget, None)?,
            Node::Text(t) => self.text_term(t, field, region, hits),
            Node::Regex(r) => self.pattern(r, field, region, budget, hits)?,
            Node::Property { folded, value, .. } => {
                self.property(folded, value.as_deref(), budget, hits)?
            }
            Node::Scope(scope, inner) => match scope {
                Scope::File => self.eval(inner, Field::File, region, budget, hits)?,
                Scope::Path => self.eval(inner, Field::Path, region, budget, hits)?,
                Scope::Content => self.eval(inner, Field::Content, region, budget, hits)?,
                Scope::Tag => self.eval(inner, Field::Tag, region, budget, hits)?,
                unit => self.units(*unit, inner, region, budget, hits)?,
            },
        })
    }

    /// Every occurrence of `needle` in the text (or inside `region`), as
    /// original byte ranges; stops after the first unless collecting.
    fn occurrences(
        &self,
        needle: &str,
        match_case: bool,
        region: Option<Range<usize>>,
        mut hits: Hits<'_>,
    ) -> bool {
        let text = self.text();
        let hay = self.doc.hay(text, match_case);
        let (start, end) = match region {
            Some(r) => (
                self.doc.to_folded(match_case, r.start),
                self.doc.to_folded(match_case, r.end),
            ),
            None => (0, hay.len()),
        };
        let slice = &hay[..end];
        let mut at = start;
        let mut found = false;
        let mut kept = 0;
        while let Some(p) = find(slice, needle, at) {
            found = true;
            let Some(h) = hits.as_deref_mut() else {
                return true;
            };
            let a = self.doc.to_original(text, match_case, p);
            let b = self.doc.to_original(text, match_case, p + needle.len());
            h.push(a..b.max(a));
            kept += 1;
            if kept >= 1000 {
                break;
            }
            at = p + needle.len().max(1);
            while at < slice.len() && !slice.is_char_boundary(at) {
                at += 1;
            }
        }
        found
    }

    fn text_term(
        &self,
        t: &Text,
        field: Field<'a>,
        region: Option<Range<usize>>,
        hits: Hits<'_>,
    ) -> bool {
        let contains = |original: &str, folded: &str| {
            find(if t.match_case { original } else { folded }, &t.needle, 0).is_some()
        };
        match field {
            Field::File => contains(self.file_name(), self.folded_file_name()),
            Field::Path => contains(&self.note.path, &self.doc.folded_path),
            Field::Value(p) => {
                let values = if t.match_case {
                    &p.values
                } else {
                    &p.folded_values
                };
                values.iter().any(|v| find(v, &t.needle, 0).is_some())
            }
            Field::Tag => self.tag_term(
                region,
                hits,
                |tag| {
                    let name = if t.match_case { &tag.name } else { &tag.folded };
                    t.needle.is_empty()
                        || name == &t.needle
                        || name
                            .strip_prefix(t.needle.as_str())
                            .is_some_and(|rest| rest.starts_with('/'))
                },
                Some(t),
            ),
            Field::Any | Field::Content => {
                if t.needle.is_empty() {
                    return true;
                }
                let named = matches!(field, Field::Any)
                    && region.is_none()
                    && (contains(&self.note.title, &self.doc.folded_title)
                        || contains(&self.note.path, &self.doc.folded_path));
                if named && hits.is_none() {
                    return true;
                }
                self.occurrences(&t.needle, t.match_case, region, hits) || named
            }
        }
    }

    fn tag_term(
        &self,
        region: Option<Range<usize>>,
        mut hits: Hits<'_>,
        test: impl Fn(&TagAt) -> bool,
        quick: Option<&Text>,
    ) -> bool {
        // A tag's name is in the text, so absent text rules it out cheaply.
        if let Some(t) = quick {
            let hay = self.doc.hay(self.text(), t.match_case);
            if !t.needle.is_empty() && find(hay, &t.needle, 0).is_none() {
                return false;
            }
        }
        let mut found = false;
        for tag in self.doc.tags(self.text()) {
            if let Some(r) = &region {
                match &tag.range {
                    Some(at) if at.start >= r.start && at.end <= r.end => {}
                    _ => continue,
                }
            }
            if test(tag) {
                found = true;
                match (hits.as_deref_mut(), &tag.range) {
                    (Some(h), Some(range)) => h.push(range.clone()),
                    (None, _) => return true,
                    _ => {}
                }
            }
        }
        found
    }

    fn pattern(
        &self,
        r: &Regex,
        field: Field<'a>,
        region: Option<Range<usize>>,
        budget: &mut Budget,
        mut hits: Hits<'_>,
    ) -> Result<bool, Stop> {
        let fold = r.ignores_case();
        let pick = |original: &'a str, folded: &'a str| if fold { folded } else { original };
        let test = |s: &str, budget: &mut Budget| -> Result<bool, Stop> {
            if r.required().is_some_and(|q| find(s, q, 0).is_none()) {
                return Ok(false);
            }
            r.is_match(s, budget)
        };
        match field {
            Field::File => return test(pick(self.file_name(), self.folded_file_name()), budget),
            Field::Path => return test(pick(&self.note.path, &self.doc.folded_path), budget),
            Field::Value(p) => {
                for v in if fold { &p.folded_values } else { &p.values } {
                    if test(v, budget)? {
                        return Ok(true);
                    }
                }
                return Ok(false);
            }
            Field::Tag => {
                let mut found = false;
                for tag in self.doc.tags(self.text()) {
                    if let (Some(rg), Some(at)) = (&region, &tag.range) {
                        if at.start < rg.start || at.end > rg.end {
                            continue;
                        }
                    } else if region.is_some() {
                        continue;
                    }
                    if test(if fold { &tag.folded } else { &tag.name }, budget)? {
                        found = true;
                        match (hits.as_deref_mut(), &tag.range) {
                            (Some(h), Some(range)) => h.push(range.clone()),
                            (None, _) => return Ok(true),
                            _ => {}
                        }
                    }
                }
                return Ok(found);
            }
            Field::Any | Field::Content => {}
        }
        let named = matches!(field, Field::Any)
            && region.is_none()
            && (test(pick(&self.note.title, &self.doc.folded_title), budget)?
                || test(pick(&self.note.path, &self.doc.folded_path), budget)?);
        if named && hits.is_none() {
            return Ok(true);
        }
        let text = self.text();
        let hay = self.doc.hay(text, !fold);
        let (start, end) = match &region {
            Some(rg) => (
                self.doc.to_folded(!fold, rg.start),
                self.doc.to_folded(!fold, rg.end),
            ),
            None => (0, hay.len()),
        };
        let slice = &hay[start..end];
        if r.required().is_some_and(|q| find(slice, q, 0).is_none()) {
            return Ok(named);
        }
        let mut found = false;
        let mut kept = 0;
        let mut line_start = start;
        for line in slice.split('\n') {
            let base = line_start;
            line_start += line.len() + 1;
            let line = line.strip_suffix('\r').unwrap_or(line);
            if r.required().is_some_and(|q| find(line, q, 0).is_none()) {
                continue;
            }
            let mut from = 0;
            while let Some(m) = r.find_at(line, from, budget)? {
                found = true;
                let Some(h) = hits.as_deref_mut() else {
                    return Ok(true);
                };
                if m.end > m.start {
                    let a = self.doc.to_original(text, !fold, base + m.start);
                    let b = self.doc.to_original(text, !fold, base + m.end);
                    h.push(a..b.max(a));
                    kept += 1;
                }
                if kept >= 1000 || m.end >= line.len() {
                    break;
                }
                from = if m.end > m.start {
                    m.end
                } else {
                    m.end + line[m.end..].chars().next().map_or(1, char::len_utf8)
                };
            }
            if kept >= 1000 {
                break;
            }
        }
        Ok(found || named)
    }

    fn property(
        &self,
        folded_name: &str,
        value: Option<&Node>,
        budget: &mut Budget,
        hits: Hits<'_>,
    ) -> Result<bool, Stop> {
        if !self.text().starts_with("---") {
            return Ok(false);
        }
        for p in self.doc.properties(self.text()) {
            if p.folded_key != folded_name {
                continue;
            }
            let ok = match value {
                None => true,
                Some(v) => self.eval(v, Field::Value(p), None, budget, None)?,
            };
            if ok {
                if let Some(h) = hits {
                    h.push(p.key_range.clone());
                }
                return Ok(true);
            }
        }
        Ok(false)
    }

    fn units(
        &self,
        scope: Scope,
        inner: &Node,
        region: Option<Range<usize>>,
        budget: &mut Budget,
        mut hits: Hits<'_>,
    ) -> Result<bool, Stop> {
        // Words the unit must contain must be in the note at all.
        for t in required_words(inner) {
            if !self.occurrences(&t.needle, t.match_case, region.clone(), None) {
                return Ok(false);
            }
        }
        let units: Vec<Range<usize>> = match scope {
            Scope::Line => self.lines().to_vec(),
            Scope::Block => self.structure().blocks.clone(),
            Scope::Section => self.structure().sections.clone(),
            Scope::Task | Scope::TaskTodo | Scope::TaskDone => self
                .structure()
                .tasks
                .iter()
                .filter(|(_, done)| match scope {
                    Scope::TaskTodo => !done,
                    Scope::TaskDone => *done,
                    _ => true,
                })
                .map(|(r, _)| r.clone())
                .collect(),
            _ => Vec::new(),
        };
        let mut any = false;
        for unit in units {
            let unit = match &region {
                Some(r) => unit.start.max(r.start)..unit.end.min(r.end),
                None => unit,
            };
            if unit.start > unit.end || (region.is_some() && unit.start == unit.end) {
                continue;
            }
            match hits.as_deref_mut() {
                None => {
                    if self.eval(inner, Field::Any, Some(unit), budget, None)? {
                        return Ok(true);
                    }
                }
                Some(h) => {
                    let mark = h.len();
                    if self.eval(inner, Field::Any, Some(unit), budget, Some(h))? {
                        any = true;
                    } else {
                        h.truncate(mark);
                    }
                }
            }
        }
        Ok(any)
    }
}

/// Words and phrases every match of `node` must contain in the text.
fn required_words(node: &Node) -> Vec<&Text> {
    match node {
        Node::Text(t) if !t.needle.is_empty() => vec![t],
        Node::And(items) => items.iter().flat_map(required_words).collect(),
        Node::Scope(Scope::Content, inner) => required_words(inner),
        _ => Vec::new(),
    }
}

// ------------------------------------------------------------- structure

/// Each line's byte range, without its line break.
fn line_ranges(text: &str) -> Vec<Range<usize>> {
    let mut out = Vec::new();
    let mut start = 0;
    for line in text.split_inclusive('\n') {
        let body = line.trim_end_matches(['\n', '\r']);
        out.push(start..start + body.len());
        start += line.len();
    }
    if text.is_empty() || text.ends_with('\n') {
        out.push(text.len()..text.len());
    }
    out
}

fn heading(line: &str) -> bool {
    let hashes = line.bytes().take_while(|b| *b == b'#').count();
    (1..=6).contains(&hashes)
        && line[hashes..]
            .chars()
            .next()
            .is_none_or(|c| c == ' ' || c == '\t')
}

/// An opening code fence: its character and length.
fn fence_open(line: &str) -> Option<(u8, usize)> {
    let c = *line.as_bytes().first()?;
    if c != b'`' && c != b'~' {
        return None;
    }
    let n = line.bytes().take_while(|b| *b == c).count();
    (n >= 3 && (c == b'~' || !line[n..].contains('`'))).then_some((c, n))
}

fn fence_close(line: &str, fence: (u8, usize)) -> bool {
    let n = line.bytes().take_while(|b| *b == fence.0).count();
    n >= fence.1 && line[n..].trim().is_empty()
}

/// Length of a list marker (`- `, `* `, `+ `, `1. `, `1) `) at the start.
fn list_marker(line: &str) -> Option<usize> {
    let b = line.as_bytes();
    match b.first()? {
        b'-' | b'*' | b'+' => (b.len() == 1 || b[1] == b' ' || b[1] == b'\t').then_some(1),
        b'0'..=b'9' => {
            let digits = b.iter().take_while(|c| c.is_ascii_digit()).count();
            (digits <= 9
                && matches!(b.get(digits), Some(b'.' | b')'))
                && b.get(digits + 1).is_none_or(|c| *c == b' ' || *c == b'\t'))
            .then_some(digits + 1)
        }
        _ => None,
    }
}

/// A task's text offset in `trimmed` (after `- [ ] `) and whether it is done.
fn task(trimmed: &str) -> Option<(usize, bool)> {
    let marker = list_marker(trimmed)?;
    let rest = &trimmed[marker..];
    let lead = rest.len() - rest.trim_start().len();
    let rest = rest.trim_start();
    let mut chars = rest.chars();
    if chars.next()? != '[' {
        return None;
    }
    let state = chars.next()?;
    if chars.next()? != ']' {
        return None;
    }
    let after = 2 + state.len_utf8();
    let tail = &rest[after..];
    if !tail.is_empty() && !tail.starts_with([' ', '\t']) {
        return None;
    }
    let body = after + (tail.len() - tail.trim_start().len());
    Some((marker + lead + body, state != ' '))
}

fn structure(text: &str, lines: &[Range<usize>]) -> Structure {
    let body = crate::tags::front_matter(text).map_or(0, |(_, end)| end);
    let mut blocks = Vec::new();
    let mut sections = Vec::new();
    let mut tasks = Vec::new();
    let mut current: Option<Range<usize>> = None;
    let mut fence: Option<(u8, usize)> = None;
    let mut section_start = 0;
    let mut front: Option<Range<usize>> = None;
    let flush = |current: &mut Option<Range<usize>>, blocks: &mut Vec<Range<usize>>| {
        if let Some(b) = current.take() {
            blocks.push(b);
        }
    };
    for line in lines {
        if line.start < body {
            front = Some(front.map_or(line.clone(), |f| f.start..line.end));
            continue;
        }
        if let Some(f) = front.take() {
            blocks.push(f);
        }
        let s = &text[line.clone()];
        let trimmed = s.trim_start();
        let indent = s.len() - trimmed.len();
        if let Some(f) = fence {
            if let Some(c) = current.as_mut() {
                c.end = line.end;
            }
            if fence_close(trimmed, f) {
                fence = None;
                flush(&mut current, &mut blocks);
            }
            continue;
        }
        if trimmed.is_empty() {
            flush(&mut current, &mut blocks);
            continue;
        }
        if indent <= 3 {
            if let Some(f) = fence_open(trimmed) {
                flush(&mut current, &mut blocks);
                current = Some(line.clone());
                fence = Some(f);
                continue;
            }
            if heading(trimmed) {
                flush(&mut current, &mut blocks);
                blocks.push(line.clone());
                if line.start > section_start {
                    sections.push(section_start..line.start);
                }
                section_start = line.start;
                continue;
            }
        }
        if let Some((offset, done)) = task(trimmed) {
            tasks.push((line.start + indent + offset..line.end, done));
        }
        if list_marker(trimmed).is_some() {
            flush(&mut current, &mut blocks);
            current = Some(line.clone());
            continue;
        }
        match current.as_mut() {
            Some(c) => c.end = line.end,
            None => current = Some(line.clone()),
        }
    }
    if let Some(f) = front.take() {
        blocks.push(f);
    }
    flush(&mut current, &mut blocks);
    sections.push(section_start..text.len());
    let bytes = text.as_bytes();
    let sections = sections
        .into_iter()
        .map(|r| {
            let mut end = r.end;
            while end > r.start && matches!(bytes[end - 1], b'\n' | b'\r') {
                end -= 1;
            }
            r.start..end
        })
        .filter(|r| !text[r.clone()].trim().is_empty())
        .collect();
    Structure {
        blocks,
        sections,
        tasks,
    }
}

// ------------------------------------------------------------- snippets

/// Up to `max` matching lines, each shortened to about `width` characters
/// around its first match, with the match ranges moved into the snippet.
fn snippets(text: &str, ranges: &[Range<usize>], max: usize, width: usize) -> Vec<Snippet> {
    let mut out = Vec::new();
    let mut i = 0;
    // Line numbers count newlines incrementally from the previous snippet.
    let (mut counted_to, mut number) = (0, 1);
    while i < ranges.len() && out.len() < max {
        let at = ranges[i].start;
        let start = text[..at].rfind('\n').map_or(0, |p| p + 1);
        let end = text[at..].find('\n').map_or(text.len(), |p| at + p);
        let end = if text[..end].ends_with('\r') {
            end - 1
        } else {
            end
        }
        .max(start);
        number += text.as_bytes()[counted_to..start]
            .iter()
            .filter(|b| **b == b'\n')
            .count();
        counted_to = start;
        let mut local = Vec::new();
        let first = i;
        while i < ranges.len() && (i == first || ranges[i].start <= end) {
            let r = &ranges[i];
            let (a, b) = (r.start.max(start), r.end.min(end));
            if a < b {
                local.push(a - start..b - start);
            }
            i += 1;
        }
        if !local.is_empty() {
            out.push(snippet(&text[start..end], number, &local, width));
        }
    }
    out
}

fn snippet(line: &str, number: usize, ranges: &[Range<usize>], width: usize) -> Snippet {
    let lead = line.len() - line.trim_start().len();
    let first = ranges.first().map_or(lead, |r| r.start.max(lead));
    let mut start = lead;
    if line[lead..].chars().count() > width {
        // Keep a little context before the first match.
        start = line[lead..first]
            .char_indices()
            .rev()
            .nth(30)
            .map_or(lead, |(i, _)| lead + i);
    }
    let end = line[start..]
        .char_indices()
        .nth(width)
        .map_or(line.len(), |(i, _)| start + i);
    let end = line[..end].trim_end().len().max(start);
    let mut out = String::new();
    if start > lead {
        out.push('…');
    }
    let base = out.len();
    out.push_str(&line[start..end]);
    let shown = out.len();
    if end < line.trim_end().len() {
        out.push('…');
    }
    let ranges = ranges
        .iter()
        .filter_map(|r| {
            let (a, b) = (r.start.max(start), r.end.min(end));
            (a < b).then(|| (a - start + base)..(b - start + base).min(shown))
        })
        .collect();
    Snippet {
        line: number,
        text: out,
        ranges,
    }
}
