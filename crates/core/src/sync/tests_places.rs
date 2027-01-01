//! Where files are on each computer: the University folder found on joining, a path of one
//! computer's own, a sync folder that moved, and one file name used on both.

use super::tests_folder::folder;
use super::tests_rows::{course, device, removed_id};
use super::*;
use crate::links::{self, Owner};
use crate::{courses, db, files, settings};

fn term(c: &Connection) -> i64 {
    courses::add_term(c, "Year 1", "Term 1", None, None).unwrap()
}

/// A course with a linked file in the organised folder that carries sync, and the sync code.
fn first(dir: &Path) -> (Connection, i64, i64, Zeroizing<String>) {
    let a = db::open_in_memory().unwrap();
    let id = course(&a, term(&a), "AA100");
    files::turn_on(&a, dir, &["Lectures".into()]).unwrap();
    let file = dir.join("Y1T1/AA100/Lectures/w1.pdf");
    std::fs::write(&file, b"x").unwrap();
    let l = links::add_link(&a, Owner::Course(id), "file", &file, None).unwrap();
    let code = turn_on(&a, dir, "Desk").unwrap();
    (a, id, l, code)
}

#[test]
fn joining_finds_the_university_folder() {
    let dir = folder("find");
    let (a, _, l, code) = first(&dir);
    add_device(&a).unwrap();
    let b = db::open_in_memory().unwrap();
    join(&b, &dir, &code, "Laptop").unwrap();
    assert_eq!(files::root(&b).unwrap(), Some(dir.clone()));
    assert!(!links::link(&b, l).unwrap().missing);
    std::fs::remove_dir_all(dir.parent().unwrap()).unwrap();
}

#[test]
fn joining_through_another_folder_asks_for_the_university_folder() {
    let (dir, other) = (folder("ask"), folder("ask-other"));
    let (a, b) = (db::open_in_memory().unwrap(), db::open_in_memory().unwrap());
    let id = course(&a, term(&a), "AA100");
    files::turn_on(&a, &dir, &[]).unwrap();
    let file = dir.join("Y1T1/AA100/w1.pdf");
    std::fs::write(&file, b"x").unwrap();
    links::add_link(&a, Owner::Course(id), "file", &file, None).unwrap();
    let code = turn_on(&a, &other, "Desk").unwrap();
    add_device(&a).unwrap();
    join(&b, &other, &code, "Laptop").unwrap();
    assert_eq!(files::root(&b).unwrap(), None);
    assert!(files::unknown(&b).unwrap());
    for d in [dir, other] {
        std::fs::remove_dir_all(d.parent().unwrap()).unwrap();
    }
}

#[test]
fn a_link_that_comes_back_opens_where_it_did_here() {
    let dir = folder("back");
    let own = dir.join("own.pdf");
    std::fs::write(&own, b"x").unwrap();
    let (a, b) = (device(), device());
    let id = course(&a, term(&a), "AA100");
    a.execute(
        "INSERT INTO links (id, course_id, kind, path) VALUES (7, ?1, 'file', '/desk/w1.pdf')",
        [id],
    )
    .unwrap();
    apply(&b, &flush(&a, "aaaa", 1_000).unwrap(), "bbbb").unwrap();
    links::set_local_path(&b, 7, own.to_str().unwrap()).unwrap();
    let ((), undo) = crate::undo::record(&a, || courses::remove_course(&a, id, true)).unwrap();
    apply(&b, &flush(&a, "aaaa", 2_000).unwrap(), "bbbb").unwrap();
    assert!(links::link(&b, 7).is_err());
    undo.run(&a).unwrap();
    apply(&b, &flush(&a, "aaaa", 3_000).unwrap(), "bbbb").unwrap();
    assert_eq!(links::link(&b, 7).unwrap().path, own);

    // removed there again, restored here
    courses::remove_course(&a, id, true).unwrap();
    apply(&b, &flush(&a, "aaaa", 4_000).unwrap(), "bbbb").unwrap();
    restore(&b, removed_id(&b, "courses")).unwrap();

    assert_eq!(links::link(&b, 7).unwrap().path, own);
    std::fs::remove_dir_all(dir.parent().unwrap()).unwrap();
}

