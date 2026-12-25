//! Applying a peer's operations: per field the newer stamp wins, a deletion always wins and is
//! kept (with the row saved for Restore), a change whose row or parent hasn't arrived waits in
//! `sync_pending`, and a clashing name gets " (2)" on the row with the larger id.

use rusqlite::types::Value;
use rusqlite::{Connection, ErrorCode, OptionalExtension, params};
use serde_json::{Map, Value as Json};

use super::capture::{Op, TABLES, columns, from_json, local_setting, read_row};
use super::hlc;
use crate::Result;

/// Names that must be unique, and the column that gets the suffix.
const CLASH: [(&str, &str); 3] = [
    ("terms", "name"),
    ("courses", "code"),
    ("cv_sections", "title"),
];

/// The same field changed here and on a peer.
#[derive(Clone, Debug, PartialEq)]
pub struct Conflict {
    pub table: String,
    pub id: Json,
    pub column: String,
    pub kept: Json,
    pub lost: Json,
}

enum Done {
    Applied,
    Wait,
}

fn stamp(conn: &Connection, t: &str, id: &Value, col: &str) -> Result<Option<String>> {
    Ok(conn
        .query_row(
            "SELECT hlc FROM sync_fields WHERE tbl = ?1 AND id = ?2 AND col = ?3",
            params![t, id, col],
            |r| r.get(0),
        )
        .optional()?)
}

fn now() -> String {
    chrono::Local::now().format("%Y-%m-%dT%H:%M").to_string()
}

/// Applies `ops` (and anything waiting from earlier rounds) with the change triggers off.
/// Returns the conflicts found; touched rows are re-indexed for search.
pub fn apply(conn: &Connection, ops: &[Op], device: &str) -> Result<Vec<Conflict>> {
    let tx = conn.unchecked_transaction()?;
    tx.execute_batch(
        "CREATE TEMP TABLE IF NOT EXISTS sync_off (x); INSERT INTO sync_off VALUES (1);",
    )?;
    let mut queue: Vec<Op> = {
        let mut st = tx.prepare("SELECT op FROM sync_pending ORDER BY id")?;
        st.query_map([], |r| r.get::<_, String>(0))?
            .filter_map(|s| s.ok().and_then(|s| serde_json::from_str(&s).ok()))
            .collect()
    };
    tx.execute("DELETE FROM sync_pending", [])?;
    queue.extend(ops.iter().cloned());
    queue.sort_by(|a, b| a.h.cmp(&b.h));
    let mut conflicts = Vec::new();
    let mut last = super::state(&tx, super::HLC)?.unwrap_or_default();
    let mut touched = Vec::new();
    // a change can wait on another in this same round (a child before its parent): retry until
    // a pass applies nothing, then keep the rest for the next round
    loop {
        let before = queue.len();
        let mut waiting = Vec::new();
        for op in std::mem::take(&mut queue) {
            match one(&tx, &op, &mut conflicts)? {
                Done::Applied => {
                    last = hlc::observe(&last, &op.h, device);
                    touched.push((op.t.clone(), op.id.clone()));
                }
                Done::Wait => waiting.push(op),
            }
        }
        if waiting.is_empty() || waiting.len() == before {
            for op in &waiting {
                let text = serde_json::to_string(op).unwrap_or_default();
                tx.execute("INSERT INTO sync_pending (op) VALUES (?1)", [text])?;
            }
            break;
        }
        queue = waiting;
    }
    for c in &conflicts {
        tx.execute(
            "INSERT INTO sync_conflicts (tbl, row_id, col, kept, lost, at) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![c.table, from_json(&c.id), c.column, c.kept.to_string(), c.lost.to_string(), now()],
        )?;
    }
    for (t, id) in touched {
        reindex(&tx, &t, &from_json(&id))?;
    }
    super::set_state(&tx, super::HLC, &last)?;
    tx.execute("DELETE FROM sync_off", [])?;
    tx.commit()?;
    Ok(conflicts)
}

