//! Automatic backups: when one is made, where, and which older ones stay.

use std::fs;
use std::path::Path;

use super::tests::{data, temp_dir, terms};
use super::*;

#[test]
fn automatic_backups_come_when_due_and_keep_the_last_five() {
    use super::auto::{self, Every};
    let (dir, db_path) = data("auto");
    let conn = db::open(&db_path, None).unwrap();
    let folder = default_folder(&dir);
    fs::create_dir_all(&folder).unwrap();
    // others' files, however alike, are never deleted
    let others = [
        "Bagel-2020-01-01-1000.db",
        "Bagel-auto-zzzz-2020-01-01-1000.db",
        "Bagel-auto-notes.db",
    ];
    for name in others {
        fs::write(folder.join(name), b"x").unwrap();
    }
    let file = auto::start(&conn, &db_path, None)
        .unwrap()
        .unwrap()
        .run()
        .unwrap();
    auto::finish(&conn, &Ok(file.clone())).unwrap();
    assert_eq!(terms(&file, None), 1);
    assert!(
        auto::start(&conn, &db_path, None).unwrap().is_none(),
        "not due"
    );
    assert_eq!(
        settings::get(&conn, settings::BACKUP_FOLDER).unwrap(),
        None,
        "nobody chose a folder"
    );

    let name = file.file_name().unwrap().to_str().unwrap().to_owned();
    let prefix = name.split_at(name.len() - STAMP_LEN - 3).0.to_owned();
    for day in 1..=6 {
        fs::write(folder.join(format!("{prefix}2020-01-0{day}-1000.db")), b"x").unwrap();
    }
    // the first gets an older name too: made in the same minute, the next would replace it
    fs::rename(&file, folder.join(format!("{prefix}2020-01-07-1000.db"))).unwrap();
    settings::set(&conn, settings::LAST_BACKUP, Some("2020-01-07T10:00")).unwrap();
    let file = auto::start(&conn, &db_path, None)
        .unwrap()
        .unwrap()
        .run()
        .unwrap();
    let mine = |d: u32| {
        folder
            .join(format!("{prefix}2020-01-0{d}-1000.db"))
            .exists()
    };
    assert!((1..=3).all(|d| !mine(d)) && (4..=7).all(mine) && file.exists());
    assert!(others.iter().all(|o| folder.join(o).exists()));

    // a chosen folder that is away is reported, not made again somewhere wrong
    let away = dir.join("away");
    settings::set(&conn, settings::BACKUP_FOLDER, away.to_str()).unwrap();
    let r = auto::start(&conn, &db_path, None).unwrap().unwrap().run();
    auto::finish(&conn, &r).unwrap();
    assert!(r.is_err() && !away.exists());
    assert!(
        settings::get(&conn, settings::AUTO_BACKUP_ERROR)
            .unwrap()
            .is_some()
    );
    assert!(!db::sibling(&db_path, job::SNAPSHOT).exists());
    // and a copy a day stays here meanwhile, however often it is tried
    let here = || fs::read_dir(&folder).unwrap().count();
    let before = here();
    fs::remove_file(&file).unwrap();
    for _ in 0..2 {
        let r = auto::start(&conn, &db_path, None).unwrap().unwrap().run();
        let e = r.unwrap_err().to_string();
        assert!(e.contains("on this computer"), "{e}");
    }
    assert_eq!(here(), before);
    // a backup asked for says only that it failed
    let r = start(&conn, &db_path, &away, None).unwrap().run();
    assert!(!r.unwrap_err().to_string().contains("on this computer"));

    auto::set_every(&conn, Every::Off).unwrap();
    assert!(auto::start(&conn, &db_path, None).unwrap().is_none());
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_computer_set_up_from_a_backup_leaves_the_first_ones_automatic_backups() {
    let (a, a_db) = data("auto-a");
    let b = temp_dir("auto-b");
    let b_db = b.join(db::FILE);
    let shared = a.join("shared");
    fs::create_dir_all(&shared).unwrap();
    // due again, into the shared folder
    let auto_backup = |db_path: &Path| {
        let conn = db::open(db_path, None).unwrap();
        settings::set(&conn, settings::BACKUP_FOLDER, shared.to_str()).unwrap();
        settings::set(&conn, settings::LAST_BACKUP, None).unwrap();
        auto::start(&conn, db_path, None)
            .unwrap()
            .unwrap()
            .run()
            .unwrap()
    };
    let first = auto_backup(&a_db);
    let name = first.file_name().unwrap().to_str().unwrap().to_owned();
    let prefix = &name[..name.len() - STAMP_LEN - 3];
    for day in 1..=4 {
        fs::write(shared.join(format!("{prefix}2020-01-0{day}-1000.db")), b"x").unwrap();
    }
    restore(&first, &b_db, None).unwrap();
    let theirs = auto_backup(&b_db);
    assert!(!theirs.to_str().unwrap().contains(prefix));
    assert!(shared.join(format!("{prefix}2020-01-01-1000.db")).exists());
    assert_eq!(fs::read_dir(&shared).unwrap().count(), 6);
    fs::remove_dir_all(&a).unwrap();
    fs::remove_dir_all(&b).unwrap();
}

#[test]
fn a_new_automatic_backup_outlives_ones_dated_in_the_future() {
    let (dir, db_path) = data("auto-future");
    let conn = db::open(&db_path, None).unwrap();
    settings::set(&conn, settings::AUTO_BACKUP_TAG, Some("abcd")).unwrap();
    let folder = default_folder(&dir);
    fs::create_dir_all(&folder).unwrap();
    let old =
        |year: u32, day: u32| folder.join(format!("Bagel-auto-abcd-{year}-01-0{day}-1200.db"));
    for day in 1..=5 {
        fs::write(old(9999, day), b"x").unwrap();
    }
    fs::write(old(2020, 1), b"x").unwrap();
    let new = auto::start(&conn, &db_path, None)
        .unwrap()
        .unwrap()
        .run()
        .unwrap();
    assert!(new.exists() && old(2020, 1).exists());
    assert!(!old(9999, 1).exists() && !old(9999, 2).exists() && old(9999, 3).exists());
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn the_last_automatic_backup_of_each_month_is_kept_for_half_a_year() {
    let (dir, db_path) = data("auto-months");
    let conn = db::open(&db_path, None).unwrap();
    settings::set(&conn, settings::AUTO_BACKUP_TAG, Some("abcd")).unwrap();
    let folder = default_folder(&dir);
    fs::create_dir_all(&folder).unwrap();
    let first = chrono::Datelike::with_day(&chrono::Local::now().date_naive(), 1).unwrap();
    let old = |months: u32, day: u32| {
        let at = first - chrono::Months::new(months);
        folder.join(format!(
            "Bagel-auto-abcd-{}-{day:02}-1200.db",
            at.format("%Y-%m")
        ))
    };
    for months in 1..=8 {
        for day in [3, 9] {
            fs::write(old(months, day), b"x").unwrap();
        }
    }
    let job = auto::start(&conn, &db_path, None).unwrap().unwrap();
    job.run().unwrap();
    // the newest four, then only the later one of each month
    let kept = |m: u32| (old(m, 3).exists(), old(m, 9).exists());
    assert_eq!([kept(1), kept(2)], [(true, true); 2]);
    assert_eq!([3, 4, 5, 6].map(kept), [(false, true); 4]);
    assert_eq!([kept(7), kept(8)], [(false, false); 2]);
    fs::remove_dir_all(&dir).unwrap();
}
