//! Tests for the query language: parser, every operator, evaluation,
//! snippets, limits and the regex engine.
use super::regex::{Budget, Regex, Stop};
use super::*;

fn note(path: &str, text: &str) -> Note {
    Note::new(format!("id-{path}"), path.to_owned(), text.to_owned())
}

fn notebook() -> Vec<Note> {
    let mut notes = vec![
        note(
            "Recipes/Apple pie.md",
            "# Apple pie\n\nBake the apples with cinnamon.\nServe warm.\n",
        ),
        note(
            "Recipes/Pear tart.md",
            "# Pear tart\n\nPears and almond cream.\n",
        ),
        note(
            "Journal/2026-11-17.md",
            "# Monday\n\n- [ ] call the baker about apple pie\n- [x] buy pears\n- [ ] Write report\n  * nested note\n",
        ),
        note(
            "Projects/Garden.md",
            "---\ntags: [project, garden/veg]\nstatus: active\npriority: \"high\" # urgent\n---\n# Garden\n\nPlant #garden/herbs in spring. #Idea\n\n## Tools\n\nSpade and rake.\n\n## Plants\n\nBasil, mint and apple trees.\n",
        ),
        note(
            "Projects/Archive.md",
            "---\nstatus: done\naliases:\n  - Old stuff\n  - Attic\n---\n# Archive\n\n#project done things\n```\n# not a heading\n- [ ] not a task #fake\n```\n",
        ),
    ];
    notes.sort_by(|a, b| a.path.cmp(&b.path));
    notes
}

fn show(q: &str) -> String {
    Query::parse(q)
        .unwrap_or_else(|e| panic!("{q}: {e}"))
        .root()
        .map_or(String::new(), Node::show)
}

fn error(q: &str) -> QueryError {
    match Query::parse(q) {
        Ok(parsed) => panic!("{q} parsed as {:?}", parsed.root().map(Node::show)),
        Err(e) => e,
    }
}

fn outcome<'a>(q: &str, notes: &'a [Note], limits: &Limits) -> Result<Outcome<'a>, QueryError> {
    let query = Query::parse(q).unwrap_or_else(|e| panic!("{q}: {e}"));
    search(&query, notes, &Corpus::new(notes), limits)
}

/// Paths of the matching notes, best first.
fn paths(q: &str, notes: &[Note]) -> Vec<String> {
    outcome(q, notes, &Limits::default())
        .unwrap_or_else(|e| panic!("{q}: {e}"))
        .hits
        .iter()
        .map(|h| h.note.path.clone())
        .collect()
}

fn sorted(mut v: Vec<String>) -> Vec<String> {
    v.sort();
    v
}

fn set(q: &str, notes: &[Note]) -> Vec<String> {
    sorted(paths(q, notes))
}

const APPLE: &str = "Recipes/Apple pie.md";
const PEAR: &str = "Recipes/Pear tart.md";
const JOURNAL: &str = "Journal/2026-11-17.md";
const GARDEN: &str = "Projects/Garden.md";
const ARCHIVE: &str = "Projects/Archive.md";

fn these(items: &[&str]) -> Vec<String> {
    sorted(items.iter().map(|s| s.to_string()).collect())
}

// ------------------------------------------------------------------ parser

