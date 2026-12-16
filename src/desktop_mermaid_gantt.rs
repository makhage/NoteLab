//! Gantt charts (mermaid slice): `dateFormat` and `axisFormat`, sections,
//! tasks with ids, starts (dates or `after` other tasks), ends (dates,
//! lengths in minutes, hours, days or weeks, or `until` another task),
//! `done`/`active`/`crit`/`milestone`, `excludes` (weekends, weekdays and
//! dates), `tickInterval`, and a today marker (`todayMarker off` hides it).
//! Dates are read and written with the app's own `dates` and
//! `date_format`.
use super::egui::{pos2, Rect};
use super::{
    clean_label, fail, quote, Align, ParseError, Placed, PlacedLine, PlacedShape, PlacedText,
    ShapeKind, Tone, Vec2, MAX_ITEMS,
};
use crate::date_format;
use crate::dates::Date;
use std::collections::HashMap;

const DAY: i64 = 1440;

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Task {
    pub id: Option<String>,
    pub label: String,
    pub section: usize,
    /// Minutes since 1970-01-01 00:00 (local, as written).
    pub start: i64,
    pub end: i64,
    pub done: bool,
    pub active: bool,
    pub crit: bool,
    pub milestone: bool,
    /// mm-polish: a vertical marker across the chart (`vert`), not a row.
    pub vert: bool,
}
/// mm-polish: `todayMarker stroke-width:5px,stroke:#0f0,opacity:0.5`.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub(crate) struct Marker {
    pub color: Option<[u8; 3]>,
    pub width: Option<f32>,
    pub opacity: Option<f32>,
}
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Gantt {
    pub title: Option<String>,
    pub sections: Vec<String>,
    pub tasks: Vec<Task>,
    pub axis_format: Option<String>,
    pub tick: Option<i64>,
    /// Where today is, unless `todayMarker off`.
    pub today: Option<i64>,
    /// mm-polish: the today marker's style, `displayMode: compact` (tasks
    /// share rows when they do not overlap), `topAxis` (dates above the
    /// rows too) and the day weeks start on (`weekday`, 0 is Monday).
    pub marker: Marker,
    pub compact: bool,
    pub top_axis: bool,
    pub week_start: i64,
    /// fin-polish: excluded days (shaded in the chart).
    pub excluded_weekdays: [bool; 7],
    pub excluded_dates: Vec<i64>,
}

enum Start {
    Previous,
    At(i64),
    After(Vec<String>),
}
enum Finish {
    Length(f64, bool),
    At(i64),
    Until(String),
}
struct Spec {
    line: usize,
    id: Option<String>,
    label: String,
    section: usize,
    start: Start,
    finish: Finish,
    done: bool,
    active: bool,
    crit: bool,
    milestone: bool,
    vert: bool,
}

/// `text` as minutes since 1970 under a `dateFormat` pattern.
pub(crate) fn read_time(text: &str, pattern: &str) -> Option<i64> {
    let text = text.trim();
    match pattern.trim() {
        "X" => return text.parse::<i64>().ok().map(|s| s.div_euclid(60)),
        "x" => return text.parse::<i64>().ok().map(|ms| ms.div_euclid(60_000)),
        _ => {}
    }
    let pattern = pattern.trim();
    // The date part, then an optional time part (`HH:mm`, `hh:mm A`).
    let time_at = pattern
        .char_indices()
        .find(|&(i, c)| {
            matches!(c, 'H' | 'h')
                || (c == 'm' && !pattern[..i].ends_with('m') && pattern[i..].starts_with("mm"))
        })
        .map(|(i, _)| i);
    let Some(at) = time_at else {
        let d = date_format::parse(text, pattern)?;
        return Some(date_format::days(d) * DAY);
    };
    let date_pattern = pattern[..at].trim_end();
    let words = date_pattern.split_whitespace().count();
    let text_words: Vec<&str> = text.split_whitespace().collect();
    if text_words.len() < words + 1 {
        return None;
    }
    let date = if words == 0 {
        0
    } else {
        let d = date_format::parse(&text_words[..words].join(" "), date_pattern)?;
        date_format::days(d) * DAY
    };
    let clock = text_words[words..].join(" ");
    let (clock, pm) = match clock.to_ascii_lowercase() {
        c if c.ends_with("pm") => (c.trim_end_matches("pm").trim().to_owned(), Some(true)),
        c if c.ends_with("am") => (c.trim_end_matches("am").trim().to_owned(), Some(false)),
        c => (c, None),
    };
    let mut parts = clock.split(':').map(|p| p.trim().parse::<i64>());
    let mut h = parts.next()?.ok()?;
    let m = parts.next().map_or(Some(0), |p| p.ok())?;
    if let Some(pm) = pm {
        h = h % 12 + if pm { 12 } else { 0 };
    }
    if !(0..24).contains(&h) || !(0..60).contains(&m) {
        return None;
    }
    Some(date + h * 60 + m)
}

