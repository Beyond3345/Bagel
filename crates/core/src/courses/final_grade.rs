//! A course's final grade, and the assessments it marks submitted.

use rusqlite::{Connection, params};

use super::{Course, CourseInput, Term, assessments, course, update_course};
use crate::{Error, Result, grades, handin, settings};

/// The edit form's course and final grade, saved together or not at all.
pub fn save_course(conn: &Connection, id: i64, c: &CourseInput, grade: Option<&str>) -> Result<()> {
    let tx = conn.unchecked_transaction()?;
    update_course(&tx, id, c)?;
    set_final_grade(&tx, id, grade)?;
    Ok(tx.commit()?)
}

/// The courses of an ended term that have no final grade yet.
pub fn without_grade<'a>(
    term: &Term,
    courses: &'a [Course],
    today: chrono::NaiveDate,
) -> Vec<&'a Course> {
    let ended = term.ends.is_some_and(|e| e < today);
    let open = courses.iter().filter(|c| ended && c.grade.is_none());
    open.collect()
}

/// Final grades of several courses, saved together or not at all.
pub fn set_final_grades(conn: &Connection, grades: &[(&Course, String)]) -> Result<()> {
    let tx = conn.unchecked_transaction()?;
    for (c, grade) in grades {
        set_final_grade(&tx, c.id, Some(grade)).map_err(|e| match e {
            Error::Rule(why) => Error::Rule(format!("{}: {why}", c.code)),
            e => e,
        })?;
    }
    Ok(tx.commit()?)
}

const BY_GRADE: &str = "final_grade.submitted.";
const BY_USER: &str = "status.by_user.";

/// Whether a setting is one of the notes below. Two devices noting different things is no
/// conflict to show: the assessment's own status already says it.
pub(crate) fn is_note(key: &str) -> bool {
    key.starts_with(BY_GRADE) || key.starts_with(BY_USER)
}

/// Notes which assessments the final grade marked submitted, so that clearing it can put them
/// back: the time of the hand-in there was by then, or "1" without one, so a later hand-in shows.
/// A setting per assessment: it syncs, and an older Bagel keeps it untouched. Set to "0" when it
/// no longer holds, never deleted: a key deleted on one device stays deleted.
fn by_grade(id: i64) -> String {
    format!("{BY_GRADE}{id}")
}

/// Notes that the user submitted ("1") or un-submitted ("0") this themselves. Its own key, so it
/// holds even when another device sets the final grade at the same time. An older Bagel doesn't
/// write it: work submitted there at that moment can still go back to pending.
fn by_user(id: i64) -> String {
    format!("{BY_USER}{id}")
}

pub(super) fn decided(conn: &Connection, id: i64, status: &str) -> Result<()> {
    let submitted = if status == "pending" { "0" } else { "1" };
    settings::set(conn, &by_user(id), Some(submitted))
}

/// Work in a course that has its final grade counts as handed in. `handed` is the time of its
/// hand-in by then.
pub(super) fn submitted_by_grade(conn: &Connection, id: i64, handed: Option<&str>) -> Result<()> {
    conn.execute(
        "UPDATE assessments SET status = 'submitted' WHERE id = ?1",
        [id],
    )?;
    settings::set(conn, &by_grade(id), Some(handed.unwrap_or("1")))
}

/// Sets or clears a course's final grade (see `grades::parse_final`): a letter for a points
/// scale, a mark for WAM. Universities often give only this, so once it is set, work still
/// waiting for a mark counts as handed in. Clearing it puts that work back to pending, but not
/// what the user submitted.
pub fn set_final_grade(conn: &Connection, id: i64, grade: Option<&str>) -> Result<()> {
    let old = course(conn, id)?.grade;
    let grade = match grade.map(str::trim).filter(|g| !g.is_empty()) {
        // kept as it was, even when the grading system has changed since
        Some(g) if old.as_deref() == Some(g) => return Ok(()),
        Some(g) => Some(grades::parse_final(g, &crate::study::bands(conn)?)?),
        None => None,
    };
    // saving the form for something else leaves the statuses as the user set them
    if grade == old {
        return Ok(());
    }
    conn.execute(
        "UPDATE courses SET grade = ?2 WHERE id = ?1",
        params![id, grade],
    )?;
    for a in assessments(conn, id)? {
        let handed = handin::get(conn, a.id)?.handed.map(|(_, at)| at);
        if grade.is_some() && a.status == "pending" {
            submitted_by_grade(conn, a.id, handed.as_deref())?;
        } else if grade.is_none()
            && let Some(before) = settings::get(conn, &by_grade(a.id))?.filter(|v| v != "0")
        {
            // one handed in since, through the hand-in window, stays submitted
            let since = handed.is_some_and(|at| at != before);
            let by_user = settings::get(conn, &by_user(a.id))?;
            if !since && by_user.as_deref() != Some("1") {
                conn.execute(
                    "UPDATE assessments SET status = 'pending' \
                     WHERE id = ?1 AND status = 'submitted'",
                    [a.id],
                )?;
            }
            settings::set(conn, &by_grade(a.id), Some("0"))?;
        }
    }
    Ok(())
}
