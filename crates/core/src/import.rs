//! Bringing data in: the Python uniToolkit's `data/*.json`, and an assessment table pasted from
//! a course outline. Both report what they skipped instead of failing the whole import.

use rusqlite::Connection;

use crate::courses::{self, AssessmentInput};
use crate::dates::Year;
use crate::{Error, Result, dates, grades};

mod columns;
mod legacy;
use columns::{Columns, split_at_weight};
pub use legacy::{Report, legacy};

/// Guesses the kind from a title: "Quiz 1" is a quiz, "Group Project" a project.
pub fn kind_from_title(title: &str) -> &'static str {
    let t = title.to_lowercase();
    let words: Vec<&str> = (t.split(|c: char| !c.is_alphanumeric()))
        .filter(|w| !w.is_empty())
        .collect();
    let has = |w: &str| words.iter().any(|x| *x == w || *x == format!("{w}s"));
    for (word, kind) in [
        ("quiz", "quiz"),
        ("quizze", "quiz"),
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
    // Chinese has no spaces between words
    for (word, kind) in [
        ("小測", "quiz"),
        ("小测", "quiz"),
        ("考試", "exam"),
        ("考试", "exam"),
        ("期末考", "exam"),
        ("測驗", "test"),
        ("测验", "test"),
        ("期中考", "test"),
        ("實驗", "lab"),
        ("实验", "lab"),
        ("專題", "project"),
        ("专题", "project"),
        ("匯報", "presentation"),
        ("汇报", "presentation"),
    ] {
        if t.contains(word) {
            return kind;
        }
    }
    if words.windows(2).any(|w| w == ["mid", "term"]) {
        return "test";
    }
    // "Take-home final", but not "Final report"
    let last = words.last().copied().unwrap_or_default();
    if matches!(last, "final" | "finals") && !has("report") && !has("essay") {
        return "exam";
    }
    "assignment"
}

/// One pasted row, ready to confirm: the assessment, or why the row could not be read.
pub type PastedRow = std::result::Result<AssessmentInput, String>;

/// Reads an assessment table pasted from a course outline: one row per line, cells split by tabs,
/// `|` or two or more spaces, or around the only percentage in the line. Under a header that names
/// the columns each cell is what its column says. Otherwise a cell with `%` is the weight, a cell
/// that is a date is the due date (any form `dates` reads), a cell that is only a time goes with
/// it, and the first other cell is the title. Empty lines, the header and the row with the total
/// are dropped.
pub fn parse_table(text: &str, year: Year) -> Vec<PastedRow> {
    rows(text, year).into_iter().map(|(row, _)| row).collect()
}

/// The rows of `parse_table`, each with the cells it didn't use.
fn rows(text: &str, year: Year) -> Vec<(PastedRow, Vec<String>)> {
    let mut out = Vec::new();
    let mut columns: Option<Columns> = None;
    for line in line_ends(text).lines() {
        // blank, or a Markdown table's `|---|---|`
        if !line.chars().any(char::is_alphanumeric) {
            continue;
        }
        // a line without columns is only a header above all rows
        let header = Columns::of(line).filter(|c| !c.is_one_cell() || out.is_empty());
        if header.is_some() {
            columns = header;
            continue;
        }
        let mut cells = split_cells(line, year);
        if let ([_], Some(split)) = (cells.as_slice(), split_at_weight(line, year)) {
            cells = split.to_vec();
        }
        let read = (columns.as_ref())
            .and_then(|c| c.read(line, year))
            .unwrap_or_else(|| read(&cells, year));
        let unused = read.unused.iter().map(|c| (*c).to_owned()).collect();
        out.extend(checked(read, &cells, year).map(|row| (row, unused)));
    }
    out
}

/// Every line end as `\n`: some programs still write `\r` alone.
pub(crate) fn line_ends(text: &str) -> String {
    text.replace("\r\n", "\n").replace('\r', "\n")
}