#[test]
fn words_phrases_or_and_negation_parse_with_the_right_precedence() {
    assert!(Query::parse("").unwrap().is_empty());
    assert!(Query::parse("   ").unwrap().is_empty());
    assert_eq!(show("apple"), "apple");
    assert_eq!(show("Apple Pie"), "(and apple pie)");
    assert_eq!(show("\"Apple pie\""), "\"apple pie\"");
    assert_eq!(show(r#""say \"hi\" \\ there""#), r#""say "hi" \ there""#);
    // OR binds looser than AND; chains flatten.
    assert_eq!(show("a b OR c"), "(or (and a b) c)");
    assert_eq!(show("a OR b c"), "(or a (and b c))");
    assert_eq!(show("a OR b OR c"), "(or a b c)");
    assert_eq!(show("(a OR b) c"), "(and (or a b) c)");
    // Negation binds tightest, to one term or group.
    assert_eq!(show("-a b"), "(and (not a) b)");
    assert_eq!(show("a -b OR c"), "(or (and a (not b)) c)");
    assert_eq!(show("-(a OR b) c"), "(and (not (or a b)) c)");
    assert_eq!(show("--a"), "(not (not a))");
    // Groups flatten into the surrounding AND.
    assert_eq!(show("(a b) c"), "(and a b c)");
    // Lower-case "or" and words merely containing OR are plain words.
    assert_eq!(show("a or b"), "(and a or b)");
    assert_eq!(show("ORegon"), "oregon");
    assert_eq!(show("a OR(b)"), "(or a b)");
    // Hyphens inside words and unknown "x:" prefixes are literal.
    assert_eq!(
        show("e-mail 10:30 https://x.org"),
        "(and e-mail 10:30 https://x.org)"
    );
    assert_eq!(show("[[Note]]"), "[[note]]");
    assert!(Query::parse("plain words \"and a phrase\"")
        .unwrap()
        .is_plain());
    assert!(!Query::parse("a OR b").unwrap().is_plain());
    assert!(!Query::parse("file:a").unwrap().is_plain());
}

#[test]
fn operators_take_a_word_phrase_pattern_or_group() {
    assert_eq!(show("file:Draft"), "(file draft)");
    assert_eq!(show("path:\"Old notes\""), "(path \"old notes\")");
    assert_eq!(show("content:(a OR b)"), "(content (or a b))");
    assert_eq!(show("tag:#Work"), "(tag work)");
    assert_eq!(show("tag:(#a OR b/c)"), "(tag (or a b/c))");
    assert_eq!(show("line:(mix flour)"), "(line (and mix flour))");
    assert_eq!(show("block:(a -b)"), "(block (and a (not b)))");
    assert_eq!(show("section:x"), "(section x)");
    assert_eq!(show("task:call"), "(task call)");
    assert_eq!(
        show("task-todo:call task-done:\"\""),
        "(and (task-todo call) (task-done \"\"))"
    );
    assert_eq!(show("path:/^Daily/"), "(path /^Daily/)");
    // Operators nest and combine with negation.
    assert_eq!(show("-file:draft x"), "(and (not (file draft)) x)");
    assert_eq!(show("line:(task:x y)"), "(line (and y (task x)))");
    // Case operators change their operand's leaves, then end.
    assert_eq!(show("match-case:Foo bar"), "(and =Foo bar)");
    assert_eq!(
        show("match-case:(Foo ignore-case:Bar \"Baz Q\")"),
        "(and =Foo bar =\"Baz Q\")"
    );
    assert_eq!(show("match-case:file:ReadMe"), "(file =ReadMe)");
    assert_eq!(show("/A+b/ match-case:/A+b/"), "(and /A+b/ =/A+b/)");
    assert_eq!(show(r"/a\/b/"), "/a/b/");
}

#[test]
fn properties_parse_names_and_value_expressions() {
    assert_eq!(show("[status]"), "[status]");
    assert_eq!(show("[ Due date ]"), "[Due date]");
    assert_eq!(show("[status:done]"), "[status: done]");
    assert_eq!(show("[status: in progress]"), "[status: (and in progress)]");
    assert_eq!(
        show("[status:\"in progress\"]"),
        "[status: \"in progress\"]"
    );
    assert_eq!(
        show("[status:(done OR closed)] x"),
        "(and x [status: (or done closed)])"
    );
    assert_eq!(show("[status:/^d/]"), "[status: /^d/]");
    // A ] outside a property is an ordinary character.
    assert_eq!(show("a]"), "a]");
}

#[test]
fn malformed_queries_explain_what_is_wrong_and_where() {
    let e = error("tag:(work");
    assert_eq!(e.message, "Missing ) to close this (");
    assert_eq!(e.column, Some(5));
    assert_eq!(error("(a (b)").column, Some(1));
    let e = error("a)");
    assert!(e.message.starts_with("Unexpected )"), "{e}");
    assert_eq!(e.column, Some(2));
    assert!(error("a ) b").message.starts_with("Unexpected )"));
    assert!(error("(a))").message.starts_with("Unexpected )"));
    assert_eq!(
        error("\"open phrase").message,
        "Missing closing \" for this phrase"
    );
    assert_eq!(error("/ab").message, "Missing closing / for this pattern");
    assert!(error("//").message.starts_with("Empty pattern"));
    for q in ["file:", "file: x", "line:", "(tag:)"] {
        assert!(error(q).message.contains("needs a word"), "{q}");
    }
    assert!(error("file:-x").message.starts_with("Put - before"));
    for q in ["a OR", "OR a", "a OR OR b", "(a OR)", "a OR )"] {
        assert_eq!(error(q).message, "OR needs a term on each side", "{q}");
    }
    assert!(error("-").message.starts_with("Put the term to leave out"));
    assert!(error("a - b")
        .message
        .starts_with("Put the term to leave out"));
    assert_eq!(error("()").message, "Empty ( ); put a term inside");
    assert_eq!(
        error("[status").message,
        "Missing ] to close this [property]"
    );
    assert_eq!(
        error("[status:done").message,
        "Missing ] to close this [property]"
    );
    assert!(error("[]").message.starts_with("Put a property name"));
    assert!(error("[status:]")
        .message
        .starts_with("Put a value after status:"));
    assert!(error("/a(/").message.starts_with("Pattern: Missing )"));
    assert!(error(r"/(\w)\1/").message.contains("Backreferences"));
    assert!(error(&"x".repeat(MAX_QUERY_BYTES + 1))
        .message
        .contains("longer than"));
    assert!(error(&"w ".repeat(MAX_TERMS + 1))
        .message
        .contains("more than"));
    let deep = format!("{}x{}", "(".repeat(40), ")".repeat(40));
    assert_eq!(error(&deep).message, "Parentheses are nested too deeply");
}

// ------------------------------------------------------------- evaluation

#[test]
fn plain_words_must_all_appear_in_title_path_or_text() {
    let notes = notebook();
    assert_eq!(set("cinnamon", &notes), these(&[APPLE]));
    // Inside words, ignoring case.
    assert_eq!(set("PEAR", &notes), these(&[PEAR, JOURNAL]));
    // Path matches count too.
    assert_eq!(set("recipes", &notes), these(&[APPLE, PEAR]));
    // Every word, each anywhere.
    assert_eq!(set("apple pie", &notes), these(&[APPLE, JOURNAL]));
    assert_eq!(set("recipes cinnamon", &notes), these(&[APPLE]));
    assert!(set("cinnamon almond", &notes).is_empty());
    // The note named by the words comes first.
    assert_eq!(paths("apple pie", &notes)[0], APPLE);
}

#[test]
fn phrases_need_the_words_together_in_order() {
    let notes = notebook();
    assert_eq!(set("\"apple trees\"", &notes), these(&[GARDEN]));
    assert!(set("\"trees apple\"", &notes).is_empty());
    assert_eq!(set("\"apple pie\"", &notes), these(&[APPLE, JOURNAL]));
}

#[test]
fn or_and_negation_combine_with_precedence() {
    let notes = notebook();
    assert_eq!(set("cinnamon OR almond", &notes), these(&[APPLE, PEAR]));
    // (spade rake) OR cinnamon
    assert_eq!(
        set("spade rake OR cinnamon", &notes),
        these(&[APPLE, GARDEN])
    );
    // spade (rake OR cinnamon)
    assert_eq!(set("spade (rake OR cinnamon)", &notes), these(&[GARDEN]));
    assert_eq!(set("apple -pie", &notes), these(&[GARDEN]));
    assert!(set("apple -(pie OR trees)", &notes).is_empty());
    assert_eq!(set("-apple -pear", &notes), these(&[ARCHIVE]));
    assert_eq!(
        set("-(apple OR pear) OR almond", &notes),
        these(&[ARCHIVE, PEAR])
    );
}

#[test]
fn file_path_and_content_look_only_where_they_say() {
    let notes = notebook();
    assert_eq!(set("file:tart", &notes), these(&[PEAR]));
    assert!(set("file:recipes", &notes).is_empty());
    assert_eq!(set("path:recipes", &notes), these(&[APPLE, PEAR]));
    assert_eq!(set("file:\".md\"", &notes).len(), 5);
    assert!(set("content:recipes", &notes).is_empty());
    assert_eq!(set("content:monday", &notes), these(&[JOURNAL]));
    assert_eq!(
        set("path:/^projects\\//", &notes),
        these(&[ARCHIVE, GARDEN])
    );
    assert_eq!(
        set("-path:projects -path:recipes", &notes),
        these(&[JOURNAL])
    );
}

#[test]
fn tags_match_case_insensitively_and_parents_match_nested_tags() {
    let notes = notebook();
    assert_eq!(set("tag:#garden", &notes), these(&[GARDEN]));
    assert_eq!(set("tag:garden/VEG", &notes), these(&[GARDEN]));
    assert_eq!(set("tag:#garden/herbs", &notes), these(&[GARDEN]));
    assert_eq!(set("tag:#project", &notes), these(&[ARCHIVE, GARDEN]));
    assert_eq!(set("tag:#IDEA", &notes), these(&[GARDEN]));
    // A tag is a whole name: no partial words, no tags in code.
    assert!(set("tag:#gard", &notes).is_empty());
    assert!(set("tag:#fake", &notes).is_empty());
    assert!(set("tag:#herbs", &notes).is_empty());
    assert_eq!(set("tag:(#idea OR #nothing)", &notes), these(&[GARDEN]));
    assert_eq!(set("tag:/^gar/", &notes), these(&[GARDEN]));
    assert_eq!(set("match-case:tag:Idea", &notes), these(&[GARDEN]));
    assert!(set("match-case:tag:idea", &notes).is_empty());
    // Inline tags highlight where they are written.
    let o = outcome("tag:#garden", &notes, &Limits::default()).unwrap();
    let s = &o.hits[0].snippets[0];
    assert_eq!(&s.text[s.ranges[0].clone()], "#garden/herbs");
}

#[test]
fn line_block_and_section_keep_terms_together() {
    let notes = notebook();
    assert_eq!(set("line:(apple pie)", &notes), these(&[APPLE, JOURNAL]));
    assert_eq!(set("line:(baker pie)", &notes), these(&[JOURNAL]));
    assert!(set("line:(cinnamon warm)", &notes).is_empty());
    assert_eq!(set("line:(cinnamon -warm)", &notes), these(&[APPLE]));
    assert_eq!(
        set("line:(cinnamon OR almond)", &notes),
        these(&[APPLE, PEAR])
    );
    // A paragraph spans lines; a heading and its paragraph do not.
    assert_eq!(set("block:(cinnamon warm)", &notes), these(&[APPLE]));
    assert!(set("block:(pie cinnamon)", &notes).is_empty());
    assert!(set("block:(spade basil)", &notes).is_empty());
    // Every list item is its own block, nested ones too; an indented line
    // that is not an item continues the item above it.
    assert!(set("block:(baker pears)", &notes).is_empty());
    assert!(set("block:(report nested)", &notes).is_empty());
    let list = vec![note(
        "List.md",
        "- item one\n  more about it\n- item two\n\n```\nfence one\n\nfence two\n```\n",
    )];
    assert_eq!(set("block:(one more)", &list), ["List.md"]);
    assert!(set("block:(more two)", &list).is_empty());
    // A fenced code block is one block, blank lines and all.
    assert_eq!(
        set("block:(\"fence one\" \"fence two\")", &list),
        ["List.md"]
    );
    // Sections run heading to heading; the text before the first heading
    // (front matter included) is one too.
    assert_eq!(set("section:(spade rake)", &notes), these(&[GARDEN]));
    assert!(set("section:(spade basil)", &notes).is_empty());
    assert_eq!(set("section:(tools spade)", &notes), these(&[GARDEN]));
    assert_eq!(set("section:(garden spring)", &notes), these(&[GARDEN]));
    // A heading inside a code fence does not start a section.
    assert_eq!(
        set("section:(archive \"not a heading\")", &notes),
        these(&[ARCHIVE])
    );
    // Units nest: a line inside a section.
    assert_eq!(
        set("section:(tools line:(spade rake))", &notes),
        these(&[GARDEN])
    );
    assert!(set("section:(tools line:(spade basil))", &notes).is_empty());
}

#[test]
fn tasks_search_checklist_text_by_state() {
    let notes = notebook();
    assert_eq!(set("task:pears", &notes), these(&[JOURNAL]));
    assert!(set("task-todo:pears", &notes).is_empty());
    assert_eq!(set("task-done:pears", &notes), these(&[JOURNAL]));
    assert_eq!(
        set("task-todo:(report OR baker)", &notes),
        these(&[JOURNAL])
    );
    // Only the item's text: not the [x] marker, not items in code.
    assert!(set("task:x", &notes).is_empty());
    assert!(set("task:\"not a task\"", &notes).is_empty());
    assert_eq!(set("task-todo:\"\"", &notes), these(&[JOURNAL]));
    let o = outcome("task-todo:call", &notes, &Limits::default()).unwrap();
    let s = &o.hits[0].snippets[0];
    assert_eq!(s.line, 3);
    assert_eq!(s.text, "- [ ] call the baker about apple pie");
    assert_eq!(&s.text[s.ranges[0].clone()], "call");
}

#[test]
fn properties_match_names_and_values_from_front_matter() {
    let notes = notebook();
    assert_eq!(set("[status]", &notes), these(&[ARCHIVE, GARDEN]));
    assert_eq!(set("[STATUS]", &notes), these(&[ARCHIVE, GARDEN]));
    assert_eq!(set("[status:done]", &notes), these(&[ARCHIVE]));
    assert_eq!(set("[status:ACTIVE]", &notes), these(&[GARDEN]));
    // Quotes and comments are not part of the value.
    assert_eq!(set("[priority:high]", &notes), these(&[GARDEN]));
    assert!(set("[priority:urgent]", &notes).is_empty());
    // Inline and block lists give one value per item.
    assert_eq!(set("[aliases:attic]", &notes), these(&[ARCHIVE]));
    assert_eq!(set("[tags:garden/veg]", &notes), these(&[GARDEN]));
    assert_eq!(
        set("[status:(done OR active)]", &notes),
        these(&[ARCHIVE, GARDEN])
    );
    assert_eq!(set("[status:-done]", &notes), these(&[GARDEN]));
    assert_eq!(set("[status:/^act/]", &notes), these(&[GARDEN]));
    assert!(set("[missing]", &notes).is_empty());
    assert!(set("match-case:[status:Done]", &notes).is_empty());
    assert_eq!(set("-[status] apple", &notes), these(&[APPLE, JOURNAL]));
    // The property's name is highlighted in the front matter.
    let o = outcome("[status:done]", &notes, &Limits::default()).unwrap();
    let s = &o.hits[0].snippets[0];
    assert_eq!((s.line, &s.text[s.ranges[0].clone()]), (2, "status"));
}

#[test]
fn case_options_apply_to_their_operand_only() {
    let notes = notebook();
    assert_eq!(set("match-case:Basil", &notes), these(&[GARDEN]));
    assert!(set("match-case:basil", &notes).is_empty());
    assert_eq!(set("basil", &notes), these(&[GARDEN]));
    assert_eq!(set("ignore-case:BASIL", &notes), these(&[GARDEN]));
    assert!(set("match-case:(Basil MINT)", &notes).is_empty());
    assert_eq!(set("match-case:Basil MINT", &notes), these(&[GARDEN]));
    assert_eq!(
        set("match-case:(Basil ignore-case:MINT)", &notes),
        these(&[GARDEN])
    );
    assert_eq!(
        set("match-case:\"Write report\"", &notes),
        these(&[JOURNAL])
    );
    assert!(set("match-case:\"write report\"", &notes).is_empty());
    assert_eq!(
        set("match-case:path:Recipes", &notes),
        these(&[APPLE, PEAR])
    );
    assert!(set("match-case:path:recipes", &notes).is_empty());
}

#[test]
fn patterns_search_lines_titles_and_paths() {
    let notes = notebook();
    assert_eq!(
        set("/appl(e|ied)/", &notes),
        these(&[APPLE, GARDEN, JOURNAL])
    );
    assert_eq!(set(r"/^- \[x\]/", &notes), these(&[JOURNAL]));
    assert_eq!(set(r"/\d{4}-\d\d-\d\d/", &notes), these(&[JOURNAL]));
    assert_eq!(set(r"/rake\.$/", &notes), these(&[GARDEN]));
    assert_eq!(set("match-case:/^Spade/", &notes), these(&[GARDEN]));
    assert!(set("match-case:/^spade/", &notes).is_empty());
    assert_eq!(set("/^SPADE/", &notes), these(&[GARDEN]));
    assert_eq!(set("/[A-Z]asil/", &notes), these(&[GARDEN]));
    assert_eq!(set("line:(/^serve/ warm)", &notes), these(&[APPLE]));
    let o = outcome(r"/\bpears?\b/", &notes, &Limits::default()).unwrap();
    let journal = o.hits.iter().find(|h| h.note.path == JOURNAL).unwrap();
    let s = &journal.snippets[0];
    assert_eq!(&s.text[s.ranges[0].clone()], "pears");
}

#[test]
fn snippets_show_up_to_three_lines_with_exact_highlights() {
    let notes = vec![note(
        "Long.md",
        "# Long\n\nalpha one\nbeta\nalpha two alpha\n\n  alpha three\nalpha four\n",
    )];
    let o = outcome("alpha", &notes, &Limits::default()).unwrap();
    let hit = &o.hits[0];
    assert_eq!(hit.count, 5);
    assert_eq!(hit.snippets.len(), 3);
    let lines: Vec<_> = hit
        .snippets
        .iter()
        .map(|s| (s.line, s.text.as_str()))
        .collect();
    assert_eq!(
        lines,
        [(3, "alpha one"), (5, "alpha two alpha"), (7, "alpha three")]
    );
    for s in &hit.snippets {
        for r in &s.ranges {
            assert_eq!(&s.text[r.clone()], "alpha");
        }
    }
    assert_eq!(hit.snippets[1].ranges.len(), 2);
    // A long line is cut around its first match, with ellipses.
    let long = format!("{} needle {}", "word ".repeat(80), "tail ".repeat(80));
    let notes = vec![note("Wide.md", &long)];
    let o = outcome("needle", &notes, &Limits::default()).unwrap();
    let s = &o.hits[0].snippets[0];
    assert!(
        s.text.starts_with('…') && s.text.ends_with('…'),
        "{}",
        s.text
    );
    assert!(s.text.chars().count() <= 162);
    assert_eq!(&s.text[s.ranges[0].clone()], "needle");
}

#[test]
fn highlights_map_back_through_characters_that_change_length_when_lowercased() {
    // U+023A (2 bytes) lowercases to U+2C65 (3 bytes); İ becomes two chars.
    let text = "# T\n\nȺȺ İx Foo bar ÄRGER";
    let notes = vec![note("U.md", text)];
    for (q, want) in [
        ("foo", "Foo"),
        ("ärger", "ÄRGER"),
        ("ⱥⱥ", "ȺȺ"),
        ("/fo+/", "Foo"),
    ] {
        let o = outcome(q, &notes, &Limits::default()).unwrap();
        let s = &o.hits[0].snippets[0];
        assert_eq!(&s.text[s.ranges[0].clone()], want, "{q}");
    }
    assert_eq!(set("match-case:ÄRGER", &notes), ["U.md"]);
    assert!(set("match-case:ärger", &notes).is_empty());
}

#[test]
fn results_stop_at_the_note_limit_but_keep_notes_named_by_the_query() {
    let mut notes: Vec<_> = (0..30)
        .map(|i| note(&format!("a{i:02}.md"), "# Note\n\nshared word\n"))
        .collect();
    notes.push(note("zz.md", "# Shared\n\nnothing else\n"));
    let limits = Limits {
        max_notes: 10,
        ..Limits::default()
    };
    let o = outcome("shared", &notes, &limits).unwrap();
    assert_eq!(o.hits.len(), 10);
    assert!(o.more);
    assert_eq!(o.hits[0].note.path, "zz.md");
    assert!(o.hits[0].name_match);
    // Exactly at the limit is not "more".
    let o = outcome("shared", &notes[..10], &limits).unwrap();
    assert!(!o.more && o.hits.len() == 10);
    // More matches rank higher among equals.
    let notes = vec![
        note("a.md", "# A\n\nkiwi\n"),
        note("b.md", "# B\n\nkiwi kiwi kiwi\n"),
    ];
    assert_eq!(paths("kiwi", &notes), ["b.md", "a.md"]);
}

#[test]
fn the_corpus_reuses_unchanged_notes_and_relowers_changed_ones() {
    let mut notes = notebook();
    let mut corpus = Corpus::new(&notes);
    let before: Vec<_> = corpus.docs.iter().map(Arc::clone).collect();
    corpus.sync(&notes);
    assert!(before
        .iter()
        .zip(&corpus.docs)
        .all(|(a, b)| Arc::ptr_eq(a, b)));
    let i = notes.iter().position(|n| n.path == PEAR).unwrap();
    notes[i] = note(PEAR, "# Pear tart\n\nNow with QUINCE.\n");
    corpus.sync(&notes);
    for (k, (a, b)) in before.iter().zip(&corpus.docs).enumerate() {
        assert_eq!(Arc::ptr_eq(a, b), k != i);
    }
    let q = Query::parse("quince").unwrap();
    let o = search(&q, &notes, &corpus, &Limits::default()).unwrap();
    assert_eq!(o.hits.len(), 1);
    // A stale corpus is never trusted.
    let o = search(&q, &notes, &Corpus::default(), &Limits::default()).unwrap();
    assert_eq!(o.hits.len(), 1);
}

#[test]
fn pathological_patterns_hit_the_budget_instead_of_hanging() {
    // Each line holds what the pattern needs (so quick checks pass) but
    // not in a matching order.
    for (q, line) in [
        ("/(a+)+b/", "!b"),
        ("/(a|aa)*c/", "!c"),
        ("/(a*)*b/", "!b"),
        (r"/(\w+\s?)+$/", "!"),
    ] {
        let text = format!("# A\n\n{}{line}\n", "a".repeat(40));
        let notes = vec![note("A.md", &text)];
        let started = std::time::Instant::now();
        let e = outcome(q, &notes, &Limits::default()).unwrap_err();
        assert!(e.message.contains("too much backtracking"), "{q}: {e}");
        assert!(
            started.elapsed() < std::time::Duration::from_secs(20),
            "{q}"
        );
    }
    // A cheap pattern over many notes spends the total budget and stops
    // early with partial results instead.
    let notes: Vec<_> = (0..50)
        .map(|i| {
            let name: String = [b'a' + (i / 26) as u8, b'a' + (i % 26) as u8]
                .iter()
                .map(|b| *b as char)
                .collect();
            note(
                &format!("{name}.md"),
                &format!("# N\n\n{}\n", "xy ".repeat(200)),
            )
        })
        .collect();
    let limits = Limits {
        budget: Budget {
            remaining: 5_000,
            per_attempt: 1_000,
        },
        ..Limits::default()
    };
    let o = outcome(r"/\w\d/", &notes, &limits).unwrap();
    assert!(o.stopped_early);
    assert!(o.hits.is_empty());
}

#[test]
fn searching_on_several_threads_gives_the_same_results() {
    let mut rng = Rng(7);
    let words = ["alpha", "beta", "Gamma", "delta", "pie", "apple"];
    let notes: Vec<_> = (0..700)
        .map(|i| {
            let mut text = format!("# N{i} {}\n\n", rng.pick(&words));
            for _ in 0..12 {
                text.push_str(rng.pick(&words));
                text.push(if rng.next() % 4 == 0 { '\n' } else { ' ' });
            }
            note(&format!("{}/n{i:03}.md", rng.pick(&words)), &text)
        })
        .collect();
    let corpus = Corpus::new(&notes);
    let one = Limits {
        max_notes: 120,
        parallel_from: usize::MAX,
        ..Limits::default()
    };
    let many = Limits {
        parallel_from: 0,
        ..one.clone()
    };
    for q in [
        "alpha",
        "gamma pie",
        "line:(apple pie)",
        "/^del/",
        "-beta",
        "zzz",
        "tag:x",
    ] {
        let query = Query::parse(q).unwrap();
        let a = search(&query, &notes, &corpus, &one).unwrap();
        let b = search(&query, &notes, &corpus, &many).unwrap();
        let summary = |o: &Outcome| {
            o.hits
                .iter()
                .map(|h| (h.note.path.clone(), h.count, h.snippets.clone()))
                .collect::<Vec<_>>()
        };
        assert_eq!(summary(&a), summary(&b), "{q}");
        assert_eq!((a.more, a.stopped_early), (b.more, b.stopped_early), "{q}");
    }
    let e = search(
        &Query::parse("/(a|aa)*c/").unwrap(),
        &[note("x.md", &format!("{}!c", "a".repeat(40)))],
        &Corpus::default(),
        &many,
    )
    .unwrap_err();
    assert!(e.message.contains("too much backtracking"));
}

// ---------------------------------------------- generated notes vs naive

/// A tiny deterministic generator (xorshift).
struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn pick<'a>(&mut self, items: &[&'a str]) -> &'a str {
        items[(self.next() % items.len() as u64) as usize]
    }
}

