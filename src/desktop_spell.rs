//! Spellcheck while writing, with the system's own spell checker (macOS
//! NSSpellChecker, the same dictionary and learned words as other apps).
//! Misspelled words get a red underline in the Write view. Code, front
//! matter, links, URLs, tags and words with digits or underscores are left
//! alone. Results are cached per line; at most `LINES_PER_PASS` new lines are
//! checked per layout, so a long note never stalls typing. Right-clicking a
//! flagged word offers the checker's suggestions and "Learn spelling" (the
//! editor menu, `desktop_editor_menu.rs`).
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::ops::Range;

/// Notes longer than this are not spellchecked.
pub(super) const MAX_BYTES: usize = 300_000;
const LINES_PER_PASS: usize = 250;
const CACHE_LINES: usize = 50_000;

thread_local! {
    static CACHE: std::cell::RefCell<HashMap<u64, Vec<Range<usize>>>> =
        std::cell::RefCell::new(HashMap::new());
}

fn line_key(line: &str) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    line.hash(&mut h);
    h.finish()
}

#[cfg(target_os = "macos")]
mod system {
    use objc2_app_kit::NSSpellChecker;
    use objc2_foundation::{NSRange, NSString};
    use std::ops::Range;

    /// UTF-16 offset to byte offset within `text`.
    fn byte_at(text: &str, utf16: usize) -> usize {
        let mut units = 0;
        for (i, c) in text.char_indices() {
            if units >= utf16 {
                return i;
            }
            units += c.len_utf16();
        }
        text.len()
    }

    /// Misspelled byte ranges in one line, in order.
    pub fn check(line: &str) -> Vec<Range<usize>> {
        let checker = NSSpellChecker::sharedSpellChecker();
        let ns = NSString::from_str(line);
        let total: usize = line.chars().map(char::len_utf16).sum();
        let mut out = Vec::new();
        let mut from = 0usize;
        while from < total {
            let r: NSRange = checker.checkSpellingOfString_startingAt(&ns, from as isize);
            if r.length == 0 || r.location >= total || r.location < from {
                break;
            }
            out.push(byte_at(line, r.location)..byte_at(line, r.location + r.length));
            from = r.location + r.length;
        }
        out
    }

    /// Suggestions for the word at `range` (bytes) in `line`.
    pub fn guesses(line: &str, range: Range<usize>) -> Vec<String> {
        let checker = NSSpellChecker::sharedSpellChecker();
        let ns = NSString::from_str(line);
        let start: usize = line[..range.start].chars().map(char::len_utf16).sum();
        let length: usize = line[range].chars().map(char::len_utf16).sum();
        checker
            .guessesForWordRange_inString_language_inSpellDocumentWithTag(
                NSRange::new(start, length),
                &ns,
                None,
                0,
            )
            .map(|list| list.iter().take(6).map(|s| s.to_string()).collect())
            .unwrap_or_default()
    }

    #[cfg_attr(test, allow(dead_code))]
    pub fn learn(word: &str) {
        NSSpellChecker::sharedSpellChecker().learnWord(&NSString::from_str(word));
    }

    /// Editing slice: forget a learned word (Settings → Spelling).
    #[cfg_attr(test, allow(dead_code))]
    pub fn unlearn(word: &str) {
        let checker = NSSpellChecker::sharedSpellChecker();
        let word = NSString::from_str(word);
        if checker.hasLearnedWord(&word) {
            checker.unlearnWord(&word);
        }
    }
}

#[cfg(not(target_os = "macos"))]
mod system {
    use std::ops::Range;
    pub fn check(_: &str) -> Vec<Range<usize>> {
        Vec::new()
    }
    pub fn guesses(_: &str, _: Range<usize>) -> Vec<String> {
        Vec::new()
    }
    pub fn learn(_: &str) {}
    pub fn unlearn(_: &str) {}
}

pub(super) use system::guesses;

/// Teach the system spell checker a word. Tests never change the user's
/// dictionary: they record the word instead (editing slice).
pub(super) fn learn(word: &str) {
    #[cfg(not(test))]
    system::learn(word);
    #[cfg(test)]
    TAUGHT.with(|t| t.borrow_mut().push(format!("+{word}")));
}

/// Forget a word taught with `learn`, and check every line again.
pub(super) fn unlearn(word: &str) {
    #[cfg(not(test))]
    system::unlearn(word);
    #[cfg(test)]
    TAUGHT.with(|t| t.borrow_mut().push(format!("-{word}")));
    CACHE.with(|c| c.borrow_mut().clear());
}

