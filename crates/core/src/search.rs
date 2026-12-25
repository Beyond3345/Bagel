//! Search over `search_index`: FTS5 trigram for three or more characters, `LIKE` below that,
//! because a trigram index finds nothing for a two-character word such as 功課.

use rusqlite::{Connection, params};

use crate::links::nfc;
use crate::{Result, settings};

/// A hit: the area (`course`, `assessment`, `library`, ...) and the row id in that area.
#[derive(Debug, PartialEq, Eq)]
pub struct Hit {
    pub area: String,
    pub row_id: i64,
}

/// Text and queries are both in NFC, so an accent is found however it was typed or copied.
pub fn index(conn: &Connection, area: &str, row_id: i64, text: &str) -> Result<()> {
    conn.execute(
        "DELETE FROM search_index WHERE area = ?1 AND row_id = ?2",
        params![area, row_id],
    )?;
    conn.execute(
        "INSERT INTO search_index (area, row_id, text) VALUES (?1, ?2, ?3)",
        params![area, row_id, nfc(text)],
    )?;
    Ok(())
}

/// Rewrites, once, the text an older Bagel stored as it was typed. The setting is this device's own, as
/// the index is: `ui.` settings don't sync.
pub(crate) fn compose_old(conn: &Connection) -> Result<()> {
    const DONE: &str = "ui.search_nfc";
    if settings::get(conn, DONE)?.is_some() {
        return Ok(());
    }
    let tx = conn.unchecked_transaction()?;
    let rows: Vec<(i64, String)> = tx
        .prepare("SELECT rowid, text FROM search_index")?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    for (id, text) in rows {
        let composed = nfc(&text);
        if composed != text {
            tx.execute(
                "UPDATE search_index SET text = ?2 WHERE rowid = ?1",
                params![id, composed],
            )?;
        }
    }
    settings::set(&tx, DONE, Some("1"))?;
    Ok(tx.commit()?)
}

pub fn search(conn: &Connection, query: &str) -> Result<Vec<Hit>> {
    let q = nfc(query.trim());
    if q.is_empty() {
        return Ok(Vec::new());
    }
    let (sql, arg) = if q.chars().count() >= 3 {
        (
            "SELECT area, row_id FROM search_index WHERE search_index MATCH ?1 ORDER BY rank",
            format!("\"{}\"", q.replace('"', "\"\"")),
        )
    } else {
        let escaped = q
            .replace('\\', r"\\")
            .replace('%', r"\%")
            .replace('_', r"\_");
        (
            r"SELECT area, row_id FROM search_index WHERE text LIKE ?1 ESCAPE '\' ORDER BY rowid",
            format!("%{escaped}%"),
        )
    };
    let mut stmt = conn.prepare(sql)?;
    let hits = stmt
        .query_map([arg], |r| {
            Ok(Hit {
                area: r.get(0)?,
                row_id: r.get(1)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    Ok(hits)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db;

    #[test]
    fn trigram_and_short_fallback() {
        let conn = db::open_in_memory().unwrap();
        index(&conn, "assessment", 1, "Structures 功課 two").unwrap();
        index(&conn, "assessment", 2, "Lab report: 100% beam test").unwrap();
        index(&conn, "library", 3, "Steel design handbook").unwrap();

        let ids = |q| {
            search(&conn, q)
                .unwrap()
                .into_iter()
                .map(|h| h.row_id)
                .collect::<Vec<_>>()
        };
        assert_eq!(ids("功課"), vec![1]);
        assert_eq!(ids("功"), vec![1]);
        assert_eq!(ids("beam"), vec![2]);
        assert_eq!(ids("STEEL"), vec![3]);
        assert_eq!(ids("%"), vec![2]);
        assert_eq!(ids("e\"x"), Vec::<i64>::new());
        assert_eq!(ids("  "), Vec::<i64>::new());
        // composed or not, an accent is the same letter
        index(&conn, "course", 4, "Go\u{308}del seminar").unwrap();
        assert_eq!((ids("Gödel"), ids("Go\u{308}del")), (vec![4], vec![4]));
        // stored by an older Bagel as it was typed: put right when the file is opened, once
        conn.execute_batch(
            "INSERT INTO search_index (area, row_id, text) VALUES ('course', 5, 'Go\u{308}del again');
             DELETE FROM settings WHERE key = 'ui.search_nfc'",
        )
        .unwrap();
        assert_eq!(ids("Gödel again"), Vec::<i64>::new());
        compose_old(&conn).unwrap();
        assert_eq!(ids("Gödel again"), vec![5]);
        // re-indexing replaces the row
        index(&conn, "library", 3, "Concrete").unwrap();
        assert_eq!(ids("steel"), Vec::<i64>::new());
    }
}
