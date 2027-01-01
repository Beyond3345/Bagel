//! Steps: a plain checklist on an assessment. No sub-steps, dates or assignees.

use rusqlite::{Connection, OptionalExtension, params};

use crate::{Error, Result};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Step {
    pub id: i64,
    pub text: String,
    pub done: bool,
}

pub fn steps(conn: &Connection, assessment_id: i64) -> Result<Vec<Step>> {
    let mut st = conn.prepare(
        "SELECT id, text, done FROM steps WHERE assessment_id = ?1 ORDER BY position, id",
    )?;
    Ok(st
        .query_map([assessment_id], |r| {
            Ok(Step {
                id: r.get(0)?,
                text: r.get(1)?,
                done: r.get(2)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?)
}

pub fn add_step(conn: &Connection, assessment_id: i64, text: &str) -> Result<i64> {
    let text = text.trim();
    if text.is_empty() {
        return Err(Error::Rule("Type the step first, then add it.".into()));
    }
    let new_id = crate::db::new_id();
    conn.execute(
        "INSERT INTO steps (id, assessment_id, text, position)
         VALUES (?3, ?1, ?2, (SELECT coalesce(max(position), 0) + 1 FROM steps WHERE assessment_id = ?1))",
        params![assessment_id, text, new_id],
    )
    .map_err(|e| crate::courses::missing(e, "assessment"))?;
    Ok(new_id)
}

/// The lines of a pasted list, each without its bullet, number or tick box.
pub fn listed(text: &str) -> Vec<&str> {
    text.lines()
        .map(|line| {
            let line = line.trim();
            let line = crate::cv::unmarked(line);
            let boxed = ["[ ]", "[x]", "[X]"]
                .iter()
                .find_map(|b| line.strip_prefix(b));
            boxed.unwrap_or(line).trim()
        })
        .filter(|line| !line.is_empty())
        .collect()
}

/// Adds several, in their order: all or none. Returns their ids.
pub fn add_steps(conn: &Connection, assessment_id: i64, texts: &[&str]) -> Result<Vec<i64>> {
    let tx = conn.unchecked_transaction()?;
    let ids = (texts.iter())
        .map(|text| add_step(&tx, assessment_id, text))
        .collect::<Result<_>>()?;
    tx.commit()?;
    Ok(ids)
}

/// Changes a step's words; its tick and place stay.
pub fn rename_step(conn: &Connection, id: i64, text: &str) -> Result<()> {
    let text = text.trim();
    if text.is_empty() {
        return Err(Error::Rule(
            "A step needs some words. Type them, or use Remove.".into(),
        ));
    }
    if conn.execute(
        "UPDATE steps SET text = ?2 WHERE id = ?1",
        params![id, text],
    )? == 0
    {
        return Err(Error::Rule("That step no longer exists.".into()));
    }
    Ok(())
}

/// Moves a step one place up or down; at the end of the list it stays.
pub fn move_step(conn: &Connection, id: i64, up: bool) -> Result<()> {
    let owner: i64 = conn
        .query_row("SELECT assessment_id FROM steps WHERE id = ?1", [id], |r| {
            r.get(0)
        })
        .optional()?
        .ok_or_else(|| Error::Rule("That step no longer exists.".into()))?;
    let mut ids: Vec<i64> = steps(conn, owner)?.into_iter().map(|s| s.id).collect();
    let from = ids.iter().position(|x| *x == id).unwrap_or_default();
    let to = if up {
        from.checked_sub(1)
    } else {
        Some(from + 1)
    };
    let Some(to) = to.filter(|t| *t < ids.len()) else {
        return Ok(());
    };
    ids.swap(from, to);
    // numbered again: steps added on two computers can share a position, and a swap would do nothing
    let tx = conn.unchecked_transaction()?;
    for (n, id) in (1_i64..).zip(ids) {
        conn.execute(
            "UPDATE steps SET position = ?2 WHERE id = ?1 AND position <> ?2",
            params![id, n],
        )?;
    }
    tx.commit()?;
    Ok(())
}

pub fn set_done(conn: &Connection, id: i64, done: bool) -> Result<()> {
    conn.execute(
        "UPDATE steps SET done = ?2 WHERE id = ?1",
        params![id, done],
    )?;
    Ok(())
}

pub fn remove_step(conn: &Connection, id: i64) -> Result<()> {
    conn.execute("DELETE FROM steps WHERE id = ?1", [id])?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::courses::{self, AssessmentInput, CourseInput};

    #[test]
    fn steps_are_renamed_and_reordered() {
        let c = crate::db::open_in_memory().unwrap();
        let term = courses::add_term(&c, "Year 1", "Term 1", None, None).unwrap();
        let course = CourseInput {
            code: "AA100".into(),
            name: "Sample".into(),
            credits: 3.0,
            ..CourseInput::default()
        };
        let course = courses::add_course(&c, term, &course).unwrap();
        let work = AssessmentInput {
            kind: "quiz".into(),
            title: "Quiz".into(),
            weight: 10.0,
            due: "2027-03-01".into(),
            max_score: None,
        };
        let work = courses::add_assessment(&c, course, &work).unwrap();
        let ids = ["a", "b", "c"].map(|t| add_step(&c, work, t).unwrap());
        // as after a sync: two steps with one position
        c.execute("UPDATE steps SET position = 1", []).unwrap();
        let first = steps(&c, work).unwrap()[0].id;
        move_step(&c, first, true).unwrap();
        move_step(&c, first, false).unwrap();
        assert_eq!(steps(&c, work).unwrap()[1].id, first);
        move_step(&c, first, false).unwrap();
        move_step(&c, first, false).unwrap();
        assert_eq!(steps(&c, work).unwrap()[2].id, first);

        rename_step(&c, ids[1], " read the brief ").unwrap();
        assert!(rename_step(&c, ids[1], "  ").is_err());
        assert!(
            steps(&c, work)
                .unwrap()
                .iter()
                .any(|s| s.id == ids[1] && s.text == "read the brief")
        );
        remove_step(&c, ids[1]).unwrap();
        assert!(rename_step(&c, ids[1], "gone").is_err());
    }

    #[test]
    fn a_pasted_list_is_as_many_steps() {
        let list =
            "- [ ] Read the brief\n  \u{2022} Collect data\n\n3) Write up\n- [x] Check - twice";
        assert_eq!(
            listed(list),
            [
                "Read the brief",
                "Collect data",
                "Write up",
                "Check - twice"
            ]
        );
    }
}
