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

/// Which year a day and month without one mean.
#[derive(Clone, Copy, Debug)]
pub enum Year {
    /// The next such day, counted from this one.
    Next(NaiveDate),
    /// The one between these two days (a course's term), else the one nearest to them.
    Around(NaiveDate, NaiveDate),
}

impl Year {
    /// For something still to come.
    pub fn next() -> Self {
        Self::Next(today())
    }

    /// For what may be past or to come, without a term to go by.
    pub fn nearest() -> Self {
        Self::Around(today(), today())
    }

    fn pick(self, month: u32, day: u32) -> Option<NaiveDate> {
        // 29 February can be up to eight years away
        let days = |from: i32, to: i32| {
            (from..=to).filter_map(move |y| NaiveDate::from_ymd_opt(y, month, day))
        };
        match self {
            Self::Next(from) => days(from.year(), from.year() + 8).find(|d| *d >= from),
            Self::Around(from, to) => days(from.year() - 8, to.year() + 8)
                .min_by_key(|d| (from - *d).max(*d - to).num_days().max(0)),
        }
    }
}

/// Parses what a user typed into the stored form. Takes `2026-12-11`, `2026/12/11`, `2026-1-5`,
/// `11 Dec 2026`, `Fri 11 December`, `Dec 11, 2026`, `Dec 11`, `2026年12月11日` and `12月11日`, each
/// with an optional time (`9:30`, `09:30`, `23.59`, `5pm`, `5:30 pm`, or `T09:30` after a numeric
/// date), and as spreadsheets and course pages write them: `11-Dec-2026`, `2026.12.11`,
/// `Dec 11 at 11:59pm`, `5 p.m.`, `09:30:00`, `noon`, `11 Dec 2026 (Fri)`, `12月11日（五）下午5:00`.
/// Two digits are a year only after a month in words. A date without a year is the next one. Day-first or month-first slashes (`11/12`) are
/// refused: they mean different days in different countries.
pub fn parse_due(input: &str) -> Result<String> {
    parse_due_in(input, Year::next())
}

fn today() -> NaiveDate {
    chrono::Local::now().date_naive()
}

