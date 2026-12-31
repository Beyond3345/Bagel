//! What sync changed that the user may want to see: conflicts, and rows another device removed
//! (kept 30 days for Restore).

use rusqlite::types::Value;
use rusqlite::{Connection, params};
use serde_json::{Map, Value as Json};

use super::reindex::reindex;
use super::{Conflict, apply, capture};
use crate::{Error, Result};

/// Two files with one name, linked to the same course or assessment on two computers before they
/// synced: the drive keeps both and renames one, and both links open the other.
pub(super) fn same_file(conn: &Connection, ops: &[capture::Op]) -> Result<Vec<Conflict>> {
    let mut out: Vec<Conflict> = Vec::new();
    for op in ops {
        let path = op.set.as_ref().filter(|_| op.t == "links");
        let Some(path) = path.and_then(|s| s.get("path")).and_then(Json::as_str) else {
            continue;
        };
        let mut st = conn.prepare(
            "SELECT o.path FROM links l JOIN links o ON o.id <> l.id AND o.kind = 'file'
                AND o.course_id IS l.course_id AND o.assessment_id IS l.assessment_id
              WHERE l.id = ?1 AND l.kind = 'file' AND l.path = ?2 AND l.application_id IS NULL",
        )?;
        let others: Vec<String> = st
            .query_map(params![capture::from_json(&op.id), path], |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        let twin = others
            .iter()
            .any(|o| o.to_lowercase() == path.to_lowercase());
        if twin && !out.iter().any(|c| c.kept == path) {
            out.push(apply::conflict(
                "links",
                &op.id,
                "path",
                path.into(),
                path.into(),
            ));
        }
    }
    Ok(out)
}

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

impl Listed {
    /// The name of a file that was linked on two computers (see `same_file`), where there aren't
    /// two values to choose between.
    pub fn same_file(&self) -> Option<&str> {
        (self.table == "links" && self.column == "path" && self.kept == self.replaced)
            .then(|| crate::links::file_name(self.kept.trim_matches('"')))
    }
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

/// Under this name a removed link's saved row has the path it had on this device alone.
const HERE: &str = "here";

/// Notes that path before the link goes, and it with it.
pub(super) fn keep_place(
    conn: &Connection,
    t: &str,
    id: &Value,
    row: &mut Map<String, Json>,
) -> Result<()> {
    if t == "links" {
        let mut st = conn.prepare("SELECT path FROM link_local_paths WHERE link_id = ?1")?;
        for path in st.query_map([id], |r| r.get::<_, String>(0))? {
            row.insert(HERE.into(), path?.into());
        }
    }
    Ok(())
}

/// Gives it back to a link that is back.
pub(super) fn put_place(
    conn: &Connection,
    t: &str,
    id: &Value,
    saved: Option<&Map<String, Json>>,
) -> Result<()> {
    let path = saved.and_then(|row| row.get(HERE)).and_then(Json::as_str);
    if t == "links"
        && let Some(path) = path
    {
        conn.execute(
            "INSERT OR IGNORE INTO link_local_paths (link_id, path) VALUES (?1, ?2)",
            params![id, path],
        )?;
    }
    Ok(())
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
    let saved: Map<String, Json> = serde_json::from_str(&data).unwrap_or_default();
    let mut set = saved.clone();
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
        put_place(&tx, t, &id, Some(&saved))?;
        reindex(&tx, t, &id)?;
    }
    tx.execute(
        "DELETE FROM sync_removed WHERE tbl = ?1 AND row_id = ?2",
        params![t, id],
    )?;
    tx.commit()?;
    Ok(())
}
