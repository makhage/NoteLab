//! Shell slice: `note-lab-cli`, a small command line for one notebook. It
//! reads with the same core the app uses (`graph.rs`, `query.rs`,
//! `outline.rs`, `tags.rs`) and writes only through the guarded `Vault`
//! functions, each with the revision it read. Arguments are untrusted:
//! counts and sizes are bounded, note names resolve only to notes in the
//! notebook, and nothing is run. Output is plain text, or JSON with `--json`.
use crate::{storage::MAX_NOTE_BYTES, uri, Error, Note, Snapshot, Vault};
use serde_json::{json, Value};
use std::collections::BTreeMap;

/// Most arguments read.
const MAX_ARGS: usize = 64;
/// Most rows a listing prints.
const MAX_ROWS: usize = 5000;

pub const USAGE: &str = "note-lab-cli: work with one Note Lab notebook from the shell.

Usage: note-lab-cli --notebook <folder> [--json] <command> [arguments]

Reading:
  files                      Notes and other files in the notebook
  read <note>                A note's text
  search <query>             Notes matching a search (the app's search language)
  backlinks <note>           Notes that link to a note
  links <note>               Links in a note and where they lead
  tags                       Tags with how many notes use them
  tasks [--todo|--done]      Checklist items
  properties [<note>]        Property names with counts, or one note's properties
  unresolved                 Links that reach no note
  orphans                    Notes no other note links to
  outline <note>             A note's headings
  wordcount <note>           Words and characters in a note

Writing (each checks the note is unchanged since it was read):
  create <path> [--content <text>]
  append <note> <text>
  prepend <note> <text>      (after the note's properties)
  daily [--append <text>]    Today's daily note, made when missing
  rename <note> <new name>   Links to it are updated
  move <note> <folder>       Links to it are updated
  delete <note>              Moves it to the notebook's trash
  property:set <note> <key> <value>
  property:remove <note> <key>

A <note> is its path (\".md\" optional), its file name or its title.
Exit status: 0 done, 1 refused or failed, 2 wrong usage.";

/// What a run printed and its exit status.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Output {
    pub code: i32,
    pub stdout: String,
    pub stderr: String,
}

enum Fail {
    Usage(String),
    Refused(String),
}
impl From<Error> for Fail {
    fn from(e: Error) -> Self {
        Fail::Refused(e.to_string())
    }
}
type Res<T> = std::result::Result<T, Fail>;

struct Args {
    words: Vec<String>,
    flags: BTreeMap<String, Option<String>>,
}
impl Args {
    fn flag(&self, name: &str) -> bool {
        self.flags.contains_key(name)
    }
    fn value(&self, name: &str) -> Option<&str> {
        self.flags.get(name).and_then(|v| v.as_deref())
    }
    fn word(&self, i: usize, what: &str) -> Res<&str> {
        self.words
            .get(i)
            .map(String::as_str)
            .ok_or_else(|| Fail::Usage(format!("Give {what}.")))
    }
    fn exactly(&self, n: usize) -> Res<()> {
        if self.words.len() > n {
            return Err(Fail::Usage(format!(
                "Too many arguments: {}. Quote text with spaces.",
                self.words[n]
            )));
        }
        Ok(())
    }
}

/// Flags that take a value.
const VALUED: [&str; 4] = ["--notebook", "--content", "--append", "--limit"];
const SWITCHES: [&str; 5] = ["--json", "--todo", "--done", "--help", "--version"];

fn parse(args: Vec<String>) -> Res<Args> {
    if args.len() > MAX_ARGS {
        return Err(Fail::Usage("Too many arguments.".into()));
    }
    let mut words = Vec::new();
    let mut flags = BTreeMap::new();
    let mut it = args.into_iter();
    let mut rest_are_words = false;
    while let Some(arg) = it.next() {
        if arg.len() > MAX_NOTE_BYTES {
            return Err(Fail::Usage("An argument is over 2 MiB.".into()));
        }
        if rest_are_words || !arg.starts_with("--") {
            words.push(arg);
            continue;
        }
        if arg == "--" {
            rest_are_words = true;
            continue;
        }
        let (name, inline) = match arg.split_once('=') {
            Some((n, v)) => (n.to_owned(), Some(v.to_owned())),
            None => (arg.clone(), None),
        };
        let value = if VALUED.contains(&name.as_str()) {
            Some(match inline {
                Some(v) => v,
                None => it
                    .next()
                    .ok_or_else(|| Fail::Usage(format!("{name} needs a value.")))?,
            })
        } else if SWITCHES.contains(&name.as_str()) && inline.is_none() {
            None
        } else {
            return Err(Fail::Usage(format!("Unknown option {name}. See --help.")));
        };
        if flags.insert(name.clone(), value).is_some() {
            return Err(Fail::Usage(format!("{name} is given twice.")));
        }
    }
    Ok(Args { words, flags })
}

/// Run the command line (without the program name).
pub fn run<I: IntoIterator<Item = String>>(args: I) -> Output {
    let args: Vec<String> = args.into_iter().take(MAX_ARGS + 1).collect();
    let json = args.iter().any(|a| a == "--json");
    match parse(args).and_then(|a| dispatch(&a)) {
        Ok((text, value)) => Output {
            code: 0,
            stdout: if json {
                serde_json::to_string_pretty(&value).unwrap_or_default() + "\n"
            } else {
                text
            },
            stderr: String::new(),
        },
        Err(Fail::Usage(message)) => Output {
            code: 2,
            stdout: String::new(),
            stderr: format!("{message}\n\n{USAGE}\n"),
        },
        Err(Fail::Refused(message)) => Output {
            code: 1,
            stdout: if json {
                serde_json::to_string_pretty(&json!({ "error": message })).unwrap_or_default()
                    + "\n"
            } else {
                String::new()
            },
            stderr: format!("{message}\n"),
        },
    }
}

fn lines<T>(items: impl IntoIterator<Item = T>, f: impl Fn(T) -> String) -> String {
    let mut out = String::new();
    for item in items.into_iter().take(MAX_ROWS) {
        out.push_str(&f(item));
        out.push('\n');
    }
    out
}

fn note_index(s: &Snapshot, wanted: &str) -> Res<usize> {
    if wanted.trim().is_empty() || wanted.chars().count() > 1024 {
        return Err(Fail::Usage("Give a note's path, name or title.".into()));
    }
    let paths: Vec<&str> = s.notes.iter().map(|n| n.path.as_str()).collect();
    let titles: Vec<&str> = s.notes.iter().map(|n| n.title.as_str()).collect();
    uri::resolve_note(&paths, &titles, wanted.trim()).map_err(Fail::Refused)
}

fn summary(n: &Note) -> Value {
    json!({ "path": n.path, "title": n.title, "revision": n.revision })
}

fn dispatch(a: &Args) -> Res<(String, Value)> {
    if a.flag("--help") {
        return Ok((format!("{USAGE}\n"), json!({ "usage": USAGE })));
    }
    if a.flag("--version") {
        let v = env!("CARGO_PKG_VERSION");
        return Ok((format!("note-lab-cli {v}\n"), json!({ "version": v })));
    }
    if a.words.is_empty() {
        return Err(Fail::Usage("Give a command.".into()));
    }
    let folder = a
        .value("--notebook")
        .ok_or_else(|| Fail::Usage("Name the notebook folder with --notebook <folder>.".into()))?;
    let path = std::path::Path::new(folder);
    if !path.is_dir() {
        return Err(Fail::Refused(format!("{folder} is not a folder.")));
    }
    let vault = Vault::open(path)?;
    let command = a.words[0].as_str();
    let rest = Args {
        words: a.words[1..].to_vec(),
        flags: a.flags.clone(),
    };
    let allowed: &[&str] = match command {
        "create" => &["--content"],
        "daily" => &["--append"],
        "tasks" => &["--todo", "--done"],
        "search" => &["--limit"],
        _ => &[],
    };
    for flag in rest.flags.keys() {
        if !["--notebook", "--json"].contains(&flag.as_str()) && !allowed.contains(&flag.as_str()) {
            return Err(Fail::Usage(format!("{command} does not take {flag}.")));
        }
    }
    match command {
        "files" | "read" | "search" | "backlinks" | "links" | "tags" | "tasks" | "properties"
        | "unresolved" | "orphans" | "outline" | "wordcount" => {
            let s = vault.snapshot()?;
            reading(command, &rest, &s)
        }
        "create" | "append" | "prepend" | "daily" | "rename" | "move" | "delete"
        | "property:set" | "property:remove" => writing(command, &rest, &vault),
        other => Err(Fail::Usage(format!(
            "Unknown command {}.",
            other.chars().take(40).collect::<String>()
        ))),
    }
}

/// `- [ ]` and `- [x]` items: (line from 1, done, text).
pub fn tasks(text: &str) -> Vec<(usize, bool, String)> {
    let mut out = Vec::new();
    let mut fence: Option<&str> = None;
    for (i, line) in text.lines().enumerate() {
        let t = line.trim_start();
        if let Some(f) = fence {
            if t.starts_with(f) {
                fence = None;
            }
            continue;
        }
        if t.starts_with("```") || t.starts_with("~~~") {
            fence = Some(&t[..3]);
            continue;
        }
        let item = t
            .strip_prefix("- ")
            .or_else(|| t.strip_prefix("* "))
            .or_else(|| t.strip_prefix("+ "))
            .or_else(|| {
                let digits = t.find(|c: char| !c.is_ascii_digit())?;
                (digits > 0)
                    .then(|| {
                        t[digits..]
                            .strip_prefix(". ")
                            .or(t[digits..].strip_prefix(") "))
                    })
                    .flatten()
            });
        let Some(item) = item else {
            continue;
        };
        let done = if item.starts_with("[ ]") {
            false
        } else if item.starts_with("[x]") || item.starts_with("[X]") {
            true
        } else {
            continue;
        };
        out.push((i + 1, done, item[3..].trim().to_owned()));
    }
    out
}

/// A note's properties as (key, value text), in order.
pub fn properties(text: &str) -> Vec<(String, String)> {
    let Some((yaml, _)) = crate::tags::front_matter(text) else {
        return Vec::new();
    };
    let mut out: Vec<(String, String)> = Vec::new();
    for line in yaml.lines() {
        let top = !line.starts_with([' ', '\t', '-']) && !line.trim_start().starts_with('#');
        if let Some((k, v)) = line.split_once(':').filter(|_| top) {
            out.push((k.trim().to_owned(), v.trim().to_owned()));
        } else if let Some(last) = out
            .last_mut()
            .filter(|_| line.starts_with([' ', '\t', '-']))
        {
            let item = line.trim().trim_start_matches('-').trim();
            if !item.is_empty() {
                if !last.1.is_empty() {
                    last.1.push_str(", ");
                }
                last.1.push_str(item);
            }
        }
    }
    out
}

/// The line groups of each top-level property: (key, byte range in `text`).
type Groups = Vec<(String, std::ops::Range<usize>)>;

/// (groups, where the properties start, where they end, where the body starts).
fn property_groups(text: &str) -> Option<(Groups, usize, usize, usize)> {
    let (yaml, end) = crate::tags::front_matter(text)?;
    let start = yaml.as_ptr() as usize - text.as_ptr() as usize;
    let mut groups: Vec<(String, std::ops::Range<usize>)> = Vec::new();
    let mut at = start;
    for line in yaml.split_inclusive('\n') {
        let top = !line.starts_with([' ', '\t', '-']) && !line.trim().is_empty();
        match line
            .split_once(':')
            .filter(|_| top && !line.trim_start().starts_with('#'))
        {
            Some((key, _)) => groups.push((key.trim().to_owned(), at..at + line.len())),
            None => {
                if let Some(last) = groups.last_mut() {
                    if line.starts_with([' ', '\t', '-']) {
                        last.1.end = at + line.len();
                    }
                }
            }
        }
        at += line.len();
    }
    Some((groups, start, start + yaml.len(), end))
}

fn check_key(key: &str) -> Res<()> {
    let k = key.trim();
    if k.is_empty()
        || k.chars().count() > 120
        || k.contains([':', '\n', '\r', '#'])
        || k.starts_with(['-', '[', '{', '"', '\'', '!', '&', '*'])
        || k.chars().any(char::is_control)
    {
        return Err(Fail::Usage(format!("{key} is not a property name.")));
    }
    Ok(())
}

fn yaml_value(value: &str) -> String {
    let v = value.trim();
    let plain = !v.is_empty()
        && !v.starts_with([
            '#', '[', '{', '"', '\'', '-', '&', '*', '!', '|', '>', '%', '@', '`',
        ])
        && !v.contains(": ")
        && !v.contains(" #")
        && !v.ends_with(':');
    if plain || v.is_empty() {
        v.to_owned()
    } else {
        format!("\"{}\"", v.replace('\\', "\\\\").replace('"', "\\\""))
    }
}

/// `text` with property `key` set to `value` (its lines replaced, or added
/// at the end of the properties, made when the note has none).
pub fn set_property(text: &str, key: &str, value: &str) -> String {
    let key = key.trim();
    let line = format!("{key}: {}\n", yaml_value(value));
    let Some((groups, _, yaml_end, _)) = property_groups(text) else {
        return format!("---\n{line}---\n{text}");
    };
    if let Some((_, range)) = groups.iter().find(|(k, _)| k == key) {
        return format!("{}{line}{}", &text[..range.start], &text[range.end..]);
    }
    let mut head = text[..yaml_end].to_owned();
    if !head.ends_with('\n') && !head.ends_with("---\n") {
        head.push('\n');
    }
    format!("{head}{line}{}", &text[yaml_end..])
}

/// `text` without property `key`, or `None` when it has no such property.
/// Properties left empty are removed with their fences.
pub fn remove_property(text: &str, key: &str) -> Option<String> {
    let (groups, yaml_start, yaml_end, end) = property_groups(text)?;
    let (_, range) = groups.iter().find(|(k, _)| k == key.trim())?;
    let out = format!("{}{}", &text[..range.start], &text[range.end..]);
    let removed = range.end - range.start;
    if out[yaml_start..yaml_end - removed].trim().is_empty() {
        return Some(out[end - removed..].to_owned());
    }
    Some(out)
}

fn reading(command: &str, a: &Args, s: &Snapshot) -> Res<(String, Value)> {
    match command {
        "files" => {
            a.exactly(0)?;
            let notes: Vec<&str> = s.notes.iter().map(|n| n.path.as_str()).collect();
            let files: Vec<&str> = s.files().iter().map(String::as_str).collect();
            let text = lines(notes.iter().chain(files.iter()), |p| p.to_string());
            Ok((text, json!({ "notes": notes, "files": files })))
        }
        "read" => {
            a.exactly(1)?;
            let n = &s.notes[note_index(s, a.word(0, "a note")?)?];
            let mut value = summary(n);
            value["text"] = json!(n.text);
            Ok((n.text.to_string(), value))
        }
        "search" => {
            let source = a.words.join(" ");
            if source.trim().is_empty() {
                return Err(Fail::Usage("Give something to search for.".into()));
            }
            let limit = match a.value("--limit") {
                Some(l) => l
                    .parse::<usize>()
                    .ok()
                    .filter(|l| (1..=MAX_ROWS).contains(l))
                    .ok_or_else(|| Fail::Usage("--limit takes 1 to 5000.".into()))?,
                None => 50,
            };
            let query =
                crate::query::Query::parse(&source).map_err(|e| Fail::Refused(e.to_string()))?;
            let corpus = crate::query::Corpus::new(&s.notes);
            let limits = crate::query::Limits {
                max_notes: limit,
                ..Default::default()
            };
            let outcome = crate::query::search(&query, &s.notes, &corpus, &limits)
                .map_err(|e| Fail::Refused(e.to_string()))?;
            let hits = &outcome.hits[..outcome.hits.len().min(limit)];
            let mut text = String::new();
            for h in hits {
                text.push_str(&format!("{} ({} matches)\n", h.note.path, h.count));
                for snip in &h.snippets {
                    text.push_str(&format!("  {}: {}\n", snip.line, snip.text));
                }
            }
            let rows: Vec<Value> = hits
                .iter()
                .map(|h| {
                    json!({
                        "path": h.note.path,
                        "title": h.note.title,
                        "matches": h.count,
                        "snippets": h.snippets.iter().map(|x| json!({"line": x.line, "text": x.text})).collect::<Vec<_>>(),
                    })
                })
                .collect();
            Ok((
                text,
                json!({ "results": rows, "more": outcome.more || outcome.hits.len() > limit }),
            ))
        }
        "backlinks" | "links" => {
            a.exactly(1)?;
            let n = &s.notes[note_index(s, a.word(0, "a note")?)?];
            let incoming = command == "backlinks";
            let path_of = |id: &str| s.note(id).map(|n| n.path.clone()).unwrap_or_default();
            let rows: Vec<Value> = s
                .neighbors(&n.id, incoming)?
                .into_iter()
                .map(|c| {
                    if incoming {
                        json!({ "source": path_of(&c.source_id), "line": c.line, "excerpt": c.excerpt })
                    } else {
                        json!({
                            "target": c.target_text,
                            "path": c.target_id.as_deref().map(path_of).or(c.target_file.clone()),
                            "resolution": c.resolution,
                            "line": c.line,
                        })
                    }
                })
                .collect();
            let text = lines(&rows, |r| {
                if incoming {
                    format!(
                        "{}:{}: {}",
                        r["source"].as_str().unwrap_or(""),
                        r["line"],
                        r["excerpt"].as_str().unwrap_or("")
                    )
                } else {
                    let to = r["path"].as_str().map_or_else(
                        || format!("({})", r["resolution"].as_str().unwrap_or("")),
                        str::to_owned,
                    );
                    format!("{} → {to}", r["target"].as_str().unwrap_or(""))
                }
            });
            Ok((text, json!(rows)))
        }
        "tags" => {
            a.exactly(0)?;
            let tags = crate::tags::index(s.notes.iter().map(|n| n.text.as_str()));
            let rows: Vec<Value> = tags
                .iter()
                .map(|t| json!({ "tag": t.tag, "notes": t.notes.len() }))
                .collect();
            let text = lines(&tags, |t| format!("#{} {}", t.tag, t.notes.len()));
            Ok((text, json!(rows)))
        }
        "tasks" => {
            a.exactly(0)?;
            let (todo, done) = (a.flag("--todo"), a.flag("--done"));
            if todo && done {
                return Err(Fail::Usage("Give --todo or --done, not both.".into()));
            }
            let mut rows = Vec::new();
            for n in &s.notes {
                for (line, is_done, item) in tasks(&n.text) {
                    if (todo && is_done) || (done && !is_done) {
                        continue;
                    }
                    rows.push(
                        json!({ "path": n.path, "line": line, "done": is_done, "text": item }),
                    );
                }
            }
            rows.truncate(MAX_ROWS);
            let text = lines(&rows, |r| {
                let mark = if r["done"] == json!(true) { "x" } else { " " };
                format!(
                    "{}:{}: [{mark}] {}",
                    r["path"].as_str().unwrap_or(""),
                    r["line"],
                    r["text"].as_str().unwrap_or("")
                )
            });
            Ok((text, json!(rows)))
        }
        "properties" => {
            if let Some(wanted) = a.words.first() {
                a.exactly(1)?;
                let n = &s.notes[note_index(s, wanted)?];
                let props = properties(&n.text);
                let text = lines(&props, |(k, v)| format!("{k}: {v}"));
                let map: serde_json::Map<String, Value> =
                    props.into_iter().map(|(k, v)| (k, json!(v))).collect();
                return Ok((text, Value::Object(map)));
            }
            let mut counts: BTreeMap<String, usize> = BTreeMap::new();
            for n in &s.notes {
                for (k, _) in properties(&n.text) {
                    *counts.entry(k).or_default() += 1;
                }
            }
            let text = lines(&counts, |(k, c)| format!("{k} {c}"));
            let rows: Vec<Value> = counts
                .iter()
                .map(|(k, c)| json!({ "name": k, "notes": c }))
                .collect();
            Ok((text, json!(rows)))
        }
        "unresolved" => {
            a.exactly(0)?;
            let rows: Vec<Value> = s
                .connections
                .iter()
                .filter(|c| c.resolution != "resolved" && c.target_file.is_none())
                .take(MAX_ROWS)
                .map(|c| {
                    let source = s.note(&c.source_id).map(|n| n.path.clone()).unwrap_or_default();
                    json!({ "source": source, "line": c.line, "target": c.target_text, "resolution": c.resolution })
                })
                .collect();
            let text = lines(&rows, |r| {
                format!(
                    "{}:{}: {} ({})",
                    r["source"].as_str().unwrap_or(""),
                    r["line"],
                    r["target"].as_str().unwrap_or(""),
                    r["resolution"].as_str().unwrap_or("")
                )
            });
            Ok((text, json!(rows)))
        }
        "orphans" => {
            a.exactly(0)?;
            let orphans: Vec<&str> = s
                .notes
                .iter()
                .filter(|n| {
                    s.neighbors(&n.id, true)
                        .map(|c| c.iter().all(|c| c.source_id == n.id))
                        .unwrap_or(true)
                })
                .map(|n| n.path.as_str())
                .collect();
            Ok((lines(&orphans, |p| p.to_string()), json!(orphans)))
        }
        "outline" => {
            a.exactly(1)?;
            let n = &s.notes[note_index(s, a.word(0, "a note")?)?];
            let outline = n.outline()?;
            let rows: Vec<Value> = outline
                .sections
                .iter()
                .map(|x| json!({ "level": x.level, "title": x.title, "line": x.range.line_start }))
                .collect();
            let text = lines(&outline.sections, |x| {
                format!(
                    "{}{} {}",
                    "  ".repeat(usize::from(x.level.saturating_sub(1))),
                    "#".repeat(usize::from(x.level)),
                    x.title
                )
            });
            Ok((text, json!(rows)))
        }
        "wordcount" => {
            a.exactly(1)?;
            let n = &s.notes[note_index(s, a.word(0, "a note")?)?];
            let body = &n.text[crate::graph::body_start(&n.text)..];
            let words = body.split_whitespace().count();
            let chars = body.chars().count();
            Ok((
                format!("{words} words\n{chars} characters\n"),
                json!({ "path": n.path, "words": words, "characters": chars }),
            ))
        }
        _ => unreachable!("reading commands are listed in dispatch"),
    }
}

/// Write `text` to note `index` if it is still at the revision read.
fn replace(vault: &Vault, s: &Snapshot, index: usize, text: &str) -> Res<Note> {
    let n = &s.notes[index];
    let (note, _) = vault.save_and_snapshot(&n.id, &n.revision, text)?;
    Ok(note)
}

fn done(verb: &str, n: &Note) -> (String, Value) {
    let mut value = summary(n);
    value["done"] = json!(verb);
    (format!("{verb} {}\n", n.path), value)
}

fn writing(command: &str, a: &Args, vault: &Vault) -> Res<(String, Value)> {
    let s = vault.snapshot()?;
    match command {
        "create" => {
            a.exactly(1)?;
            let mut path =
                uri::clean_note_path(a.word(0, "a path for the note")?).map_err(Fail::Refused)?;
            if !path.to_ascii_lowercase().ends_with(".md") {
                path.push_str(".md");
            }
            let content = a.value("--content").unwrap_or("");
            let note = vault.create(&path, content)?;
            Ok(done("Created", &note))
        }
        "append" | "prepend" => {
            a.exactly(2)?;
            let i = note_index(&s, a.word(0, "a note")?)?;
            let add = a.word(1, "the text to add")?;
            let text = &s.notes[i].text;
            let next = if command == "append" {
                let sep = if text.is_empty() || text.ends_with('\n') {
                    ""
                } else {
                    "\n"
                };
                format!("{text}{sep}{add}\n")
            } else {
                let at = crate::graph::body_start(text);
                format!("{}{add}\n{}", &text[..at], &text[at..])
            };
            let note = replace(vault, &s, i, &next)?;
            Ok(done(
                if command == "append" {
                    "Appended to"
                } else {
                    "Prepended to"
                },
                &note,
            ))
        }
        "daily" => {
            a.exactly(0)?;
            let (note, made) = daily(vault, &s)?;
            let note = match a.value("--append") {
                Some(add) => {
                    let s = vault.snapshot()?;
                    let i = s
                        .notes
                        .iter()
                        .position(|n| n.id == note.id)
                        .ok_or_else(|| Fail::Refused("Today's note went missing.".into()))?;
                    let text = &s.notes[i].text;
                    let sep = if text.is_empty() || text.ends_with('\n') {
                        ""
                    } else {
                        "\n"
                    };
                    replace(vault, &s, i, &format!("{text}{sep}{add}\n"))?
                }
                None => note,
            };
            Ok(done(
                if made { "Created" } else { "Today's note is" },
                &note,
            ))
        }
        "rename" | "move" => {
            a.exactly(2)?;
            let i = note_index(&s, a.word(0, "a note")?)?;
            let n = &s.notes[i];
            let file = n.path.rsplit('/').next().unwrap_or(&n.path);
            let folder = n.path.rsplit_once('/').map_or("", |(f, _)| f);
            let target = a.word(
                1,
                if command == "rename" {
                    "the new name"
                } else {
                    "a folder"
                },
            )?;
            let to = if command == "rename" {
                let mut name = uri::clean_note_path(target).map_err(Fail::Refused)?;
                if !name.to_ascii_lowercase().ends_with(".md") {
                    name.push_str(".md");
                }
                if name.contains('/') || folder.is_empty() {
                    name
                } else {
                    format!("{folder}/{name}")
                }
            } else {
                let trimmed = target.trim().trim_matches('/');
                if trimmed.is_empty() {
                    file.to_owned()
                } else {
                    format!(
                        "{}/{file}",
                        uri::clean_note_path(trimmed).map_err(Fail::Refused)?
                    )
                }
            };
            let report = vault.rename(&n.id, &n.revision, &to)?;
            let (mut text, mut value) = done(
                if command == "rename" {
                    "Renamed to"
                } else {
                    "Moved to"
                },
                &report.note,
            );
            value["links_updated"] = json!(report.links_updated);
            value["notes_updated"] = json!(report.notes_updated);
            if report.links_updated > 0 {
                text.push_str(&format!("{} links updated\n", report.links_updated));
            }
            for (source, link) in &report.unresolved {
                text.push_str(&format!("Left unchanged in {source}: {link}\n"));
            }
            Ok((text, value))
        }
        "delete" => {
            a.exactly(1)?;
            let i = note_index(&s, a.word(0, "a note")?)?;
            let n = &s.notes[i];
            let (kept, _) = vault.trash(&n.id, &n.revision)?;
            Ok((
                format!("Moved {} to the notebook trash\n", n.path),
                json!({ "path": n.path, "trash": kept }),
            ))
        }
        "property:set" => {
            a.exactly(3)?;
            let i = note_index(&s, a.word(0, "a note")?)?;
            let key = a.word(1, "a property name")?;
            check_key(key)?;
            let value = a.word(2, "a value")?;
            if value.contains(['\n', '\r']) || value.chars().count() > 4096 {
                return Err(Fail::Usage(
                    "Property values are one line, at most 4096 characters.".into(),
                ));
            }
            let next = set_property(&s.notes[i].text, key, value);
            let note = replace(vault, &s, i, &next)?;
            Ok(done("Set a property of", &note))
        }
        "property:remove" => {
            a.exactly(2)?;
            let i = note_index(&s, a.word(0, "a note")?)?;
            let key = a.word(1, "a property name")?;
            let next = remove_property(&s.notes[i].text, key).ok_or_else(|| {
                Fail::Refused(format!("{} has no property {key}.", s.notes[i].path))
            })?;
            let note = replace(vault, &s, i, &next)?;
            Ok(done("Removed a property of", &note))
        }
        _ => unreachable!("writing commands are listed in dispatch"),
    }
}

/// Today's daily note, as the app finds or makes it (its settings: folder,
/// date format, template). Returns the note and whether it was made.
fn daily(vault: &Vault, s: &Snapshot) -> Res<(Note, bool)> {
    let settings = vault.settings().map(|x| x.settings).unwrap_or_default();
    let d = &settings.daily;
    let format = if crate::date_format::check_daily(&d.format).is_ok() {
        d.format.clone()
    } else {
        crate::settings::Daily::default().format
    };
    let rule_folder = crate::settings::clean_folder(&d.folder).unwrap_or_default();
    let (today, time) = crate::dates::now();
    let daily: Vec<(crate::dates::Date, &Note)> = s
        .notes
        .iter()
        .filter_map(|n| {
            let (folder, file) = n.path.rsplit_once('/').unwrap_or(("", &n.path));
            if !rule_folder.is_empty() && !folder.eq_ignore_ascii_case(&rule_folder) {
                return None;
            }
            let stem = file.strip_suffix(".md").unwrap_or(file);
            Some((crate::date_format::parse(stem, &format)?, n))
        })
        .collect();
    if let Some((_, n)) = daily.iter().find(|(d, _)| *d == today) {
        return Ok(((*n).clone(), false));
    }
    let folder = if rule_folder.is_empty() {
        let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
        for (_, n) in &daily {
            *counts
                .entry(n.path.rsplit_once('/').map_or("", |(f, _)| f))
                .or_default() += 1;
        }
        counts
            .into_iter()
            .max_by(|a, b| a.1.cmp(&b.1).then_with(|| b.0.cmp(a.0)))
            .map(|(f, _)| f.to_owned())
            .unwrap_or_default()
    } else {
        rule_folder
    };
    let name = crate::date_format::format(&format, today, time);
    let path = if folder.is_empty() {
        format!("{name}.md")
    } else {
        format!("{folder}/{name}.md")
    };
    let t = &settings.templates;
    let templates = crate::settings::clean_folder(&t.folder)
        .ok()
        .filter(|f| !f.is_empty())
        .unwrap_or_else(|| "Templates".into())
        .to_lowercase();
    let template = if d.template.trim().is_empty() {
        s.notes.iter().find(|n| {
            let p = n.path.to_lowercase();
            p == format!("{templates}/daily.md") || p == format!("{templates}/daily note.md")
        })
    } else {
        let wanted = d.template.trim().to_lowercase();
        s.notes.iter().find(|n| {
            let p = n.path.to_lowercase();
            p == wanted || p.strip_suffix(".md") == Some(wanted.as_str())
        })
    };
    let ok = |p: &str| crate::date_format::check_length(p).is_ok();
    let date_pattern = if ok(&t.date_format) {
        t.date_format.clone()
    } else {
        "YYYY-MM-DD".into()
    };
    let time_pattern = if ok(&t.time_format) {
        t.time_format.clone()
    } else {
        "HH:mm".into()
    };
    let text = match template {
        Some(tpl) => crate::workflow::fill_template(
            &tpl.text,
            &name,
            today,
            time,
            &date_pattern,
            &time_pattern,
        ),
        None => format!("# {name}\n\n"),
    };
    let note = vault.create(&path, &text)?;
    Ok((note, true))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tasks_are_found_outside_code() {
        let text =
            "- [ ] one\n* [x] two\n```\n- [ ] not this\n```\n1. [X] three\n- [?] odd\n- plain\n";
        let found = tasks(text);
        assert_eq!(
            found,
            vec![
                (1, false, "one".to_string()),
                (2, true, "two".to_string()),
                (6, true, "three".to_string())
            ]
        );
    }

    #[test]
    fn properties_are_set_and_removed_line_by_line() {
        let text = "---\ntitle: Plan\ntags:\n  - a\n  - b\n# a comment\n---\n# Plan\n";
        assert_eq!(
            properties(text),
            vec![
                ("title".into(), "Plan".into()),
                ("tags".into(), "a, b".into())
            ]
        );
        let set = set_property(text, "status", "draft");
        assert_eq!(
            set,
            "---\ntitle: Plan\ntags:\n  - a\n  - b\n# a comment\nstatus: draft\n---\n# Plan\n"
        );
        let replaced = set_property(text, "tags", "[x, y]");
        assert_eq!(
            replaced,
            "---\ntitle: Plan\ntags: \"[x, y]\"\n# a comment\n---\n# Plan\n"
        );
        assert_eq!(
            set_property(text, "title", "A: B"),
            "---\ntitle: \"A: B\"\ntags:\n  - a\n  - b\n# a comment\n---\n# Plan\n"
        );
        assert_eq!(
            set_property("# Bare\n", "k", "v"),
            "---\nk: v\n---\n# Bare\n"
        );
        let removed = remove_property(text, "tags").unwrap();
        assert_eq!(removed, "---\ntitle: Plan\n# a comment\n---\n# Plan\n");
        assert!(remove_property(text, "missing").is_none());
        assert!(remove_property("# No properties\n", "k").is_none());
        // The last property goes with its fences.
        assert_eq!(
            remove_property("---\nk: v\n---\nBody\n", "k").unwrap(),
            "Body\n"
        );
    }

    #[test]
    fn usage_errors_are_reported_with_status_two() {
        let out = run(["--notebook".to_string()]);
        assert_eq!(out.code, 2);
        assert!(out.stderr.contains("--notebook needs a value"));
        let out = run(["--bogus".to_string(), "files".to_string()]);
        assert_eq!(out.code, 2);
        let out = run(["files".to_string()]);
        assert_eq!(out.code, 2, "{}", out.stderr);
        let out = run(["--help".to_string()]);
        assert_eq!(out.code, 0);
        assert!(out.stdout.contains("property:set"));
        let many: Vec<String> = (0..=MAX_ARGS).map(|i| i.to_string()).collect();
        assert_eq!(run(many).code, 2);
    }
}
