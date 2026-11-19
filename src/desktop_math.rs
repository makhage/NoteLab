//! Math in notes. TeX in `$…$` and `$$…$$` is parsed into a tree (`parse`),
//! typeset as boxes measured with egui's fonts (`layout`) and painted with
//! the egui painter: `math` shows one formula, `MathRow` lays out a paragraph
//! that mixes text and formulas. HTML export writes MathML from the same
//! tree (`mathml`). `render` keeps a one-line Unicode reading for plain-text
//! uses (excerpts, previews, table cells, accessibility labels) and is the
//! fallback when a formula exceeds the hard limits.
use super::egui;
use egui::{pos2, vec2, Color32, Pos2, Sense};
use std::{
    collections::HashMap,
    hash::{DefaultHasher, Hash, Hasher},
    sync::{Arc, Mutex, Weak},
};

#[path = "desktop_math_layout.rs"]
mod layout;
#[path = "desktop_math_mathml.rs"]
mod mathml;
#[path = "desktop_math_parse.rs"]
mod parse;
// PDF slice: formulas for the PDF layout.
#[path = "desktop_math_pdf.rs"]
mod pdf;
pub(super) use pdf::formula as pdf_formula;
#[cfg(test)]
#[path = "desktop_math_tests.rs"]
mod tests;

use parse::Class;

/// MathML for `tex` (see `mathml`), for HTML export.
pub(super) fn mathml(tex: &str, display: bool) -> String {
    mathml::mathml(tex, display)
}

/// The font family for formulas. `fonts` registers it when the system has
/// a math face; without it formulas use the interface face.
pub(super) const FAMILY: &str = "note-lab-math";

/// A formula inside a paragraph: its TeX source and whether it is display
/// math (`$$…$$` between words).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Tex {
    pub source: String,
    pub display: bool,
}

