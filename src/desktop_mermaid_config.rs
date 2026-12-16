//! Configuration (mm-polish): YAML front matter (`---` … `---`, with
//! `title:`, `displayMode:` and a `config:` block) and `%%{init: …}%%` or
//! `%%{initialize: …}%%` directives, read by small bounded parsers that
//! never execute anything. Values land in one flat map of dotted keys
//! relative to `config` (`theme`, `themeVariables.primaryColor`,
//! `flowchart.curve`, `gantt.displayMode`); unknown keys are kept but never
//! used, lists are skipped.
//!
//! The theme (`theme` and `themeVariables`) becomes a `paint::Theme` for
//! the diagram's kind; `look: handDrawn` draws sketchy strokes.
use super::paint::{Family, Theme};
use super::parse_color;

/// Entries kept, and how long keys and values may be.
const MAX_ENTRIES: usize = 256;
const MAX_KEY: usize = 96;
const MAX_VALUE: usize = 400;
const MAX_NEST: usize = 8;

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Config {
    entries: Vec<(String, String)>,
}

impl Config {
    fn set(&mut self, key: &str, value: &str) {
        if key.is_empty() || key.len() > MAX_KEY {
            return;
        }
        let value: String = value.chars().take(MAX_VALUE).collect();
        if let Some(e) = self.entries.iter_mut().find(|(k, _)| k == key) {
            e.1 = value;
        } else if self.entries.len() < MAX_ENTRIES {
            self.entries.push((key.to_owned(), value));
        }
    }
    /// A value by its dotted key (case matters, as in Mermaid).
    pub(crate) fn get(&self, key: &str) -> Option<&str> {
        self.entries
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.as_str())
    }
    /// The first of several keys that is set.
    pub(crate) fn any(&self, keys: &[&str]) -> Option<&str> {
        keys.iter().find_map(|k| self.get(k))
    }
    pub(crate) fn flag(&self, keys: &[&str]) -> Option<bool> {
        match self.any(keys)?.trim().to_ascii_lowercase().as_str() {
            "true" | "yes" | "on" | "1" => Some(true),
            "false" | "no" | "off" | "0" => Some(false),
            _ => None,
        }
    }
    pub(crate) fn number(&self, keys: &[&str]) -> Option<f32> {
        let v = self.any(keys)?.trim().trim_end_matches("px");
        v.parse::<f32>().ok().filter(|f| f.is_finite())
    }
    pub(crate) fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
    /// A value by key path, written with or without the `config.` prefix
    /// (`config.kanban.ticketBaseUrl`, `themeVariables.cScale0`).
    #[allow(dead_code)]
    pub(crate) fn path(&self, path: &str) -> Option<&str> {
        let p = path.trim();
        self.get(p.strip_prefix("config.").unwrap_or(p))
    }
    /// A value by key path, read as a boolean, a number or text.
    #[allow(dead_code)]
    pub(crate) fn value(&self, path: &str) -> Option<Value> {
        let v = self.path(path)?.trim();
        Some(match v.to_ascii_lowercase().as_str() {
            "true" => Value::Bool(true),
            "false" => Value::Bool(false),
            _ => match v.trim_end_matches("px").parse::<f64>() {
                Ok(n) if n.is_finite() => Value::Number(n),
                _ => Value::Text(v.to_owned()),
            },
        })
    }
    /// The theme's name as written (`default`, `forest`, `dark`, …).
    #[allow(dead_code)]
    pub(crate) fn theme_name(&self) -> Option<&str> {
        self.get("theme").map(str::trim).filter(|t| !t.is_empty())
    }
    /// Every entry (tests and summaries).
    #[allow(dead_code)]
    pub(crate) fn entries(&self) -> &[(String, String)] {
        &self.entries
    }
}

/// A setting's value, typed.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Value {
    Text(String),
    Number(f64),
    Bool(bool),
}

/// The settings of a diagram's source (front matter and directives).
#[allow(dead_code)]
pub(crate) fn read(source: &str) -> Config {
    super::read_source(source).config
}

