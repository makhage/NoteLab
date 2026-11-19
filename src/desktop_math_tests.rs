use super::layout::{self, Item, Kit, MBox};
use super::parse::{self, Accent, ArrayKind, Class, Limit, Limits, Node, Style, Variant};
use super::*;

/// The parse of `tex`, kept for the test's lifetime so patterns can borrow it.
fn parsed(tex: &str) -> &'static Vec<Node> {
    Box::leak(Box::new(
        parse::parse(tex).unwrap_or_else(|e| panic!("{tex:?}: {e:?}")),
    ))
}
fn atom_text(node: &Node) -> &str {
    match node {
        Node::Atom { text, .. } => text,
        other => panic!("not an atom: {other:?}"),
    }
}

// ---------------------------------------------------------------- render

#[test]
fn common_tex_reads_naturally() {
    assert_eq!(render("E = mc^2"), "E = mc²");
    assert_eq!(render(r"\alpha + \beta \le \gamma"), "α + β ≤ γ");
    assert_eq!(render(r"x_{i+1} = x_i^{n}"), "xᵢ₊₁ = xᵢⁿ");
    assert_eq!(render(r"\frac{a+b}{2}"), "(a+b)/2");
    assert_eq!(render(r"\sqrt{x^2 + y^2}"), "√(x² + y²)");
    assert_eq!(render(r"\sum_{k=1}^{n} k"), "∑ₖ₌₁ⁿ k");
    assert_eq!(render(r"f: \mathbb{R} \to \mathbb{R}"), "f: ℝ → ℝ");
    assert_eq!(render(r"\text{if } x \in A"), "if  x ∈ A");
    // Unknown commands and unmappable scripts stay readable.
    assert_eq!(render(r"\weird{x}"), r"\weirdx");
    assert_eq!(render("x^{yz}"), "x^(yz)");
    assert_eq!(render("q^z"), "q^z");
    // Unbalanced braces do not panic.
    assert_eq!(render(r"\frac{a"), "a/");
}

#[test]
fn deeply_nested_plain_text_reading_does_not_recurse_without_bound() {
    let deep = "x^{".repeat(20_000);
    let text = render(&deep);
    assert!(text.starts_with('x'));
    let frac = r"\frac{".repeat(10_000);
    let _ = render(&frac);
}

// ---------------------------------------------------------------- parser

#[test]
fn symbols_and_greek_letters_get_their_classes_and_shapes() {
    let nodes = parsed(r"\alpha + \Gamma \le x, \infty");
    let summary: Vec<_> = nodes
        .iter()
        .map(|n| match n {
            Node::Atom {
                text,
                class,
                variant,
            } => (text.as_str(), *class, *variant),
            other => panic!("{other:?}"),
        })
        .collect();
    assert_eq!(
        summary,
        [
            ("α", Class::Ord, Variant::Normal),
            ("+", Class::Bin, Variant::Normal),
            ("Γ", Class::Ord, Variant::Upright),
            ("≤", Class::Rel, Variant::Upright),
            ("x", Class::Ord, Variant::Normal),
            (",", Class::Punct, Variant::Normal),
            ("∞", Class::Ord, Variant::Upright),
        ]
    );
    // Digits group; a minus sign is a real minus.
    let nodes = parsed("-3.14");
    assert_eq!(atom_text(&nodes[0]), "−");
    assert_eq!(atom_text(&nodes[1]), "3.14");
    // Unicode typed directly keeps its meaning.
    assert!(matches!(
        &parsed("a ≤ b")[1],
        Node::Atom {
            class: Class::Rel,
            ..
        }
    ));
    assert!(matches!(&parsed("∑ x")[0], Node::Op { symbol: true, .. }));
}

#[test]
fn fractions_and_binomials_parse_with_their_styles() {
    let [Node::Frac {
        num,
        den,
        rule: true,
        style: None,
        ..
    }] = parsed(r"\frac{a+b}{2}").as_slice()
    else {
        panic!()
    };
    assert_eq!(num.len(), 3);
    assert_eq!(atom_text(&den[0]), "2");
    assert!(matches!(
        parsed(r"\dfrac12").as_slice(),
        [Node::Frac {
            style: Some(Style::Display),
            ..
        }]
    ));
    assert!(matches!(
        parsed(r"\tfrac{1}{2}").as_slice(),
        [Node::Frac {
            style: Some(Style::Text),
            ..
        }]
    ));
    let [Node::Frac {
        rule: false,
        open,
        close,
        ..
    }] = parsed(r"\binom{n}{k}").as_slice()
    else {
        panic!()
    };
    assert_eq!((open.as_str(), close.as_str()), ("(", ")"));
    // The infix form.
    let [Node::Group(inner)] = parsed(r"{a \over b}").as_slice() else {
        panic!()
    };
    assert!(matches!(inner.as_slice(), [Node::Frac { rule: true, .. }]));
}

#[test]
fn scripts_attach_to_the_previous_atom_in_either_order() {
    for tex in ["x^2_i", "x_i^2"] {
        let [Node::Scripts { base, sup, sub }] = parsed(tex).as_slice() else {
            panic!("{tex}")
        };
        assert_eq!(atom_text(base), "x");
        assert_eq!(atom_text(&sup.as_ref().unwrap()[0]), "2");
        assert_eq!(atom_text(&sub.as_ref().unwrap()[0]), "i");
    }
    // A script takes one token: x^12 raises only the 1.
    let nodes = parsed("x^12");
    assert_eq!(nodes.len(), 2);
    assert_eq!(atom_text(&nodes[1]), "2");
    // Primes are superscripts and join a following one.
    let [Node::Scripts { sup: Some(sup), .. }] = parsed("x'^2").as_slice() else {
        panic!()
    };
    assert_eq!(sup.len(), 2);
    assert_eq!(atom_text(&sup[0]), "′");
    // A script with no base gets an empty one; a double script starts anew.
    assert!(matches!(
        parsed("^2").as_slice(),
        [Node::Scripts { base, .. }] if matches!(**base, Node::Group(ref g) if g.is_empty())
    ));
    assert_eq!(parsed("x^2^3").len(), 2);
    // Only the letter before the script carries it, not the whole word.
    let nodes = parsed("ab^2");
    assert_eq!(atom_text(&nodes[0]), "a");
    assert!(matches!(&nodes[1], Node::Scripts { .. }));
}

