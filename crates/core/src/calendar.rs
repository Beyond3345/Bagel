//! Academic calendars: the first-run term rows, the current term and the exam notice.
//! Every name and date is the user's; `default_terms` only fills the rows to start from.

use chrono::{Days, NaiveDate};

/// Weeks of teaching in a year, shared out between the terms; each break is two weeks.
const TEACHING_WEEKS: u64 = 42;
const BREAK_WEEKS: u64 = 2;

/// `count` terms named `{word} 1`..., back to back with two-week breaks, the first starting on
/// `first`. A starting point for the first-run rows, which the user edits.
pub fn default_terms(
    word: &str,
    count: u32,
    first: NaiveDate,
) -> Vec<(String, NaiveDate, NaiveDate)> {
    let count = count.clamp(1, 6);
    let weeks = TEACHING_WEEKS / u64::from(count);
    let mut start = first;
    (1..=count)
        .map(|i| {
            let end = start + Days::new(weeks * 7 - 1);
            let term = (format!("{word} {i}"), start, end);
            start = end + Days::new(BREAK_WEEKS * 7 + 1);
            term
        })
        .collect()
}

/// The line Today shows about a term's exam period: from four weeks before it to its last day.
pub fn exam_note(exams: Option<(NaiveDate, NaiveDate)>, today: NaiveDate) -> Option<String> {
    let (from, to) = exams?;
    if today > to {
        return None;
    }
    if today >= from {
        return Some(format!("Exam period until {}", to.format("%a %-d %b")));
    }
    match (from - today).num_days() {
        1 => Some("Exams start tomorrow".into()),
        n @ 2..=28 => Some(format!("Exams start in {n} days")),
        _ => None,
    }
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
    fn default_terms_never_overlap() {
        for n in 1..=6 {
            let t = default_terms("Term", n, d(2027, 2, 22));
            assert_eq!(t.len(), n as usize);
            assert_eq!(t[0].1, d(2027, 2, 22));
            assert!(t.windows(2).all(|w| w[0].2 < w[1].1), "{n} terms overlap");
            assert!(t.iter().all(|x| x.1 < x.2));
        }
        assert_eq!(
            default_terms("Semester", 2, d(2026, 9, 1))[1].0,
            "Semester 2"
        );
    }

    #[test]
    fn exam_note_before_during_after() {
        let exams = Some((d(2026, 12, 7), d(2026, 12, 18)));
        assert_eq!(exam_note(exams, d(2026, 11, 1)), None);
        assert_eq!(
            exam_note(exams, d(2026, 11, 27)).unwrap(),
            "Exams start in 10 days"
        );
        assert_eq!(
            exam_note(exams, d(2026, 12, 6)).unwrap(),
            "Exams start tomorrow"
        );
        assert_eq!(
            exam_note(exams, d(2026, 12, 9)).unwrap(),
            "Exam period until Fri 18 Dec"
        );
        assert_eq!(exam_note(exams, d(2026, 12, 19)), None);
        assert_eq!(exam_note(None, d(2026, 12, 9)), None);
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
