//! PDF slice: layout unit tests: line breaking (long words, CJK, emoji),
//! pagination (orphans and widows, headings kept with what follows), table
//! header rows repeated, code blocks across pages, links, the outline,
//! pictures, formulas, colours, and random documents.
use super::super::pdf::{self as writer, Obj};
use super::*;

fn none() -> impl FnMut(&str, bool, f32) -> Option<MathDraw> {
    |_: &str, _: bool, _: f32| None
}
fn span(text: &str) -> Span {
    Span {
        text: text.into(),
        ..Default::default()
    }
}
fn para(text: &str) -> Block {
    Block::Paragraph(vec![span(text)])
}
fn words(n: usize, seed: usize) -> String {
    const W: [&str; 12] = [
        "the", "notebook", "keeps", "plain", "Markdown", "files", "close", "to", "hand", "while",
        "pages", "flow",
    ];
    (0..n)
        .map(|i| W[(i * 7 + seed * 3) % W.len()])
        .collect::<Vec<_>>()
        .join(" ")
}

/// Lines of `text` set in body text at `width`.
fn broken(text: &str, width: f32) -> Vec<String> {
    let mut book = FontBook::new(false);
    let mut t = none();
    let mut e = Engine::new(&mut book, &mut t, 11.0, 700.0);
    let ctx = e.ctx();
    let s = e.shape(&[span(text)], &ctx);
    let lines = e.lines(&s, width, &ctx);
    for l in &lines {
        assert!(
            l.width <= width + 0.01 || l.end - l.start == 1,
            "a line of {} at {width}",
            l.width
        );
    }
    lines
        .iter()
        .map(|l| s.pieces[l.start..l.end].iter().map(|p| p.ch).collect())
        .collect()
}

fn render_blocks(blocks: &[Block], opts: Options) -> (Rendered, writer::Parsed) {
    let mut book = FontBook::new(false);
    let mut t = none();
    let progress = AtomicUsize::new(0);
    let rendered = render(blocks, "Test", &opts, &mut book, &mut t, &progress).unwrap();
    let bytes = rendered.doc.write(0).unwrap();
    let parsed = writer::check(&bytes).unwrap();
    (rendered, parsed)
}

#[test]
fn long_words_break_inside_only_when_longer_than_a_line() {
    let text = "short words here and anextremelylongwordwithoutanyspacesatallanywhere end";
    let lines = broken(text, 70.0);
    assert!(lines.len() >= 4, "{lines:?}");
    // Nothing is lost but the spaces at the breaks.
    let joined: String = lines.concat().replace(' ', "");
    assert_eq!(joined, text.replace(' ', ""));
    // Ordinary words are never cut.
    for l in &lines {
        for w in l.split(' ') {
            assert!(text.contains(w));
        }
    }
    assert!(lines.iter().any(|l| l.starts_with("short")));
    // A hyphen is a place to break.
    let lines = broken("aa well-known factually", 50.0);
    assert!(lines.iter().any(|l| l.ends_with('-')), "{lines:?}");
    // Hard breaks are kept.
    assert_eq!(broken("one\ntwo", 500.0), ["one", "two"]);
}

#[test]
fn cjk_breaks_between_characters_but_not_before_closing_marks() {
    let text = "中文排版测试，中文排版测试。中文排版测试中文排版。";
    let lines = broken(text, 60.0);
    assert!(lines.len() > 2, "{lines:?}");
    for l in &lines {
        assert!(!l.starts_with('，') && !l.starts_with('。'), "{lines:?}");
    }
    assert_eq!(lines.concat(), text);
}

#[test]
fn emoji_come_from_a_fallback_face_and_break_like_ideographs() {
    let lines = broken("😀😃😄😁😆😅😂🤣😊😇🙂🙃", 40.0);
    assert!(lines.len() > 1, "{lines:?}");
    let mut book = FontBook::new(false);
    let (font, gid) = book.glyph(Role::Text, '😀').unwrap();
    assert!(gid != 0, "no face has the emoji");
    assert_ne!(Some(font), book.role(Role::Text));
}

/// The pages each unit of `range` landed on.
fn pages_of(placements: &[Placement], range: std::ops::Range<usize>) -> Vec<usize> {
    range
        .map(|u| placements.iter().find(|p| p.unit == u).unwrap().page)
        .collect()
}