#[test]
fn roots_take_an_optional_index() {
    assert!(matches!(
        parsed(r"\sqrt{x}").as_slice(),
        [Node::Sqrt { index: None, body }] if body.len() == 1
    ));
    let [Node::Sqrt {
        index: Some(index),
        body,
    }] = parsed(r"\sqrt[3]{x+1}").as_slice()
    else {
        panic!()
    };
    assert_eq!(atom_text(&index[0]), "3");
    assert_eq!(body.len(), 3);
}

#[test]
fn big_operators_and_names_carry_their_limit_rules() {
    let limits = |tex: &str| {
        let nodes = parsed(tex);
        let op = match &nodes[0] {
            Node::Scripts { base, .. } => base.as_ref().clone(),
            other => other.clone(),
        };
        match op {
            Node::Op {
                limits,
                symbol,
                integral,
                ..
            } => (limits, symbol, integral),
            other => panic!("{other:?}"),
        }
    };
    assert_eq!(limits(r"\sum_{i=1}^n"), (Limits::Auto, true, false));
    assert_eq!(limits(r"\int_0^1"), (Limits::Beside, true, true));
    assert_eq!(limits(r"\oint"), (Limits::Beside, true, true));
    assert_eq!(limits(r"\prod"), (Limits::Auto, true, false));
    assert_eq!(limits(r"\lim_{x\to 0}"), (Limits::Auto, false, false));
    assert_eq!(limits(r"\sin x"), (Limits::Beside, false, false));
    assert_eq!(limits(r"\int\limits_0^1"), (Limits::Above, true, true));
    assert_eq!(limits(r"\sum\nolimits_i"), (Limits::Beside, true, false));
    assert_eq!(
        limits(r"\operatorname*{argmax}_x"),
        (Limits::Auto, false, false)
    );
    assert!(matches!(
        &parsed(r"\operatorname{rank} A")[0],
        Node::Op { text, limits: Limits::Beside, .. } if text == "rank"
    ));
}

#[test]
fn left_right_middle_and_fixed_size_delimiters() {
    let [Node::Fenced { open, body, close }] = parsed(r"\left( \frac{a}{b} \right]").as_slice()
    else {
        panic!()
    };
    assert_eq!((open.as_str(), close.as_str()), ("(", "]"));
    assert!(matches!(body.as_slice(), [Node::Frac { .. }]));
    let [Node::Fenced { open, body, close }] = parsed(r"\left\{ x \middle| y \right.").as_slice()
    else {
        panic!()
    };
    assert_eq!((open.as_str(), close.as_str()), ("{", ""));
    assert!(body
        .iter()
        .any(|n| matches!(n, Node::Middle(d) if d == "|")));
    assert!(matches!(
        parsed(r"\left\langle v \right\rangle").as_slice(),
        [Node::Fenced { open, close, .. }] if open == "⟨" && close == "⟩"
    ));
    assert!(matches!(
        parsed(r"\Bigl( x \Bigr)").as_slice(),
        [
            Node::Big {
                size: 2,
                class: Class::Open,
                ..
            },
            _,
            Node::Big {
                size: 2,
                class: Class::Close,
                ..
            }
        ]
    ));
}

#[test]
fn matrices_cases_and_aligned_rows_split_on_ampersands_and_breaks() {
    let array = |tex: &str| match parsed(tex).first() {
        Some(Node::Array(a)) => (**a).clone(),
        other => panic!("{tex}: {other:?}"),
    };
    let m = array(r"\begin{pmatrix} 1 & 2 \\ 3 & 4 \end{pmatrix}");
    assert_eq!(m.kind, ArrayKind::Matrix);
    assert_eq!((m.open.as_str(), m.close.as_str()), ("(", ")"));
    assert_eq!(m.rows.len(), 2);
    assert!(m.rows.iter().all(|r| r.len() == 2));
    assert_eq!(atom_text(&m.rows[1][0][0]), "3");
    for (env, open, close) in [
        ("bmatrix", "[", "]"),
        ("vmatrix", "|", "|"),
        ("Vmatrix", "‖", "‖"),
        ("Bmatrix", "{", "}"),
        ("matrix", "", ""),
    ] {
        let a = array(&format!(r"\begin{{{env}}} a & b \end{{{env}}}"));
        assert_eq!((a.open.as_str(), a.close.as_str()), (open, close), "{env}");
    }
    let c = array(r"\begin{cases} 1 & x > 0 \\ 0 & \text{otherwise} \end{cases}");
    assert_eq!((c.kind.clone(), c.open.as_str()), (ArrayKind::Cases, "{"));
    assert_eq!(c.rows.len(), 2);
    let a = array(r"\begin{aligned} a &= b + c \\ &= d \\ \end{aligned}");
    assert_eq!(a.kind, ArrayKind::Aligned);
    assert_eq!(a.rows.len(), 2, "a trailing \\\\ adds no empty row");
    let spec = array(r"\begin{array}{lc|r} 1 & 2 & 3 \end{array}");
    assert_eq!(spec.kind, ArrayKind::Array(vec!['l', 'c', 'r']));
    // `\\` and `&` outside an environment make an implicit table.
    assert_eq!(array(r"a \\ b").kind, ArrayKind::Gathered);
    assert_eq!(array(r"a &= b \\ c &= d").kind, ArrayKind::Aligned);
}

