//! Academic calendars: semesters or trimesters, with Term 1 in February or September.
//! The generated names and dates are a starting point; the user edits them on the Courses page.

use chrono::NaiveDate;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Calendar {
    Semester,
    Trimester,
}

/// The month Term 1 starts: February (Australia and much of the south) or September (Hong Kong,
/// the UK, North America).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum YearStart {
    February,
    September,
}

/// A date as (years after Term 1's year, month, day).
type Day = (i32, u32, u32);

#[derive(Debug, PartialEq, Eq)]
pub struct TermSeed {
    pub name: String,
    pub starts: NaiveDate,
    pub ends: NaiveDate,
}

/// The terms of one academic year whose Term 1 starts in `first_year`.
pub fn year_terms(calendar: Calendar, start: YearStart, first_year: i32) -> Vec<TermSeed> {
    // (year offset, month, day) for each start and end
    let spans: &[(Day, Day)] = match (calendar, start) {
        (Calendar::Semester, YearStart::February) => {
            &[((0, 2, 1), (0, 6, 30)), ((0, 7, 1), (0, 11, 30))]
        }
        (Calendar::Semester, YearStart::September) => {
            &[((0, 9, 1), (1, 1, 31)), ((1, 2, 1), (1, 6, 30))]
        }
        (Calendar::Trimester, YearStart::February) => &[
            ((0, 2, 1), (0, 5, 31)),
            ((0, 6, 1), (0, 8, 31)),
            ((0, 9, 1), (0, 12, 31)),
        ],
        (Calendar::Trimester, YearStart::September) => &[
            ((0, 9, 1), (0, 12, 31)),
            ((1, 1, 1), (1, 3, 31)),
            ((1, 4, 1), (1, 6, 30)),
        ],
    };
    let word = match calendar {
        Calendar::Semester => "Semester",
        Calendar::Trimester => "Trimester",
    };
    let date = |(dy, m, d): Day| NaiveDate::from_ymd_opt(first_year + dy, m, d);
    spans
        .iter()
        .enumerate()
        .filter_map(|(i, &(s, e))| {
            Some(TermSeed {
                name: format!("{word} {}", i + 1),
                starts: date(s)?,
                ends: date(e)?,
            })
        })
        .collect()
}

/// The current term: the one whose dates contain `today`; in a break, the latest one that has
/// started. Terms are `(id, starts, ends)`; a term without dates is never current.
pub fn current_term(
    terms: &[(i64, Option<NaiveDate>, Option<NaiveDate>)],
    today: NaiveDate,
) -> Option<i64> {
    let started = terms
        .iter()
        .filter_map(|&(id, s, e)| Some((id, s?, e)))
        .filter(|&(_, s, _)| s <= today);
    let containing = started
        .clone()
        .filter(|&(_, _, e)| e.is_none_or(|e| today <= e))
        .max_by_key(|&(_, s, _)| s);
    containing
        .or_else(|| started.max_by_key(|&(_, s, _)| s))
        .map(|(id, _, _)| id)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(y: i32, m: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, day).unwrap()
    }

    #[test]
    fn four_calendars() {
        let s = year_terms(Calendar::Semester, YearStart::September, 2026);
        assert_eq!(s.len(), 2);
        assert_eq!(
            (s[0].name.as_str(), s[0].starts, s[1].ends),
            ("Semester 1", d(2026, 9, 1), d(2027, 6, 30))
        );
        let s = year_terms(Calendar::Semester, YearStart::February, 2027);
        assert_eq!((s[0].starts, s[1].ends), (d(2027, 2, 1), d(2027, 11, 30)));
        let t = year_terms(Calendar::Trimester, YearStart::February, 2027);
        assert_eq!(
            t.iter().map(|t| t.name.as_str()).collect::<Vec<_>>(),
            ["Trimester 1", "Trimester 2", "Trimester 3"]
        );
        assert_eq!(t[2].ends, d(2027, 12, 31));
        let t = year_terms(Calendar::Trimester, YearStart::September, 2026);
        assert_eq!(
            (t[0].starts, t[1].starts, t[2].ends),
            (d(2026, 9, 1), d(2027, 1, 1), d(2027, 6, 30))
        );
        for (cal, start) in [
            (Calendar::Semester, YearStart::February),
            (Calendar::Semester, YearStart::September),
            (Calendar::Trimester, YearStart::February),
            (Calendar::Trimester, YearStart::September),
        ] {
            let terms = year_terms(cal, start, 2027);
            assert!(
                terms.windows(2).all(|w| w[0].ends < w[1].starts),
                "{cal:?} {start:?} overlap"
            );
        }
    }

    #[test]
    fn current_term_in_term_and_in_a_break() {
        let terms = [
            (1, Some(d(2026, 9, 1)), Some(d(2026, 12, 22))),
            (2, Some(d(2027, 1, 18)), Some(d(2027, 5, 8))),
            (3, None, None),
        ];
        assert_eq!(current_term(&terms, d(2026, 12, 8)), Some(1));
        assert_eq!(
            current_term(&terms, d(2027, 1, 2)),
            Some(1),
            "break: latest started"
        );
        assert_eq!(current_term(&terms, d(2027, 2, 1)), Some(2));
        assert_eq!(current_term(&terms, d(2026, 8, 1)), None);
    }
}