/// Named symbols: (TeX name, Unicode text, class).
const SYMBOLS: &[(&str, &str, Class)] = &[
    ("alpha", "α", Class::Ord),
    ("beta", "β", Class::Ord),
    ("gamma", "γ", Class::Ord),
    ("delta", "δ", Class::Ord),
    ("epsilon", "ϵ", Class::Ord),
    ("varepsilon", "ε", Class::Ord),
    ("zeta", "ζ", Class::Ord),
    ("eta", "η", Class::Ord),
    ("theta", "θ", Class::Ord),
    ("vartheta", "ϑ", Class::Ord),
    ("iota", "ι", Class::Ord),
    ("kappa", "κ", Class::Ord),
    ("varkappa", "ϰ", Class::Ord),
    ("lambda", "λ", Class::Ord),
    ("mu", "μ", Class::Ord),
    ("nu", "ν", Class::Ord),
    ("xi", "ξ", Class::Ord),
    ("omicron", "ο", Class::Ord),
    ("pi", "π", Class::Ord),
    ("varpi", "ϖ", Class::Ord),
    ("rho", "ρ", Class::Ord),
    ("varrho", "ϱ", Class::Ord),
    ("sigma", "σ", Class::Ord),
    ("varsigma", "ς", Class::Ord),
    ("tau", "τ", Class::Ord),
    ("upsilon", "υ", Class::Ord),
    ("phi", "ϕ", Class::Ord),
    ("varphi", "φ", Class::Ord),
    ("chi", "χ", Class::Ord),
    ("psi", "ψ", Class::Ord),
    ("omega", "ω", Class::Ord),
    ("digamma", "ϝ", Class::Ord),
    ("Gamma", "Γ", Class::Ord),
    ("Delta", "Δ", Class::Ord),
    ("Theta", "Θ", Class::Ord),
    ("Lambda", "Λ", Class::Ord),
    ("Xi", "Ξ", Class::Ord),
    ("Pi", "Π", Class::Ord),
    ("Sigma", "Σ", Class::Ord),
    ("Upsilon", "Υ", Class::Ord),
    ("Phi", "Φ", Class::Ord),
    ("Psi", "Ψ", Class::Ord),
    ("Omega", "Ω", Class::Ord),
    ("sum", "∑", Class::Op),
    ("prod", "∏", Class::Op),
    ("coprod", "∐", Class::Op),
    ("int", "∫", Class::Op),
    ("iint", "∬", Class::Op),
    ("iiint", "∭", Class::Op),
    ("oint", "∮", Class::Op),
    ("oiint", "∯", Class::Op),
    ("bigcup", "⋃", Class::Op),
    ("bigcap", "⋂", Class::Op),
    ("bigvee", "⋁", Class::Op),
    ("bigwedge", "⋀", Class::Op),
    ("bigoplus", "⨁", Class::Op),
    ("bigotimes", "⨂", Class::Op),
    ("partial", "∂", Class::Ord),
    ("nabla", "∇", Class::Ord),
    ("infty", "∞", Class::Ord),
    ("pm", "±", Class::Bin),
    ("mp", "∓", Class::Bin),
    ("times", "×", Class::Bin),
    ("div", "÷", Class::Bin),
    ("cdot", "⋅", Class::Bin),
    ("ast", "∗", Class::Bin),
    ("star", "⋆", Class::Bin),
    ("circ", "∘", Class::Bin),
    ("bullet", "∙", Class::Bin),
    ("cup", "∪", Class::Bin),
    ("cap", "∩", Class::Bin),
    ("sqcup", "⊔", Class::Bin),
    ("sqcap", "⊓", Class::Bin),
    ("uplus", "⊎", Class::Bin),
    ("wedge", "∧", Class::Bin),
    ("vee", "∨", Class::Bin),
    ("land", "∧", Class::Bin),
    ("lor", "∨", Class::Bin),
    ("oplus", "⊕", Class::Bin),
    ("ominus", "⊖", Class::Bin),
    ("otimes", "⊗", Class::Bin),
    ("oslash", "⊘", Class::Bin),
    ("odot", "⊙", Class::Bin),
    ("setminus", "∖", Class::Bin),
    ("smallsetminus", "∖", Class::Bin),
    ("dagger", "†", Class::Bin),
    ("ddagger", "‡", Class::Bin),
    ("amalg", "⨿", Class::Bin),
    ("wr", "≀", Class::Bin),
    ("diamond", "⋄", Class::Bin),
    ("triangleleft", "◁", Class::Bin),
    ("triangleright", "▷", Class::Bin),
    ("bigtriangleup", "△", Class::Bin),
    ("bigtriangledown", "▽", Class::Bin),
    ("cdots", "⋯", Class::Inner),
    ("ldots", "…", Class::Inner),
    ("dots", "…", Class::Inner),
    ("vdots", "⋮", Class::Ord),
    ("ddots", "⋱", Class::Inner),
    ("le", "≤", Class::Rel),
    ("leq", "≤", Class::Rel),
    ("ge", "≥", Class::Rel),
    ("geq", "≥", Class::Rel),
    ("leqslant", "⩽", Class::Rel),
    ("geqslant", "⩾", Class::Rel),
    ("lt", "<", Class::Rel),
    ("gt", ">", Class::Rel),
    ("ne", "≠", Class::Rel),
    ("neq", "≠", Class::Rel),
    ("nleq", "≰", Class::Rel),
    ("ngeq", "≱", Class::Rel),
    ("nless", "≮", Class::Rel),
    ("ngtr", "≯", Class::Rel),
    ("approx", "≈", Class::Rel),
    ("approxeq", "≊", Class::Rel),
    ("equiv", "≡", Class::Rel),
    ("sim", "∼", Class::Rel),
    ("nsim", "≁", Class::Rel),
    ("simeq", "≃", Class::Rel),
    ("cong", "≅", Class::Rel),
    ("ncong", "≇", Class::Rel),
    ("propto", "∝", Class::Rel),
    ("ll", "≪", Class::Rel),
    ("gg", "≫", Class::Rel),
    ("prec", "≺", Class::Rel),
    ("succ", "≻", Class::Rel),
    ("preceq", "⪯", Class::Rel),
    ("succeq", "⪰", Class::Rel),
    ("asymp", "≍", Class::Rel),
    ("doteq", "≐", Class::Rel),
    ("coloneqq", "≔", Class::Rel),
    ("triangleq", "≜", Class::Rel),
    ("models", "⊨", Class::Rel),
    ("vdash", "⊢", Class::Rel),
    ("dashv", "⊣", Class::Rel),
    ("perp", "⊥", Class::Rel),
    ("parallel", "∥", Class::Rel),
    ("nparallel", "∦", Class::Rel),
    ("mid", "∣", Class::Rel),
    ("nmid", "∤", Class::Rel),
    ("bowtie", "⋈", Class::Rel),
    ("smile", "⌣", Class::Rel),
    ("frown", "⌢", Class::Rel),
    ("to", "→", Class::Rel),
    ("gets", "←", Class::Rel),
    ("rightarrow", "→", Class::Rel),
    ("leftarrow", "←", Class::Rel),
    ("Rightarrow", "⇒", Class::Rel),
    ("Leftarrow", "⇐", Class::Rel),
    ("leftrightarrow", "↔", Class::Rel),
    ("Leftrightarrow", "⇔", Class::Rel),
    ("longrightarrow", "⟶", Class::Rel),
    ("longleftarrow", "⟵", Class::Rel),
    ("longleftrightarrow", "⟷", Class::Rel),
    ("Longrightarrow", "⟹", Class::Rel),
    ("Longleftarrow", "⟸", Class::Rel),
    ("Longleftrightarrow", "⟺", Class::Rel),
    ("implies", "⟹", Class::Rel),
    ("impliedby", "⟸", Class::Rel),
    ("iff", "⟺", Class::Rel),
    ("mapsto", "↦", Class::Rel),
    ("longmapsto", "⟼", Class::Rel),
    ("uparrow", "↑", Class::Rel),
    ("downarrow", "↓", Class::Rel),
    ("updownarrow", "↕", Class::Rel),
    ("Uparrow", "⇑", Class::Rel),
    ("Downarrow", "⇓", Class::Rel),
    ("nearrow", "↗", Class::Rel),
    ("searrow", "↘", Class::Rel),
    ("swarrow", "↙", Class::Rel),
    ("nwarrow", "↖", Class::Rel),
    ("hookrightarrow", "↪", Class::Rel),
    ("hookleftarrow", "↩", Class::Rel),
    ("rightharpoonup", "⇀", Class::Rel),
    ("leftharpoonup", "↼", Class::Rel),
    ("rightleftharpoons", "⇌", Class::Rel),
    ("leadsto", "⇝", Class::Rel),
    ("twoheadrightarrow", "↠", Class::Rel),
    ("in", "∈", Class::Rel),
    ("notin", "∉", Class::Rel),
    ("ni", "∋", Class::Rel),
    ("owns", "∋", Class::Rel),
    ("subset", "⊂", Class::Rel),
    ("subseteq", "⊆", Class::Rel),
    ("subsetneq", "⊊", Class::Rel),
    ("nsubseteq", "⊈", Class::Rel),
    ("supset", "⊃", Class::Rel),
    ("supseteq", "⊇", Class::Rel),
    ("supsetneq", "⊋", Class::Rel),
    ("nsupseteq", "⊉", Class::Rel),
    ("sqsubseteq", "⊑", Class::Rel),
    ("sqsupseteq", "⊒", Class::Rel),
    ("emptyset", "∅", Class::Ord),
    ("varnothing", "∅", Class::Ord),
    ("forall", "∀", Class::Ord),
    ("exists", "∃", Class::Ord),
    ("nexists", "∄", Class::Ord),
    ("neg", "¬", Class::Ord),
    ("lnot", "¬", Class::Ord),
    ("degree", "°", Class::Ord),
    ("angle", "∠", Class::Ord),
    ("measuredangle", "∡", Class::Ord),
    ("triangle", "△", Class::Ord),
    ("square", "□", Class::Ord),
    ("Box", "□", Class::Ord),
    ("blacksquare", "■", Class::Ord),
    ("Diamond", "◇", Class::Ord),
    ("clubsuit", "♣", Class::Ord),
    ("diamondsuit", "♢", Class::Ord),
    ("heartsuit", "♡", Class::Ord),
    ("spadesuit", "♠", Class::Ord),
    ("flat", "♭", Class::Ord),
    ("natural", "♮", Class::Ord),
    ("sharp", "♯", Class::Ord),
    ("top", "⊤", Class::Ord),
    ("bot", "⊥", Class::Ord),
    ("ell", "ℓ", Class::Ord),
    ("hbar", "ℏ", Class::Ord),
    ("hslash", "ℏ", Class::Ord),
    ("wp", "℘", Class::Ord),
    ("Re", "ℜ", Class::Ord),
    ("Im", "ℑ", Class::Ord),
    ("aleph", "ℵ", Class::Ord),
    ("beth", "ℶ", Class::Ord),
    ("gimel", "ℷ", Class::Ord),
    ("mho", "℧", Class::Ord),
    ("complement", "∁", Class::Ord),
    ("prime", "′", Class::Ord),
    ("backprime", "‵", Class::Ord),
    ("imath", "ı", Class::Ord),
    ("jmath", "ȷ", Class::Ord),
    ("surd", "√", Class::Ord),
    ("checkmark", "✓", Class::Ord),
    ("S", "§", Class::Ord),
    ("P", "¶", Class::Ord),
    ("copyright", "©", Class::Ord),
    ("pounds", "£", Class::Ord),
    ("backslash", "∖", Class::Ord),
    ("vert", "|", Class::Ord),
    ("Vert", "‖", Class::Ord),
    ("colon", ":", Class::Punct),
    ("langle", "⟨", Class::Open),
    ("rangle", "⟩", Class::Close),
    ("lfloor", "⌊", Class::Open),
    ("rfloor", "⌋", Class::Close),
    ("lceil", "⌈", Class::Open),
    ("rceil", "⌉", Class::Close),
    ("lbrace", "{", Class::Open),
    ("rbrace", "}", Class::Close),
    ("lbrack", "[", Class::Open),
    ("rbrack", "]", Class::Close),
    ("lvert", "|", Class::Open),
    ("rvert", "|", Class::Close),
    ("lVert", "‖", Class::Open),
    ("rVert", "‖", Class::Close),
    ("lgroup", "⟮", Class::Open),
    ("rgroup", "⟯", Class::Close),
    ("quad", "  ", Class::Ord),
    ("qquad", "    ", Class::Ord),
    ("sin", "sin", Class::Op),
    ("cos", "cos", Class::Op),
    ("tan", "tan", Class::Op),
    ("log", "log", Class::Op),
    ("ln", "ln", Class::Op),
    ("exp", "exp", Class::Op),
    ("lim", "lim", Class::Op),
    ("max", "max", Class::Op),
    ("min", "min", Class::Op),
    ("det", "det", Class::Op),
    ("left", "", Class::Ord),
    ("right", "", Class::Ord),
    ("displaystyle", "", Class::Ord),
];