#[test]
fn accents_fonts_text_and_operator_names() {
    for (tex, kind) in [
        (r"\hat x", Accent::Hat),
        (r"\bar{x}", Accent::Bar),
        (r"\vec v", Accent::Vec),
        (r"\dot y", Accent::Dot),
        (r"\ddot y", Accent::DDot),
        (r"\tilde n", Accent::Tilde),
        (r"\widehat{AB}", Accent::WideHat),
        (r"\overline{z+1}", Accent::Overline),
        (r"\underline{w}", Accent::Underline),
    ] {
        assert!(
            matches!(parsed(tex).as_slice(), [Node::Accent { kind: k, .. }] if *k == kind),
            "{tex}"
        );
    }
    let variant = |tex: &str| match parsed(tex).as_slice() {
        [Node::Group(inner)] => match inner.as_slice() {
            [Node::Atom { variant, .. }] => *variant,
            other => panic!("{other:?}"),
        },
        other => panic!("{other:?}"),
    };
    assert_eq!(variant(r"\mathrm{d}"), Variant::Upright);
    assert_eq!(variant(r"\mathbf{v}"), Variant::Bold);
    assert_eq!(variant(r"\mathbb{R}"), Variant::DoubleStruck);
    assert_eq!(variant(r"\mathcal{L}"), Variant::Script);
    assert_eq!(variant(r"\mathfrak{g}"), Variant::Fraktur);
    // Letters in one face join into one run.
    assert!(matches!(
        parsed(r"\mathrm{max}").as_slice(),
        [Node::Group(inner)] if matches!(inner.as_slice(), [Node::Atom { text, .. }] if text == "max")
    ));
    assert!(matches!(
        parsed(r"\text{if } x").as_slice(),
        [Node::Text { text, bold: false, italic: false }, Node::Atom { .. }] if text == "if "
    ));
    // Math inside text is math again.
    let nodes = parsed(r"\text{for $x>0$ only}");
    assert!(matches!(&nodes[1], Node::Group(inner) if inner.len() == 3));
    assert!(matches!(
        &parsed(r"\textbf{Note}")[0],
        Node::Text { bold: true, .. }
    ));
    assert!(matches!(&parsed(r"\log n")[0], Node::Op { text, symbol: false, .. } if text == "log"));
}

#[test]
fn spacing_commands_become_spaces_in_em() {
    let spaces: Vec<f32> = parsed(r"a\,b\:c\;d\quad e\qquad f\!g\ h~i\hspace{2em}j\kern-1mu k")
        .iter()
        .filter_map(|n| match n {
            Node::Space(em) => Some(*em),
            _ => None,
        })
        .collect();
    let expected = [
        3.0 / 18.0,
        4.0 / 18.0,
        5.0 / 18.0,
        1.0,
        2.0,
        -3.0 / 18.0,
        0.333,
        0.333,
        2.0,
        -1.0 / 18.0,
    ];
    assert_eq!(spaces.len(), expected.len(), "{spaces:?}");
    for (got, want) in spaces.iter().zip(expected) {
        assert!((got - want).abs() < 1e-4, "{spaces:?}");
    }
}

#[test]
fn unknown_and_malformed_input_is_kept_readable() {
    assert_eq!(parsed(r"\foo x")[0], Node::Unknown(r"\foo".into()));
    // Missing and stray braces, lone `\right`, unmatched `\end`.
    for tex in [
        r"\frac{a",
        r"}}x{{",
        r"\left( x",
        r"x \right)",
        r"\begin{pmatrix} a & b",
        r"\end{pmatrix} x",
        r"\sqrt[",
        r"x^",
        r"_",
        r"\\ \\ & &",
        r"\left",
        r"\begin{weird} a \end{weird}",
        r"\color",
        r"\text{unclosed",
        r"\operatorname",
        r"\not",
        r"\xrightarrow[",
        "\\",
        "$",
        "%comment only",
    ] {
        parse::parse(tex).unwrap_or_else(|e| panic!("{tex}: {e:?}"));
    }
    assert!(matches!(
        parsed(r"\begin{weird} a \end{weird}")[0],
        Node::Unknown(ref s) if s == r"\begin{weird}"
    ));
    assert!(matches!(parsed(r"\not=")[0], Node::Atom { ref text, .. } if text == "≠"));
}

#[test]
fn hard_limits_fail_instead_of_running_away() {
    assert_eq!(
        parse::parse(&"x".repeat(parse::MAX_SOURCE + 1)),
        Err(Limit::Size)
    );
    assert_eq!(
        parse::parse(&format!("{}x{}", "{".repeat(200), "}".repeat(200))),
        Err(Limit::Depth)
    );
    assert_eq!(parse::parse(&r"\sqrt".repeat(200)), Err(Limit::Depth));
    assert_eq!(parse::parse(&"x+".repeat(3_000)), Err(Limit::Tokens));
    assert_eq!(parse::parse(&"&".repeat(2_000)), Err(Limit::Cells));
    // Within the limits, deep but reasonable nesting is fine.
    parse::parse(&format!("{}x{}", "{".repeat(20), "}".repeat(20))).unwrap();
}

/// A small deterministic generator for fuzzing.
struct Lcg(u64);
impl Lcg {
    fn next(&mut self) -> usize {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (self.0 >> 33) as usize
    }
}

