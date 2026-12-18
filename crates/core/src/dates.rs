//! Due dates. Typed in any reasonable form (Postel's law, docs/design-principles.md), stored as
//! `YYYY-MM-DDTHH:MM`; a bare date means 23:59.

use chrono::{Datelike as _, NaiveDate};

use crate::{Error, Result};

const FORMAT_HINT: &str =
    "Enter the date like 2026-12-11 or 11 Dec 2026, with a time such as 09:30 if it has one.";

const MONTHS: [&str; 12] = [
    "jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec",
];

/// Parses what a user typed into the stored form. Takes `2026-12-11`, `2026/12/11`, `2026-1-5`,
/// `11 Dec 2026`, `11 December`, `Dec 11, 2026` and `Dec 11`, each with an optional time
/// (`9:30`, `09:30`, or `T09:30` after a numeric date). A date without a year is the next one.
/// Day-first or month-first slashes (`11/12`) are refused: they mean different days in
/// different countries.
pub fn parse_due(input: &str) -> Result<String> {
    parse_due_on(input, chrono::Local::now().date_naive())
}

fn parse_due_on(input: &str, today: NaiveDate) -> Result<String> {
    let s = input.trim().replace(',', " ");
    // `2026-12-05T09:30`
    let s = match s.split_once('T') {
        Some((d, t)) if d.len() == 10 && d.as_bytes()[4] == b'-' => format!("{d} {t}"),
        _ => s,
    };
    let mut words: Vec<&str> = s.split_whitespace().collect();
    let time = match words.last().and_then(|w| w.split_once(':')) {
        Some((h, m)) => {
            let ok =
                |v: &str, max: u32| v.parse::<u32>().ok().filter(|n| v.len() <= 2 && *n <= max);
            let (Some(h), Some(m)) = (ok(h, 23), ok(m, 59).filter(|_| m.len() == 2)) else {
                return Err(Error::Rule(FORMAT_HINT.into()));
            };
            words.pop();
            format!("{h:02}:{m:02}")
        }
        None => "23:59".into(),
    };
    let date = match words.as_slice() {
        [one] => numeric(one)?,
        [a, b] => in_words(a, b, None, today)?,
        [a, b, y] => in_words(a, b, Some(y), today)?,
        _ => return Err(Error::Rule(FORMAT_HINT.into())),
    };
    Ok(format!("{}T{time}", date.format("%Y-%m-%d")))
}

/// `2026-12-11`, `2026/12/11`, `2026-1-5`: the year comes first, so the order is never in doubt.
fn numeric(s: &str) -> Result<NaiveDate> {
    let parts: Vec<&str> = s.split(['-', '/']).collect();
    let [y, m, d] = parts.as_slice() else {
        return Err(Error::Rule(FORMAT_HINT.into()));
    };
    let num = |v: &str, len: std::ops::RangeInclusive<usize>| {
        (len.contains(&v.len()) && v.bytes().all(|b| b.is_ascii_digit()))
            .then(|| v.parse::<u32>().ok())
            .flatten()
    };
    let (Some(y), Some(m), Some(d)) = (num(y, 4..=4), num(m, 1..=2), num(d, 1..=2)) else {
        return Err(Error::Rule(FORMAT_HINT.into()));
    };
    ymd(i32::try_from(y).unwrap_or_default(), m, d)
}

/// `11 Dec [2026]` or `Dec 11 [2026]`, any case, short or full month names.
fn in_words(first: &str, second: &str, year: Option<&&str>, today: NaiveDate) -> Result<NaiveDate> {
    let month_of = |w: &str| {
        let w = w.to_lowercase();
        (w.len() >= 3)
            .then(|| MONTHS.iter().position(|m| w.starts_with(m)))
            .flatten()
            .and_then(|i| u32::try_from(i + 1).ok())
    };
    let day_of = |w: &str| w.parse::<u32>().ok().filter(|_| w.len() <= 2);
    let (Some(month), Some(day)) = (
        month_of(first).or_else(|| month_of(second)),
        day_of(first).or_else(|| day_of(second)),
    ) else {
        return Err(Error::Rule(FORMAT_HINT.into()));
    };
    if let Some(text) = year {
        let y = text
            .parse::<i32>()
            .ok()
            .filter(|_| text.len() == 4)
            .ok_or_else(|| Error::Rule(FORMAT_HINT.into()))?;
        return ymd(y, month, day);
    }
    let this = ymd(today.year(), month, day)?;
    if this >= today {
        Ok(this)
    } else {
        ymd(today.year() + 1, month, day)
    }
}

fn ymd(y: i32, m: u32, d: u32) -> Result<NaiveDate> {
    NaiveDate::from_ymd_opt(y, m, d)
        .ok_or_else(|| Error::Rule("That date doesn't exist. Check the month and day.".into()))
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
