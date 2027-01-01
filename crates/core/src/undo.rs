//! Undo for one action: what it changed, noted while it ran, and put back on request.
//! TEMP triggers note every row the action deletes or changes, also those a foreign key takes
//! along (a course's links, a record's files), so no remove function has to know about Undo.
//! Rows come back under their own ids, which sync sends as brought back (`sync::capture`).

use std::fmt::Write as _;

use rusqlite::types::Value;
use rusqlite::{Connection, params};
use serde_json::{Map, Value as Json};

use crate::files::Trashed;
use crate::sync::rows::{TABLES, broke, columns, insert, read_row, reindex, to_json, update};
use crate::{Error, Result, links};

/// What an action changed, in the order it did.
#[derive(Debug, Default)]
pub struct Undo {
    rows: Vec<Changed>,
    files: Vec<Trashed>,
    /// The folders the courses had then.
    homes: Vec<links::Home>,
}

#[derive(Debug)]
struct Changed {
    table: &'static str,
    key: &'static str,
    id: Value,
    /// The fields as they were: all of a deleted row's, the changed ones of another's.
    old: Map<String, Json>,
    /// What the changed fields became; `None` for a deleted row.
    new: Option<Map<String, Json>>,
}

/// The synced tables, and the one of this device's own that goes with a link.
fn tables() -> impl Iterator<Item = (&'static str, &'static str)> {
    TABLES.into_iter().chain([("link_local_paths", "link_id")])
}

/// Runs `action` and notes what it changes. When it fails there is nothing to undo.
pub fn record<T>(conn: &Connection, action: impl FnOnce() -> Result<T>) -> Result<(T, Undo)> {
    start(conn).inspect_err(|_| stop(conn))?;
    let homes = links::homes(conn).unwrap_or_default();
    let done = action();
    let undo = read(conn).map(|u| Undo { homes, ..u });
    stop(conn);
    // the action is done: failing to note it only means no Undo
    Ok((done?, undo.unwrap_or_default()))
}

fn start(conn: &Connection) -> Result<()> {
    stop(conn);
    let mut sql = String::from(
        "CREATE TEMP TABLE undo_log (n INTEGER PRIMARY KEY, op TEXT, tbl TEXT, id, col TEXT, old, new);\n",
    );
    for (t, pk) in tables() {
        let cols: Vec<String> = columns(conn, t)?.into_iter().filter(|c| c != pk).collect();
        let (mut del, mut upd) = (Vec::new(), String::new());
        for c in &cols {
            del.push(format!("('-', '{t}', OLD.{pk}, '{c}', OLD.\"{c}\", NULL)"));
            let _ = write!(
                upd,
                "INSERT INTO undo_log (op, tbl, id, col, old, new)
                   SELECT '=', '{t}', OLD.{pk}, '{c}', OLD.\"{c}\", NEW.\"{c}\"
                   WHERE OLD.\"{c}\" IS NOT NEW.\"{c}\";\n"
            );
        }
        let _ = write!(
            sql,
            "CREATE TEMP TRIGGER undo_d_{t} AFTER DELETE ON main.{t} BEGIN
               INSERT INTO undo_log (op, tbl, id, col, old, new) VALUES {}; END;
             CREATE TEMP TRIGGER undo_u_{t} AFTER UPDATE ON main.{t} BEGIN {upd} END;\n",
            del.join(", ")
        );
    }
    // a note about an assessment is never deleted, only set to "0" (`courses::final_grade`);
    // where this device has a file isn't one: left there without its item it means nothing
    sql += "CREATE TEMP TRIGGER undo_i_settings AFTER INSERT ON main.settings
              WHEN NEW.key NOT LIKE 'links.%' BEGIN
              INSERT INTO undo_log (op, tbl, id, col, old, new)
                VALUES ('=', 'settings', NEW.key, 'value', '0', NEW.value); END;";
    conn.execute_batch(&sql)?;
    Ok(())
}

/// Best effort: what a failure leaves here goes with the connection, or at the next `start`.
fn stop(conn: &Connection) {
    let mut sql = String::from("DROP TRIGGER IF EXISTS temp.undo_i_settings;\n");
    for (t, _) in tables() {
        let _ = writeln!(
            sql,
            "DROP TRIGGER IF EXISTS temp.undo_d_{t}; DROP TRIGGER IF EXISTS temp.undo_u_{t};"
        );
    }
    sql += "DROP TABLE IF EXISTS temp.undo_log;";
    let _ = conn.execute_batch(&sql);
}

