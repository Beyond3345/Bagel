//! Due dates. Typed in any reasonable form (Postel's law, docs/design-principles.md), stored as
//! `YYYY-MM-DDTHH:MM`; a bare date means 23:59.

use chrono::{Datelike as _, NaiveDate, NaiveTime, Weekday};

use crate::{Error, Result};

const FORMAT_HINT: &str =
    "Enter the date like 2026-12-11 or 11 Dec 2026, with a time such as 09:30 if it has one.";

const MONTHS: [&str; 12] = [
    "january",
    "february",
    "march",
    "april",
    "may",
    "june",
    "july",
    "august",
    "september",
    "october",
    "november",
    "december",
];
const WEEKDAYS: [(&str, Weekday); 7] = [
    ("monday", Weekday::Mon),
    ("tuesday", Weekday::Tue),
    ("wednesday", Weekday::Wed),
    ("thursday", Weekday::Thu),
    ("friday", Weekday::Fri),
    ("saturday", Weekday::Sat),
    ("sunday", Weekday::Sun),
];

fn hint() -> Error {
    Error::Rule(FORMAT_HINT.into())
}

/// Parses what a user typed into the stored form. Takes `2026-12-11`, `2026/12/11`, `2026-1-5`,
/// `11 Dec 2026`, `Fri 11 December`, `Dec 11, 2026`, `Dec 11`, `2026年12月11日` and `12月11日`, each
/// with an optional time (`9:30`, `09:30`, `23.59`, `5pm`, `5:30 pm`, or `T09:30` after a numeric
/// date). A date without a year is the next one. Day-first or month-first slashes (`11/12`) are
/// refused: they mean different days in different countries.
pub fn parse_due(input: &str) -> Result<String> {
    parse_due_on(input, today())
}

fn today() -> NaiveDate {
    chrono::Local::now().date_naive()
}

fn parse_due_on(input: &str, today: NaiveDate) -> Result<String> {
    let (date, time) = parts(input, today)?;
    Ok(stored(date, time.unwrap_or(END_OF_DAY)))
}

/// The time of a due date typed without one.
const END_OF_DAY: NaiveTime = match NaiveTime::from_hms_opt(23, 59, 0) {
    Some(t) => t,
    None => NaiveTime::MIN,
};

fn stored(date: NaiveDate, time: NaiveTime) -> String {
    format!("{}T{}", date.format("%Y-%m-%d"), time.format("%H:%M"))
}

/// A form's date and time fields as one due date. A time typed after the date counts too; when
/// both fields name a different one, the user has to say which.
pub fn join(date: &str, time: &str) -> Result<String> {
    join_on(date, time, today())
}

fn join_on(date: &str, time: &str, today: NaiveDate) -> Result<String> {
    let (day, typed) = parts(date, today)?;
    let field = match time.trim() {
        "" => END_OF_DAY,
        t => parse_time(t).ok_or_else(|| {
            Error::Rule("Enter the time like 17:00 or 5pm, or leave it empty for 23:59.".into())
        })?,
    };
    match typed {
        // 23:59 is what the time field says before anyone touches it
        Some(t) if t != field && field != END_OF_DAY => Err(Error::Rule(format!(
            "The date says {} and the time says {}. Keep one of them.",
            t.format("%H:%M"),
            field.format("%H:%M")
        ))),
        t => Ok(stored(day, t.unwrap_or(field))),
    }
}

