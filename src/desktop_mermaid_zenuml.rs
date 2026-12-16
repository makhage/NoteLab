//! ZenUML (`zenuml`; mm-flows slice): its code-like sequence syntax read
//! and lowered into the sequence diagram model, so the sequence layout
//! draws it. Participants with annotators (`@Actor`, `@Boundary`,
//! `@Control`, `@Entity`, `@Database`, `@Queue`, others as a neutral glyph
//! with the annotator's name), aliases, `group` boxes, `@Starter`; sync
//! calls `A.method(args)` with nested `{ }` blocks (the callee's activation),
//! explicit callers `A->B.m()`, async messages `A->B: text`, creation
//! `new A(args)`, replies from assignments (`x = A.m()`, typed or not),
//! `return` and `@return`/`@reply`; `if`/`else if`/`else`, `while`, `for`,
//! `forEach`, `loop`, `opt`, `par`, `critical`, `section`,
//! `try`/`catch`/`finally`; `//` comments drawn as notes above what follows;
//! and `title`.
//!
//! The sequence module is not changed: after its layout, the stick figures
//! drawn for annotated participants are swapped for their glyphs, and a
//! hidden starter's head and lifeline are taken away (its messages start
//! at a dot, as a UML found message does).
use super::egui::{pos2, Pos2, Rect};
use super::sequence::{Event, Frame, Item, PBox, Sequence};
use super::{
    clean_label, fail, layout_sequence, quote, BoxKind, ParseError, Placed, PlacedShape,
    PlacedText, ShapeKind, Tone, Vec2, MAX_DEPTH, MAX_ITEMS, MAX_PARTICIPANTS,
};
use std::collections::HashMap;

/// An annotator's drawing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Glyph {
    Actor,
    Boundary,
    Control,
    Entity,
    Database,
    Queue,
    Collections,
    /// Any other annotator: a neutral glyph with its name.
    Other,
}
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ZenUml {
    pub seq: Sequence,
    /// Each participant's annotator, with its name.
    pub glyphs: Vec<Option<(Glyph, String)>>,
    /// Each participant's colour (`A #FFEBE6`).
    pub colors: Vec<Option<[u8; 3]>>,
    /// Whether participant 0 is the hidden starter.
    pub starter: bool,
}
impl ZenUml {
    pub(crate) fn messages(&self) -> usize {
        self.seq
            .items
            .iter()
            .filter(|i| matches!(i, Item::Message { .. }))
            .count()
    }
    pub(crate) fn participants(&self) -> usize {
        self.seq.participants.len() - usize::from(self.starter)
    }
    pub(crate) fn summary(&self) -> String {
        let n = |count: usize, one: &str, many: &str| {
            format!("{count} {}", if count == 1 { one } else { many })
        };
        format!(
            "ZenUML sequence diagram with {} and {}",
            n(self.participants(), "participant", "participants"),
            n(self.messages(), "message", "messages")
        )
    }
}

// ---------------------------------------------------------------- tokens

#[derive(Clone, Debug, PartialEq)]
enum Tok {
    Text(usize, String),
    Open(usize),
    Close(usize),
    Comment(usize, String),
}

fn tokens(lines: &[(usize, &str)]) -> Vec<Tok> {
    let mut out = Vec::new();
    for &(no, line) in lines {
        if out.len() > 8 * MAX_ITEMS {
            break;
        }
        let t = line.trim();
        if let Some(c) = t.strip_prefix("//") {
            out.push(Tok::Comment(no, c.trim().to_owned()));
            continue;
        }
        let mut text = String::new();
        let (mut quote, mut depth) = (false, 0i32);
        let mut chars = t.chars().peekable();
        let flush = |text: &mut String, out: &mut Vec<Tok>| {
            let s = text.trim();
            if !s.is_empty() {
                out.push(Tok::Text(no, s.to_owned()));
            }
            text.clear();
        };
        while let Some(c) = chars.next() {
            match c {
                '"' => {
                    quote = !quote;
                    text.push(c);
                }
                '(' if !quote => {
                    depth += 1;
                    text.push(c);
                }
                ')' if !quote => {
                    depth -= 1;
                    text.push(c);
                }
                '{' if !quote && depth <= 0 => {
                    flush(&mut text, &mut out);
                    out.push(Tok::Open(no));
                }
                '}' if !quote && depth <= 0 => {
                    flush(&mut text, &mut out);
                    out.push(Tok::Close(no));
                }
                ';' if !quote && depth <= 0 => flush(&mut text, &mut out),
                '/' if !quote && depth <= 0 && chars.peek() == Some(&'/') => break,
                _ => text.push(c),
            }
        }
        flush(&mut text, &mut out);
    }
    out
}

// ---------------------------------------------------------------- parsing

