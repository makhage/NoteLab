//! Shell slice: the `notelab://` URI scheme. Everything here is pure and
//! treats the URI as untrusted input: it is bounded, strictly decoded and
//! validated before the app looks at it, and nothing in a URI can name a
//! path outside a notebook, run anything or choose a folder Note Lab does
//! not already know.
//!
//! Actions:
//! - `notelab://open?vault=NAME&file=PATH-OR-NAME`
//! - `notelab://new?vault=NAME&name=PATH&content=TEXT` (content ≤ 64 KiB)
//! - `notelab://search?vault=NAME&query=TEXT`
//! - `notelab://daily?vault=NAME`
//! - `notelab://unique?vault=NAME`
//!
//! `vault` is optional (the open notebook). Each action also takes
//! x-callback-url parameters, `x-success` and `x-error`: links opened after
//! the action, only for `http`/`https` or a custom scheme the user allowed.
use std::path::{Path, PathBuf};

/// Longest URI read, in bytes (content may be percent-encoded three times over).
pub const MAX_URI_BYTES: usize = 256 * 1024;
/// Longest note text a URI may create, in bytes (after decoding).
pub const MAX_CONTENT_BYTES: usize = 64 * 1024;
/// Longest other parameter, in characters.
pub const MAX_PARAM_CHARS: usize = 1024;
/// Most parameters in one URI.
pub const MAX_PARAMS: usize = 16;
/// Longest callback link, in bytes.
pub const MAX_CALLBACK_BYTES: usize = 2048;

pub const SCHEME: &str = "notelab";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    /// Open a note by path or name.
    Open { file: String },
    /// Create a note at `name` (a notebook-relative `.md` path).
    New { name: String, content: String },
    /// Show the search dialog with this query.
    Search { query: String },
    /// Today's daily note (made when missing).
    Daily,
    /// A new unique note.
    Unique,
}
impl Action {
    pub fn name(&self) -> &'static str {
        match self {
            Action::Open { .. } => "open",
            Action::New { .. } => "new",
            Action::Search { .. } => "search",
            Action::Daily => "daily",
            Action::Unique => "unique",
        }
    }
    /// Whether the action can make a note (asks first when Note Lab was in
    /// the background).
    pub fn creates(&self) -> bool {
        matches!(self, Action::New { .. } | Action::Daily | Action::Unique)
    }
}

/// A validated callback link and its scheme (lowercase).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Callback {
    pub url: String,
    pub scheme: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Request {
    pub action: Action,
    /// The notebook named in the URI (a folder name or a known path).
    pub vault: Option<String>,
    pub success: Option<Callback>,
    pub error: Option<Callback>,
}

/// How a callback link may be opened.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CallbackKind {
    /// `http` or `https`: opened in the browser.
    Web,
    /// Another app's scheme: opened once the user allowed this scheme.
    Custom(String),
}

/// Schemes never opened from a callback, whatever the user allowed.
const REFUSED_SCHEMES: [&str; 10] = [
    "file",
    "javascript",
    "data",
    "vbscript",
    "about",
    "blob",
    "notelab",
    "ftp",
    "smb",
    "afp",
];

fn bad_char(c: char) -> bool {
    c.is_control() || c == ' '
}

/// Decode `%XX` escapes strictly (every `%` starts a valid escape) into UTF-8.
pub fn decode(text: &str) -> Result<String, String> {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let hex = bytes
                .get(i + 1..i + 3)
                .and_then(|h| std::str::from_utf8(h).ok())
                .filter(|h| h.bytes().all(|b| b.is_ascii_hexdigit()))
                .ok_or("The link has a broken % escape.")?;
            out.push(u8::from_str_radix(hex, 16).map_err(|_| "The link has a broken % escape.")?);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).map_err(|_| "The link's text is not valid UTF-8.".to_owned())
}