/// `9:30`, `09:30`, `23.59`, `5pm`, `5:30 pm`.
pub(crate) fn parse_time(s: &str) -> Option<NaiveTime> {
    let s = s.trim().to_lowercase();
    let (digits, afternoon) = if let Some(d) = s.strip_suffix("pm") {
        (d.trim_end(), Some(true))
    } else if let Some(d) = s.strip_suffix("am") {
        (d.trim_end(), Some(false))
    } else {
        (s.as_str(), None)
    };
    let (h, m) = match digits.split_once([':', '.']) {
        Some((h, m)) if m.len() == 2 => (h, m),
        // a bare number is a time only with am or pm
        None if afternoon.is_some() => (digits, "00"),
        _ => return None,
    };
    let num = |v: &str| {
        ((1..=2).contains(&v.len()) && v.bytes().all(|b| b.is_ascii_digit()))
            .then(|| v.parse::<u32>().ok())
            .flatten()
    };
    let (h, m) = (num(h)?, num(m)?);
    let h = match afternoon {
        None => h,
        Some(_) if !(1..=12).contains(&h) => return None,
        Some(pm) => h % 12 + if pm { 12 } else { 0 },
    };
    NaiveTime::from_hms_opt(h, m, 0)
}

/// The day, and the time when one was typed.
fn parts(input: &str, today: NaiveDate) -> Result<(NaiveDate, Option<NaiveTime>)> {
    let s = input
        .trim()
        .replace([',', '\u{ff0c}'], " ")
        .replace('\u{ff1a}', ":");
    // `2026-12-05T09:30`
    let s = match s.split_once('T') {
        Some((d, t)) if d.len() == 10 && d.as_bytes()[4] == b'-' => format!("{d} {t}"),
        _ => chinese(&s).unwrap_or(s),
    };
    let mut words: Vec<&str> = s.split_whitespace().collect();
    // `5:30 pm` is two words, `5:30pm` one
    let count = words.len();
    let half = |w: &str| w.eq_ignore_ascii_case("am") || w.eq_ignore_ascii_case("pm");
    let len = if count > 1 && half(words[count - 1]) {
        2
    } else {
        1
    };
    let time = parse_time(&words[count.saturating_sub(len)..].join(" "));
    if time.is_some() {
        words.truncate(count - len);
    }
    // the weekday is only a check on the date
    let day_name = |w: &str| {
        let w = w.trim_end_matches('.').to_lowercase();
        WEEKDAYS
            .iter()
            .find(|(full, _)| w.len() >= 3 && full.starts_with(&w))
            .map(|(_, d)| *d)
    };
    let weekday = words.iter().copied().find_map(day_name);
    words.retain(|w| day_name(w).is_none());
    let date = match words.as_slice() {
        [one] => numeric(one)?,
        [first, second] => in_words(first, second, None, today)?,
        [first, second, year] => in_words(first, second, Some(year), today)?,
        _ => return Err(hint()),
    };
    if weekday.is_some_and(|w| w != date.weekday()) {
        return Err(Error::Rule(format!(
            "{} is a {}. Check the day and the date, and add the year if it isn't {}.",
            date.format("%-d %b %Y"),
            date.format("%A"),
            date.year()
        )));
    }
    Ok((date, time))
}

/// `2026年12月11日 17:00` as `11 december 2026 17:00`; `12月11日` has no year.
fn chinese(s: &str) -> Option<String> {
    let (head, rest) = s.split_once('月')?;
    let (year, month) = head.split_once('年').unwrap_or(("", head));
    let (day, time) = rest.split_once(['日', '号', '號']).unwrap_or((rest, ""));
    let month = MONTHS.get(month.trim().parse::<usize>().ok()?.checked_sub(1)?)?;
    Some(format!("{} {month} {} {time}", day.trim(), year.trim()))
}

/// `2026-12-11`, `2026/12/11`, `2026-1-5`: the year comes first, so the order is never in doubt.
fn numeric(s: &str) -> Result<NaiveDate> {
    let parts: Vec<&str> = s.split(['-', '/']).collect();
    let [y, m, d] = parts.as_slice() else {
        return Err(hint());
    };
    let num = |v: &str, len: std::ops::RangeInclusive<usize>| {
        (len.contains(&v.len()) && v.bytes().all(|b| b.is_ascii_digit()))
            .then(|| v.parse::<u32>().ok())
            .flatten()
    };
    let (Some(y), Some(m), Some(d)) = (num(y, 4..=4), num(m, 1..=2), num(d, 1..=2)) else {
        return Err(hint());
    };
    ymd(i32::try_from(y).unwrap_or_default(), m, d)
}

