//! Recording local changes: TEMP triggers, generated from the live schema when the database
//! opens, note `(table, key, column)` in `sync_dirty`; `flush` turns them into stamped
//! operations. No write function elsewhere changes. While a peer's batch is applied, a row in
//! `temp.sync_off` silences the triggers.

use std::fmt::Write as _;

use rusqlite::types::Value;
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value as Json};

use super::hlc;
use crate::Result;

/// Synced tables and their key column. `classes`, `study` and the one-row tables sync like any
/// other row; `search_index` never syncs (rebuilt after applying).
pub(crate) const TABLES: [(&str, &str); 21] = [
    ("terms", "id"),
    ("courses", "id"),
    ("assessments", "id"),
    ("steps", "id"),
    ("links", "id"),
    ("library_items", "id"),
    ("library_uses", "id"),
    ("people", "id"),
    ("letters", "id"),
    ("cv_profile", "id"),
    ("cv_contacts", "id"),
    ("cv_sections", "id"),
    ("cv_entries", "id"),
    ("cv_skills", "id"),
    ("applications", "id"),
    ("application_items", "id"),
    ("attachments", "id"),
    ("study", "id"),
    ("grade_bands", "grade"),
    ("classes", "id"),
    ("settings", "key"),
];

/// Settings that stay on this device (docs/sync-plan.md 4c): the look, backups, this device's
/// University folder and whether it organises, sync's own state, and per-file read stamps.
pub(crate) fn local_setting(key: &str) -> bool {
    ["ui.", "backup.", "links.", "sync.", "bib_read.", "update."]
        .iter()
        .any(|p| key.starts_with(p))
        || key == "files.organise"
}

const LOCAL_SQL: &str = "({k} LIKE 'ui.%' OR {k} LIKE 'backup.%' OR {k} LIKE 'links.%' OR {k} LIKE 'sync.%' \
     OR {k} LIKE 'bib_read.%' OR {k} LIKE 'update.%' OR {k} = 'files.organise')";

/// One change: a row's fields set, or the row deleted. `id` is a number, or text for `settings`
/// and `grade_bands`. Blob values travel as `{"b64": …}` (the vault turns them into blob files).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Op {
    pub h: String,
    pub t: String,
    pub id: Json,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub set: Option<Map<String, Json>>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub del: bool,
    /// The stamp each field had here before this change: the other side lists a conflict only
    /// when its own stamp is one this device hadn't seen.
    #[serde(default, skip_serializing_if = "Map::is_empty")]
    pub was: Map<String, Json>,
}