fn superscript(c: char) -> Option<char> {
    Some(match c {
        '0' => '⁰',
        '1' => '¹',
        '2' => '²',
        '3' => '³',
        '4' => '⁴',
        '5' => '⁵',
        '6' => '⁶',
        '7' => '⁷',
        '8' => '⁸',
        '9' => '⁹',
        '+' => '⁺',
        '-' => '⁻',
        '=' => '⁼',
        '(' => '⁽',
        ')' => '⁾',
        'n' => 'ⁿ',
        'i' => 'ⁱ',
        'a' => 'ᵃ',
        'b' => 'ᵇ',
        'c' => 'ᶜ',
        'd' => 'ᵈ',
        'e' => 'ᵉ',
        'k' => 'ᵏ',
        'm' => 'ᵐ',
        'o' => 'ᵒ',
        'p' => 'ᵖ',
        't' => 'ᵗ',
        'x' => 'ˣ',
        'T' => 'ᵀ',
        '′' => '′',
        '*' => '*',
        _ => return None,
    })
}
fn subscript(c: char) -> Option<char> {
    Some(match c {
        '0' => '₀',
        '1' => '₁',
        '2' => '₂',
        '3' => '₃',
        '4' => '₄',
        '5' => '₅',
        '6' => '₆',
        '7' => '₇',
        '8' => '₈',
        '9' => '₉',
        '+' => '₊',
        '-' => '₋',
        '=' => '₌',
        '(' => '₍',
        ')' => '₎',
        'a' => 'ₐ',
        'e' => 'ₑ',
        'i' => 'ᵢ',
        'j' => 'ⱼ',
        'k' => 'ₖ',
        'n' => 'ₙ',
        'o' => 'ₒ',
        'r' => 'ᵣ',
        't' => 'ₜ',
        'x' => 'ₓ',
        'm' => 'ₘ',
        'p' => 'ₚ',
        's' => 'ₛ',
        _ => return None,
    })
}
fn blackboard(c: char) -> Option<char> {
    Some(match c {
        'R' => 'ℝ',
        'N' => 'ℕ',
        'Z' => 'ℤ',
        'Q' => 'ℚ',
        'C' => 'ℂ',
        'P' => 'ℙ',
        'H' => 'ℍ',
        _ => return None,
    })
}

