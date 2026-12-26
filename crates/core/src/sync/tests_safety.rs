//! What must never lose a change without saying so: failed writes, crashes, a device joining
//! late, removed devices and gaps in a log.

use std::path::Path;

use super::tests::dump;
use super::tests_folder::{count, folder};
use super::*;
use crate::courses::{self, CourseInput};
use crate::db;

/// A device with one course, and the course's id.
fn first(dir: &Path) -> (Connection, i64, Zeroizing<String>) {
    let a = db::open_in_memory().unwrap();
    let term = courses::add_term(&a, "Year 1", "Term 1", None, None).unwrap();
    let input = CourseInput {
        code: "AA100".into(),
        name: "Sample".into(),
        credits: 3.0,
        ..Default::default()
    };
    let course = courses::add_course(&a, term, &input).unwrap();
    let code = turn_on(&a, dir, "Desk").unwrap();
    (a, course, code)
}

fn joined(from: &Connection, dir: &Path, code: &str, name: &str) -> Connection {
    let c = db::open_in_memory().unwrap();
    add_device(from).unwrap();
    join(&c, dir, code, name).unwrap();
    c
}

fn target(c: &Connection, course: i64, to: i64) {
    c.execute(
        "UPDATE courses SET target = ?2 WHERE id = ?1",
        rusqlite::params![course, to],
    )
    .unwrap();
}

fn log_of(c: &Connection, dir: &Path) -> PathBuf {
    let id = this_device(c).unwrap().unwrap();
    vault::root(dir).join("log").join(id)
}

fn done(dir: &Path) {
    let _ = std::fs::remove_dir_all(dir.parent().unwrap());
}

#[test]
fn a_failed_write_keeps_the_changes() {
    let dir = folder("failed-write");
    let (a, course, code) = first(&dir);
    let b = joined(&a, &dir, &code, "Laptop");
    run(&a).unwrap();
    let log = log_of(&a, &dir);
    let _ = std::fs::remove_dir_all(&log);
    std::fs::create_dir_all(log.parent().unwrap()).unwrap();
    std::fs::write(&log, b"in the way").unwrap();
    target(&a, course, 70);
    let said = run(&a).unwrap_err().to_string();
    assert!(said.contains("Your changes are kept"), "{said}");
    target(&a, course, 71);
    assert!(run(&a).is_err());
    assert!(unsent(&a).unwrap());
    std::fs::remove_file(&log).unwrap();
    assert_eq!(run(&a).unwrap().sent, 2);
    assert!(!unsent(&a).unwrap());
    run(&b).unwrap();
    assert_eq!(dump(&a), dump(&b));
    done(&dir);
}

#[test]
fn changes_wait_while_the_folder_is_away_and_survive_a_crash() {
    let dir = folder("away");
    let (a, course, code) = first(&dir);
    let b = joined(&a, &dir, &code, "Laptop");
    let (here, away) = (vault::root(&dir), dir.join("away"));
    std::fs::rename(&here, &away).unwrap();
    target(&a, course, 70);
    assert!(run(&a).is_err());
    std::fs::rename(&away, &here).unwrap();

    // a crash after the file was written and before that was noted: the same batch goes again
    let (seq, batch): (i64, Vec<u8>) = a
        .query_row("SELECT seq, batch FROM sync_outbox", [], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })
        .unwrap();
    run(&a).unwrap();
    run(&b).unwrap();
    a.execute(
        "INSERT INTO sync_outbox VALUES (?1, ?2)",
        rusqlite::params![seq, batch],
    )
    .unwrap();
    vault::leave(
        &here,
        &vault::key_of(&code).unwrap(),
        &this_device(&a).unwrap().unwrap(),
    )
    .unwrap();
    run(&a).unwrap();
    target(&a, course, 80);
    run(&a).unwrap();
    let r = run(&b).unwrap();
    assert_eq!((r.received, r.conflicts.len()), (1, 0));
    assert_eq!(dump(&a), dump(&b));
    done(&dir);
}

