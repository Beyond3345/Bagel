use super::*;

mod journal;
mod reliable;
mod update;

fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("bagel-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

/// A folder that is there, as one the person chose is.
fn made_folder(dir: &Path, name: &str) -> PathBuf {
    let folder = dir.join(name);
    fs::create_dir_all(&folder).unwrap();
    folder
}

fn terms(path: &Path, key: Option<&Key>) -> i64 {
    db::open(path, key)
        .unwrap()
        .query_row("SELECT count(*) FROM terms", [], |r| r.get(0))
        .unwrap()
}

#[test]
fn plain_round_trip_and_newer_refused() {
    let dir = temp_dir("backup-plain");
    let db_path = dir.join("bagel.db");
    let folder = made_folder(&dir, "cloud");
    let conn = db::open(&db_path, None).unwrap();
    conn.execute_batch("INSERT INTO terms (year, name) VALUES ('Year 1', '學期一')")
        .unwrap();
    let file = backup(&conn, &db_path, &folder, None).unwrap();
    assert!(
        file.file_name()
            .unwrap()
            .to_string_lossy()
            .starts_with("Bagel-")
    );
    assert!(!lock_beside(&file).exists());
    let mut read_only = fs::metadata(&file).unwrap().permissions();
    read_only.set_readonly(true);
    fs::set_permissions(&file, read_only).unwrap();
    assert_eq!(
        settings::get(&conn, settings::BACKUP_FOLDER).unwrap(),
        Some(folder.display().to_string())
    );
    assert!(
        settings::get(&conn, settings::LAST_BACKUP)
            .unwrap()
            .is_some()
    );
    conn.execute_batch("INSERT INTO terms (year, name) VALUES ('Year 1', 'Term 2')")
        .unwrap();
    drop(conn);

    let done = restore(&file, &db_path, None).unwrap();
    assert_eq!(done.lock, LockAfter::Off);
    assert_eq!(terms(&db_path, None), 1);
    assert_eq!(terms(&done.kept.unwrap(), None), 2);

    let newer = dir.join("newer.db");
    fs::write(&newer, fs::read(&file).unwrap()).unwrap();
    Connection::open(&newer)
        .unwrap()
        .execute_batch("PRAGMA user_version = 999")
        .unwrap();
    let err = restore(&newer, &db_path, None).unwrap_err().to_string();
    assert!(err.contains("newer Bagel"), "{err}");
    assert_eq!(
        terms(&db_path, None),
        1,
        "a refused restore changed the file"
    );
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn encrypted_round_trip_here_and_on_a_second_computer() {
    let dir = temp_dir("backup-enc");
    let db_path = dir.join("bagel.db");
    let folder = dir.join("Backups");
    db::open(&db_path, None)
        .unwrap()
        .execute_batch("INSERT INTO terms (year, name) VALUES ('Year 1', 'Term 1')")
        .unwrap();
    lock::turn_on_lock(&dir, "pw").unwrap();
    let key = lock::unlock(&dir, "pw").unwrap();
    lock::encrypt_db(&db_path, &key).unwrap();

    let conn = db::open(&db_path, Some(&key)).unwrap();
    let file = backup(&conn, &db_path, &folder, Some(&key)).unwrap();
    assert!(db::is_encrypted(&file).unwrap());
    assert!(lock_beside(&file).exists());
    conn.execute_batch("INSERT INTO terms (year, name) VALUES ('Year 1', 'Term 2')")
        .unwrap();
    drop(conn);

    assert!(
        restore(&file, &db_path, None).is_err(),
        "restored without a key"
    );
    restore(&file, &db_path, Some(&key)).unwrap();
    assert_eq!(terms(&db_path, Some(&key)), 1);

    // A second computer: an empty data folder, the backup unlocked with its password.
    let other = temp_dir("backup-enc-other");
    let other_db = other.join("bagel.db");
    assert!(lock::unlock_backup(&file, &other, "wrong").is_err());
    let backup_key = lock::unlock_backup(&file, &other, "pw").unwrap();
    restore(&file, &other_db, Some(&backup_key)).unwrap();
    let state = lock::lock_state(&other).unwrap();
    assert!(state.on && state.encrypted && !state.touch_id);
    let unlocked = lock::unlock(&other, "pw").unwrap();
    assert_eq!(terms(&other_db, Some(&unlocked)), 1);

    // A plain backup restored over an encrypted install leaves the lock on, unencrypted.
    lock::decrypt_db(&db_path, &key).unwrap();
    let conn = db::open(&db_path, None).unwrap();
    let plain = backup(&conn, &db_path, &made_folder(&dir, "Plain"), None).unwrap();
    drop(conn);
    lock::encrypt_db(&db_path, &key).unwrap();
    restore(&plain, &db_path, Some(&key)).unwrap();
    assert!(!lock::lock_state(&dir).unwrap().encrypted);
    assert_eq!(terms(&db_path, None), 1);

    fs::remove_dir_all(&dir).unwrap();
    fs::remove_dir_all(&other).unwrap();
}

/// A data folder with one term, its database closed.
fn data(name: &str) -> (PathBuf, PathBuf) {
    let dir = temp_dir(name);
    let db_path = dir.join(db::FILE);
    add_term(&db_path, None, "Term 1");
    (dir, db_path)
}

fn add_term(path: &Path, key: Option<&Key>, name: &str) {
    let conn = db::open(path, key).unwrap();
    crate::courses::add_term(&conn, "Year 1", name, None, None).unwrap();
}

/// Turns the lock and encryption on.
fn encrypt(dir: &Path, password: &str) -> Key {
    lock::turn_on_lock(dir, password).unwrap();
    let key = lock::unlock(dir, password).unwrap();
    lock::encrypt_db(&dir.join(db::FILE), &key).unwrap();
    key
}

fn back_up(db_path: &Path, key: Option<&Key>, folder: &Path) -> PathBuf {
    fs::create_dir_all(folder).unwrap();
    backup(&db::open(db_path, key).unwrap(), db_path, folder, key).unwrap()
}

#[test]
fn each_restore_keeps_its_own_copy_of_the_data_before_it() {
    let (dir, db_path) = data("restore-twice");
    let one = back_up(&db_path, None, &dir.join("one"));
    let two = back_up(&db_path, None, &dir.join("two"));
    add_term(&db_path, None, "Precious");
    let first = restore(&one, &db_path, None).unwrap().kept.unwrap();
    let second = restore(&two, &db_path, None).unwrap().kept.unwrap();
    assert_ne!(first, second);
    assert_eq!((terms(&first, None), terms(&second, None)), (2, 1));
    // a second copy in the same minute is numbered, and still dated by its name
    let numbered = dir.join(format!("{KEPT}2020-01-02-0304-12.db"));
    fs::copy(&first, &numbered).unwrap();
    assert_eq!(made(&numbered), stamp("2020-01-02-0304"));
    // and the kept copy is itself a backup
    restore(&first, &db_path, None).unwrap();
    assert_eq!(terms(&db_path, None), 2);
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_backup_is_described_before_it_is_restored() {
    let (dir, db_path) = data("check");
    let file = back_up(&db_path, None, &dir.join("b"));
    let c = check(&file, &dir, None).unwrap();
    assert_eq!((c.terms, c.courses, c.lock), (1, 0, LockAfter::Off));
    assert_eq!(c.version.as_deref(), Some(env!("CARGO_PKG_VERSION")));
    assert_eq!(c.made.unwrap().date(), chrono::Local::now().date_naive());

    let refused = |name: &str, bytes: &[u8], says: &str| {
        let p = dir.join(name);
        fs::write(&p, bytes).unwrap();
        let e = check(&p, &dir, None).unwrap_err().to_string();
        assert!(e.contains(says), "{name}: {e}");
    };
    let mut cut = fs::read(&file).unwrap();
    cut.truncate(cut.len() / 2);
    refused("cut.db", &cut, "damaged");
    refused("empty.db", b"", "isn't a Bagel backup");
    let other = dir.join("other.db");
    Connection::open(&other)
        .unwrap()
        .execute_batch("CREATE TABLE notes (x); PRAGMA user_version = 3;")
        .unwrap();
    let e = check(&other, &dir, None).unwrap_err().to_string();
    assert!(e.contains("isn't a Bagel backup"), "{e}");
    let e = check(&dir.join("gone.db"), &dir, None).unwrap_err();
    assert!(e.to_string().contains("isn't there"), "{e}");
    assert_eq!(terms(&db_path, None), 1);
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_backup_from_another_lock_brings_its_password() {
    // the backup is made under "old"; the data now has the lock "new"
    let (dir, db_path) = data("other-lock");
    let old = encrypt(&dir, "old");
    let file = back_up(&db_path, Some(&old), &dir.join("b"));
    lock::decrypt_db(&db_path, &old).unwrap();
    lock::turn_off_lock(&dir).unwrap();
    let new = encrypt(&dir, "new");
    add_term(&db_path, Some(&new), "Term 2");

    assert!(lock::unlock_backup(&file, &dir, "new").is_err());
    let key = lock::unlock_backup(&file, &dir, "old").unwrap();
    assert_eq!(
        check(&file, &dir, Some(&key)).unwrap().lock,
        LockAfter::FromBackup
    );
    let kept = restore(&file, &db_path, Some(&key)).unwrap().kept.unwrap();
    assert!(lock::unlock(&dir, "new").is_err());
    let key = lock::unlock(&dir, "old").unwrap();
    assert_eq!(terms(&db_path, Some(&key)), 1);
    assert!(!lock::lock_state(&dir).unwrap().touch_id);

    // the data before it comes back with its own password
    let key = lock::unlock_backup(&kept, &dir, "new").unwrap();
    restore(&kept, &db_path, Some(&key)).unwrap();
    assert_eq!(terms(&db_path, Some(&key)), 2);
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_backup_opens_with_the_password_changed_since() {
    let (dir, db_path) = data("changed-password");
    let key = encrypt(&dir, "first");
    let file = back_up(&db_path, Some(&key), &dir.join("b"));
    lock::change_password(&dir, &key, "second").unwrap();
    for secret in ["first", "second"] {
        let k = lock::unlock_backup(&file, &dir, secret).unwrap();
        let after = check(&file, &dir, Some(&k)).unwrap().lock;
        assert_eq!(after, LockAfter::KeptEncrypted);
    }
    // without its lock file, the current lock still opens it
    fs::remove_file(lock_beside(&file)).unwrap();
    let k = lock::unlock_backup(&file, &dir, "second").unwrap();
    restore(&file, &db_path, Some(&k)).unwrap();
    assert!(lock::unlock(&dir, "second").is_ok());
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_failed_restore_changes_neither_the_data_nor_the_lock() {
    let (dir, db_path) = data("failed");
    let old = encrypt(&dir, "old");
    let file = back_up(&db_path, Some(&old), &dir.join("b"));
    lock::decrypt_db(&db_path, &old).unwrap();
    lock::turn_off_lock(&dir).unwrap();
    let key = lock::unlock_backup(&file, &dir, "old").unwrap();
    let mut bytes = fs::read(&file).unwrap();
    bytes.truncate(8192);
    fs::write(&file, bytes).unwrap();
    assert!(restore(&file, &db_path, Some(&key)).is_err());
    fs::remove_file(&file).unwrap();
    assert!(restore(&file, &db_path, Some(&key)).is_err());
    assert!(!lock::lock_state(&dir).unwrap().on);
    assert!(lock::open_data(&dir, None).is_ok());
    let left: Vec<_> = fs::read_dir(&dir)
        .unwrap()
        .flatten()
        .map(|e| e.file_name().into_string().unwrap())
        .filter(|n| n != "b" && n != db::FILE)
        .collect();
    assert_eq!(left, Vec::<String>::new());
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_crash_during_a_restore_is_finished_or_undone() {
    let (dir, db_path) = data("crash");
    let old = encrypt(&dir, "old");
    let file = back_up(&db_path, Some(&old), &dir.join("b"));
    lock::decrypt_db(&db_path, &old).unwrap();
    lock::turn_off_lock(&dir).unwrap();
    let incoming = db::sibling(&db_path, INCOMING);

    // before the swap: the data and the lock stay as they were
    fs::copy(&file, &incoming).unwrap();
    lock::stage(&lock_beside(&file), &staged_lock(&dir)).unwrap();
    recover(&dir).unwrap();
    assert!(!lock::lock_state(&dir).unwrap().on);
    assert!(!incoming.exists() && !staged_lock(&dir).exists());
    lock::open_data(&dir, None).unwrap();

    // after the swap: the lock follows the data
    lock::stage(&lock_beside(&file), &staged_lock(&dir)).unwrap();
    fs::copy(&file, &db_path).unwrap();
    recover(&dir).unwrap();
    let key = lock::unlock(&dir, "old").unwrap();
    lock::open_data(&dir, Some(&key)).unwrap();
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_restore_turns_sync_off_and_joining_again_works() {
    let dir = temp_dir("restore-sync");
    let (data, shared) = (dir.join("data"), dir.join("sync"));
    fs::create_dir_all(&data).unwrap();
    fs::create_dir_all(&shared).unwrap();
    let db_path = data.join(db::FILE);
    let a = db::open(&db_path, None).unwrap();
    let b = db::open_in_memory().unwrap();
    crate::courses::add_term(&a, "Year 1", "Term 1", None, None).unwrap();
    let code = sync::turn_on(&a, &shared, "A").unwrap();
    let id = sync::this_device(&a).unwrap().unwrap();
    sync::add_device(&a).unwrap();
    sync::join(&b, &shared, &code, "B").unwrap();
    sync::run(&a).unwrap();
    let file = backup(&a, &db_path, &made_folder(&dir, "b"), None).unwrap();
    drop(a);

    assert!(restore(&file, &db_path, None).unwrap().sync_was_on);
    let a = db::open(&db_path, None).unwrap();
    assert!(!sync::is_on(&a).unwrap());
    // the backup may be another computer's, which still syncs: its entry stays in the folder
    assert!(sync::devices(&b).unwrap().iter().any(|x| x.id == id));

    sync::add_device(&b).unwrap();
    sync::join(&a, &shared, &code, "A").unwrap();
    assert_ne!(sync::this_device(&a).unwrap().unwrap(), id);
    crate::courses::add_term(&a, "Year 1", "Term 2", None, None).unwrap();
    sync::run(&a).unwrap();
    sync::run(&b).unwrap();
    assert_eq!(crate::courses::terms(&b).unwrap().len(), 2);
    fs::remove_dir_all(&dir).unwrap();
}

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
fn a_lock_whose_file_cannot_be_read_is_said_to_be_removed() {
    let (dir, db_path) = data("bad-lock");
    let file = back_up(&db_path, None, &dir.join("b"));
    fs::write(lock::lock_path(&dir), b"{ not a lock").unwrap();
    assert_eq!(check(&file, &dir, None).unwrap().lock, LockAfter::Removed);
    let done = restore(&file, &db_path, None).unwrap();
    assert_eq!(done.lock, LockAfter::Removed);
    assert!(!lock::lock_state(&dir).unwrap().on);
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn copies_readable_after_encrypting_are_found() {
    let (dir, db_path) = data("readable");
    let chosen = made_folder(&dir, "chosen");
    let conn = db::open(&db_path, None).unwrap();
    let plain = backup(&conn, &db_path, &chosen, None).unwrap();
    let known = folders(Some(&conn), &dir);
    drop(conn);
    fs::copy(&db_path, dir.join("bagel.db.before-restore")).unwrap();
    let key = encrypt(&dir, "pw");
    fs::create_dir_all(dir.join("hand-in/kept/1")).unwrap();
    assert_eq!(readable_copies(&dir, &known).len(), 2);
    fs::write(dir.join("hand-in/kept/1/report.pdf"), b"x").unwrap();
    let found = readable_copies(&dir, &known);
    assert_eq!(found.len(), 3);
    assert!(found.contains(&plain) && !found.contains(&db_path));

    fs::remove_file(&plain).unwrap();
    let sealed = back_up(&db_path, Some(&key), &chosen);
    assert!(!readable_copies(&dir, &known).contains(&sealed));
    assert!(recent(&known, 5).iter().any(|(p, _)| *p == sealed));
    fs::remove_dir_all(&dir).unwrap();
}
