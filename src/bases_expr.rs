//! The expression language of bases: formulas (computed columns) and
//! filter conditions. It is small and bounded on purpose: numbers, text,
//! dates, lists and links; property references (`status`, `note.status`,
//! `file.name`, `formula.total`); `+ - * / %`; comparisons; `and`, `or`,
//! `not`; and a fixed set of functions, callable as `lower(x)` or
//! `x.lower()`. Every error is a value the caller shows (a bad formula
//! shows its message in its cell); nothing here panics on any input.
use std::cell::{Cell, RefCell};
use std::cmp::Ordering;
use std::collections::HashMap;

/// Longest expression read, in bytes.
pub const MAX_SOURCE: usize = 2_000;
/// Deepest nesting of brackets and operators.
pub const MAX_DEPTH: usize = 40;
/// Most parts in one expression.
pub const MAX_NODES: usize = 400;
/// Most evaluation steps for one cell (formulas it uses included).
pub const MAX_STEPS: usize = 20_000;
/// Longest text or list a formula may build.
pub const MAX_TEXT: usize = 10_000;
pub const MAX_LIST: usize = 1_000;
/// How deep formulas may refer to other formulas.
pub const MAX_FORMULA_DEPTH: usize = 8;

/// A moment: days since 1970-01-01 and, for a time of day, minutes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct When {
    pub days: i64,
    pub minutes: Option<u32>,
}
impl When {
    fn key(&self) -> (i64, u32) {
        (self.days, self.minutes.unwrap_or(0))
    }
    fn as_days(&self) -> f64 {
        self.days as f64 + f64::from(self.minutes.unwrap_or(0)) / 1440.0
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Null,
    Bool(bool),
    Num(f64),
    Text(String),
    Date(When),
    List(Vec<Value>),
    /// A link to a note (by name or path), with an optional label.
    Link {
        target: String,
        label: Option<String>,
    },
    /// The note's file, for `file.hasTag(…)` and friends.
    File,
}

pub type Outcome = Result<Value, String>;

// ---------------------------------------------------------------- dates

/// Days since 1970-01-01 for a civil date (proleptic Gregorian).
pub fn days_from_civil(year: i64, month: u32, day: u32) -> i64 {
    let y = if month <= 2 { year - 1 } else { year };
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400);
    let m = i64::from(month);
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + i64::from(day) - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}
fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (yoe + era * 400 + i64::from(month <= 2), month, day)
}

/// `YYYY-MM-DD`, optionally followed by `T` or a space and `HH:MM[:SS]`
/// (a trailing zone is ignored).
pub fn parse_when(text: &str) -> Option<When> {
    let text = text.trim();
    let date = crate::dates::Date::parse(text.get(..10)?)?;
    let days = days_from_civil(i64::from(date.year), date.month, date.day);
    let rest = &text[10..];
    if rest.is_empty() {
        return Some(When {
            days,
            minutes: None,
        });
    }
    let time = rest.strip_prefix('T').or_else(|| rest.strip_prefix(' '))?;
    let b = time.as_bytes();
    if b.len() < 5 || b[2] != b':' {
        return None;
    }
    let h: u32 = time.get(..2)?.parse().ok()?;
    let m: u32 = time.get(3..5)?.parse().ok()?;
    let tail = &time[5..];
    let tail_ok = tail.is_empty()
        || tail
            .chars()
            .all(|c| c.is_ascii_digit() || matches!(c, ':' | '.' | 'Z' | '+' | '-'));
    (h < 24 && m < 60 && tail_ok).then_some(When {
        days,
        minutes: Some(h * 60 + m),
    })
}

fn when_text(w: When) -> String {
    let (y, m, d) = civil_from_days(w.days);
    match w.minutes {
        None => format!("{y:04}-{m:02}-{d:02}"),
        Some(min) => format!("{y:04}-{m:02}-{d:02} {:02}:{:02}", min / 60, min % 60),
    }
}

/// Today and now, from the local clock.
pub fn clock() -> When {
    let (date, (h, m)) = crate::dates::now();
    When {
        days: days_from_civil(i64::from(date.year), date.month, date.day),
        minutes: Some(h * 60 + m),
    }
}

// ---------------------------------------------------------------- values

fn number_of(text: &str) -> Option<f64> {
    let t = text.trim();
    let ok = !t.is_empty()
        && t.chars()
            .all(|c| c.is_ascii_digit() || matches!(c, '.' | '-' | '+' | 'e' | 'E'))
        && t.chars().any(|c| c.is_ascii_digit());
    ok.then(|| t.parse::<f64>().ok())
        .flatten()
        .filter(|n| n.is_finite())
}

pub fn number_text(n: f64) -> String {
    if n.fract() == 0.0 && n.abs() < 1e15 {
        format!("{}", n as i64)
    } else {
        let s = format!("{n:.6}");
        let s = s.trim_end_matches('0').trim_end_matches('.');
        if s == "-0" {
            "0".into()
        } else {
            s.to_owned()
        }
    }
}

