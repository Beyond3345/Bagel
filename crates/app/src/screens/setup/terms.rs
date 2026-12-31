//! The setup page's term rows: the defaults they are filled with, and storing them.

use bagel_core::calendar::default_terms;
use bagel_core::courses::TermInput;
use bagel_core::grades::Scale;
use bagel_core::study;
use chrono::{Datelike, NaiveDate};
use gpui_kit::{Context, Window};

use super::Setup;
use crate::screens::term_dates;
use crate::shell::db;

/// One term row's name, start and end as text.
pub(super) type Filled = [String; 3];

impl Setup {
    /// Fills the shown rows' names and dates, back to back from the first start, leaving what was
    /// typed and the terms Bagel has. `space_out`: the user asked for new dates in every row.
    /// Exam dates are left as they are.
    pub(super) fn fill(&mut self, space_out: bool, window: &mut Window, cx: &mut Context<Self>) {
        let shown: Vec<Filled> = self.rows[..self.terms()]
            .iter()
            .map(|r| [0, 1, 2].map(|i| r[i].read(cx).value().to_string()))
            .collect();
        let first = dates(&shown[0][1], "")
            .0
            .unwrap_or_else(|| default_start(chrono::Local::now().date_naive()));
        // terms the first run stored itself, before a later step failed, still hold its defaults
        let had = if self.again && self.after.is_none() {
            self.ids.len()
        } else {
            0
        };
        // a year that has "Semester 1" goes on with "Semester 2"
        let word = if !self.again || self.ids.is_empty() {
            ["Semester", "Trimester", "Term"][self.kind]
        } else {
            match shown[0][0].trim_end_matches(|c: char| c.is_ascii_digit() || c == ' ') {
                "" => "Term",
                w => w,
            }
        };
        let new = fill_rows(&shown, &self.filled, had, word, first, space_out);
        for (r, (old, new)) in shown.iter().zip(new).enumerate() {
            for (c, v) in new.into_iter().enumerate() {
                if v != old[c] {
                    self.rows[r][c].update(cx, |i, cx| i.set_value(v.clone(), window, cx));
                    self.filled[r][c] = v;
                }
            }
        }
        cx.notify();
    }

    /// The year's name was changed: to another year's, whose rows are the same terms a year later,
    /// or back. Fields the user has typed in stay.
    pub(super) fn turn_year(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let year = self.year.read(cx).value().to_string();
        let new = self.again && !self.ids.is_empty() && self.known(&year).is_empty();
        if new == self.after.is_some() {
            return cx.notify();
        }
        self.after = new.then(|| self.ids_year.clone());
        let had = self.opened.0.iter().take(self.ids.len());
        for ((old, row), filled) in had.zip(&self.rows).zip(&mut self.filled) {
            let next = next_year(old);
            let (from, to) = if new { (old, &next) } else { (&next, old) };
            for (c, input) in row.iter().enumerate() {
                let v = input.read(cx).value().to_string();
                if v == from[c] || (!v.is_empty() && filled.get(c) == Some(&v)) {
                    input.update(cx, |i, cx| i.set_value(to[c].clone(), window, cx));
                }
            }
            *filled = Filled::default();
        }
        self.fill(false, window, cx);
    }

    /// Stores the terms. The ones `known` are changed in place, the others added.
    pub(super) fn save_terms(
        &mut self,
        terms: Vec<TermInput>,
        cx: &Context<Self>,
    ) -> bagel_core::Result<()> {
        let conn = db(cx);
        let mut scale = Scale::ALL[self.scale];
        if self.again && self.scale == self.opened.1 {
            // left as it was here, so another computer's choice stands
            scale = study::scale(&conn)?.unwrap_or(scale);
        }
        let year = terms.first().map_or_default(|t| t.year.clone());
        let ids = self.known(&year).to_vec();
        let mut saved = if !self.again && ids.is_empty() {
            study::first_run(&conn, scale, &terms)?
        } else {
            let rows: Vec<_> = terms
                .into_iter()
                .enumerate()
                .map(|(i, t)| (ids.get(i).copied(), t))
                .collect();
            study::run_again(&conn, scale, &rows)?
        };
        // pressing the button again, after a problem with the folder, changes these and adds none
        saved.extend(ids.into_iter().skip(saved.len()));
        self.ids = saved;
        self.ids_year = year;
        Ok(())
    }

