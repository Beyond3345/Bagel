//! One course or term again where it was added on two computers before they synced. Sync named the
//! second one "COMP1080 (2)" (`sync::clash`); everything in it goes to the first.

use rusqlite::types::Value;
use rusqlite::{Connection, OptionalExtension as _, params};

use super::clean::{has_files, made_course_dir};
use super::{Folder, folder_shared, move_course, remove_term};
use crate::sync::rows::{TABLES, columns, parents, reindex};
use crate::{Error, Result, courses, library, links, timetable};

/// The course or term that this one, "COMP1080 (2)", was added twice of, with its name.
pub fn twin(conn: &Connection, which: Folder) -> Result<Option<(i64, String)>> {
    let (t, col, within, id) = match which {
        Folder::Course(id) => ("courses", "code", "term_id", id),
        Folder::Term(id) => ("terms", "name", "year", id),
    };
    let name: Option<String> = conn
        .query_row(&format!("SELECT {col} FROM {t} WHERE id = ?1"), [id], |r| {
            r.get(0)
        })
        .optional()?;
    let first = name.as_deref().and_then(|n| {
        let (first, number) = n.strip_suffix(')')?.rsplit_once(" (")?;
        number.parse::<u32>().ok().map(|_| first)
    });
    let Some(first) = first else { return Ok(None) };
    Ok(conn
        .query_row(
            &format!(
                "SELECT o.id FROM {t} o JOIN {t} me ON me.id = ?1 AND o.{within} IS me.{within}
                  WHERE o.{col} = ?2"
            ),
            params![id, first],
            |r| r.get(0),
        )
        .optional()?
        .map(|id| (id, first.to_owned())))
}

/// Points everything that belongs to one row of `t` at another, and gives that one what it lacks.
fn hand_over(conn: &Connection, t: &str, from: i64, into: i64) -> Result<()> {
    for (child, pk) in TABLES {
        for (col, ..) in parents(conn, child)?.into_iter().filter(|p| p.1 == t) {
            let mut st = conn.prepare(&format!("SELECT {pk} FROM {child} WHERE \"{col}\" = ?1"))?;
            let rows: Vec<Value> = st
                .query_map([from], |r| r.get(0))?
                .collect::<rusqlite::Result<_>>()?;
            for id in rows {
                conn.execute(
                    &format!("UPDATE {child} SET \"{col}\" = ?2 WHERE {pk} = ?1"),
                    params![id, into],
                )?;
                reindex(conn, child, &id)?;
            }
        }
    }
    let lacking: Vec<String> = columns(conn, t)?
        .into_iter()
        .filter(|c| c != "id" && c != "folder")
        .map(|c| format!("\"{c}\" = coalesce({t}.\"{c}\", o.\"{c}\")"))
        .collect();
    conn.execute(
        &format!(
            "UPDATE {t} SET {} FROM {t} o WHERE {t}.id = ?1 AND o.id = ?2",
            lacking.join(", ")
        ),
        [into, from],
    )?;
    Ok(())
}

/// Moves everything in the course `from` to its twin `into` and removes `from`. Its folder, when
/// it has one of its own with files in it, stays where it is with its links; the note says so.
pub fn merge_course(conn: &Connection, from: i64, into: i64) -> Result<Option<String>> {
    let (a, b) = (courses::course(conn, from)?, courses::course(conn, into)?);
    if from == into || a.term_id != b.term_id || a.is_project() != b.is_project() {
        return Err(Error::Rule(
            "Only a course added twice in one term can be merged.".into(),
        ));
    }
    let own = made_course_dir(conn, from)?.filter(|d| has_files(d));
    let note = match own {
        Some(d) if !folder_shared(conn, Folder::Course(from))? => Some(format!(
            "Merged. Its folder {} stays where it is, and its links still open from there.",
            d.display()
        )),
        _ => None,
    };
    links::atomic(conn, || {
        // a folder or file linked to both is linked once
        conn.execute(
            "DELETE FROM links WHERE course_id = ?1 AND EXISTS (SELECT 1 FROM links k
               WHERE k.course_id = ?2 AND k.path = links.path AND k.kind = links.kind)",
            [from, into],
        )?;
        let has_folder = "SELECT folder IS NOT NULL FROM courses WHERE id = ?1";
        let has_folder: bool = conn.query_row(has_folder, [into], |r| r.get(0))?;
        if !has_folder {
            conn.execute(
                "UPDATE courses SET folder = o.folder FROM courses o
                  WHERE courses.id = ?1 AND o.id = ?2",
                [into, from],
            )?;
        }
        hand_over(conn, "courses", from, into)?;
        library::join_uses(conn)?;
        // nothing is left in it
        conn.execute("DELETE FROM courses WHERE id = ?1", [from])?;
        reindex(conn, "courses", &Value::Integer(into))?;
        timetable::relink(conn)
    })?;
    Ok(note)
}

