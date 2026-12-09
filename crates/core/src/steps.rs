//! Steps: a plain checklist on an assessment. No sub-steps, dates or assignees.

use rusqlite::{Connection, params};

use crate::{Error, Result};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Step {
    pub id: i64,
    pub text: String,
    pub done: bool,
}

pub fn steps(conn: &Connection, assessment_id: i64) -> Result<Vec<Step>> {
    let mut st = conn.prepare(
        "SELECT id, text, done FROM steps WHERE assessment_id = ?1 ORDER BY position, id",
    )?;
    Ok(st
        .query_map([assessment_id], |r| {
            Ok(Step {
                id: r.get(0)?,
                text: r.get(1)?,
                done: r.get(2)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?)
}

pub fn add_step(conn: &Connection, assessment_id: i64, text: &str) -> Result<i64> {
    let text = text.trim();
    if text.is_empty() {
        return Err(Error::Rule("Type the step first, then add it.".into()));
    }
    let new_id = crate::db::new_id();
    conn.execute(
        "INSERT INTO steps (id, assessment_id, text, position)
         VALUES (?3, ?1, ?2, (SELECT coalesce(max(position), 0) + 1 FROM steps WHERE assessment_id = ?1))",
        params![assessment_id, text, new_id],
    )?;
    Ok(new_id)
}

pub fn set_done(conn: &Connection, id: i64, done: bool) -> Result<()> {
    conn.execute(
        "UPDATE steps SET done = ?2 WHERE id = ?1",
        params![id, done],
    )?;
    Ok(())
}

pub fn remove_step(conn: &Connection, id: i64) -> Result<()> {
    conn.execute("DELETE FROM steps WHERE id = ?1", [id])?;
    Ok(())
}
