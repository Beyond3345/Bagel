//! Tables as outlines, spreadsheets, PDF files and Chinese course pages give them.

use super::*;
use crate::courses::{self, CourseInput};
use crate::db;

type Row = (String, f64, String);

/// Adds `text` to a new course: (title, weight, due) of each row by date, and what was not used.
fn added(text: &str) -> Result<(Vec<Row>, Vec<String>)> {
    let c = db::open_in_memory()?;
    let day = |y, m, d| chrono::NaiveDate::from_ymd_opt(y, m, d);
    let term = courses::add_term(&c, "Year 1", "Term 1", day(2026, 9, 1), day(2026, 12, 20))?;
    let input = CourseInput {
        code: "TEST1001".into(),
        name: "Testing".into(),
        credits: 3.0,
        ..CourseInput::default()
    };
    let id = courses::add_course(&c, term, &input)?;
    let unused = add_table(&c, id, text, None)?.unused;
    let rows = courses::assessments(&c, id)?;
    let rows = rows.into_iter().map(|a| (a.title, a.weight, a.due));
    Ok((rows.collect(), unused))
}

/// Reads as Quiz 1 (10%, 2 October 2026) and Exam (90%, 14 December 2026).
fn reads_right(text: &str) -> Vec<String> {
    let (rows, unused) = added(text).unwrap_or_else(|e| panic!("{text}\n{e}"));
    let want = [
        ("Quiz 1".to_owned(), 10.0, "2026-10-02T23:59".to_owned()),
        ("Exam".to_owned(), 90.0, "2026-12-14T23:59".to_owned()),
    ];
    assert_eq!(rows, want, "{text}");
    unused
}

fn refused(text: &str) -> String {
    added(text).expect_err(text).to_string()
}

#[test]
fn a_named_column_wins_over_others_like_it() {
    for (extra, quiz, exam) in [
        ("Feedback", "16 Oct 2026", "8 Jan 2027"),
        ("Pass mark", "40%", "40%"),
        ("Duration", "2:00", "3:00"),
        ("Type", "Individual", "Individual"),
    ] {
        // the extra column in every place
        for at in 0..4 {
            let line = |cells: [&str; 3], more: &str| {
                let mut cells = cells.to_vec();
                cells.insert(at, more);
                cells.join("\t")
            };
            let text = [
                line(["Assessment", "Weight", "Due date"], extra),
                line(["Quiz 1", "10%", "2 Oct 2026"], quiz),
                line(["Exam", "90%", "14 Dec 2026"], exam),
            ]
            .join("\n");
            let unused = reads_right(&text);
            assert_eq!(unused.len(), 2, "{text}");
            assert!(unused[0].contains(quiz), "{unused:?}");
        }
    }
    let unused = reads_right(
        "No. | Task | Weight | Due | Feedback\n1 | Quiz 1 | 10% | 2 Oct 2026 | 16 Oct 2026\n2 | Exam | 90% | 14 Dec 2026 |",
    );
    assert_eq!(
        unused,
        ["\u{201c}Quiz 1\u{201d}: \u{201c}16 Oct 2026\u{201d} (the due date is 2026-10-02)"]
    );
    // without a name for the date's column the old reading stays
    reads_right("Task | Weight | When\nQuiz 1 | 10% | 2 Oct 2026\nExam | 90% | 14 Dec 2026");
}

#[test]
fn headers_in_other_words_are_known() {
    for header in [
        "Assessment | Percentage | Due date",
        "Task | % | Due",
        "Component | Value | Date",
        "Coursework | Worth | Deadline",
        "評核項目 | 比重 | 截止日期",
        "Assessment | Weight (100%) | Due",
    ] {
        reads_right(&format!(
            "{header}\nQuiz 1 | 10% | 2 Oct 2026\nExam | 90\u{ff05} | 14 Dec 2026"
        ));
    }
    // the sign only in the header
    for header in ["Task | Weight (%) | Due", "Task | Percentage | Due"] {
        reads_right(&format!(
            "{header}\nQuiz 1 | 10 | 2 Oct 2026\nExam | 90 | 14 Dec 2026\nTotal | 100 |"
        ));
    }
    // points, and Excel's 0.1 for 10%, are not percentages
    for (header, weight, why) in [
        ("Value", "10", "has no weight"),
        ("Weight", "0.1", "can mean 0.1% or 10%"),
    ] {
        let e = refused(&format!(
            "Task | {header} | Due\nQuiz | {weight} | 2 Oct 2026"
        ));
        assert!(e.contains(why), "{e}");
    }
    // a first row is never taken for the header
    for row in ["Essay | TBA | TBA", "Essay | weight TBA | due date TBA"] {
        assert!(refused(row).contains("\u{201c}Essay\u{201d}"), "{row}");
    }
    let e = refused("Task | Weight | Due | Venue\nQuiz | 10% | TBA | Hall 3");
    assert!(e.contains("\u{201c}TBA\u{201d} isn't a date"), "{e}");
}

#[test]
fn a_line_without_columns_is_split_at_its_weight() {
    for (header, gap) in [
        ("Assessment Weight Due date", " "),
        ("Assessment,Weight,Due date", ","),
        ("Assessment;Weight;Due date", ";"),
        ("Assessment\u{3000}Weight\u{3000}Due date", "\u{3000}"),
    ] {
        reads_right(&format!(
            "{header}\nQuiz 1{gap}10%{gap}2 Oct 2026\nExam{gap}90%{gap}14 Dec 2026"
        ));
    }
    reads_right("Quiz 1 10% 2 Oct 2026\rExam 90% 14 Dec 2026\r");
    // one number with a comma, or two cells?
    for row in ["Quiz 1,12,5% 2 Oct 2026", "Quiz 1,12,5%,2 Oct 2026"] {
        assert!(added(row).is_err(), "{row}");
    }
    let lines = refused("Assessment\nWeight\nDue date\nQuiz 1\n10%\n2 Oct 2026");
    assert!(lines.contains("where one column ends"), "{lines}");
}

#[test]
fn kinds_in_more_words() {
    for (title, kind) in [
        ("Weekly quizzes", "quiz"),
        ("Mid-term", "test"),
        ("Mid-term exam", "exam"),
        ("Final", "exam"),
        ("Take-home final", "exam"),
        ("Final report", "assignment"),
        ("Final presentation", "presentation"),
        ("Terminology", "assignment"),
        ("測驗一", "test"),
        ("期末考", "exam"),
        ("期末報告", "assignment"),
    ] {
        assert_eq!(kind_from_title(title), kind, "{title}");
    }
}

#[test]
fn a_score_that_cannot_be_kept_is_told_apart() {
    let dir = std::env::temp_dir().join(format!("bagel-legacy-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let write = |name: &str, text: &str| std::fs::write(dir.join(name), text).unwrap();
    write(
        "courses.json",
        r#"{"records":[{"id":"AA100","name":"A","credits":3}]}"#,
    );
    write(
        "assignments.json",
        r#"{"records":[{"course_id":"AA100","title":"Essay","weight":40,"due":"2026-10-25","score":22,"max_score":20}]}"#,
    );
    let c = db::open_in_memory().unwrap();
    let term = courses::add_term(&c, "Year 1", "Semester 1", None, None).unwrap();
    let report = legacy(&c, &dir, term).unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
    assert_eq!(report.assessments, 1);
    assert!(
        report.skipped[0].contains("without its score"),
        "{report:?}"
    );
}
