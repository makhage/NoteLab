//! Tree views (mm-charts slice, `treeView-beta`): a file tree or outline
//! written by indentation or with box-drawing branches (`├──`, `└──`, `│`
//! and their heavy forms), folders marked by a trailing `/` (or by having
//! children) and drawn in bold, `:::highlight`, `## description` and
//! `icon(name)` after a label, connector lines, and folder and file glyphs
//! drawn here (`showIcons`). `classDef` styles any class given with
//! `:::name` (`highlight` has its own look).
//!
//! Icon packs are never loaded: a named icon (`icon(pack:name)`, an
//! unprefixed one through `defaultIconPack`, or one `extensionIcons` and
//! `filenameIcons` map to) draws a neutral glyph and its name; `none` hides
//! an icon. Settings: `treeView.rowIndent`, `paddingX`, `paddingY`,
//! `lineThickness`, `showIcons`, `defaultIconPack`, `filenameIcons` and
//! `extensionIcons`; theme variables (`themeVariables.treeView.…`):
//! `labelFontSize`, `labelColor`, `lineColor`, `iconColor`,
//! `descriptionColor`, `highlightBg` and `highlightStroke`.
use super::charts_kit::{self as kit, find_outside, left_text};
use super::egui::{pos2, Pos2, Rect};
use super::paint::LineStyle;
use super::{
    clean_label, parse_colors, Colors, ParseError, Placed, PlacedLine, PlacedShape, ShapeKind,
    Tone, Vec2, MAX_DEPTH, MAX_NODES,
};

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct TItem {
    pub label: String,
    pub depth: usize,
    pub parent: Option<usize>,
    pub dir: bool,
    pub class: Option<String>,
    pub icon: Option<String>,
    pub description: Option<String>,
}
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct TreeView {
    pub items: Vec<TItem>,
    /// Written with box-drawing branches (the top level hangs from a trunk).
    pub boxed: bool,
    pub show_icons: bool,
    /// Extensions (`.txt`, lower case) and file names, and the icon each
    /// maps to (`none` hides it).
    pub icon_map: Vec<(String, String)>,
    /// `defaultIconPack`: the pack unprefixed icon names belong to.
    pub icon_pack: Option<String>,
    pub row_indent: f32,
    pub padding: (f32, f32),
    pub line_width: f32,
    pub label_size: f32,
    pub label_color: Option<[u8; 3]>,
    pub line_color: Option<[u8; 3]>,
    pub icon_color: Option<[u8; 3]>,
    pub description_color: Option<[u8; 3]>,
    /// `highlightBg` (with its alpha) and `highlightStroke`.
    pub highlight: (Option<([u8; 3], Option<f32>)>, Option<[u8; 3]>),
    pub classes: Vec<(String, Colors)>,
}

const BRANCHES: [char; 4] = ['├', '└', '┣', '┗'];
const TRUNKS: [char; 2] = ['│', '┃'];

/// The column a line's item starts at and the text after it. With
/// box-drawing the item sits just right of its branch glyph, so in pasted
/// `tree` output the root line above (column 0) is its parent.
fn level(line: &str) -> (usize, &str, bool) {
    let mut col = 0usize;
    for (i, c) in line.char_indices() {
        if c == '\t' {
            col += 4;
        } else if c.is_whitespace() || TRUNKS.contains(&c) {
            col += 1;
        } else if BRANCHES.contains(&c) {
            let rest = line[i + c.len_utf8()..]
                .trim_start_matches(['─', '━', '-'])
                .trim_start();
            return (col + 1, rest, true);
        } else {
            return (col, &line[i..], false);
        }
    }
    (col, "", false)
}

