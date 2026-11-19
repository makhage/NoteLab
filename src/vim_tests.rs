//! Unit tests for the Vim engine: motions, objects, operators, repeat,
//! registers, macros, marks, numbers, Visual and Replace modes, Ex
//! commands, mappings, undo grouping, and generated key streams.
use super::*;

/// A text box around the engine: Insert-mode keys the engine passes are
/// typed here, and undo/redo keep a simple history of the steps.
struct T {
    vim: Vim,
    text: String,
    sel: Sel,
    cursor: usize,
    actions: Vec<Action>,
    undo: Vec<(String, Sel)>,
    redo: Vec<(String, Sel)>,
    steps: usize,
    host: Fake,
}

#[derive(Default)]
struct Fake {
    clipboard: Option<String>,
    rows: Rows,
}
impl Host for Fake {
    fn clipboard(&mut self) -> Option<String> {
        self.clipboard.clone()
    }
    fn rows(&mut self) -> Rows {
        self.rows.clone()
    }
}

fn chars(s: &str) -> usize {
    s.chars().count()
}

impl T {
    /// `|` marks the caret.
    fn new(marked: &str) -> Self {
        let at = marked.find('|').map_or(0, |b| chars(&marked[..b]));
        let text = marked.replacen('|', "", 1);
        let mut vim = Vim::new();
        vim.set_note("note");
        Self {
            vim,
            text,
            sel: (at, at),
            cursor: at,
            actions: Vec::new(),
            undo: Vec::new(),
            redo: Vec::new(),
            steps: 0,
            host: Fake::default(),
        }
    }
    fn key(&mut self, k: Key) {
        let out = self.vim.key(&self.text, self.sel, k, &mut self.host);
        self.apply(out, Some(k));
    }
    fn apply(&mut self, out: Outcome, k: Option<Key>) {
        assert!(out.cursor <= chars(out.text.as_deref().unwrap_or(&self.text)));
        if (out.undo == Undo::Step || out.undo == Undo::Open)
            && (out.text.is_some() || out.undo == Undo::Open)
        {
            if self.undo.last().map(|u| &u.0) != Some(&self.text) {
                self.undo.push((self.text.clone(), self.sel));
            }
            self.redo.clear();
            if out.text.is_some() {
                self.steps += 1;
            }
        }
        if let Some(t) = out.text {
            self.text = t;
        }
        if let Some(s) = out.sel {
            self.sel = s;
        }
        let n = chars(&self.text);
        assert!(
            self.sel.0 <= n && self.sel.1 <= n,
            "selection out of bounds"
        );
        self.cursor = out.cursor;
        for a in out.actions {
            match a {
                Action::Undo(k) => {
                    for _ in 0..k {
                        if let Some((t, s)) = self.undo.pop() {
                            self.redo
                                .push((std::mem::replace(&mut self.text, t), self.sel));
                            self.sel = s;
                            self.cursor = s.1;
                        }
                    }
                }
                Action::Redo(k) => {
                    for _ in 0..k {
                        if let Some((t, s)) = self.redo.pop() {
                            self.undo
                                .push((std::mem::replace(&mut self.text, t), self.sel));
                            self.sel = s;
                            self.cursor = s.1;
                        }
                    }
                }
                other => self.actions.push(other),
            }
        }
        if out.pass {
            self.type_in(k.unwrap());
        }
    }
    /// What the text box does with a passed key.
    fn type_in(&mut self, k: Key) {
        let mut c: Vec<char> = self.text.chars().collect();
        let (a, b) = (self.sel.0.min(self.sel.1), self.sel.0.max(self.sel.1));
        let at = match k {
            Key::Char(ch) => {
                c.splice(a..b, [ch]);
                a + 1
            }
            Key::Enter => {
                c.splice(a..b, ['\n']);
                a + 1
            }
            Key::Tab => {
                c.splice(a..b, ['\t']);
                a + 1
            }
            Key::Backspace if a == b && a > 0 => {
                c.remove(a - 1);
                a - 1
            }
            Key::Left => a.saturating_sub(1),
            Key::Right => (b + 1).min(c.len()),
            _ => a,
        };
        self.text = c.into_iter().collect();
        self.sel = (at, at);
        self.cursor = at;
    }
    fn keys(&mut self, keys: &str) -> &mut Self {
        for k in parse_keys(keys) {
            self.key(k);
        }
        self
    }
    /// The text with `|` at the caret.
    fn shown(&self) -> String {
        let mut c: Vec<char> = self.text.chars().collect();
        c.insert(self.cursor.min(c.len()), '|');
        c.into_iter().collect()
    }
    fn selected(&self) -> String {
        let (a, b) = (self.sel.0.min(self.sel.1), self.sel.0.max(self.sel.1));
        self.text.chars().skip(a).take(b - a).collect()
    }
}

/// Run `keys` from `marked` and return the text with the caret.
fn run(marked: &str, keys: &str) -> String {
    let mut t = T::new(marked);
    t.keys(keys);
    t.shown()
}

// ---------------------------------------------------------------- motions

#[test]
fn characters_and_lines_move_with_counts() {
    assert_eq!(run("|abcdef", "l"), "a|bcdef");
    assert_eq!(run("|abcdef", "3l"), "abc|def");
    assert_eq!(run("|abcdef", "99l"), "abcde|f");
    assert_eq!(run("abc|def", "2h"), "a|bcdef");
    assert_eq!(run("abc|def", "9h"), "|abcdef");
    assert_eq!(run("a|bc\ndef\nghi", "j"), "abc\nd|ef\nghi");
    assert_eq!(run("a|bc\ndef\nghi", "2j"), "abc\ndef\ng|hi");
    assert_eq!(run("abc\ndef\ng|hi", "5k"), "a|bc\ndef\nghi");
    // The column is kept across a short line.
    assert_eq!(run("abc|def\nx\nabcdefg", "jj"), "abcdef\nx\nabc|defg");
    assert_eq!(run("  ab|c d", "0"), "|  abc d");
    assert_eq!(run("  ab|c d", "^"), "  |abc d");
    assert_eq!(run("  ab|c d", "$"), "  abc |d");
    assert_eq!(run("a|b\ncd\nef", "2$"), "ab\nc|d\nef");
    assert_eq!(run("|ab  \ncd", "g_"), "a|b  \ncd");
    // `$` sticks to line ends going down.
    assert_eq!(run("ab|c\nx\nlonger", "$jj"), "abc\nx\nlonge|r");
    assert_eq!(run("one\n  two\nthree", "+"), "one\n  |two\nthree");
    assert_eq!(run("one\n  two\nth|ree", "-"), "one\n  |two\nthree");
    assert_eq!(run("|abcdefgh", "4|"), "abc|defgh");
}

#[test]
fn counts_apply_to_every_motion() {
    assert_eq!(run("a b c d|e", "2b"), "a b |c de");
    assert_eq!(run("a.b c.d e|f", "2B"), "a.b |c.d ef");
    assert_eq!(run("aa bb cc d|d", "2ge"), "aa b|b cc dd");
    assert_eq!(run("|aa bb cc", "3w"), "aa bb c|c");
    assert_eq!(run("|aa bb cc dd", "3e"), "aa bb c|c dd");
    assert_eq!(run("|ab\ncd\nef\ngh", "2+"), "ab\ncd\n|ef\ngh");
    assert_eq!(run("ab\ncd\nef\ng|h", "3-"), "|ab\ncd\nef\ngh");
    assert_eq!(run("|ab\ncd\nef", "3_"), "ab\ncd\n|ef");
    assert_eq!(run("|ab\ncd\nef", "2<CR>"), "ab\ncd\n|ef");
    assert_eq!(run("|a b a b a b a", "fa2;"), "a b a b a b |a");
    assert_eq!(run("a b a b |a", "2Fa"), "|a b a b a");
    assert_eq!(run("|x\ny\nz", "2gj"), "x\ny\n|z");
    let mut t = T::new("|q x q x q x q");
    t.keys("/q<CR>").keys("2n");
    assert_eq!(t.cursor, 12);
    t.keys("3N");
    assert_eq!(t.cursor, 0);
    t.keys("2*");
    assert_eq!(t.cursor, 8);
    assert_eq!(
        run("one two. three four. five six.", "2)d)"),
        "one two. three four.| "
    );
}

