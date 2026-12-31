//! Changes that cross on their way: a name given up while another row takes it, an edit of a row
//! being restored elsewhere, and two new grading scales.

use super::tests::dump;
use super::tests_folder::count;
use super::tests_rows::{bands_of, course, device, removed_id};
use super::*;
use crate::courses::{self, TermInput};
use crate::{db, grades, study};

#[test]
fn a_name_the_arriving_row_gives_up_is_not_free_yet() {
    let dir = super::tests_folder::folder("free-name");
    let (a, b) = (db::open_in_memory().unwrap(), db::open_in_memory().unwrap());
    let code = turn_on(&a, &dir, "Desk").unwrap();
    add_device(&a).unwrap();
    join(&b, &dir, &code, "Laptop").unwrap();
    let add = |c: &Connection, id: i64, name: &str| {
        c.execute(
            "INSERT INTO terms (id, year, name) VALUES (?1, 'Year 1', ?2)",
            rusqlite::params![id, name],
        )
        .unwrap();
    };
    add(&a, 10, "Semester 1");
    add(&a, 20, "Semester 1 (2)");
    run(&a).unwrap();
    run(&b).unwrap();
    // a gives the second one the plain name while b, with a larger id, takes it too
    courses::remove_term(&a, 10).unwrap();
    a.execute("UPDATE terms SET name = 'Semester 1' WHERE id = 20", [])
        .unwrap();
    courses::remove_term(&b, 10).unwrap();
    add(&b, 30, "Semester 1");
    for _ in 0..3 {
        run(&a).unwrap();
        run(&b).unwrap();
    }
    add(&a, 40, "Later");
    run(&a).unwrap();
    assert_eq!(run(&b).unwrap().waiting, 0);
    assert_eq!(dump(&a), dump(&b));
    assert_eq!(courses::terms(&b).unwrap().len(), 3);
    let _ = std::fs::remove_dir_all(dir.parent().unwrap());
}

/// a deletes a course, b restores it, and c, which heard of neither, edits it last.
#[test]
fn an_edit_dropped_by_a_restore_is_listed() {
    // the order c hears of the others in
    for restore_first in [false, true] {
        let (a, b, c) = (device(), device(), device());
        let term = courses::add_term(&a, "Year 1", "Term 1", None, None).unwrap();
        let id = course(&a, term, "AA100");
        let ops = flush(&a, "aaaa", 1_000).unwrap();
        apply(&b, &ops, "bbbb").unwrap();
        apply(&c, &ops, "cccc").unwrap();
        courses::remove_course(&a, id, true).unwrap();
        let gone = flush(&a, "aaaa", 2_000).unwrap();
        apply(&b, &gone, "bbbb").unwrap();
        restore(&b, removed_id(&b, "courses")).unwrap();
        let back = flush(&b, "bbbb", 3_000).unwrap();
        c.execute("UPDATE courses SET target = 91", []).unwrap();
        let edit = flush(&c, "cccc", 4_000).unwrap();
        apply(&a, &back, "aaaa").unwrap();
        apply(&a, &edit, "aaaa").unwrap();
        apply(&b, &edit, "bbbb").unwrap();
        for ops in if restore_first {
            [&back, &gone]
        } else {
            [&gone, &back]
        } {
            apply(&c, ops, "cccc").unwrap();
        }
        assert_eq!(dump(&a), dump(&b));
        assert_eq!(dump(&a), dump(&c));
        for x in [&a, &b, &c] {
            let all = conflicts(x).unwrap();
            assert_eq!(all.len(), 1, "{all:?}");
            assert_eq!(
                (all[0].column.as_str(), all[0].replaced.as_str()),
                ("target", "91")
            );
        }
    }
}