#[test]
fn edits_before_a_late_join_are_kept_for_it() {
    let dir = folder("late-join");
    let (a, course, code) = first(&dir);
    let b = joined(&a, &dir, &code, "Laptop");
    run(&a).unwrap();
    add_device(&a).unwrap();
    // both go on working and reading each other while the third computer is set up
    for i in 1..4 {
        target(&a, course, i);
        run(&a).unwrap();
        run(&b).unwrap();
        b.execute("UPDATE courses SET credits = ?1", [i + 3])
            .unwrap();
        run(&b).unwrap();
    }
    let c = db::open_in_memory().unwrap();
    join(&c, &dir, &code, "Tablet").unwrap();
    // the others see the entry only now
    run(&a).unwrap();
    run(&b).unwrap();
    target(&a, course, 90);
    run(&a).unwrap();
    let r = run(&c).unwrap();
    assert!(r.lost.is_empty() && r.late.is_empty(), "{r:?}");
    assert_eq!(dump(&a), dump(&c));
    // the copy has been used: the next device needs its own
    assert!(can_join(&db::open_in_memory().unwrap(), &dir, &code).is_err());
    // and once all three have read everything, the logs go
    for x in [&a, &b, &c, &a, &b, &c] {
        run(x).unwrap();
    }
    for x in [&a, &b] {
        assert_eq!(std::fs::read_dir(log_of(x, &dir)).unwrap().count(), 0);
    }
    done(&dir);
}

#[test]
fn an_entry_that_cannot_be_read_holds_the_log() {
    let dir = folder("unreadable");
    let (a, course, code) = first(&dir);
    let b = joined(&a, &dir, &code, "Laptop");
    run(&a).unwrap();
    let b_id = this_device(&b).unwrap().unwrap();
    let entry = vault::root(&dir).join(format!("devices/{b_id}.json"));
    std::fs::write(&entry, b"half").unwrap();
    target(&a, course, 70);
    assert_eq!(run(&a).unwrap().pruned, 0);
    let old = std::time::SystemTime::now() - std::time::Duration::from_hours(48);
    let file = std::fs::File::options().write(true).open(&entry).unwrap();
    file.set_modified(old).unwrap();
    assert!(run(&a).unwrap().unreadable, "said after a day");
    let old = std::time::SystemTime::now() - std::time::Duration::from_hours(31 * 24);
    file.set_modified(old).unwrap();
    assert!(!run(&a).unwrap().unreadable, "and no more after a month");
    run(&b).unwrap();
    assert_eq!(courses::course(&b, course).unwrap().target, Some(70));
    assert_eq!(run(&a).unwrap().pruned, 1);
    done(&dir);
}

#[test]
fn a_gap_is_reported_and_joining_again_mends_it() {
    let dir = folder("gap");
    let (a, course, code) = first(&dir);
    let b = joined(&a, &dir, &code, "Laptop");
    run(&a).unwrap();
    target(&a, course, 70);
    run(&a).unwrap();
    let first_batch = std::fs::read_dir(log_of(&a, &dir))
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    std::fs::remove_file(first_batch).unwrap();
    target(&a, course, 80);
    run(&a).unwrap();
    // it may still be on its way; after a day it is said, and never applied out of order
    let r = run(&b).unwrap();
    assert!(r.late.is_empty() && r.received == 0);
    b.execute("UPDATE sync_peers SET stuck = stuck - 90000000", [])
        .unwrap();
    assert_eq!(run(&b).unwrap().late, ["Desk"]);
    // a says it deleted them: certain, said at once
    set_state(&a, GONE, "2").unwrap();
    run(&a).unwrap();
    assert_eq!(run(&b).unwrap().lost, ["Desk"]);

    add_device(&a).unwrap();
    join(&b, &dir, &code, "Laptop").unwrap();
    assert_eq!(dump(&a), dump(&b));
    assert_eq!(
        devices(&a).unwrap().len(),
        2,
        "the entry from before is gone"
    );
    target(&a, course, 85);
    run(&a).unwrap();
    let r = run(&b).unwrap();
    assert!(r.lost.is_empty() && r.late.is_empty());
    assert_eq!(dump(&a), dump(&b));
    done(&dir);
}

#[test]
fn time_with_bagel_closed_is_not_a_delay() {
    let dir = folder("closed");
    let (a, course, code) = first(&dir);
    let b = joined(&a, &dir, &code, "Laptop");
    run(&a).unwrap();
    target(&a, course, 70);
    run(&a).unwrap();
    let batch = log_of(&a, &dir).join("00000001.ops");
    let away = dir.join("not yet delivered");
    std::fs::rename(&batch, &away).unwrap();
    assert_eq!(run(&b).unwrap().late.len(), 0);
    // closed for two days
    let hours = |h: i64| {
        let sql = "UPDATE sync_peers SET stuck = stuck - ?1";
        b.execute(sql, [h * 3_600_000]).unwrap();
    };
    hours(48);
    let (root, key) = (vault::root(&dir), vault::key_of(&code).unwrap());
    let mut d = vault::device(&root, &key, &this_device(&b).unwrap().unwrap()).unwrap();
    d.seen -= 48 * 3_600_000;
    vault::put_device(&root, &key, &d).unwrap();
    assert_eq!(run(&b).unwrap().late.len(), 0);
    assert_eq!(run(&b).unwrap().late.len(), 0);
    // open for two hours since, and still missing
    hours(2);
    assert_eq!(run(&b).unwrap().late, ["Desk"]);
    std::fs::rename(&away, &batch).unwrap();
    assert_eq!(run(&b).unwrap().late.len(), 0);
    assert_eq!(dump(&a), dump(&b));
    done(&dir);
}