/// A scalar as written: quotes removed, a trailing comment cut.
fn scalar(raw: &str) -> String {
    let t = raw.trim();
    if let Some(q) = t.chars().next().filter(|c| *c == '"' || *c == '\'') {
        if let Some(end) = t[1..].find(q) {
            return t[1..1 + end].to_owned();
        }
        return t[1..].to_owned();
    }
    let t = match t.find(" #") {
        Some(i) => &t[..i],
        None => t,
    };
    t.trim().to_owned()
}

/// Front matter lines (between the two `---`): a YAML subset of nested
/// `key: value` maps by indentation. `title`, `displayMode` and other top
/// keys keep their names; keys under `config:` lose that prefix.
pub(crate) fn read_front_matter(lines: &[&str], cfg: &mut Config) {
    let mut stack: Vec<(usize, String)> = Vec::new();
    for line in lines.iter().take(400) {
        let body = line.trim_end();
        let t = body.trim_start();
        if t.is_empty() || t.starts_with('#') || t.starts_with('-') {
            continue;
        }
        let indent = body.len() - t.len();
        let Some(colon) = key_colon(t) else {
            continue;
        };
        let key = scalar(&t[..colon]);
        let value = t[colon + 1..].trim();
        while stack.last().is_some_and(|(i, _)| *i >= indent) {
            stack.pop();
        }
        let mut path: Vec<&str> = stack.iter().map(|(_, k)| k.as_str()).collect();
        path.push(&key);
        let full = path.join(".");
        let full = full.strip_prefix("config.").unwrap_or(&full).to_owned();
        if value.is_empty() {
            if stack.len() < MAX_NEST {
                stack.push((indent, key));
            }
        } else if value.starts_with('{') {
            let mut p = Json {
                s: value.as_bytes(),
                i: 0,
                budget: 2000,
            };
            let prefix = if full == "config" {
                String::new()
            } else {
                full
            };
            p.object(&prefix, cfg, 0);
        } else if !value.starts_with('[') && !value.starts_with('|') && !value.starts_with('>') {
            cfg.set(&full, &scalar(value));
        }
    }
}

/// Where a YAML key's colon is (outside quotes).
fn key_colon(t: &str) -> Option<usize> {
    let mut quote = None;
    let mut prev = None;
    for (i, c) in t.char_indices() {
        let before = std::mem::replace(&mut prev, Some(c));
        match (quote, c) {
            (None, '"' | '\'') if super::opens_quote(before, c) => quote = Some(c),
            (Some(q), c) if c == q => quote = None,
            (None, ':') => {
                let next = t[i + 1..].chars().next();
                if next.is_none_or(char::is_whitespace) {
                    return Some(i);
                }
            }
            _ => {}
        }
    }
    None
}

/// A directive's text between `%%{` and `}%%`: `init: {…}`,
/// `initialize: {…}`, `config: {…}`, with JSON or JSON5-like objects
/// (single quotes and bare keys allowed). Other directives (`wrap`) are
/// ignored.
pub(crate) fn read_directive(inner: &str, cfg: &mut Config) {
    let t = inner.trim();
    let t = t.trim_start_matches(['"', '\'']);
    let name_len = t
        .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .unwrap_or(t.len());
    let name = &t[..name_len];
    if !matches!(name, "init" | "initialize" | "config") {
        return;
    }
    let rest = t[name_len..].trim_start_matches(['"', '\'']).trim_start();
    let Some(rest) = rest.strip_prefix(':') else {
        return;
    };
    let mut p = Json {
        s: rest.trim().as_bytes(),
        i: 0,
        budget: 4000,
    };
    p.ws();
    if p.peek() == Some(b'{') {
        p.object("", cfg, 0);
    }
}

