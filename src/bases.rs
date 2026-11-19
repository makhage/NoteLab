//! Bases: saved views of the notebook's notes, kept in `.base` files (YAML
//! with `filters`, `formulas`, `properties` and `views`). This module maps
//! the documented subset those files use to the app's own model and back.
//! Writing starts from the file as it was read and changes only what the
//! app changed, so keys, views and comments it does not understand stay.
//! What it cannot fully understand is listed as a problem; the app then
//! keeps the file read-only.
#[path = "bases_expr.rs"]
pub mod expr;
#[path = "bases_yaml.rs"]
pub mod yaml;

use expr::{Expr, Value};
use yaml::{Document, Map, Node, Seq};

pub const MAX_VIEWS: usize = 50;
pub const MAX_FORMULAS: usize = 100;
pub const MAX_RULES: usize = 200;
pub const MAX_COLUMNS: usize = 60;
const MAX_GROUP_DEPTH: usize = 8;

/// How the conditions of a group combine.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Join {
    /// Every condition holds (`and`).
    #[default]
    All,
    /// At least one holds (`or`).
    Any,
    /// None holds (`not`).
    None,
}
impl Join {
    pub fn key(self) -> &'static str {
        match self {
            Join::All => "and",
            Join::Any => "or",
            Join::None => "not",
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Join::All => "all",
            Join::Any => "any",
            Join::None => "none",
        }
    }
}

/// How a property is compared with a value.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Op {
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    Contains,
    Empty,
    NotEmpty,
}
impl Op {
    pub const ALL: [Op; 9] = [
        Op::Eq,
        Op::Ne,
        Op::Lt,
        Op::Le,
        Op::Gt,
        Op::Ge,
        Op::Contains,
        Op::Empty,
        Op::NotEmpty,
    ];
    pub fn label(self) -> &'static str {
        match self {
            Op::Eq => "=",
            Op::Ne => "≠",
            Op::Lt => "<",
            Op::Le => "≤",
            Op::Gt => ">",
            Op::Ge => "≥",
            Op::Contains => "contains",
            Op::Empty => "is empty",
            Op::NotEmpty => "is not empty",
        }
    }
    pub fn takes_value(self) -> bool {
        !matches!(self, Op::Empty | Op::NotEmpty)
    }
}

/// One condition.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Rule {
    /// A property (`status`, `formula.total`, `file.ext`) against a value.
    Property {
        name: String,
        op: Op,
        value: String,
    },
    HasTag(String),
    InFolder(String),
    LinksTo(String),
    NameContains(String),
    /// Any other expression of the formula language.
    Expr(String),
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Filter {
    Group(Join, Vec<Filter>),
    Rule(Rule),
}
impl Default for Filter {
    fn default() -> Self {
        Filter::Group(Join::All, Vec::new())
    }
}

/// A reference to a property, as the formula language writes it.
fn reference(name: &str) -> String {
    let word = |s: &str| {
        !s.is_empty()
            && s.chars().all(|c| c.is_alphanumeric() || c == '_')
            && !s.starts_with(|c: char| c.is_ascii_digit())
    };
    if let Some(rest) = name
        .strip_prefix("formula.")
        .or_else(|| name.strip_prefix("file."))
    {
        if word(rest) {
            return name.to_owned();
        }
    }
    let reserved = [
        "file", "formula", "note", "this", "and", "or", "not", "true", "false", "null",
    ];
    if word(name) && !reserved.contains(&name) {
        name.to_owned()
    } else {
        format!("note[{}]", expr::quote(name))
    }
}

fn literal(value: &str) -> String {
    let v = value.trim();
    if v.parse::<f64>().is_ok_and(f64::is_finite)
        && v.chars()
            .all(|c| c.is_ascii_digit() || matches!(c, '.' | '-' | 'e' | 'E' | '+'))
    {
        v.to_owned()
    } else if crate::dates::Date::parse(v).is_some() {
        format!("date({})", expr::quote(v))
    } else if matches!(v, "true" | "false") {
        v.to_owned()
    } else {
        expr::quote(value)
    }
}

/// A property path as a column name, when it is a plain property.
fn path_name(path: &[String]) -> Option<String> {
    match path {
        [one] if !matches!(one.as_str(), "file" | "formula" | "note" | "this") => Some(one.clone()),
        [ns, name] if ns == "note" => Some(name.clone()),
        [ns, name] if ns == "formula" || ns == "file" => Some(format!("{ns}.{name}")),
        _ => None,
    }
}

