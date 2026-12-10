//! Bringing data in: the Python uniToolkit's `data/*.json`, and an assessment table pasted from
//! a course outline. Both report what they skipped instead of failing the whole import.

use std::path::Path;

use chrono::NaiveDate;
use rusqlite::Connection;
use serde::Deserialize;

use crate::courses::{self, AssessmentInput, CourseInput};
use crate::{Error, Result, dates};

#[derive(Deserialize)]
struct File<T> {
    records: Vec<T>,
}

#[derive(Deserialize)]
struct OldCourse {
    id: String,
    name: String,
    credits: u32,
    target: Option<u32>,
}

#[derive(Deserialize)]
struct OldAssignment {
    course_id: String,
    title: String,
    weight: u32,
    due: String,
    score: Option<f64>,
    max_score: Option<f64>,
    status: Option<String>,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Report {
    pub courses: usize,
    pub assessments: usize,
    /// One plain sentence per record left out.
    pub skipped: Vec<String>,
}

/// Guesses the kind from a title: "Quiz 1" is a quiz, "Group Project" a project.
pub fn kind_from_title(title: &str) -> &'static str {
    let t = title.to_lowercase();
    let has = |w: &str| {
        t.split(|c: char| !c.is_alphanumeric())
            .any(|x| x == w || x == format!("{w}s"))
    };
    for (word, kind) in [
        ("quiz", "quiz"),
        ("exam", "exam"),
        ("examination", "exam"),
        ("lab", "lab"),
        ("laboratory", "lab"),
        ("project", "project"),
        ("presentation", "presentation"),
        ("test", "test"),
        ("midterm", "test"),
    ] {
        if has(word) {
            return kind;
        }
    }
    "assignment"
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
        let added = courses::add_assessment(&tx, course_id, &input).and_then(|id| {
            if a.score.is_some() {
                courses::set_score(&tx, id, a.score)?;
            } else if let Some(status) = a.status.as_deref().filter(|s| *s == "submitted") {
                courses::set_status(&tx, id, status)?;
            }
            Ok(())
        });
        match added {
            Ok(()) => report.assessments += 1,
            Err(e) => report
                .skipped
                .push(format!("\u{201c}{}\u{201d}: {e}", a.title)),
        }
    }
    tx.commit()?;
    Ok(report)
}

/// One pasted row, ready to confirm: the assessment, or why the row could not be read.
pub type PastedRow = std::result::Result<AssessmentInput, String>;

/// Reads an assessment table pasted from a course outline: one row per line, cells split by tabs,
/// `|` or two or more spaces. A cell with `%` is the weight, a cell that is a date is the due
/// date (YYYY-MM-DD or "11 Dec 2026"), the first other cell is the title. Header and empty lines
/// are dropped; rows that say "total" are dropped too.
pub fn parse_table(text: &str) -> Vec<PastedRow> {
    text.lines().filter_map(parse_row).collect()
}

pub(crate) fn parse_row(line: &str) -> Option<PastedRow> {
    let cells: Vec<&str> = split_cells(line);
    if cells.is_empty() {
        return None;
    }
    let lower = line.to_lowercase();
    if lower.contains("total") || (lower.contains("weight") && !line.contains('%')) {
        return None;
    }
    let (mut title, mut weight, mut due) = (None, None, None);
    for cell in cells {
        if let Some(w) = cell
            .strip_suffix('%')
            .and_then(|w| w.trim().parse::<f64>().ok())
        {
            weight = Some(w);
        } else if let Some(d) = parse_date(cell) {
            due = Some(d);
        } else if title.is_none() {
            title = Some(cell.to_owned());
        }
    }
    let title = title?;
    let Some(weight) = weight else {
        return Some(Err(format!(
            "\u{201c}{title}\u{201d} has no weight (a cell like 20%)."
        )));
    };
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // checked to 0..=100 first
    let weight = if (0.0..=100.0).contains(&weight) && weight.fract() == 0.0 {
        weight as u32
    } else {
        return Some(Err(format!(
            "\u{201c}{title}\u{201d}: the weight must be a whole number from 0 to 100."
        )));
    };
    Some(Ok(AssessmentInput {
        kind: kind_from_title(&title).into(),
        title,
        weight,
        due: due
            .map(|d| d.format("%Y-%m-%d").to_string())
            .unwrap_or_default(),
        max_score: None,
    }))
}

pub(crate) fn split_cells(line: &str) -> Vec<&str> {
    let line = line.trim().trim_matches('|');
    let parts: Vec<&str> = if line.contains('\t') || line.contains('|') {
        line.split(['\t', '|']).collect()
    } else {
        line.split("  ").collect()
    };
    parts
        .into_iter()
        .map(str::trim)
        .filter(|c| !c.is_empty())
        .collect()
}

pub(crate) fn parse_date(cell: &str) -> Option<NaiveDate> {
    if dates::is_date(cell) {
        return NaiveDate::parse_from_str(cell, "%Y-%m-%d").ok();
    }
    ["%d %b %Y", "%d %B %Y", "%a %d %b %Y"]
        .iter()
        .find_map(|f| NaiveDate::parse_from_str(cell, f).ok())
}

/// Adds confirmed rows to a course; stops at the first refusal and adds nothing.
pub fn add_pasted(conn: &Connection, course_id: i64, rows: &[AssessmentInput]) -> Result<usize> {
    let tx = conn.unchecked_transaction()?;
    for (i, row) in rows.iter().enumerate() {
        courses::add_assessment(&tx, course_id, row).map_err(|e| {
            Error::Rule(format!(
                "Row {} (\u{201c}{}\u{201d}): {e}",
                i + 1,
                row.title
            ))
        })?;
    }
    tx.commit()?;
    Ok(rows.len())
}

#[cfg(test)]
mod tests;
