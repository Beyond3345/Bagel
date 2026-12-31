//! What a backup promises: it is where the person chose, it is whole, nothing replaces it, and
//! what was deleted isn't in it.

use super::*;

fn get(conn: &Connection, key: &str) -> Option<String> {
    settings::get(conn, key).unwrap()
}

#[test]
fn a_chosen_folder_that_is_away_is_not_made_again() {
    let (dir, db_path) = data("away");
    let conn = db::open(&db_path, None).unwrap();
    let away = dir.join("Cloud/Backups");
    let e = backup(&conn, &db_path, &away, None).unwrap_err();
    assert!(e.to_string().contains("isn't there"), "{e}");
    assert!(!dir.join("Cloud").exists());
    assert_eq!(get(&conn, settings::LAST_BACKUP), None);
    // Bagel's own is made, and doesn't count as chosen
    backup(&conn, &db_path, &default_folder(&dir), None).unwrap();
    assert_eq!(get(&conn, settings::BACKUP_FOLDER), None);
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn backups_of_one_minute_are_all_kept() {
    let (dir, db_path) = data("one-minute");
    let folder = made_folder(&dir, "b");
    let first = back_up(&db_path, None, &folder);
    add_term(&db_path, None, "Term 2");
    let second = back_up(&db_path, None, &folder);
    assert_ne!(first, second);
    assert_eq!((terms(&first, None), terms(&second, None)), (1, 2));
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_backup_by_hand_clears_the_failed_automatic_one() {
    let (dir, db_path) = data("clears");
    let conn = db::open(&db_path, None).unwrap();
    settings::set(&conn, settings::BACKUP_FOLDER, dir.join("away").to_str()).unwrap();
    let r = auto::start(&conn, &db_path, None).unwrap().unwrap().run();
    auto::finish(&conn, &r).unwrap();
    assert!(get(&conn, settings::AUTO_BACKUP_ERROR).is_some());
    backup(&conn, &db_path, &made_folder(&dir, "good"), None).unwrap();
    assert_eq!(get(&conn, settings::AUTO_BACKUP_ERROR), None);
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_copy_cut_short_is_listed_and_goes_with_the_next_backup() {
    let (dir, db_path) = data("half");
    let conn = db::open(&db_path, None).unwrap();
    settings::set(&conn, settings::AUTO_BACKUP_TAG, Some("abcd")).unwrap();
    let folder = made_folder(&dir, "Backups");
    let half = |tag| folder.join(format!("Bagel-auto-{tag}-2020-01-01-1000.db.partial"));
    // the other is another computer's, perhaps still being made
    for tag in ["abcd", "ffff"] {
        fs::copy(&db_path, half(tag)).unwrap();
    }
    let known = folders(Some(&conn), &dir);
    assert!(readable_copies(&dir, &known).contains(&half("abcd")));
    assert!(
        recent(&known, None).is_empty(),
        "never offered for a restore"
    );
    let job = auto::start(&conn, &db_path, None).unwrap().unwrap();
    job.run().unwrap();
    assert!(!half("abcd").exists() && half("ffff").exists());
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn data_without_a_term_is_backed_up_too() {
    let dir = temp_dir("no-term");
    let db_path = dir.join(db::FILE);
    let conn = db::open(&db_path, None).unwrap();
    assert!(auto::start(&conn, &db_path, None).unwrap().is_none());
    conn.execute_batch("INSERT INTO library_items (kind, title) VALUES ('book', 'Clay')")
        .unwrap();
    assert!(auto::start(&conn, &db_path, None).unwrap().is_some());
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_failure_says_why() {
    use std::io::{Error as Io, ErrorKind};
    let full = Error::from(Io::from(ErrorKind::StorageFull)).to_string();
    assert!(full.contains("disk is full"), "{full}");
    let code = |c| {
        let e = rusqlite::ffi::Error::new(c);
        Error::from(rusqlite::Error::SqliteFailure(e, None)).to_string()
    };
    assert!(code(rusqlite::ffi::SQLITE_FULL).contains("disk is full"));
    assert!(code(rusqlite::ffi::SQLITE_CANTOPEN).contains("couldn't be opened"));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let (dir, db_path) = data("refused");
        let folder = made_folder(&dir, "ro");
        let mode = |m| fs::set_permissions(&folder, fs::Permissions::from_mode(m)).unwrap();
        mode(0o555);
        let conn = db::open(&db_path, None).unwrap();
        let e = backup(&conn, &db_path, &folder, None).unwrap_err();
        assert!(e.to_string().contains("isn't allowed"), "{e}");
        assert!(!db::sibling(&db_path, "snapshot").exists());
        mode(0o755);
        fs::remove_dir_all(&dir).unwrap();
    }
}

fn holds(file: &Path, text: &str) -> bool {
    let bytes = fs::read(file).unwrap();
    bytes.windows(text.len()).any(|w| w == text.as_bytes())
}

#[test]
fn what_was_deleted_is_not_in_the_file_or_its_backups() {
    let (dir, db_path) = data("deleted");
    let text = "a reference in confidence";
    let add = "INSERT INTO people (name, email) VALUES ('Referee', ?1)";
    // deleted by an older Bagel, which left it in the file
    let old = Connection::open(&db_path).unwrap();
    old.execute_batch("PRAGMA secure_delete = OFF;").unwrap();
    old.execute(add, [text]).unwrap();
    old.execute("DELETE FROM people", []).unwrap();
    drop(old);
    assert!(holds(&db_path, text));
    let conn = lock::open_data(&dir, None).unwrap();
    assert!(!holds(&db_path, text));

    conn.execute(add, [text]).unwrap();
    assert!(holds(&db_path, text));
    conn.execute("DELETE FROM people", []).unwrap();
    let file = backup(&conn, &db_path, &made_folder(&dir, "b"), None).unwrap();
    assert!(!holds(&db_path, text) && !holds(&file, text));

    // a large file with much empty room is rewritten before the backup
    conn.execute(add, ["x".repeat(24 << 20)]).unwrap();
    conn.execute("DELETE FROM people", []).unwrap();
    settings::set(&conn, settings::LAST_BACKUP, None).unwrap();
    let job = auto::start(&conn, &db_path, None).unwrap().unwrap();
    assert!(fs::metadata(job.run().unwrap()).unwrap().len() < 5 << 20);
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_new_key_shuts_out_the_lock_files_of_older_backups() {
    let (dir, db_path) = data("renew");
    let old = encrypt(&dir, "leaked");
    let file = back_up(&db_path, Some(&old), &dir.join("b"));
    lock::change_password(&dir, &old, "private").unwrap();
    let leaked = lock::unlock_backup(&file, &dir, "leaked").unwrap();
    assert!(db::open(&db_path, Some(&leaked)).is_ok(), "still the key");

    // the recovery key can't wrap a new key, and nothing changes then
    let recovery = lock::new_recovery_key(&dir, &old).unwrap();
    let before = fs::read(lock::lock_path(&dir)).unwrap();
    assert!(renew(&db_path, &old, &recovery).is_err());
    assert_eq!(before, fs::read(lock::lock_path(&dir)).unwrap());
    assert!(db::open(&db_path, Some(&old)).is_ok());

    let (key, new_recovery) = renew(&db_path, &old, "private").unwrap();
    assert!(db::open(&db_path, Some(&leaked)).is_err());
    assert_eq!(terms(&db_path, Some(&key)), 1);
    assert_eq!(*lock::unlock(&dir, "private").unwrap(), *key);
    assert_eq!(
        *lock::unlock_with_recovery(&dir, &new_recovery).unwrap(),
        *key
    );
    assert!(lock::unlock_with_recovery(&dir, &recovery).is_err());
    let left = |p: &Path| p.exists();
    assert!(!left(&db::sibling(&db_path, INCOMING)) && !left(&staged_lock(&dir)));
    // and the old backup still opens with its own password
    let k = lock::unlock_backup(&file, &dir, "leaked").unwrap();
    restore(&file, &db_path, Some(&k)).unwrap();
    assert_eq!(terms(&db_path, Some(&k)), 1);
    fs::remove_dir_all(&dir).unwrap();
}