impl Value {
    /// A property's text as a value: blank is nothing; numbers, dates and
    /// `true`/`false` read as such; anything else is text.
    pub fn from_text(text: &str) -> Value {
        let t = text.trim();
        if t.is_empty() {
            return Value::Null;
        }
        if let Some(n) = number_of(t) {
            return Value::Num(n);
        }
        if let Some(w) = parse_when(t) {
            return Value::Date(w);
        }
        match t {
            "true" => Value::Bool(true),
            "false" => Value::Bool(false),
            _ => Value::Text(t.to_owned()),
        }
    }
    pub fn truthy(&self) -> bool {
        match self {
            Value::Null => false,
            Value::Bool(b) => *b,
            Value::Num(n) => *n != 0.0,
            Value::Text(t) => !t.is_empty(),
            Value::List(l) => !l.is_empty(),
            Value::Date(_) | Value::Link { .. } | Value::File => true,
        }
    }
    pub fn is_empty(&self) -> bool {
        match self {
            Value::Null => true,
            Value::Text(t) => t.trim().is_empty(),
            Value::List(l) => l.is_empty(),
            _ => false,
        }
    }
    /// How the value reads in a cell.
    pub fn display(&self) -> String {
        match self {
            Value::Null => String::new(),
            Value::Bool(b) => b.to_string(),
            Value::Num(n) => number_text(*n),
            Value::Text(t) => t.clone(),
            Value::Date(w) => when_text(*w),
            Value::List(l) => l.iter().map(Value::display).collect::<Vec<_>>().join(", "),
            Value::Link { target, label } => label.clone().unwrap_or_else(|| target.clone()),
            Value::File => "file".into(),
        }
    }
    fn as_num(&self) -> Option<f64> {
        match self {
            Value::Num(n) => Some(*n),
            Value::Text(t) => number_of(t),
            Value::Bool(b) => Some(f64::from(u8::from(*b))),
            _ => None,
        }
    }
    fn as_when(&self) -> Option<When> {
        match self {
            Value::Date(w) => Some(*w),
            Value::Text(t) => parse_when(t),
            _ => None,
        }
    }
    fn text_key(&self) -> String {
        match self {
            Value::Link { target, .. } => target.trim_end_matches(".md").to_lowercase(),
            v => v.display().to_lowercase(),
        }
    }
}

/// Order two values: numbers and dates as such (text that reads as one
/// counts), text without regard to case. `None` when they do not compare.
pub fn compare(a: &Value, b: &Value) -> Option<Ordering> {
    use Value::*;
    match (a, b) {
        (Null, Null) => Some(Ordering::Equal),
        (Null, _) | (_, Null) | (File, _) | (_, File) | (List(_), _) | (_, List(_)) => None,
        (Num(x), Num(y)) => x.partial_cmp(y),
        (Date(x), Date(y)) => Some(x.key().cmp(&y.key())),
        (Bool(x), Bool(y)) => Some(x.cmp(y)),
        (Num(_), _) | (_, Num(_)) => match (a.as_num(), b.as_num()) {
            (Some(x), Some(y)) => x.partial_cmp(&y),
            _ => Some(a.text_key().cmp(&b.text_key())),
        },
        (Date(_), _) | (_, Date(_)) => match (a.as_when(), b.as_when()) {
            (Some(x), Some(y)) => Some(x.key().cmp(&y.key())),
            _ => Some(a.text_key().cmp(&b.text_key())),
        },
        (Text(x), Text(y)) => {
            if let (Some(p), Some(q)) = (number_of(x), number_of(y)) {
                return p.partial_cmp(&q);
            }
            if let (Some(p), Some(q)) = (parse_when(x), parse_when(y)) {
                return Some(p.key().cmp(&q.key()));
            }
            Some(a.text_key().cmp(&b.text_key()))
        }
        _ => Some(a.text_key().cmp(&b.text_key())),
    }
}

/// Equal as `compare` sees it; a list equals a value it holds.
pub fn equal(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::List(x), Value::List(y)) => {
            x.len() == y.len() && x.iter().zip(y).all(|(p, q)| equal(p, q))
        }
        (Value::List(x), v) | (v, Value::List(x)) => x.iter().any(|item| equal(item, v)),
        (Value::Null, v) | (v, Value::Null) => v.is_empty(),
        _ => compare(a, b) == Some(Ordering::Equal),
    }
}

/// `a` holds `b`: text (ignoring case) or a list item.
pub fn contains(a: &Value, b: &Value) -> bool {
    match a {
        Value::Null => false,
        Value::List(items) => items
            .iter()
            .any(|i| equal(i, b) || i.text_key().contains(&b.text_key())),
        v => v.text_key().contains(&b.text_key()),
    }
}

// ---------------------------------------------------------------- syntax

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BinOp {
    Add,
    Sub,
    Mul,
    Div,
    Rem,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    And,
    Or,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Expr {
    Lit(Value),
    /// A property path: `status`, `note.status`, `file.name`, `formula.x`.
    Ref(Vec<String>),
    /// A function; a method call passes its receiver first.
    Call(String, Vec<Expr>),
    Not(Box<Expr>),
    Neg(Box<Expr>),
    Bin(BinOp, Box<Expr>, Box<Expr>),
    List(Vec<Expr>),
}

#[derive(Clone, Debug, PartialEq)]
enum Tok {
    Num(f64),
    Str(String),
    Ident(String),
    Op(&'static str),
}

fn lex(source: &str) -> Result<Vec<Tok>, String> {
    if source.len() > MAX_SOURCE {
        return Err(format!("Longer than {MAX_SOURCE} characters"));
    }
    let chars: Vec<char> = source.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c.is_whitespace() {
            i += 1;
            continue;
        }
        if out.len() >= MAX_NODES * 3 {
            return Err("Too long to work out".into());
        }
        if c.is_ascii_digit() || (c == '.' && chars.get(i + 1).is_some_and(char::is_ascii_digit)) {
            let start = i;
            while i < chars.len() && (chars[i].is_ascii_digit() || chars[i] == '.') {
                i += 1;
            }
            if i < chars.len() && matches!(chars[i], 'e' | 'E') {
                let mut j = i + 1;
                if j < chars.len() && matches!(chars[j], '+' | '-') {
                    j += 1;
                }
                if j < chars.len() && chars[j].is_ascii_digit() {
                    i = j;
                    while i < chars.len() && chars[i].is_ascii_digit() {
                        i += 1;
                    }
                }
            }
            let text: String = chars[start..i].iter().collect();
            let n: f64 = text
                .parse()
                .map_err(|_| format!("{text} is not a number"))?;
            out.push(Tok::Num(n));
            continue;
        }
        if c == '"' || c == '\'' {
            let mut text = String::new();
            i += 1;
            loop {
                let Some(&d) = chars.get(i) else {
                    return Err("A text in quotes is not closed".into());
                };
                i += 1;
                if d == c {
                    break;
                }
                if d == '\\' {
                    let Some(&e) = chars.get(i) else {
                        return Err("A text in quotes is not closed".into());
                    };
                    i += 1;
                    text.push(match e {
                        'n' => '\n',
                        't' => '\t',
                        other => other,
                    });
                } else {
                    text.push(d);
                }
            }
            out.push(Tok::Str(text));
            continue;
        }
        if c.is_alphabetic() || c == '_' || c == '$' {
            let start = i;
            while i < chars.len() && (chars[i].is_alphanumeric() || matches!(chars[i], '_' | '$')) {
                i += 1;
            }
            out.push(Tok::Ident(chars[start..i].iter().collect()));
            continue;
        }
        let two: String = chars[i..chars.len().min(i + 2)].iter().collect();
        let op: &'static str = match two.as_str() {
            "==" => "==",
            "!=" => "!=",
            "<=" => "<=",
            ">=" => ">=",
            "&&" => "&&",
            "||" => "||",
            _ => "",
        };
        if !op.is_empty() {
            out.push(Tok::Op(op));
            i += 2;
            continue;
        }
        let op: &'static str = match c {
            '+' => "+",
            '-' => "-",
            '*' => "*",
            '/' => "/",
            '%' => "%",
            '<' => "<",
            '>' => ">",
            '=' => "==",
            '≠' => "!=",
            '≤' => "<=",
            '≥' => ">=",
            '!' => "!",
            '(' => "(",
            ')' => ")",
            '[' => "[",
            ']' => "]",
            ',' => ",",
            '.' => ".",
            _ => return Err(format!("Unexpected {c}")),
        };
        out.push(Tok::Op(op));
        i += 1;
    }
    Ok(out)
}

