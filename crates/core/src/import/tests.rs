use super::*;
use crate::courses::{self, CourseInput};
use crate::db;

fn parse_row(line: &str, year: Year) -> Option<PastedRow> {
    parse_table(line, year).pop()
}

#[test]
fn kinds_from_titles() {
    assert_eq!(kind_from_title("Quiz 1"), "quiz");
    assert_eq!(kind_from_title("Group Project"), "project");
    assert_eq!(kind_from_title("Final Examination"), "exam");
    assert_eq!(kind_from_title("Lab 3: triaxial test"), "lab");
    assert_eq!(kind_from_title("Contest essay"), "assignment");
}

#[test]
fn imports_the_python_files() {
    let dir = std::env::temp_dir().join(format!("bagel-old-app-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("courses.json"),
        r#"{"version":1,"next_id":1,"records":[
          {"id":"COMP1080ABC","name":"Python Programming","credits":3,"target":null,"term":null,
           "created_at":"2026_12_05_T22:05","updated_at":"2026_12_05_T22:05"},
          {"id":"ELEC2620ABC","name":"Digital Systems","credits":3,"target":75}]}"#,
    )
    .unwrap();
    std::fs::write(
        dir.join("assignments.json"),
        r#"{"version":1,"next_id":4,"records":[
          {"course_id":"COMP1080ABC","title":"Group Project","weight":50,"due":"2026-12-05T23:59",
           "score":null,"max_score":100,"status":"pending","id":2},
          {"course_id":"COMP1080ABC","title":"Quiz 1","weight":20,"due":"2026-10-25T23:59",
           "score":16,"max_score":20,"status":"pending","id":3},
          {"course_id":"FAKE9999","title":"Ghost","weight":10,"due":"2026-12-10T23:59"}]}"#,
    )
    .unwrap();
    let c = db::open_in_memory().unwrap();
    let term = courses::add_term(&c, "Year 1", "Semester 1", None, None).unwrap();
    let r = legacy(&c, &dir, term).unwrap();
    assert_eq!((r.courses, r.assessments, r.skipped.len()), (2, 2, 1));
    let comp = courses::courses(&c, term)
        .unwrap()
        .into_iter()
        .find(|x| x.code == "COMP1080ABC")
        .unwrap();
    let tasks = courses::assessments(&c, comp.id).unwrap();
    assert_eq!(tasks[0].title, "Quiz 1");
    assert_eq!(
        (
            tasks[0].kind.as_str(),
            tasks[0].status.as_str(),
            tasks[0].score
        ),
        ("quiz", "graded", Some(16.0))
    );
    assert_eq!(tasks[1].due, "2026-12-05T23:59");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn pasted_tables() {
    let text = "Assessment\tWeight\tDue\n\
                Quiz 1\t10%\t2026-10-05\n\
                | Midterm test | 30% | 2 Nov 2026 |\n\
                Final examination    60%\n\
                Participation\n\
                Total\t100%\n";
    let rows = parse_table(text, Year::next());
    assert_eq!(rows.len(), 4);
    let ok: Vec<_> = rows.iter().filter_map(|r| r.as_ref().ok()).collect();
    assert_eq!(ok[0].weight, 10.0);
    assert_eq!(ok[1].due, "2026-11-02");
    assert_eq!((ok[2].kind.as_str(), ok[2].due.as_str()), ("exam", ""));
    assert!(rows[3].as_ref().unwrap_err().contains("no weight"));

    let c = db::open_in_memory().unwrap();
    let term = courses::add_term(&c, "Year 2", "Semester 1", None, None).unwrap();
    let id = courses::add_course(
        &c,
        term,
        &CourseInput {
            code: "X1".into(),
            name: "X".into(),
            credits: 3.0,
            ..Default::default()
        },
    )
    .unwrap();
    let refused = add_table(&c, id, text, None).unwrap_err().to_string();
    assert!(refused.contains("these 2 rows"), "{refused}");
    assert!(refused.contains("\u{201c}Final examination\u{201d} has no due date."));
    assert!(refused.contains("\u{201c}Participation\u{201d} has no weight"));
    assert!(
        courses::assessments(&c, id).unwrap().is_empty(),
        "nothing added on refusal"
    );
    let fixed = text
        .replace("60%", "60%  14 Dec 2026")
        .replace("Participation\n", "");
    let added = add_table(&c, id, &fixed, None).unwrap();
    assert_eq!((added.rows.len(), added.unused.len()), (3, 0));
}