#[test]
fn two_new_grading_scales_leave_one_set_of_bands() {
    use grades::Scale::{Four, FourThree, Seven};
    let term = TermInput {
        year: "Year 1".into(),
        name: "Term 1".into(),
        ..Default::default()
    };
    // the last at the same time, as when both follow a third computer's fast clock; the first
    // also after a change back and forth, which leaves old removals behind
    for (sa, sb, at) in [
        (Four, Seven, 4_100),
        (Seven, Four, 4_100),
        (Seven, Four, 4_000),
    ] {
        let (a, b) = (device(), device());
        study::first_run(&a, FourThree, std::slice::from_ref(&term)).unwrap();
        apply(&b, &flush(&a, "aaaa", 1_000).unwrap(), "bbbb").unwrap();
        for (ms, s) in [(2_000, Four), (3_000, FourThree)] {
            study::set_scale(&a, s).unwrap();
            apply(&b, &flush(&a, "aaaa", ms).unwrap(), "bbbb").unwrap();
        }
        study::set_scale(&a, sa).unwrap();
        study::set_scale(&b, sb).unwrap();
        let (oa, ob) = (
            flush(&a, "aaaa", 4_000).unwrap(),
            flush(&b, "bbbb", at).unwrap(),
        );
        // edited by the one whose scale doesn't win
        study::set_band(&a, "F", 10.0, 0.0).unwrap();
        let edit = flush(&a, "aaaa", 5_000).unwrap();
        apply(&a, &ob, "aaaa").unwrap();
        apply(&b, &oa, "bbbb").unwrap();
        apply(&b, &edit, "bbbb").unwrap();
        for x in [&a, &b] {
            assert_eq!(study::scale(x).unwrap(), Some(sb));
            assert_eq!(bands_of(x), format!("{:?}", sb.preset_bands()));
        }
    }
}

/// A folder's own bands for the system in use, while another computer changes the system: one of the
/// two wins whole, never a mix of their bands.
#[test]
fn imported_bands_go_with_their_scale() {
    use crate::grades::Scale::{FourThree, Seven};
    let mut own = FourThree.preset_bands();
    (own[0].from, own[0].points) = (92.0, 4.2);
    for (at_a, at_b) in [(3_000, 2_000), (2_000, 3_000)] {
        let (a, b) = (device(), device());
        study::use_grading(&a, FourThree, &FourThree.preset_bands()).unwrap();
        apply(&b, &flush(&a, "aaaa", 1_000).unwrap(), "bbbb").unwrap();
        study::use_grading(&a, FourThree, &own).unwrap();
        study::set_scale(&b, Seven).unwrap();
        let oa = flush(&a, "aaaa", at_a).unwrap();
        let ob = flush(&b, "bbbb", at_b).unwrap();
        apply(&a, &ob, "aaaa").unwrap();
        apply(&b, &oa, "bbbb").unwrap();
        let (scale, bands) = if at_a > at_b {
            (FourThree, own.clone())
        } else {
            (Seven, Seven.preset_bands())
        };
        for x in [&a, &b] {
            assert_eq!(study::scale(x).unwrap(), Some(scale));
            assert_eq!(bands_of(x), format!("{bands:?}"));
        }
    }
}

const IDS: [&str; 3] = ["aaaa", "bbbb", "cccc"];

/// Everyone sends what changed and hears of the others, until nothing is left to say.
fn settle(all: &[Connection], from: u64) {
    for round in 0..4 {
        let sent: Vec<Vec<Op>> = (0..all.len())
            .map(|i| flush(&all[i], IDS[i], from + round).unwrap())
            .collect();
        for (i, c) in all.iter().enumerate() {
            for ops in sent.iter().enumerate().filter(|s| s.0 != i) {
                apply(c, ops.1, IDS[i]).unwrap();
            }
        }
    }
    for c in all {
        assert_eq!(dump(&all[0]), dump(c));
        assert_eq!(super::apply::pending(c).unwrap(), vec![]);
    }
}

