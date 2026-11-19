//! Live Preview widgets (preview slice): what is found in a note, which
//! parts show their Markdown at a caret, how the layout keeps their room
//! with every byte in place, and the edits widgets make.
use super::*;

const NOTE: &str = "---\ntitle: Trip\ntags: [a, b]\n---\n# Plan\n\
![[map.png|300]]\n\
![A view](img/view%20one.jpg \"Title\")\n\
![[Packing]]\n\
![[Packing#Clothes]]\n\
![[Packing#^list]]\n\
![[trips.base]]\n\
![[board.canvas]]\n\
\n\
| Day | Miles | Notes |\n\
| :-- | --: | :-: |\n\
| 1 | 12 | **long** |\n\
| 2 |  | [[Camp\\|camp]] |\n\
\n\
$$\n\\frac{a}{b}\n$$\n\
$$x^2$$\n\
\n\
> [!tip] Remember\n\
> Water first.\n\
\n\
- [ ] Book the train\n\
  * [x] Pack $x+1$ bags\n\
1. [X] Done too\n\
\n\
---\n\
Text\n\
---\n\
```\n![[inside.png]]\n| a | b |\n| - | - |\n$$y$$\n- [ ] not a task\n---\n```\n\
Costs $5 and $10, but $a^2$ is math and `$b$` is code.\n";

fn kinds(s: &Structure) -> Vec<String> {
    s.blocks
        .iter()
        .map(|b| match &b.kind {
            Kind::Picture { target, wiki, .. } => format!("picture {target} {wiki}"),
            Kind::Embed(d) => format!("embed {d}"),
            Kind::Table(t) => format!("table {}x{}", t.rows.len(), t.align.len()),
            Kind::Math(tex) => format!("math {tex}"),
            Kind::Properties => "properties".into(),
            // Toolbar slice.
            Kind::Aligned => "aligned".into(),
            Kind::Diagram(source) => format!("diagram {}", source.len()),
        })
        .collect()
}

#[test]
fn widget_blocks_and_marks_are_found_outside_code() {
    let s = scan(NOTE);
    assert_eq!(
        kinds(&s),
        [
            "properties",
            "picture map.png true",
            "picture img/view%20one.jpg false",
            "embed Packing",
            "embed Packing#Clothes",
            "embed Packing#^list",
            "embed trips.base",
            "embed board.canvas",
            "table 3x3",
            "math \\frac{a}{b}",
            "math x^2",
        ]
    );
    // Byte and character ranges name exactly the block's lines.
    for b in &s.blocks {
        let text = &NOTE[b.bytes.clone()];
        assert!(!text.ends_with('\n'), "{text:?}");
        let chars: String = NOTE
            .chars()
            .skip(b.chars.start)
            .take(b.chars.len())
            .collect();
        assert_eq!(chars, text);
    }
    assert!(NOTE[s.blocks[0].bytes.clone()].starts_with("---\ntitle"));
    assert!(NOTE[s.blocks[0].bytes.clone()].ends_with("b]\n---"));
    // Table cells: trimmed text by row, columns aligned left, right, centre.
    let (b, t) = s
        .blocks
        .iter()
        .find_map(|b| match &b.kind {
            Kind::Table(t) => Some((b, t)),
            _ => None,
        })
        .unwrap();
    let src = &NOTE[b.bytes.clone()];
    let cells: Vec<Vec<&str>> = t
        .rows
        .iter()
        .map(|r| r.iter().map(|c| &src[c.clone()]).collect())
        .collect();
    assert_eq!(
        cells,
        [
            vec!["Day", "Miles", "Notes"],
            vec!["1", "12", "**long**"],
            vec!["2", "", "[[Camp\\|camp]]"],
        ]
    );
    assert_eq!(
        t.align,
        [egui::Align::Min, egui::Align::Max, egui::Align::Center]
    );
    // Tasks: bullets, nested and numbered; not inside the fence.
    let tasks: Vec<(&str, bool, &str)> = s
        .tasks
        .iter()
        .map(|t| (&NOTE[t.marker.clone()], t.done, &NOTE[t.text.clone()]))
        .collect();
    assert_eq!(
        tasks,
        [
            ("- [ ]", false, "Book the train"),
            ("* [x]", true, "Pack $x+1$ bags"),
            ("1. [X]", true, "Done too"),
        ]
    );
    for t in &s.tasks {
        assert!(matches!(NOTE.as_bytes()[t.mark], b' ' | b'x' | b'X'));
    }
    // The rule after a blank line; `---` under "Text" makes a heading.
    let rules: Vec<usize> = s.rules.iter().map(|r| r.bytes.start).collect();
    assert_eq!(rules.len(), 1);
    assert_eq!(&NOTE[rules[0]..rules[0] + 4], "---\n");
    assert!(NOTE[..rules[0]].ends_with("Done too\n\n"));
    // The callout and its quoted body.
    assert_eq!(s.callouts.len(), 1);
    let c = &s.callouts[0];
    assert_eq!(c.kind, "tip");
    assert_eq!(
        &NOTE[c.span.bytes.clone()],
        "> [!tip] Remember\n> Water first."
    );
    assert_eq!(&NOTE[c.icon..c.icon + 2], "[!");
    assert_eq!(c.marks.len(), 2);
    assert!(c.marks.iter().all(|(m, _)| &NOTE[m.clone()] == "> "));
    // One fenced block, everything in it left alone.
    assert_eq!(s.code.len(), 1);
    assert!(NOTE[s.code[0].bytes.clone()].starts_with("```\n![[inside.png]]"));
    assert!(NOTE[s.code[0].bytes.clone()].ends_with("---\n```"));
    // Inline math: not prices, not code spans; in a task's words too.
    let inline: Vec<&str> = s.inline.iter().map(|m| m.tex.as_str()).collect();
    assert_eq!(inline, ["x+1", "a^2"]);
    for m in &s.inline {
        assert_eq!(
            NOTE[m.bytes.clone()],
            format!("${}$", m.tex),
            "bytes cover both dollars"
        );
        let chars: String = NOTE
            .chars()
            .skip(m.chars.start)
            .take(m.chars.len())
            .collect();
        assert_eq!(chars, NOTE[m.bytes.clone()]);
    }
}