#[test]
fn paragraphs_leave_no_orphans_or_widows() {
    let mut book = FontBook::new(false);
    let mut t = none();
    let mut e = Engine::new(&mut book, &mut t, 11.0, 700.0);
    let ctx = e.ctx();
    let col = Col { x: 0.0, w: 200.0 };
    let first = e
        .paragraph(&[span(&words(120, 1))], col, &ctx, 0.0, false, Align::Left)
        .unwrap();
    let n = e.units.len() - first;
    assert!(n >= 8, "{n} lines");
    let line = e.units[first].height;
    // From two lines a page (fewer leaves no choice).
    for k in 4..(n * 2) {
        let height = line * k as f32 / 2.0 + 0.5;
        let placements = paginate(&e.units, height);
        let pages = pages_of(&placements, first..first + n);
        for i in 1..n {
            if pages[i] != pages[i - 1] {
                assert!(i >= 2, "an orphan at height {height}: {pages:?}");
                assert!(n - i >= 2, "a widow at height {height}: {pages:?}");
            }
        }
    }
    // Three lines or fewer stay together.
    let mut book = FontBook::new(false);
    let mut t = none();
    let mut e = Engine::new(&mut book, &mut t, 11.0, 700.0);
    e.gap(90.0, false);
    let first = e
        .paragraph(&[span(&words(14, 2))], col, &ctx, 0.0, false, Align::Left)
        .unwrap();
    let n = e.units.len() - first;
    assert!((2..=3).contains(&n), "{n}");
    let placements = paginate(&e.units, 100.0);
    let pages = pages_of(&placements, first..first + n);
    assert!(pages.iter().all(|p| *p == pages[0]), "{pages:?}");
}

#[test]
fn a_heading_moves_with_what_follows() {
    let mut book = FontBook::new(false);
    let mut t = none();
    let mut e = Engine::new(&mut book, &mut t, 11.0, 300.0);
    let ctx = e.ctx();
    let col = Col { x: 0.0, w: 300.0 };
    e.block(&para(&words(150, 3)), col, &ctx, 0);
    let heading = e.units.len();
    e.block(&Block::Heading(2, vec![span("Results")]), col, &ctx, 0);
    let body = e.units.len();
    e.block(&para(&words(60, 4)), col, &ctx, 0);
    for height in (150..400).step_by(9) {
        let placements = paginate(&e.units, height as f32);
        let pages = pages_of(&placements, heading..body + 2);
        assert!(
            pages.iter().all(|p| *p == pages[0]),
            "the heading left its text at {height}: {pages:?}"
        );
    }
}

fn table(rows: usize) -> Block {
    Block::Table {
        align: vec![Align::Left, Align::Right, Align::Center],
        header: vec![vec![span("Name")], vec![span("Count")], vec![span("Note")]],
        rows: (0..rows)
            .map(|i| {
                vec![
                    vec![span(&format!("Row {i}"))],
                    vec![span(&(i * 17).to_string())],
                    vec![span(&words(i % 9 + 1, i))],
                ]
            })
            .collect(),
    }
}

#[test]
fn a_long_table_repeats_its_header_on_each_page() {
    let mut book = FontBook::new(false);
    let mut t = none();
    let mut e = Engine::new(&mut book, &mut t, 11.0, 400.0);
    let ctx = e.ctx();
    e.block(&table(120), Col { x: 0.0, w: 400.0 }, &ctx, 0);
    let header = e.units.iter().position(|u| u.keep).unwrap();
    assert_eq!(e.units[header + 1].header, Some(header));
    let placements = paginate(&e.units, 400.0);
    let pages = placements.last().unwrap().page + 1;
    assert!(pages >= 4, "{pages} pages");
    for page in 0..pages {
        let first = placements.iter().find(|p| p.page == page).unwrap();
        assert_eq!(
            first.unit, header,
            "page {page} does not open with the header"
        );
    }
    // Every row is placed once.
    for u in header + 1..e.units.len() {
        assert_eq!(placements.iter().filter(|p| p.unit == u).count(), 1);
    }
    // And the PDF shows the header's words on every page.
    let (rendered, parsed) = render_blocks(
        &[table(120)],
        Options {
            page: (400.0, 500.0),
            margin: 30.0,
            ..Default::default()
        },
    );
    let pages = rendered.doc.pages.len();
    assert!(pages >= 3);
    for page in 0..pages {
        let text = parsed.page_text(page);
        assert!(
            text.contains("Name") && text.contains("Count"),
            "page {page}: {text}"
        );
    }
}

