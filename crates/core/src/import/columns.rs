//! What a pasted table's header says about the rows below it, and rows without clear columns.

use super::weight::weight_note;
use super::{Read, is_row_number, parse_date, read, time_cell, unknown_yet, weight_cell};
use crate::dates::Year;
use crate::{Error, grades};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Column {
    Title,
    Weight,
    Due,
    Time,
    Other,
}

/// The columns a header names. Empty when it is one cell ("Assessment Weight Due date").
#[derive(Debug)]
pub(super) struct Columns {
    kinds: Vec<Column>,
    /// The weights are percentages without a sign of their own: "Weight (%)".
    bare: bool,
}

/// A header's words for each column, the surest first, and words that make it another column.
const WORDS: [(Column, &[&str], &[&str]); 4] = [
    (
        Column::Weight,
        &[
            "weight", "比重", "佔分", "權重", "percent", "worth", "%", "value",
        ],
        &["pass", "penalty"],
    ),
    (
        Column::Due,
        &[
            "due date",
            "due",
            "deadline",
            "截止",
            "submission date",
            "date",
            "日期",
        ],
        &["due time"],
    ),
    (
        Column::Title,
        &[
            "assessment",
            "task",
            "title",
            "assignment",
            "component",
            "item",
            "name",
            "評核",
            "項目",
        ],
        &["type", "mode", "no.", "number"],
    ),
    (
        Column::Time,
        &["start", "time", "時間"],
        &["allowed", "limit", "length", "duration"],
    ),
];

impl Columns {
    /// A header has two or more of those words, one for the weight or the date, and nothing a row
    /// has: "Essay | TBA | TBA" and "Weight training log | TBA" are rows.
    pub(super) fn of(line: &str) -> Option<Self> {
        let line = line.to_lowercase().replace("100%", "%");
        if line.chars().any(|c| c.is_ascii_digit()) || unknown_yet(&line) {
            return None;
        }
        let cells = cells_in_place(&line);
        if cells.len() == 1 {
            let named = |(_, words, _): &&(_, &[&str], _)| words.iter().any(|w| line.contains(w));
            let count = WORDS.iter().filter(named).count();
            return (count >= 2).then_some(Self {
                kinds: Vec::new(),
                bare: false,
            });
        }
        let mut kinds = vec![Column::Other; cells.len()];
        for (column, words, not) in WORDS {
            let at = words.iter().find_map(|w| {
                (0..cells.len()).find(|&i| {
                    kinds[i] == Column::Other
                        && cells[i].contains(w)
                        && !not.iter().any(|n| cells[i].contains(n))
                })
            });
            if let Some(i) = at {
                kinds[i] = column;
            }
        }
        let at = |column| kinds.iter().position(|k| *k == column);
        let weight = at(Column::Weight);
        let named = kinds.iter().filter(|k| **k != Column::Other).count();
        // "Value" and "Worth" alone may be points
        let bare = weight.is_some_and(|i| {
            !["value", "worth"].iter().any(|w| cells[i].contains(w)) || cells[i].contains('%')
        });
        (named >= 2 && (weight.is_some() || at(Column::Due).is_some()))
            .then_some(Self { kinds, bare })
    }

    /// The same header with the due date in column `at`, as the user chose.
    pub(super) fn with_due(mut self, at: Option<usize>) -> Self {
        if let Some(at) = at.filter(|at| *at < self.kinds.len()) {
            for kind in &mut self.kinds {
                if *kind == Column::Due {
                    *kind = Column::Other;
                }
            }
            self.kinds[at] = Column::Due;
        }
        self
    }

    pub(super) fn is_one_cell(&self) -> bool {
        self.kinds.is_empty()
    }

    /// A row read by its columns: a second date, a pass mark or a duration never takes the place
    /// of the column that is named for it. `None` when it doesn't have the header's cells.
    pub(super) fn read<'a>(&self, line: &'a str, year: Year) -> Option<Read<'a>> {
        let mut cells = cells_in_place(line);
        if line.contains('\t') && cells.len() < self.kinds.len() {
            cells.resize(self.kinds.len(), "");
        }
        if self.is_one_cell() || cells.len() != self.kinds.len() {
            return None;
        }
        let has = |column| self.kinds.contains(&column);
        let mut named = Read::default();
        let (mut unnamed, mut unused, mut not_a_date) = (Vec::new(), Vec::new(), None);
        for (i, (&cell, &column)) in cells.iter().zip(&self.kinds).enumerate() {
            if cell.is_empty() || (i == 0 && column != Column::Title && is_row_number(cell)) {
                continue;
            }
            match column {
                Column::Title => named.title = Some(cell),
                Column::Weight if self.weight(cell).is_some() => {
                    named.weight = self.weight(cell);
                    unused.extend(weight_note(cell).and_then(|(_, note)| note));
                }
                Column::Due => {
                    named.due = parse_date(cell, year);
                    if named.due.is_none() {
                        not_a_date = Some(cell);
                    }
                }
                Column::Time if time_cell(cell).is_some() => named.time = time_cell(cell),
                _ => {
                    let taken = if weight_cell(cell).is_some() {
                        has(Column::Weight)
                    } else if parse_date(cell, year).is_some() {
                        has(Column::Due)
                    } else {
                        // most likely how long it takes: "Duration", 2:00
                        time_cell(cell).is_some() || has(Column::Title)
                    };
                    if taken { &mut unused } else { &mut unnamed }.push(cell);
                }
            }
        }
        // what the header has no name for is found as in a table without one
        let rest = read(&unnamed, year, None);
        unused.splice(0..0, rest.unused);
        if let Some(cell) = not_a_date {
            // the one cell to correct
            unused = vec![cell];
        }
        Some(Read {
            title: named.title.or(rest.title),
            weight: named.weight.or(rest.weight),
            due: named.due.or(rest.due),
            time: named.time.or(rest.time),
            unused,
        })
    }

    fn weight(&self, cell: &str) -> Option<crate::Result<f64>> {
        weight_cell(cell).or_else(|| {
            let number = grades::parse_number(cell).filter(|_| self.bare)?;
            // Excel writes 10% as 0.1 when the cell isn't formatted: not certain enough
            if number > 0.0 && number < 1.0 {
                return Some(Err(Error::Rule(format!(
                    "the weight {cell} can mean {cell}% or {}%. Write it with a % sign.",
                    grades::total([number * 100.0])
                ))));
            }
            Some(grades::parse_weight(cell))
        })
    }
}