#[test]
fn off_and_joined_again_keeps_this_computers_places() {
    let dir = folder("rejoin");
    let own = dir.join("own.pdf");
    std::fs::write(&own, b"x").unwrap();
    let (a, _, l, code) = first(&dir);
    a.execute_batch("INSERT INTO library_items (id, kind, title, file_path) VALUES (5, 'book', 'B', '/desk/b.pdf'), (6, 'book', 'C', '/desk/c.pdf')")
        .unwrap();
    add_device(&a).unwrap();
    let b = db::open_in_memory().unwrap();
    join(&b, &dir, &code, "Laptop").unwrap();
    links::set_local_path(&b, l, own.to_str().unwrap()).unwrap();
    for id in ["links.library.5", "links.library.6"] {
        settings::set(&b, id, own.to_str()).unwrap();
    }
    turn_off(&b).unwrap();
    // another item under the number, as from another sync folder
    a.execute(
        "UPDATE library_items SET file_path = '/x.pdf' WHERE id = 6",
        [],
    )
    .unwrap();
    add_device(&a).unwrap();
    join(&b, &dir, &code, "Laptop").unwrap();
    assert_eq!(links::link(&b, l).unwrap().path, own);
    let file = |id| crate::library::item(&b, id).unwrap().file.unwrap();
    assert_eq!((file(5), file(6)), (own, "/x.pdf".into()));
    std::fs::remove_dir_all(dir.parent().unwrap()).unwrap();
}

#[test]
fn the_sync_folder_can_move() {
    let dir = folder("move");
    let (a, ..) = first(&dir);
    let new = dir.with_file_name("moved");
    std::fs::rename(&dir, &new).unwrap();
    assert!(run(&a).is_err());
    assert!(move_to(&a, new.parent().unwrap()).is_err(), "nothing there");
    // it was in the University folder, and goes with it
    links::set_base(&a, &new, true).unwrap();
    assert_eq!(state_folder(&a).unwrap().as_deref(), new.to_str());
    run(&a).unwrap();
    // another computer's sync folder isn't this one's
    let other = folder("move-other");
    turn_on(&device(), &other, "X").unwrap();
    assert!(move_to(&a, &other).is_err());
    assert_eq!(state_folder(&a).unwrap().as_deref(), new.to_str());
    for d in [dir, other] {
        std::fs::remove_dir_all(d.parent().unwrap()).unwrap();
    }
}

#[test]
fn one_file_name_on_two_computers_is_said() {
    let dir = folder("twins");
    let (a, id, _, code) = first(&dir);
    add_device(&a).unwrap();
    let b = db::open_in_memory().unwrap();
    join(&b, &dir, &code, "Laptop").unwrap();
    assert_eq!(conflicts(&b).unwrap(), []);
    for (c, name) in [(&a, "Notes.pdf"), (&b, "notes.pdf")] {
        std::fs::write(dir.join(name), b"x").unwrap();
        c.execute(
            "INSERT INTO links (id, course_id, kind, path) VALUES (?1, ?2, 'file', ?3)",
            rusqlite::params![db::new_id(), id, name],
        )
        .unwrap();
        run(c).unwrap();
    }
    run(&a).unwrap();
    // b read a's before its own went out, a read b's after: both say it
    for (c, name) in [(&a, "notes.pdf"), (&b, "Notes.pdf")] {
        assert_eq!(conflicts(c).unwrap()[0].same_file(), Some(name));
    }
    std::fs::remove_dir_all(dir.parent().unwrap()).unwrap();
}

/// A course added on two computers has one folder on both, and so may have two files of one name.
#[test]
fn one_file_name_in_a_folder_of_two_courses_is_said() {
    let (a, b) = (device(), device());
    let t = term(&a);
    let id = course(&a, t, "AA100");
    a.execute("UPDATE courses SET folder = 'AA100'", [])
        .unwrap();
    let other = course(&a, t, "BB200");
    let add = |c: &Connection, course: i64| {
        let sql = "INSERT INTO links (id, course_id, kind, path)
                   VALUES (?1, ?2, 'file', 'Y1T1/AA100/w1.pdf')";
        c.execute(sql, [db::new_id(), course]).unwrap();
    };
    add(&a, id);
    apply(&b, &flush(&a, "aaaa", 1_000).unwrap(), "bbbb").unwrap();
    for (folder, said) in [("BB200", 0), ("aa100", 1)] {
        let sql = "UPDATE courses SET folder = ?2 WHERE id = ?1";
        a.execute(sql, rusqlite::params![other, folder]).unwrap();
        add(&a, other);
        let ops = flush(&a, "aaaa", 2_000).unwrap();
        apply(&b, &ops, "bbbb").unwrap();
        assert_eq!(history::same_file(&b, &ops).unwrap().len(), said);
        a.execute("DELETE FROM links WHERE course_id = ?1", [other])
            .unwrap();
        apply(&b, &flush(&a, "aaaa", 3_000).unwrap(), "bbbb").unwrap();
    }
}

#[test]
fn a_round_mends_a_link_with_the_folders_old_name() {
    let dir = folder("mend");
    let (a, id, l, _) = first(&dir);
    files::rename_folder(&a, files::Folder::Course(id), "BB200").unwrap();
    a.execute("UPDATE links SET path = 'Y1T1/AA100/Lectures/w1.pdf'", [])
        .unwrap();
    run(&a).unwrap();
    assert!(!links::link(&a, l).unwrap().missing);
    std::fs::remove_dir_all(dir.parent().unwrap()).unwrap();
}
