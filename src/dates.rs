//! Local calendar dates for daily notes and templates, without a date crate:
//! the C library's `localtime_r` gives the local date and time on Unix;
//! elsewhere UTC is used.
use std::fmt;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Date {
    pub year: i32,
    pub month: u32,
    pub day: u32,
}

impl fmt::Display for Date {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:04}-{:02}-{:02}", self.year, self.month, self.day)
    }
}

fn leap(year: i32) -> bool {
    (year % 4 == 0 && year % 100 != 0) || year % 400 == 0
}
fn days_in(year: i32, month: u32) -> u32 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if leap(year) => 29,
        2 => 28,
        _ => 0,
    }
}

impl Date {
    /// `YYYY-MM-DD`, exactly, for a real calendar date.
    pub fn parse(text: &str) -> Option<Self> {
        let b = text.as_bytes();
        if b.len() != 10 || b[4] != b'-' || b[7] != b'-' {
            return None;
        }
        let num = |s: &str| {
            s.bytes()
                .all(|c| c.is_ascii_digit())
                .then(|| s.parse().ok())
                .flatten()
        };
        let date = Date {
            year: num(&text[..4])? as i32,
            month: num(&text[5..7])?,
            day: num(&text[8..])?,
        };
        (date.month >= 1 && date.day >= 1 && date.day <= days_in(date.year, date.month))
            .then_some(date)
    }
    /// Civil date from days since 1970-01-01 (proleptic Gregorian). Public
    /// for Gantt charts (mermaid slice).
    pub fn from_days(days: i64) -> Self {
        let z = days + 719_468;
        let era = z.div_euclid(146_097);
        let doe = z.rem_euclid(146_097);
        let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153;
        let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
        let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
        let year = (yoe + era * 400 + i64::from(month <= 2)) as i32;
        Date { year, month, day }
    }
}

/// The local date and time (hours, minutes) now.
pub fn now() -> (Date, (u32, u32)) {
    let seconds = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64);
    local(seconds)
}

/// The local date and time (hours, minutes) at `seconds` since 1970
/// (files slice: created and modified times in the file tree).
pub fn at(seconds: i64) -> (Date, (u32, u32)) {
    local(seconds)
}

/// The local date and time (hours, minutes) at `seconds` since 1970
/// (workflow slice: file times in Bases).
pub fn local_at(seconds: i64) -> (Date, (u32, u32)) {
    local(seconds)
}

#[cfg(unix)]
fn local(seconds: i64) -> (Date, (u32, u32)) {
    use std::os::raw::{c_char, c_int, c_long};
    #[repr(C)]
    struct Tm {
        sec: c_int,
        min: c_int,
        hour: c_int,
        mday: c_int,
        mon: c_int,
        year: c_int,
        wday: c_int,
        yday: c_int,
        isdst: c_int,
        gmtoff: c_long,
        zone: *const c_char,
    }
    extern "C" {
        fn localtime_r(time: *const i64, out: *mut Tm) -> *mut Tm;
    }
    let mut tm = Tm {
        sec: 0,
        min: 0,
        hour: 0,
        mday: 0,
        mon: 0,
        year: 0,
        wday: 0,
        yday: 0,
        isdst: 0,
        gmtoff: 0,
        zone: std::ptr::null(),
    };
    // SAFETY: `localtime_r` is the reentrant C library call; both pointers
    // are valid for the call, and `Tm` matches `struct tm` on macOS and glibc.
    let ok = unsafe { !localtime_r(&seconds, &mut tm).is_null() };
    if !ok {
        return utc(seconds);
    }
    let date = Date {
        year: tm.year + 1900,
        month: (tm.mon + 1) as u32,
        day: tm.mday as u32,
    };
    if Date::parse(&date.to_string()) != Some(date) {
        return utc(seconds);
    }
    (date, (tm.hour as u32, tm.min as u32))
}

#[cfg(not(unix))]
fn local(seconds: i64) -> (Date, (u32, u32)) {
    utc(seconds)
}

fn utc(seconds: i64) -> (Date, (u32, u32)) {
    let day = seconds.div_euclid(86_400);
    let rest = seconds.rem_euclid(86_400);
    (
        Date::from_days(day),
        ((rest / 3600) as u32, ((rest % 3600) / 60) as u32),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_parse_and_print_exactly() {
        let d = Date::parse("2027-02-28").unwrap();
        assert_eq!(d.to_string(), "2027-02-28");
        assert!(Date::parse("2027-02-29").is_none());
        assert!(Date::parse("2028-02-29").is_some());
        for bad in [
            "2027-2-28",
            "2027-13-01",
            "2027-00-10",
            "2027-01-32",
            "２０２７-01-01",
            "abcd-01-01",
        ] {
            assert!(Date::parse(bad).is_none(), "{bad}");
        }
        assert!(Date::parse("2027-01-02") > Date::parse("2027-01-01"));
    }

    #[test]
    fn the_civil_calendar_matches_known_days() {
        assert_eq!(utc(0).0.to_string(), "1970-01-01");
        assert_eq!(utc(951_782_400).0.to_string(), "2000-02-29");
        assert_eq!(
            utc(1_795_000_000),
            (Date::parse("2026-11-18").unwrap(), (11, 6))
        );
        assert_eq!(utc(-86_400).0.to_string(), "1969-12-31");
        // The local date is within a day of UTC.
        let (local, _) = now();
        let seconds = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs() as i64;
        let around = [
            utc(seconds - 86_400).0,
            utc(seconds).0,
            utc(seconds + 86_400).0,
        ];
        assert!(around.contains(&local), "{local}");
    }
}
