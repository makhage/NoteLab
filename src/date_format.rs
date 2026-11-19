//! Date and time patterns for daily-note names and template placeholders.
//!
//! Tokens: `YYYY` year, `YY` two-digit year, `MMMM` month name, `MMM` short
//! month name, `MM` two-digit month, `M` month, `DD` two-digit day, `D` day,
//! `dddd` weekday name, `ddd` short weekday name, `HH`/`H` hours (24-hour),
//! `hh`/`h` hours (12-hour), `mm` minutes, `A`/`a` AM/PM. Text in square
//! brackets is kept as written (`[Week of] YYYY-MM-DD`); any other
//! character is kept too. Names are English.
use crate::dates::Date;

const MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];
const WEEKDAYS: [&str; 7] = [
    "Monday",
    "Tuesday",
    "Wednesday",
    "Thursday",
    "Friday",
    "Saturday",
    "Sunday",
];
/// Longest accepted pattern, in characters.
pub const MAX_PATTERN: usize = 64;

#[derive(Clone, Debug, PartialEq, Eq)]
enum Token {
    Year4,
    Year2,
    MonthName,
    MonthShort,
    Month2,
    Month,
    Day2,
    Day,
    WeekdayName,
    WeekdayShort,
    Hour24x2,
    Hour24,
    Hour12x2,
    Hour12,
    Minute2,
    MeridiemUpper,
    MeridiemLower,
    Text(String),
}

/// The pattern as tokens, longest match first; unclosed `[` keeps the rest.
fn tokens(pattern: &str) -> Vec<Token> {
    const TABLE: [(&str, Token); 17] = [
        ("YYYY", Token::Year4),
        ("YY", Token::Year2),
        ("MMMM", Token::MonthName),
        ("MMM", Token::MonthShort),
        ("MM", Token::Month2),
        ("M", Token::Month),
        ("DD", Token::Day2),
        ("D", Token::Day),
        ("dddd", Token::WeekdayName),
        ("ddd", Token::WeekdayShort),
        ("HH", Token::Hour24x2),
        ("H", Token::Hour24),
        ("hh", Token::Hour12x2),
        ("h", Token::Hour12),
        ("mm", Token::Minute2),
        ("A", Token::MeridiemUpper),
        ("a", Token::MeridiemLower),
    ];
    let mut out: Vec<Token> = Vec::new();
    let mut rest = pattern;
    let text = |out: &mut Vec<Token>, s: &str| match out.last_mut() {
        Some(Token::Text(t)) => t.push_str(s),
        _ => out.push(Token::Text(s.to_owned())),
    };
    while !rest.is_empty() {
        if let Some(inner) = rest.strip_prefix('[') {
            let (literal, after) = inner.split_once(']').unwrap_or((inner, ""));
            text(&mut out, literal);
            rest = after;
            continue;
        }
        if let Some((name, token)) = TABLE.iter().find(|(name, _)| rest.starts_with(name)) {
            out.push(token.clone());
            rest = &rest[name.len()..];
            continue;
        }
        let c = rest.chars().next().unwrap();
        text(&mut out, &rest[..c.len_utf8()]);
        rest = &rest[c.len_utf8()..];
    }
    out
}

/// Days since 1970-01-01 (proleptic Gregorian). Public for Gantt charts
/// (mermaid slice).
pub fn days(date: Date) -> i64 {
    let y = i64::from(date.year) - i64::from(date.month <= 2);
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400);
    let m = i64::from(date.month);
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + i64::from(date.day) - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// 0 = Monday … 6 = Sunday.
pub fn weekday(date: Date) -> usize {
    // 1970-01-01 was a Thursday.
    (days(date) + 3).rem_euclid(7) as usize
}