#[test]
fn lines_that_are_not_widgets_stay_text() {
    for text in [
        "Some ![[x.png]] in a sentence\n",
        "![remote](https://example.com/x.png)\n",
        "![note](Other.md)\n",
        "| only a header |\n\nno delimiter\n",
        "| a | b |\n| - |\n",
        "$$ not closed\n\nmore\n",
        "$$\n$$\n",
        "> just a quote\n",
        "-[ ] no space\n- [?] other mark\n",
        "    | indented | code |\n    | - | - |\n",
    ] {
        let s = scan(text);
        assert!(s.blocks.is_empty(), "{text:?}: {:?}", kinds(&s));
        assert!(s.tasks.is_empty() && s.callouts.is_empty(), "{text:?}");
    }
    // Unclosed fences run to the end of the note.
    let s = scan("```\n![[x.png]]\n- [ ] a\n");
    assert!(s.blocks.is_empty() && s.tasks.is_empty());
    assert_eq!(s.code.len(), 1);
    // CRLF line ends: the block leaves out only the line break.
    let text = "![[x.png]]\r\nnext\r\n";
    let s = scan(text);
    assert_eq!(&text[s.blocks[0].bytes.clone()], "![[x.png]]\r");
}

#[test]
fn scanning_stays_linear_on_long_notes() {
    let mut text = String::new();
    for i in 0..3_000 {
        text.push_str(&format!(
            "## S{i}\n\n![[p{i}.png|200]]\n\n| a | b |\n| - | - |\n| {i} | $x_{i}$ |\n\n- [ ] t {i} with $y$ and `$z$`\n> [!note] n\n> body\n\n"
        ));
    }
    text.push_str(&"$".repeat(50_000));
    text.push('\n');
    text.push_str(&"`$a ".repeat(10_000));
    let started = std::time::Instant::now();
    let s = scan(&text);
    assert_eq!(s.blocks.len(), 6_000);
    assert_eq!(s.tasks.len(), 3_000);
    // Generous: a quadratic pass would take many seconds here.
    assert!(started.elapsed() < std::time::Duration::from_secs(3));
}

