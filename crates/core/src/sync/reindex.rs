//! Search text for rows sync wrote: the same words each module indexes itself.

use rusqlite::types::Value;
use rusqlite::{Connection, OptionalExtension, params};

use super::capture::read_row;
use crate::links::Owner;
use crate::{Result, cv, library};

/// Search text for a row another device changed (the same words each module indexes).
pub(crate) fn reindex(conn: &Connection, t: &str, id: &Value) -> Result<()> {
    let (area, sql) = match t {
        "courses" => (
            "course",
            "SELECT code || ' ' || name FROM courses WHERE id = ?1",
        ),
        "assessments" => ("assessment", "SELECT title FROM assessments WHERE id = ?1"),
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
        "library_items" | "library_uses" => {
            let item = if t == "library_items" {
                Some(id.clone())
            } else {
                conn.query_row(
                    "SELECT item_id FROM library_uses WHERE id = ?1",
                    [id],
                    |r| r.get::<_, Value>(0),
                )
                .optional()?
            };
            if let Some(Value::Integer(i)) = item {
                if read_row(
                    conn,
                    "library_items",
                    "id",
                    &Value::Integer(i),
                    &["title".into()],
                )?
                .is_some()
                {
                    return crate::library::reindex(conn, i);
                }
                conn.execute(
                    "DELETE FROM search_index WHERE area = 'library' AND row_id = ?1",
                    [i],
                )?;
            }
            return Ok(());
        }
        _ => return Ok(()),
    };
    let Value::Integer(row) = id else {
        return Ok(());
    };
    let text: Option<Option<String>> = conn.query_row(sql, [row], |r| r.get(0)).optional()?;
    if let Some(text) = text {
        crate::search::index(conn, area, *row, text.as_deref().unwrap_or(""))?;
        // what is also found by this name
        return match t {
            "courses" => library::reindex_users(conn, Owner::Course(*row)),
            "assessments" => library::reindex_users(conn, Owner::Assessment(*row)),
            "people" => cv::reindex_letters(conn, "l.referee_id", *row),
            _ => Ok(()),
        };
    }
    conn.execute(
        "DELETE FROM search_index WHERE area = ?1 AND row_id = ?2",
        params![area, row],
    )?;
    Ok(())
}