/// A bounded JSON5-like reader: objects become dotted keys; arrays are
/// skipped; every step spends budget, so hostile input ends quickly.
struct Json<'a> {
    s: &'a [u8],
    i: usize,
    budget: usize,
}
impl Json<'_> {
    fn peek(&self) -> Option<u8> {
        self.s.get(self.i).copied()
    }
    fn ws(&mut self) {
        while let Some(c) = self.peek() {
            if c.is_ascii_whitespace() {
                self.i += 1;
            } else {
                break;
            }
        }
    }
    fn spend(&mut self) -> bool {
        if self.budget == 0 {
            self.i = self.s.len();
            return false;
        }
        self.budget -= 1;
        true
    }
    /// A string or bare word.
    fn word(&mut self) -> String {
        self.ws();
        match self.peek() {
            Some(q @ (b'"' | b'\'')) => {
                self.i += 1;
                let start = self.i;
                while let Some(c) = self.peek() {
                    if c == b'\\' {
                        self.i += 2;
                        continue;
                    }
                    if c == q {
                        break;
                    }
                    self.i += 1;
                }
                let end = self.i.min(self.s.len());
                self.i = (self.i + 1).min(self.s.len());
                String::from_utf8_lossy(&self.s[start.min(end)..end]).into_owned()
            }
            _ => {
                let start = self.i;
                while let Some(c) = self.peek() {
                    if matches!(c, b',' | b'}' | b']' | b':' | b'{' | b'[') {
                        break;
                    }
                    self.i += 1;
                }
                String::from_utf8_lossy(&self.s[start..self.i])
                    .trim()
                    .to_owned()
            }
        }
    }
    fn skip_value(&mut self, depth: usize) {
        self.ws();
        match self.peek() {
            Some(b'{') | Some(b'[') => {
                let mut level = 0usize;
                while let Some(c) = self.peek() {
                    if !self.spend() {
                        return;
                    }
                    match c {
                        b'"' | b'\'' => {
                            self.word();
                            continue;
                        }
                        b'{' | b'[' => level += 1,
                        b'}' | b']' => {
                            level = level.saturating_sub(1);
                            if level == 0 {
                                self.i += 1;
                                return;
                            }
                        }
                        _ => {}
                    }
                    self.i += 1;
                }
                let _ = depth;
            }
            _ => {
                self.word();
            }
        }
    }
    fn object(&mut self, prefix: &str, cfg: &mut Config, depth: usize) {
        self.ws();
        if self.peek() != Some(b'{') {
            return;
        }
        self.i += 1;
        loop {
            if !self.spend() {
                return;
            }
            self.ws();
            match self.peek() {
                None => return,
                Some(b'}') => {
                    self.i += 1;
                    return;
                }
                Some(b',') => {
                    self.i += 1;
                    continue;
                }
                _ => {}
            }
            let key = self.word();
            self.ws();
            if self.peek() != Some(b':') {
                // Not `key: value`: give up on this object.
                self.i = self.s.len();
                return;
            }
            self.i += 1;
            self.ws();
            let full = if prefix.is_empty() {
                key.clone()
            } else {
                format!("{prefix}.{key}")
            };
            match self.peek() {
                Some(b'{') if depth < MAX_NEST => self.object(&full, cfg, depth + 1),
                Some(b'{') | Some(b'[') => self.skip_value(depth),
                _ => {
                    let v = self.word();
                    cfg.set(&full, &v);
                }
            }
        }
    }
}

/// The colour a theme variable sets, if it is a safe colour.
fn color(cfg: &Config, key: &str) -> Option<[u8; 3]> {
    parse_color(cfg.get(&format!("themeVariables.{key}"))?)
}

