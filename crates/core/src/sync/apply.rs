//! Applying a peer's operations: per field the newer stamp wins, a deletion beats every edit and
//! is kept (with the row saved for Restore) until the row is brought back on purpose, a change
//! whose row or parent hasn't arrived waits in `sync_pending`, and a clashing name is settled in
//! `clash`.

use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};
use std::sync::{LazyLock, Mutex, PoisonError};

use rusqlite::types::Value;
use rusqlite::{Connection, ErrorCode, OptionalExtension, params};
use serde_json::{Map, Value as Json};

use super::capture::{
    Op, TABLES, columns, dead, from_json, local_setting, natural, raise, read_row, stamp,
};
use super::reindex::{reindex, reindex_all};
use super::removed::{keep_loose, keep_place, loose, put_place};
use super::{clash, doubles, history, hlc};
use crate::Result;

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

fn now() -> String {
    chrono::Local::now().format("%Y-%m-%dT%H:%M").to_string()
}

/// Applies `ops` (and anything waiting from earlier rounds) with the change triggers off.
/// Returns the conflicts found; touched rows are re-indexed for search. Run it in a transaction.
pub fn apply(conn: &Connection, ops: &[Op], device: &str) -> Result<Vec<Conflict>> {
    conn.execute_batch(
        "CREATE TEMP TABLE IF NOT EXISTS sync_off (x); INSERT INTO sync_off VALUES (1);",
    )?;
    let removed = doubles::newest_removed(conn)?;
    let mut queue = pending(conn)?;
    conn.execute("DELETE FROM sync_pending", [])?;
    queue.extend(ops.iter().cloned());
    queue.sort_by(|a, b| a.h.cmp(&b.h));
    let loose = loose(conn, &queue)?;
    let (mut conflicts, mut renamed) = (Vec::new(), Vec::new());
    let mut last = super::state(conn, super::HLC)?.unwrap_or_default();
    let mut touched = HashSet::new();
    // a change can wait on another in this same round (a child before its parent, a name still
    // held by a row about to be renamed): retry until a pass applies nothing, settle the names
    // that still clash, then keep the rest for the next round
    let mut settle = false;
    while !queue.is_empty() {
        let before = queue.len();
        let mut waiting = Vec::new();
        for op in std::mem::take(&mut queue) {
            match one(conn, &op, settle, device, &mut conflicts, &mut renamed)? {
                Done::Applied => {
                    last = hlc::observe(&last, &op.h, device);
                    touched.insert((op.t.clone(), op.id.clone()));
                }
                Done::Wait => waiting.push(op),
            }
        }
        if waiting.len() < before {
            settle = false;
        } else if settle {
            for op in &waiting {
                let text = serde_json::to_string(op).unwrap_or_default();
                conn.execute("INSERT INTO sync_pending (op) VALUES (?1)", [text])?;
            }
            break;
        } else {
            settle = true;
        }
        queue = waiting;
    }
    keep_loose(conn, &loose, removed)?;
    conflicts.extend(clash::lasting(conn, renamed)?);
    conflicts.extend(history::unfit(conn, ops)?);
    list(conn, &conflicts)?;
    reindex_all(conn, &touched)?;
    if (touched.iter()).any(|(t, _)| t == "library_uses" || t == "library_items") {
        crate::library::look_again(conn)?;
    }
    super::set_state(conn, super::HLC, &last)?;
    conn.execute("DELETE FROM sync_off", [])?;
    doubles::settle(conn, removed)?;
    Ok(conflicts)
}

/// Lists them under Settings › Sync.
pub(super) fn list(conn: &Connection, conflicts: &[Conflict]) -> Result<()> {
    for c in conflicts {
        conn.execute(
            "INSERT INTO sync_conflicts (tbl, row_id, col, kept, lost, at) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![c.table, from_json(&c.id), c.column, history::short(&c.kept), history::short(&c.lost), now()],
        )?;
    }
    Ok(())
}