#[test]
fn wide_characters_and_marks_count_as_one() {
    // CJK takes two columns: `j` keeps the display column.
    assert_eq!(run("ab|cd\n漢字xy", "j"), "abcd\n漢|字xy");
    assert_eq!(run("漢字|xy\nabcdefg", "j"), "漢字xy\nabcd|efg");
    // A combining accent stays with its letter.
    assert_eq!(run("|e\u{301}x", "l"), "e\u{301}|x");
    assert_eq!(run("|e\u{301}x", "x"), "|x");
    assert_eq!(run("a|😀b", "x"), "a|b");
}

#[test]
fn words_move_by_word_and_big_word() {
    assert_eq!(run("|foo bar.baz qux", "w"), "foo |bar.baz qux");
    assert_eq!(run("|foo bar.baz qux", "2w"), "foo bar|.baz qux");
    assert_eq!(run("|foo bar.baz qux", "2W"), "foo bar.baz |qux");
    assert_eq!(run("foo bar.baz |qux", "b"), "foo bar.|baz qux");
    assert_eq!(run("foo bar.baz |qux", "B"), "foo |bar.baz qux");
    assert_eq!(run("|foo bar.baz", "e"), "fo|o bar.baz");
    assert_eq!(run("|foo bar.baz", "2e"), "foo ba|r.baz");
    assert_eq!(run("|foo bar.baz", "2E"), "foo bar.ba|z");
    assert_eq!(run("foo bar.b|az", "ge"), "foo bar|.baz");
    assert_eq!(run("foo bar.b|az", "gE"), "fo|o bar.baz");
    // Empty lines are words; words cross lines.
    assert_eq!(run("|one\n\ntwo", "w"), "one\n|\ntwo");
    assert_eq!(run("|one\n\ntwo", "2w"), "one\n\n|two");
    assert_eq!(run("one\n\n|two", "b"), "one\n|\ntwo");
    // Unicode letters are word characters.
    assert_eq!(run("|héllo wörld", "w"), "héllo |wörld");
    assert_eq!(run("|日本語 テスト", "w"), "日本語 |テスト");
}

#[test]
fn document_and_screen_motions() {
    let doc = "  first\nsecond\n  third\nfourth\nfifth";
    assert_eq!(
        run(&format!("{doc}|"), "gg"),
        "  |first\nsecond\n  third\nfourth\nfifth"
    );
    assert_eq!(
        run(&format!("|{doc}"), "G"),
        "  first\nsecond\n  third\nfourth\n|fifth"
    );
    assert_eq!(
        run(&format!("|{doc}"), "3G"),
        "  first\nsecond\n  |third\nfourth\nfifth"
    );
    assert_eq!(
        run(&format!("|{doc}"), "3gg"),
        "  first\nsecond\n  |third\nfourth\nfifth"
    );
    assert_eq!(
        run(&format!("|{doc}"), "40%"),
        "  first\n|second\n  third\nfourth\nfifth"
    );
    // Screen rows from the host: rows 1..=3 are on screen.
    let mut t = T::new(&format!("|{doc}"));
    t.host.rows = Rows {
        starts: vec![0, 8, 15, 23, 30],
        top: 1,
        height: 3,
    };
    t.keys("H");
    assert_eq!(t.shown(), "  first\n|second\n  third\nfourth\nfifth");
    t.keys("L");
    assert_eq!(t.shown(), "  first\nsecond\n  third\n|fourth\nfifth");
    t.keys("M");
    assert_eq!(t.shown(), "  first\nsecond\n  |third\nfourth\nfifth");
    t.keys("2H");
    assert_eq!(t.shown(), "  first\nsecond\n  |third\nfourth\nfifth");
}

#[test]
fn display_rows_move_gj_and_gk() {
    // One long line wrapped in three rows of 10 characters, then "next".
    let mut t = T::new("|abcdefghij0123456789ABCDEFGHIJ\nnext");
    t.host.rows = Rows {
        starts: vec![0, 10, 20, 31],
        top: 0,
        height: 4,
    };
    t.keys("2l").keys("gj");
    assert_eq!(t.cursor, 12);
    t.keys("gj");
    assert_eq!(t.cursor, 22);
    t.keys("gj");
    assert_eq!(t.cursor, 33);
    t.keys("gk").keys("gk");
    assert_eq!(t.cursor, 12);
    // `j` moves by the logical line instead (to the short line's end).
    t.keys("j");
    assert_eq!(t.cursor, 34);
    t.keys("k").keys("gj").keys("g$");
    assert_eq!(t.cursor, 29);
    t.keys("g0");
    assert_eq!(t.cursor, 20);
}

#[test]
fn finds_on_the_line_repeat_both_ways() {
    assert_eq!(run("|a,b,c,d", "f,"), "a|,b,c,d");
    assert_eq!(run("|a,b,c,d", "2f,"), "a,b|,c,d");
    assert_eq!(run("|xa,b,c,d", "t,"), "x|a,b,c,d");
    assert_eq!(run("|a,b,c,d", "f,;;"), "a,b,c|,d");
    assert_eq!(run("|a,b,c,d", "f,;;,"), "a,b|,c,d");
    assert_eq!(run("a,b,c,|d", "F,"), "a,b,c|,d");
    assert_eq!(run("a,b,c,|d", "T,;"), "a,b,|c,d");
    // `t` repeated skips the character it stopped before.
    assert_eq!(run("|a,b,c", "t,;"), "a,|b,c");
    // Not found: no move.
    assert_eq!(run("|abc", "fz"), "|abc");
    assert_eq!(run("|ab\nz", "fz"), "|ab\nz");
}

#[test]
fn brackets_paragraphs_and_sentences() {
    assert_eq!(run("|f(a[b]c)", "%"), "f(a[b]c|)");
    assert_eq!(run("f(a[b]c|)", "%"), "f|(a[b]c)");
    assert_eq!(run("f(a|[b]c)", "%"), "f(a[b|]c)");
    let para = "one\ntwo\n\nthree\nfour\n\nfive";
    assert_eq!(
        run(&format!("|{para}"), "}"),
        "one\ntwo\n|\nthree\nfour\n\nfive"
    );
    assert_eq!(
        run(&format!("|{para}"), "2}"),
        "one\ntwo\n\nthree\nfour\n|\nfive"
    );
    assert_eq!(
        run(&format!("|{para}"), "3}"),
        "one\ntwo\n\nthree\nfour\n\nfiv|e"
    );
    assert_eq!(
        run(&format!("{para}|"), "{"),
        "one\ntwo\n\nthree\nfour\n|\nfive"
    );
    assert_eq!(
        run(&format!("{para}|"), "2{"),
        "one\ntwo\n|\nthree\nfour\n\nfive"
    );
    let s = "One two. Three four! Five? Six.";
    assert_eq!(
        run(&format!("|{s}"), ")"),
        "One two. |Three four! Five? Six."
    );
    assert_eq!(
        run(&format!("|{s}"), "3)"),
        "One two. Three four! Five? |Six."
    );
    assert_eq!(run("One two. Three fo|ur!", "("), "One two. |Three four!");
    assert_eq!(run("One two. Three fo|ur!", "2("), "|One two. Three four!");
}