/// `3d`, `1.5w`, `24h`, `30m`, `90s`: minutes, and whether it counts days
/// (for excluded days).
fn length(text: &str) -> Option<(f64, bool)> {
    let t = text.trim();
    let split = t
        .find(|c: char| !(c.is_ascii_digit() || c == '.'))
        .unwrap_or(t.len());
    let n: f64 = t[..split].parse().ok()?;
    if !n.is_finite() || n < 0.0 || n > 100_000.0 {
        return None;
    }
    Some(match &t[split..] {
        "ms" => (n / 60_000.0, false),
        "s" => (n / 60.0, false),
        "m" | "min" => (n, false),
        "h" => (n * 60.0, false),
        "d" => (n * 1440.0, true),
        "w" => (n * 7.0 * 1440.0, true),
        // mm-polish: months and years (calendar averages).
        "M" => (n * 30.0 * 1440.0, true),
        "y" => (n * 365.0 * 1440.0, true),
        _ => return None,
    })
}

fn weekday_index(name: &str) -> Option<usize> {
    let n = name.to_ascii_lowercase();
    [
        "monday",
        "tuesday",
        "wednesday",
        "thursday",
        "friday",
        "saturday",
        "sunday",
    ]
    .iter()
    .position(|d| *d == n)
}

/// Days excluded from lengths in days.
struct Excluded {
    weekdays: [bool; 7],
    dates: Vec<i64>,
}
impl Excluded {
    fn any(&self) -> bool {
        self.weekdays.iter().any(|&w| w) || !self.dates.is_empty()
    }
    fn is(&self, day: i64) -> bool {
        let weekday = (day + 3).rem_euclid(7) as usize;
        self.weekdays[weekday] || self.dates.contains(&day)
    }
    /// `start` plus `minutes` of working time when the length is in days.
    fn add(&self, start: i64, minutes: f64, in_days: bool) -> i64 {
        if !in_days || !self.any() {
            return start + minutes.round() as i64;
        }
        let days = minutes / DAY as f64;
        let whole = days.floor() as i64;
        let frac = ((days - whole as f64) * DAY as f64).round() as i64;
        let (mut d, offset) = (start.div_euclid(DAY), start.rem_euclid(DAY));
        let mut left = whole;
        let mut guard = 0;
        while left > 0 && guard < 20_000 {
            if !self.is(d) {
                left -= 1;
            }
            d += 1;
            guard += 1;
        }
        d * DAY + offset + frac
    }
}

