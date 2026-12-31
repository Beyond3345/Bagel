//! The class timetable, imported from an .ics file (the calendar export most universities and
//! timetable sites offer). Each class meeting becomes one row; a new import replaces the old, or
//! is added to it.

use chrono::{Days, NaiveDate, NaiveDateTime};
use rusqlite::{Connection, params};

use crate::{Error, Result, courses};

mod current;
pub use current::count;
mod deadlines;
pub use deadlines::{Deadline, add_deadlines, deadlines};
mod export;
pub use export::export;
mod ics;
mod owner;
pub use ics::parse;
use owner::Owners;
pub use owner::relink;

#[derive(Clone, Debug, PartialEq)]
pub struct Class {
    pub course_id: Option<i64>,
    pub title: String,
    pub location: Option<String>,
    /// The file's description and categories, which may name the course; not kept.
    pub about: String,
    pub starts: NaiveDateTime,
    pub ends: NaiveDateTime,
}

/// What an import did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Imported {
    pub classes: usize,
    /// Events that aren't classes, or repeat in a way Bagel can't follow.
    pub skipped: usize,
    /// Classes that name no course in Bagel.
    pub without_course: usize,
}

const STORED: &str = "%Y-%m-%dT%H:%M";

/// Reads an .ics file and replaces the timetable with its classes, linking each to the course it
/// names. Classes that repeat without an end are written out up to the end of the last term, and
/// at least 26 weeks from `today`.
pub fn import(conn: &Connection, file: impl AsRef<[u8]>, today: NaiveDate) -> Result<Imported> {
    import_as(conn, file, today, false)
}

/// `import`, or with `add` the classes the timetable doesn't have yet join those it has.
pub fn import_as(
    conn: &Connection,
    file: impl AsRef<[u8]>,
    today: NaiveDate,
    add: bool,
) -> Result<Imported> {
    let horizon = (courses::terms(conn)?.iter())
        .filter_map(|t| t.ends)
        // next term's timetable may come before that term is in Bagel
        .chain([today + Days::new(26 * 7)])
        .max()
        .unwrap_or(today);
    let (classes, skipped) = parse(&ics::text(file.as_ref()), horizon);
    if classes.is_empty() {
        return Err(Error::Rule(
            "No classes found in that file. Choose the .ics file your timetable exports.".into(),
        ));
    }
    let mut owners = Owners::read(conn)?;
    let mut without_course = 0;
    let tx = conn.unchecked_transaction()?;
    let first = current::begin(&tx, add)?;
    for c in &classes {
        let owner = owners.of(c);
        without_course += usize::from(owner.is_none());
        tx.execute(
            "INSERT INTO classes (id, course_id, title, location, starts, ends) VALUES (?6, ?1, ?2, ?3, ?4, ?5)",
            params![
                owner,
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
    Ok(Imported {
        classes: kept,
        skipped,
        without_course,
    })
}

fn time(stored: &str) -> NaiveDateTime {
    NaiveDateTime::parse_from_str(stored, STORED).unwrap_or_default()
}

/// The classes on `day`, earliest first.
pub fn classes_on(conn: &Connection, day: NaiveDate) -> Result<Vec<Class>> {
    classes_between(conn, day, day)
}

/// The classes from `from` to `to`, both days included, earliest first.
pub fn classes_between(conn: &Connection, from: NaiveDate, to: NaiveDate) -> Result<Vec<Class>> {
    let mut st = conn.prepare(&format!(
        "SELECT course_id, title, location, starts, ends FROM classes
         WHERE substr(starts, 1, 10) BETWEEN ?1 AND ?2 AND {} ORDER BY starts",
        current::only(conn)?
    ))?;
    Ok(st
        .query_map([from, to].map(|d| d.format("%Y-%m-%d").to_string()), |r| {
            Ok(Class {
                course_id: r.get(0)?,
                title: r.get(1)?,
                location: r.get(2)?,
                about: String::new(),
                starts: time(&r.get::<_, String>(3)?),
                ends: time(&r.get::<_, String>(4)?),
            })
        })?
        .collect::<rusqlite::Result<_>>()?)
}

/// The classes of the first day after `day` that has any.
pub fn next_classes(conn: &Connection, day: NaiveDate) -> Result<Vec<Class>> {
    let next: Option<String> = conn.query_row(
        &format!(
            "SELECT min(starts) FROM classes WHERE substr(starts, 1, 10) > ?1 AND {}",
            current::only(conn)?
        ),
        [day.format("%Y-%m-%d").to_string()],
        |r| r.get(0),
    )?;
    next.map_or_else(|| Ok(Vec::new()), |s| classes_on(conn, time(&s).date()))
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_deadlines;
#[cfg(test)]
mod tests_files;