struct Parse {
    toks: Vec<Tok>,
    at: usize,
    depth: usize,
    nodes: usize,
}

/// Read an expression.
pub fn parse(source: &str) -> Result<Expr, String> {
    let toks = lex(source)?;
    if toks.is_empty() {
        return Err("Empty".into());
    }
    let mut p = Parse {
        toks,
        at: 0,
        depth: 0,
        nodes: 0,
    };
    let e = p.or()?;
    match p.toks.get(p.at) {
        None => Ok(e),
        Some(t) => Err(format!("Unexpected {}", tok_text(t))),
    }
}

fn tok_text(t: &Tok) -> String {
    match t {
        Tok::Num(n) => number_text(*n),
        Tok::Str(s) => format!("\"{s}\""),
        Tok::Ident(s) => s.clone(),
        Tok::Op(o) => (*o).to_owned(),
    }
}

impl Parse {
    fn peek_op(&self, op: &str) -> bool {
        matches!(self.toks.get(self.at), Some(Tok::Op(o)) if *o == op)
    }
    fn peek_word(&self, word: &str) -> bool {
        matches!(self.toks.get(self.at), Some(Tok::Ident(w)) if w == word)
    }
    fn expect(&mut self, op: &str) -> Result<(), String> {
        if self.peek_op(op) {
            self.at += 1;
            Ok(())
        } else {
            Err(match self.toks.get(self.at) {
                Some(t) => format!("Expected {op} before {}", tok_text(t)),
                None => format!("Expected {op} at the end"),
            })
        }
    }
    fn node(&mut self, e: Expr) -> Result<Expr, String> {
        self.nodes += 1;
        if self.nodes > MAX_NODES {
            return Err("Too long to work out".into());
        }
        Ok(e)
    }
    fn enter(&mut self) -> Result<(), String> {
        self.depth += 1;
        if self.depth > MAX_DEPTH {
            return Err("Nested too deeply".into());
        }
        Ok(())
    }
    fn bin(&mut self, op: BinOp, a: Expr, b: Expr) -> Result<Expr, String> {
        self.node(Expr::Bin(op, Box::new(a), Box::new(b)))
    }
    fn or(&mut self) -> Result<Expr, String> {
        self.enter()?;
        let mut e = self.and()?;
        while self.peek_op("||") || self.peek_word("or") {
            self.at += 1;
            let r = self.and()?;
            e = self.bin(BinOp::Or, e, r)?;
        }
        self.depth -= 1;
        Ok(e)
    }
    fn and(&mut self) -> Result<Expr, String> {
        let mut e = self.not()?;
        while self.peek_op("&&") || self.peek_word("and") {
            self.at += 1;
            let r = self.not()?;
            e = self.bin(BinOp::And, e, r)?;
        }
        Ok(e)
    }
    fn not(&mut self) -> Result<Expr, String> {
        if self.peek_op("!") || self.peek_word("not") {
            self.at += 1;
            self.enter()?;
            let inner = self.not()?;
            self.depth -= 1;
            return self.node(Expr::Not(Box::new(inner)));
        }
        self.cmp()
    }
    fn cmp(&mut self) -> Result<Expr, String> {
        let e = self.add()?;
        let op = match self.toks.get(self.at) {
            Some(Tok::Op("==")) => BinOp::Eq,
            Some(Tok::Op("!=")) => BinOp::Ne,
            Some(Tok::Op("<")) => BinOp::Lt,
            Some(Tok::Op("<=")) => BinOp::Le,
            Some(Tok::Op(">")) => BinOp::Gt,
            Some(Tok::Op(">=")) => BinOp::Ge,
            _ => return Ok(e),
        };
        self.at += 1;
        let r = self.add()?;
        self.bin(op, e, r)
    }
    fn add(&mut self) -> Result<Expr, String> {
        let mut e = self.mul()?;
        loop {
            let op = if self.peek_op("+") {
                BinOp::Add
            } else if self.peek_op("-") {
                BinOp::Sub
            } else {
                return Ok(e);
            };
            self.at += 1;
            let r = self.mul()?;
            e = self.bin(op, e, r)?;
        }
    }
    fn mul(&mut self) -> Result<Expr, String> {
        let mut e = self.unary()?;
        loop {
            let op = if self.peek_op("*") {
                BinOp::Mul
            } else if self.peek_op("/") {
                BinOp::Div
            } else if self.peek_op("%") {
                BinOp::Rem
            } else {
                return Ok(e);
            };
            self.at += 1;
            let r = self.unary()?;
            e = self.bin(op, e, r)?;
        }
    }
    fn unary(&mut self) -> Result<Expr, String> {
        if self.peek_op("-") {
            self.at += 1;
            self.enter()?;
            let inner = self.unary()?;
            self.depth -= 1;
            return self.node(Expr::Neg(Box::new(inner)));
        }
        if self.peek_op("!") {
            self.at += 1;
            self.enter()?;
            let inner = self.unary()?;
            self.depth -= 1;
            return self.node(Expr::Not(Box::new(inner)));
        }
        self.postfix()
    }
    fn args(&mut self) -> Result<Vec<Expr>, String> {
        self.expect("(")?;
        let mut args = Vec::new();
        if self.peek_op(")") {
            self.at += 1;
            return Ok(args);
        }
        loop {
            args.push(self.or()?);
            if self.peek_op(",") {
                self.at += 1;
                continue;
            }
            self.expect(")")?;
            return Ok(args);
        }
    }
    fn postfix(&mut self) -> Result<Expr, String> {
        let mut e = self.primary()?;
        loop {
            if self.peek_op(".") {
                self.at += 1;
                let Some(Tok::Ident(name)) = self.toks.get(self.at).cloned() else {
                    return Err("Expected a name after .".into());
                };
                self.at += 1;
                if self.peek_op("(") {
                    let mut args = vec![e];
                    args.extend(self.args()?);
                    e = self.node(Expr::Call(name, args))?;
                } else {
                    e = match e {
                        Expr::Ref(mut path) => {
                            path.push(name);
                            Expr::Ref(path)
                        }
                        other => self.node(Expr::Call(name, vec![other]))?,
                    };
                }
            } else if self.peek_op("[") {
                // `note["a name"]`: a property whose name is not a word.
                self.at += 1;
                let Some(Tok::Str(name)) = self.toks.get(self.at).cloned() else {
                    return Err("Only [\"a name\"] may follow a property".into());
                };
                self.at += 1;
                self.expect("]")?;
                e = match e {
                    Expr::Ref(mut path) => {
                        path.push(name);
                        Expr::Ref(path)
                    }
                    _ => return Err("Only [\"a name\"] may follow a property".into()),
                };
            } else {
                return Ok(e);
            }
        }
    }
    fn primary(&mut self) -> Result<Expr, String> {
        let Some(t) = self.toks.get(self.at).cloned() else {
            return Err("Ends too early".into());
        };
        self.at += 1;
        let e = match t {
            Tok::Num(n) => Expr::Lit(Value::Num(n)),
            Tok::Str(s) => Expr::Lit(Value::Text(s)),
            Tok::Ident(w) => match w.as_str() {
                "true" => Expr::Lit(Value::Bool(true)),
                "false" => Expr::Lit(Value::Bool(false)),
                "null" => Expr::Lit(Value::Null),
                "and" | "or" | "not" => return Err(format!("Unexpected {w}")),
                _ if self.peek_op("(") => {
                    let args = self.args()?;
                    Expr::Call(w, args)
                }
                _ => Expr::Ref(vec![w]),
            },
            Tok::Op("(") => {
                self.enter()?;
                let e = self.or()?;
                self.depth -= 1;
                self.expect(")")?;
                return Ok(e);
            }
            Tok::Op("[") => {
                let mut items = Vec::new();
                if !self.peek_op("]") {
                    loop {
                        items.push(self.or()?);
                        if self.peek_op(",") {
                            self.at += 1;
                            continue;
                        }
                        break;
                    }
                }
                self.expect("]")?;
                Expr::List(items)
            }
            other => return Err(format!("Unexpected {}", tok_text(&other))),
        };
        self.node(e)
    }
}

