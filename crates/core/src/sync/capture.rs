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
use crate::grades::Scale;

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
    /// Stamps that differ from `h`: in a snapshot each field's own (`""` for a field never
    /// edited while syncing), under `+` when the row was last brought back after a deletion, and
    /// under `^column` when the row that column names was.
    #[serde(default, skip_serializing_if = "Map::is_empty")]
    pub at: Map<String, Json>,
}

impl Op {
    pub(crate) fn delete(t: &str, id: Json, h: String) -> Self {
        Self {
            h,
            t: t.into(),
            id,
            set: None,
            del: true,
            was: Map::new(),
            at: Map::new(),
        }
    }

    /// The stamp of one field.
    pub(crate) fn stamp(&self, col: &str) -> &str {
        self.at.get(col).and_then(Json::as_str).unwrap_or(&self.h)
    }

    /// When the row that `col` names was last brought back, as far as the sender knew.
    pub(crate) fn parent_back(&self, col: &str) -> Option<&str> {
        self.at.get(&format!("^{col}")).and_then(Json::as_str)
    }
}

/// Rows whose key is a name, so the same key can be removed and added again. Everywhere else a
/// new row has a new id.
pub(crate) fn natural(table: &str) -> bool {
    matches!(table, "settings" | "grade_bands")
}

/// A field's stamp here; `-` is when the row was deleted, `+` when it was last brought back.
pub(crate) fn stamp(conn: &Connection, t: &str, id: &Value, col: &str) -> Result<Option<String>> {
    Ok(conn
        .query_row(
            "SELECT hlc FROM sync_fields WHERE tbl = ?1 AND id = ?2 AND col = ?3",
            params![t, id, col],
            |r| r.get(0),
        )
        .optional()?)
}

/// Records a stamp unless a later one is already there, so the order changes arrive in
/// doesn't matter.
pub(crate) fn raise(conn: &Connection, t: &str, id: &Value, col: &str, h: &str) -> Result<()> {
    conn.execute(
        "INSERT INTO sync_fields VALUES (?1, ?2, ?3, ?4)
         ON CONFLICT (tbl, id, col) DO UPDATE SET hlc = max(hlc, excluded.hlc)",
        params![t, id, col, h],
    )?;
    Ok(())
}

/// Whether a row counts as deleted: deleted, and not brought back since.
pub(crate) fn dead(conn: &Connection, t: &str, id: &Value) -> Result<bool> {
    let gone = stamp(conn, t, id, "-")?;
    Ok(gone.is_some() && gone >= stamp(conn, t, id, "+")?)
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
    // not OR IGNORE: SQLite drops that inside a trigger when a foreign key action or a statement
    // with its own OR fires it, and the user's change then fails
    let note = |t: &str, id: &str, col: &str, when: &str| {
        format!(
            "INSERT INTO sync_dirty SELECT '{t}', {id}, '{col}' WHERE {when} NOT EXISTS
               (SELECT 1 FROM sync_dirty WHERE tbl = '{t}' AND id = {id} AND col = '{col}');"
        )
    };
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
                "{}",
                note(
                    t,
                    &format!("NEW.{pk}"),
                    c,
                    &format!("OLD.\"{c}\" IS NOT NEW.\"{c}\" AND")
                )
            );
        }
        let _ = write!(
            sql,
            "CREATE TEMP TRIGGER IF NOT EXISTS sync_i_{t} AFTER INSERT ON main.{t} WHEN {new_ok} BEGIN
               {ins} END;
             CREATE TEMP TRIGGER IF NOT EXISTS sync_u_{t} AFTER UPDATE ON main.{t} WHEN {new_ok} BEGIN
               {upd} END;
             CREATE TEMP TRIGGER IF NOT EXISTS sync_d_{t} AFTER DELETE ON main.{t} WHEN {old_ok} BEGIN
               {del} END;\n",
            ins = note(t, &format!("NEW.{pk}"), "*", ""),
            del = note(t, &format!("OLD.{pk}"), "-", ""),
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

/// When the rows this one belongs to were brought back, for those that were: a change says so
/// (`^column`), in case it reaches a device that still has its parent as deleted.
fn parents_back(conn: &Connection, t: &str, set: &Map<String, Json>) -> Result<Map<String, Json>> {
    let mut out = Map::new();
    for (col, parent, optional) in super::apply::parents(conn, t)? {
        if let Some(v) = set.get(&col).filter(|v| !optional && !v.is_null())
            && let Some(back) = stamp(conn, &parent, &from_json(v), "+")?
        {
            out.insert(format!("^{col}"), back.into());
        }
    }
    Ok(out)
}

/// When the grading system changed, notes all its bands as changed, and every other band as
/// removed. Under one stamp with the scale itself, they win or lose together: when two
/// computers each choose a system, the bands of both must not mix. Returns whether it did.
fn whole_scale(conn: &Connection) -> Result<bool> {
    let changed: bool = conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM sync_dirty WHERE tbl = 'study' AND col IN ('*', 'scale'))",
        [],
        |r| r.get(0),
    )?;
    if changed {
        conn.execute(
            "INSERT OR IGNORE INTO sync_dirty SELECT 'grade_bands', grade, '*' FROM grade_bands",
            [],
        )?;
        for b in Scale::ALL.iter().flat_map(|s| s.preset_bands()) {
            super::apply::tell(conn, "grade_bands", &Value::Text(b.grade), "-")?;
        }
    }
    Ok(changed)
}

