//! Rows removed and brought back, names that clash, and devices that see changes in different
//! orders: every device must end the same.

use super::tests::dump;
use super::*;
use crate::courses::{self, AssessmentInput, CourseInput, TermInput};
use crate::{db, grades, search, study};

pub(super) fn device() -> Connection {
    let c = db::open_in_memory().unwrap();
    install(&c).unwrap();
    c
}

pub(super) fn course(c: &Connection, term: i64, code: &str) -> i64 {
    let input = CourseInput {
        code: code.into(),
        name: "Hydraulics".into(),
        credits: 3,
        ..Default::default()
    };
    courses::add_course(c, term, &input).unwrap()
}

fn quiz(c: &Connection, course: i64) -> i64 {
    let input = AssessmentInput {
        kind: "quiz".into(),
        title: "Quiz 1".into(),
        weight: 10,
        due: "2027-03-01".into(),
        ..Default::default()
    };
    courses::add_assessment(c, course, &input).unwrap()
}

pub(super) fn removed_id(c: &Connection, table: &str) -> i64 {
    let all = removed(c).unwrap();
    all.iter().find(|r| r.1 == table).unwrap().0
}

fn grades_of(c: &Connection) -> Vec<String> {
    let bands = study::bands(c).unwrap();
    bands.into_iter().map(|b| b.grade).collect()
}

pub(super) fn bands_of(c: &Connection) -> String {
    format!("{:?}", study::bands(c).unwrap())
}

#[test]
fn a_new_grading_scale_arrives_whole() {
    let (a, b) = (device(), device());
    let term = TermInput {
        year: "Year 1".into(),
        name: "Term 1".into(),
        ..Default::default()
    };
    study::first_run(&a, grades::Scale::FourThree, &[term]).unwrap();
    apply(&b, &flush(&a, "aaaa", 1_000).unwrap(), "bbbb").unwrap();
    study::set_scale(&a, grades::Scale::Four).unwrap();
    apply(&b, &flush(&a, "aaaa", 2_000).unwrap(), "bbbb").unwrap();
    assert_eq!(dump(&a), dump(&b));
    // to WAM and back: the bands were deleted everywhere, then added again
    study::set_scale(&a, grades::Scale::Wam).unwrap();
    let away = flush(&a, "aaaa", 3_000).unwrap();
    study::set_scale(&a, grades::Scale::Seven).unwrap();
    let back = flush(&a, "aaaa", 4_000).unwrap();
    let c = device();
    apply(&b, &away, "bbbb").unwrap();
    assert_eq!(grades_of(&b).len(), 0);
    apply(&b, &back, "bbbb").unwrap();
    assert_eq!(dump(&a), dump(&b));
    // the removal arriving last doesn't undo it
    apply(&c, &back, "cccc").unwrap();
    apply(&c, &away, "cccc").unwrap();
    assert_eq!(grades_of(&a), grades_of(&c));
    // an older Bagel's batch says only "set", never "brought back"
    study::set_scale(&a, grades::Scale::Wam).unwrap();
    apply(&b, &flush(&a, "aaaa", 5_000).unwrap(), "bbbb").unwrap();
    study::set_scale(&a, grades::Scale::Four).unwrap();
    let mut old = flush(&a, "aaaa", 6_000).unwrap();
    for o in &mut old {
        o.at.clear();
    }
    apply(&b, &old, "bbbb").unwrap();
    assert_eq!(dump(&a), dump(&b));
}