/// Nesting beyond this reads the rest of an argument as written.
const RENDER_DEPTH: usize = 24;

/// One argument: `{…}` (balanced) or a single character / command.
fn argument(chars: &[char], at: &mut usize, depth: usize) -> String {
    while *at < chars.len() && chars[*at] == ' ' {
        *at += 1;
    }
    let inner = |s: String| {
        if depth >= RENDER_DEPTH {
            s
        } else {
            render_at(&s, depth + 1)
        }
    };
    match chars.get(*at) {
        Some('{') => {
            let mut level = 0;
            let start = *at + 1;
            while *at < chars.len() {
                match chars[*at] {
                    '{' => level += 1,
                    '}' => {
                        level -= 1;
                        if level == 0 {
                            let text: String = chars[start..*at].iter().collect();
                            *at += 1;
                            return inner(text);
                        }
                    }
                    _ => {}
                }
                *at += 1;
            }
            inner(chars[start..].iter().collect::<String>())
        }
        Some('\\') => {
            let start = *at;
            *at += 1;
            while *at < chars.len() && chars[*at].is_ascii_alphabetic() {
                *at += 1;
            }
            inner(chars[start..*at].iter().collect::<String>())
        }
        Some(c) => {
            *at += 1;
            c.to_string()
        }
        None => String::new(),
    }
}

