//! A course taken again: another course with the same code, in another term.

use rusqlite::Connection;

use super::{Course, Term, add_course, course, courses, input_of, terms};
use crate::library;
use crate::links::Owner;
use crate::{Error, Result};

/// The other attempts at a course, earliest term first.
pub fn attempts(conn: &Connection, c: &Course) -> Result<Vec<(Course, Term)>> {
    let mut out = Vec::new();
    if c.is_project() {
        return Ok(out);
    }
    for t in terms(conn)? {
        let same = |o: &Course| o.code == c.code && o.id != c.id;
        let found = courses(conn, t.id)?.into_iter().find(same);
        out.extend(found.map(|o| (o, t)));
    }
    Ok(out)
}

/// The course once more in another term, with its sources from the Library. Its assessments and
/// links belong to the first attempt and stay there.
pub fn take_again(conn: &Connection, id: i64, term: i64) -> Result<i64> {
    let c = course(conn, id)?;
    if c.is_project() {
        return Err(Error::Rule("A project belongs to no term.".into()));
    }
    let tx = conn.unchecked_transaction()?;
    let new = add_course(&tx, term, &input_of(&c))?;
    for item in library::users(&tx, Owner::Course(id))? {
        library::add_use(&tx, item, Owner::Course(new), None)?;
    }
    tx.commit()?;
    Ok(new)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::courses::{self, AssessmentInput, CourseInput};

    #[test]
    fn a_course_is_taken_again_with_its_sources() {
        let c = crate::db::open_in_memory().unwrap();
        let first = courses::add_term(&c, "Year 1", "Term 1", None, None).unwrap();
        let second = courses::add_term(&c, "Year 1", "Term 2", None, None).unwrap();
        let input = CourseInput {
            code: "AA100".into(),
            name: "Soils".into(),
            credits: 3.0,
            target: Some(80),
            icon: Some("book".into()),
            hue: Some("teal".into()),
        };
        let id = courses::add_course(&c, first, &input).unwrap();
        let lab = AssessmentInput {
            kind: "lab".into(),
            title: "Lab".into(),
            weight: 20.0,
            due: "2026-10-01".into(),
            max_score: None,
        };
        courses::add_assessment(&c, id, &lab).unwrap();
        c.execute(
            "INSERT INTO library_items (id, kind, title) VALUES (5, 'book', 'Soil basics')",
            [],
        )
        .unwrap();
        library::add_use(&c, 5, Owner::Course(id), None).unwrap();

        let new = take_again(&c, id, second).unwrap();
        let again = courses::course(&c, new).unwrap();
        let same = courses::input_of(&again);
        assert_eq!((&same.code, same.target), (&input.code, input.target));
        assert_eq!((&same.icon, &same.hue), (&input.icon, &input.hue));
        assert_eq!(library::users(&c, Owner::Course(new)).unwrap(), [5]);
        assert_eq!(courses::assessment_count(&c, new).unwrap(), 0);
        let of = |c: &Connection, id| {
            let all = attempts(c, &courses::course(c, id).unwrap()).unwrap();
            all.iter().map(|(o, t)| (o.id, t.id)).collect::<Vec<_>>()
        };
        assert_eq!(
            (of(&c, id), of(&c, new)),
            (vec![(new, second)], vec![(id, first)])
        );
        assert!(take_again(&c, id, second).is_err(), "once a term");
    }
}
