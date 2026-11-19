//! Code syntax highlighting (render slice): a small, table-driven lexer per
//! language family, written for Note Lab. It colours code blocks in the Read
//! view, fenced code while writing, and exported pages.
//!
//! Every pass is linear and bounded: a block larger than `MAX_BYTES` stays
//! plain, at most `MAX_SPANS` coloured runs are kept (the rest is plain), and
//! each step of a lexer consumes at least one byte. Runs only ever start and
//! end next to an ASCII byte, so every cut falls on a character boundary.
use super::{egui, Color32};
use egui::text::{LayoutJob, TextFormat};
use std::{cell::RefCell, collections::HashMap, sync::Arc};

/// Larger blocks are shown without colour.
pub(super) const MAX_BYTES: usize = 256 * 1024;
/// Coloured runs kept per block.
const MAX_SPANS: usize = 32 * 1024;
/// Highlighted blocks remembered (by text and language).
const CACHE_ENTRIES: usize = 96;

/// What a run of code is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum Kind {
    Keyword,
    Type,
    String,
    Number,
    Comment,
    Function,
    /// `true`, `null`, `None` and friends.
    Literal,
    /// Markup tag names and CSS selectors' elements.
    Tag,
    /// Attributes, object keys, CSS properties, YAML and TOML keys.
    Attr,
    /// Shell `$VARIABLES`, Rust lifetimes.
    Variable,
    /// Markdown headings and other strong marks.
    Heading,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Span {
    pub start: u32,
    pub end: u32,
    pub kind: Kind,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum Lang {
    Rust,
    Python,
    Js,
    Json,
    Shell,
    Markup,
    Css,
    Sql,
    Go,
    C,
    Cpp,
    Java,
    CSharp,
    Yaml,
    Toml,
    Markdown,
    Plain,
}

/// The language a fence's info string names (`rust`, `py`, `{.ts}`, …).
pub(super) fn language(info: &str) -> Lang {
    let word = info
        .trim()
        .trim_start_matches(['{', '.'])
        .split([',', ' ', '}', '\t'])
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    match word.as_str() {
        "rust" | "rs" => Lang::Rust,
        "python" | "py" | "py3" | "python3" | "ipython" | "pyw" | "gyp" => Lang::Python,
        "javascript" | "js" | "jsx" | "mjs" | "cjs" | "typescript" | "ts" | "tsx" | "mts"
        | "cts" | "node" | "es6" | "javascriptreact" | "typescriptreact" => Lang::Js,
        "json" | "jsonc" | "json5" | "geojson" | "jsonl" | "webmanifest" => Lang::Json,
        "bash" | "sh" | "shell" | "zsh" | "console" | "shellsession" | "fish" | "ksh"
        | "terminal" | "shell-session" => Lang::Shell,
        "html" | "htm" | "xml" | "svg" | "xhtml" | "plist" | "xaml" | "vue" | "rss" | "atom"
        | "xsl" | "xslt" | "svelte" => Lang::Markup,
        "css" | "scss" | "less" | "sass" | "pcss" => Lang::Css,
        "sql" | "mysql" | "postgres" | "postgresql" | "psql" | "pgsql" | "sqlite" | "plsql"
        | "tsql" | "mssql" => Lang::Sql,
        "go" | "golang" => Lang::Go,
        "c" | "h" | "objc" | "objective-c" => Lang::C,
        "cpp" | "c++" | "cc" | "cxx" | "hpp" | "hh" | "hxx" | "ino" => Lang::Cpp,
        "java" => Lang::Java,
        "cs" | "csharp" | "c#" => Lang::CSharp,
        "yaml" | "yml" => Lang::Yaml,
        "toml" | "ini" | "cfg" => Lang::Toml,
        "markdown" | "md" | "mdx" => Lang::Markdown,
        _ => Lang::Plain,
    }
}

// ---------------------------------------------------------------- rules

/// One C-like family: how comments, strings and words are told apart.
struct Rules {
    line: &'static [&'static str],
    block: Option<(&'static str, &'static str)>,
    /// `/* /* */ */` nests (Rust).
    nested: bool,
    /// Quotes that end at the end of a line when left open.
    quotes: &'static [u8],
    /// Quotes that may span lines.
    long_quotes: &'static [u8],
    /// `"""` and `'''` (Python).
    triple: bool,
    keywords: &'static [&'static str],
    types: &'static [&'static str],
    literals: &'static [&'static str],
    /// Capitalised words are types.
    caps_types: bool,
    /// Keywords ignore case (SQL).
    any_case: bool,
    /// `#[attribute]` (Rust).
    hash_attr: bool,
    /// `@decorator` (Python, Java, C#).
    at_attr: bool,
    /// `$NAME` (shell).
    dollar: bool,
    /// `name!` macros (Rust).
    bang_macro: bool,
    /// `#include` lines (C, C++).
    preproc: bool,
    /// `'a` lifetimes (Rust).
    lifetimes: bool,
    /// Words that may stand right before a quote as a string prefix.
    prefixes: &'static [&'static str],
    /// `#` starts a comment only at a word start (shell).
    shell_hash: bool,
    /// `@"…"` and `$"…"` strings (C#).
    verbatim: bool,
}
const NONE: &[&str] = &[];
const BASE: Rules = Rules {
    line: &["//"],
    block: Some(("/*", "*/")),
    nested: false,
    quotes: b"\"'",
    long_quotes: b"",
    triple: false,
    keywords: NONE,
    types: NONE,
    literals: NONE,
    caps_types: false,
    any_case: false,
    hash_attr: false,
    at_attr: false,
    dollar: false,
    bang_macro: false,
    preproc: false,
    lifetimes: false,
    prefixes: NONE,
    shell_hash: false,
    verbatim: false,
};