/// Raised or lowered text: Unicode forms when every character has one,
/// otherwise `^(…)` / `_(…)`.
fn script(text: &str, up: bool) -> String {
    let map = if up { superscript } else { subscript };
    match text.chars().map(map).collect::<Option<String>>() {
        Some(s) if !s.is_empty() => s,
        _ if text.chars().count() == 1 => format!("{}{text}", if up { "^" } else { "_" }),
        _ => format!("{}({text})", if up { "^" } else { "_" }),
    }
}

fn wrap(text: &str) -> String {
    if text.chars().count() <= 1 || text.chars().all(|c| c.is_alphanumeric()) {
        text.to_owned()
    } else {
        format!("({text})")
    }
}

/// TeX math source as readable Unicode text.
pub(super) fn render(tex: &str) -> String {
    render_at(tex, 0)
}

fn render_at(tex: &str, depth: usize) -> String {
    let chars: Vec<char> = tex.chars().collect();
    let mut out = String::new();
    let mut at = 0;
    while at < chars.len() {
        let c = chars[at];
        match c {
            '\\' => {
                at += 1;
                let start = at;
                while at < chars.len() && chars[at].is_ascii_alphabetic() {
                    at += 1;
                }
                let name: String = chars[start..at].iter().collect();
                match name.as_str() {
                    "" => {
                        // `\,` `\;` `\ ` `\{` `\}` `\\`
                        match chars.get(at) {
                            Some(',' | ';' | ':' | ' ' | '!') => out.push(' '),
                            Some('\\') => out.push('\n'),
                            Some(&other) => out.push(other),
                            None => {}
                        }
                        at += 1;
                    }
                    "frac" | "dfrac" | "tfrac" => {
                        let top = argument(&chars, &mut at, depth);
                        let bottom = argument(&chars, &mut at, depth);
                        out.push_str(&format!("{}/{}", wrap(&top), wrap(&bottom)));
                    }
                    "sqrt" => {
                        let inner = argument(&chars, &mut at, depth);
                        out.push_str(&format!("√{}", wrap(&inner)));
                    }
                    "mathbb" => {
                        let inner = argument(&chars, &mut at, depth);
                        out.extend(inner.chars().map(|c| blackboard(c).unwrap_or(c)));
                    }
                    "text" | "mathrm" | "mathit" | "mathbf" | "operatorname" | "textbf"
                    | "mathcal" | "boldsymbol" => out.push_str(&argument(&chars, &mut at, depth)),
                    "vec" => {
                        out.push_str(&argument(&chars, &mut at, depth));
                        out.push('\u{20D7}');
                    }
                    "hat" => {
                        out.push_str(&argument(&chars, &mut at, depth));
                        out.push('\u{0302}');
                    }
                    "bar" | "overline" => {
                        out.push_str(&argument(&chars, &mut at, depth));
                        out.push('\u{0305}');
                    }
                    "dot" => {
                        out.push_str(&argument(&chars, &mut at, depth));
                        out.push('\u{0307}');
                    }
                    name => match SYMBOLS.iter().find(|(n, _, _)| *n == name) {
                        Some((_, symbol, _)) => out.push_str(symbol),
                        None => {
                            out.push('\\');
                            out.push_str(name);
                        }
                    },
                }
            }
            '^' | '_' => {
                at += 1;
                let arg = argument(&chars, &mut at, depth);
                out.push_str(&script(&arg, c == '^'));
            }
            '{' | '}' => at += 1,
            '~' => {
                out.push(' ');
                at += 1;
            }
            _ => {
                out.push(c);
                at += 1;
            }
        }
    }
    out
}

