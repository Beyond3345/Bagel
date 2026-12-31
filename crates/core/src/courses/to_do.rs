//! The work Today looks at: a term's and the projects', and around a term's edges other terms' too.

use chrono::{Days, NaiveDateTime};
use rusqlite::{Connection, Params, params};

use super::{ASSESSMENT_COLS, Assessment, assessment_row, default_term, terms};
use crate::Result;

/// How long before it is due next term's work shows, and how long after its term old work does.
const AHEAD: u64 = 14;
const BEHIND: u64 = 60;

fn read(conn: &Connection, which: &str, params: impl Params) -> Result<Vec<Assessment>> {
    let cols: Vec<_> = (ASSESSMENT_COLS.split(", "))
        .map(|c| format!("a.{c}"))
        .collect();
    let mut st = conn.prepare(&format!(
        "SELECT {} FROM assessments a JOIN courses c ON c.id = a.course_id
         LEFT JOIN terms t ON t.id = c.term_id WHERE {which} ORDER BY a.due, a.id",
        cols.join(", ")
    ))?;
    Ok(st
        .query_map(params, assessment_row)?
        .collect::<rusqlite::Result<_>>()?)
}

/// The term's assessments and the deadlines of every project not archived, which belong to no term.
pub fn term_assessments(conn: &Connection, term_id: i64) -> Result<Vec<Assessment>> {
    let which = "c.term_id = ?1 OR (c.term_id IS NULL AND c.archived = 0)";
    read(conn, which, [term_id])
}

/// `term_assessments`, and while the term is the current one also pending work of the others: what is
/// due in the next two weeks, and an ended term's extensions, resits and late work, up to 60 days
/// after it was due or that term ended.
pub fn to_do(conn: &Connection, term_id: i64, now: NaiveDateTime) -> Result<Vec<Assessment>> {
    let mut out = term_assessments(conn, term_id)?;
    if default_term(&terms(conn)?, now.date()) != Some(term_id) {
        return Ok(out);
    }
    let day = |d: Option<chrono::NaiveDate>| d.map_or_default(|d| d.format("%Y-%m-%d").to_string());
    let today = now.date();
    out.extend(read(
        conn,
        "c.term_id <> ?1 AND a.status = 'pending' AND CASE WHEN a.due >= ?2
           THEN a.due < ?3 OR t.ends < ?4
           ELSE max(coalesce(t.ends, ''), substr(a.due, 1, 10)) >= ?5 END",
        params![
            term_id,
            now.format("%Y-%m-%dT%H:%M").to_string(),
            day(today.checked_add_days(Days::new(AHEAD + 1))),
            day(Some(today)),
            day(today.checked_sub_days(Days::new(BEHIND))),
        ],
    )?);
    out.sort_by(|a, b| (&a.due, a.id).cmp(&(&b.due, b.id)));
    Ok(out)
}