const RUST: Rules = Rules {
    nested: true,
    quotes: b"",
    long_quotes: b"\"",
    keywords: &[
        "as",
        "async",
        "await",
        "break",
        "const",
        "continue",
        "crate",
        "dyn",
        "else",
        "enum",
        "extern",
        "fn",
        "for",
        "if",
        "impl",
        "in",
        "let",
        "loop",
        "match",
        "mod",
        "move",
        "mut",
        "pub",
        "ref",
        "return",
        "self",
        "Self",
        "static",
        "struct",
        "super",
        "trait",
        "type",
        "unsafe",
        "use",
        "where",
        "while",
        "yield",
        "union",
        "macro_rules",
    ],
    types: &[
        "i8", "i16", "i32", "i64", "i128", "isize", "u8", "u16", "u32", "u64", "u128", "usize",
        "f32", "f64", "bool", "char", "str",
    ],
    literals: &["true", "false"],
    caps_types: true,
    hash_attr: true,
    bang_macro: true,
    lifetimes: true,
    prefixes: &["b", "r", "br", "c", "cr"],
    ..BASE
};
const PYTHON: Rules = Rules {
    line: &["#"],
    block: None,
    triple: true,
    keywords: &[
        "and", "as", "assert", "async", "await", "break", "case", "class", "continue", "def",
        "del", "elif", "else", "except", "finally", "for", "from", "global", "if", "import", "in",
        "is", "lambda", "match", "nonlocal", "not", "or", "pass", "raise", "return", "try",
        "while", "with", "yield",
    ],
    types: &[
        "int",
        "float",
        "str",
        "bool",
        "list",
        "dict",
        "set",
        "tuple",
        "bytes",
        "object",
        "type",
        "complex",
        "frozenset",
        "bytearray",
    ],
    literals: &["True", "False", "None", "self", "cls"],
    caps_types: true,
    at_attr: true,
    prefixes: &[
        "f", "r", "b", "u", "rb", "br", "fr", "rf", "F", "R", "B", "U", "Rb", "bR", "Fr", "fR",
    ],
    ..BASE
};
const JS: Rules = Rules {
    long_quotes: b"`",
    keywords: &[
        "abstract",
        "as",
        "async",
        "await",
        "break",
        "case",
        "catch",
        "class",
        "const",
        "continue",
        "debugger",
        "declare",
        "default",
        "delete",
        "do",
        "else",
        "enum",
        "export",
        "extends",
        "finally",
        "for",
        "from",
        "function",
        "get",
        "if",
        "implements",
        "import",
        "in",
        "infer",
        "instanceof",
        "interface",
        "is",
        "keyof",
        "let",
        "module",
        "namespace",
        "new",
        "of",
        "private",
        "protected",
        "public",
        "readonly",
        "return",
        "satisfies",
        "set",
        "static",
        "super",
        "switch",
        "this",
        "throw",
        "try",
        "type",
        "typeof",
        "var",
        "void",
        "while",
        "with",
        "yield",
    ],
    types: &[
        "string", "number", "boolean", "any", "unknown", "never", "object", "bigint", "symbol",
    ],
    literals: &["true", "false", "null", "undefined", "NaN", "Infinity"],
    caps_types: true,
    at_attr: true,
    ..BASE
};
const SHELL: Rules = Rules {
    line: &["#"],
    block: None,
    quotes: b"",
    long_quotes: b"\"'",
    keywords: &[
        "if", "then", "else", "elif", "fi", "for", "while", "until", "do", "done", "case", "esac",
        "in", "function", "select", "return", "break", "continue", "exit", "export", "local",
        "readonly", "declare", "set", "unset", "shift", "source", "alias", "eval", "exec", "trap",
        "time",
    ],
    literals: &["true", "false"],
    dollar: true,
    shell_hash: true,
    ..BASE
};
const SQL: Rules = Rules {
    line: &["--"],
    quotes: b"",
    long_quotes: b"'\"`",
    keywords: &[
        "select",
        "from",
        "where",
        "insert",
        "into",
        "values",
        "update",
        "set",
        "delete",
        "create",
        "table",
        "index",
        "view",
        "drop",
        "alter",
        "add",
        "column",
        "primary",
        "key",
        "foreign",
        "references",
        "not",
        "default",
        "unique",
        "check",
        "and",
        "or",
        "in",
        "is",
        "like",
        "ilike",
        "between",
        "join",
        "inner",
        "left",
        "right",
        "outer",
        "full",
        "cross",
        "on",
        "as",
        "group",
        "by",
        "order",
        "having",
        "limit",
        "offset",
        "union",
        "all",
        "distinct",
        "case",
        "when",
        "then",
        "else",
        "end",
        "exists",
        "begin",
        "commit",
        "rollback",
        "transaction",
        "if",
        "returns",
        "return",
        "function",
        "procedure",
        "trigger",
        "with",
        "recursive",
        "asc",
        "desc",
        "cascade",
        "constraint",
        "database",
        "schema",
        "grant",
        "revoke",
        "use",
        "show",
        "describe",
        "explain",
        "replace",
        "temporary",
        "temp",
        "materialized",
        "partition",
        "over",
        "window",
        "rows",
        "range",
        "unbounded",
        "preceding",
        "following",
        "current",
        "row",
        "lateral",
        "natural",
        "using",
        "except",
        "intersect",
        "fetch",
        "first",
        "next",
        "only",
        "top",
        "returning",
        "conflict",
        "do",
        "nothing",
        "declare",
        "language",
        "security",
        "vacuum",
        "analyze",
    ],
    types: &[
        "int",
        "integer",
        "bigint",
        "smallint",
        "tinyint",
        "serial",
        "bigserial",
        "decimal",
        "numeric",
        "real",
        "float",
        "double",
        "precision",
        "char",
        "varchar",
        "text",
        "date",
        "time",
        "timestamp",
        "timestamptz",
        "interval",
        "boolean",
        "bool",
        "blob",
        "clob",
        "json",
        "jsonb",
        "uuid",
        "bytea",
        "money",
        "nvarchar",
        "datetime",
    ],
    literals: &["true", "false", "null"],
    any_case: true,
    ..BASE
};
const GO: Rules = Rules {
    quotes: b"\"'",
    long_quotes: b"`",
    keywords: &[
        "break",
        "case",
        "chan",
        "const",
        "continue",
        "default",
        "defer",
        "else",
        "fallthrough",
        "for",
        "func",
        "go",
        "goto",
        "if",
        "import",
        "interface",
        "map",
        "package",
        "range",
        "return",
        "select",
        "struct",
        "switch",
        "type",
        "var",
    ],
    types: &[
        "bool",
        "byte",
        "complex64",
        "complex128",
        "error",
        "float32",
        "float64",
        "int",
        "int8",
        "int16",
        "int32",
        "int64",
        "rune",
        "string",
        "uint",
        "uint8",
        "uint16",
        "uint32",
        "uint64",
        "uintptr",
        "any",
    ],
    literals: &["true", "false", "nil", "iota"],
    ..BASE
};
const C_KEYWORDS: &[&str] = &[
    "auto", "break", "case", "const", "continue", "default", "do", "else", "enum", "extern", "for",
    "goto", "if", "inline", "register", "restrict", "return", "signed", "sizeof", "static",
    "struct", "switch", "typedef", "union", "unsigned", "volatile", "while",
];
const C_TYPES: &[&str] = &[
    "char",
    "short",
    "int",
    "long",
    "float",
    "double",
    "void",
    "bool",
    "_Bool",
    "size_t",
    "ssize_t",
    "int8_t",
    "int16_t",
    "int32_t",
    "int64_t",
    "uint8_t",
    "uint16_t",
    "uint32_t",
    "uint64_t",
    "intptr_t",
    "uintptr_t",
    "FILE",
    "wchar_t",
];
const C: Rules = Rules {
    keywords: C_KEYWORDS,
    types: C_TYPES,
    literals: &["NULL", "true", "false"],
    preproc: true,
    prefixes: &["L", "u", "U", "u8"],
    ..BASE
};
const CPP: Rules = Rules {
    keywords: &[
        "alignas",
        "alignof",
        "auto",
        "break",
        "case",
        "catch",
        "class",
        "co_await",
        "co_return",
        "co_yield",
        "concept",
        "const",
        "const_cast",
        "consteval",
        "constexpr",
        "continue",
        "decltype",
        "default",
        "delete",
        "do",
        "dynamic_cast",
        "else",
        "enum",
        "explicit",
        "export",
        "extern",
        "final",
        "for",
        "friend",
        "goto",
        "if",
        "inline",
        "mutable",
        "namespace",
        "new",
        "noexcept",
        "operator",
        "override",
        "private",
        "protected",
        "public",
        "register",
        "reinterpret_cast",
        "requires",
        "return",
        "signed",
        "sizeof",
        "static",
        "static_assert",
        "static_cast",
        "struct",
        "switch",
        "template",
        "this",
        "throw",
        "try",
        "typedef",
        "typeid",
        "typename",
        "union",
        "unsigned",
        "using",
        "virtual",
        "volatile",
        "while",
    ],
    types: C_TYPES,
    literals: &["true", "false", "nullptr", "NULL"],
    caps_types: true,
    preproc: true,
    prefixes: &["L", "u", "U", "u8", "R"],
    ..BASE
};
const JAVA: Rules = Rules {
    keywords: &[
        "abstract",
        "assert",
        "break",
        "case",
        "catch",
        "class",
        "const",
        "continue",
        "default",
        "do",
        "else",
        "enum",
        "extends",
        "final",
        "finally",
        "for",
        "goto",
        "if",
        "implements",
        "import",
        "instanceof",
        "interface",
        "native",
        "new",
        "non-sealed",
        "package",
        "permits",
        "private",
        "protected",
        "public",
        "record",
        "return",
        "sealed",
        "static",
        "strictfp",
        "super",
        "switch",
        "synchronized",
        "this",
        "throw",
        "throws",
        "transient",
        "try",
        "var",
        "volatile",
        "while",
        "yield",
    ],
    types: &[
        "boolean", "byte", "char", "double", "float", "int", "long", "short", "void",
    ],
    literals: &["true", "false", "null"],
    caps_types: true,
    at_attr: true,
    long_quotes: b"",
    triple: true,
    ..BASE
};
const CSHARP: Rules = Rules {
    keywords: &[
        "abstract",
        "as",
        "async",
        "await",
        "base",
        "break",
        "case",
        "catch",
        "checked",
        "class",
        "const",
        "continue",
        "default",
        "delegate",
        "do",
        "else",
        "enum",
        "event",
        "explicit",
        "extern",
        "finally",
        "fixed",
        "for",
        "foreach",
        "get",
        "goto",
        "if",
        "implicit",
        "in",
        "init",
        "interface",
        "internal",
        "is",
        "lock",
        "nameof",
        "namespace",
        "new",
        "operator",
        "out",
        "override",
        "params",
        "private",
        "protected",
        "public",
        "readonly",
        "record",
        "ref",
        "return",
        "sealed",
        "set",
        "sizeof",
        "stackalloc",
        "static",
        "struct",
        "switch",
        "this",
        "throw",
        "try",
        "typeof",
        "unchecked",
        "unsafe",
        "using",
        "var",
        "virtual",
        "void",
        "volatile",
        "when",
        "where",
        "while",
        "yield",
    ],
    types: &[
        "bool", "byte", "char", "decimal", "double", "dynamic", "float", "int", "long", "object",
        "sbyte", "short", "string", "uint", "ulong", "ushort",
    ],
    literals: &["true", "false", "null", "value"],
    caps_types: true,
    verbatim: true,
    ..BASE
};

