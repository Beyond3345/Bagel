//! The class timetable, imported from an .ics file (the calendar export most universities and
//! timetable sites offer). Each class meeting becomes one row; a new import replaces the old, or
//! is added to it.

use chrono::{Days, NaiveDate, NaiveDateTime};
use rusqlite::{Connection, params};

use crate::courses::normalise_code;
use crate::{Error, Result, calendar, courses};

mod current;
pub use current::count;
mod ics;
pub use ics::parse;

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
/// code appears in its title. Repeating classes are written out up to the end of the last term,
/// and at least 26 weeks from `today`. Returns (classes kept, events skipped).
pub fn import(conn: &Connection, text: &str, today: NaiveDate) -> Result<(usize, usize)> {
    import_as(conn, text, today, false)
}

/// `import`, or with `add` the classes the timetable doesn't have yet join those it has.
pub fn import_as(
    conn: &Connection,
    text: &str,
    today: NaiveDate,
    add: bool,
) -> Result<(usize, usize)> {
    let terms: Vec<_> = courses::terms(conn)?
        .into_iter()
        .map(|t| (t.id, t.starts, t.ends))
        .collect();
    let horizon = terms
        .iter()
        .filter_map(|t| t.2)
        // next term's timetable may come before that term is in Bagel
        .chain([today + Days::new(26 * 7)])
        .max()
        .unwrap_or(today);
    let (classes, skipped) = parse(text, horizon);
    if classes.is_empty() {
        return Err(Error::Rule(
            "No classes found in that file. Choose the .ics file your timetable exports.".into(),
        ));
    }
    let codes: Vec<(i64, Option<i64>, String)> = {
        let mut st = conn.prepare("SELECT id, term_id, code FROM courses")?;
        st.query_map([], |r| {
            Ok((
                r.get(0)?,
                r.get(1)?,
                normalise_code(&r.get::<_, String>(2)?),
            ))
        })?
        .collect::<rusqlite::Result<_>>()?
    };
    let tx = conn.unchecked_transaction()?;
    let first = current::begin(&tx, add)?;
    for c in &classes {
        // a course taken again has the same code in two terms: the class's own term decides
        let term = calendar::current_term(&terms, c.starts.date());
        let course = codes
            .iter()
            .filter(|(_, _, code)| names_code(&c.title, code))
            .max_by_key(|(id, t, code)| (code.chars().count(), t.is_some() && *t == term, *id));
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
    let kept = current::finish(&tx, add, first)?;
    tx.commit()?;
    Ok((kept, skipped))
}

/// Whether `title` names the whole of `code`, spaces and case aside: "math 101 Lecture" names
/// MATH101, "MATH1013" doesn't.
fn names_code(title: &str, code: &str) -> bool {
    let title: Vec<char> = title.to_uppercase().chars().collect();
    let word = |c: Option<&char>| c.is_some_and(char::is_ascii_alphanumeric);
    !code.is_empty()
        && (0..title.len())
            .filter(|&i| i == 0 || !word(title.get(i - 1)))
            .any(|start| {
                let mut at = start;
                for c in code.chars() {
                    while at > start && title.get(at).is_some_and(|c| c.is_whitespace()) {
                        at += 1;
                    }
                    if title.get(at) != Some(&c) {
                        return false;
                    }
                    at += 1;
                }
                !word(title.get(at))
            })
}

/// The classes on `day`, earliest first.
pub fn classes_on(conn: &Connection, day: NaiveDate) -> Result<Vec<Class>> {
    let mut st = conn.prepare(&format!(
        "SELECT course_id, title, location, starts, ends FROM classes
         WHERE substr(starts, 1, 10) = ?1 AND {} ORDER BY starts",
        current::only(conn)?
    ))?;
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

#[cfg(test)]
mod tests;
