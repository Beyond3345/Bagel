//! Rows another device removed, kept 30 days for Restore: listed with what went with them, and put
//! back together.

use std::collections::HashMap;

use rusqlite::types::Value;
use rusqlite::{Connection, params};
use serde_json::{Map, Value as Json};

use super::reindex::reindex;
use super::words::{name, noun};
use super::{Op, apply, capture};
use crate::{Error, Result};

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

/// Something another device removed, with all that went with it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Removed {
    pub id: i64,
    pub table: String,
    /// "COMP1080 · Quiz 1"
    pub name: String,
    /// "assessment, with 3 steps and 1 link"
    pub what: String,
    pub at: String,
}

/// One saved row: its table and key, what it belongs to (as `key_of` writes it), and when it was
/// removed, to the millisecond.
struct Saved {
    id: i64,
    table: String,
    key: String,
    parents: Vec<String>,
    ms: Option<String>,
    at: String,
}

fn key_of(t: &str, id: &Json) -> String {
    format!("{t} {id}")
}

/// Everything saved, newest first, without reading the files in it.
fn saved(conn: &Connection) -> Result<Vec<Saved>> {
    let mut out = Vec::new();
    for (t, _) in capture::TABLES {
        let owners: Vec<(String, String, bool)> = (apply::parents(conn, t)?.into_iter())
            .filter(|(_, _, optional)| !optional)
            .collect();
        let columns: Vec<String> = owners
            .iter()
            .map(|(c, ..)| format!(", json_extract(data, '$.{c}')"))
            .collect();
        // `substr` of a stamp is its time: a course and its work go under stamps that differ only
        // in the count after it
        let mut st = conn.prepare(&format!(
            "SELECT r.id, r.row_id, r.at, (SELECT substr(f.hlc, 1, 12) FROM sync_fields f
                WHERE f.tbl = r.tbl AND f.id = r.row_id AND f.col = '-'){}
             FROM sync_removed r WHERE r.tbl = ?1",
            columns.concat()
        ))?;
        let mut rows = st.query([t])?;
        while let Some(r) = rows.next()? {
            let mut parents = Vec::new();
            for (i, (_, parent, _)) in owners.iter().enumerate() {
                let v = capture::to_json(r.get(4 + i)?);
                if !v.is_null() {
                    parents.push(key_of(parent, &v));
                }
            }
            out.push(Saved {
                id: r.get(0)?,
                table: t.into(),
                key: key_of(t, &capture::to_json(r.get(1)?)),
                parents,
                at: r.get(2)?,
                ms: r.get(3)?,
            });
        }
    }
    out.sort_by_key(|s| std::cmp::Reverse(s.id));
    Ok(out)
}

/// For each row, the place in `all` of one it went with, if that is there.
fn went_with(all: &[Saved]) -> Vec<Option<usize>> {
    let at: HashMap<&str, usize> = (all.iter().enumerate())
        .map(|(i, s)| (s.key.as_str(), i))
        .collect();
    all.iter()
        .map(|s| {
            let places = s.parents.iter().filter_map(|p| at.get(p.as_str()).copied());
            places.into_iter().find(|&i| all[i].ms == s.ms)
        })
        .collect()
}

fn top(with: &[Option<usize>], mut i: usize) -> usize {
    while let Some(up) = with[i] {
        i = up;
    }
    i
}

/// Rows that have no meaning to put back alone: bands go and come with their grading system, a
/// tick with its application, classes with the next import.
fn silent(t: &str) -> bool {
    matches!(
        t,
        "grade_bands" | "classes" | "settings" | "application_items"
    )
}