pub(crate) fn parse(lines: &[(usize, &str)]) -> Result<Gantt, ParseError> {
    let mut g = Gantt {
        title: None,
        sections: Vec::new(),
        tasks: Vec::new(),
        axis_format: None,
        tick: None,
        today: None,
        marker: Marker::default(),
        compact: false,
        top_axis: false,
        week_start: 0,
        excluded_weekdays: [false; 7],
        excluded_dates: Vec::new(),
    };
    // mm-polish: settings that change how tasks are read.
    let mut inclusive =
        super::reading_config(|c| c.flag(&["gantt.inclusiveEndDates", "inclusiveEndDates"]))
            .unwrap_or(false);
    let mut weekends = false;
    let mut weekend_friday = false;
    let mut pattern = "YYYY-MM-DD".to_owned();
    let mut excluded = Excluded {
        weekdays: [false; 7],
        dates: Vec::new(),
    };
    let mut marker = true;
    let mut specs: Vec<Spec> = Vec::new();
    for &(no, line) in lines {
        let st = line.trim();
        if st.is_empty() || st.starts_with("%%") {
            continue;
        }
        let word = st.split_whitespace().next().unwrap_or("");
        let rest = st[word.len()..].trim();
        match word {
            "title" => {
                g.title = Some(clean_label(rest));
                continue;
            }
            "dateFormat" => {
                if rest.is_empty() || rest.chars().count() > date_format::MAX_PATTERN {
                    return fail(no, "`dateFormat` needs a pattern such as YYYY-MM-DD");
                }
                pattern = rest.to_owned();
                continue;
            }
            "axisFormat" => {
                g.axis_format = Some(rest.chars().take(40).collect());
                continue;
            }
            "tickInterval" => {
                let split = rest
                    .find(|c: char| !c.is_ascii_digit())
                    .unwrap_or(rest.len());
                let n: i64 = rest[..split].parse().unwrap_or(0);
                let unit = match &rest[split..] {
                    // Note Lab counts in minutes.
                    "millisecond" | "second" => 1,
                    "minute" => 1,
                    "hour" => 60,
                    "day" => DAY,
                    "week" => 7 * DAY,
                    "month" => 30 * DAY,
                    _ => 0,
                };
                if n <= 0 || unit == 0 {
                    return fail(no, "`tickInterval` is a number and a unit, such as 1week");
                }
                // At most ten years; a count too large to multiply is that.
                g.tick = Some(
                    n.checked_mul(unit)
                        .map_or(3650 * DAY, |t| t.min(3650 * DAY)),
                );
                continue;
            }
            "excludes" => {
                for part in rest
                    .split([',', ' '])
                    .map(str::trim)
                    .filter(|p| !p.is_empty())
                {
                    if part.eq_ignore_ascii_case("weekends") {
                        weekends = true;
                    } else if let Some(w) = weekday_index(part) {
                        excluded.weekdays[w] = true;
                    } else if let Some(t) = read_time(part, &pattern) {
                        if excluded.dates.len() < 400 {
                            excluded.dates.push(t.div_euclid(DAY));
                        }
                    } else {
                        return fail(no, format!("`{}` is not a day to exclude", quote(part)));
                    }
                }
                continue;
            }
            "todayMarker" => {
                marker = rest != "off";
                // mm-polish: a style for the marker.
                for part in rest.split(',') {
                    if let Some((k, v)) = part.split_once(':') {
                        let v = v.trim();
                        match k.trim() {
                            "stroke" => g.marker.color = super::parse_color(v),
                            "stroke-width" => {
                                g.marker.width = v
                                    .trim_end_matches("px")
                                    .parse::<f32>()
                                    .ok()
                                    .filter(|w| w.is_finite())
                                    .map(|w| w.clamp(0.5, 10.0))
                            }
                            "opacity" => {
                                g.marker.opacity = v
                                    .parse::<f32>()
                                    .ok()
                                    .filter(|o| o.is_finite())
                                    .map(|o| o.clamp(0.05, 1.0))
                            }
                            _ => {}
                        }
                    }
                }
                continue;
            }
            // mm-polish: chart settings written in the chart.
            "inclusiveEndDates" => {
                inclusive = true;
                continue;
            }
            "topAxis" => {
                g.top_axis = true;
                continue;
            }
            "displayMode" => {
                g.compact = rest.trim_start_matches(':').trim() == "compact";
                continue;
            }
            "weekday" => {
                if let Some(w) = weekday_index(rest) {
                    g.week_start = w as i64;
                }
                continue;
            }
            "weekend" => {
                weekend_friday = rest.trim().eq_ignore_ascii_case("friday");
                continue;
            }
            "section" => {
                if g.sections.len() < 64 {
                    g.sections.push(clean_label(rest));
                }
                continue;
            }
            // `click` lines (links and callbacks) are never followed.
            "includes" | "click" | "accTitle" | "accDescr" => continue,
            _ => {}
        }
        if specs.len() >= MAX_ITEMS {
            continue;
        }
        let Some((label, meta)) = st.split_once(':') else {
            return fail(
                no,
                format!(
                    "`{}` is not a task; write `Name : start, length`",
                    quote(st)
                ),
            );
        };
        let mut items: Vec<&str> = meta
            .split(',')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .collect();
        let (mut done, mut active, mut crit, mut milestone) = (false, false, false, false);
        let mut vert = false;
        while let Some(first) = items.first() {
            match *first {
                "done" => done = true,
                "active" => active = true,
                "crit" => crit = true,
                "milestone" => milestone = true,
                "vert" => vert = true,
                _ => break,
            }
            items.remove(0);
        }
        let (id, start, finish) = match items.len() {
            0 => return fail(no, "a task needs a start and a length, or a length"),
            1 => (None, None, items[0]),
            2 => (None, Some(items[0]), items[1]),
            _ => (Some(items[0]), Some(items[1]), items[2]),
        };
        let start = match start {
            None => Start::Previous,
            Some(s) => match s.strip_prefix("after ") {
                Some(ids) => Start::After(ids.split_whitespace().map(str::to_owned).collect()),
                None => match read_time(s, &pattern) {
                    Some(t) => Start::At(t),
                    None => {
                        return fail(
                            no,
                            format!("`{}` is not a date written as {pattern}", quote(s)),
                        )
                    }
                },
            },
        };
        let finish = if let Some(other) = finish.strip_prefix("until ") {
            Finish::Until(other.trim().to_owned())
        } else if let Some((m, days)) = length(finish) {
            Finish::Length(m, days)
        } else if let Some(t) = read_time(finish, &pattern) {
            // mm-polish: `inclusiveEndDates` counts an end date's own day.
            let dated = !pattern.contains(['H', 'h', 'm', 's', 'X', 'x']);
            Finish::At(if inclusive && dated { t + DAY } else { t })
        } else {
            return fail(
                no,
                format!(
                    "`{}` is not a length (3d, 1w, 12h) or a date written as {pattern}",
                    quote(finish)
                ),
            );
        };
        if g.sections.is_empty() {
            g.sections.push(String::new());
        }
        specs.push(Spec {
            line: no,
            id: id.map(str::to_owned),
            label: super::wrap(&clean_label(label), 60),
            section: g.sections.len() - 1,
            start,
            finish,
            done,
            active,
            crit,
            milestone,
            vert,
        });
    }
    if weekends {
        let (a, b) = if weekend_friday { (4, 5) } else { (5, 6) };
        excluded.weekdays[a] = true;
        excluded.weekdays[b] = true;
    }
    // Resolve starts and ends; `after` may name later tasks.
    let n = specs.len();
    let mut when: Vec<Option<(i64, i64)>> = vec![None; n];
    let ids: HashMap<&str, usize> = specs
        .iter()
        .enumerate()
        .filter_map(|(i, s)| s.id.as_deref().map(|id| (id, i)))
        .collect();
    for _ in 0..=n.min(MAX_ITEMS) {
        let mut progress = false;
        for i in 0..n {
            if when[i].is_some() {
                continue;
            }
            let s = &specs[i];
            let start = match &s.start {
                Start::At(t) => Some(*t),
                Start::Previous => {
                    if i == 0 {
                        return fail(s.line, "the first task needs a start date");
                    }
                    when[i - 1].map(|w| w.1)
                }
                Start::After(list) => {
                    let mut latest: Option<i64> = None;
                    let mut ready = true;
                    for id in list {
                        let Some(&j) = ids.get(id.as_str()) else {
                            return fail(s.line, format!("no task has the id `{}`", quote(id)));
                        };
                        match when[j] {
                            Some(w) => latest = Some(latest.map_or(w.1, |l| l.max(w.1))),
                            None => ready = false,
                        }
                    }
                    if ready {
                        latest
                    } else {
                        None
                    }
                }
            };
            let Some(start) = start else { continue };
            let end = match &s.finish {
                Finish::Length(m, days) => Some(excluded.add(start, *m, *days)),
                Finish::At(t) => Some((*t).max(start)),
                Finish::Until(id) => {
                    let Some(&j) = ids.get(id.as_str()) else {
                        return fail(s.line, format!("no task has the id `{}`", quote(id)));
                    };
                    when[j].map(|w| w.0.max(start))
                }
            };
            if let Some(end) = end {
                // mm-polish: a milestone sits halfway along its length.
                let at = start + (end - start) / 2;
                when[i] = Some(if s.milestone { (at, at) } else { (start, end) });
                progress = true;
            }
        }
        if !progress {
            break;
        }
    }
    for (i, s) in specs.into_iter().enumerate() {
        let Some((start, end)) = when[i] else {
            return fail(s.line, "this task waits on a task that waits on it");
        };
        g.tasks.push(Task {
            id: s.id,
            label: s.label,
            section: s.section,
            start,
            end,
            done: s.done,
            active: s.active,
            crit: s.crit,
            milestone: s.milestone,
            vert: s.vert,
        });
    }
    if marker {
        let fixed = TODAY.load(std::sync::atomic::Ordering::Relaxed);
        g.today = if fixed != i64::MIN {
            Some(fixed)
        } else {
            let (date, (h, m)) = crate::dates::now();
            Some(date_format::days(date) * DAY + i64::from(h) * 60 + i64::from(m))
        };
    }
    g.excluded_weekdays = excluded.weekdays;
    g.excluded_dates = excluded.dates.clone();
    Ok(g)
}

