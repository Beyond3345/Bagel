//! Terms: a year's semesters, trimesters or the user's own, each with dates and an exam period.

use chrono::NaiveDate;
use rusqlite::{Connection, OptionalExtension as _, Row, params};

use super::{date, unique};
use crate::dates::Year;
use crate::{Error, Result};

#[derive(Clone, Debug, PartialEq)]
pub struct Term {
    pub id: i64,
    pub year: String,
    pub name: String,
    pub starts: Option<NaiveDate>,
    pub ends: Option<NaiveDate>,
    /// The exam period, inside the term.
    pub exams: Option<(NaiveDate, NaiveDate)>,
}

impl Term {
    /// The year for a date without one in this term; `None` for a term without dates.
    pub fn without_year(&self) -> Option<Year> {
        let from = self.starts.or(self.ends)?;
        Some(Year::Around(from, self.ends.unwrap_or(from)))
    }
}

/// The same for a course, by its term.
pub fn without_year(conn: &Connection, course_id: i64) -> Result<Option<Year>> {
    let term = conn
        .query_row(
            "SELECT t.* FROM terms t JOIN courses c ON c.term_id = t.id WHERE c.id = ?1",
            [course_id],
            term_row,
        )
        .optional()?;
    Ok(term.and_then(|t| t.without_year()))
}

/// A form's due date and time for a course's work.
pub fn due(conn: &Connection, course_id: i64, date: &str, time: &str) -> Result<String> {
    let year = without_year(conn, course_id)?.unwrap_or_else(Year::next);
    crate::dates::join(date, time, year)
}

/// The day a form's due date means, while it can be read.
pub fn due_day(conn: &Connection, course_id: i64, date: &str) -> Option<NaiveDate> {
    let due = due(conn, course_id, date, "").ok()?;
    due.get(..10)?.parse().ok()
}

/// The latest year of `terms` as they are listed. Terms without dates come last there, such as an
/// old year's from an imported folder: one with dates wins.
pub fn latest_year(terms: &[Term]) -> Option<&str> {
    let dated = terms.iter().rfind(|t| t.starts.is_some());
    dated.or(terms.last()).map(|t| t.year.as_str())
}

/// The term to show when none is chosen: the current one, else the first.
pub fn default_term(terms: &[Term], today: NaiveDate) -> Option<i64> {
    let dates: Vec<_> = terms.iter().map(|t| (t.id, t.starts, t.ends)).collect();
    crate::calendar::current_term(&dates, today).or(terms.first().map(|t| t.id))
}

/// What the term form and the first run send.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TermInput {
    pub year: String,
    pub name: String,
    pub starts: Option<NaiveDate>,
    pub ends: Option<NaiveDate>,
    pub exams: Option<(NaiveDate, NaiveDate)>,
}

pub(super) fn term_row(r: &Row) -> rusqlite::Result<Term> {
    Ok(Term {
        id: r.get(0)?,
        year: r.get(1)?,
        name: r.get(2)?,
        starts: date(r.get(3)?),
        ends: date(r.get(4)?),
        exams: date(r.get(5)?).zip(date(r.get(6)?)),
    })
}

/// A new term without an exam period (`update_term` adds one).
pub fn add_term(
    conn: &Connection,
    year: &str,
    name: &str,
    starts: Option<NaiveDate>,
    ends: Option<NaiveDate>,
) -> Result<i64> {
    let t = TermInput {
        year: year.into(),
        name: name.into(),
        starts,
        ends,
        exams: None,
    };
    let (year, name) = check(&t)?;
    check_numbers(year, name)?;
    let new_id = crate::db::new_id();
    conn.execute(
        "INSERT INTO terms (id, year, name, starts, ends) VALUES (?5, ?1, ?2, ?3, ?4)",
        params![year, name, fmt(starts), fmt(ends), new_id],
    )
    .map_err(|e| unique(e, &format!("{year} already has a term called {name}.")))?;
    Ok(new_id)
}