// ---------------------------------------------------------------- the lexer

struct Lexer<'a> {
    s: &'a [u8],
    out: Vec<Span>,
}
impl Lexer<'_> {
    fn push(&mut self, start: usize, end: usize, kind: Kind) {
        if end <= start || self.out.len() >= MAX_SPANS {
            return;
        }
        if let Some(last) = self.out.last_mut() {
            if last.kind == kind && last.end as usize == start {
                last.end = end as u32;
                return;
            }
        }
        self.out.push(Span {
            start: start as u32,
            end: end as u32,
            kind,
        });
    }
    fn at(&self, i: usize, pattern: &str) -> bool {
        self.s
            .get(i..i + pattern.len())
            .is_some_and(|b| b == pattern.as_bytes())
    }
    fn find(&self, from: usize, pattern: &str) -> Option<usize> {
        let p = pattern.as_bytes();
        if p.is_empty() || from >= self.s.len() {
            return None;
        }
        self.s[from..]
            .windows(p.len())
            .position(|w| w == p)
            .map(|i| from + i)
    }
    fn line_end(&self, from: usize) -> usize {
        self.s[from.min(self.s.len())..]
            .iter()
            .position(|&b| b == b'\n')
            .map_or(self.s.len(), |i| from + i)
    }
    /// A quoted string from `i` (at the quote): its end (after the closing
    /// quote, or where it stops when left open).
    fn string(&self, i: usize, quote: u8, long: bool, escapes: bool) -> usize {
        let mut j = i + 1;
        while j < self.s.len() {
            match self.s[j] {
                b'\\' if escapes => j += 2,
                b'\n' if !long => return j,
                c if c == quote => return j + 1,
                _ => j += 1,
            }
        }
        self.s.len()
    }
}
fn ident_start(b: u8) -> bool {
    b.is_ascii_alphabetic() || b == b'_' || b >= 0x80
}
fn ident_char(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_' || b >= 0x80
}
fn word_end(s: &[u8], mut i: usize) -> usize {
    while i < s.len() && ident_char(s[i]) {
        i += 1;
    }
    i
}
fn number_end(s: &[u8], mut i: usize) -> usize {
    while i < s.len() {
        let b = s[i];
        if b.is_ascii_alphanumeric() || b == b'_' {
            i += 1;
        } else if b == b'.' && s.get(i + 1).is_some_and(u8::is_ascii_digit) {
            i += 1;
        } else if matches!(b, b'+' | b'-')
            && matches!(s[i - 1], b'e' | b'E')
            && s.get(i + 1).is_some_and(u8::is_ascii_digit)
        {
            i += 1;
        } else {
            break;
        }
    }
    i
}
fn listed(list: &[&str], word: &str, any_case: bool) -> bool {
    if any_case {
        list.iter().any(|k| k.eq_ignore_ascii_case(word))
    } else {
        list.contains(&word)
    }
}

