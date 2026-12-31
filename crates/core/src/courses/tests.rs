use super::*;
use crate::db;

fn course_input(code: &str, name: &str) -> CourseInput {
    CourseInput {
        code: code.into(),
        name: name.into(),
        credits: 3.0,
        ..CourseInput::default()
    }
}

fn task(kind: &str, title: &str, weight: f64, due: &str) -> AssessmentInput {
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

    let quiz = add_assessment(&c, comp, &task("quiz", "Quiz 1", 20.0, "2026-10-25")).unwrap();
    add_assessment(
        &c,
        comp,
        &task("project", "Group Project", 50.0, "2026-12-05 23:59"),
    )
    .unwrap();
    assert_eq!(assessment(&c, quiz).unwrap().due, "2026-10-25T23:59");
    let over = add_assessment(
        &c,
        comp,
        &task("exam", "Overweight Exam", 40.0, "2026-12-15"),
    )
    .unwrap_err();
    assert!(
        over.to_string()
            .starts_with("The weights would add up to 110%. This course already has 70%")
    );
    assert!(add_assessment(&c, 9999, &task("quiz", "Ghost Task", 10.0, "2026-12-10")).is_err());

    let listed = assessments(&c, comp).unwrap();
    assert_eq!(listed.len(), 2);
    assert!(
        listed
            .iter()
            .all(|a| (a.max_score - 100.0).abs() < f64::EPSILON
                && a.status == "pending"
                && a.score.is_none())
    );

    let busy = remove_course(&c, comp, false).unwrap_err();
    assert_eq!(
        busy.to_string(),
        "COMP1080ABC still has 2 assessments. Remove them first."
    );
    assert!(remove_assessment(&c, 999).is_err());
    remove_assessment(&c, quiz).unwrap();
    remove_course(&c, math, false).unwrap();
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
    let a = add_assessment(&c, id, &task("assignment", "Truss", 15.0, "2026-12-11")).unwrap();
    let b = add_assessment(&c, id, &task("test", "Midterm", 20.0, "2026-11-01")).unwrap();
    add_assessment(&c, id, &task("exam", "Final", 65.0, "2026-12-21")).unwrap();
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
        weight: 16.0,
        ..task("assignment", "Truss", 0.0, "2026-12-11")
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
    add_assessment(&c, id, &task("quiz", "Quiz 4", 5.0, "2026-12-09")).unwrap();
    add_assessment(&c, id, &task("exam", "Final", 50.0, "2026-12-21")).unwrap();
    let late = add_assessment(&c, id, &task("assignment", "Sheet 9", 0.0, "2026-12-05")).unwrap();
    let done = add_assessment(&c, id, &task("lab", "Lab", 10.0, "2026-12-10")).unwrap();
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

#[test]
fn remove_course_with_its_assessments() {
    let c = db::open_in_memory().unwrap();
    let term = add_term(&c, "Year 1", "Semester 1", None, None).unwrap();
    let id = add_course(&c, term, &course_input("ELEC1010", "Circuits")).unwrap();
    for title in ["Quiz 1", "Lab 1"] {
        let a = AssessmentInput {
            kind: "quiz".into(),
            title: title.into(),
            weight: 10.0,
            due: "2026-10-01".into(),
            max_score: None,
        };
        add_assessment(&c, id, &a).unwrap();
    }
    assert_eq!(assessment_count(&c, id).unwrap(), 2);
    assert!(remove_course(&c, id, false).is_err());
    remove_course(&c, id, true).unwrap();
    assert_eq!(courses(&c, term).unwrap(), Vec::new());
    let left: i64 = c
        .query_row("SELECT count(*) FROM assessments", [], |r| r.get(0))
        .unwrap();
    assert_eq!(left, 0);
}

#[test]
fn projects_run_across_terms_with_unweighted_deadlines() {
    let c = db::open_in_memory().unwrap();
    let term = add_term(&c, "Year 1", "Semester 1", None, None).unwrap();
    add_course(&c, term, &course_input("COMP1080", "Python")).unwrap();
    let robocon = add_project(&c, "project", " Robocon ", None, None).unwrap();
    add_project(&c, "society", "粵語", None, None).unwrap();
    assert!(
        add_project(&c, "project", "robocon", None, None).is_err(),
        "names are unique"
    );
    assert!(add_project(&c, "club", "Chess", None, None).is_err());

    let p = course(&c, robocon).unwrap();
    assert!(p.is_project() && p.short() == "Robocon" && p.credits == 0.0);
    assert_eq!(
        courses(&c, term).unwrap().len(),
        1,
        "projects are in no term"
    );
    assert_eq!(projects(&c).unwrap().len(), 2);

    let deadline = AssessmentInput {
        kind: "project".into(),
        title: "Robot design report".into(),
        weight: 0.0,
        due: "2026-12-20".into(),
        max_score: None,
    };
    add_assessment(&c, robocon, &deadline).unwrap();
    let due = term_assessments(&c, term).unwrap();
    assert_eq!(due.len(), 1, "a project's deadline shows with every term");

    let now = chrono::NaiveDate::from_ymd_opt(2026, 12, 10)
        .unwrap()
        .and_hms_opt(9, 0, 0)
        .unwrap();
    let next = crate::next::do_next(&c, term, now).unwrap();
    assert!(
        next.ranked[0].score > 0.0,
        "unweighted deadlines still rank"
    );

    set_archived(&c, robocon, true).unwrap();
    assert_eq!(term_assessments(&c, term).unwrap(), []);
    assert_eq!(projects(&c).unwrap()[1].id, robocon, "kept, at the end");
    set_archived(&c, robocon, false).unwrap();
    assert_eq!(term_assessments(&c, term).unwrap().len(), 1);

    // importance has no 100% cap, a Critical deadline beats a Low one on the same day, and
    // the last three days double a deadline's score
    let at = |title: &str, weight: f64, due: &str| {
        let d = AssessmentInput {
            kind: "project".into(),
            title: title.into(),
            weight,
            due: due.into(),
            max_score: None,
        };
        add_assessment(&c, robocon, &d).unwrap()
    };
    at("Low", 5.0, "2026-12-20");
    let critical = at("Critical", 40.0, "2026-12-20");
    at("Critical 2", 40.0, "2026-12-21");
    at("Critical 3", 40.0, "2026-12-22");
    let ranked = crate::next::do_next(&c, term, now).unwrap().ranked;
    let pos = |t: &str| ranked.iter().position(|r| r.assessment.title == t).unwrap();
    assert!(pos("Critical") < pos("Low"));
    let score_of = |id| ranked.iter().find(|r| r.assessment.id == id).unwrap().score;
    let later = crate::next::do_next(&c, term, now + chrono::Duration::days(8)).unwrap();
    let near = later
        .ranked
        .iter()
        .find(|r| r.assessment.id == critical)
        .unwrap()
        .score;
    // due 23:59: 10.6 days left, 40/10.6 ≈ 3.8; 2.6 days left, 40/2.6 × 2 ≈ 30.5
    assert!(
        score_of(critical) < 4.0 && near > 30.0,
        "{} {near}",
        score_of(critical)
    );

    let mut input = input_of(&p);
    input.name = "Robocon 2027".into();
    update_course(&c, robocon, &input).unwrap();
    assert_eq!(course(&c, robocon).unwrap().name, "Robocon 2027");
}

#[test]
fn a_course_and_its_final_grade_are_saved_together() {
    let c = db::open_in_memory().unwrap();
    let term = TermInput {
        year: "Year 1".into(),
        name: "Semester 1".into(),
        ..TermInput::default()
    };
    crate::study::first_run(&c, grades::Scale::FourThree, &[term]).unwrap();
    let term = terms(&c).unwrap()[0].id;
    let id = add_course(&c, term, &course_input("AA100", "Statics")).unwrap();
    let renamed = course_input("AA100", "Dynamics");
    assert!(save_course(&c, id, &renamed, Some("Z")).is_err());
    assert_eq!(course(&c, id).unwrap().name, "Statics", "nothing kept");
    save_course(&c, id, &renamed, Some("b+")).unwrap();
    let got = course(&c, id).unwrap();
    assert_eq!(
        (got.name.as_str(), got.grade.as_deref()),
        ("Dynamics", Some("B+"))
    );
    // a grade from an earlier grading system doesn't block editing the rest
    crate::study::set_scale(&c, grades::Scale::Seven).unwrap();
    save_course(&c, id, &course_input("AA100", "Statics 2"), Some("B+")).unwrap();
    assert_eq!(course(&c, id).unwrap().grade.as_deref(), Some("B+"));
}

#[test]
fn clearing_a_final_grade_puts_back_only_what_it_submitted() {
    let c = db::open_in_memory().unwrap();
    let term = add_term(&c, "Year 1", "Semester 1", None, None).unwrap();
    let id = add_course(&c, term, &course_input("AA100", "Statics")).unwrap();
    let add =
        |title: &str| add_assessment(&c, id, &task("quiz", title, 10.0, "2026-10-01")).unwrap();
    let [waiting, sent, marked, later, handed] =
        ["Waiting", "Sent", "Marked", "Later", "Handed"].map(add);
    set_status(&c, sent, "submitted").unwrap();
    set_score(&c, marked, Some(70.0)).unwrap();
    let status = |a| assessment(&c, a).unwrap().status;

    set_final_grade(&c, id, Some("78")).unwrap();
    assert_eq!(status(waiting), "submitted");
    // the user says so themselves while the grade is there
    set_status(&c, later, "pending").unwrap();
    set_status(&c, later, "submitted").unwrap();
    c.execute(
        "UPDATE assessments SET handed_file = 'quiz.pdf', handed_at = '2026-10-01T10:00' WHERE id = ?1",
        [handed],
    )
    .unwrap();
    set_final_grade(&c, id, None).unwrap();
    assert_eq!(
        [waiting, sent, marked, later, handed].map(status),
        ["pending", "submitted", "graded", "submitted", "submitted"]
    );
    // and again
    set_final_grade(&c, id, Some("80")).unwrap();
    set_final_grade(&c, id, None).unwrap();
    assert_eq!(
        (status(waiting), status(sent)),
        ("pending".into(), "submitted".into())
    );
}

/// The user's later "not submitted" outweighs an old hand-in, a new hand-in outweighs that.
#[test]
fn clearing_a_final_grade_goes_by_the_latest_hand_in() {
    let c = db::open_in_memory().unwrap();
    let term = add_term(&c, "Year 1", "Semester 1", None, None).unwrap();
    let id = add_course(&c, term, &course_input("AA100", "Statics")).unwrap();
    let a = add_assessment(&c, id, &task("quiz", "Quiz", 10.0, "2026-10-01")).unwrap();
    let hand_in = |at: &str| {
        c.execute(
            "UPDATE assessments SET handed_file = 'quiz.pdf', handed_at = ?2, \
             status = 'submitted' WHERE id = ?1",
            params![a, at],
        )
        .unwrap();
    };
    let status = || assessment(&c, a).unwrap().status;

    hand_in("2026-10-01T10:00");
    set_status(&c, a, "pending").unwrap();
    set_final_grade(&c, id, Some("70")).unwrap();
    assert_eq!(status(), "submitted");
    set_final_grade(&c, id, None).unwrap();
    assert_eq!(status(), "pending");

    set_final_grade(&c, id, Some("70")).unwrap();
    hand_in("2026-10-02T10:00");
    set_final_grade(&c, id, None).unwrap();
    assert_eq!(status(), "submitted");
}

#[test]
fn saving_an_unchanged_final_grade_keeps_the_statuses() {
    let c = db::open_in_memory().unwrap();
    let term = add_term(&c, "Year 1", "Semester 1", None, None).unwrap();
    let id = add_course(&c, term, &course_input("AA100", "Statics")).unwrap();
    let a = add_assessment(&c, id, &task("quiz", "Quiz", 10.0, "2026-10-01")).unwrap();
    set_final_grade(&c, id, Some("78")).unwrap();
    set_status(&c, a, "pending").unwrap();
    save_course(&c, id, &course_input("AA100", "Renamed"), Some("78")).unwrap();
    assert_eq!(assessment(&c, a).unwrap().status, "pending");
}

#[test]
fn over_100_after_a_merge_can_still_be_edited() {
    let c = db::open_in_memory().unwrap();
    let term = add_term(&c, "Year 1", "Semester 1", None, None).unwrap();
    let id = add_course(&c, term, &course_input("AA100", "Statics")).unwrap();
    let a = add_assessment(&c, id, &task("exam", "A", 60.0, "2026-12-01")).unwrap();
    let b = add_assessment(&c, id, &task("exam", "B", 40.0, "2026-12-02")).unwrap();
    // merged from another device
    c.execute("UPDATE assessments SET weight = 60 WHERE id = ?1", [b])
        .unwrap();
    update_assessment(&c, a, &task("exam", "A renamed", 60.0, "2026-12-03")).unwrap();
    update_assessment(&c, a, &task("exam", "A", 50.0, "2026-12-03")).unwrap();
    assert!(update_assessment(&c, a, &task("exam", "A", 55.0, "2026-12-03")).is_err());
}

#[test]
fn years_and_terms_make_sense() {
    let c = db::open_in_memory().unwrap();
    for (year, name) in [
        ("Year 2", "Semester 1"),
        ("Foundation", "Summer 2027"),
        ("2026/27", "3"),
        ("2027", "Term 2"),
        ("Year 1", "Fall 26"),
        ("Year 1", "Term 2510"),
    ] {
        add_term(&c, year, name, None, None).unwrap();
    }
    for (year, name) in [
        ("-5", "Semester 1"),
        ("Year 99999", "Semester 1"),
        ("0", "Semester 1"),
        ("Year 3", "Semester -1"),
        ("Year 3", "26"),
        ("Year 3", "Fall 99999"),
    ] {
        assert!(
            add_term(&c, year, name, None, None).is_err(),
            "{year} {name}"
        );
    }
}

#[test]
fn the_latest_year_is_one_with_dates() {
    let c = db::open_in_memory().unwrap();
    let d = |y, m, d| chrono::NaiveDate::from_ymd_opt(y, m, d);
    add_term(&c, "Year 1", "Semester 1", None, None).unwrap();
    assert_eq!(latest_year(&terms(&c).unwrap()), Some("Year 1"));
    // an old year's folder, imported without dates, sorts last but isn't the latest
    add_term(&c, "Year 2", "Semester 1", d(2026, 9, 1), d(2026, 12, 30)).unwrap();
    assert_eq!(latest_year(&terms(&c).unwrap()), Some("Year 2"));
}

#[test]
fn new_ones_get_a_colour_their_neighbours_lack() {
    let c = db::open_in_memory().unwrap();
    let hue = |id| course(&c, id).unwrap().hue.unwrap();
    let ids: Vec<i64> = ["Robocon", "Choir", "Chess"]
        .map(|n| add_project(&c, "society", n, None, None).unwrap())
        .to_vec();
    assert_eq!(
        [hue(ids[0]), hue(ids[1]), hue(ids[2])],
        ["blue", "teal", "orange"]
    );
    // a chosen colour stays, and one that was given up is free again
    let red = add_project(&c, "society", "Debate", None, Some("red")).unwrap();
    colour_new(&c, red).unwrap();
    assert_eq!(hue(red), "red");
    remove_course(&c, ids[1], false).unwrap();
    let next = add_project(&c, "society", "Rowing", None, None).unwrap();
    assert_eq!(hue(next), "teal");
}

#[test]
fn work_added_to_a_finished_course_counts_as_handed_in() {
    let c = db::open_in_memory().unwrap();
    let term = add_term(&c, "Year 1", "Semester 1", None, None).unwrap();
    let id = add_course(&c, term, &course_input("AA100", "Statics")).unwrap();
    set_final_grade(&c, id, Some("70")).unwrap();
    let a = add_assessment(&c, id, &task("quiz", "Quiz", 10.0, "2020-10-01")).unwrap();
    assert_eq!(assessment(&c, a).unwrap().status, "submitted");
    // the grade was a slip: the work waits again
    set_final_grade(&c, id, None).unwrap();
    assert_eq!(assessment(&c, a).unwrap().status, "pending");
}

#[test]
fn a_course_taken_twice_is_named_with_its_term() {
    let c = db::open_in_memory().unwrap();
    let first = add_term(&c, "Year 1", "Semester 1", None, None).unwrap();
    let second = add_term(&c, "Year 2", "Semester 1", None, None).unwrap();
    let failed = add_course(&c, first, &course_input("MATH1010", "Calculus")).unwrap();
    let other = add_course(&c, first, &course_input("AA100", "Statics")).unwrap();
    let again = add_course(&c, second, &course_input("MATH1010", "Calculus")).unwrap();
    let project = add_project(&c, "project", "Robocon", None, None).unwrap();
    let names = names(&c).unwrap();
    assert_eq!(names[&failed], "MATH1010 \u{b7} Year 1 Semester 1");
    assert_eq!(names[&again], "MATH1010 \u{b7} Year 2 Semester 1");
    assert_eq!((&*names[&other], &*names[&project]), ("AA100", "Robocon"));
}