/// Percent-encode everything except unreserved characters.
pub fn encode(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for b in text.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// A note path from a URI: notebook-relative, `/` separators, no `..`,
/// `.`, hidden or empty parts, no backslashes, colons or control characters.
pub fn clean_note_path(text: &str) -> Result<String, String> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Err("The link names no note.".into());
    }
    if trimmed.starts_with('/') || trimmed.starts_with('~') {
        return Err("Links name notes inside a notebook, not full paths.".into());
    }
    if trimmed.chars().count() > MAX_PARAM_CHARS {
        return Err("The note path in the link is too long.".into());
    }
    let mut parts = Vec::new();
    for part in trimmed.split('/') {
        let part = part.trim();
        if part.is_empty()
            || part == "."
            || part == ".."
            || part.starts_with('.')
            || part.contains(['\\', ':', '\0'])
            || part.chars().any(char::is_control)
        {
            return Err(format!(
                "{trimmed} is not a note path inside the notebook (no .., hidden or empty parts)."
            ));
        }
        parts.push(part);
    }
    Ok(parts.join("/"))
}

/// Check a callback link: bounded, a plain scheme, not a refused one.
pub fn callback(url: &str) -> Result<Callback, String> {
    if url.len() > MAX_CALLBACK_BYTES {
        return Err("The callback link is too long.".into());
    }
    if url.chars().any(bad_char) {
        return Err("The callback link has spaces or control characters.".into());
    }
    let (scheme, rest) = url
        .split_once(':')
        .ok_or("The callback link has no scheme.")?;
    let scheme = scheme.to_ascii_lowercase();
    let plain = scheme
        .chars()
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic())
        && scheme
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
        && scheme.len() <= 32;
    if !plain || rest.is_empty() {
        return Err("The callback link's scheme is not valid.".into());
    }
    if REFUSED_SCHEMES.contains(&scheme.as_str()) {
        return Err(format!("Note Lab never opens {scheme}: callback links."));
    }
    Ok(Callback {
        url: url.to_owned(),
        scheme,
    })
}

impl Callback {
    pub fn kind(&self) -> CallbackKind {
        match self.scheme.as_str() {
            "http" | "https" => CallbackKind::Web,
            other => CallbackKind::Custom(other.to_owned()),
        }
    }
    /// The link with these parameters added to its query.
    pub fn with(&self, params: &[(&str, &str)]) -> String {
        let mut url = self.url.clone();
        // A fragment stays at the end.
        let fragment = url.find('#').map(|at| url.split_off(at));
        for (k, v) in params {
            url.push(if url.contains('?') { '&' } else { '?' });
            url.push_str(&encode(k));
            url.push('=');
            url.push_str(&encode(v));
        }
        if let Some(f) = fragment {
            url.push_str(&f);
        }
        url
    }
}

