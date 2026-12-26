//! Something is moved out of a row, then that row is removed: what was moved must survive on every
//! computer, whichever change is read first.

use super::tests::dump;
use super::tests_folder::{count, folder};
use super::tests_rows::{course, device, quiz};
use super::*;
use crate::{courses, cv, db, files, undo};

fn terms(c: &Connection) -> [i64; 2] {
    ["Term 1", "Term 2"].map(|t| courses::add_term(c, "Year 1", t, None, None).unwrap())
}

/// Two terms (1, 2) with a course in the first, two sections with a record in the first, and two
/// referees with a letter from the first.
fn filled(c: &Connection) -> ([i64; 2], i64) {
    let t = terms(c);
    let id = course(c, t[0], "AA100");
    quiz(c, id);
    c.execute_batch(
        "INSERT INTO cv_sections (id, title, kind) VALUES (1, 'S1', 'entries'), (2, 'S2', 'entries');
         INSERT INTO cv_entries (id, section_id, title) VALUES (5, 1, 'Role');
         INSERT INTO people (id, name) VALUES (1, 'P1'), (2, 'P2');
         INSERT INTO letters (id, referee_id, status) VALUES (5, 1, 'asked');",
    )
    .unwrap();
    (t, id)
}

fn move_all(c: &Connection, t: [i64; 2], course: i64) {
    files::move_course(c, course, t[1]).unwrap();
    cv::move_entry(c, 5, 2).unwrap();
    c.execute("UPDATE letters SET referee_id = 2", []).unwrap();
}

fn remove_all(c: &Connection, t: [i64; 2]) {
    files::remove_term(c, t[0]).unwrap();
    cv::remove_section(c, 1).unwrap();
    cv::remove_person(c, 1).unwrap();
}

/// The course, its quiz, the record and the letter, each under its new parent.
fn all_moved(c: &Connection, t: [i64; 2]) {
    let of = |sql: &str| count(c, sql);
    let sql = format!("SELECT count(*) FROM courses WHERE term_id = {}", t[1]);
    assert_eq!(of(&sql), 1, "course");
    assert_eq!(of("SELECT count(*) FROM assessments"), 1, "quiz");
    let sql = "SELECT count(*) FROM cv_entries WHERE section_id = 2";
    assert_eq!(of(sql), 1, "record");
    let sql = "SELECT count(*) FROM letters WHERE referee_id = 2";
    assert_eq!(of(sql), 1, "letter");
    assert_eq!(of("SELECT count(*) FROM terms"), 1);
}

#[test]
fn what_was_moved_out_survives_the_removal() {
    for one_batch in [true, false] {
        let (a, b) = (device(), device());
        let (t, id) = filled(&a);
        apply(&b, &flush(&a, "aaaa", 1_000).unwrap(), "bbbb").unwrap();
        move_all(&a, t, id);
        let mut ops = Vec::new();
        if !one_batch {
            ops = flush(&a, "aaaa", 2_000).unwrap();
        }
        remove_all(&a, t);
        ops.extend(flush(&a, "aaaa", 3_000).unwrap());
        apply(&b, &ops, "bbbb").unwrap();
        // and nothing b says about it takes them away here
        apply(&a, &flush(&b, "bbbb", 4_000).unwrap(), "aaaa").unwrap();
        all_moved(&a, t);
        assert_eq!(dump(&a), dump(&b));
    }
}