#[cfg(test)]
thread_local! {
    /// What `learn` and `unlearn` were asked (tests).
    pub(super) static TAUGHT: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// Whether a flagged word is something other than prose: a URL, path,
/// tag, wiki or Markdown link part, inline code, or a token with digits or
/// underscores.
fn not_prose(line: &str, range: &Range<usize>) -> bool {
    let token_start = line[..range.start]
        .rfind(char::is_whitespace)
        .map_or(0, |i| i + 1);
    let token_end = line[range.end..]
        .find(char::is_whitespace)
        .map_or(line.len(), |i| range.end + i);
    let token = &line[token_start..token_end];
    let word = &line[range.clone()];
    let ticks = line[..range.start].matches('`').count();
    let opened =
        line[..range.start].matches("[[").count() > line[..range.start].matches("]]").count();
    let in_destination = line[..range.start]
        .rfind("](")
        .is_some_and(|open| !line[open..range.start].contains(')'));
    ticks % 2 == 1
        || opened
        || in_destination
        || token.starts_with('#')
        || token.contains("://")
        || token.contains('/')
        || token.contains('@')
        || word.chars().any(|c| c.is_ascii_digit() || c == '_')
}

/// Misspelled byte ranges in `text`, from the cache where possible. Lines
/// not yet checked (beyond this pass's budget) are reported by returning
/// `false` as the second value so the caller can lay out again.
pub(super) fn misspelled(text: &str) -> (Vec<Range<usize>>, bool) {
    if text.len() > MAX_BYTES {
        return (Vec::new(), true);
    }
    let body = crate::graph::body_start(text);
    let mut out = Vec::new();
    let mut checked_new = 0usize;
    let mut complete = true;
    let mut fenced = false;
    let mut at = 0usize;
    CACHE.with(|cache| {
        let mut cache = cache.borrow_mut();
        if cache.len() > CACHE_LINES {
            cache.clear();
        }
        for whole in text.split_inclusive('\n') {
            let start = at;
            at += whole.len();
            let line = whole.trim_end_matches(['\n', '\r']);
            if start < body {
                continue;
            }
            let trimmed = line.trim_start();
            if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
                fenced = !fenced;
                continue;
            }
            if fenced
                || line.trim().is_empty()
                || line.starts_with("    ")
                || line.starts_with('\t')
            {
                continue;
            }
            let key = line_key(line);
            let found = match cache.get(&key) {
                Some(found) => found.clone(),
                None if checked_new < LINES_PER_PASS => {
                    checked_new += 1;
                    let found: Vec<_> = system::check(line)
                        .into_iter()
                        .filter(|r| !not_prose(line, r))
                        .collect();
                    cache.insert(key, found.clone());
                    found
                }
                None => {
                    complete = false;
                    continue;
                }
            };
            out.extend(found.into_iter().map(|r| r.start + start..r.end + start));
        }
    });
    (out, complete)
}

/// Forget a line's result (after learning a word in it).
pub(super) fn forget(line: &str) {
    CACHE.with(|c| c.borrow_mut().remove(&line_key(line)));
}

/// The flagged word under byte `at` in `text`, as (line start, line,
/// range in the line).
pub(super) fn word_at(text: &str, at: usize) -> Option<(usize, String, Range<usize>)> {
    let line_start = text[..at.min(text.len())].rfind('\n').map_or(0, |i| i + 1);
    let line_end = text[line_start..]
        .find('\n')
        .map_or(text.len(), |i| line_start + i);
    let line = &text[line_start..line_end];
    let offset = at - line_start;
    let found = CACHE.with(|c| c.borrow().get(&line_key(line)).cloned())?;
    let range = found
        .into_iter()
        .find(|r| r.start <= offset && offset <= r.end)?;
    Some((line_start, line.to_owned(), range))
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::*;

    #[test]
    fn misspellings_are_found_in_prose_but_not_code_links_or_tags() {
        let text = "---\ntitel: x\n---\n# Heading\n\nThis definately has a mistaek.\n\n`notaword` and [[Wrongg note]] and https://exmple.org #tagg wrd_with_underscore\n\n```\nfn mian() {}\n```\n";
        let (ranges, complete) = misspelled(text);
        assert!(complete);
        let words: Vec<&str> = ranges.iter().map(|r| &text[r.clone()]).collect();
        assert!(
            words.contains(&"definately") && words.contains(&"mistaek"),
            "{words:?}"
        );
        for skipped in [
            "titel", "notaword", "Wrongg", "exmple", "tagg", "mian", "wrd",
        ] {
            assert!(
                !words.iter().any(|w| w.contains(skipped)),
                "{skipped} in {words:?}"
            );
        }
        // The flagged word is found again for its suggestions.
        let at = text.find("definately").unwrap() + 2;
        let (start, line, range) = word_at(text, at).unwrap();
        assert_eq!(&line[range.clone()], "definately");
        assert_eq!(start, text.find("This definately").unwrap());
        assert!(guesses(&line, range).iter().any(|g| g == "definitely"));
    }

    #[test]
    fn utf16_offsets_map_back_to_bytes() {
        let text = "Café naïve — this is a mistaek here.\n";
        let (ranges, _) = misspelled(text);
        let words: Vec<&str> = ranges.iter().map(|r| &text[r.clone()]).collect();
        assert!(words.contains(&"mistaek"), "{words:?}");
    }
}
