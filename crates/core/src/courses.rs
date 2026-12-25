//! Terms, courses and assessments: the rules every write goes through.

use chrono::{NaiveDate, NaiveDateTime};
use rusqlite::{Connection, OptionalExtension, Row, params};

use crate::grades::{self, Mark, Standing};
use crate::links::Owner;
use crate::{Error, Result, dates, library, search, settings};

mod projects;
mod terms;
pub use projects::*;
pub use terms::*;

pub const KINDS: [&str; 7] = [
    "assignment",
    "quiz",
    "test",
    "exam",
    "lab",
    "project",
    "presentation",
];

/// What runs across terms without credits or weights: a deadline in one is a weight-0
/// assessment of kind "project".
pub const PROJECT_KINDS: [&str; 3] = ["project", "society", "competition"];

#[derive(Clone, Debug, PartialEq)]
pub struct Course {
    pub id: i64,
    /// None for a project, society or competition.
    pub term_id: Option<i64>,
    /// "course", or one of `PROJECT_KINDS`.
    pub kind: String,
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

pub(crate) fn course_row(r: &Row) -> rusqlite::Result<Course> {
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
        kind: r.get(9)?,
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

pub(crate) const COURSE_COLS: &str =
    "id, term_id, code, name, credits, target, grade, icon, hue, kind";
const ASSESSMENT_COLS: &str = "id, course_id, kind, title, weight, due, score, max_score, status";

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
    let new_id = crate::db::new_id();
    conn.execute(
        "INSERT INTO courses (id, term_id, code, name, credits, target, icon, hue) VALUES (?8, ?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![term_id, code, c.name.trim(), c.credits, c.target, c.icon, c.hue, new_id],
    )
    .map_err(|e| unique(e, &format!("Course '{code}' already exists in this term.")))?;
    let id = new_id;
    search::index(conn, "course", id, &format!("{code} {}", c.name.trim()))?;
    Ok(id)
}

pub fn update_course(conn: &Connection, id: i64, c: &CourseInput) -> Result<()> {
    if course(conn, id)?.is_project() {
        return update_project(conn, id, c);
    }
    let code = check_course(c)?;
    conn.execute(
        "UPDATE courses SET code = ?2, name = ?3, credits = ?4, target = ?5, icon = ?6, hue = ?7 WHERE id = ?1",
        params![id, code, c.name.trim(), c.credits, c.target, c.icon, c.hue],
    )
    .map_err(|e| unique(e, &format!("Course '{code}' already exists in this term.")))?;
    search::index(conn, "course", id, &format!("{code} {}", c.name.trim()))?;
    library::reindex_users(conn, Owner::Course(id))
}

/// The edit form's course and final grade, saved together or not at all.
pub fn save_course(conn: &Connection, id: i64, c: &CourseInput, grade: Option<&str>) -> Result<()> {
    let tx = conn.unchecked_transaction()?;
    update_course(&tx, id, c)?;
    set_final_grade(&tx, id, grade)?;
    Ok(tx.commit()?)
}

/// Notes which assessments the final grade marked submitted ("1"), so that clearing it can put
/// them back. A setting per assessment: it syncs, and an older Bagel keeps it untouched. Set to
/// "0" when it no longer holds, never deleted: a key deleted on one device stays deleted.
fn by_grade(id: i64) -> String {
    format!("final_grade.submitted.{id}")
}

/// The user (or a hand-in or mark) decided this assessment's status since.
fn decided(conn: &Connection, id: i64) -> Result<()> {
    if settings::get(conn, &by_grade(id))?.as_deref() == Some("1") {
        settings::set(conn, &by_grade(id), Some("0"))?;
    }
    Ok(())
}

/// Sets or clears a course's final grade (see `grades::parse_final`): a letter for a points
/// scale, a mark for WAM. Universities often give only this, so once it is set, work still
/// waiting for a mark counts as handed in. Clearing it puts that work back to pending, but not
/// what the user submitted.
pub fn set_final_grade(conn: &Connection, id: i64, grade: Option<&str>) -> Result<()> {
    let old = course(conn, id)?.grade;
    let grade = match grade.map(str::trim).filter(|g| !g.is_empty()) {
        // kept as it was, even when the grading system has changed since
        Some(g) if old.as_deref() == Some(g) => old,
        Some(g) => Some(grades::parse_final(g, &crate::study::bands(conn)?)?),
        None => None,
    };
    conn.execute(
        "UPDATE courses SET grade = ?2 WHERE id = ?1",
        params![id, grade],
    )?;
    for a in assessments(conn, id)? {
        if grade.is_some() && a.status == "pending" {
            conn.execute(
                "UPDATE assessments SET status = 'submitted' WHERE id = ?1",
                [a.id],
            )?;
            settings::set(conn, &by_grade(a.id), Some("1"))?;
        } else if grade.is_none() && settings::get(conn, &by_grade(a.id))?.as_deref() == Some("1") {
            // one handed in since, through the hand-in window, stays submitted
            conn.execute(
                "UPDATE assessments SET status = 'pending' \
                 WHERE id = ?1 AND status = 'submitted' AND handed_at IS NULL",
                [a.id],
            )?;
            decided(conn, a.id)?;
        }
    }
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

impl Course {
    pub fn is_project(&self) -> bool {
        self.term_id.is_none()
    }

    /// The short name the sidebar and lists show: the code, or a project's name.
    pub fn short(&self) -> &str {
        if self.is_project() {
            &self.name
        } else {
            &self.code
        }
    }
}

pub fn courses(conn: &Connection, term_id: i64) -> Result<Vec<Course>> {
    let mut st = conn.prepare(&format!(
        "SELECT {COURSE_COLS} FROM courses WHERE term_id = ?1 ORDER BY code"
    ))?;
    Ok(st
        .query_map([term_id], course_row)?
        .collect::<rusqlite::Result<_>>()?)
}

/// How many assessments (or a project's deadlines) a course has.
pub fn assessment_count(conn: &Connection, id: i64) -> Result<usize> {
    let n: i64 = conn.query_row(
        "SELECT count(*) FROM assessments WHERE course_id = ?1",
        [id],
        |r| r.get(0),
    )?;
    Ok(usize::try_from(n).unwrap_or(0))
}

/// Removes a course. With `with_assessments`, its assessments go too (their links and Library
/// uses with them); without, a course that has any is refused.
pub fn remove_course(conn: &Connection, id: i64, with_assessments: bool) -> Result<()> {
    let c = course(conn, id)?;
    let n = assessment_count(conn, id)?;
    if n > 0 && !with_assessments {
        return Err(Error::Rule(format!(
            "{} still has {n} assessment{}. Remove them first.",
            c.short(),
            if n == 1 { "" } else { "s" }
        )));
    }
    let tx = conn.unchecked_transaction()?;
    for a in assessments(&tx, id)? {
        remove_assessment(&tx, a.id)?;
    }
    tx.execute("DELETE FROM courses WHERE id = ?1", [id])?;
    tx.commit()?;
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
    let project = course(conn, course_id)?.is_project();
    let due = check_assessment(a)?;
    if !project {
        grades::check_weight(&other_weights(conn, course_id, None)?, a.weight)?;
    }
    let new_id = crate::db::new_id();
    conn.execute(
        "INSERT INTO assessments (id, course_id, kind, title, weight, due, max_score, status) \
         VALUES (?7, ?1, ?2, ?3, ?4, ?5, ?6, 'pending')",
        params![
            course_id,
            a.kind,
            a.title.trim(),
            a.weight,
            due,
            a.max_score.unwrap_or(100.0),
            new_id
        ],
    )?;
    let id = new_id;
    search::index(conn, "assessment", id, a.title.trim())?;
    Ok(id)
}

pub fn update_assessment(conn: &Connection, id: i64, a: &AssessmentInput) -> Result<()> {
    let old = assessment(conn, id)?;
    let due = check_assessment(a)?;
    // two devices can add up to more than 100%: a change that doesn't add weight is always fine
    if a.weight > old.weight && !course(conn, old.course_id)?.is_project() {
        grades::check_weight(&other_weights(conn, old.course_id, Some(id))?, a.weight)?;
    }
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
    decided(conn, id)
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
    decided(conn, id)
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

/// The term's assessments and every project's deadlines, which belong to no term.
pub fn term_assessments(conn: &Connection, term_id: i64) -> Result<Vec<Assessment>> {
    let cols = ASSESSMENT_COLS
        .split(", ")
        .map(|c| format!("a.{c}"))
        .collect::<Vec<_>>()
        .join(", ");
    let mut st = conn.prepare(&format!(
        "SELECT {cols} FROM assessments a JOIN courses c ON c.id = a.course_id WHERE c.term_id = ?1 OR c.term_id IS NULL ORDER BY a.due, a.id"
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
