//! Bringing data in: the Python uniToolkit's `data/*.json`, and an assessment table pasted from
//! a course outline. Both report what they skipped instead of failing the whole import.

use crate::courses::AssessmentInput;
use crate::dates::Year;
use crate::{Error, Result, dates};

mod columns;
mod legacy;
mod table;
mod weight;
use columns::{Columns, cells_in_place, split_at_weight};
pub use legacy::{Report, legacy};
pub use table::{Added, Preview, PreviewRow, add_table, preview, remove_added};
pub(crate) use weight::weight_cell;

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
    let rows = rows(text, year, None);
    rows.into_iter().map(|(row, _)| row).collect()
}

/// The rows of `parse_table`, each with the cells it didn't use. `due` is the column of the due
/// date when the user chose between two.
fn rows(text: &str, year: Year, due: Option<usize>) -> Vec<(PastedRow, Vec<String>)> {
    let mut out = Vec::new();
    let mut columns: Option<Columns> = None;
    for line in one_line_cells(text).lines() {
        // blank, or a Markdown table's `|---|---|`
        if !line.chars().any(char::is_alphanumeric) {
            continue;
        }
        // a line without columns is only a header above all rows
        let header = Columns::of(line).filter(|c| !c.is_one_cell() || out.is_empty());
        if header.is_some() {
            columns = header.map(|c| c.with_due(due));
            continue;
        }
        let mut cells = split_cells(line, year);
        if let ([_], Some(split)) = (cells.as_slice(), split_at_weight(line, year)) {
            cells = split.to_vec();
        }
        let read = (columns.as_ref())
            .and_then(|c| c.read(line, year))
            .unwrap_or_else(|| {
                let chosen = due.and_then(|i| cells_in_place(line).get(i).copied());
                read(&cells, year, chosen.filter(|c| !c.is_empty()))
            });
        let unused = read.unused.iter().map(|c| (*c).to_owned()).collect();
        out.extend(checked(read, &cells, year).map(|row| (row, unused)));
    }
    out
}

/// The text with each row on one line: Excel puts a cell that has line breaks in quotes.
fn one_line_cells(text: &str) -> String {
    let text = line_ends(text);
    if !text.contains('\t') || !text.contains('"') {
        return text;
    }
    let mut out = String::with_capacity(text.len());
    let mut rest = text.as_str();
    while let Some(at) = rest.find('"') {
        let (before, quoted) = (&rest[..at], &rest[at + 1..]);
        let starts = before.is_empty() && out.is_empty() || before.ends_with(['\t', '\n']);
        // the quote that ends the cell; two in a row are one in its text
        let ends = quoted.char_indices().find(|(i, c)| {
            let next = quoted[i + c.len_utf8()..].chars().next();
            let odd = quoted[..=*i]
                .chars()
                .rev()
                .take_while(|c| *c == '"')
                .count()
                % 2
                == 1;
            *c == '"' && odd && next.is_none_or(|n| matches!(n, '\t' | '\n'))
        });
        out.push_str(before);
        if let Some((end, _)) = ends.filter(|_| starts) {
            let cell = quoted[..end].replace("\"\"", "\"");
            out.push_str(&cell.replace(['\t', '\n'], " "));
            rest = &quoted[end + 1..];
        } else {
            out.push('"');
            rest = quoted;
        }
    }
    out + rest
}

/// Every line end as `\n`: some programs still write `\r` alone.
pub(crate) fn line_ends(text: &str) -> String {
    text.replace("\r\n", "\n").replace('\r', "\n")
}

/// One row, already split. `None` for a header or a total.
pub(crate) fn parse_cells(cells: &[&str], year: Year) -> Option<PastedRow> {
    checked(read(cells, year, None), cells, year)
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
    // "Total: 100%" in one cell too
    let name = title.trim_end_matches(|c: char| !c.is_alphabetic());
    let totals = ["total", "sum", "overall", "總計", "总计", "合計", "合计"];
    if header || sum || (due.is_none() && is(name, &totals)) || is(&title, &["total"]) {
        return None;
    }
    let Some(weight) = weight else {
        return Some(Err(format!(
            "\u{201c}{title}\u{201d} has no weight (a cell like 20%)."
        )));
    };
    let weight = match weight {
        Ok(w) => w,
        Err(e) => return Some(Err(format!("\u{201c}{title}\u{201d}: {e}"))),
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

/// `chosen` is the cell of the due date, when the user chose between two date columns.
fn read<'a>(cells: &[&'a str], year: Year, chosen: Option<&str>) -> Read<'a> {
    let mut r = Read::default();
    let (mut weight, mut due, mut time) = (None, None, None);
    for (i, &cell) in cells.iter().enumerate() {
        let earlier = if let Some((w, note)) = weight::weight_note(cell) {
            r.weight = Some(w);
            let earlier = weight.replace(cell);
            r.unused.extend(note);
            earlier
        } else if let Some(d) = parse_date(cell, year) {
            if chosen.is_none_or(|c| c == cell) {
                r.due = Some(d);
                due.replace(cell)
            } else {
                Some(cell)
            }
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

/// A cell that is only a time: the time, or the start of a range such as `09:30-11:30`. `12.50`
/// alone is more likely a number of points, so it isn't one. A range whose start isn't certain
/// (`2-4pm`, `9.30-11.30`) is an error rather than a guess.
pub(crate) fn time_cell(cell: &str) -> Option<Result<&str>> {
    let half = |s: &str| s.trim_end_matches('.').to_lowercase().ends_with('m');
    let word = |s: &str| dates::NOON.contains(&s.to_lowercase().as_str());
    let certain = |s: &str| {
        (s.contains([':', '\u{ff1a}']) || half(s) || word(s)) && dates::parse_time(s).is_some()
    };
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
    Some(
        if certain(start) && (half(start) == half(end) || word(start) || word(end)) {
            Ok(start)
        } else {
            Err(Error::Rule(format!(
                "it isn't clear when \u{201c}{cell}\u{201d} starts. Write only the start, like 14:00."
            )))
        },
    )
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

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_columns;
#[cfg(test)]
mod tests_preview;