/// Write an expression back as source (for filters built in the app).
pub fn quote(text: &str) -> String {
    let mut out = String::from("\"");
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

// ---------------------------------------------------------------- evaluation

/// What a row offers the evaluator.
pub trait Record {
    /// A front-matter property's text, when the note has it.
    fn property(&self, name: &str) -> Option<String>;
    /// A file field: name, basename, path, folder, ext, title, tags, links.
    fn file(&self, field: &str) -> Option<Value>;
    fn has_tag(&self, tag: &str) -> bool;
    fn in_folder(&self, folder: &str) -> bool;
    fn links_to(&self, target: &str) -> bool;
}

/// A base's formulas, read once.
#[derive(Clone, Debug, Default)]
pub struct Formulas {
    items: HashMap<String, Result<Expr, String>>,
}
impl Formulas {
    pub fn compile(formulas: &[(String, String)]) -> Self {
        Formulas {
            items: formulas
                .iter()
                .map(|(name, source)| (name.clone(), parse(source)))
                .collect(),
        }
    }
    pub fn get(&self, name: &str) -> Option<&Result<Expr, String>> {
        self.items.get(name)
    }
}

/// Evaluation of one row: its record, the formulas, the clock, and the
/// bounds (steps, formula nesting, formula results already worked out).
pub struct Env<'a> {
    pub record: &'a dyn Record,
    pub formulas: &'a Formulas,
    pub now: When,
    steps: Cell<usize>,
    stack: RefCell<Vec<String>>,
    memo: RefCell<HashMap<String, Outcome>>,
}

impl<'a> Env<'a> {
    pub fn new(record: &'a dyn Record, formulas: &'a Formulas, now: When) -> Self {
        Env {
            record,
            formulas,
            now,
            steps: Cell::new(0),
            stack: RefCell::new(Vec::new()),
            memo: RefCell::new(HashMap::new()),
        }
    }

    /// Evaluation steps taken so far.
    pub fn used(&self) -> usize {
        self.steps.get()
    }

    fn step(&self) -> Result<(), String> {
        let n = self.steps.get() + 1;
        self.steps.set(n);
        if n > MAX_STEPS {
            return Err("Too much work for one cell".into());
        }
        Ok(())
    }