/// fin-polish: a fixed "today" (minutes since 1970), for tests and review
/// shots; `i64::MIN` reads the clock.
static TODAY: std::sync::atomic::AtomicI64 = std::sync::atomic::AtomicI64::new(i64::MIN);
#[cfg(test)]
pub(crate) fn set_today(minutes: Option<i64>) {
    TODAY.store(
        minutes.unwrap_or(i64::MIN),
        std::sync::atomic::Ordering::Relaxed,
    );
}

// ---------------------------------------------------------------- layout

/// A d3-style `axisFormat` (`%Y-%m-%d`, `%b %d`) as an app date pattern.
fn pattern_of(strftime: &str) -> String {
    let mut out = String::new();
    let mut chars = strftime.chars();
    let mut literal = String::new();
    let flush = |literal: &mut String, out: &mut String| {
        if !literal.is_empty() {
            out.push('[');
            out.push_str(&literal.replace(']', ""));
            out.push(']');
            literal.clear();
        }
    };
    while let Some(c) = chars.next() {
        if c != '%' {
            literal.push(c);
            continue;
        }
        let token = match chars.next() {
            Some('Y') => "YYYY",
            Some('y') => "YY",
            Some('m') => "MM",
            Some('d') => "DD",
            Some('e') => "D",
            Some('b') => "MMM",
            Some('B') => "MMMM",
            Some('a') => "ddd",
            Some('A') => "dddd",
            Some('H') => "HH",
            Some('I') => "hh",
            Some('M') => "mm",
            Some('p') => "A",
            Some('%') => {
                literal.push('%');
                continue;
            }
            _ => continue,
        };
        flush(&mut literal, &mut out);
        out.push_str(token);
    }
    flush(&mut literal, &mut out);
    out
}

