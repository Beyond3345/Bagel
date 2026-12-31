//! Two items that are the same work made one by hand, and several files added at once.

use std::path::PathBuf;

use rusqlite::{Connection, OptionalExtension as _, params};

use super::{ItemInput, add_item, add_use, doubles, item, reindex, remove_item};
use crate::links::Owner;
use crate::{Error, Result};

/// "Same as another item": `other` becomes part of `keep`. Its uses, notes and keywords go there, and
/// what `keep` has no file, link, authors, year or entry of; then `other` goes. Refused while one
/// project has an entry for each: reading its file again would bring the second one back.
pub fn merge(conn: &Connection, keep: i64, other: i64) -> Result<()> {
    if keep == other {
        return Err(Error::Rule("That is this same item.".into()));
    }
    let (k, o) = (item(conn, keep)?, item(conn, other)?);
    let both: Option<String> = conn
        .query_row(
            "SELECT a.title FROM library_uses k
               JOIN library_uses o ON o.assessment_id = k.assessment_id
               JOIN assessments a ON a.id = k.assessment_id
              WHERE k.item_id = ?1 AND k.in_bib = 1 AND k.bib_file IS NOT NULL
                AND o.item_id = ?2 AND o.in_bib = 1 AND o.bib_file IS NOT NULL LIMIT 1",
            [keep, other],
            |r| r.get(0),
        )
        .optional()?;
    if let Some(work) = both {
        return Err(Error::Rule(format!(
            "The project of {work} has an entry for each of them. Delete one there in Spectrum, open {work} in Bagel, then try again."
        )));
    }
    let tx = conn.unchecked_transaction()?;
    conn.execute(
        "UPDATE library_items SET creators = ?2, year = ?3, bibtex = ?4 WHERE id = ?1",
        params![
            keep,
            k.creators.or(o.creators),
            k.year.or(o.year),
            k.bibtex.or(o.bibtex)
        ],
    )?;
    doubles::fold(conn, keep, other)?;
    reindex(conn, keep)?;
    Ok(tx.commit()?)
}

/// Adds files as items of one kind, each with its title, at one course or none: all or nothing.
pub fn add_files(
    conn: &Connection,
    files: &[(PathBuf, String)],
    kind: &str,
    course: Option<i64>,
) -> Result<Vec<i64>> {
    let tx = conn.unchecked_transaction()?;
    let added = files
        .iter()
        .map(|(file, title)| {
            let input = ItemInput {
                kind: kind.into(),
                title: title.clone(),
                file: Some(file.clone()),
                ..ItemInput::default()
            };
            let id = add_item(conn, &input).map_err(|e| {
                let name = file.file_name().unwrap_or_default().to_string_lossy();
                Error::Rule(format!("{name}: {e}"))
            })?;
            if let Some(course) = course {
                add_use(conn, id, Owner::Course(course), None)?;
            }
            Ok(id)
        })
        .collect::<Result<_>>()?;
    tx.commit()?;
    Ok(added)
}

/// Undo of `add_files`. The files themselves stay where they are.
pub fn remove_added(conn: &Connection, ids: &[i64]) -> Result<()> {
    let tx = conn.unchecked_transaction()?;
    for id in ids {
        let there = conn
            .query_row(
                "SELECT 1 FROM library_items WHERE id = ?1",
                [id],
                |_| Ok(()),
            )
            .optional()?;
        if there.is_some() {
            remove_item(conn, *id)?;
        }
    }
    Ok(tx.commit()?)
}