/// `11 Dec [2026]` or `Dec 11 [2026]`, any case, short or full month names.
fn in_words(first: &str, second: &str, year: Option<&&str>, today: NaiveDate) -> Result<NaiveDate> {
    // the word must be the start of the month's name: "Marketing 5" is not 5 March
    let month_of = |w: &str| {
        let w = w.trim_end_matches('.').to_lowercase();
        (w.len() >= 3)
            .then(|| MONTHS.iter().position(|m| m.starts_with(&w)))
            .flatten()
            .and_then(|i| u32::try_from(i + 1).ok())
    };
    let day_of = |w: &str| {
        let w = w.to_lowercase();
        let w = ["st", "nd", "rd", "th"]
            .iter()
            .find_map(|end| w.strip_suffix(end))
            .unwrap_or(&w);
        w.parse::<u32>().ok().filter(|_| w.len() <= 2)
    };
    let (Some(month), Some(day)) = (
        month_of(first).or_else(|| month_of(second)),
        day_of(first).or_else(|| day_of(second)),
    ) else {
        return Err(hint());
    };
    if let Some(text) = year {
        let y = text
            .parse::<i32>()
            .ok()
            .filter(|_| text.len() == 4)
            .ok_or_else(hint)?;
        return ymd(y, month, day);
    }
    // the next such day; 29 February can be up to eight years away
    (today.year()..=today.year() + 8)
        .filter_map(|y| NaiveDate::from_ymd_opt(y, month, day))
        .find(|d| *d >= today)
        .ok_or_else(no_such_day)
}

fn no_such_day() -> Error {
    Error::Rule("That date doesn't exist. Check the month and day.".into())
}

fn ymd(y: i32, m: u32, d: u32) -> Result<NaiveDate> {
    NaiveDate::from_ymd_opt(y, m, d).ok_or_else(no_such_day)
}

/// Fixes the Python original's timestamps (`2026_12_05_T22:05`) on import.
pub fn fix_legacy(input: &str) -> Result<String> {
    let s = input.trim();
    if !shape(s, "dddd_dd_dd_Tdd:dd") {
        return Err(Error::Rule(format!("'{s}' is not a uniToolkit timestamp.")));
    }
    parse_due(&format!("{} {}", s[..10].replace('_', "-"), &s[12..]))
}

/// Whether a date string names a real day (`YYYY-MM-DD`).
pub fn is_date(s: &str) -> bool {
    shape(s, "dddd-dd-dd") && NaiveDate::parse_from_str(s, "%Y-%m-%d").is_ok()
}