#[test]
fn search_finds_wraps_and_follows_case() {
    let mut t = T::new("|alpha beta Alpha gamma alpha");
    t.keys("/alpha<CR>");
    assert_eq!(t.cursor, 11);
    t.keys("n");
    assert_eq!(t.cursor, 23);
    t.keys("n");
    assert_eq!(t.cursor, 0, "wraps to the top");
    assert!(t.vim.status().line.unwrap().contains("continued"));
    t.keys("N");
    assert_eq!(t.cursor, 23);
    // A capital makes the search match case.
    t.keys("gg/Alpha<CR>");
    assert_eq!(t.cursor, 11);
    t.keys("n");
    assert_eq!(t.cursor, 11);
    // Backward search and a count.
    t.keys("G$?beta<CR>");
    assert_eq!(t.cursor, 6);
    t.keys("2/a<CR>");
    assert_eq!(t.cursor, 11);
    // Not found leaves the caret.
    t.keys("/zzz<CR>");
    assert_eq!(t.cursor, 11);
    assert_eq!(
        t.vim.status().line.as_deref(),
        Some("Pattern not found: zzz")
    );
    // `*` and `#` find the whole word under the caret.
    assert_eq!(run("|cat concat cat", "*"), "cat concat |cat");
    assert_eq!(run("|cat concat cat", "#"), "cat concat |cat");
    assert_eq!(run("cat concat |cat", "#"), "|cat concat cat");
    assert_eq!(run("|cat concat cat", "g*"), "cat con|cat cat");
    // History: Up recalls the last search.
    let mut t = T::new("|x y x y");
    t.keys("/y<CR>gg/<Up><CR>");
    assert_eq!(t.cursor, 2);
}

#[test]
fn marks_and_the_jump_list() {
    let mut t = T::new("on|e\ntwo\nthree\nfour");
    t.keys("majjmb");
    t.keys("`a");
    assert_eq!(t.shown(), "on|e\ntwo\nthree\nfour");
    t.keys("'b");
    assert_eq!(t.shown(), "one\ntwo\n|three\nfour");
    t.keys("gg").keys("G");
    assert_eq!(t.shown(), "one\ntwo\nthree\n|four");
    t.keys("<C-o>");
    assert_eq!(t.shown(), "|one\ntwo\nthree\nfour");
    t.keys("<C-o>");
    assert_eq!(t.shown(), "one\ntwo\n|three\nfour");
    t.keys("<C-i>");
    assert_eq!(t.shown(), "|one\ntwo\nthree\nfour");
    // `` goes back to before the last jump.
    t.keys("G``");
    assert_eq!(t.shown(), "|one\ntwo\nthree\nfour");
    // Marks are per note.
    t.vim.set_note("other");
    t.keys("`a");
    assert_eq!(t.vim.status().line.as_deref(), Some("That mark isn't set"));
    t.vim.set_note("note");
    t.keys("`a");
    assert_eq!(t.shown(), "on|e\ntwo\nthree\nfour");
}

// ---------------------------------------------------------------- objects

#[test]
fn text_objects_select_words_quotes_and_brackets() {
    assert_eq!(run("foo b|ar baz", "diw"), "foo | baz");
    assert_eq!(run("foo b|ar baz", "daw"), "foo |baz");
    assert_eq!(run("foo baz b|ar", "daw"), "foo ba|z");
    assert_eq!(run("a.b c|.d e", "diW"), "a.b | e");
    assert_eq!(run("a.b c|.d e", "daW"), "a.b |e");
    assert_eq!(run("x \"a|b\" y", "di\""), "x \"|\" y");
    assert_eq!(run("x \"a|b\" y", "da\""), "x |y");
    assert_eq!(run("x 'a\\'|b' y", "di'"), "x '|' y");
    assert_eq!(run("|x \"ab\" y", "ci\"Z<Esc>"), "x \"|Z\" y");
    assert_eq!(run("f(a, (b|, c), d)", "di("), "f(a, (|), d)");
    assert_eq!(run("f(a, (b|, c), d)", "d2i("), "f(|)");
    assert_eq!(run("f(a, (b|, c), d)", "da("), "f(a, |, d)");
    assert_eq!(run("f(a, (b|, c), d)", "dib"), "f(a, (|), d)");
    assert_eq!(run("x[1, [2|]]", "di["), "x[1, [|]]");
    assert_eq!(run("x[1, [2|]]", "da]"), "x[1, |]");
    assert_eq!(run("{ a { b| } }", "di{"), "{ a {|} }");
    assert_eq!(run("{ a { b| } }", "daB"), "{ a | }");
    assert_eq!(run("<a <b|> c>", "di<"), "<a <|> c>");
    assert_eq!(run("<a <b|> c>", "da>"), "<a | c>");
    // On the bracket itself.
    assert_eq!(run("f|(abc)", "di("), "f(|)");
    assert_eq!(run("f(abc|)", "di("), "f(|)");
    // A block on its own lines keeps its brackets' lines.
    assert_eq!(run("{\n    fo|o\n    bar\n}", "di{"), "{\n|}");
    // Unicode inside.
    assert_eq!(run("«(日本|語)»", "di("), "«(|)»");
    assert_eq!(run("(é\u{301}|x)", "ci(ü<Esc>"), "(|ü)");
}

#[test]
fn text_objects_select_sentences_paragraphs_and_tags() {
    assert_eq!(
        run("One two. Th|ree four. Five.", "dis"),
        "One two. | Five."
    );
    assert_eq!(run("One two. Th|ree four. Five.", "das"), "One two. |Five.");
    let para = "a\nb|\n\nc\nd";
    assert_eq!(run(para, "dip"), "|\nc\nd");
    assert_eq!(run(para, "dap"), "|c\nd");
    assert_eq!(run("a\nb\n\nc\nd|", "dap"), "a\n|b");
    assert_eq!(run("a\nb|\n\nc\nd", "yap"), "|a\nb\n\nc\nd");
    let html = "<div><p>he|llo</p> there</div>";
    assert_eq!(run(html, "dit"), "<div><p>|</p> there</div>");
    assert_eq!(run(html, "dat"), "<div>| there</div>");
    assert_eq!(run(html, "d2it"), "<div>|</div>");
    assert_eq!(run("<a>x<br/>y|z</a>", "dit"), "<a>|</a>");
}

#[test]
fn visual_text_objects_grow_and_take_lines() {
    let mut t = T::new("f(a, (b|, c), d)");
    t.keys("vi(");
    assert_eq!(t.selected(), "b, c");
    t.keys("i(");
    assert_eq!(t.selected(), "a, (b, c), d");
    let mut t = T::new("a\nb|\n\nc");
    t.keys("vip");
    assert_eq!(t.vim.mode(), Mode::VisualLine);
    assert_eq!(t.selected(), "a\nb");
}

// ---------------------------------------------------------------- operators