fn one(conn: &Connection, op: &Op, conflicts: &mut Vec<Conflict>) -> Result<Done> {
    let Some(&(t, pk)) = TABLES.iter().find(|(x, _)| *x == op.t) else {
        return Ok(Done::Applied); // a table this version doesn't know: skip
    };
    let id = from_json(&op.id);
    if t == "settings" && op.id.as_str().is_some_and(local_setting) {
        return Ok(Done::Applied);
    }
    if stamp(conn, t, &id, "-")?.is_some() {
        return Ok(Done::Applied); // deleted here: stays deleted
    }
    if op.del {
        remove(conn, t, pk, &id, &op.h)?;
        return Ok(Done::Applied);
    }
    let Some(set) = &op.set else {
        return Ok(Done::Applied);
    };
    let known = columns(conn, t)?;
    let mut win = Map::new();
    let current = read_row(conn, t, pk, &id, &known)?;
    for (c, v) in set {
        if !known.contains(c) {
            continue; // a column from a newer version: the schema gate handles those
        }
        let mine = stamp(conn, t, &id, c)?;
        let local = current.as_ref().and_then(|r| r.get(c)).cloned();
        // both changed it: our stamp isn't the one the peer's edit replaced
        let unseen = mine
            .as_deref()
            .is_some_and(|m| op.was.get(c).and_then(Json::as_str) != Some(m));
        let note = t == "settings" && op.id.as_str().is_some_and(crate::courses::is_note);
        let clash = unseen && !note && local.as_ref().is_some_and(|l| l != v);
        match mine {
            Some(m) if m >= op.h => {
                if clash {
                    conflicts.push(conflict(t, op, c, local.unwrap_or_default(), v.clone()));
                }
            }
            Some(_) => {
                if clash {
                    conflicts.push(conflict(t, op, c, v.clone(), local.unwrap_or_default()));
                }
                win.insert(c.clone(), v.clone());
            }
            None => {
                win.insert(c.clone(), v.clone());
            }
        }
    }
    if win.is_empty() {
        return Ok(Done::Applied);
    }
    let r = if current.is_some() {
        update(conn, t, pk, &id, &win)
    } else {
        insert(conn, t, pk, &id, &win)
    };
    match r {
        Ok(()) => {}
        Err(e) if constraint(&e).is_some() => {
            let msg = constraint(&e).unwrap_or_default();
            if msg.contains("UNIQUE") && rename_clash(conn, t, pk, &id, &mut win, conflicts, op)? {
            } else if msg.contains("FOREIGN KEY") && parent_deleted(conn, t, &win)? {
                // its parent was deleted elsewhere: keep it restorable and drop it
                conn.execute(
                    "INSERT INTO sync_removed (tbl, row_id, data, at) VALUES (?1, ?2, ?3, ?4)",
                    params![t, id, Json::Object(win).to_string(), now()],
                )?;
                conn.execute(
                    "INSERT OR REPLACE INTO sync_fields VALUES (?1, ?2, '-', ?3)",
                    params![t, id, op.h],
                )?;
                return Ok(Done::Applied);
            } else {
                return Ok(Done::Wait);
            }
        }
        Err(e) => return Err(e),
    }
    for c in win.keys() {
        conn.execute(
            "INSERT OR REPLACE INTO sync_fields VALUES (?1, ?2, ?3, ?4)",
            params![t, id, c, op.h],
        )?;
    }
    Ok(Done::Applied)
}

