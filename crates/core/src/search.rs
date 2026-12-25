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

/// Rows that hold every word of the query, in any order, best match first.
pub fn search(conn: &Connection, query: &str) -> Result<Vec<Hit>> {
    // the trigram index answers words of three letters or more; shorter ones are checked by LIKE
    let (long, short): (Vec<&str>, Vec<&str>) = query
        .split_whitespace()
        .partition(|w| w.chars().count() >= 3);
    let mut tests = Vec::new();
    let mut args = Vec::new();
    if !long.is_empty() {
        tests.push("search_index MATCH ?");
        let quoted: Vec<String> = long
            .iter()
            .map(|w| format!("\"{}\"", w.replace('"', "\"\"")))
            .collect();
        args.push(quoted.join(" AND "));
    }
    for w in &short {
        tests.push(r"text LIKE ? ESCAPE '\'");
        let escaped = w
            .replace('\\', r"\\")
            .replace('%', r"\%")
            .replace('_', r"\_");
        args.push(format!("%{escaped}%"));
    }
    if tests.is_empty() {
        return Ok(Vec::new());
    }
    let order = if long.is_empty() { "rowid" } else { "rank" };
    let mut stmt = conn.prepare(&format!(
        "SELECT area, row_id FROM search_index WHERE {} ORDER BY {order}",
        tests.join(" AND ")
    ))?;
    let hits = stmt
        .query_map(rusqlite::params_from_iter(args), |r| {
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
    }

    #[test]
    fn every_word_in_any_order() {
        let conn = db::open_in_memory().unwrap();
        index(&conn, "assessment", 1, "COMP1010 Quiz 2 week 9").unwrap();
        index(&conn, "assessment", 2, "COMP1010 Essay").unwrap();
        index(&conn, "library", 3, "Structural analysis Hibbeler").unwrap();
        let ids = |q| {
            let mut v: Vec<_> = search(&conn, q).unwrap().iter().map(|h| h.row_id).collect();
            v.sort_unstable();
            v
        };
        assert_eq!(ids("comp quiz"), vec![1]);
        assert_eq!(ids("quiz COMP"), vec![1]);
        assert_eq!(ids("hibbeler structural"), vec![3]);
        // words of one or two letters narrow the rest, or stand alone
        assert_eq!(ids("quiz 2"), vec![1]);
        assert_eq!(ids("quiz 3"), Vec::<i64>::new());
        assert_eq!(ids("9 2"), vec![1]);
        assert_eq!(ids("comp"), vec![1, 2]);
        assert_eq!(ids("comp hibbeler"), Vec::<i64>::new());
    }
}