impl Rule {
    /// No value typed yet.
    pub fn incomplete(&self) -> bool {
        match self {
            Rule::Property { name, op, value } => {
                name.trim().is_empty() || (op.takes_value() && value.trim().is_empty())
            }
            Rule::HasTag(t)
            | Rule::InFolder(t)
            | Rule::LinksTo(t)
            | Rule::NameContains(t)
            | Rule::Expr(t) => t.trim().is_empty(),
        }
    }
    /// The rule as an expression of the formula language.
    pub fn source(&self) -> String {
        let q = |s: &str| expr::quote(s);
        match self {
            Rule::Property { name, op, value } => {
                let lhs = reference(name);
                match op {
                    Op::Contains => format!("{lhs}.contains({})", q(value)),
                    Op::Empty => format!("{lhs}.isEmpty()"),
                    Op::NotEmpty => format!("!{lhs}.isEmpty()"),
                    op => {
                        let sym = match op {
                            Op::Eq => "==",
                            Op::Ne => "!=",
                            Op::Lt => "<",
                            Op::Le => "<=",
                            Op::Gt => ">",
                            _ => ">=",
                        };
                        format!("{lhs} {sym} {}", literal(value))
                    }
                }
            }
            Rule::HasTag(t) => format!("file.hasTag({})", q(t.trim_start_matches('#'))),
            Rule::InFolder(f) => format!("file.inFolder({})", q(f.trim_matches('/'))),
            Rule::LinksTo(n) => format!("file.hasLink({})", q(n)),
            Rule::NameContains(t) => format!("file.name.contains({})", q(t)),
            Rule::Expr(s) => s.clone(),
        }
    }

    /// Read an expression as the simplest rule that writes it.
    pub fn from_source(source: &str) -> Result<Rule, String> {
        let e = expr::parse(source)?;
        let text = |e: &Expr| match e {
            Expr::Lit(Value::Text(t)) => Some(t.clone()),
            Expr::Lit(Value::Num(n)) => Some(expr::number_text(*n)),
            Expr::Lit(Value::Bool(b)) => Some(b.to_string()),
            Expr::Call(f, args) if f == "date" && args.len() == 1 => match &args[0] {
                Expr::Lit(Value::Text(t)) => Some(t.clone()),
                _ => None,
            },
            _ => None,
        };
        let file = |e: &Expr| matches!(e, Expr::Ref(p) if p.len() == 1 && p[0] == "file");
        let rule = match &e {
            Expr::Bin(op, a, b) => {
                let op = match op {
                    expr::BinOp::Eq => Some(Op::Eq),
                    expr::BinOp::Ne => Some(Op::Ne),
                    expr::BinOp::Lt => Some(Op::Lt),
                    expr::BinOp::Le => Some(Op::Le),
                    expr::BinOp::Gt => Some(Op::Gt),
                    expr::BinOp::Ge => Some(Op::Ge),
                    _ => None,
                };
                match (op, &**a, text(b)) {
                    (Some(op), Expr::Ref(path), Some(value)) => {
                        path_name(path).map(|name| Rule::Property { name, op, value })
                    }
                    _ => None,
                }
            }
            Expr::Call(f, args) => match (f.as_str(), args.as_slice()) {
                ("contains", [Expr::Ref(p), v])
                    if p.len() == 2 && p[0] == "file" && p[1] == "name" =>
                {
                    text(v).map(Rule::NameContains)
                }
                ("contains", [Expr::Ref(p), v]) => match (path_name(p), text(v)) {
                    (Some(name), Some(value)) => Some(Rule::Property {
                        name,
                        op: Op::Contains,
                        value,
                    }),
                    _ => None,
                },
                ("isEmpty", [Expr::Ref(p)]) => path_name(p).map(|name| Rule::Property {
                    name,
                    op: Op::Empty,
                    value: String::new(),
                }),
                ("hasTag", [f, t]) if file(f) => text(t).map(Rule::HasTag),
                ("inFolder", [f, t]) if file(f) => text(t).map(Rule::InFolder),
                ("hasLink" | "linksTo", [f, t]) if file(f) => text(t).map(Rule::LinksTo),
                _ => None,
            },
            Expr::Not(inner) => match &**inner {
                Expr::Call(f, args) if f == "isEmpty" && args.len() == 1 => match &args[0] {
                    Expr::Ref(p) => path_name(p).map(|name| Rule::Property {
                        name,
                        op: Op::NotEmpty,
                        value: String::new(),
                    }),
                    _ => None,
                },
                _ => None,
            },
            _ => None,
        };
        // Only when it writes back as the same expression.
        Ok(match rule {
            Some(r) if expr::parse(&r.source()).ok() == Some(e) => r,
            _ => Rule::Expr(source.trim().to_owned()),
        })
    }
}

