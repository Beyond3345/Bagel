//! Search over `search_index`: FTS5 trigram for three or more characters, `LIKE` below that,
//! because a trigram index finds nothing for a two-character word such as 功課.

use rusqlite::{Connection, params};

use crate::Result;

/// A hit: the area (`course`, `assessment`, `library`, ...) and the row id in that area.
#[derive(Debug, PartialEq, Eq)]
pub struct Hit {
    pub area: String,
    pub row_id: i64,
}

/// The tables behind each area.
const AREAS: [(&str, &str); 9] = [
    ("course", "courses"),
    ("assessment", "assessments"),
    ("link", "links"),
    ("library", "library_items"),
    ("cv_skill", "cv_skills"),
    ("cv_entry", "cv_entries"),
    ("person", "people"),
    ("letter", "letters"),
    ("application", "applications"),
];

/// A deleted row takes its search text with it, also when its parent's deletion took the row.
/// TEMP triggers, made on every open like sync's: a migration that rebuilds a table would drop
/// lasting ones. Rows orphaned by an older Bagel go here too.
pub(crate) fn install(conn: &Connection) -> Result<()> {
    for (area, table) in AREAS {
        conn.execute_batch(&format!(
            "DELETE FROM search_index WHERE area = '{area}' AND row_id NOT IN (SELECT id FROM {table});
             CREATE TEMP TRIGGER IF NOT EXISTS search_d_{table} AFTER DELETE ON main.{table} BEGIN
               DELETE FROM search_index WHERE area = '{area}' AND row_id = OLD.id; END;"
        ))?;
    }
    Ok(())
}

pub fn index(conn: &Connection, area: &str, row_id: i64, text: &str) -> Result<()> {
    conn.execute(
        "DELETE FROM search_index WHERE area = ?1 AND row_id = ?2",
        params![area, row_id],
    )?;
    conn.execute(
        "INSERT INTO search_index (area, row_id, text) VALUES (?1, ?2, ?3)",
        params![area, row_id, text],
    )?;
    Ok(())
}

pub fn search(conn: &Connection, query: &str) -> Result<Vec<Hit>> {
    let q = query.trim();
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
        // re-indexing replaces the row
        index(&conn, "library", 3, "Concrete").unwrap();
        assert_eq!(ids("steel"), Vec::<i64>::new());
        // rows an older Bagel left behind go on the next open
        install(&conn).unwrap();
        assert_eq!(ids("beam"), Vec::<i64>::new());
    }
}