/// One row, already split. `None` for a header or a total.
pub(crate) fn parse_cells(cells: &[&str], year: Year) -> Option<PastedRow> {
    checked(read(cells, year), cells, year)
}

/// What was read of `cells`, as an assessment. `None` for a header or a total.
fn checked(read: Read, cells: &[&str], year: Year) -> Option<PastedRow> {
    if cells.is_empty() {
        return None;
    }
    let Read {
        title,
        weight,
        due,
        time,
        ..
    } = read;
    let Some(title) = title.map(str::to_owned) else {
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
            let c = &c.to_lowercase();
            let named = c.contains("weight") && !unknown_yet(c);
            named
                && (*c != title.to_lowercase()
                    || is(c, &["weight", "weights", "weighting", "weightage"]))
        });
    // "Grand total 100%": the sum, not a piece of work
    let words = title.to_lowercase();
    let sum = matches!(weight, Some(Ok(w)) if w >= 100.0)
        && due.is_none()
        && (words
            .split_whitespace()
            .next()
            .is_some_and(|w| is(w, &["total"]))
            || (words.split_whitespace().last()).is_some_and(|w| is(w, &["total"])));
    if header || sum || is(&title, &["total"]) {
        return None;
    }
    let Some(weight) = weight else {
        return Some(Err(format!(
            "\u{201c}{title}\u{201d} has no weight (a cell like 20%)."
        )));
    };
    let Ok(weight) = weight else {
        return Some(Err(format!(
            "\u{201c}{title}\u{201d}: the weight must be from 0% to 100%."
        )));
    };
    let due = match (due, time) {
        (Some(d), Some(t)) => match t.and_then(|t| dates::join(&d, t, year)) {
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

/// "Weight TBA" is a row's, not a header's (in lower case).
fn unknown_yet(cell: &str) -> bool {
    ["tba", "tbc", "tbd"].iter().any(|w| cell.contains(w))
}

/// What each cell of a row was read as. Of two weights, dates or times the last counts.
#[derive(Default)]
struct Read<'a> {
    title: Option<&'a str>,
    /// `Err` for a percentage no weight can be, such as 120%.
    weight: Option<Result<f64>>,
    due: Option<String>,
    time: Option<Result<&'a str>>,
    unused: Vec<&'a str>,
}

fn read<'a>(cells: &[&'a str], year: Year) -> Read<'a> {
    let mut r = Read::default();
    let (mut weight, mut due, mut time) = (None, None, None);
    for (i, &cell) in cells.iter().enumerate() {
        let earlier = if let Some(w) = weight_cell(cell) {
            r.weight = Some(w);
            weight.replace(cell)
        } else if let Some(d) = parse_date(cell, year) {
            r.due = Some(d);
            due.replace(cell)
        } else if let Some(t) = time_cell(cell) {
            r.time = Some(t);
            time.replace(cell)
        } else if r.title.is_none() {
            r.title = Some(cell);
            None
        } else if i == 1 && r.title.is_some_and(is_week) {
            r.title.replace(cell)
        } else {
            Some(cell)
        };
        r.unused.extend(earlier);
    }
    r
}

/// `Week 5` or `Week 3-4`: when, not what, if a title stands right after it.
fn is_week(cell: &str) -> bool {
    cell.to_lowercase().strip_prefix("week").is_some_and(|n| {
        n.chars()
            .all(|c| c.is_ascii_digit() || matches!(c, ' ' | '-' | '\u{2013}'))
    })
}

