//! BibTeX in and out: paste, follow a project's `.bib`, and append to it.

use std::collections::HashSet;
use std::path::Path;

use rusqlite::{Connection, OptionalExtension, params};

use super::{item, join_keywords, merge_keywords, opt, reindex};
use crate::bibtex::{self, Entry, Identity};
use crate::{Error, Result, settings};

/// Records (or refreshes) the use of an item in an assessment's `.bib`.
fn record_bib_use(
    conn: &Connection,
    item_id: i64,
    assessment_id: i64,
    key: &str,
    file: &str,
) -> Result<()> {
    let n = conn.execute(
        "UPDATE library_uses SET cite_key = ?4, in_bib = 1 \
         WHERE item_id = ?1 AND assessment_id = ?2 AND bib_file = ?3",
        params![item_id, assessment_id, file, key],
    )?;
    if n == 0 {
        let new_id = crate::db::new_id();
        conn.execute(
            "INSERT INTO library_uses (id, item_id, assessment_id, cite_key, bib_file, in_bib) \
             VALUES (?5, ?1, ?2, ?3, ?4, 1)",
            params![item_id, assessment_id, key, file, new_id],
        )?;
    }
    Ok(())
}

/// The item kind an entry suggests.
fn kind_of(e: &Entry) -> &'static str {
    match e.kind.as_str() {
        "book" | "inbook" | "incollection" | "booklet" => "book",
        "standard" => "standard",
        "online" | "www" | "electronic" => "link",
        _ => "paper",
    }
}

/// Items that have an entry, with the entry's identity.
fn bib_index(conn: &Connection) -> Result<Vec<(i64, Identity)>> {
    let mut st = conn.prepare("SELECT id, bibtex FROM library_items WHERE bibtex IS NOT NULL")?;
    let rows: Vec<(i64, String)> = st
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    Ok(rows
        .into_iter()
        .filter_map(|(id, text)| Some((id, bibtex::identity(bibtex::parse(&text).first()?))))
        .collect())
}

/// Writes an entry into a new item, or over `existing` (Spectrum's file wins; the kind, notes and file
/// stay yours, and keywords merge).
fn save_entry(conn: &Connection, e: &Entry, existing: Option<i64>) -> Result<i64> {
    let title = Some(bibtex::latex_to_text(e.get("title")))
        .filter(|t| !t.is_empty())
        .unwrap_or_else(|| e.key.clone());
    let authors = if e.get("author").is_empty() {
        e.get("editor")
    } else {
        e.get("author")
    };
    let creators = opt(Some(&bibtex::latex_to_text(authors)));
    let year: Option<i32> = bibtex::identity(e).year.parse().ok();
    let url = opt(Some(e.get("url")));
    let Some(id) = existing else {
        let new_id = crate::db::new_id();
        conn.execute(
            "INSERT INTO library_items (id, kind, title, creators, year, url, bibtex, keywords) \
             VALUES (?8, ?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![
                kind_of(e),
                title,
                creators,
                year,
                url,
                e.raw,
                join_keywords(&merge_keywords([e.get("keywords")])),
                new_id
            ],
        )?;
        return Ok(new_id);
    };
    let mine: Option<String> = conn.query_row(
        "SELECT keywords FROM library_items WHERE id = ?1",
        [id],
        |r| r.get(0),
    )?;
    let keywords = merge_keywords([mine.as_deref().unwrap_or(""), e.get("keywords")]);
    conn.execute(
        "UPDATE library_items SET title = ?2, creators = ?3, year = ?4, url = COALESCE(?5, url), \
         bibtex = ?6, keywords = ?7 WHERE id = ?1",
        params![
            id,
            title,
            creators,
            year,
            url,
            e.raw,
            join_keywords(&keywords)
        ],
    )?;
    Ok(id)
}

/// What a paste did: new items, and entries the Library already had.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Pasted {
    pub added: Vec<i64>,
    pub already: Vec<i64>,
}

/// "Paste BibTeX": adds each entry as an unlinked reference, unless the Library already has that work.
pub fn paste_bibtex(conn: &Connection, text: &str) -> Result<Pasted> {
    let entries = bibtex::parse(text);
    if entries.is_empty() {
        return Err(Error::Rule(
            "No BibTeX entry was found in what you pasted. Paste text that starts with @, for example \
             @article{key, title = {...}}."
                .into(),
        ));
    }
    let tx = conn.unchecked_transaction()?;
    let mut index = bib_index(conn)?;
    let mut out = Pasted::default();
    for e in &entries {
        let id = bibtex::identity(e);
        if let Some((found, _)) = index.iter().find(|(_, x)| bibtex::same_work(x, &id)) {
            out.already.push(*found);
            continue;
        }
        let new = save_entry(conn, e, None)?;
        reindex(conn, new)?;
        index.push((new, id));
        out.added.push(new);
    }
    tx.commit()?;
    Ok(out)
}