fn code(lx: &mut Lexer<'_>, r: &Rules) {
    let s = lx.s;
    let mut i = 0;
    let mut line_start = true;
    while i < s.len() {
        let b = s[i];
        if b == b'\n' {
            line_start = true;
            i += 1;
            continue;
        }
        if b == b' ' || b == b'\t' || b == b'\r' {
            i += 1;
            continue;
        }
        let at_line_start = std::mem::replace(&mut line_start, false);
        // Comments.
        if let Some(open) = r.line.iter().find(|p| lx.at(i, p)) {
            let word_start = i == 0 || matches!(s[i - 1], b' ' | b'\t' | b'\n' | b';' | b'(');
            if !r.shell_hash || *open != "#" || word_start {
                let end = lx.line_end(i);
                lx.push(i, end, Kind::Comment);
                i = end;
                continue;
            }
        }
        if let Some((open, close)) = r.block {
            if lx.at(i, open) {
                let mut depth = 1usize;
                let mut j = i + open.len();
                while j < s.len() && depth > 0 {
                    if lx.at(j, close) {
                        depth -= 1;
                        j += close.len();
                    } else if r.nested && lx.at(j, open) {
                        depth = (depth + 1).min(64);
                        j += open.len();
                    } else {
                        j += 1;
                    }
                }
                lx.push(i, j, Kind::Comment);
                i = j;
                continue;
            }
        }
        // Preprocessor lines and attributes.
        if r.preproc && b == b'#' && at_line_start {
            let end = word_end(s, i + 1);
            lx.push(i, end, Kind::Keyword);
            i = end.max(i + 1);
            continue;
        }
        if r.hash_attr && b == b'#' && matches!(s.get(i + 1), Some(b'[') | Some(b'!')) {
            let end = lx.line_end(i);
            let close = s[i..end]
                .iter()
                .position(|&c| c == b']')
                .map_or(end, |p| i + p + 1);
            lx.push(i, close, Kind::Attr);
            i = close;
            continue;
        }
        if r.at_attr && b == b'@' && s.get(i + 1).is_some_and(|&c| ident_start(c)) {
            let end = word_end(s, i + 1);
            lx.push(i, end, Kind::Attr);
            i = end;
            continue;
        }
        if r.dollar && b == b'$' {
            let end = match s.get(i + 1) {
                Some(b'{') => s[i..]
                    .iter()
                    .take(256)
                    .position(|&c| c == b'}' || c == b'\n')
                    .map_or(i + 2, |p| i + p + 1),
                Some(&c) if ident_start(c) => word_end(s, i + 1),
                Some(c) if c.is_ascii_digit() || b"@#?*!$-".contains(c) => i + 2,
                _ => i + 1,
            };
            lx.push(i, end, Kind::Variable);
            i = end;
            continue;
        }
        // Strings.
        if r.triple && (lx.at(i, "\"\"\"") || lx.at(i, "'''")) {
            let close = if b == b'"' { "\"\"\"" } else { "'''" };
            let end = lx.find(i + 3, close).map_or(s.len(), |j| j + 3);
            lx.push(i, end, Kind::String);
            i = end;
            continue;
        }
        if r.lifetimes && b == b'\'' {
            // A character ('x', '\n', 'é') or a lifetime ('a).
            let width = match s.get(i + 1) {
                Some(&c) if c >= 0xF0 => 4,
                Some(&c) if c >= 0xE0 => 3,
                Some(&c) if c >= 0xC0 => 2,
                _ => 1,
            };
            let char_literal = s.get(i + 1) == Some(&b'\\') || s.get(i + 1 + width) == Some(&b'\'');
            if char_literal {
                let end = lx.string(i, b'\'', false, true);
                lx.push(i, end, Kind::String);
                i = end;
            } else {
                let end = word_end(s, i + 1).max(i + 1);
                lx.push(i, end, Kind::Variable);
                i = end;
            }
            continue;
        }
        if r.quotes.contains(&b) || r.long_quotes.contains(&b) {
            let long = r.long_quotes.contains(&b);
            let escapes = !(r.shell_hash && b == b'\'');
            let end = lx.string(i, b, long, escapes);
            lx.push(i, end, Kind::String);
            i = end;
            continue;
        }
        // C# verbatim and interpolated strings.
        if r.verbatim && matches!(b, b'@' | b'$') {
            let q = s[i..].iter().take(3).position(|&c| c == b'"');
            if let Some(q) = q.filter(|&q| s[i..i + q].iter().all(|c| matches!(c, b'@' | b'$'))) {
                let end = lx.string(i + q, b'"', true, s[i..i + q].contains(&b'$'));
                lx.push(i, end, Kind::String);
                i = end;
                continue;
            }
        }
        // Numbers.
        if b.is_ascii_digit()
            || (b == b'.'
                && s.get(i + 1).is_some_and(u8::is_ascii_digit)
                && (i == 0 || !ident_char(s[i - 1])))
        {
            let end = number_end(s, i + 1);
            lx.push(i, end, Kind::Number);
            i = end;
            continue;
        }
        // Words.
        if ident_start(b) || (b == b'$' && !r.dollar) {
            let end = word_end(s, i + 1);
            let word = std::str::from_utf8(&s[i..end]).unwrap_or("");
            // A string prefix: `r"…"`, `f'…'`, `b"…"`.
            if let Some(&q) = s.get(end) {
                if (q == b'"' || q == b'\'' || (q == b'#' && word.ends_with('r')))
                    && listed(r.prefixes, word, false)
                {
                    let end = if q == b'#' {
                        // Rust raw string: r#"…"#.
                        let hashes = s[end..].iter().take_while(|&&c| c == b'#').count();
                        if s.get(end + hashes) == Some(&b'"') {
                            let mut close = String::from("\"");
                            close.extend(std::iter::repeat_n('#', hashes.min(16)));
                            lx.find(end + hashes + 1, &close)
                                .map_or(s.len(), |j| j + close.len())
                        } else {
                            end
                        }
                    } else if r.triple && (lx.at(end, "\"\"\"") || lx.at(end, "'''")) {
                        let close = if q == b'"' { "\"\"\"" } else { "'''" };
                        lx.find(end + 3, close).map_or(s.len(), |j| j + 3)
                    } else {
                        let long = r.long_quotes.contains(&q);
                        lx.string(end, q, long, !word.contains(['r', 'R']))
                    };
                    if end > i + word.len() {
                        lx.push(i, end, Kind::String);
                        i = end;
                        continue;
                    }
                }
            }
            let kind = if listed(r.keywords, word, r.any_case) {
                Some(Kind::Keyword)
            } else if listed(r.literals, word, r.any_case) {
                Some(Kind::Literal)
            } else if listed(r.types, word, r.any_case) {
                Some(Kind::Type)
            } else if r.bang_macro && s.get(end) == Some(&b'!') && s.get(end + 1) != Some(&b'=') {
                lx.push(i, end + 1, Kind::Function);
                i = end + 1;
                continue;
            } else if s.get(end) == Some(&b'(') {
                Some(Kind::Function)
            } else if r.caps_types && word.as_bytes()[0].is_ascii_uppercase() {
                Some(Kind::Type)
            } else {
                None
            };
            if let Some(kind) = kind {
                lx.push(i, end, kind);
            }
            i = end;
            continue;
        }
        // Shell options: `--flag`, `-x`.
        if r.shell_hash
            && b == b'-'
            && (i == 0 || matches!(s[i - 1], b' ' | b'\t'))
            && s.get(i + 1)
                .is_some_and(|&c| c == b'-' || c.is_ascii_alphabetic())
        {
            let mut end = i + 1;
            while end < s.len() && (s[end].is_ascii_alphanumeric() || matches!(s[end], b'-' | b'_'))
            {
                end += 1;
            }
            lx.push(i, end, Kind::Attr);
            i = end;
            continue;
        }
        i += 1;
    }
}

