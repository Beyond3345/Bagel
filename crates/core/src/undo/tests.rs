use std::path::PathBuf;

use super::*;
use crate::courses::{self, AssessmentInput, CourseInput};
use crate::links::{self, Owner};
use crate::sync::{apply, flush, install};
use crate::{db, files, library, search, steps};

/// A device that syncs, with a term.
fn device() -> (Connection, i64) {
    let c = db::open_in_memory().unwrap();
    install(&c).unwrap();
    let term = courses::add_term(&c, "Year 1", "Term 1", None, None).unwrap();
    (c, term)
}

fn course(c: &Connection, term: i64) -> i64 {
    let input = CourseInput {
        code: "COMP1080".into(),
        name: "Hydraulics".into(),
        credits: 3.0,
        ..Default::default()
    };
    courses::add_course(c, term, &input).unwrap()
}

fn quiz(c: &Connection, course: i64) -> i64 {
    let input = AssessmentInput {
        kind: "quiz".into(),
        title: "Quiz 1".into(),
        weight: 10.0,
        due: "2027-03-01".into(),
        ..Default::default()
    };
    courses::add_assessment(c, course, &input).unwrap()
}

fn dump(c: &Connection) -> String {
    let mut out = String::new();
    for (t, pk) in tables() {
        let mut st = c
            .prepare(&format!("SELECT {pk} FROM {t} ORDER BY 1"))
            .unwrap();
        let ids: Vec<Value> = st
            .query_map([], |r| r.get(0))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap();
        for id in ids {
            // this device's own settings (sync's clock) are not the action's
            if matches!(&id, Value::Text(k) if crate::sync::capture::local_setting(k)) {
                continue;
            }
            let row = read_row(c, t, pk, &id, &columns(c, t).unwrap()).unwrap();
            let _ = writeln!(out, "{t} {row:?}");
        }
    }
    out
}