const PIECES: &[&str] = &[
    "x",
    "2",
    "+",
    "=",
    "{",
    "}",
    "^",
    "_",
    "\\frac",
    "\\sqrt",
    "[",
    "]",
    "\\left(",
    "\\right)",
    "\\middle|",
    "&",
    "\\\\",
    "\\begin{pmatrix}",
    "\\end{pmatrix}",
    "\\begin{aligned}",
    "\\end{aligned}",
    "\\text{a$b$}",
    "\\hat",
    "\\sum",
    "\\int",
    "\\limits",
    "'",
    "\\alpha",
    "\\over",
    "\\displaystyle",
    "\\color{red}",
    "\\not",
    "\\overbrace",
    "\\xrightarrow",
    "\\operatorname",
    "\\big(",
    "\\,",
    "\\!",
    "%",
    "\\",
    " ",
    "\\mathbb",
    "\\binom",
    "\\cases",
    "\\begin{cases}",
    "\\end{cases}",
    "\\boxed",
    "\\phantom",
    "\\cancel",
    "\\unknown",
];

#[test]
fn random_input_never_panics_in_parse_layout_or_mathml() {
    let mut rng = Lcg(7);
    let mut sources = Vec::new();
    for _ in 0..1_500 {
        let len = rng.next() % 24;
        let tex: String = (0..len)
            .map(|_| PIECES[rng.next() % PIECES.len()])
            .collect();
        let _ = parse::parse(&tex);
        let _ = mathml(&tex, rng.next() % 2 == 0);
        let _ = render(&tex);
        sources.push(tex);
    }
    for app_fonts in [false, true] {
        with_fonts(app_fonts, |fonts| {
            let kit = Kit::new(fonts, 17.0, Color32::BLACK, Color32::GRAY);
            for (i, tex) in sources.iter().enumerate().take(300) {
                if let Ok(nodes) = parse::parse(tex) {
                    let _ = layout::typeset(fonts, &kit, &nodes, i % 2 == 0);
                }
            }
        });
    }
}

// ---------------------------------------------------------------- layout

/// Run `f` with egui's fonts: the app's (math face included where the system
/// has it) or egui's defaults (the interface-face fallback).
fn with_fonts<R>(app_fonts: bool, f: impl FnOnce(&egui::epaint::Fonts) -> R) -> R {
    let ctx = egui::Context::default();
    if app_fonts {
        ctx.set_fonts(super::super::fonts::definitions());
    }
    let mut f = Some(f);
    let mut out = None;
    let _ = ctx.run(egui::RawInput::default(), |ctx| {
        if let Some(f) = f.take() {
            out = Some(ctx.fonts(f));
        }
    });
    out.expect("one frame ran")
}

fn typeset(fonts: &egui::epaint::Fonts, tex: &str, display: bool) -> MBox {
    let kit = Kit::new(fonts, 20.0, Color32::BLACK, Color32::GRAY);
    layout::typeset(fonts, &kit, &parsed(tex), display).expect("fits")
}

/// One glyph run: text, left, right, baseline and font size.
type Run = (String, f32, f32, f32, f32);

fn runs(b: &MBox) -> Vec<Run> {
    b.items
        .iter()
        .filter_map(|item| match item {
            Item::Text { pos, galley } => {
                let row = galley.rows.first()?;
                let baseline = pos.y + row.glyphs.first()?.pos.y;
                let size = galley.job.sections.first()?.format.font_id.size;
                Some((
                    galley.job.text.clone(),
                    pos.x,
                    pos.x + row.rect.width(),
                    baseline,
                    size,
                ))
            }
            _ => None,
        })
        .collect()
}
fn run<'a>(runs: &'a [Run], text: &str) -> &'a Run {
    runs.iter()
        .find(|r| r.0 == text || r.0 == styled(text))
        .unwrap_or_else(|| panic!("no run {text:?} in {runs:?}"))
}
/// The italic math letters used when the math face is present.
fn styled(text: &str) -> String {
    text.chars()
        .map(|c| parse::styled_char(c, Variant::Normal).unwrap_or(c))
        .collect()
}

#[test]
fn a_fraction_is_taller_than_a_symbol_at_the_same_size() {
    for app_fonts in [false, true] {
        with_fonts(app_fonts, |fonts| {
            let symbol = typeset(fonts, "a", false);
            for display in [false, true] {
                let frac = typeset(fonts, r"\frac{a}{b}", display);
                assert!(
                    frac.height() > symbol.height() * 1.6,
                    "{} vs {}",
                    frac.height(),
                    symbol.height()
                );
                // Numerator above the rule, denominator below.
                let r = runs(&frac);
                assert!(run(&r, "a").3 < 0.0 && run(&r, "b").3 > 0.0);
                assert!(frac
                    .items
                    .iter()
                    .any(|i| matches!(i, Item::Line { a, b, .. } if (a.y - b.y).abs() < 1e-3)));
            }
            // Display fractions are larger than text ones.
            assert!(
                typeset(fonts, r"\frac{a}{b}", true).height()
                    > typeset(fonts, r"\frac{a}{b}", false).height()
            );
        });
    }
}

