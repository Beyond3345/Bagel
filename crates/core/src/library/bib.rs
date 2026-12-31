//! BibTeX in and out: paste, edit by hand, and append to a project's `.bib`.

use std::path::Path;

use rusqlite::{Connection, OptionalExtension, params};

use super::{
    Item, ItemInput, add_item, edit_item, in_a_bib, item, join_keywords, merge_keywords, opt,
    reindex, update_item,
};
use crate::bibtex::{self, Broken, Entry, Identity};
use crate::{Error, Result};

/// Records (or refreshes) the use of an item in an assessment's `.bib`. A use linked by hand, or one
/// from another `.bib` of the project, becomes this one: an item is listed once for an assessment.
pub(super) fn record_bib_use(
    conn: &Connection,
    item_id: i64,
    assessment_id: i64,
    e: &Entry,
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
            "INSERT INTO library_uses (id, item_id, assessment_id, cite_key, bib_file, in_bib, entry) \
             VALUES (?5, ?1, ?2, ?3, ?4, 1, ?6)",
            params![item_id, assessment_id, e.key, file, crate::db::new_id(), e.raw],
        )?;
        return Ok(());
    };
    conn.execute(
        "UPDATE library_uses SET cite_key = ?2, bib_file = ?3, in_bib = 1, entry = ?4 WHERE id = ?1",
        params![row, e.key, file, e.raw],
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
#[derive(Clone)]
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

/// What an entry says, as people read it.
pub(super) struct Said {
    pub(super) title: Option<String>,
    pub(super) creators: Option<String>,
    pub(super) year: Option<i32>,
    pub(super) url: Option<String>,
    pub(super) keywords: String,
}

pub(super) fn said(e: &Entry) -> Said {
    let authors = if e.get("author").is_empty() {
        e.get("editor")
    } else {
        e.get("author")
    };
    Said {
        title: opt(Some(&bibtex::latex_to_text(e.get("title")))),
        creators: opt(Some(&bibtex::latex_to_text(authors))),
        year: bibtex::identity(e).year.parse().ok(),
        url: opt(Some(&bibtex::plain_url(e.get("url")))),
        keywords: bibtex::latex_to_text(e.get("keywords")),
    }
}

/// An item's own keywords with an entry's, without those an older Bagel took over in TeX.
fn with_keywords(conn: &Connection, id: i64, said: &Said) -> Result<Option<String>> {
    let mine: Option<String> = conn.query_row(
        "SELECT keywords FROM library_items WHERE id = ?1",
        [id],
        |r| r.get(0),
    )?;
    let mine = merge_keywords(mine.as_deref());
    let mine: Vec<String> = mine.iter().map(|k| bibtex::latex_to_text(k)).collect();
    let words = mine
        .iter()
        .map(String::as_str)
        .chain([said.keywords.as_str()]);
    Ok(join_keywords(&merge_keywords(words)))
}

/// Another project's entry for a work the Library follows already: it gives only what the item
/// lacks, and its keywords.
pub(super) fn fill_gaps(conn: &Connection, e: &Entry, id: i64) -> Result<()> {
    let said = said(e);
    let keywords = with_keywords(conn, id, &said)?;
    conn.execute(
        "UPDATE library_items SET creators = COALESCE(creators, ?2), year = COALESCE(year, ?3), \
         url = COALESCE(url, ?4), keywords = ?5 WHERE id = ?1",
        params![id, said.creators, said.year, said.url, keywords],
    )?;
    Ok(())
}

/// Writes an entry into a new item, or over `existing` (Spectrum's file wins; the kind, notes and file
/// stay yours, as does what the entry says nothing about, and keywords merge).
pub(super) fn save_entry(conn: &Connection, e: &Entry, existing: Option<i64>) -> Result<i64> {
    let said = said(e);
    let Some(id) = existing else {
        let new_id = crate::db::new_id();
        conn.execute(
            "INSERT INTO library_items (id, kind, title, creators, year, url, bibtex, keywords) \
             VALUES (?8, ?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![
                kind_of(e),
                said.title.as_ref().unwrap_or(&e.key),
                said.creators,
                said.year,
                said.url,
                e.raw,
                join_keywords(&merge_keywords([said.keywords.as_str()])),
                new_id
            ],
        )?;
        return Ok(new_id);
    };
    let keywords = with_keywords(conn, id, &said)?;
    conn.execute(
        "UPDATE library_items SET title = COALESCE(?2, title), creators = COALESCE(?3, creators), \
         year = COALESCE(?4, year), url = COALESCE(?5, url), bibtex = ?6, keywords = ?7 WHERE id = ?1",
        params![
            id,
            said.title,
            said.creators,
            said.year,
            said.url,
            e.raw,
            keywords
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
    /// What looked like an entry and couldn't be read.
    pub broken: Vec<Broken>,
}

/// "Paste BibTeX": adds each entry as an unlinked reference, unless the Library already has that work.
pub fn paste_bibtex(conn: &Connection, text: &str) -> Result<Pasted> {
    let mut index = bib_index(conn)?;
    let keys: Vec<String> = index.iter().map(|k| k.key.clone()).collect();
    let entries = bibtex::parse_typed(text, &keys);
    let broken = bibtex::parse_noting(text).1;
    if entries.is_empty() {
        if !broken.is_empty() {
            return Err(Error::Rule(cannot_read(&broken)));
        }
        return Err(Error::Rule(
            "No BibTeX entry was found in what you pasted. Paste text that starts with @, for example \
             @article{key, title = {...}}."
                .into(),
        ));
    }
    let tx = conn.unchecked_transaction()?;
    let mut out = Pasted {
        broken,
        ..Pasted::default()
    };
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

/// Why entries didn't go in, and what to do.
pub fn cannot_read(broken: &[Broken]) -> String {
    let which: Vec<String> = broken.iter().map(ToString::to_string).collect();
    format!(
        "Bagel can't read {} ({}). Check that every {{ has its }}, then add it again.",
        if broken.len() == 1 {
            "this entry"
        } else {
            "these entries"
        },
        which.join("; ")
    )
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
    let broken = bibtex::parse_noting(text).1;
    if !entries.is_empty() && !broken.is_empty() {
        return Err(Error::Rule(cannot_read(&broken)));
    }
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

/// What adding a reference to a project did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InProject {
    /// The key to cite.
    pub key: String,
    /// The key of the entry it takes details from, when neither the file nor the Library has it.
    pub lacks: Option<String>,
}

/// "Add from Library" on an assessment with a project: appends the item's entry to `bib` (every existing
/// byte kept) and records the use. When the file already has that work, nothing is written and its key is
/// used. An entry this one takes details from goes in after it, where BibTeX wants it.
pub fn add_reference_to_project(
    conn: &Connection,
    item_id: i64,
    assessment_id: i64,
    bib: &Path,
) -> Result<InProject> {
    add_reference_as(conn, item_id, assessment_id, bib, None)
}

/// When the project uses the item's citation key for another work: a key like it that is free there,
/// for `add_reference_as`.
pub fn other_key(
    conn: &Connection,
    item_id: i64,
    assessment_id: i64,
    bib: &Path,
) -> Result<Option<String>> {
    let Some(entry) = entry_of(&item(conn, item_id)?) else {
        return Ok(None);
    };
    let known = Known::new(item_id, &entry);
    let there = bibtex::parse(&bibtex::read(bib)?);
    let is = |x: &Entry| x.key.eq_ignore_ascii_case(&entry.key);
    if !there.iter().any(is) || there.iter().any(|x| known.is(x, &bibtex::identity(x))) {
        return Ok(None);
    }
    // the project's other files have keys too
    let mut st = conn.prepare(
        "SELECT cite_key FROM library_uses WHERE assessment_id = ?1 AND cite_key IS NOT NULL",
    )?;
    let mut keys: Vec<String> = st
        .query_map([assessment_id], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    keys.extend(there.into_iter().map(|e| e.key));
    let used = |k: &str| keys.iter().any(|x| x.eq_ignore_ascii_case(k));
    Ok(Some(bibtex::free_key(&entry.key, used)))
}

fn entry_of(it: &Item) -> Option<Entry> {
    bibtex::parse(it.bibtex.as_deref()?).into_iter().next()
}

/// `add_reference_to_project` with `key` in place of the entry's own, in the project alone: the item
/// keeps its entry.
pub fn add_reference_as(
    conn: &Connection,
    item_id: i64,
    assessment_id: i64,
    bib: &Path,
    key: Option<&str>,
) -> Result<InProject> {
    crate::courses::assessment(conn, assessment_id)?;
    // appending would make a moved project's old folder again
    if !bib.parent().is_some_and(Path::is_dir) {
        return Err(Error::Rule(format!(
            "The project folder of {} isn't there any more, so nothing was added. Relink the project under Working files, then add it again.",
            bib.display()
        )));
    }
    let it = item(conn, item_id)?;
    let Some(entry) = entry_of(&it) else {
        return Err(Error::Rule(format!(
            "'{}' has no BibTeX entry, so it cannot go into a .bib. Add one with Edit in the Library first.",
            it.title
        )));
    };
    let entry = key.map_or_else(|| entry.clone(), |key| bibtex::with_key(&entry, key));
    let file = file_name(bib);
    let existing = bibtex::parse(&bibtex::read(bib)?);
    let known = Known::new(item_id, &entry);
    let mut lacks = None;
    let there = if let Some(same) = existing.iter().find(|x| known.is(x, &bibtex::identity(x))) {
        same.clone()
    } else if existing
        .iter()
        .any(|x| x.key.eq_ignore_ascii_case(&entry.key))
    {
        return Err(Error::Rule(format!(
            "{file} already has a different entry with the key {}. Change the key in this item's BibTeX \
             (Library > Edit) or the other one in Spectrum, or add it under another key.",
            entry.key
        )));
    } else {
        let mut text = entry.raw.clone();
        let parent = entry.get("crossref").trim();
        if !parent.is_empty() && !existing.iter().any(|x| x.key.eq_ignore_ascii_case(parent)) {
            match entry_of_key(conn, parent)? {
                Some(p) => text = format!("{text}\n\n{}", p.raw),
                None => lacks = Some(parent.to_owned()),
            }
        }
        bibtex::append(bib, &text)?;
        entry.clone()
    };
    let name = super::follow::name_of(conn, assessment_id, bib)?;
    record_bib_use(conn, item_id, assessment_id, &there, &name)?;
    reindex(conn, item_id)?;
    Ok(InProject {
        key: there.key,
        lacks,
    })
}

/// A Library entry by its citation key.
fn entry_of_key(conn: &Connection, key: &str) -> Result<Option<Entry>> {
    let mut st = conn.prepare("SELECT bibtex FROM library_items WHERE bibtex IS NOT NULL")?;
    let all = st.query_map([], |r| r.get::<_, String>(0))?;
    for text in all {
        let first = bibtex::parse(&text?).into_iter().next();
        if let Some(e) = first.filter(|e| e.key.eq_ignore_ascii_case(key)) {
            return Ok(Some(e));
        }
    }
    Ok(None)
}