#[test]
fn plain_terms_agree_with_a_naive_substring_search_on_generated_notes() {
    const WORDS: &[&str] = &[
        "apple",
        "Apples",
        "pear",
        "PEAR",
        "baking",
        "bake",
        "café",
        "Café",
        "über",
        "ÜBER",
        "straße",
        "naïve",
        "note",
        "notebook",
        "an",
        "a",
        "the",
        "x",
        "xx",
        "tag",
        "#tag",
        "line-break",
        "e-mail",
        "100%",
        "日本",
        "語",
    ];
    let mut rng = Rng(0x5eed_1234_abcd);
    let mut notes = Vec::new();
    for i in 0..300 {
        let mut text = String::new();
        for line in 0..(rng.next() % 8) {
            for _ in 0..(rng.next() % 9) {
                text.push_str(rng.pick(WORDS));
                text.push(if rng.next() % 5 == 0 { '\t' } else { ' ' });
            }
            text.push_str(if line % 3 == 2 { "\n\n" } else { "\n" });
        }
        let folder = rng.pick(&["Notes", "Food", "Archive/Old"]);
        notes.push(note(
            &format!("{folder}/n{i:03} {}.md", rng.pick(WORDS)),
            &text,
        ));
    }
    notes.sort_by(|a, b| a.path.cmp(&b.path));
    let corpus = Corpus::new(&notes);
    let limits = Limits {
        max_notes: 10_000,
        max_matches: 100_000,
        ..Limits::default()
    };
    let lower = |s: &str| s.to_lowercase();
    let mut queries: Vec<String> = WORDS.iter().map(|w| w.to_string()).collect();
    for _ in 0..80 {
        // Random substrings of the vocabulary, in random case.
        let w: Vec<char> = rng.pick(WORDS).chars().collect();
        let a = (rng.next() % w.len() as u64) as usize;
        let b = a + 1 + (rng.next() % (w.len() - a) as u64) as usize;
        let s: String = w[a..b].iter().collect();
        queries.push(if rng.next() % 2 == 0 {
            s.to_uppercase()
        } else {
            s
        });
    }
    for _ in 0..40 {
        queries.push(format!("{} {}", rng.pick(WORDS), rng.pick(WORDS)));
    }
    for q in &queries {
        let query = Query::parse(q).unwrap();
        assert!(query.is_plain(), "{q}");
        let words: Vec<String> = q.split_whitespace().map(lower).collect();
        let found = search(&query, &notes, &corpus, &limits).unwrap();
        let mut got: Vec<&str> = found.hits.iter().map(|h| h.note.path.as_str()).collect();
        got.sort();
        let naive: Vec<&str> = notes
            .iter()
            .filter(|n| {
                let hay = [lower(&n.title), lower(&n.path), lower(&n.text)];
                words
                    .iter()
                    .all(|w| hay.iter().any(|h| h.contains(w.as_str())))
            })
            .map(|n| n.path.as_str())
            .collect();
        assert_eq!(got, naive, "query {q:?}");
        if words.len() == 1 {
            for hit in &found.hits {
                let expected = lower(&hit.note.text).matches(words[0].as_str()).count();
                assert_eq!(hit.count, expected, "{q:?} in {}", hit.note.path);
                for s in &hit.snippets {
                    for r in &s.ranges {
                        assert_eq!(lower(&s.text[r.clone()]), words[0], "{q:?}");
                    }
                }
            }
        }
    }
}