#[test]
fn a_superscript_sits_above_the_baseline_and_is_smaller() {
    for app_fonts in [false, true] {
        with_fonts(app_fonts, |fonts| {
            let b = typeset(fonts, "x^2", false);
            let r = runs(&b);
            let (x, two) = (run(&r, "x"), run(&r, "2"));
            assert!(
                two.3 < x.3 - 5.0,
                "superscript baseline {} vs {}",
                two.3,
                x.3
            );
            assert!(two.4 < x.4, "script size {} vs {}", two.4, x.4);
            assert!(two.1 >= x.2 - 0.5, "superscript after the base");
            let b = typeset(fonts, "x_i", false);
            let r = runs(&b);
            assert!(run(&r, "i").3 > run(&r, "x").3 + 2.0);
            // Both scripts stack at the same x.
            let b = typeset(fonts, "x_i^2", false);
            let r = runs(&b);
            let (i, two) = (run(&r, "i"), run(&r, "2"));
            assert!(two.3 < 0.0 && i.3 > 0.0);
            assert!((two.1 - i.1).abs() < 3.0);
        });
    }
}

#[test]
fn display_limits_go_above_and_below_while_inline_ones_go_beside() {
    for app_fonts in [false, true] {
        with_fonts(app_fonts, |fonts| {
            let display = typeset(fonts, r"\sum_{i=1}^{n} i", true);
            let r = runs(&display);
            let sum = run(&r, "∑");
            let n = run(&r, "n");
            assert!(n.1 < sum.2 && n.2 > sum.1, "n is over the sum: {r:?}");
            let sum_top = display
                .items
                .iter()
                .find_map(|i| match i {
                    Item::Text { pos, galley } if galley.job.text == "∑" => {
                        Some(pos.y + galley.mesh_bounds.min.y)
                    }
                    _ => None,
                })
                .unwrap();
            assert!(n.3 < sum_top, "n above the sum");
            let below: Vec<_> = r.iter().filter(|x| x.3 > sum.3 + 5.0).collect();
            assert!(below.len() >= 2, "i=1 below the sum: {r:?}");
            let inline = typeset(fonts, r"\sum_{i=1}^{n} i", false);
            let r = runs(&inline);
            let (sum, n) = (run(&r, "∑"), run(&r, "n"));
            assert!(n.1 >= sum.2 - 0.5, "n beside the sum: {r:?}");
            // The display sum is larger and the whole is taller.
            assert!(display.height() > inline.height());
            // Operator names with limits follow the same rule.
            let lim = typeset(fonts, r"\lim_{x \to 0} f", true);
            let r = runs(&lim);
            assert!(run(&r, "x").3 > run(&r, "lim").3 + 5.0);
            // Integrals keep their limits beside even in display style.
            let int = typeset(fonts, r"\int_0^1 f", true);
            let r = runs(&int);
            assert!(run(&r, "1").1 > run(&r, "∫").1 + 3.0);
        });
    }
}

#[test]
fn matrix_columns_align_and_aligned_relations_line_up() {
    for app_fonts in [false, true] {
        with_fonts(app_fonts, |fonts| {
            let m = typeset(
                fonts,
                r"\begin{pmatrix} 1 & 22 \\ 333 & 4 \end{pmatrix}",
                false,
            );
            let r = runs(&m);
            let center = |t: &str| {
                let run = run(&r, t);
                (run.1 + run.2) / 2.0
            };
            assert!((center("1") - center("333")).abs() < 0.6);
            assert!((center("22") - center("4")).abs() < 0.6);
            assert!(center("22") > center("333"));
            assert!(run(&r, "333").3 > run(&r, "1").3 + 5.0, "rows stack");
            // Matrices are centred on the math axis.
            assert!(m.ascent > 0.0 && m.descent > 0.0);
            let a = typeset(
                fonts,
                r"\begin{aligned} a &= b \\ ccc &= d \end{aligned}",
                true,
            );
            let r = runs(&a);
            let equals: Vec<_> = r.iter().filter(|x| x.0 == "=").collect();
            assert_eq!(equals.len(), 2);
            assert!((equals[0].1 - equals[1].1).abs() < 0.6, "the = signs align");
            assert!(
                (run(&r, "a").2 - run(&r, "ccc").2).abs() < 0.6,
                "left column right-aligned"
            );
            // The relation keeps its space from the left column.
            assert!(equals[0].1 > run(&r, "a").2 + 2.0);
            let c = typeset(fonts, r"\begin{cases} 1 & x \\ 222 & y \end{cases}", false);
            let r = runs(&c);
            assert!(
                (run(&r, "1").1 - run(&r, "222").1).abs() < 0.6,
                "cases are left-aligned"
            );
        });
    }
}

/// The vertical extent of the first delimiter in a box.
fn delimiter_height(b: &MBox) -> f32 {
    b.items
        .iter()
        .find_map(|item| match item {
            Item::Fill { left, right, .. } => {
                let (lo, hi) = left
                    .iter()
                    .chain(right)
                    .fold((f32::MAX, f32::MIN), |(lo, hi), p| {
                        (lo.min(p.y), hi.max(p.y))
                    });
                Some(hi - lo)
            }
            Item::Path { points, .. } => {
                let (lo, hi) = points.iter().fold((f32::MAX, f32::MIN), |(lo, hi), p| {
                    (lo.min(p.y), hi.max(p.y))
                });
                Some(hi - lo)
            }
            Item::Text { galley, .. } if galley.job.text == "(" || galley.job.text == "[" => {
                Some(galley.mesh_bounds.height())
            }
            _ => None,
        })
        .expect("a delimiter")
}