    /// A formula's value for this row.
    pub fn formula(&self, name: &str) -> Outcome {
        if let Some(v) = self.memo.borrow().get(name) {
            return v.clone();
        }
        if self.stack.borrow().iter().any(|n| n == name) {
            return Err(format!("{name} refers to itself"));
        }
        if self.stack.borrow().len() >= MAX_FORMULA_DEPTH {
            return Err("Formulas refer to each other too deeply".into());
        }
        let expr = match self.formulas.get(name) {
            None => return Err(format!("No formula called {name}")),
            Some(Err(e)) => return Err(e.clone()),
            Some(Ok(e)) => e,
        };
        self.stack.borrow_mut().push(name.to_owned());
        let value = self.eval(expr);
        self.stack.borrow_mut().pop();
        self.memo
            .borrow_mut()
            .insert(name.to_owned(), value.clone());
        value
    }

    /// The value of a property path, as a column shows it.
    pub fn path(&self, path: &[String]) -> Outcome {
        let (base, rest): (Value, &[String]) = match path.first().map(String::as_str) {
            None => return Ok(Value::Null),
            Some("file") => match path.get(1) {
                None => (Value::File, &[]),
                Some(field) => (
                    self.record
                        .file(field)
                        .ok_or_else(|| format!("Unknown file field {field}"))?,
                    &path[2..],
                ),
            },
            Some("formula") => match path.get(1) {
                None => return Err("Name the formula: formula.name".into()),
                Some(name) => (self.formula(name)?, &path[2..]),
            },
            Some("note") if path.len() > 1 => (self.property(&path[1]), &path[2..]),
            Some(name) => (self.property(name), &path[1..]),
        };
        let mut v = base;
        for field in rest {
            v = self.call(field, vec![v])?;
        }
        Ok(v)
    }

    fn property(&self, name: &str) -> Value {
        self.record
            .property(name)
            .map_or(Value::Null, |t| Value::from_text(&t))
    }

    pub fn eval(&self, e: &Expr) -> Outcome {
        self.step()?;
        match e {
            Expr::Lit(v) => Ok(v.clone()),
            Expr::Ref(path) => self.path(path),
            Expr::List(items) => {
                if items.len() > MAX_LIST {
                    return Err("List too long".into());
                }
                Ok(Value::List(
                    items
                        .iter()
                        .map(|i| self.eval(i))
                        .collect::<Result<_, _>>()?,
                ))
            }
            Expr::Not(inner) => Ok(Value::Bool(!self.eval(inner)?.truthy())),
            Expr::Neg(inner) => match self.eval(inner)? {
                Value::Null => Ok(Value::Null),
                v => v
                    .as_num()
                    .map(|n| Value::Num(-n))
                    .ok_or_else(|| format!("Cannot negate {}", v.display())),
            },
            Expr::Bin(BinOp::And, a, b) => Ok(Value::Bool(
                self.eval(a)?.truthy() && self.eval(b)?.truthy(),
            )),
            Expr::Bin(BinOp::Or, a, b) => Ok(Value::Bool(
                self.eval(a)?.truthy() || self.eval(b)?.truthy(),
            )),
            Expr::Bin(op, a, b) => {
                let (a, b) = (self.eval(a)?, self.eval(b)?);
                binary(*op, a, b)
            }
            Expr::Call(name, args) if name == "if" => {
                if !(2..=3).contains(&args.len()) {
                    return Err("if takes a condition, a value, and optionally another".into());
                }
                if self.eval(&args[0])?.truthy() {
                    self.eval(&args[1])
                } else {
                    args.get(2).map_or(Ok(Value::Null), |e| self.eval(e))
                }
            }
            Expr::Call(name, args) => {
                if args.len() > 16 {
                    return Err(format!("Too many values for {name}"));
                }
                let values = args
                    .iter()
                    .map(|a| self.eval(a))
                    .collect::<Result<_, _>>()?;
                self.call(name, values)
            }
        }
    }

