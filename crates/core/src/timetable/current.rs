//! Which classes count. A timetable imported on two computers before they synced leaves both
//! sets in the table; the newest import wins whole. Each import notes the ids it gave out in a
//! synced setting: `KEY` for one that replaced the timetable, one `ADDED…` for each file added to
//! it, so files added on two computers both stay.

use rusqlite::Connection;

use crate::{Result, settings};

const KEY: &str = "timetable.import";
const ADDED: &str = "timetable.added.";

fn condition(text: &str) -> Option<String> {
    let (first, last) = text.split_once('-')?;
    let (first, last): (i64, i64) = (first.parse().ok()?, last.parse().ok()?);
    Some(format!("id BETWEEN {first} AND {last}"))
}

/// The SQL condition for the classes that count: those of the noted imports. All of them when
/// none of those is there: imported before Bagel noted it, or since by an older Bagel on another
/// computer.
pub(super) fn only(conn: &Connection) -> Result<String> {
    Ok(noted(conn)?.unwrap_or_else(|| "1".into()))
}

fn noted(conn: &Connection) -> Result<Option<String>> {
    let mut st = conn
        .prepare("SELECT value FROM settings WHERE key = ?1 OR substr(key, 1, length(?2)) = ?2")?;
    let texts: Vec<String> = st
        .query_map([KEY, ADDED], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    let all: Vec<String> = texts.iter().filter_map(|t| condition(t)).collect();
    if all.is_empty() {
        return Ok(None);
    }
    let sql = format!("({})", all.join(" OR "));
    let any = format!("SELECT EXISTS (SELECT 1 FROM classes WHERE {sql})");
    Ok(conn
        .query_row(&any, [], |r| r.get(0))
        .map(|any: bool| any.then_some(sql))?)
}

/// How many classes there are.
pub fn count(conn: &Connection) -> Result<usize> {
    let sql = format!("SELECT count(*) FROM classes WHERE {}", only(conn)?);
    let n: i64 = conn.query_row(&sql, [], |r| r.get(0))?;
    Ok(usize::try_from(n).unwrap_or(0))
}

/// Before an import writes its classes. Returns an id older than any of theirs.
pub(super) fn begin(conn: &Connection, add: bool) -> Result<i64> {
    if !add {
        conn.execute("DELETE FROM classes", [])?;
    } else if noted(conn)?.is_none() {
        // the ones there go on counting beside the new
        let sql = "SELECT min(id) || '-' || max(id) FROM classes";
        let all: Option<String> = conn.query_row(sql, [], |r| r.get(0))?;
        settings::set(conn, KEY, all.as_deref())?;
    }
    Ok(crate::db::new_id())
}

/// After it: leaves out what was there already, and notes the ids. Returns how many are new.
pub(super) fn finish(conn: &Connection, add: bool, first: i64) -> Result<usize> {
    if add {
        conn.execute(
            &format!(
                "DELETE FROM classes WHERE id > ?1 AND EXISTS (SELECT 1 FROM
                   (SELECT * FROM classes WHERE {}) k WHERE k.title = classes.title
                     AND k.location IS classes.location AND k.starts = classes.starts AND k.ends = classes.ends)",
                only(conn)?
            ),
            [first],
        )?;
    } else {
        conn.execute(
            "DELETE FROM settings WHERE substr(key, 1, length(?1)) = ?1",
            [ADDED],
        )?;
    }
    let (n, last): (i64, Option<i64>) = conn.query_row(
        "SELECT count(*), max(id) FROM classes WHERE id > ?1",
        [first],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    if let Some(last) = last {
        let key = if add {
            format!("{ADDED}{first}")
        } else {
            KEY.into()
        };
        settings::set(conn, &key, Some(&format!("{first}-{last}")))?;
    }
    Ok(usize::try_from(n).unwrap_or(0))
}
