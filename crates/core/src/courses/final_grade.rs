//! A course's final grade, and the assessments it marks submitted.

use rusqlite::{Connection, params};

use super::{CourseInput, assessments, course, update_course};
use crate::{Error, Result, grades, settings};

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

/// Notes that the user submitted ("1") or un-submitted ("0") this themselves. Its own key, so it
/// holds even when another device sets the final grade at the same time. An older Bagel doesn't
/// write it: work submitted there at that moment can still go back to pending.
fn by_user(id: i64) -> String {
    format!("status.by_user.{id}")
}

pub(super) fn decided(conn: &Connection, id: i64, status: &str) -> Result<()> {
    let submitted = if status == "pending" { "0" } else { "1" };
    settings::set(conn, &by_user(id), Some(submitted))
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
    let noted = |key: String| Ok::<_, Error>(settings::get(conn, &key)?.as_deref() == Some("1"));
    for a in assessments(conn, id)? {
        if grade.is_some() && a.status == "pending" {
            conn.execute(
                "UPDATE assessments SET status = 'submitted' WHERE id = ?1",
                [a.id],
            )?;
            settings::set(conn, &by_grade(a.id), Some("1"))?;
        } else if grade.is_none() && noted(by_grade(a.id))? {
            // one handed in since, through the hand-in window, stays submitted
            if !noted(by_user(a.id))? {
                conn.execute(
                    "UPDATE assessments SET status = 'pending' \
                     WHERE id = ?1 AND status = 'submitted' AND handed_at IS NULL",
                    [a.id],
                )?;
            }
            settings::set(conn, &by_grade(a.id), Some("0"))?;
        }
    }
    Ok(())
}
