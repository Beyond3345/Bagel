//! One course out of a backup, without restoring all of it: the course and everything in it come
//! back under their own ids, beside what is here now.

use std::path::{Path, PathBuf};

use rusqlite::types::Value;
use rusqlite::{Connection, OptionalExtension as _, params};
use serde_json::{Map, Value as Json};

use super::{copy_with_journals, needed_key, remove_half};
use crate::db::{self, Key};
use crate::sync::rows::{
    TABLES, broke, columns, from_json, insert, parents, read_row, reindex, to_json,
};
use crate::{Error, Result, library};

pub(super) const READING: &str = "reading";

/// A backup opened to take something out: a copy of it, brought up to this Bagel's version.
pub struct Opened {
    conn: Option<Connection>,
    copy: PathBuf,
}

impl Drop for Opened {
    fn drop(&mut self) {
        // Windows doesn't delete an open file
        drop(self.conn.take());
        remove_half(&self.copy);
    }
}

/// A course in a backup.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InBackup {
    pub id: i64,
    /// "COMP1080 Hydraulics"
    pub name: String,
    /// "Year 1 · Term 1"; empty for a project.
    pub term: String,
    pub assessments: usize,
    /// It is in Bagel now too: only what is missing from it comes back.
    pub here: bool,
}

impl Opened {
    /// Copies the backup beside the data in `dir` and opens the copy, off the UI thread. `key`
    /// opens an encrypted one (from [`crate::lock::unlock_backup`]).
    pub fn new(backup_file: &Path, dir: &Path, key: Option<&Key>) -> Result<Self> {
        let key = needed_key(backup_file, key)?;
        let copy = db::sibling(&dir.join(db::FILE), READING);
        remove_half(&copy);
        let mut opened = Self { conn: None, copy };
        copy_with_journals(backup_file, &opened.copy)?;
        opened.conn = Some(db::open(&opened.copy, key)?);
        Ok(opened)
    }

    fn conn(&self) -> Result<&Connection> {
        (self.conn.as_ref()).ok_or_else(|| Error::Rule("The backup is closed.".into()))
    }

    /// The courses and projects in it, newest term first.
    pub fn courses(&self, here: &Connection) -> Result<Vec<InBackup>> {
        let mut st = self.conn()?.prepare(
            "SELECT c.id, trim(c.code || ' ' || c.name), coalesce(t.year || ' · ' || t.name, ''),
                    (SELECT count(*) FROM assessments a WHERE a.course_id = c.id)
               FROM courses c LEFT JOIN terms t ON t.id = c.term_id
              ORDER BY t.starts DESC, t.year DESC, t.name DESC, c.code, c.name",
        )?;
        let rows = st.query_map([], |r| {
            Ok(InBackup {
                id: r.get(0)?,
                name: r.get(1)?,
                term: r.get(2)?,
                assessments: usize::try_from(r.get::<_, i64>(3)?).unwrap_or(0),
                here: false,
            })
        })?;
        let mut out = rows.collect::<rusqlite::Result<Vec<_>>>()?;
        for c in &mut out {
            c.here = there(here, "courses", &Value::Integer(c.id))?;
        }
        Ok(out)
    }

    /// Puts the course back with everything that belonged to it and isn't here, or nothing.
    /// Returns how many rows came back. Files are in no backup: their links show them as missing
    /// until they are back too.
    pub fn take(&self, here: &Connection, id: i64) -> Result<usize> {
        let from = self.conn()?;
        let tx = here.unchecked_transaction()?;
        let mut done = Vec::new();
        bring(from, &tx, "courses", &Value::Integer(id), &mut done)?;
        if done.is_empty() {
            return Err(Error::Rule(
                "Everything that was in this course is in Bagel already.".into(),
            ));
        }
        library::join_uses(&tx)?;
        for (t, id) in &done {
            reindex(&tx, t, id)?;
        }
        tx.commit()?;
        Ok(done.len())
    }
}

fn there(conn: &Connection, t: &str, id: &Value) -> Result<bool> {
    let sql = format!("SELECT EXISTS (SELECT 1 FROM {t} WHERE id = ?1)");
    Ok(conn.query_row(&sql, [id], |r| r.get(0))?)
}