// ---------------------------------------------------------------- typeset

/// A typeset formula, ready to paint on a baseline.
pub(super) struct Formula {
    pub width: f32,
    pub ascent: f32,
    pub descent: f32,
    items: Vec<layout::Item>,
    /// The Unicode reading, for accessibility.
    label: String,
    /// Whether a hard limit sent this formula to plain text.
    #[cfg_attr(not(test), allow(dead_code))]
    pub fallback: bool,
}

/// At most this much of an over-limit formula is shown as plain text.
const FALLBACK_CHARS: usize = 4_000;

fn truncated(text: String, max: usize) -> String {
    match text.char_indices().nth(max) {
        Some((cut, _)) => format!("{}…", &text[..cut]),
        None => text,
    }
}

fn build(
    fonts: &egui::epaint::Fonts,
    tex: &str,
    display: bool,
    size: f32,
    ink: Color32,
    muted: Color32,
) -> Formula {
    let kit = layout::Kit::new(fonts, size, ink, muted);
    let label = truncated(render(tex).trim().to_owned(), FALLBACK_CHARS);
    let typeset = parse::parse(tex.trim())
        .ok()
        .and_then(|nodes| layout::typeset(fonts, &kit, &nodes, display));
    let (b, fallback) = match typeset {
        Some(b) => (b, false),
        None => (layout::plain(fonts, &kit, &label), true),
    };
    Formula {
        width: b.width,
        ascent: b.ascent,
        descent: b.descent,
        items: b.items,
        label,
        fallback,
    }
}

type Atlas = egui::mutex::Mutex<egui::epaint::TextureAtlas>;

struct Entry {
    tex: String,
    /// Galleys belong to one font atlas; a rebuilt atlas lays out again.
    atlas: Weak<Atlas>,
    used: u64,
    formula: Arc<Formula>,
}

#[derive(Default)]
struct Cache {
    entries: HashMap<u64, Entry>,
}

const CACHE_LIMIT: usize = 2_048;

/// The typeset formula for `tex` at `font_size`, from the per-context cache
/// (keyed by source, size, display, appearance and scale).
pub(super) fn prepare(ui: &egui::Ui, tex: &str, display: bool, font_size: f32) -> Arc<Formula> {
    let ctx = ui.ctx();
    let (ink, muted) = (super::ink(), super::muted());
    let ppp = ctx.pixels_per_point();
    let key = {
        let mut h = DefaultHasher::new();
        tex.hash(&mut h);
        font_size.to_bits().hash(&mut h);
        display.hash(&mut h);
        super::theme::dark().hash(&mut h);
        ink.to_array().hash(&mut h);
        muted.to_array().hash(&mut h);
        ppp.to_bits().hash(&mut h);
        h.finish()
    };
    let atlas = Arc::downgrade(&ui.fonts(|f| f.texture_atlas()));
    let pass = ctx.cumulative_pass_nr();
    let cache = ctx.data_mut(|d| {
        d.get_temp_mut_or_default::<Arc<Mutex<Cache>>>(egui::Id::new("note_lab_math_cache"))
            .clone()
    });
    let mut cache = cache.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(entry) = cache.entries.get_mut(&key) {
        if entry.tex == tex && Weak::ptr_eq(&entry.atlas, &atlas) {
            entry.used = pass;
            return entry.formula.clone();
        }
    }
    let formula = Arc::new(ui.fonts(|fonts| build(fonts, tex, display, font_size, ink, muted)));
    if cache.entries.len() >= CACHE_LIMIT {
        let recent = pass.saturating_sub(600);
        cache.entries.retain(|_, e| e.used >= recent);
        if cache.entries.len() >= CACHE_LIMIT {
            cache.entries.clear();
        }
    }
    cache.entries.insert(
        key,
        Entry {
            tex: tex.to_owned(),
            atlas,
            used: pass,
            formula: formula.clone(),
        },
    );
    formula
}

