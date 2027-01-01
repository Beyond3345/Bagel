//! Deadlines from a learning site's calendar file (Canvas, Moodle and the like).

use std::collections::HashSet;

use chrono::NaiveDateTime;
use rusqlite::{Connection, OptionalExtension as _, params};

use super::{Class, STORED, export::from_uid, ics, owner::Owners};
use crate::courses::{self, Assessment, AssessmentInput};
use crate::{Error, Result, import};

/// A deadline of a course in Bagel.
#[derive(Clone, Debug, PartialEq)]
pub struct Deadline {
    pub course_id: i64,
    pub title: String,
    pub due: NaiveDateTime,
    uid: Option<String>,
    /// The assessment it is in Bagel already.
    pub known: Option<Assessment>,
}

impl Deadline {
    /// Whether Bagel has it at another time.
    pub fn moved(&self) -> bool {
        (self.known.as_ref()).is_some_and(|a| a.due_at() != Some(self.due))
    }
}

/// The deadlines in an .ics file, earliest first, and how many name no course in Bagel. An event
/// Bagel knows from an earlier file, or that has the title of an assessment of its course, is
/// `known`.
pub fn deadlines(conn: &Connection, file: impl AsRef<[u8]>) -> Result<(Vec<Deadline>, usize)> {
    let mut owners = Owners::read(conn)?;
    let (mut out, mut without) = (Vec::new(), 0);
    for m in ics::moments(&ics::text(file.as_ref())) {
        let Some(title) = plain(&m.title) else {
            continue;
        };
        let from_bagel = m.uid.as_deref().and_then(from_uid);
        let class = Class {
            course_id: None,
            title: m.title,
            location: None,
            about: m.about,
            starts: m.at,
            ends: m.at,
        };
        let by_uid: Option<i64> = conn
            .query_row(
                "SELECT id FROM assessments WHERE calendar_uid = ?1 OR id = ?2",
                params![m.uid, from_bagel],
                |r| r.get(0),
            )
            .optional()?;
        let mut known = by_uid.map(|id| courses::assessment(conn, id)).transpose()?;
        let Some(course_id) = (known.as_ref().map(|a| a.course_id)).or_else(|| owners.of(&class))
        else {
            // one Bagel saved, of an assessment removed since
            without += usize::from(from_bagel.is_none());
            continue;
        };
        if known.is_none() {
            // a site can have two of one title; each of them is one of Bagel's at most
            let at = m.at.format(STORED).to_string();
            let mut st = conn.prepare(
                "SELECT id FROM assessments
                  WHERE course_id = ?1 AND (calendar_uid IS NULL OR due = ?2)",
            )?;
            let free: HashSet<i64> = st
                .query_map(params![course_id, at], |r| r.get(0))?
                .collect::<rusqlite::Result<_>>()?;
            let taken =
                |id| (out.iter()).any(|d: &Deadline| d.known.as_ref().is_some_and(|k| k.id == id));
            let same = |a: &Assessment| {
                a.title.to_lowercase() == title.to_lowercase()
                    && free.contains(&a.id)
                    && !taken(a.id)
            };
            known = (courses::assessments(conn, course_id)?.into_iter()).find(same);
        }
        out.push(Deadline {
            course_id,
            title,
            due: m.at,
            uid: m.uid.filter(|_| from_bagel.is_none()),
            known,
        });
    }
    out.sort_by_key(|d| d.due);
    if out.is_empty() && without == 0 {
        return Err(Error::Rule(
            "No deadlines found in that file. Choose the calendar file your learning site exports."
                .into(),
        ));
    }
    Ok((out, without))
}

/// Adds the ones Bagel doesn't have with their weight, and moves the ones it has to their new
/// time: all or nothing. Returns the ids of the new ones.
pub fn add_deadlines(conn: &Connection, chosen: &[(Deadline, f64)]) -> Result<Vec<i64>> {
    let tx = conn.unchecked_transaction()?;
    let mut new = Vec::new();
    for (d, weight) in chosen {
        let due = d.due.format(STORED).to_string();
        let id = if let Some(a) = &d.known {
            a.id
        } else {
            let input = AssessmentInput {
                kind: import::kind_from_title(&d.title).into(),
                title: d.title.clone(),
                weight: *weight,
                due: due.clone(),
                max_score: None,
            };
            let id = courses::add_assessment(&tx, d.course_id, &input).map_err(|e| {
                let course = courses::course(&tx, d.course_id);
                Error::Rule(match course {
                    Ok(c) => format!("{} {}: {e}", c.short(), d.title),
                    Err(_) => e.to_string(),
                })
            })?;
            new.push(id);
            id
        };
        tx.execute(
            "UPDATE assessments SET due = ?2, calendar_uid = coalesce(?3, calendar_uid) WHERE id = ?1",
            params![id, due, d.uid],
        )?;
    }
    tx.commit()?;
    Ok(new)
}

/// The title without what the site adds: `Essay [CIVL2101]`, `Essay is due`. None when it says
/// that something opens, which is no deadline.
fn plain(title: &str) -> Option<String> {
    let mut title = title.trim();
    if let Some((before, _)) = title.strip_suffix(']').and_then(|t| t.rsplit_once('['))
        && !before.trim().is_empty()
    {
        title = before.trim();
    }
    let end = |words: &str| {
        let at = title.len().checked_sub(words.len())?;
        let tail = title.get(at..)?;
        tail.eq_ignore_ascii_case(words)
            .then(|| title[..at].trim_end())
    };
    if end(" opens").is_some() || end(" opens)").is_some() {
        return None;
    }
    let short = [" is due", " due", " closes"].into_iter().find_map(end);
    Some(short.unwrap_or(title).to_owned())
}