/// Copies one row, what it needs (its term, a Library item), and then everything that belongs to
/// it. A row that is here stays as it is; what belongs to it is looked at all the same.
fn bring(
    from: &Connection,
    to: &Connection,
    t: &'static str,
    id: &Value,
    done: &mut Vec<(&'static str, Value)>,
) -> Result<()> {
    if !there(to, t, id)? {
        let Some(mut row) = read_row(from, t, "id", id, &fields(from, t)?)? else {
            return Ok(());
        };
        for (col, parent, optional) in parents(to, t)? {
            let Some(up) = row.get(&col).filter(|v| !v.is_null()).map(from_json) else {
                continue;
            };
            if there(to, &parent, &up)? {
                continue;
            }
            let parent = TABLES.iter().map(|(t, _)| *t).find(|t| *t == parent);
            let now = match parent {
                Some("terms") => Some(term(from, to, &up, done)?),
                Some(p) if !optional => {
                    let fields = fields(from, p)?;
                    if let Some(r) = read_row(from, p, "id", &up, &fields)? {
                        insert(to, p, "id", &up, &r)?;
                        done.push((p, up.clone()));
                    }
                    Some(up)
                }
                _ => None,
            };
            row.insert(col, now.map_or(Json::Null, to_json));
        }
        if t == "courses" {
            free_folder(to, &mut row)?;
        }
        insert(to, t, "id", id, &row).map_err(|e| {
            if broke(&e, "UNIQUE") {
                Error::Rule(
                    "There is another course with this code in that term. Rename that one first."
                        .into(),
                )
            } else {
                e
            }
        })?;
        done.push((t, id.clone()));
    }
    for (child, _) in TABLES {
        // classes come with the timetable, and a file in the Library belongs to no course
        if matches!(child, "classes" | "library_items") || child == t {
            continue;
        }
        for (col, parent, _) in parents(from, child)? {
            if parent != t {
                continue;
            }
            let sql = format!("SELECT id FROM {child} WHERE \"{col}\" = ?1");
            let mut st = from.prepare(&sql)?;
            let kids: Vec<Value> = st
                .query_map([id], |r| r.get(0))?
                .collect::<rusqlite::Result<_>>()?;
            for kid in kids {
                bring(from, to, child, &kid, done)?;
            }
        }
    }
    Ok(())
}

fn fields(conn: &Connection, t: &str) -> Result<Vec<String>> {
    let mut all = columns(conn, t)?;
    all.retain(|c| c != "id");
    Ok(all)
}

/// The term here with the same name, else the backup's own.
fn term(
    from: &Connection,
    to: &Connection,
    id: &Value,
    done: &mut Vec<(&'static str, Value)>,
) -> Result<Value> {
    let row = read_row(from, "terms", "id", id, &fields(from, "terms")?)?.unwrap_or_default();
    let named = to
        .query_row(
            "SELECT id FROM terms WHERE year = ?1 AND name = ?2",
            params![
                row.get("year").map(from_json),
                row.get("name").map(from_json)
            ],
            |r| r.get(0),
        )
        .optional()?;
    if let Some(named) = named {
        return Ok(named);
    }
    insert(to, "terms", "id", id, &row)?;
    done.push(("terms", id.clone()));
    Ok(id.clone())
}

/// Another course may have the folder's name by now; then this one gets a new folder when it
/// needs one.
fn free_folder(to: &Connection, row: &mut Map<String, Json>) -> Result<()> {
    let taken: bool = to.query_row(
        "SELECT EXISTS (SELECT 1 FROM courses WHERE term_id IS ?1 AND lower(folder) = lower(?2))",
        params![
            row.get("term_id").map(from_json),
            row.get("folder").map(from_json)
        ],
        |r| r.get(0),
    )?;
    if taken {
        row.insert("folder".into(), Json::Null);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::courses::{self, AssessmentInput, CourseInput};
    use crate::links::{self, Owner};
    use crate::{backup, steps};

    #[test]
    fn one_course_comes_back_and_the_rest_stays_as_it_is() {
        let dir = std::env::temp_dir().join(format!("bagel-one-course-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(db::FILE);
        let conn = db::open(&path, None).unwrap();
        let term = courses::add_term(&conn, "Year 1", "Term 1", None, None).unwrap();
        let add = |code: &str| {
            let input = CourseInput {
                code: code.into(),
                name: "Structures".into(),
                credits: 3.0,
                ..Default::default()
            };
            courses::add_course(&conn, term, &input).unwrap()
        };
        let (a, b) = (add("AA100"), add("BB100"));
        let quiz = AssessmentInput {
            kind: "quiz".into(),
            title: "Quiz 1".into(),
            weight: 10.0,
            due: "2027-03-01".into(),
            ..Default::default()
        };
        let work = courses::add_assessment(&conn, a, &quiz).unwrap();
        courses::set_score(&conn, work, Some(81.5)).unwrap();
        let best = "UPDATE assessments SET best_group = 'Quizzes', keep_best = 2, bonus = 1";
        conn.execute(best, []).unwrap();
        steps::add_step(&conn, work, "Revise").unwrap();
        links::add_link(&conn, Owner::Course(a), "folder", &dir, None).unwrap();
        let file = backup::backup(&conn, &path, &backup::default_folder(&dir), None).unwrap();

        courses::remove_course(&conn, a, true).unwrap();
        courses::remove_course(&conn, b, true).unwrap();
        courses::remove_term(&conn, term).unwrap();
        // the same term made again, and work done since
        let term = courses::add_term(&conn, "Year 1", "Term 1", None, None).unwrap();
        courses::add_term(&conn, "Year 1", "Term 2", None, None).unwrap();

        let old = Opened::new(&file, &dir, None).unwrap();
        let list = old.courses(&conn).unwrap();
        assert_eq!(list.len(), 2);
        assert!(list[0].name == "AA100 Structures" && list[0].assessments == 1 && !list[0].here);
        assert_eq!(old.take(&conn, a).unwrap(), 4);
        assert_eq!(courses::course(&conn, a).unwrap().term_id, Some(term));
        let back = &courses::assessments(&conn, a).unwrap()[0];
        assert_eq!(
            (back.score, back.bonus, back.keep_best),
            (Some(81.5), true, Some(2))
        );
        assert_eq!(back.best_group.as_deref(), Some("Quizzes"));
        assert_eq!(steps::steps(&conn, work).unwrap().len(), 1);
        assert!(courses::course(&conn, b).is_err());
        assert_eq!(courses::terms(&conn).unwrap().len(), 2);

        // only what is missing comes back into a course that is here
        assert!(old.take(&conn, a).is_err());
        courses::set_score(&conn, work, Some(90.)).unwrap();
        links::remove_link(&conn, links::links(&conn, Owner::Course(a)).unwrap()[0].id).unwrap();
        assert_eq!(old.take(&conn, a).unwrap(), 1);
        assert_eq!(courses::assessments(&conn, a).unwrap()[0].score, Some(90.));
        assert!(old.courses(&conn).unwrap()[0].here);
        drop(old);
        assert!(!db::sibling(&path, READING).exists());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