#[test]
fn delimiters_grow_with_their_contents() {
    for app_fonts in [false, true] {
        with_fonts(app_fonts, |fonts| {
            let small = typeset(fonts, r"\left( x \right)", true);
            let tall = typeset(
                fonts,
                r"\left( \frac{\frac{a}{b}}{\frac{c}{d}} \right)",
                true,
            );
            let taller = typeset(
                fonts,
                r"\left[ \begin{matrix} 1 \\ 2 \\ 3 \\ 4 \end{matrix} \right]",
                true,
            );
            let (s, t, u) = (
                delimiter_height(&small),
                delimiter_height(&tall),
                delimiter_height(&taller),
            );
            assert!(t > s * 1.8, "{s} → {t}");
            assert!(u > t, "{t} → {u}");
            // A grown delimiter covers its contents.
            assert!(t >= tall.height() * 0.85, "{t} vs {}", tall.height());
            // Fixed sizes grow step by step.
            let sizes: Vec<f32> = [r"\big(", r"\Big(", r"\bigg(", r"\Bigg("]
                .iter()
                .map(|tex| typeset(fonts, tex, false).height())
                .collect();
            assert!(sizes.windows(2).all(|w| w[1] > w[0]), "{sizes:?}");
        });
    }
}

#[test]
fn roots_accents_and_unknown_commands_draw_their_parts() {
    for app_fonts in [false, true] {
        with_fonts(app_fonts, |fonts| {
            let body = typeset(fonts, "x+1", false);
            let root = typeset(fonts, r"\sqrt{x+1}", false);
            assert!(root.ascent > body.ascent && root.width > body.width);
            assert!(root.items.iter().any(|i| matches!(i, Item::Path { .. })));
            let indexed = typeset(fonts, r"\sqrt[3]{x+1}", false);
            assert!(runs(&indexed).iter().any(|r| r.0 == "3" && r.4 < 15.0));
            for (tex, base) in [
                (r"\hat x", "x"),
                (r"\vec v", "v"),
                (r"\bar y", "y"),
                (r"\tilde n", "n"),
                (r"\overline{ab}", "ab"),
            ] {
                let b = typeset(fonts, tex, false);
                let plain = typeset(fonts, base, false);
                assert!(b.ascent > plain.ascent, "{tex}");
            }
            assert!(typeset(fonts, r"\dot x", false)
                .items
                .iter()
                .any(|i| matches!(i, Item::Dot { .. })));
            let unknown = typeset(fonts, r"\foo", false);
            let Item::Text { galley, .. } = &unknown.items[0] else {
                panic!()
            };
            assert_eq!(galley.job.text, r"\foo");
            assert_eq!(galley.job.sections[0].format.color, Color32::GRAY);
            // Spacing: a relation gets thick spaces, a thin space adds width.
            let tight = typeset(fonts, "ab", false).width;
            let spaced = typeset(fonts, r"a\,b", false).width;
            assert!(spaced > tight + 2.0);
            let rel = typeset(fonts, "a=b", false);
            let r = runs(&rel);
            assert!(run(&r, "=").1 > run(&r, "a").2 + 3.0);
            // A leading minus is a sign, not a binary operator.
            let sign = typeset(fonts, "-a", false);
            let r = runs(&sign);
            assert!(run(&r, "a").1 - run(&r, "−").2 < 1.0);
        });
    }
}

#[test]
fn math_letters_use_the_math_face_when_present() {
    with_fonts(true, |fonts| {
        let has_face = fonts
            .families()
            .contains(&egui::FontFamily::Name(FAMILY.into()));
        let b = typeset(fonts, r"x + \mathbb{R} + \mathbf{v}", false);
        let texts: Vec<String> = runs(&b).into_iter().map(|r| r.0).collect();
        if has_face {
            assert!(texts.contains(&"𝑥".to_string()), "{texts:?}");
            assert!(texts.contains(&"ℝ".to_string()), "{texts:?}");
            assert!(texts.contains(&"𝐯".to_string()), "{texts:?}");
        } else {
            assert!(texts.contains(&"x".to_string()), "{texts:?}");
        }
    });
    // Without the face, letters are slanted by egui instead.
    with_fonts(false, |fonts| {
        let b = typeset(fonts, "x", false);
        let Item::Text { galley, .. } = &b.items[0] else {
            panic!()
        };
        assert_eq!(galley.job.text, "x");
        assert!(galley.job.sections[0].format.italics);
    });
}

// ---------------------------------------------------------------- MathML