// ------------------------------------------------------------ the regex

fn find(pattern: &str, hay: &str) -> Option<(usize, usize)> {
    let re = Regex::new(pattern, false).unwrap_or_else(|e| panic!("{pattern}: {e}"));
    re.find_at(hay, 0, &mut Budget::default())
        .unwrap()
        .map(|m| (m.start, m.end))
}
fn found<'h>(pattern: &str, hay: &'h str) -> Option<&'h str> {
    find(pattern, hay).map(|(a, b)| &hay[a..b])
}
fn folded<'h>(pattern: &str, hay: &'h str) -> Option<&'h str> {
    let re = Regex::new(pattern, true).unwrap();
    re.find_at(hay, 0, &mut Budget::default())
        .unwrap()
        .map(|m| &hay[m])
}

#[test]
fn regex_literals_dot_classes_and_shorthands() {
    assert_eq!(found("cat", "concatenate"), Some("cat"));
    assert_eq!(found("c.t", "a cot"), Some("cot"));
    assert_eq!(found("c.t", "ct"), None);
    assert_eq!(found("[bc]at", "a bat"), Some("bat"));
    assert_eq!(found("[a-c]+", "xxabcabd"), Some("abcab"));
    assert_eq!(found("[^a-z ]+", "abc DEF ghi"), Some("DEF"));
    assert_eq!(found("[]x]+", "a]x]b"), Some("]x]"));
    assert_eq!(found("[a-]+", "z-a-"), Some("-a-"));
    assert_eq!(found(r"\d+", "abc 2026 x"), Some("2026"));
    assert_eq!(found(r"\D+", "12ab34"), Some("ab"));
    assert_eq!(found(r"\w+", "  héllo_1 !"), Some("héllo_1"));
    assert_eq!(found(r"\W+", "ab, cd"), Some(", "));
    assert_eq!(found(r"\s+", "a \t b"), Some(" \t "));
    assert_eq!(found(r"\S+", "  ab "), Some("ab"));
    assert_eq!(found(r"[\d.]+", "v1.25b"), Some("1.25"));
    assert_eq!(found(r"[^\d]+", "12ab3"), Some("ab"));
    assert_eq!(found(r"a\.b", "axb a.b"), Some("a.b"));
    assert_eq!(found(r"\(x\)", "f(x)"), Some("(x)"));
    assert_eq!(found(r"\[\]", "a[]"), Some("[]"));
    assert_eq!(found("日本", "ここは日本です"), Some("日本"));
    assert_eq!(found("a{", "a{b"), Some("a{"));
    assert_eq!(found("x{1,2", "x{1,2"), Some("x{1,2"));
}