#[test]
fn code_blocks_break_across_pages_with_their_ground() {
    let code: String = (0..160)
        .map(|i| format!("let value_{i} = compute({i}); // step {i}\n"))
        .collect();
    let block = Block::Code {
        language: "rust".into(),
        text: code,
    };
    let (rendered, parsed) = render_blocks(
        &[para("Before."), block, para("After.")],
        Options {
            page: (400.0, 400.0),
            margin: 30.0,
            ..Default::default()
        },
    );
    let pages = rendered.doc.pages.len();
    assert!(pages >= 5, "{pages}");
    let ground = "0.945 0.953 0.969 rg";
    for page in &rendered.doc.pages[..pages - 1] {
        let ops = String::from_utf8_lossy(&page.content);
        assert!(ops.contains(ground), "a page of code without its ground");
    }
    // Keywords are coloured (the stylesheet's keyword colour).
    let ops = String::from_utf8_lossy(&rendered.doc.pages[0].content);
    assert!(ops.contains("0.627 0.157 0.471 rg"), "no keyword colour");
    assert!(parsed.page_text(0).contains("compute"));
    // The units: at least two code lines at each side of every break.
    let mut book = FontBook::new(false);
    let mut t = none();
    let mut e = Engine::new(&mut book, &mut t, 11.0, 300.0);
    let ctx = e.ctx();
    let text: String = (0..40).map(|i| format!("line {i}\n")).collect();
    e.code("", &text, Col { x: 0.0, w: 300.0 }, &ctx);
    let lines: Vec<usize> = (0..e.units.len())
        .filter(|&i| !e.units[i].draws.is_empty())
        .collect();
    assert_eq!(lines.len(), 40);
    for height in (60..300).step_by(13) {
        let placements = paginate(&e.units, height as f32);
        let pages: Vec<usize> = lines
            .iter()
            .map(|u| placements.iter().find(|p| p.unit == *u).unwrap().page)
            .collect();
        for i in 1..pages.len() {
            if pages[i] != pages[i - 1] {
                assert!(i >= 2 && pages.len() - i >= 2, "{height}: {pages:?}");
            }
        }
    }
}

#[test]
fn links_become_annotations_and_headings_the_outline() {
    let blocks = vec![
        Block::Heading(1, vec![span("Plan")]),
        Block::Paragraph(vec![
            span("See "),
            Span {
                text: "the site".into(),
                link: Some(LinkTo::Web("https://example.org/x".into())),
                ..Default::default()
            },
            span(" and "),
            Span {
                text: "the results".into(),
                link: Some(LinkTo::Heading("Results".into())),
                ..Default::default()
            },
            span(" or "),
            Span {
                text: "another note".into(),
                link: Some(LinkTo::Note),
                ..Default::default()
            },
            span("."),
        ]),
        para(&words(400, 5)),
        Block::Heading(2, vec![span("Method")]),
        para(&words(50, 6)),
        Block::Heading(2, vec![span("Results")]),
        para("Done."),
        Block::Heading(1, vec![span("Appendix")]),
    ];
    let (rendered, parsed) = render_blocks(&blocks, Options::default());
    let doc = &rendered.doc;
    let links = &doc.pages[0].links;
    assert_eq!(links.len(), 2, "{links:?}");
    assert_eq!(links[0].target, Target::Uri("https://example.org/x".into()));
    let Target::Page { page, .. } = links[1].target else {
        panic!("{:?}", links[1]);
    };
    let results = doc.outline.iter().find(|m| m.title == "Results").unwrap();
    assert_eq!(page, results.page);
    let levels: Vec<(u8, &str)> = doc
        .outline
        .iter()
        .map(|m| (m.level, m.title.as_str()))
        .collect();
    assert_eq!(
        levels,
        [(1, "Plan"), (2, "Method"), (2, "Results"), (1, "Appendix")]
    );
    // In the file: an outline with two top entries, the first holding two.
    let catalog = parsed.get(parsed.root).unwrap();
    let outlines = parsed
        .get(catalog.get("Outlines").and_then(Obj::as_ref).unwrap())
        .unwrap();
    let first = parsed
        .get(outlines.get("First").and_then(Obj::as_ref).unwrap())
        .unwrap();
    assert_eq!(first.get("Count").and_then(Obj::as_num), Some(2.0));
    assert!(parsed.page_text(0).contains("the site"));
}

