//! Two computers coming from 1.0.0-beta.3. The files in `beta3/` were written by that version
//! (commit 7a2190e, invented data): both data files' rows, and the sealed files of the sync folder,
//! opened. The desk hasn't read the laptop's two batches; each has a change not sent yet.

use std::path::{Path, PathBuf};

use super::tests::dump;
use super::tests_folder::{count, folder};
use rusqlite::params;

use super::*;
use crate::{courses, db, search, settings, study};

const DESK: &str = include_str!("beta3/desk.sql");
const LAPTOP: &str = include_str!("beta3/laptop.sql");
const FOLDER: &str = include_str!("beta3/folder.txt");
/// The version beta.3 leaves in the data file.
const SCHEMA: usize = 10;

fn data_file(dir: &Path, name: &str, rows: &str) -> PathBuf {
    let path = dir.join(name);
    let folder = dir.display().to_string().replace('\'', "''");
    db::make_old(&path, None, SCHEMA, &rows.replace("SYNC-FOLDER", &folder));
    path
}

/// The sync folder as the two left it, sealed with the code in the desk's data file.
fn sync_folder(dir: &Path) {
    let code = DESK.split("('sync.code','").nth(1).unwrap();
    let key = vault::key_of(code.split('\'').next().unwrap()).unwrap();
    let root = vault::root(dir);
    vault::create(&root, &key, "beta3").unwrap();
    for file in FOLDER.split("== ").skip(1) {
        let (name, text) = file.split_once('\n').unwrap();
        vault::write(&root, name, &key, text.trim_end().as_bytes()).unwrap();
    }
}

#[test]
fn a_beta3_data_file_opens_with_everything_in_it() {
    let dir = folder("beta3-open");
    let path = data_file(&dir, "desk.db", DESK);
    let c = db::open(&path, None).unwrap();
    assert!(schema(&c).unwrap() > SCHEMA);
    for (table, rows) in [
        ("terms", 2),
        ("courses", 3),
        ("assessments", 3),
        ("steps", 1),
        ("links", 1),
        ("library_items", 1),
        ("library_uses", 1),
        ("cv_entries", 1),
        ("applications", 1),
        ("grade_bands", 12),
    ] {
        assert_eq!(count(&c, &format!("SELECT count(*) FROM {table}")), rows);
    }
    let statics = courses::courses(&c, courses::terms(&c).unwrap()[0].id).unwrap()[0].clone();
    assert_eq!((&*statics.code, statics.target), ("AA100", Some(70)));
    assert_eq!(
        courses::standing(&c, statics.id).unwrap().so_far,
        Some(85.0)
    );
    // stored in two characters by a Mac file name, typed in one
    for q in ["m\u{e9}canique", "me\u{301}canique", "statics", "intern"] {
        assert!(!search::search(&c, q).unwrap().is_empty(), "{q}");
    }
    // opened again, there is nothing left to do
    let before = dump(&c);
    drop(c);
    let c = db::open(&path, None).unwrap();
    assert_eq!(dump(&c), before);
    let ok: String = c
        .query_row("PRAGMA integrity_check", [], |r| r.get(0))
        .unwrap();
    assert_eq!(ok, "ok");
    drop(c);
    let _ = std::fs::remove_dir_all(dir.parent().unwrap());
}