/// Changes waiting for their row or parent to arrive.
pub(super) fn pending(conn: &Connection) -> Result<Vec<Op>> {
    let mut st = conn.prepare("SELECT op FROM sync_pending ORDER BY id")?;
    Ok(st
        .query_map([], |r| r.get::<_, String>(0))?
        .filter_map(|s| s.ok().and_then(|s| serde_json::from_str(&s).ok()))
        .collect())
}

/// One change. `settle` renames a row whose name clashes; without it the change waits, since
/// the row holding the name may be about to change too. `me` is this device.
fn one(
    conn: &Connection,
    op: &Op,
    settle: bool,
    me: &str,
    found: &mut Vec<Conflict>,
    renamed: &mut Vec<Conflict>,
) -> Result<Done> {
    let Some(&(t, pk)) = TABLES.iter().find(|(x, _)| *x == op.t) else {
        return Ok(Done::Applied); // a table this version doesn't know: skip
    };
    let id = from_json(&op.id);
    if t == "settings" && op.id.as_str().is_some_and(local_setting) {
        return Ok(Done::Applied);
    }
    if op.del {
        // at the same stamp the deletion wins, as in `dead`: a row brought back that goes with its
        // deleted parent is deleted under the stamp it came with
        if stamp(conn, t, &id, "+")?.is_none_or(|back| back <= op.h) {
            remove(conn, t, pk, &id, &op.h)?;
            // every device hears of this one from its author: nothing to add
            conn.execute(
                "DELETE FROM sync_dirty WHERE tbl = ?1 AND id = ?2 AND col = '-'",
                params![t, id],
            )?;
        }
        return Ok(Done::Applied);
    }
    let Some(set) = &op.set else {
        return Ok(Done::Applied);
    };
    let known = columns(conn, t)?;
    // an older Bagel doesn't say so, but a whole setting or band is one added again
    let whole = || known.iter().all(|c| c == pk || set.contains_key(c));
    let back = op
        .at
        .get("+")
        .and_then(Json::as_str)
        .or_else(|| (natural(t) && op.at.is_empty() && whole()).then_some(op.h.as_str()));
    let here = stamp(conn, t, &id, "+")?;
    let since = back.cmp(&here.as_deref());
    let current = read_row(conn, t, pk, &id, &known)?;
    if since == Ordering::Less {
        // an edit of the row as it was before it was brought back: dropped, but not in silence
        // (a setting or band that lost is listed where the one that won arrives)
        if !natural(t) {
            found.extend(newer(conn, (t, &id), op, &known, current.as_ref(), since, me)?.1);
        }
        return Ok(Done::Applied);
    }
    let gone = stamp(conn, t, &id, "-")?;
    if gone.is_some() && gone.as_deref() >= back {
        if let Some(back) = back {
            raise(conn, t, &id, "+", back)?;
        }
        return Ok(Done::Applied); // deleted: stays deleted
    }
    // brought back over a row removed here: an edit only that one had is listed too
    let saved = match &current {
        None => last_removed(conn, t, &id)?,
        Some(_) => None,
    };
    let local = current.as_ref().or(saved.as_ref());
    let (mut win, clashes) = newer(conn, (t, &id), op, &known, local, since, me)?;
    let mut new_name = None;
    if !win.is_empty() {
        let put = |win: &Map<String, Json>| {
            if current.is_some() {
                update(conn, t, pk, &id, win)
            } else {
                insert(conn, t, pk, &id, win)
            }
        };
        let failed = |r: &Result<()>, kind| r.as_ref().is_err_and(|e| broke(e, kind));
        let mut r = put(&win);
        if settle
            && failed(&r, "UNIQUE")
            && let Some(c) = clash::rename(conn, (t, pk), &op.id, current.as_ref(), &mut win)?
        {
            new_name = Some(c);
            r = put(&win);
        }
        // after the name: SQLite reports a missing row only once the name is free
        // and only once nothing else in this round can bring that row back
        if settle && failed(&r, "FOREIGN KEY") && clear_optional(conn, t, &id, &mut win)? {
            r = put(&win);
        }
        if settle && current.is_some() && failed(&r, "FOREIGN KEY") && stay(conn, op, &mut win)? {
            r = if win.is_empty() { Ok(()) } else { put(&win) };
        }
        if settle && failed(&r, "FOREIGN KEY") && parent_deleted(conn, op, &win)? {
            // its parent was deleted elsewhere: keep it restorable and drop it
            if current.is_none() {
                keep_removed(conn, t, &id, win)?;
            }
            remove(conn, t, pk, &id, &op.h)?;
            tell(conn, t, &id, "-")?;
            return Ok(Done::Applied);
        }
        if failed(&r, "") {
            return Ok(Done::Wait);
        }
        r?;
    }
    // only now that the row is written: one that waits is compared again next time
    if since == Ordering::Greater {
        conn.execute(
            "DELETE FROM sync_fields WHERE tbl = ?1 AND id = ?2 AND col NOT IN ('-', '+')",
            params![t, id],
        )?;
    }
    if let Some(back) = back {
        raise(conn, t, &id, "+", back)?;
    }
    if current.is_none() {
        put_place(conn, t, &id, saved.as_ref())?;
        // back, or added again: no longer something to restore
        conn.execute(
            "DELETE FROM sync_removed WHERE tbl = ?1 AND row_id = ?2",
            params![t, id],
        )?;
    }
    for c in win.keys().filter(|c| !op.stamp(c).is_empty()) {
        raise(conn, t, &id, c, op.stamp(c))?;
    }
    found.extend(clashes);
    renamed.extend(new_name);
    Ok(Done::Applied)
}

