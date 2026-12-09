//! People (lecturers and referees) and reference letters. A letter belongs to a saved referee and
//! may have no file: many referees send theirs straight to the organisation.

use rusqlite::{Connection, OptionalExtension, Row, params};

use super::found;
use crate::library::opt;
use crate::{Error, Result, dates, search};

pub const LETTER_STATUSES: [&str; 3] = ["to_ask", "asked", "received"];

// ---- people

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PersonInput {
    pub name: String,
    /// "Lecturer, Structural Analysis"
    pub role: Option<String>,
    pub organisation: Option<String>,
    pub email: Option<String>,
    pub notes: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Person {
    pub id: i64,
    pub name: String,
    pub role: Option<String>,
    pub organisation: Option<String>,
    pub email: Option<String>,
    pub notes: Option<String>,
}

fn person_row(r: &Row) -> rusqlite::Result<Person> {
    Ok(Person {
        id: r.get(0)?,
        name: r.get(1)?,
        role: r.get(2)?,
        organisation: r.get(3)?,
        email: r.get(4)?,
        notes: r.get(5)?,
    })
}

fn person_params(p: &PersonInput) -> Result<[Option<String>; 5]> {
    let name = p.name.trim();
    if name.is_empty() {
        return Err(Error::Rule("Enter the person's name.".into()));
    }
    Ok([
        Some(name.to_owned()),
        opt(p.role.as_deref()),
        opt(p.organisation.as_deref()),
        opt(p.email.as_deref()),
        opt(p.notes.as_deref()),
    ])
}

fn index_person(conn: &Connection, id: i64, p: &[Option<String>; 5]) -> Result<()> {
    let text: Vec<&str> = p[..4].iter().flatten().map(String::as_str).collect();
    search::index(conn, "person", id, &text.join(" "))
}

pub fn add_person(conn: &Connection, p: &PersonInput) -> Result<i64> {
    let v = person_params(p)?;
    let id = crate::db::new_id();
    conn.execute(
        &format!("INSERT INTO people (id, name, role, organisation, email, notes) VALUES ({id}, ?1, ?2, ?3, ?4, ?5)"),
        rusqlite::params_from_iter(&v),
    )?;
    index_person(conn, id, &v)?;
    Ok(id)
}

pub fn update_person(conn: &Connection, id: i64, p: &PersonInput) -> Result<()> {
    let [name, role, organisation, email, notes] = person_params(p)?;
    found(
        conn.execute(
            "UPDATE people SET name = ?2, role = ?3, organisation = ?4, email = ?5, notes = ?6
             WHERE id = ?1",
            params![id, name, role, organisation, email, notes],
        )?,
        "That person",
    )?;
    index_person(conn, id, &[name, role, organisation, email, notes])
}

/// Refused while the person is the referee on a letter.
pub fn remove_person(conn: &Connection, id: i64) -> Result<()> {
    let n: i64 = conn.query_row(
        "SELECT count(*) FROM letters WHERE referee_id = ?1",
        [id],
        |r| r.get(0),
    )?;
    if n > 0 {
        return Err(Error::Rule(format!(
            "This person is the referee on {n} letter(s). Remove those letters first."
        )));
    }
    found(
        conn.execute("DELETE FROM people WHERE id = ?1", [id])?,
        "That person",
    )?;
    conn.execute(
        "DELETE FROM search_index WHERE area = 'person' AND row_id = ?1",
        [id],
    )?;
    Ok(())
}

const PERSON_COLS: &str = "id, name, role, organisation, email, notes";

pub fn person(conn: &Connection, id: i64) -> Result<Person> {
    conn.query_row(
        &format!("SELECT {PERSON_COLS} FROM people WHERE id = ?1"),
        [id],
        person_row,
    )
    .optional()?
    .ok_or_else(|| Error::Rule("That person no longer exists.".into()))
}

pub fn people(conn: &Connection) -> Result<Vec<Person>> {
    let mut st = conn.prepare(&format!(
        "SELECT {PERSON_COLS} FROM people ORDER BY name COLLATE NOCASE, id"
    ))?;
    Ok(st
        .query_map([], person_row)?
        .collect::<rusqlite::Result<_>>()?)
}

// ---- letters

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LetterInput {
    pub referee_id: i64,
    pub purpose: Option<String>,
    /// `YYYY-MM-DD`
    pub asked_on: Option<String>,
    pub received_on: Option<String>,
    pub notes: Option<String>,
    /// `to_ask`, `asked` or `received`.
    pub status: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Letter {
    pub id: i64,
    pub referee_id: i64,
    pub referee: String,
    pub purpose: Option<String>,
    pub asked_on: Option<String>,
    pub received_on: Option<String>,
    pub notes: Option<String>,
    pub status: String,
}

fn check_letter(l: &LetterInput) -> Result<()> {
    if !LETTER_STATUSES.contains(&l.status.as_str()) {
        return Err(Error::Rule(format!(
            "'{}' is not a letter status. Choose to ask, asked or received.",
            l.status
        )));
    }
    for d in [&l.asked_on, &l.received_on].into_iter().flatten() {
        if !d.trim().is_empty() && !dates::is_date(d.trim()) {
            return Err(Error::Rule(
                "Enter the date as YYYY-MM-DD, for example 2026-11-24.".into(),
            ));
        }
    }
    Ok(())
}

pub fn add_letter(conn: &Connection, l: &LetterInput) -> Result<i64> {
    check_letter(l)?;
    let referee = person(conn, l.referee_id)?;
    let id = crate::db::new_id();
    conn.execute(
        "INSERT INTO letters (id, referee_id, purpose, asked_on, received_on, notes, status)
         VALUES (?7, ?1, ?2, ?3, ?4, ?5, ?6)",
        params![
            l.referee_id,
            opt(l.purpose.as_deref()),
            opt(l.asked_on.as_deref()),
            opt(l.received_on.as_deref()),
            opt(l.notes.as_deref()),
            l.status,
            id
        ],
    )?;
    index_letter(conn, id, &referee.name, l)?;
    Ok(id)
}

pub fn update_letter(conn: &Connection, id: i64, l: &LetterInput) -> Result<()> {
    check_letter(l)?;
    let referee = person(conn, l.referee_id)?;
    found(
        conn.execute(
            "UPDATE letters SET referee_id = ?2, purpose = ?3, asked_on = ?4, received_on = ?5,
             notes = ?6, status = ?7 WHERE id = ?1",
            params![
                id,
                l.referee_id,
                opt(l.purpose.as_deref()),
                opt(l.asked_on.as_deref()),
                opt(l.received_on.as_deref()),
                opt(l.notes.as_deref()),
                l.status
            ],
        )?,
        "That letter",
    )?;
    index_letter(conn, id, &referee.name, l)
}

fn index_letter(conn: &Connection, id: i64, referee: &str, l: &LetterInput) -> Result<()> {
    let text = format!(
        "Reference letter {referee} {}",
        l.purpose.as_deref().unwrap_or_default()
    );
    search::index(conn, "letter", id, text.trim())
}

pub fn remove_letter(conn: &Connection, id: i64) -> Result<()> {
    found(
        conn.execute("DELETE FROM letters WHERE id = ?1", [id])?,
        "That letter",
    )?;
    conn.execute(
        "DELETE FROM search_index WHERE area = 'letter' AND row_id = ?1",
        [id],
    )?;
    Ok(())
}

const LETTER_SELECT: &str = "SELECT l.id, l.referee_id, p.name, l.purpose, l.asked_on, l.received_on, \
     l.notes, l.status FROM letters l JOIN people p ON p.id = l.referee_id";

fn letter_row(r: &Row) -> rusqlite::Result<Letter> {
    Ok(Letter {
        id: r.get(0)?,
        referee_id: r.get(1)?,
        referee: r.get(2)?,
        purpose: r.get(3)?,
        asked_on: r.get(4)?,
        received_on: r.get(5)?,
        notes: r.get(6)?,
        status: r.get(7)?,
    })
}

pub(super) fn load_letters(
    conn: &Connection,
    filter: &str,
    arg: Option<i64>,
) -> Result<Vec<Letter>> {
    let mut st = conn.prepare(&format!(
        "{LETTER_SELECT} {filter} ORDER BY p.name COLLATE NOCASE, l.id"
    ))?;
    let rows = match arg {
        Some(a) => st.query_map([a], letter_row)?,
        None => st.query_map([], letter_row)?,
    };
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

pub fn letter(conn: &Connection, id: i64) -> Result<Letter> {
    load_letters(conn, "WHERE l.id = ?1", Some(id))?
        .pop()
        .ok_or_else(|| Error::Rule("That letter no longer exists.".into()))
}

pub fn letters(conn: &Connection) -> Result<Vec<Letter>> {
    load_letters(conn, "", None)
}