fn item_text(text: &str) -> (String, Option<String>, Option<String>, Option<String>) {
    let (main, description) = match find_outside(text, "##") {
        Some(i) => (
            &text[..i],
            Some(clean_label(&text[i + 2..])).filter(|d| !d.is_empty()),
        ),
        None => (text, None),
    };
    let mut cut = main.len();
    let mut class = None;
    let mut icon = None;
    if let Some(i) = find_outside(main, ":::") {
        cut = cut.min(i);
        let name: String = main[i + 3..]
            .chars()
            .take_while(|c| !c.is_whitespace())
            .take(40)
            .collect();
        class = Some(name).filter(|n| !n.is_empty());
    }
    if let Some(i) = find_outside(main, "icon(") {
        cut = cut.min(i);
        if let Some(end) = main[i..].find(')') {
            icon = Some(
                main[i + 5..i + end]
                    .trim()
                    .chars()
                    .take(60)
                    .collect::<String>(),
            )
            .filter(|n| !n.is_empty());
        }
    }
    (clean_label(main[..cut].trim()), class, icon, description)
}

pub(crate) fn parse(lines: &[(usize, &str)]) -> Result<TreeView, ParseError> {
    let cfg = kit::config();
    let px = |key: &str| kit::num(&cfg, &[&format!("treeView.{key}")]);
    let theme = |key: &str| format!("themeVariables.treeView.{key}");
    let rgb = |key: &str| kit::color(&cfg, &[&theme(key)]).map(|c| c.0);
    let mut icon_map = Vec::new();
    for prefix in ["treeView.filenameIcons.", "treeView.extensionIcons."] {
        for (path, value) in cfg.entries() {
            if let Some(name) = path.strip_prefix(prefix) {
                if icon_map.len() < 128 && !value.trim().is_empty() {
                    let name = if prefix.contains("extension") {
                        name.to_ascii_lowercase()
                    } else {
                        name.to_owned()
                    };
                    icon_map.push((name, value.trim().to_owned()));
                }
            }
        }
    }
    let mut t = TreeView {
        items: Vec::new(),
        boxed: false,
        show_icons: kit::flag(&cfg, &["treeView.showIcons"]).unwrap_or(false),
        icon_map,
        icon_pack: kit::text(&cfg, &["treeView.defaultIconPack"]).map(str::to_owned),
        row_indent: px("rowIndent").map_or(10.0, |v| v.clamp(0.0, 120.0)),
        padding: (
            px("paddingX").map_or(5.0, |v| v.clamp(0.0, 40.0)),
            px("paddingY").map_or(5.0, |v| v.clamp(0.0, 40.0)),
        ),
        line_width: px("lineThickness").map_or(1.0, |v| v.clamp(0.0, 8.0)),
        label_size: kit::font_size(&cfg, &[&theme("labelFontSize")], 16.0, 1.0).unwrap_or(1.0),
        label_color: rgb("labelColor"),
        line_color: rgb("lineColor"),
        icon_color: rgb("iconColor"),
        description_color: rgb("descriptionColor"),
        highlight: (
            kit::color(&cfg, &[&theme("highlightBg")]),
            rgb("highlightStroke"),
        ),
        classes: Vec::new(),
    };
    let mut stack: Vec<(usize, usize)> = Vec::new();
    for &(_, line) in lines {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with("%%") {
            continue;
        }
        // `classDef name fill:…,stroke:…,color:…`.
        if let Some(rest) = trimmed.strip_prefix("classDef ") {
            let (names, style) = rest
                .trim()
                .split_once(char::is_whitespace)
                .unwrap_or((rest.trim(), ""));
            let colors = parse_colors(style.trim().trim_end_matches(';'));
            for name in names.split(',') {
                if t.classes.len() < 64 {
                    t.classes.push((name.trim().to_owned(), colors));
                }
            }
            continue;
        }
        let (col, text, branch) = level(line);
        if text.trim().is_empty() || text.trim().starts_with("%%") {
            continue;
        }
        if t.items.len() >= MAX_NODES {
            break;
        }
        while stack.last().is_some_and(|&(d, _)| d >= col) {
            stack.pop();
        }
        let mut parent = stack.last().map(|&(_, i)| i);
        while let Some(p) = parent {
            if t.items[p].depth + 1 < MAX_DEPTH * 2 {
                break;
            }
            parent = t.items[p].parent;
        }
        // The top level hangs from a trunk only when it is drawn with
        // branches itself (not under a root line, as `tree` prints it).
        t.boxed |= branch && parent.is_none();
        let depth = parent.map_or(0, |p| t.items[p].depth + 1);
        let (label, class, icon, description) = item_text(text);
        let dir = label.ends_with('/');
        t.items.push(TItem {
            label,
            depth,
            parent,
            dir,
            class,
            icon,
            description,
        });
        stack.push((col, t.items.len() - 1));
    }
    let parents: Vec<usize> = t.items.iter().filter_map(|i| i.parent).collect();
    for p in parents {
        t.items[p].dir = true;
    }
    Ok(t)
}