/// Paint a formula with the left end of its baseline at `origin`.
fn paint(ui: &egui::Ui, formula: &Formula, origin: Pos2) {
    if ui.is_rect_visible(egui::Rect::from_min_max(
        origin - vec2(2.0, formula.ascent + 2.0),
        origin + vec2(formula.width + 2.0, formula.descent + 2.0),
    )) {
        layout::paint(ui.painter(), &formula.items, origin);
    }
}

/// Preview slice: paint a typeset formula with its baseline's left end at
/// `origin` (inline formulas in the Write view).
pub(super) fn paint_at(ui: &egui::Ui, formula: &Formula, origin: Pos2) {
    paint(ui, formula, origin);
}

fn describe(response: &egui::Response, formula: &Formula) {
    response
        .widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Label, true, &formula.label));
}

/// Row height and baseline (from the row's top) of body text at `size`.
fn text_metrics(ui: &egui::Ui, size: f32) -> (f32, f32) {
    let mut font = egui::FontSelection::Default.resolve(ui.style());
    font.size = size;
    ui.fonts(|f| {
        let galley = f.layout_no_wrap("x".into(), font, Color32::PLACEHOLDER);
        galley.rows.first().map_or((size * 1.2, size), |row| {
            (
                row.rect.height(),
                row.glyphs
                    .first()
                    .map_or(row.rect.height() * 0.8, |g| g.pos.y),
            )
        })
    })
}

/// Vertical padding around display math.
fn display_pad(size: f32) -> f32 {
    (0.3 * size).round()
}

/// One formula. Display math is centred on its own row (and scrolls
/// sideways when wider than the page); inline math sits on the baseline of
/// body text at `font_size` in a horizontal row.
pub(super) fn math(ui: &mut egui::Ui, tex: &str, display: bool, font_size: f32) -> egui::Response {
    let formula = prepare(ui, tex, display, font_size);
    let response = if display {
        let pad = display_pad(font_size);
        let height = formula.ascent + formula.descent + 2.0 * pad;
        let available = ui.available_width();
        if formula.width > available + 0.5 {
            egui::ScrollArea::horizontal()
                .id_salt(("math_scroll", tex))
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    let (rect, response) =
                        ui.allocate_exact_size(vec2(formula.width, height), Sense::hover());
                    paint(
                        ui,
                        &formula,
                        pos2(rect.left(), rect.top() + pad + formula.ascent),
                    );
                    response
                })
                .inner
        } else {
            let (rect, response) =
                ui.allocate_exact_size(vec2(available.max(0.0), height), Sense::hover());
            paint(
                ui,
                &formula,
                pos2(
                    rect.center().x - formula.width / 2.0,
                    rect.top() + pad + formula.ascent,
                ),
            );
            response
        }
    } else {
        // A label of this size is centred in the row; keep the formula's
        // baseline where that label's baseline falls.
        let (row, baseline) = text_metrics(ui, font_size);
        let below_center = baseline - row / 2.0;
        let half = (formula.ascent - below_center)
            .max(formula.descent + below_center)
            .max(row / 2.0);
        let (rect, response) =
            ui.allocate_exact_size(vec2(formula.width, 2.0 * half), Sense::hover());
        paint(
            ui,
            &formula,
            pos2(rect.left(), rect.top() + half + below_center),
        );
        response
    };
    describe(&response, &formula);
    response
}

/// Layout for a paragraph that mixes text and formulas, drawn as a
/// `horizontal_wrapped` row of words and formulas. Every row gets one
/// height, enough for the tallest inline formula; words (as unwrapped
/// labels) and formulas are centred in it on one baseline, so baselines
/// line up and rows stay even wherever the paragraph wraps.
pub(super) struct MathRow {
    height: f32,
    /// The baseline, from the top of a row.
    baseline: f32,
    size: f32,
    formulas: Vec<Option<(Arc<Formula>, bool)>>,
}