#[test]
fn regex_anchors_boundaries_and_alternation() {
    assert_eq!(find("^ab", "abab"), Some((0, 2)));
    assert_eq!(find("^b", "ab"), None);
    assert_eq!(find("b$", "abab"), Some((3, 4)));
    assert_eq!(find("^$", ""), Some((0, 0)));
    assert_eq!(find("^(a|b)c", "bc"), Some((0, 2)));
    assert_eq!(find(r"\bcat\b", "concat cat"), Some((7, 10)));
    assert_eq!(find(r"\Bcat", "cat concat"), Some((7, 10)));
    // Leftmost first: earlier alternatives win at the same start.
    assert_eq!(found("a|ab", "ab"), Some("a"));
    assert_eq!(found("ab|a", "ab"), Some("ab"));
    assert_eq!(found("x|y|z", "--z--y"), Some("z"));
    assert_eq!(found("(cat|dog)s?", "hotdogs"), Some("dogs"));
    assert_eq!(found("(?:ab)+", "ababx"), Some("abab"));
    assert_eq!(found("a(|b)c", "ac abc"), Some("ac"));
}

#[test]
fn regex_quantifiers_are_greedy_unless_lazy() {
    assert_eq!(found("a*", "aaa"), Some("aaa"));
    assert_eq!(found("a+", "baaab"), Some("aaa"));
    assert_eq!(found("a+?", "aaa"), Some("a"));
    assert_eq!(found("a*?b", "aaab"), Some("aaab"));
    assert_eq!(found("<.+>", "<a><b>"), Some("<a><b>"));
    assert_eq!(found("<.+?>", "<a><b>"), Some("<a>"));
    assert_eq!(found("colou?r", "colour color"), Some("colour"));
    assert_eq!(found("ab??", "ab"), Some("a"));
    assert_eq!(found("a{2}", "aaaa"), Some("aa"));
    assert_eq!(found("a{2,3}", "aaaa"), Some("aaa"));
    assert_eq!(found("a{2,3}?", "aaaa"), Some("aa"));
    assert_eq!(found("a{2,}", "aaaaa"), Some("aaaaa"));
    assert_eq!(found("a{0,1}b", "ab"), Some("ab"));
    assert_eq!(found("(ab){2}", "abab ab"), Some("abab"));
    assert_eq!(found(r"\d{4}-\d{2}", "on 2026-11-17"), Some("2026-11"));
    assert_eq!(found("x*", "abc"), Some(""));
    // Repetition of something that can be empty still terminates.
    assert_eq!(found("(a|)*b", "aab"), Some("aab"));
    assert_eq!(found("(a*)*b", "aab"), Some("aab"));
    assert_eq!(found("(a*)+$", "aa"), Some("aa"));
    assert_eq!(found("(x?)*y", "y"), Some("y"));
    assert_eq!(found("(a*)*", "b"), Some(""));
}