#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    Sync,
    Async,
    Reply,
    Create,
}
#[derive(Clone, Debug, PartialEq)]
enum Ev {
    /// `None` is the starter.
    Msg {
        from: Option<usize>,
        to: Option<usize>,
        text: String,
        kind: Kind,
    },
    Open(usize),
    Section(usize, String),
    Close(usize),
    Act(usize),
    Deact(usize),
    Comment(String),
    /// `ref(Name, A, B)`: a reference frame over the participants.
    Ref(Vec<Option<usize>>, String),
}
#[derive(Clone, Copy, Debug, PartialEq)]
enum Fk {
    If,
    Try,
    Other,
}
#[derive(Clone, Debug)]
enum Block {
    Call {
        callee: usize,
        caller: Option<usize>,
        assign: Option<String>,
        returned: bool,
    },
    Frame(usize, Fk),
    Group(usize),
    /// A block past the participant limit: read, not drawn.
    Skip,
}

struct Z {
    ids: Vec<String>,
    labels: Vec<String>,
    glyphs: Vec<Option<(Glyph, String)>>,
    colors: Vec<Option<[u8; 3]>>,
    index: HashMap<String, usize>,
    events: Vec<Ev>,
    frames: Vec<Frame>,
    groups: Vec<PBox>,
    title: Option<String>,
    starter: Option<usize>,
    stack: Vec<(Block, usize)>,
    /// `@return` (or `@reply`) on a line of its own: the next async
    /// message is a reply.
    reply_next: bool,
}

fn glyph_of(name: &str) -> Glyph {
    match name.to_ascii_lowercase().as_str() {
        "actor" => Glyph::Actor,
        "boundary" => Glyph::Boundary,
        "control" => Glyph::Control,
        "entity" => Glyph::Entity,
        "database" | "db" => Glyph::Database,
        "queue" | "sqs" => Glyph::Queue,
        "collections" | "collection" => Glyph::Collections,
        _ => Glyph::Other,
    }
}

/// A participant name at the start of `s` (`Name` or `"Quoted name"`) and
/// the rest.
fn name(s: &str) -> Option<(String, &str)> {
    let s = s.trim_start();
    if let Some(rest) = s.strip_prefix('"') {
        let end = rest.find('"')?;
        let n = rest[..end].trim();
        return (!n.is_empty()).then(|| (n.to_owned(), &rest[end + 1..]));
    }
    let end = s
        .char_indices()
        .find(|(_, c)| !(c.is_alphanumeric() || *c == '_' || *c == '$'))
        .map_or(s.len(), |(i, _)| i);
    (end > 0).then(|| (s[..end].to_owned(), &s[end..]))
}

/// The text inside the parentheses that open `s` (balanced), and the rest.
fn parens(s: &str) -> Option<(&str, &str)> {
    let s = s.trim_start();
    if !s.starts_with('(') {
        return None;
    }
    let mut depth = 0;
    let mut quote = false;
    for (i, c) in s.char_indices() {
        match c {
            '"' => quote = !quote,
            '(' if !quote => depth += 1,
            ')' if !quote => {
                depth -= 1;
                if depth == 0 {
                    return Some((&s[1..i], &s[i + 1..]));
                }
            }
            _ => {}
        }
    }
    None
}

/// Where `pat` first occurs outside quotes and parentheses.
fn find_top(s: &str, pat: &str) -> Option<usize> {
    let (mut quote, mut depth) = (false, 0i32);
    for (i, c) in s.char_indices() {
        match c {
            '"' => quote = !quote,
            '(' if !quote => depth += 1,
            ')' if !quote => depth -= 1,
            _ if !quote && depth == 0 && s[i..].starts_with(pat) => return Some(i),
            _ => {}
        }
    }
    None
}

/// A call's parts: `Callee.method(args)` (after an optional caller).
struct Call {
    caller: Option<String>,
    callee: String,
    text: String,
}

fn call(s: &str) -> Option<Call> {
    let s = s.trim();
    let (caller, rest) = match find_top(s, "->") {
        Some(i) => {
            let (c, tail) = name(&s[..i])?;
            if !tail.trim().is_empty() {
                return None;
            }
            (Some(c), &s[i + 2..])
        }
        None => (None, s),
    };
    let (callee, rest) = name(rest)?;
    let rest = rest.trim_start().strip_prefix('.')?;
    let (method, rest) = name(rest).or_else(|| {
        let r = rest.trim_start();
        r.starts_with('(').then(|| (String::new(), r))
    })?;
    let (args, rest) = match parens(rest) {
        Some((a, r)) => (Some(a.trim()), r),
        None => (None, rest),
    };
    // A chained call keeps its text: `A.b().c()`.
    let tail = rest.trim();
    if !tail.is_empty() && !tail.starts_with('.') {
        return None;
    }
    let mut text = match args {
        Some(a) => format!("{method}({a})"),
        None => method,
    };
    if !tail.is_empty() {
        text.push_str(tail);
    }
    Some(Call {
        caller,
        callee,
        text: super::flowkit::short(&text, 60),
    })
}