/// Parse and validate a `notelab://` URI.
pub fn parse(uri: &str) -> Result<Request, String> {
    if uri.len() > MAX_URI_BYTES {
        return Err("The link is too long for Note Lab.".into());
    }
    if uri.chars().any(bad_char) {
        return Err("The link has spaces or control characters; they must be %-encoded.".into());
    }
    let (scheme, rest) = uri
        .split_once(':')
        .ok_or("This is not a notelab:// link.")?;
    if !scheme.eq_ignore_ascii_case(SCHEME) {
        return Err("This is not a notelab:// link.".into());
    }
    let rest = rest.strip_prefix("//").unwrap_or(rest);
    let (action, query) = rest.split_once('?').unwrap_or((rest, ""));
    let query = query.split_once('#').map_or(query, |(q, _)| q);
    let action = action.trim_end_matches('/').to_ascii_lowercase();
    let mut params: Vec<(String, String)> = Vec::new();
    for pair in query.split('&').filter(|p| !p.is_empty()) {
        if params.len() >= MAX_PARAMS {
            return Err("The link has too many parameters.".into());
        }
        let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
        let key = decode(k)?.to_ascii_lowercase();
        if params.iter().any(|(seen, _)| *seen == key) {
            return Err(format!("The link gives {key} twice."));
        }
        let value = decode(v)?;
        if value.contains('\0') {
            return Err("The link's text has a NUL character.".into());
        }
        let limit_ok = if key == "content" {
            value.len() <= MAX_CONTENT_BYTES
        } else {
            value.chars().count() <= MAX_PARAM_CHARS
        };
        if !limit_ok {
            return Err(if key == "content" {
                format!(
                    "The note text in the link is over {} KiB.",
                    MAX_CONTENT_BYTES / 1024
                )
            } else {
                format!("The link's {key} is too long.")
            });
        }
        params.push((key, value));
    }
    let get = |key: &str| {
        params
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.clone())
    };
    let vault = get("vault").map(|v| v.trim().to_owned());
    if let Some(v) = &vault {
        if v.is_empty() || (!v.starts_with('/') && (v.contains('/') || v == "." || v == "..")) {
            return Err("The link's notebook name is not valid.".into());
        }
    }
    let action = match action.as_str() {
        "open" => Action::Open {
            file: clean_note_path(&get("file").ok_or("The open link needs file=.")?)?,
        },
        "new" => {
            let name = get("name")
                .or_else(|| get("file"))
                .ok_or("The new link needs name=.")?;
            let mut name = clean_note_path(&name)?;
            if !name.to_ascii_lowercase().ends_with(".md") {
                name.push_str(".md");
            }
            Action::New {
                name,
                content: get("content").unwrap_or_default(),
            }
        }
        "search" => Action::Search {
            query: get("query").unwrap_or_default(),
        },
        "daily" => Action::Daily,
        "unique" => Action::Unique,
        "" => return Err("The link names no action.".into()),
        other => {
            let shown: String = other.chars().take(40).collect();
            return Err(format!("Note Lab has no {shown} action."));
        }
    };
    let success = get("x-success").map(|u| callback(&u)).transpose()?;
    let error = get("x-error").map(|u| callback(&u)).transpose()?;
    Ok(Request {
        action,
        vault,
        success,
        error,
    })
}

/// The link that opens `path` in the notebook called `vault`.
pub fn note_uri(vault: &str, path: &str) -> String {
    format!(
        "{SCHEME}://open?vault={}&file={}",
        encode(vault),
        encode(path)
    )
}

/// Which notebook a URI means: the open one when it names none; otherwise
/// the open or a recent notebook with that folder name (or that exact
/// path). A notebook Note Lab has not opened before is never chosen, so a
/// link cannot make Note Lab write into an arbitrary folder.
pub fn resolve_vault(
    wanted: Option<&str>,
    open: Option<&Path>,
    recent: &[String],
) -> Result<PathBuf, String> {
    let Some(wanted) = wanted else {
        return open
            .map(Path::to_path_buf)
            .ok_or_else(|| "No notebook is open. Open one, or name it with vault=.".into());
    };
    let mut known: Vec<PathBuf> = open.map(Path::to_path_buf).into_iter().collect();
    for r in recent {
        let p = PathBuf::from(r);
        if !known.contains(&p) {
            known.push(p);
        }
    }
    if wanted.starts_with('/') {
        let wanted = Path::new(wanted.trim_end_matches('/'));
        return known
            .into_iter()
            .find(|k| k == wanted)
            .ok_or_else(|| "That folder is not a notebook Note Lab has opened.".into());
    }
    let matching: Vec<PathBuf> = known
        .into_iter()
        .filter(|k| {
            k.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.eq_ignore_ascii_case(wanted))
        })
        .collect();
    match matching.len() {
        0 => Err(format!(
            "No notebook called {} is open or recent.",
            wanted.chars().take(80).collect::<String>()
        )),
        1 => Ok(matching.into_iter().next().unwrap_or_default()),
        _ => Err(format!(
            "Several recent notebooks are called {wanted}; use the full path as vault=."
        )),
    }
}

