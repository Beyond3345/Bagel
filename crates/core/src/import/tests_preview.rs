//! A pasted table before it is added, and taken back after.

use super::*;
use crate::courses::{self, CourseInput};
use crate::db;

fn course() -> (rusqlite::Connection, i64) {
    let c = db::open_in_memory().unwrap();
    let day = |y, m, d| chrono::NaiveDate::from_ymd_opt(y, m, d);
    let term =
        courses::add_term(&c, "Year 1", "Term 1", day(2026, 9, 1), day(2026, 12, 20)).unwrap();
    let input = CourseInput {
        code: "TEST1001".into(),
        name: "Testing".into(),
        credits: 3.0,
        ..CourseInput::default()
    };
    let id = courses::add_course(&c, term, &input).unwrap();
    (c, id)
}

#[test]
fn a_preview_shows_every_row_and_adds_nothing() {
    let (c, id) = course();
    let text =
        "Quiz 1 | 10% (best 4 of 5) | 2-Oct-26\nExam | 95% | 14 Dec at 2 p.m.\nEssay | 20% | TBA";
    let p = preview(&c, id, text, None).unwrap();
    let quiz = p.rows[0].row.as_ref().unwrap();
    assert_eq!((quiz.weight, quiz.due.as_str()), (10.0, "2026-10-02T23:59"));
    let note = p.rows[0].unused.as_deref().unwrap();
    assert!(note.contains("(best 4 of 5)"), "{note}");
    let over = p.rows[1].row.as_ref().unwrap_err();
    assert!(over.contains("add up to 105%"), "{over}");
    assert!(p.rows[2].row.as_ref().unwrap_err().contains("TBA"));
    assert_eq!((p.total, p.dates.len(), p.problem), (10.0, 0, None));
    assert_eq!(courses::assessments(&c, id).unwrap(), []);
    assert!(preview(&c, id, "hello", None).unwrap().rows[0].row.is_err());
    assert!(
        preview(&c, id, "Total | 100%", None)
            .unwrap()
            .problem
            .is_some()
    );
}

#[test]
fn the_due_date_is_the_column_chosen() {
    let (c, id) = course();
    let rows = "Quiz 1 | 10% | 1 Oct 2026 | 9 Oct 2026\nExam | 90% | 1 Dec 2026 | 14 Dec 2026";
    for (text, names) in [
        (rows.to_owned(), ["1 Oct 2026", "9 Oct 2026"]),
        (
            format!("Task | Weight | Released | Due\n{rows}"),
            ["Released", "Due"],
        ),
        (
            format!("Task | Weight | Start date | Closes\n{rows}"),
            ["Start date", "Closes"],
        ),
    ] {
        let first = |due| {
            let p = preview(&c, id, &text, due).unwrap();
            let names: Vec<_> = p.dates.iter().map(|d| d.1.clone()).collect();
            let due = p.rows[0].row.as_ref().unwrap().due[..10].to_owned();
            (names, due, p.rows[0].unused.clone().unwrap())
        };
        let (shown, day, unused) = first(Some(2));
        assert_eq!(
            (shown, day.as_str()),
            (names.map(str::to_owned).to_vec(), "2026-10-01")
        );
        assert!(unused.contains("9 Oct 2026"), "{unused}");
        let (_, day, unused) = first(Some(3));
        assert_eq!(day, "2026-10-09");
        assert!(unused.contains("1 Oct 2026"), "{unused}");
    }
}

#[test]
fn a_pasted_table_is_taken_back_except_what_changed() {
    let (c, id) = course();
    let text = "Task\tWeight\tDue\n\"Quiz 1\n(online, \"\"open\"\")\"\t10%\t2 Oct 2026\n\
                Exam\t60%\t14 Dec 2026\nEssay\t30%\t1 Nov 2026\nSum\t100%\t\nTotal: 100%";
    let added = add_table(&c, id, text, None).unwrap();
    assert_eq!(added.rows.len(), 3);
    assert_eq!(added.rows[0].title, "Quiz 1 (online, \"open\")");
    courses::set_score(&c, added.rows[1].id, Some(70.0)).unwrap();
    crate::steps::add_step(&c, added.rows[2].id, "Outline").unwrap();
    assert_eq!(remove_added(&c, &added.rows).unwrap(), 2);
    let left = courses::assessments(&c, id).unwrap();
    assert_eq!(left.len(), 2);
    assert!(!left.iter().any(|a| a.title.starts_with("Quiz")));
}
