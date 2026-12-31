//! Terms, courses and assessments: the rules every write goes through.

use chrono::{NaiveDate, NaiveDateTime};
use rusqlite::{Connection, OptionalExtension, Row, params};

use crate::grades::{self, Mark, Standing};
use crate::links::Owner;
use crate::{Error, Result, dates, library, search, timetable};

mod final_grade;
mod names;
mod projects;
mod terms;
pub(crate) use final_grade::is_note;
use final_grade::{decided, submitted_by_grade};
pub use final_grade::{save_course, set_final_grade};
pub use names::names;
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
    /// Whole, or with decimals (7.5). See `Assessment::weight` for how it is stored.
    pub credits: f64,
    pub target: Option<u32>,
    pub grade: Option<String>,
    pub icon: Option<String>,
    pub hue: Option<String>,
    /// A project put away; see `set_archived`.
    pub archived: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Assessment {
    pub id: i64,
    pub course_id: i64,
    pub kind: String,
    pub title: String,
    /// Percent, with up to two decimals. The column is an INTEGER one, which in `SQLite` keeps
    /// 12.5 as it is and 12.0 as 12, so whole weights stay as 1.0.0-beta.3 wrote and compares
    /// them. That version can't read a decimal; sync's schema check keeps it from getting one.
    pub weight: f64,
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
    pub credits: f64,
    pub target: Option<u32>,
    pub icon: Option<String>,
    pub hue: Option<String>,
}