/// Which note a link means, among notebook-relative `paths` and `titles`:
/// the exact path (any case, `.md` optional), else the one note with that
/// file name, else the one note with that title.
pub fn resolve_note(paths: &[&str], titles: &[&str], wanted: &str) -> Result<usize, String> {
    let lower = wanted.to_lowercase();
    let with_md = if lower.ends_with(".md") {
        lower.clone()
    } else {
        format!("{lower}.md")
    };
    if let Some(i) = paths.iter().position(|p| p.to_lowercase() == with_md) {
        return Ok(i);
    }
    let stem = with_md.trim_end_matches(".md");
    let named: Vec<usize> = (0..paths.len())
        .filter(|&i| {
            let file = paths[i].rsplit('/').next().unwrap_or(paths[i]);
            file.to_lowercase().trim_end_matches(".md") == stem
        })
        .collect();
    let titled: Vec<usize> = (0..titles.len())
        .filter(|&i| titles[i].to_lowercase() == lower)
        .collect();
    for found in [named, titled] {
        match found.len() {
            0 => {}
            1 => return Ok(found[0]),
            n => {
                return Err(format!(
                    "{n} notes are called {wanted}; give its path instead."
                ))
            }
        }
    }
    Err(format!(
        "No note called {} is in this notebook.",
        wanted.chars().take(120).collect::<String>()
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn actions_parse_with_their_parameters() {
        let r = parse("notelab://open?vault=My%20notes&file=Projects%2FPlan").unwrap();
        assert_eq!(
            r.action,
            Action::Open {
                file: "Projects/Plan".into()
            }
        );
        assert_eq!(r.vault.as_deref(), Some("My notes"));
        let r = parse("NOTELAB://New/?name=Inbox/Idea&content=%23%20Idea%0A%0AText%20%F0%9F%8C%B3")
            .unwrap();
        assert_eq!(
            r.action,
            Action::New {
                name: "Inbox/Idea.md".into(),
                content: "# Idea\n\nText 🌳".into()
            }
        );
        assert!(r.action.creates());
        assert_eq!(
            parse("notelab://search?query=tag%3Awork").unwrap().action,
            Action::Search {
                query: "tag:work".into()
            }
        );
        assert_eq!(parse("notelab://daily").unwrap().action, Action::Daily);
        assert_eq!(parse("notelab:unique").unwrap().action, Action::Unique);
        // A literal + stays a plus.
        assert_eq!(
            parse("notelab://search?query=1+1").unwrap().action,
            Action::Search {
                query: "1+1".into()
            }
        );
    }

    #[test]
    fn hostile_links_are_refused() {
        for bad in [
            "https://open?file=a",
            "notelab://",
            "notelab://launch?file=a",
            "notelab://open",
            "notelab://open?file=../secret",
            "notelab://open?file=a/../../b",
            "notelab://open?file=%2E%2E%2Fescape",
            "notelab://open?file=/etc/passwd",
            "notelab://open?file=~/x",
            "notelab://open?file=.note-lab/settings.json",
            "notelab://open?file=a%5Cb",
            "notelab://open?file=C%3A%5Cx",
            "notelab://open?file=a%00b",
            "notelab://open?file=a%0Ab",
            "notelab://open?file=%ZZ",
            "notelab://open?file=%E0%A4",
            "notelab://open?file=a&file=b",
            "notelab://open?file=a b",
            "notelab://new?name=x&vault=..",
            "notelab://new?name=x&vault=a/b",
            "notelab://new?name=",
        ] {
            assert!(parse(bad).is_err(), "{bad}");
        }
        let many: String = (0..=MAX_PARAMS).map(|i| format!("p{i}=1&")).collect();
        assert!(parse(&format!("notelab://daily?{many}")).is_err());
        let long = "a".repeat(MAX_PARAM_CHARS + 1);
        assert!(parse(&format!("notelab://search?query={long}")).is_err());
        assert!(parse(&"x".repeat(MAX_URI_BYTES + 1)).is_err());
    }

    #[test]
    fn note_content_is_capped_at_64_kib() {
        let fits = "a".repeat(MAX_CONTENT_BYTES);
        assert!(parse(&format!("notelab://new?name=n&content={fits}")).is_ok());
        let over = "a".repeat(MAX_CONTENT_BYTES + 1);
        let error = parse(&format!("notelab://new?name=n&content={over}")).unwrap_err();
        assert!(error.contains("64 KiB"), "{error}");
        // Encoded bytes count after decoding.
        let encoded = "%41".repeat(MAX_CONTENT_BYTES + 1);
        assert!(parse(&format!("notelab://new?name=n&content={encoded}")).is_err());
    }

    #[test]
    fn x_callbacks_are_checked_and_built() {
        let r = parse(
            "notelab://new?name=n&x-success=https%3A%2F%2Fexample.org%2Fdone%3Fa%3D1%23top&x-error=shortcuts%3A%2F%2Fx-callback-url%2Ffail",
        )
        .unwrap();
        let ok = r.success.unwrap();
        assert_eq!(ok.kind(), CallbackKind::Web);
        assert_eq!(
            ok.with(&[("name", "A b.md"), ("url", "notelab://open?file=A")]),
            "https://example.org/done?a=1&name=A%20b.md&url=notelab%3A%2F%2Fopen%3Ffile%3DA#top"
        );
        let err = r.error.unwrap();
        assert_eq!(err.kind(), CallbackKind::Custom("shortcuts".into()));
        assert_eq!(
            err.with(&[("errorMessage", "No note")]),
            "shortcuts://x-callback-url/fail?errorMessage=No%20note"
        );
        for bad in [
            "file:///etc/passwd",
            "JavaScript:alert(1)",
            "data:text/html,x",
            "notelab://daily",
            "no-scheme",
            "1abc://x",
            "a b://x",
            "https:",
        ] {
            assert!(callback(bad).is_err(), "{bad}");
        }
        let long = format!("https://x/{}", "a".repeat(MAX_CALLBACK_BYTES));
        assert!(callback(&long).is_err());
        assert!(parse("notelab://daily?x-success=file%3A%2F%2F%2Ftmp").is_err());
    }

    #[test]
    fn vaults_resolve_only_to_known_notebooks() {
        let open = Path::new("/Users/me/Notes");
        let recent = vec![
            "/Users/me/Notes".to_string(),
            "/Users/me/Work/Journal".to_string(),
            "/Volumes/A/Journal".to_string(),
        ];
        assert_eq!(resolve_vault(None, Some(open), &recent).unwrap(), open);
        assert!(resolve_vault(None, None, &recent).is_err());
        assert_eq!(
            resolve_vault(Some("notes"), Some(open), &recent).unwrap(),
            open
        );
        assert!(resolve_vault(Some("Journal"), Some(open), &recent)
            .unwrap_err()
            .contains("Several"));
        assert_eq!(
            resolve_vault(Some("/Volumes/A/Journal/"), Some(open), &recent).unwrap(),
            Path::new("/Volumes/A/Journal")
        );
        // An unknown folder is never opened from a link.
        assert!(resolve_vault(Some("/tmp"), Some(open), &recent).is_err());
        assert!(resolve_vault(Some("Elsewhere"), Some(open), &recent).is_err());
    }

    #[test]
    fn notes_resolve_by_path_name_or_title() {
        let paths = [
            "Plan.md",
            "Projects/Plan.md",
            "Projects/Road map.md",
            "a/x.md",
            "b/x.md",
        ];
        let titles = ["Plan", "Project plan", "Road map", "X one", "X two"];
        assert_eq!(resolve_note(&paths, &titles, "projects/plan").unwrap(), 1);
        assert_eq!(resolve_note(&paths, &titles, "Plan.md").unwrap(), 0);
        assert_eq!(resolve_note(&paths, &titles, "Road map").unwrap(), 2);
        assert_eq!(resolve_note(&paths, &titles, "project plan").unwrap(), 1);
        assert!(resolve_note(&paths, &titles, "x")
            .unwrap_err()
            .contains("2 notes"));
        assert!(resolve_note(&paths, &titles, "missing").is_err());
        assert_eq!(
            note_uri("My notes", "Projects/Road map.md"),
            "notelab://open?vault=My%20notes&file=Projects%2FRoad%20map.md"
        );
        let back = parse(&note_uri("My notes", "Projects/Road map.md")).unwrap();
        assert_eq!(
            back.action,
            Action::Open {
                file: "Projects/Road map.md".into()
            }
        );
    }
}
