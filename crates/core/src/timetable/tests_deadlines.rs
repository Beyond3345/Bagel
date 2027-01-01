//! Deadlines out to a calendar file and in from one. Invented data only.

use chrono::NaiveDate;

use super::*;
use crate::courses::{AssessmentInput, CourseInput, TermInput};

fn day(m: u32, d: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(2027, m, d).unwrap()
}

fn course() -> (Connection, i64, i64) {
    let conn = crate::db::open_in_memory().unwrap();
    let term = TermInput {
        year: "Year 1".into(),
        name: "Term 1".into(),
        starts: Some(day(2, 1)),
        ends: Some(day(6, 1)),
        exams: Some((day(5, 20), day(6, 1))),
    };
    let term = crate::study::first_run(&conn, crate::grades::Scale::Four, &[term]).unwrap()[0];
    let input = CourseInput {
        code: "CIVL2101".into(),
        name: "Structures".into(),
        credits: 3.0,
        ..Default::default()
    };
    let course = courses::add_course(&conn, term, &input).unwrap();
    (conn, term, course)
}

fn site(essay: &str) -> String {
    format!(
        "BEGIN:VCALENDAR\nBEGIN:VEVENT\nUID:a-1\nSUMMARY:Essay [CIVL 2101]\nDTSTART;VALUE=DATE:{essay}\nEND:VEVENT\n\
         BEGIN:VEVENT\nUID:m-2\nSUMMARY:Quiz 1 is due\nCATEGORIES:CIVL2101_2027\nDTSTART:20270310T170000\nDTEND:20270310T170000\nEND:VEVENT\n\
         BEGIN:VEVENT\nUID:m-3\nSUMMARY:Quiz 1 opens\nCATEGORIES:CIVL2101_2027\nDTSTART:20270303T170000\nDTEND:20270303T170000\nEND:VEVENT\n\
         BEGIN:VEVENT\nUID:c-4\nSUMMARY:CIVL2101 Lecture\nDTSTART:20270304T090000\nDTEND:20270304T100000\nEND:VEVENT\n\
         BEGIN:VEVENT\nUID:x-5\nSUMMARY:Library books\nDTSTART;VALUE=DATE:20270305\nEND:VEVENT\nEND:VCALENDAR\n"
    )
}

#[test]
fn a_learning_sites_deadlines_are_added_once_and_moved() {
    let (conn, _, course) = course();
    let (found, without) = deadlines(&conn, site("20270312")).unwrap();
    assert_eq!(without, 1, "the library books");
    let seen: Vec<_> = found.iter().map(|d| (d.title.as_str(), d.due)).collect();
    let quiz = day(3, 10).and_hms_opt(17, 0, 0).unwrap();
    let essay = |d| day(3, d).and_hms_opt(23, 59, 0).unwrap();
    assert_eq!(seen, [("Quiz 1", quiz), ("Essay", essay(12))]);
    let chosen: Vec<_> = found.into_iter().map(|d| (d, 60.0)).collect();
    assert!(add_deadlines(&conn, &chosen).is_err(), "120% in all");
    assert_eq!(
        courses::assessments(&conn, course).unwrap(),
        [],
        "nothing half added"
    );
    let chosen: Vec<_> = chosen.into_iter().map(|(d, _)| (d, 10.0)).collect();
    assert_eq!(add_deadlines(&conn, &chosen).unwrap().len(), 2);
    // renamed in Bagel, and later on the site
    let quizzes = courses::assessments(&conn, course).unwrap();
    let e = quizzes.iter().find(|a| a.title == "Essay").unwrap().id;
    conn.execute(
        "UPDATE assessments SET title = 'Long essay' WHERE id = ?1",
        [e],
    )
    .unwrap();
    let (again, _) = deadlines(&conn, site("20270319")).unwrap();
    assert_eq!(
        again.iter().map(Deadline::moved).collect::<Vec<_>>(),
        [false, true]
    );
    let all: Vec<_> = again.into_iter().map(|d| (d, 0.0)).collect();
    assert!(
        add_deadlines(&conn, &all).unwrap().is_empty(),
        "nothing twice"
    );
    let essay_now = courses::assessment(&conn, e).unwrap();
    assert_eq!(
        (essay_now.due_at(), essay_now.weight),
        (Some(essay(19)), 10.0)
    );
}