/// The theme for a diagram of `kind` (its header word), from `theme` and
/// `themeVariables`; `None` keeps Note Lab's own colours.
pub(crate) fn theme(cfg: &Config, kind: &str) -> Option<Theme> {
    let section = section_of(kind);
    let name = cfg
        .any(&[&format!("{section}.theme"), "theme"])
        .map(|t| t.trim().to_ascii_lowercase());
    let family = match name.as_deref() {
        Some("neutral") | Some("redux") => Family::Neutral,
        Some("forest") => Family::Forest,
        Some("dark") | Some("redux-dark") | Some("redux-dark-color") | Some("neo-dark") => {
            Family::Dark
        }
        Some("base") => Family::Base,
        _ => Family::Default,
    };
    let dark_mode = cfg.flag(&["themeVariables.darkMode"]) == Some(true);
    let family = if dark_mode { Family::Dark } else { family };
    let mut t = Theme {
        family,
        ..Theme::default()
    };
    let c = |k: &str| color(cfg, k);
    t.node = c("mainBkg").or(c("primaryColor"));
    t.accent = c("nodeBorder").or(c("primaryBorderColor"));
    t.ink = c("primaryTextColor")
        .or(c("textColor"))
        .or(c("nodeTextColor"));
    t.line = c("lineColor").or(c("defaultLinkColor"));
    t.group = c("clusterBkg").or(c("tertiaryColor"));
    t.quiet = c("clusterBorder").or(c("tertiaryBorderColor"));
    t.note = c("noteBkgColor");
    t.note_ink = c("noteTextColor");
    t.paper = c("background");
    t.edge_ground = c("edgeLabelBackground");
    let primary = c("primaryColor");
    let secondary = c("secondaryColor");
    let tertiary = c("tertiaryColor");
    // Series colours, by the variables this kind reads.
    let numbered = |prefix: &str, from: usize, count: usize| -> Vec<Option<[u8; 3]>> {
        (from..from + count)
            .map(|i| c(&format!("{prefix}{i}")))
            .collect()
    };
    let series: Vec<Option<[u8; 3]>> = match section {
        "pie" => numbered("pie", 1, 12),
        "gitGraph" => numbered("git", 0, 8),
        "mindmap" | "timeline" | "kanban" => numbered("cScale", 0, 12),
        "journey" => numbered("fillType", 0, 8),
        "xyChart" => cfg
            .get("themeVariables.xyChart.plotColorPalette")
            .map(|p| p.split(',').map(parse_color).collect())
            .unwrap_or_default(),
        _ => vec![primary, secondary, tertiary],
    };
    let mut series: Vec<Option<[u8; 3]>> = series;
    // Pie and git colours fall back to the primary, secondary and
    // tertiary ones, as Mermaid's do.
    if matches!(
        section,
        "pie" | "gitGraph" | "journey" | "mindmap" | "timeline"
    ) {
        for (i, base) in [primary, secondary, tertiary].into_iter().enumerate() {
            if let Some(slot) = series.get_mut(i) {
                if slot.is_none() {
                    *slot = base;
                }
            }
        }
    }
    let last = series
        .iter()
        .rposition(Option::is_some)
        .map_or(0, |i| i + 1);
    series.truncate(last);
    t.series = series;
    // Sequence and Gantt specifics.
    if section == "sequence" {
        t.node = c("actorBkg").or(t.node);
        t.accent = c("actorBorder").or(t.accent);
        t.line = c("signalColor").or(t.line);
    }
    if family == Family::Default && t.is_plain() {
        return None;
    }
    Some(t)
}

/// The config section a diagram kind reads.
pub(crate) fn section_of(kind: &str) -> &'static str {
    match kind {
        "graph" | "flowchart" | "flowchart-elk" => "flowchart",
        "sequenceDiagram" => "sequence",
        "classDiagram" | "classDiagram-v2" => "class",
        "stateDiagram" | "stateDiagram-v2" => "state",
        "erDiagram" => "er",
        "requirementDiagram" => "requirement",
        "gantt" => "gantt",
        "pie" => "pie",
        "quadrantChart" => "quadrantChart",
        "xychart-beta" | "xychart" => "xyChart",
        "sankey-beta" | "sankey" => "sankey",
        "journey" => "journey",
        "timeline" => "timeline",
        "mindmap" => "mindmap",
        "gitGraph" => "gitGraph",
        "kanban" => "kanban",
        _ => "other",
    }
}

/// Whether strokes are drawn by hand (`look: handDrawn`).
pub(crate) fn hand_drawn(cfg: &Config) -> bool {
    cfg.get("look")
        .is_some_and(|l| l.trim().eq_ignore_ascii_case("handDrawn"))
}

