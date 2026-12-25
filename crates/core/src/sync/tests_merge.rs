//! Changes that cross on their way: a name given up while another row takes it, an edit of a row
//! being restored elsewhere, and two new grading scales.

use super::tests::dump;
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
