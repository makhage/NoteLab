//! Vim key bindings for the Write view (vim slice): an original, pure
//! editing engine with no UI dependency.
//!
//! The engine takes one key at a time with the note's text and selection
//! (character positions) and answers with an `Outcome`: the new text, if
//! it changed (one undoable step), the selection to show, actions for the
//! app (undo, save, close a tab, open a note, split, scroll, copy to the
//! clipboard), or `pass`, which leaves an Insert-mode key to the text box
//! so smart lists, pairing and the rest keep working.
//!
//! Modes: Normal, Insert, Replace (`R`), Visual, Visual Line and the
//! command line (`:`, `/`, `?`). Normal mode has counts, registers,
//! operators with motions and text objects, `.` repeat, macros, marks, a
//! jump list, Ctrl-A/Ctrl-X and the scrolling keys; see the slice summary
//! for the full list.
//!
//! Everything is bounded: counts, pending keys, mappings, the jump list,
//! history and macro runs (100,000 keys, plus a work allowance for very
//! large notes). Positions are characters, never bytes, and every
//! position handed back is within the text.
#[path = "vim_ex.rs"]
mod ex;
#[cfg(test)]
#[path = "vim_tests.rs"]
mod tests;
#[path = "vim_text.rs"]
mod text;

pub use ex::{key_label, parse_keys, parse_maps, Map, MAX_MAPS};
use std::collections::HashMap;
use text::*;

/// Keys one macro run (`@a`, with its count and nesting) may play.
pub const MACRO_LIMIT: usize = 100_000;
/// Longest text the engine will produce, in characters.
pub const MAX_CHARS: usize = 2 * 1024 * 1024;
/// Seconds a mapping's first keys wait for the rest.
pub const MAP_TIMEOUT: f64 = 1.0;
const MAX_COUNT: usize = 100_000;
const MAX_PENDING: usize = 32;
const MAX_JUMPS: usize = 100;
const MAX_NOTES: usize = 256;
const MAX_HISTORY: usize = 50;
const MAX_CMDLINE: usize = 1000;
const MAX_DEPTH: usize = 20;
const MAX_MAP_DEPTH: usize = 10;
const MAX_RECORD: usize = 100_000;
/// Characters moved or scanned per key before a macro is stopped.
const WORK_LIMIT: usize = 2_000_000_000;

/// One key as the engine reads it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Key {
    Char(char),
    /// Control with a lowercase letter or `\ ] ^ _`.
    Ctrl(char),
    Esc,
    Enter,
    Backspace,
    Delete,
    Tab,
    Up,
    Down,
    Left,
    Right,
    Home,
    End,
    PageUp,
    PageDown,
}
impl Key {
    /// Control with `c`; Ctrl-[ is Escape.
    pub fn ctrl(c: char) -> Key {
        match c.to_ascii_lowercase() {
            '[' => Key::Esc,
            c => Key::Ctrl(c),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mode {
    #[default]
    Normal,
    Insert,
    Replace,
    Visual,
    VisualLine,
    Command,
}

/// A selection as (anchor, head), in characters; equal for a caret.
pub type Sel = (usize, usize);

/// Display rows (for `gj`, `gk`, `H`, `M`, `L` and scrolling): where each
/// row starts, which row is at the top of the view and how many show.
/// Empty `starts` means logical lines.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Rows {
    pub starts: Vec<usize>,
    pub top: usize,
    pub height: usize,
}

/// What the engine may ask the app for, only when a key needs it.
pub trait Host {
    /// The system clipboard (`"+` and `"*`).
    fn clipboard(&mut self) -> Option<String> {
        None
    }
    fn rows(&mut self) -> Rows {
        Rows::default()
    }
}
/// A host with no clipboard and no display rows.
pub struct NoHost;
impl Host for NoHost {}

/// How an edit joins the editor's undo history.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum Undo {
    /// Like typing: grouped by the editor's own timing.
    #[default]
    Typing,
    /// Insert or Replace mode begins: mark the text before it, so the
    /// whole insertion undoes as one step with what started it.
    Open,
    /// A complete Normal-mode command: one undo step.
    Step,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Align {
    Top,
    Center,
    Bottom,
}

/// Something only the app can do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    Undo(usize),
    Redo(usize),
    Save,
    Close,
    Open(String),
    Split {
        right: bool,
    },
    /// Line numbers on, off, or toggled (`None`).
    LineNumbers(Option<bool>),
    Clipboard(String),
    /// Scroll by display rows (positive is down).
    Scroll(i64),
    /// Scroll so the caret's row is at the top, centre or bottom.
    Align(Align),
}

/// The engine's answer to one key.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Outcome {
    /// Leave the key to the text box (Insert mode typing).
    pub pass: bool,
    /// The new text, when it changed.
    pub text: Option<String>,
    pub undo: Undo,
    /// The selection to show, when it (or the text) changed.
    pub sel: Option<Sel>,
    /// Where the block caret is drawn (a character position).
    pub cursor: usize,
    pub actions: Vec<Action>,
}

/// A register: text, and whether it holds whole lines.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Reg {
    pub text: String,
    pub linewise: bool,
}

/// What the status bar shows.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Status {
    pub mode: &'static str,
    /// Keys of a command still being typed.
    pub keys: String,
    pub recording: Option<char>,
    /// The command line being typed, or the last message.
    pub line: Option<String>,
}

/// Indentation for `>`, `<`, Ctrl-T and Ctrl-D.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Options {
    pub indent: String,
}
impl Default for Options {
    fn default() -> Self {
        Self {
            indent: "\t".into(),
        }
    }
}