#[test]
fn regex_ignoring_case_folds_literals_and_classes() {
    assert_eq!(folded("cafÉ", "un café"), Some("café"));
    assert_eq!(folded("[A-Z]+", "abc1"), Some("abc"));
    assert_eq!(folded("[^A-Z]+", "abc1"), Some("1"));
    assert_eq!(folded("[^a-z]+", "abc1"), Some("1"));
    assert_eq!(folded("Ä", "ä"), Some("ä"));
    assert_eq!(folded("[À-Ö]+", "xàéöx"), Some("àéö"));
    assert_eq!(folded("[^À-Ö]+", "àxyö"), Some("xy"));
    assert_eq!(folded(r"[A-C\d]+", "zab1cz"), Some("ab1c"));
    let re = Regex::new("Foo", true).unwrap();
    assert_eq!(re.required(), Some("foo"));
}

#[test]
fn regex_matching_continues_from_a_position_and_skips_ahead() {
    let re = Regex::new(r"foo\d", false).unwrap();
    let mut budget = Budget::default();
    assert_eq!(re.find_at("foo foo2 foo3", 0, &mut budget), Ok(Some(4..8)));
    assert_eq!(re.find_at("foo foo2 foo3", 8, &mut budget), Ok(Some(9..13)));
    assert_eq!(re.find_at("foo foo2", 8, &mut budget), Ok(None));
    let re = Regex::new(r"ab(c|d)ef", false).unwrap();
    assert!(re.required().is_some_and(|r| r == "ab" || r == "ef"));
    assert!(Regex::new("a|b", false).unwrap().required().is_none());
    assert!(Regex::new("x*", false).unwrap().matches_empty());
    // Multi-byte text: matches land on character boundaries.
    let re = Regex::new("é.", false).unwrap();
    assert_eq!(re.find_at("aé日é", 0, &mut budget), Ok(Some(1..6)));
}