    fn call(&self, name: &str, args: Vec<Value>) -> Outcome {
        self.step()?;
        let arity = |n: std::ops::RangeInclusive<usize>| -> Result<(), String> {
            if n.contains(&args.len()) {
                Ok(())
            } else if n.start() == n.end() {
                Err(format!("{name} takes {} value(s)", n.start()))
            } else {
                Err(format!("{name} takes {} to {} values", n.start(), n.end()))
            }
        };
        let text = |v: &Value| v.display();
        let arg = |i: usize| args.get(i).cloned().unwrap_or(Value::Null);
        let file_only = || -> Result<(), String> {
            match args.first() {
                Some(Value::File) => Ok(()),
                _ => Err(format!("Use {name} on file, as file.{name}(…)")),
            }
        };
        let out = match name {
            "len" | "length" => {
                arity(1..=1)?;
                match &args[0] {
                    Value::Null => Value::Num(0.0),
                    Value::List(l) => Value::Num(l.len() as f64),
                    v => Value::Num(text(v).chars().count() as f64),
                }
            }
            "lower" | "upper" | "trim" => {
                arity(1..=1)?;
                if args[0] == Value::Null {
                    return Ok(Value::Null);
                }
                let t = text(&args[0]);
                Value::Text(match name {
                    "lower" => t.to_lowercase(),
                    "upper" => t.to_uppercase(),
                    _ => t.trim().to_owned(),
                })
            }
            "round" | "floor" | "ceil" | "abs" => {
                arity(if name == "round" { 1..=2 } else { 1..=1 })?;
                if args[0] == Value::Null {
                    return Ok(Value::Null);
                }
                let n = args[0]
                    .as_num()
                    .ok_or_else(|| format!("{name} needs a number, not {}", text(&args[0])))?;
                match name {
                    "round" => {
                        let digits = match args.get(1) {
                            None => 0.0,
                            Some(d) => d
                                .as_num()
                                .filter(|d| (0.0..=10.0).contains(d))
                                .ok_or("round's digits must be 0 to 10")?,
                        };
                        let scale = 10f64.powi(digits as i32);
                        Value::Num((n * scale).round() / scale)
                    }
                    "floor" => Value::Num(n.floor()),
                    "ceil" => Value::Num(n.ceil()),
                    _ => Value::Num(n.abs()),
                }
            }
            "toFixed" => {
                arity(1..=2)?;
                if args[0] == Value::Null {
                    return Ok(Value::Null);
                }
                let n = args[0].as_num().ok_or("toFixed needs a number")?;
                let d = args
                    .get(1)
                    .map_or(Some(0.0), Value::as_num)
                    .filter(|d| (0.0..=10.0).contains(d))
                    .ok_or("toFixed's digits must be 0 to 10")?;
                Value::Text(format!("{n:.*}", d as usize))
            }
            "min" | "max" => {
                let mut items: Vec<Value> = Vec::new();
                for a in &args {
                    match a {
                        Value::List(l) => items.extend(l.iter().cloned()),
                        Value::Null => {}
                        v => items.push(v.clone()),
                    }
                }
                let mut best: Option<Value> = None;
                for v in items {
                    best = Some(match best {
                        None => v,
                        Some(b) => {
                            let order = compare(&v, &b)
                                .ok_or_else(|| format!("{name} cannot compare these values"))?;
                            let take = if name == "min" {
                                order == Ordering::Less
                            } else {
                                order == Ordering::Greater
                            };
                            if take {
                                v
                            } else {
                                b
                            }
                        }
                    });
                }
                best.unwrap_or(Value::Null)
            }
            "number" => {
                arity(1..=1)?;
                match &args[0] {
                    Value::Null => Value::Null,
                    Value::Date(w) => Value::Num(w.as_days()),
                    v => Value::Num(
                        v.as_num()
                            .ok_or_else(|| format!("{} is not a number", text(v)))?,
                    ),
                }
            }
            "text" | "string" | "toString" => {
                arity(1..=1)?;
                Value::Text(text(&args[0]))
            }
            "today" => {
                arity(0..=0)?;
                Value::Date(When {
                    days: self.now.days,
                    minutes: None,
                })
            }
            "now" => {
                arity(0..=0)?;
                Value::Date(self.now)
            }
            "date" => {
                arity(1..=1)?;
                match &args[0] {
                    Value::Null => Value::Null,
                    v => Value::Date(
                        v.as_when()
                            .ok_or_else(|| format!("{} is not a date (YYYY-MM-DD)", text(v)))?,
                    ),
                }
            }
            "days" => {
                arity(2..=2)?;
                if args.iter().any(|a| *a == Value::Null) {
                    return Ok(Value::Null);
                }
                let (from, to) = (
                    args[0]
                        .as_when()
                        .ok_or_else(|| format!("{} is not a date", text(&args[0])))?,
                    args[1]
                        .as_when()
                        .ok_or_else(|| format!("{} is not a date", text(&args[1])))?,
                );
                Value::Num(to.as_days() - from.as_days())
            }
            "year" | "month" | "day" => {
                arity(1..=1)?;
                if args[0] == Value::Null {
                    return Ok(Value::Null);
                }
                let w = args[0]
                    .as_when()
                    .ok_or_else(|| format!("{} is not a date", text(&args[0])))?;
                let (y, m, d) = civil_from_days(w.days);
                Value::Num(match name {
                    "year" => y as f64,
                    "month" => f64::from(m),
                    _ => f64::from(d),
                })
            }
            "contains" | "startsWith" | "endsWith" => {
                arity(2..=2)?;
                let found = match name {
                    "contains" => contains(&args[0], &args[1]),
                    "startsWith" => args[0].text_key().starts_with(&args[1].text_key()),
                    _ => args[0].text_key().ends_with(&args[1].text_key()),
                };
                Value::Bool(found && args[0] != Value::Null)
            }
            "isEmpty" => {
                arity(1..=1)?;
                Value::Bool(args[0].is_empty())
            }
            "replace" => {
                arity(3..=3)?;
                if args[0] == Value::Null {
                    return Ok(Value::Null);
                }
                let from = text(&args[1]);
                if from.is_empty() {
                    return Err("replace needs something to replace".into());
                }
                Value::Text(text(&args[0]).replace(&from, &text(&args[2])))
            }
            "link" => {
                arity(1..=2)?;
                match &args[0] {
                    Value::Null => Value::Null,
                    Value::File => self
                        .record
                        .file("link")
                        .ok_or("This row has no file to link")?,
                    v => Value::Link {
                        target: match v {
                            Value::Link { target, .. } => target.clone(),
                            v => text(v),
                        },
                        label: args.get(1).map(text).filter(|l| !l.is_empty()),
                    },
                }
            }
            "list" => {
                if args.len() > MAX_LIST {
                    return Err("List too long".into());
                }
                Value::List(args.clone())
            }
            "join" => {
                arity(1..=2)?;
                let sep = args.get(1).map_or(", ".to_owned(), text);
                match &args[0] {
                    Value::List(l) => {
                        Value::Text(l.iter().map(Value::display).collect::<Vec<_>>().join(&sep))
                    }
                    v => Value::Text(text(v)),
                }
            }
            "prop" => {
                arity(1..=1)?;
                self.property(&text(&args[0]))
            }
            "hasTag" => {
                file_only()?;
                if args.len() < 2 {
                    return Err("hasTag needs a tag".into());
                }
                Value::Bool(
                    args[1..]
                        .iter()
                        .any(|t| self.record.has_tag(text(t).trim_start_matches('#'))),
                )
            }
            "inFolder" => {
                file_only()?;
                arity(2..=2)?;
                Value::Bool(self.record.in_folder(&text(&args[1])))
            }
            "hasLink" | "linksTo" => {
                file_only()?;
                arity(2..=2)?;
                let target = match &args[1] {
                    Value::Link { target, .. } => target.clone(),
                    v => text(v),
                };
                Value::Bool(self.record.links_to(&target))
            }
            _ => {
                let _ = arg;
                return Err(format!("Unknown function {name}"));
            }
        };
        bounded(out)
    }
}

fn bounded(v: Value) -> Outcome {
    match &v {
        Value::Text(t) if t.len() > MAX_TEXT => Err("Text too long".into()),
        Value::List(l) if l.len() > MAX_LIST => Err("List too long".into()),
        Value::Num(n) if !n.is_finite() => Err("Not a number".into()),
        _ => Ok(v),
    }
}

