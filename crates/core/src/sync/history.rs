//! What sync changed that the user may want to see: conflicts, and rows another device removed
//! (kept 30 days for Restore).

use rusqlite::types::Value;
use rusqlite::{Connection, params};
use serde_json::{Map, Value as Json};

use super::reindex::reindex;
use super::{apply, capture};
use crate::{Error, Result};

/// A conflict as listed for the user.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Listed {
    pub table: String,
    pub column: String,
    pub kept: String,
    pub replaced: String,
    pub at: String,
}

/// Conflicts listed for the user, newest first.
pub fn conflicts(conn: &Connection) -> Result<Vec<Listed>> {
    let mut st = conn.prepare(
        "SELECT tbl, col, kept, lost, at FROM sync_conflicts ORDER BY id DESC LIMIT 200",
    )?;
    Ok(st
        .query_map([], |r| {
            Ok(Listed {
                table: r.get(0)?,
                column: r.get(1)?,
                kept: r.get::<_, Option<String>>(2)?.unwrap_or_default(),
                replaced: r.get::<_, Option<String>>(3)?.unwrap_or_default(),
                at: r.get(4)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?)
}

pub fn clear_conflicts(conn: &Connection) -> Result<()> {
    conn.execute("DELETE FROM sync_conflicts", [])?;
    Ok(())
}

/// Rows another device removed more than 30 days ago go for good, with the files in them.
pub(crate) fn forget_old_removals(conn: &Connection) -> Result<()> {
    conn.execute(
        "DELETE FROM sync_removed WHERE at < ?1",
        [(chrono::Local::now() - chrono::Duration::days(30))
            .format("%Y-%m-%dT%H:%M")
            .to_string()],
    )?;
    Ok(())
}

/// Rows another device removed in the last 30 days: (id, table, its name, when). Grade bands go
/// and come with their grading system, never one by one.
pub fn removed(conn: &Connection) -> Result<Vec<(i64, String, String, String)>> {
    let mut st = conn.prepare(
        "SELECT id, tbl, data, at FROM sync_removed WHERE tbl <> 'grade_bands' ORDER BY id DESC",
    )?;
    Ok(st
        .query_map([], |r| {
            let data: String = r.get(2)?;
            Ok((r.get(0)?, r.get(1)?, label(&data), r.get(3)?))
        })?
        .collect::<rusqlite::Result<_>>()?)
}

/// The row's own name, for the list: its title, name, code, text or label field.
fn label(data: &str) -> String {
    let v: Map<String, Json> = serde_json::from_str(data).unwrap_or_default();
    ["title", "name", "code", "text", "label"]
        .iter()
        .find_map(|k| v.get(*k).and_then(Json::as_str))
        .unwrap_or_default()
        .to_owned()
}

/// Restore: puts a removed row back under its own id, so what belonged to it can follow. The
/// next flush says it was brought back, which beats the deletion on every device.
pub fn restore(conn: &Connection, removed_id: i64) -> Result<()> {
    let (t, id, data): (String, Value, String) = conn.query_row(
        "SELECT tbl, row_id, data FROM sync_removed WHERE id = ?1",
        [removed_id],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
    )?;
    let Some(&(t, pk)) = capture::TABLES.iter().find(|(x, _)| *x == t) else {
        return Ok(());
    };
    let known = capture::columns(conn, t)?;
    let mut set: Map<String, Json> = serde_json::from_str(&data).unwrap_or_default();
    set.retain(|c, _| c != pk && known.contains(c));
    let tx = conn.unchecked_transaction()?;
    // already back (restored on another computer, or added again under the same name)?
    if capture::read_row(&tx, t, pk, &id, &known)?.is_none() {
        for (col, parent, optional) in apply::parents(&tx, t)? {
            let Some(v) = set.get_mut(&col).filter(|v| !v.is_null()) else {
                continue;
            };
            if capture::read_row(&tx, &parent, "id", &capture::from_json(v), &["id".into()])?
                .is_some()
            {
                continue;
            }
            if !optional {
                return Err(Error::Rule(
                    "This can't be restored on its own: what it belonged to is gone too. Restore that first.".into(),
                ));
            }
            *v = Json::Null;
        }
        apply::insert(&tx, t, pk, &id, &set).map_err(|e| {
            if apply::broke(&e, "UNIQUE") {
                Error::Rule(
                    "Something else has this name now. Rename that first, then restore this."
                        .into(),
                )
            } else {
                e
            }
        })?;
        reindex(&tx, t, &id)?;
    }
    tx.execute(
        "DELETE FROM sync_removed WHERE tbl = ?1 AND row_id = ?2",
        params![t, id],
    )?;
    tx.commit()?;
    Ok(())
}