#[test]
fn joining_again_sends_what_was_waiting() {
    let dir = folder("rejoin");
    let (a, course, code) = first(&dir);
    let b = joined(&a, &dir, &code, "Laptop");
    run(&a).unwrap();
    target(&b, course, 55);
    add_device(&a).unwrap();
    join(&b, &dir, &code, "Laptop").unwrap();
    for x in [&a, &b] {
        run(x).unwrap();
        assert_eq!(courses::course(x, course).unwrap().target, Some(55));
    }
    done(&dir);
}

#[test]
fn a_removed_device_stops_until_it_joins_again() {
    let dir = folder("removed");
    let (a, course, code) = first(&dir);
    let b = joined(&a, &dir, &code, "Laptop");
    let c = joined(&a, &dir, &code, "Tablet");
    target(&b, course, 60);
    run(&b).unwrap();
    run(&a).unwrap();
    let id = this_device(&b).unwrap().unwrap();
    remove_device(&a, &id).unwrap();
    target(&b, course, 99);
    for _ in 0..2 {
        assert!(run(&b).unwrap_err().to_string().contains("join again"));
    }
    assert!(stopped(&b).unwrap().is_some());
    assert!(unsent(&b).unwrap(), "joining again asks about these first");
    assert_eq!(devices(&a).unwrap().len(), 2);
    // what it sent before still reaches the third device, and nobody waits for more
    for x in [&a, &c, &a] {
        let r = run(x).unwrap();
        assert!(r.lost.is_empty() && r.late.is_empty(), "{r:?}");
    }
    assert_eq!(courses::course(&c, course).unwrap().target, Some(60));

    add_device(&a).unwrap();
    join(&b, &dir, &code, "Laptop").unwrap();
    assert_eq!(stopped(&b).unwrap(), None);
    assert_ne!(this_device(&b).unwrap().unwrap(), id);
    target(&b, course, 65);
    run(&b).unwrap();
    run(&a).unwrap();
    assert_eq!(courses::course(&a, course).unwrap().target, Some(65));
    done(&dir);
}

#[test]
fn a_data_file_from_before_what_it_sent_stops() {
    let dir = folder("older");
    let (a, course, code) = first(&dir);
    let _b = joined(&a, &dir, &code, "Laptop");
    target(&a, course, 70);
    run(&a).unwrap();
    // the data file as it was before that batch
    set_state(&a, SEQ, "0").unwrap();
    target(&a, course, 40);
    assert!(run(&a).unwrap_err().to_string().contains("older"));
    // off and on again starts clean
    turn_off(&a).unwrap();
    assert!(!is_on(&a).unwrap() && !unsent(&a).unwrap());
    assert_eq!(count(&a, "SELECT count(*) FROM sync_peers"), 0);
    done(&dir);
}

#[test]
fn a_failed_join_changes_nothing() {
    let dir = folder("failed-join");
    let (a, _, code) = first(&dir);
    add_device(&a).unwrap();
    let c = db::open_in_memory().unwrap();
    courses::add_term(&c, "Mine", "Kept", None, None).unwrap();
    let before = dump(&c);
    // fails half way through, after the old rows are gone
    c.execute_batch(
        "CREATE TEMP TRIGGER fail BEFORE INSERT ON main.courses BEGIN SELECT RAISE(FAIL, 'x'); END;
         ALTER TABLE sync_pending RENAME TO away;",
    )
    .unwrap();
    assert!(join(&c, &dir, &code, "Laptop").is_err());
    assert_eq!(dump(&c), before);
    assert!(!is_on(&c).unwrap());
    done(&dir);
}

#[test]
fn a_clock_far_ahead_is_said() {
    let dir = folder("clock");
    let (a, _, code) = first(&dir);
    let b = joined(&a, &dir, &code, "Laptop");
    let key = vault::key_of(&code).unwrap();
    let mut d =
        vault::device(&vault::root(&dir), &key, &this_device(&b).unwrap().unwrap()).unwrap();
    assert_eq!(run(&a).unwrap().clock, None);
    d.seen += 3 * 3_600_000;
    vault::put_device(&vault::root(&dir), &key, &d).unwrap();
    let (name, ahead) = run(&a).unwrap().clock.unwrap();
    assert_eq!(name, "Laptop");
    assert!(ahead > 2 * 3_600_000);
    done(&dir);
}