/// The columns with a date in most rows, by place, each with its header's words or its first date;
/// empty when there is one at most, and so nothing to choose. Then the one read as the due date
/// before a choice.
pub(super) fn date_columns(text: &str, year: Year) -> (Vec<(usize, String)>, Option<usize>) {
    let mut named = None;
    let (mut header, mut found, mut rows) = (Vec::new(), Vec::<(usize, usize, &str)>::new(), 0);
    for line in text.lines() {
        let cells = cells_in_place(line);
        if let Some(c) = Columns::of(line).filter(|c| !c.is_one_cell()) {
            named = c.kinds.iter().position(|k| *k == Column::Due);
            header = cells;
            continue;
        }
        for (i, &cell) in cells.iter().enumerate() {
            if parse_date(cell, year).is_none() {
                continue;
            }
            match found.iter_mut().find(|(at, ..)| *at == i) {
                Some((_, count, _)) => *count += 1,
                None => found.push((i, 1, cell)),
            }
        }
        let dated = cells.iter().any(|c| parse_date(c, year).is_some());
        rows += usize::from(dated);
    }
    found.retain(|(_, count, _)| count * 2 >= rows);
    found.sort_unstable();
    if found.len() < 2 {
        return (Vec::new(), None);
    }
    let usual = named.or(found.last().map(|f| f.0));
    let name = |i: usize, first: &str| {
        let words = header.get(i).filter(|h| !h.is_empty());
        words.map_or_else(|| first.to_owned(), |h| (*h).to_owned())
    };
    let columns = found.iter().map(|(i, _, first)| (*i, name(*i, first)));
    (columns.collect(), usual)
}

/// A line's cells with the empty ones, which keep the others in their columns.
pub(super) fn cells_in_place(line: &str) -> Vec<&str> {
    if line.contains('\t') {
        return line.split('\t').map(str::trim).collect();
    }
    let line = line.trim();
    if line.contains('|') {
        let line = line.strip_prefix('|').unwrap_or(line);
        let line = line.strip_suffix('|').unwrap_or(line);
        return line.split('|').map(str::trim).collect();
    }
    let cells = line.split("  ").map(str::trim);
    cells.filter(|c| !c.is_empty()).collect()
}

/// `Quiz 1 10% 2 Oct 2026` or `Quiz 1,10%,2 Oct 2026`, as a PDF or a .csv file gives it, split
/// around its only percentage when a date follows it.
pub(super) fn split_at_weight(line: &str, year: Year) -> Option<[&str; 3]> {
    if line.contains(['\t', '|']) {
        return None;
    }
    let (at, sign) = line.char_indices().find(|(_, c)| is_percent(*c))?;
    let (before, after) = (line[..at].trim_end(), &line[at + sign.len_utf8()..]);
    if after.contains(is_percent) {
        return None;
    }
    let title = before.trim_end_matches(|c: char| c.is_ascii_digit() || c == '.');
    let number = &before[title.len()..];
    // `Quiz 1,12,5%` is a decimal comma or a cell of its own: not certain
    let decimal = title.strip_suffix(',').is_some_and(|t| {
        let last = t.rsplit(',').next().unwrap_or(t).trim();
        !after.trim_start().starts_with(',')
            || (last.len() < t.trim().len() && last.bytes().all(|b| b.is_ascii_digit()))
    });
    let gap = |c: char| c.is_whitespace() || matches!(c, ',' | ';');
    let (title, after) = (title.trim_matches(gap), after.trim_matches(gap));
    let sure = !decimal && !title.is_empty() && !number.is_empty();
    // the sign goes with the number: `line` up to it
    let from = before.len() - number.len();
    (sure && parse_date(after, year).is_some())
        .then(|| [title, &line[from..at + sign.len_utf8()], after])
}

pub(super) fn is_percent(c: char) -> bool {
    matches!(c, '%' | '\u{ff05}')
}