#[test]
fn regex_rejects_what_it_does_not_support() {
    let err = |p: &str| Regex::new(p, false).unwrap_err();
    assert!(err("a**").contains("Two quantifiers"));
    assert!(err("a{2}{3}").contains("Two quantifiers"));
    assert!(err("*a").contains("Nothing to repeat"));
    assert!(err("^*").contains("Nothing to repeat"));
    assert!(err("[z-a]").contains("backwards"));
    assert!(err("[abc").contains("Missing ]"));
    assert!(err("(ab").contains("Missing )"));
    assert!(err("ab)").contains("Unmatched )"));
    assert!(err("(?=x)").contains("not supported"));
    assert!(err("(?<n>x)").contains("not supported"));
    assert!(err(r"\p{L}").contains("not a supported escape"));
    assert!(err(r"\x41").contains("not a supported escape"));
    assert!(err(r"(a)\1").contains("Backreferences"));
    assert!(err("a{3,2}").contains("fewer times"));
    assert!(err("a{1001}").contains("above"));
    assert!(err(r"a\").contains("lone"));
    assert!(err("(a{1,1000}){1,1000}").contains("too complex"));
    assert!(err(&"(".repeat(70)).contains("nested too deeply"));
    assert!(err(&"a".repeat(1001)).contains("longer than"));
}

#[test]
fn regex_budget_stops_exponential_backtracking() {
    let hay = "a".repeat(30);
    for p in ["(a+)+b", "(a|a)*b", "(a|aa)+c", "((a*)*)*b", "(.*.*)*x"] {
        let re = Regex::new(p, false).unwrap();
        let mut budget = Budget::default();
        let started = std::time::Instant::now();
        assert_eq!(
            re.find_at(&hay, 0, &mut budget),
            Err(Stop::TooComplex),
            "{p}"
        );
        assert!(started.elapsed() < std::time::Duration::from_secs(20));
    }
    // The same patterns are fine on short text.
    let re = Regex::new("(a+)+b", false).unwrap();
    assert_eq!(
        re.find_at("aaab", 0, &mut Budget::default()),
        Ok(Some(0..4))
    );
    // A spent total budget is reported as exhaustion, not complexity.
    let mut budget = Budget {
        remaining: 10,
        per_attempt: 1_000,
    };
    let re = Regex::new("z", false).unwrap();
    let re_any = Regex::new(".z", false).unwrap();
    assert_eq!(re.find_at("aaaa", 0, &mut budget), Ok(None));
    assert_eq!(
        re_any.find_at(&"a".repeat(100), 0, &mut budget),
        Err(Stop::Exhausted)
    );
}

#[test]
fn find_matches_str_find_on_mixed_text() {
    let hay = "Ünïcode tëxt: the quick brown fox, the lazy dog; 日本語のテキスト the end";
    for needle in [
        "the",
        "t",
        "ëxt",
        "日本",
        "テキスト",
        "the end",
        "q",
        "zz",
        "",
        "dog;",
    ] {
        let mut from = 0;
        let mut ours = Vec::new();
        while let Some(p) = super::find(hay, needle, from) {
            ours.push(p);
            if needle.is_empty() {
                break;
            }
            from = p + needle.len();
        }
        let std: Vec<_> = if needle.is_empty() {
            vec![0]
        } else {
            hay.match_indices(needle).map(|(i, _)| i).collect()
        };
        assert_eq!(ours, std, "{needle:?}");
    }
}

/// Compare the old search path with the query engine at 10,000 notes.
/// Run with:
/// `cargo test --release --lib query::tests::bench -- --ignored --nocapture`
#[test]
#[ignore = "opt-in timing comparison; run in release with --ignored --nocapture"]
fn bench_plain_word_search_against_the_previous_search_at_10k_notes() {
    use std::time::Instant;
    const WORDS: &[&str] = &[
        "garden", "Planning", "notes", "meeting", "Rust", "query", "budget", "travel", "recipe",
        "idea", "draft", "review", "project", "weekly", "summary", "Reading", "list", "book",
        "chapter", "research", "method", "evidence", "link", "graph", "paper", "the", "and",
        "with", "for", "from",
    ];
    let mut rng = Rng(42);
    let mut notes = Vec::new();
    for i in 0..10_000 {
        let mut text = format!("# Note {i} {}\n\n", rng.pick(WORDS));
        for line in 0..30 {
            for _ in 0..10 {
                text.push_str(rng.pick(WORDS));
                text.push(' ');
            }
            text.push_str(if line % 4 == 3 { "\n\n" } else { "\n" });
        }
        notes.push(Note::new(
            format!("id{i}"),
            format!("{}/note {i}.md", rng.pick(WORDS)),
            text,
        ));
    }
    let snapshot = crate::Snapshot::new(notes);
    let bytes: usize = snapshot.notes.iter().map(|n| n.text.len()).sum();
    println!(
        "{} notes, {:.1} MB of text",
        snapshot.notes.len(),
        bytes as f64 / 1e6
    );
    let started = Instant::now();
    let mut corpus = Corpus::new(&snapshot.notes);
    println!("cold corpus build: {:?}", started.elapsed());
    let started = Instant::now();
    corpus.sync(&snapshot.notes);
    println!("unchanged sync: {:?}", started.elapsed());
    let old = |q: &str| {
        // The search dialog's previous code path.
        let lower = q.to_lowercase();
        let mut rows: Vec<String> = snapshot
            .notes
            .iter()
            .filter(|n| {
                n.title.to_lowercase().contains(&lower) || n.path.to_lowercase().contains(&lower)
            })
            .take(20)
            .map(|n| n.id.clone())
            .collect();
        if let Ok(hits) = snapshot.search(q, 40) {
            rows.extend(hits.into_iter().map(|h| h.citation.note_id));
        }
        rows.len()
    };
    let limits = Limits::default();
    let median = |f: &dyn Fn() -> usize| {
        let mut times: Vec<_> = (0..7)
            .map(|_| {
                let t = Instant::now();
                std::hint::black_box(f());
                t.elapsed()
            })
            .collect();
        times.sort();
        times[3]
    };
    for q in [
        "garden",
        "evidence",
        "zebra",
        "Rust",
        "chapter",
        "ning",
        "meeting notes",
    ] {
        let parsed = Query::parse(q).unwrap();
        let new = || {
            search(&parsed, &snapshot.notes, &corpus, &limits)
                .unwrap()
                .hits
                .len()
        };
        println!(
            "{q:>14}: previous {:>10.2?}  query engine {:>10.2?}  ({} hits)",
            median(&|| old(q)),
            median(&new),
            new()
        );
    }
    for q in [
        "line:(garden notes)",
        "tag:#x",
        "/gar.en/",
        "task-todo:x",
        "section:(rust idea)",
        "[status:x]",
        "/zz+y/",
        r"/\d{5}/",
        r"/[A-Z]{2}\d/",
        r"/\bre\w+ing\b/",
    ] {
        let parsed = Query::parse(q).unwrap();
        let new = || {
            search(&parsed, &snapshot.notes, &corpus, &limits)
                .unwrap()
                .hits
                .len()
        };
        println!("{q:>20}: {:>10.2?} ({} hits)", median(&new), new());
    }
}
