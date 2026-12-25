//! Bringing data in: the Python uniToolkit's `data/*.json`, and an assessment table pasted from
//! a course outline. Both report what they skipped instead of failing the whole import.

use std::path::Path;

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
/// date (any form `dates` reads), a cell that is only a time goes with it, and the first other
/// cell is the title. Empty lines, the header and the row called "Total" are dropped.
pub fn parse_table(text: &str) -> Vec<PastedRow> {
    text.lines().filter_map(parse_row).collect()
}

pub(crate) fn parse_row(line: &str) -> Option<PastedRow> {
    let cells: Vec<&str> = split_cells(line);
    // blank, or a Markdown table's `|---|---|`
    if !line.chars().any(char::is_alphanumeric) {
        return None;
    }
    let (mut title, mut weight, mut due, mut time) = (None, None, None, None);
    for cell in &cells {
        if let Some(w) = weight_cell(cell) {
            weight = Some(w);
        } else if let Some(d) = parse_date(cell) {
            due = Some(d);
        } else if let Some(t) = time_cell(cell) {
            time = Some(t);
        } else if title.is_none() {
            title = Some((*cell).to_owned());
        }
    }
    let Some(title) = title else {
        return Some(Err(format!(
            "\u{201c}{}\u{201d} has no title.",
            cells.join(" ")
        )));
    };
    let is = |cell: &str, words: &[&str]| {
        let cell = cell.trim_matches(|c: char| !c.is_alphanumeric());
        words.iter().any(|w| cell.eq_ignore_ascii_case(w))
    };
    let header = weight.is_none()
        && due.is_none()
        && cells.iter().any(|c| {
            // "Assessment weight", "Weights (%)"; a title may have the word in it
            let named = c.to_lowercase().contains("weight");
            named && (*c != title || is(c, &["weight", "weights", "weighting", "weightage"]))
        });
    if header || is(&title, &["total"]) {
        return None;
    }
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
    let due = match (due, time) {
        (Some(d), Some(t)) => match t.and_then(|t| dates::join(&d, t)) {
            Ok(d) => d,
            Err(e) => return Some(Err(format!("\u{201c}{title}\u{201d}: {e}"))),
        },
        (due, _) => due.unwrap_or_default(),
    };
    Some(Ok(AssessmentInput {
        kind: kind_from_title(&title).into(),
        title,
        weight,
        due,
        max_score: None,
    }))
}

fn weight_cell(cell: &str) -> Option<f64> {
    cell.strip_suffix('%')?.trim().parse().ok()
}

/// A cell that is only a time: the time, or the start of a range such as `09:30-11:30`. `12.50`
/// alone is more likely a number of points, so it isn't one. A range whose start isn't certain
/// (`2-4pm`, `9.30-11.30`) is an error rather than a guess.
pub(crate) fn time_cell(cell: &str) -> Option<Result<&str>> {
    let half = |s: &str| s.to_lowercase().ends_with('m');
    let certain = |s: &str| (s.contains(':') || half(s)) && dates::parse_time(s).is_some();
    if certain(cell) {
        return Some(Ok(cell));
    }
    let (start, end) = cell
        .split_once(['-', '\u{2013}', '\u{2014}'])
        .or_else(|| cell.split_once(" to "))?;
    let (start, end) = (start.trim(), end.trim());
    dates::parse_time(end)?;
    if dates::parse_time(start).is_none() && start.parse::<u8>().is_err() {
        return None;
    }
    Some(if certain(start) && half(start) == half(end) {
        Ok(start)
    } else {
        Err(Error::Rule(format!(
            "it isn't clear when \u{201c}{cell}\u{201d} starts. Write only the start, like 14:00."
        )))
    })
}

/// A line's cells without the empty ones, and without a row number in front of the title.
pub(crate) fn split_cells(line: &str) -> Vec<&str> {
    let line = line.trim().trim_matches('|');
    let parts: Vec<&str> = if line.contains('\t') || line.contains('|') {
        line.split(['\t', '|']).collect()
    } else {
        line.split("  ").collect()
    };
    let mut cells: Vec<&str> = parts
        .into_iter()
        .map(str::trim)
        .filter(|c| !c.is_empty())
        .collect();
    if let [number, next, ..] = cells.as_slice() {
        let digits = number.trim_matches(['#', '.', '(', ')']);
        let title_follows = next.chars().any(char::is_alphabetic) && parse_date(next).is_none();
        if title_follows && !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit()) {
            cells.remove(0);
        }
    }
    cells
}

/// A cell that is a date, as `YYYY-MM-DD`, with ` HH:MM` when it says a time.
pub(crate) fn parse_date(cell: &str) -> Option<String> {
    let due = dates::parse_due(cell).ok()?;
    Some(
        due.strip_suffix("T23:59")
            .map_or_else(|| due.replace('T', " "), str::to_owned),
    )
}

/// Adds a pasted table to a course: all of it, or nothing and a list of every row to correct, so
/// a corrected table can be pasted again without doubling what was fine.
pub fn add_table(conn: &Connection, course_id: i64, text: &str) -> Result<usize> {
    let tx = conn.unchecked_transaction()?;
    let (mut added, mut wrong) = (0, Vec::new());
    for line in text.lines() {
        match parse_row(line) {
            None => {}
            Some(Err(e)) => wrong.push(e),
            Some(Ok(row)) if row.due.is_empty() => {
                // what stands where the date should be: "TBA", "Week 5", "5/10/2026"
                let said: Vec<String> = split_cells(line)
                    .into_iter()
                    .filter(|c| {
                        *c != row.title && weight_cell(c).is_none() && time_cell(c).is_none()
                    })
                    .map(|c| format!("\u{201c}{c}\u{201d}"))
                    .collect();
                wrong.push(match said.as_slice() {
                    [] => format!("\u{201c}{}\u{201d} has no due date.", row.title),
                    [one] => format!(
                        "\u{201c}{}\u{201d}: {one} isn't a date Bagel can read.",
                        row.title
                    ),
                    many => format!(
                        "\u{201c}{}\u{201d}: Bagel can't read a date in {}.",
                        row.title,
                        many.join(" or ")
                    ),
                });
            }
            Some(Ok(row)) => match courses::add_assessment(&tx, course_id, &row) {
                Ok(_) => added += 1,
                Err(e @ Error::Rule(_)) => {
                    wrong.push(format!("\u{201c}{}\u{201d}: {e}", row.title));
                }
                Err(e) => return Err(e),
            },
        }
    }
    if !wrong.is_empty() {
        return Err(Error::Rule(format!(
            "Nothing was added yet. Correct {} and add the table again. Write dates like \
             11 Dec 2026; for one not known yet, put your best guess and change it later.\n{}",
            if wrong.len() == 1 {
                "this row".to_owned()
            } else {
                format!("these {} rows", wrong.len())
            },
            wrong.join("\n")
        )));
    }
    if added == 0 {
        return Err(Error::Rule(
            "No assessments found. Paste one per line, with its title, a weight such as 20% and \
             a due date."
                .into(),
        ));
    }
    tx.commit()?;
    Ok(added)
}

#[cfg(test)]
mod tests;
