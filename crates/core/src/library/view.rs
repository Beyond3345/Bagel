//! What the Library's two screens list: items by course, and the references with where each is used.

use std::collections::{HashMap, HashSet};

use rusqlite::Connection;

use super::{Item, Use, items, load_items, uses};
use crate::{Result, bibtex, search};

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

/// One course's items, by title: its group of `by_course` without reading the others'.
pub fn of_course(conn: &Connection, id: i64) -> Result<Vec<Item>> {
    let ids = super::users(conn, super::Owner::Course(id))?;
    let items: Result<Vec<Item>> = ids.into_iter().map(|i| super::item(conn, i)).collect();
    let mut items = items?;
    items.sort_by_key(|i| i.title.to_lowercase());
    Ok(items)
}

/// The items a course has only through an assessment, with the first one's title.
pub fn only_by_assessments(conn: &Connection, course_id: i64) -> Result<HashMap<i64, String>> {
    Ok(conn
        .prepare(
            "SELECT u.item_id, min(a.title) FROM library_uses u \
             JOIN assessments a ON a.id = u.assessment_id WHERE a.course_id = ?1 \
             AND u.item_id NOT IN (SELECT item_id FROM library_uses WHERE course_id = ?1) \
             GROUP BY u.item_id",
        )?
        .query_map([course_id], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?)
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

impl Filter {
    pub fn keeps(self, r: &Reference) -> bool {
        match self {
            Self::All => true,
            Self::Cited => !r.uses.is_empty(),
            Self::Unlinked => r.uses.is_empty(),
        }
    }
}

/// The items a search finds; `None` for an empty search, which matches all.
pub fn matching(conn: &Connection, query: &str) -> Result<Option<HashSet<i64>>> {
    if query.trim().is_empty() {
        return Ok(None);
    }
    let hits = search::search(conn, query)?.into_iter();
    Ok(Some(
        hits.filter(|h| h.area == "library")
            .map(|h| h.row_id)
            .collect(),
    ))
}

/// How many items have a BibTeX entry.
pub fn reference_count(conn: &Connection) -> Result<usize> {
    let n: i64 = conn.query_row(
        "SELECT count(*) FROM library_items WHERE bibtex IS NOT NULL",
        [],
        |r| r.get(0),
    )?;
    Ok(usize::try_from(n).unwrap_or_default())
}

/// Items with a BibTeX entry, filtered, and matched by `query` against title, authors, keys, keywords,
/// notes and the names of the courses and assessments each is used in. An empty query matches all.
pub fn references(conn: &Connection, filter: Filter, query: &str) -> Result<Vec<Reference>> {
    let hits = matching(conn, query)?;
    let mut out = Vec::new();
    for item in load_items(conn, "WHERE bibtex IS NOT NULL", [])? {
        if hits.as_ref().is_some_and(|h| !h.contains(&item.id)) {
            continue;
        }
        let entry = item.bibtex.as_deref().map(bibtex::parse);
        let r = Reference {
            key: entry
                .and_then(|e| e.into_iter().next())
                .map_or_default(|e| e.key),
            uses: uses(conn, item.id)?,
            item,
        };
        if filter.keeps(&r) {
            out.push(r);
        }
    }
    Ok(out)
}
