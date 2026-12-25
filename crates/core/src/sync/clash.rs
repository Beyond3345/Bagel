//! Two rows with one name, added on two devices before they synced: the one with the larger id
//! gets " (2)" (" (3)"…). Every device makes the same choice, and the new name also goes out as
//! a change of its own, so devices that saw the rows in another order end up the same.

use rusqlite::types::Value;
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Map, Value as Json};

use super::apply::{Conflict, conflict, tell, update};
use super::capture::{from_json, read_row};
use super::reindex::reindex;
use crate::Result;

/// Names that must be unique, and the column they must be unique within.
const UNIQUE: [(&str, &str, Option<&str>); 3] = [
    ("terms", "name", Some("year")),
    ("courses", "code", Some("term_id")),
    ("cv_sections", "title", None),
];

/// Makes room for a row about to be written with the fields `win` over `current`: renames it (in
/// `win`) or the row in its way. `None` when no name is in the way.
pub(super) fn rename(
    conn: &Connection,
    (t, pk): (&str, &str),
    id: &Json,
    current: Option<&Map<String, Json>>,
    win: &mut Map<String, Json>,
) -> Result<Option<Conflict>> {
    let field = |c: &str| win.get(c).or_else(|| current.and_then(|r| r.get(c)));
    let Some(&(_, col, within)) = UNIQUE.iter().find(|(x, ..)| *x == t) else {
        return Ok(None);
    };
    let (Some(mine), Some(name)) = (id.as_i64(), field(col).and_then(Json::as_str)) else {
        return Ok(None);
    };
    let name = name.to_owned();
    let scope = within.and_then(field).map_or(Value::Null, from_json);
    // who has the name now, `but` aside
    let holder = |n: &str, but: i64| -> Result<Option<i64>> {
        Ok(conn
            .query_row(
                &format!(
                    "SELECT {pk} FROM main.{t} WHERE \"{col}\" = ?1 AND {pk} <> ?2 AND {} IS ?3",
                    within.unwrap_or("NULL")
                ),
                params![n, but, scope],
                |r| r.get(0),
            )
            .optional()?)
    };
    let Some(other) = holder(&name, mine)? else {
        return Ok(None);
    };
    let row = mine.max(other);
    let mut free = None;
    for i in 2..100 {
        let n = format!("{name} ({i})");
        // a name the arriving row is about to give up is still taken
        if holder(&n, row)?.is_none() {
            free = Some(n);
            break;
        }
    }
    let Some(new) = free else { return Ok(None) };
    if row == mine {
        win.insert(col.to_owned(), Json::from(new.clone()));
    } else {
        let set = Map::from_iter([(col.to_owned(), Json::from(new.clone()))]);
        update(conn, t, pk, &Value::Integer(row), &set)?;
        reindex(conn, t, &Value::Integer(row))?;
    }
    tell(conn, t, &Value::Integer(row), col)?;
    Ok(Some(conflict(
        t,
        &Json::from(row),
        col,
        Json::from(new),
        Json::from(name),
    )))
}

/// The names from `rename` that are still there once the round is over. Two rows that swapped
/// names on another device clash only until the second one's change is applied: nothing was
/// lost, and there is no choice of this device to send.
pub(super) fn lasting(conn: &Connection, renamed: Vec<Conflict>) -> Result<Vec<Conflict>> {
    let mut out: Vec<Conflict> = Vec::new();
    let mut passing = Vec::new();
    for c in renamed {
        let id = from_json(&c.id);
        let now = read_row(conn, &c.table, "id", &id, std::slice::from_ref(&c.column))?;
        if now.and_then(|r| r.get(&c.column).cloned()).as_ref() == Some(&c.kept) {
            out.push(c);
        } else {
            passing.push(c);
        }
    }
    let same = |a: &Conflict, b: &Conflict| a.table == b.table && a.id == b.id;
    for c in passing.iter().filter(|c| !out.iter().any(|o| same(o, c))) {
        conn.execute(
            "DELETE FROM sync_dirty WHERE tbl = ?1 AND id = ?2 AND col = ?3",
            params![c.table, from_json(&c.id), c.column],
        )?;
    }
    Ok(out)
}