#[test]
fn mathml_writes_the_tree_with_a_tex_annotation() {
    let x2 = mathml("x^2", false);
    assert_eq!(
        x2,
        "<math xmlns=\"http://www.w3.org/1998/Math/MathML\"><semantics><mrow><msup><mi>x</mi><mn>2</mn></msup></mrow><annotation encoding=\"application/x-tex\">x^2</annotation></semantics></math>"
    );
    let frac = mathml(r"\frac{a+b}{2}", true);
    assert!(frac.contains("display=\"block\""));
    assert!(frac.contains("<mfrac><mrow><mi>a</mi><mo>+</mo><mi>b</mi></mrow><mn>2</mn></mfrac>"));
    let sum = mathml(r"\sum_{i=1}^{n} i^2", true);
    assert!(sum.contains(
        "<munderover><mo largeop=\"true\" movablelimits=\"true\">∑</mo><mrow><mi>i</mi><mo>=</mo><mn>1</mn></mrow><mi>n</mi></munderover>"
    ), "{sum}");
    let int = mathml(r"\int_0^1 f", false);
    assert!(
        int.contains(
            "<msubsup><mo largeop=\"true\" movablelimits=\"false\">∫</mo><mn>0</mn><mn>1</mn></msubsup>"
        ),
        "{int}"
    );
    assert!(mathml(r"\sqrt[3]{x}", false).contains("<mroot><mi>x</mi><mn>3</mn></mroot>"));
    assert!(mathml(r"\sqrt{x}", false).contains("<msqrt><mi>x</mi></msqrt>"));
    let matrix = mathml(r"\begin{pmatrix} a & b \\ c & d \end{pmatrix}", true);
    assert!(matrix.contains("<mtable columnalign=\"center center\">"));
    assert_eq!(matrix.matches("<mtr>").count(), 2);
    assert_eq!(matrix.matches("<mtd").count(), 4);
    assert!(
        matrix.contains("form=\"prefix\">(</mo>") && matrix.contains("form=\"postfix\">)</mo>")
    );
    let fenced = mathml(r"\left( \frac{1}{x} \right)", false);
    assert!(fenced.contains("stretchy=\"true\""));
    assert!(mathml(r"\hat{x}", false)
        .contains("<mover accent=\"true\"><mi>x</mi><mo stretchy=\"false\">^</mo></mover>"));
    assert!(mathml(r"\mathbb{R}", false).contains("<mi>ℝ</mi>"));
    let greek = mathml(r"\alpha + \Gamma", false);
    assert!(
        greek.contains("<mi>α</mi><mo>+</mo><mi mathvariant=\"normal\">Γ</mi>"),
        "{greek}"
    );
    assert!(mathml(r"\text{if } x", false).contains("<mtext>if </mtext>"));
    assert!(mathml(r"\sin x", false).contains("<mi>sin</mi><mspace"));
    assert!(mathml(r"\foo", false).contains("<mtext style=\"color:#7a8698\">\\foo</mtext>"));
    // Source text is escaped in the annotation.
    assert!(mathml("a < b & c", false)
        .contains("<annotation encoding=\"application/x-tex\">a &lt; b &amp; c</annotation>"));
    // Over the limits: the Unicode reading as text, still with its source.
    let huge = mathml(&"x".repeat(parse::MAX_SOURCE + 1), false);
    assert!(huge.contains("<mtext>xxxx") && huge.contains("<annotation"));
}

// ---------------------------------------------------------------- widget

/// Run one frame that draws `add` in a central panel.
fn frame(ctx: &egui::Context, add: impl FnMut(&mut egui::Ui)) -> egui::FullOutput {
    let mut add = add;
    ctx.run(
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(600.0, 800.0),
            )),
            ..Default::default()
        },
        |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| add(ui));
        },
    )
}

#[test]
fn the_widget_centres_display_math_caches_layouts_and_falls_back() {
    let ctx = egui::Context::default();
    ctx.set_fonts(super::super::fonts::definitions());
    let mut seen = Vec::new();
    for _ in 0..2 {
        frame(&ctx, |ui| {
            let response = math(ui, r"\frac{a}{b}", true, 18.0);
            let formula = prepare(ui, r"\frac{a}{b}", true, 18.0);
            seen.push((response.rect, Arc::as_ptr(&formula)));
            assert!(!formula.fallback);
        });
    }
    // Same layout object from the cache on the next frame.
    assert_eq!(seen[0].1, seen[1].1);
    assert!(seen[1].0.width() > 500.0, "display math spans the row");
    // Changing size or display lays out again.
    frame(&ctx, |ui| {
        let a = prepare(ui, "x", false, 17.0);
        let b = prepare(ui, "x", false, 18.0);
        let c = prepare(ui, "x", true, 17.0);
        assert!(!Arc::ptr_eq(&a, &b) && !Arc::ptr_eq(&a, &c));
    });
    // Over the limits: today's Unicode text, never a panic.
    frame(&ctx, |ui| {
        for tex in [
            "x".repeat(parse::MAX_SOURCE + 10),
            format!("{}x{}", "{".repeat(400), "}".repeat(400)),
            "x+".repeat(5_000),
        ] {
            let formula = prepare(ui, &tex, false, 17.0);
            assert!(formula.fallback);
            math(ui, &tex, false, 17.0);
            math(ui, &tex, true, 17.0);
        }
        let ok = prepare(ui, r"\frac{1}{2}", false, 17.0);
        assert!(!ok.fallback);
    });
}

/// Baselines of every glyph run painted in `output`: (text, x, baseline).
fn painted_baselines(output: &egui::FullOutput) -> Vec<(String, f32, f32)> {
    fn visit(shape: &egui::Shape, out: &mut Vec<(String, f32, f32)>) {
        match shape {
            egui::Shape::Text(t) => {
                if let Some(glyph) = t.galley.rows.first().and_then(|r| r.glyphs.first()) {
                    out.push((t.galley.job.text.clone(), t.pos.x, t.pos.y + glyph.pos.y));
                }
            }
            egui::Shape::Vec(shapes) => shapes.iter().for_each(|s| visit(s, out)),
            _ => {}
        }
    }
    let mut out = Vec::new();
    for clipped in &output.shapes {
        visit(&clipped.shape, &mut out);
    }
    out
}

#[test]
fn words_keep_their_trailing_spaces() {
    let split: Vec<&str> = super::words(" a quick  fox ").collect();
    assert_eq!(split, [" ", "a ", "quick  ", "fox "]);
    assert_eq!(super::words("").count(), 0);
    assert_eq!(super::words("one").collect::<Vec<_>>(), ["one"]);
}