pub fn terms(conn: &Connection) -> Result<Vec<Term>> {
    let mut st = conn.prepare(
        "SELECT id, year, name, starts, ends, exam_starts, exam_ends FROM terms ORDER BY starts IS NULL, starts, id",
    )?;
    Ok(st
        .query_map([], term_row)?
        .collect::<rusqlite::Result<_>>()?)
}

pub fn remove_term(conn: &Connection, id: i64) -> Result<()> {
    let n: i64 = conn.query_row(
        "SELECT count(*) FROM courses WHERE term_id = ?1",
        [id],
        |r| r.get(0),
    )?;
    if n > 0 {
        return Err(Error::Rule(format!(
            "This term still has {n} course(s). Move or remove them first."
        )));
    }
    conn.execute("DELETE FROM terms WHERE id = ?1", [id])?;
    Ok(())
}

/// A term renamed or re-dated, with its exam period (which must fall inside the term).
pub fn update_term(conn: &Connection, id: i64, t: &TermInput) -> Result<()> {
    let (year, name) = check(t)?;
    // only what is new: a term that already has an odd name can still be re-dated
    let same = terms(conn)?
        .iter()
        .any(|o| o.id == id && o.year == year && o.name == name);
    if !same {
        check_numbers(year, name)?;
    }
    conn.execute(
        "UPDATE terms SET year = ?2, name = ?3, starts = ?4, ends = ?5, exam_starts = ?6, exam_ends = ?7 WHERE id = ?1",
        params![
            id,
            year,
            name,
            fmt(t.starts),
            fmt(t.ends),
            fmt(t.exams.map(|e| e.0)),
            fmt(t.exams.map(|e| e.1))
        ],
    )
    .map_err(|e| unique(e, &format!("{year} already has a term called {name}.")))?;
    Ok(())
}

fn fmt(d: Option<NaiveDate>) -> Option<String> {
    d.map(|d| d.format("%Y-%m-%d").to_string())
}

/// The rules every term write goes through; returns the trimmed year and name.
fn check(t: &TermInput) -> Result<(&str, &str)> {
    let (year, name) = (t.year.trim(), t.name.trim());
    if year.is_empty() || name.is_empty() {
        return Err(Error::Rule(
            "A term needs a year and a name, for example Year 2 and Semester 1.".into(),
        ));
    }
    if let (Some(s), Some(e)) = (t.starts, t.ends)
        && e < s
    {
        return Err(Error::Rule(format!(
            "{name} ends before it starts. Check the two dates."
        )));
    }
    if let Some((from, to)) = t.exams {
        if to < from {
            return Err(Error::Rule(format!(
                "{name}'s exam period ends before it starts."
            )));
        }
        if t.starts.is_some_and(|s| from < s) || t.ends.is_some_and(|e| to > e) {
            return Err(Error::Rule(format!(
                "{name}'s exam period must fall inside the term."
            )));
        }
    }
    Ok((year, name))
}

/// Years and terms are free text ("Fall 26", "Term 2510"), but one that is only a number is a year
/// of study or a term (1 to 10), or a calendar year. A number below 0 or of more than four digits
/// is a slip anywhere.
fn check_numbers(year: &str, name: &str) -> Result<()> {
    let odd = |s: &str| {
        let alone = |n| !(1..=10).contains(&n) && !(1900..=2199).contains(&n);
        s.parse::<i64>().is_ok_and(alone)
            || s.split_whitespace()
                .filter_map(|w| w.parse::<i64>().ok())
                .any(|n| !(0..=9999).contains(&n))
    };
    if odd(year) {
        return Err(Error::Rule(
            "Enter the year as 1 to 10 or in words, for example Year 2 or 2026/27.".into(),
        ));
    }
    if odd(name) {
        return Err(Error::Rule(
            "Enter the term as 1 to 10 or in words, for example Semester 1 or Summer.".into(),
        ));
    }
    Ok(())
}