/// `date` and `time` (hours, minutes) written with `pattern`.
pub fn format(pattern: &str, date: Date, time: (u32, u32)) -> String {
    let (h, m) = time;
    let h12 = match h % 12 {
        0 => 12,
        n => n,
    };
    let mut out = String::new();
    for token in tokens(pattern) {
        match token {
            Token::Year4 => out.push_str(&format!("{:04}", date.year)),
            Token::Year2 => out.push_str(&format!("{:02}", date.year.rem_euclid(100))),
            Token::MonthName => out.push_str(MONTHS[(date.month as usize - 1) % 12]),
            Token::MonthShort => out.push_str(&MONTHS[(date.month as usize - 1) % 12][..3]),
            Token::Month2 => out.push_str(&format!("{:02}", date.month)),
            Token::Month => out.push_str(&date.month.to_string()),
            Token::Day2 => out.push_str(&format!("{:02}", date.day)),
            Token::Day => out.push_str(&date.day.to_string()),
            Token::WeekdayName => out.push_str(WEEKDAYS[weekday(date)]),
            Token::WeekdayShort => out.push_str(&WEEKDAYS[weekday(date)][..3]),
            Token::Hour24x2 => out.push_str(&format!("{h:02}")),
            Token::Hour24 => out.push_str(&h.to_string()),
            Token::Hour12x2 => out.push_str(&format!("{h12:02}")),
            Token::Hour12 => out.push_str(&h12.to_string()),
            Token::Minute2 => out.push_str(&format!("{m:02}")),
            Token::MeridiemUpper => out.push_str(if h < 12 { "AM" } else { "PM" }),
            Token::MeridiemLower => out.push_str(if h < 12 { "am" } else { "pm" }),
            Token::Text(t) => out.push_str(&t),
        }
    }
    out
}

/// Whether a pattern can name daily notes: it gives year, month and day,
/// no time, and only characters a file name may hold.
pub fn check_daily(pattern: &str) -> Result<(), String> {
    check_length(pattern)?;
    let tokens = tokens(pattern);
    let has = |f: &dyn Fn(&Token) -> bool| tokens.iter().any(f);
    let year = has(&|t| matches!(t, Token::Year4 | Token::Year2));
    let month = has(&|t| {
        matches!(
            t,
            Token::MonthName | Token::MonthShort | Token::Month2 | Token::Month
        )
    });
    let day = has(&|t| matches!(t, Token::Day2 | Token::Day));
    if !(year && month && day) {
        return Err("A daily note name needs the year, month and day (like YYYY-MM-DD).".into());
    }
    if has(&|t| {
        matches!(
            t,
            Token::Hour24x2
                | Token::Hour24
                | Token::Hour12x2
                | Token::Hour12
                | Token::Minute2
                | Token::MeridiemUpper
                | Token::MeridiemLower
        )
    }) {
        return Err("A daily note name cannot hold the time; there is one note per day.".into());
    }
    let sample = format(
        pattern,
        Date {
            year: 2027,
            month: 9,
            day: 29,
        },
        (0, 0),
    );
    if sample.trim().is_empty()
        || sample.starts_with('.')
        || sample.contains([
            '/', '\\', ':', '[', ']', '|', '#', '^', '*', '?', '"', '<', '>',
        ])
        || sample.chars().any(char::is_control)
    {
        return Err("Use only characters a file name may hold (no / : [ ] | # ^).".into());
    }
    Ok(())
}

/// Whether a pattern is usable for a template placeholder.
pub fn check_length(pattern: &str) -> Result<(), String> {
    if pattern.trim().is_empty() {
        return Err("Enter a pattern, like YYYY-MM-DD.".into());
    }
    if pattern.chars().count() > MAX_PATTERN || pattern.chars().any(char::is_control) {
        return Err(format!("Use at most {MAX_PATTERN} characters on one line."));
    }
    Ok(())
}