// ---------------------------------------------------------------- commands

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Op {
    Delete,
    Change,
    Yank,
    Indent,
    Outdent,
    Lower,
    Upper,
    Toggle,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ObjKind {
    Word(bool),
    Sentence,
    Para,
    Quote(char),
    Bracket(char, char),
    Tag,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Obj {
    kind: ObjKind,
    around: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Motion {
    Left,
    Right,
    Up,
    Down,
    RowUp,
    RowDown,
    RowStart,
    RowEnd,
    LineStart,
    FirstNonBlank,
    LineEnd,
    LastNonBlank,
    Underscore,
    NextLine,
    PrevLine,
    Column,
    Word(bool),
    WordBack(bool),
    WordEnd(bool),
    WordEndBack(bool),
    First,
    Last,
    ScreenTop,
    ScreenMiddle,
    ScreenBottom,
    Find(char, char),
    RepeatFind(bool),
    Percent,
    ParaNext,
    ParaPrev,
    SentNext,
    SentPrev,
    SearchNext(bool),
    Star(bool, bool),
    Prompt(char),
    Search(bool, String),
    Mark(char, bool),
}
impl Motion {
    /// (linewise, inclusive)
    fn kind(&self) -> (bool, bool) {
        use Motion::*;
        match self {
            Up | Down | First | Last | ScreenTop | ScreenMiddle | ScreenBottom | NextLine
            | PrevLine | Underscore => (true, false),
            Mark(_, exact) => (!exact, false),
            LineEnd | LastNonBlank | WordEnd(_) | WordEndBack(_) | Percent | RowEnd => {
                (false, true)
            }
            Find(k, _) => (false, matches!(k, 'f' | 't')),
            _ => (false, false),
        }
    }
    fn jumps(&self) -> bool {
        use Motion::*;
        matches!(
            self,
            First
                | Last
                | ScreenTop
                | ScreenMiddle
                | ScreenBottom
                | Percent
                | ParaNext
                | ParaPrev
                | SentNext
                | SentPrev
                | SearchNext(_)
                | Star(..)
                | Search(..)
                | Mark(..)
        )
    }
    fn vertical(&self) -> bool {
        matches!(
            self,
            Motion::Up | Motion::Down | Motion::RowUp | Motion::RowDown
        )
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Target {
    Motion(Motion),
    Object(Obj),
    Lines,
    Visual,
    VisualLines,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Ins {
    Before,
    After,
    LineStart,
    Column0,
    LineEnd,
    Below,
    Above,
    Last,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Scroll {
    HalfDown,
    HalfUp,
    PageDown,
    PageUp,
    LineDown,
    LineUp,
    Top,
    Center,
    Bottom,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Act {
    Move(Motion),
    Op(Op, Target),
    Object(Obj),
    Put { after: bool, cursor_after: bool },
    ReplaceChar(Key),
    Join(bool),
    Tilde,
    Insert(Ins),
    ReplaceMode,
    Visual(Mode),
    Reselect,
    SwapEnds,
    Undo,
    Redo,
    Repeat,
    Record(char),
    Play(char),
    SetMark(char),
    Increment(i64),
    Prompt,
    Scroll(Scroll),
    Jump(bool),
    WriteQuit,
    Quit,
    RepeatSub,
    VisualInsert(bool),
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Cmd {
    reg: Option<char>,
    count: Option<usize>,
    act: Act,
}

enum Parse {
    Done(Cmd),
    More,
    Bad,
}

fn valid_reg(r: char) -> bool {
    r.is_ascii_alphanumeric() || matches!(r, '"' | '-' | '_' | '+' | '*' | '/' | ':' | '.')
}

/// Digits at `i` (a count may not start with 0): (count, next index).
fn digits(keys: &[Key], mut i: usize) -> (Option<usize>, usize) {
    let mut n: Option<usize> = None;
    while let Some(Key::Char(d)) = keys.get(i) {
        let Some(v) = d.to_digit(10) else { break };
        if n.is_none() && v == 0 {
            break;
        }
        n = Some(
            n.unwrap_or(0)
                .saturating_mul(10)
                .saturating_add(v as usize)
                .min(MAX_COUNT),
        );
        i += 1;
    }
    (n, i)
}
fn mul(a: Option<usize>, b: Option<usize>) -> Option<usize> {
    match (a, b) {
        (None, None) => None,
        (a, b) => Some(a.unwrap_or(1).saturating_mul(b.unwrap_or(1)).min(MAX_COUNT)),
    }
}

enum MParse {
    Done(Motion),
    More,
    Bad,
    No,
}

fn parse_motion(keys: &[Key]) -> MParse {
    use Key::*;
    use Motion as M;
    let Some(&k) = keys.first() else {
        return MParse::More;
    };
    let one = MParse::Done;
    let next = || keys.get(1).copied();
    match k {
        Char('h') | Left | Backspace | Ctrl('h') => one(M::Left),
        Char('l') | Right | Char(' ') => one(M::Right),
        Char('j') | Down | Ctrl('j') | Ctrl('n') => one(M::Down),
        Char('k') | Up | Ctrl('p') => one(M::Up),
        Char('0') | Home => one(M::LineStart),
        Char('^') => one(M::FirstNonBlank),
        Char('$') | End => one(M::LineEnd),
        Char('_') => one(M::Underscore),
        Char('+') | Enter | Ctrl('m') => one(M::NextLine),
        Char('-') => one(M::PrevLine),
        Char('|') => one(M::Column),
        Char('w') => one(M::Word(false)),
        Char('W') => one(M::Word(true)),
        Char('b') => one(M::WordBack(false)),
        Char('B') => one(M::WordBack(true)),
        Char('e') => one(M::WordEnd(false)),
        Char('E') => one(M::WordEnd(true)),
        Char('G') => one(M::Last),
        Char('H') => one(M::ScreenTop),
        Char('M') => one(M::ScreenMiddle),
        Char('L') => one(M::ScreenBottom),
        Char(f @ ('f' | 'F' | 't' | 'T')) => match next() {
            None => MParse::More,
            Some(Char(c)) => MParse::Done(M::Find(f, c)),
            Some(Tab) => MParse::Done(M::Find(f, '\t')),
            Some(_) => MParse::Bad,
        },
        Char(';') => one(M::RepeatFind(false)),
        Char(',') => one(M::RepeatFind(true)),
        Char('%') => one(M::Percent),
        Char('}') => one(M::ParaNext),
        Char('{') => one(M::ParaPrev),
        Char(')') => one(M::SentNext),
        Char('(') => one(M::SentPrev),
        Char('n') => one(M::SearchNext(false)),
        Char('N') => one(M::SearchNext(true)),
        Char('*') => one(M::Star(true, true)),
        Char('#') => one(M::Star(false, true)),
        Char(c @ ('/' | '?')) => one(M::Prompt(c)),
        Char(q @ ('`' | '\'')) => match next() {
            None => MParse::More,
            Some(Char(c)) if c.is_ascii_lowercase() || "`'<>.^[]".contains(c) => {
                MParse::Done(M::Mark(c, q == '`'))
            }
            Some(_) => MParse::Bad,
        },
        Char('g') => match next() {
            None => MParse::More,
            Some(Char('g')) => MParse::Done(M::First),
            Some(Char('e')) => MParse::Done(M::WordEndBack(false)),
            Some(Char('E')) => MParse::Done(M::WordEndBack(true)),
            Some(Char('j') | Down) => MParse::Done(M::RowDown),
            Some(Char('k') | Up) => MParse::Done(M::RowUp),
            Some(Char('0') | Char('^') | Home) => MParse::Done(M::RowStart),
            Some(Char('$') | End) => MParse::Done(M::RowEnd),
            Some(Char('_')) => MParse::Done(M::LastNonBlank),
            Some(Char('*')) => MParse::Done(M::Star(true, false)),
            Some(Char('#')) => MParse::Done(M::Star(false, false)),
            Some(_) => MParse::No,
        },
        _ => MParse::No,
    }
}

/// `i`/`a` and the object key.
fn parse_object(keys: &[Key]) -> Option<Option<Obj>> {
    let around = match keys.first()? {
        Key::Char('i') => false,
        Key::Char('a') => true,
        _ => return Some(None),
    };
    let kind = match keys.get(1)? {
        Key::Char('w') => ObjKind::Word(false),
        Key::Char('W') => ObjKind::Word(true),
        Key::Char('s') => ObjKind::Sentence,
        Key::Char('p') => ObjKind::Para,
        Key::Char(q @ ('"' | '\'' | '`')) => ObjKind::Quote(*q),
        Key::Char('(' | ')' | 'b') => ObjKind::Bracket('(', ')'),
        Key::Char('[' | ']') => ObjKind::Bracket('[', ']'),
        Key::Char('{' | '}' | 'B') => ObjKind::Bracket('{', '}'),
        Key::Char('<' | '>') => ObjKind::Bracket('<', '>'),
        Key::Char('t') => ObjKind::Tag,
        _ => return Some(None),
    };
    Some(Some(Obj { kind, around }))
}

/// An operator at the start of `keys`: (operator, keys used).
fn parse_operator(keys: &[Key]) -> Option<Option<(Op, usize)>> {
    Some(match keys.first()? {
        Key::Char('d') => Some((Op::Delete, 1)),
        Key::Char('c') => Some((Op::Change, 1)),
        Key::Char('y') => Some((Op::Yank, 1)),
        Key::Char('>') => Some((Op::Indent, 1)),
        Key::Char('<') => Some((Op::Outdent, 1)),
        Key::Char('g') => match keys.get(1)? {
            Key::Char('~') => Some((Op::Toggle, 2)),
            Key::Char('u') => Some((Op::Lower, 2)),
            Key::Char('U') => Some((Op::Upper, 2)),
            _ => None,
        },
        _ => None,
    })
}

/// The second half of a doubled operator (`dd`, `g~~`, `gUgU`, …):
/// keys used, or `None` when these keys are not one.
fn doubled(op: Op, keys: &[Key]) -> Option<Option<usize>> {
    let own = match op {
        Op::Delete => 'd',
        Op::Change => 'c',
        Op::Yank => 'y',
        Op::Indent => '>',
        Op::Outdent => '<',
        Op::Toggle => '~',
        Op::Lower => 'u',
        Op::Upper => 'U',
    };
    match keys.first()? {
        Key::Char(c) if *c == own => Some(Some(1)),
        Key::Char('g') if matches!(op, Op::Toggle | Op::Lower | Op::Upper) => match keys.get(1)? {
            Key::Char(c) if *c == own => Some(Some(2)),
            _ => Some(None),
        },
        _ => Some(None),
    }
}

fn parse(keys: &[Key], visual: bool) -> Parse {
    use Key::*;
    let mut i = 0;
    let mut reg = None;
    let mut count = None;
    loop {
        match keys.get(i) {
            None => return Parse::More,
            Some(Char('"')) if reg.is_none() => match keys.get(i + 1) {
                None => return Parse::More,
                Some(Char(r)) if valid_reg(*r) => {
                    reg = Some(*r);
                    i += 2;
                }
                _ => return Parse::Bad,
            },
            Some(Char('1'..='9')) if count.is_none() => {
                let (n, j) = digits(keys, i);
                count = n;
                i = j;
            }
            _ => break,
        }
    }
    let rest = &keys[i..];
    let done = |act| Parse::Done(Cmd { reg, count, act });
    // Operators.
    match parse_operator(rest) {
        None => return Parse::More,
        Some(Some((op, used))) => {
            if visual {
                return done(Act::Op(op, Target::Visual));
            }
            let (count2, j) = digits(rest, used);
            let count = mul(count, count2);
            let tail = &rest[j..];
            let done = |target| {
                Parse::Done(Cmd {
                    reg,
                    count,
                    act: Act::Op(op, target),
                })
            };
            match doubled(op, tail) {
                None => return Parse::More,
                Some(Some(_)) => return done(Target::Lines),
                Some(None) => {}
            }
            match parse_object(tail) {
                None => return Parse::More,
                Some(Some(obj)) => return done(Target::Object(obj)),
                Some(None) => {}
            }
            return match parse_motion(tail) {
                MParse::Done(m) => done(Target::Motion(m)),
                MParse::More => Parse::More,
                MParse::Bad | MParse::No => Parse::Bad,
            };
        }
        Some(None) => {}
    }
    if visual {
        match parse_object(rest) {
            None => return Parse::More,
            Some(Some(obj)) => return done(Act::Object(obj)),
            Some(None) => {}
        }
    }
    match parse_motion(rest) {
        MParse::Done(m) => return done(Act::Move(m)),
        MParse::More => return Parse::More,
        MParse::Bad => return Parse::Bad,
        MParse::No => {}
    }
    let next = rest.get(1).copied();
    let act = match rest[0] {
        Char('x') | Delete if visual => Act::Op(Op::Delete, Target::Visual),
        Char('x') | Delete => Act::Op(Op::Delete, Target::Motion(Motion::Right)),
        Char('X') | Char('D') if visual => Act::Op(Op::Delete, Target::VisualLines),
        Char('X') => Act::Op(Op::Delete, Target::Motion(Motion::Left)),
        Char('s') if visual => Act::Op(Op::Change, Target::Visual),
        Char('s') => Act::Op(Op::Change, Target::Motion(Motion::Right)),
        Char('S') | Char('C') | Char('R') if visual => Act::Op(Op::Change, Target::VisualLines),
        Char('S') => Act::Op(Op::Change, Target::Lines),
        Char('D') => Act::Op(Op::Delete, Target::Motion(Motion::LineEnd)),
        Char('C') => Act::Op(Op::Change, Target::Motion(Motion::LineEnd)),
        Char('Y') if visual => Act::Op(Op::Yank, Target::VisualLines),
        Char('Y') => Act::Op(Op::Yank, Target::Lines),
        Char('p') => Act::Put {
            after: true,
            cursor_after: false,
        },
        Char('P') => Act::Put {
            after: false,
            cursor_after: false,
        },
        Char('r') => match next {
            None => return Parse::More,
            Some(k @ (Char(_) | Enter | Tab)) => Act::ReplaceChar(k),
            Some(_) => return Parse::Bad,
        },
        Char('J') => Act::Join(true),
        Char('~') if visual => Act::Op(Op::Toggle, Target::Visual),
        Char('~') => Act::Tilde,
        Char('u') if visual => Act::Op(Op::Lower, Target::Visual),
        Char('U') if visual => Act::Op(Op::Upper, Target::Visual),
        Char('u') => Act::Undo,
        Ctrl('r') => Act::Redo,
        Char('o' | 'O') if visual => Act::SwapEnds,
        Char('I') if visual => Act::VisualInsert(false),
        Char('A') if visual => Act::VisualInsert(true),
        Char('i') => Act::Insert(Ins::Before),
        Char('a') => Act::Insert(Ins::After),
        Char('I') => Act::Insert(Ins::LineStart),
        Char('A') => Act::Insert(Ins::LineEnd),
        Char('o') => Act::Insert(Ins::Below),
        Char('O') => Act::Insert(Ins::Above),
        Char('R') => Act::ReplaceMode,
        Char('v') => Act::Visual(Mode::Visual),
        Char('V') => Act::Visual(Mode::VisualLine),
        Char('.') => Act::Repeat,
        Char('q') => match next {
            None => return Parse::More,
            Some(Char(r)) if r.is_ascii_alphanumeric() || r == '"' => Act::Record(r),
            Some(_) => return Parse::Bad,
        },
        Char('@') => match next {
            None => return Parse::More,
            Some(Char(r)) if valid_reg(r) || r == '@' => Act::Play(r),
            Some(_) => return Parse::Bad,
        },
        Char('m') => match next {
            None => return Parse::More,
            Some(Char(c)) if c.is_ascii_lowercase() || c == '`' || c == '\'' => Act::SetMark(c),
            Some(_) => return Parse::Bad,
        },
        Ctrl('a') => Act::Increment(1),
        Ctrl('x') => Act::Increment(-1),
        Char(':') => Act::Prompt,
        Ctrl('d') => Act::Scroll(Scroll::HalfDown),
        Ctrl('u') => Act::Scroll(Scroll::HalfUp),
        Ctrl('f') | PageDown => Act::Scroll(Scroll::PageDown),
        Ctrl('b') | PageUp => Act::Scroll(Scroll::PageUp),
        Ctrl('e') => Act::Scroll(Scroll::LineDown),
        Ctrl('y') => Act::Scroll(Scroll::LineUp),
        Ctrl('o') => Act::Jump(false),
        Ctrl('i') | Tab => Act::Jump(true),
        Char('&') => Act::RepeatSub,
        Char('z') => match next {
            None => return Parse::More,
            Some(Char('z' | '.')) => Act::Scroll(Scroll::Center),
            Some(Char('t') | Enter) => Act::Scroll(Scroll::Top),
            Some(Char('b' | '-')) => Act::Scroll(Scroll::Bottom),
            Some(_) => return Parse::Bad,
        },
        Char('Z') => match next {
            None => return Parse::More,
            Some(Char('Z')) => Act::WriteQuit,
            Some(Char('Q')) => Act::Quit,
            Some(_) => return Parse::Bad,
        },
        Char('g') => match next {
            None => return Parse::More,
            Some(Char('v')) => Act::Reselect,
            Some(Char('i')) => Act::Insert(Ins::Last),
            Some(Char('I')) => Act::Insert(Ins::Column0),
            Some(Char('J')) => Act::Join(false),
            Some(Char('p')) => Act::Put {
                after: true,
                cursor_after: true,
            },
            Some(Char('P')) => Act::Put {
                after: false,
                cursor_after: true,
            },
            Some(_) => return Parse::Bad,
        },
        _ => return Parse::Bad,
    };
    done(act)
}

// ---------------------------------------------------------------- state

#[derive(Clone, Debug, Default)]
struct NoteState {
    marks: HashMap<char, (usize, usize)>,
    jumps: Vec<(usize, usize)>,
    jump_at: usize,
    visual: Option<(Mode, (usize, usize), (usize, usize))>,
    used: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Search {
    pattern: String,
    forward: bool,
    whole: bool,
    ignore: bool,
}

#[derive(Clone, Debug)]
struct Inserted {
    back: usize,
    text: String,
}

#[derive(Clone, Debug)]
struct Change {
    cmd: Cmd,
    inserted: Option<Inserted>,
    /// A Visual-mode change: lines and characters it covered.
    visual: Option<(Mode, usize, usize)>,
}

#[derive(Clone, Debug)]
struct InsertSession {
    origin: Vec<char>,
    at: usize,
    cmd: Option<Cmd>,
    count: usize,
    lines: bool,
}

#[derive(Clone, Debug, Default)]
struct ReplaceSession {
    stack: Vec<Option<char>>,
    typed: String,
    count: usize,
    cmd: Option<Cmd>,
}

#[derive(Clone, Debug)]
struct CmdLine {
    kind: char,
    text: String,
    op: Option<Cmd>,
    visual: Option<Mode>,
    history: Option<usize>,
    /// A count typed before `/` or `?`.
    count: Option<usize>,
}

/// The engine. One per app; marks and the jump list are kept per note.
#[derive(Clone, Debug, Default)]
pub struct Vim {
    mode: Mode,
    pending: Vec<Key>,
    anchor: usize,
    head: usize,
    want: Option<usize>,
    regs: HashMap<char, Reg>,
    last_find: Option<(char, char)>,
    search: Option<Search>,
    highlight: bool,
    last_change: Option<Change>,
    insert: Option<InsertSession>,
    replace: Option<ReplaceSession>,
    insert_return: bool,
    insert_reg: bool,
    /// A Visual-mode change that went on into Insert mode (for `.`).
    insert_visual: Option<(Mode, usize, usize)>,
    dot: bool,
    cmd: Option<CmdLine>,
    history: Vec<String>,
    searches: Vec<String>,
    recording: Option<(char, Vec<Key>)>,
    last_play: Option<char>,
    last_ex: Option<String>,
    last_sub: Option<ex::Sub>,
    maps: Vec<Map>,
    map_keys: Vec<Key>,
    note: String,
    notes: HashMap<String, NoteState>,
    clock: u64,
    message: Option<String>,
    pub options: Options,
}

/// The text being worked on while one key (or one macro run) is handled.
struct Ed<'a> {
    c: Vec<char>,
    cur: usize,
    dirty: bool,
    command_edit: bool,
    actions: Vec<Action>,
    host: &'a mut dyn Host,
    rows: Option<Rows>,
    replaying: bool,
    budget: usize,
    work: usize,
    depth: usize,
    stop: bool,
    pass: bool,
}
impl Ed<'_> {
    fn len(&self) -> usize {
        self.c.len()
    }
    /// Replace `[s, e)` with `with`; false when the text would be too long.
    fn splice(&mut self, s: usize, e: usize, with: &[char], command: bool) -> bool {
        let n = self.c.len();
        let (s, e) = (s.min(n), e.min(n).max(s.min(n)));
        if n - (e - s) + with.len() > MAX_CHARS {
            return false;
        }
        self.work = self.work.saturating_add(n + with.len());
        self.c.splice(s..e, with.iter().copied());
        self.dirty = true;
        self.command_edit |= command;
        true
    }
    /// The host's display rows, made consistent with this text.
    fn rows(&mut self) -> Rows {
        if let Some(r) = &self.rows {
            return r.clone();
        }
        let mut r = self.host.rows();
        let n = self.c.len();
        let mut starts: Vec<usize> = Vec::with_capacity(r.starts.len() + 1);
        starts.push(0);
        for s in r.starts {
            if s <= n && starts.last().is_none_or(|&l| s > l) {
                starts.push(s);
            }
        }
        if starts.len() == 1 && n > 0 {
            starts = line_starts(&self.c);
        }
        r.starts = starts;
        if r.height == 0 {
            r.height = 20;
        }
        r.top = r.top.min(r.starts.len() - 1);
        self.rows = Some(r.clone());
        r
    }
}

fn row_of(starts: &[usize], p: usize) -> usize {
    starts.partition_point(|&s| s <= p).saturating_sub(1)
}

/// Where the caret may rest in Normal mode: on a character, not on a line
/// break (an empty line has only that place).
fn clamp_normal(c: &[char], p: usize) -> usize {
    let p = p.min(c.len());
    let (ls, le) = (line_start(c, p), line_end(c, p));
    if le == ls {
        ls
    } else if p >= le {
        cluster_start(c, le - 1)
    } else {
        cluster_start(c, p)
    }
}

fn line_col(c: &[char], p: usize) -> (usize, usize) {
    let ls = line_start(c, p);
    (line_of(c, ls), p.min(c.len()) - ls)
}
fn pos_of(c: &[char], (line, col): (usize, usize)) -> usize {
    let ls = line_at(c, line);
    (ls + col).min(line_end(c, ls))
}

/// Toggle a character's letter case (several characters for some, like ß).
fn toggle_case(ch: char) -> Vec<char> {
    if ch.is_lowercase() {
        ch.to_uppercase().collect()
    } else if ch.is_uppercase() {
        ch.to_lowercase().collect()
    } else {
        vec![ch]
    }
}

fn mode_label(mode: Mode, insert_return: bool) -> &'static str {
    match mode {
        Mode::Normal if insert_return => "-- (insert) --",
        Mode::Normal => "-- NORMAL --",
        Mode::Insert => "-- INSERT --",
        Mode::Replace => "-- REPLACE --",
        Mode::Visual => "-- VISUAL --",
        Mode::VisualLine => "-- VISUAL LINE --",
        Mode::Command => "",
    }
}

impl Vim {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn mode(&self) -> Mode {
        self.mode
    }
    /// Use these mappings from now on.
    pub fn set_maps(&mut self, maps: Vec<Map>) {
        self.maps = maps;
        self.map_keys.clear();
    }
    /// Keys wait for the rest of a mapping.
    pub fn waiting(&self) -> bool {
        !self.map_keys.is_empty()
    }
    /// The search to highlight (until `:noh`): pattern, ignore case,
    /// whole words.
    pub fn highlight(&self) -> Option<(String, bool, bool)> {
        let s = self.search.as_ref().filter(|_| self.highlight)?;
        Some((s.pattern.clone(), s.ignore, s.whole))
    }
    pub fn register(&self, r: char) -> Option<&Reg> {
        self.regs.get(&r)
    }
    /// Another note (or another editor) takes the keys: start in Normal
    /// mode with that note's marks.
    pub fn set_note(&mut self, note: &str) {
        if self.note == note {
            return;
        }
        self.note = note.to_owned();
        self.reset();
        if !self.notes.contains_key(note) && self.notes.len() >= MAX_NOTES {
            if let Some(old) = self
                .notes
                .iter()
                .min_by_key(|(_, s)| s.used)
                .map(|(k, _)| k.clone())
            {
                self.notes.remove(&old);
            }
        }
        self.clock += 1;
        let clock = self.clock;
        self.notes.entry(note.to_owned()).or_default().used = clock;
    }
    /// Back to Normal mode with nothing pending.
    pub fn reset(&mut self) {
        self.mode = Mode::Normal;
        self.pending.clear();
        self.map_keys.clear();
        self.insert = None;
        self.replace = None;
        self.insert_return = false;
        self.insert_reg = false;
        self.cmd = None;
        self.want = None;
    }
    fn note_state(&mut self) -> &mut NoteState {
        self.notes.entry(self.note.clone()).or_default()
    }
    pub fn status(&self) -> Status {
        let mut keys: String = self.pending.iter().map(|&k| key_label(k)).collect();
        keys.extend(self.map_keys.iter().map(|&k| key_label(k)));
        if self.insert_reg {
            keys.push('"');
        }
        let line = match &self.cmd {
            Some(c) => Some(format!("{}{}", c.kind, c.text)),
            None => self.message.clone(),
        };
        Status {
            mode: mode_label(self.mode, self.insert_return),
            keys,
            recording: self.recording.as_ref().map(|(r, _)| *r),
            line,
        }
    }
    /// Show a message in the status bar.
    pub fn say(&mut self, text: impl Into<String>) {
        self.message = Some(text.into());
    }

    /// The editor's selection changed without the engine (a click, a drag,
    /// find): follow it. Returns a selection to show instead, if any.
    pub fn sync(&mut self, text: &str, sel: Sel) -> Option<Sel> {
        match self.mode {
            Mode::Insert | Mode::Replace | Mode::Command => None,
            Mode::Normal | Mode::Visual | Mode::VisualLine => {
                let c: Vec<char> = text.chars().collect();
                let (a, h) = (sel.0.min(c.len()), sel.1.min(c.len()));
                if a == h {
                    if self.mode != Mode::Normal {
                        self.leave_visual(&c);
                        self.mode = Mode::Normal;
                    }
                    self.pending.clear();
                    self.want = None;
                    let p = clamp_normal(&c, h);
                    return (p != sel.1 || sel.0 != sel.1).then_some((p, p));
                }
                if self.mode == Mode::Normal {
                    self.mode = Mode::Visual;
                    self.pending.clear();
                }
                self.anchor = if a > h { a.saturating_sub(1) } else { a };
                self.head = if h > a { h - 1 } else { h };
                self.want = None;
                let shown = self.display(&c, self.head);
                (shown != sel).then_some(shown)
            }
        }
    }

    /// The selection shown for the caret at `cur`.
    fn display(&self, c: &[char], cur: usize) -> Sel {
        let n = c.len();
        match self.mode {
            Mode::Visual => {
                let (a, h) = (self.anchor.min(n), cur.min(n));
                if h >= a {
                    (a, cluster_end(c, h).min(n).max(h))
                } else {
                    (cluster_end(c, a).min(n), h)
                }
            }
            Mode::VisualLine => {
                let (a, h) = (self.anchor.min(n), cur.min(n));
                if h >= a {
                    (line_start(c, a), line_end(c, h))
                } else {
                    (line_end(c, a), line_start(c, h))
                }
            }
            _ => (cur.min(n), cur.min(n)),
        }
    }

    /// Handle one key.
    /// Whether `key` would be left to the text box (Insert-mode typing).
    pub fn would_pass(&self, key: Key) -> bool {
        self.mode == Mode::Insert
            && !self.insert_reg
            && self.map_keys.is_empty()
            && passes(key)
            && !self
                .maps
                .iter()
                .any(|m| m.insert && m.lhs.first() == Some(&key))
    }

    /// Type an Insert-mode key that was already recorded but that the text
    /// box has not typed yet (a later key this frame needs the text as
    /// typed). The engine types it plainly.
    pub fn type_now(&mut self, text: &str, sel: Sel, key: Key, host: &mut dyn Host) -> Outcome {
        self.run(text, sel, key, host, false)
    }

    /// Handle one key.
    pub fn key(&mut self, text: &str, sel: Sel, key: Key, host: &mut dyn Host) -> Outcome {
        // Typing in Insert mode costs nothing here: the text box does it.
        if self.would_pass(key) {
            self.record(key);
            self.message = None;
            return Outcome {
                pass: true,
                cursor: sel.1,
                ..Default::default()
            };
        }
        self.message = None;
        self.record(key);
        self.run(text, sel, key, host, true)
    }

    fn run(&mut self, text: &str, sel: Sel, key: Key, host: &mut dyn Host, live: bool) -> Outcome {
        let c: Vec<char> = text.chars().collect();
        let n = c.len();
        let cur = match self.mode {
            Mode::Visual | Mode::VisualLine => self.head.min(n),
            Mode::Normal => clamp_normal(&c, sel.1),
            _ => sel.1.min(n),
        };
        let mut ed = Ed {
            c,
            cur,
            dirty: false,
            command_edit: false,
            actions: Vec::new(),
            host,
            rows: None,
            replaying: false,
            budget: MACRO_LIMIT,
            work: 0,
            depth: 0,
            stop: false,
            pass: false,
        };
        let before = (self.mode, sel);
        self.feed(&mut ed, key, 0, live);
        self.finish(ed, before)
    }

    /// The keys waiting for the rest of a mapping waited long enough: run
    /// them as typed.
    pub fn timeout(&mut self, text: &str, sel: Sel, host: &mut dyn Host) -> Outcome {
        if self.map_keys.is_empty() {
            return Outcome {
                cursor: sel.1,
                ..Default::default()
            };
        }
        let c: Vec<char> = text.chars().collect();
        let n = c.len();
        let cur = match self.mode {
            Mode::Visual | Mode::VisualLine => self.head.min(n),
            Mode::Normal => clamp_normal(&c, sel.1),
            _ => sel.1.min(n),
        };
        let mut ed = Ed {
            c,
            cur,
            dirty: false,
            command_edit: false,
            actions: Vec::new(),
            host,
            rows: None,
            replaying: false,
            budget: MACRO_LIMIT,
            work: 0,
            depth: 0,
            stop: false,
            pass: false,
        };
        let keys = std::mem::take(&mut self.map_keys);
        let before = (self.mode, sel);
        if let Some(m) = self.maps.iter().find(|m| m.lhs == keys).cloned() {
            self.expand(&mut ed, &m, 0);
        } else {
            for k in keys {
                self.dispatch(&mut ed, k, false);
            }
        }
        self.finish(ed, before)
    }

    /// `q` while recording: the keys go to the register (not this `q`).
    fn stop_recording(&mut self) {
        let Some((r, mut keys)) = self.recording.take() else {
            return;
        };
        if keys.last() == Some(&Key::Char('q')) {
            keys.pop();
        }
        let text = ex::keys_to_text(&keys);
        if r.is_ascii_uppercase() {
            let lower = r.to_ascii_lowercase();
            let old = self.regs.remove(&lower).unwrap_or_default();
            self.regs.insert(
                lower,
                Reg {
                    text: old.text + &text,
                    linewise: false,
                },
            );
        } else {
            self.regs.insert(
                r,
                Reg {
                    text,
                    linewise: false,
                },
            );
        }
    }

    fn record(&mut self, key: Key) {
        if let Some((_, keys)) = &mut self.recording {
            if keys.len() < MAX_RECORD {
                keys.push(key);
            } else {
                self.recording = None;
                self.message = Some("Recording stopped: the macro is too long".into());
            }
        }
    }

    fn finish(&mut self, ed: Ed, before: (Mode, Sel)) -> Outcome {
        let cur = ed.cur.min(ed.c.len());
        if matches!(self.mode, Mode::Visual | Mode::VisualLine) {
            self.head = cur;
            self.anchor = self.anchor.min(ed.c.len());
        }
        let shown = self.display(&ed.c, cur);
        let entered = matches!(self.mode, Mode::Insert | Mode::Replace)
            && !matches!(before.0, Mode::Insert | Mode::Replace);
        let undo = if ed.command_edit || entered {
            if matches!(self.mode, Mode::Insert | Mode::Replace) {
                Undo::Open
            } else {
                Undo::Step
            }
        } else {
            Undo::Typing
        };
        let text = ed.dirty.then(|| ed.c.iter().collect::<String>());
        let sel = (text.is_some() || shown != before.1).then_some(shown);
        Outcome {
            pass: ed.pass,
            text,
            undo,
            sel,
            cursor: cur,
            actions: ed.actions,
        }
    }

    // ------------------------------------------------------------ mappings

    fn map_applies(&self, m: &Map) -> bool {
        match self.mode {
            Mode::Insert => m.insert && !self.insert_reg,
            Mode::Visual | Mode::VisualLine => m.visual && self.pending_is_prefix(),
            Mode::Normal => m.normal && self.pending_is_prefix(),
            _ => false,
        }
    }
    /// Mappings apply at the start of a command (after a count or register).
    fn pending_is_prefix(&self) -> bool {
        match parse_prefix_len(&self.pending) {
            Some(n) => n == self.pending.len(),
            None => false,
        }
    }

    fn feed(&mut self, ed: &mut Ed, key: Key, depth: usize, live: bool) {
        if ed.stop {
            return;
        }
        if self.maps.is_empty() || !self.maps.iter().any(|m| self.map_applies(m)) {
            if self.map_keys.is_empty() {
                return self.dispatch(ed, key, live);
            }
        }
        self.map_keys.push(key);
        loop {
            let seq = self.map_keys.clone();
            let mut exact = None;
            let mut longer = false;
            for m in self.maps.iter().filter(|m| self.map_applies(m)) {
                if m.lhs == seq {
                    exact = Some(m.clone());
                } else if m.lhs.len() > seq.len() && m.lhs.starts_with(&seq) {
                    longer = true;
                }
            }
            if longer {
                return;
            }
            if let Some(m) = exact {
                self.map_keys.clear();
                if depth >= MAX_MAP_DEPTH {
                    self.say("A mapping maps to itself too deeply");
                    ed.stop = true;
                    return;
                }
                return self.expand(ed, &m, depth + 1);
            }
            let first = self.map_keys.remove(0);
            let last = self.map_keys.is_empty();
            self.dispatch(ed, first, live && last);
            if self.map_keys.is_empty() || ed.stop {
                return;
            }
        }
    }

    fn expand(&mut self, ed: &mut Ed, m: &Map, depth: usize) {
        for &k in &m.rhs {
            if ed.stop || ed.budget == 0 {
                return;
            }
            ed.budget -= 1;
            if m.noremap {
                self.dispatch(ed, k, false);
            } else {
                self.feed(ed, k, depth, false);
            }
        }
    }

    fn dispatch(&mut self, ed: &mut Ed, key: Key, live: bool) {
        if ed.stop {
            return;
        }
        if ed.replaying {
            ed.work = ed.work.saturating_add(ed.c.len() / 4 + 1);
            if ed.work > WORK_LIMIT {
                self.say("Stopped: this macro needs too much work on so long a note");
                ed.stop = true;
                return;
            }
        }
        match self.mode {
            Mode::Insert => self.insert_key(ed, key, live),
            Mode::Replace => self.replace_key(ed, key),
            Mode::Command => self.cmdline_key(ed, key),
            Mode::Normal | Mode::Visual | Mode::VisualLine => self.normal_key(ed, key),
        }
    }

    // ------------------------------------------------------------ Normal and Visual

    fn normal_key(&mut self, ed: &mut Ed, key: Key) {
        let visual = matches!(self.mode, Mode::Visual | Mode::VisualLine);
        if matches!(key, Key::Esc | Key::Ctrl('c')) {
            self.pending.clear();
            if visual {
                self.leave_visual(&ed.c);
                self.mode = Mode::Normal;
                ed.cur = clamp_normal(&ed.c, ed.cur);
            }
            self.back_to_insert(ed);
            return;
        }
        if key == Key::Char('q') && self.pending.is_empty() && self.recording.is_some() {
            self.stop_recording();
            return;
        }
        self.pending.push(key);
        if self.pending.len() > MAX_PENDING {
            self.pending.clear();
            return;
        }
        match parse(&self.pending, visual) {
            Parse::More => {}
            Parse::Bad => {
                self.pending.clear();
                self.back_to_insert(ed);
            }
            Parse::Done(cmd) => {
                self.pending.clear();
                self.exec(ed, cmd);
                self.back_to_insert(ed);
            }
        }
    }

    /// After Ctrl-O's one command: Insert mode again.
    fn back_to_insert(&mut self, ed: &mut Ed) {
        if self.insert_return && self.mode == Mode::Normal && self.pending.is_empty() {
            self.insert_return = false;
            self.begin_insert(ed, None, 1, false);
        }
    }

    fn leave_visual(&mut self, c: &[char]) {
        let mode = self.mode;
        let (a, h) = (self.anchor.min(c.len()), self.head.min(c.len()));
        let (lo, hi) = (a.min(h), a.max(h));
        let (la, lh) = (line_col(c, a), line_col(c, h));
        let (llo, lhi) = (line_col(c, lo), line_col(c, hi));
        let st = self.note_state();
        st.visual = Some((mode, la, lh));
        st.marks.insert('<', llo);
        st.marks.insert('>', lhi);
    }

    fn count1(cmd: &Cmd) -> usize {
        cmd.count.unwrap_or(1).max(1)
    }

    fn exec(&mut self, ed: &mut Ed, cmd: Cmd) {
        let n = Self::count1(&cmd);
        let visual = matches!(self.mode, Mode::Visual | Mode::VisualLine);
        match cmd.act.clone() {
            Act::Move(Motion::Prompt(kind)) => {
                self.open_cmdline(kind, None);
                if let Some(line) = &mut self.cmd {
                    line.count = cmd.count;
                }
            }
            Act::Move(m) => {
                let from = ed.cur;
                if let Some(to) = self.motion(ed, &m, cmd.count, false) {
                    if m.jumps() {
                        self.push_jump(&ed.c, from);
                    }
                    ed.cur = if visual {
                        to.min(ed.len())
                    } else {
                        clamp_normal(&ed.c, to)
                    };
                    if !m.vertical() {
                        self.want = if matches!(m, Motion::LineEnd | Motion::RowEnd) {
                            Some(usize::MAX)
                        } else {
                            None
                        };
                    }
                }
            }
            Act::Object(obj) => {
                if let Some(span) = self.object(ed, obj, n) {
                    if span.end > span.start {
                        if span.linewise && self.mode == Mode::Visual {
                            self.mode = Mode::VisualLine;
                        }
                        self.anchor = span.start;
                        ed.cur = if span.linewise {
                            span.end
                        } else {
                            cluster_start(&ed.c, span.end - 1)
                        };
                    }
                }
            }
            Act::Op(op, target) => self.operate(ed, &cmd, op, target),
            Act::Put {
                after,
                cursor_after,
            } => {
                if self.put(ed, cmd.reg, n, after, cursor_after) {
                    self.set_change(ed, &cmd, None);
                }
            }
            Act::ReplaceChar(k) => {
                if self.replace_chars(ed, k, n, visual) {
                    self.set_change(ed, &cmd, None);
                }
            }
            Act::Join(spaces) => {
                if visual {
                    let span = self.visual_span(ed, true);
                    let lines = line_of(&ed.c, span.end) + 1 - line_of(&ed.c, span.start);
                    ed.cur = span.start;
                    self.exit_visual(ed);
                    self.join(ed, lines.max(2), spaces);
                } else if self.join(ed, n.max(2), spaces) {
                    self.set_change(ed, &cmd, None);
                }
            }
            Act::Tilde => {
                let le = line_end(&ed.c, ed.cur);
                let mut e = ed.cur;
                for _ in 0..n {
                    if e >= le {
                        break;
                    }
                    e = cluster_end(&ed.c, e);
                }
                if e > ed.cur {
                    let s = ed.cur;
                    let changed: Vec<char> =
                        ed.c[s..e].iter().flat_map(|&ch| toggle_case(ch)).collect();
                    let len = changed.len();
                    if ed.splice(s, e, &changed, true) {
                        ed.cur = clamp_normal(&ed.c, s + len);
                        self.set_change(ed, &cmd, None);
                    }
                }
            }
            Act::Insert(at) => {
                if visual {
                    return;
                }
                self.insert_at(ed, at, n, Some(cmd));
            }
            Act::ReplaceMode => {
                self.mode = Mode::Replace;
                self.replace = Some(ReplaceSession {
                    count: n,
                    cmd: Some(cmd),
                    ..Default::default()
                });
            }
            Act::Visual(mode) => {
                if visual {
                    if self.mode == mode {
                        self.leave_visual(&ed.c);
                        self.mode = Mode::Normal;
                        ed.cur = clamp_normal(&ed.c, ed.cur);
                    } else {
                        self.mode = mode;
                    }
                } else {
                    self.mode = mode;
                    self.anchor = ed.cur;
                }
            }
            Act::Reselect => {
                if let Some((mode, a, h)) = self.note_state().visual {
                    if visual {
                        self.leave_visual(&ed.c);
                    }
                    self.mode = if mode == Mode::VisualLine {
                        Mode::VisualLine
                    } else {
                        Mode::Visual
                    };
                    self.anchor = pos_of(&ed.c, a);
                    ed.cur = pos_of(&ed.c, h);
                } else {
                    self.say("No earlier selection");
                }
            }
            Act::SwapEnds => {
                std::mem::swap(&mut self.anchor, &mut ed.cur);
                ed.cur = ed.cur.min(ed.len());
            }
            Act::Undo => {
                ed.actions.push(Action::Undo(n.min(1000)));
                ed.stop = ed.replaying;
            }
            Act::Redo => {
                ed.actions.push(Action::Redo(n.min(1000)));
                ed.stop = ed.replaying;
            }
            Act::Repeat => self.repeat(ed, cmd.count),
            Act::Record(r) => {
                if self.recording.is_none() {
                    self.recording = Some((r, Vec::new()));
                }
            }
            Act::Play(r) => self.play(ed, r, n),
            Act::SetMark(m) => {
                let at = line_col(&ed.c, ed.cur);
                let m = if m == '\'' { '`' } else { m };
                self.note_state().marks.insert(m, at);
            }
            Act::Increment(sign) => {
                if visual {
                    return;
                }
                if self.increment(ed, sign.saturating_mul(n as i64)) {
                    self.set_change(ed, &cmd, None);
                }
            }
            Act::Prompt => {
                let vis = visual.then_some(self.mode);
                if visual {
                    self.leave_visual(&ed.c);
                    self.mode = Mode::Normal;
                }
                self.open_cmdline(':', None);
                if let Some(c) = &mut self.cmd {
                    if vis.is_some() {
                        c.text = "'<,'>".into();
                    } else if let Some(k) = cmd.count {
                        c.text = if k == 1 {
                            ".".into()
                        } else {
                            format!(".,.+{}", k - 1)
                        };
                    }
                }
            }
            Act::Scroll(s) => self.scroll(ed, s, cmd.count),
            Act::Jump(fwd) => {
                for _ in 0..n.min(MAX_JUMPS) {
                    let at = line_col(&ed.c, ed.cur);
                    let st = self.note_state();
                    let to = if fwd {
                        if st.jump_at + 1 < st.jumps.len() {
                            st.jump_at += 1;
                            Some(st.jumps[st.jump_at])
                        } else {
                            None
                        }
                    } else {
                        if st.jump_at >= st.jumps.len() {
                            st.jumps.retain(|j| j.0 != at.0);
                            st.jumps.push(at);
                            st.jump_at = st.jumps.len() - 1;
                        }
                        if st.jump_at == 0 {
                            None
                        } else {
                            st.jump_at -= 1;
                            Some(st.jumps[st.jump_at])
                        }
                    };
                    match to {
                        Some(p) => ed.cur = clamp_normal(&ed.c, pos_of(&ed.c, p)),
                        None => break,
                    }
                }
            }
            Act::WriteQuit => ed.actions.extend([Action::Save, Action::Close]),
            Act::Quit => ed.actions.push(Action::Close),
            Act::RepeatSub => self.ex(ed, "&"),
            Act::VisualInsert(append) => {
                let span = self.visual_span(ed, false);
                self.exit_visual(ed);
                let at = if append { span.end } else { span.start };
                ed.cur = at.min(ed.len());
                self.begin_insert(ed, None, 1, false);
            }
        }
    }

    fn exit_visual(&mut self, ed: &mut Ed) {
        if matches!(self.mode, Mode::Visual | Mode::VisualLine) {
            self.leave_visual(&ed.c);
            self.mode = Mode::Normal;
        }
    }

    // ------------------------------------------------------------ motions

    fn push_jump(&mut self, c: &[char], from: usize) {
        let at = line_col(c, from);
        let st = self.note_state();
        st.jumps.retain(|j| j.0 != at.0);
        st.jumps.push(at);
        if st.jumps.len() > MAX_JUMPS {
            st.jumps.remove(0);
        }
        st.jump_at = st.jumps.len();
        st.marks.insert('`', at);
    }

    fn want_col(&mut self, c: &[char], p: usize) -> usize {
        *self
            .want
            .get_or_insert_with(|| vcol(c, line_start(c, p), p))
    }

    /// Where `m` (with `count`) leads from the caret; `None` when it can't
    /// move. `op` is true for an operator's motion.
    fn motion(&mut self, ed: &mut Ed, m: &Motion, count: Option<usize>, op: bool) -> Option<usize> {
        use Motion as M;
        let n = count.unwrap_or(1).max(1);
        let visual = matches!(self.mode, Mode::Visual | Mode::VisualLine);
        let p = ed.cur.min(ed.len());
        let len = ed.len();
        let ls = line_start(&ed.c, p);
        let le = line_end(&ed.c, p);
        let c = &ed.c;
        let to = match m {
            M::Left => {
                let mut q = p;
                for _ in 0..n {
                    if q <= ls {
                        break;
                    }
                    q = cluster_start(c, q - 1);
                }
                (q != p).then_some(q)?
            }
            M::Right => {
                let limit = if op { le } else { clamp_normal(c, le) };
                let mut q = p;
                for _ in 0..n {
                    if q >= limit {
                        break;
                    }
                    q = cluster_end(c, q).min(limit);
                }
                (q != p).then_some(q)?
            }
            M::Up | M::Down => {
                let line = line_of(c, p);
                let last = line_count(c) - 1;
                let target = if *m == M::Up {
                    line.checked_sub(n.min(line).max(1))?
                } else {
                    if line >= last {
                        return None;
                    }
                    (line + n).min(last)
                };
                let want = self.want_col(c, p);
                let ts = line_at(c, target);
                let te = line_end(c, ts);
                if want == usize::MAX {
                    te
                } else {
                    at_vcol(c, ts, te, want)
                }
            }
            M::RowUp | M::RowDown | M::RowStart | M::RowEnd => {
                let rows = ed.rows();
                let c = &ed.c;
                let r = row_of(&rows.starts, p);
                let row_end = |r: usize| {
                    let s = rows.starts[r];
                    let mut e = rows.starts.get(r + 1).copied().unwrap_or(len);
                    if e > s && c.get(e - 1) == Some(&'\n') {
                        e -= 1;
                    }
                    e
                };
                match m {
                    M::RowStart => rows.starts[r],
                    M::RowEnd => {
                        let e = row_end(r);
                        if e > rows.starts[r] {
                            cluster_start(c, e - 1)
                        } else {
                            e
                        }
                    }
                    _ => {
                        let target = if *m == M::RowUp {
                            r.checked_sub(n.min(r).max(1))?
                        } else {
                            if r + 1 >= rows.starts.len() {
                                return None;
                            }
                            (r + n).min(rows.starts.len() - 1)
                        };
                        let off = p - rows.starts[r];
                        let s = rows.starts[target];
                        let e = row_end(target);
                        if e > s {
                            cluster_start(c, (s + off).min(e - 1))
                        } else {
                            s
                        }
                    }
                }
            }
            M::LineStart => ls,
            M::FirstNonBlank => first_nonblank(c, ls),
            M::LineEnd | M::LastNonBlank => {
                let line = line_of(c, p) + n - 1;
                let ts = line_at(c, line);
                let te = line_end(c, ts);
                if *m == M::LastNonBlank {
                    let mut q = te;
                    while q > ts && c[q - 1].is_whitespace() {
                        q -= 1;
                    }
                    if q > ts {
                        cluster_start(c, q - 1)
                    } else {
                        ts
                    }
                } else if visual {
                    te
                } else if te > ts {
                    cluster_start(c, te - 1)
                } else {
                    ts
                }
            }
            M::Underscore | M::NextLine | M::PrevLine => {
                let line = line_of(c, p);
                let last = line_count(c) - 1;
                let target = match m {
                    M::Underscore => (line + n - 1).min(last),
                    M::NextLine => {
                        if line >= last {
                            return None;
                        }
                        (line + n).min(last)
                    }
                    _ => line.checked_sub(n.min(line).max(1))?,
                };
                first_nonblank(c, line_at(c, target))
            }
            M::Column => at_vcol(c, ls, le, n - 1),
            M::Word(big) => {
                let mut q = p;
                for _ in 0..n {
                    let next = word_fwd(c, q, *big);
                    if next == q {
                        break;
                    }
                    q = next;
                }
                (q != p).then_some(q)?
            }
            M::WordBack(big) => {
                let mut q = p;
                for _ in 0..n {
                    q = word_back(c, q, *big);
                }
                (q != p).then_some(q)?
            }
            M::WordEnd(big) => {
                let mut q = p;
                for _ in 0..n {
                    q = word_end(c, q, *big);
                }
                (q != p || op).then_some(q)?
            }
            M::WordEndBack(big) => {
                let mut q = p;
                for _ in 0..n {
                    q = word_end_back(c, q, *big);
                }
                (q != p).then_some(q)?
            }
            M::First | M::Last => {
                let last = line_count(c) - 1;
                let line = match (m, count) {
                    (_, Some(k)) => (k - 1).min(last),
                    (M::First, None) => 0,
                    _ => last,
                };
                first_nonblank(c, line_at(c, line))
            }
            M::Percent => match count {
                Some(k) => {
                    let lines = line_count(c);
                    let line = ((k.min(100) * lines).div_ceil(100)).max(1) - 1;
                    first_nonblank(c, line_at(c, line))
                }
                None => match_bracket(c, p)?,
            },
            M::ScreenTop | M::ScreenMiddle | M::ScreenBottom => {
                let rows = ed.rows();
                let c = &ed.c;
                let total = rows.starts.len();
                let top = rows.top.min(total - 1);
                let bottom = (top + rows.height - 1).min(total - 1);
                let r = match m {
                    M::ScreenTop => (top + n - 1).min(bottom),
                    M::ScreenBottom => bottom.saturating_sub(n - 1).max(top),
                    _ => (top + bottom) / 2,
                };
                first_nonblank(c, line_start(c, rows.starts[r]))
            }
            M::Find(kind, ch) => {
                self.last_find = Some((*kind, *ch));
                find_char(c, p, *kind, *ch, n, false)?
            }
            M::RepeatFind(reverse) => {
                let (kind, ch) = self.last_find?;
                let kind = if *reverse {
                    match kind {
                        'f' => 'F',
                        'F' => 'f',
                        't' => 'T',
                        _ => 't',
                    }
                } else {
                    kind
                };
                find_char(c, p, kind, ch, n, true)?
            }
            M::ParaNext => {
                let mut q = p;
                for _ in 0..n {
                    q = para_next(c, q);
                }
                q
            }
            M::ParaPrev => {
                let mut q = p;
                for _ in 0..n {
                    q = para_prev(c, q);
                }
                q
            }
            M::SentNext | M::SentPrev => {
                let starts = sentence_starts(c);
                let k = starts.partition_point(|&s| s <= p);
                if *m == M::SentNext {
                    starts.get(k + n - 1).copied().unwrap_or(len)
                } else {
                    let before = starts.partition_point(|&s| s < p);
                    before.checked_sub(n).map_or(0, |i| starts[i])
                }
            }
            M::SearchNext(reverse) => {
                let s = self.search.clone();
                let Some(s) = s else {
                    self.say("No earlier search");
                    return None;
                };
                self.highlight = true;
                let forward = s.forward != *reverse;
                self.find_text(ed, &s, p, forward, n)?
            }
            M::Star(forward, whole) => {
                let (ws, we) = word_under(c, p).or_else(|| {
                    self.say("No word under the caret");
                    None
                })?;
                let word: String = ed.c[ws..we].iter().collect();
                let s = Search {
                    pattern: word.clone(),
                    forward: *forward,
                    whole: *whole,
                    ignore: true,
                };
                self.search = Some(s.clone());
                self.highlight = true;
                self.push_search_history(word);
                self.find_text(ed, &s, ws, *forward, n)?
            }
            M::Search(forward, pattern) => {
                let pattern = if pattern.is_empty() {
                    match &self.search {
                        Some(s) => s.pattern.clone(),
                        None => {
                            self.say("No earlier search");
                            return None;
                        }
                    }
                } else {
                    pattern.clone()
                };
                let ignore = !pattern.chars().any(char::is_uppercase);
                let s = Search {
                    pattern,
                    forward: *forward,
                    whole: false,
                    ignore,
                };
                self.search = Some(s.clone());
                self.highlight = true;
                self.find_text(ed, &s, p, *forward, n)?
            }
            M::Mark(ch, exact) => {
                let st = self.notes.get(&self.note);
                let at = match ch {
                    '\'' | '`' => st.and_then(|s| s.marks.get(&'`')).copied(),
                    _ => st.and_then(|s| s.marks.get(ch)).copied(),
                };
                let Some(at) = at else {
                    self.say("That mark isn't set");
                    return None;
                };
                let q = pos_of(&ed.c, at);
                if *exact {
                    q
                } else {
                    first_nonblank(&ed.c, line_start(&ed.c, q))
                }
            }
            M::Prompt(_) => return None,
        };
        Some(to.min(ed.len()))
    }

    fn find_text(
        &mut self,
        ed: &mut Ed,
        s: &Search,
        p: usize,
        forward: bool,
        n: usize,
    ) -> Option<usize> {
        let needle = ex::Needle::new(&s.pattern, s.ignore, s.whole)?;
        ed.work = ed.work.saturating_add(ed.c.len());
        let all = needle.all(&ed.c, 1_000_000);
        if all.is_empty() {
            self.say(format!("Pattern not found: {}", s.pattern));
            return None;
        }
        let k = all.len();
        let idx = if forward {
            let first = all.partition_point(|&x| x <= p);
            let i = first + n - 1;
            if i >= k {
                self.say("Search went past the end and continued at the top");
            }
            i % k
        } else {
            let before = all.partition_point(|&x| x < p);
            let i = before as i64 - n as i64;
            if i < 0 {
                self.say("Search went past the top and continued at the end");
            }
            i.rem_euclid(k as i64) as usize
        };
        Some(all[idx])
    }

    fn push_search_history(&mut self, s: String) {
        self.searches.retain(|x| *x != s);
        self.searches.push(s);
        if self.searches.len() > MAX_HISTORY {
            self.searches.remove(0);
        }
    }

    // ------------------------------------------------------------ objects and spans

    fn object(&mut self, ed: &mut Ed, obj: Obj, n: usize) -> Option<Span> {
        let c = &ed.c;
        let p = ed.cur.min(c.len());
        match obj.kind {
            ObjKind::Word(big) => word_object(c, p, n, big, obj.around),
            ObjKind::Sentence => sentence_object(c, p, n, obj.around),
            ObjKind::Para => {
                let (a, b) = para_object(c, p, n, obj.around);
                Some(lines_span(c, a, b))
            }
            ObjKind::Quote(q) => quote_object(c, p, q, obj.around),
            ObjKind::Bracket(o, z) => {
                // In Visual mode, a selection that already is the object
                // grows to the next level out.
                let mut level = n;
                if matches!(self.mode, Mode::Visual) && self.anchor != p {
                    let (lo, hi) = (self.anchor.min(p), self.anchor.max(p) + 1);
                    if let Some(s) = bracket_object(c, p, o, z, level, obj.around) {
                        if s.start == lo && s.end == hi {
                            level += 1;
                        }
                    }
                }
                bracket_object(c, p, o, z, level, obj.around)
            }
            ObjKind::Tag => tag_object(c, p, n, obj.around),
        }
    }

    /// The selection as a span (`lines` forces whole lines).
    fn visual_span(&self, ed: &Ed, lines: bool) -> Span {
        let c = &ed.c;
        let n = c.len();
        let (a, h) = (self.anchor.min(n), ed.cur.min(n));
        let (lo, hi) = (a.min(h), a.max(h));
        if lines || self.mode == Mode::VisualLine {
            lines_span(c, line_of(c, lo), line_of(c, hi))
        } else {
            Span::chars(lo, cluster_end(c, hi).min(n).max(hi))
        }
    }

    fn motion_span(&self, c: &[char], from: usize, to: usize, m: &Motion) -> Span {
        let (linewise, inclusive) = m.kind();
        if linewise {
            return lines_span(c, line_of(c, from.min(to)), line_of(c, from.max(to)));
        }
        let (s, e0) = (from.min(to), from.max(to));
        let mut e = if inclusive && e0 < c.len() && c[e0] != '\n' {
            cluster_end(c, e0)
        } else {
            e0
        };
        if !inclusive
            && e > s
            && e < c.len()
            && line_start(c, e) == e
            && line_of(c, s) < line_of(c, e)
        {
            // An exclusive motion ending at a line's start ends on the
            // line before; from the first non-blank it takes whole lines.
            let ls = line_start(c, s);
            if s <= first_nonblank(c, ls) && !matches!(m, Motion::Word(_)) {
                return lines_span(c, line_of(c, s), line_of(c, e - 1));
            }
            e -= 1;
        }
        Span::chars(s, e)
    }

    // ------------------------------------------------------------ operators

    fn operate(&mut self, ed: &mut Ed, cmd: &Cmd, op: Op, target: Target) {
        let n = Self::count1(cmd);
        let from = ed.cur;
        let mut times = 1;
        let mut size = None;
        let span = match &target {
            Target::Lines => {
                let l = line_of(&ed.c, ed.cur);
                let last = line_count(&ed.c) - 1;
                if l + n - 1 > last && matches!(op, Op::Indent | Op::Outdent) && n > 1 {
                    lines_span(&ed.c, l, last)
                } else {
                    lines_span(&ed.c, l, (l + n - 1).min(last))
                }
            }
            Target::Visual | Target::VisualLines => {
                times = n;
                let s = self.visual_span(ed, matches!(target, Target::VisualLines));
                size = Some(visual_size(&ed.c, &s, self.mode));
                self.exit_visual(ed);
                ed.cur = s.start;
                s
            }
            Target::Object(obj) => {
                let Some(s) = self.object(ed, *obj, n) else {
                    return;
                };
                s
            }
            Target::Motion(Motion::Prompt(kind)) => {
                self.open_cmdline(*kind, Some(cmd.clone()));
                return;
            }
            Target::Motion(m) => {
                // `cw` changes to the word's end (not the blanks after it).
                let m = match (op, m) {
                    (Op::Change, Motion::Word(big))
                        if ed.cur < ed.len() && !ed.c[ed.cur].is_whitespace() =>
                    {
                        Motion::WordEnd(*big)
                    }
                    _ => m.clone(),
                };
                let at = if let Motion::WordEnd(big) = m {
                    // From a word's last character `e` would leave it.
                    if matches!(
                        cmd.act,
                        Act::Op(Op::Change, Target::Motion(Motion::Word(_)))
                    ) {
                        let mut q = ed.cur;
                        for k in 0..n {
                            let at_end =
                                q + 1 >= ed.len() || class(ed.c[q + 1], big) != class(ed.c[q], big);
                            q = if k == 0 && at_end {
                                q
                            } else {
                                word_end(&ed.c, q, big)
                            };
                        }
                        Some(q)
                    } else {
                        self.motion(ed, &m, cmd.count, true)
                    }
                } else {
                    self.motion(ed, &m, cmd.count, true)
                };
                let Some(to) = at else {
                    return;
                };
                if m.jumps() {
                    self.push_jump(&ed.c, from);
                }
                self.motion_span(&ed.c, from, to, &m)
            }
        };
        if self.apply_op(ed, op, span, cmd.reg, times, from) && op != Op::Yank {
            self.set_change(ed, cmd, size);
        }
    }

    /// Run an operator over `span`. False when nothing could be done.
    fn apply_op(
        &mut self,
        ed: &mut Ed,
        op: Op,
        span: Span,
        reg: Option<char>,
        times: usize,
        from: usize,
    ) -> bool {
        let n = ed.len();
        let (s, e) = (span.start.min(n), span.end.min(n).max(span.start.min(n)));
        let taken: String = if span.linewise {
            let mut t: String = ed.c[s..e].iter().collect();
            if !t.ends_with('\n') {
                t.push('\n');
            }
            t
        } else {
            ed.c[s..e].iter().collect()
        };
        match op {
            Op::Yank => {
                self.store(ed, reg, taken, span.linewise, true);
                if span.linewise {
                    if line_of(&ed.c, s) != line_of(&ed.c, from) && s < from {
                        let want = vcol(&ed.c, line_start(&ed.c, from), from);
                        ed.cur = clamp_normal(&ed.c, at_vcol(&ed.c, s, line_end(&ed.c, s), want));
                    }
                } else {
                    ed.cur = clamp_normal(&ed.c, s);
                }
                self.note_state().marks.insert('[', line_col(&ed.c, s));
                true
            }
            Op::Delete => {
                if e == s && !span.linewise {
                    return false;
                }
                self.store(ed, reg, taken, span.linewise, false);
                if span.linewise {
                    let (ds, de) = if e < n {
                        (s, e + 1)
                    } else if s > 0 {
                        (s - 1, e)
                    } else {
                        (0, e)
                    };
                    if !ed.splice(ds, de, &[], true) {
                        return false;
                    }
                    let at = ds.min(ed.len());
                    let ls = line_start(&ed.c, if e < n { at } else { at.min(ed.len()) });
                    ed.cur = clamp_normal(&ed.c, first_nonblank(&ed.c, ls));
                } else {
                    if !ed.splice(s, e, &[], true) {
                        return false;
                    }
                    ed.cur = clamp_normal(&ed.c, s);
                }
                self.mark_change(&ed.c, ed.cur);
                true
            }
            Op::Change => {
                self.store(ed, reg, taken, span.linewise, false);
                if span.linewise {
                    let indent: Vec<char> = ed.c[s..first_nonblank(&ed.c, s).min(e)].to_vec();
                    let k = indent.len();
                    if !ed.splice(s, e, &indent, true) {
                        return false;
                    }
                    ed.cur = s + k;
                } else {
                    if !ed.splice(s, e, &[], true) {
                        return false;
                    }
                    ed.cur = s;
                }
                ed.command_edit = true;
                self.begin_insert(ed, None, 1, false);
                true
            }
            Op::Indent | Op::Outdent => {
                let (l1, l2) = (
                    line_of(&ed.c, s),
                    line_of(&ed.c, e.saturating_sub(1).max(s)),
                );
                let ls = line_at(&ed.c, l1);
                let le = line_end(&ed.c, line_at(&ed.c, l2));
                let unit: Vec<char> = self.options.indent.chars().collect();
                let width = if unit == ['\t'] {
                    TAB
                } else {
                    unit.len().max(1)
                };
                let mut out: Vec<char> = Vec::with_capacity(le - ls + 16);
                for line in ed.c[ls..le].split(|&x| x == '\n') {
                    let mut l: Vec<char> = line.to_vec();
                    for _ in 0..times.min(100) {
                        if op == Op::Indent {
                            if !l.is_empty() {
                                l.splice(0..0, unit.iter().copied());
                            }
                        } else if l.first() == Some(&'\t') {
                            l.remove(0);
                        } else {
                            let k = l.iter().take(width).take_while(|&&x| x == ' ').count();
                            l.drain(..k);
                        }
                    }
                    out.extend(l);
                    out.push('\n');
                }
                out.pop();
                if out[..] == ed.c[ls..le] {
                    ed.cur = clamp_normal(&ed.c, first_nonblank(&ed.c, ls));
                    return true;
                }
                if !ed.splice(ls, le, &out, true) {
                    return false;
                }
                ed.cur = clamp_normal(&ed.c, first_nonblank(&ed.c, ls));
                true
            }
            Op::Lower | Op::Upper | Op::Toggle => {
                let mapped: Vec<char> = ed.c[s..e]
                    .iter()
                    .flat_map(|&ch| match op {
                        Op::Lower => ch.to_lowercase().collect::<Vec<_>>(),
                        Op::Upper => ch.to_uppercase().collect(),
                        _ => toggle_case(ch),
                    })
                    .collect();
                if mapped[..] != ed.c[s..e] && !ed.splice(s, e, &mapped, true) {
                    return false;
                }
                ed.cur = clamp_normal(&ed.c, s);
                true
            }
        }
    }

    fn mark_change(&mut self, c: &[char], at: usize) {
        let lc = line_col(c, at);
        self.note_state().marks.insert('.', lc);
    }

    // ------------------------------------------------------------ registers

    /// Keep `text` in a register, as a yank or a delete.
    fn store(&mut self, ed: &mut Ed, reg: Option<char>, text: String, linewise: bool, yank: bool) {
        let r = Reg { text, linewise };
        match reg {
            Some('_') => return,
            Some(ch @ 'a'..='z') => {
                self.regs.insert(ch, r.clone());
            }
            Some(ch @ 'A'..='Z') => {
                let lower = ch.to_ascii_lowercase();
                let old = self.regs.remove(&lower).unwrap_or_default();
                let joined = if old.linewise || r.linewise {
                    let mut t = old.text;
                    if !t.is_empty() && !t.ends_with('\n') {
                        t.push('\n');
                    }
                    t.push_str(&r.text);
                    if !t.ends_with('\n') {
                        t.push('\n');
                    }
                    Reg {
                        text: t,
                        linewise: true,
                    }
                } else {
                    Reg {
                        text: old.text + &r.text,
                        linewise: false,
                    }
                };
                let joined = if joined.text.chars().count() > MAX_CHARS {
                    self.say("That register is full");
                    Reg::default()
                } else {
                    joined
                };
                self.regs.insert(lower, joined.clone());
                self.regs.insert('"', joined);
                return;
            }
            Some('+' | '*') => ed.actions.push(Action::Clipboard(r.text.clone())),
            Some(ch @ ('0'..='9' | '-' | '"')) => {
                self.regs.insert(ch, r.clone());
            }
            Some(_) => {}
            None if yank => {
                self.regs.insert('0', r.clone());
            }
            None if linewise || r.text.contains('\n') => {
                for k in (1..9).rev() {
                    let from = char::from(b'0' + k);
                    let to = char::from(b'0' + k + 1);
                    if let Some(v) = self.regs.remove(&from) {
                        self.regs.insert(to, v);
                    }
                }
                self.regs.insert('1', r.clone());
            }
            None => {
                self.regs.insert('-', r.clone());
            }
        }
        self.regs.insert('"', r);
    }

    fn read_reg(&mut self, ed: &mut Ed, reg: Option<char>) -> Option<Reg> {
        let r = reg.unwrap_or('"');
        match r {
            '_' => Some(Reg::default()),
            '+' | '*' => ed.host.clipboard().map(|t| {
                let t = t.replace("\r\n", "\n");
                let linewise = t.ends_with('\n');
                Reg { text: t, linewise }
            }),
            '/' => self.search.as_ref().map(|s| Reg {
                text: s.pattern.clone(),
                linewise: false,
            }),
            ':' => self.last_ex.clone().map(|t| Reg {
                text: t,
                linewise: false,
            }),
            'A'..='Z' => self.regs.get(&r.to_ascii_lowercase()).cloned(),
            _ => self.regs.get(&r).cloned(),
        }
    }

    fn put(
        &mut self,
        ed: &mut Ed,
        reg: Option<char>,
        n: usize,
        after: bool,
        cursor_after: bool,
    ) -> bool {
        let visual = matches!(self.mode, Mode::Visual | Mode::VisualLine);
        let Some(r) = self.read_reg(ed, reg).filter(|r| !r.text.is_empty()) else {
            self.say(format!("Register {} is empty", reg.unwrap_or('"')));
            return false;
        };
        let one: Vec<char> = r.text.chars().collect();
        if one.len().saturating_mul(n) > MAX_CHARS {
            self.say("That would make the note too long");
            return false;
        }
        let mut body: Vec<char> = Vec::with_capacity(one.len() * n);
        for _ in 0..n {
            body.extend_from_slice(&one);
        }
        if visual {
            let span = self.visual_span(ed, false);
            self.exit_visual(ed);
            let (s, e) = (span.start, span.end);
            let old: String = ed.c[s..e].iter().collect();
            let ins: Vec<char> = match (r.linewise, span.linewise) {
                (true, false) => {
                    let mut v = vec!['\n'];
                    v.extend(body.iter().take(body.len().saturating_sub(1)));
                    v.push('\n');
                    v
                }
                (false, true) => {
                    let mut v = body.clone();
                    if e < ed.len() || !span.linewise {
                        v.push('\n');
                    }
                    v
                }
                _ => body.clone(),
            };
            let (s2, e2) = if span.linewise && e < ed.len() {
                (s, e + 1)
            } else {
                (s, e)
            };
            let ins = if r.linewise && span.linewise && e2 == e && !ins.is_empty() {
                ins[..ins.len() - 1].to_vec()
            } else {
                ins
            };
            let k = ins.len();
            if !ed.splice(s2, e2, &ins, true) {
                return false;
            }
            self.store(ed, None, old, span.linewise, false);
            ed.cur = if r.linewise {
                clamp_normal(
                    &ed.c,
                    first_nonblank(&ed.c, line_start(&ed.c, s + 1.min(k))),
                )
            } else {
                clamp_normal(&ed.c, (s + k).saturating_sub(1))
            };
            return true;
        }
        let p = ed.cur.min(ed.len());
        if r.linewise {
            let len = ed.len();
            let (at, ins, first) = if after {
                let le = line_end(&ed.c, p);
                if le < len {
                    (le + 1, body.clone(), le + 1)
                } else {
                    let mut v = vec!['\n'];
                    v.extend(body.iter().take(body.len().saturating_sub(1)));
                    (len, v, len + 1)
                }
            } else {
                let ls = line_start(&ed.c, p);
                (ls, body.clone(), ls)
            };
            let k = ins.len();
            if !ed.splice(at, at, &ins, true) {
                return false;
            }
            ed.cur = if cursor_after {
                (at + k).min(ed.len())
            } else {
                clamp_normal(&ed.c, first_nonblank(&ed.c, first.min(ed.len())))
            };
            self.note_state()
                .marks
                .insert('[', (line_of(&ed.c, first.min(ed.len())), 0));
        } else {
            let at = if after && p < ed.len() && ed.c[p] != '\n' {
                cluster_end(&ed.c, p)
            } else {
                p
            };
            let k = body.len();
            let multi = body.contains(&'\n');
            if !ed.splice(at, at, &body, true) {
                return false;
            }
            ed.cur = if cursor_after {
                at + k
            } else if multi {
                at
            } else {
                clamp_normal(&ed.c, (at + k).saturating_sub(1))
            };
        }
        self.mark_change(&ed.c, ed.cur);
        true
    }

    // ------------------------------------------------------------ small edits

    fn replace_chars(&mut self, ed: &mut Ed, k: Key, n: usize, visual: bool) -> bool {
        let ch = match k {
            Key::Char(c) => c,
            Key::Tab => '\t',
            Key::Enter => '\n',
            _ => return false,
        };
        if visual {
            let span = self.visual_span(ed, false);
            self.exit_visual(ed);
            let out: Vec<char> = ed.c[span.start..span.end]
                .iter()
                .map(|&x| if x == '\n' { x } else { ch })
                .collect();
            if !ed.splice(span.start, span.end, &out, true) {
                return false;
            }
            ed.cur = clamp_normal(&ed.c, span.start);
            return true;
        }
        let p = ed.cur;
        let le = line_end(&ed.c, p);
        let mut e = p;
        for _ in 0..n {
            if e >= le {
                return false;
            }
            e = cluster_end(&ed.c, e);
        }
        let with: Vec<char> = if ch == '\n' { vec!['\n'] } else { vec![ch; n] };
        let k = with.len();
        if !ed.splice(p, e, &with, true) {
            return false;
        }
        ed.cur = if ch == '\n' {
            first_nonblank(&ed.c, p + 1)
        } else {
            p + k - 1
        };
        ed.cur = clamp_normal(&ed.c, ed.cur);
        true
    }

    /// `J` (with spaces) and `gJ`: join `lines` lines in one edit.
    fn join(&mut self, ed: &mut Ed, lines: usize, spaces: bool) -> bool {
        let c = &ed.c;
        let ls = line_start(c, ed.cur);
        let mut out: Vec<char> = Vec::new();
        let mut le = line_end(c, ls);
        if le >= c.len() {
            return false;
        }
        out.extend_from_slice(&c[ls..le]);
        let mut caret = ls + out.len();
        let mut end = le;
        for _ in 1..lines.min(MAX_COUNT) {
            if le >= c.len() {
                break;
            }
            let mut s = le + 1;
            if spaces {
                while s < c.len() && matches!(c[s], ' ' | '\t') {
                    s += 1;
                }
            }
            let next_end = line_end(c, s);
            let empty_next = s >= next_end;
            let ends_blank = out.last().is_none_or(|x| matches!(x, ' ' | '\t'));
            caret = ls + out.len();
            if spaces && !empty_next && !ends_blank && c.get(s) != Some(&')') {
                out.push(' ');
            }
            out.extend_from_slice(&c[s..next_end]);
            le = next_end;
            end = next_end;
        }
        if !ed.splice(ls, end, &out, true) {
            return false;
        }
        ed.cur = clamp_normal(&ed.c, caret);
        true
    }

    /// Ctrl-A / Ctrl-X: change the number at or after the caret.
    fn increment(&mut self, ed: &mut Ed, delta: i64) -> bool {
        let c = &ed.c;
        let p = ed.cur;
        let (ls, le) = (line_start(c, p), line_end(c, p));
        // Every number on the line: (start, end, hex).
        let mut nums = Vec::new();
        let mut i = ls;
        while i < le {
            if c[i] == '0'
                && i + 2 < le + 1
                && matches!(c.get(i + 1), Some('x' | 'X'))
                && c.get(i + 2).is_some_and(|x| x.is_ascii_hexdigit())
                && i + 2 < le
            {
                let mut j = i + 2;
                while j < le && c[j].is_ascii_hexdigit() {
                    j += 1;
                }
                nums.push((i, j, true));
                i = j;
            } else if c[i].is_ascii_digit() {
                let mut j = i;
                while j < le && c[j].is_ascii_digit() {
                    j += 1;
                }
                let s = if i > ls && c[i - 1] == '-' { i - 1 } else { i };
                nums.push((s, j, false));
                i = j;
            } else {
                i += 1;
            }
        }
        let Some(&(s, e, hex)) = nums.iter().find(|(_, e, _)| *e > p) else {
            return false;
        };
        let token: String = c[s..e].iter().collect();
        let new: String = if hex {
            let digits = &token[2..];
            if digits.len() > 16 {
                return false;
            }
            let Ok(v) = u64::from_str_radix(digits, 16) else {
                return false;
            };
            let v = v.wrapping_add(delta as u64);
            let upper = digits.chars().any(|x| x.is_ascii_uppercase());
            let body = if upper {
                format!("{v:0width$X}", width = digits.len())
            } else {
                format!("{v:0width$x}", width = digits.len())
            };
            format!("{}{}", &token[..2], body)
        } else {
            let negative = token.starts_with('-');
            let digits = token.trim_start_matches('-');
            if digits.len() > 30 {
                return false;
            }
            let Ok(v) = digits.parse::<i128>() else {
                return false;
            };
            let v = if negative { -v } else { v };
            let r = (v + delta as i128).clamp(i64::MIN as i128, i64::MAX as i128);
            let width = if digits.len() > 1 && digits.starts_with('0') {
                digits.len()
            } else {
                0
            };
            let mag = format!("{:0width$}", r.unsigned_abs(), width = width);
            if r < 0 {
                format!("-{mag}")
            } else {
                mag
            }
        };
        let with: Vec<char> = new.chars().collect();
        let k = with.len();
        if !ed.splice(s, e, &with, true) {
            return false;
        }
        ed.cur = s + k - 1;
        true
    }

    // ------------------------------------------------------------ Insert mode

    fn insert_at(&mut self, ed: &mut Ed, at: Ins, n: usize, cmd: Option<Cmd>) {
        let p = ed.cur.min(ed.len());
        let ls = line_start(&ed.c, p);
        let le = line_end(&ed.c, p);
        let mut lines = false;
        match at {
            Ins::Before => {}
            Ins::After => {
                if p < le {
                    ed.cur = cluster_end(&ed.c, p);
                }
            }
            Ins::LineStart => ed.cur = first_nonblank(&ed.c, ls),
            Ins::Column0 => ed.cur = ls,
            Ins::LineEnd => ed.cur = le,
            Ins::Last => {
                if let Some(&lc) = self.notes.get(&self.note).and_then(|s| s.marks.get(&'^')) {
                    ed.cur = pos_of(&ed.c, lc);
                }
            }
            Ins::Below | Ins::Above => {
                // The new line keeps this line's indentation.
                lines = true;
                let indent: Vec<char> = ed.c[ls..first_nonblank(&ed.c, ls)].to_vec();
                let k = indent.len();
                let (at, ins, caret) = if at == Ins::Below {
                    let mut v = vec!['\n'];
                    v.extend(&indent);
                    (le, v, le + 1 + k)
                } else {
                    let mut v = indent;
                    v.push('\n');
                    (ls, v, ls + k)
                };
                if !ed.splice(at, at, &ins, true) {
                    return;
                }
                ed.cur = caret;
            }
        }
        self.begin_insert(ed, cmd, n, lines);
    }

    fn begin_insert(&mut self, ed: &mut Ed, cmd: Option<Cmd>, count: usize, lines: bool) {
        self.mode = Mode::Insert;
        self.insert_return = false;
        self.insert = Some(InsertSession {
            origin: ed.c.clone(),
            at: ed.cur,
            cmd,
            count: count.clamp(1, MAX_COUNT),
            lines,
        });
    }

    fn leave_insert(&mut self, ed: &mut Ed) {
        self.mode = Mode::Normal;
        let Some(s) = self.insert.take() else {
            ed.cur = clamp_normal(&ed.c, ed.cur);
            return;
        };
        let (old, new) = (&s.origin, &ed.c);
        let mut p = 0;
        while p < old.len() && p < new.len() && old[p] == new[p] {
            p += 1;
        }
        let mut k = 0;
        while k < old.len() - p
            && k < new.len() - p
            && old[old.len() - 1 - k] == new[new.len() - 1 - k]
        {
            k += 1;
        }
        ed.work = ed.work.saturating_add(old.len());
        let deleted = old.len() - p - k;
        let typed: String = new[p..new.len() - k].iter().collect();
        let back = if deleted > 0 && p + deleted == s.at {
            deleted
        } else {
            0
        };
        if s.count > 1 && !typed.is_empty() {
            let mut extra: Vec<char> = Vec::new();
            let one: Vec<char> = typed.chars().collect();
            for _ in 1..s.count {
                if s.lines {
                    extra.push('\n');
                }
                extra.extend_from_slice(&one);
                if extra.len() > MAX_CHARS {
                    break;
                }
            }
            let at = ed.cur.min(ed.len());
            let n = extra.len();
            if ed.splice(at, at, &extra, true) {
                ed.cur = at + n;
            }
        }
        self.regs.insert(
            '.',
            Reg {
                text: typed.clone(),
                linewise: false,
            },
        );
        let at = line_col(&ed.c, ed.cur);
        let st = self.note_state();
        st.marks.insert('^', at);
        st.marks.insert('.', at);
        if !self.dot {
            let cmd = s.cmd.unwrap_or(Cmd {
                reg: None,
                count: None,
                act: Act::Insert(Ins::Before),
            });
            self.last_change = Some(Change {
                cmd,
                inserted: Some(Inserted { back, text: typed }),
                visual: self.insert_visual.take(),
            });
        }
        let ls = line_start(&ed.c, ed.cur);
        if ed.cur > ls {
            ed.cur = cluster_start(&ed.c, ed.cur - 1);
        }
        ed.cur = clamp_normal(&ed.c, ed.cur);
    }

    fn insert_key(&mut self, ed: &mut Ed, key: Key, live: bool) {
        if self.insert_reg {
            self.insert_reg = false;
            if let Key::Char(r) = key {
                if let Some(reg) = self.read_reg(ed, Some(r)) {
                    let t: Vec<char> = reg.text.chars().collect();
                    let at = ed.cur;
                    if ed.splice(at, at, &t, false) {
                        ed.cur = at + t.len();
                    }
                }
            }
            return;
        }
        match key {
            Key::Esc | Key::Ctrl('c') => self.leave_insert(ed),
            Key::Ctrl('o') => {
                let cur = ed.cur;
                self.leave_insert(ed);
                ed.cur = cur.min(ed.len());
                self.insert_return = true;
            }
            Key::Ctrl('r') => self.insert_reg = true,
            Key::Ctrl('w') | Key::Ctrl('u') => {
                let c = &ed.c;
                let p = ed.cur.min(c.len());
                let ls = line_start(c, p);
                let s = if p == ls {
                    p.saturating_sub(1)
                } else if key == Key::Ctrl('u') {
                    let fnb = first_nonblank(c, ls);
                    if p > fnb {
                        fnb
                    } else {
                        ls
                    }
                } else {
                    let mut q = p;
                    while q > ls && matches!(c[q - 1], ' ' | '\t') {
                        q -= 1;
                    }
                    if q > ls {
                        let k = class(c[q - 1], false);
                        while q > ls && class(c[q - 1], false) == k {
                            q -= 1;
                        }
                    }
                    q
                };
                if s < p && ed.splice(s, p, &[], false) {
                    ed.cur = s;
                }
            }
            Key::Ctrl('t') | Key::Ctrl('d') => {
                let ls = line_start(&ed.c, ed.cur);
                let before = ed.len();
                let op = if key == Key::Ctrl('t') {
                    Op::Indent
                } else {
                    Op::Outdent
                };
                let cur = ed.cur;
                let unit: Vec<char> = self.options.indent.chars().collect();
                let fnb = first_nonblank(&ed.c, ls);
                let mut indent: Vec<char> = ed.c[ls..fnb].to_vec();
                if op == Op::Indent {
                    indent.splice(0..0, unit);
                } else if indent.first() == Some(&'\t') {
                    indent.remove(0);
                } else {
                    let k = indent.iter().take(TAB).take_while(|&&x| x == ' ').count();
                    indent.drain(..k);
                }
                if ed.splice(ls, fnb, &indent, false) {
                    let after = ed.len();
                    ed.cur = (cur + after).saturating_sub(before).max(ls);
                }
            }
            _ if live && !ed.replaying && passes(key) => ed.pass = true,
            _ => self.type_key(ed, key),
        }
    }

    /// Insert-mode keys the engine types itself (macros, `.`, mappings).
    fn type_key(&mut self, ed: &mut Ed, key: Key) {
        let p = ed.cur.min(ed.len());
        match key {
            Key::Char(ch) => {
                if ed.splice(p, p, &[ch], false) {
                    ed.cur = p + 1;
                }
            }
            Key::Enter => {
                if ed.splice(p, p, &['\n'], false) {
                    ed.cur = p + 1;
                }
            }
            Key::Tab => {
                if ed.splice(p, p, &['\t'], false) {
                    ed.cur = p + 1;
                }
            }
            Key::Backspace | Key::Ctrl('h') => {
                if p > 0 {
                    let s = cluster_start(&ed.c, p - 1);
                    if ed.splice(s, p, &[], false) {
                        ed.cur = s;
                    }
                }
            }
            Key::Delete => {
                if p < ed.len() {
                    let e = cluster_end(&ed.c, p);
                    ed.splice(p, e, &[], false);
                }
            }
            Key::Left => {
                if p > line_start(&ed.c, p) {
                    ed.cur = cluster_start(&ed.c, p - 1);
                }
            }
            Key::Right => {
                if p < line_end(&ed.c, p) {
                    ed.cur = cluster_end(&ed.c, p);
                }
            }
            Key::Home => ed.cur = line_start(&ed.c, p),
            Key::End => ed.cur = line_end(&ed.c, p),
            Key::Up | Key::Down => {
                let m = if key == Key::Up {
                    Motion::Up
                } else {
                    Motion::Down
                };
                if let Some(q) = self.motion(ed, &m, None, true) {
                    ed.cur = q;
                }
            }
            _ => {}
        }
    }

    // ------------------------------------------------------------ Replace mode

    fn replace_key(&mut self, ed: &mut Ed, key: Key) {
        let mut s = self.replace.take().unwrap_or_default();
        let p = ed.cur.min(ed.len());
        match key {
            Key::Esc | Key::Ctrl('c') => {
                // A count repeats what was typed.
                let typed: Vec<char> = s.typed.chars().collect();
                for _ in 1..s.count.min(1000) {
                    for &ch in &typed {
                        self.overwrite(ed, ch, &mut ReplaceSession::default());
                    }
                }
                if !self.dot {
                    let cmd = s.cmd.take().unwrap_or(Cmd {
                        reg: None,
                        count: Some(s.count),
                        act: Act::ReplaceMode,
                    });
                    self.last_change = Some(Change {
                        cmd,
                        inserted: Some(Inserted {
                            back: 0,
                            text: s.typed.clone(),
                        }),
                        visual: None,
                    });
                }
                self.mode = Mode::Normal;
                let ls = line_start(&ed.c, ed.cur);
                if ed.cur > ls {
                    ed.cur = cluster_start(&ed.c, ed.cur - 1);
                }
                ed.cur = clamp_normal(&ed.c, ed.cur);
                return;
            }
            Key::Char(ch) => {
                self.overwrite(ed, ch, &mut s);
                s.typed.push(ch);
            }
            Key::Tab => {
                self.overwrite(ed, '\t', &mut s);
                s.typed.push('\t');
            }
            Key::Enter => {
                if ed.splice(p, p, &['\n'], false) {
                    ed.cur = p + 1;
                    s.stack.push(None);
                    s.typed.push('\n');
                }
            }
            Key::Backspace | Key::Ctrl('h') => {
                if p > 0 {
                    match s.stack.pop() {
                        Some(Some(old)) => {
                            if ed.splice(p - 1, p, &[old], false) {
                                ed.cur = p - 1;
                            }
                            s.typed.pop();
                        }
                        Some(None) => {
                            if ed.splice(p - 1, p, &[], false) {
                                ed.cur = p - 1;
                            }
                            s.typed.pop();
                        }
                        None => {
                            if p > line_start(&ed.c, p) {
                                ed.cur = p - 1;
                            }
                        }
                    }
                }
            }
            Key::Left | Key::Right | Key::Up | Key::Down | Key::Home | Key::End => {
                s.stack.clear();
                self.type_key(ed, key);
            }
            _ => {}
        }
        self.replace = Some(s);
    }

    fn overwrite(&mut self, ed: &mut Ed, ch: char, s: &mut ReplaceSession) {
        let p = ed.cur.min(ed.len());
        let le = line_end(&ed.c, p);
        if p < le {
            let old = ed.c[p];
            if ed.splice(p, p + 1, &[ch], false) {
                s.stack.push(Some(old));
                ed.cur = p + 1;
            }
        } else if ed.splice(p, p, &[ch], false) {
            s.stack.push(None);
            ed.cur = p + 1;
        }
    }

    // ------------------------------------------------------------ repeat, macros

    fn set_change(&mut self, ed: &Ed, cmd: &Cmd, visual: Option<(Mode, usize, usize)>) {
        if self.dot {
            return;
        }
        if matches!(self.mode, Mode::Insert) {
            // The insertion's end records it, with what was typed.
            if let Some(s) = &mut self.insert {
                s.cmd = Some(cmd.clone());
            }
            self.insert_visual = visual;
            return;
        }
        let _ = ed;
        self.last_change = Some(Change {
            cmd: cmd.clone(),
            inserted: None,
            visual,
        });
    }

    fn repeat(&mut self, ed: &mut Ed, count: Option<usize>) {
        let Some(change) = self.last_change.clone() else {
            return;
        };
        if ed.depth >= MAX_DEPTH {
            ed.stop = true;
            return;
        }
        let mut cmd = change.cmd.clone();
        if count.is_some() {
            cmd.count = count;
        }
        let was = self.dot;
        self.dot = true;
        ed.depth += 1;
        if let Some((mode, lines, chars)) = change.visual {
            // The same amount of text from the caret.
            self.mode = mode;
            self.anchor = ed.cur;
            let c = &ed.c;
            let l = line_of(c, ed.cur);
            ed.cur = if mode == Mode::VisualLine || lines > 0 {
                let ts = line_at(c, l + lines);
                if mode == Mode::VisualLine {
                    ts
                } else {
                    (ts + chars).min(line_end(c, ts))
                }
            } else {
                (ed.cur + chars).min(line_end(c, ed.cur))
            };
        }
        self.exec(ed, cmd);
        if let Some(ins) = &change.inserted {
            if matches!(self.mode, Mode::Insert) {
                for _ in 0..ins.back {
                    self.type_key(ed, Key::Backspace);
                }
                let keys: Vec<char> = ins.text.chars().collect();
                let at = ed.cur;
                if ed.splice(at, at, &keys, false) {
                    ed.cur = at + keys.len();
                }
                self.leave_insert(ed);
            } else if matches!(self.mode, Mode::Replace) {
                let mut s = self.replace.take().unwrap_or_default();
                for ch in ins.text.chars() {
                    if ch == '\n' {
                        let p = ed.cur;
                        if ed.splice(p, p, &['\n'], false) {
                            ed.cur = p + 1;
                        }
                    } else {
                        self.overwrite(ed, ch, &mut s);
                    }
                    s.typed.push(ch);
                }
                self.replace = Some(s);
                self.replace_key(ed, Key::Esc);
            }
        }
        ed.command_edit |= ed.dirty;
        ed.depth -= 1;
        self.dot = was;
    }

    fn play(&mut self, ed: &mut Ed, r: char, n: usize) {
        let r = match r {
            '@' => match self.last_play {
                Some(r) => r,
                None => {
                    self.say("No macro has run yet");
                    return;
                }
            },
            r => r,
        };
        if r == ':' {
            let Some(line) = self.last_ex.clone() else {
                self.say("No earlier command");
                return;
            };
            self.last_play = Some(':');
            for _ in 0..n.min(1000) {
                if ed.stop {
                    break;
                }
                self.ex(ed, &line);
            }
            return;
        }
        let Some(reg) = self.read_reg(ed, Some(r)) else {
            self.say(format!("Register {r} is empty"));
            return;
        };
        if ed.depth >= MAX_DEPTH {
            self.say("Macros call each other too deeply");
            ed.stop = true;
            return;
        }
        self.last_play = Some(r);
        let keys = ex::text_to_keys(&reg.text);
        let was = ed.replaying;
        ed.replaying = true;
        ed.depth += 1;
        'runs: for _ in 0..n {
            for &k in &keys {
                if ed.stop {
                    break 'runs;
                }
                if ed.budget == 0 {
                    self.say(format!("The macro stopped after {MACRO_LIMIT} keys"));
                    ed.stop = true;
                    break 'runs;
                }
                ed.budget -= 1;
                self.feed(ed, k, 0, false);
            }
        }
        ed.depth -= 1;
        ed.replaying = was;
        ed.command_edit |= ed.dirty;
    }

    // ------------------------------------------------------------ scrolling

    fn scroll(&mut self, ed: &mut Ed, s: Scroll, count: Option<usize>) {
        let rows = ed.rows();
        let total = rows.starts.len();
        let r = row_of(&rows.starts, ed.cur);
        let h = rows.height.max(1);
        let (delta, align): (i64, Option<Align>) = match s {
            Scroll::HalfDown => (count.unwrap_or(h / 2).max(1) as i64, None),
            Scroll::HalfUp => (-(count.unwrap_or(h / 2).max(1) as i64), None),
            Scroll::PageDown => (
                (h.saturating_sub(2).max(1) * count.unwrap_or(1)) as i64,
                None,
            ),
            Scroll::PageUp => (
                -((h.saturating_sub(2).max(1) * count.unwrap_or(1)) as i64),
                None,
            ),
            Scroll::LineDown => (count.unwrap_or(1) as i64, None),
            Scroll::LineUp => (-(count.unwrap_or(1) as i64), None),
            Scroll::Top => (0, Some(Align::Top)),
            Scroll::Center => (0, Some(Align::Center)),
            Scroll::Bottom => (0, Some(Align::Bottom)),
        };
        if let Some(a) = align {
            ed.actions.push(Action::Align(a));
            return;
        }
        let top = rows.top as i64;
        let max_top = total.saturating_sub(1) as i64;
        let new_top = (top + delta).clamp(0, max_top);
        let moved = new_top - top;
        let target_row = match s {
            Scroll::LineDown | Scroll::LineUp => {
                // The caret stays unless it would leave the view.
                let lo = new_top;
                let hi = (new_top + h as i64 - 1).min(max_top);
                (r as i64).clamp(lo, hi.max(lo))
            }
            Scroll::PageDown => new_top,
            Scroll::PageUp => (new_top + h as i64 - 1).min(max_top),
            _ => (r as i64 + delta).clamp(0, max_top),
        } as usize;
        if moved != 0 {
            ed.actions.push(Action::Scroll(moved));
        }
        if target_row != r {
            let target = rows.starts[target_row.min(total - 1)];
            ed.cur = clamp_normal(&ed.c, first_nonblank(&ed.c, target));
        }
    }

    // ------------------------------------------------------------ command line

    fn open_cmdline(&mut self, kind: char, op: Option<Cmd>) {
        let visual = matches!(self.mode, Mode::Visual | Mode::VisualLine).then_some(self.mode);
        self.cmd = Some(CmdLine {
            kind,
            text: String::new(),
            op,
            visual,
            history: None,
            count: None,
        });
        self.mode = Mode::Command;
    }

    fn close_cmdline(&mut self) -> Option<CmdLine> {
        let line = self.cmd.take()?;
        self.mode = line.visual.unwrap_or(Mode::Normal);
        Some(line)
    }

    fn cmdline_key(&mut self, ed: &mut Ed, key: Key) {
        let Some(line) = self.cmd.as_mut() else {
            self.mode = Mode::Normal;
            return;
        };
        match key {
            Key::Esc | Key::Ctrl('c') => {
                self.close_cmdline();
                if matches!(self.mode, Mode::Normal) {
                    ed.cur = clamp_normal(&ed.c, ed.cur);
                }
                self.back_to_insert(ed);
            }
            Key::Char(ch) => {
                if line.text.chars().count() < MAX_CMDLINE {
                    line.text.push(ch);
                }
            }
            Key::Tab => {}
            Key::Backspace | Key::Ctrl('h') => {
                if line.text.pop().is_none() {
                    self.close_cmdline();
                    self.back_to_insert(ed);
                }
            }
            Key::Ctrl('u') => line.text.clear(),
            Key::Ctrl('w') => {
                let t = line.text.trim_end().to_string();
                let cut = t
                    .char_indices()
                    .rev()
                    .find(|(_, c)| !is_word(*c))
                    .map_or(0, |(i, c)| i + c.len_utf8());
                line.text.truncate(cut);
            }
            Key::Up | Key::Down => {
                let list = if line.kind == ':' {
                    &self.history
                } else {
                    &self.searches
                };
                if list.is_empty() {
                    return;
                }
                let at = match (line.history, key) {
                    (None, Key::Up) => Some(list.len() - 1),
                    (None, _) => None,
                    (Some(i), Key::Up) => Some(i.saturating_sub(1)),
                    (Some(i), _) => (i + 1 < list.len()).then_some(i + 1),
                };
                line.history = at;
                line.text = at.map(|i| list[i].clone()).unwrap_or_default();
            }
            Key::Enter => {
                let Some(line) = self.close_cmdline() else {
                    return;
                };
                if line.kind == ':' {
                    let text = line.text.clone();
                    if !text.trim().is_empty() {
                        self.history.retain(|h| *h != text);
                        self.history.push(text.clone());
                        if self.history.len() > MAX_HISTORY {
                            self.history.remove(0);
                        }
                        self.last_ex = Some(text.clone());
                    }
                    self.ex(ed, &text);
                } else {
                    let forward = line.kind == '/';
                    if !line.text.is_empty() {
                        self.push_search_history(line.text.clone());
                    }
                    let m = Motion::Search(forward, line.text.clone());
                    match line.op {
                        Some(mut cmd) => {
                            if let Act::Op(op, _) = &cmd.act {
                                let op = *op;
                                cmd.act = Act::Op(op, Target::Motion(m.clone()));
                                self.operate(ed, &cmd, op, Target::Motion(m));
                            }
                        }
                        None => {
                            let from = ed.cur;
                            if let Some(to) = self.motion(ed, &m, line.count, false) {
                                self.push_jump(&ed.c, from);
                                ed.cur = if line.visual.is_some() {
                                    to
                                } else {
                                    clamp_normal(&ed.c, to)
                                };
                                self.want = None;
                            }
                        }
                    }
                }
                self.back_to_insert(ed);
            }
            _ => {}
        }
    }

    // ------------------------------------------------------------ Ex commands

    /// An address: a line number (from 0) and the rest of the text.
    fn address<'s>(&self, ed: &Ed, s: &'s str) -> Result<(Option<usize>, &'s str), String> {
        let c = &ed.c;
        let last = line_count(c) - 1;
        let cur = line_of(c, ed.cur);
        let mut rest = s;
        let mut line: Option<i64> = None;
        if let Some(r) = rest.strip_prefix('.') {
            line = Some(cur as i64);
            rest = r;
        } else if let Some(r) = rest.strip_prefix('$') {
            line = Some(last as i64);
            rest = r;
        } else if let Some(r) = rest.strip_prefix('\'') {
            let mut it = r.chars();
            let m = it.next().ok_or("Name a mark after '")?;
            let at = self
                .notes
                .get(&self.note)
                .and_then(|st| st.marks.get(&if m == '\'' { '`' } else { m }))
                .ok_or_else(|| format!("Mark {m} isn't set"))?;
            line = Some(at.0 as i64);
            rest = it.as_str();
        } else {
            let k = rest.chars().take_while(char::is_ascii_digit).count();
            if k > 0 {
                let v: i64 = rest[..k].parse().unwrap_or(i64::MAX / 2);
                line = Some(v.saturating_sub(1).max(0));
                rest = &rest[k..];
            }
        }
        loop {
            let sign = match rest.chars().next() {
                Some('+') => 1,
                Some('-') => -1,
                _ => break,
            };
            rest = &rest[1..];
            let k = rest.chars().take_while(char::is_ascii_digit).count();
            let v: i64 = if k == 0 {
                1
            } else {
                rest[..k].parse().unwrap_or(i64::MAX / 4)
            };
            rest = &rest[k..];
            line = Some(line.unwrap_or(cur as i64).saturating_add(sign * v));
        }
        match line {
            None => Ok((None, rest)),
            Some(l) if l < 0 || l as u64 > last as u64 => {
                Err("That line isn't in this note".into())
            }
            Some(l) => Ok((Some(l as usize), rest)),
        }
    }

    fn ex(&mut self, ed: &mut Ed, line: &str) {
        if let Err(e) = self.ex_inner(ed, line) {
            self.say(e);
        }
    }

    fn ex_inner(&mut self, ed: &mut Ed, line: &str) -> Result<(), String> {
        let line = line.trim_start_matches([':', ' ', '\t']);
        let last = line_count(&ed.c) - 1;
        let cur = line_of(&ed.c, ed.cur);
        let (range, rest) = if let Some(r) = line.strip_prefix('%') {
            (Some((0, last)), r)
        } else {
            let (a, r) = self.address(ed, line)?;
            if let Some(r2) = r.strip_prefix([',', ';']) {
                let (b, r3) = self.address(ed, r2)?;
                let a = a.unwrap_or(cur);
                let b = b.unwrap_or(cur);
                (Some((a.min(b), a.max(b))), r3)
            } else {
                (a.map(|a| (a, a)), r)
            }
        };
        let rest = rest.trim_start();
        let name_len = rest
            .char_indices()
            .find(|(_, c)| !c.is_ascii_alphabetic())
            .map_or(rest.len(), |(i, _)| i);
        let (name, mut args) = if name_len == 0 {
            match rest.chars().next() {
                Some(c @ ('&' | '<' | '>' | '~')) => rest.split_at(c.len_utf8()),
                _ => ("", rest),
            }
        } else {
            rest.split_at(name_len)
        };
        let bang = args.starts_with('!');
        if bang {
            args = &args[1..];
        }
        let arg = args.trim();
        let (l1, l2) = range.unwrap_or((cur, cur));
        const NAMES: [(&str, usize); 19] = [
            ("substitute", 1),
            ("set", 2),
            ("split", 2),
            ("vsplit", 2),
            ("new", 3),
            ("vnew", 3),
            ("write", 1),
            ("wq", 2),
            ("wall", 2),
            ("quit", 1),
            ("xit", 1),
            ("exit", 3),
            ("edit", 1),
            ("nohlsearch", 3),
            ("delete", 1),
            ("yank", 1),
            ("join", 1),
            ("update", 2),
            ("qall", 2),
        ];
        let full = NAMES
            .iter()
            .find(|(full, min)| name.len() >= *min && full.starts_with(name))
            .map(|(full, _)| *full);
        match (name, full) {
            ("", _) => {
                if arg.is_empty() {
                    if let Some((_, b)) = range {
                        let from = ed.cur;
                        self.push_jump(&ed.c, from);
                        ed.cur = clamp_normal(&ed.c, first_nonblank(&ed.c, line_at(&ed.c, b)));
                    }
                    Ok(())
                } else {
                    Err(format!("Not a command: {arg}"))
                }
            }
            ("&", _) | (_, Some("substitute")) => {
                let sub = if name == "&" {
                    let mut s = self.last_sub.clone().ok_or("No earlier substitution")?;
                    if !args.trim_start().starts_with('&') {
                        s.global = false;
                        s.ignore = None;
                    } else {
                        let flags = args.trim_start()[1..].trim();
                        if flags.contains('g') {
                            s.global = true;
                        }
                    }
                    s
                } else {
                    match ex::parse_sub(args.trim_start())? {
                        Some(mut s) => {
                            if s.pattern.is_empty() {
                                s.pattern = self
                                    .search
                                    .as_ref()
                                    .map(|x| x.pattern.clone())
                                    .ok_or("No earlier search to reuse")?;
                            }
                            s
                        }
                        None => self.last_sub.clone().ok_or("No earlier substitution")?,
                    }
                };
                self.last_sub = Some(sub.clone());
                self.search = Some(Search {
                    pattern: sub.pattern.clone(),
                    forward: true,
                    whole: false,
                    ignore: sub.ignore.unwrap_or(false),
                });
                let text: String = ed.c.iter().collect();
                let done = ex::substitute(&text, l1, l2, &sub, MAX_CHARS * 4)?;
                ed.work = ed.work.saturating_add(ed.c.len());
                if done.count == 0 {
                    return Err(format!("Pattern not found: {}", sub.pattern));
                }
                if sub.count_only {
                    self.say(
                        plural(done.count, "match", "matches")
                            + &format!(" on {}", plural(done.lines, "line", "lines")),
                    );
                    return Ok(());
                }
                let new: Vec<char> = done.text.chars().collect();
                let n = ed.len();
                if !ed.splice(0, n, &new, true) {
                    return Err("That substitution would make the note too long".into());
                }
                ed.cur = clamp_normal(&ed.c, first_nonblank(&ed.c, line_at(&ed.c, done.last_line)));
                if done.count > 1 {
                    self.say(format!(
                        "{} on {}",
                        plural(done.count, "substitution", "substitutions"),
                        plural(done.lines, "line", "lines")
                    ));
                }
                self.mark_change(&ed.c, ed.cur);
                Ok(())
            }
            (_, Some("set")) => {
                if arg.is_empty() {
                    return Err("Name an option, as in :set nu".into());
                }
                for opt in arg.split_whitespace() {
                    let v = match opt {
                        "nu" | "number" => Some(true),
                        "nonu" | "nonumber" => Some(false),
                        "nu!" | "number!" | "invnu" | "invnumber" => None,
                        other => return Err(format!("Unknown option: {other}")),
                    };
                    ed.actions.push(Action::LineNumbers(v));
                }
                Ok(())
            }
            (_, Some("split" | "new")) => {
                ed.actions.push(Action::Split { right: false });
                Ok(())
            }
            (_, Some("vsplit" | "vnew")) => {
                ed.actions.push(Action::Split { right: true });
                Ok(())
            }
            (_, Some("write" | "update" | "wall")) => {
                if !arg.is_empty() {
                    return Err(
                        "Writing to another file isn't supported; :w saves this note".into(),
                    );
                }
                ed.actions.push(Action::Save);
                Ok(())
            }
            (_, Some("wq" | "xit" | "exit")) => {
                ed.actions.extend([Action::Save, Action::Close]);
                Ok(())
            }
            (_, Some("quit" | "qall")) => {
                ed.actions.push(Action::Close);
                Ok(())
            }
            (_, Some("edit")) => {
                if arg.is_empty() {
                    return Err("Name a note to open, as in :e Ideas".into());
                }
                ed.actions.push(Action::Open(arg.to_owned()));
                Ok(())
            }
            (_, Some("nohlsearch")) => {
                self.highlight = false;
                Ok(())
            }
            (_, Some(c @ ("delete" | "yank"))) => {
                let reg = arg.chars().next().filter(|r| valid_reg(*r));
                let span = lines_span(&ed.c, l1, l2);
                let op = if c == "delete" { Op::Delete } else { Op::Yank };
                let from = ed.cur;
                self.apply_op(ed, op, span, reg, 1, from);
                Ok(())
            }
            (_, Some("join")) => {
                let lines = if l2 > l1 { l2 - l1 + 1 } else { 2 };
                ed.cur = line_at(&ed.c, l1);
                if !self.join(ed, lines, !bang) {
                    return Err("Nothing to join".into());
                }
                Ok(())
            }
            (">" | "<", _) => {
                let times = 1 + args.chars().take_while(|&c| c.to_string() == name).count();
                let op = if name == ">" { Op::Indent } else { Op::Outdent };
                let span = lines_span(&ed.c, l1, l2);
                let from = ed.cur;
                self.apply_op(ed, op, span, None, times, from);
                Ok(())
            }
            _ => Err(format!(
                "Not a command: {}",
                (name.to_owned() + args).trim()
            )),
        }
    }
}

/// Plain-text matches of `pattern` as character ranges, at most `limit`
/// (search highlighting).
pub fn find_all(
    text: &str,
    pattern: &str,
    ignore: bool,
    whole: bool,
    limit: usize,
) -> Vec<(usize, usize)> {
    let Some(needle) = ex::Needle::new(pattern, ignore, whole) else {
        return Vec::new();
    };
    let c: Vec<char> = text.chars().collect();
    let m = pattern.chars().count();
    needle
        .all(&c, limit)
        .into_iter()
        .map(|s| (s, s + m))
        .collect()
}

fn plural(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

/// Keys the text box types in Insert mode.
fn passes(key: Key) -> bool {
    match key {
        Key::Esc => false,
        Key::Ctrl(c) => !matches!(c, 'c' | 'o' | 'r' | 'w' | 'u' | 't' | 'd'),
        _ => true,
    }
}

/// How many keys at the start are a register and count only (`"a3`),
/// `None` when they are more than that.
fn parse_prefix_len(keys: &[Key]) -> Option<usize> {
    let mut i = 0;
    let mut reg = false;
    let mut count = false;
    loop {
        match keys.get(i) {
            None => return Some(i),
            Some(Key::Char('"')) if !reg => {
                if keys.get(i + 1).is_none() {
                    return None;
                }
                reg = true;
                i += 2;
            }
            Some(Key::Char('1'..='9')) if !count => {
                let (_, j) = digits(keys, i);
                count = true;
                i = j;
            }
            Some(_) => return None,
        }
    }
}

fn lines_span(c: &[char], first: usize, last: usize) -> Span {
    let s = line_at(c, first);
    let e = line_end(c, line_at(c, last.max(first)));
    Span {
        start: s,
        end: e,
        linewise: true,
    }
}

/// For `.` after a Visual change: the selection's mode, lines and width.
fn visual_size(c: &[char], s: &Span, mode: Mode) -> (Mode, usize, usize) {
    let lines = line_of(c, s.end.saturating_sub(1).max(s.start)) - line_of(c, s.start);
    let chars = if lines == 0 {
        s.end.saturating_sub(s.start).saturating_sub(1)
    } else {
        let ls = line_start(c, s.end.saturating_sub(1));
        s.end.saturating_sub(ls).saturating_sub(1)
    };
    let mode = if s.linewise { Mode::VisualLine } else { mode };
    (mode, lines, chars)
}

/// `f`, `F`, `t`, `T` on the caret's line.
fn find_char(c: &[char], p: usize, kind: char, ch: char, n: usize, repeat: bool) -> Option<usize> {
    let (ls, le) = (line_start(c, p), line_end(c, p));
    match kind {
        'f' | 't' => {
            let mut q = p;
            let mut start = p + 1;
            if kind == 't' && repeat && p + 1 < le && c[p + 1] == ch {
                start = p + 2;
            }
            for _ in 0..n {
                q = (start..le).find(|&i| c[i] == ch)?;
                start = q + 1;
            }
            Some(if kind == 't' { q - 1 } else { q })
        }
        _ => {
            let mut q = p;
            let mut end = p;
            if kind == 'T' && repeat && p > ls && c[p - 1] == ch {
                end = p - 1;
            }
            for _ in 0..n {
                q = (ls..end).rev().find(|&i| c[i] == ch)?;
                end = q;
            }
            Some(if kind == 'T' { q + 1 } else { q })
        }
    }
}

/// The keyword under or after the caret on its line (`*`, `#`).
fn word_under(c: &[char], p: usize) -> Option<(usize, usize)> {
    let le = line_end(c, p);
    let at = (p..le).find(|&i| is_word(c[i]))?;
    let mut s = at;
    while s > line_start(c, p) && is_word(c[s - 1]) {
        s -= 1;
    }
    let mut e = at;
    while e < le && is_word(c[e]) {
        e += 1;
    }
    Some((s, e))
}