fn write_time(t: i64, pattern: &str) -> String {
    let date = Date::from_days(t.div_euclid(DAY));
    let m = t.rem_euclid(DAY);
    date_format::format(pattern, date, ((m / 60) as u32, (m % 60) as u32))
}

/// Tick times from `t0` to `t1` every `step` minutes, on calendar
/// boundaries (midnights, Mondays, months, years).
/// Weeks start on `week_start` (0 is Monday).
fn ticks_from(t0: i64, t1: i64, step: i64, week_start: i64) -> Vec<i64> {
    let mut out = Vec::new();
    if step >= 28 * DAY {
        let months = if step >= 360 * DAY {
            12
        } else if step >= 90 * DAY {
            3
        } else {
            1
        };
        let d0 = Date::from_days(t0.div_euclid(DAY));
        let (mut y, mut m) = (d0.year, d0.month);
        for _ in 0..400 {
            let t = date_format::days(Date {
                year: y,
                month: m,
                day: 1,
            }) * DAY;
            if t > t1 {
                break;
            }
            if t >= t0 {
                out.push(t);
            }
            m += months;
            while m > 12 {
                m -= 12;
                // No ticks past the last year a date can hold.
                let Some(next) = y.checked_add(1) else {
                    return out;
                };
                y = next;
            }
        }
        return out;
    }
    let mut t = if step >= 7 * DAY {
        // The first day of each week (Mondays unless `weekday` says).
        let d = t0.div_euclid(DAY);
        let monday = d - (d + 3 - week_start).rem_euclid(7);
        let mut t = monday * DAY;
        while t < t0 {
            t += step;
        }
        t
    } else {
        (t0 + step - 1).div_euclid(step) * step
    };
    while t <= t1 && out.len() < 400 {
        out.push(t);
        t += step;
    }
    out
}

