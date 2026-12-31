//! Two in-memory databases passing operations both ways (the vault and its courier come later).

use rusqlite::Connection;

use super::capture::{TABLES, columns, local_setting};
use super::*;
use crate::courses::{self, AssessmentInput, CourseInput};
use crate::db;

fn device(name: &str) -> Connection {
    let c = db::open_in_memory().unwrap();
    install(&c).unwrap();
    let _ = name;
    c
}

/// Everything that syncs, as text, for "both ended the same".
pub(super) fn dump(c: &Connection) -> String {
    let mut out = String::new();
    for (t, pk) in TABLES {
        let cols = columns(c, t).unwrap();
        let mut st = c
            .prepare(&format!("SELECT * FROM {t} ORDER BY {pk}"))
            .unwrap();
        let mut rows = st.query([]).unwrap();
        while let Some(r) = rows.next().unwrap() {
            let vals: Vec<String> = (0..cols.len())
                .map(|i| format!("{:?}", r.get::<_, rusqlite::types::Value>(i).unwrap()))
                .collect();
            if t == "settings" && local_setting(&r.get::<_, String>(0).unwrap()) {
                continue;
            }
            out += &[t, " ", &vals.join("|"), "\n"].concat();
        }
    }
    out
}

/// Sends what `from` changed to `to` (as a later file read would), at time `ms`.
fn send(from: &Connection, from_id: &str, to: &Connection, to_id: &str, ms: u64) -> Vec<Conflict> {
    let ops = flush(from, from_id, ms).unwrap();
    apply(to, &ops, to_id).unwrap()
}

fn course(c: &Connection, term: i64, code: &str) -> i64 {
    let input = CourseInput {
        code: code.into(),
        name: "Structures".into(),
        credits: 3.0,
        ..Default::default()
    };
    courses::add_course(c, term, &input).unwrap()
}

#[test]
fn edits_on_two_devices_merge_per_field() {
    let (a, b) = (device("a"), device("b"));
    let term = courses::add_term(&a, "Year 1", "學期一", None, None).unwrap();
    let id = course(&a, term, "CIVL2101");
    send(&a, "aaaa", &b, "bbbb", 1_000);
    assert_eq!(dump(&a), dump(&b), "the new device has the course");

    // different fields of one row: both kept
    a.execute("UPDATE courses SET target = 80 WHERE id = ?1", [id])
        .unwrap();
    b.execute(
        "UPDATE courses SET name = 'Structural Analysis' WHERE id = ?1",
        [id],
    )
    .unwrap();
    assert_eq!(send(&a, "aaaa", &b, "bbbb", 2_000), vec![]);
    assert_eq!(send(&b, "bbbb", &a, "aaaa", 2_100), vec![]);
    assert_eq!(dump(&a), dump(&b));
    assert_eq!(courses::course(&a, id).unwrap().target, Some(80));

    // the same field: the newer edit wins on both, and each side lists the conflict
    a.execute("UPDATE courses SET credits = 4 WHERE id = ?1", [id])
        .unwrap();
    b.execute("UPDATE courses SET credits = 6 WHERE id = ?1", [id])
        .unwrap();
    let ops_a = flush(&a, "aaaa", 3_000).unwrap();
    let ops_b = flush(&b, "bbbb", 3_500).unwrap();
    let on_b = apply(&b, &ops_a, "bbbb").unwrap();
    let on_a = apply(&a, &ops_b, "aaaa").unwrap();
    assert_eq!(dump(&a), dump(&b));
    assert_eq!(
        courses::course(&a, id).unwrap().credits,
        6.0,
        "b edited last"
    );
    assert_eq!((on_a.len(), on_b.len()), (1, 1));

    // applying the same batch twice changes nothing
    apply(&a, &ops_b, "aaaa").unwrap();
    assert_eq!(dump(&a), dump(&b));
}