/// The date `text` names under `pattern`, if it is exactly such a name.
pub fn parse(text: &str, pattern: &str) -> Option<Date> {
    let mut rest = text;
    let (mut year, mut month, mut day, mut weekday_seen) = (None, None, None, None);
    let digits = |rest: &mut &str, min: usize, max: usize| -> Option<u32> {
        let n = rest
            .bytes()
            .take(max)
            .take_while(u8::is_ascii_digit)
            .count();
        if n < min {
            return None;
        }
        let value = rest[..n].parse().ok()?;
        *rest = &rest[n..];
        Some(value)
    };
    let name = |rest: &mut &str, names: &[&str], short: bool| -> Option<usize> {
        let found = names.iter().position(|n| {
            let n = if short { &n[..3] } else { n };
            rest.len() >= n.len()
                && rest.is_char_boundary(n.len())
                && rest[..n.len()].eq_ignore_ascii_case(n)
        })?;
        let len = if short { 3 } else { names[found].len() };
        *rest = &rest[len..];
        Some(found)
    };
    for token in tokens(pattern) {
        match token {
            Token::Year4 => year = Some(digits(&mut rest, 4, 4)? as i32),
            // Two-digit years: 69–99 are 1969–1999, 00–68 are 2000–2068.
            Token::Year2 => {
                let yy = digits(&mut rest, 2, 2)? as i32;
                year = Some(if yy >= 69 { 1900 + yy } else { 2000 + yy });
            }
            Token::MonthName => month = Some(name(&mut rest, &MONTHS, false)? as u32 + 1),
            Token::MonthShort => month = Some(name(&mut rest, &MONTHS, true)? as u32 + 1),
            Token::Month2 => month = Some(digits(&mut rest, 2, 2)?),
            Token::Month => month = Some(digits(&mut rest, 1, 2)?),
            Token::Day2 => day = Some(digits(&mut rest, 2, 2)?),
            Token::Day => day = Some(digits(&mut rest, 1, 2)?),
            Token::WeekdayName => weekday_seen = Some(name(&mut rest, &WEEKDAYS, false)?),
            Token::WeekdayShort => weekday_seen = Some(name(&mut rest, &WEEKDAYS, true)?),
            Token::Text(t) => rest = rest.strip_prefix(t.as_str())?,
            // Times never name a day.
            _ => return None,
        }
    }
    if !rest.is_empty() {
        return None;
    }
    let date = Date::parse(&format!("{:04}-{:02}-{:02}", year?, month?, day?))?;
    if weekday_seen.is_some_and(|w| w != weekday(date)) {
        return None;
    }
    Some(date)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(text: &str) -> Date {
        Date::parse(text).unwrap()
    }

    #[test]
    fn tokens_write_dates_and_times() {
        let date = d("2027-03-01");
        assert_eq!(format("YYYY-MM-DD", date, (9, 5)), "2027-03-01");
        assert_eq!(format("D MMM YY", date, (9, 5)), "1 Mar 27");
        assert_eq!(format("dddd, MMMM D", date, (9, 5)), "Monday, March 1");
        assert_eq!(format("ddd DD.MM.YYYY", date, (9, 5)), "Mon 01.03.2027");
        assert_eq!(format("HH:mm", date, (9, 5)), "09:05");
        assert_eq!(format("h:mm a", date, (0, 7)), "12:07 am");
        assert_eq!(format("hh:mm A", date, (13, 30)), "01:30 PM");
        assert_eq!(format("H[h]mm", date, (7, 0)), "7h00");
        assert_eq!(
            format("[Week of] YYYY-MM-DD", date, (0, 0)),
            "Week of 2027-03-01"
        );
        // An unclosed bracket keeps the rest as written.
        assert_eq!(format("YYYY [MM", date, (0, 0)), "2027 MM");
    }

    #[test]
    fn weekdays_follow_the_calendar() {
        assert_eq!(weekday(d("1970-01-01")), 3);
        assert_eq!(weekday(d("2000-02-29")), 1);
        assert_eq!(weekday(d("2026-11-17")), 1);
        assert_eq!(weekday(d("2027-01-03")), 6);
        assert_eq!(weekday(d("1969-12-31")), 2);
    }

    #[test]
    fn names_parse_back_to_their_dates_and_nothing_else() {
        for pattern in [
            "YYYY-MM-DD",
            "DD.MM.YYYY",
            "YYYY-MM-DD ddd",
            "dddd, MMMM D, YYYY",
            "D MMM YY",
            "[Day] YYYYMMDD",
            "M-D-YYYY",
        ] {
            for text in ["2027-01-09", "2028-02-29", "1999-12-31", "2026-11-17"] {
                let date = d(text);
                let name = format(pattern, date, (0, 0));
                assert_eq!(parse(&name, pattern), Some(date), "{pattern} {name}");
            }
        }
        assert_eq!(parse("2027-02-30", "YYYY-MM-DD"), None);
        assert_eq!(parse("2027-02-03 extra", "YYYY-MM-DD"), None);
        assert_eq!(parse("Ideas", "YYYY-MM-DD"), None);
        // The weekday must agree with the date.
        assert_eq!(parse("2027-03-01 Tue", "YYYY-MM-DD ddd"), None);
        assert_eq!(
            parse("2027-03-01 mon", "YYYY-MM-DD ddd"),
            Some(d("2027-03-01"))
        );
        assert_eq!(parse("09:05", "HH:mm"), None);
    }

    #[test]
    fn daily_patterns_need_a_whole_date_and_a_safe_name() {
        assert!(check_daily("YYYY-MM-DD").is_ok());
        assert!(check_daily("dddd, MMMM D YYYY").is_ok());
        assert!(check_daily("YYYY-MM").is_err());
        assert!(check_daily("YYYY-MM-DD HH:mm").is_err());
        assert!(check_daily("YYYY/MM/DD").is_err());
        assert!(check_daily(".YYYY-MM-DD").is_err());
        assert!(check_daily("").is_err());
        assert!(check_daily(&"Y".repeat(MAX_PATTERN + 1)).is_err());
        assert!(check_length("HH:mm").is_ok());
        assert!(check_length("  ").is_err());
    }
}