    /// The ids of the rows that are terms Bagel has. Run again, another name for the year means
    /// another year's terms; in the first run it only renames the year being entered.
    pub(super) fn known(&self, year: &str) -> &[i64] {
        if !self.again || year.trim() == self.ids_year.trim() {
            &self.ids
        } else {
            &[]
        }
    }
}

/// A row's start and end as typed so far, read as saving reads them.
fn dates(starts: &str, ends: &str) -> (Option<NaiveDate>, Option<NaiveDate>) {
    let start = term_dates(starts, "").map_or(None, |d| d.0);
    (start, term_dates(starts, ends).map_or(None, |d| d.1))
}

/// `Year 2` after `Year 1`, `2026-27` after `2025-26`, `大二` after `大一`; empty when the name has no
/// number to go on from.
pub(super) fn year_after(year: &str) -> String {
    const CHINESE: &str = "一二三四五六七八";
    let next = |digits: &str| match digits {
        // 1999-00 comes after 1998-99
        "99" => "00".to_owned(),
        _ => format!(
            "{:0width$}",
            digits.parse::<u32>().map_or(0, |n| n.saturating_add(1)),
            width = digits.len()
        ),
    };
    let mut out = String::new();
    let mut digits = String::new();
    for c in year.chars().chain(['\0']) {
        if c.is_ascii_digit() {
            digits.push(c);
            continue;
        }
        if !digits.is_empty() {
            out += &next(&std::mem::take(&mut digits));
        }
        let at = CHINESE.chars().position(|n| n == c);
        let later = at.and_then(|at| CHINESE.chars().nth(at + 1));
        out.extend(later.or(Some(c)).filter(|c| *c != '\0'));
    }
    if out == year { String::new() } else { out }
}

/// A term's row for the year after: 52 weeks later, on the same weekdays. Exam periods move too
/// much to guess.
fn next_year(row: &[String]) -> Vec<String> {
    let mut next = row.to_vec();
    for v in &mut next[1..3] {
        if let Ok(d) = v.parse::<NaiveDate>() {
            *v = ymd(d + chrono::Duration::weeks(52));
        }
    }
    next[3..].fill(String::new());
    next
}

/// The shown rows with defaults in every field that is empty or still holds one (`filled`). The
/// first `had` rows are terms Bagel has: only `space_out` changes those, and only their dates.
fn fill_rows(
    shown: &[Filled],
    filled: &[Filled],
    had: usize,
    word: &str,
    first: NaiveDate,
    space_out: bool,
) -> Vec<Filled> {
    let n = u32::try_from(shown.len()).unwrap_or(2);
    let defaults = default_terms(word, n, first);
    let free =
        |r: usize, c: usize| r >= had && (shown[r][c].is_empty() || shown[r][c] == filled[r][c]);
    let mut names: Vec<String> = (0..shown.len())
        .filter(|&r| !free(r, 0))
        .map(|r| shown[r][0].trim().to_owned())
        .collect();
    let mut start = first;
    let mut out = shown.to_vec();
    for (r, row) in out.iter_mut().enumerate() {
        if free(r, 0) {
            let name = (r + 1..=r + 1 + names.len())
                .map(|k| format!("{word} {k}"))
                .find(|name| !names.contains(name))
                .unwrap_or_default();
            names.push(name.clone());
            row[0] = name;
        }
        if space_out || free(r, 1) {
            row[1] = ymd(start);
        }
        let from = dates(&row[1], "").0.unwrap_or(start);
        let end = from + (defaults[r].2 - defaults[r].1);
        if space_out || free(r, 2) {
            row[2] = ymd(end);
        }
        // the usual break, then the next one
        if let Some(next) = defaults.get(r + 1) {
            start = dates(&row[1], &row[2]).1.unwrap_or(end) + (next.1 - defaults[r].2);
        }
    }
    out
}

