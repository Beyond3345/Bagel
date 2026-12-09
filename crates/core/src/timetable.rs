//! The class timetable, imported from an .ics file (the calendar export most universities and
//! timetable sites offer). Each class meeting becomes one row; a new import replaces the old.

use chrono::{Datelike, Days, Local, NaiveDate, NaiveDateTime, TimeZone, Utc, Weekday};
use rusqlite::{Connection, params};

use crate::courses::normalise_code;
use crate::{Error, Result};

#[derive(Clone, Debug, PartialEq)]
pub struct Class {
    pub course_id: Option<i64>,
    pub title: String,
    pub location: Option<String>,
    pub starts: NaiveDateTime,
    pub ends: NaiveDateTime,
}

const STORED: &str = "%Y-%m-%dT%H:%M";

/// Reads `text` and replaces the timetable with its classes, linking each to the course whose
/// code appears in its title. Repeating classes are written out up to the end of the last term
/// (or 26 weeks from `today`). Returns (classes kept, events skipped).
pub fn import(conn: &Connection, text: &str, today: NaiveDate) -> Result<(usize, usize)> {
    let last_end: Option<String> =
        conn.query_row("SELECT max(ends) FROM terms", [], |r| r.get(0))?;
    let horizon = last_end
        .and_then(|s| NaiveDate::parse_from_str(&s, "%Y-%m-%d").ok())
        .filter(|d| *d > today)
        .unwrap_or(today + Days::new(26 * 7));
    let (classes, skipped) = parse(text, horizon);
    if classes.is_empty() {
        return Err(Error::Rule(
            "No classes found in that file. Choose the .ics file your timetable exports.".into(),
        ));
    }
    let codes: Vec<(i64, String)> = {
        let mut st = conn.prepare("SELECT id, code FROM courses")?;
        st.query_map([], |r| {
            Ok((r.get(0)?, normalise_code(&r.get::<_, String>(1)?)))
        })?
        .collect::<rusqlite::Result<_>>()?
    };
    let tx = conn.unchecked_transaction()?;
    tx.execute("DELETE FROM classes", [])?;
    for c in &classes {
        let title = normalise_code(&c.title);
        let course = codes.iter().find(|(_, code)| title.contains(code.as_str()));
        tx.execute(
            "INSERT INTO classes (id, course_id, title, location, starts, ends) VALUES (?6, ?1, ?2, ?3, ?4, ?5)",
            params![
                course.map(|c| c.0),
                c.title,
                c.location,
                c.starts.format(STORED).to_string(),
                c.ends.format(STORED).to_string(),
                crate::db::new_id()
            ],
        )?;
    }
    tx.commit()?;
    Ok((classes.len(), skipped))
}

/// The classes on `day`, earliest first.
pub fn classes_on(conn: &Connection, day: NaiveDate) -> Result<Vec<Class>> {
    let mut st = conn.prepare(
        "SELECT course_id, title, location, starts, ends FROM classes
         WHERE substr(starts, 1, 10) = ?1 ORDER BY starts",
    )?;
    let time = |s: String| NaiveDateTime::parse_from_str(&s, STORED).unwrap_or_default();
    Ok(st
        .query_map([day.format("%Y-%m-%d").to_string()], |r| {
            Ok(Class {
                course_id: r.get(0)?,
                title: r.get(1)?,
                location: r.get(2)?,
                starts: time(r.get(3)?),
                ends: time(r.get(4)?),
            })
        })?
        .collect::<rusqlite::Result<_>>()?)
}

#[derive(Default)]
struct Event {
    title: String,
    location: Option<String>,
    starts: Option<NaiveDateTime>,
    ends: Option<NaiveDateTime>,
    rule: Option<String>,
    except: Vec<NaiveDateTime>,
    skip: bool,
}