#[test]
fn pictures_are_embedded_once_with_their_transparency() {
    let rgba: Vec<u8> = (0..16 * 8)
        .flat_map(|i| [200, (i * 2) as u8, 40, if i % 3 == 0 { 0 } else { 255 }])
        .collect();
    let picture = |key: &str, pixels: Pixels, width: Option<u32>| {
        Block::Picture(Picture {
            target: key.into(),
            wiki: false,
            alt: "a picture".into(),
            width,
            key: Some(key.into()),
            pixels: Some(pixels),
            problem: None,
            link: None,
        })
    };
    let rgba = Pixels::Rgba {
        rgba: Arc::new(rgba),
        width: 16,
        height: 8,
    };
    let jpeg = Pixels::Jpeg {
        bytes: Arc::new(vec![0xFF, 0xD8, 0xFF, 0xD9]),
        width: 4,
        height: 3,
        components: 3,
    };
    let blocks = vec![
        picture("a.png", rgba.clone(), None),
        picture("b.jpg", jpeg, Some(300)),
        picture("a.png", rgba, Some(50)),
        Block::Picture(Picture {
            target: "gone.png".into(),
            wiki: true,
            alt: "gone".into(),
            width: None,
            key: None,
            pixels: None,
            problem: Some("not found".into()),
            link: None,
        }),
    ];
    let (rendered, parsed) = render_blocks(&blocks, Options::default());
    assert_eq!(rendered.doc.pictures.len(), 2);
    assert!(matches!(
        rendered.doc.pictures[0],
        writer::Picture::Rgb { alpha: Some(_), .. }
    ));
    assert!(matches!(
        rendered.doc.pictures[1],
        writer::Picture::Jpeg { .. }
    ));
    let ops = String::from_utf8_lossy(&rendered.doc.pages[0].content).into_owned();
    assert_eq!(ops.matches("/Im0 Do").count(), 2);
    // `|300` CSS pixels: 225 points wide.
    assert!(ops.contains("q 225 0 0 168.75 "), "{ops}");
    // The missing one is named in the text.
    assert!(parsed.page_text(0).contains("[Image: gone]"));
    let images: Vec<&Obj> = parsed
        .objects
        .values()
        .map(|(o, _)| o)
        .filter(|o| o.get("Subtype").and_then(Obj::as_name) == Some("Image"))
        .collect();
    assert_eq!(images.len(), 3, "two pictures and one soft mask");
    assert!(images
        .iter()
        .any(|o| o.get("Filter").and_then(Obj::as_name) == Some("DCTDecode")));
    assert!(images.iter().any(|o| o.get("SMask").is_some()));
}

#[test]
fn formulas_are_set_from_the_math_layout() {
    let mut fonts: Option<egui::epaint::Fonts> = None;
    let mut typeset = |tex: &str, display: bool, size: f32| {
        let f = fonts.get_or_insert_with(|| {
            egui::epaint::Fonts::new(2.0, 4096, crate::desktop::fonts::definitions())
        });
        crate::desktop::math::pdf_formula(f, tex, display, size)
    };
    let mut book = FontBook::new(false);
    let progress = AtomicUsize::new(0);
    let blocks = vec![
        Block::Paragraph(vec![
            span("Energy "),
            Span {
                text: "E=mc²".into(),
                math: Some("E = mc^2".into()),
                ..Default::default()
            },
            span(" holds."),
        ]),
        Block::Math(vec!["\\sum_{i=1}^{n} \\frac{1}{i^2} = \\sqrt{x}".into()]),
    ];
    let rendered = render(
        &blocks,
        "Math",
        &Options::default(),
        &mut book,
        &mut typeset,
        &progress,
    )
    .unwrap();
    let bytes = rendered.doc.write(0).unwrap();
    let parsed = writer::check(&bytes).unwrap();
    let text = parsed.page_text(0);
    assert!(text.contains("Energy") && text.contains("holds"), "{text}");
    assert!(text.contains('∑') || text.contains('Σ'), "{text}");
    // The fraction bar and the radical are drawn shapes.
    let ops = String::from_utf8_lossy(&rendered.doc.pages[0].content).into_owned();
    assert!(ops.matches(" l S").count() >= 2, "{ops}");
}