fn json(lx: &mut Lexer<'_>) {
    let s = lx.s;
    let mut i = 0;
    while i < s.len() {
        let b = s[i];
        if lx.at(i, "//") {
            let end = lx.line_end(i);
            lx.push(i, end, Kind::Comment);
            i = end;
        } else if lx.at(i, "/*") {
            let end = lx.find(i + 2, "*/").map_or(s.len(), |j| j + 2);
            lx.push(i, end, Kind::Comment);
            i = end;
        } else if b == b'"' || b == b'\'' {
            let end = lx.string(i, b, false, true);
            let mut j = end;
            while j < s.len() && matches!(s[j], b' ' | b'\t') {
                j += 1;
            }
            let kind = if s.get(j) == Some(&b':') {
                Kind::Attr
            } else {
                Kind::String
            };
            lx.push(i, end, kind);
            i = end;
        } else if b.is_ascii_digit() || (b == b'-' && s.get(i + 1).is_some_and(u8::is_ascii_digit))
        {
            let end = number_end(s, i + 1);
            lx.push(i, end, Kind::Number);
            i = end;
        } else if ident_start(b) {
            let end = word_end(s, i + 1);
            let word = &s[i..end];
            if matches!(word, b"true" | b"false" | b"null" | b"NaN" | b"Infinity") {
                lx.push(i, end, Kind::Literal);
            }
            i = end;
        } else {
            i += 1;
        }
    }
}

fn markup(lx: &mut Lexer<'_>, depth: usize) {
    let s = lx.s;
    let mut i = 0;
    while i < s.len() {
        let b = s[i];
        if lx.at(i, "<!--") {
            let end = lx.find(i + 4, "-->").map_or(s.len(), |j| j + 3);
            lx.push(i, end, Kind::Comment);
            i = end;
        } else if lx.at(i, "<![CDATA[") {
            let end = lx.find(i + 9, "]]>").map_or(s.len(), |j| j + 3);
            lx.push(i, end, Kind::String);
            i = end;
        } else if lx.at(i, "<!") || lx.at(i, "<?") {
            let end = s[i..]
                .iter()
                .position(|&c| c == b'>')
                .map_or(s.len(), |p| i + p + 1);
            lx.push(i, end, Kind::Keyword);
            i = end;
        } else if b == b'<' && s.get(i + 1).is_some_and(|&c| c == b'/' || ident_start(c)) {
            let name_start = if s[i + 1] == b'/' { i + 2 } else { i + 1 };
            let mut j = name_start;
            while j < s.len() && (ident_char(s[j]) || matches!(s[j], b'-' | b':' | b'.')) {
                j += 1;
            }
            let name = s[name_start..j].to_ascii_lowercase();
            lx.push(name_start, j, Kind::Tag);
            // Attributes up to the end of the tag.
            while j < s.len() && s[j] != b'>' && s[j] != b'<' {
                let c = s[j];
                if c == b'"' || c == b'\'' {
                    let end = lx.string(j, c, true, false);
                    lx.push(j, end, Kind::String);
                    j = end;
                } else if ident_start(c) {
                    let mut end = j + 1;
                    while end < s.len()
                        && (ident_char(s[end]) || matches!(s[end], b'-' | b':' | b'.'))
                    {
                        end += 1;
                    }
                    let after_eq = j > 0
                        && s[..j].iter().rev().find(|c| !c.is_ascii_whitespace()) == Some(&b'=');
                    lx.push(j, end, if after_eq { Kind::String } else { Kind::Attr });
                    j = end;
                } else {
                    j += 1;
                }
            }
            let tag_end = (j + 1).min(s.len());
            i = tag_end;
            // Script and style bodies, one level deep.
            if s[i.saturating_sub(1)..].first() == Some(&b'>')
                && s.get(name_start.saturating_sub(1)) != Some(&b'/')
                && depth == 0
                && (name == b"script" || name == b"style")
            {
                let close = if name == b"script" {
                    "</script"
                } else {
                    "</style"
                };
                let end = find_ascii_ci(s, i, close).unwrap_or(s.len());
                let inner = Lang::from_markup(&name);
                let spans = highlight_inner(&s[i..end], inner, depth + 1);
                for sp in spans {
                    lx.push(i + sp.start as usize, i + sp.end as usize, sp.kind);
                }
                i = end;
            }
        } else if b == b'&' {
            let end = s[i + 1..]
                .iter()
                .take(32)
                .position(|&c| c == b';')
                .filter(|&p| {
                    p > 0
                        && s[i + 1..i + 1 + p]
                            .iter()
                            .all(|c| c.is_ascii_alphanumeric() || *c == b'#')
                })
                .map(|p| i + p + 2);
            match end {
                Some(end) => {
                    lx.push(i, end, Kind::Literal);
                    i = end;
                }
                None => i += 1,
            }
        } else {
            i += 1;
        }
    }
}
impl Lang {
    fn from_markup(name: &[u8]) -> Lang {
        if name == b"style" {
            Lang::Css
        } else {
            Lang::Js
        }
    }
}
fn find_ascii_ci(s: &[u8], from: usize, pattern: &str) -> Option<usize> {
    let p = pattern.as_bytes();
    if from >= s.len() {
        return None;
    }
    s[from..]
        .windows(p.len())
        .position(|w| w.eq_ignore_ascii_case(p))
        .map(|i| from + i)
}

