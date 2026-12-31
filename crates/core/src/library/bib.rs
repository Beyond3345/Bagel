//! BibTeX in and out: paste, edit by hand, and append to a project's `.bib`.

use std::path::Path;

use rusqlite::{Connection, OptionalExtension, params};

use super::{
    ItemInput, add_item, edit_item, in_a_bib, item, join_keywords, merge_keywords, opt, reindex,
    update_item,
};
use crate::bibtex::{self, Entry, Identity};
use crate::{Error, Result};

/// Records (or refreshes) the use of an item in an assessment's `.bib`. A use linked by hand, or one
/// from another `.bib` of the project, becomes this one: an item is listed once for an assessment.
pub(super) fn record_bib_use(
    conn: &Connection,
    item_id: i64,
    assessment_id: i64,
    key: &str,
    file: &str,
) -> Result<()> {
    let row: Option<i64> = conn
        .query_row(
            "SELECT id FROM library_uses WHERE item_id = ?1 AND assessment_id = ?2 \
             ORDER BY bib_file IS ?3 DESC, bib_file IS NULL DESC, id",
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
        "DELETE FROM library_uses WHERE item_id = ?1 AND assessment_id = ?2 AND id <> ?3",
        params![item_id, assessment_id, row],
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

/// An item, and what its entry is known by; without one, `raw` is empty and it goes by its fields.
pub(super) struct Known {
    pub(super) id: i64,
    key: String,
    raw: String,
    pub(super) ident: Identity,
}

impl Known {
    pub(super) fn new(id: i64, e: &Entry) -> Self {
        Self {
            id,
            key: e.key.clone(),
            raw: e.raw.clone(),
            ident: bibtex::identity(e),
        }
    }
    /// The same entry to the letter, or the same work.
    pub(super) fn is(&self, e: &Entry, ident: &Identity) -> bool {
        if self.raw.is_empty() {
            return bibtex::same_as_typed(&self.ident, ident);
        }
        self.raw == e.raw || bibtex::same_work(&self.ident, ident)
    }
}

pub(super) fn bib_index(conn: &Connection) -> Result<Vec<Known>> {
    let mut st = conn.prepare("SELECT id, bibtex FROM library_items WHERE bibtex IS NOT NULL")?;
    let rows: Vec<(i64, String)> = st
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    let mut known: Vec<Known> = rows
        .into_iter()
        .filter_map(|(id, text)| Some(Known::new(id, bibtex::parse(&text).first()?)))
        .collect();
    // after those with an entry: one of them is the better match
    let mut st = conn.prepare(
        "SELECT id, title, creators, year, url FROM library_items \
         WHERE bibtex IS NULL AND creators IS NOT NULL AND year IS NOT NULL",
    )?;
    let typed = st.query_map([], |r| {
        Ok(Known {
            id: r.get(0)?,
            key: String::new(),
            raw: String::new(),
            ident: bibtex::typed_identity(
                &r.get::<_, String>(1)?,
                &r.get::<_, String>(2)?,
                &r.get::<_, i64>(3)?.to_string(),
                &r.get::<_, Option<String>>(4)?.unwrap_or_default(),
            ),
        })
    })?;
    for k in typed {
        known.push(k?);
    }
    Ok(known)
}

/// Writes an entry into a new item, or over `existing` (Spectrum's file wins; the kind, notes and file
/// stay yours, as does what the entry says nothing about, and keywords merge).
pub(super) fn save_entry(conn: &Connection, e: &Entry, existing: Option<i64>) -> Result<i64> {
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

/// What a paste did: new items, entries the Library already had, and items typed by hand that had
/// no entry and got theirs.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Pasted {
    pub added: Vec<i64>,
    pub already: Vec<i64>,
    pub filled: Vec<i64>,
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
        if let Some(at) = index.iter().position(|k| k.is(e, &id)) {
            let found = index[at].id;
            if index[at].raw.is_empty() {
                save_entry(conn, e, Some(found))?;
                reindex(conn, found)?;
                index[at] = Known::new(found, e);
                out.filled.push(found);
            } else {
                out.already.push(found);
            }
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

/// Saves the Library's form: a new item, or `editing` the one with this id, whose form was opened with
/// these fields. `was` is the entry the form was opened with. Only what changed since is written, so a
/// form left open never puts old values back. Returns the item, and the `.bib` that has the entry by now when a change to it was left out.
pub fn save_item(
    conn: &Connection,
    editing: Option<(i64, &ItemInput)>,
    input: &ItemInput,
    was: &str,
    entry: &str,
) -> Result<(i64, Option<String>)> {
    let changed = entry.trim() != was.trim();
    let Some((id, opened)) = editing else {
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
    edit_item(conn, id, opened, input)?;
    if !changed {
        return Ok((id, None));
    }
    if let Some((_, file)) = in_a_bib(conn, id)? {
        return Ok((id, Some(file)));
    }
    set_bibtex(conn, id, entry)?;
    Ok((id, None))
}

pub(super) fn file_name(bib: &Path) -> String {
    bib.file_name().map_or_else(
        || "references.bib".into(),
        |n| n.to_string_lossy().into_owned(),
    )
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