/// `d` is an ASCII digit, anything else must match exactly. chrono alone accepts `2026-1-5`.
fn shape(s: &str, pattern: &str) -> bool {
    s.len() == pattern.len()
        && s.bytes().zip(pattern.bytes()).all(|(c, p)| {
            if p == b'd' {
                c.is_ascii_digit()
            } else {
                c == p
            }
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_dates_in_any_reasonable_form() {
        let today = NaiveDate::from_ymd_opt(2026, 12, 18).unwrap();
        let p = |s: &str| parse_due_on(s, today).unwrap();
        assert_eq!(p("2026-10-25"), "2026-10-25T23:59");
        assert_eq!(p(" 2026-12-05 09:30 "), "2026-12-05T09:30");
        assert_eq!(p("2026-12-05T09:30"), "2026-12-05T09:30");
        assert_eq!(p("2026/12/05"), "2026-12-05T23:59");
        assert_eq!(p("2026-1-5 9:05"), "2026-01-05T09:05");
        assert_eq!(p("11 Dec 2026"), "2026-12-11T23:59");
        assert_eq!(p("Dec 11, 2026 14:00"), "2026-12-11T14:00");
        assert_eq!(
            p("11 december"),
            "2027-12-11T23:59",
            "past this year: next year"
        );
        assert_eq!(p("20 Dec"), "2026-12-20T23:59");
        assert_eq!(p("Jan 4"), "2027-01-04T23:59");
    }

    #[test]
    fn more_forms_people_type() {
        let today = NaiveDate::from_ymd_opt(2026, 12, 18).unwrap();
        for (typed, want) in [
            ("20 Dec 5pm", "2026-12-20T17:00"),
            ("20 Dec 2026 5:30 pm", "2026-12-20T17:30"),
            ("20 Dec 12am", "2026-12-20T00:00"),
            ("2026-12-20 12:15 PM", "2026-12-20T12:15"),
            ("Fri 11 Dec 2026", "2026-12-11T23:59"),
            ("Friday, 11 December 2026, 23.59", "2026-12-11T23:59"),
            ("5th Oct. 2027 17:00", "2027-10-05T17:00"),
            ("2026年12月11日", "2026-12-11T23:59"),
            ("2026年12月11日17:00", "2026-12-11T17:00"),
            ("12月20日", "2026-12-20T23:59"),
            ("1月4日 9:30", "2027-01-04T09:30"),
            ("29 Feb", "2028-02-29T23:59"),
        ] {
            assert_eq!(parse_due_on(typed, today).unwrap(), want, "{typed}");
        }
        for bad in [
            "Marketing 5",
            "20 Dec 13pm",
            "5pm",
            "13月1日",
            "30 Feb",
            "11.12",
        ] {
            assert!(parse_due_on(bad, today).is_err(), "{bad}");
        }
        let wrong_day = parse_due_on("Mon 11 Dec 2026", today).unwrap_err();
        assert!(wrong_day.to_string().starts_with("11 Dec 2026 is a Friday"));
    }

    #[test]
    fn date_and_time_fields_join() {
        let today = NaiveDate::from_ymd_opt(2026, 12, 1).unwrap();
        let j = |d: &str, t: &str| join_on(d, t, today);
        for date in ["11 Dec", "2026-12-11", "Dec 11, 2026", "12月11日"] {
            assert_eq!(j(date, "17:00").unwrap(), "2026-12-11T17:00", "{date}");
        }
        assert_eq!(j("11 Dec", "").unwrap(), "2026-12-11T23:59");
        assert_eq!(j("11 Dec", "5 pm").unwrap(), "2026-12-11T17:00");
        assert_eq!(j("11 Dec 17:00", "23:59").unwrap(), "2026-12-11T17:00");
        assert!(j("11 Dec 17:00", "18:00").is_err(), "which one?");
        assert!(j("11 Dec", "late").is_err());
        assert!(j("", "17:00").is_err());
    }

    #[test]
    fn refuses_impossible_and_ambiguous_dates() {
        let today = NaiveDate::from_ymd_opt(2026, 12, 18).unwrap();
        let err = |s: &str| parse_due_on(s, today).unwrap_err().to_string();
        assert!(err("2026-99-99").starts_with("That date doesn't exist"));
        assert!(err("30 Feb 2027").starts_with("That date doesn't exist"));
        assert!(parse_due_on("2028-02-29", today).is_ok());
        for bad in [
            "11/12/2026",
            "11/12",
            "2026-12-05 24:00",
            "2026-12-05 9:5",
            "abcdefghij",
            "",
            "2026-12-05X09:30",
            "11 Dec 26",
        ] {
            assert!(err(bad).starts_with("Enter the date"), "{bad}");
        }
    }

    #[test]
    fn fixes_legacy_timestamps() {
        assert_eq!(fix_legacy("2026_12_05_T22:05").unwrap(), "2026-12-05T22:05");
        assert!(fix_legacy("2026-12-05").is_err());
    }
}