/// `x = …` or `Type x = …`: the shown name and the expression.
fn assignment(s: &str) -> Option<(String, &str)> {
    let i = find_top(s, "=")?;
    let rest = &s[i + 1..];
    if rest.starts_with('=') || s[..i].ends_with(['!', '<', '>', '=']) || rest.starts_with('>') {
        return None;
    }
    let left: Vec<&str> = s[..i].split_whitespace().collect();
    let ok = |w: &str| {
        w.chars()
            .all(|c| c.is_alphanumeric() || "_<>[],.$".contains(c))
    };
    match left.as_slice() {
        [v] if ok(v) => Some(((*v).to_owned(), rest)),
        [_, v] if ok(v) => Some(((*v).to_owned(), rest)),
        _ => None,
    }
}

const FRAME_WORDS: [&str; 12] = [
    "if", "while", "for", "forEach", "foreach", "loop", "opt", "par", "try", "critical", "section",
    "group",
];

impl Z {
    fn who(&mut self, id: &str) -> Option<usize> {
        if let Some(&i) = self.index.get(id) {
            return Some(i);
        }
        // One place is kept for the hidden starter.
        if self.ids.len() + 1 >= MAX_PARTICIPANTS {
            return None;
        }
        self.ids.push(id.to_owned());
        self.labels.push(clean_label(id));
        self.glyphs.push(None);
        self.colors.push(None);
        self.index.insert(id.to_owned(), self.ids.len() - 1);
        let i = self.ids.len() - 1;
        // Inside a `group`, a participant joins it.
        if let Some((Block::Group(g), _)) = self.stack.last() {
            let g = *g;
            if !self.groups[g].members.contains(&i) {
                self.groups[g].members.push(i);
            }
        }
        Some(i)
    }
    /// The participant whose block we are in (`None`: the starter).
    fn current(&self) -> Option<usize> {
        for (b, _) in self.stack.iter().rev() {
            if let Block::Call { callee, .. } = b {
                return Some(*callee);
            }
        }
        self.starter
    }
    fn push(&mut self, ev: Ev) {
        if self.events.len() < 4 * MAX_ITEMS {
            self.events.push(ev);
        }
    }
    fn declare(&mut self, text: &str) -> Result<(), String> {
        let mut t = text.trim();
        let mut glyph = None;
        if let Some(rest) = t.strip_prefix('@') {
            let word: String = rest
                .chars()
                .take_while(|c| c.is_alphanumeric() || *c == '_')
                .collect();
            if word.is_empty() {
                return Err("`@` is followed by an annotator such as `@Actor`".into());
            }
            glyph = Some((glyph_of(&word), word.clone()));
            t = rest[word.len()..].trim_start();
        }
        let mut stereo = None;
        if let Some(rest) = t.strip_prefix("<<") {
            let end = rest.find(">>").ok_or("`<<` is never closed with `>>`")?;
            stereo = Some(clean_label(&rest[..end]));
            t = rest[end + 2..].trim_start();
        }
        let Some((id, rest)) = name(t) else {
            return Err(format!("`{}` is not a participant", quote(text)));
        };
        let mut rest = rest.trim();
        let mut label = None;
        if let Some(after) = rest.strip_prefix("as ") {
            let after = after.trim();
            let (l, tail) = if let Some(q) = after.strip_prefix('"') {
                let end = q.find('"').ok_or("a quoted name is never closed")?;
                (q[..end].to_owned(), q[end + 1..].trim())
            } else {
                let end = after.find(" #").unwrap_or(after.len());
                (after[..end].to_owned(), after[end..].trim())
            };
            label = Some(clean_label(&l));
            rest = tail;
        }
        // A colour: `#FFEBE6`.
        if !rest.is_empty() && !rest.starts_with('#') {
            return Err(format!("`{}` is not a participant", quote(text)));
        }
        let color = super::parse_color(rest.split_whitespace().next().unwrap_or(""));
        // A comment on a participant's line is not drawn.
        while matches!(self.events.last(), Some(Ev::Comment(_))) {
            self.events.pop();
        }
        let Some(i) = self.who(&id) else {
            return Ok(());
        };
        if color.is_some() {
            self.colors[i] = color;
        }
        if let Some(l) = label {
            self.labels[i] = l;
        }
        if let Some(s) = stereo.filter(|s| !s.is_empty()) {
            self.labels[i] = format!("«{s}»\n{}", self.labels[i]);
        }
        if glyph.is_some() {
            self.glyphs[i] = glyph;
        }
        Ok(())
    }
}

