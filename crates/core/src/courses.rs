//! Terms, courses and assessments: the rules every write goes through.

use chrono::{NaiveDate, NaiveDateTime};
use rusqlite::{Connection, OptionalExtension, Row, params};

use crate::grades::{self, Mark, Standing};
use crate::links::Owner;
use crate::{Error, Result, dates, library, search};

pub const KINDS: [&str; 7] = [
    "assignment",
    "quiz",
    "test",
    "exam",
    "lab",
    "project",
    "presentation",
];

#[derive(Clone, Debug, PartialEq)]
pub struct Term {
    pub id: i64,
    pub year: String,
    pub name: String,
    pub starts: Option<NaiveDate>,
    pub ends: Option<NaiveDate>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Course {
    pub id: i64,
    pub term_id: i64,
    pub code: String,
    pub name: String,
    pub credits: u32,
    pub target: Option<u32>,
    pub grade: Option<String>,
    pub icon: Option<String>,
    pub hue: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Assessment {
    pub id: i64,
    pub course_id: i64,
    pub kind: String,
    pub title: String,
    pub weight: u32,
    /// `YYYY-MM-DDTHH:MM`
    pub due: String,
    pub score: Option<f64>,
    pub max_score: f64,
    pub status: String,
}

impl Assessment {
    pub fn due_at(&self) -> Option<NaiveDateTime> {
        NaiveDateTime::parse_from_str(&self.due, "%Y-%m-%dT%H:%M").ok()
    }

    pub fn mark(&self) -> Mark {
        Mark {
            weight: self.weight,
            score: self.score,
            max_score: self.max_score,
        }
    }
}

/// What a user typed for a course; `code` is normalised on the way in.
#[derive(Clone, Debug, Default)]
pub struct CourseInput {
    pub code: String,
    pub name: String,
    pub credits: u32,
    pub target: Option<u32>,
    pub icon: Option<String>,
    pub hue: Option<String>,
}

#[derive(Clone, Debug, Default)]
pub struct AssessmentInput {
    pub kind: String,
    pub title: String,
    pub weight: u32,
    /// As typed: `YYYY-MM-DD` or `YYYY-MM-DD HH:MM`.
    pub due: String,
    pub max_score: Option<f64>,
}

fn date(s: Option<String>) -> Option<NaiveDate> {
    s.and_then(|s| NaiveDate::parse_from_str(&s, "%Y-%m-%d").ok())
}

fn term_row(r: &Row) -> rusqlite::Result<Term> {
    Ok(Term {
        id: r.get(0)?,
        year: r.get(1)?,
        name: r.get(2)?,
        starts: date(r.get(3)?),
        ends: date(r.get(4)?),
    })
}

fn course_row(r: &Row) -> rusqlite::Result<Course> {
    Ok(Course {
        id: r.get(0)?,
        term_id: r.get(1)?,
        code: r.get(2)?,
        name: r.get(3)?,
        credits: r.get(4)?,
        target: r.get(5)?,
        grade: r.get(6)?,
        icon: r.get(7)?,
        hue: r.get(8)?,
    })
}

fn assessment_row(r: &Row) -> rusqlite::Result<Assessment> {
    Ok(Assessment {
        id: r.get(0)?,
        course_id: r.get(1)?,
        kind: r.get(2)?,
        title: r.get(3)?,
        weight: r.get(4)?,
        due: r.get(5)?,
        score: r.get(6)?,
        max_score: r.get(7)?,
        status: r.get(8)?,
    })
}

const COURSE_COLS: &str = "id, term_id, code, name, credits, target, grade, icon, hue";
const ASSESSMENT_COLS: &str = "id, course_id, kind, title, weight, due, score, max_score, status";

// ---- terms

pub fn add_term(
    conn: &Connection,
    year: &str,
    name: &str,
    starts: Option<NaiveDate>,
    ends: Option<NaiveDate>,
) -> Result<i64> {
    let (year, name) = (year.trim(), name.trim());
    if year.is_empty() || name.is_empty() {
        return Err(Error::Rule(
            "A term needs a year and a name, for example Year 2 and Semester 1.".into(),
        ));
    }
    if let (Some(s), Some(e)) = (starts, ends)
        && e < s
    {
        return Err(Error::Rule(
            "The term ends before it starts. Check the two dates.".into(),
        ));
    }
    let fmt = |d: Option<NaiveDate>| d.map(|d| d.format("%Y-%m-%d").to_string());
    conn.execute(
        "INSERT INTO terms (year, name, starts, ends) VALUES (?1, ?2, ?3, ?4)",
        params![year, name, fmt(starts), fmt(ends)],
    )
    .map_err(|e| unique(e, &format!("{year} already has a term called {name}.")))?;
    Ok(conn.last_insert_rowid())
}

pub fn terms(conn: &Connection) -> Result<Vec<Term>> {
    let mut st = conn.prepare(
        "SELECT id, year, name, starts, ends FROM terms ORDER BY starts IS NULL, starts, id",
    )?;
    Ok(st
        .query_map([], term_row)?
        .collect::<rusqlite::Result<_>>()?)
}

pub fn remove_term(conn: &Connection, id: i64) -> Result<()> {
    let n: i64 = conn.query_row(
        "SELECT count(*) FROM courses WHERE term_id = ?1",
        [id],
        |r| r.get(0),
    )?;
    if n > 0 {
        return Err(Error::Rule(format!(
            "This term still has {n} course(s). Move or remove them first."
        )));
    }
    conn.execute("DELETE FROM terms WHERE id = ?1", [id])?;
    Ok(())
}

/// Maps a UNIQUE failure to the plain message; other errors pass through.
pub(crate) fn unique(e: rusqlite::Error, message: &str) -> Error {
    if let rusqlite::Error::SqliteFailure(f, _) = &e
        && f.extended_code == rusqlite::ffi::SQLITE_CONSTRAINT_UNIQUE
    {
        return Error::Rule(message.into());
    }
    Error::Sql(e)
}

// ---- courses

/// `" comp 1080abc "` → `"COMP1080ABC"`.
pub fn normalise_code(code: &str) -> String {
    code.chars()
        .filter(|c| !c.is_whitespace())
        .collect::<String>()
        .to_uppercase()
}

fn check_course(c: &CourseInput) -> Result<String> {
    let code = normalise_code(&c.code);
    if code.is_empty() {
        return Err(Error::Rule(
            "Enter a course code, for example CIVL2101.".into(),
        ));
    }
    if c.name.trim().is_empty() {
        return Err(Error::Rule("Enter the course name.".into()));
    }
    if c.credits == 0 {
        return Err(Error::Rule("Credits must be more than 0.".into()));
    }
    if c.target.is_some_and(|t| t > 100) {
        return Err(Error::Rule("The target must be between 0 and 100.".into()));
    }
    Ok(code)
}

pub fn add_course(conn: &Connection, term_id: i64, c: &CourseInput) -> Result<i64> {
    let code = check_course(c)?;
    conn.execute(
        "INSERT INTO courses (term_id, code, name, credits, target, icon, hue) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![term_id, code, c.name.trim(), c.credits, c.target, c.icon, c.hue],
    )
    .map_err(|e| unique(e, &format!("Course '{code}' already exists in this term.")))?;
    let id = conn.last_insert_rowid();
    search::index(conn, "course", id, &format!("{code} {}", c.name.trim()))?;
    Ok(id)
}

pub fn update_course(conn: &Connection, id: i64, c: &CourseInput) -> Result<()> {
    let code = check_course(c)?;
    conn.execute(
        "UPDATE courses SET code = ?2, name = ?3, credits = ?4, target = ?5, icon = ?6, hue = ?7 WHERE id = ?1",
        params![id, code, c.name.trim(), c.credits, c.target, c.icon, c.hue],
    )
    .map_err(|e| unique(e, &format!("Course '{code}' already exists in this term.")))?;
    search::index(conn, "course", id, &format!("{code} {}", c.name.trim()))?;
    library::reindex_users(conn, Owner::Course(id))
}

/// The final grade, entered when the term is over: a letter for a points scale, a mark for WAM.
pub fn set_final_grade(conn: &Connection, id: i64, grade: Option<&str>) -> Result<()> {
    let grade = grade.map(str::trim).filter(|g| !g.is_empty());
    conn.execute(
        "UPDATE courses SET grade = ?2 WHERE id = ?1",
        params![id, grade],
    )?;
    Ok(())
}

pub fn course(conn: &Connection, id: i64) -> Result<Course> {
    conn.query_row(
        &format!("SELECT {COURSE_COLS} FROM courses WHERE id = ?1"),
        [id],
        course_row,
    )
    .optional()?
    .ok_or_else(|| Error::Rule("That course no longer exists.".into()))
}

pub fn courses(conn: &Connection, term_id: i64) -> Result<Vec<Course>> {
    let mut st = conn.prepare(&format!(
        "SELECT {COURSE_COLS} FROM courses WHERE term_id = ?1 ORDER BY code"
    ))?;
    Ok(st
        .query_map([term_id], course_row)?
        .collect::<rusqlite::Result<_>>()?)
}

pub fn remove_course(conn: &Connection, id: i64) -> Result<()> {
    let c = course(conn, id)?;
    let n: i64 = conn.query_row(
        "SELECT count(*) FROM assessments WHERE course_id = ?1",
        [id],
        |r| r.get(0),
    )?;
    if n > 0 {
        return Err(Error::Rule(format!(
            "Course '{}' still has assessments. Remove them first.",
            c.code
        )));
    }
    conn.execute("DELETE FROM courses WHERE id = ?1", [id])?;
    conn.execute(
        "DELETE FROM search_index WHERE area = 'course' AND row_id = ?1",
        [id],
    )?;
    Ok(())
}

// ---- assessments

fn check_assessment(a: &AssessmentInput) -> Result<String> {
    if !KINDS.contains(&a.kind.as_str()) {
        return Err(Error::Rule(format!(
            "'{}' is not a kind of assessment Bagel knows.",
            a.kind
        )));
    }
    if a.title.trim().is_empty() {
        return Err(Error::Rule("Enter a title for the assessment.".into()));
    }
    if a.max_score.is_some_and(|m| m <= 0.0 || !m.is_finite()) {
        return Err(Error::Rule("The maximum score must be more than 0.".into()));
    }
    dates::parse_due(&a.due)
}

fn other_weights(conn: &Connection, course_id: i64, except: Option<i64>) -> Result<Vec<u32>> {
    let mut st =
        conn.prepare("SELECT weight FROM assessments WHERE course_id = ?1 AND id IS NOT ?2")?;
    Ok(st
        .query_map(params![course_id, except], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?)
}

pub fn add_assessment(conn: &Connection, course_id: i64, a: &AssessmentInput) -> Result<i64> {
    course(conn, course_id)?;
    let due = check_assessment(a)?;
    grades::check_weight(&other_weights(conn, course_id, None)?, a.weight)?;
    conn.execute(
        "INSERT INTO assessments (course_id, kind, title, weight, due, max_score, status) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, 'pending')",
        params![
            course_id,
            a.kind,
            a.title.trim(),
            a.weight,
            due,
            a.max_score.unwrap_or(100.0)
        ],
    )?;
    let id = conn.last_insert_rowid();
    search::index(conn, "assessment", id, a.title.trim())?;
    Ok(id)
}

pub fn update_assessment(conn: &Connection, id: i64, a: &AssessmentInput) -> Result<()> {
    let old = assessment(conn, id)?;
    let due = check_assessment(a)?;
    grades::check_weight(&other_weights(conn, old.course_id, Some(id))?, a.weight)?;
    let max = a.max_score.unwrap_or(old.max_score);
    if old.score.is_some_and(|s| s > max) {
        return Err(Error::Rule(
            "The score already entered is higher than this maximum.".into(),
        ));
    }
    conn.execute(
        "UPDATE assessments SET kind = ?2, title = ?3, weight = ?4, due = ?5, max_score = ?6 WHERE id = ?1",
        params![id, a.kind, a.title.trim(), a.weight, due, max],
    )?;
    search::index(conn, "assessment", id, a.title.trim())?;
    library::reindex_users(conn, Owner::Assessment(id))
}

/// Enters or clears a mark. A mark makes the assessment graded; clearing it makes it submitted.
pub fn set_score(conn: &Connection, id: i64, score: Option<f64>) -> Result<()> {
    let a = assessment(conn, id)?;
    if let Some(s) = score
        && (!s.is_finite() || s < 0.0 || s > a.max_score)
    {
        return Err(Error::Rule(format!(
            "Enter a score from 0 to {}.",
            a.max_score
        )));
    }
    let status = if score.is_some() {
        "graded"
    } else if a.status == "graded" {
        "submitted"
    } else {
        &a.status
    };
    conn.execute(
        "UPDATE assessments SET score = ?2, status = ?3 WHERE id = ?1",
        params![id, score, status],
    )?;
    Ok(())
}

pub fn set_status(conn: &Connection, id: i64, status: &str) -> Result<()> {
    if !["pending", "submitted", "graded"].contains(&status) {
        return Err(Error::Rule(format!("'{status}' is not a status.")));
    }
    let a = assessment(conn, id)?;
    if status == "graded" && a.score.is_none() {
        return Err(Error::Rule("Enter the mark to make this graded.".into()));
    }
    let score = if status == "graded" { a.score } else { None };
    conn.execute(
        "UPDATE assessments SET status = ?2, score = ?3 WHERE id = ?1",
        params![id, status, score],
    )?;
    Ok(())
}

pub fn assessment(conn: &Connection, id: i64) -> Result<Assessment> {
    conn.query_row(
        &format!("SELECT {ASSESSMENT_COLS} FROM assessments WHERE id = ?1"),
        [id],
        assessment_row,
    )
    .optional()?
    .ok_or_else(|| Error::Rule(format!("Assessment {id} not found.")))
}

pub fn assessments(conn: &Connection, course_id: i64) -> Result<Vec<Assessment>> {
    let mut st = conn.prepare(&format!(
        "SELECT {ASSESSMENT_COLS} FROM assessments WHERE course_id = ?1 ORDER BY due, id"
    ))?;
    Ok(st
        .query_map([course_id], assessment_row)?
        .collect::<rusqlite::Result<_>>()?)
}

pub fn term_assessments(conn: &Connection, term_id: i64) -> Result<Vec<Assessment>> {
    let cols = ASSESSMENT_COLS
        .split(", ")
        .map(|c| format!("a.{c}"))
        .collect::<Vec<_>>()
        .join(", ");
    let mut st = conn.prepare(&format!(
        "SELECT {cols} FROM assessments a JOIN courses c ON c.id = a.course_id WHERE c.term_id = ?1 ORDER BY a.due, a.id"
    ))?;
    Ok(st
        .query_map([term_id], assessment_row)?
        .collect::<rusqlite::Result<_>>()?)
}

pub fn remove_assessment(conn: &Connection, id: i64) -> Result<()> {
    if conn.execute("DELETE FROM assessments WHERE id = ?1", [id])? == 0 {
        return Err(Error::Rule(format!("Assessment {id} not found.")));
    }
    conn.execute(
        "DELETE FROM search_index WHERE area = 'assessment' AND row_id = ?1",
        [id],
    )?;
    Ok(())
}

/// Where a course stands against its target.
pub fn standing(conn: &Connection, course_id: i64) -> Result<Standing> {
    let c = course(conn, course_id)?;
    let marks: Vec<Mark> = assessments(conn, course_id)?
        .iter()
        .map(Assessment::mark)
        .collect();
    Ok(grades::standing(&marks, c.target))
}

#[cfg(test)]
mod tests;