#[test]
fn caret_and_selection_reveal_what_they_touch() {
    let text = "a\n![[x.png]]\nb $q$ c\n- [ ] task\n> [!note] N\n> body\n\n---\nz";
    let s = scan(text);
    let pic = s.blocks[0].chars.clone();
    let at = |c: usize| vec![c..c];
    // Nothing without a caret.
    assert_eq!(revealed(&s, &[]).blocks, [false]);
    // The line before or after: not touched; either end of the line is.
    assert!(!revealed(&s, &at(pic.start - 1)).blocks[0]);
    assert!(revealed(&s, &at(pic.start)).blocks[0]);
    assert!(revealed(&s, &at(pic.end)).blocks[0]);
    assert!(!revealed(&s, &at(pic.end + 1)).blocks[0]);
    // A selection that only passes over the line keeps the widget
    // (drawn selected); one that ends inside shows the Markdown.
    assert!(!revealed(&s, &[0..pic.end + 3]).blocks[0]);
    assert!(covers(&[0..pic.end + 3], &pic));
    assert!(revealed(&s, &[0..pic.start + 2]).blocks[0]);
    assert!(revealed(&s, &[pic.end..pic.end + 4]).blocks[0]);
    // Inline math: either side of the dollars, or inside.
    let m = s.inline[0].chars.clone();
    assert!(revealed(&s, &at(m.start)).inline[0]);
    assert!(revealed(&s, &at(m.start + 2)).inline[0]);
    assert!(revealed(&s, &at(m.end)).inline[0]);
    assert!(!revealed(&s, &at(m.start - 1)).inline[0]);
    assert!(!revealed(&s, &at(m.end + 1)).inline[0]);
    // A task box: only a caret strictly inside the marker.
    let t = s.tasks[0].marker_chars.clone();
    assert!(!revealed(&s, &at(t.start)).tasks[0]);
    assert!(!revealed(&s, &at(t.end)).tasks[0]);
    assert!(revealed(&s, &at(t.start + 3)).tasks[0]);
    assert!(revealed(&s, &[t.start + 2..t.end + 2]).tasks[0]);
    assert!(!revealed(&s, &[0..t.end + 2]).tasks[0], "passing over");
    // A callout's first line; the rule's line.
    let c = s.callouts[0].span.chars.clone();
    assert!(revealed(&s, &at(c.start + 2)).callouts[0]);
    assert!(!revealed(&s, &at(c.end)).callouts[0]);
    let r = s.rules[0].chars.clone();
    assert!(revealed(&s, &at(r.start)).rules[0]);
    assert!(!revealed(&s, &at(r.end + 1)).rules[0]);
    // ⌘D selections count too (bytes to characters).
    let multi = "é\n![[x.png]]\nnext";
    let s = scan(multi);
    let end = multi.len() - 2;
    let carets = Widgets::carets(None, &[end..end], &s, multi);
    let chars = multi.chars().count() - 2;
    assert_eq!(carets, [chars..chars]);
    let inside = multi.find("x.png").unwrap();
    let carets = Widgets::carets(None, &[inside..inside], &s, multi);
    assert_eq!(revealed(&s, &carets).blocks, [true]);
}

/// Text preserved exactly, in contiguous runs on character boundaries.
fn faithful(text: &str, job: &LayoutJob) {
    assert_eq!(job.text, text);
    let mut at = 0;
    for s in &job.sections {
        assert_eq!(s.byte_range.start, at, "{text:?}");
        assert!(text.is_char_boundary(s.byte_range.end));
        at = s.byte_range.end;
    }
    assert_eq!(at, text.len());
}

type Out = (
    LayoutJob,
    std::sync::Arc<egui::Galley>,
    Option<Vec<Option<f32>>>,
);

/// Lay `text` out in Live Preview with widgets, as the Write view does.
fn laid_out(text: &str, caret: Option<Range<usize>>) -> Out {
    let ctx = egui::Context::default();
    let mut result = None;
    let _ = ctx.run(Default::default(), |ctx| {
        egui::CentralPanel::default().show(ctx, |ui| {
            let w = Widgets::new(
                true,
                "n",
                "n.md",
                egui::Id::new("test_editor"),
                caret.clone(),
                vec![],
            );
            let mut job = super::super::markdown_style::live(text, 16.0, 600.0, caret.clone());
            w.apply(ui, text, 600.0, 16.0, &mut job);
            let galley = ui.fonts(|f| f.layout_job(job.clone()));
            let blocks = w.laid.borrow().as_ref().map(|l| l.blocks.clone());
            result = Some((job, galley, blocks));
        });
    });
    result.unwrap()
}

/// The height of every `\n`-separated line in a galley.
fn line_heights(galley: &egui::Galley) -> Vec<f32> {
    let mut out = vec![0.0];
    for row in &galley.rows {
        *out.last_mut().unwrap() += row.rect.height();
        if row.ends_with_newline {
            out.push(0.0);
        }
    }
    out
}

