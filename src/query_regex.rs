//! A small backtracking regular-expression engine for `/pattern/` search
//! terms. It is original code written for Note Lab's query language.
//!
//! Supported syntax:
//! - literals, and `\` before any punctuation for the literal character;
//!   `\n`, `\t` and `\r`;
//! - `.` (any character), classes `[abc]`, `[a-z]`, `[^…]`, and the
//!   shorthands `\d \w \s \D \W \S` (also inside classes);
//! - anchors `^` and `$` (start and end of the line) and word boundaries
//!   `\b` and `\B`;
//! - quantifiers `* + ? {m} {m,} {m,n}`, greedy by default, lazy with a
//!   trailing `?` (`*?`);
//! - groups `( )` and `(?: )` (neither captures), and alternation `|`.
//!
//! Not supported (the parser says so rather than guessing): backreferences
//! (`\1`), lookahead and lookbehind, named groups and inline flags,
//! possessive quantifiers, Unicode property classes (`\p{…}`), hex and
//! Unicode escapes, and matches that cross a line break. Search runs a
//! pattern against one line at a time, so `^` and `$` are line anchors.
//! `\d` means the ASCII digits; `\w` is any Unicode letter or digit, or `_`.
//!
//! The pattern compiles to a little program that is run by backtracking
//! with an explicit stack (so long lines cannot overflow the call stack).
//! A repetition whose body can match nothing is stopped from looping on
//! the spot. Every match attempt has a step budget, and so does a whole
//! search: a pattern that would take exponential time, such as `(a+)+b`,
//! returns [`Stop::TooComplex`] instead of hanging the window.
use std::ops::Range;

/// Longest pattern accepted, in characters.
const MAX_PATTERN_CHARS: usize = 1000;
/// Largest compiled program; counted repetition multiplies its body.
const MAX_PROGRAM: usize = 20_000;
/// Largest `{m,n}` bound.
const MAX_REPEAT: u32 = 1000;
/// Deepest group nesting.
const MAX_DEPTH: usize = 64;

/// Why matching stopped without an answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stop {
    /// One match attempt needed more steps than any sensible pattern does.
    TooComplex,
    /// The whole search spent its work budget (many notes, a costly pattern).
    Exhausted,
}