#[test]
fn a_restored_course_and_its_assessments_come_back_everywhere() {
    let (a, b, c) = (device(), device(), device());
    let term = courses::add_term(&a, "Year 1", "Term 1", None, None).unwrap();
    let id = course(&a, term, "AA100");
    let q = quiz(&a, id);
    let ops = flush(&a, "aaaa", 1_000).unwrap();
    for (x, name) in [(&b, "bbbb"), (&c, "cccc")] {
        apply(x, &ops, name).unwrap();
    }
    courses::remove_course(&a, id, true).unwrap();
    let gone = flush(&a, "aaaa", 2_000).unwrap();
    apply(&b, &gone, "bbbb").unwrap();
    assert_eq!(search::search(&b, "Hydraulics").unwrap().len(), 0);

    let first = restore(&b, removed_id(&b, "assessments")).unwrap_err();
    assert!(first.to_string().contains("Restore that first"));
    restore(&b, removed_id(&b, "courses")).unwrap();
    restore(&b, removed_id(&b, "assessments")).unwrap();
    assert_eq!(courses::assessment(&b, q).unwrap().course_id, id);
    assert_eq!(search::search(&b, "Hydraulics").unwrap().len(), 1);
    let back = flush(&b, "bbbb", 3_000).unwrap();
    // an edit made on the device that has it back, and reaching another before the rest does
    b.execute("UPDATE courses SET target = 75", []).unwrap();
    let edit = flush(&b, "bbbb", 4_000).unwrap();
    apply(&a, &back, "aaaa").unwrap();
    apply(&a, &edit, "aaaa").unwrap();
    assert_eq!(dump(&a), dump(&b));
    let more = quiz(&b, id);
    let added = flush(&b, "bbbb", 4_500).unwrap();
    apply(&a, &added, "aaaa").unwrap();
    apply(&c, &gone, "cccc").unwrap();
    apply(&c, &added, "cccc").unwrap();
    assert!(
        courses::assessment(&c, more).is_err(),
        "waits for its course"
    );
    apply(&c, &edit, "cccc").unwrap();
    apply(&c, &back, "cccc").unwrap();
    assert_eq!(dump(&a), dump(&c));
    assert!(removed(&c).unwrap().is_empty(), "nothing left to restore");
    // the old deletion arriving again doesn't win, a new one does
    apply(&c, &gone, "cccc").unwrap();
    assert_eq!(dump(&a), dump(&c));
    courses::remove_course(&a, id, true).unwrap();
    apply(&c, &flush(&a, "aaaa", 5_000).unwrap(), "cccc").unwrap();
    assert_eq!(dump(&a), dump(&c));
}

#[test]
fn deleting_what_a_row_only_mentions_keeps_the_row() {
    let (a, b) = (device(), device());
    let term = courses::add_term(&a, "Year 1", "Term 1", None, None).unwrap();
    let id = course(&a, term, "AA100");
    a.execute("INSERT INTO people (id, name) VALUES (9, 'Dr Sample')", [])
        .unwrap();
    apply(&b, &flush(&a, "aaaa", 1_000).unwrap(), "bbbb").unwrap();
    // b names the lecturer while a removes that person
    b.execute("UPDATE courses SET lecturer_id = 9", []).unwrap();
    a.execute("DELETE FROM people", []).unwrap();
    let (oa, ob) = (
        flush(&a, "aaaa", 2_000).unwrap(),
        flush(&b, "bbbb", 2_100).unwrap(),
    );
    apply(&a, &ob, "aaaa").unwrap();
    apply(&b, &oa, "bbbb").unwrap();
    assert_eq!(courses::course(&b, id).unwrap().code, "AA100");
    assert_eq!(dump(&a), dump(&b));
}

#[test]
fn a_clash_renames_only_the_same_term_of_the_same_year() {
    let all = [device(), device(), device()];
    let ids = ["aaaa", "bbbb", "cccc"];
    courses::add_term(&all[0], "Year 1", "Semester 1", None, None).unwrap();
    let ops = flush(&all[0], ids[0], 1_000).unwrap();
    apply(&all[1], &ops, ids[1]).unwrap();
    apply(&all[2], &ops, ids[2]).unwrap();
    for c in &all {
        courses::add_term(c, "Year 2", "Semester 1", None, None).unwrap();
    }
    // each device hears of the others in its own order, until nothing is left to say
    for round in 0..5u64 {
        let sent: Vec<Vec<Op>> = (0..3)
            .map(|i| flush(&all[i], ids[i], 2_000 + round * 100).unwrap())
            .collect();
        for i in 0..3 {
            for step in 1..3 {
                let from = if i == 1 {
                    (i + 3 - step) % 3
                } else {
                    (i + step) % 3
                };
                apply(&all[i], &sent[from], ids[i]).unwrap();
            }
        }
    }
    assert_eq!(flush(&all[0], ids[0], 9_000).unwrap().len(), 0);
    assert_eq!(dump(&all[0]), dump(&all[1]));
    assert_eq!(dump(&all[0]), dump(&all[2]));
    let mut names: Vec<(String, String)> = courses::terms(&all[0])
        .unwrap()
        .into_iter()
        .map(|t| (t.year, t.name))
        .collect();
    names.sort();
    let want = [
        ("Year 1", "Semester 1"),
        ("Year 2", "Semester 1"),
        ("Year 2", "Semester 1 (2)"),
        ("Year 2", "Semester 1 (3)"),
    ];
    assert_eq!(names, want.map(|(y, n)| (y.to_owned(), n.to_owned())));
}

