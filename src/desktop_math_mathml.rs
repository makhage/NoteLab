//! MathML for HTML export, written from the same tree the Read view
//! typesets. Browsers render it natively and keep it when printing to PDF.
//! The TeX source travels along as an `application/x-tex` annotation, and a
//! formula over the hard limits is exported as plain text.
use super::parse::{self, Accent, Array, ArrayKind, Class, Limits, Node, Style, Variant};
use std::fmt::Write;

fn escape(out: &mut String, text: &str) {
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

/// One `<math>` element for `tex`; `display` makes it a block.
pub(super) fn mathml(tex: &str, display: bool) -> String {
    let tex = tex.trim();
    let mut out = String::with_capacity(tex.len() * 8 + 160);
    out.push_str("<math xmlns=\"http://www.w3.org/1998/Math/MathML\"");
    if display {
        out.push_str(" display=\"block\"");
    }
    out.push_str("><semantics><mrow>");
    match parse::parse(tex) {
        Ok(nodes) => list(&mut out, &nodes),
        Err(_) => {
            out.push_str("<mtext>");
            escape(&mut out, &super::render(tex));
            out.push_str("</mtext>");
        }
    }
    out.push_str("</mrow><annotation encoding=\"application/x-tex\">");
    escape(&mut out, tex);
    out.push_str("</annotation></semantics></math>");
    out
}

fn list(out: &mut String, nodes: &[Node]) {
    for node in nodes {
        write_node(out, node);
    }
}

/// A list as exactly one element (`<mrow>` unless it is a single node).
fn one(out: &mut String, nodes: &[Node]) {
    match nodes {
        [node] if !matches!(node, Node::Space(_)) => write_node(out, node),
        _ => {
            out.push_str("<mrow>");
            list(out, nodes);
            out.push_str("</mrow>");
        }
    }
}

fn mo(out: &mut String, text: &str, attributes: &str) {
    out.push_str("<mo");
    out.push_str(attributes);
    out.push('>');
    escape(out, text);
    out.push_str("</mo>");
}

fn space(out: &mut String, em: f32) {
    let _ = write!(out, "<mspace width=\"{:.4}em\"/>", em);
}

fn atom(out: &mut String, text: &str, class: Class, variant: Variant) {
    let alphabetic = text.chars().all(char::is_alphabetic);
    if text.chars().all(|c| c.is_ascii_digit() || c == '.') {
        out.push_str("<mn>");
        let styled: String = text
            .chars()
            .map(|c| parse::styled_char(c, variant).unwrap_or(c))
            .collect();
        escape(out, &styled);
        out.push_str("</mn>");
        return;
    }
    if alphabetic && class == Class::Ord {
        if variant == Variant::Upright {
            let attr = if text.chars().count() == 1 {
                " mathvariant=\"normal\""
            } else {
                ""
            };
            let _ = write!(out, "<mi{attr}>");
            escape(out, text);
            out.push_str("</mi>");
            return;
        }
        // One `<mi>` per letter; styled letters as their Unicode math
        // characters (browsers italicize single plain letters themselves).
        for c in text.chars() {
            let shown = match variant {
                Variant::Normal => c,
                _ => parse::styled_char(c, variant).unwrap_or(c),
            };
            let upright_greek = variant == Variant::Normal
                && shown == c
                && !c.is_ascii_alphabetic()
                && parse::styled_char(c, Variant::Normal).is_none();
            out.push_str(if upright_greek {
                "<mi mathvariant=\"normal\">"
            } else {
                "<mi>"
            });
            let mut buf = [0u8; 4];
            escape(out, shown.encode_utf8(&mut buf));
            out.push_str("</mi>");
        }
        return;
    }
    match class {
        Class::Ord if !matches!(text, "|" | "‖" | "/" | "′" | "″" | "‴" | "∖") => {
            out.push_str("<mi>");
            escape(out, text);
            out.push_str("</mi>");
        }
        Class::Open => mo(out, text, " stretchy=\"false\" form=\"prefix\""),
        Class::Close => mo(out, text, " stretchy=\"false\" form=\"postfix\""),
        _ => mo(out, text, ""),
    }
}

fn op(out: &mut String, text: &str, symbol: bool, movable: bool) {
    if symbol {
        let _ = write!(out, "<mo largeop=\"true\" movablelimits=\"{movable}\">");
        escape(out, text);
        out.push_str("</mo>");
    } else if movable {
        out.push_str("<mo movablelimits=\"true\" form=\"prefix\">");
        escape(out, text);
        out.push_str("</mo>");
    } else {
        out.push_str("<mi>");
        escape(out, text);
        out.push_str("</mi>");
    }
}

fn delimiter(out: &mut String, d: &str, form: &str) {
    if !d.is_empty() {
        mo(
            out,
            d,
            &format!(" fence=\"true\" stretchy=\"true\" symmetric=\"true\" form=\"{form}\""),
        );
    }
}

fn scripts(out: &mut String, base: &Node, sup: Option<&[Node]>, sub: Option<&[Node]>) {
    let limits = match base {
        Node::Op { limits, .. } => *limits != Limits::Beside,
        Node::OverUnder { brace: Some(_), .. } => true,
        _ => false,
    };
    let (under, over, both) = if limits {
        ("munder", "mover", "munderover")
    } else {
        ("msub", "msup", "msubsup")
    };
    let tag = match (sub.is_some(), sup.is_some()) {
        (true, true) => both,
        (true, false) => under,
        _ => over,
    };
    let _ = write!(out, "<{tag}>");
    match base {
        Node::Op {
            text,
            symbol,
            limits: l,
            ..
        } => op(out, text, *symbol, limits && *l == Limits::Auto),
        Node::Group(nodes) if nodes.is_empty() => out.push_str("<mrow/>"),
        base => write_node(out, base),
    }
    if let Some(sub) = sub {
        one(out, sub);
    }
    if let Some(sup) = sup {
        one(out, sup);
    }
    let _ = write!(out, "</{tag}>");
    // `\sin^2 x`: a thin space after an operator name, as without scripts.
    if matches!(base, Node::Op { symbol: false, .. }) {
        space(out, 1.0 / 6.0);
    }
}

fn array(out: &mut String, a: &Array) {
    let columns = a.rows.iter().map(Vec::len).max().unwrap_or(0);
    let align = |c: usize| match &a.kind {
        ArrayKind::Cases => "left",
        ArrayKind::Aligned => {
            if c % 2 == 0 {
                "right"
            } else {
                "left"
            }
        }
        ArrayKind::Array(spec) => match spec.get(c) {
            Some('l') => "left",
            Some('r') => "right",
            _ => "center",
        },
        _ => "center",
    };
    let display = matches!(a.kind, ArrayKind::Aligned | ArrayKind::Gathered);
    out.push_str("<mrow>");
    delimiter(out, &a.open, "prefix");
    if a.kind == ArrayKind::Small {
        out.push_str("<mstyle scriptlevel=\"1\">");
    }
    let aligns: Vec<&str> = (0..columns).map(align).collect();
    let _ = write!(out, "<mtable columnalign=\"{}\">", aligns.join(" "));
    for row in &a.rows {
        out.push_str("<mtr>");
        for (c, cell) in row.iter().enumerate() {
            let mut style = format!("text-align:{}", align(c));
            if a.kind == ArrayKind::Aligned {
                style.push_str(if c % 2 == 0 {
                    ";padding-right:0"
                } else {
                    ";padding-left:0"
                });
            }
            let _ = write!(out, "<mtd style=\"{style}\">");
            if display {
                out.push_str("<mstyle displaystyle=\"true\">");
            }
            out.push_str("<mrow>");
            if a.kind == ArrayKind::Aligned && c % 2 == 1 {
                // Keeps `&=` an infix relation with its spacing.
                out.push_str("<mi></mi>");
            }
            list(out, cell);
            out.push_str("</mrow>");
            if display {
                out.push_str("</mstyle>");
            }
            out.push_str("</mtd>");
        }
        out.push_str("</mtr>");
    }
    out.push_str("</mtable>");
    if a.kind == ArrayKind::Small {
        out.push_str("</mstyle>");
    }
    delimiter(out, &a.close, "postfix");
    out.push_str("</mrow>");
}

fn accent(out: &mut String, kind: Accent, body: &[Node]) {
    let (mark, stretchy) = match kind {
        Accent::Hat => ("^", false),
        Accent::WideHat => ("^", true),
        Accent::Check => ("ˇ", false),
        Accent::Tilde => ("~", false),
        Accent::WideTilde => ("~", true),
        Accent::Acute => ("´", false),
        Accent::Grave => ("`", false),
        Accent::Dot => ("˙", false),
        Accent::DDot => ("¨", false),
        Accent::Breve => ("˘", false),
        Accent::Ring => ("˚", false),
        Accent::Bar => ("¯", false),
        Accent::Vec => ("→", false),
        Accent::Overline | Accent::Underline => ("‾", true),
        Accent::RightArrow => ("→", true),
        Accent::LeftArrow => ("←", true),
        Accent::LeftRightArrow => ("↔", true),
    };
    let under = kind == Accent::Underline;
    out.push_str(if under {
        "<munder accentunder=\"true\">"
    } else {
        "<mover accent=\"true\">"
    });
    one(out, body);
    mo(
        out,
        if under { "_" } else { mark },
        &format!(" stretchy=\"{stretchy}\""),
    );
    out.push_str(if under { "</munder>" } else { "</mover>" });
}

fn write_node(out: &mut String, node: &Node) {
    match node {
        Node::Atom {
            text,
            class,
            variant,
        } => atom(out, text, *class, *variant),
        Node::Op { text, symbol, .. } => {
            op(out, text, *symbol, false);
            if !symbol {
                space(out, 1.0 / 6.0);
            }
        }
        Node::Group(nodes) => {
            out.push_str("<mrow>");
            list(out, nodes);
            out.push_str("</mrow>");
        }
        Node::Frac {
            num,
            den,
            rule,
            style,
            open,
            close,
        } => {
            out.push_str("<mrow>");
            if let Some(style) = style {
                let _ = write!(
                    out,
                    "<mstyle displaystyle=\"{}\">",
                    *style == Style::Display
                );
            }
            delimiter(out, open, "prefix");
            out.push_str(if *rule {
                "<mfrac>"
            } else {
                "<mfrac linethickness=\"0\">"
            });
            one(out, num);
            one(out, den);
            out.push_str("</mfrac>");
            delimiter(out, close, "postfix");
            if style.is_some() {
                out.push_str("</mstyle>");
            }
            out.push_str("</mrow>");
        }
        Node::Scripts { base, sup, sub } => scripts(out, base, sup.as_deref(), sub.as_deref()),
        Node::Sqrt { index, body } => match index {
            Some(index) => {
                out.push_str("<mroot>");
                one(out, body);
                one(out, index);
                out.push_str("</mroot>");
            }
            None => {
                out.push_str("<msqrt>");
                list(out, body);
                out.push_str("</msqrt>");
            }
        },
        Node::Fenced { open, body, close } => {
            out.push_str("<mrow>");
            delimiter(out, open, "prefix");
            list(out, body);
            delimiter(out, close, "postfix");
            out.push_str("</mrow>");
        }
        Node::Middle(d) => delimiter(out, d, "infix"),
        Node::Big { delim, size, .. } => {
            if !delim.is_empty() {
                let em = [1.2, 1.8, 2.4, 3.0][usize::from((*size).clamp(1, 4) - 1)];
                mo(
                    out,
                    delim,
                    &format!(" stretchy=\"true\" minsize=\"{em}em\" maxsize=\"{em}em\""),
                );
            }
        }
        Node::Array(a) => array(out, a),
        Node::Accent { kind, body } => accent(out, *kind, body),
        Node::Text { text, bold, italic } => {
            let mut style = String::new();
            if *bold {
                style.push_str("font-weight:bold;");
            }
            if *italic {
                style.push_str("font-style:italic;");
            }
            if style.is_empty() {
                out.push_str("<mtext>");
            } else {
                let _ = write!(out, "<mtext style=\"{style}\">");
            }
            escape(out, text);
            out.push_str("</mtext>");
        }
        Node::Space(em) => space(out, *em),
        Node::Styled { style, body } => {
            let (display, level) = match style {
                Style::Display => (true, 0),
                Style::Text => (false, 0),
                Style::Script => (false, 1),
                Style::ScriptScript => (false, 2),
            };
            let _ = write!(
                out,
                "<mstyle displaystyle=\"{display}\" scriptlevel=\"{level}\">"
            );
            list(out, body);
            out.push_str("</mstyle>");
        }
        Node::Color { color, body } => {
            match color {
                Some([r, g, b]) => {
                    let _ = write!(out, "<mrow style=\"color:#{r:02x}{g:02x}{b:02x}\">");
                }
                None => out.push_str("<mrow>"),
            }
            list(out, body);
            out.push_str("</mrow>");
        }
        Node::Class { body, .. } => {
            out.push_str("<mrow>");
            list(out, body);
            out.push_str("</mrow>");
        }
        Node::OverUnder {
            base,
            over,
            under,
            brace,
        } => {
            let base_with_brace = |out: &mut String| match brace {
                Some(above) => {
                    out.push_str(if *above { "<mover>" } else { "<munder>" });
                    one(out, base);
                    mo(out, if *above { "⏞" } else { "⏟" }, " stretchy=\"true\"");
                    out.push_str(if *above { "</mover>" } else { "</munder>" });
                }
                None => one(out, base),
            };
            match (over, under) {
                (Some(o), Some(u)) => {
                    out.push_str("<munderover>");
                    base_with_brace(out);
                    one(out, u);
                    one(out, o);
                    out.push_str("</munderover>");
                }
                (Some(o), None) => {
                    out.push_str("<mover>");
                    base_with_brace(out);
                    one(out, o);
                    out.push_str("</mover>");
                }
                (None, Some(u)) => {
                    out.push_str("<munder>");
                    base_with_brace(out);
                    one(out, u);
                    out.push_str("</munder>");
                }
                (None, None) => base_with_brace(out),
            }
        }
        Node::XArrow { left, over, under } => {
            let arrow = if *left { "←" } else { "→" };
            out.push_str("<munderover>");
            mo(out, arrow, " stretchy=\"true\" minsize=\"1.5em\"");
            one(out, under);
            one(out, over);
            out.push_str("</munderover>");
        }
        Node::Boxed(body) => {
            out.push_str("<mrow style=\"border:1px solid currentColor;padding:0.2em\">");
            list(out, body);
            out.push_str("</mrow>");
        }
        Node::Phantom { body, .. } => {
            out.push_str("<mphantom>");
            list(out, body);
            out.push_str("</mphantom>");
        }
        Node::Not(body) => {
            out.push_str("<mrow><mpadded width=\"0\"><mo>/</mo></mpadded>");
            list(out, body);
            out.push_str("</mrow>");
        }
        Node::Cancel(body) => {
            out.push_str("<mrow style=\"background:linear-gradient(to top right,transparent calc(50% - 0.6px),currentColor,transparent calc(50% + 0.6px))\">");
            list(out, body);
            out.push_str("</mrow>");
        }
        Node::Unknown(name) => {
            out.push_str("<mtext style=\"color:#7a8698\">");
            escape(out, name);
            out.push_str("</mtext>");
        }
    }
}
