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

/// The tables behind each area. Its place in this list is part of `rowid`: add at the end.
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
    for (n, (area, table)) in AREAS.into_iter().enumerate() {
        conn.execute_batch(&format!(
            "DELETE FROM search_index WHERE area = '{area}' AND row_id NOT IN (SELECT id FROM {table});
             CREATE TEMP TRIGGER IF NOT EXISTS search_d_{table} AFTER DELETE ON main.{table} BEGIN
               DELETE FROM search_index WHERE rowid = OLD.id * 16 + {n}; END;"
        ))?;
    }
    Ok(())
}

/// Where a row's text is in the index. The index looks up nothing else without reading all of it,
/// which made each save and each synced row slower with every Library item.
fn rowid(area: &str, row_id: i64) -> i64 {
    let n = AREAS.iter().position(|(a, _)| *a == area).unwrap_or(15);
    row_id * 16 + i64::try_from(n).unwrap_or(15)
}

pub(crate) fn remove(conn: &Connection, area: &str, row_id: i64) -> Result<()> {
    conn.prepare_cached("DELETE FROM search_index WHERE rowid = ?1")?
        .execute([rowid(area, row_id)])?;
    Ok(())
}

/// Text as the index keeps it, and queries too, so that a word is found however it was typed or
/// copied: accents composed, small letters, one kind of dash and of quotes.
fn plain(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in nfc(text).chars().flat_map(char::to_lowercase) {
        let c = match c {
            '\u{2010}'..='\u{2015}' | '\u{2212}' => '-',
            '\u{2018}'..='\u{201b}' | '`' | '\u{b4}' | '\u{2032}' => '\'',
            '\u{201c}'..='\u{201f}' | '\u{2033}' => '"',
            c => c,
        };
        // `--` is how TeX writes a dash
        if c != '-' || !out.ends_with('-') {
            out.push(c);
        }
    }
    out
}

/// The words of a `plain` query, without the marks around them.
fn words(query: &str) -> impl Iterator<Item = &str> {
    query
        .split(|c: char| c.is_whitespace() || "，。、；：！？（）《》".contains(c))
        .map(|w| w.trim_matches([',', ';']))
        .filter(|w| !w.is_empty())
}

pub fn index(conn: &Connection, area: &str, row_id: i64, text: &str) -> Result<()> {
    remove(conn, area, row_id)?;
    conn.prepare_cached(
        "INSERT INTO search_index (rowid, area, row_id, text) VALUES (?1, ?2, ?3, ?4)",
    )?
    .execute(params![rowid(area, row_id), area, row_id, plain(text)])?;
    Ok(())
}

/// Writes an older Bagel's index again, once: its text was kept as it was typed, and at first its
/// rows under numbers of their own. The setting is this device's own, as the index is: `ui.` settings
/// don't sync.
pub(crate) fn renew_old(conn: &Connection) -> Result<()> {
    const DONE: &str = "ui.search_rows";
    const FORM: &str = "2";
    if settings::get(conn, DONE)?.as_deref() == Some(FORM) {
        return Ok(());
    }
    let tx = conn.unchecked_transaction()?;
    let rows: Vec<(String, i64, String)> = tx
        .prepare("SELECT area, row_id, text FROM search_index ORDER BY rowid")?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
        .collect::<rusqlite::Result<_>>()?;
    tx.execute("DELETE FROM search_index", [])?;
    for (area, id, text) in rows {
        index(&tx, &area, id, &text)?;
    }
    settings::set(&tx, "ui.search_nfc", None)?;
    settings::set(&tx, DONE, Some(FORM))?;
    Ok(tx.commit()?)
}

/// The title a hit is shown with. An unlabelled link has none here: its file name ends its text.
const TITLE: &str = "CASE area
    WHEN 'course' THEN (SELECT CASE WHEN term_id IS NULL THEN name ELSE code || ' ' || name END
                        FROM courses WHERE id = row_id)
    WHEN 'assessment' THEN (SELECT title FROM assessments WHERE id = row_id)
    WHEN 'library' THEN (SELECT title FROM library_items WHERE id = row_id)
    WHEN 'link' THEN (SELECT label FROM links WHERE id = row_id)
    WHEN 'cv_entry' THEN (SELECT title FROM cv_entries WHERE id = row_id)
    WHEN 'cv_skill' THEN (SELECT name FROM cv_skills WHERE id = row_id)
    WHEN 'person' THEN (SELECT name FROM people WHERE id = row_id)
    WHEN 'letter' THEN (SELECT 'Letter from ' || p.name FROM letters l
                        JOIN people p ON p.id = l.referee_id WHERE l.id = row_id)
    WHEN 'application' THEN (SELECT title FROM applications WHERE id = row_id)
    END";

/// How well a title answers a query: 0 starts with it, 1 has every word, 2 neither (the
/// match is in the notes or another field).
pub fn title_rank(title: &str, query: &str) -> u8 {
    let (title, query) = (plain(title), plain(query));
    if title.starts_with(query.trim()) {
        0
    } else if words(&query).all(|w| title.contains(w)) {
        1
    } else {
        2
    }
}