#[test]
fn operators_take_motions() {
    assert_eq!(run("|foo bar baz", "dw"), "|bar baz");
    assert_eq!(run("|foo bar baz", "d2w"), "|baz");
    assert_eq!(run("|foo bar baz", "2dw"), "|baz");
    assert_eq!(run("foo |bar\nbaz", "dw"), "foo| \nbaz");
    assert_eq!(run("|foo bar", "de"), "| bar");
    assert_eq!(run("foo b|ar", "db"), "foo |ar");
    assert_eq!(run("foo b|ar baz", "d$"), "foo |b");
    assert_eq!(run("foo b|ar baz", "D"), "foo |b");
    assert_eq!(run("foo b|ar baz", "d0"), "|ar baz");
    assert_eq!(run("a,b,|c,d,e", "dt,"), "a,b,|,d,e");
    assert_eq!(run("a,b,|c,d,e", "df,"), "a,b,|d,e");
    assert_eq!(run("a,b,|c,d,e", "dF,"), "a,b|c,d,e");
    assert_eq!(run("one\ntw|o\nthree\nfour", "dj"), "one\n|four");
    assert_eq!(run("one\ntw|o\nthree\nfour", "dk"), "|three\nfour");
    assert_eq!(run("one\ntw|o\nthree\nfour", "dG"), "|one");
    assert_eq!(run("one\ntw|o\nthree\nfour", "dgg"), "|three\nfour");
    assert_eq!(run("f|(a)b", "d%"), "f|b");
    assert_eq!(run("|one\ntwo\n\nthree", "d}"), "|\nthree");
    assert_eq!(run("x |one two\nthree", "d/two<CR>"), "x |two\nthree");
    // `cw` on a word changes to its end.
    assert_eq!(run("|foo bar", "cwxy<Esc>"), "x|y bar");
    assert_eq!(run("fo|o bar", "cwX<Esc>"), "fo|X bar");
    assert_eq!(run("|foo bar baz", "c2wX<Esc>"), "|X baz");
    assert_eq!(run("a,|b,c", "ct,X<Esc>"), "a,|X,c");
    assert_eq!(run("x|yz", "yl"), "x|yz");
    // A failed motion leaves the text alone.
    assert_eq!(run("|abc", "dfz"), "|abc");
    assert_eq!(run("|abc", "dj"), "|abc");
}

#[test]
fn doubled_operators_and_short_forms() {
    assert_eq!(run("one\nt|wo\nthree", "dd"), "one\n|three");
    assert_eq!(run("one\nt|wo\nthree", "2dd"), "|one");
    assert_eq!(run("one\ntwo\nthr|ee", "dd"), "one\n|two");
    assert_eq!(run("on|ly", "dd"), "|");
    assert_eq!(run("one\n  t|wo\nthree", "ccX<Esc>"), "one\n  |X\nthree");
    assert_eq!(run("one\n  t|wo\nthree", "SX<Esc>"), "one\n  |X\nthree");
    assert_eq!(run("one\nt|wo", "yyP"), "one\n|two\ntwo");
    assert_eq!(run("one\nt|wo", "Yp"), "one\ntwo\n|two");
    assert_eq!(run("o|ne\ntwo", "yyjp"), "one\ntwo\n|one");
    assert_eq!(run("a|bcd", "x"), "a|cd");
    assert_eq!(run("a|bcd", "3x"), "|a");
    assert_eq!(run("abc|d", "X"), "ab|d");
    assert_eq!(run("abc|d", "5X"), "|d");
    assert_eq!(run("a|bcd", "sX<Esc>"), "a|Xcd");
    assert_eq!(run("a|bcd", "2sX<Esc>"), "a|Xd");
    assert_eq!(run("ab|cd", "CX<Esc>"), "ab|X");
    assert_eq!(run("ab|cd", "rX"), "ab|Xd");
    assert_eq!(run("ab|cd", "2rX"), "abX|X");
    assert_eq!(run("ab|cd", "5rX"), "ab|cd");
    assert_eq!(run("ab|cd", "r<CR>"), "ab\n|d");
    assert_eq!(run("a|bC", "~"), "aB|C");
    assert_eq!(run("a|bC", "3~"), "aB|c");
    assert_eq!(run("|hello world", "g~w"), "|HELLO world");
    assert_eq!(run("|hello world", "gUiw"), "|HELLO world");
    assert_eq!(run("|HELLO World", "guu"), "|hello world");
    assert_eq!(run("|hello", "gUU"), "|HELLO");
    assert_eq!(run("|straße", "gUiw"), "|STRASSE");
    assert_eq!(run("a|b\ncd", ">>"), "\t|ab\ncd");
    assert_eq!(run("a|b\ncd", "2>>"), "\t|ab\n\tcd");
    assert_eq!(run("\t\ta|b", "<<"), "\t|ab");
    assert_eq!(run("      a|b", "<<"), "  |ab");
    assert_eq!(run("a|b\ncd\nef", ">j"), "\t|ab\n\tcd\nef");
}

#[test]
fn joins_and_puts() {
    assert_eq!(run("|one\n   two\nthree", "J"), "one| two\nthree");
    assert_eq!(run("|one\n   two\nthree", "3J"), "one two| three");
    assert_eq!(run("|one\n   two", "gJ"), "one|   two");
    assert_eq!(run("|one \ntwo", "J"), "one |two");
    assert_eq!(run("|one\n)", "J"), "one|)");
    assert_eq!(run("|one\n\ntwo", "J"), "on|e\ntwo");
    assert_eq!(run("|last", "J"), "|last");
    // Characterwise puts.
    assert_eq!(run("|ab", "ylp"), "a|ab");
    assert_eq!(run("|ab", "ylP"), "|aab");
    assert_eq!(run("|ab", "yl3p"), "aaa|ab");
    assert_eq!(run("|ab", "ylgp"), "aa|b");
    assert_eq!(run("|ab cd", "yw$p"), "ab cdab| ");
    // Linewise puts go below and above, at the first non-blank.
    assert_eq!(run("  o|ne\ntwo", "yyjp"), "  one\ntwo\n  |one");
    assert_eq!(run("  o|ne\ntwo", "yyjP"), "  one\n  |one\ntwo");
    assert_eq!(run("o|ne\ntwo", "yy2p"), "one\n|one\none\ntwo");
    assert_eq!(run("o|ne\ntwo", "yygp"), "one\none\n|two");
    // Empty register.
    let mut t = T::new("|x");
    t.keys("\"qp");
    assert_eq!(t.text, "x");
    assert_eq!(t.vim.status().line.as_deref(), Some("Register q is empty"));
}

#[test]
fn dot_repeats_the_last_change() {
    assert_eq!(run("|a b c d", "dw."), "|c d");
    assert_eq!(run("|a b c d", "dw2."), "|d");
    assert_eq!(run("|foo bar baz", "ciwX<Esc>w."), "X |X baz");
    assert_eq!(run("|abcdef", "2x."), "|ef");
    assert_eq!(run("|a\nb\nc", "A;<Esc>j.j."), "a;\nb;\nc|;");
    assert_eq!(run("|x", "3ia<Esc>"), "aa|ax");
    assert_eq!(run("|x", "ia<Esc>3."), "aa|aax");
    assert_eq!(run("|one\ntwo", "oX<Esc>j."), "one\nX\ntwo\n|X");
    assert_eq!(run("|ab", "~."), "A|B");
    assert_eq!(run("|1 2", "<C-a>w."), "2 |3");
    assert_eq!(run("|a\nb\nc", ">>j."), "\ta\n\t|b\nc");
    assert_eq!(run("|abc abc", "rxw."), "xbc |xbc");
    assert_eq!(run("|ab\ncd\nef\ngh", "Jj."), "ab cd\nef| gh");
    // A Visual change repeats over as much text from the caret.
    assert_eq!(run("|abcdef", "vld."), "|ef");
    assert_eq!(run("|a\nb\nc\nd", "Vjdj."), "|c");
    // What was typed (after backspacing) is repeated.
    assert_eq!(run("ab|c abc", "ix<BS>y<Esc>w."), "abyc |yabc");
}

