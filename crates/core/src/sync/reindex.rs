//! Search text for rows sync wrote: the same words each module indexes itself.

use std::collections::{BTreeSet, HashSet};

use rusqlite::types::Value;
use rusqlite::{Connection, OptionalExtension};
use serde_json::Value as Json;

use super::capture::{from_json, read_row};
use crate::links::Owner;
use crate::{Result, cv, library};

/// Search text for a row another device changed (the same words each module indexes), and for the
/// Library items found by its name.
pub(crate) fn reindex(conn: &Connection, t: &str, id: &Value) -> Result<()> {
    own(conn, t, id)?;
    items(conn, t, id)?
        .into_iter()
        .try_for_each(|i| item(conn, i))
}

/// The same for many rows, each Library item once: with a course come all its references.
pub(super) fn reindex_all(conn: &Connection, rows: &HashSet<(String, Json)>) -> Result<()> {
    let mut found = BTreeSet::new();
    for (t, id) in rows {
        let id = from_json(id);
        own(conn, t, &id)?;
        found.extend(items(conn, t, &id)?);
    }
    found.into_iter().try_for_each(|i| item(conn, i))
}

/// The Library items whose text holds something of this row.
fn items(conn: &Connection, t: &str, id: &Value) -> Result<Vec<i64>> {
    let Value::Integer(row) = *id else {
        return Ok(Vec::new());
    };
    match t {
        "library_items" => Ok(vec![row]),
        "library_uses" => Ok(conn
            .prepare_cached("SELECT item_id FROM library_uses WHERE id = ?1")?
            .query_map([row], |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?),
        "courses" => library::users(conn, Owner::Course(row)),
        "assessments" => library::users(conn, Owner::Assessment(row)),
        _ => Ok(Vec::new()),
    }
}

fn item(conn: &Connection, id: i64) -> Result<()> {
    let there: bool = conn
        .prepare_cached("SELECT EXISTS (SELECT 1 FROM library_items WHERE id = ?1)")?
        .query_row([id], |r| r.get(0))?;
    if there {
        return library::reindex(conn, id);
    }
    crate::search::remove(conn, "library", id)
}

fn own(conn: &Connection, t: &str, id: &Value) -> Result<()> {
    let (area, sql) = match t {
        "courses" => (
            "course",
            // a project's code is its name
            "SELECT CASE WHEN term_id IS NULL THEN name ELSE code || ' ' || name END FROM courses WHERE id = ?1",
        ),
        "assessments" => (
            "assessment",
            "SELECT concat_ws(' ', title, notes) FROM assessments WHERE id = ?1",
        ),
        // gone rows took their search text with them (`search::install`)
        "links" => {
            return match (id, read_row(conn, t, "id", id, &["path".into()])?) {
                (Value::Integer(i), Some(_)) => crate::links::reindex(conn, *i),
                _ => Ok(()),
            };
        }
        "cv_skills" => ("cv_skill", "SELECT name FROM cv_skills WHERE id = ?1"),
        "people" => (
            "person",
            "SELECT concat_ws(' ', name, role, organisation, email) FROM people WHERE id = ?1",
        ),
        "letters" => {
            return match id {
                Value::Integer(i) => cv::reindex_letters(conn, "l.id", *i),
                _ => Ok(()),
            };
        }
        "applications" => (
            "application",
            "SELECT concat_ws(' ', title, organisation) FROM applications WHERE id = ?1",
        ),
        "cv_entries" => (
            "cv_entry",
            "SELECT concat_ws(' ', title, place, bullets) FROM cv_entries WHERE id = ?1",
        ),
        _ => return Ok(()),
    };
    let Value::Integer(row) = id else {
        return Ok(());
    };
    let text: Option<Option<String>> = conn.query_row(sql, [row], |r| r.get(0)).optional()?;
    if let Some(text) = text {
        crate::search::index(conn, area, *row, text.as_deref().unwrap_or(""))?;
        return if t == "people" {
            // a letter is found by its referee's name
            cv::reindex_letters(conn, "l.referee_id", *row)
        } else {
            Ok(())
        };
    }
    crate::search::remove(conn, area, *row)
}
