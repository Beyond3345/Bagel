//! One thing listed twice because two computers added it before they synced: the same reference on
//! one assessment, or one entry of a `.bib` read into two items. The older row always stays,
//! whatever is written on either: every computer picks the same one, and what the other had goes
//! to it.

use rusqlite::{Connection, params};

use super::{item, join_keywords, merge_keywords, opt, own_file, reindex};
use crate::Result;

/// Leaves one use of an item at each course and assessment.
pub(crate) fn join_uses(conn: &Connection) -> Result<()> {
    let mut st = conn.prepare(
        "SELECT k.id, o.id, k.item_id FROM library_uses k JOIN library_uses o
            ON o.item_id = k.item_id AND o.course_id IS k.course_id
           AND o.assessment_id IS k.assessment_id AND o.id > k.id
          WHERE NOT EXISTS (SELECT 1 FROM library_uses x WHERE x.item_id = k.item_id
             AND x.course_id IS k.course_id AND x.assessment_id IS k.assessment_id AND x.id < k.id)
          ORDER BY k.id, o.id",
    )?;
    let twice: Vec<(i64, i64, i64)> = st
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
        .collect::<rusqlite::Result<_>>()?;
    for (kept, other, item) in twice {
        conn.execute(
            "UPDATE library_uses SET
               cite_key = CASE WHEN library_uses.bib_file IS NULL AND o.bib_file IS NOT NULL
                 THEN o.cite_key ELSE coalesce(library_uses.cite_key, o.cite_key) END,
               entry = CASE WHEN library_uses.bib_file IS NULL THEN o.entry
                 ELSE library_uses.entry END,
               bib_file = coalesce(library_uses.bib_file, o.bib_file),
               in_bib = CASE WHEN library_uses.bib_file IS NULL THEN o.in_bib
                 WHEN library_uses.bib_file = o.bib_file THEN max(library_uses.in_bib, o.in_bib)
                 ELSE library_uses.in_bib END
             FROM library_uses o WHERE library_uses.id = ?1 AND o.id = ?2",
            [kept, other],
        )?;
        conn.execute("DELETE FROM library_uses WHERE id = ?1", [other])?;
        reindex(conn, item)?;
    }
    Ok(())
}

/// What was written on `from`, an item that is another copy of `kept`, goes to `kept`.
pub(crate) fn hand_over(
    conn: &Connection,
    kept: i64,
    notes: Option<&str>,
    file: Option<&str>,
) -> Result<()> {
    let has = item(conn, kept)?.notes.unwrap_or_default();
    let more = notes.unwrap_or_default().trim();
    let both = if has.contains(more) {
        has
    } else if more.contains(&has) {
        more.to_owned()
    } else {
        format!("{has}\n\nFrom the other copy:\n{more}")
    };
    conn.execute(
        "UPDATE library_items SET notes = ?2, file_path = coalesce(file_path, ?3)
          WHERE id = ?1 AND (notes IS NOT ?2 OR (file_path IS NULL AND ?3 IS NOT NULL))",
        params![kept, opt(Some(&both)), file],
    )?;
    reindex(conn, kept)
}

/// Makes `other` one with `kept`, wherever it is used.
pub(super) fn fold(conn: &Connection, kept: i64, other: i64) -> Result<()> {
    let (k, o) = (item(conn, kept)?, item(conn, other)?);
    let words = k.keywords.iter().chain(&o.keywords);
    conn.execute(
        "UPDATE library_items SET url = ?2, keywords = ?3 WHERE id = ?1",
        params![
            kept,
            k.url.or(o.url),
            join_keywords(&merge_keywords(words.map(String::as_str)))
        ],
    )?;
    let file: Option<String> = conn.query_row(
        "SELECT file_path FROM library_items WHERE id = ?1",
        [other],
        |r| r.get(0),
    )?;
    if k.file.is_none() {
        super::set_own_file(conn, kept, own_file(conn, other)?.as_deref())?;
    }
    hand_over(conn, kept, o.notes.as_deref(), file.as_deref())?;
    conn.execute(
        "UPDATE library_uses SET item_id = ?1 WHERE item_id = ?2",
        [kept, other],
    )?;
    join_uses(conn)?;
    super::remove_item(conn, other)
}
