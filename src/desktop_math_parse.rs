//! TeX math source as a tree: the subset notes use (symbols, fractions,
//! scripts, roots, big operators, stretchy delimiters, matrices, accents,
//! font commands and spacing). Malformed input is read leniently (missing
//! braces close themselves, stray ones are dropped, unknown commands are kept
//! as their names) and never panics. Only the hard limits on source size,
//! tokens, nesting and table cells fail; callers then show plain text.
use super::SYMBOLS;

/// Source bytes, tokens, nesting depth and table cells a formula may use.
pub(super) const MAX_SOURCE: usize = 8 * 1024;
pub(super) const MAX_TOKENS: usize = 4_000;
pub(super) const MAX_DEPTH: usize = 32;
pub(super) const MAX_CELLS: usize = 1_024;

/// Which hard limit a formula exceeded.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Limit {
    Size,
    Tokens,
    Depth,
    Cells,
}

/// TeX's atom classes, which decide the spacing between neighbours.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Class {
    Ord,
    Op,
    Bin,
    Rel,
    Open,
    Close,
    Punct,
    Inner,
}

/// The four math styles: display, text, script and scriptscript.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Style {
    Display,
    Text,
    Script,
    ScriptScript,
}

/// Letter shapes: `Normal` is TeX's default (italic Latin and lowercase
/// Greek letters, upright digits and capital Greek).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Variant {
    Normal,
    Italic,
    Upright,
    Bold,
    BoldItalic,
    DoubleStruck,
    Script,
    Fraktur,
    SansSerif,
    Monospace,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Accent {
    Hat,
    WideHat,
    Check,
    Tilde,
    WideTilde,
    Acute,
    Grave,
    Dot,
    DDot,
    Breve,
    Ring,
    Bar,
    Vec,
    Overline,
    Underline,
    RightArrow,
    LeftArrow,
    LeftRightArrow,
}