/// Turns what changed since the last flush into stamped operations and records each field's
/// stamp in `sync_fields`. Several edits of one field before a flush leave one value: its last.
/// Run it in a transaction with whatever keeps the operations.
pub fn flush(conn: &Connection, device: &str, now_ms: u64) -> Result<Vec<Op>> {
    let new_scale = whole_scale(conn)?;
    let mut dirty: Vec<(String, Value, String)> = {
        let mut st = conn.prepare("SELECT tbl, id, col FROM sync_dirty ORDER BY tbl, id")?;
        st.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
            .collect::<rusqlite::Result<_>>()?
    };
    // a row brought back goes out before the rows that name it: an older Bagel empties a column
    // whose row it still has as deleted. Rows that are gone go last: what was moved out of one
    // first would otherwise be deleted with it on the other side
    dirty.sort_by_cached_key(|(t, id, _)| {
        let at = TABLES.iter().position(|(x, _)| x == t);
        let gone = at.is_some_and(|i| {
            let pk = TABLES[i].1;
            read_row(conn, t, pk, id, &[pk.to_owned()]).is_ok_and(|r| r.is_none())
        });
        (gone, at)
    });
    let mut ops = Vec::new();
    if dirty.is_empty() {
        return Ok(ops);
    }
    let mut last = super::state(conn, super::HLC)?.unwrap_or_default();
    let scale_h = hlc::next(&last, now_ms, device);
    if new_scale {
        last.clone_from(&scale_h);
    }
    for row in dirty.chunk_by(|a, b| a.0 == b.0 && a.1 == b.1) {
        let (t, id) = (&row[0].0, &row[0].1);
        let has = |c: &str| row.iter().any(|(_, _, x)| x == c);
        let Some(&(_, pk)) = TABLES.iter().find(|(x, _)| x == t) else {
            continue;
        };
        let h = if new_scale && matches!(t.as_str(), "study" | "grade_bands") {
            scale_h.clone()
        } else {
            last = hlc::next(&last, now_ms, device);
            last.clone()
        };
        let all: Vec<String> = columns(conn, t)?.into_iter().filter(|c| c != pk).collect();
        // removed and added again under the same key: it is there, so it goes out whole
        let whole = has("*") || has("-");
        let want: Vec<String> = all.iter().filter(|c| whole || has(c)).cloned().collect();
        if want.is_empty() {
            continue;
        }
        let Some(set) = read_row(conn, t, pk, id, &want)? else {
            if has("-") {
                // one that sync removed here with its parent keeps the stamp of that removal
                let h = match stamp(conn, t, id, "-")? {
                    Some(gone) if !natural(t) && dead(conn, t, id)? => gone,
                    _ => h,
                };
                raise(conn, t, id, "-", &h)?;
                ops.push(Op::delete(t, key_json(id), h));
            }
            continue;
        };
        let mut at = parents_back(conn, t, &set)?;
        if dead(conn, t, id)?
            || (natural(t) && want.len() == all.len())
            || (whole && !at.is_empty())
        {
            raise(conn, t, id, "+", &h)?;
        }
        let mut was = Map::new();
        for c in set.keys() {
            if let Some(b) = stamp(conn, t, id, c)? {
                was.insert(c.clone(), Json::from(b));
            }
            conn.execute(
                "INSERT OR REPLACE INTO sync_fields VALUES (?1, ?2, ?3, ?4)",
                params![t, id, c, h],
            )?;
        }
        // every later change of a row brought back says so, in case it arrives first
        if let Some(back) = stamp(conn, t, id, "+")? {
            at.insert("+".into(), back.into());
        }
        ops.push(Op {
            h,
            t: t.clone(),
            id: key_json(id),
            set: Some(set),
            del: false,
            was,
            at,
        });
    }
    conn.execute("DELETE FROM sync_dirty", [])?;
    super::set_state(conn, super::HLC, &last)?;
    Ok(ops)
}
