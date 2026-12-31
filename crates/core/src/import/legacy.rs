//! The Python uniToolkit's `courses.json` and `assignments.json`.

use std::path::Path;

use rusqlite::Connection;
use serde::Deserialize;

use super::kind_from_title;
use crate::courses::{self, AssessmentInput, CourseInput};
use crate::{Result, dates};

#[derive(Deserialize)]
struct File<T> {
    records: Vec<T>,
}

#[derive(Deserialize)]
struct OldCourse {
    id: String,
    name: String,
    credits: f64,
    target: Option<u32>,
}

#[derive(Deserialize)]
struct OldAssignment {
    course_id: String,
    title: String,
    weight: f64,
    due: String,
    score: Option<f64>,
    max_score: Option<f64>,
    status: Option<String>,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Report {
    pub courses: usize,
    pub assessments: usize,
    /// One plain sentence per record left out, or added without its score.
    pub skipped: Vec<String>,
}

/// Imports `courses.json` and `assignments.json` from `dir` into `term_id`, in one transaction.
pub fn legacy(conn: &Connection, dir: &Path, term_id: i64) -> Result<Report> {
    let read = |name: &str| std::fs::read_to_string(dir.join(name));
    let old_courses: File<OldCourse> = serde_json::from_str(&read("courses.json")?)?;
    let old_tasks: File<OldAssignment> = match read("assignments.json") {
        Ok(text) => serde_json::from_str(&text)?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => File {
            records: Vec::new(),
        },
        Err(e) => return Err(e.into()),
    };
    let tx = conn.unchecked_transaction()?;
    let mut report = Report::default();
    let mut ids = std::collections::HashMap::new();
    for c in old_courses.records {
        let input = CourseInput {
            code: c.id.clone(),
            name: c.name,
            credits: c.credits,
            target: c.target,
            ..CourseInput::default()
        };
        match courses::add_course(&tx, term_id, &input) {
            Ok(id) => {
                ids.insert(courses::normalise_code(&c.id), id);
                report.courses += 1;
            }
            Err(e) => report.skipped.push(format!("Course {}: {e}", c.id)),
        }
    }
    for a in old_tasks.records {
        let Some(&course_id) = ids.get(&courses::normalise_code(&a.course_id)) else {
            report.skipped.push(format!(
                "\u{201c}{}\u{201d}: its course {} was not imported.",
                a.title, a.course_id
            ));
            continue;
        };
        let due = dates::parse_due(&a.due).or_else(|_| dates::fix_legacy(&a.due));
        let input = AssessmentInput {
            kind: kind_from_title(&a.title).into(),
            title: a.title.clone(),
            weight: a.weight,
            due: due.unwrap_or_else(|_| a.due.clone()).replace('T', " "),
            max_score: a.max_score,
        };
        let id = match courses::add_assessment(&tx, course_id, &input) {
            Ok(id) => id,
            Err(e) => {
                let why = format!("\u{201c}{}\u{201d}: {e}", a.title);
                report.skipped.push(why);
                continue;
            }
        };
        report.assessments += 1;
        if a.score.is_some() {
            if let Err(e) = courses::set_score(&tx, id, a.score) {
                report.skipped.push(format!(
                    "\u{201c}{}\u{201d} was added without its score. {e}",
                    a.title
                ));
            }
        } else if let Some(status) = a.status.as_deref().filter(|s| *s == "submitted") {
            courses::set_status(&tx, id, status)?;
        }
    }
    tx.commit()?;
    Ok(report)
}