/// One computer moves, a second removes, and a third that was closed reads the removal's log
/// first (logs are read in order of device id).
#[test]
fn a_third_computer_reads_both_logs_together() {
    for removal_first in [true, false] {
        let dir = folder(&format!("moves-{removal_first}"));
        let a = db::open_in_memory().unwrap();
        let (t, id) = filled(&a);
        let code = turn_on(&a, &dir, "A").unwrap();
        let [b, c] = ["B", "C"].map(|name| {
            let x = db::open_in_memory().unwrap();
            add_device(&a).unwrap();
            join(&x, &dir, &code, name).unwrap();
            x
        });
        for x in [&a, &b, &c] {
            run(x).unwrap();
        }
        let low = this_device(&a).unwrap() < this_device(&b).unwrap();
        let (mover, remover) = if low == removal_first {
            (&b, &a)
        } else {
            (&a, &b)
        };
        move_all(mover, t, id);
        run(mover).unwrap();
        run(remover).unwrap();
        remove_all(remover, t);
        run(remover).unwrap();
        for x in [&c, &a, &b, &c, &a, &b] {
            run(x).unwrap();
        }
        for x in [&a, &b, &c] {
            all_moved(x, t);
        }
        assert_eq!(dump(&a), dump(&b));
        assert_eq!(dump(&a), dump(&c));
        let _ = std::fs::remove_dir_all(dir.parent().unwrap());
    }
}

/// The removal of a course is undone after the other computer read it: its classes keep it.
#[test]
fn undo_after_the_other_computer_synced_keeps_the_classes() {
    let (a, b) = (device(), device());
    let id = course(&a, terms(&a)[0], "AA100");
    let sql = "INSERT INTO classes (id, course_id, title, starts, ends)
               VALUES (9, ?1, 'Lecture', '2027-01-01T09:00', '2027-01-01T10:00')";
    a.execute(sql, [id]).unwrap();
    apply(&b, &flush(&a, "aaaa", 1_000).unwrap(), "bbbb").unwrap();
    let ((), back) = undo::record(&a, || courses::remove_course(&a, id, true)).unwrap();
    apply(&b, &flush(&a, "aaaa", 2_000).unwrap(), "bbbb").unwrap();
    let said = flush(&b, "bbbb", 60_000).unwrap();
    back.run(&a).unwrap();
    let ops = flush(&a, "aaaa", 5_000).unwrap();
    apply(&b, &ops, "bbbb").unwrap();
    assert_eq!(apply(&a, &said, "aaaa").unwrap(), []);
    let sql = "SELECT count(*) FROM classes WHERE course_id IS NOT NULL";
    assert_eq!(count(&a, sql), 1);
    assert_eq!(dump(&a), dump(&b));
}

/// One computer moves a course into a term that another removes: it stays in its old term.
#[test]
fn a_course_moved_into_a_removed_term_stays_where_it_was() {
    for (removed_at, moved_at) in [(2_000, 2_500), (2_500, 2_000)] {
        let (a, b, c) = (device(), device(), device());
        let t = terms(&a);
        let id = course(&a, t[0], "AA100");
        quiz(&a, id);
        let ops = flush(&a, "aaaa", 1_000).unwrap();
        apply(&b, &ops, "bbbb").unwrap();
        apply(&c, &ops, "cccc").unwrap();
        files::remove_term(&a, t[1]).unwrap();
        files::move_course(&b, id, t[1]).unwrap();
        let gone = flush(&a, "aaaa", removed_at).unwrap();
        let moved = flush(&b, "bbbb", moved_at).unwrap();
        // c sees the move alone, then the removal, as b does
        apply(&c, &moved, "cccc").unwrap();
        apply(&a, &moved, "aaaa").unwrap();
        apply(&b, &gone, "bbbb").unwrap();
        apply(&c, &gone, "cccc").unwrap();
        for ms in [3_000, 4_000] {
            let said = [(&a, "aaaa"), (&b, "bbbb"), (&c, "cccc")]
                .map(|(x, name)| flush(x, name, ms).unwrap());
            apply(&a, &[&said[1][..], &said[2][..]].concat(), "aaaa").unwrap();
            apply(&b, &[&said[0][..], &said[2][..]].concat(), "bbbb").unwrap();
            apply(&c, &[&said[0][..], &said[1][..]].concat(), "cccc").unwrap();
        }
        assert_eq!(courses::course(&a, id).unwrap().term_id, Some(t[0]));
        assert_eq!(count(&a, "SELECT count(*) FROM assessments"), 1);
        assert_eq!(dump(&a), dump(&b));
        assert_eq!(dump(&a), dump(&c));
    }
}