pub(crate) fn parse(lines: &[(usize, &str)]) -> Result<ZenUml, ParseError> {
    let toks = tokens(lines);
    let mut z = Z {
        ids: Vec::new(),
        labels: Vec::new(),
        glyphs: Vec::new(),
        colors: Vec::new(),
        index: HashMap::new(),
        events: Vec::new(),
        frames: Vec::new(),
        groups: Vec::new(),
        title: None,
        starter: None,
        stack: Vec::new(),
        reply_next: false,
    };
    let mut i = 0;
    while i < toks.len() {
        let tok = toks[i].clone();
        i += 1;
        let opens = matches!(toks.get(i), Some(Tok::Open(_)));
        match tok {
            Tok::Comment(_, c) => {
                // Markdown in comments: `**bold**`, `_italics_`, `code`.
                let c = if c.contains(['*', '_', '`']) {
                    clean_label(&format!("\"`{}`\"", c.replace(['"', '`'], "'")))
                } else {
                    super::flowkit::label(&c)
                };
                if !super::label::plain(&c).is_empty() {
                    z.push(Ev::Comment(super::wrap(&c, 40)));
                }
            }
            Tok::Open(no) => {
                return fail(
                    no,
                    "a `{` block follows a call or a fragment such as `if (…)`",
                )
            }
            Tok::Close(no) => {
                let Some((block, _)) = z.stack.pop() else {
                    return fail(no, "`}` has no block to close");
                };
                match block {
                    Block::Call {
                        callee,
                        caller,
                        assign,
                        returned,
                    } => {
                        if let (Some(a), false) = (assign, returned) {
                            z.push(Ev::Msg {
                                from: Some(callee),
                                to: caller,
                                text: a,
                                kind: Kind::Reply,
                            });
                        }
                        z.push(Ev::Deact(callee));
                    }
                    Block::Frame(f, fk) => {
                        // `} else {`, `} catch (e) {`, `} finally {` go on.
                        let next = match toks.get(i) {
                            Some(Tok::Text(n, t)) => Some((*n, t.clone())),
                            _ => None,
                        };
                        let word = next.as_ref().map(|(_, t)| {
                            t.split(|c: char| !c.is_alphanumeric())
                                .next()
                                .unwrap_or("")
                                .to_owned()
                        });
                        let goes_on = match (fk, word.as_deref()) {
                            (Fk::If, Some("else")) => true,
                            (Fk::Try, Some("catch" | "finally")) => true,
                            _ => false,
                        };
                        if goes_on {
                            let (n2, t) = next.unwrap();
                            i += 1;
                            if !matches!(toks.get(i), Some(Tok::Open(_))) {
                                return fail(n2, format!("`{}` needs a `{{` block", quote(&t)));
                            }
                            i += 1;
                            let label = if let Some(rest) = t.strip_prefix("else") {
                                let rest = rest.trim();
                                if let Some(r) = rest.strip_prefix("if") {
                                    parens(r).map_or_else(
                                        || r.trim().to_owned(),
                                        |(c, _)| c.trim().to_owned(),
                                    )
                                } else {
                                    "else".to_owned()
                                }
                            } else if let Some(rest) = t.strip_prefix("catch") {
                                match parens(rest) {
                                    Some((c, _)) if !c.trim().is_empty() => {
                                        format!("catch {}", c.trim())
                                    }
                                    _ => "catch".to_owned(),
                                }
                            } else {
                                "finally".to_owned()
                            };
                            z.push(Ev::Section(f, clean_label(&label)));
                            z.stack.push((Block::Frame(f, fk), n2));
                        } else {
                            z.push(Ev::Close(f));
                        }
                    }
                    Block::Group(_) | Block::Skip => {}
                }
            }
            Tok::Text(no, text) => {
                if z.stack.len() > MAX_DEPTH * 2 {
                    return fail(no, format!("blocks nest more than {} deep", MAX_DEPTH * 2));
                }
                statement(&mut z, no, &text, opens)
                    .map_err(|message| ParseError { line: no, message })?;
                if opens && matches!(z.stack.last(), Some((_, n)) if *n == usize::MAX) {
                    // Marked as wanting its block: take the `{`.
                    if let Some(last) = z.stack.last_mut() {
                        last.1 = no;
                    }
                    i += 1;
                } else if opens {
                    return fail(no, format!("`{}` does not take a `{{` block", quote(&text)));
                }
            }
        }
    }
    if let Some((_, no)) = z.stack.last() {
        return fail(*no, "this block is never closed with `}`");
    }
    Ok(lower(z))
}