#[test]
fn pasted_rows_are_read_or_reported() {
    let row = |line: &str| parse_row(line, Year::next()).unwrap().unwrap();
    let r = row("1\tQuiz 1\t15 %\t5 Oct 2026 17:00");
    assert_eq!(
        (r.title.as_str(), r.weight, r.due.as_str()),
        ("Quiz 1", 15.0, "2026-10-05 17:00"),
        "a row number is not the title"
    );
    let r = row("| 2. | Report | 20% | Mon 5 Oct 2026 | 5pm |");
    assert_eq!(
        (r.title.as_str(), r.due.as_str()),
        ("Report", "2026-10-05T17:00")
    );
    // whatever column the title is in
    for line in [
        "1 | 5 Oct 2026 | Quiz | 20%",
        "1 | 20% | Quiz | 5 Oct 2026",
        "1 | 5 Oct 2026 | 5pm | Quiz | 20%",
        "Week 5 | Quiz | 20% | 5 Oct 2026",
    ] {
        assert_eq!(row(line).title, "Quiz", "{line}");
    }
    for (line, title) in [
        ("1984 | 20% | 5 Oct 2026", "1984"),
        ("Week 5 | 20% | 5 Oct 2026 | Hall 3", "Week 5"),
    ] {
        assert_eq!(row(line).title, title, "{line}");
    }
    assert_eq!(row("Total station survey | 20% | 2027-10-01").weight, 20.0);
    assert_eq!(row("Lab reports | 12.5% | 2027-10-01").weight, 12.5);
    assert_eq!(row("Lab reports | 12,5 % | 2027-10-01").weight, 12.5);
    assert!(
        !row("Quiz 2  10%  11 Dec").due.is_empty(),
        "no year: the next one"
    );
    for dropped in [
        "Total\t100%",
        "**Total** | 100%",
        "|---|---|",
        "",
        "Task | Weight (%) | Due",
        "Assessment | Assessment weight | Due date",
        "Task | Weights | Due",
    ] {
        assert!(parse_row(dropped, Year::next()).is_none(), "{dropped}");
    }
    let untitled = parse_row("20%  2026-10-05", Year::next())
        .unwrap()
        .unwrap_err();
    assert!(untitled.contains("has no title"));

    let c = db::open_in_memory().unwrap();
    let term = courses::add_term(&c, "Year 2", "Semester 1", None, None).unwrap();
    let input = CourseInput {
        code: "X1".into(),
        name: "X".into(),
        credits: 3.0,
        ..Default::default()
    };
    let id = courses::add_course(&c, term, &input).unwrap();
    let refused = |text: &str| add_table(&c, id, text, None).unwrap_err().to_string();
    assert!(refused("Exam | 50% | TBA").contains("\u{201c}TBA\u{201d} isn't a date"));
    assert!(
        refused("Exam | 50% | TBA | Hall 3 | 17:00")
            .contains("in \u{201c}TBA\u{201d} or \u{201c}Hall 3\u{201d}.")
    );
    assert!(refused("Weight training log | TBA").contains("has no weight"));
    let over = refused("A | 60% | 2026-10-01\nB | 60% | 2026-10-02");
    assert!(over.contains("\u{201c}B\u{201d}: The weights would add up to 120%"));
    assert!(refused("Total | 100%").contains("No assessments found"));
    assert_eq!(courses::assessments(&c, id).unwrap(), Vec::new());
}

#[test]
fn a_time_cell_is_only_a_certain_time() {
    let due = |time: &str| {
        parse_row(&format!("Exam | 50% | 14 Dec 2026 | {time}"), Year::next())
            .unwrap()
            .map(|r| r.due)
    };
    for points in ["12.50", "20.00", "Hall 3", "10-12"] {
        assert_eq!(due(points).unwrap(), "2026-12-14", "{points}");
    }
    for (time, want) in [
        ("17:00", "2026-12-14T17:00"),
        ("5.30 pm", "2026-12-14T17:30"),
        ("09:30-11:30", "2026-12-14T09:30"),
        ("9:30 \u{2013} 11:30", "2026-12-14T09:30"),
        ("2pm to 4pm", "2026-12-14T14:00"),
    ] {
        assert_eq!(due(time).unwrap(), want, "{time}");
    }
    for unclear in ["2-4pm", "2:00-4:00pm", "9.30-11.30"] {
        let e = due(unclear).unwrap_err();
        assert!(e.contains("isn't clear when"), "{e}");
    }
}

#[test]
fn cells_a_row_did_not_use_are_named() {
    let c = db::open_in_memory().unwrap();
    let term = courses::add_term(&c, "Year 2", "Semester 1", None, None).unwrap();
    let input = CourseInput {
        code: "X1".into(),
        name: "X".into(),
        credits: 3.0,
        ..Default::default()
    };
    let id = courses::add_course(&c, term, &input).unwrap();
    let text = "1 | Quiz | 10% | 5 Oct 2026 | 17:00\n\
                2 | Exam | 50% | 14 Dec 2026 | 1730\n\
                Week 5 | Report | 20% | 1 Oct 2026 | 9 Oct 2026 | evening";
    let added = add_table(&c, id, text, None).unwrap();
    assert_eq!(added.rows.len(), 3);
    assert_eq!(
        added.unused,
        [
            "\u{201c}Exam\u{201d}: \u{201c}1730\u{201d}",
            "\u{201c}Report\u{201d}: \u{201c}Week 5\u{201d}, \u{201c}1 Oct 2026\u{201d}, \
             \u{201c}evening\u{201d} (the due date is 2026-10-09)",
        ]
    );
}

#[test]
fn a_late_paste_lands_in_the_term_and_the_total_is_left_out() {
    let c = crate::db::open_in_memory().unwrap();
    let d = |y, m, d| chrono::NaiveDate::from_ymd_opt(y, m, d);
    // a term long past, so that "the next 5 October" is never it
    let t = courses::add_term(&c, "Year 1", "Semester 1", d(2020, 9, 1), d(2020, 12, 30)).unwrap();
    let id = courses::add_course(
        &c,
        t,
        &CourseInput {
            code: "TEST1001".into(),
            name: "Testing".into(),
            credits: 3.0,
            ..CourseInput::default()
        },
    )
    .unwrap();
    let text = "Quiz 1 | 10% | 5 Oct\nExam | 90% | 15 Dec\nGrand total | 100%";
    assert_eq!(add_table(&c, id, text, None).unwrap().rows.len(), 2);
    let due: Vec<_> = courses::assessments(&c, id)
        .unwrap()
        .into_iter()
        .map(|a| a.due[..10].to_owned())
        .collect();
    assert_eq!(due, ["2020-10-05", "2020-12-15"]);
    // a real piece of work with the word in it still needs its date
    assert!(add_table(&c, id, "Total station survey | 100%", None).is_err());
}
