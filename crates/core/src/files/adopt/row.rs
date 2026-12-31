//! One assessment line of a `bagel-course.txt`.

use crate::courses::AssessmentInput;
use crate::dates::Year;

/// One assessment line of a course file.
#[derive(Clone, Debug)]
pub struct FileRow {
    pub assessment: AssessmentInput,
    /// Score and maximum (`8/10`), when marked.
    pub score: Option<(f64, f64)>,
    /// Its working files, relative to the course folder (`Assignments/A1; report.tex`).
    pub files: Vec<String>,
}

/// "Quiz 1 (10%, 2025-10-01, 8/10)".
impl std::fmt::Display for FileRow {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let a = &self.assessment;
        write!(f, "{} ({}%, {}", a.title, a.weight, a.due)?;
        if let Some((s, m)) = self.score {
            write!(f, ", {s}/{m}")?;
        }
        write!(f, ")")
    }
}

/// `8/10` → (8, 10), `7,5/10` → (7.5, 10); an error for two numbers that are no mark: `11/10`.
fn score_cell(cell: &str) -> Option<std::result::Result<(f64, f64), String>> {
    let (s, m) = cell.split_once(['/', '\u{ff0f}'])?;
    let (s, m) = (
        crate::grades::parse_number(s)?,
        crate::grades::parse_number(m)?,
    );
    let fits = m > 0.0 && (0.0..=m).contains(&s);
    Some(if fits {
        Ok((s, m))
    } else {
        Err(format!("the mark {cell} is not between 0 and its maximum"))
    })
}

/// One line of the table; what is wrong with a part of it goes to `problems`.
pub(super) fn row(
    line: &str,
    year: Year,
    problems: &mut Vec<String>,
) -> Option<std::result::Result<FileRow, String>> {
    use crate::import::{parse_cells, parse_date, split_cells, time_cell, weight_cell};
    let mut scores = Vec::new();
    // the first weight, date and time count: a later one is most likely a folder's name
    let mut had = [false; 3];
    let mut twice = Vec::new();
    let mut cells = Vec::new();
    for c in split_cells(line, year) {
        if let Some(s) = score_cell(c) {
            scores.push((c, s));
            continue;
        }
        let what = [
            (weight_cell(c).is_some(), "weight"),
            (parse_date(c, year).is_some(), "date"),
            (time_cell(c).is_some(), "time"),
        ];
        match what.iter().position(|(is, _)| *is) {
            Some(i) if std::mem::replace(&mut had[i], true) => twice.push((c, what[i].1)),
            _ => cells.push(c),
        }
    }
    let mut a = match parse_cells(&cells, year)? {
        Ok(a) => a,
        Err(e) => return Some(Err(e)),
    };
    if a.due.is_empty() {
        return Some(Err(format!("{}: no due date (YYYY-MM-DD)", a.title)));
    }
    for (c, what) in twice {
        problems.push(format!(
            "{}: {c} is a second {what}, so it isn't used. For a file or folder with that name, write ./{c}",
            a.title
        ));
    }
    let mut score = None;
    for (c, s) in scores {
        match s {
            Ok(s) if score.is_none() => score = Some(s),
            Ok(_) => problems.push(format!(
                "{}: {c} is a second mark, so it isn't used",
                a.title
            )),
            Err(e) => problems.push(format!("{}: {e}", a.title)),
        }
    }
    a.max_score = score.map(|(_, m)| m);
    // after the title, a cell that isn't a weight, date or time lists files (one may have the
    // title's own name)
    let files = (cells.into_iter().skip_while(|c| *c != a.title).skip(1))
        .filter(|c| {
            weight_cell(c).is_none() && parse_date(c, year).is_none() && time_cell(c).is_none()
        })
        .flat_map(|c| c.split(';'))
        .map(|p| p.trim().to_owned())
        .filter(|p| !p.is_empty())
        .collect();
    Some(Ok(FileRow {
        assessment: a,
        score,
        files,
    }))
}