/// A folder: a tab and a body (in `ink`'s colour when `iconColor` is set).
fn folder(at: Pos2, ink: Option<[u8; 3]>, out: &mut Vec<PlacedShape>) {
    let (x, y) = (at.x, at.y - 6.0);
    let (fill, line) = match ink {
        Some([r, g, b]) => (Tone::Rgb(r, g, b, 60), Tone::Rgb(r, g, b, 255)),
        None => (Tone::Soft(6), Tone::Series(6)),
    };
    out.push(
        PlacedShape::new(ShapeKind::Polygon(vec![
            pos2(x, y + 1.5),
            pos2(x + 5.5, y + 1.5),
            pos2(x + 7.0, y + 3.0),
            pos2(x + 15.0, y + 3.0),
            pos2(x + 15.0, y + 12.0),
            pos2(x, y + 12.0),
        ]))
        .fill(fill)
        .stroke(line, 1.2),
    );
    out.push(
        PlacedShape::new(ShapeKind::Polyline(vec![
            pos2(x, y + 5.0),
            pos2(x + 15.0, y + 5.0),
        ]))
        .stroke(line, 1.0),
    );
}
/// A page with its corner folded.
fn file(at: Pos2, ink: Option<[u8; 3]>, out: &mut Vec<PlacedShape>) {
    let (x, y) = (at.x + 2.0, at.y - 7.0);
    let (line, rule) = match ink {
        Some([r, g, b]) => (Tone::Rgb(r, g, b, 255), Tone::Rgb(r, g, b, 140)),
        None => (Tone::Muted, Tone::Quiet),
    };
    out.push(
        PlacedShape::new(ShapeKind::Polygon(vec![
            pos2(x, y),
            pos2(x + 7.5, y),
            pos2(x + 11.0, y + 3.5),
            pos2(x + 11.0, y + 14.0),
            pos2(x, y + 14.0),
        ]))
        .fill(Tone::Paper)
        .stroke(line, 1.1),
    );
    out.push(
        PlacedShape::new(ShapeKind::Polyline(vec![
            pos2(x + 7.5, y),
            pos2(x + 7.5, y + 3.5),
            pos2(x + 11.0, y + 3.5),
        ]))
        .stroke(line, 1.0),
    );
    for k in 0..2 {
        let ly = y + 7.0 + k as f32 * 3.0;
        out.push(
            PlacedShape::new(ShapeKind::Polyline(vec![
                pos2(x + 2.5, ly),
                pos2(x + 8.5, ly),
            ]))
            .stroke(rule, 1.0),
        );
    }
}
/// A named icon Note Lab does not have: a neutral rounded square.
fn neutral(at: Pos2, ink: Option<[u8; 3]>, out: &mut Vec<PlacedShape>) {
    let (fill, line) = match ink {
        Some([r, g, b]) => (Tone::Rgb(r, g, b, 60), Tone::Rgb(r, g, b, 255)),
        None => (Tone::Soft(7), Tone::Series(7)),
    };
    out.push(
        PlacedShape::new(ShapeKind::Rect {
            rect: Rect::from_center_size(pos2(at.x + 7.5, at.y), Vec2::splat(12.0)),
            radius: 3.0,
        })
        .fill(fill)
        .stroke(line, 1.1),
    );
    out.push(
        PlacedShape::new(ShapeKind::Ellipse {
            center: pos2(at.x + 7.5, at.y),
            radius: Vec2::splat(2.0),
        })
        .fill(line),
    );
}

