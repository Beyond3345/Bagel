//! A pasted table for one course: shown first, then added as a whole, and taken back as one.

use rusqlite::Connection;

use super::{PastedRow, columns, line_ends, one_line_cells, parse_date, rows, split_cells};
use crate::courses::{self, Assessment};
use crate::dates::Year;
use crate::links::{self, Owner};
use crate::{Error, Result, dates, grades, library, steps};

/// What a pasted table would add.
#[derive(Debug, Default)]
pub struct Preview {
    pub rows: Vec<PreviewRow>,
    /// The columns with dates, by place and name, when there is more than one: which is the due
    /// date is then the user's to say.
    pub dates: Vec<(usize, String)>,
    /// The one of them read as the due date.
    pub due: Option<usize>,
    /// The course's weights together once these rows are in it.
    pub total: f64,
    /// Why nothing can be read from it at all.
    pub problem: Option<&'static str>,
}

#[derive(Debug)]
pub struct PreviewRow {
    /// Ready to add, its due date as it is stored, or why not.
    pub row: PastedRow,
    /// Its cells that aren't used, such as a time in an unknown form.
    pub unused: Option<String>,
}

fn quoted(cells: &[String]) -> Vec<String> {
    let quote = |c: &String| format!("\u{201c}{c}\u{201d}");
    cells.iter().map(quote).collect()
}

/// Reads a pasted table for a course, and changes nothing. `due` is the column chosen among
/// `Preview::dates`.
pub fn preview(
    conn: &Connection,
    course_id: i64,
    text: &str,
    due: Option<usize>,
) -> Result<Preview> {
    // an outline pasted late in the term has dates that are past
    let year = courses::without_year(conn, course_id)?.unwrap_or_else(Year::nearest);
    let mut weights: Vec<f64> = (courses::assessments(conn, course_id)?.iter())
        .map(|a| a.weight)
        .collect();
    let mut out = Preview::default();
    for (row, cells) in rows(text, year, due) {
        let mut unused = None;
        let row = row.and_then(|mut row| {
            if row.due.is_empty() {
                // what stands where the date should be: "TBA", "Week 5", "5/10/2026"
                return Err(match quoted(&cells).as_slice() {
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
            let wrong = |e: Error| format!("\u{201c}{}\u{201d}: {e}", row.title);
            grades::check_weight(&weights, row.weight).map_err(wrong)?;
            let due = dates::parse_due(&row.due).map_err(wrong)?;
            weights.push(row.weight);
            unused = used_instead(&row.title, &due, row.weight, &cells, year);
            row.due = due;
            Ok(row)
        });
        out.rows.push(PreviewRow { row, unused });
    }
    let (dates, usual) = columns::date_columns(&one_line_cells(text), year);
    (out.dates, out.due) = (dates, due.or(usual));
    out.total = grades::total(weights);
    if out.rows.iter().all(|r| r.row.is_err()) {
        let one_cell = |l: &str| split_cells(l, year).len() < 2;
        if text.contains(columns::is_percent) && line_ends(text).lines().all(one_cell) {
            out.problem = Some(
                "Bagel can't see where one column ends and the next begins. \
                 Write each assessment on one line, like: Quiz 1 | 10% | 11 Dec 2026",
            );
        } else if out.rows.is_empty() {
            out.problem = Some(
                "No assessments found. Paste one per line, with its title, a weight such as 20% and \
                 a due date.",
            );
        }
    }
    Ok(out)
}

/// The cells of a row that weren't used, and of two dates or percentages the one that counts.
fn used_instead(
    title: &str,
    due: &str,
    weight: f64,
    cells: &[String],
    year: Year,
) -> Option<String> {
    if cells.is_empty() {
        return None;
    }
    let mut used = Vec::new();
    if cells.iter().any(|c| parse_date(c, year).is_some()) {
        used.push(format!("the due date is {}", &due[..10]));
    }
    if cells.iter().any(|c| super::weight_cell(c).is_some()) {
        used.push(format!("the weight is {weight}%"));
    }
    let used = if used.is_empty() {
        String::new()
    } else {
        format!(" ({})", used.join(", "))
    };
    Some(format!(
        "\u{201c}{title}\u{201d}: {}{used}",
        quoted(cells).join(", ")
    ))
}

/// What a pasted table added.
#[derive(Debug, PartialEq)]
pub struct Added {
    /// The new assessments as they were added, for `remove_added`.
    pub rows: Vec<Assessment>,
    /// One line per row with cells that weren't used, such as a time in an unknown form.
    pub unused: Vec<String>,
}

/// Adds a pasted table to a course: all of it, or nothing and a list of every row to correct, so
/// a corrected table can be pasted again without doubling what was fine.
pub fn add_table(
    conn: &Connection,
    course_id: i64,
    text: &str,
    due: Option<usize>,
) -> Result<Added> {
    let tx = conn.unchecked_transaction()?;
    let read = preview(&tx, course_id, text, due)?;
    if let Some(why) = read.problem {
        return Err(Error::Rule(format!("Nothing was added yet. {why}")));
    }
    let wrong: Vec<&str> = (read.rows.iter())
        .filter_map(|r| r.row.as_ref().err().map(String::as_str))
        .collect();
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
    let mut added = Added {
        rows: Vec::with_capacity(read.rows.len()),
        unused: Vec::new(),
    };
    for PreviewRow { row, unused } in read.rows {
        let Ok(row) = row else { continue };
        let id = courses::add_assessment(&tx, course_id, &row)?;
        added.rows.push(courses::assessment(&tx, id)?);
        added.unused.extend(unused);
    }
    tx.commit()?;
    Ok(added)
}

/// Takes a pasted table back: removes the assessments it added, except those changed or used
/// since. Returns how many stay.
pub fn remove_added(conn: &Connection, added: &[Assessment]) -> Result<usize> {
    let tx = conn.unchecked_transaction()?;
    let mut kept = 0;
    for was in added {
        // one removed by hand already is neither here nor there
        let Ok(now) = courses::assessment(&tx, was.id) else {
            continue;
        };
        let used = !steps::steps(&tx, was.id)?.is_empty()
            || !links::links(&tx, Owner::Assessment(was.id))?.is_empty()
            || !library::users(&tx, Owner::Assessment(was.id))?.is_empty();
        if now == *was && !used {
            courses::remove_assessment(&tx, was.id)?;
        } else {
            kept += 1;
        }
    }
    tx.commit()?;
    Ok(kept)
}
