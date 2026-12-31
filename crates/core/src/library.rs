//! The Library: reference material, the work each item is used in, and the references that follow a
//! linked Spectrum project's `.bib`. Bagel only ever appends to a `.bib`; it never edits or deletes an entry.

use std::path::PathBuf;

use rusqlite::{Connection, OptionalExtension, Row, params};

use crate::bibtex;
use crate::links::{self, Owner, with_scheme};
use crate::{Error, Result, pick, search};

mod bib;
mod doubles;
mod file;
mod follow;
mod renew;
mod view;

pub use bib::{
    InProject, Pasted, add_reference_to_project, cannot_read, paste_bibtex, save_item, set_bibtex,
};
pub(crate) use doubles::{hand_over, join_uses};
pub(crate) use file::{own_file, set_own_file};
pub use follow::{Synced, forget_bib_reads, sync_project_bib, sync_project_bibs};
pub(crate) use follow::{leave_project, look_again};
pub(crate) use renew::renew_old;
pub use view::{
    CourseGroup, Filter, Reference, by_course, matching, only_by_assessments, reference_count,
    references,
};

/// Stored as written here; the UI shows `past_paper` as "past paper".
pub const KINDS: [&str; 8] = [
    "book",
    "paper",
    "standard",
    "datasheet",
    "slides",
    "past_paper",
    "link",
    "other",
];

#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub id: i64,
    pub kind: String,
    pub title: String,
    pub creators: Option<String>,
    pub year: Option<i32>,
    pub url: Option<String>,
    /// A linked file, resolved against the base folder.
    pub file: Option<PathBuf>,
    /// The linked file is gone: show "File not found" with Relink.
    pub file_missing: bool,
    pub notes: Option<String>,
    /// The entry exactly as written; `None` for material that is not cited.
    pub bibtex: Option<String>,
    /// Yours, merged with the entry's own `keywords` field.
    pub keywords: Vec<String>,
}

/// What a user typed for an item. The BibTeX entry comes only from a `.bib` or a paste.
#[derive(Clone, Debug, Default)]
pub struct ItemInput {
    pub kind: String,
    pub title: String,
    pub creators: Option<String>,
    pub year: Option<i32>,
    pub url: Option<String>,
    pub file: Option<PathBuf>,
    pub notes: Option<String>,
    pub keywords: Vec<String>,
}

/// One place an item is used: a course, or an assessment (with its course filled in).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Use {
    pub item_id: i64,
    pub course_id: Option<i64>,
    pub course_code: Option<String>,
    pub assessment_id: Option<i64>,
    pub assessment_title: Option<String>,
    pub cite_key: Option<String>,
    /// `references.bib` when the use came from a Spectrum project.
    pub bib_file: Option<String>,
    /// False once the entry has gone from that file: "Removed from references.bib · kept in Library".
    pub in_bib: bool,
    /// The entry as that file has it; another project's may differ.
    pub entry: Option<String>,
}

pub(crate) fn opt(s: Option<&str>) -> Option<String> {
    s.map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
}

fn join_keywords(words: &[String]) -> Option<String> {
    opt(Some(&words.join(", ")))
}

/// Keywords split on `,` or `;`, trimmed, each once (case ignored), first spelling kept.
fn merge_keywords<'a>(words: impl IntoIterator<Item = &'a str>) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for w in words.into_iter().flat_map(|w| w.split([',', ';'])) {
        let w = w.trim();
        if !w.is_empty() && !out.iter().any(|o| o.eq_ignore_ascii_case(w)) {
            out.push(w.to_owned());
        }
    }
    out
}

const ITEM_COLS: &str = "id, kind, title, creators, year, url, file_path, notes, bibtex, keywords";

type RawItem = (Item, Option<String>);

fn item_row(r: &Row) -> rusqlite::Result<RawItem> {
    let keywords: Option<String> = r.get(9)?;
    Ok((
        Item {
            id: r.get(0)?,
            kind: r.get(1)?,
            title: r.get(2)?,
            creators: r.get(3)?,
            year: r.get(4)?,
            url: r
                .get::<_, Option<String>>(5)?
                .as_deref()
                .and_then(with_scheme),
            file: None,
            file_missing: false,
            notes: r.get(7)?,
            bibtex: r.get(8)?,
            keywords: merge_keywords(keywords.as_deref()),
        },
        r.get(6)?,
    ))
}