fn css(lx: &mut Lexer<'_>) {
    let s = lx.s;
    let mut i = 0;
    let mut depth = 0usize;
    while i < s.len() {
        let b = s[i];
        if lx.at(i, "/*") {
            let end = lx.find(i + 2, "*/").map_or(s.len(), |j| j + 2);
            lx.push(i, end, Kind::Comment);
            i = end;
        } else if depth > 0 && lx.at(i, "//") {
            let end = lx.line_end(i);
            lx.push(i, end, Kind::Comment);
            i = end;
        } else if b == b'"' || b == b'\'' {
            let end = lx.string(i, b, false, true);
            lx.push(i, end, Kind::String);
            i = end;
        } else if b == b'{' {
            depth = (depth + 1).min(64);
            i += 1;
        } else if b == b'}' {
            depth = depth.saturating_sub(1);
            i += 1;
        } else if b == b'@' {
            let end = word_end_dash(s, i + 1);
            lx.push(i, end, Kind::Keyword);
            i = end;
        } else if b == b'!' && lx.at(i, "!important") {
            lx.push(i, i + 10, Kind::Keyword);
            i += 10;
        } else if b == b'#' && depth > 0 {
            let end = word_end_dash(s, i + 1);
            lx.push(i, end, Kind::Number);
            i = end;
        } else if b.is_ascii_digit()
            || (matches!(b, b'.' | b'-') && s.get(i + 1).is_some_and(u8::is_ascii_digit))
        {
            let mut end = number_end(s, i + 1);
            if s.get(end) == Some(&b'%') {
                end += 1;
            }
            lx.push(i, end, Kind::Number);
            i = end;
        } else if (b == b'.' || b == b'#') && depth == 0 {
            let end = word_end_dash(s, i + 1);
            lx.push(i, end, Kind::Type);
            i = end;
        } else if b == b':' && depth == 0 {
            let start = i;
            let mut end = i + 1;
            if s.get(end) == Some(&b':') {
                end += 1;
            }
            let end = word_end_dash(s, end);
            lx.push(start, end, Kind::Keyword);
            i = end;
        } else if ident_start(b)
            || (b == b'-' && s.get(i + 1).is_some_and(|&c| ident_start(c) || c == b'-'))
        {
            let end = word_end_dash(s, i + 1);
            let mut j = end;
            while j < s.len() && matches!(s[j], b' ' | b'\t') {
                j += 1;
            }
            let kind = if depth == 0 {
                Some(Kind::Tag)
            } else if s.get(j) == Some(&b':') && !lx.at(j, "::") {
                Some(Kind::Attr)
            } else if s.get(end) == Some(&b'(') {
                Some(Kind::Function)
            } else {
                None
            };
            if let Some(kind) = kind {
                lx.push(i, end, kind);
            }
            i = end;
        } else {
            i += 1;
        }
    }
}
fn word_end_dash(s: &[u8], mut i: usize) -> usize {
    while i < s.len() && (ident_char(s[i]) || s[i] == b'-') {
        i += 1;
    }
    i
}

/// A scalar after a YAML or TOML key: strings, numbers, literals, comments.
fn scalar(lx: &mut Lexer<'_>, mut i: usize, end: usize, yaml: bool) {
    let s = lx.s;
    while i < end {
        let b = s[i];
        if b == b'#' && (i == 0 || matches!(s[i - 1], b' ' | b'\t')) {
            lx.push(i, end, Kind::Comment);
            return;
        }
        if b == b'"' || b == b'\'' {
            let close = lx.string(i, b, false, b == b'"').min(end);
            lx.push(i, close, Kind::String);
            i = close;
        } else if yaml && matches!(b, b'&' | b'*') && s.get(i + 1).is_some_and(|&c| ident_char(c)) {
            let e = word_end_dash(s, i + 1).min(end);
            lx.push(i, e, Kind::Variable);
            i = e;
        } else if yaml && b == b'!' {
            let mut e = i + 1;
            while e < end && !s[e].is_ascii_whitespace() {
                e += 1;
            }
            lx.push(i, e, Kind::Keyword);
            i = e;
        } else if b.is_ascii_digit()
            || (matches!(b, b'-' | b'+') && s.get(i + 1).is_some_and(u8::is_ascii_digit))
        {
            let mut e = i + 1;
            while e < end
                && (s[e].is_ascii_alphanumeric()
                    || matches!(s[e], b'.' | b':' | b'-' | b'_' | b'+'))
            {
                e += 1;
            }
            lx.push(i, e, Kind::Number);
            i = e;
        } else if ident_start(b) {
            let e = word_end(s, i + 1).min(end);
            let word = &s[i..e];
            let literal = matches!(
                word.to_ascii_lowercase().as_slice(),
                b"true" | b"false" | b"null" | b"yes" | b"no" | b"on" | b"off" | b"nan" | b"inf"
            );
            if literal {
                lx.push(i, e, Kind::Literal);
            }
            i = e;
        } else if yaml && b == b'~' {
            lx.push(i, i + 1, Kind::Literal);
            i += 1;
        } else {
            i += 1;
        }
    }
}

fn yaml(lx: &mut Lexer<'_>) {
    let s = lx.s;
    let mut start = 0;
    while start < s.len() {
        let end = lx.line_end(start);
        let mut i = start;
        while i < end && matches!(s[i], b' ' | b'\t') {
            i += 1;
        }
        // Sequence markers.
        while i < end && s[i] == b'-' && s.get(i + 1).is_none_or(|&c| c == b' ' || c == b'\n') {
            lx.push(i, i + 1, Kind::Keyword);
            i += 1;
            while i < end && s[i] == b' ' {
                i += 1;
            }
        }
        if i < end {
            if s[i] == b'#' {
                lx.push(i, end, Kind::Comment);
            } else if (lx.at(i, "---") || lx.at(i, "...")) && i == start {
                lx.push(i, i + 3, Kind::Keyword);
                scalar(lx, i + 3, end, true);
            } else {
                // A key: up to `: ` or a line-ending `:`.
                let key_end = (i..end)
                    .find(|&j| s[j] == b':' && (j + 1 == end || matches!(s[j + 1], b' ' | b'\t')));
                let quoted_value = matches!(s[i], b'"' | b'\'' | b'[' | b'{');
                match key_end {
                    Some(k) if !quoted_value || matches!(s[i], b'"' | b'\'') => {
                        lx.push(i, k, Kind::Attr);
                        scalar(lx, k + 1, end, true);
                    }
                    _ => scalar(lx, i, end, true),
                }
            }
        }
        start = end + 1;
    }
}