/// The fields of `op` newer than what is here, and the fields both sides changed. `since` is how
/// the row's last return known to `op` compares with the one known here: a later one brings
/// every field, an earlier one none; what that drops is listed everywhere. Any other clash only
/// on the devices that made it (`me` wrote what is here): a third one may just have heard of the
/// two edits in the wrong order.
fn newer(
    conn: &Connection,
    (t, id): (&str, &Value),
    op: &Op,
    known: &[String],
    current: Option<&Map<String, Json>>,
    since: Ordering,
    me: &str,
) -> Result<(Map<String, Json>, Vec<Conflict>)> {
    let (mut win, mut clashes) = (Map::new(), Vec::new());
    for (c, v) in op.set.iter().flatten() {
        if !known.contains(c) {
            continue; // a column from a newer version: the schema gate handles those
        }
        let theirs = op.stamp(c);
        let mine = stamp(conn, t, id, c)?;
        let local = current.and_then(|r| r.get(c)).cloned();
        // both changed it: our stamp isn't the one the peer's edit replaced, nor its own
        let unseen = mine.as_deref().is_some_and(|m| {
            op.was.get(c).and_then(Json::as_str) != Some(m)
                && hlc::device(m) != hlc::device(theirs)
                && (since.is_ne() || hlc::device(m) == me)
        });
        let wins = since
            .then_with(|| Some(theirs).cmp(&mine.as_deref()))
            .is_gt();
        let note = t == "settings" && op.id.as_str().is_some_and(crate::courses::is_note);
        if let Some(l) = local.filter(|l| unseen && !note && l != v) {
            let (kept, lost) = if wins { (v.clone(), l) } else { (l, v.clone()) };
            clashes.push(conflict(t, &op.id, c, kept, lost));
        }
        if wins {
            win.insert(c.clone(), v.clone());
        }
    }
    Ok((win, clashes))
}

type Parent = (String, String, bool);