#[test]
fn deletes_win_and_late_children_stay_restorable() {
    let (a, b) = (device("a"), device("b"));
    let term = courses::add_term(&a, "Year 1", "Term 1", None, None).unwrap();
    let id = course(&a, term, "CIVL2101");
    send(&a, "aaaa", &b, "bbbb", 1_000);

    // a deletes the course while b adds an assessment to it
    courses::remove_course(&a, id, false).unwrap();
    let input = AssessmentInput {
        kind: "quiz".into(),
        title: "Quiz 1".into(),
        weight: 10.0,
        due: "2027-03-01".into(),
        ..Default::default()
    };
    courses::add_assessment(&b, id, &input).unwrap();
    send(&a, "aaaa", &b, "bbbb", 2_000);
    send(&b, "bbbb", &a, "aaaa", 2_100);
    assert_eq!(dump(&a), dump(&b), "both converge without the course");
    let kept: i64 = b
        .query_row(
            "SELECT count(*) FROM sync_removed WHERE tbl = 'assessments'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(kept, 1, "b, which added it, can restore the assessment");
}

#[test]
fn a_child_before_its_parent_waits_and_clashing_names_get_a_suffix() {
    let (a, b) = (device("a"), device("b"));
    let term = courses::add_term(&a, "Year 1", "Term 1", None, None).unwrap();
    let id = course(&a, term, "CIVL2101");
    let mut ops = flush(&a, "aaaa", 1_000).unwrap();
    ops.reverse(); // the course arrives before its term
    let (course_op, term_op): (Vec<_>, Vec<_>) = ops.into_iter().partition(|o| o.t == "courses");
    apply(&b, &course_op, "bbbb").unwrap();
    let waiting: i64 = b
        .query_row("SELECT count(*) FROM sync_pending", [], |r| r.get(0))
        .unwrap();
    assert_eq!(waiting, 1);
    apply(&b, &term_op, "bbbb").unwrap();
    assert_eq!(
        dump(&a),
        dump(&b),
        "the waiting course went in once its term arrived"
    );
    assert_eq!(courses::course(&b, id).unwrap().code, "CIVL2101");

    // both add "Term 2" offline: the row with the larger id becomes "Term 2 (2)" on both
    courses::add_term(&a, "Year 1", "Term 2", None, None).unwrap();
    courses::add_term(&b, "Year 1", "Term 2", None, None).unwrap();
    let (oa, ob) = (
        flush(&a, "aaaa", 2_000).unwrap(),
        flush(&b, "bbbb", 2_000).unwrap(),
    );
    apply(&a, &ob, "aaaa").unwrap();
    apply(&b, &oa, "bbbb").unwrap();
    assert_eq!(dump(&a), dump(&b));
    let names: Vec<String> = courses::terms(&a)
        .unwrap()
        .into_iter()
        .map(|t| t.name)
        .collect();
    assert!(
        names.contains(&"Term 2".into()) && names.contains(&"Term 2 (2)".into()),
        "{names:?}"
    );
}

#[test]
fn a_hand_in_reaches_the_other_device() {
    let (a, b) = (device("a"), device("b"));
    let term = courses::add_term(&a, "Year 1", "Term 1", None, None).unwrap();
    let input = AssessmentInput {
        kind: "quiz".into(),
        title: "Quiz 1".into(),
        weight: 10.0,
        due: "2027-03-01".into(),
        ..Default::default()
    };
    let id = courses::add_assessment(&a, course(&a, term, "CIVL2101"), &input).unwrap();
    send(&a, "aaaa", &b, "bbbb", 1_000);
    crate::handin::set_url(&a, id, "https://moodle.example.edu/1").unwrap();
    let root = std::env::temp_dir().join(format!("bagel-sync-handin-{}", std::process::id()));
    std::fs::create_dir_all(&root).unwrap();
    let files = ["quiz.pdf", "code.py"].map(|n| root.join(n));
    for f in &files {
        std::fs::write(f, f.to_string_lossy().as_bytes()).unwrap();
    }
    let staged = crate::handin::stage(&root, id, &files).unwrap();
    crate::handin::record(&a, &root, id, &staged).unwrap();
    std::fs::remove_dir_all(root).unwrap();
    send(&a, "aaaa", &b, "bbbb", 2_000);
    let there = crate::handin::get(&b, id).unwrap();
    assert_eq!(there, crate::handin::get(&a, id).unwrap());
    assert_eq!(there.handed.unwrap().0, "quiz.pdf");
    assert_eq!(there.files[1].0, "code.py");
}

/// Whichever device's edit is stamped later, clearing the grade keeps what the user submitted.
#[test]
fn clearing_a_grade_keeps_work_submitted_on_the_other_device() {
    for (a_ms, b_ms) in [(2_000, 3_000), (3_000, 2_000)] {
        let (a, b) = (device("a"), device("b"));
        let term = courses::add_term(&a, "Year 1", "Term 1", None, None).unwrap();
        let id = course(&a, term, "CIVL2101");
        let input = AssessmentInput {
            kind: "quiz".into(),
            title: "Quiz 1".into(),
            weight: 10.0,
            due: "2027-03-01".into(),
            ..Default::default()
        };
        let quiz = courses::add_assessment(&a, id, &input).unwrap();
        send(&a, "aaaa", &b, "bbbb", 1_000);

        courses::set_status(&b, quiz, "submitted").unwrap();
        courses::set_final_grade(&a, id, Some("78")).unwrap();
        let (from_a, from_b) = (
            flush(&a, "aaaa", a_ms).unwrap(),
            flush(&b, "bbbb", b_ms).unwrap(),
        );
        apply(&b, &from_a, "bbbb").unwrap();
        apply(&a, &from_b, "aaaa").unwrap();
        courses::set_final_grade(&a, id, None).unwrap();
        assert_eq!(courses::assessment(&a, quiz).unwrap().status, "submitted");
    }
}

/// The notes behind a status are not conflicts of their own, and a setting's text key (stored by
/// earlier versions) doesn't hide the list.
#[test]
fn conflicts_are_listed_whatever_their_key() {
    let (a, b) = (device("a"), device("b"));
    let term = courses::add_term(&a, "Year 1", "Term 1", None, None).unwrap();
    let input = AssessmentInput {
        kind: "quiz".into(),
        title: "Quiz 1".into(),
        weight: 10.0,
        due: "2027-03-01".into(),
        ..Default::default()
    };
    let quiz = courses::add_assessment(&a, course(&a, term, "CIVL2101"), &input).unwrap();
    send(&a, "aaaa", &b, "bbbb", 1_000);

    courses::set_status(&a, quiz, "submitted").unwrap();
    courses::set_status(&b, quiz, "submitted").unwrap();
    courses::set_status(&b, quiz, "pending").unwrap();
    let from_a = flush(&a, "aaaa", 2_000).unwrap();
    let from_b = flush(&b, "bbbb", 3_000).unwrap();
    apply(&b, &from_a, "bbbb").unwrap();
    apply(&a, &from_b, "aaaa").unwrap();
    assert_eq!(dump(&a), dump(&b));
    let columns = |c: &Connection| -> Vec<String> {
        conflicts(c)
            .unwrap()
            .into_iter()
            .map(|x| x.column)
            .collect()
    };
    assert_eq!(columns(&a), ["status"]);

    a.execute(
        "INSERT INTO sync_conflicts (tbl, row_id, col, kept, lost, at) \
         VALUES ('settings', 'files.subfolders', 'value', '\"[]\"', '\"\"', '2026-10-01T10:00')",
        [],
    )
    .unwrap();
    assert_eq!(columns(&a), ["value", "status"]);
}
