//! Unit tests for the render slice: the highlighter, comments, inline
//! footnotes, Mermaid, the HTML subset, SVG, PDF pages, GIF and BMP, media
//! durations, task offsets and status counts, with hostile input for every
//! parser.
use super::super::mermaid::{self, Diagram, Shape};
use super::super::reader::{read_blocks, ReadBlock};
use super::super::syntax::{self as highlight, Kind, Lang};
use super::*;

/// A small deterministic generator for hostile input.
struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn text(&mut self, alphabet: &[&str], len: usize) -> String {
        let n = (self.next() as usize) % len;
        (0..n)
            .map(|_| alphabet[(self.next() as usize) % alphabet.len()])
            .collect()
    }
}
const HOSTILE: &[&str] = &[
    "\"",
    "'",
    "`",
    "/",
    "*",
    "#",
    "<",
    ">",
    "!",
    "-",
    "$",
    "@",
    "[",
    "]",
    "{",
    "}",
    "(",
    ")",
    "\\",
    "\n",
    " ",
    "é",
    "😀",
    "=",
    ":",
    ";",
    "|",
    "&",
    "%",
    "^",
    "x",
    "1",
    ".",
    "e",
    "+",
    "<!--",
    "-->",
    "/*",
    "*/",
    "\"\"\"",
    "r#\"",
    "${",
    "~~~",
    "```",
    "--",
    "%%",
    "^[",
    "<b>",
    "</b>",
    "<details>",
    "</details>",
    "<summary>",
    "subgraph",
    "end",
    "-->|",
    "((",
    "))",
    "- [ ] ",
    "> [!note]-",
    "<img src=x>",
];
const LANGS: [Lang; 17] = [
    Lang::Rust,
    Lang::Python,
    Lang::Js,
    Lang::Json,
    Lang::Shell,
    Lang::Markup,
    Lang::Css,
    Lang::Sql,
    Lang::Go,
    Lang::C,
    Lang::Cpp,
    Lang::Java,
    Lang::CSharp,
    Lang::Yaml,
    Lang::Toml,
    Lang::Markdown,
    Lang::Plain,
];

fn kinds(text: &str, lang: Lang) -> Vec<(String, Kind)> {
    highlight::highlight(text, lang)
        .iter()
        .map(|s| (text[s.start as usize..s.end as usize].to_owned(), s.kind))
        .collect()
}
fn has(text: &str, lang: Lang, piece: &str, kind: Kind) -> bool {
    let found = kinds(text, lang);
    let ok = found.iter().any(|(t, k)| t == piece && *k == kind);
    if !ok {
        eprintln!("{lang:?}: wanted {piece:?} as {kind:?} in {found:?}");
    }
    ok
}
fn valid(text: &str, spans: &[highlight::Span]) {
    let mut last = 0;
    for s in spans {
        let (a, b) = (s.start as usize, s.end as usize);
        assert!(a >= last && a < b && b <= text.len(), "{spans:?}");
        assert!(text.is_char_boundary(a) && text.is_char_boundary(b));
        last = b;
    }
}

// ---------------------------------------------------------------- highlighting

#[test]
fn fence_names_choose_a_language_family() {
    assert_eq!(highlight::language("rust"), Lang::Rust);
    assert_eq!(highlight::language("rs,ignore"), Lang::Rust);
    assert_eq!(highlight::language("{.python}"), Lang::Python);
    assert_eq!(highlight::language("TSX"), Lang::Js);
    assert_eq!(highlight::language("jsonc"), Lang::Json);
    assert_eq!(highlight::language("zsh"), Lang::Shell);
    assert_eq!(highlight::language("svg"), Lang::Markup);
    assert_eq!(highlight::language("scss"), Lang::Css);
    assert_eq!(highlight::language("postgres"), Lang::Sql);
    assert_eq!(highlight::language("golang"), Lang::Go);
    assert_eq!(highlight::language("h"), Lang::C);
    assert_eq!(highlight::language("c++"), Lang::Cpp);
    assert_eq!(highlight::language("java"), Lang::Java);
    assert_eq!(highlight::language("c#"), Lang::CSharp);
    assert_eq!(highlight::language("yml"), Lang::Yaml);
    assert_eq!(highlight::language("ini"), Lang::Toml);
    assert_eq!(highlight::language("md"), Lang::Markdown);
    assert_eq!(highlight::language("brainfuck"), Lang::Plain);
    assert_eq!(highlight::language(""), Lang::Plain);
    assert!(highlight::highlight("fn main() {}", Lang::Plain).is_empty());
}

