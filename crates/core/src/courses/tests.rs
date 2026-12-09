use super::*;
use crate::db;

fn course_input(code: &str, name: &str) -> CourseInput {
    CourseInput {
        code: code.into(),
        name: name.into(),
        credits: 3,
        ..CourseInput::default()
    }
}

fn task(kind: &str, title: &str, weight: u32, due: &str) -> AssessmentInput {
    AssessmentInput {
        kind: kind.into(),
        title: title.into(),
        weight,
        due: due.into(),
        max_score: None,
    }
}

/// README TC1, ported: courses and assessments.
#[test]
fn readme_tc1_courses_and_assessments() {
    let c = db::open_in_memory().unwrap();
    let term = add_term(&c, "Year 1", "Semester 1", None, None).unwrap();
    let comp = add_course(
        &c,
        term,
        &course_input("comp 1080abc", "Python Programming"),
    )
    .unwrap();
    let math = add_course(
        &c,
        term,
        &course_input("MATH2150ABC", "Engineering Mathematics"),
    )
    .unwrap();
    add_course(&c, term, &course_input("ELEC2620ABC", "Digital Systems")).unwrap();
    assert_eq!(courses(&c, term).unwrap().len(), 3);
    assert_eq!(course(&c, comp).unwrap().code, "COMP1080ABC");

    let dup = add_course(&c, term, &course_input("COMP1080ABC", "Again")).unwrap_err();
    assert_eq!(
        dup.to_string(),
        "Course 'COMP1080ABC' already exists in this term."
    );
    let later = add_term(&c, "Year 2", "Semester 1", None, None).unwrap();
    assert!(
        add_course(&c, later, &course_input("COMP1080ABC", "Retake")).is_ok(),
        "a retake is a new course"
    );

    let quiz = add_assessment(&c, comp, &task("quiz", "Quiz 1", 20, "2026-10-25")).unwrap();
    add_assessment(
        &c,
        comp,
        &task("project", "Group Project", 50, "2026-12-05 23:59"),
    )
    .unwrap();
    assert_eq!(assessment(&c, quiz).unwrap().due, "2026-10-25T23:59");
    let over =
        add_assessment(&c, comp, &task("exam", "Overweight Exam", 40, "2026-12-15")).unwrap_err();
    assert!(
        over.to_string()
            .starts_with("The weights would add up to 110%. This course already has 70%")
    );
    assert!(add_assessment(&c, 9999, &task("quiz", "Ghost Task", 10, "2026-12-10")).is_err());

    let listed = assessments(&c, comp).unwrap();
    assert_eq!(listed.len(), 2);
    assert!(
        listed
            .iter()
            .all(|a| (a.max_score - 100.0).abs() < f64::EPSILON
                && a.status == "pending"
                && a.score.is_none())
    );

    let busy = remove_course(&c, comp).unwrap_err();
    assert_eq!(
        busy.to_string(),
        "Course 'COMP1080ABC' still has assessments. Remove them first."
    );
    assert!(remove_assessment(&c, 999).is_err());
    remove_assessment(&c, quiz).unwrap();
    remove_course(&c, math).unwrap();
    assert_eq!(courses(&c, term).unwrap().len(), 2);
    assert!(remove_term(&c, term).is_err());
}

#[test]
fn marks_and_standing() {
    let c = db::open_in_memory().unwrap();
    let term = add_term(&c, "Year 2", "Semester 1", None, None).unwrap();
    let id = add_course(
        &c,
        term,
        &CourseInput {
            target: Some(80),
            ..course_input("CIVL2101", "Structures")
        },
    )
    .unwrap();
    let a = add_assessment(&c, id, &task("assignment", "Truss", 15, "2026-12-11")).unwrap();
    let b = add_assessment(&c, id, &task("test", "Midterm", 20, "2026-11-01")).unwrap();
    add_assessment(&c, id, &task("exam", "Final", 65, "2026-12-21")).unwrap();
    assert!(set_score(&c, a, Some(101.0)).is_err());
    set_score(&c, a, Some(70.0)).unwrap();
    set_score(&c, b, Some(80.0)).unwrap();
    assert_eq!(assessment(&c, a).unwrap().status, "graded");
    let s = standing(&c, id).unwrap();
    assert!((s.banked - 26.5).abs() < 1e-9 && (s.needed.unwrap() - 82.307).abs() < 1e-3);
    set_score(&c, a, None).unwrap();
    assert_eq!(assessment(&c, a).unwrap().status, "submitted");
    assert!(set_status(&c, a, "graded").is_err());
    let moved = AssessmentInput {
        weight: 16,
        ..task("assignment", "Truss", 0, "2026-12-11")
    };
    assert!(update_assessment(&c, a, &moved).is_err(), "would make 101%");
    assert!(
        add_term(
            &c,
            "Year 2",
            "Bad",
            NaiveDate::from_ymd_opt(2026, 5, 1),
            NaiveDate::from_ymd_opt(2026, 1, 1)
        )
        .is_err()
    );
}

#[test]
fn do_next_lists() {
    let c = db::open_in_memory().unwrap();
    let term = add_term(&c, "Year 2", "Semester 1", None, None).unwrap();
    let id = add_course(&c, term, &course_input("CIVL2305", "Hydraulics")).unwrap();
    add_assessment(&c, id, &task("quiz", "Quiz 4", 5, "2026-12-09")).unwrap();
    add_assessment(&c, id, &task("exam", "Final", 50, "2026-12-21")).unwrap();
    let late = add_assessment(&c, id, &task("assignment", "Sheet 9", 0, "2026-12-05")).unwrap();
    let done = add_assessment(&c, id, &task("lab", "Lab", 10, "2026-12-10")).unwrap();
    set_status(&c, done, "submitted").unwrap();
    let now = NaiveDateTime::parse_from_str("2026-12-08T22:00", "%Y-%m-%dT%H:%M").unwrap();
    let n = crate::next::do_next(&c, term, now).unwrap();
    assert_eq!(n.overdue.iter().map(|a| a.id).collect::<Vec<_>>(), [late]);
    assert_eq!(
        n.ranked
            .iter()
            .map(|r| r.assessment.title.as_str())
            .collect::<Vec<_>>(),
        ["Quiz 4", "Final"]
    );
}

#[test]
fn terms_are_re_dated_with_an_exam_period_inside() {
    let c = db::open_in_memory().unwrap();
    let d = |m, day| NaiveDate::from_ymd_opt(2027, m, day);
    let id = add_term(&c, "Year 1", "Term 1", d(2, 22), d(6, 18)).unwrap();
    let mut t = TermInput {
        year: "Year 1".into(),
        name: "Spring".into(),
        starts: d(2, 22),
        ends: d(6, 18),
        exams: d(6, 1).zip(d(6, 20)),
    };
    assert!(
        update_term(&c, id, &t).is_err(),
        "exams past the term's end"
    );
    t.exams = d(6, 1).zip(d(6, 18));
    update_term(&c, id, &t).unwrap();
    let got = &terms(&c).unwrap()[0];
    assert_eq!((got.name.as_str(), got.exams), ("Spring", t.exams));
}
