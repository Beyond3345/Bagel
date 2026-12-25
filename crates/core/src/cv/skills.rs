//! Skills with a rating out of ten, and languages with a note.

use rusqlite::{Connection, OptionalExtension, Row, params};

use super::{found, reorder, section};
use crate::library::opt;
use crate::{Error, Result, search};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Skill {
    pub id: i64,
    pub section_id: i64,
    pub name: String,
    /// Out of ten; `None` for a language, which prints its note instead.
    pub rating: Option<u8>,
    /// "Mother tongue, IELTS 8.5".
    pub note: Option<String>,
}

pub fn add_skill(
    conn: &Connection,
    section_id: i64,
    name: &str,
    rating: Option<u8>,
    note: Option<&str>,
) -> Result<i64> {
    let name = check_skill(conn, section_id, name, rating)?;
    let new_id = crate::db::new_id();
    conn.execute(
        "INSERT INTO cv_skills (id, section_id, name, rating, note, sort)
         VALUES (?5, ?1, ?2, ?3, ?4, (SELECT coalesce(max(sort), 0) + 1 FROM cv_skills))",
        params![section_id, name, rating, opt(note), new_id],
    )?;
    let id = new_id;
    search::index(conn, "cv_skill", id, name)?;
    Ok(id)
}

pub(crate) fn update_skill(
    conn: &Connection,
    id: i64,
    name: &str,
    rating: Option<u8>,
    note: Option<&str>,
) -> Result<()> {
    let section_id = skill(conn, id)?.section_id;
    let name = check_skill(conn, section_id, name, rating)?;
    conn.execute(
        "UPDATE cv_skills SET name = ?2, rating = ?3, note = ?4 WHERE id = ?1",
        params![id, name, rating, opt(note)],
    )?;
    search::index(conn, "cv_skill", id, name)
}

fn check_skill<'a>(
    conn: &Connection,
    section_id: i64,
    name: &'a str,
    rating: Option<u8>,
) -> Result<&'a str> {
    if section(conn, section_id)?.kind != "skills" {
        return Err(Error::Rule(
            "Skills go in a skills section. Choose one, or add a section of skills.".into(),
        ));
    }
    let name = name.trim();
    if name.is_empty() {
        return Err(Error::Rule("Enter the skill or language.".into()));
    }
    if rating.is_some_and(|r| r > 10) {
        return Err(Error::Rule("A rating is out of ten: 0 to 10.".into()));
    }
    Ok(name)
}

pub fn remove_skill(conn: &Connection, id: i64) -> Result<()> {
    found(
        conn.execute("DELETE FROM cv_skills WHERE id = ?1", [id])?,
        "That skill",
    )?;
    conn.execute(
        "DELETE FROM search_index WHERE area = 'cv_skill' AND row_id = ?1",
        [id],
    )?;
    Ok(())
}

fn skill_row(r: &Row) -> rusqlite::Result<Skill> {
    Ok(Skill {
        id: r.get(0)?,
        section_id: r.get(1)?,
        name: r.get(2)?,
        rating: r.get(3)?,
        note: r.get(4)?,
    })
}

pub fn skills(conn: &Connection, section_id: i64) -> Result<Vec<Skill>> {
    let mut st = conn.prepare(
        "SELECT id, section_id, name, rating, note FROM cv_skills WHERE section_id = ?1 ORDER BY sort, id",
    )?;
    Ok(st
        .query_map([section_id], skill_row)?
        .collect::<rusqlite::Result<_>>()?)
}

pub(super) fn skill(conn: &Connection, id: i64) -> Result<Skill> {
    conn.query_row(
        "SELECT id, section_id, name, rating, note FROM cv_skills WHERE id = ?1",
        [id],
        skill_row,
    )
    .optional()?
    .ok_or_else(|| Error::Rule("That skill no longer exists.".into()))
}

pub fn reorder_skills(conn: &Connection, ids: &[i64]) -> Result<()> {
    reorder(conn, "cv_skills", ids)
}
