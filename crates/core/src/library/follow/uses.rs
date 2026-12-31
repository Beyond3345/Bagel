//! The uses an assessment's `.bib` files gave it, and what becomes of those whose entry has gone.

use std::collections::HashSet;

use rusqlite::{Connection, params};

use super::{File, Known};
use crate::Result;
use crate::bibtex::{self, Entry, Identity};

/// A use whose entry was in a `.bib` at the last read, or before that.
#[allow(clippy::struct_field_names)] // `in_bib` is the column's name
pub(super) struct InBib {
    id: i64,
    pub(super) item: i64,
    pub(super) key: Option<String>,
    pub(super) file: String,
    /// The entry as that file had it; `None` when an older Bagel read it.
    entry: Option<String>,
    /// False once it had gone.
    pub(super) in_bib: bool,
}

impl InBib {
    /// The item, known by the entry this project has for it: another project's may differ.
    pub(super) fn known(&self, index: &[Known]) -> Option<Known> {
        let item = index.iter().find(|k| k.id == self.item)?;
        let own = self.entry.as_deref().map(bibtex::parse);
        Some(match own.and_then(|e| e.into_iter().next()) {
            Some(e) => Known::new(self.item, &e),
            None => item.clone(),
        })
    }

    /// Whether its file had just this entry.
    pub(super) fn has(&self, e: &Entry) -> bool {
        self.entry.as_deref() == Some(&e.raw)
    }

    pub(super) fn is_at(&self, file: &str, key: &str) -> bool {
        self.file == file && self.key.as_deref() == Some(key)
    }
}

/// Every one of an assessment's, those still in a file first.
pub(super) fn uses_of(conn: &Connection, assessment_id: i64) -> Result<Vec<InBib>> {
    let mut st = conn.prepare(
        "SELECT id, item_id, cite_key, bib_file, entry, in_bib FROM library_uses \
         WHERE assessment_id = ?1 AND bib_file IS NOT NULL ORDER BY in_bib DESC, id",
    )?;
    Ok(st
        .query_map([assessment_id], |r| {
            Ok(InBib {
                id: r.get(0)?,
                item: r.get(1)?,
                key: r.get(2)?,
                file: r.get(3)?,
                entry: r.get(4)?,
                in_bib: r.get(5)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?)
}

/// Whether another assessment's `.bib` has the item too.
pub(super) fn elsewhere_used(conn: &Connection, item: i64, assessment_id: i64) -> Result<bool> {
    Ok(conn
        .prepare_cached(
            "SELECT EXISTS (SELECT 1 FROM library_uses WHERE item_id = ?1 AND in_bib = 1
               AND bib_file IS NOT NULL AND assessment_id <> ?2)",
        )?
        .query_row([item, assessment_id], |r| r.get(0))?)
}

/// Whether an entry read on two computers is still listed twice: two copies under one key, unless
/// each has a file, another one.
pub(super) fn listed_twice(conn: &Connection, assessment_id: i64) -> Result<bool> {
    Ok(conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM library_uses a JOIN library_uses b
            ON b.assessment_id = a.assessment_id AND b.id > a.id AND b.item_id <> a.item_id
           AND b.bib_file = a.bib_file AND b.cite_key = a.cite_key AND b.in_bib = 1
           JOIN library_items x ON x.id = a.item_id JOIN library_items y ON y.id = b.item_id
          WHERE a.assessment_id = ?1 AND a.in_bib = 1
            AND (x.file_path IS NULL OR y.file_path IS NULL OR x.file_path = y.file_path))",
        [assessment_id],
        |r| r.get(0),
    )?)
}

/// The files a use can mean. One an older Bagel wrote has the file's name without its folder.
fn meant<'a>(files: &'a [File], u: &InBib) -> Vec<&'a File> {
    let exact: Vec<&File> = files.iter().filter(|f| f.name == u.file).collect();
    if !exact.is_empty() || u.file.contains('/') {
        return exact;
    }
    let base = |f: &File| f.name.rsplit('/').next() == Some(&u.file);
    files.iter().filter(|f| base(f)).collect()
}

/// For the uses whose item isn't among those read `now`: one whose entry is in another file of the
/// project moves there, else it is marked as gone. Returns the items marked. A file that can't be
/// read, or hasn't changed since it was read here, says nothing about what went.
pub(super) fn settle_gone(
    conn: &Connection,
    assessment_id: i64,
    files: &[File],
    uses: &[InBib],
    now: &HashSet<i64>,
    index: &[Known],
) -> Result<Vec<i64>> {
    let mut marked = Vec::new();
    for u in uses.iter().filter(|u| u.in_bib && !now.contains(&u.item)) {
        let from = meant(files, u);
        let unsure = |f: &&File| {
            f.entries.is_none()
                || f.again
                || f.broken.iter().any(|b| Some(&b.key) == u.key.as_ref())
        };
        if from.is_empty() || from.iter().any(unsure) {
            continue;
        }
        let known = u.known(index);
        let is_it = |(e, ident): &&(Entry, Identity)| {
            known.as_ref().is_some_and(|k| k.is(e, ident))
                || (u.key.as_ref() == Some(&e.key)
                    && (known.as_ref()).is_none_or(|k| !bibtex::key_reused(&k.ident, ident)))
        };
        // those that are followed were read: only the others can have it
        let mut others: Vec<&File> = files.iter().filter(|f| !f.followed).collect();
        others.sort_by_key(|f| f.name != u.file);
        let there = others.into_iter().find_map(|f| {
            let found = f.entries.iter().flatten().find(is_it)?;
            Some((f, &found.0))
        });
        match there {
            Some((f, _)) if f.name == u.file => {}
            Some((f, e)) => {
                conn.execute(
                    "UPDATE library_uses SET bib_file = ?2, cite_key = ?3, entry = ?4 WHERE id = ?1",
                    params![u.id, f.name, e.key, e.raw],
                )?;
            }
            None => {
                conn.execute(
                    "UPDATE library_uses SET in_bib = 0
                      WHERE item_id = ?1 AND assessment_id = ?2 AND bib_file = ?3",
                    params![u.item, assessment_id, u.file],
                )?;
                marked.push(u.item);
            }
        }
    }
    Ok(marked)
}

/// The assessment has no project any more: its references stay, as uses kept in Bagel. The files'
/// stamps are emptied, so a project linked again is read in full.
pub(crate) fn leave_project(conn: &Connection, assessment_id: i64) -> Result<()> {
    conn.execute(
        "UPDATE library_uses SET bib_file = NULL, in_bib = 1, entry = NULL
          WHERE assessment_id = ?1 AND bib_file IS NOT NULL",
        [assessment_id],
    )?;
    super::forget_bib_reads(conn, assessment_id)
}