impl Filter {
    pub fn is_empty(&self) -> bool {
        matches!(self, Filter::Group(_, items) if items.is_empty())
    }
    /// Conditions in the tree, groups not counted.
    pub fn rules(&self) -> usize {
        match self {
            Filter::Group(_, items) => items.iter().map(Filter::rules).sum(),
            Filter::Rule(_) => 1,
        }
    }
    pub fn from_node(node: &Node) -> Result<Filter, String> {
        Self::read(node, 0)
    }
    fn read(node: &Node, depth: usize) -> Result<Filter, String> {
        if depth > MAX_GROUP_DEPTH {
            return Err("filter groups are nested too deeply".into());
        }
        match node {
            Node::Scalar(s) if s.is_null() => Ok(Filter::default()),
            Node::Scalar(s) => Rule::from_source(&s.text)
                .map(Filter::Rule)
                .map_err(|e| format!("the filter {} could not be read ({e})", s.text)),
            Node::Map(m) if m.entries.len() == 1 => {
                let e = &m.entries[0];
                let join = match e.key.as_str() {
                    "and" => Join::All,
                    "or" => Join::Any,
                    "not" => Join::None,
                    other => {
                        return Err(format!("filters use `{other}`, which is not and, or, not"))
                    }
                };
                let items = match &e.value {
                    Node::Seq(s) => s
                        .items
                        .iter()
                        .map(|i| Self::read(&i.value, depth + 1))
                        .collect::<Result<Vec<_>, _>>()?,
                    n if n.is_null() => Vec::new(),
                    n => vec![Self::read(n, depth + 1)?],
                };
                Ok(Filter::Group(join, items))
            }
            _ => Err("filters must be an expression or one of and, or, not".into()),
        }
    }
    pub fn to_node(&self) -> Node {
        match self {
            Filter::Rule(r) => Node::str(&r.source()),
            Filter::Group(join, items) => {
                let mut m = Map::default();
                m.set(
                    join.key(),
                    Node::Seq(Seq::of(items.iter().map(Filter::to_node).collect())),
                );
                Node::Map(m)
            }
        }
    }
    /// A condition still being filled in (no value yet), or a group of
    /// only those: left out of evaluation so it does not hide every note.
    pub fn incomplete(&self) -> bool {
        match self {
            Filter::Rule(r) => r.incomplete(),
            Filter::Group(_, items) => items.iter().all(Filter::incomplete),
        }
    }
    /// The filter compiled for evaluation.
    pub fn compile(&self) -> Check {
        match self {
            Filter::Group(join, items) => Check::Group(
                *join,
                items
                    .iter()
                    .filter(|f| !f.incomplete())
                    .map(Filter::compile)
                    .collect(),
            ),
            Filter::Rule(r) => Check::Expr(expr::parse(&r.source())),
        }
    }
}

/// A compiled filter.
#[derive(Clone, Debug)]
pub enum Check {
    Group(Join, Vec<Check>),
    Expr(Result<Expr, String>),
}
impl Check {
    /// Whether a row passes. An error makes the condition fail; the first
    /// one is reported in `error`.
    pub fn passes(&self, env: &expr::Env, error: &mut Option<String>) -> bool {
        match self {
            Check::Group(join, items) => match join {
                Join::All => items.iter().all(|c| c.passes(env, error)),
                Join::Any => items.is_empty() || items.iter().any(|c| c.passes(env, error)),
                Join::None => !items.iter().any(|c| c.passes(env, error)),
            },
            Check::Expr(Ok(e)) => match env.eval(e) {
                Ok(v) => v.truthy(),
                Err(m) => {
                    error.get_or_insert(m);
                    false
                }
            },
            Check::Expr(Err(m)) => {
                error.get_or_insert(m.clone());
                false
            }
        }
    }
}