#[test]
fn registers_named_appended_numbered_and_clipboard() {
    let mut t = T::new("|one\ntwo\nthree");
    t.keys("\"ayyj\"Ayy");
    assert_eq!(t.vim.register('a').unwrap().text, "one\ntwo\n");
    assert!(t.vim.register('a').unwrap().linewise);
    t.keys("G\"ap");
    assert_eq!(t.text, "one\ntwo\nthree\none\ntwo");
    // Yanks go to 0; deletes push 1–9; small deletes go to -.
    let mut t = T::new("|aa\nbb\ncc");
    t.keys("yyjddx");
    assert_eq!(t.vim.register('0').unwrap().text, "aa\n");
    assert_eq!(t.vim.register('1').unwrap().text, "bb\n");
    assert_eq!(t.vim.register('-').unwrap().text, "c");
    t.keys("dd");
    assert_eq!(t.vim.register('1').unwrap().text, "c\n");
    assert_eq!(t.vim.register('2').unwrap().text, "bb\n");
    t.keys("\"0p");
    assert_eq!(t.text, "aa\naa");
    // The black hole keeps the unnamed register.
    let mut t = T::new("|keep drop");
    t.keys("yiww\"_diwp");
    assert_eq!(t.text, "keep keep");
    // Appending characterwise text.
    let mut t = T::new("|ab cd");
    t.keys("\"xyiww\"Xyiw\"xP");
    assert_eq!(t.text, "ab abcdcd");
    // The system clipboard.
    let mut t = T::new("|hello world");
    t.keys("\"+yiw");
    assert_eq!(t.actions, vec![Action::Clipboard("hello".into())]);
    t.host.clipboard = Some("pasted".into());
    t.keys("$\"+p");
    assert_eq!(t.text, "hello worldpasted");
    t.host.clipboard = Some("line\n".into());
    t.keys("\"*P");
    assert_eq!(t.text, "line\nhello worldpasted");
    // Ctrl-R in Insert mode types a register.
    assert_eq!(run("|ab", "yiwA <C-r>\"<Esc>"), "ab a|b");
}

#[test]
fn macros_record_play_repeat_and_stop() {
    let mut t = T::new("|1 a\n1 b\n1 c\n1 d");
    t.keys("qa<C-a>jq");
    assert_eq!(t.vim.status().recording, None);
    assert_eq!(t.vim.register('a').unwrap().text, "\u{1}j");
    t.keys("@a");
    t.keys("@@");
    assert_eq!(t.text, "2 a\n2 b\n2 c\n1 d");
    t.keys("gg3@a");
    assert_eq!(t.text, "3 a\n3 b\n3 c\n1 d");
    // A macro with Insert-mode typing.
    let mut t = T::new("|x\ny\nz");
    t.keys("qqI- <Esc>jq2@q");
    assert_eq!(t.text, "- x\n- y\n- z");
    // Status while recording.
    let mut t = T::new("|x");
    t.keys("qz");
    assert_eq!(t.vim.status().recording, Some('z'));
    t.keys("q");
    // A macro that calls itself stops at the limit, without hanging.
    let mut t = T::new("|0");
    t.vim.regs.insert(
        'r',
        Reg {
            text: "\u{1}@r".into(),
            linewise: false,
        },
    );
    t.keys("@r");
    let n: i64 = t.text.parse().unwrap();
    assert!(n > 1 && n <= MACRO_LIMIT as i64, "{n}");
    // A yanked line runs as keys.
    let mut t = T::new("|dw\nfoo bar");
    t.keys("\"ay$j@a");
    assert_eq!(t.text, "dw\nbar");
    // An undo inside a macro stops it.
    let mut t = T::new("|abcd");
    t.vim.regs.insert(
        'm',
        Reg {
            text: "xux".into(),
            linewise: false,
        },
    );
    t.keys("@m");
    assert_eq!(t.text, "abcd");
}

#[test]
fn numbers_increment_and_decrement() {
    assert_eq!(run("|x 41 y", "<C-a>"), "x 4|2 y");
    assert_eq!(run("|x 41 y", "5<C-x>"), "x 3|6 y");
    assert_eq!(run("x 4|1 y", "<C-a>"), "x 4|2 y");
    assert_eq!(run("|x -1", "2<C-a>"), "x |1");
    assert_eq!(run("|x 1", "3<C-x>"), "x -|2");
    assert_eq!(run("|v 007", "<C-a>"), "v 00|8");
    assert_eq!(run("|v 099", "<C-a>"), "v 10|0");
    assert_eq!(run("|0xff", "<C-a>"), "0x10|0");
    assert_eq!(run("|0x0F", "<C-a>"), "0x1|0");
    assert_eq!(run("|0xFE", "<C-a>"), "0xF|F");
    assert_eq!(run("|no number", "<C-a>"), "|no number");
    assert_eq!(run("|9223372036854775807", "<C-a>"), "922337203685477580|7");
    assert_eq!(run("a1 b|2 c3", "<C-a>"), "a1 b|3 c3");
}

// ---------------------------------------------------------------- Visual and Replace

#[test]
fn visual_mode_selects_and_operates() {
    let mut t = T::new("|hello world");
    t.keys("v");
    assert_eq!(t.vim.mode(), Mode::Visual);
    assert_eq!(t.selected(), "h");
    t.keys("e");
    assert_eq!(t.selected(), "hello");
    t.keys("o");
    assert_eq!(t.cursor, 0);
    t.keys("o");
    t.keys("y");
    assert_eq!(t.vim.mode(), Mode::Normal);
    assert_eq!(t.vim.register('"').unwrap().text, "hello");
    assert_eq!(t.cursor, 0);
    t.keys("gv");
    assert_eq!(t.selected(), "hello");
    t.keys("d");
    assert_eq!(t.text, " world");
    assert_eq!(run("|abc def", "vecX<Esc>"), "|X def");
    assert_eq!(run("|abc def", "vlx"), "|c def");
    assert_eq!(run("|abc def", "veU"), "|ABC def");
    assert_eq!(run("|ABC def", "veu"), "|abc def");
    assert_eq!(run("|aBc def", "v$~"), "|AbC DEF");
    assert_eq!(run("|abc def", "verx"), "|xxx def");
    assert_eq!(run("|ab\ncd\nef", "vjJ"), "ab| cd\nef");
    assert_eq!(run("|ab\ncd", "vj>"), "\t|ab\n\tcd");
    // `$` takes the line break too.
    assert_eq!(run("a|b\ncd", "v$d"), "a|cd");
    // Visual put replaces the selection and keeps what it replaced.
    let mut t = T::new("|one two");
    t.keys("yiwwviwp");
    assert_eq!(t.text, "one one");
    assert_eq!(t.vim.register('"').unwrap().text, "two");
    // Counts on Visual motions; Escape leaves.
    let mut t = T::new("|abcdef");
    t.keys("v3l");
    assert_eq!(t.selected(), "abcd");
    t.keys("<Esc>");
    assert_eq!(t.vim.mode(), Mode::Normal);
    assert_eq!(t.sel, (3, 3));
    // I and A in Visual mode.
    assert_eq!(run("a|bc d", "veIX<Esc>"), "a|Xbc d");
    assert_eq!(run("a|bc d", "veAX<Esc>"), "abc|X d");
}

#[test]
fn visual_line_mode_takes_whole_lines() {
    let mut t = T::new("one\nt|wo\nthree\nfour");
    t.keys("V");
    assert_eq!(t.vim.mode(), Mode::VisualLine);
    assert_eq!(t.selected(), "two");
    t.keys("j");
    assert_eq!(t.selected(), "two\nthree");
    t.keys("d");
    assert_eq!(t.shown(), "one\n|four");
    assert!(t.vim.register('"').unwrap().linewise);
    assert_eq!(
        run("one\nt|wo\nthree", "VjyGp"),
        "one\ntwo\nthree\n|two\nthree"
    );
    assert_eq!(run("one\nt|wo\nthree", "VcX<Esc>"), "one\n|X\nthree");
    assert_eq!(run("one\nt|wo\nthree", "vjV>"), "one\n\t|two\n\tthree");
    assert_eq!(run("one\nt|wo\nthree", "VjJ"), "one\ntwo| three");
    // Switching between v and V; v again leaves.
    let mut t = T::new("a|b\ncd");
    t.keys("vV");
    assert_eq!(t.vim.mode(), Mode::VisualLine);
    t.keys("v");
    assert_eq!(t.vim.mode(), Mode::Visual);
    t.keys("v");
    assert_eq!(t.vim.mode(), Mode::Normal);
}