#[test]
fn widget_rows_keep_every_byte_and_take_the_widgets_height() {
    let text = "Intro\n| a | b |\n| - | - |\n| 1 | 2 |\n$$\nx^2\n$$\n![[pic.png|200]]\nOutro $y$ end\n- [ ] task\n";
    let (job, galley, blocks) = laid_out(text, None);
    faithful(text, &job);
    let blocks = blocks.unwrap();
    assert_eq!(blocks.len(), 3);
    let h = line_heights(&galley);
    // Intro, then the table's three lines: one row of the table's height.
    assert!(h[0] > 15.0 && h[0] < 40.0, "{h:?}");
    let table = blocks[0].unwrap();
    assert!((h[1] - table).abs() <= 1.0 && table > 60.0, "{h:?} {table}");
    assert_eq!((h[2], h[3]), (0.0, 0.0));
    let math = blocks[1].unwrap();
    assert!((h[4] - math).abs() <= 1.0, "{h:?} {math}");
    assert_eq!((h[5], h[6]), (0.0, 0.0));
    // The picture is not found (no notebook): a card's height.
    assert!((h[7] - blocks[2].unwrap()).abs() <= 1.0, "{h:?}");
    // Outro keeps a text row (taller for its formula); the task line too.
    assert!(h[8] >= h[0] && h[8] < 80.0, "{h:?}");
    assert!((h[9] - h[0]).abs() < 1.0, "{h:?}");
    // Hidden runs have no ink.
    let ink: usize = galley
        .rows
        .iter()
        .filter(|r| r.rect.height() == 0.0)
        .map(|r| r.visuals.mesh.vertices.len())
        .sum();
    assert_eq!(ink, 0);
    // The task box's marker keeps its width but is transparent.
    let marker = text.find("- [ ]").unwrap();
    assert!(job
        .sections
        .iter()
        .filter(|s| s.byte_range.start >= marker && s.byte_range.end <= marker + 5)
        .all(|s| s.format.color == Color32::TRANSPARENT && s.format.font_id.size > 10.0));
    // With the caret in the table, it lays out as text again.
    let at = text[..text.find("| 1").unwrap()].chars().count();
    let (job, galley, blocks) = laid_out(text, Some(at..at));
    faithful(text, &job);
    let blocks = blocks.unwrap();
    assert!(blocks[0].is_none() && blocks[1].is_some());
    let h2 = line_heights(&galley);
    assert!(h2[1] > 15.0 && h2[2] > 15.0 && h2[3] > 15.0, "{h2:?}");
}

#[test]
fn generated_notes_always_keep_every_byte() {
    const TOKENS: [&str; 22] = [
        "![[a.png]]",
        "![[N]]",
        "| a | b |",
        "| - | - |",
        "$$",
        "$x$",
        "x$",
        "- [ ] ",
        "- [x] ",
        "> [!note] ",
        "> ",
        "---",
        "```",
        "\n",
        "\n",
        "é",
        "日本",
        " ",
        "a",
        "\r\n",
        "`",
        "\t",
    ];
    let mut seed = 0x9e37_79b9_7f4a_7c15u64;
    let mut next = |n: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % n as u64) as usize
    };
    for _ in 0..400 {
        let len = next(40);
        let text: String = (0..len).map(|_| TOKENS[next(TOKENS.len())]).collect();
        let chars = text.chars().count();
        let caret = (next(3) > 0).then(|| {
            let (a, b) = (next(chars + 1), next(chars + 1));
            a.min(b)..a.max(b)
        });
        let (job, _, _) = laid_out(&text, caret);
        faithful(&text, &job);
    }
}

#[test]
fn resizing_rewrites_only_the_width() {
    let cases = [
        ("![[x.png]]", "![[x.png|320]]"),
        ("![[x.png|100]]", "![[x.png|320]]"),
        ("![[x.png|100x50]]", "![[x.png|320]]"),
        ("![[x.png|A cat|100]]", "![[x.png|A cat|320]]"),
        ("![[x.png|A cat]]", "![[x.png|A cat|320]]"),
        ("  ![[x.png]]  ", "  ![[x.png|320]]  "),
        ("![](x.png)", "![320](x.png)"),
        ("![A cat](x.png)", "![A cat|320](x.png)"),
        ("![A cat|90](x.png \"T\")", "![A cat|320](x.png \"T\")"),
        ("![90](x.png)", "![320](x.png)"),
    ];
    for (line, want) in cases {
        assert_eq!(resize_source(line, 320).as_deref(), Some(want), "{line}");
    }
    assert_eq!(resize_source("plain", 10), None);
}