/// A column summary.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Summary {
    Count,
    Sum,
    Average,
    Min,
    Max,
    Empty,
}
impl Summary {
    pub const ALL: [Summary; 6] = [
        Summary::Count,
        Summary::Sum,
        Summary::Average,
        Summary::Min,
        Summary::Max,
        Summary::Empty,
    ];
    pub fn name(self) -> &'static str {
        match self {
            Summary::Count => "Count",
            Summary::Sum => "Sum",
            Summary::Average => "Average",
            Summary::Min => "Min",
            Summary::Max => "Max",
            Summary::Empty => "Empty",
        }
    }
    /// The name a `.base` file uses: the format calls a count of filled
    /// cells "Filled".
    pub fn key(self) -> &'static str {
        match self {
            Summary::Count => "Filled",
            s => s.name(),
        }
    }
    pub fn from_name(name: &str) -> Option<Summary> {
        let name = name.trim();
        Summary::ALL
            .into_iter()
            .find(|s| s.name().eq_ignore_ascii_case(name) || s.key().eq_ignore_ascii_case(name))
    }
    /// The summary of a column's values.
    pub fn of(self, values: &[Value]) -> String {
        let filled: Vec<&Value> = values.iter().filter(|v| !v.is_empty()).collect();
        let numbers: Vec<f64> = filled
            .iter()
            .filter_map(|v| match v {
                Value::Num(n) => Some(*n),
                Value::Text(t) => t.trim().parse::<f64>().ok().filter(|n| n.is_finite()),
                _ => None,
            })
            .collect();
        match self {
            Summary::Count => filled.len().to_string(),
            Summary::Empty => (values.len() - filled.len()).to_string(),
            Summary::Sum => expr::number_text(numbers.iter().sum()),
            Summary::Average if numbers.is_empty() => String::new(),
            Summary::Average => {
                expr::number_text(numbers.iter().sum::<f64>() / numbers.len() as f64)
            }
            Summary::Min | Summary::Max => {
                let mut best: Option<&Value> = None;
                for v in &filled {
                    let better = match best {
                        None => true,
                        Some(b) => match expr::compare(v, b) {
                            Some(o) if self == Summary::Min => o.is_lt(),
                            Some(o) => o.is_gt(),
                            None => false,
                        },
                    };
                    if better {
                        best = Some(v);
                    }
                }
                best.map(|v| v.display()).unwrap_or_default()
            }
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Layout {
    #[default]
    Table,
    Cards,
    /// Workflow slice: one line per note, and a board of columns (Kanban).
    List,
    Board,
}

/// One saved view.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct View {
    pub layout: Layout,
    pub name: String,
    pub filters: Filter,
    /// Columns after the note, folder and tags: properties, `formula.x`
    /// or `file.x`.
    pub columns: Vec<String>,
    pub sort: Option<(String, bool)>,
    pub group: Option<(String, bool)>,
    pub summaries: Vec<(String, Summary)>,
    /// Cards: the property holding each card's picture.
    pub cover: Option<String>,
    pub limit: Option<usize>,
    /// Workflow slice: `short`, `medium`, `tall` or `extra` rows, and
    /// column widths in points (`columnSize`).
    pub row_height: Option<String>,
    pub widths: Vec<(String, u32)>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Base {
    /// Conditions every view applies.
    pub filters: Filter,
    pub formulas: Vec<(String, String)>,
    /// Column names shown instead of the property's own.
    pub names: Vec<(String, String)>,
    pub views: Vec<View>,
}

/// A file as read: its document (to write back into), what the app
/// understood, and what it did not.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Loaded {
    pub doc: Document,
    pub base: Base,
    pub problems: Vec<String>,
}

/// The column a property id names: `file.name` is the note column,
/// `note.x` (or `x`) a property, `formula.x` and other `file.x` as they are.
pub fn column_of(id: &str) -> String {
    match id.trim() {
        "file.name" | "file.basename" | "file.title" => "note".into(),
        "file.folder" => "folder".into(),
        "file.tags" => "tags".into(),
        id => id.strip_prefix("note.").unwrap_or(id).to_owned(),
    }
}
/// The property id a column is written as.
pub fn id_of(column: &str) -> String {
    match column {
        "note" => "file.name".into(),
        "folder" => "file.folder".into(),
        "tags" => "file.tags".into(),
        c if c.starts_with("formula.") || c.starts_with("file.") => c.to_owned(),
        c => format!("note.{c}"),
    }
}
fn fixed(column: &str) -> bool {
    matches!(column, "note" | "folder" | "tags")
}

fn property_and_direction(node: &Node) -> Option<(String, bool)> {
    let m = node.as_map()?;
    let property = m.get("property")?.as_str()?;
    let desc = m
        .get("direction")
        .and_then(Node::as_str)
        .is_some_and(|d| d.eq_ignore_ascii_case("desc"));
    Some((column_of(property), desc))
}
fn direction_node(column: &str, desc: bool) -> Node {
    let mut m = Map::default();
    m.set("property", Node::str(&id_of(column)));
    m.set("direction", Node::plain(if desc { "DESC" } else { "ASC" }));
    Node::Map(m)
}

fn read_view(m: &Map, index: usize, problems: &mut Vec<String>) -> View {
    let name = m
        .get("name")
        .and_then(Node::as_str)
        .map_or_else(|| format!("View {}", index + 1), str::to_owned);
    let layout = match m.get("type").and_then(Node::as_str).unwrap_or("table") {
        "table" => Layout::Table,
        "cards" => Layout::Cards,
        "list" => Layout::List,
        "board" => Layout::Board,
        other => {
            problems.push(format!(
                "the view {name} is a {other} view, which Note Lab does not show"
            ));
            Layout::Table
        }
    };
    let filters = match m.get("filters") {
        None => Filter::default(),
        Some(n) => Filter::from_node(n).unwrap_or_else(|e| {
            problems.push(format!("in the view {name}, {e}"));
            Filter::default()
        }),
    };
    let mut columns = Vec::new();
    if let Some(order) = m.get("order") {
        match order.as_seq() {
            Some(s) => {
                for item in s.items.iter().take(MAX_COLUMNS) {
                    match item.value.as_str() {
                        Some(id) => {
                            let c = column_of(id);
                            if !fixed(&c) && !columns.contains(&c) {
                                columns.push(c);
                            }
                        }
                        None => problems
                            .push(format!("the view {name} lists a column that is not a name")),
                    }
                }
            }
            None => problems.push(format!("the view {name} has an order that is not a list")),
        }
    }
    let sort = m
        .get("sort")
        .and_then(Node::as_seq)
        .and_then(|s| s.items.first())
        .and_then(|i| property_and_direction(&i.value));
    let group = m.get("groupBy").and_then(property_and_direction);
    let summaries = m
        .get("summaries")
        .and_then(Node::as_map)
        .map(|s| {
            s.entries
                .iter()
                .filter_map(|e| {
                    let summary = Summary::from_name(e.value.as_str()?)?;
                    Some((column_of(&e.key), summary))
                })
                .collect()
        })
        .unwrap_or_default();
    let cover = m.get("image").and_then(Node::as_str).map(column_of);
    let limit = m
        .get("limit")
        .and_then(Node::as_str)
        .and_then(|l| l.trim().parse::<usize>().ok());
    let row_height = m
        .get("rowHeight")
        .and_then(Node::as_str)
        .map(|h| h.trim().to_lowercase());
    let widths = m
        .get("columnSize")
        .and_then(Node::as_map)
        .map(|sizes| {
            sizes
                .entries
                .iter()
                .take(MAX_COLUMNS + 3)
                .filter_map(|e| {
                    let w = e.value.as_str()?.trim().parse::<u32>().ok()?;
                    Some((column_of(&e.key), w.clamp(40, 2000)))
                })
                .collect()
        })
        .unwrap_or_default();
    View {
        layout,
        name,
        filters,
        columns,
        sort,
        group,
        summaries,
        cover,
        limit,
        row_height,
        widths,
    }
}

/// Read a `.base` file. YAML outside the subset is an error; parts of the
/// format the app does not handle are listed in `problems`.
pub fn read(text: &str) -> Result<Loaded, String> {
    let doc = yaml::parse(text).map_err(|e| e.to_string())?;
    let mut problems = Vec::new();
    let root = &doc.root;
    let filters = match root.get("filters") {
        None => Filter::default(),
        Some(n) => Filter::from_node(n).unwrap_or_else(|e| {
            problems.push(e);
            Filter::default()
        }),
    };
    let mut formulas = Vec::new();
    if let Some(n) = root.get("formulas") {
        match n.as_map() {
            Some(m) => {
                for e in m.entries.iter().take(MAX_FORMULAS) {
                    match &e.value {
                        Node::Scalar(s) => formulas.push((e.key.clone(), s.text.clone())),
                        _ => problems.push(format!("the formula {} is not text", e.key)),
                    }
                }
            }
            None if n.is_null() => {}
            None => problems.push("formulas must map names to expressions".into()),
        }
    }
    let mut names = Vec::new();
    if let Some(m) = root.get("properties").and_then(Node::as_map) {
        for e in &m.entries {
            if let Some(name) = e
                .value
                .as_map()
                .and_then(|p| p.get("displayName"))
                .and_then(Node::as_str)
            {
                names.push((column_of(&e.key), name.to_owned()));
            }
        }
    }
    let mut views = Vec::new();
    match root.get("views") {
        None => {}
        Some(n) if n.is_null() => {}
        Some(Node::Seq(s)) => {
            for (i, item) in s.items.iter().enumerate().take(MAX_VIEWS) {
                match item.value.as_map() {
                    Some(m) => views.push(read_view(m, i, &mut problems)),
                    None => problems.push(format!("view {} is not a set of keys", i + 1)),
                }
            }
            if s.items.len() > MAX_VIEWS {
                problems.push(format!("only the first {MAX_VIEWS} views are shown"));
            }
        }
        Some(_) => problems.push("views must be a list".into()),
    }
    Ok(Loaded {
        doc,
        base: Base {
            filters,
            formulas,
            names,
            views,
        },
        problems,
    })
}

fn write_filter(m: &mut Map, key: &str, filter: &Filter) {
    let same = m
        .get(key)
        .is_some_and(|old| Filter::from_node(old).ok().as_ref() == Some(filter));
    if same {
        return;
    }
    if filter.is_empty() {
        m.remove(key);
    } else {
        m.set(key, filter.to_node());
    }
}

fn write_view(m: &mut Map, v: &View) {
    m.update(
        "type",
        Node::plain(match v.layout {
            Layout::Table => "table",
            Layout::Cards => "cards",
            Layout::List => "list",
            Layout::Board => "board",
        }),
    );
    m.update("name", Node::str(&v.name));
    write_filter(m, "filters", &v.filters);
    // Columns: keep the old list when it names the same columns.
    let old_order: Vec<String> = m
        .get("order")
        .and_then(Node::as_seq)
        .map(|s| {
            s.items
                .iter()
                .filter_map(|i| i.value.as_str())
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default();
    let old_columns: Vec<String> = old_order
        .iter()
        .map(|id| column_of(id))
        .filter(|c| !fixed(c))
        .fold(Vec::new(), |mut acc, c| {
            if !acc.contains(&c) {
                acc.push(c);
            }
            acc
        });
    if old_columns != v.columns || m.get("order").is_none() {
        let mut ids: Vec<String> = old_order
            .iter()
            .filter(|id| fixed(&column_of(id)))
            .cloned()
            .collect();
        if ids.is_empty() {
            ids.push("file.name".into());
        }
        ids.extend(v.columns.iter().map(|c| id_of(c)));
        m.set(
            "order",
            Node::Seq(Seq::of(ids.iter().map(|id| Node::str(id)).collect())),
        );
    }
    let old_sort = m
        .get("sort")
        .and_then(Node::as_seq)
        .and_then(|s| s.items.first())
        .and_then(|i| property_and_direction(&i.value));
    if old_sort != v.sort {
        match &v.sort {
            None => {
                m.remove("sort");
            }
            Some((c, desc)) => m.set("sort", Node::Seq(Seq::of(vec![direction_node(c, *desc)]))),
        }
    }
    let old_group = m.get("groupBy").and_then(property_and_direction);
    if old_group != v.group {
        match &v.group {
            None => {
                m.remove("groupBy");
            }
            Some((c, desc)) => m.set("groupBy", direction_node(c, *desc)),
        }
    }
    // Summaries: change the ones the app knows, keep the others.
    let mut summaries = m
        .get("summaries")
        .and_then(Node::as_map)
        .cloned()
        .unwrap_or_default();
    summaries.entries.retain(|e| {
        let known = e.value.as_str().and_then(Summary::from_name).is_some();
        !known
            || v.summaries
                .iter()
                .any(|(c, _)| id_of(c) == e.key || *c == column_of(&e.key))
    });
    for (c, s) in &v.summaries {
        let key = summaries
            .entries
            .iter()
            .find(|e| column_of(&e.key) == *c)
            .map_or_else(|| id_of(c), |e| e.key.clone());
        summaries.update(&key, Node::plain(s.key()));
    }
    if summaries.entries.is_empty() {
        m.remove("summaries");
    } else {
        m.update("summaries", Node::Map(summaries));
    }
    match &v.cover {
        Some(c)
            if m.get("image")
                .and_then(Node::as_str)
                .map(column_of)
                .as_ref()
                != Some(c) =>
        {
            m.set("image", Node::str(&id_of(c)))
        }
        Some(_) => {}
        None => {
            m.remove("image");
        }
    }
    match v.limit {
        Some(n) => m.update("limit", Node::plain(&n.to_string())),
        None => {
            m.remove("limit");
        }
    }
    // Workflow slice: row height and column widths, written only when changed.
    let old_height = m
        .get("rowHeight")
        .and_then(Node::as_str)
        .map(|h| h.trim().to_lowercase());
    if old_height != v.row_height {
        match &v.row_height {
            Some(h) => m.set("rowHeight", Node::plain(h)),
            None => {
                m.remove("rowHeight");
            }
        }
    }
    let old_widths: Vec<(String, u32)> = m
        .get("columnSize")
        .and_then(Node::as_map)
        .map(|sizes| {
            sizes
                .entries
                .iter()
                .filter_map(|e| {
                    let w = e.value.as_str()?.trim().parse::<u32>().ok()?;
                    Some((column_of(&e.key), w.clamp(40, 2000)))
                })
                .collect()
        })
        .unwrap_or_default();
    if old_widths != v.widths {
        if v.widths.is_empty() {
            m.remove("columnSize");
        } else {
            let mut sizes = Map::default();
            for (c, w) in &v.widths {
                sizes.set(&id_of(c), Node::plain(&w.to_string()));
            }
            m.set("columnSize", Node::Map(sizes));
        }
    }
}

/// The file's text with `base` written into `doc`, everything else as it was.
pub fn write(doc: &Document, base: &Base) -> String {
    let mut doc = doc.clone();
    let root = &mut doc.root;
    write_filter(root, "filters", &base.filters);
    // Formulas: unchanged entries keep their form.
    let old = root
        .get("formulas")
        .and_then(Node::as_map)
        .cloned()
        .unwrap_or_default();
    let mut formulas = Map::default();
    for (name, source) in &base.formulas {
        match old.entries.iter().find(|e| e.key == *name) {
            Some(e) if e.value.as_str() == Some(source.as_str()) => {
                formulas.entries.push(e.clone())
            }
            Some(e) => {
                let mut e = e.clone();
                e.value = Node::str(source);
                formulas.entries.push(e);
            }
            None => formulas.set(name, Node::str(source)),
        }
    }
    if formulas.entries.is_empty() {
        root.remove("formulas");
    } else {
        root.update("formulas", Node::Map(formulas));
    }
    let mut views = root
        .get("views")
        .and_then(Node::as_seq)
        .cloned()
        .unwrap_or_default();
    for (i, v) in base.views.iter().enumerate() {
        let mut m = views
            .items
            .get(i)
            .and_then(|item| item.value.as_map())
            .cloned()
            .unwrap_or_default();
        write_view(&mut m, v);
        match views.items.get_mut(i) {
            Some(item) => item.value = Node::Map(m),
            None => views.items.push(yaml::Item {
                comments: Vec::new(),
                value: Node::Map(m),
                comment: None,
            }),
        }
    }
    views.items.truncate(base.views.len());
    views.flow = false;
    if views.items.is_empty() {
        root.remove("views");
    } else {
        root.update("views", Node::Seq(views));
    }
    yaml::write(&doc)
}

/// A new base with one table view.
pub fn starter(name: &str) -> Base {
    Base {
        views: vec![View {
            name: name.to_owned(),
            ..Default::default()
        }],
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FILE: &str = r#"# Books I am reading.
filters:
  and:
    - file.hasTag("book")
    - file.inFolder("Reading")
formulas:
  left: pages - read
  pace: 'round(read / days(started, today()), 1)'
properties:
  note.status:
    displayName: Status
  formula.left:
    displayName: Pages left
views:
  - type: table
    name: Shelf
    filters:
      or:
        - 'status == "reading"'
        - pages > 300
        - not:
            - file.name.contains("draft")
    order:
      - file.name
      - note.status
      - formula.left
    sort:
      - property: formula.left
        direction: DESC
      - property: file.name
        direction: ASC
    groupBy:
      property: note.status
      direction: ASC
    summaries:
      formula.left: Sum
      note.pages: Median
    rowHeight: medium
  - type: cards
    name: Covers
    image: note.cover
    order:
      - file.name
      - note.author
somethingElse:
  kept: true
"#;

    #[test]
    fn a_base_file_maps_to_views_filters_and_formulas() {
        let loaded = read(FILE).unwrap();
        assert!(loaded.problems.is_empty(), "{:?}", loaded.problems);
        let b = &loaded.base;
        assert_eq!(
            b.filters,
            Filter::Group(
                Join::All,
                vec![
                    Filter::Rule(Rule::HasTag("book".into())),
                    Filter::Rule(Rule::InFolder("Reading".into())),
                ]
            )
        );
        assert_eq!(b.formulas[0], ("left".into(), "pages - read".into()));
        assert!(b.names.contains(&("status".into(), "Status".into())));
        assert!(b
            .names
            .contains(&("formula.left".into(), "Pages left".into())));
        let shelf = &b.views[0];
        assert_eq!(shelf.columns, ["status", "formula.left"]);
        assert_eq!(shelf.sort, Some(("formula.left".into(), true)));
        assert_eq!(shelf.group, Some(("status".into(), false)));
        assert_eq!(shelf.summaries, [("formula.left".into(), Summary::Sum)]);
        let Filter::Group(Join::Any, items) = &shelf.filters else {
            panic!("{:?}", shelf.filters)
        };
        assert_eq!(
            items[0],
            Filter::Rule(Rule::Property {
                name: "status".into(),
                op: Op::Eq,
                value: "reading".into()
            })
        );
        assert_eq!(
            items[1],
            Filter::Rule(Rule::Property {
                name: "pages".into(),
                op: Op::Gt,
                value: "300".into()
            })
        );
        assert_eq!(
            items[2],
            Filter::Group(
                Join::None,
                vec![Filter::Rule(Rule::NameContains("draft".into()))]
            )
        );
        let covers = &b.views[1];
        assert_eq!(covers.layout, Layout::Cards);
        assert_eq!(covers.cover.as_deref(), Some("cover"));
        assert_eq!(covers.columns, ["author"]);
        // Writing an unchanged base gives back the same file.
        assert_eq!(write(&loaded.doc, &loaded.base), FILE);
    }

    #[test]
    fn writing_changes_only_what_changed_and_keeps_unknown_keys() {
        let loaded = read(FILE).unwrap();
        let mut b = loaded.base.clone();
        b.formulas.push(("double".into(), "pages * 2".into()));
        let v = &mut b.views[0];
        v.columns.push("formula.double".into());
        v.sort = Some(("status".into(), false));
        v.group = None;
        v.summaries = vec![("formula.double".into(), Summary::Average)];
        v.filters = Filter::Group(
            Join::All,
            vec![Filter::Rule(Rule::Property {
                name: "due".into(),
                op: Op::Le,
                value: "2027-01-31".into(),
            })],
        );
        b.views[1].layout = Layout::Table;
        let text = write(&loaded.doc, &b);
        for kept in [
            "# Books I am reading.",
            "rowHeight: medium",
            "somethingElse:\n  kept: true",
            "note.pages: Median",
            "image: note.cover",
            "pace: 'round(read / days(started, today()), 1)'",
            "displayName: Pages left",
        ] {
            assert!(text.contains(kept), "{kept} missing from\n{text}");
        }
        assert!(!text.contains("groupBy"), "{text}");
        assert!(!text.contains("formula.left: Sum"), "{text}");
        let again = read(&text).unwrap();
        assert!(again.problems.is_empty(), "{:?}", again.problems);
        assert_eq!(again.base, b, "{text}");
        assert!(text.contains("due <= date(\"2027-01-31\")"), "{text}");
        // A new file from nothing.
        let fresh = write(&Document::default(), &starter("Table"));
        assert_eq!(
            fresh,
            "views:\n  - type: table\n    name: Table\n    order:\n      - file.name\n"
        );
        assert_eq!(read(&fresh).unwrap().base, starter("Table"));
    }

    #[test]
    fn rules_read_back_as_the_expressions_they_write() {
        for (rule, source) in [
            (
                Rule::Property {
                    name: "status".into(),
                    op: Op::Ne,
                    value: "done".into(),
                },
                "status != \"done\"",
            ),
            (
                Rule::Property {
                    name: "priority".into(),
                    op: Op::Ge,
                    value: "3".into(),
                },
                "priority >= 3",
            ),
            (
                Rule::Property {
                    name: "due date".into(),
                    op: Op::Empty,
                    value: String::new(),
                },
                "note[\"due date\"].isEmpty()",
            ),
            (
                Rule::Property {
                    name: "formula.left".into(),
                    op: Op::NotEmpty,
                    value: String::new(),
                },
                "!formula.left.isEmpty()",
            ),
            (
                Rule::Property {
                    name: "title".into(),
                    op: Op::Contains,
                    value: "war".into(),
                },
                "title.contains(\"war\")",
            ),
            (Rule::HasTag("work/q1".into()), "file.hasTag(\"work/q1\")"),
            (Rule::LinksTo("Plan".into()), "file.hasLink(\"Plan\")"),
            (
                Rule::NameContains("2027".into()),
                "file.name.contains(\"2027\")",
            ),
            (
                Rule::Expr("file.mtime > now() - 7".into()),
                "file.mtime > now() - 7",
            ),
        ] {
            assert_eq!(rule.source(), source);
            assert_eq!(Rule::from_source(source).unwrap(), rule, "{source}");
        }
        assert!(Rule::from_source("status ==").is_err());
        // Something the app cannot read keeps the file read-only, saying why.
        let odd = "filters:\n  xor:\n    - a\nviews:\n  - type: map\n    name: Places\n";
        let loaded = read(odd).unwrap();
        assert_eq!(loaded.problems.len(), 2, "{:?}", loaded.problems);
        assert!(read("views: [\n").is_err());
    }

    #[test]
    fn filters_evaluate_with_groups_and_summaries_add_up() {
        struct R(&'static str, &'static str);
        impl expr::Record for R {
            fn property(&self, name: &str) -> Option<String> {
                (name == "status").then(|| self.0.to_owned())
            }
            fn file(&self, _: &str) -> Option<Value> {
                None
            }
            fn has_tag(&self, tag: &str) -> bool {
                tag == self.1
            }
            fn in_folder(&self, _: &str) -> bool {
                false
            }
            fn links_to(&self, _: &str) -> bool {
                false
            }
        }
        let filter = Filter::Group(
            Join::Any,
            vec![
                Filter::Rule(Rule::HasTag("urgent".into())),
                Filter::Group(
                    Join::None,
                    vec![Filter::Rule(Rule::Property {
                        name: "status".into(),
                        op: Op::Eq,
                        value: "done".into(),
                    })],
                ),
            ],
        );
        let check = filter.compile();
        let formulas = expr::Formulas::default();
        let now = expr::clock();
        let pass = |r: &R| {
            let env = expr::Env::new(r, &formulas, now);
            check.passes(&env, &mut None)
        };
        assert!(pass(&R("open", "")));
        assert!(!pass(&R("Done", "")));
        assert!(pass(&R("done", "urgent")));
        // A condition with no value yet does not hide anything.
        let typing = Filter::Group(
            Join::None,
            vec![Filter::Rule(Rule::Property {
                name: "status".into(),
                op: Op::Eq,
                value: " ".into(),
            })],
        )
        .compile();
        let env = expr::Env::new(&R("done", ""), &formulas, now);
        assert!(typing.passes(&env, &mut None));
        let broken = Filter::Rule(Rule::Expr("nope()".into())).compile();
        let mut error = None;
        let env = expr::Env::new(&R("", ""), &formulas, now);
        assert!(!broken.passes(&env, &mut error));
        assert_eq!(error.as_deref(), Some("Unknown function nope"));
        let values: Vec<Value> = ["3", "", "4.5", "x", "2026-01-02"]
            .iter()
            .map(|t| Value::from_text(t))
            .collect();
        assert_eq!(Summary::Count.of(&values), "4");
        assert_eq!(Summary::Empty.of(&values), "1");
        assert_eq!(Summary::Sum.of(&values), "7.5");
        assert_eq!(Summary::Average.of(&values), "3.75");
        assert_eq!(Summary::Min.of(&values[..3]), "3");
        assert_eq!(Summary::Max.of(&values[..3]), "4.5");
        assert_eq!(Summary::from_name("average"), Some(Summary::Average));
        assert_eq!(Summary::from_name("Filled"), Some(Summary::Count));
        assert_eq!(Summary::Count.key(), "Filled");
    }
}