/// Steps a search may still spend: in total, and on any single attempt.
#[derive(Clone, Debug)]
pub struct Budget {
    pub remaining: u64,
    pub per_attempt: u64,
}
impl Default for Budget {
    fn default() -> Self {
        Self {
            remaining: 20_000_000,
            per_attempt: 100_000,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Perl {
    Digit,
    Word,
    Space,
}
impl Perl {
    fn test(self, c: char) -> bool {
        match self {
            Perl::Digit => c.is_ascii_digit(),
            Perl::Word => c.is_alphanumeric() || c == '_',
            Perl::Space => c.is_whitespace(),
        }
    }
}

/// A bracket class (or a shorthand like `\d`, as a one-item class).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Class {
    negated: bool,
    ranges: Vec<(char, char)>,
    /// Shorthands inside the class, each possibly negated (`\D`).
    perl: Vec<(Perl, bool)>,
}
impl Class {
    fn single(c: char) -> Self {
        Self {
            ranges: vec![(c, c)],
            ..Self::default()
        }
    }
    fn perl(p: Perl, negated: bool) -> Self {
        Self {
            perl: vec![(p, negated)],
            ..Self::default()
        }
    }
    fn contains(&self, c: char) -> bool {
        self.ranges.iter().any(|(a, b)| *a <= c && c <= *b)
            || self.perl.iter().any(|(p, neg)| p.test(c) != *neg)
    }
    /// With `fold`, the text is already lowercased: a class written with
    /// capitals (`[A-Z]`) still matches, and a negated one still excludes.
    /// ASCII letters were folded into the ranges at compile time.
    fn matches(&self, c: char, fold: bool) -> bool {
        let inside = self.contains(c)
            || (fold
                && !c.is_ascii()
                && !self.ranges.is_empty()
                && other_case(c).is_some_and(|u| self.contains(u)));
        inside != self.negated
    }
    /// Add the other case of every ASCII letter in the ranges.
    fn fold_ascii(&mut self) {
        let mut extra = Vec::new();
        for &(a, b) in &self.ranges {
            for (lo, hi, shift) in [('A', 'Z', 32u32), ('a', 'z', 0)] {
                let (x, y) = (a.max(lo), b.min(hi));
                if x <= y {
                    let flip = |c: char| {
                        char::from_u32(if shift == 32 {
                            c as u32 + 32
                        } else {
                            c as u32 - 32
                        })
                        .unwrap_or(c)
                    };
                    extra.push((flip(x), flip(y)));
                }
            }
        }
        self.ranges.extend(extra);
    }
}

/// The single-character opposite case of `c`, if it has one.
fn other_case(c: char) -> Option<char> {
    let mut up = c.to_uppercase();
    match (up.next(), up.next()) {
        (Some(u), None) if u != c => return Some(u),
        _ => {}
    }
    let mut low = c.to_lowercase();
    match (low.next(), low.next()) {
        (Some(l), None) if l != c => Some(l),
        _ => None,
    }
}

#[derive(Clone, Debug)]
enum Ast {
    Empty,
    Char(char),
    Any,
    Class(Class),
    Start,
    End,
    Boundary(bool),
    Concat(Vec<Ast>),
    Alt(Vec<Ast>),
    Repeat {
        node: Box<Ast>,
        min: u32,
        max: Option<u32>,
        greedy: bool,
    },
}
impl Ast {
    fn nullable(&self) -> bool {
        match self {
            Ast::Empty | Ast::Start | Ast::End | Ast::Boundary(_) => true,
            Ast::Char(_) | Ast::Any | Ast::Class(_) => false,
            Ast::Concat(items) => items.iter().all(Ast::nullable),
            Ast::Alt(items) => items.iter().any(Ast::nullable),
            Ast::Repeat { node, min, .. } => *min == 0 || node.nullable(),
        }
    }
    /// The one string this node always matches, if it is a plain literal.
    fn literal(&self) -> Option<String> {
        match self {
            Ast::Char(c) => Some(c.to_string()),
            Ast::Concat(items) => items.iter().map(Ast::literal).collect(),
            _ => None,
        }
    }
    /// A literal that every match must contain (the longest one found).
    fn required(&self) -> Option<String> {
        match self {
            Ast::Char(c) => Some(c.to_string()),
            Ast::Concat(items) => {
                let mut best: Option<String> = None;
                let mut run = String::new();
                let keep = |s: &str, best: &mut Option<String>| {
                    if best.as_ref().is_none_or(|b| s.len() > b.len()) && !s.is_empty() {
                        *best = Some(s.to_owned());
                    }
                };
                for item in items {
                    if let Some(lit) = item.literal() {
                        run.push_str(&lit);
                        continue;
                    }
                    keep(&run, &mut best);
                    run.clear();
                    if let Some(inner) = item.required() {
                        keep(&inner, &mut best);
                    }
                }
                keep(&run, &mut best);
                best
            }
            Ast::Repeat { node, min, .. } if *min > 0 => node.required(),
            _ => None,
        }
    }
    /// The literal every match starts with (empty when there is none).
    fn prefix(&self) -> String {
        match self {
            Ast::Char(c) => c.to_string(),
            Ast::Concat(items) => {
                let mut out = String::new();
                for item in items {
                    match item.literal() {
                        Some(lit) => out.push_str(&lit),
                        None => {
                            if let Ast::Repeat { node, min, .. } = item {
                                if *min > 0 {
                                    out.push_str(&node.prefix());
                                }
                            }
                            break;
                        }
                    }
                }
                out
            }
            Ast::Repeat { node, min, .. } if *min > 0 => node.prefix(),
            _ => String::new(),
        }
    }
    /// The characters a match can begin with, as classes (any of them),
    /// or `None` when a match may begin anywhere (or be empty).
    fn first(&self) -> Option<Vec<Class>> {
        match self {
            Ast::Char(c) => Some(vec![Class::single(*c)]),
            Ast::Class(k) => Some(vec![k.clone()]),
            Ast::Any | Ast::Empty | Ast::Start | Ast::End | Ast::Boundary(_) => None,
            Ast::Concat(items) => {
                let mut out = Vec::new();
                for item in items {
                    if matches!(item, Ast::Start | Ast::End | Ast::Boundary(_)) {
                        continue;
                    }
                    out.extend(item.first()?);
                    if !item.nullable() {
                        return Some(out);
                    }
                }
                None
            }
            Ast::Alt(items) => {
                let mut out = Vec::new();
                for item in items {
                    out.extend(item.first()?);
                }
                Some(out)
            }
            Ast::Repeat { node, min, .. } => {
                if *min == 0 {
                    None
                } else {
                    node.first()
                }
            }
        }
    }
    fn anchored(&self) -> bool {
        match self {
            Ast::Start => true,
            Ast::Concat(items) => items.first().is_some_and(Ast::anchored),
            Ast::Alt(items) => !items.is_empty() && items.iter().all(Ast::anchored),
            _ => false,
        }
    }
}

struct Parser {
    chars: Vec<char>,
    at: usize,
    depth: usize,
    fold: bool,
}
impl Parser {
    fn peek(&self) -> Option<char> {
        self.chars.get(self.at).copied()
    }
    fn eat(&mut self, c: char) -> bool {
        if self.peek() == Some(c) {
            self.at += 1;
            true
        } else {
            false
        }
    }
    fn literal(&self, c: char) -> Ast {
        if !self.fold {
            return Ast::Char(c);
        }
        let mut lower: Vec<_> = c.to_lowercase().map(Ast::Char).collect();
        if lower.len() == 1 {
            lower.pop().unwrap_or(Ast::Char(c))
        } else {
            Ast::Concat(lower)
        }
    }
    fn alternation(&mut self) -> Result<Ast, String> {
        let mut branches = vec![self.concat()?];
        while self.eat('|') {
            branches.push(self.concat()?);
        }
        Ok(if branches.len() == 1 {
            branches.pop().unwrap_or(Ast::Empty)
        } else {
            Ast::Alt(branches)
        })
    }
    fn concat(&mut self) -> Result<Ast, String> {
        let mut items = Vec::new();
        while let Some(c) = self.peek() {
            if c == '|' || c == ')' {
                break;
            }
            let atom = self.atom()?;
            items.push(self.quantified(atom)?);
        }
        Ok(match items.len() {
            0 => Ast::Empty,
            1 => items.pop().unwrap_or(Ast::Empty),
            _ => Ast::Concat(items),
        })
    }
    fn number(&mut self) -> Option<u32> {
        let start = self.at;
        while self.peek().is_some_and(|c| c.is_ascii_digit()) {
            self.at += 1;
        }
        if start == self.at || self.at - start > 6 {
            return None;
        }
        self.chars[start..self.at]
            .iter()
            .collect::<String>()
            .parse()
            .ok()
    }
    /// `{m}`, `{m,}` or `{m,n}` after the opening brace; `None` (and the
    /// position restored) when the brace does not start one.
    fn braces(&mut self) -> Result<Option<(u32, Option<u32>)>, String> {
        let open = self.at;
        self.at += 1;
        let Some(min) = self.number() else {
            self.at = open;
            return Ok(None);
        };
        let max = if self.eat(',') {
            if self.peek() == Some('}') {
                None
            } else {
                match self.number() {
                    Some(n) => Some(n),
                    None => {
                        self.at = open;
                        return Ok(None);
                    }
                }
            }
        } else {
            Some(min)
        };
        if !self.eat('}') {
            self.at = open;
            return Ok(None);
        }
        if max.is_some_and(|m| m < min) {
            return Err(format!(
                "{{{min},{}}} repeats fewer times than it must",
                max.unwrap_or(0)
            ));
        }
        if min > MAX_REPEAT || max.is_some_and(|m| m > MAX_REPEAT) {
            return Err(format!(
                "Repeat counts above {MAX_REPEAT} are not supported"
            ));
        }
        Ok(Some((min, max)))
    }
    fn quantified(&mut self, atom: Ast) -> Result<Ast, String> {
        let (min, max) = match self.peek() {
            Some('*') => {
                self.at += 1;
                (0, None)
            }
            Some('+') => {
                self.at += 1;
                (1, None)
            }
            Some('?') => {
                self.at += 1;
                (0, Some(1))
            }
            Some('{') => match self.braces()? {
                Some(bounds) => bounds,
                None => return Ok(atom),
            },
            _ => return Ok(atom),
        };
        if matches!(atom, Ast::Start | Ast::End | Ast::Boundary(_) | Ast::Empty) {
            return Err("Nothing to repeat before the quantifier".into());
        }
        let greedy = !self.eat('?');
        if matches!(self.peek(), Some('*' | '+' | '?')) {
            return Err("Two quantifiers in a row; wrap the first in ( )".into());
        }
        if self.peek() == Some('{') {
            let at = self.at;
            if self.braces()?.is_some() {
                return Err("Two quantifiers in a row; wrap the first in ( )".into());
            }
            self.at = at;
        }
        Ok(Ast::Repeat {
            node: Box::new(atom),
            min,
            max,
            greedy,
        })
    }
    fn atom(&mut self) -> Result<Ast, String> {
        let Some(c) = self.peek() else {
            return Ok(Ast::Empty);
        };
        self.at += 1;
        Ok(match c {
            '(' => {
                if self.eat('?') {
                    if !self.eat(':') {
                        return Err(
                            "Lookaround, named groups and flags (?…) are not supported; (?: ) is"
                                .into(),
                        );
                    }
                }
                self.depth += 1;
                if self.depth > MAX_DEPTH {
                    return Err("Groups are nested too deeply".into());
                }
                let inner = self.alternation()?;
                self.depth -= 1;
                if !self.eat(')') {
                    return Err("Missing ) to close a group".into());
                }
                inner
            }
            ')' => return Err("Unmatched ) in the pattern".into()),
            '.' => Ast::Any,
            '^' => Ast::Start,
            '$' => Ast::End,
            '[' => Ast::Class(self.class()?),
            '*' | '+' | '?' => return Err(format!("Nothing to repeat before {c}")),
            '\\' => self.escape()?,
            c => self.literal(c),
        })
    }
    fn escape(&mut self) -> Result<Ast, String> {
        let Some(c) = self.peek() else {
            return Err("The pattern ends with a lone \\".into());
        };
        self.at += 1;
        Ok(match c {
            'd' => Ast::Class(Class::perl(Perl::Digit, false)),
            'D' => Ast::Class(Class::perl(Perl::Digit, true)),
            'w' => Ast::Class(Class::perl(Perl::Word, false)),
            'W' => Ast::Class(Class::perl(Perl::Word, true)),
            's' => Ast::Class(Class::perl(Perl::Space, false)),
            'S' => Ast::Class(Class::perl(Perl::Space, true)),
            'b' => Ast::Boundary(true),
            'B' => Ast::Boundary(false),
            'n' => Ast::Char('\n'),
            't' => Ast::Char('\t'),
            'r' => Ast::Char('\r'),
            '1'..='9' => return Err("Backreferences (\\1) are not supported".into()),
            c if c.is_alphanumeric() => {
                return Err(format!("\\{c} is not a supported escape"));
            }
            c => self.literal(c),
        })
    }
    fn class_char(&mut self) -> Result<ClassItem, String> {
        let Some(c) = self.peek() else {
            return Err("Missing ] to close a [class]".into());
        };
        self.at += 1;
        if c != '\\' {
            return Ok(ClassItem::Char(c));
        }
        let Some(e) = self.peek() else {
            return Err("Missing ] to close a [class]".into());
        };
        self.at += 1;
        Ok(match e {
            'd' => ClassItem::Perl(Perl::Digit, false),
            'D' => ClassItem::Perl(Perl::Digit, true),
            'w' => ClassItem::Perl(Perl::Word, false),
            'W' => ClassItem::Perl(Perl::Word, true),
            's' => ClassItem::Perl(Perl::Space, false),
            'S' => ClassItem::Perl(Perl::Space, true),
            'n' => ClassItem::Char('\n'),
            't' => ClassItem::Char('\t'),
            'r' => ClassItem::Char('\r'),
            e if e.is_alphanumeric() => {
                return Err(format!("\\{e} is not a supported escape in a [class]"));
            }
            e => ClassItem::Char(e),
        })
    }
    fn class(&mut self) -> Result<Class, String> {
        let mut class = Class {
            negated: self.eat('^'),
            ..Class::default()
        };
        let mut first = true;
        loop {
            match self.peek() {
                None => return Err("Missing ] to close a [class]".into()),
                Some(']') if !first => {
                    self.at += 1;
                    break;
                }
                _ => {}
            }
            first = false;
            let item = self.class_char()?;
            let ClassItem::Char(low) = item else {
                if let ClassItem::Perl(p, n) = item {
                    class.perl.push((p, n));
                }
                continue;
            };
            // A range a-z, unless the dash ends the class.
            if self.peek() == Some('-') && self.chars.get(self.at + 1).is_some_and(|c| *c != ']') {
                self.at += 1;
                match self.class_char()? {
                    ClassItem::Char(high) if high >= low => class.ranges.push((low, high)),
                    ClassItem::Char(high) => {
                        return Err(format!("The range {low}-{high} is backwards"));
                    }
                    ClassItem::Perl(..) => {
                        return Err("A range cannot end in a shorthand like \\d".into());
                    }
                }
            } else {
                class.ranges.push((low, low));
            }
        }
        Ok(class)
    }
}

enum ClassItem {
    Char(char),
    Perl(Perl, bool),
}

#[derive(Clone, Copy, Debug)]
enum Inst {
    Char(char),
    Any,
    Class(u32),
    Start,
    End,
    Boundary(bool),
    /// Try the first branch, then the second on failure.
    Split(u32, u32),
    Jmp(u32),
    /// Remember where a repetition's body began…
    Mark(u32),
    /// …and fail an iteration that consumed nothing.
    Check(u32),
    Match,
}

struct Compiler {
    prog: Vec<Inst>,
    classes: Vec<Class>,
    slots: u32,
    fold: bool,
}
impl Compiler {
    fn push(&mut self, inst: Inst) -> Result<u32, String> {
        if self.prog.len() >= MAX_PROGRAM {
            return Err("The pattern is too complex (too much repetition)".into());
        }
        self.prog.push(inst);
        Ok(self.prog.len() as u32 - 1)
    }
    fn here(&self) -> u32 {
        self.prog.len() as u32
    }
    fn emit(&mut self, ast: &Ast) -> Result<(), String> {
        match ast {
            Ast::Empty => {}
            Ast::Char(c) => {
                self.push(Inst::Char(*c))?;
            }
            Ast::Any => {
                self.push(Inst::Any)?;
            }
            Ast::Class(k) => {
                let mut k = k.clone();
                if self.fold {
                    k.fold_ascii();
                }
                self.classes.push(k);
                self.push(Inst::Class(self.classes.len() as u32 - 1))?;
            }
            Ast::Start => {
                self.push(Inst::Start)?;
            }
            Ast::End => {
                self.push(Inst::End)?;
            }
            Ast::Boundary(b) => {
                self.push(Inst::Boundary(*b))?;
            }
            Ast::Concat(items) => {
                for item in items {
                    self.emit(item)?;
                }
            }
            Ast::Alt(items) => {
                let mut exits = Vec::new();
                for (i, item) in items.iter().enumerate() {
                    if i + 1 < items.len() {
                        let split = self.push(Inst::Split(0, 0))?;
                        self.emit(item)?;
                        exits.push(self.push(Inst::Jmp(0))?);
                        let next = self.here();
                        self.prog[split as usize] = Inst::Split(split + 1, next);
                    } else {
                        self.emit(item)?;
                    }
                }
                let end = self.here();
                for e in exits {
                    self.prog[e as usize] = Inst::Jmp(end);
                }
            }
            Ast::Repeat {
                node,
                min,
                max,
                greedy,
            } => {
                for _ in 0..*min {
                    self.emit(node)?;
                }
                match max {
                    None => self.star(node, *greedy)?,
                    Some(max) => {
                        let mut splits = Vec::new();
                        for _ in *min..*max {
                            splits.push(self.push(Inst::Split(0, 0))?);
                            self.emit(node)?;
                        }
                        let end = self.here();
                        for s in splits {
                            self.prog[s as usize] = if *greedy {
                                Inst::Split(s + 1, end)
                            } else {
                                Inst::Split(end, s + 1)
                            };
                        }
                    }
                }
            }
        }
        Ok(())
    }
    fn star(&mut self, node: &Ast, greedy: bool) -> Result<(), String> {
        let split = self.push(Inst::Split(0, 0))?;
        let guard = node.nullable().then(|| {
            self.slots += 1;
            self.slots - 1
        });
        if let Some(slot) = guard {
            self.push(Inst::Mark(slot))?;
        }
        self.emit(node)?;
        if let Some(slot) = guard {
            self.push(Inst::Check(slot))?;
        }
        self.push(Inst::Jmp(split))?;
        let end = self.here();
        self.prog[split as usize] = if greedy {
            Inst::Split(split + 1, end)
        } else {
            Inst::Split(end, split + 1)
        };
        Ok(())
    }
}

/// A compiled pattern.
#[derive(Clone, Debug)]
pub struct Regex {
    source: String,
    fold: bool,
    prog: Vec<Inst>,
    classes: Vec<Class>,
    slots: usize,
    anchored: bool,
    prefix: String,
    first: Option<Vec<Class>>,
    required: Option<String>,
    nullable: bool,
}

enum Job {
    Try { pc: u32, pos: usize },
    Restore { slot: u32, value: usize },
}

impl Regex {
    /// Compile `pattern`. With `ignore_case`, the pattern is folded to
    /// lowercase and must be run against text folded the same way
    /// (`crate::query::fold`).
    pub fn new(pattern: &str, ignore_case: bool) -> Result<Self, String> {
        if pattern.chars().count() > MAX_PATTERN_CHARS {
            return Err(format!(
                "Patterns longer than {MAX_PATTERN_CHARS} characters are not supported"
            ));
        }
        let mut parser = Parser {
            chars: pattern.chars().collect(),
            at: 0,
            depth: 0,
            fold: ignore_case,
        };
        let ast = parser.alternation()?;
        if parser.at < parser.chars.len() {
            return Err("Unmatched ) in the pattern".into());
        }
        let mut compiler = Compiler {
            prog: Vec::new(),
            classes: Vec::new(),
            slots: 0,
            fold: ignore_case,
        };
        compiler.emit(&ast)?;
        compiler.push(Inst::Match)?;
        let anchored = ast.anchored();
        let mut first = ast.first();
        if ignore_case {
            for k in first.iter_mut().flatten() {
                k.fold_ascii();
            }
        }
        Ok(Self {
            source: pattern.to_owned(),
            fold: ignore_case,
            prog: compiler.prog,
            classes: compiler.classes,
            slots: compiler.slots as usize,
            anchored,
            prefix: if anchored {
                String::new()
            } else {
                ast.prefix()
            },
            first,
            required: ast.required(),
            nullable: ast.nullable(),
        })
    }
    pub fn source(&self) -> &str {
        &self.source
    }
    pub fn ignores_case(&self) -> bool {
        self.fold
    }
    /// A literal (folded when the pattern ignores case) that any match
    /// contains, for skipping text quickly.
    pub fn required(&self) -> Option<&str> {
        self.required.as_deref()
    }
    /// Whether the pattern can match an empty string.
    pub fn matches_empty(&self) -> bool {
        self.nullable
    }

    /// The leftmost match in `line` that starts at or after byte `from`.
    pub fn find_at(
        &self,
        line: &str,
        from: usize,
        budget: &mut Budget,
    ) -> Result<Option<Range<usize>>, Stop> {
        let mut stack = Vec::new();
        let mut slots = vec![usize::MAX; self.slots];
        let mut start = from;
        while start <= line.len() {
            if self.anchored && start > 0 {
                return Ok(None);
            }
            if !self.prefix.is_empty() {
                match super::find(line, &self.prefix, start) {
                    Some(at) => start = at,
                    None => return Ok(None),
                }
            } else if let Some(first) = self.first.as_ref().filter(|_| !self.anchored) {
                // Skip to a character that can begin a match; skipping is
                // cheap, so it costs one step per 16 bytes.
                let skipped = line[start..]
                    .char_indices()
                    .find(|(_, c)| first.iter().any(|k| k.matches(*c, self.fold)));
                let distance = skipped.map_or(line.len() - start, |(i, _)| i);
                let cost = distance as u64 / 16;
                if cost > budget.remaining {
                    budget.remaining = 0;
                    return Err(Stop::Exhausted);
                }
                budget.remaining -= cost;
                match skipped {
                    Some((i, _)) => start += i,
                    None => return Ok(None),
                }
            }
            if let Some(end) = self.attempt(line, start, budget, &mut stack, &mut slots)? {
                return Ok(Some(start..end));
            }
            match line[start..].chars().next() {
                Some(c) => start += c.len_utf8(),
                None => break,
            }
        }
        Ok(None)
    }

    /// Whether the pattern matches anywhere in `line`.
    pub fn is_match(&self, line: &str, budget: &mut Budget) -> Result<bool, Stop> {
        Ok(self.find_at(line, 0, budget)?.is_some())
    }

    fn attempt(
        &self,
        line: &str,
        start: usize,
        budget: &mut Budget,
        stack: &mut Vec<Job>,
        slots: &mut [usize],
    ) -> Result<Option<usize>, Stop> {
        let allowance = budget.per_attempt.min(budget.remaining);
        let mut steps = 0u64;
        let bytes = line.as_bytes();
        let char_at = |pos: usize| -> Option<char> {
            if pos >= bytes.len() {
                return None;
            }
            // ASCII fast path; otherwise decode one character.
            let b = bytes[pos];
            if b < 0x80 {
                Some(b as char)
            } else {
                line[pos..].chars().next()
            }
        };
        let char_before = |pos: usize| line[..pos].chars().next_back();
        let word = |c: Option<char>| c.is_some_and(|c| c.is_alphanumeric() || c == '_');
        stack.clear();
        slots.fill(usize::MAX);
        stack.push(Job::Try { pc: 0, pos: start });
        let result = 'search: loop {
            let Some(job) = stack.pop() else {
                break 'search None;
            };
            let (mut pc, mut pos) = match job {
                Job::Restore { slot, value } => {
                    slots[slot as usize] = value;
                    continue;
                }
                Job::Try { pc, pos } => (pc as usize, pos),
            };
            loop {
                steps += 1;
                if steps > allowance {
                    budget.remaining = budget.remaining.saturating_sub(steps);
                    return Err(if allowance < budget.per_attempt {
                        Stop::Exhausted
                    } else {
                        Stop::TooComplex
                    });
                }
                match self.prog[pc] {
                    Inst::Char(want) => match char_at(pos) {
                        Some(c) if c == want => {
                            pos += c.len_utf8();
                            pc += 1;
                        }
                        _ => break,
                    },
                    Inst::Any => match char_at(pos) {
                        Some(c) if c != '\n' => {
                            pos += c.len_utf8();
                            pc += 1;
                        }
                        _ => break,
                    },
                    Inst::Class(k) => match char_at(pos) {
                        Some(c) if self.classes[k as usize].matches(c, self.fold) => {
                            pos += c.len_utf8();
                            pc += 1;
                        }
                        _ => break,
                    },
                    Inst::Start => {
                        if pos != 0 {
                            break;
                        }
                        pc += 1;
                    }
                    Inst::End => {
                        if pos != bytes.len() {
                            break;
                        }
                        pc += 1;
                    }
                    Inst::Boundary(want) => {
                        let at = word(char_before(pos)) != word(char_at(pos));
                        if at != want {
                            break;
                        }
                        pc += 1;
                    }
                    Inst::Split(a, b) => {
                        stack.push(Job::Try { pc: b, pos });
                        pc = a as usize;
                    }
                    Inst::Jmp(a) => pc = a as usize,
                    Inst::Mark(slot) => {
                        stack.push(Job::Restore {
                            slot,
                            value: slots[slot as usize],
                        });
                        slots[slot as usize] = pos;
                        pc += 1;
                    }
                    Inst::Check(slot) => {
                        if slots[slot as usize] == pos {
                            break;
                        }
                        pc += 1;
                    }
                    Inst::Match => break 'search Some(pos),
                }
            }
        };
        budget.remaining = budget.remaining.saturating_sub(steps);
        Ok(result)
    }
}
