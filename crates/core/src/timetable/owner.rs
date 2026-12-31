//! Which course a class belongs to: the one whose code its title names.

use std::cmp::Reverse;
use std::collections::HashMap;

use chrono::NaiveDate;
use rusqlite::{Connection, params};

use super::{Class, time};
use crate::courses::{self, normalise_code};
use crate::{Result, calendar};

struct Course {
    id: i64,
    /// None for a project, whose code is its name.
    term: Option<i64>,
    code: String,
}

/// The courses and projects a class can belong to. A timetable has few titles and many meetings,
/// so what a text names is worked out once for each term.
pub(super) struct Owners {
    courses: Vec<Course>,
    terms: Vec<(i64, Option<NaiveDate>, Option<NaiveDate>)>,
    known: HashMap<(String, Option<i64>), Option<i64>>,
}

impl Owners {
    pub(super) fn read(conn: &Connection) -> Result<Self> {
        let mut st = conn.prepare("SELECT id, term_id, code FROM courses WHERE archived = 0")?;
        let courses = st.query_map([], |r| {
            Ok(Course {
                id: r.get(0)?,
                term: r.get(1)?,
                code: normalise_code(&r.get::<_, String>(2)?),
            })
        })?;
        Ok(Self {
            courses: courses.collect::<rusqlite::Result<_>>()?,
            terms: (courses::terms(conn)?.iter())
                .map(|t| (t.id, t.starts, t.ends))
                .collect(),
            known: HashMap::new(),
        })
    }

    /// The course a class names in its title, else in its description, categories or place; else
    /// a project in its title.
    pub(super) fn of(&mut self, class: &Class) -> Option<i64> {
        let day = class.starts.date();
        self.course(&class.title, day)
            .or_else(|| self.numbered(&class.about, day))
            .or_else(|| self.numbered(class.location.as_deref()?, day))
            .or_else(|| self.project(&class.title))
    }

    /// The course `text` names first. Of two at the same place the longer code (MATH1013, not
    /// MATH101), and of a course taken again the attempt in the class's own term.
    fn course(&mut self, text: &str, day: NaiveDate) -> Option<i64> {
        let term = calendar::current_term(&self.terms, day);
        let key = (text.to_owned(), term);
        if let Some(known) = self.known.get(&key) {
            return *known;
        }
        let named: Vec<(&Course, Named)> = (self.courses.iter())
            .filter(|c| c.term.is_some())
            .filter_map(|c| Some((c, names_code(text, &c.code)?)))
            .collect();
        let best = |section: bool| {
            (named.iter())
                .filter(|(_, n)| n.section == section)
                .max_by_key(|(c, n)| {
                    let length = c.code.chars().count();
                    (Reverse(n.at), length, c.term == term, c.id)
                })
                .map(|(c, _)| c)
        };
        let found = best(false).or_else(|| {
            // COMP1080A is a section of COMP1080, unless another course could be meant
            let one = best(true)?;
            named.iter().all(|(c, _)| c.code == one.code).then_some(one)
        });
        let id = found.map(|c| c.id);
        self.known.insert(key, id);
        id
    }

    /// `course` for a text that isn't the title: "state of the art" doesn't name the course ART.
    fn numbered(&mut self, text: &str, day: NaiveDate) -> Option<i64> {
        let id = self.course(text, day)?;
        let course = self.courses.iter().find(|c| c.id == id)?;
        (course.code.contains(|c: char| c.is_ascii_digit())).then_some(id)
    }

    fn project(&self, title: &str) -> Option<i64> {
        (self.courses.iter())
            .filter(|c| c.term.is_none() && names_code(title, &c.code).is_some_and(|n| !n.section))
            .max_by_key(|c| (c.code.chars().count(), c.id))
            .map(|c| c.id)
    }
}

/// Links the classes again after a course was added, renamed or moved. A class whose title names
/// a course gets it; any other keeps what it has, because its description isn't stored.
pub fn relink(conn: &Connection) -> Result<()> {
    let mut st = conn.prepare("SELECT id, course_id, title, location, starts FROM classes")?;
    let mut rows = st.query([])?;
    let mut owners: Option<Owners> = None;
    let mut changed = Vec::new();
    while let Some(r) = rows.next()? {
        let owners = match &mut owners {
            Some(o) => o,
            none => none.insert(Owners::read(conn)?),
        };
        let had: Option<i64> = r.get(1)?;
        let starts = time(&r.get::<_, String>(4)?);
        let class = Class {
            course_id: had,
            title: r.get(2)?,
            location: r.get(3)?,
            about: String::new(),
            starts,
            ends: starts,
        };
        let now = owners.course(&class.title, starts.date()).or(had);
        let now = now.or_else(|| owners.of(&class));
        if now != had {
            changed.push((r.get::<_, i64>(0)?, now));
        }
    }
    for (id, course) in changed {
        conn.execute(
            "UPDATE classes SET course_id = ?2 WHERE id = ?1",
            params![id, course],
        )?;
    }
    Ok(())
}

/// Where a text names a code.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Named {
    at: usize,
    /// Letters follow: COMP1080A, COMP1080LEC01.
    section: bool,
}

/// Where `text` names the whole of `code`, spaces and case aside: "math 101 Lecture" names
/// MATH101, "MATH1013" doesn't. A dash, dot or underscore may stand between its letters and
/// digits ("COMP-1080"), but not elsewhere: "MATH101-3" is not MATH1013.
pub(super) fn names_code(text: &str, code: &str) -> Option<Named> {
    let text: Vec<char> = text.to_uppercase().chars().collect();
    let word = |c: Option<&char>| c.is_some_and(char::is_ascii_alphanumeric);
    let ends_in_digit = code.ends_with(|c: char| c.is_ascii_digit());
    let named = (0..text.len())
        .filter(|&i| i == 0 || !word(text.get(i - 1)))
        .filter_map(|at| {
            let next = text.get(code_end(&text, at, code)?);
            let section = word(next);
            let letters = ends_in_digit && next.is_some_and(char::is_ascii_alphabetic);
            (!section || letters).then_some(Named { at, section })
        });
    named.min_by_key(|n| (n.section, n.at))
}

/// Where `code` ends in `text` when it starts at `start`.
fn code_end(text: &[char], start: usize, code: &str) -> Option<usize> {
    let joint = |c: char| matches!(c, '-' | '_' | '.');
    let (mut at, mut last) = (start, None);
    for c in code.chars() {
        while let Some(&here) = text.get(at).filter(|here| **here != c) {
            let between = last.is_some_and(|l: char| l.is_alphabetic() != c.is_alphabetic());
            if at == start || !(here.is_whitespace() || (between && joint(here))) {
                break;
            }
            at += 1;
        }
        if text.get(at) == Some(&c) {
            at += 1;
            last = Some(c);
        } else if !joint(c) {
            return None;
        }
    }
    (at > start).then_some(at)
}