pub(crate) fn layout(g: &Gantt, measure: &dyn Fn(&str) -> Vec2) -> Placed {
    const MARGIN: f32 = 16.0;
    let mut placed = Placed::default();
    if g.tasks.is_empty() {
        placed.size = Vec2::new(100.0, 40.0);
        return placed;
    }
    let t0 = g.tasks.iter().map(|t| t.start).min().unwrap_or(0);
    let mut t1 = g.tasks.iter().map(|t| t.end).max().unwrap_or(t0);
    if t1 <= t0 {
        t1 = t0 + DAY;
    }
    let span = (t1 - t0) as f32;
    let days = span / DAY as f32;
    // fin-polish: the chart's settings (Mermaid's defaults keep Note
    // Lab's look): bar height and gap, paddings, font sizes, section colours.
    use super::{setting, var_tone};
    let k_font = setting(&["gantt.fontSize"], 6.0, 40.0).map_or(1.0, |v| v / 11.0);
    let k_section = setting(&["gantt.sectionFontSize"], 6.0, 48.0).map_or(1.0, |v| v / 11.0);
    let styles = setting(&["gantt.numberSectionStyles"], 1.0, 8.0).map_or(8, |v| v as usize);
    let plot_w = match setting(&["gantt.useWidth"], 200.0, 4000.0) {
        Some(w) => w * 0.7,
        None => (days * 16.0).clamp(380.0, 560.0),
    };
    let bar_set = setting(&["gantt.barHeight"], 6.0, 80.0);
    let gap_set = setting(&["gantt.barGap"], 0.0, 60.0);
    let row_h = match (bar_set, gap_set) {
        (None, None) => (measure("Ag").y * k_font + 13.0).max(26.0),
        (b, g2) => b.unwrap_or(20.0) * 0.9 + g2.unwrap_or(4.0) * 2.0,
    };
    let bar_h = match bar_set {
        Some(b) => (b * 0.9).min(row_h - 2.0),
        None => row_h - 8.0,
    };
    let label_w = g
        .sections
        .iter()
        .map(|s| measure(&super::label::bold(s)).x * k_section)
        .fold(0.0, f32::max)
        .max(40.0)
        + 28.0;
    let label_w =
        setting(&["gantt.leftPadding"], 0.0, 600.0).map_or(label_w, |v| label_w.max(v * 0.7));
    let left = MARGIN + label_w;
    let x_of = |t: i64| left + (t - t0) as f32 / span * plot_w;
    let mut y = MARGIN
        + setting(&["gantt.topPadding"], 0.0, 400.0).map_or(0.0, |v| (v - 50.0).max(0.0) * 0.5);
    if let Some(title) = g.title.as_deref().filter(|t| !t.trim().is_empty()) {
        let s = measure(&super::label::bold(title)) * 1.25;
        placed.texts.push(
            PlacedText::new(title, pos2(left + plot_w / 2.0, y + s.y / 2.0))
                .size(1.25)
                .strong()
                .color(Tone::Ink),
        );
        y += s.y + 14.0;
    }
    let top = y;
    // mm-polish: dates above the rows too (`topAxis`).
    let top_axis_h = if g.top_axis {
        measure("Ag").y * 0.85 + 12.0
    } else {
        0.0
    };
    y += top_axis_h;
    // Rows, grouped by section in the order written (vertical markers take
    // none).
    let mut order: Vec<usize> = (0..g.tasks.len()).filter(|&i| !g.tasks[i].vert).collect();
    order.sort_by_key(|&i| (g.tasks[i].section, i));
    let mut rows: Vec<(usize, f32)> = Vec::with_capacity(order.len());
    let mut bands: Vec<(usize, f32, f32)> = Vec::new();
    // mm-polish: compact mode: a task takes the first row of its section
    // free at its start.
    let mut lanes: Vec<i64> = Vec::new();
    let mut band_top = y;
    for &i in &order {
        let task = &g.tasks[i];
        let s = task.section;
        let new_band = bands.last().is_none_or(|b| b.0 != s);
        if new_band {
            if !bands.is_empty() {
                band_top = bands.last().map_or(y, |b| b.2);
            }
            lanes.clear();
            bands.push((s, band_top, band_top));
        }
        let lane = if g.compact {
            let end = task.end.max(task.start + 1);
            match lanes.iter().position(|&e| e <= task.start) {
                Some(k) => {
                    lanes[k] = end;
                    k
                }
                None => {
                    lanes.push(end);
                    lanes.len() - 1
                }
            }
        } else {
            lanes.push(task.end);
            lanes.len() - 1
        };
        let cy = band_top + row_h * lane as f32 + row_h / 2.0;
        if let Some(b) = bands.last_mut() {
            b.2 = b.2.max(cy + row_h / 2.0);
        }
        rows.push((i, cy));
    }
    y = bands.last().map_or(y, |b| b.2);
    let bottom = y;
    let right = left + plot_w;
    // Ticks under the rows.
    let auto = |step: i64| {
        if step < DAY {
            "HH:mm"
        } else if step < 28 * DAY {
            "MMM D"
        } else {
            "MMM YYYY"
        }
    };
    const STEPS: [i64; 13] = [
        15,
        30,
        60,
        120,
        360,
        720,
        DAY,
        2 * DAY,
        7 * DAY,
        14 * DAY,
        30 * DAY,
        91 * DAY,
        365 * DAY,
    ];
    let pattern_for = |step: i64| match &g.axis_format {
        Some(f) => pattern_of(f),
        None => auto(step).to_owned(),
    };
    let step = g.tick.unwrap_or_else(|| {
        STEPS
            .iter()
            .copied()
            .find(|&s| {
                let sample = write_time(t0, &pattern_for(s));
                let room = measure(&sample).x * 0.85 + 18.0;
                plot_w * s as f32 / span >= room
            })
            .unwrap_or(365 * DAY)
    });
    let pattern = pattern_for(step);
    // fin-polish: section grounds (`sectionBkgColor`, `altSectionBkgColor`,
    // `sectionBkgColor2`) and excluded days (`excludeBkgColor`).
    let sec1 = var_tone("sectionBkgColor");
    let sec2 = var_tone("sectionBkgColor2");
    let alt = var_tone("altSectionBkgColor");
    for (k, (_, a, b)) in bands.iter().enumerate() {
        let fill = match (k % 2, sec1, sec2, alt) {
            (0, Some(c), _, _) => Some(c),
            (1, _, Some(c), _) | (1, _, None, Some(c)) => Some(c),
            (1, _, None, None) => Some(Tone::Group),
            _ => None,
        };
        if let Some(fill) = fill {
            placed.shapes.push(
                PlacedShape::new(ShapeKind::Rect {
                    rect: Rect::from_min_max(pos2(MARGIN, *a), pos2(right + 6.0, *b)),
                    radius: 0.0,
                })
                .fill(fill)
                .back(),
            );
        }
    }
    if g.excluded_weekdays.iter().any(|w| *w) || !g.excluded_dates.is_empty() {
        let shade = var_tone("excludeBkgColor").unwrap_or(Tone::Rgb(140, 150, 165, 40));
        let (d0, d1) = (t0.div_euclid(DAY), t1.div_euclid(DAY));
        for d in d0..=d1.min(d0 + 1000) {
            let weekday = (d + 3).rem_euclid(7) as usize;
            if g.excluded_weekdays[weekday] || g.excluded_dates.contains(&d) {
                let (xa, xb) = (x_of((d * DAY).max(t0)), x_of(((d + 1) * DAY).min(t1)));
                if xb > xa {
                    placed.shapes.push(
                        PlacedShape::new(ShapeKind::Rect {
                            rect: Rect::from_min_max(pos2(xa, top), pos2(xb, bottom)),
                            radius: 0.0,
                        })
                        .fill(shade)
                        .back(),
                    );
                }
            }
        }
    }
    for (s, a, b) in bands.iter() {
        let name = &g.sections[*s];
        if !name.is_empty() {
            let sz = measure(&super::label::bold(name)) * k_section;
            placed.texts.push(
                PlacedText::new(name.clone(), pos2(MARGIN + 8.0 + sz.x / 2.0, (a + b) / 2.0))
                    .strong()
                    .size(k_section)
                    .color(Tone::Series((*s % styles) as u8))
                    .align(Align::Left),
            );
        }
    }
    let rows_top = top + top_axis_h;
    for t in ticks_from(t0, t1, step, g.week_start) {
        let x = x_of(t);
        let mut grid =
            PlacedLine::new(vec![pos2(x, rows_top - 4.0), pos2(x, bottom + 4.0)]).quiet();
        grid.color = var_tone("gridColor");
        placed.lines.push(grid);
        let text = write_time(t, &pattern);
        let s = measure(&text) * 0.85;
        if g.top_axis {
            placed.texts.push(
                PlacedText::new(text.clone(), pos2(x, top + s.y / 2.0))
                    .size(0.85)
                    .color(Tone::Muted),
            );
        }
        placed.texts.push(
            PlacedText::new(text, pos2(x, bottom + 10.0 + s.y / 2.0))
                .size(0.85)
                .color(Tone::Muted),
        );
    }
    if g.top_axis {
        placed.lines.push(
            PlacedLine::new(vec![
                pos2(left, rows_top - 4.0),
                pos2(right, rows_top - 4.0),
            ])
            .quiet(),
        );
    }
    // mm-polish: vertical markers (`vert`) across every row, named above.
    for task in g.tasks.iter().filter(|t| t.vert) {
        let x = x_of(task.start);
        let tone = if task.crit {
            Tone::Crit
        } else {
            Tone::Series((task.section % 8) as u8)
        };
        let i = placed.lines.len();
        placed.lines.push(
            PlacedLine::new(vec![pos2(x, rows_top - 6.0), pos2(x, bottom + 4.0)])
                .color(tone)
                .dashed(),
        );
        placed.style_line(
            i,
            super::LineStyle {
                width: Some(1.8),
                dash: Some((6.0, 4.0)),
                ..Default::default()
            },
        );
        let s = measure(&task.label) * 0.85;
        placed.texts.push(
            PlacedText::new(task.label.clone(), pos2(x, bottom + 14.0 + s.y * 1.5))
                .size(0.85)
                .color(tone)
                .ground(),
        );
    }
    placed
        .lines
        .push(PlacedLine::new(vec![pos2(left, bottom + 4.0), pos2(right, bottom + 4.0)]).quiet());
    for (i, cy) in rows {
        let task = &g.tasks[i];
        let series = (task.section % styles) as u8;
        let (fill, stroke) = if task.crit && task.done {
            (Tone::Done, Tone::Crit)
        } else if task.crit {
            (Tone::CritSoft, Tone::Crit)
        } else if task.done {
            (Tone::Done, Tone::Muted)
        } else if task.active {
            (Tone::Active, Tone::Accent)
        } else {
            (Tone::Soft(series), Tone::Series(series))
        };
        // fin-polish: the task theme variables.
        let pick = |k1: &str, k2: &str| (var_tone(k1), var_tone(k2));
        let (f2, s2) = if task.crit {
            pick("critBkgColor", "critBorderColor")
        } else if task.done {
            pick("doneTaskBkgColor", "doneTaskBorderColor")
        } else if task.active {
            pick("activeTaskBkgColor", "activeTaskBorderColor")
        } else {
            pick("taskBkgColor", "taskBorderColor")
        };
        let (fill, stroke) = (f2.unwrap_or(fill), s2.unwrap_or(stroke));
        let inside_ink = if task.done || task.active {
            var_tone("taskTextDarkColor").or(var_tone("taskTextColor"))
        } else {
            var_tone("taskTextColor").or(var_tone("taskTextLightColor"))
        }
        .unwrap_or(Tone::Ink);
        let outside_ink = var_tone("taskTextOutsideColor").unwrap_or(Tone::Ink);
        let s = measure(&task.label) * k_font;
        if task.milestone {
            let c = pos2(x_of(task.start), cy);
            let r = bar_h / 2.0 + 1.0;
            placed.shapes.push(
                PlacedShape::new(ShapeKind::Polygon(vec![
                    pos2(c.x, c.y - r),
                    pos2(c.x + r, c.y),
                    pos2(c.x, c.y + r),
                    pos2(c.x - r, c.y),
                ]))
                .fill(if task.crit {
                    Tone::Crit
                } else {
                    Tone::Series(series)
                })
                .stroke(
                    if task.crit {
                        Tone::Crit
                    } else {
                        Tone::Series(series)
                    },
                    1.2,
                ),
            );
            let at = if c.x + r + 8.0 + s.x <= right + 160.0 {
                pos2(c.x + r + 8.0 + s.x / 2.0, cy)
            } else {
                pos2(c.x - r - 8.0 - s.x / 2.0, cy)
            };
            placed.texts.push(
                PlacedText::new(task.label.clone(), at)
                    .color(outside_ink)
                    .size(k_font),
            );
            continue;
        }
        let (x0, x1) = (x_of(task.start), x_of(task.end).max(x_of(task.start) + 3.0));
        let rect = Rect::from_min_max(pos2(x0, cy - bar_h / 2.0), pos2(x1, cy + bar_h / 2.0));
        placed.shapes.push(
            PlacedShape::new(ShapeKind::Rect { rect, radius: 4.0 })
                .fill(fill)
                .stroke(stroke, 1.2),
        );
        let inside = s.x + 14.0 <= rect.width();
        let at = if inside {
            rect.center()
        } else if x1 + 8.0 + s.x <= right + 160.0 {
            pos2(x1 + 8.0 + s.x / 2.0, cy)
        } else {
            pos2(x0 - 8.0 - s.x / 2.0, cy)
        };
        placed.texts.push(
            PlacedText::new(task.label.clone(), at)
                .color(if inside { inside_ink } else { outside_ink })
                .size(k_font),
        );
    }
    if let Some(today) = g.today.filter(|t| (t0..=t1).contains(t)) {
        let x = x_of(today);
        // mm-polish: the marker's own colour, width and opacity.
        let m = g.marker;
        let alpha = (m.opacity.unwrap_or(1.0) * 255.0).round() as u8;
        let tone = match m.color.or(super::var_color("todayLineColor")) {
            Some([r, gg, b]) => Tone::Rgb(r, gg, b, alpha),
            None if alpha < 255 => Tone::Rgb(200, 60, 70, alpha),
            None => Tone::Crit,
        };
        let i = placed.lines.len();
        placed.lines.push(
            PlacedLine::new(vec![pos2(x, rows_top - 6.0), pos2(x, bottom + 4.0)])
                .thick()
                .color(tone),
        );
        if m.width.is_some() {
            placed.style_line(
                i,
                super::LineStyle {
                    width: m.width,
                    ..Default::default()
                },
            );
        }
    }
    let right_pad = setting(&["gantt.rightPadding"], 0.0, 600.0).map_or(20.0, |v| v * 0.27);
    let mut size = Vec2::new(right + right_pad, bottom + 34.0);
    for t in &placed.texts {
        let s = measure(&t.text) * t.size;
        size = size.max(t.center.to_vec2() + s / 2.0 + Vec2::splat(MARGIN));
    }
    placed.size = size;
    placed
}

/// mm-polish: Gantt settings from the front matter and directives:
/// `displayMode: compact`, `gantt.topAxis`, `gantt.weekday`,
/// `gantt.todayMarker` (`off` or a style).
pub(crate) fn configure(g: &mut Gantt, cfg: &super::config::Config) {
    if cfg.any(&["gantt.displayMode", "displayMode"]) == Some("compact") {
        g.compact = true;
    }
    if let Some(t) = cfg.flag(&["gantt.topAxis", "topAxis"]) {
        g.top_axis = t;
    }
    if let Some(w) = cfg.get("gantt.weekday").and_then(weekday_index) {
        g.week_start = w as i64;
    }
    if cfg.get("gantt.todayMarker").map(str::trim) == Some("off") {
        g.today = None;
    }
}
