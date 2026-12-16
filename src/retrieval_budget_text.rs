//! graph_budget slice: sentence units, word tokens and the token estimate,
//! as the prototype computes them (rag-vs-graph/optimize, `nb.py`
//! `unit_sentences`, `est_tokens` and its `\w+` title keys). Character
//! classes follow Python's string methods, which the prototype uses, so the
//! units and estimates match it on the same text.
use super::super::py_space;

/// Words before a `.` that do not end a sentence (compared lowercased).
const ABBREVIATIONS: &[&str] = &[
    "mr", "mrs", "ms", "dr", "st", "jr", "sr", "mt", "ft", "no", "co", "inc", "ltd", "gen", "col",
    "lt", "sgt", "capt", "rev", "prof", "vol", "vs", "jan", "feb", "mar", "apr", "jun", "jul",
    "aug", "sep", "sept", "oct", "nov", "dec", "op", "ca", "approx", "est", "u.s", "u.k", "d.c",
];

/// Python's `str.isalpha` for one character (letters only), as closely as
/// the standard library allows: alphabetic and not a number.
fn py_alpha(c: char) -> bool {
    c.is_alphabetic() && !c.is_numeric()
}

/// Sentence units of `text`: byte ranges after trimming, in order. A unit
/// ends after `.`, `!` or `?` when whitespace follows and then an ASCII
/// capital, a digit, a quote, `(` or `[`, unless the word before a `.` is a
/// single capital (an initial) or an abbreviation. A `.` glued to the next
/// sentence also ends one when the two characters before it are lowercase
/// letters and the next is an ASCII capital followed by a lowercase letter or
/// a space (`Brooks.A wanted`). Whitespace between units belongs to neither.
pub(super) fn unit_sentences(text: &str) -> Vec<(usize, usize)> {
    let chars: Vec<(usize, char)> = text.char_indices().collect();
    let n = chars.len();
    let at = |k: usize| chars.get(k).map_or(text.len(), |c| c.0);
    let c = |k: usize| chars[k].1;
    let mut start = 0;
    while start < n && py_space(c(start)) {
        start += 1;
    }
    let mut end = n;
    while end > start && py_space(c(end - 1)) {
        end -= 1;
    }
    if start >= end {
        return Vec::new();
    }
    let mut out = Vec::new();
    let mut piece = start;
    let mut i = start;
    while i < end {
        let ch = c(i);
        if matches!(ch, '.' | '!' | '?') {
            let mut j = i + 1;
            while j < end && py_space(c(j)) {
                j += 1;
            }
            let opens = j < end && {
                let x = c(j);
                x.is_ascii_uppercase() || x.is_ascii_digit() || matches!(x, '"' | '\'' | '(' | '[')
            };
            let mut cut = false;
            if j > i + 1 && opens {
                cut = true;
                if ch == '.' {
                    let mut k = i;
                    while k > piece && (py_alpha(c(k - 1)) || c(k - 1) == '.') {
                        k -= 1;
                    }
                    let initial = i - k == 1 && c(k).is_uppercase();
                    let word: String = (k..i).map(c).collect::<String>().to_lowercase();
                    if initial || ABBREVIATIONS.contains(&word.as_str()) {
                        cut = false;
                    }
                }
            } else if j == i + 1 && ch == '.' && i >= piece + 2 && j + 1 < end {
                cut = c(i - 2).is_lowercase()
                    && c(i - 1).is_lowercase()
                    && c(j).is_ascii_uppercase()
                    && (c(j + 1).is_lowercase() || c(j + 1) == ' ');
            }
            if cut {
                out.push((at(piece), at(i + 1)));
                piece = j;
                i = j;
                continue;
            }
        }
        i += 1;
    }
    out.push((at(piece), at(end)));
    out.retain(|(a, b)| b > a);
    out
}

/// Python's `\w` for one character: letters, numbers and `_`.
fn word_char(c: char) -> bool {
    c == '_' || c.is_alphanumeric()
}

/// The `\w+` tokens of `text` as byte ranges.
pub(super) fn word_tokens(text: &str) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut start = None;
    for (i, ch) in text.char_indices() {
        match (word_char(ch), start) {
            (true, None) => start = Some(i),
            (false, Some(s)) => {
                out.push((s, i));
                start = None;
            }
            _ => {}
        }
    }
    if let Some(s) = start {
        out.push((s, text.len()));
    }
    out
}

/// A title key: the `\w+` tokens of the lowercased title.
pub(super) fn title_key(title: &str) -> Vec<String> {
    let lower = title.to_lowercase();
    word_tokens(&lower)
        .into_iter()
        .map(|(a, b)| lower[a..b].to_owned())
        .collect()
}

