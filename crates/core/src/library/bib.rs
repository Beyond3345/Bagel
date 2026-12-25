//! BibTeX in and out: paste, follow a project's `.bib`, and append to it.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use rusqlite::{Connection, OptionalExtension, params};

use super::{
    ItemInput, add_item, in_a_bib, item, join_keywords, merge_keywords, opt, reindex, update_item,
};
use crate::bibtex::{self, Entry, Identity};
use crate::{Error, Result, links, settings};

/// Records (or refreshes) the use of an item in an assessment's `.bib`. A use linked by hand, or one
/// marked as gone from a `.bib`, becomes this one: an item is listed once for a file.
fn record_bib_use(
    conn: &Connection,
    item_id: i64,
    assessment_id: i64,
    key: &str,
    file: &str,
) -> Result<()> {
    let ours =
        "item_id = ?1 AND assessment_id = ?2 AND (bib_file = ?3 OR bib_file IS NULL OR in_bib = 0)";
    let row: Option<i64> = conn
        .query_row(
            &format!(
                "SELECT id FROM library_uses WHERE {ours} ORDER BY bib_file IS ?3 DESC, bib_file IS NULL DESC, id"
            ),
            params![item_id, assessment_id, file],
            |r| r.get(0),
        )
        .optional()?;
    let Some(row) = row else {
        conn.execute(
            "INSERT INTO library_uses (id, item_id, assessment_id, cite_key, bib_file, in_bib) \
             VALUES (?5, ?1, ?2, ?3, ?4, 1)",
            params![item_id, assessment_id, key, file, crate::db::new_id()],
        )?;
        return Ok(());
    };
    conn.execute(
        "UPDATE library_uses SET cite_key = ?2, bib_file = ?3, in_bib = 1 WHERE id = ?1",
        params![row, key, file],
    )?;
    conn.execute(
        &format!("DELETE FROM library_uses WHERE {ours} AND id <> ?4"),
        params![item_id, assessment_id, file, row],
    )?;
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

/// An item that has an entry, and what that entry is known by.
struct Known {
    id: i64,
    key: String,
    raw: String,
    ident: Identity,
}

impl Known {
    fn new(id: i64, e: &Entry) -> Self {
        Self {
            id,
            key: e.key.clone(),
            raw: e.raw.clone(),
            ident: bibtex::identity(e),
        }
    }
    /// The same entry to the letter, or the same work.
    fn is(&self, e: &Entry, ident: &Identity) -> bool {
        self.raw == e.raw || bibtex::same_work(&self.ident, ident)
    }
}

fn bib_index(conn: &Connection) -> Result<Vec<Known>> {
    let mut st = conn.prepare("SELECT id, bibtex FROM library_items WHERE bibtex IS NOT NULL")?;
    let rows: Vec<(i64, String)> = st
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    Ok(rows
        .into_iter()
        .filter_map(|(id, text)| Some(Known::new(id, bibtex::parse(&text).first()?)))
        .collect())
}

/// Writes an entry into a new item, or over `existing` (Spectrum's file wins; the kind, notes and file
/// stay yours, as does what the entry says nothing about, and keywords merge).
fn save_entry(conn: &Connection, e: &Entry, existing: Option<i64>) -> Result<i64> {
    let title = opt(Some(&bibtex::latex_to_text(e.get("title"))));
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
                title.as_ref().unwrap_or(&e.key),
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
        "UPDATE library_items SET title = COALESCE(?2, title), creators = COALESCE(?3, creators), \
         year = COALESCE(?4, year), url = COALESCE(?5, url), bibtex = ?6, keywords = ?7 WHERE id = ?1",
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
    let mut index = bib_index(conn)?;
    let keys: Vec<String> = index.iter().map(|k| k.key.clone()).collect();
    let entries = bibtex::parse_typed(text, &keys);
    if entries.is_empty() {
        return Err(Error::Rule(
            "No BibTeX entry was found in what you pasted. Paste text that starts with @, for example \
             @article{key, title = {...}}."
                .into(),
        ));
    }
    let tx = conn.unchecked_transaction()?;
    let mut out = Pasted::default();
    for e in &entries {
        let id = bibtex::identity(e);
        if let Some(found) = index.iter().find(|k| k.is(e, &id)) {
            out.already.push(found.id);
            continue;
        }
        let new = save_entry(conn, e, None)?;
        reindex(conn, new)?;
        index.push(Known::new(new, e));
        out.added.push(new);
    }
    tx.commit()?;
    Ok(out)
}

/// Changes an item's entry by hand, or removes it with an empty text. The title, authors, year and link
/// follow the entry, as they do for one read from a file. Refused while a project's `.bib` has the
/// entry: that file is followed, and would put its own back.
pub fn set_bibtex(conn: &Connection, id: i64, text: &str) -> Result<()> {
    let it = item(conn, id)?;
    let text = text.trim();
    if text == it.bibtex.as_deref().unwrap_or_default().trim() {
        return Ok(());
    }
    if let Some((work, file)) = in_a_bib(conn, id)? {
        return Err(Error::Rule(format!(
            "This entry is in {file} of {work}, and Bagel follows that file. Change it there in Spectrum."
        )));
    }
    if text.is_empty() {
        conn.execute("UPDATE library_items SET bibtex = NULL WHERE id = ?1", [id])?;
        return reindex(conn, id);
    }
    let keys: Vec<String> = bib_index(conn)?
        .into_iter()
        .filter(|k| k.id != id)
        .map(|k| k.key)
        .collect();
    let entries = bibtex::parse_typed(text, &keys);
    let [entry] = entries.as_slice() else {
        return Err(Error::Rule(if entries.is_empty() {
            "Bagel can't read this BibTeX entry. It starts with @, and every { needs its }, for example \
             @article{key, title = {...}}."
                .into()
        } else {
            "An item has one BibTeX entry. Keep one here, and add the others with Paste BibTeX in References."
                .into()
        }));
    };
    save_entry(conn, entry, Some(id))?;
    conn.execute(
        "UPDATE library_uses SET cite_key = ?2 WHERE item_id = ?1 AND bib_file IS NULL AND cite_key IS NOT NULL",
        params![id, entry.key],
    )?;
    reindex(conn, id)
}

/// Saves the Library's form: the item, new when `id` is `None`, and its entry. `was` is the entry the
/// form was opened with: only one changed since is written, so a form left open never puts an old entry
/// back. Returns the item, and the `.bib` that has the entry by now when a change to it was left out.
pub fn save_item(
    conn: &Connection,
    id: Option<i64>,
    input: &ItemInput,
    was: &str,
    entry: &str,
) -> Result<(i64, Option<String>)> {
    let changed = entry.trim() != was.trim();
    let Some(id) = id else {
        let id = add_item(conn, input)?;
        if !entry.trim().is_empty() {
            set_bibtex(conn, id, entry)?;
            if !changed {
                // an item deleted while its form was open: the typed fields are newer than its entry
                update_item(conn, id, input)?;
            }
        }
        return Ok((id, None));
    };
    update_item(conn, id, input)?;
    if !changed {
        return Ok((id, None));
    }
    if let Some((_, file)) = in_a_bib(conn, id)? {
        return Ok((id, Some(file)));
    }
    set_bibtex(conn, id, entry)?;
    Ok((id, None))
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

/// The setting that keeps when this device last read a `.bib`, up to the file's path.
fn read_stamps(assessment_id: i64) -> String {
    format!("bib_read.{assessment_id}.")
}

/// Makes the next sync read the assessment's `.bib` even if it hasn't changed ("Sync now"). The paths
/// stay: they are how `left_behind` knows a file that was renamed.
pub fn forget_bib_reads(conn: &Connection, assessment_id: i64) -> Result<()> {
    let at = read_stamps(assessment_id);
    conn.execute(
        "UPDATE settings SET value = '' WHERE substr(key, 1, length(?1)) = ?1",
        [at],
    )?;
    Ok(())
}

/// Every `.bib` this device has read for the assessment and that it no longer follows: renamed, deleted,
/// or in a project that isn't linked any more. Another `.bib` still in the project isn't one.
fn left_behind(conn: &Connection, assessment_id: i64, bib: &Path) -> Result<Vec<PathBuf>> {
    let at = read_stamps(assessment_id);
    let read: Vec<PathBuf> = conn
        .prepare("SELECT substr(key, length(?1) + 1) FROM settings WHERE substr(key, 1, length(?1)) = ?1")?
        .query_map([&at], |r| Ok(PathBuf::from(r.get::<_, String>(0)?)))?
        .collect::<rusqlite::Result<_>>()?;
    let mut old: Vec<PathBuf> = read.into_iter().filter(|p| p != bib).collect();
    if old.is_empty() {
        return Ok(old);
    }
    let mut homes: Vec<PathBuf> = links::assessment_links(conn, assessment_id)?
        .into_iter()
        .filter(|l| l.from_course.is_none() && !l.missing)
        .map(|l| l.path)
        .collect();
    homes.extend(bib.parent().map(Path::to_path_buf));
    old.retain(|p| !p.is_file() || !homes.iter().any(|h| p.starts_with(h)));
    Ok(old)
}

/// The item an entry of a file belongs to. First the same work: the one this key has here, else any in
/// the Library. Else the one this key has here, corrected since; unless the key was given to another
/// work, or that work is still in the file under another key.
fn item_of(
    index: &[Known],
    under_key: &[i64],
    e: &Entry,
    ident: &Identity,
    in_file: &[(Entry, Identity)],
) -> Option<i64> {
    let here = || index.iter().filter(|k| under_key.contains(&k.id));
    here()
        .chain(index)
        .find(|k| k.is(e, ident))
        .or_else(|| {
            here().find(|k| {
                !bibtex::key_reused(&k.ident, ident) && !in_file.iter().any(|(x, i)| k.is(x, i))
            })
        })
        .map(|k| k.id)
}

/// Reads an assessment's `.bib` and brings the Library in step: each entry becomes (or matches, see
/// `item_of`) an item used by the assessment; a use whose entry has gone is marked `in_bib = 0` and the
/// item stays. So are the uses from a `.bib` the assessment has left. Skipped when the file's modified
/// time is the one read last time. A missing file reads as empty.
pub fn sync_project_bib(conn: &Connection, assessment_id: i64, bib: &Path) -> Result<Synced> {
    crate::courses::assessment(conn, assessment_id)?;
    // the 2 is the reader's version: a newer one reads every file once more
    let stamp = match std::fs::metadata(bib).and_then(|m| m.modified()) {
        Ok(t) => format!(
            "2:{}",
            t.duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => "2:missing".into(),
        Err(e) => return Err(e.into()),
    };
    let at = read_stamps(assessment_id);
    let setting = format!("{at}{}", bib.display());
    let left = left_behind(conn, assessment_id, bib)?;
    if left.is_empty() && settings::get(conn, &setting)?.as_deref() == Some(stamp.as_str()) {
        return Ok(Synced::default());
    }
    let entries: Vec<(Entry, Identity)> = bibtex::parse(&bibtex::read(bib)?)
        .into_iter()
        .map(|e| {
            let ident = bibtex::identity(&e);
            (e, ident)
        })
        .collect();
    let file = file_name(bib);
    let tx = conn.unchecked_transaction()?;
    let mut index = bib_index(conn)?;
    let mut out = Synced {
        changed: true,
        ..Synced::default()
    };
    // what was in this file and in the ones left behind, by item
    let mut before: HashSet<i64> = HashSet::new();
    let mut files: Vec<String> = left.iter().map(|p| file_name(p)).collect();
    files.push(file.clone());
    for f in &files {
        before.extend(
            conn.prepare("SELECT item_id FROM library_uses WHERE assessment_id = ?1 AND bib_file = ?2 AND in_bib = 1")?
                .query_map(params![assessment_id, f], |r| r.get::<_, i64>(0))?
                .collect::<rusqlite::Result<Vec<_>>>()?,
        );
        if *f != file {
            conn.execute(
                "UPDATE library_uses SET in_bib = 0 WHERE assessment_id = ?1 AND bib_file = ?2 AND in_bib = 1",
                params![assessment_id, f],
            )?;
        }
    }
    let mut now = HashSet::new();
    for (e, ident) in &entries {
        let under_key: Vec<i64> = conn
            .prepare(
                "SELECT item_id FROM library_uses \
                 WHERE assessment_id = ?1 AND bib_file = ?2 AND cite_key = ?3 AND in_bib = 1",
            )?
            .query_map(params![assessment_id, file, e.key], |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        let found = item_of(&index, &under_key, e, ident, &entries);
        let id = save_entry(conn, e, found)?;
        if found.is_some() {
            out.matched += 1;
        } else {
            out.added += 1;
        }
        index.retain(|k| k.id != id);
        index.push(Known::new(id, e));
        record_bib_use(conn, id, assessment_id, &e.key, &file)?;
        now.insert(id);
    }
    for id in before.difference(&now) {
        conn.execute(
            "UPDATE library_uses SET in_bib = 0 WHERE item_id = ?1 AND assessment_id = ?2 AND bib_file = ?3",
            params![id, assessment_id, file],
        )?;
        out.removed += 1;
    }
    for id in before.union(&now) {
        reindex(conn, *id)?;
    }
    for p in left {
        settings::set(conn, &format!("{at}{}", p.display()), None)?;
    }
    settings::set(conn, &setting, Some(&stamp))?;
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
            "'{}' has no BibTeX entry, so it cannot go into a .bib. Add one with Edit in the Library first.",
            it.title
        )));
    };
    let file = file_name(bib);
    let existing = bibtex::parse(&bibtex::read(bib)?);
    let known = Known::new(item_id, &entry);
    let key = if let Some(same) = existing.iter().find(|x| known.is(x, &bibtex::identity(x))) {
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