#[test]
fn a_name_freed_in_the_same_batch_is_no_clash() {
    let (a, b) = (device(), device());
    let term = courses::add_term(&a, "Year 1", "Term 1", None, None).unwrap();
    let old = course(&a, term, "AA100");
    let other = course(&a, term, "AA200");
    apply(&b, &flush(&a, "aaaa", 1_000).unwrap(), "bbbb").unwrap();
    // the second course is freed first, but its change sorts after the one that takes its code
    for (code, id) in [("AA300", other), ("AA200", old)] {
        a.execute(
            "UPDATE courses SET code = ?1 WHERE id = ?2",
            rusqlite::params![code, id],
        )
        .unwrap();
    }
    let found = apply(&b, &flush(&a, "aaaa", 2_000).unwrap(), "bbbb").unwrap();
    assert_eq!((dump(&b), found), (dump(&a), vec![]));
}

#[test]
fn a_snapshot_keeps_each_fields_own_stamp_and_what_was_waiting() {
    let dir = super::tests_folder::folder("stamps");
    let (a, b, c) = (
        db::open_in_memory().unwrap(),
        db::open_in_memory().unwrap(),
        db::open_in_memory().unwrap(),
    );
    let term = courses::add_term(&a, "Year 1", "Term 1", None, None).unwrap();
    let id = course(&a, term, "AA100");
    let code = turn_on(&a, &dir, "Desk").unwrap();
    add_device(&a).unwrap();
    join(&b, &dir, &code, "Laptop").unwrap();
    run(&a).unwrap();
    // b renames the course while its folder is away; a changes another field later
    b.execute("UPDATE courses SET name = 'Hydrology'", [])
        .unwrap();
    let held = flush(&b, "bbbb", now_ms()).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(5));
    a.execute("UPDATE courses SET target = 80", []).unwrap();
    a.execute(
        "INSERT INTO sync_pending (op) VALUES (?1)",
        [r#"{"h":"000000000001-0000-dddd","t":"assessments","id":5,"set":{"title":"Early"}}"#],
    )
    .unwrap();
    add_device(&a).unwrap();
    join(&c, &dir, &code, "Tablet").unwrap();
    let waiting = "SELECT count(*) FROM sync_pending";
    assert_eq!(super::tests_folder::count(&c, waiting), 1);
    for (x, me) in [(&a, "aaaa"), (&c, "cccc")] {
        apply(x, &held, me).unwrap();
        assert_eq!(courses::course(x, id).unwrap().name, "Hydrology");
    }
    assert_eq!(dump(&a), dump(&c));
    let _ = std::fs::remove_dir_all(dir.parent().unwrap());
}

#[test]
fn an_upgrade_sends_again_what_an_older_bagel_only_deleted() {
    let c = db::open_in_memory().unwrap();
    c.execute_batch(
        "INSERT INTO grade_bands VALUES ('A', 80, 4), ('7', 85, 7), ('B', 70, 3);
         INSERT INTO sync_fields VALUES ('grade_bands', 'A', '-', 'x'), ('grade_bands', '7', '-', 'x');
         DROP TABLE sync_outbox; ALTER TABLE sync_peers DROP COLUMN got; ALTER TABLE sync_peers DROP COLUMN stuck;",
    )
    .unwrap();
    c.execute_batch(include_str!("../migrations/011_sync_safety.sql"))
        .unwrap();
    let ops = flush(&c, "aaaa", 1_000).unwrap();
    assert_eq!(ops.len(), 2);
    assert!(ops.iter().all(|o| o.at.contains_key("+") && !o.del));
}

