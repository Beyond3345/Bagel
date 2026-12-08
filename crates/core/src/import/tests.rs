use super::*;
use crate::db;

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
    let dir = std::env::temp_dir().join(format!("bagel-import-{}", std::process::id()));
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
    let rows = parse_table(text);
    assert_eq!(rows.len(), 4);
    let ok: Vec<_> = rows.iter().filter_map(|r| r.as_ref().ok()).collect();
    assert_eq!(ok[0].weight, 10);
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
            credits: 3,
            ..Default::default()
        },
    )
    .unwrap();
    let mut confirmed: Vec<AssessmentInput> = ok.into_iter().cloned().collect();
    assert!(
        add_pasted(&c, id, &confirmed)
            .unwrap_err()
            .to_string()
            .starts_with("Row 3"),
        "no due date yet"
    );
    assert!(
        courses::assessments(&c, id).unwrap().is_empty(),
        "nothing added on refusal"
    );
    confirmed[2].due = "2026-12-14".into();
    assert_eq!(add_pasted(&c, id, &confirmed).unwrap(), 3);
}