#[test]
fn a_saved_calendar_leads_back_to_the_same_work() {
    let (conn, term, course) = course();
    let title = "報告, part 1; a title that is long enough to be broken over two lines of the file";
    let input = AssessmentInput {
        kind: "assignment".into(),
        title: title.into(),
        weight: 20.0,
        due: "2027-03-12T17:30".into(),
        max_score: None,
    };
    let id = courses::add_assessment(&conn, course, &input).unwrap();
    let now = day(3, 1).and_hms_opt(12, 0, 0).unwrap();
    let (file, n) = export(&conn, term, now).unwrap();
    assert_eq!(n, 1);
    assert!(file.split("\r\n").all(|l| l.len() <= 75));
    assert!(
        file.contains("DTEND;VALUE=DATE:20270602"),
        "the day after the last"
    );
    let (found, without) = deadlines(&conn, &file).unwrap();
    assert_eq!(without, 0);
    assert_eq!(found.len(), 1, "the exam period is no deadline");
    assert_eq!(found[0].known.as_ref().map(|a| a.id), Some(id));
    assert_eq!(found[0].title, format!("CIVL2101: {title}"));
    assert!(!found[0].moved());
    // read as a timetable it adds no classes
    assert!(import(&conn, &file, day(3, 1)).is_err());
}

#[test]
fn classes_every_day_are_all_read() {
    let summer = "BEGIN:VCALENDAR\nBEGIN:VEVENT\nSUMMARY:CIVL2101\nDTSTART:20270304T090000\nDTEND:20270304T100000\nRRULE:FREQ=DAILY;COUNT=5\nEND:VEVENT\nEND:VCALENDAR";
    let (conn, _, course) = course();
    assert_eq!(import(&conn, summer, day(3, 1)).unwrap().skipped, 0);
    let week = classes_between(&conn, day(3, 1), day(3, 7)).unwrap();
    let days: Vec<_> = week.iter().map(|c| c.starts.date()).collect();
    assert_eq!(days, [day(3, 4), day(3, 5), day(3, 6), day(3, 7)]);
    assert!(week.iter().all(|c| c.course_id == Some(course)));
    let other = summer.replace("DAILY;", "DAILY;INTERVAL=2;");
    assert_eq!(import(&conn, other, day(3, 1)).unwrap().skipped, 1);
}

#[test]
fn two_deadlines_of_one_title_stay_two() {
    let (conn, _, course) = course();
    let one = "BEGIN:VEVENT\nUID:r-1\nSUMMARY:Reflection [CIVL2101]\nDTSTART:20270305T170000\nEND:VEVENT\n";
    let add = |events: &str| {
        let file = format!("BEGIN:VCALENDAR\n{events}END:VCALENDAR\n");
        let found = deadlines(&conn, file).unwrap().0;
        let chosen: Vec<_> = found.into_iter().map(|d| (d, 5.0)).collect();
        add_deadlines(&conn, &chosen).unwrap().len()
    };
    assert_eq!(add(one), 1);
    let two = one.replace("r-1", "r-2").replace("0305T", "0312T");
    let both = format!("{two}{one}");
    assert_eq!(add(&both), 1, "only the later one is new");
    assert_eq!(add(&both), 0);
    let due: Vec<_> = (courses::assessments(&conn, course).unwrap().iter())
        .map(|a| a.due_at().unwrap().date())
        .collect();
    assert_eq!(due, [day(3, 5), day(3, 12)]);
}

#[test]
fn an_absurd_length_is_left_out() {
    let file = "BEGIN:VCALENDAR\nBEGIN:VEVENT\nSUMMARY:CIVL2101\nDTSTART:20270304T090000\nDURATION:P99999999W\nEND:VEVENT\nEND:VCALENDAR";
    let (conn, ..) = course();
    let _ = import(&conn, file, day(3, 1));
    let all = classes_between(&conn, day(3, 1), day(3, 7)).unwrap();
    assert!(
        all.iter()
            .all(|c| c.ends - c.starts < chrono::Duration::days(2))
    );
}
