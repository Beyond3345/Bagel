//! Records: one role, project, award or course of study, with earlier roles at the same place
//! stacked under the newest. Dates are `YYYY-MM`; `ends` may be `present`.

use std::collections::HashMap;

use rusqlite::{Connection, OptionalExtension, Row, params};

use super::months::{is_present, parse_month};
use super::{found, section};
use crate::library::opt;
use crate::{Error, Result, courses, search};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct EntryLink {
    pub label: String,
    pub url: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub id: i64,
    pub section_id: i64,
    /// Set on an earlier role: the record it stacks under.
    pub parent_id: Option<i64>,
    pub title: String,
    pub place: Option<String>,
    /// `2026-09`
    pub starts: Option<String>,
    /// `2027-06`, or `present` (prints "Present").
    pub ends: Option<String>,
    /// What you did, one line each.
    pub bullets: Vec<String>,
    /// A project's links, shown where the dates would be.
    pub links: Vec<EntryLink>,
    /// The graded assessment it was saved from.
    pub assessment_id: Option<i64>,
}

impl Entry {
    pub fn present(&self) -> bool {
        self.ends.as_deref() == Some("present")
    }
}

/// What a user typed: months in any reasonable form (`Sep 2026`, `2026-09`). `ends` is `present`
/// when "now" is ticked.
#[derive(Clone, Debug, Default)]
pub struct EntryInput {
    pub title: String,
    pub place: Option<String>,
    pub starts: Option<String>,
    pub ends: Option<String>,
    pub bullets: Vec<String>,
    pub links: Vec<EntryLink>,
}

const COLS: &str =
    "id, section_id, parent_id, title, place, starts, ends, bullets, links, assessment_id";

fn entry_row(r: &Row) -> rusqlite::Result<Entry> {
    let bullets: Option<String> = r.get(7)?;
    let links: Option<String> = r.get(8)?;
    Ok(Entry {
        id: r.get(0)?,
        section_id: r.get(1)?,
        parent_id: r.get(2)?,
        title: r.get(3)?,
        place: r.get(4)?,
        starts: r.get(5)?,
        ends: r.get(6)?,
        bullets: lines(bullets.as_deref()).map(str::to_owned).collect(),
        links: lines(links.as_deref())
            .map(|l| match l.rsplit_once(' ') {
                Some((label, url)) => EntryLink {
                    label: label.trim().to_owned(),
                    url: url.to_owned(),
                },
                None => EntryLink {
                    label: l.to_owned(),
                    url: l.to_owned(),
                },
            })
            .collect(),
        assessment_id: r.get(9)?,
    })
}

fn lines(s: Option<&str>) -> impl Iterator<Item = &str> {
    s.unwrap_or_default()
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
}

/// The checked row: title, place, starts, ends, bullets, links.
type Checked = (
    String,
    Option<String>,
    Option<String>,
    Option<String>,
    Option<String>,
    Option<String>,
);

fn check(e: &EntryInput) -> Result<Checked> {
    let title = e.title.trim();
    if title.is_empty() {
        return Err(Error::Rule(
            "Enter a title, for example Engineering intern.".into(),
        ));
    }
    let month = |s: &Option<String>, ends: bool| {
        opt(s.as_deref())
            .map(|s| match parse_month(&s) {
                Some(m) => Ok(m),
                None if ends && is_present(&s) => Ok("present".to_owned()),
                None => Err(Error::Rule(
                    "Enter dates as a month and a year, for example Sep 2026 or 2026-09.".into(),
                )),
            })
            .transpose()
    };
    let (starts, ends) = (month(&e.starts, false)?, month(&e.ends, true)?);
    match (&starts, &ends) {
        (None, Some(_)) => {
            return Err(Error::Rule(
                "Enter when it started as well as when it ended.".into(),
            ));
        }
        (Some(s), Some(e)) if e != "present" && e < s => {
            return Err(Error::Rule(
                "It ends before it starts. Check the two dates.".into(),
            ));
        }
        _ => {}
    }
    let bullets: Vec<&str> = e
        .bullets
        .iter()
        .map(|b| b.trim())
        .filter(|b| !b.is_empty())
        .collect();
    let mut links = Vec::new();
    for l in &e.links {
        let url = l.url.trim();
        if url.is_empty() || url.contains(char::is_whitespace) {
            return Err(Error::Rule(
                "A link needs an address with no spaces, for example https://example.com.".into(),
            ));
        }
        let label = l.label.split_whitespace().collect::<Vec<_>>().join(" ");
        links.push(if label.is_empty() {
            url.to_owned()
        } else {
            format!("{label} {url}")
        });
    }
    let join = |v: Vec<String>| (!v.is_empty()).then(|| v.join("\n"));
    Ok((
        title.to_owned(),
        opt(e.place.as_deref()),
        starts,
        ends,
        join(bullets.into_iter().map(str::to_owned).collect()),
        join(links),
    ))
}