/// Notes a file or folder moved to the Trash. Outside `record` there is no table, and no Undo.
pub(crate) fn trashed(conn: &Connection, t: &Trashed) {
    let _ = conn.execute(
        "INSERT INTO temp.undo_log (op, old, new) VALUES ('file', ?1, ?2)",
        params![t.from.to_string_lossy(), t.now.to_string_lossy()],
    );
}

fn read(conn: &Connection) -> Result<Undo> {
    let mut undo = Undo::default();
    let mut st = conn.prepare("SELECT op, tbl, id, col, old, new FROM temp.undo_log ORDER BY n")?;
    let mut rows = st.query([])?;
    while let Some(r) = rows.next()? {
        let op: String = r.get(0)?;
        if op == "file" {
            undo.files.push(Trashed {
                from: r.get::<_, String>(4)?.into(),
                now: r.get::<_, String>(5)?.into(),
            });
            continue;
        }
        let (name, id, col): (String, Value, String) = (r.get(1)?, r.get(2)?, r.get(3)?);
        let Some((table, key)) = tables().find(|(t, _)| *t == name) else {
            continue;
        };
        let (old, new) = (to_json(r.get(4)?), to_json(r.get(5)?));
        let same = |c: &&mut Changed| {
            c.table == table
                && c.id == id
                && c.new.is_none() == (op == "-")
                && !c.old.contains_key(&col)
        };
        if let Some(c) = undo.rows.last_mut().filter(same) {
            c.old.insert(col.clone(), old);
            if let Some(set) = &mut c.new {
                set.insert(col, new);
            }
        } else {
            undo.rows.push(Changed {
                table,
                key,
                id,
                old: Map::from_iter([(col.clone(), old)]),
                new: (op != "-").then(|| Map::from_iter([(col, new)])),
            });
        }
    }
    Ok(undo)
}

impl Undo {
    pub fn is_empty(&self) -> bool {
        self.rows.is_empty() && self.files.is_empty()
    }

    /// Puts everything back, or nothing in Bagel. A row changed again since keeps that change.
    /// Files follow once their rows are back; returns a note when one stays in the Trash.
    pub fn run(&self, conn: &Connection) -> Result<Option<String>> {
        let tx = conn.unchecked_transaction()?;
        // the rows come in the order they went: a link can be back before its course
        tx.execute_batch("PRAGMA defer_foreign_keys = ON")?;
        let (mut any, mut all) = (false, true);
        for c in self.rows.iter().rev() {
            let done = c.put_back(&tx)?;
            any |= done;
            all &= done;
        }
        // a status and the note beside it go back together or not at all
        if !any || (!all && self.rows.iter().all(|c| c.new.is_some())) {
            return Err(Error::Rule(
                "This has changed since, so it can't be undone.".into(),
            ));
        }
        for c in self.rows.iter().filter(|c| c.new.is_none()) {
            reindex(&tx, c.table, &c.id)?;
        }
        if self.rows.iter().any(|c| c.table == "library_uses") {
            // the reference may have been read from the project's file again meanwhile
            crate::library::join_uses(&tx)?;
        }
        tx.commit().map_err(|e| {
            let e = Error::from(e);
            if broke(&e, "FOREIGN KEY") {
                Error::Rule(
                    "This can't be put back: what it belonged to has been removed since.".into(),
                )
            } else {
                e
            }
        })?;
        let left: Vec<String> = self
            .files
            .iter()
            .filter_map(|f| {
                let e = f.put_back().err()?;
                Some(format!(
                    "Put back, but {} is still in the Trash ({e}). Move it back from there.",
                    f.from.display()
                ))
            })
            .collect();
        // what is back may be in a folder that got another name meanwhile. It is back either way
        let _ = links::follow_since(conn, &self.homes);
        Ok((!left.is_empty()).then(|| left.join(" ")))
    }
}

impl Changed {
    /// Returns whether it did: not when the row is back already, or was changed again.
    fn put_back(&self, conn: &Connection) -> Result<bool> {
        let cols: Vec<String> = self.old.keys().cloned().collect();
        let here = read_row(conn, self.table, self.key, &self.id, &cols)?;
        match &self.new {
            None if here.is_some() => Ok(false),
            None => {
                insert(conn, self.table, self.key, &self.id, &self.old).map_err(|e| {
                    if broke(&e, "UNIQUE") {
                        Error::Rule(
                            "This can't be put back: something else has its name now. Rename that first."
                                .into(),
                        )
                    } else {
                        e
                    }
                })?;
                Ok(true)
            }
            Some(_) if here != self.new => Ok(false),
            Some(_) => {
                update(conn, self.table, self.key, &self.id, &self.old)?;
                Ok(true)
            }
        }
    }
}

mod kept;
pub(crate) use kept::forget_old;
pub use kept::{Kept, keep, kept, put_back};

#[cfg(test)]
mod tests;