/// Rows that hold every word of the query, in any order: matches in the title first, then the
/// index's own order.
pub fn search(conn: &Connection, query: &str) -> Result<Vec<Hit>> {
    let query = plain(query);
    // the trigram index answers words of three letters or more; shorter ones are checked by LIKE
    let (long, short): (Vec<&str>, Vec<&str>) = words(&query).partition(|w| w.chars().count() >= 3);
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
        "SELECT area, row_id, text, {TITLE} FROM search_index WHERE {} ORDER BY {order}",
        tests.join(" AND ")
    ))?;
    let mut hits = stmt
        .query_map(rusqlite::params_from_iter(args), |r| {
            let (text, title): (String, Option<String>) = (r.get(2)?, r.get(3)?);
            let title = title.unwrap_or_else(|| crate::links::file_name(&text).to_owned());
            let hit = Hit {
                area: r.get(0)?,
                row_id: r.get(1)?,
            };
            Ok((title_rank(&title, &query), hit))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    hits.sort_by_key(|(rank, _)| *rank);
    Ok(hits.into_iter().map(|(_, hit)| hit).collect())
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
        // dashes, quotes and marks as someone types them
        index(&conn, "library", 6, "Navier–Stokes, Young’s modulus É").unwrap();
        for q in [
            "navier-stokes",
            "Navier--Stokes,",
            "young's",
            "stokes； young’s",
            "é",
        ] {
            assert_eq!(ids(q), vec![6], "{q}");
        }
        // stored by an older Bagel as it was typed: put right when the file is opened, once
        conn.execute_batch(
            "INSERT INTO search_index (area, row_id, text) VALUES ('course', 5, 'Go\u{308}del again');
             DELETE FROM settings WHERE key = 'ui.search_rows'",
        )
        .unwrap();
        assert_eq!(ids("Gödel again"), Vec::<i64>::new());
        renew_old(&conn).unwrap();
        assert_eq!(ids("Gödel again"), vec![5]);
        // under its own number from then on
        index(&conn, "course", 5, "Renamed").unwrap();
        assert_eq!(ids("Gödel again"), Vec::<i64>::new());
        assert_eq!(ids("Renamed"), vec![5]);
        // re-indexing replaces the row
        index(&conn, "library", 3, "Concrete").unwrap();
        assert_eq!(ids("steel"), Vec::<i64>::new());
        // rows an older Bagel left behind go on the next open
        install(&conn).unwrap();
        assert_eq!(ids("beam"), Vec::<i64>::new());
    }

    #[test]
    fn a_deleted_row_leaves_and_its_number_in_another_area_stays() {
        let conn = db::open_in_memory().unwrap();
        let term = crate::courses::add_term(&conn, "Year 1", "S1", None, None).unwrap();
        for (area, table) in AREAS {
            index(&conn, area, term, "concrete").unwrap();
            // found by its number: reading the whole index at each delete is what made this slow
            let trigger: String = conn
                .query_row(
                    "SELECT sql FROM sqlite_temp_master WHERE name = 'search_d_' || ?1
                     UNION ALL SELECT sql FROM sqlite_master WHERE name = 'search_d_' || ?1",
                    [table],
                    |r| r.get(0),
                )
                .unwrap();
            assert!(trigger.contains("WHERE rowid ="), "{trigger}");
        }
        conn.execute(
            "INSERT INTO courses (id, term_id, code, name, credits) VALUES (?1, ?1, 'A', 'A', 3)",
            [term],
        )
        .unwrap();
        conn.execute("DELETE FROM courses WHERE id = ?1", [term])
            .unwrap();
        let hits = search(&conn, "concrete").unwrap();
        assert_eq!(hits.len(), AREAS.len() - 1);
        assert!(hits.iter().all(|h| h.area != "course"));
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

    #[test]
    fn title_ranks() {
        assert_eq!(title_rank("Quiz 2", "quiz"), 0);
        assert_eq!(title_rank("COMP1010 Quiz 2", "quiz comp"), 1);
        assert_eq!(title_rank("Essay", "quiz"), 2);
        assert_eq!(title_rank("Add course", "course add"), 1);
        assert_eq!(title_rank("Go\u{308}del seminar", "gödel"), 0);
        // nothing typed: every command shows, in its own order
        assert_eq!(title_rank("Go to Today", ""), 0);
    }

    /// The palette looks up only the first hits, so an older row with the letters somewhere in its
    /// notes must not come before a title.
    #[test]
    fn title_matches_come_first() {
        let conn = db::open_in_memory().unwrap();
        for id in 1..=50 {
            conn.execute(
                "INSERT INTO library_items (id, kind, title) VALUES (?1, 'book', 'Handbook')",
                [id],
            )
            .unwrap();
            index(&conn, "library", id, "Handbook, the main quiz email").unwrap();
        }
        conn.execute(
            "INSERT INTO people (id, name) VALUES (60, 'Dr Ai Quiz'), (61, 'Ai Example')",
            [],
        )
        .unwrap();
        index(&conn, "person", 60, "Dr Ai Quiz").unwrap();
        index(&conn, "person", 61, "Ai Example").unwrap();
        // a link without a label is named by its file
        index(&conn, "link", 70, "/work/main/ai notes.txt").unwrap();
        let first = |q, n| -> Vec<i64> {
            let hits = search(&conn, q).unwrap();
            assert!(hits.len() > 50, "{q}");
            hits.iter().take(n).map(|h| h.row_id).collect()
        };
        assert_eq!(first("AI", 4), vec![61, 70, 60, 1]);
        assert_eq!(first("quiz", 1), vec![60]);
    }
}
