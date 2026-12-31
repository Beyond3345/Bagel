//! The exams ahead, for one list with what to know about each.

use chrono::{Duration, NaiveDateTime};
use rusqlite::Connection;

use super::{Assessment, Term, first_lines, notes, term_assessments};
use crate::Result;

/// Two weeks: how early an exam, or the whole exam period, is listed.
const AHEAD: Duration = Duration::days(14);

/// The term's exams and tests still to come, soonest first, each with the first line of its notes:
/// those of the next two weeks, and all of them from two weeks before the exam period.
pub fn exams_ahead(
    conn: &Connection,
    term: &Term,
    now: NaiveDateTime,
) -> Result<Vec<(Assessment, String)>> {
    let soon = now.date() + AHEAD;
    let all = (term.exams).is_some_and(|(from, to)| from <= soon && now.date() <= to);
    let mut out = Vec::new();
    // by date already
    for a in term_assessments(conn, term.id)? {
        let ahead = (a.due_at()).is_some_and(|d| d >= now && (all || d.date() <= soon));
        if ahead && a.status == "pending" && matches!(a.kind.as_str(), "exam" | "test") {
            let notes = notes(conn, a.id)?;
            let line = first_lines(&notes, 1).join("");
            out.push((a, line));
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use chrono::NaiveDate;

    use super::*;
    use crate::courses::{self, AssessmentInput, CourseInput};
    use crate::db;

    #[test]
    fn exams_show_when_they_are_near() {
        let c = db::open_in_memory().unwrap();
        let term = courses::add_term(&c, "Year 1", "Term 1", None, None).unwrap();
        let input = CourseInput {
            code: "SOIL1001".into(),
            name: "Soil".into(),
            credits: 3.0,
            ..Default::default()
        };
        let course = courses::add_course(&c, term, &input).unwrap();
        let add = |kind: &str, title: &str, due: &str| {
            let input = AssessmentInput {
                kind: kind.into(),
                title: title.into(),
                weight: 10.0,
                due: due.into(),
                ..Default::default()
            };
            courses::add_assessment(&c, course, &input).unwrap()
        };
        let last = add("exam", "Final", "2026-12-18T14:00");
        add("exam", "Lab exam", "2026-12-09T09:30");
        add("test", "Midterm", "2026-10-20T10:00");
        add("quiz", "Quiz", "2026-10-20T10:00");
        courses::set_notes(&c, last, "", "\nHall A, seat 12\nCalculator allowed").unwrap();
        let day = |m, d| NaiveDate::from_ymd_opt(2026, m, d).unwrap();
        let mut term = courses::terms(&c).unwrap().remove(0);
        term.exams = Some((day(12, 8), day(12, 22)));
        let at = |term: &Term, m, d, h| {
            let now = day(m, d).and_hms_opt(h, 0, 0).unwrap();
            let found = exams_ahead(&c, term, now).unwrap();
            found
                .iter()
                .map(|(a, _)| a.title.clone())
                .collect::<Vec<_>>()
        };
        assert_eq!(at(&term, 10, 1, 9), [""; 0]);
        assert_eq!(at(&term, 10, 6, 9), ["Midterm"], "before the exam period");
        assert_eq!(at(&term, 10, 20, 11), [""; 0], "over");
        assert_eq!(at(&term, 11, 24, 9), ["Lab exam", "Final"]);
        // without an exam period, only what is near
        let plain = Term {
            exams: None,
            ..term.clone()
        };
        assert_eq!(at(&plain, 11, 28, 9), ["Lab exam"]);
        let now = day(12, 10).and_hms_opt(9, 0, 0).unwrap();
        let found = exams_ahead(&c, &term, now).unwrap();
        assert_eq!(found[0].1, "Hall A, seat 12");
        courses::set_status(&c, last, "submitted").unwrap();
        assert_eq!(exams_ahead(&c, &term, now).unwrap().len(), 0);
    }
}