#[test]
fn replace_mode_overwrites_and_backspace_restores() {
    assert_eq!(run("|abcdef", "RXY<Esc>"), "X|Ycdef");
    assert_eq!(run("ab|c", "RXYZ<Esc>"), "abXY|Z");
    assert_eq!(run("|abcdef", "RXY<BS><BS>Z<Esc>"), "|Zbcdef");
    assert_eq!(run("|abcdef", "2RXY<Esc>"), "XYX|Yef");
    assert_eq!(run("|abc", "RX<CR>Y<Esc>"), "X\n|Yc");
    let mut t = T::new("|abcdef");
    t.keys("R");
    assert_eq!(t.vim.status().mode, "-- REPLACE --");
    t.keys("XY<Esc>ll.");
    assert_eq!(t.text, "XYcXYf");
}

// ---------------------------------------------------------------- Ex

#[test]
fn substitute_on_the_line_and_the_note() {
    let doc = "a cat, a cat\nA cat\nno";
    assert_eq!(
        run(&format!("|{doc}"), ":s/cat/dog/<CR>"),
        "|a dog, a cat\nA cat\nno"
    );
    assert_eq!(
        run(&format!("|{doc}"), ":s/cat/dog/g<CR>"),
        "|a dog, a dog\nA cat\nno"
    );
    assert_eq!(
        run(&format!("|{doc}"), ":%s/cat/dog/g<CR>"),
        "a dog, a dog\n|A dog\nno"
    );
    assert_eq!(
        run(&format!("|{doc}"), ":%s/a/X/g<CR>"),
        "X cXt, X cXt\n|A cXt\nno"
    );
    assert_eq!(
        run(&format!("|{doc}"), ":%s/a/X/gi<CR>"),
        "X cXt, X cXt\n|X cXt\nno"
    );
    assert_eq!(
        run(&format!("|{doc}"), ":%s/A/X/gI<CR>"),
        "a cat, a cat\n|X cat\nno"
    );
    assert_eq!(
        run(&format!("|{doc}"), ":2,3s/^/> /<CR>"),
        "a cat, a cat\n> A cat\n|> no"
    );
    // Patterns: classes, word boundaries, & and \0, line breaks.
    assert_eq!(run("|ab12cd3", ":s/\\d+/<&>/g<CR>"), "|ab<12>cd<3>");
    assert_eq!(
        run("|cat concat", ":s/\\<cat\\>/[\\0]/g<CR>"),
        "|[cat] concat"
    );
    assert_eq!(run("|a,b", ":s/,/\\r/<CR>"), "a\n|b");
    assert_eq!(run("|a/b", ":s#/#-#<CR>"), "|a-b");
    assert_eq!(run("|a/b", ":s/\\//-/<CR>"), "|a-b");
    // Messages.
    let mut t = T::new(&format!("|{doc}"));
    t.keys(":%s/cat/dog/g<CR>");
    assert_eq!(
        t.vim.status().line.as_deref(),
        Some("3 substitutions on 2 lines")
    );
    t.keys(":s/zzz/y/<CR>");
    assert_eq!(
        t.vim.status().line.as_deref(),
        Some("Pattern not found: zzz")
    );
    t.keys(":s/(/y/<CR>");
    assert!(t.vim.status().line.unwrap().starts_with("Pattern error"));
    t.keys(":s/a/\\1/<CR>");
    assert!(t.vim.status().line.unwrap().contains("\\1"));
    t.keys(":s/a/b/c<CR>");
    assert!(t.vim.status().line.unwrap().contains("isn't supported"));
    t.keys(":%s/dog/x/gn<CR>");
    assert_eq!(t.vim.status().line.as_deref(), Some("3 matches on 2 lines"));
    assert!(t.text.contains("dog"));
    // `&` repeats the last substitution; `:%&&` everywhere with its flags.
    let mut t = T::new("|aa\naa");
    t.keys(":s/a/b/<CR>j&");
    assert_eq!(t.text, "ba\nba");
    t.keys(":%&&<CR>");
    assert_eq!(t.text, "bb\nbb");
    // A Visual range.
    assert_eq!(run("x\n|x\nx\nx", "Vj:s/x/y/<CR>"), "x\ny\n|y\nx");
}

#[test]
fn substitute_is_one_undo_step() {
    let mut t = T::new("|a\na\na");
    t.keys(":%s/a/b/g<CR>");
    assert_eq!(t.text, "b\nb\nb");
    assert_eq!(t.steps, 1);
    t.keys("u");
    assert_eq!(t.text, "a\na\na");
    t.keys("<C-r>");
    assert_eq!(t.text, "b\nb\nb");
}

#[test]
fn ex_commands_reach_the_app() {
    let mut t = T::new("|one\ntwo\nthree");
    t.keys(":3<CR>");
    assert_eq!(t.shown(), "one\ntwo\n|three");
    t.keys(":1<CR>:$<CR>");
    assert_eq!(t.shown(), "one\ntwo\n|three");
    t.keys(":.-1<CR>");
    assert_eq!(t.shown(), "one\n|two\nthree");
    t.keys(
        ":w<CR>:q<CR>:wq<CR>:x<CR>:e Ideas<CR>:sp<CR>:vs<CR>:set nu<CR>:set nonu<CR>:set nu!<CR>",
    );
    assert_eq!(
        t.actions,
        vec![
            Action::Save,
            Action::Close,
            Action::Save,
            Action::Close,
            Action::Save,
            Action::Close,
            Action::Open("Ideas".into()),
            Action::Split { right: false },
            Action::Split { right: true },
            Action::LineNumbers(Some(true)),
            Action::LineNumbers(Some(false)),
            Action::LineNumbers(None),
        ]
    );
    t.keys(":frobnicate<CR>");
    assert_eq!(
        t.vim.status().line.as_deref(),
        Some("Not a command: frobnicate")
    );
    t.keys(":set wrap<CR>");
    assert_eq!(t.vim.status().line.as_deref(), Some("Unknown option: wrap"));
    t.keys(":e<CR>");
    assert!(t.vim.status().line.unwrap().starts_with("Name a note"));
    t.keys(":99<CR>");
    assert_eq!(
        t.vim.status().line.as_deref(),
        Some("That line isn't in this note")
    );
    // :noh turns off search highlighting.
    t.keys("/two<CR>");
    assert!(t.vim.highlight().is_some());
    t.keys(":noh<CR>");
    assert!(t.vim.highlight().is_none());
    // Range commands: delete, join, shift.
    assert_eq!(run("|a\nb\nc\nd", ":2,3d<CR>"), "a\n|d");
    assert_eq!(run("|a\nb\nc", ":%j<CR>"), "a b| c");
    assert_eq!(run("|a\nb\nc", ":2,3><CR>"), "a\n\t|b\n\tc");
    // The command line shows while typing; Escape and Backspace leave it.
    let mut t = T::new("|x");
    t.keys(":%s/a");
    assert_eq!(t.vim.status().line.as_deref(), Some(":%s/a"));
    assert_eq!(t.vim.mode(), Mode::Command);
    t.keys("<Esc>");
    assert_eq!(t.vim.mode(), Mode::Normal);
    t.keys(":<BS>");
    assert_eq!(t.vim.mode(), Mode::Normal);
    // ZZ saves and closes.
    let mut t = T::new("|x");
    t.keys("ZZ");
    assert_eq!(t.actions, vec![Action::Save, Action::Close]);
}