/// fin-polish: `look: neo`.
pub(crate) fn neo(cfg: &Config) -> bool {
    cfg.get("look")
        .is_some_and(|l| l.trim().eq_ignore_ascii_case("neo"))
}

/// fin-polish: `themeVariables.fontFamily` (or `fontFamily`), cleaned to
/// letters, digits, spaces, hyphens and commas: the names to try, in order.
pub(crate) fn font_family(cfg: &Config) -> Option<String> {
    // fin2: a section's own (`flowchart.fontFamily`, `gantt.fontFamily`…)
    // leads.
    let section = cfg.entries().iter().find_map(|(k, v)| {
        let (head, tail) = k.split_once('.')?;
        (tail == "fontFamily" && head != "themeVariables" && !head.contains('.'))
            .then_some(v.as_str())
    });
    let raw = section.or_else(|| cfg.any(&["themeVariables.fontFamily", "fontFamily"]))?;
    let clean: String = raw
        .chars()
        .filter(|c| c.is_alphanumeric() || matches!(c, ' ' | '-' | ','))
        .take(160)
        .collect();
    let names: Vec<&str> = clean
        .split(',')
        .map(str::trim)
        .filter(|n| !n.is_empty())
        .take(6)
        .collect();
    (!names.is_empty()).then(|| names.join(", "))
}

/// fin-polish: `themeCSS` rules for classes: `.name { fill: …; stroke: …;
/// stroke-width: …; color: …; stroke-dasharray: … }` (several names may
/// share a rule). Other selectors and properties are ignored; at most 64
/// rules of 4 KiB in all are read.
pub(crate) fn css_classes(cfg: &Config) -> Vec<(String, String)> {
    let Some(css) = cfg.get("themeCSS") else {
        return Vec::new();
    };
    let css: String = css.chars().take(4096).collect();
    let mut out = Vec::new();
    let mut rest = css.as_str();
    while let Some(open) = rest.find('{') {
        let Some(close) = rest[open..].find('}').map(|c| c + open) else {
            break;
        };
        let selectors = &rest[..open];
        let body = &rest[open + 1..close];
        rest = &rest[close + 1..];
        let mut decls = Vec::new();
        for d in body.split(';') {
            let Some((k, v)) = d.split_once(':') else {
                continue;
            };
            let k = k.trim().to_ascii_lowercase();
            let v = v.trim().trim_end_matches("!important").trim();
            let named = matches!(
                k.as_str(),
                "fill" | "stroke" | "stroke-width" | "color" | "stroke-dasharray"
            );
            // Colours, lengths and dash lists only: no urls or variables.
            let safe = v.chars().all(|c| {
                c.is_alphanumeric() || matches!(c, '#' | '.' | ' ' | ',' | '%' | '(' | ')')
            }) && !v.to_ascii_lowercase().contains("url")
                && !v.to_ascii_lowercase().contains("var");
            if named && safe && !v.is_empty() {
                // `classDef` separates by commas: dash lists use spaces.
                let v = if k == "stroke-dasharray" {
                    v.replace(',', " ")
                } else if let Some([r, g, b]) = parse_color(v) {
                    format!("#{r:02x}{g:02x}{b:02x}")
                } else {
                    v.to_owned()
                };
                decls.push(format!("{k}:{v}"));
            }
        }
        if decls.is_empty() {
            continue;
        }
        for sel in selectors.split(',') {
            let Some(name) = sel.trim().strip_prefix('.') else {
                continue;
            };
            let ok = !name.is_empty()
                && name
                    .chars()
                    .all(|c| c.is_alphanumeric() || c == '-' || c == '_');
            if ok && out.len() < 64 {
                out.push((name.to_owned(), decls.join(",")));
            }
        }
    }
    out
}

/// fin2: `useMaxWidth` (in any section, or at the top): `false` draws a
/// diagram at its own size rather than fitted to the column.
pub(crate) fn use_max_width(cfg: &Config) -> bool {
    !cfg.entries().iter().any(|(k, v)| {
        (k == "useMaxWidth" || k.ends_with(".useMaxWidth"))
            && v.trim().eq_ignore_ascii_case("false")
    })
}