#[test]
fn colours_follow_the_app() {
    use crate::desktop::syntax::{Kind, CSS};
    for kind in [
        Kind::Keyword,
        Kind::String,
        Kind::Number,
        Kind::Comment,
        Kind::Type,
        Kind::Function,
        Kind::Attr,
    ] {
        let [r, g, b] = syntax_rgb(kind);
        let css = format!("#{r:02x}{g:02x}{b:02x}");
        assert!(CSS.contains(&css), "{kind:?} {css}");
    }
    for kind in [
        "tip", "warning", "danger", "example", "quote", "abstract", "note",
    ] {
        let c = crate::desktop::reader::callout_color(kind);
        assert_eq!(callout_rgb(kind), [c.r(), c.g(), c.b()], "{kind}");
    }
}

#[test]
fn page_options_shape_the_pages() {
    let a4 = Options {
        page: (841.89, 595.28),
        margin: 0.0,
        scale: 0.5,
        page_numbers: false,
    };
    let text = words(8000, 7);
    let (rendered, parsed) = render_blocks(&[para(&text)], a4);
    let page = &rendered.doc.pages[0];
    assert_eq!((page.width, page.height), (841.89, 595.28));
    let small = rendered.doc.pages.len();
    let (big, _) = render_blocks(&[para(&text)], Options { scale: 1.0, ..a4 });
    // A quarter of the area per line: about four times the pages.
    assert!(
        big.doc.pages.len() > small * 2 + 1,
        "{} vs {small}",
        big.doc.pages.len()
    );
    assert!(!parsed.page_text(0).contains(" / "));
    let (numbered, parsed) = render_blocks(&[para(&words(2000, 7))], Options::default());
    let n = numbered.doc.pages.len();
    assert!(parsed.page_text(n - 1).contains(&format!("{n} / {n}")));
    // Margins too large for the page are refused, not drawn.
    let mut book = FontBook::new(false);
    let mut t = none();
    let progress = AtomicUsize::new(0);
    let tiny = Options {
        page: (100.0, 100.0),
        margin: 40.0,
        ..Default::default()
    };
    assert!(render(&[para("x")], "t", &tiny, &mut book, &mut t, &progress).is_err());
}