/// The first row's start before the user types one: the latest 1 February or 1 September, or in
/// July and August, when the year ahead is what matters, the coming one.
fn default_start(today: NaiveDate) -> NaiveDate {
    let (y, m) = match today.month() {
        7.. => (today.year(), 9),
        2..=6 => (today.year(), 2),
        _ => (today.year() - 1, 9),
    };
    NaiveDate::from_ymd_opt(y, m, 1).unwrap_or(today)
}

pub(super) fn ymd(d: NaiveDate) -> String {
    d.format("%Y-%m-%d").to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::screens::term_input;

    #[test]
    fn filling_leaves_what_was_typed() {
        let row = |a: &str, b: &str, c: &str| [a, b, c].map(String::from);
        let first = NaiveDate::from_ymd_opt(2026, 9, 1).unwrap();
        let blank = vec![Filled::default(); 3];
        let two = fill_rows(&blank[..2], &blank, 0, "Semester", first, false);
        assert_eq!((&*two[0][0], &*two[1][0]), ("Semester 1", "Semester 2"));
        assert_eq!(two[0][1], "2026-09-01");

        // untouched defaults follow the choice, typed fields stay
        let mut typed = two.clone();
        typed[1][0] = "Spring".into();
        typed[0][2] = "2026-12-20".into();
        typed.push(Filled::default());
        let mut filled = two.clone();
        filled.push(Filled::default());
        let three = fill_rows(&typed, &filled, 0, "Trimester", first, false);
        assert_eq!(three[0][0], "Trimester 1");
        assert_eq!(three[0][2], "2026-12-20");
        assert_eq!(three[1][0], "Spring");
        assert!(three[1][1] > three[0][2] && three[2][1] > three[1][2]);

        // terms Bagel has are left alone, even an empty date; the extra one follows them
        let had = [
            row("Semester 2", "2026-09-07", "2026-12-18"),
            row("Semester 3", "", ""),
            Filled::default(),
        ];
        let more = fill_rows(&had, &blank, 2, "Semester", first, false);
        assert_eq!(more[..2], had[..2]);
        assert_eq!(more[2][0], "Semester 4", "no name twice");
        assert!(more[2][1].as_str() > "2026-12-18");

        // "Space out" is asked for: the dates move, the names stay
        let spaced = fill_rows(&had, &blank, 2, "Semester", first, true);
        assert_eq!(spaced[0][1], "2026-09-01");
        assert_eq!(spaced[1][0], "Semester 3");
        assert_ne!(spaced[1][1], "");
    }

    #[test]
    fn the_name_of_the_next_year() {
        for (year, next) in [
            ("Year 1", "Year 2"),
            ("Year 9", "Year 10"),
            ("2025-26", "2026-27"),
            ("1998/99", "1999/00"),
            ("大一", "大二"),
            ("Freshman", ""),
        ] {
            assert_eq!(year_after(year), next);
        }
    }

    #[test]
    fn a_row_takes_both_or_no_exam_dates() {
        let row =
            |e1: &str, e2: &str| ["Term 1", "2027-01-11", "2027-03-26", e1, e2].map(String::from);
        let t = term_input("Year 1", &row("2027-03-15", "2027-03-26")).unwrap();
        assert_eq!(t.exams.map(|e| e.0.day()), Some(15));
        assert!(term_input("Year 1", &row("", "")).unwrap().exams.is_none());
        assert!(term_input("Year 1", &row("2027-03-15", "")).is_err());
        let d = |y, m, day| NaiveDate::from_ymd_opt(y, m, day).unwrap();
        assert_eq!(default_start(d(2027, 1, 5)), d(2026, 9, 1));
        assert_eq!(default_start(d(2027, 3, 5)), d(2027, 2, 1));
        assert_eq!(default_start(d(2027, 8, 25)), d(2027, 9, 1));
    }
}