fn statement(z: &mut Z, no: usize, text: &str, opens: bool) -> Result<(), String> {
    let t = text.trim();
    let word: &str = t
        .split(|c: char| !(c.is_alphanumeric() || c == '_' || c == '@'))
        .next()
        .unwrap_or("");
    // A block that wants its `{` is pushed with line `usize::MAX`.
    const WANTS: usize = usize::MAX;
    if word == "title" {
        let rest = t["title".len()..].trim();
        z.title = Some(clean_label(rest.trim_start_matches(':')));
        return Ok(());
    }
    if let Some(rest) = t.strip_prefix("@Starter") {
        let (inner, _) = parens(rest).ok_or("`@Starter` names a participant: `@Starter(A)`")?;
        let (id, _) = name(inner).ok_or("`@Starter` names a participant")?;
        z.starter = z.who(&id);
        return Ok(());
    }
    if FRAME_WORDS.contains(&word) && (opens || word != "group") {
        if !opens {
            return Err(format!("`{word}` needs a `{{` block"));
        }
        let rest = &t[word.len()..];
        let cond =
            parens(rest).map_or_else(|| rest.trim().to_owned(), |(c, _)| c.trim().to_owned());
        if word == "group" {
            z.groups.push(PBox {
                label: clean_label(&cond),
                members: Vec::new(),
                color: None,
            });
            z.stack.push((Block::Group(z.groups.len() - 1), WANTS));
            return Ok(());
        }
        let (kind, fk) = match word {
            "if" => ("alt", Fk::If),
            "try" => ("try", Fk::Try),
            "while" | "for" | "forEach" | "foreach" | "loop" => ("loop", Fk::Other),
            other => (other, Fk::Other),
        };
        z.frames.push(Frame {
            kind: kind.to_owned(),
            label: clean_label(&cond),
            color: None,
        });
        let f = z.frames.len() - 1;
        z.push(Ev::Open(f));
        z.stack.push((Block::Frame(f, fk), WANTS));
        return Ok(());
    }
    if matches!(word, "else" | "catch" | "finally") {
        return Err(format!(
            "`{word}` follows the `}}` of {}",
            if word == "else" { "an `if`" } else { "a `try`" }
        ));
    }
    if word == "ref" {
        // `ref(Login, A, B)`: a reference to another diagram, over the
        // participants named (else the one whose block this is).
        let inner = parens(&t[3..]).map(|(c, _)| c).unwrap_or(t[3..].trim());
        let mut parts = inner.split(',');
        let title = clean_label(parts.next().unwrap_or("").trim());
        let mut span = Vec::new();
        for part in parts.take(MAX_PARTICIPANTS) {
            if let Some((id, _)) = name(part) {
                span.push(z.who(&id));
            }
        }
        if span.is_empty() {
            span.push(z.current());
        }
        if opens {
            return Err("`ref` does not take a `{` block".into());
        }
        z.push(Ev::Ref(span, title));
        return Ok(());
    }
    if word == "return" {
        let value = t["return".len()..].trim();
        // The reply goes from the participant whose block this is.
        let found = z
            .stack
            .iter()
            .rposition(|(b, _)| matches!(b, Block::Call { .. }));
        if let Some(k) = found {
            if let Block::Call {
                callee,
                caller,
                returned,
                ..
            } = &mut z.stack[k].0
            {
                *returned = true;
                let (from, to) = (*callee, *caller);
                z.push(Ev::Msg {
                    from: Some(from),
                    to,
                    text: clean_label(value),
                    kind: Kind::Reply,
                });
            }
        }
        return Ok(());
    }
    if let Some(rest) = t
        .strip_prefix("@return")
        .or_else(|| t.strip_prefix("@reply"))
    {
        if rest.trim().is_empty() {
            z.reply_next = true;
            return Ok(());
        }
        return message(z, rest.trim(), Kind::Reply, opens);
    }
    // Assignments: `x = A.m()`, `Type x = new A()`.
    let (assign, expr) = match assignment(t) {
        Some((v, e)) => (Some(v), e.trim()),
        None => (None, t),
    };
    if let Some(rest) = expr.strip_prefix("new ") {
        let (id, tail) = name(rest).ok_or("`new` is followed by a participant")?;
        let args = parens(tail).map(|(a, _)| a.trim().to_owned());
        let Some(callee) = z.who(&id) else {
            return skip(z, opens);
        };
        let caller = z.current();
        let text = match args.as_deref() {
            Some(a) if !a.is_empty() => format!("«create» ({a})"),
            _ => "«create»".to_owned(),
        };
        z.push(Ev::Msg {
            from: caller,
            to: Some(callee),
            text,
            kind: Kind::Create,
        });
        return open_call(z, callee, caller, assign, opens);
    }
    if let Some(c) = call(expr) {
        let caller = match &c.caller {
            Some(n) => z.who(n),
            None => z.current(),
        };
        let Some(callee) = z.who(&c.callee) else {
            return skip(z, opens);
        };
        z.push(Ev::Msg {
            from: caller,
            to: Some(callee),
            text: clean_label(&c.text),
            kind: Kind::Sync,
        });
        return open_call(z, callee, caller, assign, opens);
    }
    if assign.is_some() {
        return Err(format!("`{}` is not a call or `new`", quote(expr)));
    }
    if find_top(t, "->").is_some() {
        let kind = if std::mem::take(&mut z.reply_next) {
            Kind::Reply
        } else {
            Kind::Async
        };
        return message(z, t, kind, opens);
    }
    if opens {
        return Err(format!("`{}` does not take a `{{` block", quote(t)));
    }
    let _ = no;
    z.declare(t)
}

