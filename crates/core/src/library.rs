//! The Library: reference material, the work each item is used in, and the references that follow a
//! linked Spectrum project's `.bib`. Bagel only ever appends to a `.bib`; it never edits or deletes an entry.

use std::collections::HashSet;
use std::path::PathBuf;

use rusqlite::{Connection, OptionalExtension, Row, params};

use crate::bibtex;
use crate::links::{self, Owner};
use crate::{Error, Result, search};

mod bib;

pub use bib::{Pasted, Synced, add_reference_to_project, paste_bibtex, sync_project_bib};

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
            url: r.get(5)?,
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
    rows.into_iter()
        .map(|(mut item, stored)| {
            if let Some(stored) = stored {
                let path = links::resolve(conn, &stored)?;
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

fn check_item(conn: &Connection, i: &ItemInput) -> Result<Option<String>> {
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
        Some(f) if !f.is_absolute() || !f.is_file() => Err(Error::Rule(format!(
            "The file {} was not found. Choose it again with Choose file.",
            f.display()
        ))),
        Some(f) => Ok(Some(links::store_path(conn, f)?)),
        None => Ok(None),
    }
}

pub fn add_item(conn: &Connection, i: &ItemInput) -> Result<i64> {
    let file = check_item(conn, i)?;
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
    let file = check_item(conn, i)?;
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
    reindex(conn, id)
}

/// "Your notes": saves the notes alone, so an item whose linked file has gone can still be annotated.
pub fn set_notes(conn: &Connection, id: i64, notes: &str) -> Result<()> {
    let n = conn.execute(
        "UPDATE library_items SET notes = ?2 WHERE id = ?1",
        params![id, opt(Some(notes))],
    )?;
    if n == 0 {
        return Err(Error::Rule("That Library item no longer exists.".into()));
    }
    reindex(conn, id)
}

/// Deletes an item and its uses. Refused while its entry is still in a project's `.bib`.
pub fn remove_item(conn: &Connection, id: i64) -> Result<()> {
    let it = item(conn, id)?;
    let in_project: Option<(String, String)> = conn
        .query_row(
            "SELECT a.title, u.bib_file FROM library_uses u JOIN assessments a ON a.id = u.assessment_id \
             WHERE u.item_id = ?1 AND u.in_bib = 1 AND u.bib_file IS NOT NULL LIMIT 1",
            [id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    if let Some((work, file)) = in_project {
        return Err(Error::Rule(format!(
            "'{}' is still in {file} of {work}. Delete the entry there in Spectrum first, then delete it here.",
            it.title
        )));
    }
    conn.execute("DELETE FROM library_items WHERE id = ?1", [id])?;
    conn.execute(
        "DELETE FROM search_index WHERE area = 'library' AND row_id = ?1",
        [id],
    )?;
    Ok(())
}

// ---- uses

const USE_SQL: &str = "SELECT u.item_id, COALESCE(u.course_id, a.course_id), c.code, u.assessment_id, \
     a.title, u.cite_key, u.bib_file, u.in_bib FROM library_uses u \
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

/// An assessment's References card: each item with its use there.
pub fn assessment_references(conn: &Connection, assessment_id: i64) -> Result<Vec<(Item, Use)>> {
    let mut st = conn.prepare(&format!(
        "{USE_SQL} WHERE u.assessment_id = ?1 ORDER BY u.cite_key"
    ))?;
    let found: Vec<Use> = st
        .query_map([assessment_id], use_row)?
        .collect::<rusqlite::Result<_>>()?;
    found
        .into_iter()
        .map(|u| Ok((item(conn, u.item_id)?, u)))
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
    )?;
    reindex(conn, item_id)
}

/// "Unlink": removes the item's uses there. The item stays in the Library and no `.bib` is touched.
pub fn remove_use(conn: &Connection, item_id: i64, owner: Owner) -> Result<()> {
    let (course, assessment) = owner.ids();
    conn.execute(
        "DELETE FROM library_uses WHERE item_id = ?1 AND course_id IS ?2 AND assessment_id IS ?3",
        params![item_id, course, assessment],
    )?;
    reindex(conn, item_id)
}

// ---- the Library screens

/// Items under one course (render 5); `course_id` `None` is "No course" (items used nowhere).
#[derive(Clone, Debug, PartialEq)]
pub struct CourseGroup {
    pub course_id: Option<i64>,
    pub code: Option<String>,
    pub items: Vec<Item>,
}

/// Items grouped by course: an item under every course it is used in, then "No course" for items with
/// no uses. Courses by code, items by title.
pub fn by_course(conn: &Connection) -> Result<Vec<CourseGroup>> {
    let all = items(conn)?;
    let mut st = conn.prepare(
        "SELECT DISTINCT c.id, c.code, u.item_id FROM library_uses u \
         LEFT JOIN assessments a ON a.id = u.assessment_id \
         JOIN courses c ON c.id = COALESCE(u.course_id, a.course_id) ORDER BY c.code, c.id",
    )?;
    let pairs: Vec<(i64, String, i64)> = st
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
        .collect::<rusqlite::Result<_>>()?;
    let mut groups: Vec<CourseGroup> = Vec::new();
    for (course, code, item_id) in &pairs {
        if groups.last().is_none_or(|g| g.course_id != Some(*course)) {
            groups.push(CourseGroup {
                course_id: Some(*course),
                code: Some(code.clone()),
                items: Vec::new(),
            });
        }
        if let Some(g) = groups.last_mut() {
            g.items
                .extend(all.iter().filter(|i| i.id == *item_id).cloned());
        }
    }
    for g in &mut groups {
        g.items.sort_by_key(|i| i.title.to_lowercase());
    }
    let used: HashSet<i64> = conn
        .prepare("SELECT item_id FROM library_uses")?
        .query_map([], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    let loose: Vec<Item> = all.into_iter().filter(|i| !used.contains(&i.id)).collect();
    if !loose.is_empty() {
        groups.push(CourseGroup {
            course_id: None,
            code: None,
            items: loose,
        });
    }
    Ok(groups)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Filter {
    All,
    /// Used somewhere.
    Cited,
    /// Used nowhere: a reading list.
    Unlinked,
}

/// A row of the References view (render 6).
#[derive(Clone, Debug, PartialEq)]
pub struct Reference {
    pub item: Item,
    /// The entry's own key.
    pub key: String,
    pub uses: Vec<Use>,
}

/// Items with a BibTeX entry, filtered, and matched by `query` against title, authors, keys, keywords,
/// notes and the names of the courses and assessments each is used in. An empty query matches all.
pub fn references(conn: &Connection, filter: Filter, query: &str) -> Result<Vec<Reference>> {
    let hits: Option<HashSet<i64>> = if query.trim().is_empty() {
        None
    } else {
        Some(
            search::search(conn, query)?
                .into_iter()
                .filter(|h| h.area == "library")
                .map(|h| h.row_id)
                .collect(),
        )
    };
    let mut out = Vec::new();
    for item in load_items(conn, "WHERE bibtex IS NOT NULL", [])? {
        if hits.as_ref().is_some_and(|h| !h.contains(&item.id)) {
            continue;
        }
        let used = uses(conn, item.id)?;
        let keep = match filter {
            Filter::All => true,
            Filter::Cited => !used.is_empty(),
            Filter::Unlinked => used.is_empty(),
        };
        if keep {
            let key = item
                .bibtex
                .as_deref()
                .and_then(|b| bibtex::parse(b).into_iter().next())
                .map(|e| e.key)
                .unwrap_or_default();
            out.push(Reference {
                item,
                key,
                uses: used,
            });
        }
    }
    Ok(out)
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
    let mut st = conn.prepare(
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
    search::index(conn, "library", item_id, &text.join(" "))
}

/// Re-indexes the items used by a course (and its assessments) or by one assessment, after a rename.
pub fn reindex_users(conn: &Connection, owner: Owner) -> Result<()> {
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
    let ids: Vec<i64> = conn
        .prepare(sql)?
        .query_map([id], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    ids.into_iter().try_for_each(|i| reindex(conn, i))
}

#[cfg(test)]
mod tests;