/// The class meetings in `text`, weekly repeats written out up to `horizon`, and how many
/// events were left out.
// ponytail: no VTIMEZONE maths (a TZID time is taken as the computer's local time), no DURATION,
// only weekly repeats (others keep their first meeting); moved single meetings are left out.
pub fn parse(text: &str, horizon: NaiveDate) -> (Vec<Class>, usize) {
    let text = text.replace("\r\n", "\n");
    let mut lines: Vec<String> = Vec::new();
    for line in text.split('\n') {
        match (line.strip_prefix([' ', '\t']), lines.last_mut()) {
            (Some(rest), Some(last)) => last.push_str(rest),
            _ => lines.push(line.to_string()),
        }
    }
    let (mut out, mut skipped) = (Vec::new(), 0);
    let mut event: Option<Event> = None;
    for line in &lines {
        let (head, value) = split(line);
        let name = head
            .split(';')
            .next()
            .unwrap_or_default()
            .to_ascii_uppercase();
        match (name.as_str(), event.as_mut()) {
            ("BEGIN", _) if value.eq_ignore_ascii_case("VEVENT") => event = Some(Event::default()),
            ("END", Some(_)) if value.eq_ignore_ascii_case("VEVENT") => {
                if let Some(e) = event.take() {
                    skipped += meetings(&e, horizon, &mut out);
                }
            }
            ("SUMMARY", Some(e)) => e.title = unescape(value),
            ("LOCATION", Some(e)) => e.location = Some(unescape(value)).filter(|s| !s.is_empty()),
            ("DTSTART", Some(e)) => match time(value) {
                Some(t) => e.starts = Some(t),
                None => e.skip = true, // an all-day event: not a class
            },
            ("DTEND", Some(e)) => e.ends = time(value),
            ("RRULE", Some(e)) => e.rule = Some(value.to_ascii_uppercase()),
            ("EXDATE", Some(e)) => e.except.extend(value.split(',').filter_map(time)),
            ("STATUS", Some(e)) if value.eq_ignore_ascii_case("CANCELLED") => e.skip = true,
            ("RECURRENCE-ID", Some(e)) => e.skip = true,
            _ => {}
        }
    }
    out.sort_by_key(|c| c.starts);
    (out, skipped)
}

/// Adds the meetings of one event to `out`; returns 1 if the event was skipped.
fn meetings(e: &Event, horizon: NaiveDate, out: &mut Vec<Class>) -> usize {
    let Some(first) = e.starts.filter(|_| !e.skip && !e.title.trim().is_empty()) else {
        return 1;
    };
    let length = e
        .ends
        .filter(|end| *end > first)
        .map_or(chrono::Duration::hours(1), |end| end - first);
    let mut push = |starts: NaiveDateTime| {
        out.push(Class {
            course_id: None,
            title: e.title.trim().to_string(),
            location: e.location.clone(),
            starts,
            ends: starts + length,
        });
    };
    let Some(rule) = e.rule.as_deref() else {
        push(first);
        return 0;
    };
    let part = |key: &str| {
        rule.split(';')
            .find_map(|p| p.strip_prefix(key)?.strip_prefix('='))
    };
    if part("FREQ") != Some("WEEKLY") {
        push(first);
        return 1;
    }
    let every = part("INTERVAL")
        .and_then(|n| n.parse::<u64>().ok())
        .unwrap_or(1)
        .max(1);
    let until = part("UNTIL").and_then(|u| time(u).or_else(|| date(u)?.and_hms_opt(23, 59, 59)));
    let count = part("COUNT").and_then(|n| n.parse::<usize>().ok());
    let mut days: Vec<Weekday> = part("BYDAY")
        .map(|d| d.split(',').filter_map(weekday).collect())
        .unwrap_or_default();
    if days.is_empty() {
        days.push(first.weekday());
    }
    days.sort_by_key(Weekday::num_days_from_monday);
    let monday = first.date() - Days::new(u64::from(first.weekday().num_days_from_monday()));
    let mut seen = 0;
    for week in (0..520).step_by(usize::try_from(every).unwrap_or(1)) {
        for day in &days {
            let offset =
                u64::try_from(week).unwrap_or(0) * 7 + u64::from(day.num_days_from_monday());
            let at = (monday + Days::new(offset)).and_time(first.time());
            if at < first {
                continue;
            }
            if at.date() > horizon
                || until.is_some_and(|u| at > u)
                || count.is_some_and(|n| seen >= n)
            {
                return 0;
            }
            seen += 1;
            if !e.except.contains(&at) {
                push(at);
            }
        }
    }
    0
}

/// `NAME;PARAMS` and the value, split at the first colon outside double quotes (Outlook writes
/// `TZID="(UTC+08:00) Beijing"`).
fn split(line: &str) -> (&str, &str) {
    let mut quoted = false;
    for (i, c) in line.char_indices() {
        match c {
            '"' => quoted = !quoted,
            ':' if !quoted => return (&line[..i], &line[i + 1..]),
            _ => {}
        }
    }
    (line, "")
}

/// `MO`, `TU`... (an ordinal like `2MO` keeps only the day).
fn weekday(w: &str) -> Option<Weekday> {
    const DAYS: [&str; 7] = ["MO", "TU", "WE", "TH", "FR", "SA", "SU"];
    let i = DAYS.iter().position(|d| w.ends_with(d))?;
    Weekday::try_from(u8::try_from(i).ok()?).ok()
}