fn toml(lx: &mut Lexer<'_>) {
    let s = lx.s;
    let mut i = 0;
    let mut depth = 0usize;
    let mut line_start = true;
    while i < s.len() {
        let b = s[i];
        if b == b'\n' {
            line_start = depth == 0;
            i += 1;
            continue;
        }
        if matches!(b, b' ' | b'\t' | b'\r') {
            i += 1;
            continue;
        }
        if b == b'#' || (b == b';' && line_start) {
            let end = lx.line_end(i);
            lx.push(i, end, Kind::Comment);
            i = end;
            continue;
        }
        if std::mem::replace(&mut line_start, false) {
            if b == b'[' {
                let end = lx.line_end(i);
                let close = s[i..end]
                    .iter()
                    .rposition(|&c| c == b']')
                    .map_or(end, |p| i + p + 1);
                lx.push(i, close, Kind::Tag);
                i = close;
                continue;
            }
            // A key up to `=`.
            let end = lx.line_end(i);
            if let Some(eq) = s[i..end].iter().position(|&c| c == b'=' || c == b':') {
                let mut k = i + eq;
                while k > i && matches!(s[k - 1], b' ' | b'\t') {
                    k -= 1;
                }
                lx.push(i, k, Kind::Attr);
                i += eq + 1;
                continue;
            }
        }
        if lx.at(i, "\"\"\"") || lx.at(i, "'''") {
            let close = if b == b'"' { "\"\"\"" } else { "'''" };
            let end = lx.find(i + 3, close).map_or(s.len(), |j| j + 3);
            lx.push(i, end, Kind::String);
            i = end;
        } else if b == b'"' || b == b'\'' {
            let end = lx.string(i, b, false, b == b'"');
            lx.push(i, end, Kind::String);
            i = end;
        } else if b == b'[' || b == b'{' {
            depth = (depth + 1).min(64);
            i += 1;
        } else if b == b']' || b == b'}' {
            depth = depth.saturating_sub(1);
            i += 1;
        } else {
            let end = lx.line_end(i);
            let stop = (i..end)
                .find(|&j| matches!(s[j], b',' | b']' | b'}' | b'[' | b'{' | b'"' | b'\'' | b'#'))
                .unwrap_or(end);
            scalar(lx, i, stop.max(i + 1), false);
            i = stop.max(i + 1);
        }
    }
}

fn markdown(lx: &mut Lexer<'_>) {
    let s = lx.s;
    let mut start = 0;
    let mut fence: Option<u8> = None;
    while start < s.len() {
        let end = lx.line_end(start);
        let line = &s[start..end];
        let indent = line.iter().take_while(|&&c| c == b' ').count();
        let content = &line[indent..];
        let fence_mark = content
            .first()
            .filter(|&&c| c == b'`' || c == b'~')
            .filter(|&&c| content.iter().take_while(|&&x| x == c).count() >= 3)
            .copied();
        if let Some(open) = fence {
            if fence_mark == Some(open) {
                fence = None;
            }
            lx.push(start, end, Kind::String);
        } else if let Some(mark) = fence_mark {
            fence = Some(mark);
            lx.push(start, end, Kind::String);
        } else if content.first() == Some(&b'#') {
            lx.push(start, end, Kind::Heading);
        } else if content.first() == Some(&b'>') {
            lx.push(start + indent, start + indent + 1, Kind::Comment);
            md_inline(lx, start + indent + 1, end);
        } else {
            let marker = match content.first() {
                Some(b'-' | b'*' | b'+') if content.get(1) == Some(&b' ') => 1,
                Some(c) if c.is_ascii_digit() => {
                    let d = content.iter().take_while(|c| c.is_ascii_digit()).count();
                    if matches!(content.get(d), Some(b'.' | b')')) {
                        d + 1
                    } else {
                        0
                    }
                }
                _ => 0,
            };
            lx.push(start + indent, start + indent + marker, Kind::Keyword);
            md_inline(lx, start + indent + marker, end);
        }
        start = end + 1;
    }
}
fn md_inline(lx: &mut Lexer<'_>, mut i: usize, end: usize) {
    let s = lx.s;
    while i < end {
        match s[i] {
            b'`' => {
                let close = s[i + 1..end]
                    .iter()
                    .position(|&c| c == b'`')
                    .map_or(end, |p| i + p + 2);
                lx.push(i, close, Kind::String);
                i = close;
            }
            b'[' => {
                let close = s[i + 1..end]
                    .iter()
                    .position(|&c| c == b']')
                    .map_or(i + 1, |p| i + p + 2);
                lx.push(i, close, Kind::Function);
                if s.get(close) == Some(&b'(') {
                    let paren = s[close..end]
                        .iter()
                        .position(|&c| c == b')')
                        .map_or(end, |p| close + p + 1);
                    lx.push(close, paren, Kind::String);
                    i = paren;
                } else {
                    i = close;
                }
            }
            b'*' | b'_' if s.get(i + 1) == Some(&s[i]) => {
                lx.push(i, i + 2, Kind::Keyword);
                i += 2;
            }
            _ => i += 1,
        }
    }
}

fn highlight_inner(s: &[u8], lang: Lang, depth: usize) -> Vec<Span> {
    let mut lx = Lexer { s, out: Vec::new() };
    match lang {
        Lang::Rust => code(&mut lx, &RUST),
        Lang::Python => code(&mut lx, &PYTHON),
        Lang::Js => code(&mut lx, &JS),
        Lang::Shell => code(&mut lx, &SHELL),
        Lang::Sql => code(&mut lx, &SQL),
        Lang::Go => code(&mut lx, &GO),
        Lang::C => code(&mut lx, &C),
        Lang::Cpp => code(&mut lx, &CPP),
        Lang::Java => code(&mut lx, &JAVA),
        Lang::CSharp => code(&mut lx, &CSHARP),
        Lang::Json => json(&mut lx),
        Lang::Markup => markup(&mut lx, depth),
        Lang::Css => css(&mut lx),
        Lang::Yaml => yaml(&mut lx),
        Lang::Toml => toml(&mut lx),
        Lang::Markdown => markdown(&mut lx),
        Lang::Plain => {}
    }
    lx.out
}

/// The coloured runs of `text` (byte ranges, sorted, not overlapping).
/// Uncoloured text lies between them.
pub(super) fn highlight(text: &str, lang: Lang) -> Vec<Span> {
    if text.len() > MAX_BYTES || lang == Lang::Plain {
        return Vec::new();
    }
    let mut spans = highlight_inner(text.as_bytes(), lang, 0);
    // Defensive: keep runs sorted, inside the text and on char boundaries.
    spans.retain(|s| {
        s.start < s.end
            && (s.end as usize) <= text.len()
            && text.is_char_boundary(s.start as usize)
            && text.is_char_boundary(s.end as usize)
    });
    let mut last = 0;
    spans.retain(|s| {
        let ok = s.start >= last;
        if ok {
            last = s.end;
        }
        ok
    });
    spans
}