/// `text` as words with their trailing spaces (a leading space stands alone).
fn words(text: &str) -> impl Iterator<Item = &str> {
    let mut rest = text;
    std::iter::from_fn(move || {
        if rest.is_empty() {
            return None;
        }
        let word_end = rest.find(char::is_whitespace).unwrap_or(rest.len());
        let end = if word_end == 0 {
            rest.find(|c: char| !c.is_whitespace())
                .unwrap_or(rest.len())
        } else {
            rest[word_end..]
                .find(|c: char| !c.is_whitespace())
                .map_or(rest.len(), |i| word_end + i)
        };
        let (word, tail) = rest.split_at(end);
        rest = tail;
        Some(word)
    })
}

impl MathRow {
    /// `None` when no span is a formula (the paragraph stays one label).
    pub(super) fn new<'a>(
        ui: &egui::Ui,
        spans: impl Iterator<Item = Option<&'a Tex>>,
        size: f32,
    ) -> Option<Self> {
        let (row, ascent) = text_metrics(ui, size);
        let mut extra = 0.0f32;
        let mut any = false;
        let formulas: Vec<_> = spans
            .map(|tex| {
                tex.map(|tex| {
                    any = true;
                    let formula = prepare(ui, &tex.source, tex.display, size);
                    if !tex.display {
                        extra = extra
                            .max(formula.ascent + 1.0 - ascent)
                            .max(formula.descent + 1.0 - (row - ascent));
                    }
                    (formula, tex.display)
                })
            })
            .collect();
        if !any {
            return None;
        }
        let extra = extra.max(0.0).ceil();
        Some(Self {
            height: row + 2.0 * extra,
            baseline: extra + ascent,
            size,
            formulas,
        })
    }

    /// Call first inside the paragraph's `horizontal_wrapped`.
    pub(super) fn begin(&self, ui: &mut egui::Ui) {
        ui.spacing_mut().item_spacing.y = 0.0;
        // Links stay whole and move to the next row when they do not fit.
        ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Extend);
        self.strut(ui);
    }

    /// Give the current row the full height. egui centres widgets in the
    /// part of the row its region already covers, so a zero-width strut
    /// makes that the whole row.
    fn strut(&self, ui: &mut egui::Ui) {
        ui.set_row_height(self.height);
        ui.allocate_exact_size(vec2(0.0, self.height), Sense::hover());
    }

    /// Text one word at a time, each centred in the row; `\n` breaks the row.
    pub(super) fn words(
        &self,
        ui: &mut egui::Ui,
        text: &str,
        style: impl Fn(&str) -> egui::RichText,
    ) {
        for (i, line) in text.split('\n').enumerate() {
            if i > 0 {
                ui.end_row();
                self.strut(ui);
            }
            for word in words(line) {
                let at_start = ui.cursor().min.x <= ui.max_rect().min.x + 0.5;
                if at_start && word.trim().is_empty() {
                    continue;
                }
                ui.add(egui::Label::new(style(word)).extend());
            }
        }
    }

    /// Draw span `index` when it is a formula; `false` for text spans.
    pub(super) fn show(&self, ui: &mut egui::Ui, index: usize) -> bool {
        let Some(Some((formula, display))) = self.formulas.get(index) else {
            return false;
        };
        if *display {
            // Display math between words: its own centred row.
            if ui.cursor().min.x > ui.max_rect().min.x + 0.5 {
                ui.end_row();
            }
            let pad = display_pad(self.size);
            let height = formula.ascent + formula.descent + 2.0 * pad;
            ui.set_row_height(height);
            let width = ui.available_size_before_wrap().x.max(formula.width);
            let (rect, response) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
            paint(
                ui,
                formula,
                pos2(
                    rect.center().x - formula.width / 2.0,
                    rect.top() + pad + formula.ascent,
                ),
            );
            describe(&response, formula);
            ui.end_row();
            self.strut(ui);
        } else {
            let (rect, response) =
                ui.allocate_exact_size(vec2(formula.width, self.height), Sense::hover());
            paint(ui, formula, pos2(rect.left(), rect.top() + self.baseline));
            describe(&response, formula);
        }
        true
    }
}