/// A term and its course are removed; a brings back the course while b removes the term, and c
/// brings back the term. Each hears of the others in its own order.
#[test]
fn a_row_dropped_with_its_parent_is_dropped_everywhere() {
    let all = [device(), device(), device()];
    let [a, b, c] = &all;
    let term = courses::add_term(a, "Year 1", "Term 1", None, None).unwrap();
    let id = course(a, term, "AA100");
    settle(&all, 1_000);
    courses::remove_course(c, id, true).unwrap();
    settle(&all, 2_000);
    restore(a, removed_id(a, "courses")).unwrap();
    super::tests_rows::quiz(a, id);
    let from_a = flush(a, IDS[0], 3_000).unwrap();
    courses::remove_term(b, term).unwrap();
    let from_b = flush(b, IDS[1], 4_000).unwrap();
    apply(c, &from_b, IDS[2]).unwrap();
    restore(c, removed_id(c, "terms")).unwrap();
    let from_c = flush(c, IDS[2], 5_000).unwrap();
    apply(a, &from_c, IDS[0]).unwrap();
    apply(a, &from_b, IDS[0]).unwrap();
    apply(b, &from_a, IDS[1]).unwrap();
    assert_eq!(
        super::apply::pending(b).unwrap(),
        vec![],
        "gone, not waiting"
    );
    apply(b, &from_c, IDS[1]).unwrap();
    apply(c, &from_a, IDS[2]).unwrap();
    settle(&all, 6_000);
}

#[test]
fn a_clashing_code_and_a_deleted_lecturer_keep_both_courses() {
    let all = [device(), device()];
    let [a, b] = &all;
    let term = courses::add_term(a, "Year 1", "Term 1", None, None).unwrap();
    a.execute("INSERT INTO people (id, name) VALUES (9, 'Dr Sample')", [])
        .unwrap();
    settle(&all, 1_000);
    let id = course(a, term, "AA100");
    a.execute("UPDATE courses SET lecturer_id = 9", []).unwrap();
    b.execute("DELETE FROM people", []).unwrap();
    course(b, term, "AA100");
    settle(&all, 2_000);
    assert!(courses::course(a, id).is_ok());
    assert_eq!(count(a, "SELECT count(*) FROM courses"), 2);
}

/// The term was removed and brought back once; b removes it again while a, not knowing, adds or
/// restores a course in it and is never heard from again.
#[test]
fn a_course_added_to_a_term_removed_again_does_not_wait_for_ever() {
    for (restored, first) in [(false, true), (false, false), (true, true), (true, false)] {
        let all = [device(), device(), device()];
        let [a, b, c] = &all;
        let term = courses::add_term(a, "Year 1", "Term 1", None, None).unwrap();
        let old = course(a, term, "AA100");
        settle(&all, 1_000);
        courses::remove_course(c, old, true).unwrap();
        settle(&all, 1_500); // on its own, so the term comes back without it
        courses::remove_term(c, term).unwrap();
        settle(&all, 2_000);
        restore(b, removed_id(b, "terms")).unwrap();
        let back = flush(b, IDS[1], 3_000).unwrap();
        apply(a, &back, IDS[0]).unwrap();
        courses::remove_term(b, term).unwrap();
        let gone = flush(b, IDS[1], 4_000).unwrap();
        if restored {
            restore(a, removed_id(a, "courses")).unwrap();
        } else {
            course(a, term, "AA200");
        }
        let added = flush(a, IDS[0], 5_000).unwrap();
        if first {
            // before the term's return it waits for that
            apply(c, &added, IDS[2]).unwrap();
            assert_eq!(super::apply::pending(c).unwrap().len(), 1);
            apply(c, &back, IDS[2]).unwrap();
            assert_eq!(count(c, "SELECT count(*) FROM courses"), 1);
            apply(c, &gone, IDS[2]).unwrap();
        } else {
            for ops in [&back, &gone, &added] {
                apply(c, ops, IDS[2]).unwrap();
            }
        }
        apply(b, &added, IDS[1]).unwrap();
        settle(&all[1..], 6_000);
        for x in [b, c] {
            assert_eq!(count(x, "SELECT count(*) FROM courses"), 0);
            removed_id(x, "courses");
        }
    }
}