/// The icon an item shows: `None` for none, `Some(None)` for the built-in
/// folder or file glyph, `Some(Some(name))` for a named one (its pack
/// added from `defaultIconPack` when it has none).
fn icon_of(t: &TreeView, item: &TItem) -> Option<Option<String>> {
    let named = |name: &str| -> Option<Option<String>> {
        let name = name.trim();
        if name == "none" {
            return None;
        }
        Some(Some(match (&t.icon_pack, name.contains(':')) {
            (Some(pack), false) => format!("{pack}:{name}"),
            _ => name.to_owned(),
        }))
    };
    if let Some(icon) = &item.icon {
        return named(icon);
    }
    if !t.show_icons {
        return None;
    }
    let file_name = item.label.trim_end_matches('/');
    let ext = file_name
        .rsplit_once('.')
        .map(|(_, e)| format!(".{}", e.to_ascii_lowercase()));
    let mapped = t
        .icon_map
        .iter()
        .find(|(k, _)| k == file_name)
        .or_else(|| t.icon_map.iter().find(|(k, _)| Some(k) == ext.as_ref()));
    match mapped {
        Some((_, icon)) => named(icon),
        None => Some(None),
    }
}

pub(crate) fn layout(t: &TreeView, measure: &dyn Fn(&str) -> Vec2) -> Placed {
    let mut placed = Placed::default();
    let size = t.label_size;
    let line_h = measure("Ag").y * size;
    let row = line_h + 2.0 * t.padding.1 + 2.0;
    let indent = t.row_indent + 14.0;
    let shift = if t.boxed { 1.0 } else { 0.0 };
    let x_of = |d: usize| (d as f32 + shift) * indent;
    let y_of = |i: usize| i as f32 * row + row / 2.0;
    let rgb = |c: [u8; 3]| Tone::Rgb(c[0], c[1], c[2], 255);
    let line_tone = t.line_color.map_or(Tone::Line, rgb);
    let ink = t.label_color.map_or(Tone::Ink, rgb);
    let note = t.description_color.map_or(Tone::Series(5), rgb);
    // Connectors: from each parent's glyph down to its last child, and a
    // branch to every child, `lineThickness` wide.
    let stem = 7.5;
    let mut last_child: Vec<Option<usize>> = vec![None; t.items.len()];
    let mut last_root = None;
    for (i, item) in t.items.iter().enumerate() {
        match item.parent {
            Some(p) => last_child[p] = Some(i),
            None => last_root = Some(i),
        }
    }
    let width = (t.line_width * 1.3).max(0.0);
    for (i, item) in t.items.iter().enumerate() {
        if width <= 0.0 {
            break;
        }
        let (x, y) = match item.parent {
            Some(p) => (x_of(t.items[p].depth) + stem, y_of(p) + line_h / 2.0 + 2.0),
            None if t.boxed => (stem, 0.0),
            None => continue,
        };
        let last = match item.parent {
            Some(p) => last_child[p] == Some(i),
            None => last_root == Some(i),
        };
        let cy = y_of(i);
        let points = if last {
            vec![pos2(x, y), pos2(x, cy), pos2(x_of(item.depth) - 3.0, cy)]
        } else {
            vec![pos2(x, cy), pos2(x_of(item.depth) - 3.0, cy)]
        };
        if (width - 1.3).abs() > 0.01 {
            placed.line_styles.push((
                placed.lines.len(),
                LineStyle {
                    width: Some(width),
                    ..LineStyle::default()
                },
            ));
        }
        placed.lines.push(PlacedLine::new(points).color(line_tone));
    }
    for (i, item) in t.items.iter().enumerate() {
        let x = x_of(item.depth);
        let y = y_of(i);
        let icon = icon_of(t, item);
        let mut lx = x + t.padding.0 - 3.0;
        if let Some(name) = &icon {
            let at = pos2(x, y);
            match name {
                Some(_) => neutral(at, t.icon_color, &mut placed.shapes),
                None if item.dir => folder(at, t.icon_color, &mut placed.shapes),
                None => file(at, t.icon_color, &mut placed.shapes),
            }
            lx = x + 15.0 + t.padding.0 + 2.0;
        }
        // A class's colours: `highlight`'s own (or `classDef highlight`),
        // any other from its `classDef`.
        let class = item.class.as_deref();
        let defined = class.and_then(|c| t.classes.iter().rev().find(|(n, _)| n == c).map(|x| x.1));
        let ground = match (class, defined) {
            (Some(_), Some(colors)) if colors.fill.is_some() || colors.stroke.is_some() => Some((
                colors.fill.map(|[r, g, b]| Tone::Rgb(r, g, b, 255)),
                colors.stroke.map(rgb),
            )),
            (Some("highlight"), _) => {
                let (bg, line) = t.highlight;
                let fill = match bg {
                    Some(([r, g, b], a)) => {
                        Tone::Rgb(r, g, b, (a.unwrap_or(1.0) * 255.0).round() as u8)
                    }
                    None => Tone::Rgb(255, 193, 7, 38),
                };
                Some((
                    Some(fill),
                    Some(line.map_or(Tone::Rgb(255, 193, 7, 255), rgb)),
                ))
            }
            _ => None,
        };
        let text_tone = defined
            .and_then(|c| c.color)
            .map(rgb)
            .or_else(|| defined.and_then(|c| c.fill).map(super::paint::readable_on))
            .unwrap_or(ink);
        let label = if item.dir {
            kit::left_bold(item.label.clone(), lx, y, size, measure)
        } else {
            left_text(item.label.clone(), lx, y, size, measure)
        }
        .color(text_tone);
        let label_w = if item.dir {
            kit::measured_bold(&item.label, size, measure).x
        } else {
            kit::measured(&item.label, size, measure).x
        };
        let mut right = lx + label_w;
        let grounded = ground.is_some();
        if let Some((fill, line)) = ground {
            let mut shape = PlacedShape::new(ShapeKind::Rect {
                rect: Rect::from_min_max(
                    pos2(x - 4.0, y - row / 2.0 + 2.0),
                    pos2(right + 8.0, y + row / 2.0 - 2.0),
                ),
                radius: 4.0,
            })
            .back();
            if let Some(f) = fill {
                shape = shape.fill(f);
            }
            if let Some(l) = line {
                shape = shape.stroke(l, 1.2);
            }
            placed.shapes.push(shape);
        }
        placed.texts.push(label);
        // Past a row's ground, not on its edge.
        if grounded {
            right += 8.0;
        }
        if let Some(Some(name)) = &icon {
            let text = format!("[{name}]");
            placed.texts.push(
                left_text(text.clone(), right + 8.0, y, size * 0.8, measure).color(Tone::Muted),
            );
            right += 8.0 + kit::measured(&text, size * 0.8, measure).x;
        }
        if let Some(d) = &item.description {
            placed.texts.push(
                left_text(
                    kit::elide(d, 320.0, size * 0.92, measure),
                    right + 14.0,
                    y,
                    size * 0.92,
                    measure,
                )
                .italic()
                .color(note),
            );
        }
    }
    kit::finish(&mut placed, measure, 14.0);
    placed
}