#[test]
fn changes_written_by_beta3_arrive_and_both_end_the_same() {
    let dir = folder("beta3-sync");
    sync_folder(&dir);
    let desk = db::open(&data_file(&dir, "desk.db", DESK), None).unwrap();
    let got = run(&desk).unwrap();
    assert_eq!((got.waiting, got.update_needed), (0, false));
    assert!(got.received > 0 && got.sent > 0);
    let statics = |c: &Connection| {
        let term = courses::terms(c).unwrap()[0].id;
        courses::courses(c, term).unwrap()[0].clone()
    };
    assert_eq!(statics(&desk).name, "Statics I");
    // the same target changed on both: one is kept, the other is listed
    let lost: Vec<_> = got.conflicts.iter().map(|x| x.column.as_str()).collect();
    assert_eq!(lost, ["target"]);
    assert_eq!(count(&desk, "SELECT count(*) FROM assessments"), 2);
    assert_eq!(
        count(
            &desk,
            "SELECT count(*) FROM assessments WHERE title = 'Quiz 2' AND score = 12"
        ),
        1
    );

    // the laptop updates later, with a term it had not sent
    let laptop = db::open(&data_file(&dir, "laptop.db", LAPTOP), None).unwrap();
    for _ in 0..2 {
        run(&laptop).unwrap();
        run(&desk).unwrap();
    }
    assert_eq!(dump(&desk), dump(&laptop));
    assert_eq!(statics(&desk).target, statics(&laptop).target);
    assert_eq!(count(&laptop, "SELECT count(*) FROM courses"), 3);
    assert_eq!(count(&desk, "SELECT count(*) FROM terms"), 3);
    // beta.3 sent the new scale's bands and a setting put back only as removed
    let bands = crate::grades::Scale::FourThree.preset_bands();
    let grades = |b: Vec<crate::grades::Band>| b.into_iter().map(|b| b.grade).collect::<Vec<_>>();
    assert_eq!(grades(study::bands(&desk).unwrap()), grades(bands));
    let subfolders = settings::get(&desk, settings::SUBFOLDERS).unwrap();
    assert_eq!(subfolders.as_deref(), Some("[\"Lectures\"]"));

    // and it goes on from there
    let id = statics(&laptop).id;
    laptop
        .execute("UPDATE courses SET credits = 6 WHERE id = ?1", [id])
        .unwrap();
    run(&laptop).unwrap();
    assert_eq!(run(&desk).unwrap().conflicts.len(), 0);
    assert_eq!(statics(&desk).credits, 6.0);
    drop((desk, laptop));
    let _ = std::fs::remove_dir_all(dir.parent().unwrap());
}

/// 12.5% and 7.5 credits while the laptop still has 1.0.0-beta.3, which can read only whole ones.
#[test]
fn decimals_wait_until_beta3_is_updated() {
    let dir = folder("beta3-decimals");
    sync_folder(&dir);
    let desk = db::open(&data_file(&dir, "desk.db", DESK), None).unwrap();
    let laptop = db::open(&data_file(&dir, "laptop.db", LAPTOP), None).unwrap();
    // beta.3 stops at a batch by this number, in the same words as here
    let version = |v: usize| {
        let v = i64::try_from(v).unwrap();
        laptop.pragma_update(None, "user_version", v).unwrap();
    };
    let new = schema(&laptop).unwrap();
    assert!(new > SCHEMA);
    version(SCHEMA);
    run(&laptop).unwrap();
    run(&desk).unwrap();

    let (quiz, course): (i64, i64) = desk
        .query_row("SELECT id, course_id FROM assessments LIMIT 1", [], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })
        .unwrap();
    let set = |c: &Connection, weight: f64, credits: f64| {
        c.execute(
            "UPDATE assessments SET weight = ?1 WHERE id = ?2",
            params![weight, quiz],
        )
        .unwrap();
        c.execute(
            "UPDATE courses SET credits = ?1 WHERE id = ?2",
            params![credits, course],
        )
        .unwrap();
    };
    let kinds = |c: &Connection| -> (String, String) {
        c.query_row(
            "SELECT typeof(a.weight), typeof(c.credits) FROM assessments a
             JOIN courses c ON c.id = a.course_id WHERE a.id = ?1",
            [quiz],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap()
    };
    set(&desk, 12.5, 7.5);
    run(&desk).unwrap();
    let before = dump(&laptop);
    let got = run(&laptop).unwrap();
    assert!(got.update_needed && got.received == 0);
    assert_eq!(dump(&laptop), before, "nothing it can't read got in");

    // what beta.3 writes still arrives; its older whole number loses to the later decimal
    laptop
        .execute(
            "UPDATE courses SET name = 'Renamed' WHERE id = ?1",
            [course],
        )
        .unwrap();
    run(&laptop).unwrap();
    run(&desk).unwrap();
    let c = courses::course(&desk, course).unwrap();
    assert_eq!((&*c.name, c.credits), ("Renamed", 7.5));

    // updated, it gets everything, and a whole number is still stored as one
    version(new);
    run(&laptop).unwrap();
    assert_eq!(dump(&laptop), dump(&desk));
    assert_eq!(courses::assessment(&laptop, quiz).unwrap().weight, 12.5);
    assert_eq!(kinds(&laptop), ("real".into(), "real".into()));
    set(&laptop, 10.0, 6.0);
    run(&laptop).unwrap();
    assert_eq!(run(&desk).unwrap().conflicts, []);
    assert_eq!(kinds(&desk), ("integer".into(), "integer".into()));
    set(&desk, 10.0, 6.0);
    assert_eq!(run(&desk).unwrap().sent, 0, "10.0 over 10 is no change");
    drop((desk, laptop));
    let _ = std::fs::remove_dir_all(dir.parent().unwrap());
}
