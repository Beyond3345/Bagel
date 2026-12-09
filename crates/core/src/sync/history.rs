//! What sync changed that the user may want to see: conflicts, and rows another device removed
//! (kept 30 days for Restore).

use rusqlite::Connection;
use serde_json::{Map, Value as Json};

use super::capture;
use crate::{Error, Result};

/// A conflict as listed for the user.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Listed {
    pub table: String,
    pub row: i64,
    pub column: String,
    pub kept: String,
    pub replaced: String,
    pub at: String,
}

/// Conflicts listed for the user, newest first.
pub fn conflicts(conn: &Connection) -> Result<Vec<Listed>> {
    let mut st = conn.prepare(
        "SELECT tbl, row_id, col, kept, lost, at FROM sync_conflicts ORDER BY id DESC LIMIT 200",
    )?;
    Ok(st
        .query_map([], |r| {
            Ok(Listed {
                table: r.get(0)?,
                row: r.get(1)?,
                column: r.get(2)?,
                kept: r.get::<_, Option<String>>(3)?.unwrap_or_default(),
                replaced: r.get::<_, Option<String>>(4)?.unwrap_or_default(),
                at: r.get(5)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?)
}

pub fn clear_conflicts(conn: &Connection) -> Result<()> {
    conn.execute("DELETE FROM sync_conflicts", [])?;
    Ok(())
}

/// Rows another device removed in the last 30 days: (id, table, its name, when).
pub fn removed(conn: &Connection) -> Result<Vec<(i64, String, String, String)>> {
    conn.execute(
        "DELETE FROM sync_removed WHERE at < ?1",
        [(chrono::Local::now() - chrono::Duration::days(30))
            .format("%Y-%m-%dT%H:%M")
            .to_string()],
    )?;
    let mut st = conn.prepare("SELECT id, tbl, data, at FROM sync_removed ORDER BY id DESC")?;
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

/// Restore: puts a removed row back as a new row (a new id, since every device keeps the old id
/// deleted), which syncs out like any local change.
pub fn restore(conn: &Connection, removed_id: i64) -> Result<()> {
    let (t, row_id, data): (String, rusqlite::types::Value, String) = conn.query_row(
        "SELECT tbl, row_id, data FROM sync_removed WHERE id = ?1",
        [removed_id],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
    )?;
    let Some(&(_, pk)) = capture::TABLES.iter().find(|(x, _)| *x == t) else {
        return Ok(());
    };
    let set: Map<String, Json> = serde_json::from_str(&data).unwrap_or_default();
    let cols: Vec<&String> = set.keys().filter(|c| *c != pk).collect();
    let names: String = cols
        .iter()
        .map(|c| format!(", \"{c}\""))
        .collect::<Vec<_>>()
        .concat();
    let marks: String = (2..cols.len() + 2)
        .map(|i| format!(", ?{i}"))
        .collect::<Vec<_>>()
        .concat();
    let key = match row_id {
        rusqlite::types::Value::Integer(_) => rusqlite::types::Value::Integer(crate::db::new_id()),
        other => other,
    };
    let mut vals = vec![key];
    vals.extend(cols.iter().map(|c| capture::from_json(&set[*c])));
    let tx = conn.unchecked_transaction()?;
    tx.execute(&format!("INSERT INTO main.{t} ({pk}{names}) VALUES (?1{marks})"), rusqlite::params_from_iter(vals)).map_err(|_| {
        Error::Rule("This can't be restored on its own: what it belonged to is gone too. Restore that first.".into())
    })?;
    tx.execute("DELETE FROM sync_removed WHERE id = ?1", [removed_id])?;
    tx.commit()?;
    Ok(())
}