#[test]
fn each_language_family_colours_its_own_words() {
    let rust = "#[derive(Debug)]\nfn main() {\n    let s: &'a str = \"hi\"; // note\n    let c = 'x';\n    println!(\"{}\", 42u8);\n    /* outer /* inner */ still */ Some(r#\"raw\"#)\n}";
    assert!(has(rust, Lang::Rust, "fn", Kind::Keyword));
    assert!(has(rust, Lang::Rust, "main", Kind::Function));
    assert!(has(rust, Lang::Rust, "\"hi\"", Kind::String));
    assert!(has(rust, Lang::Rust, "// note", Kind::Comment));
    assert!(has(rust, Lang::Rust, "'a", Kind::Variable));
    assert!(has(rust, Lang::Rust, "'x'", Kind::String));
    assert!(has(rust, Lang::Rust, "println!", Kind::Function));
    assert!(has(rust, Lang::Rust, "42u8", Kind::Number));
    assert!(has(rust, Lang::Rust, "#[derive(Debug)]", Kind::Attr));
    assert!(has(
        rust,
        Lang::Rust,
        "/* outer /* inner */ still */",
        Kind::Comment
    ));
    assert!(has(rust, Lang::Rust, "r#\"raw\"#", Kind::String));
    assert!(has(rust, Lang::Rust, "str", Kind::Type));

    let py = "@cache\ndef f(x):\n    \"\"\"Doc\n    string\"\"\"\n    return True  # yes\nf'{x}'";
    assert!(has(py, Lang::Python, "def", Kind::Keyword));
    assert!(has(py, Lang::Python, "@cache", Kind::Attr));
    assert!(has(
        py,
        Lang::Python,
        "\"\"\"Doc\n    string\"\"\"",
        Kind::String
    ));
    assert!(has(py, Lang::Python, "True", Kind::Literal));
    assert!(has(py, Lang::Python, "# yes", Kind::Comment));
    assert!(has(py, Lang::Python, "f'{x}'", Kind::String));

    let js = "interface P { a: number }\nconst t = `line\n${x}`; // c\nlet n = null;";
    assert!(has(js, Lang::Js, "interface", Kind::Keyword));
    assert!(has(js, Lang::Js, "number", Kind::Type));
    assert!(has(js, Lang::Js, "`line\n${x}`", Kind::String));
    assert!(has(js, Lang::Js, "null", Kind::Literal));

    let json = "{\"key\": \"value\", \"n\": -1.5e3, \"ok\": true}";
    assert!(has(json, Lang::Json, "\"key\"", Kind::Attr));
    assert!(has(json, Lang::Json, "\"value\"", Kind::String));
    assert!(has(json, Lang::Json, "-1.5e3", Kind::Number));
    assert!(has(json, Lang::Json, "true", Kind::Literal));

    let sh = "#!/bin/sh\nif [ -f \"$HOME/x\" ]; then echo ${NAME} --verbose; fi # done";
    assert!(has(sh, Lang::Shell, "#!/bin/sh", Kind::Comment));
    assert!(has(sh, Lang::Shell, "if", Kind::Keyword));
    assert!(has(sh, Lang::Shell, "\"$HOME/x\"", Kind::String));
    assert!(has(sh, Lang::Shell, "${NAME}", Kind::Variable));
    assert!(has(sh, Lang::Shell, "--verbose", Kind::Attr));
    assert!(has(sh, Lang::Shell, "# done", Kind::Comment));

    let html =
        "<!doctype html><div class=\"a\" hidden>&amp;</div><!-- c --><script>let x = 1;</script>";
    assert!(has(html, Lang::Markup, "div", Kind::Tag));
    assert!(has(html, Lang::Markup, "class", Kind::Attr));
    assert!(has(html, Lang::Markup, "\"a\"", Kind::String));
    assert!(has(html, Lang::Markup, "&amp;", Kind::Literal));
    assert!(has(html, Lang::Markup, "<!-- c -->", Kind::Comment));
    assert!(has(html, Lang::Markup, "let", Kind::Keyword));

    let css = "@media screen { .card:hover { color: #fff; margin: 4px; } }";
    assert!(has(css, Lang::Css, "@media", Kind::Keyword));
    assert!(has(css, Lang::Css, "color", Kind::Attr));
    assert!(has(css, Lang::Css, "#fff", Kind::Number));
    assert!(has(css, Lang::Css, "4px", Kind::Number));

    let sql = "SELECT name, COUNT(*) FROM t WHERE x = 'it''s' -- why\n";
    assert!(has(sql, Lang::Sql, "SELECT", Kind::Keyword));
    assert!(has(sql, Lang::Sql, "COUNT", Kind::Function));
    assert!(has(sql, Lang::Sql, "-- why", Kind::Comment));
    assert!(kinds(sql, Lang::Sql)
        .iter()
        .any(|(t, k)| *k == Kind::String && t.starts_with("'it")));

    let go = "package main\nfunc f() error { s := `raw\nstring`; return nil }";
    assert!(has(go, Lang::Go, "func", Kind::Keyword));
    assert!(has(go, Lang::Go, "error", Kind::Type));
    assert!(has(go, Lang::Go, "`raw\nstring`", Kind::String));
    assert!(has(go, Lang::Go, "nil", Kind::Literal));

    let c = "#include <stdio.h>\nint main(void) { return 0; }";
    assert!(has(c, Lang::C, "#include", Kind::Keyword));
    assert!(has(c, Lang::C, "int", Kind::Type));
    let cpp = "class A { std::string s = nullptr; };";
    assert!(has(cpp, Lang::Cpp, "class", Kind::Keyword));
    assert!(has(cpp, Lang::Cpp, "nullptr", Kind::Literal));
    let java = "@Override public String f() { return null; }";
    assert!(has(java, Lang::Java, "@Override", Kind::Attr));
    assert!(has(java, Lang::Java, "public", Kind::Keyword));
    assert!(has(java, Lang::Java, "String", Kind::Type));
    let cs = "var p = @\"C:\\path\"; string s = $\"{x}\";";
    assert!(has(cs, Lang::CSharp, "@\"C:\\path\"", Kind::String));
    assert!(has(cs, Lang::CSharp, "$\"{x}\"", Kind::String));

    let yaml = "---\ntitle: \"Plan\" # c\ndone: true\nitems:\n  - one\n  - 2\nref: &a x\n";
    assert!(has(yaml, Lang::Yaml, "title", Kind::Attr));
    assert!(has(yaml, Lang::Yaml, "\"Plan\"", Kind::String));
    assert!(has(yaml, Lang::Yaml, "# c", Kind::Comment));
    assert!(has(yaml, Lang::Yaml, "true", Kind::Literal));
    assert!(has(yaml, Lang::Yaml, "2", Kind::Number));
    assert!(has(yaml, Lang::Yaml, "&a", Kind::Variable));

    let toml = "[package]\nname = \"note\" # c\nversion = 1\nok = true\n";
    assert!(has(toml, Lang::Toml, "[package]", Kind::Tag));
    assert!(has(toml, Lang::Toml, "name", Kind::Attr));
    assert!(has(toml, Lang::Toml, "\"note\"", Kind::String));
    assert!(has(toml, Lang::Toml, "1", Kind::Number));
    assert!(has(toml, Lang::Toml, "true", Kind::Literal));

    let md = "# Title\n- item with `code` and [link](x.md)\n";
    assert!(has(md, Lang::Markdown, "# Title", Kind::Heading));
    assert!(has(md, Lang::Markdown, "-", Kind::Keyword));
    assert!(has(md, Lang::Markdown, "`code`", Kind::String));
    assert!(has(md, Lang::Markdown, "[link]", Kind::Function));
}

#[test]
fn unterminated_strings_and_comments_run_to_their_natural_end() {
    // A plain quote stops at the line's end; long forms run to the end.
    let k = kinds("x = 'open\ny = 2", Lang::Python);
    assert!(k.contains(&("'open".into(), Kind::String)), "{k:?}");
    assert!(k.contains(&("2".into(), Kind::Number)));
    for (text, lang) in [
        ("let s = \"never closed\nfn x() {}", Lang::Rust),
        ("/* never closed\nfn x() {}", Lang::Rust),
        ("\"\"\"never closed\nx = 1", Lang::Python),
        ("`never closed\nconst x", Lang::Js),
        ("<!-- never closed <div>", Lang::Markup),
        ("/* open { color: red }", Lang::Css),
        ("'never closed\nSELECT 1", Lang::Sql),
    ] {
        let spans = highlight::highlight(text, lang);
        valid(text, &spans);
        let last = spans.last().expect("a run");
        assert_eq!(last.end as usize, text.len(), "{text:?} {lang:?}");
        assert!(matches!(last.kind, Kind::Comment | Kind::String));
    }
}

#[test]
fn huge_and_hostile_code_stays_bounded_and_valid() {
    // Over the bound: plain.
    let big = "let x = 1;\n".repeat(30_000);
    assert!(big.len() > highlight::MAX_BYTES);
    assert!(highlight::highlight(&big, Lang::Rust).is_empty());
    // Just under: every run valid, and at most the run bound.
    let near = "a\"b'c`/*x*/#y\n".repeat(200_000 / 15);
    for lang in LANGS {
        let spans = highlight::highlight(&near, lang);
        valid(&near, &spans);
        assert!(spans.len() <= 32 * 1024);
    }
    let mut rng = Rng(0x5eed);
    for round in 0..400 {
        let text = rng.text(HOSTILE, 400);
        let lang = LANGS[round % LANGS.len()];
        valid(&text, &highlight::highlight(&text, lang));
    }
    // The cache answers the same runs.
    let text = "fn cached() {}";
    assert_eq!(
        *highlight::cached(text, Lang::Rust),
        highlight::highlight(text, Lang::Rust)
    );
}

