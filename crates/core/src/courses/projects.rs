//! Projects, societies and competitions: courses rows with no term, credits or weights.

use rusqlite::{Connection, params};

use super::{COURSE_COLS, Course, CourseInput, PROJECT_KINDS, course_row};
use crate::links::Owner;
use crate::{Error, Result, library, search};

fn check_project(kind: &str, name: &str) -> Result<String> {
    if !PROJECT_KINDS.contains(&kind) {
        return Err(Error::Rule(format!("'{kind}' is not a kind of project.")));
    }
    let name = name.trim();
    if name.is_empty() {
        return Err(Error::Rule("Enter a name, for example Robocon.".into()));
    }
    Ok(name.to_owned())
}

fn project_taken(conn: &Connection, name: &str, except: i64) -> Result<()> {
    let n: i64 = conn.query_row(
        "SELECT count(*) FROM courses WHERE term_id IS NULL AND lower(name) = lower(?1) AND id <> ?2",
        params![name, except],
        |r| r.get(0),
    )?;
    if n > 0 {
        return Err(Error::Rule(format!(
            "There is already a project called {name}."
        )));
    }
    Ok(())
}

pub fn add_project(
    conn: &Connection,
    kind: &str,
    name: &str,
    icon: Option<&str>,
    hue: Option<&str>,
) -> Result<i64> {
    let name = check_project(kind, name)?;
    project_taken(conn, &name, 0)?;
    let id = crate::db::new_id();
    conn.execute(
        "INSERT INTO courses (id, term_id, kind, code, name, credits, icon, hue) VALUES (?1, NULL, ?2, ?3, ?3, 0, ?4, ?5)",
        params![id, kind, name, icon, hue],
    )?;
    super::colour_new(conn, id)?;
    search::index(conn, "course", id, &name)?;
    Ok(id)
}

/// A project's name, icon and colour; `c.code` carries its kind.
pub(super) fn update_project(conn: &Connection, id: i64, c: &CourseInput) -> Result<()> {
    let name = check_project(&c.code, &c.name)?;
    project_taken(conn, &name, id)?;
    conn.execute(
        "UPDATE courses SET kind = ?2, code = ?3, name = ?3, icon = ?4, hue = ?5 WHERE id = ?1",
        params![id, c.code, name, c.icon, c.hue],
    )?;
    search::index(conn, "course", id, &name)?;
    library::reindex_users(conn, Owner::Course(id))
}

/// Puts a project away, or brings it back. Nothing in it changes.
pub fn set_archived(conn: &Connection, id: i64, archived: bool) -> Result<()> {
    let n = conn.execute(
        "UPDATE courses SET archived = ?2 WHERE id = ?1 AND term_id IS NULL",
        params![id, archived],
    )?;
    if n == 0 {
        return Err(Error::Rule("That project no longer exists.".into()));
    }
    Ok(())
}

/// Every project, the archived ones last.
pub fn projects(conn: &Connection) -> Result<Vec<Course>> {
    let mut st = conn.prepare(&format!(
        "SELECT {COURSE_COLS} FROM courses WHERE term_id IS NULL ORDER BY archived, lower(name)"
    ))?;
    Ok(st
        .query_map([], course_row)?
        .collect::<rusqlite::Result<_>>()?)
}

/// The input that keeps a course or project as it is, for changing only its icon and colour.
pub fn input_of(c: &Course) -> CourseInput {
    CourseInput {
        code: if c.is_project() {
            c.kind.clone()
        } else {
            c.code.clone()
        },
        name: c.name.clone(),
        credits: c.credits,
        target: c.target,
        icon: c.icon.clone(),
        hue: c.hue.clone(),
    }
}