// ---------------------------------------------------------------- Insert mode, undo

#[test]
fn insert_mode_keys() {
    assert_eq!(run("ab|c", "ixy<Esc>"), "abx|yc");
    assert_eq!(run("ab|c", "axy<Esc>"), "abcx|y");
    assert_eq!(run("  ab|c", "Ix<Esc>"), "  |xabc");
    assert_eq!(run("  ab|c", "gIx<Esc>"), "|x  abc");
    assert_eq!(run("ab|c\nd", "Ax<Esc>"), "abc|x\nd");
    assert_eq!(run("  a|b\nd", "ox<Esc>"), "  ab\n  |x\nd");
    assert_eq!(run("  a|b\nd", "Ox<Esc>"), "  |x\n  ab\nd");
    // Escape steps back onto the last typed character.
    let mut t = T::new("|abc");
    t.keys("A");
    assert_eq!(t.vim.status().mode, "-- INSERT --");
    t.keys("<Esc>");
    assert_eq!(t.shown(), "ab|c");
    // Ctrl-W, Ctrl-U.
    assert_eq!(run("foo bar|", "A<C-w>x<Esc>"), "foo |x");
    assert_eq!(run("foo bar  |", "A<C-w><Esc>"), "foo| ");
    assert_eq!(run("  foo bar|", "A<C-u><Esc>"), " | ");
    assert_eq!(run("a\n|b", "i<C-w><Esc>"), "|ab");
    // Ctrl-O runs one Normal command, then typing goes on.
    let mut t = T::new("|abc def");
    t.keys("i<C-o>");
    assert_eq!(t.vim.status().mode, "-- (insert) --");
    t.keys("wX<Esc>");
    assert_eq!(t.shown(), "abc |Xdef");
    assert_eq!(run("|abc", "A<C-o>0X<Esc>"), "|Xabc");
    // Ctrl-T and Ctrl-D indent the line while typing.
    assert_eq!(run("a|b", "i<C-t><Esc>"), "\t|ab");
    assert_eq!(run("\ta|b", "i<C-d><Esc>"), "|ab");
    // gi goes back to where typing stopped.
    assert_eq!(run("|abc\ndef", "AX<Esc>jgiY<Esc>"), "abcX|Y\ndef");
    // Ctrl-[ is Escape.
    let mut t = T::new("|a");
    t.keys("i");
    t.key(Key::ctrl('['));
    assert_eq!(t.vim.mode(), Mode::Normal);
}

#[test]
fn every_normal_command_is_one_undo_step() {
    let mut t = T::new("|one two three\nfour");
    for keys in ["dw", "x", "p", "J", "~", "3>>", ":s/e/E/g<CR>", "yyP"] {
        let before = t.steps;
        t.keys(keys);
        assert_eq!(t.steps - before, 1, "{keys}");
    }
    // One step each: undo walks back command by command.
    let mut t = T::new("|abc");
    t.keys("x").keys("x");
    assert_eq!(t.steps, 2);
    t.keys("u");
    assert_eq!(t.text, "bc");
    t.keys("u");
    assert_eq!(t.text, "abc");
    t.keys("<C-r>");
    assert_eq!(t.text, "bc");
    // An insertion and the change that began it undo together.
    let mut t = T::new("|foo bar");
    t.keys("ciwxyz<Esc>");
    assert_eq!(t.text, "xyz bar");
    t.keys("u");
    assert_eq!(t.text, "foo bar");
    // A macro is one step.
    let mut t = T::new("|abcdef");
    t.keys("qqxq");
    let before = t.steps;
    t.keys("3@q");
    assert_eq!(t.steps - before, 1);
    assert_eq!(t.text, "ef");
    t.keys("u");
    assert_eq!(t.text, "bcdef");
    // `u` with a count.
    let mut t = T::new("|abc");
    t.keys("xxx3u");
    assert_eq!(t.text, "abc");
}

#[test]
fn mappings_run_and_wait_for_their_keys() {
    let (maps, errors) = parse_maps(&[
        "\" comment".into(),
        "imap jk <Esc>".into(),
        "nnoremap Y y$".into(),
        "nmap <Space>w :w<CR>".into(),
        "vmap q <Esc>".into(),
        "bogus x y".into(),
        "nmap x".into(),
        "nmap abcdefghij x".into(),
    ]);
    assert_eq!(maps.len(), 4);
    assert_eq!(errors.len(), 3, "{errors:?}");
    assert!(errors[0].starts_with("Line 6"));
    let mut t = T::new("|abc def");
    t.vim.set_maps(maps);
    t.keys("A x");
    t.keys("j");
    assert!(t.vim.waiting());
    assert_eq!(t.vim.status().keys, "j");
    t.keys("k");
    assert_eq!(t.vim.mode(), Mode::Normal);
    assert_eq!(t.text, "abc def x");
    // A j that is not followed by k is typed.
    t.keys("ajx");
    assert_eq!(t.text, "abc def xjx");
    // jj: the first is typed, the second waits.
    t.keys("jj");
    assert!(t.vim.waiting());
    let out = t.vim.timeout(&t.text.clone(), t.sel, &mut t.host);
    t.apply(out, None);
    assert_eq!(t.text, "abc def xjxjj");
    assert!(!t.vim.waiting());
    t.keys("<Esc>0Y");
    assert_eq!(t.vim.register('"').unwrap().text, "abc def xjxjj");
    t.keys(" w");
    assert_eq!(t.actions, vec![Action::Save]);
    t.keys("vq");
    assert_eq!(t.vim.mode(), Mode::Normal);
    // A mapping that maps to itself stops.
    let (maps, _) = parse_maps(&["nmap a aa".into()]);
    let mut t = T::new("|x");
    t.vim.set_maps(maps);
    t.keys("a");
    assert_eq!(t.vim.mode(), Mode::Normal);
    // Notation.
    assert_eq!(
        parse_keys("<C-w><lt>x<Bar><Esc><CR><BS><Space><No>"),
        vec![
            Key::Ctrl('w'),
            Key::Char('<'),
            Key::Char('x'),
            Key::Char('|'),
            Key::Esc,
            Key::Enter,
            Key::Backspace,
            Key::Char(' '),
            Key::Char('<'),
            Key::Char('N'),
            Key::Char('o'),
            Key::Char('>'),
        ]
    );
}

#[test]
fn scrolling_keys_ask_the_app_and_move_the_caret() {
    let text: String = (0..60).map(|i| format!("line {i}\n")).collect();
    let mut t = T::new(&format!("|{text}"));
    t.host.rows = Rows {
        starts: Vec::new(),
        top: 0,
        height: 20,
    };
    t.keys("<C-d>");
    assert_eq!(t.actions, vec![Action::Scroll(10)]);
    let ten: usize = text.lines().take(10).map(|l| chars(l) + 1).sum();
    assert_eq!(t.cursor, ten);
    t.actions.clear();
    t.host.rows.top = 10;
    t.keys("<C-u>");
    assert_eq!(t.actions, vec![Action::Scroll(-10)]);
    assert_eq!(t.cursor, 0);
    t.actions.clear();
    t.host.rows.top = 0;
    t.keys("<C-f>");
    assert_eq!(t.actions, vec![Action::Scroll(18)]);
    t.actions.clear();
    t.keys("<C-e>");
    assert_eq!(t.actions, vec![Action::Scroll(1)]);
    t.actions.clear();
    t.keys("zz").keys("zt").keys("zb");
    assert_eq!(
        t.actions,
        vec![
            Action::Align(Align::Center),
            Action::Align(Align::Top),
            Action::Align(Align::Bottom)
        ]
    );
}

