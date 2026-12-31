//! What to call a course where those of several terms stand side by side.

use std::collections::HashMap;

use rusqlite::Connection;

use crate::Result;

/// Every course and project by its short name. A code taken in two terms gets the term too:
/// "MATH1010 · Year 2 Semester 1".
pub fn names(conn: &Connection) -> Result<HashMap<i64, String>> {
    let mut st = conn.prepare(
        "SELECT c.id, coalesce(c.code || ' · ' || t.year || ' ' || t.name, c.name),
           CASE WHEN t.id IS NULL THEN c.name ELSE c.code END,
           (SELECT count(*) FROM courses o WHERE o.code = c.code AND o.term_id IS NOT NULL)
         FROM courses c LEFT JOIN terms t ON t.id = c.term_id",
    )?;
    let rows = st.query_map([], |r| {
        let twice = r.get::<_, i64>(3)? > 1;
        Ok((r.get(0)?, r.get(if twice { 1 } else { 2 })?))
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}