#[test]
fn inline_math_in_a_paragraph_shares_the_text_baseline() {
    use super::super::reader::{draw_read_block, read_blocks, ReadNavigation};
    for app_fonts in [false, true] {
        let ctx = egui::Context::default();
        if app_fonts {
            ctx.set_fonts(super::super::fonts::definitions());
        }
        let blocks = read_blocks(
            "Energy $E = mc^2$ and a ratio $\\frac{a}{b}$ sit on the line of this ~~sentence~~, which goes on long enough to wrap $y_i$ twice in a [[narrow column]] of text, and then keeps going for a third and a fourth row so that the rows can be compared.\n\nPlain paragraph.\n",
        );
        let mut output = None;
        for _ in 0..3 {
            output = Some(frame(&ctx, |ui| {
                ui.set_width(320.0);
                for block in &blocks {
                    draw_read_block(ui, block, &mut ReadNavigation::default());
                }
            }));
        }
        let output = output.unwrap();
        let painted = painted_baselines(&output);
        let find = |text: &str| {
            painted
                .iter()
                .find(|(t, _, _)| t == text || *t == styled(text))
                .unwrap_or_else(|| panic!("{text:?} not painted: {painted:?}"))
                .clone()
        };
        let energy = find("Energy ");
        let e = find("E");
        assert!(
            (energy.2 - e.2).abs() < 1.01,
            "text baseline {} vs formula {}",
            energy.2,
            e.2
        );
        assert!(e.1 > energy.1, "the formula follows the word");
        // The fraction's parts sit above and below the baseline.
        let (a, b) = (find("a"), find("b"));
        assert!(a.2 < energy.2 && b.2 > energy.2 - 2.0);
        // A formula on a wrapped row shares that row's baseline.
        let y = find("y");
        assert!(y.2 > energy.2 + 10.0, "the paragraph wrapped before y");
        let mut rows: Vec<f32> = painted
            .iter()
            .filter(|(t, _, _)| t.ends_with(' ') && t.len() > 1)
            .map(|(_, _, baseline)| *baseline)
            .collect();
        rows.sort_by(f32::total_cmp);
        rows.dedup_by(|a, b| (*a - *b).abs() < 1.01);
        assert!(rows.len() >= 3, "{rows:?}");
        assert!(
            rows.iter().any(|r| (r - y.2).abs() < 1.01),
            "{y:?} vs {rows:?}"
        );
        // Rows are evenly spaced.
        let steps: Vec<f32> = rows.windows(2).map(|w| w[1] - w[0]).collect();
        assert!(
            steps.windows(2).all(|w| (w[0] - w[1]).abs() < 1.01),
            "{steps:?}"
        );
        // Decorated words keep their own height (underlines and strikes
        // stay on the text, not at the bottom of a tall row).
        let galley_height = |text: &str| {
            fn visit(shape: &egui::Shape, text: &str, out: &mut Option<f32>) {
                match shape {
                    egui::Shape::Text(t) if t.galley.job.text == text => {
                        *out = Some(t.galley.size().y)
                    }
                    egui::Shape::Vec(shapes) => shapes.iter().for_each(|s| visit(s, text, out)),
                    _ => {}
                }
            }
            let mut out = None;
            for clipped in &output.shapes {
                visit(&clipped.shape, text, &mut out);
            }
            out.unwrap_or_else(|| panic!("{text:?} not painted"))
        };
        let plain = galley_height("Energy ");
        assert!((galley_height("narrow column") - plain).abs() < 0.5);
        assert!((galley_height("sentence") - plain).abs() < 0.5);
        // The plain paragraph keeps the one-label fast path.
        assert!(painted.iter().any(|(t, _, _)| t == "Plain paragraph."));
    }
}

/// Every coordinate of every painted piece.
fn points(b: &MBox) -> Vec<egui::Pos2> {
    b.items
        .iter()
        .flat_map(|item| match item {
            Item::Text { pos, .. } => vec![*pos],
            Item::Line { a, b, .. } => vec![*a, *b],
            Item::Path { points, .. } => points.clone(),
            Item::Fill { left, right, .. } => left.iter().chain(right).copied().collect(),
            Item::Dot { center, .. } => vec![*center],
        })
        .collect()
}

#[test]
fn every_drawn_point_is_finite_and_inside_the_box() {
    let samples = [
        r"\left( \frac{a}{b} \right)",
        r"\binom{n}{k}",
        r"\left\{ x \middle| y \right\}",
        r"\left[ \begin{matrix} 1 \\ 2 \\ 3 \end{matrix} \right]",
        r"\left\langle u \right\rangle \left\lfloor x \right\rfloor \left\lceil x \right\rceil",
        r"\left| \frac{1}{2} \right| \left\| \frac{1}{2} \right\| \left/ \frac{1}{2} \right\backslash",
        r"\Bigg( \bigg\{ \Big[ \big|",
        r"\sqrt[3]{\frac{a}{b}}",
        r"\hat x \widehat{xyz} \tilde y \vec v \dot a \ddot b \breve c \mathring d \check e \acute f \grave g",
        r"\overline{AB} \underline{CD} \overrightarrow{PQ} \overleftarrow{PQ}",
        r"\overbrace{a+b}^{n} \underbrace{c+d}_{m} \xrightarrow[below]{above} \boxed{x} \cancel{y} \not\subset",
        r"\begin{cases} 1 & x \\ 0 & y \end{cases} \begin{vmatrix} a & b \\ c & d \end{vmatrix}",
    ];
    for app_fonts in [false, true] {
        with_fonts(app_fonts, |fonts| {
            for display in [false, true] {
                for tex in samples {
                    let b = typeset(fonts, tex, display);
                    for p in points(&b) {
                        assert!(p.x.is_finite() && p.y.is_finite(), "{tex}: {p:?}");
                    }
                    // Drawn shapes stay within the box (glyph runs may
                    // overhang a little).
                    for item in &b.items {
                        if let Item::Fill { left, .. } | Item::Path { points: left, .. } = item {
                            for p in left {
                                assert!(
                                    p.y >= -b.ascent - 2.0 && p.y <= b.descent + 2.0,
                                    "{tex}: {p:?} outside {}..{}",
                                    -b.ascent,
                                    b.descent
                                );
                            }
                        }
                    }
                }
            }
        });
    }
}