/// `parse_due`, with the `year` a date without one gets.
pub fn parse_due_in(input: &str, year: Year) -> Result<String> {
    let (date, time) = parts(input, year)?;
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
/// both fields name a different one, the user has to say which. `year` is for a date without one.
pub fn join(date: &str, time: &str, year: Year) -> Result<String> {
    let (day, typed) = parts(date, year)?;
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

/// Times in words. Work due at midnight is due when that day ends, as 23:59 says.
pub(crate) const NOON: [&str; 3] = ["noon", "midnight", "中午"];

/// `9:30`, `09:30`, `09:30:00`, `23.59`, `5pm`, `5:30 p.m.`, `noon`, `下午5:00`.
pub(crate) fn parse_time(s: &str) -> Option<NaiveTime> {
    let s = s.trim().to_lowercase().replace('\u{ff1a}', ":");
    match s.as_str() {
        "midnight" => return Some(END_OF_DAY),
        w if NOON.contains(&w) => return NaiveTime::from_hms_opt(12, 0, 0),
        _ => {}
    }
    let half = |end: &str, dots: &str, start: &str| {
        s.strip_suffix(end)
            .or_else(|| s.strip_suffix(dots))
            .or_else(|| s.strip_prefix(start))
            .map(str::trim)
    };
    let (digits, afternoon) = if let Some(d) = half("pm", "p.m.", "下午") {
        (d, Some(true))
    } else if let Some(d) = half("am", "a.m.", "上午") {
        (d, Some(false))
    } else {
        (s.as_str(), None)
    };
    // a spreadsheet's seconds
    let digits = match digits.rsplit_once(':') {
        Some((d, sec)) if d.contains(':') && sec.len() == 2 && sec.parse::<u8>().is_ok() => d,
        _ => digits,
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
fn parts(input: &str, without: Year) -> Result<(NaiveDate, Option<NaiveTime>)> {
    let s = weekday_words(input.trim())
        .replace([',', '\u{ff0c}', '(', ')', '\u{ff08}', '\u{ff09}'], " ")
        .replace('\u{ff1a}', ":");
    // `2026-12-05T09:30`
    let s = match s.split_once('T') {
        Some((d, t)) if d.len() == 10 && d.as_bytes()[4] == b'-' => format!("{d} {t}"),
        _ => chinese(&s).unwrap_or(s),
    };
    // `11-Dec-2026`; not `Dec-26`, which in a spreadsheet is a month and its year
    let s: String = (s.split_whitespace())
        .map(|w| {
            let mut parts = w.split(['-', '/']);
            let day = parts.next().is_some_and(|d| d.parse::<u8>().is_ok());
            let month = parts
                .next()
                .is_some_and(|m| m.starts_with(char::is_alphabetic));
            if day && month {
                w.replace(['-', '/'], " ") + " "
            } else {
                format!("{w} ")
            }
        })
        .collect();
    let filler = |w: &&str| ["at", "by", "of"].iter().any(|f| w.eq_ignore_ascii_case(f));
    let mut words: Vec<&str> = s.split_whitespace().filter(|w| !filler(w)).collect();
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
    // `5:30 pm` is two words, `5:30pm` one
    let count = words.len();
    let half = |w: &str| {
        ["am", "pm", "a.m.", "p.m."]
            .iter()
            .any(|h| w.eq_ignore_ascii_case(h))
    };
    let len = if count > 1 && half(words[count - 1]) {
        2
    } else {
        1
    };
    let time = parse_time(&words[count.saturating_sub(len)..].join(" "));
    if time.is_some() {
        words.truncate(count - len);
    }
    let date = match words.as_slice() {
        [one] => numeric(one)?,
        [first, second] => in_words(first, second, None, without)?,
        [first, second, year] => in_words(first, second, Some(year), without)?,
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

/// `星期五` and `（五）` as `friday`, and `下午 5:00` as one word of its own.
fn weekday_words(s: &str) -> String {
    let mut s = s.to_owned();
    if s.is_ascii() {
        return s;
    }
    let days = ["一", "二", "三", "四", "五", "六", "日"];
    for before in ["星期", "週", "周", "禮拜", "礼拜", "(", "\u{ff08}"] {
        for (day, (name, _)) in days.iter().zip(WEEKDAYS) {
            s = s.replace(&format!("{before}{day}"), &format!(" {name} "));
        }
        s = s.replace(&format!("{before}天"), " sunday ");
    }
    for half in ["上午", "下午"] {
        s = s.replace(&format!("{half} "), half);
        s = s.replace(half, &format!(" {half}"));
    }
    s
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
    let parts: Vec<&str> = s.split(['-', '/', '.']).collect();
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
fn in_words(first: &str, second: &str, year: Option<&&str>, without: Year) -> Result<NaiveDate> {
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
        let y = text.parse::<u16>().ok().map(i32::from);
        let y = match text.len() {
            4 => y,
            2 => y.map(|y| 2000 + y),
            _ => None,
        };
        return ymd(y.ok_or_else(hint)?, month, day);
    }
    without.pick(month, day).ok_or_else(no_such_day)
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
        let today = Year::Next(NaiveDate::from_ymd_opt(2026, 12, 18).unwrap());
        let p = |s: &str| parse_due_in(s, today).unwrap();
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
        let today = Year::Next(NaiveDate::from_ymd_opt(2026, 12, 18).unwrap());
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
            assert_eq!(parse_due_in(typed, today).unwrap(), want, "{typed}");
        }
        for bad in [
            "Marketing 5",
            "20 Dec 13pm",
            "5pm",
            "13月1日",
            "30 Feb",
            "11.12",
        ] {
            assert!(parse_due_in(bad, today).is_err(), "{bad}");
        }
        let wrong_day = parse_due_in("Mon 11 Dec 2026", today).unwrap_err();
        assert!(wrong_day.to_string().starts_with("11 Dec 2026 is a Friday"));
    }

    #[test]
    fn dates_that_spreadsheets_and_course_pages_write() {
        let today = Year::Next(NaiveDate::from_ymd_opt(2026, 12, 1).unwrap());
        for (typed, want) in [
            ("11-Dec-2026", "2026-12-11T23:59"),
            ("11-Dec-26", "2026-12-11T23:59"),
            ("11/Dec/2026 14:00", "2026-12-11T14:00"),
            ("11-Dec", "2026-12-11T23:59"),
            ("11 Dec 26", "2026-12-11T23:59"),
            ("Dec 11 at 11:59pm", "2026-12-11T23:59"),
            ("by 5 p.m.", ""),
            ("11 Dec 2026 by 5 p.m.", "2026-12-11T17:00"),
            ("11 Dec 2026 9 A.M.", "2026-12-11T09:00"),
            ("11th of December 2026", "2026-12-11T23:59"),
            ("2026-12-11 09:30:00", "2026-12-11T09:30"),
            ("2026-12-11T09:30:00", "2026-12-11T09:30"),
            ("2026.12.11", "2026-12-11T23:59"),
            ("2026.12.11 5:30:00 PM", "2026-12-11T17:30"),
            ("11 Dec 2026 noon", "2026-12-11T12:00"),
            ("11 Dec 2026 at midnight", "2026-12-11T23:59"),
            ("11 Dec 2026 (Fri)", "2026-12-11T23:59"),
            ("11 Dec 2026 17:00 (Fri)", "2026-12-11T17:00"),
            ("2026年12月11日 星期五", "2026-12-11T23:59"),
            ("2026年12月11日星期五下午5:00", "2026-12-11T17:00"),
            ("12月11日（五）上午 9:30", "2026-12-11T09:30"),
            ("星期日 2026年12月13日", "2026-12-13T23:59"),
        ] {
            let read = parse_due_in(typed, today).unwrap_or_default();
            assert_eq!(read, want, "{typed}");
        }
        let wrong_day = parse_due_in("2026年12月11日 星期四", today).unwrap_err();
        assert!(wrong_day.to_string().starts_with("11 Dec 2026 is a Friday"));
    }

    #[test]
    fn date_and_time_fields_join() {
        let today = Year::Next(NaiveDate::from_ymd_opt(2026, 12, 1).unwrap());
        let j = |d: &str, t: &str| join(d, t, today);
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
        let today = Year::Next(NaiveDate::from_ymd_opt(2026, 12, 18).unwrap());
        let err = |s: &str| parse_due_in(s, today).unwrap_err().to_string();
        assert!(err("2026-99-99").starts_with("That date doesn't exist"));
        assert!(err("30 Feb 2027").starts_with("That date doesn't exist"));
        assert!(parse_due_in("2028-02-29", today).is_ok());
        for bad in [
            "11/12/2026",
            "11/12",
            "2026-12-05 24:00",
            "2026-12-05 9:5",
            "abcdefghij",
            "",
            "2026-12-05X09:30",
            "Dec-26",
            "11-12-26",
            "11.12.2026",
            "11 Dec 026",
        ] {
            assert!(err(bad).starts_with("Enter the date"), "{bad}");
        }
    }

    #[test]
    fn fixes_legacy_timestamps() {
        assert_eq!(fix_legacy("2026_12_05_T22:05").unwrap(), "2026-12-05T22:05");
        assert!(fix_legacy("2026-12-05").is_err());
    }

    #[test]
    fn a_date_without_a_year_falls_in_the_term() {
        let d = |y, m, d| NaiveDate::from_ymd_opt(y, m, d).unwrap();
        let on = |s: &str, year| parse_due_in(s, year).unwrap()[..10].to_owned();
        let autumn = Year::Around(d(2026, 9, 1), d(2026, 12, 30));
        // whatever today is, and also just outside the term
        assert_eq!(on("5 Oct", autumn), "2026-10-05");
        assert_eq!(on("15 Jan", autumn), "2027-01-15");
        assert_eq!(on("25 Aug", autumn), "2026-08-25");
        let winter = Year::Around(d(2026, 11, 20), d(2027, 2, 20));
        assert_eq!(on("1 Dec", winter), "2026-12-01");
        assert_eq!(on("1 Feb", winter), "2027-02-01");
        // no term: the nearest
        let today = Year::Around(d(2026, 12, 26), d(2026, 12, 26));
        assert_eq!(on("5 Oct", today), "2026-10-05");
        assert_eq!(on("5 Mar", today), "2027-03-05");
        assert_eq!(on("29 Feb", today), "2028-02-29");
        assert_eq!(on("5 Oct 2025", autumn), "2025-10-05");
    }
}