fn load_items(conn: &Connection, filter: &str, args: impl rusqlite::Params) -> Result<Vec<Item>> {
    let mut st = conn.prepare(&format!(
        "SELECT {ITEM_COLS} FROM library_items {filter} ORDER BY title COLLATE NOCASE, id"
    ))?;
    let rows: Vec<RawItem> = st
        .query_map(args, item_row)?
        .collect::<rusqlite::Result<_>>()?;
    let own = file::own_files(conn)?;
    rows.into_iter()
        .map(|(mut item, stored)| {
            if let Some(stored) = stored {
                let own = own.get(&item.id).map(String::as_str);
                let path = links::place(conn, "file", &stored, own)?;
                item.file_missing = !path.is_file();
                item.file = Some(path);
            }
            Ok(item)
        })
        .collect()
}

pub fn item(conn: &Connection, id: i64) -> Result<Item> {
    load_items(conn, "WHERE id = ?1", [id])?
        .pop()
        .ok_or_else(|| Error::Rule("That Library item no longer exists.".into()))
}

/// Every item, by title.
pub fn items(conn: &Connection) -> Result<Vec<Item>> {
    load_items(conn, "", [])
}

/// Checks what was typed. A file that is the one the item has already (`kept`) may be missing,
/// so the rest can still be edited.
fn check_item(i: &ItemInput, kept: Option<&PathBuf>) -> Result<()> {
    if !KINDS.contains(&i.kind.as_str()) {
        return Err(Error::Rule(format!(
            "'{}' is not a kind of Library item Bagel knows. Choose book, paper, standard, datasheet, \
             slides, past paper, link or other.",
            i.kind
        )));
    }
    if i.title.trim().is_empty() {
        return Err(Error::Rule("Enter a title for this item.".into()));
    }
    match &i.file {
        Some(f) if kept != Some(f) && (!f.is_absolute() || !f.is_file()) => {
            Err(Error::Rule(format!(
                "The file {} was not found. Choose it again with Choose file.",
                f.display()
            )))
        }
        _ => Ok(()),
    }
}

pub fn add_item(conn: &Connection, i: &ItemInput) -> Result<i64> {
    check_item(i, None)?;
    let (file, _) = file::to_store(conn, i.file.as_ref(), None)?;
    let new_id = crate::db::new_id();
    conn.execute(
        "INSERT INTO library_items (id, kind, title, creators, year, url, file_path, notes, keywords) \
         VALUES (?9, ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        params![
            i.kind,
            i.title.trim(),
            opt(i.creators.as_deref()),
            i.year,
            opt(i.url.as_deref()),
            file,
            opt(i.notes.as_deref()),
            join_keywords(&merge_keywords(i.keywords.iter().map(String::as_str))), new_id],
    )?;
    let id = new_id;
    reindex(conn, id)?;
    Ok(id)
}

/// Updates what the user typed; the BibTeX entry stays as it was.
pub fn update_item(conn: &Connection, id: i64, i: &ItemInput) -> Result<()> {
    let kept = file::kept(conn, id)?;
    check_item(i, kept.as_ref().map(|k| &k.path))?;
    let (file, own) = file::to_store(conn, i.file.as_ref(), kept)?;
    let n = conn.execute(
        "UPDATE library_items SET kind = ?2, title = ?3, creators = ?4, year = ?5, url = ?6, \
         file_path = ?7, notes = ?8, keywords = ?9 WHERE id = ?1",
        params![
            id,
            i.kind,
            i.title.trim(),
            opt(i.creators.as_deref()),
            i.year,
            opt(i.url.as_deref()),
            file,
            opt(i.notes.as_deref()),
            join_keywords(&merge_keywords(i.keywords.iter().map(String::as_str)))
        ],
    )?;
    if n == 0 {
        return Err(Error::Rule("That Library item no longer exists.".into()));
    }
    set_own_file(conn, id, own.as_deref())?;
    reindex(conn, id)
}

/// An item as it is saved, to change part of it.
pub fn input_of(it: &Item) -> ItemInput {
    ItemInput {
        kind: it.kind.clone(),
        title: it.title.clone(),
        creators: it.creators.clone(),
        year: it.year,
        url: it.url.clone(),
        file: it.file.clone(),
        notes: it.notes.clone(),
        keywords: it.keywords.clone(),
    }
}

/// Saves a form: only what differs between `was`, as it was opened, and `now`. The rest keeps what
/// is saved by now, which another computer may have changed meanwhile.
fn edit_item(conn: &Connection, id: i64, was: &ItemInput, now: &ItemInput) -> Result<()> {
    let it = input_of(&item(conn, id)?);
    let it = ItemInput {
        kind: pick(it.kind, &was.kind, &now.kind),
        title: pick(it.title, &was.title, &now.title),
        creators: pick(it.creators, &was.creators, &now.creators),
        year: pick(it.year, &was.year, &now.year),
        url: pick(it.url, &was.url, &now.url),
        file: pick(it.file, &was.file, &now.file),
        notes: Some(merge_notes(
            it.notes.as_deref().unwrap_or_default(),
            was.notes.as_deref().unwrap_or_default(),
            now.notes.as_deref().unwrap_or_default(),
        )),
        keywords: pick(it.keywords, &was.keywords, &now.keywords),
    };
    update_item(conn, id, &it)
}