#[test]
fn code_colours_are_readable_on_every_ground_in_both_appearances() {
    fn luminance(c: Color32) -> f32 {
        let ch = |v: u8| {
            let v = f32::from(v) / 255.0;
            if v <= 0.03928 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * ch(c.r()) + 0.7152 * ch(c.g()) + 0.0722 * ch(c.b())
    }
    let contrast = |a: Color32, b: Color32| {
        let (x, y) = (luminance(a), luminance(b));
        (x.max(y) + 0.05) / (x.min(y) + 0.05)
    };
    for dark in [false, true] {
        theme::set_dark(dark);
        for kind in [
            Kind::Keyword,
            Kind::Type,
            Kind::String,
            Kind::Number,
            Kind::Comment,
            Kind::Function,
            Kind::Literal,
            Kind::Tag,
            Kind::Attr,
            Kind::Variable,
            Kind::Heading,
        ] {
            for ground in [
                theme::paper(),
                theme::nav(),
                theme::code_bg(),
                theme::surface(),
            ] {
                let c = contrast(highlight::color(kind), ground);
                assert!(c >= 4.5, "{kind:?} on {ground:?} dark={dark}: {c}");
            }
        }
    }
    theme::set_dark(false);
}

#[test]
fn exported_code_is_escaped_inside_classed_spans() {
    let html = highlight::html("let s = \"<b>\"; // &", "rust");
    assert!(html.starts_with("<pre><code class=\"language-rust\">"));
    assert!(html.contains("<span class=\"hl-k\">let</span>"));
    assert!(html.contains("<span class=\"hl-s\">&quot;&lt;b&gt;&quot;</span>"));
    assert!(html.contains("<span class=\"hl-c\">// &amp;</span>"));
    assert!(!html.contains("<b>"));
    let odd = highlight::html("x", "\"><script>");
    assert!(!odd.contains("<script>"));
}

#[test]
fn write_view_lines_take_their_block_colours() {
    let mut job = egui::text::LayoutJob::default();
    let block = "let a = 1;\nlet b = \"x\";\n";
    let spans = highlight::highlight(block, Lang::Rust);
    let format = egui::text::TextFormat::default();
    let mut next = 0;
    let mut offset = 0;
    for line in block.split_inclusive('\n') {
        let line = line.trim_end_matches('\n');
        highlight::append_line(&mut job, line, offset, &spans, &mut next, &format);
        offset += line.len() + 1;
    }
    assert_eq!(job.text, "let a = 1;let b = \"x\";");
    let colours: std::collections::HashSet<_> =
        job.sections.iter().map(|s| s.format.color).collect();
    assert!(colours.len() >= 3, "{colours:?}");
    // Through the Write view's own layout too.
    theme::set_dark(false);
    let styled = super::super::markdown_style::layout("```rust\nfn x() {}\n```\n", 16.0, 600.0);
    assert!(styled
        .sections
        .iter()
        .any(|s| s.format.color == highlight::color(Kind::Keyword)));
}

// ---------------------------------------------------------------- comments

#[test]
fn comments_are_found_outside_code_and_stripped_with_their_offsets() {
    let text = "Keep %%hide this%% and `%%code%%` here.\n\n```\n%% fenced %%\n```\n%%\nblock\n%%\nEnd %%open";
    let ranges = text::comment_ranges(text);
    let pieces: Vec<&str> = ranges.iter().map(|r| &text[r.clone()]).collect();
    assert_eq!(pieces, ["%%hide this%%", "%%\nblock\n%%", "%%open"]);
    let s = text::strip_comments(text).unwrap();
    assert!(s.text.contains("Keep  and `%%code%%` here."));
    assert!(s.text.contains("%% fenced %%"));
    assert!(!s.text.contains("block") && !s.text.contains("open"));
    // Positions map back through removed comments.
    let at = s.text.find("here").unwrap();
    assert_eq!(&text[s.original(at)..s.original(at) + 4], "here");
    let end = s.text.find("End").unwrap();
    assert_eq!(&text[s.original(end)..s.original(end) + 3], "End");
    assert!(text::strip_comments("No comments, 100% sure.").is_none());
    // The reader hides them; inline code keeps them.
    let blocks = read_blocks("Shown %%hidden%% words.\n\n`%%kept%%`\n");
    let all = format!("{blocks:?}");
    assert!(!all.contains("hidden") && all.contains("%%kept%%"));
}

#[test]
fn comments_dim_in_the_write_view() {
    theme::set_dark(false);
    let text = "Words %%quiet%% after";
    let job = super::super::markdown_style::layout(text, 16.0, 600.0);
    let dim = super::super::theme::mark_ink();
    let quiet = job
        .sections
        .iter()
        .find(|s| &text[s.byte_range.clone()] == "%%quiet%%")
        .expect("its own run");
    assert_eq!(quiet.format.color, dim);
    assert!(job
        .sections
        .iter()
        .any(|s| &text[s.byte_range.clone()] == " after" && s.format.color != dim));
}

#[test]
fn hostile_comment_input_never_panics() {
    let mut rng = Rng(77);
    for _ in 0..400 {
        let text = rng.text(HOSTILE, 300);
        for r in text::comment_ranges(&text) {
            assert!(r.start < r.end && r.end <= text.len());
            assert!(text.is_char_boundary(r.start) && text.is_char_boundary(r.end));
        }
        if let Some(s) = text::strip_comments(&text) {
            for at in [0, s.text.len() / 2, s.text.len()] {
                assert!(s.original(at) <= text.len());
            }
        }
        let _ = read_blocks(&text);
    }
}

// ---------------------------------------------------------------- inline footnotes

fn footnote_labels(blocks: &[ReadBlock]) -> Vec<String> {
    super::super::reader::footnotes(blocks)
        .into_iter()
        .map(|(l, t, _)| format!("{l}:{t}"))
        .collect()
}

#[test]
fn inline_footnotes_are_numbered_after_regular_ones() {
    let blocks = read_blocks(
        "Claim^[an *inline* note] and another^[with [brackets] inside].\n\nRegular[^a].\n\n[^a]: The regular one.\n",
    );
    let all = format!("{blocks:?}");
    assert!(
        all.contains("text: \"[2]\"") && all.contains("text: \"[3]\""),
        "{all}"
    );
    assert!(!all.contains("^["));
    assert_eq!(
        footnote_labels(&blocks),
        [
            "a:The regular one.",
            "2:an inline note",
            "3:with [brackets] inside"
        ]
    );
    // The note keeps its styles.
    let ReadBlock::Footnote { blocks: inner, .. } = blocks.iter().rev().nth(1).unwrap() else {
        panic!();
    };
    assert!(format!("{inner:?}").contains("italic: true"));
    // Unclosed, empty and code ones stay as written.
    let source = "Open^[never closed. Empty^[]. Code `^[no]`.\n";
    assert!(footnote_labels(&read_blocks(source)).is_empty());
    assert_eq!(
        super::super::reader::preview_text(source, 200),
        "Open^[never closed. Empty^[]. Code ^[no]."
    );
}

#[test]
fn hostile_inline_footnotes_are_bounded() {
    let many = "x^[n] ".repeat(3000);
    let blocks = read_blocks(&many);
    assert!(footnote_labels(&blocks).len() <= 1024);
    let nested = format!("^[{}{}", "[".repeat(5000), "]".repeat(5000));
    let _ = read_blocks(&nested);
    let unclosed = "^[".repeat(10_000);
    let _ = read_blocks(&unclosed);
}

#[test]
fn exported_pages_hide_comments_and_number_inline_footnotes() {
    let html = super::super::export::note_html(
        "N",
        "Text %%secret%% here^[the note] and `^[code]`.\n\n```\n^[fenced]\n```\n",
    );
    assert!(!html.contains("secret"));
    assert!(html.contains("the note"));
    assert!(html.contains("footnote"));
    assert!(html.contains("^[code]") && html.contains("^[fenced]"));
}

// ---------------------------------------------------------------- tasks and counts

#[test]
fn task_boxes_know_where_they_are_in_the_note() {
    let text = "---\ntags: [a]\n---\n# T\n\n%%- [ ] hidden task%%\n- [ ] one\n- [x] two\n  - [ ] nested\n\n> - [X] quoted\n";
    fn offsets(blocks: &[ReadBlock], out: &mut Vec<usize>) {
        let all = format!("{blocks:?}");
        for part in all.split("task: Some(").skip(1) {
            out.push(part.split(')').next().unwrap().parse().unwrap());
        }
    }
    let mut found = Vec::new();
    offsets(&read_blocks(text), &mut found);
    // Debug output prints a nested item before its parent's own box.
    found.sort_unstable();
    let expect: Vec<usize> = ["- [ ] one", "- [x] two", "- [ ] nested", "- [X] quoted"]
        .iter()
        .map(|t| text.find(t).unwrap() + 2)
        .collect();
    assert_eq!(found, expect);
    for &at in &found {
        assert!(matches!(&text[at..at + 3], "[ ]" | "[x]" | "[X]"));
    }
    // Switching writes the box and nothing else; a stale state is refused.
    let next = text::toggle_task(text, found[0], false).unwrap();
    assert!(next.contains("- [x] one"));
    assert_eq!(next.len(), text.len());
    let back = text::toggle_task(&next, found[0], true).unwrap();
    assert_eq!(back, text);
    assert!(text::toggle_task(text, found[0], true).is_none());
    assert!(text::toggle_task(text, 0, false).is_none());
    assert!(text::toggle_task(text, text.len() + 10, false).is_none());
}

#[test]
fn status_counts_cover_the_note_and_the_selection() {
    let text = "---\na: 1\nb: [x, y]\n---\nHéllo wörld 👋\nsecond line";
    let line = status_line(text, None, 3);
    assert_eq!(line.counts.words, text.split_whitespace().count());
    assert_eq!(line.counts.chars, text.chars().count());
    assert_eq!((line.backlinks, line.properties), (3, 2));
    // A selection by character offsets (either direction).
    let start = text.chars().position(|c| c == 'H').unwrap();
    let line = status_line(text, Some((start + 11, start)), 0);
    assert_eq!(
        line.selection,
        Some(text::Counts {
            words: 2,
            chars: 11
        })
    );
    assert_eq!(
        text::selection_counts("abc", 5, 9),
        text::Counts { words: 0, chars: 0 }
    );
    assert_eq!(plural(1, "word", "words"), "1 word");
    assert_eq!(plural(12345, "word", "words"), "12,345 words");
}

// ---------------------------------------------------------------- Mermaid

const FLOW: &str = "%% a comment\ngraph TD\n  A[Start] --> B{Is it ok?}\n  B -->|yes| C((Done))\n  B -- no --> A\n  C -.-> D([Stadium]) & E{{Hex}}\n  subgraph S [Group one]\n    D\n    E\n  end\n  click A callback\n";

#[test]
fn flowcharts_parse_nodes_shapes_edges_and_groups() {
    let Diagram::Flow(flow) = mermaid::parse(FLOW) else {
        panic!("{:?}", mermaid::parse(FLOW));
    };
    let labels: Vec<_> = flow.nodes.iter().map(|n| n.label.as_str()).collect();
    assert_eq!(labels, ["Start", "Is it ok?", "Done", "Stadium", "Hex"]);
    let shapes: Vec<_> = flow.nodes.iter().map(|n| n.shape).collect();
    assert_eq!(
        shapes,
        [
            Shape::Rect,
            Shape::Diamond,
            Shape::Circle,
            Shape::Stadium,
            Shape::Hexagon
        ]
    );
    assert_eq!(flow.edges.len(), 5);
    assert_eq!(flow.edges[1].label, "yes");
    assert_eq!(flow.edges[2].label, "no");
    assert!(flow.edges[3].dashed && flow.edges[3].arrow);
    assert_eq!(flow.groups.len(), 1);
    assert_eq!(flow.groups[0].title, "Group one");
    assert_eq!(flow.nodes[3].group, Some(0));
    assert_eq!(flow.nodes[0].group, None);
    // Left to right, a chain on one line, thick edges.
    let Diagram::Flow(lr) = mermaid::parse("flowchart LR; a-->b-->c; c==>a") else {
        panic!();
    };
    assert_eq!(lr.dir, mermaid::Dir::Right);
    assert_eq!((lr.nodes.len(), lr.edges.len()), (3, 3));
    assert!(lr.edges[2].thick);
}

#[test]
fn flowchart_layout_puts_layers_in_order_without_overlap() {
    let Diagram::Flow(flow) = mermaid::parse(FLOW) else {
        panic!();
    };
    let placed = mermaid::layout_flow(&flow, &mermaid::estimate);
    let nodes: Vec<egui::Rect> = placed
        .boxes
        .iter()
        .filter(|b| matches!(b.kind, mermaid::BoxKind::Node(_)))
        .map(|b| b.rect)
        .collect();
    assert_eq!(nodes.len(), 5);
    // Down: Start above the question above Done.
    assert!(nodes[0].center().y < nodes[1].center().y);
    assert!(nodes[1].center().y < nodes[2].center().y);
    for (i, a) in nodes.iter().enumerate() {
        for b in &nodes[i + 1..] {
            assert!(!a.intersects(*b), "{a:?} overlaps {b:?}");
        }
        assert!(placed.size.x >= a.right() && placed.size.y >= a.bottom());
    }
    // The group surrounds its nodes.
    let group = placed
        .boxes
        .iter()
        .find(|b| b.kind == mermaid::BoxKind::Group)
        .unwrap()
        .rect;
    assert!(group.contains_rect(nodes[3]) && group.contains_rect(nodes[4]));
    for line in &placed.lines {
        assert!(line
            .points
            .iter()
            .all(|p| p.x.is_finite() && p.y.is_finite()));
    }
    // Left to right goes along x.
    let Diagram::Flow(lr) = mermaid::parse("graph LR\nA-->B-->C") else {
        panic!();
    };
    let placed = mermaid::layout_flow(&lr, &mermaid::estimate);
    let xs: Vec<f32> = placed.boxes.iter().map(|b| b.rect.center().x).collect();
    assert!(xs[0] < xs[1] && xs[1] < xs[2], "{xs:?}");
}

#[test]
fn sequence_diagrams_parse_and_lay_out_in_rows() {
    let source = "sequenceDiagram\n  participant A as Alice\n  actor B as Bob\n  A->>B: Hello Bob\n  B-->>A: Hi\n  A->>A: Think\n  Note over A,B: Both agree\n  loop Every day\n  A-xB: Bye\n  end\n";
    let Diagram::Sequence(seq) = mermaid::parse(source) else {
        panic!();
    };
    let names: Vec<_> = seq.participants.iter().map(|p| p.1.as_str()).collect();
    assert_eq!(names, ["Alice", "Bob"]);
    assert_eq!(seq.items.len(), 5);
    assert!(matches!(
        &seq.items[1],
        mermaid::Item::Message { dashed: true, .. }
    ));
    assert!(matches!(
        &seq.items[3],
        mermaid::Item::Note { from: 0, to: 1, .. }
    ));
    let placed = mermaid::layout_sequence(&seq, &mermaid::estimate);
    let heads: Vec<egui::Rect> = placed
        .boxes
        .iter()
        .filter(|b| b.kind == mermaid::BoxKind::Participant)
        .map(|b| b.rect)
        .collect();
    // Mermaid slice: Alice has boxes at top and bottom; Bob, an actor, is
    // drawn as a person (a head, body, arms and legs) to her right.
    assert_eq!(heads.len(), 2);
    let bob = placed.texts.iter().find(|t| t.text == "Bob").unwrap();
    assert!(heads[0].center().x < bob.center.x);
    assert!(placed
        .shapes
        .iter()
        .any(|s| matches!(s.kind, mermaid::ShapeKind::Ellipse { .. })));
    assert!(placed.texts.iter().any(|t| t.text == "Hello Bob"));
}

#[test]
fn other_diagram_types_are_named_and_svg_exports_escape_labels() {
    // Mermaid slice: pie charts are drawn now; this type is not.
    assert_eq!(
        mermaid::parse("futureDiagram-beta\ncolumns 3\na b c"), // mm-structure: block is drawn now
        Diagram::Unsupported("futureDiagram-beta".into())
    );
    assert_eq!(mermaid::parse("  \n%% only\n"), Diagram::Empty);
    assert!(mermaid::svg("gantt\ntitle x").is_none());
    let svg = mermaid::svg("graph TD\nA[\"<script>x</script>\"] --> B[a & b]").unwrap();
    assert!(
        svg.starts_with("<svg") && svg.contains("&lt;script&gt;") && svg.contains("a &amp; b"),
        "{svg}"
    );
    assert!(!svg.contains("<script>"));
    let html = super::super::export::note_html("D", "```mermaid\ngraph LR\nA-->B\n```\n");
    assert!(html.contains("<svg class=\"diagram\""));
    let html = super::super::export::note_html("D", "```mermaid\nnotYetADiagram\n```\n"); // mm-flows
    assert!(html.contains("Diagram type not supported yet"));
}

#[test]
fn hostile_diagrams_stay_bounded() {
    let mut rng = Rng(9);
    for _ in 0..300 {
        let body = rng.text(HOSTILE, 500);
        for head in ["graph TD\n", "sequenceDiagram\n", "flowchart LR\n"] {
            let source = format!("{head}{body}");
            let (_, placed) = mermaid::prepare(&source, &mermaid::estimate);
            if let Some(p) = placed {
                assert!(p.size.x.is_finite() && p.size.y.is_finite());
            }
        }
    }
    // Many nodes and edges, deep subgraphs, long labels, cycles.
    let mut big = String::from("graph TD\n");
    for i in 0..2000 {
        big.push_str(&format!(
            "n{i}[{}] --> n{}\n",
            "x".repeat(300),
            (i * 7) % 2000
        ));
    }
    for _ in 0..500 {
        big.push_str("subgraph deep\n");
    }
    big.push_str("a-->a\n");
    let Diagram::Flow(flow) = mermaid::parse(&big) else {
        panic!();
    };
    assert!(flow.nodes.len() <= 500 && flow.edges.len() <= 1000 && flow.groups.len() <= 64);
    assert!(flow.nodes.iter().all(|n| n.label.chars().count() <= 200));
    let started = std::time::Instant::now();
    let placed = mermaid::layout_flow(&flow, &mermaid::estimate);
    assert!(placed.size.x.is_finite());
    assert!(started.elapsed() < std::time::Duration::from_secs(10));
    let mut seq = String::from("sequenceDiagram\n");
    for i in 0..3000 {
        seq.push_str(&format!("p{}->>p{}: m\n", i % 90, (i + 1) % 90));
    }
    let Diagram::Sequence(s) = mermaid::parse(&seq) else {
        panic!();
    };
    assert!(s.participants.len() <= 60 && s.items.len() <= 500);
    // Huge input is cut, never read whole.
    let huge = format!("graph TD\n{}", "A-->B\n".repeat(100_000));
    let _ = mermaid::parse(&huge);
}

// ---------------------------------------------------------------- HTML subset

#[test]
fn tags_and_entities_parse_safely() {
    let tag = super::super::reader::parse_tag("<A HREF='https://x.org' title=\"a&amp;b\" hidden/>")
        .unwrap();
    assert_eq!(tag.name, "a");
    assert_eq!(tag.attr("href"), Some("https://x.org"));
    assert_eq!(tag.attr("title"), Some("a&b"));
    assert_eq!(tag.attr("hidden"), Some(""));
    assert!(super::super::reader::parse_tag("</b>").unwrap().closing);
    assert!(super::super::reader::parse_tag("<1abc>").is_none());
    assert!(super::super::reader::parse_tag("not a tag").is_none());
    assert_eq!(
        super::super::reader::decode_entities("&lt;&#65;&#x42;&amp;&bogus;&"),
        "<AB&&bogus;&"
    );
    assert_eq!(super::super::reader::safe_href("javascript:alert(1)"), None);
    assert_eq!(
        super::super::reader::safe_href(" HTTPS://x.org "),
        Some("HTTPS://x.org")
    );
}

#[test]
fn inline_html_in_the_subset_styles_text_and_scripts_stay_text() {
    let blocks = read_blocks(
        "A <b>bold</b>, <u>under</u>, <mark>marked</mark>, H<sub>2</sub>O, x<sup>3</sup>, <kbd>K</kbd>, line<br>break, <span>plain</span> <script>alert(1)</script> <a href=\"javascript:x()\">bad</a> <a href=\"https://example.org\">good</a> <!-- gone -->.\n",
    );
    let all = format!("{blocks:?}");
    let span = |text: &str, flag: &str| {
        all.split("Inline {")
            .any(|s| s.contains(&format!("text: \"{text}\",")) && s.contains(flag))
    };
    assert!(span("bold", "bold: true"), "{all}");
    assert!(span("under", "underline: true"));
    assert!(span("marked", "highlight: true"));
    assert!(span("2", "sub: true"));
    assert!(span("3", "sup: true"));
    assert!(span("K", "kbd: true"));
    assert!(all.contains("text: \"\\n\""));
    // Scripts are text; unsafe links are not links; comments are hidden.
    assert!(all.contains("<script>") && all.contains("</script>"));
    assert!(!all.contains("destination: \"javascript"));
    assert!(all.contains("destination: \"https://example.org\""));
    assert!(!all.contains("gone"));
    assert!(!all.contains("<b>") && !all.contains("<span>"));
}

#[test]
fn html_blocks_become_paragraphs_details_and_pictures() {
    let blocks = read_blocks(
        "<div onclick=\"x()\">Para <i>one</i></div>\n<p>Para two &amp; more</p>\n\n<details open>\n<summary>More <b>info</b></summary>\n\nMarkdown **inside**\n\n- item\n\n</details>\n\n<details><summary>Inline</summary>Body</details>\n\n<img src=\"pic.png\" alt=\"A pic\" width=\"40\">\n\n<img src=\"https://evil.example/x.png\" alt=\"remote\">\n\n<iframe src=\"https://evil.example\"></iframe>\n",
    );
    let all = format!("{blocks:?}");
    assert!(
        all.contains("Para ") && all.contains("text: \"one\"") && all.contains("Para two & more"),
        "{all}"
    );
    assert!(!all.contains("onclick"));
    let details: Vec<_> = blocks
        .iter()
        .filter_map(|b| match b {
            ReadBlock::Details {
                summary,
                open,
                blocks,
            } => Some((format!("{summary:?}"), *open, blocks.len())),
            _ => None,
        })
        .collect();
    assert_eq!(details.len(), 2, "{all}");
    assert!(details[0].0.contains("More ") && details[0].0.contains("info") && details[0].1);
    assert_eq!(details[0].2, 2, "the paragraph and the list are inside");
    assert!(!details[1].1 && details[1].2 == 1);
    // A local picture is a picture; a remote one only a link; iframes are text.
    assert!(all.contains("target: \"pic.png\"") && all.contains("width: Some(40)"));
    assert!(all.contains("destination: \"https://evil.example/x.png\""));
    assert!(all.contains("<iframe"));
}

#[test]
fn exported_html_keeps_only_the_safe_subset() {
    let html = super::super::export::note_html(
        "x",
        "<b onclick=\"x()\">B</b> <a href=\"javascript:x()\">j</a> <a href=\"https://o.org\">o</a>\n\n<details open><summary>S</summary>Body</details>\n\n<script>alert(1)</script>\n\n<style>body{}</style>\n",
    );
    assert!(html.contains("<b>B</b>"), "{html}");
    assert!(html.contains("<a>j</a>") && html.contains("<a href=\"https://o.org\">o</a>"));
    assert!(html.contains("<details open><summary>S</summary>Body</details>"));
    assert!(!html.contains("<script>") && html.contains("&lt;script&gt;"));
    assert!(!html.contains("onclick") && !html.contains("javascript"));
    assert!(!html.contains("<style>body"));
}

#[test]
fn hostile_html_is_bounded() {
    let deep = "<b>".repeat(20_000) + "x" + &"</b>".repeat(20_000);
    let _ = read_blocks(&deep);
    let details = "<details>\n\n".repeat(500) + "x";
    let _ = read_blocks(&details);
    let closes = "</details>\n\n".repeat(500);
    let _ = read_blocks(&closes);
    let long_tag = format!("<a href=\"{}\">x</a>", "y".repeat(100_000));
    let _ = read_blocks(&long_tag);
    let mut rng = Rng(31);
    for _ in 0..300 {
        let text = rng.text(HOSTILE, 300);
        let _ = read_blocks(&text);
        let _ = export_html(&text);
        let _ = super::super::reader::parse_tag(&text);
    }
}

// ---------------------------------------------------------------- SVG

fn area(tris: &[[egui::Pos2; 3]]) -> f32 {
    tris.iter()
        .map(|[a, b, c]| ((b.x - a.x) * (c.y - a.y) - (c.x - a.x) * (b.y - a.y)).abs() / 2.0)
        .sum()
}

#[test]
fn svg_shapes_fill_and_stroke_in_their_viewbox() {
    let source = r##"<?xml version="1.0"?>
<!DOCTYPE svg>
<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 50" width="200">
  <defs><linearGradient id="g"><stop offset="0" stop-color="#00ff00"/></linearGradient></defs>
  <script>alert(1)</script>
  <image href="https://evil.example/x.png" width="10" height="10"/>
  <rect x="0" y="0" width="10" height="10" fill="#f00"/>
  <circle cx="30" cy="10" r="5" style="fill: blue; stroke: black; stroke-width: 2"/>
  <g transform="translate(50 0) scale(2)" fill="url(#g)" opacity="0.5">
    <path d="M0 0 L10 0 L10 10 Z"/>
  </g>
  <polyline points="0,40 10,45 20,40" fill="none" stroke="currentColor"/>
  <path fill-rule="evenodd" d="M60 20 h20 v20 h-20 z M65 25 h10 v10 h-10 z"/>
  <ellipse cx="90" cy="45" rx="5" ry="2" fill="none"/>
</svg>"##;
    let d = svg::parse(source, Color32::from_rgb(1, 2, 3)).unwrap();
    assert_eq!(
        d.view,
        egui::Rect::from_min_size(egui::Pos2::ZERO, Vec2::new(100.0, 50.0))
    );
    assert_eq!(d.size, Vec2::new(200.0, 100.0));
    assert!(d.skipped >= 2, "script and image are skipped");
    // Red square: area 100.
    let (red, colour) = &d.fills[0];
    assert_eq!(*colour, Color32::from_rgb(255, 0, 0));
    assert!((area(red) - 100.0).abs() < 0.5);
    // The circle is filled and stroked.
    assert!(d
        .fills
        .iter()
        .any(|(_, c)| *c == Color32::from_rgb(0, 0, 255)));
    assert!(d
        .strokes
        .iter()
        .any(|(_, closed, w, c)| *closed && *w == 2.0 && *c == Color32::BLACK));
    // The group's triangle: moved, doubled, gradient colour at half opacity.
    let (tri, c) = d
        .fills
        .iter()
        .find(|(_, c)| c.g() > 0 && c.r() == 0 && c.b() == 0)
        .unwrap();
    assert!((area(tri) - 200.0).abs() < 0.5);
    assert!(tri.iter().flatten().all(|p| p.x >= 49.9));
    assert!(c.a() > 100 && c.a() < 150, "{c:?}");
    // The polyline strokes in currentColor; the even-odd frame has a hole.
    assert!(d
        .strokes
        .iter()
        .any(|(_, closed, _, c)| !*closed && *c == Color32::from_rgb(1, 2, 3)));
    let frame = d
        .fills
        .iter()
        .find(|(t, _)| {
            t.iter()
                .flatten()
                .all(|p| p.x >= 59.9 && p.x <= 80.1 && p.y >= 19.9)
        })
        .unwrap();
    assert!((area(&frame.0) - 300.0).abs() < 0.5, "{}", area(&frame.0));
    // Non-zero fills both squares of the same direction.
    let p = egui::pos2;
    let nonzero = svg::fill(
        &[
            vec![p(0.0, 0.0), p(20.0, 0.0), p(20.0, 20.0), p(0.0, 20.0)],
            vec![p(5.0, 5.0), p(15.0, 5.0), p(15.0, 15.0), p(5.0, 15.0)],
        ],
        false,
    );
    assert!((area(&nonzero) - 400.0).abs() < 0.5);
    // A bow tie crossing itself fills exactly its two triangles.
    let bow = svg::fill(
        &[vec![p(0.0, 0.0), p(10.0, 10.0), p(10.0, 0.0), p(0.0, 10.0)]],
        false,
    );
    assert!((area(&bow) - 50.0).abs() < 0.5, "{}", area(&bow));
}

#[test]
fn svg_paths_read_arcs_curves_and_transforms() {
    let source = r#"<svg viewBox="0 0 10 10"><path d="M1,1C2,0 3,0 4,1S6,2 7,1Q8,0 9,1T9,3A2 2 0 0 1 5,5a1,1 0 1 0 -2,0L1,9z" fill="black"/><rect x="1" y="1" width="4" height="4" rx="1" transform="rotate(45 3 3)" fill="red"/></svg>"#;
    let d = svg::parse(source, Color32::BLACK).unwrap();
    assert_eq!(d.fills.len(), 2);
    assert!(d.fills.iter().all(|(t, _)| !t.is_empty()));
    assert!(svg::parse("<html></html>", Color32::BLACK).is_err());
}

#[test]
fn hostile_svg_is_bounded() {
    let mut rng = Rng(1234);
    let alphabet = &[
        "<svg>",
        "</svg>",
        "<g>",
        "</g>",
        "<path d=\"",
        "\"/>",
        "M",
        "L",
        "C",
        "A",
        "Z",
        "1",
        "-",
        ".",
        "e9",
        "NaN",
        " ",
        ",",
        "<rect width=\"",
        "<circle r=\"",
        "transform=\"rotate(",
        ")",
        "<",
        ">",
        "\"",
        "1e38",
        "999999999",
    ];
    for _ in 0..300 {
        let text = rng.text(alphabet, 400);
        let _ = svg::parse(&text, Color32::BLACK);
    }
    let deep = format!(
        "<svg>{}<rect width=\"1\" height=\"1\"/>{}</svg>",
        "<g>".repeat(5000),
        "</g>".repeat(5000)
    );
    assert!(svg::parse(&deep, Color32::BLACK).is_ok());
    let many = format!(
        "<svg>{}</svg>",
        "<rect width=\"1\" height=\"1\"/>".repeat(50_000)
    );
    let d = svg::parse(&many, Color32::BLACK).unwrap();
    assert!(d.fills.len() <= 20_000);
    let long_path = format!(
        "<svg><path d=\"M0 0{}\"/></svg>",
        " L1 1 L2 0".repeat(200_000)
    );
    let d = svg::parse(&long_path, Color32::BLACK).unwrap();
    assert!(d.triangles() <= 400_000);
    let star: String = (0..2000)
        .map(|i| {
            let a = i as f32 * 2.399;
            format!(" L{} {}", 50.0 + 40.0 * a.cos(), 50.0 + 40.0 * a.sin())
        })
        .collect();
    let started = std::time::Instant::now();
    let _ = svg::parse(
        &format!("<svg><path d=\"M50 50{star}Z\"/></svg>"),
        Color32::BLACK,
    );
    assert!(started.elapsed() < std::time::Duration::from_secs(30));
}

// ---------------------------------------------------------------- PDF

const OBJECT_STREAM: [u8; 87] = [
    120, 218, 51, 84, 48, 80, 200, 79, 202, 82, 176, 177, 81, 208, 15, 169, 44, 72, 85, 208, 119,
    78, 44, 73, 204, 201, 79, 87, 208, 15, 72, 76, 79, 45, 86, 48, 2, 42, 8, 82, 176, 179, 83, 72,
    205, 75, 1, 41, 52, 194, 208, 0, 81, 167, 239, 157, 153, 82, 172, 16, 109, 12, 86, 110, 2, 34,
    99, 129, 102, 229, 151, 230, 149, 40, 152, 35, 105, 55, 28, 230, 246, 1, 0, 14, 35, 94, 78,
];

#[test]
fn pdf_pages_are_counted_from_the_page_tree() {
    let open = b"%PDF-1.4\n1 0 obj << /Type /Catalog /Pages 2 0 R >> endobj\n2 0 obj << /Type /Pages /Kids [3 0 R 4 0 R 5 0 R] /Count 3 >> endobj\n3 0 obj << /Type /Page /Parent 2 0 R >> endobj\n%%EOF\n";
    assert_eq!(text::pdf_pages(open), Some(3));
    // Leaves only (no count written): counted.
    let leaves = b"%PDF-1.7\n<</Type/Page>> <</Type /Page>> <</Type/Pages/Kids[]>>";
    assert_eq!(text::pdf_pages(leaves), Some(2));
    // A compressed object stream holds the tree.
    let mut packed = b"%PDF-1.5\n9 0 obj << /Type /ObjStm /N 2 /First 10 /Filter /FlateDecode /Length 87 >>\nstream\n".to_vec();
    packed.extend_from_slice(&OBJECT_STREAM);
    packed.extend_from_slice(b"\nendstream\nendobj\n%%EOF\n");
    assert_eq!(text::pdf_pages(&packed), Some(7));
    assert!(text::inflate(&OBJECT_STREAM).starts_with(b"1 0 obj << /Type /Catalog"));
    assert_eq!(text::pdf_pages(b"not a pdf"), None);
    assert_eq!(media::pdf_page("doc.pdf#page=3"), Some(3));
    assert_eq!(media::pdf_page("doc.pdf#zoom=2&page=12"), Some(12));
    assert_eq!(media::pdf_page("doc.pdf#page=x"), None);
}

#[test]
fn hostile_pdfs_and_streams_never_panic() {
    let mut rng = Rng(555);
    let parts: [&[u8]; 8] = [
        b"/Type",
        b" /Pages",
        b"/Count ",
        b"99999999999",
        b"/ObjStm",
        b"/FlateDecode",
        b"stream\n",
        b"endstream",
    ];
    for _ in 0..300 {
        let mut b = b"%PDF-1.5\n".to_vec();
        let n = (rng.next() % 2000) as usize;
        for _ in 0..n / 8 {
            b.extend_from_slice(parts[(rng.next() % 8) as usize]);
            b.push((rng.next() % 256) as u8);
        }
        let _ = text::pdf_pages(&b);
        let _ = text::inflate(&b);
        let mut stream = OBJECT_STREAM.to_vec();
        let i = (rng.next() as usize) % stream.len();
        stream[i] = rng.next() as u8;
        let _ = text::inflate(&stream);
    }
    for cut in 0..OBJECT_STREAM.len() {
        let _ = text::inflate(&OBJECT_STREAM[..cut]);
    }
}

// ---------------------------------------------------------------- GIF, BMP, media

/// A GIF without compression: literal codes, clearing before the table
/// grows, so the code width stays at three bits.
pub(super) fn gif(
    w: u16,
    h: u16,
    palette: &[[u8; 3]; 4],
    pixels: &[u8],
    transparent: Option<u8>,
) -> Vec<u8> {
    let mut b = b"GIF89a".to_vec();
    b.extend_from_slice(&w.to_le_bytes());
    b.extend_from_slice(&h.to_le_bytes());
    b.extend_from_slice(&[0x81, 0, 0]);
    for c in palette {
        b.extend_from_slice(c);
    }
    if let Some(t) = transparent {
        b.extend_from_slice(&[0x21, 0xF9, 4, 1, 0, 0, t, 0]);
    }
    b.push(0x2C);
    b.extend_from_slice(&[0, 0, 0, 0]);
    b.extend_from_slice(&w.to_le_bytes());
    b.extend_from_slice(&h.to_le_bytes());
    b.push(0);
    b.push(2);
    let mut codes = Vec::new();
    for pair in pixels.chunks(2) {
        codes.push(4u16);
        codes.extend(pair.iter().map(|&p| u16::from(p)));
    }
    codes.push(5);
    let (mut bits, mut count, mut data) = (0u32, 0u32, Vec::new());
    for c in codes {
        bits |= u32::from(c) << count;
        count += 3;
        while count >= 8 {
            data.push(bits as u8);
            bits >>= 8;
            count -= 8;
        }
    }
    if count > 0 {
        data.push(bits as u8);
    }
    for chunk in data.chunks(255) {
        b.push(chunk.len() as u8);
        b.extend_from_slice(chunk);
    }
    b.extend_from_slice(&[0, 0x3B]);
    b
}
const PALETTE: [[u8; 3]; 4] = [[255, 0, 0], [0, 255, 0], [0, 0, 255], [255, 255, 255]];
/// An 8×8 GIF from a standard LZW encoder (codes grow past three bits).
const REAL_GIF: [u8; 58] = [
    71, 73, 70, 56, 57, 97, 8, 0, 8, 0, 129, 0, 0, 0, 0, 0, 255, 255, 255, 255, 0, 0, 0, 0, 255,
    44, 0, 0, 0, 0, 8, 0, 8, 0, 0, 2, 19, 4, 18, 34, 51, 134, 202, 222, 106, 39, 77, 3, 169, 100,
    46, 240, 154, 117, 74, 1, 0, 59,
];

#[test]
fn gif_first_frames_decode_with_transparency() {
    let bytes = gif(3, 2, &PALETTE, &[0, 1, 2, 3, 2, 1], Some(3));
    assert_eq!(media::gif_size(&bytes), Some([3, 2]));
    let (w, h, rgba) = media::gif_first_frame(&bytes).unwrap();
    assert_eq!((w, h), (3, 2));
    let px = |i: usize| rgba[i * 4..i * 4 + 4].to_vec();
    assert_eq!(px(0), [255, 0, 0, 255]);
    assert_eq!(px(1), [0, 255, 0, 255]);
    assert_eq!(px(2), [0, 0, 255, 255]);
    assert_eq!(px(3), [0, 0, 0, 0], "transparent");
    // Through the picture decoder (sizes kept).
    let decoded = super::super::images::decode(&bytes).unwrap();
    assert_eq!((decoded.size, decoded.original), ([3, 2], [3, 2]));
    // Growing code widths, from a standard encoder.
    let (w, h, rgba) = media::gif_first_frame(&REAL_GIF).unwrap();
    assert_eq!((w, h), (8, 8));
    let colours = [[0, 0, 0], [255, 255, 255], [255, 0, 0], [0, 0, 255]];
    for y in 0..8usize {
        for x in 0..8usize {
            let index = ((x / 2) + (y / 2)) % 4;
            let o = (y * 8 + x) * 4;
            assert_eq!(rgba[o..o + 3], colours[index], "({x}, {y})");
        }
    }
}

pub(super) fn bmp24(w: u32, h: u32, pixel: impl Fn(u32, u32) -> [u8; 3]) -> Vec<u8> {
    let stride = (w * 3).div_ceil(4) * 4;
    let size = 54 + stride * h;
    let mut b = b"BM".to_vec();
    b.extend_from_slice(&size.to_le_bytes());
    b.extend_from_slice(&[0, 0, 0, 0]);
    b.extend_from_slice(&54u32.to_le_bytes());
    b.extend_from_slice(&40u32.to_le_bytes());
    b.extend_from_slice(&(w as i32).to_le_bytes());
    b.extend_from_slice(&(h as i32).to_le_bytes());
    b.extend_from_slice(&1u16.to_le_bytes());
    b.extend_from_slice(&24u16.to_le_bytes());
    b.extend_from_slice(&[0; 24]);
    for y in 0..h {
        let mut row = Vec::new();
        for x in 0..w {
            // Bottom-up: the file's first row is the picture's last.
            let [r, g, bl] = pixel(x, h - 1 - y);
            row.extend_from_slice(&[bl, g, r]);
        }
        row.resize(stride as usize, 0);
        b.extend_from_slice(&row);
    }
    b
}

#[test]
fn bmp_pictures_decode_bottom_up_with_palettes() {
    let bytes = bmp24(3, 2, |x, y| [x as u8 * 100, y as u8 * 100, 7]);
    assert_eq!(media::bmp_size(&bytes), Some([3, 2]));
    let (w, h, rgba) = media::bmp(&bytes).unwrap();
    assert_eq!((w, h), (3, 2));
    assert_eq!(rgba[..4], [0, 0, 7, 255]);
    assert_eq!(rgba[(3 + 2) * 4..(3 + 2) * 4 + 4], [200, 100, 7, 255]);
    // 8-bit with a palette, top-down.
    let mut b = b"BM".to_vec();
    b.extend_from_slice(&0u32.to_le_bytes());
    b.extend_from_slice(&0u32.to_le_bytes());
    b.extend_from_slice(&(54u32 + 8).to_le_bytes());
    b.extend_from_slice(&40u32.to_le_bytes());
    b.extend_from_slice(&2i32.to_le_bytes());
    b.extend_from_slice(&(-1i32).to_le_bytes());
    b.extend_from_slice(&1u16.to_le_bytes());
    b.extend_from_slice(&8u16.to_le_bytes());
    b.extend_from_slice(&0u32.to_le_bytes());
    b.extend_from_slice(&[0; 12]);
    b.extend_from_slice(&2u32.to_le_bytes());
    b.extend_from_slice(&[0; 4]);
    b.extend_from_slice(&[10, 20, 30, 0, 40, 50, 60, 0]);
    b.extend_from_slice(&[1, 0, 0, 0]);
    let (_, _, rgba) = media::bmp(&b).unwrap();
    assert_eq!(rgba[..8], [60, 50, 40, 255, 30, 20, 10, 255]);
    // Compressed BMPs say so.
    let mut rle = bytes.clone();
    rle[30] = 1;
    assert!(media::bmp(&rle).unwrap_err().contains("compressed"));
}

#[test]
fn hostile_gifs_and_bmps_fail_cleanly() {
    let good = gif(4, 4, &PALETTE, &[1; 16], None);
    for cut in 0..good.len() {
        let _ = media::gif_first_frame(&good[..cut]);
    }
    for cut in 0..REAL_GIF.len() {
        let _ = media::gif_first_frame(&REAL_GIF[..cut]);
    }
    let good = bmp24(5, 5, |_, _| [1, 2, 3]);
    for cut in 0..good.len() {
        let _ = media::bmp(&good[..cut]);
    }
    let mut huge = gif(1, 1, &PALETTE, &[0], None);
    huge[6..10].copy_from_slice(&[0xFF, 0xFF, 0xFF, 0xFF]);
    assert!(media::gif_first_frame(&huge).is_err());
    let mut rng = Rng(42);
    for _ in 0..500 {
        let mut b = if rng.next() % 2 == 0 {
            gif(3, 3, &PALETTE, &[0, 1, 2, 3, 0, 1, 2, 3, 0], Some(1))
        } else {
            bmp24(3, 3, |x, y| [x as u8, y as u8, 9])
        };
        for _ in 0..4 {
            let i = (rng.next() as usize) % b.len();
            b[i] = rng.next() as u8;
        }
        let _ = media::decode_still(&b);
    }
}

#[test]
fn media_lengths_come_from_headers() {
    let dir = tempfile::tempdir_in(
        std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(".test-work"),
    )
    .unwrap();
    let wav = dir.path().join("a.wav");
    std::fs::write(&wav, text::fixtures::wav(2)).unwrap();
    assert!((text::media_duration(&wav).unwrap() - 2.0).abs() < 0.01);
    assert_eq!(text::clock(65.4), "1:05");
    assert_eq!(text::clock(3723.0), "1:02:03");
    // An MP4 with a movie header: 90000 at 30000 per second.
    let mut mp4 = Vec::new();
    mp4.extend_from_slice(&20u32.to_be_bytes());
    mp4.extend_from_slice(b"ftypisom\0\0\0\0isom");
    let mut mvhd = vec![0u8; 12];
    mvhd.extend_from_slice(&30_000u32.to_be_bytes());
    mvhd.extend_from_slice(&90_000u32.to_be_bytes());
    mvhd.extend_from_slice(&[0; 80]);
    let mut moov = Vec::new();
    moov.extend_from_slice(&((8 + 8 + mvhd.len()) as u32).to_be_bytes());
    moov.extend_from_slice(b"moov");
    moov.extend_from_slice(&((8 + mvhd.len()) as u32).to_be_bytes());
    moov.extend_from_slice(b"mvhd");
    moov.extend_from_slice(&mvhd);
    mp4.extend_from_slice(&moov);
    let movie = dir.path().join("v.mp4");
    std::fs::write(&movie, mp4).unwrap();
    assert!((text::media_duration(&movie).unwrap() - 3.0).abs() < 0.01);
    // Unknown or broken files have no length, and never panic.
    let junk = dir.path().join("x.mp3");
    std::fs::write(&junk, b"ID3\x04\0\0\x7f\x7f\x7f\x7f").unwrap();
    let _ = text::media_duration(&junk);
    assert_eq!(media::media_kind("song.MP3"), Some(media::Media::Audio));
    assert_eq!(media::media_kind("clip.mov"), Some(media::Media::Video));
    assert_eq!(media::media_kind("doc.pdf#page=2"), Some(media::Media::Pdf));
    assert_eq!(media::media_kind("notes.txt"), None);
}

// ---------------------------------------------------------------- small helpers

#[test]
fn titles_canvases_and_settings_words() {
    assert_eq!(title_name("  New name "), Ok("New name".into()));
    assert!(title_name("a/b").is_err());
    assert!(title_name("").is_err());
    assert!(title_name(".hidden").is_err());
    assert!(is_canvas("Board.canvas"));
    assert!(is_canvas("Folder/Board.CANVAS#x"));
    assert!(!is_canvas("Board"));
    assert_eq!(properties_mode("hidden"), PropertiesMode::Hidden);
    assert_eq!(properties_mode("source"), PropertiesMode::Source);
    assert_eq!(properties_mode("newer-word"), PropertiesMode::Visible);
    let s = crate::settings::Settings::default();
    assert!(s.editor.inline_title);
    assert_eq!(s.editor.properties_in_document, "visible");
    let old: crate::settings::Settings =
        serde_json::from_str(r#"{"version":1,"editor":{"spellcheck":false}}"#).unwrap();
    assert!(old.editor.inline_title);
}

#[test]
fn hostile_media_headers_never_panic() {
    let dir = tempfile::tempdir_in(
        std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(".test-work"),
    )
    .unwrap();
    let heads: [&[u8]; 7] = [
        b"RIFF\0\0\0\0WAVEfmt ",
        b"fLaC\0\0\0\x22",
        b"ID3\x04\0\0\0\0\0\x10\xff\xfb\x90\x64",
        b"\0\0\0\x18ftypisom",
        b"OggS\0\x02",
        &[0x1A, 0x45, 0xDF, 0xA3, 0x44, 0x89, 0x88],
        b"\xff\xfb\x90\x64Xing",
    ];
    let mut rng = Rng(808);
    for round in 0..200 {
        let mut bytes = heads[round % heads.len()].to_vec();
        for _ in 0..(rng.next() % 400) {
            bytes.push(rng.next() as u8);
        }
        let path = dir.path().join(format!("m{round}.bin"));
        std::fs::write(&path, &bytes).unwrap();
        if let Some(seconds) = text::media_duration(&path) {
            assert!(seconds.is_finite() && seconds >= 0.0);
        }
    }
}