/// Moves the courses of the term `from` to its twin `into`, merging one that both have, and removes
/// `from`. The courses' folders go along where Bagel organises them.
pub fn merge_term(conn: &Connection, from: i64, into: i64) -> Result<Option<String>> {
    let place = |id: i64| -> Result<(String, Option<String>)> {
        Ok(
            conn.query_row("SELECT year, folder FROM terms WHERE id = ?1", [id], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })?,
        )
    };
    let (a, b) = (place(from)?, place(into)?);
    if from == into || a.0 != b.0 {
        return Err(Error::Rule(
            "Only a term added twice in one year can be merged.".into(),
        ));
    }
    let one_folder = a.1.is_none() || a.1 == b.1;
    let mut notes = Vec::new();
    let other = |code: &str| format!("{code} (from {from})");
    // one a try before this moved and then couldn't merge
    let all = courses::courses(conn, into)?;
    for c in &all {
        if let Some(left) = all.iter().find(|l| l.code == other(&c.code)) {
            notes.extend(merge_course(conn, left.id, c.id)?);
        }
    }
    let rename = |id: i64, code: &str| {
        conn.execute(
            "UPDATE courses SET code = ?2 WHERE id = ?1",
            params![id, code],
        )
    };
    for c in courses::courses(conn, from)? {
        let there: Option<i64> = conn
            .query_row(
                "SELECT id FROM courses WHERE term_id = ?1 AND code = ?2",
                params![into, c.code],
                |r| r.get(0),
            )
            .optional()?;
        // a course already there takes this one in, once both are in one term under two names
        let moved = there.is_some().then(|| other(&c.code));
        if let Some(name) = &moved {
            rename(c.id, name)?;
        }
        if one_folder {
            conn.execute(
                "UPDATE courses SET term_id = ?2 WHERE id = ?1",
                [c.id, into],
            )?;
        } else {
            let done = move_course(conn, c.id, into);
            if done.is_err() && moved.is_some() {
                rename(c.id, &c.code)?;
            }
            notes.extend(done?);
        }
        if let Some(there) = there {
            notes.extend(merge_course(conn, c.id, there)?);
        }
    }
    links::atomic(conn, || {
        if b.1.is_none() {
            conn.execute(
                "UPDATE terms SET folder = ?2 WHERE id = ?1",
                params![into, a.1],
            )?;
        }
        hand_over(conn, "terms", from, into)?;
        remove_term(conn, from)?;
        timetable::relink(conn)
    })?;
    Ok((!notes.is_empty()).then(|| notes.join(" ")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::courses::{AssessmentInput, CourseInput};
    use crate::links::Owner;
    use crate::{db, undo};

    fn course(conn: &Connection, term: i64, code: &str, target: Option<u32>) -> i64 {
        let input = CourseInput {
            code: code.into(),
            name: "Structures".into(),
            credits: 3.0,
            target,
            ..Default::default()
        };
        courses::add_course(conn, term, &input).unwrap()
    }

    fn quiz(conn: &Connection, course: i64, title: &str) {
        let input = AssessmentInput {
            kind: "quiz".into(),
            title: title.into(),
            weight: 10.0,
            due: "2027-03-01".into(),
            ..Default::default()
        };
        courses::add_assessment(conn, course, &input).unwrap();
    }

    #[test]
    fn a_course_added_twice_is_one_again() {
        let conn = db::open_in_memory().unwrap();
        let term = courses::add_term(&conn, "Year 1", "Term 1", None, None).unwrap();
        let a = course(&conn, term, "AA100", None);
        let b = course(&conn, term, "BB100", Some(80));
        let c = course(&conn, term, "CC100", None);
        // as sync names them
        let sql = "UPDATE courses SET code = ?2 WHERE id = ?1";
        conn.execute(sql, params![b, "AA100 (2)"]).unwrap();
        conn.execute(sql, params![c, "BB100 (2)"]).unwrap();
        quiz(&conn, a, "Quiz 1");
        quiz(&conn, b, "Quiz 2");
        let best = "UPDATE assessments SET best_group = 'Quizzes', keep_best = 1, bonus = 0";
        conn.execute(best, []).unwrap();
        quiz(&conn, b, "Extra");
        conn.execute("UPDATE assessments SET bonus = 1 WHERE title = 'Extra'", [])
            .unwrap();
        let dir = std::env::temp_dir().join(format!("bagel-merge-course-{}", std::process::id()));
        for (id, name) in [(a, "both"), (b, "both"), (b, "second")] {
            std::fs::create_dir_all(dir.join(name)).unwrap();
            links::add_link(&conn, Owner::Course(id), "folder", &dir.join(name), None).unwrap();
        }
        assert_eq!(
            twin(&conn, Folder::Course(b)).unwrap(),
            Some((a, "AA100".into()))
        );
        assert_eq!(twin(&conn, Folder::Course(a)).unwrap(), None);
        assert_eq!(twin(&conn, Folder::Course(c)).unwrap(), None);

        let (note, back) = undo::record(&conn, || merge_course(&conn, b, a)).unwrap();
        assert_eq!(note, None);
        assert!(courses::course(&conn, b).is_err());
        assert_eq!(courses::course(&conn, a).unwrap().target, Some(80));
        // a group both had is one group now, and the bonus work is still that
        let list = courses::assessments(&conn, a).unwrap();
        assert_eq!(list.len(), 3);
        assert_eq!(list.iter().filter(|a| a.keep_best == Some(1)).count(), 2);
        assert!((courses::weights(&list) - 10.0).abs() < 1e-9);
        assert_eq!(links::links(&conn, Owner::Course(a)).unwrap().len(), 2);

        back.run(&conn).unwrap();
        assert_eq!(courses::course(&conn, a).unwrap().target, None);
        assert_eq!(courses::assessments(&conn, b).unwrap().len(), 2);
        assert_eq!(links::links(&conn, Owner::Course(b)).unwrap().len(), 2);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_term_added_twice_is_one_again_with_its_folders() {
        let dir = std::env::temp_dir().join(format!("bagel-merge-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let conn = db::open_in_memory().unwrap();
        let one = courses::add_term(&conn, "Year 1", "Term 1", None, None).unwrap();
        let two = courses::add_term(&conn, "Year 1", "Term 1 (2)", None, None).unwrap();
        let a = course(&conn, one, "AA100", None);
        let same = course(&conn, two, "AA100", None);
        let only = course(&conn, two, "BB100", None);
        quiz(&conn, same, "Quiz 1");
        crate::files::turn_on(&conn, &dir, &[]).unwrap();
        let before = super::super::course_dir(&conn, only).unwrap().unwrap();
        std::fs::write(before.join("notes.txt"), b"x").unwrap();
        assert_eq!(
            twin(&conn, Folder::Term(two)).unwrap(),
            Some((one, "Term 1".into()))
        );
        // a drive that isn't there refuses it, and the next try still finds the twin
        let away = dir.with_extension("away");
        let _ = std::fs::remove_dir_all(&away);
        std::fs::rename(&dir, &away).unwrap();
        assert!(merge_term(&conn, two, one).is_err());
        std::fs::rename(&away, &dir).unwrap();
        merge_term(&conn, two, one).unwrap();
        let left: Vec<i64> = (courses::courses(&conn, one).unwrap().iter())
            .map(|c| c.id)
            .collect();
        assert_eq!(left.len(), 2);
        assert!(left.contains(&a) && left.contains(&only));
        assert_eq!(courses::assessments(&conn, a).unwrap().len(), 1);
        assert_eq!(courses::terms(&conn).unwrap().len(), 1);
        let now = super::super::course_dir(&conn, only).unwrap().unwrap();
        assert!(now != before && now.join("notes.txt").exists() && !before.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