fn unescape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            match chars.next() {
                Some('n' | 'N') => out.push('\n'),
                Some(other) => out.push(other),
                None => {}
            }
        } else {
            out.push(c);
        }
    }
    out.trim().to_string()
}

fn date(s: &str) -> Option<NaiveDate> {
    NaiveDate::parse_from_str(s.get(..8)?, "%Y%m%d").ok()
}

/// A date-time (`20270301T090000`, with `Z` for UTC); `None` for a bare date.
fn time(s: &str) -> Option<NaiveDateTime> {
    let s = s.trim();
    let utc = s.ends_with('Z');
    let t = NaiveDateTime::parse_from_str(s.trim_end_matches('Z'), "%Y%m%dT%H%M%S").ok()?;
    Some(if utc {
        Utc.from_utc_datetime(&t)
            .with_timezone(&Local)
            .naive_local()
    } else {
        t
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const ICS: &str = "BEGIN:VCALENDAR\r\nBEGIN:VEVENT\r\nSUMMARY:CIVL 2101 Lecture\\, Structures\r\nLOCATION:Room\r\n  4.12\r\nDTSTART;TZID=\"(UTC+08:00) Somewhere\":20270301T090000\r\nDTEND;TZID=\"(UTC+08:00) Somewhere\":20270301T105000\r\nRRULE:FREQ=WEEKLY;BYDAY=MO,WE;COUNT=4\r\nEXDATE;TZID=\"(UTC+08:00) Somewhere\":20270303T090000\r\nEND:VEVENT\r\nBEGIN:VEVENT\r\nSUMMARY:Reading week\r\nDTSTART;VALUE=DATE:20270315\r\nEND:VEVENT\r\nBEGIN:VEVENT\r\nSUMMARY:MATH1001 Tutorial\r\nDTSTART:20270302T140000\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";

    fn at(m: u32, d: u32, h: u32, min: u32) -> NaiveDateTime {
        NaiveDate::from_ymd_opt(2027, m, d)
            .unwrap()
            .and_hms_opt(h, min, 0)
            .unwrap()
    }

    #[test]
    fn parses_weekly_classes_with_exceptions() {
        let (c, skipped) = parse(ICS, NaiveDate::from_ymd_opt(2027, 12, 31).unwrap());
        assert_eq!(skipped, 1, "the all-day event");
        let starts: Vec<_> = c.iter().map(|c| c.starts).collect();
        // COUNT=4 is Mon 1, Wed 3 (excepted), Mon 8, Wed 10; the tutorial is Tue 2.
        assert_eq!(
            starts,
            [
                at(3, 1, 9, 0),
                at(3, 2, 14, 0),
                at(3, 8, 9, 0),
                at(3, 10, 9, 0)
            ]
        );
        assert_eq!(c[0].title, "CIVL 2101 Lecture, Structures");
        assert_eq!(c[0].location.as_deref(), Some("Room 4.12"));
        assert_eq!(c[0].ends, at(3, 1, 10, 50));
        assert_eq!(c[1].ends, at(3, 2, 15, 0), "no DTEND: one hour");
    }

    #[test]
    fn import_links_courses_and_replaces() {
        let conn = crate::db::open_in_memory().unwrap();
        let term = crate::courses::add_term(&conn, "Year 1", "Term 1", None, None).unwrap();
        let input = crate::courses::CourseInput {
            code: "CIVL2101".into(),
            name: "Structures".into(),
            credits: 3,
            ..Default::default()
        };
        let civl = crate::courses::add_course(&conn, term, &input).unwrap();
        let today = NaiveDate::from_ymd_opt(2027, 2, 20).unwrap();
        assert_eq!(import(&conn, ICS, today).unwrap(), (4, 1));
        let monday = classes_on(&conn, NaiveDate::from_ymd_opt(2027, 3, 1).unwrap()).unwrap();
        assert_eq!(monday[0].course_id, Some(civl));
        let tuesday = classes_on(&conn, NaiveDate::from_ymd_opt(2027, 3, 2).unwrap()).unwrap();
        assert_eq!(tuesday[0].course_id, None);
        assert_eq!(
            import(&conn, ICS, today).unwrap().0,
            4,
            "replaced, not doubled"
        );
        assert!(import(&conn, "BEGIN:VCALENDAR\nEND:VCALENDAR", today).is_err());
    }
}