#[test]
fn table_cells_map_to_their_characters() {
    let text = "é\n| Name | Count |\n| --- | ---: |\n| Ünï | 42 |\n|  | x |\n";
    let s = scan(text);
    let b = &s.blocks[0];
    let Kind::Table(t) = &b.kind else {
        panic!("a table")
    };
    let chars: Vec<char> = text.chars().collect();
    let word = |c: usize, n: usize| chars[c..c + n].iter().collect::<String>();
    // Header "Count", second character.
    let c = cell_char(text, b, t, 0, 1, 1).unwrap();
    assert_eq!(word(c - 1, 5), "Count");
    // "Ünï" (multibyte) at its start and past its end (clamped).
    let c = cell_char(text, b, t, 1, 0, 0).unwrap();
    assert_eq!(word(c, 3), "Ünï");
    assert_eq!(cell_char(text, b, t, 1, 0, 99).unwrap(), c + 3);
    // An empty cell: just after its first space.
    let c = cell_char(text, b, t, 2, 0, 0).unwrap();
    assert_eq!(word(c - 2, 2), "| ");
    // Out of range.
    assert_eq!(cell_char(text, b, t, 5, 0, 0), None);
    // Every cell range names its trimmed text.
    assert_eq!(row_cells("| a |b| c"), Some(vec![2..3, 5..6, 8..9]));
    assert_eq!(row_cells("|a\\|b|"), Some(vec![1..5]));
    assert_eq!(row_cells("no pipe"), None);
}

#[test]
fn ticking_a_task_changes_one_character() {
    let text = "- [ ] a\n- [x] b\n";
    let s = scan(text);
    let ticked = toggle_task(text, s.tasks[0].mark, false).unwrap();
    assert_eq!(ticked, "- [x] a\n- [x] b\n");
    let cleared = toggle_task(text, s.tasks[1].mark, true).unwrap();
    assert_eq!(cleared, "- [ ] a\n- [ ] b\n");
    // A box that changed meanwhile is left alone.
    assert_eq!(toggle_task(text, s.tasks[0].mark, true), None);
    assert_eq!(toggle_task(text, 0, false), None);
    assert_eq!(toggle_task(text, 999, false), None);
}

#[test]
fn layout_ops_split_runs_and_keep_leading_space_on_the_first_piece() {
    let mut job = LayoutJob::default();
    job.append("abcdef", 5.0, TextFormat::default());
    let ops = [
        (
            1..2,
            Op::Inline {
                width: 30.0,
                height: 40.0,
            },
        ),
        (3..5, Op::Hide),
    ];
    restyle(&mut job, &[&[(0..6, Op::Center)], &ops]);
    let parts: Vec<(Range<usize>, f32, Option<f32>)> = job
        .sections
        .iter()
        .map(|s| (s.byte_range.clone(), s.leading_space, s.format.line_height))
        .collect();
    assert_eq!(
        parts,
        [
            (0..1, 5.0, None),
            (1..2, 30.0, Some(40.0)),
            (2..3, 0.0, None),
            (3..5, 0.0, Some(0.0)),
            (5..6, 0.0, None),
        ]
    );
    // The outer layer applies where the inner one leaves the text visible
    // (hidden runs take a whole new format); untouched runs are kept.
    assert!(job
        .sections
        .iter()
        .filter(|s| s.format.line_height.is_none())
        .all(|s| s.format.valign == egui::Align::Center));
    let mut job = LayoutJob::default();
    job.append("ab", 0.0, TextFormat::default());
    job.append("cd", 0.0, TextFormat::default());
    restyle(&mut job, &[&[(2..3, Op::Clear)]]);
    assert_eq!(job.sections.len(), 3);
    assert_eq!(job.sections[0].byte_range, 0..2);
    // Overlapping operations: the later one is dropped.
    let mut ops = vec![(2..6, Op::Hide), (0..3, Op::Clear), (6..6, Op::Hide)];
    tidy(&mut ops);
    assert_eq!(ops, [(0..3, Op::Clear)]);
}