/// A fast, non-cryptographic hash for cache keys.
pub(super) fn quick_hash(bytes: &[u8]) -> u64 {
    let mut h: u64 = 0x9E37_79B9_7F4A_7C15 ^ bytes.len() as u64;
    let mut chunks = bytes.chunks_exact(8);
    for c in &mut chunks {
        let v = u64::from_le_bytes([c[0], c[1], c[2], c[3], c[4], c[5], c[6], c[7]]);
        h = (h ^ v).wrapping_mul(0xFF51_AFD7_ED55_8CCD).rotate_left(29);
    }
    for &b in chunks.remainder() {
        h = (h ^ u64::from(b)).wrapping_mul(0xC4CE_B9FE_1A85_EC53);
    }
    h ^ (h >> 31)
}

thread_local! {
    static CACHE: RefCell<HashMap<(u64, usize, Lang), Arc<Vec<Span>>>> = RefCell::new(HashMap::new());
}
/// `highlight`, remembered by text and language.
pub(super) fn cached(text: &str, lang: Lang) -> Arc<Vec<Span>> {
    if lang == Lang::Plain || text.len() > MAX_BYTES {
        return Arc::default();
    }
    let key = (quick_hash(text.as_bytes()), text.len(), lang);
    if let Some(hit) = CACHE.with(|c| c.borrow().get(&key).cloned()) {
        return hit;
    }
    let spans = Arc::new(highlight(text, lang));
    CACHE.with(|c| {
        let mut c = c.borrow_mut();
        if c.len() >= CACHE_ENTRIES {
            c.clear();
        }
        c.insert(key, spans.clone());
    });
    spans
}

// ---------------------------------------------------------------- colours

/// Theme tokens for code, each at least 4.5:1 on the paper, the desk, the
/// code ground and raised surfaces, in both appearances (see the tests).
pub(super) fn color(kind: Kind) -> Color32 {
    use super::theme::*;
    match kind {
        Kind::Keyword | Kind::Tag | Kind::Heading => syntax_keyword(),
        Kind::String => syntax_string(),
        Kind::Number | Kind::Literal => syntax_number(),
        Kind::Comment => syntax_comment(),
        Kind::Type | Kind::Variable => syntax_type(),
        Kind::Function => syntax_function(),
        Kind::Attr => syntax_attr(),
    }
}
fn css_class(kind: Kind) -> &'static str {
    match kind {
        Kind::Keyword | Kind::Tag | Kind::Heading => "hl-k",
        Kind::String => "hl-s",
        Kind::Number | Kind::Literal => "hl-n",
        Kind::Comment => "hl-c",
        Kind::Type | Kind::Variable => "hl-t",
        Kind::Function => "hl-f",
        Kind::Attr => "hl-a",
    }
}
/// Styles for exported pages (the light appearance's tokens).
pub(super) const CSS: &str = "
.hl-k { color: #a02878; } .hl-s { color: #1e6e32; } .hl-n { color: #a04800; }
.hl-c { color: #5c6676; font-style: italic; } .hl-t { color: #006e8c; }
.hl-f { color: #3250be; } .hl-a { color: #7846aa; }
";

// ---------------------------------------------------------------- output

/// A laid-out code block: `text` in `font`, coloured runs over `plain`.
pub(super) fn job(text: &str, lang: Lang, font: egui::FontId, plain: Color32) -> LayoutJob {
    let spans = cached(text, lang);
    let mut job = LayoutJob::default();
    let format = |color: Color32, kind: Option<Kind>| TextFormat {
        font_id: font.clone(),
        color,
        italics: kind == Some(Kind::Comment),
        ..Default::default()
    };
    let mut at = 0usize;
    for span in spans.iter() {
        let (start, end) = (span.start as usize, span.end as usize);
        if start > at {
            job.append(&text[at..start], 0.0, format(plain, None));
        }
        job.append(
            &text[start..end],
            0.0,
            format(color(span.kind), Some(span.kind)),
        );
        at = end;
    }
    if at < text.len() || text.is_empty() {
        job.append(&text[at..], 0.0, format(plain, None));
    }
    job
}

/// Append one line of a highlighted block (the Write view): `line` starts
/// at `offset` in the block whose runs are `spans`; `next` is the first run
/// that may still reach this line (kept between lines, so the whole block
/// is walked once).
pub(super) fn append_line(
    job: &mut LayoutJob,
    line: &str,
    offset: usize,
    spans: &[Span],
    next: &mut usize,
    format: &TextFormat,
) {
    let end = offset + line.len();
    let mut at = offset;
    while *next < spans.len() && (spans[*next].end as usize) <= offset {
        *next += 1;
    }
    let mut k = *next;
    while k < spans.len() && (spans[k].start as usize) < end {
        let s = (spans[k].start as usize).max(offset);
        let e = (spans[k].end as usize).min(end);
        if s > at {
            job.append(&line[at - offset..s - offset], 0.0, format.clone());
        }
        if e > s {
            let mut f = format.clone();
            f.color = color(spans[k].kind);
            f.italics = spans[k].kind == Kind::Comment;
            job.append(&line[s - offset..e - offset], 0.0, f);
        }
        at = e.max(at);
        if (spans[k].end as usize) > end {
            break;
        }
        k += 1;
    }
    *next = k;
    if at < end {
        job.append(&line[at - offset..], 0.0, format.clone());
    }
}

fn escape(text: &str, out: &mut String) {
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            c => out.push(c),
        }
    }
}

/// A code block for an exported page: escaped text in classed spans.
pub(super) fn html(text: &str, info: &str) -> String {
    let lang = language(info);
    let spans = cached(text, lang);
    let mut out = String::with_capacity(text.len() + spans.len() * 24 + 64);
    let word: String = info
        .split_whitespace()
        .next()
        .unwrap_or("")
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '+' | '#'))
        .take(40)
        .collect();
    if word.is_empty() {
        out.push_str("<pre><code>");
    } else {
        out.push_str("<pre><code class=\"language-");
        escape(&word, &mut out);
        out.push_str("\">");
    }
    let mut at = 0usize;
    for span in spans.iter() {
        let (start, end) = (span.start as usize, span.end as usize);
        escape(&text[at..start], &mut out);
        out.push_str("<span class=\"");
        out.push_str(css_class(span.kind));
        out.push_str("\">");
        escape(&text[start..end], &mut out);
        out.push_str("</span>");
        at = end;
    }
    escape(&text[at..], &mut out);
    out.push_str("</code></pre>\n");
    out
}