#[derive(Clone, Debug, Default)]
pub struct AssessmentInput {
    pub kind: String,
    pub title: String,
    pub weight: f64,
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
        archived: r.get(10)?,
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
    "id, term_id, code, name, credits, target, grade, icon, hue, kind, archived";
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

/// Adding to something another computer removed meanwhile: says so; other errors pass through.
pub(crate) fn missing(e: rusqlite::Error, what: &str) -> Error {
    if let rusqlite::Error::SqliteFailure(f, _) = &e
        && f.extended_code == rusqlite::ffi::SQLITE_CONSTRAINT_FOREIGNKEY
    {
        return Error::Rule(format!("That {what} no longer exists."));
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
    if !c.credits.is_finite() || c.credits <= 0.0 {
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
    .map_err(|e| {
        match unique(e, &format!("Course '{code}' already exists in this term.")) {
            Error::Sql(e) => missing(e, "term"),
            e => e,
        }
    })?;
    let id = new_id;
    search::index(conn, "course", id, &format!("{code} {}", c.name.trim()))?;
    // its classes may have been imported before it
    timetable::relink(conn)?;
    Ok(id)
}

/// Gives a new course or project with no colour the first one its neighbours don't have, so that
/// two beside each other in the sidebar differ.
pub fn colour_new(conn: &Connection, id: i64) -> Result<()> {
    const ORDER: [&str; 11] = [
        "blue", "teal", "orange", "purple", "green", "magenta", "amber", "cyan", "olive", "red",
        "emerald",
    ];
    let mut st = conn.prepare(
        "SELECT o.hue FROM courses c JOIN courses o ON o.term_id IS c.term_id AND o.id <> c.id
         WHERE c.id = ?1 AND o.hue IS NOT NULL",
    )?;
    let taken: Vec<String> = st
        .query_map([id], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    let used = |h: &str| taken.iter().filter(|t| *t == h).count();
    let hue = ORDER.into_iter().min_by_key(|h| used(h));
    conn.execute(
        "UPDATE courses SET hue = ?2 WHERE id = ?1 AND hue IS NULL",
        params![id, hue],
    )?;
    Ok(())
}

pub fn update_course(conn: &Connection, id: i64, c: &CourseInput) -> Result<()> {
    let old = course(conn, id)?;
    if old.is_project() {
        return update_project(conn, id, c);
    }
    let code = check_course(c)?;
    conn.execute(
        "UPDATE courses SET code = ?2, name = ?3, credits = ?4, target = ?5, icon = ?6, hue = ?7 WHERE id = ?1",
        params![id, code, c.name.trim(), c.credits, c.target, c.icon, c.hue],
    )
    .map_err(|e| unique(e, &format!("Course '{code}' already exists in this term.")))?;
    search::index(conn, "course", id, &format!("{code} {}", c.name.trim()))?;
    if code != old.code {
        timetable::relink(conn)?;
    }
    library::reindex_users(conn, Owner::Course(id))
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

    /// The icon chosen, else a book, or a flag for a project.
    pub fn icon_or_default(&self) -> &str {
        let usual = if self.is_project() { "flag" } else { "book" };
        self.icon.as_deref().unwrap_or(usual)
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
    let items = library::users(&tx, Owner::Course(id))?;
    tx.execute("DELETE FROM courses WHERE id = ?1", [id])?;
    for i in items {
        library::reindex(&tx, i)?;
    }
    tx.commit()?;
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
    if !(0.0..=100.0).contains(&a.weight) {
        return Err(Error::Rule("The weight must be from 0% to 100%.".into()));
    }
    if a.max_score.is_some_and(|m| m <= 0.0 || !m.is_finite()) {
        return Err(Error::Rule("The maximum score must be more than 0.".into()));
    }
    dates::parse_due(&a.due)
}

fn other_weights(conn: &Connection, course_id: i64, except: Option<i64>) -> Result<Vec<f64>> {
    let mut st =
        conn.prepare("SELECT weight FROM assessments WHERE course_id = ?1 AND id IS NOT ?2")?;
    Ok(st
        .query_map(params![course_id, except], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?)
}

pub fn add_assessment(conn: &Connection, course_id: i64, a: &AssessmentInput) -> Result<i64> {
    let course = course(conn, course_id)?;
    let due = check_assessment(a)?;
    if !course.is_project() {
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
    if course.grade.is_some() {
        submitted_by_grade(conn, id, None)?;
    }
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
        &format!("UPDATE assessments SET score = ?2, status = ?3, {HANDED_BEFORE} WHERE id = ?1"),
        params![id, score, status],
    )?;
    decided(conn, id, status)
}

/// Work that goes from pending to `?3` here went in without Bagel, so what `handin::record` kept is
/// of an earlier time.
const HANDED_BEFORE: &str = "handed_before = CASE WHEN status = 'pending' AND ?3 <> 'pending'
    THEN handed_file IS NOT NULL ELSE handed_before END";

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
        &format!("UPDATE assessments SET score = ?2, status = ?3, {HANDED_BEFORE} WHERE id = ?1"),
        params![id, score, status],
    )?;
    decided(conn, id, status)
}

pub fn assessment(conn: &Connection, id: i64) -> Result<Assessment> {
    conn.query_row(
        &format!("SELECT {ASSESSMENT_COLS} FROM assessments WHERE id = ?1"),
        [id],
        assessment_row,
    )
    .optional()?
    .ok_or_else(|| Error::Rule("That assessment no longer exists.".into()))
}

pub fn assessments(conn: &Connection, course_id: i64) -> Result<Vec<Assessment>> {
    let mut st = conn.prepare(&format!(
        "SELECT {ASSESSMENT_COLS} FROM assessments WHERE course_id = ?1 ORDER BY due, id"
    ))?;
    Ok(st
        .query_map([course_id], assessment_row)?
        .collect::<rusqlite::Result<_>>()?)
}

/// The term's assessments and the deadlines of every project not archived, which belong to no term.
pub fn term_assessments(conn: &Connection, term_id: i64) -> Result<Vec<Assessment>> {
    let cols = ASSESSMENT_COLS
        .split(", ")
        .map(|c| format!("a.{c}"))
        .collect::<Vec<_>>()
        .join(", ");
    let mut st = conn.prepare(&format!(
        "SELECT {cols} FROM assessments a JOIN courses c ON c.id = a.course_id WHERE c.term_id = ?1 OR (c.term_id IS NULL AND c.archived = 0) ORDER BY a.due, a.id"
    ))?;
    Ok(st
        .query_map([term_id], assessment_row)?
        .collect::<rusqlite::Result<_>>()?)
}

pub fn remove_assessment(conn: &Connection, id: i64) -> Result<()> {
    let items = library::users(conn, Owner::Assessment(id))?;
    if conn.execute("DELETE FROM assessments WHERE id = ?1", [id])? == 0 {
        return Err(Error::Rule("That assessment no longer exists.".into()));
    }
    // they were found by its name too
    for i in items {
        library::reindex(conn, i)?;
    }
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