/// What another device removed in the last 30 days, newest first. What went with a row (a
/// course's assessments) is counted there, not listed.
pub fn removed(conn: &Connection) -> Result<Vec<Removed>> {
    let all = saved(conn)?;
    let with = went_with(&all);
    let mut kids: HashMap<usize, Vec<(&str, usize)>> = HashMap::new();
    for (i, s) in all.iter().enumerate().filter(|(i, _)| with[*i].is_some()) {
        let counts = kids.entry(top(&with, i)).or_default();
        match counts.iter_mut().find(|(t, _)| *t == s.table) {
            _ if silent(&s.table) => {}
            Some((_, n)) => *n += 1,
            None => counts.push((&s.table, 1)),
        }
    }
    let mut out = Vec::new();
    for (i, s) in all.iter().enumerate() {
        if with[i].is_some() || silent(&s.table) {
            continue;
        }
        let row: Value = conn.query_row(
            "SELECT row_id FROM sync_removed WHERE id = ?1",
            [s.id],
            |r| r.get(0),
        )?;
        let mut counts = kids.remove(&i).unwrap_or_default();
        counts.sort_by_key(|(t, _)| capture::TABLES.iter().position(|(x, _)| x == t));
        let parts: Vec<String> = counts
            .iter()
            .map(|(t, n)| format!("{n} {}", noun(t, *n)))
            .collect();
        let kind = noun(&s.table, 1);
        let what = match parts.split_last() {
            Some((last, [])) => format!("{kind}, with {last}"),
            Some((last, more)) => format!("{kind}, with {} and {last}", more.join(", ")),
            None => kind,
        };
        out.push(Removed {
            id: s.id,
            table: s.table.clone(),
            name: name(conn, &s.table, &row)?,
            what,
            at: s.at.clone(),
        });
    }
    Ok(out)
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

/// Under this name a removed row's saved copy has the rows that only mentioned it, whose column
/// its deletion emptied: a course's classes, the CV record made from an assessment.
const LOOSE: &str = "loose";

type Loose = HashMap<String, Vec<(String, Json, String)>>;

/// Those rows for everything `ops` remove. Looked up first: a sender tells of the emptied columns
/// before the deletion.
pub(super) fn loose(conn: &Connection, ops: &[Op]) -> Result<Loose> {
    let mut out = Loose::new();
    if !ops.iter().any(|op| op.del) {
        return Ok(out);
    }
    let mut points: Vec<(&str, &str, String, String, bool)> = Vec::new();
    for (child, pk) in capture::TABLES {
        for (col, parent, optional) in apply::parents(conn, child)? {
            points.push((child, pk, col, parent, optional));
        }
    }
    let mut todo: Vec<(String, Json)> = ops
        .iter()
        .filter(|op| op.del)
        .map(|op| (op.t.clone(), op.id.clone()))
        .collect();
    while let Some((t, id)) = todo.pop() {
        if out.contains_key(&key_of(&t, &id)) {
            continue;
        }
        let mut found = Vec::new();
        for (child, pk, col, _, optional) in points.iter().filter(|p| p.3 == t) {
            for kid in apply::children(conn, (child, pk), col, &capture::from_json(&id))? {
                let kid = capture::key_json(&kid);
                if *optional {
                    found.push(((*child).to_owned(), kid, col.clone()));
                } else {
                    todo.push(((*child).to_owned(), kid));
                }
            }
        }
        out.insert(key_of(&t, &id), found);
    }
    Ok(out)
}

/// Writes them into the rows saved after `since`, once they are removed.
pub(super) fn keep_loose(conn: &Connection, loose: &Loose, since: i64) -> Result<()> {
    if loose.values().all(Vec::is_empty) {
        return Ok(());
    }
    let mut st = conn.prepare("SELECT id, tbl, row_id FROM sync_removed WHERE id > ?1")?;
    let rows: Vec<(i64, String, Value)> = st
        .query_map([since], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
        .collect::<rusqlite::Result<_>>()?;
    for (id, t, row) in rows {
        let found = loose.get(&key_of(&t, &capture::key_json(&row)));
        if let Some(found) = found.filter(|f| !f.is_empty()) {
            conn.execute(
                &format!("UPDATE sync_removed SET data = json_set(data, '$.{LOOSE}', json(?2)) WHERE id = ?1"),
                params![id, serde_json::to_string(found).unwrap_or_default()],
            )?;
        }
    }
    Ok(())
}

/// Points those rows at it again, where they still point at nothing.
fn put_loose(conn: &Connection, id: &Value, saved: &Map<String, Json>) -> Result<()> {
    for (child, kid, col) in saved
        .get(LOOSE)
        .and_then(|l| serde_json::from_value::<Vec<(String, Json, String)>>(l.clone()).ok())
        .unwrap_or_default()
    {
        let table = capture::TABLES.iter().find(|(x, _)| *x == child);
        let Some((t, pk)) =
            table.filter(|_| col.bytes().all(|b| b.is_ascii_lowercase() || b == b'_'))
        else {
            continue;
        };
        conn.execute(
            &format!("UPDATE main.{t} SET \"{col}\" = ?1 WHERE {pk} = ?2 AND \"{col}\" IS NULL"),
            params![id, capture::from_json(&kid)],
        )?;
    }
    Ok(())
}

enum Back {
    Done,
    /// What it belongs to isn't there.
    Alone,
    /// Something else has its name.
    Taken,
}

/// Restore: puts a removed row back under its own id, with all that went with it. The next flush
/// says they were brought back, which beats the deletion on every device. Returns what the user
/// should know, if anything.
pub fn restore(conn: &Connection, removed_id: i64) -> Result<Option<String>> {
    let all = saved(conn)?;
    let with = went_with(&all);
    let Some(first) = all.iter().position(|s| s.id == removed_id) else {
        return Ok(None); // back already, or gone for good
    };
    let tx = conn.unchecked_transaction()?;
    match put_back(&tx, removed_id)? {
        Back::Done => {}
        Back::Alone => {
            return Err(Error::Rule(
                "This can't be restored on its own: what it belonged to is gone too. Restore that first.".into(),
            ));
        }
        Back::Taken => {
            return Err(Error::Rule(
                "Something else has this name now. Rename that first, then restore this.".into(),
            ));
        }
    }
    let under = |mut i: usize| loop {
        match with[i] {
            Some(up) if up == first => return true,
            Some(up) => i = up,
            None => return false,
        }
    };
    // a row can wait for another of these; one that can't come back stays listed
    let mut rest: Vec<i64> = (0..all.len())
        .filter(|&i| under(i))
        .map(|i| all[i].id)
        .collect();
    loop {
        let before = rest.len();
        let mut wait = Vec::new();
        for id in rest {
            if !matches!(put_back(&tx, id)?, Back::Done) {
                wait.push(id);
            }
        }
        rest = wait;
        if rest.is_empty() || rest.len() == before {
            break;
        }
    }
    tx.commit()?;
    folder_note(conn, &all[first])
}

/// A course's folder went to the Trash of the computer that removed the course, not here.
fn folder_note(conn: &Connection, s: &Saved) -> Result<Option<String>> {
    let course = s
        .key
        .strip_prefix("courses ")
        .and_then(|id| id.parse().ok());
    let Some(course) = course else {
        return Ok(None);
    };
    Ok(crate::files::gone(conn, course)?.map(|_| {
        "Restored. Its folder isn't in the University folder: it may be in the Trash of the computer that removed it.".into()
    }))
}

fn put_back(tx: &Connection, removed_id: i64) -> Result<Back> {
    let (t, id, data): (String, Value, String) = tx.query_row(
        "SELECT tbl, row_id, data FROM sync_removed WHERE id = ?1",
        [removed_id],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
    )?;
    let Some(&(t, pk)) = capture::TABLES.iter().find(|(x, _)| *x == t) else {
        return Ok(Back::Done);
    };
    let known = capture::columns(tx, t)?;
    let saved: Map<String, Json> = serde_json::from_str(&data).unwrap_or_default();
    let mut set = saved.clone();
    set.retain(|c, _| c != pk && known.contains(c));
    // already back (restored on another computer, or added again under the same name)?
    if capture::read_row(tx, t, pk, &id, &[pk.to_owned()])?.is_none() {
        for (col, parent, optional) in apply::parents(tx, t)? {
            let Some(v) = set.get_mut(&col).filter(|v| !v.is_null()) else {
                continue;
            };
            if capture::read_row(tx, &parent, "id", &capture::from_json(v), &["id".into()])?
                .is_some()
            {
                continue;
            }
            if !optional {
                return Ok(Back::Alone);
            }
            *v = Json::Null;
        }
        match apply::insert(tx, t, pk, &id, &set) {
            Err(e) if apply::broke(&e, "UNIQUE") => return Ok(Back::Taken),
            r => r?,
        }
        put_place(tx, t, &id, Some(&saved))?;
        put_loose(tx, &id, &saved)?;
        reindex(tx, t, &id)?;
        if t == "courses" {
            crate::timetable::relink(tx)?;
        }
    }
    tx.execute(
        "DELETE FROM sync_removed WHERE tbl = ?1 AND row_id = ?2",
        params![t, id],
    )?;
    Ok(Back::Done)
}