pub(crate) fn columns(conn: &Connection, table: &str) -> Result<Vec<String>> {
    let mut st = conn.prepare("SELECT name FROM pragma_table_info(?1)")?;
    Ok(st
        .query_map([table], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?)
}

/// Creates the TEMP triggers (once per connection; they vanish when it closes).
pub fn install(conn: &Connection) -> Result<()> {
    let mut sql = String::from("CREATE TEMP TABLE IF NOT EXISTS sync_off (x);\n");
    for (t, pk) in TABLES {
        let on = "NOT EXISTS (SELECT 1 FROM sync_off)";
        let (new_ok, old_ok) = if t == "settings" {
            (
                format!("{on} AND NOT {}", LOCAL_SQL.replace("{k}", "NEW.key")),
                format!("{on} AND NOT {}", LOCAL_SQL.replace("{k}", "OLD.key")),
            )
        } else {
            (on.to_string(), on.to_string())
        };
        let mut upd = String::new();
        for c in columns(conn, t)?.iter().filter(|c| *c != pk) {
            let _ = writeln!(
                upd,
                "INSERT OR IGNORE INTO sync_dirty SELECT '{t}', NEW.{pk}, '{c}' WHERE OLD.\"{c}\" IS NOT NEW.\"{c}\";"
            );
        }
        let _ = write!(
            sql,
            "CREATE TEMP TRIGGER IF NOT EXISTS sync_i_{t} AFTER INSERT ON main.{t} WHEN {new_ok} BEGIN
               INSERT OR IGNORE INTO sync_dirty VALUES ('{t}', NEW.{pk}, '*'); END;
             CREATE TEMP TRIGGER IF NOT EXISTS sync_u_{t} AFTER UPDATE ON main.{t} WHEN {new_ok} BEGIN
               {upd} END;
             CREATE TEMP TRIGGER IF NOT EXISTS sync_d_{t} AFTER DELETE ON main.{t} WHEN {old_ok} BEGIN
               INSERT OR IGNORE INTO sync_dirty VALUES ('{t}', OLD.{pk}, '-'); END;\n"
        );
    }
    conn.execute_batch(&sql)?;
    Ok(())
}

pub(crate) fn to_json(v: Value) -> Json {
    use base64::Engine as _;
    match v {
        Value::Null => Json::Null,
        Value::Integer(i) => Json::from(i),
        Value::Real(f) => Json::from(f),
        Value::Text(s) => Json::from(s),
        Value::Blob(b) => {
            serde_json::json!({ "b64": base64::engine::general_purpose::STANDARD.encode(b) })
        }
    }
}

pub(crate) fn from_json(v: &Json) -> Value {
    use base64::Engine as _;
    match v {
        Json::Null | Json::Array(_) => Value::Null,
        Json::Bool(b) => Value::Integer(i64::from(*b)),
        Json::Number(n) => n
            .as_i64()
            .map_or_else(|| Value::Real(n.as_f64().unwrap_or(0.0)), Value::Integer),
        Json::String(s) => Value::Text(s.clone()),
        Json::Object(o) => o
            .get("b64")
            .and_then(Json::as_str)
            .and_then(|s| base64::engine::general_purpose::STANDARD.decode(s).ok())
            .map_or(Value::Null, Value::Blob),
    }
}

/// A row's fields (all, or the named ones) as JSON, or `None` when the row is gone.
pub(crate) fn read_row(
    conn: &Connection,
    t: &str,
    pk: &str,
    id: &Value,
    cols: &[String],
) -> Result<Option<Map<String, Json>>> {
    let list = cols
        .iter()
        .map(|c| format!("\"{c}\""))
        .collect::<Vec<_>>()
        .join(", ");
    let mut st = conn.prepare(&format!("SELECT {list} FROM main.{t} WHERE {pk} = ?1"))?;
    let mut rows = st.query([id])?;
    let Some(r) = rows.next()? else {
        return Ok(None);
    };
    let mut out = Map::new();
    for (i, c) in cols.iter().enumerate() {
        out.insert(c.clone(), to_json(r.get::<_, Value>(i)?));
    }
    Ok(Some(out))
}

pub(crate) fn key_json(v: &Value) -> Json {
    to_json(v.clone())
}

/// Turns what changed since the last flush into stamped operations and records each field's
/// stamp in `sync_fields`. Several edits of one field before a flush leave one value: its last.
pub fn flush(conn: &Connection, device: &str, now_ms: u64) -> Result<Vec<Op>> {
    let tx = conn.unchecked_transaction()?;
    let dirty: Vec<(String, Value, String)> = {
        let mut st = tx.prepare("SELECT tbl, id, col FROM sync_dirty ORDER BY tbl, id")?;
        st.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
            .collect::<rusqlite::Result<_>>()?
    };
    let mut last = super::state(&tx, super::HLC)?.unwrap_or_default();
    let mut ops = Vec::new();
    let mut i = 0;
    while i < dirty.len() {
        let (t, id) = (&dirty[i].0, &dirty[i].1);
        let mut cols: Vec<&str> = Vec::new();
        while i < dirty.len() && dirty[i].0 == *t && dirty[i].1 == *id {
            cols.push(&dirty[i].2);
            i += 1;
        }
        let Some(&(_, pk)) = TABLES.iter().find(|(x, _)| x == t) else {
            continue;
        };
        last = hlc::next(&last, now_ms, device);
        let h = last.clone();
        if cols.contains(&"-") {
            tx.execute(
                "INSERT OR REPLACE INTO sync_fields VALUES (?1, ?2, '-', ?3)",
                params![t, id, h],
            )?;
            ops.push(Op {
                h,
                t: t.clone(),
                id: key_json(id),
                set: None,
                del: true,
                was: Map::new(),
            });
            continue;
        }
        let all: Vec<String> = columns(&tx, t)?.into_iter().filter(|c| c != pk).collect();
        let want: Vec<String> = if cols.contains(&"*") {
            all
        } else {
            all.into_iter()
                .filter(|c| cols.contains(&c.as_str()))
                .collect()
        };
        let Some(set) = read_row(&tx, t, pk, id, &want)? else {
            continue;
        };
        let mut was = Map::new();
        for c in set.keys() {
            let before: Option<String> = tx
                .query_row(
                    "SELECT hlc FROM sync_fields WHERE tbl = ?1 AND id = ?2 AND col = ?3",
                    params![t, id, c],
                    |r| r.get(0),
                )
                .optional()?;
            if let Some(b) = before {
                was.insert(c.clone(), Json::from(b));
            }
            tx.execute(
                "INSERT OR REPLACE INTO sync_fields VALUES (?1, ?2, ?3, ?4)",
                params![t, id, c, h],
            )?;
        }
        ops.push(Op {
            h,
            t: t.clone(),
            id: key_json(id),
            set: Some(set),
            del: false,
            was,
        });
    }
    tx.execute("DELETE FROM sync_dirty", [])?;
    super::set_state(&tx, super::HLC, &last)?;
    tx.commit()?;
    Ok(ops)
}
