//! After losing every computer: the copy that is still in the sync folder.

use super::tests::dump;
use super::tests_folder::folder;
use super::*;
use crate::{courses, db, links, settings};

#[test]
fn a_used_or_old_copy_can_be_loaded_without_joining() {
    let dir = folder("load-copy");
    let a = db::open_in_memory().unwrap();
    let term = courses::add_term(&a, "Year 1", "Term 1", None, None).unwrap();
    let code = turn_on(&a, &dir, "Desk").unwrap();
    let file = dir.join("notes.pdf");
    std::fs::write(&file, b"x").unwrap();
    let input = courses::CourseInput {
        code: "AA100".into(),
        name: "Sample".into(),
        credits: 3.0,
        ..Default::default()
    };
    let course = courses::add_course(&a, term, &input).unwrap();
    links::add_link(&a, links::Owner::Course(course), "file", &file, None).unwrap();
    add_device(&a).unwrap();
    let b = db::open_in_memory().unwrap();
    join(&b, &dir, &code, "Laptop").unwrap();
    run(&a).unwrap();
    let before = dump(&a);
    drop((a, b));

    // both computers are gone, and nobody can add a device
    let c = db::open_in_memory().unwrap();
    courses::add_term(&c, "Year 9", "Mine", None, None).unwrap();
    settings::set(&c, settings::BACKUP_FOLDER, Some("/mine")).unwrap();
    let e = can_join(&c, &dir, &code).unwrap_err().to_string();
    assert!(e.contains("restore a backup"), "{e}");
    assert!(copy_left(&c, &dir, &code).unwrap() > 1_700_000_000_000);
    load_copy(&c, &dir, &code).unwrap();
    assert!(!is_on(&c).unwrap());
    assert_eq!(dump(&c), before);
    let mine = settings::get(&c, settings::BACKUP_FOLDER).unwrap();
    assert_eq!(mine.as_deref(), Some("/mine"));
    // and it is ordinary data: it can start a sync folder of its own
    let new = dir.join("new");
    std::fs::create_dir_all(&new).unwrap();
    turn_on(&c, &new, "New").unwrap();
    courses::add_term(&c, "Year 2", "Term 1", None, None).unwrap();
    assert_eq!(run(&c).unwrap().sent, 1);
    let _ = std::fs::remove_dir_all(dir.parent().unwrap());
}

#[test]
fn what_sync_removed_long_ago_goes_with_a_round() {
    let dir = folder("old-removals");
    let a = db::open_in_memory().unwrap();
    turn_on(&a, &dir, "Desk").unwrap();
    for at in ["2020-01-01T10:00", "9999-01-01T10:00"] {
        a.execute(
            "INSERT INTO sync_removed (tbl, row_id, data, at) VALUES ('people', 1, '{}', ?1)",
            [at],
        )
        .unwrap();
    }
    run(&a).unwrap();
    let left = super::tests_folder::count(&a, "SELECT count(*) FROM sync_removed");
    assert_eq!(left, 1);
    let _ = std::fs::remove_dir_all(dir.parent().unwrap());
}

#[test]
fn a_weekly_copy_gives_everything_back_after_all_computers_are_lost() {
    let dir = folder("safe-copy");
    let root = vault::root(&dir);
    let a = db::open_in_memory().unwrap();
    courses::add_term(&a, "Year 1", "Term 1", None, None).unwrap();
    let code = turn_on(&a, &dir, "Desk").unwrap();
    let first = vault::safe_copies(&root);
    assert_eq!(first.len(), 1);

    // not again within the week
    courses::add_term(&a, "Year 1", "Term 2", None, None).unwrap();
    run(&a).unwrap();
    assert_eq!(vault::safe_copies(&root), first);

    // a week later a new one takes its place
    let key = vault::key_of(&code).unwrap();
    let me = this_device(&a).unwrap().unwrap();
    let old = format!("safe/{:012x}-0000-{me}.snap", now_ms() - 8 * 24 * 3_600_000);
    let bytes = vault::read(&root, &first[0], &key).unwrap();
    vault::write(&root, &old, &key, &bytes).unwrap();
    std::fs::remove_file(root.join(&first[0])).unwrap();
    assert!(heavy(&a).unwrap(), "the window may say so first");
    run(&a).unwrap();
    let now = vault::safe_copies(&root);
    assert!(now.len() == 1 && now[0] != old);

    let before = dump(&a);
    drop(a);
    let b = db::open_in_memory().unwrap();
    assert!(can_join(&b, &dir, &code).is_err());
    assert_eq!(
        copy_left(&b, &dir, &code).unwrap(),
        vault::made(&now[0]),
        "and its date is known"
    );
    load_copy(&b, &dir, &code).unwrap();
    assert_eq!(dump(&b), before);
    // whoever has the folder but not the code reads nothing
    let other = vault::code_of(&crate::db::Key::default());
    assert!(copy_left(&b, &dir, &other).is_none());
    let _ = std::fs::remove_dir_all(dir.parent().unwrap());
}
