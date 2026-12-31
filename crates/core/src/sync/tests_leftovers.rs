//! What stays in the sync folder, and for how long: logs a device may still need, what a device
//! that left can't delete itself, and changes that wait for nothing.

use std::path::Path;
use std::time::{Duration, SystemTime};

use super::tests_folder::folder;
use super::tests_rows::course;
use super::*;
use crate::{courses, db};

fn first(dir: &Path) -> (Connection, i64, Zeroizing<String>) {
    let a = db::open_in_memory().unwrap();
    let t = courses::add_term(&a, "Year 1", "T1", None, None).unwrap();
    course(&a, t, "AA100");
    let code = turn_on(&a, dir, "Desk").unwrap();
    (a, t, code)
}

fn joined(from: &Connection, dir: &Path, code: &str, name: &str) -> Connection {
    let c = db::open_in_memory().unwrap();
    add_device(from).unwrap();
    join(&c, dir, code, name).unwrap();
    c
}

fn target(c: &Connection, to: i64) {
    c.execute("UPDATE courses SET target = ?1", [to]).unwrap();
}

fn age(file: &Path, days: u64) {
    let at = SystemTime::now() - Duration::from_secs(days * 24 * 3600);
    let f = std::fs::File::options().append(true).open(file).unwrap();
    f.set_modified(at).unwrap();
}

/// B is new to A when A makes a copy for C: the copy holds nothing of B's.
#[test]
fn a_copy_made_before_a_device_was_read_holds_its_log() {
    let dir = folder("left-keep");
    let (a, _, code) = first(&dir);
    let b = joined(&a, &dir, &code, "Laptop");
    run(&a).unwrap();
    add_device(&a).unwrap(); // for C; A has read nothing from B yet
    let (snap, late) = (vault::root(&dir).join("snap"), dir.join("late"));
    target(&b, 70);
    // the small files arrive at B before the large copy does
    std::fs::rename(&snap, &late).unwrap();
    run(&b).unwrap();
    std::fs::rename(&late, &snap).unwrap();
    run(&a).unwrap();
    std::fs::rename(&snap, &late).unwrap();
    assert_eq!(run(&b).unwrap().pruned, 0);
    std::fs::rename(&late, &snap).unwrap();
    let c = db::open_in_memory().unwrap();
    join(&c, &dir, &code, "Tablet").unwrap();
    assert_eq!(run(&c).unwrap().lost.len(), 0);
    let _ = std::fs::remove_dir_all(dir.parent().unwrap());
}

/// The data file copied by hand to a second computer, which then has to join.
#[test]
fn a_copied_data_file_that_joins_leaves_the_first_computer_in() {
    let dir = folder("left-copied");
    let (a, t, code) = first(&dir);
    let file = dir.join("a.db");
    a.execute("VACUUM INTO ?1", [file.to_str().unwrap()])
        .unwrap();
    let b = Connection::open(&file).unwrap();
    install(&b).unwrap();
    course(&a, t, "BB200");
    run(&a).unwrap();
    assert!(run(&b).is_err(), "older");
    add_device(&a).unwrap();
    join(&b, &dir, &code, "B").unwrap();
    for code in ["CC300", "DD400"] {
        course(&b, t, code);
        assert_eq!(run(&b).unwrap().pruned, 0, "A has yet to read it");
    }
    assert_eq!(run(&a).unwrap().received, 2);
    let _ = std::fs::remove_dir_all(dir.parent().unwrap());
}

#[test]
fn what_a_device_that_left_wrote_goes_once_all_have_read_it() {
    let dir = folder("left-log");
    let (a, _, code) = first(&dir);
    let b = joined(&a, &dir, &code, "Laptop");
    let c = joined(&a, &dir, &code, "Tablet");
    let id = this_device(&b).unwrap().unwrap();
    target(&b, 70);
    run(&b).unwrap();
    let log = vault::root(&dir).join("log").join(&id);
    let batch = std::fs::read_dir(&log).unwrap().next().unwrap();
    let batch = batch.unwrap().path();
    turn_off(&b).unwrap();
    run(&a).unwrap();
    run(&a).unwrap();
    assert!(batch.exists(), "just written, and C hasn't read it");
    age(&batch, 2);
    run(&a).unwrap();
    assert!(batch.exists(), "C hasn't read it");
    run(&c).unwrap();
    run(&a).unwrap();
    assert!(!log.exists());
    let sql = "SELECT target FROM courses";
    let got: i64 = c.query_row(sql, [], |r| r.get(0)).unwrap();
    assert_eq!(got, 70);
    assert_eq!(run(&c).unwrap().lost.len(), 0);
    let _ = std::fs::remove_dir_all(dir.parent().unwrap());
}