fn binary(op: BinOp, a: Value, b: Value) -> Outcome {
    use BinOp::*;
    let cmp = |want: fn(Ordering) -> bool| -> Outcome {
        Ok(Value::Bool(compare(&a, &b).is_some_and(want)))
    };
    match op {
        Eq => return Ok(Value::Bool(equal(&a, &b))),
        Ne => return Ok(Value::Bool(!equal(&a, &b))),
        Lt => return cmp(|o| o == Ordering::Less),
        Le => return cmp(|o| o != Ordering::Greater),
        Gt => return cmp(|o| o == Ordering::Greater),
        Ge => return cmp(|o| o != Ordering::Less),
        And | Or => unreachable!("evaluated lazily"),
        _ => {}
    }
    if a == Value::Null || b == Value::Null {
        // A missing value leaves the result blank, not an error.
        return Ok(Value::Null);
    }
    let out = match (op, &a, &b) {
        (Add, Value::List(x), Value::List(y)) => Value::List(x.iter().chain(y).cloned().collect()),
        (Add, Value::Date(w), n) | (Add, n, Value::Date(w)) if n.as_num().is_some() => {
            shift(*w, n.as_num().unwrap_or(0.0))?
        }
        (Sub, Value::Date(x), Value::Date(y)) => Value::Num(x.as_days() - y.as_days()),
        (Sub, Value::Date(w), n) if n.as_num().is_some() => shift(*w, -n.as_num().unwrap_or(0.0))?,
        (Sub, Value::Date(x), t) | (Sub, t, Value::Date(x)) if t.as_when().is_some() => {
            let y = t.as_when().unwrap_or(*x);
            let d = x.as_days() - y.as_days();
            Value::Num(if matches!(a, Value::Date(_)) { d } else { -d })
        }
        _ => match (a.as_num(), b.as_num()) {
            (Some(x), Some(y)) => Value::Num(match op {
                Add => x + y,
                Sub => x - y,
                Mul => x * y,
                Div if y == 0.0 => return Err("Division by zero".into()),
                Div => x / y,
                Rem if y == 0.0 => return Err("Division by zero".into()),
                Rem => x % y,
                _ => unreachable!(),
            }),
            _ if op == Add => Value::Text(format!("{}{}", a.display(), b.display())),
            _ => {
                return Err(format!(
                    "Cannot work out {} {} {}",
                    a.display(),
                    match op {
                        Sub => "-",
                        Mul => "*",
                        Div => "/",
                        _ => "%",
                    },
                    b.display()
                ))
            }
        },
    };
    bounded(out)
}