/// Notes typed over `was`, when another computer may have changed what is `saved` meanwhile:
/// both texts are kept.
pub fn merge_notes(saved: &str, was: &str, now: &str) -> String {
    let [saved, was, now] = [saved, was, now].map(str::trim);
    if now != was && (saved == was || now.contains(saved)) {
        now.into()
    } else if now == was || saved.contains(now) {
        saved.into()
    } else {
        format!("{now}\n\nFrom another computer:\n{saved}")
    }
}

/// "Your notes": saves the notes alone, so an item whose linked file has gone can still be annotated.
/// `was` is what the page showed before the typing. Returns the notes as saved (see `merge_notes`).
pub fn set_notes(conn: &Connection, id: i64, was: &str, now: &str) -> Result<String> {
    let saved = item(conn, id)?.notes.unwrap_or_default();
    let notes = merge_notes(&saved, was, now);
    let n = conn.execute(
        "UPDATE library_items SET notes = ?2 WHERE id = ?1",
        params![id, opt(Some(&notes))],
    )?;
    if n == 0 {
        return Err(Error::Rule("That Library item no longer exists.".into()));
    }
    reindex(conn, id)?;
    Ok(notes)
}

/// The work and its `.bib` that still hold the item's entry, if one does.
fn in_a_bib(conn: &Connection, id: i64) -> Result<Option<(String, String)>> {
    Ok(conn
        .query_row(
            "SELECT a.title, u.bib_file FROM library_uses u JOIN assessments a ON a.id = u.assessment_id \
             WHERE u.item_id = ?1 AND u.in_bib = 1 AND u.bib_file IS NOT NULL LIMIT 1",
            [id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?)
}

/// Deletes an item and its uses. Refused while its entry is still in a project's `.bib`.
pub fn remove_item(conn: &Connection, id: i64) -> Result<()> {
    let it = item(conn, id)?;
    if let Some((work, file)) = in_a_bib(conn, id)? {
        return Err(Error::Rule(format!(
            "'{}' is still in {file} of {work}. Delete the entry there in Spectrum first, then delete it here. \
             If the project is gone, unlink it from {work} under Working files.",
            it.title
        )));
    }
    conn.execute("DELETE FROM library_items WHERE id = ?1", [id])?;
    set_own_file(conn, id, None)?;
    Ok(())
}

// ---- uses

const USE_SQL: &str = "SELECT u.item_id, COALESCE(u.course_id, a.course_id), c.code, u.assessment_id, \
     a.title, u.cite_key, u.bib_file, u.in_bib, u.entry FROM library_uses u \
     LEFT JOIN assessments a ON a.id = u.assessment_id \
     LEFT JOIN courses c ON c.id = COALESCE(u.course_id, a.course_id)";

fn use_row(r: &Row) -> rusqlite::Result<Use> {
    Ok(Use {
        item_id: r.get(0)?,
        course_id: r.get(1)?,
        course_code: r.get(2)?,
        assessment_id: r.get(3)?,
        assessment_title: r.get(4)?,
        cite_key: r.get(5)?,
        bib_file: r.get(6)?,
        in_bib: r.get(7)?,
        entry: r.get(8)?,
    })
}

/// Where an item is used ("Used in").
pub fn uses(conn: &Connection, item_id: i64) -> Result<Vec<Use>> {
    let mut st = conn.prepare(&format!(
        "{USE_SQL} WHERE u.item_id = ?1 ORDER BY c.code, a.due"
    ))?;
    Ok(st
        .query_map([item_id], use_row)?
        .collect::<rusqlite::Result<_>>()?)
}

/// An assessment's References card: each item with its use there, under the title its own file gives it.
pub fn assessment_references(conn: &Connection, assessment_id: i64) -> Result<Vec<(Item, Use)>> {
    let mut st = conn.prepare(&format!(
        "{USE_SQL} WHERE u.assessment_id = ?1 ORDER BY u.cite_key"
    ))?;
    let found: Vec<Use> = st
        .query_map([assessment_id], use_row)?
        .collect::<rusqlite::Result<_>>()?;
    found
        .into_iter()
        .map(|u| {
            let mut it = item(conn, u.item_id)?;
            let own = u.entry.as_deref().map(bibtex::parse);
            if let Some(e) = own.and_then(|e| e.into_iter().next())
                && let Some(title) = bib::said(&e).title
            {
                it.title = title;
            }
            Ok((it, u))
        })
        .collect()
}

/// Links an item to a course or an assessment by hand ("Add from Library" without a project).
pub fn add_use(
    conn: &Connection,
    item_id: i64,
    owner: Owner,
    cite_key: Option<&str>,
) -> Result<()> {
    item(conn, item_id)?;
    let (course, assessment) = owner.ids();
    let n: i64 = conn.query_row(
        "SELECT count(*) FROM library_uses WHERE item_id = ?1 AND course_id IS ?2 AND assessment_id IS ?3",
        params![item_id, course, assessment],
        |r| r.get(0),
    )?;
    if n > 0 {
        return Err(Error::Rule(
            "This item is already linked there. Nothing was added.".into(),
        ));
    }
    let new_id = crate::db::new_id();
    conn.execute(
        "INSERT INTO library_uses (id, item_id, course_id, assessment_id, cite_key) VALUES (?5, ?1, ?2, ?3, ?4)",
        params![item_id, course, assessment, opt(cite_key), new_id],
    )
    .map_err(|e| crate::courses::missing(e, owner.word()))?;
    reindex(conn, item_id)
}

/// "Unlink": removes the item's uses there. The item stays in the Library and no `.bib` is touched, so
/// the next read of an assessment's `.bib` brings back a reference that is still in it.
pub fn remove_use(conn: &Connection, item_id: i64, owner: Owner) -> Result<()> {
    let (course, assessment) = owner.ids();
    conn.execute(
        "DELETE FROM library_uses WHERE item_id = ?1 AND course_id IS ?2 AND assessment_id IS ?3",
        params![item_id, course, assessment],
    )?;
    if let Some(a) = assessment {
        forget_bib_reads(conn, a)?;
    }
    reindex(conn, item_id)
}

// ---- search

/// Rewrites an item's search text: its own fields plus where it is used.
pub fn reindex(conn: &Connection, item_id: i64) -> Result<()> {
    let it = item(conn, item_id)?;
    let mut text = vec![it.title.clone(), it.kind.replace('_', " ")];
    text.extend(it.creators.clone());
    text.extend(it.year.map(|y| y.to_string()));
    text.extend(it.keywords.iter().cloned());
    text.extend(it.notes.clone());
    text.extend(
        it.bibtex
            .as_deref()
            .and_then(|b| bibtex::parse(b).into_iter().next())
            .map(|e| e.key),
    );
    let mut st = conn.prepare_cached(
        "SELECT c.code, c.name, a.title, u.cite_key FROM library_uses u \
         LEFT JOIN assessments a ON a.id = u.assessment_id \
         LEFT JOIN courses c ON c.id = COALESCE(u.course_id, a.course_id) WHERE u.item_id = ?1",
    )?;
    let names: Vec<[Option<String>; 4]> = st
        .query_map([item_id], |r| {
            Ok([r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?])
        })?
        .collect::<rusqlite::Result<_>>()?;
    text.extend(names.into_iter().flatten().flatten());
    // "Godel" finds Gödel too
    let folded = [Some(&it.title), it.creators.as_ref()]
        .into_iter()
        .flatten()
        .map(|s| bibtex::normalise_title(s));
    text.extend(folded.collect::<Vec<_>>());
    search::index(conn, "library", item_id, &text.join(" "))
}

/// The items used by a course (and its assessments) or by one assessment.
pub(crate) fn users(conn: &Connection, owner: Owner) -> Result<Vec<i64>> {
    let sql = match owner {
        Owner::Course(_) => {
            "SELECT DISTINCT u.item_id FROM library_uses u LEFT JOIN assessments a ON a.id = u.assessment_id \
             WHERE COALESCE(u.course_id, a.course_id) = ?1"
        }
        Owner::Assessment(_) => {
            "SELECT DISTINCT item_id FROM library_uses WHERE assessment_id = ?1"
        }
    };
    let (Owner::Course(id) | Owner::Assessment(id)) = owner;
    let ids = conn
        .prepare_cached(sql)?
        .query_map([id], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    Ok(ids)
}

/// Re-indexes them after a rename.
pub fn reindex_users(conn: &Connection, owner: Owner) -> Result<()> {
    (users(conn, owner)?.into_iter()).try_for_each(|i| reindex(conn, i))
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_bib;
#[cfg(test)]
mod tests_follow;
#[cfg(test)]
mod tests_model;
#[cfg(test)]
mod tests_works;