fn temp(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("bagel-undo-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("uni")).unwrap();
    dir
}

#[test]
fn a_removed_course_comes_back_whole_here_and_on_other_devices() {
    let dir = temp("course");
    let (a, term) = device();
    let id = course(&a, term);
    files::turn_on(&a, &dir.join("uni"), &files::ENGLISH.map(String::from)).unwrap();
    let file = dir.join("uni/Y1T1/COMP1080/Labs/lab.pdf");
    std::fs::write(&file, b"lab").unwrap();
    let work = quiz(&a, id);
    courses::set_score(&a, work, Some(81.5)).unwrap();
    steps::add_step(&a, work, "Read the brief").unwrap();
    let link = links::add_link(&a, Owner::Assessment(work), "file", &file, None).unwrap();
    let item = library::ItemInput {
        kind: "book".into(),
        title: "Pipe flow".into(),
        ..Default::default()
    };
    let item = library::add_item(&a, &item).unwrap();
    a.execute_batch(&format!(
        "INSERT INTO library_uses (id, item_id, assessment_id) VALUES (9, {item}, {work});
         INSERT INTO classes VALUES (5, {id}, 'Lecture', NULL, '2027-01-11T09:00', '2027-01-11T10:00');
         INSERT INTO cv_sections VALUES (3, 'Projects', 'entries', 0, 0);
         INSERT INTO cv_entries (id, section_id, title, assessment_id) VALUES (4, 3, 'Dam model', {work});
         INSERT INTO attachments (id, entry_id, name, bytes, added) VALUES (6, 4, 'a.png', x'00ff10', '2027-01-01');
         INSERT INTO link_local_paths VALUES ({link}, '/elsewhere/lab.pdf');"
    ))
    .unwrap();
    library::reindex(&a, item).unwrap();
    let b = db::open_in_memory().unwrap();
    install(&b).unwrap();
    apply(&b, &flush(&a, "aaaa", 1_000).unwrap(), "bbbb").unwrap();
    let (before, there) = (dump(&a), dump(&b));
    let found = |c: &Connection| {
        ["Hydraulics", "Quiz", "lab.pdf", "Pipe"].map(|q| search::search(c, q).unwrap().len())
    };
    let hits = found(&a);

    let (note, undo) = record(&a, || files::remove_course(&a, id, true)).unwrap();
    assert_eq!(note, None);
    assert!(!file.exists() && courses::course(&a, id).is_err());
    apply(&b, &flush(&a, "aaaa", 2_000).unwrap(), "bbbb").unwrap();
    assert!(courses::course(&b, id).is_err());

    assert_eq!(undo.run(&a).unwrap(), None);
    assert_eq!(dump(&a), before);
    assert_eq!(std::fs::read(&file).unwrap(), b"lab");
    assert_eq!(found(&a), hits);
    apply(&b, &flush(&a, "aaaa", 3_000).unwrap(), "bbbb").unwrap();
    assert_eq!(dump(&b), there);
    assert!(undo.run(&a).is_err(), "once is enough");
    assert_eq!(dump(&a), before);

    // removing a record takes its attachment along, bytes and all
    let ((), undo) = record(&a, || crate::cv::remove_entry(&a, 4)).unwrap();
    assert!(!dump(&a).contains("a.png"));
    undo.run(&a).unwrap();
    assert_eq!(dump(&a), before);
    // a course goes out before the people it names
    a.execute_batch(&format!(
        "INSERT INTO people (id, name) VALUES (7, 'Sam Sample');
         UPDATE courses SET lecturer_id = 7 WHERE id = {id};"
    ))
    .unwrap();
    apply(&b, &flush(&a, "aaaa", 4_000).unwrap(), "bbbb").unwrap();
    let there = dump(&b);
    let ((), undo) = record(&a, || crate::cv::remove_person(&a, 7)).unwrap();
    apply(&b, &flush(&a, "aaaa", 5_000).unwrap(), "bbbb").unwrap();
    undo.run(&a).unwrap();
    apply(&b, &flush(&a, "aaaa", 6_000).unwrap(), "bbbb").unwrap();
    assert_eq!(dump(&b), there);
    let named: bool = a
        .query_row("SELECT lecturer_id = 7 FROM courses", [], |r| r.get(0))
        .unwrap();
    assert!(named);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_file_that_cannot_come_back_is_named() {
    let dir = temp("file");
    let (c, term) = device();
    let id = course(&c, term);
    files::turn_on(&c, &dir.join("uni"), &files::ENGLISH.map(String::from)).unwrap();
    let file = dir.join("uni/Y1T1/COMP1080/Labs/lab.pdf");
    std::fs::write(&file, b"old").unwrap();
    let link = links::add_link(&c, Owner::Course(id), "file", &file, None).unwrap();
    let ((), undo) = record(&c, || files::remove_link(&c, link, true)).unwrap();
    std::fs::write(&file, b"new").unwrap();
    let note = undo.run(&c).unwrap().unwrap();
    assert!(note.contains("lab.pdf is still in the Trash"), "{note}");
    assert_eq!(std::fs::read(&file).unwrap(), b"new");
    assert!(links::link(&c, link).is_ok());

    // its folder has another name by now: the old one is not made again beside it
    let ((), undo) = record(&c, || files::remove_link(&c, link, true)).unwrap();
    files::rename_folder(&c, files::Folder::Course(id), "NEW1080").unwrap();
    let note = undo.run(&c).unwrap().unwrap();
    assert!(note.contains("renamed or moved since"), "{note}");
    assert!(!dir.join("uni/Y1T1/COMP1080").exists());
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_status_goes_back_with_its_mark_unless_changed_since() {
    let (c, term) = device();
    let id = course(&c, term);
    let work = quiz(&c, id);
    let before = dump(&c);
    let submit = || record(&c, || courses::set_status(&c, work, "submitted")).unwrap();
    let ((), undo) = submit();
    undo.run(&c).unwrap();
    assert_eq!(courses::assessment(&c, work).unwrap().status, "pending");
    // the note that the user decided says "no", and is not deleted: a deleted one stays deleted
    let note = format!("status.by_user.{work}");
    let value = crate::settings::get(&c, &note).unwrap();
    assert_eq!(value.as_deref(), Some("0"));
    c.execute("DELETE FROM settings WHERE key = ?1", [&note])
        .unwrap();
    assert_eq!(dump(&c), before);

    let ((), undo) = submit();
    courses::set_score(&c, work, Some(70.0)).unwrap();
    undo.run(&c).unwrap_err();
    let a = courses::assessment(&c, work).unwrap();
    assert_eq!((a.status.as_str(), a.score), ("graded", Some(70.0)));
}

#[test]
fn what_cannot_go_back_changes_nothing_and_says_why() {
    let (c, term) = device();
    let id = course(&c, term);
    let work = quiz(&c, id);
    let step = steps::add_step(&c, work, "Read the brief").unwrap();
    let ((), undo) = record(&c, || steps::remove_step(&c, step)).unwrap();
    courses::remove_assessment(&c, work).unwrap();
    let e = undo.run(&c).unwrap_err().to_string();
    assert!(e.contains("has been removed since"), "{e}");
    assert!(c.is_autocommit());

    let ((), undo) = record(&c, || courses::remove_course(&c, id, true)).unwrap();
    let new = course(&c, term);
    let e = undo.run(&c).unwrap_err().to_string();
    assert!(e.contains("something else has its name"), "{e}");
    assert!(courses::course(&c, new).is_ok() && c.is_autocommit());

    // an action that fails leaves nothing behind, and later ones are not noted
    assert!(record(&c, || courses::remove_course(&c, 1, true)).is_err());
    let left: i64 = c
        .query_row(
            "SELECT count(*) FROM sqlite_temp_master WHERE name LIKE 'undo%'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(left, 0);
}

#[test]
fn a_removal_can_be_put_back_for_30_days() {
    let dir = temp("kept");
    let (a, term) = device();
    let id = course(&a, term);
    files::turn_on(&a, &dir.join("uni"), &files::ENGLISH.map(String::from)).unwrap();
    let file = dir.join("uni/Y1T1/COMP1080/Labs/lab.pdf");
    std::fs::write(&file, b"lab").unwrap();
    let work = quiz(&a, id);
    let step = steps::add_step(&a, work, "Read the brief").unwrap();
    let before = dump(&a);

    // a step, then the course it was in
    let ((), undo) = record(&a, || steps::remove_step(&a, step)).unwrap();
    keep(&a, "Step removed", &undo).unwrap().unwrap();
    let (_, undo) = record(&a, || files::remove_course(&a, id, true)).unwrap();
    keep(&a, "Course removed", &undo).unwrap().unwrap();
    drop(undo);
    assert!(!file.exists());
    let list = kept(&a).unwrap();
    let names: Vec<&str> = list.iter().map(|k| k.name.as_str()).collect();
    assert_eq!(
        names,
        ["COMP1080 Hydraulics", "COMP1080 · Quiz 1 · Read the brief"]
    );
    // the step needs its course first
    let e = put_back(&a, list[1].id).unwrap_err().to_string();
    assert!(e.contains("belonged to"), "{e}");
    assert_eq!(put_back(&a, list[0].id).unwrap(), None);
    assert_eq!(put_back(&a, list[1].id).unwrap(), None);
    assert!(file.exists());
    assert_eq!(kept(&a).unwrap(), []);
    assert_eq!(dump(&a), before);

    // a change is not a removal, and what is old goes
    let ((), undo) = record(&a, || courses::set_score(&a, work, Some(70.))).unwrap();
    assert_eq!(keep(&a, "Mark changed", &undo).unwrap(), None);
    let ((), undo) = record(&a, || courses::remove_assessment(&a, work)).unwrap();
    keep(&a, "Assessment removed", &undo).unwrap().unwrap();
    a.execute("UPDATE recently_removed SET at = '2020-01-01T10:00'", [])
        .unwrap();
    forget_old(&a).unwrap();
    assert_eq!(kept(&a).unwrap(), []);
    let _ = std::fs::remove_dir_all(&dir);
}