#[test]
fn a_stopped_computer_can_still_be_edited_and_join_again() {
    let dir = folder("stopped-edit");
    let (a, course, code) = first(&dir);
    let input = courses::AssessmentInput {
        kind: "quiz".into(),
        title: "Quiz 1".into(),
        weight: 10.0,
        due: "2027-03-01".into(),
        ..Default::default()
    };
    let quiz = courses::add_assessment(&a, course, &input).unwrap();
    let section = crate::cv::add_section(&a, "Records", "entries", false).unwrap();
    a.execute("UPDATE assessments SET status = 'graded'", [])
        .unwrap();
    a.execute("INSERT INTO people (id, name) VALUES (9, 'Dr Sample')", [])
        .unwrap();
    let b = joined(&a, &dir, &code, "Laptop");
    run(&b).unwrap();
    remove_device(&a, &this_device(&b).unwrap().unwrap()).unwrap();
    assert!(run(&b).is_err());
    // nothing is sent from now on, so what changed stays noted while the rows it names go
    crate::cv::save_assessment(&b, quiz, section).unwrap();
    courses::remove_assessment(&b, quiz).unwrap();
    b.execute("UPDATE courses SET lecturer_id = 9", []).unwrap();
    add_device(&a).unwrap();
    join(&b, &dir, &code, "Laptop").unwrap();
    assert_eq!(dump(&a), dump(&b));
    assert!(!unsent(&b).unwrap());
    done(&dir);
}

#[test]
fn a_computer_missing_changes_makes_no_copy() {
    let dir = folder("missing-copy");
    let (a, course, code) = first(&dir);
    let b = joined(&a, &dir, &code, "Laptop");
    run(&a).unwrap();
    target(&a, course, 70);
    run(&a).unwrap();
    std::fs::remove_file(log_of(&a, &dir).join("00000001.ops")).unwrap();
    set_state(&a, GONE, "1").unwrap();
    run(&a).unwrap();
    let copies = || vault::snapshots(&vault::root(&dir)).len();
    let before = copies();
    let said = add_device(&b).unwrap_err().to_string();
    assert!(said.contains("Add a device on Desk"), "{said}");
    assert_eq!(copies(), before);
    // once that computer is gone for good, this one's data is all there is
    remove_device(&b, &this_device(&a).unwrap().unwrap()).unwrap();
    add_device(&b).unwrap();
    done(&dir);
}

#[test]
fn a_copy_still_on_its_way_holds_the_logs() {
    let dir = folder("slow-copy");
    let (a, course, code) = first(&dir);
    let b = joined(&a, &dir, &code, "Laptop");
    run(&a).unwrap();
    add_device(&b).unwrap();
    // the drive brings a small file, that b read this, before the large copy
    let (copy, late) = (vault::root(&dir).join("snap"), dir.join("late"));
    target(&a, course, 70);
    run(&a).unwrap();
    run(&b).unwrap();
    std::fs::rename(&copy, &late).unwrap();
    assert_eq!(run(&a).unwrap().pruned, 0);
    std::fs::rename(&late, &copy).unwrap();
    let c = db::open_in_memory().unwrap();
    join(&c, &dir, &code, "Tablet").unwrap();
    assert_eq!(dump(&a), dump(&c));
    run(&b).unwrap();
    assert_eq!(run(&a).unwrap().pruned, 1, "it has joined");
    done(&dir);
}

#[test]
fn joining_again_keeps_this_devices_own_place_for_a_link() {
    let dir = folder("own-place");
    let (a, course, code) = first(&dir);
    a.execute(
        "INSERT INTO links (id, course_id, kind, path) VALUES (9, ?1, 'file', '/desk/notes.txt')",
        [course],
    )
    .unwrap();
    let b = joined(&a, &dir, &code, "Laptop");
    let own = "SELECT count(*) FROM link_local_paths WHERE link_id = 9 AND path = '/laptop/n.txt'";
    b.execute_batch("INSERT INTO link_local_paths VALUES (9, '/laptop/n.txt')")
        .unwrap();
    add_device(&a).unwrap();
    join(&b, &dir, &code, "Laptop").unwrap();
    assert_eq!(count(&b, own), 1);
    // and what arrived can be searched
    let hits = crate::search::search(&b, "notes").unwrap();
    assert!(hits.iter().any(|h| h.area == "link" && h.row_id == 9));
    done(&dir);
}
