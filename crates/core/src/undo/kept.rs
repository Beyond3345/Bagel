//! Recently removed: what was removed on this computer can be put back for 30 days, after the few
//! seconds of Undo and after a lock. Each removal is one entry with all that went with it.

use std::path::PathBuf;

use rusqlite::{Connection, params};
use serde_json::{Map, Value as Json, json};

use super::{Changed, Undo, tables};
use crate::files::Trashed;
use crate::sync::rows::{from_json, name_of, parents, to_json};
use crate::{Error, Result};

const DAYS: i64 = 30;

/// Something removed here.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Kept {
    pub id: i64,
    /// "Step removed"
    pub what: String,
    /// "COMP1080 · Quiz 1 · Read the brief"
    pub name: String,
    pub at: String,
}

/// Keeps what a recorded action removed; nothing when it only changed something. `what` says what
/// was done.
pub fn keep(conn: &Connection, what: &str, undo: &Undo) -> Result<Option<i64>> {
    forget_old(conn)?;
    let Some(top) = undo.top(conn)? else {
        return Ok(None);
    };
    let name = name_of(conn, top.table, &top.old)?;
    let at = chrono::Local::now().format("%Y-%m-%dT%H:%M").to_string();
    conn.execute(
        "INSERT INTO recently_removed (what, name, at, data) VALUES (?1, ?2, ?3, ?4)",
        params![what, name, at, undo.to_text()],
    )?;
    Ok(Some(conn.last_insert_rowid()))
}

/// Older entries go for good, with the files in them.
pub(crate) fn forget_old(conn: &Connection) -> Result<()> {
    let since = chrono::Local::now() - chrono::Duration::days(DAYS);
    conn.execute(
        "DELETE FROM recently_removed WHERE at < ?1",
        [since.format("%Y-%m-%dT%H:%M").to_string()],
    )?;
    Ok(())
}

/// What was removed here in the last 30 days, newest first.
pub fn kept(conn: &Connection) -> Result<Vec<Kept>> {
    let mut st =
        conn.prepare("SELECT id, what, name, at FROM recently_removed ORDER BY id DESC")?;
    Ok(st
        .query_map([], |r| {
            Ok(Kept {
                id: r.get(0)?,
                what: r.get(1)?,
                name: r.get(2)?,
                at: r.get(3)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?)
}

/// Puts an entry back and takes it off the list. Returns a note when a file stays in the Trash.
pub fn put_back(conn: &Connection, id: i64) -> Result<Option<String>> {
    let text: String = conn.query_row(
        "SELECT data FROM recently_removed WHERE id = ?1",
        [id],
        |r| r.get(0),
    )?;
    let undo = Undo::from_text(&text)
        .ok_or_else(|| Error::Rule("This entry can't be read any more.".into()))?;
    let note = undo.run(conn)?;
    conn.execute("DELETE FROM recently_removed WHERE id = ?1", [id])?;
    Ok(note)
}

impl Undo {
    /// The removed row that the others went with.
    fn top(&self, conn: &Connection) -> Result<Option<&Changed>> {
        let gone = || self.rows.iter().filter(|c| c.new.is_none());
        for c in gone() {
            let mut with = false;
            for (col, parent, _) in parents(conn, c.table)? {
                let id = c.old.get(&col).map(from_json);
                with |= gone().any(|p| p.table == parent && Some(&p.id) == id.as_ref());
            }
            if !with {
                return Ok(Some(c));
            }
        }
        Ok(None)
    }

    fn to_text(&self) -> String {
        let rows: Vec<Json> = (self.rows.iter())
            .map(|c| json!([c.table, to_json(c.id.clone()), c.old, c.new]))
            .collect();
        let files: Vec<Json> = (self.files.iter())
            .map(|f| json!([f.from.to_string_lossy(), f.now.to_string_lossy()]))
            .collect();
        json!({ "rows": rows, "files": files, "homes": self.homes }).to_string()
    }

    fn from_text(text: &str) -> Option<Self> {
        type Row = (String, Json, Map<String, Json>, Option<Map<String, Json>>);
        let mut all: Json = serde_json::from_str(text).ok()?;
        let rows: Vec<Row> = serde_json::from_value(all["rows"].take()).ok()?;
        let files: Vec<(PathBuf, PathBuf)> = serde_json::from_value(all["files"].take()).ok()?;
        Some(Self {
            rows: rows
                .into_iter()
                .map(|(t, id, old, new)| {
                    let (table, key) = tables().find(|(x, _)| *x == t)?;
                    let id = from_json(&id);
                    Some(Changed {
                        table,
                        key,
                        id,
                        old,
                        new,
                    })
                })
                .collect::<Option<_>>()?,
            files: files
                .into_iter()
                .map(|(from, now)| Trashed { from, now })
                .collect(),
            // entries of an older Bagel have none
            homes: serde_json::from_value(all["homes"].take()).unwrap_or_default(),
        })
    }
}