/// A foreign key of `child`: the column, the table it points at, and whether deleting that row
/// only empties the column. Asked once per table: a removal asks for every table each time, and an
/// open database always has this Bagel's own schema.
pub(crate) fn parents(conn: &Connection, child: &str) -> Result<Vec<Parent>> {
    static KNOWN: LazyLock<Mutex<HashMap<String, Vec<Parent>>>> = LazyLock::new(Mutex::default);
    let mut known = KNOWN.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(of) = known.get(child) {
        return Ok(of.clone());
    }
    let mut st = conn.prepare(
        "SELECT \"from\", \"table\", on_delete = 'SET NULL' FROM pragma_foreign_key_list(?1)",
    )?;
    let of: Vec<Parent> = st
        .query_map([child], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
        .collect::<rusqlite::Result<_>>()?;
    known.insert(child.to_owned(), of.clone());
    Ok(of)
}

/// The row as it was when sync last removed it here, while it can still be restored.
fn last_removed(conn: &Connection, t: &str, id: &Value) -> Result<Option<Map<String, Json>>> {
    let data: Option<String> = conn
        .query_row(
            "SELECT data FROM sync_removed WHERE tbl = ?1 AND row_id = ?2 ORDER BY id DESC LIMIT 1",
            params![t, id],
            |r| r.get(0),
        )
        .optional()?;
    Ok(data.and_then(|d| serde_json::from_str(&d).ok()))
}

fn keep_removed(conn: &Connection, t: &str, id: &Value, row: Map<String, Json>) -> Result<()> {
    if t == "classes" {
        return Ok(()); // each import replaces them all: nothing to restore one by one
    }
    conn.execute(
        "INSERT INTO sync_removed (tbl, row_id, data, at) VALUES (?1, ?2, ?3, ?4)",
        params![t, id, Json::Object(row).to_string(), now()],
    )?;
    Ok(())
}

/// Sends a choice made here while applying (a row that went with its parent, a new name), so a
/// device that saw things in another order ends the same.
pub(super) fn tell(conn: &Connection, t: &str, id: &Value, col: &str) -> Result<()> {
    conn.execute(
        "INSERT OR IGNORE INTO sync_dirty VALUES (?1, ?2, ?3)",
        params![t, id, col],
    )?;
    Ok(())
}

/// The rows of `child` whose `col` names `id`.
pub(super) fn children(
    conn: &Connection,
    (child, child_pk): (&str, &str),
    col: &str,
    id: &Value,
) -> Result<Vec<Value>> {
    let mut st = conn.prepare_cached(&format!(
        "SELECT {child_pk} FROM main.{child} WHERE \"{col}\" = ?1"
    ))?;
    Ok(st
        .query_map([id], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?)
}

/// Deletes a row another device deleted, children first, saving each for Restore and keeping a
/// tombstone so it stays deleted. A row that only mentions it (a course and its lecturer) stays.
fn remove(conn: &Connection, t: &str, pk: &str, id: &Value, h: &str) -> Result<()> {
    for (child, child_pk) in TABLES {
        for (col, _, optional) in parents(conn, child)?.into_iter().filter(|p| p.1 == t) {
            for kid in children(conn, (child, child_pk), &col, id)? {
                if optional {
                    let none = Map::from_iter([(col.clone(), Json::Null)]);
                    update(conn, child, child_pk, &kid, &none)?;
                    tell(conn, child, &kid, &col)?;
                } else {
                    remove(conn, child, child_pk, &kid, h)?;
                    tell(conn, child, &kid, "-")?;
                }
            }
        }
    }
    if let Some(mut row) = read_row(conn, t, pk, id, &columns(conn, t)?)? {
        keep_place(conn, t, id, &mut row)?;
        let item = row.get("item_id").map(from_json);
        keep_removed(conn, t, id, row)?;
        conn.prepare_cached(&format!("DELETE FROM main.{t} WHERE {pk} = ?1"))?
            .execute([id])?;
        reindex(conn, t, id)?;
        if let Some(item) = item {
            // no longer found by the work that used it
            reindex(conn, "library_items", &item)?;
        }
    }
    raise(conn, t, id, "-", h)
}

pub(super) fn conflict(t: &str, id: &Json, c: &str, kept: Json, lost: Json) -> Conflict {
    Conflict {
        table: t.into(),
        id: id.clone(),
        column: c.into(),
        kept,
        lost,
    }
}

/// Whether a write failed on a constraint, as SQLite words it ("UNIQUE constraint failed: …").
pub(crate) fn broke(e: &crate::Error, kind: &str) -> bool {
    matches!(e, crate::Error::Sql(rusqlite::Error::SqliteFailure(f, m))
        if f.code == ErrorCode::ConstraintViolation
            && m.as_deref().unwrap_or_default().contains(kind))
}

pub(crate) fn update(
    conn: &Connection,
    t: &str,
    pk: &str,
    id: &Value,
    set: &Map<String, Json>,
) -> Result<()> {
    let cols: Vec<&String> = set.keys().collect();
    let assign = cols
        .iter()
        .enumerate()
        .map(|(i, c)| format!("\"{c}\" = ?{}", i + 2))
        .collect::<Vec<_>>()
        .join(", ");
    let mut vals: Vec<Value> = vec![id.clone()];
    vals.extend(cols.iter().map(|c| from_json(&set[*c])));
    conn.prepare_cached(&format!("UPDATE main.{t} SET {assign} WHERE {pk} = ?1"))?
        .execute(rusqlite::params_from_iter(vals))?;
    Ok(())
}

pub(crate) fn insert(
    conn: &Connection,
    t: &str,
    pk: &str,
    id: &Value,
    set: &Map<String, Json>,
) -> Result<()> {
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
    conn.prepare_cached(&format!(
        "INSERT INTO main.{t} ({pk}{names}) VALUES (?1{marks})"
    ))?
    .execute(rusqlite::params_from_iter(vals))?;
    Ok(())
}

/// Whether a row this one belongs to was deleted.
fn parent_deleted(conn: &Connection, op: &Op, set: &Map<String, Json>) -> Result<bool> {
    Ok(!deleted_parents(conn, op, set)?.is_empty())
}

/// The columns of `set` that name a deleted row this one belongs to, unless `op` knows of a later
/// return of it, which has yet to arrive here. At the same stamp it is deleted, as in `dead`.
fn deleted_parents(conn: &Connection, op: &Op, set: &Map<String, Json>) -> Result<Vec<String>> {
    let mut out = Vec::new();
    for (col, parent, _) in parents(conn, &op.t)?.into_iter().filter(|p| !p.2) {
        if let Some(v) = set.get(&col).filter(|v| !v.is_null())
            && dead(conn, &parent, &from_json(v))?
            && op.parent_back(&col) <= stamp(conn, &parent, &from_json(v), "-")?.as_deref()
        {
            out.push(col);
        }
    }
    Ok(out)
}

/// A row moved to a parent that was deleted meanwhile stays where it is here. The device that
/// moved it deletes it with that parent, so it goes out as brought back, with all it holds.
/// Returns whether that was so.
fn stay(conn: &Connection, op: &Op, win: &mut Map<String, Json>) -> Result<bool> {
    let cols = deleted_parents(conn, op, win)?;
    for c in &cols {
        win.remove(c);
    }
    if !cols.is_empty() {
        bring_back(conn, &op.t, &from_json(&op.id), &op.h)?;
    }
    Ok(!cols.is_empty())
}

/// Has the next flush send a row and all under it as brought back: `flush` does that for a row
/// that is there but counts as deleted.
fn bring_back(conn: &Connection, t: &str, id: &Value, h: &str) -> Result<()> {
    let back = stamp(conn, t, id, "+")?.unwrap_or_default();
    raise(conn, t, id, "-", h.max(&back))?;
    tell(conn, t, id, "*")?;
    for (child, child_pk) in TABLES {
        for (col, _, optional) in parents(conn, child)?.into_iter().filter(|p| p.1 == t) {
            for kid in children(conn, (child, child_pk), &col, id)? {
                if optional {
                    tell(conn, child, &kid, &col)?;
                } else {
                    bring_back(conn, child, &kid, h)?;
                }
            }
        }
    }
    Ok(())
}

/// Empties the columns that point at a deleted row and may be empty, as deleting that row does.
/// Returns whether there were any.
fn clear_optional(
    conn: &Connection,
    t: &str,
    id: &Value,
    set: &mut Map<String, Json>,
) -> Result<bool> {
    let mut any = false;
    for (col, parent, _) in parents(conn, t)?.into_iter().filter(|p| p.2) {
        if let Some(v) = set.get_mut(&col).filter(|v| !v.is_null())
            && dead(conn, &parent, &from_json(v))?
        {
            *v = Json::Null;
            tell(conn, t, id, &col)?;
            any = true;
        }
    }
    Ok(any)
}