/// Deletes a row another device deleted, children first, saving each for Restore and keeping a
/// tombstone so it stays deleted.
fn remove(conn: &Connection, t: &str, pk: &str, id: &Value, h: &str) -> Result<()> {
    for (child, child_pk) in TABLES {
        let mut st =
            conn.prepare("SELECT \"from\" FROM pragma_foreign_key_list(?1) WHERE \"table\" = ?2")?;
        let refs: Vec<String> = st
            .query_map([child, t], |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        for col in refs {
            let mut st = conn.prepare(&format!(
                "SELECT {child_pk} FROM main.{child} WHERE \"{col}\" = ?1"
            ))?;
            let kids: Vec<Value> = st
                .query_map([id], |r| r.get(0))?
                .collect::<rusqlite::Result<_>>()?;
            for kid in kids {
                remove(conn, child, child_pk, &kid, h)?;
            }
        }
    }
    if let Some(row) = read_row(conn, t, pk, id, &columns(conn, t)?)? {
        conn.execute(
            "INSERT INTO sync_removed (tbl, row_id, data, at) VALUES (?1, ?2, ?3, ?4)",
            params![t, id, Json::Object(row).to_string(), now()],
        )?;
        conn.execute(&format!("DELETE FROM main.{t} WHERE {pk} = ?1"), [id])?;
    }
    conn.execute(
        "INSERT OR REPLACE INTO sync_fields VALUES (?1, ?2, '-', ?3)",
        params![t, id, h],
    )?;
    Ok(())
}

fn conflict(t: &str, op: &Op, c: &str, kept: Json, lost: Json) -> Conflict {
    Conflict {
        table: t.into(),
        id: op.id.clone(),
        column: c.into(),
        kept,
        lost,
    }
}

/// The constraint a failed write broke, as SQLite words it ("UNIQUE constraint failed: …").
fn constraint(e: &crate::Error) -> Option<String> {
    match e {
        crate::Error::Sql(rusqlite::Error::SqliteFailure(f, m))
            if f.code == ErrorCode::ConstraintViolation =>
        {
            Some(m.clone().unwrap_or_default())
        }
        _ => None,
    }
}

fn update(conn: &Connection, t: &str, pk: &str, id: &Value, set: &Map<String, Json>) -> Result<()> {
    let cols: Vec<&String> = set.keys().collect();
    let assign = cols
        .iter()
        .enumerate()
        .map(|(i, c)| format!("\"{c}\" = ?{}", i + 2))
        .collect::<Vec<_>>()
        .join(", ");
    let mut vals: Vec<Value> = vec![id.clone()];
    vals.extend(cols.iter().map(|c| from_json(&set[*c])));
    conn.execute(
        &format!("UPDATE main.{t} SET {assign} WHERE {pk} = ?1"),
        rusqlite::params_from_iter(vals),
    )?;
    Ok(())
}

fn insert(conn: &Connection, t: &str, pk: &str, id: &Value, set: &Map<String, Json>) -> Result<()> {
    let cols: Vec<&String> = set.keys().collect();
    let names: String = cols
        .iter()
        .flat_map(|c| [", \"", c.as_str(), "\""])
        .collect();
    let marks: String = (2..cols.len() + 2)
        .map(|i| format!(", ?{i}"))
        .collect::<Vec<_>>()
        .concat();
    let mut vals: Vec<Value> = vec![id.clone()];
    vals.extend(cols.iter().map(|c| from_json(&set[*c])));
    conn.execute(
        &format!("INSERT INTO main.{t} ({pk}{names}) VALUES (?1{marks})"),
        rusqlite::params_from_iter(vals),
    )?;
    Ok(())
}

/// Whether one of the row's parents was deleted (a tombstone for the id it points at).
fn parent_deleted(conn: &Connection, t: &str, set: &Map<String, Json>) -> Result<bool> {
    let mut st = conn.prepare("SELECT \"table\", \"from\" FROM pragma_foreign_key_list(?1)")?;
    let fks: Vec<(String, String)> = st
        .query_map([t], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    for (parent, col) in fks {
        if let Some(v) = set.get(&col).filter(|v| !v.is_null())
            && stamp(conn, &parent, &from_json(v), "-")?.is_some()
        {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Two rows with one name: the one with the larger id gets " (2)" (" (3)"…), the same choice on
/// every device. Returns whether the clash was resolved.
fn rename_clash(
    conn: &Connection,
    t: &str,
    pk: &str,
    id: &Value,
    win: &mut Map<String, Json>,
    conflicts: &mut Vec<Conflict>,
    op: &Op,
) -> Result<bool> {
    let Some(&(_, col)) = CLASH.iter().find(|(x, _)| *x == t) else {
        return Ok(false);
    };
    let Value::Integer(mine) = id else {
        return Ok(false);
    };
    let name = win.get(col).and_then(Json::as_str).map(str::to_owned);
    let name = match name {
        Some(n) => n,
        None => {
            match read_row(conn, t, pk, id, &[col.to_string()])?.and_then(|r| r.get(col).cloned()) {
                Some(Json::String(n)) => n,
                _ => return Ok(false),
            }
        }
    };
    let other: Option<i64> = conn
        .query_row(
            &format!("SELECT {pk} FROM main.{t} WHERE \"{col}\" = ?1 AND {pk} <> ?2"),
            params![name, mine],
            |r| r.get(0),
        )
        .optional()?;
    let free = |n: &str| -> Result<bool> {
        let used: i64 = conn.query_row(
            &format!("SELECT count(*) FROM main.{t} WHERE \"{col}\" = ?1"),
            [n],
            |r| r.get(0),
        )?;
        Ok(used == 0)
    };
    let mut renamed = None;
    for i in 2..100 {
        let n = format!("{name} ({i})");
        if free(&n)? {
            renamed = Some(n);
            break;
        }
    }
    let Some(new) = renamed else { return Ok(false) };
    if other.is_some_and(|o| o > *mine) {
        // the local row has the larger id: it takes the suffix
        conn.execute(
            &format!("UPDATE main.{t} SET \"{col}\" = ?1 WHERE {pk} = ?2"),
            params![new, other],
        )?;
    } else {
        win.insert(col.to_string(), Json::from(new.clone()));
    }
    conflicts.push(conflict(t, op, col, Json::from(new), Json::from(name)));
    let exists = read_row(conn, t, pk, id, &[col.to_string()])?.is_some();
    if exists {
        update(conn, t, pk, id, win)?;
    } else {
        insert(conn, t, pk, id, win)?;
    }
    Ok(true)
}

/// Search text for a row another device changed (the same words each module indexes).
fn reindex(conn: &Connection, t: &str, id: &Value) -> Result<()> {
    let (area, sql) = match t {
        "courses" => (
            "course",
            "SELECT code || ' ' || name FROM courses WHERE id = ?1",
        ),
        "assessments" => ("assessment", "SELECT title FROM assessments WHERE id = ?1"),
        "links" => (
            "link",
            "SELECT trim(coalesce(label, '') || ' ' || coalesce(tags, '') || ' ' || path) FROM links WHERE id = ?1",
        ),
        "cv_skills" => ("cv_skill", "SELECT name FROM cv_skills WHERE id = ?1"),
        "people" => (
            "person",
            "SELECT concat_ws(' ', name, role, organisation, email) FROM people WHERE id = ?1",
        ),
        "letters" => (
            "letter",
            "SELECT concat_ws(' ', p.name, l.purpose) FROM letters l JOIN people p ON p.id = l.referee_id WHERE l.id = ?1",
        ),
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
        return crate::search::index(conn, area, *row, text.as_deref().unwrap_or(""));
    }
    conn.execute(
        "DELETE FROM search_index WHERE area = ?1 AND row_id = ?2",
        params![area, row],
    )?;
    Ok(())
}