/// What a sync did. `changed` is false when the file's modified time had not moved since the last read.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Synced {
    pub changed: bool,
    pub added: usize,
    pub matched: usize,
    /// Uses whose entry has gone from the file (marked, not deleted).
    pub removed: usize,
}

fn file_name(bib: &Path) -> String {
    bib.file_name().map_or_else(
        || "references.bib".into(),
        |n| n.to_string_lossy().into_owned(),
    )
}

/// Reads an assessment's `.bib` and brings the Library in step: each entry becomes (or matches, by
/// Spectrum's duplicate rule) an item used by the assessment; a use whose entry has gone is marked
/// `in_bib = 0` and the item stays. Skipped when the file's modified time is the one read last time.
/// A missing file reads as empty.
pub fn sync_project_bib(conn: &Connection, assessment_id: i64, bib: &Path) -> Result<Synced> {
    crate::courses::assessment(conn, assessment_id)?;
    let stamp = match std::fs::metadata(bib).and_then(|m| m.modified()) {
        Ok(t) => t
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos()
            .to_string(),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => "missing".into(),
        Err(e) => return Err(e.into()),
    };
    let setting = format!("bib_read.{assessment_id}.{}", bib.display());
    if settings::get(conn, &setting)?.as_deref() == Some(stamp.as_str()) {
        return Ok(Synced::default());
    }
    let text = match std::fs::read_to_string(bib) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(e.into()),
    };
    let entries = bibtex::parse(&text);
    let file = file_name(bib);
    let tx = conn.unchecked_transaction()?;
    let mut index = bib_index(conn)?;
    let mut out = Synced {
        changed: true,
        ..Synced::default()
    };
    let mut touched = HashSet::new();
    for e in &entries {
        let by_key: Option<i64> = conn
            .query_row(
                "SELECT item_id FROM library_uses WHERE assessment_id = ?1 AND bib_file = ?2 AND cite_key = ?3",
                params![assessment_id, file, e.key],
                |r| r.get(0),
            )
            .optional()?;
        let ident = bibtex::identity(e);
        let found = by_key.or_else(|| {
            index
                .iter()
                .find(|(_, x)| bibtex::same_work(x, &ident))
                .map(|(i, _)| *i)
        });
        let id = save_entry(conn, e, found)?;
        if found.is_some() {
            out.matched += 1;
        } else {
            out.added += 1;
            index.push((id, ident));
        }
        record_bib_use(conn, id, assessment_id, &e.key, &file)?;
        touched.insert(id);
    }
    let keys: HashSet<&str> = entries.iter().map(|e| e.key.as_str()).collect();
    let mut st = conn.prepare(
        "SELECT item_id, cite_key FROM library_uses WHERE assessment_id = ?1 AND bib_file = ?2 AND in_bib = 1",
    )?;
    let current: Vec<(i64, Option<String>)> = st
        .query_map(params![assessment_id, file], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    for (id, key) in current {
        if !key.as_deref().is_some_and(|k| keys.contains(k)) {
            conn.execute(
                "UPDATE library_uses SET in_bib = 0 WHERE item_id = ?1 AND assessment_id = ?2 AND bib_file = ?3",
                params![id, assessment_id, file],
            )?;
            out.removed += 1;
            touched.insert(id);
        }
    }
    for id in touched {
        reindex(conn, id)?;
    }
    settings::set(conn, &setting, Some(&stamp))?;
    drop(st);
    tx.commit()?;
    Ok(out)
}

/// "Add from Library" on an assessment with a project: appends the item's entry to `bib` (every existing
/// byte kept) and records the use. When the file already has that work, nothing is written and its key is
/// used. Returns the citation key.
pub fn add_reference_to_project(
    conn: &Connection,
    item_id: i64,
    assessment_id: i64,
    bib: &Path,
) -> Result<String> {
    crate::courses::assessment(conn, assessment_id)?;
    let it = item(conn, item_id)?;
    let Some(entry) = it
        .bibtex
        .as_deref()
        .and_then(|b| bibtex::parse(b).into_iter().next())
    else {
        return Err(Error::Rule(format!(
            "'{}' has no BibTeX entry, so it cannot go into a .bib. Paste its BibTeX in the Library first.",
            it.title
        )));
    };
    let text = match std::fs::read_to_string(bib) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(e.into()),
    };
    let file = file_name(bib);
    let existing = bibtex::parse(&text);
    let ident = bibtex::identity(&entry);
    let key = if let Some(same) = existing
        .iter()
        .find(|x| bibtex::same_work(&bibtex::identity(x), &ident))
    {
        same.key.clone()
    } else if existing
        .iter()
        .any(|x| x.key.eq_ignore_ascii_case(&entry.key))
    {
        return Err(Error::Rule(format!(
            "{file} already has a different entry with the key {}. Change one of the two keys in Spectrum, \
             then add it again.",
            entry.key
        )));
    } else {
        bibtex::append(bib, &entry.raw)?;
        entry.key.clone()
    };
    record_bib_use(conn, item_id, assessment_id, &key, &file)?;
    reindex(conn, item_id)?;
    Ok(key)
}