#[test]
fn status_shows_mode_and_pending_keys() {
    let mut t = T::new("|abc");
    assert_eq!(t.vim.status().mode, "-- NORMAL --");
    t.keys("\"a2d");
    assert_eq!(t.vim.status().keys, "\"a2d");
    t.keys("<Esc>v");
    assert_eq!(t.vim.status().mode, "-- VISUAL --");
    t.keys("V");
    assert_eq!(t.vim.status().mode, "-- VISUAL LINE --");
    t.keys("<Esc>");
    assert_eq!(t.vim.status().keys, "");
}

#[test]
fn clicks_and_drags_are_followed() {
    let mut t = T::new("|abc\ndef");
    // A click past a line's end rests on its last character.
    assert_eq!(t.vim.sync(&t.text.clone(), (3, 3)), Some((2, 2)));
    // A drag selects: Visual mode.
    assert_eq!(t.vim.sync(&t.text.clone(), (0, 3)), None);
    assert_eq!(t.vim.mode(), Mode::Visual);
    t.sel = (0, 3);
    t.keys("d");
    assert_eq!(t.text, "\ndef");
    // In Insert mode the text box owns the caret.
    t.keys("i");
    assert_eq!(t.vim.sync(&t.text.clone(), (2, 2)), None);
}

// ---------------------------------------------------------------- generated input

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn pick<V: Copy>(&mut self, xs: &[V]) -> V {
        xs[(self.next() % xs.len() as u64) as usize]
    }
}

#[test]
fn generated_key_streams_never_panic_and_stay_in_bounds() {
    let pieces = [
        "a",
        "b",
        " ",
        "\n",
        "\n\n",
        "foo",
        "Bar",
        "(",
        ")",
        "[",
        "]",
        "{",
        "}",
        "\"",
        "'",
        "<",
        ">",
        "<p>",
        "</p>",
        "12",
        "-7",
        "0x1f",
        ".",
        "!",
        "?",
        "\t",
        "日本",
        "é\u{301}",
        "😀",
        "\u{200D}",
        "- [ ] ",
        "# ",
        "x.y",
        "_",
    ];
    let mut keys: Vec<Key> =
        "hjklwbeWBE0^$ggGHMLfFtT;,%{}()nN*#xXsSDCYpPrJ~uiaIAoORvV.qm@`'\"123:/?<>dcyzZ&gé字s%"
            .chars()
            .map(Key::Char)
            .collect();
    keys.extend([
        Key::Esc,
        Key::Enter,
        Key::Backspace,
        Key::Delete,
        Key::Tab,
        Key::Up,
        Key::Down,
        Key::Left,
        Key::Right,
        Key::ctrl('a'),
        Key::ctrl('x'),
        Key::ctrl('d'),
        Key::ctrl('u'),
        Key::ctrl('o'),
        Key::ctrl('i'),
        Key::ctrl('r'),
        Key::ctrl('w'),
        Key::ctrl('v'),
        Key::ctrl('e'),
        Key::ctrl('t'),
    ]);
    let commands = [
        ":%s/a/b/g\n",
        ":s/o/0/\n",
        ":2\n",
        ":1,$d\n",
        "/foo\n",
        "?b\n",
        ":j\n",
        ":%s/\\d+/N/g\n",
        "qaxjq",
        "@a",
        "3@a",
    ];
    let mut rng = Rng(0x9E37_79B9_7F4A_7C15);
    let (maps, _) = parse_maps(&["imap jk <Esc>".into(), "nmap Q dd".into()]);
    for run in 0..300 {
        let mut text = String::new();
        for _ in 0..(rng.next() % 12) {
            text.push_str(rng.pick(&pieces));
        }
        let mut t = T::new(&format!("|{text}"));
        t.vim.set_maps(maps.clone());
        let n = chars(&t.text);
        t.host.rows = Rows {
            starts: (0..=n).step_by(3).collect(),
            top: (rng.next() % 4) as usize,
            height: (rng.next() % 6) as usize,
        };
        t.host.clipboard = Some(rng.pick(&pieces).into());
        for _ in 0..300 {
            if rng.next() % 40 == 0 {
                for c in rng.pick(&commands).chars() {
                    t.key(if c == '\n' { Key::Enter } else { Key::Char(c) });
                }
                continue;
            }
            let k = rng.pick(&keys);
            t.key(k);
            if rng.next() % 50 == 0 {
                // A click or a drag somewhere.
                let n = chars(&t.text) as u64;
                let a = (rng.next() % (n + 1)) as usize;
                let b = if rng.next() % 2 == 0 {
                    a
                } else {
                    (rng.next() % (n + 1)) as usize
                };
                t.sel = t.vim.sync(&t.text.clone(), (a, b)).unwrap_or((a, b));
            }
            if rng.next() % 30 == 0 {
                let out = t.vim.timeout(&t.text.clone(), t.sel, &mut t.host);
                t.apply(out, None);
            }
            let n = chars(&t.text);
            assert!(t.cursor <= n, "run {run}: cursor {} > {n}", t.cursor);
            assert!(t.sel.0 <= n && t.sel.1 <= n, "run {run}");
        }
        let _ = t.vim.status();
    }
}

#[test]
fn generated_command_lines_and_mappings_never_panic() {
    let bits = [
        ":",
        "%",
        "s",
        "/",
        "a",
        "\\",
        "(",
        ")",
        "*",
        "+",
        "?",
        "g",
        "i",
        "I",
        "n",
        "c",
        "&",
        "'<",
        ",",
        "'>",
        "$",
        ".",
        "-",
        "3",
        "0",
        "99999999999999999999",
        "#",
        " ",
        "é",
        "日",
        "\\1",
        "\\0",
        "\\<",
        "\\>",
        "[",
        "]",
        "^",
        "e",
        "w",
        "q",
        "x",
        "set",
        "nu",
        "d",
        "y",
        "j",
        ">",
        "<",
        "!",
        "|",
        "{",
        "}",
        "noh",
        "sp",
        "vs",
    ];
    let mut rng = Rng(0xD1B5_4A32_D192_ED03);
    for _ in 0..400 {
        let mut t = T::new("|a(b)c\nabc abc\n\n日本 é\u{301} 12\n");
        for _ in 0..6 {
            let mut line = String::new();
            for _ in 0..(rng.next() % 8) {
                line.push_str(rng.pick(&bits));
            }
            t.key(Key::Char(':'));
            for c in line.chars() {
                t.key(Key::Char(c));
            }
            t.key(Key::Enter);
            let n = chars(&t.text);
            assert!(t.cursor <= n && t.sel.0 <= n && t.sel.1 <= n);
            // The same text as mappings and as key notation.
            let (maps, _) = parse_maps(&[line.clone(), format!("nmap {line} {line}")]);
            assert!(maps.len() <= 2);
            let _ = parse_keys(&line);
        }
    }
}

#[test]
fn settings_keep_vim_fields_and_older_files_are_unchanged() {
    use crate::settings::Settings;
    // Off and empty: nothing is written, so existing files stay as they were.
    let plain = serde_json::to_value(Settings::default()).unwrap();
    assert!(plain["editor"].get("vim_bindings").is_none());
    assert!(plain["editor"].get("vim_mappings").is_none());
    let mut on = Settings::default();
    on.editor.vim_bindings = true;
    on.editor.vim_mappings = vec!["imap jk <Esc>".into()];
    let text = serde_json::to_string(&on).unwrap();
    let back: Settings = serde_json::from_str(&text).unwrap();
    assert_eq!(back, on);
    back.validate().unwrap();
    // Bounded like the other lists.
    on.editor.vim_mappings = vec![String::new(); crate::settings::MAX_VIM_KEYS + 1];
    assert!(on.validate().is_err());
}