fn shift(w: When, days: f64) -> Outcome {
    if days.abs() > 3_650_000.0 {
        return Err("Date out of range".into());
    }
    let whole = days.trunc() as i64;
    Ok(Value::Date(When {
        days: w.days + whole,
        minutes: w.minutes,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Row {
        props: Vec<(&'static str, &'static str)>,
        tags: Vec<&'static str>,
        path: &'static str,
    }
    impl Record for Row {
        fn property(&self, name: &str) -> Option<String> {
            self.props
                .iter()
                .find(|(k, _)| *k == name)
                .map(|(_, v)| (*v).to_owned())
        }
        fn file(&self, field: &str) -> Option<Value> {
            let name = self.path.rsplit('/').next().unwrap();
            Some(match field {
                "name" => Value::Text(name.into()),
                "basename" => Value::Text(name.trim_end_matches(".md").into()),
                "path" => Value::Text(self.path.into()),
                "link" => Value::Link {
                    target: self.path.into(),
                    label: None,
                },
                _ => return None,
            })
        }
        fn has_tag(&self, tag: &str) -> bool {
            self.tags.iter().any(|t| *t == tag)
        }
        fn in_folder(&self, folder: &str) -> bool {
            self.path.starts_with(&format!("{folder}/"))
        }
        fn links_to(&self, target: &str) -> bool {
            target == "Plan"
        }
    }

    fn row() -> Row {
        Row {
            props: vec![
                ("price", "12.5"),
                ("qty", "4"),
                ("status", "In progress"),
                ("due", "2027-01-15"),
                ("start", "2027-01-01"),
                ("empty", ""),
            ],
            tags: vec!["book"],
            path: "Reading/Dune.md",
        }
    }
    const NOW: When = When {
        days: 20_821, // 2027-01-03
        minutes: Some(9 * 60),
    };

    fn eval_with(source: &str, formulas: &[(&str, &str)]) -> Outcome {
        let r = row();
        let f = Formulas::compile(
            &formulas
                .iter()
                .map(|(a, b)| ((*a).to_owned(), (*b).to_owned()))
                .collect::<Vec<_>>(),
        );
        let env = Env::new(&r, &f, NOW);
        env.eval(&parse(source)?)
    }
    fn eval(source: &str) -> String {
        match eval_with(source, &[]) {
            Ok(v) => v.display(),
            Err(e) => format!("error: {e}"),
        }
    }

    #[test]
    fn formulas_compute_numbers_text_dates_and_links() {
        assert_eq!(days_from_civil(1970, 1, 1), 0);
        assert_eq!(days_from_civil(2027, 1, 3), NOW.days);
        assert_eq!(civil_from_days(NOW.days), (2027, 1, 3));
        for (source, want) in [
            ("price * qty", "50"),
            ("price * qty + 1 - 2 / 4", "50.5"),
            ("-(qty - 10) % 4", "2"),
            ("round(price / 3, 2)", "4.17"),
            ("round(price)", "13"),
            ("(price / 3).toFixed(1)", "4.2"),
            ("len(status)", "11"),
            ("status.length", "11"),
            ("lower(status)", "in progress"),
            ("status.upper()", "IN PROGRESS"),
            ("\"Total: \" + price * qty", "Total: 50"),
            ("if(qty > 3, \"many\", \"few\")", "many"),
            ("if(qty > 9, \"many\")", ""),
            ("qty >= 4 and not (price < 10)", "true"),
            ("qty == 4 && status != \"done\"", "true"),
            ("status == \"in progress\"", "true"),
            ("today()", "2027-01-03"),
            ("now()", "2027-01-03 09:00"),
            ("days(start, due)", "14"),
            ("date(due) - today()", "12"),
            ("due - start", "14"),
            ("today() + 7", "2027-01-10"),
            ("year(due) * 100 + month(due)", "202701"),
            ("due > today()", "true"),
            ("due < \"2027-01-20\"", "true"),
            ("file.name", "Dune.md"),
            ("file.basename.upper()", "DUNE"),
            ("link(file.basename, \"Read it\")", "Read it"),
            ("link(file)", "Reading/Dune.md"),
            ("file.hasTag(\"book\")", "true"),
            ("file.hasTag(\"film\", \"#book\")", "true"),
            ("file.inFolder(\"Reading\")", "true"),
            ("file.hasLink(\"Plan\")", "true"),
            ("file.name.contains(\"dune\")", "true"),
            ("empty.isEmpty() and missing.isEmpty()", "true"),
            ("missing * 2", ""),
            ("max(price, qty, 3)", "12.5"),
            ("min([4, 2, 9])", "2"),
            ("note[\"status\"]", "In progress"),
            ("prop(\"qty\") ≥ 4", "true"),
            ("[1, 2] + [3]", "1, 2, 3"),
            ("replace(status, \" \", \"-\")", "In-progress"),
            ("startsWith(status, \"in\")", "true"),
        ] {
            assert_eq!(eval(source), want, "{source}");
        }
        // Formulas use each other.
        let out = eval_with(
            "formula.total * 2",
            &[
                ("total", "price * qty"),
                ("label", "formula.total + \" in all\""),
            ],
        )
        .unwrap();
        assert_eq!(out, Value::Num(100.0));
    }

    #[test]
    fn errors_are_values_and_work_is_bounded() {
        for (source, want) in [
            ("price / 0", "Division by zero"),
            ("nope(1)", "Unknown function nope"),
            ("round(price, 99)", "round's digits"),
            ("status * 2", "Cannot work out"),
            ("date(\"soon\")", "not a date"),
            ("file.size", "Unknown file field size"),
            ("formula.ghost", "No formula called ghost"),
            ("hasTag(\"x\")", "Use hasTag on file"),
            ("if(true)", "if takes"),
        ] {
            let got = eval(source);
            assert!(
                got.starts_with("error: ") && got.contains(want),
                "{source}: {got}"
            );
        }
        for bad in [
            "", "1 +", "(1", "\"open", "1 2", "a.(b)", "f(,)", "x[1]", "@", "and",
        ] {
            assert!(parse(bad).is_err(), "{bad:?} should not parse");
        }
        // Bounds: length, depth, size, cycles, long text.
        assert!(parse(&"1+".repeat(MAX_SOURCE))
            .unwrap_err()
            .contains("Longer"));
        assert!(parse(&format!("{}1{}", "(".repeat(60), ")".repeat(60)))
            .unwrap_err()
            .contains("deeply"));
        assert!(parse(&vec!["1"; 300].join("+"))
            .unwrap_err()
            .contains("Too long"));
        let cycle = eval_with("formula.a", &[("a", "formula.b + 1"), ("b", "formula.a")]);
        assert!(cycle.unwrap_err().contains("refers to itself"));
        let chain: Vec<(String, String)> = (0..12)
            .map(|i| (format!("f{i}"), format!("formula.f{} + 1", i + 1)))
            .collect();
        let chain: Vec<(&str, &str)> = chain
            .iter()
            .map(|(a, b)| (a.as_str(), b.as_str()))
            .collect();
        assert!(eval_with("formula.f0", &chain)
            .unwrap_err()
            .contains("too deeply"));
        let long = eval_with("f + f + f + f + f + f + f + f", &[]);
        assert_eq!(long.unwrap(), Value::Null);
        let mut grow = String::from("status");
        for _ in 0..12 {
            grow = format!("({grow}) + ({grow})");
            if grow.len() > MAX_SOURCE {
                break;
            }
        }
        // Either refused as too long to read, or too long a text: never a hang.
        let r = eval_with(&grow, &[]);
        assert!(r.is_err() || r.unwrap().display().len() <= MAX_TEXT);
        let doubling: Vec<(String, String)> = (0..8)
            .map(|i| {
                (
                    format!("d{i}"),
                    format!("formula.d{} + formula.d{}", i + 1, i + 1),
                )
            })
            .chain([(
                "d8".to_owned(),
                "status + status + status + status".to_owned(),
            )])
            .collect();
        let doubling: Vec<(&str, &str)> = doubling
            .iter()
            .map(|(a, b)| (a.as_str(), b.as_str()))
            .collect();
        assert!(eval_with("formula.d0", &doubling).is_err());
    }

    #[test]
    fn values_compare_as_numbers_and_dates() {
        let v = Value::from_text;
        assert_eq!(v("10"), Value::Num(10.0));
        assert_eq!(v(" "), Value::Null);
        assert!(matches!(v("2027-01-02"), Value::Date(_)));
        assert!(matches!(
            v("2027-01-02T10:30"),
            Value::Date(When {
                minutes: Some(630),
                ..
            })
        ));
        assert_eq!(v("true"), Value::Bool(true));
        assert_eq!(v("1e999"), Value::Text("1e999".into()));
        assert_eq!(compare(&v("9"), &v("10")), Some(Ordering::Less));
        assert_eq!(
            compare(&Value::Text("9".into()), &Value::Text("10".into())),
            Some(Ordering::Less)
        );
        assert_eq!(
            compare(&v("2026-12-31"), &Value::Text("2027-01-01".into())),
            Some(Ordering::Less)
        );
        assert_eq!(compare(&v("Apple"), &v("banana")), Some(Ordering::Less));
        assert!(equal(&v("Done"), &v("done")));
        assert!(equal(&Value::List(vec![v("a"), v("b")]), &v("b")));
        assert!(contains(&v("Hello world"), &v("WORLD")));
        assert_eq!(compare(&Value::Null, &v("1")), None);
        assert_eq!(number_text(0.1 + 0.2), "0.3");
        assert_eq!(number_text(-3.0), "-3");
    }
}