/// A call past the participant limit: its block is read but not drawn.
fn skip(z: &mut Z, opens: bool) -> Result<(), String> {
    if opens {
        z.stack.push((Block::Skip, usize::MAX));
    }
    Ok(())
}

/// After a call or `new`: its block (the callee active through it), or
/// the reply to an assignment.
fn open_call(
    z: &mut Z,
    callee: usize,
    caller: Option<usize>,
    assign: Option<String>,
    opens: bool,
) -> Result<(), String> {
    if opens {
        z.push(Ev::Act(callee));
        z.stack.push((
            Block::Call {
                callee,
                caller,
                assign,
                returned: false,
            },
            usize::MAX,
        ));
        return Ok(());
    }
    if let Some(a) = assign {
        z.push(Ev::Msg {
            from: Some(callee),
            to: caller,
            text: a,
            kind: Kind::Reply,
        });
    }
    Ok(())
}

/// `A->B: text` (async, or a reply after `@return`).
fn message(z: &mut Z, t: &str, kind: Kind, opens: bool) -> Result<(), String> {
    if opens {
        return Err("an async message does not take a `{` block".into());
    }
    let Some(i) = find_top(t, "->") else {
        return Err(format!("`{}` is not a message `A->B: text`", quote(t)));
    };
    let (from, tail) = name(&t[..i]).ok_or("a message needs a sender before `->`")?;
    if !tail.trim().is_empty() {
        return Err(format!("`{}` is not a participant", quote(&t[..i])));
    }
    let rest = &t[i + 2..];
    let (target, text) = match rest.split_once(':') {
        Some((a, b)) => (a, b),
        None => (rest, ""),
    };
    let (to, tail) = name(target).ok_or("a message needs a receiver after `->`")?;
    if !tail.trim().is_empty() {
        return Err(format!("`{}` is not a participant", quote(target)));
    }
    let (Some(a), Some(b)) = (z.who(&from), z.who(&to)) else {
        return Ok(());
    };
    z.push(Ev::Msg {
        from: Some(a),
        to: Some(b),
        text: clean_label(text),
        kind,
    });
    Ok(())
}