fn insert(
    conn: &Connection,
    section_id: i64,
    parent_id: Option<i64>,
    e: &EntryInput,
) -> Result<i64> {
    let (title, place, starts, ends, bullets, links) = check(e)?;
    let id = crate::db::new_id();
    conn.execute(
        "INSERT INTO cv_entries (id, section_id, parent_id, title, place, starts, ends, bullets, links)
         VALUES (?9, ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        params![
            section_id, parent_id, title, place, starts, ends, bullets, links, id
        ],
    )?;
    reindex(conn, id)?;
    Ok(id)
}

/// A new record in a section of records.
pub fn add_entry(conn: &Connection, section_id: i64, e: &EntryInput) -> Result<i64> {
    if section(conn, section_id)?.kind != "entries" {
        return Err(Error::Rule(
            "Records go in a section of records, not of skills. Choose another section.".into(),
        ));
    }
    insert(conn, section_id, None, e)
}

/// An earlier role at the same place, stacked under `parent_id`.
pub fn add_role(conn: &Connection, parent_id: i64, e: &EntryInput) -> Result<i64> {
    let parent = entry(conn, parent_id)?;
    if parent.parent_id.is_some() {
        return Err(Error::Rule(
            "Earlier roles stack under the newest role only. Add it to the record above.".into(),
        ));
    }
    insert(conn, parent.section_id, Some(parent_id), e)
}

pub fn update_entry(conn: &Connection, id: i64, e: &EntryInput) -> Result<()> {
    let (title, place, starts, ends, bullets, links) = check(e)?;
    found(
        conn.execute(
            "UPDATE cv_entries SET title = ?2, place = ?3, starts = ?4, ends = ?5, bullets = ?6,
             links = ?7 WHERE id = ?1",
            params![id, title, place, starts, ends, bullets, links],
        )?,
        "That record",
    )?;
    reindex(conn, id)
}

/// Moves a record to another section of records; its earlier roles go with it.
pub fn move_entry(conn: &Connection, id: i64, section_id: i64) -> Result<()> {
    if section(conn, section_id)?.kind != "entries" {
        return Err(Error::Rule(
            "Records go in a section of records, not of skills. Choose another section.".into(),
        ));
    }
    if entry(conn, id)?.parent_id.is_some() {
        return Err(Error::Rule(
            "An earlier role stays with the newest one. Move that record instead.".into(),
        ));
    }
    conn.execute(
        "UPDATE cv_entries SET section_id = ?2 WHERE id = ?1 OR parent_id = ?1",
        [id, section_id],
    )?;
    Ok(())
}

/// Removes a record with its earlier roles and files.
pub fn remove_entry(conn: &Connection, id: i64) -> Result<()> {
    found(
        conn.execute("DELETE FROM cv_entries WHERE id = ?1", [id])?,
        "That record",
    )?;
    Ok(())
}

pub fn entry(conn: &Connection, id: i64) -> Result<Entry> {
    conn.query_row(
        &format!("SELECT {COLS} FROM cv_entries WHERE id = ?1"),
        [id],
        entry_row,
    )
    .optional()?
    .ok_or_else(|| Error::Rule("That record no longer exists.".into()))
}

/// Your own order within one month, then newest first; ongoing ones (`present`) before finished ones that started at the same time.
const NEWEST_FIRST: &str =
    "ORDER BY starts IS NULL, starts DESC, sort, ends = 'present' DESC, ends DESC, id DESC";

/// The records of a section, without their earlier roles.
pub fn entries(conn: &Connection, section_id: i64) -> Result<Vec<Entry>> {
    let mut st = conn.prepare(&format!(
        "SELECT {COLS} FROM cv_entries WHERE section_id = ?1 AND parent_id IS NULL {NEWEST_FIRST}"
    ))?;
    Ok(st
        .query_map([section_id], entry_row)?
        .collect::<rusqlite::Result<_>>()?)
}

/// The earlier roles stacked under a record.
pub fn roles(conn: &Connection, parent_id: i64) -> Result<Vec<Entry>> {
    let mut st = conn.prepare(&format!(
        "SELECT {COLS} FROM cv_entries WHERE parent_id = ?1 {NEWEST_FIRST}"
    ))?;
    Ok(st
        .query_map([parent_id], entry_row)?
        .collect::<rusqlite::Result<_>>()?)
}

/// How many more roles and how many files each record has; one with neither isn't there.
pub fn counts(conn: &Connection) -> Result<HashMap<i64, (u32, u32)>> {
    let mut st = conn.prepare(
        "SELECT id, sum(role), sum(1 - role) FROM (
           SELECT parent_id AS id, 1 AS role FROM cv_entries WHERE parent_id IS NOT NULL
           UNION ALL SELECT entry_id, 0 FROM attachments WHERE entry_id IS NOT NULL) GROUP BY id",
    )?;
    Ok(st
        .query_map([], |r| Ok((r.get(0)?, (r.get(1)?, r.get(2)?))))?
        .collect::<rusqlite::Result<_>>()?)
}