/// A random document: nested lists, quotes, callouts, tables, code,
/// pictures and odd text, from `seed`.
fn random_blocks(seed: &mut u64, depth: usize) -> Vec<Block> {
    fn next(seed: &mut u64) -> usize {
        *seed = seed
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (*seed >> 33) as usize
    }
    const TEXTS: [&str; 10] = [
        "plain words",
        "",
        "\n\n\n",
        "averyveryveryveryveryveryveryveryveryveryveryveryverylongword",
        "中文混排 text 😀 ✓ → ∑ ﷽ \u{200B}\u{FE0F}",
        "tab\tseparated\tcells",
        "\u{0}\u{1}control",
        "    leading spaces",
        "mixed **not markdown** `here`",
        "a-b-c-d-e-f-g-h-i-j-k-l-m-n-o-p",
    ];
    let count = next(seed) % 6 + 1;
    let mut out = Vec::new();
    for _ in 0..count {
        let n = next(seed) % 4 + 1;
        let spans: Vec<Span> = (0..n)
            .map(|_| Span {
                text: TEXTS[next(seed) % TEXTS.len()].into(),
                bold: next(seed) % 3 == 0,
                italic: next(seed) % 3 == 0,
                code: next(seed) % 5 == 0,
                strike: next(seed) % 7 == 0,
                underline: next(seed) % 7 == 0,
                highlight: (next(seed) % 6 == 0).then_some(HIGHLIGHT),
                sup: next(seed) % 9 == 0,
                sub: next(seed) % 11 == 0,
                kbd: next(seed) % 13 == 0,
                link: match next(seed) % 6 {
                    0 => Some(LinkTo::Web("https://example.org".into())),
                    1 => Some(LinkTo::Heading("missing".into())),
                    2 => Some(LinkTo::Footnote("1".into())),
                    _ => None,
                },
                math: None,
            })
            .collect();
        let deeper = depth < 5;
        let block = match next(seed) % 16 {
            0 => Block::Heading((next(seed) % 8) as u8, spans),
            1 if deeper => {
                let start = (next(seed) % 2 == 0).then(|| next(seed) as u64);
                let items = (0..next(seed) % 4)
                    .map(|_| Item {
                        checked: [None, Some(true), Some(false)][next(seed) % 3],
                        blocks: random_blocks(seed, depth + 1),
                    })
                    .collect();
                Block::List { start, items }
            }
            2 if deeper => Block::Quote(random_blocks(seed, depth + 1)),
            3 if deeper => Block::Callout {
                kind: ["tip", "warning", "unknown", ""][next(seed) % 4].into(),
                title: spans,
                blocks: random_blocks(seed, depth + 1),
            },
            4 => Block::Code {
                language: ["rust", "python", "", "json"][next(seed) % 4].into(),
                text: TEXTS[next(seed) % TEXTS.len()].repeat(next(seed) % 30),
            },
            5 => {
                let cols = next(seed) % 7;
                Block::Table {
                    align: vec![Align::Left; next(seed) % 3],
                    header: (0..next(seed) % 4).map(|_| spans.clone()).collect(),
                    rows: (0..next(seed) % 5)
                        .map(|_| (0..cols).map(|_| spans.clone()).collect())
                        .collect(),
                }
            }
            6 => Block::Rule,
            7 => Block::Properties(vec![("k".into(), TEXTS[next(seed) % TEXTS.len()].into())]),
            8 if deeper => Block::Footnote {
                label: "1".into(),
                blocks: random_blocks(seed, depth + 1),
            },
            9 => Block::Picture(Picture {
                target: "x.png".into(),
                wiki: true,
                alt: "x".into(),
                width: Some(next(seed) as u32 % 20_000),
                key: Some(format!("k{}", next(seed) % 3)),
                pixels: Some(Pixels::Rgba {
                    rgba: Arc::new(vec![9; 4 * 3 * 2]),
                    width: 3,
                    height: 2,
                }),
                problem: None,
                link: None,
            }),
            10 if deeper => {
                let filled = next(seed) % 2 == 0;
                Block::Embed {
                    target: "N".into(),
                    title: "N".into(),
                    blocks: filled.then(|| random_blocks(seed, depth + 1)),
                }
            }
            11 => Block::Diagram(
                [
                    "graph TD\nA-->B\nB-->C",
                    "sequenceDiagram\nA->>B: hi",
                    "pie\n",
                    "",
                ][next(seed) % 4]
                    .into(),
            ),
            12 => Block::Math(vec!["x".into()]),
            13 if deeper => Block::Details {
                summary: spans,
                open: next(seed) % 2 == 0,
                blocks: random_blocks(seed, depth + 1),
            },
            14 => Block::Plain(TEXTS[next(seed) % TEXTS.len()].into()),
            _ => Block::Paragraph(spans),
        };
        out.push(block);
    }
    out
}

#[test]
fn random_documents_lay_out_and_read_back() {
    let mut seed = 0x5eed_u64;
    for round in 0..120 {
        let blocks = random_blocks(&mut seed, 0);
        let opts = Options {
            page: [(612.0, 792.0), (300.0, 200.0), (200.0, 900.0)][round % 3],
            margin: [54.0, 0.0, 10.0][round % 3],
            scale: [1.0, 0.25, 2.0][round % 3],
            page_numbers: round % 2 == 0,
        };
        let mut book = FontBook::new(round % 4 == 1);
        let mut t = none();
        let progress = AtomicUsize::new(0);
        let rendered = render(&blocks, "Fuzz", &opts, &mut book, &mut t, &progress)
            .unwrap_or_else(|e| panic!("round {round}: {e}"));
        let bytes = rendered.doc.write(0).unwrap();
        writer::check(&bytes).unwrap_or_else(|e| panic!("round {round}: {e}"));
    }
}