/// The ZenUML events as a sequence diagram.
fn lower(z: Z) -> ZenUml {
    let needs_starter = z
        .events
        .iter()
        .any(|e| matches!(e, Ev::Msg { from: None, .. } | Ev::Msg { to: None, .. }));
    let shift = usize::from(needs_starter);
    let at = |p: Option<usize>| p.map_or(0, |i| i + shift);
    let mut seq = Sequence {
        participants: Vec::new(),
        items: Vec::new(),
        actors: Vec::new(),
        frames: z.frames.clone(),
        events: Vec::new(),
        boxes: Vec::new(),
        title: z.title.clone(),
        // Coordinator merge (mm-polish's sequence fields): figures follow
        // `actors` below; heads at the top and bottom, as before.
        kinds: Vec::new(),
        created: Vec::new(),
        destroyed: Vec::new(),
        mirror: true,
        decimal_numbers: Vec::new(),
    };
    use super::sequence::Kind as Figure;
    let mut glyphs = Vec::new();
    let mut colors = Vec::new();
    if needs_starter {
        seq.participants.push(("_starter".into(), String::new()));
        seq.actors.push(false);
        seq.kinds.push(Figure::Participant);
        glyphs.push(None);
        colors.push(None);
    }
    for (k, id) in z.ids.iter().enumerate() {
        seq.participants.push((id.clone(), z.labels[k].clone()));
        // The sequence layout draws the stereotype figures itself; other
        // annotators get a stick figure here, swapped for a neutral glyph
        // after the layout.
        let figure = match z.glyphs[k].as_ref().map(|g| g.0) {
            None => Figure::Participant,
            Some(Glyph::Actor) | Some(Glyph::Other) => Figure::Actor,
            Some(Glyph::Boundary) => Figure::Boundary,
            Some(Glyph::Control) => Figure::Control,
            Some(Glyph::Entity) => Figure::Entity,
            Some(Glyph::Database) => Figure::Database,
            Some(Glyph::Queue) => Figure::Queue,
            Some(Glyph::Collections) => Figure::Collections,
        };
        seq.actors.push(figure == Figure::Actor);
        seq.kinds.push(figure);
        glyphs.push(z.glyphs[k].clone());
        colors.push(z.colors[k]);
    }
    let count = seq.participants.len();
    seq.created = vec![None; count];
    seq.destroyed = vec![None; count];
    let mut involved = vec![false; count];
    for g in &z.groups {
        seq.boxes.push(PBox {
            label: g.label.clone(),
            members: g.members.iter().map(|&m| m + shift).collect(),
            color: None,
        });
    }
    let mut pending: Vec<String> = Vec::new();
    for (k, ev) in z.events.iter().enumerate() {
        // Comments become notes over what follows them.
        let span = |from: usize| -> (usize, usize) {
            for e in &z.events[from..] {
                if let Ev::Msg { from, to, .. } = e {
                    let (a, b) = (at(*from), at(*to));
                    return (a.min(b), a.max(b));
                }
            }
            (shift, shift)
        };
        let flush = |pending: &mut Vec<String>, seq: &mut Sequence, from: usize| {
            if pending.is_empty() {
                return;
            }
            let (a, b) = span(from);
            let (a, b) = if a == 0 && shift == 1 && b > 0 {
                (1, b)
            } else {
                (a, b)
            };
            for text in pending.drain(..) {
                if seq.items.len() >= MAX_ITEMS {
                    break;
                }
                seq.events.push(Event::Item(seq.items.len()));
                seq.items.push(Item::Note {
                    from: a,
                    to: b,
                    text,
                    side: super::sequence::Side::Over,
                });
            }
        };
        match ev {
            Ev::Comment(c) => pending.push(c.clone()),
            Ev::Msg {
                from,
                to,
                text,
                kind,
            } => {
                flush(&mut pending, &mut seq, k);
                if seq.items.len() >= MAX_ITEMS {
                    continue;
                }
                // A participant first met by `new` has its head there.
                let (a, b) = (at(*from), at(*to));
                if *kind == Kind::Create && !involved[b] && a != b {
                    seq.created[b] = Some(seq.items.len());
                }
                involved[a] = true;
                involved[b] = true;
                seq.events.push(Event::Item(seq.items.len()));
                seq.items.push(Item::Message {
                    from: at(*from),
                    to: at(*to),
                    text: text.clone(),
                    dashed: *kind == Kind::Reply,
                    arrow: matches!(kind, Kind::Sync | Kind::Create),
                    cross: false,
                    open: matches!(kind, Kind::Async | Kind::Reply),
                    both: false,
                    number: None,
                    half: None,
                    central: (false, false),
                });
            }
            Ev::Open(f) => {
                flush(&mut pending, &mut seq, k);
                seq.events.push(Event::Open(*f));
            }
            Ev::Section(f, l) => seq.events.push(Event::Section(*f, l.clone())),
            Ev::Close(f) => seq.events.push(Event::Close(*f)),
            Ev::Act(p) => seq.events.push(Event::Activate(p + shift)),
            Ev::Deact(p) => seq.events.push(Event::Deactivate(p + shift)),
            Ev::Ref(span, title) => {
                flush(&mut pending, &mut seq, k);
                // A `ref` needs a participant to stand over.
                if count == 0 || seq.items.len() >= MAX_ITEMS || seq.frames.len() >= MAX_ITEMS {
                    continue;
                }
                let ps: Vec<usize> = span
                    .iter()
                    .map(|p| match p {
                        Some(i) => i + shift,
                        None => shift,
                    })
                    .map(|p| p.min(count - 1))
                    .collect();
                let (lo, hi) = (
                    ps.iter().copied().min().unwrap_or(0),
                    ps.iter().copied().max().unwrap_or(0),
                );
                for &p in &ps {
                    involved[p] = true;
                }
                seq.frames.push(Frame {
                    kind: "ref".into(),
                    label: String::new(),
                    color: None,
                });
                let f = seq.frames.len() - 1;
                seq.events.push(Event::Open(f));
                seq.events.push(Event::Item(seq.items.len()));
                seq.items.push(Item::Note {
                    from: lo,
                    to: hi,
                    text: title.clone(),
                    side: super::sequence::Side::Over,
                });
                seq.events.push(Event::Close(f));
            }
        }
    }
    ZenUml {
        seq,
        glyphs,
        colors,
        starter: needs_starter,
    }
}

// ---------------------------------------------------------------- layout