/// First code points of the blocks of decimal digits (Unicode category Nd,
/// Python's `\d`); each block holds ten digits, except the last range here.
const DIGIT_BLOCKS: &[u32] = &[
    0x30, 0x660, 0x6F0, 0x7C0, 0x966, 0x9E6, 0xA66, 0xAE6, 0xB66, 0xBE6, 0xC66, 0xCE6, 0xD66,
    0xDE6, 0xE50, 0xED0, 0xF20, 0x1040, 0x1090, 0x17E0, 0x1810, 0x1946, 0x19D0, 0x1A80, 0x1A90,
    0x1B50, 0x1BB0, 0x1C40, 0x1C50, 0xA620, 0xA8D0, 0xA900, 0xA9D0, 0xA9F0, 0xAA50, 0xABF0, 0xFF10,
    0x104A0, 0x10D30, 0x11066, 0x110F0, 0x11136, 0x111D0, 0x112F0, 0x11450, 0x114D0, 0x11650,
    0x116C0, 0x11730, 0x118E0, 0x11950, 0x11C50, 0x11D50, 0x11DA0, 0x11F50, 0x16A60, 0x16AC0,
    0x16B50, 0x1E140, 0x1E2F0, 0x1E4F0, 0x1E950, 0x1FBF0,
];
/// Mathematical digits, U+1D7CE–U+1D7FF (five sets of ten in a row).
const MATH_DIGITS: std::ops::RangeInclusive<u32> = 0x1D7CE..=0x1D7FF;

/// A decimal digit in any script (Python's `\d`).
fn decimal_digit(c: char) -> bool {
    let cp = c as u32;
    if cp < 0x80 {
        return c.is_ascii_digit();
    }
    if MATH_DIGITS.contains(&cp) {
        return true;
    }
    let i = DIGIT_BLOCKS.partition_point(|&s| s <= cp);
    i > 0 && cp - DIGIT_BLOCKS[i - 1] < 10
}

/// Estimated cl100k tokens of `text`, without a tokenizer:
/// 0.1609·bytes + 1.5594·digit runs + 2.7436·non-ASCII words + 0.3143·words + 0.5161
/// (words split on whitespace; a digit run is a maximal run of decimal digits).
/// Fitted to cl100k on notebook sentences by the prototype (mean absolute
/// error 2.6 tokens per sentence, aggregate bias under 1%).
pub(super) fn est_tokens(text: &str) -> f64 {
    let mut runs = 0usize;
    let mut in_run = false;
    for ch in text.chars() {
        let digit = decimal_digit(ch);
        if digit && !in_run {
            runs += 1;
        }
        in_run = digit;
    }
    let (mut words, mut non_ascii) = (0usize, 0usize);
    for word in text.split(py_space).filter(|w| !w.is_empty()) {
        words += 1;
        if !word.is_ascii() {
            non_ascii += 1;
        }
    }
    0.1609 * text.len() as f64
        + 1.5594 * runs as f64
        + 2.7436 * non_ascii as f64
        + 0.3143 * words as f64
        + 0.5161
}