#[test]
fn old_copies_go_whoever_made_them_but_the_newest_whole_one() {
    let dir = folder("left-copies");
    let (a, _, code) = first(&dir);
    let b = joined(&a, &dir, &code, "Laptop");
    add_device(&b).unwrap();
    turn_off(&b).unwrap();
    add_device(&a).unwrap();
    let root = vault::root(&dir);
    let all = vault::snapshots(&root);
    assert!(all.len() >= 2);
    // the newest hasn't arrived whole: the one before it is what there is
    let newest = root.join(&all.last().unwrap().0);
    let whole = std::fs::read(&newest).unwrap();
    std::fs::write(&newest, &whole[..20]).unwrap();
    for (name, _) in &all {
        age(&root.join(name), 9);
    }
    run(&a).unwrap();
    assert_eq!(vault::snapshots(&root).len(), 2);
    std::fs::write(&newest, &whole).unwrap();
    age(&newest, 9);
    run(&a).unwrap();
    let left = vault::snapshots(&root);
    assert_eq!(left.len(), 1);
    assert_eq!(left[0].0, all.last().unwrap().0);
    assert!(copy_left(&db::open_in_memory().unwrap(), &dir, &code).is_some());
    let _ = std::fs::remove_dir_all(dir.parent().unwrap());
}

#[test]
fn changes_that_wait_for_a_day_are_reported() {
    let dir = folder("left-waiting");
    let (a, ..) = first(&dir);
    let op = Op {
        h: hlc::next("", 1_000, "0badc0de"),
        t: "steps".into(),
        id: 5.into(),
        set: serde_json::from_str("{\"assessment_id\": 77, \"text\": \"Read\"}").unwrap(),
        del: false,
        was: serde_json::Map::new(),
        at: serde_json::Map::new(),
    };
    apply(&a, &[op], "aaaa").unwrap();
    assert_eq!(run(&a).unwrap().waiting, 0, "it may be on its way");
    set_state(&a, WAITING, &(now_ms() - 25 * 3_600_000).to_string()).unwrap();
    assert_eq!(run(&a).unwrap().waiting, 1);
    a.execute("DELETE FROM sync_pending", []).unwrap();
    assert_eq!(run(&a).unwrap().waiting, 0);
    assert_eq!(state(&a, WAITING).unwrap(), None);
    let _ = std::fs::remove_dir_all(dir.parent().unwrap());
}

/// Only a round with a lot to send or read is worth a word on screen first.
#[test]
fn a_large_file_makes_the_next_round_a_heavy_one() {
    let dir = folder("left-heavy");
    let (a, _, code) = first(&dir);
    let b = joined(&a, &dir, &code, "Laptop");
    for c in [&a, &b, &a] {
        run(c).unwrap();
    }
    target(&a, 70);
    assert!(!heavy(&a).unwrap() && !heavy(&b).unwrap());
    a.execute_batch(
        "INSERT INTO cv_sections (id, title, kind) VALUES (1, 'Work', 'entries');
         INSERT INTO cv_entries (id, section_id, title) VALUES (1, 1, 'Site work')",
    )
    .unwrap();
    a.execute(
        "INSERT INTO attachments (entry_id, name, bytes, added)
         VALUES (1, 'a.pdf', randomblob(2000000), '2027-01-01')",
        [],
    )
    .unwrap();
    assert!(heavy(&a).unwrap() && !heavy(&b).unwrap());
    run(&a).unwrap();
    assert!(!heavy(&a).unwrap() && heavy(&b).unwrap());
    run(&b).unwrap();
    assert!(!heavy(&b).unwrap());
    let _ = std::fs::remove_dir_all(dir.parent().unwrap());
}