/// Where a large operator's scripts go.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Limits {
    /// Above and below in display style, beside otherwise.
    Auto,
    /// Always above and below (`\limits`).
    Above,
    /// Always beside (`\nolimits`, integrals, `\sin`).
    Beside,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) enum ArrayKind {
    /// `matrix` and its delimited forms: centred columns.
    Matrix,
    /// `smallmatrix` and `\substack`: script-size cells.
    Small,
    /// `cases`: two left-aligned columns.
    Cases,
    /// `aligned` (and `align`, `split`): right/left column pairs.
    Aligned,
    /// `gathered` (and top-level `\\`): one centred column.
    Gathered,
    /// `array{lcr}`: the given column alignments.
    Array(Vec<char>),
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Array {
    pub kind: ArrayKind,
    pub rows: Vec<Vec<Vec<Node>>>,
    /// Delimiters around the whole array ("" for none).
    pub open: String,
    pub close: String,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) enum Node {
    /// A letter, digits, or a symbol.
    Atom {
        text: String,
        class: Class,
        variant: Variant,
    },
    /// An operator name (`\sin`, `\lim`) or a large symbol (`\sum`).
    Op {
        text: String,
        symbol: bool,
        limits: Limits,
        integral: bool,
    },
    /// `{…}`: one ordinary atom.
    Group(Vec<Node>),
    Frac {
        num: Vec<Node>,
        den: Vec<Node>,
        rule: bool,
        style: Option<Style>,
        open: String,
        close: String,
    },
    Scripts {
        base: Box<Node>,
        sup: Option<Vec<Node>>,
        sub: Option<Vec<Node>>,
    },
    Sqrt {
        index: Option<Vec<Node>>,
        body: Vec<Node>,
    },
    /// `\left … \right`, with `\middle` delimiters as `Middle` nodes.
    Fenced {
        open: String,
        body: Vec<Node>,
        close: String,
    },
    Middle(String),
    /// `\big(` and friends: a delimiter of a fixed size (1–4).
    Big {
        delim: String,
        size: u8,
        class: Class,
    },
    Array(Box<Array>),
    Accent {
        kind: Accent,
        body: Vec<Node>,
    },
    /// `\text{…}`: upright text in the text face, spaces kept.
    Text {
        text: String,
        bold: bool,
        italic: bool,
    },
    /// Horizontal space in em (negative moves left).
    Space(f32),
    /// `\displaystyle` and friends, for the rest of the list.
    Styled {
        style: Style,
        body: Vec<Node>,
    },
    /// `\color` / `\textcolor`; `None` keeps the ink color.
    Color {
        color: Option<[u8; 3]>,
        body: Vec<Node>,
    },
    /// `\mathrel{…}` and friends: a group with a chosen class.
    Class {
        class: Class,
        body: Vec<Node>,
    },
    /// `\overset`, `\underset`, `\stackrel`, `\overbrace`, `\underbrace`.
    OverUnder {
        base: Vec<Node>,
        over: Option<Vec<Node>>,
        under: Option<Vec<Node>>,
        /// `Some(true)`: a brace above; `Some(false)`: below.
        brace: Option<bool>,
    },
    /// `\xrightarrow[under]{over}` / `\xleftarrow`.
    XArrow {
        left: bool,
        over: Vec<Node>,
        under: Vec<Node>,
    },
    Boxed(Vec<Node>),
    Phantom {
        body: Vec<Node>,
        width: bool,
        height: bool,
    },
    /// `\not`: the body struck through.
    Not(Vec<Node>),
    Cancel(Vec<Node>),
    /// A command this subset does not know, shown as written.
    Unknown(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stop {
    Eof,
    Brace,
    Bracket,
    Right,
    End,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum End {
    Stop,
    Eof,
    Amp,
    Row,
}

type Rows = Vec<Vec<Vec<Node>>>;

/// Parse TeX math source. `Err` only when a hard limit is exceeded.
pub(super) fn parse(tex: &str) -> Result<Vec<Node>, Limit> {
    if tex.len() > MAX_SOURCE {
        return Err(Limit::Size);
    }
    let mut parser = Parser {
        chars: tex.chars().collect(),
        at: 0,
        tokens: 0,
        depth: 0,
        cells: 0,
    };
    let rows = parser.rows(Stop::Eof, Variant::Normal)?;
    Ok(list_or_table(rows))
}

/// One cell stays a list; `&` and `\\` outside an environment make an
/// implicit `aligned` (with `&`) or `gathered` table.
fn list_or_table(mut rows: Rows) -> Vec<Node> {
    while rows.len() > 1
        && rows
            .last()
            .is_some_and(|row| row.iter().all(|cell| cell.is_empty()))
    {
        rows.pop();
    }
    if rows.len() == 1 && rows[0].len() == 1 {
        return rows.pop().and_then(|mut row| row.pop()).unwrap_or_default();
    }
    let kind = if rows.iter().any(|row| row.len() > 1) {
        ArrayKind::Aligned
    } else {
        ArrayKind::Gathered
    };
    vec![Node::Array(Box::new(Array {
        kind,
        rows,
        open: String::new(),
        close: String::new(),
    }))]
}

fn atom(text: &str, class: Class) -> Node {
    Node::Atom {
        text: text.to_owned(),
        class,
        variant: Variant::Upright,
    }
}

/// The class of a symbol typed directly (`≤`, `∑`, `α`).
fn char_class(c: char) -> Class {
    match c {
        '+' | '−' | '∗' => Class::Bin,
        '=' | '<' | '>' | ':' => Class::Rel,
        '(' | '[' => Class::Open,
        ')' | ']' | '!' | '?' => Class::Close,
        ',' | ';' => Class::Punct,
        _ => {
            let mut buf = [0u8; 4];
            let s = c.encode_utf8(&mut buf);
            SYMBOLS
                .iter()
                .find(|(_, symbol, _)| *symbol == s)
                .map_or(Class::Ord, |(_, _, class)| *class)
        }
    }
}

const BIG_OPS: &[(&str, &str, bool)] = &[
    ("sum", "∑", false),
    ("prod", "∏", false),
    ("coprod", "∐", false),
    ("int", "∫", true),
    ("iint", "∬", true),
    ("iiint", "∭", true),
    ("oint", "∮", true),
    ("oiint", "∯", true),
    ("bigcup", "⋃", false),
    ("bigcap", "⋂", false),
    ("bigvee", "⋁", false),
    ("bigwedge", "⋀", false),
    ("bigoplus", "⨁", false),
    ("bigotimes", "⨂", false),
    ("bigodot", "⨀", false),
    ("biguplus", "⨄", false),
    ("bigsqcup", "⨆", false),
];

/// Operator names: (command, text, limits in display style).
const OP_NAMES: &[(&str, &str, bool)] = &[
    ("lim", "lim", true),
    ("liminf", "lim inf", true),
    ("limsup", "lim sup", true),
    ("max", "max", true),
    ("min", "min", true),
    ("sup", "sup", true),
    ("inf", "inf", true),
    ("det", "det", true),
    ("gcd", "gcd", true),
    ("Pr", "Pr", true),
    ("argmax", "arg max", true),
    ("argmin", "arg min", true),
    ("injlim", "inj lim", true),
    ("projlim", "proj lim", true),
    ("sin", "sin", false),
    ("cos", "cos", false),
    ("tan", "tan", false),
    ("cot", "cot", false),
    ("sec", "sec", false),
    ("csc", "csc", false),
    ("sinh", "sinh", false),
    ("cosh", "cosh", false),
    ("tanh", "tanh", false),
    ("coth", "coth", false),
    ("arcsin", "arcsin", false),
    ("arccos", "arccos", false),
    ("arctan", "arctan", false),
    ("arg", "arg", false),
    ("deg", "deg", false),
    ("dim", "dim", false),
    ("exp", "exp", false),
    ("hom", "hom", false),
    ("ker", "ker", false),
    ("lg", "lg", false),
    ("ln", "ln", false),
    ("log", "log", false),
];

const ACCENTS: &[(&str, Accent)] = &[
    ("hat", Accent::Hat),
    ("widehat", Accent::WideHat),
    ("check", Accent::Check),
    ("widecheck", Accent::Check),
    ("tilde", Accent::Tilde),
    ("widetilde", Accent::WideTilde),
    ("acute", Accent::Acute),
    ("grave", Accent::Grave),
    ("dot", Accent::Dot),
    ("ddot", Accent::DDot),
    ("breve", Accent::Breve),
    ("mathring", Accent::Ring),
    ("bar", Accent::Bar),
    ("vec", Accent::Vec),
    ("overline", Accent::Overline),
    ("underline", Accent::Underline),
    ("overrightarrow", Accent::RightArrow),
    ("overleftarrow", Accent::LeftArrow),
    ("overleftrightarrow", Accent::LeftRightArrow),
];

const FONTS: &[(&str, Variant)] = &[
    ("mathrm", Variant::Upright),
    ("mathup", Variant::Upright),
    ("mathit", Variant::Italic),
    ("mathnormal", Variant::Normal),
    ("mathbf", Variant::Bold),
    ("boldsymbol", Variant::BoldItalic),
    ("bm", Variant::BoldItalic),
    ("mathbb", Variant::DoubleStruck),
    ("Bbb", Variant::DoubleStruck),
    ("mathcal", Variant::Script),
    ("mathscr", Variant::Script),
    ("mathfrak", Variant::Fraktur),
    ("mathsf", Variant::SansSerif),
    ("mathtt", Variant::Monospace),
];

/// Old-style font switches (`{\rm d}x`), for the rest of the group.
const SWITCHES: &[(&str, Variant)] = &[
    ("rm", Variant::Upright),
    ("it", Variant::Italic),
    ("bf", Variant::Bold),
    ("cal", Variant::Script),
    ("sf", Variant::SansSerif),
    ("tt", Variant::Monospace),
];

const SPACES: &[(&str, f32)] = &[
    ("quad", 1.0),
    ("qquad", 2.0),
    ("enspace", 0.5),
    ("space", 0.333),
    ("nobreakspace", 0.333),
    ("thinspace", 3.0 / 18.0),
    ("medspace", 4.0 / 18.0),
    ("thickspace", 5.0 / 18.0),
    ("negthinspace", -3.0 / 18.0),
    ("negmedspace", -4.0 / 18.0),
    ("negthickspace", -5.0 / 18.0),
];

const COLORS: &[(&str, [u8; 3])] = &[
    ("white", [255, 255, 255]),
    ("red", [220, 38, 38]),
    ("green", [22, 150, 70]),
    ("blue", [37, 99, 235]),
    ("cyan", [8, 145, 178]),
    ("magenta", [192, 38, 211]),
    ("yellow", [202, 138, 4]),
    ("orange", [234, 88, 12]),
    ("purple", [126, 34, 206]),
    ("violet", [124, 58, 237]),
    ("pink", [219, 39, 119]),
    ("brown", [146, 64, 14]),
    ("teal", [13, 148, 136]),
    ("olive", [101, 113, 22]),
    ("lime", [101, 163, 13]),
    ("gray", [107, 114, 128]),
    ("grey", [107, 114, 128]),
    ("darkgray", [75, 85, 99]),
    ("lightgray", [156, 163, 175]),
];

/// `\not` before these gives the negated symbol directly.
const NEGATED: &[(&str, &str)] = &[
    ("=", "≠"),
    ("<", "≮"),
    (">", "≯"),
    ("≤", "≰"),
    ("≥", "≱"),
    ("∈", "∉"),
    ("∋", "∌"),
    ("⊂", "⊄"),
    ("⊃", "⊅"),
    ("⊆", "⊈"),
    ("⊇", "⊉"),
    ("≡", "≢"),
    ("∼", "≁"),
    ("≈", "≉"),
    ("≅", "≇"),
    ("∣", "∤"),
    ("∥", "∦"),
    ("→", "↛"),
    ("←", "↚"),
];

/// A raw piece of `\text{…}`: words, or `$…$` math inside the text.
enum TextPiece {
    Text(String),
    Math(String),
}

struct Parser {
    chars: Vec<char>,
    at: usize,
    tokens: usize,
    depth: usize,
    cells: usize,
}

impl Parser {
    fn peek(&self) -> Option<char> {
        self.chars.get(self.at).copied()
    }
    fn peek_at(&self, offset: usize) -> Option<char> {
        self.chars.get(self.at + offset).copied()
    }
    fn bump(&mut self) -> Option<char> {
        let c = self.peek()?;
        self.at += 1;
        Some(c)
    }
    fn tick(&mut self) -> Result<(), Limit> {
        self.tokens += 1;
        if self.tokens > MAX_TOKENS {
            Err(Limit::Tokens)
        } else {
            Ok(())
        }
    }
    fn enter(&mut self) -> Result<(), Limit> {
        self.depth += 1;
        if self.depth > MAX_DEPTH {
            Err(Limit::Depth)
        } else {
            Ok(())
        }
    }
    /// Skip spaces and `%` comments.
    fn skip_space(&mut self) {
        while let Some(c) = self.peek() {
            if c.is_whitespace() {
                self.at += 1;
            } else if c == '%' {
                while let Some(c) = self.bump() {
                    if c == '\n' {
                        break;
                    }
                }
            } else {
                break;
            }
        }
    }
    /// A command's name after its backslash: letters, or one other character.
    fn name(&mut self) -> String {
        match self.peek() {
            Some(c) if c.is_ascii_alphabetic() => {
                let start = self.at;
                while self.peek().is_some_and(|c| c.is_ascii_alphabetic()) {
                    self.at += 1;
                }
                self.chars[start..self.at].iter().collect()
            }
            Some(c) => {
                self.at += 1;
                c.to_string()
            }
            None => String::new(),
        }
    }
    fn star(&mut self) -> bool {
        if self.peek() == Some('*') {
            self.at += 1;
            true
        } else {
            false
        }
    }

    fn rows(&mut self, stop: Stop, variant: Variant) -> Result<Rows, Limit> {
        let mut rows: Rows = vec![Vec::new()];
        loop {
            let (cell, end) = self.list(stop, variant)?;
            self.cells += 1;
            if self.cells > MAX_CELLS {
                return Err(Limit::Cells);
            }
            if let Some(row) = rows.last_mut() {
                row.push(cell);
            }
            match end {
                End::Amp => {}
                End::Row => rows.push(Vec::new()),
                End::Stop | End::Eof => return Ok(rows),
            }
        }
    }

    fn list(&mut self, stop: Stop, variant: Variant) -> Result<(Vec<Node>, End), Limit> {
        self.enter()?;
        let result = self.list_body(stop, variant);
        self.depth -= 1;
        let (mut nodes, end) = result?;
        merge_letters(&mut nodes);
        Ok((nodes, end))
    }

    fn list_body(&mut self, stop: Stop, variant: Variant) -> Result<(Vec<Node>, End), Limit> {
        let mut out: Vec<Node> = Vec::new();
        loop {
            self.skip_space();
            let Some(c) = self.peek() else {
                return Ok((out, End::Eof));
            };
            self.tick()?;
            match c {
                '}' => {
                    self.at += 1;
                    if stop == Stop::Brace {
                        return Ok((out, End::Stop));
                    }
                }
                ']' if stop == Stop::Bracket => {
                    self.at += 1;
                    return Ok((out, End::Stop));
                }
                '&' => {
                    self.at += 1;
                    return Ok((out, End::Amp));
                }
                '^' | '_' => {
                    self.at += 1;
                    let arg = self.argument(variant)?;
                    attach(&mut out, c == '^', arg);
                }
                '\'' => {
                    let mut count = 0;
                    while self.peek() == Some('\'') {
                        self.at += 1;
                        count += 1;
                    }
                    let primes = match count {
                        1 => "′".to_owned(),
                        2 => "″".to_owned(),
                        3 => "‴".to_owned(),
                        n => "′".repeat(n),
                    };
                    attach(&mut out, true, vec![atom(&primes, Class::Ord)]);
                }
                '\\' if self.peek_at(1) == Some('\\') => {
                    self.at += 2;
                    // `\\[2pt]`: an optional row gap, ignored.
                    if self.peek() == Some('[') {
                        while let Some(c) = self.bump() {
                            if c == ']' {
                                break;
                            }
                        }
                    }
                    return Ok((out, End::Row));
                }
                '\\' => {
                    let save = self.at;
                    self.at += 1;
                    let name = self.name();
                    match name.as_str() {
                        "over" | "atop" | "choose" | "brack" | "brace" => {
                            let (den, end) = self.list(stop, variant)?;
                            let num = std::mem::take(&mut out);
                            let (open, close) = match name.as_str() {
                                "choose" => ("(", ")"),
                                "brack" => ("[", "]"),
                                "brace" => ("{", "}"),
                                _ => ("", ""),
                            };
                            out.push(Node::Frac {
                                num,
                                den,
                                rule: name == "over",
                                style: None,
                                open: open.into(),
                                close: close.into(),
                            });
                            return Ok((out, end));
                        }
                        "displaystyle" | "textstyle" | "scriptstyle" | "scriptscriptstyle" => {
                            let style = match name.as_str() {
                                "displaystyle" => Style::Display,
                                "textstyle" => Style::Text,
                                "scriptstyle" => Style::Script,
                                _ => Style::ScriptScript,
                            };
                            let (body, end) = self.list(stop, variant)?;
                            out.push(Node::Styled { style, body });
                            return Ok((out, end));
                        }
                        "color" => {
                            let color = self.color();
                            let (body, end) = self.list(stop, variant)?;
                            out.push(Node::Color { color, body });
                            return Ok((out, end));
                        }
                        name if SWITCHES.iter().any(|(n, _)| *n == name) => {
                            let switched = SWITCHES
                                .iter()
                                .find(|(n, _)| *n == name)
                                .map_or(variant, |(_, v)| *v);
                            let (body, end) = self.list(stop, switched)?;
                            out.extend(body);
                            return Ok((out, end));
                        }
                        "limits" | "nolimits" | "displaylimits" => {
                            if let Some(Node::Op { limits, .. }) = out.last_mut() {
                                *limits = match name.as_str() {
                                    "limits" => Limits::Above,
                                    "nolimits" => Limits::Beside,
                                    _ => Limits::Auto,
                                };
                            }
                        }
                        "right" => {
                            if stop == Stop::Right {
                                return Ok((out, End::Stop));
                            }
                            // A `\right` without its `\left`: the delimiter alone.
                            let delim = self.delimiter();
                            out.push(atom(&delim, Class::Close));
                        }
                        "end" => {
                            let env = self.raw_group();
                            if stop == Stop::End {
                                return Ok((out, End::Stop));
                            }
                            out.push(Node::Unknown(format!("\\end{{{env}}}")));
                        }
                        "middle" => {
                            let delim = self.delimiter();
                            out.push(Node::Middle(delim));
                        }
                        "hline" | "hdashline" | "nonumber" | "notag" | "allowbreak" => {}
                        "label" => {
                            self.raw_group();
                        }
                        _ => {
                            self.at = save;
                            let nodes = self.token(variant, false)?;
                            out.extend(nodes);
                        }
                    }
                }
                _ => {
                    let nodes = self.token(variant, false)?;
                    out.extend(nodes);
                }
            }
        }
    }

    /// One argument: a braced group, or a single token.
    fn argument(&mut self, variant: Variant) -> Result<Vec<Node>, Limit> {
        self.skip_space();
        match self.peek() {
            None | Some('}' | '&' | '^' | '_' | ']') => Ok(Vec::new()),
            Some('\\') if self.peek_at(1) == Some('\\') => Ok(Vec::new()),
            Some('{') => {
                self.at += 1;
                self.tick()?;
                let rows = self.rows(Stop::Brace, variant)?;
                Ok(list_or_table(rows))
            }
            Some(_) => {
                self.enter()?;
                let nodes = self.token(variant, true);
                self.depth -= 1;
                nodes
            }
        }
    }

    /// `[…]` after a command, when present.
    fn optional(&mut self, variant: Variant) -> Result<Option<Vec<Node>>, Limit> {
        self.skip_space();
        if self.peek() != Some('[') {
            return Ok(None);
        }
        self.at += 1;
        let (nodes, _) = self.list(Stop::Bracket, variant)?;
        Ok(Some(nodes))
    }

    /// The raw text of `{…}` (balanced), or of the next character or
    /// command when there are no braces.
    fn raw_group(&mut self) -> String {
        self.skip_space();
        match self.peek() {
            Some('{') => {
                self.at += 1;
                let start = self.at;
                let mut depth = 1usize;
                while let Some(c) = self.bump() {
                    match c {
                        '\\' => {
                            self.bump();
                        }
                        '{' => depth += 1,
                        '}' => {
                            depth -= 1;
                            if depth == 0 {
                                return self.chars[start..self.at - 1].iter().collect();
                            }
                        }
                        _ => {}
                    }
                }
                self.chars[start..].iter().collect()
            }
            Some('\\') => {
                self.at += 1;
                format!("\\{}", self.name())
            }
            Some(c) if c != '}' => {
                self.at += 1;
                c.to_string()
            }
            _ => String::new(),
        }
    }

    /// The contents of `\text{…}`: escapes resolved, `$…$` kept as math.
    fn text_pieces(&mut self) -> Vec<TextPiece> {
        let raw = self.raw_group();
        let chars: Vec<char> = raw.chars().collect();
        let mut pieces = Vec::new();
        let mut text = String::new();
        let mut i = 0;
        while i < chars.len() {
            match chars[i] {
                '\\' => {
                    i += 1;
                    let start = i;
                    while chars.get(i).is_some_and(|c| c.is_ascii_alphabetic()) {
                        i += 1;
                    }
                    if i == start {
                        match chars.get(i) {
                            Some(',') => text.push('\u{2009}'),
                            Some(';' | ':' | ' ' | '\\') => text.push(' '),
                            Some(&c) => text.push(c),
                            None => {}
                        }
                        i += 1;
                    } else {
                        let name: String = chars[start..i].iter().collect();
                        if let Some((_, symbol, _)) = SYMBOLS.iter().find(|(n, _, _)| *n == name) {
                            text.push_str(symbol);
                        }
                        // Nested font commands keep their argument's text.
                    }
                }
                '$' => {
                    let start = i + 1;
                    let mut end = start;
                    while end < chars.len() && chars[end] != '$' {
                        end += if chars[end] == '\\' { 2 } else { 1 };
                    }
                    if !text.is_empty() {
                        pieces.push(TextPiece::Text(std::mem::take(&mut text)));
                    }
                    let end = end.min(chars.len());
                    pieces.push(TextPiece::Math(chars[start.min(end)..end].iter().collect()));
                    i = end + 1;
                }
                '{' | '}' => i += 1,
                '~' => {
                    text.push('\u{a0}');
                    i += 1;
                }
                c => {
                    text.push(c);
                    i += 1;
                }
            }
        }
        if !text.is_empty() || pieces.is_empty() {
            pieces.push(TextPiece::Text(text));
        }
        pieces
    }

    /// A nested formula (`$…$` inside `\text`), within this parse's limits.
    fn nested(&mut self, source: &str) -> Result<Vec<Node>, Limit> {
        let mut inner = Parser {
            chars: source.chars().collect(),
            at: 0,
            tokens: self.tokens,
            depth: self.depth + 1,
            cells: self.cells,
        };
        let rows = inner.rows(Stop::Eof, Variant::Normal)?;
        self.tokens = inner.tokens;
        self.cells = inner.cells;
        Ok(list_or_table(rows))
    }

    /// A delimiter after `\left`, `\right`, `\middle` or `\big`; "" for `.`.
    fn delimiter(&mut self) -> String {
        self.skip_space();
        let Some(c) = self.peek() else {
            return String::new();
        };
        self.at += 1;
        let d = match c {
            '\\' => {
                let name = self.name();
                match name.as_str() {
                    "{" | "lbrace" => "{",
                    "}" | "rbrace" => "}",
                    "|" | "Vert" | "lVert" | "rVert" => "‖",
                    "vert" | "lvert" | "rvert" | "mid" => "|",
                    "langle" => "⟨",
                    "rangle" => "⟩",
                    "lfloor" => "⌊",
                    "rfloor" => "⌋",
                    "lceil" => "⌈",
                    "rceil" => "⌉",
                    "lbrack" => "[",
                    "rbrack" => "]",
                    "lgroup" => "⟮",
                    "rgroup" => "⟯",
                    "backslash" => "∖",
                    "uparrow" => "↑",
                    "downarrow" => "↓",
                    "updownarrow" => "↕",
                    "Uparrow" => "⇑",
                    "Downarrow" => "⇓",
                    "Updownarrow" => "⇕",
                    "ulcorner" => "⌜",
                    "urcorner" => "⌝",
                    "llcorner" => "⌞",
                    "lrcorner" => "⌟",
                    _ => "",
                }
            }
            '<' => "⟨",
            '>' => "⟩",
            '(' => "(",
            ')' => ")",
            '[' => "[",
            ']' => "]",
            '|' => "|",
            '/' => "/",
            '.' => "",
            _ => {
                // Not a delimiter: leave it for the formula.
                self.at -= 1;
                ""
            }
        };
        d.to_owned()
    }

    /// `\color{name}`, `\color[HTML]{RRGGBB}` or `#RRGGBB`.
    fn color(&mut self) -> Option<[u8; 3]> {
        self.skip_space();
        let mut model = String::new();
        if self.peek() == Some('[') {
            self.at += 1;
            while let Some(c) = self.bump() {
                if c == ']' {
                    break;
                }
                model.push(c);
            }
        }
        let name = self.raw_group();
        let name = name.trim();
        let hex = name.strip_prefix('#').unwrap_or(name);
        if (model.eq_ignore_ascii_case("html") || name.starts_with('#'))
            && hex.len() == 6
            && hex.chars().all(|c| c.is_ascii_hexdigit())
        {
            let byte = |i: usize| u8::from_str_radix(&hex[i..i + 2], 16).ok();
            return Some([byte(0)?, byte(2)?, byte(4)?]);
        }
        COLORS
            .iter()
            .find(|(n, _)| n.eq_ignore_ascii_case(name))
            .map(|(_, rgb)| *rgb)
    }

    /// A TeX dimension (`1em`, `-3mu`, `{2pt}`) in em.
    fn dimension(&mut self) -> f32 {
        self.skip_space();
        let braced = self.peek() == Some('{');
        if braced {
            self.at += 1;
            self.skip_space();
        }
        let mut number = String::new();
        while let Some(c) = self.peek() {
            if c.is_ascii_digit() || c == '.' || (number.is_empty() && (c == '-' || c == '+')) {
                number.push(c);
                self.at += 1;
            } else {
                break;
            }
        }
        self.skip_space();
        let mut unit = String::new();
        while unit.len() < 2 && self.peek().is_some_and(|c| c.is_ascii_alphabetic()) {
            unit.push(self.peek().unwrap_or('m'));
            self.at += 1;
        }
        if braced {
            self.skip_space();
            if self.peek() == Some('}') {
                self.at += 1;
            }
        }
        let value: f32 = number.parse().unwrap_or(0.0);
        let per_unit = match unit.as_str() {
            "em" => 1.0,
            "ex" => 0.43,
            "mu" => 1.0 / 18.0,
            "pt" => 0.1,
            "px" => 0.1,
            "pc" => 1.2,
            "mm" => 0.2845,
            "cm" => 2.845,
            "in" => 7.227,
            _ => 0.0,
        };
        let em = value * per_unit;
        if em.is_finite() {
            em.clamp(-10.0, 20.0)
        } else {
            0.0
        }
    }

    /// One token: a character, a braced group, or a command with its
    /// arguments. `single` keeps digits apart (`x^12` raises only the 1).
    fn token(&mut self, variant: Variant, single: bool) -> Result<Vec<Node>, Limit> {
        let Some(c) = self.bump() else {
            return Ok(Vec::new());
        };
        Ok(match c {
            '{' => {
                let rows = self.rows(Stop::Brace, variant)?;
                vec![Node::Group(list_or_table(rows))]
            }
            '\\' => return self.command(variant),
            '~' => vec![Node::Space(0.333)],
            '0'..='9' => {
                let mut text = c.to_string();
                while !single {
                    match (self.peek(), self.peek_at(1)) {
                        (Some(d), _) if d.is_ascii_digit() => text.push(d),
                        (Some('.'), Some(d)) if d.is_ascii_digit() => text.push('.'),
                        _ => break,
                    }
                    self.at += 1;
                }
                vec![Node::Atom {
                    text,
                    class: Class::Ord,
                    variant,
                }]
            }
            '-' => vec![atom("−", Class::Bin)],
            '*' => vec![atom("∗", Class::Bin)],
            c if c.is_alphabetic() => vec![Node::Atom {
                text: c.to_string(),
                class: Class::Ord,
                variant,
            }],
            c => {
                let mut buf = [0u8; 4];
                let s: &str = c.encode_utf8(&mut buf);
                if let Some((_, symbol, integral)) = BIG_OPS.iter().find(|(_, s2, _)| *s2 == s) {
                    vec![Node::Op {
                        text: (*symbol).to_owned(),
                        symbol: true,
                        limits: if *integral {
                            Limits::Beside
                        } else {
                            Limits::Auto
                        },
                        integral: *integral,
                    }]
                } else {
                    vec![Node::Atom {
                        text: s.to_owned(),
                        class: char_class(c),
                        variant,
                    }]
                }
            }
        })
    }

    /// A command after its backslash, with its arguments.
    fn command(&mut self, variant: Variant) -> Result<Vec<Node>, Limit> {
        let Some(c) = self.peek() else {
            return Ok(vec![Node::Unknown("\\".into())]);
        };
        if !c.is_ascii_alphabetic() {
            self.at += 1;
            return Ok(vec![match c {
                ',' => Node::Space(3.0 / 18.0),
                ':' | '>' => Node::Space(4.0 / 18.0),
                ';' => Node::Space(5.0 / 18.0),
                '!' => Node::Space(-3.0 / 18.0),
                ' ' | '\t' | '\n' | '\r' => Node::Space(0.333),
                '{' => atom("{", Class::Open),
                '}' => atom("}", Class::Close),
                '|' => atom("‖", Class::Ord),
                '#' | '$' | '%' | '&' | '_' => atom(&c.to_string(), Class::Ord),
                '\\' => return Ok(Vec::new()),
                other => Node::Unknown(format!("\\{other}")),
            }]);
        }
        let name = self.name();
        let name = name.as_str();
        let arg = |p: &mut Self| p.argument(variant);
        let one = |node: Node| Ok(vec![node]);
        match name {
            "frac" | "dfrac" | "tfrac" | "cfrac" | "binom" | "dbinom" | "tbinom" => {
                let num = arg(self)?;
                let den = arg(self)?;
                let binom = name.ends_with("binom");
                one(Node::Frac {
                    num,
                    den,
                    rule: !binom,
                    style: match name {
                        "dfrac" | "cfrac" | "dbinom" => Some(Style::Display),
                        "tfrac" | "tbinom" => Some(Style::Text),
                        _ => None,
                    },
                    open: if binom { "(" } else { "" }.into(),
                    close: if binom { ")" } else { "" }.into(),
                })
            }
            "sqrt" => {
                let index = self.optional(variant)?;
                let body = arg(self)?;
                one(Node::Sqrt { index, body })
            }
            "left" => {
                let open = self.delimiter();
                let rows = self.rows(Stop::Right, variant)?;
                let close = self.delimiter();
                one(Node::Fenced {
                    open,
                    body: list_or_table(rows),
                    close,
                })
            }
            "big" | "Big" | "bigg" | "Bigg" | "bigl" | "Bigl" | "biggl" | "Biggl" | "bigr"
            | "Bigr" | "biggr" | "Biggr" | "bigm" | "Bigm" | "biggm" | "Biggm" => {
                let size = match name.trim_end_matches(['l', 'r', 'm']) {
                    "big" => 1,
                    "Big" => 2,
                    "bigg" => 3,
                    _ => 4,
                };
                let class = match name.chars().last() {
                    Some('l') => Class::Open,
                    Some('r') => Class::Close,
                    Some('m') => Class::Rel,
                    _ => Class::Ord,
                };
                let delim = self.delimiter();
                one(Node::Big { delim, size, class })
            }
            "begin" => self.environment(),
            "text" | "textrm" | "textup" | "textnormal" | "mbox" | "hbox" | "textsf" | "texttt"
            | "textit" | "textsl" | "emph" | "textbf" | "fbox" => {
                let bold = name == "textbf";
                let italic = matches!(name, "textit" | "textsl" | "emph");
                let mut nodes = Vec::new();
                for piece in self.text_pieces() {
                    match piece {
                        TextPiece::Text(text) => nodes.push(Node::Text { text, bold, italic }),
                        TextPiece::Math(source) => nodes.push(Node::Group(self.nested(&source)?)),
                    }
                }
                if name == "fbox" {
                    return one(Node::Boxed(nodes));
                }
                Ok(nodes)
            }
            "operatorname" | "operatornamewithlimits" => {
                let limits = self.star() || name == "operatornamewithlimits";
                let raw = self.raw_group();
                let text: String = super::render(&raw)
                    .chars()
                    .filter(|c| !c.is_control())
                    .collect();
                one(Node::Op {
                    text: text.trim().to_owned(),
                    symbol: false,
                    limits: if limits { Limits::Auto } else { Limits::Beside },
                    integral: false,
                })
            }
            "mathop" | "mathbin" | "mathrel" | "mathord" | "mathopen" | "mathclose"
            | "mathpunct" | "mathinner" => {
                let class = match name {
                    "mathop" => Class::Op,
                    "mathbin" => Class::Bin,
                    "mathrel" => Class::Rel,
                    "mathopen" => Class::Open,
                    "mathclose" => Class::Close,
                    "mathpunct" => Class::Punct,
                    "mathinner" => Class::Inner,
                    _ => Class::Ord,
                };
                let body = arg(self)?;
                one(Node::Class { class, body })
            }
            "hspace" | "kern" | "mkern" | "mskip" | "hskip" | "mspace" => {
                self.star();
                one(Node::Space(self.dimension()))
            }
            "overbrace" | "underbrace" => {
                let base = arg(self)?;
                one(Node::OverUnder {
                    base,
                    over: None,
                    under: None,
                    brace: Some(name == "overbrace"),
                })
            }
            "overset" | "stackrel" | "underset" => {
                let first = arg(self)?;
                let base = arg(self)?;
                let under = name == "underset";
                one(Node::OverUnder {
                    base,
                    over: (!under).then(|| first.clone()),
                    under: under.then_some(first),
                    brace: None,
                })
            }
            "xrightarrow" | "xleftarrow" | "xlongrightarrow" | "xlongleftarrow" => {
                let under = self.optional(variant)?.unwrap_or_default();
                let over = arg(self)?;
                one(Node::XArrow {
                    left: name.contains("left"),
                    over,
                    under,
                })
            }
            "boxed" => {
                let body = arg(self)?;
                one(Node::Boxed(body))
            }
            "phantom" | "hphantom" | "vphantom" => {
                let body = arg(self)?;
                one(Node::Phantom {
                    body,
                    width: name != "vphantom",
                    height: name != "hphantom",
                })
            }
            "mathstrut" | "strut" => one(Node::Phantom {
                body: vec![atom("(", Class::Open)],
                width: false,
                height: true,
            }),
            "cancel" | "bcancel" | "xcancel" | "sout" => {
                let body = arg(self)?;
                one(Node::Cancel(body))
            }
            "not" => {
                let next = self.argument(variant)?;
                if let [Node::Atom { text, class, .. }] = next.as_slice() {
                    if let Some((_, negated)) = NEGATED.iter().find(|(s, _)| s == text) {
                        return one(atom(negated, *class));
                    }
                }
                one(Node::Not(next))
            }
            "textcolor" => {
                let color = self.color();
                let body = arg(self)?;
                one(Node::Color { color, body })
            }
            "substack" => {
                self.skip_space();
                let rows = if self.peek() == Some('{') {
                    self.at += 1;
                    self.rows(Stop::Brace, variant)?
                } else {
                    vec![vec![arg(self)?]]
                };
                one(Node::Array(Box::new(Array {
                    kind: ArrayKind::Small,
                    rows,
                    open: String::new(),
                    close: String::new(),
                })))
            }
            "pmod" | "pod" => {
                let body = arg(self)?;
                let mut nodes = vec![Node::Space(1.0), atom("(", Class::Open)];
                if name == "pmod" {
                    nodes.push(op_name("mod"));
                    nodes.push(Node::Space(1.0 / 3.0));
                }
                nodes.push(Node::Group(body));
                nodes.push(atom(")", Class::Close));
                Ok(nodes)
            }
            "bmod" => one(Node::Class {
                class: Class::Bin,
                body: vec![atom("mod", Class::Ord)],
            }),
            "mod" => {
                let body = arg(self)?;
                Ok(vec![
                    Node::Space(1.0),
                    op_name("mod"),
                    Node::Space(1.0 / 3.0),
                    Node::Group(body),
                ])
            }
            "tag" => {
                self.star();
                let raw = self.raw_group();
                Ok(vec![
                    Node::Space(2.0),
                    Node::Text {
                        text: format!("({})", super::render(&raw)),
                        bold: false,
                        italic: false,
                    },
                ])
            }
            "iff" | "implies" | "impliedby" => {
                let symbol = match name {
                    "iff" => "⟺",
                    "implies" => "⟹",
                    _ => "⟸",
                };
                Ok(vec![
                    Node::Space(5.0 / 18.0),
                    atom(symbol, Class::Rel),
                    Node::Space(5.0 / 18.0),
                ])
            }
            "dots" | "ldots" | "dotsc" | "dotso" => one(atom("…", Class::Inner)),
            "cdots" | "dotsb" | "dotsm" | "dotsi" => one(atom("⋯", Class::Inner)),
            "vdots" => one(atom("⋮", Class::Ord)),
            "ddots" => one(atom("⋱", Class::Inner)),
            _ => {
                if let Some((_, kind)) = ACCENTS.iter().find(|(n, _)| *n == name) {
                    let body = arg(self)?;
                    return one(Node::Accent { kind: *kind, body });
                }
                if let Some((_, font)) = FONTS.iter().find(|(n, _)| *n == name) {
                    let body = self.argument(*font)?;
                    return one(Node::Group(body));
                }
                if let Some((_, em)) = SPACES.iter().find(|(n, _)| *n == name) {
                    return one(Node::Space(*em));
                }
                if let Some((_, symbol, integral)) = BIG_OPS.iter().find(|(n, _, _)| *n == name) {
                    return one(Node::Op {
                        text: (*symbol).to_owned(),
                        symbol: true,
                        limits: if *integral {
                            Limits::Beside
                        } else {
                            Limits::Auto
                        },
                        integral: *integral,
                    });
                }
                if let Some((_, text, limits)) = OP_NAMES.iter().find(|(n, _, _)| *n == name) {
                    return one(Node::Op {
                        text: (*text).to_owned(),
                        symbol: false,
                        limits: if *limits {
                            Limits::Auto
                        } else {
                            Limits::Beside
                        },
                        integral: false,
                    });
                }
                if let Some((_, symbol, class)) = SYMBOLS.iter().find(|(n, _, _)| *n == name) {
                    if symbol.trim().is_empty() {
                        // `\left`/`\right` without pairs and similar no-ops.
                        return Ok(Vec::new());
                    }
                    let greek_lower = symbol
                        .chars()
                        .next()
                        .is_some_and(|c| ('α'..='ω').contains(&c) || "ϵϑϕϖϱϰϝ".contains(c));
                    return one(Node::Atom {
                        text: (*symbol).to_owned(),
                        class: *class,
                        variant: if greek_lower || variant != Variant::Normal {
                            variant
                        } else {
                            Variant::Upright
                        },
                    });
                }
                one(Node::Unknown(format!("\\{name}")))
            }
        }
    }

    /// `\begin{env} … \end{env}` (the `\begin` already read).
    fn environment(&mut self) -> Result<Vec<Node>, Limit> {
        let env = self.raw_group();
        let env = env.trim();
        let (kind, open, close) = match env {
            "matrix" => (ArrayKind::Matrix, "", ""),
            "pmatrix" => (ArrayKind::Matrix, "(", ")"),
            "bmatrix" => (ArrayKind::Matrix, "[", "]"),
            "Bmatrix" => (ArrayKind::Matrix, "{", "}"),
            "vmatrix" => (ArrayKind::Matrix, "|", "|"),
            "Vmatrix" => (ArrayKind::Matrix, "‖", "‖"),
            "smallmatrix" => (ArrayKind::Small, "", ""),
            "cases" | "dcases" => (ArrayKind::Cases, "{", ""),
            "rcases" => (ArrayKind::Cases, "", "}"),
            "aligned" | "align" | "align*" | "alignat" | "alignat*" | "alignedat" | "split"
            | "eqnarray" | "eqnarray*" | "flalign" | "flalign*" => (ArrayKind::Aligned, "", ""),
            "gathered" | "gather" | "gather*" | "equation" | "equation*" | "multline"
            | "multline*" => (ArrayKind::Gathered, "", ""),
            "array" | "darray" | "subarray" => {
                let spec = self.raw_group();
                let columns = spec
                    .chars()
                    .filter_map(|c| match c {
                        'l' | 'c' | 'r' => Some(c),
                        'p' | 'm' | 'b' => Some('l'),
                        _ => None,
                    })
                    .collect();
                (ArrayKind::Array(columns), "", "")
            }
            _ => {
                let rows = self.rows(Stop::End, Variant::Normal)?;
                return Ok(vec![
                    Node::Unknown(format!("\\begin{{{env}}}")),
                    Node::Array(Box::new(Array {
                        kind: ArrayKind::Gathered,
                        rows,
                        open: String::new(),
                        close: String::new(),
                    })),
                ]);
            }
        };
        if env.starts_with("alignat") {
            // The column-pair count.
            self.raw_group();
        }
        let mut rows = self.rows(Stop::End, Variant::Normal)?;
        while rows.len() > 1
            && rows
                .last()
                .is_some_and(|row| row.iter().all(|cell| cell.is_empty()))
        {
            rows.pop();
        }
        Ok(vec![Node::Array(Box::new(Array {
            kind,
            rows,
            open: open.into(),
            close: close.into(),
        }))])
    }
}

fn op_name(text: &str) -> Node {
    Node::Op {
        text: text.to_owned(),
        symbol: false,
        limits: Limits::Beside,
        integral: false,
    }
}

/// Put a superscript or subscript on the last node (TeX: on an empty base
/// when there is none, or when that script is already taken). Primes join
/// a following superscript (`x'^2`).
fn attach(out: &mut Vec<Node>, sup: bool, arg: Vec<Node>) {
    let is_prime = |nodes: &[Node]| {
        !nodes.is_empty()
            && nodes.iter().all(
                |n| matches!(n, Node::Atom { text, .. } if text.chars().all(|c| "′″‴⁗".contains(c))),
            )
    };
    if let Some(Node::Scripts {
        sup: slot_sup,
        sub: slot_sub,
        ..
    }) = out.last_mut()
    {
        if sup {
            match slot_sup {
                None => {
                    *slot_sup = Some(arg);
                    return;
                }
                Some(existing) if is_prime(existing) => {
                    existing.extend(arg);
                    return;
                }
                Some(_) => {}
            }
        } else if slot_sub.is_none() {
            *slot_sub = Some(arg);
            return;
        }
    }
    let base = match out.last() {
        None
        | Some(
            Node::Scripts { .. }
            | Node::Space(_)
            | Node::Styled { .. }
            | Node::Color { .. }
            | Node::Middle(_),
        ) => Node::Group(Vec::new()),
        Some(_) => out.pop().unwrap_or(Node::Group(Vec::new())),
    };
    let (sup_part, sub_part) = if sup {
        (Some(arg), None)
    } else {
        (None, Some(arg))
    };
    out.push(Node::Scripts {
        base: Box::new(base),
        sup: sup_part,
        sub: sub_part,
    });
}

/// Neighbouring letters in the same face become one run of text (fewer
/// glyph runs to lay out; the spacing between ordinary atoms is zero).
fn merge_letters(nodes: &mut Vec<Node>) {
    let mut out: Vec<Node> = Vec::with_capacity(nodes.len());
    for node in nodes.drain(..) {
        if let (
            Some(Node::Atom {
                text: prev,
                class: Class::Ord,
                variant: pv,
            }),
            Node::Atom {
                text,
                class: Class::Ord,
                variant,
            },
        ) = (out.last_mut(), &node)
        {
            let letters = |s: &str| s.chars().all(|c| c.is_ascii_alphabetic());
            if *pv == *variant && letters(prev) && letters(text) && prev.len() < 64 {
                prev.push_str(text);
                continue;
            }
        }
        out.push(node);
    }
    *nodes = out;
}

/// Greek letter variants after ω in Unicode's math alphabets.
const GREEK_EXTRA: [char; 7] = ['∂', 'ϵ', 'ϑ', 'ϰ', 'ϕ', 'ϱ', 'ϖ'];

/// The Unicode math letter for `c` in `variant` (`𝑥` for an italic x),
/// when there is one. Used for drawing and for MathML.
pub(super) fn styled_char(c: char, variant: Variant) -> Option<char> {
    let n = c as u32;
    let latin = |upper: u32, lower: u32, exceptions: &[(char, char)]| -> Option<char> {
        if let Some((_, e)) = exceptions.iter().find(|(from, _)| *from == c) {
            return Some(*e);
        }
        match c {
            'A'..='Z' => char::from_u32(upper + (n - 'A' as u32)),
            'a'..='z' => char::from_u32(lower + (n - 'a' as u32)),
            _ => None,
        }
    };
    let digit = |base: u32| {
        c.is_ascii_digit()
            .then(|| char::from_u32(base + (n - '0' as u32)))
            .flatten()
    };
    let greek = |upper: Option<u32>, lower: u32| -> Option<char> {
        match c {
            'Α'..='Ω' if n != 0x3A2 => upper.and_then(|u| char::from_u32(u + (n - 0x391))),
            'α'..='ω' => char::from_u32(lower + (n - 0x3B1)),
            _ => GREEK_EXTRA
                .iter()
                .position(|&g| g == c)
                .and_then(|i| char::from_u32(lower + 25 + i as u32)),
        }
    };
    const ITALIC: &[(char, char)] = &[('h', 'ℎ')];
    const DOUBLE: &[(char, char)] = &[
        ('C', 'ℂ'),
        ('H', 'ℍ'),
        ('N', 'ℕ'),
        ('P', 'ℙ'),
        ('Q', 'ℚ'),
        ('R', 'ℝ'),
        ('Z', 'ℤ'),
    ];
    const SCRIPT: &[(char, char)] = &[
        ('B', 'ℬ'),
        ('E', 'ℰ'),
        ('F', 'ℱ'),
        ('H', 'ℋ'),
        ('I', 'ℐ'),
        ('L', 'ℒ'),
        ('M', 'ℳ'),
        ('R', 'ℛ'),
        ('e', 'ℯ'),
        ('g', 'ℊ'),
        ('o', 'ℴ'),
    ];
    const FRAKTUR: &[(char, char)] = &[('C', 'ℭ'), ('H', 'ℌ'), ('I', 'ℑ'), ('R', 'ℜ'), ('Z', 'ℨ')];
    match variant {
        Variant::Normal => latin(0x1D434, 0x1D44E, ITALIC).or_else(|| greek(None, 0x1D6FC)),
        Variant::Italic => {
            latin(0x1D434, 0x1D44E, ITALIC).or_else(|| greek(Some(0x1D6E2), 0x1D6FC))
        }
        Variant::Upright => None,
        Variant::Bold => latin(0x1D400, 0x1D41A, &[])
            .or_else(|| digit(0x1D7CE))
            .or_else(|| greek(Some(0x1D6A8), 0x1D6C2)),
        Variant::BoldItalic => latin(0x1D468, 0x1D482, &[])
            .or_else(|| digit(0x1D7CE))
            .or_else(|| greek(Some(0x1D71C), 0x1D736)),
        Variant::DoubleStruck => latin(0x1D538, 0x1D552, DOUBLE).or_else(|| digit(0x1D7D8)),
        Variant::Script => latin(0x1D49C, 0x1D4B6, SCRIPT),
        Variant::Fraktur => latin(0x1D504, 0x1D51E, FRAKTUR),
        Variant::SansSerif => latin(0x1D5A0, 0x1D5BA, &[]).or_else(|| digit(0x1D7E2)),
        Variant::Monospace => latin(0x1D670, 0x1D68A, &[]).or_else(|| digit(0x1D7F6)),
    }
}