/// numpy's pairwise summation of `n` values `f(0..n)`, in order (as
/// `ndarray.sum` adds a contiguous array), so sums match the prototype's.
pub(super) fn pairwise_sum(n: usize, f: &impl Fn(usize) -> f64) -> f64 {
    pairwise_from(0, n, f)
}
fn pairwise_from(offset: usize, n: usize, f: &impl Fn(usize) -> f64) -> f64 {
    if n < 8 {
        let mut sum = -0.0;
        for i in 0..n {
            sum += f(offset + i);
        }
        sum
    } else if n <= 128 {
        let mut r = [0.0; 8];
        for (j, x) in r.iter_mut().enumerate() {
            *x = f(offset + j);
        }
        let mut i = 8;
        while i < n - n % 8 {
            for (j, x) in r.iter_mut().enumerate() {
                *x += f(offset + i + j);
            }
            i += 8;
        }
        let mut sum = ((r[0] + r[1]) + (r[2] + r[3])) + ((r[4] + r[5]) + (r[6] + r[7]));
        while i < n {
            sum += f(offset + i);
            i += 1;
        }
        sum
    } else {
        let half = n / 2;
        let half = half - half % 8;
        pairwise_from(offset, half, f) + pairwise_from(offset + half, n - half, f)
    }
}
/// A sparse row sum as scipy takes it (`np.add.reduceat`): the first value
/// plus the pairwise sum of the rest; 0 for an empty row.
pub(super) fn row_sum(values: &[f64]) -> f64 {
    match values.split_first() {
        None => 0.0,
        Some((first, rest)) => first + pairwise_sum(rest.len(), &|i| rest[i]),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pieces(text: &str) -> Vec<&str> {
        unit_sentences(text)
            .into_iter()
            .map(|(a, b)| &text[a..b])
            .collect()
    }

    #[test]
    fn sentence_units_keep_initials_abbreviations_and_split_glued_sentences() {
        // Expected pieces from the prototype's nb.unit_sentences on the same strings.
        assert_eq!(
            pieces("John F. Kennedy was born in 1917. He served as president."),
            [
                "John F. Kennedy was born in 1917.",
                "He served as president."
            ]
        );
        assert_eq!(
            pieces("He moved to St. Louis. Mr. Smith stayed in the U.S. Army. Then he left."),
            [
                "He moved to St. Louis.",
                "Mr. Smith stayed in the U.S. Army.",
                "Then he left."
            ]
        );
        assert_eq!(
            pieces("She was born.He moved. Brooks.A wanted more.Then x.Y"),
            [
                "She was born.",
                "He moved.",
                "Brooks.",
                "A wanted more.",
                "Then x.Y"
            ]
        );
        assert_eq!(
            pieces("Really? Yes! \"Quoted\" here. 'Single' too. (Paren) and [bracket]. 3 starts. lower stays."),
            [
                "Really?",
                "Yes!",
                "\"Quoted\" here.",
                "'Single' too.",
                "(Paren) and [bracket].",
                "3 starts. lower stays."
            ]
        );
        // Only ASCII capitals open a sentence; U+001C is whitespace; ends are trimmed.
        assert_eq!(
            pieces("  Ünïcode café. Ça va.\u{1c}Été fini.  "),
            ["Ünïcode café. Ça va.\u{1c}Été fini."]
        );
        // A lowercase single letter is no initial: the prototype cuts after "v."
        // (the index merges such a cut away when it falls inside a link).
        assert_eq!(
            pieces("Erie Railroad Co. v. Tompkins was decided. It changed law."),
            [
                "Erie Railroad Co. v.",
                "Tompkins was decided.",
                "It changed law."
            ]
        );
        // Glued: two lowercase letters before the dot, then a capital and a lowercase letter.
        assert_eq!(
            pieces("Born in Paris.It rained. A b.C d. e.Fg. ab.Cd ab.C"),
            [
                "Born in Paris.",
                "It rained.",
                "A b.C d. e.Fg. ab.",
                "Cd ab.C"
            ]
        );
        assert_eq!(pieces("No end"), ["No end"]);
        assert!(pieces(" \n\t ").is_empty());
        assert!(pieces("").is_empty());
    }

    #[test]
    fn token_estimate_is_the_fitted_byte_formula() {
        // 11 bytes and 2 words: 0.1609·11 + 0.3143·2 + 0.5161.
        assert_eq!(est_tokens("Hello world"), 2.9146);
        // Digit runs "1917", "12" and "3"; three words.
        assert_eq!(est_tokens("In 1917, 12-3"), 8.2289);
        // UTF-8 bytes (13), two non-ASCII words, a full-width digit run.
        assert_eq!(est_tokens("café ４２ x"), 10.758199999999999);
        assert_eq!(est_tokens(""), 0.5161);
        // Python whitespace: U+001C and U+00A0 both separate words.
        assert_eq!(est_tokens("a\u{1c}b\u{a0}c"), 2.4244000000000003);
        // (Values printed by the prototype's nb.est_tokens.)
        assert!(decimal_digit('٣') && decimal_digit('𝟘') && !decimal_digit('½'));
    }

    #[test]
    fn word_tokens_and_pairwise_sums_follow_python() {
        assert_eq!(
            title_key("Catalan language (2)"),
            ["catalan", "language", "2"]
        );
        assert_eq!(
            title_key("Llangollen Town F.C"),
            ["llangollen", "town", "f", "c"]
        );
        assert_eq!(title_key("snake_case-Name"), ["snake_case", "name"]);
        assert!(title_key("—").is_empty());
        // numpy's pairwise sum (values printed by numpy for the same arrays).
        let values: Vec<f64> = (0..300).map(|i| 1.0 / (1.0 + i as f64 * 0.37)).collect();
        assert_eq!(pairwise_sum(300, &|i| values[i]), 13.278668427469398);
        assert_eq!(pairwise_sum(100, &|i| values[i]), 10.348570216994673);
        let few = [0.1, 0.2, 0.3];
        assert_eq!(pairwise_sum(3, &|i| few[i]), 0.1 + 0.2 + 0.3);
        assert_eq!(row_sum(&few), 0.6);
        assert_eq!(row_sum(&[]), 0.0);
    }
}