pub(crate) fn weight_cell(cell: &str) -> Option<Result<f64>> {
    let number = cell.strip_suffix(columns::is_percent)?.trim();
    // words before the sign ("top 20%") make it a title
    number.replace(',', ".").parse::<f64>().ok()?;
    Some(grades::parse_weight(number))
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
pub(crate) fn split_cells(line: &str, year: Year) -> Vec<&str> {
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
    if let [number, rest @ ..] = cells.as_slice() {
        // in any column: `No | Date | Task` and `No | Weight | Task` are common too
        let title_follows = rest.iter().any(|c| {
            c.chars().any(char::is_alphabetic)
                && parse_date(c, year).is_none()
                && time_cell(c).is_none()
        });
        if title_follows && is_row_number(number) {
            cells.remove(0);
        }
    }
    cells
}

/// `1`, `2.` or `(3)`.
fn is_row_number(cell: &str) -> bool {
    let digits = cell.trim_matches(['#', '.', '(', ')']);
    !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit())
}

/// A cell that is a date, as `YYYY-MM-DD`, with ` HH:MM` when it says a time.
pub(crate) fn parse_date(cell: &str, year: Year) -> Option<String> {
    let due = dates::parse_due_in(cell, year).ok()?;
    Some(
        due.strip_suffix("T23:59")
            .map_or_else(|| due.replace('T', " "), str::to_owned),
    )
}

/// What a pasted table added.
#[derive(Debug, PartialEq, Eq)]
pub struct Added {
    pub count: usize,
    /// One line per row with cells that weren't used, such as a time in an unknown form.
    pub unused: Vec<String>,
}

/// Adds a pasted table to a course: all of it, or nothing and a list of every row to correct, so
/// a corrected table can be pasted again without doubling what was fine.
pub fn add_table(conn: &Connection, course_id: i64, text: &str) -> Result<Added> {
    // an outline pasted late in the term has dates that are past
    let year = courses::without_year(conn, course_id)?.unwrap_or_else(Year::nearest);
    let tx = conn.unchecked_transaction()?;
    let (mut count, mut unused, mut wrong) = (0, Vec::new(), Vec::new());
    for (row, cells) in rows(text, year) {
        let quoted: Vec<String> = (cells.iter())
            .map(|c| format!("\u{201c}{c}\u{201d}"))
            .collect();
        match row {
            Err(e) => wrong.push(e),
            Ok(row) if row.due.is_empty() => {
                // what stands where the date should be: "TBA", "Week 5", "5/10/2026"
                wrong.push(match quoted.as_slice() {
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
            Ok(row) => match courses::add_assessment(&tx, course_id, &row) {
                Ok(_) => {
                    count += 1;
                    if !quoted.is_empty() {
                        // of two dates or percentages, the one that counts
                        let mut used = Vec::new();
                        if cells.iter().any(|c| parse_date(c, year).is_some()) {
                            used.push(format!("the due date is {}", &row.due[..10]));
                        }
                        if cells.iter().any(|c| weight_cell(c).is_some()) {
                            used.push(format!("the weight is {}%", row.weight));
                        }
                        let used = if used.is_empty() {
                            String::new()
                        } else {
                            format!(" ({})", used.join(", "))
                        };
                        unused.push(format!(
                            "\u{201c}{}\u{201d}: {}{used}",
                            row.title,
                            quoted.join(", ")
                        ));
                    }
                }
                Err(e @ Error::Rule(_)) => {
                    wrong.push(format!("\u{201c}{}\u{201d}: {e}", row.title));
                }
                Err(e) => return Err(e),
            },
        }
    }
    let one_cell = |l: &str| split_cells(l, year).len() < 2;
    if count == 0 && text.contains(columns::is_percent) && line_ends(text).lines().all(one_cell) {
        return Err(Error::Rule(
            "Nothing was added yet. Bagel can't see where one column ends and the next begins. \
             Write each assessment on one line, like: Quiz 1 | 10% | 11 Dec 2026"
                .into(),
        ));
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
    if count == 0 {
        return Err(Error::Rule(
            "No assessments found. Paste one per line, with its title, a weight such as 20% and \
             a due date."
                .into(),
        ));
    }
    tx.commit()?;
    Ok(Added { count, unused })
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_columns;