/// Draw an annotator Note Lab has no figure for: a neutral glyph with the
/// annotator's name, in a 30×36 box centred on `c`.
fn glyph(g: Glyph, name: &str, c: Pos2, measure: &dyn Fn(&str) -> Vec2, placed: &mut Placed) {
    if g != Glyph::Other {
        return;
    }
    let text = super::flowkit::short(name, 8);
    let s = measure(&super::label::bold(&text)) * 0.62;
    let w = (s.x + 12.0).clamp(26.0, 64.0);
    placed.shapes.push(
        PlacedShape::new(ShapeKind::Rect {
            rect: Rect::from_center_size(c, Vec2::new(w, 24.0)),
            radius: 6.0,
        })
        .fill(Tone::Node)
        .stroke(Tone::Accent, 1.3),
    );
    placed.texts.push(
        PlacedText::new(text, c)
            .size(0.62)
            .strong()
            .color(Tone::Accent),
    );
}

pub(crate) fn layout(z: &ZenUml, measure: &dyn Fn(&str) -> Vec2) -> Placed {
    let mut placed = layout_sequence(&z.seq, measure);
    // Swap the stick figures drawn for other annotators.
    for (i, g) in z.glyphs.iter().enumerate() {
        let Some((g, gname)) = g else { continue };
        if *g != Glyph::Other {
            continue;
        }
        let label = &z.seq.participants[i].1;
        let lh = measure(label).y;
        let tops: Vec<Pos2> = placed
            .texts
            .iter()
            .filter(|t| t.text == *label && !t.strong && t.color == Some(Tone::Ink))
            .map(|t| pos2(t.center.x, t.center.y - lh / 2.0 - 40.0))
            .collect();
        for top in tops {
            let head = placed.shapes.iter().position(|s| match &s.kind {
                ShapeKind::Ellipse { center, radius } => {
                    (center.x - top.x).abs() < 0.5
                        && (center.y - (top.y + 6.0)).abs() < 0.5
                        && (radius.x - 6.0).abs() < 0.5
                }
                _ => false,
            });
            if let Some(k) = head {
                let limbs = placed.shapes[k + 1..]
                    .iter()
                    .take(3)
                    .filter(|s| matches!(s.kind, ShapeKind::Polyline(_)))
                    .count();
                placed.shapes.drain(k..=k + limbs);
                glyph(*g, gname, pos2(top.x, top.y + 18.0), measure, &mut placed);
            }
        }
    }
    // Participants' colours, on their boxes and figures.
    for (i, c) in z.colors.iter().enumerate() {
        let Some([r, g, b]) = *c else { continue };
        let tone = Tone::Rgb(r, g, b, 255);
        let label = &z.seq.participants[i].1;
        let xs: Vec<f32> = placed
            .texts
            .iter()
            .filter(|t| t.text == *label)
            .map(|t| t.center.x)
            .collect();
        let near = |x: f32| xs.iter().any(|c| (c - x).abs() < 1.0);
        for bx in &mut placed.boxes {
            if bx.kind == BoxKind::Participant && near(bx.rect.center().x) {
                bx.paint = Some(super::Paint {
                    fill: Some(tone),
                    stroke: None,
                })
                .map(|p| super::Paint {
                    stroke: Some(Tone::Accent),
                    ..p
                });
            }
        }
        let ink = super::paint::readable_on([r, g, b]);
        for t in &mut placed.texts {
            if t.text == *label && t.strong {
                t.color = Some(ink);
            }
        }
        // Figures: their filled parts take the colour.
        for sh in &mut placed.shapes {
            if sh.fill == Some(Tone::Node) {
                let o = sh.kind.outline();
                let cx = o.iter().map(|p| p.x).sum::<f32>() / o.len().max(1) as f32;
                let top = o.iter().map(|p| p.y).fold(f32::INFINITY, f32::min);
                if xs.iter().any(|x| (x - cx).abs() < 20.0)
                    && placed
                        .texts
                        .iter()
                        .any(|t| t.text == *label && top < t.center.y && t.center.y - top < 60.0)
                {
                    sh.fill = Some(tone);
                }
            }
        }
    }
    // The hidden starter: no head, no lifeline; its messages start at a dot.
    if z.starter {
        let x0 = placed
            .boxes
            .iter()
            .find(|b| b.kind == BoxKind::Participant)
            .map(|b| b.rect.center().x);
        if let Some(x0) = x0 {
            placed.boxes.retain(|b| {
                !(b.kind == BoxKind::Participant && (b.rect.center().x - x0).abs() < 0.5)
            });
            placed
                .lines
                .retain(|l| !(l.quiet && l.points.iter().all(|p| (p.x - x0).abs() < 0.5)));
            let mut dots = Vec::new();
            for l in &placed.lines {
                if let (Some(a), Some(b)) = (l.points.first(), l.points.last()) {
                    if (a.x - x0).abs() < 0.5 && (b.x - x0).abs() > 1.0 {
                        dots.push(*a);
                    }
                }
            }
            for d in dots {
                placed.shapes.push(
                    PlacedShape::new(ShapeKind::Ellipse {
                        center: d,
                        radius: Vec2::splat(4.0),
                    })
                    .fill(Tone::Line),
                );
            }
        }
    }
    placed
}