/// Three computers doing everything in every order, through one folder. Once they stop, a few
/// rounds must leave them the same.
#[test]
fn any_order_of_edits_and_rounds_ends_the_same() {
    for seed in 1..=5u64 {
        let dir = super::tests_folder::folder(&format!("any-{seed}"));
        let mut x = seed.wrapping_mul(0x9e37_79b9_7f4a_7c15);
        let mut pick = |n: u64| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            usize::try_from(x % n).unwrap()
        };
        let all = [(); 3].map(|()| db::open_in_memory().unwrap());
        let term = TermInput {
            year: "Year 1".into(),
            name: "Term 1".into(),
            ..Default::default()
        };
        study::first_run(&all[0], grades::Scale::FourThree, &[term]).unwrap();
        let code = turn_on(&all[0], &dir, "0").unwrap();
        add_device(&all[0]).unwrap();
        join(&all[1], &dir, &code, "1").unwrap();
        let mut n = 2;
        for step in 0..150 {
            if step == 60 {
                add_device(&all[1]).unwrap();
            }
            if step == 90 {
                join(&all[2], &dir, &code, "2").unwrap();
                n = 3;
            }
            let c = &all[pick(n)];
            let one = |table: &str| -> Option<i64> {
                let sql = format!("SELECT id FROM {table} ORDER BY random() LIMIT 1");
                c.query_row(&sql, [], |r| r.get(0)).ok()
            };
            // a refusal (a name taken, a parent in use) is a normal answer here
            match pick(17) {
                0 => {
                    let _ = courses::add_term(c, "Year 1", &format!("T{}", pick(4)), None, None);
                }
                1 | 2 => {
                    let input = CourseInput {
                        code: format!("AA{}", pick(4)),
                        name: "Sample".into(),
                        credits: 3,
                        ..Default::default()
                    };
                    let _ = one("terms").map(|t| courses::add_course(c, t, &input));
                }
                3 | 4 => {
                    if let Some(id) = one("courses") {
                        quiz(c, id);
                    }
                }
                5 => {
                    let _ = one("courses").map(|id| courses::remove_course(c, id, true));
                }
                6 => {
                    let _ = one("terms").map(|id| courses::remove_term(c, id));
                }
                7 => {
                    let to = i64::try_from(pick(100)).unwrap();
                    let _ = c.execute("UPDATE courses SET target = ?1, credits = 4", [to]);
                }
                8 => {
                    if let Some((id, ..)) = removed(c).unwrap().first() {
                        let _ = restore(c, *id);
                    }
                }
                9 => {
                    let _ = one("assessments").map(|id| courses::remove_assessment(c, id));
                }
                10 => {
                    let scales = [grades::Scale::Four, grades::Scale::FourThree];
                    study::set_scale(c, scales[pick(2)]).unwrap();
                }
                // names taken from the same few, "(2)" included, so clashes meet renames
                11 => {
                    let name = ["T0", "T0 (2)", "T1", "T1 (2)"][pick(4)];
                    let id = one("terms");
                    let _ = c.execute("UPDATE terms SET name = ?1 WHERE id = ?2", (name, id));
                }
                12 => {
                    let code = ["AA0", "AA0 (2)", "AA1", "AA1 (2)"][pick(4)];
                    let id = one("courses");
                    let _ = c.execute("UPDATE courses SET code = ?1 WHERE id = ?2", (code, id));
                }
                13 => {
                    let title = ["S0", "S0 (2)", "S1", "S1 (2)"][pick(4)];
                    let _ = match one("cv_sections").filter(|_| pick(2) == 0) {
                        Some(id) => crate::cv::update_section(c, id, title, false),
                        None => crate::cv::add_section(c, title, "entries", false).map(drop),
                    };
                }
                _ => {
                    run(c).unwrap();
                }
            }
        }
        for _ in 0..6 {
            for c in &all {
                let r = run(c).unwrap();
                assert!(r.lost.is_empty() && r.late.is_empty(), "{r:?}");
            }
        }
        assert_eq!(dump(&all[0]), dump(&all[1]), "seed {seed}");
        assert_eq!(dump(&all[0]), dump(&all[2]), "seed {seed}");
        let scale = study::scale(&all[0]).unwrap().unwrap();
        assert_eq!(bands_of(&all[0]), format!("{:?}", scale.preset_bands()));
        assert_eq!(
            super::tests_folder::count(&all[0], "SELECT count(*) FROM sync_pending"),
            0
        );
        let _ = std::fs::remove_dir_all(dir.parent().unwrap());
    }
}