/// The record's neighbours in the list that have the same start, or no dates either: only among
/// these is the order yours. With itself, in the order shown.
pub fn alike(conn: &Connection, e: &Entry) -> Result<Vec<i64>> {
    let all = match e.parent_id {
        Some(parent) => roles(conn, parent)?,
        None => entries(conn, e.section_id)?,
    };
    let same = all.into_iter().filter(|o| o.starts == e.starts);
    Ok(same.map(|o| o.id).collect())
}

/// Moves a record one place up or down among those of the same month.
pub fn shift_entry(conn: &Connection, id: i64, up: bool) -> Result<()> {
    let mut ids = alike(conn, &entry(conn, id)?)?;
    let at = ids.iter().position(|i| *i == id).unwrap_or_default();
    let to = if up { at.checked_sub(1) } else { Some(at + 1) };
    match to.filter(|to| *to < ids.len()) {
        Some(to) => {
            ids.swap(at, to);
            super::reorder(conn, "cv_entries", &ids)
        }
        None => Ok(()),
    }
}

fn reindex(conn: &Connection, id: i64) -> Result<()> {
    let e = entry(conn, id)?;
    let mut text = vec![e.title.clone()];
    text.extend(e.place.clone());
    text.extend(e.bullets.iter().cloned());
    search::index(conn, "cv_entry", id, &text.join(" "))
}

/// "Save as CV record": a graded assessment becomes a record in `section_id`, dated the month it
/// was due, its place the course. Each assessment is saved once.
pub fn save_assessment(conn: &Connection, assessment_id: i64, section_id: i64) -> Result<i64> {
    let a = courses::assessment(conn, assessment_id)?;
    if a.status != "graded" {
        return Err(Error::Rule(
            "Only a graded assessment can be saved as a record. Enter its mark first.".into(),
        ));
    }
    let saved: Option<String> = conn
        .query_row(
            "SELECT title FROM cv_entries WHERE assessment_id = ?1",
            [assessment_id],
            |r| r.get(0),
        )
        .optional()?;
    if let Some(title) = saved {
        return Err(Error::Rule(format!(
            "This assessment is already saved as the record \"{title}\". Edit that record instead."
        )));
    }
    let course = courses::course(conn, a.course_id)?;
    let id = add_entry(
        conn,
        section_id,
        &EntryInput {
            title: a.title.clone(),
            place: Some(format!("{} {}", course.code, course.name)),
            starts: a.due.get(..7).map(str::to_owned),
            ..EntryInput::default()
        },
    )?;
    conn.execute(
        "UPDATE cv_entries SET assessment_id = ?2 WHERE id = ?1",
        params![id, assessment_id],
    )?;
    Ok(id)
}
