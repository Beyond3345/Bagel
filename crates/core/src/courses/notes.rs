//! Notes on an assessment: the word limit, the format, who is in the group, the marker's feedback.

use rusqlite::{Connection, params};

use super::assessment;
use crate::sync::rows::reindex;
use crate::{Result, library};

pub fn notes(conn: &Connection, id: i64) -> Result<String> {
    let sql = "SELECT coalesce(max(notes), '') FROM assessments WHERE id = ?1";
    Ok(conn.query_row(sql, [id], |r| r.get(0))?)
}

/// Saves the notes. `was` is what the page showed before the typing. Returns them as saved: with
/// those from another computer, if it wrote some meanwhile (`library::merge_notes`).
pub fn set_notes(conn: &Connection, id: i64, was: &str, now: &str) -> Result<String> {
    assessment(conn, id)?; // removed meanwhile: says so
    let saved = library::merge_notes(&notes(conn, id)?, was, now);
    conn.execute(
        "UPDATE assessments SET notes = nullif(?2, '') WHERE id = ?1",
        params![id, saved],
    )?;
    reindex(conn, "assessments", &id.into())?;
    Ok(saved)
}

/// The first `n` lines with something in them.
pub fn first_lines(notes: &str, n: usize) -> Vec<&str> {
    let lines = notes.lines().map(str::trim);
    lines.filter(|l| !l.is_empty()).take(n).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::courses::{self, AssessmentInput, CourseInput};
    use crate::{db, search, undo};

    #[test]
    fn notes_are_found_merged_and_brought_back() {
        let c = db::open_in_memory().unwrap();
        let term = courses::add_term(&c, "Year 1", "Term 1", None, None).unwrap();
        let input = CourseInput {
            code: "SOIL1001".into(),
            name: "Soil".into(),
            credits: 3.0,
            ..Default::default()
        };
        let course = courses::add_course(&c, term, &input).unwrap();
        let mut input = AssessmentInput {
            kind: "assignment".into(),
            title: "Site report".into(),
            weight: 10.0,
            due: "2027-03-01".into(),
            ..Default::default()
        };
        let id = courses::add_assessment(&c, course, &input).unwrap();
        assert_eq!(notes(&c, id).unwrap(), "");
        let text = "\n 2000 words, APA \n\nWith Sample Student\nroom 3";
        assert_eq!(set_notes(&c, id, "", text).unwrap(), text.trim());
        assert_eq!(
            first_lines(text, 2),
            ["2000 words, APA", "With Sample Student"]
        );

        let found = |q: &str| {
            search::search(&c, q)
                .unwrap()
                .iter()
                .any(|h| h.row_id == id)
        };
        assert!(found("sample APA") && found("site report"));
        // a new title keeps the notes in the index
        input.title = "Field report".into();
        courses::update_assessment(&c, id, &input).unwrap();
        assert!(found("field sample") && !found("site"));

        // another computer wrote notes since the page was opened: both stay
        let both = set_notes(&c, id, "", "Mine").unwrap();
        assert!(
            both.starts_with("Mine") && both.contains("2000 words"),
            "{both}"
        );

        let ((), back) = undo::record(&c, || courses::remove_assessment(&c, id)).unwrap();
        assert!(!found("sample") && set_notes(&c, id, "", "x").is_err());
        back.run(&c).unwrap();
        assert_eq!(notes(&c, id).unwrap(), both);
        assert!(found("sample"));
        assert_eq!(set_notes(&c, id, &both, " ").unwrap(), "");
    }
}
