//! Two devices syncing through one `.bagelSync` folder (the "courier" is the shared folder, plus
//! the copies and stray names a sync drive makes).

use std::path::PathBuf;

use super::*;
use crate::courses::{self, CourseInput};
use crate::db;

pub(super) fn folder(name: &str) -> PathBuf {
    let dir = std::env::temp_dir()
        .join(format!("bagel-sync-{name}-{}", std::process::id()))
        .join("大學");
    let _ = std::fs::remove_dir_all(dir.parent().unwrap());
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

pub(super) fn count(c: &Connection, sql: &str) -> i64 {
    c.query_row(sql, [], |r| r.get(0)).unwrap()
}

#[test]
fn two_devices_through_the_folder() {
    let dir = folder("two");
    let (a, b) = (db::open_in_memory().unwrap(), db::open_in_memory().unwrap());
    let term = courses::add_term(&a, "Year 1", "學期一", None, None).unwrap();
    let input = CourseInput {
        code: "COMP1080ABC".into(),
        name: "Programming".into(),
        credits: 3.0,
        ..Default::default()
    };
    let course = courses::add_course(&a, term, &input).unwrap();
    let code = turn_on(&a, &dir, "Desk").unwrap();

    // b joins with a wrong code, then the right one: a snapshot is needed first
    assert!(join(&b, &dir, "0000-0000", "Laptop").is_err());
    assert!(join(&b, &dir, &code, "Laptop").is_err(), "no snapshot yet");
    add_device(&a).unwrap();
    courses::add_term(&b, "Old", "Gone", None, None).unwrap(); // replaced on joining
    join(&b, &dir, &code, "Laptop").unwrap();
    assert_eq!(courses::course(&b, course).unwrap().code, "COMP1080ABC");
    assert!(courses::terms(&b).unwrap().iter().all(|t| t.name != "Gone"));
    assert_eq!(devices(&a).unwrap().len(), 2);

    // an edit on b reaches a; stray copies a sync drive makes are ignored
    b.execute("UPDATE courses SET target = 85 WHERE id = ?1", [course])
        .unwrap();
    let sent = run(&b).unwrap();
    assert_eq!(sent.sent, 1);
    let me_b = this_device(&b).unwrap().unwrap();
    let log = vault::root(&dir).join("log").join(&me_b);
    std::fs::copy(log.join("00000001.ops"), log.join("00000001 (1).ops")).unwrap();
    std::fs::write(log.join("00000002.ops"), b"half a file").unwrap(); // not whole yet
    let got = run(&a).unwrap();
    assert_eq!((got.received, got.conflicts.len()), (1, 0));
    assert_eq!(courses::course(&a, course).unwrap().target, Some(85));
    std::fs::remove_file(log.join("00000002.ops")).unwrap();

    // once both have read b's batch, b deletes it
    run(&b).unwrap();
    assert!(!log.join("00000001.ops").exists());

    // a newer Bagel's batch waits until this one is updated
    let key = vault::key_of(&code).unwrap();
    let h = vault::Header {
        v: 1,
        schema: 999,
        device: me_b.clone(),
        seq: 2,
        covers: BTreeMap::new(),
    };
    vault::write(
        &vault::root(&dir),
        &vault::log_name(&me_b, 2),
        &key,
        &vault::encode(&h, &[]),
    )
    .unwrap();
    assert!(run(&a).unwrap().update_needed);

    // a removed device stops holding back deletion
    let me_a = this_device(&a).unwrap().unwrap();
    remove_device(&a, &me_b).unwrap();
    assert_eq!(devices(&a).unwrap().len(), 1);
    a.execute("UPDATE courses SET target = 90 WHERE id = ?1", [course])
        .unwrap();
    run(&a).unwrap();
    assert_eq!(count(&a, "SELECT count(*) FROM sync_dirty"), 0);
    assert!(
        std::fs::read_dir(vault::root(&dir).join("log").join(&me_a))
            .unwrap()
            .next()
            .is_none()
    );
    let _ = std::fs::remove_dir_all(dir.parent().unwrap());
}

#[test]
fn the_sync_code_round_trips() {
    let mut key = Key::default();
    crate::lock::random(key.as_mut()).unwrap();
    let code = vault::code_of(&key);
    assert_eq!(code.len(), 52 + 12);
    assert_eq!(
        *vault::key_of(&code.to_lowercase().replace('0', "o")).unwrap(),
        *key
    );
    assert!(vault::key_of("7K3M-AAAA").is_err());
}
